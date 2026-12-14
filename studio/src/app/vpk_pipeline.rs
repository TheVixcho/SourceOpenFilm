//! Asynchronous VPK indexing, read-only `.vpk` mirror cloning (`vpk_mirror/`),
//! GLB/VPCF asset extraction, live VPK preview loader, and headless Blender baking/Cycles RT.

use crate::*;

impl StudioApp {
    pub(crate) fn request_viewport_load(&self, glb: PathBuf) {
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_load(glb);
            }
        }
    }

    /// Load a model into the Viewer's independent preview renderer. Never
    /// touches the Editor's model/state and never loads any background.
    pub(crate) fn request_preview_load(&self, glb: PathBuf) {
        if let Ok(mut pv) = self.preview_settings.lock() {
            pv.bg_kind = BackgroundKind::None;
            pv.use_map_lights = false;
            pv.use_editor_channels = false;
            pv.particles.clear();
        }
        if let Some(ref r) = self.preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_load(glb);
            }
        }
    }

    pub(crate) fn request_preview_particle(&self, particle: &LocalParticleAsset) {
        if let Ok(mut pv) = self.preview_settings.lock() {
            pv.bg_kind = BackgroundKind::None;
            pv.use_map_lights = false;
            pv.use_editor_channels = false;
            pv.particles = particle.to_emitters([0.0, 0.35, 0.0], 100_000);
            pv.pan_x = 0.0;
            pv.pan_y = -0.55;
            pv.pan_z = 0.0;
            pv.yaw = 0.25;
            pv.pitch = 0.14;
            pv.distance = 2.6;
        }
        if let Some(ref r) = self.preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_clear_scene();
            }
        }
    }

    pub(crate) fn select_vpk_entry(&mut self, entry: String) {
        self.selected_vpk = Some(entry.clone());
        self.vpk_preview_target = Some(entry.clone());
        self.vpk_preview_error = None;
        self.vpk_preview_gen = self.vpk_preview_gen.wrapping_add(1);
        let gen = self.vpk_preview_gen;
        let low = entry.replace('\\', "/").to_lowercase();

        let slug = sanitize_snake(
            Path::new(&entry)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("asset"),
        );

        if low.ends_with(".vpcf_c") {
            let existing = self
                .state
                .lock()
                .ok()
                .and_then(|g| {
                    g.local_particles
                        .iter()
                        .find(|p| p.vpk_path.as_deref() == Some(entry.as_str()) || sanitize_snake(&p.name) == slug)
                        .cloned()
                });
            if let Some(asset) = existing {
                self.vpk_preview_loading = None;
                self.apply_vpk_preview_particle(asset);
                return;
            }
            self.vpk_preview_particle = None;
            self.vpk_preview_loading = Some(entry.clone());
            if let Some(ref r) = self.vpk_preview_renderer {
                if let Ok(mut guard) = r.lock() {
                    guard.request_clear_scene();
                }
            }
            if let Ok(mut vp) = self.vpk_preview_settings.lock() {
                vp.particles.clear();
            }
            let root = self.root();
            let script = root.join("scripts/extract/parse_vpcf.py");
            let slot = Arc::clone(&self.vpk_preview_async);
            thread::spawn(move || {
                let output = python_command()
                    .arg(&script)
                    .arg("extract")
                    .arg(&entry)
                    .arg("--preview")
                    .output();
                let res = match output {
                    Ok(out) if out.status.success() => {
                        let text = String::from_utf8_lossy(&out.stdout);
                        if let Some(json_line) = text.lines().find_map(|l| l.strip_prefix("PARTICLE_JSON:")) {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_line) {
                                let dir = root.join("assets/_raw/vpk_preview/particles").join(&slug);
                                Ok(VpkPreviewReady::Particle(LocalParticleAsset::parse_from_json(&val, &slug, dir)))
                            } else {
                                Err("Invalid PARTICLE_JSON".to_string())
                            }
                        } else {
                            Err("No PARTICLE_JSON returned".to_string())
                        }
                    }
                    Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                    Err(e) => Err(format!("{e}")),
                };
                if let Ok(mut g) = slot.lock() {
                    *g = Some((gen, entry, res));
                }
            });
            return;
        }

        if low.ends_with(".vmdl_c") {
            let existing = self.state.lock().ok().and_then(|g| {
                g.local_glbs.iter().find(|p| {
                    super::skin_import::skin_of(p).is_none()
                        && p.file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| sanitize_snake(s) == slug)
                        .unwrap_or(false)
                }).cloned()
            });
            if let Some(glb) = existing {
                self.vpk_preview_loading = None;
                self.apply_vpk_preview_glb(glb);
                return;
            }
            self.vpk_preview_particle = None;
            self.vpk_preview_loading = Some(entry.clone());
            if let Ok(mut vp) = self.vpk_preview_settings.lock() {
                vp.particles.clear();
            }
            let root = self.root();
            let script = root.join("scripts/extract/extract_vpk.py");
            let slot = Arc::clone(&self.vpk_preview_async);
            thread::spawn(move || {
                let output = python_command()
                    .arg(&script)
                    .arg("preview")
                    .arg(&entry)
                    .output();
                let res = match output {
                    Ok(out) if out.status.success() => {
                        let text = String::from_utf8_lossy(&out.stdout);
                        if let Some(glb_s) = text.lines().find_map(|l| l.strip_prefix("PREVIEW_GLB_OK:")) {
                            Ok(VpkPreviewReady::Glb(PathBuf::from(glb_s.trim())))
                        } else {
                            Err("No preview GLB returned".to_string())
                        }
                    }
                    Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                    Err(e) => Err(format!("{e}")),
                };
                if let Ok(mut g) = slot.lock() {
                    *g = Some((gen, entry, res));
                }
            });
            return;
        }

        // Maps / Animations: don't auto-extract giant maps; clear particle state cleanly.
        self.vpk_preview_loading = None;
        self.vpk_preview_particle = None;
        if let Ok(mut vp) = self.vpk_preview_settings.lock() {
            vp.particles.clear();
        }
        if let Some(ref r) = self.vpk_preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_clear_scene();
            }
        }
    }

    pub(crate) fn apply_vpk_preview_glb(&mut self, glb: PathBuf) {
        self.vpk_preview_particle = None;
        if let Ok(mut vp) = self.vpk_preview_settings.lock() {
            vp.bg_kind = BackgroundKind::None;
            vp.use_map_lights = false;
            vp.use_editor_channels = false;
            vp.particles.clear();
        }
        if let Some(ref r) = self.vpk_preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_load(glb);
            }
        }
    }

    pub(crate) fn apply_vpk_preview_particle(&mut self, asset: LocalParticleAsset) {
        if let Ok(mut vp) = self.vpk_preview_settings.lock() {
            vp.bg_kind = BackgroundKind::None;
            vp.use_map_lights = false;
            vp.use_editor_channels = false;
            vp.particles = asset.to_emitters([0.0, 0.35, 0.0], 100_000);
            vp.pan_x = 0.0;
            vp.pan_y = -0.55;
            vp.pan_z = 0.0;
            vp.yaw = 0.25;
            vp.pitch = 0.14;
            vp.distance = 2.6;
        }
        self.vpk_preview_particle = Some(asset);
        if let Some(ref r) = self.vpk_preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_clear_scene();
            }
        }
    }

    pub(crate) fn poll_vpk_preview(&mut self) {
        let ready = self
            .vpk_preview_async
            .try_lock()
            .ok()
            .and_then(|mut g| g.take());
        let Some((gen, path, res)) = ready else {
            return;
        };
        if gen != self.vpk_preview_gen && self.vpk_preview_target.as_deref() != Some(path.as_str()) {
            return;
        }
        self.vpk_preview_loading = None;
        match res {
            Ok(VpkPreviewReady::Glb(glb)) => {
                self.vpk_preview_error = None;
                self.apply_vpk_preview_glb(glb);
            }
            Ok(VpkPreviewReady::Particle(asset)) => {
                self.vpk_preview_error = None;
                self.apply_vpk_preview_particle(asset);
            }
            Err(err) => {
                self.vpk_preview_error = Some(err);
            }
        }
    }

    /// Load a model into Composition's dedicated 3D Paint renderer. Never touches
    /// the Editor viewport or loads any background.
    pub(crate) fn request_paint_load(&mut self, glb: PathBuf) {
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
    pub(crate) fn refresh_library_hero_textures(&mut self) {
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

    pub(crate) fn request_viewport_merge_anims(&self, glb: PathBuf) {
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_merge_animations(glb);
            }
        }
    }

    pub(crate) fn request_viewport_background(&self, kind: BackgroundKind, path: Option<PathBuf>) {
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.request_background(kind, path);
            }
        }
    }

    pub(crate) fn push_log(state: &Arc<Mutex<SharedState>>, msg: impl Into<String>) {
        if let Ok(mut guard) = state.lock() {
            guard.logs.push(msg.into());
            if guard.logs.len() > 250 {
                let drain = guard.logs.len() - 250;
                guard.logs.drain(0..drain);
            }
        }
    }

    pub(crate) fn reload_custom_animations(&mut self) {
        let root = self.root();
        let entries = scan_custom_animations(&root);
        let anims: Vec<viewport3d::CustomAnimation> =
            entries.iter().map(|e| e.anim.clone()).collect();
        self.editor.included_clips = entries.iter().filter(|e| e.is_builtin).map(|e| e.anim.clip_name()).collect();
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

    pub(crate) fn refresh_workspace(&mut self) {
        refresh_workspace_state(&self.root(), &self.state);
        self.reload_custom_animations();
        // Add user-added folders (own models/animations/VFX) to the library list.
        if !self.cfg.user_folders.is_empty() {
            let mut extra: Vec<PathBuf> = Vec::new();
            for f in &self.cfg.user_folders {
                collect_files_with_ext(Path::new(f), "glb", &mut extra);
                collect_files_with_ext(Path::new(f), "gltf", &mut extra);
            }
            let all_particles = scan_local_particles(&self.root(), &self.cfg.user_folders);
            if let Ok(mut guard) = self.state.lock() {
                for p in extra {
                    if !guard.local_glbs.contains(&p) {
                        guard.local_glbs.push(p);
                    }
                }
                guard.local_glbs.sort();
                guard.local_particles = all_particles;
            }
        }
    }

    pub(crate) fn load_vpk_index(&self) {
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
                .arg("vmdl_c,vmap_c,vwrld_c,vanim_c,vagrp_c,vseq_c,vpcf_c")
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

    pub(crate) fn load_vpk_particles(&self) {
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

    pub(crate) fn extract_vpk_particle(&self, vpcf_path: String) {
        let root = self.root();
        let script = root.join("scripts/extract/parse_vpcf.py");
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
                            let slug = sanitize_snake(
                                Path::new(&vpcf_path)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("particle"),
                            );
                            let dir = root.join("assets/particles").join(slug);
                            let asset = LocalParticleAsset::parse_from_json(&val, "vpk_particle", dir);
                            let emitters = asset.to_emitters([char_pos[0], char_pos[1] + 1.0, char_pos[2]], end_frame);
                            vp_settings.lock().unwrap().particles.extend(emitters);
                            ok_name = Some(asset.name);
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

            if ok_name.is_some() {
                refresh_workspace_state(&root, &state);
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

    pub(crate) fn run_extract(&self, vpk_path: String, also_create_scene: bool, open_after: bool) {
        if vpk_path.to_lowercase().ends_with(".vpcf_c") {
            let root = self.root();
            let script = root.join("scripts/extract/parse_vpcf.py");
            let state = Arc::clone(&self.state);
            {
                let mut guard = state.lock().unwrap();
                if guard.busy {
                    return;
                }
                guard.busy = true;
                guard.progress = Some(0.25);
                guard.progress_label = "Extracting particle…".to_string();
                guard.status = format!("Extracting particle {}...", vpk_path);
            }
            Self::push_log(&state, format!(">> Extracting VPK particle '{}'...", vpk_path));
            let async_slot = Arc::clone(&self.vpk_preview_async);
            let pgen = self.vpk_preview_gen;
            let req_path = vpk_path.clone();
            thread::spawn(move || {
                let output = python_command().arg(&script).arg("extract").arg(&vpk_path).output();
                let mut extracted: Option<LocalParticleAsset> = None;
                let mut err_msg: Option<String> = None;
                match output {
                    Ok(out) if out.status.success() => {
                        let text = String::from_utf8_lossy(&out.stdout);
                        if let Some(json_line) = text.lines().find_map(|l| l.strip_prefix("PARTICLE_JSON:")) {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_line) {
                                let slug = sanitize_snake(
                                    Path::new(&vpk_path)
                                        .file_stem()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("particle"),
                                );
                                let dir = root.join("assets/particles").join(slug);
                                extracted = Some(LocalParticleAsset::parse_from_json(&val, "particle", dir));
                            }
                        }
                        if extracted.is_none() {
                            err_msg = Some("No PARTICLE_JSON returned".to_string());
                        }
                    }
                    Ok(out) => err_msg = Some(String::from_utf8_lossy(&out.stderr).to_string()),
                    Err(e) => err_msg = Some(format!("{e}")),
                }
                if let Some(ref asset) = extracted {
                    refresh_workspace_state(&root, &state);
                    if let Ok(mut g) = async_slot.lock() {
                        *g = Some((pgen, req_path, Ok(VpkPreviewReady::Particle(asset.clone()))));
                    }
                }
                let mut guard = state.lock().unwrap();
                guard.busy = false;
                guard.progress = None;
                guard.progress_label.clear();
                if let Some(asset) = extracted {
                    guard.status = format!("Ready particle: {}", asset.name);
                    guard.logs.push(format!("PARTICLE_OK: {}", asset.dir.display()));
                } else {
                    guard.status = "Extraction error.".to_string();
                    if let Some(e) = err_msg {
                        guard.logs.push(format!("ERROR: {}", e));
                    }
                }
            });
            return;
        }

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
        let vpk_preview_async = Arc::clone(&self.vpk_preview_async);
        let pgen = self.vpk_preview_gen;
        let req_path = vpk_path.clone();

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

            if !vpk_path.to_lowercase().ends_with(".vmap_c")
                && !vpk_path.to_lowercase().ends_with(".vpk")
            {
                if let Ok(mut g) = vpk_preview_async.lock() {
                    *g = Some((pgen, req_path, Ok(VpkPreviewReady::Glb(glb.clone()))));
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
    pub(crate) fn create_scene_from_glb(&self, glb: PathBuf, open_after: bool) {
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
    pub(crate) fn scan_scene_animations(&self, blend_path: PathBuf) {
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
    pub(crate) fn apply_animation(&self, blend_path: PathBuf, anim_name: String, open_and_play: bool) {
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

    pub(crate) fn bake_editor_to_blend(&self, blend_path: PathBuf, open_blender: bool, render_mp4: bool) {
        if !self.require_blender() {
            return;
        }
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

    pub(crate) fn import_custom_animation_file(&mut self, anim_file: PathBuf) {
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

        if ext == "bvh" {
            self.import_motion_capture(&anim_file);
            return;
        }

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

    /// Retargets a `.bvh` capture onto the hero in use and saves it as an
    /// editable Animator clip.
    fn import_motion_capture(&mut self, file: &Path) {
        let hero = self
            .editor
            .active_model_glb
            .clone()
            .into_iter()
            .chain(self.library_preview_glb.clone())
            .find(|p| p.to_string_lossy().replace('\\', "/").contains("/heroes/"));
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("mocap").to_string();
        let result = hero.ok_or_else(|| self.i18n.t("anim_mocap_needs_hero")).and_then(|glb| {
            let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
            let skeleton = crate::retarget::TargetSkeleton::from_glb(&glb)?;
            let anim = crate::retarget::retarget(&crate::retarget::Bvh::parse(&text)?, &skeleton, &name)?;
            crate::animator::save_custom_animation(&self.root(), &anim)
        });
        let message = match result {
            Ok(_) => {
                self.reload_custom_animations();
                self.i18n.tf("anim_mocap_done", "name", &name)
            }
            Err(e) => format!("ERROR: {e}"),
        };
        Self::push_log(&self.state, message.clone());
        self.state.lock().unwrap().status = message;
    }

    pub(crate) fn import_anims_into_blend(&self, blend_path: PathBuf, anim_file: PathBuf) {
        if !self.require_blender() {
            return;
        }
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

    pub(crate) fn render_cycles_rt_snapshot(&self, blend_path: PathBuf) {
        if !self.require_blender() {
            return;
        }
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

    pub(crate) fn cloned_map_summary(&self) -> (Vec<String>, usize) {
        let Some(maps_dir) = crate::game_source::maps_dir(&self.root()) else {
            return (Vec::new(), 0);
        };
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

    pub(crate) fn clone_deadlock_vpks(&self) {
        self.clone_deadlock_vpks_mode(false);
    }

    pub(crate) fn clone_deadlock_maps(&self) {
        self.clone_deadlock_vpks_mode(true);
    }

    pub(crate) fn clone_deadlock_vpks_mode(&self, maps_only: bool) {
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
    pub(crate) fn run_render(&self, blend_path: PathBuf) {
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
    pub(crate) fn open_in_blender(&self, blend_path: &Path, autoplay: bool) {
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

    pub(crate) fn open_with_system(&self, path: &Path) {
        spawn_open_with_os(path);
    }
}
