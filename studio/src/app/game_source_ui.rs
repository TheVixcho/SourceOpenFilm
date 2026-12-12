//! The choice of where the game files are read from: the user's Deadlock
//! folder (read only, no extra disk) or a local copy in `vpk_mirror/` (60+ GB).
//! Shown on Home and in Settings → Paths.

use crate::game_source::{self, Preference};
use crate::ui_kit::{Btn, Tone};
use crate::*;
use theme::{radius, size, space};

impl StudioApp {
    /// Two option cards. `busy`: a clone is running. Clicking a card applies it;
    /// the clone card also carries the button that makes the copy.
    pub(crate) fn draw_game_source_choice(&mut self, ui: &mut egui::Ui, busy: bool) {
        let root = self.root();
        let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
        let install_ok = game_source::install_game_dir(&dir).is_some();
        let cloned = self.has_clone();
        let using_clone = game_source::using_clone(&root);
        let mut pick: Option<Preference> = None;
        let mut start_clone = false;

        ui.label(egui::RichText::new(self.i18n.t("gs_heading")).strong());
        ui.add_space(space::XS);

        // Read the game folder.
        let sel = game_source::game_dir(&root).is_some() && !using_clone;
        let title = self.i18n.t("gs_install_title");
        let body = self.i18n.t(if install_ok { "gs_install_body" } else { "gs_install_missing" });
        if self.source_card(ui, "gs_card_install", Icon::FolderOpen, &title, &body, sel, install_ok, |_| {}) {
            pick = Some(Preference::Install);
        }
        ui.add_space(space::XS);

        // Make a local copy.
        let title = self.i18n.t("gs_clone_title");
        let body = self.i18n.t(if cloned { "gs_clone_done" } else { "gs_clone_body" });
        let clone_lbl = self.i18n.t("set_btn_clone");
        let can_clone = install_ok && !busy;
        let clicked = self.source_card(ui, "gs_card_clone", Icon::ContentCopy, &title, &body, using_clone, true, |ui| {
            if !cloned {
                ui.add_space(space::XS);
                if ui.add_enabled(can_clone, Btn::accent(clone_lbl).icon(Icon::ContentCopy)).clicked() {
                    start_clone = true;
                }
            }
        });
        if clicked && cloned {
            pick = Some(Preference::Clone);
        }
        if busy && !cloned {
            self.draw_inline_progress(ui);
        }

        if let Some(p) = pick {
            if p != Preference::parse(&self.cfg.game_source) || (p == Preference::Install) == using_clone {
                self.set_game_source(p);
            }
        }
        if start_clone {
            // Reading the copy as soon as it exists.
            self.cfg.game_source = Preference::Clone.as_str().to_string();
            self.save_config();
            self.sync_game_source();
            self.clone_deadlock_vpks();
        }
    }

    /// One option card; `extra` draws below the text. Returns true when clicked.
    #[allow(clippy::too_many_arguments)]
    fn source_card(
        &self,
        ui: &mut egui::Ui,
        id: &str,
        icon: Icon,
        title: &str,
        body: &str,
        selected: bool,
        enabled: bool,
        extra: impl FnOnce(&mut egui::Ui),
    ) -> bool {
        let (fill, stroke) = if selected {
            (theme::with_alpha(theme::ACCENT_BLUE(), 28), egui::Stroke::new(1.5_f32, theme::ACCENT_BLUE()))
        } else {
            (theme::BG_CARD(), egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
        };
        let out = egui::Frame::none().fill(fill).stroke(stroke).rounding(radius::LG).inner_margin(egui::Margin::same(space::SM)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let tint = if selected { theme::ACCENT_BLUE() } else { theme::TEXT_MUTED() };
                ui.add(icons::image(ui.ctx(), icon, size::ICON_MD, tint));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(title).strong());
                        if selected {
                            ui_kit::badge(ui, &self.i18n.t("gs_in_use"), Tone::Success);
                        }
                    });
                    ui.label(theme::caption(body));
                    extra(ui);
                });
            });
        });
        // The whole card is the click target (the button inside keeps its own click).
        let resp = ui.interact(out.response.rect, ui.id().with(id), egui::Sense::click());
        resp.clicked() && enabled && !selected
    }
}
