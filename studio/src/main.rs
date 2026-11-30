mod animator;
mod composition;
mod editor;
mod i18n;
mod icons;
mod theme;
mod viewport3d;

use icons::Icon;

use animator::{
    custom_anims_dir, delete_custom_animation, draw_animator_left_panel, draw_animator_timeline,
    import_custom_animation_file as import_sofanim_file, import_custom_animation_json,
    is_facial_bone, matches_animator_bone_group, save_custom_animation, scan_custom_animations,
    AnimatorAction, AnimatorState, AnimatorSubTab, SavedAnimEntry,
};
use composition::{draw_composition_page, CompositionAction, CompositionState};
use editor::{
    draw_editor_bottom_panel, draw_editor_left_panel, CameraKeySpec, CameraKeyframe, EditorAction,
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
    BackgroundKind, DeadlockStyle, FacePinGroup, PaintRequest, ParticleEmitter, RenderMode,
    ViewportRenderer, ViewportSettings,
};

#[derive(Debug, Clone, Deserialize, Serialize)]
struct PathsConfig {
    project_root: String,
    #[serde(default)]
    deadlock_dir: String,
    deadlock_vpk: String,
    deadlock_vpk_readonly: bool,
    #[serde(default = "default_vpk_mode")]
    vpk_mode: String,
    source2viewer_cli: String,
    blender: String,
    ffmpeg: String,
    default_fps: u32,
    default_render_engine: String,
    #[serde(default = "default_lang")]
    language: String,
    /// Selected UI theme id (see `theme::THEMES`). Defaults to "dark".
    #[serde(default = "default_theme")]
    theme: String,
    /// Auto-update channel: "release" (Main / Releases only) or "beta" (Beta + Main / PreRelease + Release).
    #[serde(default = "default_update_channel")]
    update_channel: String,
    /// Extra folders the user added with their own models/animations. These are
    /// scanned into the Viewer library alongside `assets/`.
    #[serde(default)]
    user_folders: Vec<String>,
}

fn default_lang() -> String {
    "en".to_string()
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_update_channel() -> String {
    "release".to_string()
}

fn default_vpk_mode() -> String {
    "direct_readonly".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct AnimInfo {
    name: String,
    start: i32,
    end: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct ArmatureInfo {
    name: String,
    active_action: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct AnimListPayload {
    armatures: Vec<ArmatureInfo>,
    actions: Vec<AnimInfo>,
}

/// DaVinci Resolve style bottom switcher: Viewer, Composition, Animator, Editor and Export.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WorkspacePage {
    Viewer,
    Animator,
    Editor,
    Composition,
    Export,
}

/// What the Export page produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    /// Current timeline frame as a lossless PNG (native quality).
    Png,
    /// Current timeline frame as a JPG (for social media).
    Jpg,
    /// The whole timeline as a video (container chosen by `ExportVideoKind`).
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportVideoKind {
    Mp4,
    Mov,
    Webm,
}

/// Per-export layer visibility. Disabled layers are skipped during bake/render.
#[derive(Debug, Clone, Copy)]
struct ExportLayers {
    background: bool,
    custom_lights: bool,
    particles: bool,
    post_fx: bool,
    camera_keyframes: bool,
}

impl Default for ExportLayers {
    fn default() -> Self {
        Self {
            background: true,
            custom_lights: true,
            particles: true,
            post_fx: true,
            camera_keyframes: true,
        }
    }
}

/// All user choices for a single export.
#[derive(Debug, Clone)]
struct ExportSettings {
    format: ExportFormat,
    video_kind: ExportVideoKind,
    jpg_quality: u8,
    layers: ExportLayers,
    /// Source of the export: the live Editor state, or a saved `.sofedit.json`.
    source: ExportSource,
    /// Chosen saved project when `source == SavedProject`.
    project_path: Option<PathBuf>,
}

/// Where the exported work comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportSource {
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
struct ExportJob {
    format: ExportFormat,
    video_kind: ExportVideoKind,
    jpg_quality: u8,
    res_w: u32,
    res_h: u32,
    fps: u32,
    /// Frames still to capture (timeline frame numbers).
    frames: Vec<i32>,
    /// Index of the next frame in `frames` to capture.
    next: usize,
    /// `captures_done()` value when this job started (to count relative progress).
    capture_base: u64,
    /// Where PNG frames are written.
    frames_dir: PathBuf,
    /// Saved frame file paths, in order.
    written: Vec<PathBuf>,
    /// For single-image exports, the target frame number.
    single_frame: i32,
    /// Fixed camera to reapply each frame when there are no camera keyframes,
    /// so the export keeps the exact framing the user set in the Editor.
    frozen_camera: Option<CameraKeyframe>,
    /// True once all frames are captured and encoding should start.
    done_capturing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ViewerTab {
    /// User's asset library (extracted models + user folders) with 3D preview.
    Library,
    /// Filterable explorer of the cloned VPK, to extract assets into the library.
    BrowseVpk,
    /// VPK clone / asset folder configuration (moved here from Settings).
    Sources,
}

/// Category filter for the library and VPK explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibCategory {
    All,
    Heroes,
    Maps,
    Props,
    Particles,
    Animations,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VpkFilterKind {
    Heroes,
    Maps,
    Props,
    Animations,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
enum AnimFilterKind {
    All,
    Idle,
    Move,
    Ability,
    Ui,
    Dash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsCategory {
    #[default]
    General,
    PathsAndTools,
    Updates,
    PatchNotes,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
#[allow(dead_code)]
struct UpdateCheckPayload {
    ok: bool,
    update_available: bool,
    current_version: String,
    current_sha: String,
    latest_version: String,
    latest_sha: String,
    tag: String,
    release_name: String,
    prerelease: bool,
    published_at: String,
    html_url: String,
    download_url: String,
    asset_name: String,
    size_bytes: u64,
    body: String,
    message: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[allow(dead_code)]
struct LocalBuildInfo {
    #[serde(default)]
    version: String,
    #[serde(default)]
    commit: String,
    #[serde(default)]
    channel: String,
    #[serde(default)]
    branch: String,
    #[serde(default)]
    built_at: String,
}

#[derive(Default)]
struct SharedState {
    busy: bool,
    status: String,
    /// Optional 0.0..=1.0 progress for long-running VPK extraction / cloning jobs.
    progress: Option<f32>,
    progress_label: String,
    logs: Vec<String>,
    vpk_entries: Vec<String>,
    vpk_particles: Vec<String>,
    local_glbs: Vec<PathBuf>,
    local_maps: Vec<PathBuf>,
    scenes: Vec<PathBuf>,
    videos: Vec<PathBuf>,
    armatures: Vec<ArmatureInfo>,
    blend_animations: Vec<AnimInfo>,
    cloned_vpk_path: Option<String>,
    // --- Auto-Updater state ---
    update_checking: bool,
    update_applying: bool,
    update_check: Option<UpdateCheckPayload>,
    update_error: Option<String>,
    update_applied: Option<String>,
}

struct StudioApp {
    cfg: PathsConfig,
    i18n: I18n,
    page: WorkspacePage,
    viewer_tab: ViewerTab,
    show_settings: bool,
    settings_cat: SettingsCategory,
    local_build_info: LocalBuildInfo,
    vpk_filter_kind: VpkFilterKind,
    lib_category: LibCategory,
    vpk_page: usize,
    search_query: String,
    selected_vpk: Option<String>,
    #[allow(dead_code)]
    selected_glb: Option<PathBuf>,
    selected_scene: Option<PathBuf>,
    #[allow(dead_code)]
    selected_anim: Option<String>,
    selected_armature: Option<String>,
    preview_glb: Option<PathBuf>,
    import_source_glb: Option<PathBuf>,
    #[allow(dead_code)]
    anim_filter_kind: AnimFilterKind,
    #[allow(dead_code)]
    anim_search: String,
    new_scene_name: String,
    render_fps: u32,
    render_format: String,
    render_start: String,
    render_end: String,
    render_single_frame: String,
    logs_expanded: bool,
    last_frame: Instant,
    editor: EditorState,
    animator: AnimatorState,
    saved_custom_anims: Vec<SavedAnimEntry>,
    last_page: WorkspacePage,
    /// Last time the Editor was autosaved (throttle).
    last_editor_autosave: std::time::Instant,
    composition: CompositionState,
    export: ExportSettings,
    /// Active frame-capture export job (runs on the GL thread), if any.
    export_job: Option<ExportJob>,
    viewport_settings: Arc<Mutex<ViewportSettings>>,
    viewport_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Dedicated 3D renderer/state for Composition Texture Studio & 3D Paint.
    /// Completely separate from Editor so backgrounds are never loaded or shared.
    paint_settings: Arc<Mutex<ViewportSettings>>,
    paint_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Model currently loaded inside Composition's 3D Paint viewport.
    paint_glb: Option<PathBuf>,
    /// Independent renderer/state for the Viewer library preview. Kept separate
    /// so previewing assets never changes the model loaded in the Editor.
    preview_settings: Arc<Mutex<ViewportSettings>>,
    preview_renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// Asset currently previewed in the Viewer library (Viewer-only).
    library_preview_glb: Option<PathBuf>,
    /// Saved Composition texture presets for `library_preview_glb` (varies per hero).
    library_hero_textures: Vec<composition::TextureLibraryEntry>,
    /// Active texture preset slug being previewed in Viewer Library (`None` = Original).
    library_active_preset_slug: Option<String>,
    /// Deferred Editor background from startup autosave (loaded only when entering Editor).
    pending_editor_bg: Option<(BackgroundKind, Option<PathBuf>)>,
    /// Application brand icon texture (from `studio/icons/sof_icon.png`).
    app_icon_tex: Option<egui::TextureHandle>,
    /// Auto-frame the character's face once this GLB finishes async loading in Face Editor.
    pending_face_focus_glb: Option<PathBuf>,
    /// Inline collapsible Deadlock visual style tuner bar in the viewport header.
    show_deadlock_style_bar: bool,
    state: Arc<Mutex<SharedState>>,
}

const APP_ICON_PNG: &[u8] = include_bytes!("../icons/sof_icon.png");

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn load_app_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture("sof_app_icon", color_image, egui::TextureOptions::LINEAR))
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, mut cfg: PathsConfig) -> Self {
        theme::apply_theme(&cc.egui_ctx, theme::index_of(&cfg.theme));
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
        let viewport_renderer = cc.gl.as_ref().and_then(|gl| {
            match ViewportRenderer::new(gl, Arc::clone(&viewport_settings)) {
                Ok(r) => Some(Arc::new(Mutex::new(r))),
                Err(err) => {
                    state.lock().unwrap().logs.push(format!("3D Viewport init error: {}", err));
                    None
                }
            }
        });

        // Separate renderer for the Viewer library preview (independent of Editor).
        let preview_settings = Arc::new(Mutex::new(ViewportSettings::default()));
        let preview_renderer = cc.gl.as_ref().and_then(|gl| {
            match ViewportRenderer::new(gl, Arc::clone(&preview_settings)) {
                Ok(r) => Some(Arc::new(Mutex::new(r))),
                Err(err) => {
                    state.lock().unwrap().logs.push(format!("Preview viewport init error: {}", err));
                    None
                }
            }
        });

        // Dedicated renderer for Composition 3D Paint Studio (strictly no backgrounds).
        let paint_settings = Arc::new(Mutex::new(ViewportSettings {
            render_mode: RenderMode::Deadlock,
            bg_kind: BackgroundKind::None,
            use_map_lights: false,
            use_editor_channels: false,
            show_grid: true,
            ..ViewportSettings::default()
        }));
        let paint_renderer = cc.gl.as_ref().and_then(|gl| {
            match ViewportRenderer::new(gl, Arc::clone(&paint_settings)) {
                Ok(r) => Some(Arc::new(Mutex::new(r))),
                Err(err) => {
                    state.lock().unwrap().logs.push(format!("Paint viewport init error: {}", err));
                    None
                }
            }
        });

        let mut app = Self {
            render_fps: cfg.default_fps,
            cfg,
            i18n,
            page: WorkspacePage::Viewer,
            viewer_tab: ViewerTab::Library,
            show_settings: false,
            settings_cat: SettingsCategory::General,
            local_build_info,
            vpk_filter_kind: VpkFilterKind::Heroes,
            lib_category: LibCategory::All,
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
            last_frame: Instant::now(),
            editor: EditorState::default(),
            animator: AnimatorState::default(),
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
            paint_glb: None,
            preview_settings,
            preview_renderer,
            library_preview_glb: None,
            library_hero_textures: Vec::new(),
            library_active_preset_slug: None,
            pending_editor_bg: None,
            app_icon_tex: load_app_icon_texture(&cc.egui_ctx),
            pending_face_focus_glb: None,
            show_deadlock_style_bar: false,
            state,
        };
        app.refresh_workspace();
        // Hard safety: if a clone already exists, lock onto it immediately so no
        // code path can read the game's original files.
        app.enforce_clone_only();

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

    fn root(&self) -> PathBuf {
        PathBuf::from(&self.cfg.project_root)
    }

    /// Directory of the cloned VPK mirror inside the project.
    fn mirror_dir(&self) -> PathBuf {
        self.root().join("vpk_mirror")
    }

    /// Whether a VPK clone exists. Reading game data is only allowed through it.
    fn has_clone(&self) -> bool {
        self.mirror_dir().join("game/citadel/pak01_dir.vpk").is_file()
    }

    /// Enforce the hard safety rule: when a clone exists the app must read only
    /// from the clone, never from the game's original files. Call after any
    /// change that could affect the clone or config.
    fn enforce_clone_only(&mut self) {
        if self.has_clone() {
            let clone_vpk = self.mirror_dir().join("game/citadel/pak01_dir.vpk");
            let clone_vpk = if clone_vpk.is_file() {
                clone_vpk
            } else {
                // Fall back to any pak01_dir.vpk found under the mirror.
                self.mirror_dir().join("game/citadel/pak01_dir.vpk")
            };
            let clone_str = clone_vpk.display().to_string();
            if self.cfg.vpk_mode != "cloned_mirror" || self.cfg.deadlock_vpk != clone_str {
                self.cfg.vpk_mode = "cloned_mirror".to_string();
                self.cfg.deadlock_vpk = clone_str;
                self.save_config();
            }
        }
    }

    fn save_config(&self) {
        let cfg_path = self.root().join("config/paths.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.cfg) {
            let _ = fs::write(&cfg_path, format!("{}\n", json));
        }
    }

    fn normalized_update_channel(&self) -> &'static str {
        match self.cfg.update_channel.trim().to_ascii_lowercase().as_str() {
            "beta" | "prerelease" | "all" | "beta_main" => "beta",
            _ => "release",
        }
    }

    /// Query GitHub Releases (`scripts/update/self_update.py check`) on a background thread.
    fn check_for_updates(&self) {
        let root = self.root();
        let script = root.join("scripts/update/self_update.py");
        let channel = self.normalized_update_channel().to_string();
        let cur_ver = env!("CARGO_PKG_VERSION").to_string();
        let exe_path = std::env::current_exe().ok();
        let state = Arc::clone(&self.state);
        {
            let mut guard = state.lock().unwrap();
            if guard.update_checking || guard.update_applying {
                return;
            }
            guard.update_checking = true;
            guard.update_error = None;
            guard.status = self.i18n.t("upd_checking");
        }
        Self::push_log(&state, format!(">> Checking for updates (channel: {channel})..."));

        thread::spawn(move || {
            let mut cmd = python_command();
            cmd.arg(&script)
                .arg("check")
                .arg("--root")
                .arg(&root)
                .arg("--channel")
                .arg(&channel)
                .arg("--current-version")
                .arg(&cur_ver);
            if let Some(ref exe) = exe_path {
                cmd.arg("--exe-path").arg(exe);
            }
            let out = cmd.output();
            let mut guard = state.lock().unwrap();
            guard.update_checking = false;
            match out {
                Ok(o) if o.status.success() => {
                    let stdout = String::from_utf8_lossy(&o.stdout);
                    if let Some(json_line) = stdout.lines().find_map(|l| l.strip_prefix("UPDATE_JSON:")) {
                        match serde_json::from_str::<UpdateCheckPayload>(json_line) {
                            Ok(payload) => {
                                let msg = if payload.update_available {
                                    format!("Update available: {}", payload.release_name)
                                } else {
                                    format!("Up to date (v{})", cur_ver)
                                };
                                guard.status = msg.clone();
                                guard.logs.push(msg);
                                guard.update_check = Some(payload);
                            }
                            Err(e) => {
                                let msg = format!("Invalid update response: {e}");
                                guard.update_error = Some(msg.clone());
                                guard.status = msg;
                            }
                        }
                    } else {
                        let msg = "Update check returned empty output.".to_string();
                        guard.update_error = Some(msg.clone());
                        guard.status = msg;
                    }
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    let msg = if err.is_empty() {
                        "Update check failed.".to_string()
                    } else {
                        err
                    };
                    guard.update_error = Some(msg.clone());
                    guard.status = msg.clone();
                    guard.logs.push(format!("UPDATE ERROR: {msg}"));
                }
                Err(e) => {
                    let msg = format!("Failed launching updater: {e}");
                    guard.update_error = Some(msg.clone());
                    guard.status = msg;
                }
            }
        });
    }

    /// Download, verify SHA256, and apply the latest compatible GitHub release.
    fn apply_update(&self) {
        let root = self.root();
        let script = root.join("scripts/update/self_update.py");
        let channel = self.normalized_update_channel().to_string();
        let cur_ver = env!("CARGO_PKG_VERSION").to_string();
        let exe_path = std::env::current_exe().ok();
        let state = Arc::clone(&self.state);
        {
            let mut guard = state.lock().unwrap();
            if guard.busy || guard.update_checking || guard.update_applying {
                return;
            }
            guard.busy = true;
            guard.update_applying = true;
            guard.update_error = None;
            guard.progress = Some(0.03);
            guard.progress_label = self.i18n.t("upd_downloading");
            guard.status = self.i18n.t("upd_downloading");
        }
        Self::push_log(&state, format!(">> Applying SourceOpenFilm update (channel: {channel})..."));

        thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read};

            let mut cmd = python_command();
            cmd.arg("-u")
                .arg(&script)
                .arg("apply")
                .arg("--root")
                .arg(&root)
                .arg("--channel")
                .arg(&channel)
                .arg("--current-version")
                .arg(&cur_ver)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Some(ref exe) = exe_path {
                cmd.arg("--exe-path").arg(exe);
            }
            let child_res = cmd.spawn();
            let mut child = match child_res {
                Ok(c) => c,
                Err(e) => {
                    let mut guard = state.lock().unwrap();
                    guard.busy = false;
                    guard.update_applying = false;
                    guard.progress = None;
                    guard.update_error = Some(format!("Failed starting updater: {e}"));
                    return;
                }
            };

            let mut applied_payload: Option<UpdateCheckPayload> = None;
            if let Some(stdout) = child.stdout.take() {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(rest) = line.strip_prefix("PROGRESS:") {
                        if let Some((pct_s, lbl)) = rest.split_once(':') {
                            if let Ok(frac) = pct_s.parse::<f32>() {
                                if let Ok(mut guard) = state.lock() {
                                    guard.progress = Some(frac.clamp(0.0, 1.0));
                                    guard.progress_label = lbl.to_string();
                                }
                            }
                        }
                    } else if let Some(json_line) = line.strip_prefix("UPDATE_APPLIED:") {
                        applied_payload = serde_json::from_str::<UpdateCheckPayload>(json_line).ok();
                    } else if !line.trim().is_empty() {
                        Self::push_log(&state, line);
                    }
                }
            }
            let mut err_buf = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut err_buf);
            }
            let status = child.wait();
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            guard.update_applying = false;
            guard.progress = None;
            guard.progress_label.clear();
            match status {
                Ok(st) if st.success() => {
                    let label = applied_payload
                        .as_ref()
                        .map(|p| {
                            if !p.release_name.is_empty() {
                                p.release_name.clone()
                            } else {
                                p.latest_version.clone()
                            }
                        })
                        .unwrap_or_else(|| "latest".to_string());
                    guard.update_applied = Some(label.clone());
                    if let Some(p) = applied_payload {
                        guard.update_check = Some(UpdateCheckPayload {
                            update_available: false,
                            ..p
                        });
                    }
                    let msg = format!("Updated to {}! Restart to use the new build.", label);
                    guard.status = msg.clone();
                    guard.logs.push(msg);
                }
                _ => {
                    let msg = if err_buf.trim().is_empty() {
                        "Auto-update failed.".to_string()
                    } else {
                        err_buf.trim().to_string()
                    };
                    guard.update_error = Some(msg.clone());
                    guard.status = msg.clone();
                    guard.logs.push(format!("UPDATE ERROR: {msg}"));
                }
            }
        });
    }

    /// Spawn a fresh instance of the updated executable and close the current process.
    fn restart_application(&self, ctx: &egui::Context) {
        if let Ok(exe) = std::env::current_exe() {
            if Command::new(&exe).current_dir(self.root()).spawn().is_ok() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn draw_settings_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        let root = self.root();
        theme::card_frame().show(ui, |ui| {
            // Header with safety badge + close button
            ui.horizontal(|ui| {
                ui.add(icons::image(ctx, Icon::Settings, 18.0, theme::ACCENT_AMBER()));
                ui.heading(self.i18n.t("set_heading"));
                ui.add_space(8.0);
                let badge_key = if self.cfg.vpk_mode == "cloned_mirror" {
                    "safety_badge_cloned"
                } else {
                    "safety_badge_direct"
                };
                egui::Frame::none()
                    .fill(theme::ACCENT_GREEN().linear_multiply(0.14))
                    .stroke(egui::Stroke::new(1.0_f32, theme::ACCENT_GREEN().linear_multiply(0.5)))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(self.i18n.t(badge_key))
                                .small()
                                .color(theme::ACCENT_GREEN()),
                        );
                    });
            });
            ui.add_space(6.0);

            // Settings Category Tabs: General | Paths & Tools | Updates | Patch Notes
            ui.horizontal_wrapped(|ui| {
                for (cat, icon, key) in [
                    (SettingsCategory::General, Icon::Tune, "set_cat_general"),
                    (SettingsCategory::PathsAndTools, Icon::FolderOpen, "set_cat_paths_tools"),
                    (SettingsCategory::Updates, Icon::Update, "set_cat_updates"),
                    (SettingsCategory::PatchNotes, Icon::Article, "set_cat_patch_notes"),
                ] {
                    let active = self.settings_cat == cat;
                    let lbl = self.i18n.t(key);
                    let btn = icons::toggle_button(ctx, active, icon, &lbl);
                    if ui.add(btn).clicked() {
                        self.settings_cat = cat;
                    }
                }
            });
            ui.separator();

            egui::ScrollArea::vertical().show(ui, |ui| match self.settings_cat {
                SettingsCategory::General => {
                    ui.strong(egui::RichText::new(self.i18n.t("set_general_heading")).color(theme::ACCENT_AMBER()));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(self.i18n.t("set_default_fps"));
                        for fps in [24u32, 30, 60] {
                            ui.selectable_value(&mut self.cfg.default_fps, fps, format!("{}", fps));
                        }
                        ui.separator();
                        ui.label(self.i18n.t("set_default_engine"));
                        for eng in ["BLENDER_EEVEE", "CYCLES"] {
                            ui.selectable_value(&mut self.cfg.default_render_engine, eng.to_string(), eng);
                        }
                    });
                    ui.separator();
                    self.draw_theme_selector(ui, ctx);
                    ui.add_space(10.0);
                    if ui.add(icons::primary_button(ctx, Icon::Save, &self.i18n.t("set_btn_save"))).clicked() {
                        self.render_fps = self.cfg.default_fps;
                        self.save_config();
                        self.state.lock().unwrap().status = self.i18n.t("set_saved");
                    }
                }

                SettingsCategory::PathsAndTools => {
                    ui.strong(egui::RichText::new(self.i18n.t("set_vpk_heading")).color(theme::ACCENT_AMBER()));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("set_deadlock_dir"));
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.deadlock_dir).desired_width(480.0));
                        if ui.button(self.i18n.t("set_browse")).clicked() {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.cfg.deadlock_dir = folder.display().to_string();
                                let candidate = folder.join("game/citadel/pak01_dir.vpk");
                                if candidate.is_file() && self.cfg.vpk_mode != "cloned_mirror" {
                                    self.cfg.deadlock_vpk = candidate.display().to_string();
                                }
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("set_vpk_status"));
                        ui.monospace(&self.cfg.deadlock_vpk);
                    });
                    ui.label(egui::RichText::new(self.i18n.t("set_clone_info")).small().color(theme::TEXT_MUTED()));
                    ui.add_space(4.0);

                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(!busy, icons::accent_button(ctx, Icon::Sync, &self.i18n.t("set_btn_clone")))
                            .clicked()
                        {
                            self.clone_deadlock_vpks();
                        }
                        if ui
                            .add_enabled(!busy, icons::primary_button(ctx, Icon::Public, &self.i18n.t("sources_clone_maps")))
                            .clicked()
                        {
                            self.clone_deadlock_maps();
                        }
                        let mirror_dir = root.join("vpk_mirror");
                        if mirror_dir.exists() {
                            if ui
                                .add_enabled(!busy, icons::button(ctx, Icon::Delete, &self.i18n.t("set_btn_delete_mirror")))
                                .clicked()
                            {
                                let _ = fs::remove_dir_all(&mirror_dir);
                                self.cfg.deadlock_vpk = mirror_dir
                                    .join("game/citadel/pak01_dir.vpk")
                                    .display()
                                    .to_string();
                                self.cfg.vpk_mode = "cloned_mirror".to_string();
                                self.save_config();
                                self.refresh_workspace();
                            }
                        }
                    });
                    self.draw_inline_progress(ui);

                    ui.separator();
                    self.draw_tools_guide(ui, true);
                    ui.add_space(10.0);
                    if ui.add(icons::primary_button(ctx, Icon::Save, &self.i18n.t("set_btn_save"))).clicked() {
                        self.render_fps = self.cfg.default_fps;
                        self.save_config();
                        self.state.lock().unwrap().status = self.i18n.t("set_saved");
                    }
                }

                SettingsCategory::Updates => {
                    self.draw_updates_settings(ui, ctx, busy);
                }

                SettingsCategory::PatchNotes => {
                    self.draw_patch_notes_settings(ui, ctx);
                }
            });
        });
    }

    fn draw_updates_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        let (checking, applying, check_res, err_res, applied_res) = {
            let guard = self.state.lock().unwrap();
            (
                guard.update_checking,
                guard.update_applying,
                guard.update_check.clone(),
                guard.update_error.clone(),
                guard.update_applied.clone(),
            )
        };

        // Current installed build info card
        egui::Frame::none()
            .fill(theme::BG_PANEL())
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
            .rounding(egui::Rounding::same(8.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(icons::image(ctx, Icon::Update, 18.0, theme::ACCENT_BLUE()));
                    ui.strong(egui::RichText::new(self.i18n.t("upd_heading")).color(theme::ACCENT_AMBER()));
                });
                ui.add_space(4.0);
                let cur_ver = env!("CARGO_PKG_VERSION");
                let commit_suffix = if self.local_build_info.commit.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", self.local_build_info.commit)
                };
                ui.label(format!(
                    "{}: v{}{}",
                    self.i18n.t("upd_current_ver"),
                    cur_ver,
                    commit_suffix
                ));
                ui.add_space(8.0);

                // Channel selector: Release Only (main) vs Beta + Main (PreRelease + Release)
                ui.strong(self.i18n.t("upd_channel_label"));
                ui.label(
                    egui::RichText::new(self.i18n.t("upd_channel_hint"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.add_space(4.0);

                let prev_ch = self.normalized_update_channel().to_string();
                let mut chosen = prev_ch.clone();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(chosen == "release", self.i18n.t("upd_channel_release"))
                        .clicked()
                    {
                        chosen = "release".to_string();
                    }
                    if ui
                        .selectable_label(chosen == "beta", self.i18n.t("upd_channel_beta"))
                        .clicked()
                    {
                        chosen = "beta".to_string();
                    }
                });
                if chosen != prev_ch {
                    self.cfg.update_channel = chosen;
                    self.save_config();
                    self.check_for_updates();
                }

                ui.add_space(10.0);
                let mut trigger_check = false;
                let mut trigger_apply = false;
                let mut trigger_restart = false;

                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !busy && !checking && !applying,
                            icons::primary_button(ctx, Icon::Refresh, &self.i18n.t("upd_btn_check")),
                        )
                        .clicked()
                    {
                        trigger_check = true;
                    }
                    let has_upd = check_res.as_ref().map(|c| c.update_available).unwrap_or(false);
                    let install_lbl = if has_upd {
                        self.i18n.t("upd_btn_install")
                    } else {
                        self.i18n.t("upd_btn_reinstall")
                    };
                    let install_btn = if has_upd {
                        icons::accent_button(ctx, Icon::Download, &install_lbl)
                    } else {
                        icons::button(ctx, Icon::Download, &install_lbl)
                    };
                    if check_res.as_ref().map(|c| !c.download_url.is_empty()).unwrap_or(false)
                        && ui.add_enabled(!busy && !checking && !applying, install_btn).clicked()
                    {
                        trigger_apply = true;
                    }
                    if applied_res.is_some()
                        && ui
                            .add(icons::accent_button(ctx, Icon::Refresh, &self.i18n.t("upd_btn_restart")))
                            .clicked()
                    {
                        trigger_restart = true;
                    }
                });

                if checking || applying {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if applying {
                            self.i18n.t("upd_downloading")
                        } else {
                            self.i18n.t("upd_checking")
                        });
                    });
                    self.draw_inline_progress(ui);
                }

                if trigger_check {
                    self.check_for_updates();
                }
                if trigger_apply {
                    self.apply_update();
                }
                if trigger_restart {
                    self.restart_application(ctx);
                }
            });

        if let Some(ref err) = err_res {
            ui.add_space(8.0);
            ui.colored_label(egui::Color32::LIGHT_RED, err);
        }

        if let Some(ref rel_label) = applied_res {
            ui.add_space(8.0);
            egui::Frame::none()
                .fill(theme::ACCENT_GREEN().linear_multiply(0.14))
                .stroke(egui::Stroke::new(1.0_f32, theme::ACCENT_GREEN()))
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.colored_label(
                        theme::ACCENT_GREEN(),
                        self.i18n.tf("upd_applied_msg", "version", rel_label),
                    );
                });
        }

        if let Some(ref info) = check_res {
            ui.add_space(8.0);
            egui::Frame::none()
                .fill(theme::BG_PANEL())
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                .rounding(egui::Rounding::same(8.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    if !info.message.is_empty() && info.latest_version.is_empty() {
                        ui.label(&info.message);
                        return;
                    }
                    ui.horizontal(|ui| {
                        let status_col = if info.update_available {
                            theme::ACCENT_AMBER()
                        } else {
                            theme::ACCENT_GREEN()
                        };
                        let status_txt = if info.update_available {
                            self.i18n.t("upd_status_available")
                        } else {
                            self.i18n.t("upd_status_uptodate")
                        };
                        ui.strong(egui::RichText::new(status_txt).color(status_col));
                        let ch_tag = if info.prerelease { "Pre-Release (Beta)" } else { "Release (Main)" };
                        ui.label(egui::RichText::new(format!("· {}", ch_tag)).small().color(theme::TEXT_MUTED()));
                    });
                    ui.add_space(4.0);
                    let mb = info.size_bytes as f64 / (1024.0 * 1024.0);
                    ui.label(format!(
                        "{}  [tag: {} · {:.1} MB]",
                        info.release_name, info.tag, mb
                    ));
                    if !info.html_url.is_empty() {
                        if ui.link(&info.html_url).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(&info.html_url));
                        }
                    }
                    if !info.body.trim().is_empty() {
                        ui.separator();
                        ui.label(
                            egui::RichText::new(info.body.trim())
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    }
                });
        }
    }

    fn draw_patch_notes_settings(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.add(icons::image(ctx, Icon::Article, 18.0, theme::ACCENT_AMBER()));
            ui.strong(egui::RichText::new(self.i18n.t("pn_heading")).color(theme::ACCENT_AMBER()));
        });
        ui.label(
            egui::RichText::new(self.i18n.t("pn_subtitle"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        ui.add_space(8.0);

        let versions: [(&str, &str, &[&str]); 2] = [
            (
                "v0.1.1",
                "pn_v011_title",
                &[
                    "pn_v011_item1",
                    "pn_v011_item2",
                    "pn_v011_item3",
                    "pn_v011_item4",
                    "pn_v011_item5",
                    "pn_v011_item6",
                    "pn_v011_item7",
                ],
            ),
            (
                "v0.1.0",
                "pn_v010_title",
                &[
                    "pn_v010_item1",
                    "pn_v010_item2",
                    "pn_v010_item3",
                    "pn_v010_item4",
                ],
            ),
        ];

        for (idx, (ver, title_key, items)) in versions.iter().enumerate() {
            let accent = if idx == 0 {
                theme::ACCENT_BLUE()
            } else {
                theme::TEXT_MUTED()
            };
            egui::Frame::none()
                .fill(theme::BG_PANEL())
                .stroke(egui::Stroke::new(1.0_f32, if idx == 0 { accent } else { theme::BORDER_SUBTLE() }))
                .rounding(egui::Rounding::same(8.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new(*ver).color(accent));
                        ui.strong(self.i18n.t(title_key));
                    });
                    ui.add_space(4.0);
                    for item_key in *items {
                        ui.horizontal_top(|ui| {
                            ui.label(egui::RichText::new("•").strong().color(accent));
                            ui.label(self.i18n.t(item_key));
                        });
                    }
                });
            ui.add_space(8.0);
        }
    }

    /// Theme picker inspired by the ProyecThor selector: a responsive grid of
    /// cards, each a live miniature of the Studio window painted in that theme's
    /// own palette, with name, tag, palette dots and an Active/Apply badge.
    fn draw_theme_selector(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            let img = icons::image(ctx, Icon::LightMode, 16.0, theme::ACCENT_AMBER());
            ui.add(img);
            ui.strong(egui::RichText::new(self.i18n.t("set_appearance")).color(theme::ACCENT_AMBER()));
        });
        ui.label(
            egui::RichText::new(self.i18n.t("set_theme_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        ui.add_space(8.0);

        let active_idx = theme::index_of(&self.cfg.theme);
        let mut chosen: Option<usize> = None;

        let card_w = 188.0_f32;
        let spacing = ui.spacing().item_spacing.x;
        let avail = ui.available_width();
        let cols = ((avail + spacing) / (card_w + spacing)).floor().max(1.0) as usize;

        egui::Grid::new("sof_theme_grid")
            .spacing(egui::vec2(10.0, 10.0))
            .show(ui, |ui| {
                for (i, def) in theme::THEMES.iter().enumerate() {
                    let name = self.i18n.t(def.name_key);
                    let tag = self.i18n.t(def.tag_key);
                    if Self::theme_card(ui, &def.palette, &name, &tag, i == active_idx, &self.i18n) {
                        chosen = Some(i);
                    }
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });

        if let Some(i) = chosen {
            let id = theme::id_of(i).to_string();
            if id != self.cfg.theme {
                self.cfg.theme = id;
                theme::apply_theme(ctx, i);
                self.save_config();
            }
        }
    }

    /// Draw one theme preview card painted entirely with `p`'s colours.
    /// Returns true when clicked.
    fn theme_card(
        ui: &mut egui::Ui,
        p: &theme::Palette,
        name: &str,
        tag: &str,
        active: bool,
        i18n: &I18n,
    ) -> bool {
        let card_w = 188.0_f32;
        let card_h = 168.0_f32;
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(card_w, card_h), egui::Sense::click());
        let hovered = resp.hovered();
        let painter = ui.painter_at(rect);

        // Outer card surface uses the CURRENT theme so it blends with Settings.
        let border = if active {
            theme::ACCENT_BLUE()
        } else if hovered {
            p.accent_blue
        } else {
            theme::BORDER_SUBTLE()
        };
        painter.rect(
            rect,
            egui::Rounding::same(10.0),
            theme::BG_CARD(),
            egui::Stroke::new(if active { 2.0_f32 } else { 1.0_f32 }, border),
        );

        let pad = 8.0_f32;
        let mini = egui::Rect::from_min_size(
            rect.min + egui::vec2(pad, pad),
            egui::vec2(card_w - pad * 2.0, 96.0),
        );
        // Miniature window body (this theme's deepest background).
        painter.rect(
            mini,
            egui::Rounding::same(7.0),
            p.bg_dark,
            egui::Stroke::new(1.0_f32, p.border_subtle),
        );

        let inner = mini.shrink(5.0);
        // ── Title bar: traffic-light dots + a little toolbar pill ──
        let bar_h = 10.0_f32;
        let dot_r = 2.2_f32;
        let dot_y = inner.top() + bar_h * 0.5;
        for (k, c) in [
            egui::Color32::from_rgb(255, 95, 87),
            egui::Color32::from_rgb(254, 188, 46),
            egui::Color32::from_rgb(40, 200, 64),
        ]
        .iter()
        .enumerate()
        {
            painter.circle_filled(
                egui::pos2(inner.left() + 4.0 + k as f32 * 6.0, dot_y),
                dot_r,
                *c,
            );
        }
        // Toolbar pill (panel surface + accent chip).
        let pill = egui::Rect::from_min_size(
            egui::pos2(inner.center().x - 20.0, inner.top() + 1.5),
            egui::vec2(46.0, bar_h - 2.0),
        );
        painter.rect(pill, egui::Rounding::same(3.5), p.bg_panel, egui::Stroke::NONE);
        painter.rect_filled(
            egui::Rect::from_min_size(
                pill.min + egui::vec2(3.0, 2.0),
                egui::vec2(10.0, pill.height() - 4.0),
            ),
            egui::Rounding::same(1.5),
            p.accent_blue,
        );
        // Ready chip on the right.
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(inner.right() - 14.0, inner.top() + 2.0),
                egui::vec2(14.0, bar_h - 3.5),
            ),
            egui::Rounding::same(3.0),
            p.accent_green,
        );

        // ── Three columns: library | stanzas (with active slide) | live ──
        let body = egui::Rect::from_min_max(
            egui::pos2(inner.left(), inner.top() + bar_h + 3.0),
            inner.max,
        );
        let gap = 4.0_f32;
        let c1_w = body.width() * 0.24;
        let c3_w = body.width() * 0.28;
        let c2_w = body.width() - c1_w - c3_w - gap * 2.0;

        let col1 = egui::Rect::from_min_size(body.min, egui::vec2(c1_w, body.height()));
        let col2 = egui::Rect::from_min_size(
            egui::pos2(col1.right() + gap, body.top()),
            egui::vec2(c2_w, body.height()),
        );
        let col3 = egui::Rect::from_min_size(
            egui::pos2(col2.right() + gap, body.top()),
            egui::vec2(c3_w, body.height()),
        );
        for c in [col1, col2, col3] {
            painter.rect(c, egui::Rounding::same(4.0), p.bg_panel, egui::Stroke::NONE);
        }
        // Library rows.
        for (k, w) in [0.72_f32, 0.84, 0.66, 0.9].iter().enumerate() {
            let fill = if k == 0 { p.accent_blue } else { p.bg_widget };
            painter.rect_filled(
                egui::Rect::from_min_size(
                    col1.min + egui::vec2(3.0, 4.0 + k as f32 * 6.0),
                    egui::vec2((col1.width() - 6.0) * *w, 3.0),
                ),
                egui::Rounding::same(1.5),
                fill,
            );
        }
        // Active stanza (highlighted card) + a dim one.
        let slide = egui::Rect::from_min_size(
            col2.min + egui::vec2(3.0, 3.0),
            egui::vec2((col2.width() - 6.0) * 0.46, body.height() * 0.42),
        );
        painter.rect(
            slide,
            egui::Rounding::same(3.0),
            p.bg_card,
            egui::Stroke::new(1.2_f32, p.accent_blue),
        );
        painter.rect_filled(
            egui::Rect::from_min_size(slide.min + egui::vec2(2.0, 2.0), egui::vec2(slide.width() - 4.0, 3.0)),
            egui::Rounding::same(1.0),
            p.accent_blue,
        );
        let slide2 = egui::Rect::from_min_size(
            egui::pos2(slide.right() + 4.0, slide.top()),
            egui::vec2(slide.width(), slide.height()),
        );
        painter.rect(slide2, egui::Rounding::same(3.0), p.bg_widget, egui::Stroke::NONE);
        // Live monitor.
        let live = egui::Rect::from_min_size(
            col3.min + egui::vec2(3.0, 3.0),
            egui::vec2(col3.width() - 6.0, body.height() * 0.5),
        );
        painter.rect(
            live,
            egui::Rounding::same(3.0),
            egui::Color32::from_rgb(5, 5, 7),
            egui::Stroke::new(1.0_f32, p.accent_blue.linear_multiply(0.6)),
        );
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(live.center().x - 10.0, live.center().y - 2.0),
                egui::vec2(20.0, 2.5),
            ),
            egui::Rounding::same(1.2),
            p.text_primary,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(col3.left() + 3.0, live.bottom() + 3.0),
                egui::vec2(col3.width() - 6.0, body.bottom() - live.bottom() - 4.0),
            ),
            egui::Rounding::same(3.0),
            p.accent_amber,
        );

        // ── Footer: name + tag + palette dots ──
        let foot_y = mini.bottom() + 6.0;
        painter.text(
            egui::pos2(rect.left() + pad + 2.0, foot_y),
            egui::Align2::LEFT_TOP,
            name,
            egui::FontId::proportional(12.5),
            theme::TEXT_PRIMARY(),
        );
        painter.text(
            egui::pos2(rect.left() + pad + 2.0, foot_y + 16.0),
            egui::Align2::LEFT_TOP,
            tag,
            egui::FontId::proportional(10.0),
            theme::TEXT_MUTED(),
        );
        // Palette dots (root / panel / blue / amber).
        let dots = [p.bg_dark, p.bg_panel, p.accent_blue, p.accent_amber];
        for (k, c) in dots.iter().enumerate() {
            let cx = rect.right() - pad - 6.0 - k as f32 * 13.0;
            painter.circle(
                egui::pos2(cx, foot_y + 20.0),
                5.0,
                *c,
                egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()),
            );
        }

        // ── Active / Apply badge (top-right of the miniature) ──
        if active || hovered {
            let label = if active {
                format!("✓ {}", i18n.t("theme_active"))
            } else {
                i18n.t("theme_apply")
            };
            let galley = painter.layout_no_wrap(
                label.clone(),
                egui::FontId::proportional(9.5),
                egui::Color32::WHITE,
            );
            let bw = galley.size().x + 12.0;
            let badge = egui::Rect::from_min_size(
                egui::pos2(mini.right() - bw - 4.0, mini.top() + 4.0),
                egui::vec2(bw, 16.0),
            );
            let (bg, fg) = if active {
                (p.accent_blue, if p.is_light { egui::Color32::WHITE } else { p.accent_ink })
            } else {
                (egui::Color32::from_black_alpha(170), egui::Color32::WHITE)
            };
            painter.rect_filled(badge, egui::Rounding::same(8.0), bg);
            painter.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(9.5),
                fg,
            );
        }

        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn request_viewport_load(&self, glb: PathBuf) {
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_load(glb);
            }
        }
    }

    /// Load a model into the Viewer's independent preview renderer. Never
    /// touches the Editor's model/state and never loads any background.
    fn request_preview_load(&self, glb: PathBuf) {
        if let Ok(mut pv) = self.preview_settings.lock() {
            pv.bg_kind = BackgroundKind::None;
            pv.use_map_lights = false;
            pv.use_editor_channels = false;
        }
        if let Some(ref r) = self.preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_load(glb);
            }
        }
    }

    /// Load a model into Composition's dedicated 3D Paint renderer. Never touches
    /// the Editor viewport or loads any background.
    fn request_paint_load(&mut self, glb: PathBuf) {
        self.paint_glb = Some(glb.clone());
        self.composition.sync_to_model(Some(&glb));
        let overrides = self.composition.override_table();
        self.composition.overrides_dirty = false;
        if let Ok(mut pv) = self.paint_settings.lock() {
            pv.bg_kind = BackgroundKind::None;
            pv.use_map_lights = false;
            pv.use_editor_channels = false;
            pv.hidden_parts = self.composition.hidden_parts.clone();
        }
        if let Some(ref r) = self.paint_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.cancel_paint();
                guard.set_texture_overrides(overrides);
                guard.request_load(glb);
            }
        }
    }

    /// Refresh the cached per-hero texture library list for the currently selected Viewer Library asset.
    fn refresh_library_hero_textures(&mut self) {
        self.library_hero_textures = self
            .library_preview_glb
            .as_deref()
            .map(composition::list_hero_texture_library)
            .unwrap_or_default();
        if let Some(ref active) = self.library_active_preset_slug {
            if active != "__working_custom__"
                && !self.library_hero_textures.iter().any(|e| &e.slug == active)
            {
                self.library_active_preset_slug = None;
                if let Some(ref r) = self.preview_renderer {
                    if let Ok(mut guard) = r.lock() {
                        guard.set_texture_overrides(std::collections::HashMap::new());
                    }
                }
            }
        }
    }

    fn request_viewport_merge_anims(&self, glb: PathBuf) {
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_merge_animations(glb);
            }
        }
    }

    fn request_viewport_background(&self, kind: BackgroundKind, path: Option<PathBuf>) {
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_background(kind, path);
            }
        }
    }

    fn push_log(state: &Arc<Mutex<SharedState>>, msg: impl Into<String>) {
        if let Ok(mut guard) = state.lock() {
            guard.logs.push(msg.into());
            if guard.logs.len() > 250 {
                let drain = guard.logs.len() - 250;
                guard.logs.drain(0..drain);
            }
        }
    }

    fn reload_custom_animations(&mut self) {
        let root = self.root();
        let entries = scan_custom_animations(&root);
        let anims: Vec<viewport3d::CustomAnimation> =
            entries.iter().map(|e| e.anim.clone()).collect();
        self.saved_custom_anims = entries;
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.set_custom_animations(anims.clone());
            }
        }
        if let Some(ref r) = self.preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.set_custom_animations(anims);
            }
        }
    }

    fn refresh_workspace(&mut self) {
        refresh_workspace_state(&self.root(), &self.state);
        self.reload_custom_animations();
        // Add user-added folders (own models/animations) to the library list.
        if !self.cfg.user_folders.is_empty() {
            let mut extra: Vec<PathBuf> = Vec::new();
            for f in &self.cfg.user_folders {
                collect_files_with_ext(Path::new(f), "glb", &mut extra);
                collect_files_with_ext(Path::new(f), "gltf", &mut extra);
            }
            if !extra.is_empty() {
                if let Ok(mut guard) = self.state.lock() {
                    for p in extra {
                        if !guard.local_glbs.contains(&p) {
                            guard.local_glbs.push(p);
                        }
                    }
                    guard.local_glbs.sort();
                }
            }
        }
    }

    fn load_vpk_index(&self) {
        let script = self.root().join("scripts/extract/extract_vpk.py");
        let state = Arc::clone(&self.state);
        let msg_loading = self.i18n.t("status_loading_vpk");
        let msg_err = self.i18n.t("status_vpk_error");
        let i18n_clone = self.i18n.clone();

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = msg_loading;
        }
        Self::push_log(&state, ">> Listing resources in pak01_dir.vpk...");

        thread::spawn(move || {
            let output = python_command()
                .arg(&script)
                .arg("list")
                .arg("--ext")
                .arg("vmdl_c,vmap_c,vwrld_c,vanim_c,vagrp_c,vseq_c")
                .output();

            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match output {
                Ok(out) if out.status.success() => {
                    let text = String::from_utf8_lossy(&out.stdout);
                    let entries: Vec<String> = text
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(ToString::to_string)
                        .collect();
                    let count = entries.len();
                    guard.vpk_entries = entries;
                    guard.status = i18n_clone.tf("status_vpk_loaded", "count", count);
                    guard.logs.push(format!("OK: {} entries loaded.", count));
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).to_string();
                    guard.status = msg_err;
                    guard.logs.push(format!("ERROR: {}", err));
                }
                Err(e) => {
                    guard.status = format!("Error: {}", e);
                    guard.logs.push(format!("ERROR: {}", e));
                }
            }
        });
    }

    fn load_vpk_particles(&self) {
        let script = self.root().join("scripts/extract/parse_vpcf.py");
        let state = Arc::clone(&self.state);
        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = "Listing Deadlock VPK particles...".to_string();
        }
        Self::push_log(&state, ">> Listing .vpcf_c particles in VPK...");

        thread::spawn(move || {
            let output = python_command()
                .arg(&script)
                .arg("list")
                .output();
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match output {
                Ok(out) if out.status.success() => {
                    let entries: Vec<String> = String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(ToString::to_string)
                        .collect();
                    let n = entries.len();
                    guard.vpk_particles = entries;
                    guard.status = format!("Loaded {} VPK particles.", n);
                    guard.logs.push(format!("OK: {} .vpcf_c particles indexed.", n));
                }
                Ok(out) => {
                    guard.status = "Error listing VPK particles.".to_string();
                    guard.logs.push(format!("ERROR: {}", String::from_utf8_lossy(&out.stderr)));
                }
                Err(e) => {
                    guard.status = format!("Error: {}", e);
                }
            }
        });
    }

    fn extract_vpk_particle(&self, vpcf_path: String) {
        let script = self.root().join("scripts/extract/parse_vpcf.py");
        let state = Arc::clone(&self.state);
        let vp_settings = Arc::clone(&self.viewport_settings);
        let end_frame = self.editor.total_frames.max(60);
        let char_pos = self.editor.char_pos;

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = format!("Extracting particle {}...", vpcf_path);
        }
        Self::push_log(&state, format!(">> Extracting VPK particle: {}", vpcf_path));

        thread::spawn(move || {
            let output = python_command()
                .arg(&script)
                .arg("extract")
                .arg(&vpcf_path)
                .output();

            let mut ok_name: Option<String> = None;
            let mut err_msg: Option<String> = None;
            match output {
                Ok(out) if out.status.success() => {
                    let text = String::from_utf8_lossy(&out.stdout);
                    if let Some(json_line) = text.lines().find_map(|l| l.strip_prefix("PARTICLE_JSON:")) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_line) {
                            let col = val
                                .get("color")
                                .and_then(|c| c.as_array())
                                .map(|a| {
                                    [
                                        a.first().and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                        a.get(1).and_then(|v| v.as_f64()).unwrap_or(0.7) as f32,
                                        a.get(2).and_then(|v| v.as_f64()).unwrap_or(0.3) as f32,
                                    ]
                                })
                                .unwrap_or([1.0, 0.72, 0.35]);
                            let name = val
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("vpk_particle")
                                .to_string();
                            let emitter = ParticleEmitter {
                                name: name.clone(),
                                vpk_path: Some(vpcf_path.clone()),
                                sprite_png: val
                                    .get("sprite_png")
                                    .and_then(|v| v.as_str())
                                    .map(ToString::to_string),
                                enabled: true,
                                pos: [char_pos[0], char_pos[1] + 1.0, char_pos[2]],
                                color: col,
                                scale: val.get("radius").and_then(|v| v.as_f64()).unwrap_or(0.14) as f32,
                                count: (val.get("max_particles").and_then(|v| v.as_u64()).unwrap_or(40) as u32)
                                    .clamp(8, 220),
                                speed: (val.get("rate").and_then(|v| v.as_f64()).unwrap_or(20.0) as f32 * 0.08)
                                    .clamp(0.4, 5.0),
                                gravity: val.get("gravity").and_then(|v| v.as_f64()).unwrap_or(-0.5) as f32,
                                lifetime: val.get("lifetime").and_then(|v| v.as_f64()).unwrap_or(1.6) as f32,
                                spread: 0.75,
                                additive: val.get("additive").and_then(|v| v.as_bool()).unwrap_or(true),
                                start_frame: 1,
                                end_frame,
                            };
                            vp_settings.lock().unwrap().particles.push(emitter);
                            ok_name = Some(name);
                        } else {
                            err_msg = Some("Failed parsing PARTICLE_JSON".to_string());
                        }
                    } else {
                        err_msg = Some("No PARTICLE_JSON returned".to_string());
                    }
                }
                Ok(out) => {
                    err_msg = Some(String::from_utf8_lossy(&out.stderr).to_string());
                }
                Err(e) => {
                    err_msg = Some(format!("{}", e));
                }
            }

            let mut guard = state.lock().unwrap();
            guard.busy = false;
            if let Some(n) = ok_name {
                guard.status = format!("Added VPK particle: {}", n);
                guard.logs.push(format!("OK: Added particle '{}'", n));
            } else {
                guard.status = "Failed adding VPK particle.".to_string();
                if let Some(err) = err_msg {
                    guard.logs.push(format!("ERROR: {}", err));
                }
            }
        });
    }

    fn run_extract(&self, vpk_path: String, also_create_scene: bool, open_after: bool) {
        let root = self.root();
        let extract_script = root.join("scripts/extract/extract_vpk.py");
        let import_script = root.join("scripts/blender/import_glb.py");
        let preview_script = root.join("addon/sourceopenfilm/open_preview.py");
        let blender_bin = self.cfg.blender.clone();
        let engine = self.cfg.default_render_engine.clone();
        let fps = self.render_fps;
        let scene_name_hint = self.new_scene_name.trim().to_string();
        let status_msg = self.i18n.tf("status_extracting", "target", &vpk_path);
        let status_scene = self.i18n.t("status_creating_scene");
        let state = Arc::clone(&self.state);
        let vp_renderer = self.viewport_renderer.clone();

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg.clone();
            guard.progress = Some(0.02);
            guard.progress_label = "Starting extraction…".to_string();
        }
        Self::push_log(&state, format!(">> Extracting '{}'...", vpk_path));

        thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read};

            let child_res = python_command()
                .arg("-u")
                .arg(&extract_script)
                .arg("extract")
                .arg(&vpk_path)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();

            let mut child = match child_res {
                Ok(c) => c,
                Err(e) => {
                    let mut guard = state.lock().unwrap();
                    guard.busy = false;
                    guard.progress = None;
                    guard.progress_label.clear();
                    guard.status = format!("Error: {}", e);
                    guard.logs.push(format!("ERROR: {}", e));
                    return;
                }
            };

            // Drain stderr on a tiny helper thread so large error output never blocks the pipe.
            let stderr_handle = child.stderr.take().map(|mut err_pipe| {
                thread::spawn(move || {
                    let mut buf = String::new();
                    let _ = err_pipe.read_to_string(&mut buf);
                    buf
                })
            });

            let mut glb_path: Option<PathBuf> = None;
            if let Some(stdout) = child.stdout.take() {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(rest) = line.strip_prefix("PROGRESS:") {
                        if let Some((pct_s, msg)) = rest.split_once(':') {
                            if let Ok(pct) = pct_s.trim().parse::<f32>() {
                                if let Ok(mut guard) = state.lock() {
                                    guard.progress = Some(pct.clamp(0.0, 1.0));
                                    guard.progress_label = msg.trim().to_string();
                                    guard.status = format!("{} — {}", status_msg, msg.trim());
                                }
                            }
                        }
                        continue;
                    }
                    if let Some(p) = line.strip_prefix("GLB_OK:") {
                        glb_path = Some(PathBuf::from(p.trim()));
                    }
                    if !line.trim().is_empty() {
                        Self::push_log(&state, line);
                    }
                }
            }

            let exit_ok = child.wait().map(|s| s.success()).unwrap_or(false);
            let stderr_text = stderr_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();

            if !exit_ok {
                let mut guard = state.lock().unwrap();
                guard.busy = false;
                guard.progress = None;
                guard.progress_label.clear();
                guard.status = "Extraction error.".to_string();
                if !stderr_text.trim().is_empty() {
                    guard.logs.push(format!("ERROR: {}", stderr_text.trim()));
                }
                return;
            }

            let Some(glb) = glb_path else {
                let mut guard = state.lock().unwrap();
                guard.busy = false;
                guard.progress = None;
                guard.progress_label.clear();
                guard.status = "No .glb/.gltf generated.".to_string();
                return;
            };

            if let Some(ref r) = vp_renderer {
                if let Ok(mut rg) = r.lock() {
                    rg.request_load(glb.clone());
                }
            }

            if also_create_scene {
                let base_name = if scene_name_hint.is_empty() {
                    glb.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("scene")
                        .to_string()
                } else {
                    sanitize_snake(&scene_name_hint)
                };
                let blend_out = root
                    .join("scenes/projects")
                    .join(format!("{}_{}.blend", chrono_like_date(), base_name));

                if let Ok(mut guard) = state.lock() {
                    guard.status = status_scene;
                }
                Self::push_log(&state, format!(">> Importing into Blender: {}", blend_out.display()));

                let b_out = Command::new(&blender_bin)
                    .arg("--background")
                    .arg("--python")
                    .arg(&import_script)
                    .arg("--")
                    .arg("--glb")
                    .arg(&glb)
                    .arg("--out")
                    .arg(&blend_out)
                    .arg("--fps")
                    .arg(fps.to_string())
                    .arg("--engine")
                    .arg(&engine)
                    .output();

                match b_out {
                    Ok(out) if out.status.success() => {
                        Self::push_log(&state, format!("BLEND_OK: {}", blend_out.display()));
                        if open_after {
                            let _ = Command::new(&blender_bin)
                                .arg(&blend_out)
                                .arg("--python")
                                .arg(&preview_script)
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .spawn();
                        }
                    }
                    Ok(out) => {
                        Self::push_log(
                            &state,
                            format!("Blender ERROR: {}", String::from_utf8_lossy(&out.stderr)),
                        );
                    }
                    Err(e) => {
                        Self::push_log(&state, format!("Failed launching Blender: {}", e));
                    }
                }
            }

            refresh_workspace_state(&root, &state);
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            guard.progress = None;
            guard.progress_label.clear();
            guard.status = format!("Ready: {}", glb.display());
        });
    }

    #[allow(dead_code)]
    fn create_scene_from_glb(&self, glb: PathBuf, open_after: bool) {
        let root = self.root();
        let import_script = root.join("scripts/blender/import_glb.py");
        let preview_script = root.join("addon/sourceopenfilm/open_preview.py");
        let blender_bin = self.cfg.blender.clone();
        let engine = self.cfg.default_render_engine.clone();
        let fps = self.render_fps;
        let hint = self.new_scene_name.trim().to_string();
        let status_scene = self.i18n.t("status_creating_scene");
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_scene;
        }

        thread::spawn(move || {
            let base_name = if hint.is_empty() {
                glb.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("scene")
                    .to_string()
            } else {
                sanitize_snake(&hint)
            };
            let blend_out = root
                .join("scenes/projects")
                .join(format!("{}_{}.blend", chrono_like_date(), base_name));

            let out = Command::new(&blender_bin)
                .arg("--background")
                .arg("--python")
                .arg(&import_script)
                .arg("--")
                .arg("--glb")
                .arg(&glb)
                .arg("--out")
                .arg(&blend_out)
                .arg("--fps")
                .arg(fps.to_string())
                .arg("--engine")
                .arg(&engine)
                .output();

            refresh_workspace_state(&root, &state);
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match out {
                Ok(o) if o.status.success() => {
                    guard.status = format!("Scene created: {}", blend_out.display());
                    guard.logs.push(format!("BLEND_OK: {}", blend_out.display()));
                    if open_after {
                        let _ = Command::new(&blender_bin)
                            .arg(&blend_out)
                            .arg("--python")
                            .arg(&preview_script)
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    }
                }
                Ok(o) => {
                    guard.status = "Error creating .blend scene.".to_string();
                    guard
                        .logs
                        .push(format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)));
                }
                Err(e) => {
                    guard.status = format!("Failed launching Blender: {}", e);
                }
            }
        });
    }

    #[allow(dead_code)]
    fn scan_scene_animations(&self, blend_path: PathBuf) {
        let root = self.root();
        let anim_script = root.join("scripts/blender/animations.py");
        let blender_bin = self.cfg.blender.clone();
        let status_scan = self.i18n.t("status_scanning_anims");
        let i18n_clone = self.i18n.clone();
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_scan;
        }
        Self::push_log(&state, format!(">> Scanning animations in {}...", blend_path.display()));

        thread::spawn(move || {
            let out = Command::new(&blender_bin)
                .arg("--background")
                .arg(&blend_path)
                .arg("--python")
                .arg(&anim_script)
                .arg("--")
                .arg("list")
                .output();

            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match out {
                Ok(o) if o.status.success() => {
                    let stdout = String::from_utf8_lossy(&o.stdout);
                    if let Some(json_line) = stdout.lines().find_map(|l| l.strip_prefix("ANIM_JSON:")) {
                        if let Ok(payload) = serde_json::from_str::<AnimListPayload>(json_line) {
                            let count = payload.actions.len();
                            guard.armatures = payload.armatures;
                            guard.blend_animations = payload.actions;
                            guard.status = i18n_clone.tf("status_anims_loaded", "count", count);
                            guard.logs.push(format!("OK: {} animations loaded from .blend.", count));
                            return;
                        }
                    }
                    guard.status = "Failed parsing animation list.".to_string();
                }
                Ok(o) => {
                    guard.status = "Error reading animations.".to_string();
                    guard
                        .logs
                        .push(format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)));
                }
                Err(e) => {
                    guard.status = format!("Error: {}", e);
                }
            }
        });
    }

    #[allow(dead_code)]
    fn apply_animation(&self, blend_path: PathBuf, anim_name: String, open_and_play: bool) {
        let root = self.root();
        let anim_script = root.join("scripts/blender/animations.py");
        let preview_script = root.join("addon/sourceopenfilm/open_preview.py");
        let blender_bin = self.cfg.blender.clone();
        let armature = self.selected_armature.clone();
        let status_msg = self.i18n.tf("status_applying_anim", "anim", &anim_name);
        let status_done = self.i18n.t("status_done");
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg;
        }
        Self::push_log(&state, format!(">> Applying '{}'...", anim_name));

        thread::spawn(move || {
            let mut cmd = Command::new(&blender_bin);
            cmd.arg("--background")
                .arg(&blend_path)
                .arg("--python")
                .arg(&anim_script)
                .arg("--")
                .arg("apply")
                .arg("--anim")
                .arg(&anim_name);
            if let Some(arm) = armature {
                cmd.arg("--armature").arg(arm);
            }
            let out = cmd.output();

            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match out {
                Ok(o) if o.status.success() => {
                    for arm in &mut guard.armatures {
                        arm.active_action = Some(anim_name.clone());
                    }
                    guard.status = format!("{} ({})", status_done, anim_name);
                    guard.logs.push(format!("ANIM_APPLIED: {}", anim_name));
                    if open_and_play {
                        let _ = Command::new(&blender_bin)
                            .arg(&blend_path)
                            .arg("--python")
                            .arg(&preview_script)
                            .arg("--")
                            .arg("--autoplay")
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    }
                }
                Ok(o) => {
                    guard.status = "Failed applying animation.".to_string();
                    guard
                        .logs
                        .push(format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)));
                }
                Err(e) => {
                    guard.status = format!("Error: {}", e);
                }
            }
        });
    }

    fn bake_editor_to_blend(&self, blend_path: PathBuf, open_blender: bool, render_mp4: bool) {
        let root = self.root();
        let anim_script = root.join("scripts/blender/animations.py");
        let preview_script = root.join("addon/sourceopenfilm/open_preview.py");
        let render_script = root.join("scripts/render/render_video.py");
        let blender_bin = self.cfg.blender.clone();
        let fps = self.render_fps;
        let status_msg = self.i18n.t("status_baking_editor");
        let status_done = self.i18n.t("status_done");
        let state = Arc::clone(&self.state);

        let char_center = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.character_center())
            .unwrap_or(glam::Vec3::new(0.0, 1.0, 0.0));
        let (use_custom_lights, lights, particles, post_fx, use_post_fx) = {
            let vp = self.viewport_settings.lock().unwrap();
            (
                vp.use_custom_lights,
                vp.lights.clone(),
                vp.particles.clone(),
                vp.post_fx,
                vp.use_post_fx,
            )
        };
        let cs = self.editor.char_scale.max(0.02);
        let cam_kfs: Vec<CameraKeySpec> = self
            .editor
            .camera_keyframes
            .iter()
            .map(|(&frame, k)| CameraKeySpec {
                frame,
                target: [
                    self.editor.char_pos[0] + char_center.x * cs + k.pan[0],
                    self.editor.char_pos[1] + char_center.y * cs + k.pan[1],
                    self.editor.char_pos[2] + char_center.z * cs + k.pan[2],
                ],
                yaw: k.yaw,
                pitch: k.pitch,
                distance: k.distance,
                fov_deg: k.fov_deg,
            })
            .collect();

        let spec = EditorBakeSpec {
            fps,
            clips: self.editor.clips.clone(),
            bone_keyframes: self.editor.bone_keyframes.clone(),
            facial_keyframes: self.editor.facial_keyframes.clone(),
            char_pos: self.editor.char_pos,
            char_rot_deg: self.editor.char_rot_deg,
            char_scale: self.editor.char_scale,
            hidden_parts: self.editor.hidden_parts.iter().cloned().collect(),
            bg_kind: self.editor.bg_kind,
            bg_path: self.editor.bg_path.as_ref().map(|p| p.display().to_string()),
            env_pos: self.editor.env_pos,
            env_rot_y: self.editor.env_rot_y,
            env_scale: self.editor.env_scale,
            use_custom_lights,
            lights,
            camera_keyframes: cam_kfs,
            particles,
            post_fx,
            use_post_fx,
        };
        let spec_path = root.join("logs/editor_bake_spec.json");
        let _ = fs::create_dir_all(spec_path.parent().unwrap());
        if let Ok(json) = serde_json::to_string_pretty(&spec) {
            let _ = fs::write(&spec_path, json);
        }
        let postfx_path = root.join("logs/editor_postfx.json");
        let postfx_payload = serde_json::json!({
            "enabled": use_post_fx,
            "total_frames": self.editor.total_frames,
            "fx": post_fx,
        });
        if let Ok(pjson) = serde_json::to_string_pretty(&postfx_payload) {
            let _ = fs::write(&postfx_path, pjson);
        }

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg;
        }
        Self::push_log(&state, format!(">> Baking Editor timeline -> {}", blend_path.display()));

        thread::spawn(move || {
            let out = Command::new(&blender_bin)
                .arg("--background")
                .arg(&blend_path)
                .arg("--python")
                .arg(&anim_script)
                .arg("--")
                .arg("apply-editor")
                .arg("--spec")
                .arg(&spec_path)
                .output();

            match out {
                Ok(o) if o.status.success() => {
                    Self::push_log(&state, String::from_utf8_lossy(&o.stdout).trim().to_string());
                    if open_blender {
                        let _ = Command::new(&blender_bin)
                            .arg(&blend_path)
                            .arg("--python")
                            .arg(&preview_script)
                            .arg("--")
                            .arg("--autoplay")
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    }
                    if render_mp4 {
                        if let Ok(mut guard) = state.lock() {
                            guard.status = format!("Rendering {}...", blend_path.display());
                        }
                        let mut r_cmd = python_command();
                        r_cmd
                            .arg(&render_script)
                            .arg("--blend")
                            .arg(&blend_path)
                            .arg("--fps")
                            .arg(fps.to_string())
                            .arg("--format")
                            .arg("mp4");
                        if use_post_fx {
                            r_cmd.arg("--postfx-json").arg(&postfx_path);
                        }
                        let r_out = r_cmd.output();
                        if let Ok(ro) = r_out {
                            Self::push_log(&state, String::from_utf8_lossy(&ro.stdout).trim().to_string());
                        }
                        refresh_workspace_state(&root, &state);
                    }
                    let mut guard = state.lock().unwrap();
                    guard.busy = false;
                    guard.status = status_done;
                }
                Ok(o) => {
                    let mut guard = state.lock().unwrap();
                    guard.busy = false;
                    guard.status = "Editor bake failed.".to_string();
                    guard.logs.push(format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)));
                }
                Err(e) => {
                    let mut guard = state.lock().unwrap();
                    guard.busy = false;
                    guard.status = format!("Error: {}", e);
                }
            }
        });
    }

    fn import_custom_animation_file(&mut self, anim_file: PathBuf) {
        let fname_low = anim_file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if fname_low.ends_with(".sofanim.json") || fname_low.ends_with(".json") {
            match import_sofanim_file(&self.root(), &anim_file) {
                Ok((dst, anim)) => {
                    self.reload_custom_animations();
                    Self::push_log(
                        &self.state,
                        format!(
                            ">> Imported Animator clip '{}' -> {}",
                            anim.name,
                            dst.display()
                        ),
                    );
                    self.state.lock().unwrap().status =
                        format!("Imported custom animation '{}'", anim.name);
                }
                Err(e) => {
                    Self::push_log(&self.state, format!("ERROR importing animation: {e}"));
                }
            }
            return;
        }

        let ext = anim_file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        let anim_dir = self.root().join("assets/animations");
        let _ = fs::create_dir_all(&anim_dir);
        let stored_path = if !anim_file.starts_with(&self.root()) {
            if let Some(fname) = anim_file.file_name() {
                let dest = anim_dir.join(fname);
                if fs::copy(&anim_file, &dest).is_ok() {
                    dest
                } else {
                    anim_file.clone()
                }
            } else {
                anim_file.clone()
            }
        } else {
            anim_file.clone()
        };

        if matches!(ext.as_str(), "glb" | "gltf") {
            self.request_viewport_merge_anims(stored_path.clone());
        }

        if let Some(blend_path) = self.selected_scene.clone() {
            self.import_anims_into_blend(blend_path, stored_path);
        } else {
            Self::push_log(
                &self.state,
                format!(">> Loaded custom animation into viewport: {}", stored_path.display()),
            );
        }
    }

    fn import_anims_into_blend(&self, blend_path: PathBuf, anim_file: PathBuf) {
        let root = self.root();
        let anim_script = root.join("scripts/blender/animations.py");
        let blender_bin = self.cfg.blender.clone();
        let status_msg = self.i18n.t("status_importing_anims");
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg;
        }
        Self::push_log(
            &state,
            format!(">> Importing animations from {}...", anim_file.display()),
        );

        thread::spawn(move || {
            let out = Command::new(&blender_bin)
                .arg("--background")
                .arg(&blend_path)
                .arg("--python")
                .arg(&anim_script)
                .arg("--")
                .arg("import-file")
                .arg("--file")
                .arg(&anim_file)
                .output();

            if let Ok(o) = out {
                if o.status.success() {
                    let stdout = String::from_utf8_lossy(&o.stdout);
                    Self::push_log(&state, stdout.trim().to_string());
                    let list_out = Command::new(&blender_bin)
                        .arg("--background")
                        .arg(&blend_path)
                        .arg("--python")
                        .arg(&anim_script)
                        .arg("--")
                        .arg("list")
                        .output();
                    if let Ok(lo) = list_out {
                        let ls = String::from_utf8_lossy(&lo.stdout);
                        if let Some(j) = ls.lines().find_map(|l| l.strip_prefix("ANIM_JSON:")) {
                            if let Ok(payload) = serde_json::from_str::<AnimListPayload>(j) {
                                let mut guard = state.lock().unwrap();
                                guard.armatures = payload.armatures;
                                guard.blend_animations = payload.actions;
                                guard.busy = false;
                                guard.status = format!(
                                    "Imported! Total animations: {}",
                                    guard.blend_animations.len()
                                );
                                return;
                            }
                        }
                    }
                } else {
                    Self::push_log(
                        &state,
                        format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)),
                    );
                }
            }
            refresh_workspace_state(&root, &state);
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            guard.status = "Animation import finished.".to_string();
        });
    }

    fn render_cycles_rt_snapshot(&self, blend_path: PathBuf) {
        let root = self.root();
        let anim_script = root.join("scripts/blender/animations.py");
        let blender_bin = self.cfg.blender.clone();
        let (anim_name, cur_time) = {
            let vp = self.viewport_settings.lock().unwrap();
            (vp.active_anim_name.clone(), vp.current_time)
        };
        let frame = (cur_time * self.render_fps as f32).round().max(1.0) as i32;
        let out_png = root
            .join("renders/frames")
            .join(format!("rt_snapshot_{}.png", chrono_like_stamp()));
        let _ = fs::create_dir_all(out_png.parent().unwrap());
        let status_msg = self.i18n.t("status_rt_rendering");
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg;
        }
        Self::push_log(&state, format!(">> Cycles RT snapshot -> {}", out_png.display()));

        thread::spawn(move || {
            let mut cmd = Command::new(&blender_bin);
            cmd.arg("--background")
                .arg(&blend_path)
                .arg("--python")
                .arg(&anim_script)
                .arg("--")
                .arg("rt-snapshot")
                .arg("--out")
                .arg(&out_png)
                .arg("--frame")
                .arg(frame.to_string())
                .arg("--samples")
                .arg("32");
            if let Some(a) = anim_name {
                cmd.arg("--anim").arg(a);
            }
            let out = cmd.output();
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match out {
                Ok(o) if o.status.success() && out_png.is_file() => {
                    guard.status = format!("Cycles RT frame ready: {}", out_png.display());
                    guard.logs.push(format!("RT_OK: {}", out_png.display()));
                    spawn_open_with_os(&out_png);
                }
                Ok(o) => {
                    guard.status = "Cycles RT snapshot failed.".to_string();
                    guard.logs.push(format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)));
                }
                Err(e) => {
                    guard.status = format!("Error: {}", e);
                }
            }
        });
    }

    fn cloned_map_summary(&self) -> (Vec<String>, usize) {
        let maps_dir = self.mirror_dir().join("game/citadel/maps");
        if !maps_dir.is_dir() {
            return (Vec::new(), 0);
        }
        let mut main_maps = Vec::new();
        let mut total = 0usize;
        fn walk(dir: &Path, is_root: bool, main_maps: &mut Vec<String>, total: &mut usize) {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        walk(&p, false, main_maps, total);
                    } else if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("vpk") {
                        *total += 1;
                        if is_root {
                            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                                main_maps.push(name.to_string());
                            }
                        }
                    }
                }
            }
        }
        walk(&maps_dir, true, &mut main_maps, &mut total);
        main_maps.sort();
        (main_maps, total)
    }

    fn clone_deadlock_vpks(&self) {
        self.clone_deadlock_vpks_mode(false);
    }

    fn clone_deadlock_maps(&self) {
        self.clone_deadlock_vpks_mode(true);
    }

    fn clone_deadlock_vpks_mode(&self, maps_only: bool) {
        let root = self.root();
        let mirror_root = root.join("vpk_mirror");
        let mut deadlock_dir = PathBuf::from(self.cfg.deadlock_dir.trim());
        // Guard: if `deadlock_dir` accidentally points at our own `vpk_mirror/`,
        // fall back to the default Steam Deadlock installation (read-only source).
        if deadlock_dir.starts_with(&mirror_root) || deadlock_dir == mirror_root {
            let steam_default = detect_default_deadlock_dir();
            if steam_default.join("game/citadel/pak01_dir.vpk").is_file() {
                deadlock_dir = steam_default;
            }
        }
        let status_msg = if maps_only {
            self.i18n.t("status_cloning_maps")
        } else {
            self.i18n.t("status_cloning_vpk")
        };
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg;
            guard.progress = Some(0.01);
            guard.progress_label = "Scanning VPK files…".to_string();
        }
        Self::push_log(
            &state,
            format!(
                ">> Cloning {} from {} -> {}/vpk_mirror ...",
                if maps_only { "map VPKs" } else { "VPKs + maps" },
                deadlock_dir.display(),
                root.display()
            ),
        );

        thread::spawn(move || {
            let src_game = if deadlock_dir.join("game/citadel/pak01_dir.vpk").is_file() {
                deadlock_dir.join("game")
            } else if deadlock_dir.join("citadel/pak01_dir.vpk").is_file() {
                deadlock_dir.clone()
            } else {
                let mut guard = state.lock().unwrap();
                guard.busy = false;
                guard.progress = None;
                guard.progress_label.clear();
                let msg = "Invalid Deadlock folder: game/citadel/pak01_dir.vpk not found.".to_string();
                guard.status = msg.clone();
                guard.logs.push(msg);
                return;
            };

            let dst_game = root.join("vpk_mirror/game");
            if src_game == dst_game {
                let mut guard = state.lock().unwrap();
                guard.busy = false;
                guard.progress = None;
                guard.progress_label.clear();
                let msg = "Deadlock Folder points to vpk_mirror itself. Select your Steam Deadlock folder in Settings to clone.".to_string();
                guard.status = msg.clone();
                guard.logs.push(msg);
                return;
            }

            let mut copy_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();

            if !maps_only {
                for sub in ["citadel", "core"] {
                    let sdir = src_game.join(sub);
                    let ddir = dst_game.join(sub);
                    let _ = fs::create_dir_all(&ddir);
                    if let Ok(entries) = fs::read_dir(&sdir) {
                        for entry in entries.flatten() {
                            let p = entry.path();
                            let name = entry.file_name().to_string_lossy().to_string();
                            if p.is_file() && (name.ends_with(".vpk") || name == "gameinfo.gi") {
                                copy_pairs.push((p, ddir.join(&name)));
                            }
                        }
                    }
                }
            }

            // Recursively clone ALL map VPKs under game/citadel/maps/
            // (playable maps like dl_midtown.vpk / street_test.vpk, dl_hideout.vpk,
            // hero_testing.vpk, new_player_basics.vpk, plus maps/scenes/ and maps/ui/).
            fn collect_vpks_recursive(src_dir: &Path, dst_dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
                let Ok(entries) = fs::read_dir(src_dir) else { return; };
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = entry.file_name();
                    if p.is_dir() {
                        collect_vpks_recursive(&p, &dst_dir.join(&name), out);
                    } else if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("vpk") {
                        out.push((p, dst_dir.join(&name)));
                    }
                }
            }
            let maps_src = src_game.join("citadel/maps");
            let maps_dst = dst_game.join("citadel/maps");
            let before_maps = copy_pairs.len();
            collect_vpks_recursive(&maps_src, &maps_dst, &mut copy_pairs);
            let map_count = copy_pairs.len() - before_maps;

            let total = copy_pairs.len();
            let mut copied_now = 0usize;
            for (idx, (src, dst)) in copy_pairs.iter().enumerate() {
                let fname = src.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if let Ok(mut guard) = state.lock() {
                    guard.progress = Some((idx + 1) as f32 / total.max(1) as f32);
                    guard.progress_label = format!("{}/{} {}", idx + 1, total, fname);
                }
                let need_copy = match (fs::metadata(src), fs::metadata(dst)) {
                    (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
                    _ => true,
                };
                if need_copy {
                    if let Some(parent) = dst.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if let Ok(mut guard) = state.lock() {
                        guard.status = format!(
                            "Cloning {} ({}/{}): {}",
                            if maps_only { "maps" } else { "VPKs" },
                            idx + 1,
                            total,
                            fname
                        );
                    }
                    if let Err(e) = fs::copy(src, dst) {
                        let mut guard = state.lock().unwrap();
                        guard.busy = false;
                        guard.progress = None;
                        guard.progress_label.clear();
                        guard.status = format!("Clone failed: {}", e);
                        guard.logs.push(format!("ERROR copying {}: {}", src.display(), e));
                        return;
                    }
                    copied_now += 1;
                }
            }

            let mirrored_vpk = dst_game.join("citadel/pak01_dir.vpk");
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            guard.progress = None;
            guard.progress_label.clear();
            if mirrored_vpk.is_file() {
                guard.cloned_vpk_path = Some(mirrored_vpk.display().to_string());
            }
            guard.status = if maps_only {
                format!("Map VPKs ready ({} total, {} newly copied).", map_count, copied_now)
            } else {
                format!(
                    "VPK mirror ready ({} files, incl. {} map VPKs).",
                    total, map_count
                )
            };
            guard.logs.push(format!(
                "CLONE_OK: {} ({} map VPKs, {} updated)",
                maps_dst.display(),
                map_count,
                copied_now
            ));
        });
    }

    #[allow(dead_code)]
    fn run_render(&self, blend_path: PathBuf) {
        let root = self.root();
        let script = root.join("scripts/render/render_video.py");
        let fps = self.render_fps;
        let format = self.render_format.clone();
        let start = self.render_start.trim().to_string();
        let end = self.render_end.trim().to_string();
        let single = self.render_single_frame.trim().to_string();
        let status_msg = self.i18n.tf("status_rendering", "target", blend_path.display());
        let status_done = self.i18n.t("status_render_done");
        let status_err = self.i18n.t("status_render_error");
        let state = Arc::clone(&self.state);

        {
            let mut guard = state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = status_msg;
        }
        Self::push_log(
            &state,
            format!(">> Rendering {} ({}, {} fps)...", blend_path.display(), format, fps),
        );

        thread::spawn(move || {
            let mut cmd = python_command();
            cmd.arg(&script)
                .arg("--blend")
                .arg(&blend_path)
                .arg("--fps")
                .arg(fps.to_string())
                .arg("--format")
                .arg(&format);

            if !single.is_empty() {
                cmd.arg("--single-frame").arg(&single);
            } else {
                if !start.is_empty() {
                    cmd.arg("--start").arg(&start);
                }
                if !end.is_empty() {
                    cmd.arg("--end").arg(&end);
                }
            }

            let out = cmd.output();
            refresh_workspace_state(&root, &state);

            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match out {
                Ok(o) if o.status.success() => {
                    let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    guard.status = status_done;
                    guard.logs.push(stdout);
                }
                Ok(o) => {
                    guard.status = status_err;
                    guard
                        .logs
                        .push(format!("ERROR: {}", String::from_utf8_lossy(&o.stderr)));
                }
                Err(e) => {
                    guard.status = format!("Render launch error: {}", e);
                }
            }
        });
    }

    #[allow(dead_code)]
    fn open_in_blender(&self, blend_path: &Path, autoplay: bool) {
        let preview_script = self.root().join("addon/sourceopenfilm/open_preview.py");
        let mut cmd = Command::new(&self.cfg.blender);
        cmd.arg(blend_path).arg("--python").arg(&preview_script);
        if autoplay {
            cmd.arg("--").arg("--autoplay");
        }
        let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        Self::push_log(
            &self.state,
            format!(">> Opening Blender: {}", blend_path.display()),
        );
    }

    fn open_with_system(&self, path: &Path) {
        spawn_open_with_os(path);
    }

    fn draw_viewport_panel(&mut self, ui: &mut egui::Ui, busy: bool, editor_mode: bool) {
        theme::card_frame().show(ui, |ui| {
            let mut trigger_cycles = false;
            let (channel_gizmos, loading_channels) = if editor_mode {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| (r.projected_channel_gizmos(), r.loading_channel_names()))
                    .unwrap_or_default()
            } else {
                (Vec::new(), Vec::new())
            };
            let mut switched_channel_id: Option<u64> = None;
            let mut req_place_at_cam = false;

            {
                let mut vp = self.viewport_settings.lock().unwrap();
                ui.horizontal(|ui| {
                    ui.strong(egui::RichText::new(self.i18n.t("vp_title")).color(theme::ACCENT_AMBER()));
                    if editor_mode {
                        if let Some(ch) = self.editor.channels.get(self.editor.active_channel) {
                            let col = editor::EditorState::channel_color(self.editor.active_channel);
                            ui.label(egui::RichText::new(format!("· {}", ch.name)).strong().color(col));
                        }
                        if let Some(ref p) = self.editor.active_model_glb {
                            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                            ui.label(egui::RichText::new(format!("({})", name)).small().color(theme::TEXT_MUTED()));
                        }
                    } else if let Some(ref p) = vp.loaded_glb {
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                        ui.label(egui::RichText::new(format!("· {}", name)).color(theme::TEXT_MUTED()));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ctx = ui.ctx().clone();
                        if ui.add(icons::small_button(&ctx, Icon::Refresh, &self.i18n.t("vp_reset"))).clicked() {
                            vp.yaw = 0.45;
                            vp.pitch = 0.18;
                            vp.pan_x = 0.0;
                            vp.pan_y = 0.0;
                            vp.pan_z = 0.0;
                        }
                        if ui.button(self.i18n.t("vp_back")).clicked() {
                            vp.yaw = std::f32::consts::PI;
                            vp.pitch = 0.15;
                        }
                        if ui.button(self.i18n.t("vp_side")).clicked() {
                            vp.yaw = std::f32::consts::FRAC_PI_2;
                            vp.pitch = 0.15;
                        }
                        if ui.button(self.i18n.t("vp_front")).clicked() {
                            vp.yaw = 0.0;
                            vp.pitch = 0.15;
                        }
                        if ui.add(icons::small_toggle_button(&ctx, vp.auto_rotate, Icon::Rotate360, &self.i18n.t("vp_autorotate"))).clicked() {
                            vp.auto_rotate = !vp.auto_rotate;
                        }
                        if ui.add(icons::small_toggle_button(&ctx, vp.show_skeleton, Icon::AccessibilityNew, &self.i18n.t("vp_skeleton"))).clicked() {
                            vp.show_skeleton = !vp.show_skeleton;
                        }
                        if ui.add(icons::small_toggle_button(&ctx, vp.show_grid, Icon::GridOn, &self.i18n.t("vp_grid"))).clicked() {
                            vp.show_grid = !vp.show_grid;
                        }
                        if editor_mode {
                            if ui
                                .add(icons::small_button(&ctx, Icon::CenterFocusStrong, &self.i18n.t("ed_place_at_cam_btn")))
                                .on_hover_text(self.i18n.t("ed_place_at_cam_hint"))
                                .clicked()
                            {
                                req_place_at_cam = true;
                            }
                            if ui
                                .add(icons::small_toggle_button(
                                    &ctx,
                                    self.editor.move_model_mode,
                                    Icon::OpenWith,
                                    &self.i18n.t("ed_move_3d_btn"),
                                ))
                                .on_hover_text(self.i18n.t("ed_move_3d_hint"))
                                .clicked()
                            {
                                self.editor.move_model_mode = !self.editor.move_model_mode;
                            }
                        }
                    });
                });

                ui.horizontal_wrapped(|ui| {
                    let ctx = ui.ctx().clone();
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Deadlock, self.i18n.t("vp_mode_deadlock"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::RaytracedLook, self.i18n.t("vp_mode_rt"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Shaded, self.i18n.t("vp_mode_shaded"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Clay, self.i18n.t("vp_mode_clay"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Unlit, self.i18n.t("vp_mode_unlit"));
                    if vp.render_mode == RenderMode::Deadlock {
                        ui.separator();
                        if ui.add(icons::small_toggle_button(&ctx, self.show_deadlock_style_bar, Icon::Tune, &self.i18n.t("dl_style_btn"))).clicked() {
                            self.show_deadlock_style_bar = !self.show_deadlock_style_bar;
                        }
                    }
                    if self.selected_scene.is_some() {
                        ui.separator();
                        if ui
                            .add_enabled(!busy, icons::accent_button(&ctx, Icon::AutoAwesome, &self.i18n.t("vp_btn_cycles_rt")))
                            .clicked()
                        {
                            trigger_cycles = true;
                        }
                    }
                });

                if vp.render_mode == RenderMode::Deadlock && self.show_deadlock_style_bar {
                    egui::Frame::none()
                        .fill(theme::BG_DARK())
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                        .rounding(egui::Rounding::same(5.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(self.i18n.t("dl_shadow_tint")).small());
                                ui.color_edit_button_rgb(&mut vp.deadlock_style.shadow_tint);
                                ui.separator();
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.ramp_softness)
                                        .prefix(format!("{} ", self.i18n.t("dl_ramp_short")))
                                        .speed(0.01)
                                        .range(0.05..=0.90),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.rim_intensity)
                                        .prefix(format!("{} ", self.i18n.t("dl_rim_short")))
                                        .speed(0.02)
                                        .range(0.0..=2.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.spec_cutoff)
                                        .prefix(format!("{} ", self.i18n.t("dl_spec_short")))
                                        .speed(0.01)
                                        .range(0.05..=0.95),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.outline_strength)
                                        .prefix(format!("{} ", self.i18n.t("dl_outline_short")))
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.bloom_strength)
                                        .prefix(format!("{} ", self.i18n.t("dl_bloom_short")))
                                        .speed(0.01)
                                        .range(0.0..=0.80),
                                );
                                ui.separator();
                                for (pid, pkey) in [
                                    ("classic", "dl_preset_classic"),
                                    ("hideout_warm", "dl_preset_hideout"),
                                    ("noir_comic", "dl_preset_noir"),
                                ] {
                                    if ui.small_button(self.i18n.t(pkey)).clicked() {
                                        vp.deadlock_style = DeadlockStyle::preset(pid);
                                    }
                                }
                            });
                        });
                }

                if !editor_mode {
                    ui.horizontal(|ui| {
                        let play_lbl = if vp.playing {
                            self.i18n.t("vp_pause")
                        } else {
                            self.i18n.t("vp_play")
                        };
                        if ui.add(theme::primary_button(&play_lbl)).clicked() {
                            vp.playing = !vp.playing;
                        }
                        ui.label(self.i18n.t("vp_speed"));
                        for spd in [0.25_f32, 0.5, 1.0, 1.5] {
                            ui.selectable_value(&mut vp.speed, spd, format!("{}x", spd));
                        }
                        ui.separator();
                        let dur = vp.anim_duration.max(0.01);
                        ui.add(
                            egui::Slider::new(&mut vp.current_time, 0.0..=dur)
                                .suffix("s")
                                .max_decimals(2),
                        );
                    });
                }

                if let Some(ref err) = vp.load_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, err);
                }

                let avail = ui.available_size();
                let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - 22.0).max(200.0));
                let (rect, response) = ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

                // In the Editor, frame the render to the project aspect
                // (16:9 by default) with letterbox bars so what you see
                // matches what you export.
                let render_rect = if editor_mode {
                    let target_aspect =
                        self.editor.res_w as f32 / self.editor.res_h.max(1) as f32;
                    fit_aspect_rect(rect, target_aspect)
                } else {
                    rect
                };

                // Helper to hit-test Editor 3D channels in screen coordinates.
                let hit_channel_at = |pos: egui::Pos2| -> Option<u64> {
                    if !editor_mode || !render_rect.contains(pos) || channel_gizmos.is_empty() {
                        return None;
                    }
                    let nx = (pos.x - render_rect.left()) / render_rect.width().max(1.0);
                    let ny = (pos.y - render_rect.top()) / render_rect.height().max(1.0);
                    let pad_x = 12.0 / render_rect.width().max(1.0);
                    let pad_y = 12.0 / render_rect.height().max(1.0);
                    let mut best: Option<(bool, f32, u64)> = None;
                    for g in &channel_gizmos {
                        let inside = nx >= g.min_x - pad_x
                            && nx <= g.max_x + pad_x
                            && ny >= g.min_y - pad_y
                            && ny <= g.max_y + pad_y;
                        if !inside {
                            continue;
                        }
                        let prefer_small = !g.is_large_env;
                        let better = match best {
                            None => true,
                            Some((prev_small, prev_d, _)) => {
                                (prefer_small && !prev_small)
                                    || (prefer_small == prev_small && g.depth < prev_d)
                            }
                        };
                        if better {
                            best = Some((prefer_small, g.depth, g.id));
                        }
                    }
                    best.map(|(_, _, id)| id)
                };

                let alt_held = ui.input(|i| i.modifiers.alt);
                let shift_held = ui.input(|i| i.modifiers.shift);
                let move_drag_active = editor_mode
                    && response.dragged_by(egui::PointerButton::Primary)
                    && (self.editor.move_model_mode || alt_held);

                // Grabbing any model in Move Mode (or Alt+Drag) immediately selects it!
                if editor_mode
                    && (self.editor.move_model_mode || alt_held)
                    && response.drag_started_by(egui::PointerButton::Primary)
                {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some(hit_id) = hit_channel_at(pos) {
                            if self.editor.switch_channel_by_id(hit_id) {
                                switched_channel_id = Some(hit_id);
                            }
                        }
                    }
                }

                // Single click on any 3D model selects its channel instantly (ZERO reload!).
                if editor_mode && response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some(hit_id) = hit_channel_at(pos) {
                            if self.editor.switch_channel_by_id(hit_id) {
                                switched_channel_id = Some(hit_id);
                            }
                        }
                    }
                }

                if move_drag_active {
                    let delta = response.drag_delta();
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let forward = glam::Vec3::new(-vp.yaw.sin(), 0.0, -vp.yaw.cos());
                    let speed = 0.0024 * vp.distance.max(0.5);
                    if shift_held {
                        self.editor.char_pos[0] += right.x * delta.x * speed;
                        self.editor.char_pos[2] += right.z * delta.x * speed;
                        self.editor.char_pos[1] -= delta.y * speed;
                    } else {
                        self.editor.char_pos[0] += right.x * delta.x * speed + forward.x * (-delta.y * speed);
                        self.editor.char_pos[2] += right.z * delta.x * speed + forward.z * (-delta.y * speed);
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if response.dragged() {
                    let delta = response.drag_delta();
                    let pan_btn = if editor_mode && self.editor.move_model_mode {
                        response.dragged_by(egui::PointerButton::Middle)
                            || (shift_held && response.dragged_by(egui::PointerButton::Secondary))
                    } else {
                        response.dragged_by(egui::PointerButton::Secondary)
                            || response.dragged_by(egui::PointerButton::Middle)
                            || shift_held
                    };
                    if pan_btn {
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
                        vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.3, 1500.0);
                    }
                }

                // WASD fly-navigation: while the LEFT mouse button is held over the
                // preview, WASD moves the camera target on the view plane and
                // Q/E (or Space/Ctrl) move it vertically. Scales with distance so
                // it stays fast on huge maps. Only active on left-hold so it never
                // fights text fields or other shortcuts.
                let lmb_down = response.dragged_by(egui::PointerButton::Primary)
                    || (response.hovered()
                        && ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)));
                if lmb_down && !ui.ctx().wants_keyboard_input() {
                    let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
                    let speed = (vp.distance.max(1.0) * 1.6) * dt;
                    let (fwd_k, back_k, left_k, right_k, up_k, down_k) = ui.input(|i| {
                        (
                            i.key_down(egui::Key::W),
                            i.key_down(egui::Key::S),
                            i.key_down(egui::Key::A),
                            i.key_down(egui::Key::D),
                            i.key_down(egui::Key::E) || i.key_down(egui::Key::Space),
                            i.key_down(egui::Key::Q) || i.modifiers.ctrl,
                        )
                    });
                    // Ground-plane forward/right derived from yaw (same basis as pan).
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let forward = glam::Vec3::new(-vp.yaw.sin(), 0.0, -vp.yaw.cos());
                    let mut mv = glam::Vec3::ZERO;
                    if fwd_k { mv += forward; }
                    if back_k { mv -= forward; }
                    if right_k { mv += right; }
                    if left_k { mv -= right; }
                    if up_k { mv.y += 1.0; }
                    if down_k { mv.y -= 1.0; }
                    if mv.length_squared() > 0.0 {
                        let mv = mv.normalize() * speed;
                        vp.pan_x += mv.x;
                        vp.pan_y += mv.y;
                        vp.pan_z += mv.z;
                        ui.ctx().request_repaint();
                    }
                }
                if response.double_clicked() && !(editor_mode && self.editor.move_model_mode) {
                    vp.yaw = 0.45;
                    vp.pitch = 0.18;
                    vp.pan_x = 0.0;
                    vp.pan_y = 0.0;
                    vp.pan_z = 0.0;
                }

                if let Some(ref renderer_arc) = self.viewport_renderer {
                    if editor_mode && render_rect != rect {
                        ui.painter().rect_filled(rect, 4.0, theme::BG_DARK());
                    }
                    let renderer = Arc::clone(renderer_arc);
                    let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                        let v = info.viewport_in_pixels();
                        if let Ok(mut guard) = renderer.lock() {
                            guard.paint(
                                painter.gl(),
                                [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                            );
                        }
                    });
                    ui.painter().add(egui::PaintCallback {
                        rect: render_rect,
                        callback: Arc::new(cb),
                    });
                    if editor_mode {
                        // Thin frame around the active 16:9 (or chosen) area.
                        ui.painter().rect_stroke(
                            render_rect,
                            0.0,
                            egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()),
                        );

                        // Video-editor style selection brackets & hover tags on 3D channels.
                        let hovered_id = response.hover_pos().and_then(&hit_channel_at);
                        if !move_drag_active {
                            if let Some(hid) = hovered_id {
                                let is_act = self.editor.active_channel_id() == Some(hid);
                                if self.editor.move_model_mode || alt_held {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                                } else if !is_act {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                            }
                        }

                        let painter = ui.painter_at(render_rect);
                        let active_id = self.editor.active_channel_id();
                        for g in &channel_gizmos {
                            if g.is_large_env {
                                continue;
                            }
                            let is_active = active_id == Some(g.id);
                            let is_hovered = hovered_id == Some(g.id);
                            let show_box = is_hovered
                                || (is_active && (self.editor.move_model_mode || move_drag_active || alt_held));
                            if !show_box {
                                continue;
                            }
                            let ch_idx = self
                                .editor
                                .channels
                                .iter()
                                .position(|c| c.id == g.id)
                                .unwrap_or(0);
                            let col = editor::EditorState::channel_color(ch_idx);
                            let x0 = render_rect.left() + g.min_x * render_rect.width();
                            let y0 = render_rect.top() + g.min_y * render_rect.height();
                            let x1 = render_rect.left() + g.max_x * render_rect.width();
                            let y1 = render_rect.top() + g.max_y * render_rect.height();
                            let box_r = egui::Rect::from_min_max(
                                egui::pos2(x0, y0),
                                egui::pos2(x1.max(x0 + 18.0), y1.max(y0 + 18.0)),
                            );
                            if is_active {
                                let arm = (box_r.width().min(box_r.height()) * 0.22).clamp(8.0, 22.0);
                                let stroke = egui::Stroke::new(2.0_f32, col);
                                // Four crisp corner brackets (video-editor layer frame)
                                painter.line_segment([box_r.left_top(), box_r.left_top() + egui::vec2(arm, 0.0)], stroke);
                                painter.line_segment([box_r.left_top(), box_r.left_top() + egui::vec2(0.0, arm)], stroke);
                                painter.line_segment([box_r.right_top(), box_r.right_top() + egui::vec2(-arm, 0.0)], stroke);
                                painter.line_segment([box_r.right_top(), box_r.right_top() + egui::vec2(0.0, arm)], stroke);
                                painter.line_segment([box_r.left_bottom(), box_r.left_bottom() + egui::vec2(arm, 0.0)], stroke);
                                painter.line_segment([box_r.left_bottom(), box_r.left_bottom() + egui::vec2(0.0, -arm)], stroke);
                                painter.line_segment([box_r.right_bottom(), box_r.right_bottom() + egui::vec2(-arm, 0.0)], stroke);
                                painter.line_segment([box_r.right_bottom(), box_r.right_bottom() + egui::vec2(0.0, -arm)], stroke);
                                // Center pivot crosshair (like video-editor layer anchor)
                                let pc = egui::pos2(
                                    render_rect.left() + g.center_x * render_rect.width(),
                                    render_rect.top() + g.center_y * render_rect.height(),
                                );
                                painter.circle_stroke(pc, 5.0, egui::Stroke::new(1.5_f32, col));
                                painter.line_segment([pc - egui::vec2(8.0, 0.0), pc + egui::vec2(8.0, 0.0)], egui::Stroke::new(1.2_f32, col));
                                painter.line_segment([pc - egui::vec2(0.0, 8.0), pc + egui::vec2(0.0, 8.0)], egui::Stroke::new(1.2_f32, col));
                            } else {
                                painter.rect_stroke(
                                    box_r,
                                    3.0,
                                    egui::Stroke::new(1.2_f32, col.linear_multiply(0.75)),
                                );
                            }
                            let tag_txt = if is_active && (self.editor.move_model_mode || move_drag_active) {
                                format!(
                                    "{}  ({:.2}, {:.2}, {:.2})",
                                    g.name,
                                    self.editor.char_pos[0],
                                    self.editor.char_pos[1],
                                    self.editor.char_pos[2]
                                )
                            } else {
                                g.name.clone()
                            };
                            let tag_w = (tag_txt.len() as f32 * 6.8 + 14.0).clamp(48.0, 260.0);
                            let tag_pos = egui::pos2(
                                (box_r.center().x - tag_w * 0.5).clamp(render_rect.left() + 4.0, (render_rect.right() - tag_w - 4.0).max(render_rect.left() + 4.0)),
                                (box_r.top() - 22.0).max(render_rect.top() + 4.0),
                            );
                            let tag_r = egui::Rect::from_min_size(tag_pos, egui::vec2(tag_w, 19.0));
                            painter.rect_filled(tag_r, 4.0, egui::Color32::from_black_alpha(195));
                            painter.rect_stroke(tag_r, 4.0, egui::Stroke::new(1.0_f32, col));
                            painter.text(
                                tag_r.center(),
                                egui::Align2::CENTER_CENTER,
                                tag_txt,
                                egui::FontId::proportional(11.0),
                                egui::Color32::WHITE,
                            );
                        }
                    }

                    // Async loading pills (never block editing or orbiting!)
                    let loading_name = if editor_mode {
                        loading_channels.first().cloned()
                    } else {
                        vp.loading_glb
                            .as_ref()
                            .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string))
                    };
                    let loading_env_name = vp
                        .loading_env
                        .as_ref()
                        .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));

                    let mut badge_y = render_rect.top() + 8.0;
                    if let Some(fname) = loading_name {
                        let txt = format!("{} {}...", self.i18n.t("vp_loading"), fname);
                        let bw = (txt.len() as f32 * 7.2 + 24.0).clamp(180.0, render_rect.width() - 16.0);
                        let badge = egui::Rect::from_min_size(
                            egui::pos2(render_rect.right() - bw - 8.0, badge_y),
                            egui::vec2(bw, 26.0),
                        );
                        ui.painter().rect_filled(badge, 5.0, egui::Color32::from_black_alpha(200));
                        ui.painter().rect_stroke(badge, 5.0, egui::Stroke::new(1.0_f32, theme::ACCENT_AMBER()));
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            egui::FontId::proportional(12.0),
                            theme::ACCENT_AMBER(),
                        );
                        badge_y += 32.0;
                    }
                    if let Some(ename) = loading_env_name {
                        let txt = format!("{} {}...", self.i18n.t("vp_loading_map"), ename);
                        let bw = (txt.len() as f32 * 7.2 + 24.0).clamp(190.0, render_rect.width() - 16.0);
                        let badge = egui::Rect::from_min_size(
                            egui::pos2(render_rect.right() - bw - 8.0, badge_y),
                            egui::vec2(bw, 26.0),
                        );
                        ui.painter().rect_filled(badge, 5.0, egui::Color32::from_black_alpha(200));
                        ui.painter().rect_stroke(badge, 5.0, egui::Stroke::new(1.0_f32, theme::ACCENT_BLUE()));
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            egui::FontId::proportional(12.0),
                            theme::ACCENT_BLUE(),
                        );
                    }

                    let any_channel_has_model = self
                        .editor
                        .channels
                        .iter()
                        .enumerate()
                        .any(|(i, c)| {
                            if i == self.editor.active_channel {
                                self.editor.active_model_glb.is_some()
                            } else {
                                c.glb.is_some()
                            }
                        });
                    if editor_mode
                        && !any_channel_has_model
                        && loading_channels.is_empty()
                        && vp.bg_kind == BackgroundKind::None
                        && vp.loading_env.is_none()
                    {
                        ui.painter().text(
                            render_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            self.i18n.t("ed_empty_viewport_hint"),
                            egui::FontId::proportional(13.5),
                            theme::TEXT_MUTED(),
                        );
                    } else if editor_mode {
                        if let Some(ref prev) = self.editor.preview_anim {
                            let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim);
                            let txt = format!(
                                "{}: {}  ({:.1}s / {:.1}s)",
                                self.i18n.t("ed_anim_preview_badge"),
                                short,
                                prev.time,
                                prev.duration
                            );
                            let pill = egui::Rect::from_min_size(
                                render_rect.left_top() + egui::vec2(8.0, 8.0),
                                egui::vec2((txt.len() as f32 * 7.0 + 20.0).min(render_rect.width() - 16.0), 24.0),
                            );
                            ui.painter().rect_filled(pill, 5.0, egui::Color32::from_black_alpha(185));
                            ui.painter().rect_stroke(
                                pill,
                                5.0,
                                egui::Stroke::new(1.0_f32, theme::ACCENT_BLUE().linear_multiply(0.8)),
                            );
                            ui.painter().text(
                                pill.left_center() + egui::vec2(8.0, 0.0),
                                egui::Align2::LEFT_CENTER,
                                txt,
                                egui::FontId::proportional(11.5),
                                egui::Color32::WHITE,
                            );
                        }
                    }
                } else {
                    ui.painter().rect_filled(rect, 6.0, theme::BG_DARK());
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        self.i18n.t("vp_empty"),
                        egui::FontId::proportional(14.0),
                        theme::TEXT_MUTED(),
                    );
                }
            }

            if switched_channel_id.is_some() {
                self.preview_glb = self.editor.active_model_glb.clone();
            }
            if req_place_at_cam {
                self.place_active_model_at_camera();
            }

            if trigger_cycles {
                if let Some(sc) = self.selected_scene.clone() {
                    self.render_cycles_rt_snapshot(sc);
                }
            }

            let hint_key = if editor_mode && self.editor.move_model_mode {
                "vp_hint_move"
            } else if editor_mode {
                "vp_hint_editor"
            } else {
                "vp_hint"
            };
            ui.label(egui::RichText::new(self.i18n.t(hint_key)).small().color(theme::TEXT_MUTED()));
        });
    }

    fn focus_camera_on_face(&mut self) {
        let (focus_off, dist) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .and_then(|r| {
                r.face_focus_offset().or_else(|| {
                    r.bone_local_offset("head")
                        .or_else(|| r.bone_local_offset("neck_0"))
                        .map(|o| (o + glam::Vec3::new(0.0, 0.04, 0.04), 0.62))
                })
            })
            .unwrap_or((glam::Vec3::new(0.0, 0.58, 0.04), 0.64));
        let mut vp = self.viewport_settings.lock().unwrap();
        vp.pan_x = focus_off.x;
        vp.pan_y = focus_off.y;
        vp.pan_z = focus_off.z;
        vp.yaw = 0.0;
        vp.pitch = 0.03;
        vp.distance = dist;
        vp.fov_deg = 34.0;
        vp.show_skeleton = false;
    }

    fn focus_camera_on_body(&mut self) {
        let mut vp = self.viewport_settings.lock().unwrap();
        vp.pan_x = 0.0;
        vp.pan_y = 0.0;
        vp.pan_z = 0.0;
        vp.yaw = 0.25;
        vp.pitch = 0.14;
        vp.distance = 2.9;
        vp.fov_deg = 42.0;
    }

    /// Interactive 3D viewport tailored for the Animator & Face Editor workspaces:
    /// direct 3D facial control pins on the character's face in Face Editor mode,
    /// clickable joint dots in Pose mode, camera-aware dragging, and auto face framing.
    fn draw_animator_viewport(&mut self, ui: &mut egui::Ui, bone_basis: &animator::BoneBasisMap) {
        let mut req_focus_face = false;
        let mut req_focus_body = false;

        theme::card_frame().show(ui, |ui| {
            let mut vp = self.viewport_settings.lock().unwrap();
            let in_face_editor = self.animator.sub_tab == AnimatorSubTab::Facial;
            ui.horizontal_wrapped(|ui| {
                let header_title = if in_face_editor {
                    self.i18n.t("an_tab_facial")
                } else {
                    self.i18n.t("an_title")
                };
                ui.strong(egui::RichText::new(header_title).color(theme::ACCENT_AMBER()));
                if let Some(pin_id) = self.animator.active_face_pin {
                    ui.colored_label(
                        theme::ACCENT_GREEN(),
                        format!("· {}", self.i18n.t(AnimatorState::face_pin_label_key(pin_id))),
                    );
                } else if let Some(ref b) = self.animator.selected_bone {
                    ui.colored_label(theme::ACCENT_GREEN(), format!("· {b}"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Deadlock, self.i18n.t("vp_mode_deadlock"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::RaytracedLook, self.i18n.t("vp_mode_rt"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Clay, self.i18n.t("vp_mode_clay"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Shaded, self.i18n.t("vp_mode_shaded"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Unlit, self.i18n.t("vp_mode_unlit"));
                    ui.separator();
                    if in_face_editor {
                        ui.toggle_value(&mut self.animator.face_mirror, self.i18n.t("an_face_mirror"));
                        ui.toggle_value(&mut self.animator.show_face_pins, self.i18n.t("an_face_pins_toggle"));
                    } else {
                        ui.toggle_value(&mut vp.show_skeleton, self.i18n.t("vp_skeleton"));
                        ui.toggle_value(&mut self.animator.show_joint_handles, self.i18n.t("an_vp_handles"));
                        ui.toggle_value(&mut self.animator.drag_rotate_bone, self.i18n.t("an_vp_drag_bone"));
                    }
                });
            });

            ui.horizontal_wrapped(|ui| {
                let ctx = ui.ctx().clone();
                let fe_lbl = self.i18n.t("an_tab_facial");
                let fe_btn = icons::toggle_button(&ctx, in_face_editor, Icon::Face, &fe_lbl);
                if ui.add(fe_btn).clicked() {
                    self.animator.sub_tab = AnimatorSubTab::Facial;
                    self.animator.show_face_pins = true;
                    req_focus_face = true;
                }
                if ui.add(icons::small_button(&ctx, Icon::CenterFocusStrong, &self.i18n.t("an_focus_face"))).clicked() {
                    req_focus_face = true;
                }
                if ui.add(icons::small_button(&ctx, Icon::Person, &self.i18n.t("an_focus_body"))).clicked() {
                    req_focus_body = true;
                }
                ui.separator();
                if ui.small_button(self.i18n.t("vp_front")).clicked() {
                    vp.yaw = 0.0;
                    vp.pitch = 0.04;
                }
                if ui.small_button(self.i18n.t("vp_side")).clicked() {
                    vp.yaw = std::f32::consts::FRAC_PI_2;
                    vp.pitch = 0.04;
                }
                if ui.small_button(self.i18n.t("vp_back")).clicked() {
                    vp.yaw = std::f32::consts::PI;
                    vp.pitch = 0.06;
                }
                ui.toggle_value(&mut vp.show_grid, self.i18n.t("vp_grid"));
                ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
            });

            let avail = ui.available_size();
            let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - 22.0).max(200.0));
            let (rect, response) =
                ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

            // Collect projected bones + 3D Face Editor control pins from the last rendered frame.
            let (proj_bones, proj_face_pins, face_basis) = self
                .viewport_renderer
                .as_ref()
                .and_then(|r| r.lock().ok())
                .map(|r| (r.projected_bones(), r.projected_face_pins(), r.face_screen_basis()))
                .unwrap_or_default();

            let face_pins_active = in_face_editor
                && self.animator.show_face_pins
                && self.animator.model_glb.is_some()
                && !proj_face_pins.is_empty();

            // Map each projected 3D face pin to canvas coordinates
            let pin_screen: Vec<(&'static str, Option<&'static str>, FacePinGroup, egui::Pos2, egui::Pos2, f32)> =
                if face_pins_active {
                    proj_face_pins
                        .iter()
                        .map(|p| {
                            let cur = egui::pos2(
                                rect.left() + p.norm_x * rect.width(),
                                rect.top() + p.norm_y * rect.height(),
                            );
                            let rest = egui::pos2(
                                rect.left() + p.rest_norm_x * rect.width(),
                                rect.top() + p.rest_norm_y * rect.height(),
                            );
                            (p.id, p.mirror_id, p.group, cur, rest, p.depth)
                        })
                        .collect()
                } else {
                    Vec::new()
                };

            let find_nearest_face_pin = |pt: egui::Pos2| -> Option<&'static str> {
                pin_screen
                    .iter()
                    .filter(|(_, _, _, pos, _, _)| pos.distance(pt) <= 16.0)
                    .min_by(|(_, _, _, a, _, da), (_, _, _, b, _, db)| {
                        let sa = a.distance(pt) + da * 3.0;
                        let sb = b.distance(pt) + db * 3.0;
                        sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(id, _, _, _, _, _)| *id)
            };

            // Release latched 3D face pin when primary button is not held
            if !ui.input(|i| i.pointer.primary_down()) {
                self.animator.active_face_pin = None;
            }

            // Right-click a 3D face pin to reset ONLY that feature cleanly!
            if face_pins_active && response.secondary_clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some(pid) = find_nearest_face_pin(pos) {
                        self.animator.reset_face_pin(pid);
                    }
                }
            }

            // Latch a 3D face pin when starting a primary drag on top of it
            if face_pins_active && response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(start_pos) = response.interact_pointer_pos() {
                    if let Some(pid) = find_nearest_face_pin(start_pos) {
                        self.animator.active_face_pin = Some(pid);
                        self.animator.push_undo();
                    }
                }
            }

            let visible_joints: Vec<(String, egui::Pos2, f32, bool, bool)> = if !face_pins_active {
                let mut v: Vec<_> = proj_bones
                    .iter()
                    .filter(|pb| {
                        let lo = pb.name.to_lowercase();
                        if lo.ends_with("_end") || lo.contains("twist") || lo.contains("helper") || lo.contains("iktarget") {
                            return self.animator.selected_bone.as_deref() == Some(pb.name.as_str());
                        }
                        match self.animator.sub_tab {
                            AnimatorSubTab::Facial => {
                                is_facial_bone(&pb.name)
                                    || self.animator.selected_bone.as_deref() == Some(pb.name.as_str())
                            }
                            AnimatorSubTab::Pose | AnimatorSubTab::Library => {
                                matches_animator_bone_group(&pb.name, self.animator.bone_group)
                                    || self.animator.selected_bone.as_deref() == Some(pb.name.as_str())
                            }
                        }
                    })
                    .map(|pb| {
                        let pos = egui::pos2(
                            rect.left() + pb.norm_x * rect.width(),
                            rect.top() + pb.norm_y * rect.height(),
                        );
                        let is_sel = self.animator.selected_bone.as_deref() == Some(pb.name.as_str());
                        let is_keyed = self
                            .animator
                            .bone_keyframes
                            .get(&pb.name)
                            .map(|m| !m.is_empty())
                            .unwrap_or(false);
                        (pb.name.clone(), pos, pb.depth, is_sel, is_keyed)
                    })
                    .collect();
                v.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
                v
            } else {
                Vec::new()
            };

            // Click near a joint dot to select that bone directly on the 3D character (Pose mode)
            if !face_pins_active && self.animator.show_joint_handles && response.clicked() {
                if let Some(click_pos) = response.interact_pointer_pos() {
                    if let Some((best_name, _, _, _, _)) = visible_joints
                        .iter()
                        .filter(|(_, p, _, _, _)| p.distance(click_pos) <= 13.0)
                        .min_by(|(_, a, da, _, _), (_, b, db, _, _)| {
                            let sa = a.distance(click_pos) + da * 4.0;
                            let sb = b.distance(click_pos) + db * 4.0;
                            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                        })
                    {
                        self.animator.selected_bone = Some(best_name.clone());
                    }
                }
            }

            let alt_held = ui.input(|i| i.modifiers.alt);
            let pose_drag = !face_pins_active
                && (self.animator.drag_rotate_bone || alt_held)
                && self.animator.selected_bone.is_some()
                && response.dragged_by(egui::PointerButton::Primary);

            if let Some(pin_id) = self.animator.active_face_pin {
                if response.dragged_by(egui::PointerButton::Primary) {
                    let delta = response.drag_delta();
                    let denom = (face_basis.face_norm_scale * rect.width().min(rect.height())).max(28.0);
                    let dx_face = (delta.x * face_basis.right_x + delta.y * face_basis.right_y) / denom;
                    let dy_face = (delta.x * face_basis.up_x + delta.y * face_basis.up_y) / denom;
                    if dx_face.abs() > 1e-5 || dy_face.abs() > 1e-5 {
                        self.animator.apply_face_pin_drag(pin_id, dx_face, dy_face);
                    }
                }
            } else if pose_drag {
                if response.drag_started() {
                    self.animator.push_undo();
                }
                let delta = response.drag_delta();
                if let Some(bone) = self.animator.selected_bone.clone() {
                    let (mut c_rot, c_pos) = self.animator.eval_bone_char(&bone, bone_basis);
                    c_rot[1] = (c_rot[1] + delta.x * 0.45).clamp(-180.0, 180.0);
                    c_rot[0] = (c_rot[0] + delta.y * 0.45).clamp(-180.0, 180.0);
                    self.animator.set_bone_char(&bone, c_rot, c_pos, bone_basis);
                }
            } else if response.dragged() {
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
                    vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.22, 1500.0);
                }
            }
            if response.double_clicked() {
                if in_face_editor {
                    req_focus_face = true;
                } else {
                    req_focus_body = true;
                }
            }

            let loading_name = vp
                .loading_glb
                .as_ref()
                .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));
            drop(vp);

            if let Some(ref renderer_arc) = self.viewport_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });

                // Interactive 3D Face Control Points overlay (Face Editor mode)
                if face_pins_active {
                    let painter = ui.painter_at(rect);
                    let hover_pos = response.hover_pos();
                    let hovered_pin_id = self
                        .animator
                        .active_face_pin
                        .or_else(|| hover_pos.and_then(find_nearest_face_pin));
                    let mirrored_highlight = if self.animator.face_mirror {
                        hovered_pin_id.and_then(|hid| {
                            pin_screen
                                .iter()
                                .find(|(id, _, _, _, _, _)| *id == hid)
                                .and_then(|(_, mid, _, _, _, _)| *mid)
                        })
                    } else {
                        None
                    };

                    // Subtle rig guide connectors (eyebrow arches + mouth contour)
                    let pos_of = |target: &str| -> Option<egui::Pos2> {
                        pin_screen
                            .iter()
                            .find(|(id, _, _, _, _, _)| *id == target)
                            .map(|(_, _, _, p, _, _)| *p)
                    };
                    let guide_pairs = [
                        ("brow_in_l", "brow_out_l", egui::Color32::from_rgba_unmultiplied(78, 196, 255, 110)),
                        ("brow_in_r", "brow_out_r", egui::Color32::from_rgba_unmultiplied(78, 196, 255, 110)),
                        ("mouth_l", "upper_lip", egui::Color32::from_rgba_unmultiplied(255, 148, 72, 110)),
                        ("mouth_r", "upper_lip", egui::Color32::from_rgba_unmultiplied(255, 148, 72, 110)),
                        ("mouth_l", "jaw", egui::Color32::from_rgba_unmultiplied(255, 112, 102, 75)),
                        ("mouth_r", "jaw", egui::Color32::from_rgba_unmultiplied(255, 112, 102, 75)),
                    ];
                    for (a_id, b_id, col) in guide_pairs {
                        if let (Some(a), Some(b)) = (pos_of(a_id), pos_of(b_id)) {
                            if rect.contains(a) && rect.contains(b) {
                                painter.line_segment([a, b], egui::Stroke::new(1.25_f32, col));
                            }
                        }
                    }

                    let mut hovered_pin_pos: Option<egui::Pos2> = None;
                    for (id, _, group, pos, rest, _) in &pin_screen {
                        if !rect.contains(*pos) {
                            continue;
                        }
                        let base_col = match group {
                            FacePinGroup::Brow => egui::Color32::from_rgb(78, 196, 255),
                            FacePinGroup::Eyelid => egui::Color32::from_rgb(255, 200, 72),
                            FacePinGroup::Gaze => egui::Color32::from_rgb(82, 232, 152),
                            FacePinGroup::Cheek => egui::Color32::from_rgb(245, 138, 148),
                            FacePinGroup::Mouth => egui::Color32::from_rgb(255, 148, 72),
                            FacePinGroup::Jaw => egui::Color32::from_rgb(255, 112, 102),
                        };
                        let is_active = self.animator.active_face_pin == Some(*id);
                        let is_hover = hovered_pin_id == Some(*id);
                        let is_mirror_hi = mirrored_highlight == Some(*id);
                        if is_hover {
                            hovered_pin_pos = Some(*pos);
                        }

                        // Subtle displacement tether from neutral anchor to current posed pin
                        if pos.distance(*rest) > 2.5 {
                            painter.line_segment(
                                [*rest, *pos],
                                egui::Stroke::new(1.3_f32, base_col.linear_multiply(0.75)),
                            );
                            painter.circle_filled(*rest, 2.2, base_col.linear_multiply(0.45));
                        }

                        if *group == FacePinGroup::Gaze {
                            // Crisp gaze reticle ring
                            let ring_r = if is_active || is_hover { 10.5 } else { 8.5 };
                            painter.circle_stroke(
                                *pos,
                                ring_r,
                                egui::Stroke::new(1.8_f32, if is_active { egui::Color32::WHITE } else { base_col }),
                            );
                            painter.circle_filled(*pos, 3.2, base_col);
                        } else {
                            let r = if is_active {
                                7.2
                            } else if is_hover || is_mirror_hi {
                                6.2
                            } else {
                                4.8
                            };
                            if is_active || is_hover || is_mirror_hi {
                                painter.circle_stroke(
                                    *pos,
                                    r + 3.0,
                                    egui::Stroke::new(1.4_f32, egui::Color32::from_white_alpha(180)),
                                );
                            }
                            painter.circle_filled(*pos, r, base_col);
                            painter.circle_stroke(
                                *pos,
                                r,
                                egui::Stroke::new(
                                    1.4_f32,
                                    if is_active || is_hover {
                                        egui::Color32::WHITE
                                    } else {
                                        egui::Color32::from_black_alpha(200)
                                    },
                                ),
                            );
                        }
                    }

                    // Floating HUD tooltip for the hovered or active 3D face pin
                    if let (Some(hid), Some(hpos)) = (hovered_pin_id, hovered_pin_pos) {
                        let name = self.i18n.t(AnimatorState::face_pin_label_key(hid));
                        let hint = self.i18n.t(AnimatorState::face_pin_hint_key(hid));
                        let txt = format!("{name}  |  {hint}");
                        let pill_w = (txt.len() as f32 * 6.4 + 18.0).min(rect.width() - 16.0);
                        let px = (hpos.x + 12.0).min(rect.right() - pill_w - 6.0).max(rect.left() + 6.0);
                        let py = (hpos.y - 26.0).max(rect.top() + 6.0);
                        let pill = egui::Rect::from_min_size(egui::pos2(px, py), egui::vec2(pill_w, 22.0));
                        painter.rect_filled(pill, 5.0, egui::Color32::from_black_alpha(215));
                        painter.rect_stroke(pill, 5.0, egui::Stroke::new(1.0_f32, theme::ACCENT_AMBER()));
                        painter.text(
                            pill.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            egui::FontId::proportional(11.0),
                            egui::Color32::WHITE,
                        );
                    }
                } else if self.animator.show_joint_handles && self.animator.model_glb.is_some() {
                    // Draw interactive 2D joint handles over the 3D viewport (Pose mode)
                    let painter = ui.painter_at(rect);
                    let hover_pos = response.hover_pos();
                    let mut hovered_joint: Option<(String, egui::Pos2)> = None;
                    let mut best_hover_d = 13.0_f32;

                    for (bname, pos, _depth, is_sel, is_keyed) in &visible_joints {
                        if !rect.contains(*pos) {
                            continue;
                        }
                        if let Some(hp) = hover_pos {
                            let d = pos.distance(hp);
                            if d < best_hover_d {
                                best_hover_d = d;
                                hovered_joint = Some((bname.clone(), *pos));
                            }
                        }
                        let is_face = is_facial_bone(bname);
                        let (r, fill, stroke) = if *is_sel {
                            (6.0, theme::ACCENT_GREEN(), egui::Color32::WHITE)
                        } else if *is_keyed {
                            (4.5, theme::ACCENT_AMBER(), egui::Color32::WHITE)
                        } else if is_face {
                            (4.2, egui::Color32::from_rgb(80, 195, 255), egui::Color32::from_black_alpha(180))
                        } else {
                            (3.3, egui::Color32::from_rgba_unmultiplied(235, 170, 72, 185), egui::Color32::from_black_alpha(160))
                        };
                        painter.circle_filled(*pos, r, fill);
                        painter.circle_stroke(*pos, r, egui::Stroke::new(1.2_f32, stroke));
                    }

                    if let Some((hname, hpos)) = hovered_joint {
                        let pill_pos = hpos + egui::vec2(10.0, -14.0);
                        let pill_w = (hname.len() as f32 * 6.8 + 14.0).max(52.0);
                        let pill = egui::Rect::from_min_size(pill_pos, egui::vec2(pill_w, 20.0));
                        painter.rect_filled(pill, 4.0, egui::Color32::from_black_alpha(205));
                        painter.rect_stroke(pill, 4.0, egui::Stroke::new(1.0_f32, theme::ACCENT_GREEN()));
                        painter.text(
                            pill.center(),
                            egui::Align2::CENTER_CENTER,
                            hname,
                            egui::FontId::monospace(10.5),
                            egui::Color32::WHITE,
                        );
                    }
                }

                if let Some(fname) = loading_name {
                    let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                    ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{} {}…", self.i18n.t("vp_loading"), fname),
                        egui::FontId::proportional(13.0),
                        theme::ACCENT_AMBER(),
                    );
                } else if self.animator.model_glb.is_none() {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        self.i18n.t("an_empty_model"),
                        egui::FontId::proportional(13.5),
                        theme::TEXT_MUTED(),
                    );
                }
            }

            let hint_key = if face_pins_active {
                "an_face_vp_hint"
            } else {
                "an_vp_hint"
            };
            ui.label(
                egui::RichText::new(self.i18n.t(hint_key))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
        });

        if req_focus_face {
            self.focus_camera_on_face();
        } else if req_focus_body {
            self.focus_camera_on_body();
        }
    }

    /// Dedicated 3D viewport used exclusively by Composition Texture Studio / 3D Paint
    /// (completely isolated from Editor; never loads or displays a background).
    /// Left-drag paints the active texture; right-drag orbits, middle-drag or Shift+drag pans, wheel zooms.
    fn draw_paint_viewport(&mut self, ui: &mut egui::Ui, _busy: bool) {
        theme::card_frame().show(ui, |ui| {
            let mut vp = self.paint_settings.lock().unwrap();
            vp.bg_kind = BackgroundKind::None;
            vp.use_map_lights = false;
            vp.use_editor_channels = false;
            // Clay mode hides albedo textures completely; switch to Shaded so paint is visible.
            if vp.render_mode == RenderMode::Clay {
                vp.render_mode = RenderMode::Shaded;
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(
                    egui::RichText::new(self.i18n.t("comp_paint_vp_title"))
                        .color(theme::ACCENT_AMBER()),
                );
                if let Some(ref p) = self.paint_glb {
                    if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                        ui.label(egui::RichText::new(format!("· {fname}")).color(theme::TEXT_MUTED()));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Deadlock, self.i18n.t("vp_mode_deadlock"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Unlit, self.i18n.t("vp_mode_unlit"));
                    ui.selectable_value(&mut vp.render_mode, RenderMode::Shaded, self.i18n.t("vp_mode_shaded"));
                    ui.separator();
                    ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
                    ui.toggle_value(&mut vp.show_grid, self.i18n.t("vp_grid"));
                    if ui.small_button(self.i18n.t("vp_back")).clicked() {
                        vp.yaw = std::f32::consts::PI;
                        vp.pitch = 0.06;
                    }
                    if ui.small_button(self.i18n.t("vp_side")).clicked() {
                        vp.yaw = std::f32::consts::FRAC_PI_2;
                        vp.pitch = 0.04;
                    }
                    if ui.small_button(self.i18n.t("vp_front")).clicked() {
                        vp.yaw = 0.0;
                        vp.pitch = 0.04;
                    }
                });
            });

            let avail = ui.available_size();
            let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - 22.0).max(200.0));
            let (rect, response) =
                ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

            let painting = self.composition.painting;
            let shift = ui.input(|i| i.modifiers.shift);
            let primary_down = ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary));
            let right_drag = response.dragged_by(egui::PointerButton::Secondary);
            let middle_drag = response.dragged_by(egui::PointerButton::Middle);

            // Ctrl+Z undoes the last paint stroke while a session is active.
            if painting && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
                if let Some(ref r) = self.paint_renderer {
                    if let Ok(mut guard) = r.lock() {
                        if guard.undo_paint() {
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }

            // Left button (no shift) paints immediately on press and continuously on drag.
            let paint_now = painting
                && !shift
                && !right_drag
                && !middle_drag
                && response.is_pointer_button_down_on()
                && primary_down;

            if paint_now {
                if let Some(pos) = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                {
                    let local = pos - rect.min;
                    let (emit, p0, stroke_start) = match self.composition.last_paint_pos {
                        None => (true, local, true),
                        Some(prev) => ((local - prev).length_sq() >= 0.25, prev, false),
                    };
                    if emit {
                        let req = PaintRequest {
                            x0: p0.x,
                            y0: p0.y,
                            x1: local.x,
                            y1: local.y,
                            rect_w: rect.width(),
                            rect_h: rect.height(),
                            radius_px: self.composition.brush_radius,
                            color: self.composition.brush_color,
                            opacity: self.composition.brush_opacity,
                            hardness: self.composition.brush_hardness,
                            erase: self.composition.brush_erase,
                            stroke_start,
                        };
                        if let Some(ref r) = self.paint_renderer {
                            if let Ok(mut guard) = r.lock() {
                                guard.request_paint(req);
                            }
                        }
                        self.composition.last_paint_pos = Some(local);
                        ui.ctx().request_repaint();
                    }
                }
            } else {
                if self.composition.last_paint_pos.is_some() {
                    if let Some(ref r) = self.paint_renderer {
                        if let Ok(mut guard) = r.lock() {
                            guard.finish_paint_stroke();
                        }
                    }
                    self.composition.last_paint_pos = None;
                }
                if response.dragged() {
                    let delta = response.drag_delta();
                    if middle_drag || shift {
                        // Pan with middle-drag or Shift+drag.
                        let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                        let dx = -delta.x * 0.003 * vp.distance;
                        vp.pan_x += right.x * dx;
                        vp.pan_z += right.z * dx;
                        vp.pan_y += delta.y * 0.003 * vp.distance;
                    } else if right_drag || (!painting && response.dragged_by(egui::PointerButton::Primary)) {
                        // Orbit with right-drag (or left-drag when not painting).
                        vp.yaw -= delta.x * 0.012;
                        vp.pitch = (vp.pitch + delta.y * 0.012).clamp(-1.35, 1.35);
                    }
                }
            }

            if response.hovered() {
                let scroll = ui.input(|i| i.raw_scroll_delta.y);
                if scroll.abs() > 0.1 {
                    vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.3, 1500.0);
                }
            }
            let paint_loading = vp
                .loading_glb
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(ToString::to_string);
            drop(vp);

            if let Some(ref renderer_arc) = self.paint_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint_clean(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
            }
            if let Some(fname) = paint_loading {
                let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{} {}…", self.i18n.t("vp_loading"), fname),
                    egui::FontId::proportional(13.0),
                    theme::ACCENT_AMBER(),
                );
            }

            // Live 1:1 brush cursor ring overlay while painting.
            if painting {
                let cursor_pos = response
                    .hover_pos()
                    .or_else(|| if paint_now { response.interact_pointer_pos() } else { None });
                if let Some(cp) = cursor_pos {
                    if rect.contains(cp) {
                        let painter = ui.painter_at(rect);
                        let r = self.composition.brush_radius;
                        let ring_col = if self.composition.brush_erase {
                            egui::Color32::from_rgb(240, 240, 245)
                        } else {
                            let c = self.composition.brush_color;
                            egui::Color32::from_rgb(
                                (c[0].clamp(0.0, 1.0) * 255.0) as u8,
                                (c[1].clamp(0.0, 1.0) * 255.0) as u8,
                                (c[2].clamp(0.0, 1.0) * 255.0) as u8,
                            )
                        };
                        painter.circle_stroke(
                            cp,
                            r + 1.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_black_alpha(190)),
                        );
                        painter.circle_stroke(cp, r, egui::Stroke::new(1.5_f32, ring_col));
                    }
                }
            }

            let hint_key = if painting {
                "comp_paint_canvas_hint"
            } else {
                "comp_paint_idle_hint"
            };
            ui.label(
                egui::RichText::new(self.i18n.t(hint_key))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
        });
    }

    /// Export page: choose format (PNG/JPG frame, or video) and which layers to
    /// include, then export the current project.
    fn draw_export_page(&mut self, ui: &mut egui::Ui, busy: bool) {
        theme::card_frame().show(ui, |ui| {
            ui.heading(self.i18n.t("export_heading"));
            ui.label(
                egui::RichText::new(self.i18n.t("export_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            ui.separator();

            // --- Export source: current Editor state, or a saved project ---
            ui.strong(egui::RichText::new(self.i18n.t("export_source")).color(theme::ACCENT_AMBER()));
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.export.source,
                    ExportSource::CurrentEditor,
                    self.i18n.t("export_source_editor"),
                );
                ui.selectable_value(
                    &mut self.export.source,
                    ExportSource::SavedProject,
                    self.i18n.t("export_source_saved"),
                );
            });

            if self.export.source == ExportSource::SavedProject {
                // List saved .sofedit.json projects.
                let proj_dir = self.root().join("scenes/editor_projects");
                let mut projects: Vec<PathBuf> = Vec::new();
                if let Ok(entries) = fs::read_dir(&proj_dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if p.extension().and_then(|s| s.to_str()) == Some("json") {
                            projects.push(p);
                        }
                    }
                }
                projects.sort();
                projects.reverse();

                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("export_project_file"));
                    let cur = self
                        .export
                        .project_path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .unwrap_or("...")
                        .to_string();
                    egui::ComboBox::from_id_salt("export_project_combo")
                        .width(320.0)
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for p in &projects {
                                let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                ui.selectable_value(&mut self.export.project_path, Some(p.clone()), n);
                            }
                        });
                    if ui.button(self.i18n.t("export_project_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .set_directory(if proj_dir.is_dir() { proj_dir.clone() } else { self.root() })
                            .add_filter("SourceOpenFilm Project", &["json"])
                            .pick_file()
                        {
                            self.export.project_path = Some(f);
                        }
                    }
                });
                if projects.is_empty() && self.export.project_path.is_none() {
                    ui.label(
                        egui::RichText::new(self.i18n.t("export_no_projects"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }
            }

            ui.add_space(6.0);

            // --- Format ---
            ui.strong(egui::RichText::new(self.i18n.t("export_format")).color(theme::ACCENT_AMBER()));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.export.format, ExportFormat::Png, self.i18n.t("export_fmt_png"));
                ui.selectable_value(&mut self.export.format, ExportFormat::Jpg, self.i18n.t("export_fmt_jpg"));
                ui.selectable_value(&mut self.export.format, ExportFormat::Video, self.i18n.t("export_fmt_video"));
            });

            match self.export.format {
                ExportFormat::Png => {
                    ui.label(
                        egui::RichText::new(self.i18n.t("export_png_note"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }
                ExportFormat::Jpg => {
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("export_jpg_quality"));
                        ui.add(egui::Slider::new(&mut self.export.jpg_quality, 60..=100).suffix("%"));
                    });
                }
                ExportFormat::Video => {
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("export_video_container"));
                        ui.selectable_value(&mut self.export.video_kind, ExportVideoKind::Mp4, "MP4");
                        ui.selectable_value(&mut self.export.video_kind, ExportVideoKind::Mov, "MOV");
                        ui.selectable_value(&mut self.export.video_kind, ExportVideoKind::Webm, "WebM");
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("render_fps"));
                        for fps in [24u32, 30, 60] {
                            ui.selectable_value(&mut self.render_fps, fps, format!("{}", fps));
                        }
                    });
                }
            }

            // For single-frame exports, show which frame will be captured.
            if matches!(self.export.format, ExportFormat::Png | ExportFormat::Jpg) {
                let f = self.editor.current_frame.round() as i32;
                ui.label(
                    egui::RichText::new(self.i18n.tf("export_frame_note", "frame", f))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            }

            ui.add_space(8.0);

            // --- Layers ---
            ui.strong(egui::RichText::new(self.i18n.t("export_layers")).color(theme::ACCENT_AMBER()));
            ui.label(
                egui::RichText::new(self.i18n.t("export_layers_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            let l = &mut self.export.layers;
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut l.background, self.i18n.t("export_layer_background"));
                ui.checkbox(&mut l.custom_lights, self.i18n.t("export_layer_lights"));
                ui.checkbox(&mut l.particles, self.i18n.t("export_layer_particles"));
                ui.checkbox(&mut l.camera_keyframes, self.i18n.t("export_layer_camera"));
                ui.checkbox(&mut l.post_fx, self.i18n.t("export_layer_postfx"));
            });
            // The character itself is always part of the export.
            ui.label(
                egui::RichText::new(self.i18n.t("export_layer_character_note"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );

            ui.add_space(10.0);
            // A model must be loaded in the Editor to capture frames.
            let has_model = self.preview_glb.is_some();
            let project_ready = self.export.source == ExportSource::SavedProject
                && self.export.project_path.is_some();
            let can_export = has_model || project_ready;

            if !can_export {
                let msg = if self.export.source == ExportSource::SavedProject {
                    self.i18n.t("export_pick_project")
                } else {
                    self.i18n.t("export_no_model")
                };
                ui.colored_label(theme::ACCENT_AMBER(), msg);
            } else if ui
                .add_enabled(!busy, theme::accent_button(&self.i18n.t("export_btn")))
                .clicked()
            {
                // When exporting a saved project, load it into memory first so
                // the capture reflects exactly the saved work.
                let mut ok = true;
                if self.export.source == ExportSource::SavedProject {
                    if let Some(proj) = self.export.project_path.clone() {
                        ok = self.load_editor_project_from_path(&proj);
                    } else {
                        ok = false;
                    }
                }
                if ok {
                    self.run_export();
                }
            }

            // While an export job is active: show progress and run a hidden GL
            // paint callback that drains one captured frame per repaint.
            if let Some(job) = self.export_job.as_ref() {
                let total = job.frames.len().max(1);
                let done = job.next;
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(self.i18n.tf("export_progress", "frame", format!("{done}/{total}")));
                });
                if let Some(ref renderer_arc) = self.viewport_renderer {
                    let renderer = Arc::clone(renderer_arc);
                    // A 1x1 offscreen paint callback: only drains a capture.
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 1.0), egui::Sense::hover());
                    let cb = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                        if let Ok(mut guard) = renderer.lock() {
                            guard.drain_one_capture(painter.gl());
                        }
                    });
                    ui.painter().add(egui::PaintCallback {
                        rect,
                        callback: Arc::new(cb),
                    });
                }
            }
        });
    }

    /// Return how many of the 3 required external tools (Source2Viewer-CLI,
    /// Blender, ffmpeg) are currently unavailable or not executable.
    fn missing_tools_count(&self) -> usize {
        let root = self.root();
        [
            check_tool_status(&self.cfg.source2viewer_cli, &root),
            check_tool_status(&self.cfg.blender, &root),
            check_tool_status(&self.cfg.ffmpeg, &root),
        ]
        .iter()
        .filter(|s| !s.is_ready())
        .count()
    }

    /// Render an inline progress bar whenever a VPK extraction or clone job
    /// reports determinate progress in `SharedState`.
    fn draw_inline_progress(&self, ui: &mut egui::Ui) {
        let (busy, progress, label) = {
            let guard = self.state.lock().unwrap();
            (guard.busy, guard.progress, guard.progress_label.clone())
        };
        if !busy {
            return;
        }
        if let Some(p) = progress {
            let pct = (p.clamp(0.0, 1.0) * 100.0).round() as u32;
            let bar_text = if label.is_empty() {
                format!("{}%", pct)
            } else {
                format!("{}% — {}", pct, label)
            };
            ui.add_space(4.0);
            ui.add(
                egui::ProgressBar::new(p.clamp(0.0, 1.0))
                    .desired_width(ui.available_width())
                    .text(bar_text)
                    .animate(true),
            );
        }
    }

    /// Show live status and expected locations for Source2Viewer-CLI, Blender,
    /// and ffmpeg. When `editable` is true (Settings), also render editable path
    /// inputs and file pickers.
    fn draw_tools_guide(&mut self, ui: &mut egui::Ui, editable: bool) {
        let root = self.root();
        let s2v_dir = root.join("tools/source2viewer");
        let s2v_status = check_tool_status(&self.cfg.source2viewer_cli, &root);
        let blender_status = check_tool_status(&self.cfg.blender, &root);
        let ffmpeg_status = check_tool_status(&self.cfg.ffmpeg, &root);

        let missing_count = [&s2v_status, &blender_status, &ffmpeg_status]
            .iter()
            .filter(|s| !s.is_ready())
            .count();

        ui.horizontal(|ui| {
            ui.strong(
                egui::RichText::new(self.i18n.t("tools_heading")).color(theme::ACCENT_AMBER()),
            );
            ui.add_space(6.0);
            let (badge_color, badge_text) = if missing_count == 0 {
                (theme::ACCENT_GREEN(), self.i18n.t("tools_all_ready"))
            } else {
                (
                    theme::ACCENT_AMBER(),
                    self.i18n.tf("tools_missing_badge", "count", missing_count),
                )
            };
            egui::Frame::none()
                .fill(badge_color.linear_multiply(0.14))
                .stroke(egui::Stroke::new(1.0_f32, badge_color.linear_multiply(0.5)))
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(badge_text).small().color(badge_color));
                });
        });
        ui.label(
            egui::RichText::new(self.i18n.t("tools_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        ui.add_space(4.0);

        let status_badge = |ui: &mut egui::Ui, i18n: &I18n, st: &ToolStatus| {
            let (col, txt) = match st {
                ToolStatus::Ready(_) => (theme::ACCENT_GREEN(), i18n.t("tools_status_ok")),
                ToolStatus::NotExecutable(_) => {
                    (theme::ACCENT_AMBER(), i18n.t("tools_status_not_exec"))
                }
                ToolStatus::Missing(_) => (theme::ACCENT_AMBER(), i18n.t("tools_status_missing")),
            };
            ui.label(egui::RichText::new(txt).small().strong().color(col));
        };

        let row_frame = egui::Frame::none()
            .fill(theme::BG_PANEL())
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(8.0));

        // 1. Source2Viewer-CLI
        row_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Source2Viewer-CLI");
                ui.label(
                    egui::RichText::new(format!("· {}", self.i18n.t("tools_s2v_role")))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, &self.i18n, &s2v_status);
                });
            });
            if editable {
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("set_source2viewer_path"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cfg.source2viewer_cli)
                            .desired_width(400.0),
                    );
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cfg.source2viewer_cli = f.display().to_string();
                        }
                    }
                    if ui.button(self.i18n.t("tools_open_s2v_folder")).clicked() {
                        let _ = fs::create_dir_all(&s2v_dir);
                        self.open_with_system(&s2v_dir);
                    }
                });
            } else {
                ui.monospace(s2v_status.display_path());
            }
            let where_color = if s2v_status.is_ready() {
                theme::TEXT_MUTED()
            } else {
                theme::ACCENT_AMBER()
            };
            ui.label(
                egui::RichText::new(self.i18n.tf("tools_s2v_where", "path", s2v_dir.display()))
                    .small()
                    .color(where_color),
            );
        });
        ui.add_space(4.0);

        // 2. Blender
        row_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Blender");
                ui.label(
                    egui::RichText::new(format!("· {}", self.i18n.t("tools_blender_role")))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, &self.i18n, &blender_status);
                });
            });
            if editable {
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("set_blender_path"));
                    ui.add(egui::TextEdit::singleline(&mut self.cfg.blender).desired_width(400.0));
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cfg.blender = f.display().to_string();
                        }
                    }
                });
            } else {
                ui.monospace(blender_status.display_path());
            }
            let where_color = if blender_status.is_ready() {
                theme::TEXT_MUTED()
            } else {
                theme::ACCENT_AMBER()
            };
            ui.label(
                egui::RichText::new(self.i18n.t("tools_blender_where"))
                    .small()
                    .color(where_color),
            );
        });
        ui.add_space(4.0);

        // 3. ffmpeg
        row_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("ffmpeg");
                ui.label(
                    egui::RichText::new(format!("· {}", self.i18n.t("tools_ffmpeg_role")))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, &self.i18n, &ffmpeg_status);
                });
            });
            if editable {
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("set_ffmpeg_path"));
                    ui.add(egui::TextEdit::singleline(&mut self.cfg.ffmpeg).desired_width(400.0));
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cfg.ffmpeg = f.display().to_string();
                        }
                    }
                });
            } else {
                ui.monospace(ffmpeg_status.display_path());
            }
            let where_color = if ffmpeg_status.is_ready() {
                theme::TEXT_MUTED()
            } else {
                theme::ACCENT_AMBER()
            };
            ui.label(
                egui::RichText::new(self.i18n.t("tools_ffmpeg_where"))
                    .small()
                    .color(where_color),
            );
        });

        if !editable {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(theme::primary_button(&self.i18n.t("tools_open_settings")))
                    .clicked()
                {
                    self.show_settings = true;
                }
                if ui.button(self.i18n.t("tools_open_s2v_folder")).clicked() {
                    let _ = fs::create_dir_all(&s2v_dir);
                    self.open_with_system(&s2v_dir);
                }
            });
        }
    }

    /// Startup safety gate shown until a VPK clone exists. The app must operate
    /// on a clone, never on the game's original files.
    fn draw_clone_gate(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::card_frame().show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading(self.i18n.t("gate_heading"));
                ui.label(
                    egui::RichText::new(self.i18n.t("gate_body"))
                        .color(theme::TEXT_MUTED()),
                );
                ui.add_space(10.0);

                // Game folder to copy FROM (used only for the one-time clone).
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("gate_game_dir"));
                    ui.add(egui::TextEdit::singleline(&mut self.cfg.deadlock_dir).desired_width(460.0));
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            self.cfg.deadlock_dir = folder.display().to_string();
                            self.save_config();
                        }
                    }
                });

                // Validate the folder holds the expected VPK before enabling clone.
                let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
                let valid = dir.join("game/citadel/pak01_dir.vpk").is_file()
                    || dir.join("citadel/pak01_dir.vpk").is_file();
                if !self.cfg.deadlock_dir.trim().is_empty() && !valid {
                    ui.colored_label(theme::ACCENT_AMBER(), self.i18n.t("gate_invalid_dir"));
                }

                ui.add_space(8.0);
                if ui
                    .add_enabled(!busy && valid, theme::accent_button(&self.i18n.t("gate_clone_btn")))
                    .clicked()
                {
                    self.clone_deadlock_vpks();
                }
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(self.i18n.t("status_cloning_vpk"));
                    });
                    self.draw_inline_progress(ui);
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(self.i18n.t("gate_note"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });

            ui.add_space(10.0);
            theme::card_frame().show(ui, |ui| {
                self.draw_tools_guide(ui, false);
            });
        });
    }

    /// Independent 3D preview panel for the Viewer library. Uses its own
    /// renderer/settings so it never affects the Editor's model.
    fn draw_preview_viewport(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            let mut vp = self.preview_settings.lock().unwrap();
            ui.horizontal(|ui| {
                ui.strong(egui::RichText::new(self.i18n.t("lib_preview")).color(theme::ACCENT_AMBER()));
                if let Some(ref p) = self.library_preview_glb {
                    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    ui.label(egui::RichText::new(format!("· {}", name)).color(theme::TEXT_MUTED()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
                });
            });
            if let Some(ref err) = vp.load_error {
                ui.colored_label(egui::Color32::LIGHT_RED, err);
            }

            let avail = ui.available_size();
            // Leave room below for the hero texture composition library + animation list.
            let canvas = egui::vec2(avail.x.max(240.0), (avail.y - 245.0).max(200.0));
            let (rect, response) = ui.allocate_exact_size(canvas, egui::Sense::click_and_drag());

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
                    vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.3, 1500.0);
                }
            }
            drop(vp);

            if let Some(ref renderer_arc) = self.preview_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
                let loading_name = self
                    .preview_settings
                    .lock()
                    .ok()
                    .and_then(|g| g.loading_glb.clone())
                    .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));
                if let Some(fname) = loading_name {
                    let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                    ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{} {}…", self.i18n.t("vp_loading"), fname),
                        egui::FontId::proportional(13.0),
                        theme::ACCENT_AMBER(),
                    );
                }
            } else {
                ui.painter().rect_filled(rect, 6.0, theme::BG_DARK());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    self.i18n.t("vp_empty"),
                    egui::FontId::proportional(14.0),
                    theme::TEXT_MUTED(),
                );
            }

            // --- Hero Composition Textures Library + Animations below the 3D preview ---
            if let Some(lib_glb) = self.library_preview_glb.clone() {
                let anims: Vec<(String, f32)> = self
                    .preview_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|g| g.loaded_anim_names())
                    .unwrap_or_default();
                let mut jump_to_comp = false;
                ui.separator();
                ui.columns(2, |cols| {
                    // LEFT: Per-hero saved Composition textures (shows actual texture thumbnails).
                    let tex_ui = &mut cols[0];
                    let ctx = tex_ui.ctx().clone();
                    tex_ui.horizontal(|ui| {
                        ui.add(icons::image(&ctx, Icon::Brush, 14.0, theme::ACCENT_AMBER()));
                        ui.strong(
                            egui::RichText::new(self.i18n.t("lib_hero_tex_heading"))
                                .color(theme::ACCENT_AMBER()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(icons::small_button(&ctx, Icon::Brush, &self.i18n.t("lib_hero_tex_open_comp")))
                                .clicked()
                            {
                                jump_to_comp = true;
                            }
                        });
                    });

                    let working_draft = composition::active_working_custom_table(&lib_glb);
                    tex_ui.horizontal_wrapped(|ui| {
                        let is_orig = self.library_active_preset_slug.is_none();
                        if ui
                            .selectable_label(is_orig, self.i18n.t("lib_hero_tex_original"))
                            .clicked()
                            && !is_orig
                        {
                            self.library_active_preset_slug = None;
                            if let Some(ref r) = self.preview_renderer {
                                if let Ok(mut guard) = r.lock() {
                                    guard.set_texture_overrides(std::collections::HashMap::new());
                                }
                            }
                        }
                        if !working_draft.is_empty() {
                            let is_draft =
                                self.library_active_preset_slug.as_deref() == Some("__working_custom__");
                            if ui
                                .selectable_label(
                                    is_draft,
                                    format!("* {} ({})", self.i18n.t("lib_hero_tex_draft"), working_draft.len()),
                                )
                                .clicked()
                            {
                                self.library_active_preset_slug = Some("__working_custom__".to_string());
                                if let Some(ref r) = self.preview_renderer {
                                    if let Ok(mut guard) = r.lock() {
                                        guard.set_texture_overrides(working_draft.clone());
                                    }
                                }
                            }
                        }
                    });

                    let mut apply_idx: Option<usize> = None;
                    let active_slug = self.library_active_preset_slug.clone();
                    if self.library_hero_textures.is_empty() {
                        tex_ui.label(
                            egui::RichText::new(self.i18n.t("lib_hero_tex_empty"))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("lib_hero_textures_scroll")
                            .max_height(155.0)
                            .show(tex_ui, |ui| {
                                for (idx, entry) in self.library_hero_textures.iter_mut().enumerate() {
                                    let is_active = active_slug.as_deref() == Some(entry.slug.as_str());
                                    theme::card_frame().show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.strong(&entry.name);
                                            ui.label(
                                                egui::RichText::new(format!("({} tex)", entry.textures.len()))
                                                    .small()
                                                    .color(theme::TEXT_MUTED()),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                let lbl = if is_active {
                                                    self.i18n.t("lib_hero_tex_active")
                                                } else {
                                                    self.i18n.t("lib_hero_tex_preview")
                                                };
                                                let btn = if is_active {
                                                    theme::accent_button(&lbl).small()
                                                } else {
                                                    egui::Button::new(lbl).small()
                                                };
                                                if ui.add(btn).clicked() {
                                                    apply_idx = Some(idx);
                                                }
                                            });
                                        });
                                        entry.draw_thumbnails(ui, &ctx, 44.0);
                                    });
                                }
                            });
                    }
                    if let Some(i) = apply_idx {
                        if let Some(entry) = self.library_hero_textures.get(i) {
                            let table = entry.override_table();
                            self.library_active_preset_slug = Some(entry.slug.clone());
                            if let Some(ref r) = self.preview_renderer {
                                if let Ok(mut guard) = r.lock() {
                                    guard.set_texture_overrides(table);
                                }
                            }
                        }
                    }

                    // RIGHT: Animations list + playback for the previewed model.
                    let anim_ui = &mut cols[1];
                    if !anims.is_empty() {
                        anim_ui.horizontal(|ui| {
                            let playing = self.preview_settings.lock().unwrap().playing;
                            let lbl = if playing { self.i18n.t("vp_pause") } else { self.i18n.t("vp_play") };
                            if ui.add(theme::primary_button(&lbl)).clicked() {
                                let mut pv = self.preview_settings.lock().unwrap();
                                pv.playing = !pv.playing;
                            }
                            let cur = self
                                .preview_settings
                                .lock()
                                .unwrap()
                                .active_anim_name
                                .clone()
                                .unwrap_or_else(|| "...".to_string());
                            let short = cur.rsplit('/').next().unwrap_or(&cur).to_string();
                            ui.label(
                                egui::RichText::new(self.i18n.tf("lib_anim_count", "count", anims.len()))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                            ui.label(egui::RichText::new(short).color(theme::ACCENT_GREEN()));
                        });
                        egui::ScrollArea::vertical()
                            .id_salt("lib_anim_list")
                            .max_height(155.0)
                            .show(anim_ui, |ui| {
                                for (name, dur) in &anims {
                                    let short = name.rsplit('/').next().unwrap_or(name);
                                    let sel = self
                                        .preview_settings
                                        .lock()
                                        .unwrap()
                                        .active_anim_name
                                        .as_deref()
                                        == Some(name.as_str());
                                    if ui
                                        .selectable_label(sel, format!("{short}  ({dur:.1}s)"))
                                        .clicked()
                                    {
                                        let mut pv = self.preview_settings.lock().unwrap();
                                        pv.active_anim_name = Some(name.clone());
                                        pv.current_time = 0.0;
                                        pv.anim_duration = dur.max(0.01);
                                        pv.playing = true;
                                    }
                                }
                            });
                    }
                });
                if jump_to_comp {
                    self.request_paint_load(lib_glb);
                    self.page = WorkspacePage::Composition;
                }
            }
        });
    }

    /// The Viewer workspace: an asset library (with 3D preview), a filterable
    /// explorer of the cloned VPK, and VPK/folder configuration.
    fn draw_viewer_page(&mut self, ui: &mut egui::Ui, busy: bool) {
        match self.viewer_tab {
            ViewerTab::Library => self.draw_library_tab(ui),
            ViewerTab::BrowseVpk => self.draw_browse_vpk_tab(ui, busy),
            ViewerTab::Sources => self.draw_sources_tab(ui, busy),
        }
    }

    /// Does this .glb path match the current library category filter?
    fn glb_matches_category(path: &Path, cat: LibCategory) -> bool {
        let s = path.to_string_lossy().to_lowercase();
        match cat {
            LibCategory::All => true,
            LibCategory::Heroes => s.contains("/heroes/"),
            LibCategory::Maps => s.contains("/maps/"),
            LibCategory::Props => s.contains("/props/"),
            LibCategory::Animations => s.contains("/animations/"),
            // Particles aren't .glb; the models list simply shows none for it.
            LibCategory::Particles => false,
        }
    }

    fn draw_category_filter(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (cat, key) in [
                (LibCategory::All, "lib_cat_all"),
                (LibCategory::Heroes, "lib_cat_heroes"),
                (LibCategory::Maps, "lib_cat_maps"),
                (LibCategory::Props, "lib_cat_props"),
                (LibCategory::Animations, "lib_cat_animations"),
                (LibCategory::Particles, "lib_cat_particles"),
            ] {
                ui.selectable_value(&mut self.lib_category, cat, self.i18n.t(key));
            }
        });
    }

    fn draw_library_tab(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            ui.columns(2, |cols| {
                // LEFT: filterable list of models/assets.
                let left = &mut cols[0];
                left.strong(egui::RichText::new(self.i18n.t("lib_heading")).color(theme::ACCENT_AMBER()));
                left.separator();
                self.draw_category_filter(left);
                left.horizontal(|ui| {
                    ui.label(self.i18n.t("search_label"));
                    ui.text_edit_singleline(&mut self.search_query);
                });

                let glbs = self.state.lock().unwrap().local_glbs.clone();
                let q = self.search_query.to_lowercase();
                let filtered: Vec<PathBuf> = glbs
                    .into_iter()
                    .filter(|p| Self::glb_matches_category(p, self.lib_category))
                    .filter(|p| {
                        q.is_empty()
                            || p.file_name()
                                .and_then(|s| s.to_str())
                                .map(|n| n.to_lowercase().contains(&q))
                                .unwrap_or(false)
                    })
                    .collect();

                left.label(
                    egui::RichText::new(self.i18n.tf("showing_results", "count", filtered.len()))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                egui::ScrollArea::vertical().max_height(left.available_height()).show(left, |ui| {
                    for g in &filtered {
                        let name = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                        let is_sel = self.library_preview_glb.as_ref() == Some(g);
                        if ui.selectable_label(is_sel, name).clicked() {
                            // Viewer-only preview: load into the independent preview renderer
                            // with no background and load this hero's Composition texture library.
                            self.library_preview_glb = Some(g.clone());
                            self.library_active_preset_slug = None;
                            if let Some(ref r) = self.preview_renderer {
                                if let Ok(mut guard) = r.lock() {
                                    guard.set_texture_overrides(std::collections::HashMap::new());
                                }
                            }
                            self.refresh_library_hero_textures();
                            self.request_preview_load(g.clone());
                        }
                    }
                    if filtered.is_empty() {
                        ui.label(
                            egui::RichText::new(self.i18n.t("lib_empty"))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    }
                });

                // RIGHT: independent 3D preview (separate from the Editor).
                self.draw_preview_viewport(&mut cols[1]);
            });
        });
    }

    fn draw_browse_vpk_tab(&mut self, ui: &mut egui::Ui, busy: bool) {
        theme::card_frame().show(ui, |ui| {
            ui.strong(egui::RichText::new(self.i18n.t("browse_heading")).color(theme::ACCENT_AMBER()));
            ui.label(
                egui::RichText::new(self.i18n.t("browse_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            ui.separator();

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, theme::primary_button(&self.i18n.t("vpk_load_index")))
                    .clicked()
                {
                    self.vpk_page = 0;
                    self.load_vpk_index();
                }
                ui.separator();
                ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Heroes, self.i18n.t("vpk_filter_heroes"));
                ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Maps, self.i18n.t("vpk_filter_maps"));
                ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Props, self.i18n.t("vpk_filter_props"));
                ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Animations, self.i18n.t("vpk_filter_animations"));
                ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::All, self.i18n.t("vpk_filter_all"));
            });
            ui.horizontal(|ui| {
                ui.label(self.i18n.t("search_label"));
                if ui.text_edit_singleline(&mut self.search_query).changed() {
                    self.vpk_page = 0;
                }
            });

            let entries = self.state.lock().unwrap().vpk_entries.clone();
            let q = self.search_query.to_lowercase();
            let filtered: Vec<String> = entries
                .into_iter()
                .filter(|entry| {
                    let low = entry.to_lowercase();
                    let kind_ok = match self.vpk_filter_kind {
                        VpkFilterKind::Heroes => low.contains("heroes"),
                        VpkFilterKind::Maps => {
                            low.starts_with("maps/")
                                || low.ends_with(".vmap_c")
                                || low.ends_with(".vwrld_c")
                        }
                        VpkFilterKind::Props => low.contains("props"),
                        VpkFilterKind::Animations => {
                            low.ends_with(".vanim_c")
                                || low.ends_with(".vagrp_c")
                                || low.ends_with(".vseq_c")
                                || low.contains("animations")
                        }
                        VpkFilterKind::All => true,
                    };
                    kind_ok && (q.is_empty() || low.contains(&q))
                })
                .collect();

            // Pagination so huge VPKs stay responsive.
            let per_page = 300usize;
            let total = filtered.len();
            let pages = (total + per_page - 1) / per_page.max(1);
            if self.vpk_page >= pages.max(1) {
                self.vpk_page = pages.saturating_sub(1);
            }
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(self.i18n.tf("showing_results", "count", total)).color(theme::TEXT_MUTED()));
                if pages > 1 {
                    ui.separator();
                    if ui.button("<").clicked() && self.vpk_page > 0 {
                        self.vpk_page -= 1;
                    }
                    ui.label(format!("{}/{}", self.vpk_page + 1, pages));
                    if ui.button(">").clicked() && self.vpk_page + 1 < pages {
                        self.vpk_page += 1;
                    }
                }
            });

            if let Some(sel) = self.selected_vpk.clone() {
                ui.horizontal(|ui| {
                    ui.strong(format!("{} {}", self.i18n.t("selected_label"), sel));
                    if ui.add_enabled(!busy, theme::accent_button(&self.i18n.t("browse_extract"))).clicked() {
                        self.run_extract(sel, false, false);
                    }
                });
            }

            let s2v_check = check_tool_status(&self.cfg.source2viewer_cli, &self.root());
            if !s2v_check.is_ready() {
                let s2v_dir = self.root().join("tools/source2viewer");
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        theme::ACCENT_AMBER(),
                        self.i18n.tf("vpk_s2v_missing_warn", "path", s2v_dir.display()),
                    );
                    if ui.small_button(self.i18n.t("btn_settings")).clicked() {
                        self.show_settings = true;
                    }
                });
            }

            self.draw_inline_progress(ui);

            ui.separator();
            let start = self.vpk_page * per_page;
            let page_items = filtered.iter().skip(start).take(per_page);
            egui::ScrollArea::vertical().show(ui, |ui| {
                for entry in page_items {
                    let is_sel = self.selected_vpk.as_deref() == Some(entry.as_str());
                    if ui.selectable_label(is_sel, entry).clicked() {
                        self.selected_vpk = Some(entry.clone());
                    }
                }
            });
        });
    }

    fn draw_sources_tab(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::card_frame().show(ui, |ui| {
                ui.strong(egui::RichText::new(self.i18n.t("sources_heading")).color(theme::ACCENT_AMBER()));
                ui.separator();

                // VPK clone status (read-only info; the clone is the only source).
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("sources_clone_status"));
                    if self.has_clone() {
                        ui.colored_label(theme::ACCENT_GREEN(), self.i18n.t("sources_clone_ok"));
                    } else {
                        ui.colored_label(theme::ACCENT_AMBER(), self.i18n.t("sources_clone_missing"));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("sources_clone_path"));
                    ui.monospace(&self.cfg.deadlock_vpk);
                });
                let (main_maps, total_maps) = self.cloned_map_summary();
                ui.horizontal_wrapped(|ui| {
                    ui.label(self.i18n.t("sources_maps_status"));
                    if total_maps > 0 {
                        let preview = if main_maps.is_empty() {
                            format!("{} VPKs", total_maps)
                        } else {
                            format!("{} ({} total)", main_maps.join(", "), total_maps)
                        };
                        ui.colored_label(theme::ACCENT_GREEN(), preview);
                    } else {
                        ui.colored_label(theme::ACCENT_AMBER(), self.i18n.t("sources_maps_missing"));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new(self.i18n.t("sources_reclone"))).clicked() {
                        self.clone_deadlock_vpks();
                    }
                    if ui.add_enabled(!busy, theme::primary_button(&self.i18n.t("sources_clone_maps"))).clicked() {
                        self.clone_deadlock_maps();
                    }
                    if self.mirror_dir().exists()
                        && ui.add_enabled(!busy, egui::Button::new(self.i18n.t("sources_delete_clone"))).clicked()
                    {
                        let _ = fs::remove_dir_all(self.mirror_dir());
                        self.refresh_workspace();
                    }
                });
                self.draw_inline_progress(ui);

                ui.add_space(10.0);
                ui.separator();
                self.draw_tools_guide(ui, false);

                ui.add_space(10.0);
                ui.separator();
                // User-added folders with their own models / animations.
                ui.strong(egui::RichText::new(self.i18n.t("sources_folders_heading")).color(theme::ACCENT_AMBER()));
                ui.label(
                    egui::RichText::new(self.i18n.t("sources_folders_hint"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                if ui.add(theme::primary_button(&self.i18n.t("sources_add_folder"))).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        let s = folder.display().to_string();
                        if !self.cfg.user_folders.contains(&s) {
                            self.cfg.user_folders.push(s);
                            self.save_config();
                            self.refresh_workspace();
                        }
                    }
                }
                let mut remove: Option<usize> = None;
                for (i, f) in self.cfg.user_folders.clone().iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.monospace(f);
                        if ui.small_button("x").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.cfg.user_folders.remove(i);
                    self.save_config();
                    self.refresh_workspace();
                }
            });
        });
    }

    /// Synchronize the persistent multi-channel GPU pool with the Editor's channel list.
    /// Switching active channels NEVER reloads models or resets the camera — only added,
    /// removed, or path-changed channels touch GPU memory!
    fn sync_editor_channel_pool(&mut self) {
        self.preview_glb = self.editor.active_model_glb.clone();
        let specs = self.editor.channel_model_specs();
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.sync_editor_channel_models(&specs);
            }
        }
    }

    /// Center the Editor orbit camera smoothly on channel `idx` without reloading anything.
    fn focus_camera_on_channel(&mut self, idx: usize) {
        let Some(ch) = self.editor.channels.get(idx) else {
            return;
        };
        let (id, pos, scale) = if idx == self.editor.active_channel {
            (ch.id, self.editor.char_pos, self.editor.char_scale)
        } else {
            (ch.id, ch.char_pos, ch.char_scale)
        };
        let (center, radius) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.channel_world_center_and_radius(id, pos, scale))
            .unwrap_or((glam::Vec3::from(pos) + glam::Vec3::new(0.0, 1.0, 0.0), 1.5));
        let mut vp = self.viewport_settings.lock().unwrap();
        vp.pan_x = center.x;
        vp.pan_y = center.y - 1.0;
        vp.pan_z = center.z;
        vp.distance = if radius > 20.0 {
            (radius * 0.65).clamp(8.0, 120.0)
        } else {
            (radius * 2.5).clamp(1.6, 12.0)
        };
    }

    /// Move the active channel's 3D model directly to the exact center of the current
    /// Editor camera view (without moving the camera lens or view direction!).
    /// Ideal when exploring massive maps like `dl_midtown`: fly to any street/rooftop,
    /// click "Place at Camera", and the character pops dead-center right in front of you.
    fn place_active_model_at_camera(&mut self) {
        let scl = self.editor.char_scale.max(0.02);
        let (local_center, local_radius) = self
            .editor
            .active_channel_id()
            .and_then(|id| {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| r.channel_local_bounds(id))
            })
            .unwrap_or((glam::Vec3::new(0.0, 1.0, 0.0), 1.2));
        let rot_q = glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            self.editor.char_rot_deg[0].to_radians(),
            self.editor.char_rot_deg[1].to_radians(),
            self.editor.char_rot_deg[2].to_radians(),
        );
        let mut vp = self.viewport_settings.lock().unwrap();
        let (new_pos, new_pan, new_dist) = compute_place_at_camera(
            [vp.pan_x, vp.pan_y, vp.pan_z],
            vp.yaw,
            vp.pitch,
            vp.distance,
            local_center,
            local_radius * scl,
            rot_q,
            scl,
        );
        self.editor.char_pos = new_pos;
        vp.pan_x = new_pan[0];
        vp.pan_y = new_pan[1];
        vp.pan_z = new_pan[2];
        vp.distance = new_dist;
    }

    /// Prepare a frame-capture export of exactly what the Editor viewport shows.
    /// Applies the layer toggles to the live viewport, then queues an ExportJob
    /// that the GL thread fills frame by frame; ffmpeg encodes video at the end.
    fn run_export(&mut self) {
        let export = self.export.clone();
        let fps = self.render_fps.max(1);
        let res_w = self.editor.res_w.max(16);
        let res_h = self.editor.res_h.max(16);

        // Apply export layer toggles onto the live viewport so the captured
        // frames match the user's intent (hide background/lights/particles/fx).
        {
            let mut vp = self.viewport_settings.lock().unwrap();
            if !export.layers.custom_lights {
                vp.use_custom_lights = false;
            }
            if !export.layers.particles {
                vp.particles.clear();
            }
            if !export.layers.post_fx {
                vp.use_post_fx = false;
            }
            if !export.layers.camera_keyframes {
                self.editor.follow_camera_timeline = false;
            }
            if !export.layers.background {
                vp.bg_kind = BackgroundKind::None;
            }
        }
        if !export.layers.background {
            // Also drop the live 3D/image background so nothing renders behind.
            self.request_viewport_background(BackgroundKind::None, None);
        }

        // Decide the frame set: images capture the current frame; video walks
        // the whole timeline.
        let (frames, single_frame): (Vec<i32>, i32) = match export.format {
            ExportFormat::Png | ExportFormat::Jpg => {
                let f = self.editor.current_frame.round() as i32;
                (vec![f], f)
            }
            ExportFormat::Video => {
                let total = self.editor.total_frames.max(1);
                ((1..=total).collect(), 1)
            }
        };

        let root = self.root();
        let frames_dir = root.join("renders/frames/editor_export");
        // Fresh directory for each export to avoid stale frames.
        let _ = fs::remove_dir_all(&frames_dir);
        if let Err(e) = fs::create_dir_all(&frames_dir) {
            Self::push_log(&self.state, format!("Export dir error: {e}"));
            return;
        }

        {
            let mut guard = self.state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = self.i18n.t("export_capturing");
        }

        let capture_base = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|g| g.captures_done())
            .unwrap_or(0);

        // Ensure the persistent GPU pool has every Editor channel queued/loaded.
        self.sync_editor_channel_pool();

        // If this channel has no camera keyframes, freeze the current Editor
        // camera and reapply it to every exported frame, so the video keeps the
        // exact framing the user set (otherwise frames use a default far camera).
        let frozen_camera = if self.editor.camera_keyframes.is_empty() {
            let vp = self.viewport_settings.lock().unwrap();
            Some(CameraKeyframe {
                pan: [vp.pan_x, vp.pan_y, vp.pan_z],
                yaw: vp.yaw,
                pitch: vp.pitch,
                distance: vp.distance,
                fov_deg: vp.fov_deg,
            })
        } else {
            None
        };

        self.export_job = Some(ExportJob {
            format: export.format,
            video_kind: export.video_kind,
            jpg_quality: export.jpg_quality,
            res_w,
            res_h,
            fps,
            frames,
            next: 0,
            capture_base,
            frames_dir,
            written: Vec::new(),
            single_frame,
            frozen_camera,
            done_capturing: false,
        });
        Self::push_log(&self.state, ">> Export: capturing Editor frames...");
    }

    /// Advance the active export job each frame: push the next frame's render
    /// state to the viewport and enqueue its capture on the GL thread. When all
    /// frames are captured, hand off to ffmpeg (video) or finalize the image.
    fn process_export_job(&mut self) {
        let Some(job) = self.export_job.as_mut() else {
            return;
        };
        if job.done_capturing {
            return;
        }

        // How many captures has the renderer completed so far?
        let done = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|g| g.captures_done())
            .unwrap_or(0);

        // Only queue the next frame once the previous one has been written, so
        // each capture reflects the correct per-frame timeline state.
        let expected = job.capture_base + job.next as u64;
        if done < expected {
            return; // still capturing the previously queued frame
        }

        if job.next >= job.frames.len() {
            job.done_capturing = true;
            self.finish_export_job();
            return;
        }

        let frame = job.frames[job.next];
        let out = job.frames_dir.join(format!("frame_{:04}.png", job.next + 1));
        job.written.push(out.clone());

        // Point the viewport at this timeline frame (pose + camera), then queue
        // the capture for the GL thread to render and save.
        {
            let mut vp = self.viewport_settings.lock().unwrap();
            self.editor.preview_anim = None;
            self.editor.current_frame = frame as f32;
            // Export always bakes in the timeline camera (keyframes).
            self.editor.sync_to_viewport(&mut vp, job.fps, true);
            // Without camera keyframes, keep the Editor's framing on every frame.
            if let Some(cam) = job.frozen_camera {
                vp.pan_x = cam.pan[0];
                vp.pan_y = cam.pan[1];
                vp.pan_z = cam.pan[2];
                vp.yaw = cam.yaw;
                vp.pitch = cam.pitch;
                vp.distance = cam.distance;
                vp.fov_deg = cam.fov_deg;
            }
        }
        let ch_specs = self.editor.channel_model_specs();
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.sync_editor_channel_models(&ch_specs);
                guard.enqueue_capture(viewport3d::CaptureRequest {
                    w: job.res_w as i32,
                    h: job.res_h as i32,
                    out,
                });
            }
        }
        job.next += 1;

        {
            let mut g = self.state.lock().unwrap();
            g.status = format!("Exporting frame {}/{}", job.next, job.frames.len());
        }
    }

    /// Encode / move the captured frames into the final output and clear the job.
    fn finish_export_job(&mut self) {
        let Some(job) = self.export_job.take() else {
            return;
        };
        let root = self.root();
        let ffmpeg = self.cfg.ffmpeg.clone();
        let state = Arc::clone(&self.state);
        let status_done = self.i18n.t("status_done");

        thread::spawn(move || {
            let result: Result<String, String> = (|| {
                match job.format {
                    ExportFormat::Png => {
                        let images_dir = root.join("renders/images");
                        let _ = fs::create_dir_all(&images_dir);
                        let src = job
                            .written
                            .first()
                            .ok_or_else(|| "No frame captured".to_string())?;
                        let dst = images_dir.join(format!("editor_{}_f{}.png", chrono_like_stamp(), job.single_frame));
                        fs::copy(src, &dst).map_err(|e| e.to_string())?;
                        Ok(format!("IMAGE_OK:{}", dst.display()))
                    }
                    ExportFormat::Jpg => {
                        let images_dir = root.join("renders/images");
                        let _ = fs::create_dir_all(&images_dir);
                        let src = job
                            .written
                            .first()
                            .ok_or_else(|| "No frame captured".to_string())?;
                        let dst = images_dir.join(format!("editor_{}_f{}.jpg", chrono_like_stamp(), job.single_frame));
                        // Quality 60-100 -> ffmpeg -q:v 2 (best) .. 31 (worst).
                        let q = job.jpg_quality.clamp(60, 100) as i32;
                        let qv = 2 + (100 - q) * 29 / 40;
                        let out = Command::new(&ffmpeg)
                            .args(["-y", "-i"])
                            .arg(src)
                            .args(["-q:v", &qv.to_string()])
                            .arg(&dst)
                            .output()
                            .map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).to_string());
                        }
                        Ok(format!("IMAGE_OK:{}", dst.display()))
                    }
                    ExportFormat::Video => {
                        let video_dir = root.join("renders/video");
                        let _ = fs::create_dir_all(&video_dir);
                        let (ext, codec): (&str, Vec<&str>) = match job.video_kind {
                            ExportVideoKind::Mp4 => ("mp4", vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"]),
                            ExportVideoKind::Mov => ("mov", vec!["-c:v", "prores_ks", "-profile:v", "3"]),
                            ExportVideoKind::Webm => ("webm", vec!["-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0"]),
                        };
                        let out_path = video_dir.join(format!(
                            "editor_export_{}_{}fps.{}",
                            chrono_like_stamp(),
                            job.fps,
                            ext
                        ));
                        let pattern = job.frames_dir.join("frame_%04d.png");
                        let mut cmd = Command::new(&ffmpeg);
                        cmd.args(["-y", "-framerate", &job.fps.to_string(), "-i"])
                            .arg(&pattern)
                            .args(&codec)
                            .arg(&out_path);
                        let out = cmd.output().map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).to_string());
                        }
                        Ok(format!("VIDEO_OK:{}", out_path.display()))
                    }
                }
            })();

            refresh_workspace_state(&root, &state);
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match result {
                Ok(msg) => {
                    guard.status = status_done;
                    guard.logs.push(msg);
                }
                Err(e) => {
                    guard.status = "Export failed.".to_string();
                    guard.logs.push(format!("EXPORT ERROR: {e}"));
                }
            }
        });
    }

    /// Save the current Editor scene as a self-contained `.sofedit.json`
    /// Build the current Editor + viewport state into a serializable project
    /// with all model paths normalized relative to the project root. Shared by
    /// the explicit "Save Project" dialog and the silent autosave.
    fn build_editor_project(&self) -> EditorProject {
        let (use_custom_lights, lights, ambient, particles, post_fx, use_post_fx, render_mode, deadlock_style) = {
            let vp = self.viewport_settings.lock().unwrap();
            (
                vp.use_custom_lights,
                vp.lights.clone(),
                vp.ambient_strength,
                vp.particles.clone(),
                vp.post_fx,
                vp.use_post_fx,
                vp.render_mode,
                vp.deadlock_style,
            )
        };
        let root = self.root();
        let model_glb = self.preview_glb.as_ref().map(|p| {
            p.strip_prefix(&root).unwrap_or(p).display().to_string()
        });
        let mut project = self.editor.to_project(
            self.render_fps,
            model_glb,
            use_custom_lights,
            lights,
            ambient,
            particles,
            post_fx,
            use_post_fx,
        );
        for ch in &mut project.channels {
            if let Some(ref p_str) = ch.glb {
                let pb = PathBuf::from(p_str);
                ch.glb = Some(pb.strip_prefix(&root).unwrap_or(&pb).display().to_string());
            }
        }
        project.render_mode = render_mode;
        project.deadlock_style = deadlock_style;
        project
    }

    /// Fixed autosave file so Editor work survives tab/page switches and app
    /// restarts without the user ever clicking "Save Project".
    fn autosave_path(&self) -> PathBuf {
        self.root()
            .join("scenes/editor_projects")
            .join("_autosave.sofedit.json")
    }

    /// Silently persist the Editor to the autosave file. Cheap enough to call on
    /// edits / page switches; never prompts and never logs on success.
    fn autosave_editor_project(&self) {
        let project = self.build_editor_project();
        let path = self.autosave_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(txt) = serde_json::to_string(&project) {
            let _ = fs::write(&path, txt);
        }
    }

    /// project (no Blender involved). Lives in `scenes/editor_projects/`.
    fn save_editor_project(&self) {
        let root = self.root();
        let project = self.build_editor_project();
        let dir = root.join("scenes/editor_projects");
        let _ = fs::create_dir_all(&dir);
        let default_name = format!("{}_scene.sofedit.json", chrono_like_date());
        let picked = rfd::FileDialog::new()
            .set_directory(&dir)
            .set_file_name(&default_name)
            .add_filter("SourceOpenFilm Project", &["json"])
            .save_file();
        let Some(mut path) = picked else {
            return;
        };
        // Keep the `.sofedit.json` convention if the user didn't type an ext.
        if path.extension().is_none() {
            path.set_extension("sofedit.json");
        }
        match serde_json::to_string_pretty(&project) {
            Ok(txt) => match fs::write(&path, txt) {
                Ok(()) => Self::push_log(&self.state, format!("Project saved: {}", path.display())),
                Err(e) => Self::push_log(&self.state, format!("Save failed: {e}")),
            },
            Err(e) => Self::push_log(&self.state, format!("Serialize failed: {e}")),
        }
    }

    /// Load a `.sofedit.json` project back into the Editor + viewport.
    fn load_editor_project(&mut self) {
        let root = self.root();
        let dir = root.join("scenes/editor_projects");
        let picked = rfd::FileDialog::new()
            .set_directory(if dir.is_dir() { dir } else { root.clone() })
            .add_filter("SourceOpenFilm Project", &["json"])
            .pick_file();
        let Some(path) = picked else {
            return;
        };
        self.load_editor_project_from_path(&path);
    }

    /// Load a project file by path into the Editor + viewport. Returns `true`
    /// on success. Shared by the Timeline "Load Project" button and Export.
    fn load_editor_project_from_path(&mut self, path: &Path) -> bool {
        self.load_editor_project_from_path_inner(path, false)
    }

    fn load_editor_project_from_path_inner(&mut self, path: &Path, defer_bg: bool) -> bool {
        let root = self.root();
        let txt = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                Self::push_log(&self.state, format!("Read failed: {e}"));
                return false;
            }
        };
        let project: EditorProject = match serde_json::from_str(&txt) {
            Ok(p) => p,
            Err(e) => {
                Self::push_log(&self.state, format!("Invalid project file: {e}"));
                return false;
            }
        };

        // Apply timeline/transform/bg/resolution onto the Editor.
        self.editor.apply_project(&project);
        self.render_fps = project.fps;

        // Apply viewport-owned fields (lights / particles / post-fx).
        {
            let mut vp = self.viewport_settings.lock().unwrap();
            vp.use_custom_lights = project.use_custom_lights;
            vp.lights = project.lights.clone();
            vp.ambient_strength = project.ambient_strength;
            vp.particles = project.particles.clone();
            vp.post_fx = project.post_fx;
            vp.use_post_fx = project.use_post_fx;
            vp.render_mode = project.render_mode;
            vp.deadlock_style = project.deadlock_style;
        }

        // Resolve relative model paths for EVERY channel & sync persistent GPU pool.
        let resolve_rel = |rel: &Path| -> Option<PathBuf> {
            let candidate = root.join(rel);
            if candidate.is_file() {
                Some(candidate)
            } else if rel.is_file() {
                Some(rel.to_path_buf())
            } else {
                None
            }
        };
        for ch in &mut self.editor.channels {
            if let Some(ref p) = ch.glb.clone() {
                ch.glb = resolve_rel(p);
            }
        }
        if let Some(ref p) = self.editor.active_model_glb.clone() {
            self.editor.active_model_glb = resolve_rel(p);
        }
        self.sync_editor_channel_pool();

        // Restore or defer Editor background so picking/opening models in other pages never loads maps.
        let bg_path = project.bg_path.as_ref().map(PathBuf::from);
        if defer_bg {
            self.pending_editor_bg = Some((project.bg_kind, bg_path));
        } else {
            self.pending_editor_bg = None;
            self.request_viewport_background(project.bg_kind, bg_path);
        }

        Self::push_log(&self.state, format!("Project loaded: {}", path.display()));
        true
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;

        // Drive an in-progress Export frame-capture job (queues the next frame
        // once the renderer finished the previous one) and keep repainting.
        if self.export_job.is_some() {
            self.process_export_job();
            ctx.request_repaint();
        }

        // Handle drag & drop of custom animation files
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if matches!(ext.as_str(), "glb" | "gltf" | "fbx" | "blend") {
                self.import_custom_animation_file(path);
            }
        }

        let vp_anims: Vec<(String, f32)> = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.loaded_anim_names())
            .unwrap_or_default();

        let bone_names: Vec<String> = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.scene_bone_names())
            .unwrap_or_default();

        // Sync model when switching workspaces so Editor uses its persistent
        // multi-channel GPU pool without ever reloading or colliding with Animator/Composition.
        if self.page != self.last_page {
            // Autosave Editor work whenever we leave the Editor page so nothing
            // is lost switching to Viewer/Animator/Composition or on restart.
            if self.last_page == WorkspacePage::Editor {
                self.autosave_editor_project();
            }
            match self.page {
                WorkspacePage::Animator => {
                    self.viewport_settings.lock().unwrap().use_editor_channels = false;
                    if self.animator.model_glb.is_none() {
                        self.animator.model_glb = self.editor.active_model_glb.clone();
                    }
                    let in_face = self.animator.sub_tab == AnimatorSubTab::Facial;
                    if let Some(ref glb) = self.animator.model_glb.clone() {
                        let loaded = self.viewport_settings.lock().unwrap().loaded_glb.clone();
                        if loaded.as_ref() != Some(glb) {
                            if in_face {
                                self.pending_face_focus_glb = Some(glb.clone());
                            }
                            self.request_viewport_load(glb.clone());
                        } else if in_face {
                            self.focus_camera_on_face();
                        }
                    }
                    self.viewport_settings.lock().unwrap().show_skeleton = !in_face;
                }
                WorkspacePage::Editor => {
                    self.viewport_settings.lock().unwrap().use_editor_channels = true;
                    if let Some((bg_kind, bg_path)) = self.pending_editor_bg.take() {
                        self.request_viewport_background(bg_kind, bg_path);
                    }
                    self.sync_editor_channel_pool();
                }
                WorkspacePage::Composition => {
                    self.viewport_settings.lock().unwrap().use_editor_channels = false;
                    // Composition uses its own dedicated `paint_renderer` (never Editor's viewport).
                    if self.paint_glb.is_none() {
                        let initial = self
                            .library_preview_glb
                            .clone()
                            .or_else(|| self.preview_glb.clone());
                        if let Some(glb) = initial {
                            self.request_paint_load(glb);
                        }
                    }
                }
                _ => {
                    self.viewport_settings.lock().unwrap().use_editor_channels = false;
                }
            }
            self.last_page = self.page.clone();
        }

        if self.page == WorkspacePage::Animator && !self.show_settings {
            if self.animator.playing {
                self.animator.current_frame += dt * self.animator.fps.max(1) as f32;
                if self.animator.current_frame > self.animator.total_frames as f32 {
                    if self.animator.looping {
                        self.animator.current_frame = 1.0;
                    } else {
                        self.animator.current_frame = self.animator.total_frames as f32;
                        self.animator.playing = false;
                    }
                }
            }
            let mut vp = self.viewport_settings.lock().unwrap();
            self.animator.sync_to_viewport(&mut vp);
            if vp.auto_rotate {
                vp.yaw += dt * 0.65;
            }
            let ready_for_face_focus = self
                .pending_face_focus_glb
                .as_ref()
                .map(|want| vp.loading_glb.is_none() && vp.loaded_glb.as_ref() == Some(want))
                .unwrap_or(false);
            drop(vp);
            if ready_for_face_focus {
                self.pending_face_focus_glb = None;
                self.focus_camera_on_face();
            }
        } else if self.page == WorkspacePage::Editor && !self.show_settings {
            let active_ch_loaded = self
                .viewport_renderer
                .as_ref()
                .and_then(|r| r.lock().ok())
                .map(|r| r.is_active_channel_loaded())
                .unwrap_or(false);
            if active_ch_loaded {
                self.editor.ensure_default_clip(&vp_anims, self.render_fps);
            }
            if let Some(ref mut prev) = self.editor.preview_anim {
                if prev.playing {
                    let dur = prev.duration.max(0.05);
                    prev.time = (prev.time + dt) % dur;
                }
            } else if self.editor.playing {
                self.editor.current_frame += dt * self.render_fps as f32;
                if self.editor.current_frame > self.editor.total_frames as f32 {
                    self.editor.current_frame = 1.0;
                }
            }
            // Apply the timeline camera only on playback or when the frame
            // changed (scrub/jump), and only when "follow timeline" is on. While
            // parked, leave the camera to the user so they can orbit/pan and
            // store keyframes.
            let cur_i = self.editor.current_frame.round() as i32;
            let frame_changed = cur_i != self.editor.last_cam_applied_frame;
            let apply_cam =
                self.editor.follow_camera_timeline && (self.editor.playing || frame_changed);
            self.editor.last_cam_applied_frame = cur_i;
            let mut vp = self.viewport_settings.lock().unwrap();
            vp.bone_easing = viewport3d::AnimEasing::Linear;
            self.editor.sync_to_viewport(&mut vp, self.render_fps, apply_cam);
            if vp.auto_rotate {
                vp.yaw += dt * 0.65;
            }
            drop(vp);
            self.sync_editor_channel_pool();
            // Throttled autosave so a crash or window close never loses recent
            // Editor work (clips, bones, channels, transforms, env, camera).
            if self.last_editor_autosave.elapsed().as_secs() >= 5 {
                self.autosave_editor_project();
                self.last_editor_autosave = std::time::Instant::now();
            }
        } else if self.export_job.is_some() {
            // An Export capture is driving the viewport state per frame via
            // `process_export_job`; don't overwrite bone overrides / camera here.
        } else {
            let mut vp = self.viewport_settings.lock().unwrap();
            vp.use_editor_channels = false;
            vp.use_bone_overrides = false;
            vp.use_facial_overrides = false;
            vp.selected_bone = None;
            if vp.loaded_glb.is_some() {
                if vp.playing {
                    let dur = vp.anim_duration.max(0.01);
                    vp.current_time = (vp.current_time + dt * vp.speed) % dur;
                }
                if vp.auto_rotate {
                    vp.yaw += dt * 0.65;
                }
            }
        }

        // Advance the independent Viewer preview (its own animation/auto-rotate).
        if self.page == WorkspacePage::Viewer && self.viewer_tab == ViewerTab::Library {
            let mut pv = self.preview_settings.lock().unwrap();
            if pv.loaded_glb.is_some() {
                if pv.playing {
                    let dur = pv.anim_duration.max(0.01);
                    pv.current_time = (pv.current_time + dt * pv.speed) % dur;
                }
                if pv.auto_rotate {
                    pv.yaw += dt * 0.65;
                }
            }
        }

        // Advance Composition's dedicated Paint 3D viewport auto-rotate independently.
        if self.page == WorkspacePage::Composition && !self.show_settings {
            let mut pv = self.paint_settings.lock().unwrap();
            if pv.loaded_glb.is_some() && pv.auto_rotate {
                pv.yaw += dt * 0.65;
            }
        }

        let any_ch_loading = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.any_channel_loading())
            .unwrap_or(false);
        let anim_running = {
            let vp = self.viewport_settings.lock().unwrap();
            let previewing_anim = self
                .editor
                .preview_anim
                .as_ref()
                .map(|p| p.playing)
                .unwrap_or(false);
            let editor_active = vp.loading_glb.is_some()
                || vp.loading_env.is_some()
                || any_ch_loading
                || ((vp.loaded_glb.is_some() || vp.use_editor_channels)
                    && ((self.page == WorkspacePage::Editor
                        && (self.editor.playing || previewing_anim || vp.auto_rotate))
                        || (self.page == WorkspacePage::Animator
                            && (self.animator.playing || vp.auto_rotate))));
            drop(vp);
            // The Viewer library uses the independent preview renderer.
            let preview_active = self.page == WorkspacePage::Viewer
                && self.viewer_tab == ViewerTab::Library
                && {
                    let pv = self.preview_settings.lock().unwrap();
                    pv.loading_glb.is_some()
                        || (pv.loaded_glb.is_some() && (pv.playing || pv.auto_rotate))
                };
            // Composition uses its own dedicated Paint 3D renderer.
            let paint_active = self.page == WorkspacePage::Composition && {
                let pv = self.paint_settings.lock().unwrap();
                pv.loading_glb.is_some()
                    || (pv.loaded_glb.is_some() && (self.composition.painting || pv.auto_rotate))
            };
            editor_active || preview_active || paint_active
        };

        let newly_cloned = {
            let mut guard = self.state.lock().unwrap();
            guard.cloned_vpk_path.take()
        };
        if let Some(cloned_path) = newly_cloned {
            self.cfg.deadlock_vpk = cloned_path;
            self.cfg.vpk_mode = "cloned_mirror".to_string();
            self.save_config();
            // Lock onto the clone and refresh the library now it exists.
            self.enforce_clone_only();
            self.refresh_workspace();
        }

        let snapshot = {
            let guard = self.state.lock().unwrap();
            (
                guard.busy,
                guard.status.clone(),
                guard.progress,
                guard.progress_label.clone(),
                guard.logs.clone(),
                guard.vpk_entries.clone(),
                guard.vpk_particles.clone(),
                guard.local_glbs.clone(),
                guard.local_maps.clone(),
                guard.scenes.clone(),
                guard.videos.clone(),
                guard.armatures.clone(),
                guard.blend_animations.clone(),
            )
        };
        let (
            busy,
            status,
            progress,
            progress_label,
            logs,
            _vpk_entries,
            vpk_particles,
            local_glbs,
            local_maps,
            scenes,
            _videos,
            _armatures,
            _blend_animations,
        ) = snapshot;

        let update_avail_banner = {
            let guard = self.state.lock().unwrap();
            guard
                .update_check
                .as_ref()
                .filter(|u| u.update_available)
                .map(|u| u.latest_version.clone())
        };
        let checking_upd = {
            let guard = self.state.lock().unwrap();
            guard.update_checking || guard.update_applying
        };

        if anim_running {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if busy || checking_upd {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        let root = self.root();

        // 1. VERY BOTTOM: DaVinci Resolve style workspace switcher with ONLY Viewer & Editor!
        egui::TopBottomPanel::bottom("davinci_switcher")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let total_w = ui.available_width();
                    let bar_w = 660.0_f32;
                    ui.add_space(((total_w - bar_w) * 0.5).max(0.0));

                    for (target_page, icon, key) in [
                        (WorkspacePage::Viewer, Icon::ViewInAr, "page_viewer"),
                        (WorkspacePage::Composition, Icon::Brush, "page_composition"),
                        (WorkspacePage::Animator, Icon::Animation, "page_animator"),
                        (WorkspacePage::Editor, Icon::Movie, "page_editor"),
                        (WorkspacePage::Export, Icon::Download, "page_export"),
                    ] {
                        let active = !self.show_settings && self.page == target_page;
                        let lbl = self.i18n.t(key);
                        let btn = if active {
                            icons::accent_button(ctx, icon, &lbl).min_size(egui::vec2(122.0, 28.0))
                        } else {
                            icons::button(ctx, icon, &lbl).min_size(egui::vec2(122.0, 28.0))
                        };
                        if ui.add(btn).clicked() {
                            self.page = target_page;
                            self.show_settings = false;
                        }
                    }
                });
            });

        // 2. ABOVE DAVINCI BAR: Status & collapsible console logs
        egui::TopBottomPanel::bottom("logs_panel")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_DARK())
                    .inner_margin(egui::Margin::symmetric(14.0, 5.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if busy {
                        ui.spinner();
                        if let Some(p) = progress {
                            let pct = (p.clamp(0.0, 1.0) * 100.0).round() as u32;
                            let bar_text = if progress_label.is_empty() {
                                format!("{}%", pct)
                            } else {
                                format!("{}% · {}", pct, progress_label)
                            };
                            ui.add(
                                egui::ProgressBar::new(p.clamp(0.0, 1.0))
                                    .desired_width(280.0)
                                    .text(bar_text)
                                    .animate(true),
                            );
                        }
                    }
                    ui.strong(&status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let arrow = if self.logs_expanded { "v" } else { "^" };
                        if ui
                            .button(format!("{} {} ({})", arrow, self.i18n.t("logs_toggle"), logs.len()))
                            .clicked()
                        {
                            self.logs_expanded = !self.logs_expanded;
                        }
                    });
                });
                if self.logs_expanded || busy {
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(120.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &logs {
                                ui.monospace(egui::RichText::new(line).small().color(theme::TEXT_MUTED()));
                            }
                        });
                }
            });

        // 3. TOP BAR: App brand + Safety badge + Viewer sub-tabs (when in Viewer) + Settings icon + Language
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(ref tex) = self.app_icon_tex {
                        ui.add(egui::Image::new((tex.id(), egui::vec2(22.0, 22.0))));
                    }
                    ui.heading(egui::RichText::new(self.i18n.t("app_title")).strong());
                    let ver_btn = egui::Button::new(
                        egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .small()
                            .strong()
                            .color(theme::ACCENT_BLUE()),
                    )
                    .fill(theme::ACCENT_BLUE().linear_multiply(0.14))
                    .stroke(egui::Stroke::new(1.0_f32, theme::ACCENT_BLUE().linear_multiply(0.45)))
                    .rounding(egui::Rounding::same(10.0));
                    if ui
                        .add(ver_btn)
                        .on_hover_text(self.i18n.t("set_cat_patch_notes"))
                        .clicked()
                    {
                        self.show_settings = true;
                        self.settings_cat = SettingsCategory::PatchNotes;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let set_lbl = self.i18n.t("btn_settings");
                        let set_btn = icons::toggle_button(ctx, self.show_settings, Icon::Settings, &set_lbl);
                        if ui.add(set_btn).clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        if ui
                            .add(icons::button(ctx, Icon::Help, &self.i18n.t("btn_help_discord")))
                            .on_hover_text(self.i18n.t("btn_help_discord_tip"))
                            .clicked()
                        {
                            ctx.open_url(egui::OpenUrl::new_tab("https://discord.gg/AxJJRSh23z"));
                        }
                        if ui
                            .add(icons::button(ctx, Icon::Favorite, &self.i18n.t("btn_donate")))
                            .on_hover_text(self.i18n.t("btn_donate_tip"))
                            .clicked()
                        {
                            ctx.open_url(egui::OpenUrl::new_tab("https://ko-fi.com/vixcho"));
                        }
                        let upd_lbl = if let Some(ref new_v) = update_avail_banner {
                            format!("{} v{}", self.i18n.t("btn_auto_update"), new_v)
                        } else {
                            self.i18n.t("btn_auto_update")
                        };
                        let upd_btn = if update_avail_banner.is_some() {
                            icons::accent_button(ctx, Icon::Update, &upd_lbl)
                        } else {
                            icons::button(ctx, Icon::Update, &upd_lbl)
                        };
                        if ui
                            .add_enabled(!checking_upd, upd_btn)
                            .on_hover_text(self.i18n.t("upd_toolbar_tip"))
                            .clicked()
                        {
                            self.show_settings = true;
                            self.settings_cat = SettingsCategory::Updates;
                            self.check_for_updates();
                        }
                        let missing_tools = self.missing_tools_count();
                        if missing_tools > 0 {
                            let warn_lbl = self.i18n.tf("tools_missing_badge", "count", missing_tools);
                            if ui
                                .add(icons::accent_button(ctx, Icon::Settings, &warn_lbl))
                                .clicked()
                            {
                                self.show_settings = true;
                            }
                        }
                        if ui.add(icons::button(ctx, Icon::Refresh, &self.i18n.t("btn_refresh"))).clicked() {
                            self.i18n.scan_languages(&root);
                            self.refresh_workspace();
                        }
                        if ui.add(icons::button(ctx, Icon::FolderOpen, &self.i18n.t("btn_open_folder"))).clicked() {
                            self.open_with_system(&root);
                        }
                        let current_label = self
                            .i18n
                            .available
                            .iter()
                            .find(|l| l.code == self.i18n.current_code)
                            .map(|l| l.label.clone())
                            .unwrap_or_else(|| self.i18n.current_code.clone());
                        let mut chosen_code: Option<String> = None;
                        egui::ComboBox::from_id_salt("lang_selector")
                            .selected_text(format!("{}: {}", self.i18n.t("language_label"), current_label))
                            .show_ui(ui, |ui| {
                                for opt in &self.i18n.available {
                                    if ui
                                        .selectable_label(opt.code == self.i18n.current_code, &opt.label)
                                        .clicked()
                                    {
                                        chosen_code = Some(opt.code.clone());
                                    }
                                }
                            });
                        if let Some(code) = chosen_code {
                            self.i18n.set_language(&root, &code);
                            self.cfg.language = code;
                            self.save_config();
                        }
                    });
                });

                if !self.show_settings && self.page == WorkspacePage::Viewer {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for (t, icon, key) in [
                            (ViewerTab::Library, Icon::ViewInAr, "tab_library"),
                            (ViewerTab::BrowseVpk, Icon::Download, "tab_browse_vpk"),
                            (ViewerTab::Sources, Icon::Sync, "tab_sources"),
                        ] {
                            let active = self.viewer_tab == t;
                            let lbl = self.i18n.t(key);
                            let btn = icons::toggle_button(ctx, active, icon, &lbl);
                            if ui.add(btn).clicked() {
                                self.viewer_tab = t;
                            }
                        }
                    });
                }
            });

        // 4. CENTRAL WORKSPACE
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_DARK())
                    .inner_margin(egui::Margin::same(10.0)),
            )
            .show(ctx, |ui| {
                if self.show_settings {
                    self.draw_settings_panel(ui, ctx, busy);
                    return;
                }

                // Safety gate: the app only works with a CLONE of the game's
                // VPKs, never the originals. Until a clone exists, block the
                // workspace and require the user to clone first.
                if !self.has_clone() {
                    self.draw_clone_gate(ui, busy);
                    return;
                }

                match self.page {
                    WorkspacePage::Editor => {
                        let avail_h = ui.available_height();
                        // Timeline height grows with the number of model channels
                        // (each character gets its own clip/bone row) so the
                        // tracks never overflow into the viewport above.
                        let n_ch = self.editor.channels.len().max(1) as f32;
                        let row_h = if n_ch <= 3.0 { 29.0 } else { (29.0 - (n_ch - 3.0) * 2.0).max(18.0) };
                        let tracks_h = 24.0 + (n_ch + 2.0) * (row_h + 5.0);
                        let timeline_h = (155.0 + tracks_h).clamp(250.0, (avail_h - 240.0).max(250.0));
                        let top_h = (avail_h - timeline_h - 8.0).max(240.0);
                        let (char_base_center, part_groups) = self
                            .viewport_renderer
                            .as_ref()
                            .and_then(|r| r.lock().ok())
                            .map(|r| (r.character_center(), r.scene_part_groups()))
                            .unwrap_or_else(|| (glam::Vec3::new(0.0, 1.0, 0.0), Vec::new()));

                        let mut pending_action = EditorAction::None;
                        ui.allocate_ui(egui::vec2(ui.available_width(), top_h), |ui| {
                            ui.columns(2, |cols| {
                                {
                                    let mut vp_guard = self.viewport_settings.lock().unwrap();
                                    pending_action = draw_editor_left_panel(
                                        &mut cols[0],
                                        &mut self.editor,
                                        &mut vp_guard,
                                        char_base_center,
                                        &self.i18n,
                                        &local_glbs,
                                        &local_maps,
                                        &scenes,
                                        &mut self.preview_glb,
                                        &mut self.import_source_glb,
                                        &mut self.selected_scene,
                                        &vp_anims,
                                        &bone_names,
                                        &part_groups,
                                        &vpk_particles,
                                        self.render_fps,
                                        busy,
                                    );
                                }
                                self.draw_viewport_panel(&mut cols[1], busy, true);
                            });
                        });

                        ui.add_space(6.0);
                        let vp_particles = self.viewport_settings.lock().unwrap().particles.clone();
                        let mut timeline_action = EditorAction::None;
                        egui::ScrollArea::vertical()
                            .max_height(timeline_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                timeline_action = draw_editor_bottom_panel(
                                    ui,
                                    &mut self.editor,
                                    &vp_anims,
                                    &vp_particles,
                                    &self.i18n,
                                    self.render_fps,
                                );
                            });
                        // The timeline only emits project save/load; prefer it
                        // when the left panel produced nothing this frame.
                        if matches!(pending_action, EditorAction::None) {
                            pending_action = timeline_action;
                        }

                        match pending_action {
                            EditorAction::None => {}
                            EditorAction::LoadGlb(glb) => {
                                self.editor.clips.clear();
                                self.editor.selected_clip_idx = None;
                                if viewport3d::is_hideout_map(&glb) {
                                    self.editor.char_pos = editor::EditorState::LOBBY_NATIVE;
                                    self.editor.char_rot_deg = [0.0, 0.0, 0.0];
                                    self.editor.char_scale = 1.0;
                                    let mut vp = self.viewport_settings.lock().unwrap();
                                    viewport3d::frame_camera_on_lobby_origin(&mut vp);
                                }
                                self.editor.set_active_model(Some(glb));
                                self.sync_editor_channel_pool();
                            }
                            EditorAction::ImportCustomAnim => {
                                if let Some(file) = rfd::FileDialog::new()
                                    .add_filter("Animations", &["sofanim.json", "json", "glb", "gltf", "fbx", "blend"])
                                    .pick_file()
                                {
                                    self.import_custom_animation_file(file);
                                }
                            }
                            EditorAction::ImportLocalGlb(glb) => {
                                self.request_viewport_merge_anims(glb.clone());
                                if let Some(sc) = self.selected_scene.clone() {
                                    self.import_anims_into_blend(sc, glb);
                                }
                            }
                            EditorAction::SetBackground(kind, path) => {
                                self.pending_editor_bg = None;
                                if kind == BackgroundKind::Env3D {
                                    if let Some(ref p) = path {
                                        if viewport3d::is_hideout_map(p) {
                                            self.editor.env_scale = 1.0;
                                            self.editor.env_rot_y = 0.0;
                                            let origin = viewport3d::hideout_lobby_env_origin(1.0, 0.0);
                                            self.editor.env_pos = origin;
                                            let mut vp = self.viewport_settings.lock().unwrap();
                                            vp.env_scale = 1.0;
                                            vp.env_rot_y = 0.0;
                                            vp.env_pos = origin;
                                            vp.use_map_lights = true;
                                            viewport3d::frame_camera_on_lobby_origin(&mut vp);
                                        }
                                    }
                                }
                                self.request_viewport_background(kind, path);
                            }
                            EditorAction::LoadVpkParticleList => {
                                self.load_vpk_particles();
                            }
                            EditorAction::ExtractVpkParticle(vpcf_path) => {
                                self.extract_vpk_particle(vpcf_path);
                            }
                            EditorAction::BakeAndOpenBlender => {
                                if let Some(sc) = self.selected_scene.clone() {
                                    self.bake_editor_to_blend(sc, true, false);
                                }
                            }
                            EditorAction::BakeAndRenderMp4 => {
                                if let Some(sc) = self.selected_scene.clone() {
                                    self.bake_editor_to_blend(sc, false, true);
                                }
                            }
                            EditorAction::SaveProject => {
                                self.save_editor_project();
                            }
                            EditorAction::LoadProject => {
                                self.load_editor_project();
                            }
                            EditorAction::SwitchChannel(idx) => {
                                // Instant switch: ZERO viewport reload, ZERO camera reset!
                                self.editor.switch_channel(idx);
                                self.preview_glb = self.editor.active_model_glb.clone();
                            }
                            EditorAction::FocusChannel(idx) => {
                                self.editor.switch_channel(idx);
                                self.preview_glb = self.editor.active_model_glb.clone();
                                self.focus_camera_on_channel(idx);
                            }
                            EditorAction::PlaceActiveAtCamera => {
                                self.place_active_model_at_camera();
                            }
                            EditorAction::AddChannel => {
                                self.editor.add_channel();
                                self.sync_editor_channel_pool();
                            }
                            EditorAction::RemoveChannel(idx) => {
                                self.editor.remove_channel(idx);
                                self.sync_editor_channel_pool();
                            }
                            EditorAction::PlaceInLobby(env_origin) => {
                                self.editor.env_pos = env_origin;
                                let mut vp = self.viewport_settings.lock().unwrap();
                                vp.env_pos = env_origin;
                                viewport3d::frame_camera_on_lobby_origin(&mut vp);
                            }
                        }
                    }

                    WorkspacePage::Animator => {
                        let avail_h = ui.available_height();
                        let timeline_h = 236.0_f32;
                        let top_h = (avail_h - timeline_h - 8.0).max(240.0);

                        let (bone_basis, face_cal, alt_bodygroups) = self
                            .viewport_renderer
                            .as_ref()
                            .and_then(|r| r.lock().ok())
                            .map(|r| (r.bone_rest_basis(), r.face_calibration(), r.alt_bodygroup_count()))
                            .unwrap_or_else(|| (animator::BoneBasisMap::new(), None, 0));

                        let mut anim_action = AnimatorAction::None;
                        ui.allocate_ui(egui::vec2(ui.available_width(), top_h), |ui| {
                            ui.columns(2, |cols| {
                                anim_action = draw_animator_left_panel(
                                    &mut cols[0],
                                    &mut self.animator,
                                    &self.i18n,
                                    &local_glbs,
                                    &vp_anims,
                                    &bone_names,
                                    &bone_basis,
                                    face_cal,
                                    alt_bodygroups,
                                    &self.saved_custom_anims,
                                );
                                self.draw_animator_viewport(&mut cols[1], &bone_basis);
                            });
                        });

                        ui.add_space(6.0);
                        let tl_action = draw_animator_timeline(ui, &mut self.animator, &self.i18n);
                        if matches!(anim_action, AnimatorAction::None) {
                            anim_action = tl_action;
                        }

                        match anim_action {
                            AnimatorAction::None => {}
                            AnimatorAction::LoadModel(glb) => {
                                self.animator.model_glb = Some(glb.clone());
                                if self.animator.sub_tab == AnimatorSubTab::Facial {
                                    self.pending_face_focus_glb = Some(glb.clone());
                                }
                                self.request_viewport_load(glb);
                            }
                            AnimatorAction::SaveCurrent => {
                                let custom = self.animator.to_custom_animation();
                                match save_custom_animation(&root, &custom) {
                                    Ok(dst) => {
                                        self.reload_custom_animations();
                                        let msg = format!(
                                            "Saved '{}' -> {}",
                                            custom.name,
                                            dst.file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("")
                                        );
                                        self.animator.set_banner(msg.clone(), false);
                                        self.state.lock().unwrap().status = msg.clone();
                                        Self::push_log(&self.state, format!("ANIM_SAVED: {}", dst.display()));
                                    }
                                    Err(e) => {
                                        self.animator.set_banner(e.clone(), true);
                                        Self::push_log(&self.state, format!("ERROR saving animation: {e}"));
                                    }
                                }
                            }
                            AnimatorAction::ImportFile => {
                                if let Some(file) = rfd::FileDialog::new()
                                    .add_filter("SourceOpenFilm Animations", &["json"])
                                    .pick_file()
                                {
                                    match import_sofanim_file(&root, &file) {
                                        Ok((dst, anim)) => {
                                            self.animator.load_custom_animation(&anim);
                                            self.reload_custom_animations();
                                            let msg = format!("Imported '{}' -> {}", anim.name, dst.display());
                                            self.animator.set_banner(format!("Imported '{}'", anim.name), false);
                                            Self::push_log(&self.state, msg);
                                        }
                                        Err(e) => {
                                            self.animator.set_banner(e.clone(), true);
                                        }
                                    }
                                }
                            }
                            AnimatorAction::ImportJson(raw) => {
                                match import_custom_animation_json(&root, &raw) {
                                    Ok((dst, anim)) => {
                                        self.animator.load_custom_animation(&anim);
                                        self.animator.show_paste_json = false;
                                        self.animator.paste_json_buf.clear();
                                        self.reload_custom_animations();
                                        self.animator.set_banner(format!("Imported '{}'", anim.name), false);
                                        Self::push_log(&self.state, format!("ANIM_IMPORTED: {}", dst.display()));
                                    }
                                    Err(e) => {
                                        self.animator.set_banner(e, true);
                                    }
                                }
                            }
                            AnimatorAction::CopyShareJson(anim) => {
                                if let Ok(json) = serde_json::to_string_pretty(&anim) {
                                    ctx.copy_text(json);
                                    self.animator.set_banner(
                                        format!("Copied '{}' JSON to clipboard — ready to share!", anim.name),
                                        false,
                                    );
                                }
                            }
                            AnimatorAction::OpenAnimsFolder => {
                                let dir = custom_anims_dir(&root);
                                let _ = fs::create_dir_all(&dir);
                                self.open_with_system(&dir);
                            }
                            AnimatorAction::DeleteSaved(path) => {
                                match delete_custom_animation(&root, &path) {
                                    Ok(()) => {
                                        self.reload_custom_animations();
                                        self.animator.set_banner("Deleted saved animation.", false);
                                    }
                                    Err(e) => {
                                        self.animator.set_banner(e, true);
                                    }
                                }
                            }
                            AnimatorAction::SendToEditorAsClip(anim) => {
                                // Built-in defaults already live in `assets/default_animations/`;
                                // user animations persist into `assets/animations/` first.
                                let is_builtin = self
                                    .saved_custom_anims
                                    .iter()
                                    .any(|e| e.is_builtin && e.anim.name == anim.name);
                                let save_res = if is_builtin {
                                    Ok(())
                                } else {
                                    save_custom_animation(&root, &anim).map(|_| ())
                                };
                                if let Err(e) = save_res {
                                    self.animator.set_banner(e, true);
                                } else {
                                    if self.editor.active_model_glb.is_none() {
                                        if let Some(ref g) = self.animator.model_glb {
                                            self.editor.set_active_model(Some(g.clone()));
                                            self.preview_glb = Some(g.clone());
                                        }
                                    }
                                    self.reload_custom_animations();
                                    let clip_name = anim.clip_name();
                                    let dur = anim.duration_secs();
                                    self.editor.add_clip(clip_name.clone(), dur, self.render_fps);
                                    self.editor.bottom_tab = editor::EditorBottomTab::Timeline;
                                    self.page = WorkspacePage::Editor;
                                    self.state.lock().unwrap().status =
                                        format!("Added '{}' to Editor Timeline!", clip_name);
                                }
                            }
                            AnimatorAction::LayerOntoEditor(anim) => {
                                // Overlay BOTH bone keyframes AND facial expression keyframes onto
                                // Editor's current playhead frame (ideal for combining a custom
                                // facial expression with any Deadlock walk/run/emote body clip!).
                                let offset = (self.editor.current_frame.round() as i32 - 1).max(0);
                                let mut max_f = self.editor.total_frames;
                                for (bname, track) in anim.bone_keyframes {
                                    let dst_track = self.editor.bone_keyframes.entry(bname).or_default();
                                    for (f, delta) in track {
                                        let target_f = (f + offset).max(1);
                                        dst_track.insert(target_f, delta);
                                        max_f = max_f.max(target_f + 10);
                                    }
                                }
                                for (f, fp) in anim.facial_keyframes {
                                    let target_f = (f + offset).max(1);
                                    self.editor.facial_keyframes.insert(target_f, fp);
                                    max_f = max_f.max(target_f + 10);
                                }
                                self.editor.total_frames = max_f;
                                if self.editor.active_model_glb.is_none() {
                                    if let Some(ref g) = self.animator.model_glb {
                                        self.editor.set_active_model(Some(g.clone()));
                                        self.preview_glb = Some(g.clone());
                                    }
                                }
                                self.page = WorkspacePage::Editor;
                                self.state.lock().unwrap().status =
                                    format!("Layered '{}' onto Editor at frame {}", anim.name, offset + 1);
                            }
                            AnimatorAction::FocusFace => {
                                self.focus_camera_on_face();
                            }
                            AnimatorAction::FocusBody => {
                                self.focus_camera_on_body();
                            }
                        }
                    }

                    WorkspacePage::Viewer => {
                        self.draw_viewer_page(ui, busy);
                    }

                    WorkspacePage::Composition => {
                        // Direct model selector inside Composition (never loads any background
                        // and never changes Editor's scene or channels).
                        let mut picked_paint_glb: Option<PathBuf> = None;
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(icons::image(&ctx, Icon::ViewInAr, 15.0, theme::ACCENT_AMBER()));
                                ui.strong(
                                    egui::RichText::new(self.i18n.t("comp_model_select"))
                                        .color(theme::ACCENT_AMBER()),
                                );
                                let cur_name = self
                                    .paint_glb
                                    .as_ref()
                                    .and_then(|p| p.file_name())
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("...");
                                egui::ComboBox::from_id_salt("comp_model_picker")
                                    .width(260.0)
                                    .selected_text(cur_name)
                                    .show_ui(ui, |ui| {
                                        for g in &local_glbs {
                                            let lbl = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                            let is_cur = self.paint_glb.as_ref() == Some(g);
                                            if ui.selectable_label(is_cur, lbl).clicked() && !is_cur {
                                                picked_paint_glb = Some(g.clone());
                                            }
                                        }
                                    });
                            });
                        });
                        if let Some(g) = picked_paint_glb {
                            self.request_paint_load(g);
                        }

                        self.composition.sync_to_model(self.paint_glb.as_ref());
                        if let Some(ref r) = self.paint_renderer {
                            if let Ok(guard) = r.lock() {
                                self.composition
                                    .sync_paintable_textures(guard.paintable_tex_names());
                                self.composition.can_undo_paint = guard.can_undo_paint();
                            }
                        }
                        if self.paint_glb.is_some()
                            && self.composition.paintable_textures.is_empty()
                        {
                            ui.ctx().request_repaint();
                        }
                        let mut comp_action =
                            draw_composition_page(ui, &mut self.composition, &self.i18n);

                        let comp_part_groups = self
                            .paint_renderer
                            .as_ref()
                            .and_then(|r| r.lock().ok())
                            .map(|r| r.scene_part_groups())
                            .unwrap_or_default();

                        // 3D paint mode: brush controls + parts toggle on the left,
                        // dedicated Paint 3D viewport (isolated from Editor) on the right.
                        if self.composition.mode == composition::CompositionMode::Paint3D
                            && self.composition.model_dir.is_some()
                        {
                            let avail_h = ui.available_height();
                            ui.allocate_ui(egui::vec2(ui.available_width(), avail_h), |ui| {
                                ui.columns(2, |cols| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("paint_left_scroll")
                                        .max_height(avail_h)
                                        .show(&mut cols[0], |ui| {
                                            let a = composition::draw_paint_controls(
                                                ui,
                                                &mut self.composition,
                                                &self.i18n,
                                            );
                                            if let CompositionAction::None = comp_action {
                                                comp_action = a;
                                            }
                                            if !comp_part_groups.is_empty() {
                                                ui.add_space(6.0);
                                                theme::card_frame().show(ui, |ui| {
                                                    editor::draw_model_parts_ui(
                                                        ui,
                                                        &comp_part_groups,
                                                        &mut self.composition.hidden_parts,
                                                        &mut self.composition.part_search,
                                                        &self.i18n,
                                                        "paint_parts",
                                                    );
                                                });
                                                self.paint_settings.lock().unwrap().hidden_parts =
                                                    self.composition.hidden_parts.clone();
                                            }
                                        });
                                    self.draw_paint_viewport(&mut cols[1], busy);
                                });
                            });
                        }

                        match comp_action {
                            CompositionAction::None => {}
                            CompositionAction::OverridesChanged(table) => {
                                if let Some(ref r) = self.paint_renderer {
                                    if let Ok(mut guard) = r.lock() {
                                        guard.set_texture_overrides(table);
                                    }
                                }
                            }
                            CompositionAction::OpenExternal(path) => {
                                self.open_with_system(&path);
                            }
                            CompositionAction::Log(msg) => {
                                Self::push_log(&self.state, msg);
                            }
                            CompositionAction::BeginPaint => {
                                let sources = self.composition.paint_sources();
                                let locked = self.composition.paint_target.clone();
                                if let Some(ref r) = self.paint_renderer {
                                    if let Ok(mut guard) = r.lock() {
                                        match guard.begin_paint(locked, sources) {
                                            Ok(()) => Self::push_log(
                                                &self.state,
                                                "3D paint session started.",
                                            ),
                                            Err(e) => {
                                                self.composition.painting = false;
                                                Self::push_log(&self.state, e);
                                            }
                                        }
                                    }
                                }
                            }
                            CompositionAction::CommitPaint => {
                                if let Some(custom_dir) = self.composition.custom_dir() {
                                    if let Some(ref r) = self.paint_renderer {
                                        let saved = {
                                            let mut guard = r.lock().unwrap();
                                            guard.commit_paint(&custom_dir)
                                        };
                                        match saved {
                                            Ok(paths) if paths.is_empty() => {
                                                Self::push_log(
                                                    &self.state,
                                                    "3D paint session ended (no changes to save).",
                                                );
                                            }
                                            Ok(paths) => {
                                                self.composition.mark_variants(&paths);
                                                for (_, p) in &paths {
                                                    Self::push_log(
                                                        &self.state,
                                                        format!("Paint saved: {}", p.display()),
                                                    );
                                                }
                                                let table = self.composition.override_table();
                                                if let Ok(mut guard) = r.lock() {
                                                    guard.set_texture_overrides(table);
                                                }
                                            }
                                            Err(e) => Self::push_log(&self.state, e),
                                        }
                                    }
                                }
                            }
                            CompositionAction::UndoPaint => {
                                if let Some(ref r) = self.paint_renderer {
                                    if let Ok(mut guard) = r.lock() {
                                        if guard.undo_paint() {
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                }
                            }
                            CompositionAction::CancelPaint => {
                                if let Some(ref r) = self.paint_renderer {
                                    if let Ok(mut guard) = r.lock() {
                                        guard.cancel_paint();
                                    }
                                }
                                Self::push_log(&self.state, "3D paint cancelled.");
                            }
                            CompositionAction::SaveToLibrary(preset_name) => {
                                match self.composition.save_current_to_library(&preset_name) {
                                    Ok(saved) => {
                                        self.refresh_library_hero_textures();
                                        Self::push_log(
                                            &self.state,
                                            format!("Saved composition '{}' to hero texture library.", saved),
                                        );
                                    }
                                    Err(e) => Self::push_log(&self.state, e),
                                }
                            }
                            CompositionAction::LoadLibraryPreset(idx) => {
                                match self.composition.load_library_preset(idx) {
                                    Ok(loaded) => {
                                        let table = self.composition.override_table();
                                        self.composition.overrides_dirty = false;
                                        if let Some(ref r) = self.paint_renderer {
                                            if let Ok(mut guard) = r.lock() {
                                                guard.cancel_paint();
                                                guard.set_texture_overrides(table);
                                            }
                                        }
                                        Self::push_log(
                                            &self.state,
                                            format!("Loaded hero texture preset '{}'.", loaded),
                                        );
                                    }
                                    Err(e) => Self::push_log(&self.state, e),
                                }
                            }
                            CompositionAction::DeleteLibraryPreset(idx) => {
                                match self.composition.delete_library_preset(idx) {
                                    Ok(deleted) => {
                                        self.refresh_library_hero_textures();
                                        Self::push_log(
                                            &self.state,
                                            format!("Deleted hero texture preset '{}'.", deleted),
                                        );
                                    }
                                    Err(e) => Self::push_log(&self.state, e),
                                }
                            }
                        }
                    }

                    WorkspacePage::Export => {
                        self.draw_export_page(ui, busy);
                    }
                }
            });
    }
}

fn refresh_workspace_state(root: &Path, state: &Arc<Mutex<SharedState>>) {
    let mut glbs = Vec::new();
    for cat in ["heroes", "props", "animations"] {
        collect_files_with_ext(&root.join("assets").join(cat), "glb", &mut glbs);
        collect_files_with_ext(&root.join("assets").join(cat), "gltf", &mut glbs);
    }
    glbs.sort();
    let mut maps = Vec::new();
    collect_files_with_ext(&root.join("assets").join("maps"), "glb", &mut maps);
    collect_files_with_ext(&root.join("assets").join("maps"), "gltf", &mut maps);
    maps = rank_map_files(maps);
    let mut scenes = Vec::new();
    collect_files_with_ext(&root.join("scenes").join("projects"), "blend", &mut scenes);
    collect_files_with_ext(&root.join("scenes").join("templates"), "blend", &mut scenes);
    scenes.sort();
    scenes.reverse();
    let mut videos = Vec::new();
    for ext in ["mp4", "webm", "mov"] {
        collect_files_with_ext(&root.join("renders").join("video"), ext, &mut videos);
    }
    videos.sort();
    videos.reverse();

    if let Ok(mut guard) = state.lock() {
        guard.local_glbs = glbs;
        guard.local_maps = maps;
        guard.scenes = scenes;
        guard.videos = videos;
    }
}

/// Center a sub-rect with `aspect` (w/h) inside `outer`, letterboxing as needed.
fn fit_aspect_rect(outer: egui::Rect, aspect: f32) -> egui::Rect {
    let aspect = aspect.max(0.01);
    let ow = outer.width();
    let oh = outer.height();
    if ow <= 0.0 || oh <= 0.0 {
        return outer;
    }
    let outer_aspect = ow / oh;
    let (w, h) = if outer_aspect > aspect {
        // Outer is wider: fit by height.
        (oh * aspect, oh)
    } else {
        // Outer is taller: fit by width.
        (ow, ow / aspect)
    };
    let center = outer.center();
    egui::Rect::from_center_size(center, egui::vec2(w, h))
}

/// Rank and filter extracted map `.glb`/`.gltf` files for the map picker.
///
/// A single Deadlock map extracts into hundreds of fragments: one big baked
/// world glb (named after the map folder, e.g. `dl_hideout/dl_hideout.glb`)
/// plus many tiny trigger/brush volumes with no visible geometry (a few hundred
/// bytes each). Showing all of them makes users load an empty fragment and see
/// "nothing". This keeps the renderable glbs and, per map folder, puts the full
/// baked map first, then the rest by descending size.
fn rank_map_files(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    // Drop near-empty stub glbs (invisible trigger/brush/logic volumes). Real
    // geometry glbs are well above this; the stubs are ~240-260 bytes.
    const MIN_RENDERABLE_BYTES: u64 = 4 * 1024;
    files.retain(|p| {
        fs::metadata(p).map(|m| m.len() >= MIN_RENDERABLE_BYTES).unwrap_or(true)
    });

    fn folder_name(p: &Path) -> Option<String> {
        p.parent()
            .and_then(|d| d.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
    }
    fn stem(p: &Path) -> Option<String> {
        p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_lowercase())
    }
    files.sort_by(|a, b| {
        let a_full = folder_name(a).is_some() && folder_name(a) == stem(a);
        let b_full = folder_name(b).is_some() && folder_name(b) == stem(b);
        // Group by folder so a map's files stay together.
        let fa = folder_name(a).unwrap_or_default();
        let fb = folder_name(b).unwrap_or_default();
        fa.cmp(&fb)
            // Full baked map first within its folder.
            .then(b_full.cmp(&a_full))
            // Then larger geometry first.
            .then_with(|| {
                let sa = fs::metadata(a).map(|m| m.len()).unwrap_or(0);
                let sb = fs::metadata(b).map(|m| m.len()).unwrap_or(0);
                sb.cmp(&sa)
            })
            .then_with(|| a.cmp(b))
    });
    files
}

fn collect_files_with_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_with_ext(&path, ext, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some(ext) {
            out.push(path);
        }
    }
}

fn sanitize_snake(input: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "scene".to_string()
    } else {
        out
    }
}

fn chrono_like_date() -> String {
    if let Ok(out) = Command::new("date").arg("+%Y-%m-%d").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    "2026-01-01".to_string()
}

fn chrono_like_stamp() -> String {
    if let Ok(out) = Command::new("date").arg("+%Y%m%d_%H%M%S").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    "snap".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ToolStatus {
    Ready(PathBuf),
    NotExecutable(PathBuf),
    Missing(PathBuf),
}

impl ToolStatus {
    fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    fn display_path(&self) -> String {
        match self {
            Self::Ready(p) | Self::NotExecutable(p) | Self::Missing(p) => p.display().to_string(),
        }
    }
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn user_home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Detect the user's Steam Deadlock directory across Linux (native + Flatpak) and Windows.
fn detect_default_deadlock_dir() -> PathBuf {
    let candidates: Vec<PathBuf> = if cfg!(target_os = "windows") {
        vec![
            PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\Deadlock"),
            PathBuf::from(r"C:\Program Files\Steam\steamapps\common\Deadlock"),
            PathBuf::from(r"D:\SteamLibrary\steamapps\common\Deadlock"),
            PathBuf::from(r"E:\SteamLibrary\steamapps\common\Deadlock"),
        ]
    } else {
        let home = user_home_dir();
        vec![
            home.join(".local/share/Steam/steamapps/common/Deadlock"),
            home.join(".steam/steam/steamapps/common/Deadlock"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common/Deadlock"),
        ]
    };
    for c in &candidates {
        if c.join("game/citadel/pak01_dir.vpk").is_file() {
            return c.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("Deadlock"))
}

fn default_source2viewer_path(root: &Path) -> PathBuf {
    if cfg!(target_os = "windows") {
        root.join("tools/source2viewer/Source2Viewer-CLI.exe")
    } else {
        root.join("tools/source2viewer/Source2Viewer-CLI")
    }
}

fn default_tool_binary(name: &str) -> String {
    if cfg!(target_os = "windows") {
        if name == "blender" {
            let base = PathBuf::from(r"C:\Program Files\Blender Foundation");
            if let Ok(rd) = fs::read_dir(&base) {
                let mut exes: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path().join("blender.exe"))
                    .filter(|p| p.is_file())
                    .collect();
                exes.sort();
                if let Some(latest) = exes.pop() {
                    return latest.display().to_string();
                }
            }
        }
        name.to_string()
    } else {
        let usr = PathBuf::from("/usr/bin").join(name);
        if usr.is_file() {
            usr.display().to_string()
        } else {
            name.to_string()
        }
    }
}

/// Cross-platform Python 3 launcher (`python3` on Unix; `python` or `py -3` on Windows).
fn python_command() -> Command {
    if cfg!(target_os = "windows") {
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let p = dir.join("python.exe");
                if p.is_file() && !p.to_string_lossy().to_lowercase().contains("windowsapps") {
                    return Command::new(p);
                }
            }
            for dir in std::env::split_paths(&paths) {
                let py = dir.join("py.exe");
                if py.is_file() {
                    let mut c = Command::new(py);
                    c.arg("-3");
                    return c;
                }
            }
        }
        Command::new("python")
    } else {
        Command::new("python3")
    }
}

/// Open a file or folder with the OS file manager / default viewer on Linux, Windows, or macOS.
fn spawn_open_with_os(path: &Path) {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

fn check_tool_status(raw: &str, root: &Path) -> ToolStatus {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ToolStatus::Missing(PathBuf::from("(not configured)"));
    }

    let expanded: PathBuf = if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        user_home_dir().join(rest)
    } else {
        PathBuf::from(trimmed)
    };

    let check_candidate = |p: &Path| -> Option<ToolStatus> {
        if p.is_file() {
            return Some(if is_executable_file(p) {
                ToolStatus::Ready(p.to_path_buf())
            } else {
                ToolStatus::NotExecutable(p.to_path_buf())
            });
        }
        if cfg!(target_os = "windows") && p.extension().is_none() {
            let with_exe = p.with_extension("exe");
            if with_exe.is_file() {
                return Some(ToolStatus::Ready(with_exe));
            }
        }
        None
    };

    // Explicit path (absolute or containing a path separator / dot prefix)
    if expanded.is_absolute() || trimmed.contains('/') || trimmed.contains('\\') || trimmed.starts_with('.') {
        let resolved = if expanded.is_absolute() {
            expanded
        } else {
            root.join(expanded)
        };
        if let Some(st) = check_candidate(&resolved) {
            return st;
        }
        return ToolStatus::Missing(resolved);
    }

    // Bare binary name: search $PATH (cross-platform separator via `split_paths`)
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(trimmed);
            if let Some(st) = check_candidate(&cand) {
                return st;
            }
        }
    }
    ToolStatus::Missing(expanded)
}

fn find_project_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("config").is_dir() {
            return cwd;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors() {
            if anc.join("config").is_dir() && anc.join("scripts").is_dir() {
                return anc.to_path_buf();
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn read_local_build_info(root: &Path) -> LocalBuildInfo {
    let p = root.join("version.json");
    if let Ok(raw) = fs::read_to_string(p) {
        if let Ok(info) = serde_json::from_str::<LocalBuildInfo>(&raw) {
            return info;
        }
    }
    LocalBuildInfo::default()
}

/// Remove leftover updater artifacts (`.old` / `.new` binaries and `_update_tmp/`) cleanly.
fn cleanup_old_updater_files(root: &Path) {
    let tmp = root.join("_update_tmp");
    if tmp.exists() {
        let _ = fs::remove_dir_all(&tmp);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(name) = exe.file_name().and_then(|s| s.to_str()) {
            for suffix in [".old", ".new"] {
                let leftover = exe.with_file_name(format!("{name}{suffix}"));
                if leftover.is_file() {
                    let _ = fs::remove_file(&leftover);
                }
            }
        }
    }
}

fn load_paths_config() -> PathsConfig {
    let root = find_project_root();
    let cfg_path = root.join("config/paths.json");
    if let Ok(raw) = fs::read_to_string(&cfg_path) {
        if let Ok(mut cfg) = serde_json::from_str::<PathsConfig>(&raw) {
            if cfg.project_root == "." || cfg.project_root.is_empty() {
                cfg.project_root = root.display().to_string();
            }
            return cfg;
        }
    }

    let default_deadlock = detect_default_deadlock_dir();
    let cfg = PathsConfig {
        project_root: root.display().to_string(),
        deadlock_dir: default_deadlock.display().to_string(),
        deadlock_vpk: root
            .join("vpk_mirror/game/citadel/pak01_dir.vpk")
            .display()
            .to_string(),
        deadlock_vpk_readonly: true,
        vpk_mode: "cloned_mirror".to_string(),
        source2viewer_cli: default_source2viewer_path(&root)
            .display()
            .to_string(),
        blender: default_tool_binary("blender"),
        ffmpeg: default_tool_binary("ffmpeg"),
        default_fps: 30,
        default_render_engine: "BLENDER_EEVEE".to_string(),
        language: "en".to_string(),
        theme: "dark".to_string(),
        update_channel: "release".to_string(),
        user_folders: Vec::new(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        let _ = fs::create_dir_all(root.join("config"));
        let _ = fs::write(&cfg_path, format!("{}\n", json));
    }
    cfg
}

/// Compute the exact 3D `char_pos`, orbit `pan`, and `distance` that place a model's
/// visual center DEAD-CENTER in the Editor camera without moving the camera lens or view ray.
/// - At close/medium orbit distances (`<= 12m`), places the model right on the current orbit target.
/// - When zoomed far out across huge maps like `dl_midtown` (`> 12m`), brings the orbit target
///   forward along the exact center view ray to a comfortable framing distance (`~2.8..7.5m` in
///   front of the camera) while keeping `cam_pos`, `yaw`, and `pitch` 100% unchanged!
fn compute_place_at_camera(
    pan: [f32; 3],
    yaw: f32,
    pitch: f32,
    distance: f32,
    local_bounds_center: glam::Vec3,
    world_radius: f32,
    rot_q: glam::Quat,
    scale: f32,
) -> ([f32; 3], [f32; 3], f32) {
    let base_center = glam::Vec3::new(0.0, 1.0, 0.0);
    let target_old = base_center + glam::Vec3::from(pan);
    let dir = glam::Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    );
    let cam_pos = target_old + dir * distance.max(0.3);

    let place_dist = if world_radius > 20.0 {
        distance.max(0.3)
    } else if distance > 12.0 {
        (world_radius * 2.8).clamp(2.8, 7.5)
    } else {
        distance.max(0.3)
    };
    let place_center = cam_pos - dir * place_dist;
    let model_offset = rot_q * (local_bounds_center * scale.max(0.02));
    let new_char_pos = place_center - model_offset;
    let new_pan = place_center - base_center;
    (new_char_pos.to_array(), new_pan.to_array(), place_dist)
}

fn main() -> eframe::Result<()> {
    let cfg = load_paths_config();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1380.0, 880.0])
        .with_title("SourceOpenFilm");
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        ..Default::default()
    };

    eframe::run_native(
        "SourceOpenFilm",
        options,
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, cfg)))),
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
        assert_eq!(cfg.theme, "dark");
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
}
