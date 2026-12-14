//! Cloth physics panel shared by Animator → Physics and Editor → Physics:
//! on/off, material presets, material and wind sliders, collisions. The
//! simulation itself is `viewport3d::cloth_sim`; the caller owns the settings
//! (one model in Composition, the active channel in the Editor) and acts on the
//! returned [`ClothUiResponse`].

use crate::i18n::I18n;
use crate::icons::Icon;
use crate::theme::{self, space};
use crate::ui_kit::{self, Btn, Section, Tone};
use crate::viewport3d::{ClothPreset, ClothSettings};
use eframe::egui;

/// What the user did in the panel this frame.
#[derive(Default)]
pub struct ClothUiResponse {
    /// A setting changed.
    pub changed: bool,
    /// Restart the simulation from the carried pose.
    pub restart: bool,
    /// Save the settings as the model's default (`<model>.cloth.json`).
    pub save_default: bool,
    /// Load the model's saved default.
    pub load_default: bool,
}

/// Which model-default buttons to show.
pub struct ProfileButtons {
    pub save: bool,
    pub load: bool,
    /// The model already has a saved default.
    pub has_saved: bool,
}

/// Draw the cloth physics sections. `joints` is the number of cloth joints of
/// the model (`None` while it loads).
pub fn draw_cloth_panel(
    ui: &mut egui::Ui,
    id: &str,
    s: &mut ClothSettings,
    joints: Option<usize>,
    profile: ProfileButtons,
    i18n: &I18n,
) -> ClothUiResponse {
    let mut out = ClothUiResponse::default();
    let before = *s;
    let mut restart = false;

    Section::new((id, "main"), &i18n.t("cloth_heading"))
        .icon(Icon::Wind)
        .help(i18n.t("cloth_help"))
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("cloth_restart")).clicked() {
                    restart = true;
                }
            },
            |ui| {
                ui_kit::prop_toggle(ui, &i18n.t("cloth_enable"), &mut s.enabled);
                ui.add_space(space::XS);
                match joints {
                    Some(0) => ui_kit::callout(ui, Tone::Warning, Icon::Info, i18n.t("cloth_no_joints")),
                    Some(n) => {
                        ui_kit::hint(ui, i18n.tf("cloth_joints", "count", n));
                    }
                    None => {
                        ui_kit::hint(ui, i18n.t("cloth_loading"));
                    }
                }
                ui.add_space(space::SM);
                ui.label(theme::overline(i18n.t("cloth_presets")));
                ui.horizontal_wrapped(|ui| {
                    for p in ClothPreset::ALL {
                        let mut probe = *s;
                        p.apply(&mut probe);
                        let selected = probe == *s;
                        if ui_kit::chip(ui, selected, &i18n.t(p.key())).clicked() {
                            p.apply(s);
                        }
                    }
                });
                ui.add_space(space::SM);
                ui_kit::prop_slider(ui, &i18n.t("cloth_influence"), &mut s.influence, 0.0..=1.0);
                ui_kit::prop_toggle(ui, &i18n.t("cloth_collisions"), &mut s.collisions);
            },
        );

    Section::new((id, "material"), &i18n.t("cloth_material")).icon(Icon::Tune).show(ui, |ui| {
        ui_kit::prop_slider(ui, &i18n.t("cloth_gravity"), &mut s.gravity, 0.0..=3.0);
        ui_kit::prop_slider(ui, &i18n.t("cloth_stiffness"), &mut s.stiffness, 0.0..=1.0);
        ui_kit::prop_slider(ui, &i18n.t("cloth_damping"), &mut s.damping, 0.0..=0.5);
        ui_kit::prop_slider(ui, &i18n.t("cloth_pin"), &mut s.pin_height, 0.0..=0.6)
            .on_hover_text(i18n.t("cloth_pin_tip"));
    });

    Section::new((id, "wind"), &i18n.t("cloth_wind_heading")).icon(Icon::Wind).show(ui, |ui| {
        ui_kit::prop_slider_suffix(ui, &i18n.t("cloth_wind"), &mut s.wind, 0.0..=40.0, " m/s²");
        ui_kit::prop_slider_suffix(ui, &i18n.t("cloth_wind_dir"), &mut s.wind_dir_deg, 0.0..=360.0, "°");
        ui_kit::prop_slider(ui, &i18n.t("cloth_turbulence"), &mut s.turbulence, 0.0..=1.0);
    });

    if profile.save || profile.load {
        ui.add_space(space::SM);
        ui.horizontal_wrapped(|ui| {
            if profile.save && ui.add(Btn::accent(i18n.t("cloth_save_default")).icon(Icon::Save).small()).on_hover_text(i18n.t("cloth_save_default_tip")).clicked() {
                out.save_default = true;
            }
            if profile.load {
                let b = Btn::ghost(i18n.t("cloth_load_default")).icon(Icon::Refresh).small();
                if ui.add_enabled(profile.has_saved, b).on_hover_text(i18n.t("cloth_load_default_tip")).clicked() {
                    out.load_default = true;
                }
            }
        });
    }

    out.changed = *s != before;
    // Turning the simulation on starts it fresh.
    out.restart = restart || (s.enabled && !before.enabled);
    out
}
