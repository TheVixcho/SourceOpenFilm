//! Color workspace page (after Editor, before Export): a DaVinci Resolve style
//! grading suite for the FINISHED Editor timeline. It renders the Editor scene
//! through its timeline camera with the grade applied as the final post stage
//! and never modifies any Editor data (clips, keys, channels, camera).
//!
//! Layout: palettes in a resizable bottom panel, the node graph in a resizable
//! right side panel and the graded viewer (with transport) in the centre.

use crate::color::ui::{self as color_ui, ColorUiAction};
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Tone, TransportAction, TransportOpts};
use crate::*;

impl StudioApp {
    pub(crate) fn draw_color_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let avail_h = ui.available_height();
        let mut action = ColorUiAction::None;

        // 1. Palettes: full width along the bottom, drag the top edge to resize.
        egui::TopBottomPanel::bottom("col_palettes_panel")
            .resizable(true)
            .default_height((avail_h * 0.42).clamp(size::SIDE_PANEL_MIN, size::SIDE_PANEL + size::ROW * 2.0))
            .height_range(size::THUMB..=(avail_h - size::THUMB * 2.0).max(size::THUMB + 1.0))
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show_inside(ui, |ui| {
                let mut vp = self.viewport_settings.lock().unwrap();
                action = color_ui::palettes(ui, &mut self.color, &mut vp, &self.i18n);
            });

        // 2. Node graph + selected node inspector on the right.
        ui_kit::side_panel("col_nodes_panel", egui::panel::Side::Right)
            .default_width(size::SIDE_PANEL_NARROW)
            .show_inside(ui, |ui| {
                color_ui::node_panel(ui, &mut self.color, &self.i18n);
            });

        // 3. Viewer: everything that is left.
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG_DARK()))
            .show_inside(ui, |ui| {
                self.draw_color_viewer(ui, &ctx);
            });

        // DaVinci-like node shortcuts (only when no text field has focus).
        if !ctx.wants_keyboard_input() {
            let (add, toggle, bypass) = ctx.input(|i| {
                (
                    i.modifiers.alt && i.key_pressed(egui::Key::S),
                    i.modifiers.command && i.key_pressed(egui::Key::D),
                    i.modifiers.shift && i.key_pressed(egui::Key::D),
                )
            });
            if add {
                self.color.selected = self.color.grade.add_node_after(Some(self.color.selected));
            }
            if toggle {
                if let Some(n) = self.color.grade.nodes.get_mut(self.color.selected) {
                    n.enabled = !n.enabled;
                }
            }
            if bypass {
                self.color.grade.enabled = !self.color.grade.enabled;
            }
        }

        let root = self.root();
        match action {
            ColorUiAction::None => {}
            ColorUiAction::BrowseLut => {
                let luts_dir = root.join("assets").join("luts");
                let mut dlg = rfd::FileDialog::new().add_filter(self.i18n.t("col_lut_filter"), &["cube"]);
                if luts_dir.is_dir() {
                    dlg = dlg.set_directory(&luts_dir);
                }
                if let Some(p) = dlg.pick_file() {
                    match color::CubeLut::load(&p) {
                        Ok(_) => {
                            if let Some(n) = self.color.grade.nodes.get_mut(self.color.selected) {
                                n.lut_path = Some(p.display().to_string());
                            }
                        }
                        Err(e) => Self::push_log(&self.state, e),
                    }
                }
            }
            ColorUiAction::SavePreset => match self.color.save_preset(&root) {
                Ok(p) => Self::push_log(&self.state, self.i18n.tf("col_preset_saved_log", "path", p.display())),
                Err(e) => Self::push_log(&self.state, self.i18n.tf("col_preset_save_failed_log", "error", e)),
            },
            ColorUiAction::LoadPreset(p) => match self.color.load_preset(&p) {
                Ok(()) => Self::push_log(&self.state, self.i18n.tf("col_preset_loaded_log", "path", p.display())),
                Err(e) => Self::push_log(&self.state, e),
            },
        }
    }

    /// Viewer toolbar (grade on/off, before/after wipe), the graded image and
    /// the read-only playback transport of the finished timeline.
    fn draw_color_viewer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui_kit::toolbar(ui, |ui| {
            ui.add(icons::image(ctx, Icon::Tune, size::ICON, theme::TEXT_MUTED()));
            ui.label(theme::strong(self.i18n.t("col_viewer")));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let wipe_tip = format!("{}  ·  {}", self.i18n.t("col_wipe"), self.i18n.t("col_wipe_tip"));
                if ui_kit::icon_toggle(ui, Icon::SwapHoriz, self.color.wipe_enabled, &wipe_tip).clicked() {
                    self.color.wipe_enabled = !self.color.wipe_enabled;
                }
                let on = self.color.grade.enabled;
                let grade_tip = format!("{}  ·  {}", self.i18n.t("col_grade_on"), self.i18n.t("col_bypass_all_tip"));
                let icon = if on { Icon::Visibility } else { Icon::VisibilityOff };
                if ui_kit::icon_toggle(ui, icon, on, &grade_tip).clicked() {
                    self.color.grade.enabled = !on;
                }
            });
        });

        let avail = ui.available_size();
        let canvas = egui::vec2(avail.x.max(size::THUMB), (avail.y - size::TOOLBAR).max(size::THUMB));
        let (outer, response) = ui.allocate_exact_size(canvas, egui::Sense::click_and_drag());
        let rect = outer.shrink(space::SM);
        let aspect = self.editor.res_w as f32 / self.editor.res_h.max(1) as f32;
        let render_rect = fit_aspect_rect(rect, aspect);
        ui.painter().rect_filled(render_rect, radius::SM, theme::BG_INPUT());

        // Drag anywhere to move the before/after wipe line.
        if self.color.wipe_enabled && response.dragged_by(egui::PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                self.color.wipe = ((p.x - render_rect.left()) / render_rect.width().max(1.0)).clamp(0.01, 0.99);
            }
        }

        if let Some(ref renderer_arc) = self.viewport_renderer {
            let renderer = Arc::clone(renderer_arc);
            let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                let v = info.viewport_in_pixels();
                if let Ok(mut guard) = renderer.lock() {
                    guard.paint_clean(painter.gl(), [v.left_px, v.from_bottom_px, v.width_px, v.height_px]);
                }
            });
            ui.painter().add(egui::PaintCallback { rect: render_rect, callback: Arc::new(cb) });
        }
        if self.color.wipe_enabled {
            let x = render_rect.left() + render_rect.width() * self.color.wipe;
            let y = render_rect.top() + space::SM;
            ui_kit::overlay_pill(
                ui,
                egui::pos2(x - space::SM, y),
                egui::Align2::RIGHT_TOP,
                None,
                &self.i18n.t("col_before"),
                Tone::Neutral,
            );
            ui_kit::overlay_pill(
                ui,
                egui::pos2(x + space::SM, y),
                egui::Align2::LEFT_TOP,
                None,
                &self.i18n.t("col_after"),
                Tone::Neutral,
            );
        }
        if self.editor.channels.iter().all(|c| c.glb.is_none()) && self.editor.active_model_glb.is_none() {
            ui_kit::overlay_pill(
                ui,
                rect.center(),
                egui::Align2::CENTER_CENTER,
                Some(Icon::Info),
                &self.i18n.t("col_empty"),
                Tone::Warning,
            );
        }

        // Transport (read-only playback of the finished timeline).
        ui_kit::toolbar(ui, |ui| {
            let total = self.editor.total_frames.max(1);
            match ui_kit::transport(ui, &self.i18n, self.editor.playing, TransportOpts::default()) {
                TransportAction::ToStart => self.editor.current_frame = 1.0,
                TransportAction::PrevFrame => {
                    self.editor.current_frame = (self.editor.current_frame.round() - 1.0).max(1.0);
                }
                TransportAction::PlayPause => self.editor.playing = !self.editor.playing,
                TransportAction::NextFrame => {
                    self.editor.current_frame = (self.editor.current_frame.round() + 1.0).min(total as f32);
                }
                TransportAction::ToEnd => self.editor.current_frame = total as f32,
                _ => {}
            }
            let mut f = self.editor.current_frame.round() as i32;
            // Scrubber fills the row; the timecode readout sits on the right.
            let tc_sample = format!("{total:>4} / {total}  ·  00:00:00");
            let tc_w = ui
                .painter()
                .layout_no_wrap(tc_sample, theme::font_mono_compact(), theme::TEXT_PRIMARY())
                .size()
                .x
                + space::SM * 2.0;
            ui.spacing_mut().slider_width = (ui.available_width() - tc_w - space::SM * 2.0).max(size::CONTROL);
            if ui.add(egui::Slider::new(&mut f, 1..=total).show_value(false)).changed() {
                self.editor.current_frame = f as f32;
                self.editor.playing = false;
            }
            ui_kit::timecode(ui, f, total, self.render_fps);
        });
    }
}
