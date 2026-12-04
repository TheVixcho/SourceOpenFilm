//! Interactive 3D viewport panels for Viewer, Editor (direct 3D channel gizmos),
//! Animator (13-pin facial overlay & bone handles), and 3D Texture Paint.

use crate::*;
use app::transform_gizmo::{self, Gizmo, Handle as GizmoHandle, Mode as GizmoMode};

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
        theme::card_frame().show(ui, |ui| {
            let mut trigger_cycles = false;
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
            let mut req_place_at_cam = false;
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
                ui.horizontal(|ui| {
                    ui.strong(egui::RichText::new(self.i18n.t("vp_title")).color(theme::ACCENT_AMBER()));
                    if editor_mode {
                        if let Some(ch) = self.editor.channels.get(self.editor.active_channel) {
                            let col = editor::EditorState::channel_color(self.editor.active_channel);
                            ui.label(egui::RichText::new(format!("· {}", ch.name)).strong().color(col));
                        }
                        if let Some(ref p) = self.editor.active_model_glb {
                            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                            ui.label(egui::RichText::new(format!("({})", name)).small().color(theme::TEXT_MUTED()));
                        }
                    } else if let Some(ref p) = vp.loaded_glb {
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                        ui.label(egui::RichText::new(format!("· {}", name)).color(theme::TEXT_MUTED()));
                    }
                });

                // Toolbar: wraps on narrow windows instead of overflowing; camera
                // presets and display toggles live in dropdown menus.
                ui.horizontal_wrapped(|ui| {
                    let ctx = ui.ctx().clone();
                    let view_btn = icons::button(&ctx, Icon::Videocam, &self.i18n.t("vp_view_menu"));
                    egui::menu::menu_custom_button(ui, view_btn, |ui| {
                        ui.set_min_width(170.0);
                        if ui.add(icons::button(&ctx, Icon::Refresh, &self.i18n.t("vp_reset"))).clicked() {
                            vp.yaw = 0.45;
                            vp.pitch = 0.18;
                            vp.pan_x = 0.0;
                            vp.pan_y = 0.0;
                            vp.pan_z = 0.0;
                            ui.close_menu();
                        }
                        ui.separator();
                        for (key, yaw) in [
                            ("vp_front", 0.0_f32),
                            ("vp_side", std::f32::consts::FRAC_PI_2),
                            ("vp_back", std::f32::consts::PI),
                        ] {
                            if ui.button(self.i18n.t(key)).clicked() {
                                vp.yaw = yaw;
                                vp.pitch = 0.15;
                                ui.close_menu();
                            }
                        }
                    });
                    let show_btn = icons::button(&ctx, Icon::Visibility, &self.i18n.t("vp_show_menu"));
                    egui::menu::menu_custom_button(ui, show_btn, |ui| {
                        ui.set_min_width(170.0);
                        ui.checkbox(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
                        ui.checkbox(&mut vp.show_skeleton, self.i18n.t("vp_skeleton"));
                        ui.checkbox(&mut vp.show_grid, self.i18n.t("vp_grid"));
                    });
                    if editor_mode {
                        ui.separator();
                        if ui
                            .add(icons::small_button(&ctx, Icon::CenterFocusStrong, &self.i18n.t("ed_place_at_cam_btn")))
                            .on_hover_text(self.i18n.t("ed_place_at_cam_hint"))
                            .clicked()
                        {
                            req_place_at_cam = true;
                        }
                        if ui
                            .add(icons::small_toggle_button(
                                &ctx,
                                self.editor.move_model_mode,
                                Icon::OpenWith,
                                &self.i18n.t("ed_move_3d_btn"),
                            ))
                            .on_hover_text(self.i18n.t("ed_move_3d_hint"))
                            .clicked()
                        {
                            self.editor.move_model_mode = !self.editor.move_model_mode;
                        }
                        let bones_mode = self.editor.mouse_mode == editor::bone_pose::MouseMode::Bones;
                        let (mm_icon, mm_lbl) = if bones_mode {
                            (Icon::AccessibilityNew, self.i18n.t("ed_mouse_bones"))
                        } else {
                            (Icon::Videocam, self.i18n.t("ed_mouse_camera"))
                        };
                        if ui
                            .add(icons::small_toggle_button(&ctx, bones_mode, mm_icon, &mm_lbl))
                            .on_hover_text(self.i18n.t("ed_mouse_mode_tip"))
                            .clicked()
                        {
                            self.editor.mouse_mode = if bones_mode {
                                editor::bone_pose::MouseMode::Camera
                            } else {
                                editor::bone_pose::MouseMode::Bones
                            };
                        }
                        if ui
                            .add(icons::small_toggle_button(
                                &ctx,
                                self.editor.bone_limits,
                                Icon::Key,
                                &self.i18n.t("ed_bone_limits_btn"),
                            ))
                            .on_hover_text(self.i18n.t("ed_bone_limits_tip"))
                            .clicked()
                        {
                            self.editor.bone_limits = !self.editor.bone_limits;
                        }
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    let ctx = ui.ctx().clone();
                    render_mode_menu(ui, "main_vp", &mut vp.render_mode, RenderMode::ALL, &self.i18n);
                    if matches!(vp.render_mode, RenderMode::Deadlock | RenderMode::Stylized) {
                        ui.separator();
                        let style_lbl = if vp.render_mode == RenderMode::Stylized {
                            self.i18n.t("st_style_btn")
                        } else {
                            self.i18n.t("dl_style_btn")
                        };
                        if ui.add(icons::small_toggle_button(&ctx, self.show_deadlock_style_bar, Icon::Tune, &style_lbl)).clicked() {
                            self.show_deadlock_style_bar = !self.show_deadlock_style_bar;
                        }
                    }
                    if self.selected_scene.is_some() {
                        ui.separator();
                        if ui
                            .add_enabled(!busy, icons::accent_button(&ctx, Icon::AutoAwesome, &self.i18n.t("vp_btn_cycles_rt")))
                            .clicked()
                        {
                            trigger_cycles = true;
                        }
                    }
                });

                if vp.render_mode == RenderMode::Stylized && self.show_deadlock_style_bar {
                    stylized_style_bar(ui, &mut vp.stylized_style, &self.i18n);
                }
                if vp.render_mode == RenderMode::Deadlock && self.show_deadlock_style_bar {
                    egui::Frame::none()
                        .fill(theme::BG_DARK())
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                        .rounding(egui::Rounding::same(5.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(self.i18n.t("dl_shadow_tint")).small());
                                ui.color_edit_button_rgb(&mut vp.deadlock_style.shadow_tint);
                                ui.separator();
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.ramp_softness)
                                        .prefix(format!("{} ", self.i18n.t("dl_ramp_short")))
                                        .speed(0.01)
                                        .range(0.05..=0.90),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.rim_intensity)
                                        .prefix(format!("{} ", self.i18n.t("dl_rim_short")))
                                        .speed(0.02)
                                        .range(0.0..=2.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.spec_cutoff)
                                        .prefix(format!("{} ", self.i18n.t("dl_spec_short")))
                                        .speed(0.01)
                                        .range(0.05..=0.95),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.outline_strength)
                                        .prefix(format!("{} ", self.i18n.t("dl_outline_short")))
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.bloom_strength)
                                        .prefix(format!("{} ", self.i18n.t("dl_bloom_short")))
                                        .speed(0.01)
                                        .range(0.0..=0.80),
                                );
                                ui.separator();
                                ui.checkbox(&mut vp.deadlock_style.ssao_enabled, "SSAO");
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.ao_strength)
                                        .prefix(format!("{} ", self.i18n.t("dl_ao_short")))
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut vp.deadlock_style.exposure_ev)
                                        .prefix(format!("{} ", self.i18n.t("dl_exposure_short")))
                                        .speed(0.02)
                                        .range(-3.0..=3.0),
                                );
                                ui.separator();
                                for (pid, pkey) in [
                                    ("classic", "dl_preset_classic"),
                                    ("hideout_warm", "dl_preset_hideout"),
                                    ("noir_comic", "dl_preset_noir"),
                                ] {
                                    if ui.button(self.i18n.t(pkey)).clicked() {
                                        vp.deadlock_style = DeadlockStyle::preset(pid);
                                    }
                                }
                            });
                        });
                }

                if !editor_mode {
                    ui.horizontal(|ui| {
                        let play_lbl = if vp.playing {
                            self.i18n.t("vp_pause")
                        } else {
                            self.i18n.t("vp_play")
                        };
                        if ui.add(theme::primary_button(&play_lbl)).clicked() {
                            vp.playing = !vp.playing;
                        }
                        ui.label(self.i18n.t("vp_speed"));
                        for spd in [0.25_f32, 0.5, 1.0, 1.5] {
                            ui.selectable_value(&mut vp.speed, spd, format!("{}x", spd));
                        }
                        ui.separator();
                        let dur = vp.anim_duration.max(0.01);
                        ui.add(
                            egui::Slider::new(&mut vp.current_time, 0.0..=dur)
                                .suffix("s")
                                .max_decimals(2),
                        );
                    });
                }

                if let Some(ref err) = vp.load_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, err);
                }

                let avail = ui.available_size();
                let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - 22.0).max(200.0));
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
                    vp.yaw = 0.45;
                    vp.pitch = 0.18;
                    vp.pan_x = 0.0;
                    vp.pan_y = 0.0;
                    vp.pan_z = 0.0;
                }

                if let Some(ref renderer_arc) = self.viewport_renderer {
                    if editor_mode && render_rect != rect {
                        ui.painter().rect_filled(rect, 4.0, theme::BG_DARK());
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
                        dp.rect_stroke(render_rect.shrink(2.0), 4.0, egui::Stroke::new(2.0_f32, theme::ACCENT_GREEN()));
                        if let Some(p) = response.hover_pos() {
                            dp.circle_stroke(p, 10.0, egui::Stroke::new(2.0_f32, theme::ACCENT_GREEN()));
                            dp.text(p + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, self.i18n.t("lib2_drop_here"), crate::theme::font_body(), theme::ACCENT_GREEN());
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
                                let col = if dragging { theme::ACCENT_AMBER() } else { theme::ACCENT_BLUE() };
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
                                let col = egui::Color32::from_rgb(
                                    (l.color[0] * 255.0) as u8,
                                    (l.color[1] * 255.0) as u8,
                                    (l.color[2] * 255.0) as u8,
                                );
                                let ring = if dragging || selected {
                                    theme::ACCENT_AMBER()
                                } else {
                                    egui::Color32::WHITE
                                };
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
                                            egui::Stroke::new(0.8_f32, egui::Color32::from_black_alpha(150)),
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
                                    theme::ACCENT_AMBER()
                                } else if hov {
                                    egui::Color32::WHITE
                                } else {
                                    theme::ACCENT_GREEN().linear_multiply(0.8)
                                };
                                jp.circle_filled(p, if sel || hov { 5.0 } else { 3.2 }, col);
                                jp.circle_stroke(p, if sel || hov { 5.5 } else { 3.6 }, egui::Stroke::new(1.0_f32, egui::Color32::BLACK));
                            }
                            if let Some(h) = hover_joint {
                                if let Some(pos) = response.hover_pos() {
                                    jp.text(pos + egui::vec2(10.0, -12.0), egui::Align2::LEFT_BOTTOM, h, crate::theme::font_compact(), egui::Color32::WHITE);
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
                                    3.0,
                                    egui::Stroke::new(1.2_f32, col.linear_multiply(0.75)),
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
                            let tag_w = (tag_txt.len() as f32 * 6.8 + 14.0).clamp(48.0, 260.0);
                            let tag_pos = egui::pos2(
                                (box_r.center().x - tag_w * 0.5).clamp(render_rect.left() + 4.0, (render_rect.right() - tag_w - 4.0).max(render_rect.left() + 4.0)),
                                (box_r.top() - 22.0).max(render_rect.top() + 4.0),
                            );
                            let tag_r = egui::Rect::from_min_size(tag_pos, egui::vec2(tag_w, 19.0));
                            painter.rect_filled(tag_r, 4.0, egui::Color32::from_black_alpha(195));
                            painter.rect_stroke(tag_r, 4.0, egui::Stroke::new(1.0_f32, col));
                            painter.text(
                                tag_r.center(),
                                egui::Align2::CENTER_CENTER,
                                tag_txt,
                                crate::theme::font_compact(),
                                egui::Color32::WHITE,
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
                        vp.loading_glb
                            .as_ref()
                            .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string))
                    };
                    let loading_env_name = vp
                        .loading_env
                        .as_ref()
                        .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));

                    let mut badge_y = render_rect.top() + 8.0;
                    if let Some(fname) = loading_name {
                        let txt = format!("{} {}...", self.i18n.t("vp_loading"), fname);
                        let bw = (txt.len() as f32 * 7.2 + 24.0).clamp(180.0, render_rect.width() - 16.0);
                        let badge = egui::Rect::from_min_size(
                            egui::pos2(render_rect.right() - bw - 8.0, badge_y),
                            egui::vec2(bw, 26.0),
                        );
                        ui.painter().rect_filled(badge, 5.0, egui::Color32::from_black_alpha(200));
                        ui.painter().rect_stroke(badge, 5.0, egui::Stroke::new(1.0_f32, theme::ACCENT_AMBER()));
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            crate::theme::font_body(),
                            theme::ACCENT_AMBER(),
                        );
                        badge_y += 32.0;
                    }
                    if let Some(ename) = loading_env_name {
                        let txt = format!("{} {}...", self.i18n.t("vp_loading_map"), ename);
                        let bw = (txt.len() as f32 * 7.2 + 24.0).clamp(190.0, render_rect.width() - 16.0);
                        let badge = egui::Rect::from_min_size(
                            egui::pos2(render_rect.right() - bw - 8.0, badge_y),
                            egui::vec2(bw, 26.0),
                        );
                        ui.painter().rect_filled(badge, 5.0, egui::Color32::from_black_alpha(200));
                        ui.painter().rect_stroke(badge, 5.0, egui::Stroke::new(1.0_f32, theme::ACCENT_BLUE()));
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            crate::theme::font_body(),
                            theme::ACCENT_BLUE(),
                        );
                    }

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
                        ui.painter().text(
                            render_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            self.i18n.t("ed_empty_viewport_hint"),
                            crate::theme::font_body(),
                            theme::TEXT_MUTED(),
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
                            let pill = egui::Rect::from_min_size(
                                render_rect.left_top() + egui::vec2(8.0, 8.0),
                                egui::vec2((txt.len() as f32 * 7.0 + 20.0).min(render_rect.width() - 16.0), 24.0),
                            );
                            ui.painter().rect_filled(pill, 5.0, egui::Color32::from_black_alpha(185));
                            ui.painter().rect_stroke(
                                pill,
                                5.0,
                                egui::Stroke::new(1.0_f32, theme::ACCENT_BLUE().linear_multiply(0.8)),
                            );
                            ui.painter().text(
                                pill.left_center() + egui::vec2(8.0, 0.0),
                                egui::Align2::LEFT_CENTER,
                                txt,
                                crate::theme::font_compact(),
                                egui::Color32::WHITE,
                            );
                        }
                    }
                } else {
                    ui.painter().rect_filled(rect, 6.0, theme::BG_DARK());
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        self.i18n.t("vp_empty"),
                        crate::theme::font_body(),
                        theme::TEXT_MUTED(),
                    );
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

            let hint_key = if editor_mode && self.editor.move_model_mode {
                "vp_hint_move"
            } else if editor_mode {
                "vp_hint_editor"
            } else {
                "vp_hint"
            };
            ui.label(egui::RichText::new(self.i18n.t(hint_key)).small().color(theme::TEXT_MUTED()));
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

    /// Interactive 3D viewport tailored for the Animator & Face Editor workspaces:
    /// direct 3D facial control pins on the character's face in Face Editor mode,
    /// clickable joint dots in Pose mode, camera-aware dragging, and auto face framing.
    pub(crate) fn draw_animator_viewport(&mut self, ui: &mut egui::Ui, _bone_basis: &animator::BoneBasisMap) {
        let mut req_focus_face = false;
        let mut req_focus_body = false;

        theme::card_frame().show(ui, |ui| {
            let mut vp = self.viewport_settings.lock().unwrap();
            let in_face_editor = self.animator.sub_tab == AnimatorSubTab::Facial;
            ui.horizontal_wrapped(|ui| {
                let header_title = if in_face_editor {
                    self.i18n.t("an_tab_facial")
                } else {
                    self.i18n.t("an_title")
                };
                ui.strong(egui::RichText::new(header_title).color(theme::ACCENT_AMBER()));
                if let Some(pin_id) = self.animator.active_face_pin {
                    ui.colored_label(
                        theme::ACCENT_GREEN(),
                        format!("· {}", self.i18n.t(AnimatorState::face_pin_label_key(pin_id))),
                    );
                } else if let Some(ref b) = self.animator.selected_bone {
                    ui.colored_label(theme::ACCENT_GREEN(), format!("· {b}"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_mode_menu(ui, "animator_vp", &mut vp.render_mode, RenderMode::ALL, &self.i18n);
                    ui.separator();
                    if in_face_editor {
                        ui.toggle_value(&mut self.animator.face_mirror, self.i18n.t("an_face_mirror"));
                        ui.toggle_value(&mut self.animator.show_face_pins, self.i18n.t("an_face_pins_toggle"));
                    } else {
                        ui.toggle_value(&mut vp.show_skeleton, self.i18n.t("vp_skeleton"));
                        ui.toggle_value(&mut self.animator.show_joint_handles, self.i18n.t("an_vp_handles"));
                        ui.toggle_value(&mut self.animator.drag_rotate_bone, self.i18n.t("an_vp_drag_bone"));
                    }
                });
            });

            ui.horizontal_wrapped(|ui| {
                let ctx = ui.ctx().clone();
                let fe_lbl = self.i18n.t("an_tab_facial");
                let fe_btn = icons::toggle_button(&ctx, in_face_editor, Icon::Face, &fe_lbl);
                if ui.add(fe_btn).clicked() {
                    self.animator.sub_tab = AnimatorSubTab::Facial;
                    self.animator.show_face_pins = true;
                    req_focus_face = true;
                }
                if ui.add(icons::small_button(&ctx, Icon::CenterFocusStrong, &self.i18n.t("an_focus_face"))).clicked() {
                    req_focus_face = true;
                }
                if ui.add(icons::small_button(&ctx, Icon::Person, &self.i18n.t("an_focus_body"))).clicked() {
                    req_focus_body = true;
                }
                ui.separator();
                if ui.button(self.i18n.t("vp_front")).clicked() {
                    vp.yaw = 0.0;
                    vp.pitch = 0.04;
                }
                if ui.button(self.i18n.t("vp_side")).clicked() {
                    vp.yaw = std::f32::consts::FRAC_PI_2;
                    vp.pitch = 0.04;
                }
                if ui.button(self.i18n.t("vp_back")).clicked() {
                    vp.yaw = std::f32::consts::PI;
                    vp.pitch = 0.06;
                }
                ui.toggle_value(&mut vp.show_grid, self.i18n.t("vp_grid"));
                ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
            });

            let avail = ui.available_size();
            let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - 22.0).max(200.0));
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
                        ("brow_in_l", "brow_out_l", egui::Color32::from_rgba_unmultiplied(78, 196, 255, 110)),
                        ("brow_in_r", "brow_out_r", egui::Color32::from_rgba_unmultiplied(78, 196, 255, 110)),
                        ("mouth_l", "upper_lip", egui::Color32::from_rgba_unmultiplied(255, 148, 72, 110)),
                        ("mouth_r", "upper_lip", egui::Color32::from_rgba_unmultiplied(255, 148, 72, 110)),
                        ("mouth_l", "jaw", egui::Color32::from_rgba_unmultiplied(255, 112, 102, 75)),
                        ("mouth_r", "jaw", egui::Color32::from_rgba_unmultiplied(255, 112, 102, 75)),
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
                        let base_col = match group {
                            FacePinGroup::Brow => egui::Color32::from_rgb(78, 196, 255),
                            FacePinGroup::Eyelid => egui::Color32::from_rgb(255, 200, 72),
                            FacePinGroup::Gaze => egui::Color32::from_rgb(82, 232, 152),
                            FacePinGroup::Cheek => egui::Color32::from_rgb(245, 138, 148),
                            FacePinGroup::Mouth => egui::Color32::from_rgb(255, 148, 72),
                            FacePinGroup::Jaw => egui::Color32::from_rgb(255, 112, 102),
                        };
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
                                egui::Stroke::new(1.4_f32, base_col.linear_multiply(0.9)),
                            );
                        }

                        // Subtle displacement tether from neutral anchor to current posed pin
                        if pos.distance(*rest) > 2.5 {
                            painter.line_segment(
                                [*rest, *pos],
                                egui::Stroke::new(1.3_f32, base_col.linear_multiply(0.75)),
                            );
                            painter.circle_filled(*rest, 2.2, base_col.linear_multiply(0.45));
                        }

                        if *group == FacePinGroup::Gaze {
                            // Crisp gaze reticle ring
                            let ring_r = if is_active || is_hover { 10.5 } else { 8.5 };
                            painter.circle_stroke(
                                *pos,
                                ring_r,
                                egui::Stroke::new(1.8_f32, if is_active { egui::Color32::WHITE } else { base_col }),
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
                                    egui::Stroke::new(1.4_f32, egui::Color32::from_white_alpha(180)),
                                );
                            }
                            painter.circle_filled(*pos, r, base_col);
                            painter.circle_stroke(
                                *pos,
                                r,
                                egui::Stroke::new(
                                    1.4_f32,
                                    if is_active || is_hover {
                                        egui::Color32::WHITE
                                    } else {
                                        egui::Color32::from_black_alpha(200)
                                    },
                                ),
                            );
                        }
                    }

                    // Floating HUD tooltip for the hovered or active 3D face pin
                    if let (Some(hid), Some(hpos)) = (hovered_pin_id, hovered_pin_pos) {
                        let name = self.i18n.t(AnimatorState::face_pin_label_key(hid));
                        let hint = self.i18n.t(AnimatorState::face_pin_hint_key(hid));
                        let txt = format!("{name}  |  {hint}");
                        let pill_w = (txt.len() as f32 * 6.4 + 18.0).min(rect.width() - 16.0);
                        let px = (hpos.x + 12.0).min(rect.right() - pill_w - 6.0).max(rect.left() + 6.0);
                        let py = (hpos.y - 26.0).max(rect.top() + 6.0);
                        let pill = egui::Rect::from_min_size(egui::pos2(px, py), egui::vec2(pill_w, 22.0));
                        painter.rect_filled(pill, 5.0, egui::Color32::from_black_alpha(215));
                        painter.rect_stroke(pill, 5.0, egui::Stroke::new(1.0_f32, theme::ACCENT_AMBER()));
                        painter.text(
                            pill.center(),
                            egui::Align2::CENTER_CENTER,
                            txt,
                            crate::theme::font_compact(),
                            egui::Color32::WHITE,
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
                            (6.0, theme::ACCENT_GREEN(), egui::Color32::WHITE)
                        } else if *is_keyed {
                            (4.5, theme::ACCENT_AMBER(), egui::Color32::WHITE)
                        } else if is_face {
                            (4.2, egui::Color32::from_rgb(80, 195, 255), egui::Color32::from_black_alpha(180))
                        } else {
                            (3.3, egui::Color32::from_rgba_unmultiplied(235, 170, 72, 185), egui::Color32::from_black_alpha(160))
                        };
                        painter.circle_filled(*pos, r, fill);
                        painter.circle_stroke(*pos, r, egui::Stroke::new(1.2_f32, stroke));
                    }

                    if let Some((hname, hpos)) = hovered_joint {
                        let pill_pos = hpos + egui::vec2(10.0, -14.0);
                        let pill_w = (hname.len() as f32 * 6.8 + 14.0).max(52.0);
                        let pill = egui::Rect::from_min_size(pill_pos, egui::vec2(pill_w, 20.0));
                        painter.rect_filled(pill, 4.0, egui::Color32::from_black_alpha(205));
                        painter.rect_stroke(pill, 4.0, egui::Stroke::new(1.0_f32, theme::ACCENT_GREEN()));
                        painter.text(
                            pill.center(),
                            egui::Align2::CENTER_CENTER,
                            hname,
                            crate::theme::font_mono_compact(),
                            egui::Color32::WHITE,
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
                    let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                    ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{} {}…", self.i18n.t("vp_loading"), fname),
                        crate::theme::font_body(),
                        theme::ACCENT_AMBER(),
                    );
                } else if self.animator.model_glb.is_none() {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        self.i18n.t("an_empty_model"),
                        crate::theme::font_body(),
                        theme::TEXT_MUTED(),
                    );
                }
            }

            let hint_key = if face_pins_active {
                "an_face_vp_hint"
            } else {
                "an_vp_hint"
            };
            ui.label(
                egui::RichText::new(self.i18n.t(hint_key))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
        });

        if req_focus_face {
            self.focus_camera_on_face();
        } else if req_focus_body {
            self.focus_camera_on_body();
        }
    }

    /// Dedicated 3D viewport used exclusively by Composition Texture Studio / 3D Paint
    /// (completely isolated from Editor; never loads or displays a background).
    /// Left-drag paints the active texture; right-drag orbits, middle-drag or Shift+drag pans, wheel zooms.
    pub(crate) fn draw_paint_viewport(&mut self, ui: &mut egui::Ui, _busy: bool) {
        theme::card_frame().show(ui, |ui| {
            let mut vp = self.paint_settings.lock().unwrap();
            vp.bg_kind = BackgroundKind::None;
            vp.use_map_lights = false;
            vp.use_editor_channels = false;
            // Clay mode hides albedo textures completely; switch to Shaded so paint is visible.
            if vp.render_mode == RenderMode::Clay {
                vp.render_mode = RenderMode::Shaded;
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(
                    egui::RichText::new(self.i18n.t("comp_paint_vp_title"))
                        .color(theme::ACCENT_AMBER()),
                );
                if let Some(ref p) = self.paint_glb {
                    if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                        ui.label(egui::RichText::new(format!("· {fname}")).color(theme::TEXT_MUTED()));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Clay hides albedo, so it is not offered while painting.
                    render_mode_menu(
                        ui,
                        "paint_vp",
                        &mut vp.render_mode,
                        &[RenderMode::Deadlock, RenderMode::Stylized, RenderMode::RaytracedLook, RenderMode::Shaded, RenderMode::Unlit],
                        &self.i18n,
                    );
                    ui.separator();
                    ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
                    ui.toggle_value(&mut vp.show_grid, self.i18n.t("vp_grid"));
                    if ui.button(self.i18n.t("vp_back")).clicked() {
                        vp.yaw = std::f32::consts::PI;
                        vp.pitch = 0.06;
                    }
                    if ui.button(self.i18n.t("vp_side")).clicked() {
                        vp.yaw = std::f32::consts::FRAC_PI_2;
                        vp.pitch = 0.04;
                    }
                    if ui.button(self.i18n.t("vp_front")).clicked() {
                        vp.yaw = 0.0;
                        vp.pitch = 0.04;
                    }
                });
            });

            let avail = ui.available_size();
            let canvas_size = egui::vec2(avail.x.max(240.0), (avail.y - 22.0).max(200.0));
            let (rect, response) =
                ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

            let painting = self.composition.painting;
            let shift = ui.input(|i| i.modifiers.shift);
            let primary_down = ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary));
            let right_drag = response.dragged_by(egui::PointerButton::Secondary);
            let middle_drag = response.dragged_by(egui::PointerButton::Middle);

            // Ctrl+Z undoes the last paint stroke while a session is active.
            if painting && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
                if let Some(ref r) = self.paint_renderer {
                    if let Ok(mut guard) = r.lock() {
                        if guard.undo_paint() {
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }

            // Left button (no shift) paints immediately on press and continuously on drag.
            let paint_now = painting
                && !shift
                && !right_drag
                && !middle_drag
                && response.is_pointer_button_down_on()
                && primary_down;

            if paint_now {
                if let Some(pos) = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                {
                    let local = pos - rect.min;
                    let (emit, p0, stroke_start) = match self.composition.last_paint_pos {
                        None => (true, local, true),
                        Some(prev) => ((local - prev).length_sq() >= 0.25, prev, false),
                    };
                    if emit {
                        let req = PaintRequest {
                            x0: p0.x,
                            y0: p0.y,
                            x1: local.x,
                            y1: local.y,
                            rect_w: rect.width(),
                            rect_h: rect.height(),
                            radius_px: self.composition.brush_radius,
                            color: self.composition.brush_color,
                            opacity: self.composition.brush_opacity,
                            hardness: self.composition.brush_hardness,
                            erase: self.composition.brush_erase,
                            stroke_start,
                        };
                        if let Some(ref r) = self.paint_renderer {
                            if let Ok(mut guard) = r.lock() {
                                guard.request_paint(req);
                            }
                        }
                        self.composition.last_paint_pos = Some(local);
                        ui.ctx().request_repaint();
                    }
                }
            } else {
                if self.composition.last_paint_pos.is_some() {
                    if let Some(ref r) = self.paint_renderer {
                        if let Ok(mut guard) = r.lock() {
                            guard.finish_paint_stroke();
                        }
                    }
                    self.composition.last_paint_pos = None;
                }
                if response.dragged() {
                    let delta = response.drag_delta();
                    if middle_drag || shift {
                        // Pan with middle-drag or Shift+drag.
                        let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
                        let dx = -delta.x * 0.003 * vp.distance;
                        vp.pan_x += right.x * dx;
                        vp.pan_z += right.z * dx;
                        vp.pan_y += delta.y * 0.003 * vp.distance;
                    } else if right_drag || (!painting && response.dragged_by(egui::PointerButton::Primary)) {
                        // Orbit with right-drag (or left-drag when not painting).
                        vp.yaw -= delta.x * 0.012;
                        vp.pitch = (vp.pitch + delta.y * 0.012).clamp(-1.35, 1.35);
                    }
                }
            }

            if response.hovered() {
                let scroll = ui.input(|i| i.raw_scroll_delta.y);
                if scroll.abs() > 0.1 {
                    vp.distance = (vp.distance * (1.0 - scroll * 0.0015)).clamp(0.3, 1500.0);
                }
            }
            let paint_loading = vp
                .loading_glb
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(ToString::to_string);
            drop(vp);

            if let Some(ref renderer_arc) = self.paint_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint_clean(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
            }
            if let Some(fname) = paint_loading {
                let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{} {}…", self.i18n.t("vp_loading"), fname),
                    crate::theme::font_body(),
                    theme::ACCENT_AMBER(),
                );
            }

            // Live 1:1 brush cursor ring overlay while painting.
            if painting {
                let cursor_pos = response
                    .hover_pos()
                    .or_else(|| if paint_now { response.interact_pointer_pos() } else { None });
                if let Some(cp) = cursor_pos {
                    if rect.contains(cp) {
                        let painter = ui.painter_at(rect);
                        let r = self.composition.brush_radius;
                        let ring_col = if self.composition.brush_erase {
                            egui::Color32::from_rgb(240, 240, 245)
                        } else {
                            let c = self.composition.brush_color;
                            egui::Color32::from_rgb(
                                (c[0].clamp(0.0, 1.0) * 255.0) as u8,
                                (c[1].clamp(0.0, 1.0) * 255.0) as u8,
                                (c[2].clamp(0.0, 1.0) * 255.0) as u8,
                            )
                        };
                        painter.circle_stroke(
                            cp,
                            r + 1.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_black_alpha(190)),
                        );
                        painter.circle_stroke(cp, r, egui::Stroke::new(1.5_f32, ring_col));
                    }
                }
            }

            let hint_key = if painting {
                "comp_paint_canvas_hint"
            } else {
                "comp_paint_idle_hint"
            };
            ui.label(
                egui::RichText::new(self.i18n.t(hint_key))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
        });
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
