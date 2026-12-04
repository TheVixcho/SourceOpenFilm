//! The map's own particle effects (candle flames, the fireplace, the city's street lights), as the game draws
//! them: baked by `scripts/extract/map_particles.py` (Divined's Deadlock Bridge simulator, via deadlockrigs) into
//! seamless loops of quads, each vertex carrying its spritecard texture coordinates and lit colour. Here the
//! cards are turned to face the camera (the spritecard vertex shader's base axes, roll and yaw; ropes pushed
//! sideways across their direction) and shaded by deadlock_particle's layer mix, overbright factor and blend
//! mode, then fogged and tonemapped by the game chain like every other surface.
//!
//! Also the game's sprite size bounds (clamp and fade by size on screen), soft particle feathering against a
//! copy of the scene depth, alpha blended cards sorted back to front each frame, and colour lookup layers (1D
//! ramps by luminance). Left out: projected renderers and UV distortion layers (model and light renderers are
//! drawn elsewhere).

use super::glow::{self, HasContext};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Texture units of the two layers (after the game lighting's 13-20).
const LAYER_UNITS: [u32; 2] = [24, 25];
/// The scene depth copy soft particles read.
const DEPTH_UNIT: u32 = 26;
/// A material's colour lookup ramp.
const LOOKUP_UNIT: u32 = 27;
/// Floats per baked vertex (map_particles.py VERTEX_FLOATS) and per drawn vertex.
const BAKED_FLOATS: usize = 26;
const DRAWN_FLOATS: usize = 16;
/// Draw "facing" values: spritecard orientations 0-3, then ropes facing the camera or their stored normal.
const RIBBON_CAMERA: u32 = 4;

#[derive(Deserialize)]
struct ParticlesJson {
    rate: f32,
    vertex_floats: usize,
    bin: String,
    materials: Vec<MaterialJson>,
    effects: Vec<EffectJson>,
    /// The effects' light renderers as omni lights (map_lighting.py's units).
    #[serde(default)]
    lights: Vec<super::game_lighting::GameLight>,
}

#[derive(Deserialize, Clone)]
struct LayerJson {
    tex: Option<String>,
    #[serde(default)]
    clamp: bool,
    channels: i32,
    blend_mode: i32,
    blend: f32,
    /// A 1D colour lookup by the luminance of the layers below (no coordinates of its own).
    #[serde(default)]
    lookup: bool,
}

#[derive(Deserialize, Clone)]
struct MaterialJson {
    blend: i32,
    overbright: f32,
    desaturation: f32,
    alpha_remap: Option<[f32; 2]>,
    blend_frames: bool,
    max_luminance_blend: bool,
    opaque: bool,
    layers: Vec<LayerJson>,
    /// Soft particles: fade over this distance (metres) in front of the surface behind.
    #[serde(default)]
    feather: Option<[f32; 2]>,
    /// Sprite radius per unit of view depth: min, start fade, end fade, max.
    #[serde(default)]
    size_bounds: Option<[f32; 4]>,
}

#[derive(Deserialize)]
struct EffectJson {
    steps: usize,
    /// [step, material, facing, first quad, quads]
    draws: Vec<[u32; 5]>,
}

struct Draw {
    material: usize,
    facing: u32,
    first: usize,
    quads: usize,
}

struct Effect {
    /// Draws by loop step.
    steps: Vec<Vec<Draw>>,
}

pub(super) struct ParticlesCpu {
    rate: f32,
    verts: Vec<f32>,
    materials: Vec<MaterialJson>,
    effects: Vec<Effect>,
    /// Decoded layer textures by path (relative to the map folder).
    images: HashMap<String, image::RgbaImage>,
    /// Lights the effects cast, for the map's runtime lights.
    pub(super) lights: Vec<super::game_lighting::GameLight>,
}

pub(super) struct ParticlesGpu {
    rate: f32,
    verts: Vec<f32>,
    materials: Vec<MaterialJson>,
    effects: Vec<Effect>,
    textures: HashMap<String, (glow::NativeTexture, bool)>,
    vao: glow::NativeVertexArray,
    vbo: glow::NativeBuffer,
    ebo: glow::NativeBuffer,
    ebo_quads: usize,
    scratch: Vec<f32>,
    /// Scene depth copy for soft particles: framebuffer, texture, size.
    soft: Option<(glow::NativeFramebuffer, glow::NativeTexture, (i32, i32))>,
}

/// What soft particles need from the pass drawing them.
pub(super) struct SceneDepth {
    pub fbo: glow::NativeFramebuffer,
    pub size: (i32, i32),
    pub near_far: (f32, f32),
}

impl ParticlesGpu {
    pub(super) fn textures(&self) -> impl Iterator<Item = glow::NativeTexture> + '_ {
        self.textures.values().map(|(t, _)| *t)
    }
}

fn json_path(glb: &Path) -> Option<PathBuf> {
    let stem = glb.file_stem()?.to_str()?;
    let p = glb.parent()?.join(format!("{stem}.map_particles.json"));
    p.is_file().then_some(p)
}

/// Load a map's baked particles, if it has them (`SOF_NO_MAP_PARTICLES` skips them).
pub(super) fn load(glb: &Path) -> Option<ParticlesCpu> {
    if std::env::var_os("SOF_NO_MAP_PARTICLES").is_some() {
        return None;
    }
    let path = json_path(glb)?;
    let dir = path.parent()?;
    let j: ParticlesJson = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    if j.vertex_floats != BAKED_FLOATS {
        eprintln!("[map particles] {}: vertex layout {} != {BAKED_FLOATS}", path.display(), j.vertex_floats);
        return None;
    }
    let bytes = std::fs::read(dir.join(&j.bin)).ok()?;
    let verts: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let quad_floats = BAKED_FLOATS * 4;
    let total_quads = verts.len() / quad_floats;
    let mut images = HashMap::new();
    for m in &j.materials {
        for l in &m.layers {
            let Some(tex) = &l.tex else { continue };
            if images.contains_key(tex) {
                continue;
            }
            match image::open(dir.join("particles").join(tex)) {
                Ok(img) => {
                    images.insert(tex.clone(), img.to_rgba8());
                }
                Err(e) => eprintln!("[map particles] {tex}: {e}"),
            }
        }
    }
    let effects = j
        .effects
        .into_iter()
        .map(|e| {
            let mut steps: Vec<Vec<Draw>> = (0..e.steps.max(1)).map(|_| Vec::new()).collect();
            for [step, material, facing, first, quads] in e.draws {
                let (first, quads) = (first as usize, quads as usize);
                if (step as usize) < steps.len() && first + quads <= total_quads && (material as usize) < j.materials.len() {
                    steps[step as usize].push(Draw { material: material as usize, facing, first, quads });
                }
            }
            Effect { steps }
        })
        .collect::<Vec<_>>();
    eprintln!(
        "[map particles] {}: {} effects, {} materials, {} quads, {} textures",
        path.display(),
        effects.len(),
        j.materials.len(),
        total_quads,
        images.len()
    );
    Some(ParticlesCpu { rate: j.rate.max(1.0), verts, materials: j.materials, effects, images, lights: j.lights })
}

pub(super) unsafe fn upload(gl: &glow::Context, cpu: ParticlesCpu) -> Option<ParticlesGpu> {
    if gl.get_parameter_i32(glow::MAX_TEXTURE_IMAGE_UNITS) <= LOOKUP_UNIT as i32 {
        return None;
    }
    let mut textures = HashMap::new();
    let clamp_of: HashMap<&str, bool> =
        cpu.materials.iter().flat_map(|m| m.layers.iter()).filter_map(|l| Some((l.tex.as_deref()?, l.clamp))).collect();
    for (path, img) in &cpu.images {
        let tex = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, glow::SRGB8_ALPHA8 as i32, img.width() as i32, img.height() as i32, 0, glow::RGBA,
            glow::UNSIGNED_BYTE, Some(img.as_raw()),
        );
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.generate_mipmap(glow::TEXTURE_2D);
        let clamp = clamp_of.get(path.as_str()).copied().unwrap_or(false);
        let wrap = if clamp { glow::CLAMP_TO_EDGE } else { glow::REPEAT };
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, wrap),
            (glow::TEXTURE_WRAP_T, wrap),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        textures.insert(path.clone(), (tex, clamp));
    }
    gl.bind_texture(glow::TEXTURE_2D, None);

    let vao = gl.create_vertex_array().ok()?;
    let vbo = gl.create_buffer().ok()?;
    let ebo = gl.create_buffer().ok()?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let stride = (DRAWN_FLOATS * 4) as i32;
    for (loc, size, offset) in [(0u32, 3i32, 0i32), (1, 4, 3), (2, 4, 7), (3, 4, 11), (4, 1, 15)] {
        gl.enable_vertex_attrib_array(loc);
        gl.vertex_attrib_pointer_f32(loc, size, glow::FLOAT, false, stride, offset * 4);
    }
    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
    gl.bind_vertex_array(None);
    Some(ParticlesGpu {
        rate: cpu.rate,
        verts: cpu.verts,
        materials: cpu.materials,
        effects: cpu.effects,
        textures,
        vao,
        vbo,
        ebo,
        ebo_quads: 0,
        scratch: Vec::new(),
        soft: None,
    })
}

fn v3(s: &[f32], i: usize) -> Vec3 {
    Vec3::new(s[i], s[i + 1], s[i + 2])
}

/// The camera in world space: position and its right, up and forward axes.
pub(super) struct Camera {
    pub pos: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

/// One baked vertex placed in the world: the spritecard's corner, or the rope's side.
/// The game's sprite size bounds for one quad: (scale for its corners, alpha factor). `radius` is the card's
/// world half size, `depth` its distance along the view.
fn size_clamp(bounds: &[f32; 4], radius: f32, depth: f32) -> (f32, f32) {
    if radius <= 1e-6 || depth <= 1e-4 {
        return (1.0, 1.0);
    }
    let s = radius / depth;
    let [min, start, end, max] = *bounds;
    let fade = if end > start { 1.0 - ((s - start) / (end - start)).clamp(0.0, 1.0) } else { 1.0 };
    (s.clamp(min, max.max(min)) / s, fade)
}

/// Copy the scene's depth (everything drawn so far) for soft particles to read while the
/// pass keeps depth testing against the original.
unsafe fn copy_scene_depth(gl: &glow::Context, p: &mut ParticlesGpu, sd: &SceneDepth) {
    let (w, h) = sd.size;
    if p.soft.is_some_and(|(_, _, size)| size != sd.size) {
        if let Some((fbo, tex, _)) = p.soft.take() {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(tex);
        }
    }
    if p.soft.is_none() {
        let (Ok(fbo), Ok(tex)) = (gl.create_framebuffer(), gl.create_texture()) else { return };
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, glow::DEPTH_COMPONENT24 as i32, w, h, 0, glow::DEPTH_COMPONENT, glow::UNSIGNED_INT, None,
        );
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
            (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_COMPARE_MODE, glow::NONE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::TEXTURE_2D, Some(tex), 0);
        gl.draw_buffer(glow::NONE);
        gl.read_buffer(glow::NONE);
        p.soft = Some((fbo, tex, sd.size));
    }
    let Some((copy, _, _)) = p.soft else { return };
    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(sd.fbo));
    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(copy));
    gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::DEPTH_BUFFER_BIT, glow::NEAREST);
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sd.fbo));
}

fn place(b: &[f32], facing: u32, env: &Mat4, rot: Quat, scl: f32, cam: &Camera) -> Vec3 {
    let center = env.transform_point3(v3(b, 0));
    if facing >= RIBBON_CAMERA {
        let axis = rot * v3(b, 3);
        let toward = if facing == RIBBON_CAMERA { cam.pos - center } else { rot * v3(b, 6) };
        let side = axis.cross(toward).normalize_or_zero();
        return center + side * (b[9] * scl);
    }
    let world_up = rot * Vec3::Y;
    let (right, up) = match facing {
        0 => (cam.right, cam.up),
        1 => (world_up.cross(cam.forward).normalize_or_zero(), world_up),
        2 => (rot * v3(b, 3), rot * v3(b, 6)),
        _ => {
            let r = rot * v3(b, 3);
            (r, r.cross(cam.forward).normalize_or_zero())
        }
    };
    let normal = right.cross(up).normalize_or_zero();
    let roll = Quat::from_axis_angle(normal, b[11]);
    let (mut right, up) = (roll * right, roll * up);
    if b[12] != 0.0 {
        right = Quat::from_axis_angle(up.normalize_or_zero(), b[12]) * right;
    }
    center + right * (b[9] * scl) + up * (b[10] * scl)
}

unsafe fn bind_material(
    gl: &glow::Context,
    program: glow::NativeProgram,
    p: &ParticlesGpu,
    m: &MaterialJson,
    white: glow::NativeTexture,
    feathering: bool,
) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let mut chan = [1i32; 2];
    let mut mode = [0i32; 2];
    let mut amount = [1.0f32; 2];
    let mut textured = 0usize;
    // (textured layers before it, channels, blend mode, blend amount)
    let mut lookup: (i32, i32, i32, f32) = (-1, 0, 0, 1.0);
    for l in &m.layers {
        let tex = l.tex.as_ref().and_then(|t| p.textures.get(t)).map(|(t, _)| *t).unwrap_or(white);
        if l.lookup {
            lookup = (textured as i32, l.channels, l.blend_mode, l.blend);
            gl.active_texture(glow::TEXTURE0 + LOOKUP_UNIT);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            continue;
        }
        if textured >= 2 {
            continue;
        }
        chan[textured] = l.channels;
        mode[textured] = l.blend_mode;
        amount[textured] = l.blend;
        gl.active_texture(glow::TEXTURE0 + LAYER_UNITS[textured]);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        textured += 1;
    }
    gl.active_texture(glow::TEXTURE0);
    if let Some(l) = loc("u_pc_lookup_tex") {
        gl.uniform_1_i32(Some(&l), LOOKUP_UNIT as i32);
    }
    if let Some(l) = loc("u_pc_lookup") {
        gl.uniform_4_i32(Some(&l), lookup.0, lookup.1, lookup.2, 0);
    }
    if let Some(l) = loc("u_pc_lookup_amount") {
        gl.uniform_1_f32(Some(&l), lookup.3);
    }
    if let Some(l) = loc("u_pc_tex0") {
        gl.uniform_1_i32(Some(&l), LAYER_UNITS[0] as i32);
    }
    if let Some(l) = loc("u_pc_tex1") {
        gl.uniform_1_i32(Some(&l), LAYER_UNITS[1] as i32);
    }
    if let Some(l) = loc("u_pc_layers") {
        gl.uniform_1_i32(Some(&l), textured as i32);
    }
    if let Some(l) = loc("u_pc_chan") {
        gl.uniform_2_i32(Some(&l), chan[0], chan[1]);
    }
    if let Some(l) = loc("u_pc_mode") {
        gl.uniform_2_i32(Some(&l), mode[0], mode[1]);
    }
    if let Some(l) = loc("u_pc_amount") {
        gl.uniform_2_f32(Some(&l), amount[0], amount[1]);
    }
    if let Some(l) = loc("u_pc_par") {
        let f = |b: bool| if b { 1.0 } else { 0.0 };
        gl.uniform_4_f32(Some(&l), m.overbright, m.desaturation, f(m.blend_frames), f(m.max_luminance_blend));
    }
    if let Some(l) = loc("u_pc_remap") {
        let (lo, hi, on) = m.alpha_remap.map_or((0.0, 1.0, 0.0), |r| (r[0], r[1], 1.0));
        gl.uniform_4_f32(Some(&l), lo, hi, on, if m.opaque { 1.0 } else { 0.0 });
    }
    if let Some(l) = loc("u_pc_blend") {
        gl.uniform_1_i32(Some(&l), m.blend);
    }
    if let Some(l) = loc("u_pc_feather") {
        let (lo, hi, on) = m.feather.filter(|_| feathering).map_or((0.0, 1.0, 0.0), |f| (f[0], f[1], 1.0));
        gl.uniform_3_f32(Some(&l), lo, hi, on);
    }
    match m.blend {
        1 => gl.blend_func_separate(glow::ONE, glow::ONE, glow::ZERO, glow::ONE),
        5 => gl.blend_func_separate(glow::DST_COLOR, glow::ZERO, glow::ZERO, glow::ONE),
        _ => gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ZERO, glow::ONE),
    }
}

/// Draw the map's effects at `t_sec` (looping). The program must already have the game lighting, fog,
/// u_vp and u_cam_pos bound; blending and depth state are set here and left on.
pub(super) unsafe fn draw(
    gl: &glow::Context,
    program: glow::NativeProgram,
    p: &mut ParticlesGpu,
    env: Mat4,
    cam: &Camera,
    t_sec: f32,
    white: glow::NativeTexture,
    scene: Option<&SceneDepth>,
) {
    let (scale, rot, _) = env.to_scale_rotation_translation();
    let scl = scale.x;
    let step_f = (t_sec.max(0.0) * p.rate).floor() as usize;

    // Gather this step's draws, grouped by material to cut state changes.
    let mut draws: Vec<(usize, u32, usize, usize)> = Vec::new();
    for e in &p.effects {
        let k = step_f % e.steps.len();
        for d in &e.steps[k] {
            draws.push((d.material, d.facing, d.first, d.quads));
        }
    }
    if draws.is_empty() {
        return;
    }
    // Expand every draw's quads into camera-facing vertices.
    let total_quads: usize = draws.iter().map(|d| d.3).sum();
    let mut placed = std::mem::take(&mut p.scratch);
    placed.clear();
    placed.reserve(total_quads * 4 * DRAWN_FLOATS);
    let qf = BAKED_FLOATS * 4;
    // (material, first placed quad, quads, mean view depth)
    let mut runs: Vec<(usize, usize, usize, f32)> = Vec::with_capacity(draws.len());
    let mut at = 0usize;
    let mut corner = [0.0f32; BAKED_FLOATS];
    for &(mat, facing, first, quads) in &draws {
        let mut depth = 0.0f32;
        let bounds = p.materials[mat].size_bounds.filter(|_| facing < RIBBON_CAMERA);
        for q in first..first + quads {
            let quad = &p.verts[q * qf..(q + 1) * qf];
            let (grow, fade) = match bounds {
                Some(ref sb) => {
                    let (lo, hi) = (0..4).fold((f32::MAX, f32::MIN), |(lo, hi), c| {
                        let x = quad[c * BAKED_FLOATS + 9];
                        (lo.min(x), hi.max(x))
                    });
                    let center = env.transform_point3(v3(quad, 0));
                    size_clamp(sb, (hi - lo) * 0.5 * scl, (center - cam.pos).dot(cam.forward))
                }
                None => (1.0, 1.0),
            };
            for c in 0..4 {
                let mut b = &quad[c * BAKED_FLOATS..(c + 1) * BAKED_FLOATS];
                if grow != 1.0 || fade != 1.0 {
                    corner.copy_from_slice(b);
                    corner[9] *= grow;
                    corner[10] *= grow;
                    corner[16] *= fade;
                    b = &corner;
                }
                let w = place(b, facing, &env, rot, scl, cam);
                depth += (w - cam.pos).dot(cam.forward);
                placed.extend_from_slice(&[w.x, w.y, w.z]);
                placed.extend_from_slice(&b[13..26]);
            }
        }
        runs.push((mat, at, quads, depth / (quads.max(1) * 4) as f32));
        at += quads;
    }
    // Alpha blended cards (smoke, dust) back to front, each draw's quads too; then
    // mod2x and additive, which do not depend on order, grouped by material.
    let alpha = |mat: usize| p.materials[mat].blend != 1 && p.materials[mat].blend != 5;
    runs.sort_by(|a, b| {
        let (aa, ba) = (alpha(a.0), alpha(b.0));
        ba.cmp(&aa).then_with(|| if aa { b.3.total_cmp(&a.3) } else { a.0.cmp(&b.0) })
    });
    let qv = 4 * DRAWN_FLOATS;
    let mut out: Vec<f32> = Vec::with_capacity(placed.len());
    let mut order: Vec<(f32, usize)> = Vec::new();
    for &(mat, start, quads, _) in &runs {
        let chunk = &placed[start * qv..(start + quads) * qv];
        if alpha(mat) && quads > 1 {
            order.clear();
            order.extend((0..quads).map(|q| {
                let v = &chunk[q * qv..(q + 1) * qv];
                let c = (0..4).fold(Vec3::ZERO, |acc, k| {
                    acc + Vec3::new(v[k * DRAWN_FLOATS], v[k * DRAWN_FLOATS + 1], v[k * DRAWN_FLOATS + 2])
                });
                ((c * 0.25 - cam.pos).dot(cam.forward), q)
            }));
            order.sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(_, q) in &order {
                out.extend_from_slice(&chunk[q * qv..(q + 1) * qv]);
            }
        } else {
            out.extend_from_slice(chunk);
        }
    }
    p.scratch = placed;
    let draws: Vec<(usize, usize)> = runs.iter().map(|r| (r.0, r.2)).collect();

    gl.use_program(Some(program));
    let soft = scene.filter(|_| draws.iter().any(|d| p.materials[d.0].feather.is_some()));
    if let Some(sd) = soft {
        copy_scene_depth(gl, p, sd);
        if let Some((_, tex, _)) = p.soft {
            gl.active_texture(glow::TEXTURE0 + DEPTH_UNIT);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.active_texture(glow::TEXTURE0);
        }
        if let Some(l) = gl.get_uniform_location(program, "u_pc_depth") {
            gl.uniform_1_i32(Some(&l), DEPTH_UNIT as i32);
        }
        if let Some(l) = gl.get_uniform_location(program, "u_pc_near_far") {
            gl.uniform_2_f32(Some(&l), sd.near_far.0, sd.near_far.1);
        }
    }
    gl.bind_vertex_array(Some(p.vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(p.vbo));
    let bytes = std::slice::from_raw_parts(out.as_ptr() as *const u8, out.len() * 4);
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
    if p.ebo_quads < total_quads {
        let n = total_quads.next_power_of_two();
        let idx: Vec<u32> = (0..n as u32).flat_map(|q| [q * 4, q * 4 + 1, q * 4 + 2, q * 4, q * 4 + 2, q * 4 + 3]).collect();
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(p.ebo));
        let ib = std::slice::from_raw_parts(idx.as_ptr() as *const u8, idx.len() * 4);
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, ib, glow::STATIC_DRAW);
        p.ebo_quads = n;
    }
    gl.enable(glow::BLEND);
    gl.enable(glow::DEPTH_TEST);
    gl.depth_mask(false);
    gl.disable(glow::CULL_FACE);

    let mut quad = 0usize;
    let mut i = 0;
    while i < draws.len() {
        let mat = draws[i].0;
        let mut quads = 0;
        while i < draws.len() && draws[i].0 == mat {
            quads += draws[i].1;
            i += 1;
        }
        let m = p.materials[mat].clone();
        bind_material(gl, program, p, &m, white, soft.is_some());
        gl.draw_elements(glow::TRIANGLES, (quads * 6) as i32, glow::UNSIGNED_INT, (quad * 6 * 4) as i32);
        quad += quads;
    }
    gl.bind_vertex_array(None);
    gl.depth_mask(true);
    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
}

pub(super) const GAME_PARTICLE_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_color;
layout(location = 2) in vec4 a_uv0;
layout(location = 3) in vec4 a_uv1;
layout(location = 4) in float a_blend;
uniform mat4 u_vp;
out vec3 v_world_pos;
out vec4 v_pc_color;
out vec4 v_pc_uv0;
out vec4 v_pc_uv1;
out float v_pc_blend;
void main() {
    v_world_pos = a_pos;
    v_pc_color = a_color;
    v_pc_uv0 = a_uv0;
    v_pc_uv1 = a_uv1;
    v_pc_blend = a_blend;
    gl_Position = u_vp * vec4(a_pos, 1.0);
}
"#;

/// The spritecard pixel shader; replaces the mesh shader's main() so the game fog / tonemap chain and its
/// uniforms are the same code as the meshes'.
pub(super) const GAME_PARTICLE_MAIN: &str = r#"
in vec4 v_pc_color;
in vec4 v_pc_uv0;
in vec4 v_pc_uv1;
in float v_pc_blend;
uniform sampler2D u_pc_tex0;
uniform sampler2D u_pc_tex1;
uniform int u_pc_layers;
uniform ivec2 u_pc_chan;    // SPRITECARD_TEXTURE_CHANNEL_MIX_*
uniform ivec2 u_pc_mode;    // SPRITECARD_TEXTURE_BLEND_*
uniform vec2 u_pc_amount;
uniform vec4 u_pc_par;      // overbright, desaturation, blend frames, max luminance blend
uniform vec4 u_pc_remap;    // alpha remap low, high, on; opaque
uniform int u_pc_blend;     // 0 alpha, 1 additive, 5 mod2x
uniform ivec4 u_pc_lookup;  // colour lookup: textured layers before it (-1: none), channels, blend mode
uniform float u_pc_lookup_amount;
uniform sampler2D u_pc_lookup_tex;
uniform vec3 u_pc_feather;  // soft particles: fade start, fade distance end (metres), on
uniform sampler2D u_pc_depth;
uniform vec2 u_pc_near_far;

float pc_view_depth(float d) {
    float n = u_pc_near_far.x, f = u_pc_near_far.y;
    return 2.0 * n * f / (f + n - (d * 2.0 - 1.0) * (f - n));
}

// Soft particles: fade the card out as it nears the surface behind it.
float pc_feather() {
    if (u_pc_feather.z < 0.5) return 1.0;
    vec2 uv = gl_FragCoord.xy / vec2(textureSize(u_pc_depth, 0));
    float gap = pc_view_depth(texture(u_pc_depth, uv).r) - pc_view_depth(gl_FragCoord.z);
    return clamp((gap - u_pc_feather.x) / max(u_pc_feather.y - u_pc_feather.x, 1e-4), 0.0, 1.0);
}

const vec3 PC_LUMA = vec3(0.2125, 0.7154, 0.0721);
const vec3 PC_LUMA_601 = vec3(0.299, 0.587, 0.114);

vec4 pc_sample(sampler2D t, vec4 uv, bool first) {
    vec4 a = texture(t, uv.xy);
    if (u_pc_par.z < 0.5) return a;
    vec4 b = texture(t, uv.zw);
    float f = v_pc_blend;
    if (first && u_pc_par.w > 0.5) {
        float wa = (1.0 - f) * sqrt(max(dot(a.rgb, PC_LUMA), 0.001));
        float wb = f * sqrt(max(dot(b.rgb, PC_LUMA), 0.001));
        return (a * wa + b * wb) / max(wa + wb, 1e-6);
    }
    return mix(a, b, f);
}

// _SpritecardShader._mix: the layer by its channel mask, then its blend mode, by its blend amount.
void pc_mix(int chan, int mode, float amount, vec4 s, bool first, inout vec3 acc, inout float acc_a) {
    bool sub = mode == 4;
    vec3 rgb = s.rgb;
    float a = s.a;
    vec3 m; float ma;
    if (chan == 0) { m = rgb; ma = sub ? 0.0 : acc_a; }
    else if (chan == 2) { m = sub ? vec3(0.0) : acc; ma = a; }
    else if (chan == 3) { m = rgb; ma = acc_a * a; }
    else if (chan == 4) { m = mix(acc, rgb, a); ma = acc_a; }
    else if (chan == 5) { m = mix(acc, rgb, dot(rgb, PC_LUMA_601)); ma = acc_a; }
    else if (chan == 6) { m = rgb; ma = dot(rgb, PC_LUMA_601); }
    else if (chan == 7) { m = sub ? vec3(0.0) : acc; ma = dot(rgb, PC_LUMA_601); }
    else if (chan == 8) { m = acc; ma = acc_a * dot(rgb, PC_LUMA_601); }
    else if (chan >= 9 && chan <= 11) {
        float v = rgb[chan - 9];
        m = sub ? vec3(0.0) : vec3(v); if (sub) m[chan - 9] = v;
        ma = sub ? 0.0 : acc_a;
    } else if (chan >= 12 && chan <= 14) {
        float v = rgb[chan - 12];
        m = sub ? vec3(0.0) : vec3(v); if (sub) m[chan - 12] = v;
        ma = v;
    } else { m = rgb; ma = a; }
    if (first && (mode == 0 || mode == 2) && amount == 1.0) { acc = m; acc_a = ma; return; }
    vec3 o; float oa;
    if (mode == 1) { o = acc * m * 2.0; oa = acc_a * ma * 2.0; }
    else if (mode == 2) { o = m; oa = ma; }
    else if (mode == 3) { o = acc + m; oa = acc_a + ma; }
    else if (mode == 4) { o = acc - m; oa = acc_a - ma; }
    else if (mode == 5) { o = (acc + m) * 0.5; oa = (acc_a + ma) * 0.5; }
    else if (mode == 6) { o = acc * dot(m, PC_LUMA); oa = ma; }
    else { o = acc * m; oa = acc_a * ma; }
    acc = max(mix(acc, o, amount), vec3(0.0));
    acc_a = max(mix(acc_a, oa, amount), 0.0);
}

// _SpritecardShader._color_lookup: a 1D ramp indexed by the gamma-space luminance of the layers below
// (their colour, colour x alpha, or alpha, by the channel mode), then mixed like any layer.
void pc_lookup(bool first, inout vec3 acc, inout float acc_a) {
    int chan = u_pc_lookup.y;
    bool from_alpha = chan == 2 || chan == 7;
    bool straight = chan == 0 || chan == 4 || chan == 5 || (chan >= 9 && chan <= 11);
    vec3 src = from_alpha ? vec3(acc_a) : (straight ? acc : acc * acc_a);
    float u = dot(pow(max(src, vec3(0.0)), vec3(1.0 / 2.2)), PC_LUMA);
    vec3 ramp = texture(u_pc_lookup_tex, vec2(clamp(u, 0.0, 1.0), 0.5)).rgb;
    float a = from_alpha ? dot(ramp, PC_LUMA_601) : acc_a;
    pc_mix(chan, u_pc_lookup.z, u_pc_lookup_amount, vec4(ramp, a), first, acc, acc_a);
}

void main() {
    vec3 acc = vec3(1.0);
    float acc_a = 1.0;
    if (u_pc_lookup.x == 0) pc_lookup(true, acc, acc_a);
    if (u_pc_layers > 0) pc_mix(u_pc_chan.x, u_pc_mode.x, u_pc_amount.x, pc_sample(u_pc_tex0, v_pc_uv0, true), u_pc_lookup.x != 0, acc, acc_a);
    if (u_pc_lookup.x == 1) pc_lookup(false, acc, acc_a);
    if (u_pc_layers > 1) pc_mix(u_pc_chan.y, u_pc_mode.y, u_pc_amount.y, pc_sample(u_pc_tex1, v_pc_uv1, false), false, acc, acc_a);
    if (u_pc_lookup.x == 2) pc_lookup(false, acc, acc_a);
    vec3 color = v_pc_color.rgb * acc;
    float alpha = acc_a;
    if (u_pc_remap.z > 0.5) alpha = smoothstep(u_pc_remap.x, u_pc_remap.y, alpha);
    if (u_pc_par.y != 0.0) color = mix(color, vec3(dot(color, PC_LUMA)), u_pc_par.y);
    alpha *= v_pc_color.a * pc_feather();
    if (u_pc_blend == 5) {
        // Modulate: what is behind times twice the colour, grey (no change) where transparent.
        vec3 tint = mix(vec3(0.5), mix(vec3(0.5), color, v_pc_color.rgb), alpha);
        frag_color = vec4(clamp(tint, 0.0, 1.0) * 2.0, 1.0);
        return;
    }
    vec3 lit = color * u_pc_par.x;
    if (u_pc_blend == 1) {
        // Added over the fogged scene: only what the fog lets through, then the game's curve.
        vec3 z = vec3(0.0);
        vec3 x = lit * alpha;
        vec3 g = game_cubemap_fog(game_gradient_fog(x, v_world_pos), v_world_pos)
               - game_cubemap_fog(game_gradient_fog(z, v_world_pos), v_world_pos);
        g = game_volumetric_fog(g, v_world_pos) - game_volumetric_fog(z, v_world_pos);
        frag_color = vec4(game_tonemap(max(g, vec3(0.0)) * game_vignette()), 0.0);
        return;
    }
    if (u_pc_remap.w > 0.5) {
        if (alpha < 0.5) discard;
        alpha = 1.0;
    }
    if (alpha < 1.0 / 255.0) discard;
    frag_color = vec4(game_finish(lit, v_world_pos), alpha);
}
"#;

/// The spritecard fragment shader: the mesh shader (its uniforms and the game modules spliced in) with its
/// main() swapped for the particle one.
pub(super) fn fragment_source(mesh_fs: &str) -> String {
    let cut = mesh_fs.rfind("void main()").unwrap_or(mesh_fs.len());
    format!("{}\n{}", &mesh_fs[..cut], GAME_PARTICLE_MAIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_bounds_clamp_and_fade() {
        // The candle glow's bounds: min 0.0025, fade 0.05..0.1, max 0.2 (radius per metre of depth).
        let b = [0.0025, 0.05, 0.1, 0.2];
        // Far away: tiny, grown to the minimum, fully visible.
        let (g, f) = size_clamp(&b, 0.01, 10.0);
        assert!((0.01 * g / 10.0 - 0.0025).abs() < 1e-6 && f == 1.0);
        // Halfway through the fade.
        let (g, f) = size_clamp(&b, 0.075, 1.0);
        assert!((g - 1.0).abs() < 1e-6 && (f - 0.5).abs() < 1e-5);
        // Up close: shrunk to the maximum and faded out.
        let (g, f) = size_clamp(&b, 1.0, 1.0);
        assert!((g - 0.2).abs() < 1e-6 && f == 0.0);
        // The bake's defaults change nothing.
        assert_eq!(size_clamp(&[0.0, 1e8, 2e8, 5000.0], 0.3, 4.0), (1.0, 1.0));
    }

    fn baked(pos: [f32; 3], g0: [f32; 3], g1: [f32; 3], a: f32, b: f32, roll: f32) -> Vec<f32> {
        let mut v = vec![0.0; BAKED_FLOATS];
        v[0..3].copy_from_slice(&pos);
        v[3..6].copy_from_slice(&g0);
        v[6..9].copy_from_slice(&g1);
        v[9] = a;
        v[10] = b;
        v[11] = roll;
        v
    }

    fn camera() -> Camera {
        Camera { pos: Vec3::new(0.0, 0.0, 5.0), right: Vec3::X, up: Vec3::Y, forward: -Vec3::Z }
    }

    #[test]
    fn screen_cards_face_the_camera() {
        let b = baked([1.0, 2.0, 3.0], [0.0; 3], [0.0; 3], 0.5, -0.25, 0.0);
        let p = place(&b, 0, &Mat4::IDENTITY, Quat::IDENTITY, 1.0, &camera());
        assert!((p - Vec3::new(1.5, 1.75, 3.0)).length() < 1e-5);
        // A quarter roll turns the card's right onto its up.
        let b = baked([0.0; 3], [0.0; 3], [0.0; 3], 1.0, 0.0, std::f32::consts::FRAC_PI_2);
        let p = place(&b, 0, &Mat4::IDENTITY, Quat::IDENTITY, 1.0, &camera());
        assert!((p - Vec3::Y).length() < 1e-5, "{p}");
    }

    #[test]
    fn map_placement_scales_cards() {
        let env = Mat4::from_scale_rotation_translation(Vec3::splat(2.0), Quat::IDENTITY, Vec3::new(10.0, 0.0, 0.0));
        let b = baked([1.0, 0.0, 0.0], [0.0; 3], [0.0; 3], 0.5, 0.0, 0.0);
        let p = place(&b, 0, &env, Quat::IDENTITY, 2.0, &camera());
        assert!((p - Vec3::new(13.0, 0.0, 0.0)).length() < 1e-5, "{p}");
    }

    #[test]
    fn ropes_widen_across_the_view() {
        // A vertical rope seen along -Z widens along X.
        let b = baked([0.0; 3], [0.0, 1.0, 0.0], [0.0; 3], 0.1, 0.0, 0.0);
        let p = place(&b, RIBBON_CAMERA, &Mat4::IDENTITY, Quat::IDENTITY, 1.0, &camera());
        assert!((p.x.abs() - 0.1).abs() < 1e-5 && p.y.abs() < 1e-6 && p.z.abs() < 1e-6, "{p}");
    }

    #[test]
    fn fragment_source_has_one_main() {
        let fs = fragment_source("#version 330 core\nuniform int a;\nout vec4 frag_color;\nvoid main() { frag_color = vec4(1.0); }\n");
        assert_eq!(fs.matches("void main()").count(), 1);
        assert!(fs.contains("uniform int a;") && fs.contains("pc_mix"));
    }
}
