//! Top-level `eframe::App` frame loop for `StudioApp`: top navigation bar,
//! Ko-fi & settings triggers, background task polling, and workspace page routing.

use crate::*;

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
                    let bar_w = 790.0_f32;
                    ui.add_space(((total_w - bar_w) * 0.5).max(0.0));

                    for (target_page, icon, key) in [
                        (WorkspacePage::Viewer, Icon::ViewInAr, "page_viewer"),
                        (WorkspacePage::Composition, Icon::Brush, "page_composition"),
                        (WorkspacePage::Animator, Icon::Animation, "page_animator"),
                        (WorkspacePage::Editor, Icon::Movie, "page_editor"),
                        (WorkspacePage::Color, Icon::Tune, "page_color"),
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
                        // Each model + the environment has a clip row and an FX lane (15 px).
                        let tracks_h = 24.0 + (n_ch + 1.0) * (row_h + 22.0) + 2.0 * (row_h + 5.0);
                        let timeline_h = (155.0 + tracks_h).clamp(250.0, (avail_h - 240.0).max(250.0));
                        let top_h = (avail_h - timeline_h - 8.0).max(240.0);
                        let (char_base_center, part_groups, scene_materials) = self
                            .viewport_renderer
                            .as_ref()
                            .and_then(|r| r.lock().ok())
                            .map(|r| {
                                (
                                    r.character_center(),
                                    r.scene_part_groups(),
                                    r.active_channel_materials(),
                                )
                            })
                            .unwrap_or_else(|| (glam::Vec3::new(0.0, 1.0, 0.0), Vec::new(), Vec::new()));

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
                                        &self.bg_builder.saved,
                                        &scenes,
                                        &mut self.preview_glb,
                                        &mut self.import_source_glb,
                                        &mut self.selected_scene,
                                        &vp_anims,
                                        &bone_names,
                                        &part_groups,
                                        &scene_materials,
                                        &local_particles,
                                        &vpk_particles,
                                        self.render_fps,
                                        busy,
                                    );
                                }
                                if self.editor.sub_tab == editor::EditorSubTab::Library {
                                    self.draw_editor_library(&mut cols[0], &local_glbs, &local_maps, &local_particles);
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

                        self.apply_library_drop();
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
                                self.set_editor_background(kind, path);
                            }
                            EditorAction::LoadVpkParticleList => {
                                self.load_vpk_particles();
                            }
                            EditorAction::ExtractVpkParticle(vpcf_path) => {
                                self.extract_vpk_particle(vpcf_path);
                            }
                            EditorAction::ImportCustomVfx => {
                                if let Some(file) = rfd::FileDialog::new()
                                    .add_filter("VFX Sprites & Particle JSON", &["png", "webp", "jpg", "jpeg", "tga", "json"])
                                    .pick_file()
                                {
                                    let end_f = self.editor.total_frames.max(60);
                                    let pos = [
                                        self.editor.char_pos[0],
                                        self.editor.char_pos[1] + 1.0,
                                        self.editor.char_pos[2],
                                    ];
                                    let is_json = file
                                        .extension()
                                        .and_then(|s| s.to_str())
                                        .map(|s| s.eq_ignore_ascii_case("json"))
                                        .unwrap_or(false);
                                    if is_json {
                                        if let Ok(raw) = fs::read_to_string(&file) {
                                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                                                let dir = file.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root());
                                                let asset = LocalParticleAsset::parse_from_json(&val, "custom_vfx", dir);
                                                self.viewport_settings.lock().unwrap().particles.extend(asset.to_emitters(pos, end_f));
                                                Self::push_log(&self.state, format!("Added custom VFX '{}'.", asset.name));
                                            }
                                        }
                                    } else {
                                        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("custom_vfx");
                                        let slug = sanitize_snake(stem);
                                        let dst_dir = self.root().join("assets/particles").join(&slug);
                                        let _ = fs::create_dir_all(&dst_dir);
                                        let fname = file.file_name().and_then(|s| s.to_str()).unwrap_or("sprite.png");
                                        let dst_png = dst_dir.join(fname);
                                        if fs::copy(&file, &dst_png).is_ok() {
                                            let meta = serde_json::json!({
                                                "name": slug,
                                                "max_particles": 40,
                                                "color": [1.0, 1.0, 1.0],
                                                "radius": 0.24,
                                                "additive": true,
                                                "rate": 24.0,
                                                "lifetime": 1.6,
                                                "gravity": -0.25,
                                                "sprite_png": dst_png.display().to_string()
                                            });
                                            let _ = fs::write(
                                                dst_dir.join("particle.json"),
                                                serde_json::to_string_pretty(&meta).unwrap_or_default(),
                                            );
                                            let asset = LocalParticleAsset::from_custom_sprite(dst_png);
                                            self.viewport_settings.lock().unwrap().particles.extend(asset.to_emitters(pos, end_f));
                                            self.refresh_workspace();
                                            Self::push_log(&self.state, format!("Imported custom VFX sprite '{}' into assets/particles/{}.", fname, slug));
                                        }
                                    }
                                }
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
                            EditorAction::ResetMapLights => {
                                if let Some(map) = self.editor.bg_path.clone() {
                                    self.pending_map_setup = Some(map);
                                    self.poll_map_auto_setup();
                                }
                            }
                            EditorAction::ApplySavedBackground(bg) => {
                                self.apply_saved_background_to_editor(&bg);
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
