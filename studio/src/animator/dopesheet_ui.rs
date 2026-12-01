//! Animator bottom Dope-Sheet keyframe timeline (`All`, `Facial`, and per-bone tracks)
//! with click selection, drag-to-move, and `Delete`/`Backspace` removal.

use super::*;

// ── UI: Bottom Dope-Sheet Keyframe Timeline (All + Facial + Per-Bone) ────────

pub fn draw_animator_timeline(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    theme::card_frame().show(ui, |ui| {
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

        // Top Transport & Keyframe Bar
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            if ui.button("|<").clicked() {
                st.current_frame = 1.0;
                st.playing = false;
            }
            let (play_icon, play_lbl) = if st.playing {
                (Icon::Pause, i18n.t("vp_pause"))
            } else {
                (Icon::PlayArrow, i18n.t("vp_play"))
            };
            if ui.add(icons::primary_button(&ctx, play_icon, &play_lbl)).clicked() {
                st.playing = !st.playing;
            }
            if ui.button("Stop").clicked() {
                st.playing = false;
                st.current_frame = 1.0;
            }
            ui.toggle_value(&mut st.looping, i18n.t("an_loop"));

            let f_int = st.current_frame.round() as i32;
            let secs = (st.current_frame - 1.0).max(0.0) / st.fps.max(1) as f32;
            ui.monospace(format!(
                "{} {:03}/{:03} ({:.2}s)",
                i18n.t("ed_frame"),
                f_int,
                st.total_frames,
                secs
            ));

            ui.separator();
            if ui.small_button("< Key").on_hover_text(i18n.t("an_prev_key")).clicked() {
                st.jump_prev_key();
            }
            if ui.small_button("Key >").on_hover_text(i18n.t("an_next_key")).clicked() {
                st.jump_next_key();
            }
            let ak_lbl = i18n.t("an_autokey");
            let ak_btn = if st.auto_key {
                egui::Button::new(egui::RichText::new(ak_lbl).color(Color32::WHITE).strong())
                    .fill(Color32::from_rgb(190, 56, 56))
            } else {
                egui::Button::new(ak_lbl)
            };
            if ui.add(ak_btn).clicked() {
                st.auto_key = !st.auto_key;
            }
            if ui.add(icons::small_button(&ctx, Icon::Key, &i18n.t("an_key_all"))).clicked() {
                st.push_undo();
                st.key_all_modified_bones();
            }

            ui.separator();
            ui.label(i18n.t("an_easing"));
            for (ease, key) in [
                (AnimEasing::Smooth, "an_ease_smooth"),
                (AnimEasing::Linear, "an_ease_linear"),
                (AnimEasing::Step, "an_ease_step"),
            ] {
                ui.selectable_value(&mut st.easing, ease, i18n.t(key));
            }

            ui.separator();
            ui.label("FPS:");
            for fps in [24u32, 30, 60] {
                ui.selectable_value(&mut st.fps, fps, format!("{fps}"));
            }
            ui.label(i18n.t("ed_total_frames"));
            ui.add(egui::DragValue::new(&mut st.total_frames).range(2..=1200).speed(1.0));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(icons::accent_button(&ctx, Icon::Movie, &i18n.t("an_send_editor")))
                    .clicked()
                {
                    action = AnimatorAction::SendToEditorAsClip(st.to_custom_animation());
                }
            });
        });

        ui.add_space(4.0);

        // Dope-Sheet Rows:
        // Row 0: All Keyed Bones & Facial summary
        // Row 1: Facial Expressions track (always visible, cyan diamonds!)
        // Row 2+: Each bone with keyframes
        let mut keyed_bones: Vec<String> = st
            .bone_keyframes
            .iter()
            .filter(|(_, m)| !m.is_empty())
            .map(|(b, _)| b.clone())
            .collect();
        keyed_bones.sort();

        let ruler_h = 20.0_f32;
        let row_h = 22.0_f32;
        let label_w = 156.0_f32;
        let total_rows = 2 + keyed_bones.len().max(1);
        let content_h = (ruler_h + 6.0 + total_rows as f32 * row_h + 6.0).max(122.0);
        let scroll_max_h = 166.0_f32;

        egui::ScrollArea::vertical()
            .id_salt("animator_dopesheet_scroll")
            .max_height(scroll_max_h)
            .show(ui, |ui| {
                let avail_w = ui.available_width().max(340.0);
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(avail_w, content_h), Sense::click_and_drag());

                let track_rect = Rect::from_min_max(
                    Pos2::new(rect.left() + label_w, rect.top()),
                    rect.right_bottom(),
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
                    if pos.x < track_rect.left() - 6.0 {
                        return None;
                    }
                    let row_idx = ((pos.y - (rect.top() + ruler_h + 4.0)) / row_h).floor() as i32;
                    if row_idx == 0 {
                        st_ref
                            .all_keyed_frames()
                            .into_iter()
                            .find(|&f| (frame_to_x(f as f32) - pos.x).abs() <= 8.0)
                            .map(SelectedAnimatorKey::All)
                    } else if row_idx == 1 {
                        st_ref
                            .facial_keyframes
                            .keys()
                            .copied()
                            .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= 8.0)
                            .map(SelectedAnimatorKey::Facial)
                    } else if row_idx >= 2 {
                        keyed_bones.get((row_idx - 2) as usize).and_then(|bname| {
                            st_ref.bone_keyframes.get(bname).and_then(|tr| {
                                tr.keys()
                                    .copied()
                                    .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= 8.0)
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
                    let press = ui
                        .input(|i| i.pointer.press_origin())
                        .or_else(|| response.interact_pointer_pos());
                    if let Some(pos) = press {
                        if pos.x >= track_rect.left() - 6.0 {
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
                                    st.facial_keyframes.remove(&cur_frame);
                                    st.facial_keyframes.insert(new_f, pose);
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
                                    if let Some(tr) = st.bone_keyframes.get_mut(&bone) {
                                        tr.remove(&cur_frame);
                                        tr.insert(new_f, delta);
                                    }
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
                            let row_idx = ((pos.y - (rect.top() + ruler_h + 4.0)) / row_h).floor() as i32;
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
                        let row_idx = ((pos.y - (rect.top() + ruler_h + 4.0)) / row_h).floor() as i32;
                        if row_idx == 1 {
                            let del_f = st
                                .facial_keyframes
                                .keys()
                                .copied()
                                .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= 8.0);
                            if let Some(kf) = del_f {
                                st.push_undo();
                                st.facial_keyframes.remove(&kf);
                            }
                        } else if row_idx >= 2 {
                            if let Some(bname) = keyed_bones.get((row_idx - 2) as usize) {
                                let del_f = st.bone_keyframes.get(bname).and_then(|tr| {
                                    tr.keys()
                                        .copied()
                                        .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= 8.0)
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

                // Paint background & ruler
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, Rounding::same(6.0), theme::BG_DARK());
                painter.rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));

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
                    painter.line_segment(
                        [Pos2::new(x, rect.top() + 2.0), Pos2::new(x, rect.bottom() - 2.0)],
                        Stroke::new(1.0_f32, Color32::from_rgb(30, 35, 48)),
                    );
                    painter.text(
                        Pos2::new(x + 2.0, rect.top() + 3.0),
                        egui::Align2::LEFT_TOP,
                        format!("{tick}"),
                        egui::FontId::monospace(10.0),
                        theme::TEXT_MUTED(),
                    );
                    tick = if tick == 1 { step } else { tick + step };
                }

                let draw_diamond = |cx: f32, cy: f32, r: f32, fill: Color32, stroke: Color32| {
                    let pts = vec![
                        Pos2::new(cx, cy - r),
                        Pos2::new(cx + r, cy),
                        Pos2::new(cx, cy + r),
                        Pos2::new(cx - r, cy),
                    ];
                    painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.0_f32, stroke)));
                };

                // Row 0: All Keyframes summary
                let y0 = rect.top() + ruler_h + 4.0;
                let row0 = Rect::from_min_size(Pos2::new(rect.left() + 2.0, y0), Vec2::new(rect.width() - 4.0, row_h - 2.0));
                painter.rect_filled(row0, Rounding::same(3.0), theme::BG_PANEL());
                painter.text(
                    Pos2::new(rect.left() + 8.0, row0.center().y),
                    egui::Align2::LEFT_CENTER,
                    i18n.t("an_all_bones_row"),
                    egui::FontId::proportional(11.0),
                    theme::ACCENT_AMBER(),
                );
                for f in st.all_keyed_frames() {
                    let cx = frame_to_x(f as f32);
                    let sel = st.selected_key == Some(SelectedAnimatorKey::All(f));
                    draw_diamond(
                        cx,
                        row0.center().y,
                        if sel { 6.6 } else { 5.2 },
                        if sel { Color32::WHITE } else { theme::ACCENT_AMBER() },
                        if sel { theme::ACCENT_AMBER() } else { Color32::WHITE },
                    );
                }

                // Row 1: Facial Expressions track
                let y1 = y0 + row_h;
                let row1 = Rect::from_min_size(Pos2::new(rect.left() + 2.0, y1), Vec2::new(rect.width() - 4.0, row_h - 2.0));
                painter.rect_filled(row1, Rounding::same(3.0), Color32::from_rgb(22, 32, 44));
                painter.text(
                    Pos2::new(rect.left() + 8.0, row1.center().y),
                    egui::Align2::LEFT_CENTER,
                    i18n.t("an_facial_track_row"),
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(100, 210, 255),
                );
                for &kf in st.facial_keyframes.keys() {
                    let cx = frame_to_x(kf as f32);
                    let sel = st.selected_key == Some(SelectedAnimatorKey::Facial(kf));
                    draw_diamond(
                        cx,
                        row1.center().y,
                        if sel { 6.4 } else { 5.0 },
                        if sel { Color32::WHITE } else { Color32::from_rgb(80, 200, 255) },
                        if sel { Color32::from_rgb(80, 200, 255) } else { Color32::WHITE },
                    );
                }

                // Row 2+: Per-bone rows
                if keyed_bones.is_empty() && st.facial_keyframes.is_empty() {
                    let y2 = y0 + 2.0 * row_h;
                    painter.text(
                        Pos2::new(track_rect.left() + 10.0, y2 + row_h * 0.5),
                        egui::Align2::LEFT_CENTER,
                        i18n.t("an_dopesheet_empty"),
                        egui::FontId::proportional(11.5),
                        theme::TEXT_MUTED(),
                    );
                } else {
                    for (idx, bname) in keyed_bones.iter().enumerate() {
                        let ry = y0 + (idx + 2) as f32 * row_h;
                        let rrect = Rect::from_min_size(
                            Pos2::new(rect.left() + 2.0, ry),
                            Vec2::new(rect.width() - 4.0, row_h - 2.0),
                        );
                        let is_sel = st.selected_bone.as_deref() == Some(bname.as_str());
                        let fill = if is_sel {
                            theme::ACCENT_BLUE().linear_multiply(0.24)
                        } else if idx % 2 == 0 {
                            Color32::from_rgb(20, 23, 31)
                        } else {
                            Color32::from_rgb(24, 27, 36)
                        };
                        painter.rect_filled(rrect, Rounding::same(2.0), fill);
                        let label_col = if is_sel {
                            theme::ACCENT_GREEN()
                        } else if is_facial_bone(bname) {
                            Color32::from_rgb(130, 205, 250)
                        } else {
                            theme::TEXT_PRIMARY()
                        };
                        painter.text(
                            Pos2::new(rect.left() + 8.0, rrect.center().y),
                            egui::Align2::LEFT_CENTER,
                            bname,
                            egui::FontId::monospace(10.5),
                            label_col,
                        );
                        if let Some(tr) = st.bone_keyframes.get(bname) {
                            for &kf in tr.keys() {
                                let cx = frame_to_x(kf as f32);
                                let key_sel = matches!(
                                    st.selected_key,
                                    Some(SelectedAnimatorKey::Bone { ref bone, frame }) if bone == bname && frame == kf
                                );
                                let dcol = if key_sel {
                                    Color32::WHITE
                                } else if is_sel {
                                    theme::ACCENT_GREEN()
                                } else {
                                    theme::ACCENT_BLUE()
                                };
                                draw_diamond(
                                    cx,
                                    rrect.center().y,
                                    if key_sel { 6.2 } else { 4.8 },
                                    dcol,
                                    if key_sel { theme::ACCENT_AMBER() } else { Color32::WHITE },
                                );
                            }
                        }
                    }
                }

                // Playhead line
                let px = frame_to_x(st.current_frame);
                painter.line_segment(
                    [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
                    Stroke::new(2.0_f32, Color32::from_rgb(245, 92, 92)),
                );
                let head_pts = vec![
                    Pos2::new(px - 5.0, rect.top()),
                    Pos2::new(px + 5.0, rect.top()),
                    Pos2::new(px, rect.top() + 8.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    head_pts,
                    Color32::from_rgb(245, 92, 92),
                    Stroke::NONE,
                ));
            });
    });

    action
}
