//! "IK Rig" section of the Editor Bones tool: per-limb live IK for the active
//! channel (arms and legs). Each limb's key stores where the hand / ankle goes,
//! where the elbow / knee points and the FK / IK blend; keys interpolate over the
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

pub(super) fn draw_ik_panel(ui: &mut egui::Ui, ed: &mut EditorState, limbs: &[LimbPose], i18n: &I18n) {
    use crate::theme::{size, space};
    use crate::ui_kit::{self, Btn, Section};
    let frame = ed.current_frame.round() as i32;
    Section::new("ed_ik_rig", &i18n.t("ik_heading")).icon(Icon::Skeleton).show(ui, |ui| {
        ui_kit::hint(ui, i18n.t("ik_help"));
        if limbs.is_empty() {
            ui_kit::callout(ui, ui_kit::Tone::Neutral, Icon::Info, i18n.t("ik_no_limbs"));
            return;
        }
        let feet: Vec<&LimbPose> = limbs.iter().filter(|l| l.id.contains("leg")).collect();
        if !feet.is_empty() {
            ui.add_space(space::XS);
            let b = Btn::secondary(i18n.t("ik_pin_feet"))
                .icon(Icon::Key)
                .fill_width()
                .tooltip(i18n.t("ik_pin_feet_tip"));
            if ui.add(b).clicked() {
                for p in feet {
                    pin_limb_here(ed, p, frame);
                }
            }
        }
        ui.add_space(space::XS);

        for pose in limbs {
            let track = ed.channels.get(ed.active_channel).and_then(|c| c.ik_keys.get(&pose.id)).cloned();
            let current = track.as_ref().and_then(|t| eval_ik(t, ed.current_frame));
            let keyed_here = track.as_ref().map(|t| t.contains_key(&frame)).unwrap_or(false);
            let n_keys = track.as_ref().map(|t| t.len()).unwrap_or(0);
            let selected = ed.ik_selected.as_deref() == Some(pose.id.as_str());
            let mut on = current.map(|k| k.blend > 0.001).unwrap_or(false);
            let (mut toggled, mut pin, mut del) = (false, false, false);
            let label = limb_label(&pose.id, i18n);
            let meta = i18n.tf("pnl_ik_keys", "count", n_keys);

            let row = ui_kit::list_row(ui, ("ik_limb_row", &pose.id), selected, |ui, hovered| {
                toggled = ui_kit::toggle(ui, &mut on).on_hover_text(i18n.t("ik_toggle_tip")).changed();
                if keyed_here {
                    ui.add(icons::image(ui.ctx(), Icon::Key, size::ICON, theme::KEYFRAME()))
                        .on_hover_text(i18n.t("ik_keyed_here"));
                }
                let reserve = 2.0 * (size::CONTROL_SM + space::SM);
                let w = (ui.available_width() - reserve).max(size::CONTROL);
                ui.allocate_ui_with_layout(
                    egui::vec2(w, size::CONTROL_SM),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(theme::strong(label)).truncate().selectable(false));
                        ui.add(egui::Label::new(theme::caption(meta)).selectable(false));
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if hovered || keyed_here {
                        let b = Btn::icon_only(ui_kit::Variant::Ghost, Icon::Delete)
                            .size(ui_kit::BtnSize::Sm)
                            .tooltip(i18n.t("ik_delete_key"));
                        if ui.add_enabled(keyed_here, b).clicked() {
                            del = true;
                        }
                    }
                    if hovered {
                        let tip = format!("{}\n{}", i18n.t("ik_pin_here"), i18n.t("ik_pin_here_tip"));
                        if ui_kit::icon_button_sm(ui, Icon::MyLocation, &tip).clicked() {
                            pin = true;
                        }
                    }
                });
            });
            if row.clicked() {
                ed.ik_selected = if selected { None } else { Some(pose.id.clone()) };
            }
            if toggled {
                if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                    let tr = ch.ik_keys.entry(pose.id.clone()).or_default();
                    let mut k = current.unwrap_or_else(|| key_from_pose(pose));
                    k.blend = if on { 1.0 } else { 0.0 };
                    tr.insert(frame, k);
                }
            }
            if del {
                if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                    if let Some(tr) = ch.ik_keys.get_mut(&pose.id) {
                        tr.remove(&frame);
                        if tr.is_empty() {
                            ch.ik_keys.remove(&pose.id);
                        }
                    }
                }
            }
            if pin {
                pin_limb_here(ed, pose, frame);
            }

            if selected {
                let mut k = current.unwrap_or_else(|| key_from_pose(pose));
                let mut changed = false;
                ui.indent(("ik_detail", &pose.id), |ui| {
                    let s = egui::Slider::new(&mut k.blend, 0.0..=1.0);
                    changed |= ui_kit::property_row(ui, &i18n.t("pnl_ik_blend"), |ui| {
                        ui.spacing_mut().slider_width =
                            (ui.available_width() - size::CONTROL * 2.0).max(size::CONTROL * 2.0);
                        ui.add(s)
                    })
                    .changed();
                    changed |= ui_kit::prop_vec3(ui, &i18n.t("ik_target"), &mut k.target, 0.005);
                    changed |= ui_kit::prop_vec3(ui, &i18n.t("ik_pole"), &mut k.pole, 0.005);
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
