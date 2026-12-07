//! Composition → Model: editable hero geometry for mods.
//!
//! Holds a [`BlendExport`] (game axes, metres) plus what editing needs on top:
//! vertices welded by position (UV / hard-edge seams move together), group
//! adjacency for smoothing, per-triangle delete flags, a selection, and undo.
//! Every edit keeps the topology the mod writer expects, and [`EditMesh::to_export`]
//! hands the result to `blend_skin::build_mod_from_export`.
//!
//! Tools: sculpt brushes ([`Brush`]), vertex selection with move / rotate /
//! scale ([`EditMesh::apply_transform`]), removing parts or selected faces. No new
//! geometry is added: the game only takes its own models, edited.
//! All of them can mirror across the character's left/right plane (game Y = 0).

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec3};

use super::blend_mesh::{BlendExport, BlendObject};
use super::mesh_regions::{self, BodyRegion};

/// Body sections, selection / visibility operations and Blender-style
/// helpers (relax, flatten, box select, cancelling a transform).
mod ops;
#[allow(unused_imports)]
pub use ops::{RegionStat, SelectOp};

/// Undo depth (each step stores the geometry it changes).
const UNDO_STEPS: usize = 24;
/// Vertices closer than this (metres) are welded into one group.
const WELD: f32 = 1e-5;
/// Corners whose normals differ more than this stay split (hard edges).
const HARD_EDGE_COS: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    /// Drag the vertices under the brush with the mouse.
    Grab,
    /// Push out along the surface normal (negative strength pulls in).
    Inflate,
    /// Move towards the average of the neighbours.
    Smooth,
    /// Push towards the plane under the brush.
    Flatten,
}

/// One material slot of one object: what the parts list shows.
#[derive(Clone, Debug)]
pub struct PartInfo {
    pub obj: usize,
    pub slot: u16,
    pub object: String,
    pub material: String,
    pub triangles: usize,
    pub deleted: bool,
}

/// A connected piece of one object and material (see [`EditMesh::pieces`]).
#[derive(Clone, Debug)]
pub struct Piece {
    pub obj: usize,
    pub slot: u16,
    pub tris: Vec<u32>,
    pub deleted: bool,
    pub hidden: bool,
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone)]
enum Undo {
    /// Positions, normals and tangents of every object.
    Geometry(Vec<(Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>)>),
    /// Everything (topology changed).
    Full(Box<(BlendExport, Vec<Vec<bool>>)>),
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub obj: usize,
    pub tri: usize,
    pub point: Vec3,
    pub normal: Vec3,
    pub dist: f32,
}

pub struct EditMesh {
    pub export: BlendExport,
    /// Per object, per triangle: removed from the mod.
    pub deleted: Vec<Vec<bool>>,
    /// Per object, per triangle: drawn greyed, not editable / not hit (still in the mod).
    pub hidden: Vec<Vec<bool>>,
    /// Selected position groups.
    pub selection: HashSet<u32>,
    /// Per object: the group of each vertex.
    group_of: Vec<Vec<u32>>,
    /// Per group: its vertices `(object, vertex)`.
    members: Vec<Vec<(u32, u32)>>,
    /// Per group: neighbouring groups (triangle edges).
    neighbors: Vec<Vec<u32>>,
    /// Per group: triangles touching it `(object, triangle)`.
    tris_of: Vec<Vec<(u32, u32)>>,
    mirror_of: Option<Vec<Option<u32>>>,
    /// Per group: its body section (from the skin weights).
    region: Vec<BodyRegion>,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    /// Bumped on every change, so views know when to re-upload.
    pub revision: u64,
    /// Bumped when triangles or vertices are added / removed.
    pub topology_revision: u64,
    grab: Option<GrabStroke>,
    xform: Option<Vec<(u32, Vec3)>>,
    xform_weights: Vec<f32>,
    xform_mirrored: Vec<(u32, Vec3, f32)>,
}

struct GrabStroke {
    /// `(group, weight, start position)`; mirrored ones are flagged.
    affected: Vec<(u32, f32, Vec3, bool)>,
}

fn v3(a: [f32; 3]) -> Vec3 {
    Vec3::from_array(a)
}

/// Smooth brush falloff: 1 at the centre, 0 at the radius.
pub fn falloff(d: f32, r: f32) -> f32 {
    if d >= r {
        return 0.0;
    }
    let x = 1.0 - (d / r) * (d / r);
    x * x
}

fn mirror(p: Vec3) -> Vec3 {
    Vec3::new(p.x, -p.y, p.z)
}

impl EditMesh {
    pub fn new(export: BlendExport) -> Self {
        let deleted = export.objects.iter().map(|o| vec![false; o.triangles.len()]).collect();
        let mut m = Self {
            export,
            deleted,
            hidden: Vec::new(),
            selection: HashSet::new(),
            group_of: Vec::new(),
            members: Vec::new(),
            neighbors: Vec::new(),
            tris_of: Vec::new(),
            mirror_of: None,
            region: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            topology_revision: 0,
            grab: None,
            xform: None,
            xform_weights: Vec::new(),
            xform_mirrored: Vec::new(),
        };
        m.rebuild_topology();
        m
    }

    fn rebuild_topology(&mut self) {
        self.hidden.resize(self.export.objects.len(), Vec::new());
        for (h, o) in self.hidden.iter_mut().zip(&self.export.objects) {
            h.resize(o.triangles.len(), false);
        }
        let mut key_to_group: HashMap<(usize, [i64; 3]), u32> = HashMap::new();
        self.group_of.clear();
        self.members.clear();
        let q = |x: f32| (x / WELD).round() as i64;
        for (oi, o) in self.export.objects.iter().enumerate() {
            let mut g = Vec::with_capacity(o.positions.len());
            for (vi, p) in o.positions.iter().enumerate() {
                let key = (oi, [q(p[0]), q(p[1]), q(p[2])]);
                let id = *key_to_group.entry(key).or_insert_with(|| {
                    self.members.push(Vec::new());
                    (self.members.len() - 1) as u32
                });
                self.members[id as usize].push((oi as u32, vi as u32));
                g.push(id);
            }
            self.group_of.push(g);
        }
        let n = self.members.len();
        let mut nb: Vec<HashSet<u32>> = vec![HashSet::new(); n];
        self.tris_of = vec![Vec::new(); n];
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (ti, t) in o.triangles.iter().enumerate() {
                if self.deleted[oi][ti] {
                    continue;
                }
                let g = [0, 1, 2].map(|k| self.group_of[oi][t[k] as usize]);
                for k in 0..3 {
                    let (a, b) = (g[k], g[(k + 1) % 3]);
                    if a != b {
                        nb[a as usize].insert(b);
                        nb[b as usize].insert(a);
                    }
                    if !self.tris_of[g[k] as usize].contains(&(oi as u32, ti as u32)) {
                        self.tris_of[g[k] as usize].push((oi as u32, ti as u32));
                    }
                }
            }
        }
        self.neighbors = nb.into_iter().map(|s| s.into_iter().collect()).collect();
        self.mirror_of = None;
        let vr = mesh_regions::vertex_regions(&self.export);
        self.region = self.members.iter().map(|m| vr[m[0].0 as usize][m[0].1 as usize]).collect();
        self.selection.retain(|&g| (g as usize) < n);
        self.topology_revision += 1;
        self.revision += 1;
    }

    pub fn group_count(&self) -> usize {
        self.members.len()
    }

    pub fn group_of(&self, obj: usize, v: usize) -> u32 {
        self.group_of[obj][v]
    }

    pub fn group_pos(&self, g: u32) -> Vec3 {
        let (o, v) = self.members[g as usize][0];
        v3(self.export.objects[o as usize].positions[v as usize])
    }

    fn set_group_pos(&mut self, g: u32, p: Vec3) {
        for &(o, v) in &self.members[g as usize] {
            self.export.objects[o as usize].positions[v as usize] = p.to_array();
        }
    }

    fn group_normal(&self, g: u32) -> Vec3 {
        let mut n = Vec3::ZERO;
        for &(o, v) in &self.members[g as usize] {
            n += v3(self.export.objects[o as usize].normals[v as usize]);
        }
        n.normalize_or_zero()
    }

    /// Whether a group belongs to at least one live, visible triangle.
    fn group_editable(&self, g: u32) -> bool {
        self.tris_of[g as usize].iter().any(|&(o, t)| !self.hidden[o as usize][t as usize])
    }

    /// Group mirrored across the left/right plane, when one sits there.
    fn mirror_group(&mut self, g: u32) -> Option<u32> {
        if self.mirror_of.is_none() {
            let mut by_key: HashMap<(u32, [i64; 3]), u32> = HashMap::new();
            let q = |x: f32| (x / 2e-4).round() as i64;
            for g in 0..self.members.len() as u32 {
                let p = self.group_pos(g);
                by_key.insert((self.members[g as usize][0].0, [q(p.x), q(p.y), q(p.z)]), g);
            }
            let map = (0..self.members.len() as u32)
                .map(|g| {
                    let p = mirror(self.group_pos(g));
                    let o = self.members[g as usize][0].0;
                    by_key.get(&(o, [q(p.x), q(p.y), q(p.z)])).copied()
                })
                .collect();
            self.mirror_of = Some(map);
        }
        self.mirror_of.as_ref().and_then(|m| m[g as usize])
    }

    // ---------------------------------------------------------------- undo

    fn snapshot_geometry(&self) -> Undo {
        Undo::Geometry(self.export.objects.iter().map(|o| (o.positions.clone(), o.normals.clone(), o.tangents.clone())).collect())
    }

    fn snapshot_full(&self) -> Undo {
        Undo::Full(Box::new((self.export.clone(), self.deleted.clone())))
    }

    fn push_undo(&mut self, u: Undo) {
        self.undo.push(u);
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn restore(&mut self, u: Undo) -> Undo {
        match u {
            Undo::Geometry(g) => {
                let cur = self.snapshot_geometry();
                for (o, (p, n, t)) in self.export.objects.iter_mut().zip(g) {
                    o.positions = p;
                    o.normals = n;
                    o.tangents = t;
                }
                self.mirror_of = None;
                self.revision += 1;
                cur
            }
            Undo::Full(b) => {
                let cur = self.snapshot_full();
                let (e, d) = *b;
                self.export = e;
                self.deleted = d;
                self.rebuild_topology();
                cur
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(u) = self.undo.pop() {
            let r = self.restore(u);
            self.redo.push(r);
        }
    }

    pub fn redo(&mut self) {
        if let Some(u) = self.redo.pop() {
            let r = self.restore(u);
            self.undo.push(r);
        }
    }

    // ------------------------------------------------------------- picking

    /// Closest live, visible triangle hit by the ray (game space).
    pub fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (ti, t) in o.triangles.iter().enumerate() {
                if self.deleted[oi][ti] || self.hidden[oi][ti] {
                    continue;
                }
                let [a, b, c] = t.map(|i| v3(o.positions[i as usize]));
                let (e1, e2) = (b - a, c - a);
                let p = dir.cross(e2);
                let det = e1.dot(p);
                if det.abs() < 1e-12 {
                    continue;
                }
                let inv = 1.0 / det;
                let s = origin - a;
                let u = s.dot(p) * inv;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let qv = s.cross(e1);
                let v = dir.dot(qv) * inv;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let d = e2.dot(qv) * inv;
                if d > 0.0 && best.is_none_or(|h| d < h.dist) {
                    best = Some(Hit { obj: oi, tri: ti, point: origin + dir * d, normal: e1.cross(e2).normalize_or_zero(), dist: d });
                }
            }
        }
        best
    }

    /// Groups within `radius` of `center` with their falloff weight (editable ones only).
    pub fn groups_in_sphere(&self, center: Vec3, radius: f32) -> Vec<(u32, f32)> {
        (0..self.members.len() as u32)
            .filter_map(|g| {
                let w = falloff(self.group_pos(g).distance(center), radius);
                (w > 0.0 && self.group_editable(g)).then_some((g, w))
            })
            .collect()
    }

    // ------------------------------------------------------------- brushes

    /// Starts a brush stroke (one undo step). For [`Brush::Grab`] the affected
    /// vertices are fixed here and moved by [`EditMesh::grab_to`].
    pub fn begin_stroke(&mut self, brush: Brush, center: Vec3, radius: f32, symmetric: bool) {
        let u = self.snapshot_geometry();
        self.push_undo(u);
        self.grab = None;
        if brush == Brush::Grab {
            let mut affected: Vec<(u32, f32, Vec3, bool)> =
                self.groups_in_sphere(center, radius).into_iter().map(|(g, w)| (g, w, self.group_pos(g), false)).collect();
            if symmetric {
                let mirrored: Vec<(u32, f32, Vec3, bool)> = self
                    .groups_in_sphere(mirror(center), radius)
                    .into_iter()
                    .filter(|(g, _)| !affected.iter().any(|a| a.0 == *g))
                    .map(|(g, w)| (g, w, self.group_pos(g), true))
                    .collect();
                affected.extend(mirrored);
            }
            self.grab = Some(GrabStroke { affected });
        }
    }

    /// Grab brush: moves the stroke's vertices by `delta` (game space) times their weight.
    pub fn grab_to(&mut self, delta: Vec3) {
        let Some(stroke) = self.grab.take() else { return };
        let mut touched = Vec::with_capacity(stroke.affected.len());
        for &(g, w, start, mirrored) in &stroke.affected {
            let d = if mirrored { mirror(delta) } else { delta };
            self.set_group_pos(g, start + d * w);
            touched.push(g);
        }
        self.grab = Some(stroke);
        self.recompute_normals(&touched);
    }

    /// One dab of a non-grab brush at `center`.
    pub fn dab(&mut self, brush: Brush, center: Vec3, radius: f32, strength: f32, symmetric: bool) {
        let mut centers = vec![center];
        if symmetric && center.y.abs() > radius * 0.05 {
            centers.push(mirror(center));
        }
        let mut touched = Vec::new();
        for c in centers {
            let affected = self.groups_in_sphere(c, radius);
            if affected.is_empty() {
                continue;
            }
            // Plane for Flatten: weighted average point and normal.
            let (mut pc, mut pn, mut wsum) = (Vec3::ZERO, Vec3::ZERO, 0.0);
            for &(g, w) in &affected {
                pc += self.group_pos(g) * w;
                pn += self.group_normal(g) * w;
                wsum += w;
            }
            pc /= wsum.max(1e-9);
            let pn = pn.normalize_or_zero();
            let moves: Vec<(u32, Vec3)> = affected
                .iter()
                .map(|&(g, w)| {
                    let p = self.group_pos(g);
                    let k = (strength * w).clamp(-1.0, 1.0);
                    let np = match brush {
                        Brush::Inflate => p + self.group_normal(g) * (k * radius * 0.08),
                        Brush::Smooth => {
                            let nb = &self.neighbors[g as usize];
                            if nb.is_empty() {
                                p
                            } else {
                                let avg = nb.iter().map(|&n| self.group_pos(n)).sum::<Vec3>() / nb.len() as f32;
                                p.lerp(avg, k.abs() * 0.5)
                            }
                        }
                        Brush::Flatten => p - pn * (p - pc).dot(pn) * (k.abs() * 0.5),
                        Brush::Grab => p,
                    };
                    (g, np)
                })
                .collect();
            for (g, p) in moves {
                self.set_group_pos(g, p);
                touched.push(g);
            }
        }
        self.recompute_normals(&touched);
    }

    pub fn end_stroke(&mut self) {
        self.grab = None;
        self.mirror_of = None;
    }

    /// Smooth normals for the given groups and their neighbours, keeping hard edges.
    fn recompute_normals(&mut self, groups: &[u32]) {
        let mut set: HashSet<u32> = groups.iter().copied().collect();
        for &g in groups {
            set.extend(self.neighbors[g as usize].iter().copied());
        }
        let face_n = |o: &BlendObject, t: u32| {
            let tri = o.triangles[t as usize];
            let [a, b, c] = tri.map(|i| v3(o.positions[i as usize]));
            (b - a).cross(c - a) // area-weighted
        };
        let mut updates: Vec<(u32, u32, Vec3)> = Vec::new();
        for &g in &set {
            let faces: Vec<Vec3> =
                self.tris_of[g as usize].iter().map(|&(o, t)| face_n(&self.export.objects[o as usize], t)).collect();
            for &(o, v) in &self.members[g as usize] {
                let cur = v3(self.export.objects[o as usize].normals[v as usize]);
                let mut n = Vec3::ZERO;
                for f in &faces {
                    let fu = f.normalize_or_zero();
                    if fu.dot(cur) > HARD_EDGE_COS {
                        n += *f;
                    }
                }
                let n = n.normalize_or_zero();
                if n != Vec3::ZERO {
                    updates.push((o, v, n));
                }
            }
        }
        for (o, v, n) in updates {
            let obj = &mut self.export.objects[o as usize];
            obj.normals[v as usize] = n.to_array();
            let t = obj.tangents[v as usize];
            let tv = Vec3::new(t[0], t[1], t[2]);
            let tv = (tv - n * n.dot(tv)).normalize_or(n.any_orthonormal_vector());
            obj.tangents[v as usize] = [tv.x, tv.y, tv.z, t[3]];
        }
        self.revision += 1;
    }

    // ----------------------------------------------------------- selection

    pub fn select_sphere(&mut self, center: Vec3, radius: f32, add: bool, symmetric: bool) {
        let mut gs: Vec<u32> = self.groups_in_sphere(center, radius).into_iter().map(|(g, _)| g).collect();
        if symmetric {
            gs.extend(self.groups_in_sphere(mirror(center), radius).into_iter().map(|(g, _)| g));
        }
        for g in gs {
            if add {
                self.selection.insert(g);
            } else {
                self.selection.remove(&g);
            }
        }
        self.revision += 1;
    }

    /// Selects the connected piece the group belongs to (a clothing piece, a strap…).
    pub fn select_connected(&mut self, start: u32, add: bool) {
        let mut stack = vec![start];
        let mut seen = HashSet::from([start]);
        while let Some(g) = stack.pop() {
            for &n in &self.neighbors[g as usize] {
                if seen.insert(n) {
                    stack.push(n);
                }
            }
        }
        for g in seen {
            if add {
                self.selection.insert(g);
            } else {
                self.selection.remove(&g);
            }
        }
        self.revision += 1;
    }

    /// Selects every editable group whose projected point passes `inside`.
    pub fn select_where(&mut self, add: bool, inside: impl Fn(Vec3) -> bool) {
        for g in 0..self.members.len() as u32 {
            if self.group_editable(g) && inside(self.group_pos(g)) {
                if add {
                    self.selection.insert(g);
                } else {
                    self.selection.remove(&g);
                }
            }
        }
        self.revision += 1;
    }

    /// Selects every live vertex of one object (e.g. a part just added).
    pub fn select_object(&mut self, obj: usize) {
        for (ti, t) in self.export.objects[obj].triangles.iter().enumerate() {
            if !self.deleted[obj][ti] {
                for &v in t {
                    self.selection.insert(self.group_of[obj][v as usize]);
                }
            }
        }
        self.revision += 1;
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.revision += 1;
    }

    pub fn selection_center(&self) -> Option<Vec3> {
        (!self.selection.is_empty())
            .then(|| self.selection.iter().map(|&g| self.group_pos(g)).sum::<Vec3>() / self.selection.len() as f32)
    }

    /// Starts moving the selection (one undo step); `soft` extends the move to
    /// unselected vertices within that radius with a smooth falloff.
    pub fn begin_transform(&mut self, soft: f32, symmetric: bool) {
        let u = self.snapshot_geometry();
        self.push_undo(u);
        let mut weights: HashMap<u32, f32> = self.selection.iter().map(|&g| (g, 1.0)).collect();
        if soft > 0.0 {
            // Distances to (at most ~1500 of) the selected points, for the
            // vertices inside the selection's box grown by `soft`.
            let all: Vec<Vec3> = self.selection.iter().map(|&g| self.group_pos(g)).collect();
            let step = (all.len() / 1500).max(1);
            let sel: Vec<Vec3> = all.iter().step_by(step).copied().collect();
            let (lo, hi) = all.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), p| (a.min(*p), b.max(*p)));
            let (lo, hi) = (lo - Vec3::splat(soft), hi + Vec3::splat(soft));
            for g in 0..self.members.len() as u32 {
                if weights.contains_key(&g) {
                    continue;
                }
                let p = self.group_pos(g);
                if !(p.cmpge(lo).all() && p.cmple(hi).all()) || !self.group_editable(g) {
                    continue;
                }
                let d = sel.iter().map(|s| s.distance(p)).fold(f32::MAX, f32::min);
                let w = falloff(d, soft);
                if w > 0.0 {
                    weights.insert(g, w);
                }
            }
        }
        let mut list: Vec<(u32, Vec3)> = Vec::new();
        let mut ws = Vec::new();
        for (&g, &w) in &weights {
            list.push((g, self.group_pos(g)));
            ws.push(w);
        }
        // Mirrored partners move with the mirrored transform.
        let mut mirrored = Vec::new();
        if symmetric {
            for &(g, _) in &list.clone() {
                if let Some(m) = self.mirror_group(g) {
                    if m != g && !weights.contains_key(&m) {
                        mirrored.push((m, self.group_pos(m), weights[&g]));
                    }
                }
            }
        }
        self.xform_weights = ws;
        self.xform_mirrored = mirrored;
        self.xform = Some(list);
    }

    /// Applies `m` (game space) to the selection, relative to where it was
    /// when [`EditMesh::begin_transform`] ran.
    pub fn apply_transform(&mut self, m: Mat4) {
        let Some(list) = self.xform.take() else { return };
        let s = Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
        let mm = s * m * s;
        let mut touched = Vec::new();
        for (i, &(g, start)) in list.iter().enumerate() {
            let w = self.xform_weights.get(i).copied().unwrap_or(1.0);
            self.set_group_pos(g, start.lerp(m.transform_point3(start), w));
            touched.push(g);
        }
        for &(g, start, w) in &self.xform_mirrored.clone() {
            self.set_group_pos(g, start.lerp(mm.transform_point3(start), w));
            touched.push(g);
        }
        self.xform = Some(list);
        self.recompute_normals(&touched);
    }

    pub fn end_transform(&mut self) {
        self.xform = None;
        self.xform_weights.clear();
        self.xform_mirrored.clear();
        self.mirror_of = None;
    }

    // --------------------------------------------------------------- parts

    /// Connected pieces (a boot, a strap, the trousers…): triangles of one
    /// object and material joined through shared (welded) corners. Removed
    /// triangles count too, so a removed piece can be brought back.
    pub fn pieces(&self) -> Vec<Piece> {
        let mut out = Vec::new();
        for (oi, o) in self.export.objects.iter().enumerate() {
            // Union-find over triangles through their corner groups.
            let n = o.triangles.len();
            let mut parent: Vec<u32> = (0..n as u32).collect();
            fn find(p: &mut [u32], mut x: u32) -> u32 {
                while p[x as usize] != x {
                    p[x as usize] = p[p[x as usize] as usize];
                    x = p[x as usize];
                }
                x
            }
            let mut first_of: HashMap<(u32, u16), u32> = HashMap::new();
            for (ti, t) in o.triangles.iter().enumerate() {
                for &v in t {
                    let key = (self.group_of[oi][v as usize], o.tri_material[ti]);
                    match first_of.get(&key) {
                        Some(&other) => {
                            let (a, b) = (find(&mut parent, ti as u32), find(&mut parent, other));
                            if a != b {
                                parent[a as usize] = b;
                            }
                        }
                        None => {
                            first_of.insert(key, ti as u32);
                        }
                    }
                }
            }
            let mut by_root: HashMap<u32, Vec<u32>> = HashMap::new();
            for ti in 0..n as u32 {
                let r = find(&mut parent, ti);
                by_root.entry(r).or_default().push(ti);
            }
            let mut list: Vec<Piece> = by_root
                .into_values()
                .map(|tris| {
                    let slot = o.tri_material[tris[0] as usize];
                    let deleted = tris.iter().all(|&t| self.deleted[oi][t as usize]);
                    let hidden = tris.iter().all(|&t| self.hidden[oi][t as usize]);
                    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                    for &t in &tris {
                        for &v in &o.triangles[t as usize] {
                            let p = v3(o.positions[v as usize]);
                            min = min.min(p);
                            max = max.max(p);
                        }
                    }
                    Piece { obj: oi, slot, tris, deleted, hidden, min, max }
                })
                .collect();
            list.sort_by(|a, b| (a.slot, std::cmp::Reverse(a.tris.len())).cmp(&(b.slot, std::cmp::Reverse(b.tris.len()))));
            out.extend(list);
        }
        out
    }

    /// Removes (or brings back) some triangles of an object (one undo step).
    pub fn set_tris_deleted(&mut self, obj: usize, tris: &[u32], deleted: bool) {
        let u = self.snapshot_full();
        self.push_undo(u);
        for &t in tris {
            self.deleted[obj][t as usize] = deleted;
        }
        self.rebuild_topology();
    }

    /// Hides (or shows) some triangles while editing; they stay in the mod.
    pub fn set_tris_hidden(&mut self, obj: usize, tris: &[u32], hidden: bool) {
        for &t in tris {
            self.hidden[obj][t as usize] = hidden;
        }
        self.revision += 1;
    }

    /// Adds the corners of some triangles to the selection.
    pub fn select_tris(&mut self, obj: usize, tris: &[u32]) {
        for &t in tris {
            if self.deleted[obj][t as usize] {
                continue;
            }
            for &v in &self.export.objects[obj].triangles[t as usize] {
                self.selection.insert(self.group_of[obj][v as usize]);
            }
        }
        self.revision += 1;
    }

    /// Live, visible triangles touching the sphere (by their corners).
    pub fn tris_in_sphere(&self, center: Vec3, radius: f32) -> Vec<(usize, u32)> {
        let mut out: HashSet<(u32, u32)> = HashSet::new();
        for (g, _) in self.groups_in_sphere(center, radius) {
            out.extend(self.tris_of[g as usize].iter().copied().filter(|&(o, t)| !self.hidden[o as usize][t as usize]));
        }
        let mut v: Vec<(usize, u32)> = out.into_iter().map(|(o, t)| (o as usize, t)).collect();
        v.sort_unstable();
        v
    }

    /// Live, visible triangles whose bounds come within `radius` of the segment `a`–`b`.
    pub fn tris_near_segment(&self, a: Vec3, b: Vec3, radius: f32) -> Vec<(usize, u32)> {
        let (lo, hi) = (a.min(b) - Vec3::splat(radius), a.max(b) + Vec3::splat(radius));
        let mut out = Vec::new();
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (ti, t) in o.triangles.iter().enumerate() {
                if self.deleted[oi][ti] || self.hidden[oi][ti] {
                    continue;
                }
                let [p0, p1, p2] = t.map(|v| v3(o.positions[v as usize]));
                let (tmin, tmax) = (p0.min(p1).min(p2), p0.max(p1).max(p2));
                if tmin.cmple(hi).all() && tmax.cmpge(lo).all() {
                    out.push((oi, ti as u32));
                }
            }
        }
        out
    }

    /// Live triangles whose three corners are selected.
    pub fn selected_tris(&self) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (ti, t) in o.triangles.iter().enumerate() {
                if !self.deleted[oi][ti] && t.iter().all(|&v| self.selection.contains(&self.group_of[oi][v as usize])) {
                    out.push((oi, ti as u32));
                }
            }
        }
        out
    }

    /// Bounding box of the selection.
    pub fn selection_bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut it = self.selection.iter().map(|&g| self.group_pos(g));
        let first = it.next()?;
        Some(it.fold((first, first), |(a, b), p| (a.min(p), b.max(p))))
    }

    pub fn parts(&self) -> Vec<PartInfo> {
        let mut out = Vec::new();
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (slot, mat) in o.materials.iter().enumerate() {
                let tris: Vec<usize> = (0..o.triangles.len()).filter(|&t| o.tri_material[t] as usize == slot).collect();
                if tris.is_empty() {
                    continue;
                }
                let deleted = tris.iter().all(|&t| self.deleted[oi][t]);
                out.push(PartInfo { obj: oi, slot: slot as u16, object: o.name.clone(), material: mat.clone(), triangles: tris.len(), deleted });
            }
        }
        out
    }

    /// Removes (or brings back) a whole part.
    pub fn set_part_deleted(&mut self, obj: usize, slot: u16, deleted: bool) {
        let u = self.snapshot_full();
        self.push_undo(u);
        for t in 0..self.export.objects[obj].triangles.len() {
            if self.export.objects[obj].tri_material[t] == slot {
                self.deleted[obj][t] = deleted;
            }
        }
        self.rebuild_topology();
    }

    /// Removes the triangles whose three corners are all selected.
    pub fn delete_selected_faces(&mut self) -> usize {
        let u = self.snapshot_full();
        self.push_undo(u);
        let mut n = 0;
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (ti, t) in o.triangles.iter().enumerate() {
                if !self.deleted[oi][ti] && t.iter().all(|&v| self.selection.contains(&self.group_of[oi][v as usize])) {
                    self.deleted[oi][ti] = true;
                    n += 1;
                }
            }
        }
        self.selection.clear();
        self.rebuild_topology();
        n
    }

    pub fn to_export(&self) -> BlendExport {
        let mut e = self.export.clone();
        for (oi, o) in e.objects.iter_mut().enumerate() {
            let keep: Vec<usize> = (0..o.triangles.len()).filter(|&t| !self.deleted[oi][t]).collect();
            o.triangles = keep.iter().map(|&t| o.triangles[t]).collect();
            o.tri_material = keep.iter().map(|&t| o.tri_material[t]).collect();
        }
        e.objects.retain(|o| !o.triangles.is_empty());
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×2 quad grid in the X/Z plane (normal −Y), split along a UV seam at x = 0.5.
    pub(super) fn grid() -> EditMesh {
        let mut o = BlendObject { name: "body".into(), materials: vec!["skin".into(), "cloth".into()], ..Default::default() };
        for z in 0..3 {
            for x in 0..3 {
                o.positions.push([x as f32 * 0.5, 0.0, z as f32 * 0.5]);
            }
        }
        // A seam copy of the middle column (same positions, own vertices).
        for z in 0..3 {
            o.positions.push([0.5, 0.0, z as f32 * 0.5]);
        }
        let n = o.positions.len();
        o.normals = vec![[0.0, -1.0, 0.0]; n];
        o.tangents = vec![[1.0, 0.0, 0.0, 1.0]; n];
        o.uvs = vec![[0.0, 0.0]; n];
        o.bones = vec![[0, 0, 0, 0]; n];
        o.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
        let id = |x: u32, z: u32| z * 3 + x;
        let seam = |z: u32| 9 + z;
        for z in 0..2u32 {
            // left column uses the originals, right column the seam copies
            o.triangles.push([id(0, z), seam(z), id(0, z + 1)]);
            o.triangles.push([seam(z), seam(z + 1), id(0, z + 1)]);
            o.triangles.push([id(1, z), id(2, z), id(1, z + 1)]);
            o.triangles.push([id(2, z), id(2, z + 1), id(1, z + 1)]);
        }
        o.tri_material = vec![0, 0, 1, 1, 0, 0, 1, 1];
        EditMesh::new(BlendExport { dir: std::env::temp_dir(), bones: vec!["root".into()], objects: vec![o], images: HashMap::new() })
    }

    #[test]
    fn seams_are_welded_and_move_together() {
        let mut m = grid();
        assert_eq!(m.group_count(), 9);
        let g = m.group_of(0, 4);
        assert_eq!(g, m.group_of(0, 10));
        m.begin_stroke(Brush::Grab, Vec3::new(0.5, 0.0, 0.5), 0.1, false);
        m.grab_to(Vec3::new(0.0, -0.2, 0.0));
        m.end_stroke();
        assert_eq!(m.export.objects[0].positions[4], m.export.objects[0].positions[10]);
        assert!(m.export.objects[0].positions[4][1] < -0.19);
        m.undo();
        assert_eq!(m.export.objects[0].positions[4], [0.5, 0.0, 0.5]);
        m.redo();
        assert!(m.export.objects[0].positions[4][1] < -0.19);
    }

    #[test]
    fn raycast_hits_front_triangle() {
        let m = grid();
        let h = m.raycast(Vec3::new(0.25, -5.0, 0.25), Vec3::Y).unwrap();
        assert!((h.dist - 5.0).abs() < 1e-4);
        assert!((h.point - Vec3::new(0.25, 0.0, 0.25)).length() < 1e-4);
    }

    #[test]
    fn delete_part_and_export() {
        let mut m = grid();
        m.set_part_deleted(0, 1, true);
        let e = m.to_export();
        assert_eq!(e.objects[0].triangles.len(), 4);
        assert!(e.objects[0].tri_material.iter().all(|&s| s == 0));
        assert!(m.parts().iter().any(|p| p.slot == 1 && p.deleted));
        m.undo();
        assert_eq!(m.to_export().objects[0].triangles.len(), 8);
    }

    #[test]
    fn transform_selection_with_symmetry() {
        let mut o = grid();
        // put the grid across the mirror plane: y in [-0.5, 0.5]
        for p in &mut o.export.objects[0].positions {
            p[1] = p[0] - 0.5;
        }
        let mut m = EditMesh::new(o.export.clone());
        let g = m.group_of(0, 0); // y = -0.5
        m.selection.insert(g);
        m.begin_transform(0.0, true);
        m.apply_transform(Mat4::from_translation(Vec3::new(0.0, -0.1, 0.0)));
        m.end_transform();
        assert!((m.export.objects[0].positions[0][1] + 0.6).abs() < 1e-5);
        // its mirror (y = +0.5, same x? no: x differs) — the mirror of (0,-0.5,0) is (0,0.5,0), absent here
        assert!((m.export.objects[0].positions[2][1] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn connected_selection_and_face_delete() {
        let mut m = grid();
        m.select_connected(m.group_of(0, 0), true);
        assert_eq!(m.selection.len(), 9);
        let n = m.delete_selected_faces();
        assert_eq!(n, 8);
        assert!(m.to_export().objects.is_empty());
    }
}
