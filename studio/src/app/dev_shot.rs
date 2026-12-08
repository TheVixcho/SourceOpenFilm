//! Development aid for map look work: `SOF_SHOT=<out_dir>` opens the Editor on
//! `SOF_SHOT_MAP` (default `assets/maps/dl_hideout/dl_hideout.glb`), renders it
//! from fixed cameras (`SOF_SHOT_CAMS="name:tx,ty,tz,yaw,pitch,dist;..."`, world
//! space, map placed with the Lobby at the origin) to `<out_dir>/<name>.png`,
//! prints the map lights and exits. `SOF_SHOT_MODEL=<glb>` also places that
//! model at the origin (e.g. to check a hero's materials in the hideout).
//! The user's autosave is left untouched.

use crate::*;
use std::sync::Mutex as StdMutex;

struct Cam {
    name: String,
    target: [f32; 3],
    yaw: f32,
    pitch: f32,
    dist: f32,
}

struct Shot {
    out: PathBuf,
    map: PathBuf,
    cams: Vec<Cam>,
    stage: u32,
    settle: u32,
    next: usize,
    waiting_for: Option<u64>,
}

static SHOT: StdMutex<Option<Shot>> = StdMutex::new(None);

/// Whether a dev shot run is active (autosave is skipped then).
pub(crate) fn active() -> bool {
    std::env::var_os("SOF_SHOT").is_some() || crate::app::ui_shot::active()
}

fn default_cams() -> &'static str {
    "lobby:0,1,0,0.25,0.16,9.5;wide:0,4,0,0.8,0.25,22;up:0,6,0,3.4,-0.35,14"
}

fn parse_cams(spec: &str) -> Vec<Cam> {
    spec.split(';')
        .filter_map(|c| {
            let (name, nums) = c.split_once(':')?;
            let v: Vec<f32> = nums.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            (v.len() == 6).then(|| Cam {
                name: name.trim().to_string(),
                target: [v[0], v[1], v[2]],
                yaw: v[3],
                pitch: v[4],
                dist: v[5],
            })
        })
        .collect()
}

impl StudioApp {
    pub(crate) fn dev_shot_tick(&mut self, ctx: &egui::Context) {
        let Some(out) = std::env::var_os("SOF_SHOT") else { return };
        let mut guard = SHOT.lock().unwrap();
        if guard.is_none() {
            let map = std::env::var_os("SOF_SHOT_MAP")
                .map(PathBuf::from)
                .unwrap_or_else(|| self.root().join("assets/maps/dl_hideout/dl_hideout.glb"));
            let cams = parse_cams(&std::env::var("SOF_SHOT_CAMS").unwrap_or_else(|_| default_cams().to_string()));
            *guard = Some(Shot { out: PathBuf::from(out), map, cams, stage: 0, settle: 0, next: 0, waiting_for: None });
        }
        let shot = guard.as_mut().unwrap();
        ctx.request_repaint();
        let Some(renderer) = self.viewport_renderer.clone() else { return };
        match shot.stage {
            0 => {
                self.page = WorkspacePage::Editor;
                // Compare the bare map look: drop the project's environment FX clips.
                if !self.editor.env_fx_clips.is_empty() {
                    println!("dev shot: ignoring {} environment FX clip(s)", self.editor.env_fx_clips.len());
                    self.editor.env_fx_clips.clear();
                }
                // ...and its light keyframes, which switch the studio lights back on every frame.
                if std::env::var_os("SOF_SHOT_CUSTOM_LIGHTS").is_none() && !self.editor.light_keyframes.is_empty() {
                    println!("dev shot: ignoring {} light keyframe(s)", self.editor.light_keyframes.len());
                    self.editor.light_keyframes.clear();
                }
                if !self.editor.camera_keyframes.is_empty() {
                    println!("dev shot: ignoring {} camera keyframe(s)", self.editor.camera_keyframes.len());
                    self.editor.camera_keyframes.clear();
                }
                let hideout = viewport3d::is_hideout_map(&shot.map);
                self.editor.bg_kind = BackgroundKind::Env3D;
                self.editor.bg_path = Some(shot.map.clone());
                self.editor.env_scale = 1.0;
                self.editor.env_rot_y = 0.0;
                self.editor.env_pos = if hideout { viewport3d::hideout_lobby_env_origin(1.0, 0.0) } else { [0.0; 3] };
                {
                    let mut vp = self.viewport_settings.lock().unwrap();
                    vp.env_pos = self.editor.env_pos;
                    vp.env_rot_y = 0.0;
                    vp.env_scale = 1.0;
                    vp.use_map_lights = true;
                    // The bare map look: the project's own studio lights would light the map too.
                    vp.use_custom_lights = std::env::var_os("SOF_SHOT_CUSTOM_LIGHTS").is_some();
                    vp.show_grid = false;
                    vp.show_skeleton = false;
                }
                self.request_viewport_background(BackgroundKind::Env3D, Some(shot.map.clone()));
                if let Some(model) = std::env::var_os("SOF_SHOT_MODEL").map(PathBuf::from) {
                    if self.editor.active_model_glb.is_some() {
                        self.editor.add_channel();
                    }
                    self.editor.set_active_model(Some(model));
                    self.editor.char_pos = [0.0; 3];
                    self.editor.char_rot_deg = [0.0; 3];
                    self.editor.char_scale = 1.0;
                    self.sync_editor_channel_pool();
                }
                shot.stage = 1;
            }
            1 => {
                let lights = renderer.lock().unwrap().env_world_lights(&shot.map);
                if let Some(lights) = lights {
                    for l in &lights {
                        println!(
                            "light {:<32} pos=({:7.2},{:7.2},{:7.2}) col=({:.2},{:.2},{:.2}) int={:.2} range={:.1} spot={}",
                            l.name, l.pos[0], l.pos[1], l.pos[2], l.color[0], l.color[1], l.color[2], l.intensity, l.range,
                            l.spot.is_some()
                        );
                    }
                    shot.stage = 2;
                }
            }
            2 => {
                // Let textures stream in and the lights settle.
                shot.settle += 1;
                if shot.settle > 90 {
                    shot.stage = 3;
                }
            }
            _ => {
                let mut r = renderer.lock().unwrap();
                if let Some(want) = shot.waiting_for {
                    if r.captures_done() < want {
                        return;
                    }
                    shot.waiting_for = None;
                    shot.next += 1;
                }
                let Some(cam) = shot.cams.get(shot.next) else {
                    println!("dev shot: done");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                };
                {
                    let mut vp = self.viewport_settings.lock().unwrap();
                    vp.pan_x = cam.target[0];
                    vp.pan_y = cam.target[1] - 1.0;
                    vp.pan_z = cam.target[2];
                    vp.yaw = cam.yaw;
                    vp.pitch = cam.pitch;
                    vp.distance = cam.dist;
                    if let Some(fov) = std::env::var("SOF_SHOT_FOV").ok().and_then(|v| v.parse::<f32>().ok()) {
                        vp.fov_deg = fov;
                    }
                }
                let w: i32 = std::env::var("SOF_SHOT_W").ok().and_then(|v| v.parse().ok()).unwrap_or(960);
                let h = w * 9 / 16;
                let done = r.captures_done();
                r.enqueue_capture(viewport3d::CaptureRequest { w, h, out: shot.out.join(format!("{}.png", cam.name)) });
                shot.waiting_for = Some(done + 1);
            }
        }
    }
}
