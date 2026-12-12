//! Application configuration persistence (`config/paths.json`), the built-in
//! GitHub auto-updater (`Release` / `Beta`) and the Settings page shell (left
//! navigation + one page per [`SettingsCategory`]).
//!
//! Pages live in submodules: `pages` (General, Appearance, Paths & tools),
//! `updates` (Updates, Patch notes), `about` (About, credits, keyboard
//! shortcuts; also used by the Help sheets), `theme_preview` (theme cards) and
//! `widgets` (small shared rows, also used by Home).

use crate::*;
use theme::{size, space};

mod about;
mod pages;
mod theme_preview;
mod updates;
pub(crate) mod widgets;

/// Settings navigation: category, icon, i18n key of the label.
const NAV: [(SettingsCategory, Icon, &str); 7] = [
    (SettingsCategory::General, Icon::Tune, "set_nav_general"),
    (SettingsCategory::Appearance, Icon::Palette, "set_appearance"),
    (SettingsCategory::PathsAndTools, Icon::FolderOpen, "set_cat_paths_tools"),
    (SettingsCategory::Updates, Icon::Update, "set_cat_updates"),
    (SettingsCategory::PatchNotes, Icon::NewReleases, "set_cat_patch_notes"),
    (SettingsCategory::Shortcuts, Icon::Keyboard, "menu_shortcuts"),
    (SettingsCategory::About, Icon::Info, "set_nav_about"),
];

impl StudioApp {
    pub(crate) fn root(&self) -> PathBuf {
        PathBuf::from(&self.cfg.project_root)
    }

    /// Directory of the cloned VPK mirror inside the project.
    pub(crate) fn mirror_dir(&self) -> PathBuf {
        self.root().join("vpk_mirror")
    }

    /// Whether a VPK clone exists (`vpk_mirror/`).
    pub(crate) fn has_clone(&self) -> bool {
        crate::game_source::clone_game_dir(&self.root()).is_some()
    }

    /// Whether game files can be read: from the clone, or else straight from
    /// the game's install (read only).
    pub(crate) fn has_game_data(&self) -> bool {
        crate::game_source::base_vpk(&self.root()).is_some()
    }

    /// Point every reader at the source the user chose (`game_source`: the
    /// install read in place, or the clone) and keep the config in step
    /// (`vpk_mode` "direct_game" / "cloned_mirror"). Call after the Deadlock
    /// folder, the choice or the clone changes.
    pub(crate) fn sync_game_source(&mut self) {
        let root = self.root();
        crate::game_source::set_install_dir(Path::new(self.cfg.deadlock_dir.trim()));
        crate::game_source::set_preference(crate::game_source::Preference::parse(&self.cfg.game_source));
        let mode = if crate::game_source::using_clone(&root) { "cloned_mirror" } else { "direct_game" };
        let Some(vpk) = crate::game_source::base_vpk(&root) else { return };
        let vpk = vpk.display().to_string();
        if self.cfg.vpk_mode != mode || self.cfg.deadlock_vpk != vpk {
            self.cfg.vpk_mode = mode.to_string();
            self.cfg.deadlock_vpk = vpk;
            self.save_config();
        }
    }

    /// The user picked where to read the game files from.
    pub(crate) fn set_game_source(&mut self, pref: crate::game_source::Preference) {
        self.cfg.game_source = pref.as_str().to_string();
        self.save_config();
        self.sync_game_source();
        self.refresh_workspace();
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
        let i18n = self.i18n.clone();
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
                                    i18n.tf("upd_msg_available", "name", &payload.release_name)
                                } else {
                                    i18n.tf("upd_msg_uptodate", "version", &cur_ver)
                                };
                                guard.status = msg.clone();
                                guard.logs.push(msg);
                                guard.update_check = Some(payload);
                            }
                            Err(e) => {
                                let msg = i18n.tf("upd_err_invalid", "error", e);
                                guard.update_error = Some(msg.clone());
                                guard.status = msg;
                            }
                        }
                    } else {
                        let msg = i18n.t("upd_err_empty");
                        guard.update_error = Some(msg.clone());
                        guard.status = msg;
                    }
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    let msg = if err.is_empty() {
                        i18n.t("upd_err_check_failed")
                    } else {
                        err
                    };
                    guard.update_error = Some(msg.clone());
                    guard.status = msg.clone();
                    guard.logs.push(format!("UPDATE ERROR: {msg}"));
                }
                Err(e) => {
                    let msg = i18n.tf("upd_err_launch", "error", e);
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
        let i18n = self.i18n.clone();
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
                    guard.update_error = Some(i18n.tf("upd_err_launch", "error", e));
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
                        .unwrap_or_else(|| i18n.t("upd_latest"));
                    guard.update_applied = Some(label.clone());
                    if let Some(p) = applied_payload {
                        guard.update_check = Some(UpdateCheckPayload {
                            update_available: false,
                            ..p
                        });
                    }
                    let msg = i18n.tf("upd_msg_updated", "version", &label);
                    guard.status = msg.clone();
                    guard.logs.push(msg);
                }
                _ => {
                    let msg = if err_buf.trim().is_empty() {
                        i18n.t("upd_err_apply_failed")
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

    /// Settings page: category list on the left, the selected page centred on
    /// the right.
    pub(crate) fn draw_settings_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui_kit::side_panel("settings_nav", egui::panel::Side::Left)
            .resizable(false)
            .exact_width(size::SIDE_PANEL_MIN)
            .show_inside(ui, |ui| self.draw_settings_nav(ui));

        egui::CentralPanel::default()
            .frame(ui_kit::central_frame(0.0))
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("settings_page", self.settings_cat as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(space::XL, space::XL))
                            .show(ui, |ui| {
                                ui_kit::centered_column(ui, size::CONTENT_MAX, |ui| match self.settings_cat {
                                    SettingsCategory::General => self.settings_general_page(ui),
                                    SettingsCategory::Appearance => self.settings_appearance_page(ui, ctx),
                                    SettingsCategory::PathsAndTools => self.settings_paths_page(ui, busy),
                                    SettingsCategory::Updates => self.draw_updates_settings(ui, ctx, busy),
                                    SettingsCategory::PatchNotes => self.draw_patch_notes_settings(ui),
                                    SettingsCategory::Shortcuts => self.settings_shortcuts_page(ui),
                                    SettingsCategory::About => self.settings_about_page(ui, ctx),
                                });
                            });
                    });
            });
    }

    /// Left navigation of the Settings page.
    fn draw_settings_nav(&mut self, ui: &mut egui::Ui) {
        let missing_tools = self.missing_tools_count() > 0;
        let update_ready = self
            .state
            .lock()
            .unwrap()
            .update_check
            .as_ref()
            .map(|u| u.update_available)
            .unwrap_or(false);

        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.add(icons::image(ui.ctx(), Icon::Settings, size::ICON_LG, theme::ACCENT_BLUE()));
            ui.label(theme::title(self.i18n.t("set_title")));
        });
        ui.add_space(space::MD);

        ui.spacing_mut().item_spacing.y = space::XXS;
        for (cat, icon, key) in NAV {
            let selected = self.settings_cat == cat;
            let label = self.i18n.t(key);
            let attention = match cat {
                SettingsCategory::PathsAndTools => missing_tools,
                SettingsCategory::Updates => update_ready,
                _ => false,
            };
            let row = ui_kit::list_row(ui, ("settings_nav", key), selected, |ui, _hovered| {
                let tint = if selected { theme::ACCENT_BLUE() } else { theme::TEXT_MUTED() };
                ui.add(icons::image(ui.ctx(), icon, size::ICON, tint));
                ui.label(if selected { theme::strong(label) } else { egui::RichText::new(label).color(theme::TEXT_PRIMARY()) });
                if attention {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui_kit::status_dot(ui, ui_kit::Tone::Warning);
                    });
                }
            });
            if row.clicked() {
                self.settings_cat = cat;
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.label(theme::caption(format!("{} v{}", self.i18n.t("app_title"), env!("CARGO_PKG_VERSION"))));
        });
    }

    /// Persist the config and report it in the status bar (Save buttons).
    pub(crate) fn save_settings_now(&mut self) {
        self.render_fps = self.cfg.default_fps;
        self.save_config();
        self.state.lock().unwrap().status = self.i18n.t("set_saved");
    }
}
