//! Dynamic shadows for game-lit maps. Stationary lights keep their baked shadow
//! (game_lighting.rs); dynamic lights that cast shadows (the Hideout's moonlight barn)
//! need a shadow map, or they light the room straight through its walls. One perspective
//! map from the barn that matters most at the camera shadows both surfaces and the
//! volumetric fog, which is what draws the moonbeam.

use super::game_lighting::{GameLight, GameLightingGpu};
use super::*;

/// Texture unit of the dynamic light's shadow map (units 0..15 are taken).
pub(super) const SHADOW_UNIT: u32 = 16;

pub(super) struct GameShadow {
    pub vp: Mat4,
    /// Index into the uploaded game lights (u_gl_*).
    pub light: usize,
}

/// Light-space matrix of a barn light's frustum, in world space.
fn barn_matrix(l: &GameLight, env_mat: Mat4) -> Option<Mat4> {
    if l.near <= 0.0 || l.range <= 0.0 {
        return None;
    }
    let (scale, rot, _) = env_mat.to_scale_rotation_translation();
    let scl = scale.x.max(1e-4);
    let rot3 = Mat3::from_quat(rot);
    let eye = env_mat.transform_point3(Vec3::from(l.pos));
    let fwd = (rot3 * Vec3::from(l.dir)).normalize_or_zero();
    let up = (rot3 * Vec3::from(l.up)).normalize_or_zero();
    if fwd == Vec3::ZERO || up == Vec3::ZERO {
        return None;
    }
    let tan_x = ((l.half[0].abs() + l.shear[0].abs()) / l.near * 1.15).max(0.01);
    let tan_y = ((l.half[1].abs() + l.shear[1].abs()) / l.near * 1.15).max(0.01);
    let fovy = (2.0 * tan_y.atan()).min(170f32.to_radians());
    let near = (l.near * scl).max(0.02);
    let far = ((l.near + l.range) * scl).max(near + 0.1);
    let proj = Mat4::perspective_rh_gl(fovy, tan_x / tan_y, near, far);
    Some(proj * Mat4::look_at_rh(eye, eye + fwd, up))
}

/// The dynamic, shadow casting barn that lights the most around the camera.
pub(super) fn pick(g: &GameLightingGpu, env_mat: Mat4, cam: Vec3) -> Option<GameShadow> {
    if std::env::var_os("SOF_NO_GAME_SHADOWS").is_some() {
        return None;
    }
    let scl = env_mat.to_scale_rotation_translation().0.x.max(1e-4);
    let mut best: Option<(f32, GameShadow)> = None;
    // Same order as game_lighting::bind uploads them.
    let uploaded = g.lights.iter().filter(|l| matches!(l.kind.as_str(), "omni" | "barn" | "sun"));
    for (i, l) in uploaded.enumerate().take(game_lighting::MAX_GAME_LIGHTS) {
        if l.kind != "barn" || l.stationary || !l.cast_shadows {
            continue;
        }
        let eye = env_mat.transform_point3(Vec3::from(l.pos));
        let dist = eye.distance(cam);
        if dist > (l.near + l.range) * scl + 30.0 {
            continue;
        }
        let lum = l.color[0] * 0.2126 + l.color[1] * 0.7152 + l.color[2] * 0.0722;
        let score = lum * (1.0 + l.fog) / dist.max(1.0).powi(2);
        if best.as_ref().is_some_and(|(s, _)| *s >= score) {
            continue;
        }
        if let Some(vp) = barn_matrix(l, env_mat) {
            best = Some((score, GameShadow { vp, light: i }));
        }
    }
    best.map(|(_, s)| s)
}

/// Whether the GL context has the texture unit the shadow map uses.
pub(super) unsafe fn supported(gl: &glow::Context) -> bool {
    gl.get_parameter_i32(glow::MAX_TEXTURE_IMAGE_UNITS) > SHADOW_UNIT as i32
}

/// Bind (or switch off) the dynamic light shadow for the mesh program.
pub(super) unsafe fn bind(gl: &glow::Context, program: glow::NativeProgram, s: Option<&GameShadow>, tex: Option<glow::NativeTexture>) {
    let loc = |n: &str| gl.get_uniform_location(program, n);
    let on = s.zip(tex);
    if let Some(l) = loc("u_gl_shadow_light") {
        gl.uniform_1_i32(Some(&l), on.map_or(-1, |(s, _)| s.light as i32));
    }
    let Some((s, t)) = on else { return };
    gl.active_texture(glow::TEXTURE0 + SHADOW_UNIT);
    gl.bind_texture(glow::TEXTURE_2D, Some(t));
    gl.active_texture(glow::TEXTURE0);
    if let Some(l) = loc("u_gl_shadow_map") {
        gl.uniform_1_i32(Some(&l), SHADOW_UNIT as i32);
    }
    if let Some(l) = loc("u_gl_shadow_vp") {
        gl.uniform_matrix_4_f32_slice(Some(&l), false, s.vp.as_ref());
    }
}

/// GLSL inserted after GAME_LIGHTING_GLSL.
pub(super) const GAME_SHADOWS_GLSL: &str = r#"
// ---- Dynamic light shadow for game-lit maps (viewport3d/game_shadows.rs) ----
uniform int u_gl_shadow_light;      // game light index with a shadow map, -1 none
uniform sampler2D u_gl_shadow_map;
uniform mat4 u_gl_shadow_vp;

// 1 = lit. taps: 1 (fog) or 9 (surfaces).
float game_dyn_shadow(int i, vec3 p, bool soft) {
    if (i != u_gl_shadow_light) return 1.0;
    vec4 lp = u_gl_shadow_vp * vec4(p, 1.0);
    if (lp.w <= 1e-4) return 1.0;
    vec3 q = lp.xyz / lp.w * 0.5 + 0.5;
    if (any(lessThan(q, vec3(0.0))) || any(greaterThan(q, vec3(1.0)))) return 1.0;
    float bias = 0.0004;
    if (!soft) return q.z - bias <= texture(u_gl_shadow_map, q.xy).r ? 1.0 : 0.0;
    vec2 texel = 1.0 / vec2(textureSize(u_gl_shadow_map, 0));
    float vis = 0.0;
    for (int x = -1; x <= 1; ++x)
        for (int y = -1; y <= 1; ++y)
            vis += q.z - bias <= texture(u_gl_shadow_map, q.xy + vec2(x, y) * texel * 1.5).r ? 1.0 : 0.0;
    return vis / 9.0;
}
"#;
