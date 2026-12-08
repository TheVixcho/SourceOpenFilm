//! Inspector sections of Composition → Model for working by body section (the
//! Animator's body-part grid, for vertices): pick / hide / isolate a section,
//! the selection operations and "plain body" (take the clothing off: remove
//! the gear, smooth the clothed sections, one colour).

use super::model_editor::ModelEditorUi;
use super::model_editor_panel::{action_grid, GridAction};
use crate::modding::mesh_edit::SelectOp;
use crate::modding::mesh_regions::BodyRegion;
use crate::theme::space;
use crate::ui_kit;
use crate::*;

/// A body section's identity colour. It is data, not styling: the same
/// colour the viewport's "colour by section" overlay paints.
fn region_color(c: [f32; 3]) -> egui::Color32 {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
    egui::Rgba::from_srgba_unmultiplied(r, g, b, 255).into()
}

/// Small identity-colour dot at the start of a list row (faded when hidden).
fn color_dot(ui: &mut egui::Ui, color: egui::Color32, faded: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(space::MD), egui::Sense::hover());
    let c = if faded { theme::with_alpha(color, 70) } else { color };
    ui.painter().circle_filled(rect.center(), space::XS, c);
}

pub(crate) fn draw_sections(me: &mut ModelEditorUi, ui: &mut egui::Ui, _ctx: &egui::Context, i18n: &I18n) {
    if me.mesh.is_none() {
        return;
    }
    let clothed: Vec<BodyRegion> = BodyRegion::CLOTHED.iter().copied().filter(|&r| r != BodyRegion::Gear).collect();
    let key = {
        let m = me.mesh.as_ref().unwrap();
        (m.topology_revision, m.hidden.iter().map(|h| h.iter().filter(|&&x| x).count()).sum::<usize>())
    };
    if me.modeling.section_cache.as_ref().is_none_or(|c| c.0 != key) {
        let pieces = me.pieces().to_vec();
        let m = me.mesh.as_ref().unwrap();
        let info = super::model_modal::SectionInfo {
            stats: m.region_stats(),
            gear: m.region_tris(&[BodyRegion::Gear]).len(),
            loose: m.loose_pieces(&pieces, &clothed),
        };
        me.modeling.section_cache = Some((key, info));
    }
    let info = me.modeling.section_cache.as_ref().unwrap().1.clone();
    let Some(mesh) = me.mesh.as_mut() else { return };

    // ---- body sections
    let title = i18n.t("me_sec_title");
    let mut show_all = false;
    let show_all_tip = i18n.t("me_sec_show_all");
    ui_kit::Section::new("me_sections", &title).icon(Icon::AccessibilityNew).show_with_actions(
        ui,
        |ui| {
            if ui_kit::icon_button_sm(ui, Icon::Visibility, &show_all_tip).clicked() {
                show_all = true;
            }
        },
        |ui| {
            ui_kit::hint(ui, i18n.t("me_sec_hint"));
            if ui_kit::prop_toggle(ui, &i18n.t("me_sec_colors"), &mut me.modeling.show_regions).changed() {
                me.uploaded = None;
            }
            ui.add_space(space::XS);
            let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
            let mut pick: Option<BodyRegion> = None;
            let mut hide: Option<(BodyRegion, bool)> = None;
            let mut isolate: Option<BodyRegion> = None;
            for s in &info.stats {
                let r = s.region;
                let hidden = s.hidden == s.tris;
                let col = region_color(r.color());
                let name = i18n.t(r.key());
                let row = ui_kit::list_row(ui, ("me_region", r.key()), false, |ui, hovered| {
                    color_dot(ui, col, hidden);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if hovered || hidden {
                            let eye = if hidden { Icon::VisibilityOff } else { Icon::Visibility };
                            if ui_kit::icon_toggle_sm(ui, eye, hidden, &i18n.t("me_sec_hide")).clicked() {
                                hide = Some((r, hidden));
                            }
                        }
                        if hovered {
                            if ui_kit::icon_button_sm(ui, Icon::CenterFocusStrong, &i18n.t("me_sec_isolate")).clicked() {
                                isolate = Some(r);
                            }
                        } else {
                            ui.label(theme::caption(s.tris.to_string()));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let text = if hidden { theme::muted(name.clone()) } else { egui::RichText::new(name.clone()).font(theme::font_body()) };
                            ui.add(egui::Label::new(text).truncate());
                        });
                    });
                });
                if row.on_hover_text(i18n.t("me_sec_pick_tip")).clicked() {
                    pick = Some(r);
                }
            }
            if let Some(r) = pick {
                let op = if ctrl { SelectOp::Remove } else if shift { SelectOp::Add } else { SelectOp::Set };
                let mut regions = vec![r];
                if me.symmetric && r.mirrored() != r {
                    regions.push(r.mirrored());
                }
                mesh.select_regions(&regions, op);
            }
            if let Some((r, hidden)) = hide {
                mesh.set_regions_hidden(&[r], !hidden);
            }
            if let Some(r) = isolate {
                mesh.isolate_regions(&[r]);
            }
        },
    );
    if show_all {
        mesh.unhide_all();
    }

    // ---- selection and shape operations
    let title = i18n.t("me_ops_title");
    let selected = i18n.tf("me_selected", "count", mesh.selection.len());
    ui_kit::Section::new("me_ops", &title).icon(Icon::Tune).subtitle(selected).show(ui, |ui| {
        let has = !mesh.selection.is_empty();
        let select_ops = vec![
            GridAction::new(i18n.t("me_ops_all"), true).keys("A"),
            GridAction::new(i18n.t("me_ops_none"), has).keys("Alt+A"),
            GridAction::new(i18n.t("me_ops_invert"), true).keys("Ctrl+I"),
            GridAction::new(i18n.t("me_ops_grow"), has).keys("Ctrl +"),
            GridAction::new(i18n.t("me_ops_shrink"), has).keys("Ctrl −"),
            GridAction::new(i18n.t("me_ops_linked"), has).keys("Ctrl+L"),
        ];
        match action_grid(ui, 2, select_ops) {
            Some(0) => mesh.select_all(),
            Some(1) => mesh.clear_selection(),
            Some(2) => mesh.invert_selection(),
            Some(3) => mesh.grow_selection(),
            Some(4) => mesh.shrink_selection(),
            Some(5) => mesh.select_linked(),
            _ => {}
        }
        ui.add_space(space::SM);
        let view_ops = vec![
            GridAction::new(i18n.t("me_ops_hide"), has).keys("H"),
            GridAction::new(i18n.t("me_ops_hide_rest"), has).keys("Shift+H"),
            GridAction::new(i18n.t("me_ops_unhide"), true).keys("Alt+H"),
            GridAction::new(i18n.t("me_ops_delete"), has).keys("X / Delete"),
        ];
        match action_grid(ui, 2, view_ops) {
            Some(0) => mesh.hide_selected(false),
            Some(1) => mesh.hide_selected(true),
            Some(2) => mesh.unhide_all(),
            Some(3) => {
                        mesh.delete_selected_faces();
                    }
            _ => {}
        }
        ui.add_space(space::SM);
        ui_kit::prop_toggle(ui, &i18n.t("me_view_front_only"), &mut me.modeling.front_only)
            .on_hover_text(i18n.t("me_view_front_only_tip"));
        ui.add_space(space::SM);
        ui.label(theme::overline(i18n.t("me_ops_shape")));
        ui_kit::prop_slider(ui, &i18n.t("me_ops_relax_iters"), &mut me.modeling.relax_iters, 1..=60);
        ui_kit::prop_slider_suffix(ui, &i18n.t("me_ops_tighten"), &mut me.modeling.tighten, -0.01..=0.03, " m")
            .on_hover_text(i18n.t("me_ops_tighten_tip"));
        ui.add_space(space::XS);
        let shape_ops = vec![
            GridAction::new(i18n.t("me_ops_relax"), has).tip(i18n.t("me_ops_relax_tip")),
            GridAction::new(i18n.t("me_ops_flatten"), mesh.selection.len() > 2).tip(i18n.t("me_ops_flatten_tip")),
            GridAction::new(i18n.t("me_ops_symmetrize"), has).tip(i18n.t("me_ops_symmetrize_tip")),
        ];
        match action_grid(ui, 3, shape_ops) {
            Some(0) => mesh.relax_selection(me.modeling.relax_iters, me.modeling.tighten),
            Some(1) => mesh.flatten_selection(),
            Some(2) => {
                let n = mesh.symmetrize_selection();
                me.message = Some(Ok(i18n.tf("me_ops_symmetrized", "count", n)));
            }
            _ => {}
        }
    });

    // ---- keyboard reference (collapsed)
    let title = i18n.t("me_keys_title");
    ui_kit::Section::new("me_keys", &title).icon(Icon::Keyboard).default_open(false).show(ui, |ui| {
        ui_kit::hint(ui, i18n.t("me_keys_body"));
    });

    let (gear, loose) = (info.gear, info.loose);
    let has = !mesh.selection.is_empty();

    // ---- take the clothing off (advanced, collapsed)
    let title = i18n.t("me_plain_title");
    ui_kit::Section::new("me_plain", &title).icon(Icon::Person).default_open(false).show(ui, |ui| {
        ui_kit::hint(ui, i18n.t("me_plain_hint"));
        ui.add_space(space::XS);
        let gear_btn = ui_kit::Btn::secondary(i18n.tf("me_plain_gear", "count", gear)).fill_width().tooltip(i18n.t("me_plain_gear_tip"));
        if ui.add_enabled(gear > 0, gear_btn).clicked() {
            if let Some(mesh) = me.mesh.as_mut() {
                mesh.select_regions(&[BodyRegion::Gear], SelectOp::Set);
                mesh.delete_selected_faces();
            }
        }
        let n_loose: usize = loose.iter().map(|p| p.1.len()).sum();
        let loose_btn = ui_kit::Btn::secondary(i18n.tf("me_plain_loose", "count", loose.len())).fill_width().tooltip(i18n.t("me_plain_loose_tip"));
        if ui.add_enabled(!loose.is_empty(), loose_btn).clicked() {
            if let Some(mesh) = me.mesh.as_mut() {
                mesh.clear_selection();
                for (o, tris) in &loose {
                    mesh.select_tris(*o, tris);
                }
            }
            me.message = Some(Ok(i18n.tf("me_plain_loose_done", "count", n_loose)));
        }
        ui.add_space(space::XS);
        ui_kit::property_row(ui, &i18n.t("me_plain_color"), |ui| {
            ui.color_edit_button_srgba(&mut me.modeling.base_color);
        });
        ui_kit::prop_slider(ui, &i18n.t("me_print_shading"), &mut me.modeling.fill_shading, 0.0..=1.0);
        ui.add_space(space::XS);
        let ops = vec![
            GridAction::new(i18n.t("me_plain_fill"), has).tip(i18n.t("me_plain_fill_tip")),
            GridAction::new(i18n.t("me_plain_all"), true).tip(i18n.t("me_plain_all_tip")),
        ];
        match action_grid(ui, 2, ops) {
            Some(0) => {
                let (c, s) = (me.modeling.base_color, me.modeling.fill_shading);
                me.message = Some(me.fill_selection(c, s).map(|n| i18n.tf("me_print_done", "count", n)));
            }
            Some(1) => {
                me.message = Some(me.make_plain_body().map(|_| i18n.t("me_plain_done")));
            }
            _ => {}
        }
    });
}
