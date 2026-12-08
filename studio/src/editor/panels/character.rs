//! Editor → Character: model channels, transform (+ movement keys), model &
//! look, parts and animations.

use super::*;
use crate::ui_kit::{Btn, Section, Tab, Variant};

/// Read-only inputs of the Character tab.
pub(super) struct CharacterCtx<'a> {
    pub local_glbs: &'a [PathBuf],
    pub local_maps: &'a [PathBuf],
    pub scenes: &'a [PathBuf],
    pub vp_anims: &'a [(String, f32)],
    pub part_groups: &'a [ScenePartGroup],
    pub fps: u32,
    pub busy: bool,
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    cx: &CharacterCtx,
    preview_glb: &mut Option<PathBuf>,
    import_source_glb: &mut Option<PathBuf>,
    selected_scene: &mut Option<PathBuf>,
    action: &mut EditorAction,
) {
    channels_section(ui, ed, i18n, action);
    transform_section(ui, ed, i18n, action);
    model_section(ui, ed, i18n, cx, preview_glb, selected_scene, action);
    parts_section(ui, ed, i18n, cx.part_groups);
    animations_section(ui, ed, i18n, cx, import_source_glb, action);
}

// ── Channels ─────────────────────────────────────────────────────────────────

fn channels_section(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, action: &mut EditorAction) {
    let n = ed.channels.len();
    let mut add = false;
    Section::new("ed_channels", &i18n.t("ed_channels_heading"))
        .icon(Icon::Layers)
        .subtitle(n.to_string())
        .show_with_actions(
            ui,
            |ui| {
                let b = sm(Btn::ghost(i18n.t("pnl_ch_new")).icon(Icon::Add)).tooltip(i18n.t("pnl_ch_new_tip"));
                if ui.add(b).clicked() {
                    add = true;
                }
            },
            |ui| {
                for i in 0..n {
                    channel_row(ui, ed, i18n, i, n, action);
                }
                ui.add_space(space::XS);
                ui_kit::hint(ui, i18n.t("ed_channels_hint"));
            },
        );
    if add {
        *action = EditorAction::AddChannel;
    }
}

fn channel_row(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, i: usize, n: usize, action: &mut EditorAction) {
    let active = i == ed.active_channel;
    let color = EditorState::channel_color(i);
    let name = ed.channels[i].name.clone();
    let visible = ed.channels[i].visible;
    let glb = if active { ed.active_model_glb.as_deref() } else { ed.channels[i].glb.as_deref() };
    let file = glb.map(file_name).unwrap_or("").to_string();
    let meta = if file.is_empty() {
        Some(i18n.t("ed_channel_empty"))
    } else if file != format!("{name}.glb") && file != format!("{name}.gltf") {
        Some(file)
    } else {
        None
    };
    let (mut toggle_vis, mut focus, mut remove) = (false, false, false);
    let resp = ui_kit::list_row(ui, ("ed_channel_row", i), active, |ui, hovered| {
        color_dot(ui, color);
        let slots = if n > 1 { 3 } else { 2 };
        row_text(ui, &name, meta.as_deref(), active, !visible, row_actions_w(slots));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let icon = if visible { Icon::Visibility } else { Icon::VisibilityOff };
            if ui_kit::icon_toggle_sm(ui, icon, !visible, &i18n.t("pnl_ch_toggle_vis")).clicked() {
                toggle_vis = true;
            }
            if hovered {
                if ui_kit::icon_button_sm(ui, Icon::MyLocation, &i18n.t("ed_channel_focus_hint")).clicked() {
                    focus = true;
                }
                if n > 1 && ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("ed_channel_remove")).clicked() {
                    remove = true;
                }
            }
        });
    });
    if resp.clicked() && !active {
        *action = EditorAction::SwitchChannel(i);
    }
    if toggle_vis {
        ed.channels[i].visible = !visible;
    }
    if remove {
        *action = EditorAction::RemoveChannel(i);
    }
    if focus {
        *action = EditorAction::FocusChannel(i);
    }
}

// ── Transform ────────────────────────────────────────────────────────────────

fn transform_section(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, action: &mut EditorAction) {
    let (mut reset, mut toggle_move, mut place) = (false, false, false);
    let move_on = ed.move_model_mode;
    Section::new("ed_char_transform", &i18n.t("pnl_transform"))
        .icon(Icon::OpenWith)
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("pnl_transform_reset")).clicked() {
                    reset = true;
                }
                let tip = format!("{}\n{}", i18n.t("ed_move_3d_btn"), i18n.t("ed_move_3d_hint"));
                if ui_kit::icon_toggle_sm(ui, Icon::OpenWith, move_on, &tip).clicked() {
                    toggle_move = true;
                }
                let tip = format!("{}\n{}", i18n.t("ed_place_at_cam_btn"), i18n.t("ed_place_at_cam_hint"));
                if ui_kit::icon_button_sm(ui, Icon::CenterFocusStrong, &tip).clicked() {
                    place = true;
                }
            },
            |ui| {
                ui_kit::prop_vec3(ui, &i18n.t("pnl_position"), &mut ed.char_pos, 0.05);
                if ui_kit::prop_vec3_suffix(ui, &i18n.t("pnl_rotation"), &mut ed.char_rot_deg, 1.0, "°") {
                    for r in ed.char_rot_deg.iter_mut() {
                        *r = r.clamp(-180.0, 180.0);
                    }
                }
                slider_row(ui, &i18n.t("pnl_scale"), egui::Slider::new(&mut ed.char_scale, 0.05..=8.0).max_decimals(2));
                transform_keys(ui, ed, i18n);
            },
        );
    if reset {
        ed.char_pos = [0.0, 0.0, 0.0];
        ed.char_rot_deg = [0.0, 0.0, 0.0];
        ed.char_scale = 1.0;
    }
    if toggle_move {
        ed.move_model_mode = !ed.move_model_mode;
    }
    if place {
        *action = EditorAction::PlaceActiveAtCamera;
    }
}

/// Movement keyframes for the active model (position / rotation / scale).
fn transform_keys(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    use crate::editor::transform_keys::KeyEase;
    let frame = ed.current_frame.round() as i32;
    let follow_env = ed.channels.get(ed.active_channel).map(|c| c.follow_env).unwrap_or(false);
    if follow_env {
        return;
    }
    let frames = ed.channel_transform_frames(ed.active_channel);
    ui.add_space(space::SM);
    ui.horizontal(|ui| {
        ui.label(theme::overline(i18n.t("ed_xform_heading")));
        let n = ed.active_transform_key_count();
        if n > 0 {
            ui_kit::badge(ui, &n.to_string(), ui_kit::Tone::Neutral);
        }
        if !frames.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(sm(Btn::ghost(i18n.t("ed_xform_clear")))).clicked() {
                    ed.clear_active_transform_keys();
                }
            });
        }
    });
    let has_key = ed.active_has_transform_key_at(frame);
    ui.horizontal(|ui| {
        let lbl = if has_key { i18n.t("ed_xform_update_btn") } else { i18n.t("ed_xform_key_btn") };
        let key_btn = sm(Btn::accent(format!("{lbl} @{frame}")).icon(Icon::Key))
            .tooltip(i18n.t("ed_xform_key_tip"))
            .shortcut("K");
        if ui.add(key_btn).clicked() {
            ed.key_active_transform();
        }
        let del = sm(Btn::icon_only(Variant::Ghost, Icon::Delete)).tooltip(i18n.t("ed_xform_del_btn"));
        if ui.add_enabled(has_key, del).clicked() {
            ed.selected_key = Some(SelectedEditorKey::Transform(frame));
            ed.delete_selected_key();
        }
        let prev = frames.iter().rev().find(|&&f| f < frame).copied();
        let next = frames.iter().find(|&&f| f > frame).copied();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = sm(Btn::icon_only(Variant::Ghost, Icon::ChevronRight)).tooltip(i18n.t("ed_xform_next"));
            if ui.add_enabled(next.is_some(), b).clicked() {
                if let Some(f) = next {
                    ed.current_frame = f as f32;
                    ed.playing = false;
                }
            }
            let b = sm(Btn::icon_only(Variant::Ghost, Icon::ChevronLeft)).tooltip(i18n.t("ed_xform_prev"));
            if ui.add_enabled(prev.is_some(), b).clicked() {
                if let Some(f) = prev {
                    ed.current_frame = f as f32;
                    ed.playing = false;
                }
            }
        });
    });
    if let Some(ease) = ed.active_key_ease(frame) {
        let tabs = [
            Tab::new(KeyEase::Linear, Icon::ArrowForward, i18n.t("ed_xform_ease_linear")),
            Tab::new(KeyEase::Smooth, Icon::Sync, i18n.t("ed_xform_ease_smooth")),
            Tab::new(KeyEase::Hold, Icon::Pause, i18n.t("ed_xform_ease_hold")),
        ];
        let picked = ui_kit::property_row(ui, &i18n.t("pnl_ease_out"), |ui| ui_kit::segmented_inline(ui, ease, &tabs));
        if let Some(e) = picked {
            ed.set_active_key_ease(frame, e);
        }
    }
    ui_kit::prop_toggle(ui, &i18n.t("ed_xform_autokey"), &mut ed.auto_key_transform)
        .on_hover_text(i18n.t("ed_xform_autokey_tip"));
    if ed.active_transform_unkeyed_change() && !ed.auto_key_transform {
        ui_kit::callout(ui, ui_kit::Tone::Warning, Icon::Warning, i18n.t("ed_xform_unkeyed"));
    } else {
        ui_kit::hint(ui, i18n.t("pnl_xform_hint"));
    }
}

// ── Model & look ─────────────────────────────────────────────────────────────

fn model_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    cx: &CharacterCtx,
    preview_glb: &mut Option<PathBuf>,
    selected_scene: &mut Option<PathBuf>,
    action: &mut EditorAction,
) {
    use crate::app::skin_import::model_card_label;
    Section::new("ed_char_model", &i18n.t("pnl_model_look")).icon(Icon::Person).show(ui, |ui| {
        if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
            ui_kit::property_row(ui, &i18n.t("pnl_channel_name"), |ui| {
                ui.add(egui::TextEdit::singleline(&mut ch.name).desired_width(f32::INFINITY));
            });
        }
        let cur_glb = preview_glb.as_ref().map(|p| model_card_label(p)).unwrap_or_default();
        ui_kit::prop_combo(ui, "ed_glb_combo", &i18n.t("pnl_model"), cur_glb, |ui| {
            for g in cx.local_glbs {
                if ui.selectable_label(preview_glb.as_ref() == Some(g), model_card_label(g)).clicked() {
                    *preview_glb = Some(g.clone());
                    *action = EditorAction::LoadGlb(g.clone());
                }
            }
            if !cx.local_maps.is_empty() {
                ui.separator();
                ui.label(theme::overline(i18n.t("ed_bg_env3d")));
                for m in cx.local_maps {
                    if ui.selectable_label(preview_glb.as_ref() == Some(m), file_name(m)).clicked() {
                        *preview_glb = Some(m.clone());
                        *action = EditorAction::LoadGlb(m.clone());
                    }
                }
            }
        });

        crate::editor::texture_looks::draw_look_picker(ui, ed, i18n, cx.local_glbs, action);

        let cur_sc = selected_scene.as_deref().map(file_name).unwrap_or("").to_string();
        ui_kit::prop_combo(ui, "ed_scene_combo", &i18n.t("pnl_target_scene"), cur_sc, |ui| {
            for sc in cx.scenes {
                ui.selectable_value(selected_scene, Some(sc.clone()), file_name(sc));
            }
        });
    });
}

// ── Parts ────────────────────────────────────────────────────────────────────

fn hidden_count(part_groups: &[ScenePartGroup], hidden_parts: &BTreeSet<String>) -> usize {
    part_groups
        .iter()
        .flat_map(|g| g.parts.iter())
        .filter(|p| hidden_parts.contains(&p.id))
        .count()
}

fn parts_section(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, part_groups: &[ScenePartGroup]) {
    let hidden = hidden_count(part_groups, &ed.hidden_parts);
    let mut show_all = false;
    let title = i18n.t("ed_parts_heading");
    let mut section = Section::new("ed_char_parts", &title)
        .icon(Icon::Category)
        .default_open(false);
    if hidden > 0 {
        section = section.subtitle(i18n.tf("pnl_parts_hidden_n", "count", hidden));
    }
    section.show_with_actions(
        ui,
        |ui| {
            if hidden > 0 && ui.add(sm(Btn::ghost(i18n.t("ed_parts_show_all")))).clicked() {
                show_all = true;
            }
        },
        |ui| parts_list(ui, part_groups, &mut ed.hidden_parts, &mut ed.part_search, i18n, "ed_parts"),
    );
    if show_all {
        ed.hidden_parts.clear();
    }
}

fn set_hidden(hidden_parts: &mut BTreeSet<String>, id: &str, visible: bool) {
    if visible {
        hidden_parts.remove(id);
    } else {
        hidden_parts.insert(id.to_string());
    }
}

/// Reusable UI to toggle visibility of individual mesh nodes and sub-part
/// accessories (weapons, jars, backpacks, props, duplicate heads, etc.).
pub fn draw_model_parts_ui(
    ui: &mut egui::Ui,
    part_groups: &[ScenePartGroup],
    hidden_parts: &mut BTreeSet<String>,
    search: &mut String,
    i18n: &I18n,
    id_salt: &str,
) {
    let hidden = hidden_count(part_groups, hidden_parts);
    ui.horizontal(|ui| {
        ui.label(theme::heading(i18n.t("ed_parts_heading")));
        if hidden > 0 {
            ui_kit::badge(ui, &i18n.tf("pnl_parts_hidden_n", "count", hidden), ui_kit::Tone::Accent);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(sm(Btn::ghost(i18n.t("ed_parts_show_all")))).clicked() {
                    hidden_parts.clear();
                }
            });
        }
    });
    parts_list(ui, part_groups, hidden_parts, search, i18n, id_salt);
}

fn parts_list(
    ui: &mut egui::Ui,
    part_groups: &[ScenePartGroup],
    hidden_parts: &mut BTreeSet<String>,
    search: &mut String,
    i18n: &I18n,
    id_salt: &str,
) {
    if part_groups.is_empty() {
        ui_kit::hint(ui, i18n.t("ed_parts_none"));
        return;
    }
    let total_parts: usize = part_groups.iter().map(|g| g.parts.len()).sum();
    if total_parts > 6 {
        ui_kit::search_field(ui, search, &i18n.t("ed_parts_search"));
        ui.add_space(space::XS);
    }
    let needle = search.trim().to_lowercase();
    for (gi, group) in part_groups.iter().enumerate() {
        let node_short = crate::editor::left_panel::short_part_label(&group.node_name);
        let node_matches = needle.is_empty() || group.node_name.to_lowercase().contains(&needle);
        if group.parts.len() == 1 {
            let part = &group.parts[0];
            if !node_matches && !part.mat_name.to_lowercase().contains(&needle) {
                continue;
            }
            let mut visible = !hidden_parts.contains(&part.id);
            let resp = ui_kit::prop_toggle(ui, node_short, &mut visible);
            if resp.changed() {
                set_hidden(hidden_parts, &part.id, visible);
            }
            resp.on_hover_text(format!("{} · {}", group.node_name, part.mat_name));
            continue;
        }
        let matching: Vec<_> = group
            .parts
            .iter()
            .filter(|p| node_matches || p.mat_name.to_lowercase().contains(&needle))
            .collect();
        if matching.is_empty() {
            continue;
        }
        let mut group_vis = group.parts.iter().any(|p| !hidden_parts.contains(&p.id));
        ui.horizontal_top(|ui| {
            if ui_kit::toggle(ui, &mut group_vis).on_hover_text(i18n.t("pnl_parts_group_tip")).changed() {
                for p in &group.parts {
                    set_hidden(hidden_parts, &p.id, group_vis);
                }
            }
            egui::CollapsingHeader::new(format!("{} ({})", node_short, group.parts.len()))
                .id_salt((id_salt, gi, &group.node_name))
                .default_open(gi == 0 || !needle.is_empty())
                .show(ui, |ui| {
                    for part in &matching {
                        let mut vis = !hidden_parts.contains(&part.id);
                        let resp = ui_kit::prop_toggle(ui, &part.mat_name, &mut vis);
                        if resp.changed() {
                            set_hidden(hidden_parts, &part.id, vis);
                        }
                        resp.on_hover_text(&part.id);
                    }
                });
        });
    }
}

// ── Animations ───────────────────────────────────────────────────────────────

fn animations_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    cx: &CharacterCtx,
    import_source_glb: &mut Option<PathBuf>,
    action: &mut EditorAction,
) {
    use crate::app::skin_import::model_card_label;
    Section::new("ed_char_anims", &i18n.t("pnl_animations"))
        .icon(Icon::Animation)
        .subtitle(cx.vp_anims.len().to_string())
        .show(ui, |ui| {
            let is_open = ed.bottom_tab == EditorBottomTab::Animations;
            let label = i18n.t("ed_anim_browse_btn");
            let btn = if is_open { Btn::accent(label) } else { Btn::primary(label) };
            let btn = btn.icon(Icon::VideoLibrary).fill_width();
            if ui.add_enabled(!cx.vp_anims.is_empty(), btn).clicked() {
                ed.bottom_tab = if is_open {
                    ed.preview_anim = None;
                    EditorBottomTab::Timeline
                } else {
                    EditorBottomTab::Animations
                };
            }
            if let Some(pick) = ed.clip_picker_anim.clone() {
                let short = pick.rsplit('/').next().unwrap_or(&pick).to_string();
                ui_kit::property_row(ui, &i18n.t("pnl_anim_picked"), |ui| {
                    ui.add(egui::Label::new(theme::strong(short)).truncate());
                });
                let b = Btn::secondary(i18n.t("pnl_add_clip")).icon(Icon::Add).fill_width();
                if ui.add(b).clicked() {
                    let dur = cx.vp_anims.iter().find(|(n, _)| *n == pick).map(|(_, d)| *d).unwrap_or(1.5);
                    ed.add_clip(pick.clone(), dur, cx.fps);
                }
            }
            ui.add_space(space::XS);
            let b = Btn::secondary(i18n.t("pnl_import_anim")).icon(Icon::UploadFile).fill_width();
            if ui.add_enabled(!cx.busy, b).clicked() {
                *action = EditorAction::ImportCustomAnim;
            }
            if !cx.local_glbs.is_empty() {
                ui.add_space(space::XS);
                let cur_src = import_source_glb.as_ref().map(|p| model_card_label(p)).unwrap_or_default();
                ui_kit::prop_combo(ui, "ed_import_local_glb", &i18n.t("pnl_anim_from_model"), cur_src, |ui| {
                    for g in cx.local_glbs {
                        ui.selectable_value(import_source_glb, Some(g.clone()), model_card_label(g));
                    }
                });
                if let Some(src) = import_source_glb.clone() {
                    let b = Btn::secondary(i18n.t("ed_btn_import_local_glb")).icon(Icon::Download).fill_width();
                    if ui.add_enabled(!cx.busy, b).clicked() {
                        *action = EditorAction::ImportLocalGlb(src);
                    }
                }
            }
        });
}
