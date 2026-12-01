//! Color page grade on the GPU: uploads the baked 33³ LUT as a `TEXTURE_3D`
//! and binds the grade uniforms of `POST_QUAD_FS` for the final blit.

use super::*;

impl ViewportRenderer {
    /// Upload (when the bake changed) and bind the Color page 3D LUT + spatial FX
    /// uniforms on the post quad program. Leaves `u_cg_on = 0` when inactive.
    pub(super) unsafe fn bind_color_grade(&mut self, gl: &glow::Context) {
        let (grade, active, wipe) = {
            let g = self.settings.lock().unwrap();
            (g.color_grade.clone(), g.color_grade_active, g.color_wipe)
        };
        let grade = grade.filter(|_| active);
        if let Some(ref b) = grade {
            if self.color_lut_tex.is_none() || self.color_lut_gen != b.generation {
                let tex = match self.color_lut_tex {
                    Some(t) => t,
                    None => match gl.create_texture() {
                        Ok(t) => t,
                        Err(_) => return,
                    },
                };
                gl.bind_texture(glow::TEXTURE_3D, Some(tex));
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                let bytes = std::slice::from_raw_parts(b.data.as_ptr() as *const u8, b.data.len() * 4);
                let n = b.size as i32;
                gl.tex_image_3d(glow::TEXTURE_3D, 0, glow::RGB16F as i32, n, n, n, 0, glow::RGB, glow::FLOAT, Some(bytes));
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
                self.color_lut_tex = Some(tex);
                self.color_lut_gen = b.generation;
            }
        }
        let prog = self.quad_program;
        // The 3D sampler must never share unit 0 with the 2D `u_tex` sampler
        // (GL_INVALID_OPERATION on strict drivers), even when the grade is off.
        if let Some(loc) = gl.get_uniform_location(prog, "u_lut") {
            gl.uniform_1_i32(Some(&loc), 1);
        }
        if let Some(loc) = gl.get_uniform_location(prog, "u_cg_on") {
            gl.uniform_1_i32(Some(&loc), grade.is_some() as i32);
        }
        let Some(b) = grade else {
            return;
        };
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_3D, self.color_lut_tex);
        gl.active_texture(glow::TEXTURE0);
        if let Some(loc) = gl.get_uniform_location(prog, "u_lut_size") {
            gl.uniform_1_f32(Some(&loc), b.size as f32);
        }
        if let Some(loc) = gl.get_uniform_location(prog, "u_cfx0") {
            gl.uniform_4_f32(Some(&loc), b.fx.sharpen, b.fx.glow, b.fx.glow_threshold, b.fx.grain);
        }
        if let Some(loc) = gl.get_uniform_location(prog, "u_cfx1") {
            gl.uniform_4_f32(Some(&loc), b.fx.vignette, b.fx.vignette_softness, wipe, 0.0);
        }
    }

    /// Per-model timeline FX uniforms on the mesh program (zeros = identity).
    pub(super) unsafe fn upload_model_fx(gl: &glow::Context, program: glow::NativeProgram, fx: &ModelFx) {
        if let Some(loc) = gl.get_uniform_location(program, "u_mfx0") {
            gl.uniform_4_f32(Some(&loc), fx.exposure, fx.contrast, fx.saturation, fx.temperature);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_mfx1") {
            gl.uniform_4_f32(Some(&loc), fx.tint[0], fx.tint[1], fx.tint[2], fx.tint_strength);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_mfx_hue") {
            gl.uniform_1_f32(Some(&loc), fx.hue);
        }
    }
}
