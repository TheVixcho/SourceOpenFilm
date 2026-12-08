//! Editor → Bones: IK rig, face rig, bone list (filter chips + search) and the
//! selected bone's pose for the current frame.

use super::*;
use crate::ui_kit::{Btn, Section};

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    bones: &[String],
    limb_poses: &[crate::viewport3d::LimbPose],
) {
    crate::editor::ik_panel::draw_ik_panel(ui, ed, limb_poses, i18n);
    ui.add_space(space::SM);
    if let Some(p) = crate::face_presets_ui::draw_face_rig(ui, &mut ed.face_rig, i18n) {
        let f = ed.current_frame.round() as i32;
        ed.facial_keyframes.insert(f, p);
    }
    ui.add_space(space::SM);
    bone_list_section(ui, ed, i18n, bones);
    if let Some(bone) = ed.selected_bone.clone() {
        bone_pose_section(ui, ed, i18n, &bone);
    }
}

fn bone_list_section(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, bones: &[String]) {
    Section::new("ed_bones_list", &i18n.t("pnl_bones"))
        .icon(Icon::Skeleton)
        .subtitle(bones.len().to_string())
        .show(ui, |ui| {
            ui_kit::hint(ui, i18n.t("pnl_bone_help"));
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
                for (g, key) in [
                    (BoneGroupFilter::All, "ed_bone_group_all"),
                    (BoneGroupFilter::Head, "ed_bone_group_head"),
                    (BoneGroupFilter::Torso, "ed_bone_group_torso"),
                    (BoneGroupFilter::ArmL, "ed_bone_group_arm_l"),
                    (BoneGroupFilter::ArmR, "ed_bone_group_arm_r"),
                    (BoneGroupFilter::Legs, "ed_bone_group_legs"),
                ] {
                    ui_kit::chip_value(ui, &mut ed.bone_group, g, &i18n.t(key));
                }
            });
            ui.add_space(space::XS);
            ui_kit::search_field(ui, &mut ed.bone_search, &i18n.t("pnl_bone_search"));
            ui.add_space(space::XS);

            let bq = ed.bone_search.to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("ed_bone_list_scroll")
                .max_height(size::THUMB * 2.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut any = false;
                    for bone in bones {
                        if !crate::editor::left_panel::matches_bone_group(bone, ed.bone_group) {
                            continue;
                        }
                        if !bq.is_empty() && !bone.to_lowercase().contains(&bq) {
                            continue;
                        }
                        any = true;
                        let keyed = ed.bone_keyframes.get(bone).map(|m| !m.is_empty()).unwrap_or(false);
                        let is_sel = ed.selected_bone.as_deref() == Some(bone.as_str());
                        let r = ui_kit::list_row_h(ui, ("ed_bone_row", bone), is_sel, size::CONTROL_SM, |ui, _| {
                            row_text(ui, bone, None, is_sel, false, row_actions_w(1));
                            if keyed {
                                key_marker(ui, &i18n.t("pnl_bone_keyed"));
                            }
                        });
                        if r.clicked() {
                            ed.selected_bone = Some(bone.clone());
                        }
                    }
                    if !any {
                        ui_kit::hint(ui, i18n.t("pnl_bone_none"));
                    }
                });
        });
}

fn bone_pose_section(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, bone: &str) {
    let cur_frame = ed.current_frame.round() as i32;
    let mut delta = ed
        .bone_keyframes
        .get(bone)
        .map(|tr| eval_bone_delta(tr, ed.current_frame))
        .unwrap_or_default();
    let kf_count = ed.bone_keyframes.get(bone).map(|m| m.len()).unwrap_or(0);
    Section::new("ed_bone_pose", bone)
        .icon(Icon::AccessibilityNew)
        .subtitle(i18n.tf("pnl_bone_keys", "count", kf_count))
        .show(ui, |ui| {
            let mut changed = false;
            for (axis, key) in [(0, "pnl_bone_tilt"), (1, "pnl_bone_turn"), (2, "pnl_bone_roll")] {
                let s = egui::Slider::new(&mut delta.rot_deg[axis], -180.0..=180.0).suffix("°");
                changed |= slider_row(ui, &i18n.t(key), s).changed();
            }
            changed |= ui_kit::prop_vec3(ui, &i18n.t("pnl_bone_offset"), &mut delta.pos_offset, 0.01);
            if changed {
                if ed.bone_limits {
                    delta = crate::editor::bone_pose::limit_delta(bone, delta);
                }
                ed.bone_keyframes.entry(bone.to_string()).or_default().insert(cur_frame, delta);
            }
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                if ui.add(sm(Btn::accent(i18n.t("pnl_add_key")).icon(Icon::Key))).clicked() {
                    ed.bone_keyframes.entry(bone.to_string()).or_default().insert(cur_frame, delta);
                }
                if ui.add(sm(Btn::ghost(i18n.t("pnl_delete_key")).icon(Icon::Delete))).clicked() {
                    if let Some(tr) = ed.bone_keyframes.get_mut(bone) {
                        tr.remove(&cur_frame);
                    }
                }
                if ui.add(sm(Btn::ghost(i18n.t("ed_btn_reset_bone")).icon(Icon::RestartAlt))).clicked() {
                    ed.bone_keyframes
                        .entry(bone.to_string())
                        .or_default()
                        .insert(cur_frame, BonePoseDelta::default());
                }
            });
        });
}
