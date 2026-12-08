//! Composition 3D paint viewport: brush strokes on the model's textures,
//! orbit / pan / zoom, live brush cursor. One compact toolbar row on top.

use super::chrome::{self, ink_dark, ink_light, pill_in, toolbar_title};
use crate::*;
use ui_kit::Tone;

impl StudioApp {
    /// Dedicated 3D viewport used exclusively by Composition Texture Studio / 3D Paint
    /// (completely isolated from Editor; never loads or displays a background).
    /// Left-drag paints the active texture; right-drag orbits, middle-drag or Shift+drag pans, wheel zooms.
    pub(crate) fn draw_paint_viewport(&mut self, ui: &mut egui::Ui, _busy: bool) {
        chrome::viewport_frame().show(ui, |ui| {
            let mut vp = self.paint_settings.lock().unwrap();
            vp.bg_kind = BackgroundKind::None;
            vp.use_map_lights = false;
            vp.use_editor_channels = false;
            // Clay mode hides albedo textures completely; switch to Shaded so paint is visible.
            if vp.render_mode == RenderMode::Clay {
                vp.render_mode = RenderMode::Shaded;
            }
            let painting = self.composition.painting;
            ui_kit::toolbar(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let file = self.paint_glb.as_deref().map(chrome::file_name);
                toolbar_title(ui, None, &self.i18n.t("comp_paint_vp_title"), file.as_deref(), chrome::title_width(ui));
                ui_kit::toolbar_divider(ui);
                if let Some(Some(yaw)) = chrome::view_menu(ui, &self.i18n, false) {
                    vp.yaw = yaw;
                    vp.pitch = if yaw >= std::f32::consts::PI { 0.06 } else { 0.04 };
                }
                let v: &mut ViewportSettings = &mut vp;
                chrome::show_menu(
                    ui,
                    &self.i18n,
                    &mut [("vp_autorotate", &mut v.auto_rotate), ("vp_grid", &mut v.show_grid)],
                );
                ui_kit::toolbar_divider(ui);
                chrome::help_button(ui, &self.i18n, if painting { "comp_paint_canvas_hint" } else { "comp_paint_idle_hint" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Clay hides albedo, so it is not offered while painting.
                    render_mode_menu(
                        ui,
                        "paint_vp",
                        &mut vp.render_mode,
                        &[RenderMode::Deadlock, RenderMode::Stylized, RenderMode::RaytracedLook, RenderMode::Shaded, RenderMode::Unlit],
                        &self.i18n,
                    );
                });
            });

            let avail = ui.available_size();
            let canvas_size = egui::vec2(avail.x.max(240.0), avail.y.max(200.0));
            let (rect, response) =
                ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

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
                let txt = format!("{} {}…", self.i18n.t("vp_loading"), fname);
                pill_in(ui, rect, rect.center(), egui::Align2::CENTER_CENTER, Some(Icon::Sync), &txt, Tone::Warning);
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
                        // Eraser: neutral light ring; brush: the user's paint colour.
                        let ring_col = if self.composition.brush_erase {
                            ink_light()
                        } else {
                            chrome::data_color(self.composition.brush_color)
                        };
                        painter.circle_stroke(
                            cp,
                            r + 1.0,
                            egui::Stroke::new(1.5_f32, ink_dark(190)),
                        );
                        painter.circle_stroke(cp, r, egui::Stroke::new(1.5_f32, ring_col));
                    }
                }
            }
        });
    }
}
