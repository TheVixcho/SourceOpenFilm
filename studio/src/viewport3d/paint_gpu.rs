//! Interactive 3D texture painting: GPU offscreen UV+PrimID pick pass, brush stroke
//! rasterization with dirty-rect `glTexSubImage2D` uploads, and multi-step undo.

use super::*;

#[derive(Clone, Copy, Debug)]
pub struct PaintRequest {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub rect_w: f32,
    pub rect_h: f32,
    pub radius_px: f32,
    pub color: [f32; 3],
    pub opacity: f32,
    pub hardness: f32,
    pub erase: bool,
    pub stroke_start: bool,
}

/// One Export frame to capture: render at `w`x`h` with the current `settings`
/// and save a PNG to `out`.
#[derive(Clone, Debug)]
pub struct CaptureRequest {
    pub w: i32,
    pub h: i32,
    pub out: PathBuf,
}

pub(super) enum PaintCmd {
    Stroke(PaintRequest),
    EndStroke,
}

pub(super) struct PaintLayer {
    pub(super) rgba: image::RgbaImage,
    /// Untouched original texture (resized to match `rgba` if upscaled) for Eraser.
    pub(super) original_rgba: image::RgbaImage,
    pub(super) gl_tex: Option<glow::NativeTexture>,
    pub(super) dirty_rect: Option<(u32, u32, u32, u32)>,
    pub(super) full_upload: bool,
    pub(super) modified: bool,
    /// Active drag stroke accumulator (prevents uneven alpha stacking & powers Undo).
    pub(super) stroke_orig: HashMap<(u32, u32), [u8; 4]>,
    pub(super) stroke_mask: HashMap<(u32, u32), f32>,
}

pub(super) struct PaintUndoEntry {
    pub(super) changes: HashMap<String, Vec<(u32, u32, [u8; 4])>>,
}

pub(super) struct PaintSession {
    /// `None` = auto-paint whichever albedo texture the brush hits; `Some(name)` = lock to that texture.
    pub(super) locked_tex: Option<String>,
    /// `tex_name -> (active_path, original_path)`.
    pub(super) sources: HashMap<String, (PathBuf, PathBuf)>,
    pub(super) layers: HashMap<String, PaintLayer>,
    pub(super) pending: Vec<PaintCmd>,
    pub(super) undo_stack: Vec<PaintUndoEntry>,
    pub(super) stroke_open: bool,
}


impl ViewportRenderer {
    pub fn begin_paint(
        &mut self,
        locked_tex: Option<String>,
        sources: HashMap<String, (PathBuf, PathBuf)>,
    ) -> Result<(), String> {
        self.cancel_paint();
        if sources.is_empty() {
            return Err("No paintable model textures available.".to_string());
        }
        let mut layers = HashMap::new();
        if let Some(ref lock_name) = locked_tex {
            let Some((active, orig)) = sources.get(lock_name) else {
                return Err(format!("Texture '{}' is not bound to this model.", lock_name));
            };
            let layer = load_paint_layer(active, orig)?;
            layers.insert(lock_name.clone(), layer);
        }
        self.paint_session = Some(PaintSession {
            locked_tex,
            sources,
            layers,
            pending: Vec::new(),
            undo_stack: Vec::new(),
            stroke_open: false,
        });
        Ok(())
    }

    pub fn request_paint(&mut self, req: PaintRequest) {
        if let Some(ref mut sess) = self.paint_session {
            sess.pending.push(PaintCmd::Stroke(req));
        }
    }

    pub fn finish_paint_stroke(&mut self) {
        if let Some(ref mut sess) = self.paint_session {
            sess.pending.push(PaintCmd::EndStroke);
        }
    }

    pub fn can_undo_paint(&self) -> bool {
        self.paint_session
            .as_ref()
            .map(|s| !s.undo_stack.is_empty() || s.stroke_open)
            .unwrap_or(false)
    }

    pub fn undo_paint(&mut self) -> bool {
        let Some(ref mut sess) = self.paint_session else {
            return false;
        };
        if sess.stroke_open {
            finalize_paint_stroke(sess);
        }
        let Some(entry) = sess.undo_stack.pop() else {
            return false;
        };
        for (tex_name, pixels) in entry.changes {
            if let Some(layer) = sess.layers.get_mut(&tex_name) {
                for (px, py, old_px) in pixels {
                    if px < layer.rgba.width() && py < layer.rgba.height() {
                        layer.rgba.put_pixel(px, py, image::Rgba(old_px));
                        expand_dirty_rect(&mut layer.dirty_rect, px, py);
                    }
                }
            }
        }
        true
    }

    pub fn commit_paint(&mut self, custom_dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
        let Some(mut sess) = self.paint_session.take() else {
            return Err("No active 3D paint session".to_string());
        };
        if sess.stroke_open {
            finalize_paint_stroke(&mut sess);
        }
        let mut saved = Vec::new();
        let mut save_err: Option<String> = None;
        for (tex_name, layer) in sess.layers {
            if let Some(t) = layer.gl_tex {
                self.stale_gl_textures.push(t);
            }
            if !layer.modified {
                continue;
            }
            if let Err(e) = std::fs::create_dir_all(custom_dir) {
                save_err = Some(format!("Failed creating custom dir: {}", e));
                continue;
            }
            let dst = custom_dir.join(&tex_name);
            if let Err(e) = layer.rgba.save(&dst) {
                save_err = Some(format!("Failed saving painted texture '{}': {}", tex_name, e));
                continue;
            }
            self.tex_overrides.insert(tex_name.clone(), dst.clone());
            // Force override GL cache to reload the freshly saved PNG.
            if let Some((_, _, _, old_t)) = self.override_gl_cache.remove(&tex_name) {
                self.stale_gl_textures.push(old_t);
            }
            saved.push((tex_name, dst));
        }
        if let Some(err) = save_err {
            if saved.is_empty() {
                return Err(err);
            }
        }
        Ok(saved)
    }

    pub fn cancel_paint(&mut self) {
        if let Some(sess) = self.paint_session.take() {
            for (_, layer) in sess.layers {
                if let Some(t) = layer.gl_tex {
                    self.stale_gl_textures.push(t);
                }
            }
        }
    }

}

pub(super) const MAX_PAINT_UNDO: usize = 32;

pub(super) fn load_paint_layer(active_path: &Path, original_path: &Path) -> Result<PaintLayer, String> {
    let im = image::open(active_path)
        .map_err(|e| format!("Failed opening paint texture '{}': {}", active_path.display(), e))?;
    // Upscale tiny solid-color textures (e.g. 1x1 gun/backpack/hair textures) so
    // users can paint actual details onto them.
    let rgba = if im.width() < 64 || im.height() < 64 {
        im.resize_exact(512, 512, FilterType::Nearest).to_rgba8()
    } else {
        im.to_rgba8()
    };
    let (tw, th) = rgba.dimensions();
    let original_rgba = if original_path == active_path {
        rgba.clone()
    } else if let Ok(orig_im) = image::open(original_path) {
        if orig_im.width() != tw || orig_im.height() != th {
            let filter = if orig_im.width() < 64 || orig_im.height() < 64 {
                FilterType::Nearest
            } else {
                FilterType::Triangle
            };
            orig_im.resize_exact(tw, th, filter).to_rgba8()
        } else {
            orig_im.to_rgba8()
        }
    } else {
        rgba.clone()
    };
    Ok(PaintLayer {
        rgba,
        original_rgba,
        gl_tex: None,
        dirty_rect: None,
        full_upload: true,
        modified: false,
        stroke_orig: HashMap::new(),
        stroke_mask: HashMap::new(),
    })
}

pub(super) fn expand_dirty_rect(rect: &mut Option<(u32, u32, u32, u32)>, px: u32, py: u32) {
    match rect {
        Some((x0, y0, x1, y1)) => {
            if px < *x0 { *x0 = px; }
            if py < *y0 { *y0 = py; }
            if px > *x1 { *x1 = px; }
            if py > *y1 { *y1 = py; }
        }
        None => *rect = Some((px, py, px, py)),
    }
}

pub(super) fn finalize_paint_stroke(sess: &mut PaintSession) {
    let mut changes: HashMap<String, Vec<(u32, u32, [u8; 4])>> = HashMap::new();
    for (tex_name, layer) in &mut sess.layers {
        if !layer.stroke_orig.is_empty() {
            let list: Vec<(u32, u32, [u8; 4])> = layer
                .stroke_orig
                .drain()
                .map(|((x, y), px)| (x, y, px))
                .collect();
            changes.insert(tex_name.clone(), list);
        }
        layer.stroke_mask.clear();
    }
    sess.stroke_open = false;
    if !changes.is_empty() {
        sess.undo_stack.push(PaintUndoEntry { changes });
        if sess.undo_stack.len() > MAX_PAINT_UNDO {
            sess.undo_stack.remove(0);
        }
    }
}

pub(super) fn point_segment_dist_sq(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let vx = x1 - x0;
    let vy = y1 - y0;
    let len2 = vx * vx + vy * vy;
    if len2 < 1e-6 {
        let dx = px - x0;
        let dy = py - y0;
        return dx * dx + dy * dy;
    }
    let t = (((px - x0) * vx + (py - y0) * vy) / len2).clamp(0.0, 1.0);
    let cx = x0 + t * vx;
    let cy = y0 + t * vy;
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy
}

pub(super) unsafe fn create_paint_gl_texture(
    gl: &glow::Context,
    w: i32,
    h: i32,
    rgba: &[u8],
) -> Result<glow::NativeTexture, String> {
    let tex = gl.create_texture().map_err(|e| e.to_string())?;
    gl.active_texture(glow::TEXTURE0);
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA8 as i32,
        w,
        h,
        0,
        glow::RGBA,
        glow::UNSIGNED_BYTE,
        Some(rgba),
    );
    Ok(tex)
}

pub(super) unsafe fn upload_paint_layer_gl(gl: &glow::Context, layer: &mut PaintLayer) {
    let (tw, th) = layer.rgba.dimensions();
    if tw == 0 || th == 0 {
        return;
    }
    if layer.full_upload || layer.gl_tex.is_none() {
        if let Some(old_t) = layer.gl_tex.take() {
            gl.delete_texture(old_t);
        }
        if let Ok(nt) = create_paint_gl_texture(gl, tw as i32, th as i32, layer.rgba.as_raw()) {
            layer.gl_tex = Some(nt);
        }
        layer.full_upload = false;
        layer.dirty_rect = None;
        return;
    }
    if let Some((x0, y0, x1, y1)) = layer.dirty_rect.take() {
        let Some(tex) = layer.gl_tex else { return; };
        let x0 = x0.min(tw - 1);
        let y0 = y0.min(th - 1);
        let x1 = x1.min(tw - 1);
        let y1 = y1.min(th - 1);
        if x1 < x0 || y1 < y0 {
            return;
        }
        let dw = (x1 - x0 + 1) as usize;
        let dh = (y1 - y0 + 1) as usize;
        let raw = layer.rgba.as_raw();
        let full_stride = (tw as usize) * 4;
        let mut sub = Vec::with_capacity(dw * dh * 4);
        for row in y0..=y1 {
            let start = (row as usize) * full_stride + (x0 as usize) * 4;
            sub.extend_from_slice(&raw[start..start + dw * 4]);
        }
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.tex_sub_image_2d(
            glow::TEXTURE_2D,
            0,
            x0 as i32,
            y0 as i32,
            dw as i32,
            dh as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(&sub),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn process_paint_session_gl(
    gl: &glow::Context,
    scene: &GpuScene,
    world_mats: &[Mat4],
    vp: Mat4,
    hidden_parts: &BTreeSet<String>,
    pick_fbo: Option<glow::NativeFramebuffer>,
    pick_program: glow::NativeProgram,
    joint_tex: glow::NativeTexture,
    fbo_size: (i32, i32),
    main_fbo: glow::NativeFramebuffer,
    sess: &mut PaintSession,
) {
    let cmds: Vec<PaintCmd> = sess.pending.drain(..).collect();
    let (fw, fh) = fbo_size;

    let has_stroke = cmds.iter().any(|c| matches!(c, PaintCmd::Stroke(_)));
    if has_stroke && fw > 0 && fh > 0 {
        if let Some(pfbo) = pick_fbo {
            // Compute the tight FBO-pixel bounding box covering all queued strokes (+2px margin for UV derivatives).
            let mut bx0 = fw;
            let mut by0 = fh;
            let mut bx1 = -1_i32;
            let mut by1 = -1_i32;
            for cmd in &cmds {
                if let PaintCmd::Stroke(req) = cmd {
                    if req.rect_w < 2.0 || req.rect_h < 2.0 {
                        continue;
                    }
                    let sx = fw as f32 / req.rect_w;
                    let sy = fh as f32 / req.rect_h;
                    let gx0 = req.x0 * sx;
                    let gy0 = (req.rect_h - req.y0) * sy;
                    let gx1 = req.x1 * sx;
                    let gy1 = (req.rect_h - req.y1) * sy;
                    let r = req.radius_px * 0.5 * (sx + sy) + 2.0;
                    bx0 = bx0.min((gx0.min(gx1) - r).floor() as i32);
                    by0 = by0.min((gy0.min(gy1) - r).floor() as i32);
                    bx1 = bx1.max((gx0.max(gx1) + r).ceil() as i32);
                    by1 = by1.max((gy0.max(gy1) + r).ceil() as i32);
                }
            }
            bx0 = bx0.clamp(0, fw - 1);
            by0 = by0.clamp(0, fh - 1);
            bx1 = bx1.clamp(0, fw - 1);
            by1 = by1.clamp(0, fh - 1);

            if bx1 >= bx0 && by1 >= by0 {
                // 1. Render scene UV + primitive IDs into the RGBA32F pick FBO with exact skinning & depth test.
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(pfbo));
                gl.viewport(0, 0, fw, fh);
                gl.disable(glow::SCISSOR_TEST);
                gl.disable(glow::BLEND);
                gl.enable(glow::DEPTH_TEST);
                gl.depth_func(glow::LESS);
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

                gl.use_program(Some(pick_program));
                if let Some(loc) = gl.get_uniform_location(pick_program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                for (prim_idx, prim) in scene.primitives.iter().enumerate() {
                    if hidden_parts.contains(&prim.part_id) || prim.default_hidden {
                        continue;
                    }
                    let is_skinned = prim.skin_idx.is_some();
                    if let Some(skin_idx) = prim.skin_idx {
                        upload_skin_texture(gl, joint_tex, &scene.skins[skin_idx], world_mats);
                    } else {
                        upload_identity_texture(gl, joint_tex);
                    }
                    if let Some(loc) = gl.get_uniform_location(pick_program, "u_is_skinned") {
                        gl.uniform_1_i32(Some(&loc), if is_skinned { 1 } else { 0 });
                    }
                    if let Some(loc) = gl.get_uniform_location(pick_program, "u_model") {
                        gl.uniform_matrix_4_f32_slice(
                            Some(&loc),
                            false,
                            world_mats[prim.node_idx].as_ref(),
                        );
                    }
                    if let Some(loc) = gl.get_uniform_location(pick_program, "u_prim_id") {
                        gl.uniform_1_f32(Some(&loc), (prim_idx + 1) as f32);
                    }
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(joint_tex));
                    if let Some(loc) = gl.get_uniform_location(pick_program, "u_joint_tex") {
                        gl.uniform_1_i32(Some(&loc), 1);
                    }
                    gl.bind_vertex_array(Some(prim.vao));
                    gl.draw_elements(glow::TRIANGLES, prim.index_count, glow::UNSIGNED_INT, 0);
                }

                // 2. Read back ONLY the tight bounding box around the stroke.
                let bw = bx1 - bx0 + 1;
                let bh = by1 - by0 + 1;
                let mut pick_buf = vec![0.0_f32; (bw * bh * 4) as usize];
                gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
                let byte_slice = std::slice::from_raw_parts_mut(
                    pick_buf.as_mut_ptr() as *mut u8,
                    pick_buf.len() * std::mem::size_of::<f32>(),
                );
                gl.read_pixels(
                    bx0,
                    by0,
                    bw,
                    bh,
                    glow::RGBA,
                    glow::FLOAT,
                    glow::PixelPackData::Slice(byte_slice),
                );

                // Restore main FBO immediately so subsequent scene rendering is unaffected.
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(main_fbo));
                gl.viewport(0, 0, fw, fh);

                // Helper to sample `(u, v, prim_id)` at FBO coordinates `(gx, gy)`.
                let sample_pick = |gx: i32, gy: i32| -> Option<(f32, f32, usize)> {
                    if gx < bx0 || gx > bx1 || gy < by0 || gy > by1 {
                        return None;
                    }
                    let off = (((gy - by0) * bw + (gx - bx0)) * 4) as usize;
                    let pid = pick_buf[off + 2];
                    if pid < 0.5 {
                        return None;
                    }
                    let u = pick_buf[off];
                    let v = pick_buf[off + 1];
                    if !u.is_finite() || !v.is_finite() {
                        return None;
                    }
                    Some((u, v, (pid.round() as usize).saturating_sub(1)))
                };

                // 3. Project every screen pixel inside each brush capsule directly into UV space.
                for cmd in cmds {
                    match cmd {
                        PaintCmd::EndStroke => {
                            if sess.stroke_open {
                                finalize_paint_stroke(sess);
                            }
                        }
                        PaintCmd::Stroke(req) => {
                            if req.rect_w < 2.0 || req.rect_h < 2.0 {
                                continue;
                            }
                            if req.stroke_start {
                                if sess.stroke_open {
                                    finalize_paint_stroke(sess);
                                }
                                sess.stroke_open = true;
                            } else if !sess.stroke_open {
                                sess.stroke_open = true;
                            }

                            let sx = fw as f32 / req.rect_w;
                            let sy = fh as f32 / req.rect_h;
                            let gx0 = req.x0 * sx;
                            let gy0 = (req.rect_h - req.y0) * sy;
                            let gx1 = req.x1 * sx;
                            let gy1 = (req.rect_h - req.y1) * sy;
                            let rad_g = (req.radius_px * 0.5 * (sx + sy)).max(0.75);
                            let rad2 = rad_g * rad_g;

                            let rx0 = ((gx0.min(gx1) - rad_g).floor() as i32).max(bx0);
                            let ry0 = ((gy0.min(gy1) - rad_g).floor() as i32).max(by0);
                            let rx1 = ((gx0.max(gx1) + rad_g).ceil() as i32).min(bx1);
                            let ry1 = ((gy0.max(gy1) + rad_g).ceil() as i32).min(by1);

                            let br = req.color[0].clamp(0.0, 1.0) * 255.0;
                            let bg = req.color[1].clamp(0.0, 1.0) * 255.0;
                            let bb = req.color[2].clamp(0.0, 1.0) * 255.0;
                            let hardness = req.hardness.clamp(0.0, 1.0);

                            for gy in ry0..=ry1 {
                                for gx in rx0..=rx1 {
                                    let d2 = point_segment_dist_sq(
                                        gx as f32 + 0.5,
                                        gy as f32 + 0.5,
                                        gx0,
                                        gy0,
                                        gx1,
                                        gy1,
                                    );
                                    if d2 > rad2 {
                                        continue;
                                    }
                                    let Some((u, v, prim_idx)) = sample_pick(gx, gy) else {
                                        continue;
                                    };
                                    let Some(prim) = scene.primitives.get(prim_idx) else {
                                        continue;
                                    };
                                    let Some(ref tex_name) = prim.tex_name else {
                                        continue;
                                    };
                                    if let Some(ref lock) = sess.locked_tex {
                                        if lock != tex_name {
                                            continue;
                                        }
                                    }

                                    // Lazily open this texture layer if painting in Auto mode.
                                    if !sess.layers.contains_key(tex_name) {
                                        if let Some((active_p, orig_p)) = sess.sources.get(tex_name) {
                                            if let Ok(layer) = load_paint_layer(active_p, orig_p) {
                                                sess.layers.insert(tex_name.clone(), layer);
                                            }
                                        }
                                    }
                                    let Some(layer) = sess.layers.get_mut(tex_name) else {
                                        continue;
                                    };

                                    let t = (d2.sqrt() / rad_g).clamp(0.0, 1.0);
                                    let falloff = if hardness >= 0.99 {
                                        1.0
                                    } else {
                                        let edge = hardness.min(0.98);
                                        if t <= edge {
                                            1.0
                                        } else {
                                            let k = ((t - edge) / (1.0 - edge)).clamp(0.0, 1.0);
                                            1.0 - k * k * (3.0 - 2.0 * k)
                                        }
                                    };
                                    let weight = (falloff * req.opacity).clamp(0.0, 1.0);
                                    if weight <= 1e-4 {
                                        continue;
                                    }

                                    // Screen-space UV derivatives (guarded by same prim_id and seam threshold).
                                    let valid_nb = |nx: i32, ny: i32| -> Option<(f32, f32)> {
                                        let (nu, nv, np) = sample_pick(nx, ny)?;
                                        if np != prim_idx {
                                            return None;
                                        }
                                        let du = nu - u;
                                        let dv = nv - v;
                                        if du.abs() > 0.25 || dv.abs() > 0.25 {
                                            return None;
                                        }
                                        Some((du, dv))
                                    };
                                    let (du_dx, dv_dx) = match (valid_nb(gx + 1, gy), valid_nb(gx - 1, gy)) {
                                        (Some((du1, dv1)), Some((du0, dv0))) => {
                                            ((du1 - du0) * 0.5, (dv1 - dv0) * 0.5)
                                        }
                                        (Some((du1, dv1)), None) => (du1, dv1),
                                        (None, Some((du0, dv0))) => (-du0, -dv0),
                                        (None, None) => (0.0, 0.0),
                                    };
                                    let (du_dy, dv_dy) = match (valid_nb(gx, gy + 1), valid_nb(gx, gy - 1)) {
                                        (Some((du1, dv1)), Some((du0, dv0))) => {
                                            ((du1 - du0) * 0.5, (dv1 - dv0) * 0.5)
                                        }
                                        (Some((du1, dv1)), None) => (du1, dv1),
                                        (None, Some((du0, dv0))) => (-du0, -dv0),
                                        (None, None) => (0.0, 0.0),
                                    };

                                    let (tw, th) = layer.rgba.dimensions();
                                    let tx_c = u.rem_euclid(1.0) * tw as f32;
                                    let ty_c = v.rem_euclid(1.0) * th as f32;
                                    let hx = (0.65 * (du_dx.abs() + du_dy.abs()) * tw as f32).clamp(0.55, 6.0);
                                    let hy = (0.65 * (dv_dx.abs() + dv_dy.abs()) * th as f32).clamp(0.55, 6.0);

                                    let tx0 = ((tx_c - hx).floor() as i32).clamp(0, tw as i32 - 1);
                                    let tx1 = ((tx_c + hx).floor() as i32).clamp(0, tw as i32 - 1);
                                    let ty0 = ((ty_c - hy).floor() as i32).clamp(0, th as i32 - 1);
                                    let ty1 = ((ty_c + hy).floor() as i32).clamp(0, th as i32 - 1);

                                    for ty in ty0..=ty1 {
                                        for tx in tx0..=tx1 {
                                            let key = (tx as u32, ty as u32);
                                            let prev_m = layer.stroke_mask.get(&key).copied().unwrap_or(0.0);
                                            if weight <= prev_m {
                                                continue;
                                            }
                                            layer.stroke_mask.insert(key, weight);
                                            let orig = *layer
                                                .stroke_orig
                                                .entry(key)
                                                .or_insert_with(|| layer.rgba.get_pixel(key.0, key.1).0);
                                            let inv = 1.0 - weight;
                                            let out_px = if req.erase {
                                                let base = layer.original_rgba.get_pixel(key.0, key.1).0;
                                                [
                                                    (orig[0] as f32 * inv + base[0] as f32 * weight).round().clamp(0.0, 255.0) as u8,
                                                    (orig[1] as f32 * inv + base[1] as f32 * weight).round().clamp(0.0, 255.0) as u8,
                                                    (orig[2] as f32 * inv + base[2] as f32 * weight).round().clamp(0.0, 255.0) as u8,
                                                    (orig[3] as f32 * inv + base[3] as f32 * weight).round().clamp(0.0, 255.0) as u8,
                                                ]
                                            } else {
                                                [
                                                    (orig[0] as f32 * inv + br * weight).round().clamp(0.0, 255.0) as u8,
                                                    (orig[1] as f32 * inv + bg * weight).round().clamp(0.0, 255.0) as u8,
                                                    (orig[2] as f32 * inv + bb * weight).round().clamp(0.0, 255.0) as u8,
                                                    orig[3],
                                                ]
                                            };
                                            layer.rgba.put_pixel(key.0, key.1, image::Rgba(out_px));
                                            expand_dirty_rect(&mut layer.dirty_rect, key.0, key.1);
                                            layer.modified = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                // Out-of-bounds strokes; still process any EndStroke markers.
                for cmd in cmds {
                    if matches!(cmd, PaintCmd::EndStroke) && sess.stroke_open {
                        finalize_paint_stroke(sess);
                    }
                }
            }
        }
    } else {
        for cmd in cmds {
            if matches!(cmd, PaintCmd::EndStroke) && sess.stroke_open {
                finalize_paint_stroke(sess);
            }
        }
    }

    // 4. Incrementally upload any dirty rects (or initial textures) to GPU.
    for layer in sess.layers.values_mut() {
        if layer.full_upload || layer.gl_tex.is_none() || layer.dirty_rect.is_some() {
            upload_paint_layer_gl(gl, layer);
        }
    }
}

