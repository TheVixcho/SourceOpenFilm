//! Editor → Lights: lighting settings and keys, a compact list of scene lights
//! and an inspector for the selected light only.

use super::*;
use crate::ui_kit::{Btn, Section};

/// Index of the light shown in the inspector (UI-only state, kept in egui memory).
fn selected_light_id() -> egui::Id {
    egui::Id::new("ed_lights_selected")
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    char_base_center: glam::Vec3,
    action: &mut EditorAction,
) {
    lighting_section(ui, ed, vp, i18n, char_base_center, action);
    let sel = light_list_section(ui, vp, i18n);
    if let Some(idx) = sel {
        light_inspector(ui, vp, i18n, idx);
    }
}

fn lighting_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    char_base_center: glam::Vec3,
    action: &mut EditorAction,
) {
    let mut open_shaders = false;
    Section::new("ed_lights_settings", &i18n.t("pnl_lighting"))
        .icon(Icon::LightMode)
        .show_with_actions(
            ui,
            |ui| {
                let tip = format!("{} {}", i18n.t("ed_lights_shaders_note"), i18n.t("ed_sub_shaders"));
                if ui_kit::icon_button_sm(ui, Icon::Palette, &tip).clicked() {
                    open_shaders = true;
                }
            },
            |ui| {
                ui_kit::prop_toggle(ui, &i18n.t("pnl_lights_custom"), &mut vp.use_custom_lights);
                ui_kit::prop_toggle(ui, &i18n.t("pnl_lights_gizmos"), &mut vp.show_light_gizmos);
                slider_row(
                    ui,
                    &i18n.t("ed_lights_ambient"),
                    egui::Slider::new(&mut vp.ambient_strength, 0.0..=1.0).max_decimals(2),
                );
                ui_kit::prop_combo(ui, "ed_lights_preset", &i18n.t("pnl_preset"), i18n.t("pnl_preset_choose"), |ui| {
                    if ui.selectable_label(false, i18n.t("ed_lights_preset_studio")).clicked() {
                        apply_studio_preset(vp);
                    }
                    if ui.selectable_label(false, i18n.t("ed_lights_preset_dusk")).clicked() {
                        apply_dusk_preset(vp, i18n);
                    }
                });

                // Light keyframes (animate lights over the timeline).
                let cur_f = ed.current_frame.round() as i32;
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    if ui.add(sm(Btn::accent(i18n.t("pnl_lights_key")).icon(Icon::Key))).clicked() {
                        ed.light_keyframes.insert(cur_f, vp.lights.clone());
                    }
                    let has_key = ed.light_keyframes.contains_key(&cur_f);
                    let del = sm(Btn::ghost(i18n.t("pnl_delete_key")).icon(Icon::Delete));
                    if ui.add_enabled(has_key, del).clicked() {
                        ed.light_keyframes.remove(&cur_f);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui_kit::badge(
                            ui,
                            &i18n.tf("ed_lights_key_count", "count", ed.light_keyframes.len()),
                            ui_kit::Tone::Neutral,
                        );
                    });
                });

                ui.add_space(space::XS);
                let b = Btn::secondary(i18n.t("ed_lights_to_camera"))
                    .icon(Icon::PhotoCamera)
                    .fill_width()
                    .tooltip(i18n.t("ed_lights_to_camera_tip"));
                if ui.add(b).clicked() {
                    light_from_camera(vp, char_base_center);
                }
                if ed.bg_kind == BackgroundKind::Env3D && ed.bg_path.is_some() {
                    let b = Btn::ghost(i18n.t("ed_lights_from_map"))
                        .icon(Icon::Refresh)
                        .fill_width()
                        .tooltip(i18n.t("ed_lights_from_map_tip"));
                    if ui.add(b).clicked() {
                        *action = EditorAction::ResetMapLights;
                    }
                    if vp.map_lights_as_custom {
                        ui_kit::hint(ui, i18n.t("ed_lights_map_note"));
                    }
                }
            },
        );
    if open_shaders {
        ed.sub_tab = EditorSubTab::Shaders;
    }
}

fn apply_studio_preset(vp: &mut ViewportSettings) {
    vp.use_custom_lights = true;
    vp.ambient_strength = 0.25;
    vp.lights = vec![SceneLight::default_sun(), SceneLight::default_point(1)];
}

fn apply_dusk_preset(vp: &mut ViewportSettings, i18n: &I18n) {
    vp.use_custom_lights = true;
    vp.ambient_strength = 0.16;
    let mut sun = SceneLight::default_sun();
    sun.name = i18n.t("pnl_light_dusk_sun");
    sun.color = [1.0, 0.62, 0.34];
    sun.intensity = 1.6;
    sun.azimuth_deg = -45.0;
    sun.elevation_deg = 22.0;
    let mut rim = SceneLight::default_point(1);
    rim.name = i18n.t("pnl_light_cyan_rim");
    rim.color = [0.28, 0.72, 1.0];
    rim.intensity = 3.2;
    rim.pos = [1.4, 2.2, -1.8];
    vp.lights = vec![sun, rim];
}

/// Replace the whole rig with one strong lamp placed just in front of the
/// camera (off to the right), so the user can "carry" a light by moving the
/// camera. Eye is derived the same way the renderer builds the view matrix.
fn light_from_camera(vp: &mut ViewportSettings, char_base_center: glam::Vec3) {
    vp.use_custom_lights = true;
    vp.lights.clear();
    let target = char_base_center + glam::Vec3::new(vp.pan_x, vp.pan_y, vp.pan_z);
    let cam_offset = glam::Vec3::new(
        vp.distance * vp.pitch.cos() * vp.yaw.sin(),
        vp.distance * vp.pitch.sin(),
        vp.distance * vp.pitch.cos() * vp.yaw.cos(),
    );
    let eye = target + cam_offset;
    let forward = (target - eye).normalize_or_zero();
    let right = glam::Vec3::new(vp.yaw.cos(), 0.0, -vp.yaw.sin());
    let up = right.cross(forward).normalize_or_zero();
    // A little in front of the eye, pushed to the side and up.
    let pos = eye + forward * (vp.distance * 0.25) + right * (vp.distance * 0.35) + up * (vp.distance * 0.20);
    let mut light = SceneLight::default_point(1);
    light.pos = [pos.x, pos.y, pos.z];
    light.intensity = 6.0;
    light.range = (vp.distance * 2.0).clamp(8.0, 40.0);
    light.color = [1.0, 0.97, 0.92];
    vp.lights.push(light);
}

fn kind_icon(kind: LightKind) -> Icon {
    match kind {
        LightKind::Sun => Icon::LightMode,
        LightKind::Point => Icon::Lightbulb,
    }
}

/// Compact light list. Returns the index of the light to inspect.
fn light_list_section(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n) -> Option<usize> {
    let mut sel: usize = ui.data(|d| d.get_temp(selected_light_id())).unwrap_or(0);
    let can_add = vp.lights.len() < MAX_SCENE_LIGHTS;
    let (mut add_sun, mut add_point) = (false, false);
    let mut remove: Option<usize> = None;
    Section::new("ed_lights_list", &i18n.t("pnl_lights"))
        .icon(Icon::Lightbulb)
        .subtitle(vp.lights.len().to_string())
        .show_with_actions(
            ui,
            |ui| {
                if !can_add {
                    return;
                }
                if ui_kit::icon_button_sm(ui, Icon::Lightbulb, &i18n.t("pnl_lights_add_point")).clicked() {
                    add_point = true;
                }
                if ui_kit::icon_button_sm(ui, Icon::LightMode, &i18n.t("pnl_lights_add_sun")).clicked() {
                    add_sun = true;
                }
            },
            |ui| {
                if vp.lights.is_empty() {
                    ui_kit::empty_state(ui, Icon::Lightbulb, &i18n.t("pnl_lights_empty"), &i18n.t("pnl_lights_empty_body"));
                    return;
                }
                for (idx, light) in vp.lights.iter_mut().enumerate() {
                    let is_sel = idx == sel;
                    let tip = match light.kind {
                        LightKind::Sun => i18n.t("ed_light_type_sun"),
                        LightKind::Point => i18n.t("ed_light_type_point"),
                    };
                    let r = ui_kit::list_row(ui, ("ed_light_row", idx), is_sel, |ui, hovered| {
                        ui.add(icons::image(ui.ctx(), kind_icon(light.kind), size::ICON, rgb_color(light.color)))
                            .on_hover_text(tip);
                        row_text(ui, &light.name, None, is_sel, !light.enabled, row_actions_w(2));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let icon = if light.enabled { Icon::Visibility } else { Icon::VisibilityOff };
                            if ui_kit::icon_toggle_sm(ui, icon, !light.enabled, &i18n.t("pnl_light_toggle")).clicked() {
                                light.enabled = !light.enabled;
                            }
                            if hovered && ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("pnl_light_delete")).clicked() {
                                remove = Some(idx);
                            }
                        });
                    });
                    if r.clicked() {
                        sel = idx;
                    }
                }
            },
        );
    if add_sun {
        vp.use_custom_lights = true;
        vp.lights.push(SceneLight::default_sun());
        sel = vp.lights.len() - 1;
    }
    if add_point {
        vp.use_custom_lights = true;
        let idx = vp.lights.len() + 1;
        vp.lights.push(SceneLight::default_point(idx));
        sel = vp.lights.len() - 1;
    }
    if let Some(idx) = remove {
        vp.lights.remove(idx);
        if sel > idx {
            sel -= 1;
        }
    }
    if sel >= vp.lights.len() {
        sel = vp.lights.len().saturating_sub(1);
    }
    ui.data_mut(|d| d.insert_temp(selected_light_id(), sel));
    (sel < vp.lights.len()).then_some(sel)
}

fn light_inspector(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n, idx: usize) {
    let mut shadow_pick = false;
    let mut remove = false;
    let title = vp.lights[idx].name.clone();
    let kind = vp.lights[idx].kind;
    Section::new("ed_light_inspector", &title)
        .icon(kind_icon(kind))
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("pnl_light_delete")).clicked() {
                    remove = true;
                }
            },
            |ui| {
                let light = &mut vp.lights[idx];
                ui_kit::prop_toggle(ui, &i18n.t("pnl_light_enabled"), &mut light.enabled);
                ui_kit::property_row(ui, &i18n.t("pnl_name"), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut light.name).desired_width(f32::INFINITY));
                });
                ui_kit::prop_color(ui, &i18n.t("pnl_color"), &mut light.color);
                slider_row(
                    ui,
                    &i18n.t("ed_lights_intensity"),
                    egui::Slider::new(&mut light.intensity, 0.0..=10.0).max_decimals(2),
                );
                match light.kind {
                    LightKind::Sun => {
                        let s = egui::Slider::new(&mut light.azimuth_deg, -180.0..=180.0).suffix("°");
                        slider_row(ui, &i18n.t("ed_lights_azimuth"), s);
                        let s = egui::Slider::new(&mut light.elevation_deg, 5.0..=89.0).suffix("°");
                        slider_row(ui, &i18n.t("ed_lights_elevation"), s);
                    }
                    LightKind::Point => {
                        let s = egui::Slider::new(&mut light.range, 1.0..=40.0).max_decimals(1);
                        slider_row(ui, &i18n.t("ed_lights_range"), s);
                        let mut cast = light.cast_shadows;
                        if ui_kit::prop_toggle(ui, &i18n.t("ed_lights_cast_shadows"), &mut cast)
                            .on_hover_text(i18n.t("ed_lights_cast_shadows_tip"))
                            .changed()
                        {
                            light.cast_shadows = cast;
                            shadow_pick = cast;
                        }
                        ui_kit::hint(ui, i18n.t("ed_lights_drag_hint"));
                    }
                }
            },
        );
    // Only one point light renders the key shadow map.
    if shadow_pick {
        for (i, l) in vp.lights.iter_mut().enumerate() {
            if i != idx && l.kind == LightKind::Point {
                l.cast_shadows = false;
            }
        }
    }
    if remove {
        vp.lights.remove(idx);
        let sel = idx.min(vp.lights.len().saturating_sub(1));
        ui.data_mut(|d| d.insert_temp(selected_light_id(), sel));
    }
}
