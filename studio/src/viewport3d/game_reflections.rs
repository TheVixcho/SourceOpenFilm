//! The map's reflections for game-lit maps, as the game's deferred lighting does them: box
//! projected cubemaps (env_combined_light_probe_volume, env_cubemap_box) blended by their edge
//! fade in priority order, sampled in the cubemap's own frame along the dominant reflection
//! direction, blurred by sqrt(roughness), through the split sum, and scaled by the env map
//! normalization (the shaded point's diffuse luminance over the luminance the cubemaps saw,
//! at most 1). Rough lightmapped surfaces reflect the lightmap instead. After the deadlockrigs
//! map pipeline (tools/map_reflections.py, map_lighting.py add_env_specular; GPL-3.0-or-later).
//!
//! The slices are Source2Viewer's equirect decode of `env_cubemap_array` (top mip only), so
//! the blur is the texture array's box mips rather than the game's GGX prefiltered ones.

use super::game_lighting::{cached, load_exr_rgb, CpuTex};
use super::glow::{self, HasContext};
use serde::Deserialize;
use std::path::Path;

/// Texture units: the equirect array and the per-cubemap parameters.
pub(super) const ARRAY_UNIT: u32 = 19;
pub(super) const PARAMS_UNIT: u32 = 20;
/// Equirect width the slices are kept at (cube faces of a quarter of it).
const SLICE_WIDTH: usize = 512;
/// The game's reflection mip chain: mip 0 has 256 texel faces, rough = 1 reads mip 6.
const GAME_FACE: f32 = 256.0;
/// Texels of parameters per cubemap (see `params`).
const PARAM_TEXELS: usize = 8;
/// VRF widens the boxes by this (Source units), which also bounds a zero edge fade.
const BOUNDS_EXTEND_M: f32 = 0.02 * 0.0254;
const LUMA: [f32; 3] = [0.2125, 0.7154, 0.0721];

#[derive(Deserialize, Clone, Debug)]
pub(super) struct EnvMapsJson {
    dir: String,
    maps: Vec<EnvMapJson>,
}

#[derive(Deserialize, Clone, Debug)]
struct EnvMapJson {
    origin: [f32; 3],
    /// The cubemap's local Source +X, +Y, +Z in studio (map) axes.
    axes: [[f32; 3]; 3],
    mins: [f32; 3],
    maxs: [f32; 3],
    #[serde(default)]
    fade: [f32; 3],
    index: usize,
}

pub(super) struct ReflectionsCpu {
    slices: CpuTex,
    params: Vec<f32>,
    count: usize,
}

pub(super) struct ReflectionsGpu {
    pub array: glow::NativeTexture,
    pub params: glow::NativeTexture,
    pub count: usize,
    /// log2(game face size / our face size): our lod = sqrt(rough) x 6 - this.
    pub lod_bias: f32,
}

/// The cubemap's luminance as the L1 harmonic the game dots with (normal, 1), in its own axes:
/// (l1 x Y1 x 2/3, l00 x Y00). Rows top-first, Source2Viewer's equirect layout.
fn luma_harmonic(rgb: &[u16], w: usize, h: usize) -> ([f32; 3], f32) {
    const Y00: f64 = 0.282095;
    const Y1: f64 = 0.488603;
    let (mut l0, mut l1) = (0.0f64, [0.0f64; 3]);
    for row in 0..h {
        let lat = (0.5 - (row as f64 + 0.5) / h as f64) * std::f64::consts::PI;
        let area = lat.cos() * (2.0 * std::f64::consts::PI / w as f64) * (std::f64::consts::PI / h as f64);
        for col in 0..w {
            let lon = (col as f64 + 0.5) / w as f64 * 2.0 * std::f64::consts::PI;
            let d = [lat.cos() * lon.cos(), -lat.cos() * lon.sin(), lat.sin()];
            let i = (row * w + col) * 3;
            let lum: f64 = (0..3).map(|c| half::f16::from_bits(rgb[i + c]).to_f64() * LUMA[c] as f64).sum();
            l0 += lum * area;
            for a in 0..3 {
                l1[a] += lum * d[a] * area;
            }
        }
    }
    let k = (Y1 * Y1 * 2.0 / 3.0) as f32;
    ([l1[0] as f32 * k, l1[1] as f32 * k, l1[2] as f32 * k], (l0 * Y00 * Y00) as f32)
}

/// Load the slices and build the parameter rows; `None` without cubemaps.
pub(super) fn load(j: &EnvMapsJson, light_dir: &Path) -> Option<ReflectionsCpu> {
    if std::env::var_os("SOF_NO_REFLECTIONS").is_some() || j.maps.is_empty() {
        return None;
    }
    let dir = light_dir.join(&j.dir);
    let cache = light_dir.join("cache");
    let layers = j.maps.iter().map(|m| m.index).max()? + 1;
    let first = dir.join("slice_00.exr");
    let slices = cached(&cache.join("reflections.sofl"), &first, || {
        let mut data = Vec::new();
        let (mut w, mut h) = (0, 0);
        for k in 0..layers {
            let t = load_exr_rgb(&dir.join(format!("slice_{k:02}.exr")), SLICE_WIDTH)?;
            if k == 0 {
                (w, h) = (t.w, t.h);
            } else if (t.w, t.h) != (w, h) {
                return None;
            }
            data.extend_from_slice(t.half.as_ref()?);
        }
        Some(CpuTex { w, h, d: layers, half: Some(data), bytes: None })
    })?;
    let half = slices.half.as_ref()?;
    let per = slices.w * slices.h * 3;
    let harmonics: Vec<([f32; 3], f32)> =
        (0..slices.d).map(|k| luma_harmonic(&half[k * per..(k + 1) * per], slices.w, slices.h)).collect();

    // Rows of PARAM_TEXELS RGBA texels:
    //   0 origin, slice     1-3 local axes     4 box mins, l00     5 box maxs
    //   6 1 / edge fade     7 luminance harmonic (L1) in map axes
    let mut params = Vec::with_capacity(j.maps.len() * PARAM_TEXELS * 4);
    for m in &j.maps {
        let (l1, l0) = harmonics.get(m.index).copied().unwrap_or(([0.0; 3], 0.0));
        let ax = m.axes;
        let l1_map: [f32; 3] = std::array::from_fn(|c| l1[0] * ax[0][c] + l1[1] * ax[1][c] + l1[2] * ax[2][c]);
        let ext = |v: [f32; 3], s: f32| v.map(|x| x + s * BOUNDS_EXTEND_M);
        let mins = ext(m.mins, -1.0);
        let maxs = ext(m.maxs, 1.0);
        let inv = m.fade.map(|f| 1.0 / (f.max(0.0) + BOUNDS_EXTEND_M));
        for t in [
            [m.origin[0], m.origin[1], m.origin[2], m.index as f32],
            [ax[0][0], ax[0][1], ax[0][2], 0.0],
            [ax[1][0], ax[1][1], ax[1][2], 0.0],
            [ax[2][0], ax[2][1], ax[2][2], 0.0],
            [mins[0], mins[1], mins[2], l0],
            [maxs[0], maxs[1], maxs[2], 0.0],
            [inv[0], inv[1], inv[2], 0.0],
            [l1_map[0], l1_map[1], l1_map[2], 0.0],
        ] {
            params.extend_from_slice(&t);
        }
    }
    eprintln!("[game lighting] reflections: {} cubemaps, {} slices {}x{}", j.maps.len(), slices.d, slices.w, slices.h);
    Some(ReflectionsCpu { count: j.maps.len(), slices, params })
}

pub(super) unsafe fn upload(gl: &glow::Context, cpu: &ReflectionsCpu) -> Option<ReflectionsGpu> {
    let t = &cpu.slices;
    let half = t.half.as_ref()?;
    let array = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(array));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
    let bytes: &[u8] = std::slice::from_raw_parts(half.as_ptr() as *const u8, half.len() * 2);
    gl.tex_image_3d(
        glow::TEXTURE_2D_ARRAY, 0, glow::RGB16F as i32, t.w as i32, t.h as i32, t.d as i32, 0, glow::RGB,
        glow::HALF_FLOAT, Some(bytes),
    );
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
    gl.generate_mipmap(glow::TEXTURE_2D_ARRAY);
    for (k, v) in [
        (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::REPEAT),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, k, v as i32);
    }
    gl.bind_texture(glow::TEXTURE_2D_ARRAY, None);

    let params = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(params));
    let pb: &[u8] = std::slice::from_raw_parts(cpu.params.as_ptr() as *const u8, cpu.params.len() * 4);
    gl.tex_image_2d(
        glow::TEXTURE_2D, 0, glow::RGBA32F as i32, PARAM_TEXELS as i32, cpu.count as i32, 0, glow::RGBA, glow::FLOAT,
        Some(pb),
    );
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
    gl.bind_texture(glow::TEXTURE_2D, None);
    let face = (t.w as f32 / 4.0).max(1.0);
    Some(ReflectionsGpu { array, params, count: cpu.count, lod_bias: (GAME_FACE / face).log2() })
}

/// Whether the GL context has the units the reflections use.
pub(super) unsafe fn supported(gl: &glow::Context) -> bool {
    gl.get_parameter_i32(glow::MAX_TEXTURE_IMAGE_UNITS) > PARAMS_UNIT as i32
}

/// Bind (or switch off) the reflections for the mesh program.
pub(super) unsafe fn bind(gl: &glow::Context, program: glow::NativeProgram, r: Option<&ReflectionsGpu>) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let r = r.filter(|_| supported(gl));
    if let Some(l) = loc("u_env_count") {
        gl.uniform_1_i32(Some(&l), r.map_or(0, |r| r.count as i32));
    }
    let Some(r) = r else { return };
    gl.active_texture(glow::TEXTURE0 + ARRAY_UNIT);
    gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(r.array));
    gl.active_texture(glow::TEXTURE0 + PARAMS_UNIT);
    gl.bind_texture(glow::TEXTURE_2D, Some(r.params));
    gl.active_texture(glow::TEXTURE0);
    if let Some(l) = loc("u_env_maps") {
        gl.uniform_1_i32(Some(&l), ARRAY_UNIT as i32);
    }
    if let Some(l) = loc("u_env_params") {
        gl.uniform_1_i32(Some(&l), PARAMS_UNIT as i32);
    }
    if let Some(l) = loc("u_env_lod_bias") {
        gl.uniform_1_f32(Some(&l), r.lod_bias);
    }
}

/// GLSL after GAME_LIGHTING_GLSL (uses u_map_inv, u_map_rot).
pub(super) const GAME_REFLECTIONS_GLSL: &str = r#"
// ---- Box projected cubemap reflections (viewport3d/game_reflections.rs) ----
uniform int u_env_count;
uniform sampler2DArray u_env_maps;  // equirect slices, the cubemaps' own (Source) axes
uniform sampler2D u_env_params;     // PARAM_TEXELS texels per cubemap
uniform float u_env_lod_bias;

vec4 env_par(int i, int k) { return texelFetch(u_env_params, ivec2(k, i), 0); }

// deferred_lighting.vfx: mix(N, reflect(view ray, N), s (sqrt s + r^2)) with s = 1 - r^2.
vec3 game_dominant_dir(vec3 n, vec3 to_eye, float rough) {
    float r2 = rough * rough;
    float s = clamp(1.0 - r2, 0.0, 1.0);
    vec3 mirror = reflect(-to_eye, n);
    return normalize(n + (mirror - n) * (s * (sqrt(s) + r2)));
}

// Blended cubemap radiance along the dominant direction (world space in, map space inside);
// `baked` gets the luminance the cubemaps saw at the normal (0 when none covers the point).
vec3 game_env_radiance(vec3 world_pos, vec3 n_world, vec3 to_eye_world, float rough, out float baked) {
    baked = 0.0;
    if (u_env_count <= 0) return vec3(0.0);
    vec3 p = (u_map_inv * vec4(world_pos, 1.0)).xyz;
    mat3 to_map = transpose(u_map_rot);
    vec3 n = normalize(to_map * n_world);
    vec3 r = game_dominant_dir(n, normalize(to_map * to_eye_world), rough);
    float lod = max(sqrt(rough) * 6.0 - u_env_lod_bias, 0.0);
    vec3 rad = vec3(0.0);
    float total = 0.0;
    float harm = 0.0;
    for (int i = 0; i < 64; ++i) {
        if (i >= u_env_count || total > 0.999) break;
        vec4 o = env_par(i, 0);
        vec3 a0 = env_par(i, 1).xyz, a1 = env_par(i, 2).xyz, a2 = env_par(i, 3).xyz;
        vec4 mn = env_par(i, 4);
        vec3 mx = env_par(i, 5).xyz;
        vec3 inv = env_par(i, 6).xyz;
        vec3 rel = p - o.xyz;
        vec3 local = vec3(dot(rel, a0), dot(rel, a1), dot(rel, a2));
        vec3 f3 = min(clamp((local - mn.xyz) * inv, 0.0, 1.0), clamp((mx - local) * inv, 0.0, 1.0));
        float f = min(f3.x, min(f3.y, f3.z));
        if (f <= 0.0) continue;
        float w = f * f * (3.0 - 2.0 * f) * (1.0 - total);
        total += w;
        // Where the ray leaves the box, seen from the cubemap's origin.
        vec3 rl = vec3(dot(r, a0), dot(r, a1), dot(r, a2));
        vec3 safe = rl + sign(rl + 1e-12) * 1e-6;
        vec3 tf = max((mx - local) / safe, (mn.xyz - local) / safe);
        float t = abs(min(tf.x, min(tf.y, tf.z)));
        vec3 corrected = normalize(local + rl * t);
        vec3 d = normalize(corrected + (rl - corrected) * rough);
        // Source2Viewer's equirect: +X at the left edge turning toward -Y, +Z up.
        float u = fract(atan(-d.y, d.x) / 6.2831853);
        float v = 0.5 - asin(clamp(d.z, -1.0, 1.0)) / 3.14159265;
        rad += textureLod(u_env_maps, vec3(u, v, o.w), lod).rgb * w;
        harm += (dot(env_par(i, 7).xyz, n) + mn.w) * w;
    }
    baked = total > 1e-4 ? harm / total : 0.0;
    return rad;
}
"#;
