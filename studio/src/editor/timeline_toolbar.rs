//! Editor timeline toolbar (Source Filmmaker style): Timeline / Animations tabs,
//! transport controls, editable frame counter, time zoom and track height
//! controls, the selected-clip strip, the output-resolution popover and the
//! timeline keyboard shortcuts.

use super::timeline_view::{self, pan_view, zoom_view};
use super::*;

const TB_ICON: f32 = 16.0;

/// Square icon-only toolbar button (`active` = highlighted toggle).
pub(super) fn tool_btn(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
    let ctx = ui.ctx().clone();
    let tint = if active { Color32::WHITE } else { theme::TEXT_PRIMARY() };
    let mut b = egui::Button::image(icons::image(&ctx, icon, TB_ICON, tint))
        .min_size(Vec2::splat(theme::BTN_H))
        .rounding(Rounding::same(6.0));
    if active {
        b = b.fill(theme::ACCENT_BLUE());
    }
    ui.add(b).on_hover_text(tip)
}

/// Timeline | Animations segmented switch.
pub(super) fn draw_bottom_tab_switcher(ui: &mut egui::Ui, ed: &mut EditorState, anim_count: usize, i18n: &I18n) {
    let ctx = ui.ctx().clone();
    let tl = ed.bottom_tab == EditorBottomTab::Timeline;
    if ui
        .add(icons::toggle_button(&ctx, tl, Icon::ViewTimeline, &i18n.t("ed_timeline")))
        .clicked()
        && !tl
    {
        ed.bottom_tab = EditorBottomTab::Timeline;
        ed.preview_anim = None;
    }
    let an_lbl = format!("{} ({})", i18n.t("ed_bottom_anims"), anim_count);
    if ui
        .add(icons::toggle_button(&ctx, !tl, Icon::Animation, &an_lbl))
        .clicked()
        && tl
    {
        ed.bottom_tab = EditorBottomTab::Animations;
        ed.playing = false;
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

pub(super) fn draw_timeline_toolbar(ui: &mut egui::Ui, ed: &mut EditorState, anim_count: usize, i18n: &I18n, fps: u32) {
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        draw_bottom_tab_switcher(ui, ed, anim_count, i18n);
        ui.separator();

        // ── Transport ──
        if tool_btn(ui, Icon::SkipPrevious, &i18n.t("tl_first_frame"), false).clicked() {
            set_frame(ed, 1.0);
        }
        if tool_btn(ui, Icon::ChevronLeft, &i18n.t("tl_prev_frame"), false).clicked() {
            set_frame(ed, ed.current_frame - 1.0);
        }
        let (play_icon, play_tip) = if ed.playing {
            (Icon::Pause, i18n.t("vp_pause"))
        } else {
            (Icon::PlayArrow, i18n.t("vp_play"))
        };
        let play = egui::Button::image(icons::image(&ctx, play_icon, 18.0, Color32::WHITE))
            .min_size(Vec2::new(theme::BTN_H * 1.5, theme::BTN_H))
            .fill(theme::ACCENT_BLUE())
            .rounding(Rounding::same(6.0));
        if ui.add(play).on_hover_text(format!("{play_tip}  (Espacio / Space)")).clicked() {
            ed.playing = !ed.playing;
            if ed.playing {
                ed.preview_anim = None;
            }
        }
        if tool_btn(ui, Icon::ChevronRight, &i18n.t("tl_next_frame"), false).clicked() {
            set_frame(ed, ed.current_frame + 1.0);
        }
        if tool_btn(ui, Icon::SkipNext, &i18n.t("tl_last_frame"), false).clicked() {
            set_frame(ed, ed.total_frames as f32);
        }
        if tool_btn(ui, Icon::Stop, &i18n.t("tl_stop"), false).clicked() {
            ed.playing = false;
            ed.current_frame = 1.0;
        }
        ui.separator();

        // ── Frame counter (editable) / length / timecode ──
        let mut f = ed.current_frame.round() as i32;
        let total = ed.total_frames.max(1);
        if ui
            .add(egui::DragValue::new(&mut f).range(1..=total).speed(0.5))
            .on_hover_text(i18n.t("ed_frame"))
            .changed()
        {
            set_frame(ed, f as f32);
        }
        ui.label(egui::RichText::new("/").color(theme::TEXT_MUTED()));
        ui.add(egui::DragValue::new(&mut ed.total_frames).range(30..=5000).speed(2.0))
            .on_hover_text(i18n.t("ed_total_frames"));
        ui.label(
            egui::RichText::new(format!("{}  ·  {} fps", timecode(ed.current_frame, fps), fps))
                .monospace()
                .color(theme::TEXT_MUTED()),
        );
        ui.separator();

        // ── Time zoom ──
        let total_f = ed.total_frames.max(30) as f32;
        let zoom_tip = i18n.t("tl_zoom_tip");
        if tool_btn(ui, Icon::ZoomOut, &format!("{}\n{zoom_tip}", i18n.t("tl_zoom_out")), false).clicked() {
            let anchor = ed.current_frame;
            (ed.tl_view_start, ed.tl_view_len) = zoom_view(ed.tl_view_start, ed.tl_view_len, total_f, 1.0 / 1.6, anchor);
        }
        let is_fit = ed.tl_view_len <= 0.0;
        if tool_btn(ui, Icon::FitScreen, &i18n.t("tl_zoom_fit"), is_fit).clicked() {
            ed.tl_view_start = 1.0;
            ed.tl_view_len = 0.0;
        }
        if tool_btn(ui, Icon::ZoomIn, &format!("{}\n{zoom_tip}", i18n.t("tl_zoom_in")), false).clicked() {
            let anchor = ed.current_frame;
            (ed.tl_view_start, ed.tl_view_len) = zoom_view(ed.tl_view_start, ed.tl_view_len, total_f, 1.6, anchor);
        }
        ui.separator();

        // ── Track height (all rows) + fold / unfold every channel ──
        ui.add(icons::image(&ctx, Icon::Height, TB_ICON, theme::TEXT_MUTED()))
            .on_hover_text(i18n.t("tl_track_height_tip"));
        let mut pct = (ed.track_zoom * 100.0).round() as i32;
        if ui
            .add(egui::DragValue::new(&mut pct).range(60..=340).speed(1.0).suffix(" %"))
            .on_hover_text(i18n.t("tl_track_height_tip"))
            .changed()
        {
            ed.track_zoom = pct as f32 / 100.0;
        }
        let all_collapsed = !ed.channels.is_empty() && ed.channels.iter().all(|c| c.collapsed);
        let (fold_icon, fold_tip) = if all_collapsed {
            (Icon::UnfoldMore, i18n.t("tl_expand_all"))
        } else {
            (Icon::UnfoldLess, i18n.t("tl_collapse_all"))
        };
        if tool_btn(ui, fold_icon, &fold_tip, false).clicked() {
            for c in &mut ed.channels {
                c.collapsed = !all_collapsed;
            }
        }
        ui.separator();

        // ── Output resolution popover ──
        let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
        let res_lbl = format!("{}×{} · {:.2}:1", ed.res_w, ed.res_h, aspect);
        if ui
            .add(icons::toggle_button(&ctx, ed.show_timeline_settings, Icon::AspectRatio, &res_lbl))
            .on_hover_text(i18n.t("ed_timeline_settings"))
            .clicked()
        {
            ed.show_timeline_settings = !ed.show_timeline_settings;
        }
    });
}

/// Selected-clip strip: split at playhead + In / Out / Offset / nudge / duplicate / delete.
pub(super) fn draw_clip_strip(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        let f_int = ed.current_frame.round() as i32;
        let can_split = ed.splittable_clip_at(f_int).is_some();
        if ui
            .add_enabled(can_split, icons::button(&ctx, Icon::ContentCut, &i18n.t("ed_split_clip")))
            .on_hover_text("S")
            .clicked()
        {
            ed.split_clip_at_playhead();
        }

        let Some(sel_idx) = ed.selected_clip_idx.filter(|&i| i < ed.clips.len()) else {
            ui.label(egui::RichText::new(i18n.t("ed_timeline_clip_hint")).small().color(theme::TEXT_MUTED()));
            return;
        };
        let short = ed.clips[sel_idx].anim.rsplit('/').next().unwrap_or(&ed.clips[sel_idx].anim).to_string();
        ui.separator();
        ui.label(egui::RichText::new(short).strong().color(theme::ACCENT_BLUE()));

        // Move clip left/right quickly (1 frame with Shift, 5 frames normally).
        let step = if ui.input(|i| i.modifiers.shift) { 1 } else { 5 };
        if tool_btn(ui, Icon::ChevronLeft, &i18n.t("ed_clip_nudge_left"), false).clicked() {
            let c = &mut ed.clips[sel_idx];
            let len = (c.end_frame - c.start_frame).max(1);
            c.start_frame = (c.start_frame - step).max(1);
            c.end_frame = c.start_frame + len;
        }
        if tool_btn(ui, Icon::ChevronRight, &i18n.t("ed_clip_nudge_right"), false).clicked() {
            let c = &mut ed.clips[sel_idx];
            let len = (c.end_frame - c.start_frame).max(1);
            c.start_frame = (c.start_frame + step).min(4999);
            c.end_frame = c.start_frame + len;
            ed.total_frames = ed.total_frames.max(c.end_frame + 10);
        }

        // Trim Start (In): shifts source_offset_frames so cutting the start removes those frames.
        let old_start = ed.clips[sel_idx].start_frame;
        let max_in = (ed.clips[sel_idx].end_frame - 1).max(1);
        let mut in_f = old_start;
        if ui.add(egui::DragValue::new(&mut in_f).prefix("In ").range(1..=max_in)).changed() {
            let delta = in_f - old_start;
            let c = &mut ed.clips[sel_idx];
            c.start_frame = in_f;
            c.source_offset_frames = (c.source_offset_frames + delta as f32).max(0.0);
        }
        let min_out = ed.clips[sel_idx].start_frame + 1;
        let mut out_f = ed.clips[sel_idx].end_frame;
        if ui.add(egui::DragValue::new(&mut out_f).prefix("Out ").range(min_out..=5000)).changed() {
            ed.clips[sel_idx].end_frame = out_f;
            ed.total_frames = ed.total_frames.max(out_f + 10);
        }
        ui.add(
            egui::DragValue::new(&mut ed.clips[sel_idx].source_offset_frames)
                .prefix("Off ")
                .range(0.0..=5000.0)
                .speed(0.5)
                .max_decimals(0),
        );
        if ui.add(icons::button(&ctx, Icon::ContentCopy, &i18n.t("ed_duplicate_clip"))).clicked() {
            ed.duplicate_clip(sel_idx);
        }
        if ui
            .add(icons::button(&ctx, Icon::Delete, &i18n.t("ed_remove_clip")))
            .on_hover_text("Supr / Del")
            .clicked()
        {
            ed.delete_clip(sel_idx);
        }
    });
}

/// Output resolution & aspect presets.
pub(super) fn draw_timeline_settings(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n) {
    egui::Frame::none()
        .fill(theme::BG_WIDGET())
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::same(8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(egui::RichText::new(i18n.t("ed_ts_heading")).color(theme::ACCENT_AMBER()));
                ui.label(egui::RichText::new(i18n.t("ed_ts_hint")).small().color(theme::TEXT_MUTED()));
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(i18n.t("ed_ts_preset"));
                // (label, w, h). Presets keep the long edge at common sizes.
                for (lbl, w, h) in [
                    ("16:9", 1920u32, 1080u32),
                    ("9:16", 1080, 1920),
                    ("1:1", 1080, 1080),
                    ("4:3", 1440, 1080),
                    ("21:9", 2560, 1080),
                ] {
                    let active = ed.res_w == w && ed.res_h == h;
                    let btn = if active { theme::primary_button(lbl) } else { egui::Button::new(lbl) };
                    if ui.add(btn).clicked() {
                        ed.res_w = w;
                        ed.res_h = h;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(i18n.t("ed_ts_width"));
                ui.add(egui::DragValue::new(&mut ed.res_w).range(16..=7680).speed(2.0));
                ui.label(i18n.t("ed_ts_height"));
                ui.add(egui::DragValue::new(&mut ed.res_h).range(16..=4320).speed(2.0));
                let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
                ui.label(egui::RichText::new(format!("{:.3}:1", aspect)).color(theme::TEXT_MUTED()));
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
