//! Live two-bone IK for Deadlock skeletons (arms and legs), evaluated on top of
//! the animation clip and the manual bone keys.
//!
//! Limb definitions follow deadlockrigs' `LIMB_DEFS` (tools/rig.py,
//! https://github.com/Sirsyorrz/deadlockrigs, GPL-3.0-or-later): legs are
//! `[front_|back_]leg_upper → leg_lower → ankle`, arms are
//! `arm_upper → arm_lower → hand`, each with an `_L` / `_R` suffix.
//!
//! An IK key stores, in model space: the target the hand / ankle reaches for,
//! the pole the elbow / knee points at, and the FK↔IK blend. The end bone keeps
//! the world orientation it had under FK.

use glam::{Mat4, Quat, Vec3};
use std::collections::{BTreeMap, HashMap};

/// One IK keyframe for a limb (model space, metres).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IkKey {
    pub target: [f32; 3],
    pub pole: [f32; 3],
    /// 0 = pure FK (animation), 1 = pure IK.
    pub blend: f32,
}

/// limb id (e.g. `arm_L`, `front_leg_R`) → frame → key.
pub type IkTracks = BTreeMap<String, BTreeMap<i32, IkKey>>;

/// A limb found in a skeleton: its id and the three chain node indices.
#[derive(Clone, Debug, PartialEq)]
pub struct Limb {
    pub id: String,
    pub upper: usize,
    pub lower: usize,
    pub end: usize,
}

/// `(id prefix, upper, lower, end)` without the side suffix.
const LIMB_DEFS: [(&str, &str, &str, &str); 4] = [
    ("leg", "leg_upper", "leg_lower", "ankle"),
    ("front_leg", "front_leg_upper", "front_leg_lower", "front_ankle"),
    ("back_leg", "back_leg_upper", "back_leg_lower", "back_ankle"),
    ("arm", "arm_upper", "arm_lower", "hand"),
];

/// Every IK-able limb present in a skeleton (`node_by_name`: bone name → node index).
pub fn find_limbs(node_by_name: &HashMap<String, usize>) -> Vec<Limb> {
    let mut out = Vec::new();
    for side in ["L", "R"] {
        for (id, a, b, c) in LIMB_DEFS {
            let get = |n: &str| node_by_name.get(&format!("{n}_{side}")).copied();
            if let (Some(upper), Some(lower), Some(end)) = (get(a), get(b), get(c)) {
                out.push(Limb { id: format!("{id}_{side}"), upper, lower, end });
            }
        }
    }
    out
}

/// Interpolated key at `frame` (linear; held before the first / after the last key).
pub fn eval_ik(track: &BTreeMap<i32, IkKey>, frame: f32) -> Option<IkKey> {
    let f = frame.floor() as i32;
    let prev = track.range(..=f).next_back();
    let next = track.range((f + 1)..).next();
    match (prev, next) {
        (None, None) => None,
        (Some((_, k)), None) | (None, Some((_, k))) => Some(*k),
        (Some((&f0, a)), Some((&f1, b))) => {
            let t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
            let lerp3 = |x: [f32; 3], y: [f32; 3]| {
                (Vec3::from(x) + (Vec3::from(y) - Vec3::from(x)) * t).to_array()
            };
            Some(IkKey {
                target: lerp3(a.target, b.target),
                pole: lerp3(a.pole, b.pole),
                blend: a.blend + (b.blend - a.blend) * t,
            })
        }
    }
}

/// Analytic two-bone solve. Given joint positions `a` (upper), `b` (lower),
/// `c` (end), returns where `b` and `c` must go so `c` reaches `target` (clamped
/// to the chain's reach) with the bend in the plane facing `pole`.
pub fn solve_two_bone(a: Vec3, b: Vec3, c: Vec3, target: Vec3, pole: Vec3) -> (Vec3, Vec3) {
    let l1 = (b - a).length();
    let l2 = (c - b).length();
    if l1 < 1e-6 || l2 < 1e-6 {
        return (b, c);
    }
    let to_t = target - a;
    let reach = (l1 + l2) * 0.9999;
    let d = to_t.length().clamp((l1 - l2).abs() + 1e-4, reach);
    let dir = if to_t.length_squared() > 1e-12 { to_t.normalize() } else { (c - a).normalize_or_zero() };

    // Bend direction: pole projected on the plane perpendicular to the chain.
    let mut bend = (pole - a) - dir * (pole - a).dot(dir);
    if bend.length_squared() < 1e-10 {
        bend = (b - a) - dir * (b - a).dot(dir);
    }
    if bend.length_squared() < 1e-10 {
        bend = dir.any_orthonormal_vector();
    }
    let bend = bend.normalize();

    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let b_new = a + dir * (cos_a * l1) + bend * (sin_a * l1);
    let c_new = a + dir * d;
    (b_new, c_new)
}

/// Default pole for a limb: in front of the elbow / knee along its current bend.
pub fn default_pole(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let axis = c - a;
    let mut off = (b - a) - axis.normalize_or_zero() * (b - a).dot(axis.normalize_or_zero());
    if off.length_squared() < 1e-8 {
        off = Vec3::Z;
    }
    b + off.normalize() * ((b - a).length() * 0.8).max(0.05)
}

fn world_rot(m: &Mat4) -> Quat {
    m.to_scale_rotation_translation().1.normalize()
}

/// Apply every IK track at `frame` to the local rotations `r_arr`, given the
/// FK world matrices `world` (model space) of that pose. Returns true when a
/// limb changed (the caller then recomputes the world matrices).
pub fn apply_ik(
    limbs: &[Limb],
    tracks: &IkTracks,
    frame: f32,
    parents: &[Option<usize>],
    world: &[Mat4],
    r_arr: &mut [Quat],
) -> bool {
    let mut changed = false;
    for limb in limbs {
        let Some(key) = tracks.get(&limb.id).and_then(|t| eval_ik(t, frame)) else {
            continue;
        };
        let blend = key.blend.clamp(0.0, 1.0);
        if blend <= 1e-4 {
            continue;
        }
        let (ua, la, ea) = (limb.upper, limb.lower, limb.end);
        if ua >= world.len() || la >= world.len() || ea >= world.len() {
            continue;
        }
        let a = world[ua].w_axis.truncate();
        let b = world[la].w_axis.truncate();
        let c = world[ea].w_axis.truncate();
        let (b_new, c_new) = solve_two_bone(a, b, c, Vec3::from(key.target), Vec3::from(key.pole));

        // World-space corrections: upper aims at the new elbow, lower at the new end.
        let dq_upper = Quat::from_rotation_arc((b - a).normalize(), (b_new - a).normalize());
        let lower_dir_after = dq_upper * (c - b).normalize();
        let dq_lower = Quat::from_rotation_arc(lower_dir_after.normalize(), (c_new - b_new).normalize());

        let up_w = world_rot(&world[ua]);
        let lo_w = world_rot(&world[la]);
        let end_w = world_rot(&world[ea]);
        let new_up_w = dq_upper * up_w;
        let new_lo_w = dq_lower * dq_upper * lo_w;

        let parent_w = |idx: usize| parents[idx].map(|p| world_rot(&world[p])).unwrap_or(Quat::IDENTITY);
        // Upper's parent is unchanged; lower's parent is the new upper; end's parent is the new lower.
        let new_up_local = parent_w(ua).inverse() * new_up_w;
        let new_lo_local = if parents[la] == Some(ua) { new_up_w.inverse() * new_lo_w } else { parent_w(la).inverse() * new_lo_w };
        // End keeps its FK world orientation.
        let new_end_local = if parents[ea] == Some(la) { new_lo_w.inverse() * end_w } else { r_arr[ea] };

        r_arr[ua] = r_arr[ua].slerp(new_up_local.normalize(), blend).normalize();
        r_arr[la] = r_arr[la].slerp(new_lo_local.normalize(), blend).normalize();
        r_arr[ea] = r_arr[ea].slerp(new_end_local.normalize(), blend).normalize();
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain_world(r: &[Quat; 3]) -> Vec<Mat4> {
        // upper at origin, lower 1 m along +Y of upper, end 1 m along +Y of lower.
        let local = [
            Mat4::from_rotation_translation(r[0], Vec3::ZERO),
            Mat4::from_rotation_translation(r[1], Vec3::Y),
            Mat4::from_rotation_translation(r[2], Vec3::Y),
        ];
        let w0 = local[0];
        let w1 = w0 * local[1];
        let w2 = w1 * local[2];
        vec![w0, w1, w2]
    }

    #[test]
    fn two_bone_reaches_target_and_keeps_lengths() {
        let (a, b, c) = (Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
        let target = Vec3::new(1.0, 1.0, 0.0);
        let (b2, c2) = solve_two_bone(a, b, c, target, Vec3::new(0.0, 1.0, 1.0));
        assert!((c2 - target).length() < 1e-4);
        assert!(((b2 - a).length() - 1.0).abs() < 1e-4);
        assert!(((c2 - b2).length() - 1.0).abs() < 1e-4);
        assert!(b2.z > 0.0, "bends toward the pole");
    }

    #[test]
    fn unreachable_target_straightens_chain() {
        let (_, c2) = solve_two_bone(Vec3::ZERO, Vec3::Y, Vec3::Y * 2.0, Vec3::new(5.0, 0.0, 0.0), Vec3::Z);
        assert!((c2.length() - 2.0).abs() < 1e-3);
        assert!(c2.x > 1.99);
    }

    #[test]
    fn apply_ik_moves_end_effector_onto_target() {
        let r = [Quat::IDENTITY; 3];
        let world = chain_world(&r);
        let parents = [None, Some(0), Some(1)];
        let limbs = [Limb { id: "arm_L".into(), upper: 0, lower: 1, end: 2 }];
        let target = Vec3::new(0.9, 1.2, 0.3);
        let mut tracks = IkTracks::new();
        tracks.insert(
            "arm_L".into(),
            BTreeMap::from([(1, IkKey { target: target.to_array(), pole: [0.0, 1.0, 1.0], blend: 1.0 })]),
        );
        let mut r_arr = r.to_vec();
        assert!(apply_ik(&limbs, &tracks, 1.0, &parents, &world, &mut r_arr));
        let solved = chain_world(&[r_arr[0], r_arr[1], r_arr[2]]);
        let end = solved[2].w_axis.truncate();
        assert!((end - target).length() < 1e-3, "end at {end:?}");
        // End keeps its FK world orientation.
        let before = world_rot(&world[2]);
        let after = world_rot(&solved[2]);
        assert!(before.angle_between(after) < 1e-3);
    }

    #[test]
    fn finds_deadlock_limbs_and_interpolates_keys() {
        let names = ["arm_upper_L", "arm_lower_L", "hand_L", "leg_upper_R", "leg_lower_R", "ankle_R"];
        let map: HashMap<String, usize> = names.iter().enumerate().map(|(i, n)| (n.to_string(), i)).collect();
        let ids: Vec<String> = find_limbs(&map).into_iter().map(|l| l.id).collect();
        assert_eq!(ids, vec!["arm_L".to_string(), "leg_R".to_string()]);
        let k0 = IkKey { target: [0.0; 3], pole: [0.0; 3], blend: 0.0 };
        let k1 = IkKey { target: [2.0, 0.0, 0.0], pole: [0.0; 3], blend: 1.0 };
        let track = BTreeMap::from([(1, k0), (11, k1)]);
        let mid = eval_ik(&track, 6.0).unwrap();
        assert!((mid.target[0] - 1.0).abs() < 1e-5 && (mid.blend - 0.5).abs() < 1e-5);
        assert_eq!(eval_ik(&track, 50.0).unwrap().blend, 1.0);
    }
}
