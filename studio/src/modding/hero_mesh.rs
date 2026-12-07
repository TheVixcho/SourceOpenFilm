//! A hero (or imported skin) `.glb` as editable mod geometry.
//!
//! The studio's hero glbs come from Source2Viewer: glTF axes (Y up) in metres,
//! the game's UV orientation, one mesh node per game mesh (body, gun…) and one
//! primitive per material. This reads them into a [`BlendExport`], the same
//! intermediate the `.blend` path uses, so both feed one mod writer
//! (`blend_skin::build_mod_from_export`):
//!
//! - position / normal / tangent: glTF `(x, y, z)` → game axes `(z, x, y)`,
//!   still in metres (a rotation, so handedness is kept);
//! - UV: `(u, v)` → Blender's `(u, 1 − v)`;
//! - bitangent sign: negated, Blender's convention (the writer negates it back).

use std::collections::HashMap;
use std::path::Path;

use super::blend_mesh::{BlendExport, BlendObject};

/// glTF axes → game axes.
fn to_game(v: [f32; 3]) -> [f32; 3] {
    [v[2], v[0], v[1]]
}

/// Game axes → glTF axes (inverse of [`to_game`]).
#[cfg_attr(not(test), allow(dead_code))]
pub fn to_gltf(v: [f32; 3]) -> [f32; 3] {
    [v[1], v[2], v[0]]
}

/// Cloth / simulation joints (`$cloth_…`) are not bones of the game model's
/// skeleton: each is mapped to the nearest real joint by rest position, so its
/// vertices follow the body rigidly instead of losing their weights.
fn sim_bone_remap(doc: &gltf::Gltf, skin: &gltf::Skin) -> Vec<u16> {
    let mut parent = vec![None; doc.nodes().len()];
    for n in doc.nodes() {
        for c in n.children() {
            parent[c.index()] = Some(n.index());
        }
    }
    let local: Vec<glam::Mat4> = doc.nodes().map(|n| glam::Mat4::from_cols_array_2d(&n.transform().matrix())).collect();
    let world = |mut i: usize| {
        let mut m = local[i];
        while let Some(p) = parent[i] {
            m = local[p] * m;
            i = p;
        }
        m.w_axis.truncate()
    };
    let joints: Vec<(String, glam::Vec3)> = skin.joints().map(|j| (j.name().unwrap_or("").to_string(), world(j.index()))).collect();
    (0..joints.len())
        .map(|i| {
            if !joints[i].0.starts_with('$') {
                return i as u16;
            }
            let p = joints[i].1;
            (0..joints.len())
                .filter(|&k| !joints[k].0.starts_with('$'))
                .min_by(|&a, &b| joints[a].1.distance_squared(p).total_cmp(&joints[b].1.distance_squared(p)))
                .unwrap_or(i) as u16
        })
        .collect()
}

pub fn export_from_glb(glb: &Path) -> Result<BlendExport, String> {
    let data = std::fs::read(glb).map_err(|e| format!("{}: {e}", glb.display()))?;
    let doc = gltf::Gltf::from_slice_without_validation(&data).map_err(|e| format!("{}: {e}", glb.display()))?;
    let blob = doc.blob.as_deref().ok_or("the .glb has no binary chunk")?;
    let buffer = |b: gltf::Buffer| -> Option<&[u8]> { matches!(b.source(), gltf::buffer::Source::Bin).then_some(blob) };

    let skin = doc.skins().next().ok_or("the model has no skeleton")?;
    let bones: Vec<String> = skin.joints().map(|j| j.name().unwrap_or("").to_string()).collect();
    let joint_remap = sim_bone_remap(&doc, &skin);

    let mut objects = Vec::new();
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        if node.skin().is_none() {
            continue;
        }
        let mut obj = BlendObject { name: node.name().or(mesh.name()).unwrap_or("mesh").to_string(), ..Default::default() };
        // Primitives often share one vertex buffer: read each POSITION accessor once.
        let mut base_of: HashMap<usize, u32> = HashMap::new();
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(buffer);
            let pos_acc = prim.get(&gltf::Semantic::Positions).ok_or("primitive without positions")?.index();
            let base = match base_of.get(&pos_acc) {
                Some(&b) => b,
                None => {
                    let b = obj.positions.len() as u32;
                    let pos: Vec<[f32; 3]> = reader.read_positions().ok_or("no positions")?.collect();
                    let n = pos.len();
                    let normals: Vec<[f32; 3]> = reader.read_normals().map(|i| i.collect()).unwrap_or_else(|| vec![[0.0, 0.0, 1.0]; n]);
                    let tangents: Vec<[f32; 4]> = reader.read_tangents().map(|i| i.collect()).unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 1.0]; n]);
                    let uvs: Vec<[f32; 2]> = reader.read_tex_coords(0).map(|i| i.into_f32().collect()).unwrap_or_else(|| vec![[0.0; 2]; n]);
                    let joints: Vec<[u16; 4]> = reader.read_joints(0).map(|i| i.into_u16().collect()).unwrap_or_else(|| vec![[0; 4]; n]);
                    let weights: Vec<[f32; 4]> = reader.read_weights(0).map(|i| i.into_f32().collect()).unwrap_or_else(|| vec![[0.0; 4]; n]);
                    for i in 0..n {
                        obj.positions.push(to_game(pos[i]));
                        obj.normals.push(to_game(normals[i]));
                        let t = to_game([tangents[i][0], tangents[i][1], tangents[i][2]]);
                        obj.tangents.push([t[0], t[1], t[2], -tangents[i][3]]);
                        obj.uvs.push([uvs[i][0], 1.0 - uvs[i][1]]);
                        obj.bones.push(joints[i].map(|j| joint_remap.get(j as usize).copied().unwrap_or(j)));
                        obj.weights.push(weights[i]);
                    }
                    base_of.insert(pos_acc, b);
                    b
                }
            };
            let mat_name = prim.material().name().unwrap_or("").to_string();
            let slot = match obj.materials.iter().position(|m| *m == mat_name) {
                Some(s) => s,
                None => {
                    obj.materials.push(mat_name);
                    obj.materials.len() - 1
                }
            } as u16;
            let idx: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..prim.get(&gltf::Semantic::Positions).map(|a| a.count()).unwrap_or(0) as u32).collect(),
            };
            for t in idx.chunks_exact(3) {
                obj.triangles.push([t[0] + base, t[1] + base, t[2] + base]);
                obj.tri_material.push(slot);
            }
        }
        if !obj.triangles.is_empty() {
            objects.push(obj);
        }
    }
    if objects.is_empty() {
        return Err("the model has no skinned meshes".into());
    }
    Ok(BlendExport { dir: glb.parent().unwrap_or(Path::new(".")).to_path_buf(), bones, objects, images: HashMap::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_round_trip() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(to_gltf(to_game(v)), v);
    }

    /// Reads every hero glb present (skipped when none are extracted).
    #[test]
    fn reads_local_hero_glbs() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("assets/heroes");
        let Ok(dirs) = std::fs::read_dir(&root) else { return };
        for d in dirs.flatten().take(3) {
            let glb = d.path().join(format!("{}.glb", d.file_name().to_string_lossy()));
            if !glb.is_file() {
                continue;
            }
            let e = export_from_glb(&glb).unwrap_or_else(|e| panic!("{}: {e}", glb.display()));
            for o in &e.objects {
                assert!(o.triangles.iter().flatten().all(|&i| (i as usize) < o.positions.len()), "{}", o.name);
                assert_eq!(o.tri_material.len(), o.triangles.len());
            }
        }
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;
    use std::path::PathBuf;

    /// `SOF_GLB=<hero.glb> SOF_MOD_NAME=<name> [SOF_BASE_MOD=<skin.vpk>] cargo test glb_to_mod -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn glb_to_mod() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let glb = PathBuf::from(std::env::var("SOF_GLB").unwrap());
        let export = export_from_glb(&glb).unwrap();
        let t = super::super::blend_skin::ModTarget {
            cli: root.join("tools/source2viewer/Source2Viewer-CLI"),
            name: std::env::var("SOF_MOD_NAME").unwrap_or("glb mod test".into()),
            hero_model: None,
            base_mod: std::env::var("SOF_BASE_MOD").ok().map(PathBuf::from),
            root,
        };
        let r = super::super::blend_skin::build_mod_from_export(&t, export, &|p, m| eprintln!("{p:.2} {m}")).unwrap();
        eprintln!("{r:#?}");
    }

    /// `SOF_GLB=<hero.glb> SOF_SAVE_DIR=<dir> cargo test glb_save -- --ignored`
    #[test]
    #[ignore]
    fn glb_save() {
        let glb = PathBuf::from(std::env::var("SOF_GLB").unwrap());
        export_from_glb(&glb).unwrap().save(Path::new(&std::env::var("SOF_SAVE_DIR").unwrap())).unwrap();
    }
}

#[cfg(test)]
mod piece_tests {
    use super::*;

    /// `SOF_GLB=<hero.glb> cargo test list_pieces -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn list_pieces() {
        let glb = std::path::PathBuf::from(std::env::var("SOF_GLB").unwrap());
        let m = super::super::mesh_edit::EditMesh::new(export_from_glb(&glb).unwrap());
        for (i, p) in m.pieces().iter().enumerate() {
            let o = &m.export.objects[p.obj];
            eprintln!(
                "{i:3} {} / {} : {} tris  min {:.2},{:.2},{:.2} max {:.2},{:.2},{:.2}",
                o.name, o.materials[p.slot as usize], p.tris.len(), p.min.x, p.min.y, p.min.z, p.max.x, p.max.y, p.max.z
            );
        }
    }
}
