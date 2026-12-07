//! Side-panel cards of Composition → Model for working by body section (the
//! Animator's body-part grid, for vertices): pick / hide / isolate a section,
//! the selection operations, the view overlays and "plain body" (take the
//! clothing off: remove the gear, smooth the clothed sections, one colour).

use super::model_editor::ModelEditorUi;
use crate::modding::mesh_edit::SelectOp;
use crate::modding::mesh_regions::BodyRegion;
use crate::*;

fn c32(c: [f32; 3]) -> egui::Color32 {
    egui::Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

pub(crate) fn draw_sections(me: &mut ModelEditorUi, ui: &mut egui::Ui, ctx: &egui::Context, i18n: &I18n) {
    let small = |s: String| egui::RichText::new(s).small().color(theme::TEXT_MUTED());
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
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(icons::image(ctx, Icon::AccessibilityNew, 15.0, theme::ACCENT_AMBER()));
            ui.strong(i18n.t("me_sec_title"));
        });
        ui.label(small(i18n.t("me_sec_hint")));
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut me.modeling.show_regions, i18n.t("me_sec_colors")).changed() {
                me.uploaded = None;
            }
            if ui.add(icons::small_button(ctx, Icon::Visibility, &i18n.t("me_sec_show_all"))).clicked() {
                mesh.unhide_all();
            }
        });
        let stats = &info.stats;
        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        // Two cards per row in fixed columns (a grid sized from its own
        // content would widen the panel a little every frame).
        for pair in stats.chunks(2) {
            ui.columns(2, |cols| {
                for (ci, s) in pair.iter().enumerate() {
                    let ui = &mut cols[ci];
                    let r = s.region;
                    let hidden = s.hidden == s.tris;
                    let col = c32(r.color());
                    egui::Frame::none()
                        .fill(theme::BG_WIDGET())
                        .rounding(5.0)
                        .inner_margin(egui::Margin::symmetric(5.0, 4.0))
                        .stroke(egui::Stroke::new(1.0_f32, if hidden { theme::BG_WIDGET() } else { col.gamma_multiply(0.6) }))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(egui::RichText::new("●").color(col).small());
                                let name = egui::RichText::new(i18n.t(r.key())).small().strong();
                                let resp = ui
                                    .add(egui::Label::new(if hidden { name.weak() } else { name }).truncate().sense(egui::Sense::click()))
                                    .on_hover_text(i18n.t("me_sec_pick_tip"));
                                if resp.clicked() {
                                    let op = if ctrl { SelectOp::Remove } else if shift { SelectOp::Add } else { SelectOp::Set };
                                    let mut regions = vec![r];
                                    if me.symmetric && r.mirrored() != r {
                                        regions.push(r.mirrored());
                                    }
                                    mesh.select_regions(&regions, op);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let eye = if hidden { Icon::VisibilityOff } else { Icon::Visibility };
                                if ui.add(icons::small_button(ctx, eye, "")).on_hover_text(i18n.t("me_sec_hide")).clicked() {
                                    mesh.set_regions_hidden(&[r], !hidden);
                                }
                                if ui.add(icons::small_button(ctx, Icon::CenterFocusStrong, "")).on_hover_text(i18n.t("me_sec_isolate")).clicked() {
                                    mesh.isolate_regions(&[r]);
                                }
                                ui.add(egui::Label::new(small(format!("{}", s.tris))).truncate());
                            });
                        });
                }
            });
            ui.add_space(2.0);
        }
    });

    // ---- selection and shape operations
    theme::card_frame().show(ui, |ui| {
        ui.strong(i18n.t("me_ops_title"));
        ui.label(small(i18n.tf("me_selected", "count", mesh.selection.len())));
        let has = !mesh.selection.is_empty();
        ui.horizontal_wrapped(|ui| {
            let b = |ui: &mut egui::Ui, on: bool, key: &str, tip: &str| ui.add_enabled(on, egui::Button::new(egui::RichText::new(i18n.t(key)).small())).on_hover_text(tip.to_string()).clicked();
            if b(ui, true, "me_ops_all", "A") {
                mesh.select_all();
            }
            if b(ui, has, "me_ops_none", "Alt+A") {
                mesh.clear_selection();
            }
            if b(ui, true, "me_ops_invert", "Ctrl+I") {
                mesh.invert_selection();
            }
            if b(ui, has, "me_ops_grow", "Ctrl +") {
                mesh.grow_selection();
            }
            if b(ui, has, "me_ops_shrink", "Ctrl −") {
                mesh.shrink_selection();
            }
            if b(ui, has, "me_ops_linked", "Ctrl+L") {
                mesh.select_linked();
            }
        });
        ui.horizontal_wrapped(|ui| {
            let b = |ui: &mut egui::Ui, on: bool, key: &str, tip: &str| ui.add_enabled(on, egui::Button::new(egui::RichText::new(i18n.t(key)).small())).on_hover_text(tip.to_string()).clicked();
            if b(ui, has, "me_ops_hide", "H") {
                mesh.hide_selected(false);
            }
            if b(ui, has, "me_ops_hide_rest", "Shift+H") {
                mesh.hide_selected(true);
            }
            if b(ui, true, "me_ops_unhide", "Alt+H") {
                mesh.unhide_all();
            }
            if b(ui, has, "me_ops_delete", "X / Delete") {
                mesh.delete_selected_faces();
            }
        });
        ui.separator();
        // Labels above the sliders: a long label beside one widens the panel.
        ui.label(small(i18n.t("me_ops_relax_iters")));
        ui.add(egui::Slider::new(&mut me.modeling.relax_iters, 1..=60));
        ui.label(small(i18n.t("me_ops_tighten"))).on_hover_text(i18n.t("me_ops_tighten_tip"));
        ui.add(egui::Slider::new(&mut me.modeling.tighten, -0.01..=0.03).suffix(" m")).on_hover_text(i18n.t("me_ops_tighten_tip"));
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(has, egui::Button::new(i18n.t("me_ops_relax"))).on_hover_text(i18n.t("me_ops_relax_tip")).clicked() {
                mesh.relax_selection(me.modeling.relax_iters, me.modeling.tighten);
            }
            if ui.add_enabled(mesh.selection.len() > 2, egui::Button::new(i18n.t("me_ops_flatten"))).on_hover_text(i18n.t("me_ops_flatten_tip")).clicked() {
                mesh.flatten_selection();
            }
            if ui.add_enabled(has, egui::Button::new(i18n.t("me_ops_symmetrize"))).on_hover_text(i18n.t("me_ops_symmetrize_tip")).clicked() {
                let n = mesh.symmetrize_selection();
                me.message = Some(Ok(i18n.tf("me_ops_symmetrized", "count", n)));
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut me.modeling.wire, i18n.t("me_view_wire"));
            ui.checkbox(&mut me.modeling.xray, i18n.t("me_view_xray")).on_hover_text("Alt+Z");
            ui.checkbox(&mut me.modeling.front_only, i18n.t("me_view_front_only")).on_hover_text(i18n.t("me_view_front_only_tip"));
        });
        egui::CollapsingHeader::new(egui::RichText::new(i18n.t("me_keys_title")).small()).id_salt("me_keys").show(ui, |ui| {
            ui.label(small(i18n.t("me_keys_body")));
        });
    });

    let (gear, loose) = (info.gear, info.loose);
    let has = !mesh.selection.is_empty();

    // ---- take the clothing off
    theme::card_frame().show(ui, |ui| {
        ui.strong(i18n.t("me_plain_title"));
        ui.label(small(i18n.t("me_plain_hint")));
        if ui.add_enabled(gear > 0, egui::Button::new(i18n.tf("me_plain_gear", "count", gear))).on_hover_text(i18n.t("me_plain_gear_tip")).clicked() {
            if let Some(mesh) = me.mesh.as_mut() {
                mesh.select_regions(&[BodyRegion::Gear], SelectOp::Set);
                mesh.delete_selected_faces();
            }
        }
        let n_loose: usize = loose.iter().map(|p| p.1.len()).sum();
        if ui.add_enabled(!loose.is_empty(), egui::Button::new(i18n.tf("me_plain_loose", "count", loose.len()))).on_hover_text(i18n.t("me_plain_loose_tip")).clicked() {
            if let Some(mesh) = me.mesh.as_mut() {
                mesh.clear_selection();
                for (o, tris) in &loose {
                    mesh.select_tris(*o, tris);
                }
            }
            me.message = Some(Ok(i18n.tf("me_plain_loose_done", "count", n_loose)));
        }
        ui.horizontal(|ui| {
            ui.label(i18n.t("me_plain_color"));
            ui.color_edit_button_srgba(&mut me.modeling.base_color);
        });
        ui.label(small(i18n.t("me_print_shading")));
        ui.add(egui::Slider::new(&mut me.modeling.fill_shading, 0.0..=1.0));
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(has, egui::Button::new(i18n.t("me_plain_fill"))).on_hover_text(i18n.t("me_plain_fill_tip")).clicked() {
                let (c, s) = (me.modeling.base_color, me.modeling.fill_shading);
                me.message = Some(me.fill_selection(c, s).map(|n| i18n.tf("me_print_done", "count", n)));
            }
            if ui.button(i18n.t("me_plain_all")).on_hover_text(i18n.t("me_plain_all_tip")).clicked() {
                me.message = Some(me.make_plain_body().map(|_| i18n.t("me_plain_done")));
            }
        });
    });
}
