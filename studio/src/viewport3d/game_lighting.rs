//! Game lighting for baked Source 2 maps (plan M1 + M2): the map's HDR SH2
//! lightmap, its light probe volumes (ambient cubes), the lights the game draws
//! at runtime, and the game's fixed exposure + filmic curve.
//!
//! Inputs come from `scripts/extract/map_lighting.py`: `<map>.map_lighting.json`
//! (already in studio axes, metres) and the decompiled textures in `lighting/`.
//! Large textures are downsampled once and cached in `lighting/cache/`.
//!
//! The maths follows the deadlockrigs map pipeline (tools/map_lighting.py,
//! GPL-3.0-or-later), itself after ValveResourceFormat's renderer (MIT).

use super::*;
use super::{game_fog, game_reflections, game_sky};
use half::f16;
use serde::Deserialize;
use std::io::{Read as _, Write as _};

pub(super) const MAX_GAME_LIGHTS: usize = 24;
pub(super) const MAX_PROBE_VOLUMES: usize = 32;
/// A light2's brightness is defined this far in front of it (100 Source units).
const REFERENCE_M: f32 = 100.0 * 0.0254;
/// Largest lightmap side kept on the GPU.
const LIGHTMAP_MAX: usize = 4096;
/// `ExposureBias` and the shader's 2.8 from basepostprocess_deadlock.vpost / post_process.vfx.
const EXPOSURE_BIAS: f32 = 0.8992;
const SHADER_EXPOSURE: f32 = 2.8;

fn def_neg1() -> i32 {
    -1
}
fn def_180() -> f32 {
    180.0
}

#[derive(Deserialize, Clone, Debug)]
pub(super) struct GameLight {
    pub kind: String,
    #[serde(default)]
    pub pos: [f32; 3],
    #[serde(default)]
    pub dir: [f32; 3],
    #[serde(default)]
    pub side: [f32; 3],
    #[serde(default)]
    pub up: [f32; 3],
    pub color: [f32; 3],
    #[serde(default)]
    pub range: f32,
    #[serde(default)]
    pub skirt: f32,
    #[serde(default = "def_180")]
    pub outer_deg: f32,
    #[serde(default)]
    pub inner_deg: f32,
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub near: f32,
    #[serde(default)]
    pub half: [f32; 2],
    #[serde(default)]
    pub shear: [f32; 2],
    #[serde(default)]
    pub soft: [f32; 2],
    #[serde(default)]
    pub exponent: f32,
    #[serde(default)]
    pub skirt_near: f32,
    #[serde(default = "def_neg1")]
    pub shadow_index: i32,
    /// How strongly it lights the volumetric fog (0 = not at all).
    #[serde(default)]
    pub fog: f32,
    #[serde(default)]
    pub stationary: bool,
    #[serde(default)]
    pub cast_shadows: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub(super) struct ProbeVolume {
    pub origin: [f32; 3],
    pub axes: [[f32; 3]; 3],
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub size: [i32; 3],
    pub offset: [i32; 3],
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub(super) struct GradientFog {
    pub start: f32,
    pub end: f32,
    pub falloff: f32,
    pub height_start: f32,
    pub height_end: f32,
    pub vertical_exponent: f32,
    pub color: [f32; 3],
    pub opacity: f32,
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub(super) struct CubemapFog {
    pub start: f32,
    pub end: f32,
    pub falloff: f32,
    pub height_start: f32,
    pub height_width: f32,
    pub height_exponent: f32,
    #[serde(default)]
    pub lod_bias: f32,
    pub opacity: f32,
}

#[derive(Deserialize)]
struct LightmapJson {
    dc: Option<String>,
    #[serde(default)]
    bands: Vec<String>,
    shadows: Option<String>,
}

#[derive(Deserialize)]
struct ProbesJson {
    slices: usize,
    volumes: Vec<ProbeVolume>,
}

#[derive(Deserialize)]
struct LightingJson {
    #[serde(default)]
    exposure: f32,
    lightmap: LightmapJson,
    #[serde(default)]
    lights: Vec<GameLight>,
    probes: Option<ProbesJson>,
    gradient_fog: Option<GradientFog>,
    cubemap_fog: Option<CubemapFog>,
    volumetric_fog: Option<game_fog::VolumetricFog>,
    sky: Option<game_sky::SkyJson>,
    env_maps: Option<game_reflections::EnvMapsJson>,
}

/// CPU texture: RGB half floats or RGBA bytes, rows top-first, `d` slices.
pub(super) struct CpuTex {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) d: usize,
    pub(super) half: Option<Vec<u16>>,
    pub(super) bytes: Option<Vec<u8>>,
}

pub(super) struct GameLightingCpu {
    exposure: f32,
    lights: Vec<GameLight>,
    volumes: Vec<ProbeVolume>,
    dc: Option<CpuTex>,
    band: Option<CpuTex>,
    shadows: Option<CpuTex>,
    atlas: Option<CpuTex>,
    gradient_fog: Option<GradientFog>,
    cubemap_fog: Option<CubemapFog>,
    volumetric_fog: Option<(game_fog::VolumetricFog, CpuTex)>,
    sky: Option<(game_sky::SkyJson, CpuTex)>,
    refl: Option<game_reflections::ReflectionsCpu>,
}

pub(super) struct GameLightingGpu {
    pub exposure: f32,
    pub lights: Vec<GameLight>,
    pub volumes: Vec<ProbeVolume>,
    pub dc_tex: Option<glow::NativeTexture>,
    pub band_tex: Option<glow::NativeTexture>,
    pub shadows_tex: Option<glow::NativeTexture>,
    pub atlas_tex: Option<glow::NativeTexture>,
    pub atlas_dims: [f32; 3],
    pub gradient_fog: Option<GradientFog>,
    pub cubemap_fog: Option<CubemapFog>,
    /// HDR equirect sky, its size: the skybox and the cubemap fog's colour.
    pub sky: Option<game_sky::SkyJson>,
    pub sky_tex: Option<glow::NativeTexture>,
    pub sky_size: [usize; 2],
    pub volumetric_fog: Option<game_fog::VolumetricFog>,
    pub fog_tex: Option<glow::NativeTexture>,
    /// Box projected cubemap reflections.
    pub refl: Option<game_reflections::ReflectionsGpu>,
}

impl GameLightingCpu {
    /// Add runtime lights (the particle effects' own, game_particles.rs).
    pub(super) fn add_lights(&mut self, lights: impl IntoIterator<Item = GameLight>) {
        self.lights.extend(lights);
    }
}

impl GameLightingGpu {
    pub(super) fn sky_parts(&self) -> Option<(&game_sky::SkyJson, glow::NativeTexture, [usize; 2])> {
        Some((self.sky.as_ref()?, self.sky_tex?, self.sky_size))
    }

    pub(super) fn textures(&self) -> impl Iterator<Item = glow::NativeTexture> + '_ {
        let refl = self.refl.as_ref().map(|r| [r.array, r.params]).into_iter().flatten();
        [self.dc_tex, self.band_tex, self.shadows_tex, self.atlas_tex, self.fog_tex, self.sky_tex].into_iter().flatten().chain(refl)
    }
}

/// Path of the map's lighting description, if it was extracted.
pub(super) fn lighting_json(glb: &Path) -> Option<PathBuf> {
    let stem = glb.file_stem()?.to_str()?;
    let p = glb.parent()?.join(format!("{stem}.map_lighting.json"));
    p.is_file().then_some(p)
}

/// Load (and cache) everything for a map; `None` when the map has no baked lighting data.
pub(super) fn load(glb: &Path) -> Option<GameLightingCpu> {
    let json_path = lighting_json(glb)?;
    let j: LightingJson = serde_json::from_str(&std::fs::read_to_string(&json_path).ok()?).ok()?;
    let dir = json_path.parent()?.join("lighting");
    let cache = dir.join("cache");
    let _ = std::fs::create_dir_all(&cache);
    let t0 = std::time::Instant::now();

    let dc = j.lightmap.dc.as_ref().and_then(|f| cached(&cache.join("dc.sofl"), &dir.join(f), || load_exr_rgb(&dir.join(f), LIGHTMAP_MAX)));
    dc.as_ref()?;
    let band = j.lightmap.bands.first().and_then(|f| {
        cached(&cache.join("band.sofl"), &dir.join(f), || load_png_rgba(&dir.join(f), LIGHTMAP_MAX))
    });
    let shadows = j.lightmap.shadows.as_ref().and_then(|f| {
        cached(&cache.join("shadows.sofl"), &dir.join(f), || load_png_rgba(&dir.join(f), LIGHTMAP_MAX))
    });
    let (atlas, volumes) = match j.probes {
        Some(p) if p.slices > 0 => {
            let first = dir.join("probes/env_light_probe_volume_atlas_z000.exr");
            let atlas = cached(&cache.join("probes.sofl"), &first, || {
                load_exr_slices(&dir.join("probes"), "env_light_probe_volume_atlas", p.slices)
            });
            (atlas, p.volumes)
        }
        _ => (None, Vec::new()),
    };
    let volumetric_fog = j.volumetric_fog.and_then(|f| {
        let first = dir.join("fog/fog_irradiance_volume_z000.exr");
        let slices = f.dims[2].max(1);
        let tex = cached(&cache.join("fog.sofl"), &first, || load_exr_slices(&dir.join("fog"), "fog_irradiance_volume", slices))?;
        Some((f, tex))
    });
    let sky = j.sky.and_then(|s| {
        let path = dir.join(&s.file);
        let tex = cached(&cache.join("sky.sofl"), &path, || load_exr_rgb(&path, 4096))?;
        Some((s, tex))
    });
    let refl = j.env_maps.as_ref().and_then(|e| game_reflections::load(e, &dir));
    eprintln!(
        "[game lighting] {}: lightmap {:?} band {} shadows {} probes {} volumes, {} lights ({:.1}s)",
        glb.display(),
        dc.as_ref().map(|t| (t.w, t.h)),
        band.is_some(),
        shadows.is_some(),
        volumes.len(),
        j.lights.len(),
        t0.elapsed().as_secs_f32()
    );
    Some(GameLightingCpu {
        exposure: j.exposure,
        lights: j.lights,
        volumes,
        dc,
        band,
        shadows,
        atlas,
        gradient_fog: j.gradient_fog,
        cubemap_fog: j.cubemap_fog,
        volumetric_fog,
        sky,
        refl,
    })
}

// ---------------------------------------------------------------- cache + decoding

pub(super) fn cached(cache: &Path, source: &Path, build: impl FnOnce() -> Option<CpuTex>) -> Option<CpuTex> {
    let fresh = |c: &Path| -> bool {
        let (Ok(cm), Ok(sm)) = (std::fs::metadata(c), std::fs::metadata(source)) else { return false };
        match (cm.modified(), sm.modified()) {
            (Ok(c), Ok(s)) => c >= s,
            _ => false,
        }
    };
    if fresh(cache) {
        if let Some(t) = read_cache(cache) {
            return Some(t);
        }
    }
    let t = build()?;
    write_cache(cache, &t);
    Some(t)
}

fn read_cache(p: &Path) -> Option<CpuTex> {
    let mut f = std::io::BufReader::new(std::fs::File::open(p).ok()?);
    let mut hdr = [0u8; 21];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..5] != b"SOFL1" {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes(hdr[i..i + 4].try_into().unwrap()) as usize;
    let (w, h, d, fmt) = (u(5), u(9), u(13), u(17));
    let mut raw = Vec::new();
    f.read_to_end(&mut raw).ok()?;
    if fmt == 0 {
        if raw.len() != w * h * d * 3 * 2 {
            return None;
        }
        let half = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(CpuTex { w, h, d, half: Some(half), bytes: None })
    } else {
        (raw.len() == w * h * d * 4).then(|| CpuTex { w, h, d, half: None, bytes: Some(raw) })
    }
}

fn write_cache(p: &Path, t: &CpuTex) {
    let Ok(file) = std::fs::File::create(p) else { return };
    let mut f = std::io::BufWriter::new(file);
    let fmt: u32 = if t.half.is_some() { 0 } else { 1 };
    let mut hdr = Vec::with_capacity(21);
    hdr.extend_from_slice(b"SOFL1");
    for v in [t.w as u32, t.h as u32, t.d as u32, fmt] {
        hdr.extend_from_slice(&v.to_le_bytes());
    }
    let _ = f.write_all(&hdr);
    if let Some(h) = &t.half {
        let bytes: Vec<u8> = h.iter().flat_map(|v| v.to_le_bytes()).collect();
        let _ = f.write_all(&bytes);
    } else if let Some(b) = &t.bytes {
        let _ = f.write_all(b);
    }
}

/// Box filter factor that brings `side` to at most `max`.
fn factor_for(side: usize, max: usize) -> usize {
    let mut f = 1;
    while side / f > max {
        f *= 2;
    }
    f
}

/// HDR RGB image, box-downsampled while decoding so an 8192² lightmap never sits in f32 whole.
pub(super) fn load_exr_rgb(path: &Path, max: usize) -> Option<CpuTex> {
    struct Acc {
        w: usize,
        f: usize,
        sum: Vec<f32>,
    }
    let img = exr::prelude::read_first_rgba_layer_from_file(
        path,
        move |size, _| {
            let f = factor_for(size.width().max(size.height()), max);
            let (w, h) = (size.width() / f, size.height() / f);
            Acc { w, f, sum: vec![0.0; w * h * 3] }
        },
        |acc: &mut Acc, pos, (r, g, b, _a): (f32, f32, f32, f32)| {
            let (x, y) = (pos.x() / acc.f, pos.y() / acc.f);
            if x < acc.w {
                let i = (y * acc.w + x) * 3;
                if i + 2 < acc.sum.len() {
                    acc.sum[i] += r.max(0.0);
                    acc.sum[i + 1] += g.max(0.0);
                    acc.sum[i + 2] += b.max(0.0);
                }
            }
        },
    )
    .map_err(|e| eprintln!("[game lighting] {}: {e}", path.display()))
    .ok()?;
    let acc = img.layer_data.channel_data.pixels;
    let n = (acc.f * acc.f) as f32;
    let h = acc.sum.len() / 3 / acc.w.max(1);
    let half = acc.sum.iter().map(|v| f16::from_f32((v / n).min(65000.0)).to_bits()).collect();
    Some(CpuTex { w: acc.w, h, d: 1, half: Some(half), bytes: None })
}

fn load_png_rgba(path: &Path, max: usize) -> Option<CpuTex> {
    let mut reader = image::ImageReader::open(path).ok()?;
    reader.no_limits();
    let img = reader.decode().ok()?.to_rgba8();
    let (sw, sh) = (img.width() as usize, img.height() as usize);
    let f = factor_for(sw.max(sh), max);
    let (w, h) = (sw / f, sh / f);
    let src = img.as_raw();
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let mut s = 0u32;
                for dy in 0..f {
                    let row = (y * f + dy) * sw;
                    for dx in 0..f {
                        s += src[(row + x * f + dx) * 4 + c] as u32;
                    }
                }
                out[(y * w + x) * 4 + c] = (s / (f * f) as u32) as u8;
            }
        }
    }
    Some(CpuTex { w, h, d: 1, half: None, bytes: Some(out) })
}

/// 3D atlas from Source2Viewer's one EXR per depth slice (`..._z000.exr`).
fn load_exr_slices(dir: &Path, prefix: &str, count: usize) -> Option<CpuTex> {
    let mut data = Vec::new();
    let (mut w, mut h) = (0, 0);
    for z in 0..count {
        let p = dir.join(format!("{prefix}_z{z:03}.exr"));
        let s = load_exr_rgb(&p, usize::MAX)?;
        if z == 0 {
            (w, h) = (s.w, s.h);
            data.reserve(w * h * count * 3);
        } else if (s.w, s.h) != (w, h) {
            return None;
        }
        data.extend_from_slice(s.half.as_ref()?);
    }
    Some(CpuTex { w, h, d: count, half: Some(data), bytes: None })
}

// ---------------------------------------------------------------- GPU

unsafe fn upload_2d(gl: &glow::Context, t: &CpuTex) -> Option<glow::NativeTexture> {
    let tex = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
    if let Some(h) = &t.half {
        let bytes: &[u8] = std::slice::from_raw_parts(h.as_ptr() as *const u8, h.len() * 2);
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, glow::RGB16F as i32, t.w as i32, t.h as i32, 0, glow::RGB, glow::HALF_FLOAT,
            Some(bytes),
        );
    } else if let Some(b) = &t.bytes {
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, glow::RGBA8 as i32, t.w as i32, t.h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE,
            Some(b),
        );
    }
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
    for (k, v) in [
        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
    }
    gl.bind_texture(glow::TEXTURE_2D, None);
    Some(tex)
}

unsafe fn upload_3d(gl: &glow::Context, t: &CpuTex) -> Option<glow::NativeTexture> {
    let h = t.half.as_ref()?;
    let tex = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_3D, Some(tex));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
    let bytes: &[u8] = std::slice::from_raw_parts(h.as_ptr() as *const u8, h.len() * 2);
    gl.tex_image_3d(
        glow::TEXTURE_3D, 0, glow::RGB16F as i32, t.w as i32, t.h as i32, t.d as i32, 0, glow::RGB,
        glow::HALF_FLOAT, Some(bytes),
    );
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
    for (k, v) in [
        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_R, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_3D, k, v as i32);
    }
    gl.bind_texture(glow::TEXTURE_3D, None);
    Some(tex)
}

pub(super) unsafe fn upload(gl: &glow::Context, cpu: GameLightingCpu) -> GameLightingGpu {
    let atlas_dims = cpu.atlas.as_ref().map(|a| [a.w as f32, a.h as f32, a.d as f32]).unwrap_or([1.0; 3]);
    GameLightingGpu {
        exposure: cpu.exposure,
        dc_tex: cpu.dc.as_ref().and_then(|t| upload_2d(gl, t)),
        band_tex: cpu.band.as_ref().and_then(|t| upload_2d(gl, t)),
        shadows_tex: cpu.shadows.as_ref().and_then(|t| upload_2d(gl, t)),
        atlas_tex: cpu.atlas.as_ref().and_then(|t| upload_3d(gl, t)),
        atlas_dims,
        lights: cpu.lights,
        volumes: cpu.volumes,
        gradient_fog: cpu.gradient_fog,
        cubemap_fog: cpu.cubemap_fog,
        sky_size: cpu.sky.as_ref().map_or([0, 0], |(_, t)| [t.w, t.h]),
        sky_tex: cpu.sky.as_ref().and_then(|(_, t)| {
            let tex = upload_2d(gl, t)?;
            game_sky::finish_texture(gl, tex);
            Some(tex)
        }),
        sky: cpu.sky.map(|(s, _)| s),
        fog_tex: cpu.volumetric_fog.as_ref().and_then(|(_, t)| upload_3d(gl, t)),
        volumetric_fog: cpu.volumetric_fog.map(|(f, _)| f),
        refl: cpu.refl.as_ref().filter(|_| game_reflections::supported(gl)).and_then(|r| game_reflections::upload(gl, r)),
    }
}

/// env_gradient_fog / env_cubemap_fog uniforms. Distances and heights are map metres;
/// the shader measures them in map space through `u_map_inv`.
unsafe fn bind_fog(gl: &glow::Context, program: glow::NativeProgram, g: &GameLightingGpu, env_mat: Mat4, scl: f32) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let _ = scl;
    if let Some(l) = loc("u_map_inv") {
        gl.uniform_matrix_4_f32_slice(Some(&l), false, &env_mat.inverse().to_cols_array());
    }
    let off = std::env::var_os("SOF_NO_FOG").is_some();
    let (g0, g1, gc) = match g.gradient_fog.filter(|_| !off) {
        Some(f) => (
            [f.start, f.end, f.falloff, f.opacity],
            [f.height_start, f.height_end, f.vertical_exponent, 1.0],
            f.color,
        ),
        None => ([0.0; 4], [0.0; 4], [0.0; 3]),
    };
    let (c0, c1) = match g.cubemap_fog.filter(|_| !off && g.sky_tex.is_some()) {
        Some(f) => (
            [f.start, f.end, f.falloff, f.opacity],
            [f.height_start, f.height_width, f.height_exponent, f.lod_bias.clamp(0.0, 1.0)],
        ),
        None => ([0.0; 4], [0.0; 4]),
    };
    for (n, v) in [("u_gfog0", g0), ("u_gfog1", g1), ("u_cfog0", c0), ("u_cfog1", c1)] {
        if let Some(l) = loc(n) {
            gl.uniform_4_f32(Some(&l), v[0], v[1], v[2], v[3]);
        }
    }
    if let Some(l) = loc("u_gfog_col") {
        gl.uniform_3_f32(Some(&l), gc[0], gc[1], gc[2]);
    }
}

/// Linear exposure the game applies before its filmic curve.
pub(super) fn exposure_scale(ev: f32) -> f32 {
    (ev + EXPOSURE_BIAS).exp2() * SHADER_EXPOSURE
}

/// Bind the game lighting (or switch it off with `None`) for the mesh program.
/// `env_mat` places the map (uniform scale + Y rotation + translation).
pub(super) unsafe fn bind(gl: &glow::Context, program: glow::NativeProgram, g: Option<&GameLightingGpu>, env_mat: Mat4) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let Some(g) = g else {
        if let Some(l) = loc("u_game_lighting") {
            gl.uniform_1_i32(Some(&l), 0);
        }
        bind_vignette(gl, program, false);
        game_reflections::bind(gl, program, None);
        return;
    };
    bind_vignette(gl, program, true);
    let (scale_v, rot, _) = env_mat.to_scale_rotation_translation();
    let scl = scale_v.x.max(1e-4);
    let rot3 = Mat3::from_quat(rot);
    let exp = exposure_scale(g.exposure);
    if let Some(l) = loc("u_game_lighting") {
        gl.uniform_1_i32(Some(&l), 1);
    }
    if let Some(l) = loc("u_game_debug") {
        static DEBUG: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
        let d = *DEBUG.get_or_init(|| std::env::var("SOF_GAME_DEBUG").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
        gl.uniform_1_i32(Some(&l), d);
    }
    if let Some(l) = loc("u_legacy_light_scale") {
        // Studio lights were tuned for the old ~2.7x exposure; keep their look.
        gl.uniform_1_f32(Some(&l), 2.7 / exp);
    }
    if let Some(l) = loc("u_game_ref") {
        gl.uniform_1_f32(Some(&l), REFERENCE_M * scl);
    }
    if let Some(l) = loc("u_map_rot") {
        gl.uniform_matrix_3_f32_slice(Some(&l), false, &rot3.to_cols_array());
    }
    gl.active_texture(glow::TEXTURE13);
    gl.bind_texture(glow::TEXTURE_2D, g.band_tex);
    if let Some(l) = loc("u_lm_band") {
        gl.uniform_1_i32(Some(&l), 13);
    }
    gl.active_texture(glow::TEXTURE14);
    gl.bind_texture(glow::TEXTURE_3D, g.atlas_tex);
    if let Some(l) = loc("u_probe_atlas") {
        gl.uniform_1_i32(Some(&l), 14);
    }
    game_sky::bind(gl, program, g.sky_parts(), rot3, exp);
    bind_fog(gl, program, g, env_mat, scl);
    game_fog::bind_volumetric(gl, program, g.volumetric_fog.as_ref().zip(g.fog_tex));
    game_reflections::bind(gl, program, g.refl.as_ref());
    if let Some(l) = loc("u_has_band") {
        gl.uniform_1_i32(Some(&l), i32::from(g.band_tex.is_some()));
    }

    // Probe volumes, world space; axes carry 1 / scale so dot products give local metres.
    let n = if g.atlas_tex.is_some() { g.volumes.len().min(MAX_PROBE_VOLUMES) } else { 0 };
    let mut arrs = vec![[0.0f32; MAX_PROBE_VOLUMES * 4]; 8];
    for (i, v) in g.volumes.iter().take(n).enumerate() {
        let o = env_mat.transform_point3(Vec3::from(v.origin));
        let put = |a: &mut [f32; MAX_PROBE_VOLUMES * 4], x: [f32; 4]| a[i * 4..i * 4 + 4].copy_from_slice(&x);
        put(&mut arrs[0], [o.x, o.y, o.z, 1.0 / scl]);
        for k in 0..3 {
            let ax = rot3 * Vec3::from(v.axes[k]);
            put(&mut arrs[1 + k], [ax.x, ax.y, ax.z, 0.0]);
        }
        put(&mut arrs[4], [v.mins[0], v.mins[1], v.mins[2], 0.0]);
        put(&mut arrs[5], [v.maxs[0], v.maxs[1], v.maxs[2], 0.0]);
        put(&mut arrs[6], [v.size[0] as f32, v.size[1] as f32, v.size[2] as f32, 0.0]);
        put(&mut arrs[7], [v.offset[0] as f32, v.offset[1] as f32, v.offset[2] as f32, 0.0]);
    }
    for (name, a) in ["u_probe_origin", "u_probe_ax0", "u_probe_ax1", "u_probe_ax2", "u_probe_min", "u_probe_max", "u_probe_size", "u_probe_off"]
        .iter()
        .zip(&arrs)
    {
        if let Some(l) = loc(name) {
            gl.uniform_4_f32_slice(Some(&l), a);
        }
    }
    if let Some(l) = loc("u_probe_count") {
        gl.uniform_1_i32(Some(&l), n as i32);
    }
    if let Some(l) = loc("u_probe_dims") {
        gl.uniform_3_f32(Some(&l), g.atlas_dims[0], g.atlas_dims[1], g.atlas_dims[2]);
    }

    // Runtime lights.
    let mut a = vec![[0.0f32; MAX_GAME_LIGHTS * 4]; 7];
    let mut count = 0usize;
    let mut fog = [0.0f32; MAX_GAME_LIGHTS];
    let no_lights = std::env::var_os("SOF_NO_GAME_LIGHTS").is_some();
    let only: Option<usize> = std::env::var("SOF_GAME_LIGHT_ONLY").ok().and_then(|v| v.parse().ok());
    for (li, l) in g.lights.iter().enumerate().filter(|(li, _)| !no_lights && only.is_none_or(|o| o == *li)) {
        let _ = li;
        if count >= MAX_GAME_LIGHTS {
            break;
        }
        let i = count;
        let put = |a: &mut [f32; MAX_GAME_LIGHTS * 4], x: [f32; 4]| a[i * 4..i * 4 + 4].copy_from_slice(&x);
        let p = env_mat.transform_point3(Vec3::from(l.pos));
        let d = (rot3 * Vec3::from(l.dir)).normalize_or_zero();
        let s = (rot3 * Vec3::from(l.side)).normalize_or_zero();
        let u = (rot3 * Vec3::from(l.up)).normalize_or_zero();
        let kind = match l.kind.as_str() {
            "omni" => 0.0,
            "barn" => 1.0,
            "sun" => 2.0,
            _ => continue,
        };
        put(&mut a[0], [p.x, p.y, p.z, kind]);
        put(&mut a[1], [d.x, d.y, d.z, l.range * scl]);
        put(&mut a[2], [s.x, s.y, s.z, l.near * scl]);
        put(&mut a[3], [u.x, u.y, u.z, l.skirt.max(1e-3)]);
        put(&mut a[4], [l.color[0], l.color[1], l.color[2], l.shadow_index as f32]);
        if kind == 1.0 {
            put(&mut a[5], [l.half[0] * scl, l.half[1] * scl, l.soft[0], l.soft[1]]);
            put(&mut a[6], [l.shear[0] * scl, l.shear[1] * scl, l.skirt_near, l.exponent]);
        } else {
            let cos_outer = if l.outer_deg >= 179.0 { -2.0 } else { l.outer_deg.to_radians().cos() };
            put(&mut a[5], [cos_outer, l.inner_deg.min(l.outer_deg).to_radians().cos(), l.radius * scl, 0.0]);
        }
        fog[i] = l.fog;
        count += 1;
    }
    if let Some(l) = loc("u_gl_fog") {
        gl.uniform_1_f32_slice(Some(&l), &fog);
    }
    for (name, arr) in ["u_gl_pos", "u_gl_dir", "u_gl_side", "u_gl_up", "u_gl_col", "u_gl_p0", "u_gl_p1"].iter().zip(&a) {
        if let Some(l) = loc(name) {
            gl.uniform_4_f32_slice(Some(&l), arr);
        }
    }
    if let Some(l) = loc("u_gl_count") {
        gl.uniform_1_i32(Some(&l), count as i32);
    }
}

/// The game's vignette (basepostprocess_deadlock.vpost m_vignetteParams, via deadlockrigs
/// addon/look.py), applied to linear colour before the filmic curve.
pub(super) const GAME_VIGNETTE_GLSL: &str = r#"
uniform int u_game_vignette;
uniform vec4 u_game_view;           // viewport x, y, w, h in pixels
float game_vignette() {
    if (u_game_vignette == 0) return 1.0;
    const float STRENGTH = -0.5982;
    const float RADIUS = 0.4386;
    const float ROUNDNESS = 0.2134;
    const float FEATHER = 0.6098;
    float power = 2.0 / (0.25 + 0.75 * ROUNDNESS);
    vec2 c = abs((gl_FragCoord.xy - u_game_view.xy) / max(u_game_view.zw, vec2(1.0)) * 2.0 - 1.0);
    float r = pow(pow(c.x, power) + pow(c.y, power), 1.0 / power);
    float e = clamp((r - RADIUS) / (2.0 * FEATHER), 0.0, 1.0);
    return 1.0 - e * e * (3.0 - 2.0 * e) * min(-STRENGTH, 1.0);
}
"#;

/// Switch the game vignette on or off for `program` (reads the current viewport).
pub(super) unsafe fn bind_vignette(gl: &glow::Context, program: glow::NativeProgram, on: bool) {
    let on = on && std::env::var_os("SOF_NO_VIGNETTE").is_none();
    if let Some(l) = gl.get_uniform_location(program, "u_game_vignette") {
        gl.uniform_1_i32(Some(&l), i32::from(on));
    }
    if on {
        let mut vp = [0i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut vp);
        if let Some(l) = gl.get_uniform_location(program, "u_game_view") {
            gl.uniform_4_f32(Some(&l), vp[0] as f32, vp[1] as f32, vp[2] as f32, vp[3] as f32);
        }
    }
}

/// GLSL for the mesh fragment shader (inserted before `out vec4 frag_color;`).
pub(super) const GAME_LIGHTING_GLSL: &str = r#"
// ---- Game lighting for baked Source 2 maps (viewport3d/game_lighting.rs) ----
uniform int u_game_lighting;        // 1 = baked map lighting + the game's exposure / filmic curve
uniform int u_game_debug;           // SOF_GAME_DEBUG: 1 irradiance, 2 lightmap uv, 3 probes, 4 albedo
uniform float u_legacy_light_scale; // studio (Lights list) lights in game units
uniform float u_game_ref;           // 100 Source units, scaled with the map
uniform mat3 u_map_rot;             // map local -> world rotation
uniform sampler2D u_lm_band;        // packed linear SH band (luminance)
uniform int u_has_band;
uniform sampler3D u_probe_atlas;    // ambient cubes, faces +X +Y +Z -X -Y -Z stacked in depth
uniform vec3 u_probe_dims;
uniform int u_probe_count;
uniform vec4 u_probe_origin[32];    // xyz, w = 1 / map scale
uniform vec4 u_probe_ax0[32];
uniform vec4 u_probe_ax1[32];
uniform vec4 u_probe_ax2[32];
uniform vec4 u_probe_min[32];
uniform vec4 u_probe_max[32];
uniform vec4 u_probe_size[32];
uniform vec4 u_probe_off[32];
uniform int u_gl_count;
uniform vec4 u_gl_pos[24];   // xyz = position (barn: frustum eye), w = kind (0 omni, 1 barn, 2 sun)
uniform vec4 u_gl_dir[24];   // xyz = forward (sun: towards the light), w = range
uniform vec4 u_gl_side[24];  // xyz = barn +Y, w = near
uniform vec4 u_gl_up[24];    // xyz = barn +Z, w = skirt
uniform vec4 u_gl_col[24];   // rgb = linear colour x brightness, w = baked shadow channel (-1 none)
uniform vec4 u_gl_p0[24];    // omni: cos outer (-2 none), cos inner, radius | barn: half x, half y, soft x, soft y
uniform vec4 u_gl_p1[24];    // barn: shear x, shear y, skirt_near, shape exponent
uniform float u_gl_fog[24];  // volumetric fog strength (0 = the light leaves the fog alone)
uniform mat4 u_map_inv;      // world -> map local (metres, Y up)
uniform vec4 u_gfog0;        // env_gradient_fog: start, end, falloff, max opacity (0 = off)
uniform vec4 u_gfog1;        // height start, height end, vertical exponent, on
uniform vec3 u_gfog_col;     // linear colour x strength
uniform vec4 u_cfog0;        // env_cubemap_fog: start, end, falloff, max opacity (0 = off)
uniform vec4 u_cfog1;        // height start, height width, height exponent, lod bias

float game_ss(float x) { x = clamp(x, 0.0, 1.0); return x * x * (3.0 - 2.0 * x); }

// EvaluateLightmapSH / DC for a band direction w (over DC and sqrt 3).
float game_sh_factor(vec3 w, vec3 n) {
    const float SQRT3 = 1.7320508;
    const float ZONAL = 0.0788479;
    float len = length(w);
    vec3 axis = w / max(len, 1e-5);
    float ratio = len * SQRT3;
    float lin = (0.886227 + dot(w, n) * 1.023328 * SQRT3) / 3.14159265;
    float c = dot(axis, n);
    float zonal = ratio * (0.08 + ratio * 0.6) * ZONAL * (3.0 * c * c - 1.0);
    return max(0.0, lin + zonal);
}

vec3 game_lightmap(vec2 uv, vec3 n_world) {
    vec3 n = transpose(u_map_rot) * n_world;
    // Triangles whose lightmap UVs collapse to one point (thin trims, mullions) sit on a texel
    // centre of the full-size map; filtering the downscaled one would bleed the next chart in.
    vec2 lm_size = vec2(textureSize(u_lm_irradiance, 0));
    bool point_uv = max(fwidth(uv).x * lm_size.x, fwidth(uv).y * lm_size.y) < 0.5;
    vec3 dc = point_uv ? texelFetch(u_lm_irradiance, ivec2(uv * lm_size), 0).rgb
                       : texture(u_lm_irradiance, uv).rgb;
    if (u_has_band == 0) return dc * (0.886227 / 3.14159265);
    vec3 u = (point_uv ? texelFetch(u_lm_band, ivec2(uv * vec2(textureSize(u_lm_band, 0))), 0).rgb
                       : texture(u_lm_band, uv).rgb) * 2.0 - 1.0;
    // Source band axes (-u.z, -u.x, u.y) in studio axes (Source y, z, x).
    return dc * game_sh_factor(vec3(-u.x, u.y, -u.z), n);
}

// SampleProbeAmbientCube: first volume (priority order) holding p, else the nearest.
vec3 game_probe(vec3 p, vec3 n) {
    if (u_probe_count == 0) return vec3(0.0);
    int pick = -1;
    vec3 loc = vec3(0.5);
    float best = 1e30;
    int nearest = 0;
    for (int i = 0; i < 32; ++i) {
        if (i >= u_probe_count) break;
        vec3 d = (p - u_probe_origin[i].xyz) * u_probe_origin[i].w;
        vec3 l = vec3(dot(d, u_probe_ax0[i].xyz), dot(d, u_probe_ax1[i].xyz), dot(d, u_probe_ax2[i].xyz));
        vec3 lo = u_probe_min[i].xyz;
        vec3 hi = u_probe_max[i].xyz;
        vec3 nrm = (l - lo) / max(hi - lo, vec3(1e-4));
        if (all(greaterThanEqual(nrm, vec3(0.0))) && all(lessThanEqual(nrm, vec3(1.0)))) {
            pick = i;
            loc = nrm;
            break;
        }
        float dist = length(max(lo - l, vec3(0.0)) + max(l - hi, vec3(0.0)));
        if (dist < best) {
            best = dist;
            nearest = i;
        }
    }
    if (pick < 0) {
        pick = nearest;
        vec3 d = (p - u_probe_origin[pick].xyz) * u_probe_origin[pick].w;
        vec3 l = vec3(dot(d, u_probe_ax0[pick].xyz), dot(d, u_probe_ax1[pick].xyz), dot(d, u_probe_ax2[pick].xyz));
        loc = clamp((l - u_probe_min[pick].xyz) / max(u_probe_max[pick].xyz - u_probe_min[pick].xyz, vec3(1e-4)), 0.0, 1.0);
    }
    vec3 size = max(u_probe_size[pick].xyz, vec3(1.0));
    loc = clamp(loc, 0.5 / size, (size - 0.5) / size);
    vec3 texel = loc * size + u_probe_off[pick].xyz; // texel centres at +0.5 below
    vec3 nl = vec3(dot(n, u_probe_ax0[pick].xyz), dot(n, u_probe_ax1[pick].xyz), dot(n, u_probe_ax2[pick].xyz));
    nl = normalize(nl);
    vec3 w = nl * nl;
    float face_depth = floor(u_probe_dims.z / 6.0);
    vec3 acc = vec3(0.0);
    for (int a = 0; a < 3; ++a) {
        float face = nl[a] > 0.0 ? float(a) : float(a + 3);
        vec3 c = (texel + vec3(0.0, 0.0, face * face_depth)) / u_probe_dims;
        acc += texture(u_probe_atlas, c).rgb * w[a];
    }
    return acc;
}

// How much of a barn's opening lets light through at (u, v) in [-1, 1] (deferred_lighting.vfx).
float game_barn_edge(vec2 uv, vec2 soft, float e) {
    float x = abs(uv.x);
    float y = abs(uv.y);
    if (e <= 0.0) {
        float fx = soft.x > 0.0 ? game_ss((1.0 - x) / soft.x) : (x < 1.0 ? 1.0 : 0.0);
        float fy = soft.y > 0.0 ? game_ss((1.0 - y) / soft.y) : (y < 1.0 ? 1.0 : 0.0);
        return fx * fy;
    }
    x = max(x, 1e-6);
    y = max(y, 1e-6);
    float ax = 1.0 - soft.x;
    float ay = 1.0 - soft.y;
    float outer = pow(pow(x, e) + pow(y, e), -1.0 / e);
    float inner = ax * ay * pow(pow(ay * x, e) + pow(ax * y, e), -1.0 / e);
    if (inner < outer) return game_ss((1.0 - outer) / (inner - outer));
    return outer > 1.0 ? 1.0 : 0.0;
}

// Radiance arriving at p from runtime light i (before N.L); ldir points to the light.
vec3 game_light(int i, vec3 p, out vec3 ldir) {
    vec4 pk = u_gl_pos[i];
    vec3 col = u_gl_col[i].rgb;
    if (pk.w > 1.5) {
        ldir = normalize(u_gl_dir[i].xyz);
        return col;
    }
    vec3 to_l = pk.xyz - p;
    float dist = max(length(to_l), 1e-4);
    ldir = to_l / dist;
    float rng = u_gl_dir[i].w;
    float skirt = u_gl_up[i].w;
    float ref2 = u_game_ref * u_game_ref;
    if (pk.w < 0.5) {
        float fade = game_ss((rng - dist) / max(skirt * rng, 1e-4));
        float r = max(u_gl_p0[i].z, 0.02);
        float atten = ref2 / max(dist * dist, r * r) * fade;
        if (u_gl_p0[i].x > -1.5) {
            float cd = dot(-ldir, u_gl_dir[i].xyz);
            atten *= smoothstep(u_gl_p0[i].x, max(u_gl_p0[i].y, u_gl_p0[i].x + 1e-3), cd);
        }
        return col * atten;
    }
    // Perspective barn from its frustum eye.
    vec3 v = p - pk.xyz;
    float depth = dot(v, u_gl_dir[i].xyz);
    float near = u_gl_side[i].w;
    if (depth <= near) return vec3(0.0);
    float far = near + rng;
    float z = far / max(rng, 1e-4) * (1.0 - near / depth);
    if (z <= 0.0 || z >= 1.0) return vec3(0.0);
    float sn = u_gl_p1[i].z;
    float fade_in = sn > 0.0 ? (near + sn * rng) / (far * sn) : 0.0;
    float fade_out = (near + (1.0 - skirt) * rng) / (near * skirt);
    float f = (fade_in > 0.0 ? game_ss(z * fade_in) : 1.0) * game_ss((1.0 - z) * fade_out);
    vec2 uv = vec2((dot(v, u_gl_side[i].xyz) * near / depth - u_gl_p1[i].x) / max(u_gl_p0[i].x, 1e-5),
                   (dot(v, u_gl_up[i].xyz) * near / depth - u_gl_p1[i].y) / max(u_gl_p0[i].y, 1e-5));
    float edge = game_barn_edge(uv, u_gl_p0[i].zw, u_gl_p1[i].w);
    return col * (ref2 / (dist * dist)) * f * edge;
}

// Baked shadow of stationary light i on a lightmapped surface (1 = lit).
float game_baked_shadow(int i, bool has_lm, vec2 lm_uv) {
    float ch = u_gl_col[i].w;
    if (ch < -0.5 || !has_lm) return 1.0;
    vec4 s = texture(u_lm_shadows, lm_uv);
    float v = ch < 0.5 ? s.r : (ch < 1.5 ? s.g : (ch < 2.5 ? s.b : s.a));
    return 1.0 - v;
}

// deferred_fogging.vfx ramp: clamp((x - start) / (end - start), low, 1) ^ exponent.
float game_fog_ramp(float x, float start, float end, float e, float low) {
    float t = end != start ? (x - start) / (end - start) : 0.0;
    return pow(clamp(t, low, 1.0), e);
}

// env_gradient_fog over linear lit colour, measured in map space.
vec3 game_gradient_fog(vec3 lit, vec3 world_pos) {
    if (u_gfog1.w < 0.5) return lit;
    vec3 p = (u_map_inv * vec4(world_pos, 1.0)).xyz;
    vec3 c = (u_map_inv * vec4(u_cam_pos, 1.0)).xyz;
    float amount = game_fog_ramp(length((p - c).xz), u_gfog0.x, u_gfog0.y, u_gfog0.z, 0.0);
    if (u_gfog1.x != u_gfog1.y) amount *= game_fog_ramp(p.y, u_gfog1.y, u_gfog1.x, u_gfog1.z, 0.0);
    return mix(lit, u_gfog_col, clamp(amount * u_gfog0.w, 0.0, 1.0));
}

// env_cubemap_fog over linear lit colour: fades towards the (blurred) HDR sky in the view direction.
vec3 game_cubemap_fog(vec3 lit, vec3 world_pos) {
    if (u_cfog0.w <= 0.0 || u_sky_par.z < 0.5) return lit;
    vec3 p = (u_map_inv * vec4(world_pos, 1.0)).xyz;
    vec3 c = (u_map_inv * vec4(u_cam_pos, 1.0)).xyz;
    float amount = game_fog_ramp(length(p - c), u_cfog0.x, u_cfog0.y, u_cfog0.z, 1e-4);
    if (u_cfog1.y > 0.0) amount = max(amount, game_fog_ramp(p.y, u_cfog1.x, u_cfog1.x + u_cfog1.y, u_cfog1.z, 1e-4));
    amount = clamp(amount * u_cfog0.w, 0.0, 1.0);
    float lod = clamp(1.0 - amount * u_cfog1.w, 0.0, 1.0) * u_sky_par.w;
    vec3 d = normalize(world_pos - u_cam_pos);
    return mix(lit, game_sky_hdr(d, lod) * u_sky_par.y, amount);
}

"#;
