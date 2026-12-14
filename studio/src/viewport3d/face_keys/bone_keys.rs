//! ARKit keys for heroes whose model has its own face bones (Abrams, McGinnis):
//! each key is a pose of those bones, baked into shape keys on every mesh it
//! moves. A Rust port of deadlockrigs `tools/bonekeys.py` (GPL-3.0-or-later,
//! commit c9905a12); its Blender axes (x left, y back, z up) are (x, z, -y) here.

use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

use super::super::{CpuPrimitive, CpuVerts};

const REF_SPACING: f32 = 0.088;
const TONGUE_DROOP: f32 = 20.0;
const UPPER: [&str; 3] = ["lid_upper_inner", "lid_upper_mid", "lid_upper_outer"];
const LOWER: [&str; 3] = ["lid_lower_inner", "lid_lower_mid", "lid_lower_outer"];
const LIPS_UP: [&str; 3] = ["lip_upper_inner", "lip_upper_outer", "lip_upper_corner"];
const LIPS_LOW: [&str; 3] = ["lip_lower_inner", "lip_lower_outer", "lip_lower_corner"];

/// One bone operation of a recipe. `{s}` is the key's side, `{L}`/`{R}` fixed sides.
#[derive(Clone, Copy)]
enum Op {
    /// Move in millimetres on the reference face: outwards, up, forwards.
    Loc(&'static str, f32, f32, f32),
    /// Fractions of the open gap the upper and lower lid travel towards closing.
    Lids(f32, f32),
    /// Eyeball turn: about the side axis (true) or the up axis, degrees.
    Eye(bool, f32),
    Jaw(f32),
    Lips(f32),
    Pucker(f32, f32),
    Funnel(f32, f32, f32),
    Close,
    Tongue,
    TongueJaw,
}

/// Recipes written for one side; the other is mirrored.
fn sided() -> Vec<(&'static str, Vec<Op>)> {
    use Op::{Eye, Lids, Loc};
    let mv = |bones: &[&'static str], out: f32, up: f32, fwd: f32| bones.iter().map(|b| Loc(b, out, up, fwd)).collect::<Vec<_>>();
    let cat = |lead: &[Op], parts: &[Vec<Op>]| lead.iter().copied().chain(parts.iter().flatten().copied()).collect::<Vec<_>>();
    const BROWS: &[&str] = &["brow_inner_{s}", "brow_mid_{s}", "brow_outer_{s}"];
    const ABOVE: &[&str] = &["aboveeye_inner_{s}", "aboveeye_mid_{s}", "aboveeye_outer_{s}"];
    const SQUINT: &[&str] = &["squint_inner_{s}", "squint_mid_{s}", "squint_outer_{s}"];
    vec![
        ("eyeWide", cat(&[Lids(-0.25, -0.1)], &[mv(ABOVE, 0.0, 1.5, 0.0), mv(BROWS, 0.0, 1.5, 0.0)])),
        ("eyeSquint", cat(&[Lids(0.0, 0.4)], &[mv(SQUINT, 0.0, 2.0, 0.0), mv(&["cheek_upper_{s}"], 0.0, 1.5, 0.0)])),
        ("eyeLookUp", cat(&[Eye(true, -15.0), Lids(-0.15, 0.08)], &[mv(ABOVE, 0.0, 1.5, 0.0), mv(BROWS, 0.0, 1.2, 0.0)])),
        ("eyeLookDown", cat(&[Eye(true, 15.0), Lids(0.3, -0.12)], &[mv(ABOVE, 0.0, -1.0, 0.0), mv(BROWS, 0.0, -0.6, 0.0)])),
        ("eyeLookOut", vec![Eye(false, 22.0)]),
        ("eyeLookIn", vec![Eye(false, -22.0)]),
        ("browDown", cat(&[], &[
            mv(&["brow_inner_{s}"], -2.0, -4.0, 0.0),
            mv(&["brow_mid_{s}"], 0.0, -3.5, 0.0),
            mv(&["brow_outer_{s}"], 0.0, -2.5, 0.0),
            mv(&["brow_outer_lower_{s}"], 0.0, -1.5, 0.0),
            mv(&["aboveeye_inner_{s}", "aboveeye_mid_{s}"], 0.0, -1.5, 0.0),
            mv(&["brow_mid"], 0.0, -1.5, 0.0),
            mv(&["nosebridge_upper"], 0.0, -1.0, 0.0),
        ])),
        ("browOuterUp", cat(&[], &[
            mv(&["brow_outer_{s}"], 0.0, 6.0, 0.0),
            mv(&["brow_outer_lower_{s}"], 0.0, 4.0, 0.0),
            mv(&["brow_mid_{s}"], 0.0, 3.0, 0.0),
            mv(&["forehead_outer_{s}"], 0.0, 2.5, 0.0),
            mv(&["aboveeye_outer_{s}"], 0.0, 2.0, 0.0),
        ])),
        ("cheekSquint", cat(&[Lids(0.0, 0.15)], &[
            mv(&["cheek_upper_{s}"], 0.0, 3.0, 0.5),
            mv(&["cheekbone_{s}"], 0.0, 2.0, 0.0),
            mv(&["cheekbone_outer_{s}"], 0.0, 1.0, 0.0),
            mv(SQUINT, 0.0, 1.5, 0.0),
        ])),
        ("noseSneer", cat(&[], &[
            mv(&["nose_corner_{s}"], 0.0, 3.0, 0.5),
            mv(&["nostril_{s}"], 0.0, 2.5, 0.0),
            mv(&["nasolabial_upper_{s}"], 0.0, 3.0, 0.0),
            mv(&["philtrum_corner_{s}"], 0.0, 1.0, 0.0),
            mv(&["lip_upper_outer_{s}"], 0.0, 1.5, 0.0),
            mv(&["nosebridge_lower"], 0.0, 1.0, 0.0),
            mv(&["cheek_upper_{s}"], 0.0, 1.0, 0.0),
        ])),
        ("mouthSmile", cat(&[], &[
            mv(&["lip_corner_{s}"], 6.0, 9.0, -3.0),
            mv(&["mouth_corner_{s}"], 4.0, 6.0, -3.0),
            mv(&["lip_upper_corner_{s}", "lip_lower_corner_{s}"], 4.5, 6.5, 0.0),
            mv(&["mouth_corner_upper_{s}"], 3.0, 4.5, 0.0),
            mv(&["mouth_corner_lower_{s}"], 3.0, 4.0, 0.0),
            mv(&["nasolabial_mid_{s}"], 2.0, 3.5, 0.0),
            mv(&["cheek_mid_{s}"], 1.5, 3.0, 0.0),
            mv(&["cheek_upper_{s}"], 0.0, 3.0, 0.0),
            mv(&["lip_upper_outer_{s}", "lip_lower_outer_{s}"], 1.5, 2.5, 0.0),
        ])),
        ("mouthFrown", cat(&[], &[
            mv(&["lip_corner_{s}"], 0.0, -5.0, 0.0),
            mv(&["mouth_corner_{s}", "lip_lower_corner_{s}", "lip_upper_corner_{s}"], 0.0, -3.0, 0.0),
            mv(&["mouth_corner_lower_{s}"], 0.0, -2.5, 0.0),
            mv(&["chin_corner_{s}"], 0.0, -1.0, 0.0),
        ])),
        ("mouthStretch", cat(&[], &[
            mv(&["lip_corner_{s}"], 5.0, -2.0, 0.0),
            mv(&["mouth_corner_{s}"], 3.0, -1.0, 0.0),
            mv(&["lip_upper_corner_{s}"], 3.0, 0.0, 0.0),
            mv(&["lip_lower_corner_{s}"], 3.0, -1.5, 0.0),
            mv(&["mouth_corner_lower_{s}"], 2.0, -1.5, 0.0),
            mv(&["lip_lower_outer_{s}"], 1.5, -1.0, 0.0),
        ])),
        ("mouthDimple", cat(&[], &[
            mv(&["lip_corner_{s}"], 2.0, 0.0, -3.0),
            mv(&["mouth_corner_{s}"], 1.0, 0.0, -2.0),
            mv(&["lip_upper_corner_{s}", "lip_lower_corner_{s}"], 0.0, 0.0, -1.5),
        ])),
        ("mouthPress", cat(&[], &[
            mv(&["lip_upper_inner_{s}", "lip_upper_outer_{s}"], 0.0, -1.2, 0.0),
            mv(&["lip_lower_inner_{s}", "lip_lower_outer_{s}"], 0.0, 1.2, 0.0),
            mv(&["lip_upper_mid"], 0.0, -1.2, 0.0),
            mv(&["lip_lower_mid"], 0.0, 1.2, 0.0),
            mv(&["lip_corner_{s}"], 0.8, 0.0, 0.0),
        ])),
        ("mouthUpperUp", cat(&[], &[
            mv(&["lip_upper_inner_{s}", "lip_upper_outer_{s}"], 0.0, 4.0, 0.0),
            mv(&["lip_upper_corner_{s}"], 0.0, 2.5, 0.0),
            mv(&["lip_upper_mid"], 0.0, 3.5, 0.0),
            mv(&["nasolabial_upper_{s}"], 0.0, 1.0, 0.0),
            mv(&["philtrum_corner_{s}"], 0.0, 1.5, 0.0),
        ])),
        ("mouthLowerDown", cat(&[], &[
            mv(&["lip_lower_inner_{s}", "lip_lower_outer_{s}"], 0.0, -4.5, 0.0),
            mv(&["lip_lower_corner_{s}"], 0.0, -2.5, 0.0),
            mv(&["lip_lower_mid"], 0.0, -4.5, 0.0),
        ])),
    ]
}

/// Recipes of both sides at once.
fn centre() -> Vec<(&'static str, Vec<Op>)> {
    use Op::*;
    let mv = |bones: &[&'static str], out: f32, up: f32, fwd: f32| bones.iter().map(|b| Loc(b, out, up, fwd)).collect::<Vec<_>>();
    let cat = |lead: &[Op], parts: &[Vec<Op>]| lead.iter().copied().chain(parts.iter().flatten().copied()).collect::<Vec<_>>();
    const UP: &[&str] = &["lip_upper_mid", "lip_upper_inner_{L}", "lip_upper_inner_{R}", "lip_upper_outer_{L}", "lip_upper_outer_{R}"];
    const LOW: &[&str] = &["lip_lower_mid", "lip_lower_inner_{L}", "lip_lower_inner_{R}", "lip_lower_outer_{L}", "lip_lower_outer_{R}"];
    vec![
        ("browInnerUp", cat(&[], &[
            mv(&["brow_inner_{L}", "brow_inner_{R}"], 0.0, 6.0, 0.0),
            mv(&["brow_mid"], 0.0, 4.5, 0.0),
            mv(&["forehead_inner_{L}", "forehead_inner_{R}"], 0.0, 3.0, 0.0),
            mv(&["brow_mid_{L}", "brow_mid_{R}"], 0.0, 2.5, 0.0),
            mv(&["aboveeye_inner_{L}", "aboveeye_inner_{R}"], 0.0, 1.5, 0.0),
        ])),
        ("cheekPuff", cat(&[], &[
            mv(&["cheek_mid_{L}", "cheek_lower_{L}", "cheek_mid_{R}", "cheek_lower_{R}"], 5.0, 0.0, 0.0),
            mv(&["mouth_corner_{L}", "mouth_corner_{R}"], 2.5, 0.0, 0.5),
            mv(&["jawline_{L}", "jawline_{R}"], 2.0, 0.0, 0.0),
            mv(&["nasolabial_mid_{L}", "nasolabial_mid_{R}"], 2.0, 0.0, 1.0),
        ])),
        ("jawOpen", cat(&[Jaw(14.0)], &[
            mv(&["lip_corner_{L}", "lip_corner_{R}"], -1.0, -4.0, 0.0),
            mv(&["mouth_corner_{L}", "mouth_corner_{R}"], 0.0, -3.0, 0.0),
            mv(&["lip_upper_corner_{L}", "lip_upper_corner_{R}"], 0.0, -2.0, 0.0),
        ])),
        ("jawForward", vec![Loc("jaw", 0.0, 0.0, 5.0)]),
        ("jawLeft", vec![Loc("jaw", 5.0, 0.0, 0.0)]),
        ("jawRight", vec![Loc("jaw", -5.0, 0.0, 0.0)]),
        ("mouthClose", vec![Close]),
        ("mouthLeft", vec![Lips(6.0)]),
        ("mouthRight", vec![Lips(-6.0)]),
        ("mouthPucker", vec![Pucker(6.0, 0.3)]),
        ("mouthFunnel", vec![Funnel(4.5, 0.15, 2.5)]),
        ("mouthRollUpper", mv(UP, 0.0, -2.5, -2.5)),
        ("mouthRollLower", mv(LOW, 0.0, 3.0, -2.5)),
        ("mouthShrugUpper", mv(UP, 0.0, 2.5, 1.0)),
        ("mouthShrugLower", cat(&[], &[mv(LOW, 0.0, 3.0, 1.5), mv(&["chin_upper"], 0.0, 2.5, 1.5), mv(&["chin_mid"], 0.0, 1.5, 1.0)])),
        ("tongueOut", vec![Tongue]),
        ("tongueOut_jawOpen", vec![TongueJaw]),
    ]
}

#[derive(Clone, Copy)]
struct Pose {
    t: Vec3,
    q: Quat,
    scale: Vec3,
}

impl Default for Pose {
    fn default() -> Self {
        Self { t: Vec3::ZERO, q: Quat::IDENTITY, scale: Vec3::ONE }
    }
}

/// A vertex a face bone moves: (primitive, vertex), rest position, (node, weight).
struct Skinned {
    at: (usize, usize),
    pos: Vec3,
    bones: [(usize, f32); 4],
}

struct Rig<'a> {
    node: HashMap<&'a str, usize>,
    parents: &'a [Option<usize>],
    head: Vec<Vec3>,
    rot: Vec<Quat>,
    pose: HashMap<usize, Pose>,
    verts: Vec<Skinned>,
    s: f32,
    gain: f32,
    lips_for_tongue: Option<Vec<(String, Vec3)>>,
    tongue: Option<(f32, f32)>,
}

impl Rig<'_> {
    fn has(&self, bone: &str) -> bool {
        self.node.contains_key(bone)
    }

    fn at(&self, bone: &str) -> Vec3 {
        self.node.get(bone).map_or(Vec3::ZERO, |&n| self.head[n])
    }

    fn mm(&self) -> f32 {
        0.001 * 1.1 * self.s * self.gain
    }

    fn move_by(&mut self, bone: &str, d: Vec3) {
        if let Some(&n) = self.node.get(bone) {
            self.pose.entry(n).or_default().t += d;
        }
    }

    fn turn(&mut self, bone: &str, axis: Vec3, deg: f32) {
        if let Some(&n) = self.node.get(bone) {
            let p = self.pose.entry(n).or_default();
            p.q = Quat::from_axis_angle(axis, deg.to_radians()) * p.q;
        }
    }

    fn lid_angle(&self, side: char, name: &str) -> f32 {
        let p = self.at(&format!("{name}_pivot_{side}"));
        let q = self.at(&format!("{name}_{side}"));
        (q.y - p.y).atan2(q.z - p.z).to_degrees()
    }

    fn lids(&mut self, side: char, upper: f32, lower: f32) {
        for (u, l) in UPPER.iter().zip(LOWER) {
            let (up, lp) = (format!("{u}_pivot_{side}"), format!("{l}_pivot_{side}"));
            if !(self.has(&up) && self.has(&lp)) {
                continue;
            }
            let gap = self.lid_angle(side, u) - self.lid_angle(side, l);
            self.turn(&up, Vec3::X, upper * gap);
            self.turn(&lp, Vec3::X, -lower * gap);
        }
    }

    fn delta_of(&self, n: usize, memo: &mut HashMap<usize, Mat4>) -> Mat4 {
        if let Some(m) = memo.get(&n) {
            return *m;
        }
        let parent = self.parents[n].map_or(Mat4::IDENTITY, |p| self.delta_of(p, memo));
        let own = self.pose.get(&n).map_or(Mat4::IDENTITY, |p| {
            let (h, r) = (self.head[n], self.rot[n]);
            Mat4::from_translation(h + p.t)
                * Mat4::from_quat(p.q * r)
                * Mat4::from_scale(p.scale)
                * Mat4::from_quat(r.inverse())
                * Mat4::from_translation(-h)
        });
        let m = parent * own;
        memo.insert(n, m);
        m
    }

    /// How far each of [`Rig::verts`] is from rest in the current pose.
    fn evaluate(&self) -> Vec<Vec3> {
        let mut memo = HashMap::new();
        self.verts
            .iter()
            .map(|v| {
                let (mut d, mut total) = (Vec3::ZERO, 0.0);
                for &(n, w) in &v.bones {
                    if w > 0.0 {
                        d += (self.delta_of(n, &mut memo).transform_point3(v.pos) - v.pos) * w;
                        total += w;
                    }
                }
                if total > 0.0 { d / total } else { d }
            })
            .collect()
    }

    fn weight(&self, v: &Skinned, pred: impl Fn(usize) -> bool) -> f32 {
        v.bones.iter().filter(|b| pred(b.0)).map(|b| b.1).sum()
    }

    fn tongue_nodes(&self) -> Vec<usize> {
        self.node.iter().filter(|(n, _)| n.starts_with("tongue")).map(|(_, &i)| i).collect()
    }

    /// The tongue's vertices, on whichever mesh, moved by `delta`.
    fn tongue_points(&self, delta: Option<&[Vec3]>) -> Vec<Vec3> {
        let nodes = self.tongue_nodes();
        self.verts
            .iter()
            .enumerate()
            .filter(|(_, v)| self.weight(v, |n| nodes.contains(&n)) > 0.5)
            .map(|(i, v)| v.pos + delta.map_or(Vec3::ZERO, |d| d[i]))
            .collect()
    }

    /// Out over the lower lip: the root stays, each bone further along slides
    /// further forward, and the part between the lips flattens and lies on the
    /// lower lip.
    fn tongue_out(&mut self) {
        let chain: Vec<&str> =
            ["tongue_0", "tongue_1", "tongue_2", "tongue_3", "tongue_end"].into_iter().filter(|b| self.has(b)).collect();
        if chain.len() < 2 {
            return;
        }
        let lip = self.at("lip_lower_mid");
        let s = self.s;
        let reach = self.tongue.map(|t| t.0).unwrap_or_else(|| {
            let tip = self.tongue_points(None).iter().map(|p| p.z).reduce(f32::max).unwrap_or(self.at(chain[chain.len() - 1]).z);
            (lip.z - tip).max(0.0) + 0.035 * s
        });
        // The bone after the root carries most of the slide, so the tongue comes
        // out whole instead of stretching.
        let links = chain.len() - 1;
        for (i, b) in chain.iter().skip(1).enumerate() {
            let share = if links == 1 { 1.0 } else if i == 0 { 0.6 } else { 0.4 / (links - 1) as f32 };
            self.move_by(b, Vec3::Z * share * reach);
        }
        // Abrams' tongue is 16 mm thick; out, it spreads thinner.
        if let Some(&n) = self.node.get(chain[1]) {
            let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| (self.rot[n] * a).y.abs());
            let up = (0..3).max_by(|&a, &b| axes[a].total_cmp(&axes[b])).unwrap_or(1);
            self.pose.entry(n).or_default().scale[up] = 0.7;
        }
        let lift = self.tongue.map(|t| t.1).unwrap_or_else(|| {
            let posed = self.evaluate();
            let band: Vec<f32> =
                self.tongue_points(Some(&posed)).iter().filter(|p| (p.z - lip.z).abs() < 0.006 * s).map(|p| p.y).collect();
            let mid = if self.has("lip_upper_mid") { (self.at("lip_upper_mid").y + lip.y) / 2.0 } else { lip.y };
            match (band.iter().copied().reduce(f32::min), band.iter().copied().reduce(f32::max)) {
                (Some(a), Some(b)) => mid - 0.002 * s - (a + b) / 2.0,
                _ => 0.0,
            }
        });
        self.tongue = Some((reach, lift));
        self.move_by(chain[1], Vec3::Y * lift);
        self.turn(chain[chain.len() - 1], Vec3::X, TONGUE_DROOP);
    }

    /// Lip moves parting the lips around the tongue at tongueOut: each lip bone
    /// goes as far as the skin it carries went into the tongue.
    fn tongue_lips(&mut self, face: &[bool]) -> Vec<(String, Vec3)> {
        if let Some(m) = &self.lips_for_tongue {
            return m.clone();
        }
        let kept = std::mem::take(&mut self.pose);
        self.tongue_out();
        let posed = self.evaluate();
        self.pose = kept;
        let s = self.s;
        let pts = self.tongue_points(Some(&posed));
        let bones: Vec<String> = LIPS_UP
            .iter()
            .chain(&LIPS_LOW)
            .flat_map(|n| ["L", "R"].map(|x| format!("{n}_{x}")))
            .chain(["lip_upper_mid".to_string(), "lip_lower_mid".to_string()])
            .filter(|b| self.has(b))
            .collect();
        let mut push: HashMap<String, f32> = HashMap::new();
        if !pts.is_empty() {
            for lower in [true, false] {
                let side: Vec<(&String, usize)> =
                    bones.iter().filter(|b| b.starts_with("lip_lower") == lower).map(|b| (b, self.node[b.as_str()])).collect();
                let nodes: Vec<usize> = side.iter().map(|b| b.1).collect();
                let need: Vec<f32> = self
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let total = self.weight(v, |n| nodes.contains(&n));
                        if !face[i] || total <= 0.3 {
                            return 0.0;
                        }
                        let near = pts.iter().filter(|p| (p.x - v.pos.x).hypot(p.z - v.pos.z) < 0.003 * s).map(|p| p.y);
                        let into = if lower { near.reduce(f32::min).map(|z| v.pos.y - z) } else { near.reduce(f32::max).map(|z| z - v.pos.y) };
                        into.unwrap_or(0.0).max(0.0) / total
                    })
                    .collect();
                for (b, node) in side {
                    let best = self
                        .verts
                        .iter()
                        .zip(&need)
                        .filter(|(v, _)| self.weight(v, |n| n == node) > 0.1)
                        .map(|(_, &n)| n)
                        .fold(0.0, f32::max);
                    push.insert(b.clone(), if best > 0.0 { (best + 0.0005 * s).min(0.015 * s) } else { 0.0 });
                }
            }
        }
        let mut moves = Vec::new();
        for b in &bones {
            // Both sides alike, so a tongue a hair off centre doesn't twist the mouth.
            let other = match b.strip_suffix("_L") {
                Some(n) => format!("{n}_R"),
                None => b.strip_suffix("_R").map_or(b.clone(), |n| format!("{n}_L")),
            };
            let p = push.get(b).copied().unwrap_or(0.0).max(push.get(&other).copied().unwrap_or(0.0));
            if p > 0.0 {
                let lower = b.starts_with("lip_lower");
                moves.push((b.clone(), Vec3::new(0.0, if lower { -p } else { p }, if lower { 0.3 } else { 0.15 } * p)));
            }
        }
        self.lips_for_tongue = Some(moves.clone());
        moves
    }

    /// How far the lower lip drops with jawOpen.
    fn jaw_drop(&self) -> f32 {
        let p = self.at("lip_lower_mid") - self.at("jaw");
        let a = 14.0_f32.to_radians();
        (-p.z * a.sin() + p.y * (1.0 - a.cos())).abs()
    }

    fn apply(&mut self, op: Op, side: char, sx: f32, half: bool, face: &[bool]) {
        let mm = self.mm();
        match op {
            Op::Loc(bone, out, up, fwd) => {
                let bone = bone.replace("{s}", &side.to_string()).replace("{L}", "L").replace("{R}", "R");
                let centre = !(bone.ends_with("_L") || bone.ends_with("_R"));
                // Centre bones moved by a sided key take half, so both sides make the whole.
                let f = if half && centre { 0.5 } else { 1.0 };
                let bx = if half { sx } else if bone.ends_with("_R") { -1.0 } else { 1.0 };
                self.move_by(&bone, Vec3::new(bx * out, up, fwd) * mm * f);
            }
            Op::Lids(u, l) => self.lids(side, u, l),
            Op::Eye(about_x, deg) => {
                let bone = if self.has(&format!("eye_{side}")) { format!("eye_{side}") } else { format!("eye_0_{side}") };
                self.turn(&bone, if about_x { Vec3::X } else { Vec3::Y * sx }, deg);
            }
            Op::Jaw(deg) => self.turn("jaw", Vec3::X, deg),
            Op::Lips(out) => {
                for n in LIPS_UP.iter().chain(&LIPS_LOW).chain(&["lip_corner", "mouth_corner"]) {
                    let k = if *n == "mouth_corner" { 0.5 } else { 1.0 };
                    for x in ["L", "R"] {
                        self.move_by(&format!("{n}_{x}"), Vec3::X * out * mm * k);
                    }
                }
                for n in ["lip_upper_mid", "lip_lower_mid"] {
                    self.move_by(n, Vec3::X * out * mm);
                }
            }
            Op::Pucker(fwd, gather) => self.pucker(fwd, gather, 0.0),
            Op::Funnel(fwd, gather, flare) => self.pucker(fwd, gather, flare),
            Op::Close => {
                let drop = self.jaw_drop() * self.gain;
                for (names, mid, k) in [(LIPS_LOW, "lip_lower_mid", 0.8), (LIPS_UP, "lip_upper_mid", -0.2)] {
                    for n in names {
                        for x in ["L", "R"] {
                            self.move_by(&format!("{n}_{x}"), Vec3::Y * k * drop);
                        }
                    }
                    self.move_by(mid, Vec3::Y * k * drop);
                }
            }
            Op::Tongue => {
                let moves = self.tongue_lips(face);
                self.tongue_out();
                for (b, d) in moves {
                    self.move_by(&b, d);
                }
            }
            Op::TongueJaw => {
                for (b, d) in self.tongue_lips(face) {
                    if b.starts_with("lip_upper") {
                        self.move_by(&b, -d);
                    }
                }
            }
        }
    }

    /// Lips forward (most in the middle) and gathered towards it; `flare` parts them.
    fn pucker(&mut self, fwd: f32, gather: f32, flare: f32) {
        let mm = self.mm();
        let gather = gather * self.gain;
        let corner = self.at("lip_corner_L").x.max(1.0e-4);
        let names: Vec<String> = LIPS_UP
            .iter()
            .chain(&LIPS_LOW)
            .chain(&["lip_corner"])
            .flat_map(|n| ["L", "R"].map(|x| format!("{n}_{x}")))
            .chain(["lip_upper_mid".to_string(), "lip_lower_mid".to_string()])
            .collect();
        for b in names {
            if !self.has(&b) {
                continue;
            }
            let p = self.at(&b);
            let mid = 1.0 - (p.x.abs() / corner).min(1.0);
            let dir = if b.contains("upper") { 1.0 } else if b.contains("lower") { -1.0 } else { 0.0 };
            self.move_by(&b, Vec3::new(-gather * p.x, dir * flare * mid * mm, fwd * (0.6 + 0.4 * mid) * mm));
        }
        for (x, sxx) in [("L", 1.0), ("R", -1.0)] {
            self.move_by(&format!("mouth_corner_{x}"), Vec3::new(-sxx * 2.0, 0.0, 1.0) * mm);
        }
    }
}

/// Deltas of the baked keys: per key, per [`Rig::verts`].
pub(super) struct Baked {
    pub names: Vec<String>,
    /// (primitive, vertex) of every row of the deltas.
    pub at: Vec<(usize, usize)>,
    pub deltas: Vec<Vec<Vec3>>,
    /// Per row: 0 outside the mouth, 1 just inside the lips, 2 deeper in.
    pub bag: Vec<u8>,
}

/// The model the recipes are applied to.
pub(super) struct Model<'a> {
    pub prims: &'a [CpuPrimitive],
    pub node_names: &'a [String],
    pub parents: &'a [Option<usize>],
    pub skin_joints: &'a [usize],
    pub node_world: &'a [Mat4],
}

fn mesh_name(p: &CpuPrimitive) -> &str {
    p.node_name.split_once('.').map(|(_, m)| m).unwrap_or(&p.node_name)
}

/// The hero's `face` entry, when its keys come from its own face bones.
pub(super) fn entry_for(glb: &Path) -> Option<Value> {
    let entry = super::hero_entry(glb)?;
    (entry["face"]["builder"].as_str() == Some("bonekeys.py")).then(|| entry["face"].clone())
}

pub(super) fn bake(face_cfg: &Value, model: &Model) -> Option<Baked> {
    let node: HashMap<&str, usize> = model.node_names.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    let n = model.node_names.len();
    let mut rig = Rig {
        node,
        parents: model.parents,
        head: model.node_world.iter().map(|m| m.transform_point3(Vec3::ZERO)).collect(),
        rot: model.node_world.iter().map(|m| m.to_scale_rotation_translation().1).collect(),
        pose: HashMap::new(),
        verts: Vec::new(),
        s: 1.0,
        gain: 1.0,
        lips_for_tongue: None,
        tongue: None,
    };
    let eye = |x: &str| [format!("eye_{x}"), format!("eye_0_{x}")].into_iter().find(|b| rig.has(b));
    let (eye_l, eye_r) = (eye("L")?, eye("R")?);
    rig.s = (rig.at(&eye_l).x - rig.at(&eye_r).x) / REF_SPACING;
    if !(rig.s > 0.1 && rig.has("lip_corner_L") && rig.has("jaw")) {
        return None;
    }
    // Only vertices a bone below the head pulls can move.
    let head = *rig.node.get("head")?;
    let below_head: Vec<bool> = (0..n)
        .map(|i| {
            let mut p = model.parents[i];
            while let Some(q) = p {
                if q == head {
                    return true;
                }
                p = model.parents[q];
            }
            false
        })
        .collect();
    let part = face_cfg["mesh"].as_str()?;
    let mut face = Vec::new();
    for (pi, prim) in model.prims.iter().enumerate() {
        let CpuVerts::Skinned(ref v) = prim.vertices else { continue };
        if prim.skin_idx != Some(0) {
            continue;
        }
        let mut used = vec![false; v.len()];
        prim.indices.iter().for_each(|&i| used[i as usize] = true);
        for (vi, x) in v.iter().enumerate() {
            let bones: [(usize, f32); 4] =
                std::array::from_fn(|k| model.skin_joints.get(x.joints[k] as usize).map_or((head, 0.0), |&j| (j, x.weights[k])));
            if used[vi] && bones.iter().any(|b| b.1 > 0.0 && below_head[b.0]) {
                face.push(mesh_name(prim) == part);
                rig.verts.push(Skinned { at: (pi, vi), pos: Vec3::from(x.pos), bones });
            }
        }
    }

    let gains = &face_cfg["bone_gain"];
    let gain = |name: &str, base: &str| gains[name].as_f64().or_else(|| gains[base].as_f64()).unwrap_or(1.0) as f32;
    let (mut names, mut deltas) = (Vec::new(), Vec::new());
    for (name, ops) in sided() {
        for (side, sx, long) in [('L', 1.0, "Left"), ('R', -1.0, "Right")] {
            let key = format!("{name}{long}");
            rig.pose.clear();
            rig.gain = gain(&key, name);
            ops.iter().for_each(|&op| rig.apply(op, side, sx, true, &face));
            names.push(key);
            deltas.push(rig.evaluate());
        }
    }
    for (side, long) in [('L', "Left"), ('R', "Right")] {
        rig.pose.clear();
        rig.lids(side, 0.75, 0.25);
        names.push(format!("eyeBlink{long}"));
        deltas.push(rig.evaluate());
    }
    for (name, ops) in centre() {
        rig.pose.clear();
        rig.gain = gain(name, name);
        ops.iter().for_each(|&op| rig.apply(op, 'L', 1.0, false, &face));
        names.push(name.to_string());
        deltas.push(rig.evaluate());
    }
    rig.pose.clear();

    // Iris size: the eyeball's front cap slides over the sphere.
    for (bone, long) in [(&eye_l, "Left"), (&eye_r, "Right")] {
        let node = rig.node[bone.as_str()];
        let ball: Vec<usize> = (0..rig.verts.len()).filter(|&i| !face[i] && rig.weight(&rig.verts[i], |n| n == node) > 0.5).collect();
        if ball.is_empty() {
            continue;
        }
        let c = ball.iter().map(|&i| rig.verts[i].pos).sum::<Vec3>() / ball.len() as f32;
        let pole = ball
            .iter()
            .map(|&i| (rig.verts[i].pos - c).normalize_or_zero())
            .filter(|u| u.z > 12.0_f32.to_radians().cos())
            .sum::<Vec3>()
            .normalize_or(Vec3::Z);
        for (key, k) in [("irisLarge", 1.3), ("irisSmall", 0.75)] {
            let mut d = vec![Vec3::ZERO; rig.verts.len()];
            for &i in &ball {
                let r = rig.verts[i].pos - c;
                let u = r.normalize_or_zero();
                let alpha = u.dot(pole).clamp(-1.0, 1.0).acos();
                let perp = (u - pole * u.dot(pole)).normalize_or_zero();
                let fade = super::smoothstep(0.0, 1.0, 1.0 - (alpha - 30.0_f32.to_radians()) / 25.0_f32.to_radians());
                let a = alpha * (1.0 + (k - 1.0) * fade);
                d[i] = c + (pole * a.cos() + perp * a.sin()) * r.length() - rig.verts[i].pos;
            }
            names.push(format!("{key}{long}"));
            deltas.push(d);
        }
    }

    // Props held on the face (Abrams' cigarette) ride the skin nearest their bone.
    for bone in face_cfg["attach"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let Some(&node) = rig.node.get(bone) else { continue };
        let at = rig.head[node];
        let Some(near) = (0..rig.verts.len())
            .filter(|&i| face[i])
            .min_by(|&a, &b| rig.verts[a].pos.distance_squared(at).total_cmp(&rig.verts[b].pos.distance_squared(at)))
        else {
            continue;
        };
        let prop: Vec<usize> = (0..rig.verts.len()).filter(|&i| rig.weight(&rig.verts[i], |n| n == node) > 0.5).collect();
        for d in &mut deltas {
            let v = d[near];
            prop.iter().for_each(|&i| d[i] = v);
        }
    }

    let bag = mouth_bag(&rig, &face);
    Some(Baked { names, at: rig.verts.iter().map(|v| v.at).collect(), deltas, bag })
}

/// Skin well behind the front surface between the lip corners, to darken.
fn mouth_bag(rig: &Rig, face: &[bool]) -> Vec<u8> {
    let s = rig.s;
    let (cx, up, low) = (rig.at("lip_corner_L").x, rig.at("lip_upper_mid"), rig.at("lip_lower_mid"));
    let lz = (up.y + low.y) / 2.0;
    let in_box = |p: Vec3| p.x.abs() < cx * 1.05 && p.y < up.y + 0.008 * s && p.y > lz - 0.045 * s;
    let cell = |p: Vec3| ((p.x / (0.003 * s)).round() as i32, (p.y / (0.003 * s)).round() as i32);
    let mut front: HashMap<(i32, i32), f32> = HashMap::new();
    for (v, _) in rig.verts.iter().zip(face).filter(|(v, &f)| f && in_box(v.pos)) {
        let e = front.entry(cell(v.pos)).or_insert(v.pos.z);
        *e = e.max(v.pos.z);
    }
    // A tongue and teeth in the face mesh (McGinnis') keep their colour.
    let own: Vec<usize> =
        rig.node.iter().filter(|(n, _)| n.starts_with("tongue") || n.ends_with("_teeth")).map(|(_, &i)| i).collect();
    rig.verts
        .iter()
        .zip(face)
        .map(|(v, &f)| {
            if !f || !in_box(v.pos) || rig.weight(v, |n| own.contains(&n)) > 0.5 {
                return 0;
            }
            let depth = front[&cell(v.pos)] - v.pos.z;
            let behind = up.z.max(low.z) - v.pos.z;
            if depth > 0.007 * s && behind > 0.014 * s {
                2
            } else if depth > 0.004 * s && behind > 0.006 * s {
                1
            } else {
                0
            }
        })
        .collect()
}
