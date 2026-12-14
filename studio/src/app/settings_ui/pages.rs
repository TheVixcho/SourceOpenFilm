//! Settings pages: General (language, interface scale, project defaults),
//! Appearance (theme cards) and Paths & tools (game folder, VPK mirror and the
//! external tools).

use super::widgets::{self, Check};
use crate::*;
use theme::space;
use ui_kit::{Btn, Section, Tab, Tone};

/// Interface scale choices (`0.0` = automatic). The only list of UI scales.
pub(crate) const UI_SCALES: [f32; 8] = [0.0, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5];

/// Display label of an interface scale value.
pub(crate) fn ui_scale_label(i18n: &I18n, v: f32) -> String {
    if v <= 0.0 {
        i18n.t("set_ui_scale_auto")
    } else {
        format!("{:.0} %", v * 100.0)
    }
}

/// Render engines offered as the default (config value, i18n key).
const ENGINES: [(&str, &str); 2] = [("BLENDER_EEVEE", "set_engine_eevee"), ("CYCLES", "set_engine_cycles")];
const FPS_CHOICES: [u32; 3] = [24, 30, 60];

impl StudioApp {
    /// Primary "Save settings" button for page headers.
    fn save_button(&mut self, ui: &mut egui::Ui) {
        if ui.add(Btn::primary(self.i18n.t("set_btn_save")).icon(Icon::Save)).clicked() {
            self.save_settings_now();
        }
    }

    pub(crate) fn settings_general_page(&mut self, ui: &mut egui::Ui) {
        let title = self.i18n.t("set_nav_general");
        let sub = self.i18n.t("set_general_sub");
        ui_kit::page_header(ui, Icon::Tune, &title, Some(&sub), |ui| self.save_button(ui));

        // Interface: language + scale (both apply and persist immediately).
        let sec = self.i18n.t("set_sec_interface");
        Section::new("set_sec_interface", &sec).icon(Icon::Translate).show(ui, |ui| {
            let current = self
                .i18n
                .available
                .iter()
                .find(|o| o.code == self.i18n.current_code)
                .map(|o| o.label.clone())
                .unwrap_or_else(|| self.i18n.current_code.to_uppercase());
            let mut chosen_lang: Option<String> = None;
            let lang_label = self.i18n.t("language_label");
            ui_kit::prop_combo(ui, "set_language_combo", &lang_label, current, |ui| {
                for opt in &self.i18n.available {
                    if ui.selectable_label(opt.code == self.i18n.current_code, &opt.label).clicked() {
                        chosen_lang = Some(opt.code.clone());
                    }
                }
            });
            if let Some(code) = chosen_lang {
                let root = self.root();
                self.i18n.set_language(&root, &code);
                self.cfg.language = code;
                self.save_config();
            }

            let mut scale = self.cfg.ui_scale;
            let scale_label = self.i18n.t("set_ui_scale");
            ui_kit::prop_combo(ui, "set_ui_scale_combo", &scale_label, ui_scale_label(&self.i18n, scale), |ui| {
                for v in UI_SCALES {
                    ui.selectable_value(&mut scale, v, ui_scale_label(&self.i18n, v));
                }
            });
            if scale != self.cfg.ui_scale {
                self.cfg.ui_scale = scale;
                self.save_config();
            }
            ui_kit::hint(ui, self.i18n.t("set_ui_scale_hint"));
        });

        // Project defaults (saved with the Save button).
        let sec = self.i18n.t("set_sec_defaults");
        Section::new("set_sec_defaults", &sec).icon(Icon::Movie).show(ui, |ui| {
            let fps_tabs: Vec<Tab<u32>> = FPS_CHOICES
                .iter()
                .map(|f| Tab::new(*f, Icon::Videocam, self.i18n.tf("set_fps_value", "fps", f)))
                .collect();
            let fps_label = self.i18n.t("set_lbl_default_fps");
            ui_kit::property_row(ui, &fps_label, |ui| {
                if let Some(v) = ui_kit::segmented_inline(ui, self.cfg.default_fps, &fps_tabs) {
                    self.cfg.default_fps = v;
                }
            });
            let engine_tabs: Vec<Tab<&'static str>> =
                ENGINES.iter().map(|(v, k)| Tab::new(*v, Icon::Movie, self.i18n.t(k))).collect();
            let current = ENGINES
                .iter()
                .map(|(v, _)| *v)
                .find(|v| *v == self.cfg.default_render_engine)
                .unwrap_or("");
            let engine_label = self.i18n.t("set_lbl_default_engine");
            ui_kit::property_row(ui, &engine_label, |ui| {
                if let Some(v) = ui_kit::segmented_inline(ui, current, &engine_tabs) {
                    self.cfg.default_render_engine = v.to_string();
                }
            });
            ui_kit::hint(ui, self.i18n.t("set_defaults_hint"));
        });
    }

    pub(crate) fn settings_appearance_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let title = self.i18n.t("set_appearance");
        let sub = self.i18n.t("set_theme_hint");
        ui_kit::page_header(ui, Icon::Palette, &title, Some(&sub), |_| {});
        ui.add_space(space::SM);
        if let Some(i) = self.theme_grid(ui) {
            let id = theme::id_of(i).to_string();
            if id != self.cfg.theme {
                self.cfg.theme = id;
                theme::apply_theme(ctx, i);
                self.save_config();
            }
        }
    }

    pub(crate) fn settings_paths_page(&mut self, ui: &mut egui::Ui, busy: bool) {
        let root = self.root();
        let title = self.i18n.t("set_cat_paths_tools");
        let sub = self.i18n.t("set_paths_sub");
        ui_kit::page_header(ui, Icon::FolderOpen, &title, Some(&sub), |ui| self.save_button(ui));

        // ── Game files: folder, active source, clone / delete ──
        let sec = self.i18n.t("set_vpk_heading");
        let cloned_mode = self.cfg.vpk_mode == "cloned_mirror";
        let badge = self.i18n.t(if cloned_mode { "safety_badge_cloned" } else { "safety_badge_direct" });
        Section::new("set_sec_vpk", &sec).icon(Icon::DeployedCode).show_with_actions(
            ui,
            |ui| {
                ui_kit::badge(ui, &badge, if cloned_mode { Tone::Success } else { Tone::Warning });
            },
            |ui| {
                let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
                let valid = dir.join("game/citadel/pak01_dir.vpk").is_file() || dir.join("citadel/pak01_dir.vpk").is_file();
                let (tone, status) = if valid {
                    (Tone::Success, self.i18n.t("tools_status_ok"))
                } else {
                    (Tone::Warning, self.i18n.t("tools_status_missing"))
                };
                let name = self.i18n.t("wel_game_title");
                let hint = self.i18n.t("gate_invalid_dir");
                let check = Check { id: "game_dir", name: &name, role: "", hint: &hint, tone, status, ready: valid };
                let mut path = self.cfg.deadlock_dir.clone();
                if widgets::check_row(ui, &self.i18n, &check, &mut path, true, false, |_| {}) {
                    self.cfg.deadlock_dir = path;
                    self.sync_game_source();
                }

                let lbl = self.i18n.t("set_lbl_active_vpk");
                ui_kit::property_row(ui, &lbl, |ui| {
                    ui.add(egui::Label::new(theme::mono(&self.cfg.deadlock_vpk)).truncate())
                        .on_hover_text(&self.cfg.deadlock_vpk);
                });
                ui_kit::hint(ui, self.i18n.t("set_clone_info"));
                ui.add_space(space::XS);

                self.draw_game_source_choice(ui, busy);
                ui.add_space(space::XS);

                ui.horizontal_wrapped(|ui| {
                    let maps = Btn::secondary(self.i18n.t("sources_clone_maps")).icon(Icon::Public);
                    if ui.add_enabled(!busy, maps).clicked() {
                        self.clone_deadlock_maps();
                    }
                    let mirror_dir = root.join("vpk_mirror");
                    if mirror_dir.exists() {
                        let del = Btn::danger(self.i18n.t("set_btn_delete_mirror")).icon(Icon::Delete);
                        if ui.add_enabled(!busy, del).clicked() {
                            let _ = fs::remove_dir_all(&mirror_dir);
                            // Back to reading the install in place (read only).
                            self.sync_game_source();
                            self.refresh_workspace();
                        }
                    }
                });
                self.draw_inline_progress(ui);
            },
        );

        // ── External tools ──
        let s2v_dir = root.join("tools/source2viewer");
        let statuses = [
            check_tool_status(&self.cfg.source2viewer_cli, &root),
            check_tool_status(&self.cfg.blender, &root),
            check_tool_status(&self.cfg.ffmpeg, &root),
        ];
        // Blender (the second one) is optional and never counts as missing.
        let missing = [&statuses[0], &statuses[2]].iter().filter(|s| !s.is_ready()).count();
        let (tools_tone, tools_badge) = if missing == 0 {
            (Tone::Success, self.i18n.t("tools_all_ready"))
        } else {
            (Tone::Warning, self.i18n.tf("tools_missing_badge", "count", missing))
        };
        let sec = self.i18n.t("set_sec_tools");
        Section::new("set_sec_tools", &sec).icon(Icon::Build).show_with_actions(
            ui,
            |ui| {
                ui_kit::badge(ui, &tools_badge, tools_tone);
            },
            |ui| {
                ui_kit::hint(ui, self.i18n.t("tools_hint"));
                ui.add_space(space::XS);
                let roles = [
                    ("s2v", "Source2Viewer-CLI", self.i18n.t("tools_s2v_role"), self.i18n.tf("tools_s2v_where", "path", s2v_dir.display())),
                    ("blender", "Blender", self.i18n.t("tools_blender_role"), self.i18n.t("tools_blender_where")),
                    ("ffmpeg", "ffmpeg", self.i18n.t("tools_ffmpeg_role"), self.i18n.t("tools_ffmpeg_where")),
                ];
                let ctx = ui.ctx().clone();
                self.ensure_tools_checked(&ctx);
                self.draw_install_missing(ui, &ctx);
                let kinds = [Some(crate::tools::Tool::Source2Viewer), Some(crate::tools::Tool::Blender), Some(crate::tools::Tool::Ffmpeg)];
                let views = kinds.map(|t| t.map(|t| self.tool_view(t)));
                let mut tool_action = None;
                for (k, (id, name, role, hint)) in roles.iter().enumerate() {
                    let check_status = if k == 1 { widgets::optional_tool_status } else { widgets::tool_check_status };
                    let (tone, status, ready) = check_status(&self.i18n, &statuses[k]);
                    let check = Check { id, name, role, hint, tone, status, ready };
                    let mut open_s2v = false;
                    let open_tip = self.i18n.t("tools_open_s2v_folder");
                    let path = match k {
                        0 => &mut self.cfg.source2viewer_cli,
                        1 => &mut self.cfg.blender,
                        _ => &mut self.cfg.ffmpeg,
                    };
                    widgets::check_row(ui, &self.i18n, &check, path, false, false, |ui| {
                        if k == 0 {
                            let b = Btn::ghost(open_tip).icon(Icon::Folder).size(ui_kit::BtnSize::Sm);
                            if ui.add(b).clicked() {
                                open_s2v = true;
                            }
                        }
                        if let (Some(v), Some(t)) = (&views[k], kinds[k]) {
                            if let Some(a) = crate::app::tools_ui::draw_tool_install(ui, &self.i18n, v) {
                                tool_action = Some((t, a));
                            }
                        }
                    });
                    if open_s2v {
                        let _ = fs::create_dir_all(&s2v_dir);
                        self.open_with_system(&s2v_dir);
                    }
                    if k + 1 < roles.len() {
                        ui.add_space(space::XS);
                    }
                }
                ui.add_space(space::XS);
                self.draw_python_row(ui, &ctx);
                if let Some((t, a)) = tool_action {
                    self.apply_tool_action(t, a, &ctx);
                }
            },
        );
    }
}
