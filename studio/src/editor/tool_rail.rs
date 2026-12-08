//! Editor tool rail (far left, full height): a slim vertical bar of Google
//! Material icons that picks the tool shown in the side panel, VS Code /
//! Blender style. Clicking the active tool folds the panel. The bottom of the
//! rail holds the export menu and the panel / timeline toggles.

use super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Btn};

/// Width of the rail.
pub const RAIL_W: f32 = size::RAIL;

/// Tools in rail order: tab, icon, i18n key of the name.
pub const RAIL_TOOLS: [(EditorSubTab, Icon, &str); 9] = [
    (EditorSubTab::Library, Icon::VideoLibrary, "ed_sub_library"),
    (EditorSubTab::Character, Icon::Groups, "ed_sub_character"),
    (EditorSubTab::Bones, Icon::Skeleton, "ed_sub_bones"),
    (EditorSubTab::Shaders, Icon::Texture, "ed_sub_shaders"),
    (EditorSubTab::Lights, Icon::Lightbulb, "ed_sub_lights"),
    (EditorSubTab::Environment, Icon::Landscape, "ed_sub_environment"),
    (EditorSubTab::Camera, Icon::PhotoCamera, "ed_sub_camera"),
    (EditorSubTab::Effects, Icon::AutoAwesome, "ed_sub_effects"),
    (EditorSubTab::Audio, Icon::VolumeUp, "ed_sub_audio"),
];

fn tool_entry(tab: EditorSubTab) -> (Icon, &'static str) {
    RAIL_TOOLS
        .iter()
        .find(|(t, _, _)| *t == tab)
        .map(|(_, i, k)| (*i, *k))
        .unwrap_or((Icon::Tune, "ed_sub_character"))
}

/// One square rail button. `active` draws the selection fill + accent bar.
/// Built from tokens only (a candidate for `ui_kit::rail_button`).
fn rail_button(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
    let side = size::RAIL - space::SM * 1.5;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active {
            p.rect_filled(rect, radius::MD, theme::SELECTION_FILL());
            let bar_x = ui.max_rect().left() + space::XXS;
            p.rect_filled(
                Rect::from_min_size(Pos2::new(bar_x, rect.top() + space::SM), Vec2::new(3.0, rect.height() - space::LG)),
                radius::SM,
                theme::ACCENT(),
            );
        } else if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, radius::MD, theme::BG_WIDGET_HOVER());
        } else if resp.hovered() {
            p.rect_filled(rect, radius::MD, theme::HOVER_FILL());
        }
        let tint = if active {
            theme::ACCENT()
        } else if resp.hovered() {
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_MUTED()
        };
        icons::image(ui.ctx(), icon, size::ICON_LG, tint)
            .paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(size::ICON_LG)));
    }
    resp
}

/// Draw the rail. `can_bake` = a Blender scene is selected (export enabled).
pub fn draw_tool_rail(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, can_bake: bool, busy: bool) -> EditorAction {
    let mut action = EditorAction::None;
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = space::XXS;
        ui.add_space(space::XS);
        for (tab, icon, key) in RAIL_TOOLS {
            let active = ed.sub_tab == tab && ed.tool_panel_open;
            if rail_button(ui, icon, &i18n.t(key), active).clicked() {
                if ed.sub_tab == tab {
                    ed.tool_panel_open = !ed.tool_panel_open;
                } else {
                    ed.sub_tab = tab;
                    ed.tool_panel_open = true;
                }
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = space::XXS;
            ui.add_space(space::XS);
            let (picon, pkey) = if ed.tool_panel_open {
                (Icon::LeftPanelClose, "rail_hide_panel")
            } else {
                (Icon::LeftPanelOpen, "rail_show_panel")
            };
            if rail_button(ui, picon, &i18n.t(pkey), false).clicked() {
                ed.tool_panel_open = !ed.tool_panel_open;
            }
            let tl_key = if ed.show_timeline { "rail_hide_timeline" } else { "rail_show_timeline" };
            if rail_button(ui, Icon::DockToBottom, &i18n.t(tl_key), false).clicked() {
                ed.show_timeline = !ed.show_timeline;
            }
            // Hairline between the layout toggles and the export menu.
            let (sep, _) = ui.allocate_exact_size(Vec2::new(size::RAIL - space::LG, space::SM), Sense::hover());
            ui.painter().hline(sep.x_range(), sep.center().y, Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
            let popup_id = ui.make_persistent_id("rail_export_menu");
            let open = ui.memory(|m| m.is_popup_open(popup_id));
            let r = rail_button(ui, Icon::IosShare, &i18n.t("rail_export"), open);
            if r.clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup_id));
            }
            egui::popup::popup_above_or_below_widget(
                ui,
                popup_id,
                &r,
                egui::AboveOrBelow::Above,
                egui::PopupCloseBehavior::CloseOnClick,
                |ui| {
                    ui.set_min_width(size::INPUT_W);
                    ui.spacing_mut().item_spacing.y = space::XS;
                    ui.label(theme::heading(i18n.t("rail_export")));
                    let enabled = can_bake && !busy;
                    let open = ui
                        .add_enabled(
                            enabled,
                            Btn::ghost(i18n.t("ed_btn_bake_open")).icon(Icon::OpenInNew).fill_width(),
                        )
                        .on_disabled_hover_text(i18n.t("ed_no_scene"));
                    if open.clicked() {
                        action = EditorAction::BakeAndOpenBlender;
                    }
                    let render = ui
                        .add_enabled(enabled, Btn::ghost(i18n.t("ed_btn_bake_render")).icon(Icon::Movie).fill_width())
                        .on_disabled_hover_text(i18n.t("ed_no_scene"));
                    if render.clicked() {
                        action = EditorAction::BakeAndRenderMp4;
                    }
                    if !can_bake {
                        ui_kit::hint(ui, i18n.t("ed_no_scene"));
                    }
                },
            );
        });
    });
    action
}

/// Title row of the tool panel: tool icon + name, and a fold button.
pub fn draw_tool_panel_header(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let (icon, key) = tool_entry(ed.sub_tab);
    ui.horizontal(|ui| {
        ui.set_min_height(size::CONTROL);
        ui.spacing_mut().item_spacing.x = space::SM;
        ui.add(icons::image(ui.ctx(), icon, size::ICON_MD, theme::ACCENT()));
        ui.label(theme::heading(i18n.t(key)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui_kit::icon_button(ui, Icon::LeftPanelClose, &i18n.t("rail_hide_panel")).clicked() {
                ed.tool_panel_open = false;
            }
        });
    });
    ui.add_space(space::XS);
    ui_kit::divider(ui);
    ui.add_space(space::SM);
}
