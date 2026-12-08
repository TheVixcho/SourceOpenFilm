//! Interactive 3D viewport panels for Viewer, Editor (direct 3D channel gizmos),
//! Animator (13-pin facial overlay & bone handles), and 3D Texture Paint.
//!
//! | Module | Content |
//! | --- | --- |
//! | this file | Editor / Viewer viewport, camera helpers, channel pool sync |
//! | [`chrome`] | viewport frame, toolbar title, popovers, clamped overlay pills |
//! | [`toolbar`] | Editor / Viewer toolbar row, look popover, viewer transport |
//! | [`animator_vp`] | Animator & Face Editor viewport (face pins, joint handles) |
//! | [`paint_vp`] | Composition 3D paint viewport |

mod animator_vp;
mod chrome;
mod paint_vp;
mod toolbar;

use crate::*;
use app::transform_gizmo::{self, Gizmo, Handle as GizmoHandle, Mode as GizmoMode};
use chrome::{ink_dark, ink_light, pill_in, tag_pill};
use theme::{radius, size, space};
use ui_kit::Tone;

/// What the Editor's transform gizmo is attached to.
#[derive(Clone, Copy)]
enum GizmoTarget {
    Channel,
    Light(usize),
    /// Index into the projected bones.
    Bone(usize),
}

impl StudioApp {
    pub(crate) fn draw_viewport_panel(&mut self, ui: &mut egui::Ui, busy: bool, editor_mode: bool) {
        chrome::viewport_frame().show(ui, |ui| {
            let trigger_cycles: bool;
            let (channel_gizmos, loading_channels) = if editor_mode {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| (r.projected_channel_gizmos(), r.loading_channel_names()))
                    .unwrap_or_default()
            } else {
                (Vec::new(), Vec::new())
            };
            let mut switched_channel_id: Option<u64> = None;
            let req_place_at_cam: bool;
            // Active model joints projected last frame (direct bone posing).
            let proj_bones: Vec<viewport3d::ProjectedBone> = if editor_mode {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| r.projected_bones())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|b| {
                        let lo = b.name.to_ascii_lowercase();
                        !(lo.ends_with("_end") || lo.contains("twist") || lo.contains("helper") || lo.contains("iktarget") || lo == "root")
                    })
                    .collect()
            } else {
                Vec::new()
            };
            // IK limbs of the active channel (handles for pinned hands / feet).
            let limb_poses: Vec<viewport3d::LimbPose> = if editor_mode {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| r.active_limb_poses())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            // Custom lights projected to screen, so the user drags a light handle
            // in the viewport instead of typing X/Y/Z in the panel.
            let proj_lights: Vec<viewport3d::ProjectedLight> = if editor_mode {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| r.projected_lights())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            {
                let mut vp = self.viewport_settings.lock().unwrap();
                let tb = toolbar::editor_toolbar(
                    ui,
                    &self.i18n,
                    &mut vp,
                    &mut self.editor,
                    &mut self.show_deadlock_style_bar,
                    self.selected_scene.is_some(),
                    busy,
                    editor_mode,
                );
                trigger_cycles = tb.cycles;
                req_place_at_cam = tb.place_at_cam;

                if let Some(ref err) = vp.load_error {
                    ui_kit::callout(ui, Tone::Danger, Icon::Error, err);
                }

                // The Viewer keeps a playback row under the canvas.
                let transport_h = if editor_mode { 0.0 } else { size::TOOLBAR };
                let avail = ui.available_size();
                let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - transport_h).max(200.0));
                let (rect, response) = ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

                // In the Editor, frame the render to the project aspect
                // (16:9 by default) with letterbox bars so what you see
                // matches what you export.
                let render_rect = if editor_mode {
                    let target_aspect =
                        self.editor.res_w as f32 / self.editor.res_h.max(1) as f32;
                    fit_aspect_rect(rect, target_aspect)
                } else {
                    rect
                };

                // Library cards dropped on the viewport (backgrounds, models, VFX).
                if editor_mode {
                    if let Some(payload) = response.dnd_release_payload::<app::asset_library::LibPayload>() {
                        let at = response
                            .hover_pos()
                            .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                            .and_then(|p| app::background_builder::ray_hit_plane(&vp, render_rect, p, 0.0));
                        self.library.pending_drop = Some(((*payload).clone(), at));
                    }
                }

                // Helper to hit-test Editor 3D channels in screen coordinates.
                let hit_channel_at = |pos: egui::Pos2| -> Option<u64> {
                    if !editor_mode || !render_rect.contains(pos) || channel_gizmos.is_empty() {
                        return None;
                    }
                    let nx = (pos.x - render_rect.left()) / render_rect.width().max(1.0);
                    let ny = (pos.y - render_rect.top()) / render_rect.height().max(1.0);
                    let pad_x = 12.0 / render_rect.width().max(1.0);
                    let pad_y = 12.0 / render_rect.height().max(1.0);
                    let mut best: Option<(bool, f32, u64)> = None;
                    for g in &channel_gizmos {
                        let inside = nx >= g.min_x - pad_x
                            && nx <= g.max_x + pad_x
                            && ny >= g.min_y - pad_y
                            && ny <= g.max_y + pad_y;
                        if !inside {
                            continue;
                        }
                        let prefer_small = !g.is_large_env;
                        let better = match best {
                            None => true,
                            Some((prev_small, prev_d, _)) => {
                                (prefer_small && !prev_small)
                                    || (prefer_small == prev_small && g.depth < prev_d)
                            }
                        };
                        if better {
                            best = Some((prefer_small, g.depth, g.id));
                        }
                    }
                    best.map(|(_, _, id)| id)
                };

                let alt_held = ui.input(|i| i.modifiers.alt);
                let shift_held = ui.input(|i| i.modifiers.shift);

                // ── Transform gizmo (Blender style): the active model in Move mode gets
                // axis arrows, rotation rings and a free-move centre; the selected bone gets
                // the rings (bones pose by turning); a selected point light gets the arrows
                // and the centre. It owns any drag that starts on it.
                let gizmo_target: Option<(GizmoTarget, glam::Vec3, GizmoMode)> = if !editor_mode {
                    None
                } else if self.editor.move_model_mode
                    && self
                        .editor
                        .active_channel_id()
                        .is_some_and(|id| channel_gizmos.iter().any(|g| g.id == id && !g.is_large_env))
                {
                    Some((GizmoTarget::Channel, glam::Vec3::from(self.editor.char_pos), GizmoMode::MoveRotate))
                } else if let Some(i) = self
                    .editor
                    .selected_bone
                    .as_deref()
                    .and_then(|name| proj_bones.iter().position(|b| b.name == name))
                {
                    Some((GizmoTarget::Bone(i), glam::Vec3::from(proj_bones[i].world_pos), GizmoMode::Rotate))
                } else {
                    self.editor
                        .selected_light
                        .filter(|i| proj_lights.iter().any(|l| l.index == *i && !l.is_sun))
                        .and_then(|i| vp.lights.get(i).map(|l| (GizmoTarget::Light(i), glam::Vec3::from(l.pos), GizmoMode::Move)))
                };
                let gizmo = gizmo_target.and_then(|(_, origin, mode)| {
                    // The matrix the last frame was painted with (exact), else the same camera rebuilt.
                    let vpm = self
                        .viewport_renderer
                        .as_ref()
                        .and_then(|r| r.lock().ok())
                        .and_then(|r| r.last_view_proj())
                        .unwrap_or_else(|| {
                            app::background_builder::camera_matrices(&vp, render_rect.width() / render_rect.height().max(1.0)).0
                        });
                    Gizmo::new(vpm, render_rect, origin, mode)
                });
                let gizmo_key = egui::Id::new("editor_gizmo_drag");
                let mut gizmo_drag: Option<GizmoHandle> = ui.data(|d| d.get_temp(gizmo_key)).flatten();
                if response.drag_started_by(egui::PointerButton::Primary) {
                    let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                    gizmo_drag = press.and_then(|p| gizmo.as_ref()?.hit(p));
                }
                if !ui.input(|i| i.pointer.primary_down()) || gizmo.is_none() {
                    gizmo_drag = None;
                }
                if let (Some(handle), Some(g), Some((target, _, _))) = (gizmo_drag, gizmo.as_ref(), gizmo_target) {
                    if let Some(pos) = response.interact_pointer_pos().filter(|_| response.dragged_by(egui::PointerButton::Primary)) {
                        let prev = pos - response.drag_delta();
                        match (target, handle) {
                            (GizmoTarget::Channel, GizmoHandle::Ring(axis)) => {
                                self.editor.char_rot_deg =
                                    transform_gizmo::rotate_euler_deg(self.editor.char_rot_deg, axis, g.drag_rotate(axis, prev, pos));
                            }
                            (GizmoTarget::Channel, _) => {
                                let d = g.drag_move(handle, prev, pos);
                                for k in 0..3 {
                                    self.editor.char_pos[k] += d[k];
                                }
                            }
                            (GizmoTarget::Bone(i), GizmoHandle::Ring(axis)) => {
                                let b = &proj_bones[i];
                                let turn = glam::Quat::from_axis_angle(transform_gizmo::axis(axis), g.drag_rotate(axis, prev, pos));
                                self.editor.rotate_bone_world(&b.name, glam::Quat::from_array(b.world_rot), turn);
                            }
                            (GizmoTarget::Bone(_), _) => {}
                            (GizmoTarget::Light(i), _) => {
                                let d = g.drag_move(handle, prev, pos);
                                if let Some(l) = vp.lights.get_mut(i) {
                                    for k in 0..3 {
                                        l.pos[k] += d[k];
                                    }
                                }
                            }
                        }
                    }
                    ui.ctx().set_cursor_icon(transform_gizmo::cursor_for(handle));
                }
                ui.data_mut(|d| d.insert_temp(gizmo_key, gizmo_drag));
                let gizmo_hover = if gizmo_drag.is_none() {
                    response.hover_pos().and_then(|p| gizmo.as_ref()?.hit(p))
                } else {
                    None
                };
                let gizmo_active = gizmo_drag.is_some();
                let on_gizmo = |p: Option<egui::Pos2>| p.and_then(|p| gizmo.as_ref()?.hit(p)).is_some();

                // ── IK handles: drag a hand / foot whose IK is on, in the camera plane ──
                let ik_handles: Vec<(String, egui::Pos2)> = limb_poses
                    .iter()
                    .filter(|l| self.editor.ik_active_at(&l.id))
                    .filter_map(|l| {
                        let s = l.end_screen?;
                        Some((
                            l.id.clone(),
                            egui::pos2(render_rect.left() + s[0] * render_rect.width(), render_rect.top() + s[1] * render_rect.height()),
                        ))
                    })
                    .collect();
                if editor_mode && !gizmo_active && response.drag_started_by(egui::PointerButton::Primary) {
                    let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                    self.editor.ik_drag = press.and_then(|p| {
                        ik_handles
                            .iter()
                            .filter(|(_, h)| h.distance(p) <= 14.0)
                            .min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p)))
                            .map(|(id, _)| id.clone())
                    });
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.editor.ik_drag = None;
                }
                let ik_drag_active = editor_mode
                    && self.editor.ik_drag.is_some()
                    && response.dragged_by(egui::PointerButton::Primary);
                if ik_drag_active {
                    let d = response.drag_delta();
                    let offset = glam::Vec3::new(vp.pitch.cos() * vp.yaw.sin(), vp.pitch.sin(), vp.pitch.cos() * vp.yaw.cos());
                    let forward = -offset.normalize_or_zero();
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let up = right.cross(forward).normalize_or_zero();
                    let speed = 0.0024 * vp.distance.max(0.5);
                    let world_delta = (right * d.x - up * d.y) * speed;
                    let id = self.editor.ik_drag.clone().unwrap_or_default();
                    let pose = limb_poses.iter().find(|l| l.id == id).cloned();
                    self.editor.move_ik_target(&id, world_delta, pose.as_ref());
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }

                // ── Light handles: drag a light's on-screen dot to move it ──
                let light_handle_at = |pos: egui::Pos2| -> Option<usize> {
                    proj_lights
                        .iter()
                        .map(|l| {
                            let p = egui::pos2(
                                render_rect.left() + l.norm_x * render_rect.width(),
                                render_rect.top() + l.norm_y * render_rect.height(),
                            );
                            (l.index, p.distance(pos))
                        })
                        .filter(|(_, d)| *d <= 15.0)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(i, _)| i)
                };
                if editor_mode
                    && !gizmo_active
                    && !ik_drag_active
                    && self.editor.ik_drag.is_none()
                    && response.drag_started_by(egui::PointerButton::Primary)
                {
                    let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                    if let Some(idx) = press.and_then(light_handle_at) {
                        self.editor.light_drag = Some(idx);
                        self.editor.selected_light = Some(idx);
                    }
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.editor.light_drag = None;
                }
                // Single click on a handle just selects that light.
                if editor_mode && response.clicked_by(egui::PointerButton::Primary) && !on_gizmo(response.interact_pointer_pos()) {
                    if let Some(idx) = response.interact_pointer_pos().and_then(light_handle_at) {
                        self.editor.selected_light = Some(idx);
                    }
                }
                let light_drag_active = editor_mode
                    && self.editor.light_drag.is_some()
                    && response.dragged_by(egui::PointerButton::Primary);
                if light_drag_active {
                    let d = response.drag_delta();
                    let idx = self.editor.light_drag.unwrap_or(0);
                    let is_sun = proj_lights.iter().find(|l| l.index == idx).map(|l| l.is_sun).unwrap_or(false);
                    // Read camera basis before borrowing a light mutably.
                    let (yaw, pitch, dist) = (vp.yaw, vp.pitch, vp.distance);
                    if let Some(light) = vp.lights.get_mut(idx) {
                        if is_sun {
                            // Sun has no position: horizontal drag swings the
                            // azimuth, vertical drag raises / lowers the sun.
                            light.azimuth_deg = (light.azimuth_deg + d.x * 0.35).clamp(-180.0, 180.0);
                            light.elevation_deg = (light.elevation_deg - d.y * 0.25).clamp(5.0, 89.0);
                        } else {
                            // Move the point light in the camera plane, like a bone.
                            let offset = glam::Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos());
                            let forward = -offset.normalize_or_zero();
                            let right = glam::Vec3::new(yaw.cos(), 0.0, -yaw.sin());
                            let up = right.cross(forward).normalize_or_zero();
                            let speed = 0.0024 * dist.max(0.5);
                            let world_delta = right * d.x - up * d.y;
                            light.pos[0] += world_delta.x * speed;
                            light.pos[1] += world_delta.y * speed;
                            light.pos[2] += world_delta.z * speed;
                        }
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }

                // ── Direct bone posing: Shift + drag (or Bones mouse mode) on a joint ──
                let bones_mode = editor_mode && self.editor.mouse_mode == editor::bone_pose::MouseMode::Bones;
                let pose_input = editor_mode && (bones_mode || shift_held);
                let joint_at = |pos: egui::Pos2, radius: f32| -> Option<&viewport3d::ProjectedBone> {
                    proj_bones
                        .iter()
                        .map(|b| {
                            let p = egui::pos2(
                                render_rect.left() + b.norm_x * render_rect.width(),
                                render_rect.top() + b.norm_y * render_rect.height(),
                            );
                            (b, p.distance(pos))
                        })
                        .filter(|(_, d)| *d <= radius)
                        .min_by(|a, b| (a.1 + a.0.depth * 4.0).total_cmp(&(b.1 + b.0.depth * 4.0)))
                        .map(|(b, _)| b)
                };
                if pose_input && !gizmo_active && !ik_drag_active && self.editor.ik_drag.is_none() && self.editor.light_drag.is_none() && response.drag_started_by(egui::PointerButton::Primary) {
                    let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                    self.editor.drag_bone = press
                        .and_then(|p| joint_at(p, if bones_mode { 40.0 } else { 16.0 }))
                        .map(|b| b.name.clone());
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.editor.drag_bone = None;
                }
                if pose_input && response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(b) = response.interact_pointer_pos().and_then(|p| joint_at(p, 16.0)) {
                        self.editor.selected_bone = Some(b.name.clone());
                    }
                }
                let bone_drag_active = ik_drag_active
                    || (editor_mode && self.editor.drag_bone.is_some() && response.dragged_by(egui::PointerButton::Primary));
                if bone_drag_active && !ik_drag_active {
                    let bone = self.editor.drag_bone.clone().unwrap_or_default();
                    if let Some(pb) = proj_bones.iter().find(|b| b.name == bone) {
                        let d = response.drag_delta();
                        let offset = glam::Vec3::new(
                            vp.pitch.cos() * vp.yaw.sin(),
                            vp.pitch.sin(),
                            vp.pitch.cos() * vp.yaw.cos(),
                        );
                        let forward = -offset.normalize_or_zero();
                        let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                        let up = right.cross(forward).normalize_or_zero();
                        let wr = glam::Quat::from_array(pb.world_rot);
                        self.editor.pose_bone_from_drag(&bone, wr, right, up, d.x, d.y);
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }

                let move_drag_active = !gizmo_active && !bone_drag_active && !light_drag_active && editor_mode
                    && response.dragged_by(egui::PointerButton::Primary)
                    && (self.editor.move_model_mode || alt_held);

                // Grabbing any model in Move Mode (or Alt+Drag) immediately selects it!
                if editor_mode
                    && !gizmo_active
                    && (self.editor.move_model_mode || alt_held)
                    && response.drag_started_by(egui::PointerButton::Primary)
                {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some(hit_id) = hit_channel_at(pos) {
                            if self.editor.switch_channel_by_id(hit_id) {
                                switched_channel_id = Some(hit_id);
                            }
                        }
                    }
                }

                // Single click on any 3D model selects its channel instantly (ZERO reload!).
                if editor_mode && !pose_input && response.clicked_by(egui::PointerButton::Primary) && !on_gizmo(response.interact_pointer_pos()) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some(hit_id) = hit_channel_at(pos) {
                            if self.editor.switch_channel_by_id(hit_id) {
                                switched_channel_id = Some(hit_id);
                            }
                        }
                    }
                }

                if move_drag_active {
                    let delta = response.drag_delta();
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let forward = glam::Vec3::new(-vp.yaw.sin(), 0.0, -vp.yaw.cos());
                    let speed = 0.0024 * vp.distance.max(0.5);
                    if shift_held {
                        self.editor.char_pos[0] += right.x * delta.x * speed;
                        self.editor.char_pos[2] += right.z * delta.x * speed;
                        self.editor.char_pos[1] -= delta.y * speed;
                    } else {
                        self.editor.char_pos[0] += right.x * delta.x * speed + forward.x * (-delta.y * speed);
                        self.editor.char_pos[2] += right.z * delta.x * speed + forward.z * (-delta.y * speed);
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if gizmo_active {
                    // Handled above (transform gizmo).
                } else if bone_drag_active {
                    // Handled above (bone posing).
                } else if light_drag_active {
                    // Handled above (light handle drag): don't also orbit the camera.
                } else if response.dragged() && !(bones_mode && response.dragged_by(egui::PointerButton::Primary)) {
                    let delta = response.drag_delta();
                    let pan_btn = if editor_mode && self.editor.move_model_mode {
                        response.dragged_by(egui::PointerButton::Middle)
                            || (shift_held && response.dragged_by(egui::PointerButton::Secondary))
                    } else {
                        response.dragged_by(egui::PointerButton::Secondary)
                            || response.dragged_by(egui::PointerButton::Middle)
                            || shift_held
                    };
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
                        vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.3, 1500.0);
                    }
                }

                // WASD fly-navigation: while the LEFT mouse button is held over the
                // preview, WASD moves the camera target on the view plane and
                // Q/E (or Space/Ctrl) move it vertically. Scales with distance so
                // it stays fast on huge maps. Only active on left-hold so it never
                // fights text fields or other shortcuts.
                let lmb_down = response.dragged_by(egui::PointerButton::Primary)
                    || (response.hovered()
                        && ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)));
                if lmb_down && !ui.ctx().wants_keyboard_input() {
                    let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
                    let speed = (vp.distance.max(1.0) * 1.6) * dt;
                    let (fwd_k, back_k, left_k, right_k, up_k, down_k) = ui.input(|i| {
                        (
                            i.key_down(egui::Key::W),
                            i.key_down(egui::Key::S),
                            i.key_down(egui::Key::A),
                            i.key_down(egui::Key::D),
                            i.key_down(egui::Key::E) || i.key_down(egui::Key::Space),
                            i.key_down(egui::Key::Q) || i.modifiers.ctrl,
                        )
                    });
                    // Ground-plane forward/right derived from yaw (same basis as pan).
                    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                    let forward = glam::Vec3::new(-vp.yaw.sin(), 0.0, -vp.yaw.cos());
                    let mut mv = glam::Vec3::ZERO;
                    if fwd_k { mv += forward; }
                    if back_k { mv -= forward; }
                    if right_k { mv += right; }
                    if left_k { mv -= right; }
                    if up_k { mv.y += 1.0; }
                    if down_k { mv.y -= 1.0; }
                    if mv.length_squared() > 0.0 {
                        let mv = mv.normalize() * speed;
                        vp.pan_x += mv.x;
                        vp.pan_y += mv.y;
                        vp.pan_z += mv.z;
                        ui.ctx().request_repaint();
                    }
                }
                if response.double_clicked() && !(editor_mode && self.editor.move_model_mode) {
                    toolbar::reset_view(&mut vp);
                }

                if let Some(ref renderer_arc) = self.viewport_renderer {
                    if editor_mode && render_rect != rect {
                        ui.painter().rect_filled(rect, radius::SM, theme::BG_DARK());
                    }
                    let renderer = Arc::clone(renderer_arc);
                    let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                        let v = info.viewport_in_pixels();
                        if let Ok(mut guard) = renderer.lock() {
                            guard.paint(
                                painter.gl(),
                                [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                            );
                            // Library map thumbnails captured from the live Editor view.
                            guard.drain_one_capture(painter.gl());
                        }
                    });
                    ui.painter().add(egui::PaintCallback {
                        rect: render_rect,
                        callback: Arc::new(cb),
                    });
                    if editor_mode && response.dnd_hover_payload::<app::asset_library::LibPayload>().is_some() {
                        let dp = ui.painter_at(render_rect);
                        let ok = egui::Stroke::new(2.0_f32, theme::SUCCESS());
                        dp.rect_stroke(render_rect.shrink(2.0), radius::SM, ok);
                        if let Some(p) = response.hover_pos() {
                            dp.circle_stroke(p, space::SM + 2.0, ok);
                            pill_in(
                                ui,
                                render_rect,
                                p + egui::vec2(space::LG, 0.0),
                                egui::Align2::LEFT_CENTER,
                                Some(Icon::Add),
                                &self.i18n.t("lib2_drop_here"),
                                Tone::Success,
                            );
                        }
                    }
                    if editor_mode {
                        // Thin frame around the active 16:9 (or chosen) area.
                        ui.painter().rect_stroke(
                            render_rect,
                            0.0,
                            egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()),
                        );

                        // IK handles on hands / feet whose IK is on.
                        if !ik_handles.is_empty() {
                            let hp = ui.painter_at(render_rect);
                            let hover = response.hover_pos();
                            for (id, p) in &ik_handles {
                                let dragging = self.editor.ik_drag.as_deref() == Some(id.as_str());
                                let hov = hover.map(|h| h.distance(*p) <= 14.0).unwrap_or(false);
                                let col = if dragging { theme::KEYFRAME() } else { theme::ACCENT() };
                                hp.circle_stroke(*p, if hov || dragging { 11.0 } else { 9.0 }, egui::Stroke::new(2.5_f32, col));
                                hp.circle_filled(*p, 3.0, col);
                                if hov && !dragging {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                                }
                            }
                        }
                        // Light handles: a grabbable dot per light with a little
                        // 4-way move cross, so lights are dragged in 3D (Blender
                        // style) instead of typing coordinates.
                        if !proj_lights.is_empty() {
                            let lp = ui.painter_at(render_rect);
                            let hover = response.hover_pos();
                            for l in &proj_lights {
                                let p = egui::pos2(
                                    render_rect.left() + l.norm_x * render_rect.width(),
                                    render_rect.top() + l.norm_y * render_rect.height(),
                                );
                                let dragging = self.editor.light_drag == Some(l.index);
                                let selected = self.editor.selected_light == Some(l.index);
                                let hov = hover.map(|h| h.distance(p) <= 15.0).unwrap_or(false);
                                // The light's own colour (scene data).
                                let col = chrome::data_color(l.color);
                                let ring = if dragging || selected { theme::KEYFRAME() } else { ink_light() };
                                let r = if hov || dragging || selected { 9.0 } else { 7.0 };
                                lp.circle_filled(p, r, col);
                                lp.circle_stroke(p, r, egui::Stroke::new(2.0_f32, ring));
                                // Four little arrowheads around the dot (drag to move);
                                // the selected light gets the full axis gizmo instead.
                                if !selected {
                                    for dir in [egui::vec2(1.0, 0.0), egui::vec2(-1.0, 0.0), egui::vec2(0.0, 1.0), egui::vec2(0.0, -1.0)] {
                                        let tip = p + dir * (r + 9.0);
                                        let base = p + dir * (r + 3.5);
                                        let side = egui::vec2(-dir.y, dir.x) * 3.6;
                                        lp.add(egui::Shape::convex_polygon(
                                            vec![tip, base + side, base - side],
                                            ring,
                                            egui::Stroke::new(0.8_f32, ink_dark(150)),
                                        ));
                                    }
                                }
                                if hov {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                                }
                            }
                        }
                        // Joint handles while posing (Bones mode or Shift held).
                        if pose_input && !proj_bones.is_empty() {
                            let jp = ui.painter_at(render_rect);
                            let hover_joint = response.hover_pos().and_then(|p| joint_at(p, if bones_mode { 40.0 } else { 16.0 })).map(|b| b.name.clone());
                            for b in &proj_bones {
                                let p = egui::pos2(
                                    render_rect.left() + b.norm_x * render_rect.width(),
                                    render_rect.top() + b.norm_y * render_rect.height(),
                                );
                                let sel = self.editor.selected_bone.as_deref() == Some(b.name.as_str());
                                let hov = hover_joint.as_deref() == Some(b.name.as_str());
                                let col = if sel {
                                    theme::KEYFRAME()
                                } else if hov {
                                    ink_light()
                                } else {
                                    theme::with_alpha(theme::SUCCESS(), 204)
                                };
                                jp.circle_filled(p, if sel || hov { 5.0 } else { 3.2 }, col);
                                jp.circle_stroke(p, if sel || hov { 5.5 } else { 3.6 }, egui::Stroke::new(1.0_f32, ink_dark(255)));
                            }
                            if let Some(h) = hover_joint {
                                if let Some(pos) = response.hover_pos() {
                                    pill_in(
                                        ui,
                                        render_rect,
                                        pos + egui::vec2(space::MD, -space::MD),
                                        egui::Align2::LEFT_BOTTOM,
                                        Some(Icon::Skeleton),
                                        &h,
                                        Tone::Neutral,
                                    );
                                }
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                            }
                        }

                        // Video-editor style selection brackets & hover tags on 3D channels.
                        let hovered_id = response.hover_pos().and_then(&hit_channel_at);
                        if !move_drag_active {
                            if let Some(hid) = hovered_id {
                                let is_act = self.editor.active_channel_id() == Some(hid);
                                if self.editor.move_model_mode || alt_held {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                                } else if !is_act {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                            }
                        }

                        let painter = ui.painter_at(render_rect);
                        let active_id = self.editor.active_channel_id();
                        for g in &channel_gizmos {
                            if g.is_large_env {
                                continue;
                            }
                            let is_active = active_id == Some(g.id);
                            let is_hovered = hovered_id == Some(g.id);
                            let show_box = is_hovered
                                || (is_active && (self.editor.move_model_mode || move_drag_active || alt_held));
                            if !show_box {
                                continue;
                            }
                            let ch_idx = self
                                .editor
                                .channels
                                .iter()
                                .position(|c| c.id == g.id)
                                .unwrap_or(0);
                            let col = editor::EditorState::channel_color(ch_idx);
                            let x0 = render_rect.left() + g.min_x * render_rect.width();
                            let y0 = render_rect.top() + g.min_y * render_rect.height();
                            let x1 = render_rect.left() + g.max_x * render_rect.width();
                            let y1 = render_rect.top() + g.max_y * render_rect.height();
                            let box_r = egui::Rect::from_min_max(
                                egui::pos2(x0, y0),
                                egui::pos2(x1.max(x0 + 18.0), y1.max(y0 + 18.0)),
                            );
                            if is_active {
                                let arm = (box_r.width().min(box_r.height()) * 0.22).clamp(8.0, 22.0);
                                let stroke = egui::Stroke::new(2.0_f32, col);
                                // Four crisp corner brackets (video-editor layer frame)
                                painter.line_segment([box_r.left_top(), box_r.left_top() + egui::vec2(arm, 0.0)], stroke);
                                painter.line_segment([box_r.left_top(), box_r.left_top() + egui::vec2(0.0, arm)], stroke);
                                painter.line_segment([box_r.right_top(), box_r.right_top() + egui::vec2(-arm, 0.0)], stroke);
                                painter.line_segment([box_r.right_top(), box_r.right_top() + egui::vec2(0.0, arm)], stroke);
                                painter.line_segment([box_r.left_bottom(), box_r.left_bottom() + egui::vec2(arm, 0.0)], stroke);
                                painter.line_segment([box_r.left_bottom(), box_r.left_bottom() + egui::vec2(0.0, -arm)], stroke);
                                painter.line_segment([box_r.right_bottom(), box_r.right_bottom() + egui::vec2(-arm, 0.0)], stroke);
                                painter.line_segment([box_r.right_bottom(), box_r.right_bottom() + egui::vec2(0.0, -arm)], stroke);
                                // Center pivot crosshair (like video-editor layer anchor)
                                let pc = egui::pos2(
                                    render_rect.left() + g.center_x * render_rect.width(),
                                    render_rect.top() + g.center_y * render_rect.height(),
                                );
                                painter.circle_stroke(pc, 5.0, egui::Stroke::new(1.5_f32, col));
                                painter.line_segment([pc - egui::vec2(8.0, 0.0), pc + egui::vec2(8.0, 0.0)], egui::Stroke::new(1.2_f32, col));
                                painter.line_segment([pc - egui::vec2(0.0, 8.0), pc + egui::vec2(0.0, 8.0)], egui::Stroke::new(1.2_f32, col));
                            } else {
                                painter.rect_stroke(
                                    box_r,
                                    radius::SM,
                                    egui::Stroke::new(1.2_f32, theme::with_alpha(col, 190)),
                                );
                            }
                            let tag_txt = if is_active && (self.editor.move_model_mode || move_drag_active) {
                                format!(
                                    "{}  ({:.2}, {:.2}, {:.2})",
                                    g.name,
                                    self.editor.char_pos[0],
                                    self.editor.char_pos[1],
                                    self.editor.char_pos[2]
                                )
                            } else {
                                g.name.clone()
                            };
                            tag_pill(
                                ui,
                                render_rect,
                                egui::pos2(box_r.center().x, box_r.top() - space::XS),
                                egui::Align2::CENTER_BOTTOM,
                                &tag_txt,
                                col,
                            );
                        }
                    }

                    if let Some(ref g) = gizmo {
                        g.paint(&ui.painter_at(render_rect), gizmo_hover, gizmo_drag);
                        if let Some(h) = gizmo_hover {
                            ui.ctx().set_cursor_icon(transform_gizmo::cursor_for(h));
                        }
                    }

                    // Async loading pills (never block editing or orbiting!)
                    let loading_name = if editor_mode {
                        loading_channels.first().cloned()
                    } else {
                        vp.loading_glb.as_deref().map(chrome::file_name)
                    };
                    let mut status = Vec::new();
                    if let Some(fname) = loading_name {
                        status.push((Some(Icon::Sync), format!("{} {}…", self.i18n.t("vp_loading"), fname), Tone::Warning));
                    }
                    if let Some(ename) = vp.loading_env.as_deref().map(chrome::file_name) {
                        status.push((Some(Icon::Landscape), format!("{} {}…", self.i18n.t("vp_loading_map"), ename), Tone::Accent));
                    }
                    chrome::status_stack(ui, render_rect, &status);

                    let any_channel_has_model = self
                        .editor
                        .channels
                        .iter()
                        .enumerate()
                        .any(|(i, c)| {
                            if i == self.editor.active_channel {
                                self.editor.active_model_glb.is_some()
                            } else {
                                c.glb.is_some()
                            }
                        });
                    if editor_mode
                        && !any_channel_has_model
                        && loading_channels.is_empty()
                        && vp.bg_kind == BackgroundKind::None
                        && vp.loading_env.is_none()
                    {
                        pill_in(
                            ui,
                            render_rect,
                            render_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            Some(Icon::Info),
                            &self.i18n.t("ed_empty_viewport_hint"),
                            Tone::Neutral,
                        );
                    } else if editor_mode {
                        if let Some(ref prev) = self.editor.preview_anim {
                            let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim);
                            let txt = format!(
                                "{}: {}  ({:.1}s / {:.1}s)",
                                self.i18n.t("ed_anim_preview_badge"),
                                short,
                                prev.time,
                                prev.duration
                            );
                            pill_in(
                                ui,
                                render_rect,
                                render_rect.left_top() + egui::vec2(space::SM, space::SM),
                                egui::Align2::LEFT_TOP,
                                Some(Icon::Animation),
                                &txt,
                                Tone::Accent,
                            );
                        }
                    }
                } else {
                    ui.painter().rect_filled(rect, radius::MD, theme::BG_DARK());
                    pill_in(
                        ui,
                        rect,
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        Some(Icon::ViewInAr),
                        &self.i18n.t("vp_empty"),
                        Tone::Neutral,
                    );
                }

                if !editor_mode {
                    toolbar::viewer_transport(ui, &self.i18n, &mut vp);
                }
            }

            if switched_channel_id.is_some() {
                self.preview_glb = self.editor.active_model_glb.clone();
            }
            if req_place_at_cam {
                self.place_active_model_at_camera();
            }

            if trigger_cycles {
                if let Some(sc) = self.selected_scene.clone() {
                    self.render_cycles_rt_snapshot(sc);
                }
            }
        });
    }

    pub(crate) fn focus_camera_on_face(&mut self) {
        let (focus_off, dist) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .and_then(|r| {
                r.face_focus_offset().or_else(|| {
                    r.bone_local_offset("head")
                        .or_else(|| r.bone_local_offset("neck_0"))
                        .map(|o| (o + glam::Vec3::new(0.0, 0.04, 0.04), 0.62))
                })
            })
            .unwrap_or((glam::Vec3::new(0.0, 0.58, 0.04), 0.64));
        let mut vp = self.viewport_settings.lock().unwrap();
        vp.pan_x = focus_off.x;
        vp.pan_y = focus_off.y;
        vp.pan_z = focus_off.z;
        vp.yaw = 0.0;
        vp.pitch = 0.03;
        vp.distance = dist;
        vp.fov_deg = 34.0;
        vp.show_skeleton = false;
    }

    pub(crate) fn focus_camera_on_body(&mut self) {
        let mut vp = self.viewport_settings.lock().unwrap();
        vp.pan_x = 0.0;
        vp.pan_y = 0.0;
        vp.pan_z = 0.0;
        vp.yaw = 0.25;
        vp.pitch = 0.14;
        vp.distance = 2.9;
        vp.fov_deg = 42.0;
    }

    /// Synchronize the persistent multi-channel GPU pool with the Editor's channel list.
    /// Switching active channels NEVER reloads models or resets the camera — only added,
    /// removed, or path-changed channels touch GPU memory!
    pub(crate) fn sync_editor_channel_pool(&mut self) {
        // Projects saved before game-lit maps: their entity layer duplicates the map's props.
        // They get the map's particle models instead, when it has any.
        let redundant = self
            .editor
            .channels
            .iter()
            .find(|c| c.map_entities && c.glb.as_deref().is_some_and(super::map_setup::entities_layer_redundant))
            .and_then(|c| c.glb.clone());
        if let Some(glb) = redundant {
            let replacement = glb.parent().and_then(|dir| {
                let name = dir.file_name()?.to_str()?;
                super::map_setup::map_entities_glb(&dir.join(format!("{name}.glb")))
            });
            self.editor.set_map_entities_layer(replacement);
        }
        // A game-lit map's layer is its particle models (fortune teller, floating book): make sure it is there
        // for projects that picked the map before it was baked.
        if self.editor.bg_kind == BackgroundKind::Env3D {
            if let Some(want) = self.editor.bg_path.as_deref().and_then(super::map_setup::map_entities_glb) {
                let is_particles = want.to_string_lossy().ends_with(".particle_models.glb");
                let have = self.editor.channels.iter().find(|c| c.map_entities).and_then(|c| c.glb.clone());
                if is_particles && have.as_deref() != Some(want.as_path()) {
                    self.editor.set_map_entities_layer(Some(want));
                }
            }
        }
        self.preview_glb = self.editor.active_model_glb.clone();
        let specs = self.editor.channel_model_specs();
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.sync_editor_channel_models(&specs);
            }
        }
    }

    /// Center the Editor orbit camera smoothly on channel `idx` without reloading anything.
    pub(crate) fn focus_camera_on_channel(&mut self, idx: usize) {
        let Some(ch) = self.editor.channels.get(idx) else {
            return;
        };
        let (id, pos, scale) = if idx == self.editor.active_channel {
            (ch.id, self.editor.char_pos, self.editor.char_scale)
        } else {
            (ch.id, ch.char_pos, ch.char_scale)
        };
        let (center, radius) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.channel_world_center_and_radius(id, pos, scale))
            .unwrap_or((glam::Vec3::from(pos) + glam::Vec3::new(0.0, 1.0, 0.0), 1.5));
        let mut vp = self.viewport_settings.lock().unwrap();
        vp.pan_x = center.x;
        vp.pan_y = center.y - 1.0;
        vp.pan_z = center.z;
        vp.distance = if radius > 20.0 {
            (radius * 0.65).clamp(8.0, 120.0)
        } else {
            (radius * 2.5).clamp(1.6, 12.0)
        };
    }

    /// Move the active channel's 3D model directly to the exact center of the current
    /// Editor camera view (without moving the camera lens or view direction!).
    /// Ideal when exploring massive maps like `dl_midtown`: fly to any street/rooftop,
    /// click "Place at Camera", and the character pops dead-center right in front of you.
    pub(crate) fn place_active_model_at_camera(&mut self) {
        let scl = self.editor.char_scale.max(0.02);
        let (local_center, local_radius) = self
            .editor
            .active_channel_id()
            .and_then(|id| {
                self.viewport_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|r| r.channel_local_bounds(id))
            })
            .unwrap_or((glam::Vec3::new(0.0, 1.0, 0.0), 1.2));
        let rot_q = glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            self.editor.char_rot_deg[0].to_radians(),
            self.editor.char_rot_deg[1].to_radians(),
            self.editor.char_rot_deg[2].to_radians(),
        );
        let mut vp = self.viewport_settings.lock().unwrap();
        let (new_pos, new_pan, new_dist) = compute_place_at_camera(
            [vp.pan_x, vp.pan_y, vp.pan_z],
            vp.yaw,
            vp.pitch,
            vp.distance,
            local_center,
            local_radius * scl,
            rot_q,
            scl,
        );
        self.editor.char_pos = new_pos;
        vp.pan_x = new_pan[0];
        vp.pan_y = new_pan[1];
        vp.pan_z = new_pan[2];
        vp.distance = new_dist;
    }
}
