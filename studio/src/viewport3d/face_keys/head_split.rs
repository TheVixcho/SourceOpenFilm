//! Which triangles of a model are its head, from deadlockrigs' heroes.json
//! `split.Head` (tools/bodygroups.py `split_meshes`, GPL-3.0-or-later):
//! a list of materials, or `{"mats", "bones", "mesh", "cards"}` for a head that
//! shares a material with the body (only faces whose every vertex is mostly
//! weighted to those bones or their children), and loose hair cards of other
//! materials inside a box.

use super::to_b;
use glam::Vec3;
use serde_json::Value;

pub struct HeadSplit {
    mats: Vec<String>,
    bones: Vec<String>,
    mesh: Option<String>,
    /// Card materials and the box (Blender axes, metres) they must lie in.
    cards: Option<(Vec<String>, Vec3, Vec3)>,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// The `split.Head` rule of a heroes.json entry.
pub fn from_entry(entry: &Value) -> Option<HeadSplit> {
    let spec = entry.get("split")?.get("Head")?;
    if spec.is_array() {
        return Some(HeadSplit { mats: strings(spec), bones: Vec::new(), mesh: None, cards: None });
    }
    let cards = spec.get("cards").and_then(|c| {
        let b = c.get("box")?.as_array()?;
        let corner = |v: &Value| super::vec3(v);
        Some((strings(&c["mats"]), corner(b.first()?)?, corner(b.get(1)?)?))
    });
    Some(HeadSplit {
        mats: strings(&spec["mats"]),
        bones: strings(&spec["bones"]),
        mesh: spec.get("mesh").and_then(|m| m.as_str()).map(str::to_string),
        cards,
    })
}

/// One primitive as the head picker sees it.
pub struct PrimView<'a> {
    pub mat: &'a str,
    /// Mesh name (the glTF node name after its `model.` prefix).
    pub mesh: &'a str,
    pub pos: Vec<Vec3>,
    /// (skin joint, weight) per vertex.
    pub joints: Vec<[(usize, f32); 4]>,
    pub tris: &'a [u32],
}

impl HeadSplit {
    /// Per primitive, the triangles that belong to the head (`None`: none).
    pub fn pick(
        &self,
        prims: &[PrimView],
        node_names: &[String],
        parents: &[Option<usize>],
        skin_joints: &[usize],
    ) -> Vec<Option<Vec<bool>>> {
        // Joints that are one of the bones or below one.
        let under: Vec<bool> = skin_joints
            .iter()
            .map(|&n| {
                let mut cur = Some(n);
                while let Some(c) = cur {
                    if node_names.get(c).map(|nm| self.bones.iter().any(|b| b == nm)).unwrap_or(false) {
                        return true;
                    }
                    cur = parents.get(c).copied().flatten();
                }
                false
            })
            .collect();
        let inside = |p: &PrimView| -> Vec<bool> {
            if self.bones.is_empty() {
                return vec![true; p.pos.len()];
            }
            p.joints
                .iter()
                .map(|j| j.iter().filter(|(k, _)| under.get(*k).copied().unwrap_or(false)).map(|(_, w)| w).sum::<f32>() >= 0.5)
                .collect()
        };
        let main: Vec<bool> = prims
            .iter()
            .map(|p| self.mats.iter().any(|m| m == p.mat) && self.mesh.as_deref().map(|m| m == p.mesh).unwrap_or(true))
            .collect();
        // Several meshes may share the material (Warden's coat backfaces):
        // with bones, keep the one holding most head-weighted vertices.
        let chosen_mesh: Option<&str> = if self.bones.is_empty() {
            None
        } else {
            prims
                .iter()
                .enumerate()
                .filter(|(i, _)| main[*i])
                .map(|(_, p)| (p.mesh, inside(p).iter().filter(|&&b| b).count()))
                .fold(std::collections::HashMap::<&str, usize>::new(), |mut m, (k, n)| {
                    *m.entry(k).or_default() += n;
                    m
                })
                .into_iter()
                .max_by_key(|&(_, n)| n)
                .map(|(k, _)| k)
        };
        prims
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if main[i] && chosen_mesh.map(|m| m == p.mesh).unwrap_or(true) {
                    let ins = inside(p);
                    let keep: Vec<bool> = p.tris.chunks_exact(3).map(|t| t.iter().all(|&v| ins[v as usize])).collect();
                    return keep.iter().any(|&k| k).then_some(keep);
                }
                if let Some((mats, lo, hi)) = &self.cards {
                    if mats.iter().any(|m| m == p.mat) {
                        let (lo, hi) = (lo.min(*hi), lo.max(*hi));
                        let inb = |v: u32| {
                            let b = to_b(p.pos[v as usize]);
                            b.cmpge(lo).all() && b.cmple(hi).all()
                        };
                        let keep: Vec<bool> = p.tris.chunks_exact(3).map(|t| t.iter().all(|&v| inb(v))).collect();
                        return keep.iter().any(|&k| k).then_some(keep);
                    }
                }
                None
            })
            .collect()
    }
}
