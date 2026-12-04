//! Multi-pass OpenGL 3.3 frame renderer (`paint_internal`): skybox cubemap, directional
//! shadow depth pass, lightmapped PBR world & stylized NPR multi-channel passes, 3D overlays,
//! particles, post-processing, and offscreen PNG/RGBA export capture.

use super::*;

impl ViewportRenderer {
    pub fn paint(&mut self, gl: &glow::Context, vp_rect: [i32; 4]) {
        self.paint_internal(gl, vp_rect, true);
    }

    /// Paint the scene without editor overlays (no grid, skeleton, bone selection cross, or light gizmos).
    pub fn paint_clean(&mut self, gl: &glow::Context, vp_rect: [i32; 4]) {
        self.paint_internal(gl, vp_rect, false);
    }

    fn paint_internal(&mut self, gl: &glow::Context, vp_rect: [i32; 4], draw_overlays: bool) {
        self.process_pending(gl);

        unsafe {
            for old_t in self.stale_gl_textures.drain(..) {
                gl.delete_texture(old_t);
            }

            let prev_fbo_id = gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING);
            let prev_fbo = std::num::NonZeroU32::new(prev_fbo_id as u32).map(glow::NativeFramebuffer);

            self.ensure_fbo(gl, vp_rect[2], vp_rect[3]);
            if self.scene.is_some()
                && self
                    .paint_session
                    .as_ref()
                    .map(|s| !s.pending.is_empty())
                    .unwrap_or(false)
            {
                self.ensure_pick_fbo(gl, self.fbo_size.0, self.fbo_size.1);
            }
            let (Some(fbo), Some(fbo_color)) = (self.fbo, self.fbo_color) else {
                return;
            };

            let (
                yaw,
                pitch,
                distance,
                pan_x,
                pan_y,
                pan_z,
                fov_deg,
                show_grid,
                show_skeleton,
                render_mode,
                cur_time,
                anim_name,
                selected_bone,
                bone_kfs,
                bone_easing,
                facial_kfs,
                use_facial_overrides,
                editor_fps,
                editor_frame,
                editor_total_frames,
                use_overrides,
                char_pos,
                char_rot_deg,
                char_scale,
                bg_kind,
                bg_color,
                bg_image_mode,
                bg_panel_pos,
                bg_panel_height,
                bg_panel_aspect,
                env_pos,
                env_rot_y,
                env_scale,
                use_custom_lights,
                use_map_lights,
                lights_snap,
                ambient_strength,
                show_light_gizmos,
                particles_snap,
                post_fx,
                use_post_fx,
                hidden_parts,
                show_alt_bodygroups,
                face_cal_offset,
                deadlock_style,
                stylized_style,
                use_editor_channels,
                active_channel_id,
                editor_channels,
            ) = {
                let mut g = self.settings.lock().unwrap();
                if !g.use_editor_channels {
                    if let Some(ref name) = g.active_anim_name {
                        if let Some(ref sc) = self.scene {
                            if let Some(&idx) = sc.anim_by_name.get(name) {
                                g.anim_duration = sc.animations[idx].duration.max(0.01);
                            }
                        }
                    }
                }
                (
                    g.yaw,
                    g.pitch,
                    g.distance,
                    g.pan_x,
                    g.pan_y,
                    g.pan_z,
                    g.fov_deg,
                    g.show_grid,
                    g.show_skeleton,
                    g.render_mode,
                    g.current_time,
                    g.active_anim_name.clone(),
                    g.selected_bone.clone(),
                    if g.use_bone_overrides {
                        g.bone_keyframes.clone()
                    } else {
                        HashMap::new()
                    },
                    g.bone_easing,
                    if g.use_facial_overrides {
                        g.facial_keyframes.clone()
                    } else {
                        BTreeMap::new()
                    },
                    g.use_facial_overrides,
                    g.editor_fps,
                    g.editor_frame,
                    g.editor_total_frames,
                    g.use_bone_overrides,
                    g.char_pos,
                    g.char_rot_deg,
                    g.char_scale,
                    g.bg_kind,
                    g.bg_color,
                    g.bg_image_mode,
                    g.bg_panel_pos,
                    g.bg_panel_height,
                    g.bg_panel_aspect,
                    g.env_pos,
                    g.env_rot_y,
                    g.env_scale,
                    g.use_custom_lights,
                    g.use_map_lights,
                    g.lights.clone(),
                    g.ambient_strength,
                    g.show_light_gizmos,
                    g.particles.clone(),
                    g.post_fx,
                    g.use_post_fx && g.finishing_active,
                    g.hidden_parts.clone(),
                    g.show_alt_bodygroups,
                    g.face_cal_offset,
                    g.deadlock_style,
                    g.stylized_style,
                    g.use_editor_channels,
                    g.active_channel_id,
                    if g.use_editor_channels {
                        // SOF_SKIP=entities: drop the map's entity layers (look comparisons).
                        g.editor_channels.iter().filter(|c| !(c.all_anims && dbg_skip("entities"))).cloned().collect()
                    } else {
                        Vec::new()
                    },
                )
            };

            // Preload particle sprite textures before binding main FBO
            let mut sprite_tex_ids: Vec<Option<glow::NativeTexture>> = Vec::with_capacity(particles_snap.len());
            for em in &particles_snap {
                let tid = em
                    .sprite_png
                    .as_deref()
                    .and_then(|p| self.get_or_load_sprite(gl, p));
                sprite_tex_ids.push(tid);
            }

            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.viewport(0, 0, self.fbo_size.0, self.fbo_size.1);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);

            match render_mode {
                RenderMode::RaytracedLook => gl.clear_color(0.055, 0.062, 0.082, 1.0),
                RenderMode::Deadlock => gl.clear_color(0.082, 0.090, 0.126, 1.0),
                RenderMode::Unlit => gl.clear_color(0.11, 0.12, 0.145, 1.0),
                // Warm paper tone so the ink contours read like a drawing.
                RenderMode::Stylized => gl.clear_color(0.925, 0.905, 0.862, 1.0),
                _ => gl.clear_color(0.085, 0.095, 0.12, 1.0),
            }
            // A chosen flat background colour (Animator backdrop, etc.) overrides
            // the render-mode default fill so the user sees exactly their pick.
            if bg_kind == BackgroundKind::SolidColor {
                gl.clear_color(bg_color[0], bg_color[1], bg_color[2], 1.0);
            }
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

            if bg_kind == BackgroundKind::Image
                && bg_image_mode == BgImageMode::Skybox
            {
                if let Some(bg_tex) = self.bg_image_tex {
                    gl.disable(glow::DEPTH_TEST);
                    gl.use_program(Some(self.bg_quad_program));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(bg_tex));
                    if let Some(loc) = gl.get_uniform_location(self.bg_quad_program, "u_tex") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }
                    gl.bind_vertex_array(Some(self.quad_vao));
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                    gl.clear(glow::DEPTH_BUFFER_BIT);
                }
            }

            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);

            let aspect = (self.fbo_size.0 as f32 / self.fbo_size.1.max(1) as f32).max(0.1);
            let char_scl = char_scale.max(0.02);
            let char_q = Quat::from_euler(
                EulerRot::XYZ,
                char_rot_deg[0].to_radians(),
                char_rot_deg[1].to_radians(),
                char_rot_deg[2].to_radians(),
            );
            let char_matrix = Mat4::from_scale_rotation_translation(
                Vec3::splat(char_scl),
                char_q,
                Vec3::from(char_pos),
            );

            // In persistent multi-channel Editor mode, anchor orbit camera on stable world
            // origin so selecting or dragging a channel NEVER makes the camera jump!
            let base_center = if use_editor_channels {
                Vec3::new(0.0, 1.0, 0.0)
            } else {
                self.scene
                    .as_ref()
                    .map(|s| Vec3::from(char_pos) + s.bounds_center * char_scl)
                    .unwrap_or(Vec3::new(0.0, 1.0, 0.0) + Vec3::from(char_pos))
            };
            let target = base_center + Vec3::new(pan_x, pan_y, pan_z);

            let cam_offset = Vec3::new(
                distance * pitch.cos() * yaw.sin(),
                distance * pitch.sin(),
                distance * pitch.cos() * yaw.cos(),
            );
            let cam_pos = target + cam_offset;
            let view = Mat4::look_at_rh(cam_pos, target, Vec3::Y);
            let near = if distance > 40.0 { 0.25 } else { 0.05 };
            let far = (distance * 25.0).max(4000.0).min(100_000.0);
            let proj = Mat4::perspective_rh_gl(fov_deg.clamp(15.0, 110.0).to_radians(), aspect, near, far);
            let vp = proj * view;
            // Kept for the post pass, which linearizes depth to trace ink contours.
            let depth_near_far = (near, far);
            let stylized = render_mode == RenderMode::Stylized;

            if draw_overlays && show_grid {
                gl.use_program(Some(self.line_program));
                if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                    if stylized {
                        gl.uniform_4_f32(Some(&loc), 0.70, 0.67, 0.62, 1.0);
                    } else {
                        gl.uniform_4_f32(Some(&loc), 0.24, 0.28, 0.36, 1.0);
                    }
                }
                // In Stylized mode the grid must not write depth, or every grid
                // line would get traced as an ink contour by the post pass.
                if stylized {
                    gl.depth_mask(false);
                }
                gl.bind_vertex_array(Some(self.grid_vao));
                gl.draw_arrays(glow::LINES, 0, self.grid_vertex_count);
                gl.depth_mask(true);
            }

            let mode_int = match render_mode {
                RenderMode::Unlit => 0,
                RenderMode::Shaded => 1,
                RenderMode::Clay => 2,
                RenderMode::RaytracedLook => 3,
                RenderMode::Deadlock => 4,
                RenderMode::Stylized => 5,
            };

            let active_skybox = if use_editor_channels && bg_kind == BackgroundKind::Env3D {
                self.env_scene.as_ref().and_then(|e| e.skybox_tex)
            } else if !use_editor_channels && bg_kind != BackgroundKind::SolidColor {
                self.scene.as_ref().and_then(|s| s.skybox_tex)
            } else {
                None
            };
            let (sky_game, sky_rot) = if use_editor_channels {
                (
                    self.env_scene.as_ref().and_then(|e| e.game_lighting.as_ref()).filter(|_| bg_kind == BackgroundKind::Env3D),
                    glam::Mat3::from_rotation_y(env_rot_y.to_radians()),
                )
            } else {
                (self.scene.as_ref().and_then(|s| s.game_lighting.as_ref()), glam::Mat3::IDENTITY)
            };
            let sky_hdr = sky_game.filter(|_| mode_int == 4).and_then(|g| g.sky_parts().map(|p| (g, p)));
            if active_skybox.is_some() || sky_hdr.is_some() {
                let sky_vp = proj * Mat4::from_mat3(glam::Mat3::from_mat4(view));
                gl.depth_mask(false);
                gl.depth_func(glow::LEQUAL);
                gl.use_program(Some(self.skybox_program));
                if let Some(loc) = gl.get_uniform_location(self.skybox_program, "u_sky_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, sky_vp.as_ref());
                }
                if let Some(loc) = gl.get_uniform_location(self.skybox_program, "u_mode") {
                    gl.uniform_1_i32(Some(&loc), mode_int);
                }
                game_lighting::bind_vignette(gl, self.skybox_program, sky_game.is_some() && mode_int == 4);
                game_sky::bind(
                    gl,
                    self.skybox_program,
                    sky_hdr.map(|(_, p)| p),
                    sky_rot,
                    sky_hdr.map_or(1.0, |(g, _)| game_lighting::exposure_scale(g.exposure)),
                );
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_CUBE_MAP, active_skybox);
                if let Some(loc) = gl.get_uniform_location(self.skybox_program, "u_skybox") {
                    gl.uniform_1_i32(Some(&loc), 0);
                }
                gl.bind_vertex_array(Some(self.skybox_vao));
                gl.draw_arrays(glow::TRIANGLES, 0, 36);
                gl.depth_mask(true);
                gl.depth_func(glow::LESS);
            }

            // Flat image panel (Blender-like photo plane behind the character).
            // Drawn in world space with depth testing so the character occludes
            // it; it billboards to face the camera and is sized by bg_panel_height.
            if bg_kind == BackgroundKind::Image
                && bg_image_mode == BgImageMode::Panel
            {
                if let Some(bg_tex) = self.bg_image_tex {
                    let half_h = (bg_panel_height.max(0.1)) * 0.5;
                    let half_w = half_h * bg_panel_aspect.max(0.05);
                    // Camera basis so the panel always faces the viewer.
                    let cam_right = Vec3::new(view.x_axis.x, view.y_axis.x, view.z_axis.x).normalize_or_zero();
                    let cam_up = Vec3::new(view.x_axis.y, view.y_axis.y, view.z_axis.y).normalize_or_zero();
                    let center = Vec3::from(bg_panel_pos);
                    gl.enable(glow::DEPTH_TEST);
                    gl.depth_func(glow::LESS);
                    gl.use_program(Some(self.bg_panel_program));
                    if let Some(loc) = gl.get_uniform_location(self.bg_panel_program, "u_vp") {
                        gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                    }
                    if let Some(loc) = gl.get_uniform_location(self.bg_panel_program, "u_center") {
                        gl.uniform_3_f32(Some(&loc), center.x, center.y, center.z);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.bg_panel_program, "u_right") {
                        let r = cam_right * half_w;
                        gl.uniform_3_f32(Some(&loc), r.x, r.y, r.z);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.bg_panel_program, "u_up") {
                        let u = cam_up * half_h;
                        gl.uniform_3_f32(Some(&loc), u.x, u.y, u.z);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.bg_panel_program, "u_tex") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(bg_tex));
                    gl.bind_vertex_array(Some(self.quad_vao));
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                }
            }

            // Collect world-transformed lights & VFX emitters embedded in the active 3D map
            // and in loaded models. The VFX catalog is published to the UI every frame
            // (even while map FX are off) so each emitter can be resized / hidden / removed.
            let mut active_map_lights: Vec<SceneLight> = Vec::new();
            let mut active_map_particles: Vec<(Mat4, f32, ParticleEmitter)> = Vec::new();
            let (map_lights_as_custom, fx_overrides, vfx_highlight) = self
                .settings
                .lock()
                .map(|g| (g.map_lights_as_custom, g.scene_fx_overrides.clone(), g.vfx_highlight.clone()))
                .unwrap_or_default();
            let map_fx_on = use_map_lights || map_lights_as_custom;
            let mut fx_catalog: Vec<SceneFxEntry> = Vec::new();
            let mut highlight_pos: Option<Vec3> = None;
            {
                let mut gather = |source: SceneFxSource,
                                  emitters: &[ParticleEmitter],
                                  mat: Mat4,
                                  scl: f32,
                                  out: &mut Vec<(Mat4, f32, ParticleEmitter)>| {
                    for (i, em) in emitters.iter().enumerate() {
                        let key = SceneFxEntry::make_key(&source, i, &em.name);
                        if vfx_highlight.as_deref() == Some(key.as_str()) {
                            highlight_pos = Some(mat.transform_point3(Vec3::from(em.pos)));
                        }
                        let mut e = em.clone();
                        if let Some(ov) = fx_overrides.get(&key) {
                            ov.apply(&mut e);
                        }
                        fx_catalog.push(SceneFxEntry {
                            key,
                            source: source.clone(),
                            name: em.name.clone(),
                            color: em.color,
                        });
                        if map_fx_on {
                            out.push((mat, scl, e));
                        }
                    }
                };
                if use_editor_channels && bg_kind == BackgroundKind::Env3D {
                    if let Some(ref env) = self.env_scene {
                        let scl = env_scale.max(0.005);
                        let env_mat = Mat4::from_scale_rotation_translation(
                            Vec3::splat(scl),
                            Quat::from_rotation_y(env_rot_y.to_radians()),
                            Vec3::from(env_pos),
                        );
                        // Game-lit maps draw their own runtime lights (game_lighting.rs).
                        if map_fx_on && !map_lights_as_custom && env.game_lighting.is_none() {
                            for l in &env.map_lights {
                                active_map_lights.push(Self::transform_map_light(l, env_mat, scl));
                            }
                        }
                        // Maps with baked effects draw those instead (game_particles.rs).
                        if env.game_particles.is_none() {
                            gather(SceneFxSource::Map, &env.map_particles, env_mat, scl, &mut active_map_particles);
                        }
                    }
                }
                if use_editor_channels {
                    for ch in &editor_channels {
                        if !ch.visible {
                            continue;
                        }
                        if let Some(sc) = self.editor_channel_scenes.get(&ch.id).and_then(|e| e.scene.as_ref()) {
                            if sc.map_lights.is_empty() && sc.map_particles.is_empty() {
                                continue;
                            }
                            let ch_scl = ch.scale.max(0.02);
                            let ch_q = Quat::from_euler(
                                EulerRot::XYZ,
                                ch.rot_deg[0].to_radians(),
                                ch.rot_deg[1].to_radians(),
                                ch.rot_deg[2].to_radians(),
                            );
                            let ch_mat = Mat4::from_scale_rotation_translation(
                                Vec3::splat(ch_scl),
                                ch_q,
                                Vec3::from(ch.pos),
                            );
                            if std::env::var_os("SOF_LIGHT_DEBUG").is_some() {
                                eprintln!("[lights] channel {:?} {} lights {} particles", ch.id, sc.map_lights.len(), sc.map_particles.len());
                            }
                            if map_fx_on {
                                for l in &sc.map_lights {
                                    active_map_lights.push(Self::transform_map_light(l, ch_mat, ch_scl));
                                }
                            }
                            gather(SceneFxSource::Channel(ch.id), &sc.map_particles, ch_mat, ch_scl, &mut active_map_particles);
                        }
                    }
                } else if let Some(ref sc) = self.scene {
                    if map_fx_on {
                        for l in &sc.map_lights {
                            active_map_lights.push(Self::transform_map_light(l, char_matrix, char_scl));
                        }
                    }
                    gather(SceneFxSource::Model, &sc.map_particles, char_matrix, char_scl, &mut active_map_particles);
                }
            }
            if let Some(key) = vfx_highlight.as_deref() {
                if let Some(idx) = key.strip_prefix("user::").and_then(|i| i.parse::<usize>().ok()) {
                    highlight_pos = particles_snap.get(idx).map(|em| Vec3::from(em.pos));
                }
            }
            if let Ok(mut g) = self.settings.lock() {
                if g.scene_fx_catalog != fx_catalog {
                    g.scene_fx_catalog = fx_catalog;
                }
            }

            // Directional shadow depth pass for Sun/Skylight illumination (Shaded/Deadlock/RT modes)
            let shadow_dir_opt: Option<Vec3> = if mode_int == 3 || mode_int == 4 {
                if use_custom_lights {
                    lights_snap
                        .iter()
                        .find(|l| l.enabled && l.kind == LightKind::Sun)
                        .map(|l| l.sun_direction())
                } else if !active_map_lights.is_empty() {
                    active_map_lights
                        .iter()
                        .find(|l| l.enabled && l.kind == LightKind::Sun)
                        .map(|l| l.sun_direction())
                } else {
                    Some(Vec3::new(0.55, 0.80, 0.68).normalize())
                }
            } else {
                None
            };
            let shadow_vp: Option<Mat4> = if let Some(sdir) = shadow_dir_opt {
                if let Some((sfbo, _)) = self.ensure_shadow_fbo(gl) {
                    let has_env = (use_editor_channels && bg_kind == BackgroundKind::Env3D && self.env_scene.is_some())
                        || (!use_editor_channels && self.scene.as_ref().is_some_and(|s| s.bounds_radius * char_scl > 20.0));
                    let shadow_half = if has_env { 24.0 } else { 7.5 };
                    let up = if sdir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
                    let light_view = Mat4::look_at_rh(target + sdir * 32.0, target, up);
                    let light_proj = Mat4::orthographic_rh_gl(-shadow_half, shadow_half, -shadow_half, shadow_half, 1.0, 74.0);
                    let svp = light_proj * light_view;

                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sfbo));
                    gl.viewport(0, 0, 1536, 1536);
                    gl.clear(glow::DEPTH_BUFFER_BIT);
                    gl.enable(glow::POLYGON_OFFSET_FILL);
                    gl.polygon_offset(2.2, 4.0);
                    gl.use_program(Some(self.shadow_program));
                    if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_vp") {
                        gl.uniform_matrix_4_f32_slice(Some(&loc), false, svp.as_ref());
                    }
                    Self::upload_facial_uniforms_prog(gl, self.shadow_program, None, None);

                    if use_editor_channels && bg_kind == BackgroundKind::Env3D {
                        if let Some(ref env) = self.env_scene {
                            let env_mat = Mat4::from_scale_rotation_translation(
                                Vec3::splat(env_scale.max(0.005)),
                                Quat::from_rotation_y(env_rot_y.to_radians()),
                                Vec3::from(env_pos),
                            );
                            if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_is_skinned") {
                                gl.uniform_1_i32(Some(&loc), 0);
                            }
                            for prim in &env.primitives {
                                if prim.alpha_mode >= 2 || prim.is_glass {
                                    continue;
                                }
                                let m = if prim.is_baked_world {
                                    env_mat
                                } else {
                                    env_mat * env.static_world_mats[prim.node_idx]
                                };
                                if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_model") {
                                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
                                }
                                gl.bind_vertex_array(Some(prim.vao));
                                gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
                            }
                        }
                    } else if !use_editor_channels {
                        if let Some(ref sc) = self.scene {
                            if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_is_skinned") {
                                gl.uniform_1_i32(Some(&loc), 0);
                            }
                            for prim in &sc.primitives {
                                if prim.alpha_mode >= 2 || prim.is_glass || hidden_parts.contains(&prim.part_id) || (prim.default_hidden && !show_alt_bodygroups) {
                                    continue;
                                }
                                if prim.skin_idx.is_some() {
                                    continue;
                                }
                                let m = if prim.is_baked_world {
                                    char_matrix
                                } else {
                                    char_matrix * sc.static_world_mats[prim.node_idx]
                                };
                                if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_model") {
                                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
                                }
                                gl.bind_vertex_array(Some(prim.vao));
                                gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
                            }
                        }
                    }

                    // Characters & props cast sun shadows too (last frame's pose).
                    if use_editor_channels {
                        self.draw_channel_shadow_casters(gl, &editor_channels, show_alt_bodygroups);
                    }

                    gl.disable(glow::POLYGON_OFFSET_FILL);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                    gl.viewport(0, 0, self.fbo_size.0, self.fbo_size.1);
                    Some(svp)
                } else {
                    None
                }
            } else {
                None
            };

            // Key local light shadow: perspective map from the custom point light
            // flagged "cast shadows" (interiors lit by lamps, e.g. the hideout lobby).
            let key_shadow: Option<(Mat4, usize)> = if use_editor_channels && use_custom_lights && mode_int != 0 && mode_int != 2 {
                match Self::pick_key_shadow_light(&lights_snap) {
                    Some((idx, kl)) => match self.ensure_key_shadow_fbo(gl) {
                        Some((kfbo, _)) => {
                            let km = Self::key_light_matrix(&kl, target);
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(kfbo));
                            gl.viewport(0, 0, shadows::SHADOW_RES, shadows::SHADOW_RES);
                            gl.clear(glow::DEPTH_BUFFER_BIT);
                            gl.enable(glow::POLYGON_OFFSET_FILL);
                            gl.polygon_offset(1.6, 3.0);
                            gl.use_program(Some(self.shadow_program));
                            if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_vp") {
                                gl.uniform_matrix_4_f32_slice(Some(&loc), false, km.as_ref());
                            }
                            Self::upload_facial_uniforms_prog(gl, self.shadow_program, None, None);
                            if bg_kind == BackgroundKind::Env3D {
                                let env_mat = Mat4::from_scale_rotation_translation(
                                    Vec3::splat(env_scale.max(0.005)),
                                    Quat::from_rotation_y(env_rot_y.to_radians()),
                                    Vec3::from(env_pos),
                                );
                                self.draw_env_shadow_casters(gl, env_mat);
                            }
                            self.draw_channel_shadow_casters(gl, &editor_channels, show_alt_bodygroups);
                            gl.disable(glow::POLYGON_OFFSET_FILL);
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                            gl.viewport(0, 0, self.fbo_size.0, self.fbo_size.1);
                            Some((km, idx))
                        }
                        None => None,
                    },
                    None => None,
                }
            } else {
                None
            };

            if std::env::var_os("SOF_LIGHT_DEBUG").is_some() {
                eprintln!("[lights] custom={} snap={} map={} names={:?}", use_custom_lights, lights_snap.len(), active_map_lights.len(), active_map_lights.iter().map(|l| l.name.clone()).collect::<Vec<_>>());
            }
            // Game-lit map: shadow map of the dynamic barn light that matters at the camera.
            let game_shadow = if use_editor_channels && bg_kind == BackgroundKind::Env3D && mode_int == 4 {
                let env_mat = Mat4::from_scale_rotation_translation(
                    Vec3::splat(env_scale.max(0.005)),
                    Quat::from_rotation_y(env_rot_y.to_radians()),
                    Vec3::from(env_pos),
                );
                self.env_scene
                    .as_ref()
                    .and_then(|e| e.game_lighting.as_ref())
                    .and_then(|g| game_shadows::pick(g, env_mat, cam_pos))
                    .filter(|_| game_shadows::supported(gl))
                    .and_then(|gs| {
                        if self.game_shadow_fbo.is_none() {
                            let (f, t) = Self::create_shadow_target(gl)?;
                            self.game_shadow_fbo = Some(f);
                            self.game_shadow_tex = Some(t);
                        }
                        gl.bind_framebuffer(glow::FRAMEBUFFER, self.game_shadow_fbo);
                        gl.viewport(0, 0, shadows::SHADOW_RES, shadows::SHADOW_RES);
                        gl.clear(glow::DEPTH_BUFFER_BIT);
                        gl.enable(glow::POLYGON_OFFSET_FILL);
                        gl.polygon_offset(1.6, 3.0);
                        gl.use_program(Some(self.shadow_program));
                        if let Some(loc) = gl.get_uniform_location(self.shadow_program, "u_vp") {
                            gl.uniform_matrix_4_f32_slice(Some(&loc), false, gs.vp.as_ref());
                        }
                        Self::upload_facial_uniforms_prog(gl, self.shadow_program, None, None);
                        self.draw_env_shadow_casters(gl, env_mat);
                        self.draw_channel_shadow_casters(gl, &editor_channels, show_alt_bodygroups);
                        gl.disable(glow::POLYGON_OFFSET_FILL);
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                        gl.viewport(0, 0, self.fbo_size.0, self.fbo_size.1);
                        Some(gs)
                    })
            } else {
                None
            };

            if use_editor_channels && bg_kind == BackgroundKind::Env3D {
                if let Some(ref env) = self.env_scene {
                    let env_mat = Mat4::from_scale_rotation_translation(
                        Vec3::splat(env_scale.max(0.005)),
                        Quat::from_rotation_y(env_rot_y.to_radians()),
                        Vec3::from(env_pos),
                    );
                    gl.use_program(Some(self.program));
                    Self::upload_model_fx(gl, self.program, &self.settings.lock().unwrap().env_fx.clone());
                    Self::upload_facial_uniforms_prog(gl, self.program, None, None);
                    Self::upload_style_uniforms(gl, self.program, deadlock_style, stylized_style);
                    Self::upload_shadow_uniforms(gl, self.program, shadow_vp, self.shadow_tex);
                Self::upload_key_shadow_uniforms(gl, self.program, key_shadow, self.key_shadow_tex);
                    Self::bind_scene_env_maps(gl, self.program, Some(env), env.map_fog, self.black_tex, self.white_tex);
                    self.upload_lights_uniforms(gl, use_custom_lights, &lights_snap, ambient_strength, &active_map_lights);
                    game_lighting::bind(gl, self.program, env.game_lighting.as_ref(), env_mat);
                    game_shadows::bind(gl, self.program, game_shadow.as_ref(), self.game_shadow_tex);
                    if let Some(loc) = gl.get_uniform_location(self.program, "u_vp") {
                        gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                    }
                    if let Some(loc) = gl.get_uniform_location(self.program, "u_cam_pos") {
                        gl.uniform_3_f32(Some(&loc), cam_pos.x, cam_pos.y, cam_pos.z);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.program, "u_mode") {
                        gl.uniform_1_i32(Some(&loc), mode_int);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.program, "u_is_skinned") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }
                    upload_identity_texture(gl, self.joint_tex);
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.joint_tex));
                    if let Some(loc) = gl.get_uniform_location(self.program, "u_joint_tex") {
                        gl.uniform_1_i32(Some(&loc), 1);
                    }

                    for pass in 0..2 {
                        let blend_pass = pass == 1;
                        if blend_pass && dbg_skip("blend") {
                            continue;
                        }
                        if blend_pass {
                            gl.enable(glow::BLEND);
                            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                            gl.depth_mask(false);
                        }
                        for prim in &env.primitives {
                            if (prim.alpha_mode >= 2 || prim.is_glass) != blend_pass {
                                continue;
                            }
                            if blend_pass {
                                // alpha_mode 3 = additive unlit card (glows, light shafts).
                                if prim.alpha_mode == 3 {
                                    gl.blend_func(glow::ONE, glow::ONE);
                                } else {
                                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                                }
                            }
                            let model = if prim.is_baked_world {
                                env_mat
                            } else {
                                env_mat * env.static_world_mats[prim.node_idx]
                            };
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_model") {
                                gl.uniform_matrix_4_f32_slice(Some(&loc), false, model.as_ref());
                            }
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_base_color") {
                                gl.uniform_4_f32_slice(Some(&loc), &prim.base_color);
                            }
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(prim.tex.unwrap_or(self.white_tex)));
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_albedo") {
                                gl.uniform_1_i32(Some(&loc), 0);
                            }
                            Self::bind_material_pbr_uniforms(
                                gl,
                                self.program,
                                prim,
                                self.default_orm_tex,
                                self.white_tex,
                                self.black_tex,
                                self.default_normal_tex,
                                None,
                            );
                            gl.bind_vertex_array(Some(prim.vao));
                            gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
                        }
                        if blend_pass {
                            gl.depth_mask(true);
                            gl.disable(glow::BLEND);
                        }
                    }
                }
            }

            if use_editor_channels {
                // Refresh texture override cache once for all channels.
                let removed_keys: Vec<String> = self
                    .override_gl_cache
                    .keys()
                    .filter(|k| !self.tex_overrides.contains_key(*k))
                    .cloned()
                    .collect();
                for k in removed_keys {
                    if let Some((_, _, _, old_t)) = self.override_gl_cache.remove(&k) {
                        gl.delete_texture(old_t);
                    }
                }
                for (name, ov_path) in &self.tex_overrides {
                    let (mtime, fsize) = std::fs::metadata(ov_path)
                        .map(|m| (m.modified().ok(), m.len()))
                        .unwrap_or((None, 0));
                    let needs_reload = self
                        .override_gl_cache
                        .get(name)
                        .map(|(p, mt, sz, _)| p != ov_path || *mt != mtime || *sz != fsize)
                        .unwrap_or(true);
                    if needs_reload {
                        if let Ok(im) = image::open(ov_path) {
                            let rgba = im.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            if let Ok(new_t) = create_rgba_texture(gl, w as i32, h as i32, rgba.as_raw()) {
                                if let Some((_, _, _, old_t)) = self.override_gl_cache.insert(
                                    name.clone(),
                                    (ov_path.clone(), mtime, fsize, new_t),
                                ) {
                                    gl.delete_texture(old_t);
                                }
                            }
                        }
                    }
                }

                // Ground contact shadows under visible non-map channels in Deadlock/RT modes.
                if (render_mode == RenderMode::RaytracedLook || render_mode == RenderMode::Deadlock) && !dbg_skip("shadow") {
                    gl.enable(glow::BLEND);
                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                    gl.use_program(Some(self.line_program));
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                        if render_mode == RenderMode::Deadlock {
                            gl.uniform_4_f32(Some(&loc), 0.05, 0.06, 0.11, 0.38);
                        } else {
                            gl.uniform_4_f32(Some(&loc), 0.0, 0.0, 0.0, 0.42);
                        }
                    }
                    gl.bind_vertex_array(Some(self.shadow_vao));
                    for ch in &editor_channels {
                        if !ch.visible {
                            continue;
                        }
                        let Some(sc) = self
                            .editor_channel_scenes
                            .get(&ch.id)
                            .and_then(|e| e.scene.as_ref())
                        else {
                            continue;
                        };
                        let ch_scl = ch.scale.max(0.02);
                        if sc.bounds_radius * ch_scl > 20.0 {
                            continue;
                        }
                        let shadow_vp = vp * Mat4::from_scale_rotation_translation(
                            Vec3::splat(ch_scl),
                            Quat::IDENTITY,
                            Vec3::from(ch.pos),
                        );
                        if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                            gl.uniform_matrix_4_f32_slice(Some(&loc), false, shadow_vp.as_ref());
                        }
                        gl.draw_arrays(glow::TRIANGLE_FAN, 0, self.shadow_vertex_count);
                    }
                    gl.disable(glow::BLEND);
                }

                self.last_active_limbs.clear();
                if draw_overlays {
                    self.last_projected_channels.clear();
                    self.last_projected_bones.clear();
                    self.last_projected_face_pins.clear();
                    self.last_bone_local_offsets.clear();
                    self.last_projected_lights.clear();
                }

                // Shared shader program setup across all persistent Editor channels.
                gl.use_program(Some(self.program));
                Self::upload_model_fx(gl, self.program, &ModelFx::default());
                Self::upload_style_uniforms(gl, self.program, deadlock_style, stylized_style);
                Self::upload_shadow_uniforms(gl, self.program, shadow_vp, self.shadow_tex);
                Self::upload_key_shadow_uniforms(gl, self.program, key_shadow, self.key_shadow_tex);
                self.upload_lights_uniforms(gl, use_custom_lights, &lights_snap, ambient_strength, &active_map_lights);
                {
                    let env_game = if bg_kind == BackgroundKind::Env3D {
                        self.env_scene.as_ref().and_then(|e| e.game_lighting.as_ref())
                    } else {
                        None
                    };
                    let env_mat = Mat4::from_scale_rotation_translation(
                        Vec3::splat(env_scale.max(0.005)),
                        Quat::from_rotation_y(env_rot_y.to_radians()),
                        Vec3::from(env_pos),
                    );
                    game_lighting::bind(gl, self.program, env_game, env_mat);
                    game_shadows::bind(gl, self.program, game_shadow.as_ref().filter(|_| env_game.is_some()), self.game_shadow_tex);
                }
                if let Some(loc) = gl.get_uniform_location(self.program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                if let Some(loc) = gl.get_uniform_location(self.program, "u_cam_pos") {
                    gl.uniform_3_f32(Some(&loc), cam_pos.x, cam_pos.y, cam_pos.z);
                }
                if let Some(loc) = gl.get_uniform_location(self.program, "u_mode") {
                    gl.uniform_1_i32(Some(&loc), mode_int);
                }

                let mut active_skel_pts: Vec<[f32; 3]> = Vec::new();
                let mut active_sel_pts: Vec<[f32; 3]> = Vec::new();

                for ch in &editor_channels {
                    // SOF_SKIP=characters: only the map's entity layer (look comparisons).
                    if !ch.visible || (!ch.all_anims && dbg_skip("characters")) {
                        continue;
                    }
                    let Some(entry) = self.editor_channel_scenes.get_mut(&ch.id) else {
                        continue;
                    };
                    let Some(sc) = entry.scene.as_mut() else {
                        continue;
                    };
                    if let Some(ref aname) = ch.anim_name {
                        if let Some(&idx) = sc.anim_by_name.get(aname) {
                            sc.ensure_anim_loaded(idx);
                        }
                    }
                    if ch.all_anims {
                        for idx in 0..sc.animations.len() {
                            sc.ensure_anim_loaded(idx);
                        }
                    }
                    let sc: &GpuScene = sc;
                    let ch_scl = ch.scale.max(0.02);
                    let ch_q = Quat::from_euler(
                        EulerRot::XYZ,
                        ch.rot_deg[0].to_radians(),
                        ch.rot_deg[1].to_radians(),
                        ch.rot_deg[2].to_radians(),
                    );
                    let ch_matrix = Mat4::from_scale_rotation_translation(
                        Vec3::splat(ch_scl),
                        ch_q,
                        Vec3::from(ch.pos),
                    );
                    Self::upload_model_fx(gl, self.program, &ch.fx);
                    let ch_anim = ch
                        .anim_name
                        .as_deref()
                        .and_then(|n| sc.anim_by_name.get(n))
                        .map(|&idx| &sc.animations[idx]);
                    let ch_clip_facial = ch_anim.and_then(|a| {
                        a.facial_track.as_ref().map(|(tr, ease, clip_fps)| {
                            eval_facial_pose(tr, ch.current_time * clip_fps.max(1.0) + 1.0, *ease)
                        })
                    });
                    let ch_ov_facial = if !ch.facial_keyframes.is_empty() {
                        Some(eval_facial_pose(&ch.facial_keyframes, editor_frame, AnimEasing::Smooth))
                    } else {
                        None
                    };
                    let ch_facial = combine_facial_poses(ch_clip_facial, ch_ov_facial);
                    let ch_key_w = Self::face_key_weights(&sc.face_key_names, ch_facial);
                    let ch_overrides = if !ch.bone_keyframes.is_empty() {
                        Some((&ch.bone_keyframes, editor_frame, AnimEasing::Linear))
                    } else {
                        None
                    };

                    let all_baked_static = sc.skins.is_empty()
                        && !sc.primitives.is_empty()
                        && sc.primitives.iter().all(|p| p.is_baked_world);
                    let ch_world_cow: std::borrow::Cow<'_, [Mat4]> = if ch.all_anims && !sc.animations.is_empty() {
                        let mut wm = evaluate_nodes_all_anims(sc, ch.current_time);
                        for m in &mut wm {
                            *m = ch_matrix * *m;
                        }
                        std::borrow::Cow::Owned(wm)
                    } else if all_baked_static {
                        std::borrow::Cow::Borrowed(&[])
                    } else if ch_anim.is_none() && ch_overrides.is_none() && ch_facial.is_none() && ch.ik_keys.is_empty() {
                        if ch_matrix == Mat4::IDENTITY {
                            std::borrow::Cow::Borrowed(&sc.static_world_mats)
                        } else {
                            std::borrow::Cow::Owned(
                                sc.static_world_mats
                                    .iter()
                                    .map(|m| ch_matrix * *m)
                                    .collect(),
                            )
                        }
                    } else {
                        let mut wm =
                            evaluate_nodes(
                                sc,
                                ch_anim,
                                ch.current_time,
                                ch_overrides,
                                ch_facial,
                                (!ch.ik_keys.is_empty()).then_some((&ch.ik_keys, editor_frame)),
                            );
                        for m in &mut wm {
                            *m = ch_matrix * *m;
                        }
                        std::borrow::Cow::Owned(wm)
                    };
                    let ch_world: &[Mat4] = &ch_world_cow;
                    self.last_channel_world.insert(ch.id, (ch_matrix, ch_world.to_vec()));

                    let env_fog = if bg_kind == BackgroundKind::Env3D {
                        self.env_scene.as_ref().and_then(|e| e.map_fog)
                    } else {
                        None
                    };
                    Self::bind_scene_env_maps(
                        gl,
                        self.program,
                        Some(sc),
                        sc.map_fog.or(env_fog),
                        self.black_tex,
                        self.white_tex,
                    );
                    Self::upload_facial_uniforms_prog(gl, self.program, Some(&sc.face_cal), ch_facial);

                    for pass in 0..2 {
                        let blend_pass = pass == 1;
                        if blend_pass {
                            gl.enable(glow::BLEND);
                            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                            gl.depth_mask(false);
                        }
                        for prim in &sc.primitives {
                            if ch.hidden_parts.contains(&prim.part_id)
                                || (prim.default_hidden && !show_alt_bodygroups)
                            {
                                continue;
                            }
                            if (prim.alpha_mode >= 2 || prim.is_glass) != blend_pass {
                                continue;
                            }
                            if blend_pass {
                                // alpha_mode 3 = additive unlit card (glows, light shafts).
                                if prim.alpha_mode == 3 {
                                    gl.blend_func(glow::ONE, glow::ONE);
                                } else {
                                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                                }
                            }
                            let is_skinned = prim.skin_idx.is_some();
                            if let Some(skin_idx) = prim.skin_idx {
                                upload_skin_texture(gl, self.joint_tex, &sc.skins[skin_idx], ch_world);
                            } else {
                                upload_identity_texture(gl, self.joint_tex);
                            }
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_face_role") {
                                gl.uniform_1_i32(Some(&loc), prim.face_role as i32);
                            }
                            Self::upload_morph_uniforms(gl, self.program, prim, &ch_key_w);
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_is_skinned") {
                                gl.uniform_1_i32(Some(&loc), if is_skinned { 1 } else { 0 });
                            }
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_model") {
                                let m = if prim.is_baked_world {
                                    ch_matrix
                                } else {
                                    ch_world[prim.node_idx]
                                };
                                gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
                            }
                            let tex = prim
                                .tex_name
                                .as_deref()
                                .and_then(|nm| self.override_gl_cache.get(nm).map(|(_, _, _, t)| *t))
                                .or(prim.tex)
                                .unwrap_or(self.white_tex);
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_albedo") {
                                gl.uniform_1_i32(Some(&loc), 0);
                            }
                            gl.active_texture(glow::TEXTURE1);
                            gl.bind_texture(glow::TEXTURE_2D, Some(self.joint_tex));
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_joint_tex") {
                                gl.uniform_1_i32(Some(&loc), 1);
                            }
                            Self::bind_material_pbr_uniforms(
                                gl,
                                self.program,
                                prim,
                                self.default_orm_tex,
                                self.white_tex,
                                self.black_tex,
                                self.default_normal_tex,
                                ch.material_overrides.get(&prim.mat_name),
                            );
                            gl.bind_vertex_array(Some(prim.vao));
                            gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
                        }
                        if blend_pass {
                            gl.depth_mask(true);
                            gl.disable(glow::BLEND);
                        }
                    }

                    // Project screen-space bounding box & pivot for click-to-select & direct 3D move!
                    if draw_overlays {
                        let is_large_env = sc.bounds_radius * ch_scl > 20.0;
                        let (bmin, bmax, pivot_w) = if is_large_env {
                            let p = Vec3::from(ch.pos);
                            (p - Vec3::splat(1.2), p + Vec3::splat(1.2), p)
                        } else {
                            (
                                sc.bounds_min,
                                sc.bounds_max,
                                ch_matrix.transform_point3(sc.bounds_center),
                            )
                        };
                        let clip_c = vp * pivot_w.extend(1.0);
                        if clip_c.w > 1e-4 {
                            let ndc_c = clip_c.truncate() / clip_c.w;
                            if ndc_c.z >= -1.0 && ndc_c.z <= 1.0 {
                                let cx = (ndc_c.x + 1.0) * 0.5;
                                let cy = (1.0 - ndc_c.y) * 0.5;
                                let mut min_x = f32::MAX;
                                let mut min_y = f32::MAX;
                                let mut max_x = f32::MIN;
                                let mut max_y = f32::MIN;
                                let corners = if is_large_env {
                                    [
                                        Vec3::new(bmin.x, bmin.y, bmin.z),
                                        Vec3::new(bmax.x, bmin.y, bmin.z),
                                        Vec3::new(bmin.x, bmax.y, bmin.z),
                                        Vec3::new(bmax.x, bmax.y, bmin.z),
                                        Vec3::new(bmin.x, bmin.y, bmax.z),
                                        Vec3::new(bmax.x, bmin.y, bmax.z),
                                        Vec3::new(bmin.x, bmax.y, bmax.z),
                                        Vec3::new(bmax.x, bmax.y, bmax.z),
                                    ]
                                } else {
                                    [
                                        ch_matrix.transform_point3(Vec3::new(bmin.x, bmin.y, bmin.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmax.x, bmin.y, bmin.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmin.x, bmax.y, bmin.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmax.x, bmax.y, bmin.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmin.x, bmin.y, bmax.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmax.x, bmin.y, bmax.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmin.x, bmax.y, bmax.z)),
                                        ch_matrix.transform_point3(Vec3::new(bmax.x, bmax.y, bmax.z)),
                                    ]
                                };
                                for cw in corners {
                                    let cc = vp * cw.extend(1.0);
                                    if cc.w > 1e-4 {
                                        let nd = cc.truncate() / cc.w;
                                        let nx = (nd.x + 1.0) * 0.5;
                                        let ny = (1.0 - nd.y) * 0.5;
                                        min_x = min_x.min(nx);
                                        min_y = min_y.min(ny);
                                        max_x = max_x.max(nx);
                                        max_y = max_y.max(ny);
                                    }
                                }
                                if min_x <= max_x && min_y <= max_y {
                                    self.last_projected_channels.push(ProjectedChannelGizmo {
                                        id: ch.id,
                                        name: ch.name.clone(),
                                        is_large_env,
                                        center_x: cx,
                                        center_y: cy,
                                        min_x,
                                        min_y,
                                        max_x,
                                        max_y,
                                        depth: ndc_c.z,
                                    });
                                }
                            }
                        }

                        // IK limbs of the active channel (model space + projected end joint).
                        if active_channel_id == Some(ch.id) && !ch_world.is_empty() {
                            let inv = ch_matrix.inverse();
                            self.last_active_limbs = sc
                                .ik_limbs
                                .iter()
                                .filter(|l| l.end < ch_world.len())
                                .map(|l| {
                                    let p = |i: usize| inv.transform_point3(ch_world[i].w_axis.truncate()).to_array();
                                    let we = ch_world[l.end].w_axis.truncate();
                                    let clip = vp * we.extend(1.0);
                                    let end_screen = (clip.w > 1e-4).then(|| {
                                        let ndc = clip.truncate() / clip.w;
                                        [(ndc.x + 1.0) * 0.5, (1.0 - ndc.y) * 0.5]
                                    });
                                    LimbPose { id: l.id.clone(), upper: p(l.upper), lower: p(l.lower), end: p(l.end), end_screen }
                                })
                                .collect();
                        }
                        // Project the active channel's joints for direct bone posing in the viewport.
                        if draw_overlays && active_channel_id == Some(ch.id) && !ch_world.is_empty() {
                            if let Some(skin) = sc.skins.first() {
                                for &j in &skin.joints {
                                    let name = &sc.nodes[j].name;
                                    if name.is_empty() {
                                        continue;
                                    }
                                    let wp = ch_world[j].transform_point3(Vec3::ZERO);
                                    let clip = vp * wp.extend(1.0);
                                    if clip.w <= 1e-4 {
                                        continue;
                                    }
                                    let ndc = clip.truncate() / clip.w;
                                    if ndc.z < -1.0 || ndc.z > 1.0 || ndc.x.abs() > 1.05 || ndc.y.abs() > 1.05 {
                                        continue;
                                    }
                                    let (_, wr, _) = ch_world[j].to_scale_rotation_translation();
                                    self.last_projected_bones.push(ProjectedBone {
                                        name: name.clone(),
                                        norm_x: (ndc.x + 1.0) * 0.5,
                                        norm_y: (1.0 - ndc.y) * 0.5,
                                        depth: ndc.z,
                                        world_rot: wr.normalize().to_array(),
                                    });
                                }
                            }
                        }

                        // Collect skeleton lines for the active channel only.
                        if active_channel_id == Some(ch.id)
                            && !ch_world.is_empty()
                            && (show_skeleton || ch.selected_bone.is_some())
                        {
                            for skin in &sc.skins {
                                for &j in &skin.joints {
                                    let is_sel = ch.selected_bone.as_deref() == Some(sc.nodes[j].name.as_str());
                                    if let Some(p) = sc.nodes[j].parent {
                                        let a = ch_world[j].transform_point3(Vec3::ZERO);
                                        let b = ch_world[p].transform_point3(Vec3::ZERO);
                                        if is_sel {
                                            active_sel_pts.push(a.to_array());
                                            active_sel_pts.push(b.to_array());
                                            let d = 0.06 * ch_scl;
                                            active_sel_pts.push([a.x - d, a.y, a.z]);
                                            active_sel_pts.push([a.x + d, a.y, a.z]);
                                            active_sel_pts.push([a.x, a.y - d, a.z]);
                                            active_sel_pts.push([a.x, a.y + d, a.z]);
                                            active_sel_pts.push([a.x, a.y, a.z - d]);
                                            active_sel_pts.push([a.x, a.y, a.z + d]);
                                        } else if show_skeleton {
                                            active_skel_pts.push(a.to_array());
                                            active_skel_pts.push(b.to_array());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if draw_overlays && (!active_skel_pts.is_empty() || !active_sel_pts.is_empty()) {
                    gl.disable(glow::DEPTH_TEST);
                    gl.use_program(Some(self.line_program));
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                        gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                    }
                    gl.bind_vertex_array(Some(self.skel_vao));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.skel_vbo));
                    if !active_skel_pts.is_empty() {
                        if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                            gl.uniform_4_f32(Some(&loc), 0.98, 0.65, 0.22, 1.0);
                        }
                        let bytes = std::slice::from_raw_parts(
                            active_skel_pts.as_ptr() as *const u8,
                            active_skel_pts.len() * 12,
                        );
                        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                        gl.draw_arrays(glow::LINES, 0, active_skel_pts.len() as i32);
                    }
                    if !active_sel_pts.is_empty() {
                        if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                            gl.uniform_4_f32(Some(&loc), 0.25, 0.95, 0.65, 1.0);
                        }
                        let bytes = std::slice::from_raw_parts(
                            active_sel_pts.as_ptr() as *const u8,
                            active_sel_pts.len() * 12,
                        );
                        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                        gl.draw_arrays(glow::LINES, 0, active_sel_pts.len() as i32);
                    }
                }
            } else {
            if render_mode == RenderMode::RaytracedLook || render_mode == RenderMode::Deadlock {
                let draw_shadow = self
                    .scene
                    .as_ref()
                    .map(|s| s.bounds_radius * char_scl <= 20.0)
                    .unwrap_or(true);
                if draw_shadow {
                    gl.enable(glow::BLEND);
                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                    gl.use_program(Some(self.line_program));
                    let shadow_vp = vp * Mat4::from_scale_rotation_translation(
                        Vec3::splat(char_scl),
                        Quat::IDENTITY,
                        Vec3::from(char_pos),
                    );
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                        gl.uniform_matrix_4_f32_slice(Some(&loc), false, shadow_vp.as_ref());
                    }
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                        if render_mode == RenderMode::Deadlock {
                            gl.uniform_4_f32(Some(&loc), 0.05, 0.06, 0.11, 0.38);
                        } else {
                            gl.uniform_4_f32(Some(&loc), 0.0, 0.0, 0.0, 0.42);
                        }
                    }
                    gl.bind_vertex_array(Some(self.shadow_vao));
                    gl.draw_arrays(glow::TRIANGLE_FAN, 0, self.shadow_vertex_count);
                    gl.disable(glow::BLEND);
                }
            }

            // Lazily decode only the active animation before immutable scene borrow.
            if let (Some(ref mut sc), Some(ref name)) = (&mut self.scene, &anim_name) {
                if let Some(&idx) = sc.anim_by_name.get(name) {
                    sc.ensure_anim_loaded(idx);
                }
            }

            if let Some(ref scene) = self.scene {
                let anim = anim_name
                    .as_deref()
                    .and_then(|n| scene.anim_by_name.get(n))
                    .map(|&idx| &scene.animations[idx]);
                // Combine facial pose from active custom clip (if any) + layered facial overrides.
                let clip_facial = anim.and_then(|a| {
                    a.facial_track.as_ref().map(|(tr, ease, clip_fps)| {
                        let cf = cur_time * clip_fps.max(1.0) + 1.0;
                        eval_facial_pose(tr, cf, *ease)
                    })
                });
                let override_facial = if use_facial_overrides && !facial_kfs.is_empty() {
                    Some(eval_facial_pose(&facial_kfs, editor_frame, bone_easing))
                } else {
                    None
                };
                let active_facial = combine_facial_poses(clip_facial, override_facial);
                let key_w = Self::face_key_weights(&scene.face_key_names, active_facial);

                let overrides_ref = if use_overrides && !bone_kfs.is_empty() {
                    Some((&bone_kfs, editor_frame, bone_easing))
                } else {
                    None
                };
                let all_baked_static = scene.skins.is_empty()
                    && !scene.primitives.is_empty()
                    && scene.primitives.iter().all(|p| p.is_baked_world);
                let world_mats_cow: std::borrow::Cow<'_, [Mat4]> = if all_baked_static {
                    std::borrow::Cow::Borrowed(&[])
                } else if anim.is_none() && overrides_ref.is_none() && active_facial.is_none() {
                    if char_matrix == Mat4::IDENTITY {
                        std::borrow::Cow::Borrowed(&scene.static_world_mats)
                    } else {
                        std::borrow::Cow::Owned(
                            scene
                                .static_world_mats
                                .iter()
                                .map(|m| char_matrix * *m)
                                .collect(),
                        )
                    }
                } else {
                    let mut wm =
                        evaluate_nodes(scene, anim, cur_time, overrides_ref, active_facial, None);
                    for m in &mut wm {
                        *m = char_matrix * *m;
                    }
                    std::borrow::Cow::Owned(wm)
                };
                let world_mats: &[Mat4] = &world_mats_cow;

                // Cache projected 2D bone positions & character-relative offsets for Animator picking/focus.
                if draw_overlays {
                    self.last_projected_bones.clear();
                    self.last_bone_local_offsets.clear();
                    if !world_mats.is_empty() && (!scene.skins.is_empty() || scene.nodes.len() <= 256) {
                    let mut seen_j: BTreeSet<usize> = BTreeSet::new();
                    let joint_iter: Vec<usize> = if let Some(skin) = scene.skins.first() {
                        skin.joints.clone()
                    } else {
                        (0..scene.nodes.len()).collect()
                    };
                    for j in joint_iter {
                        if !seen_j.insert(j) {
                            continue;
                        }
                        let name = &scene.nodes[j].name;
                        if name.is_empty() {
                            continue;
                        }
                        let wp = world_mats[j].transform_point3(Vec3::ZERO);
                        self.last_bone_local_offsets
                            .insert(name.clone(), wp - base_center);
                        let clip = vp * wp.extend(1.0);
                        if clip.w > 1e-4 {
                            let ndc = clip.truncate() / clip.w;
                            if ndc.z >= -1.0 && ndc.z <= 1.0 && ndc.x >= -1.05 && ndc.x <= 1.05 && ndc.y >= -1.05 && ndc.y <= 1.05 {
                                let (_, wr, _) = world_mats[j].to_scale_rotation_translation();
                                self.last_projected_bones.push(ProjectedBone {
                                    name: name.clone(),
                                    norm_x: (ndc.x + 1.0) * 0.5,
                                    norm_y: (1.0 - ndc.y) * 0.5,
                                    depth: ndc.z,
                                    world_rot: wr.normalize().to_array(),
                                });
                            }
                        }
                    }
                    }
                    // Project interactive 3D Face Editor control pins through the live posed head bone!
                    self.last_projected_face_pins.clear();
                    let eff_cal = scene.face_cal.with_offset(face_cal_offset);
                    if eff_cal.head_joint_idx >= 0 {
                        if let Some(skin0) = scene.skins.first() {
                            let hj = eff_cal.head_joint_idx as usize;
                            if let (Some(&head_node), Some(&inv_b)) = (skin0.joints.get(hj), skin0.inv_bind.get(hj)) {
                                let head_skin = world_mats[head_node] * inv_b;
                                let fp = active_facial.unwrap_or_default();
                                let sc = eff_cal.face_scale.clamp(0.55, 1.65);
                                let eye_x = eff_cal.eye_x();
                                let eye_y = eff_cal.eye_y();
                                let eye_z = eff_cal.eye_z();
                                let eye_r = eff_cal.eye_radius;
                                let brow_y = eff_cal.brow_y;
                                let nose_z = eff_cal.nose_pos.z;
                                let brow_z = nose_z.max(eye_z + eye_r).min(nose_z) - 0.012 * sc;
                                let my = eff_cal.mouth_pos.y;
                                let mz = eff_cal.mouth_pos.z;
                                let mhw = eff_cal.mouth_half_w;
                                let cy = eff_cal.chin_y;

                                let proj_pt = |bind_rel: Vec3| -> Option<(f32, f32, f32)> {
                                    let wp = head_skin.transform_point3(eff_cal.head_origin + bind_rel);
                                    let clip = vp * wp.extend(1.0);
                                    if clip.w > 1e-4 {
                                        let ndc = clip.truncate() / clip.w;
                                        if ndc.z >= -1.0 && ndc.z <= 1.0 && ndc.x >= -1.05 && ndc.x <= 1.05 && ndc.y >= -1.05 && ndc.y <= 1.05 {
                                            return Some(((ndc.x + 1.0) * 0.5, (1.0 - ndc.y) * 0.5, ndc.z));
                                        }
                                    }
                                    None
                                };

                                // Compute camera-aligned 2D screen basis for intuitive dragging from any orbit angle!
                                if let (Some(c0), Some(cx), Some(cu)) = (
                                    proj_pt(Vec3::new(0.0, eye_y, nose_z)),
                                    proj_pt(Vec3::new(0.08 * sc, eye_y, nose_z)),
                                    proj_pt(Vec3::new(0.0, eye_y + 0.08 * sc, nose_z)),
                                ) {
                                    let rx = cx.0 - c0.0;
                                    let ry = cx.1 - c0.1;
                                    let rlen = (rx * rx + ry * ry).sqrt();
                                    let ux = cu.0 - c0.0;
                                    let uy = cu.1 - c0.1;
                                    let ulen = (ux * ux + uy * uy).sqrt();
                                    if rlen > 1e-4 && ulen > 1e-4 {
                                        self.last_face_screen_basis = FaceScreenBasis {
                                            right_x: rx / rlen,
                                            right_y: ry / rlen,
                                            up_x: ux / ulen,
                                            up_y: uy / ulen,
                                            face_norm_scale: ((rlen + ulen) * 0.5).clamp(0.04, 0.50),
                                        };
                                    }
                                }

                                let sm_l = fp.eff_smile_l();
                                let sm_r = fp.eff_smile_r();
                                let br_l = fp.eff_brow_l();
                                let br_r = fp.eff_brow_r();

                                let pin_specs: [(&'static str, Option<&'static str>, FacePinGroup, Vec3, Vec3); 13] = [
                                    (
                                        "brow_in_l",
                                        Some("brow_in_r"),
                                        FacePinGroup::Brow,
                                        Vec3::new(eye_x * 0.50, brow_y, brow_z + 0.012 * sc),
                                        Vec3::new(-fp.brow_angry * 0.006 * sc, (br_l - fp.brow_angry * 1.05 + fp.brow_sad * 0.95) * 0.012 * sc, 0.0),
                                    ),
                                    (
                                        "brow_in_r",
                                        Some("brow_in_l"),
                                        FacePinGroup::Brow,
                                        Vec3::new(-eye_x * 0.50, brow_y, brow_z + 0.012 * sc),
                                        Vec3::new(fp.brow_angry * 0.006 * sc, (br_r - fp.brow_angry * 1.05 + fp.brow_sad * 0.95) * 0.012 * sc, 0.0),
                                    ),
                                    (
                                        "brow_out_l",
                                        Some("brow_out_r"),
                                        FacePinGroup::Brow,
                                        Vec3::new(eye_x * 1.28, brow_y, brow_z + 0.004 * sc),
                                        Vec3::new(0.0, (br_l + fp.brow_angry * 0.32 - fp.brow_sad * 0.65) * 0.012 * sc, 0.0),
                                    ),
                                    (
                                        "brow_out_r",
                                        Some("brow_out_l"),
                                        FacePinGroup::Brow,
                                        Vec3::new(-eye_x * 1.28, brow_y, brow_z + 0.004 * sc),
                                        Vec3::new(0.0, (br_r + fp.brow_angry * 0.32 - fp.brow_sad * 0.65) * 0.012 * sc, 0.0),
                                    ),
                                    (
                                        "lid_l",
                                        Some("lid_r"),
                                        FacePinGroup::Eyelid,
                                        Vec3::new(eye_x, eye_y + eye_r * 0.52, eye_z + eye_r + 0.012 * sc),
                                        Vec3::new(0.0, (-fp.blink_l * 0.72 + fp.eye_wide * 0.42) * eye_r, 0.0),
                                    ),
                                    (
                                        "lid_r",
                                        Some("lid_l"),
                                        FacePinGroup::Eyelid,
                                        Vec3::new(-eye_x, eye_y + eye_r * 0.52, eye_z + eye_r + 0.012 * sc),
                                        Vec3::new(0.0, (-fp.blink_r * 0.72 + fp.eye_wide * 0.42) * eye_r, 0.0),
                                    ),
                                    (
                                        "gaze",
                                        None,
                                        FacePinGroup::Gaze,
                                        Vec3::new(0.0, eye_y, nose_z + 0.048 * sc),
                                        Vec3::new(fp.eye_gaze_x * 0.032 * sc, fp.eye_gaze_y * 0.024 * sc, 0.0),
                                    ),
                                    (
                                        "cheek_l",
                                        Some("cheek_r"),
                                        FacePinGroup::Cheek,
                                        Vec3::new((mhw + 0.018 * sc).max(eye_x * 1.12), my + (eye_y - my) * 0.42, mz - 0.006 * sc),
                                        Vec3::new(fp.cheek_puff * 0.012 * sc, (fp.squint * 0.010 + sm_l.max(0.0) * 0.006) * sc, fp.cheek_puff * 0.006 * sc),
                                    ),
                                    (
                                        "cheek_r",
                                        Some("cheek_l"),
                                        FacePinGroup::Cheek,
                                        Vec3::new(-(mhw + 0.018 * sc).max(eye_x * 1.12), my + (eye_y - my) * 0.42, mz - 0.006 * sc),
                                        Vec3::new(-fp.cheek_puff * 0.012 * sc, (fp.squint * 0.010 + sm_r.max(0.0) * 0.006) * sc, fp.cheek_puff * 0.006 * sc),
                                    ),
                                    (
                                        "mouth_l",
                                        Some("mouth_r"),
                                        FacePinGroup::Mouth,
                                        Vec3::new(mhw, my, mz + 0.006 * sc),
                                        Vec3::new(
                                            (sm_l * 0.007 - fp.mouth_pucker * 0.010 + fp.mouth_shift * 0.009) * sc,
                                            sm_l * 0.013 * sc,
                                            (-sm_l * 0.006 + fp.mouth_pucker * 0.008) * sc,
                                        ),
                                    ),
                                    (
                                        "mouth_r",
                                        Some("mouth_l"),
                                        FacePinGroup::Mouth,
                                        Vec3::new(-mhw, my, mz + 0.006 * sc),
                                        Vec3::new(
                                            (-sm_r * 0.007 + fp.mouth_pucker * 0.010 + fp.mouth_shift * 0.009) * sc,
                                            sm_r * 0.013 * sc,
                                            (-sm_r * 0.006 + fp.mouth_pucker * 0.008) * sc,
                                        ),
                                    ),
                                    (
                                        "upper_lip",
                                        None,
                                        FacePinGroup::Mouth,
                                        Vec3::new(0.0, my + 0.012 * sc, mz + 0.012 * sc),
                                        Vec3::new(
                                            fp.mouth_shift * 0.008 * sc,
                                            (fp.upper_lip_up * 0.009 + fp.sneer * 0.008) * sc,
                                            fp.mouth_pucker * 0.009 * sc,
                                        ),
                                    ),
                                    (
                                        "jaw",
                                        None,
                                        FacePinGroup::Jaw,
                                        Vec3::new(0.0, my + (cy - my) * 0.68, mz + 0.008 * sc),
                                        Vec3::new(
                                            fp.jaw_shift * 0.012 * sc,
                                            (-fp.mouth_open * 0.025 - fp.lower_lip_dn * 0.007) * sc,
                                            -fp.mouth_open * 0.014 * sc,
                                        ),
                                    ),
                                ];

                                for (id, mirror_id, group, rest_rel, disp) in pin_specs {
                                    if let (Some((rx, ry, _)), Some((px, py, dz))) = (
                                        proj_pt(rest_rel),
                                        proj_pt(rest_rel + disp),
                                    ) {
                                        self.last_projected_face_pins.push(ProjectedFacePin {
                                            id,
                                            mirror_id,
                                            group,
                                            norm_x: px,
                                            norm_y: py,
                                            rest_norm_x: rx,
                                            rest_norm_y: ry,
                                            depth: dz,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                let removed_keys: Vec<String> = self
                    .override_gl_cache
                    .keys()
                    .filter(|k| !self.tex_overrides.contains_key(*k))
                    .cloned()
                    .collect();
                for k in removed_keys {
                    if let Some((_, _, _, old_t)) = self.override_gl_cache.remove(&k) {
                        gl.delete_texture(old_t);
                    }
                }

                // Refresh any new or modified texture overrides (checks path, mtime, and size).
                for (name, ov_path) in &self.tex_overrides {
                    let (mtime, fsize) = std::fs::metadata(ov_path)
                        .map(|m| (m.modified().ok(), m.len()))
                        .unwrap_or((None, 0));
                    let needs_reload = self
                        .override_gl_cache
                        .get(name)
                        .map(|(p, mt, sz, _)| p != ov_path || *mt != mtime || *sz != fsize)
                        .unwrap_or(true);
                    if needs_reload {
                        if let Ok(im) = image::open(ov_path) {
                            let rgba = im.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            if let Ok(new_t) = create_rgba_texture(gl, w as i32, h as i32, rgba.as_raw()) {
                                if let Some((_, _, _, old_t)) = self.override_gl_cache.insert(
                                    name.clone(),
                                    (ov_path.clone(), mtime, fsize, new_t),
                                ) {
                                    gl.delete_texture(old_t);
                                }
                            }
                        }
                    }
                }

                // Apply pending 3D brush strokes via GPU UV+PrimID pick pass & sub-upload dirty rects.
                if let Some(ref mut sess) = self.paint_session {
                    process_paint_session_gl(
                        gl,
                        scene,
                        &world_mats,
                        vp,
                        &hidden_parts,
                        self.pick_fbo,
                        self.pick_program,
                        self.joint_tex,
                        self.fbo_size,
                        fbo,
                        sess,
                    );
                }

                gl.use_program(Some(self.program));
                Self::upload_model_fx(gl, self.program, &ModelFx::default());
                let active_face_cal = scene.face_cal.with_offset(face_cal_offset);
                Self::upload_facial_uniforms_prog(gl, self.program, Some(&active_face_cal), active_facial);
                Self::upload_style_uniforms(gl, self.program, deadlock_style, stylized_style);
                Self::upload_shadow_uniforms(gl, self.program, shadow_vp, self.shadow_tex);
                Self::upload_key_shadow_uniforms(gl, self.program, key_shadow, self.key_shadow_tex);
                Self::bind_scene_env_maps(gl, self.program, Some(scene), scene.map_fog, self.black_tex, self.white_tex);
                self.upload_lights_uniforms(gl, use_custom_lights, &lights_snap, ambient_strength, &active_map_lights);
                game_lighting::bind(gl, self.program, scene.game_lighting.as_ref(), char_matrix);
                game_shadows::bind(gl, self.program, None, None);
                if let Some(loc) = gl.get_uniform_location(self.program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                if let Some(loc) = gl.get_uniform_location(self.program, "u_cam_pos") {
                    gl.uniform_3_f32(Some(&loc), cam_pos.x, cam_pos.y, cam_pos.z);
                }
                if let Some(loc) = gl.get_uniform_location(self.program, "u_mode") {
                    gl.uniform_1_i32(Some(&loc), mode_int);
                }

                // Two-pass rendering: opaque/masked meshes first (depth write ON),
                // then alpha-blended/glass meshes second.
                for pass in 0..2 {
                    let blend_pass = pass == 1;
                    if blend_pass {
                        gl.enable(glow::BLEND);
                        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                        gl.depth_mask(false);
                    }
                    for prim in &scene.primitives {
                        if hidden_parts.contains(&prim.part_id) || (prim.default_hidden && !show_alt_bodygroups) {
                            continue;
                        }
                        if (prim.alpha_mode >= 2 || prim.is_glass) != blend_pass {
                            continue;
                        }
                        if blend_pass {
                            // alpha_mode 3 = additive unlit card (glows, light shafts).
                            if prim.alpha_mode == 3 {
                                gl.blend_func(glow::ONE, glow::ONE);
                            } else {
                                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                            }
                        }
                        let is_skinned = prim.skin_idx.is_some();
                        if let Some(skin_idx) = prim.skin_idx {
                            let skin = &scene.skins[skin_idx];
                            upload_skin_texture(gl, self.joint_tex, skin, &world_mats);
                        } else {
                            upload_identity_texture(gl, self.joint_tex);
                        }

                        if let Some(loc) = gl.get_uniform_location(self.program, "u_face_role") {
                            gl.uniform_1_i32(Some(&loc), prim.face_role as i32);
                        }
                        Self::upload_morph_uniforms(gl, self.program, prim, &key_w);
                        if let Some(loc) = gl.get_uniform_location(self.program, "u_is_skinned") {
                            gl.uniform_1_i32(Some(&loc), if is_skinned { 1 } else { 0 });
                        }
                        if let Some(loc) = gl.get_uniform_location(self.program, "u_model") {
                            let m = if prim.is_baked_world {
                                char_matrix
                            } else {
                                world_mats[prim.node_idx]
                            };
                            gl.uniform_matrix_4_f32_slice(Some(&loc), false, m.as_ref());
                        }

                        let active_tex = prim
                            .tex_name
                            .as_deref()
                            .and_then(|nm| {
                                if let Some(ref sess) = self.paint_session {
                                    if let Some(layer) = sess.layers.get(nm) {
                                        if let Some(t) = layer.gl_tex {
                                            return Some(t);
                                        }
                                    }
                                }
                                self.override_gl_cache.get(nm).map(|(_, _, _, t)| *t)
                            })
                            .or(prim.tex)
                            .unwrap_or(self.white_tex);

                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(glow::TEXTURE_2D, Some(active_tex));
                        if let Some(loc) = gl.get_uniform_location(self.program, "u_albedo") {
                            gl.uniform_1_i32(Some(&loc), 0);
                        }

                        gl.active_texture(glow::TEXTURE1);
                        gl.bind_texture(glow::TEXTURE_2D, Some(self.joint_tex));
                        if let Some(loc) = gl.get_uniform_location(self.program, "u_joint_tex") {
                            gl.uniform_1_i32(Some(&loc), 1);
                        }

                        Self::bind_material_pbr_uniforms(
                            gl,
                            self.program,
                            prim,
                            self.default_orm_tex,
                            self.white_tex,
                            self.black_tex,
                            self.default_normal_tex,
                            None,
                        );

                        gl.bind_vertex_array(Some(prim.vao));
                        gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
                    }
                    if blend_pass {
                        gl.depth_mask(true);
                        gl.disable(glow::BLEND);
                    }
                }

                if draw_overlays && (show_skeleton || selected_bone.is_some()) {
                    let mut bone_pts: Vec<[f32; 3]> = Vec::new();
                    let mut sel_pts: Vec<[f32; 3]> = Vec::new();
                    for skin in &scene.skins {
                        for &j in &skin.joints {
                            let is_sel = selected_bone.as_deref() == Some(scene.nodes[j].name.as_str());
                            if let Some(p) = scene.nodes[j].parent {
                                let a = world_mats[j].transform_point3(Vec3::ZERO);
                                let b = world_mats[p].transform_point3(Vec3::ZERO);
                                if is_sel {
                                    sel_pts.push(a.to_array());
                                    sel_pts.push(b.to_array());
                                    let d = 0.06 * char_scl;
                                    sel_pts.push([a.x - d, a.y, a.z]);
                                    sel_pts.push([a.x + d, a.y, a.z]);
                                    sel_pts.push([a.x, a.y - d, a.z]);
                                    sel_pts.push([a.x, a.y + d, a.z]);
                                    sel_pts.push([a.x, a.y, a.z - d]);
                                    sel_pts.push([a.x, a.y, a.z + d]);
                                } else if show_skeleton {
                                    bone_pts.push(a.to_array());
                                    bone_pts.push(b.to_array());
                                }
                            }
                        }
                    }

                    if !bone_pts.is_empty() || !sel_pts.is_empty() {
                        gl.disable(glow::DEPTH_TEST);
                        gl.use_program(Some(self.line_program));
                        if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                            gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                        }
                        gl.bind_vertex_array(Some(self.skel_vao));
                        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.skel_vbo));

                        if !bone_pts.is_empty() {
                            if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                                gl.uniform_4_f32(Some(&loc), 0.98, 0.65, 0.22, 1.0);
                            }
                            let bytes = std::slice::from_raw_parts(
                                bone_pts.as_ptr() as *const u8,
                                bone_pts.len() * 12,
                            );
                            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                            gl.draw_arrays(glow::LINES, 0, bone_pts.len() as i32);
                        }

                        if !sel_pts.is_empty() {
                            if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                                gl.uniform_4_f32(Some(&loc), 0.25, 0.95, 0.65, 1.0);
                            }
                            let bytes = std::slice::from_raw_parts(
                                sel_pts.as_ptr() as *const u8,
                                sel_pts.len() * 12,
                            );
                            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                            gl.draw_arrays(glow::LINES, 0, sel_pts.len() as i32);
                        }
                    }
                }
            }
            }

            // The map's own baked effects (game_particles.rs), lit, fogged and tonemapped like the map.
            if use_editor_channels && bg_kind == BackgroundKind::Env3D && !dbg_skip("game_particles") {
                let env_mat = Mat4::from_scale_rotation_translation(
                    Vec3::splat(env_scale.max(0.005)),
                    Quat::from_rotation_y(env_rot_y.to_radians()),
                    Vec3::from(env_pos),
                );
                let prog = self.game_particle_program;
                let (white, shadow_tex) = (self.white_tex, self.game_shadow_tex);
                let (scene_fbo, fbo_size) = (self.fbo, self.fbo_size);
                // The editor's time, so renders are repeatable (the loops are seamless).
                let t_sec = (editor_frame - 1.0).max(0.0) / editor_fps.max(1.0);
                if let Some(env) = self.env_scene.as_mut() {
                    if let (Some(p), Some(g)) = (env.game_particles.as_mut(), env.game_lighting.as_ref()) {
                        gl.use_program(Some(prog));
                        game_lighting::bind(gl, prog, Some(g), env_mat);
                        game_shadows::bind(gl, prog, game_shadow.as_ref(), shadow_tex);
                        if let Some(loc) = gl.get_uniform_location(prog, "u_vp") {
                            gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                        }
                        if let Some(loc) = gl.get_uniform_location(prog, "u_cam_pos") {
                            gl.uniform_3_f32(Some(&loc), cam_pos.x, cam_pos.y, cam_pos.z);
                        }
                        let inv = view.inverse();
                        let cam = game_particles::Camera {
                            pos: cam_pos,
                            right: inv.x_axis.truncate().normalize(),
                            up: inv.y_axis.truncate().normalize(),
                            forward: -inv.z_axis.truncate().normalize(),
                        };
                        let scene_depth = scene_fbo.map(|fbo| game_particles::SceneDepth { fbo, size: fbo_size, near_far: depth_near_far });
                        game_particles::draw(gl, prog, p, env_mat, &cam, t_sec, white, scene_depth.as_ref());
                    }
                }
            }

            // Render 3D Particle Emitters (User Emitters + Active Map Atmospheric FX)
            if (!particles_snap.is_empty() || !active_map_particles.is_empty()) && !dbg_skip("particles") {
                gl.enable(glow::DEPTH_TEST);
                gl.depth_mask(false);
                gl.enable(glow::PROGRAM_POINT_SIZE);
                gl.enable(glow::BLEND);
                gl.use_program(Some(self.particle_program));
                if let Some(loc) = gl.get_uniform_location(self.particle_program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                let proj_scale = self.fbo_size.1 as f32 / (2.0 * (fov_deg.clamp(15.0, 110.0).to_radians() * 0.5).tan());
                if let Some(loc) = gl.get_uniform_location(self.particle_program, "u_proj_scale") {
                    gl.uniform_1_f32(Some(&loc), proj_scale);
                }

                let t_sec = if use_editor_channels {
                    (editor_frame - 1.0).max(0.0) / editor_fps.max(1.0)
                } else {
                    self.created_at.elapsed().as_secs_f32()
                };
                let f_i = editor_frame.round() as i32;

                for (idx, em) in particles_snap.iter().enumerate() {
                    if !em.enabled {
                        continue;
                    }
                    if f_i < em.start_frame || f_i > em.end_frame {
                        continue;
                    }
                    let verts = simulate_emitter_particles(em, t_sec, idx as u32);
                    if verts.is_empty() {
                        continue;
                    }

                    if em.additive {
                        gl.blend_func(glow::SRC_ALPHA, glow::ONE);
                    } else {
                        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                    }

                    let tex_opt = sprite_tex_ids.get(idx).copied().flatten();
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(tex_opt.unwrap_or(self.white_tex)));
                    if let Some(loc) = gl.get_uniform_location(self.particle_program, "u_sprite") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.particle_program, "u_has_tex") {
                        gl.uniform_1_i32(Some(&loc), if tex_opt.is_some() { 1 } else { 0 });
                    }

                    gl.bind_vertex_array(Some(self.part_vao));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.part_vbo));
                    let bytes = std::slice::from_raw_parts(
                        verts.as_ptr() as *const u8,
                        std::mem::size_of_val(verts.as_slice()),
                    );
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                    gl.draw_arrays(glow::POINTS, 0, verts.len() as i32);
                }

                for (midx, (m_mat, m_scl, em)) in active_map_particles.iter().enumerate() {
                    if !em.enabled {
                        continue;
                    }
                    let mut verts = simulate_emitter_particles(em, t_sec, 10_000 + midx as u32);
                    if verts.is_empty() {
                        continue;
                    }
                    for v in &mut verts {
                        let wp = m_mat.transform_point3(Vec3::from(v.pos));
                        v.pos = wp.to_array();
                        v.size *= (*m_scl).max(0.05);
                    }

                    if em.additive {
                        gl.blend_func(glow::SRC_ALPHA, glow::ONE);
                    } else {
                        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                    }

                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.white_tex));
                    if let Some(loc) = gl.get_uniform_location(self.particle_program, "u_sprite") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }
                    if let Some(loc) = gl.get_uniform_location(self.particle_program, "u_has_tex") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }

                    gl.bind_vertex_array(Some(self.part_vao));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.part_vbo));
                    let bytes = std::slice::from_raw_parts(
                        verts.as_ptr() as *const u8,
                        std::mem::size_of_val(verts.as_slice()),
                    );
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                    gl.draw_arrays(glow::POINTS, 0, verts.len() as i32);
                }

                gl.depth_mask(true);
                gl.disable(glow::PROGRAM_POINT_SIZE);
                gl.disable(glow::BLEND);
            }

            // Selected VFX marker: amber 3D cross + ring so the user sees which
            // emitter the VFX panel is editing.
            if draw_overlays {
                if let Some(hp) = highlight_pos {
                    let r = (distance * 0.045).clamp(0.08, 6.0);
                    let mut pts: Vec<[f32; 3]> = Vec::with_capacity(6 + 64);
                    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                        pts.push((hp - axis * r).to_array());
                        pts.push((hp + axis * r).to_array());
                    }
                    let n = 32;
                    for i in 0..n {
                        let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
                        let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
                        pts.push((hp + Vec3::new(a0.cos(), 0.0, a0.sin()) * r * 0.75).to_array());
                        pts.push((hp + Vec3::new(a1.cos(), 0.0, a1.sin()) * r * 0.75).to_array());
                    }
                    gl.disable(glow::DEPTH_TEST);
                    gl.use_program(Some(self.line_program));
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                        gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                    }
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                        gl.uniform_4_f32(Some(&loc), 1.0, 0.72, 0.18, 1.0);
                    }
                    gl.bind_vertex_array(Some(self.skel_vao));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.skel_vbo));
                    let bytes = std::slice::from_raw_parts(pts.as_ptr() as *const u8, pts.len() * 12);
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                    gl.draw_arrays(glow::LINES, 0, pts.len() as i32);
                    gl.enable(glow::DEPTH_TEST);
                }
            }

            if draw_overlays && use_custom_lights && show_light_gizmos {
                gl.disable(glow::DEPTH_TEST);
                gl.use_program(Some(self.line_program));
                if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                gl.bind_vertex_array(Some(self.skel_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.skel_vbo));

                for l in lights_snap.iter().filter(|l| l.enabled) {
                    let pts: Vec<[f32; 3]> = match l.kind {
                        LightKind::Point => {
                            let p = l.pos;
                            let r = 0.14;
                            vec![
                                [p[0] - r, p[1], p[2]], [p[0] + r, p[1], p[2]],
                                [p[0], p[1] - r, p[2]], [p[0], p[1] + r, p[2]],
                                [p[0], p[1], p[2] - r], [p[0], p[1], p[2] + r],
                            ]
                        }
                        LightKind::Sun => {
                            let d = l.sun_direction();
                            let start = base_center + d * 2.6;
                            let end = base_center + d * 1.6;
                            vec![start.to_array(), end.to_array()]
                        }
                    };
                    if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                        gl.uniform_4_f32(Some(&loc), l.color[0], l.color[1], l.color[2], 1.0);
                    }
                    let bytes = std::slice::from_raw_parts(pts.as_ptr() as *const u8, pts.len() * 12);
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                    gl.draw_arrays(glow::LINES, 0, pts.len() as i32);
                }

                // Project each light's handle point to screen so the viewport can
                // draw a draggable handle and the user never touches X/Y/Z.
                for (i, l) in lights_snap.iter().enumerate() {
                    if !l.enabled {
                        continue;
                    }
                    let handle = match l.kind {
                        LightKind::Point => Vec3::from(l.pos),
                        LightKind::Sun => base_center + l.sun_direction() * 2.1,
                    };
                    let clip = vp * handle.extend(1.0);
                    if clip.w <= 1e-4 {
                        continue;
                    }
                    let ndc = clip.truncate() / clip.w;
                    self.last_projected_lights.push(ProjectedLight {
                        index: i,
                        is_sun: l.kind == LightKind::Sun,
                        color: l.color,
                        norm_x: (ndc.x + 1.0) * 0.5,
                        norm_y: (1.0 - ndc.y) * 0.5,
                        depth: ndc.z,
                    });
                }
            }

            // Game bloom (game-lit maps): bright pass into a quarter-res mip chain.
            let game_bloom_exposure = if use_editor_channels
                && bg_kind == BackgroundKind::Env3D
                && mode_int == 4
                && std::env::var_os("SOF_POST_OFF").is_none()
                && std::env::var_os("SOF_NO_BLOOM").is_none()
            {
                self.env_scene.as_ref().and_then(|e| e.game_lighting.as_ref()).map(|g| (game_lighting::exposure_scale(g.exposure), g.exposure.exp2()))
            } else {
                None
            };
            if let Some((exp, ev)) = game_bloom_exposure {
                let want = ((self.fbo_size.0 / 4).max(1), (self.fbo_size.1 / 4).max(1));
                if self.game_bloom.as_ref().is_some_and(|b| b.size != want) {
                    if let Some(b) = self.game_bloom.take() {
                        b.delete(gl);
                    }
                }
                if self.game_bloom.is_none() {
                    self.game_bloom = game_bloom::BloomTarget::new(gl, self.fbo_size);
                }
                if let Some(b) = &self.game_bloom {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(b.fbo));
                    gl.viewport(0, 0, b.size.0, b.size.1);
                    gl.disable(glow::DEPTH_TEST);
                    gl.disable(glow::BLEND);
                    gl.disable(glow::SCISSOR_TEST);
                    gl.use_program(Some(self.bloom_program));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(fbo_color));
                    if let Some(loc) = gl.get_uniform_location(self.bloom_program, "u_tex") {
                        gl.uniform_1_i32(Some(&loc), 0);
                    }
                    game_bloom::bind_common(gl, self.bloom_program, true, exp, ev);
                    gl.bind_vertex_array(Some(self.quad_vao));
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                    gl.bind_vertex_array(None);
                    gl.bind_texture(glow::TEXTURE_2D, Some(b.tex));
                    gl.generate_mipmap(glow::TEXTURE_2D);
                    gl.bind_texture(glow::TEXTURE_2D, None);
                }
            }

            // Blit FBO + apply live Video Editor Post-FX shader
            gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
            gl.viewport(vp_rect[0], vp_rect[1], vp_rect[2], vp_rect[3]);
            gl.disable(glow::DEPTH_TEST);
            // Define the scissor box to the full destination rect. Without this
            // the blit inherits whatever scissor egui last set (the visible
            // viewport region), which crops captures to a partial/black frame.
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(vp_rect[0], vp_rect[1], vp_rect[2], vp_rect[3]);
            gl.use_program(Some(self.quad_program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(fbo_color));
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_tex") {
                gl.uniform_1_i32(Some(&loc), 0);
            }
            match (game_bloom_exposure, self.game_bloom.as_ref()) {
                (Some((exp, ev)), Some(b)) => {
                    gl.active_texture(glow::TEXTURE0 + game_bloom::UNIT);
                    gl.bind_texture(glow::TEXTURE_2D, Some(b.tex));
                    gl.active_texture(glow::TEXTURE0);
                    if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_gbloom") {
                        gl.uniform_1_i32(Some(&loc), game_bloom::UNIT as i32);
                    }
                    game_bloom::bind_common(gl, self.quad_program, true, exp, ev);
                }
                _ => game_bloom::bind_common(gl, self.quad_program, false, 1.0, 1.0),
            }

            let mut fade_alpha = 1.0_f32;
            if use_post_fx {
                if post_fx.fade_in_frames > 0 && editor_frame <= post_fx.fade_in_frames as f32 {
                    fade_alpha *= ((editor_frame - 1.0) / post_fx.fade_in_frames as f32).clamp(0.0, 1.0);
                }
                let rem = editor_total_frames as f32 - editor_frame;
                if post_fx.fade_out_frames > 0 && rem < post_fx.fade_out_frames as f32 {
                    fade_alpha *= (rem / post_fx.fade_out_frames as f32).clamp(0.0, 1.0);
                }
            }

            let dl_bloom = if render_mode == RenderMode::Deadlock && game_bloom_exposure.is_none() {
                deadlock_style.bloom_strength.clamp(0.0, 0.85)
            } else {
                0.0
            };
            let post_off = std::env::var_os("SOF_POST_OFF").is_some();
            let fx_active = if !post_off && (use_post_fx || dl_bloom > 0.01) { 1 } else { 0 };
            // Stylized ink contours / Deadlock SSAO: depth texture on unit 2.
            let ink_on = stylized && self.fbo_depth.is_some();
            let ssao_on = !post_off
                && render_mode == RenderMode::Deadlock
                && deadlock_style.ssao_enabled
                && deadlock_style.ssao_strength > 0.001
                && self.fbo_depth.is_some();
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_ssao") {
                if ssao_on {
                    let proj_scale =
                        self.fbo_size.1 as f32 / (2.0 * (fov_deg.clamp(15.0, 110.0).to_radians() * 0.5).tan());
                    gl.uniform_4_f32(
                        Some(&loc),
                        1.0,
                        deadlock_style.ssao_radius.clamp(0.05, 2.0),
                        deadlock_style.ssao_strength.clamp(0.0, 2.0),
                        proj_scale,
                    );
                } else {
                    gl.uniform_4_f32(Some(&loc), 0.0, 0.5, 0.0, 1.0);
                }
            }
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_ink") {
                if ink_on {
                    gl.uniform_4_f32(
                        Some(&loc),
                        1.0,
                        stylized_style.line_width.clamp(0.5, 4.0),
                        stylized_style.line_strength.clamp(0.0, 1.0),
                        stylized_style.detail_lines.clamp(0.0, 1.0),
                    );
                } else {
                    gl.uniform_4_f32(Some(&loc), 0.0, 1.0, 0.0, 0.0);
                }
            }
            if ink_on {
                if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_ink_color") {
                    let c = stylized_style.ink_color;
                    gl.uniform_3_f32(Some(&loc), c[0], c[1], c[2]);
                }
            }
            if ink_on || ssao_on {
                if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_near_far") {
                    gl.uniform_2_f32(Some(&loc), depth_near_far.0, depth_near_far.1);
                }
                if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_depth") {
                    gl.uniform_1_i32(Some(&loc), 2);
                }
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, self.fbo_depth);
                gl.active_texture(glow::TEXTURE0);
            }
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_fx_active") {
                gl.uniform_1_i32(Some(&loc), fx_active);
            }
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_texel") {
                gl.uniform_2_f32(Some(&loc), 1.0 / self.fbo_size.0 as f32, 1.0 / self.fbo_size.1 as f32);
            }
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_grade") {
                if use_post_fx {
                    gl.uniform_4_f32(Some(&loc), post_fx.exposure, post_fx.contrast, post_fx.saturation, post_fx.temperature);
                } else {
                    gl.uniform_4_f32(Some(&loc), 0.0, 1.0, 1.0, 0.0);
                }
            }
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_fx") {
                if use_post_fx {
                    gl.uniform_4_f32(Some(&loc), (post_fx.bloom + dl_bloom).min(1.5), post_fx.vignette, post_fx.grain, post_fx.chromatic_aberration);
                } else {
                    gl.uniform_4_f32(Some(&loc), dl_bloom, 0.0, 0.0, 0.0);
                }
            }
            if let Some(loc) = gl.get_uniform_location(self.quad_program, "u_frame_fx") {
                let lb = if use_post_fx { post_fx.letterbox } else { 0.0 };
                gl.uniform_3_f32(Some(&loc), lb, fade_alpha, editor_frame * 0.137);
            }
            self.bind_color_grade(gl);

            gl.bind_vertex_array(Some(self.quad_vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 6);
            gl.bind_vertex_array(None);
            if ink_on || ssao_on {
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_3D, None);
            gl.active_texture(glow::TEXTURE0);
        }
    }

    /// Queue a frame to be captured to a PNG file on the GL thread.
    pub fn enqueue_capture(&mut self, req: CaptureRequest) {
        self.capture_queue.push_back(req);
    }

    /// Total captures completed since start (monotonic). Polled by the app to
    /// know when a queued frame has finished so it can advance the timeline.
    pub fn captures_done(&self) -> u64 {
        self.capture_done
    }

    /// Whether any captures are still queued.
    #[allow(dead_code)]
    pub fn captures_pending(&self) -> bool {
        !self.capture_queue.is_empty()
    }

    /// Process one queued capture (if any) using the current `settings` state.
    /// Called from inside the egui paint callback where `gl` is current.
    pub fn drain_one_capture(&mut self, gl: &glow::Context) {
        let Some(req) = self.capture_queue.pop_front() else {
            return;
        };
        if let Some(img) = self.capture_rgba(gl, req.w, req.h) {
            if let Some(parent) = req.out.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = img.save(&req.out);
        }
        self.capture_done = self.capture_done.wrapping_add(1);
    }

    /// Render the current scene (as configured in `settings`) to an offscreen
    /// FBO of size `w`x`h` and read back the pixels. Used by Export so the
    /// output is exactly what the user sees in the Editor viewport.
    pub fn capture_rgba(&mut self, gl: &glow::Context, w: i32, h: i32) -> Option<image::RgbaImage> {
        // Match the internal scene FBO cap (ensure_fbo clamps to 4096) so the
        // blit fully covers the capture target.
        let w = w.clamp(16, 4096);
        let h = h.clamp(16, 4096);
        unsafe {
            // (Re)create the capture FBO/texture if the size changed.
            if self.capture_size != (w, h) || self.capture_fbo.is_none() {
                if let Some(f) = self.capture_fbo.take() {
                    gl.delete_framebuffer(f);
                }
                if let Some(t) = self.capture_tex.take() {
                    gl.delete_texture(t);
                }
                let fbo = gl.create_framebuffer().ok()?;
                let tex = gl.create_texture().ok()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    None,
                );
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(tex),
                    0,
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                self.capture_fbo = Some(fbo);
                self.capture_tex = Some(tex);
                self.capture_size = (w, h);
            }

            let capture_fbo = self.capture_fbo?;

            // Bind the capture FBO as the active draw target and render WITHOUT
            // editor overlays (no grid, skeleton, bone selection cross, or light gizmos).
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(capture_fbo));
            self.paint_internal(gl, [0, 0, w, h], false);

            // Read pixels back from the capture FBO.
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(capture_fbo));
            let mut buf = vec![0u8; (w * h * 4) as usize];
            gl.read_pixels(
                0,
                0,
                w,
                h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(&mut buf),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            // OpenGL returns rows bottom-to-top; flip to top-down for image crates.
            let mut img = image::RgbaImage::new(w as u32, h as u32);
            let stride = (w * 4) as usize;
            for y in 0..h as usize {
                let src = &buf[(h as usize - 1 - y) * stride..][..stride];
                let dst_row = img.as_mut();
                dst_row[y * stride..][..stride].copy_from_slice(src);
            }
            Some(img)
        }
    }
}



/// Development aid: `SOF_SKIP=shadow,particles,blend,characters,entities` skips those passes / channels.
fn dbg_skip(what: &str) -> bool {
    std::env::var("SOF_SKIP").is_ok_and(|v| v.split(',').any(|w| w == what))
}
