//! Zero-copy glTF/GLB buffer & accessor decoding (`AccView`), static map material batching,
//! bounded worker-pool texture decoding, and automatic hero facial landmark detection.

use super::follow;
use super::*;

pub(super) fn read_gltf_buffers(doc: &Gltf, base_path: &Path) -> Result<Vec<Vec<u8>>, String> {
    let base_dir = base_path.parent().unwrap_or(Path::new("."));
    let mut buffers = Vec::new();
    for buf in doc.buffers() {
        match buf.source() {
            gltf::buffer::Source::Bin => {
                let blob = doc
                    .blob
                    .as_deref()
                    .ok_or_else(|| "GLB missing binary buffer".to_string())?;
                buffers.push(blob.to_vec());
            }
            gltf::buffer::Source::Uri(uri) => {
                let data = std::fs::read(base_dir.join(uri))
                    .map_err(|e| format!("Failed reading buffer {}: {}", uri, e))?;
                buffers.push(data);
            }
        }
    }
    Ok(buffers)
}

pub(super) fn open_gltf_lenient(path: &Path) -> Result<Gltf, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Failed opening file: {}", e))?;
    let reader = std::io::BufReader::new(file);
    Gltf::from_reader_without_validation(reader).map_err(|e| format!("Failed reading GLB/GLTF: {}", e))
}

pub(super) fn is_blend_or_layer_material(mat_name: &str) -> bool {
    let lower = mat_name.to_ascii_lowercase();
    lower.contains("_blend") || lower.contains("_layer") || lower.contains("_tintable")
}

/// Source 2 multi-layer/blend/tintable meshes encode blend weight 0 (unpainted Layer 0 default)
/// as `COLOR_0 = (0, 0, 0, 0)` (or `(0, 0, 0, a)` on blend/layer materials) rather than black
/// albedo. Normalize those sentinel values to neutral white `[1, 1, 1, 1]`.
pub(super) fn normalize_vertex_color0(col: [f32; 4], is_blend_or_layer: bool) -> [f32; 4] {
    let is_black_rgb = col[0] < 0.01 && col[1] < 0.01 && col[2] < 0.01;
    if is_black_rgb && (col[3] < 0.01 || is_blend_or_layer) {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        col
    }
}

pub(super) fn merge_animations_from_gltf(scene: &mut GpuScene, path: &Path) -> Result<Option<String>, String> {
    let doc = open_gltf_lenient(path)?;
    let buffers = read_gltf_buffers(&doc, path)?;
    let src_names: Vec<String> = doc
        .nodes()
        .map(|n| n.name().unwrap_or("").to_string())
        .collect();

    let mut first_added: Option<String> = None;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("custom");

    for (idx, anim) in doc.animations().enumerate() {
        let base_name = anim
            .name()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("{}_{}", stem, idx));
        let mut channels = Vec::new();
        let mut duration = 0.0_f32;
        for ch in anim.channels() {
            let src_node_idx = ch.target().node().index();
            let target_name = src_names.get(src_node_idx).map(String::as_str).unwrap_or("");
            let Some(&dest_node) = scene.node_by_name.get(target_name) else {
                continue;
            };
            let reader = ch.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let timestamps: Vec<f32> = inputs.collect();
            if let Some(&last_t) = timestamps.last() {
                duration = duration.max(last_t);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let data = match outputs {
                ReadOutputs::Translations(it) => ChannelData::Translation(it.map(Vec3::from).collect()),
                ReadOutputs::Rotations(it) => ChannelData::Rotation(it.into_f32().map(safe_quat).collect()),
                ReadOutputs::Scales(it) => ChannelData::Scale(it.map(Vec3::from).collect()),
                ReadOutputs::MorphTargetWeights(_) => continue,
            };
            channels.push(AnimChannel {
                node: dest_node,
                timestamps,
                interpolation: ch.sampler().interpolation(),
                data,
            });
        }
        if channels.is_empty() {
            continue;
        }
        let unique_name = if scene.anim_by_name.contains_key(&base_name) {
            format!("custom/{}_{}", stem, base_name)
        } else {
            base_name
        };
        if first_added.is_none() {
            first_added = Some(unique_name.clone());
        }
        scene.anim_by_name.insert(unique_name.clone(), scene.animations.len());
        scene.animations.push(LoadedAnim {
            name: unique_name,
            duration,
            gltf_anim_idx: None,
            sofanim: None,
            channels: Some(channels),
            facial_track: None,
        });
    }

    if first_added.is_none() {
        return Err("No matching skeleton bone animations found in that file.".to_string());
    }
    Ok(first_added)
}

pub(super) fn load_uri_buffers(doc: &Gltf, base_path: &Path) -> Result<Vec<Option<Vec<u8>>>, String> {
    let base_dir = base_path.parent().unwrap_or(Path::new("."));
    let mut uri_buffers = Vec::new();
    for buf in doc.buffers() {
        match buf.source() {
            gltf::buffer::Source::Bin => uri_buffers.push(None),
            gltf::buffer::Source::Uri(uri) => {
                let data = std::fs::read(base_dir.join(uri))
                    .map_err(|e| format!("Failed reading buffer {}: {}", uri, e))?;
                uri_buffers.push(Some(data));
            }
        }
    }
    Ok(uri_buffers)
}

/// Zero-copy direct-slice glTF accessor reader so we NEVER `.collect()` 400K-vertex shared
/// map buffers per primitive (eliminates the 360 GB OOM explosion on massive Source 2 maps!).
pub(super) struct AccView<'a> {
    pub(super) data: &'a [u8],
    pub(super) offset: usize,
    pub(super) stride: usize,
    pub(super) count: usize,
    pub(super) ctype: gltf::accessor::DataType,
    pub(super) normalized: bool,
}

impl<'a> AccView<'a> {
    pub(super) fn from_accessor(acc: gltf::Accessor<'_>, src: &'a LazyAnimSource, elem_comps: usize) -> Option<Self> {
        let view = acc.view()?;
        let data = src.buffer_slice(view.buffer().index())?;
        let comp_sz = match acc.data_type() {
            gltf::accessor::DataType::I8 | gltf::accessor::DataType::U8 => 1,
            gltf::accessor::DataType::I16 | gltf::accessor::DataType::U16 => 2,
            gltf::accessor::DataType::U32 | gltf::accessor::DataType::F32 => 4,
        };
        let stride = view.stride().unwrap_or(comp_sz * elem_comps);
        let offset = view.offset().checked_add(acc.offset())?;
        Some(Self {
            data,
            offset,
            stride,
            count: acc.count(),
            ctype: acc.data_type(),
            normalized: acc.normalized(),
        })
    }

#[inline]
        pub(super) fn f32_at(&self, base: usize) -> f32 {
        match self.data.get(base..base + 4) {
            Some(b) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            None => 0.0,
        }
    }

#[inline]
        pub(super) fn read_vec3(&self, i: usize, default: [f32; 3]) -> [f32; 3] {
        if i >= self.count {
            return default;
        }
        let base = self.offset + i * self.stride;
        if self.ctype == gltf::accessor::DataType::F32 {
            [self.f32_at(base), self.f32_at(base + 4), self.f32_at(base + 8)]
        } else {
            default
        }
    }

#[inline]
        pub(super) fn read_vec2(&self, i: usize) -> [f32; 2] {
        if i >= self.count {
            return [0.0, 0.0];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::F32 => [self.f32_at(base), self.f32_at(base + 4)],
            gltf::accessor::DataType::U16 => {
                let u0 = self.data.get(base..base + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0) as f32;
                let u1 = self.data.get(base + 2..base + 4).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0) as f32;
                if self.normalized { [u0 / 65535.0, u1 / 65535.0] } else { [u0, u1] }
            }
            gltf::accessor::DataType::U8 => {
                let u0 = self.data.get(base).copied().unwrap_or(0) as f32;
                let u1 = self.data.get(base + 1).copied().unwrap_or(0) as f32;
                if self.normalized { [u0 / 255.0, u1 / 255.0] } else { [u0, u1] }
            }
            _ => [0.0, 0.0],
        }
    }

#[inline]
        pub(super) fn read_color4(&self, i: usize, elem_comps: usize) -> [f32; 4] {
        if i >= self.count {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::F32 => [
                self.f32_at(base),
                self.f32_at(base + 4),
                self.f32_at(base + 8),
                if elem_comps >= 4 { self.f32_at(base + 12) } else { 1.0 },
            ],
            gltf::accessor::DataType::U8 => {
                let d = 255.0_f32;
                let g = |off: usize| self.data.get(base + off).copied().unwrap_or(255) as f32 / d;
                [g(0), g(1), g(2), if elem_comps >= 4 { g(3) } else { 1.0 }]
            }
            gltf::accessor::DataType::U16 => {
                let d = 65535.0_f32;
                let g = |off: usize| {
                    self.data
                        .get(base + off..base + off + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as f32 / d)
                        .unwrap_or(1.0)
                };
                [g(0), g(2), g(4), if elem_comps >= 4 { g(6) } else { 1.0 }]
            }
            _ => [1.0, 1.0, 1.0, 1.0],
        }
    }

#[inline]
        pub(super) fn read_joints4(&self, i: usize) -> [f32; 4] {
        if i >= self.count {
            return [0.0; 4];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::U8 => {
                let s = self.data.get(base..base + 4);
                match s {
                    Some(b) => [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32],
                    None => [0.0; 4],
                }
            }
            gltf::accessor::DataType::U16 => {
                let g = |off: usize| {
                    self.data
                        .get(base + off..base + off + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as f32)
                        .unwrap_or(0.0)
                };
                [g(0), g(2), g(4), g(6)]
            }
            _ => [0.0; 4],
        }
    }

#[inline]
        pub(super) fn read_weights4(&self, i: usize) -> [f32; 4] {
        if i >= self.count {
            return [1.0, 0.0, 0.0, 0.0];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::F32 => [
                self.f32_at(base),
                self.f32_at(base + 4),
                self.f32_at(base + 8),
                self.f32_at(base + 12),
            ],
            gltf::accessor::DataType::U8 => {
                let d = if self.normalized { 255.0 } else { 1.0 };
                match self.data.get(base..base + 4) {
                    Some(b) => [b[0] as f32 / d, b[1] as f32 / d, b[2] as f32 / d, b[3] as f32 / d],
                    None => [1.0, 0.0, 0.0, 0.0],
                }
            }
            gltf::accessor::DataType::U16 => {
                let d = if self.normalized { 65535.0 } else { 1.0 };
                let g = |off: usize| {
                    self.data
                        .get(base + off..base + off + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as f32 / d)
                        .unwrap_or(0.0)
                };
                [g(0), g(2), g(4), g(6)]
            }
            _ => [1.0, 0.0, 0.0, 0.0],
        }
    }
}

pub(super) fn load_cpu_scene(path: &Path, max_tex_dim: u32, load_animations: bool) -> Result<CpuScene, String> {
    let gltf_doc = open_gltf_lenient(path)?;
    let uri_buffers = load_uri_buffers(&gltf_doc, path)?;
    let total_uri_bytes: usize = uri_buffers
        .iter()
        .filter_map(|b| b.as_ref().map(|v| v.len()))
        .sum();
    let mut anim_source = LazyAnimSource {
        doc: gltf_doc,
        uri_buffers,
    };

    let base_dir = path.parent().unwrap_or(Path::new("."));
    // Read before the buffers are dropped; only face rules need them.
    let game_morphs = if super::face_keys::face_spec_for(path).is_some() {
        super::face_keys::GameMorphs::read(&anim_source.doc, |i| anim_source.buffer_slice(i))
    } else {
        Default::default()
    };

    // 1. Collect unique albedo, ORM, emissive, normal, and companion lightmap/material-layer texture jobs
    //    (decoded AFTER freeing huge .bin buffers).
    enum TexSrc {
        File(PathBuf),
        Embedded(usize, usize, usize),
    }
    #[derive(Clone, Copy)]
    enum TexCap {
        Albedo,
        Aux,
        Exact(u32),
    }
    let mut seen_imgs = BTreeSet::new();
    let mut raw_tex_jobs: Vec<(usize, TexCap, TexSrc)> = Vec::new();
    let mut tex_name_by_idx: HashMap<usize, Option<String>> = HashMap::new();
    let mut queue_img = |img: gltf::Image<'_>, cap: TexCap| {
        let idx = img.index();
        if !seen_imgs.insert(idx) {
            return;
        }
        let (tex_name, src) = match img.source() {
            gltf::image::Source::Uri { uri, .. } => {
                let nm = Path::new(uri)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(ToString::to_string);
                (nm, TexSrc::File(base_dir.join(uri)))
            }
            gltf::image::Source::View { view, .. } => {
                let nm = img.name().map(ToString::to_string);
                let start = view.offset();
                let end = start + view.length();
                (nm, TexSrc::Embedded(view.buffer().index(), start, end))
            }
        };
        tex_name_by_idx.insert(idx, tex_name);
        raw_tex_jobs.push((idx, cap, src));
    };
    for mat in anim_source.doc.materials() {
        let pbr = mat.pbr_metallic_roughness();
        if let Some(info) = pbr.base_color_texture() {
            queue_img(info.texture().source(), TexCap::Albedo);
        }
        if let Some(info) = pbr.metallic_roughness_texture() {
            queue_img(info.texture().source(), TexCap::Aux);
        } else if let Some(info) = mat.occlusion_texture() {
            queue_img(info.texture().source(), TexCap::Aux);
        }
        if let Some(info) = mat.emissive_texture() {
            queue_img(info.texture().source(), TexCap::Aux);
        }
        if let Some(info) = mat.normal_texture() {
            queue_img(info.texture().source(), TexCap::Aux);
        }
    }

    let mut next_synth_idx = anim_source.doc.images().len().max(seen_imgs.len()) + 128;
    let mut sidecar_cache: HashMap<PathBuf, usize> = HashMap::new();
    let mut queue_sidecar = |p: PathBuf, max_dim: u32| -> Option<usize> {
        if !p.is_file() {
            return None;
        }
        if let Some(&idx) = sidecar_cache.get(&p) {
            return Some(idx);
        }
        let idx = next_synth_idx;
        next_synth_idx += 1;
        sidecar_cache.insert(p.clone(), idx);
        raw_tex_jobs.push((idx, TexCap::Exact(max_dim), TexSrc::File(p)));
        Some(idx)
    };
    // Maps with extracted game lighting use the HDR lightmap instead of these LDR stand-ins.
    let game_lit = game_lighting::lighting_json(path).is_some();
    let albedo_fx_map = if game_lit { albedo_fx::load_all(&anim_source.doc.document) } else { HashMap::new() };
    let bloom_map = if game_lit { albedo_fx::load_bloom(&anim_source.doc.document) } else { HashMap::new() };
    let lightmap_irr_img_idx = if game_lit { None } else { queue_sidecar(base_dir.join("lightmap_irradiance.png"), 2048) };
    let lightmap_sh_img_idx = if game_lit { None } else { queue_sidecar(base_dir.join("lightmap_shadows.png"), 2048) };
    let map_recipes = load_map_material_recipes(path, &mut queue_sidecar);
    let mut game_lighting = if game_lit { game_lighting::load(path) } else { None };
    let game_particles = if game_lit { super::game_particles::load(path) } else { None };
    if let (Some(g), Some(p)) = (game_lighting.as_mut(), game_particles.as_ref()) {
        g.add_lights(p.lights.iter().cloned());
    }
    let parallax_map: HashMap<String, super::game_parallax::ParallaxCpu> =
        map_recipes.iter().filter_map(|(k, r)| r.parallax.clone().map(|p| (k.clone(), p))).collect();
    let layer_cb_map: HashMap<String, [f32; 4]> =
        map_recipes.iter().filter_map(|(k, r)| r.layer_cb.map(|c| (k.clone(), c))).collect();

    // 2. Scene graph nodes + ITERATIVE topological order (safe for 30,000+ node maps).
    let node_count = anim_source.doc.nodes().len();
    let mut node_by_name = HashMap::new();
    let mut nodes: Vec<NodeData> = anim_source
        .doc
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            let name = n.name().unwrap_or("").to_string();
            if !name.is_empty() {
                node_by_name.insert(name.clone(), n.index());
            }
            NodeData {
                name,
                parent: None,
                base_t: Vec3::from(t),
                base_r: safe_quat(r),
                base_s: Vec3::from(s),
            }
        })
        .collect();

    for n in anim_source.doc.nodes() {
        for child in n.children() {
            nodes[child.index()].parent = Some(n.index());
        }
    }

    let mut topo_order = Vec::with_capacity(node_count);
    let mut state = vec![0u8; node_count]; // 0=unvisited, 1=pushed, 2=done
    let mut stack: Vec<(usize, bool)> = Vec::new();
    for i in 0..node_count {
        if state[i] != 0 {
            continue;
        }
        stack.push((i, false));
        while let Some((cur, expanded)) = stack.pop() {
            if expanded {
                if state[cur] != 2 {
                    state[cur] = 2;
                    topo_order.push(cur);
                }
                continue;
            }
            if state[cur] != 0 {
                continue;
            }
            state[cur] = 1;
            stack.push((cur, true));
            if let Some(p) = nodes[cur].parent {
                if state[p] == 0 {
                    stack.push((p, false));
                }
            }
        }
    }

    let static_world_mats = evaluate_nodes_raw(&nodes, &topo_order, None, 0.0, None, None, &[], None);

    // 3. Skins (zero-copy buffer slices).
    let mut skins = Vec::new();
    for skin in anim_source.doc.skins() {
        let reader = skin.reader(|b| anim_source.buffer_slice(b.index()));
        let inv_bind: Vec<Mat4> = reader
            .read_inverse_bind_matrices()
            .map(|iter| iter.map(|m| Mat4::from_cols_array_2d(&m)).collect())
            .unwrap_or_else(|| vec![Mat4::IDENTITY; skin.joints().len()]);
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        skins.push(SkinData { joints, inv_bind });
    }

    // 4. Compact indexed-only mesh extraction + automatic material batching for massive static maps!
    // Count total primitives across nodes so we batch static map geometry (> 256 prims) by material,
    // collapsing e.g. dl_midtown's 30,173 draw calls into ~550 GPU VBOs while preserving per-part
    // granularity on heroes/props!
    let mut total_static_prims = 0usize;
    for node in anim_source.doc.nodes() {
        if node.skin().is_none() {
            if let Some(mesh) = node.mesh() {
                total_static_prims += mesh.primitives().len();
            }
        }
    }
    let batch_static_map = total_static_prims > 256;

    #[derive(Hash, PartialEq, Eq)]
    struct StaticBatchKey {
        img_idx: Option<usize>,
        orm_img_idx: Option<usize>,
        emissive_img_idx: Option<usize>,
        normal_img_idx: Option<usize>,
        world_overlay_img_idx: Option<usize>,
        emissive_overlay_img_idx: Option<usize>,
        alpha_mode: i32,
        is_glass: bool,
        is_npr: bool,
        vcs_q: u8,
        alpha_cutoff_q: u8,
        base_color_q: [u8; 4],
        emissive_q: [u8; 4],
        rough_q: u8,
        metal_q: u8,
    }
    let q8 = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    struct StaticBatch {
        verts: Vec<StaticVertex>,
        indices: Vec<u32>,
        is_glass: bool,
        is_npr: bool,
        vertex_color_strength: f32,
        img_idx: Option<usize>,
        orm_img_idx: Option<usize>,
        emissive_img_idx: Option<usize>,
        normal_img_idx: Option<usize>,
        world_overlay_img_idx: Option<usize>,
        world_overlay_tiling: f32,
        emissive_overlay_img_idx: Option<usize>,
        emissive_overlay_tint: [f32; 3],
        tex_name: Option<String>,
        mat_name: String,
        base_color: [f32; 4],
        emissive_factor: [f32; 3],
        emissive_albedo: f32,
        roughness_factor: f32,
        metallic_factor: f32,
        alpha_mode: i32,
        alpha_cutoff: f32,
    }
    let mut static_batches: HashMap<StaticBatchKey, usize> = HashMap::new();
    let mut batch_list: Vec<StaticBatch> = Vec::new();
    const MAX_VERTS_PER_BATCH: usize = 1_500_000;

    let mut primitives = Vec::new();
    let mut bmin = Vec3::splat(f32::MAX);
    let mut bmax = Vec3::splat(f32::MIN);
    let mut has_bounds = false;

    let mut used_part_ids: HashMap<String, usize> = HashMap::new();
    let mut remap: HashMap<u32, u32> = HashMap::new();

    for node in anim_source.doc.nodes() {
        let Some(mesh) = node.mesh() else {
            continue;
        };
        let node_idx = node.index();
        let node_name = node
            .name()
            .filter(|s| !s.is_empty())
            .or_else(|| mesh.name().filter(|s| !s.is_empty()))
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("mesh_{}", node_idx));
        let skin_idx = node.skin().map(|s| s.index());
        let world_mat = static_world_mats.get(node_idx).copied().unwrap_or(Mat4::IDENTITY);
        let normal_mat = glam::Mat3::from_mat4(world_mat).inverse().transpose();
        let normal_mat_ok = normal_mat.is_finite();

        for (prim_ord, prim) in mesh.primitives().enumerate() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let Some(pos_acc) = prim.get(&gltf::Semantic::Positions) else {
                continue;
            };
            let Some(pos_view) = AccView::from_accessor(pos_acc.clone(), &anim_source, 3) else {
                continue;
            };
            let nrm_view = prim
                .get(&gltf::Semantic::Normals)
                .and_then(|a| AccView::from_accessor(a, &anim_source, 3));
            let uv_view = prim
                .get(&gltf::Semantic::TexCoords(0))
                .and_then(|a| AccView::from_accessor(a, &anim_source, 2));
            let lm_uv_view = find_lightmap_uv_view(&prim, &anim_source, &vmat_shader(&prim.material()));
            let (col_view, col_comps) = match prim.get(&gltf::Semantic::Colors(0)) {
                Some(a) => {
                    let comps = match a.dimensions() {
                        gltf::accessor::Dimensions::Vec3 => 3,
                        gltf::accessor::Dimensions::Vec4 => 4,
                        _ => 4,
                    };
                    (AccView::from_accessor(a, &anim_source, comps), comps)
                }
                None => (None, 4),
            };

            let reader = prim.reader(|b| anim_source.buffer_slice(b.index()));
            let raw_indices: Vec<u32> = reader
                .read_indices()
                .map(|it| it.into_u32().collect())
                .unwrap_or_else(|| (0..pos_view.count as u32).collect());
            if raw_indices.is_empty() {
                continue;
            }

            let mat = prim.material();
            let mat_name = mat
                .name()
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("part_{}", prim_ord));
            // Development aid: SOF_HIDE_MAT=a,b skips materials whose name contains a or b.
            if let Ok(hide) = std::env::var("SOF_HIDE_MAT") {
                let low = mat_name.to_ascii_lowercase();
                if hide.split(',').any(|h| !h.is_empty() && low.contains(h)) {
                    continue;
                }
            }
            let pbr = mat.pbr_metallic_roughness();
            let base_color = pbr.base_color_factor();
            let img_idx = pbr
                .base_color_texture()
                .map(|info| info.texture().source().index());
            let orm_img_idx = pbr
                .metallic_roughness_texture()
                .map(|info| info.texture().source().index())
                .or_else(|| mat.occlusion_texture().map(|info| info.texture().source().index()));
            let emissive_img_idx = mat
                .emissive_texture()
                .map(|info| info.texture().source().index());
            let normal_img_idx = mat
                .normal_texture()
                .map(|info| info.texture().source().index());
            let emissive_factor = mat.emissive_factor();
            let emissive_albedo = super::hideout_env::vmat_self_illum_albedo(&mat);
            let roughness_factor = pbr.roughness_factor();
            let metallic_factor = pbr.metallic_factor();
            let (alpha_mode, alpha_cutoff) = match mat.alpha_mode() {
                gltf::material::AlphaMode::Opaque => (0, 0.5),
                gltf::material::AlphaMode::Mask => (1, mat.alpha_cutoff().unwrap_or(0.5)),
                gltf::material::AlphaMode::Blend => (2, 0.0),
            };
            let tex_name = img_idx.and_then(|i| tex_name_by_idx.get(&i).cloned().flatten());
            let is_blend_or_layer = is_blend_or_layer_material(&mat_name);
            let recipe = map_recipes.get(&mat_name.to_ascii_lowercase());
            let uv2_view = recipe
                .and_then(|r| r.parallax.as_ref())
                .filter(|p| p.params.uses_uv2())
                .and_then(|_| prim.get(&gltf::Semantic::TexCoords(1)))
                .and_then(|a| AccView::from_accessor(a, &anim_source, 2));
            // alpha_mode 3 = additive unlit card; alpha_cutoff carries its brightness scale.
            // Opaque KHR_materials_unlit (Source 2 F_UNLIT, e.g. the hideout's storm clouds):
            // alpha_cutoff = -1 marks it (the cutoff is unused for opaque and blended materials;
            // translucent unlit covers the hideout's ghosts).
            let (alpha_mode, alpha_cutoff) = match recipe {
                Some(r) if r.additive => (3, r.unlit_scale.clamp(0.0, 16.0)),
                _ if (alpha_mode == 0 || alpha_mode == 2) && mat.unlit() => (alpha_mode, -1.0),
                _ => (alpha_mode, alpha_cutoff),
            };
            let img_idx = recipe.and_then(|r| r.layer2_img_idx).or(img_idx);
            // Hero glows and clear glass need the game's blend mode, which glTF cannot express.
            let (mut alpha_mode, mut alpha_cutoff, mut base_color) = (alpha_mode, alpha_cutoff, base_color);
            if skin_idx.is_some() && !batch_static_map {
                match super::hero_blend::of(&mat) {
                    super::hero_blend::HeroBlend::Additive => (alpha_mode, alpha_cutoff) = (3, 1.0),
                    super::hero_blend::HeroBlend::ClearGlass => {
                        alpha_mode = 2;
                        base_color[3] *= super::hero_blend::CLEAR_GLASS_ALPHA;
                    }
                    super::hero_blend::HeroBlend::GooHead => {
                        alpha_mode = 2;
                        base_color[3] *= super::hero_blend::GOO_HEAD_ALPHA;
                    }
                    super::hero_blend::HeroBlend::AsExported => {}
                }
            }
            let is_glass = recipe
                .map(|r| r.is_glass)
                .unwrap_or_else(|| mat_name.to_ascii_lowercase().contains("glass_structure_trans"));
            // Game-lit maps light every surface, F_USE_NPR_LIGHTING props too, with their baked
            // light (as the deadlockrigs map pipeline does); NPR shading is for heroes.
            let is_npr = !game_lit && recipe.map(|r| r.is_npr).unwrap_or(!batch_static_map);
            let vertex_color_strength = recipe.map(|r| r.vertex_color_strength).unwrap_or(1.0);
            let world_overlay_img_idx = recipe.and_then(|r| r.world_overlay_img_idx);
            let world_overlay_tiling = recipe.map(|r| r.world_overlay_tiling).unwrap_or(16.0);
            let emissive_overlay_img_idx = recipe.and_then(|r| r.emissive_overlay_img_idx);
            let emissive_overlay_tint = recipe.map(|r| r.emissive_overlay_tint).unwrap_or([1.0, 0.8, 0.65]);

            remap.clear();
            if skin_idx.is_some() {
                let j_view = prim
                    .get(&gltf::Semantic::Joints(0))
                    .and_then(|a| AccView::from_accessor(a, &anim_source, 4));
                let w_view = prim
                    .get(&gltf::Semantic::Weights(0))
                    .and_then(|a| AccView::from_accessor(a, &anim_source, 4));

                // Maps draw skinned props (NPCs, the hideout's storm clouds placed ~340 m up by
                // their bone) without a skeleton: bake the rest pose into node-local vertices.
                let rest_skin: Option<Vec<Mat4>> = skin_idx.filter(|_| batch_static_map).and_then(|si| {
                    let sk = skins.get(si)?;
                    let to_local = world_mat.inverse();
                    to_local.is_finite().then(|| {
                        sk.joints
                            .iter()
                            .zip(&sk.inv_bind)
                            .map(|(j, ib)| to_local * static_world_mats.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib)
                            .collect()
                    })
                });
                let mut verts: Vec<Vertex> = Vec::with_capacity(raw_indices.len().min(pos_view.count));
                let mut indices: Vec<u32> = Vec::with_capacity(raw_indices.len());
                for old_i in raw_indices {
                    let new_i = if let Some(&mapped) = remap.get(&old_i) {
                        mapped
                    } else {
                        let oi = old_i as usize;
                        let mut p_arr = pos_view.read_vec3(oi, [0.0; 3]);
                        let mut n_arr = nrm_view.as_ref().map(|v| v.read_vec3(oi, [0.0, 1.0, 0.0])).unwrap_or([0.0, 1.0, 0.0]);
                        let uv_arr = uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]);
                        let j_arr = j_view.as_ref().map(|v| v.read_joints4(oi)).unwrap_or([0.0; 4]);
                        let w_arr = w_view.as_ref().map(|v| v.read_weights4(oi)).unwrap_or([1.0, 0.0, 0.0, 0.0]);
                        if let Some(rest) = rest_skin.as_ref() {
                            let mut m = Mat4::ZERO;
                            for k in 0..4 {
                                if w_arr[k] > 0.0 {
                                    if let Some(jm) = rest.get(j_arr[k] as usize) {
                                        m += *jm * w_arr[k];
                                    }
                                }
                            }
                            if m != Mat4::ZERO {
                                p_arr = m.transform_point3(Vec3::from(p_arr)).to_array();
                                n_arr = glam::Mat3::from_mat4(m).mul_vec3(Vec3::from(n_arr)).normalize_or_zero().to_array();
                            }
                        }
                        let p = Vec3::from(p_arr);
                        bmin = bmin.min(p);
                        bmax = bmax.max(p);
                        has_bounds = true;
                        let col_arr = normalize_vertex_color0(
                            col_view.as_ref().map(|v| v.read_color4(oi, col_comps)).unwrap_or([1.0, 1.0, 1.0, 1.0]),
                            is_blend_or_layer,
                        );
                        let ni = verts.len() as u32;
                        verts.push(Vertex {
                            pos: p_arr,
                            normal: n_arr,
                            uv: uv_arr,
                            joints: j_arr,
                            weights: w_arr,
                            color: col_arr,
                        });
                        remap.insert(old_i, ni);
                        ni
                    };
                    indices.push(new_i);
                }

                let base_id = format!("{}::{}", node_name, mat_name);
                let count = used_part_ids.entry(base_id.clone()).or_insert(0);
                let part_id = if *count == 0 {
                    base_id
                } else {
                    format!("{}#{}", base_id, *count)
                };
                *count += 1;

                primitives.push(CpuPrimitive {
                    vertices: CpuVerts::Skinned(verts),
                    indices,
                    node_idx,
                    is_baked_world: false,
                    is_glass,
                    is_npr: !game_lit,
                    vertex_color_strength: 1.0,
                    skin_idx,
                    img_idx,
                    orm_img_idx,
                    emissive_img_idx,
                    normal_img_idx,
                    world_overlay_img_idx: None,
                    world_overlay_tiling: 16.0,
                    emissive_overlay_img_idx: None,
                    emissive_overlay_tint: [1.0, 0.8, 0.65],
                    tex_name,
                    part_id,
                    node_name: node_name.clone(),
                    mat_name,
                    base_color,
                    emissive_factor,
                    emissive_albedo,
                    roughness_factor,
                    metallic_factor,
                    alpha_mode,
                    alpha_cutoff,
                    face_role: FacePrimRole::None,
                    face_morph: Vec::new(),
                    default_hidden: false,
                });
            } else if batch_static_map {
                // Stream compacted static vertices directly into per-material world-baked batch!
                let key = StaticBatchKey {
                    img_idx,
                    orm_img_idx,
                    emissive_img_idx,
                    normal_img_idx,
                    world_overlay_img_idx,
                    emissive_overlay_img_idx,
                    alpha_mode,
                    is_glass,
                    is_npr,
                    vcs_q: q8(vertex_color_strength),
                    alpha_cutoff_q: q8(alpha_cutoff),
                    base_color_q: [
                        q8(base_color[0]),
                        q8(base_color[1]),
                        q8(base_color[2]),
                        q8(base_color[3]),
                    ],
                    emissive_q: [
                        q8(emissive_albedo),
                        q8(emissive_factor[0]),
                        q8(emissive_factor[1]),
                        q8(emissive_factor[2]),
                    ],
                    rough_q: q8(roughness_factor),
                    metal_q: q8(metallic_factor),
                };
                let b_idx = if let Some(&existing) = static_batches.get(&key) {
                    if batch_list[existing].verts.len() + raw_indices.len().min(pos_view.count) > MAX_VERTS_PER_BATCH {
                        let new_idx = batch_list.len();
                        batch_list.push(StaticBatch {
                            verts: Vec::new(),
                            indices: Vec::new(),
                            is_glass,
                            is_npr,
                            vertex_color_strength,
                            img_idx,
                            orm_img_idx,
                            emissive_img_idx,
                            normal_img_idx,
                            world_overlay_img_idx,
                            world_overlay_tiling,
                            emissive_overlay_img_idx,
                            emissive_overlay_tint,
                            tex_name,
                            mat_name,
                            base_color,
                            emissive_factor,
                            emissive_albedo,
                            roughness_factor,
                            metallic_factor,
                            alpha_mode,
                            alpha_cutoff,
                        });
                        static_batches.insert(key, new_idx);
                        new_idx
                    } else {
                        existing
                    }
                } else {
                    let new_idx = batch_list.len();
                    batch_list.push(StaticBatch {
                        verts: Vec::new(),
                        indices: Vec::new(),
                        is_glass,
                        is_npr,
                        vertex_color_strength,
                        img_idx,
                        orm_img_idx,
                        emissive_img_idx,
                        normal_img_idx,
                        world_overlay_img_idx,
                        world_overlay_tiling,
                        emissive_overlay_img_idx,
                        emissive_overlay_tint,
                        tex_name,
                        mat_name,
                        base_color,
                        emissive_factor,
                        emissive_albedo,
                        roughness_factor,
                        metallic_factor,
                        alpha_mode,
                        alpha_cutoff,
                    });
                    static_batches.insert(key, new_idx);
                    new_idx
                };

                let batch = &mut batch_list[b_idx];
                let base_v = batch.verts.len() as u32;
                batch.indices.reserve(raw_indices.len());
                for old_i in raw_indices {
                    let new_i = if let Some(&mapped) = remap.get(&old_i) {
                        mapped
                    } else {
                        let oi = old_i as usize;
                        let p_raw = Vec3::from(pos_view.read_vec3(oi, [0.0; 3]));
                        let p_w = world_mat.transform_point3(p_raw);
                        if p_w.is_finite() {
                            bmin = bmin.min(p_w);
                            bmax = bmax.max(p_w);
                            has_bounds = true;
                        }
                        let n_raw = Vec3::from(nrm_view.as_ref().map(|v| v.read_vec3(oi, [0.0, 1.0, 0.0])).unwrap_or([0.0, 1.0, 0.0]));
                        let n_w = if normal_mat_ok {
                            (normal_mat * n_raw).normalize_or_zero()
                        } else {
                            n_raw
                        };
                        let n_arr = if n_w.length_squared() > 1e-6 { n_w.to_array() } else { [0.0, 1.0, 0.0] };
                        let uv_arr = uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]);
                        let uv1_arr = lm_uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([-1.0, -1.0]);
                        let col_arr = normalize_vertex_color0(
                            col_view.as_ref().map(|v| v.read_color4(oi, col_comps)).unwrap_or([1.0, 1.0, 1.0, 1.0]),
                            is_blend_or_layer,
                        );
                        let ni = base_v + (batch.verts.len() as u32 - base_v);
                        batch.verts.push(StaticVertex {
                            pos: p_w.to_array(),
                            normal: n_arr,
                            uv: uv_arr,
                            color: col_arr,
                            uv1: uv1_arr,
                            uv2: uv2_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]),
                        });
                        remap.insert(old_i, ni);
                        ni
                    };
                    batch.indices.push(new_i);
                }
            } else {
                // Small static mesh (prop/weapon/small map): compact StaticVertex per part
                let mut verts: Vec<StaticVertex> = Vec::with_capacity(raw_indices.len().min(pos_view.count));
                let mut indices: Vec<u32> = Vec::with_capacity(raw_indices.len());
                for old_i in raw_indices {
                    let new_i = if let Some(&mapped) = remap.get(&old_i) {
                        mapped
                    } else {
                        let oi = old_i as usize;
                        let p_arr = pos_view.read_vec3(oi, [0.0; 3]);
                        let p_w = world_mat.transform_point3(Vec3::from(p_arr));
                        if p_w.is_finite() {
                            bmin = bmin.min(p_w);
                            bmax = bmax.max(p_w);
                            has_bounds = true;
                        }
                        let n_arr = nrm_view.as_ref().map(|v| v.read_vec3(oi, [0.0, 1.0, 0.0])).unwrap_or([0.0, 1.0, 0.0]);
                        let uv_arr = uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]);
                        let uv1_arr = lm_uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([-1.0, -1.0]);
                        let col_arr = normalize_vertex_color0(
                            col_view.as_ref().map(|v| v.read_color4(oi, col_comps)).unwrap_or([1.0, 1.0, 1.0, 1.0]),
                            is_blend_or_layer,
                        );
                        let ni = verts.len() as u32;
                        verts.push(StaticVertex {
                            pos: p_arr,
                            normal: n_arr,
                            uv: uv_arr,
                            color: col_arr,
                            uv1: uv1_arr,
                            uv2: uv2_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]),
                        });
                        remap.insert(old_i, ni);
                        ni
                    };
                    indices.push(new_i);
                }

                let base_id = format!("{}::{}", node_name, mat_name);
                let count = used_part_ids.entry(base_id.clone()).or_insert(0);
                let part_id = if *count == 0 {
                    base_id
                } else {
                    format!("{}#{}", base_id, *count)
                };
                *count += 1;

                primitives.push(CpuPrimitive {
                    vertices: CpuVerts::Static(verts),
                    indices,
                    node_idx,
                    is_baked_world: false,
                    is_glass,
                    is_npr,
                    vertex_color_strength,
                    skin_idx: None,
                    img_idx,
                    orm_img_idx,
                    emissive_img_idx,
                    normal_img_idx,
                    world_overlay_img_idx,
                    world_overlay_tiling,
                    emissive_overlay_img_idx,
                    emissive_overlay_tint,
                    tex_name,
                    part_id,
                    node_name: node_name.clone(),
                    mat_name,
                    base_color,
                    emissive_factor,
                    emissive_albedo,
                    roughness_factor,
                    metallic_factor,
                    alpha_mode,
                    alpha_cutoff,
                    face_role: FacePrimRole::None,
                    face_morph: Vec::new(),
                    default_hidden: false,
                });
            }
        }
    }

    // Flush batched static map buckets into `primitives`
    for (bi, b) in batch_list.into_iter().enumerate() {
        if b.indices.is_empty() || b.verts.is_empty() {
            continue;
        }
        let part_id = format!("map_batch_{}::{}", bi, b.mat_name);
        primitives.push(CpuPrimitive {
            vertices: CpuVerts::Static(b.verts),
            indices: b.indices,
            node_idx: 0,
            is_baked_world: true,
            is_glass: b.is_glass,
            is_npr: b.is_npr,
            vertex_color_strength: b.vertex_color_strength,
            skin_idx: None,
            img_idx: b.img_idx,
            orm_img_idx: b.orm_img_idx,
            emissive_img_idx: b.emissive_img_idx,
            normal_img_idx: b.normal_img_idx,
            world_overlay_img_idx: b.world_overlay_img_idx,
            world_overlay_tiling: b.world_overlay_tiling,
            emissive_overlay_img_idx: b.emissive_overlay_img_idx,
            emissive_overlay_tint: b.emissive_overlay_tint,
            tex_name: b.tex_name,
            part_id,
            node_name: "map_world".to_string(),
            mat_name: b.mat_name,
            base_color: b.base_color,
            emissive_factor: b.emissive_factor,
            emissive_albedo: b.emissive_albedo,
            roughness_factor: b.roughness_factor,
            metallic_factor: b.metallic_factor,
            alpha_mode: b.alpha_mode,
            alpha_cutoff: b.alpha_cutoff,
            face_role: FacePrimRole::None,
            face_morph: Vec::new(),
            default_hidden: false,
        });
    }

    // 5. Fast animation metadata pass (skip retaining huge > 200 MB external .bin files for static maps!).
    let mut animations = Vec::new();
    let mut anim_by_name = HashMap::new();
    let allow_anims = load_animations && total_uri_bytes <= 200 * 1024 * 1024;
    if allow_anims {
        for (idx, anim) in anim_source.doc.animations().enumerate() {
            let name = anim
                .name()
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("animation_{}", idx));
            let mut duration = 0.0_f32;
            for sampler in anim.samplers() {
                let acc = sampler.input();
                if let Some(max_val) = acc.max() {
                    if let Some(d) = max_val
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_f64())
                    {
                        duration = duration.max(d as f32);
                        continue;
                    }
                }
                if acc.count() > 0 {
                    if let Some(view) = acc.view() {
                        if let Some(buf) = anim_source.buffer_slice(view.buffer().index()) {
                            let stride = view.stride().unwrap_or(4);
                            let off = view.offset() + acc.offset() + (acc.count() - 1) * stride;
                            if let Some(bytes) = buf.get(off..off + 4) {
                                let last_t = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                                if last_t.is_finite() {
                                    duration = duration.max(last_t);
                                }
                            }
                        }
                    }
                }
            }
            anim_by_name.insert(name.clone(), animations.len());
            animations.push(LoadedAnim {
                name,
                duration,
                gltf_anim_idx: Some(idx),
                sofanim: None,
                channels: None,
                facial_track: None,
            });
        }
    }

    // Release giant external .bin buffers BEFORE decoding hundreds of PNG textures (cuts peak RAM by > 2 GB!).
    let has_embedded_tex = raw_tex_jobs
        .iter()
        .any(|(_, _, src)| matches!(src, TexSrc::Embedded(_, _, _)));
    let keep_anim_source = allow_anims && !anim_by_name.is_empty();
    if !keep_anim_source && !has_embedded_tex {
        anim_source.uri_buffers.clear();
    }

    // 6. Decode textures with a BOUNDED worker pool (max 6 threads — never spawns 1,115 threads!)
    //    and adaptive VRAM resolution cap for huge multi-hundred-texture city maps.
    let tex_count = raw_tex_jobs.len();
    let (albedo_cap, aux_cap) = if tex_count > 300 {
        (max_tex_dim.min(768), max_tex_dim.min(384))
    } else if tex_count > 80 {
        (max_tex_dim.min(768), max_tex_dim.min(512))
    } else {
        (max_tex_dim, max_tex_dim.min(512))
    };

    let decoded_textures: Vec<CpuTexture> = if raw_tex_jobs.is_empty() {
        Vec::new()
    } else {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next_idx = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 6)
            .min(raw_tex_jobs.len());
        let jobs_ref = &raw_tex_jobs;
        let src_ref = &anim_source;
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let next_ref = &next_idx;
                    scope.spawn(move || -> Vec<CpuTexture> {
                        let mut local = Vec::new();
                        loop {
                            let i = next_ref.fetch_add(1, Ordering::Relaxed);
                            if i >= jobs_ref.len() {
                                break;
                            }
                            let (img_idx, cap, ref src) = jobs_ref[i];
                            let cap_dim = match cap {
                                TexCap::Albedo => albedo_cap,
                                TexCap::Aux => aux_cap,
                                TexCap::Exact(d) => d,
                            };
                            let dyn_img = match src {
                                TexSrc::File(p) => image::open(p).ok(),
                                TexSrc::Embedded(bi, start, end) => src_ref
                                    .buffer_slice(*bi)
                                    .and_then(|b| b.get(*start..*end))
                                    .and_then(|slice| image::load_from_memory(slice).ok()),
                            };
                            if let Some(dyn_img) = dyn_img {
                                let im = if dyn_img.width() > cap_dim || dyn_img.height() > cap_dim {
                                    dyn_img.resize(cap_dim, cap_dim, FilterType::Triangle)
                                } else {
                                    dyn_img
                                };
                                let rgba = im.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                local.push(CpuTexture {
                                    img_idx,
                                    w,
                                    h,
                                    rgba: rgba.into_raw(),
                                });
                            }
                        }
                        local
                    })
                })
                .collect();
            let mut all = Vec::with_capacity(raw_tex_jobs.len());
            for h in handles {
                if let Ok(mut v) = h.join() {
                    all.append(&mut v);
                }
            }
            all
        })
    };

    let (bounds_min, bounds_max, bounds_center, bounds_radius) = if has_bounds {
        (
            bmin,
            bmax,
            (bmin + bmax) * 0.5,
            ((bmax - bmin).length() * 0.5).max(0.5),
        )
    } else {
        (
            Vec3::new(-0.5, 0.0, -0.5),
            Vec3::new(0.5, 2.0, 0.5),
            Vec3::new(0.0, 1.0, 0.0),
            1.5,
        )
    };

    // Compute exact bind-pose world & parent rotations for every node so Character-Space
    // sliders, presets, and L/R symmetry work natively on Source 2 skeletons (Haze, Necro, Abrams...).
    let mut rest_world_rot = vec![Quat::IDENTITY; nodes.len()];
    let mut rest_parent_rot = vec![Quat::IDENTITY; nodes.len()];
    for &idx in &topo_order {
        let pq = nodes[idx]
            .parent
            .map(|p| rest_world_rot[p])
            .unwrap_or(Quat::IDENTITY);
        rest_parent_rot[idx] = pq;
        rest_world_rot[idx] = (pq * nodes[idx].base_r).normalize();
    }

    // Detect overlapping alternate bodygroups (e.g. `necro.head_ui_grim`, `chessmaster.chessmaster_hero_picker`)
    // and hide them by default whenever primary non-alt mesh nodes exist in the same model.
    let is_alt_bodygroup_name = |name: &str| -> bool {
        let low = name.to_ascii_lowercase();
        low.ends_with("_hero_picker")
            || low.ends_with("_ui_grim")
            || low.ends_with("_picker")
            || low.ends_with("_lod1")
            || low.ends_with("_lod2")
            || low.contains(".head_ui_")
    };
    // The model's own bodygroups (`<stem>.bodygroups.json`, read from the
    // decompiled vmdl at extraction): meshes only reachable through a later
    // choice start hidden.
    if let Some(visible) = read_bodygroup_visibility(path) {
        for prim in &mut primitives {
            let mesh = prim.node_name.split_once('.').map(|(_, m)| m).unwrap_or(&prim.node_name);
            if visible.get(mesh) == Some(&false) {
                prim.default_hidden = true;
            }
        }
    }
    let has_non_alt_mesh = primitives.iter().any(|p| !is_alt_bodygroup_name(&p.node_name));
    if has_non_alt_mesh {
        for prim in &mut primitives {
            if is_alt_bodygroup_name(&prim.node_name) {
                prim.default_hidden = true;
            }
        }
    }

    // Teeth that only ship on a hidden alternate head (Mina's `mina_teeth` lives on
    // `head_ui`) belong to the face the viewer shows: same skeleton, same space.
    // Bring them back when no visible primitive already carries teeth.
    let is_teeth_mat = |m: &str| {
        let low = m.to_ascii_lowercase();
        low.contains("teeth") || low.contains("tooth")
    };
    if !primitives.iter().any(|p| !p.default_hidden && is_teeth_mat(&p.mat_name)) {
        let mut seen = std::collections::HashSet::new();
        for prim in &mut primitives {
            if prim.default_hidden && is_teeth_mat(&prim.mat_name) && seen.insert(prim.mat_name.clone()) {
                prim.default_hidden = false;
            }
        }
    }

    // Calibrate facial rig anchor, primitive roles, and anatomical 3D landmarks directly
    // from each hero's own head/eye/brow geometry (works on Haze, Necro, Chessmaster, Abrams, etc.).
    let mut face_cal = FaceCalibration::default();
    let face_node = super::face_keys::face_spec_for(path)
        .and_then(|s| s.bone)
        .and_then(|b| node_by_name.get(&b).copied())
        .or_else(|| node_by_name.get("head").copied());
    if let Some(head_node) = face_node {
        let head_origin = static_world_mats[head_node].transform_point3(Vec3::ZERO);
        face_cal.head_origin = head_origin;
        if let Some(skin0) = skins.first() {
            if let Some(jpos) = skin0.joints.iter().position(|&n| n == head_node) {
                face_cal.head_joint_idx = jpos as i32;
            }
        }
        face_cal.has_full_face_bones = node_by_name.contains_key("brow_mid_L")
            || node_by_name.contains_key("lip_corner_L")
            || node_by_name.contains_key("lid_upper_mid_pivot_L");

        // Resolve eye & jaw joint indices in skin 0 so we verify they actually have skinned vertices!
        // (For example, `necro.glb` defines `jaw_0` in the skeleton with 0 weighted vertices.)
        let eye_joint_idxs: Vec<i32> = skins
            .first()
            .map(|s0| {
                ["eye_0_L", "eye_0_R", "eye_L", "eye_R"]
                    .iter()
                    .filter_map(|nm| node_by_name.get(*nm))
                    .filter_map(|&ni| s0.joints.iter().position(|&j| j == ni).map(|p| p as i32))
                    .collect()
            })
            .unwrap_or_default();
        let jaw_joint_idxs: Vec<i32> = skins
            .first()
            .map(|s0| {
                ["jaw", "jaw_0"]
                    .iter()
                    .filter_map(|nm| node_by_name.get(*nm))
                    .filter_map(|&ni| s0.joints.iter().position(|&j| j == ni).map(|p| p as i32))
                    .collect()
            })
            .unwrap_or_default();

        let hj = face_cal.head_joint_idx;
        let mut weighted_eye_verts = 0usize;
        let mut weighted_jaw_verts = 0usize;

        // Pass 0: split head meshes that keep teeth / eyes / lashes in the same
        // mesh as the skin (see `face_pieces`). Split pieces get a locked role.
        let eye_world = |names: [&str; 2]| {
            names
                .iter()
                .find_map(|n| node_by_name.get(*n))
                .map(|&i| static_world_mats[i].transform_point3(Vec3::ZERO) - head_origin)
        };
        let eyes_hint = [eye_world(["eye_0_L", "eye_L"]), eye_world(["eye_0_R", "eye_R"])];
        let locked = super::face_pieces::split_head_primitives(&mut primitives, head_origin, hj, eyes_hint);

        // Pass 1: Classify every primitive's facial role (`Skin`, `Eyeball`, `BrowsLashes`, `None`).
        // Primitives are already compacted to their own referenced vertices!
        let mut eye_rel_pts: Vec<Vec3> = Vec::new();
        let mut brow_rel_pts: Vec<Vec3> = Vec::new();
        let mut skin_rel_pts: Vec<(Vec3, Vec3)> = Vec::new(); // (rel_pos, normal)

        for (pi, prim) in primitives.iter_mut().enumerate() {
            if prim.skin_idx != Some(0) || hj < 0 {
                continue;
            }
            let CpuVerts::Skinned(ref verts) = prim.vertices else {
                continue;
            };
            if verts.is_empty() {
                continue;
            }
            // Count weighted eye/jaw verts on visible primitives
            if !prim.default_hidden {
                for v in verts {
                    for k in 0..4 {
                        if v.weights[k] > 0.08 {
                            let ji = (v.joints[k] + 0.5) as i32;
                            if eye_joint_idxs.contains(&ji) {
                                weighted_eye_verts += 1;
                            }
                            if jaw_joint_idxs.contains(&ji) {
                                weighted_jaw_verts += 1;
                            }
                        }
                    }
                }
            }
            if locked.get(pi).copied().unwrap_or(false) {
                // Role set by the piece split: only collect its landmarks.
                if !prim.default_hidden {
                    for v in verts {
                        let rel = Vec3::from(v.pos) - head_origin;
                        match prim.face_role {
                            FacePrimRole::Eyeball => eye_rel_pts.push(rel),
                            FacePrimRole::BrowsLashes => brow_rel_pts.push(rel),
                            FacePrimRole::Skin => {
                                let hw: f32 = (0..4).filter(|&k| (v.joints[k] + 0.5) as i32 == hj).map(|k| v.weights[k]).sum();
                                if hw >= 0.35 {
                                    skin_rel_pts.push((rel, Vec3::from(v.normal)));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }

            let mat_low = prim.mat_name.to_ascii_lowercase();
            let node_low = prim.node_name.to_ascii_lowercase();
            // Rigid accessories, clothing, glasses, outer gear -> NEVER warp with facial skin!
            let is_rigid_accessory = [
                "glass", "goggle", "visor", "hat", "helmet", "scarf", "backpack", "bag",
                "clock", "weapon", "gun", "smoke", "fx", "earring", "clothes", "upper",
                "lower", "board", "piece", "satchel", "collar", "cape", "glow",
            ]
            .iter()
            .any(|k| mat_low.contains(k) || node_low.contains(k));
            if is_rigid_accessory {
                prim.face_role = FacePrimRole::None;
                continue;
            }

            // Compute bounding box relative to `head_origin` and head-weight ratio.
            let mut min_p = Vec3::splat(f32::MAX);
            let mut max_p = Vec3::splat(f32::MIN);
            let mut head_weighted_cnt = 0usize;
            for v in verts {
                let rel = Vec3::from(v.pos) - head_origin;
                min_p = min_p.min(rel);
                max_p = max_p.max(rel);
                let mut hw = 0.0_f32;
                for k in 0..4 {
                    if (v.joints[k] + 0.5) as i32 == hj {
                        hw += v.weights[k];
                    }
                }
                if hw >= 0.35 {
                    head_weighted_cnt += 1;
                }
            }

            let is_mouth_inner = ["teeth", "tooth", "tongue", "gum", "mouth", "jaw"]
                .iter()
                .any(|k| mat_low.contains(k) || node_low.contains(k));
            if is_mouth_inner && head_weighted_cnt > 0 {
                prim.face_role = FacePrimRole::MouthInner;
            } else if mat_low.contains("eye") && !mat_low.contains("brow") && !super::face_pieces::is_lash_name(&mat_low) {
                prim.face_role = FacePrimRole::Eyeball;
                if !prim.default_hidden {
                    for v in verts {
                        eye_rel_pts.push(Vec3::from(v.pos) - head_origin);
                    }
                }
            } else if mat_low.contains("eyebrow") || mat_low.contains("brow") || super::face_pieces::is_lash_name(&mat_low) {
                prim.face_role = FacePrimRole::BrowsLashes;
                if !prim.default_hidden {
                    for v in verts {
                        brow_rel_pts.push(Vec3::from(v.pos) - head_origin);
                    }
                }
            } else if mat_low.contains("hair") {
                let span_y = max_p.y - min_p.y;
                if min_p.z > 0.04 && span_y < 0.13 && max_p.y < 0.15 && head_weighted_cnt * 2 >= verts.len() {
                    prim.face_role = FacePrimRole::BrowsLashes;
                    if !prim.default_hidden {
                        for v in verts {
                            brow_rel_pts.push(Vec3::from(v.pos) - head_origin);
                        }
                    }
                } else {
                    prim.face_role = FacePrimRole::None;
                }
            } else if (mat_low.contains("head") || mat_low.contains("face") || mat_low.contains("skin"))
                && max_p.z > 0.05
                && head_weighted_cnt > 80
            {
                prim.face_role = FacePrimRole::Skin;
                if !prim.default_hidden {
                    for v in verts {
                        let mut hw = 0.0_f32;
                        for k in 0..4 {
                            if (v.joints[k] + 0.5) as i32 == hj {
                                hw += v.weights[k];
                            }
                        }
                        if hw >= 0.35 {
                            skin_rel_pts.push((Vec3::from(v.pos) - head_origin, Vec3::from(v.normal)));
                        }
                    }
                }
            }
        }

        // Fallback for single-mesh or custom GLBs whose face material doesn't include "head"/"face".
        if skin_rel_pts.is_empty() && hj >= 0 {
            for (pi, prim) in primitives.iter_mut().enumerate() {
                if prim.skin_idx != Some(0)
                    || prim.face_role != FacePrimRole::None
                    || prim.default_hidden
                    || locked.get(pi).copied().unwrap_or(false)
                {
                    continue;
                }
                let CpuVerts::Skinned(ref verts) = prim.vertices else {
                    continue;
                };
                let mat_low = prim.mat_name.to_ascii_lowercase();
                if mat_low.contains("glass") || mat_low.contains("hair") || mat_low.contains("weapon") || mat_low.contains("gun") {
                    continue;
                }
                let mut front_head = 0usize;
                for v in verts {
                    let rel = Vec3::from(v.pos) - head_origin;
                    let mut hw = 0.0_f32;
                    for k in 0..4 {
                        if (v.joints[k] + 0.5) as i32 == hj {
                            hw += v.weights[k];
                        }
                    }
                    if hw >= 0.45 && rel.z > 0.05 && rel.y > -0.12 && rel.y < 0.18 {
                        front_head += 1;
                    }
                }
                if front_head > 120 {
                    prim.face_role = FacePrimRole::Skin;
                    for v in verts {
                        let mut hw = 0.0_f32;
                        for k in 0..4 {
                            if (v.joints[k] + 0.5) as i32 == hj {
                                hw += v.weights[k];
                            }
                        }
                        if hw >= 0.35 {
                            skin_rel_pts.push((Vec3::from(v.pos) - head_origin, Vec3::from(v.normal)));
                        }
                    }
                }
            }
        }

        face_cal.has_eye_bones = weighted_eye_verts >= 16;
        face_cal.has_jaw_bone = weighted_jaw_verts >= 16;
        face_cal.has_eyeball_mesh = !eye_rel_pts.is_empty();

        // Pass 2: Geometric 3D landmark auto-detection from `eye_rel_pts`, `brow_rel_pts`, `skin_rel_pts`.
        let mut have_exact_eyes = false;
        if !eye_rel_pts.is_empty() {
            let mut lmin = Vec3::splat(f32::MAX);
            let mut lmax = Vec3::splat(f32::MIN);
            let mut rmin = Vec3::splat(f32::MAX);
            let mut rmax = Vec3::splat(f32::MIN);
            let mut lcnt = 0usize;
            let mut rcnt = 0usize;
            for &p in &eye_rel_pts {
                if p.x > 0.005 {
                    lmin = lmin.min(p);
                    lmax = lmax.max(p);
                    lcnt += 1;
                } else if p.x < -0.005 {
                    rmin = rmin.min(p);
                    rmax = rmax.max(p);
                    rcnt += 1;
                }
            }
            if lcnt >= 8 && rcnt >= 8 {
                let lc = (lmin + lmax) * 0.5;
                let rc = (rmin + rmax) * 0.5;
                let lext = lmax - lmin;
                let rext = rmax - rmin;
                let rad = ((lext.x.max(lext.y).max(lext.z) + rext.x.max(rext.y).max(rext.z)) * 0.25)
                    .clamp(0.014, 0.036);
                face_cal.eye_l = lc;
                face_cal.eye_r = rc;
                face_cal.eye_radius = rad;
                have_exact_eyes = true;
            }
        }
        if !have_exact_eyes {
            if let Some(&ey_idx) = node_by_name.get("eye_0_L").or_else(|| node_by_name.get("eye_L")) {
                let ep = static_world_mats[ey_idx].transform_point3(Vec3::ZERO) - head_origin;
                if ep.x.abs() > 0.015 && ep.x.abs() < 0.14 {
                    face_cal.eye_l = Vec3::new(ep.x.abs(), ep.y, ep.z);
                    face_cal.eye_r = Vec3::new(-ep.x.abs(), ep.y, ep.z);
                    face_cal.eye_radius = 0.021;
                    have_exact_eyes = true;
                }
            }
        }

        if !skin_rel_pts.is_empty() {
            // Find nose tip (max Z along midline |x| < 0.024)
            let nose_y_lo = if have_exact_eyes { face_cal.eye_y() - 0.068 } else { -0.04 };
            let nose_y_hi = if have_exact_eyes { face_cal.eye_y() - 0.006 } else { 0.075 };
            let mut nose = Vec3::new(0.0, 0.01, 0.15);
            let mut best_nz = -1e9_f32;
            for &(p, _) in &skin_rel_pts {
                if p.x.abs() < 0.024 && p.y >= nose_y_lo && p.y <= nose_y_hi && p.z > best_nz {
                    best_nz = p.z;
                    nose = Vec3::new(0.0, p.y, p.z);
                }
            }
            if best_nz > 0.05 {
                face_cal.nose_pos = nose;
                face_cal.face_scale = (nose.z / 0.165).clamp(0.72, 1.45);
                face_cal.front_z = (nose.z * 0.44).max(0.045);
            }

            // If no eyeball mesh/bones existed (e.g. Haze), anchor eyes relative to nose tip & face width.
            if !have_exact_eyes {
                let sc = face_cal.face_scale;
                let ey = nose.y + 0.047 * sc;
                let ex = 0.043 * sc;
                let ez = (nose.z - 0.032 * sc).max(0.06);
                face_cal.eye_l = Vec3::new(ex, ey, ez);
                face_cal.eye_r = Vec3::new(-ex, ey, ez);
                face_cal.eye_radius = (0.019 * sc).clamp(0.015, 0.030);
            }

            // Detect mouth lip-seam Y below nose tip via opposing upper/lower lip normals + vertex density!
            let sc = face_cal.face_scale;
            let expected_my = nose.y - 0.040 * sc;
            let mut best_my = expected_my;
            let mut best_score = -1.0_f32;
            let mut y = nose.y - 0.060 * sc;
            while y <= nose.y - 0.020 * sc {
                let mut up_n = 0u32;
                let mut dn_n = 0u32;
                let mut cnt = 0u32;
                for &(p, n) in &skin_rel_pts {
                    if (p.y - y).abs() < 0.006 * sc && p.x.abs() < 0.024 * sc && p.z > nose.z - 0.065 * sc {
                        cnt += 1;
                        if n.y > 0.25 {
                            up_n += 1;
                        } else if n.y < -0.25 {
                            dn_n += 1;
                        }
                    }
                }
                if cnt > 0 {
                    let prior = (-((y - expected_my) / (0.020 * sc)).powi(2)).exp();
                    let score = (up_n.min(dn_n) as f32 * 3.0 + cnt as f32 * 0.25) * (0.40 + 0.60 * prior);
                    if score > best_score {
                        best_score = score;
                        best_my = y;
                    }
                }
                y += 0.003 * sc;
            }
            let mut mouth_z = nose.z - 0.014 * sc;
            let mut best_mz = -1e9_f32;
            for &(p, _) in &skin_rel_pts {
                if (p.y - best_my).abs() < 0.012 * sc && p.x.abs() < 0.025 * sc && p.z > best_mz {
                    best_mz = p.z;
                }
            }
            if best_mz > 0.04 {
                mouth_z = best_mz;
            }
            face_cal.mouth_pos = Vec3::new(0.0, best_my, mouth_z);

            // Detect chin bottom on midline below mouth.
            let mut chin_y = best_my - 0.048 * sc;
            let mut min_cy = f32::MAX;
            for &(p, _) in &skin_rel_pts {
                if p.x.abs() < 0.025 * sc
                    && p.y < best_my - 0.015 * sc
                    && p.y > best_my - 0.088 * sc
                    && p.z > mouth_z - 0.058 * sc
                    && p.y < min_cy
                {
                    min_cy = p.y;
                }
            }
            if min_cy < best_my - 0.015 * sc {
                chin_y = min_cy;
            }
            face_cal.chin_y = chin_y;

            // Measure cheek/face half-width near mouth level to set natural mouth half-width.
            let mut face_hw = 0.0_f32;
            for &(p, _) in &skin_rel_pts {
                if (p.y - best_my).abs() < 0.022 * sc && p.z > mouth_z - 0.075 * sc {
                    face_hw = face_hw.max(p.x.abs());
                }
            }
            if face_hw > 0.04 {
                face_cal.mouth_half_w = (face_hw * 0.44).clamp(0.028 * sc, 0.050 * sc);
            } else {
                face_cal.mouth_half_w = 0.034 * sc;
            }
        }

        // Eyebrow Y: from actual brow strip mesh when present (e.g. Necro), else anatomically above eye_y.
        let eye_y = face_cal.eye_y();
        if !brow_rel_pts.is_empty() {
            let mut sum_y = 0.0_f32;
            let mut cnt = 0u32;
            for &p in &brow_rel_pts {
                if p.y > eye_y + face_cal.eye_radius * 0.60 {
                    sum_y += p.y;
                    cnt += 1;
                }
            }
            if cnt >= 6 {
                face_cal.brow_y = sum_y / cnt as f32;
            } else {
                face_cal.brow_y = eye_y + (face_cal.eye_radius * 1.15).max(0.022);
            }
        } else {
            face_cal.brow_y = eye_y + (face_cal.eye_radius * 1.15).max(0.022);
        }
    }

    let (map_lights, map_particles, map_fog) =
        extract_map_lights_and_particles(path, &anim_source.doc, &static_world_mats);

    let skybox_faces = load_skybox_faces(base_dir);
    // Maps without an enabled fog controller still get Source 2's sky-tinted
    // distance haze, so far backdrops (the hideout tower) read against the sky.
    let map_fog = map_fog.or_else(|| skybox_faces.as_deref().map(sky_haze_fog));

    // ARKit shape keys from the hero's own head (deadlockrigs face rules).
    let face_key_names = match (face_node, skins.first()) {
        (Some(head), Some(skin0)) => {
            let names: Vec<String> = nodes.iter().map(|n| n.name.clone()).collect();
            let parents: Vec<Option<usize>> = nodes.iter().map(|n| n.parent).collect();
            super::face_keys::attach_face_morphs(path, &mut primitives, &names, &parents, &skin0.joints, head, &static_world_mats, &game_morphs)
        }
        _ => Vec::new(),
    };

    face_cal.bone_keys = !face_key_names.is_empty() && super::face_keys::uses_bone_keys(path);

    let joints: Vec<usize> = skins.iter().flat_map(|s| s.joints.iter().copied()).collect();
    if let Some(marks) = super::face_marks::for_glb(path) {
        face_cal.set_marks(marks);
    }
    face_cal.has_mouth = super::face_marks::has_mouth(path);
    face_cal.has_eyes = super::face_marks::has_eyes(path);
    if !face_cal.has_mouth {
        for p in &mut primitives {
            p.face_morph.retain(|(k, _)| face_key_names.get(*k as usize).is_some_and(|n| !super::face_marks::is_mouth_key(n)));
        }
    }
    // Paige's teeth for the heads that have a mouth and none of their own.
    let mut decoded_textures = decoded_textures;
    if let Some(head) = face_node.filter(|_| face_cal.has_mouth) {
        let jaw = ["jaw_0", "jaw"].iter().find_map(|n| node_by_name.get(*n)).map(|&n| static_world_mats[n].transform_point3(Vec3::ZERO));
        let head_origin = static_world_mats[head].transform_point3(Vec3::ZERO);
        if let Some((teeth, texture)) = super::donor_teeth::build(path, &primitives, &face_key_names, head_origin, jaw) {
            primitives.push(teeth);
            decoded_textures.push(texture);
        }
    }

    let mut followers = follow::find_followers(&nodes, &node_by_name, &joints, &static_world_mats);
    // How the game holds the weapons, from the first frame of an idle clip.
    let idle = ["primary_stand_idle", "primary_idle", "idle_loadout"]
        .iter()
        .find_map(|hint| animations.iter().find(|a: &&LoadedAnim| a.name.to_ascii_lowercase().contains(hint)))
        .and_then(|a| {
            let (channels, duration) = decode_anim_channels(&anim_source, a.gltf_anim_idx?, a.duration)?;
            Some(LoadedAnim { duration, channels: Some(channels), ..a.clone() })
        });
    let grips = idle.filter(|_| keep_anim_source).map_or_else(Vec::new, |idle| {
        let pose = evaluate_nodes_raw(&nodes, &topo_order, Some(&idle), 0.0, None, None, &[], None);
        follow::find_grips(&nodes, &node_by_name, &joints, &pose)
    });
    // A weapon in a grip is not also carried as a loose prop.
    let held: HashSet<usize> = grips.iter().flat_map(|g| g.nodes.iter().map(|n| n.0)).collect();
    for f in &mut followers {
        f.nodes.retain(|n| !held.contains(n));
    }
    followers.retain(|f| !f.nodes.is_empty());
    Ok(CpuScene {
        face_key_names,
        textures: decoded_textures,
        primitives,
        nodes,
        node_by_name,
        topo_order,
        skins,
        followers,
        grips,
        animations,
        anim_by_name,
        anim_source: if keep_anim_source {
            Some(anim_source)
        } else {
            None
        },
        bounds_min,
        bounds_max,
        bounds_center,
        bounds_radius,
        static_world_mats,
        rest_world_rot,
        rest_parent_rot,
        face_cal,
        map_lights,
        map_particles,
        lightmap_irr_img_idx,
        lightmap_sh_img_idx,
        skybox_faces,
        map_fog,
        game_lighting,
        game_particles,
        npr_mats: super::npr_material::load_npr_materials(path),
        albedo_fx: albedo_fx_map,
        bloom_override: bloom_map,
        parallax: parallax_map,
        layer_cb: layer_cb_map,
    })
}

/// `mesh name -> visible by default` from the sidecar the extractor writes
/// next to a model (`<stem>.bodygroups.json`), when there is one.
fn read_bodygroup_visibility(glb: &Path) -> Option<std::collections::HashMap<String, bool>> {
    let stem = glb.file_stem()?.to_str()?;
    let raw = std::fs::read_to_string(glb.with_file_name(format!("{stem}.bodygroups.json"))).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some(v.get("visible")?.as_object()?.iter().filter_map(|(k, b)| Some((k.clone(), b.as_bool()?))).collect())
}
