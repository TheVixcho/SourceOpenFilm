//! UI screenshot harness: `SOF_UI_SHOT=<out_dir>` walks every page and sub-tab,
//! saves a PNG of the whole window for each (`<out_dir>/<nn>_<name>.png`) and
//! exits. Used to review the interface before / after design changes.
//!
//! * `SOF_UI_SHOT_SIZE=1600x960` sets the window size (logical points).
//! * `SOF_UI_SHOT_ONLY=editor,settings` keeps only states whose name contains
//!   one of the comma-separated words.
//! * `SOF_UI_SHOT_THEME=light` captures with another theme.
//! * `animator_face` (`SOF_UI_SHOT_HERO`, `SOF_UI_SHOT_ZOOM`, `SOF_UI_SHOT_DY`, `SOF_UI_SHOT_MOUTH`, `SOF_UI_SHOT_SMILE`, `SOF_UI_SHOT_LIPS`): face close-up of one hero.
//! * `SOF_UI_SHOT_HEROES=haze,abrams`: only face close-ups, one per listed hero,
//!   each captured once its model has loaded (`SOF_UI_SHOT_YAW` turns the head).
//!   `SOF_UI_SHOT_PINS=0` hides the face handles.
//! * `SOF_UI_SHOT_CLIP=custom/<name>` + `SOF_UI_SHOT_FRAME=60`: the batch shows each
//!   hero's whole body on that frame of the clip instead of the face.
//! * `animator_smooth` (+ `SOF_UI_SHOT_HOVER=x,y`): the dopesheet's Smooth pop-up.
//! * `SOF_UI_SHOT_SETTLE=200` waits that many frames per state (slow loads).
//!
//! The Editor autosave is skipped while it runs (see `dev_shot::active`).

use crate::animator::AnimatorSubTab;
use crate::editor::EditorSubTab;
use crate::*;
use std::sync::Mutex as StdMutex;

struct UiShot {
    out: PathBuf,
    states: Vec<&'static str>,
    next: usize,
    frames: u32,
    /// Frames spent waiting for a batch hero to load.
    waited: u32,
    waiting: bool,
    started: bool,
}

static UI_SHOT: StdMutex<Option<UiShot>> = StdMutex::new(None);

/// `SOF_UI_SHOT_HOVER=x,y`: keeps a simulated pointer at that spot (logical points).
pub(crate) fn inject_hover(raw: &mut egui::RawInput) {
    let Some(v) = std::env::var("SOF_UI_SHOT_HOVER").ok() else { return };
    let mut it = v.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
    if let (Some(x), Some(y)) = (it.next(), it.next()) {
        raw.events.push(egui::Event::PointerMoved(egui::pos2(x, y)));
    }
}

pub(crate) fn active() -> bool {
    std::env::var_os("SOF_UI_SHOT").is_some()
}

/// Frames to let a state settle (layout, lazy textures) before capturing.
const SETTLE_FRAMES: u32 = 24;

fn settle_frames() -> u32 {
    std::env::var("SOF_UI_SHOT_SETTLE").ok().and_then(|v| v.parse().ok()).unwrap_or(SETTLE_FRAMES)
}

const ALL_STATES: &[&str] = &[
    "home",
    "viewer_library",
    "viewer_roster_hero",
    "viewer_maps",
    "viewer_vpk",
    "viewer_sounds",
    "viewer_sources",
    "composition_model",
    "composition_textures",
    "composition_backgrounds",
    "composition_mod",
    "animator_facial",
    "animator_face",
    "animator_smooth",
    "animator_pose",
    "animator_library",
    "animator_character",
    "animator_share",
    "animator_physics",
    "editor_library",
    "editor_character",
    "editor_bones",
    "editor_shaders",
    "editor_lights",
    "editor_environment",
    "editor_camera",
    "editor_effects",
    "editor_physics",
    "editor_audio",
    "editor_animations",
    "color",
    "export",
    "settings_general",
    "settings_appearance",
    "settings_paths",
    "settings_updates",
    "settings_patch_notes",
    "settings_shortcuts",
    "settings_about",
];

impl StudioApp {
    fn ui_shot_apply(&mut self, state: &str) {
        self.show_settings = false;
        self.editor.tool_panel_open = true;
        let page = match state {
            s if s.starts_with("home") => WorkspacePage::Home,
            s if s.starts_with("viewer") => WorkspacePage::Viewer,
            s if s.starts_with("composition") => WorkspacePage::Composition,
            s if s.starts_with("animator") => WorkspacePage::Animator,
            s if s.starts_with("editor") => WorkspacePage::Editor,
            "color" => WorkspacePage::Color,
            "export" => WorkspacePage::Export,
            _ => self.page,
        };
        self.page = page;
        match state {
            "viewer_library" => self.viewer_tab = ViewerTab::Library,
            "viewer_roster_hero" => {
                // A hero picked in the Roster: the inspector offers its skins.
                self.viewer_tab = ViewerTab::Library;
                self.lib_category = LibCategory::Roster;
                let glb = self.root().join("assets/heroes/haze/haze.glb");
                if glb.is_file() {
                    self.select_library_glb(glb);
                }
            }
            s if s.starts_with("animator_face:") || s == "animator_face" => {
                // Face close-up of `SOF_UI_SHOT_HERO` (default haze): eyes, lashes, teeth.
                self.animator.sub_tab = AnimatorSubTab::Facial;
                let hero = match s.split_once(':') {
                    Some((_, h)) => h.to_string(),
                    None => std::env::var("SOF_UI_SHOT_HERO").unwrap_or_else(|_| "haze".into()),
                };
                let glb = self.root().join(format!("assets/heroes/{hero}/{hero}.glb"));
                if glb.is_file() {
                    self.animator.model_glb = Some(glb);
                    self.load_animator_model_into_viewport();
                }
            }
            "viewer_maps" => {
                self.viewer_tab = ViewerTab::Library;
                self.lib_category = LibCategory::Maps;
            }
            "viewer_vpk" => self.viewer_tab = ViewerTab::BrowseVpk,
            "viewer_sounds" => self.viewer_tab = ViewerTab::Sounds,
            "viewer_sources" => self.viewer_tab = ViewerTab::Sources,
            "composition_model" => self.comp_section = CompositionSection::Model,
            "composition_textures" => self.comp_section = CompositionSection::Textures,
            "composition_backgrounds" => self.comp_section = CompositionSection::Backgrounds,
            "composition_mod" => self.comp_section = CompositionSection::Mod,
            "animator_smooth" => {
                // A hand-keyed stretch (frames 6..14, jittery) for the Smooth pop-up;
                // `SOF_UI_SHOT_HOVER=x,y` puts the pointer over it.
                self.animator.sub_tab = AnimatorSubTab::Pose;
                for (i, f) in (6..=14).enumerate() {
                    let wob = if i % 2 == 0 { 6.0 } else { -6.0 };
                    let d = crate::viewport3d::BonePoseDelta { rot_deg: [i as f32 * 4.0 + wob, 0.0, 0.0], pos_offset: [0.0; 3] };
                    self.animator.bone_keyframes.entry("head".into()).or_default().insert(f, d);
                    self.animator.bone_keyframes.entry("neck_0".into()).or_default().insert(f, d);
                }
                self.animator.bone_keyframes.entry("head".into()).or_default().insert(22, Default::default());
            }
            "animator_facial" => self.animator.sub_tab = AnimatorSubTab::Facial,
            "animator_pose" => self.animator.sub_tab = AnimatorSubTab::Pose,
            "animator_library" => self.animator.sub_tab = AnimatorSubTab::Library,
            "animator_character" => self.animator.sub_tab = AnimatorSubTab::Character,
            "animator_share" => self.animator.sub_tab = AnimatorSubTab::Share,
            "animator_physics" => {
                // A hero with a long coat, so the cloth panel has joints to show.
                self.animator.sub_tab = AnimatorSubTab::Physics;
                let glb = self.root().join("assets/heroes/archer/archer.glb");
                if glb.is_file() && self.animator.model_glb.as_ref() != Some(&glb) {
                    self.animator.model_glb = Some(glb.clone());
                    self.request_viewport_load(glb);
                }
            }
            "editor_library" => self.editor.sub_tab = EditorSubTab::Library,
            "editor_character" => self.editor.sub_tab = EditorSubTab::Character,
            "editor_bones" => self.editor.sub_tab = EditorSubTab::Bones,
            "editor_shaders" => self.editor.sub_tab = EditorSubTab::Shaders,
            "editor_lights" => self.editor.sub_tab = EditorSubTab::Lights,
            "editor_environment" => self.editor.sub_tab = EditorSubTab::Environment,
            "editor_camera" => self.editor.sub_tab = EditorSubTab::Camera,
            "editor_effects" => self.editor.sub_tab = EditorSubTab::Effects,
            "editor_physics" => self.editor.sub_tab = EditorSubTab::Physics,
            "editor_audio" => self.editor.sub_tab = EditorSubTab::Audio,
            "editor_animations" => self.editor.sub_tab = EditorSubTab::Animations,
            s if s.starts_with("settings") => {
                self.show_settings = true;
                self.settings_cat = match s {
                    "settings_appearance" => SettingsCategory::Appearance,
                    "settings_paths" => SettingsCategory::PathsAndTools,
                    "settings_updates" => SettingsCategory::Updates,
                    "settings_patch_notes" => SettingsCategory::PatchNotes,
                    "settings_shortcuts" => SettingsCategory::Shortcuts,
                    "settings_about" => SettingsCategory::About,
                    _ => SettingsCategory::General,
                };
            }
            _ => {}
        }
    }

    /// Drives the UI screenshot run; call once per frame before drawing.
    pub(crate) fn ui_shot_tick(&mut self, ctx: &egui::Context) {
        let Some(out) = std::env::var_os("SOF_UI_SHOT") else { return };
        let mut guard = UI_SHOT.lock().unwrap();
        if guard.is_none() {
            let only: Vec<String> = std::env::var("SOF_UI_SHOT_ONLY")
                .map(|s| s.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect())
                .unwrap_or_default();
            let states = match std::env::var("SOF_UI_SHOT_HEROES") {
                Ok(list) => list
                    .split(',')
                    .filter(|h| !h.is_empty())
                    .map(|h| &*Box::leak(format!("animator_face:{}", h.trim()).into_boxed_str()))
                    .collect(),
                Err(_) => ALL_STATES
                    .iter()
                    .copied()
                    .filter(|s| only.is_empty() || only.iter().any(|w| s.contains(w.as_str())))
                    .collect(),
            };
            let out = PathBuf::from(out);
            let _ = fs::create_dir_all(&out);
            *guard = Some(UiShot { out, states, next: 0, frames: 0, waited: 0, waiting: false, started: false });
        }
        let shot = guard.as_mut().unwrap();

        if !shot.started {
            shot.started = true;
            let (w, h) = std::env::var("SOF_UI_SHOT_SIZE")
                .ok()
                .and_then(|s| {
                    let (a, b) = s.split_once('x')?;
                    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
                })
                .unwrap_or((1600.0_f32, 960.0_f32));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            if let Ok(t) = std::env::var("SOF_UI_SHOT_THEME") {
                crate::theme::apply_theme(ctx, crate::theme::index_of(&t));
            }
            if let Some(first) = shot.states.first().copied() {
                drop(guard);
                self.ui_shot_apply(first);
                return;
            }
        }

        // Save a delivered screenshot.
        if shot.waiting {
            let img = ctx.input(|i| {
                i.raw.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = img {
                let name = shot.states[shot.next];
                let path = shot.out.join(format!("{:02}_{}.png", shot.next, name.replace(':', "_")));
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                match image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    Some(buf) => match buf.save(&path) {
                        Ok(()) => println!("[ui_shot] {}", path.display()),
                        Err(e) => eprintln!("[ui_shot] save {}: {e}", path.display()),
                    },
                    None => eprintln!("[ui_shot] bad image for {name}"),
                }
                shot.waiting = false;
                shot.next += 1;
                shot.frames = 0;
                shot.waited = 0;
                if shot.next >= shot.states.len() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                let state = shot.states[shot.next];
                drop(guard);
                self.ui_shot_apply(state);
                ctx.request_repaint();
                return;
            }
            ctx.request_repaint();
            return;
        }

        if shot.next >= shot.states.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        shot.frames += 1;
        // Hero batches count frames only once that hero is on screen.
        if let Some((_, hero)) = shot.states[shot.next].split_once(':') {
            let loaded = self.viewport_settings.lock().unwrap().loaded_glb.clone();
            let ready = loaded.is_some_and(|g| g.file_stem().is_some_and(|s| s == hero));
            shot.waited += 1;
            if !ready && shot.waited < 4000 {
                shot.frames = 0;
                ctx.request_repaint();
                return;
            }
        }
        if shot.frames + 5 == settle_frames() && shot.states[shot.next].starts_with("animator_face") {
            // Optional tighter framing: `SOF_UI_SHOT_ZOOM=0.5` (distance factor), `SOF_UI_SHOT_DY` (m up).
            drop(guard);
            let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
            if let Ok(clip) = std::env::var("SOF_UI_SHOT_CLIP") {
                self.animator.base_anim = Some(clip);
                self.animator.current_frame = num("SOF_UI_SHOT_FRAME").unwrap_or(60.0);
                self.animator.total_frames = self.animator.total_frames.max(self.animator.current_frame as i32);
                self.animator.playing = false;
                self.focus_camera_on_body();
            } else {
                self.focus_camera_on_face();
            }
            let mut vp = self.viewport_settings.lock().unwrap();
            if let Some(z) = num("SOF_UI_SHOT_ZOOM") {
                vp.distance *= z;
            }
            if let Some(yaw) = num("SOF_UI_SHOT_YAW") {
                vp.yaw = yaw;
            }
            if let Some(dy) = num("SOF_UI_SHOT_DY") {
                vp.pan_y += dy;
            }
            vp.show_skeleton = false;
            drop(vp);
            if std::env::var("SOF_UI_SHOT_PINS").is_ok_and(|v| v == "0") {
                self.animator.show_face_pins = false;
            }
            if let Some(open) = num("SOF_UI_SHOT_MOUTH") {
                let lips = num("SOF_UI_SHOT_LIPS").unwrap_or(0.0);
                let pose = crate::viewport3d::FacialPose {
                    mouth_open: open,
                    smile: num("SOF_UI_SHOT_SMILE").unwrap_or(0.0),
                    upper_lip_up: lips,
                    lower_lip_dn: lips,
                    ..Default::default()
                };
                self.animator.set_facial_pose(pose);
            }
            ctx.request_repaint();
            return;
        }
        if shot.frames >= settle_frames() {
            shot.waiting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        ctx.request_repaint();
    }
}
