//! Retargets humanoid motion capture (BVH) onto a Deadlock hero skeleton and
//! returns an ordinary, editable [`CustomAnimation`].
//!
//! For each mapped bone the capture's world rotation away from rest is applied
//! on top of the hero's rest pose, after aligning the hero's limb directions
//! with the capture's (BVH rigs rest in a T-pose, heroes in an A-pose).

mod bvh;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::viewport3d::{AnimEasing, BonePoseDelta, CustomAnimCategory, CustomAnimation};
pub use bvh::Bvh;

const FPS: u32 = 30;
/// Longest clip taken from a capture, in output frames (40 s).
const MAX_FRAMES: usize = 1200;
/// Frames cross-faded into the first pose so looping clips have no jump.
const LOOP_BLEND: usize = 20;
const ROT_TOLERANCE_DEG: f32 = 0.6;
const POS_TOLERANCE_M: f32 = 0.004;

/// Hero bone, the capture joint names that can drive it (normalised, best
/// first), and the pair of bones that defines its limb direction.
struct Slot {
    bone: &'static str,
    sources: &'static [&'static str],
    limb_to: Option<&'static str>,
}

const fn slot(bone: &'static str, sources: &'static [&'static str], limb_to: Option<&'static str>) -> Slot {
    Slot { bone, sources, limb_to }
}

#[rustfmt::skip]
const SLOTS: &[Slot] = &[
    slot("pelvis", &["hips", "hip", "root", "pelvis"], None),
    slot("spine_0", &["lowerback", "spine"], None),
    slot("spine_1", &["spine", "spine1", "upperback"], None),
    slot("spine_2", &["spine1", "spine2", "thorax"], None),
    slot("spine_3", &["spine1", "spine2", "thorax"], None),
    slot("neck_0", &["neck", "neck1", "lowerneck"], None),
    slot("head", &["head"], None),
    slot("clavicle_L", &["leftshoulder", "lshoulder", "lclavicle"], None),
    slot("arm_upper_L", &["leftarm", "lhumerus", "leftupperarm"], Some("arm_lower_L")),
    slot("arm_lower_L", &["leftforearm", "lradius", "leftlowerarm"], Some("hand_L")),
    slot("hand_L", &["lefthand", "lwrist"], None),
    slot("clavicle_R", &["rightshoulder", "rshoulder", "rclavicle"], None),
    slot("arm_upper_R", &["rightarm", "rhumerus", "rightupperarm"], Some("arm_lower_R")),
    slot("arm_lower_R", &["rightforearm", "rradius", "rightlowerarm"], Some("hand_R")),
    slot("hand_R", &["righthand", "rwrist"], None),
    slot("leg_upper_L", &["leftupleg", "lfemur", "leftupperleg", "leftthigh"], Some("leg_lower_L")),
    slot("leg_lower_L", &["leftleg", "ltibia", "leftlowerleg", "leftshin"], Some("ankle_L")),
    slot("ankle_L", &["leftfoot", "lfoot"], None),
    slot("ball_L", &["lefttoebase", "ltoes", "lefttoe"], None),
    slot("leg_upper_R", &["rightupleg", "rfemur", "rightupperleg", "rightthigh"], Some("leg_lower_R")),
    slot("leg_lower_R", &["rightleg", "rtibia", "rightlowerleg", "rightshin"], Some("ankle_R")),
    slot("ankle_R", &["rightfoot", "rfoot"], None),
    slot("ball_R", &["righttoebase", "rtoes", "righttoe"], None),
];

/// A node of the hero skeleton in its bind pose.
#[derive(Clone, Debug)]
pub struct TargetNode {
    pub name: String,
    pub parent: Option<usize>,
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

/// Hero skeleton with parents listed before children.
#[derive(Clone, Debug)]
pub struct TargetSkeleton {
    pub nodes: Vec<TargetNode>,
}

impl TargetSkeleton {
    /// Reads the bind pose from a hero's `.glb`.
    pub fn from_glb(path: &Path) -> Result<Self, String> {
        let file = gltf::Gltf::open(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        let mut parent_of: HashMap<usize, usize> = HashMap::new();
        for node in file.nodes() {
            for child in node.children() {
                parent_of.insert(child.index(), node.index());
            }
        }
        let all: Vec<_> = file.nodes().collect();
        let mut order: Vec<usize> = Vec::with_capacity(all.len());
        let mut stack: Vec<usize> = (0..all.len()).filter(|i| !parent_of.contains_key(i)).collect();
        while let Some(i) = stack.pop() {
            order.push(i);
            stack.extend(all[i].children().map(|c| c.index()));
        }
        let new_index: HashMap<usize, usize> = order.iter().enumerate().map(|(new, &old)| (old, new)).collect();
        let nodes = order
            .iter()
            .map(|&old| {
                let (t, r, s) = all[old].transform().decomposed();
                TargetNode {
                    name: all[old].name().unwrap_or_default().to_string(),
                    parent: parent_of.get(&old).map(|p| new_index[p]),
                    t: Vec3::from(t),
                    r: Quat::from_array(r).normalize(),
                    s: Vec3::from(s),
                }
            })
            .collect();
        Ok(Self { nodes })
    }

    fn rest_world(&self) -> (Vec<Mat4>, Vec<Quat>) {
        let mut mats: Vec<Mat4> = Vec::with_capacity(self.nodes.len());
        let mut rots: Vec<Quat> = Vec::with_capacity(self.nodes.len());
        for n in &self.nodes {
            let local = Mat4::from_scale_rotation_translation(n.s, n.r, n.t);
            let (pm, pr) = n.parent.map_or((Mat4::IDENTITY, Quat::IDENTITY), |p| (mats[p], rots[p]));
            mats.push(pm * local);
            rots.push((pr * n.r).normalize());
        }
        (mats, rots)
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// `mixamorig:LeftUpLeg` -> `leftupleg`.
fn normalise(name: &str) -> String {
    let name = name.rsplit(':').next().unwrap_or(name);
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

struct Mapped {
    /// Index into [`SLOTS`].
    slot: usize,
    node: usize,
    joint: usize,
    /// Turns the hero's rest limb direction into the capture's.
    align: Quat,
}

/// Rotation about +Y that takes `from`'s ground-plane direction onto `to`'s.
fn yaw_between(from: Vec3, to: Vec3) -> Quat {
    let a = from.x.atan2(from.z);
    let b = to.x.atan2(to.z);
    Quat::from_rotation_y(b - a)
}

/// Retargets `bvh` onto `skeleton`. `name` is the clip's display name.
pub fn retarget(bvh: &Bvh, skeleton: &TargetSkeleton, name: &str) -> Result<CustomAnimation, String> {
    let joint_names: Vec<String> = bvh.joints.iter().map(|j| normalise(&j.name)).collect();
    let joint_for = |sources: &[&str]| sources.iter().find_map(|s| joint_names.iter().position(|n| n == s));
    let (rest_mats, rest_rots) = skeleton.rest_world();
    let rest_pos: Vec<Vec3> = rest_mats.iter().map(|m| m.w_axis.truncate()).collect();
    let src_rest = bvh.rest_positions();

    let mut mapped: Vec<Mapped> = Vec::new();
    for (i, s) in SLOTS.iter().enumerate() {
        if let (Some(node), Some(joint)) = (skeleton.find(s.bone), joint_for(s.sources)) {
            mapped.push(Mapped { slot: i, node, joint, align: Quat::IDENTITY });
        }
    }
    let by_bone = |m: &[Mapped], bone: &str| m.iter().position(|x| SLOTS[x.slot].bone == bone);
    let required = ["pelvis", "leg_upper_L", "leg_upper_R", "leg_lower_L", "arm_upper_L", "arm_upper_R"];
    if let Some(missing) = required.iter().find(|b| by_bone(&mapped, b).is_none()) {
        return Err(format!("The capture or the hero has no match for bone '{missing}'"));
    }

    let pelvis = &mapped[by_bone(&mapped, "pelvis").unwrap()];
    let (pelvis_node, pelvis_joint) = (pelvis.node, pelvis.joint);
    let hip_l = &mapped[by_bone(&mapped, "leg_upper_L").unwrap()];
    let hip_r = &mapped[by_bone(&mapped, "leg_upper_R").unwrap()];
    // "Left" axes of both rigs give their facing without assuming an axis.
    let dst_left = rest_pos[hip_l.node] - rest_pos[hip_r.node];
    let q_rest = yaw_between(src_rest[hip_l.joint] - src_rest[hip_r.joint], dst_left);
    let begin = bvh.first_motion_frame();
    let first = bvh.pose(begin);
    let y_clip = yaw_between(first.pos[hip_l.joint] - first.pos[hip_r.joint], dst_left);

    // Limb alignment, then hands inherit their forearm's.
    for i in 0..mapped.len() {
        let Some(child_bone) = SLOTS[mapped[i].slot].limb_to else { continue };
        let Some(c) = by_bone(&mapped, child_bone) else { continue };
        let dst = rest_pos[mapped[c].node] - rest_pos[mapped[i].node];
        let src = q_rest * (src_rest[mapped[c].joint] - src_rest[mapped[i].joint]);
        if dst.length_squared() > 1e-8 && src.length_squared() > 1e-8 {
            mapped[i].align = Quat::from_rotation_arc(dst.normalize(), src.normalize());
        }
    }
    for side in ["L", "R"] {
        if let (Some(h), Some(f)) = (by_bone(&mapped, &format!("hand_{side}")), by_bone(&mapped, &format!("arm_lower_{side}"))) {
            mapped[h].align = mapped[f].align;
        }
    }

    // Height scale: hips above the toes, in both rigs.
    let toe_y = |pos: &[Vec3], ids: [Option<usize>; 2]| ids.iter().flatten().map(|&i| pos[i].y).fold(f32::MAX, f32::min);
    let toes = ["ball_L", "ball_R", "ankle_L", "ankle_R"];
    let dst_toes: Vec<usize> = toes.iter().filter_map(|b| by_bone(&mapped, b)).map(|i| mapped[i].node).collect();
    let src_toes: Vec<usize> = toes.iter().filter_map(|b| by_bone(&mapped, b)).map(|i| mapped[i].joint).collect();
    let dst_floor = toe_y(&rest_pos, [dst_toes.first().copied(), dst_toes.get(1).copied()]);
    let src_rest_floor = toe_y(&src_rest, [src_toes.first().copied(), src_toes.get(1).copied()]);
    let dst_height = rest_pos[pelvis_node].y - dst_floor;
    let src_height = src_rest[pelvis_joint].y - src_rest_floor;
    if !(dst_height > 1e-4 && src_height > 1e-4) {
        return Err("Could not measure leg length for retargeting".into());
    }
    let scale = dst_height / src_height;

    // Resample to 30 fps.
    let seconds = bvh.duration() - begin as f32 * bvh.frame_time;
    let total = ((seconds * FPS as f32).round() as usize + 1).min(MAX_FRAMES);
    if total < 2 {
        return Err("The capture is shorter than two frames".into());
    }
    let poses: Vec<_> = (0..total)
        .map(|f| bvh.pose(begin + ((f as f32 / FPS as f32) / bvh.frame_time).round() as usize))
        .collect();
    let src_floor = poses
        .iter()
        .flat_map(|p| src_toes.iter().map(|&j| p.pos[j].y))
        .fold(f32::MAX, f32::min);
    let start = poses[0].pos[pelvis_joint];

    let driven: HashMap<usize, &Mapped> = mapped.iter().map(|m| (m.node, m)).collect();
    let mut tracks: Vec<Vec<[f32; 6]>> = vec![Vec::with_capacity(total); mapped.len()];
    let mut previous: Vec<Vec3> = vec![Vec3::ZERO; mapped.len()];
    for pose in &poses {
        let mut world_m: Vec<Mat4> = Vec::with_capacity(skeleton.nodes.len());
        let mut world_r: Vec<Quat> = Vec::with_capacity(skeleton.nodes.len());
        for (i, node) in skeleton.nodes.iter().enumerate() {
            let (pm, pr) = node.parent.map_or((Mat4::IDENTITY, Quat::IDENTITY), |p| (world_m[p], world_r[p]));
            let mut local_r = node.r;
            let mut local_t = node.t;
            let target = driven.get(&i);
            if let Some(m) = target {
                let delta = pose.rot[m.joint];
                let desired = (y_clip * delta * q_rest.conjugate() * m.align * rest_rots[i]).normalize();
                local_r = (pr.conjugate() * desired).normalize();
                if i == pelvis_node {
                    let travel = y_clip * (pose.pos[pelvis_joint] - start) * scale;
                    let wanted = Vec3::new(
                        rest_pos[i].x + travel.x,
                        dst_floor + (pose.pos[pelvis_joint].y - src_floor) * scale,
                        rest_pos[i].z + travel.z,
                    );
                    local_t = pm.inverse().transform_point3(wanted);
                }
            }
            world_m.push(pm * Mat4::from_scale_rotation_translation(node.s, local_r, local_t));
            world_r.push((pr * local_r).normalize());

            if let Some(m) = target {
                let k = mapped.iter().position(|x| x.node == m.node).unwrap();
                let dq = (node.r.conjugate() * local_r).normalize();
                let euler = continuous_euler(dq, previous[k]);
                previous[k] = euler;
                let off = local_t - node.t;
                tracks[k].push([euler.x, euler.y, euler.z, off.x, off.y, off.z]);
            }
        }
    }

    // Cross-fade the tail into the first pose for a seamless loop.
    let blend = LOOP_BLEND.min(total / 4);
    for track in &mut tracks {
        let head = track[0];
        for i in 0..blend {
            let f = total - blend + i;
            let a = (i + 1) as f32 / blend as f32;
            let w = a * a * (3.0 - 2.0 * a);
            for c in 0..6 {
                let mut to = head[c];
                if c < 3 {
                    to += ((track[f][c] - to) / 360.0).round() * 360.0;
                }
                track[f][c] += (to - track[f][c]) * w;
            }
        }
    }

    let mut bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>> = HashMap::new();
    for (m, track) in mapped.iter().zip(&tracks) {
        let keys = reduce_keys(track)
            .into_iter()
            .map(|i| {
                let v = track[i];
                let delta = BonePoseDelta { rot_deg: [v[0], v[1], v[2]], pos_offset: [v[3], v[4], v[5]] };
                (i as i32 + 1, delta)
            })
            .collect();
        bone_keyframes.insert(SLOTS[m.slot].bone.to_string(), keys);
    }

    Ok(CustomAnimation {
        format: "sourceopenfilm_anim".to_string(),
        version: 1,
        name: name.to_string(),
        author: String::new(),
        description: format!("Retargeted from motion capture ({} frames at source rate)", bvh.frame_count()),
        category: CustomAnimCategory::FullBody,
        target_hero: String::new(),
        tags: vec!["mocap".to_string()],
        fps: FPS,
        total_frames: total as i32,
        looping: true,
        easing: AnimEasing::Linear,
        base_anim: None,
        bone_keyframes,
        facial_keyframes: BTreeMap::new(),
    })
}

/// XYZ Euler degrees for `q`, choosing the equivalent closest to `previous` so
/// component-wise key interpolation never spins the long way round.
fn continuous_euler(q: Quat, previous: Vec3) -> Vec3 {
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    let a = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
    let b = Vec3::new(a.x + 180.0, 180.0 - a.y, a.z + 180.0);
    let near = |v: Vec3| v + ((previous - v) / 360.0).round() * 360.0;
    let (a, b) = (near(a), near(b));
    if a.distance_squared(previous) <= b.distance_squared(previous) {
        a
    } else {
        b
    }
}

/// Indices to keep so linear interpolation stays within tolerance
/// (Ramer–Douglas–Peucker over time).
fn reduce_keys(track: &[[f32; 6]]) -> Vec<usize> {
    let mut keep = vec![false; track.len()];
    keep[0] = true;
    keep[track.len() - 1] = true;
    let mut spans = vec![(0, track.len() - 1)];
    while let Some((a, b)) = spans.pop() {
        let mut worst = (1.0_f32, None);
        for i in a + 1..b {
            let t = (i - a) as f32 / (b - a) as f32;
            for c in 0..6 {
                let linear = track[a][c] + (track[b][c] - track[a][c]) * t;
                let tolerance = if c < 3 { ROT_TOLERANCE_DEG } else { POS_TOLERANCE_M };
                let error = (track[i][c] - linear).abs() / tolerance;
                if error > worst.0 {
                    worst = (error, Some(i));
                }
            }
        }
        if let Some(i) = worst.1 {
            keep[i] = true;
            spans.push((a, i));
            spans.push((i, b));
        }
    }
    (0..track.len()).filter(|&i| keep[i]).collect()
}
