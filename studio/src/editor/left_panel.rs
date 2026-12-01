//! Editor left inspector panel: Models & Channels, Bodygroups/Parts, Shaders, Camera,
//! Lights, Effects (`.vpcf` VFX & presets), Background, and Post-FX.

use super::*;

pub(super) fn matches_bone_group(bone: &str, group: BoneGroupFilter) -> bool {
    let b = bone.to_lowercase();
    let is_left = b.contains("_l") || b.contains("left") || b.ends_with(".l");
    let is_right = b.contains("_r") || b.contains("right") || b.ends_with(".r");
    match group {
        BoneGroupFilter::All => true,
        BoneGroupFilter::Head => b.contains("head") || b.contains("neck") || b.contains("jaw") || b.contains("eye") || b.contains("brow"),
        BoneGroupFilter::Torso => b.contains("spine") || b.contains("pelvis") || b.contains("chest") || b.contains("hips") || b.contains("root"),
        BoneGroupFilter::ArmL => is_left && (b.contains("arm") || b.contains("clavicle") || b.contains("shoulder") || b.contains("hand") || b.contains("elbow") || b.contains("finger") || b.contains("wrist")),
        BoneGroupFilter::ArmR => is_right && (b.contains("arm") || b.contains("clavicle") || b.contains("shoulder") || b.contains("hand") || b.contains("elbow") || b.contains("finger") || b.contains("wrist")),
        BoneGroupFilter::Legs => b.contains("leg") || b.contains("thigh") || b.contains("calf") || b.contains("knee") || b.contains("foot") || b.contains("ankle") || b.contains("toe"),
    }
}

pub(super) fn short_part_label(raw: &str) -> &str {
    raw.split_once('.').map(|(_, rest)| rest).unwrap_or(raw)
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
    let total_parts: usize = part_groups.iter().map(|g| g.parts.len()).sum();
    let hidden_count = part_groups
        .iter()
        .flat_map(|g| g.parts.iter())
        .filter(|p| hidden_parts.contains(&p.id))
        .count();

    ui.horizontal(|ui| {
        ui.strong(egui::RichText::new(i18n.t("ed_parts_heading")).color(theme::ACCENT_AMBER()));
        if hidden_count > 0 {
            ui.label(
                egui::RichText::new(format!("({} {})", hidden_count, i18n.t("ed_parts_hidden")))
                    .small()
                    .color(theme::ACCENT_BLUE()),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if hidden_count > 0 && ui.small_button(i18n.t("ed_parts_show_all")).clicked() {
                hidden_parts.clear();
            }
        });
    });

    if part_groups.is_empty() {
        ui.label(
            egui::RichText::new(i18n.t("ed_parts_none"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return;
    }

    if total_parts > 6 {
        ui.add(
            egui::TextEdit::singleline(search)
                .hint_text(i18n.t("ed_parts_search"))
                .desired_width(f32::INFINITY),
        );
    }

    let needle = search.trim().to_lowercase();
    for (gi, group) in part_groups.iter().enumerate() {
        let node_short = short_part_label(&group.node_name);
        let node_matches = needle.is_empty() || group.node_name.to_lowercase().contains(&needle);

        if group.parts.len() == 1 {
            let part = &group.parts[0];
            if !node_matches && !part.mat_name.to_lowercase().contains(&needle) {
                continue;
            }
            let mut visible = !hidden_parts.contains(&part.id);
            let resp = ui.checkbox(&mut visible, node_short);
            if resp.changed() {
                if visible {
                    hidden_parts.remove(&part.id);
                } else {
                    hidden_parts.insert(part.id.clone());
                }
            }
            resp.on_hover_text(format!("{} · {}", group.node_name, part.mat_name));
        } else {
            let matching_parts: Vec<_> = group
                .parts
                .iter()
                .filter(|p| node_matches || p.mat_name.to_lowercase().contains(&needle))
                .collect();
            if matching_parts.is_empty() {
                continue;
            }
            let any_visible = group.parts.iter().any(|p| !hidden_parts.contains(&p.id));
            let mut group_vis = any_visible;
            ui.horizontal_top(|ui| {
                let cb = ui.checkbox(&mut group_vis, "");
                if cb.changed() {
                    for p in &group.parts {
                        if group_vis {
                            hidden_parts.remove(&p.id);
                        } else {
                            hidden_parts.insert(p.id.clone());
                        }
                    }
                }
                let header_lbl = format!("{} ({})", node_short, group.parts.len());
                egui::CollapsingHeader::new(header_lbl)
                    .id_salt((id_salt, gi, &group.node_name))
                    .default_open(gi == 0 || !needle.is_empty())
                    .show(ui, |ui| {
                        for part in &matching_parts {
                            let mut vis = !hidden_parts.contains(&part.id);
                            let resp = ui.checkbox(&mut vis, &part.mat_name);
                            if resp.changed() {
                                if vis {
                                    hidden_parts.remove(&part.id);
                                } else {
                                    hidden_parts.insert(part.id.clone());
                                }
                            }
                            resp.on_hover_text(&part.id);
                        }
                    });
            });
        }
    }
}

pub fn draw_editor_left_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_settings: &mut ViewportSettings,
    char_base_center: glam::Vec3,
    i18n: &I18n,
    local_glbs: &[PathBuf],
    local_maps: &[PathBuf],
    saved_backgrounds: &[crate::backgrounds::SavedBackgroundRef],
    scenes: &[PathBuf],
    preview_glb: &mut Option<PathBuf>,
    import_source_glb: &mut Option<PathBuf>,
    selected_scene: &mut Option<PathBuf>,
    vp_anims: &[(String, f32)],
    bones: &[String],
    part_groups: &[ScenePartGroup],
    materials: &[SceneMaterialInfo],
    local_particles: &[LocalParticleAsset],
    vpk_particles: &[String],
    fps: u32,
    busy: bool,
) -> EditorAction {
    let mut action = EditorAction::None;

    theme::card_frame().show(ui, |ui| {
        // Sub-tab switcher for clean, uncluttered navigation
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            for (tab, icon, key) in [
                (EditorSubTab::Library, Icon::GridOn, "ed_sub_library"),
                (EditorSubTab::Character, Icon::Person, "ed_sub_character"),
                (EditorSubTab::Bones, Icon::AccessibilityNew, "ed_sub_bones"),
                (EditorSubTab::Shaders, Icon::Tune, "ed_sub_shaders"),
                (EditorSubTab::Lights, Icon::LightMode, "ed_sub_lights"),
                (EditorSubTab::Environment, Icon::Public, "ed_sub_environment"),
                (EditorSubTab::Camera, Icon::Videocam, "ed_sub_camera"),
                (EditorSubTab::Effects, Icon::AutoAwesome, "ed_sub_effects"),
            ] {
                let active = ed.sub_tab == tab;
                let lbl = i18n.t(key);
                let btn = icons::toggle_button(&ctx, active, icon, &lbl);
                if ui.add(btn).clicked() {
                    ed.sub_tab = tab;
                }
            }
        });

        ui.separator();

        let body_h = (ui.available_height() - 42.0).max(160.0);
        egui::ScrollArea::vertical()
            .max_height(body_h)
            .show(ui, |ui| match ed.sub_tab {
                // Drawn by the app (needs thumbnails & renderers): see `draw_editor_library`.
                EditorSubTab::Library => {}
                EditorSubTab::Character => {
                    // --- Video-Editor Model Channels (zero-reload persistent layers) ---
                    ui.horizontal(|ui| {
                        let ctx = ui.ctx().clone();
                        ui.add(icons::image(&ctx, Icon::Layers, 15.0, theme::ACCENT_BLUE()));
                        ui.strong(egui::RichText::new(i18n.t("ed_channels_heading")).color(theme::ACCENT_BLUE()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(icons::small_button(&ctx, Icon::Add, &i18n.t("ed_channel_add"))).clicked() {
                                action = EditorAction::AddChannel;
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(i18n.t("ed_channels_hint"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                    ui.add_space(2.0);

                    let ch_count = ed.channels.len();
                    for i in 0..ch_count {
                        let active = i == ed.active_channel;
                        let color = EditorState::channel_color(i);
                        let ch_name = ed.channels[i].name.clone();
                        let ch_visible = ed.channels[i].visible;
                        let ch_file = if active {
                            ed.active_model_glb
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_string()
                        } else {
                            ed.channels[i]
                                .glb
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_string()
                        };

                        let row_fill = if active {
                            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36)
                        } else {
                            theme::BG_WIDGET()
                        };
                        let row_stroke = if active {
                            Stroke::new(1.5_f32, color)
                        } else {
                            Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
                        };
                        egui::Frame::none()
                            .fill(row_fill)
                            .stroke(row_stroke)
                            .rounding(Rounding::same(5.0))
                            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    // Select channel (instant, zero viewport reload)
                                    let btn_lbl = if ch_file.is_empty() {
                                        format!("{} ({})", ch_name, i18n.t("ed_channel_empty"))
                                    } else {
                                        ch_name.clone()
                                    };
                                    let btn = egui::Button::new(
                                        egui::RichText::new(btn_lbl)
                                            .strong()
                                            .color(if active { Color32::WHITE } else { color }),
                                    )
                                    .fill(if active { color } else { theme::BG_DARK() })
                                    .stroke(Stroke::new(1.0_f32, color));
                                    if ui.add(btn).clicked() && !active {
                                        action = EditorAction::SwitchChannel(i);
                                    }

                                    if !ch_file.is_empty() && ch_file != format!("{}.glb", ch_name) && ch_file != format!("{}.gltf", ch_name) {
                                        ui.label(
                                            egui::RichText::new(&ch_file)
                                                .small()
                                                .color(theme::TEXT_MUTED()),
                                        );
                                    }

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let ctx = ui.ctx().clone();
                                        if ch_count > 1 {
                                            if ui
                                                .add(icons::icon_button(&ctx, Icon::Delete, 13.0, theme::TEXT_MUTED()))
                                                .on_hover_text(i18n.t("ed_channel_remove"))
                                                .clicked()
                                            {
                                                action = EditorAction::RemoveChannel(i);
                                            }
                                        }
                                        if ui
                                            .add(icons::small_button(&ctx, Icon::MyLocation, &i18n.t("ed_channel_focus")))
                                            .on_hover_text(i18n.t("ed_channel_focus_hint"))
                                            .clicked()
                                        {
                                            action = EditorAction::FocusChannel(i);
                                        }
                                        let vis_icon = if ch_visible { Icon::Visibility } else { Icon::VisibilityOff };
                                        let vis_tint = if ch_visible { theme::ACCENT_GREEN() } else { theme::TEXT_MUTED() };
                                        let vis_tip = if ch_visible { i18n.t("ed_channel_show") } else { i18n.t("ed_channel_hide") };
                                        if ui
                                            .add(icons::icon_button(&ctx, vis_icon, 14.0, vis_tint))
                                            .on_hover_text(vis_tip)
                                            .clicked()
                                        {
                                            ed.channels[i].visible = !ed.channels[i].visible;
                                        }
                                    });
                                });
                            });
                    }

                    ui.separator();

                    // Active channel name & 3D model assignment
                    if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("ed_channel_name"));
                            ui.add(
                                egui::TextEdit::singleline(&mut ch.name)
                                    .desired_width(140.0),
                            );
                        });
                    }

                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_character"));
                        let cur_glb = preview_glb
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str())
                            .unwrap_or("...");
                        egui::ComboBox::from_id_salt("ed_glb_combo")
                            .selected_text(cur_glb)
                            .show_ui(ui, |ui| {
                                for g in local_glbs {
                                    let n = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                    if ui.selectable_label(preview_glb.as_ref() == Some(g), n).clicked() {
                                        *preview_glb = Some(g.clone());
                                        action = EditorAction::LoadGlb(g.clone());
                                    }
                                }
                                if !local_maps.is_empty() {
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(i18n.t("ed_bg_env3d"))
                                            .small()
                                            .color(theme::ACCENT_AMBER()),
                                    );
                                    for m in local_maps {
                                        let n = m.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        if ui.selectable_label(preview_glb.as_ref() == Some(m), n).clicked() {
                                            *preview_glb = Some(m.clone());
                                            action = EditorAction::LoadGlb(m.clone());
                                        }
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        ui.label(i18n.t("anim_target_scene"));
                        let cur_sc = selected_scene
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str())
                            .unwrap_or("...");
                        egui::ComboBox::from_id_salt("ed_scene_combo")
                            .selected_text(cur_sc)
                            .show_ui(ui, |ui| {
                                for sc in scenes {
                                    let n = sc.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                    ui.selectable_value(selected_scene, Some(sc.clone()), n);
                                }
                            });
                    });

                    ui.separator();
                    ui.horizontal(|ui| {
                        let ctx = ui.ctx().clone();
                        ui.strong(egui::RichText::new(i18n.t("ed_char_transform")).color(theme::ACCENT_AMBER()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(icons::small_button(&ctx, Icon::Refresh, &i18n.t("ed_reset"))).clicked() {
                                ed.char_pos = [0.0, 0.0, 0.0];
                                ed.char_rot_deg = [0.0, 0.0, 0.0];
                                ed.char_scale = 1.0;
                            }
                            if ui
                                .add(icons::small_toggle_button(
                                    &ctx,
                                    ed.move_model_mode,
                                    Icon::OpenWith,
                                    &i18n.t("ed_move_3d_btn"),
                                ))
                                .on_hover_text(i18n.t("ed_move_3d_hint"))
                                .clicked()
                            {
                                ed.move_model_mode = !ed.move_model_mode;
                            }
                            if ui
                                .add(icons::small_button(&ctx, Icon::CenterFocusStrong, &i18n.t("ed_place_at_cam_btn")))
                                .on_hover_text(i18n.t("ed_place_at_cam_hint"))
                                .clicked()
                            {
                                action = EditorAction::PlaceActiveAtCamera;
                            }
                        });
                    });
                    ui.label(egui::RichText::new(i18n.t("ed_char_pos")).small().color(theme::TEXT_MUTED()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut ed.char_pos[0]).prefix("X ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut ed.char_pos[1]).prefix("Y ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut ed.char_pos[2]).prefix("Z ").speed(0.05));
                    });
                    ui.label(egui::RichText::new(i18n.t("ed_char_rot")).small().color(theme::TEXT_MUTED()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut ed.char_rot_deg[0]).prefix("Rx ").speed(1.0).range(-180.0..=180.0));
                        ui.add(egui::DragValue::new(&mut ed.char_rot_deg[1]).prefix("Ry ").speed(1.0).range(-180.0..=180.0));
                        ui.add(egui::DragValue::new(&mut ed.char_rot_deg[2]).prefix("Rz ").speed(1.0).range(-180.0..=180.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_char_scale"));
                        ui.add(egui::Slider::new(&mut ed.char_scale, 0.05..=8.0).max_decimals(2));
                    });
                    draw_transform_key_controls(ui, ed, i18n);

                    ui.separator();
                    draw_model_parts_ui(
                        ui,
                        part_groups,
                        &mut ed.hidden_parts,
                        &mut ed.part_search,
                        i18n,
                        "ed_parts",
                    );

                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let browse_lbl = format!(
                            "{} ({})",
                            i18n.t("ed_anim_browse_btn"),
                            vp_anims.len()
                        );
                        let is_open = ed.bottom_tab == EditorBottomTab::Animations;
                        let btn = if is_open {
                            theme::accent_button(&browse_lbl)
                        } else {
                            theme::primary_button(&browse_lbl)
                        };
                        if ui.add_enabled(!vp_anims.is_empty(), btn).clicked() {
                            ed.bottom_tab = if is_open {
                                ed.preview_anim = None;
                                EditorBottomTab::Timeline
                            } else {
                                EditorBottomTab::Animations
                            };
                        }
                        if let Some(ref pick) = ed.clip_picker_anim.clone() {
                            let short = pick.rsplit('/').next().unwrap_or(pick);
                            ui.label(egui::RichText::new(short).small().color(theme::TEXT_MUTED()));
                            if ui.small_button(i18n.t("ed_btn_add_clip")).clicked() {
                                let dur = vp_anims
                                    .iter()
                                    .find(|(n, _)| n == pick)
                                    .map(|(_, d)| *d)
                                    .unwrap_or(1.5);
                                ed.add_clip(pick.clone(), dur, fps);
                            }
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Button::new(i18n.t("ed_btn_import_anim")))
                            .clicked()
                        {
                            action = EditorAction::ImportCustomAnim;
                        }
                    });
                    if !local_glbs.is_empty() {
                        ui.horizontal(|ui| {
                            let cur_src = import_source_glb
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("...");
                            egui::ComboBox::from_id_salt("ed_import_local_glb")
                                .width(150.0)
                                .selected_text(cur_src)
                                .show_ui(ui, |ui| {
                                    for g in local_glbs {
                                        let n = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        ui.selectable_value(import_source_glb, Some(g.clone()), n);
                                    }
                                });
                            if let Some(src) = import_source_glb.clone() {
                                if ui
                                    .add_enabled(!busy, egui::Button::new(i18n.t("ed_btn_import_local_glb")))
                                    .clicked()
                                {
                                    action = EditorAction::ImportLocalGlb(src);
                                }
                            }
                        });
                    }
                }

                EditorSubTab::Bones => {
                    ui.label(egui::RichText::new(i18n.t("ed_bone_help")).small().color(theme::TEXT_MUTED()));
                    ui.add_space(4.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::All, i18n.t("ed_bone_group_all"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::Head, i18n.t("ed_bone_group_head"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::Torso, i18n.t("ed_bone_group_torso"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::ArmL, i18n.t("ed_bone_group_arm_l"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::ArmR, i18n.t("ed_bone_group_arm_r"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::Legs, i18n.t("ed_bone_group_legs"));
                    });

                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_bone_search"));
                        ui.text_edit_singleline(&mut ed.bone_search);
                    });

                    let cur_frame = ed.current_frame.round() as i32;
                    if let Some(bone) = ed.selected_bone.clone() {
                        ui.add_space(4.0);
                        theme::card_frame().show(ui, |ui| {
                            let mut delta = ed
                                .bone_keyframes
                                .get(&bone)
                                .map(|tr| eval_bone_delta(tr, ed.current_frame))
                                .unwrap_or_default();
                            let kf_count = ed.bone_keyframes.get(&bone).map(|m| m.len()).unwrap_or(0);

                            ui.horizontal(|ui| {
                                ui.strong(egui::RichText::new(&bone).color(theme::ACCENT_GREEN()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new(i18n.tf("ed_bone_keys_count", "count", kf_count))
                                            .small()
                                            .color(theme::TEXT_MUTED()),
                                    );
                                });
                            });

                            let mut changed = false;
                            ui.label(egui::RichText::new(i18n.t("ed_bone_rot_tilt")).small().color(theme::TEXT_MUTED()));
                            changed |= ui.add(egui::Slider::new(&mut delta.rot_deg[0], -180.0..=180.0).suffix("°")).changed();
                            ui.label(egui::RichText::new(i18n.t("ed_bone_rot_turn")).small().color(theme::TEXT_MUTED()));
                            changed |= ui.add(egui::Slider::new(&mut delta.rot_deg[1], -180.0..=180.0).suffix("°")).changed();
                            ui.label(egui::RichText::new(i18n.t("ed_bone_rot_roll")).small().color(theme::TEXT_MUTED()));
                            changed |= ui.add(egui::Slider::new(&mut delta.rot_deg[2], -180.0..=180.0).suffix("°")).changed();

                            ui.label(egui::RichText::new(i18n.t("ed_bone_pos")).small().color(theme::TEXT_MUTED()));
                            ui.horizontal(|ui| {
                                changed |= ui.add(egui::DragValue::new(&mut delta.pos_offset[0]).prefix("Tx ").speed(0.01)).changed();
                                changed |= ui.add(egui::DragValue::new(&mut delta.pos_offset[1]).prefix("Ty ").speed(0.01)).changed();
                                changed |= ui.add(egui::DragValue::new(&mut delta.pos_offset[2]).prefix("Tz ").speed(0.01)).changed();
                            });

                            if changed {
                                if ed.bone_limits {
                                    delta = super::bone_pose::limit_delta(&bone, delta);
                                }
                                ed.bone_keyframes
                                    .entry(bone.clone())
                                    .or_default()
                                    .insert(cur_frame, delta);
                            }

                            ui.horizontal(|ui| {
                                if ui.add(theme::primary_button(&i18n.t("ed_btn_add_key"))).clicked() {
                                    ed.bone_keyframes
                                        .entry(bone.clone())
                                        .or_default()
                                        .insert(cur_frame, delta);
                                }
                                if ui.button(i18n.t("ed_btn_del_key")).clicked() {
                                    if let Some(tr) = ed.bone_keyframes.get_mut(&bone) {
                                        tr.remove(&cur_frame);
                                    }
                                }
                                if ui.button(i18n.t("ed_btn_reset_bone")).clicked() {
                                    ed.bone_keyframes
                                        .entry(bone.clone())
                                        .or_default()
                                        .insert(cur_frame, BonePoseDelta::default());
                                }
                            });
                        });
                    }

                    ui.separator();
                    let bq = ed.bone_search.to_lowercase();
                    for bone in bones {
                        if !matches_bone_group(bone, ed.bone_group) {
                            continue;
                        }
                        if !bq.is_empty() && !bone.to_lowercase().contains(&bq) {
                            continue;
                        }
                        let has_kfs = ed
                            .bone_keyframes
                            .get(bone)
                            .map(|m| !m.is_empty())
                            .unwrap_or(false);
                        let lbl = if has_kfs {
                            format!("* {}", bone)
                        } else {
                            bone.clone()
                        };
                        let is_sel = ed.selected_bone.as_deref() == Some(bone.as_str());
                        if ui.selectable_label(is_sel, lbl).clicked() {
                            ed.selected_bone = Some(bone.clone());
                        }
                    }
                }

                EditorSubTab::Shaders => {
                    // 1) Authentic Deadlock Game Shader Mode & Stylized NPR Look controls
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(
                                egui::RichText::new(i18n.t("dl_style_heading"))
                                    .color(theme::ACCENT_AMBER()),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let is_dl = vp_settings.render_mode == RenderMode::Deadlock;
                                let lbl = if is_dl {
                                    i18n.t("dl_style_active")
                                } else {
                                    i18n.t("dl_style_enable")
                                };
                                let btn = if is_dl {
                                    theme::primary_button(&lbl)
                                } else {
                                    egui::Button::new(lbl)
                                };
                                if ui.add(btn).clicked() {
                                    vp_settings.render_mode = RenderMode::Deadlock;
                                }
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(i18n.t("ed_shader_mode"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                            for (mode, key) in [
                                (RenderMode::Deadlock, "vp_mode_deadlock"),
                                (RenderMode::RaytracedLook, "vp_mode_rt"),
                                (RenderMode::Shaded, "vp_mode_shaded"),
                                (RenderMode::Unlit, "vp_mode_unlit"),
                                (RenderMode::Clay, "vp_mode_clay"),
                            ] {
                                ui.selectable_value(&mut vp_settings.render_mode, mode, i18n.t(key));
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_style_presets")).small().color(theme::TEXT_MUTED()));
                            for (pid, pkey) in [
                                ("classic", "dl_preset_classic"),
                                ("hideout_warm", "dl_preset_hideout"),
                                ("noir_comic", "dl_preset_noir"),
                            ] {
                                if ui.small_button(i18n.t(pkey)).clicked() {
                                    vp_settings.render_mode = RenderMode::Deadlock;
                                    vp_settings.deadlock_style = DeadlockStyle::preset(pid);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_shadow_tint")).small());
                            ui.color_edit_button_rgb(&mut vp_settings.deadlock_style.shadow_tint);
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_ramp_softness")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.ramp_softness, 0.05..=0.90)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_rim_intensity")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.rim_intensity, 0.0..=2.0)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_spec_cutoff")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.spec_cutoff, 0.05..=0.95)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_outline_strength")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.outline_strength, 0.0..=1.0)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_bloom_strength")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.bloom_strength, 0.0..=0.80)
                                    .max_decimals(2),
                            );
                        });
                    });

                    ui.add_space(6.0);

                    // 2) Per-Material overrides for the active 3D model
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(
                                egui::RichText::new(i18n.t("ed_materials_heading"))
                                    .color(theme::ACCENT_AMBER()),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if !ed.material_overrides.is_empty()
                                    && ui.small_button(i18n.t("ed_mat_reset_all")).clicked()
                                {
                                    ed.material_overrides.clear();
                                }
                            });
                        });
                        if materials.is_empty() {
                            ui.label(
                                egui::RichText::new(i18n.t("ed_mat_empty"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                            return;
                        }
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("search_label"));
                            ui.text_edit_singleline(&mut ed.material_search);
                        });

                        let mq = ed.material_search.to_lowercase();
                        let filtered_mats: Vec<&SceneMaterialInfo> = materials
                            .iter()
                            .filter(|m| mq.is_empty() || m.mat_name.to_lowercase().contains(&mq))
                            .collect();

                        if ed.selected_material.is_none() {
                            if let Some(first) = filtered_mats.first() {
                                ed.selected_material = Some(first.mat_name.clone());
                            }
                        }

                        egui::ScrollArea::vertical()
                            .id_salt("ed_materials_list")
                            .max_height(135.0)
                            .show(ui, |ui| {
                                for mat in &filtered_mats {
                                    let is_mod = ed.material_overrides.contains_key(&mat.mat_name);
                                    let is_sel = ed.selected_material.as_deref() == Some(mat.mat_name.as_str());
                                    let mut badges = Vec::new();
                                    if mat.has_orm {
                                        badges.push("ORM");
                                    }
                                    if mat.has_emissive {
                                        badges.push("Emissive");
                                    }
                                    let suffix = if badges.is_empty() {
                                        format!("({}p)", mat.part_count)
                                    } else {
                                        format!("({}p · {})", mat.part_count, badges.join("+"))
                                    };
                                    let label = if is_mod {
                                        format!("* {}  {}", mat.mat_name, suffix)
                                    } else {
                                        format!("{}  {}", mat.mat_name, suffix)
                                    };
                                    let text = if is_mod {
                                        egui::RichText::new(label).color(theme::ACCENT_GREEN())
                                    } else {
                                        egui::RichText::new(label)
                                    };
                                    if ui.selectable_label(is_sel, text).clicked() {
                                        ed.selected_material = Some(mat.mat_name.clone());
                                    }
                                }
                            });

                        if let Some(sel_name) = ed.selected_material.clone() {
                            if let Some(info) = materials.iter().find(|m| m.mat_name == sel_name) {
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.strong(&info.mat_name);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ed.material_overrides.contains_key(&sel_name)
                                            && ui.small_button(i18n.t("ed_reset")).clicked()
                                        {
                                            ed.material_overrides.remove(&sel_name);
                                        }
                                    });
                                });

                                let mut ov = ed
                                    .material_overrides
                                    .get(&sel_name)
                                    .copied()
                                    .unwrap_or_default();

                                // Quick 1-click surface material presets
                                ui.horizontal_wrapped(|ui| {
                                    for (pid, pkey) in [
                                        ("original", "ed_mat_preset_original"),
                                        ("matte_cloth", "ed_mat_preset_cloth"),
                                        ("polished_metal", "ed_mat_preset_metal"),
                                        ("wet_leather", "ed_mat_preset_leather"),
                                        ("neon_glow", "ed_mat_preset_neon"),
                                    ] {
                                        if ui.small_button(i18n.t(pkey)).clicked() {
                                            ov = MaterialOverride::preset(pid);
                                        }
                                    }
                                });

                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(i18n.t("ed_mat_tint")).small());
                                    ui.color_edit_button_rgb(&mut ov.tint_rgb);
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Base R{:.2} M{:.2}",
                                            info.roughness_factor, info.metallic_factor
                                        ))
                                        .small()
                                        .color(theme::TEXT_MUTED()),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(i18n.t("ed_mat_roughness")).small());
                                    ui.add(
                                        egui::Slider::new(&mut ov.roughness_scale, 0.10..=2.20)
                                            .max_decimals(2),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(i18n.t("ed_mat_metallic")).small());
                                    ui.add(
                                        egui::Slider::new(&mut ov.metallic_add, 0.00..=1.00)
                                            .max_decimals(2),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(i18n.t("ed_mat_emissive")).small());
                                    ui.color_edit_button_rgb(&mut ov.emissive_boost);
                                });

                                if ov.is_identity() {
                                    ed.material_overrides.remove(&sel_name);
                                } else {
                                    ed.material_overrides.insert(sel_name, ov);
                                }
                            }
                        }
                    });
                }

                EditorSubTab::Lights => {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(i18n.t("ed_lights_shaders_note"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                            if ui.small_button(i18n.t("ed_sub_shaders")).clicked() {
                                ed.sub_tab = EditorSubTab::Shaders;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.strong(egui::RichText::new(i18n.t("ed_lights_heading")).color(theme::ACCENT_AMBER()));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut vp_settings.use_custom_lights, i18n.t("ed_lights_use_custom"));
                        ui.checkbox(&mut vp_settings.show_light_gizmos, i18n.t("ed_lights_gizmos"));
                    });
                    // Light keyframes (animate lights over the timeline).
                    let cur_f = ed.current_frame.round() as i32;
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary_button(&i18n.t("ed_lights_add_key"))).clicked() {
                            ed.light_keyframes.insert(cur_f, vp_settings.lights.clone());
                        }
                        if ui.button(i18n.t("ed_lights_del_key")).clicked() {
                            ed.light_keyframes.remove(&cur_f);
                        }
                        ui.label(
                            egui::RichText::new(i18n.tf("ed_lights_key_count", "count", ed.light_keyframes.len()))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_lights_ambient"));
                        ui.add(egui::Slider::new(&mut vp_settings.ambient_strength, 0.0..=1.0).max_decimals(2));
                    });

                    ui.horizontal_wrapped(|ui| {
                        if vp_settings.lights.len() < MAX_SCENE_LIGHTS {
                            if ui.add(theme::primary_button(&i18n.t("ed_lights_add_sun"))).clicked() {
                                vp_settings.use_custom_lights = true;
                                vp_settings.lights.push(SceneLight::default_sun());
                            }
                            if ui.add(theme::accent_button(&i18n.t("ed_lights_add_point"))).clicked() {
                                vp_settings.use_custom_lights = true;
                                let idx = vp_settings.lights.len() + 1;
                                vp_settings.lights.push(SceneLight::default_point(idx));
                            }
                        }
                        if ui.button(i18n.t("ed_lights_preset_studio")).clicked() {
                            vp_settings.use_custom_lights = true;
                            vp_settings.ambient_strength = 0.25;
                            vp_settings.lights = vec![
                                SceneLight::default_sun(),
                                SceneLight::default_point(1),
                            ];
                        }
                        if ui.button(i18n.t("ed_lights_preset_dusk")).clicked() {
                            vp_settings.use_custom_lights = true;
                            vp_settings.ambient_strength = 0.16;
                            let mut sun = SceneLight::default_sun();
                            sun.name = "Dusk Sun".to_string();
                            sun.color = [1.0, 0.62, 0.34];
                            sun.intensity = 1.6;
                            sun.azimuth_deg = -45.0;
                            sun.elevation_deg = 22.0;
                            let mut rim = SceneLight::default_point(1);
                            rim.name = "Cyan Rim".to_string();
                            rim.color = [0.28, 0.72, 1.0];
                            rim.intensity = 3.2;
                            rim.pos = [1.4, 2.2, -1.8];
                            vp_settings.lights = vec![sun, rim];
                        }
                    });

                    if ed.bg_kind == BackgroundKind::Env3D && ed.bg_path.is_some() {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(icons::small_button(&ui.ctx().clone(), Icon::Refresh, &i18n.t("ed_lights_from_map")))
                                .on_hover_text(i18n.t("ed_lights_from_map_tip"))
                                .clicked()
                            {
                                action = EditorAction::ResetMapLights;
                            }
                            if vp_settings.map_lights_as_custom {
                                ui.label(egui::RichText::new(i18n.t("ed_lights_map_note")).small().color(theme::TEXT_MUTED()));
                            }
                        });
                    }
                    let mut remove_idx: Option<usize> = None;
                    let mut shadow_pick: Option<usize> = None;
                    for (idx, light) in vp_settings.lights.iter_mut().enumerate() {
                        ui.add_space(4.0);
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut light.enabled, "");
                                let badge = match light.kind {
                                    LightKind::Sun => "SUN",
                                    LightKind::Point => "POINT",
                                };
                                ui.colored_label(theme::ACCENT_AMBER(), badge);
                                ui.add(egui::TextEdit::singleline(&mut light.name).desired_width(110.0));
                                ui.color_edit_button_rgb(&mut light.color);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("x").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("ed_lights_intensity"));
                                ui.add(egui::Slider::new(&mut light.intensity, 0.0..=10.0).max_decimals(2));
                            });
                            match light.kind {
                                LightKind::Sun => {
                                    ui.horizontal(|ui| {
                                        ui.label(i18n.t("ed_lights_azimuth"));
                                        ui.add(egui::Slider::new(&mut light.azimuth_deg, -180.0..=180.0).suffix("°"));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(i18n.t("ed_lights_elevation"));
                                        ui.add(egui::Slider::new(&mut light.elevation_deg, 5.0..=89.0).suffix("°"));
                                    });
                                }
                                LightKind::Point => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut light.pos[0]).prefix("X ").speed(0.08));
                                        ui.add(egui::DragValue::new(&mut light.pos[1]).prefix("Y ").speed(0.08));
                                        ui.add(egui::DragValue::new(&mut light.pos[2]).prefix("Z ").speed(0.08));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(i18n.t("ed_lights_range"));
                                        ui.add(egui::Slider::new(&mut light.range, 1.0..=40.0).max_decimals(1));
                                    });
                                    let mut cast = light.cast_shadows;
                                    if ui
                                        .checkbox(&mut cast, i18n.t("ed_lights_cast_shadows"))
                                        .on_hover_text(i18n.t("ed_lights_cast_shadows_tip"))
                                        .changed()
                                    {
                                        light.cast_shadows = cast;
                                        if cast {
                                            shadow_pick = Some(idx);
                                        }
                                    }
                                }
                            }
                        });
                    }
                    // Only one point light renders the key shadow map.
                    if let Some(keep) = shadow_pick {
                        for (i, l) in vp_settings.lights.iter_mut().enumerate() {
                            if i != keep && l.kind == LightKind::Point {
                                l.cast_shadows = false;
                            }
                        }
                    }
                    if let Some(idx) = remove_idx {
                        vp_settings.lights.remove(idx);
                    }
                }

                EditorSubTab::Environment => {
                    ui.strong(egui::RichText::new(i18n.t("ed_bg_heading")).color(theme::ACCENT_BLUE()));
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(ed.bg_kind == BackgroundKind::None, i18n.t("ed_bg_none")).clicked() {
                            ed.bg_kind = BackgroundKind::None;
                            ed.bg_path = None;
                            action = EditorAction::SetBackground(BackgroundKind::None, None);
                        }
                        if ui.button(i18n.t("ed_bg_browse_img")).clicked() {
                            if let Some(img) = rfd::FileDialog::new()
                                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                .pick_file()
                            {
                                ed.bg_kind = BackgroundKind::Image;
                                ed.bg_path = Some(img.clone());
                                action = EditorAction::SetBackground(BackgroundKind::Image, Some(img));
                            }
                        }
                        if ui.button(i18n.t("ed_bg_browse_glb")).clicked() {
                            if let Some(glb) = rfd::FileDialog::new()
                                .add_filter("3D Environment", &["glb", "gltf"])
                                .pick_file()
                            {
                                ed.bg_kind = BackgroundKind::Env3D;
                                ed.bg_path = Some(glb.clone());
                                action = EditorAction::SetBackground(BackgroundKind::Env3D, Some(glb));
                            }
                        }
                    });

                    if !local_maps.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("ed_bg_pick_map"));
                            let cur_map = ed
                                .bg_path
                                .as_ref()
                                .filter(|_| ed.bg_kind == BackgroundKind::Env3D)
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("...");
                            egui::ComboBox::from_id_salt("ed_bg_map_combo")
                                .selected_text(cur_map)
                                .show_ui(ui, |ui| {
                                    for m in local_maps {
                                        let n = m.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        if ui.selectable_label(ed.bg_path.as_ref() == Some(m), n).clicked() {
                                            ed.bg_kind = BackgroundKind::Env3D;
                                            ed.bg_path = Some(m.clone());
                                            action = EditorAction::SetBackground(BackgroundKind::Env3D, Some(m.clone()));
                                        }
                                    }
                                });
                        });
                    }

                    // Backgrounds dressed in Composition → Backgrounds (map + merged props .glb).
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_bg_saved"));
                        if saved_backgrounds.is_empty() {
                            ui.label(egui::RichText::new(i18n.t("ed_bg_saved_none")).small().color(theme::TEXT_MUTED()));
                        } else {
                            let cur = ed
                                .channels
                                .iter()
                                .find(|c| c.follow_env && !c.map_entities)
                                .map(|c| c.name.trim_start_matches("BG · ").to_string())
                                .unwrap_or_else(|| "...".into());
                            egui::ComboBox::from_id_salt("ed_bg_saved_combo")
                                .selected_text(cur)
                                .show_ui(ui, |ui| {
                                    for b in saved_backgrounds {
                                        if ui.selectable_label(false, &b.name).clicked() {
                                            action = EditorAction::ApplySavedBackground(b.clone());
                                        }
                                    }
                                });
                        }
                    })
                    .response
                    .on_hover_text(i18n.t("ed_bg_saved_tip"));

                    if ed.bg_kind == BackgroundKind::Env3D {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("ed_bg_env_pos")).small().color(theme::TEXT_MUTED()));
                            ui.add(egui::DragValue::new(&mut ed.env_pos[0]).prefix("X ").speed(0.25));
                            ui.add(egui::DragValue::new(&mut ed.env_pos[1]).prefix("Y ").speed(0.25));
                            ui.add(egui::DragValue::new(&mut ed.env_pos[2]).prefix("Z ").speed(0.25));
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("ed_bg_env_scale")).small().color(theme::TEXT_MUTED()));
                            ui.add(egui::DragValue::new(&mut ed.env_scale).prefix("S ").speed(0.02).range(0.005..=20.0));
                            ui.add(egui::DragValue::new(&mut ed.env_rot_y).prefix("Ry ").speed(1.0).range(-180.0..=180.0));
                            if ui.small_button(i18n.t("ed_reset")).clicked() {
                                ed.env_pos = [0.0, 0.0, 0.0];
                                ed.env_rot_y = 0.0;
                                ed.env_scale = 1.0;
                            }
                        });
                        ui.checkbox(&mut vp_settings.use_map_lights, i18n.t("ed_bg_map_fx"));

                        // "Place in lobby" preset: translate the dl_hideout environment so its
                        // real Lobby floor (by the Fortune Teller crystal-ball table) lands at
                        // world [0, 0, 0], and frame the camera right inside the Lobby.
                        let is_hideout = ed
                            .bg_path
                            .as_ref()
                            .map(|p| crate::viewport3d::is_hideout_map(p))
                            .unwrap_or(false);
                        if is_hideout {
                            ui.add_space(2.0);
                            if ui
                                .add(icons::accent_button(&ui.ctx().clone(), Icon::MyLocation, &i18n.t("ed_bg_place_lobby")))
                                .on_hover_text(i18n.t("ed_bg_place_lobby_hint"))
                                .clicked()
                            {
                                let origin = crate::viewport3d::hideout_lobby_env_origin(ed.env_scale, ed.env_rot_y);
                                ed.env_pos = origin;
                                action = EditorAction::PlaceInLobby(origin);
                            }
                        }
                    }
                }

                EditorSubTab::Camera => {
                    ui.strong(egui::RichText::new(i18n.t("ed_cam_heading")).color(theme::ACCENT_BLUE()));
                    ui.checkbox(&mut ed.follow_camera_timeline, i18n.t("ed_cam_follow_tl"));

                    let cur_frame = ed.current_frame.round() as i32;
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(theme::primary_button(&i18n.t("ed_cam_add_key"))).clicked() {
                            ed.camera_keyframes.insert(
                                cur_frame,
                                CameraKeyframe {
                                    pan: [vp_settings.pan_x, vp_settings.pan_y, vp_settings.pan_z],
                                    yaw: vp_settings.yaw,
                                    pitch: vp_settings.pitch,
                                    distance: vp_settings.distance,
                                    fov_deg: vp_settings.fov_deg,
                                },
                            );
                        }
                        if ui.button(i18n.t("ed_cam_del_key")).clicked() {
                            ed.camera_keyframes.remove(&cur_frame);
                        }
                        if ui.button(i18n.t("ed_cam_frame_char")).clicked() {
                            vp_settings.pan_x = 0.0;
                            vp_settings.pan_y = 0.0;
                            vp_settings.pan_z = 0.0;
                            vp_settings.yaw = 0.45;
                            vp_settings.pitch = 0.18;
                            vp_settings.distance = 3.0;
                            vp_settings.fov_deg = 42.0;
                        }
                    });

                    ui.separator();
                    ui.label(egui::RichText::new(i18n.t("ed_cam_target")).small().color(theme::TEXT_MUTED()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut vp_settings.pan_x).prefix("X ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut vp_settings.pan_y).prefix("Y ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut vp_settings.pan_z).prefix("Z ").speed(0.05));
                    });

                    ui.label(egui::RichText::new(i18n.t("ed_cam_orbit")).small().color(theme::TEXT_MUTED()));
                    let mut yaw_deg = vp_settings.yaw.to_degrees();
                    let mut pitch_deg = vp_settings.pitch.to_degrees();
                    if ui.add(egui::Slider::new(&mut yaw_deg, -180.0..=180.0).prefix("Yaw ").suffix("°")).changed() {
                        vp_settings.yaw = yaw_deg.to_radians();
                    }
                    if ui.add(egui::Slider::new(&mut pitch_deg, -75.0..=75.0).prefix("Pitch ").suffix("°")).changed() {
                        vp_settings.pitch = pitch_deg.to_radians();
                    }

                    ui.label(egui::RichText::new(i18n.t("ed_cam_dist_fov")).small().color(theme::TEXT_MUTED()));
                    ui.add(egui::Slider::new(&mut vp_settings.distance, 0.3..=100.0).prefix("Zoom ").logarithmic(true));
                    ui.add(egui::Slider::new(&mut vp_settings.fov_deg, 15.0..=105.0).prefix("FOV ").suffix("°"));

                    let world_tgt = [
                        ed.char_pos[0] + char_base_center.x * ed.char_scale.max(0.02) + vp_settings.pan_x,
                        ed.char_pos[1] + char_base_center.y * ed.char_scale.max(0.02) + vp_settings.pan_y,
                        ed.char_pos[2] + char_base_center.z * ed.char_scale.max(0.02) + vp_settings.pan_z,
                    ];
                    ui.label(
                        egui::RichText::new(format!("Target: ({:.2}, {:.2}, {:.2})", world_tgt[0], world_tgt[1], world_tgt[2]))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }

                EditorSubTab::Effects => {
                    // ── Section 1: Per-model timeline effects ──
                    draw_model_fx_panel(ui, ed, i18n, fps);
                    ui.separator();

                    // ── Section 2: Quick Presets + User & Library VFX ──
                    ui.strong(egui::RichText::new(i18n.t("pt_heading")).color(theme::ACCENT_BLUE()));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(i18n.t("pt_presets")).small().color(theme::TEXT_MUTED()));
                        for (kind, lbl) in [
                            ("sparks", "+ Sparks"),
                            ("smoke", "+ Smoke"),
                            ("embers", "+ Embers"),
                            ("mystic", "+ Mystic Aura"),
                        ] {
                            if ui.button(lbl).clicked() {
                                let mut em = ParticleEmitter::preset(kind, 1, ed.total_frames);
                                em.pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
                                vp_settings.particles.push(em);
                            }
                        }
                        if ui
                            .add(icons::small_button(&ui.ctx().clone(), Icon::Add, &i18n.t("pt_import_custom")))
                            .clicked()
                        {
                            action = EditorAction::ImportCustomVfx;
                        }
                    });

                    // User's own VFX & previously extracted Library particles
                    ui.add_space(4.0);
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(
                                egui::RichText::new(i18n.t("pt_library_heading"))
                                    .small()
                                    .color(theme::ACCENT_AMBER()),
                            );
                            ui.label(
                                egui::RichText::new(format!("({})", local_particles.len()))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                        });
                        if local_particles.is_empty() {
                            ui.label(
                                egui::RichText::new(i18n.t("pt_library_empty"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(i18n.t("search_label")).small());
                                ui.add(
                                    egui::TextEdit::singleline(&mut ed.local_vfx_search)
                                        .desired_width(190.0),
                                );
                            });
                            let lq = ed.local_vfx_search.to_lowercase();
                            egui::ScrollArea::vertical()
                                .id_salt("ed_local_vfx_scroll")
                                .max_height(110.0)
                                .show(ui, |ui| {
                                    for asset in local_particles {
                                        if !lq.is_empty() && !asset.name.to_lowercase().contains(&lq) {
                                            continue;
                                        }
                                        ui.horizontal(|ui| {
                                            let sw = Color32::from_rgb(
                                                (asset.color[0].clamp(0.0, 1.0) * 255.0) as u8,
                                                (asset.color[1].clamp(0.0, 1.0) * 255.0) as u8,
                                                (asset.color[2].clamp(0.0, 1.0) * 255.0) as u8,
                                            );
                                            let (sr, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                                            ui.painter().rect_filled(sr, 2.0, sw);
                                            let layer_tag = if asset.layers.len() > 1 {
                                                format!("{} ({}L)", asset.name, asset.layers.len())
                                            } else {
                                                asset.name.clone()
                                            };
                                            ui.label(layer_tag);
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button(i18n.t("pt_add_local")).clicked() {
                                                    let pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
                                                    vp_settings.particles.extend(asset.to_emitters(pos, ed.total_frames.max(60)));
                                                }
                                            });
                                        });
                                    }
                                });
                        }
                    });

                    // ── Section 3: Game VFX directly from Deadlock VPK ──
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, theme::accent_button(&i18n.t("pt_load_vpk"))).clicked() {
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

                    if !vpk_particles.is_empty() {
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
                            ui.label(i18n.t("vpk_search"));
                            ui.add(egui::TextEdit::singleline(&mut ed.particle_search).desired_width(195.0));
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
                            .max_height(125.0)
                            .show(ui, |ui| {
                                let mut shown = 0usize;
                                for entry in vpk_particles {
                                    if !matches_vfx_category(entry, vfx_cat) {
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
                    }

                    let mut rm_p: Option<usize> = None;
                    let mut dup_p: Option<usize> = None;
                    let ctx = ui.ctx().clone();
                    for (idx, pt) in vp_settings.particles.iter_mut().enumerate() {
                        ui.add_space(4.0);
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut pt.enabled, "");
                                ui.colored_label(
                                    theme::ACCENT_AMBER(),
                                    if pt.vpk_path.is_some() { "VPK" } else { "FX" },
                                );
                                ui.add(egui::TextEdit::singleline(&mut pt.name).desired_width(120.0));
                                ui.color_edit_button_rgb(&mut pt.color);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("x").clicked() {
                                        rm_p = Some(idx);
                                    }
                                    if ui
                                        .add(icons::icon_button(&ctx, Icon::ContentCopy, 13.0, theme::TEXT_MUTED()))
                                        .on_hover_text(i18n.t("ed_duplicate_clip"))
                                        .clicked()
                                    {
                                        dup_p = Some(idx);
                                    }
                                    if ui
                                        .add(icons::icon_button(&ctx, Icon::MyLocation, 13.0, theme::ACCENT_BLUE()))
                                        .on_hover_text(i18n.t("pt_move_to_model"))
                                        .clicked()
                                    {
                                        pt.pos = [ed.char_pos[0], ed.char_pos[1] + 1.0, ed.char_pos[2]];
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_pos"));
                                ui.add(egui::DragValue::new(&mut pt.pos[0]).prefix("X ").speed(0.06));
                                ui.add(egui::DragValue::new(&mut pt.pos[1]).prefix("Y ").speed(0.06));
                                ui.add(egui::DragValue::new(&mut pt.pos[2]).prefix("Z ").speed(0.06));
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_scale"));
                                ui.add(egui::Slider::new(&mut pt.scale, 0.03..=1.2).max_decimals(2));
                                ui.label(i18n.t("pt_count"));
                                ui.add(egui::DragValue::new(&mut pt.count).range(4..=400));
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_speed"));
                                ui.add(egui::DragValue::new(&mut pt.speed).range(0.0..=10.0).speed(0.08));
                                ui.label(i18n.t("pt_gravity"));
                                ui.add(egui::DragValue::new(&mut pt.gravity).range(-6.0..=6.0).speed(0.08));
                                ui.checkbox(&mut pt.additive, i18n.t("pt_additive"));
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_frames"));
                                ui.add(egui::DragValue::new(&mut pt.start_frame).prefix("In ").range(1..=4999));
                                ui.add(egui::DragValue::new(&mut pt.end_frame).prefix("Out ").range(2..=5000));
                            });
                        });
                    }
                    if let Some(idx) = rm_p {
                        vp_settings.particles.remove(idx);
                    } else if let Some(idx) = dup_p {
                        if let Some(cloned) = vp_settings.particles.get(idx).cloned() {
                            vp_settings.particles.push(cloned);
                        }
                    }
                }
            });

        ui.separator();
        if selected_scene.is_some() {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, theme::accent_button(&i18n.t("ed_btn_bake_open")))
                    .clicked()
                {
                    action = EditorAction::BakeAndOpenBlender;
                }
                if ui
                    .add_enabled(!busy, theme::primary_button(&i18n.t("ed_btn_bake_render")))
                    .clicked()
                {
                    action = EditorAction::BakeAndRenderMp4;
                }
            });
        } else {
            ui.colored_label(theme::ACCENT_AMBER(), i18n.t("ed_no_scene"));
        }
    });

    action
}

pub(super) fn matches_vfx_category(entry: &str, cat: VfxCategoryFilter) -> bool {
    if cat == VfxCategoryFilter::All {
        return true;
    }
    let lo = entry.to_lowercase();
    match cat {
        VfxCategoryFilter::All => true,
        VfxCategoryFilter::Abilities => lo.contains("abilities/") || lo.contains("heroes"),
        VfxCategoryFilter::Weapons => lo.contains("weapon") || lo.contains("bullet") || lo.contains("impact") || lo.contains("muzzle"),
        VfxCategoryFilter::Ambient => lo.contains("ambient") || lo.contains("environment") || lo.contains("map") || lo.contains("fire") || lo.contains("smoke"),
        VfxCategoryFilter::Ui => lo.contains("status") || lo.contains("ui") || lo.contains("hud") || lo.contains("item"),
    }
}

pub(super) fn matches_anim_category(name: &str, cat: AnimCategoryFilter) -> bool {
    if cat == AnimCategoryFilter::All {
        return true;
    }
    let is_custom = name.starts_with("custom/");
    if cat == AnimCategoryFilter::Custom {
        return is_custom;
    }
    let lo = name.to_lowercase();
    let is_idle_ui = lo.contains("idle")
        || lo.contains("ui_")
        || lo.contains("emote")
        || lo.contains("select")
        || lo.contains("lobby")
        || lo.contains("shop")
        || lo.contains("stand")
        || lo.contains("pose");
    let is_move = lo.contains("run")
        || lo.contains("walk")
        || lo.contains("sprint")
        || lo.contains("dash")
        || lo.contains("jump")
        || lo.contains("fall")
        || lo.contains("land")
        || lo.contains("crouch")
        || lo.contains("slide")
        || lo.contains("zipline")
        || lo.contains("mantle")
        || lo.contains("air")
        || lo.contains("move");
    let is_combat = lo.contains("fire")
        || lo.contains("shoot")
        || lo.contains("attack")
        || lo.contains("melee")
        || lo.contains("punch")
        || lo.contains("reload")
        || lo.contains("aim")
        || lo.contains("parry")
        || lo.contains("hit")
        || lo.contains("gun")
        || lo.contains("weapon");
    let is_ability = lo.contains("cast")
        || lo.contains("ability")
        || lo.contains("ult")
        || lo.contains("skill")
        || lo.contains("channel")
        || lo.contains("throw")
        || lo.contains("summon")
        || lo.contains("magic")
        || lo.contains("spell")
        || lo.contains("death")
        || lo.contains("die")
        || lo.contains("stun")
        || lo.contains("sleep")
        || lo.contains("knock");
    match cat {
        AnimCategoryFilter::All => true,
        AnimCategoryFilter::Custom => is_custom,
        AnimCategoryFilter::IdleUi => is_idle_ui,
        AnimCategoryFilter::Move => is_move,
        AnimCategoryFilter::Combat => is_combat,
        AnimCategoryFilter::Ability => is_ability,
        AnimCategoryFilter::Other => !is_custom && !is_idle_ui && !is_move && !is_combat && !is_ability,
    }
}

/// Editor → Effects: color effects for ONE model (or the environment), stored as
/// clips on that lane of the timeline with optional value keyframes.
fn draw_model_fx_panel(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, fps: u32) {
    use super::effects::FxKind;
    let ctx = ui.ctx().clone();
    ui.strong(egui::RichText::new(i18n.t("mfx_heading")).color(theme::ACCENT_BLUE()));
    ui.label(egui::RichText::new(i18n.t("mfx_hint")).small().color(theme::TEXT_MUTED()));

    // Target: active model or the environment.
    ui.horizontal(|ui| {
        ui.label(i18n.t("mfx_target"));
        let model_name = ed
            .channels
            .get(ed.active_channel)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "—".into());
        if ui.selectable_label(!ed.fx_target_env, model_name).clicked() {
            ed.fx_target_env = false;
            ed.selected_fx = None;
        }
        if ui.selectable_label(ed.fx_target_env, i18n.t("ed_track_environment")).clicked() {
            ed.fx_target_env = true;
            ed.selected_fx = None;
        }
    });
    let Some(target) = ed.current_fx_target() else {
        return;
    };

    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(i18n.t("mfx_add")).small().color(theme::TEXT_MUTED()));
        for k in FxKind::ALL {
            if ui.add(icons::small_button(&ctx, Icon::Add, &i18n.t(k.i18n_key()))).clicked() {
                ed.add_fx_clip(target, k, fps);
            }
        }
    });

    // Clip list for the target.
    let clips: Vec<(u64, String, bool)> = ed
        .fx_clips(target)
        .iter()
        .map(|c| (c.id, format!("{}  {}–{}", i18n.t(c.kind.i18n_key()), c.start_frame, c.end_frame), c.enabled))
        .collect();
    if clips.is_empty() {
        ui.label(egui::RichText::new(i18n.t("mfx_none")).small().color(theme::TEXT_MUTED()));
    }
    for (id, label, enabled) in clips {
        let sel = ed.selected_fx.map(|s| s.clip_id == id && s.target == target).unwrap_or(false);
        let txt = if enabled { egui::RichText::new(label) } else { egui::RichText::new(label).strikethrough() };
        if ui.selectable_label(sel, txt).clicked() {
            ed.selected_fx = Some(super::effects::FxSel { target, clip_id: id });
        }
    }

    // Inspector for the selected clip.
    let frame = ed.current_frame.round() as i32;
    let sel_on_target = ed.selected_fx.map(|s| s.target == target).unwrap_or(false);
    let mut delete = false;
    if sel_on_target {
        if let Some(c) = ed.selected_fx_clip_mut() {
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(i18n.t(c.kind.i18n_key()));
                    ui.checkbox(&mut c.enabled, i18n.t("mfx_enabled"));
                });
                ui.horizontal(|ui| {
                    ui.label(i18n.t("mfx_range"));
                    let end = c.end_frame;
                    ui.add(egui::DragValue::new(&mut c.start_frame).range(1..=(end - 1).max(1)));
                    let start = c.start_frame;
                    ui.add(egui::DragValue::new(&mut c.end_frame).range((start + 1)..=5000));
                });
                let range = c.kind.range();
                let mut v = c.value_at(frame as f32);
                let keyed = !c.keys.is_empty();
                let label = if keyed {
                    format!("{} @{}", i18n.t("mfx_value"), frame)
                } else {
                    i18n.t("mfx_value")
                };
                ui.horizontal(|ui| {
                    ui.label(label);
                    if ui.add(egui::Slider::new(&mut v, range)).changed() {
                        c.set_value_at(frame, v);
                    }
                    if ui.small_button(i18n.t("mfx_reset_value")).clicked() {
                        c.set_value_at(frame, c.kind.neutral());
                    }
                });
                if c.kind == FxKind::Tint {
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("mfx_tint_color"));
                        ui.color_edit_button_rgb(&mut c.color);
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add(icons::small_button(&ui.ctx().clone(), Icon::Key, &i18n.t("mfx_key_here"))).clicked() {
                        c.keys.insert(frame, v);
                    }
                    let has_key = c.keys.contains_key(&frame);
                    if ui.add_enabled(has_key, egui::Button::new(i18n.t("mfx_key_delete")).small()).clicked() {
                        c.keys.remove(&frame);
                        if c.keys.is_empty() {
                            c.value = v;
                        }
                    }
                    if keyed && ui.small_button(i18n.t("mfx_keys_clear")).clicked() {
                        c.value = v;
                        c.keys.clear();
                    }
                    if ui.add(icons::small_button(&ui.ctx().clone(), Icon::Delete, &i18n.t("mfx_delete"))).clicked() {
                        delete = true;
                    }
                });
                if keyed {
                    let keys: Vec<String> = c.keys.iter().map(|(f, v)| format!("{f}: {v:.2}")).collect();
                    ui.label(egui::RichText::new(keys.join("  ·  ")).small().color(theme::TEXT_MUTED()));
                }
            });
        }
    }
    if delete {
        ed.delete_selected_fx();
    }
    ui.label(egui::RichText::new(i18n.t("mfx_video_moved")).small().color(theme::ACCENT_AMBER()));
}

/// Movement keyframes for the active model (position / rotation / scale).
fn draw_transform_key_controls(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    use super::transform_keys::KeyEase;
    let ctx = ui.ctx().clone();
    let frame = ed.current_frame.round() as i32;
    let follow_env = ed.channels.get(ed.active_channel).map(|c| c.follow_env).unwrap_or(false);
    if follow_env {
        return;
    }
    theme::card_frame().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(egui::RichText::new(i18n.t("ed_xform_heading")).color(theme::ACCENT_BLUE()));
            let n = ed.active_transform_key_count();
            if n > 0 {
                ui.label(egui::RichText::new(format!("({n})")).small().color(theme::TEXT_MUTED()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let has_key = ed.active_has_transform_key_at(frame);
            let lbl = if has_key { i18n.t("ed_xform_update_btn") } else { i18n.t("ed_xform_key_btn") };
            if ui
                .add(icons::accent_button(&ctx, Icon::Key, &format!("{lbl} @{frame}")))
                .on_hover_text(i18n.t("ed_xform_key_tip"))
                .clicked()
            {
                ed.key_active_transform();
            }
            if ui
                .add_enabled(has_key, icons::small_button(&ctx, Icon::Delete, &i18n.t("ed_xform_del_btn")))
                .clicked()
            {
                ed.selected_key = Some(SelectedEditorKey::Transform(frame));
                ed.delete_selected_key();
            }
            ui.checkbox(&mut ed.auto_key_transform, i18n.t("ed_xform_autokey"))
                .on_hover_text(i18n.t("ed_xform_autokey_tip"));
        });
        if let Some(ease) = ed.active_key_ease(frame) {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t("ed_xform_ease")).small());
                for (e, key) in [
                    (KeyEase::Linear, "ed_xform_ease_linear"),
                    (KeyEase::Smooth, "ed_xform_ease_smooth"),
                    (KeyEase::Hold, "ed_xform_ease_hold"),
                ] {
                    if ui.selectable_label(ease == e, i18n.t(key)).clicked() {
                        ed.set_active_key_ease(frame, e);
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let frames = ed.channel_transform_frames(ed.active_channel);
            let prev = frames.iter().rev().find(|&&f| f < frame).copied();
            let next = frames.iter().find(|&&f| f > frame).copied();
            if ui.add_enabled(prev.is_some(), egui::Button::new("◀ ◆").small()).on_hover_text(i18n.t("ed_xform_prev")).clicked() {
                if let Some(f) = prev {
                    ed.current_frame = f as f32;
                    ed.playing = false;
                }
            }
            if ui.add_enabled(next.is_some(), egui::Button::new("◆ ▶").small()).on_hover_text(i18n.t("ed_xform_next")).clicked() {
                if let Some(f) = next {
                    ed.current_frame = f as f32;
                    ed.playing = false;
                }
            }
            if !frames.is_empty() && ui.small_button(i18n.t("ed_xform_clear")).clicked() {
                ed.clear_active_transform_keys();
            }
        });
        if ed.active_transform_unkeyed_change() && !ed.auto_key_transform {
            ui.label(egui::RichText::new(i18n.t("ed_xform_unkeyed")).small().color(theme::ACCENT_AMBER()));
        } else {
            ui.label(egui::RichText::new(i18n.t("ed_xform_hint")).small().color(theme::TEXT_MUTED()));
        }
    });
}

