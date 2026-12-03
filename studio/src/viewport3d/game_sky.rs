//! The map's HDR sky (env_sky's `sky.vfx` SkyTexture, an equirect EXR) for game-lit maps:
//! drawn behind everything with the game's exposure and filmic curve, and used as the
//! env_cubemap_fog colour in linear light before the tonemap.
//!
//! The camera sees `brightnessscale * 2^(g_flBrightnessExposureBias + g_flRenderOnlyExposureBias)`;
//! the cubemap fog samples it without the render-only bias (deadlockrigs map pipeline,
//! tools/map_lighting.py, GPL-3.0-or-later).

use super::glow::{self, HasContext};
use glam::Mat3;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
pub(super) struct SkyJson {
    pub file: String,
    #[serde(default = "white")]
    pub tint: [f32; 3],
    #[serde(default = "one")]
    pub strength: f32,
    #[serde(default = "one")]
    pub render_strength: f32,
}

fn one() -> f32 {
    1.0
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

/// Equirect HDR sky texture unit (the mesh program's cubemap fog and the skybox program).
pub(super) const SKY_UNIT: u32 = 15;

/// Make an uploaded equirect wrap around and mipmap it (the cubemap fog blurs it by lod).
pub(super) unsafe fn finish_texture(gl: &glow::Context, tex: glow::NativeTexture) {
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.generate_mipmap(glow::TEXTURE_2D);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
    gl.bind_texture(glow::TEXTURE_2D, None);
}

/// Bind the sky (or switch it off with `None`). `rot` is the map's rotation, `exposure`
/// the game's linear exposure scale.
pub(super) unsafe fn bind(
    gl: &glow::Context,
    program: glow::NativeProgram,
    sky: Option<(&SkyJson, glow::NativeTexture, [usize; 2])>,
    rot: Mat3,
    exposure: f32,
) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    if let Some(l) = loc("u_game_exposure") {
        gl.uniform_1_f32(Some(&l), exposure);
    }
    gl.active_texture(glow::TEXTURE0 + SKY_UNIT);
    gl.bind_texture(glow::TEXTURE_2D, sky.map(|s| s.1));
    gl.active_texture(glow::TEXTURE0);
    if let Some(l) = loc("u_sky_hdr") {
        gl.uniform_1_i32(Some(&l), SKY_UNIT as i32);
    }
    let par = match sky {
        Some((s, _, [w, _])) => {
            let max_lod = ((w as f32 / 4.0).max(1.0).log2() - 3.0).max(0.0);
            [s.render_strength, s.strength, 1.0, max_lod]
        }
        None => [0.0; 4],
    };
    if let Some(l) = loc("u_sky_par") {
        gl.uniform_4_f32(Some(&l), par[0], par[1], par[2], par[3]);
    }
    let tint = sky.map_or([1.0; 3], |s| s.0.tint);
    if let Some(l) = loc("u_sky_tint") {
        gl.uniform_3_f32(Some(&l), tint[0], tint[1], tint[2]);
    }
    if let Some(l) = loc("u_sky_rot") {
        gl.uniform_matrix_3_f32_slice(Some(&l), false, &rot.to_cols_array());
    }
}

/// GLSL shared by the mesh and skybox programs (after GAME_VIGNETTE_GLSL).
pub(super) const GAME_SKY_GLSL: &str = r#"
// ---- HDR sky + the game's filmic curve (viewport3d/game_sky.rs) ----
uniform float u_game_exposure;      // 2^(ev + ExposureBias) * 2.8
uniform sampler2D u_sky_hdr;        // equirect, linear HDR
uniform vec4 u_sky_par;             // camera strength, cubemap fog strength, on, max lod
uniform vec3 u_sky_tint;
uniform mat3 u_sky_rot;             // map -> world rotation

// Linear sky radiance in world direction d (unscaled), blurred by lod.
vec3 game_sky_hdr(vec3 d, float lod) {
    vec3 m = normalize(transpose(u_sky_rot) * d);
    float u = atan(-m.x, m.z) / 6.2831853 + 0.5;
    float v = 0.5 - asin(clamp(m.y, -1.0, 1.0)) / 3.14159265;
    return textureLod(u_sky_hdr, vec2(u, v), lod).rgb * u_sky_tint;
}

// post_process.vfx: exposure, then the Uncharted 2 style curve normalized to 2^WhitePoint, then sRGB.
vec3 game_tonemap(vec3 lit) {
    const float A = 0.3538;
    const float B = 0.3258;
    const float C = 0.2528;
    const float D = 0.6966;
    const float F = 0.7819;
    const float W = 15.9961; // 2^3.9996
    vec3 x = min(max(lit, vec3(0.0)) * u_game_exposure, vec3(W));
    vec3 cur = (x * (A * x + C * B)) / (x * (A * x + B) + D * F);
    float white = (W * (A * W + C * B)) / (W * (A * W + B) + D * F);
    vec3 lin = clamp(cur / white, 0.0, 1.0);
    vec3 lo = lin * 12.92;
    vec3 hi = 1.055 * pow(lin, vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), lin));
}
"#;
