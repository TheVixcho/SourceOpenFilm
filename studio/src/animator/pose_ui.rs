//! Animator "Body & Pose" tab: pose tools, base clip, the body-part grid, the
//! selected part's joints and the character-space bone inspector.

use super::widgets::{bone_row, drag3_row, part_grid, plabel, slider_row};
use super::*;
use crate::theme::{size, space};
use crate::ui_kit::{self, Btn, BtnSize, Tone};

pub(super) fn draw_pose_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
    vp_anims: &[(String, f32)],
    saved_anims: &[SavedAnimEntry],
) -> AnimatorAction {
    if bones.is_empty() {
        ui_kit::empty_state(ui, Icon::AccessibilityNew, &i18n.t("an_no_model_title"), &i18n.t("an_empty_model"));
        return AnimatorAction::None;
    }

    // Pose tools: copy / paste / mirror / undo / reset, and the base clip.
    let tools_title = i18n.t("an_sec_pose_tools");
    ui_kit::Section::new("an_pose_tools", &tools_title).icon(Icon::Tune).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
            let has_clip = !st.pose_clipboard.is_empty() || st.facial_clipboard.is_some();
            if ui
                .add(Btn::ghost(i18n.t("an_copy_pose")).icon(Icon::ContentCopy).size(BtnSize::Sm))
                .clicked()
            {
                st.copy_current_pose();
                st.set_banner(i18n.t("an_pose_copied"), false);
            }
            if ui
                .add_enabled(has_clip, Btn::ghost(i18n.t("an_paste_pose")).icon(Icon::Download).size(BtnSize::Sm))
                .clicked()
            {
                st.paste_pose(false, bones, bone_basis);
            }
            if ui
                .add_enabled(has_clip, Btn::ghost(i18n.t("an_paste_mirror")).icon(Icon::SwapHoriz).size(BtnSize::Sm))
                .clicked()
            {
                st.paste_pose(true, bones, bone_basis);
            }
            if ui
                .add(Btn::ghost(i18n.t("an_mirror_pose")).icon(Icon::SwapHoriz).size(BtnSize::Sm))
                .clicked()
            {
                st.mirror_full_pose_at_current_frame(bones, bone_basis);
            }
            if ui
                .add_enabled(!st.undo_stack.is_empty(), Btn::ghost(i18n.t("an_undo")).icon(Icon::Undo).size(BtnSize::Sm))
                .clicked()
            {
                st.undo();
            }
            if ui
                .add(Btn::ghost(i18n.t("an_reset_all_pose")).icon(Icon::RestartAlt).size(BtnSize::Sm))
                .clicked()
            {
                st.push_undo();
                st.bone_keyframes.clear();
                st.facial_keyframes.clear();
            }
        });
        ui.add_space(space::XS);
        draw_base_clip_row(ui, st, i18n, vp_anims, saved_anims);
    });

    // "Pick a body part" grid (same idea as the Face Editor): selecting a
    // card (or clicking a 3D joint) reveals only that part's joints below.
    let part_title = i18n.t("an_sec_body_part");
    ui_kit::Section::new("an_body_parts", &part_title).icon(Icon::AccessibilityNew).show(ui, |ui| {
        ui_kit::hint(ui, i18n.t("an_pick_body_hint"));
        ui.add_space(space::XS);
        let parts = AnimatorBoneGroup::PARTS;
        let items: Vec<(String, Color32, bool)> = parts
            .iter()
            .map(|p| (i18n.t(p.title_key()), p.color(), st.active_body_part == Some(*p)))
            .collect();
        if let Some(i) = part_grid(ui, &items, 2) {
            let part = parts[i];
            st.active_body_part = if st.active_body_part == Some(part) { None } else { Some(part) };
        }

        // Joints of the selected body part.
        let Some(part) = st.active_body_part else {
            return;
        };
        ui.add_space(space::SM);
        super::widgets::part_header(ui, part.color(), &i18n.t(part.title_key()), |_| {});
        ui_kit::hint(ui, i18n.t(part.hint_key()));
        ui.add_space(space::XS);
        ui_kit::search_field(ui, &mut st.bone_search, &plabel(i18n, "ed_bone_search"));
        ui.add_space(space::XS);

        let q = st.bone_search.trim().to_lowercase();
        let keyed_tip = i18n.t("an_bone_keyed_tip");
        let mut any = false;
        for bone in bones {
            if !matches_animator_bone_group(bone, part) {
                continue;
            }
            if !q.is_empty() && !bone.to_lowercase().contains(&q) {
                continue;
            }
            any = true;
            let has_kfs = st.bone_keyframes.get(bone).map(|m| !m.is_empty()).unwrap_or(false);
            let is_sel = st.selected_bone.as_deref() == Some(bone.as_str());
            if bone_row(ui, bone, is_sel, has_kfs, &keyed_tip) {
                st.selected_bone = Some(bone.clone());
            }
        }
        if !any {
            ui_kit::hint(ui, i18n.t("an_grp_no_bones"));
        }
    });

    // Selected bone inspector (character-space calibrated).
    let bone_title = i18n.t("an_sec_selected_bone");
    ui_kit::Section::new("an_selected_bone", &bone_title).icon(Icon::Skeleton).show(ui, |ui| {
        draw_selected_bone_inspector(ui, st, i18n, bones, bone_basis);
    });

    AnimatorAction::None
}

/// Optional base reference animation: rest pose, program animations (loaded as
/// editable keys) or one of the model's own clips.
fn draw_base_clip_row(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    vp_anims: &[(String, f32)],
    saved_anims: &[SavedAnimEntry],
) {
    let base_lbl = st
        .base_anim
        .as_deref()
        .map(|n| n.rsplit('/').next().unwrap_or(n).to_string())
        .unwrap_or_else(|| i18n.t("an_rest_pose"));
    ui_kit::prop_combo(ui, "an_base_anim_combo", &plabel(i18n, "an_base_anim"), base_lbl, |ui| {
        if ui.selectable_label(st.base_anim.is_none(), i18n.t("an_rest_pose")).clicked() {
            st.base_anim = None;
        }
        // Program animations (bundled dances & moves): loaded as editable keys.
        let builtins: Vec<&SavedAnimEntry> = saved_anims.iter().filter(|e| e.is_builtin).collect();
        if !builtins.is_empty() {
            ui.separator();
            ui.label(theme::overline(i18n.t("an_base_program")));
            for e in builtins {
                let short = e.anim.name.trim_start_matches("Default:").trim().to_string();
                if ui
                    .add(Btn::ghost(short.clone()).icon(Icon::MusicNote).size(BtnSize::Sm).fill_width())
                    .on_hover_text(format!("{}\n\n{}", e.anim.description, i18n.t("an_base_program_tip")))
                    .clicked()
                {
                    st.load_custom_animation(&e.anim);
                    st.anim_name = crate::animator::sanitize_anim_stem(&format!("my_{short}"));
                    st.set_banner(i18n.tf("an_base_program_loaded", "name", &short), false);
                }
            }
            ui.separator();
            ui.label(theme::overline(i18n.t("an_base_model")));
        }
        for (name, _) in vp_anims.iter().filter(|(n, _)| !n.starts_with("custom/")).take(200) {
            let short = name.rsplit('/').next().unwrap_or(name);
            if ui
                .selectable_label(st.base_anim.as_deref() == Some(name.as_str()), short)
                .clicked()
            {
                st.base_anim = Some(name.clone());
            }
        }
    });
}

pub(super) fn draw_selected_bone_inspector(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
) {
    let Some(bone) = st.selected_bone.clone() else {
        ui_kit::hint(ui, i18n.t("an_pick_bone_hint"));
        return;
    };

    let cur_frame = st.current_frame.round() as i32;
    let (mut c_rot, mut c_pos) = st.eval_bone_char(&bone, bone_basis);
    let kf_count = st.bone_keyframes.get(&bone).map(|m| m.len()).unwrap_or(0);
    let has_key_here = st
        .bone_keyframes
        .get(&bone)
        .map(|m| m.contains_key(&cur_frame))
        .unwrap_or(false);

    ui.horizontal(|ui| {
        ui.add(icons::image(ui.ctx(), Icon::Skeleton, size::ICON, theme::ACCENT()));
        ui.add(egui::Label::new(theme::strong(&bone)).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui_kit::badge(ui, &kf_count.to_string(), Tone::Neutral)
                .on_hover_text(i18n.tf("ed_bone_keys_count", "count", kf_count));
            if has_key_here {
                ui_kit::badge(ui, &i18n.t("an_key_here"), Tone::Warning);
            }
        });
    });

    let mut changed = false;
    let mut drag_started = false;
    for (lbl_key, idx) in [
        ("ed_bone_rot_tilt", 0usize),
        ("ed_bone_rot_turn", 1),
        ("ed_bone_rot_roll", 2),
    ] {
        let r = slider_row(ui, &i18n.t(lbl_key), &mut c_rot[idx], -180.0..=180.0, 1, "°");
        drag_started |= r.drag_started();
        changed |= r.changed();
    }
    let (ds, ch) = drag3_row(
        ui,
        &i18n.t("ed_bone_pos"),
        &mut c_pos,
        [i18n.t("an_pos_lr"), i18n.t("an_pos_ud"), i18n.t("an_pos_fwd")],
        None,
        0.004,
    );
    drag_started |= ds;
    changed |= ch;

    if drag_started {
        st.push_undo();
    }
    if changed {
        st.set_bone_char(&bone, c_rot, c_pos, bone_basis);
    }

    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
        if ui
            .add(
                Btn::accent(i18n.t("an_key_add"))
                    .icon(Icon::Key)
                    .size(BtnSize::Sm)
                    .tooltip(i18n.t("an_key_add_tip")),
            )
            .clicked()
        {
            st.push_undo();
            let (qw, qp) = basis_for(bone_basis, &bone);
            let local = char_delta_to_bone_local(qw, qp, c_rot, c_pos);
            st.bone_keyframes
                .entry(bone.clone())
                .or_default()
                .insert(cur_frame, local);
        }
        if ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("an_key_del_tip")).clicked() {
            st.push_undo();
            if let Some(tr) = st.bone_keyframes.get_mut(&bone) {
                tr.remove(&cur_frame);
            }
        }
        if mirror_bone_name(&bone).is_some()
            && ui
                .add(Btn::ghost(i18n.t("an_mirror_bone")).icon(Icon::SwapHoriz).size(BtnSize::Sm))
                .clicked()
        {
            if let Some(other) = st.mirror_selected_bone(bones, bone_basis) {
                st.set_banner(i18n.tf("an_msg_mirrored", "bone", other), false);
            }
        }
        if ui
            .add(Btn::ghost(i18n.t("ed_btn_reset_bone")).icon(Icon::RestartAlt).size(BtnSize::Sm))
            .clicked()
        {
            st.push_undo();
            st.bone_keyframes
                .entry(bone.clone())
                .or_default()
                .insert(cur_frame, BonePoseDelta::default());
        }
    });
}
