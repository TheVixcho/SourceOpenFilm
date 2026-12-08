//! Audio lanes of the Editor timeline: sound clips with their waveform, under
//! the particle track. Drag a clip to move it (also to another lane), drag its
//! edges to trim, drop a sound from a sound browser to add it, Delete removes
//! the selected clip. Playback lives in `crate::audio::engine`.

use super::timeline_view::{TimeView, TrackLayout};
use super::{EditorAction, EditorState};
use crate::audio::{AudioClip, PEAKS_PER_S};
use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use std::path::{Path, PathBuf};

/// What a sound browser drags onto the timeline: an extracted / imported file
/// or a VPK sound that still has to be extracted.
#[derive(Clone, Debug)]
pub enum SoundDrop {
    File(PathBuf),
    Vpk(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioDragMode {
    Move,
    TrimLeft,
    TrimRight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioDrag {
    pub id: u64,
    pub mode: AudioDragMode,
    pub orig_start: i32,
    pub orig_end: i32,
    pub orig_offset: f32,
    pub press_x: f32,
}

const EDGE: f32 = 6.0;

/// Identity colour of the audio lanes (header icon, clips, waveform).
pub fn audio_color() -> Color32 {
    theme::categorical(5)
}

/// Number of audio lanes to show (one empty lane is always available).
pub fn lane_count(ed: &EditorState) -> usize {
    ed.audio_clips.iter().map(|c| c.lane as usize + 1).max().unwrap_or(0).max(1)
}

fn overlaps(a: &AudioClip, start: i32, end: i32) -> bool {
    a.start_frame < end && start < a.end_frame
}

impl EditorState {
    /// Add a sound at `start_frame` on `lane` (or the first lane where it fits)
    /// and select it. `path` is stored project-relative when possible.
    pub fn add_audio_clip(&mut self, root: &Path, file: &Path, source_s: f32, start_frame: i32, lane: Option<u32>, fps: f32) -> u64 {
        let fps = fps.max(1.0);
        let start = start_frame.max(1);
        let len = ((source_s * fps).round() as i32).max(1);
        let end = start + len;
        let lane = lane.unwrap_or_else(|| {
            (0..).find(|l| !self.audio_clips.iter().any(|c| c.lane == *l && overlaps(c, start, end))).unwrap_or(0)
        });
        let id = self.next_audio_id.max(1);
        self.next_audio_id = id + 1;
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("audio").to_string();
        self.audio_clips.push(AudioClip {
            id,
            path: crate::audio::project_relative(root, file),
            name,
            start_frame: start,
            end_frame: end,
            offset_s: 0.0,
            source_s,
            gain: 1.0,
            muted: false,
            lane,
        });
        self.total_frames = self.total_frames.max(end + 10);
        self.select_audio(Some(id));
        id
    }

    pub fn select_audio(&mut self, id: Option<u64>) {
        self.selected_audio = id;
        if id.is_some() {
            self.selected_key = None;
            self.selected_clip_idx = None;
            self.selected_fx = None;
        }
    }

    pub fn delete_selected_audio(&mut self) {
        if let Some(id) = self.selected_audio.take() {
            self.audio_clips.retain(|c| c.id != id);
        }
    }

    pub fn audio_clip_mut(&mut self, id: u64) -> Option<&mut AudioClip> {
        self.audio_clips.iter_mut().find(|c| c.id == id)
    }
}

fn clip_rect(c: &AudioClip, layout: &TrackLayout, tv: &TimeView) -> Rect {
    let y = layout.audio_lane_y(c.lane as usize);
    let x0 = tv.frame_to_x(c.start_frame as f32);
    let x1 = tv.frame_to_x(c.end_frame as f32).max(x0 + 6.0);
    Rect::from_min_max(Pos2::new(x0, y + 2.0), Pos2::new(x1, y + layout.base_h - 2.0))
}

/// Mouse interaction on the audio lanes. Returns `true` when the pointer
/// action belongs to an audio clip (the other tracks then ignore it).
#[allow(clippy::too_many_arguments)]
pub fn interact(
    ui: &egui::Ui,
    ed: &mut EditorState,
    response: &egui::Response,
    layout: &TrackLayout,
    tv: &TimeView,
    track_left: f32,
    in_ruler: &dyn Fn(Pos2) -> bool,
    fps: f32,
    action: &mut EditorAction,
) -> bool {
    let hit = |ed: &EditorState, pos: Pos2| -> Option<(u64, Rect)> {
        if pos.x < track_left || in_ruler(pos) {
            return None;
        }
        ed.audio_clips
            .iter()
            .rev()
            .map(|c| (c.id, clip_rect(c, layout, tv)))
            .find(|(_, r)| r.expand(1.0).contains(pos))
    };
    let mut consumed = false;

    // Drop a sound from a browser.
    if let Some(drop) = response.dnd_release_payload::<SoundDrop>() {
        if let Some(pos) = response.hover_pos() {
            let frame = tv.x_to_frame(pos.x).round().max(1.0) as i32;
            let lane = layout.audio_lane_at(pos.y).map(|l| l as u32);
            *action = EditorAction::DropSound((*drop).clone(), frame, lane);
            return true;
        }
    }
    if response.dnd_hover_payload::<SoundDrop>().is_some() {
        if let Some(pos) = response.hover_pos() {
            let lane = layout.audio_lane_at(pos.y).unwrap_or(0);
            let y = layout.audio_lane_y(lane);
            let r = Rect::from_min_max(Pos2::new(track_left, y), Pos2::new(response.rect.right(), y + layout.base_h));
            ui.painter().rect_stroke(r, radius::SM, Stroke::new(1.5_f32, audio_color()));
            ui.painter().line_segment([Pos2::new(pos.x, y), Pos2::new(pos.x, y + layout.base_h)], Stroke::new(2.0_f32, theme::PLAYHEAD()));
        }
    }

    let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
    if response.drag_started_by(egui::PointerButton::Primary) {
        if let Some((id, r)) = press.and_then(|p| hit(ed, p)) {
            let pos = press.unwrap_or_default();
            let mode = if r.width() >= 18.0 && pos.x <= r.left() + EDGE {
                AudioDragMode::TrimLeft
            } else if r.width() >= 18.0 && pos.x >= r.right() - EDGE {
                AudioDragMode::TrimRight
            } else {
                AudioDragMode::Move
            };
            if let Some(c) = ed.audio_clips.iter().find(|c| c.id == id) {
                ed.audio_drag = Some(AudioDrag {
                    id,
                    mode,
                    orig_start: c.start_frame,
                    orig_end: c.end_frame,
                    orig_offset: c.offset_s,
                    press_x: pos.x,
                });
            }
            ed.select_audio(Some(id));
            consumed = true;
        }
    }
    if let Some(d) = ed.audio_drag {
        consumed = true;
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let delta = ((pos.x - d.press_x) / tv.px_per_frame()).round() as i32;
                let lane = layout.audio_lane_at(pos.y);
                let fps = fps.max(1.0);
                let alt = ui.input(|i| i.modifiers.alt);
                let playhead = ed.current_frame.round() as i32;
                let snap = |f: i32| if !alt && (f - playhead).abs() <= 3 { playhead } else { f };
                let mut grow_to = 0;
                if let Some(c) = ed.audio_clip_mut(d.id) {
                    match d.mode {
                        AudioDragMode::Move => {
                            let len = d.orig_end - d.orig_start;
                            c.start_frame = snap((d.orig_start + delta).max(1)).max(1);
                            c.end_frame = c.start_frame + len;
                            if let Some(l) = lane {
                                c.lane = l as u32;
                            }
                        }
                        AudioDragMode::TrimLeft => {
                            // Not before the file's start, and at least one frame long.
                            let min_start = d.orig_start - (d.orig_offset * fps).floor() as i32;
                            let s = snap(d.orig_start + delta).clamp(min_start.max(1), d.orig_end - 1);
                            c.offset_s = (d.orig_offset + (s - d.orig_start) as f32 / fps).max(0.0);
                            c.start_frame = s;
                        }
                        AudioDragMode::TrimRight => {
                            let max_end = c.start_frame + c.max_len_frames(fps);
                            c.end_frame = snap(d.orig_end + delta).clamp(c.start_frame + 1, max_end);
                        }
                    }
                    grow_to = c.end_frame + 10;
                }
                ed.total_frames = ed.total_frames.max(grow_to);
            }
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)) {
            ed.audio_drag = None;
        }
    }
    if response.clicked_by(egui::PointerButton::Primary) {
        match response.interact_pointer_pos().and_then(|p| hit(ed, p)) {
            Some((id, _)) => {
                ed.select_audio(Some(id));
                consumed = true;
            }
            None => ed.selected_audio = None,
        }
    }
    if response.secondary_clicked() {
        if let Some((id, _)) = response.interact_pointer_pos().and_then(|p| hit(ed, p)) {
            ed.select_audio(Some(id));
        }
    }
    consumed
}

/// Paint the audio lanes and their clips (waveform, name, trim handles).
pub fn paint(ui: &egui::Ui, ed: &EditorState, layout: &TrackLayout, tv: &TimeView, track_rect: Rect, visible: Rect, root: &Path, fps: f32) {
    let painter = ui.painter_at(track_rect.intersect(visible));
    for l in 0..layout.audio_lanes {
        let y = layout.audio_lane_y(l);
        let r = Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + layout.base_h));
        let bg = if l % 2 == 0 { theme::TRACK_BG_ALT() } else { theme::mix(theme::TRACK_BG_ALT(), theme::TRACK_BG(), 0.5) };
        painter.rect_filled(r, radius::SM, bg);
    }
    let base = audio_color();
    let fps = fps.max(1.0);
    let mut waiting = false;
    for c in &ed.audio_clips {
        let r = clip_rect(c, layout, tv);
        if !r.intersects(visible) {
            continue;
        }
        let sel = ed.selected_audio == Some(c.id);
        let col = if c.muted { theme::TEXT_FAINT() } else { base };
        painter.rect_filled(r, radius::SM, theme::mix(col, theme::TRACK_BG(), if c.muted { 0.7 } else { 0.5 }));
        // Waveform: one peak per pixel column.
        match crate::audio::info_async(&c.abs_path(root)) {
            Some(info) if !info.peaks.is_empty() => {
                let x0 = r.left().max(visible.left()).max(track_rect.left());
                let x1 = r.right().min(visible.right());
                let mid = r.center().y;
                let half = r.height() * 0.42;
                let wave = if c.muted { theme::TEXT_FAINT() } else { theme::mix(base, theme::TEXT_PRIMARY(), 0.4) };
                let mut x = x0;
                while x < x1 {
                    let t0 = c.offset_s + (tv.x_to_frame(x) - c.start_frame as f32) / fps;
                    let t1 = c.offset_s + (tv.x_to_frame(x + 1.0) - c.start_frame as f32) / fps;
                    let (b0, b1) = ((t0 * PEAKS_PER_S).max(0.0) as usize, (t1 * PEAKS_PER_S).max(0.0) as usize);
                    let peak = info.peaks.get(b0..=b1.min(info.peaks.len().saturating_sub(1)).max(b0)).map(|s| s.iter().cloned().fold(0.0, f32::max)).unwrap_or(0.0);
                    let h = (peak * c.gain.min(2.0)).min(1.0) * half;
                    if h > 0.3 {
                        painter.line_segment([Pos2::new(x, mid - h), Pos2::new(x, mid + h)], Stroke::new(1.0_f32, wave));
                    }
                    x += 1.0;
                }
            }
            Some(_) => {}
            None => waiting = true,
        }
        if sel {
            painter.rect_stroke(r.expand(1.0), radius::SM, Stroke::new(2.0_f32, theme::ACCENT()));
        } else {
            painter.rect_stroke(r, radius::SM, Stroke::new(1.0_f32, theme::with_alpha(col, 150)));
        }
        if sel && r.width() >= 18.0 {
            for x in [r.left() + 2.5, r.right() - 2.5] {
                painter.line_segment(
                    [Pos2::new(x, r.top() + space::XS), Pos2::new(x, r.bottom() - space::XS)],
                    Stroke::new(2.0_f32, theme::TEXT_PRIMARY()),
                );
            }
        }
        // Name (with a "muted" icon in front when the clip is muted).
        let clip_painter = ui.painter_at(r.intersect(visible));
        let mut tx = r.left().max(track_rect.left()) + space::XS + 2.0;
        let ty = r.top() + space::XXS;
        if c.muted {
            let tex = icons::texture(ui.ctx(), Icon::VolumeOff);
            let ir = Rect::from_min_size(Pos2::new(tx, ty), Vec2::splat(size::ICON * 0.8));
            clip_painter.image(tex.id(), ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), theme::TEXT_MUTED());
            tx = ir.right() + space::XS;
        }
        clip_painter.text(
            Pos2::new(tx, ty),
            egui::Align2::LEFT_TOP,
            &c.name,
            theme::font_compact(),
            if c.muted { theme::TEXT_MUTED() } else { theme::TEXT_PRIMARY() },
        );
    }
    if waiting {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_picks_a_free_lane_and_grows_timeline() {
        let mut ed = EditorState::default();
        let root = Path::new("/r");
        let a = ed.add_audio_clip(root, Path::new("/r/assets/sounds/a.mp3"), 2.0, 10, None, 30.0);
        let b = ed.add_audio_clip(root, Path::new("/r/assets/sounds/b.mp3"), 1.0, 30, None, 30.0);
        let c = ed.add_audio_clip(root, Path::new("/r/assets/sounds/c.mp3"), 1.0, 200, None, 30.0);
        let lane = |id| ed.audio_clips.iter().find(|x| x.id == id).unwrap().lane;
        assert_eq!((lane(a), lane(b), lane(c)), (0, 1, 0));
        assert_eq!(ed.audio_clips[0].path, "assets/sounds/a.mp3");
        assert_eq!(ed.audio_clips[0].end_frame, 70);
        assert!(ed.total_frames >= 240);
        assert_eq!(lane_count(&ed), 2);
        assert_eq!(ed.selected_audio, Some(c));
        ed.delete_selected_audio();
        assert_eq!(ed.audio_clips.len(), 2);
    }
}
