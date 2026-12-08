//! Editor → Environment: background source (none / image / 3D map / saved
//! background) and placement of a 3D environment.

use super::*;
use crate::ui_kit::{Btn, Section};

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    local_maps: &[PathBuf],
    saved_backgrounds: &[crate::backgrounds::SavedBackgroundRef],
    action: &mut EditorAction,
) {
    background_section(ui, ed, i18n, local_maps, saved_backgrounds, action);
    if ed.bg_kind == BackgroundKind::Env3D {
        placement_section(ui, ed, vp, i18n, action);
    }
}

fn background_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    local_maps: &[PathBuf],
    saved_backgrounds: &[crate::backgrounds::SavedBackgroundRef],
    action: &mut EditorAction,
) {
    Section::new("ed_env_background", &i18n.t("pnl_background")).icon(Icon::Landscape).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let none = sm(Btn::secondary(i18n.t("ed_bg_none"))).selected(ed.bg_kind == BackgroundKind::None);
            if ui.add(none).clicked() {
                ed.bg_kind = BackgroundKind::None;
                ed.bg_path = None;
                *action = EditorAction::SetBackground(BackgroundKind::None, None);
            }
            let img = sm(Btn::secondary(i18n.t("pnl_bg_image")).icon(Icon::Image))
                .selected(ed.bg_kind == BackgroundKind::Image)
                .tooltip(i18n.t("ed_bg_browse_img"));
            if ui.add(img).clicked() {
                if let Some(img) = rfd::FileDialog::new()
                    .add_filter(i18n.t("pnl_filter_images"), &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    ed.bg_kind = BackgroundKind::Image;
                    ed.bg_path = Some(img.clone());
                    *action = EditorAction::SetBackground(BackgroundKind::Image, Some(img));
                }
            }
            let glb = sm(Btn::secondary(i18n.t("pnl_bg_3d")).icon(Icon::ViewInAr))
                .selected(ed.bg_kind == BackgroundKind::Env3D)
                .tooltip(i18n.t("ed_bg_browse_glb"));
            if ui.add(glb).clicked() {
                if let Some(glb) = rfd::FileDialog::new()
                    .add_filter(i18n.t("pnl_filter_env3d"), &["glb", "gltf"])
                    .pick_file()
                {
                    ed.bg_kind = BackgroundKind::Env3D;
                    ed.bg_path = Some(glb.clone());
                    *action = EditorAction::SetBackground(BackgroundKind::Env3D, Some(glb));
                }
            }
        });

        if let Some(p) = ed.bg_path.as_deref().filter(|_| ed.bg_kind != BackgroundKind::None) {
            let name = file_name(p).to_string();
            ui_kit::property_row(ui, &i18n.t("pnl_bg_current"), |ui| {
                ui.add(egui::Label::new(theme::strong(name)).truncate());
            });
        }

        if !local_maps.is_empty() {
            let cur_map = ed
                .bg_path
                .as_deref()
                .filter(|_| ed.bg_kind == BackgroundKind::Env3D)
                .map(file_name)
                .unwrap_or("")
                .to_string();
            ui_kit::prop_combo(ui, "ed_bg_map_combo", &i18n.t("pnl_bg_map"), cur_map, |ui| {
                for m in local_maps {
                    if ui.selectable_label(ed.bg_path.as_ref() == Some(m), file_name(m)).clicked() {
                        ed.bg_kind = BackgroundKind::Env3D;
                        ed.bg_path = Some(m.clone());
                        *action = EditorAction::SetBackground(BackgroundKind::Env3D, Some(m.clone()));
                    }
                }
            });
        }

        // Backgrounds dressed in Composition → Backgrounds (map + merged props .glb).
        if saved_backgrounds.is_empty() {
            ui_kit::property_row(ui, &i18n.t("pnl_bg_saved"), |ui| {
                ui.add(egui::Label::new(theme::caption(i18n.t("pnl_bg_saved_none"))).wrap());
            });
        } else {
            let cur = ed
                .channels
                .iter()
                .find(|c| c.follow_env && !c.map_entities)
                .map(|c| c.name.trim_start_matches("BG · ").to_string())
                .unwrap_or_default();
            ui_kit::prop_combo(ui, "ed_bg_saved_combo", &i18n.t("pnl_bg_saved"), cur, |ui| {
                for b in saved_backgrounds {
                    if ui.selectable_label(false, &b.name).on_hover_text(i18n.t("ed_bg_saved_tip")).clicked() {
                        *action = EditorAction::ApplySavedBackground(b.clone());
                    }
                }
            });
        }
    });
}

fn placement_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    action: &mut EditorAction,
) {
    let mut reset = false;
    Section::new("ed_env_placement", &i18n.t("pnl_env_placement"))
        .icon(Icon::OpenWith)
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::RestartAlt, &i18n.t("pnl_transform_reset")).clicked() {
                    reset = true;
                }
            },
            |ui| {
                ui_kit::prop_vec3(ui, &i18n.t("pnl_position"), &mut ed.env_pos, 0.25);
                drag_row(
                    ui,
                    &i18n.t("pnl_scale"),
                    egui::DragValue::new(&mut ed.env_scale).speed(0.02).range(0.005..=20.0),
                );
                drag_row(
                    ui,
                    &i18n.t("pnl_rotation_y"),
                    egui::DragValue::new(&mut ed.env_rot_y).speed(1.0).range(-180.0..=180.0).suffix("°"),
                );
                ui_kit::prop_toggle(ui, &i18n.t("pnl_bg_map_fx"), &mut vp.use_map_lights);

                // "Place in lobby" preset: translate the dl_hideout environment so its
                // real Lobby floor (by the Fortune Teller crystal-ball table) lands at
                // world [0, 0, 0], and frame the camera right inside the Lobby.
                let is_hideout = ed.bg_path.as_ref().map(|p| crate::viewport3d::is_hideout_map(p)).unwrap_or(false);
                if is_hideout {
                    ui.add_space(space::XS);
                    let b = Btn::accent(i18n.t("ed_bg_place_lobby"))
                        .icon(Icon::MyLocation)
                        .fill_width()
                        .tooltip(i18n.t("ed_bg_place_lobby_hint"));
                    if ui.add(b).clicked() {
                        let origin = crate::viewport3d::hideout_lobby_env_origin(ed.env_scale, ed.env_rot_y);
                        ed.env_pos = origin;
                        *action = EditorAction::PlaceInLobby(origin);
                    }
                }
            },
        );
    if reset {
        ed.env_pos = [0.0, 0.0, 0.0];
        ed.env_rot_y = 0.0;
        ed.env_scale = 1.0;
    }
}
