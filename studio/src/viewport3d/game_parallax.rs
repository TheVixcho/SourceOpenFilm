//! Deadlock's `environment_parallax_layered` windows (the Hideout's backdrop city): a facade /
//! glass surface over two interior layers, a shade or curtain and then the room, that sit
//! g_flLayer2Offset and g_flLayer3Offset behind it and glow. Without them every window is a
//! flat decal. Layout after the deadlockrigs map pipeline (tools/map_parallax.py,
//! GPL-3.0-or-later), which follows the game's pixel shader; the recipe comes from
//! scripts/extract/map_parallax.py.
//!
//! Layer 2 reuses the emissive overlay texture (unit 9, its `Color2`); layer 3 and the packed
//! masks (red: facade vs glass, green: shade over the room) get units 17 and 18.

use super::glow::{self, HasContext};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub(super) const LAYER3_UNIT: u32 = 17;
pub(super) const MASK_UNIT: u32 = 18;

#[derive(Deserialize, Clone, Debug, Default)]
struct ParallaxJson {
    layer3_tex: Option<String>,
    mask_tex: Option<String>,
    #[serde(default)]
    offset: [f32; 2],
    #[serde(default = "ones2")]
    angle_limit: [f32; 2],
    #[serde(default)]
    emissive_level: [f32; 2],
    #[serde(default = "white2")]
    emissive_tint: [[f32; 3]; 2],
    #[serde(default = "white2")]
    csb: [[f32; 3]; 2],
    #[serde(default = "white2")]
    mean: [[f32; 3]; 2],
    #[serde(default)]
    vertex_color: [f32; 2],
    #[serde(default)]
    secondary_uv: [u8; 2],
    layer2_tex: Option<String>,
    /// Constant room colour (RGB + glow alpha) when layer 3 has no texture.
    layer3_const: Option<[f32; 4]>,
}

fn ones2() -> [f32; 2] {
    [1.0; 2]
}

fn white2() -> [[f32; 3]; 2] {
    [[1.0; 3]; 2]
}

/// Uniform values of one parallax material.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ParallaxParams {
    /// offset2, offset3 (UV units), angle limit 2, angle limit 3
    geo: [f32; 4],
    /// Per layer: linear emissive tint x 2^level, then the level.
    tint: [[f32; 4]; 2],
    /// Per layer: contrast, saturation, brightness, vertex colour strength.
    csb: [[f32; 4]; 2],
    mean: [[f32; 3]; 2],
    /// Whether layer 3 has a texture.
    has_layer3: bool,
    /// Layers 2 and 3 read the second UV set.
    secondary: [bool; 2],
    /// Room colour (sRGB) and glow alpha without a layer 3 texture.
    room_const: [f32; 4],
}

impl ParallaxParams {
    pub(super) fn uses_uv2(&self) -> bool {
        self.secondary[0] || self.secondary[1]
    }
}

/// A parallax material on the CPU: sidecar image indices plus its parameters.
#[derive(Clone, Debug)]
pub(super) struct ParallaxCpu {
    pub layer3_img: Option<usize>,
    pub mask_img: Option<usize>,
    pub params: ParallaxParams,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ParallaxGpu {
    pub layer3: Option<glow::NativeTexture>,
    pub mask: Option<glow::NativeTexture>,
    pub params: ParallaxParams,
}

/// The recipe's `parallax` entry; images go through `queue` (path, max size) -> image index.
pub(super) fn from_recipe(
    val: &serde_json::Value,
    base_dir: &Path,
    queue: &mut impl FnMut(PathBuf, u32) -> Option<usize>,
) -> Option<ParallaxCpu> {
    if std::env::var_os("SOF_NO_PARALLAX").is_some() {
        return None;
    }
    let j: ParallaxJson = serde_json::from_value(val.get("parallax")?.clone()).ok()?;
    let layer3_img = j.layer3_tex.as_deref().and_then(|t| queue(base_dir.join(t), 1024));
    let mask_img = j.mask_tex.as_deref().and_then(|t| queue(base_dir.join(t), 1024));
    let layer = |n: usize| {
        let t = j.emissive_tint[n];
        let c = j.csb[n];
        ([t[0], t[1], t[2], j.emissive_level[n]], [c[0], c[1], c[2], j.vertex_color[n]])
    };
    let (t2, c2) = layer(0);
    let (t3, c3) = layer(1);
    Some(ParallaxCpu {
        layer3_img,
        mask_img,
        params: ParallaxParams {
            geo: [j.offset[0], j.offset[1], j.angle_limit[0], j.angle_limit[1]],
            tint: [t2, t3],
            csb: [c2, c3],
            mean: j.mean,
            has_layer3: layer3_img.is_some(),
            secondary: [
                j.secondary_uv[0] != 0 && j.layer2_tex.is_some(),
                j.secondary_uv[1] != 0 && j.layer3_tex.is_some(),
            ],
            room_const: j.layer3_const.unwrap_or([0.0; 4]),
        },
    })
}

/// Whether the GL context has the units the layers use.
pub(super) unsafe fn supported(gl: &glow::Context) -> bool {
    gl.get_parameter_i32(glow::MAX_TEXTURE_IMAGE_UNITS) > MASK_UNIT as i32
}

/// Bind (or switch off) one primitive's parallax layers.
pub(super) unsafe fn bind(gl: &glow::Context, program: glow::NativeProgram, p: Option<&ParallaxGpu>, black: glow::NativeTexture) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    if let Some(l) = loc("u_par_on") {
        gl.uniform_1_i32(Some(&l), i32::from(p.is_some()));
    }
    let Some(p) = p else { return };
    gl.active_texture(glow::TEXTURE0 + LAYER3_UNIT);
    gl.bind_texture(glow::TEXTURE_2D, Some(p.layer3.unwrap_or(black)));
    gl.active_texture(glow::TEXTURE0 + MASK_UNIT);
    gl.bind_texture(glow::TEXTURE_2D, p.mask.or(Some(black)));
    gl.active_texture(glow::TEXTURE0);
    if let Some(l) = loc("u_par_layer3") {
        gl.uniform_1_i32(Some(&l), LAYER3_UNIT as i32);
    }
    if let Some(l) = loc("u_par_mask") {
        gl.uniform_1_i32(Some(&l), MASK_UNIT as i32);
    }
    let q = &p.params;
    let v4 = |n: &str, v: [f32; 4]| {
        if let Some(l) = loc(n) {
            gl.uniform_4_f32(Some(&l), v[0], v[1], v[2], v[3]);
        }
    };
    v4("u_par_geo", q.geo);
    v4("u_par_tint2", q.tint[0]);
    v4("u_par_tint3", q.tint[1]);
    v4("u_par_csb2", q.csb[0]);
    v4("u_par_csb3", q.csb[1]);
    let m = q.mean;
    v4("u_par_mean2", [m[0][0], m[0][1], m[0][2], 1.0]);
    v4("u_par_mean3", [m[1][0], m[1][1], m[1][2], if q.has_layer3 { 1.0 } else { 0.0 }]);
    v4("u_par_room_const", q.room_const);
    let sel = |b: bool| if b { 1.0 } else { 0.0 };
    v4("u_par_uvsel", [sel(q.secondary[0]), sel(q.secondary[1]), 0.0, 0.0]);
    // Without a mask texture the surface is all glass (black = 0 in both channels).
    if let Some(l) = loc("u_par_has_mask") {
        gl.uniform_1_f32(Some(&l), if p.mask.is_some() { 1.0 } else { 0.0 });
    }
}

/// GLSL inserted before the mesh shader's main body (needs u_emissive_overlay_tex).
pub(super) const GAME_PARALLAX_GLSL: &str = r#"
// ---- environment_parallax_layered windows (viewport3d/game_parallax.rs) ----
uniform int u_par_on;
uniform sampler2D u_par_layer3;
uniform sampler2D u_par_mask;      // r: facade (1) / glass (0), g: shade over the room
uniform float u_par_has_mask;
uniform vec4 u_par_geo;            // offset2, offset3 (UV), view angle limit 2, 3
uniform vec4 u_par_tint2;          // linear tint x 2^level, level
uniform vec4 u_par_tint3;
uniform vec4 u_par_csb2;           // contrast, saturation, brightness, vertex colour strength
uniform vec4 u_par_csb3;
uniform vec4 u_par_mean2;          // texture mean (contrast pivot)
uniform vec4 u_par_mean3;          // w: layer 3 present
uniform vec4 u_par_room_const;     // room colour (sRGB) + glow alpha without a layer 3 texture
uniform vec4 u_par_uvsel;          // x, y: layer 2 / 3 on the second UV set

// The layer's UV moved back along the view ray, its tangent-space slope clamped to the limit.
vec2 par_uv(vec2 uv, vec3 t, vec3 b, vec3 n, vec3 to_eye, float depth, float limit) {
    vec2 slope = clamp(vec2(dot(to_eye, t), dot(to_eye, b)), -limit, limit);
    return uv - slope * depth / max(dot(to_eye, n), 0.05);
}

// VfxEvalFunctions.MatrixColorCorrect2: contrast around the mean, brightness, saturation.
vec3 par_csb(vec3 c, vec4 csb, vec3 mean) {
    c = ((c - mean) * csb.x + mean) * csb.z;
    float l = dot(c, vec3(0.2126, 0.7152, 0.0722));
    return max(mix(vec3(l), c, csb.y), vec3(0.0));
}

// Composite the facade albedo with the shade and room layers. Returns the new albedo and
// writes the self-illumination amount (the lighting adds albedo x amount).
// Unit tangent and bitangent of a UV set from screen derivatives.
void par_frame(vec2 uv, vec3 p, vec3 n, out vec3 t, out vec3 b) {
    vec3 dp1 = dFdx(p), dp2 = dFdy(p);
    vec2 duv1 = dFdx(uv), duv2 = dFdy(uv);
    vec3 p2 = cross(dp2, n), p1 = cross(n, dp1);
    t = p2 * duv1.x + p1 * duv2.x;
    b = p2 * duv1.y + p1 * duv2.y;
    t = t / max(length(t), 1e-12);
    b = b / max(length(b), 1e-12);
}

vec3 game_parallax(vec3 albedo, vec3 paint, vec2 uv, vec2 uv_b, vec3 p, vec3 n, vec3 to_eye, out float amount) {
    vec3 ta, ba, tb, bb;
    par_frame(uv, p, n, ta, ba);
    par_frame(uv_b, p, n, tb, bb);
    bool s2 = u_par_uvsel.x > 0.5, s3 = u_par_uvsel.y > 0.5;
    vec2 base2 = s2 ? uv_b : uv, base3 = s3 ? uv_b : uv;
    vec2 uv2 = par_uv(base2, s2 ? tb : ta, s2 ? bb : ba, n, to_eye, u_par_geo.x, u_par_geo.z);
    vec2 uv3 = par_uv(base3, s3 ? tb : ta, s3 ? bb : ba, n, to_eye, u_par_geo.y, u_par_geo.w);
    // Mip by the surface UV: the parallax shift jumps between neighbours at grazing angles.
    vec2 gx = dFdx(uv), gy = dFdy(uv);
    vec2 gx2 = s2 ? dFdx(uv_b) : gx, gy2 = s2 ? dFdy(uv_b) : gy;
    vec2 gx3 = s3 ? dFdx(uv_b) : gx, gy3 = s3 ? dFdy(uv_b) : gy;

    vec4 s = textureGrad(u_emissive_overlay_tex, uv2, gx2, gy2);
    vec3 shade = par_csb(pow(max(s.rgb, vec3(0.0)), vec3(2.2)), u_par_csb2, u_par_mean2.rgb);
    shade = mix(shade, shade * paint, u_par_csb2.w);
    vec4 r = u_par_mean3.w > 0.5 ? textureGrad(u_par_layer3, uv3, gx3, gy3) : u_par_room_const;
    vec3 room = par_csb(pow(max(r.rgb, vec3(0.0)), vec3(2.2)), u_par_csb3, u_par_mean3.rgb);
    room = mix(room, room * paint, u_par_csb3.w);
    float room_a = r.a;

    float facade = u_par_has_mask > 0.5 ? textureGrad(u_par_mask, uv, gx, gy).r : 0.0;
    float cover = u_par_has_mask > 0.5 ? textureGrad(u_par_mask, uv2, gx2, gy2).g : 0.0;
    float through = 1.0 - facade;
    float room_seen = through * (1.0 - cover);
    const vec3 LUM = vec3(0.2126, 0.7152, 0.0722);
    float glow2 = s.a * through * u_par_tint2.w * dot(u_par_tint2.rgb, LUM);
    float glow3 = room_a * (1.0 - cover) * u_par_tint3.w * dot(u_par_tint3.rgb, LUM);

    vec3 c = mix(mix(room, shade, cover), albedo, facade);
    c = mix(c, c * u_par_tint2.rgb, (1.0 - room_seen) * min(glow2, 1.0));
    c = mix(c, c * u_par_tint3.rgb, room_seen * min(glow3, 1.0));
    amount = mix(through * glow2, glow3, room_seen);
    return c;
}
"#;
