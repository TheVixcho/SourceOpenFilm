//! Face rig panel shared by the Animator and the Editor: deadlockrigs'
//! expression and viseme presets plus the 52 ARKit channels, all mapped onto
//! the studio face deformer (`viewport3d::face_arkit`). The caller keys the
//! returned `FacialPose` at the current frame. Built from `ui_kit` so it looks
//! like every other inspector section.

use crate::i18n::I18n;
use crate::icons::Icon;
use crate::theme::{self, space};
use crate::ui_kit::{self, Btn, Section};
use crate::viewport3d::face_arkit::{self, ArkitWeights};
use crate::viewport3d::FacialPose;
use eframe::egui;

/// Per-panel UI state (kept by the Animator and the Editor separately).
pub struct FaceRigUi {
    /// Preset strength (0..1).
    pub intensity: f32,
    /// Current ARKit channel values shown by the sliders.
    pub weights: ArkitWeights,
    /// Last preset applied (highlighted).
    pub last_preset: Option<String>,
}

impl Default for FaceRigUi {
    fn default() -> Self {
        Self { intensity: 1.0, weights: ArkitWeights::new(), last_preset: None }
    }
}

/// Wrapped row of preset chips. Returns the clicked preset.
fn preset_chips<'a>(
    ui: &mut egui::Ui,
    presets: &'a [(&'a str, ArkitWeights)],
    last: Option<&str>,
    label: impl Fn(&str) -> String,
    tip: Option<&str>,
) -> Option<&'a (&'a str, ArkitWeights)> {
    let mut hit = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::splat(space::XS);
        for p in presets {
            let mut r = ui_kit::chip(ui, last == Some(p.0), &label(p.0));
            if let Some(t) = tip {
                r = r.on_hover_text(t);
            }
            if r.clicked() {
                hit = Some(p);
            }
        }
    });
    hit
}

/// Draw the face rig as a collapsible section (`id` keeps its open state).
/// Returns the pose to key when the user applied a preset or moved a channel.
pub fn draw_face_rig(ui: &mut egui::Ui, id: &str, st: &mut FaceRigUi, i18n: &I18n) -> Option<FacialPose> {
    let mut out = None;
    let mut neutral = false;
    Section::new(id, &i18n.t("face_rig_heading"))
        .icon(Icon::Face)
        .help(i18n.t("face_rig_help"))
        .show_with_actions(
            ui,
            |ui| {
                let b = Btn::ghost(i18n.t("face_neutral")).icon(Icon::RestartAlt).size(ui_kit::BtnSize::Sm);
                neutral = ui.add(b).clicked();
            },
            |ui| {
                ui_kit::prop_slider(ui, &i18n.t("face_intensity"), &mut st.intensity, 0.1..=1.0);

                ui.add_space(space::XS);
                ui.label(theme::overline(i18n.t("face_expressions")));
                let expressions = face_arkit::expressions();
                let last = st.last_preset.clone();
                let hit = preset_chips(ui, &expressions, last.as_deref(), |k| i18n.t(k), None);
                ui.add_space(space::SM);
                ui.label(theme::overline(i18n.t("face_visemes")));
                let visemes = face_arkit::visemes();
                let tip = i18n.t("face_viseme_tip");
                let hit = hit.or(preset_chips(ui, &visemes, last.as_deref(), |k| k.to_string(), Some(&tip)));
                if let Some((key, w)) = hit {
                    st.weights = face_arkit::scaled(w, st.intensity);
                    st.last_preset = Some(key.to_string());
                    out = Some(face_arkit::to_facial_pose(&st.weights));
                }

                ui.add_space(space::SM);
                Section::new((id, "channels"), &i18n.t("face_channels"))
                    .icon(Icon::Tune)
                    .default_open(false)
                    .show(ui, |ui| {
                        let mut changed = false;
                        for (gkey, chans) in face_arkit::groups() {
                            ui.add_space(space::XS);
                            ui.label(theme::overline(i18n.t(gkey)));
                            for ch in chans {
                                let mut v = st.weights.get(ch).copied().unwrap_or(0.0);
                                changed |= ui_kit::prop_slider(ui, ch, &mut v, 0.0..=1.0).changed();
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
                    });
            },
        );
    if neutral {
        st.weights.clear();
        st.last_preset = None;
        out = Some(FacialPose::default());
    }
    out
}
