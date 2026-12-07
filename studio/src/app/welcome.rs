//! Home page: ASCII welcome banner plus the initial setup (where Blender,
//! Source2Viewer-CLI, ffmpeg and the Deadlock folder live). It is the first page
//! in the bottom page switcher and the default landing page.

use crate::*;
use eframe::egui::{Color32, Margin, RichText, Rounding, Stroke};

const MAX_W: f32 = 780.0;

/// Plain-ASCII banner (the default monospace font has no box-drawing glyphs).
const BANNER: &str = r"__        __  _____  _       ____   ___   __  __  _____
\ \      / / | ____|| |     / ___| / _ \ |  \/  || ____|
 \ \ /\ / /  |  _|  | |    | |    | | | || |\/| ||  _|
  \ V  V /   | |___ | |___ | |___ | |_| || |  | || |___
   \_/\_/    |_____||_____| \____| \___/ |_|  |_||_____|";

/// Small rounded status chip ("Ready", "Not found", ...).
fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.linear_multiply(0.16))
        .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.55)))
        .rounding(Rounding::same(20.0))
        .inner_margin(Margin::symmetric(10.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().strong().color(color));
        });
}

/// One tool row: name, role, status chip, editable path and a Browse button.
/// Returns true when the path changed (so the caller can persist it).
fn tool_row(ui: &mut egui::Ui, i18n: &I18n, name: &str, role: String, hint: String, path: &mut String, ok: bool) -> bool {
    let mut changed = false;
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong().size(15.0));
            ui.label(RichText::new(role).color(theme::TEXT_MUTED()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ok {
                    pill(ui, &i18n.t("tools_status_ok"), theme::ACCENT_GREEN());
                } else {
                    pill(ui, &i18n.t("tools_status_missing"), theme::ACCENT_AMBER());
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 110.0).max(120.0);
            let r = ui.add_sized([w, theme::BTN_H], egui::TextEdit::singleline(path));
            if r.lost_focus() && r.changed() {
                changed = true;
            }
            if r.changed() {
                changed = true;
            }
            if ui.add_sized([96.0, theme::BTN_H], egui::Button::new(i18n.t("set_browse"))).clicked() {
                if let Some(f) = rfd::FileDialog::new().pick_file() {
                    *path = f.display().to_string();
                    changed = true;
                }
            }
        });
        if !ok {
            ui.label(RichText::new(hint).small().color(theme::ACCENT_AMBER()));
        }
    });
    changed
}

impl StudioApp {
    /// Fill every tool path with the best guess (PATH lookup, then default locations).
    fn autodetect_tools(&mut self) {
        let root = self.root();
        self.cfg.blender = default_tool_binary("blender");
        self.cfg.ffmpeg = default_tool_binary("ffmpeg");
        let on_path = check_tool_status("Source2Viewer-CLI", &root);
        self.cfg.source2viewer_cli = if on_path.is_ready() {
            on_path.display_path()
        } else {
            default_source2viewer_path(&root).display().to_string()
        };
        self.save_config();
    }

    pub(crate) fn draw_welcome(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, busy: bool) {
        let root = self.root();
        let blender_ok = check_tool_status(&self.cfg.blender, &root).is_ready();
        let s2v_ok = check_tool_status(&self.cfg.source2viewer_cli, &root).is_ready();
        let ffmpeg_ok = check_tool_status(&self.cfg.ffmpeg, &root).is_ready();
        let missing = [blender_ok, s2v_ok, ffmpeg_ok].iter().filter(|ok| !**ok).count();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let side = ((ui.available_width() - MAX_W) * 0.5).max(0.0);
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_max_width(MAX_W.min(ui.available_width()));

                    // ── Hero ────────────────────────────────────────────────
                    ui.add_space(12.0);
                    theme::card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(BANNER)
                                    .monospace()
                                    .size(15.0)
                                    .color(theme::ACCENT_BLUE()),
                            );
                            ui.add_space(6.0);
                            ui.label(RichText::new(self.i18n.t("wel_title")).size(20.0).strong());
                            ui.label(RichText::new(self.i18n.t("wel_subtitle")).color(theme::TEXT_MUTED()));
                        });
                    });
                    ui.add_space(16.0);

                    // ── Setup ───────────────────────────────────────────────
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.i18n.t("wel_setup_heading")).strong().size(16.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(self.i18n.t("wel_autodetect")).rounding(Rounding::same(theme::BTN_H / 2.0))).clicked() {
                                self.autodetect_tools();
                            }
                        });
                    });
                    ui.label(RichText::new(self.i18n.t("wel_setup_hint")).color(theme::TEXT_MUTED()));
                    ui.add_space(6.0);

                    let mut changed = false;
                    changed |= tool_row(
                        ui,
                        &self.i18n,
                        "Blender",
                        self.i18n.t("tools_blender_role"),
                        self.i18n.t("tools_blender_where"),
                        &mut self.cfg.blender,
                        blender_ok,
                    );
                    changed |= tool_row(
                        ui,
                        &self.i18n,
                        "Source2Viewer-CLI",
                        self.i18n.t("tools_s2v_role"),
                        self.i18n.tf("tools_s2v_where", "path", root.join("tools/source2viewer").display()),
                        &mut self.cfg.source2viewer_cli,
                        s2v_ok,
                    );
                    changed |= tool_row(
                        ui,
                        &self.i18n,
                        "ffmpeg",
                        self.i18n.t("tools_ffmpeg_role"),
                        self.i18n.t("tools_ffmpeg_where"),
                        &mut self.cfg.ffmpeg,
                        ffmpeg_ok,
                    );
                    if changed {
                        self.save_config();
                    }

                    // ── Deadlock game folder (read-only source for the clone) ─
                    ui.add_space(4.0);
                    theme::card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
                        let valid = dir.join("game/citadel/pak01_dir.vpk").is_file()
                            || dir.join("citadel/pak01_dir.vpk").is_file();
                        let cloned = self.has_clone();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(self.i18n.t("wel_game_title")).strong().size(15.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if cloned {
                                    pill(ui, &self.i18n.t("wel_game_cloned"), theme::ACCENT_GREEN());
                                } else if valid {
                                    pill(ui, &self.i18n.t("tools_status_ok"), theme::ACCENT_GREEN());
                                } else {
                                    pill(ui, &self.i18n.t("tools_status_missing"), theme::ACCENT_AMBER());
                                }
                            });
                        });
                        ui.label(RichText::new(self.i18n.t("wel_game_hint")).small().color(theme::TEXT_MUTED()));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 110.0).max(120.0);
                            ui.add_sized([w, theme::BTN_H], egui::TextEdit::singleline(&mut self.cfg.deadlock_dir));
                            if ui.add_sized([96.0, theme::BTN_H], egui::Button::new(self.i18n.t("set_browse"))).clicked() {
                                if let Some(f) = rfd::FileDialog::new().pick_folder() {
                                    self.cfg.deadlock_dir = f.display().to_string();
                                    self.save_config();
                                }
                            }
                        });
                        if !cloned {
                            ui.add_space(4.0);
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
                        }
                    });

                    // ── Footer ──────────────────────────────────────────────
                    ui.add_space(14.0);
                    if missing > 0 {
                        ui.label(
                            RichText::new(self.i18n.tf("wel_missing_note", "count", missing))
                                .color(theme::ACCENT_AMBER()),
                        );
                        ui.add_space(4.0);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_sized([160.0, theme::BTN_H + 4.0], theme::primary_button(&self.i18n.t("wel_start")))
                            .clicked()
                        {
                            self.page = WorkspacePage::Viewer;
                        }
                    });
                    ui.add_space(24.0);
                });
            });
        });
    }
}
