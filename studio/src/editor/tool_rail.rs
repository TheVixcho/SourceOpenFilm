//! Editor tool rail (far left, full height): a slim vertical bar of Google
//! Material icons that picks the tool shown in the side panel, VS Code /
//! Blender style. Clicking the active tool folds the panel. The bottom of the
//! rail holds the export menu and the panel / timeline toggles.

use super::*;

/// Width of the rail.
pub const RAIL_W: f32 = 48.0;
const RAIL_ICON: f32 = 22.0;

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

/// One square rail button. `active` draws the selection pill + accent bar.
fn rail_button(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
    let size = Vec2::new(RAIL_W - 10.0, 40.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active {
            p.rect_filled(rect, Rounding::same(8.0), theme::ACCENT_BLUE().gamma_multiply(0.22));
            p.rect_filled(
                Rect::from_min_size(Pos2::new(rect.left() - 4.0, rect.top() + 8.0), Vec2::new(3.0, rect.height() - 16.0)),
                Rounding::same(1.5),
                theme::ACCENT_BLUE(),
            );
        } else if resp.hovered() {
            p.rect_filled(rect, Rounding::same(8.0), theme::BG_WIDGET_HOVER());
        }
        let tint = if active {
            theme::ACCENT_BLUE()
        } else if resp.hovered() {
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_MUTED()
        };
        let ctx = ui.ctx().clone();
        icons::image(&ctx, icon, RAIL_ICON, tint)
            .paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(RAIL_ICON)));
    }
    resp
}

/// Draw the rail. `can_bake` = a Blender scene is selected (export enabled).
pub fn draw_tool_rail(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, can_bake: bool, busy: bool) -> EditorAction {
    let mut action = EditorAction::None;
    ui.vertical_centered(|ui| {
        ui.add_space(6.0);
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
            ui.add_space(2.0);
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.add_space(6.0);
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
            ui.add_space(4.0);
            let r = rail_button(ui, Icon::IosShare, &i18n.t("rail_export"), false);
            let popup_id = ui.make_persistent_id("rail_export_menu");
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
                    ui.set_min_width(240.0);
                    let ctx = ui.ctx().clone();
                    ui.label(egui::RichText::new(i18n.t("rail_export")).strong().color(theme::ACCENT_AMBER()));
                    let enabled = can_bake && !busy;
                    let open = ui
                        .add_enabled(enabled, icons::button(&ctx, Icon::OpenInNew, &i18n.t("ed_btn_bake_open")))
                        .on_disabled_hover_text(i18n.t("ed_no_scene"));
                    if open.clicked() {
                        action = EditorAction::BakeAndOpenBlender;
                    }
                    let render = ui
                        .add_enabled(enabled, icons::button(&ctx, Icon::Movie, &i18n.t("ed_btn_bake_render")))
                        .on_disabled_hover_text(i18n.t("ed_no_scene"));
                    if render.clicked() {
                        action = EditorAction::BakeAndRenderMp4;
                    }
                    if !can_bake {
                        ui.label(egui::RichText::new(i18n.t("ed_no_scene")).small().color(theme::TEXT_MUTED()));
                    }
                },
            );
        });
    });
    action
}

/// Title row of the tool panel: tool icon + name, and a fold button.
pub fn draw_tool_panel_header(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let ctx = ui.ctx().clone();
    let (icon, key) = tool_entry(ed.sub_tab);
    ui.horizontal(|ui| {
        ui.add(icons::image(&ctx, icon, 18.0, theme::ACCENT_AMBER()));
        ui.label(egui::RichText::new(i18n.t(key)).strong().color(theme::TEXT_PRIMARY()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = egui::Button::image(icons::image(&ctx, Icon::LeftPanelClose, 16.0, theme::TEXT_MUTED()))
                .min_size(Vec2::splat(theme::BTN_H))
                .frame(false);
            if ui.add(b).on_hover_text(i18n.t("rail_hide_panel")).clicked() {
                ed.tool_panel_open = false;
            }
        });
    });
    ui.separator();
}
