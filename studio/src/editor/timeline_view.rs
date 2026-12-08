//! Pure geometry for the Editor timeline (no egui state, unit-tested):
//!
//! * [`TimeView`]: horizontal mapping frame ↔ screen x, with zoom / pan.
//!   The stored view is `(start, len)` on `EditorState`; `len == 0` means
//!   "fit the whole timeline".
//! * [`layout_tracks`]: vertical layout of the track rows (per-channel height,
//!   collapsed channels, environment / camera / particle rows).

/// Smallest number of frames the view can zoom into.
pub const MIN_VIEW_FRAMES: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeView {
    /// First visible frame (≥ 1).
    pub start: f32,
    /// Visible frame span (> 0).
    pub len: f32,
    /// Screen x of `start`.
    pub left: f32,
    /// Width in points of the visible span.
    pub width: f32,
}

fn full_span(total_frames: f32) -> f32 {
    (total_frames - 1.0).max(1.0)
}

/// Clamp a stored `(start, len)` against the timeline length. `len <= 0` = fit.
pub fn resolve_view(start: f32, len: f32, total_frames: f32) -> (f32, f32) {
    let full = full_span(total_frames);
    let len = if len <= 0.0 { full } else { len.clamp(MIN_VIEW_FRAMES.min(full), full) };
    let start = start.clamp(1.0, (1.0 + full - len).max(1.0));
    (start, len)
}

/// Convert a resolved view back to what `EditorState` stores (fit → len 0).
fn store_view(start: f32, len: f32, total_frames: f32) -> (f32, f32) {
    if len >= full_span(total_frames) - 0.5 {
        (1.0, 0.0)
    } else {
        (start, len)
    }
}

impl TimeView {
    pub fn new(start: f32, len: f32, total_frames: f32, left: f32, width: f32) -> Self {
        let (start, len) = resolve_view(start, len, total_frames);
        Self { start, len, left, width: width.max(1.0) }
    }

    pub fn px_per_frame(&self) -> f32 {
        self.width / self.len
    }

    pub fn frame_to_x(&self, frame: f32) -> f32 {
        self.left + (frame - self.start) * self.px_per_frame()
    }

    pub fn x_to_frame(&self, x: f32) -> f32 {
        self.start + (x - self.left) / self.px_per_frame()
    }

    pub fn end(&self) -> f32 {
        self.start + self.len
    }
}

/// Zoom by `factor` (> 1 zooms in) keeping `anchor_frame` at the same screen x.
/// Returns the new stored `(start, len)`.
pub fn zoom_view(start: f32, len: f32, total_frames: f32, factor: f32, anchor_frame: f32) -> (f32, f32) {
    let (s, l) = resolve_view(start, len, total_frames);
    let full = full_span(total_frames);
    let new_len = (l / factor.max(0.01)).clamp(MIN_VIEW_FRAMES.min(full), full);
    let anchor = anchor_frame.clamp(s, s + l);
    let new_start = anchor - (anchor - s) * new_len / l;
    let (s2, l2) = resolve_view(new_start, new_len, total_frames);
    store_view(s2, l2, total_frames)
}

/// Shift the view by `delta_frames` (positive = later). Returns stored `(start, len)`.
pub fn pan_view(start: f32, len: f32, total_frames: f32, delta_frames: f32) -> (f32, f32) {
    let (s, l) = resolve_view(start, len, total_frames);
    let (s2, l2) = resolve_view(s + delta_frames, l, total_frames);
    store_view(s2, l2, total_frames)
}

/// Keep `frame` visible: if it left the view, page so it sits near the left edge.
/// Returns the new stored start (len unchanged).
pub fn follow_frame(start: f32, len: f32, total_frames: f32, frame: f32) -> f32 {
    if len <= 0.0 {
        return start;
    }
    let (s, l) = resolve_view(start, len, total_frames);
    if frame < s || frame > s + l {
        resolve_view(frame - l * 0.1, l, total_frames).0
    } else {
        s
    }
}

/// Ruler tick spacing in frames so that labels are at least `min_px` apart.
pub fn tick_step(px_per_frame: f32, min_px: f32) -> i32 {
    for s in [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1200, 3000] {
        if s as f32 * px_per_frame >= min_px {
            return s;
        }
    }
    6000
}

/// Default row height at zoom 1.0.
pub const BASE_TRACK_H: f32 = 28.0;
/// Height of a collapsed channel row, also the smallest row height (keeps the
/// header buttons usable).
pub const COLLAPSED_H: f32 = 24.0;
/// Gap between a clip row and its FX lane.
pub const GAP_FX: f32 = 2.0;
/// Gap between consecutive rows.
pub const GAP_ROW: f32 = 5.0;
pub const MIN_TRACK_SCALE: f32 = 0.6;
pub const MAX_TRACK_SCALE: f32 = 5.0;

/// Global row height for a track zoom factor.
pub fn track_height(zoom: f32) -> f32 {
    (BASE_TRACK_H * zoom).clamp(COLLAPSED_H, 96.0)
}

/// FX lane height for a global row height.
pub fn fx_height(track_h: f32) -> f32 {
    (track_h * 0.55).clamp(12.0, 30.0)
}

/// One row (clip row + optional FX lane underneath).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowGeom {
    pub y: f32,
    pub h: f32,
    pub fx_y: f32,
    /// 0 when the row has no FX lane (collapsed channel).
    pub fx_h: f32,
    /// Bottom of the row including its FX lane.
    pub bottom: f32,
}

impl RowGeom {
    fn new(y: f32, h: f32, fx_h: f32) -> Self {
        let fx_y = y + h + GAP_FX;
        let bottom = if fx_h > 0.0 { fx_y + fx_h } else { y + h };
        Self { y, h, fx_y, fx_h, bottom }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackLayout {
    pub channels: Vec<RowGeom>,
    pub env: RowGeom,
    pub camera_y: f32,
    pub particle_y: f32,
    /// First audio lane and the number of audio lanes (each `base_h` tall).
    pub audio_y: f32,
    pub audio_lanes: usize,
    /// Global row height (environment / camera / particles).
    pub base_h: f32,
    /// Bottom of the last row.
    pub bottom: f32,
}

/// Lay out every row starting at `top`. `channels` = `(track_scale, collapsed)`.
pub fn layout_tracks(top: f32, base_h: f32, channels: &[(f32, bool)], audio_lanes: usize) -> TrackLayout {
    let fx_h = fx_height(base_h);
    let mut y = top;
    let mut rows = Vec::with_capacity(channels.len());
    for &(scale, collapsed) in channels {
        let row = if collapsed {
            RowGeom::new(y, COLLAPSED_H, 0.0)
        } else {
            let h = (base_h * scale.clamp(MIN_TRACK_SCALE, MAX_TRACK_SCALE)).clamp(COLLAPSED_H, 240.0);
            RowGeom::new(y, h, fx_h)
        };
        y = row.bottom + GAP_ROW;
        rows.push(row);
    }
    let env = RowGeom::new(y, base_h, fx_h);
    let camera_y = env.bottom + GAP_ROW;
    let particle_y = camera_y + base_h + GAP_ROW;
    let audio_lanes = audio_lanes.max(1);
    let audio_y = particle_y + base_h + GAP_ROW;
    TrackLayout {
        channels: rows,
        env,
        camera_y,
        particle_y,
        audio_y,
        audio_lanes,
        base_h,
        bottom: audio_y + audio_lanes as f32 * (base_h + GAP_ROW) - GAP_ROW,
    }
}

impl TrackLayout {
    /// Top of audio lane `lane`.
    pub fn audio_lane_y(&self, lane: usize) -> f32 {
        self.audio_y + lane as f32 * (self.base_h + GAP_ROW)
    }

    /// Audio lane under screen `y` (clamped to the lanes, `None` above them).
    pub fn audio_lane_at(&self, y: f32) -> Option<usize> {
        if y < self.audio_y - GAP_ROW {
            return None;
        }
        Some((((y - self.audio_y) / (self.base_h + GAP_ROW)).floor().max(0.0) as usize).min(self.audio_lanes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_view_maps_first_and_last_frame_to_edges() {
        let v = TimeView::new(1.0, 0.0, 241.0, 100.0, 480.0);
        assert!((v.frame_to_x(1.0) - 100.0).abs() < 1e-3);
        assert!((v.frame_to_x(241.0) - 580.0).abs() < 1e-3);
        assert!((v.x_to_frame(v.frame_to_x(77.0)) - 77.0).abs() < 1e-3);
    }

    #[test]
    fn zoom_keeps_anchor_under_cursor_and_clamps() {
        let total = 241.0;
        let before = TimeView::new(1.0, 0.0, total, 0.0, 600.0);
        let anchor = 120.0;
        let x_before = before.frame_to_x(anchor);
        let (s, l) = zoom_view(1.0, 0.0, total, 2.0, anchor);
        assert!((l - 120.0).abs() < 1e-3);
        let after = TimeView::new(s, l, total, 0.0, 600.0);
        assert!((after.frame_to_x(anchor) - x_before).abs() < 1e-2);
        // Zooming far out returns to "fit".
        assert_eq!(zoom_view(s, l, total, 0.1, anchor), (1.0, 0.0));
        // Never below the minimum span.
        let (_, tiny) = zoom_view(1.0, 0.0, total, 1000.0, anchor);
        assert!((tiny - MIN_VIEW_FRAMES).abs() < 1e-3);
    }

    #[test]
    fn pan_is_clamped_to_timeline() {
        let (s, l) = pan_view(1.0, 60.0, 241.0, -50.0);
        assert_eq!((s, l), (1.0, 60.0));
        let (s, _) = pan_view(1.0, 60.0, 241.0, 1000.0);
        assert!((s - 181.0).abs() < 1e-3);
    }

    #[test]
    fn follow_pages_when_playhead_leaves_view() {
        assert_eq!(follow_frame(1.0, 60.0, 241.0, 30.0), 1.0);
        let s = follow_frame(1.0, 60.0, 241.0, 100.0);
        assert!(s > 1.0 && 100.0 >= s && 100.0 <= s + 60.0);
        assert_eq!(follow_frame(5.0, 0.0, 241.0, 200.0), 5.0);
    }

    #[test]
    fn tick_step_grows_with_zoom_out() {
        assert_eq!(tick_step(20.0, 60.0), 5);
        assert_eq!(tick_step(0.5, 60.0), 120);
    }

    #[test]
    fn layout_respects_collapse_and_scale() {
        let l = layout_tracks(0.0, 28.0, &[(1.0, false), (2.0, false), (1.0, true)], 2);
        assert_eq!(l.channels[0].h, 28.0);
        assert_eq!(l.channels[1].h, 56.0);
        assert_eq!(l.channels[2].h, COLLAPSED_H);
        assert_eq!(l.channels[2].fx_h, 0.0);
        assert_eq!(l.channels[2].bottom, l.channels[2].y + COLLAPSED_H);
        assert!(l.channels[1].y > l.channels[0].bottom);
        assert!(l.env.y > l.channels[2].bottom);
        assert!(l.particle_y > l.camera_y);
        assert!(l.audio_y > l.particle_y + 28.0);
        assert_eq!(l.bottom, l.audio_lane_y(1) + 28.0);
        assert_eq!(l.audio_lane_at(l.audio_lane_y(1) + 3.0), Some(1));
        assert_eq!(l.audio_lane_at(l.particle_y), None);
    }
}
