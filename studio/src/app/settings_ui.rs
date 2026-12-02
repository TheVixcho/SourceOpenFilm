//! Application configuration persistence (`config/paths.json`), built-in GitHub
//! Auto-Updater (`Release` / `Beta`), Patch Notes viewer, and Studio Theme selector.

use crate::*;

impl StudioApp {
    pub(crate) fn root(&self) -> PathBuf {
        PathBuf::from(&self.cfg.project_root)
    }

    /// Directory of the cloned VPK mirror inside the project.
    pub(crate) fn mirror_dir(&self) -> PathBuf {
        self.root().join("vpk_mirror")
    }

    /// Whether a VPK clone exists. Reading game data is only allowed through it.
    pub(crate) fn has_clone(&self) -> bool {
        self.mirror_dir().join("game/citadel/pak01_dir.vpk").is_file()
    }

    /// Enforce the hard safety rule: when a clone exists the app must read only
    /// from the clone, never from the game's original files. Call after any
    /// change that could affect the clone or config.
    pub(crate) fn enforce_clone_only(&mut self) {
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

    pub(crate) fn save_config(&self) {
        let cfg_path = self.root().join("config/paths.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.cfg) {
            let _ = fs::write(&cfg_path, format!("{}\n", json));
        }
    }

    pub(crate) fn normalized_update_channel(&self) -> &'static str {
        match self.cfg.update_channel.trim().to_ascii_lowercase().as_str() {
            "beta" | "prerelease" | "all" | "beta_main" => "beta",
            _ => "release",
        }
    }

    /// Query GitHub Releases (`scripts/update/self_update.py check`) on a background thread.
    pub(crate) fn check_for_updates(&self) {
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
    pub(crate) fn apply_update(&self) {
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
    pub(crate) fn restart_application(&self, ctx: &egui::Context) {
        if let Ok(exe) = std::env::current_exe() {
            if Command::new(&exe).current_dir(self.root()).spawn().is_ok() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub(crate) fn draw_settings_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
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

    pub(crate) fn draw_updates_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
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

    pub(crate) fn draw_patch_notes_settings(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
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

        let versions: [(&str, &str, &[&str]); 3] = [
            (
                "v0.1.2",
                "pn_v012_title",
                &[
                    "pn_v012_item1",
                    "pn_v012_item2",
                    "pn_v012_item3",
                    "pn_v012_item4",
                    "pn_v012_item5",
                    "pn_v012_item6",
                    "pn_v012_item7",
                    "pn_v012_item8",
                    "pn_v012_item9",
                    "pn_v012_item10",
                    "pn_v012_item11",
                ],
            ),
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
    pub(crate) fn draw_theme_selector(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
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

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(self.i18n.t("set_ui_scale"));
            let label = |v: f32| {
                if v <= 0.0 {
                    self.i18n.t("set_ui_scale_auto")
                } else {
                    format!("{:.0} %", v * 100.0)
                }
            };
            let mut val = self.cfg.ui_scale;
            egui::ComboBox::from_id_salt("ui_scale_combo")
                .selected_text(label(val))
                .show_ui(ui, |ui| {
                    for v in [0.0_f32, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5] {
                        ui.selectable_value(&mut val, v, label(v));
                    }
                });
            if val != self.cfg.ui_scale {
                self.cfg.ui_scale = val;
                self.save_config();
            }
        });
        ui.label(egui::RichText::new(self.i18n.t("set_ui_scale_hint")).small().color(theme::TEXT_MUTED()));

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
    pub(crate) fn theme_card(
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
            crate::theme::font_body(),
            theme::TEXT_PRIMARY(),
        );
        painter.text(
            egui::pos2(rect.left() + pad + 2.0, foot_y + 16.0),
            egui::Align2::LEFT_TOP,
            tag,
            crate::theme::font_compact(),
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
                crate::theme::font_compact(),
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
                crate::theme::font_compact(),
                fg,
            );
        }

        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }
}
