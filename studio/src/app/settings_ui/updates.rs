//! Settings pages: Updates (channel, check / install / restart, latest
//! release) and Patch notes.

use crate::*;
use theme::{size, space};
use ui_kit::{Btn, Section, Tab, Tone};

/// Patch notes: version, title key, item keys (newest first).
const PATCH_NOTES: [(&str, &str, &[&str]); 4] = [
    (
        "v0.2.1",
        "pn_v021_title",
        &[
            "pn_v021_item1",
            "pn_v021_item2",
            "pn_v021_item3",
            "pn_v021_item4",
            "pn_v021_item5",
            "pn_v021_item6",
            "pn_v021_item7",
            "pn_v021_item8",
            "pn_v021_item9",
            "pn_v021_item10",
            "pn_v021_item11",
            "pn_v021_item12",
        ],
    ),
    (
        "v0.2.0",
        "pn_v020_title",
        &[
            "pn_v020_item12",
            "pn_v020_item13",
            "pn_v020_item14",
            "pn_v020_item15",
            "pn_v020_item16",
            "pn_v020_item17",
            "pn_v020_item18",
            "pn_v020_item19",
            "pn_v020_item20",
            "pn_v020_item21",
            "pn_v020_item22",
            "pn_v020_item23",
            "pn_v020_item24",
            "pn_v020_item25",
            "pn_v020_item26",
            "pn_v020_item27",
            "pn_v020_item1",
            "pn_v020_item2",
            "pn_v020_item3",
            "pn_v020_item4",
            "pn_v020_item5",
            "pn_v020_item6",
            "pn_v020_item7",
            "pn_v020_item8",
            "pn_v020_item9",
            "pn_v020_item10",
            "pn_v020_item11",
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
    ("v0.1.0", "pn_v010_title", &["pn_v010_item1", "pn_v010_item2", "pn_v010_item3", "pn_v010_item4"]),
];

/// List item with a small painted bullet (no text glyph).
fn bullet_item(ui: &mut egui::Ui, text: String, tint: egui::Color32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let line_h = ui.text_style_height(&egui::TextStyle::Body);
        let (r, _) = ui.allocate_exact_size(egui::vec2(space::SM, line_h), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), space::XXS + 0.5, tint);
        ui.add(egui::Label::new(egui::RichText::new(text).color(theme::TEXT_PRIMARY())).wrap());
    });
}

impl StudioApp {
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
        let idle = !busy && !checking && !applying;

        let mut trigger_check = false;
        let mut trigger_apply = false;
        let mut trigger_restart = false;

        let title = self.i18n.t("set_cat_updates");
        let commit = if self.local_build_info.commit.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.local_build_info.commit)
        };
        let sub = format!("{}: v{}{}", self.i18n.t("upd_current_ver"), env!("CARGO_PKG_VERSION"), commit);
        ui_kit::page_header(ui, Icon::Update, &title, Some(&sub), |ui| {
            let b = Btn::primary(self.i18n.t("upd_btn_check")).icon(Icon::Refresh);
            if ui.add_enabled(idle, b).clicked() {
                trigger_check = true;
            }
        });

        // Status messages first: they are what the user is waiting for.
        if checking || applying {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(size::ICON).color(theme::ACCENT_BLUE()));
                ui.label(theme::muted(self.i18n.t(if applying { "upd_downloading" } else { "upd_checking" })));
            });
            self.draw_inline_progress(ui);
            ui.add_space(space::SM);
        }
        if let Some(ref err) = err_res {
            ui_kit::callout(ui, Tone::Danger, Icon::Error, err.clone());
            ui.add_space(space::SM);
        }
        if let Some(ref rel_label) = applied_res {
            ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, self.i18n.tf("upd_applied_msg", "version", rel_label));
            ui.add_space(space::XS);
            if ui.add(Btn::accent(self.i18n.t("upd_btn_restart")).icon(Icon::RestartAlt)).clicked() {
                trigger_restart = true;
            }
            ui.add_space(space::SM);
        }

        // Channel.
        let sec = self.i18n.t("upd_sec_channel");
        Section::new("upd_sec_channel", &sec).icon(Icon::Tune).show(ui, |ui| {
            let prev = self.normalized_update_channel();
            let tabs = [
                Tab::new("release", Icon::Check, self.i18n.t("upd_channel_release")),
                Tab::new("beta", Icon::NewReleases, self.i18n.t("upd_channel_beta")),
            ];
            let lbl = self.i18n.t("upd_lbl_channel");
            let chosen = ui_kit::property_row(ui, &lbl, |ui| ui_kit::segmented_inline(ui, prev, &tabs));
            ui_kit::hint(ui, self.i18n.t("upd_channel_hint"));
            if let Some(ch) = chosen {
                self.cfg.update_channel = ch.to_string();
                self.save_config();
                self.check_for_updates();
            }
        });

        // Latest release.
        if let Some(ref info) = check_res {
            let sec = self.i18n.t("upd_sec_latest");
            let (tone, status) = if info.update_available {
                (Tone::Warning, self.i18n.t("upd_status_available"))
            } else {
                (Tone::Success, self.i18n.t("upd_status_uptodate"))
            };
            Section::new("upd_sec_latest", &sec).icon(Icon::NewReleases).show_with_actions(
                ui,
                |ui| {
                    if info.latest_version.is_empty() {
                        return;
                    }
                    ui_kit::badge(ui, &status, tone);
                },
                |ui| {
                    if !info.message.is_empty() && info.latest_version.is_empty() {
                        ui_kit::hint(ui, info.message.clone());
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.label(theme::strong(&info.release_name));
                        let ch_key = if info.prerelease { "upd_tag_prerelease" } else { "upd_tag_release" };
                        ui_kit::badge(ui, &self.i18n.t(ch_key), Tone::Neutral);
                    });
                    let mb = info.size_bytes as f64 / (1024.0 * 1024.0);
                    ui_kit::hint(
                        ui,
                        self.i18n
                            .t("upd_release_meta")
                            .replace("{tag}", &info.tag)
                            .replace("{size}", &format!("{mb:.1}")),
                    );
                    ui.add_space(space::XS);
                    ui.horizontal_wrapped(|ui| {
                        if !info.download_url.is_empty() {
                            let label = self.i18n.t(if info.update_available { "upd_btn_install" } else { "upd_btn_reinstall" });
                            let b = if info.update_available {
                                Btn::accent(label).icon(Icon::Download)
                            } else {
                                Btn::secondary(label).icon(Icon::Download)
                            };
                            if ui.add_enabled(idle, b).clicked() {
                                trigger_apply = true;
                            }
                        }
                        if !info.html_url.is_empty() {
                            let b = Btn::ghost(self.i18n.t("upd_btn_view_release"))
                                .icon(Icon::OpenInNew)
                                .tooltip(info.html_url.clone());
                            if ui.add(b).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(&info.html_url));
                            }
                        }
                    });
                    if !info.body.trim().is_empty() {
                        ui.add_space(space::SM);
                        ui_kit::well(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui_kit::hint(ui, info.body.trim().to_string());
                        });
                    }
                },
            );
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
    }

    pub(crate) fn draw_patch_notes_settings(&self, ui: &mut egui::Ui) {
        let title = self.i18n.t("pn_heading");
        let sub = self.i18n.t("pn_subtitle");
        ui_kit::page_header(ui, Icon::NewReleases, &title, Some(&sub), |_| {});
        for (idx, (ver, title_key, items)) in PATCH_NOTES.iter().enumerate() {
            let latest = idx == 0;
            let heading = format!("{ver}  {}", self.i18n.t(title_key));
            let mut section = Section::new(("pn", *ver), &heading).default_open(latest);
            if latest {
                section = section.icon(Icon::NewReleases).subtitle(self.i18n.t("pn_latest"));
            }
            section.show(ui, |ui| {
                let tint = if latest { theme::ACCENT_BLUE() } else { theme::TEXT_FAINT() };
                for key in *items {
                    bullet_item(ui, self.i18n.t(key), tint);
                }
            });
        }
    }
}
