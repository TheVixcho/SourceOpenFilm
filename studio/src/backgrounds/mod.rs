//! Background Builder (Composition → Backgrounds): dress a Source 2 map with
//! props via drag & drop, then bake every placed prop into ONE `.glb` that the
//! Editor can load as a background layer.
//!
//! On disk, each saved background lives in `scenes/backgrounds/<slug>/`:
//! - `<slug>.sofbg.json` — re-editable layout (map, map transform, prop list).
//! - `<slug>.glb`        — all props merged, expressed in the MAP's local space,
//!   so the Editor lines it up with the map using the map's own transform.
//! - copied prop textures referenced by the merged GLB.

pub mod glb_merge;

use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One prop instance placed in the background.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlacedProp {
    /// Stable id (also used as the renderer channel id).
    pub id: u64,
    pub name: String,
    pub glb: PathBuf,
    /// World placement inside the builder viewport.
    pub pos: [f32; 3],
    pub rot_deg: [f32; 3],
    pub scale: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
}

fn default_true() -> bool {
    true
}

impl PlacedProp {
    pub fn world_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.scale.max(0.005)),
            Quat::from_euler(
                EulerRot::XYZ,
                self.rot_deg[0].to_radians(),
                self.rot_deg[1].to_radians(),
                self.rot_deg[2].to_radians(),
            ),
            Vec3::from(self.pos),
        )
    }
}

/// Saved, re-editable background layout (`.sofbg.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackgroundFile {
    pub version: u32,
    pub name: String,
    /// Map `.glb` (relative to the project root when possible). `None` = props only.
    pub map: Option<String>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    pub props: Vec<SavedProp>,
    /// Merged props GLB, relative to this file's folder.
    pub glb: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedProp {
    pub name: String,
    pub glb: String,
    pub pos: [f32; 3],
    pub rot_deg: [f32; 3],
    pub scale: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// What the Editor needs to apply a saved background.
#[derive(Clone, Debug)]
pub struct SavedBackgroundRef {
    pub name: String,
    pub sofbg: PathBuf,
    pub map: Option<PathBuf>,
    pub glb: PathBuf,
}

/// Background Builder editing state.
pub struct BackgroundBuilderState {
    pub map: Option<PathBuf>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    pub props: Vec<PlacedProp>,
    pub selected: Option<u64>,
    pub next_id: u64,
    pub name_input: String,
    pub prop_search: String,
    /// Height of the drop plane (world Y) used when dropping props into the viewport.
    pub floor_y: f32,
    /// Snap step for dragging (0 = off).
    pub snap: f32,
    /// File the current layout was loaded from / saved to.
    pub current_file: Option<PathBuf>,
    pub saved: Vec<SavedBackgroundRef>,
    /// Layout changed since the last load/save.
    pub dirty: bool,
    /// The map in the renderer differs from `map` (needs a background request).
    pub map_dirty: bool,
}

impl Default for BackgroundBuilderState {
    fn default() -> Self {
        Self {
            map: None,
            env_pos: [0.0; 3],
            env_rot_y: 0.0,
            env_scale: 1.0,
            props: Vec::new(),
            selected: None,
            next_id: 1,
            name_input: String::new(),
            prop_search: String::new(),
            floor_y: 0.0,
            snap: 0.0,
            current_file: None,
            saved: Vec::new(),
            dirty: false,
            map_dirty: false,
        }
    }
}

pub fn backgrounds_dir(root: &Path) -> PathBuf {
    root.join("scenes").join("backgrounds")
}

fn rel_to(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

fn resolve(root: &Path, s: &str) -> PathBuf {
    let p = PathBuf::from(s);
    if p.is_absolute() {
        p
    } else {
        root.join(p)
    }
}

/// Snake-case slug for folder/file names.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() {
        "background".into()
    } else {
        out
    }
}

/// List every saved background under `scenes/backgrounds/*/<slug>.sofbg.json`.
pub fn list_saved_backgrounds(root: &Path) -> Vec<SavedBackgroundRef> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(backgrounds_dir(root)) else {
        return out;
    };
    for e in entries.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for f in files.flatten() {
            let p = f.path();
            if !p.to_string_lossy().ends_with(".sofbg.json") {
                continue;
            }
            if let Ok(file) = read_background_file(&p) {
                let glb = dir.join(&file.glb);
                if glb.is_file() {
                    out.push(SavedBackgroundRef {
                        name: file.name.clone(),
                        sofbg: p.clone(),
                        map: file.map.as_deref().map(|m| resolve(root, m)),
                        glb,
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn read_background_file(path: &Path) -> Result<BackgroundFile, String> {
    let txt = std::fs::read_to_string(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&txt).map_err(|e| format!("Invalid background file {}: {e}", path.display()))
}

impl BackgroundBuilderState {
    pub fn selected_prop_mut(&mut self) -> Option<&mut PlacedProp> {
        let id = self.selected?;
        self.props.iter_mut().find(|p| p.id == id)
    }

    pub fn add_prop(&mut self, glb: PathBuf, pos: [f32; 3]) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let stem = glb.file_stem().and_then(|s| s.to_str()).unwrap_or("prop").to_string();
        let n = self.props.iter().filter(|p| p.glb == glb).count() + 1;
        self.props.push(PlacedProp {
            id,
            name: format!("{stem}_{n}"),
            glb,
            pos,
            rot_deg: [0.0; 3],
            scale: 1.0,
            visible: true,
        });
        self.selected = Some(id);
        self.dirty = true;
        id
    }

    pub fn duplicate_selected(&mut self) -> Option<u64> {
        let src = self.props.iter().find(|p| Some(p.id) == self.selected)?.clone();
        let id = self.add_prop(src.glb.clone(), [src.pos[0] + 0.5, src.pos[1], src.pos[2] + 0.5]);
        if let Some(p) = self.props.iter_mut().find(|p| p.id == id) {
            p.rot_deg = src.rot_deg;
            p.scale = src.scale;
        }
        Some(id)
    }

    pub fn remove_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            self.props.retain(|p| p.id != id);
            self.dirty = true;
        }
    }

    pub fn clear(&mut self) {
        self.props.clear();
        self.selected = None;
        self.current_file = None;
        self.name_input.clear();
        self.dirty = false;
    }

    pub fn env_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.env_scale.max(0.005)),
            Quat::from_rotation_y(self.env_rot_y.to_radians()),
            Vec3::from(self.env_pos),
        )
    }

    /// Merge all visible props into `<dir>/<slug>.glb` (in map-local space) and
    /// write the re-editable `<slug>.sofbg.json`. Returns the `.sofbg.json` path.
    pub fn save(&mut self, root: &Path) -> Result<PathBuf, String> {
        let name = if self.name_input.trim().is_empty() {
            self.map
                .as_ref()
                .and_then(|m| m.file_stem())
                .and_then(|s| s.to_str())
                .map(|s| format!("{s}_dressed"))
                .unwrap_or_else(|| "background".into())
        } else {
            self.name_input.trim().to_string()
        };
        let slug = slugify(&name);
        let dir = backgrounds_dir(root).join(&slug);
        std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        let glb_path = dir.join(format!("{slug}.glb"));

        let env_inv = self.env_matrix().inverse();
        let inputs: Vec<glb_merge::MergeInput> = self
            .props
            .iter()
            .filter(|p| p.visible)
            .map(|p| {
                let (s, r, t) = (env_inv * p.world_matrix()).to_scale_rotation_translation();
                glb_merge::MergeInput {
                    source: p.glb.clone(),
                    name: p.name.clone(),
                    translation: t.to_array(),
                    rotation: r.normalize().to_array(),
                    scale: s.to_array(),
                }
            })
            .collect();
        glb_merge::merge_glbs(&inputs, &glb_path)?;

        let file = BackgroundFile {
            version: 1,
            name: name.clone(),
            map: self.map.as_ref().map(|m| rel_to(root, m)),
            env_pos: self.env_pos,
            env_rot_y: self.env_rot_y,
            env_scale: self.env_scale,
            props: self
                .props
                .iter()
                .map(|p| SavedProp {
                    name: p.name.clone(),
                    glb: rel_to(root, &p.glb),
                    pos: p.pos,
                    rot_deg: p.rot_deg,
                    scale: p.scale,
                    visible: p.visible,
                })
                .collect(),
            glb: format!("{slug}.glb"),
        };
        let path = dir.join(format!("{slug}.sofbg.json"));
        let txt = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        std::fs::write(&path, txt).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        self.name_input = name;
        self.current_file = Some(path.clone());
        self.dirty = false;
        self.saved = list_saved_backgrounds(root);
        Ok(path)
    }

    /// Load a `.sofbg.json` back into the builder for further editing.
    pub fn load(&mut self, root: &Path, path: &Path) -> Result<(), String> {
        let file = read_background_file(path)?;
        self.props.clear();
        self.selected = None;
        self.map = file.map.as_deref().map(|m| resolve(root, m));
        self.map_dirty = true;
        self.env_pos = file.env_pos;
        self.env_rot_y = file.env_rot_y;
        self.env_scale = file.env_scale;
        for sp in &file.props {
            let id = self.next_id;
            self.next_id += 1;
            self.props.push(PlacedProp {
                id,
                name: sp.name.clone(),
                glb: resolve(root, &sp.glb),
                pos: sp.pos,
                rot_deg: sp.rot_deg,
                scale: sp.scale,
                visible: sp.visible,
            });
        }
        self.name_input = file.name;
        self.current_file = Some(path.to_path_buf());
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_is_snake_case() {
        assert_eq!(slugify("  Hideout Bar — Night! "), "hideout_bar_night");
        assert_eq!(slugify("***"), "background");
    }

    #[test]
    fn props_are_saved_in_map_local_space() {
        // A prop sitting exactly on the map's origin must land at the origin of the
        // merged GLB whatever map transform the builder uses.
        let mut st = BackgroundBuilderState {
            env_pos: [10.0, -2.0, 4.0],
            env_rot_y: 90.0,
            env_scale: 2.0,
            ..Default::default()
        };
        st.add_prop(PathBuf::from("x.glb"), [10.0, -2.0, 4.0]);
        let p = &st.props[0];
        let (s, _r, t) = (st.env_matrix().inverse() * p.world_matrix()).to_scale_rotation_translation();
        assert!(t.length() < 1e-4, "{t:?}");
        assert!((s.x - 0.5).abs() < 1e-4);
        // And re-applying the map transform recovers the world placement exactly.
        let back = st.env_matrix() * (st.env_matrix().inverse() * p.world_matrix());
        assert!(back.abs_diff_eq(p.world_matrix(), 1e-4));
    }
}
