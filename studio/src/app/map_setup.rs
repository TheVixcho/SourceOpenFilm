//! Automatic map setup when a 3D map is chosen as the Editor background
//! (e.g. `dl_hideout`): the map's entity layer (NPCs / animated props from
//! `default_ents.glb`) is added, and once the map finishes loading its own
//! light entities are copied into the editable Lights list with the key lamp
//! casting shadows. Everything stays editable afterwards in Editor → Lights.

use crate::*;
use crate::viewport3d::{LightKind, SceneLight, MAX_SCENE_LIGHTS};

/// Entity layer exported next to the map by Source2Viewer. Game-lit maps (a `<map>.map_lighting.json`
/// next to them) already hold every entity prop in their own export, lit and corrected like the game, so
/// `default_ents.glb` would draw them twice, unlit; their layer is instead the models their particle
/// effects draw (`<map>.particle_models.glb`, scripts/extract/map_particle_models.py), when there are any.
pub(crate) fn map_entities_glb(map: &Path) -> Option<PathBuf> {
    let stem = map.file_stem()?.to_str()?;
    if map.with_file_name(format!("{stem}.map_lighting.json")).is_file() {
        let p = map.with_file_name(format!("{stem}.particle_models.glb"));
        return p.is_file().then_some(p);
    }
    let p = map.parent()?.join("default_ents.glb");
    p.is_file().then_some(p)
}

/// Whether an entity layer glb is a `default_ents.glb` next to a game-lit map
/// (`<folder>/<folder>.map_lighting.json`), which the map's own export already covers.
pub(crate) fn entities_layer_redundant(glb: &Path) -> bool {
    if glb.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".particle_models.glb")) {
        return false;
    }
    let Some(dir) = glb.parent() else { return false };
    let Some(name) = dir.file_name().and_then(|n| n.to_str()) else { return false };
    dir.join(format!("{name}.map_lighting.json")).is_file()
}

/// Pick the point light that lights `focus` the most (intensity × falloff).
pub(crate) fn pick_key_light(lights: &[SceneLight], focus: glam::Vec3) -> Option<usize> {
    lights
        .iter()
        .enumerate()
        .filter(|(_, l)| l.enabled && l.kind == LightKind::Point && l.intensity > 0.0)
        .map(|(i, l)| {
            let d = glam::Vec3::from(l.pos).distance(focus);
            let fall = (1.0 - d / l.range.max(0.5)).clamp(0.0, 1.0);
            (i, l.intensity * fall * fall * fall)
        })
        .filter(|(_, s)| *s > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Keep the sun(s) and the most relevant point lights for `focus` (shader max).
pub(crate) fn select_map_lights(mut lights: Vec<SceneLight>, focus: glam::Vec3) -> Vec<SceneLight> {
    for l in &mut lights {
        l.enabled = true;
        l.cast_shadows = false;
    }
    if lights.len() > MAX_SCENE_LIGHTS {
        let score = |l: &SceneLight| match l.kind {
            LightKind::Sun => f32::MAX,
            LightKind::Point => {
                let d = glam::Vec3::from(l.pos).distance(focus);
                l.intensity * (l.range.max(0.5) / (d + 1.0))
            }
        };
        lights.sort_by(|a, b| score(b).total_cmp(&score(a)));
        lights.truncate(MAX_SCENE_LIGHTS);
    }
    if let Some(k) = pick_key_light(&lights, focus) {
        lights[k].cast_shadows = true;
    }
    lights
}

impl StudioApp {
    /// Called when the user picks a 3D map background in the Editor.
    pub(crate) fn begin_map_auto_setup(&mut self, map: &Path) {
        let ents = map_entities_glb(map);
        let has_ents = ents.is_some();
        self.editor.set_map_entities_layer(ents);
        self.sync_editor_channel_pool();
        self.pending_map_setup = Some(map.to_path_buf());
        Self::push_log(
            &self.state,
            if has_ents {
                format!("Map setup: loading entities, lights & shadows for {}.", map.display())
            } else {
                format!("Map setup: loading lights & shadows for {}.", map.display())
            },
        );
    }

    /// Leaving 3D maps: drop the entity layer and hand lights back to the user.
    pub(crate) fn clear_map_auto_setup(&mut self) {
        self.pending_map_setup = None;
        self.editor.set_map_entities_layer(None);
        self.sync_editor_channel_pool();
        self.viewport_settings.lock().unwrap().map_lights_as_custom = false;
    }

    /// Copy the loaded map's lights into Lights (once the renderer has them).
    pub(crate) fn poll_map_auto_setup(&mut self) {
        let Some(map) = self.pending_map_setup.clone() else { return };
        let lights = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .and_then(|r| r.env_world_lights(&map));
        let Some(lights) = lights else { return };
        self.pending_map_setup = None;
        let game_lit = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .is_some_and(|r| r.env_has_game_lighting(&map));
        if game_lit {
            self.drop_copied_map_lights(&lights);
        } else {
            self.apply_map_lights(lights);
        }
        // First time this map is shown: keep a Library thumbnail of it.
        self.capture_map_thumbnail(&map);
    }

    /// Game-lit maps light themselves (baked lightmap + runtime lights): remove map
    /// lights an older session copied into Lights so they are not added twice.
    pub(crate) fn drop_copied_map_lights(&mut self, map_lights: &[SceneLight]) {
        let names: std::collections::HashSet<&str> = map_lights.iter().map(|l| l.name.as_str()).collect();
        let mut vp = self.viewport_settings.lock().unwrap();
        let before = vp.lights.len();
        vp.lights.retain(|l| !names.contains(l.name.as_str()));
        let removed = before - vp.lights.len();
        vp.map_lights_as_custom = false;
        vp.use_map_lights = true;
        if vp.lights.is_empty() {
            vp.use_custom_lights = false;
        }
        drop(vp);
        Self::push_log(
            &self.state,
            format!("Map setup: baked game lighting active ({removed} copied map lights removed from Lights)."),
        );
    }

    pub(crate) fn apply_map_lights(&mut self, lights: Vec<SceneLight>) {
        let mut vp = self.viewport_settings.lock().unwrap();
        if lights.is_empty() {
            vp.map_lights_as_custom = false;
            return;
        }
        let focus = glam::Vec3::new(0.0, 1.0, 0.0) + glam::Vec3::new(vp.pan_x, vp.pan_y, vp.pan_z);
        let picked = select_map_lights(lights, focus);
        let n = picked.len();
        let key = picked.iter().find(|l| l.cast_shadows).map(|l| l.name.clone());
        vp.lights = picked;
        vp.use_custom_lights = true;
        vp.use_map_lights = true;
        vp.map_lights_as_custom = true;
        drop(vp);
        Self::push_log(
            &self.state,
            format!(
                "Map setup: {n} map lights ready in Lights{}.",
                key.map(|k| format!(" (shadow light: {k})")).unwrap_or_default()
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, intensity: f32, range: f32) -> SceneLight {
        let mut l = SceneLight::default_point(1);
        l.pos = [x, 2.0, 0.0];
        l.intensity = intensity;
        l.range = range;
        l
    }

    #[test]
    fn key_light_is_the_one_lighting_the_focus_most() {
        let lights = vec![point(30.0, 9.0, 10.0), point(1.0, 1.0, 8.0), point(3.0, 2.0, 8.0)];
        // Far bright lamp is out of range; the near ones compete on intensity × falloff.
        assert_eq!(pick_key_light(&lights, glam::Vec3::new(0.0, 1.0, 0.0)), Some(1));
    }

    #[test]
    fn selection_keeps_sun_caps_count_and_marks_one_shadow_light() {
        let mut lights: Vec<SceneLight> = (0..MAX_SCENE_LIGHTS + 10).map(|i| point(i as f32, 1.0, 6.0)).collect();
        lights.push(SceneLight::default_sun());
        let out = select_map_lights(lights, glam::Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(out.len(), MAX_SCENE_LIGHTS);
        assert!(out.iter().any(|l| l.kind == LightKind::Sun));
        assert_eq!(out.iter().filter(|l| l.cast_shadows).count(), 1);
    }
}
