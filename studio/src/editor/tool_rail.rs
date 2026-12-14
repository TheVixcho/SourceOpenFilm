//! Editor tool rail (far left, full height): a slim vertical bar of Google
//! Material icons that picks the tool shown in the side panel, VS Code /
//! Blender style, in four groups (assets · character · look · effects & sound)
//! with keys 1–0. Clicking the active tool folds the panel. The bottom of the
//! rail holds the export menu and the panel / timeline toggles.

use super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Btn};

/// Width of the rail.
pub const RAIL_W: f32 = size::RAIL;

/// Tools in rail order: tab, icon, i18n key of the name.
pub const RAIL_TOOLS: [(EditorSubTab, Icon, &str); 11] = [
    (EditorSubTab::Library, Icon::VideoLibrary, "ed_sub_library"),
    (EditorSubTab::Character, Icon::Groups, "ed_sub_character"),
    (EditorSubTab::Animations, Icon::Animation, "ed_bottom_anims"),
    (EditorSubTab::Bones, Icon::Skeleton, "ed_sub_bones"),
    (EditorSubTab::Shaders, Icon::Texture, "ed_sub_shaders"),
    (EditorSubTab::Lights, Icon::Lightbulb, "ed_sub_lights"),
    (EditorSubTab::Environment, Icon::Landscape, "ed_sub_environment"),
    (EditorSubTab::Camera, Icon::PhotoCamera, "ed_sub_camera"),
    (EditorSubTab::Effects, Icon::AutoAwesome, "ed_sub_effects"),
    (EditorSubTab::Physics, Icon::Wind, "ed_sub_physics"),
    (EditorSubTab::Audio, Icon::VolumeUp, "ed_sub_audio"),
];

/// Rail indices after which a group divider is drawn: Library | Character,
/// Animations, Bones | Shaders, Lights, Environment, Camera | Effects,
/// Physics, Audio.
const RAIL_GROUP_ENDS: [usize; 3] = [0, 3, 7];

/// Keyboard shortcut of the rail tool at `index` (1, 2, … 9, 0; none after
/// the tenth tool).
pub fn rail_shortcut(index: usize) -> Option<char> {
    (index < 10).then(|| char::from_digit(((index + 1) % 10) as u32, 10)).flatten()
}

/// Picks a rail tool from the number keys 1–0 (no modifiers, no text focus).
/// Pressing the key of the open tool folds the panel, like clicking it.
pub fn handle_rail_shortcuts(ctx: &egui::Context, ed: &mut EditorState) {
    use egui::Key::*;
    if ctx.wants_keyboard_input() {
        return;
    }
    const KEYS: [egui::Key; 10] = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0];
    let hit = ctx.input(|i| {
        if i.modifiers.any() {
            return None;
        }
        KEYS.iter().position(|k| i.key_pressed(*k))
    });
    if let Some((tab, _, _)) = hit.and_then(|idx| RAIL_TOOLS.get(idx)) {
        select_tool(ed, *tab);
    }
}

/// Select `tab` in the tool panel (re-selecting the open tool folds it).
fn select_tool(ed: &mut EditorState, tab: EditorSubTab) {
    if ed.sub_tab == tab {
        ed.tool_panel_open = !ed.tool_panel_open;
    } else {
        ed.sub_tab = tab;
        ed.tool_panel_open = true;
    }
}

/// Hairline between rail groups.
fn rail_divider(ui: &mut egui::Ui) {
    let (sep, _) = ui.allocate_exact_size(Vec2::new(size::RAIL - space::LG, space::SM), Sense::hover());
    ui.painter().hline(sep.x_range(), sep.center().y, Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
}

fn tool_entry(tab: EditorSubTab) -> (Icon, &'static str) {
    RAIL_TOOLS
        .iter()
        .find(|(t, _, _)| *t == tab)
        .map(|(_, i, k)| (*i, *k))
        .unwrap_or((Icon::Tune, "ed_sub_character"))
}

/// One square rail button. `active` draws the selection fill + accent bar.
/// Built from tokens only (a candidate for `ui_kit::rail_button`).
pub fn rail_button(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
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
        for (i, (tab, icon, key)) in RAIL_TOOLS.into_iter().enumerate() {
            let active = ed.sub_tab == tab && ed.tool_panel_open;
            let tip = match rail_shortcut(i) {
                Some(k) => format!("{}  ·  {k}", i18n.t(key)),
                None => i18n.t(key),
            };
            if rail_button(ui, icon, &tip, active).clicked() {
                select_tool(ed, tab);
            }
            if RAIL_GROUP_ENDS.contains(&i) {
                rail_divider(ui);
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
            rail_divider(ui);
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

/// Title row of the tool panel: tool icon + name, the model it edits (tools
/// that work on the active channel) and a fold button.
pub fn draw_tool_panel_header(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let (icon, key) = tool_entry(ed.sub_tab);
    let per_model = matches!(
        ed.sub_tab,
        EditorSubTab::Animations | EditorSubTab::Bones | EditorSubTab::Shaders | EditorSubTab::Physics
    );
    let target = ed
        .channels
        .get(ed.active_channel)
        .filter(|_| per_model)
        .map(|c| (EditorState::channel_color(ed.active_channel), c.name.clone()));
    let tip = target.as_ref().map(|(_, n)| i18n.tf("ed_panel_target_tip", "name", n)).unwrap_or_default();
    let target = target.as_ref().map(|(c, n)| (*c, n.as_str(), tip.as_str()));
    if panel_header_ex(ui, icon, &i18n.t(key), &i18n.t("rail_hide_panel"), target) {
        ed.tool_panel_open = false;
    }
}

/// Header of a tool panel (Editor and Animator). `true` = fold it.
pub fn panel_header(ui: &mut egui::Ui, icon: Icon, title: &str, hide_tip: &str) -> bool {
    panel_header_ex(ui, icon, title, hide_tip, None)
}

/// Compact pill: colour dot + truncated name (what a panel is editing).
fn target_pill(ui: &mut egui::Ui, color: Color32, name: &str, tip: &str) {
    let dot = space::SM;
    let max_text = (ui.available_width() - dot - space::SM * 3.0).clamp(size::CONTROL, size::LABEL_W);
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), theme::font_caption(), theme::TEXT_PRIMARY());
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_text);
    let g = ui.fonts(|f| f.layout_job(job));
    let w = space::SM + dot + space::XS + g.size().x + space::SM;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, size::CONTROL_SM - space::XS), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, radius::PILL, theme::BG_WIDGET());
    p.circle_filled(Pos2::new(r.left() + space::SM + dot * 0.5, r.center().y), dot * 0.5, color);
    let tx = r.left() + space::SM + dot + space::XS;
    p.galley(Pos2::new(tx, r.center().y - g.size().y * 0.5), g, theme::TEXT_PRIMARY());
    resp.on_hover_text(tip);
}

/// [`panel_header`] with an optional target pill `(colour, name, tooltip)`.
pub fn panel_header_ex(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    hide_tip: &str,
    target: Option<(Color32, &str, &str)>,
) -> bool {
    let mut fold = false;
    ui.horizontal(|ui| {
        ui.set_min_height(size::CONTROL);
        ui.spacing_mut().item_spacing.x = space::SM;
        ui.add(icons::image(ui.ctx(), icon, size::ICON_MD, theme::ACCENT()));
        ui.label(theme::heading(title));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            fold = ui_kit::icon_button(ui, Icon::LeftPanelClose, hide_tip).clicked();
            if let Some((color, name, tip)) = target {
                target_pill(ui, color, name, tip);
            }
        });
    });
    ui.add_space(space::XS);
    ui_kit::divider(ui);
    ui.add_space(space::SM);
    fold
}
