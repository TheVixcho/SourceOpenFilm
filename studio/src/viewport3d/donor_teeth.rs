//! Generic teeth for heads whose game model has none: Paige's teeth, scaled to the
//! target mouth, kept behind the lips, the lower row riding the jaw keys.

use glam::Vec3;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{face_marks, CpuPrimitive, CpuTexture, CpuVerts, FacePrimRole, Vertex};

/// Height of a row from the tips that is kept whole (metres).
const GUM: f32 = 0.008;

/// How far the upper row comes down with the jaw fully open (metres).
const UPPER_DROP: f32 = 0.008;

/// Image index of the donor texture, outside anything a model file uses.
const TEETH_IMG: usize = usize::MAX - 7;

/// Model files (stem) of the heroes that have a mouth but no teeth of their own.
const TOOTHLESS: &[&str] = &[
    "archer", "astro", "chessmaster", "doorman", "fencer", "haze", "hornet", "kelvin",
    "lash", "mirage", "nano", "necro", "pocket", "warden", "wraith", "yamato",
];

struct Donor {
    pos: Vec<Vec3>,
    nrm: Vec<Vec3>,
    uv: Vec<[f32; 2]>,
    tris: Vec<u32>,
    /// Per vertex: true for the lower row (whole connected pieces).
    lower: Vec<bool>,
    /// Half width of the mouth it was modelled for.
    half_width: f32,
    /// How far behind the front of the lips the front teeth sit.
    recess: f32,
    tex: (u32, u32, Vec<u8>),
}

fn donor_path(glb: &Path) -> Option<PathBuf> {
    Some(glb.parent()?.parent()?.join("bookworm").join("bookworm.glb"))
}

/// Front-most skin (largest z) near `(x, y)`.
fn front_z(skin: &[Vec3], x: f32, y: f32, rx: f32, ry: f32) -> Option<f32> {
    skin.iter().filter(|p| (p.x - x).abs() < rx && (p.y - y).abs() < ry).map(|p| p.z).reduce(f32::max)
}

/// Union-find over welded positions: the connected piece of every vertex.
fn pieces(pos: &[Vec3], tris: &[u32]) -> Vec<usize> {
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let mut key: HashMap<[i32; 3], usize> = HashMap::new();
    let weld: Vec<usize> = pos
        .iter()
        .enumerate()
        .map(|(i, p)| *key.entry((*p * 1.0e5).round().as_ivec3().to_array()).or_insert(i))
        .collect();
    let mut parent: Vec<usize> = (0..pos.len()).collect();
    for t in tris.chunks_exact(3) {
        for k in 1..3 {
            let a = find(&mut parent, weld[t[0] as usize]);
            let b = find(&mut parent, weld[t[k] as usize]);
            parent[a] = b;
        }
    }
    (0..pos.len()).map(|i| find(&mut parent, weld[i])).collect()
}

fn load_donor(path: &Path) -> Option<Donor> {
    let gltf = gltf::Gltf::open(path).ok()?;
    let blob = gltf.blob.as_deref()?;
    let data = |_: gltf::Buffer| Some(blob);
    let is = |p: &gltf::Primitive, part: &str| p.material().name().is_some_and(|n| n.to_ascii_lowercase().contains(part));
    let prims = || gltf.meshes().flat_map(|m| m.primitives().collect::<Vec<_>>());

    let teeth = prims().find(|p| is(p, "teeth"))?;
    let reader = teeth.reader(data);
    let all_pos: Vec<Vec3> = reader.read_positions()?.map(Vec3::from).collect();
    let all_nrm: Vec<Vec3> = reader.read_normals()?.map(Vec3::from).collect();
    let all_uv: Vec<[f32; 2]> = reader.read_tex_coords(0)?.into_f32().collect();
    // The accessors are shared with other parts: keep only the vertices the teeth use.
    let mut map: HashMap<u32, u32> = HashMap::new();
    let (mut pos, mut nrm, mut uv, mut tris) = (vec![], vec![], vec![], vec![]);
    for i in reader.read_indices()?.into_u32() {
        let n = *map.entry(i).or_insert_with(|| {
            pos.push(all_pos[i as usize]);
            nrm.push(all_nrm[i as usize]);
            uv.push(all_uv[i as usize]);
            pos.len() as u32 - 1
        });
        tris.push(n);
    }

    let marks = face_marks::for_glb(path)?;
    let head = gltf.nodes().find(|n| n.name() == Some("head"))?.index();
    let origin = world_translation(&gltf, head)?;
    let seam = origin.y + (marks.lip_up.y + marks.lip_lo.y) / 2.0;
    let skin: Vec<Vec3> = prims()
        .filter(|p| is(p, "bookworm_head"))
        .filter_map(|p| {
            let r = p.reader(data);
            let all: Vec<Vec3> = r.read_positions()?.map(Vec3::from).collect();
            Some(r.read_indices()?.into_u32().map(|i| all[i as usize]).collect::<Vec<_>>())
        })
        .flatten()
        .collect();
    let lips = front_z(&skin, origin.x, seam, 0.008, 0.012)?;
    let teeth_front = pos.iter().map(|p| p.z).reduce(f32::max)?;

    let piece = pieces(&pos, &tris);
    let mut sum: HashMap<usize, (f32, f32)> = HashMap::new();
    for (i, &p) in piece.iter().enumerate() {
        let e = sum.entry(p).or_default();
        *e = (e.0 + pos[i].y, e.1 + 1.0);
    }
    let lower = piece.iter().map(|p| sum[p].0 / sum[p].1 < seam).collect();

    let source = teeth.material().pbr_metallic_roughness().base_color_texture()?.texture().source().source();
    let gltf::image::Source::Uri { uri, .. } = source else { return None };
    let img = image::open(path.parent()?.join(uri)).ok()?.to_rgba8();
    let mut rgba = img.as_raw().clone();
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(Donor {
        pos,
        nrm,
        uv,
        tris,
        lower,
        half_width: marks.corner.x.abs(),
        recess: (lips - teeth_front).clamp(0.006, 0.014),
        tex: (img.width(), img.height(), rgba),
    })
}

fn world_translation(gltf: &gltf::Gltf, node: usize) -> Option<Vec3> {
    let mut parent = HashMap::new();
    for n in gltf.nodes() {
        for c in n.children() {
            parent.insert(c.index(), n.index());
        }
    }
    let local = |i: usize| gltf.nodes().nth(i).map(|n| glam::Mat4::from_cols_array_2d(&n.transform().matrix()));
    let mut world = local(node)?;
    let mut i = node;
    while let Some(&p) = parent.get(&i) {
        world = local(p)? * world;
        i = p;
    }
    Some(world.transform_point3(Vec3::ZERO))
}

/// Where the lower jaw goes in one key: a turn about the pivot, or a plain shift.
fn jaw_motion(pivot: Vec3, rest: Vec3, moved: Vec3, turns: bool) -> impl Fn(Vec3) -> Vec3 {
    let a = rest - pivot;
    let b = moved - pivot;
    let angle = if turns { b.y.atan2(b.z) - a.y.atan2(a.z) } else { 0.0 };
    let shift = if turns { Vec3::ZERO } else { moved - rest };
    move |p: Vec3| {
        let d = p - pivot;
        let (s, c) = angle.sin_cos();
        let turned = Vec3::new(d.x, d.y * c + d.z * s, d.z * c - d.y * s);
        turned - d + shift
    }
}

/// The teeth for the model at `glb`, if it needs them and Paige has been imported.
/// `prims` must already carry the face keys named by `names`.
pub(super) fn build(
    glb: &Path,
    prims: &[CpuPrimitive],
    names: &[String],
    head_origin: Vec3,
    jaw_pivot: Option<Vec3>,
) -> Option<(CpuPrimitive, CpuTexture)> {
    let stem = glb.file_stem()?.to_str()?.to_ascii_lowercase();
    if names.is_empty() || !TOOTHLESS.contains(&stem.as_str()) {
        return None;
    }
    static DONOR: OnceLock<Option<Donor>> = OnceLock::new();
    let donor = DONOR.get_or_init(|| donor_path(glb).and_then(|p| load_donor(&p))).as_ref()?;
    let marks = face_marks::for_glb(glb)?;

    // Every vertex of the primitives the face keys move: (primitive, vertex).
    let mut skin = Vec::new();
    let mut src = Vec::new();
    for (pi, p) in prims.iter().enumerate() {
        if p.face_morph.is_empty() || p.face_role == FacePrimRole::MouthInner {
            continue;
        }
        let CpuVerts::Skinned(ref v) = p.vertices else { continue };
        for &i in &p.indices {
            skin.push(Vec3::from(v[i as usize].pos));
            src.push((pi, i as usize));
        }
    }
    // The mouth bag starts on the lip line itself; the face handles are only near it.
    let bag_front = prims
        .iter()
        .filter(|p| p.mat_name == "mouth_interior")
        .filter_map(|p| match p.vertices {
            CpuVerts::Skinned(ref v) => Some(v),
            _ => None,
        })
        .flatten()
        .filter(|v| (v.pos[0] - head_origin.x).abs() < 0.004)
        .max_by(|a, b| a.pos[2].total_cmp(&b.pos[2]))
        .map(|v| Vec3::from(v.pos));
    let marked = head_origin.y + (marks.lip_up.y + marks.lip_lo.y) / 2.0;
    let bag_front = bag_front.filter(|p| (p.y - marked).abs() < 0.012);
    let seam = bag_front.map_or(marked, |p| p.y);
    // A moustache is in front of the lips and moves with them: trust the bag first.
    let lips = match bag_front {
        Some(p) => p.z,
        None => front_z(&skin, head_origin.x, seam, 0.008, 0.012)?,
    };
    let scale = (marks.corner.x.abs() / donor.half_width).clamp(0.65, 1.1);

    let extent = |lower: bool, max: bool| {
        donor.pos.iter().zip(&donor.lower).filter(|(_, &l)| l == lower).map(|(p, _)| p.y).reduce(if max { f32::max } else { f32::min })
    };
    let upper_tip = extent(false, false)?;
    // Level the lower row with its front teeth: canines would stand out at the corners.
    let lower_tip = donor.pos.iter().zip(&donor.lower).filter(|(p, &l)| l && p.x.abs() < 0.008).map(|(p, _)| p.y).reduce(f32::max)?;
    let front = donor.pos.iter().map(|p| p.z).reduce(f32::max)?;
    let back = donor.recess * scale;
    let mut pos: Vec<Vec3> = donor
        .pos
        .iter()
        .zip(&donor.lower)
        .map(|(p, &lower)| {
            // The lower arch is narrower, so its canines stay inside the corners.
            let (tip, at, wide) = if lower { (lower_tip, seam - 0.0085 * scale, 0.9) } else { (upper_tip, seam + 0.0015, 1.0) };
            // Gums deeper than a few millimetres are squashed: at full height they come out of the chin.
            let h = if lower { p.y.min(tip) - tip } else { p.y - tip };
            let h = h.clamp(-GUM, GUM) + (h - h.clamp(-GUM, GUM)) * 0.3;
            let mut q = Vec3::new(head_origin.x + p.x * scale * wide, at + h * scale, lips - back + (p.z - front) * scale);
            // Never through the face: stay behind the skin in front of this spot.
            if let Some(z) = front_z(&skin, q.x, q.y, 0.006, 0.006) {
                q.z = q.z.min(z - 0.006);
            }
            q
        })
        .collect();

    // The chin shows where the jaw goes in each key.
    let chin: Vec<usize> = (0..skin.len())
        .filter(|&i| {
            let p = skin[i];
            (p.x - head_origin.x).abs() < 0.012 && p.y < seam - 0.014 && p.y > seam - 0.034 && p.z > lips - 0.025
        })
        .collect();
    let pivot = jaw_pivot.unwrap_or_else(|| head_origin + Vec3::new(0.0, marks.jaw.y + 0.04, 0.01));
    let skin_delta = |i: usize, ki: usize| {
        let (pi, vi) = src[i];
        prims[pi].face_morph.iter().find(|(k, _)| *k as usize == ki).map_or(Vec3::ZERO, |(_, d)| Vec3::from(d[vi]))
    };
    let mut motions = Vec::new();
    for (ki, name) in names.iter().enumerate() {
        if !name.starts_with("jaw") || chin.is_empty() {
            continue;
        }
        let (mut rest, mut moved) = (Vec3::ZERO, Vec3::ZERO);
        for &i in &chin {
            rest += skin[i];
            moved += skin[i] + skin_delta(i, ki);
        }
        let n = chin.len() as f32;
        let (rest, moved) = (rest / n, moved / n);
        if (moved - rest).length() < 3.0e-4 {
            continue;
        }
        motions.push((ki, jaw_motion(pivot, rest, moved, name.starts_with("jawOpen"))));
    }
    // The chin drops further back than the teeth do: keep the lower row behind it
    // with the mouth wide open too.
    if let Some(open) = names.iter().position(|n| n == "jawOpen") {
        if let Some((_, motion)) = motions.iter().find(|(k, _)| *k == open) {
            let posed: Vec<Vec3> = (0..skin.len()).map(|i| skin[i] + skin_delta(i, open)).collect();
            for (p, _) in pos.iter_mut().zip(&donor.lower).filter(|(_, &l)| l) {
                let q = *p + motion(*p);
                if let Some(z) = front_z(&posed, q.x, q.y, 0.006, 0.006) {
                    p.z -= (q.z - (z - 0.006)).max(0.0);
                }
            }
        }
    }
    let face_morph: Vec<(u16, Vec<[f32; 3]>)> = motions
        .iter()
        .map(|(ki, motion)| {
            // The upper row waits just above the closed lips, so that no tooth shows
            // through the seam, and comes down as the mouth opens.
            let drop = if names[*ki] == "jawOpen" { -UPPER_DROP } else { 0.0 };
            let delta = pos.iter().zip(&donor.lower).map(|(&p, &l)| if l { motion(p).to_array() } else { [0.0, drop, 0.0] }).collect();
            (*ki as u16, delta)
        })
        .collect();

    let mut verts = Vec::with_capacity(pos.len());
    for (i, &c) in pos.iter().enumerate() {
        let near = (0..skin.len()).min_by(|&a, &b| (skin[a] - c).length_squared().total_cmp(&(skin[b] - c).length_squared()))?;
        let (pi, vi) = src[near];
        let CpuVerts::Skinned(ref sv) = prims[pi].vertices else { return None };
        verts.push(Vertex {
            pos: c.to_array(),
            normal: donor.nrm[i].to_array(),
            uv: donor.uv[i],
            joints: sv[vi].joints,
            weights: sv[vi].weights,
            color: [1.0; 4],
        });
    }

    let mut part = prims[src.first()?.0].clone();
    part.vertices = CpuVerts::Skinned(verts);
    part.indices = donor.tris.clone();
    part.face_morph = face_morph;
    part.mat_name = "donor_teeth".to_string();
    part.tex_name = None;
    part.base_color = [1.0; 4];
    part.img_idx = Some(TEETH_IMG);
    part.orm_img_idx = None;
    part.normal_img_idx = None;
    part.emissive_img_idx = None;
    part.world_overlay_img_idx = None;
    part.emissive_overlay_img_idx = None;
    part.emissive_factor = [0.0; 3];
    part.is_npr = false;
    part.is_glass = false;
    part.alpha_mode = 0;
    part.vertex_color_strength = 0.0;
    part.roughness_factor = 0.55;
    part.metallic_factor = 0.0;
    part.face_role = FacePrimRole::MouthInner;
    part.default_hidden = false;
    let (w, h, rgba) = donor.tex.clone();
    Some((part, CpuTexture { img_idx: TEETH_IMG, w, h, rgba }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lower_teeth_turn_with_the_chin() {
        let pivot = Vec3::new(0.0, 0.0, 0.05);
        let rest = pivot + Vec3::new(0.0, -0.05, 0.08);
        // Chin turned down about x: forward goes down.
        let (s, c) = 0.2_f32.sin_cos();
        let d = rest - pivot;
        let moved = pivot + Vec3::new(d.x, d.y * c - d.z * s, d.z * c + d.y * s);
        let motion = jaw_motion(pivot, rest, moved, true);
        assert!((rest + motion(rest) - moved).length() < 1e-5);
    }

    #[test]
    fn separate_rows_are_separate_pieces() {
        let pos = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z * 5.0, Vec3::Z * 5.0 + Vec3::X, Vec3::Z * 5.0 + Vec3::Y];
        let p = pieces(&pos, &[0, 1, 2, 3, 4, 5]);
        assert!(p[0] == p[1] && p[1] == p[2] && p[3] == p[5] && p[0] != p[3]);
    }
}
