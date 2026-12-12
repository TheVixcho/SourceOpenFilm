//! Per-model transform keyframes (position / rotation / scale over time).
//!
//! A model with keys follows the interpolated path during playback, scrubbing,
//! the Color page and Export. While the playhead is parked the user can move the
//! model freely and store the new placement with "Key" (or Auto-key), e.g. to
//! make a running character actually travel across the set.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyEase {
    /// Constant speed (good for walks / runs).
    #[default]
    Linear,
    /// Ease in & out (starts and stops softly).
    Smooth,
    /// Hold this key until the next one (a cut / teleport).
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformKey {
    pub pos: [f32; 3],
    pub rot_deg: [f32; 3],
    pub scale: f32,
    /// Interpolation of the segment that STARTS at this key.
    #[serde(default)]
    pub ease: KeyEase,
}

impl TransformKey {
    pub fn approx_eq(&self, pos: [f32; 3], rot: [f32; 3], scale: f32) -> bool {
        let close = |a: f32, b: f32, eps: f32| (a - b).abs() <= eps;
        (0..3).all(|i| close(self.pos[i], pos[i], 1e-4) && close(self.rot_deg[i], rot[i], 1e-3))
            && close(self.scale, scale, 1e-5)
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Interpolated transform at `frame` (held before the first / after the last key).
pub fn eval_transform(keys: &BTreeMap<i32, TransformKey>, frame: f32) -> Option<TransformKey> {
    let (&first_f, first) = keys.iter().next()?;
    if frame <= first_f as f32 {
        return Some(*first);
    }
    let mut prev: Option<(i32, &TransformKey)> = None;
    for (&f, k) in keys {
        if f as f32 >= frame {
            if (f as f32 - frame).abs() < 1e-4 {
                return Some(*k);
            }
            let (pf, pk) = prev?;
            let raw = ((frame - pf as f32) / (f - pf).max(1) as f32).clamp(0.0, 1.0);
            let t = match pk.ease {
                KeyEase::Linear => raw,
                KeyEase::Smooth => raw * raw * (3.0 - 2.0 * raw),
                KeyEase::Hold => 0.0,
            };
            let mut out = *pk;
            for i in 0..3 {
                out.pos[i] = lerp(pk.pos[i], k.pos[i], t);
                out.rot_deg[i] = lerp(pk.rot_deg[i], k.rot_deg[i], t);
            }
            out.scale = lerp(pk.scale, k.scale, t);
            return Some(out);
        }
        prev = Some((f, k));
    }
    prev.map(|(_, k)| *k)
}

impl super::EditorState {
    fn active_keys(&self) -> Option<&BTreeMap<i32, TransformKey>> {
        self.channels.get(self.active_channel).map(|c| &c.transform_keys)
    }

    fn active_keys_mut(&mut self) -> Option<&mut BTreeMap<i32, TransformKey>> {
        let idx = self.active_channel;
        self.channels.get_mut(idx).map(|c| &mut c.transform_keys)
    }

    /// Frames of transform keys on channel `ci` (for the timeline).
    pub fn channel_transform_frames(&self, ci: usize) -> Vec<i32> {
        self.channels.get(ci).map(|c| c.transform_keys.keys().copied().collect()).unwrap_or_default()
    }

    pub fn active_has_transform_key_at(&self, frame: i32) -> bool {
        self.active_keys().map(|k| k.contains_key(&frame)).unwrap_or(false)
    }

    pub fn active_transform_key_count(&self) -> usize {
        self.active_keys().map(|k| k.len()).unwrap_or(0)
    }

    /// Store the active model's current placement as a key at the playhead.
    pub fn key_active_transform(&mut self) {
        let f = (self.current_frame.round() as i32).max(1);
        let (pos, rot_deg, scale) = (self.char_pos, self.char_rot_deg, self.char_scale);
        if let Some(keys) = self.active_keys_mut() {
            let ease = keys.get(&f).map(|k| k.ease).unwrap_or_default();
            keys.insert(f, TransformKey { pos, rot_deg, scale, ease });
        }
        self.selected_key = Some(super::SelectedEditorKey::Transform(f));
    }

    pub fn set_active_key_ease(&mut self, frame: i32, ease: KeyEase) {
        if let Some(k) = self.active_keys_mut().and_then(|k| k.get_mut(&frame)) {
            k.ease = ease;
        }
    }

    pub fn active_key_ease(&self, frame: i32) -> Option<KeyEase> {
        self.active_keys().and_then(|k| k.get(&frame)).map(|k| k.ease)
    }

    pub fn clear_active_transform_keys(&mut self) {
        if let Some(k) = self.active_keys_mut() {
            k.clear();
        }
    }

    pub(super) fn remove_active_transform_key(&mut self, frame: i32) -> bool {
        self.active_keys_mut().map(|k| k.remove(&frame).is_some()).unwrap_or(false)
    }

    /// Move a key; `back` returns to `from`, and what it lands on is returned.
    pub(super) fn move_active_transform_key(&mut self, from: i32, to: i32, back: Option<TransformKey>) -> Option<TransformKey> {
        if from == to {
            return None;
        }
        self.active_keys_mut().and_then(|keys| super::lift_entry(keys, from, to, back))
    }

    /// True when the active model was moved away from its keyed path at the
    /// parked playhead (the move will be lost on the next frame unless keyed).
    pub fn active_transform_unkeyed_change(&self) -> bool {
        let Some(keys) = self.active_keys().filter(|k| !k.is_empty()) else {
            return false;
        };
        eval_transform(keys, self.current_frame)
            .map(|t| !t.approx_eq(self.char_pos, self.char_rot_deg, self.char_scale))
            .unwrap_or(false)
    }

    /// Drive every keyed model along its path. The active model only follows
    /// when the frame changed (playback / scrub / export) so manual edits while
    /// parked are possible; Auto-key stores those edits immediately.
    pub(super) fn apply_transform_keys(&mut self) {
        let fi = self.current_frame.round() as i32;
        let frame_moved = self.playing || fi != self.last_xform_frame;
        self.last_xform_frame = fi;
        let f = self.current_frame;
        let active = self.active_channel;
        for (i, ch) in self.channels.iter_mut().enumerate() {
            if i == active || ch.follow_env {
                continue;
            }
            if let Some(t) = eval_transform(&ch.transform_keys, f) {
                ch.char_pos = t.pos;
                ch.char_rot_deg = t.rot_deg;
                ch.char_scale = t.scale;
            }
        }
        let Some(ch) = self.channels.get(active) else { return };
        if ch.follow_env {
            return;
        }
        let Some(t) = eval_transform(&ch.transform_keys, f) else { return };
        if frame_moved {
            self.char_pos = t.pos;
            self.char_rot_deg = t.rot_deg;
            self.char_scale = t.scale;
        } else if self.auto_key_transform && !t.approx_eq(self.char_pos, self.char_rot_deg, self.char_scale) {
            self.key_active_transform();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(x: f32, ease: KeyEase) -> TransformKey {
        TransformKey { pos: [x, 0.0, 0.0], rot_deg: [0.0, x * 10.0, 0.0], scale: 1.0, ease }
    }

    #[test]
    fn linear_path_between_keys_and_held_outside() {
        let mut k = BTreeMap::new();
        k.insert(10, key(0.0, KeyEase::Linear));
        k.insert(30, key(4.0, KeyEase::Linear));
        assert_eq!(eval_transform(&k, 1.0).unwrap().pos[0], 0.0);
        let mid = eval_transform(&k, 20.0).unwrap();
        assert!((mid.pos[0] - 2.0).abs() < 1e-5);
        assert!((mid.rot_deg[1] - 20.0).abs() < 1e-4);
        assert_eq!(eval_transform(&k, 99.0).unwrap().pos[0], 4.0);
        assert!(eval_transform(&BTreeMap::new(), 5.0).is_none());
    }

    #[test]
    fn smooth_and_hold_easing() {
        let mut k = BTreeMap::new();
        k.insert(0, key(0.0, KeyEase::Smooth));
        k.insert(10, key(10.0, KeyEase::Hold));
        k.insert(20, key(20.0, KeyEase::Linear));
        // Smooth: slower than linear near the start, exact at the middle.
        assert!(eval_transform(&k, 2.0).unwrap().pos[0] < 2.0);
        assert!((eval_transform(&k, 5.0).unwrap().pos[0] - 5.0).abs() < 1e-4);
        // Hold: stays on the key until the next one.
        assert_eq!(eval_transform(&k, 19.0).unwrap().pos[0], 10.0);
        assert_eq!(eval_transform(&k, 20.0).unwrap().pos[0], 20.0);
    }

    #[test]
    fn playhead_drives_model_but_parked_edits_stick_and_autokey_records() {
        let mut ed = super::super::EditorState::default();
        if ed.channels.is_empty() {
            ed.add_channel();
        }
        ed.current_frame = 1.0;
        ed.char_pos = [0.0, 0.0, 0.0];
        ed.key_active_transform();
        ed.current_frame = 21.0;
        ed.char_pos = [10.0, 0.0, 0.0];
        ed.key_active_transform();

        // Scrub to the middle: the model follows the path.
        ed.current_frame = 11.0;
        ed.apply_transform_keys();
        assert!((ed.char_pos[0] - 5.0).abs() < 1e-4);

        // Parked: a manual move is kept (not snapped back) and flagged as unkeyed.
        ed.char_pos[2] = 3.0;
        ed.apply_transform_keys();
        assert_eq!(ed.char_pos[2], 3.0);
        assert!(ed.active_transform_unkeyed_change());

        // Auto-key stores it at the playhead.
        ed.auto_key_transform = true;
        ed.apply_transform_keys();
        assert!(ed.active_has_transform_key_at(11));
        assert!(!ed.active_transform_unkeyed_change());
        assert_eq!(ed.active_transform_key_count(), 3);
    }
}
