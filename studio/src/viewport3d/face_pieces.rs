//! Split a hero's head mesh into its real pieces before the face rig runs.
//!
//! Deadlock heads often keep teeth, tongue, eyeballs and lashes in the SAME
//! mesh and material as the skin (Pocket: everything is `pocket_head`), so
//! classifying by material name made the whole head "skin" and the facial
//! deformer dragged the teeth with the lips. Here the mesh is welded by
//! position, split into connected pieces and each piece gets its own role.
//!
//! The rules follow deadlockrigs' `tools/keys.py` (`Rig.__init__`,
//! https://github.com/Sirsyorrz/deadlockrigs, GPL-3.0-or-later), converted to
//! studio axes (x = sideways, y = up, z = forward, metres, relative to the head
//! joint): the skin is the biggest piece that is not an eyeball; teeth are the
//! head-material pieces centred on the mid-line, 3–9 cm wide (scaled by eye
//! spacing), at mouth height and behind the lips; the lower row rides the jaw.

use glam::Vec3;
use std::collections::HashMap;

/// Eye spacing of deadlockrigs' reference head (metres).
const REF_SPACING: f32 = 0.088;
/// Weld tolerance (metres): splits on UV seams are not real gaps.
const WELD: f32 = 1e-5;

/// Role of one piece of the head mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceRole {
    /// The deformable face.
    Skin,
    /// An eyeball (left or right).
    Eyeball,
    /// Upper teeth: rigid with the skull.
    UpperTeeth,
    /// Lower teeth / tongue: ride the jaw hinge.
    LowerTeeth,
    /// Lashes / brow cards near the eyes.
    Lashes,
    /// Anything else on the head (inner mouth bag, small props): keeps the skin behaviour.
    Other,
    /// Not part of the head (body / clothes sharing the material): never deformed by the face.
    Body,
}

/// One piece: its role and its triangles (as index triples into the input).
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub role: PieceRole,
    pub indices: Vec<u32>,
}

fn find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

/// Split `indices` (triangles over `pos`, head-relative) into pieces.
/// `head_w` is each vertex's skin weight on the head joint (1.0 when unknown).
/// `eyes` are the eye joint positions (head-relative) when the skeleton has
/// them; otherwise the eyeballs are found from the geometry.
/// Returns `None` when the mesh is a single piece (nothing to split).
pub fn split_head(pos: &[Vec3], indices: &[u32], head_w: &[f32], eyes: [Option<Vec3>; 2]) -> Option<Vec<Piece>> {
    if pos.is_empty() || indices.len() < 3 {
        return None;
    }
    // 1. Weld by quantised position.
    let mut weld_of: Vec<u32> = Vec::with_capacity(pos.len());
    let mut by_key: HashMap<(i64, i64, i64), u32> = HashMap::new();
    for p in pos {
        let k = ((p.x / WELD).round() as i64, (p.y / WELD).round() as i64, (p.z / WELD).round() as i64);
        let n = by_key.len() as u32;
        weld_of.push(*by_key.entry(k).or_insert(n));
    }
    let nw = by_key.len();
    // 2. Connected components over welded triangle edges.
    let mut parent: Vec<u32> = (0..nw as u32).collect();
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (weld_of[t[0] as usize], weld_of[t[1] as usize], weld_of[t[2] as usize]);
        for (x, y) in [(a, b), (b, c)] {
            let (rx, ry) = (find(&mut parent, x), find(&mut parent, y));
            if rx != ry {
                parent[rx as usize] = ry;
            }
        }
    }
    let mut comp_of_weld = vec![0u32; nw];
    let mut comp_ids: HashMap<u32, u32> = HashMap::new();
    for w in 0..nw as u32 {
        let r = find(&mut parent, w);
        let n = comp_ids.len() as u32;
        comp_of_weld[w as usize] = *comp_ids.entry(r).or_insert(n);
    }
    let nc = comp_ids.len();
    if nc < 2 {
        return None;
    }

    // 3. Per-piece stats (welded vertices).
    let mut count = vec![0usize; nc];
    let mut sum = vec![Vec3::ZERO; nc];
    let mut lo = vec![Vec3::splat(f32::MAX); nc];
    let mut hi = vec![Vec3::splat(f32::MIN); nc];
    let mut weld_pos = vec![Vec3::ZERO; nw];
    for (i, p) in pos.iter().enumerate() {
        weld_pos[weld_of[i] as usize] = *p;
    }
    for (w, p) in weld_pos.iter().enumerate() {
        let c = comp_of_weld[w] as usize;
        count[c] += 1;
        sum[c] += *p;
        lo[c] = lo[c].min(*p);
        hi[c] = hi[c].max(*p);
    }
    let mid: Vec<Vec3> = (0..nc).map(|c| sum[c] / count[c].max(1) as f32).collect();

    // Head share of each piece (vertex average of the head-joint weight).
    let mut hw_sum = vec![0.0_f32; nc];
    let mut hw_n = vec![0usize; nc];
    for (i, w) in weld_of.iter().enumerate() {
        let c = comp_of_weld[*w as usize] as usize;
        hw_sum[c] += head_w.get(i).copied().unwrap_or(1.0);
        hw_n[c] += 1;
    }
    let mut role: Vec<Option<PieceRole>> = vec![None; nc];
    for c in 0..nc {
        if hw_sum[c] / hw_n[c].max(1) as f32 <= 0.5 {
            role[c] = Some(PieceRole::Body);
        }
    }

    // No eye joints: find the eyeballs as a mirrored pair of round pieces in
    // the upper front of the head (cornea / iris shells join them below).
    let round = |c: usize| {
        let ext = hi[c] - lo[c];
        ext.max_element() > 0.012 && ext.max_element() < 0.06 && ext.min_element() > 0.55 * ext.max_element()
    };
    let eyes = if eyes.iter().all(Option::is_none) {
        let cand: Vec<usize> = (0..nc)
            .filter(|&c| role[c].is_none() && round(c) && mid[c].x.abs() > 0.012 && mid[c].x.abs() < 0.07 && mid[c].z > 0.0)
            .collect();
        let mut best: Option<(f32, usize, usize)> = None;
        for &a in &cand {
            for &b in &cand {
                if mid[a].x <= 0.0 || mid[b].x >= 0.0 {
                    continue;
                }
                let sym = (mid[a].x + mid[b].x).abs() + (mid[a].y - mid[b].y).abs() + (mid[a].z - mid[b].z).abs();
                if sym > 0.01 {
                    continue;
                }
                // Prefer the biggest symmetric pair (the eyeballs, not small studs).
                let size = (hi[a] - lo[a]).max_element() + (hi[b] - lo[b]).max_element();
                if best.map(|(s, _, _)| size > s).unwrap_or(true) {
                    best = Some((size, a, b));
                }
            }
        }
        match best {
            Some((_, a, b)) => [Some(mid[a]), Some(mid[b])],
            None => [None, None],
        }
    } else {
        eyes
    };

    // Eyeballs: the piece nearest each eye, small and roughly round, plus any
    // other round shell centred on the same eye.
    for eye in eyes.iter().flatten() {
        let best = (0..nc)
            .filter(|&c| role[c].is_none())
            .filter(|&c| {
                let ext = hi[c] - lo[c];
                ext.max_element() < 0.06 && ext.min_element() > 0.25 * ext.max_element()
            })
            .min_by(|&a, &b| (mid[a] - *eye).length().total_cmp(&(mid[b] - *eye).length()));
        if let Some(c) = best {
            if (mid[c] - *eye).length() < 0.03 {
                role[c] = Some(PieceRole::Eyeball);
                let r = 0.5 * (hi[c] - lo[c]).max_element();
                for d in 0..nc {
                    if role[d].is_none() && (mid[d] - mid[c]).length() < 0.35 * r && (hi[d] - lo[d]).max_element() < 2.6 * r {
                        role[d] = Some(PieceRole::Eyeball);
                    }
                }
            }
        }
    }
    // Skin: the biggest piece that is not an eyeball.
    let skin = (0..nc).filter(|&c| role[c].is_none()).max_by_key(|&c| count[c])?;
    role[skin] = Some(PieceRole::Skin);

    // Scale and eye height from the eyes (reference head when unknown).
    let (s, ez) = match eyes {
        [Some(l), Some(r)] => (((l.x - r.x).abs() / REF_SPACING).clamp(0.4, 3.0), 0.5 * (l.y + r.y)),
        [Some(e), None] | [None, Some(e)] => (1.0, e.y),
        _ => (1.0, lo[skin].y + 0.75 * (hi[skin].y - lo[skin].y)),
    };

    // Front of the skin along the mid-line at a given height (for "behind the lips").
    let skin_front_at = |y: f32| -> Option<f32> {
        weld_pos
            .iter()
            .enumerate()
            .filter(|(w, p)| comp_of_weld[*w] as usize == skin && p.x.abs() < 0.006 * s && (p.y - y).abs() < 0.006 * s)
            .map(|(_, p)| p.z)
            .reduce(f32::max)
    };

    if std::env::var_os("SOF_DEBUG_FACE").is_some() {
        eprintln!("face pieces: s={s:.3} ez={ez:.3} eyes={eyes:?}");
        for c in 0..nc {
            if role[c].is_none() && count[c] > 20 {
                eprintln!(
                    "  piece {c}: n={} mid=({:.3},{:.3},{:.3}) w={:.3} front={:?}",
                    count[c], mid[c].x, mid[c].y, mid[c].z, hi[c].x - lo[c].x, skin_front_at(mid[c].y)
                );
            }
        }
    }

    // Teeth (deadlockrigs: centred, 3–9 cm wide, at mouth height, behind the lips).
    let mut teeth: Vec<usize> = Vec::new();
    for c in 0..nc {
        if role[c].is_some() || count[c] <= 50 {
            continue;
        }
        let width = hi[c].x - lo[c].x;
        let centred = mid[c].x.abs() < 0.01 * s;
        let sized = width > 0.025 * s && width < 0.13 * s;
        let mouth_height = mid[c].y > ez - 0.14 * s && mid[c].y < ez - 0.05 * s;
        let behind = skin_front_at(mid[c].y).map(|f| mid[c].z < f - 0.004 * s).unwrap_or(false);
        if centred && sized && mouth_height && behind {
            teeth.push(c);
        }
    }
    // Rows: with two or more pieces the lower one(s) ride the jaw; a lone piece
    // is split by the lip line (it is usually the upper row merged with gums).
    if !teeth.is_empty() {
        let lip_y = if teeth.len() >= 2 {
            let ys: Vec<f32> = teeth.iter().map(|&c| mid[c].y).collect();
            0.5 * (ys.iter().cloned().fold(f32::MAX, f32::min) + ys.iter().cloned().fold(f32::MIN, f32::max))
        } else {
            f32::MIN
        };
        for &c in &teeth {
            role[c] = Some(if mid[c].y < lip_y { PieceRole::LowerTeeth } else { PieceRole::UpperTeeth });
        }
    }
    // Lashes / brow cards: small pieces near an eye.
    for c in 0..nc {
        if role[c].is_none() {
            let near_eye = eyes.iter().flatten().any(|e| (mid[c] - *e).length() < 0.045 * s);
            role[c] = Some(if near_eye { PieceRole::Lashes } else { PieceRole::Other });
        }
    }

    // 4. Group triangles by role (one piece list per role).
    let order = [
        PieceRole::Skin,
        PieceRole::Eyeball,
        PieceRole::UpperTeeth,
        PieceRole::LowerTeeth,
        PieceRole::Lashes,
        PieceRole::Other,
        PieceRole::Body,
    ];
    let mut groups: Vec<Piece> = order.iter().map(|r| Piece { role: *r, indices: Vec::new() }).collect();
    for t in indices.chunks_exact(3) {
        let c = comp_of_weld[weld_of[t[0] as usize] as usize] as usize;
        let r = role[c].unwrap_or(PieceRole::Other);
        let gi = order.iter().position(|x| *x == r).unwrap_or(order.len() - 1);
        groups[gi].indices.extend_from_slice(t);
    }
    groups.retain(|g| !g.indices.is_empty());
    if groups.len() < 2 {
        return None;
    }
    Some(groups)
}

/// Studio face role for a piece.
fn face_role_of(r: PieceRole) -> super::FacePrimRole {
    use super::FacePrimRole as F;
    match r {
        PieceRole::Skin => F::Skin,
        PieceRole::Eyeball => F::Eyeball,
        PieceRole::LowerTeeth => F::MouthInner,
        PieceRole::Lashes => F::BrowsLashes,
        // Upper teeth, hair cards, horns, the mouth bag and body parts stay
        // rigid with their bones: the face deformer must never stretch them.
        PieceRole::UpperTeeth | PieceRole::Other | PieceRole::Body => F::None,
    }
}

/// Names of accessories that are never part of the face skin.
const RIGID: [&str; 22] = [
    "glass", "goggle", "visor", "hat", "helmet", "scarf", "backpack", "bag", "clock", "weapon", "gun", "smoke", "fx",
    "earring", "clothes", "upper", "lower", "board", "piece", "satchel", "collar", "cape",
];

/// Names of meshes that already are one face part.
const SELF_NAMED: [&str; 7] = ["teeth", "tooth", "tongue", "gum", "eye", "brow", "hair"];

/// Is this a mesh / material name of eyelashes? "lash" alone is also the hero Lash
/// (`lash_body`, `lash_gear`): there it is the model's own prefix, not a part.
pub(super) fn is_lash_name(name: &str) -> bool {
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().enumerate().any(|(i, w)| w.contains("eyelash") || w.contains("lashes") || (*w == "lash" && i > 0 && i + 1 == words.len() && words[0] != "lash"))
}

/// Split every head-weighted skinned primitive into its pieces (skin, eyes,
/// teeth, lashes, rigid parts). Returns, per resulting primitive, whether its
/// face role was set here (the name-based classification must keep it).
pub(super) fn split_head_primitives(
    prims: &mut Vec<super::CpuPrimitive>,
    head_origin: Vec3,
    head_joint: i32,
    eyes: [Option<Vec3>; 2],
) -> Vec<bool> {
    use super::CpuVerts;
    if head_joint < 0 {
        return vec![false; prims.len()];
    }
    let old = std::mem::take(prims);
    let mut locked = Vec::with_capacity(old.len());
    for prim in old {
        let name = format!("{} {}", prim.mat_name, prim.node_name).to_ascii_lowercase();
        // Meshes whose name already says what they are (mina_teeth, chessmaster_eyes,
        // lashes, hair) keep the name-based role; only "mixed" head meshes are split.
        let named_part = SELF_NAMED.iter().any(|k| name.contains(k)) || is_lash_name(&prim.mat_name.to_ascii_lowercase()) || is_lash_name(&prim.node_name.to_ascii_lowercase());
        let candidate = prim.skin_idx == Some(0) && !RIGID.iter().any(|k| name.contains(k)) && !named_part;
        let split = match (&prim.vertices, candidate) {
            (CpuVerts::Skinned(v), true) => {
                let head_w: Vec<f32> = v
                    .iter()
                    .map(|x| (0..4).filter(|&k| (x.joints[k] + 0.5) as i32 == head_joint).map(|k| x.weights[k]).sum())
                    .collect();
                if head_w.iter().filter(|&&w| w >= 0.35).count() > 80 {
                    let pos: Vec<Vec3> = v.iter().map(|x| Vec3::from(x.pos) - head_origin).collect();
                    split_head(&pos, &prim.indices, &head_w, eyes)
                } else {
                    None
                }
            }
            _ => None,
        };
        let Some(pieces) = split else {
            prims.push(prim);
            locked.push(false);
            continue;
        };
        let CpuVerts::Skinned(ref verts) = prim.vertices else { unreachable!() };
        for piece in pieces {
            // Compact the piece to the vertices it uses.
            let mut remap: HashMap<u32, u32> = HashMap::new();
            let mut new_verts = Vec::new();
            let mut new_idx = Vec::with_capacity(piece.indices.len());
            for &i in &piece.indices {
                let ni = *remap.entry(i).or_insert_with(|| {
                    new_verts.push(verts[i as usize]);
                    (new_verts.len() - 1) as u32
                });
                new_idx.push(ni);
            }
            let mut p = prim.clone();
            p.vertices = CpuVerts::Skinned(new_verts);
            p.indices = new_idx;
            p.face_role = face_role_of(piece.role);
            prims.push(p);
            locked.push(true);
        }
    }
    locked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed box made of 12 triangles, appended to `pos` / `idx`.
    fn add_box(pos: &mut Vec<Vec3>, idx: &mut Vec<u32>, c: Vec3, half: Vec3) {
        let base = pos.len() as u32;
        for i in 0..8 {
            let s = Vec3::new(
                if i & 1 == 0 { -1.0 } else { 1.0 },
                if i & 2 == 0 { -1.0 } else { 1.0 },
                if i & 4 == 0 { -1.0 } else { 1.0 },
            );
            pos.push(c + s * half);
        }
        let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        for f in faces {
            idx.extend_from_slice(&[base + f[0], base + f[1], base + f[2], base + f[0], base + f[2], base + f[3]]);
        }
    }

    /// A connected grid sheet facing +z (the face skin).
    fn add_grid(pos: &mut Vec<Vec3>, idx: &mut Vec<u32>, z: f32, half_x: f32, half_y: f32, n: u32) {
        let base = pos.len() as u32;
        for j in 0..=n {
            for i in 0..=n {
                let x = -half_x + 2.0 * half_x * i as f32 / n as f32;
                let y = -half_y + 2.0 * half_y * j as f32 / n as f32;
                pos.push(Vec3::new(x, y, z));
            }
        }
        for j in 0..n {
            for i in 0..n {
                let a = base + j * (n + 1) + i;
                idx.extend_from_slice(&[a, a + 1, a + n + 2, a, a + n + 2, a + n + 1]);
            }
        }
    }

    #[test]
    fn splits_teeth_and_eyes_out_of_one_head_mesh() {
        let mut pos = Vec::new();
        let mut idx = Vec::new();
        add_grid(&mut pos, &mut idx, 0.10, 0.09, 0.14, 60);
        let eye_l = Vec3::new(0.044, 0.04, 0.085);
        let eye_r = Vec3::new(-0.044, 0.04, 0.085);
        add_box(&mut pos, &mut idx, eye_l, Vec3::splat(0.012));
        add_box(&mut pos, &mut idx, eye_r, Vec3::splat(0.012));
        // Upper and lower teeth: centred, behind the skin, at mouth height.
        add_grid(&mut pos, &mut idx, 0.08, 0.024, 0.005, 10);
        let upper_end = pos.len();
        add_grid(&mut pos, &mut idx, 0.08, 0.023, 0.005, 10);
        for p in &mut pos[upper_end - 121..upper_end] {
            p.y -= 0.045;
        }
        for p in &mut pos[upper_end..] {
            p.y -= 0.07;
        }
        let hw = vec![1.0; pos.len()];
        let pieces = split_head(&pos, &idx, &hw, [Some(eye_l), Some(eye_r)]).expect("split");
        // Same result when the eyes must be found from the geometry.
        let found = split_head(&pos, &idx, &hw, [None, None]).expect("split");
        assert!(found.iter().any(|p| p.role == PieceRole::Eyeball), "eyes from geometry");
        let roles: Vec<PieceRole> = pieces.iter().map(|p| p.role).collect();
        assert!(roles.contains(&PieceRole::Skin));
        assert!(roles.contains(&PieceRole::Eyeball));
        assert!(roles.contains(&PieceRole::UpperTeeth), "{roles:?}");
        assert!(roles.contains(&PieceRole::LowerTeeth), "{roles:?}");
        let total: usize = pieces.iter().map(|p| p.indices.len()).sum();
        assert_eq!(total, idx.len(), "every triangle lands in exactly one piece");
    }

    #[test]
    fn single_piece_is_left_alone() {
        let mut pos = Vec::new();
        let mut idx = Vec::new();
        add_box(&mut pos, &mut idx, Vec3::ZERO, Vec3::splat(0.1));
        assert!(split_head(&pos, &idx, &vec![1.0; pos.len()], [None, None]).is_none());
    }
}

#[cfg(test)]
mod lash_name_tests {
    use super::is_lash_name;

    #[test]
    fn eyelashes_are_not_the_hero_lash() {
        for yes in ["eyelashes", "mina_lashes", "necro_lash", "head.lashes_l"] {
            assert!(is_lash_name(yes), "{yes}");
        }
        for no in ["lash_body", "lash_gear", "lash.lash_glove", "lash", "splash_fx"] {
            assert!(!is_lash_name(no), "{no}");
        }
    }
}
