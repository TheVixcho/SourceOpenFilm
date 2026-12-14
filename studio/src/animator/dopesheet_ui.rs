//! Animator bottom Dope-Sheet keyframe timeline (`All`, `Facial`, and per-bone tracks)
//! with click selection, drag-to-move, and `Delete`/`Backspace` removal.

use super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Tab, Btn, BtnSize, TransportAction, TransportOpts, Variant};

// ── UI: Bottom Dope-Sheet Keyframe Timeline (All + Facial + Per-Bone) ────────

pub fn draw_animator_timeline(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    if !ui.ctx().wants_keyboard_input() {
        let (space, left, right, key_k, del, shift, cmd_z) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::K),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                i.modifiers.shift,
                i.modifiers.command && i.key_pressed(egui::Key::Z),
            )
        });
        if space {
            st.playing = !st.playing;
        }
        if left {
            st.playing = false;
            st.current_frame = (st.current_frame - 1.0).max(1.0);
        }
        if right {
            st.playing = false;
            st.current_frame = (st.current_frame + 1.0).min(st.total_frames as f32);
        }
        if key_k {
            st.push_undo();
            if shift {
                st.key_all_modified_bones();
            } else if let Some(b) = st.selected_bone.clone() {
                let f = st.current_frame.round() as i32;
                let d = st.eval_bone(&b);
                st.bone_keyframes.entry(b).or_default().insert(f, d);
            } else {
                let f = st.current_frame.round() as i32;
                let fp = st.eval_facial();
                st.facial_keyframes.insert(f, fp);
            }
        }
        if del {
            st.delete_selected_key();
        }
        if cmd_z {
            st.undo();
        }
    }

    // Toolbar: transport + timecode | loop, auto-key, key all | curve, fps,
    // length | use in Editor.
    let mut tr = TransportAction::None;
    ui_kit::toolbar(ui, |ui| {
        tr = ui_kit::transport(ui, i18n, st.playing, TransportOpts { show_stop: true, show_keys: true });
        ui_kit::timecode(ui, st.current_frame.round() as i32, st.total_frames, st.fps);
        ui_kit::toolbar_divider(ui);

        if ui_kit::icon_toggle_sm(ui, Icon::Sync, st.looping, &i18n.t("an_loop")).clicked() {
            st.looping = !st.looping;
        }
        let ak_tip = i18n.t("an_autokey");
        let ak = if st.auto_key {
            ui.add(Btn::icon_only(Variant::Danger, Icon::Record).size(BtnSize::Sm).tooltip(ak_tip))
        } else {
            ui_kit::icon_toggle_sm(ui, Icon::Record, false, &ak_tip)
        };
        if ak.clicked() {
            st.auto_key = !st.auto_key;
        }
        if ui_kit::icon_button_sm(ui, Icon::Key, &i18n.t("an_key_all")).clicked() {
            st.push_undo();
            st.key_all_modified_bones();
        }
        ui_kit::toolbar_divider(ui);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(Btn::secondary(i18n.t("an_send_editor")).icon(Icon::Movie).size(BtnSize::Sm))
                .clicked()
            {
                action = AnimatorAction::SendToEditorAsClip(st.to_custom_animation());
            }
            draw_clip_settings_button(ui, st, i18n);
        });
    });
    match tr {
        TransportAction::None => {}
        TransportAction::ToStart | TransportAction::Stop => {
            st.current_frame = 1.0;
            st.playing = false;
        }
        TransportAction::PrevFrame => {
            st.playing = false;
            st.current_frame = (st.current_frame - 1.0).max(1.0);
        }
        TransportAction::PlayPause => st.playing = !st.playing,
        TransportAction::NextFrame => {
            st.playing = false;
            st.current_frame = (st.current_frame + 1.0).min(st.total_frames as f32);
        }
        TransportAction::ToEnd => {
            st.playing = false;
            st.current_frame = st.total_frames.max(1) as f32;
        }
        TransportAction::PrevKey => st.jump_prev_key(),
        TransportAction::NextKey => st.jump_next_key(),
    }
    ui.add_space(space::XXS);

    // Dope-Sheet rows:
    // Row 0: all keyed bones & facial summary
    // Row 1: facial expressions track (always visible)
    // Row 2+: each bone with keyframes
    let mut keyed_bones: Vec<String> = st
        .bone_keyframes
        .iter()
        .filter(|(_, m)| !m.is_empty())
        .map(|(b, _)| b.clone())
        .collect();
    keyed_bones.sort();

    let ruler_h = space::XL;
    let row_h = size::CONTROL_SM;
    let label_w = size::LABEL_W + space::XL + space::LG;
    let hit_tol = space::SM;
    let total_rows = 2 + keyed_bones.len().max(1);

    egui::ScrollArea::vertical()
        .id_salt("animator_dopesheet_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let content_h = (ruler_h + total_rows as f32 * row_h + space::XS).max(ui.available_height());
            let avail_w = ui.available_width().max(label_w + size::SIDE_PANEL_MIN);
            let (rect, response) = ui.allocate_exact_size(Vec2::new(avail_w, content_h), Sense::click_and_drag());

            let rows_top = rect.top() + ruler_h;
            let row_at = |y: f32| -> i32 { ((y - rows_top) / row_h).floor() as i32 };
            let row_rect = |i: usize| -> Rect {
                Rect::from_min_size(Pos2::new(rect.left(), rows_top + i as f32 * row_h), Vec2::new(rect.width(), row_h))
            };
            let track_rect = Rect::from_min_max(
                Pos2::new(rect.left() + label_w + space::SM, rect.top()),
                Pos2::new(rect.right() - space::SM, rect.bottom()),
            );
            let total_f = st.total_frames.max(2) as f32;
            let frame_to_x = |frame: f32| -> f32 {
                let t = ((frame - 1.0) / (total_f - 1.0)).clamp(0.0, 1.0);
                track_rect.left() + t * track_rect.width()
            };
            let x_to_frame = |x: f32| -> f32 {
                let t = ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
                1.0 + t * (total_f - 1.0)
            };

            let hit_test_key = |st_ref: &AnimatorState, pos: Pos2| -> Option<SelectedAnimatorKey> {
                if pos.x < track_rect.left() - hit_tol {
                    return None;
                }
                let row_idx = row_at(pos.y);
                if row_idx == 0 {
                    st_ref
                        .all_keyed_frames()
                        .into_iter()
                        .find(|&f| (frame_to_x(f as f32) - pos.x).abs() <= hit_tol)
                        .map(SelectedAnimatorKey::All)
                } else if row_idx == 1 {
                    st_ref
                        .facial_keyframes
                        .keys()
                        .copied()
                        .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= hit_tol)
                        .map(SelectedAnimatorKey::Facial)
                } else if row_idx >= 2 {
                    keyed_bones.get((row_idx - 2) as usize).and_then(|bname| {
                        st_ref.bone_keyframes.get(bname).and_then(|tr| {
                            tr.keys()
                                .copied()
                                .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= hit_tol)
                                .map(|frame| SelectedAnimatorKey::Bone {
                                    bone: bname.clone(),
                                    frame,
                                })
                        })
                    })
                } else {
                    None
                }
            };

            if response.drag_started_by(egui::PointerButton::Primary) {
                st.key_stash = Default::default();
                let press = ui
                    .input(|i| i.pointer.press_origin())
                    .or_else(|| response.interact_pointer_pos());
                if let Some(pos) = press {
                    if pos.x >= track_rect.left() - hit_tol {
                        match hit_test_key(st, pos) {
                            Some(SelectedAnimatorKey::All(kf)) => {
                                st.push_undo();
                                st.selected_key = Some(SelectedAnimatorKey::All(kf));
                                st.timeline_drag = AnimatorTimelineDrag::MoveAllKeys { cur_frame: kf };
                            }
                            Some(SelectedAnimatorKey::Facial(kf)) => {
                                if let Some(&fp) = st.facial_keyframes.get(&kf) {
                                    st.push_undo();
                                    st.selected_key = Some(SelectedAnimatorKey::Facial(kf));
                                    st.timeline_drag = AnimatorTimelineDrag::MoveFacialKey {
                                        cur_frame: kf,
                                        pose: fp,
                                    };
                                }
                            }
                            Some(SelectedAnimatorKey::Bone { bone, frame: kf }) => {
                                if let Some(&kd) = st.bone_keyframes.get(&bone).and_then(|tr| tr.get(&kf)) {
                                    st.push_undo();
                                    st.selected_bone = Some(bone.clone());
                                    st.selected_key = Some(SelectedAnimatorKey::Bone {
                                        bone: bone.clone(),
                                        frame: kf,
                                    });
                                    st.timeline_drag = AnimatorTimelineDrag::MoveKey {
                                        bone,
                                        cur_frame: kf,
                                        delta: kd,
                                    };
                                }
                            }
                            None => {
                                st.selected_key = None;
                                st.timeline_drag = AnimatorTimelineDrag::Scrub;
                                st.current_frame = x_to_frame(pos.x).round().clamp(1.0, total_f);
                                st.playing = false;
                            }
                        }
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    match st.timeline_drag.clone() {
                        AnimatorTimelineDrag::Scrub => {
                            st.current_frame = x_to_frame(pos.x).round().clamp(1.0, total_f);
                            st.playing = false;
                        }
                        AnimatorTimelineDrag::MoveAllKeys { cur_frame } => {
                            let new_f = x_to_frame(pos.x).round().clamp(1.0, total_f) as i32;
                            if new_f != cur_frame {
                                st.move_all_keys_on_frame(cur_frame, new_f);
                                st.timeline_drag = AnimatorTimelineDrag::MoveAllKeys { cur_frame: new_f };
                                st.selected_key = Some(SelectedAnimatorKey::All(new_f));
                                st.current_frame = new_f as f32;
                            }
                        }
                        AnimatorTimelineDrag::MoveFacialKey { cur_frame, pose } => {
                            let new_f = x_to_frame(pos.x).round().clamp(1.0, total_f) as i32;
                            if new_f != cur_frame {
                                st.move_facial_key_step(cur_frame, new_f);
                                st.timeline_drag = AnimatorTimelineDrag::MoveFacialKey {
                                    cur_frame: new_f,
                                    pose,
                                };
                                st.selected_key = Some(SelectedAnimatorKey::Facial(new_f));
                                st.current_frame = new_f as f32;
                            }
                        }
                        AnimatorTimelineDrag::MoveKey {
                            bone,
                            cur_frame,
                            delta,
                        } => {
                            let new_f = x_to_frame(pos.x).round().clamp(1.0, total_f) as i32;
                            if new_f != cur_frame {
                                st.move_bone_key_step(&bone, cur_frame, new_f);
                                st.timeline_drag = AnimatorTimelineDrag::MoveKey {
                                    bone: bone.clone(),
                                    cur_frame: new_f,
                                    delta,
                                };
                                st.selected_key = Some(SelectedAnimatorKey::Bone {
                                    bone,
                                    frame: new_f,
                                });
                                st.current_frame = new_f as f32;
                            }
                        }
                        AnimatorTimelineDrag::None => {}
                    }
                }
            } else if response.drag_stopped() {
                st.key_stash = Default::default();
                st.timeline_drag = AnimatorTimelineDrag::None;
            }

            if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some(hit_k) = hit_test_key(st, pos) {
                        let kf = match &hit_k {
                            SelectedAnimatorKey::All(f) | SelectedAnimatorKey::Facial(f) => *f,
                            SelectedAnimatorKey::Bone { bone, frame } => {
                                st.selected_bone = Some(bone.clone());
                                *frame
                            }
                        };
                        st.selected_key = Some(hit_k);
                        st.current_frame = kf as f32;
                        st.playing = false;
                    } else {
                        st.selected_key = None;
                        let row_idx = row_at(pos.y);
                        if row_idx == 1 {
                            st.sub_tab = AnimatorSubTab::Facial;
                        } else if row_idx >= 2 {
                            if let Some(bname) = keyed_bones.get((row_idx - 2) as usize) {
                                st.selected_bone = Some(bname.clone());
                            }
                        }
                        if pos.x >= track_rect.left() {
                            st.current_frame = x_to_frame(pos.x).round().clamp(1.0, total_f);
                            st.playing = false;
                        }
                    }
                }
            }

            // Hover/drag cursor feedback for keyframes
            match st.timeline_drag {
                AnimatorTimelineDrag::MoveAllKeys { .. }
                | AnimatorTimelineDrag::MoveFacialKey { .. }
                | AnimatorTimelineDrag::MoveKey { .. } => {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                _ => {
                    if let Some(hp) = response.hover_pos() {
                        if hit_test_key(st, hp).is_some() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                    }
                }
            }

            // Right-click on any facial or bone keyframe diamond deletes it
            if response.secondary_clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let row_idx = row_at(pos.y);
                    if row_idx == 1 {
                        let del_f = st
                            .facial_keyframes
                            .keys()
                            .copied()
                            .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= hit_tol);
                        if let Some(kf) = del_f {
                            st.push_undo();
                            st.facial_keyframes.remove(&kf);
                        }
                    } else if row_idx >= 2 {
                        if let Some(bname) = keyed_bones.get((row_idx - 2) as usize) {
                            let del_f = st.bone_keyframes.get(bname).and_then(|tr| {
                                tr.keys()
                                    .copied()
                                    .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= hit_tol)
                            });
                            if let Some(kf) = del_f {
                                st.push_undo();
                                if let Some(tr) = st.bone_keyframes.get_mut(bname) {
                                    tr.remove(&kf);
                                }
                            }
                        }
                    }
                }
            }

            paint_dopesheet(ui, st, i18n, &keyed_bones, DopeGeom {
                rect,
                track_rect,
                rows_top,
                row_h,
                label_w,
                total_rows,
            }, &frame_to_x, &row_rect);
            super::smooth_ui::draw_smooth_pills(ui, st, i18n, &keyed_bones, track_rect, &frame_to_x, &row_rect);
        });

    action
}

/// Geometry of the dopesheet canvas shared by input handling and painting.
struct DopeGeom {
    rect: Rect,
    track_rect: Rect,
    rows_top: f32,
    row_h: f32,
    label_w: f32,
    total_rows: usize,
}

/// Paints the ruler, track rows, keyframe diamonds and the playhead.
fn paint_dopesheet(
    ui: &egui::Ui,
    st: &AnimatorState,
    i18n: &I18n,
    keyed_bones: &[String],
    g: DopeGeom,
    frame_to_x: &dyn Fn(f32) -> f32,
    row_rect: &dyn Fn(usize) -> Rect,
) {
    let DopeGeom { rect, track_rect, rows_top, row_h, label_w, total_rows } = g;
    let painter = ui.painter_at(rect);
    let grid = Stroke::new(1.0_f32, theme::GRID_LINE());

    // Track rows (alternating), label column and ruler band.
    painter.rect_filled(rect, radius::SM, theme::TRACK_BG());
    for i in 0..total_rows {
        let r = row_rect(i);
        if i % 2 == 1 {
            painter.rect_filled(r, 0.0, theme::TRACK_BG_ALT());
        }
        let bone_sel = i >= 2
            && keyed_bones
                .get(i - 2)
                .is_some_and(|b| st.selected_bone.as_deref() == Some(b.as_str()));
        if bone_sel {
            painter.rect_filled(r, 0.0, theme::SELECTION_FILL());
        }
    }
    let label_col = Rect::from_min_max(Pos2::new(rect.left(), rows_top), Pos2::new(rect.left() + label_w, rect.bottom()));
    painter.rect_filled(label_col, 0.0, theme::with_alpha(theme::BG_PANEL(), 200));
    let ruler = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rows_top));
    painter.rect_filled(ruler, 0.0, theme::BG_PANEL());
    painter.hline(rect.x_range(), rows_top, grid);
    painter.vline(label_col.right(), rows_top..=rect.bottom(), grid);

    // Ruler ticks + grid lines.
    let step = if st.total_frames <= 60 {
        5
    } else if st.total_frames <= 180 {
        10
    } else if st.total_frames <= 400 {
        20
    } else {
        50
    };
    let mut tick = 1;
    while tick <= st.total_frames {
        let x = frame_to_x(tick as f32);
        painter.vline(x, rows_top..=rect.bottom(), grid);
        painter.vline(x, (rows_top - space::XS)..=rows_top, Stroke::new(1.0_f32, theme::TEXT_FAINT()));
        painter.text(
            Pos2::new(x + space::XXS, ruler.center().y - space::XXS),
            egui::Align2::LEFT_CENTER,
            format!("{tick}"),
            theme::font_mono_compact(),
            theme::TEXT_FAINT(),
        );
        tick = if tick == 1 { step } else { tick + step };
    }

    let base_r = row_h * 0.2;
    let draw_diamond = |cx: f32, cy: f32, selected: bool, color: Color32| {
        let r = if selected { base_r * 1.3 } else { base_r };
        let pts = vec![
            Pos2::new(cx, cy - r),
            Pos2::new(cx + r, cy),
            Pos2::new(cx, cy + r),
            Pos2::new(cx - r, cy),
        ];
        let (fill, stroke) = if selected {
            (theme::TEXT_PRIMARY(), Stroke::new(1.5_f32, color))
        } else {
            (color, Stroke::new(1.0_f32, theme::TRACK_BG()))
        };
        painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
    };
    let label_clip = painter.with_clip_rect(label_col.shrink2(Vec2::new(space::XS, 0.0)));
    let row_label = |r: Rect, dot: Option<Color32>, text: &str, font: egui::FontId, color: Color32| {
        let mut x = r.left() + space::SM;
        if let Some(c) = dot {
            label_clip.circle_filled(Pos2::new(x + space::XS * 0.5, r.center().y), space::XS * 0.75, c);
            x += space::MD;
        }
        label_clip.text(Pos2::new(x, r.center().y), egui::Align2::LEFT_CENTER, text, font, color);
    };

    // Row 0: all keyframes summary.
    let row0 = row_rect(0);
    row_label(row0, Some(theme::KEYFRAME()), &i18n.t("an_all_bones_row"), theme::font_strong_compact(), theme::TEXT_PRIMARY());
    for f in st.all_keyed_frames() {
        let sel = st.selected_key == Some(SelectedAnimatorKey::All(f));
        draw_diamond(frame_to_x(f as f32), row0.center().y, sel, theme::KEYFRAME());
    }

    // Row 1: facial expressions track.
    let row1 = row_rect(1);
    row_label(row1, Some(theme::ACCENT()), &i18n.t("an_facial_track_row"), theme::font_compact(), theme::TEXT_PRIMARY());
    for &kf in st.facial_keyframes.keys() {
        let sel = st.selected_key == Some(SelectedAnimatorKey::Facial(kf));
        draw_diamond(frame_to_x(kf as f32), row1.center().y, sel, theme::ACCENT());
    }

    // Row 2+: per-bone rows.
    if keyed_bones.is_empty() && st.facial_keyframes.is_empty() {
        let r2 = row_rect(2);
        painter.text(
            Pos2::new(track_rect.left() + space::SM, r2.center().y),
            egui::Align2::LEFT_CENTER,
            i18n.t("an_dopesheet_empty"),
            theme::font_compact(),
            theme::TEXT_MUTED(),
        );
    } else {
        for (idx, bname) in keyed_bones.iter().enumerate() {
            let rr = row_rect(idx + 2);
            let is_sel = st.selected_bone.as_deref() == Some(bname.as_str());
            let label_col = if is_sel {
                theme::TEXT_PRIMARY()
            } else if is_facial_bone(bname) {
                theme::mix(theme::TEXT_MUTED(), theme::ACCENT(), 0.55)
            } else {
                theme::TEXT_MUTED()
            };
            row_label(rr, None, bname, theme::font_mono_compact(), label_col);
            if let Some(tr) = st.bone_keyframes.get(bname) {
                for &kf in tr.keys() {
                    let key_sel = matches!(
                        st.selected_key,
                        Some(SelectedAnimatorKey::Bone { ref bone, frame }) if bone == bname && frame == kf
                    );
                    draw_diamond(frame_to_x(kf as f32), rr.center().y, key_sel, theme::KEYFRAME());
                }
            }
        }
    }

    // Playhead line + handle in the ruler.
    let px = frame_to_x(st.current_frame);
    painter.vline(px, rect.y_range(), Stroke::new(1.5_f32, theme::PLAYHEAD()));
    let hw = space::XS + space::XXS;
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(px - hw, rect.top()),
            Pos2::new(px + hw, rect.top()),
            Pos2::new(px, rect.top() + space::SM),
        ],
        theme::PLAYHEAD(),
        Stroke::NONE,
    ));
}

/// Curve, frame rate and length, in a popover like the Editor's timeline.
fn draw_clip_settings_button(ui: &mut egui::Ui, st: &mut AnimatorState, i18n: &I18n) {
    let popup_id = ui.make_persistent_id("an_clip_settings");
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    let tip = format!("{}\n{} {}  ·  {} {}", i18n.t("an_clip_settings"), st.fps, i18n.t("an_fps"), st.total_frames, i18n.t("an_frames_unit"));
    let r = ui.add(Btn::icon_only(Variant::Ghost, Icon::Tune).size(BtnSize::Sm).tooltip(tip).selected(open));
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    egui::popup::popup_above_or_below_widget(ui, popup_id, &r, egui::AboveOrBelow::Above, close, |ui| {
        ui.set_min_width(size::SIDE_PANEL_NARROW);
        ui.spacing_mut().item_spacing.y = space::XS;
        ui_kit::section_header(ui, Some(Icon::Tune), &i18n.t("an_clip_settings"));
        ui.label(theme::caption(i18n.t("an_curve")));
        let eases = [
            Tab::new(AnimEasing::Smooth, Icon::Animation, i18n.t("an_ease_smooth")),
            Tab::new(AnimEasing::Linear, Icon::Animation, i18n.t("an_ease_linear")),
            Tab::new(AnimEasing::Step, Icon::Animation, i18n.t("an_ease_step")),
        ];
        if let Some(e) = ui_kit::segmented(ui, st.easing, &eases) {
            st.easing = e;
        }
        ui.label(theme::caption(i18n.t("an_fps")));
        let rates = [24u32, 30, 60].map(|f| Tab::new(f, Icon::Animation, f.to_string()));
        if let Some(f) = ui_kit::segmented(ui, st.fps, &rates) {
            st.fps = f;
        }
        ui_kit::property_row(ui, &i18n.t("ed_total_frames"), |ui| {
            let w = ui.available_width();
            ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut st.total_frames).range(2..=1200).speed(1.0));
        });
    });
}
