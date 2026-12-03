//! Top-level `eframe::App` frame loop for `StudioApp`: top navigation bar,
//! Ko-fi & settings triggers, background task polling, and workspace page routing.

use crate::*;

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        crate::ui_kit::apply_ui_scale(ctx, self.cfg.ui_scale);
        self.handle_global_shortcuts(ctx);
        self.dev_shot_tick(ctx);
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
            if matches!(self.last_page, WorkspacePage::Editor | WorkspacePage::Color) {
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
                WorkspacePage::Editor | WorkspacePage::Color => {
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
        } else if matches!(self.page, WorkspacePage::Editor | WorkspacePage::Color) && !self.show_settings {
            let on_color = self.page == WorkspacePage::Color;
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
            // The Color page always shows the finished shot through the timeline camera.
            let apply_cam = if on_color {
                true
            } else {
                self.editor.follow_camera_timeline && (self.editor.playing || frame_changed)
            };
            self.editor.last_cam_applied_frame = cur_i;
            let mut vp = self.viewport_settings.lock().unwrap();
            vp.bone_easing = viewport3d::AnimEasing::Linear;
            self.editor.sync_to_viewport(&mut vp, self.render_fps, apply_cam);
            if vp.auto_rotate {
                vp.yaw += dt * 0.65;
            }
            drop(vp);
            self.sync_editor_channel_pool();
            self.poll_map_auto_setup();
            // Throttled autosave so a crash or window close never loses recent
            // Editor work (clips, bones, channels, transforms, env, camera).
            if !on_color && self.last_editor_autosave.elapsed().as_secs() >= 5 {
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

        // Color page grade: active on the Color page and on Export (when its layer is on),
        // never in the Editor — grading only ever touches the finished image.
        {
            let export_grade = self.export.layers.color_grade
                && (self.export_job.is_some() || self.page == WorkspacePage::Export);
            let grade_on = !self.show_settings
                && self.color.grade.enabled
                && (self.page == WorkspacePage::Color || export_grade);
            let baked = if grade_on { self.color.ensure_baked() } else { None };
            let wipe = if self.page == WorkspacePage::Color && self.color.wipe_enabled {
                self.color.wipe.clamp(0.01, 0.99)
            } else {
                0.0
            };
            let finishing = !self.show_settings
                && (self.page == WorkspacePage::Color
                    || self.page == WorkspacePage::Export
                    || self.export_job.is_some());
            let mut vp = self.viewport_settings.lock().unwrap();
            vp.finishing_active = finishing;
            vp.color_grade_active = grade_on;
            vp.color_grade = baked;
            vp.color_wipe = wipe;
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

        self.poll_vpk_preview();

        // Advance Composition's dedicated Paint 3D viewport auto-rotate independently.
        if self.page == WorkspacePage::Composition && !self.show_settings {
            let mut pv = self.paint_settings.lock().unwrap();
            if pv.loaded_glb.is_some() && pv.auto_rotate {
                pv.yaw += dt * 0.65;
            }
        }

        // Advance VPK Explorer right-panel auto-rotate independently.
        if self.page == WorkspacePage::Viewer && self.viewer_tab == ViewerTab::BrowseVpk {
            let mut pv = self.vpk_preview_settings.lock().unwrap();
            if (pv.loaded_glb.is_some() || !pv.particles.is_empty()) && pv.auto_rotate {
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
                            && (self.animator.playing || vp.auto_rotate))
                        || (self.page == WorkspacePage::Color && self.editor.playing)));
            drop(vp);
            // The Viewer library uses the independent preview renderer (supports models + live particles).
            let preview_active = self.page == WorkspacePage::Viewer
                && self.viewer_tab == ViewerTab::Library
                && {
                    let pv = self.preview_settings.lock().unwrap();
                    pv.loading_glb.is_some()
                        || !pv.particles.is_empty()
                        || (pv.loaded_glb.is_some() && (pv.playing || pv.auto_rotate))
                };
            // The VPK Explorer right pane has its own independent 3D preview renderer.
            let vpk_preview_active = self.page == WorkspacePage::Viewer
                && self.viewer_tab == ViewerTab::BrowseVpk
                && {
                    let pv = self.vpk_preview_settings.lock().unwrap();
                    self.vpk_preview_loading.is_some()
                        || pv.loading_glb.is_some()
                        || !pv.particles.is_empty()
                        || (pv.loaded_glb.is_some() && pv.auto_rotate)
                };
            // Composition uses its own dedicated Paint 3D renderer.
            let paint_active = self.page == WorkspacePage::Composition && {
                let pv = self.paint_settings.lock().unwrap();
                pv.loading_glb.is_some()
                    || (pv.loaded_glb.is_some() && (self.composition.painting || pv.auto_rotate))
            };
            // Background Builder renderer (map / props still streaming in).
            let bg_active = self.page == WorkspacePage::Composition
                && self.comp_section == CompositionSection::Backgrounds
                && {
                    let loading_props = self
                        .bg_renderer
                        .as_ref()
                        .and_then(|r| r.lock().ok())
                        .map(|r| r.any_channel_loading())
                        .unwrap_or(false);
                    loading_props || self.bg_settings.lock().unwrap().loading_env.is_some()
                };
            editor_active || preview_active || vpk_preview_active || paint_active || bg_active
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
            let vpk_parts = if !guard.vpk_particles.is_empty() {
                guard.vpk_particles.clone()
            } else {
                guard
                    .vpk_entries
                    .iter()
                    .filter(|e| e.to_lowercase().ends_with(".vpcf_c"))
                    .cloned()
                    .collect()
            };
            (
                guard.busy,
                guard.status.clone(),
                guard.progress,
                guard.progress_label.clone(),
                guard.logs.clone(),
                guard.vpk_entries.clone(),
                vpk_parts,
                guard.local_glbs.clone(),
                guard.local_maps.clone(),
                guard.local_particles.clone(),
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
            local_particles,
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

        // 1. Classic menu bar (File / Edit / Load / View / Render / Settings / Help + page tabs).
        self.draw_menu_bar(ctx, busy);
        // 2. Page switcher at the very bottom (DaVinci Resolve style), status bar above it.
        self.draw_page_switcher(ctx);
        self.draw_status_bar(
            ctx,
            busy,
            &status,
            progress,
            &progress_label,
            &logs,
            update_avail_banner.clone(),
            checking_upd,
        );

        // 4. CENTRAL WORKSPACE
        let has_clone = self.has_clone();
        let edge_to_edge = !self.show_settings && has_clone && self.page == WorkspacePage::Editor;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_DARK())
                    .inner_margin(egui::Margin::same(if edge_to_edge { 0.0 } else { 10.0 })),
            )
            .show(ctx, |ui| {
                if self.show_settings {
                    self.draw_settings_panel(ui, ctx, busy);
                    return;
                }

                // Safety gate: the app only works with a CLONE of the game's
                // VPKs, never the originals. Until a clone exists, block the
                // workspace and require the user to clone first.
                if !has_clone {
                    self.draw_clone_gate(ui, busy);
                    return;
                }

                match self.page {
                    WorkspacePage::Editor => {
                        self.draw_editor_page(
                            ui,
                            app::editor_page::EditorPageInputs {
                                local_glbs: &local_glbs,
                                local_maps: &local_maps,
                                scenes: &scenes,
                                vp_anims: &vp_anims,
                                bone_names: &bone_names,
                                local_particles: &local_particles,
                                vpk_particles: &vpk_particles,
                                busy,
                            },
                        );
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
                                crate::ui_kit::clip_columns(cols);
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
                        let tabs: Vec<crate::ui_kit::Tab<ViewerTab>> = [
                            (ViewerTab::Library, Icon::ViewInAr, "tab_library"),
                            (ViewerTab::BrowseVpk, Icon::DeployedCode, "tab_browse_vpk"),
                            (ViewerTab::Sources, Icon::Sync, "tab_sources"),
                        ]
                        .into_iter()
                        .map(|(t, ic, k)| crate::ui_kit::Tab::new(t, ic, self.i18n.t(k)))
                        .collect();
                        if let Some(t) = crate::ui_kit::tab_bar(ui, "viewer_tabs", self.viewer_tab, &tabs) {
                            self.viewer_tab = t;
                        }
                        ui.add_space(6.0);
                        self.draw_viewer_page(ui, busy);
                    }

                    WorkspacePage::Color => {
                        self.draw_color_page(ui);
                    }

                    WorkspacePage::Composition => {
                        // Section switch: hero Textures vs. Background Builder.
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (sec, icon, key) in [
                                    (CompositionSection::Textures, Icon::Brush, "comp_sec_textures"),
                                    (CompositionSection::Backgrounds, Icon::Public, "comp_sec_backgrounds"),
                                ] {
                                    let lbl = self.i18n.t(key);
                                    let active = self.comp_section == sec;
                                    if ui.add(icons::toggle_button(&ctx, active, icon, &lbl)).clicked() && !active {
                                        if self.composition.painting {
                                            self.composition.painting = false;
                                            self.composition.last_paint_pos = None;
                                            if let Some(ref r) = self.paint_renderer {
                                                if let Ok(mut guard) = r.lock() {
                                                    guard.cancel_paint();
                                                }
                                            }
                                        }
                                        self.comp_section = sec;
                                    }
                                }
                            });
                        });
                        if self.comp_section == CompositionSection::Backgrounds {
                            self.draw_background_builder(ui, &local_glbs, &local_maps);
                            return;
                        }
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
                                crate::ui_kit::clip_columns(cols);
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

        // 5. Help / confirmation windows.
        self.draw_app_windows(ctx);
    }
}
