//! Merge several glTF/GLB props into ONE self-contained `.glb`.
//!
//! Every source keeps its own meshes, materials, textures, skins and node
//! hierarchy; all index references are remapped and all binary buffers are
//! concatenated into the single GLB `BIN` chunk. Each source is wrapped in a
//! new named parent node carrying the placement transform chosen in the
//! Background Builder. Animations, cameras and punctual lights are dropped:
//! a background layout is static set dressing.
//!
//! External image URIs (Source2Viewer writes PNGs next to each `.glb`) are
//! copied next to the output file so the merged GLB loads with the same
//! texture names the rest of the studio expects (Composition overrides, ORM
//! sidecars, etc.).

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One prop instance to bake into the merged GLB.
pub struct MergeInput {
    pub source: PathBuf,
    /// Name of the wrapper node (shown as the prop name in Blender / the Editor parts list).
    pub name: String,
    pub translation: [f32; 3],
    /// Quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

/// Parsed source asset: JSON document + its buffers (index-aligned with `buffers`).
struct SourceAsset {
    json: Value,
    buffers: Vec<Vec<u8>>,
    base_dir: PathBuf,
}

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

fn read_u32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn load_source(path: &Path) -> Result<SourceAsset, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let base_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let (json, bin): (Value, Option<Vec<u8>>) = if read_u32(&bytes, 0) == Some(GLB_MAGIC) {
        let mut json = None;
        let mut bin = None;
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let len = read_u32(&bytes, at).unwrap_or(0) as usize;
            let kind = read_u32(&bytes, at + 4).unwrap_or(0);
            let data = bytes
                .get(at + 8..at + 8 + len)
                .ok_or_else(|| format!("Truncated GLB chunk in {}", path.display()))?;
            match kind {
                CHUNK_JSON => {
                    json = Some(
                        serde_json::from_slice::<Value>(data)
                            .map_err(|e| format!("Bad glTF JSON in {}: {e}", path.display()))?,
                    )
                }
                CHUNK_BIN if bin.is_none() => bin = Some(data.to_vec()),
                _ => {}
            }
            at += 8 + len;
        }
        (json.ok_or_else(|| format!("GLB without JSON chunk: {}", path.display()))?, bin)
    } else {
        (
            serde_json::from_slice::<Value>(&bytes)
                .map_err(|e| format!("Bad glTF JSON in {}: {e}", path.display()))?,
            None,
        )
    };

    let mut buffers = Vec::new();
    let mut bin_slot = bin;
    for buf in json["buffers"].as_array().cloned().unwrap_or_default() {
        match buf.get("uri").and_then(Value::as_str) {
            None => buffers.push(bin_slot.take().unwrap_or_default()),
            Some(uri) if uri.starts_with("data:") => {
                return Err(format!(
                    "Embedded data: URI buffers are not supported ({})",
                    path.display()
                ));
            }
            Some(uri) => {
                let p = base_dir.join(uri);
                buffers.push(std::fs::read(&p).map_err(|e| format!("Cannot read buffer {}: {e}", p.display()))?);
            }
        }
    }
    Ok(SourceAsset { json, buffers, base_dir })
}

fn arr(v: &Value, key: &str) -> Vec<Value> {
    v.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn shift(v: &mut Value, key: &str, off: usize) {
    if let Some(n) = v.get(key).and_then(Value::as_u64) {
        v[key] = json!(n as usize + off);
    }
}

/// Remap every `{"index": n}` texture-info object found under keys ending in
/// `Texture` (core material slots and KHR_materials_* extensions alike).
fn remap_texture_infos(v: &mut Value, tex_off: usize) {
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if k.ends_with("Texture") && child.is_object() {
                    shift(child, "index", tex_off);
                }
                remap_texture_infos(child, tex_off);
            }
        }
        Value::Array(items) => {
            for it in items {
                remap_texture_infos(it, tex_off);
            }
        }
        _ => {}
    }
}

/// Pick a non-clashing destination file name for a copied texture.
fn place_image(
    src: &Path,
    out_dir: &Path,
    copied: &mut HashMap<PathBuf, String>,
    used_names: &mut HashMap<String, PathBuf>,
) -> Result<String, String> {
    let canon = src.canonicalize().unwrap_or_else(|_| src.to_path_buf());
    if let Some(name) = copied.get(&canon) {
        return Ok(name.clone());
    }
    let base = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("texture.png")
        .to_string();
    let mut name = base.clone();
    let mut n = 1;
    while let Some(owner) = used_names.get(&name) {
        if *owner == canon {
            break;
        }
        name = format!("p{n}_{base}");
        n += 1;
    }
    let dst = out_dir.join(&name);
    if src.is_file() {
        let same = dst.canonicalize().map(|d| d == canon).unwrap_or(false);
        if !same {
            std::fs::copy(src, &dst).map_err(|e| format!("Cannot copy texture {}: {e}", src.display()))?;
        }
    }
    used_names.insert(name.clone(), canon.clone());
    copied.insert(canon, name.clone());
    Ok(name)
}

fn pad4(buf: &mut Vec<u8>, byte: u8) {
    while buf.len() % 4 != 0 {
        buf.push(byte);
    }
}

/// Merge `inputs` into a single binary glTF written to `out_path`.
/// Returns the number of merged meshes.
pub fn merge_glbs(inputs: &[MergeInput], out_path: &Path) -> Result<usize, String> {
    if inputs.is_empty() {
        return Err("Nothing to merge: place at least one prop.".into());
    }
    let out_dir = out_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("Cannot create {}: {e}", out_dir.display()))?;

    let mut out: Map<String, Value> = Map::new();
    let keys = [
        "nodes", "meshes", "materials", "textures", "images", "samplers", "accessors", "bufferViews", "skins",
    ];
    let mut lists: HashMap<&str, Vec<Value>> = keys.iter().map(|k| (*k, Vec::new())).collect();
    let mut ext_used: Vec<String> = Vec::new();
    let mut ext_required: Vec<String> = Vec::new();
    let mut bin: Vec<u8> = Vec::new();
    let mut scene_roots: Vec<Value> = Vec::new();
    let mut copied: HashMap<PathBuf, String> = HashMap::new();
    let mut used_names: HashMap<String, PathBuf> = HashMap::new();
    // Each source asset is parsed once even if the prop is placed many times.
    let mut cache: HashMap<PathBuf, SourceAsset> = HashMap::new();

    for input in inputs {
        if !cache.contains_key(&input.source) {
            cache.insert(input.source.clone(), load_source(&input.source)?);
        }
        let src = &cache[&input.source];
        let j = &src.json;
        let off = |k: &str| lists[k].len();
        let (node_off, mesh_off, mat_off, tex_off, img_off, samp_off, acc_off, bv_off, skin_off) = (
            off("nodes"),
            off("meshes"),
            off("materials"),
            off("textures"),
            off("images"),
            off("samplers"),
            off("accessors"),
            off("bufferViews"),
            off("skins"),
        );

        // Buffers -> one BIN; remember where each source buffer starts.
        let mut buf_base = Vec::with_capacity(src.buffers.len());
        for b in &src.buffers {
            while bin.len() % 8 != 0 {
                bin.push(0);
            }
            buf_base.push(bin.len());
            bin.extend_from_slice(b);
        }

        for mut bv in arr(j, "bufferViews") {
            let b = bv.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
            let base = *buf_base.get(b).ok_or("bufferView references a missing buffer")?;
            let o = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
            bv["buffer"] = json!(0);
            bv["byteOffset"] = json!(base + o);
            lists.get_mut("bufferViews").unwrap().push(bv);
        }
        for mut acc in arr(j, "accessors") {
            shift(&mut acc, "bufferView", bv_off);
            if let Some(sp) = acc.get_mut("sparse") {
                if let Some(ix) = sp.get_mut("indices") {
                    shift(ix, "bufferView", bv_off);
                }
                if let Some(vals) = sp.get_mut("values") {
                    shift(vals, "bufferView", bv_off);
                }
            }
            lists.get_mut("accessors").unwrap().push(acc);
        }
        for mut img in arr(j, "images") {
            if let Some(uri) = img.get("uri").and_then(Value::as_str).map(str::to_string) {
                if !uri.starts_with("data:") {
                    let decoded = uri.replace("%20", " ");
                    let name = place_image(&src.base_dir.join(&decoded), &out_dir, &mut copied, &mut used_names)?;
                    img["uri"] = json!(name);
                }
            }
            shift(&mut img, "bufferView", bv_off);
            lists.get_mut("images").unwrap().push(img);
        }
        lists.get_mut("samplers").unwrap().extend(arr(j, "samplers"));
        for mut t in arr(j, "textures") {
            shift(&mut t, "source", img_off);
            shift(&mut t, "sampler", samp_off);
            if let Some(Value::Object(exts)) = t.get_mut("extensions") {
                for e in exts.values_mut() {
                    shift(e, "source", img_off);
                }
            }
            lists.get_mut("textures").unwrap().push(t);
        }
        for mut m in arr(j, "materials") {
            remap_texture_infos(&mut m, tex_off);
            lists.get_mut("materials").unwrap().push(m);
        }
        for mut mesh in arr(j, "meshes") {
            if let Some(prims) = mesh.get_mut("primitives").and_then(Value::as_array_mut) {
                for p in prims {
                    if let Some(Value::Object(attrs)) = p.get_mut("attributes") {
                        for a in attrs.values_mut() {
                            if let Some(n) = a.as_u64() {
                                *a = json!(n as usize + acc_off);
                            }
                        }
                    }
                    shift(p, "indices", acc_off);
                    shift(p, "material", mat_off);
                    if let Some(targets) = p.get_mut("targets").and_then(Value::as_array_mut) {
                        for t in targets {
                            if let Value::Object(tm) = t {
                                for a in tm.values_mut() {
                                    if let Some(n) = a.as_u64() {
                                        *a = json!(n as usize + acc_off);
                                    }
                                }
                            }
                        }
                    }
                    // Draco etc. would carry their own buffer references; drop them.
                    if let Value::Object(pm) = p {
                        pm.remove("extensions");
                    }
                }
            }
            lists.get_mut("meshes").unwrap().push(mesh);
        }
        for mut skin in arr(j, "skins") {
            shift(&mut skin, "inverseBindMatrices", acc_off);
            shift(&mut skin, "skeleton", node_off);
            if let Some(joints) = skin.get_mut("joints").and_then(Value::as_array_mut) {
                for jn in joints {
                    if let Some(n) = jn.as_u64() {
                        *jn = json!(n as usize + node_off);
                    }
                }
            }
            lists.get_mut("skins").unwrap().push(skin);
        }
        let src_nodes = arr(j, "nodes");
        let mut has_parent = vec![false; src_nodes.len()];
        for mut node in src_nodes {
            if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
                for c in children {
                    if let Some(n) = c.as_u64() {
                        if let Some(flag) = has_parent.get_mut(n as usize) {
                            *flag = true;
                        }
                        *c = json!(n as usize + node_off);
                    }
                }
            }
            shift(&mut node, "mesh", mesh_off);
            shift(&mut node, "skin", skin_off);
            if let Value::Object(nm) = &mut node {
                nm.remove("camera");
                nm.remove("extensions");
            }
            lists.get_mut("nodes").unwrap().push(node);
        }

        // Root nodes of the source's default scene (or every parentless node).
        let scene_idx = j.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
        let roots: Vec<usize> = arr(j, "scenes")
            .get(scene_idx)
            .and_then(|s| s.get("nodes"))
            .and_then(Value::as_array)
            .map(|v| v.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
            .unwrap_or_else(|| (0..has_parent.len()).filter(|i| !has_parent[*i]).collect());

        let wrapper = json!({
            "name": input.name,
            "translation": input.translation,
            "rotation": input.rotation,
            "scale": input.scale,
            "children": roots.iter().map(|r| r + node_off).collect::<Vec<_>>(),
        });
        let nodes = lists.get_mut("nodes").unwrap();
        scene_roots.push(json!(nodes.len()));
        nodes.push(wrapper);

        for (dst, key) in [(&mut ext_used, "extensionsUsed"), (&mut ext_required, "extensionsRequired")] {
            for e in arr(j, key).iter().filter_map(Value::as_str) {
                // Punctual lights / Draco are stripped above, so never advertise them.
                if e == "KHR_lights_punctual" || e == "KHR_draco_mesh_compression" {
                    continue;
                }
                if !dst.iter().any(|x| x == e) {
                    dst.push(e.to_string());
                }
            }
        }
    }

    pad4(&mut bin, 0);
    let mesh_count = lists["meshes"].len();
    out.insert(
        "asset".into(),
        json!({"version": "2.0", "generator": "SourceOpenFilm Background Builder"}),
    );
    out.insert("scene".into(), json!(0));
    out.insert("scenes".into(), json!([{ "name": "background", "nodes": scene_roots }]));
    for k in keys {
        let v = lists.remove(k).unwrap_or_default();
        if !v.is_empty() {
            out.insert(k.into(), Value::Array(v));
        }
    }
    if !bin.is_empty() {
        out.insert("buffers".into(), json!([{ "byteLength": bin.len() }]));
    }
    if !ext_used.is_empty() {
        out.insert("extensionsUsed".into(), json!(ext_used));
    }
    if !ext_required.is_empty() {
        out.insert("extensionsRequired".into(), json!(ext_required));
    }

    let mut json_bytes = serde_json::to_vec(&Value::Object(out)).map_err(|e| e.to_string())?;
    pad4(&mut json_bytes, b' ');
    let total = 12 + 8 + json_bytes.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    if !bin.is_empty() {
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin);
    }
    let tmp = out_path.with_extension("glb.tmp");
    std::fs::write(&tmp, &glb).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, out_path).map_err(|e| format!("Cannot finalize {}: {e}", out_path.display()))?;
    Ok(mesh_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "sof_glb_merge_{label}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Minimal single-triangle GLB with one material whose albedo is an external PNG.
    fn write_triangle_glb(path: &Path, tex_name: &str) {
        let mut bin = Vec::new();
        for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in v {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in [0u16, 1, 2] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        pad4(&mut bin, 0);
        let doc = json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": "root", "children": [1]}, {"name": "mesh_node", "mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
            "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
            "textures": [{"source": 0, "sampler": 0}],
            "samplers": [{}],
            "images": [{"uri": tex_name}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                 "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6}
            ],
            "buffers": [{"byteLength": bin.len()}]
        });
        let mut jb = serde_json::to_vec(&doc).unwrap();
        pad4(&mut jb, b' ');
        let total = 12 + 8 + jb.len() + 8 + bin.len();
        let mut glb = Vec::new();
        glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        glb.extend_from_slice(&jb);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin);
        std::fs::write(path, glb).unwrap();
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 10, 10, 255]));
        img.save(path.parent().unwrap().join(tex_name)).unwrap();
    }

    #[test]
    fn merges_two_props_into_valid_glb_with_remapped_indices() {
        let dir = temp_dir("merge");
        let a_dir = dir.join("crate");
        let b_dir = dir.join("barrel");
        std::fs::create_dir_all(&a_dir).unwrap();
        std::fs::create_dir_all(&b_dir).unwrap();
        let a = a_dir.join("crate.glb");
        let b = b_dir.join("barrel.glb");
        write_triangle_glb(&a, "crate_color.png");
        // Same texture FILE NAME as another prop but different content: must not clash.
        write_triangle_glb(&b, "crate_color.png");

        let out = dir.join("out").join("scene.glb");
        let inputs = vec![
            MergeInput {
                source: a.clone(),
                name: "crate_1".into(),
                translation: [1.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            },
            MergeInput {
                source: b,
                name: "barrel_1".into(),
                translation: [0.0, 0.0, 2.0],
                rotation: [0.0, 0.7071068, 0.0, 0.7071068],
                scale: [2.0; 3],
            },
            MergeInput {
                source: a,
                name: "crate_2".into(),
                translation: [-1.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            },
        ];
        let meshes = merge_glbs(&inputs, &out).unwrap();
        assert_eq!(meshes, 3);

        // The gltf crate validates every index reference on import.
        let (doc, buffers, images) = gltf::import(&out).expect("merged GLB must be valid glTF");
        assert_eq!(doc.meshes().count(), 3);
        assert_eq!(doc.nodes().count(), 9);
        assert_eq!(buffers.len(), 1);
        assert_eq!(images.len(), 3);
        let scene = doc.default_scene().unwrap();
        let names: Vec<_> = scene.nodes().map(|n| n.name().unwrap_or("").to_string()).collect();
        assert_eq!(names, ["crate_1", "barrel_1", "crate_2"]);
        // Each wrapper points at its own copy of the source hierarchy.
        for (root, expect_child) in scene.nodes().zip([0usize, 3, 6]) {
            assert_eq!(root.children().next().unwrap().index(), expect_child);
        }
        // Textures were copied next to the output with collision-safe names.
        assert!(out.parent().unwrap().join("crate_color.png").is_file());
        assert!(out.parent().unwrap().join("p1_crate_color.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_input_is_rejected() {
        let dir = temp_dir("empty");
        assert!(merge_glbs(&[], &dir.join("x.glb")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
