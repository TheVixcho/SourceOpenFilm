//! Animator inspector (left side panel): header with the animation name,
//! character & backdrop section, the Face / Pose / Library tabs, and the Face
//! tab itself (expression presets, face-part controls, head & neck,
//! calibration, facial bones). Pose and Library live in `pose_ui` / `library_ui`.

use super::library_ui::draw_library_subtab;
use super::pose_ui::{draw_pose_subtab, draw_selected_bone_inspector};
use super::widgets::{bone_row, lr_row, part_grid, part_header, plabel, slider_row, slider_row_ds};
use super::*;
use crate::theme::{size, space};
use crate::ui_kit::{self, Btn, BtnSize, Tab, Tone};

#[allow(clippy::too_many_arguments)]
pub fn draw_animator_left_panel(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    local_glbs: &[PathBuf],
    vp_anims: &[(String, f32)],
    bones: &[String],
    bone_basis: &BoneBasisMap,
    face_cal: Option<FaceCalibration>,
    alt_bodygroups: usize,
    saved_anims: &[SavedAnimEntry],
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    // Header: editable animation name, New, Save (the page's main action).
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            if ui
                .add(
                    Btn::primary(i18n.t("an_btn_save_short"))
                        .icon(Icon::Save)
                        .size(BtnSize::Sm)
                        .tooltip(i18n.t("an_btn_save")),
                )
                .clicked()
            {
                action = AnimatorAction::SaveCurrent;
            }
            if ui_kit::icon_button_sm(ui, Icon::Add, &i18n.t("an_btn_new_tip")).clicked() {
                st.new_blank();
            }
            ui.add_sized(
                [ui.available_width(), size::CONTROL_SM],
                egui::TextEdit::singleline(&mut st.anim_name)
                    .font(theme::font_strong())
                    .hint_text(i18n.t("an_ws_untitled"))
                    .vertical_align(egui::Align::Center),
            )
            .on_hover_text(plabel(i18n, "an_name_label"));
        });
    });

    if let Some((ref msg, is_err)) = st.status_banner {
        ui.add_space(space::XS);
        if is_err {
            ui_kit::callout(ui, Tone::Danger, Icon::Error, msg.clone());
        } else {
            ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, msg.clone());
        }
    }
    ui.add_space(space::XS);

    // Character & backdrop.
    let setup_title = i18n.t("an_sec_setup");
    ui_kit::Section::new("an_setup", &setup_title).icon(Icon::Person).show(ui, |ui| {
        let a = draw_setup_section(ui, st, i18n, local_glbs);
        if !matches!(a, AnimatorAction::None) {
            action = a;
        }
    });
    ui.add_space(space::SM);

    // Face | Body & Pose | Saved & Share
    let tabs: Vec<Tab<AnimatorSubTab>> = vec![
        Tab::new(AnimatorSubTab::Facial, Icon::Face, i18n.t("an_tab_facial")),
        Tab::new(AnimatorSubTab::Pose, Icon::AccessibilityNew, i18n.t("an_tab_pose")),
        Tab::new(
            AnimatorSubTab::Library,
            Icon::Layers,
            format!("{} ({})", i18n.t("an_tab_library"), saved_anims.len()),
        ),
    ];
    if let Some(tab) = ui_kit::tab_bar(ui, "animator_sub_tabs", st.sub_tab, &tabs) {
        let was_facial = st.sub_tab == AnimatorSubTab::Facial;
        st.sub_tab = tab;
        if tab == AnimatorSubTab::Facial {
            st.category = CustomAnimCategory::Facial;
            st.show_face_pins = true;
            if !was_facial && st.model_glb.is_some() {
                action = AnimatorAction::FocusFace;
            }
        }
    }
    ui.add_space(space::XS);

    egui::ScrollArea::vertical()
        .id_salt("animator_left_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let a = match st.sub_tab {
                AnimatorSubTab::Facial => draw_facial_subtab(ui, st, i18n, bones, bone_basis, face_cal, alt_bodygroups),
                AnimatorSubTab::Pose => draw_pose_subtab(ui, st, i18n, bones, bone_basis, vp_anims, saved_anims),
                AnimatorSubTab::Library => draw_library_subtab(ui, st, i18n, saved_anims),
            };
            if !matches!(a, AnimatorAction::None) {
                action = a;
            }
        });

    action
}

/// Character picker and backdrop (none / colour / image, with image options).
fn draw_setup_section(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    local_glbs: &[PathBuf],
) -> AnimatorAction {
    let mut action = AnimatorAction::None;
    let cur_lbl = st
        .model_glb
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| i18n.t("an_pick_model"));
    ui_kit::prop_combo(ui, "an_glb_combo", &plabel(i18n, "ed_character"), cur_lbl, |ui| {
        for g in local_glbs {
            let nm = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if ui.selectable_label(st.model_glb.as_ref() == Some(g), nm).clicked() {
                st.model_glb = Some(g.clone());
                st.selected_bone = None;
                st.face_cal_offset = FaceCalOffset::default();
                action = AnimatorAction::LoadModel(g.clone());
            }
        }
    });

    // Backdrop: the Animator only ever shows a clean backdrop behind the
    // character (no 3D set, no VFX). Pick a flat colour, an image, or nothing.
    let kinds = [
        Tab::new(BackgroundKind::None, Icon::VisibilityOff, i18n.t("an_bg_none")),
        Tab::new(BackgroundKind::SolidColor, Icon::Palette, i18n.t("an_bg_color")),
        Tab::new(BackgroundKind::Image, Icon::Image, i18n.t("an_bg_image")),
    ];
    let picked = ui_kit::property_row(ui, &plabel(i18n, "an_bg_label"), |ui| {
        ui_kit::segmented(ui, st.bg_kind, &kinds)
    });
    match picked {
        Some(BackgroundKind::Image) if st.bg_image.is_none() => action = AnimatorAction::PickBackdropImage,
        Some(k) => st.bg_kind = k,
        None => {}
    }
    match st.bg_kind {
        BackgroundKind::SolidColor => {
            ui_kit::prop_color(ui, &i18n.t("an_bg_color"), &mut st.bg_color);
        }
        BackgroundKind::Image => {
            // Wrap the whole view (skybox) or stand as a flat photo panel
            // behind the character that you can size and push back.
            ui_kit::property_row(ui, &i18n.t("an_bg_image"), |ui| {
                let name = st
                    .bg_image
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| i18n.t("an_bg_pick_image"));
                if ui
                    .add(
                        Btn::secondary(name)
                            .icon(Icon::FolderOpen)
                            .size(BtnSize::Sm)
                            .fill_width()
                            .tooltip(i18n.t("an_bg_pick_image")),
                    )
                    .clicked()
                {
                    action = AnimatorAction::PickBackdropImage;
                }
            });
            let fits = [
                Tab::new(true, Icon::Fullscreen, i18n.t("an_bg_cover")),
                Tab::new(false, Icon::AspectRatio, i18n.t("an_bg_panel")),
            ];
            let tip = format!("{}\n{}", i18n.t("an_bg_cover_tip"), i18n.t("an_bg_panel_tip"));
            if let Some(v) = ui_kit::property_row(ui, &i18n.t("an_bg_fit"), |ui| {
                ui_kit::segmented(ui, st.bg_image_skybox, &fits)
            }) {
                st.bg_image_skybox = v;
            }
            ui_kit::hint(ui, tip);
            if !st.bg_image_skybox {
                slider_row(ui, &plabel(i18n, "an_bg_panel_size"), &mut st.bg_panel_height, 1.0..=12.0, 1, "");
                slider_row(ui, &plabel(i18n, "an_bg_panel_dist"), &mut st.bg_panel_dist, 1.0..=12.0, 1, "");
                slider_row(ui, &plabel(i18n, "an_bg_panel_up"), &mut st.bg_panel_up, -2.0..=4.0, 1, "");
            }
        }
        BackgroundKind::None => {
            ui_kit::hint(ui, i18n.t("an_bg_none_tip"));
        }
        _ => {}
    }
    action
}

pub(super) fn draw_facial_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
    face_cal: Option<FaceCalibration>,
    alt_bodygroups: usize,
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    // View & tools.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
        if ui
            .add(Btn::secondary(i18n.t("an_focus_face")).icon(Icon::Face).size(BtnSize::Sm))
            .clicked()
        {
            st.show_face_pins = true;
            action = AnimatorAction::FocusFace;
        }
        if ui
            .add(Btn::ghost(i18n.t("an_focus_body")).icon(Icon::AccessibilityNew).size(BtnSize::Sm))
            .clicked()
        {
            action = AnimatorAction::FocusBody;
        }
        if ui
            .add(Btn::ghost(i18n.t("an_btn_reset_face")).icon(Icon::RestartAlt).size(BtnSize::Sm))
            .clicked()
        {
            st.apply_facial_preset("neutral", bones, bone_basis);
        }
    });
    ui.add_space(space::XS);
    ui_kit::prop_toggle(ui, &i18n.t("an_face_mirror"), &mut st.face_mirror);
    ui_kit::prop_toggle(ui, &i18n.t("an_face_pins_toggle"), &mut st.show_face_pins);

    if bones.is_empty() {
        ui_kit::empty_state(ui, Icon::Face, &i18n.t("an_no_model_title"), &i18n.t("an_empty_model"));
        return action;
    }

    // Rig capability + auto-hidden bodygroup info.
    if let Some(cal) = face_cal {
        let mode_key = if cal.has_full_face_bones {
            "an_rig_full_bones"
        } else if cal.has_eye_bones || cal.has_jaw_bone {
            "an_rig_hybrid"
        } else if cal.has_eyeball_mesh {
            "an_rig_gpu_eyeball"
        } else {
            "an_rig_gpu_morph"
        };
        ui.horizontal(|ui| {
            ui_kit::status_dot(ui, Tone::Success);
            ui_kit::hint(ui, i18n.t(mode_key));
        });
    }
    ui.add_space(space::XS);

    // 1-click expression presets + intensity (collapsed by default so the
    // simple "pick a face part" grid is what first-time users see).
    let presets_title = i18n.t("an_facial_presets");
    ui_kit::Section::new("an_presets", &presets_title)
        .icon(Icon::AutoAwesome)
        .default_open(false)
        .show(ui, |ui| {
            ui_kit::property_row(ui, &i18n.t("an_preset_intensity"), |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - size::CONTROL * 2.0).max(size::CONTROL * 2.0);
                ui.add(
                    egui::Slider::new(&mut st.face_preset_intensity, 0.25..=1.50)
                        .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32)),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
                for (id, key) in [
                    ("neutral", "an_expr_neutral"),
                    ("happy", "an_expr_happy"),
                    ("smirk", "an_expr_smirk"),
                    ("angry", "an_expr_angry"),
                    ("surprised", "an_expr_surprised"),
                    ("sad", "an_expr_sad"),
                    ("wink", "an_expr_wink"),
                    ("suspicious", "an_expr_suspicious"),
                    ("talk", "an_expr_talk"),
                ] {
                    if ui.add(Btn::secondary(i18n.t(key)).size(BtnSize::Sm)).clicked() {
                        st.apply_facial_preset(id, bones, bone_basis);
                    }
                }
            });
            ui.add_space(space::XS);
            ui_kit::property_row(ui, &plabel(i18n, "an_visemes_label"), |ui| {
                ui.spacing_mut().item_spacing.x = space::XXS;
                for (id, key) in [
                    ("vis_a", "an_vis_ah"),
                    ("vis_e", "an_vis_ee"),
                    ("vis_o", "an_vis_oh"),
                    ("vis_m", "an_vis_mm"),
                ] {
                    if ui.add(Btn::ghost(i18n.t(key)).size(BtnSize::Sm)).clicked() {
                        st.apply_facial_preset(id, bones, bone_basis);
                    }
                }
            });
            ui.add_space(space::XS);
            // ARKit face rig: deadlockrigs expression / viseme presets + 52 channels.
            if let Some(p) = crate::face_presets_ui::draw_face_rig(ui, &mut st.face_rig, i18n) {
                st.push_undo();
                let f = st.current_frame.round() as i32;
                st.facial_keyframes.insert(f, p);
            }
        });

    // "Pick a face part" grid + the selected part's controls.
    let parts_title = i18n.t("an_facial_controls");
    let mut fp = st.eval_facial();
    let mut fp_changed = false;
    let mut fp_drag_started = false;
    let cur_f = st.current_frame.round() as i32;
    ui_kit::Section::new("an_face_parts", &parts_title).icon(Icon::Face).show(ui, |ui| {
        ui_kit::hint(ui, i18n.t("an_pick_part_hint"));
        ui.add_space(space::XS);
        let items: Vec<(String, Color32, bool)> = FaceCategory::ALL
            .iter()
            .map(|c| (i18n.t(c.title_key()), c.color(), st.active_face_category == Some(*c)))
            .collect();
        if let Some(i) = part_grid(ui, &items, 3) {
            let cat = FaceCategory::ALL[i];
            st.active_face_category = if st.active_face_category == Some(cat) { None } else { Some(cat) };
        }

        let Some(cat) = st.active_face_category else {
            return;
        };
        ui.add_space(space::SM);
        part_header(ui, cat.color(), &i18n.t(cat.title_key()), |ui| {
            if ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("an_key_del_tip")).clicked() {
                st.push_undo();
                st.facial_keyframes.remove(&cur_f);
            }
            if ui
                .add(
                    Btn::ghost(i18n.t("an_key_add"))
                        .icon(Icon::Key)
                        .size(BtnSize::Sm)
                        .tooltip(i18n.t("an_key_add_tip")),
                )
                .clicked()
            {
                st.push_undo();
                st.facial_keyframes.insert(cur_f, fp);
            }
        });
        ui_kit::hint(ui, i18n.t(face_category_hint_key(cat)));
        ui.add_space(space::XS);

        let mut acc = |r: (bool, bool)| {
            fp_drag_started |= r.0;
            fp_changed |= r.1;
        };
        match cat {
            FaceCategory::Mouth => {
                acc(slider_row_ds(ui, &plabel(i18n, "an_sl_smile"), &mut fp.smile, -1.0..=1.0));
                if !st.face_mirror || fp.smile_l.abs() > 0.001 || fp.smile_r.abs() > 0.001 {
                    acc(lr_row(ui, i18n, &plabel(i18n, "an_sl_smile_lr"), &mut fp.smile_l, &mut fp.smile_r, -1.0..=1.0));
                }
                for (k, v, r) in [
                    ("an_sl_pucker", &mut fp.mouth_pucker, -1.0..=1.0),
                    ("an_sl_upper_lip", &mut fp.upper_lip_up, -1.0..=1.0),
                    ("an_sl_lower_lip", &mut fp.lower_lip_dn, -1.0..=1.0),
                    ("an_sl_mouth_shift", &mut fp.mouth_shift, -1.0..=1.0),
                    ("an_sl_sneer", &mut fp.sneer, 0.0..=1.0),
                ] {
                    acc(slider_row_ds(ui, &plabel(i18n, k), v, r));
                }
            }
            FaceCategory::Jaw => {
                for (k, v, r) in [
                    ("an_sl_mouth_open", &mut fp.mouth_open, 0.0..=1.0),
                    ("an_sl_jaw_shift", &mut fp.jaw_shift, -1.0..=1.0),
                ] {
                    acc(slider_row_ds(ui, &plabel(i18n, k), v, r));
                }
            }
            FaceCategory::Brows => {
                acc(slider_row_ds(ui, &plabel(i18n, "an_sl_brow_raise"), &mut fp.brow_raise, -1.0..=1.0));
                if !st.face_mirror || fp.brow_l.abs() > 0.001 || fp.brow_r.abs() > 0.001 {
                    acc(lr_row(ui, i18n, &plabel(i18n, "an_sl_brow_lr"), &mut fp.brow_l, &mut fp.brow_r, -1.0..=1.0));
                }
                for (k, v, r) in [
                    ("an_sl_brow_angry", &mut fp.brow_angry, 0.0..=1.0),
                    ("an_sl_brow_sad", &mut fp.brow_sad, 0.0..=1.0),
                ] {
                    acc(slider_row_ds(ui, &plabel(i18n, k), v, r));
                }
            }
            FaceCategory::Eyes => {
                // Linked Blink slider + independent L/R drag values.
                let mut blink_both = (fp.blink_l + fp.blink_r) * 0.5;
                let (ds, ch) = slider_row_ds(ui, &plabel(i18n, "an_sl_blink"), &mut blink_both, 0.0..=1.0);
                if ch {
                    fp.blink_l = blink_both;
                    fp.blink_r = blink_both;
                }
                acc((ds, ch));
                acc(lr_row(ui, i18n, &plabel(i18n, "an_sl_blink_lr"), &mut fp.blink_l, &mut fp.blink_r, 0.0..=1.0));
                for (k, v, r) in [
                    ("an_sl_eye_wide", &mut fp.eye_wide, 0.0..=1.0),
                    ("an_sl_squint", &mut fp.squint, 0.0..=1.0),
                ] {
                    acc(slider_row_ds(ui, &plabel(i18n, k), v, r));
                }
            }
            FaceCategory::Gaze => {
                for (k, v, r) in [
                    ("an_eye_gaze_x", &mut fp.eye_gaze_x, -1.0..=1.0),
                    ("an_eye_gaze_y", &mut fp.eye_gaze_y, -1.0..=1.0),
                ] {
                    acc(slider_row_ds(ui, &plabel(i18n, k), v, r));
                }
            }
            FaceCategory::Cheeks => {
                acc(slider_row_ds(ui, &plabel(i18n, "an_sl_cheek"), &mut fp.cheek_puff, -1.0..=1.0));
            }
        }
    });

    if fp_drag_started {
        st.push_undo();
    }
    if fp_changed {
        st.set_facial_pose(fp);
    }

    // Character-space calibrated head & neck attitude.
    let head = find_primary_bone(bones, &["head"]);
    let neck = find_primary_bone(bones, &["neck_0", "neck"]);
    if head.is_some() || neck.is_some() {
        let head_title = i18n.t("an_head_ctrl");
        let mut sec = ui_kit::Section::new("an_head_neck", &head_title).icon(Icon::Person);
        if let Some(ref hb) = head {
            sec = sec.subtitle(hb.clone());
        }
        sec.show(ui, |ui| {
            if let Some(ref hb) = head {
                let (mut hr, hpos) = st.eval_bone_char(hb, bone_basis);
                let mut changed = false;
                let mut started = false;
                for (lbl, idx, range) in [
                    ("an_head_nod", 0usize, -60.0..=60.0),
                    ("an_head_turn", 1, -80.0..=80.0),
                    ("an_head_tilt", 2, -50.0..=50.0),
                ] {
                    let r = slider_row(ui, &plabel(i18n, lbl), &mut hr[idx], range, 1, "°");
                    started |= r.drag_started();
                    changed |= r.changed();
                }
                if started {
                    st.push_undo();
                }
                if changed {
                    st.set_bone_char(hb, hr, hpos, bone_basis);
                }
            }
            if let Some(ref nb) = neck {
                let (mut nr, npos) = st.eval_bone_char(nb, bone_basis);
                let (started, changed) = super::widgets::drag3_row(
                    ui,
                    &plabel(i18n, "an_neck_ctrl"),
                    &mut nr,
                    [i18n.t("an_axis_nod"), i18n.t("an_axis_turn"), i18n.t("an_axis_tilt")],
                    Some([-45.0..=45.0, -60.0..=60.0, -40.0..=40.0]),
                    0.5,
                );
                if started {
                    st.push_undo();
                }
                if changed {
                    st.set_bone_char(nb, nr, npos, bone_basis);
                }
            }
        });
    }

    // Landmark calibration (fine-tuning for exotic / custom heroes).
    let cal_title = i18n.t("an_cal_heading");
    ui_kit::Section::new("an_calibration", &cal_title)
        .icon(Icon::Tune)
        .default_open(false)
        .show(ui, |ui| {
            if let Some(cal) = face_cal {
                let eff = cal.with_offset(st.face_cal_offset);
                let text = i18n
                    .t("an_cal_readout")
                    .replace("{eye}", &format!("{:+.3}", eff.eye_y()))
                    .replace("{brow}", &format!("{:+.3}", eff.brow_y))
                    .replace("{mouth}", &format!("{:+.3}", eff.mouth_pos.y))
                    .replace("{w}", &format!("{:.3}", eff.mouth_half_w));
                ui.label(egui::RichText::new(text).font(theme::font_mono_compact()).color(theme::TEXT_MUTED()));
                ui.add_space(space::XS);
            }
            slider_row(ui, &plabel(i18n, "an_cal_eye_y"), &mut st.face_cal_offset.eye_dy, -0.04..=0.04, 3, "");
            slider_row(ui, &plabel(i18n, "an_cal_brow_y"), &mut st.face_cal_offset.brow_dy, -0.04..=0.04, 3, "");
            slider_row(ui, &plabel(i18n, "an_cal_mouth_y"), &mut st.face_cal_offset.mouth_dy, -0.04..=0.04, 3, "");
            slider_row(ui, &plabel(i18n, "an_cal_mouth_w"), &mut st.face_cal_offset.mouth_w_scale, 0.65..=1.45, 2, "");
            if alt_bodygroups > 0 {
                ui_kit::prop_toggle(
                    ui,
                    &i18n.tf("an_show_alt_meshes", "count", alt_bodygroups),
                    &mut st.show_alt_bodygroups,
                );
            }
            if ui
                .add(Btn::ghost(i18n.t("an_cal_reset")).icon(Icon::RestartAlt).size(BtnSize::Sm))
                .clicked()
            {
                st.face_cal_offset = FaceCalOffset::default();
            }
        });

    // Individual facial / head / hair bones + character-space inspector.
    let face_bones: Vec<&String> = bones.iter().filter(|b| is_facial_bone(b)).collect();
    let bones_title = i18n.t("an_facial_bones_list");
    ui_kit::Section::new("an_face_bones", &bones_title)
        .icon(Icon::Skeleton)
        .subtitle(face_bones.len().to_string())
        .default_open(false)
        .show(ui, |ui| {
            draw_selected_bone_inspector(ui, st, i18n, bones, bone_basis);
            ui.add_space(space::XS);
            let keyed_tip = i18n.t("an_bone_keyed_tip");
            for b in face_bones {
                let has_kfs = st.bone_keyframes.get(b).map(|m| !m.is_empty()).unwrap_or(false);
                let is_sel = st.selected_bone.as_deref() == Some(b.as_str());
                if bone_row(ui, b, is_sel, has_kfs, &keyed_tip) {
                    st.selected_bone = Some(b.clone());
                }
            }
        });

    action
}

/// i18n key of the one-line "what this part does" hint shown above its sliders.
fn face_category_hint_key(cat: FaceCategory) -> &'static str {
    match cat {
        FaceCategory::Brows => "an_cat_hint_brows",
        FaceCategory::Eyes => "an_cat_hint_eyes",
        FaceCategory::Gaze => "an_cat_hint_gaze",
        FaceCategory::Cheeks => "an_cat_hint_cheeks",
        FaceCategory::Mouth => "an_cat_hint_mouth",
        FaceCategory::Jaw => "an_cat_hint_jaw",
    }
}

