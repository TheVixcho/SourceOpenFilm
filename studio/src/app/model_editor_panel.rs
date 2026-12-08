//! Inspector of Composition → Model (see `model_editor.rs`): the model, the
//! active tool's options, body sections, pieces and the save / build actions.
//! The tool switch, undo / redo and view toggles live in the viewport toolbar.

use std::collections::BTreeMap;

use super::model_editor::{list_projects, projects_dir, rel, ModelTool, XformMode};
use crate::modding::mesh_edit::Brush;
use crate::modding::mod_export::mod_slug;
use crate::theme::{size, space};
use crate::ui_kit::{self, Btn, BtnSize, Tab, Tone};
use crate::*;

/// Logarithmic slider in a property row (label left, value box right).
pub(super) fn prop_slider_log(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> egui::Response {
    ui_kit::property_row(ui, label, |ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - size::CONTROL * 2.5).max(size::CONTROL * 2.0);
        ui.add(egui::Slider::new(value, range).logarithmic(true).suffix(suffix))
    })
}

/// One button of an [`action_grid`].
pub(super) struct GridAction<'a> {
    pub(super) label: String,
    pub(super) enabled: bool,
    pub(super) shortcut: Option<&'a str>,
    pub(super) tooltip: Option<String>,
}

impl<'a> GridAction<'a> {
    pub(super) fn new(label: String, enabled: bool) -> Self {
        Self { label, enabled, shortcut: None, tooltip: None }
    }
    pub(super) fn keys(mut self, k: &'a str) -> Self {
        self.shortcut = Some(k);
        self
    }
    pub(super) fn tip(mut self, t: String) -> Self {
        self.tooltip = Some(t);
        self
    }
}

/// Equal-width compact buttons, `cols` per row (shortcuts in the tooltips).
/// Returns the index of the clicked one.
pub(super) fn action_grid(ui: &mut egui::Ui, cols: usize, items: Vec<GridAction>) -> Option<usize> {
    let cols = cols.max(1);
    let gap = space::XS;
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(size::CONTROL);
    let mut clicked = None;
    let mut it = items.into_iter().enumerate().peekable();
    while it.peek().is_some() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for _ in 0..cols {
                let Some((i, a)) = it.next() else { break };
                let mut b = Btn::secondary(a.label).size(BtnSize::Sm).min_width(w);
                if let Some(t) = a.tooltip {
                    b = b.tooltip(t);
                }
                if let Some(k) = a.shortcut {
                    b = b.shortcut(k);
                }
                if ui.add_enabled(a.enabled, b).clicked() {
                    clicked = Some(i);
                }
            }
        });
    }
    clicked
}

/// Group of selectable buttons acting as one choice (used where an option
/// has a keyboard shortcut, which a plain segmented control cannot show).
pub(super) fn choice_buttons<T: PartialEq + Copy>(ui: &mut egui::Ui, current: &mut T, items: &[(T, String, Option<&str>)]) {
    let n = items.len().max(1) as f32;
    let gap = space::XS;
    let w = ((ui.available_width() - gap * (n - 1.0)) / n).max(size::CONTROL);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (v, label, keys) in items {
            let mut b = Btn::ghost(label.clone()).size(BtnSize::Sm).min_width(w).selected(*current == *v);
            if let Some(k) = keys {
                b = b.shortcut(*k);
            }
            if ui.add(b).clicked() {
                *current = *v;
            }
        }
    });
}

/// Success / error message of the last action.
pub(super) fn message_callout(ui: &mut egui::Ui, m: &Result<String, String>) {
    match m {
        Ok(s) => ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, s.clone()),
        Err(e) => ui_kit::callout(ui, Tone::Danger, Icon::Error, e.clone()),
    }
}

impl StudioApp {
    pub(crate) fn draw_model_tools(&mut self, ui: &mut egui::Ui, picked: &Path, root: &Path, busy: bool) {
        let ctx = ui.ctx().clone();
        let i18n = &self.i18n;
        let me = &mut self.model_editor;

        // ---- model
        let title = i18n.t("me_title");
        ui_kit::Section::new("me_model", &title).icon(Icon::DeployedCode).show(ui, |ui| {
            if let Some(g) = &me.glb {
                let label = match &me.project {
                    Some(p) => format!("{} / {}", super::skin_import::model_card_label(g), p.file_name().and_then(|s| s.to_str()).unwrap_or("")),
                    None => super::skin_import::model_card_label(g),
                };
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(theme::strong(label)).truncate());
                    if me.dirty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui_kit::badge(ui, &i18n.t("me_unsaved"), Tone::Warning);
                        });
                    }
                });
            }
            if me.glb.as_deref() != Some(picked) || me.project.is_some() {
                let txt = i18n.tf("me_load_this", "name", super::skin_import::model_card_label(picked));
                if ui.add_enabled(me.loading_what.is_none(), Btn::secondary(txt).icon(Icon::FolderOpen).fill_width()).clicked() {
                    me.start_load(picked.to_path_buf(), root.to_path_buf(), &ctx);
                }
            }
            ui_kit::hint(ui, i18n.t("me_intro"));
        });
        if me.mesh.is_none() {
            if let Some(m @ Err(_)) = &me.message {
                message_callout(ui, m);
            }
            return;
        }

        // ---- active tool options
        let (tool_key, tool_icon) = match me.tool {
            ModelTool::Sculpt => ("me_tool_sculpt", Icon::Face),
            ModelTool::Select => ("me_tool_select", Icon::MyLocation),
            ModelTool::Transform => ("me_tool_move", Icon::OpenWith),
            ModelTool::Paint => ("me_tool_paint", Icon::Brush),
        };
        let title = i18n.t(tool_key);
        ui_kit::Section::new("me_tool_opts", &title).icon(tool_icon).show(ui, |ui| match me.tool {
            ModelTool::Sculpt => {
                let tabs = [
                    Tab::new(Brush::Grab, Icon::OpenWith, i18n.t("me_brush_grab")),
                    Tab::new(Brush::Inflate, Icon::Add, i18n.t("me_brush_inflate")),
                    Tab::new(Brush::Smooth, Icon::Tune, i18n.t("me_brush_smooth")),
                    Tab::new(Brush::Flatten, Icon::Remove, i18n.t("me_brush_flatten")),
                ];
                if let Some(b) = ui_kit::segmented(ui, me.brush, &tabs) {
                    me.brush = b;
                }
                ui.add_space(space::XS);
                prop_slider_log(ui, &i18n.t("me_radius"), &mut me.radius, 0.005..=0.4, " m");
                if me.brush != Brush::Grab {
                    ui_kit::prop_slider(ui, &i18n.t("me_strength"), &mut me.strength, 0.02..=1.0);
                }
                ui_kit::prop_toggle(ui, &i18n.t("me_symmetry"), &mut me.symmetric);
            }
            ModelTool::Select | ModelTool::Transform => {
                if me.tool == ModelTool::Select {
                    choice_buttons(
                        ui,
                        &mut me.modeling.box_mode,
                        &[(false, i18n.t("me_sel_brush"), None), (true, i18n.t("me_sel_box"), Some("B"))],
                    );
                    ui.add_space(space::XS);
                    prop_slider_log(ui, &i18n.t("me_radius"), &mut me.radius, 0.002..=0.4, " m");
                } else {
                    let tabs = [
                        Tab::new(XformMode::Move, Icon::OpenWith, i18n.t("me_move")),
                        Tab::new(XformMode::Rotate, Icon::Rotate360, i18n.t("me_rotate")),
                        Tab::new(XformMode::Scale, Icon::AspectRatio, i18n.t("me_scale")),
                    ];
                    if let Some(x) = ui_kit::segmented(ui, me.xform, &tabs) {
                        me.xform = x;
                    }
                    ui.add_space(space::XS);
                    ui_kit::prop_slider_suffix(ui, &i18n.t("me_soft"), &mut me.soft, 0.0..=0.4, " m");
                }
                ui_kit::prop_toggle(ui, &i18n.t("me_symmetry"), &mut me.symmetric);
                let mesh = me.mesh.as_mut().unwrap();
                ui_kit::hint(ui, i18n.tf("me_selected", "count", mesh.selection.len()));
                let has = !mesh.selection.is_empty();
                match action_grid(
                    ui,
                    2,
                    vec![
                        GridAction::new(i18n.t("me_select_clear"), has),
                        GridAction::new(i18n.t("me_select_delete"), has).keys("X / Delete"),
                    ],
                ) {
                    Some(0) => mesh.clear_selection(),
                    Some(1) => {
                        mesh.delete_selected_faces();
                    }
                    _ => {}
                }
            }
            ModelTool::Paint => {
                ui_kit::property_row(ui, &i18n.t("me_paint_color"), |ui| {
                    ui.color_edit_button_srgba(&mut me.paint_color);
                });
                prop_slider_log(ui, &i18n.t("me_radius"), &mut me.radius, 0.003..=0.3, " m");
                ui_kit::prop_slider(ui, &i18n.t("me_opacity"), &mut me.paint_opacity, 0.05..=1.0);
                ui_kit::prop_slider(ui, &i18n.t("me_hardness"), &mut me.paint_hardness, 0.0..=0.95);
                ui.add_space(space::XS);
                let save = Btn::secondary(i18n.t("me_save_textures")).icon(Icon::Save).fill_width();
                if ui.add_enabled(me.paint.any_dirty(), save).clicked() {
                    me.save_textures();
                    me.message = Some(Ok(i18n.t("me_textures_saved")));
                }
            }
        });

        // ---- print an image on the selected faces (paint tool)
        if me.tool == ModelTool::Paint {
            let title = i18n.t("me_print_title");
            ui_kit::Section::new("me_print", &title).icon(Icon::Image).show(ui, |ui| {
                ui_kit::hint(ui, i18n.t("me_print_hint"));
                ui_kit::property_row(ui, &i18n.t("me_print_image"), |ui| {
                    if ui.add(Btn::secondary(i18n.t("me_print_pick")).icon(Icon::Image).size(BtnSize::Sm)).clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp", "tga"]).pick_file() {
                            match image::open(&f) {
                                Ok(img) => me.pattern = Some((f, img.to_rgba8())),
                                Err(e) => me.message = Some(Err(format!("{}: {e}", f.display()))),
                            }
                        }
                    }
                    if let Some((p, _)) = &me.pattern {
                        ui.add(egui::Label::new(theme::caption(p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string())).truncate());
                    }
                });
                prop_slider_log(ui, &i18n.t("me_print_tile"), &mut me.pattern_tile, 0.03..=1.5, " m");
                ui_kit::prop_slider(ui, &i18n.t("me_print_shading"), &mut me.keep_shading, 0.0..=1.0);
                let sel = me.mesh.as_ref().map(|m| m.selection.len()).unwrap_or(0);
                ui_kit::hint(ui, i18n.tf("me_selected", "count", sel));
                let apply = Btn::secondary(i18n.t("me_print_apply")).icon(Icon::Brush).fill_width();
                if ui.add_enabled(me.pattern.is_some() && sel > 0, apply).clicked() {
                    me.message = Some(me.print_pattern().map(|n| i18n.tf("me_print_done", "count", n)));
                }
            });
        }

        // ---- body sections, selection operations, plain body
        super::model_sections_panel::draw_sections(me, ui, &ctx, i18n);

        // ---- pieces, grouped by object
        let pieces: Vec<_> = me.pieces().to_vec();
        let title = i18n.t("me_parts");
        ui_kit::Section::new("me_parts", &title)
            .icon(Icon::Category)
            .subtitle(pieces.len().to_string())
            .show(ui, |ui| {
                ui_kit::hint(ui, i18n.t("me_part_tip"));
                ui.add_space(space::XS);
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
                    let open_id = ui.make_persistent_id(("me_obj_open", obj));
                    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(open_id, list.len() <= 12));
                    let mut keep = !obj_deleted;
                    let mut toggle_hide = false;
                    let row = ui_kit::list_row(ui, ("me_obj", obj), false, |ui, _| {
                        let chev = if open { Icon::ExpandMore } else { Icon::ChevronRight };
                        if ui_kit::icon_button_sm(ui, chev, &i18n.t("me_pieces")).clicked() {
                            open = !open;
                        }
                        ui_kit::toggle(ui, &mut keep).on_hover_text(i18n.t("me_part_keep"));
                        let eye = if obj_hidden { Icon::VisibilityOff } else { Icon::Visibility };
                        if ui_kit::icon_toggle_sm(ui, eye, obj_hidden, &i18n.t("me_part_hide")).clicked() {
                            toggle_hide = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui_kit::badge(ui, &list.len().to_string(), Tone::Neutral);
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(theme::strong(&short)).truncate());
                            });
                        });
                    });
                    if row.clicked() {
                        open = !open;
                    }
                    ui.data_mut(|d| d.insert_persisted(open_id, open));
                    if keep == obj_deleted {
                        mesh.set_tris_deleted(obj, &all, !keep);
                    }
                    if toggle_hide {
                        mesh.set_tris_hidden(obj, &all, !obj_hidden);
                    }
                    if !open {
                        continue;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(("me_obj_list", obj))
                        .max_height(size::SIDE_PANEL_MIN)
                        .show(ui, |ui| {
                            for (k, &pi) in list.iter().enumerate() {
                                let p = &pieces[pi];
                                let deleted = p.tris.iter().all(|&t| mesh.deleted[obj][t as usize]);
                                let hidden = p.tris.iter().all(|&t| mesh.hidden[obj][t as usize]);
                                let mat = mesh.export.objects[obj].materials.get(p.slot as usize).cloned().unwrap_or_default();
                                let h = ((p.max.z + p.min.z) * 50.0).round() as i32;
                                let txt = format!("{} {} · {mat} · {} tris · {h} cm", i18n.t("me_piece"), k + 1, p.tris.len());
                                let mut keep = !deleted;
                                let mut toggle_hide = false;
                                let row = ui_kit::list_row(ui, ("me_piece", obj, k), false, |ui, hovered| {
                                    ui.add_space(size::CONTROL_SM);
                                    ui_kit::toggle(ui, &mut keep).on_hover_text(i18n.t("me_part_keep"));
                                    if hovered || hidden {
                                        let eye = if hidden { Icon::VisibilityOff } else { Icon::Visibility };
                                        if ui_kit::icon_toggle_sm(ui, eye, hidden, &i18n.t("me_part_hide")).clicked() {
                                            toggle_hide = true;
                                        }
                                    } else {
                                        ui.add_space(size::CONTROL_SM);
                                    }
                                    let t = theme::caption(txt.clone());
                                    ui.add(egui::Label::new(if deleted { t.strikethrough() } else { t }).truncate());
                                });
                                if keep == deleted {
                                    mesh.set_tris_deleted(obj, &p.tris, !keep);
                                }
                                if toggle_hide {
                                    mesh.set_tris_hidden(obj, &p.tris, !hidden);
                                }
                                if row.on_hover_text(i18n.t("me_part_select")).clicked() {
                                    mesh.clear_selection();
                                    mesh.select_tris(obj, &p.tris);
                                }
                            }
                        });
                }
            });

        // ---- save / build
        let glb = me.glb.clone().unwrap_or_else(|| picked.to_path_buf());
        if me.name.trim().is_empty() {
            me.name = format!("{} model", super::skin_import::model_card_label(&glb).replace(" · ", " "));
        }
        let slug = mod_slug(&me.name);
        let projects = projects_dir(root, &glb);
        let mut build = false;
        let mut blend = false;
        let title = i18n.t("me_save_build");
        ui_kit::Section::new("me_save_build", &title).icon(Icon::Save).show(ui, |ui| {
            ui_kit::property_row(ui, &i18n.t("mod_name"), |ui| {
                ui.add(egui::TextEdit::singleline(&mut me.name).desired_width(ui.available_width()));
            });
            ui_kit::hint(ui, i18n.tf("mod_output", "path", format!("renders/mods/{slug}/pak01_dir.vpk")));
            ui.add_space(space::XS);
            if ui.add(Btn::secondary(i18n.t("me_save")).icon(Icon::Save).fill_width()).clicked() {
                me.message = Some(me.save_project(root).map(|dir| i18n.tf("me_saved", "path", rel(root, &dir))));
            }
            let saved = list_projects(&projects);
            if !saved.is_empty() {
                ui.add_space(space::SM);
                ui.label(theme::overline(i18n.t("me_projects")));
                for p in saved {
                    let is_cur = me.project.as_ref() == Some(&p);
                    let can_open = me.loading_what.is_none() && !is_cur;
                    let mut open = false;
                    ui_kit::list_row(ui, ("me_project", &p), is_cur, |ui, hovered| {
                        ui.add(icons::image(ui.ctx(), Icon::Folder, size::ICON, theme::TEXT_MUTED()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if hovered && ui.add_enabled(can_open, Btn::ghost(i18n.t("me_open")).size(BtnSize::Sm)).clicked() {
                                open = true;
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(p.file_name().and_then(|s| s.to_str()).unwrap_or("")).truncate());
                            });
                        });
                    });
                    if open && can_open {
                        me.start_load(p.clone(), root.to_path_buf(), &ctx);
                    }
                }
            }
            ui.add_space(space::SM);
            build = ui.add_enabled(!busy, Btn::primary(i18n.t("me_build")).icon(Icon::Build).fill_width()).clicked();
            blend = ui
                .add_enabled(!busy, Btn::secondary(i18n.t("me_export_blend")).icon(Icon::IosShare).fill_width().tooltip(i18n.t("me_export_blend_tip")))
                .clicked();
        });
        if let Some(m) = &me.message {
            ui.add_space(space::SM);
            message_callout(ui, m);
        }
        if let Some(last) = me.last.lock().ok().and_then(|g| g.clone()) {
            ui.add_space(space::SM);
            message_callout(ui, &last);
        }
        if build {
            self.run_model_mod_build(root);
        }
        if blend {
            self.run_model_blend_export(root);
        }
    }
}
