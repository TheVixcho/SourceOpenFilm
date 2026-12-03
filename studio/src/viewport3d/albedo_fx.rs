//! The first layer's albedo colour correction and tint of Source 2 map materials
//! (`g_vAlbedoContrastSaturationBrightness1`, `g_vColorTint1`), which the glTF export
//! drops. Applied the way the game's GetCitadelAlbedo / SampleLayer do: correct, then
//! tint by the tint mask, then the vertex paint by the tint mask too. The mask is the
//! colour texture's alpha on environment shaders (through
//! `g_vLayerTintMaskContrastBrightness1`); pbr keeps it in a texture the export lacks,
//! so it is `TextureTintMask`'s constant there (else 1).
//!
//! After the deadlockrigs map pipeline (tools/map_lighting.py `apply_albedo_correction`,
//! `color_correct_matrix`, `color_tint_matrix`; GPL-3.0-or-later).

use super::glow::{self, HasContext};
use serde::Deserialize;
use std::collections::HashMap;

const TINTED_SHADERS: [&str; 3] = ["pbr.vfx", "environment_layer.vfx", "environment_blend.vfx"];
const CORRECTED_EXTRA: &str = "environment_parallax_layered.vfx";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AlbedoFx {
    /// Contrast (around the texture's mean), saturation, brightness.
    pub csb: [f32; 3],
    /// Linear tint colour.
    pub tint: [f32; 3],
    /// 0 multiply, 1 keep luminance, 2 mod2x.
    pub tint_mode: i32,
    /// Tint mask contrast and brightness (environment shaders: from the colour's alpha).
    pub mask_cb: [f32; 2],
    /// Constant mask (pbr), or -1 to read the colour texture's alpha.
    pub mask_const: f32,
    pub mask_tint: bool,
    pub mask_vertex: bool,
}

impl AlbedoFx {
    fn is_identity(&self) -> bool {
        self.csb == [1.0; 3] && (self.tint == [1.0; 3] && self.tint_mode != 2)
    }
}

#[derive(Deserialize, Default)]
struct Vmat {
    #[serde(rename = "ShaderName", default)]
    shader: String,
    #[serde(rename = "IntParams", default)]
    ints: HashMap<String, f64>,
    #[serde(rename = "VectorParams", default)]
    vectors: HashMap<String, Vec<f64>>,
}

#[derive(Deserialize)]
struct Extras {
    vmat: Option<Vmat>,
}

fn srgb_to_linear(c: f64) -> f32 {
    let c = c.clamp(0.0, 1.0);
    (if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }) as f32
}

/// Parse one material's albedo correction; None when it changes nothing.
pub(super) fn from_material(mat: &gltf::Material<'_>) -> Option<AlbedoFx> {
    let raw = mat.extras().as_ref()?;
    let vmat = serde_json::from_str::<Extras>(raw.get()).ok()?.vmat?;
    let shader = vmat.shader.to_ascii_lowercase();
    let tinted = TINTED_SHADERS.contains(&shader.as_str());
    if !tinted && shader != CORRECTED_EXTRA {
        return None;
    }
    let vec3 = |k: &str, d: f64| -> [f64; 3] {
        let v = vmat.vectors.get(k);
        [0, 1, 2].map(|i| v.and_then(|v| v.get(i)).copied().unwrap_or(d))
    };
    let int = |k: &str, d: i64| vmat.ints.get(k).map_or(d, |v| *v as i64);
    let csb = vec3("g_vAlbedoContrastSaturationBrightness1", 1.0).map(|v| v as f32);
    let (tint, tint_mode) = if tinted {
        (vec3("g_vColorTint1", 1.0).map(srgb_to_linear), int("g_nTextureColorTintMode1", 0) as i32)
    } else {
        ([1.0; 3], 0)
    };
    let environment = shader.starts_with("environment_");
    let mask_const = if environment {
        if int("F_ALPHA_TEST", 0) != 0 || int("F_TRANSLUCENT", 0) != 0 {
            1.0
        } else {
            -1.0
        }
    } else {
        vmat.vectors.get("TextureTintMask").and_then(|v| v.first()).map_or(1.0, |v| *v as f32)
    };
    let cb = vmat.vectors.get("g_vLayerTintMaskContrastBrightness1");
    let mask_cb = [
        cb.and_then(|v| v.first()).copied().unwrap_or(1.0) as f32,
        cb.and_then(|v| v.get(1)).copied().unwrap_or(0.0) as f32,
    ];
    let fx = AlbedoFx {
        csb,
        tint,
        tint_mode,
        mask_cb,
        mask_const,
        mask_tint: int("g_bMaskColorTint1", 1) != 0,
        mask_vertex: int("g_bMaskVertexColorTint1", 1) != 0,
    };
    (!fx.is_identity()).then_some(fx)
}

/// Every material's albedo correction, by lowercase material name.
pub(super) fn load_all(doc: &gltf::Document) -> HashMap<String, AlbedoFx> {
    doc.materials()
        .filter_map(|m| Some((m.name()?.to_ascii_lowercase(), from_material(&m)?)))
        .collect()
}

#[derive(Deserialize, Default)]
struct BloomVmat {
    #[serde(rename = "ShaderName", default)]
    shader: String,
    #[serde(rename = "FloatParams", default)]
    floats: HashMap<String, f64>,
}

#[derive(Deserialize)]
struct BloomExtras {
    vmat: Option<BloomVmat>,
}

/// g_flOverrideBloomAmount1 of every material that has one, by lowercase name. The game
/// writes it to the G-buffer and blooms those pixels by colour x amount past the threshold;
/// environment_parallax_layered writes saturate(amount x self-illumination x 0.05) instead,
/// marked here by a negative amount.
pub(super) fn load_bloom(doc: &gltf::Document) -> HashMap<String, f32> {
    doc.materials()
        .filter_map(|m| {
            let raw = m.extras().as_ref()?;
            let v = serde_json::from_str::<BloomExtras>(raw.get()).ok()?.vmat?;
            let amount = v.floats.get("g_flOverrideBloomAmount1").or_else(|| v.floats.get("g_flOverrideBloomAmount")).copied()?;
            if amount <= 0.0 {
                return None;
            }
            let parallax = v.shader.eq_ignore_ascii_case("environment_parallax_layered.vfx");
            Some((m.name()?.to_ascii_lowercase(), if parallax { -amount as f32 } else { amount as f32 }))
        })
        .collect()
}

/// Uniforms for one primitive (identity when `fx` is None).
pub(super) unsafe fn bind(gl: &glow::Context, program: glow::NativeProgram, fx: Option<&AlbedoFx>) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let Some(f) = fx else {
        if let Some(l) = loc("u_afx0") {
            gl.uniform_4_f32(Some(&l), 1.0, 1.0, 1.0, 0.0);
        }
        return;
    };
    if let Some(l) = loc("u_afx0") {
        gl.uniform_4_f32(Some(&l), f.csb[0], f.csb[1], f.csb[2], 1.0);
    }
    if let Some(l) = loc("u_afx1") {
        gl.uniform_4_f32(Some(&l), f.tint[0], f.tint[1], f.tint[2], f.tint_mode as f32);
    }
    if let Some(l) = loc("u_afx2") {
        let flags = f32::from(u8::from(f.mask_tint)) + 2.0 * f32::from(u8::from(f.mask_vertex));
        gl.uniform_4_f32(Some(&l), f.mask_cb[0], f.mask_cb[1], f.mask_const, flags);
    }
}

/// GLSL (inserted before the mesh shader's `out vec4 frag_color;`).
pub(super) const ALBEDO_FX_GLSL: &str = r#"
// ---- Source 2 albedo correction + tint (viewport3d/albedo_fx.rs) ----
uniform vec4 u_afx0;   // contrast, saturation, brightness, on
uniform vec4 u_afx1;   // linear tint rgb, tint mode (0 multiply, 1 keep luminance, 2 mod2x)
uniform float u_bloom_override; // g_flOverrideBloomAmount1 (negative: parallax, x self-illum x 0.05)
uniform vec4 u_afx2;   // mask contrast, mask brightness, constant mask (-1 = colour alpha), flags (1 tint, 2 vertex)

const vec3 AFX_LUM = vec3(0.2125, 0.7154, 0.0721) / length(vec3(0.2125, 0.7154, 0.0721));

// Scale the part of c * LUM across the luminance axis by s and move it by add, the axial part by k.
vec3 afx_lum_space(vec3 c, float s, vec3 add_perp, float k, float add_axial) {
    vec3 w = c * AFX_LUM;
    float a = dot(w, AFX_LUM);
    vec3 p = w - a * AFX_LUM;
    return ((a * k + add_axial) * AFX_LUM + p * s + add_perp) / AFX_LUM;
}

// Opaque game-lit output alpha carrying the bloom override amount to the bloom pass:
// 1 / (1 + amount), so plain surfaces stay at 1.
float game_bloom_alpha(vec3 albedo, vec3 emissive) {
    float amount = u_bloom_override;
    if (amount < 0.0) {
        float illum = dot(emissive, vec3(0.2126, 0.7152, 0.0722)) / max(dot(albedo, vec3(0.2126, 0.7152, 0.0722)), 0.02);
        amount = clamp(-amount * illum * 0.05, 0.0, 1.0);
    }
    return 1.0 / (1.0 + max(amount, 0.0));
}

float afx_mask(float alpha) {
    if (u_afx2.z >= 0.0) return u_afx2.z;
    return clamp((alpha + u_afx2.y - 0.5) * u_afx2.x + 0.5, 0.0, 1.0);
}

// MatrixColorCorrect2 then MatrixColorTint3 by the tint mask, on linear albedo.
vec3 afx_apply(vec3 c, vec3 mean, float mask) {
    c = ((c - mean) * u_afx0.x + mean) * u_afx0.z;
    c = afx_lum_space(c, u_afx0.y, vec3(0.0), 1.0, 0.0);
    vec3 t = u_afx1.rgb;
    vec3 tinted;
    if (u_afx1.w > 1.5) {
        tinted = c * t * 2.0;
    } else if (u_afx1.w > 0.5) {
        float mx = max(t.r, max(t.g, t.b));
        float sat = mx > 0.0 ? (mx - min(t.r, min(t.g, t.b))) / mx : 0.0;
        float keep = 1.0 - sat * sat * 0.85;
        vec3 g = t * AFX_LUM;
        float ga = dot(g, AFX_LUM);
        tinted = afx_lum_space(c, 1.0 - sat, (g - ga * AFX_LUM) * sat, keep, (1.0 - keep) * ga);
    } else {
        tinted = c * t;
    }
    bool mask_tint = mod(u_afx2.w, 2.0) > 0.5;
    return max(mix(c, tinted, mask_tint ? mask : 1.0), vec3(0.0));
}
"#;
