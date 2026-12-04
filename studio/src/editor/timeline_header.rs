//! Track-header column of the Editor timeline (left of the time area), Source
//! Filmmaker style: per channel a fold chevron, its colour, the name (click =
//! select, double-click = frame it in the viewport, right-click = menu), a
//! visibility eye, a ⋮ menu, and a drag handle on the bottom edge to resize
//! the row (double-click the handle to reset). Also the shared Environment /
//! Camera / Particles headers and the corner above them.

use super::timeline_view::{TrackLayout, MAX_TRACK_SCALE, MIN_TRACK_SCALE};
use super::*;

/// Width of the header column.
pub(super) const HEADER_W: f32 = 184.0;
const BTN: f32 = 20.0;
const ICON: f32 = 15.0;

/// Clickable icon inside the header column. `clip` limits hit-testing to the
/// visible part below the sticky ruler.
fn hdr_icon(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    clip: Rect,
    rect: Rect,
    id: egui::Id,
    icon: Icon,
    tint: Color32,
    tip: &str,
) -> Option<egui::Response> {
    let hit = rect.intersect(clip);
    if hit.width() < 2.0 || hit.height() < 2.0 {
        return None;
    }
    let resp = ui.interact(hit, id, Sense::click()).on_hover_text(tip);
    if resp.hovered() {
        painter.rect_filled(rect, Rounding::same(4.0), theme::BG_WIDGET_HOVER());
    }
    let tex = icons::texture(ui.ctx(), icon);
    let tint = if resp.hovered() { theme::TEXT_PRIMARY() } else { tint };
    painter.image(
        tex.id(),
        Rect::from_center_size(rect.center(), Vec2::splat(ICON)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        tint,
    );
    Some(resp)
}

fn paint_icon(ui: &egui::Ui, painter: &egui::Painter, center: Pos2, icon: Icon, tint: Color32) {
    let tex = icons::texture(ui.ctx(), icon);
    painter.image(
        tex.id(),
        Rect::from_center_size(center, Vec2::splat(ICON)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        tint,
    );
}

/// Menu shared by the ⋮ button and right-click on a channel name.
fn channel_menu(ui: &mut egui::Ui, ed: &mut EditorState, ci: usize, i18n: &I18n) -> EditorAction {
    let ctx = ui.ctx().clone();
    let mut action = EditorAction::None;
    ui.set_min_width(200.0);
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

/// Header of a shared row (Environment / Camera / Particles): icon + title,
/// clicking it opens the matching tool panel.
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
    let row = Rect::from_min_max(Pos2::new(col.left() + 2.0, y), Pos2::new(col.right(), y + h));
    painter.rect_filled(row, Rounding::same(4.0), if highlighted { theme::BG_WIDGET() } else { theme::BG_CARD() });
    let cy = y + h * 0.5;
    paint_icon(ui, painter, Pos2::new(col.left() + 16.0, cy), icon, color);
    let name_r = Rect::from_min_max(Pos2::new(col.left() + 30.0, y), Pos2::new(col.right() - 4.0, y + h));
    let font = if h >= 22.0 { crate::theme::font_body() } else { crate::theme::font_compact() };
    ui.painter_at(name_r).text(
        Pos2::new(name_r.left(), cy),
        egui::Align2::LEFT_CENTER,
        title,
        font,
        if highlighted { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() },
    );
    let hit = row.intersect(clip);
    if hit.height() < 2.0 {
        return None;
    }
    Some(ui.interact(hit, egui::Id::new(("tl_shared_hdr", id)), Sense::click()))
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
        let row_rect = Rect::from_min_max(Pos2::new(col.left() + 2.0, row.y), Pos2::new(col.right(), row.bottom));
        painter.rect_filled(row_rect, Rounding::same(4.0), if is_active { theme::BG_WIDGET() } else { theme::BG_CARD() });
        if is_active {
            painter.rect_filled(
                Rect::from_min_size(row_rect.left_top(), Vec2::new(3.0, row_rect.height())),
                Rounding::same(1.5),
                color,
            );
        }
        let cy = row.y + row.h * 0.5;

        // Fold chevron.
        let chev = Rect::from_center_size(Pos2::new(col.left() + 16.0, cy), Vec2::splat(BTN));
        let (fold_icon, fold_tip) = if collapsed {
            (Icon::ChevronRight, i18n.t("tl_ch_expand"))
        } else {
            (Icon::ExpandMore, i18n.t("tl_ch_collapse"))
        };
        if let Some(r) = hdr_icon(ui, &painter, clip, chev, egui::Id::new(("tl_fold", ch_id)), fold_icon, theme::TEXT_MUTED(), &fold_tip) {
            if r.clicked() {
                if let Some(ch) = ed.channels.get_mut(ci) {
                    ch.collapsed = !ch.collapsed;
                }
            }
        }
        // Colour chip.
        painter.rect_filled(
            Rect::from_center_size(Pos2::new(col.left() + 31.0, cy), Vec2::new(6.0, (row.h - 10.0).clamp(8.0, 16.0))),
            Rounding::same(2.0),
            if ch_visible { color } else { color.linear_multiply(0.35) },
        );

        // ⋮ menu + visibility eye on the right.
        let more = Rect::from_center_size(Pos2::new(col.right() - 14.0, cy), Vec2::splat(BTN));
        let eye = Rect::from_center_size(Pos2::new(col.right() - 36.0, cy), Vec2::splat(BTN));
        let (eye_icon, eye_tip, eye_tint) = if ch_visible {
            (Icon::Visibility, i18n.t("ed_channel_hide"), theme::TEXT_MUTED())
        } else {
            (Icon::VisibilityOff, i18n.t("ed_channel_show"), theme::ACCENT_AMBER())
        };
        if let Some(r) = hdr_icon(ui, &painter, clip, eye, egui::Id::new(("tl_eye", ch_id)), eye_icon, eye_tint, &eye_tip) {
            if r.clicked() {
                if let Some(ch) = ed.channels.get_mut(ci) {
                    ch.visible = !ch.visible;
                }
            }
        }
        if let Some(r) = hdr_icon(ui, &painter, clip, more, egui::Id::new(("tl_more", ch_id)), Icon::MoreVert, theme::TEXT_MUTED(), &i18n.t("tl_ch_menu")) {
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

        // Name: click selects, double-click frames it, right-click opens the menu.
        let name_r = Rect::from_min_max(Pos2::new(col.left() + 38.0, row.y), Pos2::new(eye.left() - 2.0, row.y + row.h));
        let font = if row.h >= 22.0 { crate::theme::font_body() } else { crate::theme::font_compact() };
        ui.painter_at(name_r.intersect(visible)).text(
            Pos2::new(name_r.left(), cy),
            egui::Align2::LEFT_CENTER,
            ed.channel_name(ci),
            font,
            if is_active { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() },
        );
        let name_hit = name_r.intersect(clip);
        if name_hit.height() >= 2.0 {
            let resp = ui
                .interact(name_hit, egui::Id::new(("tl_name", ch_id)), Sense::click())
                .on_hover_text(i18n.t("tl_ch_name_tip"));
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
            painter.text(
                Pos2::new(col.left() + 38.0, row.fx_y + row.fx_h * 0.5),
                egui::Align2::LEFT_CENTER,
                "FX",
                crate::theme::font_mono_compact(),
                if is_active && !ed.fx_target_env { color } else { theme::TEXT_MUTED() },
            );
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
                        [Pos2::new(col.left() + 4.0, row.bottom + 0.5), Pos2::new(col.right() - 4.0, row.bottom + 0.5)],
                        Stroke::new(2.0_f32, color),
                    );
                }
                if r.dragged() {
                    if let Some(p) = r.interact_pointer_pos() {
                        let fx_part = row.bottom - (row.y + row.h);
                        let new_h = (p.y - row.y - fx_part).max(8.0);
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
    let env_col = Color32::from_rgb(64, 150, 160);
    if let Some(r) = shared_header(
        ui,
        &painter,
        clip,
        col,
        env.y,
        env.h,
        Icon::Landscape,
        env_col,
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
    painter.text(
        Pos2::new(col.left() + 38.0, env.fx_y + env.fx_h * 0.5),
        egui::Align2::LEFT_CENTER,
        "FX",
        crate::theme::font_mono_compact(),
        if ed.fx_target_env { env_col } else { theme::TEXT_MUTED() },
    );
    for (y, icon, color, key, tab) in [
        (layout.camera_y, Icon::PhotoCamera, theme::ACCENT_GREEN(), "ed_track_camera", EditorSubTab::Camera),
        (layout.particle_y, Icon::AutoAwesome, Color32::from_rgb(150, 110, 210), "ed_track_particles", EditorSubTab::Effects),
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
        if let Some(r) = shared_header(ui, &painter, clip, col, y, layout.base_h, Icon::VolumeUp, Color32::from_rgb(90, 175, 220), &title, hl, &key) {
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
    let add = Rect::from_center_size(Pos2::new(corner.left() + 16.0, cy), Vec2::splat(BTN));
    if let Some(r) = hdr_icon(ui, &painter, corner, add, egui::Id::new("tl_corner_add"), Icon::PersonAdd, theme::ACCENT_BLUE(), &i18n.t("ed_channel_add")) {
        if r.clicked() {
            action = EditorAction::AddChannel;
        }
    }
    let all_collapsed = !ed.channels.is_empty() && ed.channels.iter().all(|c| c.collapsed);
    let (icon, key) = if all_collapsed { (Icon::UnfoldMore, "tl_expand_all") } else { (Icon::UnfoldLess, "tl_collapse_all") };
    let fold = Rect::from_center_size(Pos2::new(corner.left() + 40.0, cy), Vec2::splat(BTN));
    if let Some(r) = hdr_icon(ui, &painter, corner, fold, egui::Id::new("tl_corner_fold"), icon, theme::TEXT_MUTED(), &i18n.t(key)) {
        if r.clicked() {
            for c in &mut ed.channels {
                c.collapsed = !all_collapsed;
            }
        }
    }
    painter.text(
        Pos2::new(corner.left() + 56.0, cy),
        egui::Align2::LEFT_CENTER,
        format!("{} ({})", i18n.t("tl_channels"), ed.channels.len()),
        crate::theme::font_compact(),
        theme::TEXT_MUTED(),
    );
    action
}
