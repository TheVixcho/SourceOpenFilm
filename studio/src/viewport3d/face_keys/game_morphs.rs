//! The model's own glTF morph targets. Face rules of some heroes (Victor, Rem)
//! build their ARKit keys from them with `{"morph": name, "half": name}` ops.

use glam::Vec3;
use std::collections::HashMap;

/// A vertex is found again by its position and normal, which the loader copies
/// unchanged (upper and lower lips may share positions, not normals).
type VertexId = [i32; 6];

fn id(pos: [f32; 3], normal: [f32; 3]) -> VertexId {
    let q = |v: f32| (v * 1e5).round() as i32;
    [q(pos[0]), q(pos[1]), q(pos[2]), q(normal[0]), q(normal[1]), q(normal[2])]
}

#[derive(Default)]
pub struct GameMorphs {
    by_name: HashMap<String, HashMap<VertexId, [f32; 3]>>,
}

impl GameMorphs {
    /// Read every named morph target of the document. `buffer` returns the
    /// bytes of a glTF buffer by index.
    pub fn read<'a>(doc: &'a gltf::Gltf, buffer: impl Fn(usize) -> Option<&'a [u8]> + Clone) -> Self {
        let mut by_name: HashMap<String, HashMap<VertexId, [f32; 3]>> = HashMap::new();
        for mesh in doc.meshes() {
            let Some(extras) = mesh.extras().as_ref() else { continue };
            let Ok(extras) = serde_json::from_str::<serde_json::Value>(extras.get()) else { continue };
            let Some(names) = extras["targetNames"].as_array() else { continue };
            for prim in mesh.primitives() {
                let buffer = buffer.clone();
                let reader = prim.reader(move |b| buffer(b.index()));
                let (Some(pos), Some(nrm)) = (reader.read_positions(), reader.read_normals()) else { continue };
                let base: Vec<VertexId> = pos.zip(nrm).map(|(p, n)| id(p, n)).collect();
                for ((deltas, _, _), name) in reader.read_morph_targets().zip(names) {
                    let (Some(deltas), Some(name)) = (deltas, name.as_str()) else { continue };
                    let out = by_name.entry(name.to_string()).or_default();
                    for (v, d) in base.iter().zip(deltas) {
                        if d != [0.0; 3] {
                            out.insert(*v, d);
                        }
                    }
                }
            }
        }
        Self { by_name }
    }

    /// Deltas of every target over a list of (position, normal) vertices.
    pub fn over(&self, verts: &[([f32; 3], [f32; 3])]) -> HashMap<String, Vec<Vec3>> {
        let ids: Vec<VertexId> = verts.iter().map(|&(p, n)| id(p, n)).collect();
        self.by_name
            .iter()
            .filter_map(|(name, m)| {
                let d: Vec<Vec3> = ids.iter().map(|v| m.get(v).map(|&d| Vec3::from(d)).unwrap_or(Vec3::ZERO)).collect();
                d.iter().any(|v| *v != Vec3::ZERO).then(|| (name.clone(), d))
            })
            .collect()
    }
}
