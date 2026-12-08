//! Editor timeline toolbar (Source Filmmaker style), one row in three zones:
//! Timeline / Animations switch + split on the left, the shared transport and
//! timecode (click = jump to a frame / change the length) in the centre, and
//! time zoom + the timeline settings popover (track height, fold all, output
//! resolution) on the right. Also the contextual strip of the selected clip and
//! the timeline keyboard shortcuts / navigation.

use super::timeline_view::{self, pan_view, zoom_view};
use super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Btn, BtnSize, Tab, TransportAction, TransportOpts, Variant};

/// Compact (`size::CONTROL_SM`) variant of a button.
pub(super) fn sm(b: Btn) -> Btn {
    b.size(BtnSize::Sm)
}

/// Compact ghost icon button with tooltip.
pub(super) fn ghost_icon(icon: Icon, tip: impl Into<String>) -> Btn {
    sm(Btn::icon_only(Variant::Ghost, icon)).tooltip(tip)
}

/// Timeline | Animations segmented switch.
pub(super) fn draw_bottom_tab_switcher(ui: &mut egui::Ui, ed: &mut EditorState, anim_count: usize, i18n: &I18n) {
    let tabs = [
        Tab::new(EditorBottomTab::Timeline, Icon::ViewTimeline, i18n.t("ed_timeline")),
        Tab::new(
            EditorBottomTab::Animations,
            Icon::Animation,
            format!("{} ({})", i18n.t("ed_bottom_anims"), anim_count),
        ),
    ];
    match ui_kit::segmented_inline(ui, ed.bottom_tab, &tabs) {
        Some(EditorBottomTab::Timeline) => {
            ed.bottom_tab = EditorBottomTab::Timeline;
            ed.preview_anim = None;
        }
        Some(EditorBottomTab::Animations) => {
            ed.bottom_tab = EditorBottomTab::Animations;
            ed.playing = false;
        }
        None => {}
    }
}

fn set_frame(ed: &mut EditorState, f: f32) {
    let total = ed.total_frames.max(1) as f32;
    ed.current_frame = f.clamp(1.0, total).round();
    ed.playing = false;
    ed.preview_anim = None;
}

/// `mm:ss.ff` timecode for a 1-based frame.
pub(super) fn timecode(frame: f32, fps: u32) -> String {
    let fps = fps.max(1);
    let f0 = (frame.round() as i64 - 1).max(0);
    let secs = f0 / fps as i64;
    let rem = f0 % fps as i64;
    format!("{:02}:{:02}.{:02}", secs / 60, secs % 60, rem)
}

/// Width of `ui_kit::timecode` for these values (same text and padding).
fn timecode_width(ui: &egui::Ui, frame: i32, total: i32, fps: u32) -> f32 {
    let fps = fps.max(1) as i32;
    let f0 = (frame - 1).max(0);
    let secs = f0 / fps;
    let text = format!("{frame:>4} / {total}  ·  {:02}:{:02}:{:02}", secs / 60, secs % 60, f0 % fps);
    let g = ui.painter().layout_no_wrap(text, theme::font_mono_compact(), theme::TEXT_PRIMARY());
    g.size().x + space::SM * 2.0
}

/// Child `Ui` laid out in `rect` (toolbar zones).
fn zone(ui: &mut egui::Ui, salt: &str, rect: Rect, layout: egui::Layout) -> egui::Ui {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("tl_zone", salt)).max_rect(rect).layout(layout));
    child.spacing_mut().item_spacing.x = space::XS;
    child
}

pub(super) fn draw_timeline_toolbar(ui: &mut egui::Ui, ed: &mut EditorState, anim_count: usize, i18n: &I18n, fps: u32) {
    ui_kit::toolbar(ui, |ui| {
        let h = size::CONTROL_SM + space::XXS;
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        let centred = egui::Layout::left_to_right(egui::Align::Center);

        // ── Left: bottom tabs + split at playhead ──
        let mut left = zone(ui, "left", row, centred);
        draw_bottom_tab_switcher(&mut left, ed, anim_count, i18n);
        ui_kit::toolbar_divider(&mut left);
        let can_split = ed.splittable_clip_at(ed.current_frame.round() as i32).is_some();
        let split_tip = format!("{}\n{}", i18n.t("ed_split_clip"), i18n.t("ed_timeline_clip_hint"));
        if left
            .add_enabled(can_split, ghost_icon(Icon::ContentCut, split_tip).shortcut("S"))
            .clicked()
        {
            ed.split_clip_at_playhead();
        }
        let left_end = left.min_rect().right();

        // ── Right: time zoom + settings popover ──
        let mut right = zone(ui, "right", row, egui::Layout::right_to_left(egui::Align::Center));
        draw_settings_button(&mut right, ed, i18n);
        ui_kit::toolbar_divider(&mut right);
        draw_zoom_buttons(&mut right, ed, i18n);
        let right_start = right.min_rect().left();

        // ── Centre: transport + timecode, centred when there is room ──
        let frame = ed.current_frame.round() as i32;
        let total = ed.total_frames.max(1);
        let transport_w = 6.0 * size::CONTROL_SM + 5.0 * space::XXS;
        let centre_w = transport_w + space::SM + timecode_width(ui, frame, total, fps);
        let min_x = left_end + space::MD;
        let max_x = (right_start - space::MD - centre_w).max(min_x);
        let x = (row.center().x - centre_w * 0.5).clamp(min_x, max_x);
        let centre_rect = Rect::from_min_max(Pos2::new(x, row.top()), Pos2::new((x + centre_w).max(x), row.bottom()));
        let mut centre = zone(ui, "centre", centre_rect, centred);
        draw_transport(&mut centre, ed, i18n, fps);
    });
}

fn draw_transport(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, fps: u32) {
    let opts = TransportOpts { show_stop: true, show_keys: false };
    match ui_kit::transport(ui, i18n, ed.playing, opts) {
        TransportAction::ToStart => set_frame(ed, 1.0),
        TransportAction::PrevFrame => set_frame(ed, ed.current_frame - 1.0),
        TransportAction::NextFrame => set_frame(ed, ed.current_frame + 1.0),
        TransportAction::ToEnd => set_frame(ed, ed.total_frames as f32),
        TransportAction::PlayPause => {
            ed.playing = !ed.playing;
            if ed.playing {
                ed.preview_anim = None;
            }
        }
        TransportAction::Stop => {
            ed.playing = false;
            ed.current_frame = 1.0;
        }
        TransportAction::PrevKey | TransportAction::NextKey | TransportAction::None => {}
    }

    // Timecode readout: click opens the frame / length editor.
    let frame = ed.current_frame.round() as i32;
    let total = ed.total_frames.max(1);
    let tc = ui.scope(|ui| ui_kit::timecode(ui, frame, total, fps)).response;
    let tip = format!(
        "{}  ·  {} fps\n{}",
        timecode(ed.current_frame, fps),
        fps,
        i18n.t("tl_timecode_tip")
    );
    let tc = ui.interact(tc.rect, ui.id().with("tl_timecode"), Sense::click()).on_hover_text(tip);
    if tc.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_stroke(tc.rect, radius::MD, Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
    }
    let popup_id = ui.make_persistent_id("tl_timecode_popup");
    if tc.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(ui, popup_id, &tc, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_min_width(size::SIDE_PANEL_NARROW - space::XXL);
        ui.label(theme::heading(i18n.t("tl_go_to_frame")));
        ui.add_space(space::XS);
        let mut f = frame;
        let changed = ui_kit::property_row(ui, &i18n.t("ed_frame"), |ui| {
            let w = ui.available_width();
            ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut f).range(1..=total).speed(0.5))
                .changed()
        });
        if changed {
            set_frame(ed, f as f32);
        }
        ui_kit::property_row(ui, &i18n.t("ed_total_frames"), |ui| {
            let w = ui.available_width();
            ui.add_sized(
                [w, size::CONTROL_SM],
                egui::DragValue::new(&mut ed.total_frames).range(30..=5000).speed(2.0),
            )
        });
    });
}

fn draw_zoom_buttons(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    // Right-to-left: zoom in, fit, zoom out (reads left to right as out / fit / in).
    let total_f = ed.total_frames.max(30) as f32;
    let zoom_tip = i18n.t("tl_zoom_tip");
    if ui.add(ghost_icon(Icon::ZoomIn, format!("{}\n{zoom_tip}", i18n.t("tl_zoom_in")))).clicked() {
        let anchor = ed.current_frame;
        (ed.tl_view_start, ed.tl_view_len) = zoom_view(ed.tl_view_start, ed.tl_view_len, total_f, 1.6, anchor);
    }
    let is_fit = ed.tl_view_len <= 0.0;
    if ui
        .add(ghost_icon(Icon::FitScreen, i18n.t("tl_zoom_fit")).selected(is_fit))
        .clicked()
    {
        ed.tl_view_start = 1.0;
        ed.tl_view_len = 0.0;
    }
    if ui.add(ghost_icon(Icon::ZoomOut, format!("{}\n{zoom_tip}", i18n.t("tl_zoom_out")))).clicked() {
        let anchor = ed.current_frame;
        (ed.tl_view_start, ed.tl_view_len) = zoom_view(ed.tl_view_start, ed.tl_view_len, total_f, 1.0 / 1.6, anchor);
    }
}

/// "Timeline settings" icon button + its popover. `ed.show_timeline_settings`
/// mirrors whether the popover is open.
fn draw_settings_button(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
    let tip = format!(
        "{}\n{}×{}  ·  {:.2}:1",
        i18n.t("ed_timeline_settings"),
        ed.res_w,
        ed.res_h,
        aspect
    );
    let popup_id = ui.make_persistent_id("tl_settings_popup");
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    let r = ui.add(ghost_icon(Icon::Tune, tip).selected(open));
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_above_or_below_widget(
        ui,
        popup_id,
        &r,
        egui::AboveOrBelow::Below,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(size::SIDE_PANEL_NARROW);
            ui.set_max_width(size::SIDE_PANEL);
            draw_timeline_settings(ui, ed, i18n);
        },
    );
    ed.show_timeline_settings = ui.memory(|m| m.is_popup_open(popup_id));
}

/// Body of the settings popover: tracks (height, fold all) and output
/// resolution / aspect presets.
pub(super) fn draw_timeline_settings(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    ui.spacing_mut().item_spacing.y = space::XS;
    ui_kit::section_header(ui, Some(Icon::ViewTimeline), &i18n.t("tl_tracks"));
    let mut pct = (ed.track_zoom * 100.0).round() as i32;
    let r = ui_kit::property_row(ui, &i18n.t("tl_track_height"), |ui| {
        let w = ui.available_width();
        ui.add_sized(
            [w, size::CONTROL_SM],
            egui::DragValue::new(&mut pct).range(60..=340).speed(1.0).suffix(" %"),
        )
    });
    if r.on_hover_text(i18n.t("tl_track_height_tip")).changed() {
        ed.track_zoom = pct as f32 / 100.0;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let any = !ed.channels.is_empty();
        if ui
            .add_enabled(any, sm(Btn::secondary(i18n.t("tl_fold_all")).icon(Icon::UnfoldLess)).tooltip(i18n.t("tl_collapse_all")))
            .clicked()
        {
            for c in &mut ed.channels {
                c.collapsed = true;
            }
        }
        if ui
            .add_enabled(any, sm(Btn::secondary(i18n.t("tl_unfold_all")).icon(Icon::UnfoldMore)).tooltip(i18n.t("tl_expand_all")))
            .clicked()
        {
            for c in &mut ed.channels {
                c.collapsed = false;
            }
        }
    });

    ui.add_space(space::SM);
    ui_kit::divider(ui);
    ui_kit::section_header(ui, Some(Icon::AspectRatio), &i18n.t("tl_output"));
    ui_kit::hint(ui, i18n.t("ed_ts_hint"));
    ui.add_space(space::XS);
    // (label, w, h). Presets keep the long edge at common sizes.
    const PRESETS: [(&str, u32, u32); 5] = [
        ("16:9", 1920, 1080),
        ("9:16", 1080, 1920),
        ("1:1", 1080, 1080),
        ("4:3", 1440, 1080),
        ("21:9", 2560, 1080),
    ];
    let current = PRESETS.iter().position(|&(_, w, h)| ed.res_w == w && ed.res_h == h);
    let tabs: Vec<Tab<Option<usize>>> = PRESETS
        .iter()
        .enumerate()
        .map(|(i, (lbl, _, _))| Tab::new(Some(i), Icon::AspectRatio, *lbl))
        .collect();
    ui_kit::property_row(ui, &i18n.t("tl_aspect"), |ui| {
        if let Some(Some(i)) = ui_kit::segmented_inline(ui, current, &tabs) {
            ed.res_w = PRESETS[i].1;
            ed.res_h = PRESETS[i].2;
        }
    });
    ui_kit::property_row(ui, &i18n.t("ed_ts_width"), |ui| {
        let w = ui.available_width();
        ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut ed.res_w).range(16..=7680).speed(2.0))
    });
    ui_kit::property_row(ui, &i18n.t("ed_ts_height"), |ui| {
        let w = ui.available_width();
        ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut ed.res_h).range(16..=4320).speed(2.0))
    });
    let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
    ui_kit::property_row(ui, "", |ui| ui.label(theme::caption(format!("{:.3}:1", aspect))));
}

/// Contextual strip of the selected clip (only drawn when a clip is
/// selected): name, nudge, In / Out / Offset, duplicate and delete.
pub(super) fn draw_clip_strip(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let Some(sel_idx) = ed.selected_clip_idx.filter(|&i| i < ed.clips.len()) else {
        return;
    };
    let color = EditorState::channel_color(ed.active_channel);
    egui::Frame::none()
        .fill(theme::BG_CARD())
        .rounding(radius::MD)
        .inner_margin(egui::Margin::symmetric(space::SM, space::XXS))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                ui.set_min_height(size::CONTROL_SM);
                // Clip identity: channel colour chip + name.
                let (chip, _) = ui.allocate_exact_size(Vec2::new(space::XS, size::ICON), Sense::hover());
                ui.painter().rect_filled(chip, radius::SM, color);
                let full = ed.clips[sel_idx].anim.clone();
                let short = full.rsplit('/').next().unwrap_or(&full).to_string();
                ui.add_sized(
                    [size::LABEL_W * 1.5, size::CONTROL_SM],
                    egui::Label::new(theme::strong(short)).truncate(),
                )
                .on_hover_text(full);
                ui_kit::toolbar_divider(ui);

                // Move clip left/right quickly (1 frame with Shift, 5 frames normally).
                let step = if ui.input(|i| i.modifiers.shift) { 1 } else { 5 };
                if ui.add(ghost_icon(Icon::ChevronLeft, i18n.t("ed_clip_nudge_left"))).clicked() {
                    let c = &mut ed.clips[sel_idx];
                    let len = (c.end_frame - c.start_frame).max(1);
                    c.start_frame = (c.start_frame - step).max(1);
                    c.end_frame = c.start_frame + len;
                }
                if ui.add(ghost_icon(Icon::ChevronRight, i18n.t("ed_clip_nudge_right"))).clicked() {
                    let c = &mut ed.clips[sel_idx];
                    let len = (c.end_frame - c.start_frame).max(1);
                    c.start_frame = (c.start_frame + step).min(4999);
                    c.end_frame = c.start_frame + len;
                    ed.total_frames = ed.total_frames.max(c.end_frame + 10);
                }
                ui_kit::toolbar_divider(ui);

                let drag_w = size::CONTROL * 2.0;
                // Trim Start (In): shifts source_offset_frames so cutting the start removes those frames.
                let old_start = ed.clips[sel_idx].start_frame;
                let max_in = (ed.clips[sel_idx].end_frame - 1).max(1);
                let mut in_f = old_start;
                ui.label(theme::caption(i18n.t("tl_clip_in")));
                if ui
                    .add_sized([drag_w, size::CONTROL_SM], egui::DragValue::new(&mut in_f).range(1..=max_in))
                    .on_hover_text(i18n.t("tl_clip_in_tip"))
                    .changed()
                {
                    let delta = in_f - old_start;
                    let c = &mut ed.clips[sel_idx];
                    c.start_frame = in_f;
                    c.source_offset_frames = (c.source_offset_frames + delta as f32).max(0.0);
                }
                let min_out = ed.clips[sel_idx].start_frame + 1;
                let mut out_f = ed.clips[sel_idx].end_frame;
                ui.label(theme::caption(i18n.t("tl_clip_out")));
                if ui
                    .add_sized([drag_w, size::CONTROL_SM], egui::DragValue::new(&mut out_f).range(min_out..=5000))
                    .on_hover_text(i18n.t("tl_clip_out_tip"))
                    .changed()
                {
                    ed.clips[sel_idx].end_frame = out_f;
                    ed.total_frames = ed.total_frames.max(out_f + 10);
                }
                ui.label(theme::caption(i18n.t("tl_clip_offset")));
                ui.add_sized(
                    [drag_w, size::CONTROL_SM],
                    egui::DragValue::new(&mut ed.clips[sel_idx].source_offset_frames)
                        .range(0.0..=5000.0)
                        .speed(0.5)
                        .max_decimals(0),
                )
                .on_hover_text(i18n.t("tl_clip_offset_tip"));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    if ui.add(ghost_icon(Icon::Delete, i18n.t("ed_remove_clip")).shortcut("Del")).clicked() {
                        ed.delete_clip(sel_idx);
                        return;
                    }
                    if ui.add(ghost_icon(Icon::ContentCopy, i18n.t("ed_duplicate_clip"))).clicked() {
                        ed.duplicate_clip(sel_idx);
                    }
                });
            });
        });
}

/// Timeline keyboard shortcuts (ignored while a text field has focus):
/// Space play/pause · ←/→ step (Shift = 10) · Home/End · S or Ctrl+B split ·
/// K transform key · Delete removes the selected FX / key / clip.
pub(super) fn handle_timeline_shortcuts(ui: &egui::Ui, ed: &mut EditorState) {
    if ui.ctx().wants_keyboard_input() {
        return;
    }
    let (space, left, right, home, end, shift, lmb) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Space),
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
            i.key_pressed(egui::Key::Home),
            i.key_pressed(egui::Key::End),
            i.modifiers.shift,
            i.pointer.primary_down(),
        )
    });
    // Space is also "fly up" while the viewport is held with the left button.
    if space && !lmb {
        ed.playing = !ed.playing;
        if ed.playing {
            ed.preview_anim = None;
        }
    }
    let step = if shift { 10.0 } else { 1.0 };
    if left {
        set_frame(ed, ed.current_frame - step);
    }
    if right {
        set_frame(ed, ed.current_frame + step);
    }
    if home {
        set_frame(ed, 1.0);
    }
    if end {
        set_frame(ed, ed.total_frames as f32);
    }

    let split_pressed = ui.input(|i| {
        (!i.modifiers.ctrl && !i.modifiers.alt && i.key_pressed(egui::Key::S))
            || (i.modifiers.command && i.key_pressed(egui::Key::B))
    });
    if split_pressed {
        ed.split_clip_at_playhead();
    }
    // K = keyframe the active model's position/rotation/scale at the playhead.
    if ui.input(|i| !i.modifiers.command && i.key_pressed(egui::Key::K)) {
        ed.key_active_transform();
    }
    let del_pressed = ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
    if del_pressed {
        if ed.selected_audio.is_some() {
            ed.delete_selected_audio();
        } else if ed.selected_fx.is_some() {
            ed.delete_selected_fx();
        } else if ed.selected_key.is_some() {
            ed.delete_selected_key();
        } else if let Some(sel) = ed.selected_clip_idx {
            ed.delete_clip(sel);
        }
    }
}

/// Apply Ctrl + wheel / Shift + wheel / middle-drag navigation for a pointer at
/// `hover` over the tracks. `track_left` separates track names (left) from the
/// time area (right). Returns true when something changed.
pub(super) fn handle_timeline_navigation(
    ui: &egui::Ui,
    ed: &mut EditorState,
    response: &egui::Response,
    track_left: f32,
    tv: &timeline_view::TimeView,
) -> bool {
    let total_f = ed.total_frames.max(30) as f32;
    let mut changed = false;
    if let Some(hp) = response.hover_pos() {
        let (zoom, scroll_x) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.x));
        if (zoom - 1.0).abs() > 1e-4 {
            if hp.x < track_left {
                // Ctrl + wheel over the names: height of every track.
                ed.track_zoom = (ed.track_zoom * zoom).clamp(0.6, 3.4);
            } else {
                // Ctrl + wheel over the time area: zoom time around the cursor.
                let anchor = tv.x_to_frame(hp.x);
                (ed.tl_view_start, ed.tl_view_len) = zoom_view(ed.tl_view_start, ed.tl_view_len, total_f, zoom, anchor);
            }
            changed = true;
        }
        if scroll_x.abs() > 0.1 && hp.x >= track_left {
            // Shift + wheel: pan time.
            (ed.tl_view_start, ed.tl_view_len) =
                pan_view(ed.tl_view_start, ed.tl_view_len, total_f, -scroll_x / tv.px_per_frame());
            changed = true;
        }
    }
    if response.dragged_by(egui::PointerButton::Middle) {
        let dx = response.drag_delta().x;
        if dx.abs() > 0.0 {
            (ed.tl_view_start, ed.tl_view_len) =
                pan_view(ed.tl_view_start, ed.tl_view_len, total_f, -dx / tv.px_per_frame());
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::timecode;

    #[test]
    fn timecode_is_one_based() {
        assert_eq!(timecode(1.0, 30), "00:00.00");
        assert_eq!(timecode(31.0, 30), "00:01.00");
        assert_eq!(timecode(1802.0, 30), "01:00.01");
    }
}
