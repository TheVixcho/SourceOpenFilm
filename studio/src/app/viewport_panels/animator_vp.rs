//! Animator & Face Editor viewport: 3D face control pins, joint handles,
//! bone rotation rings, camera framing. One compact toolbar row on top.

use super::chrome::{self, ink_dark, ink_light, pill_in, toolbar_title};
use crate::*;
use app::transform_gizmo::{self, Gizmo, Handle as GizmoHandle, Mode as GizmoMode};
use theme::space;
use ui_kit::Tone;

impl StudioApp {
    /// Interactive 3D viewport tailored for the Animator & Face Editor workspaces:
    /// direct 3D facial control pins on the character's face in Face Editor mode,
    /// clickable joint dots in Pose mode, camera-aware dragging, and auto face framing.
    pub(crate) fn draw_animator_viewport(&mut self, ui: &mut egui::Ui, _bone_basis: &animator::BoneBasisMap) {
        let mut req_focus_face = false;
        let mut req_focus_body = false;

        chrome::viewport_frame().show(ui, |ui| {
            let mut vp = self.viewport_settings.lock().unwrap();
            let in_face_editor = self.animator.sub_tab == AnimatorSubTab::Facial;
            ui_kit::toolbar(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let header_title = if in_face_editor {
                    self.i18n.t("an_tab_facial")
                } else {
                    self.i18n.t("an_title")
                };
                let detail = if let Some(pin_id) = self.animator.active_face_pin {
                    Some(self.i18n.t(AnimatorState::face_pin_label_key(pin_id)))
                } else {
                    self.animator.selected_bone.clone()
                };
                toolbar_title(ui, None, &header_title, detail.as_deref(), chrome::title_width(ui));
                ui_kit::toolbar_divider(ui);

                if ui_kit::icon_toggle_sm(ui, Icon::Face, in_face_editor, &self.i18n.t("an_tab_facial")).clicked() {
                    self.animator.sub_tab = AnimatorSubTab::Facial;
                    self.animator.show_face_pins = true;
                    req_focus_face = true;
                }
                if ui_kit::icon_button_sm(ui, Icon::CenterFocusStrong, &self.i18n.t("an_focus_face")).clicked() {
                    req_focus_face = true;
                }
                if ui_kit::icon_button_sm(ui, Icon::Person, &self.i18n.t("an_focus_body")).clicked() {
                    req_focus_body = true;
                }
                ui_kit::toolbar_divider(ui);

                if let Some(Some(yaw)) = chrome::view_menu(ui, &self.i18n, false) {
                    vp.yaw = yaw;
                    vp.pitch = if yaw >= std::f32::consts::PI { 0.06 } else { 0.04 };
                }
                let v: &mut ViewportSettings = &mut vp;
                chrome::show_menu(
                    ui,
                    &self.i18n,
                    &mut [("vp_grid", &mut v.show_grid), ("vp_autorotate", &mut v.auto_rotate)],
                );
                ui_kit::toolbar_divider(ui);
                // Mode tools: face pins in the Face Editor, joint tools in Pose.
                if in_face_editor {
                    chrome::toggle_sm(ui, &mut self.animator.face_mirror, Icon::SwapHoriz, &self.i18n.t("an_face_mirror"));
                    chrome::toggle_sm(ui, &mut self.animator.show_face_pins, Icon::MyLocation, &self.i18n.t("an_face_pins_toggle"));
                } else {
                    chrome::toggle_sm(ui, &mut vp.show_skeleton, Icon::Skeleton, &self.i18n.t("vp_skeleton"));
                    chrome::toggle_sm(ui, &mut self.animator.show_joint_handles, Icon::Circle, &self.i18n.t("an_vp_handles"));
                    chrome::toggle_sm(ui, &mut self.animator.drag_rotate_bone, Icon::Rotate360, &self.i18n.t("an_vp_drag_bone"));
                }
                ui_kit::toolbar_divider(ui);
                let face_hint = in_face_editor && self.animator.show_face_pins && self.animator.model_glb.is_some();
                chrome::help_button(ui, &self.i18n, if face_hint { "an_face_vp_hint" } else { "an_vp_hint" });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_mode_menu(ui, "animator_vp", &mut vp.render_mode, RenderMode::ALL, &self.i18n);
                });
            });

            let avail = ui.available_size();
            let canvas_size = egui::vec2(avail.x.max(240.0), avail.y.max(200.0));
            let (rect, response) =
                ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

            // Collect projected bones + 3D Face Editor control pins from the last rendered frame.
            let (proj_bones, proj_face_pins, face_basis) = self
                .viewport_renderer
                .as_ref()
                .and_then(|r| r.lock().ok())
                .map(|r| (r.projected_bones(), r.projected_face_pins(), r.face_screen_basis()))
                .unwrap_or_default();

            let face_pins_active = in_face_editor
                && self.animator.show_face_pins
                && self.animator.model_glb.is_some()
                && !proj_face_pins.is_empty();

            // Map each projected 3D face pin to canvas coordinates
            let pin_screen: Vec<(&'static str, Option<&'static str>, FacePinGroup, egui::Pos2, egui::Pos2, f32)> =
                if face_pins_active {
                    proj_face_pins
                        .iter()
                        .map(|p| {
                            let cur = egui::pos2(
                                rect.left() + p.norm_x * rect.width(),
                                rect.top() + p.norm_y * rect.height(),
                            );
                            let rest = egui::pos2(
                                rect.left() + p.rest_norm_x * rect.width(),
                                rect.top() + p.rest_norm_y * rect.height(),
                            );
                            (p.id, p.mirror_id, p.group, cur, rest, p.depth)
                        })
                        .collect()
                } else {
                    Vec::new()
                };

            let find_nearest_face_pin = |pt: egui::Pos2| -> Option<&'static str> {
                pin_screen
                    .iter()
                    .filter(|(_, _, _, pos, _, _)| pos.distance(pt) <= 16.0)
                    .min_by(|(_, _, _, a, _, da), (_, _, _, b, _, db)| {
                        let sa = a.distance(pt) + da * 3.0;
                        let sb = b.distance(pt) + db * 3.0;
                        sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(id, _, _, _, _, _)| *id)
            };

            // Release latched 3D face pin when primary button is not held
            if !ui.input(|i| i.pointer.primary_down()) {
                self.animator.active_face_pin = None;
            }

            // Right-click a 3D face pin to reset ONLY that feature cleanly!
            if face_pins_active && response.secondary_clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some(pid) = find_nearest_face_pin(pos) {
                        self.animator.reset_face_pin(pid);
                    }
                }
            }

            // Latch a 3D face pin when starting a primary drag on top of it
            if face_pins_active && response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(start_pos) = response.interact_pointer_pos() {
                    if let Some(pid) = find_nearest_face_pin(start_pos) {
                        self.animator.active_face_pin = Some(pid);
                        // Opening a face part in the side panel keeps the grid in sync
                        // with whatever point the user grabbed on the 3D face.
                        if let Some(cat) = animator::FaceCategory::from_pin_id(pid) {
                            self.animator.active_face_category = Some(cat);
                        }
                        self.animator.push_undo();
                    }
                }
            }

            // A plain left-click on a 3D face point (no drag) just opens that part's
            // sliders in the side panel — the simplest way for non-3D users to find
            // the controls for the exact feature they clicked.
            if face_pins_active && response.clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some(pid) = find_nearest_face_pin(pos) {
                        if let Some(cat) = animator::FaceCategory::from_pin_id(pid) {
                            self.animator.active_face_category = Some(cat);
                        }
                    }
                }
            }

            let visible_joints: Vec<(String, egui::Pos2, f32, bool, bool)> = if !face_pins_active {
                let mut v: Vec<_> = proj_bones
                    .iter()
                    .filter(|pb| {
                        let lo = pb.name.to_lowercase();
                        if lo.ends_with("_end") || lo.contains("twist") || lo.contains("helper") || lo.contains("iktarget") {
                            return self.animator.selected_bone.as_deref() == Some(pb.name.as_str());
                        }
                        match self.animator.sub_tab {
                            AnimatorSubTab::Facial => {
                                is_facial_bone(&pb.name)
                                    || self.animator.selected_bone.as_deref() == Some(pb.name.as_str())
                            }
                            AnimatorSubTab::Pose | AnimatorSubTab::Library => {
                                let grp = self.animator.active_body_part.unwrap_or(AnimatorBoneGroup::All);
                                matches_animator_bone_group(&pb.name, grp)
                                    || self.animator.selected_bone.as_deref() == Some(pb.name.as_str())
                            }
                        }
                    })
                    .map(|pb| {
                        let pos = egui::pos2(
                            rect.left() + pb.norm_x * rect.width(),
                            rect.top() + pb.norm_y * rect.height(),
                        );
                        let is_sel = self.animator.selected_bone.as_deref() == Some(pb.name.as_str());
                        let is_keyed = self
                            .animator
                            .bone_keyframes
                            .get(&pb.name)
                            .map(|m| !m.is_empty())
                            .unwrap_or(false);
                        (pb.name.clone(), pos, pb.depth, is_sel, is_keyed)
                    })
                    .collect();
                v.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
                v
            } else {
                Vec::new()
            };

            // Rotation rings on the selected bone (Blender style): drag a ring to turn the bone
            // about that world axis. They own any drag that starts on them.
            let bone_gizmo = if face_pins_active {
                None
            } else {
                self.animator.selected_bone.as_deref().and_then(|name| {
                    let b = proj_bones.iter().find(|b| b.name == name)?;
                    let vpm = self.viewport_renderer.as_ref()?.lock().ok()?.last_view_proj()?;
                    let g = Gizmo::new(vpm, rect, glam::Vec3::from(b.world_pos), GizmoMode::Rotate)?;
                    Some((b.name.clone(), b.world_rot, g))
                })
            };
            let an_gizmo_key = egui::Id::new("animator_gizmo_drag");
            let mut an_gizmo_drag: Option<GizmoHandle> = ui.data(|d| d.get_temp(an_gizmo_key)).flatten();
            if response.drag_started_by(egui::PointerButton::Primary) {
                let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                an_gizmo_drag = press.and_then(|p| bone_gizmo.as_ref()?.2.hit(p));
                if an_gizmo_drag.is_some() {
                    self.animator.push_undo();
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) || bone_gizmo.is_none() {
                an_gizmo_drag = None;
            }
            if let (Some(handle), Some((name, wr, g))) = (an_gizmo_drag, bone_gizmo.as_ref()) {
                if let (GizmoHandle::Ring(axis), Some(pos)) =
                    (handle, response.interact_pointer_pos().filter(|_| response.dragged_by(egui::PointerButton::Primary)))
                {
                    let prev = pos - response.drag_delta();
                    let turn = glam::Quat::from_axis_angle(transform_gizmo::axis(axis), g.drag_rotate(axis, prev, pos));
                    self.animator.rotate_bone_world(name, glam::Quat::from_array(*wr), turn);
                }
                ui.ctx().set_cursor_icon(transform_gizmo::cursor_for(handle));
            }
            ui.data_mut(|d| d.insert_temp(an_gizmo_key, an_gizmo_drag));
            let an_gizmo_hover = if an_gizmo_drag.is_none() {
                response.hover_pos().and_then(|p| bone_gizmo.as_ref()?.2.hit(p))
            } else {
                None
            };
            let on_bone_gizmo = an_gizmo_drag.is_some()
                || response.interact_pointer_pos().and_then(|p| bone_gizmo.as_ref()?.2.hit(p)).is_some();

            // Click near a joint dot to select that bone directly on the 3D character (Pose mode)
            if !face_pins_active && self.animator.show_joint_handles && response.clicked() && !on_bone_gizmo {
                if let Some(click_pos) = response.interact_pointer_pos() {
                    if let Some((best_name, _, _, _, _)) = visible_joints
                        .iter()
                        .filter(|(_, p, _, _, _)| p.distance(click_pos) <= 13.0)
                        .min_by(|(_, a, da, _, _), (_, b, db, _, _)| {
                            let sa = a.distance(click_pos) + da * 4.0;
                            let sb = b.distance(click_pos) + db * 4.0;
                            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                        })
                    {
                        self.animator.selected_bone = Some(best_name.clone());
                        if let Some(part) = body_part_of_bone(best_name) {
                            self.animator.active_body_part = Some(part);
                        }
                    }
                }
            }

            let alt_held = ui.input(|i| i.modifiers.alt);
            let shift_held = ui.input(|i| i.modifiers.shift);
            // Direct bone posing like the Editor: Shift + drag a joint (or the
            // "drag bone" toggle / Alt) to select it and spin it on screen.
            let pose_input = !face_pins_active && (self.animator.drag_rotate_bone || shift_held || alt_held);

            // Helper: nearest visible joint to a screen point, favouring front joints.
            let joint_at = |pt: egui::Pos2, radius: f32| -> Option<String> {
                visible_joints
                    .iter()
                    .filter(|(_, p, _, _, _)| p.distance(pt) <= radius)
                    .min_by(|(_, a, da, _, _), (_, b, db, _, _)| {
                        let sa = a.distance(pt) + da * 4.0;
                        let sb = b.distance(pt) + db * 4.0;
                        sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(name, _, _, _, _)| name.clone())
            };

            // Latch the joint under the cursor when a posing drag begins, and
            // select it so the side-panel inspector follows the 3D selection.
            if pose_input && an_gizmo_drag.is_none() && response.drag_started_by(egui::PointerButton::Primary) {
                let press = response.interact_pointer_pos();
                if let Some(name) = press.and_then(|p| joint_at(p, 22.0)) {
                    self.animator.drag_bone = Some(name.clone());
                    // Keep the side-panel grid in sync with the joint grabbed in 3D.
                    if let Some(part) = body_part_of_bone(&name) {
                        self.animator.active_body_part = Some(part);
                    }
                    self.animator.selected_bone = Some(name);
                    self.animator.push_undo();
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.animator.drag_bone = None;
            }

            let bone_drag_active = self.animator.active_face_pin.is_none()
                && an_gizmo_drag.is_none()
                && self.animator.drag_bone.is_some()
                && response.dragged_by(egui::PointerButton::Primary);

            if let Some(pin_id) = self.animator.active_face_pin {
                if response.dragged_by(egui::PointerButton::Primary) {
                    let delta = response.drag_delta();
                    let denom = (face_basis.face_norm_scale * rect.width().min(rect.height())).max(28.0);
                    let dx_face = (delta.x * face_basis.right_x + delta.y * face_basis.right_y) / denom;
                    let dy_face = (delta.x * face_basis.up_x + delta.y * face_basis.up_y) / denom;
                    if dx_face.abs() > 1e-5 || dy_face.abs() > 1e-5 {
                        self.animator.apply_face_pin_drag(pin_id, dx_face, dy_face);
                    }
                }
            } else if bone_drag_active {
                let delta = response.drag_delta();
                if let Some(bone) = self.animator.drag_bone.clone() {
                    // Camera basis for a trackball-feel screen drag.
                    let offset = glam::Vec3::new(
                        vp.pitch.cos() * vp.yaw.sin(),
                        vp.pitch.sin(),
                        vp.pitch.cos() * vp.yaw.cos(),
                    );
                    let forward = -offset.normalize_or_zero();
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let up = right.cross(forward).normalize_or_zero();
                    let wr = proj_bones
                        .iter()
                        .find(|b| b.name == bone)
                        .map(|b| glam::Quat::from_array(b.world_rot))
                        .unwrap_or(glam::Quat::IDENTITY);
                    self.animator.pose_bone_from_drag(&bone, wr, right, up, delta.x, delta.y);
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if an_gizmo_drag.is_some() {
                // Handled above (bone rotation rings).
            } else if response.dragged() {
                let delta = response.drag_delta();
                let pan_btn = response.dragged_by(egui::PointerButton::Secondary)
                    || response.dragged_by(egui::PointerButton::Middle);
                if pan_btn {
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let dx = -delta.x * 0.003 * vp.distance;
                    vp.pan_x += right.x * dx;
                    vp.pan_z += right.z * dx;
                    vp.pan_y += delta.y * 0.003 * vp.distance;
                } else {
                    vp.yaw -= delta.x * 0.012;
                    vp.pitch = (vp.pitch + delta.y * 0.012).clamp(-1.35, 1.35);
                }
            }
            if response.hovered() {
                let scroll = ui.input(|i| i.raw_scroll_delta.y);
                if scroll.abs() > 0.1 {
                    vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.22, 1500.0);
                }
            }
            if response.double_clicked() {
                if in_face_editor {
                    req_focus_face = true;
                } else {
                    req_focus_body = true;
                }
            }

            let loading_name = vp
                .loading_glb
                .as_ref()
                .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));
            drop(vp);

            if let Some(ref renderer_arc) = self.viewport_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });

                // Interactive 3D Face Control Points overlay (Face Editor mode)
                if face_pins_active {
                    let painter = ui.painter_at(rect);
                    let hover_pos = response.hover_pos();
                    let hovered_pin_id = self
                        .animator
                        .active_face_pin
                        .or_else(|| hover_pos.and_then(find_nearest_face_pin));
                    let mirrored_highlight = if self.animator.face_mirror {
                        hovered_pin_id.and_then(|hid| {
                            pin_screen
                                .iter()
                                .find(|(id, _, _, _, _, _)| *id == hid)
                                .and_then(|(_, mid, _, _, _, _)| *mid)
                        })
                    } else {
                        None
                    };

                    // Subtle rig guide connectors (eyebrow arches + mouth contour)
                    let pos_of = |target: &str| -> Option<egui::Pos2> {
                        pin_screen
                            .iter()
                            .find(|(id, _, _, _, _, _)| *id == target)
                            .map(|(_, _, _, p, _, _)| *p)
                    };
                    let guide_pairs = [
                        ("brow_in_l", "brow_out_l", theme::with_alpha(pin_color(FacePinGroup::Brow), 110)),
                        ("brow_in_r", "brow_out_r", theme::with_alpha(pin_color(FacePinGroup::Brow), 110)),
                        ("mouth_l", "upper_lip", theme::with_alpha(pin_color(FacePinGroup::Mouth), 110)),
                        ("mouth_r", "upper_lip", theme::with_alpha(pin_color(FacePinGroup::Mouth), 110)),
                        ("mouth_l", "jaw", theme::with_alpha(pin_color(FacePinGroup::Jaw), 75)),
                        ("mouth_r", "jaw", theme::with_alpha(pin_color(FacePinGroup::Jaw), 75)),
                    ];
                    for (a_id, b_id, col) in guide_pairs {
                        if let (Some(a), Some(b)) = (pos_of(a_id), pos_of(b_id)) {
                            if rect.contains(a) && rect.contains(b) {
                                painter.line_segment([a, b], egui::Stroke::new(1.25_f32, col));
                            }
                        }
                    }

                    let mut hovered_pin_pos: Option<egui::Pos2> = None;
                    for (id, _, group, pos, rest, _) in &pin_screen {
                        if !rect.contains(*pos) {
                            continue;
                        }
                        let base_col = pin_color(*group);
                        let is_active = self.animator.active_face_pin == Some(*id);
                        let is_hover = hovered_pin_id == Some(*id);
                        let is_mirror_hi = mirrored_highlight == Some(*id);
                        // Pins of the face part currently open in the side panel glow,
                        // so the grid selection and the 3D face stay linked.
                        let is_cat_hi = self.animator.active_face_category.is_some()
                            && animator::FaceCategory::from_pin_id(id)
                                == self.animator.active_face_category;
                        if is_hover {
                            hovered_pin_pos = Some(*pos);
                        }

                        if is_cat_hi && !is_active && !is_hover {
                            painter.circle_stroke(
                                *pos,
                                8.5,
                                egui::Stroke::new(1.4_f32, theme::with_alpha(base_col, 230)),
                            );
                        }

                        // Subtle displacement tether from neutral anchor to current posed pin
                        if pos.distance(*rest) > 2.5 {
                            painter.line_segment(
                                [*rest, *pos],
                                egui::Stroke::new(1.3_f32, theme::with_alpha(base_col, 190)),
                            );
                            painter.circle_filled(*rest, 2.2, theme::with_alpha(base_col, 115));
                        }

                        if *group == FacePinGroup::Gaze {
                            // Crisp gaze reticle ring
                            let ring_r = if is_active || is_hover { 10.5 } else { 8.5 };
                            painter.circle_stroke(
                                *pos,
                                ring_r,
                                egui::Stroke::new(1.8_f32, if is_active { ink_light() } else { base_col }),
                            );
                            painter.circle_filled(*pos, 3.2, base_col);
                        } else {
                            let r = if is_active {
                                7.2
                            } else if is_hover || is_mirror_hi {
                                6.2
                            } else {
                                4.8
                            };
                            if is_active || is_hover || is_mirror_hi {
                                painter.circle_stroke(
                                    *pos,
                                    r + 3.0,
                                    egui::Stroke::new(1.4_f32, theme::with_alpha(ink_light(), 180)),
                                );
                            }
                            painter.circle_filled(*pos, r, base_col);
                            painter.circle_stroke(
                                *pos,
                                r,
                                egui::Stroke::new(
                                    1.4_f32,
                                    if is_active || is_hover {
                                        ink_light()
                                    } else {
                                        ink_dark(200)
                                    },
                                ),
                            );
                        }
                    }

                    // Floating HUD tooltip for the hovered or active 3D face pin
                    if let (Some(hid), Some(hpos)) = (hovered_pin_id, hovered_pin_pos) {
                        let name = self.i18n.t(AnimatorState::face_pin_label_key(hid));
                        let hint = self.i18n.t(AnimatorState::face_pin_hint_key(hid));
                        let txt = format!("{name}  ·  {hint}");
                        let col = pin_screen
                            .iter()
                            .find(|(id, ..)| *id == hid)
                            .map(|(_, _, g, ..)| pin_color(*g))
                            .unwrap_or_else(theme::ACCENT);
                        chrome::tag_pill(
                            ui,
                            rect,
                            hpos + egui::vec2(space::MD, -space::MD),
                            egui::Align2::LEFT_BOTTOM,
                            &txt,
                            col,
                        );
                    }
                } else if self.animator.show_joint_handles && self.animator.model_glb.is_some() {
                    // Draw interactive 2D joint handles over the 3D viewport (Pose mode)
                    let painter = ui.painter_at(rect);
                    let hover_pos = response.hover_pos();
                    let mut hovered_joint: Option<(String, egui::Pos2)> = None;
                    let mut best_hover_d = 13.0_f32;

                    for (bname, pos, _depth, is_sel, is_keyed) in &visible_joints {
                        if !rect.contains(*pos) {
                            continue;
                        }
                        if let Some(hp) = hover_pos {
                            let d = pos.distance(hp);
                            if d < best_hover_d {
                                best_hover_d = d;
                                hovered_joint = Some((bname.clone(), *pos));
                            }
                        }
                        let is_face = is_facial_bone(bname);
                        let (r, fill, stroke) = if *is_sel {
                            (6.0, theme::SUCCESS(), ink_light())
                        } else if *is_keyed {
                            (4.5, theme::KEYFRAME(), ink_light())
                        } else if is_face {
                            (4.2, pin_color(FacePinGroup::Brow), ink_dark(180))
                        } else {
                            (3.3, theme::with_alpha(theme::WARNING(), 185), ink_dark(160))
                        };
                        painter.circle_filled(*pos, r, fill);
                        painter.circle_stroke(*pos, r, egui::Stroke::new(1.2_f32, stroke));
                    }

                    if let Some((hname, hpos)) = hovered_joint {
                        pill_in(
                            ui,
                            rect,
                            hpos + egui::vec2(space::MD, -space::MD),
                            egui::Align2::LEFT_BOTTOM,
                            Some(Icon::Skeleton),
                            &hname,
                            Tone::Neutral,
                        );
                    }
                }

                if let Some((_, _, ref g)) = bone_gizmo {
                    g.paint(&ui.painter_at(rect), an_gizmo_hover, an_gizmo_drag);
                    if let Some(h) = an_gizmo_hover {
                        ui.ctx().set_cursor_icon(transform_gizmo::cursor_for(h));
                    }
                }

                if let Some(fname) = loading_name {
                    let txt = format!("{} {}…", self.i18n.t("vp_loading"), fname);
                    pill_in(ui, rect, rect.center(), egui::Align2::CENTER_CENTER, Some(Icon::Sync), &txt, Tone::Warning);
                } else if self.animator.model_glb.is_none() {
                    pill_in(
                        ui,
                        rect,
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        Some(Icon::Person),
                        &self.i18n.t("an_empty_model"),
                        Tone::Neutral,
                    );
                }
            }
        });

        if req_focus_face {
            self.focus_camera_on_face();
        } else if req_focus_body {
            self.focus_camera_on_body();
        }
    }
}

/// Identity colour of a face-pin group (theme categorical palette).
fn pin_color(group: FacePinGroup) -> egui::Color32 {
    match group {
        FacePinGroup::Brow => theme::categorical(5),
        FacePinGroup::Eyelid => theme::categorical(6),
        FacePinGroup::Gaze => theme::categorical(2),
        FacePinGroup::Cheek => theme::categorical(3),
        FacePinGroup::Mouth => theme::categorical(1),
        FacePinGroup::Jaw => theme::categorical(7),
    }
}
