//! Track-header column of the Editor timeline (left of the time area), Source
//! Filmmaker style: per channel a fold chevron, its colour chip, the name
//! (click = select, double-click = frame it in the viewport, right-click =
//! menu), a visibility eye, a "more" menu, and a drag handle on the bottom edge
//! to resize the row (double-click the handle to reset). Also the shared
//! Environment / Camera / Particles / Audio headers and the corner above them.

use super::timeline_ui::{camera_color, env_color, particle_color};
use super::timeline_view::{TrackLayout, MAX_TRACK_SCALE, MIN_TRACK_SCALE};
use super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{Btn, BtnSize, Variant};

/// Width of the header column: name column + chevron, eye and menu buttons.
pub(super) const HEADER_W: f32 = size::LABEL_W + 3.0 * size::CONTROL_SM + space::SM;
/// Hit size of every header button.
const BTN: f32 = size::CONTROL_SM;

/// Ghost icon button placed at `center` inside the header column. `clip`
/// limits painting and hit-testing to the part below the sticky ruler.
#[allow(clippy::too_many_arguments)]
fn hdr_btn(
    ui: &mut egui::Ui,
    clip: Rect,
    center: Pos2,
    salt: impl std::hash::Hash,
    icon: Icon,
    on: bool,
    tip: &str,
) -> Option<egui::Response> {
    let rect = Rect::from_center_size(center, Vec2::splat(BTN));
    let hit = rect.intersect(clip);
    if hit.width() < 2.0 || hit.height() < 2.0 {
        return None;
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(salt)
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(clip.intersect(ui.clip_rect()));
    Some(child.add(Btn::icon_only(Variant::Ghost, icon).size(BtnSize::Sm).selected(on).tooltip(tip)))
}

/// Paint `icon` centred at `center` with a clipped painter.
fn paint_icon(ui: &egui::Ui, painter: &egui::Painter, center: Pos2, icon: Icon, tint: Color32) {
    let tex = icons::texture(ui.ctx(), icon);
    painter.image(
        tex.id(),
        Rect::from_center_size(center, Vec2::splat(size::ICON)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        tint,
    );
}

/// Paint `text` left-centred in `rect`, truncated with an ellipsis. Returns
/// true when it did not fit.
fn paint_truncated(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, text: &str, font: egui::FontId, color: Color32) -> bool {
    let full_w = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), color).size().x);
    let elided = full_w > rect.width();
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let g = ui.fonts(|f| f.layout_job(job));
    painter.galley(Pos2::new(rect.left(), rect.center().y - g.size().y * 0.5), g, color);
    elided
}

/// Background of a header row: selection fill when active, hover fill under
/// the pointer, nothing otherwise (the column is `BG_PANEL`).
fn row_bg(ui: &egui::Ui, painter: &egui::Painter, row: Rect, clip: Rect, active: bool) {
    if active {
        painter.rect_filled(row, radius::SM, theme::SELECTION_FILL());
        painter.rect_filled(
            Rect::from_min_size(row.left_top() + Vec2::new(0.0, space::XXS), Vec2::new(3.0, (row.height() - space::XS).max(1.0))),
            radius::SM,
            theme::ACCENT(),
        );
    } else if ui.rect_contains_pointer(row.intersect(clip)) {
        painter.rect_filled(row, radius::SM, theme::HOVER_FILL());
    }
}

/// Menu shared by the "more" button and right-click on a channel name.
fn channel_menu(ui: &mut egui::Ui, ed: &mut EditorState, ci: usize, i18n: &I18n) -> EditorAction {
    let ctx = ui.ctx().clone();
    let mut action = EditorAction::None;
    ui.set_min_width(size::SIDE_PANEL_NARROW - size::THUMB * 0.6);
    if ui.add(icons::button(&ctx, Icon::CenterFocusStrong, &i18n.t("tl_ch_focus"))).clicked() {
        action = EditorAction::FocusChannel(ci);
        ui.close_menu();
    }
    let n = ed.channels.len();
    if let Some(ch) = ed.channels.get_mut(ci) {
        let (icon, key) = if ch.collapsed { (Icon::UnfoldMore, "tl_ch_expand") } else { (Icon::UnfoldLess, "tl_ch_collapse") };
        if ui.add(icons::button(&ctx, icon, &i18n.t(key))).clicked() {
            ch.collapsed = !ch.collapsed;
            ui.close_menu();
        }
        if ui.add(icons::button(&ctx, Icon::Height, &i18n.t("tl_ch_reset_height"))).clicked() {
            ch.track_scale = 1.0;
            ui.close_menu();
        }
        let (icon, key) = if ch.visible { (Icon::VisibilityOff, "ed_channel_hide") } else { (Icon::Visibility, "ed_channel_show") };
        if ui.add(icons::button(&ctx, icon, &i18n.t(key))).clicked() {
            ch.visible = !ch.visible;
            ui.close_menu();
        }
        ui.separator();
        if ui
            .add_enabled(n > 1, icons::button(&ctx, Icon::Delete, &i18n.t("tl_ch_remove")))
            .clicked()
        {
            action = EditorAction::RemoveChannel(ci);
            ui.close_menu();
        }
    }
    action
}

/// Header of a shared row (Environment / Camera / Particles / Audio): icon +
/// title; clicking it opens the matching tool panel.
#[allow(clippy::too_many_arguments)]
fn shared_header(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    clip: Rect,
    col: Rect,
    y: f32,
    h: f32,
    icon: Icon,
    color: Color32,
    title: &str,
    highlighted: bool,
    id: &str,
) -> Option<egui::Response> {
    let row = Rect::from_min_max(Pos2::new(col.left() + space::XXS, y), Pos2::new(col.right() - space::XXS, y + h));
    row_bg(ui, painter, row, clip, highlighted);
    let cy = y + h * 0.5;
    let icon_x = col.left() + space::XXS + BTN * 0.5;
    paint_icon(ui, painter, Pos2::new(icon_x, cy), icon, color);
    let name_r = Rect::from_min_max(Pos2::new(icon_x + BTN * 0.5 + space::SM, y), Pos2::new(col.right() - space::SM, y + h));
    let ink = if highlighted { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
    let elided = paint_truncated(ui, &ui.painter_at(name_r.intersect(clip)), name_r, title, theme::font_body(), ink);
    let hit = row.intersect(clip);
    if hit.height() < 2.0 {
        return None;
    }
    let r = ui.interact(hit, egui::Id::new(("tl_shared_hdr", id)), Sense::click());
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    Some(if elided { r.on_hover_text(title) } else { r })
}

/// "FX" caption of an FX lane in the header column.
fn fx_label(ui: &egui::Ui, painter: &egui::Painter, x: f32, y: f32, h: f32, active: bool, color: Color32, i18n: &I18n) {
    let _ = ui;
    painter.text(
        Pos2::new(x, y + h * 0.5),
        egui::Align2::LEFT_CENTER,
        i18n.t("tl_fx_lane"),
        theme::font_mono_compact(),
        if active { color } else { theme::TEXT_FAINT() },
    );
}

/// Paint + handle the header column. `rect` is the whole tracks canvas,
/// `track_left` the x where the time area starts, `ruler_bottom` the bottom of
/// the sticky ruler (rows scrolled above it are hidden).
pub(super) fn draw_track_headers(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    rect: Rect,
    track_left: f32,
    ruler_bottom: f32,
    layout: &TrackLayout,
) -> EditorAction {
    let mut action = EditorAction::None;
    let visible = ui.clip_rect().intersect(rect);
    let col = Rect::from_min_max(rect.left_top(), Pos2::new(track_left - 2.0, rect.bottom()));
    let clip = Rect::from_min_max(
        Pos2::new(col.left(), ruler_bottom.max(visible.top())),
        Pos2::new(col.right(), visible.bottom()),
    );
    let painter = ui.painter_at(col.intersect(visible));
    painter.rect_filled(col, Rounding::ZERO, theme::BG_PANEL());
    painter.line_segment(
        [Pos2::new(col.right(), visible.top()), Pos2::new(col.right(), visible.bottom())],
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE()),
    );
    let text_x = col.left() + space::XXS + BTN + space::SM + space::XS;

    for (ci, row) in layout.channels.iter().copied().enumerate() {
        if row.bottom < clip.top() || row.y > clip.bottom() {
            continue;
        }
        let color = EditorState::channel_color(ci);
        let is_active = ci == ed.active_channel;
        let (ch_visible, collapsed, ch_id) = ed
            .channels
            .get(ci)
            .map(|c| (c.visible, c.collapsed, c.id))
            .unwrap_or((true, false, ci as u64));
        let row_rect = Rect::from_min_max(Pos2::new(col.left() + space::XXS, row.y), Pos2::new(col.right() - space::XXS, row.y + row.h));
        row_bg(ui, &painter, row_rect, clip, is_active);
        let cy = row.y + row.h * 0.5;

        // Fold chevron.
        let fold_c = Pos2::new(col.left() + space::XXS + BTN * 0.5, cy);
        let (fold_icon, fold_tip) = if collapsed {
            (Icon::ChevronRight, i18n.t("tl_ch_expand"))
        } else {
            (Icon::ExpandMore, i18n.t("tl_ch_collapse"))
        };
        if let Some(r) = hdr_btn(ui, clip, fold_c, ("tl_fold", ch_id), fold_icon, false, &fold_tip) {
            if r.clicked() {
                if let Some(ch) = ed.channels.get_mut(ci) {
                    ch.collapsed = !ch.collapsed;
                }
            }
        }
        // Colour chip (categorical identity colour of the channel).
        let chip_x = fold_c.x + BTN * 0.5 + space::XS;
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(chip_x, cy - (row.h * 0.5 - space::XS).clamp(space::XS, space::SM)),
                Vec2::new(space::XS, (row.h - space::SM).clamp(space::SM, space::LG)),
            ),
            radius::SM,
            if ch_visible { color } else { theme::with_alpha(color, 90) },
        );

        // Menu + visibility eye on the right.
        let more_c = Pos2::new(col.right() - space::XXS - BTN * 0.5, cy);
        let eye_c = Pos2::new(more_c.x - BTN, cy);
        let (eye_icon, eye_tip) = if ch_visible {
            (Icon::Visibility, i18n.t("ed_channel_hide"))
        } else {
            (Icon::VisibilityOff, i18n.t("ed_channel_show"))
        };
        if let Some(r) = hdr_btn(ui, clip, eye_c, ("tl_eye", ch_id), eye_icon, !ch_visible, &eye_tip) {
            if r.clicked() {
                if let Some(ch) = ed.channels.get_mut(ci) {
                    ch.visible = !ch.visible;
                }
            }
        }
        if let Some(r) = hdr_btn(ui, clip, more_c, ("tl_more", ch_id), Icon::MoreVert, false, &i18n.t("tl_ch_menu")) {
            let popup_id = ui.make_persistent_id(("tl_more_popup", ch_id));
            if r.clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup_id));
            }
            let a = egui::popup::popup_below_widget(ui, popup_id, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                channel_menu(ui, ed, ci, i18n)
            });
            if let Some(a) = a {
                if !matches!(a, EditorAction::None) {
                    action = a;
                }
            }
        }

        // Name (truncated): click selects, double-click frames it, right-click opens the menu.
        let name_r = Rect::from_min_max(Pos2::new(text_x, row.y), Pos2::new(eye_c.x - BTN * 0.5 - space::XS, row.y + row.h));
        let name = ed.channel_name(ci);
        let ink = if !ch_visible {
            theme::TEXT_FAINT()
        } else if is_active {
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_MUTED()
        };
        let font = if is_active { theme::font_strong() } else { theme::font_body() };
        let elided = paint_truncated(ui, &ui.painter_at(name_r.intersect(clip)), name_r, &name, font, ink);
        let name_hit = name_r.intersect(clip);
        if name_hit.height() >= 2.0 {
            let tip = if elided { format!("{name}\n{}", i18n.t("tl_ch_name_tip")) } else { i18n.t("tl_ch_name_tip") };
            let resp = ui.interact(name_hit, egui::Id::new(("tl_name", ch_id)), Sense::click()).on_hover_text(tip);
            if resp.double_clicked() {
                action = EditorAction::FocusChannel(ci);
            } else if resp.clicked() && !is_active {
                action = EditorAction::SwitchChannel(ci);
            }
            resp.context_menu(|ui| {
                let a = channel_menu(ui, ed, ci, i18n);
                if !matches!(a, EditorAction::None) {
                    action = a;
                }
            });
        }

        // FX lane label.
        if row.fx_h > 0.0 {
            fx_label(ui, &painter, text_x, row.fx_y, row.fx_h, is_active && !ed.fx_target_env, color, i18n);
        }

        // Bottom-edge resize handle (expanded rows only).
        if !collapsed {
            let handle = Rect::from_min_max(Pos2::new(col.left(), row.bottom - 2.0), Pos2::new(col.right(), row.bottom + 3.0));
            let hit = handle.intersect(clip);
            if hit.height() >= 1.0 {
                let r = ui
                    .interact(hit, egui::Id::new(("tl_resize", ch_id)), Sense::click_and_drag())
                    .on_hover_text(i18n.t("tl_ch_resize_tip"));
                if r.hovered() || r.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                    painter.line_segment(
                        [
                            Pos2::new(col.left() + space::XS, row.bottom + 0.5),
                            Pos2::new(col.right() - space::XS, row.bottom + 0.5),
                        ],
                        Stroke::new(2.0_f32, theme::ACCENT()),
                    );
                }
                if r.dragged() {
                    if let Some(p) = r.interact_pointer_pos() {
                        let fx_part = row.bottom - (row.y + row.h);
                        let new_h = (p.y - row.y - fx_part).max(space::SM);
                        if let Some(ch) = ed.channels.get_mut(ci) {
                            ch.track_scale = (new_h / layout.base_h).clamp(MIN_TRACK_SCALE, MAX_TRACK_SCALE);
                        }
                    }
                }
                if r.double_clicked() {
                    if let Some(ch) = ed.channels.get_mut(ci) {
                        ch.track_scale = 1.0;
                    }
                }
            }
        }
    }

    // ── Shared rows ──
    let env = layout.env;
    if let Some(r) = shared_header(
        ui,
        &painter,
        clip,
        col,
        env.y,
        env.h,
        Icon::Landscape,
        env_color(),
        &i18n.t("ed_track_environment"),
        ed.fx_target_env,
        "env",
    ) {
        if r.on_hover_text(i18n.t("tl_open_panel_tip")).clicked() {
            ed.fx_target_env = true;
            ed.selected_fx = None;
            ed.sub_tab = EditorSubTab::Environment;
            ed.tool_panel_open = true;
        }
    }
    fx_label(ui, &painter, text_x, env.fx_y, env.fx_h, ed.fx_target_env, env_color(), i18n);
    for (y, icon, color, key, tab) in [
        (layout.camera_y, Icon::PhotoCamera, camera_color(), "ed_track_camera", EditorSubTab::Camera),
        (layout.particle_y, Icon::AutoAwesome, particle_color(), "ed_track_particles", EditorSubTab::Effects),
    ] {
        if let Some(r) = shared_header(ui, &painter, clip, col, y, layout.base_h, icon, color, &i18n.t(key), false, key) {
            if r.on_hover_text(i18n.t("tl_open_panel_tip")).clicked() {
                ed.sub_tab = tab;
                ed.tool_panel_open = true;
            }
        }
    }
    let sel_lane = ed.selected_audio.and_then(|id| ed.audio_clips.iter().find(|c| c.id == id)).map(|c| c.lane as usize);
    for lane in 0..layout.audio_lanes {
        let title = format!("{} {}", i18n.t("ed_track_audio"), lane + 1);
        let key = format!("ed_track_audio_{lane}");
        let y = layout.audio_lane_y(lane);
        let hl = sel_lane == Some(lane);
        let audio_col = super::audio_track::audio_color();
        if let Some(r) = shared_header(ui, &painter, clip, col, y, layout.base_h, Icon::VolumeUp, audio_col, &title, hl, &key) {
            if r.on_hover_text(i18n.t("tl_open_panel_tip")).clicked() {
                ed.sub_tab = EditorSubTab::Audio;
                ed.tool_panel_open = true;
            }
        }
    }
    action
}

/// Corner above the header column (inside the sticky ruler band):
/// add a channel and fold / unfold every channel.
pub(super) fn draw_header_corner(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, corner: Rect) -> EditorAction {
    let mut action = EditorAction::None;
    let painter = ui.painter_at(corner);
    painter.rect_filled(corner, Rounding::ZERO, theme::BG_PANEL());
    let cy = corner.center().y;
    let add_c = Pos2::new(corner.left() + space::XXS + BTN * 0.5, cy);
    if let Some(r) = hdr_btn(ui, corner, add_c, "tl_corner_add", Icon::PersonAdd, false, &i18n.t("tl_add_channel")) {
        if r.clicked() {
            action = EditorAction::AddChannel;
        }
    }
    let all_collapsed = !ed.channels.is_empty() && ed.channels.iter().all(|c| c.collapsed);
    let (icon, key) = if all_collapsed { (Icon::UnfoldMore, "tl_expand_all") } else { (Icon::UnfoldLess, "tl_collapse_all") };
    let fold_c = Pos2::new(add_c.x + BTN, cy);
    if let Some(r) = hdr_btn(ui, corner, fold_c, "tl_corner_fold", icon, false, &i18n.t(key)) {
        if r.clicked() {
            for c in &mut ed.channels {
                c.collapsed = !all_collapsed;
            }
        }
    }
    painter.text(
        Pos2::new(fold_c.x + BTN * 0.5 + space::XS, cy),
        egui::Align2::LEFT_CENTER,
        format!("{} ({})", i18n.t("tl_channels"), ed.channels.len()),
        theme::font_compact(),
        theme::TEXT_MUTED(),
    );
    action
}
