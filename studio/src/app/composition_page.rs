//! Composition page: section navigation (Model / Textures / Backgrounds / Mod),
//! the model picker, and dispatch to each section plus `CompositionAction`s.

use crate::*;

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
        // Section switch: the Model (its mesh, pieces, textures and paint)
        // first, then the Background Builder and the texture-only Mod export.
        let in_model = matches!(self.comp_section, CompositionSection::Model | CompositionSection::Textures);
        let mut go_to: Option<CompositionSection> = None;
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (sec, icon, key, active) in [
                    (CompositionSection::Model, Icon::DeployedCode, "comp_sec_model", in_model),
                    (CompositionSection::Backgrounds, Icon::Public, "comp_sec_backgrounds", self.comp_section == CompositionSection::Backgrounds),
                    (CompositionSection::Mod, Icon::Share, "comp_sec_mod", self.comp_section == CompositionSection::Mod),
                ] {
                    if ui.add(icons::toggle_button(&ctx, active, icon, &self.i18n.t(key))).clicked() && !active {
                        go_to = Some(sec);
                    }
                }
            });
            if in_model {
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    for (sec, icon, key) in [
                        (CompositionSection::Model, Icon::ViewInAr, "comp_sub_mesh"),
                        (CompositionSection::Textures, Icon::Brush, "comp_sec_textures"),
                    ] {
                        let active = self.comp_section == sec;
                        if ui.add(icons::toggle_button(&ctx, active, icon, &self.i18n.t(key))).clicked() && !active {
                            go_to = Some(sec);
                        }
                    }
                });
            }
        });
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
                self.model_editor.reload_textures(&ctx);
            }
            self.comp_section = sec;
        }
        if self.comp_section == CompositionSection::Backgrounds {
            self.draw_background_builder(ui, local_glbs, local_maps);
            return;
        }
        // Direct model selector inside Composition (never loads any background
        // and never changes Editor's scene or channels).
        let mut picked_paint_glb: Option<PathBuf> = None;
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(icons::image(&ctx, Icon::ViewInAr, 15.0, theme::ACCENT_AMBER()));
                ui.strong(
                    egui::RichText::new(self.i18n.t("comp_model_select"))
                        .color(theme::ACCENT_AMBER()),
                );
                let cur_name = self
                    .paint_glb
                    .as_ref().map(|p| super::skin_import::model_card_label(p)).unwrap_or_else(|| "...".into());
                egui::ComboBox::from_id_salt("comp_model_picker")
                    .width(260.0)
                    .selected_text(cur_name)
                    .show_ui(ui, |ui| {
                        for g in local_glbs {
                            let lbl = super::skin_import::model_card_label(g);
                            let is_cur = self.paint_glb.as_ref() == Some(g);
                            if ui.selectable_label(is_cur, lbl).clicked() && !is_cur {
                                picked_paint_glb = Some(g.clone());
                            }
                        }
                    });
            });
        });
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
        if let Some(ref r) = self.paint_renderer {
            if let Ok(guard) = r.lock() {
                self.composition
                    .sync_paintable_textures(guard.paintable_tex_names());
                self.composition.can_undo_paint = guard.can_undo_paint();
            }
        }
        if self.paint_glb.is_some()
            && self.composition.paintable_textures.is_empty()
        {
            ui.ctx().request_repaint();
        }
        let mut comp_action =
            draw_composition_page(ui, &mut self.composition, &self.i18n);

        let comp_part_groups = self
            .paint_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.scene_part_groups())
            .unwrap_or_default();

        // 3D paint mode: brush controls + parts toggle on the left,
        // dedicated Paint 3D viewport (isolated from Editor) on the right.
        if self.composition.mode == composition::CompositionMode::Paint3D
            && self.composition.model_dir.is_some()
        {
            let avail_h = ui.available_height();
            ui.allocate_ui(egui::vec2(ui.available_width(), avail_h), |ui| {
                ui.columns(2, |cols| {
                crate::ui_kit::clip_columns(cols);
                    egui::ScrollArea::vertical()
                        .id_salt("paint_left_scroll")
                        .max_height(avail_h)
                        .show(&mut cols[0], |ui| {
                            let a = composition::draw_paint_controls(
                                ui,
                                &mut self.composition,
                                &self.i18n,
                            );
                            if let CompositionAction::None = comp_action {
                                comp_action = a;
                            }
                            if !comp_part_groups.is_empty() {
                                ui.add_space(6.0);
                                theme::card_frame().show(ui, |ui| {
                                    editor::draw_model_parts_ui(
                                        ui,
                                        &comp_part_groups,
                                        &mut self.composition.hidden_parts,
                                        &mut self.composition.part_search,
                                        &self.i18n,
                                        "paint_parts",
                                    );
                                });
                                self.paint_settings.lock().unwrap().hidden_parts =
                                    self.composition.hidden_parts.clone();
                            }
                        });
                    self.draw_paint_viewport(&mut cols[1], busy);
                });
            });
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
