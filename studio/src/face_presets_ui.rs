//! Face rig panel shared by the Animator and the Editor: deadlockrigs'
//! expression and viseme presets plus the 52 ARKit channels, all mapped onto
//! the studio face deformer (`viewport3d::face_arkit`). The caller keys the
//! returned `FacialPose` at the current frame.

use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use crate::viewport3d::face_arkit::{self, ArkitWeights};
use crate::viewport3d::FacialPose;
use eframe::egui;

/// Per-panel UI state (kept by the Animator and the Editor separately).
pub struct FaceRigUi {
    /// Preset strength (0..1).
    pub intensity: f32,
    /// Current ARKit channel values shown by the sliders.
    pub weights: ArkitWeights,
    pub show_channels: bool,
    /// Last preset applied (highlighted).
    pub last_preset: Option<String>,
}

impl Default for FaceRigUi {
    fn default() -> Self {
        Self { intensity: 1.0, weights: ArkitWeights::new(), show_channels: false, last_preset: None }
    }
}

/// Draw the panel. Returns the pose to key when the user applied a preset or moved a channel.
pub fn draw_face_rig(ui: &mut egui::Ui, st: &mut FaceRigUi, i18n: &I18n) -> Option<FacialPose> {
    let ctx = ui.ctx().clone();
    let mut out = None;
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(icons::image(&ctx, Icon::Face, 16.0, theme::ACCENT_AMBER()));
            ui.strong(egui::RichText::new(i18n.t("face_rig_heading")).color(theme::ACCENT_AMBER()));
        });
        ui.label(egui::RichText::new(i18n.t("face_rig_help")).small().color(theme::TEXT_MUTED()));
        ui.horizontal(|ui| {
            ui.label(i18n.t("face_intensity"));
            ui.add(egui::Slider::new(&mut st.intensity, 0.1..=1.0).max_decimals(2));
        });

        let mut apply = |st: &mut FaceRigUi, key: &str, w: &ArkitWeights| {
            st.weights = face_arkit::scaled(w, st.intensity);
            st.last_preset = Some(key.to_string());
            out = Some(face_arkit::to_facial_pose(&st.weights));
        };

        ui.label(egui::RichText::new(i18n.t("face_expressions")).small().strong().color(theme::ACCENT_BLUE()));
        ui.horizontal_wrapped(|ui| {
            for (key, w) in face_arkit::expressions() {
                let on = st.last_preset.as_deref() == Some(key);
                if ui.selectable_label(on, i18n.t(key)).clicked() {
                    apply(st, key, &w);
                }
            }
        });
        ui.label(egui::RichText::new(i18n.t("face_visemes")).small().strong().color(theme::ACCENT_BLUE()));
        ui.horizontal_wrapped(|ui| {
            for (label, w) in face_arkit::visemes() {
                let on = st.last_preset.as_deref() == Some(label);
                if ui.selectable_label(on, label).on_hover_text(i18n.t("face_viseme_tip")).clicked() {
                    apply(st, label, &w);
                }
            }
        });

        egui::CollapsingHeader::new(i18n.t("face_channels"))
            .id_salt("face_rig_channels")
            .open(Some(st.show_channels))
            .show(ui, |ui| {
                let mut changed = false;
                for (gkey, chans) in face_arkit::groups() {
                    ui.label(egui::RichText::new(i18n.t(gkey)).small().strong().color(theme::ACCENT_BLUE()));
                    for ch in chans {
                        let mut v = st.weights.get(ch).copied().unwrap_or(0.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(ch).monospace());
                            if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).max_decimals(2)).changed() {
                                changed = true;
                            }
                        });
                        if v > 0.0 {
                            st.weights.insert(ch.to_string(), v);
                        } else {
                            st.weights.remove(ch);
                        }
                    }
                }
                if changed {
                    st.last_preset = None;
                    out = Some(face_arkit::to_facial_pose(&st.weights));
                }
            })
            .header_response
            .clicked()
            .then(|| st.show_channels = !st.show_channels);

        if ui.add(icons::button(&ctx, Icon::Refresh, &i18n.t("face_neutral"))).clicked() {
            st.weights.clear();
            st.last_preset = None;
            out = Some(FacialPose::default());
        }
    });
    out
}
