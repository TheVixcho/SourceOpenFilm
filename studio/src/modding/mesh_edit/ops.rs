use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec3};

use super::{BodyRegion, EditMesh, Piece};

/// How a selection operation combines with the current selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectOp {
    Set,
    Add,
    Remove,
}

/// One body section as the panel shows it.
#[derive(Clone, Copy, Debug)]
pub struct RegionStat {
    pub region: BodyRegion,
    /// Live triangles in the section.
    pub tris: usize,
    /// How many of them are hidden.
    pub hidden: usize,
}

impl EditMesh {
    // ------------------------------------------------------------- sections

    pub fn region_of_group(&self, g: u32) -> BodyRegion {
        self.region.get(g as usize).copied().unwrap_or(BodyRegion::Gear)
    }

    /// Section of a triangle: the one most of its corners belong to.
    pub fn tri_region(&self, obj: usize, tri: usize) -> BodyRegion {
        let t = self.export.objects[obj].triangles[tri];
        let r = t.map(|v| self.region_of_group(self.group_of[obj][v as usize]));
        if r[1] == r[2] {
            r[1]
        } else {
            r[0]
        }
    }

    /// Sections present in the model (live triangles only).
    pub fn region_stats(&self) -> Vec<RegionStat> {
        let mut by: HashMap<BodyRegion, (usize, usize)> = HashMap::new();
        for (oi, o) in self.export.objects.iter().enumerate() {
            for ti in 0..o.triangles.len() {
                if self.deleted[oi][ti] {
                    continue;
                }
                let e = by.entry(self.tri_region(oi, ti)).or_default();
                e.0 += 1;
                e.1 += self.hidden[oi][ti] as usize;
            }
        }
        BodyRegion::ALL.iter().filter_map(|&r| by.get(&r).map(|&(tris, hidden)| RegionStat { region: r, tris, hidden })).collect()
    }

    /// Live triangles of some sections.
    pub fn region_tris(&self, regions: &[BodyRegion]) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        for (oi, o) in self.export.objects.iter().enumerate() {
            for ti in 0..o.triangles.len() {
                if !self.deleted[oi][ti] && regions.contains(&self.tri_region(oi, ti)) {
                    out.push((oi, ti as u32));
                }
            }
        }
        out
    }

    /// Selects the visible vertices of some sections.
    pub fn select_regions(&mut self, regions: &[BodyRegion], op: SelectOp) {
        if op == SelectOp::Set {
            self.selection.clear();
        }
        for g in 0..self.members.len() as u32 {
            if regions.contains(&self.region_of_group(g)) && self.group_editable(g) {
                if op == SelectOp::Remove {
                    self.selection.remove(&g);
                } else {
                    self.selection.insert(g);
                }
            }
        }
        self.revision += 1;
    }

    pub fn set_regions_hidden(&mut self, regions: &[BodyRegion], hidden: bool) {
        for (oi, ti) in self.region_tris(regions) {
            self.hidden[oi][ti as usize] = hidden;
        }
        self.drop_hidden_from_selection();
    }

    /// Shows only these sections (Blender's local view, by section).
    pub fn isolate_regions(&mut self, regions: &[BodyRegion]) {
        for oi in 0..self.export.objects.len() {
            for ti in 0..self.export.objects[oi].triangles.len() {
                self.hidden[oi][ti] = !regions.contains(&self.tri_region(oi, ti));
            }
        }
        self.drop_hidden_from_selection();
    }

    pub fn unhide_all(&mut self) {
        for h in &mut self.hidden {
            h.iter_mut().for_each(|x| *x = false);
        }
        self.revision += 1;
    }

    /// Hides the selected faces, or (`others`) every face with no selected corner.
    pub fn hide_selected(&mut self, others: bool) {
        for (oi, o) in self.export.objects.iter().enumerate() {
            for (ti, t) in o.triangles.iter().enumerate() {
                let sel = t.iter().filter(|&&v| self.selection.contains(&self.group_of[oi][v as usize])).count();
                if (!others && sel == 3) || (others && sel == 0) {
                    self.hidden[oi][ti] = true;
                }
            }
        }
        self.drop_hidden_from_selection();
    }

    fn drop_hidden_from_selection(&mut self) {
        let keep: HashSet<u32> = self.selection.iter().copied().filter(|&g| self.group_editable(g)).collect();
        self.selection = keep;
        self.revision += 1;
    }

    /// Loose clothing pieces in some sections: pockets, straps, pouches,
    /// buttons… modelled as separate shells on top of the body. A piece
    /// counts when at least 3/4 of it lies in `regions` and it is smaller
    /// than a quarter of the biggest such piece (the body itself, which stays).
    /// `pieces`: [`EditMesh::pieces`] (cached by the caller).
    pub fn loose_pieces(&self, pieces: &[Piece], regions: &[BodyRegion]) -> Vec<(usize, Vec<u32>)> {
        let pieces: Vec<(usize, Vec<u32>)> = pieces
            .iter()
            .map(|p| (p.obj, p.tris.iter().copied().filter(|&t| !self.deleted[p.obj][t as usize]).collect::<Vec<u32>>()))
            .filter(|(_, t)| !t.is_empty())
            .filter(|(o, tris)| {
                let inside = tris.iter().filter(|&&t| regions.contains(&self.tri_region(*o, t as usize))).count();
                inside * 4 >= tris.len() * 3
            })
            .collect();
        let biggest = pieces.iter().map(|p| p.1.len()).max().unwrap_or(0);
        pieces.into_iter().filter(|p| p.1.len() * 4 < biggest).collect()
    }

    // ------------------------------------------------------------ selection

    pub fn select_all(&mut self) {
        self.selection = (0..self.members.len() as u32).filter(|&g| self.group_editable(g)).collect();
        self.revision += 1;
    }

    pub fn invert_selection(&mut self) {
        self.selection = (0..self.members.len() as u32).filter(|&g| self.group_editable(g) && !self.selection.contains(&g)).collect();
        self.revision += 1;
    }

    /// One ring of neighbours more (Ctrl + numpad plus in Blender).
    pub fn grow_selection(&mut self) {
        let add: Vec<u32> = self
            .selection
            .iter()
            .flat_map(|&g| self.neighbors[g as usize].iter().copied())
            .filter(|&n| self.group_editable(n))
            .collect();
        self.selection.extend(add);
        self.revision += 1;
    }

    /// One ring less: drops the selected vertices next to unselected ones.
    pub fn shrink_selection(&mut self) {
        let drop: Vec<u32> =
            self.selection.iter().copied().filter(|&g| self.neighbors[g as usize].iter().any(|n| !self.selection.contains(n))).collect();
        for g in drop {
            self.selection.remove(&g);
        }
        self.revision += 1;
    }

    /// Everything connected to the selection (Ctrl + L).
    pub fn select_linked(&mut self) {
        let mut stack: Vec<u32> = self.selection.iter().copied().collect();
        while let Some(g) = stack.pop() {
            for &n in &self.neighbors[g as usize] {
                if self.group_editable(n) && self.selection.insert(n) {
                    stack.push(n);
                }
            }
        }
        self.revision += 1;
    }

    /// Box / lasso style selection: `inside` gets each visible vertex.
    /// `front_from`: an eye position; vertices facing away are skipped.
    pub fn select_screen(&mut self, op: SelectOp, front_from: Option<Vec3>, inside: impl Fn(Vec3) -> bool) {
        if op == SelectOp::Set {
            self.selection.clear();
        }
        for g in 0..self.members.len() as u32 {
            if !self.group_editable(g) {
                continue;
            }
            let p = self.group_pos(g);
            if let Some(eye) = front_from {
                if self.group_normal(g).dot(eye - p) < 0.0 {
                    continue;
                }
            }
            if inside(p) {
                if op == SelectOp::Remove {
                    self.selection.remove(&g);
                } else {
                    self.selection.insert(g);
                }
            }
        }
        self.revision += 1;
    }

    // ------------------------------------------------------------- geometry

    /// Smooths the selected vertices (Taubin smoothing: keeps the volume,
    /// irons out folds, pockets and seams), then pulls them `tighten` metres
    /// inwards along their normals. Unselected neighbours stay put, so the
    /// selection blends into the rest. One undo step.
    pub fn relax_selection(&mut self, iterations: usize, tighten: f32) {
        if self.selection.is_empty() {
            return;
        }
        let u = self.snapshot_geometry();
        self.push_undo(u);
        let sel: Vec<u32> = self.selection.iter().copied().collect();
        let mut pos: HashMap<u32, Vec3> = HashMap::new();
        let at = |pos: &HashMap<u32, Vec3>, m: &EditMesh, g: u32| pos.get(&g).copied().unwrap_or_else(|| m.group_pos(g));
        for &g in &sel {
            pos.insert(g, self.group_pos(g));
        }
        for _ in 0..iterations {
            for factor in [0.5f32, -0.53] {
                let next: Vec<(u32, Vec3)> = sel
                    .iter()
                    .map(|&g| {
                        let nb = &self.neighbors[g as usize];
                        let p = at(&pos, self, g);
                        if nb.is_empty() {
                            return (g, p);
                        }
                        let avg = nb.iter().map(|&n| at(&pos, self, n)).sum::<Vec3>() / nb.len() as f32;
                        (g, p + (avg - p) * factor)
                    })
                    .collect();
                for (g, p) in next {
                    pos.insert(g, p);
                }
            }
        }
        for (&g, &p) in &pos {
            self.set_group_pos(g, p);
        }
        self.recompute_normals(&sel);
        if tighten != 0.0 {
            for &g in &sel {
                let p = self.group_pos(g) - self.group_normal(g) * tighten;
                self.set_group_pos(g, p);
            }
            self.recompute_normals(&sel);
        }
        self.mirror_of = None;
    }

    /// Moves the selected vertices onto their best-fitting plane.
    pub fn flatten_selection(&mut self) {
        if self.selection.len() < 3 {
            return;
        }
        let u = self.snapshot_geometry();
        self.push_undo(u);
        let sel: Vec<u32> = self.selection.iter().copied().collect();
        let c = sel.iter().map(|&g| self.group_pos(g)).sum::<Vec3>() / sel.len() as f32;
        let n = sel.iter().map(|&g| self.group_normal(g)).sum::<Vec3>().normalize_or(Vec3::Z);
        for &g in &sel {
            let p = self.group_pos(g);
            self.set_group_pos(g, p - n * (p - c).dot(n));
        }
        self.recompute_normals(&sel);
        self.mirror_of = None;
    }

    /// Mirrors the selected vertices' shape onto the other side (left → right
    /// or right → left, whichever side holds most of the selection).
    pub fn symmetrize_selection(&mut self) -> usize {
        let sel: Vec<u32> = self.selection.iter().copied().collect();
        let left = sel.iter().filter(|&&g| self.group_pos(g).y > 0.0).count();
        let from_left = left * 2 >= sel.len();
        let u = self.snapshot_geometry();
        self.push_undo(u);
        let mut moved = Vec::new();
        for g in sel {
            let p = self.group_pos(g);
            if (p.y > 0.0) != from_left {
                continue;
            }
            if let Some(m) = self.mirror_group(g) {
                if m != g {
                    self.set_group_pos(m, Vec3::new(p.x, -p.y, p.z));
                    moved.push(m);
                }
            }
        }
        // Positions moved: the mirror table is rebuilt next time.
        self.recompute_normals(&moved);
        moved.len()
    }

    /// Puts the selection back where the running transform started and drops
    /// its undo step (Esc / right click in Blender).
    pub fn cancel_transform(&mut self) {
        if self.xform.is_none() {
            return;
        }
        self.apply_transform(Mat4::IDENTITY);
        self.end_transform();
        self.undo.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::grid as grid_mesh;
    use super::*;

    #[test]
    fn grow_shrink_invert_and_hide() {
        let mut m = grid_mesh();
        let n = m.group_count();
        m.select_screen(SelectOp::Set, None, |p| p.x < 0.05 && p.z < 0.05);
        assert_eq!(m.selection.len(), 1);
        m.grow_selection();
        assert!(m.selection.len() > 1);
        m.shrink_selection();
        assert_eq!(m.selection.len(), 1);
        m.invert_selection();
        assert_eq!(m.selection.len(), n - 1);
        m.hide_selected(false);
        assert!(m.selection.len() < n - 1);
        m.unhide_all();
        m.select_all();
        assert_eq!(m.selection.len(), n);
    }

    #[test]
    fn relax_flattens_a_bump_and_cancel_restores() {
        let mut m = grid_mesh();
        // Lift the centre vertex off the plane: relaxing it irons the bump out.
        let inner = (0..m.group_count() as u32).find(|&g| m.group_pos(g).distance(Vec3::new(0.5, 0.0, 0.5)) < 1e-4).unwrap();
        let p = m.group_pos(inner);
        m.set_group_pos(inner, p + Vec3::Y * 0.5);
        m.selection = HashSet::from([inner]);
        m.relax_selection(10, 0.0);
        assert!(m.group_pos(inner).y.abs() < 0.1, "{}", m.group_pos(inner));
        m.undo();
        assert!((m.group_pos(inner).y - 0.5).abs() < 1e-5);

        let before = m.group_pos(inner);
        m.selection = HashSet::from([inner]);
        m.begin_transform(0.0, false);
        m.apply_transform(Mat4::from_translation(Vec3::X));
        assert!(m.group_pos(inner).distance(before) > 0.5);
        let steps = m.undo.len();
        m.cancel_transform();
        assert_eq!(m.group_pos(inner), before);
        assert_eq!(m.undo.len(), steps - 1);
    }
}
