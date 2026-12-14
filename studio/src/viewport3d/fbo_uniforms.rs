//! Async scene-queue processing, offscreen FBO allocation (main, UV-pick, shadow),
//! and shader uniform/texture binding helpers for `ViewportRenderer`.

use super::*;

impl ViewportRenderer {
    pub(super) fn process_pending(&mut self, gl: &glow::Context) {
        if self.pending_clear {
            self.pending_clear = false;
            self.cancel_paint();
            Self::free_gpu_scene(gl, &mut self.scene);
            let mut g = self.settings.lock().unwrap();
            g.loaded_glb = None;
            g.active_anim_name = None;
        }
        let ready = self
            .async_load_result
            .try_lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some((gen, path, res)) = ready {
            if gen == self.load_gen {
                self.cancel_paint();
                Self::free_gpu_scene(gl, &mut self.scene);
                let uploaded = res.and_then(|cpu| upload_cpu_scene(gl, cpu));
                match uploaded {
                    Ok(mut scene) => {
                        inject_custom_animations(&mut scene, &self.custom_anims);
                        let mut guard = self.settings.lock().unwrap();
                        guard.loading_glb = None;
                        let is_hideout = is_hideout_map(&path);
                        guard.loaded_glb = Some(path);
                        guard.load_error = None;
                        if is_hideout {
                            let ch_scl = guard.char_scale.max(0.02);
                            let ch_q = Quat::from_euler(
                                EulerRot::XYZ,
                                guard.char_rot_deg[0].to_radians(),
                                guard.char_rot_deg[1].to_radians(),
                                guard.char_rot_deg[2].to_radians(),
                            );
                            let ch_mat = Mat4::from_scale_rotation_translation(
                                Vec3::splat(ch_scl),
                                ch_q,
                                Vec3::from(guard.char_pos),
                            );
                            let base_center = Vec3::from(guard.char_pos) + scene.bounds_center * ch_scl;
                            let target = ch_mat.transform_point3(Vec3::from(HIDEOUT_LOBBY_LOCAL))
                                + Vec3::new(0.0, 1.4, -2.2);
                            let pan = target - base_center;
                            guard.pan_x = pan.x;
                            guard.pan_y = pan.y;
                            guard.pan_z = pan.z;
                            guard.yaw = 0.25;
                            guard.pitch = 0.16;
                            guard.distance = 9.5;
                        } else {
                            guard.distance = if scene.bounds_radius > 20.0 {
                                (scene.bounds_radius * 0.65).clamp(8.0, 120.0)
                            } else {
                                (scene.bounds_radius * 2.5).clamp(0.42, 12.0)
                            };
                            guard.pan_x = 0.0;
                            guard.pan_y = 0.0;
                            guard.pan_z = 0.0;
                        }
                        guard.current_time = 0.0;
                        if let Some(ref wanted) = guard.active_anim_name {
                            if let Some(&idx) = scene.anim_by_name.get(wanted) {
                                guard.anim_duration = scene.animations[idx].duration.max(0.01);
                            } else if let Some(first) = pick_nice_default_anim(&scene.animations) {
                                guard.active_anim_name = Some(first.name.clone());
                                guard.anim_duration = first.duration.max(0.01);
                            }
                        } else if let Some(first) = pick_nice_default_anim(&scene.animations) {
                            guard.active_anim_name = Some(first.name.clone());
                            guard.anim_duration = first.duration.max(0.01);
                        }
                        self.scene = Some(scene);
                    }
                    Err(err) => {
                        let mut guard = self.settings.lock().unwrap();
                        guard.loading_glb = None;
                        guard.load_error = Some(err);
                        guard.loaded_glb = Some(path);
                    }
                }
            }
        }

        if let Some(anim_path) = self.pending_merge_anims.take() {
            let (use_ed_ch, active_ch_id) = {
                let g = self.settings.lock().unwrap();
                (g.use_editor_channels, g.active_channel_id)
            };
            let target_scene = if use_ed_ch {
                active_ch_id
                    .and_then(|id| self.editor_channel_scenes.get_mut(&id))
                    .and_then(|e| e.scene.as_mut())
            } else {
                self.scene.as_mut()
            };
            if let Some(scene) = target_scene {
                match merge_animations_from_gltf(scene, &anim_path) {
                    Ok(added) => {
                        let mut guard = self.settings.lock().unwrap();
                        guard.load_error = None;
                        if let Some(first_new) = added {
                            guard.active_anim_name = Some(first_new);
                            guard.current_time = 0.0;
                            guard.playing = true;
                        }
                    }
                    Err(e) => {
                        self.settings.lock().unwrap().load_error = Some(e);
                    }
                }
            }
        }

        if let Some((kind, path_opt)) = self.pending_bg.take() {
            self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
            let gen = self.bg_load_gen;
            Self::free_gpu_scene(gl, &mut self.env_scene);
            if let Some(tex) = self.bg_image_tex.take() {
                unsafe {
                    gl.delete_texture(tex);
                }
            }
            match (kind, path_opt) {
                (BackgroundKind::Image, Some(p)) => {
                    if let Ok(im) = image::open(&p) {
                        let im = if im.width() > 2048 || im.height() > 2048 {
                            im.resize(2048, 2048, FilterType::Triangle)
                        } else {
                            im
                        };
                        let rgba = im.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        if let Ok(tex) = unsafe { create_rgba_texture(gl, w as i32, h as i32, rgba.as_raw()) } {
                            self.bg_image_tex = Some(tex);
                            let mut g = self.settings.lock().unwrap();
                            g.bg_kind = BackgroundKind::Image;
                            g.bg_path = Some(p);
                            g.bg_panel_aspect = (w as f32 / h.max(1) as f32).clamp(0.2, 6.0);
                            g.loading_env = None;
                            g.load_error = None;
                        }
                    } else {
                        let mut g = self.settings.lock().unwrap();
                        g.loading_env = None;
                        g.load_error = Some("Failed loading background image.".to_string());
                    }
                }
                (BackgroundKind::Env3D, Some(p)) => {
                    {
                        let mut g = self.settings.lock().unwrap();
                        g.bg_kind = BackgroundKind::Env3D;
                        g.bg_path = Some(p.clone());
                        g.loading_env = Some(p.clone());
                        g.load_error = None;
                    }
                    let slot = Arc::clone(&self.async_bg_result);
                    std::thread::spawn(move || {
                        let res = load_cpu_scene(&p, 768, false);
                        if let Ok(mut g) = slot.lock() {
                            *g = Some((gen, p, res));
                        }
                    });
                }
                _ => {
                    let mut g = self.settings.lock().unwrap();
                    g.bg_kind = BackgroundKind::None;
                    g.bg_path = None;
                    g.loading_env = None;
                }
            }
        }

        // Complete async Env3D map load on GL thread
        let bg_ready = self
            .async_bg_result
            .try_lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some((gen, path, res)) = bg_ready {
            if gen == self.bg_load_gen {
                Self::free_gpu_scene(gl, &mut self.env_scene);
                match res.and_then(|cpu| upload_cpu_scene(gl, cpu)) {
                    Ok(env) => {
                        let env_center = env.bounds_center;
                        let env_radius = env.bounds_radius.max(0.5);
                        self.env_scene = Some(env);
                        let mut g = self.settings.lock().unwrap();
                        let is_hideout = is_hideout_map(&path);
                        g.bg_kind = BackgroundKind::Env3D;
                        g.bg_path = Some(path);
                        g.loading_env = None;
                        g.load_error = None;
                        let scl = g.env_scale.max(0.005);
                        let env_mat = Mat4::from_scale_rotation_translation(
                            Vec3::splat(scl),
                            Quat::from_rotation_y(g.env_rot_y.to_radians()),
                            Vec3::from(g.env_pos),
                        );
                        if is_hideout {
                            // Never dump the user 1,300m in the sky over Manhattan: frame straight
                            // inside the Hideout Lobby facing the Fortune Teller & central statues!
                            let use_ed_ch = g.use_editor_channels;
                            frame_camera_on_hideout_matrix(&mut g, env_mat, use_ed_ch);
                        } else {
                            let world_center = env_mat.transform_point3(env_center);
                            g.pan_x = world_center.x;
                            g.pan_y = world_center.y;
                            g.pan_z = world_center.z;
                            g.distance = (env_radius * scl * 1.6).clamp(6.0, 4000.0);
                        }
                    }
                    Err(e) => {
                        let mut g = self.settings.lock().unwrap();
                        g.loading_env = None;
                        g.load_error = Some(e);
                    }
                }
            }
        }

        // Sync persistent multi-channel Editor GPU pool: ONLY load added/changed
        // channels asynchronously and free removed ones; NEVER reload unchanged channels!
        if self.channel_specs_dirty {
            self.channel_specs_dirty = false;
            let desired_map: HashMap<u64, Option<PathBuf>> = self
                .desired_channel_specs
                .iter()
                .cloned()
                .collect();

            // 1. Remove channels that no longer exist or had their model cleared.
            let to_remove: Vec<u64> = self
                .editor_channel_scenes
                .keys()
                .copied()
                .filter(|id| !matches!(desired_map.get(id), Some(Some(_))))
                .collect();
            for id in to_remove {
                if let Some(mut entry) = self.editor_channel_scenes.remove(&id) {
                    Self::free_gpu_scene(gl, &mut entry.scene);
                }
            }
            if self.editor_channel_scenes.is_empty() {
                self.editor_camera_initialized = false;
            }

            // 2. Spawn async background load ONLY for newly added or path-changed channels.
            for (id, path_opt) in self.desired_channel_specs.clone() {
                let Some(path) = path_opt else { continue; };
                if let Some(existing) = self.editor_channel_scenes.get(&id) {
                    if existing.path == path {
                        continue; // Already loaded or loading -> ZERO reload!
                    }
                }
                if let Some(mut old) = self.editor_channel_scenes.remove(&id) {
                    Self::free_gpu_scene(gl, &mut old.scene);
                }
                self.channel_load_gen = self.channel_load_gen.wrapping_add(1);
                let gen = self.channel_load_gen;
                self.editor_channel_scenes.insert(
                    id,
                    EditorChannelGpu {
                        path: path.clone(),
                        load_gen: gen,
                        loading: true,
                        scene: None,
                    },
                );
                let slot = Arc::clone(&self.async_channel_results);
                std::thread::spawn(move || {
                    let res = load_cpu_scene(&path, 1024, true);
                    if let Ok(mut queue) = slot.lock() {
                        queue.push((id, gen, path, res));
                    }
                });
            }
        }

        // Complete any finished async Editor channel loads on the GL thread.
        let ch_ready: Vec<(u64, u64, PathBuf, Result<CpuScene, String>)> = self
            .async_channel_results
            .try_lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (id, gen, ch_path, res) in ch_ready {
            let matches_current = self
                .editor_channel_scenes
                .get(&id)
                .map(|e| e.load_gen == gen)
                .unwrap_or(false);
            if !matches_current {
                continue;
            }
            let uploaded = res.and_then(|cpu| upload_cpu_scene(gl, cpu));
            match uploaded {
                Ok(mut sc) => {
                    inject_custom_animations(&mut sc, &self.custom_anims);
                    let is_hideout = is_hideout_map(&ch_path);
                    if !self.editor_camera_initialized || is_hideout {
                        self.editor_camera_initialized = true;
                        let mut guard = self.settings.lock().unwrap();
                        if is_hideout {
                            let ch_mat = guard
                                .editor_channels
                                .iter()
                                .find(|c| c.id == id)
                                .map(|c| {
                                    let q = Quat::from_euler(
                                        EulerRot::XYZ,
                                        c.rot_deg[0].to_radians(),
                                        c.rot_deg[1].to_radians(),
                                        c.rot_deg[2].to_radians(),
                                    );
                                    Mat4::from_scale_rotation_translation(
                                        Vec3::splat(c.scale.max(0.02)),
                                        q,
                                        Vec3::from(c.pos),
                                    )
                                })
                                .unwrap_or(Mat4::IDENTITY);
                            frame_camera_on_hideout_matrix(&mut guard, ch_mat, true);
                        } else {
                            guard.distance = if sc.bounds_radius > 20.0 {
                                (sc.bounds_radius * 0.65).clamp(8.0, 120.0)
                            } else {
                                (sc.bounds_radius * 2.5).max(1.8)
                            };
                            if sc.bounds_radius > 20.0 {
                                guard.pan_x = sc.bounds_center.x;
                                guard.pan_y = sc.bounds_center.y - 1.0;
                                guard.pan_z = sc.bounds_center.z;
                            }
                        }
                    }
                    if let Some(entry) = self.editor_channel_scenes.get_mut(&id) {
                        Self::free_gpu_scene(gl, &mut entry.scene);
                        entry.loading = false;
                        entry.scene = Some(sc);
                    }
                    if let Ok(mut guard) = self.settings.lock() {
                        guard.load_error = None;
                    }
                }
                Err(e) => {
                    if let Some(entry) = self.editor_channel_scenes.get_mut(&id) {
                        entry.loading = false;
                    }
                    if let Ok(mut guard) = self.settings.lock() {
                        guard.load_error = Some(e);
                    }
                }
            }
        }
    }

    pub(super) fn get_or_load_sprite(&mut self, gl: &glow::Context, path: &str) -> Option<glow::NativeTexture> {
        if let Some(&t) = self.particle_tex_cache.get(path) {
            return Some(t);
        }
        let im = image::open(path).ok()?;
        let im = if im.width() > 256 || im.height() > 256 {
            im.resize(256, 256, FilterType::Triangle)
        } else {
            im
        };
        let rgba = im.to_rgba8();
        let (w, h) = rgba.dimensions();
        let tex = unsafe { create_rgba_texture(gl, w as i32, h as i32, rgba.as_raw()).ok()? };
        self.particle_tex_cache.insert(path.to_string(), tex);
        Some(tex)
    }

    pub(super) fn free_gpu_scene(gl: &glow::Context, slot: &mut Option<GpuScene>) {
        if let Some(scene) = slot.take() {
            unsafe {
                for p in scene.primitives {
                    gl.delete_vertex_array(p.vao);
                    gl.delete_buffer(p.vbo);
                    gl.delete_buffer(p.ebo);
                    if let Some(t) = p.morph_tex {
                        gl.delete_texture(t);
                    }
                }
                for t in scene.textures {
                    gl.delete_texture(t);
                }
            }
        }
    }

    pub(super) fn ensure_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) {
        let w = w.clamp(4, 4096);
        let h = h.clamp(4, 4096);
        if self.fbo_size == (w, h) && self.fbo.is_some() {
            return;
        }
        unsafe {
            if let Some(f) = self.fbo.take() {
                gl.delete_framebuffer(f);
            }
            if let Some(t) = self.fbo_color.take() {
                gl.delete_texture(t);
            }
            if let Some(r) = self.fbo_depth.take() {
                gl.delete_texture(r);
            }

            let Ok(fbo) = gl.create_framebuffer() else {
                return;
            };
            let Ok(color) = gl.create_texture() else {
                return;
            };
            let Ok(depth) = gl.create_texture() else {
                return;
            };

            gl.bind_texture(glow::TEXTURE_2D, Some(color));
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
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);

            gl.bind_texture(glow::TEXTURE_2D, Some(depth));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as i32,
                w,
                h,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                None,
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_COMPARE_MODE, glow::NONE as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);

            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color),
                0,
            );
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(depth),
                0,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            self.fbo = Some(fbo);
            self.fbo_color = Some(color);
            self.fbo_depth = Some(depth);
            self.fbo_size = (w, h);
        }
    }

    pub(super) fn ensure_pick_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) {
        let w = w.clamp(4, 4096);
        let h = h.clamp(4, 4096);
        if self.pick_size == (w, h) && self.pick_fbo.is_some() {
            return;
        }
        unsafe {
            if let Some(f) = self.pick_fbo.take() {
                gl.delete_framebuffer(f);
            }
            if let Some(t) = self.pick_tex.take() {
                gl.delete_texture(t);
            }
            if let Some(r) = self.pick_depth.take() {
                gl.delete_renderbuffer(r);
            }

            let Ok(fbo) = gl.create_framebuffer() else {
                return;
            };
            let Ok(tex) = gl.create_texture() else {
                return;
            };
            let Ok(depth) = gl.create_renderbuffer() else {
                return;
            };

            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA32F as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::FLOAT,
                None,
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);

            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);

            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            self.pick_fbo = Some(fbo);
            self.pick_tex = Some(tex);
            self.pick_depth = Some(depth);
            self.pick_size = (w, h);
        }
    }

    pub(super) fn ensure_shadow_fbo(&mut self, gl: &glow::Context) -> Option<(glow::NativeFramebuffer, glow::NativeTexture)> {
        if let (Some(f), Some(t)) = (self.shadow_fbo, self.shadow_tex) {
            return Some((f, t));
        }
        unsafe {
            let (fbo, tex) = Self::create_shadow_target(gl)?;
            self.shadow_fbo = Some(fbo);
            self.shadow_tex = Some(tex);
            Some((fbo, tex))
        }
    }

    pub(super) unsafe fn upload_shadow_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        shadow_vp: Option<Mat4>,
        shadow_tex: Option<glow::NativeTexture>,
    ) {
        if let (Some(svp), Some(stex)) = (shadow_vp, shadow_tex) {
            gl.active_texture(glow::TEXTURE5);
            gl.bind_texture(glow::TEXTURE_2D, Some(stex));
            if let Some(loc) = gl.get_uniform_location(program, "u_shadow_map") {
                gl.uniform_1_i32(Some(&loc), 5);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_shadow_vp") {
                gl.uniform_matrix_4_f32_slice(Some(&loc), false, svp.as_ref());
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_shadow_active") {
                gl.uniform_1_i32(Some(&loc), 1);
            }
        } else if let Some(loc) = gl.get_uniform_location(program, "u_shadow_active") {
            gl.uniform_1_i32(Some(&loc), 0);
        }
    }

    /// ARKit weights per scene shape key for a face pose (zeros when neutral).
    pub(super) fn face_key_weights(names: &[String], pose: Option<FacialPose>) -> Vec<f32> {
        let Some(p) = pose.filter(|p| !p.is_neutral()) else {
            return Vec::new();
        };
        if names.is_empty() {
            return Vec::new();
        }
        let w = super::face_arkit::from_facial_pose(&p);
        let get = |n: &str| w.get(n).copied().unwrap_or(0.0);
        names
            .iter()
            .map(|n| match n.split_once('_') {
                // In-between corrective "<key>_mid": peaks at its key's 0.5.
                Some((a, "mid")) if w.get(n.as_str()).is_none() => (1.0 - (2.0 * get(a) - 1.0).abs()).max(0.0),
                // Corrective combo "<keyA>_<keyB>" (eyeBlinkLeft_eyeLookUpLeft):
                // it fixes what the two keys do together, so it runs at their product.
                Some((a, b)) if w.get(n.as_str()).is_none() => get(a) * get(b),
                _ => get(n),
            })
            .collect()
    }

    /// Bind a primitive's shape keys (texture unit 12) with this frame's weights.
    pub(super) unsafe fn upload_morph_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        prim: &GpuPrimitive,
        key_weights: &[f32],
    ) {
        let active = prim.morph_tex.is_some()
            && !prim.morph_slots.is_empty()
            && prim.morph_slots.iter().any(|&k| key_weights.get(k as usize).copied().unwrap_or(0.0).abs() > 1e-4);
        if !active {
            if let Some(loc) = gl.get_uniform_location(program, "u_morph_count") {
                gl.uniform_1_i32(Some(&loc), 0);
            }
            return;
        }
        let slots = prim.morph_slots.len().min(64);
        let w: Vec<f32> = prim.morph_slots[..slots].iter().map(|&k| key_weights.get(k as usize).copied().unwrap_or(0.0)).collect();
        gl.active_texture(glow::TEXTURE12);
        gl.bind_texture(glow::TEXTURE_2D, prim.morph_tex);
        gl.active_texture(glow::TEXTURE0);
        if let Some(loc) = gl.get_uniform_location(program, "u_morph_tex") {
            gl.uniform_1_i32(Some(&loc), 12);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_morph_w") {
            gl.uniform_1_f32_slice(Some(&loc), &w);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_morph_width") {
            gl.uniform_1_i32(Some(&loc), prim.morph_width.max(1));
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_morph_rows") {
            gl.uniform_1_i32(Some(&loc), prim.morph_rows.max(1));
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_morph_count") {
            gl.uniform_1_i32(Some(&loc), slots as i32);
        }
    }

    pub(super) unsafe fn upload_facial_uniforms_prog(
        gl: &glow::Context,
        program: glow::NativeProgram,
        cal: Option<&FaceCalibration>,
        pose: Option<FacialPose>,
    ) {
        let pose = pose.map(|p| if cal.is_some_and(|c| !c.has_mouth) { p.without_mouth() } else { p });
        let active = match (cal, pose) {
            (Some(c), Some(p)) if c.head_joint_idx >= 0 && !c.has_full_face_bones && !p.is_neutral() => {
                Some((c, p))
            }
            _ => None,
        };
        if let Some(loc) = gl.get_uniform_location(program, "u_morph_count") {
            gl.uniform_1_i32(Some(&loc), 0);
        }
        let Some((c, p)) = active else {
            if let Some(loc) = gl.get_uniform_location(program, "u_face_active") {
                gl.uniform_1_i32(Some(&loc), 0);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_face_role") {
                gl.uniform_1_i32(Some(&loc), 0);
            }
            return;
        };

        if let Some(loc) = gl.get_uniform_location(program, "u_face_active") {
            gl.uniform_1_i32(Some(&loc), 1);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_head_joint") {
            gl.uniform_1_i32(Some(&loc), c.head_joint_idx);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_has_eyeball_mesh") {
            gl.uniform_1_i32(Some(&loc), if c.has_eyeball_mesh { 1 } else { 0 });
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_origin") {
            gl.uniform_4_f32(
                Some(&loc),
                c.head_origin.x,
                c.head_origin.y,
                c.head_origin.z,
                c.face_scale.clamp(0.55, 1.65),
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_eye") {
            gl.uniform_4_f32(
                Some(&loc),
                c.eye_x(),
                c.eye_y(),
                c.eye_z(),
                c.eye_radius.clamp(0.012, 0.045),
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_mouth") {
            gl.uniform_4_f32(
                Some(&loc),
                c.mouth_half_w.clamp(0.020, 0.065),
                c.mouth_pos.y,
                c.mouth_pos.z,
                c.chin_y,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_brow_nose") {
            gl.uniform_4_f32(
                Some(&loc),
                c.brow_y,
                c.nose_pos.y,
                c.nose_pos.z,
                c.front_z,
            );
        }

        // Skip shader jaw/eye channels ONLY when real weighted jaw/eye bones are driving them.
        let shader_mouth_open = if c.has_jaw_bone { 0.0 } else { p.mouth_open };
        let shader_jaw_shift = if c.has_jaw_bone { 0.0 } else { p.jaw_shift };
        let shader_gaze_x = if c.has_eye_bones { 0.0 } else { p.eye_gaze_x };
        let shader_gaze_y = if c.has_eye_bones { 0.0 } else { p.eye_gaze_y };

        if let Some(loc) = gl.get_uniform_location(program, "u_face_a") {
            gl.uniform_4_f32(
                Some(&loc),
                p.eff_smile_l(),
                p.eff_smile_r(),
                shader_mouth_open,
                p.mouth_pucker,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_b") {
            gl.uniform_4_f32(
                Some(&loc),
                p.eff_brow_l(),
                p.eff_brow_r(),
                p.brow_angry,
                p.brow_sad,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_c") {
            gl.uniform_4_f32(Some(&loc), p.blink_l, p.blink_r, p.eye_wide, p.squint);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_d") {
            gl.uniform_4_f32(
                Some(&loc),
                p.cheek_puff,
                p.sneer,
                shader_gaze_x,
                shader_gaze_y,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_face_e") {
            gl.uniform_4_f32(
                Some(&loc),
                shader_jaw_shift,
                p.mouth_shift,
                p.upper_lip_up,
                p.lower_lip_dn,
            );
        }
    }

    pub(super) unsafe fn upload_style_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        style: DeadlockStyle,
        stylized: StylizedStyle,
    ) {
        if let Some(loc) = gl.get_uniform_location(program, "u_st_params") {
            gl.uniform_4_f32(
                Some(&loc),
                stylized.cel_bands.clamp(2.0, 5.0),
                stylized.paper_wash.clamp(0.0, 1.0),
                0.0,
                0.0,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_dl_shadow_tint") {
            gl.uniform_4_f32(
                Some(&loc),
                style.shadow_tint[0],
                style.shadow_tint[1],
                style.shadow_tint[2],
                style.ramp_softness.clamp(0.05, 0.90),
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_dl_params") {
            gl.uniform_4_f32(
                Some(&loc),
                style.rim_intensity.clamp(0.0, 2.5),
                style.spec_cutoff.clamp(0.05, 0.99),
                style.outline_strength.clamp(0.0, 1.0),
                style.bloom_strength.clamp(0.0, 1.0),
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_dl_params2") {
            gl.uniform_4_f32(
                Some(&loc),
                style.light_wrap.clamp(0.5, 1.0),
                style.diffuse_pbr_blend.clamp(0.0, 1.0),
                style.spec_steps.round().clamp(1.0, 6.0),
                style.spec_strength.clamp(0.0, 1.0),
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_dl_params3") {
            gl.uniform_4_f32(
                Some(&loc),
                style.spec_tint.clamp(0.0, 1.0),
                style.ambient_level.clamp(0.0, 3.0),
                style.ao_strength.clamp(0.0, 1.0),
                style.exposure_ev.clamp(-3.0, 3.0),
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_dl_filmic") {
            gl.uniform_1_i32(Some(&loc), i32::from(style.filmic_tonemap));
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_dl_use_mat") {
            gl.uniform_1_i32(Some(&loc), i32::from(style.use_material_params));
        }
    }

    pub(super) unsafe fn bind_scene_env_maps(
        gl: &glow::Context,
        program: glow::NativeProgram,
        scene: Option<&GpuScene>,
        fog_override: Option<MapFog>,
        black_tex: glow::NativeTexture,
        white_tex: glow::NativeTexture,
    ) {
        let lm_irr = scene.and_then(|s| s.lightmap_irr_tex);
        let lm_sh = scene.and_then(|s| s.lightmap_sh_tex);
        let has_lm = lm_irr.is_some();

        gl.active_texture(glow::TEXTURE6);
        gl.bind_texture(glow::TEXTURE_2D, Some(lm_irr.unwrap_or(black_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_lm_irradiance") {
            gl.uniform_1_i32(Some(&loc), 6);
        }
        gl.active_texture(glow::TEXTURE7);
        gl.bind_texture(glow::TEXTURE_2D, Some(lm_sh.unwrap_or(white_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_lm_shadows") {
            gl.uniform_1_i32(Some(&loc), 7);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_has_lightmaps") {
            gl.uniform_1_i32(Some(&loc), if has_lm { 1 } else { 0 });
        }

        let fog = fog_override.or_else(|| scene.and_then(|s| s.map_fog));
        if let Some(f) = fog {
            // `env_fog_controller` in Source 2 often defaults fogcolor to white while gradient/cubemap fog
            // sets the real night-slate dusk atmosphere; preserve colored fogs, tint neutral white fogs to dusk slate.
            let csum = f.color[0] + f.color[1] + f.color[2];
            let fc = if csum > 2.65 {
                [0.050_f32, 0.068, 0.108]
            } else {
                [
                    f.color[0].powf(2.2),
                    f.color[1].powf(2.2),
                    f.color[2].powf(2.2),
                ]
            };
            if let Some(loc) = gl.get_uniform_location(program, "u_fog_color") {
                gl.uniform_3_f32(Some(&loc), fc[0], fc[1], fc[2]);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_fog_params") {
                gl.uniform_4_f32(
                    Some(&loc),
                    f.start_m.max(12.0),
                    f.end_m.max(90.0),
                    f.max_density.clamp(0.0, 0.55),
                    1.0,
                );
            }
        } else {
            if let Some(loc) = gl.get_uniform_location(program, "u_fog_color") {
                gl.uniform_3_f32(Some(&loc), 0.05, 0.068, 0.108);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_fog_params") {
                gl.uniform_4_f32(Some(&loc), 20.0, 120.0, 0.0, 0.0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn bind_material_pbr_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        prim: &GpuPrimitive,
        default_orm_tex: glow::NativeTexture,
        white_tex: glow::NativeTexture,
        black_tex: glow::NativeTexture,
        default_normal_tex: glow::NativeTexture,
        mat_ov: Option<&MaterialOverride>,
    ) {
        gl.active_texture(glow::TEXTURE2);
        gl.bind_texture(glow::TEXTURE_2D, Some(prim.orm_tex.unwrap_or(default_orm_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_orm_tex") {
            gl.uniform_1_i32(Some(&loc), 2);
        }
        gl.active_texture(glow::TEXTURE3);
        gl.bind_texture(glow::TEXTURE_2D, Some(prim.emissive_tex.unwrap_or(white_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_emissive_tex") {
            gl.uniform_1_i32(Some(&loc), 3);
        }
        gl.active_texture(glow::TEXTURE4);
        gl.bind_texture(glow::TEXTURE_2D, Some(prim.normal_tex.unwrap_or(default_normal_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_normal_tex") {
            gl.uniform_1_i32(Some(&loc), 4);
        }
        gl.active_texture(glow::TEXTURE8);
        gl.bind_texture(glow::TEXTURE_2D, Some(prim.world_overlay_tex.unwrap_or(white_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_world_overlay_tex") {
            gl.uniform_1_i32(Some(&loc), 8);
        }
        gl.active_texture(glow::TEXTURE9);
        gl.bind_texture(glow::TEXTURE_2D, Some(prim.emissive_overlay_tex.unwrap_or(black_tex)));
        if let Some(loc) = gl.get_uniform_location(program, "u_emissive_overlay_tex") {
            gl.uniform_1_i32(Some(&loc), 9);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_env_flags") {
            gl.uniform_4_f32(
                Some(&loc),
                if prim.is_flat_stub { 1.0 } else { 0.0 },
                if prim.is_baked_world { 1.0 } else { 0.0 },
                if prim.is_npr { 1.0 } else { 0.0 },
                if prim.is_glass { 1.0 } else { 0.0 },
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_mat_extra") {
            gl.uniform_4_f32(
                Some(&loc),
                prim.world_overlay_tiling.max(1.0),
                if prim.world_overlay_tex.is_some() { 1.0 } else { 0.0 },
                prim.vertex_color_strength.clamp(0.0, 1.0),
                if prim.emissive_overlay_tex.is_some() { 1.0 } else { 0.0 },
            );
        }
        albedo_fx::bind(gl, program, prim.albedo_fx.as_ref());
        game_parallax::bind(gl, program, prim.parallax.as_ref(), black_tex);
        if let Some(loc) = gl.get_uniform_location(program, "u_layer_cb") {
            let c = prim.layer_cb;
            gl.uniform_4_f32(Some(&loc), c[0], c[1], c[2], c[3]);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_bloom_override") {
            gl.uniform_1_f32(Some(&loc), prim.bloom_override);
        }
        // Per-material Deadlock NPR inputs (w of u_npr0 = 1 when the .vmat values are known).
        let npr = prim.npr;
        if let Some(loc) = gl.get_uniform_location(program, "u_npr0") {
            match npr {
                Some(n) => gl.uniform_4_f32(Some(&loc), n.transmissive[0], n.transmissive[1], n.transmissive[2], 1.0),
                None => gl.uniform_4_f32(Some(&loc), 0.0, 0.0, 0.0, 0.0),
            }
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_npr1") {
            let (csb, rim) = npr.map_or(([1.0; 3], 1.0), |n| (n.albedo_csb, n.rim_mask));
            gl.uniform_4_f32(Some(&loc), csb[0], csb[1], csb[2], rim.clamp(0.0, 1.0));
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_npr2") {
            match npr {
                Some(n) => match n.outline {
                    Some((t, mask)) => gl.uniform_4_f32(Some(&loc), t[0], t[1], t[2], mask.clamp(0.0, 1.0)),
                    // F_DISABLE_NPR_OUTLINE: none at all.
                    None if n.outline_disabled => gl.uniform_4_f32(Some(&loc), 0.0, 0.0, 0.0, -1.0),
                    // NPR materials without their own tint get the game's default outline.
                    None => {
                        let t = super::npr_material::DEFAULT_OUTLINE;
                        gl.uniform_4_f32(Some(&loc), t[0], t[1], t[2], 1.0)
                    }
                },
                None => gl.uniform_4_f32(Some(&loc), 0.0, 0.0, 0.0, -1.0),
            }
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_emissive_overlay_tint") {
            gl.uniform_3_f32(
                Some(&loc),
                prim.emissive_overlay_tint[0],
                prim.emissive_overlay_tint[1],
                prim.emissive_overlay_tint[2],
            );
        }
        let (eff_base, eff_rough, eff_metal, eff_emissive) = if let Some(ov) = mat_ov {
            (
                [
                    prim.base_color[0] * ov.tint_rgb[0].max(0.0),
                    prim.base_color[1] * ov.tint_rgb[1].max(0.0),
                    prim.base_color[2] * ov.tint_rgb[2].max(0.0),
                    prim.base_color[3],
                ],
                (prim.roughness_factor * ov.roughness_scale).clamp(0.05, 1.0),
                (prim.metallic_factor + ov.metallic_add).clamp(0.0, 1.0),
                [
                    (prim.emissive_factor[0] + ov.emissive_boost[0]).max(0.0),
                    (prim.emissive_factor[1] + ov.emissive_boost[1]).max(0.0),
                    (prim.emissive_factor[2] + ov.emissive_boost[2]).max(0.0),
                ],
            )
        } else {
            (
                prim.base_color,
                prim.roughness_factor,
                prim.metallic_factor,
                prim.emissive_factor,
            )
        };
        if let Some(loc) = gl.get_uniform_location(program, "u_base_color") {
            gl.uniform_4_f32_slice(Some(&loc), &eff_base);
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_mat_pbr") {
            gl.uniform_4_f32(
                Some(&loc),
                eff_rough,
                eff_metal,
                prim.alpha_mode as f32,
                prim.alpha_cutoff,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_emissive_factor") {
            gl.uniform_4_f32(
                Some(&loc),
                eff_emissive[0],
                eff_emissive[1],
                eff_emissive[2],
                prim.emissive_albedo,
            );
        }
    }

    pub(super) fn transform_map_light(l: &SceneLight, mat: Mat4, scale: f32) -> SceneLight {
        let mut out = l.clone();
        match l.kind {
            LightKind::Point => {
                let wp = mat.transform_point3(Vec3::from(l.pos));
                out.pos = wp.to_array();
                out.range = (l.range * scale.max(0.05)).max(0.5);
                if let Some(mut cone) = l.spot {
                    let d = mat.transform_vector3(Vec3::from(cone.dir)).normalize_or_zero();
                    if d.length_squared() > 1e-6 {
                        cone.dir = d.to_array();
                    }
                    out.spot = Some(cone);
                }
            }
            LightKind::Sun => {
                let d = mat.transform_vector3(l.sun_direction()).normalize_or_zero();
                if d.length_squared() > 1e-6 {
                    out.elevation_deg = d.y.clamp(-1.0, 1.0).asin().to_degrees();
                    out.azimuth_deg = d.x.atan2(d.z).to_degrees();
                }
            }
        }
        out
    }

    pub(super) unsafe fn upload_lights_uniforms(
        &self,
        gl: &glow::Context,
        use_custom: bool,
        lights: &[SceneLight],
        ambient: f32,
        map_lights: &[SceneLight],
    ) {
        let active = use_custom || !map_lights.is_empty();
        if let Some(loc) = gl.get_uniform_location(self.program, "u_use_custom_lights") {
            gl.uniform_1_i32(Some(&loc), if active { 1 } else { 0 });
        }
        if let Some(loc) = gl.get_uniform_location(self.program, "u_ambient") {
            gl.uniform_1_f32(Some(&loc), ambient.clamp(0.0, 1.5));
        }
        if !active {
            return;
        }

        let mut pos_dir = [0.0_f32; MAX_SHADER_LIGHTS * 4];
        let mut col_int = [0.0_f32; MAX_SHADER_LIGHTS * 4];
        // xyz = spot direction, w = cos(outer half angle); w = -2 marks an omni light.
        let mut spot = [0.0_f32; MAX_SHADER_LIGHTS * 4];
        let mut spot_inner = [1.0_f32; MAX_SHADER_LIGHTS];
        let mut count: i32 = 0;

        let mut push_light = |l: &SceneLight| {
            let i = count as usize;
            if i >= MAX_SHADER_LIGHTS {
                return;
            }
            match l.kind {
                LightKind::Sun => {
                    let d = l.sun_direction();
                    pos_dir[i * 4] = d.x;
                    pos_dir[i * 4 + 1] = d.y;
                    pos_dir[i * 4 + 2] = d.z;
                    pos_dir[i * 4 + 3] = 0.0;
                }
                LightKind::Point => {
                    pos_dir[i * 4] = l.pos[0];
                    pos_dir[i * 4 + 1] = l.pos[1];
                    pos_dir[i * 4 + 2] = l.pos[2];
                    pos_dir[i * 4 + 3] = l.range.max(0.5);
                }
            }
            col_int[i * 4] = l.color[0];
            col_int[i * 4 + 1] = l.color[1];
            col_int[i * 4 + 2] = l.color[2];
            col_int[i * 4 + 3] = l.intensity.max(0.0);
            match (l.kind, l.spot) {
                (LightKind::Point, Some(c)) => {
                    let d = Vec3::from(c.dir).normalize_or_zero();
                    let outer = c.outer_deg.clamp(1.0, 179.0);
                    let inner = c.inner_deg.clamp(0.0, outer - 0.5);
                    spot[i * 4] = d.x;
                    spot[i * 4 + 1] = d.y;
                    spot[i * 4 + 2] = d.z;
                    spot[i * 4 + 3] = outer.to_radians().cos();
                    spot_inner[i] = inner.to_radians().cos();
                }
                _ => {
                    spot[i * 4 + 3] = -2.0;
                }
            }
            count += 1;
        };

        if use_custom {
            for l in lights.iter().filter(|l| l.enabled).take(MAX_SCENE_LIGHTS) {
                push_light(l);
            }
        } else if !map_lights.iter().any(|l| l.kind == LightKind::Sun) {
            let fill_key = SceneLight {
                cast_shadows: false,
                spot: None,
                name: "Key Fill".to_string(),
                kind: LightKind::Sun,
                enabled: true,
                color: [1.0, 0.94, 0.86],
                intensity: 0.85,
                pos: [0.0, 5.0, 0.0],
                azimuth_deg: 35.0,
                elevation_deg: 52.0,
                range: 20.0,
            };
            push_light(&fill_key);
        }
        for l in map_lights.iter().filter(|l| l.enabled) {
            push_light(l);
        }

        if let Some(loc) = gl.get_uniform_location(self.program, "u_light_spot") {
            gl.uniform_4_f32_slice(Some(&loc), &spot);
        }
        if let Some(loc) = gl.get_uniform_location(self.program, "u_light_spot_inner") {
            gl.uniform_1_f32_slice(Some(&loc), &spot_inner);
        }
        if let Some(loc) = gl.get_uniform_location(self.program, "u_light_count") {
            gl.uniform_1_i32(Some(&loc), count);
        }
        if let Some(loc) = gl.get_uniform_location(self.program, "u_light_pos_dir") {
            gl.uniform_4_f32_slice(Some(&loc), &pos_dir);
        }
        if let Some(loc) = gl.get_uniform_location(self.program, "u_light_col_int") {
            gl.uniform_4_f32_slice(Some(&loc), &col_int);
        }
    }

}
