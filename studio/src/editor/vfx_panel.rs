//! Editor "Effects" tab — scene VFX manager.
//!
//! Lists every VFX in the scene in one place, grouped by where it comes from:
//! the user's own emitters (`ViewportSettings::particles`), VFX embedded in the
//! 3D map, and VFX embedded in each character / prop channel
//! (`ViewportSettings::scene_fx_catalog`, published by the renderer). Every row
//! can be shown/hidden, resized or deleted; selecting a row opens an inspector
//! and marks the emitter in the viewport. Embedded VFX are never modified on
//! disk: edits live in `scene_fx_overrides` and deleted ones can be restored.

use super::*;
use crate::viewport3d::{SceneFxEntry, SceneFxOverride, SceneFxSource};

const USER_PREFIX: &str = "user::";
const SIZE_MIN: f32 = 0.1;
const SIZE_MAX: f32 = 10.0;

fn user_key(idx: usize) -> String {
    format!("{USER_PREFIX}{idx}")
}

fn user_idx(key: &str) -> Option<usize> {
    key.strip_prefix(USER_PREFIX)?.parse().ok()
}

fn swatch(ui: &mut egui::Ui, c: [f32; 3]) {
    let col = Color32::from_rgb(
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
    );
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, 2.0, col);
}

/// What a list row asked for this frame.
#[derive(Default)]
struct RowOut {
    select: bool,
    toggle_visible: bool,
    delete: bool,
}

/// One compact row: [eye] [swatch] name ............ ×size [trash]
fn fx_row(
    ui: &mut egui::Ui,
    i18n: &I18n,
    name: &str,
    color: [f32; 3],
    visible: bool,
    size: f32,
    selected: bool,
) -> RowOut {
    let ctx = ui.ctx().clone();
    let mut out = RowOut::default();
    ui.horizontal(|ui| {
        let (eye, tint, tip) = if visible {
            (Icon::Visibility, theme::TEXT_PRIMARY(), "vfx_hide")
        } else {
            (Icon::VisibilityOff, theme::TEXT_MUTED(), "vfx_show")
        };
        if ui.add(icons::icon_button(&ctx, eye, 14.0, tint)).on_hover_text(i18n.t(tip)).clicked() {
            out.toggle_visible = true;
        }
        swatch(ui, color);
        let mut txt = egui::RichText::new(name);
        if !visible {
            txt = txt.color(theme::TEXT_MUTED()).italics();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(icons::icon_button(&ctx, Icon::Delete, 14.0, theme::TEXT_MUTED()))
                .on_hover_text(i18n.t("vfx_delete"))
                .clicked()
            {
                out.delete = true;
            }
            if (size - 1.0).abs() > 0.005 {
                ui.label(egui::RichText::new(format!("×{size:.2}")).small().color(theme::ACCENT_AMBER()));
            }
            let w = ui.available_width();
            if ui
                .add_sized([w, 18.0], egui::SelectableLabel::new(selected, txt))
                .on_hover_text(i18n.t("vfx_row_tip"))
                .clicked()
            {
                out.select = true;
            }
        });
    });
    out
}

/// "Size" control shared by both inspectors: [−] log slider [+] [reset].
fn size_control(ui: &mut egui::Ui, i18n: &I18n, size: &mut f32) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(i18n.t("vfx_size")).strong());
        if ui.button("−").on_hover_text(i18n.t("vfx_smaller")).clicked() {
            *size = (*size / 1.25).max(SIZE_MIN);
        }
        ui.add(
            egui::Slider::new(size, SIZE_MIN..=SIZE_MAX)
                .logarithmic(true)
                .max_decimals(2)
                .prefix("×"),
        );
        if ui.button("+").on_hover_text(i18n.t("vfx_bigger")).clicked() {
            *size = (*size * 1.25).min(SIZE_MAX);
        }
        if ui.button("1:1").on_hover_text(i18n.t("vfx_size_reset")).clicked() {
            *size = 1.0;
        }
    });
}

fn group_header(ui: &mut egui::Ui, icon: Icon, title: &str, count: usize) {
    let ctx = ui.ctx().clone();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add(icons::image(&ctx, icon, 14.0, theme::ACCENT_BLUE()));
        ui.label(egui::RichText::new(title).strong().color(theme::ACCENT_BLUE()));
        ui.label(egui::RichText::new(format!("({count})")).small().color(theme::TEXT_MUTED()));
    });
}

pub(super) fn draw_vfx_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    local_particles: &[LocalParticleAsset],
    vpk_particles: &[String],
    busy: bool,
) -> EditorAction {
    let mut action = EditorAction::None;
    let ctx = ui.ctx().clone();
    let spawn_pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
    let end_frame = ed.total_frames.max(60);

    // ── Header: title + "Add VFX" menu ──
    ui.horizontal(|ui| {
        ui.add(icons::image(&ctx, Icon::AutoAwesome, 16.0, theme::ACCENT_AMBER()));
        ui.strong(egui::RichText::new(i18n.t("vfx_scene_heading")).color(theme::ACCENT_AMBER()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let resp = ui.add(icons::primary_button(&ctx, Icon::Add, &i18n.t("vfx_add")));
            let popup_id = ui.make_persistent_id("vfx_add_menu");
            if resp.clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup_id));
            }
            egui::popup::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(200.0);
                ui.label(egui::RichText::new(i18n.t("pt_presets")).small().color(theme::TEXT_MUTED()));
                for (kind, key) in [
                    ("sparks", "vfx_preset_sparks"),
                    ("smoke", "vfx_preset_smoke"),
                    ("embers", "vfx_preset_embers"),
                    ("mystic", "vfx_preset_mystic"),
                ] {
                    if ui.button(i18n.t(key)).clicked() {
                        let mut em = ParticleEmitter::preset(kind, 1, ed.total_frames);
                        em.pos = spawn_pos;
                        vp.particles.push(em);
                        vp.vfx_highlight = Some(user_key(vp.particles.len() - 1));
                    }
                }
                ui.separator();
                if ui.add(icons::button(&ctx, Icon::FolderOpen, &i18n.t("pt_import_custom"))).clicked() {
                    action = EditorAction::ImportCustomVfx;
                }
                ui.label(egui::RichText::new(i18n.t("vfx_add_more_hint")).small().color(theme::TEXT_MUTED()));
            });
        });
    });

    ui.horizontal(|ui| {
        ui.checkbox(&mut vp.use_map_lights, i18n.t("vfx_show_embedded"))
            .on_hover_text(i18n.t("vfx_show_embedded_tip"));
    });
    ui.add(
        egui::TextEdit::singleline(&mut ed.vfx_filter)
            .hint_text(i18n.t("vfx_filter_hint"))
            .desired_width(f32::INFINITY),
    );
    let q = ed.vfx_filter.to_lowercase();
    let matches = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);

    // ── Scene list ──
    let mut user_delete: Option<usize> = None;
    let catalog = vp.scene_fx_catalog.clone();
    theme::card_frame().show(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("vfx_scene_list")
            .max_height(260.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut any = false;

                // My VFX
                if !vp.particles.is_empty() {
                    any = true;
                    group_header(ui, Icon::Brush, &i18n.t("vfx_group_mine"), vp.particles.len());
                    for idx in 0..vp.particles.len() {
                        let (name, color, enabled, size) = {
                            let p = &vp.particles[idx];
                            (p.name.clone(), p.color, p.enabled, p.size)
                        };
                        if !matches(&name) {
                            continue;
                        }
                        let key = user_key(idx);
                        let sel = vp.vfx_highlight.as_deref() == Some(key.as_str());
                        let r = fx_row(ui, i18n, &name, color, enabled, size, sel);
                        if r.select {
                            vp.vfx_highlight = if sel { None } else { Some(key) };
                        }
                        if r.toggle_visible {
                            vp.particles[idx].enabled = !enabled;
                        }
                        if r.delete {
                            user_delete = Some(idx);
                        }
                    }
                }

                // Embedded: map first, then one group per channel / model.
                let mut sources: Vec<SceneFxSource> = Vec::new();
                for e in &catalog {
                    if !sources.contains(&e.source) {
                        sources.push(e.source.clone());
                    }
                }
                sources.sort_by_key(|s| match s {
                    SceneFxSource::Map => 0,
                    _ => 1,
                });
                for src in sources {
                    let entries: Vec<&SceneFxEntry> = catalog
                        .iter()
                        .filter(|e| e.source == src)
                        .filter(|e| !vp.scene_fx_overrides.get(&e.key).map(|o| o.removed).unwrap_or(false))
                        .collect();
                    if entries.is_empty() {
                        continue;
                    }
                    any = true;
                    let (icon, title) = match &src {
                        SceneFxSource::Map => (Icon::Public, i18n.t("vfx_group_map")),
                        SceneFxSource::Channel(id) => (
                            Icon::Person,
                            ed.channels
                                .iter()
                                .find(|c| c.id == *id)
                                .map(|c| c.name.clone())
                                .unwrap_or_else(|| i18n.t("vfx_group_model")),
                        ),
                        SceneFxSource::Model => (Icon::Person, i18n.t("vfx_group_model")),
                    };
                    group_header(ui, icon, &title, entries.len());
                    for e in entries {
                        if !matches(&e.name) {
                            continue;
                        }
                        let ov = vp.scene_fx_overrides.get(&e.key).copied().unwrap_or_default();
                        let sel = vp.vfx_highlight.as_deref() == Some(e.key.as_str());
                        let r = fx_row(ui, i18n, &e.name, e.color, !ov.hidden, ov.size, sel);
                        if r.select {
                            vp.vfx_highlight = if sel { None } else { Some(e.key.clone()) };
                        }
                        if r.toggle_visible {
                            vp.scene_fx_overrides.entry(e.key.clone()).or_default().hidden = !ov.hidden;
                        }
                        if r.delete {
                            vp.scene_fx_overrides.entry(e.key.clone()).or_default().removed = true;
                            if sel {
                                vp.vfx_highlight = None;
                            }
                        }
                    }
                }

                if !any {
                    ui.label(egui::RichText::new(i18n.t("vfx_empty")).small().color(theme::TEXT_MUTED()));
                }
            });
    });

    if let Some(idx) = user_delete {
        delete_user_vfx(vp, idx);
    }

    // Deleted embedded VFX can always be brought back.
    let removed: Vec<SceneFxEntry> = catalog
        .iter()
        .filter(|e| vp.scene_fx_overrides.get(&e.key).map(|o| o.removed).unwrap_or(false))
        .cloned()
        .collect();
    if !removed.is_empty() {
        egui::CollapsingHeader::new(format!("{} ({})", i18n.t("vfx_removed"), removed.len()))
            .id_salt("vfx_removed")
            .show(ui, |ui| {
                if ui.add(icons::small_button(&ctx, Icon::Refresh, &i18n.t("vfx_restore_all"))).clicked() {
                    for e in &removed {
                        if let Some(o) = vp.scene_fx_overrides.get_mut(&e.key) {
                            o.removed = false;
                        }
                    }
                }
                for e in &removed {
                    ui.horizontal(|ui| {
                        swatch(ui, e.color);
                        ui.label(egui::RichText::new(&e.name).color(theme::TEXT_MUTED()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(icons::small_button(&ctx, Icon::Refresh, &i18n.t("vfx_restore"))).clicked() {
                                if let Some(o) = vp.scene_fx_overrides.get_mut(&e.key) {
                                    o.removed = false;
                                }
                            }
                        });
                    });
                }
            });
    }

    // ── Inspector for the selected VFX ──
    if let Some(key) = vp.vfx_highlight.clone() {
        ui.add_space(4.0);
        if let Some(idx) = user_idx(&key) {
            if idx < vp.particles.len() {
                user_inspector(ui, ed, vp, i18n, idx);
            } else {
                vp.vfx_highlight = None;
            }
        } else if let Some(entry) = catalog.iter().find(|e| e.key == key) {
            scene_inspector(ui, vp, i18n, entry);
        }
    } else if !vp.particles.is_empty() || !catalog.is_empty() {
        ui.label(egui::RichText::new(i18n.t("vfx_select_hint")).small().color(theme::TEXT_MUTED()));
    }

    // ── Add from library / game files ──
    ui.add_space(6.0);
    egui::CollapsingHeader::new(format!("{} ({})", i18n.t("pt_library_heading"), local_particles.len()))
        .id_salt("vfx_lib_section")
        .show(ui, |ui| {
            if local_particles.is_empty() {
                ui.label(egui::RichText::new(i18n.t("pt_library_empty")).small().color(theme::TEXT_MUTED()));
                return;
            }
            ui.add(
                egui::TextEdit::singleline(&mut ed.local_vfx_search)
                    .hint_text(i18n.t("search_label"))
                    .desired_width(f32::INFINITY),
            );
            let lq = ed.local_vfx_search.to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("ed_local_vfx_scroll")
                .max_height(130.0)
                .show(ui, |ui| {
                    for asset in local_particles {
                        if !lq.is_empty() && !asset.name.to_lowercase().contains(&lq) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            swatch(ui, asset.color);
                            let label = if asset.layers.len() > 1 {
                                format!("{} ({}L)", asset.name, asset.layers.len())
                            } else {
                                asset.name.clone()
                            };
                            ui.label(label);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add(icons::small_button(&ctx, Icon::Add, &i18n.t("pt_add_local"))).clicked() {
                                    vp.particles.extend(asset.to_emitters(spawn_pos, end_frame));
                                    vp.vfx_highlight = Some(user_key(vp.particles.len() - 1));
                                }
                            });
                        });
                    }
                });
        });

    egui::CollapsingHeader::new(i18n.t("vfx_from_game"))
        .id_salt("vfx_vpk_section")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, icons::button(&ctx, Icon::Download, &i18n.t("pt_load_vpk"))).clicked() {
                    action = EditorAction::LoadVpkParticleList;
                }
                if !vpk_particles.is_empty() {
                    ui.label(
                        egui::RichText::new(format!("{} .vpcf_c", vpk_particles.len()))
                            .small()
                            .color(theme::ACCENT_GREEN()),
                    );
                }
            });
            if vpk_particles.is_empty() {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for (cat, key) in [
                    (VfxCategoryFilter::All, "pt_cat_all"),
                    (VfxCategoryFilter::Abilities, "pt_cat_abilities"),
                    (VfxCategoryFilter::Weapons, "pt_cat_weapons"),
                    (VfxCategoryFilter::Ambient, "pt_cat_ambient"),
                    (VfxCategoryFilter::Ui, "pt_cat_ui"),
                ] {
                    ui.selectable_value(&mut ed.vfx_cat, cat, i18n.t(key));
                }
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ed.particle_search)
                        .hint_text(i18n.t("vpk_search"))
                        .desired_width(170.0),
                );
                let can_add = ed.selected_vpk_particle.is_some() && !busy;
                if ui.add_enabled(can_add, theme::primary_button(&i18n.t("pt_add_vpk"))).clicked() {
                    if let Some(p) = ed.selected_vpk_particle.clone() {
                        action = EditorAction::ExtractVpkParticle(p);
                    }
                }
            });
            let q = ed.particle_search.to_lowercase();
            let vfx_cat = ed.vfx_cat;
            egui::ScrollArea::vertical()
                .id_salt("vpk_particle_list_scroll")
                .max_height(140.0)
                .show(ui, |ui| {
                    let mut shown = 0usize;
                    for entry in vpk_particles {
                        if !super::left_panel::matches_vfx_category(entry, vfx_cat) {
                            continue;
                        }
                        if !q.is_empty() && !entry.to_lowercase().contains(&q) {
                            continue;
                        }
                        shown += 1;
                        if shown > 150 {
                            break;
                        }
                        let short = entry.trim_start_matches("particles/");
                        let is_sel = ed.selected_vpk_particle.as_deref() == Some(entry.as_str());
                        if ui.selectable_label(is_sel, short).clicked() {
                            ed.selected_vpk_particle = Some(entry.clone());
                        }
                    }
                });
        });

    action
}

/// Remove a user emitter and keep the highlight pointing at the same emitter.
fn delete_user_vfx(vp: &mut ViewportSettings, idx: usize) {
    if idx >= vp.particles.len() {
        return;
    }
    vp.particles.remove(idx);
    if let Some(sel) = vp.vfx_highlight.as_deref().and_then(user_idx) {
        vp.vfx_highlight = match sel.cmp(&idx) {
            std::cmp::Ordering::Less => Some(user_key(sel)),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(user_key(sel - 1)),
        };
    }
}

fn inspector_frame<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(theme::BG_DARK())
        .stroke(Stroke::new(1.0_f32, theme::ACCENT_AMBER().gamma_multiply(0.6)))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::same(8.0))
        .show(ui, add)
        .inner
}

fn user_inspector(
    ui: &mut egui::Ui,
    ed: &EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    idx: usize,
) {
    let ctx = ui.ctx().clone();
    let mut delete = false;
    let mut duplicate = false;
    inspector_frame(ui, |ui| {
        let pt = &mut vp.particles[idx];
        ui.horizontal(|ui| {
            ui.colored_label(theme::ACCENT_AMBER(), if pt.vpk_path.is_some() { "VPK" } else { "FX" });
            ui.add(egui::TextEdit::singleline(&mut pt.name).desired_width(150.0));
            ui.color_edit_button_rgb(&mut pt.color);
        });
        size_control(ui, i18n, &mut pt.size);
        ui.horizontal(|ui| {
            ui.label(i18n.t("pt_pos"));
            ui.add(egui::DragValue::new(&mut pt.pos[0]).prefix("X ").speed(0.06));
            ui.add(egui::DragValue::new(&mut pt.pos[1]).prefix("Y ").speed(0.06));
            ui.add(egui::DragValue::new(&mut pt.pos[2]).prefix("Z ").speed(0.06));
            if ui
                .add(icons::icon_button(&ctx, Icon::MyLocation, 14.0, theme::ACCENT_BLUE()))
                .on_hover_text(i18n.t("pt_move_to_model"))
                .clicked()
            {
                pt.pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
            }
        });
        egui::CollapsingHeader::new(i18n.t("vfx_advanced"))
            .id_salt(("vfx_adv", idx))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(i18n.t("pt_scale"));
                    ui.add(egui::Slider::new(&mut pt.scale, 0.03..=1.2).max_decimals(2));
                });
                ui.horizontal(|ui| {
                    ui.label(i18n.t("pt_count"));
                    ui.add(egui::DragValue::new(&mut pt.count).range(4..=400));
                    ui.label(i18n.t("pt_speed"));
                    ui.add(egui::DragValue::new(&mut pt.speed).range(0.0..=10.0).speed(0.08));
                    ui.label(i18n.t("pt_gravity"));
                    ui.add(egui::DragValue::new(&mut pt.gravity).range(-6.0..=6.0).speed(0.08));
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut pt.additive, i18n.t("pt_additive"));
                    ui.label(i18n.t("pt_frames"));
                    ui.add(egui::DragValue::new(&mut pt.start_frame).prefix("In ").range(1..=4999));
                    ui.add(egui::DragValue::new(&mut pt.end_frame).prefix("Out ").range(2..=5000));
                });
            });
        ui.horizontal(|ui| {
            if ui.add(icons::small_button(&ctx, Icon::ContentCopy, &i18n.t("vfx_duplicate"))).clicked() {
                duplicate = true;
            }
            if ui.add(icons::small_button(&ctx, Icon::Delete, &i18n.t("vfx_delete"))).clicked() {
                delete = true;
            }
        });
    });
    if duplicate {
        let c = vp.particles[idx].clone();
        vp.particles.push(c);
        vp.vfx_highlight = Some(user_key(vp.particles.len() - 1));
    } else if delete {
        delete_user_vfx(vp, idx);
    }
}

fn scene_inspector(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n, entry: &SceneFxEntry) {
    let ctx = ui.ctx().clone();
    let mut ov: SceneFxOverride = vp.scene_fx_overrides.get(&entry.key).copied().unwrap_or_default();
    let before = ov;
    inspector_frame(ui, |ui| {
        ui.horizontal(|ui| {
            swatch(ui, entry.color);
            ui.strong(&entry.name);
            let tag = match entry.source {
                SceneFxSource::Map => i18n.t("vfx_group_map"),
                _ => i18n.t("vfx_group_model"),
            };
            ui.label(egui::RichText::new(tag).small().color(theme::TEXT_MUTED()));
        });
        size_control(ui, i18n, &mut ov.size);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("vfx_density")).strong());
            ui.add(egui::Slider::new(&mut ov.density, 0.0..=4.0).max_decimals(2).prefix("×"))
                .on_hover_text(i18n.t("vfx_density_tip"));
        });
        ui.horizontal(|ui| {
            let (icon, key) = if ov.hidden { (Icon::Visibility, "vfx_show") } else { (Icon::VisibilityOff, "vfx_hide") };
            if ui.add(icons::small_button(&ctx, icon, &i18n.t(key))).clicked() {
                ov.hidden = !ov.hidden;
            }
            if ui.add(icons::small_button(&ctx, Icon::Refresh, &i18n.t("vfx_reset"))).clicked() {
                ov = SceneFxOverride::default();
            }
            if ui.add(icons::small_button(&ctx, Icon::Delete, &i18n.t("vfx_delete"))).clicked() {
                ov.removed = true;
            }
        });
        ui.label(egui::RichText::new(i18n.t("vfx_embedded_note")).small().color(theme::TEXT_MUTED()));
    });
    if ov != before {
        if ov.removed {
            vp.vfx_highlight = None;
        }
        if ov.is_default() {
            vp.scene_fx_overrides.remove(&entry.key);
        } else {
            vp.scene_fx_overrides.insert(entry.key.clone(), ov);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_user_vfx_keeps_selection_on_same_emitter() {
        let mut vp = ViewportSettings::default();
        for i in 0..3 {
            let mut e = ParticleEmitter::preset("sparks", 1, 10);
            e.name = format!("e{i}");
            vp.particles.push(e);
        }
        vp.vfx_highlight = Some(user_key(2));
        delete_user_vfx(&mut vp, 0);
        assert_eq!(vp.vfx_highlight.as_deref(), Some("user::1"));
        assert_eq!(vp.particles[1].name, "e2");
        delete_user_vfx(&mut vp, 1);
        assert_eq!(vp.vfx_highlight, None);
    }
}
