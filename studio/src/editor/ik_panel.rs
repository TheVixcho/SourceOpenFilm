//! "IK Rig" section of the Editor Bones tool: per-limb live IK for the active
//! channel (arms and legs). Each limb's key stores where the hand / ankle goes,
//! where the elbow / knee points and the FK↔IK blend; keys interpolate over the
//! timeline. "Pin here" keys the limb at the current frame from its current
//! pose, so a pinned foot stays planted while the body animation moves.

use super::*;
use crate::viewport3d::ik::{default_pole, eval_ik, IkKey};
use crate::viewport3d::LimbPose;
use glam::Vec3;

/// Readable label for a limb id (`arm_L`, `front_leg_R`, ...).
fn limb_label(id: &str, i18n: &I18n) -> String {
    let (base, side) = id.rsplit_once('_').unwrap_or((id, ""));
    let part = match base {
        "arm" => i18n.t("ik_arm"),
        "leg" => i18n.t("ik_leg"),
        "front_leg" => i18n.t("ik_front_leg"),
        "back_leg" => i18n.t("ik_back_leg"),
        other => other.to_string(),
    };
    let side = match side {
        "L" => i18n.t("ik_left"),
        "R" => i18n.t("ik_right"),
        s => s.to_string(),
    };
    format!("{part} {side}")
}

fn key_from_pose(p: &LimbPose) -> IkKey {
    let (a, b, c) = (Vec3::from(p.upper), Vec3::from(p.lower), Vec3::from(p.end));
    IkKey { target: p.end, pole: default_pole(a, b, c).to_array(), blend: 1.0 }
}

/// Key `limb` at `frame` with the limb's current pose.
pub(super) fn pin_limb_here(ed: &mut EditorState, pose: &LimbPose, frame: i32) {
    let Some(ch) = ed.channels.get_mut(ed.active_channel) else {
        return;
    };
    ch.ik_keys.entry(pose.id.clone()).or_default().insert(frame, key_from_pose(pose));
}

fn vec3_edit(ui: &mut egui::Ui, label: &str, v: &mut [f32; 3]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).color(theme::TEXT_MUTED()));
        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
            changed |= ui
                .add(egui::DragValue::new(&mut v[i]).prefix(format!("{axis} ")).speed(0.005).max_decimals(3))
                .changed();
        }
    });
    changed
}

pub(super) fn draw_ik_panel(ui: &mut egui::Ui, ed: &mut EditorState, limbs: &[LimbPose], i18n: &I18n) {
    let ctx = ui.ctx().clone();
    let frame = ed.current_frame.round() as i32;
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(icons::image(&ctx, Icon::Skeleton, 16.0, theme::ACCENT_AMBER()));
            ui.strong(egui::RichText::new(i18n.t("ik_heading")).color(theme::ACCENT_AMBER()));
        });
        ui.label(egui::RichText::new(i18n.t("ik_help")).small().color(theme::TEXT_MUTED()));
        if limbs.is_empty() {
            ui.label(egui::RichText::new(i18n.t("ik_no_limbs")).color(theme::TEXT_MUTED()));
            return;
        }
        let feet: Vec<&LimbPose> = limbs.iter().filter(|l| l.id.contains("leg")).collect();
        if !feet.is_empty()
            && ui
                .add(icons::primary_button(&ctx, Icon::Key, &i18n.t("ik_pin_feet")))
                .on_hover_text(i18n.t("ik_pin_feet_tip"))
                .clicked()
        {
            for p in feet {
                pin_limb_here(ed, p, frame);
            }
        }
        ui.add_space(4.0);

        for pose in limbs {
            let track = ed.channels.get(ed.active_channel).and_then(|c| c.ik_keys.get(&pose.id)).cloned();
            let current = track.as_ref().and_then(|t| eval_ik(t, ed.current_frame));
            let keyed_here = track.as_ref().map(|t| t.contains_key(&frame)).unwrap_or(false);
            let n_keys = track.as_ref().map(|t| t.len()).unwrap_or(0);
            let selected = ed.ik_selected.as_deref() == Some(pose.id.as_str());

            ui.horizontal(|ui| {
                let mut on = current.map(|k| k.blend > 0.001).unwrap_or(false);
                if ui.checkbox(&mut on, "").on_hover_text(i18n.t("ik_toggle_tip")).changed() {
                    if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                        let tr = ch.ik_keys.entry(pose.id.clone()).or_default();
                        let mut k = current.unwrap_or_else(|| key_from_pose(pose));
                        k.blend = if on { 1.0 } else { 0.0 };
                        tr.insert(frame, k);
                    }
                }
                if keyed_here {
                    ui.add(icons::image(&ctx, Icon::Key, 13.0, theme::ACCENT_AMBER()))
                        .on_hover_text(i18n.t("ik_keyed_here"));
                }
                if ui.selectable_label(selected, limb_label(&pose.id, i18n)).clicked() {
                    ed.ik_selected = if selected { None } else { Some(pose.id.clone()) };
                }
                ui.label(egui::RichText::new(format!("({n_keys})")).small().color(theme::TEXT_MUTED()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(keyed_here, icons::icon_button(&ctx, Icon::Delete, 14.0, theme::TEXT_MUTED()))
                        .on_hover_text(i18n.t("ik_delete_key"))
                        .clicked()
                    {
                        if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                            if let Some(tr) = ch.ik_keys.get_mut(&pose.id) {
                                tr.remove(&frame);
                                if tr.is_empty() {
                                    ch.ik_keys.remove(&pose.id);
                                }
                            }
                        }
                    }
                    if ui
                        .add(icons::button(&ctx, Icon::MyLocation, &i18n.t("ik_pin_here")))
                        .on_hover_text(i18n.t("ik_pin_here_tip"))
                        .clicked()
                    {
                        pin_limb_here(ed, pose, frame);
                    }
                });
            });

            if selected {
                let mut k = current.unwrap_or_else(|| key_from_pose(pose));
                let mut changed = false;
                ui.indent(("ik_detail", &pose.id), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(i18n.t("ik_blend")).color(theme::TEXT_MUTED()));
                        changed |= ui.add(egui::Slider::new(&mut k.blend, 0.0..=1.0).text("FK ↔ IK")).changed();
                    });
                    changed |= vec3_edit(ui, &i18n.t("ik_target"), &mut k.target);
                    changed |= vec3_edit(ui, &i18n.t("ik_pole"), &mut k.pole);
                });
                if changed {
                    if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                        ch.ik_keys.entry(pose.id.clone()).or_default().insert(frame, k);
                    }
                }
            }
        }
    });
}

impl EditorState {
    /// True when `limb` of the active channel has IK switched on at the current frame.
    pub fn ik_active_at(&self, limb: &str) -> bool {
        self.channels
            .get(self.active_channel)
            .and_then(|c| c.ik_keys.get(limb))
            .and_then(|t| eval_ik(t, self.current_frame))
            .map(|k| k.blend > 0.001)
            .unwrap_or(false)
    }

    /// Move `limb`'s IK target by `world_delta` (metres, world space), keying the
    /// current frame. The delta is brought into the active model's space.
    pub fn move_ik_target(&mut self, limb: &str, world_delta: Vec3, pose: Option<&LimbPose>) {
        let rot = glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            self.char_rot_deg[0].to_radians(),
            self.char_rot_deg[1].to_radians(),
            self.char_rot_deg[2].to_radians(),
        );
        let local = rot.inverse() * world_delta / self.char_scale.max(0.02);
        let frame = self.current_frame.round() as i32;
        let cur_frame = self.current_frame;
        let Some(ch) = self.channels.get_mut(self.active_channel) else {
            return;
        };
        let track = ch.ik_keys.entry(limb.to_string()).or_default();
        let mut k = match (eval_ik(track, cur_frame), pose) {
            (Some(k), _) => k,
            (None, Some(p)) => key_from_pose(p),
            (None, None) => return,
        };
        k.target = (Vec3::from(k.target) + local).to_array();
        track.insert(frame, k);
    }
}
