//! Side panel of Composition → Model (see `model_editor.rs`): tools, pieces,
//! painting and the build / save buttons.

use std::collections::BTreeMap;

use super::model_editor::{list_projects, projects_dir, rel, ModelTool, XformMode};
use crate::modding::mesh_edit::Brush;
use crate::modding::mod_export::mod_slug;
use crate::*;

impl StudioApp {
    pub(crate) fn draw_model_tools(&mut self, ui: &mut egui::Ui, picked: &Path, root: &Path, busy: bool) {
        let ctx = ui.ctx().clone();
        let i18n = &self.i18n;
        let me = &mut self.model_editor;
        let err_col = egui::Color32::from_rgb(230, 90, 80);
        let small = |s: String| egui::RichText::new(s).small().color(theme::TEXT_MUTED());

        // ---- header
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(icons::image(&ctx, Icon::DeployedCode, 15.0, theme::ACCENT_AMBER()));
                ui.strong(egui::RichText::new(i18n.t("me_title")).color(theme::ACCENT_AMBER()));
            });
            ui.label(small(i18n.t("me_intro")));
            if let Some(g) = &me.glb {
                let label = match &me.project {
                    Some(p) => format!("{} → {}", super::skin_import::model_card_label(g), p.file_name().and_then(|s| s.to_str()).unwrap_or("")),
                    None => super::skin_import::model_card_label(g),
                };
                ui.label(egui::RichText::new(label).small().strong());
            }
            if me.glb.as_deref() != Some(picked) || me.project.is_some() {
                let txt = i18n.tf("me_load_this", "name", super::skin_import::model_card_label(picked));
                if ui.add_enabled(me.loading_what.is_none(), egui::Button::new(txt)).clicked() {
                    me.start_load(picked.to_path_buf(), root.to_path_buf(), &ctx);
                }
            }
            if me.dirty() {
                ui.label(egui::RichText::new(i18n.t("me_unsaved")).small().color(theme::ACCENT_AMBER()));
            }
            ui.horizontal(|ui| {
                let paint_undo = me.tool == ModelTool::Paint && me.paint.can_undo();
                let (can_undo, can_redo) = me.mesh.as_ref().map(|m| (m.can_undo() || paint_undo, m.can_redo())).unwrap_or((false, false));
                if ui.add_enabled(can_undo, icons::small_button(&ctx, Icon::Undo, "")).on_hover_text(i18n.t("me_undo")).clicked() {
                    me.undo();
                }
                if ui.add_enabled(can_redo, icons::small_button(&ctx, Icon::Redo, "")).on_hover_text(i18n.t("me_redo")).clicked() {
                    me.mesh.as_mut().unwrap().redo();
                }
                ui.checkbox(&mut me.textured, i18n.t("me_textured"));
            });
        });
        if me.mesh.is_none() {
            if let Some(Err(e)) = &me.message {
                ui.colored_label(err_col, e);
            }
            return;
        }

        // ---- tools
        theme::card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (t, icon, key) in [
                    (ModelTool::Sculpt, Icon::Face, "me_tool_sculpt"),
                    (ModelTool::Select, Icon::MyLocation, "me_tool_select"),
                    (ModelTool::Transform, Icon::OpenWith, "me_tool_move"),
                    (ModelTool::Paint, Icon::Brush, "me_tool_paint"),
                ] {
                    if ui.add(icons::toggle_button(&ctx, me.tool == t, icon, &i18n.t(key))).clicked() {
                        me.tool = t;
                    }
                }
            });
            ui.add_space(4.0);
            match me.tool {
                ModelTool::Sculpt => {
                    ui.horizontal_wrapped(|ui| {
                        for (b, key) in [
                            (Brush::Grab, "me_brush_grab"),
                            (Brush::Inflate, "me_brush_inflate"),
                            (Brush::Smooth, "me_brush_smooth"),
                            (Brush::Flatten, "me_brush_flatten"),
                        ] {
                            ui.selectable_value(&mut me.brush, b, i18n.t(key));
                        }
                    });
                    ui.add(egui::Slider::new(&mut me.radius, 0.005..=0.4).logarithmic(true).text(i18n.t("me_radius")).suffix(" m"));
                    if me.brush != Brush::Grab {
                        ui.add(egui::Slider::new(&mut me.strength, 0.02..=1.0).text(i18n.t("me_strength")));
                    }
                    ui.checkbox(&mut me.symmetric, i18n.t("me_symmetry"));
                }
                ModelTool::Select | ModelTool::Transform => {
                    if me.tool == ModelTool::Select {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut me.modeling.box_mode, false, i18n.t("me_sel_brush"));
                            ui.selectable_value(&mut me.modeling.box_mode, true, i18n.t("me_sel_box")).on_hover_text("B");
                        });
                        ui.add(egui::Slider::new(&mut me.radius, 0.002..=0.4).logarithmic(true).text(i18n.t("me_radius")).suffix(" m"));
                    } else {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut me.xform, XformMode::Move, i18n.t("me_move"));
                            ui.selectable_value(&mut me.xform, XformMode::Rotate, i18n.t("me_rotate"));
                            ui.selectable_value(&mut me.xform, XformMode::Scale, i18n.t("me_scale"));
                        });
                        ui.add(egui::Slider::new(&mut me.soft, 0.0..=0.4).text(i18n.t("me_soft")).suffix(" m"));
                    }
                    ui.checkbox(&mut me.symmetric, i18n.t("me_symmetry"));
                    let mesh = me.mesh.as_mut().unwrap();
                    ui.label(small(i18n.tf("me_selected", "count", mesh.selection.len())));
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!mesh.selection.is_empty(), egui::Button::new(i18n.t("me_select_clear"))).clicked() {
                            mesh.clear_selection();
                        }
                        if ui.add_enabled(!mesh.selection.is_empty(), icons::small_button(&ctx, Icon::Delete, &i18n.t("me_select_delete"))).clicked() {
                            mesh.delete_selected_faces();
                        }
                    });
                }
                ModelTool::Paint => {
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("me_paint_color"));
                        ui.color_edit_button_srgba(&mut me.paint_color);
                    });
                    ui.add(egui::Slider::new(&mut me.radius, 0.003..=0.3).logarithmic(true).text(i18n.t("me_radius")).suffix(" m"));
                    ui.add(egui::Slider::new(&mut me.paint_opacity, 0.05..=1.0).text(i18n.t("me_opacity")));
                    ui.add(egui::Slider::new(&mut me.paint_hardness, 0.0..=0.95).text(i18n.t("me_hardness")));
                    ui.separator();
                    // Print an image on the selected faces.
                    ui.strong(i18n.t("me_print_title"));
                    ui.label(small(i18n.t("me_print_hint")));
                    ui.horizontal(|ui| {
                        if ui.add(icons::small_button(&ctx, Icon::Image, &i18n.t("me_print_pick"))).clicked() {
                            if let Some(f) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp", "tga"]).pick_file() {
                                match image::open(&f) {
                                    Ok(img) => me.pattern = Some((f, img.to_rgba8())),
                                    Err(e) => me.message = Some(Err(format!("{}: {e}", f.display()))),
                                }
                            }
                        }
                        if let Some((p, _)) = &me.pattern {
                            ui.add(egui::Label::new(small(p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string())).truncate());
                        }
                    });
                    ui.add(egui::Slider::new(&mut me.pattern_tile, 0.03..=1.5).logarithmic(true).text(i18n.t("me_print_tile")).suffix(" m"));
                    ui.add(egui::Slider::new(&mut me.keep_shading, 0.0..=1.0).text(i18n.t("me_print_shading")));
                    let sel = me.mesh.as_ref().map(|m| m.selection.len()).unwrap_or(0);
                    ui.label(small(i18n.tf("me_selected", "count", sel)));
                    if ui.add_enabled(me.pattern.is_some() && sel > 0, egui::Button::new(i18n.t("me_print_apply"))).clicked() {
                        me.message = Some(me.print_pattern().map(|n| i18n.tf("me_print_done", "count", n)));
                    }
                    ui.separator();
                    if ui.add_enabled(me.paint.any_dirty(), icons::small_button(&ctx, Icon::Save, &i18n.t("me_save_textures"))).clicked() {
                        me.save_textures();
                        me.message = Some(Ok(i18n.t("me_textures_saved")));
                    }
                }
            }
        });

        // ---- body sections, selection operations, plain body
        super::model_sections_panel::draw_sections(me, ui, &ctx, i18n);

        // ---- pieces, grouped by object
        theme::card_frame().show(ui, |ui| {
            ui.strong(i18n.t("me_parts"));
            ui.label(small(i18n.t("me_part_tip")));
            let pieces: Vec<_> = me.pieces().to_vec();
            let mesh = me.mesh.as_mut().unwrap();
            let mut by_obj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for (i, p) in pieces.iter().enumerate() {
                by_obj.entry(p.obj).or_default().push(i);
            }
            for (obj, list) in by_obj {
                let o = &mesh.export.objects[obj];
                let short = o.name.rsplit('.').next().unwrap_or(&o.name).to_string();
                let all: Vec<u32> = (0..o.triangles.len() as u32).collect();
                let obj_deleted = mesh.deleted[obj].iter().all(|&d| d);
                let obj_hidden = mesh.hidden[obj].iter().all(|&h| h);
                ui.horizontal(|ui| {
                    let mut keep = !obj_deleted;
                    if ui.checkbox(&mut keep, "").on_hover_text(i18n.t("me_part_keep")).changed() {
                        mesh.set_tris_deleted(obj, &all, !keep);
                    }
                    let eye = if obj_hidden { Icon::VisibilityOff } else { Icon::Visibility };
                    if ui.add(icons::small_button(&ctx, eye, "")).on_hover_text(i18n.t("me_part_hide")).clicked() {
                        mesh.set_tris_hidden(obj, &all, !obj_hidden);
                    }
                    ui.strong(egui::RichText::new(format!("{short} ({})", list.len())).small());
                });
                egui::CollapsingHeader::new(egui::RichText::new(i18n.t("me_pieces")).small())
                    .id_salt(("me_obj", obj))
                    .default_open(list.len() <= 12)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt(("me_obj_list", obj)).max_height(220.0).show(ui, |ui| {
                            for (k, &pi) in list.iter().enumerate() {
                                let p = &pieces[pi];
                                let deleted = p.tris.iter().all(|&t| mesh.deleted[obj][t as usize]);
                                let hidden = p.tris.iter().all(|&t| mesh.hidden[obj][t as usize]);
                                ui.horizontal(|ui| {
                                    let mut keep = !deleted;
                                    if ui.checkbox(&mut keep, "").changed() {
                                        mesh.set_tris_deleted(obj, &p.tris, !keep);
                                    }
                                    let eye = if hidden { Icon::VisibilityOff } else { Icon::Visibility };
                                    if ui.add(icons::small_button(&ctx, eye, "")).on_hover_text(i18n.t("me_part_hide")).clicked() {
                                        mesh.set_tris_hidden(obj, &p.tris, !hidden);
                                    }
                                    let mat = mesh.export.objects[obj].materials.get(p.slot as usize).cloned().unwrap_or_default();
                                    let h = ((p.max.z + p.min.z) * 50.0).round() as i32;
                                    let txt = egui::RichText::new(format!("{} {} · {mat} · {} tris · {h} cm", i18n.t("me_piece"), k + 1, p.tris.len())).small();
                                    let resp = ui.add(egui::Label::new(if deleted { txt.strikethrough() } else { txt }).truncate().sense(egui::Sense::click()));
                                    if resp.on_hover_text(i18n.t("me_part_select")).clicked() {
                                        mesh.clear_selection();
                                        mesh.select_tris(obj, &p.tris);
                                    }
                                });
                            }
                        });
                    });
            }
        });

        // ---- save / build
        theme::card_frame().show(ui, |ui| {
            let glb = me.glb.clone().unwrap_or_else(|| picked.to_path_buf());
            if me.name.trim().is_empty() {
                me.name = format!("{} model", super::skin_import::model_card_label(&glb).replace(" · ", " "));
            }
            ui.horizontal(|ui| {
                ui.label(i18n.t("mod_name"));
                ui.add(egui::TextEdit::singleline(&mut me.name).desired_width(170.0));
            });
            let slug = mod_slug(&me.name);
            let projects = projects_dir(root, &glb);
            if ui.add(icons::small_button(&ctx, Icon::Save, &i18n.t("me_save"))).clicked() {
                me.message = Some(me.save_project(root).map(|dir| i18n.tf("me_saved", "path", rel(root, &dir))));
            }
            let saved = list_projects(&projects);
            if !saved.is_empty() {
                ui.label(egui::RichText::new(i18n.t("me_projects")).small().strong());
                for p in saved {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(p.file_name().and_then(|s| s.to_str()).unwrap_or("")).small());
                        let open = egui::Button::new(egui::RichText::new(i18n.t("me_open")).small());
                        if ui.add_enabled(me.loading_what.is_none() && me.project.as_ref() != Some(&p), open).clicked() {
                            me.start_load(p.clone(), root.to_path_buf(), &ctx);
                        }
                    });
                }
            }
            ui.add_space(6.0);
            ui.label(small(i18n.tf("mod_output", "path", format!("renders/mods/{slug}/pak01_dir.vpk"))));
        });
        let build = ui.add_enabled(!busy, egui::Button::new(i18n.t("me_build")).min_size(egui::vec2(ui.available_width(), 28.0))).clicked();
        let blend = ui
            .add_enabled(!busy, icons::small_button(&ctx, Icon::IosShare, &i18n.t("me_export_blend")))
            .on_hover_text(i18n.t("me_export_blend_tip"))
            .clicked();
        if let Some(m) = &me.message {
            match m {
                Ok(s) => ui.label(egui::RichText::new(s).small().color(theme::ACCENT_GREEN())),
                Err(e) => ui.colored_label(err_col, e),
            };
        }
        match me.last.lock().ok().and_then(|g| g.clone()) {
            Some(Ok(msg)) => {
                ui.label(egui::RichText::new(msg).small().color(theme::ACCENT_GREEN()));
            }
            Some(Err(e)) => {
                ui.colored_label(err_col, e);
            }
            None => {}
        }
        if build {
            self.run_model_mod_build(root);
        }
        if blend {
            self.run_model_blend_export(root);
        }
    }
}
