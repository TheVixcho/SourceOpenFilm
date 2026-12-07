//! Meshes exported from a .blend by `scripts/blender/export_mod_mesh.py`
//! (`mesh.json` manifest + `mesh.bin` raw arrays).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Deserialize, serde::Serialize)]
struct ArrayRef {
    offset: usize,
    dtype: String,
    shape: Vec<usize>,
}

#[derive(Deserialize)]
struct ObjectEntry {
    name: String,
    materials: Vec<String>,
    arrays: HashMap<String, ArrayRef>,
}

#[derive(Deserialize, serde::Serialize, Clone, Debug)]
pub struct ImageEntry {
    pub name: String,
    pub file: String,
    pub colorspace: String,
}

#[derive(Deserialize)]
struct Manifest {
    bones: Vec<String>,
    objects: Vec<ObjectEntry>,
    #[serde(default)]
    images: HashMap<String, Vec<ImageEntry>>,
}

#[derive(Clone, Debug, Default)]
pub struct BlendObject {
    pub name: String,
    /// Material slot names (`""` for an empty slot).
    pub materials: Vec<String>,
    /// Armature space, metres.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// xyz + bitangent sign.
    pub tangents: Vec<[f32; 4]>,
    /// Blender UVs (origin bottom-left).
    pub uvs: Vec<[f32; 2]>,
    /// Indices into `BlendExport::bones`.
    pub bones: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub triangles: Vec<[u32; 3]>,
    /// Material slot per triangle.
    pub tri_material: Vec<u16>,
}

#[derive(Clone)]
pub struct BlendExport {
    pub dir: PathBuf,
    pub bones: Vec<String>,
    pub objects: Vec<BlendObject>,
    /// Material name → images it uses (saved as PNG under `dir`).
    pub images: HashMap<String, Vec<ImageEntry>>,
}

fn read_array<const N: usize, T: Copy + Default>(
    bin: &[u8],
    arrays: &HashMap<String, ArrayRef>,
    key: &str,
    dtype: &str,
    conv: fn(&[u8]) -> T,
) -> Result<Vec<[T; N]>, String> {
    let a = arrays.get(key).ok_or_else(|| format!("mesh.bin has no '{key}'"))?;
    if a.dtype != dtype {
        return Err(format!("'{key}' is {}, expected {dtype}", a.dtype));
    }
    let width = if a.shape.len() > 1 { a.shape[1] } else { 1 };
    if width != N {
        return Err(format!("'{key}' has {width} columns, expected {N}"));
    }
    let size = std::mem::size_of::<T>();
    let len = a.shape[0] * N * size;
    let raw = bin.get(a.offset..a.offset + len).ok_or_else(|| format!("'{key}' is out of range"))?;
    Ok(raw
        .chunks_exact(N * size)
        .map(|row| {
            let mut out = [T::default(); N];
            for (i, c) in row.chunks_exact(size).enumerate() {
                out[i] = conv(c);
            }
            out
        })
        .collect())
}

fn f32le(b: &[u8]) -> f32 {
    f32::from_le_bytes(b.try_into().unwrap())
}
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().unwrap())
}
fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes(b.try_into().unwrap())
}

impl BlendExport {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dir.join("mesh.json")).map_err(|e| format!("mesh.json: {e}"))?;
        let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("mesh.json: {e}"))?;
        let bin = std::fs::read(dir.join("mesh.bin")).map_err(|e| format!("mesh.bin: {e}"))?;
        let mut objects = Vec::new();
        for o in m.objects {
            let a = &o.arrays;
            let obj = BlendObject {
                name: o.name.clone(),
                materials: o.materials.clone(),
                positions: read_array::<3, f32>(&bin, a, "positions", "float32", f32le)?,
                normals: read_array::<3, f32>(&bin, a, "normals", "float32", f32le)?,
                tangents: read_array::<4, f32>(&bin, a, "tangents", "float32", f32le)?,
                uvs: read_array::<2, f32>(&bin, a, "uvs", "float32", f32le)?,
                bones: read_array::<4, u16>(&bin, a, "bones", "uint16", u16le)?,
                weights: read_array::<4, f32>(&bin, a, "weights", "float32", f32le)?,
                triangles: read_array::<3, u32>(&bin, a, "triangles", "uint32", u32le)?,
                tri_material: read_array::<1, u16>(&bin, a, "tri_material", "uint16", u16le)?.into_iter().map(|v| v[0]).collect(),
            };
            let n = obj.positions.len();
            if [obj.normals.len(), obj.tangents.len(), obj.uvs.len(), obj.bones.len(), obj.weights.len()].iter().any(|&l| l != n)
                || obj.tri_material.len() != obj.triangles.len()
                || obj.triangles.iter().flatten().any(|&i| i as usize >= n)
            {
                return Err(format!("{}: inconsistent arrays", o.name));
            }
            objects.push(obj);
        }
        Ok(Self { dir: dir.to_path_buf(), bones: m.bones, objects, images: m.images })
    }
}

impl BlendExport {
    /// Writes `mesh.json` + `mesh.bin` in the layout `export_mod_mesh.py` uses,
    /// so [`BlendExport::load`] (and the Blender side) can read it back.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut bin: Vec<u8> = Vec::new();
        let mut objects = Vec::new();
        for o in &self.objects {
            let mut arrays = serde_json::Map::new();
            let mut put = |key: &str, dtype: &str, rows: usize, cols: usize, bytes: Vec<u8>| {
                let shape = if cols == 1 { vec![rows] } else { vec![rows, cols] };
                arrays.insert(key.into(), serde_json::json!({"offset": bin.len(), "dtype": dtype, "shape": shape}));
                bin.extend(bytes);
            };
            let f = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
            put("positions", "float32", o.positions.len(), 3, f(o.positions.as_flattened()));
            put("normals", "float32", o.normals.len(), 3, f(o.normals.as_flattened()));
            put("tangents", "float32", o.tangents.len(), 4, f(o.tangents.as_flattened()));
            put("uvs", "float32", o.uvs.len(), 2, f(o.uvs.as_flattened()));
            put("bones", "uint16", o.bones.len(), 4, o.bones.as_flattened().iter().flat_map(|x| x.to_le_bytes()).collect());
            put("weights", "float32", o.weights.len(), 4, f(o.weights.as_flattened()));
            put("triangles", "uint32", o.triangles.len(), 3, o.triangles.as_flattened().iter().flat_map(|x| x.to_le_bytes()).collect());
            put("tri_material", "uint16", o.tri_material.len(), 1, o.tri_material.iter().flat_map(|x| x.to_le_bytes()).collect());
            objects.push(serde_json::json!({
                "name": o.name, "materials": o.materials,
                "vertex_count": o.positions.len(), "triangle_count": o.triangles.len(), "arrays": arrays,
            }));
        }
        let manifest = serde_json::json!({"bones": self.bones, "objects": objects, "images": self.images});
        std::fs::write(dir.join("mesh.bin"), bin).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("mesh.json"), serde_json::to_string(&manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
}

impl BlendObject {
    /// Gives vertices without weights (sum 0) the weights of the nearest
    /// weighted vertex. Returns how many were filled.
    pub fn fill_missing_weights(&mut self) -> usize {
        let weighted: Vec<usize> = (0..self.positions.len()).filter(|&i| self.weights[i].iter().sum::<f32>() > 0.0).collect();
        if weighted.is_empty() {
            return 0;
        }
        let mut filled = 0;
        for i in 0..self.positions.len() {
            if self.weights[i].iter().sum::<f32>() > 0.0 {
                continue;
            }
            let p = self.positions[i];
            let d2 = |j: usize| {
                let q = self.positions[j];
                (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)
            };
            let best = *weighted.iter().min_by(|&&a, &&b| d2(a).total_cmp(&d2(b))).unwrap();
            self.bones[i] = self.bones[best];
            self.weights[i] = self.weights[best];
            filled += 1;
        }
        filled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_then_load_round_trips() {
        let dir = std::env::temp_dir().join(format!("sof_blendmesh_{}", std::process::id()));
        let obj = BlendObject {
            name: "body".into(),
            materials: vec!["a".into(), "b".into()],
            positions: vec![[0.0, 1.0, 2.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            tangents: vec![[1.0, 0.0, 0.0, -1.0]; 3],
            uvs: vec![[0.5, 0.25]; 3],
            bones: vec![[1, 2, 0, 0]; 3],
            weights: vec![[0.75, 0.25, 0.0, 0.0]; 3],
            triangles: vec![[0, 1, 2]],
            tri_material: vec![1],
        };
        let e = BlendExport { dir: dir.clone(), bones: vec!["root".into(), "a".into(), "b".into()], objects: vec![obj], images: HashMap::new() };
        e.save(&dir).unwrap();
        let back = BlendExport::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back.bones, e.bones);
        let (a, b) = (&back.objects[0], &e.objects[0]);
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.tangents, b.tangents);
        assert_eq!(a.bones, b.bones);
        assert_eq!(a.triangles, b.triangles);
        assert_eq!(a.tri_material, b.tri_material);
        assert_eq!(a.materials, b.materials);
    }
}
