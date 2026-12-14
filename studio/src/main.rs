//! SourceOpenFilm Studio — application entrypoint and top-level state definitions.
//!
//! All UI panels, 3D rendering passes, VPK/Blender pipelines, and timeline editors
//! live in focused submodules (`app/`, `viewport3d/`, `editor/`, `animator/`, `composition.rs`).

mod animator;
mod audio;
mod app;
mod backgrounds;
mod color;
mod composition;
mod editor;
mod game_source;
mod retarget;
mod tools;
mod i18n;
mod icons;
mod modding;
mod face_presets_ui;
mod cloth_ui;
mod render_mode_ui;
mod ui_kit;
mod theme;
mod viewport3d;

pub(crate) use app::system_tools::*;

use icons::Icon;
use render_mode_ui::{render_mode_menu, stylized_style_bar};

use animator::{
    body_part_of_bone, custom_anims_dir, delete_custom_animation, draw_animator_left_panel, draw_animator_timeline,
    import_custom_animation_file as import_sofanim_file, import_custom_animation_json,
    is_facial_bone, matches_animator_bone_group, save_custom_animation, scan_custom_animations,
    AnimatorAction, AnimatorBoneGroup, AnimatorState, AnimatorSubTab, SavedAnimEntry, ANIMATOR_TOOLS,
};
use composition::{draw_composition_page, CompositionAction, CompositionState};
use editor::{
    draw_editor_bottom_panel, draw_editor_tool_panel, CameraKeySpec, CameraKeyframe, EditorAction,
    EditorBakeSpec, EditorProject, EditorState,
};
use eframe::egui;
use i18n::I18n;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use viewport3d::{
    scan_local_particles, BackgroundKind, FacePinGroup, LocalParticleAsset,
    PaintRequest, RenderMode, ViewportRenderer, ViewportSettings,
};


#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct PathsConfig {
    pub(crate) project_root: String,
    #[serde(default)]
    pub(crate) deadlock_dir: String,
    pub(crate) deadlock_vpk: String,
    pub(crate) deadlock_vpk_readonly: bool,
    #[serde(default = "default_vpk_mode")]
    pub(crate) vpk_mode: String,
    /// Where game files are read from: "install" (the game folder, read only),
    /// "clone" (`vpk_mirror/`) or "auto" (not chosen yet: the clone if it exists).
    #[serde(default = "default_game_source")]
    pub(crate) game_source: String,
    pub(crate) source2viewer_cli: String,
    pub(crate) blender: String,
    pub(crate) ffmpeg: String,
    pub(crate) default_fps: u32,
    pub(crate) default_render_engine: String,
    #[serde(default = "default_lang")]
    pub(crate) language: String,
    /// Selected UI theme id (see `theme::THEMES`). Defaults to "aurora".
    #[serde(default = "default_theme")]
    pub(crate) theme: String,
    /// Auto-update channel: "release" (Main / Releases only) or "beta" (Beta + Main / PreRelease + Release).
    #[serde(default = "default_update_channel")]
    pub(crate) update_channel: String,
    /// Extra folders the user added with their own models/animations. These are
    /// scanned into the Viewer library alongside `assets/`.
    #[serde(default)]
    pub(crate) user_folders: Vec<String>,
    /// UI scale. 0 = automatic (shrinks on small windows / screens), otherwise a
    /// fixed factor (0.7 ..= 1.5).
    #[serde(default)]
    pub(crate) ui_scale: f32,
}

pub(crate) fn default_lang() -> String {
    "en".to_string()
}

pub(crate) fn default_theme() -> String {
    "aurora".to_string()
}

pub(crate) fn default_update_channel() -> String {
    "release".to_string()
}

pub(crate) fn default_game_source() -> String {
    "auto".to_string()
}

pub(crate) fn default_vpk_mode() -> String {
    "direct_readonly".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub(crate) struct AnimInfo {
    pub(crate) name: String,
    pub(crate) start: i32,
    pub(crate) end: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub(crate) struct ArmatureInfo {
    pub(crate) name: String,
    pub(crate) active_action: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct AnimListPayload {
    pub(crate) armatures: Vec<ArmatureInfo>,
    pub(crate) actions: Vec<AnimInfo>,
}

/// One parked Animator workspace: a character + its poses/animation, shown as a
/// tab in the Animator so the user can work on several characters at once. The
/// active workspace lives in `StudioApp::animator`; these are the inactive ones.
pub(crate) struct AnimatorWorkspace {
    pub(crate) state: AnimatorState,
    /// True for the workspace auto-created from the Editor's active character, so
    /// it is labelled "Editor: <character>" and refreshed when entering from the
    /// Editor. User-made workspaces are named after their animation.
    pub(crate) from_editor: bool,
}

/// DaVinci Resolve style bottom switcher: Viewer, Composition, Animator, Editor and Export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkspacePage {
    /// Landing page: welcome banner + first-time setup (tool paths, game folder).
    Home,
    Viewer,
    Animator,
    Editor,
    /// DaVinci-style grading of the finished Editor timeline.
    Color,
    Composition,
    Export,
}

/// Sub-sections of the Composition workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompositionSection {
    /// Per-hero texture management & 3D paint.
    Textures,
    /// Background Builder: dress maps with props and bake them into a `.glb`.
    Backgrounds,
    /// Pack the edited textures into a Deadlock mod `.vpk`.
    Mod,
    /// Edit the model's geometry (sculpt, clothing, parts) for a mod.
    Model,
}

/// What the Export page produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportFormat {
    /// Current timeline frame as a lossless PNG (native quality).
    Png,
    /// Current timeline frame as a JPG (for social media).
    Jpg,
    /// The whole timeline as a video (container chosen by `ExportVideoKind`).
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportVideoKind {
    Mp4,
    Mov,
    Webm,
}

/// Per-export layer visibility. Disabled layers are skipped during bake/render.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExportLayers {
    pub(crate) background: bool,
    pub(crate) custom_lights: bool,
    pub(crate) particles: bool,
    pub(crate) post_fx: bool,
    pub(crate) camera_keyframes: bool,
    /// Apply the Color page grade to exported frames.
    pub(crate) color_grade: bool,
}

impl Default for ExportLayers {
    fn default() -> Self {
        Self {
            background: true,
            custom_lights: true,
            particles: true,
            post_fx: true,
            camera_keyframes: true,
            color_grade: true,
        }
    }
}

/// All user choices for a single export.
#[derive(Debug, Clone)]
pub(crate) struct ExportSettings {
    pub(crate) format: ExportFormat,
    pub(crate) video_kind: ExportVideoKind,
    pub(crate) jpg_quality: u8,
    pub(crate) layers: ExportLayers,
    /// Source of the export: the live Editor state, or a saved `.sofedit.json`.
    pub(crate) source: ExportSource,
    /// Chosen saved project when `source == SavedProject`.
    pub(crate) project_path: Option<PathBuf>,
}

/// Where the exported work comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportSource {
    /// Whatever is currently loaded/edited in the Editor (in memory).
    CurrentEditor,
    /// A saved scene project file (`.sofedit.json`).
    SavedProject,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Png,
            video_kind: ExportVideoKind::Mp4,
            jpg_quality: 92,
            layers: ExportLayers::default(),
            source: ExportSource::CurrentEditor,
            project_path: None,
        }
    }
}

/// A frame-capture export in progress. Frames are rendered on the GL thread
/// (inside the egui paint callback) one per `update`, then encoded with ffmpeg.
pub(crate) struct ExportJob {
    pub(crate) format: ExportFormat,
    pub(crate) video_kind: ExportVideoKind,
    pub(crate) jpg_quality: u8,
    pub(crate) res_w: u32,
    pub(crate) res_h: u32,
    pub(crate) fps: u32,
    /// Frames still to capture (timeline frame numbers).
    pub(crate) frames: Vec<i32>,
    /// Index of the next frame in `frames` to capture.
    pub(crate) next: usize,
    /// `captures_done()` value when this job started (to count relative progress).
    pub(crate) capture_base: u64,
    /// Where PNG frames are written.
    pub(crate) frames_dir: PathBuf,
    /// Saved frame file paths, in order.
    pub(crate) written: Vec<PathBuf>,
    /// For single-image exports, the target frame number.
    pub(crate) single_frame: i32,
    /// Fixed camera to reapply each frame when there are no camera keyframes,
    /// so the export keeps the exact framing the user set in the Editor.
    pub(crate) frozen_camera: Option<CameraKeyframe>,
    /// True once all frames are captured and encoding should start.
    pub(crate) done_capturing: bool,
    /// Timeline audio clips mixed into a video export.
    pub(crate) audio: Vec<audio::MixInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewerTab {
    /// User's asset library (extracted models + user folders) with 3D preview.
    Library,
    /// Filterable explorer of the cloned VPK, to extract assets into the library.
    BrowseVpk,
    /// VPK clone / asset folder configuration (moved here from Settings).
    Sources,
    /// Game sounds and character dialogue (listen, extract, send to the Editor).
    Sounds,
}

/// Category filter for the library and VPK explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibCategory {
    /// The heroes the user has imported, one card each (skins live in the inspector).
    Roster,
    All,
    Heroes,
    Maps,
    Props,
    Particles,
    Animations,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VpkFilterKind {
    Heroes,
    Maps,
    Props,
    Particles,
    Animations,
    All,
}

#[derive(Clone)]
pub(crate) enum VpkPreviewReady {
    Glb(PathBuf),
    Particle(LocalParticleAsset),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum AnimFilterKind {
    All,
    Idle,
    Move,
    Ability,
    Ui,
    Dash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsCategory {
    #[default]
    General,
    Appearance,
    PathsAndTools,
    Updates,
    PatchNotes,
    Shortcuts,
    About,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
#[allow(dead_code)]
pub(crate) struct UpdateCheckPayload {
    pub(crate) ok: bool,
    pub(crate) update_available: bool,
    pub(crate) current_version: String,
    pub(crate) current_sha: String,
    pub(crate) latest_version: String,
    pub(crate) latest_sha: String,
    pub(crate) tag: String,
    pub(crate) release_name: String,
    pub(crate) prerelease: bool,
    pub(crate) published_at: String,
    pub(crate) html_url: String,
    pub(crate) download_url: String,
    pub(crate) asset_name: String,
    pub(crate) size_bytes: u64,
    pub(crate) body: String,
    pub(crate) message: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[allow(dead_code)]
pub(crate) struct LocalBuildInfo {
    #[serde(default)]
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) commit: String,
    #[serde(default)]
    pub(crate) channel: String,
    #[serde(default)]
    pub(crate) branch: String,
    #[serde(default)]
    pub(crate) built_at: String,
}

#[derive(Default)]
pub(crate) struct SharedState {
    pub(crate) busy: bool,
    pub(crate) status: String,
    /// Optional 0.0..=1.0 progress for long-running VPK extraction / cloning jobs.
    pub(crate) progress: Option<f32>,
    pub(crate) progress_label: String,
    pub(crate) logs: Vec<String>,
    pub(crate) vpk_entries: Vec<String>,
    pub(crate) vpk_particles: Vec<String>,
    pub(crate) local_glbs: Vec<PathBuf>,
    pub(crate) local_maps: Vec<PathBuf>,
    pub(crate) local_particles: Vec<LocalParticleAsset>,
    pub(crate) scenes: Vec<PathBuf>,
    pub(crate) videos: Vec<PathBuf>,
    pub(crate) armatures: Vec<ArmatureInfo>,
    pub(crate) blend_animations: Vec<AnimInfo>,
    pub(crate) cloned_vpk_path: Option<String>,
    // --- Auto-Updater state ---
    pub(crate) update_checking: bool,
    pub(crate) update_applying: bool,
    pub(crate) update_check: Option<UpdateCheckPayload>,
    pub(crate) update_error: Option<String>,
    pub(crate) update_applied: Option<String>,
}

pub(crate) struct StudioApp {
    pub(crate) cfg: PathsConfig,
    pub(crate) i18n: I18n,
    pub(crate) page: WorkspacePage,
    pub(crate) viewer_tab: ViewerTab,
    pub(crate) show_settings: bool,
    pub(crate) settings_cat: SettingsCategory,
    pub(crate) local_build_info: LocalBuildInfo,
    pub(crate) vpk_filter_kind: VpkFilterKind,
    pub(crate) lib_category: LibCategory,
    /// Sub-category of Library → Animations.
    pub(crate) lib_anim_source: animator::AnimSource,
    /// Source filter of the Viewer inspector's animation list.
    pub(crate) preview_anim_source: animator::AnimSource,
    pub(crate) an_panel_open: bool,
    /// Hero names and portrait textures of the Viewer's roster.
    pub(crate) roster: app::wardrobe::RosterCache,
    /// Install / update state of Source2Viewer-CLI, ffmpeg and Python.
    pub(crate) tools_ui: app::tools_ui::ToolsUi,
    pub(crate) vpk_page: usize,
    pub(crate) search_query: String,
    pub(crate) selected_vpk: Option<String>,
    #[allow(dead_code)]
    pub(crate) selected_glb: Option<PathBuf>,
    pub(crate) selected_scene: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) selected_anim: Option<String>,
    pub(crate) selected_armature: Option<String>,
    pub(crate) preview_glb: Option<PathBuf>,
    pub(crate) import_source_glb: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) anim_filter_kind: AnimFilterKind,
    #[allow(dead_code)]
    pub(crate) anim_search: String,
    pub(crate) new_scene_name: String,
    pub(crate) render_fps: u32,
    pub(crate) render_format: String,
    pub(crate) render_start: String,
    pub(crate) render_end: String,
    pub(crate) render_single_frame: String,
    pub(crate) logs_expanded: bool,
    /// File of the Editor project last saved / opened (Ctrl+S writes here).
    pub(crate) editor_project_path: Option<PathBuf>,
    /// Help → Keyboard shortcuts window.
    pub(crate) show_shortcuts: bool,
    /// Help → About window.
    pub(crate) show_about: bool,
    /// Help → Credits window.
    pub(crate) show_credits: bool,
    /// File → New project confirmation dialog.
    pub(crate) confirm_new_project: bool,
    pub(crate) last_frame: Instant,
    pub(crate) editor: EditorState,
    /// Active Animator workspace. Its state is the one being edited right now;
    /// the other open workspaces are parked in `animator_tabs`. Switching tabs
    /// swaps this in and out so every screen keeps using `self.animator`.
    pub(crate) animator: AnimatorState,
    /// All open Animator workspaces besides the active one (tab strip). Each is a
    /// separate character + its poses/animation, so the user can work on several
    /// at once. Empty on first launch (only the active workspace exists).
    pub(crate) animator_tabs: Vec<AnimatorWorkspace>,
    /// Index of the active workspace inside the full tab list (active + parked).
    pub(crate) active_animator_tab: usize,
    pub(crate) saved_custom_anims: Vec<SavedAnimEntry>,
    pub(crate) last_page: WorkspacePage,
    /// Last time the Editor was autosaved (throttle).
    pub(crate) last_editor_autosave: std::time::Instant,
    pub(crate) composition: CompositionState,
    pub(crate) export: ExportSettings,
    /// Active frame-capture export job (runs on the GL thread), if any.
    pub(crate) export_job: Option<ExportJob>,
    pub(crate) viewport_settings: Arc<Mutex<ViewportSettings>>,
    pub(crate) viewport_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Dedicated 3D renderer/state for Composition Texture Studio & 3D Paint.
    /// Completely separate from Editor so backgrounds are never loaded or shared.
    pub(crate) paint_settings: Arc<Mutex<ViewportSettings>>,
    pub(crate) paint_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Model currently loaded inside Composition's 3D Paint viewport.
    pub(crate) paint_glb: Option<PathBuf>,
    /// Independent renderer/state for the Viewer library preview. Kept separate
    /// so previewing assets never changes the model loaded in the Editor.
    pub(crate) preview_settings: Arc<Mutex<ViewportSettings>>,
    pub(crate) preview_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Asset currently previewed in the Viewer library (Viewer-only).
    pub(crate) library_preview_glb: Option<PathBuf>,
    /// Particle currently previewed in the Viewer library (`LibCategory::Particles` / `All`).
    pub(crate) library_preview_particle: Option<LocalParticleAsset>,
    /// Independent renderer/state for the VPK Explorer right-side live preview.
    pub(crate) vpk_preview_settings: Arc<Mutex<ViewportSettings>>,
    pub(crate) vpk_preview_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    pub(crate) vpk_preview_target: Option<String>,
    pub(crate) vpk_preview_gen: u64,
    pub(crate) vpk_preview_loading: Option<String>,
    pub(crate) vpk_preview_error: Option<String>,
    pub(crate) vpk_preview_particle: Option<LocalParticleAsset>,
    pub(crate) vpk_preview_async: Arc<Mutex<Option<(u64, String, Result<VpkPreviewReady, String>)>>>,
    /// Cached egui sprite texture handle for particle thumbnails in Library / VPK Explorer.
    pub(crate) particle_sprite_thumb: Option<(PathBuf, egui::TextureHandle)>,
    /// Saved Composition texture presets for `library_preview_glb` (varies per hero).
    pub(crate) library_hero_textures: Vec<composition::TextureLibraryEntry>,
    /// Active texture preset slug being previewed in Viewer Library (`None` = Original).
    pub(crate) library_active_preset_slug: Option<String>,
    /// Transient status line for Viewer Library texture import (message, is_error).
    pub(crate) library_status: Option<(String, bool)>,
    /// Deferred Editor background from startup autosave (loaded only when entering Editor).
    pub(crate) pending_editor_bg: Option<(BackgroundKind, Option<PathBuf>)>,
    /// Application brand icon texture (from `studio/icons/sof_icon.png`).
    pub(crate) app_icon_tex: Option<egui::TextureHandle>,
    /// Auto-frame the character's face once this GLB finishes async loading in Face Editor.
    pub(crate) pending_face_focus_glb: Option<PathBuf>,
    /// Inline collapsible Deadlock visual style tuner bar in the viewport header.
    pub(crate) show_deadlock_style_bar: bool,
    /// Active Composition sub-section (Textures / Backgrounds).
    pub(crate) comp_section: CompositionSection,
    /// Animator → Physics: cloth settings of the Animator's model.
    pub(crate) anim_physics: app::animator_physics::AnimatorPhysicsUi,
    /// Composition → Mod export settings and last result.
    pub(crate) mod_export: app::mod_export_ui::ModExportUi,
    /// Composition → Model: geometry editor.
    pub(crate) model_editor: app::model_editor::ModelEditorUi,
    /// Characters library → Skin from Blender (.blend → mod VPK → skin).
    pub(crate) blend_skin: app::blend_skin_ui::BlendSkinUi,
    /// Audio output (sound previews + Editor timeline audio).
    pub(crate) audio: audio::engine::AudioEngine,
    /// Game sounds / dialogue browser (Viewer → Sounds, Editor → Audio).
    pub(crate) sounds: app::audio_browser::SoundBrowser,
    /// Every model / VFX of the game VPK for the Library (`Game (VPK)` source).
    pub(crate) game_catalog: app::game_catalog::GameCatalog,
    /// Background Builder state + its own dedicated renderer (never Editor's).
    pub(crate) bg_builder: backgrounds::BackgroundBuilderState,
    pub(crate) bg_settings: Arc<Mutex<ViewportSettings>>,
    pub(crate) bg_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Color page grade + UI state.
    pub(crate) color: color::ColorState,
    /// 3D map whose lights must be copied into Lights once it finishes loading.
    pub(crate) pending_map_setup: Option<PathBuf>,
    /// Editor → Library (thumbnail grid + background thumbnail renderer).
    pub(crate) library: app::asset_library::LibraryState,
    pub(crate) state: Arc<Mutex<SharedState>>,
}

pub(crate) const APP_ICON_PNG: &[u8] = include_bytes!("../icons/sof_icon.png");

pub(crate) fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

pub(crate) fn load_app_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture("sof_app_icon", color_image, egui::TextureOptions::LINEAR))
}

/// Development aid: `SOF_START_PAGE=editor|animator|composition|model|color|export`
/// opens the app on that page (default: Home); `model` is Composition → Model,
/// with `SOF_START_MODEL=<glb>` as the model picked.
fn start_page_from_env() -> WorkspacePage {
    match std::env::var("SOF_START_PAGE").unwrap_or_default().to_ascii_lowercase().as_str() {
        "editor" => WorkspacePage::Editor,
        "animator" => WorkspacePage::Animator,
        "composition" | "model" => WorkspacePage::Composition,
        "color" => WorkspacePage::Color,
        "export" => WorkspacePage::Export,
        "viewer" => WorkspacePage::Viewer,
        _ => WorkspacePage::Home,
    }
}

pub(crate) fn init_studio_renderer(
    gl: Option<&Arc<eframe::glow::Context>>,
    render_mode: RenderMode,
    label: &str,
    state: &Arc<Mutex<SharedState>>,
) -> (Arc<Mutex<ViewportSettings>>, Option<Arc<Mutex<ViewportRenderer>>>) {
    let settings = Arc::new(Mutex::new(ViewportSettings {
        render_mode,
        bg_kind: BackgroundKind::None,
        use_map_lights: false,
        use_editor_channels: false,
        show_grid: true,
        ..ViewportSettings::default()
    }));
    let renderer = gl.and_then(|ctx_gl| match ViewportRenderer::new(ctx_gl, Arc::clone(&settings)) {
        Ok(r) => Some(Arc::new(Mutex::new(r))),
        Err(err) => {
            state.lock().unwrap().logs.push(format!("{label} init error: {err}"));
            None
        }
    });
    (settings, renderer)
}

pub(crate) fn handle_orbit_pan_zoom(ui: &egui::Ui, response: &egui::Response, vp: &mut ViewportSettings) {
    if response.dragged() {
        let delta = response.drag_delta();
        let shift = ui.input(|i| i.modifiers.shift);
        let pan_btn = response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle);
        if shift || pan_btn {
            let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
            let dx = -delta.x * 0.003 * vp.distance;
            vp.pan_x += right.x * dx;
            vp.pan_z += right.z * dx;
            vp.pan_y += delta.y * 0.003 * vp.distance;
        } else {
            vp.yaw -= delta.x * 0.012;
            vp.pitch = (vp.pitch + delta.y * 0.012).clamp(-1.35, 1.35);
        }
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll.abs() > 0.1 {
            vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.15, 1500.0);
        }
    }
}

pub(crate) fn vpk_entry_matches_filter(entry: &str, kind: &VpkFilterKind) -> bool {
    let low = entry.replace('\\', "/").to_lowercase();
    let is_hero_path = low.contains("/heroes/")
        || low.contains("/heroes_")
        || low.starts_with("models/heroes");
    match kind {
        VpkFilterKind::Heroes => {
            low.ends_with(".vmdl_c") && is_hero_path && !low.contains("props")
        }
        VpkFilterKind::Maps => {
            low.starts_with("maps/") || low.ends_with(".vmap_c") || low.ends_with(".vwrld_c")
        }
        VpkFilterKind::Props => {
            low.ends_with(".vmdl_c") && (!is_hero_path || low.contains("props"))
        }
        VpkFilterKind::Particles => low.ends_with(".vpcf_c"),
        VpkFilterKind::Animations => {
            low.ends_with(".vanim_c")
                || low.ends_with(".vagrp_c")
                || low.ends_with(".vseq_c")
                || (low.contains("/animations/") && !low.ends_with(".vpcf_c"))
        }
        VpkFilterKind::All => true,
    }
}

impl StudioApp {
    pub(crate) fn new(egui_ctx: &egui::Context, gl: Option<&Arc<eframe::glow::Context>>, mut cfg: PathsConfig) -> Self {
        theme::install_fonts(egui_ctx);
        theme::apply_theme(egui_ctx, theme::index_of(&cfg.theme));
        if cfg.deadlock_dir.is_empty() {
            cfg.deadlock_dir = Path::new(&cfg.deadlock_vpk)
                .ancestors()
                .nth(3)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
        }
        let root = PathBuf::from(&cfg.project_root);
        cleanup_old_updater_files(&root);
        let local_build_info = read_local_build_info(&root);
        let i18n = I18n::load(&root, &cfg.language);
        let state = Arc::new(Mutex::new(SharedState {
            status: i18n.t("status_ready"),
            ..Default::default()
        }));

        let viewport_settings = Arc::new(Mutex::new(ViewportSettings::default()));
        let viewport_renderer = gl.and_then(|gl| {
            match ViewportRenderer::new(gl, Arc::clone(&viewport_settings)) {
                Ok(r) => Some(Arc::new(Mutex::new(r))),
                Err(err) => {
                    state.lock().unwrap().logs.push(format!("3D Viewport init error: {}", err));
                    None
                }
            }
        });

        // Separate studio renderers (Viewer Library preview, Composition Paint 3D, VPK Explorer preview).
        let (preview_settings, preview_renderer) =
            init_studio_renderer(gl, RenderMode::Shaded, "Preview viewport", &state);
        let (paint_settings, paint_renderer) =
            init_studio_renderer(gl, RenderMode::Deadlock, "Paint viewport", &state);
        let (vpk_preview_settings, vpk_preview_renderer) =
            init_studio_renderer(gl, RenderMode::Deadlock, "VPK preview viewport", &state);
        let (bg_settings, bg_renderer) =
            init_studio_renderer(gl, RenderMode::Deadlock, "Background Builder viewport", &state);
        let (thumb_settings, thumb_renderer) =
            init_studio_renderer(gl, RenderMode::Deadlock, "Thumbnail renderer", &state);

        let mut app = Self {
            render_fps: cfg.default_fps,
            cfg,
            i18n,
            page: start_page_from_env(),
            viewer_tab: ViewerTab::Library,
            show_settings: false,
            settings_cat: SettingsCategory::General,
            local_build_info,
            vpk_filter_kind: VpkFilterKind::Heroes,
            lib_category: LibCategory::Roster,
            lib_anim_source: Default::default(),
            preview_anim_source: Default::default(),
            an_panel_open: true,
            roster: Default::default(),
            tools_ui: Default::default(),
            vpk_page: 0,
            search_query: String::new(),
            selected_vpk: None,
            selected_glb: None,
            selected_scene: None,
            selected_anim: None,
            selected_armature: None,
            preview_glb: None,
            import_source_glb: None,
            anim_filter_kind: AnimFilterKind::All,
            anim_search: String::new(),
            new_scene_name: String::new(),
            render_format: "mp4".to_string(),
            render_start: String::new(),
            render_end: String::new(),
            render_single_frame: String::new(),
            logs_expanded: false,
            editor_project_path: None,
            show_shortcuts: false,
            show_about: false,
            show_credits: false,
            confirm_new_project: false,
            last_frame: Instant::now(),
            editor: EditorState::default(),
            animator: AnimatorState::default(),
            animator_tabs: Vec::new(),
            active_animator_tab: 0,
            saved_custom_anims: Vec::new(),
            last_page: WorkspacePage::Viewer,
            last_editor_autosave: std::time::Instant::now(),
            composition: CompositionState::default(),
            export: ExportSettings::default(),
            export_job: None,
            viewport_settings,
            viewport_renderer,
            paint_settings,
            paint_renderer,
            paint_glb: std::env::var_os("SOF_START_MODEL").map(PathBuf::from),
            preview_settings,
            preview_renderer,
            library_preview_glb: None,
            library_preview_particle: None,
            vpk_preview_settings,
            vpk_preview_renderer,
            vpk_preview_target: None,
            vpk_preview_gen: 0,
            vpk_preview_loading: None,
            vpk_preview_error: None,
            vpk_preview_particle: None,
            vpk_preview_async: Arc::new(Mutex::new(None)),
            particle_sprite_thumb: None,
            library_hero_textures: Vec::new(),
            library_active_preset_slug: None,
            library_status: None,
            pending_editor_bg: None,
            app_icon_tex: load_app_icon_texture(egui_ctx),
            pending_face_focus_glb: None,
            show_deadlock_style_bar: false,
            comp_section: CompositionSection::Model,
            anim_physics: Default::default(),
            mod_export: Default::default(),
            model_editor: Default::default(),
            blend_skin: Default::default(),
            audio: Default::default(),
            sounds: Default::default(),
            game_catalog: Default::default(),
            bg_builder: backgrounds::BackgroundBuilderState::default(),
            bg_settings,
            bg_renderer,
            color: color::ColorState::default(),
            pending_map_setup: None,
            library: app::asset_library::LibraryState::new(thumb_settings, thumb_renderer),
            state,
        };
        app.refresh_workspace();
        audio::set_project_root(&app.root());
        app.bg_builder.saved = backgrounds::list_saved_backgrounds(&app.root());
        app.color.refresh_presets(&app.root());
        // Game files are read from the clone when it exists, else from the
        // install in place (read only).
        app.sync_game_source();
        // Tools the program installed itself (tools/) are found without any PATH.
        tools::set_root(&app.root());
        app.adopt_bundled_tools(&[]);

        let first_scene = app.state.lock().unwrap().scenes.first().cloned();
        let first_glb = app.state.lock().unwrap().local_glbs.first().cloned();
        app.selected_scene = first_scene;
        app.import_source_glb = first_glb;
        // Restore the last autosaved Editor session cleanly while deferring any heavy
        // background map until the user actually enters the Editor workspace.
        let autosave = app.autosave_path();
        if autosave.is_file() {
            app.load_editor_project_from_path_inner(&autosave, true);
        }
        // Start with the Editor completely empty so launching and entering
        // the Editor is instantaneous; the user picks the first model on demand.
        app
    }

}

fn main() -> eframe::Result<()> {
    let cfg = load_paths_config();
    use app::splash::{BootApp, MAIN_MIN_SIZE, MAIN_SIZE, SPLASH_SIZE};
    // The splash opens small and frameless, then becomes the main window.
    let splash = app::splash::enabled();
    let mut viewport = if splash {
        egui::ViewportBuilder::default().with_inner_size(SPLASH_SIZE).with_decorations(false)
    } else {
        egui::ViewportBuilder::default().with_inner_size(MAIN_SIZE).with_min_inner_size(MAIN_MIN_SIZE).with_maximized(true)
    }
    .with_title("SourceOpenFilm");
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        centered: splash,
        ..Default::default()
    };

    eframe::run_native(
        "SourceOpenFilm",
        options,
        Box::new(move |cc| Ok(Box::new(BootApp::new(cc, cfg, splash)))),
    )
}

#[cfg(test)]
mod tool_check_tests {
    use super::*;

    #[test]
    fn rank_map_files_puts_full_map_first_and_drops_stubs() {
        let dir = std::env::temp_dir().join(format!("sof_maptest_{}", std::process::id()));
        let map_dir = dir.join("dl_hideout");
        fs::create_dir_all(&map_dir).unwrap();

        let full = map_dir.join("dl_hideout.glb"); // full baked map (name == folder)
        let world = map_dir.join("world.glb"); // another big world glb
        let prop = map_dir.join("n0_some_prop_0.glb"); // a real fragment
        let stub = map_dir.join("48364_tiny_trigger.glb"); // invisible stub

        fs::write(&full, vec![0u8; 50_000]).unwrap();
        fs::write(&world, vec![0u8; 80_000]).unwrap();
        fs::write(&prop, vec![0u8; 10_000]).unwrap();
        fs::write(&stub, vec![0u8; 240]).unwrap();

        let ranked = rank_map_files(vec![prop.clone(), stub.clone(), world.clone(), full.clone()]);

        // The sub-4KB trigger stub is filtered out.
        assert!(!ranked.contains(&stub), "stub glb should be dropped");
        assert_eq!(ranked.len(), 3);
        // The glb named after the folder (the full baked map) ranks first even
        // though world.glb is larger.
        assert_eq!(ranked[0], full, "full map must be first");
        // Remaining renderable fragments follow by descending size.
        assert_eq!(ranked[1], world);
        assert_eq!(ranked[2], prop);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_tool_status_handles_missing_and_path_bins() {
        let root = Path::new(if cfg!(target_os = "windows") { r"C:\" } else { "/tmp" });

        // Empty and clearly-absent paths are never ready on any platform.
        assert!(!check_tool_status("", root).is_ready());
        let missing = if cfg!(target_os = "windows") {
            r"C:\nonexistent\sourceopenfilm_missing_bin.exe"
        } else {
            "/nonexistent/sourceopenfilm_missing_bin"
        };
        assert!(!check_tool_status(missing, root).is_ready());

        // A bare name on PATH and an explicit absolute path, both resolved per-OS.
        #[cfg(windows)]
        {
            assert!(check_tool_status("cmd", root).is_ready());
            let comspec = std::env::var("ComSpec")
                .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".to_string());
            assert!(check_tool_status(&comspec, root).is_ready());
        }
        #[cfg(not(windows))]
        {
            assert!(check_tool_status("sh", root).is_ready());
            assert!(check_tool_status("/bin/sh", root).is_ready());
        }
    }

    #[test]
    fn app_icon_decodes_to_rgba() {
        let icon = load_window_icon().expect("embedded sof_icon.png must decode");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }

    #[test]
    fn place_at_camera_keeps_camera_fixed_and_centers_model() {
        let base = glam::Vec3::new(0.0, 1.0, 0.0);
        let pan = [142.0, 18.0, -55.0];
        let yaw = 0.75_f32;
        let pitch = 0.22_f32;
        let dist = 95.0_f32; // Far camera inside a massive map like dl_midtown
        let dir = glam::Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos());
        let cam_before = base + glam::Vec3::from(pan) + dir * dist;

        let local_center = glam::Vec3::new(0.0, 0.95, 0.0);
        let rot = glam::Quat::from_rotation_y(1.1);
        let scl = 1.25_f32;
        let (char_pos, new_pan, new_dist) =
            compute_place_at_camera(pan, yaw, pitch, dist, local_center, 1.1 * scl, rot, scl);

        let new_target = base + glam::Vec3::from(new_pan);
        let cam_after = new_target + dir * new_dist;
        // Camera lens MUST NOT move by even a millimeter!
        assert!((cam_after - cam_before).length() < 1e-4, "cam moved: {:?} vs {:?}", cam_before, cam_after);
        // Model visual center MUST land dead-center at `new_target`!
        let model_world_center = glam::Vec3::from(char_pos) + rot * (local_center * scl);
        assert!((model_world_center - new_target).length() < 1e-4);
        // Distance should be comfortably framed right in front of the camera (2.8..7.5m).
        assert!((2.8..=7.5).contains(&new_dist), "unexpected dist: {new_dist}");

        // When already close (dist = 4.0), target & distance stay completely unchanged.
        let (cp2, pan2, d2) =
            compute_place_at_camera(pan, yaw, pitch, 4.0, local_center, 1.1, rot, 1.0);
        assert!((d2 - 4.0).abs() < 1e-5);
        assert!((glam::Vec3::from(pan2) - glam::Vec3::from(pan)).length() < 1e-4);
        let mc2 = glam::Vec3::from(cp2) + rot * local_center;
        assert!((mc2 - (base + glam::Vec3::from(pan))).length() < 1e-4);
    }

    #[test]
    fn paths_config_defaults_and_update_payload_deserialize() {
        let legacy_json = r#"{
            "project_root": ".",
            "deadlock_vpk": "./vpk_mirror/game/citadel/pak01_dir.vpk",
            "deadlock_vpk_readonly": true,
            "source2viewer_cli": "./tools/source2viewer/Source2Viewer-CLI",
            "blender": "blender",
            "ffmpeg": "ffmpeg",
            "default_fps": 30,
            "default_render_engine": "BLENDER_EEVEE"
        }"#;
        let cfg: PathsConfig = serde_json::from_str(legacy_json).expect("legacy config deserializes");
        assert_eq!(cfg.update_channel, "release");
        assert_eq!(cfg.theme, "aurora");
        assert_eq!(cfg.language, "en");

        let upd_json = r#"{
            "ok": true,
            "update_available": true,
            "current_version": "0.1.0",
            "latest_version": "0.1.1",
            "tag": "beta",
            "release_name": "SourceOpenFilm v0.1.1-beta",
            "prerelease": true,
            "download_url": "https://example.invalid/SourceOpenFilm-linux-x64.tar.gz",
            "asset_name": "SourceOpenFilm-linux-x64.tar.gz",
            "size_bytes": 12345678
        }"#;
        let upd: UpdateCheckPayload = serde_json::from_str(upd_json).unwrap();
        assert!(upd.update_available);
        assert!(upd.prerelease);
        assert_eq!(upd.latest_version, "0.1.1");
        assert_eq!(upd.tag, "beta");
    }

    #[test]
    fn vpk_and_library_filters_match_props_particles_maps_and_windows_paths() {
        // VPK Explorer filters
        assert!(vpk_entry_matches_filter("models/heroes_staging/haze/haze.vmdl_c", &VpkFilterKind::Heroes));
        assert!(!vpk_entry_matches_filter("models/heroes_staging/haze/haze.vmdl_c", &VpkFilterKind::Props));
        assert!(vpk_entry_matches_filter("models/props/barrel_01.vmdl_c", &VpkFilterKind::Props));
        assert!(vpk_entry_matches_filter("models/weapons/revolver.vmdl_c", &VpkFilterKind::Props));
        assert!(vpk_entry_matches_filter("models/heroes_staging/ghost/ghost_props_fx_model.vmdl_c", &VpkFilterKind::Props));
        assert!(vpk_entry_matches_filter("particles/abilities/abrams/abrams_charge.vpcf_c", &VpkFilterKind::Particles));
        assert!(!vpk_entry_matches_filter("particles/abilities/abrams/abrams_charge.vpcf_c", &VpkFilterKind::Props));
        assert!(vpk_entry_matches_filter("maps/dl_hideout.vpk", &VpkFilterKind::Maps));

        // Library category filters (Linux & Windows separators)
        assert!(StudioApp::glb_matches_category(Path::new("/a/assets/props/barrel_01/barrel_01.glb"), LibCategory::Props));
        assert!(StudioApp::glb_matches_category(Path::new("C:\\assets\\props\\barrel_01\\barrel_01.glb"), LibCategory::Props));
        assert!(!StudioApp::glb_matches_category(Path::new("C:\\assets\\heroes\\haze\\haze.glb"), LibCategory::Props));
        assert!(StudioApp::glb_matches_category(Path::new("C:\\assets\\heroes\\haze\\haze.glb"), LibCategory::Heroes));
        assert!(StudioApp::glb_matches_category(Path::new("C:\\assets\\maps\\dl_hideout\\dl_hideout.glb"), LibCategory::Maps));
    }

    #[test]
    fn parse_particle_json_value_parses_defaults_and_fields() {
        let val = serde_json::json!({
            "name": "abrams_charge",
            "vpk_path": "particles/abilities/abrams/abrams_charge.vpcf_c",
            "color": [0.2, 0.8, 0.4],
            "radius": 0.25,
            "max_particles": 64,
            "rate": 40.0,
            "gravity": -1.2,
            "lifetime": 2.0,
            "additive": false
        });
        let p = LocalParticleAsset::parse_from_json(&val, "fallback", PathBuf::from("/tmp/none"));
        assert_eq!(p.name, "abrams_charge");
        assert_eq!(p.count, 64);
        assert!(!p.additive);
        assert!((p.scale - 0.25).abs() < 1e-4);
    }
}
