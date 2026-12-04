//! Editor bottom timeline (Source Filmmaker style): sticky frame ruler, a
//! track-header column, and vertically scrollable rows — one per model channel
//! (resizable / foldable) plus Environment, Camera and Particles — with
//! selectable / draggable clips, Bone / Camera / Light / Transform keyframes
//! and FX lanes. Also the live Animation Browser tab.

use super::effects::{FxClip, FxDrag, FxDragMode, FxKind, FxSel, FxTarget};
use super::timeline_header::{draw_header_corner, draw_track_headers, HEADER_W};
use super::timeline_toolbar::{
    draw_bottom_tab_switcher, draw_clip_strip, draw_timeline_settings, draw_timeline_toolbar,
    handle_timeline_navigation, handle_timeline_shortcuts,
};
use super::timeline_view::{follow_frame, layout_tracks, tick_step, track_height, TimeView, TrackLayout};
use super::*;

/// Height of the sticky frame ruler.
const RULER_H: f32 = 24.0;

pub fn draw_editor_bottom_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    particles: &[ParticleEmitter],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    match ed.bottom_tab {
        EditorBottomTab::Timeline => draw_editor_timeline(ui, ed, vp_anims.len(), particles, i18n, fps),
        EditorBottomTab::Animations => draw_editor_anim_browser(ui, ed, vp_anims, i18n, fps),
    }
}

pub(super) fn draw_editor_anim_browser(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    theme::card_frame().show(ui, |ui| {
        // Top header bar: Bottom tabs + search + category chips.
        ui.horizontal_wrapped(|ui| {
            draw_bottom_tab_switcher(ui, ed, vp_anims.len(), i18n);
            ui.separator();

            ui.add(
                egui::TextEdit::singleline(&mut ed.anim_browser_search)
                    .hint_text(i18n.t("ed_anim_search"))
                    .desired_width(190.0),
            );
            if !ed.anim_browser_search.is_empty() && ui.button("x").clicked() {
                ed.anim_browser_search.clear();
            }
            ui.separator();

            for (cat, key) in [
                (AnimCategoryFilter::All, "ed_anim_cat_all"),
                (AnimCategoryFilter::Custom, "ed_anim_cat_custom"),
                (AnimCategoryFilter::IdleUi, "ed_anim_cat_idle"),
                (AnimCategoryFilter::Move, "ed_anim_cat_move"),
                (AnimCategoryFilter::Combat, "ed_anim_cat_combat"),
                (AnimCategoryFilter::Ability, "ed_anim_cat_ability"),
                (AnimCategoryFilter::Other, "ed_anim_cat_other"),
            ] {
                let active = ed.anim_browser_cat == cat;
                let lbl = i18n.t(key);
                let btn = if active {
                    theme::primary_button(&lbl)
                } else {
                    egui::Button::new(lbl)
                };
                if ui.add(btn).clicked() {
                    ed.anim_browser_cat = cat;
                }
            }
        });

        ui.add_space(4.0);

        if vp_anims.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(i18n.t("ed_anim_empty"))
                        .color(theme::TEXT_MUTED()),
                );
            });
            return;
        }

        let needle = ed.anim_browser_search.trim().to_lowercase();
        let filtered: Vec<&(String, f32)> = vp_anims
            .iter()
            .filter(|(name, _)| {
                matches_anim_category(name, ed.anim_browser_cat)
                    && (needle.is_empty() || name.to_lowercase().contains(&needle))
            })
            .collect();

        let body_h = (ui.available_height() - 12.0).max(140.0);
        let total_w = ui.available_width().max(480.0);
        let preview_w = (total_w * 0.28).clamp(240.0, 340.0);
        let list_w = (total_w - preview_w - 12.0).max(220.0);

        ui.horizontal_top(|ui| {
            // LEFT: Non-dropdown scrollable animation grid (click = live 3D preview, double-click = add clip).
            ui.allocate_ui(Vec2::new(list_w, body_h), |ui| {
                egui::Frame::none()
                    .fill(theme::BG_DARK())
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("ed_anim_browser_scroll")
                            .max_height(body_h - 12.0)
                            .show(ui, |ui| {
                                let cols = if list_w >= 680.0 {
                                    3
                                } else if list_w >= 420.0 {
                                    2
                                } else {
                                    1
                                };
                                let tile_w = ((list_w - 28.0) / cols as f32 - 6.0).max(140.0);
                                let mut clicked_anim: Option<(String, f32, bool)> = None;

                                egui::Grid::new("ed_anim_browser_grid")
                                    .num_columns(cols)
                                    .spacing(Vec2::new(6.0, 5.0))
                                    .show(ui, |ui| {
                                        for (idx, (name, dur)) in filtered.iter().enumerate() {
                                            let short = name.rsplit('/').next().unwrap_or(name);
                                            let frames = ((*dur * fps as f32).round() as i32).max(1);
                                            let is_previewing = ed
                                                .preview_anim
                                                .as_ref()
                                                .map(|p| p.anim == *name)
                                                .unwrap_or(false);
                                            let is_picked = ed.clip_picker_anim.as_deref() == Some(name.as_str());
                                            let is_custom = name.starts_with("custom/");
                                            let fill = if is_previewing {
                                                theme::ACCENT_BLUE()
                                            } else if is_picked {
                                                Color32::from_rgb(47, 89, 158)
                                            } else if is_custom {
                                                Color32::from_rgb(44, 52, 42)
                                            } else {
                                                theme::BG_WIDGET()
                                            };
                                            let stroke = if is_previewing {
                                                Stroke::new(1.5_f32, Color32::WHITE.linear_multiply(0.85))
                                            } else if is_custom {
                                                Stroke::new(1.0_f32, theme::ACCENT_AMBER().linear_multiply(0.7))
                                            } else {
                                                Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
                                            };
                                            let tile_lbl = format!(
                                                "{}{}{}  ·  {:.1}s ({}f)",
                                                if is_previewing { "> " } else { "" },
                                                if is_custom { "* " } else { "" },
                                                short,
                                                dur,
                                                frames
                                            );
                                            let btn = egui::Button::new(
                                                egui::RichText::new(tile_lbl)
                                                    .small()
                                                    .color(if is_previewing {
                                                        Color32::WHITE
                                                    } else {
                                                        theme::TEXT_PRIMARY()
                                                    }),
                                            )
                                            .fill(fill)
                                            .stroke(stroke)
                                            .truncate()
                                            .min_size(Vec2::new(tile_w, 24.0));
                                            let resp = ui.add_sized(Vec2::new(tile_w, 24.0), btn);
                                            if resp.double_clicked() {
                                                clicked_anim = Some((name.clone(), *dur, true));
                                            } else if resp.clicked() {
                                                clicked_anim = Some((name.clone(), *dur, false));
                                            }
                                            resp.on_hover_text(format!("{} ({:.2}s · {}f)", name, dur, frames));

                                            if (idx + 1) % cols == 0 {
                                                ui.end_row();
                                            }
                                        }
                                    });

                                if let Some((name, dur, add_now)) = clicked_anim {
                                    ed.clip_picker_anim = Some(name.clone());
                                    ed.playing = false;
                                    ed.preview_anim = Some(AnimPreview {
                                        anim: name.clone(),
                                        duration: dur.max(0.05),
                                        time: 0.0,
                                        playing: true,
                                    });
                                    if add_now {
                                        ed.add_clip(name, dur, fps);
                                    }
                                }
                            });
                    });
            });

            // RIGHT: Live 3D Preview Inspector & Add to Timeline controls.
            ui.allocate_ui(Vec2::new(preview_w, body_h), |ui| {
                egui::Frame::none()
                    .fill(theme::BG_WIDGET())
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.set_min_height(body_h - 16.0);
                        ui.strong(
                            egui::RichText::new(i18n.t("ed_anim_preview_heading"))
                                .color(theme::ACCENT_AMBER()),
                        );
                        ui.separator();

                        if let Some(ref mut prev) = ed.preview_anim {
                            let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim).to_string();
                            let dur = prev.duration.max(0.05);
                            let total_f = ((dur * fps as f32).round() as i32).max(1);
                            let cur_f = ((prev.time * fps as f32).round() as i32).clamp(0, total_f);

                            ui.label(
                                egui::RichText::new(&short)
                                    .strong()
                                    .color(theme::ACCENT_BLUE()),
                            );
                            ui.monospace(format!(
                                "{:.2}s / {:.2}s  ({}/{}f)",
                                prev.time, dur, cur_f, total_f
                            ));

                            // Scrub slider to inspect any frame of the previewed animation live in 3D.
                            let sl = ui.add(
                                egui::Slider::new(&mut prev.time, 0.0..=dur)
                                    .show_value(false),
                            );
                            if sl.dragged() {
                                prev.playing = false;
                            }

                            ui.add_space(4.0);
                            let mut add_requested = false;
                            let mut close_preview = false;
                            ui.horizontal_wrapped(|ui| {
                                let play_lbl = if prev.playing {
                                    i18n.t("vp_pause")
                                } else {
                                    i18n.t("vp_play")
                                };
                                if ui.button(play_lbl).clicked() {
                                    prev.playing = !prev.playing;
                                }
                                if ui.add(theme::accent_button(&i18n.t("ed_btn_add_clip"))).clicked() {
                                    add_requested = true;
                                }
                                if ui.button(i18n.t("ed_anim_stop_preview")).clicked() {
                                    close_preview = true;
                                }
                            });

                            let anim_name = prev.anim.clone();
                            let anim_dur = prev.duration;
                            if add_requested {
                                ed.add_clip(anim_name, anim_dur, fps);
                            }
                            if close_preview {
                                ed.preview_anim = None;
                                ed.bottom_tab = EditorBottomTab::Timeline;
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(i18n.t("ed_anim_preview_hint"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                        }
                    });
            });
        });
    });

    EditorAction::None
}

pub fn draw_editor_timeline(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    anim_count: usize,
    particles: &[ParticleEmitter],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    handle_timeline_shortcuts(ui, ed);
    draw_timeline_toolbar(ui, ed, anim_count, i18n, fps);
    ui.add_space(2.0);
    draw_clip_strip(ui, ed, i18n);
    if ed.show_timeline_settings {
        ui.add_space(4.0);
        draw_timeline_settings(ui, ed, i18n);
    }
    ui.add_space(4.0);

    let total_f = ed.total_frames.max(30) as f32;
    if ed.playing {
        ed.tl_view_start = follow_frame(ed.tl_view_start, ed.tl_view_len, total_f, ed.current_frame);
    }
    let n_ch = ed.channels.len().max(1);
    let specs: Vec<(f32, bool)> = (0..n_ch)
        .map(|ci| ed.channels.get(ci).map(|c| (c.track_scale, c.collapsed)).unwrap_or((1.0, false)))
        .collect();
    let base_h = track_height(ed.track_zoom);
    let audio_lanes = super::audio_track::lane_count(ed) + usize::from(ed.audio_drag.is_some());
    let rows_h = layout_tracks(0.0, base_h, &specs, audio_lanes).bottom;

    let mut action = EditorAction::None;
    egui::ScrollArea::vertical()
        .id_salt("ed_timeline_tracks")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail_w = ui.available_width().max(320.0);
            let content_h = (RULER_H + 4.0 + rows_h + 8.0).max(ui.available_height());
            let (rect, response) = ui.allocate_exact_size(Vec2::new(avail_w, content_h), Sense::click_and_drag());
            let layout = layout_tracks(rect.top() + RULER_H + 4.0, base_h, &specs, audio_lanes);
            action = draw_tracks_canvas(ui, ed, particles, i18n, rect, &response, &layout, fps);
        });
    action
}

/// The tracks canvas: every row, clip and key, plus all mouse interaction.
#[allow(clippy::too_many_arguments)]
fn draw_tracks_canvas(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    particles: &[ParticleEmitter],
    i18n: &I18n,
    rect: Rect,
    response: &egui::Response,
    layout: &TrackLayout,
    fps: u32,
) -> EditorAction {
    let mut action = EditorAction::None;
    let n_ch = layout.channels.len().max(1);

    // Visible window of the scroll area (the clip rect carries a small margin).
    let margin = ui.visuals().clip_rect_margin;
    let clip = ui.clip_rect();
    let visible = Rect::from_min_max(
        Pos2::new(rect.left(), (clip.top() + margin).max(rect.top())),
        Pos2::new(rect.right(), (clip.bottom() - margin).min(rect.bottom())),
    );
    // Sticky ruler pinned to the top of the visible window.
    let ruler_rect = Rect::from_min_size(visible.left_top(), Vec2::new(rect.width(), RULER_H));
    let track_rect = Rect::from_min_max(Pos2::new(rect.left() + HEADER_W, rect.top()), rect.right_bottom());
    let in_ruler = |p: Pos2| p.y <= ruler_rect.bottom() && p.y >= ruler_rect.top() - 1.0;

    let total_f = ed.total_frames.max(30) as f32;
    let view_left = track_rect.left() + 8.0;
    let view_w = (track_rect.width() - 16.0).max(10.0);
    let tv0 = TimeView::new(ed.tl_view_start, ed.tl_view_len, total_f, view_left, view_w);
    // Ctrl + wheel (time zoom / track height), Shift + wheel and middle-drag (pan).
    handle_timeline_navigation(ui, ed, response, track_rect.left(), &tv0);
    let tv = TimeView::new(ed.tl_view_start, ed.tl_view_len, total_f, view_left, view_w);
    let px_per_frame = tv.px_per_frame();
    let frame_to_x = |frame: f32| -> f32 { tv.frame_to_x(frame) };
    let x_to_frame = |x: f32| -> f32 { tv.x_to_frame(x).clamp(1.0, total_f) };

    let act = ed.active_channel.min(n_ch - 1);
    let arow = layout.channels.get(act).copied().unwrap_or(layout.env);
    // The active channel's editable clip row (hit-testing/drag anchor).
    let track1_y = arow.y;
    let track_h = arow.h;
    let base_h = layout.base_h;
    let env = layout.env;
    let camera_y = layout.camera_y;
    let particle_y = layout.particle_y;
    let cam_key_y = camera_y + base_h * 0.42;
    let light_key_y = camera_y + base_h * 0.8;

    // Precompute clip rectangles on the active row for hit-testing, dragging, and context menu.
    let handle_w = 7.0_f32;
    let build_clip_rects = |clips: &[TimelineClip]| -> Vec<(usize, Rect)> {
        clips
            .iter()
            .enumerate()
            .map(|(idx, clip)| {
                let x0 = frame_to_x(clip.start_frame as f32);
                let x1 = frame_to_x(clip.end_frame as f32).max(x0 + 8.0);
                let r = Rect::from_min_max(
                    Pos2::new(x0, track1_y + 2.0),
                    Pos2::new(x1, track1_y + track_h - 2.0),
                );
                (idx, r)
            })
            .collect()
    };
    let clip_rects = build_clip_rects(&ed.clips);

    // Effect clips on every visible FX lane (expanded models + environment).
    let fx_lanes: Vec<(FxTarget, f32, f32)> = ed
        .channels
        .iter()
        .enumerate()
        .filter_map(|(ci, c)| {
            let row = layout.channels.get(ci)?;
            (row.fx_h > 0.0).then_some((FxTarget::Channel(c.id), row.fx_y, row.fx_h))
        })
        .chain(std::iter::once((FxTarget::Environment, env.fx_y, env.fx_h)))
        .collect();
    let build_fx_rects = |ed_ref: &EditorState| -> Vec<(FxSel, Rect)> {
        let mut out = Vec::new();
        for &(target, y, h) in &fx_lanes {
            for c in ed_ref.fx_clips(target) {
                let x0 = frame_to_x(c.start_frame as f32);
                let x1 = frame_to_x(c.end_frame as f32).max(x0 + 8.0);
                out.push((
                    FxSel { target, clip_id: c.id },
                    Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1, y + h - 1.0)),
                ));
            }
        }
        out
    };
    let fx_rects = build_fx_rects(ed);
    let fx_hit = |pos: Pos2| -> Option<(FxSel, Rect)> {
        if in_ruler(pos) || pos.x < track_rect.left() {
            return None;
        }
        fx_rects.iter().rev().find(|(_, r)| r.expand(1.5).contains(pos)).copied()
    };

    // Audio clips (and sounds dropped from a browser) take priority over the other tracks.
    let audio_busy = super::audio_track::interact(
        ui,
        ed,
        response,
        layout,
        &tv,
        track_rect.left(),
        &in_ruler,
        fps as f32,
        &mut action,
    );

    // Effect clip drag: grab body to move, edges to trim (takes priority over other tracks).
    let mut fx_consumed = false;
    if !audio_busy && response.drag_started_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
        let press = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| response.interact_pointer_pos());
        if let Some((sel, r)) = press.and_then(&fx_hit) {
            let pos = press.unwrap_or_default();
            let mode = if r.width() >= 16.0 && pos.x <= r.left() + 5.0 {
                FxDragMode::TrimLeft
            } else if r.width() >= 16.0 && pos.x >= r.right() - 5.0 {
                FxDragMode::TrimRight
            } else {
                FxDragMode::Move
            };
            if let Some(c) = ed.fx_clips(sel.target).iter().find(|c| c.id == sel.clip_id) {
                ed.fx_drag = Some(FxDrag {
                    sel,
                    mode,
                    orig_start: c.start_frame,
                    orig_end: c.end_frame,
                    press_x: pos.x,
                });
            }
            ed.selected_fx = Some(sel);
            ed.fx_target_env = sel.target == FxTarget::Environment;
            ed.selected_clip_idx = None;
            ed.selected_key = None;
            fx_consumed = true;
        }
    }
    if let Some(d) = ed.fx_drag {
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let delta = ((pos.x - d.press_x) / px_per_frame).round() as i32;
                let max_total = ed.total_frames;
                let mut grow_to = 0;
                if let Some(list) = ed.fx_clips_mut(d.sel.target) {
                    if let Some(c) = list.iter_mut().find(|c| c.id == d.sel.clip_id) {
                        match d.mode {
                            FxDragMode::Move => {
                                let new_start = (d.orig_start + delta).max(1);
                                c.shift(new_start - c.start_frame);
                            }
                            FxDragMode::TrimLeft => {
                                c.start_frame = (d.orig_start + delta).clamp(1, c.end_frame - 1);
                            }
                            FxDragMode::TrimRight => {
                                c.end_frame = (d.orig_end + delta).clamp(c.start_frame + 1, 5000);
                            }
                        }
                        grow_to = c.end_frame + 10;
                    }
                }
                ed.total_frames = max_total.max(grow_to);
            }
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)) {
            ed.fx_drag = None;
        }
    }
    let fx_dragging = audio_busy || fx_consumed || ed.fx_drag.is_some();

    // Snap a candidate frame to frame 1, playhead, or neighboring clip boundaries (unless Alt is held).
    let alt_held = ui.input(|i| i.modifiers.alt);
    let snap_thresh_f = (6.0 / px_per_frame).round().max(1.0) as i32;
    let snap_frame = |cand: i32, skip_idx: usize, clips: &[TimelineClip], playhead: i32| -> i32 {
        if alt_held {
            return cand;
        }
        let mut best = cand;
        let mut best_dist = snap_thresh_f + 1;
        let mut try_target = |t: i32| {
            let d = (cand - t).abs();
            if d < best_dist {
                best_dist = d;
                best = t;
            }
        };
        try_target(1);
        try_target(playhead);
        for (i, c) in clips.iter().enumerate() {
            if i == skip_idx {
                continue;
            }
            try_target(c.start_frame);
            try_target(c.end_frame);
        }
        best
    };

    // Hit-test keyframe diamonds/dots on active channel row, camera row, and light sub-row.
    let active_bone_frames = ed.channel_bone_frames(act);
    let active_xform_frames = ed.channel_transform_frames(act);
    let hit_test_key = |ed_ref: &EditorState, pos: Pos2| -> Option<SelectedEditorKey> {
        if pos.x < track_rect.left() - 6.0 || in_ruler(pos) {
            return None;
        }
        // Transform (movement) keys sit along the bottom edge of the active row.
        if (pos.y - (track1_y + track_h - 5.0)).abs() <= 7.0 {
            if let Some(&f) = active_xform_frames
                .iter()
                .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
            {
                return Some(SelectedEditorKey::Transform(f));
            }
        }
        if (pos.y - (track1_y + 5.0)).abs() <= 7.0 {
            if let Some(&f) = active_bone_frames
                .iter()
                .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
            {
                return Some(SelectedEditorKey::Bone(f));
            }
        }
        if (pos.y - light_key_y).abs() <= 6.0 {
            if let Some(&f) = ed_ref
                .light_keyframes
                .keys()
                .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
            {
                return Some(SelectedEditorKey::Light(f));
            }
        }
        if pos.y >= camera_y - 2.0 && pos.y <= camera_y + base_h + 2.0 {
            if let Some(&f) = ed_ref
                .camera_keyframes
                .keys()
                .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
            {
                return Some(SelectedEditorKey::Camera(f));
            }
        }
        None
    };

    // Begin drag: ruler scrub, keyframe, clip left-trim, right-trim, move-body, or playhead scrub.
    if !fx_dragging && response.drag_started_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
        let press = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| response.interact_pointer_pos());
        if let Some(pos) = press {
            let mut hit = TimelineDrag::None;
            if in_ruler(pos) {
                if pos.x >= track_rect.left() {
                    ed.selected_key = None;
                    hit = TimelineDrag::Scrub;
                    ed.current_frame = x_to_frame(pos.x).round();
                    ed.playing = false;
                }
            } else if let Some(k) = hit_test_key(ed, pos) {
                ed.selected_key = Some(k);
                ed.selected_clip_idx = None;
                hit = TimelineDrag::MoveKey(k);
            } else {
                for &(idx, c_rect) in clip_rects.iter().rev() {
                    if c_rect.contains(pos) && pos.x >= track_rect.left() {
                        ed.selected_clip_idx = Some(idx);
                        ed.selected_key = None;
                        let c = &ed.clips[idx];
                        if c_rect.width() >= 18.0 && pos.x <= c_rect.left() + handle_w {
                            hit = TimelineDrag::TrimLeft {
                                idx,
                                orig_start: c.start_frame,
                                orig_offset: c.source_offset_frames,
                                press_x: pos.x,
                            };
                        } else if c_rect.width() >= 18.0 && pos.x >= c_rect.right() - handle_w {
                            hit = TimelineDrag::TrimRight {
                                idx,
                                orig_end: c.end_frame,
                                press_x: pos.x,
                            };
                        } else {
                            hit = TimelineDrag::MoveClip {
                                idx,
                                orig_start: c.start_frame,
                                orig_end: c.end_frame,
                                press_x: pos.x,
                            };
                        }
                        break;
                    }
                }
            }
            if hit == TimelineDrag::None && pos.x >= track_rect.left() {
                ed.selected_key = None;
                hit = TimelineDrag::Scrub;
                ed.current_frame = x_to_frame(pos.x).round();
                ed.playing = false;
            }
            ed.timeline_drag = hit;
        }
    }

    // Update active drag.
    if !fx_dragging && response.dragged_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
        if let Some(pos) = response.interact_pointer_pos() {
            let playhead = ed.current_frame.round() as i32;
            match ed.timeline_drag {
                TimelineDrag::Scrub | TimelineDrag::None => {
                    if pos.x >= track_rect.left() {
                        ed.current_frame = x_to_frame(pos.x).round();
                        ed.playing = false;
                    }
                }
                TimelineDrag::MoveKey(k) => {
                    let max_f = ed.total_frames.max(30);
                    let new_f = x_to_frame(pos.x).round().clamp(1.0, max_f as f32) as i32;
                    let updated = ed.move_timeline_key(k, new_f);
                    ed.selected_key = Some(updated);
                    ed.timeline_drag = TimelineDrag::MoveKey(updated);
                    ed.current_frame = new_f as f32;
                    ed.playing = false;
                }
                TimelineDrag::MoveClip {
                    idx,
                    orig_start,
                    orig_end,
                    press_x,
                } => {
                    if idx < ed.clips.len() {
                        let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                        let len = (orig_end - orig_start).max(1);
                        let raw_start = (orig_start + delta).max(1);
                        let s_left = snap_frame(raw_start, idx, &ed.clips, playhead);
                        let s_right = snap_frame(raw_start + len, idx, &ed.clips, playhead) - len;
                        let snapped_start = if (s_left - raw_start).abs() <= (s_right - raw_start).abs() {
                            s_left
                        } else {
                            s_right
                        }
                        .max(1);
                        ed.clips[idx].start_frame = snapped_start;
                        ed.clips[idx].end_frame = snapped_start + len;
                        ed.total_frames = ed.total_frames.max(ed.clips[idx].end_frame + 10);
                    }
                }
                TimelineDrag::TrimLeft {
                    idx,
                    orig_start,
                    orig_offset,
                    press_x,
                } => {
                    if idx < ed.clips.len() {
                        let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                        let max_start = (ed.clips[idx].end_frame - 1).max(1);
                        let raw_start = (orig_start + delta).clamp(1, max_start);
                        let snapped = snap_frame(raw_start, idx, &ed.clips, playhead).clamp(1, max_start);
                        let applied_delta = snapped - orig_start;
                        ed.clips[idx].start_frame = snapped;
                        ed.clips[idx].source_offset_frames = (orig_offset + applied_delta as f32).max(0.0);
                    }
                }
                TimelineDrag::TrimRight {
                    idx,
                    orig_end,
                    press_x,
                } => {
                    if idx < ed.clips.len() {
                        let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                        let min_end = ed.clips[idx].start_frame + 1;
                        let raw_end = (orig_end + delta).clamp(min_end, 5000);
                        let snapped = snap_frame(raw_end, idx, &ed.clips, playhead).clamp(min_end, 5000);
                        ed.clips[idx].end_frame = snapped;
                        ed.total_frames = ed.total_frames.max(snapped + 10);
                    }
                }
            }
        }
    }

    if response.drag_stopped() || !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)) {
        ed.timeline_drag = TimelineDrag::None;
    }

    // Clicks on effect clips / the environment lane select them for the Effects panel.
    let mut fx_click = audio_busy;
    if !audio_busy && response.clicked_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
        if let Some(pos) = response.interact_pointer_pos() {
            if in_ruler(pos) {
                if pos.x >= track_rect.left() {
                    ed.current_frame = x_to_frame(pos.x).round();
                    ed.playing = false;
                }
                fx_click = true;
            } else if let Some((sel, _)) = fx_hit(pos) {
                ed.selected_fx = Some(sel);
                ed.selected_clip_idx = None;
                ed.selected_key = None;
                ed.fx_target_env = sel.target == FxTarget::Environment;
                if let FxTarget::Channel(id) = sel.target {
                    if let Some(ci) = ed.channels.iter().position(|c| c.id == id) {
                        if ci != ed.active_channel {
                            action = EditorAction::SwitchChannel(ci);
                        }
                    }
                }
                if pos.x >= track_rect.left() {
                    ed.current_frame = x_to_frame(pos.x).round();
                    ed.playing = false;
                }
                fx_click = true;
            } else if pos.y >= env.y && pos.y <= env.bottom && pos.x >= track_rect.left() {
                ed.fx_target_env = true;
                ed.selected_fx = None;
                ed.current_frame = x_to_frame(pos.x).round();
                ed.playing = false;
                fx_click = true;
            } else if pos.y >= layout.channels.first().map(|r| r.y).unwrap_or(env.y) && pos.y < env.y {
                ed.fx_target_env = false;
                ed.selected_fx = None;
            }
        }
    }

    // Single click: select clip if hit AND place playhead so user can press S / Split right there.
    if !fx_click && response.clicked_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
        if let Some(pos) = response.interact_pointer_pos() {
            // Clicking an INACTIVE channel's row switches to that channel so
            // its clips become editable (multi-model workflow).
            let mut switched = false;
            if n_ch > 1 && pos.x >= track_rect.left() {
                for (ci, row) in layout.channels.iter().enumerate() {
                    if ci == ed.active_channel {
                        continue;
                    }
                    if pos.y >= row.y && pos.y <= row.bottom {
                        action = EditorAction::SwitchChannel(ci);
                        switched = true;
                        break;
                    }
                }
            }
            if !switched {
                if let Some(k) = hit_test_key(ed, pos) {
                    let kf = match k {
                        SelectedEditorKey::Bone(f)
                        | SelectedEditorKey::Camera(f)
                        | SelectedEditorKey::Light(f)
                        | SelectedEditorKey::Transform(f) => f,
                    };
                    ed.selected_key = Some(k);
                    ed.selected_clip_idx = None;
                    ed.current_frame = kf as f32;
                    ed.playing = false;
                } else if pos.x >= track_rect.left() {
                    ed.selected_key = None;
                    for &(idx, c_rect) in clip_rects.iter().rev() {
                        if c_rect.contains(pos) {
                            ed.selected_clip_idx = Some(idx);
                            break;
                        }
                    }
                    ed.current_frame = x_to_frame(pos.x).round();
                    ed.playing = false;
                }
            }
        }
    }

    // Right-click on a clip selects it & positions playhead for quick context actions.
    if response.secondary_clicked() && track_rect.width() > 10.0 {
        if let Some(pos) = response.interact_pointer_pos() {
            if !in_ruler(pos) && pos.x >= track_rect.left() {
                for &(idx, c_rect) in clip_rects.iter().rev() {
                    if c_rect.contains(pos) {
                        ed.selected_clip_idx = Some(idx);
                        ed.current_frame = x_to_frame(pos.x).round();
                        ed.playing = false;
                        break;
                    }
                }
            }
        }
    }
    if response.secondary_clicked() {
        if let Some((sel, _)) = response.interact_pointer_pos().and_then(&fx_hit) {
            ed.selected_fx = Some(sel);
            ed.fx_target_env = sel.target == FxTarget::Environment;
        }
    }
    response.context_menu(|ui| {
        let ctx = ui.ctx().clone();
        if ui.add(icons::button(&ctx, Icon::Key, &i18n.t("ed_xform_key_btn"))).clicked() {
            ed.key_active_transform();
            ui.close_menu();
        }
        if let Some(target) = ed.current_fx_target() {
            ui.menu_button(i18n.t("mfx_add_menu"), |ui| {
                for k in FxKind::ALL {
                    if ui.button(i18n.t(k.i18n_key())).clicked() {
                        ed.add_fx_clip(target, k, fps);
                        ed.sub_tab = EditorSubTab::Effects;
                        ed.tool_panel_open = true;
                        ui.close_menu();
                    }
                }
            });
        }
        if ed.selected_fx.is_some() {
            let f_now = ed.current_frame.round() as i32;
            if ui.button(i18n.t("mfx_key_here")).clicked() {
                if let Some(c) = ed.selected_fx_clip_mut() {
                    let v = c.value_at(f_now as f32);
                    c.keys.insert(f_now, v);
                }
                ui.close_menu();
            }
            if ui.add(icons::button(&ctx, Icon::Delete, &i18n.t("mfx_delete"))).clicked() {
                ed.delete_selected_fx();
                ui.close_menu();
            }
            ui.separator();
        }
        let f_int = ed.current_frame.round() as i32;
        let can_split = ed.splittable_clip_at(f_int).is_some();
        if ui
            .add_enabled(can_split, icons::button(&ctx, Icon::ContentCut, &i18n.t("ed_split_clip")))
            .clicked()
        {
            ed.split_clip_at_playhead();
            ui.close_menu();
        }
        if let Some(sel_idx) = ed.selected_clip_idx {
            if sel_idx < ed.clips.len() {
                if ui.add(icons::button(&ctx, Icon::ContentCopy, &i18n.t("ed_duplicate_clip"))).clicked() {
                    ed.duplicate_clip(sel_idx);
                    ui.close_menu();
                }
                if ui.add(icons::button(&ctx, Icon::Delete, &i18n.t("ed_remove_clip"))).clicked() {
                    ed.delete_clip(sel_idx);
                    ui.close_menu();
                }
            }
        }
    });

    // Recompute clip rects after any drag update so visual feedback is zero-latency.
    let clip_rects = build_clip_rects(&ed.clips);

    // Hover cursor feedback for keyframes (Grab), clip body (Grab), and left/right trim edges (ResizeHorizontal).
    let mut hovered_clip: Option<usize> = None;
    match ed.timeline_drag {
        TimelineDrag::TrimLeft { .. } | TimelineDrag::TrimRight { .. } => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        TimelineDrag::MoveClip { .. } | TimelineDrag::MoveKey(_) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        _ if ed.fx_drag.is_some() => {
            let resize = ed.fx_drag.map(|d| d.mode != FxDragMode::Move).unwrap_or(false);
            ui.ctx().set_cursor_icon(if resize { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::Grabbing });
        }
        _ => {
            let hover = response.hover_pos().filter(|p| !in_ruler(*p) && p.x >= track_rect.left());
            if let Some((_, r)) = hover.and_then(&fx_hit) {
                let hp = hover.unwrap_or_default();
                if r.width() >= 16.0 && (hp.x <= r.left() + 5.0 || hp.x >= r.right() - 5.0) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                } else {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
            } else if let Some(hp) = hover {
                if hit_test_key(ed, hp).is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                } else {
                    for &(idx, c_rect) in clip_rects.iter().rev() {
                        if c_rect.contains(hp) {
                            hovered_clip = Some(idx);
                            if c_rect.width() >= 18.0
                                && (hp.x <= c_rect.left() + handle_w || hp.x >= c_rect.right() - handle_w)
                            {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            } else {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                            }
                            break;
                        }
                    }
                }
            }
        }
    }

    // ── Painting ──
    let painter = ui.painter_at(visible);
    painter.rect_filled(rect, Rounding::ZERO, theme::BG_DARK());

    // Vertical grid lines at the ruler ticks.
    let step = tick_step(px_per_frame, 64.0);
    let first_tick = ((tv.start / step as f32).floor() as i32).max(0) * step;
    let grid_col = theme::BORDER_SUBTLE().linear_multiply(0.7);
    let mut tick = first_tick;
    while (tick as f32) <= tv.end() + step as f32 {
        let x = frame_to_x(tick.max(1) as f32);
        if x >= track_rect.left() && x <= track_rect.right() {
            painter.line_segment(
                [Pos2::new(x, visible.top()), Pos2::new(x, visible.bottom())],
                Stroke::new(1.0_f32, grid_col),
            );
        }
        tick += step;
    }

    let row_bg = theme::BG_CARD();
    let row_bg_active = theme::BG_WIDGET();
    let lane_rect = |y: f32, h: f32| Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + h));

    // ── Per-channel clip rows ──
    for (ci, row) in layout.channels.iter().copied().enumerate() {
        if row.bottom < visible.top() || row.y > visible.bottom() {
            continue;
        }
        let y = row.y;
        let rh = row.h;
        let color = EditorState::channel_color(ci);
        let is_active = ci == ed.active_channel;
        let ch_visible = ed.channels.get(ci).map(|c| c.visible).unwrap_or(true);
        let fade = if ch_visible { 1.0 } else { 0.45 };
        painter.rect_filled(lane_rect(y, rh), Rounding::same(4.0), if is_active { row_bg_active } else { row_bg });
        if is_active {
            painter.rect_stroke(lane_rect(y, rh), Rounding::same(4.0), Stroke::new(1.0_f32, color.linear_multiply(0.7)));
        }

        // Clips for this channel. The active channel draws its editable clip
        // rects (with selection/hover); inactive channels draw read-only.
        if is_active {
            for &(idx, c_rect) in &clip_rects {
                let clip = &ed.clips[idx];
                let is_sel = ed.selected_clip_idx == Some(idx);
                let is_hov = hovered_clip == Some(idx);
                let fill = if is_sel {
                    theme::ACCENT_BLUE()
                } else if is_hov {
                    color.linear_multiply(0.95 * fade)
                } else {
                    color.linear_multiply(0.8 * fade)
                };
                painter.rect_filled(c_rect, Rounding::same(4.0), fill);
                let border_col = if is_sel {
                    Color32::WHITE.linear_multiply(0.85)
                } else {
                    Color32::WHITE.linear_multiply(0.35)
                };
                painter.rect_stroke(c_rect, Rounding::same(4.0), Stroke::new(1.0_f32, border_col));

                // Trim handle grips on selected or hovered clips.
                if (is_sel || is_hov) && c_rect.width() >= 18.0 {
                    let grip_col = Color32::WHITE.linear_multiply(0.75);
                    let gy0 = c_rect.top() + 4.0;
                    let gy1 = c_rect.bottom() - 4.0;
                    painter.line_segment(
                        [Pos2::new(c_rect.left() + 3.5, gy0), Pos2::new(c_rect.left() + 3.5, gy1)],
                        Stroke::new(2.0_f32, grip_col),
                    );
                    painter.line_segment(
                        [Pos2::new(c_rect.right() - 3.5, gy0), Pos2::new(c_rect.right() - 3.5, gy1)],
                        Stroke::new(2.0_f32, grip_col),
                    );
                }

                let short = clip.anim.rsplit('/').next().unwrap_or(&clip.anim);
                let label = if clip.source_offset_frames >= 0.5 {
                    format!("{} (+{:.0}f)", short, clip.source_offset_frames)
                } else {
                    short.to_string()
                };
                let clip_painter = ui.painter_at(c_rect.shrink2(Vec2::new(4.0, 0.0)).intersect(visible));
                clip_painter.text(
                    Pos2::new(c_rect.left().max(track_rect.left()) + 7.0, c_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    crate::theme::font_compact(),
                    Color32::WHITE,
                );
            }
        } else {
            // Read-only clips for inactive channels.
            for clip in ed.channel_clips(ci) {
                let x0 = frame_to_x(clip.start_frame as f32);
                let x1 = frame_to_x(clip.end_frame as f32).max(x0 + 8.0);
                let c_rect = Rect::from_min_max(Pos2::new(x0, y + 2.0), Pos2::new(x1, y + rh - 2.0));
                painter.rect_filled(c_rect, Rounding::same(4.0), color.linear_multiply(0.42 * fade));
                painter.rect_stroke(c_rect, Rounding::same(4.0), Stroke::new(1.0_f32, color.linear_multiply(0.6 * fade)));
                let short = clip.anim.rsplit('/').next().unwrap_or(&clip.anim);
                let clip_painter = ui.painter_at(c_rect.shrink2(Vec2::new(4.0, 0.0)).intersect(visible));
                clip_painter.text(
                    Pos2::new(c_rect.left().max(track_rect.left()) + 7.0, c_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    short,
                    crate::theme::font_compact(),
                    Color32::WHITE.linear_multiply(0.85),
                );
            }
        }

        // Bone keyframes for THIS channel, overlaid along the row's top edge.
        let key_y = y + 5.0;
        for f in ed.channel_bone_frames(ci) {
            let x = frame_to_x(f as f32);
            if is_active {
                let is_sel_k = ed.selected_key == Some(SelectedEditorKey::Bone(f));
                draw_diamond(&painter, x, key_y, if is_sel_k { Color32::WHITE } else { color });
                if is_sel_k {
                    painter.circle_stroke(Pos2::new(x, key_y), 7.5, Stroke::new(1.5_f32, theme::ACCENT_AMBER()));
                }
            } else {
                painter.circle_filled(Pos2::new(x, key_y), 2.5, color.linear_multiply(0.75));
            }
        }

        // Transform (movement) keys for THIS channel along the row's bottom edge.
        let xkey_y = y + rh - 5.0;
        let xform_frames = ed.channel_transform_frames(ci);
        if xform_frames.len() >= 2 {
            let x0 = frame_to_x(*xform_frames.first().unwrap_or(&1) as f32);
            let x1 = frame_to_x(*xform_frames.last().unwrap_or(&1) as f32);
            painter.line_segment(
                [Pos2::new(x0, xkey_y), Pos2::new(x1, xkey_y)],
                Stroke::new(1.0_f32, Color32::from_rgb(90, 200, 230).linear_multiply(if is_active { 0.7 } else { 0.35 })),
            );
        }
        for f in xform_frames {
            let x = frame_to_x(f as f32);
            let sq = Rect::from_center_size(Pos2::new(x, xkey_y), Vec2::splat(if is_active { 7.0 } else { 5.0 }));
            let is_sel_k = is_active && ed.selected_key == Some(SelectedEditorKey::Transform(f));
            let fill = if is_sel_k {
                Color32::WHITE
            } else if is_active {
                Color32::from_rgb(90, 200, 230)
            } else {
                Color32::from_rgb(90, 200, 230).linear_multiply(0.6)
            };
            painter.rect_filled(sq, Rounding::same(1.0), fill);
            if is_active {
                painter.rect_stroke(sq, Rounding::same(1.0), Stroke::new(1.0_f32, Color32::BLACK));
            }
            if is_sel_k {
                painter.circle_stroke(Pos2::new(x, xkey_y), 7.5, Stroke::new(1.5_f32, theme::ACCENT_AMBER()));
            }
        }

        // FX lane for this model (hidden while the channel is collapsed).
        if row.fx_h > 0.0 {
            if let Some(ch) = ed.channels.get(ci) {
                draw_fx_lane(
                    ui,
                    &painter,
                    rect,
                    track_rect,
                    row.fx_y,
                    row.fx_h,
                    color,
                    &ch.fx_clips,
                    FxTarget::Channel(ch.id),
                    ed.selected_fx,
                    !ed.fx_target_env && is_active,
                    &frame_to_x,
                    i18n,
                );
            }
        }
    }

    // ── Environment lane: the 3D map / image background + its FX lane ──
    {
        let env_col = Color32::from_rgb(64, 150, 160);
        let row = lane_rect(env.y, env.h);
        painter.rect_filled(row, Rounding::same(4.0), row_bg);
        let bg_name = ed
            .bg_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map(|s| s.trim_end_matches(".gltf").to_string());
        let label = match (ed.bg_kind, bg_name) {
            (BackgroundKind::Env3D, Some(n)) => Some(format!("{} · {}", i18n.t("ed_env_map"), n)),
            (BackgroundKind::Image, Some(n)) => Some(format!("{} · {}", i18n.t("ed_env_image"), n)),
            _ => None,
        };
        match label {
            Some(text) => {
                let bar = row.shrink2(Vec2::new(0.0, 2.0));
                painter.rect_filled(bar, Rounding::same(4.0), env_col.linear_multiply(if ed.fx_target_env { 0.85 } else { 0.6 }));
                if ed.fx_target_env {
                    painter.rect_stroke(bar, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::WHITE.linear_multiply(0.8)));
                }
                painter.text(
                    Pos2::new(bar.left() + 7.0, bar.center().y),
                    egui::Align2::LEFT_CENTER,
                    text,
                    crate::theme::font_compact(),
                    Color32::WHITE,
                );
            }
            None => {
                painter.text(
                    Pos2::new(row.left() + 7.0, row.center().y),
                    egui::Align2::LEFT_CENTER,
                    i18n.t("ed_env_none"),
                    crate::theme::font_compact(),
                    theme::TEXT_MUTED(),
                );
            }
        }
        draw_fx_lane(
            ui,
            &painter,
            rect,
            track_rect,
            env.fx_y,
            env.fx_h,
            env_col,
            &ed.env_fx_clips,
            FxTarget::Environment,
            ed.selected_fx,
            ed.fx_target_env,
            &frame_to_x,
            i18n,
        );
    }

    // ── Shared Camera + Particle tracks below the channel rows ──
    for y in [camera_y, particle_y] {
        painter.rect_filled(lane_rect(y, base_h), Rounding::same(4.0), row_bg);
    }

    // Camera Keyframe Diamonds (shared, green)
    for &f in ed.camera_keyframes.keys() {
        let cx = frame_to_x(f as f32);
        let is_sel_k = ed.selected_key == Some(SelectedEditorKey::Camera(f));
        draw_diamond(&painter, cx, cam_key_y, if is_sel_k { Color32::WHITE } else { theme::ACCENT_GREEN() });
        if is_sel_k {
            painter.circle_stroke(Pos2::new(cx, cam_key_y), 7.5, Stroke::new(1.5_f32, theme::ACCENT_GREEN()));
        }
    }
    // Light keyframes share the camera track, drawn as amber dots below the camera keys.
    for &f in ed.light_keyframes.keys() {
        let cx = frame_to_x(f as f32);
        let is_sel_k = ed.selected_key == Some(SelectedEditorKey::Light(f));
        painter.circle_filled(
            Pos2::new(cx, light_key_y),
            if is_sel_k { 4.2 } else { 3.0 },
            if is_sel_k { Color32::WHITE } else { theme::ACCENT_AMBER() },
        );
        if is_sel_k {
            painter.circle_stroke(Pos2::new(cx, light_key_y), 6.5, Stroke::new(1.5_f32, theme::ACCENT_AMBER()));
        }
    }

    // Particle Emitters (shared)
    for pt in particles {
        if !pt.enabled {
            continue;
        }
        let x0 = frame_to_x(pt.start_frame as f32);
        let x1 = frame_to_x(pt.end_frame as f32).max(x0 + 8.0);
        let p_rect = Rect::from_min_max(Pos2::new(x0, particle_y + 3.0), Pos2::new(x1, particle_y + base_h - 3.0));
        let col = if pt.vpk_path.is_some() {
            Color32::from_rgb(138, 72, 194)
        } else {
            Color32::from_rgb(56, 148, 128)
        };
        painter.rect_filled(p_rect, Rounding::same(4.0), col);
        painter.rect_stroke(p_rect, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::WHITE.linear_multiply(0.3)));
        ui.painter_at(p_rect.intersect(visible)).text(
            Pos2::new(p_rect.left().max(track_rect.left()) + 6.0, p_rect.center().y),
            egui::Align2::LEFT_CENTER,
            &pt.name,
            crate::theme::font_compact(),
            Color32::WHITE,
        );
    }

    super::audio_track::paint(ui, ed, layout, &tv, track_rect, visible, &crate::audio::project_root(), fps as f32);

    // Playhead line through the rows.
    let playhead_col = Color32::from_rgb(245, 95, 75);
    let px = frame_to_x(ed.current_frame);
    if px >= track_rect.left() && px <= track_rect.right() {
        painter.line_segment(
            [Pos2::new(px, ruler_rect.bottom()), Pos2::new(px, visible.bottom())],
            Stroke::new(2.0_f32, playhead_col),
        );
    }

    // ── Track headers (left column, painted over any clip overflow) ──
    let a = draw_track_headers(ui, ed, i18n, rect, track_rect.left(), ruler_rect.bottom(), layout);
    if !matches!(a, EditorAction::None) {
        action = a;
    }

    // ── Sticky ruler (painted last so rows scrolled underneath stay hidden) ──
    let ruler_painter = ui.painter_at(ruler_rect);
    ruler_painter.rect_filled(ruler_rect, Rounding::ZERO, theme::BG_PANEL());
    ruler_painter.line_segment(
        [Pos2::new(ruler_rect.left(), ruler_rect.bottom()), Pos2::new(ruler_rect.right(), ruler_rect.bottom())],
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE()),
    );
    let tick_area = Rect::from_min_max(Pos2::new(track_rect.left(), ruler_rect.top()), ruler_rect.max);
    let tick_painter = ui.painter_at(tick_area);
    let minor = (step / 5).max(1);
    let mut f = ((tv.start / minor as f32).floor() as i32).max(0) * minor;
    while (f as f32) <= tv.end() + minor as f32 {
        let x = frame_to_x(f.max(1) as f32);
        let major = f % step == 0;
        let h = if major { 9.0 } else { 4.0 };
        tick_painter.line_segment(
            [Pos2::new(x, ruler_rect.bottom() - h), Pos2::new(x, ruler_rect.bottom())],
            Stroke::new(1.0_f32, if major { theme::TEXT_MUTED() } else { theme::BORDER_SUBTLE() }),
        );
        if major {
            tick_painter.text(
                Pos2::new(x + 3.0, ruler_rect.top() + 2.0),
                egui::Align2::LEFT_TOP,
                format!("{}", f.max(1)),
                crate::theme::font_mono_compact(),
                theme::TEXT_MUTED(),
            );
        }
        f += minor;
    }
    // Playhead marker with the current frame number.
    if px >= track_rect.left() - 1.0 && px <= track_rect.right() + 1.0 {
        let label = format!("{}", ed.current_frame.round() as i32);
        let galley = ui.painter().layout_no_wrap(label, crate::theme::font_mono_compact(), Color32::WHITE);
        let w = galley.size().x + 10.0;
        let tag = Rect::from_center_size(Pos2::new(px, ruler_rect.center().y), Vec2::new(w, RULER_H - 6.0));
        tick_painter.rect_filled(tag, Rounding::same(4.0), playhead_col);
        tick_painter.galley(tag.center() - galley.size() * 0.5, galley, Color32::WHITE);
    }
    // Corner above the header column: add channel + fold all.
    let corner = Rect::from_min_max(ruler_rect.min, Pos2::new(track_rect.left() - 2.0, ruler_rect.bottom()));
    let a = draw_header_corner(ui, ed, i18n, corner);
    if !matches!(a, EditorAction::None) {
        action = a;
    }

    action
}

pub(super) fn draw_diamond(painter: &egui::Painter, x: f32, cy: f32, color: Color32) {
    let r = 5.5_f32;
    let pts = vec![
        Pos2::new(x, cy - r),
        Pos2::new(x + r, cy),
        Pos2::new(x, cy + r),
        Pos2::new(x - r, cy),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        color,
        Stroke::new(1.0_f32, Color32::WHITE),
    ));
}

/// Draw one FX lane (label + background + effect clips with their keys).
#[allow(clippy::too_many_arguments)]
fn draw_fx_lane(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    track_rect: Rect,
    y: f32,
    h: f32,
    owner_col: Color32,
    clips: &[FxClip],
    target: FxTarget,
    selected: Option<FxSel>,
    lane_active: bool,
    frame_to_x: &dyn Fn(f32) -> f32,
    i18n: &I18n,
) {
    let _ = rect;
    let lane = Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + h));
    painter.rect_filled(lane, Rounding::same(3.0), Color32::from_rgb(19, 21, 28));
    if lane_active {
        painter.rect_stroke(lane, Rounding::same(3.0), Stroke::new(1.0_f32, owner_col.linear_multiply(0.45)));
    }
    for c in clips {
        let x0 = frame_to_x(c.start_frame as f32);
        let x1 = frame_to_x(c.end_frame as f32).max(x0 + 8.0);
        let r = Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1, y + h - 1.0));
        let [cr, cg, cb] = c.kind.color();
        let mut fill = Color32::from_rgb(cr, cg, cb);
        if !c.enabled {
            fill = fill.linear_multiply(0.3);
        }
        let is_sel = selected == Some(FxSel { target, clip_id: c.id });
        painter.rect_filled(r, Rounding::same(3.0), fill.linear_multiply(0.85));
        painter.rect_stroke(
            r,
            Rounding::same(3.0),
            Stroke::new(
                if is_sel { 1.5_f32 } else { 1.0 },
                if is_sel { theme::ACCENT_AMBER() } else { Color32::WHITE.linear_multiply(0.3) },
            ),
        );
        let label = if c.keys.is_empty() {
            format!("{} {:+.2}", i18n.t(c.kind.i18n_key()), c.value)
        } else {
            format!("{} · {}k", i18n.t(c.kind.i18n_key()), c.keys.len())
        };
        ui.painter_at(r.shrink2(Vec2::new(3.0, 0.0))).text(
            Pos2::new(r.left() + 5.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            crate::theme::font_compact(),
            Color32::BLACK,
        );
        for &kf in c.keys.keys() {
            let kx = frame_to_x(kf as f32);
            if kx >= r.left() - 1.0 && kx <= r.right() + 1.0 {
                painter.circle_filled(Pos2::new(kx, r.center().y), 2.6, Color32::WHITE);
                painter.circle_stroke(Pos2::new(kx, r.center().y), 2.6, Stroke::new(1.0_f32, Color32::BLACK));
            }
        }
    }
}

