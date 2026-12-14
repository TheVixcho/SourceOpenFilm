//! OpenGL GPU resource uploaders: scene textures, 6-face seamless cubemaps, static/skinned
//! mesh VAOs, viewport helper geometry (grid, contact shadow, skybox), and GLSL compilation.

use super::*;

pub(super) fn upload_cpu_scene(gl: &glow::Context, cpu: CpuScene) -> Result<GpuScene, String> {
    let mut image_tex_map: HashMap<usize, glow::NativeTexture> = HashMap::new();
    let mut stub_imgs: HashSet<usize> = HashSet::new();
    let mut textures: Vec<glow::NativeTexture> = Vec::with_capacity(cpu.textures.len() + 1);
    for t in cpu.textures {
        if t.w <= 2 && t.h <= 2 {
            stub_imgs.insert(t.img_idx);
        }
        if let Ok(gl_t) = unsafe { create_rgba_texture(gl, t.w as i32, t.h as i32, &t.rgba) } {
            image_tex_map.insert(t.img_idx, gl_t);
            textures.push(gl_t);
        }
    }

    let game_lighting = cpu.game_lighting.map(|g| unsafe { game_lighting::upload(gl, g) });
    if let Some(g) = &game_lighting {
        textures.extend(g.textures());
    }
    let game_particles = cpu.game_particles.and_then(|p| unsafe { game_particles::upload(gl, p) });
    if let Some(p) = &game_particles {
        textures.extend(p.textures());
    }
    let lightmap_irr_tex = game_lighting
        .as_ref()
        .and_then(|g| g.dc_tex)
        .or_else(|| cpu.lightmap_irr_img_idx.and_then(|i| image_tex_map.get(&i).copied()));
    let lightmap_sh_tex = game_lighting
        .as_ref()
        .and_then(|g| g.shadows_tex)
        .or_else(|| cpu.lightmap_sh_img_idx.and_then(|i| image_tex_map.get(&i).copied()));
    let skybox_tex = cpu
        .skybox_faces
        .as_deref()
        .and_then(|faces| unsafe { create_cubemap_texture(gl, faces).ok() });
    if let Some(st) = skybox_tex {
        textures.push(st);
    }

    let npr_mats = cpu.npr_mats;
    let albedo_fx_mats = cpu.albedo_fx;
    let bloom_mats = cpu.bloom_override;
    let parallax_mats = cpu.parallax;
    let layer_cb_mats = cpu.layer_cb;
    let parallax_ok = unsafe { game_parallax::supported(gl) };
    let mut primitives = Vec::with_capacity(cpu.primitives.len());
    for p in cpu.primitives {
        let albedo_fx = albedo_fx_mats.get(&p.mat_name.to_ascii_lowercase()).copied();
        let layer_cb = layer_cb_mats.get(&p.mat_name.to_ascii_lowercase()).copied().unwrap_or([1.0, 0.0, 1.0, 0.0]);
        let bloom_override = bloom_mats.get(&p.mat_name.to_ascii_lowercase()).copied().unwrap_or(0.0);
        let parallax = parallax_mats
            .get(&p.mat_name.to_ascii_lowercase())
            .filter(|_| parallax_ok && p.emissive_overlay_img_idx.is_some())
            .map(|c| game_parallax::ParallaxGpu {
                layer3: c.layer3_img.and_then(|i| image_tex_map.get(&i).copied()),
                mask: c.mask_img.and_then(|i| image_tex_map.get(&i).copied()),
                params: c.params,
            });
        let npr = if npr_mats.is_empty() {
            None
        } else {
            npr_mats.get(&p.mat_name.to_ascii_lowercase()).copied()
        };
        let tex = p.img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let orm_tex = p.orm_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let emissive_tex = p.emissive_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let normal_tex = p.normal_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let world_overlay_tex = p.world_overlay_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let emissive_overlay_tex = p.emissive_overlay_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let is_flat_stub = p.img_idx.is_none_or(|i| stub_imgs.contains(&i));
        let (morph_tex, morph_slots, morph_width, morph_rows) = unsafe { upload_morphs(gl, &p.face_morph) };
        if let Ok((vao, vbo, ebo)) = unsafe { upload_primitive(gl, &p.vertices, &p.indices) } {
            primitives.push(GpuPrimitive {
                vao,
                vbo,
                ebo,
                index_count: p.indices.len() as i32,
                node_idx: p.node_idx,
                is_baked_world: p.is_baked_world,
                is_flat_stub,
                is_glass: p.is_glass,
                is_npr: p.is_npr,
                vertex_color_strength: p.vertex_color_strength,
                skin_idx: p.skin_idx,
                tex,
                orm_tex,
                emissive_tex,
                normal_tex,
                world_overlay_tex,
                world_overlay_tiling: p.world_overlay_tiling,
                emissive_overlay_tex,
                emissive_overlay_tint: p.emissive_overlay_tint,
                tex_name: p.tex_name,
                part_id: p.part_id,
                node_name: p.node_name,
                mat_name: p.mat_name,
                base_color: p.base_color,
                emissive_factor: p.emissive_factor,
                emissive_albedo: p.emissive_albedo,
                roughness_factor: p.roughness_factor,
                metallic_factor: p.metallic_factor,
                alpha_mode: p.alpha_mode,
                alpha_cutoff: p.alpha_cutoff,
                face_role: p.face_role,
                default_hidden: p.default_hidden,
                npr,
                albedo_fx,
                bloom_override,
                parallax,
                layer_cb,
                morph_tex,
                morph_slots,
                morph_width,
                morph_rows,
            });
        }
    }

    Ok(GpuScene {
        primitives,
        textures,
        nodes: cpu.nodes,
        ik_limbs: ik::find_limbs(&cpu.node_by_name),
        followers: cpu.followers,
        grips: cpu.grips,
        face_key_names: cpu.face_key_names,
        node_by_name: cpu.node_by_name,
        topo_order: cpu.topo_order,
        skins: cpu.skins,
        animations: cpu.animations,
        anim_by_name: cpu.anim_by_name,
        anim_source: cpu.anim_source,
        bounds_min: cpu.bounds_min,
        bounds_max: cpu.bounds_max,
        bounds_center: cpu.bounds_center,
        bounds_radius: cpu.bounds_radius,
        static_world_mats: cpu.static_world_mats,
        rest_world_rot: cpu.rest_world_rot,
        rest_parent_rot: cpu.rest_parent_rot,
        face_cal: cpu.face_cal,
        map_lights: cpu.map_lights,
        map_particles: cpu.map_particles,
        lightmap_irr_tex,
        lightmap_sh_tex,
        skybox_tex,
        map_fog: cpu.map_fog,
        game_lighting,
        game_particles,
    })
}

/// Upload a primitive's ARKit morph deltas as an RGBA32F texture: slot k,
/// vertex v at (v % width, k * rows + v / width). Returns (texture, slot key
/// indices, width, rows); no texture when the primitive has no morphs.
pub(super) unsafe fn upload_morphs(
    gl: &glow::Context,
    morph: &[(u16, Vec<[f32; 3]>)],
) -> (Option<glow::NativeTexture>, Vec<u16>, i32, i32) {
    let Some(first) = morph.first() else {
        return (None, Vec::new(), 0, 0);
    };
    let nv = first.1.len().max(1);
    let width = nv.min(4096);
    let rows = nv.div_ceil(width);
    let mut data = vec![0.0_f32; width * rows * morph.len() * 4];
    for (k, (_, deltas)) in morph.iter().enumerate() {
        for (v, d) in deltas.iter().enumerate() {
            let o = ((k * rows + v / width) * width + v % width) * 4;
            data[o..o + 3].copy_from_slice(d);
        }
    }
    let Ok(tex) = gl.create_texture() else {
        return (None, Vec::new(), 0, 0);
    };
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA32F as i32,
        width as i32,
        (rows * morph.len()) as i32,
        0,
        glow::RGBA,
        glow::FLOAT,
        Some(std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 4)),
    );
    for (p, v) in [
        (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
        (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
    }
    gl.bind_texture(glow::TEXTURE_2D, None);
    (Some(tex), morph.iter().map(|(k, _)| *k).collect(), width as i32, rows as i32)
}

pub(super) unsafe fn upload_primitive(
    gl: &glow::Context,
    vertices: &CpuVerts,
    indices: &[u32],
) -> Result<(glow::NativeVertexArray, glow::NativeBuffer, glow::NativeBuffer), String> {
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    let ebo = gl.create_buffer().map_err(|e| e.to_string())?;

    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    match vertices {
        CpuVerts::Skinned(verts) => {
            let v_bytes = std::slice::from_raw_parts(
                verts.as_ptr() as *const u8,
                std::mem::size_of_val(verts.as_slice()),
            );
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, v_bytes, glow::STATIC_DRAW);
            let stride = std::mem::size_of::<Vertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 24);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 4, glow::FLOAT, false, stride, 32);
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, 48);
            gl.enable_vertex_attrib_array(5);
            gl.vertex_attrib_pointer_f32(5, 4, glow::FLOAT, false, stride, 64);
            gl.vertex_attrib_2_f32(6, -1.0, -1.0);
        }
        CpuVerts::Static(verts) => {
            let v_bytes = std::slice::from_raw_parts(
                verts.as_ptr() as *const u8,
                std::mem::size_of_val(verts.as_slice()),
            );
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, v_bytes, glow::STATIC_DRAW);
            let stride = std::mem::size_of::<StaticVertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 24);
            // Locations 3 & 4 stay disabled (unused when u_is_skinned == 0)
            gl.vertex_attrib_4_f32(3, 0.0, 0.0, 0.0, 0.0);
            gl.vertex_attrib_4_f32(4, 1.0, 0.0, 0.0, 0.0);
            gl.enable_vertex_attrib_array(5);
            gl.vertex_attrib_pointer_f32(5, 4, glow::FLOAT, false, stride, 32);
            gl.enable_vertex_attrib_array(6);
            gl.vertex_attrib_pointer_f32(6, 2, glow::FLOAT, false, stride, 48);
            gl.enable_vertex_attrib_array(7);
            gl.vertex_attrib_pointer_f32(7, 2, glow::FLOAT, false, stride, 56);
        }
    }

    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
    let i_bytes = std::slice::from_raw_parts(
        indices.as_ptr() as *const u8,
        std::mem::size_of_val(indices),
    );
    gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, i_bytes, glow::STATIC_DRAW);

    gl.bind_vertex_array(None);
    Ok((vao, vbo, ebo))
}

pub(super) unsafe fn create_rgba_texture(
    gl: &glow::Context,
    w: i32,
    h: i32,
    rgba: &[u8],
) -> Result<glow::NativeTexture, String> {
    let tex = gl.create_texture().map_err(|e| e.to_string())?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA8 as i32,
        w,
        h,
        0,
        glow::RGBA,
        glow::UNSIGNED_BYTE,
        Some(rgba),
    );
    gl.generate_mipmap(glow::TEXTURE_2D);
    Ok(tex)
}

pub(super) unsafe fn create_cubemap_texture(
    gl: &glow::Context,
    faces: &[CpuTexture; 6],
) -> Result<glow::NativeTexture, String> {
    let tex = gl.create_texture().map_err(|e| e.to_string())?;
    gl.enable(glow::TEXTURE_CUBE_MAP_SEAMLESS);
    gl.bind_texture(glow::TEXTURE_CUBE_MAP, Some(tex));
    let targets = [
        glow::TEXTURE_CUBE_MAP_POSITIVE_X,
        glow::TEXTURE_CUBE_MAP_NEGATIVE_X,
        glow::TEXTURE_CUBE_MAP_POSITIVE_Y,
        glow::TEXTURE_CUBE_MAP_NEGATIVE_Y,
        glow::TEXTURE_CUBE_MAP_POSITIVE_Z,
        glow::TEXTURE_CUBE_MAP_NEGATIVE_Z,
    ];
    for (i, target) in targets.iter().enumerate() {
        let f = &faces[i];
        gl.tex_image_2d(
            *target,
            0,
            glow::RGBA8 as i32,
            f.w as i32,
            f.h as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            Some(&f.rgba),
        );
    }
    // Mips: the game's cubemap fog samples blurrier sky levels for nearer fog.
    gl.generate_mipmap(glow::TEXTURE_CUBE_MAP);
    gl.tex_parameter_i32(glow::TEXTURE_CUBE_MAP, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_CUBE_MAP, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_CUBE_MAP, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_CUBE_MAP, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_CUBE_MAP, glow::TEXTURE_WRAP_R, glow::CLAMP_TO_EDGE as i32);
    gl.bind_texture(glow::TEXTURE_CUBE_MAP, None);
    Ok(tex)
}

pub(super) unsafe fn create_skybox_vao(gl: &glow::Context) -> Result<glow::NativeVertexArray, String> {
    #[rustfmt::skip]
    let verts: [f32; 108] = [
        -1.0,  1.0, -1.0,  -1.0, -1.0, -1.0,   1.0, -1.0, -1.0,
         1.0, -1.0, -1.0,   1.0,  1.0, -1.0,  -1.0,  1.0, -1.0,
        -1.0, -1.0,  1.0,  -1.0, -1.0, -1.0,  -1.0,  1.0, -1.0,
        -1.0,  1.0, -1.0,  -1.0,  1.0,  1.0,  -1.0, -1.0,  1.0,
         1.0, -1.0, -1.0,   1.0, -1.0,  1.0,   1.0,  1.0,  1.0,
         1.0,  1.0,  1.0,   1.0,  1.0, -1.0,   1.0, -1.0, -1.0,
        -1.0, -1.0,  1.0,  -1.0,  1.0,  1.0,   1.0,  1.0,  1.0,
         1.0,  1.0,  1.0,   1.0, -1.0,  1.0,  -1.0, -1.0,  1.0,
        -1.0,  1.0, -1.0,   1.0,  1.0, -1.0,   1.0,  1.0,  1.0,
         1.0,  1.0,  1.0,  -1.0,  1.0,  1.0,  -1.0,  1.0, -1.0,
        -1.0, -1.0, -1.0,  -1.0, -1.0,  1.0,   1.0, -1.0, -1.0,
         1.0, -1.0, -1.0,  -1.0, -1.0,  1.0,   1.0, -1.0,  1.0,
    ];
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let bytes = std::slice::from_raw_parts(verts.as_ptr() as *const u8, std::mem::size_of_val(&verts));
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
    gl.bind_vertex_array(None);
    Ok(vao)
}

pub(super) unsafe fn create_grid_vao(gl: &glow::Context) -> Result<(glow::NativeVertexArray, i32), String> {
    let mut pts: Vec<[f32; 3]> = Vec::new();
    let half = 6;
    for i in -half..=half {
        let f = i as f32 * 0.5;
        let extent = half as f32 * 0.5;
        pts.push([f, 0.0, -extent]);
        pts.push([f, 0.0, extent]);
        pts.push([-extent, 0.0, f]);
        pts.push([extent, 0.0, f]);
    }
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let bytes = std::slice::from_raw_parts(pts.as_ptr() as *const u8, pts.len() * 12);
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
    gl.bind_vertex_array(None);
    Ok((vao, pts.len() as i32))
}

pub(super) unsafe fn create_shadow_disc_vao(gl: &glow::Context) -> Result<(glow::NativeVertexArray, i32), String> {
    let mut pts: Vec<[f32; 3]> = Vec::new();
    pts.push([0.0, 0.002, 0.0]);
    let segs = 32;
    for i in 0..=segs {
        let ang = (i as f32 / segs as f32) * std::f32::consts::TAU;
        pts.push([ang.cos() * 0.85, 0.002, ang.sin() * 0.85]);
    }
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let bytes = std::slice::from_raw_parts(pts.as_ptr() as *const u8, pts.len() * 12);
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
    gl.bind_vertex_array(None);
    Ok((vao, pts.len() as i32))
}

pub(super) unsafe fn compile_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> Result<glow::NativeProgram, String> {
    let vs = gl.create_shader(glow::VERTEX_SHADER).map_err(|e| e.to_string())?;
    gl.shader_source(vs, vs_src);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        return Err(format!("VS compile error: {}", gl.get_shader_info_log(vs)));
    }
    let fs = gl.create_shader(glow::FRAGMENT_SHADER).map_err(|e| e.to_string())?;
    gl.shader_source(fs, fs_src);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        return Err(format!("FS compile error: {}", gl.get_shader_info_log(fs)));
    }
    let prog = gl.create_program().map_err(|e| e.to_string())?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(prog) {
        return Err(format!("Program link error: {}", gl.get_program_info_log(prog)));
    }
    Ok(prog)
}
