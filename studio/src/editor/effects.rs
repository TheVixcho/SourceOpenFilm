//! Per-model timeline effects (Editor → Effects + timeline "FX" lanes).
//!
//! Each model channel — and the 3D environment — owns a list of [`FxClip`]s.
//! A clip applies one color effect (exposure, contrast, …) to that model only,
//! between its start and end frame, with an optional value keyframe curve.
//! Whole-frame video effects live on the Color page instead.

use crate::viewport3d::ModelFx;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FxKind {
    Exposure,
    Contrast,
    Saturation,
    Temperature,
    Hue,
    Tint,
}

impl FxKind {
    pub const ALL: [FxKind; 6] = [
        FxKind::Exposure,
        FxKind::Contrast,
        FxKind::Saturation,
        FxKind::Temperature,
        FxKind::Hue,
        FxKind::Tint,
    ];

    pub fn i18n_key(self) -> &'static str {
        match self {
            FxKind::Exposure => "mfx_exposure",
            FxKind::Contrast => "mfx_contrast",
            FxKind::Saturation => "mfx_saturation",
            FxKind::Temperature => "mfx_temperature",
            FxKind::Hue => "mfx_hue",
            FxKind::Tint => "mfx_tint",
        }
    }

    /// Value that leaves the model unchanged.
    pub fn neutral(self) -> f32 {
        match self {
            FxKind::Contrast | FxKind::Saturation => 1.0,
            _ => 0.0,
        }
    }

    /// Sensible starting value for a freshly added clip.
    pub fn default_value(self) -> f32 {
        match self {
            FxKind::Exposure => 0.5,
            FxKind::Contrast => 1.2,
            FxKind::Saturation => 1.3,
            FxKind::Temperature => 0.4,
            FxKind::Hue => 30.0,
            FxKind::Tint => 0.5,
        }
    }

    pub fn range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            FxKind::Exposure => -4.0..=4.0,
            FxKind::Contrast | FxKind::Saturation => 0.0..=2.5,
            FxKind::Temperature => -1.0..=1.0,
            FxKind::Hue => -180.0..=180.0,
            FxKind::Tint => 0.0..=1.0,
        }
    }

    /// Lane color for the timeline bar.
    pub fn color(self) -> [u8; 3] {
        match self {
            FxKind::Exposure => [214, 178, 72],
            FxKind::Contrast => [150, 150, 165],
            FxKind::Saturation => [196, 92, 170],
            FxKind::Temperature => [222, 120, 64],
            FxKind::Hue => [96, 170, 220],
            FxKind::Tint => [110, 190, 120],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FxClip {
    pub id: u64,
    pub kind: FxKind,
    pub start_frame: i32,
    pub end_frame: i32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Constant value used when `keys` is empty.
    pub value: f32,
    /// Tint color (only used by [`FxKind::Tint`]).
    #[serde(default = "default_tint")]
    pub color: [f32; 3],
    /// Absolute timeline frame -> value. Linear interpolation, held outside the keys.
    #[serde(default)]
    pub keys: BTreeMap<i32, f32>,
}

fn default_true() -> bool {
    true
}

fn default_tint() -> [f32; 3] {
    [1.0, 0.55, 0.3]
}

impl FxClip {
    pub fn new(id: u64, kind: FxKind, start_frame: i32, end_frame: i32) -> Self {
        Self {
            id,
            kind,
            start_frame,
            end_frame: end_frame.max(start_frame + 1),
            enabled: true,
            value: kind.default_value(),
            color: default_tint(),
            keys: BTreeMap::new(),
        }
    }

    pub fn covers(&self, frame: f32) -> bool {
        frame >= self.start_frame as f32 && frame <= self.end_frame as f32
    }

    /// Effect value at `frame` (keys if any, otherwise the constant value).
    pub fn value_at(&self, frame: f32) -> f32 {
        if self.keys.is_empty() {
            return self.value;
        }
        let mut prev: Option<(i32, f32)> = None;
        for (&f, &v) in &self.keys {
            if (f as f32) >= frame {
                return match prev {
                    None => v,
                    Some((pf, pv)) => {
                        let t = (frame - pf as f32) / (f - pf).max(1) as f32;
                        pv + (v - pv) * t.clamp(0.0, 1.0)
                    }
                };
            }
            prev = Some((f, v));
        }
        prev.map(|(_, v)| v).unwrap_or(self.value)
    }

    /// Move the clip (and its keys) by `delta` frames.
    pub fn shift(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        self.start_frame += delta;
        self.end_frame += delta;
        self.keys = self.keys.iter().map(|(f, v)| (f + delta, *v)).collect();
    }

    /// Set the value at `frame`: updates the key there when the clip is keyed,
    /// otherwise the constant value.
    pub fn set_value_at(&mut self, frame: i32, v: f32) {
        if self.keys.is_empty() {
            self.value = v;
        } else {
            self.keys.insert(frame, v);
        }
    }
}

/// Combine every enabled clip covering `frame` into one [`ModelFx`].
pub fn eval_fx(clips: &[FxClip], frame: f32) -> ModelFx {
    let mut fx = ModelFx::default();
    let mut contrast = 1.0;
    let mut saturation = 1.0;
    for c in clips.iter().filter(|c| c.enabled && c.covers(frame)) {
        let v = c.value_at(frame);
        match c.kind {
            FxKind::Exposure => fx.exposure += v,
            FxKind::Contrast => contrast *= v.max(0.0),
            FxKind::Saturation => saturation *= v.max(0.0),
            FxKind::Temperature => fx.temperature += v,
            FxKind::Hue => fx.hue += v,
            FxKind::Tint if v > 0.0 => {
                fx.tint = c.color;
                fx.tint_strength = v.min(1.0);
            }
            FxKind::Tint => {}
        }
    }
    fx.contrast = contrast - 1.0;
    fx.saturation = saturation - 1.0;
    fx
}

/// Which lane an effect clip lives on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FxTarget {
    Channel(u64),
    Environment,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FxSel {
    pub target: FxTarget,
    pub clip_id: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FxDragMode {
    Move,
    TrimLeft,
    TrimRight,
}

/// Active drag of an effect clip on the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FxDrag {
    pub sel: FxSel,
    pub mode: FxDragMode,
    pub orig_start: i32,
    pub orig_end: i32,
    pub press_x: f32,
}

impl super::EditorState {
    pub fn fx_clips(&self, target: FxTarget) -> &[FxClip] {
        match target {
            FxTarget::Environment => &self.env_fx_clips,
            FxTarget::Channel(id) => self
                .channels
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.fx_clips.as_slice())
                .unwrap_or(&[]),
        }
    }

    pub fn fx_clips_mut(&mut self, target: FxTarget) -> Option<&mut Vec<FxClip>> {
        match target {
            FxTarget::Environment => Some(&mut self.env_fx_clips),
            FxTarget::Channel(id) => self.channels.iter_mut().find(|c| c.id == id).map(|c| &mut c.fx_clips),
        }
    }

    pub fn selected_fx_clip_mut(&mut self) -> Option<&mut FxClip> {
        let sel = self.selected_fx?;
        self.fx_clips_mut(sel.target)?.iter_mut().find(|c| c.id == sel.clip_id)
    }

    /// Target the Effects panel edits: the environment or the active model.
    pub fn current_fx_target(&self) -> Option<FxTarget> {
        if self.fx_target_env {
            Some(FxTarget::Environment)
        } else {
            self.active_channel_id().map(FxTarget::Channel)
        }
    }

    /// Add an effect clip at the playhead on `target` and select it.
    pub fn add_fx_clip(&mut self, target: FxTarget, kind: FxKind, fps: u32) -> Option<u64> {
        let start = (self.current_frame.round() as i32).max(1);
        let len = (fps.max(1) as i32 * 2).max(24);
        let end = (start + len).min(self.total_frames.max(start + 1));
        let id = self.next_fx_id.max(1);
        self.next_fx_id = id + 1;
        self.fx_clips_mut(target)?.push(FxClip::new(id, kind, start, end));
        self.selected_fx = Some(FxSel { target, clip_id: id });
        self.selected_clip_idx = None;
        self.selected_key = None;
        Some(id)
    }

    pub fn delete_selected_fx(&mut self) -> bool {
        let Some(sel) = self.selected_fx.take() else {
            return false;
        };
        if let Some(list) = self.fx_clips_mut(sel.target) {
            let before = list.len();
            list.retain(|c| c.id != sel.clip_id);
            return list.len() != before;
        }
        false
    }

    /// Keep `next_fx_id` above every loaded clip id.
    pub fn reseed_fx_ids(&mut self) {
        let max_id = self
            .channels
            .iter()
            .flat_map(|c| c.fx_clips.iter())
            .chain(self.env_fx_clips.iter())
            .map(|c| c.id)
            .max()
            .unwrap_or(0);
        self.next_fx_id = self.next_fx_id.max(max_id + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_only_applies_inside_its_range() {
        let c = FxClip::new(1, FxKind::Exposure, 10, 20);
        assert_eq!(eval_fx(&[c.clone()], 5.0), ModelFx::default());
        assert!((eval_fx(&[c], 15.0).exposure - 0.5).abs() < 1e-6);
    }

    #[test]
    fn keys_interpolate_linearly_and_hold_at_ends() {
        let mut c = FxClip::new(1, FxKind::Exposure, 1, 100);
        c.keys.insert(10, 0.0);
        c.keys.insert(20, 2.0);
        assert!((c.value_at(5.0) - 0.0).abs() < 1e-6);
        assert!((c.value_at(15.0) - 1.0).abs() < 1e-6);
        assert!((c.value_at(50.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn multiplicative_kinds_combine_and_neutral_is_identity() {
        let mut a = FxClip::new(1, FxKind::Saturation, 1, 10);
        a.value = 0.5;
        let mut b = FxClip::new(2, FxKind::Saturation, 1, 10);
        b.value = 2.0;
        assert!(eval_fx(&[a, b], 5.0).saturation.abs() < 1e-6);
        for k in FxKind::ALL {
            let mut c = FxClip::new(3, k, 1, 10);
            c.value = k.neutral();
            assert!(eval_fx(&[c], 5.0).is_identity(), "{k:?}");
        }
    }

    #[test]
    fn disabled_clip_is_ignored_and_shift_moves_keys() {
        let mut c = FxClip::new(1, FxKind::Hue, 1, 10);
        c.enabled = false;
        assert!(eval_fx(&[c.clone()], 5.0).is_identity());
        c.keys.insert(5, 10.0);
        c.shift(3);
        assert_eq!((c.start_frame, c.end_frame), (4, 13));
        assert_eq!(c.keys.keys().copied().collect::<Vec<_>>(), vec![8]);
    }
}
