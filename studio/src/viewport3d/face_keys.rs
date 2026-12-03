//! ARKit shape keys built from a hero's own head geometry with deadlockrigs'
//! face rules (`faces/<hero>.json`, evaluated by `tools/handkeys.py` in
//! https://github.com/Sirsyorrz/deadlockrigs, GPL-3.0-or-later; the rules ship
//! in `data/deadlockrigs/`).
//!
//! The rules describe each ARKit key as operations (move / turn / scale /
//! push / lid) applied to soft regions of the head (boxes, spheres, half
//! spaces, pieces, bone weights, geodesic and harmonic fields...). Positions
//! in the rules are millimetres from the head bone in Blender axes
//! (+x hero's left, −y forward, +z up); this module works in those axes and
//! converts back to the studio's model space (x, y up, z forward) at the end.
//!
//! Approximations versus handkeys.py: an eye's lid opening is measured once
//! per eye (not per 3° bin), and the generated mouth "bag" regions are empty
//! (the bag is extra geometry this loader does not build).

use glam::{Quat, Vec3};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

/// Input mesh of a head: every vertex of every head primitive.
pub struct HeadMesh<'a> {
    /// Model-space positions (studio axes, metres).
    pub pos: &'a [Vec3],
    /// Triangles over `pos`.
    pub tris: &'a [u32],
    /// Bone weights per vertex: (bone name, weight) pairs.
    pub bone_w: &'a [Vec<(String, f32)>],
    /// Material name per vertex.
    pub mat: &'a [String],
    /// Eyeball flag per vertex (from the piece split), left / right.
    pub ball: [&'a [bool]; 2],
    /// Head bone position (model space).
    pub head: Vec3,
}

/// Result: per ARKit key, a delta per input vertex (model space, metres).
pub type FaceKeys = Vec<(String, Vec<[f32; 3]>)>;

fn to_b(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.z, v.y)
}

fn from_b(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, -v.y)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sub(text: &str, side: Option<char>) -> String {
    match side {
        Some(s) => text.replace("{s}", &s.to_string()).replace("{S}", if s == 'L' { "Left" } else { "Right" }),
        None => text.to_string(),
    }
}

fn vec3(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    Some(Vec3::new(a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32))
}

fn mirror_point(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, v.z)
}

fn mirror_axis(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.y, -v.z)
}

fn num(v: &Value, key: &str, default: f32) -> f32 {
    v.get(key).and_then(|x| x.as_f64()).map(|x| x as f32).unwrap_or(default)
}

#[derive(PartialEq)]
struct Item(f32, u32);
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}

/// Sphere through points (least squares), as `sphere_fit` in keys.py.
fn sphere_fit(pts: &[Vec3]) -> Option<(Vec3, f32)> {
    if pts.len() < 4 {
        return None;
    }
    // Normal equations of [2x 2y 2z 1] · [cx cy cz k] = x²+y²+z².
    let mut a = [[0.0_f64; 4]; 4];
    let mut b = [0.0_f64; 4];
    for p in pts {
        let row = [2.0 * p.x as f64, 2.0 * p.y as f64, 2.0 * p.z as f64, 1.0];
        let rhs = (p.length_squared()) as f64;
        for i in 0..4 {
            for j in 0..4 {
                a[i][j] += row[i] * row[j];
            }
            b[i] += row[i] * rhs;
        }
    }
    // Gaussian elimination.
    for i in 0..4 {
        let piv = (i..4).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))?;
        a.swap(i, piv);
        b.swap(i, piv);
        if a[i][i].abs() < 1e-18 {
            return None;
        }
        for r in (i + 1)..4 {
            let f = a[r][i] / a[i][i];
            for c in i..4 {
                a[r][c] -= f * a[i][c];
            }
            b[r] -= f * b[i];
        }
    }
    let mut x = [0.0_f64; 4];
    for i in (0..4).rev() {
        let s: f64 = ((i + 1)..4).map(|c| a[i][c] * x[c]).sum();
        x[i] = (b[i] - s) / a[i][i];
    }
    let c = Vec3::new(x[0] as f32, x[1] as f32, x[2] as f32);
    let r2 = x[3] as f32 + c.length_squared();
    (r2 > 0.0).then(|| (c, r2.sqrt()))
}

/// Lid frame of one eye (Blender axes): gaze, lid axis, up, and the opening's
/// upper / lower margin elevation (degrees about the lid axis from the gaze).
#[derive(Clone, Copy)]
struct LidFrame {
    g: Vec3,
    m: Vec3,
    u: Vec3,
    hi: f32,
    lo: f32,
}

struct Face<'s> {
    painted: Option<[f32; 5]>,
    spec: &'s Value,
    p: Vec<Vec3>,
    origin: Vec3,
    comp: Vec<u32>,
    skin: Vec<bool>,
    balls: Vec<bool>,
    ball: [Option<Vec<bool>>; 2],
    eye_c: [Option<(Vec3, f32)>; 2],
    weights: HashMap<String, Vec<f32>>,
    mats: HashMap<String, Vec<bool>>,
    /// Welded neighbours with edge lengths.
    adj: Vec<Vec<(u32, f32)>>,
    lids: [Option<LidFrame>; 2],
    cache: HashMap<(String, bool), Vec<f32>>,
}

fn side_idx(s: char) -> usize {
    if s == 'L' {
        0
    } else {
        1
    }
}

impl<'s> Face<'s> {
    fn nw(&self) -> usize {
        self.p.len()
    }

    fn point(&self, v: &Value, side: Option<char>, mirror: bool) -> Option<Vec3> {
        if let Some(name) = v.as_str() {
            let name = sub(name, side);
            if let Some(s) = name.strip_prefix("eye_") {
                let s = s.chars().next()?;
                return self.eye_c[side_idx(s)].map(|(c, _)| c);
            }
            return None;
        }
        if v.get("lid").is_some() {
            let s = sub(v["lid"].as_str()?, side).chars().last()?;
            let (c, r) = self.eye_c[side_idx(s)]?;
            let f = self.lids[side_idx(s)]?;
            let phi = if v.get("part").and_then(|x| x.as_str()) == Some("lower") { f.lo } else { f.hi };
            let t = num(v, "t", 0.5);
            let e = (t - 0.5) * 50.0_f32.to_radians();
            let pr = phi.to_radians();
            let d = f.m * e.sin() + (f.g * pr.cos() + f.u * pr.sin()) * e.cos();
            return Some(c + d * r * num(v, "out", 1.0));
        }
        let q = vec3(v)?;
        Some(self.origin + if mirror { mirror_point(q) } else { q } / 1000.0)
    }

    fn vecv(&self, v: &Value, mirror: bool, axis: bool) -> Option<Vec3> {
        let q = vec3(v)?;
        Some(match (mirror, axis) {
            (false, _) => q,
            (true, true) => mirror_axis(q),
            (true, false) => mirror_point(q),
        })
    }

    fn geodesic(&self, seed: u32, limit: f32) -> Vec<f32> {
        let mut d = vec![f32::INFINITY; self.nw()];
        let mut heap = BinaryHeap::new();
        d[seed as usize] = 0.0;
        heap.push(Item(0.0, seed));
        while let Some(Item(dist, v)) = heap.pop() {
            if dist > d[v as usize] || dist > limit {
                continue;
            }
            for &(n, len) in &self.adj[v as usize] {
                let nd = dist + len;
                if nd < d[n as usize] && nd <= limit {
                    d[n as usize] = nd;
                    heap.push(Item(nd, n));
                }
            }
        }
        d
    }

    /// Edge-weighted Laplace field: 1 on `one`, 0 on `zero`, free elsewhere on `on`.
    fn harmonic(&self, one: &[bool], zero: &[bool], on: &[bool]) -> Vec<f32> {
        let n = self.nw();
        let mut w: Vec<f32> = (0..n).map(|i| if one[i] { 1.0 } else { 0.0 }).collect();
        let free: Vec<usize> = (0..n).filter(|&i| on[i] && !one[i] && !zero[i]).collect();
        if free.is_empty() {
            return w;
        }
        for _ in 0..600 {
            let mut change = 0.0_f32;
            for &i in &free {
                let (mut s, mut ws) = (0.0_f32, 0.0_f32);
                for &(j, len) in &self.adj[i] {
                    let k = 1.0 / len.max(1e-5);
                    let wj = if on[j as usize] || one[j as usize] { w[j as usize] } else { 0.0 };
                    s += k * wj;
                    ws += k;
                }
                if ws > 0.0 {
                    let nv = w[i] + 1.7 * (s / ws - w[i]);
                    change = change.max((nv - w[i]).abs());
                    w[i] = nv;
                }
            }
            if change < 1e-4 {
                break;
            }
        }
        for v in &mut w {
            *v = v.clamp(0.0, 1.0);
        }
        w
    }

    fn is_painted(&self, s: usize) -> bool {
        self.painted.is_some() && self.ball[s].is_none()
    }

    /// Patch axes in (x, z): along (out from the nose, tilted) and across (up).
    fn painted_axes(&self, s: usize) -> (glam::Vec2, glam::Vec2) {
        let t = self.painted.map(|p| p[4]).unwrap_or(0.0).to_radians();
        let sx = if s == 0 { 1.0 } else { -1.0 };
        (glam::Vec2::new(sx * t.cos(), t.sin()), glam::Vec2::new(-sx * t.sin(), t.cos()))
    }

    fn painted_uv(&self, s: usize, p: Vec3) -> Option<(f32, f32)> {
        let (c, _) = self.eye_c[s]?;
        let (along, across) = self.painted_axes(s);
        let d = glam::Vec2::new(p.x - c.x, p.z - c.z);
        Some((d.dot(along), d.dot(across)))
    }

    fn lid_angles(&self, s: usize, p: Vec3) -> Option<(f32, f32)> {
        if self.is_painted(s) {
            let (_, b) = self.painted_uv(s, p)?;
            let rv = self.painted?[1];
            return Some((b * 1000.0, 2000.0 * rv));
        }
        let (c, _) = self.eye_c[s]?;
        let f = self.lids[s]?;
        let d = (p - c).normalize_or_zero();
        let phi = (d.dot(f.u)).atan2(d.dot(f.g)).to_degrees();
        let mid = 0.5 * (f.hi + f.lo);
        Some((phi - mid, f.hi - f.lo))
    }

    fn region(&mut self, r: &Value, side: Option<char>, mirror: bool) -> Vec<f32> {
        let n = self.nw();
        if let Some(name) = r.as_str() {
            let name = sub(name, side);
            let key = (name.clone(), mirror);
            if let Some(w) = self.cache.get(&key) {
                return w.clone();
            }
            let regions = &self.spec["regions"];
            let def = regions.get(&name).cloned().or_else(|| {
                regions.as_object().and_then(|m| {
                    m.iter()
                        .find(|(t, _)| t.contains("{s}") && ['L', 'R'].iter().any(|s| sub(t, Some(*s)) == name))
                        .map(|(_, v)| v.clone())
                })
            });
            let w = def.map(|d| self.region(&d, side, mirror)).unwrap_or_else(|| vec![0.0; n]);
            self.cache.insert(key, w.clone());
            return w;
        }
        let soft_of = |r: &Value, base: f32| num(r, "soft", base);
        if let Some(b) = r.get("bone") {
            let names: Vec<String> = match b {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|x| sub(x, side)).collect(),
                _ => b.as_str().map(|x| vec![sub(x, side)]).unwrap_or_default(),
            };
            let mut w = vec![0.0; n];
            for nm in names {
                if let Some(bw) = self.weights.get(&nm) {
                    for i in 0..n {
                        w[i] += bw[i];
                    }
                }
            }
            return w.into_iter().map(|x| x.clamp(0.0, 1.0)).collect();
        }
        if let Some(c) = r.get("sphere").and_then(|v| self.point(v, side, mirror)) {
            let rr = num(r, "r", 10.0);
            let soft = soft_of(r, rr);
            return self.p.iter().map(|p| 1.0 - smoothstep(rr, rr + soft, (*p - c).length() * 1000.0)).collect();
        }
        if r.get("sphere").is_some() {
            return vec![0.0; n];
        }
        if let Some(c) = r.get("box").and_then(|v| self.point(v, side, mirror)) {
            let size = r.get("size").and_then(vec3).unwrap_or(Vec3::splat(10.0)).max(Vec3::splat(1e-3));
            let soft = soft_of(r, 1.0);
            return self
                .p
                .iter()
                .map(|p| 1.0 - smoothstep(1.0, 1.0 + soft, ((*p - c) * 1000.0 / size).length()))
                .collect();
        }
        if let Some(c) = r.get("geo").and_then(|v| self.point(v, side, mirror)) {
            let on: Vec<bool> = match r.get("on") {
                Some(o) => self.region(o, side, mirror).into_iter().map(|x| x > 0.5).collect(),
                None => self.skin.clone(),
            };
            let seed = (0..n as u32).filter(|&i| on[i as usize]).min_by(|&a, &b| {
                (self.p[a as usize] - c).length().total_cmp(&(self.p[b as usize] - c).length())
            });
            let rr = num(r, "r", 10.0);
            let soft = soft_of(r, rr);
            let Some(seed) = seed else { return vec![0.0; n] };
            let d = self.geodesic(seed, (rr + soft) / 1000.0 * 1.01);
            return d.into_iter().map(|x| if x.is_finite() { 1.0 - smoothstep(rr, rr + soft, x * 1000.0) } else { 0.0 }).collect();
        }
        if let Some(c) = r.get("half").and_then(|v| self.point(v, side, mirror)) {
            let nn = r.get("n").and_then(|v| self.vecv(v, mirror, false)).unwrap_or(Vec3::Z).normalize_or_zero();
            let soft = soft_of(r, 2.0) / 1000.0;
            return self.p.iter().map(|p| smoothstep(-soft / 2.0, soft / 2.0, (*p - c).dot(nn))).collect();
        }
        if let Some(l) = r.get("lid").and_then(|v| v.as_str()) {
            let s = sub(l, side).chars().last().unwrap_or('L');
            let soft = soft_of(r, 4.0);
            let upper = r.get("part").and_then(|x| x.as_str()).unwrap_or("upper") == "upper";
            return (0..n)
                .map(|i| {
                    let w = self.lid_angles(side_idx(s), self.p[i]).map(|(e, _)| smoothstep(-soft / 2.0, soft / 2.0, e)).unwrap_or(0.0);
                    if upper {
                        w
                    } else {
                        1.0 - w
                    }
                })
                .collect();
        }
        if let Some(m) = r.get("mat") {
            let names: Vec<&str> = match m {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
                _ => m.as_str().into_iter().collect(),
            };
            let mut w = vec![0.0; n];
            for nm in names {
                if let Some(mm) = self.mats.get(nm) {
                    for i in 0..n {
                        if mm[i] {
                            w[i] = 1.0;
                        }
                    }
                }
            }
            return w;
        }
        if r.get("bag").is_some() {
            return vec![0.0; n];
        }
        if let Some(pc) = r.get("piece").and_then(|v| v.as_str()) {
            return (0..n)
                .map(|i| match pc {
                    "skin" => self.skin[i] as u8 as f32,
                    "balls" => self.balls[i] as u8 as f32,
                    _ => (!self.skin[i] && !self.balls[i]) as u8 as f32,
                })
                .collect();
        }
        if let Some(inner) = r.get("pieces_near") {
            let min = num(r, "min", 0.5);
            let w = self.region(inner, side, mirror);
            let mut keep = std::collections::HashSet::new();
            for i in 0..n {
                if w[i] > min && !self.skin[i] && !self.balls[i] {
                    keep.insert(self.comp[i]);
                }
            }
            return (0..n).map(|i| keep.contains(&self.comp[i]) as u8 as f32).collect();
        }
        if let Some(all) = r.get("all").and_then(|v| v.as_array()) {
            let mut w = vec![1.0; n];
            for q in all.clone() {
                let wq = self.region(&q, side, mirror);
                for i in 0..n {
                    w[i] *= wq[i];
                }
            }
            return w;
        }
        if let Some(any) = r.get("any").and_then(|v| v.as_array()) {
            let mut w = vec![0.0_f32; n];
            for q in any.clone() {
                let wq = self.region(&q, side, mirror);
                for i in 0..n {
                    w[i] = w[i].max(wq[i]);
                }
            }
            return w;
        }
        if let Some(inner) = r.get("not") {
            return self.region(inner, side, mirror).into_iter().map(|x| 1.0 - x).collect();
        }
        if let (Some(t), Some(of)) = (r.get("times").and_then(|v| v.as_f64()), r.get("of")) {
            return self.region(of, side, mirror).into_iter().map(|x| x * t as f32).collect();
        }
        if let Some(inner) = r.get("whole") {
            let w = self.region(inner, side, mirror);
            let mut sum: HashMap<u32, (f32, u32)> = HashMap::new();
            for i in 0..n {
                let e = sum.entry(self.comp[i]).or_insert((0.0, 0));
                e.0 += w[i];
                e.1 += 1;
            }
            return (0..n)
                .map(|i| {
                    if self.skin[i] {
                        w[i]
                    } else {
                        let (s, c) = sum[&self.comp[i]];
                        s / c.max(1) as f32
                    }
                })
                .collect();
        }
        if let (Some(ramp), Some(of)) = (r.get("ramp").and_then(vec2), r.get("of")) {
            return self.region(of, side, mirror).into_iter().map(|x| smoothstep(ramp.0, ramp.1, x)).collect();
        }
        if let (Some(times), Some(of)) = (r.get("smooth").and_then(|v| v.as_u64()), r.get("of")) {
            let mut w = self.region(of, side, mirror);
            for _ in 0..times {
                let prev = w.clone();
                for i in 0..n {
                    if self.adj[i].is_empty() {
                        continue;
                    }
                    let avg: f32 = self.adj[i].iter().map(|&(j, _)| prev[j as usize]).sum::<f32>() / self.adj[i].len() as f32;
                    w[i] = 0.5 * prev[i] + 0.5 * avg;
                }
            }
            return w;
        }
        if let Some(h) = r.get("harmonic") {
            let one: Vec<bool> = self.region(&h["one"], side, mirror).into_iter().map(|x| x > 0.5).collect();
            let zero: Vec<bool> = self
                .region(&h["zero"], side, mirror)
                .into_iter()
                .zip(&one)
                .map(|(x, o)| x > 0.5 && !o)
                .collect();
            let skin_only = r.get("skin_only").and_then(|v| v.as_bool()).unwrap_or(true);
            let on: Vec<bool> = if skin_only { self.skin.clone() } else { vec![true; n] };
            let w = self.harmonic(&one, &zero, &on);
            return (0..n).map(|i| if on[i] { w[i] } else { 0.0 }).collect();
        }
        vec![0.0; n]
    }

    fn op(&mut self, o: &Value, side: Option<char>, mirror: bool, t: f32) -> Vec<Vec3> {
        let n = self.nw();
        if let Some(k) = o.get("key").and_then(|v| v.as_str()) {
            let tt = if (t - 0.5).abs() < 1e-6 { o.get("mid").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(t) } else { t };
            let times = num(o, "times", 1.0);
            return self.key(&sub(k, side), tt).into_iter().map(|d| d * times).collect();
        }
        let Some(kind) = ["move", "turn", "scale", "push", "lid"].into_iter().find(|k| o.get(*k).is_some()) else {
            return vec![Vec3::ZERO; n];
        };
        let mut w = self.region(&o[kind], side, mirror);
        if !o.get("balls").and_then(|v| v.as_bool()).unwrap_or(false) {
            for i in 0..n {
                if self.balls[i] {
                    w[i] = 0.0;
                }
            }
        }
        if let Some(mask) = o.get("mask") {
            let m = self.region(mask, side, mirror);
            for i in 0..n {
                w[i] *= m[i];
            }
        }
        match kind {
            "move" => {
                let by = o.get("by").and_then(|v| self.vecv(v, mirror, false)).unwrap_or(Vec3::ZERO) / 1000.0 * t;
                w.iter().map(|&x| by * x).collect()
            }
            "turn" => {
                let Some(c) = o.get("about").and_then(|v| self.point(v, side, mirror)) else { return vec![Vec3::ZERO; n] };
                let axis = match o.get("axis") {
                    Some(Value::String(a)) => {
                        let s = sub(a, side).chars().last().unwrap_or('L');
                        self.lids[side_idx(s)].map(|f| f.m).unwrap_or(Vec3::X)
                    }
                    Some(v) => self.vecv(v, mirror, true).unwrap_or(Vec3::X),
                    None => Vec3::X,
                }
                .normalize_or_zero();
                let deg = num(o, "deg", 0.0);
                (0..n)
                    .map(|i| {
                        let q = Quat::from_axis_angle(axis, (deg * t * w[i]).to_radians());
                        c + q * (self.p[i] - c) - self.p[i]
                    })
                    .collect()
            }
            "scale" => {
                let Some(c) = o.get("about").and_then(|v| self.point(v, side, mirror)) else { return vec![Vec3::ZERO; n] };
                let f = match o.get("by") {
                    Some(Value::Array(_)) => o.get("by").and_then(vec3).unwrap_or(Vec3::ONE),
                    Some(v) => Vec3::splat(v.as_f64().unwrap_or(1.0) as f32),
                    None => Vec3::ONE,
                };
                (0..n).map(|i| (self.p[i] - c) * ((f - Vec3::ONE) * t) * w[i]).collect()
            }
            "push" => {
                // Along the welded normal, estimated from neighbours (outward from the centroid).
                let by = num(o, "by", 0.0) / 1000.0 * t;
                (0..n)
                    .map(|i| {
                        let nb = &self.adj[i];
                        let avg = if nb.is_empty() {
                            self.p[i]
                        } else {
                            nb.iter().map(|&(j, _)| self.p[j as usize]).sum::<Vec3>() / nb.len() as f32
                        };
                        let mut nrm = (self.p[i] - avg).normalize_or_zero();
                        if nrm.dot(self.p[i] - self.origin) < 0.0 {
                            nrm = -nrm;
                        }
                        nrm * by * w[i]
                    })
                    .collect()
            }
            _ => {
                // lid: turn about the eye by a fraction of the opening.
                let s = o.get("eye").and_then(|v| v.as_str()).map(|e| sub(e, side)).and_then(|e| e.chars().last()).unwrap_or('L');
                let si = side_idx(s);
                if self.is_painted(si) {
                    // Painted lid: squash the patch across (handkeys.py painted_lid).
                    let Some([ru, rv, ..]) = self.painted else { return vec![Vec3::ZERO; n] };
                    let (_, across) = self.painted_axes(si);
                    let f = num(o, "close", 0.0);
                    let upper = o.get("part").and_then(|v| v.as_str()).unwrap_or("upper") == "upper";
                    return (0..n)
                        .map(|i| {
                            let Some((a, b)) = self.painted_uv(si, self.p[i]) else { return Vec3::ZERO };
                            let rho = ((a / ru).powi(2) + (b / rv).powi(2)).sqrt();
                            let fade = 1.0 - smoothstep(1.0, 1.9, rho);
                            let dv = if upper { -f * (b + rv) } else { f * (rv - b) } * fade * w[i] * t;
                            Vec3::new(across.x * dv, 0.0, across.y * dv)
                        })
                        .collect();
                }
                let (Some((c, _)), Some(f)) = (self.eye_c[si], self.lids[si]) else { return vec![Vec3::ZERO; n] };
                let close = num(o, "close", 0.0);
                let sign = if o.get("part").and_then(|v| v.as_str()).unwrap_or("upper") == "upper" { 1.0 } else { -1.0 };
                let gap = f.hi - f.lo;
                (0..n)
                    .map(|i| {
                        let q = Quat::from_axis_angle(f.m, (gap * close * sign * t * w[i]).to_radians());
                        c + q * (self.p[i] - c) - self.p[i]
                    })
                    .collect()
            }
        }
    }

    fn key(&mut self, name: &str, t: f32) -> Vec<Vec3> {
        let n = self.nw();
        let keys = &self.spec["keys"];
        let (ops, side) = if let Some(o) = keys.get(name) {
            (o.clone(), None)
        } else {
            let Some(m) = keys.as_object() else { return vec![Vec3::ZERO; n] };
            let found = m.iter().find_map(|(k, v)| {
                if !k.contains("{S}") {
                    return None;
                }
                ['L', 'R'].into_iter().find(|s| sub(k, Some(*s)) == name).map(|s| (v.clone(), Some(s)))
            });
            match found {
                Some(f) => f,
                None => return vec![Vec3::ZERO; n],
            }
        };
        let mut out = vec![Vec3::ZERO; n];
        for o in ops.as_array().cloned().unwrap_or_default() {
            let parts: Vec<Vec<Vec3>> = if let Some(s) = side {
                vec![self.op(&o, Some(s), s == 'R', t)]
            } else if o.get("sym").and_then(|v| v.as_bool()).unwrap_or(false) {
                vec![self.op(&o, Some('L'), false, t), self.op(&o, Some('R'), true, t)]
            } else {
                vec![self.op(&o, None, false, t)]
            };
            for d in parts {
                for i in 0..n {
                    out[i] += d[i];
                }
            }
        }
        out
    }

    fn key_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(m) = self.spec["keys"].as_object() {
            for k in m.keys() {
                if k.contains("{S}") {
                    out.push(sub(k, Some('L')));
                    out.push(sub(k, Some('R')));
                } else {
                    out.push(k.clone());
                }
            }
        }
        out
    }
}

fn vec2(v: &Value) -> Option<(f32, f32)> {
    let a = v.as_array()?;
    Some((a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32))
}

/// Build every ARKit key for a head from its face spec. Returns `None` when the
/// head has no usable skin.
pub fn build_face_keys(spec: &Value, mesh: &HeadMesh, painted: Option<[f32; 5]>) -> Option<FaceKeys> {
    let nv = mesh.pos.len();
    if nv == 0 || mesh.tris.len() < 3 {
        return None;
    }
    // Weld (Blender axes, metres).
    let mut weld_of = Vec::with_capacity(nv);
    let mut by_key: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut p: Vec<Vec3> = Vec::new();
    for v in mesh.pos {
        let b = to_b(*v);
        let k = ((b.x / 1e-5).round() as i64, (b.y / 1e-5).round() as i64, (b.z / 1e-5).round() as i64);
        let id = *by_key.entry(k).or_insert_with(|| {
            p.push(b);
            (p.len() - 1) as u32
        });
        weld_of.push(id);
    }
    let nw = p.len();
    let mut adj: Vec<Vec<(u32, f32)>> = vec![Vec::new(); nw];
    for t in mesh.tris.chunks_exact(3) {
        let w = [weld_of[t[0] as usize], weld_of[t[1] as usize], weld_of[t[2] as usize]];
        for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
            if a != b && !adj[a as usize].iter().any(|&(x, _)| x == b) {
                let len = (p[a as usize] - p[b as usize]).length();
                adj[a as usize].push((b, len));
                adj[b as usize].push((a, len));
            }
        }
    }
    // Components.
    let mut comp = vec![u32::MAX; nw];
    let mut nc = 0u32;
    for s in 0..nw {
        if comp[s] != u32::MAX {
            continue;
        }
        let mut stack = vec![s as u32];
        comp[s] = nc;
        while let Some(v) = stack.pop() {
            for &(n, _) in &adj[v as usize] {
                if comp[n as usize] == u32::MAX {
                    comp[n as usize] = nc;
                    stack.push(n);
                }
            }
        }
        nc += 1;
    }
    let mut ball: [Option<Vec<bool>>; 2] = [None, None];
    // (painted heroes reset `ball` below, after the eyeball mask is built)
    let mut balls = vec![false; nw];
    for s in 0..2 {
        let mut m = vec![false; nw];
        let mut any = false;
        for (i, &b) in mesh.ball[s].iter().enumerate() {
            if b {
                m[weld_of[i] as usize] = true;
                balls[weld_of[i] as usize] = true;
                any = true;
            }
        }
        if any {
            ball[s] = Some(m);
        }
    }
    let mut sizes = vec![0usize; nc as usize];
    for i in 0..nw {
        if !balls[i] {
            sizes[comp[i] as usize] += 1;
        }
    }
    let skin_c = (0..nc as usize).max_by_key(|&c| sizes[c])? as u32;
    let skin: Vec<bool> = comp.iter().map(|&c| c == skin_c).collect();

    let mut weights: HashMap<String, Vec<f32>> = HashMap::new();
    for (i, bw) in mesh.bone_w.iter().enumerate() {
        for (name, w) in bw {
            let e = weights.entry(name.clone()).or_insert_with(|| vec![0.0; nw]);
            let wi = weld_of[i] as usize;
            e[wi] = e[wi].max(*w);
        }
    }
    let mut mats: HashMap<String, Vec<bool>> = HashMap::new();
    for (i, m) in mesh.mat.iter().enumerate() {
        mats.entry(m.clone()).or_insert_with(|| vec![false; nw])[weld_of[i] as usize] = true;
    }

    let origin = to_b(mesh.head);
    // Painted eyes (eyeballs hidden behind the skin): the balls stay still and
    // the eye is a patch on the skin centred on the front surface.
    if painted.is_some() {
        ball = [None, None];
    }
    let mut eye_c: [Option<(Vec3, f32)>; 2] = [None, None];
    for s in 0..2 {
        if let Some(m) = &ball[s] {
            let pts: Vec<Vec3> = (0..nw).filter(|&i| m[i]).map(|i| p[i]).collect();
            eye_c[s] = sphere_fit(&pts).filter(|(_, r)| *r < 0.05);
        } else if let Some([_, rv, px, pz, _]) = painted {
            let x = if s == 0 { px } else { -px };
            // Front-most skin vertex around (x, z): the patch centre on the surface.
            let near = (0..nw)
                .filter(|&i| skin[i] && (p[i].x - x).hypot(p[i].z - pz) < 0.004)
                .min_by(|&a, &b| p[a].y.total_cmp(&p[b].y));
            if let Some(i) = near {
                eye_c[s] = Some((Vec3::new(x, p[i].y, pz), rv));
            }
        }
    }

    // Lid frames from the eyes config and the skin around each eyeball.
    let eyes_cfg = &spec["eyes"];
    let gaze0 = eyes_cfg.get("gaze").and_then(vec3).unwrap_or(Vec3::new(0.0, -1.0, 0.0)).normalize_or_zero();
    let axis0 = eyes_cfg.get("lid_axis").and_then(vec3).unwrap_or(Vec3::X).normalize_or_zero();
    let mut lids: [Option<LidFrame>; 2] = [None, None];
    for s in 0..2 {
        let Some((c, r)) = eye_c[s] else { continue };
        let (g, m) = if s == 1 { (mirror_point(gaze0), mirror_axis(axis0)) } else { (gaze0, axis0) };
        let u = m.cross(g).normalize_or_zero();
        let u = if u.z < 0.0 { -u } else { u };
        // The opening = the widest angular gap with no skin around the gaze, over
        // the central band of the eye (the lid margins bound it above / below).
        let mut phis: Vec<f32> = Vec::new();
        for i in 0..nw {
            if !skin[i] {
                continue;
            }
            let d = p[i] - c;
            let dist = d.length();
            if dist > r * 1.4 || dist < r * 0.6 || d.dot(g) <= 0.0 {
                continue;
            }
            let dn = d / dist.max(1e-9);
            if dn.dot(m).abs() > 0.2 {
                continue;
            }
            phis.push(dn.dot(u).atan2(dn.dot(g)).to_degrees());
        }
        phis.sort_by(f32::total_cmp);
        let (mut hi, mut lo) = (25.0_f32, -25.0_f32);
        let mut best = 0.0_f32;
        for w in phis.windows(2) {
            let (a0, a1) = (w[0], w[1]);
            // The gap must contain (or sit right next to) the gaze line.
            if a0 < 12.0 && a1 > -12.0 && a1 - a0 > best {
                best = a1 - a0;
                lo = a0;
                hi = a1;
            }
        }
        if best < 8.0 {
            (hi, lo) = (25.0, -25.0);
        }
        if std::env::var_os("SOF_DEBUG_FACE").is_some() {
            eprintln!("eye {s}: c={c:?} r={r:.4} lid hi={hi:.1} lo={lo:.1}");
        }
        lids[s] = Some(LidFrame { g, m, u, hi, lo });
    }

    let mut face = Face {
        painted,
        spec,
        p,
        origin,
        comp,
        skin,
        balls,
        ball,
        eye_c,
        weights,
        mats,
        adj,
        lids,
        cache: HashMap::new(),
    };

    let mut out: FaceKeys = Vec::new();
    for name in face.key_names() {
        let d = face.key(&name, 1.0);
        let per_vertex: Vec<[f32; 3]> = weld_of.iter().map(|&w| from_b(d[w as usize]).to_array()).collect();
        out.push((name, per_vertex));
    }
    // Eye looks: turn each eyeball about its centre (the eyes config gives the angles).
    for (s, side) in [(0usize, "Left"), (1, "Right")] {
        let (Some((c, _)), Some(m)) = (face.eye_c[s], face.ball[s].clone()) else { continue };
        let f = face.lids[s].unwrap_or(LidFrame { g: gaze0, m: axis0, u: Vec3::Z, hi: 20.0, lo: -20.0 });
        let sx = if s == 0 { 1.0 } else { -1.0 };
        for (key, axis, deg) in [
            ("eyeLookUp", f.m, -num(eyes_cfg, "up", 12.0)),
            ("eyeLookDown", f.m, num(eyes_cfg, "down", 14.0)),
            ("eyeLookIn", f.u, -sx * num(eyes_cfg, "in", 18.0)),
            ("eyeLookOut", f.u, sx * num(eyes_cfg, "out", 18.0)),
        ] {
            let q = Quat::from_axis_angle(axis.normalize_or_zero(), deg.to_radians());
            let d: Vec<Vec3> = (0..face.nw()).map(|i| if m[i] { c + q * (face.p[i] - c) - face.p[i] } else { Vec3::ZERO }).collect();
            out.push((format!("{key}{side}"), weld_of.iter().map(|&w| from_b(d[w as usize]).to_array()).collect()));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_and_turn_ops_follow_the_spec_units() {
        // A strip of 3 vertices in front of the head bone (studio axes, z forward).
        let pos = vec![Vec3::new(0.0, 0.0, 0.10), Vec3::new(0.01, 0.0, 0.10), Vec3::new(0.0, 0.01, 0.10)];
        let tris = vec![0, 1, 2];
        let bw = vec![vec![("head".to_string(), 1.0)]; 3];
        let mat = vec!["skin".to_string(); 3];
        let none = vec![false; 3];
        let mesh = HeadMesh { pos: &pos, tris: &tris, bone_w: &bw, mat: &mat, ball: [&none, &none], head: Vec3::ZERO };
        // Region: everything; key "up" moves 10 mm up (Blender +z = studio +y).
        let spec = serde_json::json!({
            "regions": {"all_of_it": {"piece": "skin"}},
            "keys": {"up": [{"move": "all_of_it", "by": [0, 0, 10]}],
                     "spin": [{"turn": "all_of_it", "about": [0, 0, 0], "axis": [0, 0, 1], "deg": 90}]}
        });
        let keys = build_face_keys(&spec, &mesh, None).expect("keys");
        let up = &keys.iter().find(|(n, _)| n == "up").unwrap().1;
        for d in up {
            assert!((d[1] - 0.010).abs() < 1e-6 && d[0].abs() < 1e-6 && d[2].abs() < 1e-6, "{d:?}");
        }
        let spin = &keys.iter().find(|(n, _)| n == "spin").unwrap().1;
        // A point 10 cm in front, turned 90° about Blender +z (studio +y), ends on the side.
        let moved = Vec3::from(pos[0]) + Vec3::from(spin[0]);
        assert!(moved.z.abs() < 1e-4 && (moved.x.abs() - 0.10).abs() < 1e-4, "{moved:?}");
    }

    #[test]
    fn sided_keys_mirror_for_the_right() {
        let pos = vec![Vec3::new(0.03, 0.0, 0.1), Vec3::new(-0.03, 0.0, 0.1), Vec3::new(0.0, 0.02, 0.1)];
        let tris = vec![0, 1, 2];
        let bw = vec![vec![]; 3];
        let mat = vec!["skin".to_string(); 3];
        let none = vec![false; 3];
        let mesh = HeadMesh { pos: &pos, tris: &tris, bone_w: &bw, mat: &mat, ball: [&none, &none], head: Vec3::ZERO };
        // The left key affects things near +x (hero's left) and moves them outward (+x).
        let spec = serde_json::json!({
            "regions": {},
            "keys": {"pull{S}": [{"move": {"sphere": [30, -100, 0], "r": 5, "soft": 5}, "by": [4, 0, 0]}]}
        });
        let keys = build_face_keys(&spec, &mesh, None).expect("keys");
        let l = &keys.iter().find(|(n, _)| n == "pullLeft").unwrap().1;
        let r = &keys.iter().find(|(n, _)| n == "pullRight").unwrap().1;
        assert!(l[0][0] > 0.003 && l[1][0].abs() < 1e-6, "left moves the left point out: {l:?}");
        assert!(r[1][0] < -0.003 && r[0][0].abs() < 1e-6, "right mirrors: {r:?}");
    }
}

/// `data/deadlockrigs` next to the project (walking up from `start`).
pub fn rig_data_dir(start: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let cand = d.join("data/deadlockrigs");
        if cand.join("heroes.json").is_file() {
            return Some(cand);
        }
        dir = d.parent();
    }
    None
}

/// A hero's face rules plus its painted-eye layout (heroes.json `painted_eye`:
/// half width, half height, x, height, tilt° — eyes drawn on the skin, Shiv / Haze).
pub struct FaceSpec {
    pub rules: Value,
    pub painted: Option<[f32; 5]>,
}

/// The face rule file for a hero model (`.../vampirebat.glb` → `faces/mina.json`),
/// only for heroes built by deadlockrigs' region rules (handkeys.py).
pub fn face_spec_for(glb: &std::path::Path) -> Option<FaceSpec> {
    let stem = glb.file_stem()?.to_str()?.to_ascii_lowercase();
    let dir = rig_data_dir(glb)?;
    let heroes: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("heroes.json")).ok()?).ok()?;
    let entry = heroes.as_array()?.iter().find(|h| {
        h.get("model")
            .and_then(|m| m.as_str())
            .and_then(|m| m.rsplit('/').next())
            .map(|f| f.trim_end_matches(".vmdl").eq_ignore_ascii_case(&stem))
            .unwrap_or(false)
            || h.get("slug").and_then(|s| s.as_str()) == Some(stem.as_str())
    })?;
    if entry["face"]["builder"].as_str() != Some("handkeys.py") {
        return None;
    }
    let slug = entry.get("slug")?.as_str()?;
    let rules = serde_json::from_str(&std::fs::read_to_string(dir.join("faces").join(format!("{slug}.json"))).ok()?).ok()?;
    let painted = entry["face"]["painted_eye"].as_array().and_then(|a| {
        let v: Vec<f32> = a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
        (v.len() == 5).then(|| [v[0], v[1], v[2], v[3], v[4]])
    });
    Some(FaceSpec { rules, painted })
}

/// Build the hero's ARKit shape keys (when deadlockrigs has face rules for
/// this model) and attach each primitive's share as `face_morph`. Returns the
/// key names (empty when the model has no face rules).
pub(super) fn attach_face_morphs(
    glb: &std::path::Path,
    prims: &mut [super::CpuPrimitive],
    node_names: &[String],
    skin_joints: &[usize],
    head_node: usize,
    head_origin: Vec3,
) -> Vec<String> {
    use super::{CpuVerts, FacePrimRole};
    let Some(face_spec) = face_spec_for(glb) else {
        return Vec::new();
    };
    let spec = face_spec.rules;
    let Some(hj) = skin_joints.iter().position(|&n| n == head_node) else {
        return Vec::new();
    };
    let hj = hj as f32;
    // Head = visible skin-0 primitives with at least a third of their vertices on the head joint.
    let mut members: Vec<(usize, usize)> = Vec::new(); // (prim index, first vertex in the combined mesh)
    let (mut pos, mut tris, mut bw, mut mat, mut bl, mut br) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    for (pi, p) in prims.iter().enumerate() {
        let CpuVerts::Skinned(ref v) = p.vertices else { continue };
        if p.skin_idx != Some(0) || p.default_hidden || v.is_empty() {
            continue;
        }
        let on_head = v.iter().filter(|x| (0..4).any(|k| (x.joints[k] - hj).abs() < 0.5 && x.weights[k] > 0.3)).count();
        if on_head * 3 < v.len() {
            continue;
        }
        let base = pos.len();
        members.push((pi, base));
        for x in v {
            pos.push(Vec3::from(x.pos));
            bw.push(
                (0..4)
                    .filter(|&k| x.weights[k] > 0.0)
                    .filter_map(|k| skin_joints.get(x.joints[k] as usize).and_then(|&n| node_names.get(n)).map(|nm| (nm.clone(), x.weights[k])))
                    .collect::<Vec<_>>(),
            );
            mat.push(p.mat_name.clone());
            let eye = p.face_role == FacePrimRole::Eyeball;
            bl.push(eye && x.pos[0] > head_origin.x);
            br.push(eye && x.pos[0] <= head_origin.x);
        }
        tris.extend(p.indices.iter().map(|i| i + base as u32));
    }
    if members.is_empty() {
        return Vec::new();
    }
    let mesh = HeadMesh { pos: &pos, tris: &tris, bone_w: &bw, mat: &mat, ball: [&bl, &br], head: head_origin };
    let Some(keys) = build_face_keys(&spec, &mesh, face_spec.painted) else {
        return Vec::new();
    };
    let names: Vec<String> = keys.iter().map(|(n, _)| n.clone()).collect();
    for (mi, &(pi, base)) in members.iter().enumerate() {
        let n = match &prims[pi].vertices {
            CpuVerts::Skinned(v) => v.len(),
            CpuVerts::Static(v) => v.len(),
        };
        let _ = mi;
        let mut morph = Vec::new();
        for (ki, (_, d)) in keys.iter().enumerate() {
            let slice = &d[base..base + n];
            if slice.iter().any(|v| v.iter().any(|c| c.abs() > 1e-6)) {
                morph.push((ki as u16, slice.to_vec()));
            }
        }
        prims[pi].face_morph = morph;
    }
    names
}
