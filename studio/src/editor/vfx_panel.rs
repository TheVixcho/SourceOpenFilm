//! Editor "Effects" tab — scene VFX manager.
//!
//! Lists every VFX in the scene in one place, grouped by where it comes from:
//! the user's own emitters (`ViewportSettings::particles`), VFX embedded in the
//! 3D map, and VFX embedded in each character / prop channel
//! (`ViewportSettings::scene_fx_catalog`, published by the renderer). Every row
//! can be shown/hidden, resized or deleted; selecting a row opens an inspector
//! and marks the emitter in the viewport. Embedded VFX are never modified on
//! disk: edits live in `scene_fx_overrides` and deleted ones can be restored.

use super::panels::{color_dot, drag_row, rgb_color, row_actions_w, row_text, slider_row, sm};
use super::*;
use crate::theme::{size, space};
use crate::ui_kit::{self, Btn, Section};
use crate::viewport3d::{SceneFxEntry, SceneFxOverride, SceneFxSource};

const USER_PREFIX: &str = "user::";
const SIZE_MIN: f32 = 0.1;
const SIZE_MAX: f32 = 10.0;
/// Most game VFX rows listed at once (the list is filtered by search / category).
const MAX_GAME_ROWS: usize = 150;

fn user_key(idx: usize) -> String {
    format!("{USER_PREFIX}{idx}")
}

fn user_idx(key: &str) -> Option<usize> {
    key.strip_prefix(USER_PREFIX)?.parse().ok()
}

/// What a list row asked for this frame.
#[derive(Default)]
struct RowOut {
    select: bool,
    toggle_visible: bool,
    delete: bool,
}

/// One list row: colour dot, name (+ size when scaled), eye toggle; delete on hover.
fn fx_row(
    ui: &mut egui::Ui,
    i18n: &I18n,
    id_salt: &str,
    name: &str,
    color: [f32; 3],
    visible: bool,
    size: f32,
    selected: bool,
) -> RowOut {
    let mut out = RowOut::default();
    let meta = ((size - 1.0).abs() > 0.005).then(|| i18n.tf("pnl_vfx_size_badge", "v", format!("{size:.2}")));
    let r = ui_kit::list_row_h(ui, ("vfx_row", id_salt), selected, size::CONTROL_SM + space::XS, |ui, hovered| {
        color_dot(ui, rgb_color(color));
        row_text(ui, name, meta.as_deref(), selected, !visible, row_actions_w(2));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (eye, tip) = if visible { (Icon::Visibility, "vfx_hide") } else { (Icon::VisibilityOff, "vfx_show") };
            if ui_kit::icon_toggle_sm(ui, eye, !visible, &i18n.t(tip)).clicked() {
                out.toggle_visible = true;
            }
            if hovered && ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("vfx_delete")).clicked() {
                out.delete = true;
            }
        });
    });
    if r.clicked() {
        out.select = true;
    }
    r.on_hover_text(i18n.t("vfx_row_tip"));
    out
}

/// "Size" row shared by both inspectors: [smaller] log slider [bigger] [reset].
fn size_control(ui: &mut egui::Ui, i18n: &I18n, size: &mut f32) {
    ui_kit::property_row(ui, &i18n.t("vfx_size"), |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let buttons = 3.0 * (size::CONTROL_SM + space::XS);
        ui.spacing_mut().slider_width = (ui.available_width() - buttons - size::CONTROL * 1.5).max(size::CONTROL);
        if ui_kit::icon_button_sm(ui, Icon::Remove, &i18n.t("vfx_smaller")).clicked() {
            *size = (*size / 1.25).max(SIZE_MIN);
        }
        ui.add(egui::Slider::new(size, SIZE_MIN..=SIZE_MAX).logarithmic(true).max_decimals(2));
        if ui_kit::icon_button_sm(ui, Icon::Add, &i18n.t("vfx_bigger")).clicked() {
            *size = (*size * 1.25).min(SIZE_MAX);
        }
        if ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("vfx_size_reset")).clicked() {
            *size = 1.0;
        }
    });
}

/// Group title inside the scene list (icon, overline title, count).
fn group_header(ui: &mut egui::Ui, icon: Icon, title: &str, count: usize) {
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        ui.add(icons::image(ui.ctx(), icon, size::ICON, theme::TEXT_MUTED()));
        ui.label(theme::overline(title));
        ui_kit::badge(ui, &count.to_string(), ui_kit::Tone::Neutral);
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
    let spawn_pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
    let catalog = vp.scene_fx_catalog.clone();

    scene_section(ui, ed, vp, i18n, &catalog, spawn_pos, &mut action);
    removed_section(ui, vp, i18n, &catalog);

    // ── Inspector for the selected VFX ──
    if let Some(key) = vp.vfx_highlight.clone() {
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
        ui_kit::hint(ui, i18n.t("vfx_select_hint"));
        ui.add_space(space::SM);
    }

    library_section(ui, ed, vp, i18n, local_particles, spawn_pos);
    game_section(ui, ed, i18n, vpk_particles, busy, &mut action);
    action
}

/// "Add VFX" button + popup (presets, custom import).
fn add_menu(ui: &mut egui::Ui, i18n: &I18n) -> (Option<&'static str>, bool) {
    let (mut preset, mut import) = (None, false);
    let resp = ui.add(sm(Btn::primary(i18n.t("vfx_add")).icon(Icon::Add)));
    let popup_id = ui.make_persistent_id("vfx_add_menu");
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(size::INPUT_W * 0.85);
        ui.label(theme::overline(i18n.t("pt_presets")));
        for (kind, key) in [
            ("sparks", "vfx_preset_sparks"),
            ("smoke", "vfx_preset_smoke"),
            ("embers", "vfx_preset_embers"),
            ("mystic", "vfx_preset_mystic"),
        ] {
            if ui.add(Btn::ghost(i18n.t(key)).icon(Icon::AutoAwesome).fill_width()).clicked() {
                preset = Some(kind);
            }
        }
        ui_kit::divider(ui);
        if ui.add(Btn::ghost(i18n.t("pt_import_custom")).icon(Icon::FolderOpen).fill_width()).clicked() {
            import = true;
        }
        ui_kit::hint(ui, i18n.t("vfx_add_more_hint"));
    });
    (preset, import)
}

fn scene_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    catalog: &[SceneFxEntry],
    spawn_pos: [f32; 3],
    action: &mut EditorAction,
) {
    let (mut preset, mut import) = (None, false);
    let mut user_delete: Option<usize> = None;
    Section::new("ed_vfx_scene", &i18n.t("vfx_scene_heading"))
        .icon(Icon::AutoAwesome)
        .show_with_actions(
            ui,
            |ui| (preset, import) = add_menu(ui, i18n),
            |ui| {
                ui_kit::prop_toggle(ui, &i18n.t("vfx_show_embedded"), &mut vp.use_map_lights)
                    .on_hover_text(i18n.t("vfx_show_embedded_tip"));
                ui_kit::search_field(ui, &mut ed.vfx_filter, &i18n.t("vfx_filter_hint"));
                ui.add_space(space::XS);
                let q = ed.vfx_filter.to_lowercase();
                let matches = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);
                egui::ScrollArea::vertical()
                    .id_salt("vfx_scene_list")
                    .max_height(size::THUMB * 2.0)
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
                                let r = fx_row(ui, i18n, &key, &name, color, enabled, size, sel);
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
                        for e in catalog {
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
                                let r = fx_row(ui, i18n, &e.key, &e.name, e.color, !ov.hidden, ov.size, sel);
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
                            ui_kit::empty_state(ui, Icon::AutoAwesome, &i18n.t("pnl_vfx_empty_title"), &i18n.t("vfx_empty"));
                        }
                    });
            },
        );
    if let Some(kind) = preset {
        let mut em = ParticleEmitter::preset(kind, 1, ed.total_frames);
        em.pos = spawn_pos;
        vp.particles.push(em);
        vp.vfx_highlight = Some(user_key(vp.particles.len() - 1));
    }
    if import {
        *action = EditorAction::ImportCustomVfx;
    }
    if let Some(idx) = user_delete {
        delete_user_vfx(vp, idx);
    }
}

/// Deleted embedded VFX can always be brought back.
fn removed_section(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n, catalog: &[SceneFxEntry]) {
    let removed: Vec<SceneFxEntry> = catalog
        .iter()
        .filter(|e| vp.scene_fx_overrides.get(&e.key).map(|o| o.removed).unwrap_or(false))
        .cloned()
        .collect();
    if removed.is_empty() {
        return;
    }
    let mut restore: Vec<String> = Vec::new();
    let mut restore_all = false;
    Section::new("ed_vfx_removed", &i18n.t("vfx_removed"))
        .icon(Icon::Delete)
        .default_open(false)
        .subtitle(removed.len().to_string())
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::Refresh, &i18n.t("vfx_restore_all")).clicked() {
                    restore_all = true;
                }
            },
            |ui| {
                for e in &removed {
                    ui_kit::list_row_h(ui, ("vfx_removed_row", &e.key), false, size::CONTROL_SM, |ui, _| {
                        color_dot(ui, rgb_color(e.color));
                        row_text(ui, &e.name, None, false, true, row_actions_w(1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_kit::icon_button_sm(ui, Icon::Refresh, &i18n.t("vfx_restore")).clicked() {
                                restore.push(e.key.clone());
                            }
                        });
                    });
                }
            },
        );
    if restore_all {
        restore.extend(removed.iter().map(|e| e.key.clone()));
    }
    for k in restore {
        if let Some(o) = vp.scene_fx_overrides.get_mut(&k) {
            o.removed = false;
        }
    }
}

fn library_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    local_particles: &[LocalParticleAsset],
    spawn_pos: [f32; 3],
) {
    let end_frame = ed.total_frames.max(60);
    Section::new("ed_vfx_library", &i18n.t("pt_library_heading"))
        .icon(Icon::Folder)
        .default_open(false)
        .subtitle(local_particles.len().to_string())
        .show(ui, |ui| {
            if local_particles.is_empty() {
                ui_kit::hint(ui, i18n.t("pt_library_empty"));
                return;
            }
            ui_kit::search_field(ui, &mut ed.local_vfx_search, &i18n.t("pnl_vfx_search"));
            ui.add_space(space::XS);
            let lq = ed.local_vfx_search.to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("ed_local_vfx_scroll")
                .max_height(size::THUMB)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (i, asset) in local_particles.iter().enumerate() {
                        if !lq.is_empty() && !asset.name.to_lowercase().contains(&lq) {
                            continue;
                        }
                        let layers = (asset.layers.len() > 1)
                            .then(|| i18n.tf("pnl_vfx_layers", "count", asset.layers.len()));
                        ui_kit::list_row_h(ui, ("vfx_lib_row", i), false, size::CONTROL_SM, |ui, _| {
                            color_dot(ui, rgb_color(asset.color));
                            row_text(ui, &asset.name, layers.as_deref(), false, false, row_actions_w(1));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui_kit::icon_button_sm(ui, Icon::Add, &i18n.t("pnl_vfx_add_to_scene")).clicked() {
                                    vp.particles.extend(asset.to_emitters(spawn_pos, end_frame));
                                    vp.vfx_highlight = Some(user_key(vp.particles.len() - 1));
                                }
                            });
                        });
                    }
                });
        });
}

fn game_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    vpk_particles: &[String],
    busy: bool,
    action: &mut EditorAction,
) {
    Section::new("ed_vfx_game", &i18n.t("vfx_from_game"))
        .icon(Icon::Download)
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let b = sm(Btn::secondary(i18n.t("pt_load_vpk")).icon(Icon::Download));
                if ui.add_enabled(!busy, b).clicked() {
                    *action = EditorAction::LoadVpkParticleList;
                }
                if !vpk_particles.is_empty() {
                    ui_kit::badge(ui, &i18n.tf("pnl_vfx_vpk_count", "count", vpk_particles.len()), ui_kit::Tone::Success);
                }
            });
            if vpk_particles.is_empty() {
                return;
            }
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
                for (cat, key) in [
                    (VfxCategoryFilter::All, "pt_cat_all"),
                    (VfxCategoryFilter::Abilities, "pt_cat_abilities"),
                    (VfxCategoryFilter::Weapons, "pt_cat_weapons"),
                    (VfxCategoryFilter::Ambient, "pt_cat_ambient"),
                    (VfxCategoryFilter::Ui, "pt_cat_ui"),
                ] {
                    ui_kit::chip_value(ui, &mut ed.vfx_cat, cat, &i18n.t(key));
                }
            });
            ui.add_space(space::XS);
            ui_kit::search_field(ui, &mut ed.particle_search, &i18n.t("pnl_vfx_search"));
            ui.add_space(space::XS);
            let q = ed.particle_search.to_lowercase();
            let vfx_cat = ed.vfx_cat;
            egui::ScrollArea::vertical()
                .id_salt("vpk_particle_list_scroll")
                .max_height(size::THUMB + size::CONTROL)
                .auto_shrink([false, true])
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
                        if shown > MAX_GAME_ROWS {
                            break;
                        }
                        let short = entry.trim_start_matches("particles/");
                        let is_sel = ed.selected_vpk_particle.as_deref() == Some(entry.as_str());
                        let r = ui_kit::list_row_h(ui, ("vpk_row", entry), is_sel, size::CONTROL_SM, |ui, _| {
                            row_text(ui, short, None, is_sel, false, 0.0);
                        });
                        if r.clicked() {
                            ed.selected_vpk_particle = Some(entry.clone());
                        }
                    }
                });
            ui.add_space(space::XS);
            let can_add = ed.selected_vpk_particle.is_some() && !busy;
            let b = Btn::secondary(i18n.t("pnl_vfx_extract")).icon(Icon::Download).fill_width();
            if ui.add_enabled(can_add, b).clicked() {
                if let Some(p) = ed.selected_vpk_particle.clone() {
                    *action = EditorAction::ExtractVpkParticle(p);
                }
            }
        });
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

fn user_inspector(ui: &mut egui::Ui, ed: &EditorState, vp: &mut ViewportSettings, i18n: &I18n, idx: usize) {
    let (mut delete, mut duplicate, mut to_model) = (false, false, false);
    let title = vp.particles[idx].name.clone();
    let kind = if vp.particles[idx].vpk_path.is_some() { i18n.t("pnl_vfx_kind_vpk") } else { i18n.t("pnl_vfx_kind_fx") };
    Section::new("ed_vfx_inspector", &title)
        .icon(Icon::Brush)
        .subtitle(kind)
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("vfx_delete")).clicked() {
                    delete = true;
                }
                if ui_kit::icon_button_sm(ui, Icon::ContentCopy, &i18n.t("vfx_duplicate")).clicked() {
                    duplicate = true;
                }
                if ui_kit::icon_button_sm(ui, Icon::MyLocation, &i18n.t("pt_move_to_model")).clicked() {
                    to_model = true;
                }
            },
            |ui| {
                let pt = &mut vp.particles[idx];
                ui_kit::property_row(ui, &i18n.t("pnl_name"), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut pt.name).desired_width(f32::INFINITY));
                });
                ui_kit::prop_color(ui, &i18n.t("pnl_color"), &mut pt.color);
                size_control(ui, i18n, &mut pt.size);
                ui_kit::prop_vec3(ui, &i18n.t("pnl_position"), &mut pt.pos, 0.06);
                Section::new(("vfx_adv", idx), &i18n.t("vfx_advanced")).default_open(false).show(ui, |ui| {
                    slider_row(ui, &i18n.t("pt_scale"), egui::Slider::new(&mut pt.scale, 0.03..=1.2).max_decimals(2));
                    drag_row(ui, &i18n.t("pt_count"), egui::DragValue::new(&mut pt.count).range(4..=400));
                    drag_row(ui, &i18n.t("pt_speed"), egui::DragValue::new(&mut pt.speed).range(0.0..=10.0).speed(0.08));
                    drag_row(
                        ui,
                        &i18n.t("pt_gravity"),
                        egui::DragValue::new(&mut pt.gravity).range(-6.0..=6.0).speed(0.08),
                    );
                    ui_kit::prop_toggle(ui, &i18n.t("pt_additive"), &mut pt.additive);
                    ui_kit::property_row(ui, &i18n.t("pnl_vfx_frames"), |ui| {
                        ui.spacing_mut().item_spacing.x = space::XS;
                        let w = ((ui.available_width() - space::XS) * 0.5).max(size::CONTROL);
                        let a = egui::DragValue::new(&mut pt.start_frame).prefix(i18n.t("pnl_vfx_in")).range(1..=4999);
                        ui.add_sized([w, size::CONTROL_SM], a);
                        let b = egui::DragValue::new(&mut pt.end_frame).prefix(i18n.t("pnl_vfx_out")).range(2..=5000);
                        ui.add_sized([w, size::CONTROL_SM], b);
                    });
                });
            },
        );
    if to_model {
        vp.particles[idx].pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
    }
    if duplicate {
        let c = vp.particles[idx].clone();
        vp.particles.push(c);
        vp.vfx_highlight = Some(user_key(vp.particles.len() - 1));
    } else if delete {
        delete_user_vfx(vp, idx);
    }
}

fn scene_inspector(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n, entry: &SceneFxEntry) {
    let mut ov: SceneFxOverride = vp.scene_fx_overrides.get(&entry.key).copied().unwrap_or_default();
    let before = ov;
    let (mut toggle_hidden, mut reset, mut remove) = (false, false, false);
    let hidden = ov.hidden;
    let tag = match entry.source {
        SceneFxSource::Map => i18n.t("vfx_group_map"),
        _ => i18n.t("vfx_group_model"),
    };
    Section::new("ed_vfx_inspector", &entry.name)
        .icon(Icon::AutoAwesome)
        .subtitle(tag)
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("vfx_delete")).clicked() {
                    remove = true;
                }
                if ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("vfx_reset")).clicked() {
                    reset = true;
                }
                let (icon, key) = if hidden { (Icon::VisibilityOff, "vfx_show") } else { (Icon::Visibility, "vfx_hide") };
                if ui_kit::icon_toggle_sm(ui, icon, hidden, &i18n.t(key)).clicked() {
                    toggle_hidden = true;
                }
            },
            |ui| {
                size_control(ui, i18n, &mut ov.size);
                slider_row(
                    ui,
                    &i18n.t("vfx_density"),
                    egui::Slider::new(&mut ov.density, 0.0..=4.0).max_decimals(2),
                )
                .on_hover_text(i18n.t("vfx_density_tip"));
                ui_kit::hint(ui, i18n.t("vfx_embedded_note"));
            },
        );
    if toggle_hidden {
        ov.hidden = !ov.hidden;
    }
    if reset {
        ov = SceneFxOverride::default();
    }
    if remove {
        ov.removed = true;
    }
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
