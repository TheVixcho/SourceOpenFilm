//! "Smooth" for runs of consecutive keyframes.
//!
//! A *run* is a stretch where every frame from the first to the last carries a
//! key (the in-betweens the program made, or keys set one by one). When the
//! user then edits a key in the middle (pupils up instead of the half-way
//! look), the keys around it still describe the old motion. Smoothing rebuilds
//! those in-between keys so the motion passes through the edited key: the first
//! key, the last key and every key the user changed stay as they are (the
//! anchors), and the keys between anchors are recomputed from them.
//!
//! Which keys were edited is read from the data: a key that sticks out from the
//! line between its two neighbours is an edit. Pure data in, pure data out; the
//! dopesheet only decides where to offer it.

use super::*;
use std::ops::RangeInclusive;

/// Shortest run offered: a first key, one in between, and a last key.
pub(super) const MIN_RUN: i32 = 3;

/// A key value seen as a list of numbers, so one filter serves every track.
pub(super) trait Channels: Copy {
    fn to_channels(&self) -> Vec<f32>;
    fn set_channels(&mut self, v: &[f32]);
}

impl Channels for BonePoseDelta {
    fn to_channels(&self) -> Vec<f32> {
        self.rot_deg.iter().chain(self.pos_offset.iter()).copied().collect()
    }
    fn set_channels(&mut self, v: &[f32]) {
        self.rot_deg.copy_from_slice(&v[..3]);
        self.pos_offset.copy_from_slice(&v[3..6]);
    }
}

macro_rules! facial_channels {
    ($($f:ident),* $(,)?) => {
        impl Channels for FacialPose {
            fn to_channels(&self) -> Vec<f32> {
                vec![$(self.$f),*]
            }
            fn set_channels(&mut self, v: &[f32]) {
                let mut it = v.iter().copied();
                $(self.$f = it.next().unwrap_or(self.$f);)*
            }
        }
    };
}

facial_channels!(
    smile, mouth_open, mouth_pucker, brow_raise, brow_angry, brow_sad, blink_l, blink_r, eye_wide, squint, cheek_puff,
    sneer, eye_gaze_x, eye_gaze_y, smile_l, smile_r, brow_l, brow_r, jaw_shift, mouth_shift, upper_lip_up, lower_lip_dn,
);

/// Maximal stretches of consecutive frames with at least `MIN_RUN` frames,
/// as `(first, last)`. Only frames inside `within` count.
pub(super) fn runs(frames: impl IntoIterator<Item = i32>, within: RangeInclusive<i32>) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let mut cur: Option<(i32, i32)> = None;
    for f in frames.into_iter().filter(|f| within.contains(f)) {
        cur = match cur {
            Some((a, b)) if f == b + 1 => Some((a, f)),
            Some((a, b)) => {
                if b - a + 1 >= MIN_RUN {
                    out.push((a, b));
                }
                Some((f, f))
            }
            None => Some((f, f)),
        };
    }
    if let Some((a, b)) = cur {
        if b - a + 1 >= MIN_RUN {
            out.push((a, b));
        }
    }
    out
}

/// A key sticking out by less than this share of the track's overall range is
/// treated as part of the old motion, not as an edit.
const EDIT_THRESHOLD: f32 = 0.06;

/// Indices (into `rows`) of the keys that were edited by hand: local peaks of
/// the distance to the line between their neighbours, above the threshold.
fn edited_rows(rows: &[Vec<f32>]) -> Vec<usize> {
    let n = rows.len();
    let channels = rows.first().map_or(0, |r| r.len());
    let span = (0..channels)
        .map(|c| {
            let (lo, hi) = rows.iter().fold((f32::MAX, f32::MIN), |(lo, hi), r| (lo.min(r[c]), hi.max(r[c])));
            hi - lo
        })
        .fold(0.0f32, f32::max);
    let tol = (span * EDIT_THRESHOLD).max(1e-4);
    let bump: Vec<f32> = (0..n)
        .map(|i| {
            if i == 0 || i + 1 == n {
                return 0.0;
            }
            (0..channels).map(|c| (rows[i][c] - 0.5 * (rows[i - 1][c] + rows[i + 1][c])).abs()).fold(0.0, f32::max)
        })
        .collect();
    (1..n.saturating_sub(1))
        .filter(|&i| bump[i] > tol && bump[i] > bump[i - 1] && bump[i] >= bump[i + 1])
        .collect()
}

/// Values at `frames` of the curve through `anchors` (`(frame, value)`, ascending).
/// Monotone cubic (Fritsch-Butland) so it never overshoots an anchor, with zero
/// slope at both ends like the game's eased keys; or straight lines when `linear`.
fn curve_through(anchors: &[(f32, f32)], frames: &[f32], linear: bool) -> Vec<f32> {
    let k = anchors.len();
    let h: Vec<f32> = anchors.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let d: Vec<f32> = anchors.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0)).collect();
    let mut m = vec![0.0f32; k];
    for i in 1..k.saturating_sub(1) {
        if d[i - 1] * d[i] > 0.0 {
            m[i] = 3.0 * (h[i - 1] + h[i]) / ((2.0 * h[i] + h[i - 1]) / d[i - 1] + (h[i] + 2.0 * h[i - 1]) / d[i]);
        }
    }
    frames
        .iter()
        .map(|&x| {
            let i = (0..k - 1).rev().find(|&i| anchors[i].0 <= x).unwrap_or(0);
            let t = ((x - anchors[i].0) / h[i]).clamp(0.0, 1.0);
            if linear {
                return anchors[i].1 + (anchors[i + 1].1 - anchors[i].1) * t;
            }
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * anchors[i].1
                + (t3 - 2.0 * t2 + t) * h[i] * m[i]
                + (-2.0 * t3 + 3.0 * t2) * anchors[i + 1].1
                + (t3 - t2) * h[i] * m[i + 1]
        })
        .collect()
}

/// Rebuilds the in-between keys of every run of `track` inside `span`.
/// The ends, the hand-edited keys and `pinned` (when no key was edited, the key
/// under the playhead) stay; the rest follow the curve through them.
/// Returns whether anything was rebuilt.
pub(super) fn smooth_track<T: Channels>(
    track: &mut BTreeMap<i32, T>,
    span: RangeInclusive<i32>,
    pinned: Option<i32>,
    linear: bool,
) -> bool {
    let found = runs(track.keys().copied(), span);
    for &(a, b) in &found {
        let frames: Vec<i32> = (a..=b).collect();
        let mut rows: Vec<Vec<f32>> = frames.iter().filter_map(|f| track.get(f)).map(|k| k.to_channels()).collect();
        let mut anchors: Vec<usize> = std::iter::once(0).chain(edited_rows(&rows)).chain([rows.len() - 1]).collect();
        if anchors.len() == 2 {
            if let Some(i) = pinned.and_then(|p| frames.iter().position(|&f| f == p)).filter(|&i| i > 0 && i + 1 < rows.len()) {
                anchors.insert(1, i);
            }
        }
        let xs: Vec<f32> = frames.iter().map(|&f| f as f32).collect();
        for c in 0..rows[0].len() {
            let pts: Vec<(f32, f32)> = anchors.iter().map(|&i| (xs[i], rows[i][c])).collect();
            let vals = curve_through(&pts, &xs, linear);
            for (i, v) in vals.into_iter().enumerate() {
                if !anchors.contains(&i) {
                    rows[i][c] = v;
                }
            }
        }
        for (f, row) in frames.iter().zip(&rows) {
            if let Some(k) = track.get_mut(f) {
                k.set_channels(row);
            }
        }
    }
    !found.is_empty()
}

/// Where the dopesheet offers the button.
#[derive(Clone, Debug, PartialEq)]
pub enum SmoothTarget {
    /// Every track within the span (the summary row).
    All,
    Facial,
    Bone(String),
}

impl AnimatorState {
    /// Rebuilds the in-between keys of `target` inside `a..=b`. Returns whether any track changed.
    pub fn smooth_keys(&mut self, target: &SmoothTarget, a: i32, b: i32) -> bool {
        let span = a..=b;
        let pinned = Some(self.current_frame.round() as i32);
        let linear = self.easing == AnimEasing::Linear;
        let mut changed = false;
        if matches!(target, SmoothTarget::All | SmoothTarget::Facial) {
            changed |= smooth_track(&mut self.facial_keyframes, span.clone(), pinned, linear);
        }
        for (name, track) in self.bone_keyframes.iter_mut() {
            let wanted = match target {
                SmoothTarget::All => true,
                SmoothTarget::Facial => false,
                SmoothTarget::Bone(b) => b == name,
            };
            if wanted {
                changed |= smooth_track(track, span.clone(), pinned, linear);
            }
        }
        changed
    }

    /// The runs worth offering "Smooth" on, per target.
    pub fn smooth_runs(&self, target: &SmoothTarget) -> Vec<(i32, i32)> {
        let all = i32::MIN..=i32::MAX;
        match target {
            SmoothTarget::Facial => runs(self.facial_keyframes.keys().copied(), all),
            SmoothTarget::Bone(name) => self
                .bone_keyframes
                .get(name)
                .map(|t| runs(t.keys().copied(), all))
                .unwrap_or_default(),
            SmoothTarget::All => {
                let frames = self.all_keyed_frames();
                // Only where some track really is continuous, otherwise the button would do nothing.
                runs(frames, all.clone())
                    .into_iter()
                    .filter(|&(a, b)| {
                        let inside = a..=b;
                        !runs(self.facial_keyframes.keys().copied(), inside.clone()).is_empty()
                            || self
                                .bone_keyframes
                                .values()
                                .any(|t| !runs(t.keys().copied(), inside.clone()).is_empty())
                    })
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(x: f32) -> BonePoseDelta {
        BonePoseDelta { rot_deg: [x, 0.0, 0.0], pos_offset: [0.0, x * 0.1, 0.0] }
    }

    #[test]
    fn runs_need_every_frame_and_three_keys() {
        assert_eq!(runs([1, 2, 3, 4], 0..=99), vec![(1, 4)]);
        assert_eq!(runs([1, 2, 4, 5], 0..=99), Vec::<(i32, i32)>::new());
        assert_eq!(runs([1, 2, 3, 7, 8, 9, 10], 0..=99), vec![(1, 3), (7, 10)]);
        assert_eq!(runs([1, 2, 3, 4, 5], 2..=4), vec![(2, 4)]);
    }

    /// Pupils sweeping left -> right over 11 frames, as the program interpolates it.
    fn sweep() -> BTreeMap<i32, FacialPose> {
        let mut t = BTreeMap::new();
        for i in 0..=10 {
            let k = i as f32 / 10.0;
            let e = k * k * (3.0 - 2.0 * k);
            t.insert(i + 1, FacialPose { eye_gaze_x: -1.0 + 2.0 * e, ..Default::default() });
        }
        t
    }

    #[test]
    fn an_untouched_sweep_stays_a_sweep() {
        let mut t = sweep();
        let before = t.clone();
        assert!(smooth_track(&mut t, 1..=11, None, false));
        assert_eq!(t[&1], before[&1]);
        assert_eq!(t[&11], before[&11]);
        let xs: Vec<f32> = t.values().map(|p| p.eye_gaze_x).collect();
        assert!(xs.windows(2).all(|w| w[1] >= w[0]), "still monotone: {xs:?}");
        assert!(xs.iter().all(|x| (-1.0..=1.0).contains(x)));
    }

    #[test]
    fn keys_around_an_edited_key_follow_it() {
        let mut t = sweep();
        // The user keys the middle frame with the pupils up.
        t.get_mut(&6).unwrap().eye_gaze_y = 1.0;
        assert!(smooth_track(&mut t, 1..=11, None, false));
        // The edit, the ends and their x values are untouched.
        assert_eq!(t[&6].eye_gaze_y, 1.0);
        assert_eq!(t[&1].eye_gaze_y, 0.0);
        assert_eq!(t[&11].eye_gaze_y, 0.0);
        // The in-betweens now rise toward the edit and fall away from it.
        let ys: Vec<f32> = (1..=11).map(|f| t[&f].eye_gaze_y).collect();
        assert!(ys[1] > 0.0 && ys[3] > ys[1] && ys[5] == 1.0, "{ys:?}");
        assert!(ys[7] > ys[9] && ys[9] > 0.0, "{ys:?}");
        assert!(ys.iter().all(|y| (0.0..=1.0).contains(y)), "no overshoot: {ys:?}");
    }

    #[test]
    fn linear_easing_draws_straight_lines_between_anchors() {
        let mut t: BTreeMap<i32, BonePoseDelta> = BTreeMap::new();
        for (f, v) in [(1, 0.0), (2, 3.0), (3, 9.0), (4, 2.0), (5, 10.0)] {
            t.insert(f, bone(v));
        }
        assert!(smooth_track(&mut t, 1..=5, None, true));
        // Frame 4 sticks out the most, so it is the edit: it and the ends stay.
        assert_eq!(t[&1].rot_deg[0], 0.0);
        assert_eq!(t[&4].rot_deg[0], 2.0);
        assert_eq!(t[&5].rot_deg[0], 10.0);
        assert!((t[&2].rot_deg[0] - 2.0 / 3.0).abs() < 1e-4);
        assert!((t[&3].rot_deg[0] - 4.0 / 3.0).abs() < 1e-4);
    }

    #[test]
    fn the_key_under_the_playhead_anchors_a_run_with_no_visible_edit() {
        let mut t: BTreeMap<i32, BonePoseDelta> = BTreeMap::new();
        for f in 1..=5 {
            t.insert(f, bone(f as f32));
        }
        t.get_mut(&3).unwrap().rot_deg[0] = 3.0 + 0.01; // far below the edit threshold
        assert!(smooth_track(&mut t, 1..=5, Some(3), false));
        assert!((t[&3].rot_deg[0] - 3.01).abs() < 1e-6, "pinned key kept");
    }

    #[test]
    fn keys_outside_the_span_and_gapped_tracks_are_untouched() {
        let mut t: BTreeMap<i32, BonePoseDelta> = BTreeMap::new();
        for (f, v) in [(1, 0.0), (2, 9.0), (3, 0.0), (6, 5.0), (7, 5.0)] {
            t.insert(f, bone(v));
        }
        assert!(smooth_track(&mut t, 1..=3, None, false));
        assert_eq!(t[&6].rot_deg[0], 5.0);
        let mut gap: BTreeMap<i32, BonePoseDelta> = BTreeMap::new();
        gap.insert(1, bone(0.0));
        gap.insert(3, bone(9.0));
        assert!(!smooth_track(&mut gap, 1..=3, None, false));
        assert_eq!(gap[&3].rot_deg[0], 9.0);
    }

    #[test]
    fn facial_poses_rebuild_every_channel() {
        let mut t: BTreeMap<i32, FacialPose> = BTreeMap::new();
        for f in 1..=5 {
            t.insert(f, FacialPose::default());
        }
        t.insert(3, FacialPose { smile: 1.0, jaw_shift: 1.0, lower_lip_dn: 1.0, ..Default::default() });
        assert!(smooth_track(&mut t, 1..=5, None, false));
        let m = t[&2];
        assert!(m.smile > 0.0 && m.smile < 1.0);
        assert!(m.jaw_shift > 0.0 && m.lower_lip_dn > 0.0);
        assert_eq!(m.smile, m.lower_lip_dn);
    }

    #[test]
    fn summary_row_only_offers_spans_a_track_can_smooth() {
        let mut st = AnimatorState::default();
        // Frames 1..4 keyed, but spread over two bones with gaps: nothing continuous.
        st.bone_keyframes.entry("a".into()).or_default().extend([(1, bone(0.0)), (3, bone(1.0))]);
        st.bone_keyframes.entry("b".into()).or_default().extend([(2, bone(0.0)), (4, bone(1.0))]);
        assert!(st.smooth_runs(&SmoothTarget::All).is_empty());
        st.bone_keyframes.entry("a".into()).or_default().extend([(2, bone(5.0)), (4, bone(2.0))]);
        assert_eq!(st.smooth_runs(&SmoothTarget::All), vec![(1, 4)]);
        assert_eq!(st.smooth_runs(&SmoothTarget::Bone("a".into())), vec![(1, 4)]);
        assert!(st.smooth_runs(&SmoothTarget::Bone("b".into())).is_empty());
    }
}
