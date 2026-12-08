//! Editor → Effects (first half): colour effects for ONE model (or the
//! environment), stored as clips on that lane of the timeline with optional
//! value keyframes. The scene VFX manager follows (`vfx_panel`).

use super::*;
use crate::editor::effects::{FxKind, FxSel};
use crate::ui_kit::{Btn, Section, Tab, Variant};

pub(super) fn draw(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, fps: u32) {
    let mut add: Option<FxKind> = None;
    let target = ed.current_fx_target();
    Section::new("ed_model_fx", &i18n.t("mfx_heading"))
        .icon(Icon::Tune)
        .show_with_actions(
            ui,
            |ui| {
                if target.is_some() {
                    add = add_fx_menu(ui, i18n);
                }
            },
            |ui| {
                ui_kit::hint(ui, i18n.t("mfx_hint"));
                ui.add_space(space::XS);
                target_switch(ui, ed, i18n);
                let Some(target) = ed.current_fx_target() else {
                    return;
                };
                clip_list(ui, ed, i18n, target);
            },
        );
    if let (Some(k), Some(target)) = (add, target) {
        ed.add_fx_clip(target, k, fps);
    }
    if let Some(target) = ed.current_fx_target() {
        if ed.selected_fx.map(|s| s.target == target).unwrap_or(false) {
            clip_inspector(ui, ed, i18n);
        }
    }
    ui_kit::callout(ui, ui_kit::Tone::Neutral, Icon::Info, i18n.t("mfx_video_moved"));
    ui.add_space(space::SM);
}

/// "Add" button with a popup listing every effect kind (added at the playhead).
fn add_fx_menu(ui: &mut egui::Ui, i18n: &I18n) -> Option<FxKind> {
    let mut picked = None;
    let resp = ui.add(sm(Btn::ghost(i18n.t("pnl_fx_add")).icon(Icon::Add)).tooltip(i18n.t("mfx_add")));
    let popup_id = ui.make_persistent_id("ed_model_fx_add_menu");
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(size::INPUT_W * 0.75);
        for k in FxKind::ALL {
            if ui.add(Btn::ghost(i18n.t(k.i18n_key())).fill_width()).clicked() {
                picked = Some(k);
            }
        }
    });
    picked
}

/// Active model vs. environment.
fn target_switch(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let model_name = ed
        .channels
        .get(ed.active_channel)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| i18n.t("pnl_fx_no_model"));
    let tabs = [
        Tab::new(false, Icon::Person, model_name),
        Tab::new(true, Icon::Landscape, i18n.t("ed_track_environment")),
    ];
    let picked = ui_kit::property_row(ui, &i18n.t("pnl_fx_target"), |ui| {
        ui_kit::segmented_ex(ui, Some(ed.fx_target_env), &tabs, ui_kit::SegWidth::Fill, false, true, size::CONTROL_SM)
    });
    if let Some(env) = picked {
        ed.fx_target_env = env;
        ed.selected_fx = None;
    }
}

fn clip_list(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, target: crate::editor::effects::FxTarget) {
    let clips: Vec<(u64, String, String, bool)> = ed
        .fx_clips(target)
        .iter()
        .map(|c| (c.id, i18n.t(c.kind.i18n_key()), format!("{}–{}", c.start_frame, c.end_frame), c.enabled))
        .collect();
    if clips.is_empty() {
        ui_kit::hint(ui, i18n.t("mfx_none"));
        return;
    }
    ui.add_space(space::XS);
    for (id, name, range, enabled) in clips {
        let sel = ed.selected_fx.map(|s| s.clip_id == id && s.target == target).unwrap_or(false);
        let r = ui_kit::list_row_h(ui, ("ed_fx_row", id), sel, size::CONTROL_SM, |ui, _| {
            row_text(ui, &name, Some(&range), sel, !enabled, 0.0);
        });
        if r.clicked() {
            ed.selected_fx = Some(FxSel { target, clip_id: id });
        }
    }
}

fn clip_inspector(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let frame = ed.current_frame.round() as i32;
    let mut delete = false;
    let Some(title) = ed.selected_fx_clip_mut().map(|c| i18n.t(c.kind.i18n_key())) else {
        return;
    };
    Section::new("ed_fx_inspector", &title)
        .icon(Icon::Tune)
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::Delete, &i18n.t("mfx_delete")).clicked() {
                    delete = true;
                }
            },
            |ui| {
                let Some(c) = ed.selected_fx_clip_mut() else {
                    return;
                };
                ui_kit::prop_toggle(ui, &i18n.t("mfx_enabled"), &mut c.enabled);
                ui_kit::property_row(ui, &i18n.t("mfx_range"), |ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    let w = ((ui.available_width() - space::XS) * 0.5).max(size::CONTROL);
                    let end = c.end_frame;
                    ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut c.start_frame).range(1..=(end - 1).max(1)));
                    let start = c.start_frame;
                    ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut c.end_frame).range((start + 1)..=5000));
                });
                let range = c.kind.range();
                let mut v = c.value_at(frame as f32);
                let keyed = !c.keys.is_empty();
                let label = if keyed { format!("{} @{}", i18n.t("mfx_value"), frame) } else { i18n.t("mfx_value") };
                let mut reset_value = false;
                ui_kit::property_row(ui, &label, |ui| {
                    ui.spacing_mut().slider_width =
                        (ui.available_width() - size::CONTROL * 3.0).max(size::CONTROL * 2.0);
                    if ui.add(egui::Slider::new(&mut v, range)).changed() {
                        c.set_value_at(frame, v);
                    }
                    if ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("mfx_reset_value")).clicked() {
                        reset_value = true;
                    }
                });
                if reset_value {
                    c.set_value_at(frame, c.kind.neutral());
                }
                if c.kind == FxKind::Tint {
                    ui_kit::prop_color(ui, &i18n.t("mfx_tint_color"), &mut c.color);
                }
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    if ui.add(sm(Btn::accent(i18n.t("mfx_key_here")).icon(Icon::Key))).clicked() {
                        c.keys.insert(frame, v);
                    }
                    let has_key = c.keys.contains_key(&frame);
                    let del = sm(Btn::icon_only(Variant::Ghost, Icon::Delete)).tooltip(i18n.t("mfx_key_delete"));
                    if ui.add_enabled(has_key, del).clicked() {
                        c.keys.remove(&frame);
                        if c.keys.is_empty() {
                            c.value = v;
                        }
                    }
                    if keyed && ui.add(sm(Btn::ghost(i18n.t("mfx_keys_clear")))).clicked() {
                        c.value = v;
                        c.keys.clear();
                    }
                });
                if keyed {
                    let keys: Vec<String> = c.keys.iter().map(|(f, v)| format!("{f}: {v:.2}")).collect();
                    ui_kit::hint(ui, keys.join("  ·  "));
                }
            },
        );
    if delete {
        ed.delete_selected_fx();
    }
}
