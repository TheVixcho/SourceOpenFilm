//! Composition page: one header (title, section switch, model picker) and
//! dispatch to each section plus `CompositionAction`s.
//!
//! Every section is laid out the same way: a resizable inspector on the left
//! (`ui_kit::side_panel`), the viewport / content in the centre and, where a
//! section has a second panel, a resizable inspector on the right.

use crate::theme::{size, space};
use crate::ui_kit::{self, Tab};
use crate::*;

/// Keeps the first action of a frame (later ones wait for the next frame).
fn keep_first(slot: &mut CompositionAction, a: CompositionAction) {
    if matches!(slot, CompositionAction::None) {
        *slot = a;
    }
}

impl StudioApp {
    /// Draws the Composition page.
    pub(crate) fn draw_composition_workspace(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        busy: bool,
        local_glbs: &[PathBuf],
        local_maps: &[PathBuf],
    ) {
        let (go_to, picked_paint_glb) = self.draw_composition_header(ui, local_glbs);
        if let Some(sec) = go_to {
            // Leaving Textures keeps the strokes: an open 3D paint
            // session is saved, never silently thrown away.
            if self.composition.painting {
                self.commit_paint_session();
            }
            if self.comp_section == CompositionSection::Model {
                let mut saved = self.model_editor.save_textures_now();
                saved.retain(|(_, p)| super::model_paint::is_composition_variant(p));
                self.composition.mark_variants(&saved);
            }
            if sec == CompositionSection::Model && self.comp_section == CompositionSection::Textures {
                // Pick up what Composition → Textures changed.
                self.model_editor.reload_textures(ctx);
            }
            self.comp_section = sec;
        }
        if self.comp_section == CompositionSection::Backgrounds {
            self.draw_background_builder(ui, local_glbs, local_maps);
            return;
        }
        // Direct model selector inside Composition (never loads any background
        // and never changes Editor's scene or channels).
        if let Some(g) = picked_paint_glb {
            self.request_paint_load(g);
        }

        self.composition.sync_to_model(self.paint_glb.as_ref());
        if self.comp_section == CompositionSection::Mod {
            self.draw_mod_export_section(ui);
            return;
        }
        if self.comp_section == CompositionSection::Model {
            self.draw_model_editor_section(ui);
            return;
        }
        self.draw_textures_section(ui, busy);
    }

    /// Page header: title, one segmented control for the section and the
    /// model picker on the right. Returns the section to switch to and the
    /// model picked this frame.
    fn draw_composition_header(
        &mut self,
        ui: &mut egui::Ui,
        local_glbs: &[PathBuf],
    ) -> (Option<CompositionSection>, Option<PathBuf>) {
        let tabs = [
            Tab::new(CompositionSection::Model, Icon::ViewInAr, self.i18n.t("comp_sub_mesh")),
            Tab::new(CompositionSection::Textures, Icon::Brush, self.i18n.t("comp_sec_textures")),
            Tab::new(CompositionSection::Backgrounds, Icon::Public, self.i18n.t("comp_sec_backgrounds")),
            Tab::new(CompositionSection::Mod, Icon::Share, self.i18n.t("comp_sec_mod")),
        ];
        // The picker only matters for the model sections (Backgrounds has its own map / props).
        let show_picker = self.comp_section != CompositionSection::Backgrounds;
        let mut go_to = None;
        let mut picked = None;
        ui.horizontal(|ui| {
            ui.set_min_height(size::CONTROL);
            ui.add(icons::image(ui.ctx(), Icon::Brush, size::ICON_LG, theme::ACCENT_BLUE()));
            ui.label(theme::title(self.i18n.t("page_composition")));
            ui.add_space(space::LG);
            let picker_w = if show_picker { size::INPUT_W + size::ICON + space::SM } else { 0.0 };
            let tabs_w = (ui.available_width() - picker_w - space::LG).max(size::CONTROL);
            ui.allocate_ui_with_layout(
                egui::vec2(tabs_w, size::CONTROL),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let cur = self.comp_section;
                    if let Some(s) = ui_kit::compact_tabs(ui, "comp_sections", Some(cur), &tabs) {
                        if s != cur {
                            go_to = Some(s);
                        }
                    }
                },
            );
            if show_picker {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cur_name = self
                        .paint_glb
                        .as_ref()
                        .map(|p| super::skin_import::model_card_label(p))
                        .unwrap_or_else(|| self.i18n.t("comp_model_none"));
                    egui::ComboBox::from_id_salt("comp_model_picker")
                        .width(size::INPUT_W)
                        .selected_text(cur_name)
                        .show_ui(ui, |ui| {
                            for g in local_glbs {
                                let lbl = super::skin_import::model_card_label(g);
                                let is_cur = self.paint_glb.as_ref() == Some(g);
                                if ui.selectable_label(is_cur, lbl).clicked() && !is_cur {
                                    picked = Some(g.clone());
                                }
                            }
                        })
                        .response
                        .on_hover_text(self.i18n.t("comp_model_select_tip"));
                    ui.add(icons::image(ui.ctx(), Icon::ViewInAr, size::ICON, theme::TEXT_MUTED()));
                });
            }
        });
        ui.add_space(space::SM);
        (go_to, picked)
    }

    /// Composition → Textures: Manage (list | preview | adjust) or 3D paint
    /// (brush inspector | paint viewport), with the hero's texture library.
    fn draw_textures_section(&mut self, ui: &mut egui::Ui, busy: bool) {
        if let Some(ref r) = self.paint_renderer {
            if let Ok(guard) = r.lock() {
                self.composition
                    .sync_paintable_textures(guard.paintable_tex_names());
                self.composition.can_undo_paint = guard.can_undo_paint();
            }
        }
        if self.paint_glb.is_some() && self.composition.paintable_textures.is_empty() {
            ui.ctx().request_repaint();
        }
        let has_textures = self.composition.model_dir.is_some() && !self.composition.slots.is_empty();
        let paint_view = self.composition.mode == composition::CompositionMode::Paint3D
            && self.composition.model_dir.is_some();
        if !has_textures && !paint_view {
            ui_kit::empty_state(ui, Icon::Texture, &self.i18n.t("comp_empty_title"), &self.i18n.t("comp_no_model"));
            return;
        }

        let mut comp_action = draw_composition_page(ui, &mut self.composition, &self.i18n);

        let comp_part_groups = self
            .paint_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.scene_part_groups())
            .unwrap_or_default();

        ui_kit::side_panel("comp_tex_inspector", egui::panel::Side::Left).show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("comp_tex_inspector_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if paint_view {
                        let a = composition::draw_paint_controls(ui, &mut self.composition, &self.i18n);
                        keep_first(&mut comp_action, a);
                        if !comp_part_groups.is_empty() {
                            ui.add_space(space::SM);
                            editor::draw_model_parts_ui(
                                ui,
                                &comp_part_groups,
                                &mut self.composition.hidden_parts,
                                &mut self.composition.part_search,
                                &self.i18n,
                                "paint_parts",
                            );
                            ui.add_space(space::SM);
                            ui_kit::divider(ui);
                            self.paint_settings.lock().unwrap().hidden_parts =
                                self.composition.hidden_parts.clone();
                        }
                    } else {
                        composition::draw_texture_list(ui, &mut self.composition, &self.i18n);
                    }
                    if has_textures {
                        let a = composition::draw_library_section(ui, &mut self.composition, &self.i18n);
                        keep_first(&mut comp_action, a);
                    }
                });
        });

        if paint_view {
            egui::CentralPanel::default()
                .frame(ui_kit::central_frame(0.0))
                .show_inside(ui, |ui| {
                    self.draw_paint_viewport(ui, busy);
                });
        } else {
            ui_kit::side_panel("comp_tex_adjust", egui::panel::Side::Right).show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("comp_tex_adjust_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let a = composition::draw_texture_adjust(ui, &mut self.composition, &self.i18n);
                        keep_first(&mut comp_action, a);
                    });
            });
            egui::CentralPanel::default()
                .frame(ui_kit::central_frame(space::LG))
                .show_inside(ui, |ui| {
                    composition::draw_texture_preview(ui, &mut self.composition, &self.i18n);
                });
        }
        if has_textures {
            // Emit override changes in both Manage and Paint3D modes.
            composition::flush_overrides(&mut self.composition, &mut comp_action);
        }

        match comp_action {
            CompositionAction::None => {}
            CompositionAction::OverridesChanged(table) => {
                if let Some(ref r) = self.paint_renderer {
                    if let Ok(mut guard) = r.lock() {
                        guard.set_texture_overrides(table);
                    }
                }
            }
            CompositionAction::OpenExternal(path) => {
                self.open_with_system(&path);
            }
            CompositionAction::Log(msg) => {
                Self::push_log(&self.state, msg);
            }
            CompositionAction::BeginPaint => {
                let sources = self.composition.paint_sources();
                let locked = self.composition.paint_target.clone();
                if let Some(ref r) = self.paint_renderer {
                    if let Ok(mut guard) = r.lock() {
                        match guard.begin_paint(locked, sources) {
                            Ok(()) => Self::push_log(
                                &self.state,
                                "3D paint session started.",
                            ),
                            Err(e) => {
                                self.composition.painting = false;
                                Self::push_log(&self.state, e);
                            }
                        }
                    }
                }
            }
            CompositionAction::CommitPaint => self.commit_paint_session(),
            CompositionAction::UndoPaint => {
                if let Some(ref r) = self.paint_renderer {
                    if let Ok(mut guard) = r.lock() {
                        if guard.undo_paint() {
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
            CompositionAction::CancelPaint => {
                if let Some(ref r) = self.paint_renderer {
                    if let Ok(mut guard) = r.lock() {
                        guard.cancel_paint();
                    }
                }
                Self::push_log(&self.state, "3D paint cancelled.");
            }
            CompositionAction::SaveToLibrary(preset_name) => {
                match self.composition.save_current_to_library(&preset_name) {
                    Ok(saved) => {
                        self.refresh_library_hero_textures();
                        Self::push_log(
                            &self.state,
                            format!("Saved composition '{}' to hero texture library.", saved),
                        );
                    }
                    Err(e) => Self::push_log(&self.state, e),
                }
            }
            CompositionAction::LoadLibraryPreset(idx) => {
                match self.composition.load_library_preset(idx) {
                    Ok(loaded) => {
                        let table = self.composition.override_table();
                        self.composition.overrides_dirty = false;
                        if let Some(ref r) = self.paint_renderer {
                            if let Ok(mut guard) = r.lock() {
                                guard.cancel_paint();
                                guard.set_texture_overrides(table);
                            }
                        }
                        Self::push_log(
                            &self.state,
                            format!("Loaded hero texture preset '{}'.", loaded),
                        );
                    }
                    Err(e) => Self::push_log(&self.state, e),
                }
            }
            CompositionAction::DeleteLibraryPreset(idx) => {
                match self.composition.delete_library_preset(idx) {
                    Ok(deleted) => {
                        self.refresh_library_hero_textures();
                        Self::push_log(
                            &self.state,
                            format!("Deleted hero texture preset '{}'.", deleted),
                        );
                    }
                    Err(e) => Self::push_log(&self.state, e),
                }
            }
        }
    }
}
