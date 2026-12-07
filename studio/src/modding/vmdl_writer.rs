//! Model (`.vmdl_c`) writer by template transplant.
//!
//! Takes a compiled game model and replaces its embedded meshes with new
//! geometry, keeping everything else byte for byte: skeleton, embedded
//! animation, physics, distance field, animgraph references. Each new mesh
//! clones one template mesh's `MDAT` (so hitboxes, attachments and the mesh
//! skeleton come from the game) and gets its own uncompressed vertex and index
//! buffers. Only LOD 0 is written; every new mesh is shown at every LOD.
//!
//! Layout notes: docs/formats/source2-compiled.md.

use std::collections::HashMap;

use super::kv3::{self, kind, Node, Val};
use super::resource::{Block, Resource};
use super::vertex::{self, Vertex, VERTEX_SIZE};

/// One draw call of a new mesh: a material and its own triangles.
#[derive(Clone, Debug)]
pub struct NewDrawCall {
    /// Material path as the template writes it, e.g. `models/.../astro_v2.vmat`.
    pub material: String,
    pub vertices: Vec<Vertex>,
    /// Triangle list, indices local to `vertices`.
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct NewMesh {
    /// Index into the template's `CTRL.embedded_meshes` (body, gun...).
    pub template_mesh: usize,
    pub draw_calls: Vec<NewDrawCall>,
}

/// What a template mesh offers to the caller (to map bones and materials).
#[derive(Clone, Debug)]
pub struct TemplateMesh {
    pub name: String,
    /// LOD bitmask from `DATA.m_refLODGroupMasks` (1 = LOD 0).
    pub lod_mask: u64,
    pub materials: Vec<String>,
    /// Mesh-local bone names (`MDAT.m_skeleton.m_bones[].m_boneName`).
    pub bones: Vec<String>,
}

pub struct Template {
    res: Resource,
    ctrl: kv3::Doc,
    data: kv3::Doc,
    pub meshes: Vec<TemplateMesh>,
    /// Model skeleton: names and parents.
    pub model_bones: Vec<String>,
    pub model_parents: Vec<i32>,
}

fn kv_block(res: &Resource, index: usize) -> Result<kv3::Doc, String> {
    let b = res.blocks.get(index).ok_or_else(|| format!("block {index} missing"))?;
    kv3::read(&b.data).map_err(|e| format!("{} block {index}: {e}", b.kind_str()))
}

fn i64_at(n: &Node, key: &str) -> Option<i64> {
    n.get(key).and_then(|v| v.as_i64())
}

fn block_index_of(res: &Resource, kind: &str) -> Result<usize, String> {
    res.blocks.iter().position(|b| b.kind_str() == kind).ok_or_else(|| format!("model has no {kind} block"))
}

/// Sets an integer member keeping the compiler's type family (int32 vs int64)
/// and its constant encodings for 0 and 1.
fn set_int(parent: &mut Node, key: &str, v: i64) -> Result<(), String> {
    let old = parent.get(key).map(|n| n.tag.kind).ok_or_else(|| format!("missing {key}"))?;
    let node = match old {
        kind::INT64 | kind::INT64_ZERO | kind::INT64_ONE => match v {
            0 => Node { tag: kv3::Tag::plain(kind::INT64_ZERO), val: Val::Implied },
            1 => Node { tag: kv3::Tag::plain(kind::INT64_ONE), val: Val::Implied },
            _ => Node::i64(v),
        },
        kind::UINT32 => Node::u32(v as u32),
        kind::UINT64 => Node { tag: kv3::Tag::plain(kind::UINT64), val: Val::U64(v as u64) },
        _ => match v {
            0 => Node { tag: kv3::Tag::plain(kind::INT32_ZERO), val: Val::Implied },
            1 => Node { tag: kv3::Tag::plain(kind::INT32_ONE), val: Val::Implied },
            _ => Node::i32(v as i32),
        },
    };
    parent.set(key, node);
    Ok(())
}

/// Replaces the items of a typed array, cloning the element tag.
fn set_typed_items(parent: &mut Node, key: &str, items: Vec<Val>) -> Result<(), String> {
    let arr = parent.get_mut(key).ok_or_else(|| format!("missing {key}"))?;
    match &mut arr.val {
        Val::Typed { elem, items: old } => {
            let elem = *elem;
            *old = items.into_iter().map(|val| Node { tag: elem, val }).collect();
            if arr.tag.kind != kind::TYPED_ARRAY && old.len() > 255 {
                arr.tag.kind = kind::TYPED_ARRAY;
            }
            Ok(())
        }
        _ => Err(format!("{key} is not a typed array")),
    }
}

fn f32_vec(parent: &mut Node, key: &str, v: [f32; 3]) -> Result<(), String> {
    set_typed_items(parent, key, v.iter().map(|&x| Val::F32(x)).collect())
}

impl Template {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let res = Resource::parse(bytes)?;
        let ctrl = kv_block(&res, block_index_of(&res, "CTRL")?)?;
        let data = kv_block(&res, block_index_of(&res, "DATA")?)?;
        let lod_masks: Vec<u64> = data
            .root
            .get("m_refLODGroupMasks")
            .and_then(|n| n.items())
            .map(|v| v.iter().filter_map(|n| n.as_i64()).map(|v| v as u64).collect())
            .unwrap_or_default();
        let mut meshes = Vec::new();
        for (i, m) in ctrl.root.get("embedded_meshes").and_then(|n| n.items()).ok_or("CTRL has no embedded_meshes")?.iter().enumerate() {
            let data_block = i64_at(m, "m_nDataBlock").ok_or("embedded mesh without m_nDataBlock")? as usize;
            let mdat = kv_block(&res, data_block)?;
            let mut materials = Vec::new();
            for so in mdat.root.get("m_sceneObjects").and_then(|n| n.items()).unwrap_or(&[]) {
                for dc in so.get("m_drawCalls").and_then(|n| n.items()).unwrap_or(&[]) {
                    if let Some(s) = dc.get("m_material").and_then(|n| n.as_str()) {
                        materials.push(s.to_string());
                    }
                }
            }
            let bones = mdat
                .root
                .get("m_skeleton")
                .and_then(|s| s.get("m_bones"))
                .and_then(|n| n.items())
                .map(|v| v.iter().map(|b| b.get("m_boneName").and_then(|n| n.as_str()).unwrap_or("").to_string()).collect())
                .unwrap_or_default();
            meshes.push(TemplateMesh {
                name: m.get("m_Name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                lod_mask: lod_masks.get(i).copied().unwrap_or(1),
                materials,
                bones,
            });
        }
        let skel = data.root.get("m_modelSkeleton").ok_or("DATA has no m_modelSkeleton")?;
        let model_bones = skel
            .get("m_boneName")
            .and_then(|n| n.items())
            .map(|v| v.iter().map(|n| n.as_str().unwrap_or("").to_string()).collect())
            .unwrap_or_default();
        let model_parents = skel
            .get("m_nParent")
            .and_then(|n| n.items())
            .map(|v| v.iter().map(|n| n.as_i64().unwrap_or(-1) as i32).collect())
            .unwrap_or_default();
        Ok(Self { res, ctrl, data, meshes, model_bones, model_parents })
    }

    /// Mesh-local bone index for every model bone name: the bone itself when
    /// the template mesh skins to it, else its nearest ancestor that it does.
    pub fn bone_lookup(&self, mesh: usize) -> HashMap<String, u8> {
        let local: HashMap<&str, usize> =
            self.meshes[mesh].bones.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
        let mut out = HashMap::new();
        for (i, name) in self.model_bones.iter().enumerate() {
            let mut b = i as i32;
            while b >= 0 {
                if let Some(&l) = local.get(self.model_bones[b as usize].as_str()) {
                    if l < 256 {
                        out.insert(name.clone(), l as u8);
                    }
                    break;
                }
                b = self.model_parents.get(b as usize).copied().unwrap_or(-1);
            }
        }
        out
    }

    /// Writes the model with `meshes` replacing every embedded mesh.
    pub fn build(&self, meshes: &[NewMesh]) -> Result<Resource, String> {
        if meshes.is_empty() {
            return Err("no meshes to write".into());
        }
        let tmpl_meshes = self.ctrl.root.get("embedded_meshes").and_then(|n| n.items()).ok_or("CTRL has no embedded_meshes")?;

        // Template blocks that belong to meshes are dropped; the rest are kept in order.
        let mut mesh_blocks = std::collections::HashSet::new();
        for m in tmpl_meshes {
            for key in ["m_nDataBlock", "m_nMorphBlock", "m_nVBIBBlock", "m_nToolsVBBlock"] {
                if let Some(b) = i64_at(m, key).filter(|&b| b >= 0) {
                    mesh_blocks.insert(b as usize);
                }
            }
            for key in ["m_vertexBuffers", "m_indexBuffers", "m_toolsBuffers"] {
                for buf in m.get(key).and_then(|n| n.items()).unwrap_or(&[]) {
                    if let Some(b) = i64_at(buf, "m_nBlockIndex").filter(|&b| b >= 0) {
                        mesh_blocks.insert(b as usize);
                    }
                }
            }
        }
        // A vertex layout with blend weights (the body's), reused for every new mesh.
        let skinned_layout = tmpl_meshes
            .iter()
            .filter_map(|m| m.get("m_vertexBuffers").and_then(|n| n.items()).and_then(|v| v.first()))
            .find(|vb| i64_at(vb, "m_nElementSizeInBytes") == Some(VERTEX_SIZE as i64))
            .and_then(|vb| vb.get("m_inputLayoutFields").cloned())
            .ok_or("template has no 28-byte skinned vertex layout")?;
        // Its UV encoding: R16G16_SNORM (most heroes) or R16G16_FLOAT (Drifter).
        let uv_format = skinned_layout
            .items()
            .and_then(|f| f.iter().find(|x| x.get("m_pSemanticName").and_then(|n| n.as_str()) == Some("TEXCOORD")))
            .and_then(|x| i64_at(x, "m_Format"))
            .unwrap_or(vertex::UV_SNORM16);
        if uv_format != vertex::UV_SNORM16 && uv_format != vertex::UV_HALF {
            return Err(format!("unsupported TEXCOORD format {uv_format} in the template's vertex layout"));
        }

        let mut blocks: Vec<Block> = Vec::new();
        let mut ctrl_meshes = Vec::new();
        let mut remap_starts = Vec::new();
        let mut remap: Vec<Val> = Vec::new();
        let mut group_masks = Vec::new();
        let tmpl_remap: Vec<i64> = self
            .data
            .root
            .get("m_remappingTable")
            .and_then(|n| n.items())
            .map(|v| v.iter().filter_map(|n| n.as_i64()).collect())
            .unwrap_or_default();
        let tmpl_starts: Vec<i64> = self
            .data
            .root
            .get("m_remappingTableStarts")
            .and_then(|n| n.items())
            .map(|v| v.iter().filter_map(|n| n.as_i64()).collect())
            .unwrap_or_default();
        let tmpl_groups: Vec<Val> = self
            .data
            .root
            .get("m_refMeshGroupMasks")
            .and_then(|n| n.items())
            .map(|v| v.iter().map(|n| n.val.clone()).collect())
            .unwrap_or_default();

        for (mi, mesh) in meshes.iter().enumerate() {
            let t = tmpl_meshes.get(mesh.template_mesh).ok_or_else(|| format!("template mesh {} missing", mesh.template_mesh))?;
            let n_bones = self.meshes[mesh.template_mesh].bones.len();

            // Vertex and index buffers: draw calls one after the other.
            let mut vb = Vec::new();
            let mut indices: Vec<u32> = Vec::new();
            let mut ranges = Vec::new(); // (first vertex, end vertex, first index, index count)
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for dc in &mesh.draw_calls {
                let v0 = (vb.len() / VERTEX_SIZE) as u32;
                for v in &dc.vertices {
                    if v.bones.iter().any(|&b| b as usize >= n_bones.max(1)) {
                        return Err(format!("bone index out of range for mesh '{}'", self.meshes[mesh.template_mesh].name));
                    }
                    vertex::encode(v, uv_format, &mut vb);
                    for k in 0..3 {
                        lo[k] = lo[k].min(v.pos[k]);
                        hi[k] = hi[k].max(v.pos[k]);
                    }
                }
                if dc.indices.len() % 3 != 0 || dc.indices.iter().any(|&i| i as usize >= dc.vertices.len()) {
                    return Err(format!("bad triangle list for material {}", dc.material));
                }
                let i0 = indices.len();
                indices.extend(dc.indices.iter().map(|&i| i + v0));
                ranges.push((v0, v0 + dc.vertices.len() as u32, i0, dc.indices.len()));
            }
            let vcount = vb.len() / VERTEX_SIZE;
            if vcount == 0 {
                return Err("a mesh has no vertices".into());
            }
            let wide = vcount > 0xFFFF;
            let mut ib = Vec::with_capacity(indices.len() * if wide { 4 } else { 2 });
            for &i in &indices {
                if wide {
                    ib.extend_from_slice(&i.to_le_bytes());
                } else {
                    ib.extend_from_slice(&(i as u16).to_le_bytes());
                }
            }

            // MDAT: the template's, with new draw calls and bounds.
            let mut mdat = kv_block(&self.res, i64_at(t, "m_nDataBlock").unwrap_or(-1) as usize)?;
            {
                let so_list = mdat.root.get_mut("m_sceneObjects").and_then(|n| n.items_mut()).ok_or("MDAT has no scene objects")?;
                so_list.truncate(1);
                let so = so_list.first_mut().ok_or("MDAT has no scene object")?;
                f32_vec(so, "m_vMinBounds", lo)?;
                f32_vec(so, "m_vMaxBounds", hi)?;
                let tmpl_dcs: Vec<Node> = so.get("m_drawCalls").and_then(|n| n.items()).ok_or("no draw calls")?.to_vec();
                let mut new_dcs = Vec::new();
                for (dc, &(v0, v1, i0, ic)) in mesh.draw_calls.iter().zip(&ranges) {
                    let mut n = tmpl_dcs
                        .iter()
                        .find(|d| d.get("m_material").and_then(|m| m.as_str()) == Some(dc.material.as_str()))
                        .unwrap_or(&tmpl_dcs[0])
                        .clone();
                    n.set("m_material", Node::resource(dc.material.clone()));
                    set_int(&mut n, "m_nBaseVertex", 0)?;
                    set_int(&mut n, "m_nVertexCount", v1 as i64)?;
                    set_int(&mut n, "m_nAppliedIndexOffset", v0 as i64)?;
                    set_int(&mut n, "m_nStartIndex", i0 as i64)?;
                    set_int(&mut n, "m_nIndexCount", ic as i64)?;
                    // Every mesh is written with one vertex and one index buffer;
                    // template draw calls may bind a second one (Drifter's fluff).
                    for key in ["m_indexBuffer", "m_meshletPackedIVB"] {
                        if let Some(b) = n.get_mut(key).filter(|b| b.get("m_hBuffer").is_some()) {
                            set_int(b, "m_hBuffer", 0)?;
                            set_int(b, "m_nBindOffsetBytes", 0)?;
                        }
                    }
                    if let Some(vbs) = n.get_mut("m_vertexBuffers").and_then(|v| v.items_mut()) {
                        vbs.truncate(1);
                        if let Some(b) = vbs.first_mut() {
                            set_int(b, "m_hBuffer", 0)?;
                            set_int(b, "m_nBindOffsetBytes", 0)?;
                        }
                    }
                    new_dcs.push(n);
                }
                let arr = so.get_mut("m_drawCalls").unwrap();
                *arr.items_mut().unwrap() = new_dcs;
            }

            let vb_index = blocks.len();
            blocks.push(Block::new("MVTX", vb));
            let ib_index = blocks.len();
            blocks.push(Block::new("MIDX", ib));
            let mdat_index = blocks.len();
            blocks.push(Block::new("MDAT", kv3::write(&mdat)?));

            // CTRL entry.
            let mut e = t.clone();
            set_int(&mut e, "m_nMeshIndex", mi as i64)?;
            set_int(&mut e, "m_nDataBlock", mdat_index as i64)?;
            for key in ["m_nMorphBlock", "m_nVBIBBlock", "m_nToolsVBBlock"] {
                if e.get(key).is_some() {
                    set_int(&mut e, key, -1)?;
                }
            }
            let mut vdesc = t.get("m_vertexBuffers").and_then(|n| n.items()).and_then(|v| v.first()).cloned().ok_or("no vertex buffer")?;
            set_int(&mut vdesc, "m_nBlockIndex", vb_index as i64)?;
            vdesc.set("m_nElementCount", Node::u32(vcount as u32));
            vdesc.set("m_nElementSizeInBytes", Node::u32(VERTEX_SIZE as u32));
            vdesc.set("m_inputLayoutFields", skinned_layout.clone());
            vdesc.set("m_bMeshoptCompressed", Node::bool(false));
            let mut idesc = t.get("m_indexBuffers").and_then(|n| n.items()).and_then(|v| v.first()).cloned().ok_or("no index buffer")?;
            set_int(&mut idesc, "m_nBlockIndex", ib_index as i64)?;
            idesc.set("m_nElementCount", Node::u32(indices.len() as u32));
            idesc.set("m_nElementSizeInBytes", Node::u32(if wide { 4 } else { 2 }));
            idesc.set("m_bMeshoptCompressed", Node::bool(false));
            for (key, desc) in [("m_vertexBuffers", vdesc), ("m_indexBuffers", idesc)] {
                let arr = e.get_mut(key).unwrap();
                *arr.items_mut().unwrap() = vec![desc];
            }
            e.set("m_toolsBuffers", Node::array(vec![]));
            ctrl_meshes.push(e);

            // DATA: this mesh's slice of the bone remapping table.
            let s = *tmpl_starts.get(mesh.template_mesh).ok_or("remapping table too short")? as usize;
            let end = tmpl_starts.get(mesh.template_mesh + 1).map(|&v| v as usize).unwrap_or(tmpl_remap.len());
            remap_starts.push(Val::U32(remap.len() as u32));
            remap.extend(tmpl_remap[s..end].iter().map(|&v| Val::I32(v as i32)));
            group_masks.push(tmpl_groups.get(mesh.template_mesh).cloned().unwrap_or(Val::U64(u64::MAX)));
        }

        // Non-mesh template blocks follow the new mesh blocks, in template order.
        let mesh_count = blocks.len();
        let kept: Vec<usize> = (0..self.res.blocks.len()).filter(|i| !mesh_blocks.contains(i)).collect();
        let new_index: HashMap<usize, usize> = kept.iter().enumerate().map(|(r, &i)| (i, mesh_count + r)).collect();

        let mut ctrl = self.ctrl.clone();
        *ctrl.root.get_mut("embedded_meshes").and_then(|n| n.items_mut()).unwrap() = ctrl_meshes;
        if let Val::Object(members) = &mut ctrl.root.val {
            for (k, v) in members.iter_mut() {
                if k == "embedded_meshes" {
                    continue;
                }
                if let Val::Object(fields) = &mut v.val {
                    for (fk, fv) in fields.iter_mut() {
                        if fk.ends_with("_block") {
                            let old = fv.as_i64().unwrap_or(-1);
                            if old >= 0 {
                                let ni = *new_index.get(&(old as usize)).ok_or_else(|| format!("{k}.{fk} points at a mesh block"))?;
                                let mut holder = Node::object(vec![("v".into(), fv.clone())]);
                                set_int(&mut holder, "v", ni as i64)?;
                                *fv = holder.get("v").unwrap().clone();
                            }
                        }
                    }
                }
            }
        }

        let mut data = self.data.clone();
        set_typed_items(&mut data.root, "m_refLODGroupMasks", meshes.iter().map(|_| Val::U32(255)).collect())?;
        set_typed_items(&mut data.root, "m_refMeshGroupMasks", group_masks)?;
        set_typed_items(&mut data.root, "m_remappingTableStarts", remap_starts)?;
        set_typed_items(&mut data.root, "m_remappingTable", remap)?;

        let mut out = blocks;
        for &i in &kept {
            let b = &self.res.blocks[i];
            match b.kind_str() {
                "CTRL" => out.push(Block::new("CTRL", kv3::write(&ctrl)?)),
                "DATA" => out.push(Block::new("DATA", kv3::write(&data)?)),
                _ => out.push(b.clone()),
            }
        }
        debug_assert!(new_index.iter().all(|(&o, &n)| out[n].kind == self.res.blocks[o].kind));
        Ok(Resource { header_version: self.res.header_version, version: self.res.version, blocks: out })
    }
}
