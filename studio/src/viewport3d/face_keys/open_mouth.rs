//! Opens a sculpted-closed mouth and builds a bag behind it, for face specs
//! with `"open": true`. Ported from deadlockrigs `open_mouth` and the parts of
//! `Rig` it needs (`tools/keys.py`, `tools/facegeo.py`, commit c9905a12,
//! GPL-3.0-or-later). Geometry is handled in Blender axes (+x hero's left,
//! −y forward, +z up), in metres.

use super::{from_b, smoothstep, sphere_fit, to_b};
use glam::Vec3;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// Eye centre spacing the reference thresholds were measured on.
const REF_SPACING: f32 = 0.088;
const RINGS: usize = 10;

/// The head to open: positions and normals in model (studio) axes.
pub struct Head<'a> {
    pub pos: &'a [Vec3],
    pub nrm: &'a [Vec3],
    pub tris: &'a [u32],
    pub mat: &'a [String],
    pub ball: [&'a [bool]; 2],
    /// Head bone and jaw bone positions.
    pub origin: Vec3,
    pub jaw: Option<Vec3>,
}

#[derive(Default)]
pub struct Config {
    /// Eye centres (model axes) for heads whose eyeballs are not among the
    /// head's vertices.
    pub eyes: [Option<Vec3>; 2],
    /// Painted eyes: (x, z) of the left one, metres.
    pub painted_eye: Option<(f32, f32)>,
    /// Lowest z of the bag, millimetres from the head bone.
    pub floor_mm: Option<f32>,
    pub wrap: bool,
    /// Hints for hard lip lines, millimetres from the head bone.
    pub lip_mid: Option<Vec3>,
    pub lip_path: Option<Vec<Vec3>>,
}

/// The mouth bag: its own vertices (model axes) and which lip each follows
/// (1 upper, −1 lower, 0 the back).
pub struct Bag {
    pub pos: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    pub side: Vec<i8>,
}

/// What to change on the head.
#[derive(Default)]
pub struct Opened {
    /// Input triangles that joined the lips and must go.
    pub dropped: Vec<usize>,
    /// New vertices: (source vertex, position in model axes).
    pub copies: Vec<(u32, Vec3)>,
    /// (input triangle, corner, index into `copies`).
    pub rewire: Vec<(usize, usize, usize)>,
    pub bag: Option<Bag>,
}

#[derive(PartialEq)]
struct Far(f32, u32);
impl Eq for Far {}
impl PartialOrd for Far {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Far {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}

type Graph = Vec<Vec<(u32, f32)>>;

/// Shortest paths from `src` over the vertices `on` allows: distance and
/// previous vertex.
fn dijkstra(g: &Graph, src: u32, limit: f32, on: impl Fn(u32) -> bool) -> (Vec<f32>, Vec<u32>) {
    let mut dist = vec![f32::INFINITY; g.len()];
    let mut pred = vec![u32::MAX; g.len()];
    let mut heap = BinaryHeap::new();
    dist[src as usize] = 0.0;
    heap.push(Far(0.0, src));
    while let Some(Far(d, v)) = heap.pop() {
        if d > dist[v as usize] {
            continue;
        }
        for &(n, len) in &g[v as usize] {
            let nd = d + len;
            if nd < dist[n as usize] && nd <= limit && on(n) {
                dist[n as usize] = nd;
                pred[n as usize] = v;
                heap.push(Far(nd, n));
            }
        }
    }
    (dist, pred)
}

/// Connected component label of every vertex `on` allows (`u32::MAX` elsewhere).
fn components(g: &Graph, on: impl Fn(usize) -> bool) -> Vec<u32> {
    let mut label = vec![u32::MAX; g.len()];
    let mut next = 0;
    for s in 0..g.len() {
        if label[s] != u32::MAX || !on(s) {
            continue;
        }
        label[s] = next;
        let mut stack = vec![s];
        while let Some(v) = stack.pop() {
            for &(n, _) in &g[v] {
                let n = n as usize;
                if label[n] == u32::MAX && on(n) {
                    label[n] = next;
                    stack.push(n);
                }
            }
        }
        next += 1;
    }
    label
}

fn link(g: &mut Graph, a: u32, b: u32, len: f32) {
    if a != b && !g[a as usize].iter().any(|&(x, _)| x == b) {
        g[a as usize].push((b, len));
        g[b as usize].push((a, len));
    }
}

fn edge(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// Which mouth the head has.
enum Mouth {
    /// Already open with a bag, or nothing found.
    Done,
    /// A hole into nothing: its edge, in order.
    Hole(Vec<u32>),
    /// Triangles (current numbering) joining the lips.
    Fused(Vec<usize>),
    /// One closed surface: the lip line and a vertex of the lower lip.
    Lips(Vec<u32>, u32),
}

/// Welded topology and the landmarks the search needs.
struct Rig {
    /// Triangles over the unwelded vertices.
    tris: Vec<[u32; 3]>,
    weld: Vec<u32>,
    p: Vec<Vec3>,
    n: Vec<Vec3>,
    g: Graph,
    skin: Vec<bool>,
    ball: Vec<bool>,
    teeth: Vec<bool>,
    ez: f32,
    eye_y: f32,
    s: f32,
    jaw_y: f32,
}

struct Source {
    co: Vec<Vec3>,
    nrm: Vec<Vec3>,
    mat: Vec<String>,
    ball: [Vec<bool>; 2],
}

impl Rig {
    fn new(src: &Source, tris: Vec<[u32; 3]>, origin: Vec3, jaw: Option<Vec3>, cfg: &Config) -> Option<Self> {
        let mut weld = Vec::with_capacity(src.co.len());
        let mut ids: HashMap<(i64, i64, i64), u32> = HashMap::new();
        let mut p: Vec<Vec3> = Vec::new();
        let mut n: Vec<Vec3> = Vec::new();
        for (co, nrm) in src.co.iter().zip(&src.nrm) {
            let k = ((co.x / 1e-5).round() as i64, (co.y / 1e-5).round() as i64, (co.z / 1e-5).round() as i64);
            let id = *ids.entry(k).or_insert_with(|| {
                p.push(*co);
                n.push(Vec3::ZERO);
                (p.len() - 1) as u32
            });
            n[id as usize] += *nrm;
            weld.push(id);
        }
        for v in &mut n {
            *v = v.normalize_or_zero();
        }
        let nw = p.len();
        let mut g: Graph = vec![Vec::new(); nw];
        for t in &tris {
            let w = t.map(|i| weld[i as usize]);
            for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
                link(&mut g, a, b, (p[a as usize] - p[b as usize]).length());
            }
        }
        let comp = components(&g, |_| true);
        let nc = comp.iter().map(|&c| c + 1).max()? as usize;
        let mut ball = vec![false; nw];
        let mut eyes: [Option<Vec3>; 2] = [None, None];
        for side in 0..2 {
            let pts: Vec<Vec3> = src.ball[side].iter().enumerate().filter(|(_, b)| **b).map(|(i, _)| src.co[i]).collect();
            for (i, b) in src.ball[side].iter().enumerate() {
                if *b {
                    ball[weld[i] as usize] = true;
                }
            }
            eyes[side] = sphere_fit(&pts).filter(|(_, r)| *r < 0.05).map(|(c, _)| c).or(cfg.eyes[side].map(to_b));
        }
        let mut sizes = vec![0usize; nc];
        for &c in &comp {
            sizes[c as usize] += 1;
        }
        for i in 0..nw {
            if ball[i] {
                sizes[comp[i] as usize] = 0;
            }
        }
        let skin_c = (0..nc).max_by_key(|&c| sizes[c])? as u32;
        let skin: Vec<bool> = comp.iter().map(|&c| c == skin_c).collect();
        if let Some((x, z)) = cfg.painted_eye {
            ball.iter_mut().for_each(|b| *b = false);
            for (side, sx) in [(0, 1.0), (1, -1.0)] {
                let y = (0..nw).filter(|&i| skin[i] && (p[i].x - sx * x).hypot(p[i].z - z) < 0.004).map(|i| p[i].y).fold(f32::INFINITY, f32::min);
                eyes[side] = Some(Vec3::new(sx * x, if y.is_finite() { y } else { origin.y }, z));
            }
        }
        let (l, r) = (eyes[0]?, eyes[1]?);
        let s = (l.x - r.x).abs() / REF_SPACING;
        if !(0.3..3.0).contains(&s) {
            return None;
        }
        let ez = 0.5 * (l.z + r.z);
        // Teeth: by material, or pieces sitting centred behind the lips.
        let mut teeth = vec![false; nw];
        for (i, m) in src.mat.iter().enumerate() {
            let m = m.to_ascii_lowercase();
            if m.contains("teeth") || m.contains("tooth") {
                teeth[weld[i] as usize] = true;
            }
        }
        for c in 0..nc as u32 {
            let ids: Vec<usize> = (0..nw).filter(|&i| comp[i] == c && !skin[i] && !ball[i]).collect();
            if ids.len() <= 50 {
                continue;
            }
            let mid = ids.iter().map(|&i| p[i]).sum::<Vec3>() / ids.len() as f32;
            let lo = ids.iter().map(|&i| p[i].x).fold(f32::INFINITY, f32::min);
            let hi = ids.iter().map(|&i| p[i].x).fold(f32::NEG_INFINITY, f32::max);
            let front = (0..nw).filter(|&i| skin[i] && p[i].x.hypot(p[i].z - mid.z) < 0.006 * s).map(|i| p[i].y).fold(f32::INFINITY, f32::min);
            if mid.x.abs() < 0.01 * s && (0.03 * s..0.09 * s).contains(&(hi - lo)) && mid.z > ez - 0.14 * s && mid.z < ez - 0.05 * s && mid.y > front + 0.004 * s {
                for &i in &ids {
                    teeth[i] = true;
                }
            }
        }
        for i in 0..nw {
            teeth[i] &= !skin[i];
        }
        Some(Self { tris, weld, p, n, g, skin, ball, teeth, ez, eye_y: l.y, s, jaw_y: jaw.unwrap_or(origin).y })
    }

    fn wtri(&self, t: usize) -> [u32; 3] {
        self.tris[t].map(|i| self.weld[i as usize])
    }

    fn window(&self, v: usize) -> bool {
        let p = self.p[v];
        p.x.abs() < 0.05 * self.s && (p.z - (self.ez - 0.08 * self.s)).abs() < 0.04 * self.s && p.y < self.jaw_y + 0.05 * self.s
    }

    /// The skin's open edge between the lips, ordered around.
    fn mouth_hole(&self) -> Option<Vec<u32>> {
        let mut count: HashMap<(u32, u32), u32> = HashMap::new();
        for t in 0..self.tris.len() {
            let w = self.wtri(t);
            for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
                *count.entry(edge(a, b)).or_default() += 1;
            }
        }
        let inside = |v: u32| self.skin[v as usize] && self.window(v as usize);
        let mut g: Graph = vec![Vec::new(); self.p.len()];
        for (&(a, b), &c) in &count {
            if c == 1 && inside(a) && inside(b) {
                link(&mut g, a, b, (self.p[a as usize] - self.p[b as usize]).length());
            }
        }
        let label = components(&g, |v| !g[v].is_empty());
        let mut loops: HashMap<u32, Vec<u32>> = HashMap::new();
        for (v, &l) in label.iter().enumerate() {
            if l != u32::MAX {
                loops.entry(l).or_default().push(v as u32);
            }
        }
        let mut order: Vec<u32> = loops.keys().copied().collect();
        order.sort_unstable();
        for l in order {
            let ids = &loops[&l];
            let x = |v: u32| self.p[v as usize].x;
            let (&a, &b) = (ids.iter().max_by(|&&i, &&j| x(i).total_cmp(&x(j)))?, ids.iter().min_by(|&&i, &&j| x(i).total_cmp(&x(j)))?);
            if ids.len() < 12 || !ids.iter().any(|&i| x(i).abs() < 0.004 * self.s) || x(a) - x(b) < 0.03 * self.s {
                continue;
            }
            // Corner to corner twice, once along each lip.
            let mut chains: Vec<Vec<u32>> = Vec::new();
            for _ in 0..2 {
                let (d, pred) = dijkstra(&g, a, f32::INFINITY, |_| true);
                if !d[b as usize].is_finite() {
                    break;
                }
                let mut path = vec![b];
                while *path.last()? != a {
                    path.push(pred[*path.last()? as usize]);
                }
                for w in path.windows(2) {
                    let (i, j) = (w[0], w[1]);
                    g[i as usize].retain(|&(n, _)| n != j);
                    g[j as usize].retain(|&(n, _)| n != i);
                }
                path.reverse();
                chains.push(path);
            }
            if chains.len() < 2 || chains[1].len() < 2 {
                continue;
            }
            let mut out = chains[0].clone();
            out.extend(chains[1][1..chains[1].len() - 1].iter().rev());
            return Some(out);
        }
        None
    }

    /// Skin vertices of the window that are mostly closed in (a mouth bag).
    fn enclosed(&self) -> Vec<bool> {
        let s = self.s;
        let centre = Vec3::new(0.0, self.jaw_y - 0.06 * s, self.ez - 0.08 * s);
        let reach = 0.12 * s;
        let solid = |v: u32| self.skin[v as usize] || self.ball[v as usize] || self.teeth[v as usize];
        let tris: Vec<(Vec3, Vec3, Vec3)> = (0..self.tris.len())
            .filter_map(|t| {
                let w = self.wtri(t);
                let [a, b, c] = w.map(|i| self.p[i as usize]);
                (w.iter().all(|&v| solid(v)) && ((a + b + c) / 3.0 - centre).length() < reach).then_some((a, b - a, c - a))
            })
            .collect();
        let hit = |o: Vec3, d: Vec3| {
            tris.iter().any(|&(a, e1, e2)| {
                let h = d.cross(e2);
                let det = e1.dot(h);
                if det.abs() < 1e-12 {
                    return false;
                }
                let t0 = o - a;
                let u = t0.dot(h) / det;
                if !(0.0..=1.0).contains(&u) {
                    return false;
                }
                let q = t0.cross(e1);
                let v = d.dot(q) / det;
                let t = e2.dot(q) / det;
                v >= 0.0 && u + v <= 1.0 && t > 0.0 && t < reach
            })
        };
        let dirs: Vec<Vec3> = (0..48)
            .flat_map(|i| {
                let i = i as f32 + 0.5;
                let z = 1.0 - 2.0 * i / 48.0;
                let t = std::f32::consts::PI * (1.0 + 5.0_f32.sqrt()) * i;
                let r = (1.0 - z * z).sqrt();
                let d = Vec3::new(r * t.cos(), r * t.sin(), z);
                [d, d * Vec3::new(-1.0, 1.0, 1.0)]
            })
            .collect();
        (0..self.p.len())
            .map(|v| {
                if !self.skin[v] || !self.window(v) {
                    return false;
                }
                let used: Vec<Vec3> = dirs.iter().copied().filter(|d| self.n[v].dot(*d) > 0.15).collect();
                let allowed = (used.len() as f32 * 0.08) as usize;
                let origin = self.p[v] + self.n[v] * 1e-4;
                !used.is_empty() && used.iter().filter(|d| !hit(origin, **d)).take(allowed + 1).count() <= allowed
            })
            .collect()
    }

    /// Triangles of the bag region that touch its inside.
    fn bag_faces(&self, bag: &[bool], rim: &HashSet<u32>) -> Vec<usize> {
        (0..self.tris.len())
            .filter(|&t| {
                let w = self.wtri(t);
                w.iter().all(|&v| bag[v as usize]) && w.iter().any(|&v| bag[v as usize] && !rim.contains(&v))
            })
            .collect()
    }

    fn mouth(&self, cfg: &Config, origin: Vec3) -> Mouth {
        if let Some(hole) = self.mouth_hole() {
            return Mouth::Hole(hole);
        }
        let s = self.s;
        let closed = self.enclosed();
        let label = components(&self.g, |v| closed[v]);
        let mut size: HashMap<u32, usize> = HashMap::new();
        for &l in label.iter().filter(|&&l| l != u32::MAX) {
            *size.entry(l).or_default() += 1;
        }
        // The bag is the biggest closed-in piece around the middle.
        let best = (0..self.p.len())
            .filter(|&v| closed[v] && self.p[v].x.abs() < 0.01 * s)
            .map(|v| label[v])
            .max_by_key(|l| (size[l], *l))
            .filter(|l| size[l] >= 10);
        let Some(best) = best else {
            if let Some(strip) = self.lip_strip().filter(|f| !f.is_empty()) {
                return Mouth::Fused(strip);
            }
            return match self.lip_line(cfg, origin, false) {
                Some((path, below)) => Mouth::Lips(path, below),
                None => Mouth::Done,
            };
        };
        let mut bag: Vec<bool> = label.iter().map(|&l| l == best).collect();
        // Plus the skin it cuts off from the rest.
        let rest = components(&self.g, |v| self.skin[v] && !bag[v]);
        let mut rest_size: HashMap<u32, usize> = HashMap::new();
        for &l in rest.iter().filter(|&&l| l != u32::MAX) {
            *rest_size.entry(l).or_default() += 1;
        }
        if let Some(&main) = rest_size.iter().max_by_key(|(l, n)| (**n, **l)).map(|(l, _)| l) {
            for v in 0..self.p.len() {
                if rest[v] != u32::MAX && rest[v] != main {
                    bag[v] = true;
                }
            }
        }
        let rim: HashSet<u32> = (0..self.p.len() as u32)
            .filter(|&v| bag[v as usize] && self.g[v as usize].iter().any(|&(n, _)| !bag[n as usize] && self.skin[n as usize]))
            .collect();
        if rim.is_empty() {
            return Mouth::Done;
        }
        // A shallow cup behind parted lips has no room for a tongue or an open
        // jaw; lips sculpted interpenetrating stretch into fins. Both get a
        // full bag instead.
        let deep = (0..self.p.len()).filter(|&v| bag[v]).map(|v| self.p[v].y).fold(f32::NEG_INFINITY, f32::max);
        let front = rim.iter().map(|&v| self.p[v as usize].y).fold(f32::INFINITY, f32::min);
        let rises = |down: bool| {
            let out: Vec<bool> = rim
                .iter()
                .filter(|&&v| (self.n[v as usize].z < 0.0) == down)
                .filter_map(|&v| {
                    let nb: Vec<f32> = self.g[v as usize].iter().filter(|&&(n, _)| bag[n as usize] && !rim.contains(&n)).map(|&(n, _)| self.p[n as usize].z).collect();
                    (!nb.is_empty()).then(|| nb.iter().sum::<f32>() / nb.len() as f32 > self.p[v as usize].z)
                })
                .collect();
            if out.is_empty() {
                0.5
            } else {
                out.iter().filter(|x| **x).count() as f32 / out.len() as f32
            }
        };
        if deep - front < 0.03 * s || (rises(true) < 0.2 && rises(false) > 0.8) {
            return Mouth::Fused(self.bag_faces(&bag, &rim));
        }
        Mouth::Done
    }

    /// A band one triangle thick between the lips, where they are one surface.
    fn lip_strip(&self) -> Option<Vec<usize>> {
        let s = self.s;
        let centre: Vec<Vec3> = (0..self.tris.len()).map(|t| self.wtri(t).iter().map(|&v| self.p[v as usize]).sum::<Vec3>() / 3.0).collect();
        let strip: Vec<usize> = (0..self.tris.len())
            .filter(|&t| {
                let w = self.wtri(t);
                let nz = w.map(|v| self.n[v as usize].z);
                let z = w.map(|v| self.p[v as usize].z);
                let span = z.iter().copied().fold(f32::NEG_INFINITY, f32::max) - z.iter().copied().fold(f32::INFINITY, f32::min);
                nz.iter().any(|v| *v < -0.3)
                    && nz.iter().any(|v| *v > 0.2)
                    && span < 0.0025 * s
                    && w.iter().all(|&v| self.skin[v as usize])
                    && centre[t].x.abs() < 0.045 * s
                    && centre[t].z < self.ez - 0.06 * s
                    && centre[t].z > self.ez - 0.13 * s
            })
            .collect();
        // Join the band's triangles by shared vertices.
        let mut at: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, &t) in strip.iter().enumerate() {
            for v in self.wtri(t) {
                at.entry(v).or_default().push(i);
            }
        }
        let mut g: Graph = vec![Vec::new(); strip.len()];
        for list in at.values() {
            for w in list.windows(2) {
                link(&mut g, w[0] as u32, w[1] as u32, 1.0);
            }
        }
        let label = components(&g, |_| true);
        let mut groups: Vec<Vec<usize>> = vec![Vec::new(); label.iter().map(|&l| l as usize + 1).max().unwrap_or(0)];
        for (i, &l) in label.iter().enumerate() {
            groups[l as usize].push(strip[i]);
        }
        let width = |g: &[usize]| {
            let lo = g.iter().map(|&t| centre[t].x).fold(f32::INFINITY, f32::min);
            let hi = g.iter().map(|&t| centre[t].x).fold(f32::NEG_INFINITY, f32::max);
            (lo, hi)
        };
        let mut best = groups
            .into_iter()
            .filter(|g| {
                let (lo, hi) = width(g);
                lo < -0.015 * s && hi > 0.015 * s
            })
            .max_by(|a, b| {
                let ((al, ah), (bl, bh)) = (width(a), width(b));
                (ah - al).total_cmp(&(bh - bl))
            })?;
        // Where the lips pinch together is the corner: drop the band past it.
        let gone: HashSet<usize> = best.iter().copied().collect();
        let mut count: HashMap<(u32, u32), u32> = HashMap::new();
        for t in (0..self.tris.len()).filter(|t| !gone.contains(t)) {
            let w = self.wtri(t);
            for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
                *count.entry(edge(a, b)).or_default() += 1;
            }
        }
        let mut deg: HashMap<u32, u32> = HashMap::new();
        for (&(a, b), &c) in &count {
            if c == 1 {
                *deg.entry(a).or_default() += 1;
                *deg.entry(b).or_default() += 1;
            }
        }
        let pinch: Vec<u32> = best.iter().flat_map(|&t| self.wtri(t)).filter(|v| deg.get(v).copied().unwrap_or(0) >= 4).collect();
        for sx in [1.0_f32, -1.0] {
            let limit = pinch.iter().map(|&v| self.p[v as usize].x).filter(|x| x * sx > 0.01 * s).map(f32::abs).fold(f32::INFINITY, f32::min);
            best.retain(|&t| !(centre[t].x * sx > 0.0 && centre[t].x.abs() > limit));
        }
        Some(best)
    }

    /// The crease where closed lips meet: the cheapest path through the mouth's
    /// middle when walking along concave skin is cheap.
    fn lip_line(&self, cfg: &Config, origin: Vec3, recess: bool) -> Option<(Vec<u32>, u32)> {
        let s = self.s;
        if let Some(path) = &cfg.lip_path {
            return self.given_path(path, origin);
        }
        let nw = self.p.len();
        let mut val = vec![f32::INFINITY; nw];
        for v in 0..nw {
            for &(n, _) in &self.g[v] {
                let d = self.p[n as usize] - self.p[v];
                let k = (self.n[n as usize] - self.n[v]).dot(d) / d.length_squared().max(1e-12);
                val[v] = val[v].min(k * s);
            }
        }
        let band: Vec<bool> = (0..nw)
            .map(|v| {
                let p = self.p[v];
                self.skin[v] && p.x.abs() < 0.07 * s && p.z < self.ez - 0.065 * s && p.z > self.ez - 0.17 * s && self.n[v].y < -0.2
            })
            .collect();
        if recess {
            let soft: Vec<Vec3> = (0..nw).filter(|&v| self.skin[v]).map(|v| self.p[v]).collect();
            for v in (0..nw).filter(|&v| band[v]) {
                let near: Vec<Vec3> = soft.iter().copied().filter(|q| (*q - self.p[v]).length_squared() < (0.01 * s).powi(2)).collect();
                if !near.is_empty() {
                    let mean = near.iter().copied().sum::<Vec3>() / near.len() as f32;
                    val[v] = val[v].min((self.p[v] - mean).dot(self.n[v]) / s * 1e5);
                }
            }
        }
        let weighted: Graph = (0..nw)
            .map(|v| {
                if !band[v] {
                    return Vec::new();
                }
                self.g[v]
                    .iter()
                    .filter(|&&(n, _)| band[n as usize])
                    .map(|&(n, len)| (n, len * (((val[v] + val[n as usize]) / 2.0).clamp(-800.0, 200.0) / 250.0).exp()))
                    .collect()
            })
            .collect();
        let hint = cfg.lip_mid.map(|m| origin + m / 1000.0);
        let mut mids: Vec<usize> = (0..nw)
            .filter(|&v| band[v] && self.p[v].x.abs() < 0.003 * s && val[v] < -150.0)
            .filter(|&v| hint.map_or(true, |h| (self.p[v].z - h.z).abs() < 0.004 * s))
            .collect();
        mids.sort_by(|&a, &b| self.p[a].z.total_cmp(&self.p[b].z));
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for v in mids {
            match runs.last_mut() {
                Some(run) if self.p[v].z - self.p[*run.last().unwrap_or(&v)].z <= 0.004 * s => run.push(v),
                _ => runs.push(vec![v]),
            }
        }
        // One candidate per crease; the widest wins.
        let mut best: Option<(f32, usize, [usize; 2], Vec<u32>)> = None;
        for run in runs {
            let m = *run.iter().min_by(|&&a, &&b| val[a].total_cmp(&val[b]))?;
            let (dist, pred) = dijkstra(&weighted, m as u32, 0.12 * s, |_| true);
            let end = |sx: f32| {
                (0..nw)
                    .filter(|&v| {
                        let x = self.p[v].x * sx;
                        dist[v].is_finite() && x > 0.008 * s && dist[v] < 0.6 * x.max(1e-9) && val[v] < -100.0
                    })
                    .max_by(|&a, &b| (self.p[a].x * sx).total_cmp(&(self.p[b].x * sx)))
            };
            let (Some(l), Some(r)) = (end(1.0), end(-1.0)) else { continue };
            let width = self.p[l].x - self.p[r].x;
            if best.as_ref().map_or(true, |b| width > b.0) {
                best = Some((width, m, [l, r], pred));
            }
        }
        let (_, m, ends, pred) = match best {
            Some(b) if b.0 >= 0.04 * s => b,
            _ => return if recess { None } else { self.lip_line(cfg, origin, true) },
        };
        let half = |e: usize| {
            let mut seg = vec![e as u32];
            while *seg.last()? != m as u32 {
                seg.push(pred[*seg.last()? as usize]);
            }
            Some(seg)
        };
        let (mut path, mut other) = (half(ends[0])?, half(ends[1])?);
        path.pop();
        other.reverse();
        path.extend(other);
        // No detours: the faces between would be cut off on the wrong side.
        let mut i = 0;
        while i + 2 < path.len() {
            let linked = &self.g[path[i] as usize];
            let jump = (i + 2..(i + 6).min(path.len())).filter(|&j| linked.iter().any(|&(n, _)| n == path[j])).max();
            if let Some(j) = jump {
                path.drain(i + 1..j);
            }
            i += 1;
        }
        let below = self.below(m as u32, &path)?;
        Some((path, below))
    }

    /// The lower lip: the neighbour of the middle with the lowest point.
    fn below(&self, m: u32, path: &[u32]) -> Option<u32> {
        self.g[m as usize]
            .iter()
            .map(|&(n, _)| n)
            .filter(|n| !path.contains(n))
            .min_by(|&a, &b| self.p[a as usize].z.total_cmp(&self.p[b as usize].z))
    }

    fn given_path(&self, points: &[Vec3], origin: Vec3) -> Option<(Vec<u32>, u32)> {
        let via: Vec<u32> = points
            .iter()
            .map(|q| {
                let q = origin + *q / 1000.0;
                (0..self.p.len()).min_by(|&a, &b| (self.p[a] - q).length_squared().total_cmp(&(self.p[b] - q).length_squared())).unwrap_or(0) as u32
            })
            .collect();
        let mut path = vec![*via.first()?];
        for w in via.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a == b {
                continue;
            }
            let (dist, pred) = dijkstra(&self.g, a, f32::INFINITY, |_| true);
            if !dist[b as usize].is_finite() {
                return None;
            }
            let mut seg = vec![b];
            while *seg.last()? != a {
                seg.push(pred[*seg.last()? as usize]);
            }
            seg.pop();
            path.extend(seg.iter().rev());
        }
        let m = *path.iter().min_by(|&&a, &&b| self.p[a as usize].x.abs().total_cmp(&self.p[b as usize].x.abs()))?;
        let below = self.below(m, &path)?;
        Some((path, below))
    }

    /// The faces on the lower lip's side of the lip line, as (triangle, corner)
    /// pairs that need their own copy of the line's vertex.
    fn lower_corners(&self, path: &[u32], below: u32) -> Vec<(usize, usize)> {
        let s = self.s;
        if path.len() < 3 {
            return Vec::new();
        }
        let inner: HashSet<u32> = path[1..path.len() - 1].iter().copied().collect();
        let cut: HashSet<(u32, u32)> = path.windows(2).map(|w| edge(w[0], w[1])).collect();
        let mut ring = inner.clone();
        for _ in 0..2 {
            let next: Vec<u32> = (0..self.tris.len()).map(|t| self.wtri(t)).filter(|w| w.iter().any(|v| ring.contains(v))).flatten().collect();
            ring.extend(next);
        }
        let x = |v: u32| self.p[v as usize].x;
        let (a, b) = (x(path[0]), x(path[path.len() - 1]));
        let (lo, hi) = (a.min(b), a.max(b));
        let fan: Vec<usize> = (0..self.tris.len())
            .filter(|&t| {
                let w = self.wtri(t);
                let cx = w.iter().map(|&v| x(v)).sum::<f32>() / 3.0;
                w.iter().any(|v| inner.contains(v)) || (w.iter().any(|v| ring.contains(v)) && cx > lo + 0.004 * s && cx < hi - 0.004 * s)
            })
            .collect();
        let mut by_edge: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        for (i, &t) in fan.iter().enumerate() {
            let w = self.wtri(t);
            for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
                let e = edge(a, b);
                if !cut.contains(&e) {
                    by_edge.entry(e).or_default().push(i as u32);
                }
            }
        }
        let mut g: Graph = vec![Vec::new(); fan.len()];
        for faces in by_edge.values() {
            for &other in &faces[1..] {
                link(&mut g, faces[0], other, 1.0);
            }
        }
        let label = components(&g, |_| true);
        let has_below = |i: usize| self.wtri(fan[i]).contains(&below);
        let seed = (0..fan.len())
            .find(|&i| has_below(i) && self.wtri(fan[i]).iter().any(|v| path.contains(v)))
            .or_else(|| (0..fan.len()).find(|&i| has_below(i)));
        let Some(seed) = seed else { return Vec::new() };
        let mut size: HashMap<u32, usize> = HashMap::new();
        for &l in &label {
            *size.entry(l).or_default() += 1;
        }
        let mut line: Vec<(f32, f32)> = path.iter().map(|&v| (x(v), self.p[v as usize].z)).collect();
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        let line_z = |cx: f32| {
            let i = line.partition_point(|q| q.0 < cx);
            match (i.checked_sub(1).map(|j| line[j]), line.get(i)) {
                (Some(a), Some(b)) => a.1 + (b.1 - a.1) * ((cx - a.0) / (b.0 - a.0).max(1e-9)),
                (Some(a), None) => a.1,
                (None, Some(b)) => b.1,
                (None, None) => 0.0,
            }
        };
        let mut out = Vec::new();
        for (i, &t) in fan.iter().enumerate() {
            let w = self.wtri(t);
            let c = w.iter().map(|&v| self.p[v as usize]).sum::<Vec3>() / 3.0;
            // Stray faces cut off on their own, below the line: the lower lip.
            let lower = label[i] == label[seed] || (size[&label[i]] < 10 && c.z < line_z(c.x));
            if lower {
                out.extend((0..3).filter(|&k| inner.contains(&w[k])).map(|k| (t, k)));
            }
        }
        out
    }

    /// Per rim vertex: closer over the outer skin to the philtrum than to the chin.
    fn upper_by_skin(&self, rim: &[u32], lip_z: f32) -> Option<Vec<bool>> {
        let s = self.s;
        let mut on: Vec<bool> = self.skin.clone();
        for &v in rim {
            on[v as usize] = true;
        }
        let dist = |z: f32| {
            let src = (0..self.p.len())
                .filter(|&v| on[v] && self.p[v].x.abs() < 0.004 * s && (self.p[v].z - z).abs() < 0.003 * s && self.p[v].y < self.eye_y)
                .min_by(|&a, &b| self.p[a].y.total_cmp(&self.p[b].y))?;
            Some(dijkstra(&self.g, src as u32, f32::INFINITY, |v| on[v as usize]).0)
        };
        let (up, down) = (dist(lip_z + 0.012 * s)?, dist(lip_z - 0.025 * s)?);
        Some(rim.iter().map(|&v| up[v as usize] < down[v as usize]).collect())
    }

    /// A tube from the lips' open edge back past the teeth, closed at the back.
    /// Blender axes; `floor` is an absolute z.
    fn bag(&self, lip: &[u32], split: bool, floor: Option<f32>, wrap: bool) -> Option<Bag> {
        let s = self.s;
        let v: Vec<Vec3> = lip.iter().map(|&i| self.p[i as usize]).collect();
        let n = v.len();
        if n < 4 {
            return None;
        }
        let max = |it: &mut dyn Iterator<Item = f32>| it.fold(f32::NEG_INFINITY, f32::max);
        let min = |it: &mut dyn Iterator<Item = f32>| it.fold(f32::INFINITY, f32::min);
        let mean = |it: &mut dyn Iterator<Item = f32>| {
            let (mut sum, mut c) = (0.0, 0);
            for x in it {
                sum += x;
                c += 1;
            }
            sum / c.max(1) as f32
        };
        let mut teeth: Vec<Vec3> = (0..self.p.len()).filter(|&i| self.teeth[i]).map(|i| self.p[i]).collect();
        let has_teeth = !teeth.is_empty();
        if !has_teeth {
            teeth = v.clone();
        }
        let tz = (max(&mut teeth.iter().map(|p| p.z)), min(&mut teeth.iter().map(|p| p.z)));
        let zc = if has_teeth { 0.5 * (tz.0 + tz.1) } else { mean(&mut v.iter().map(|p| p.z)) - 0.004 * s };
        let rx = max(&mut teeth.iter().chain(&v).map(|p| p.x.abs())) + 0.004 * s;
        let rz = ((tz.0 - tz.1) / 2.0 + 0.004 * s).max(0.012 * s);
        let front = min(&mut v.iter().map(|p| p.y));
        let y_back = (max(&mut teeth.iter().map(|p| p.y)) + 0.008 * s).max(front + 0.05 * s).min(front + 0.09 * s);
        let hx = max(&mut v.iter().map(|p| p.x.abs())).max(1e-6);
        let i_l = (0..n).max_by(|&a, &b| v[a].x.total_cmp(&v[b].x))?;
        let i_r = (0..n).min_by(|&a, &b| v[a].x.total_cmp(&v[b].x))?;
        let (a, b) = (i_l.min(i_r), i_l.max(i_r));
        let chain: Vec<bool> = (0..n).map(|i| i >= a && i <= b).collect();
        let part = |values: &[f32], inside: bool| mean(&mut (0..n).filter(|&i| chain[i] == inside).map(|i| values[i]));
        let z: Vec<f32> = v.iter().map(|p| p.z).collect();
        let mut upper_chain = part(&z, true) > part(&z, false);
        if split {
            // The split line's copies cross over: tell them by the skin each joins.
            let in_loop: HashSet<u32> = lip.iter().copied().collect();
            let rise = |inside: bool| {
                mean(&mut (0..n).filter(|&i| chain[i] == inside).filter_map(|i| {
                    let nb: Vec<f32> = self.g[lip[i] as usize].iter().filter(|(x, _)| !in_loop.contains(x)).map(|&(x, _)| self.p[x as usize].z).collect();
                    (!nb.is_empty()).then(|| nb.iter().sum::<f32>() / nb.len() as f32 - v[i].z)
                }))
            };
            upper_chain = rise(true) > rise(false);
        } else if let Some(skin) = self.upper_by_skin(lip, (v[i_l].z + v[i_r].z) / 2.0) {
            let skin: Vec<f32> = skin.iter().map(|&u| u as u8 as f32).collect();
            if part(&skin, true) != part(&skin, false) {
                upper_chain = part(&skin, true) > part(&skin, false);
            }
        }
        let mut up: Vec<bool> = chain.iter().map(|&c| c == upper_chain).collect();
        up[i_l] = true;
        up[i_r] = true;
        // Lips split along a line leave a slit with no height: open straight away.
        let side_z = |u: bool| mean(&mut (0..n).filter(|&i| up[i] == u).map(|i| v[i].z));
        let slit = wrap || (side_z(true) - side_z(false)).abs() < 0.003 * s;
        let mut co = Vec::with_capacity((RINGS + 1) * n + 1);
        for k in 0..=RINGS {
            let t = k as f32 / RINGS as f32;
            let f = smoothstep(0.35, 0.8, t);
            let fz = if slit { smoothstep(0.0, 0.45, t) } else { f };
            for i in 0..n {
                let phi = (v[i].x / hx).clamp(-1.0, 1.0).acos() * if up[i] { 1.0 } else { -1.0 };
                let (ex, ez) = (rx * phi.cos(), rz * phi.sin() + zc);
                co.push(Vec3::new(v[i].x * (1.0 - f) + ex * f, v[i].y + (y_back - v[i].y) * t.powf(0.7), v[i].z * (1.0 - fz) + ez * fz));
            }
        }
        co.push(Vec3::new(0.0, y_back + 0.004 * s, zc));
        if let Some(floor) = floor {
            for p in &mut co {
                p.z = p.z.max(floor);
            }
        }
        let mut tris: Vec<[u32; 3]> = Vec::new();
        for k in 0..RINGS {
            for i in 0..n {
                let j = (i + 1) % n;
                let [a0, a1, b0, b1] = [k * n + i, k * n + j, (k + 1) * n + i, (k + 1) * n + j].map(|x| x as u32);
                tris.push([a0, b0, a1]);
                tris.push([a1, b0, b1]);
            }
        }
        let (last, cap) = ((RINGS * n) as u32, (co.len() - 1) as u32);
        tris.extend((0..n as u32).map(|i| [last + i, cap, last + (i + 1) % n as u32]));
        // Face into the mouth, like the lips' skin it continues.
        let mid = Vec3::new(0.0, (mean(&mut v.iter().map(|p| p.y)) + y_back) / 2.0, zc);
        let facing: f32 = tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| co[i as usize]);
                (mid - (a + b + c) / 3.0).dot((b - a).cross(c - a))
            })
            .sum();
        if facing < 0.0 {
            tris.iter_mut().for_each(|t| t.swap(0, 2));
        }
        let mut side: Vec<i8> = (0..=RINGS).flat_map(|_| up.iter().map(|&u| if u { 1 } else { -1 })).collect();
        side.push(0);
        Some(Bag { pos: co, tris, side })
    }
}

/// Open the head's mouth. `None` when there is nothing to open (or no eyes to
/// measure the head by).
pub fn open_mouth(head: &Head, cfg: &Config) -> Option<Opened> {
    let mut src = Source {
        co: head.pos.iter().map(|p| to_b(*p)).collect(),
        nrm: head.nrm.iter().map(|p| to_b(*p)).collect(),
        mat: head.mat.to_vec(),
        ball: [head.ball[0].to_vec(), head.ball[1].to_vec()],
    };
    let (origin, jaw) = (to_b(head.origin), head.jaw.map(to_b));
    let all: Vec<[u32; 3]> = head.tris.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let mut ids: Vec<usize> = (0..all.len()).collect();
    let mut rig = Rig::new(&src, all.clone(), origin, jaw, cfg)?;
    let mut step = rig.mouth(cfg, origin);
    let mut out = Opened::default();
    if let Mouth::Fused(faces) = &step {
        let gone: HashSet<usize> = faces.iter().copied().collect();
        out.dropped = faces.iter().map(|&t| ids[t]).collect();
        ids = (0..all.len()).filter(|t| !gone.contains(t)).collect();
        rig = Rig::new(&src, ids.iter().map(|&t| all[t]).collect(), origin, jaw, cfg)?;
        step = rig.mouth(cfg, origin);
    }
    let (lip, split) = match step {
        Mouth::Hole(lip) => (lip, false),
        Mouth::Lips(path, below) => {
            // Give the lower lip's side its own copies of the line, a hair lower.
            let corners = rig.lower_corners(&path, below);
            if corners.is_empty() {
                return None;
            }
            let mut tris = rig.tris.clone();
            let mut new_of: HashMap<u32, u32> = HashMap::new();
            let mut copy_of_welded: HashMap<u32, u32> = HashMap::new();
            for (t, k) in corners {
                let u = rig.tris[t][k];
                let new = *new_of.entry(u).or_insert_with(|| {
                    let at = src.co[u as usize] - Vec3::Z * 0.0002 * rig.s;
                    let (n, m) = (src.nrm[u as usize], src.mat[u as usize].clone());
                    out.copies.push((u, from_b(at)));
                    src.co.push(at);
                    src.nrm.push(n);
                    src.mat.push(m);
                    src.ball[0].push(false);
                    src.ball[1].push(false);
                    (src.co.len() - 1) as u32
                });
                copy_of_welded.insert(rig.weld[u as usize], new);
                tris[t][k] = new;
                out.rewire.push((ids[t], k, new as usize - head.pos.len()));
            }
            // The edge around: along the upper lip, back along the copies.
            let mut rep: HashMap<u32, u32> = HashMap::new();
            for (u, &w) in rig.weld.iter().enumerate() {
                rep.insert(w, u as u32);
            }
            let mut around: Vec<u32> = path.iter().map(|w| rep[w]).collect();
            around.extend(path[1..path.len() - 1].iter().rev().map(|w| copy_of_welded.get(w).copied().unwrap_or(rep[w])));
            rig = Rig::new(&src, tris, origin, jaw, cfg)?;
            (around.iter().map(|&u| rig.weld[u as usize]).collect(), true)
        }
        Mouth::Done | Mouth::Fused(_) => return (!out.dropped.is_empty()).then_some(out),
    };
    let floor = cfg.floor_mm.map(|mm| origin.z + mm / 1000.0);
    out.bag = rig.bag(&lip, split, floor, cfg.wrap).map(|mut bag| {
        bag.pos.iter_mut().for_each(|p| *p = from_b(*p));
        bag
    });
    Some(out)
}
