//! About, credits and keyboard shortcuts. The content functions are shared by
//! the Settings pages and the Help sheets (`menu_bar::draw_app_windows`).

use crate::*;
use theme::{radius, size, space};
use ui_kit::{Btn, Section, Tone};

pub(crate) const DISCORD_URL: &str = "https://discord.gg/AxJJRSh23z";
pub(crate) const KOFI_URL: &str = "https://ko-fi.com/vixcho";
const REPO_URL: &str = "https://github.com/TheVixcho/SourceOpenFilm";

/// Credits: name, role i18n key, licence, url.
const CREDITS: [(&str, &str, &str, &str); 14] = [
    ("TheVixcho", "credit_vixcho", "GPL-3.0-or-later", REPO_URL),
    ("deadlockrigs · Sirsyorrz", "credit_deadlockrigs", "GPL-3.0-or-later", "https://github.com/Sirsyorrz/deadlockrigs"),
    ("Deadlock Bridge · Divined", "credit_bridge", "GPL-3.0-or-later", "https://github.com/Sirsyorrz/deadlockrigs"),
    ("RenderLock · cravvnn", "credit_renderlock", "MIT", "https://github.com/cravvnn/RenderLock"),
    ("CMU Graphics Lab Motion Capture Database", "credit_cmu_mocap", "CMU terms", "http://mocap.cs.cmu.edu/"),
    ("Source 2 Viewer (ValveResourceFormat)", "credit_s2v", "MIT", "https://valveresourceformat.github.io/"),
    ("Blender", "credit_blender", "GPL", "https://www.blender.org/"),
    ("FFmpeg", "credit_ffmpeg", "LGPL / GPL", "https://ffmpeg.org/"),
    ("FFmpeg-Builds · BtbN", "credit_btbn", "MIT (builds: GPL-3.0)", "https://github.com/BtbN/FFmpeg-Builds"),
    ("Python · python-build-standalone", "credit_python", "PSF-2.0 / MPL-2.0", "https://github.com/astral-sh/python-build-standalone"),
    ("NumPy", "credit_numpy", "BSD-3-Clause", "https://numpy.org/"),
    ("Pillow", "credit_pillow", "MIT-CMU", "https://python-pillow.org/"),
    ("Google Material Symbols", "credit_icons", "Apache-2.0", "https://fonts.google.com/icons"),
    ("egui / eframe", "credit_egui", "MIT / Apache-2.0", "https://github.com/emilk/egui"),
];

/// Key combination: literal keys, or an i18n key (prefix `@`) for keys whose
/// names differ per language (Space, Del, mouse wheel...).
type Keys = &'static str;

/// Shortcut groups: (group i18n key, icon, [(keys, action i18n key)]).
const SHORTCUTS: [(&str, Icon, &[(Keys, &str)]); 4] = [
    (
        "sc_group_general",
        Icon::Keyboard,
        &[
            ("Ctrl+N", "menu_new_project"),
            ("Ctrl+O", "menu_open_project"),
            ("Ctrl+S", "menu_save"),
            ("Ctrl+Shift+S", "menu_save_as"),
            ("@sc_key_pages", "sc_pages"),
            ("Ctrl+,", "menu_preferences"),
            ("F1", "menu_shortcuts"),
            ("F5", "btn_refresh"),
            ("F11", "menu_fullscreen"),
            ("Ctrl+Q", "menu_quit"),
        ],
    ),
    (
        "sc_group_timeline",
        Icon::ViewTimeline,
        &[
            ("@sc_key_space", "sc_play_pause"),
            ("@sc_key_arrows", "sc_step"),
            ("@sc_key_home_end", "sc_first_last"),
            ("@sc_key_split", "ed_split_clip"),
            ("K", "ed_xform_key_btn"),
            ("@sc_key_delete", "menu_delete_sel"),
            ("@sc_key_ctrl_wheel", "sc_time_zoom"),
            ("@sc_key_shift_wheel", "sc_time_pan"),
            ("@sc_key_ctrl_wheel_names", "sc_track_height"),
        ],
    ),
    (
        "sc_group_editor",
        Icon::Movie,
        &[
            ("@sc_key_rail", "sc_rail_tools"),
            ("V", "sc_vp_camera"),
            ("G", "sc_vp_move"),
            ("P", "sc_vp_pose"),
        ],
    ),
    ("sc_group_viewport", Icon::ViewInAr, &[("@sc_key_fly", "sc_fly")]),
];

/// Keyboard key cap: monospace text on a raised rounded chip.
fn keycap(ui: &mut egui::Ui, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::font_mono_compact(), theme::TEXT_PRIMARY());
    let sz = egui::vec2(g.size().x + space::SM * 2.0, size::CONTROL_SM - space::XS);
    let (r, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
    ui.painter().rect(r, radius::SM, theme::BG_WIDGET(), egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
    ui.painter().galley(r.center() - g.size() * 0.5, g, theme::TEXT_PRIMARY());
}

impl StudioApp {
    fn shortcut_keys(&self, keys: &str) -> String {
        match keys.strip_prefix('@') {
            Some(k) => self.i18n.t(k),
            None => keys.to_string(),
        }
    }

    /// Two-column shortcuts table (action | keys), grouped by area.
    pub(crate) fn shortcuts_table(&self, ui: &mut egui::Ui) {
        for (gi, (group, icon, rows)) in SHORTCUTS.iter().enumerate() {
            if gi > 0 {
                ui.add_space(space::MD);
            }
            ui_kit::section_header(ui, Some(*icon), &self.i18n.t(group));
            ui_kit::divider(ui);
            for (keys, action) in rows.iter() {
                let w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(w, size::ROW),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_height(size::ROW);
                        ui.label(egui::RichText::new(self.i18n.t(action)).color(theme::TEXT_PRIMARY()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            keycap(ui, &self.shortcut_keys(keys));
                        });
                    },
                );
            }
        }
    }

    /// App identity: icon, name, version, description and the community links.
    pub(crate) fn about_content(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            match self.app_icon_tex {
                Some(ref tex) => {
                    ui.add(egui::Image::new((tex.id(), egui::vec2(size::ICON_XL, size::ICON_XL))));
                }
                None => {
                    ui.add(icons::image(ctx, Icon::Movie, size::ICON_XL, theme::ACCENT_BLUE()));
                }
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::XXS;
                ui.label(theme::title(self.i18n.t("app_title")));
                ui.horizontal(|ui| {
                    ui_kit::badge(ui, &format!("v{}", env!("CARGO_PKG_VERSION")), Tone::Accent);
                    if !self.local_build_info.commit.is_empty() {
                        ui_kit::badge(ui, &self.local_build_info.commit, Tone::Neutral);
                    }
                });
            });
        });
        ui.add_space(space::MD);
        ui.add(egui::Label::new(egui::RichText::new(self.i18n.t("about_text")).color(theme::TEXT_PRIMARY())).wrap());
        ui.add_space(space::XS);
        ui_kit::hint(ui, self.i18n.t("about_icons"));
        ui.add_space(space::MD);
        ui.horizontal_wrapped(|ui| {
            let discord = Btn::secondary(self.i18n.t("btn_help_discord"))
                .icon(Icon::Forum)
                .tooltip(self.i18n.t("btn_help_discord_tip"));
            if ui.add(discord).clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(DISCORD_URL));
            }
            let kofi = Btn::secondary(self.i18n.t("btn_donate"))
                .icon(Icon::Favorite)
                .tooltip(self.i18n.t("btn_donate_tip"));
            if ui.add(kofi).clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(KOFI_URL));
            }
            let repo = Btn::ghost(self.i18n.t("about_source_code")).icon(Icon::OpenInNew).tooltip(REPO_URL);
            if ui.add(repo).clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(REPO_URL));
            }
        });
    }

    /// Credits list: name + licence, role below; link button on hover.
    pub(crate) fn credits_list(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let row_h = size::ROW + size::CONTROL_SM - space::XS;
        for (name, role, license, url) in CREDITS {
            let open_tip = self.i18n.t("about_open_link");
            let r = ui_kit::list_row_h(ui, ("credit", name), false, row_h, |ui, hovered| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.label(theme::strong(name));
                        ui_kit::badge(ui, license, Tone::Neutral);
                    });
                    ui.add(egui::Label::new(theme::caption(self.i18n.t(role))).truncate());
                });
                if hovered {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(icons::image(ui.ctx(), Icon::OpenInNew, size::ICON, theme::TEXT_MUTED()));
                    });
                }
            });
            if r.on_hover_text(format!("{open_tip}: {url}")).clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
        }
        ui.add_space(space::SM);
        ui_kit::hint(ui, self.i18n.t("credit_valve"));
    }

    pub(crate) fn settings_shortcuts_page(&self, ui: &mut egui::Ui) {
        let title = self.i18n.t("menu_shortcuts");
        let sub = self.i18n.t("sc_subtitle");
        ui_kit::page_header(ui, Icon::Keyboard, &title, Some(&sub), |_| {});
        self.shortcuts_table(ui);
    }

    pub(crate) fn settings_about_page(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let title = self.i18n.t("set_nav_about");
        ui_kit::page_header(ui, Icon::Info, &title, None, |_| {});
        ui_kit::card(ui, |ui| {
            ui.set_width(ui.available_width());
            self.about_content(ui, ctx);
        });
        ui.add_space(space::LG);
        let sec = self.i18n.t("menu_credits");
        Section::new("about_credits", &sec).icon(Icon::Groups).show(ui, |ui| self.credits_list(ui, ctx));
    }
}
