//! Workspace directory scanner, cross-platform tool binary discovery (`Source2Viewer-CLI`,
//! `Blender`, `ffmpeg`, `python3`), `config/paths.json` bootstrap, and camera placement math.

use crate::*;

pub(crate) fn refresh_workspace_state(root: &Path, state: &Arc<Mutex<SharedState>>) {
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

    let local_particles = scan_local_particles(root, &[]);

    if let Ok(mut guard) = state.lock() {
        guard.local_glbs = glbs;
        guard.local_maps = maps;
        guard.local_particles = local_particles;
        guard.scenes = scenes;
        guard.videos = videos;
    }
}

/// Center a sub-rect with `aspect` (w/h) inside `outer`, letterboxing as needed.
pub(crate) fn fit_aspect_rect(outer: egui::Rect, aspect: f32) -> egui::Rect {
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
pub(crate) fn rank_map_files(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    // Drop near-empty stub glbs (invisible trigger/brush/logic volumes). Real
    // geometry glbs are well above this; the stubs are ~240-260 bytes.
    const MIN_RENDERABLE_BYTES: u64 = 4 * 1024;
    files.retain(|p| {
        fs::metadata(p).map(|m| m.len() >= MIN_RENDERABLE_BYTES).unwrap_or(true)
    });

    pub(crate) fn folder_name(p: &Path) -> Option<String> {
        p.parent()
            .and_then(|d| d.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
    }
    pub(crate) fn stem(p: &Path) -> Option<String> {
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

pub(crate) fn collect_files_with_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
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

pub(crate) fn sanitize_snake(input: &str) -> String {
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

pub(crate) fn chrono_like_date() -> String {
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

pub(crate) fn chrono_like_stamp() -> String {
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
pub(crate) enum ToolStatus {
    Ready(PathBuf),
    NotExecutable(PathBuf),
    Missing(PathBuf),
}

impl ToolStatus {
    pub(crate) fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    pub(crate) fn display_path(&self) -> String {
        match self {
            Self::Ready(p) | Self::NotExecutable(p) | Self::Missing(p) => p.display().to_string(),
        }
    }
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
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

pub(crate) fn user_home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Detect the user's Steam Deadlock directory across Linux (native + Flatpak) and Windows.
pub(crate) fn detect_default_deadlock_dir() -> PathBuf {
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

pub(crate) fn default_source2viewer_path(root: &Path) -> PathBuf {
    if cfg!(target_os = "windows") {
        root.join("tools/source2viewer/Source2Viewer-CLI.exe")
    } else {
        root.join("tools/source2viewer/Source2Viewer-CLI")
    }
}

pub(crate) fn default_tool_binary(name: &str) -> String {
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
            return usr.display().to_string();
        }
        // Not on the PATH: a Flatpak or Snap Blender.
        if name == "blender" && !check_tool_status(name, Path::new(".")).is_ready() {
            let exports = "flatpak/exports/bin/org.blender.Blender";
            let found = [
                PathBuf::from("/var/lib").join(exports),
                user_home_dir().join(".local/share").join(exports),
                PathBuf::from("/snap/bin/blender"),
            ]
            .into_iter()
            .find(|p| p.is_file());
            if let Some(p) = found {
                return p.display().to_string();
            }
        }
        name.to_string()
    }
}

/// Cross-platform Python 3 launcher (`python3` on Unix; `python` or `py -3` on Windows).
pub(crate) fn python_command() -> Command {
    // The program's own Python (tools/python), so nobody needs one on the PATH.
    if let Some(p) = crate::tools::bundled_python() {
        return Command::new(p);
    }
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
pub(crate) fn spawn_open_with_os(path: &Path) {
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

pub(crate) fn check_tool_status(raw: &str, root: &Path) -> ToolStatus {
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

pub(crate) fn find_project_root() -> PathBuf {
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

pub(crate) fn read_local_build_info(root: &Path) -> LocalBuildInfo {
    let p = root.join("version.json");
    if let Ok(raw) = fs::read_to_string(p) {
        if let Ok(info) = serde_json::from_str::<LocalBuildInfo>(&raw) {
            return info;
        }
    }
    LocalBuildInfo::default()
}

/// Remove leftover updater artifacts (`.old` / `.new` binaries and `_update_tmp/`) cleanly.
pub(crate) fn cleanup_old_updater_files(root: &Path) {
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

pub(crate) fn load_paths_config() -> PathsConfig {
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
        game_source: crate::default_game_source(),
        source2viewer_cli: default_source2viewer_path(&root)
            .display()
            .to_string(),
        // Copies under tools/ (shipped with a release or installed) come first.
        blender: crate::tools::exe(&root, crate::tools::Tool::Blender)
            .map_or_else(|| default_tool_binary("blender"), |p| p.display().to_string()),
        ffmpeg: crate::tools::exe(&root, crate::tools::Tool::Ffmpeg)
            .map_or_else(|| default_tool_binary("ffmpeg"), |p| p.display().to_string()),
        default_fps: 30,
        default_render_engine: "BLENDER_EEVEE".to_string(),
        language: "en".to_string(),
        theme: "aurora".to_string(),
        update_channel: "release".to_string(),
        user_folders: Vec::new(),
        ui_scale: 0.0,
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
pub(crate) fn compute_place_at_camera(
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
