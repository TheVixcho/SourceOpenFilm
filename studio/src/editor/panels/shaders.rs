//! Editor → Shaders: render mode + Deadlock illustrated look (basic / advanced)
//! and per-material overrides of the active model.

use super::*;
use crate::ui_kit::{Btn, Section};

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    materials: &[SceneMaterialInfo],
) {
    look_basic_section(ui, vp, i18n);
    look_advanced_section(ui, vp, i18n);
    materials_section(ui, ed, i18n, materials);
}

/// Applies a Deadlock look preset (switches to the Deadlock render mode).
fn look_preset_combo(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n) {
    ui_kit::prop_combo(ui, "ed_dl_preset", &i18n.t("pnl_preset"), i18n.t("pnl_preset_choose"), |ui| {
        for (pid, pkey) in [
            ("classic", "dl_preset_classic"),
            ("hideout_warm", "dl_preset_hideout"),
            ("noir_comic", "dl_preset_noir"),
        ] {
            if ui.selectable_label(false, i18n.t(pkey)).clicked() {
                vp.render_mode = RenderMode::Deadlock;
                vp.deadlock_style = DeadlockStyle::preset(pid);
            }
        }
    });
}

fn look_basic_section(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n) {
    let is_dl = vp.render_mode == RenderMode::Deadlock;
    let mut use_dl = false;
    Section::new("ed_shader_basic", &i18n.t("pnl_shader_basic"))
        .icon(Icon::Palette)
        .show_with_actions(
            ui,
            |ui| {
                if is_dl {
                    ui_kit::badge(ui, &i18n.t("dl_style_active"), ui_kit::Tone::Success)
                        .on_hover_text(i18n.t("dl_style_heading"));
                } else if ui
                    .add(sm(Btn::secondary(i18n.t("dl_style_enable"))).tooltip(i18n.t("dl_style_heading")))
                    .clicked()
                {
                    use_dl = true;
                }
            },
            |ui| {
                ui_kit::property_row(ui, &i18n.t("pnl_shader"), |ui| {
                    crate::render_mode_ui::render_mode_menu(
                        ui,
                        "editor_shaders_tab",
                        &mut vp.render_mode,
                        RenderMode::ALL,
                        i18n,
                    );
                });
                if vp.render_mode == RenderMode::Stylized {
                    crate::render_mode_ui::stylized_style_bar(ui, &mut vp.stylized_style, i18n);
                }
                look_preset_combo(ui, vp, i18n);
                let st = &mut vp.deadlock_style;
                ui_kit::prop_color(ui, &i18n.t("pnl_dl_shadow_tint"), &mut st.shadow_tint);
                slider_row(
                    ui,
                    &i18n.t("pnl_dl_ramp"),
                    egui::Slider::new(&mut st.ramp_softness, 0.05..=0.90).max_decimals(2),
                );
                slider_row(
                    ui,
                    &i18n.t("pnl_dl_rim"),
                    egui::Slider::new(&mut st.rim_intensity, 0.0..=2.0).max_decimals(2),
                );
            },
        );
    if use_dl {
        vp.render_mode = RenderMode::Deadlock;
    }
}

fn look_advanced_section(ui: &mut egui::Ui, vp: &mut ViewportSettings, i18n: &I18n) {
    Section::new("ed_shader_advanced", &i18n.t("pnl_shader_advanced"))
        .icon(Icon::Tune)
        .default_open(false)
        .show(ui, |ui| {
            let st = &mut vp.deadlock_style;
            slider_row(
                ui,
                &i18n.t("pnl_dl_spec"),
                egui::Slider::new(&mut st.spec_cutoff, 0.05..=0.95).max_decimals(2),
            );
            slider_row(
                ui,
                &i18n.t("pnl_dl_outline"),
                egui::Slider::new(&mut st.outline_strength, 0.0..=1.0).max_decimals(2),
            );
            slider_row(
                ui,
                &i18n.t("pnl_dl_bloom"),
                egui::Slider::new(&mut st.bloom_strength, 0.0..=0.80).max_decimals(2),
            );
            crate::render_mode_ui::deadlock_graphics_controls(ui, st, i18n);
        });
}

fn materials_section(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, materials: &[SceneMaterialInfo]) {
    let mut reset_all = false;
    let has_overrides = !ed.material_overrides.is_empty();
    let title = i18n.t("ed_materials_heading");
    let mut section = Section::new("ed_shader_materials", &title).icon(Icon::Texture);
    if !materials.is_empty() {
        section = section.subtitle(materials.len().to_string());
    }
    section.show_with_actions(
        ui,
        |ui| {
            if has_overrides && ui.add(sm(Btn::ghost(i18n.t("ed_mat_reset_all")))).clicked() {
                reset_all = true;
            }
        },
        |ui| {
            if materials.is_empty() {
                ui_kit::hint(ui, i18n.t("ed_mat_empty"));
                return;
            }
            ui_kit::search_field(ui, &mut ed.material_search, &i18n.t("pnl_mat_search"));
            ui.add_space(space::XS);
            let mq = ed.material_search.to_lowercase();
            let filtered: Vec<&SceneMaterialInfo> = materials
                .iter()
                .filter(|m| mq.is_empty() || m.mat_name.to_lowercase().contains(&mq))
                .collect();
            if ed.selected_material.is_none() {
                if let Some(first) = filtered.first() {
                    ed.selected_material = Some(first.mat_name.clone());
                }
            }
            egui::ScrollArea::vertical()
                .id_salt("ed_materials_list")
                .max_height(size::THUMB + size::CONTROL)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for mat in &filtered {
                        material_row(ui, ed, i18n, mat);
                    }
                });
        },
    );
    if reset_all {
        ed.material_overrides.clear();
    }
    if let Some(sel) = ed.selected_material.clone() {
        if let Some(info) = materials.iter().find(|m| m.mat_name == sel) {
            material_inspector(ui, ed, i18n, info);
        }
    }
}

fn material_row(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, mat: &SceneMaterialInfo) {
    let is_mod = ed.material_overrides.contains_key(&mat.mat_name);
    let is_sel = ed.selected_material.as_deref() == Some(mat.mat_name.as_str());
    let mut tags = vec![i18n.tf("pnl_mat_parts", "count", mat.part_count)];
    if mat.has_orm {
        tags.push(i18n.t("pnl_mat_orm"));
    }
    if mat.has_emissive {
        tags.push(i18n.t("pnl_mat_emissive_tag"));
    }
    let meta = tags.join(" · ");
    let r = ui_kit::list_row_h(ui, ("ed_mat_row", &mat.mat_name), is_sel, size::CONTROL_SM, |ui, _| {
        row_text(ui, &mat.mat_name, Some(&meta), is_sel, false, row_actions_w(1));
        if is_mod {
            ui_kit::status_dot(ui, ui_kit::Tone::Success).on_hover_text(i18n.t("pnl_mat_modified"));
        }
    });
    if r.clicked() {
        ed.selected_material = Some(mat.mat_name.clone());
    }
}

fn material_inspector(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, info: &SceneMaterialInfo) {
    let name = info.mat_name.clone();
    let overridden = ed.material_overrides.contains_key(&name);
    let mut ov = ed.material_overrides.get(&name).copied().unwrap_or_default();
    let mut reset = false;
    let base = i18n
        .t("pnl_mat_base")
        .replace("{r}", &format!("{:.2}", info.roughness_factor))
        .replace("{m}", &format!("{:.2}", info.metallic_factor));
    Section::new("ed_mat_inspector", &name)
        .icon(Icon::Brush)
        .subtitle(base)
        .show_with_actions(
            ui,
            |ui| {
                if overridden && ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("ed_reset")).clicked() {
                    reset = true;
                }
            },
            |ui| {
                ui_kit::prop_combo(ui, "ed_mat_preset", &i18n.t("pnl_preset"), i18n.t("pnl_preset_choose"), |ui| {
                    for (pid, pkey) in [
                        ("original", "ed_mat_preset_original"),
                        ("matte_cloth", "ed_mat_preset_cloth"),
                        ("polished_metal", "ed_mat_preset_metal"),
                        ("wet_leather", "ed_mat_preset_leather"),
                        ("neon_glow", "ed_mat_preset_neon"),
                    ] {
                        if ui.selectable_label(false, i18n.t(pkey)).clicked() {
                            ov = MaterialOverride::preset(pid);
                        }
                    }
                });
                ui_kit::prop_color(ui, &i18n.t("pnl_mat_tint"), &mut ov.tint_rgb);
                slider_row(
                    ui,
                    &i18n.t("pnl_mat_roughness"),
                    egui::Slider::new(&mut ov.roughness_scale, 0.10..=2.20).max_decimals(2),
                );
                slider_row(
                    ui,
                    &i18n.t("pnl_mat_metallic"),
                    egui::Slider::new(&mut ov.metallic_add, 0.00..=1.00).max_decimals(2),
                );
                ui_kit::prop_color(ui, &i18n.t("pnl_mat_emissive"), &mut ov.emissive_boost);
            },
        );
    if reset {
        ed.material_overrides.remove(&name);
    } else if ov.is_identity() {
        ed.material_overrides.remove(&name);
    } else {
        ed.material_overrides.insert(name, ov);
    }
}
