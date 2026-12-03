//! Animator left inspector UI: 13-pin Facial Expressions & lip-sync visemes,
//! Character-Space Body Pose sliders, Bone inspector, and `.sofanim` Library.

use super::*;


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

    theme::card_frame().show(ui, |ui| {
        // Header: Model selector + quick Save & New buttons
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            ui.add(icons::image(&ctx, Icon::Animation, 16.0, theme::ACCENT_AMBER()));
            ui.strong(egui::RichText::new(i18n.t("an_title")).color(theme::ACCENT_AMBER()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(icons::accent_button(&ctx, Icon::Save, &i18n.t("an_btn_save")))
                    .clicked()
                {
                    action = AnimatorAction::SaveCurrent;
                }
                if ui.add(icons::button(&ctx, Icon::Add, &i18n.t("an_btn_new"))).clicked() {
                    st.new_blank();
                }
            });
        });

        ui.horizontal(|ui| {
            ui.label(i18n.t("ed_character"));
            let cur_lbl = st
                .model_glb
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("...");
            egui::ComboBox::from_id_salt("an_glb_combo")
                .selected_text(cur_lbl)
                .width(190.0)
                .show_ui(ui, |ui| {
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
            ui.separator();
            ui.label(i18n.t("an_name_label"));
            ui.add(egui::TextEdit::singleline(&mut st.anim_name).desired_width(145.0));
        });

        // Backdrop: the Animator only ever shows a clean backdrop behind the
        // character (no 3D set, no VFX). Pick a flat colour or clear it away.
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            ui.add(icons::image(&ctx, Icon::Image, 15.0, theme::TEXT_MUTED()));
            ui.label(i18n.t("an_bg_label"));
            if ui
                .selectable_label(st.bg_kind == BackgroundKind::None, i18n.t("an_bg_none"))
                .on_hover_text(i18n.t("an_bg_none_tip"))
                .clicked()
            {
                st.bg_kind = BackgroundKind::None;
            }
            if ui
                .selectable_label(st.bg_kind == BackgroundKind::SolidColor, i18n.t("an_bg_color"))
                .on_hover_text(i18n.t("an_bg_color_tip"))
                .clicked()
            {
                st.bg_kind = BackgroundKind::SolidColor;
            }
            if ui
                .selectable_label(st.bg_kind == BackgroundKind::Image, i18n.t("an_bg_image"))
                .on_hover_text(i18n.t("an_bg_image_tip"))
                .clicked()
            {
                if st.bg_image.is_none() {
                    action = AnimatorAction::PickBackdropImage;
                } else {
                    st.bg_kind = BackgroundKind::Image;
                }
            }
            if st.bg_kind == BackgroundKind::SolidColor {
                ui.color_edit_button_rgb(&mut st.bg_color);
            }
        });
        // Image backdrop options: wrap the whole view (skybox) or stand as a
        // flat photo panel behind the character that you can size and push back.
        if st.bg_kind == BackgroundKind::Image {
            ui.horizontal_wrapped(|ui| {
                let ctx = ui.ctx().clone();
                if ui.add(icons::button(&ctx, Icon::FolderOpen, &i18n.t("an_bg_pick_image"))).clicked() {
                    action = AnimatorAction::PickBackdropImage;
                }
                let mut skybox = st.bg_image_skybox;
                if ui
                    .selectable_label(skybox, i18n.t("an_bg_cover"))
                    .on_hover_text(i18n.t("an_bg_cover_tip"))
                    .clicked()
                {
                    skybox = true;
                }
                if ui
                    .selectable_label(!skybox, i18n.t("an_bg_panel"))
                    .on_hover_text(i18n.t("an_bg_panel_tip"))
                    .clicked()
                {
                    skybox = false;
                }
                st.bg_image_skybox = skybox;
            });
            if !st.bg_image_skybox {
                ui.horizontal_wrapped(|ui| {
                    ui.label(i18n.t("an_bg_panel_size"));
                    ui.add(egui::Slider::new(&mut st.bg_panel_height, 1.0..=12.0).max_decimals(1));
                    ui.label(i18n.t("an_bg_panel_dist"));
                    ui.add(egui::Slider::new(&mut st.bg_panel_dist, 1.0..=12.0).max_decimals(1));
                    ui.label(i18n.t("an_bg_panel_up"));
                    ui.add(egui::Slider::new(&mut st.bg_panel_up, -2.0..=4.0).max_decimals(1));
                });
            }
        }

        if let Some((ref msg, is_err)) = st.status_banner {
            let col = if is_err {
                theme::ACCENT_AMBER()
            } else {
                theme::ACCENT_GREEN()
            };
            ui.label(egui::RichText::new(msg).small().color(col));
        }

        ui.separator();

        // Sub-tabs: Facial | Body & Pose | Saved & Share
        let tabs: Vec<crate::ui_kit::Tab<AnimatorSubTab>> = [
            (AnimatorSubTab::Facial, Icon::Face, i18n.t("an_tab_facial")),
            (AnimatorSubTab::Pose, Icon::AccessibilityNew, i18n.t("an_tab_pose")),
            (
                AnimatorSubTab::Library,
                Icon::Layers,
                format!("{} ({})", i18n.t("an_tab_library"), saved_anims.len()),
            ),
        ]
        .into_iter()
        .map(|(t, ic, l)| crate::ui_kit::Tab::new(t, ic, l))
        .collect();
        if let Some(tab) = crate::ui_kit::tab_bar(ui, "animator_sub_tabs", st.sub_tab, &tabs) {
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

        ui.separator();

        let body_h = ui.available_height().max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("animator_left_scroll")
            .max_height(body_h)
            .show(ui, |ui| match st.sub_tab {
                AnimatorSubTab::Facial => {
                    let a = draw_facial_subtab(ui, st, i18n, bones, bone_basis, face_cal, alt_bodygroups);
                    if !matches!(a, AnimatorAction::None) {
                        action = a;
                    }
                }
                AnimatorSubTab::Pose => {
                    let a = draw_pose_subtab(ui, st, i18n, bones, bone_basis, vp_anims, saved_anims);
                    if !matches!(a, AnimatorAction::None) {
                        action = a;
                    }
                }
                AnimatorSubTab::Library => {
                    let a = draw_library_subtab(ui, st, i18n, saved_anims);
                    if !matches!(a, AnimatorAction::None) {
                        action = a;
                    }
                }
            });
    });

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

    ui.horizontal_wrapped(|ui| {
        if ui
            .add(theme::primary_button(&i18n.t("an_focus_face")))
            .clicked()
        {
            st.show_face_pins = true;
            action = AnimatorAction::FocusFace;
        }
        if ui.button(i18n.t("an_focus_body")).clicked() {
            action = AnimatorAction::FocusBody;
        }
        if ui.button(i18n.t("an_btn_reset_face")).clicked() {
            st.apply_facial_preset("neutral", bones, bone_basis);
        }
        ui.separator();
        ui.toggle_value(&mut st.face_mirror, i18n.t("an_face_mirror"));
        ui.toggle_value(&mut st.show_face_pins, i18n.t("an_face_pins_toggle"));
    });

    if bones.is_empty() {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(i18n.t("an_empty_model"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return action;
    }

    // Rig capability badge + auto-hidden bodygroup info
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
        ui.label(
            egui::RichText::new(i18n.t(mode_key))
                .small()
                .color(theme::ACCENT_GREEN()),
        );
    }

    // 1-click Natural Facial Expression Presets + Intensity Control (collapsed by
    // default so the simple "pick a face part" grid is what first-time users see).
    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        egui::RichText::new(i18n.t("an_facial_presets"))
            .strong()
            .color(theme::ACCENT_BLUE()),
    )
    .id_salt("an_presets_header")
    .default_open(false)
    .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_preset_intensity")).small());
            ui.add(
                egui::Slider::new(&mut st.face_preset_intensity, 0.25..=1.50)
                    .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32)),
            );
        });
        ui.horizontal_wrapped(|ui| {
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
                if ui.button(i18n.t(key)).clicked() {
                    st.apply_facial_preset(id, bones, bone_basis);
                }
            }
        });
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(i18n.t("an_visemes_label"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            for (id, lbl) in [("vis_a", "Ah"), ("vis_e", "Ee"), ("vis_o", "Oh"), ("vis_m", "Mm")] {
                if ui.button(lbl).clicked() {
                    st.apply_facial_preset(id, bones, bone_basis);
                }
            }
        });
        ui.add_space(4.0);
        // ARKit face rig: deadlockrigs expression / viseme presets + 52 channels.
        if let Some(p) = crate::face_presets_ui::draw_face_rig(ui, &mut st.face_rig, i18n) {
            st.push_undo();
            let f = st.current_frame.round() as i32;
            st.facial_keyframes.insert(f, p);
        }
    });

    // ── "Pick a face part" grid ──────────────────────────────────────────────
    // Each card is one face feature, colored like its 3D pin dots. Clicking a
    // card (or a 3D point on the face) reveals only that part's controls below.
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(i18n.t("an_pick_part_hint"))
            .small()
            .color(theme::TEXT_MUTED()),
    );
    ui.add_space(3.0);
    draw_face_part_grid(ui, st, i18n);

    // ── Selected face part controls ──────────────────────────────────────────
    let mut fp = st.eval_facial();
    let mut fp_changed = false;
    let mut fp_drag_started = false;
    let cur_f = st.current_frame.round() as i32;

    if let Some(cat) = st.active_face_category {
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(egui::RichText::new(i18n.t(cat.title_key())).color(cat.color()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(i18n.t("ed_btn_del_key")).clicked() {
                        st.push_undo();
                        st.facial_keyframes.remove(&cur_f);
                    }
                    if ui.button(i18n.t("ed_btn_add_key")).clicked() {
                        st.push_undo();
                        st.facial_keyframes.insert(cur_f, fp);
                    }
                });
            });
            ui.label(
                egui::RichText::new(i18n.t(face_category_hint_key(cat)))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            ui.add_space(2.0);

            let slider_row = |ui: &mut egui::Ui, label_key: &str, val: &mut f32, range: std::ops::RangeInclusive<f32>| -> (bool, bool) {
                let mut ds = false;
                let mut ch = false;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(i18n.t(label_key)).small());
                    let r = ui.add(egui::Slider::new(val, range).max_decimals(2));
                    ds = r.drag_started();
                    ch = r.changed();
                });
                (ds, ch)
            };

            match cat {
                FaceCategory::Mouth => {
                    {
                        let (ds, ch) = slider_row(ui, "an_sl_smile", &mut fp.smile, -1.0..=1.0);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                    if !st.face_mirror || fp.smile_l.abs() > 0.001 || fp.smile_r.abs() > 0.001 {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("an_sl_smile_lr")).small().color(theme::TEXT_MUTED()));
                            let rl = ui.add(egui::DragValue::new(&mut fp.smile_l).prefix("L ").range(-1.0..=1.0).speed(0.02));
                            let rr = ui.add(egui::DragValue::new(&mut fp.smile_r).prefix("R ").range(-1.0..=1.0).speed(0.02));
                            fp_drag_started |= rl.drag_started() || rr.drag_started();
                            fp_changed |= rl.changed() || rr.changed();
                        });
                    }
                    for (k, v, r) in [
                        ("an_sl_pucker", &mut fp.mouth_pucker, -1.0..=1.0),
                        ("an_sl_upper_lip", &mut fp.upper_lip_up, -1.0..=1.0),
                        ("an_sl_lower_lip", &mut fp.lower_lip_dn, -1.0..=1.0),
                        ("an_sl_mouth_shift", &mut fp.mouth_shift, -1.0..=1.0),
                        ("an_sl_sneer", &mut fp.sneer, 0.0..=1.0),
                    ] {
                        let (ds, ch) = slider_row(ui, k, v, r);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                }
                FaceCategory::Jaw => {
                    for (k, v, r) in [
                        ("an_sl_mouth_open", &mut fp.mouth_open, 0.0..=1.0),
                        ("an_sl_jaw_shift", &mut fp.jaw_shift, -1.0..=1.0),
                    ] {
                        let (ds, ch) = slider_row(ui, k, v, r);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                }
                FaceCategory::Brows => {
                    {
                        let (ds, ch) = slider_row(ui, "an_sl_brow_raise", &mut fp.brow_raise, -1.0..=1.0);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                    if !st.face_mirror || fp.brow_l.abs() > 0.001 || fp.brow_r.abs() > 0.001 {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("an_sl_brow_lr")).small().color(theme::TEXT_MUTED()));
                            let rl = ui.add(egui::DragValue::new(&mut fp.brow_l).prefix("L ").range(-1.0..=1.0).speed(0.02));
                            let rr = ui.add(egui::DragValue::new(&mut fp.brow_r).prefix("R ").range(-1.0..=1.0).speed(0.02));
                            fp_drag_started |= rl.drag_started() || rr.drag_started();
                            fp_changed |= rl.changed() || rr.changed();
                        });
                    }
                    for (k, v, r) in [
                        ("an_sl_brow_angry", &mut fp.brow_angry, 0.0..=1.0),
                        ("an_sl_brow_sad", &mut fp.brow_sad, 0.0..=1.0),
                    ] {
                        let (ds, ch) = slider_row(ui, k, v, r);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                }
                FaceCategory::Eyes => {
                    // Linked Blink slider + independent L/R drag values
                    let mut blink_both = (fp.blink_l + fp.blink_r) * 0.5;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(i18n.t("an_sl_blink")).small());
                        let r = ui.add(egui::Slider::new(&mut blink_both, 0.0..=1.0).max_decimals(2));
                        if r.drag_started() {
                            fp_drag_started = true;
                        }
                        if r.changed() {
                            fp.blink_l = blink_both;
                            fp.blink_r = blink_both;
                            fp_changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("L / R:").small().color(theme::TEXT_MUTED()));
                        let rl = ui.add(egui::DragValue::new(&mut fp.blink_l).prefix("L ").range(0.0..=1.0).speed(0.02));
                        let rr = ui.add(egui::DragValue::new(&mut fp.blink_r).prefix("R ").range(0.0..=1.0).speed(0.02));
                        fp_drag_started |= rl.drag_started() || rr.drag_started();
                        fp_changed |= rl.changed() || rr.changed();
                    });
                    for (k, v, r) in [
                        ("an_sl_eye_wide", &mut fp.eye_wide, 0.0..=1.0),
                        ("an_sl_squint", &mut fp.squint, 0.0..=1.0),
                    ] {
                        let (ds, ch) = slider_row(ui, k, v, r);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                }
                FaceCategory::Gaze => {
                    for (k, v, r) in [
                        ("an_eye_gaze_x", &mut fp.eye_gaze_x, -1.0..=1.0),
                        ("an_eye_gaze_y", &mut fp.eye_gaze_y, -1.0..=1.0),
                    ] {
                        let (ds, ch) = slider_row(ui, k, v, r);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                }
                FaceCategory::Cheeks => {
                    for (k, v, r) in [("an_sl_cheek", &mut fp.cheek_puff, -1.0..=1.0)] {
                        let (ds, ch) = slider_row(ui, k, v, r);
                        fp_drag_started |= ds;
                        fp_changed |= ch;
                    }
                }
            }
        });
    }

    if fp_drag_started {
        st.push_undo();
    }
    if fp_changed {
        st.set_facial_pose(fp);
    }

    // Character-Space calibrated Head & Neck attitude controls
    let head = find_primary_bone(bones, &["head"]);
    let neck = find_primary_bone(bones, &["neck_0", "neck"]);
    if head.is_some() || neck.is_some() {
        ui.add_space(4.0);
        theme::card_frame().show(ui, |ui| {
            if let Some(ref hb) = head {
                let (mut hr, hpos) = st.eval_bone_char(hb, bone_basis);
                let mut changed = false;
                let mut started = false;
                ui.label(
                    egui::RichText::new(format!("{} ({hb})", i18n.t("an_head_ctrl")))
                        .small()
                        .strong()
                        .color(theme::ACCENT_AMBER()),
                );
                for (lbl, idx, range) in [
                    ("an_head_nod", 0usize, -60.0..=60.0),
                    ("an_head_turn", 1, -80.0..=80.0),
                    ("an_head_tilt", 2, -50.0..=50.0),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(i18n.t(lbl)).small());
                        let r = ui.add(egui::Slider::new(&mut hr[idx], range).suffix("°"));
                        started |= r.drag_started();
                        changed |= r.changed();
                    });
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
                let mut changed = false;
                let mut started = false;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{} ({nb})", i18n.t("an_neck_ctrl"))).small());
                    let r0 = ui.add(egui::DragValue::new(&mut nr[0]).prefix("Nod ").speed(0.5).range(-45.0..=45.0));
                    let r1 = ui.add(egui::DragValue::new(&mut nr[1]).prefix("Turn ").speed(0.5).range(-60.0..=60.0));
                    let r2 = ui.add(egui::DragValue::new(&mut nr[2]).prefix("Tilt ").speed(0.5).range(-40.0..=40.0));
                    started |= r0.drag_started() || r1.drag_started() || r2.drag_started();
                    changed |= r0.changed() || r1.changed() || r2.changed();
                });
                if started {
                    st.push_undo();
                }
                if changed {
                    st.set_bone_char(nb, nr, npos, bone_basis);
                }
            }
        });
    }

    // Collapsible Landmark Calibration (for fine-tuning any exotic/custom hero!)
    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        egui::RichText::new(i18n.t("an_cal_heading"))
            .small()
            .strong()
            .color(theme::ACCENT_BLUE()),
    )
    .default_open(false)
    .show(ui, |ui| {
        if let Some(cal) = face_cal {
            let eff = cal.with_offset(st.face_cal_offset);
            ui.label(
                egui::RichText::new(format!(
                    "Eyes Y:{:+.3}  Brow Y:{:+.3}  Mouth Y:{:+.3}  W:{:.3}",
                    eff.eye_y(),
                    eff.brow_y,
                    eff.mouth_pos.y,
                    eff.mouth_half_w
                ))
                .small()
                .monospace()
                .color(theme::TEXT_MUTED()),
            );
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_eye_y")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.eye_dy, -0.04..=0.04).max_decimals(3));
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_brow_y")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.brow_dy, -0.04..=0.04).max_decimals(3));
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_mouth_y")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.mouth_dy, -0.04..=0.04).max_decimals(3));
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_mouth_w")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.mouth_w_scale, 0.65..=1.45).max_decimals(2));
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(i18n.t("an_cal_reset")).clicked() {
                st.face_cal_offset = FaceCalOffset::default();
            }
            if alt_bodygroups > 0 {
                ui.checkbox(
                    &mut st.show_alt_bodygroups,
                    i18n.tf("an_show_alt_meshes", "count", alt_bodygroups),
                );
            }
        });
    });

    // Collapsible Individual Facial / Head / Hair Bones list + Character-Space inspector
    let face_bones: Vec<&String> = bones.iter().filter(|b| is_facial_bone(b)).collect();
    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        egui::RichText::new(format!("{} ({})", i18n.t("an_facial_bones_list"), face_bones.len()))
            .small()
            .strong()
            .color(theme::ACCENT_BLUE()),
    )
    .default_open(false)
    .show(ui, |ui| {
        draw_selected_bone_inspector(ui, st, i18n, bones, bone_basis);
        ui.add_space(4.0);
        for b in face_bones {
            let has_kfs = st.bone_keyframes.get(b).map(|m| !m.is_empty()).unwrap_or(false);
            let lbl = if has_kfs { format!("* {b}") } else { b.clone() };
            let is_sel = st.selected_bone.as_deref() == Some(b.as_str());
            if ui.selectable_label(is_sel, lbl).clicked() {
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

/// A clickable grid of face-part cards (3 per row). Selecting a card sets the
/// active face part; clicking the active card again closes it back to the grid.
/// Each card carries its part's accent color so it reads like the 3D face pins.
pub(super) fn draw_face_part_grid(ui: &mut egui::Ui, st: &mut AnimatorState, i18n: &I18n) {
    const PER_ROW: usize = 3;
    let gap = ui.spacing().item_spacing.x;
    let card_w = ((ui.available_width() - gap * (PER_ROW as f32 - 1.0)) / PER_ROW as f32).max(60.0);
    let card_h = 42.0_f32;

    let cats = FaceCategory::ALL;
    for row in cats.chunks(PER_ROW) {
        ui.horizontal(|ui| {
            for &cat in row {
                let selected = st.active_face_category == Some(cat);
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(card_w, card_h), egui::Sense::click());
                if ui.is_rect_visible(rect) {
                    let col = cat.color();
                    let p = ui.painter();
                    let fill = if selected {
                        col.gamma_multiply(0.30)
                    } else if resp.hovered() {
                        theme::BG_WIDGET_HOVER()
                    } else {
                        theme::BG_PANEL()
                    };
                    p.rect(
                        rect,
                        egui::Rounding::same(8.0),
                        fill,
                        egui::Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, col),
                    );
                    // Color dot (mirrors the 3D pin) + part name.
                    let dot_c = egui::pos2(rect.left() + 12.0, rect.center().y);
                    p.circle_filled(dot_c, 4.5, col);
                    p.text(
                        egui::pos2(dot_c.x + 10.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        i18n.t(cat.title_key()),
                        egui::TextStyle::Button.resolve(ui.style()),
                        if selected { egui::Color32::WHITE } else { theme::TEXT_PRIMARY() },
                    );
                }
                if resp.clicked() {
                    st.active_face_category = if selected { None } else { Some(cat) };
                }
            }
        });
    }
}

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
        ui.label(
            egui::RichText::new(i18n.t("an_empty_model"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return AnimatorAction::None;
    }

    // Pose productivity tools: Copy / Paste / Mirror / Reset / Undo
    ui.horizontal_wrapped(|ui| {
        if ui.button(i18n.t("an_copy_pose")).clicked() {
            st.copy_current_pose();
            st.set_banner(i18n.t("an_pose_copied"), false);
        }
        let has_clip = !st.pose_clipboard.is_empty() || st.facial_clipboard.is_some();
        if ui
            .add_enabled(has_clip, egui::Button::new(i18n.t("an_paste_pose")))
            .clicked()
        {
            st.paste_pose(false, bones, bone_basis);
        }
        if ui
            .add_enabled(has_clip, egui::Button::new(i18n.t("an_paste_mirror")))
            .clicked()
        {
            st.paste_pose(true, bones, bone_basis);
        }
        if ui.button(i18n.t("an_mirror_pose")).clicked() {
            st.mirror_full_pose_at_current_frame(bones, bone_basis);
        }
        if ui
            .add_enabled(!st.undo_stack.is_empty(), egui::Button::new(i18n.t("an_undo")))
            .clicked()
        {
            st.undo();
        }
        if ui.button(i18n.t("an_reset_all_pose")).clicked() {
            st.push_undo();
            st.bone_keyframes.clear();
            st.facial_keyframes.clear();
        }
    });

    // Optional base reference animation
    ui.horizontal(|ui| {
        ui.label(i18n.t("an_base_anim"));
        let base_lbl = st
            .base_anim
            .as_deref()
            .map(|n| n.rsplit('/').next().unwrap_or(n))
            .unwrap_or("Rest Pose (Neutral)");
        egui::ComboBox::from_id_salt("an_base_anim_combo")
            .selected_text(base_lbl)
            .width(210.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(st.base_anim.is_none(), i18n.t("an_rest_pose"))
                    .clicked()
                {
                    st.base_anim = None;
                }
                // Program animations (bundled dances & moves): loaded as editable keys.
                let builtins: Vec<&SavedAnimEntry> = saved_anims.iter().filter(|e| e.is_builtin).collect();
                if !builtins.is_empty() {
                    ui.separator();
                    ui.label(egui::RichText::new(i18n.t("an_base_program")).small().strong().color(theme::ACCENT_AMBER()));
                    for e in builtins {
                        let short = e.anim.name.trim_start_matches("Default:").trim().to_string();
                        if ui
                            .selectable_label(false, format!("♪ {short}"))
                            .on_hover_text(format!("{}\n\n{}", e.anim.description, i18n.t("an_base_program_tip")))
                            .clicked()
                        {
                            st.load_custom_animation(&e.anim);
                            st.anim_name = crate::animator::sanitize_anim_stem(&format!("my_{short}"));
                            st.set_banner(i18n.tf("an_base_program_loaded", "name", &short), false);
                        }
                    }
                    ui.separator();
                    ui.label(egui::RichText::new(i18n.t("an_base_model")).small().strong().color(theme::TEXT_MUTED()));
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
    });

    ui.separator();

    // ── "Pick a body part" grid (same idea as the Face Editor) ───────────────
    // Each card is one body region, colored to tell parts apart. Selecting a
    // card (or clicking a 3D joint) reveals only that part's joints below.
    ui.label(
        egui::RichText::new(i18n.t("an_pick_body_hint"))
            .small()
            .color(theme::TEXT_MUTED()),
    );
    ui.add_space(3.0);
    draw_body_part_grid(ui, st, i18n);

    // Selected bone inspector (Character-Space calibrated!)
    ui.add_space(4.0);
    draw_selected_bone_inspector(ui, st, i18n, bones, bone_basis);

    // ── Joints of the selected body part ─────────────────────────────────────
    if let Some(part) = st.active_body_part {
        ui.add_space(4.0);
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(egui::RichText::new(i18n.t(part.title_key())).color(part.color()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(i18n.t("ed_bone_search"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                    ui.add(egui::TextEdit::singleline(&mut st.bone_search).desired_width(120.0));
                });
            });
            ui.label(
                egui::RichText::new(i18n.t(part.hint_key()))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            ui.add_space(2.0);

            let q = st.bone_search.trim().to_lowercase();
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
                let lbl = if has_kfs { format!("★ {bone}") } else { bone.clone() };
                let is_sel = st.selected_bone.as_deref() == Some(bone.as_str());
                if ui.selectable_label(is_sel, lbl).clicked() {
                    st.selected_bone = Some(bone.clone());
                }
            }
            if !any {
                ui.label(
                    egui::RichText::new(i18n.t("an_grp_no_bones"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            }
        });
    }

    AnimatorAction::None
}

/// A clickable grid of body-part cards (2 per row). Selecting a card sets the
/// active body part (and the viewport joint filter); clicking it again returns
/// to the grid. Mirrors `draw_face_part_grid` so both editors feel the same.
pub(super) fn draw_body_part_grid(ui: &mut egui::Ui, st: &mut AnimatorState, i18n: &I18n) {
    const PER_ROW: usize = 2;
    let gap = ui.spacing().item_spacing.x;
    let card_w = ((ui.available_width() - gap * (PER_ROW as f32 - 1.0)) / PER_ROW as f32).max(80.0);
    let card_h = 40.0_f32;

    let parts = AnimatorBoneGroup::PARTS;
    for row in parts.chunks(PER_ROW) {
        ui.horizontal(|ui| {
            for &part in row {
                let selected = st.active_body_part == Some(part);
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(card_w, card_h), egui::Sense::click());
                if ui.is_rect_visible(rect) {
                    let col = part.color();
                    let p = ui.painter();
                    let fill = if selected {
                        col.gamma_multiply(0.30)
                    } else if resp.hovered() {
                        theme::BG_WIDGET_HOVER()
                    } else {
                        theme::BG_PANEL()
                    };
                    p.rect(
                        rect,
                        egui::Rounding::same(8.0),
                        fill,
                        egui::Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, col),
                    );
                    let dot_c = egui::pos2(rect.left() + 12.0, rect.center().y);
                    p.circle_filled(dot_c, 4.5, col);
                    p.text(
                        egui::pos2(dot_c.x + 10.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        i18n.t(part.title_key()),
                        egui::TextStyle::Button.resolve(ui.style()),
                        if selected { egui::Color32::WHITE } else { theme::TEXT_PRIMARY() },
                    );
                }
                if resp.clicked() {
                    st.active_body_part = if selected { None } else { Some(part) };
                }
            }
        });
    }
}

pub(super) fn draw_selected_bone_inspector(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
) {
    let Some(bone) = st.selected_bone.clone() else {
        ui.label(
            egui::RichText::new(i18n.t("an_pick_bone_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return;
    };

    let cur_frame = st.current_frame.round() as i32;
    theme::card_frame().show(ui, |ui| {
        let (mut c_rot, mut c_pos) = st.eval_bone_char(&bone, bone_basis);
        let kf_count = st.bone_keyframes.get(&bone).map(|m| m.len()).unwrap_or(0);
        let has_key_here = st
            .bone_keyframes
            .get(&bone)
            .map(|m| m.contains_key(&cur_frame))
            .unwrap_or(false);

        ui.horizontal(|ui| {
            ui.strong(egui::RichText::new(&bone).color(theme::ACCENT_GREEN()));
            if has_key_here {
                ui.colored_label(theme::ACCENT_AMBER(), "[K]");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(i18n.tf("ed_bone_keys_count", "count", kf_count))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });
        });

        let mut changed = false;
        let mut drag_started = false;
        for (lbl_key, idx) in [
            ("ed_bone_rot_tilt", 0usize),
            ("ed_bone_rot_turn", 1),
            ("ed_bone_rot_roll", 2),
        ] {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t(lbl_key)).small().color(theme::TEXT_MUTED()));
                let r = ui.add(egui::Slider::new(&mut c_rot[idx], -180.0..=180.0).suffix("°"));
                drag_started |= r.drag_started();
                changed |= r.changed();
            });
        }

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("ed_bone_pos")).small().color(theme::TEXT_MUTED()));
            let rx = ui.add(egui::DragValue::new(&mut c_pos[0]).prefix("L/R ").speed(0.004));
            let ry = ui.add(egui::DragValue::new(&mut c_pos[1]).prefix("U/D ").speed(0.004));
            let rz = ui.add(egui::DragValue::new(&mut c_pos[2]).prefix("Fwd ").speed(0.004));
            drag_started |= rx.drag_started() || ry.drag_started() || rz.drag_started();
            changed |= rx.changed() || ry.changed() || rz.changed();
        });

        if drag_started {
            st.push_undo();
        }
        if changed {
            st.set_bone_char(&bone, c_rot, c_pos, bone_basis);
        }

        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::primary_button(&i18n.t("ed_btn_add_key"))).clicked() {
                st.push_undo();
                let (qw, qp) = basis_for(bone_basis, &bone);
                let local = char_delta_to_bone_local(qw, qp, c_rot, c_pos);
                st.bone_keyframes
                    .entry(bone.clone())
                    .or_default()
                    .insert(cur_frame, local);
            }
            if ui.button(i18n.t("ed_btn_del_key")).clicked() {
                st.push_undo();
                if let Some(tr) = st.bone_keyframes.get_mut(&bone) {
                    tr.remove(&cur_frame);
                }
            }
            if mirror_bone_name(&bone).is_some()
                && ui.button(i18n.t("an_mirror_bone")).clicked()
            {
                if let Some(other) = st.mirror_selected_bone(bones, bone_basis) {
                    st.set_banner(format!("Mirrored -> {other}"), false);
                }
            }
            if ui.button(i18n.t("ed_btn_reset_bone")).clicked() {
                st.push_undo();
                st.bone_keyframes
                    .entry(bone.clone())
                    .or_default()
                    .insert(cur_frame, BonePoseDelta::default());
            }
        });
    });
}

pub(super) fn draw_library_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    saved_anims: &[SavedAnimEntry],
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    theme::card_frame().show(ui, |ui| {
        ui.strong(egui::RichText::new(i18n.t("an_meta_heading")).color(theme::ACCENT_AMBER()));
        ui.label(
            egui::RichText::new(i18n.t("an_share_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(i18n.t("an_author_label"));
            ui.add(
                egui::TextEdit::singleline(&mut st.author)
                    .hint_text("Your name / handle")
                    .desired_width(160.0),
            );
            ui.label(i18n.t("an_category_label"));
            ui.selectable_value(&mut st.category, CustomAnimCategory::Facial, i18n.t("an_cat_facial"));
            ui.selectable_value(&mut st.category, CustomAnimCategory::Pose, i18n.t("an_cat_pose"));
            ui.selectable_value(&mut st.category, CustomAnimCategory::FullBody, i18n.t("an_cat_fullbody"));
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("an_desc_label"));
            ui.add(
                egui::TextEdit::singleline(&mut st.description)
                    .hint_text(i18n.t("an_desc_placeholder"))
                    .desired_width(f32::INFINITY),
            );
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("an_tags_label"));
            ui.add(
                egui::TextEdit::singleline(&mut st.tags_text)
                    .hint_text("facial, talk, emote")
                    .desired_width(f32::INFINITY),
            );
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            if ui
                .add(icons::accent_button(&ctx, Icon::Save, &i18n.t("an_btn_save")))
                .clicked()
            {
                action = AnimatorAction::SaveCurrent;
            }
            if ui
                .add(icons::primary_button(&ctx, Icon::Movie, &i18n.t("an_send_editor")))
                .clicked()
            {
                action = AnimatorAction::SendToEditorAsClip(st.to_custom_animation());
            }
            if ui.add(icons::button(&ctx, Icon::Share, &i18n.t("an_copy_share_json"))).clicked() {
                action = AnimatorAction::CopyShareJson(st.to_custom_animation());
            }
            if ui.add(icons::button(&ctx, Icon::Download, &i18n.t("an_import_file"))).clicked() {
                action = AnimatorAction::ImportFile;
            }
            if ui.add(icons::toggle_button(&ctx, st.show_paste_json, Icon::ContentCopy, &i18n.t("an_paste_json"))).clicked() {
                st.show_paste_json = !st.show_paste_json;
            }
            if ui.add(icons::button(&ctx, Icon::FolderOpen, &i18n.t("an_open_folder"))).clicked() {
                action = AnimatorAction::OpenAnimsFolder;
            }
        });

        if st.show_paste_json {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(i18n.t("an_paste_json_hint")).small().color(theme::TEXT_MUTED()));
            ui.add(
                egui::TextEdit::multiline(&mut st.paste_json_buf)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .code_editor(),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !st.paste_json_buf.trim().is_empty(),
                        theme::primary_button(&i18n.t("an_import_pasted")),
                    )
                    .clicked()
                {
                    let buf = st.paste_json_buf.clone();
                    action = AnimatorAction::ImportJson(buf);
                }
                if ui.button(i18n.t("comp_paint_cancel")).clicked() {
                    st.show_paste_json = false;
                    st.paste_json_buf.clear();
                }
            });
        }
    });

    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.strong(
            egui::RichText::new(format!(
                "{} ({})",
                i18n.t("an_saved_list_heading"),
                saved_anims.len()
            ))
            .color(theme::ACCENT_BLUE()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut st.library_search)
                .hint_text(i18n.t("ed_anim_search"))
                .desired_width(170.0),
        );
    });

    if saved_anims.is_empty() {
        ui.label(
            egui::RichText::new(i18n.t("an_saved_empty"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return action;
    }

    let q = st.library_search.trim().to_lowercase();
    for entry in saved_anims {
        let a = &entry.anim;
        if !q.is_empty()
            && !a.name.to_lowercase().contains(&q)
            && !a.author.to_lowercase().contains(&q)
            && !a.target_hero.to_lowercase().contains(&q)
            && !a.tags.iter().any(|t| t.to_lowercase().contains(&q))
        {
            continue;
        }
        ui.add_space(4.0);
        egui::Frame::none()
            .fill(theme::BG_PANEL())
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (cat_col, cat_txt) = match a.category {
                        CustomAnimCategory::Facial => (theme::ACCENT_AMBER(), "FACIAL"),
                        CustomAnimCategory::Pose => (theme::ACCENT_BLUE(), "POSE"),
                        CustomAnimCategory::FullBody => (theme::ACCENT_GREEN(), "FULL"),
                    };
                    ui.colored_label(cat_col, egui::RichText::new(cat_txt).small().strong());
                    if entry.is_builtin {
                        ui.colored_label(
                            theme::ACCENT_AMBER(),
                            egui::RichText::new(i18n.t("an_badge_default")).small().strong(),
                        );
                    }
                    ui.strong(&a.name);
                    if !a.author.is_empty() {
                        ui.label(
                            egui::RichText::new(format!("by {}", a.author))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}f @ {}fps · {}b / {}f",
                                a.total_frames,
                                a.fps,
                                a.bone_keyframes.len(),
                                a.facial_keyframes.len()
                            ))
                            .small()
                            .color(theme::TEXT_MUTED()),
                        );
                    });
                });
                if !a.description.is_empty() || !a.target_hero.is_empty() {
                    let meta = if a.description.is_empty() {
                        format!("Hero: {}", a.target_hero)
                    } else {
                        format!("{} · Hero: {}", a.description, a.target_hero)
                    };
                    ui.label(egui::RichText::new(meta).small().color(theme::TEXT_MUTED()));
                }
                ui.horizontal_wrapped(|ui| {
                    let ctx = ui.ctx().clone();
                    if ui.add(icons::small_button(&ctx, Icon::Tune, &i18n.t("an_btn_edit"))).clicked() {
                        st.load_custom_animation(a);
                        st.set_banner(format!("Loaded '{}'", a.name), false);
                    }
                    if ui
                        .add(icons::primary_button(&ctx, Icon::Movie, &i18n.t("an_btn_use_clip")))
                        .clicked()
                    {
                        action = AnimatorAction::SendToEditorAsClip(a.clone());
                    }
                    if ui
                        .add(icons::small_button(&ctx, Icon::Layers, &i18n.t("an_btn_layer_editor")))
                        .on_hover_text(i18n.t("an_layer_editor_tip"))
                        .clicked()
                    {
                        action = AnimatorAction::LayerOntoEditor(a.clone());
                    }
                    if ui.add(icons::small_button(&ctx, Icon::Share, &i18n.t("an_btn_share_short"))).clicked() {
                        action = AnimatorAction::CopyShareJson(a.clone());
                    }
                    if !entry.is_builtin
                        && ui
                            .add(icons::icon_button(&ctx, Icon::Delete, 13.0, theme::TEXT_MUTED()))
                            .clicked()
                    {
                        action = AnimatorAction::DeleteSaved(entry.path.clone());
                    }
                });
            });
    }

    action
}

