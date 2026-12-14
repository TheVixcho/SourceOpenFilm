//! Bones that hang outside the body hierarchy.
//!
//! Deadlock skins cloth to `$cloth_*` joints (simulated in game) and many props
//! and weapons to bones parented to the model root. The game's own clips bake
//! their motion; clips authored here (dances, poses, IK) only move the body, so
//! those parts stayed frozen in the bind pose. Each of them is attached to the
//! nearest body bones and carried by their motion.

use super::NodeData;
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, HashMap};

/// Body bones that can carry a detached part, with the bone ending each segment.
const CARRIERS: [(&str, &str); 19] = [
    ("pelvis", "spine_0"),
    ("spine_0", "spine_1"),
    ("spine_1", "spine_2"),
    ("spine_2", "spine_3"),
    ("spine_3", "neck_0"),
    ("neck_0", "head"),
    ("head", ""),
    ("arm_upper_L", "arm_lower_L"),
    ("arm_upper_R", "arm_lower_R"),
    ("arm_lower_L", "hand_L"),
    ("arm_lower_R", "hand_R"),
    ("hand_L", ""),
    ("hand_R", ""),
    ("leg_upper_L", "leg_lower_L"),
    ("leg_upper_R", "leg_lower_R"),
    ("leg_lower_L", "ankle_L"),
    ("leg_lower_R", "ankle_R"),
    ("ankle_L", "ball_L"),
    ("ankle_R", "ball_R"),
];

/// A prop farther than this from every body bone travels with the hips.
const PROP_REACH: f32 = 0.35;

/// One detached part: the nodes moved together and the body bones carrying them.
#[derive(Clone, Debug)]
pub(super) struct Follower {
    pub nodes: Vec<usize>,
    pub carriers: Vec<(usize, f32)>,
}

struct Segment {
    node: usize,
    a: Vec3,
    b: Vec3,
}

impl Segment {
    fn distance(&self, p: Vec3) -> f32 {
        let ab = self.b - self.a;
        let t = if ab.length_squared() > 1e-8 { ((p - self.a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
        (p - (self.a + ab * t)).length()
    }
}

/// Find the detached parts among the skinned `joints`. `bind` holds the bind
/// pose world matrix of every node. Empty when the skeleton has no `pelvis`.
pub(super) fn find_followers(
    nodes: &[NodeData],
    node_by_name: &HashMap<String, usize>,
    joints: &[usize],
    bind: &[Mat4],
) -> Vec<Follower> {
    let Some(&pelvis) = node_by_name.get("pelvis") else { return Vec::new() };
    let ancestors = |mut i: usize| {
        std::iter::from_fn(move || {
            let p = nodes[i].parent?;
            i = p;
            Some(p)
        })
    };
    let spine: Vec<usize> = std::iter::once(pelvis).chain(ancestors(pelvis)).collect();
    let pos = |i: usize| bind[i].transform_point3(Vec3::ZERO);

    let segments: Vec<Segment> = CARRIERS
        .iter()
        .filter_map(|(name, end)| {
            let &node = node_by_name.get(*name)?;
            let a = pos(node);
            let b = match node_by_name.get(*end) {
                Some(&e) => pos(e),
                None if *name == "head" => a + Vec3::Y * 0.15,
                None => a,
            };
            Some(Segment { node, a, b })
        })
        .collect();
    if segments.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut props: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for &j in joints {
        if !seen.insert(j) || spine.contains(&j) || ancestors(j).any(|a| a == pelvis) {
            continue;
        }
        if nodes[j].name.starts_with("$cloth") {
            out.push(Follower { nodes: vec![j], carriers: blend(&segments, pos(j)) });
            continue;
        }
        // Props keep their own shape: group them under their topmost bone.
        let root = std::iter::once(j).chain(ancestors(j)).take_while(|i| !spine.contains(i)).last().unwrap_or(j);
        props.entry(root).or_default().push(j);
    }

    for (root, skinned) in props {
        let mut members: Vec<usize> = (0..nodes.len()).filter(|&i| i == root || ancestors(i).any(|a| a == root)).collect();
        // Cloth inside a prop's subtree is carried on its own.
        members.retain(|&i| !nodes[i].name.starts_with("$cloth"));
        let mean = |s: &Segment| skinned.iter().map(|&j| s.distance(pos(j))).sum::<f32>() / skinned.len() as f32;
        // Props resting by the floor must not swing with a foot; only the legs'
        // own helper bones may follow the legs.
        let helper = nodes[root].name.starts_with("leg_") || nodes[root].name.starts_with("foot_");
        let nearest = segments
            .iter()
            .filter(|s| helper || !["leg_", "ankle_"].iter().any(|p| nodes[s.node].name.starts_with(p)))
            .min_by(|a, b| mean(a).total_cmp(&mean(b)))
            .expect("segments");
        let carrier = if mean(nearest) <= PROP_REACH { nearest.node } else { pelvis };
        out.push(Follower { nodes: members, carriers: vec![(carrier, 1.0)] });
    }
    out
}

/// A weapon bone placed as the game's idle clip holds it. Only game clips put
/// weapons in the hands; their bind pose leaves them beside the body.
#[derive(Clone, Debug)]
pub(super) struct Grip {
    pub carrier: usize,
    /// Weapon bone and its children (parents first) with their transform
    /// relative to the carrier.
    pub nodes: Vec<(usize, Mat4)>,
}

/// Find the weapon bones skinned by `joints` and how `idle` (world matrices of
/// the idle clip's first frame) holds them.
pub(super) fn find_grips(nodes: &[NodeData], node_by_name: &HashMap<String, usize>, joints: &[usize], idle: &[Mat4]) -> Vec<Grip> {
    let weapon = |i: usize| nodes[i].name.to_ascii_lowercase().starts_with("weapon");
    let ancestors = |mut i: usize| {
        std::iter::from_fn(move || {
            let p = nodes[i].parent?;
            i = p;
            Some(p)
        })
    };
    let pos = |i: usize| idle[i].transform_point3(Vec3::ZERO);
    let mut roots: Vec<usize> = joints
        .iter()
        .filter_map(|&j| std::iter::once(j).chain(ancestors(j)).filter(|&i| weapon(i)).last())
        .collect();
    roots.sort_unstable();
    roots.dedup();
    let carriers: Vec<usize> = ["hand_R", "hand_L", "spine_2", "pelvis"].iter().filter_map(|n| node_by_name.get(*n).copied()).collect();
    roots
        .into_iter()
        .filter_map(|root| {
            let under = |i: usize| i == root || ancestors(i).any(|a| a == root);
            let skinned: Vec<Vec3> = joints.iter().copied().filter(|&j| under(j)).map(pos).collect();
            // Held in a hand when one is close, else worn on the torso or hips.
            let reach = |c: usize| skinned.iter().map(|p| (*p - pos(c)).length()).fold(f32::INFINITY, f32::min);
            let hand = carriers.iter().copied().filter(|&c| nodes[c].name.starts_with("hand_") && reach(c) < 0.25).min_by(|&a, &b| reach(a).total_cmp(&reach(b)));
            let carrier = hand.or_else(|| carriers.iter().copied().min_by(|&a, &b| reach(a).total_cmp(&reach(b))))?;
            let to_carrier = idle[carrier].inverse();
            let mut members: Vec<usize> = (0..nodes.len()).filter(|&i| under(i)).collect();
            members.sort_by_key(|&i| ancestors(i).count());
            Some(Grip { carrier, nodes: members.into_iter().map(|i| (i, to_carrier * idle[i])).collect() })
        })
        .collect()
}

/// Put the weapons in the grip of the idle clip. A bone the clip or the user
/// moved from its rest keeps that motion.
pub(super) fn hold(grips: &[Grip], nodes: &[NodeData], posed: &mut [Mat4], bind: &[Mat4]) {
    for g in grips {
        let local = |m: &[Mat4], i: usize| nodes[i].parent.map_or(m[i], |p| m[p].inverse() * m[i]);
        let moved: Vec<Option<Mat4>> = g
            .nodes
            .iter()
            .map(|&(i, _)| {
                let now = local(posed, i);
                (!now.abs_diff_eq(local(bind, i), 1e-4)).then_some(now)
            })
            .collect();
        for (&(i, offset), moved) in g.nodes.iter().zip(moved) {
            posed[i] = match (moved, nodes[i].parent) {
                (Some(now), Some(p)) => posed[p] * now,
                _ => posed[g.carrier] * offset,
            };
        }
    }
}

/// Up to three nearest bones, weighted by inverse distance.
fn blend(segments: &[Segment], p: Vec3) -> Vec<(usize, f32)> {
    let mut near: Vec<(usize, f32)> = segments.iter().map(|s| (s.node, s.distance(p))).collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    near.truncate(3);
    let mut weighted: Vec<(usize, f32)> = near.iter().map(|&(n, d)| (n, 1.0 / (d + 0.02).powi(4))).collect();
    let sum: f32 = weighted.iter().map(|w| w.1).sum();
    weighted.iter_mut().for_each(|w| w.1 /= sum);
    weighted
}

/// Carry the detached parts of `posed`. `bind` is the rest pose; `authored` is
/// the pose of the clip that was baked for these bones (a game clip, or the base
/// clip of a user animation) with the nodes it animates.
pub(super) fn apply(
    followers: &[Follower],
    posed: &mut [Mat4],
    bind: &[Mat4],
    authored: Option<(&[Mat4], &std::collections::HashSet<usize>)>,
) {
    for f in followers {
        // Relative to the clip that already moves this part, else to the rest pose.
        let reference = match authored {
            Some((pose, animated)) if f.nodes.iter().any(|n| animated.contains(n)) => pose,
            _ => bind,
        };
        let mut delta = Mat4::ZERO;
        let mut moved = false;
        for &(c, w) in &f.carriers {
            let d = posed[c] * reference[c].inverse();
            moved |= !d.abs_diff_eq(Mat4::IDENTITY, 1e-5);
            delta += d * w;
        }
        if moved {
            for &n in &f.nodes {
                posed[n] = delta * posed[n];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    fn node(name: &str, parent: Option<usize>, t: Vec3) -> NodeData {
        NodeData { name: name.into(), parent, base_t: t, base_r: Quat::IDENTITY, base_s: Vec3::ONE }
    }

    #[test]
    fn a_weapon_keeps_the_idle_grip_and_follows_the_hand() {
        let nodes = vec![node("hand_R", None, Vec3::ZERO), node("weapon_hand_R", Some(0), Vec3::new(0.0, 2.0, 0.0)), node("trigger", Some(1), Vec3::X)];
        let names: HashMap<String, usize> = [("hand_R".to_string(), 0)].into();
        let bind = vec![
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
            Mat4::from_translation(Vec3::new(1.0, 2.0, 0.0)),
        ];
        // The idle clip brings the weapon to 10 cm from the hand.
        let idle = vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::new(0.1, 0.0, 0.0)), Mat4::from_translation(Vec3::new(1.1, 0.0, 0.0))];
        let grips = find_grips(&nodes, &names, &[1, 2], &idle);
        assert_eq!(grips.len(), 1);
        let mut posed = bind.clone();
        let hand = Mat4::from_translation(Vec3::Z);
        (posed[0], posed[1], posed[2]) = (hand, hand * bind[1], hand * bind[2]);
        hold(&grips, &nodes, &mut posed, &bind);
        assert!(posed[1].abs_diff_eq(hand * idle[1], 1e-5), "{:?}", posed[1]);
        assert!(posed[2].abs_diff_eq(hand * idle[2], 1e-5), "{:?}", posed[2]);
        // A part the user moved keeps that motion on top of its parent.
        let mut posed = bind.clone();
        posed[2] = bind[1] * Mat4::from_translation(Vec3::Y);
        hold(&grips, &nodes, &mut posed, &bind);
        assert!(posed[2].abs_diff_eq(idle[1] * Mat4::from_translation(Vec3::Y), 1e-5), "{:?}", posed[2]);
    }

    #[test]
    fn cloth_and_props_outside_the_body_are_carried_with_it() {
        // root → pelvis → spine_0; a cloth joint and a bag hang from the root.
        let nodes = vec![
            node("root", None, Vec3::ZERO),
            node("pelvis", Some(0), Vec3::new(0.0, 1.0, 0.0)),
            node("spine_0", Some(1), Vec3::new(0.0, 0.2, 0.0)),
            node("$cloth_a", Some(0), Vec3::new(0.1, 0.8, 0.0)),
            node("bag", Some(0), Vec3::new(2.0, 0.0, 0.0)),
        ];
        let names = nodes.iter().enumerate().map(|(i, n)| (n.name.clone(), i)).collect();
        let bind: Vec<Mat4> = [Vec3::ZERO, Vec3::Y, Vec3::Y * 1.2, Vec3::new(0.1, 0.8, 0.0), Vec3::X * 2.0]
            .iter()
            .map(|&t| Mat4::from_translation(t))
            .collect();
        let followers = find_followers(&nodes, &names, &[1, 2, 3, 4], &bind);
        assert_eq!(followers.len(), 2, "body joints are not followers");

        let mut posed = bind.clone();
        let step = Vec3::new(0.0, 0.0, 0.5);
        for i in [1, 2] {
            posed[i] = Mat4::from_translation(step) * posed[i];
        }
        apply(&followers, &mut posed, &bind, None);
        for i in [3, 4] {
            let moved = posed[i].transform_point3(Vec3::ZERO) - bind[i].transform_point3(Vec3::ZERO);
            assert!(moved.abs_diff_eq(step, 1e-4), "node {i} moved {moved:?}");
        }

        // A part its clip already animates stays where the clip put it.
        let mut posed = bind.clone();
        for i in [1, 2] {
            posed[i] = Mat4::from_translation(step) * posed[i];
        }
        let pose = posed.clone();
        let animated = [3, 4].into_iter().collect();
        apply(&followers, &mut posed, &bind, Some((&pose, &animated)));
        assert_eq!(posed[3], bind[3]);
    }
}

#[cfg(test)]
mod real_hero_tests {
    use super::super::*;
    use std::path::Path;

    /// Diagnostic over every imported hero: what is carried, and by which bone.
    /// `cargo test print_followers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_followers() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut dirs: Vec<_> = std::fs::read_dir(root.join("assets/heroes")).unwrap().flatten().map(|d| d.path()).collect();
        dirs.sort();
        for dir in dirs {
            let name = dir.file_name().unwrap().to_string_lossy().to_string();
            let glb = dir.join(format!("{name}.glb"));
            if !glb.is_file() {
                continue;
            }
            let cpu = load_cpu_scene(&glb, 32, false).expect("load");
            let cloth = cpu.followers.iter().filter(|f| cpu.nodes[f.nodes[0]].name.starts_with("$cloth")).count();
            let props: Vec<String> = cpu
                .followers
                .iter()
                .filter(|f| !cpu.nodes[f.nodes[0]].name.starts_with("$cloth"))
                .map(|f| format!("{}→{}", cpu.nodes[f.nodes[0]].name, cpu.nodes[f.carriers[0].0].name))
                .collect();
            println!("{name:22} cloth {cloth:4} | {}", props.join(" "));
        }
    }
}
