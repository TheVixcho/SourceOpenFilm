//! Top-level `eframe::App` frame loop for `StudioApp`: top navigation bar,
//! Ko-fi & settings triggers, background task polling, and workspace page routing.

use crate::*;

impl eframe::App for StudioApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if super::ui_shot::active() {
            super::ui_shot::inject_hover(raw_input);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        crate::ui_kit::apply_ui_scale(ctx, self.cfg.ui_scale);
        self.handle_global_shortcuts(ctx);
        self.dev_shot_tick(ctx);
        self.ui_shot_tick(ctx);
        self.poll_tools();
        self.draw_blender_prompt(ctx);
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
                    self.ensure_animator_tabs();
                    // Coming from the Editor (or Color, which shares the Editor
                    // timeline), the user is working on a scene and jumps into the
                    // Animator to tweak the character they already have on stage,
                    // so a workspace linked to the Editor's active character is
                    // created (or refreshed) and selected instead of starting
                    // blank. From any other page we keep the active workspace.
                    let from_editor = matches!(
                        self.last_page,
                        WorkspacePage::Editor | WorkspacePage::Color
                    );
                    if from_editor {
                        self.sync_editor_animator_tab();
                    } else if self.animator.model_glb.is_none() {
                        self.animator.model_glb = self.editor.active_model_glb.clone();
                    }
                    self.load_animator_model_into_viewport();
                    let in_face = self.animator.sub_tab == AnimatorSubTab::Facial;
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
        self.update_audio();
        self.update_game_catalog();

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
                            && (self.animator.playing
                                || vp.auto_rotate
                                // Let the cloth settle while it is being tuned.
                                || (self.animator.sub_tab == AnimatorSubTab::Physics && vp.cloth.enabled)))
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
            self.sync_game_source();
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


        // 1. Top app bar (main menu, page tabs, project, Export, Settings).
        self.draw_menu_bar(ctx, busy);
        // 2. Slim status bar (and the console drawer above it).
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
        // The Deadlock folder may have been edited (welcome page, gate,
        // Settings): re-resolve the game source when it changed.
        if crate::game_source::install_setting_changed(Path::new(self.cfg.deadlock_dir.trim())) {
            self.sync_game_source();
        }
        let has_clone = self.has_game_data();
        // Pages that lay out their own panels run edge to edge.
        let edge_to_edge = self.show_settings
            || (has_clone && !matches!(self.page, WorkspacePage::Home | WorkspacePage::Export));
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
                // Home works before the game is cloned: it is where setup happens.
                if self.page == WorkspacePage::Home {
                    self.draw_welcome(ui, ctx, busy);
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
                    WorkspacePage::Home => {} // handled above (works before the clone exists)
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
                        self.draw_animator_workspace(ui, ctx, &local_glbs, &vp_anims, &bone_names);
                    }

                    WorkspacePage::Viewer => {
                        self.draw_viewer_workspace(ui, busy);
                    }

                    WorkspacePage::Color => {
                        self.draw_color_page(ui);
                    }

                    WorkspacePage::Composition => {
                        self.draw_composition_workspace(ui, ctx, busy, &local_glbs, &local_maps);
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
