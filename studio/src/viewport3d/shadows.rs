//! Shadow casting for the multi-channel scene: characters/props (skinned or
//! static) are drawn into the sun shadow map, plus a second perspective shadow
//! map from one "key" point light (`SceneLight::cast_shadows`) so interiors lit
//! by lamps — like the `dl_hideout` lobby — get real character shadows.

use super::*;

pub(super) const SHADOW_RES: i32 = 1536;

impl ViewportRenderer {
    pub(super) unsafe fn create_shadow_target(gl: &glow::Context) -> Option<(glow::NativeFramebuffer, glow::NativeTexture)> {
        let fbo = gl.create_framebuffer().ok()?;
        let tex = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::DEPTH_COMPONENT24 as i32,
            SHADOW_RES,
            SHADOW_RES,
            0,
            glow::DEPTH_COMPONENT,
            glow::UNSIGNED_INT,
            None,
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_BORDER as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_BORDER as i32);
        gl.tex_parameter_f32_slice(glow::TEXTURE_2D, glow::TEXTURE_BORDER_COLOR, &[1.0, 1.0, 1.0, 1.0]);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::TEXTURE_2D, Some(tex), 0);
        gl.draw_buffer(glow::NONE);
        gl.read_buffer(glow::NONE);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        Some((fbo, tex))
    }

    pub(super) fn ensure_key_shadow_fbo(&mut self, gl: &glow::Context) -> Option<(glow::NativeFramebuffer, glow::NativeTexture)> {
        if let (Some(f), Some(t)) = (self.key_shadow_fbo, self.key_shadow_tex) {
            return Some((f, t));
        }
        let (f, t) = unsafe { Self::create_shadow_target(gl)? };
        self.key_shadow_fbo = Some(f);
        self.key_shadow_tex = Some(t);
        Some((f, t))
    }

    /// The key shadow light: first enabled custom POINT light flagged
    /// `cast_shadows`, with its index in the shader light array (custom lights
    /// are uploaded first, enabled ones only).
    pub(super) fn pick_key_shadow_light(lights: &[SceneLight]) -> Option<(usize, SceneLight)> {
        lights
            .iter()
            .filter(|l| l.enabled)
            .take(MAX_SCENE_LIGHTS)
            .enumerate()
            .find(|(_, l)| l.cast_shadows && l.kind == LightKind::Point)
            .map(|(i, l)| (i, l.clone()))
    }

    /// Perspective light-space matrix from a point light aimed at `target`.
    pub(super) fn key_light_matrix(light: &SceneLight, target: Vec3) -> Mat4 {
        let pos = Vec3::from(light.pos);
        let mut look = target - pos;
        if look.length_squared() < 0.01 {
            look = Vec3::new(0.0, -1.0, 0.0);
        }
        let up = if look.normalize().y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
        let far = (light.range.max(2.0) * 1.25).max(look.length() * 2.0);
        let proj = Mat4::perspective_rh_gl(118f32.to_radians(), 1.0, 0.15, far);
        proj * Mat4::look_at_rh(pos, pos + look, up)
    }

    /// Draw every visible channel (using last frame's pose) into the bound shadow map.
    pub(super) unsafe fn draw_channel_shadow_casters(&self, gl: &glow::Context, channels: &[ChannelRenderState], show_alt: bool) {
        let prog = self.shadow_program;
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.joint_tex));
        if let Some(loc) = gl.get_uniform_location(prog, "u_joint_tex") {
            gl.uniform_1_i32(Some(&loc), 1);
        }
        gl.active_texture(glow::TEXTURE0);
        for ch in channels.iter().filter(|c| c.visible) {
            let Some(sc) = self.editor_channel_scenes.get(&ch.id).and_then(|e| e.scene.as_ref()) else {
                continue;
            };
            let Some((ch_matrix, world)) = self.last_channel_world.get(&ch.id) else {
                continue;
            };
            for prim in &sc.primitives {
                if prim.alpha_mode == 2
                    || prim.is_glass
                    || ch.hidden_parts.contains(&prim.part_id)
                    || (prim.default_hidden && !show_alt)
                {
                    continue;
                }
                let skinned = prim.skin_idx.is_some() && !world.is_empty();
                if let Some(si) = prim.skin_idx.filter(|_| skinned) {
                    gl.active_texture(glow::TEXTURE1);
                    upload_skin_texture(gl, self.joint_tex, &sc.skins[si], world);
                    gl.active_texture(glow::TEXTURE0);
                }
                if let Some(loc) = gl.get_uniform_location(prog, "u_is_skinned") {
                    gl.uniform_1_i32(Some(&loc), skinned as i32);
                }
                let m = if prim.is_baked_world || world.is_empty() {
                    *ch_matrix
                } else {
                    world.get(prim.node_idx).copied().unwrap_or(*ch_matrix)
                };
                if let Some(loc) = gl.get_uniform_location(prog, "u_model") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
                }
                gl.bind_vertex_array(Some(prim.vao));
                gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
            }
        }
        if let Some(loc) = gl.get_uniform_location(prog, "u_is_skinned") {
            gl.uniform_1_i32(Some(&loc), 0);
        }
    }

    /// Static environment primitives into the bound shadow map.
    pub(super) unsafe fn draw_env_shadow_casters(&self, gl: &glow::Context, env_mat: Mat4) {
        let Some(ref env) = self.env_scene else { return };
        let prog = self.shadow_program;
        if let Some(loc) = gl.get_uniform_location(prog, "u_is_skinned") {
            gl.uniform_1_i32(Some(&loc), 0);
        }
        for prim in &env.primitives {
            if prim.alpha_mode == 2 || prim.is_glass {
                continue;
            }
            let m = if prim.is_baked_world { env_mat } else { env_mat * env.static_world_mats[prim.node_idx] };
            if let Some(loc) = gl.get_uniform_location(prog, "u_model") {
                gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
            }
            gl.bind_vertex_array(Some(prim.vao));
            gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
        }
    }

    pub(super) unsafe fn upload_key_shadow_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        key: Option<(Mat4, usize)>,
        tex: Option<glow::NativeTexture>,
    ) {
        match (key, tex) {
            (Some((m, idx)), Some(t)) => {
                gl.active_texture(glow::TEXTURE10);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.active_texture(glow::TEXTURE0);
                if let Some(loc) = gl.get_uniform_location(program, "u_key_shadow_map") {
                    gl.uniform_1_i32(Some(&loc), 10);
                }
                if let Some(loc) = gl.get_uniform_location(program, "u_key_shadow_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
                }
                if let Some(loc) = gl.get_uniform_location(program, "u_key_shadow_light") {
                    gl.uniform_1_i32(Some(&loc), idx as i32 + 1);
                }
            }
            _ => {
                if let Some(loc) = gl.get_uniform_location(program, "u_key_shadow_light") {
                    gl.uniform_1_i32(Some(&loc), 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str, enabled: bool, cast: bool) -> SceneLight {
        let mut l = SceneLight::default_point(1);
        l.name = name.into();
        l.enabled = enabled;
        l.cast_shadows = cast;
        l
    }

    #[test]
    fn key_light_index_counts_only_enabled_lights() {
        let lights = vec![point("a", true, false), point("off", false, true), point("b", true, false), point("key", true, true)];
        let (idx, l) = ViewportRenderer::pick_key_shadow_light(&lights).unwrap();
        assert_eq!(l.name, "key");
        assert_eq!(idx, 2, "disabled lights are not uploaded, so they don't take a slot");
        assert!(ViewportRenderer::pick_key_shadow_light(&lights[..3]).is_none());
    }

    #[test]
    fn key_light_matrix_projects_target_inside_frustum() {
        let mut l = point("k", true, true);
        l.pos = [2.0, 4.0, 1.0];
        l.range = 10.0;
        let m = ViewportRenderer::key_light_matrix(&l, Vec3::new(0.0, 1.0, 0.0));
        let c = m * glam::Vec4::new(0.0, 1.0, 0.0, 1.0);
        let ndc = c.truncate() / c.w;
        assert!(c.w > 0.0 && ndc.x.abs() < 0.1 && ndc.y.abs() < 0.1 && ndc.z.abs() <= 1.0, "{ndc:?}");
    }
}
