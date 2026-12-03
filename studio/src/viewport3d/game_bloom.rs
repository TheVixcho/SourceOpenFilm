//! The game's bloom for game-lit maps (post_process.vfx with basepostprocess_deadlock.vpost,
//! constants and blur widths after the deadlockrigs addon/look.py, GPL-3.0-or-later).
//!
//! The mesh shader already wrote display colour (exposure + filmic curve + sRGB), so the
//! post pass inverts the curve to get the exposed light back, takes the unexposed scene
//! where its luminance passes the threshold, blurs it down a mip chain and adds it to the
//! exposed light before re-applying the curve. Materials with g_flOverrideBloomAmount
//! (which skip the threshold in the game) are not told apart here.

use super::glow::{self, HasContext};

pub(super) const STRENGTH: f32 = 0.5;
pub(super) const THRESHOLD: f32 = 1.0;
pub(super) const THRESHOLD_WIDTH: f32 = 0.999;
pub(super) const BLUR_WEIGHTS: [f32; 5] = [0.0, 0.070259, 0.181076, 0.300013, 0.448652];
/// The chain is in pixels of the game's (4K) screenshots.
const REFERENCE_WIDTH: f32 = 3840.0;
const BLUR_VARIANCE: f32 = 1.667;
/// Bloom texture unit in the post program.
pub(super) const UNIT: u32 = 4;

/// Each mip's accumulated Gaussian sigma as a fraction of the image width.
pub(super) fn sigmas() -> [f32; 5] {
    let mut out = [0.0; 5];
    let mut variance = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let texel = 4.0 * 2f32.powi(i as i32);
        variance += BLUR_VARIANCE * texel * texel + 0.5 * (texel / 2.0).powi(2);
        *o = variance.sqrt() / REFERENCE_WIDTH;
    }
    out
}

/// Quarter resolution, mipmapped half-float target for the bright pass.
pub(super) struct BloomTarget {
    pub fbo: glow::NativeFramebuffer,
    pub tex: glow::NativeTexture,
    pub size: (i32, i32),
}

impl BloomTarget {
    pub(super) unsafe fn new(gl: &glow::Context, full: (i32, i32)) -> Option<Self> {
        let size = ((full.0 / 4).max(1), (full.1 / 4).max(1));
        let tex = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA16F as i32, size.0, size.1, 0, glow::RGBA, glow::HALF_FLOAT, None);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.generate_mipmap(glow::TEXTURE_2D);
        let fbo = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, None);
        Some(Self { fbo, tex, size })
    }

    pub(super) unsafe fn delete(&self, gl: &glow::Context) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.tex);
    }
}

/// Uniforms shared by the bright pass and the post pass: exposed scale (2^(ev+bias) * 2.8)
/// and 2^ev (the threshold's exposure).
pub(super) unsafe fn bind_common(gl: &glow::Context, program: glow::NativeProgram, on: bool, exposure: f32, ev_scale: f32) {
    if let Some(l) = gl.get_uniform_location(program, "u_gbloom_par") {
        gl.uniform_4_f32(Some(&l), f32::from(u8::from(on)), exposure, ev_scale, STRENGTH);
    }
    if let Some(l) = gl.get_uniform_location(program, "u_gbloom_sig") {
        let s = sigmas();
        gl.uniform_1_f32_slice(Some(&l), &s);
    }
}

/// Shared GLSL: the filmic curve and its inverse (display <-> curve input).
pub(super) const CURVE_GLSL: &str = r#"
uniform vec4 u_gbloom_par;   // on, exposure scale (incl. 2.8), 2^ev, strength
uniform float u_gbloom_sig[5];
const float GB_A = 0.3538;
const float GB_B = 0.3258;
const float GB_C = 0.2528;
const float GB_DF = 0.6966 * 0.7819;
const float GB_W = 15.9961;
float gb_f(float x) { return x * (GB_A * x + GB_C * GB_B) / (x * (GB_A * x + GB_B) + GB_DF); }
vec3 gb_srgb_to_lin(vec3 c) { return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c)); }
vec3 gb_lin_to_srgb(vec3 l) { return mix(l * 12.92, 1.055 * pow(l, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), l)); }
// Display colour -> curve input (exposed light x 2.8).
vec3 gb_uncurve(vec3 display) {
    vec3 t = clamp(gb_srgb_to_lin(clamp(display, 0.0, 1.0)), 0.0, 0.9995) * gb_f(GB_W);
    vec3 a = GB_A * (1.0 - t);
    vec3 b = GB_B * (GB_C - t);
    vec3 c = -t * GB_DF;
    return min((-b + sqrt(max(b * b - 4.0 * a * c, 0.0))) / (2.0 * a), vec3(GB_W));
}
vec3 gb_curve(vec3 x) {
    x = min(max(x, vec3(0.0)), vec3(GB_W));
    vec3 y = x * (GB_A * x + GB_C * GB_B) / (x * (GB_A * x + GB_B) + GB_DF) / gb_f(GB_W);
    return gb_lin_to_srgb(clamp(y, 0.0, 1.0));
}
"#;

/// Bright pass: unexposed scene times its threshold weight times the strength.
pub(super) const BRIGHT_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
out vec4 frag_color;
// CURVE
void main() {
    vec4 texel = texture(u_tex, v_uv);
    vec3 scene = gb_uncurve(texel.rgb) / u_gbloom_par.y;
    float luma = dot(scene, vec3(0.3, 0.59, 0.11));
    float w = clamp((luma * u_gbloom_par.z - 1.0) / 0.999, 0.0, 1.0);
    // g_flOverrideBloomAmount pixels (alpha = 1 / (1 + amount)) skip the threshold.
    if (texel.a > 0.02 && texel.a < 0.995) w = 1.0 / texel.a - 1.0;
    frag_color = vec4(scene * w * u_gbloom_par.w, 1.0);
}
"#;

/// Post pass GLSL (POST_QUAD_FS): add the blurred chain to the exposed light.
pub(super) const APPLY_GLSL: &str = r#"
uniform sampler2D u_gbloom;
const float GB_WEIGHTS[5] = float[5](0.0, 0.070259, 0.181076, 0.300013, 0.448652);
vec3 game_bloom(vec3 display) {
    vec3 sum = vec3(0.0);
    vec2 base = vec2(textureSize(u_gbloom, 0));
    float aspect = base.x / base.y;
    for (int i = 1; i < 5; ++i) {
        float sig = u_gbloom_sig[i];                    // fraction of the width
        float lod = max(log2(sig * base.x * 0.5), 0.0);
        vec2 r = vec2(sig, sig * aspect);
        vec3 acc = vec3(0.0);
        float wsum = 0.0;
        for (int x = -2; x <= 2; ++x) {
            for (int y = -2; y <= 2; ++y) {
                vec2 o = vec2(x, y) * 0.5;
                float w = exp(-0.5 * dot(o, o) * 4.0);
                acc += textureLod(u_gbloom, v_uv + o * r * 2.0, lod).rgb * w;
                wsum += w;
            }
        }
        sum += acc / wsum * GB_WEIGHTS[i];
    }
    return gb_curve(gb_uncurve(display) + sum * 2.8);
}
"#;
