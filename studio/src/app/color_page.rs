//! Color workspace page (after Editor, before Export): a DaVinci Resolve style
//! grading suite for the FINISHED Editor timeline. It renders the Editor scene
//! through its timeline camera with the grade applied as the final post stage
//! and never modifies any Editor data (clips, keys, channels, camera).

use crate::color::ui::{self as color_ui, ColorUiAction};
use crate::*;

impl StudioApp {
    pub(crate) fn draw_color_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let avail_h = ui.available_height();
        let palette_h = (avail_h * 0.42).clamp(250.0, 420.0);
        let top_h = (avail_h - palette_h - 8.0).max(240.0);

        ui.allocate_ui(egui::vec2(ui.available_width(), top_h), |ui| {
            ui.columns(2, |cols| {
                self.draw_color_viewer(&mut cols[0], &ctx);
                theme::card_frame().show(&mut cols[1], |ui| {
                    ui.set_min_height(top_h - 20.0);
                    color_ui::node_graph(ui, &mut self.color, &self.i18n);
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(self.i18n.t("col_page_hint")).small().color(theme::TEXT_MUTED()));
                });
            });
        });
        ui.add_space(6.0);

        let mut action = ColorUiAction::None;
        theme::card_frame().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("col_palettes")
                .max_height(palette_h - 16.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut vp = self.viewport_settings.lock().unwrap();
                    action = color_ui::palettes(ui, &mut self.color, &mut vp, &self.i18n);
                });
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
                let mut dlg = rfd::FileDialog::new().add_filter("3D LUT (.cube)", &["cube"]);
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
                Ok(p) => Self::push_log(&self.state, format!("Grade preset saved: {}", p.display())),
                Err(e) => Self::push_log(&self.state, format!("Grade preset save failed: {e}")),
            },
            ColorUiAction::LoadPreset(p) => match self.color.load_preset(&p) {
                Ok(()) => Self::push_log(&self.state, format!("Grade preset loaded: {}", p.display())),
                Err(e) => Self::push_log(&self.state, e),
            },
        }
    }

    fn draw_color_viewer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(icons::image(ctx, Icon::Tune, 15.0, theme::ACCENT_AMBER()));
                ui.strong(egui::RichText::new(self.i18n.t("col_viewer")).color(theme::ACCENT_AMBER()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(icons::small_toggle_button(ctx, self.color.wipe_enabled, Icon::ContentCut, &self.i18n.t("col_wipe")))
                        .on_hover_text(self.i18n.t("col_wipe_tip"))
                        .clicked()
                    {
                        self.color.wipe_enabled = !self.color.wipe_enabled;
                    }
                    let on = self.color.grade.enabled;
                    if ui
                        .add(icons::small_toggle_button(ctx, on, Icon::Visibility, &self.i18n.t("col_grade_on")))
                        .on_hover_text(self.i18n.t("col_bypass_all_tip"))
                        .clicked()
                    {
                        self.color.grade.enabled = !on;
                    }
                });
            });

            let avail = ui.available_size();
            let canvas = egui::vec2(avail.x.max(240.0), (avail.y - 40.0).max(160.0));
            let (rect, response) = ui.allocate_exact_size(canvas, egui::Sense::click_and_drag());
            let aspect = self.editor.res_w as f32 / self.editor.res_h.max(1) as f32;
            let render_rect = fit_aspect_rect(rect, aspect);
            ui.painter().rect_filled(rect, 4.0, egui::Color32::BLACK);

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
                let p = ui.painter_at(render_rect);
                let x = render_rect.left() + render_rect.width() * self.color.wipe;
                p.text(
                    egui::pos2(x - 6.0, render_rect.top() + 6.0),
                    egui::Align2::RIGHT_TOP,
                    self.i18n.t("col_before"),
                    egui::FontId::proportional(12.0),
                    egui::Color32::WHITE,
                );
                p.text(
                    egui::pos2(x + 6.0, render_rect.top() + 6.0),
                    egui::Align2::LEFT_TOP,
                    self.i18n.t("col_after"),
                    egui::FontId::proportional(12.0),
                    egui::Color32::WHITE,
                );
            }
            if self.editor.channels.iter().all(|c| c.glb.is_none()) && self.editor.active_model_glb.is_none() {
                let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width().min(440.0), 34.0));
                ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    self.i18n.t("col_empty"),
                    egui::FontId::proportional(13.0),
                    theme::ACCENT_AMBER(),
                );
            }

            // Transport (read-only playback of the finished timeline).
            ui.horizontal(|ui| {
                let total = self.editor.total_frames.max(1);
                if ui.add(icons::small_button(ctx, Icon::Undo, "|<")).on_hover_text(self.i18n.t("col_to_start")).clicked() {
                    self.editor.current_frame = 1.0;
                }
                if ui.small_button("<").clicked() {
                    self.editor.current_frame = (self.editor.current_frame.round() - 1.0).max(1.0);
                }
                let (icon, lbl) = if self.editor.playing {
                    (Icon::Pause, self.i18n.t("vp_pause"))
                } else {
                    (Icon::PlayArrow, self.i18n.t("vp_play"))
                };
                if ui.add(icons::accent_button(ctx, icon, &lbl)).clicked() {
                    self.editor.playing = !self.editor.playing;
                }
                if ui.small_button(">").clicked() {
                    self.editor.current_frame = (self.editor.current_frame.round() + 1.0).min(total as f32);
                }
                let mut f = self.editor.current_frame.round() as i32;
                let slider_w = (ui.available_width() - 90.0).max(80.0);
                ui.spacing_mut().slider_width = slider_w;
                if ui.add(egui::Slider::new(&mut f, 1..=total).show_value(false)).changed() {
                    self.editor.current_frame = f as f32;
                    self.editor.playing = false;
                }
                ui.monospace(format!("{f:>4}/{total}"));
            });
        });
    }
}
