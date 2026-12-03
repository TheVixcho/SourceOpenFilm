//! Deadlock's volumetric fog (`env_volumetric_fog_controller` + `env_volumetric_fog_volume`)
//! for game-lit maps, ray-marched per pixel in the mesh shader.
//!
//! The game fills camera froxels with a density, the largest of every fog volume's
//! `saturate(edge ^ falloff * strength)` (edge 1 at the centre, 0 at the faces), and an
//! in-scatter colour: the map compiler's baked fog irradiance volume times the controller's
//! indirect strength and tint. Emission and absorption are integrated along the view ray,
//! faded in near the camera. Constants follow the deadlockrigs map pipeline
//! (tools/deadlock_bridge/blender/volumetric_fog.py, GPL-3.0-or-later).

use super::*;
use serde::Deserialize;

/// Fog volumes passed to the shader.
pub(super) const MAX_FOG_VOLUMES: usize = 16;
/// VolumetricFog.ScatteringScale (fog strength -> extinction per inch) times the deadlockrigs
/// fit to Hideout screenshots (tools/map_fog.py), for the baked irradiance. SOF_VFOG_SCALE overrides.
const SCATTERING_PER_INCH: f32 = 0.0022 * 0.2;
/// Fog lights' in-scatter scale, fitted to Hideout screenshots (the green haze of
/// `playButtonFogandLight` around the seance table, the moonlight shaft). SOF_VFOG_LIGHT overrides.
const FOG_LIGHT_SCALE: f32 = 3.0;

#[derive(Deserialize, Clone, Debug)]
pub(super) struct FogVolume {
    pub origin: [f32; 3],
    /// Local forward, left, up in studio axes.
    pub axes: [[f32; 3]; 3],
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub strength: f32,
    pub exponent: f32,
    #[serde(default)]
    pub sphere: bool,
    #[serde(default = "one")]
    pub indirect: f32,
    #[serde(default = "white")]
    pub tint: [f32; 3],
}

fn one() -> f32 {
    1.0
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

#[derive(Deserialize, Clone, Debug)]
pub(super) struct VolumetricFog {
    /// Controller box in Source axis order (x, y, z), metres.
    pub src_mins: [f32; 3],
    pub src_maxs: [f32; 3],
    pub dims: [usize; 3],
    pub strength: f32,
    pub indirect: f32,
    pub tint: [f32; 3],
    pub draw_distance: f32,
    pub fade_in: [f32; 2],
    pub volumes: Vec<FogVolume>,
}

/// Bind the volumetric fog uniforms (map space; `u_map_inv` is set by the game lighting).
pub(super) unsafe fn bind_volumetric(
    gl: &glow::Context,
    program: glow::NativeProgram,
    fog: Option<(&VolumetricFog, glow::NativeTexture)>,
) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let fog = fog.filter(|_| std::env::var_os("SOF_NO_FOG").is_none() && std::env::var_os("SOF_NO_VFOG").is_none());
    let Some((f, tex)) = fog else {
        if let Some(l) = loc("u_vfog_count") {
            gl.uniform_1_i32(Some(&l), 0);
        }
        return;
    };
    gl.active_texture(glow::TEXTURE11);
    gl.bind_texture(glow::TEXTURE_3D, Some(tex));
    gl.active_texture(glow::TEXTURE0);
    if let Some(l) = loc("u_vfog_irr") {
        gl.uniform_1_i32(Some(&l), 11);
    }
    // Source (x, y, z) -> studio (y, z, x).
    let s = |v: [f32; 3]| [v[1], v[2], v[0]];
    let (lo, hi) = (s(f.src_mins), s(f.src_maxs));
    if let Some(l) = loc("u_vfog_min") {
        gl.uniform_3_f32(Some(&l), lo[0], lo[1], lo[2]);
    }
    if let Some(l) = loc("u_vfog_max") {
        gl.uniform_3_f32(Some(&l), hi[0], hi[1], hi[2]);
    }
    let inscatter = f.tint.map(|t| t * f.indirect);
    if let Some(l) = loc("u_vfog_col") {
        gl.uniform_3_f32(Some(&l), inscatter[0], inscatter[1], inscatter[2]);
    }
    if let Some(l) = loc("u_vfog_par") {
        let per_inch = std::env::var("SOF_VFOG_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(SCATTERING_PER_INCH);
        let sigma = per_inch / 0.0254 * f.strength;
        // A negative fade start counts back from the end.
        let (mut a, b) = (f.fade_in[0], f.fade_in[1]);
        if a < 0.0 {
            a += b;
        }
        gl.uniform_4_f32(Some(&l), sigma, a, b.max(a + 0.0254), f.draw_distance.max(1.0));
    }
    if let Some(l) = loc("u_vfog_light") {
        let k = std::env::var("SOF_VFOG_LIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(FOG_LIGHT_SCALE);
        gl.uniform_1_f32(Some(&l), k);
    }
    // Each volume as world(map) -> 0..1 box rows.
    let n = f.volumes.len().min(MAX_FOG_VOLUMES);
    let mut rows = vec![[0.0f32; MAX_FOG_VOLUMES * 4]; 5];
    for (i, v) in f.volumes.iter().take(n).enumerate() {
        let o = Vec3::from(v.origin);
        for k in 0..3 {
            let a = Vec3::from(v.axes[k]).normalize_or_zero();
            let size = (v.maxs[k] - v.mins[k]).max(1e-3);
            let c = a / size;
            let w = (-o.dot(a) - v.mins[k]) / size;
            rows[k][i * 4..i * 4 + 4].copy_from_slice(&[c.x, c.y, c.z, w]);
        }
        rows[3][i * 4..i * 4 + 4].copy_from_slice(&[v.strength, v.exponent.max(1e-3), f32::from(u8::from(v.sphere)), 0.0]);
        let t = v.tint.map(|c| c * v.indirect);
        rows[4][i * 4..i * 4 + 4].copy_from_slice(&[t[0], t[1], t[2], 0.0]);
    }
    for (name, a) in ["u_vfog_r0", "u_vfog_r1", "u_vfog_r2", "u_vfog_p", "u_vfog_t"].iter().zip(&rows) {
        if let Some(l) = loc(name) {
            gl.uniform_4_f32_slice(Some(&l), a);
        }
    }
    if let Some(l) = loc("u_vfog_count") {
        gl.uniform_1_i32(Some(&l), n as i32);
    }
}

/// GLSL inserted after the game lighting GLSL.
pub(super) const GAME_FOG_GLSL: &str = r#"
// ---- Volumetric fog for game-lit maps (viewport3d/game_fog.rs) ----
uniform int u_vfog_count;
uniform sampler3D u_vfog_irr;   // baked fog irradiance over the controller box
uniform vec3 u_vfog_min;        // controller box, map space
uniform vec3 u_vfog_max;
uniform vec3 u_vfog_col;        // indirect strength x tint
uniform vec4 u_vfog_par;        // sigma per metre, fade-in start, fade-in end, draw distance
uniform float u_vfog_light;     // fog light in-scatter scale
uniform vec4 u_vfog_r0[16];
uniform vec4 u_vfog_r1[16];
uniform vec4 u_vfog_r2[16];
uniform vec4 u_vfog_p[16];      // strength, falloff exponent, sphere
uniform vec4 u_vfog_t[16];      // rgb = tint x indirect strength of the volume

// Largest volume density at p (map space); `light` gets the winning volume's tint.
float game_vfog_density(vec3 p, out vec3 light) {
    float d = 0.0;
    light = vec3(1.0);
    for (int i = 0; i < u_vfog_count; ++i) {
        vec4 q = vec4(p, 1.0);
        vec3 t = vec3(dot(q, u_vfog_r0[i]), dot(q, u_vfog_r1[i]), dot(q, u_vfog_r2[i]));
        if (any(lessThan(t, vec3(0.0))) || any(greaterThan(t, vec3(1.0)))) continue;
        vec3 c = abs(t * 2.0 - 1.0);
        float edge = clamp(1.0 - (u_vfog_p[i].z > 0.5 ? length(c) : max(c.x, max(c.y, c.z))), 0.0, 1.0);
        float v = pow(edge, u_vfog_p[i].y) * u_vfog_p[i].x;
        if (v > d) {
            d = v;
            light = u_vfog_t[i].rgb;
        }
    }
    // GetFogDensity never goes below 0.001 inside the fog
    return d > 0.0 ? clamp(d, 0.001, 1.0) : 0.0;
}

vec3 game_vfog_irradiance(vec3 p) {
    vec3 size = max(u_vfog_max - u_vfog_min, vec3(1e-3));
    vec3 t = (p - u_vfog_min) / size;
    // texture axes: width = Source x (studio z), rows = Source y (studio x), slices = Source z (studio y)
    return texture(u_vfog_irr, vec3(t.z, t.x, t.y)).rgb;
}

// Emission + absorption along the camera ray to the surface, in map space.
vec3 game_volumetric_fog(vec3 lit, vec3 world_pos) {
    if (u_vfog_count <= 0) return lit;
    vec3 p = (u_map_inv * vec4(world_pos, 1.0)).xyz;
    vec3 c = (u_map_inv * vec4(u_cam_pos, 1.0)).xyz;
    vec3 rd = p - c;
    float len = length(rd);
    if (len < 1e-4) return lit;
    rd /= len;
    vec3 inv = 1.0 / (rd + vec3(equal(rd, vec3(0.0))) * 1e-6);
    vec3 ta = (u_vfog_min - c) * inv;
    vec3 tb = (u_vfog_max - c) * inv;
    vec3 tmin = min(ta, tb);
    vec3 tmax = max(ta, tb);
    float t0 = max(max(max(tmin.x, tmin.y), tmin.z), u_vfog_par.y);
    // the froxels stop at the draw distance
    float t1 = min(min(min(tmax.x, tmax.y), tmax.z), min(len, u_vfog_par.w));
    if (t1 <= t0) return lit;
    const int STEPS = 32;
    float dt = (t1 - t0) / float(STEPS);
    float jitter = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    float trans = 1.0;
    vec3 acc = vec3(0.0);
    for (int s = 0; s < STEPS; ++s) {
        float t = t0 + (float(s) + jitter) * dt;
        vec3 q = c + rd * t;
        vec3 vol_light;
        float dens = game_vfog_density(q, vol_light);
        if (dens <= 0.0) continue;
        float fade = clamp((t - u_vfog_par.y) / (u_vfog_par.z - u_vfog_par.y), 0.0, 1.0);
        float sigma = dens * fade * u_vfog_par.x;
        float a = exp(-sigma * dt);
        vec3 inscatter = game_vfog_irradiance(q) * vol_light * u_vfog_col;
        // Lights with fog on add colour x attenuation x fog strength (no phase function).
        vec3 qw = mix(u_cam_pos, world_pos, t / len);
        for (int i = 0; i < u_gl_count; ++i) {
            if (u_gl_fog[i] <= 0.0) continue;
            vec3 ld;
            inscatter += game_light(i, qw, ld) * u_gl_fog[i] * u_vfog_light * game_dyn_shadow(i, qw, false);
        }
        acc += trans * (1.0 - a) * inscatter;
        trans *= a;
        if (trans < 0.01) break;
    }
    return lit * trans + acc;
}

// Fogged and tonemapped output colour.
vec3 game_finish(vec3 lit, vec3 world_pos) {
    vec3 l = game_cubemap_fog(game_gradient_fog(lit, world_pos), world_pos);
    l = game_volumetric_fog(l, world_pos);
    return game_tonemap(l * game_vignette());
}
"#;
