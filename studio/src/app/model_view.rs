//! Composition → Model: a small GL view of the mesh being edited.
//!
//! Kept apart from the studio's scene renderer on purpose: the editor changes
//! vertices every frame while sculpting, so it draws one dynamic vertex buffer
//! with clay (or base-colour) shading, the selection in orange and removed or
//! hidden parts left out / greyed. Game axes throughout (Z up, metres).

use std::collections::HashMap;

use eframe::egui;
use eframe::glow::{self, HasContext};
use glam::{Mat4, Vec3, Vec4};

use crate::modding::mesh_edit::EditMesh;

/// Floats per vertex: position, normal, uv, colour.
const STRIDE: usize = 11;

#[derive(Clone, Copy)]
pub(crate) struct OrbitCam {
    pub(crate) target: Vec3,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) dist: f32,
}

impl Default for OrbitCam {
    fn default() -> Self {
        Self { target: Vec3::new(0.0, 0.0, 1.0), yaw: 0.0, pitch: 0.1, dist: 3.0 }
    }
}

impl OrbitCam {
    pub(crate) fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * cy, cp * sy, sp) * self.dist
    }

    pub(crate) fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye(), self.target, Vec3::Z)
    }

    pub(crate) fn proj(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh_gl(40f32.to_radians(), aspect.max(0.01), (self.dist * 0.005).max(0.002), self.dist * 20.0 + 10.0)
    }

    /// World-space ray through `pos` (points, inside `rect`).
    pub(crate) fn ray(&self, rect: egui::Rect, pos: egui::Pos2) -> (Vec3, Vec3) {
        let ndc_x = (pos.x - rect.left()) / rect.width() * 2.0 - 1.0;
        let ndc_y = 1.0 - (pos.y - rect.top()) / rect.height() * 2.0;
        let inv = (self.proj(rect.aspect_ratio()) * self.view()).inverse();
        let near = inv * Vec4::new(ndc_x, ndc_y, -1.0, 1.0);
        let far = inv * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        let (near, far) = (near.truncate() / near.w, far.truncate() / far.w);
        (near, (far - near).normalize_or_zero())
    }

    /// Screen position (points) of a world point, if in front of the camera.
    pub(crate) fn project(&self, rect: egui::Rect, p: Vec3) -> Option<egui::Pos2> {
        let c = self.proj(rect.aspect_ratio()) * self.view() * p.extend(1.0);
        (c.w > 1e-5).then(|| {
            let n = c.truncate() / c.w;
            egui::pos2(rect.left() + (n.x + 1.0) * 0.5 * rect.width(), rect.top() + (1.0 - n.y) * 0.5 * rect.height())
        })
    }

    /// World units per screen point at the depth of `p` (for drags and brush rings).
    pub(crate) fn units_per_point(&self, rect: egui::Rect, p: Vec3) -> f32 {
        let depth = (p - self.eye()).length().max(1e-4);
        2.0 * depth * (20f32.to_radians()).tan() / rect.height().max(1.0)
    }

    /// Camera right / up axes in world space.
    pub(crate) fn axes(&self) -> (Vec3, Vec3) {
        let fwd = (self.target - self.eye()).normalize_or_zero();
        let right = fwd.cross(Vec3::Z).normalize_or_zero();
        (right, right.cross(fwd))
    }

    pub(crate) fn frame(&mut self, min: Vec3, max: Vec3) {
        self.target = (min + max) * 0.5;
        self.dist = ((max - min).length() * 1.3).max(0.3);
    }

    pub(crate) fn orbit(&mut self, d: egui::Vec2) {
        self.yaw -= d.x * 0.01;
        self.pitch = (self.pitch + d.y * 0.01).clamp(-1.5, 1.5);
    }

    pub(crate) fn pan(&mut self, d: egui::Vec2, rect: egui::Rect) {
        let (r, u) = self.axes();
        let k = self.units_per_point(rect, self.target);
        self.target += (-r * d.x + u * d.y) * k;
    }

    pub(crate) fn zoom(&mut self, scroll: f32) {
        self.dist = (self.dist * (1.0 - scroll * 0.0015)).clamp(0.05, 50.0);
    }
}

/// One draw: a run of indices with one texture (material) or none.
#[derive(Clone, Copy)]
pub(crate) struct DrawRange {
    start: i32,
    count: i32,
    tex: Option<usize>,
    /// Hidden while editing: drawn as a faint grey shell.
    ghost: bool,
}

pub(crate) struct MeshUpload {
    verts: Vec<f32>,
    indices: Vec<u32>,
    ranges: Vec<DrawRange>,
}

pub(crate) struct TexUpload {
    pub(crate) key: usize,
    pub(crate) size: [u32; 2],
    pub(crate) rgba: Vec<u8>,
    /// `Some(origin)`: update that region of the existing texture.
    pub(crate) region: Option<[u32; 2]>,
}

pub(crate) struct DrawParams {
    pub(crate) view_proj: Mat4,
    pub(crate) view: Mat4,
    pub(crate) textured: bool,
    /// Edges drawn over the surface.
    pub(crate) wire: bool,
    /// See-through surface (selection and hidden parts behind show).
    pub(crate) xray: bool,
}

struct ModelGl {
    prog: glow::NativeProgram,
    vao: glow::NativeVertexArray,
    vbo: glow::NativeBuffer,
    ibo: glow::NativeBuffer,
    ranges: Vec<DrawRange>,
    textures: HashMap<usize, glow::NativeTexture>,
}

/// Shared between the UI thread (fills uploads) and the paint callback.
#[derive(Default)]
pub(crate) struct ModelViewShared {
    pending_mesh: Option<MeshUpload>,
    pub(crate) pending_tex: Vec<TexUpload>,
    pub(crate) clear_tex: bool,
    gl: Option<ModelGl>,
    pub(crate) error: Option<String>,
}

const VS: &str = r#"#version 330 core
layout(location=0) in vec3 a_pos;
layout(location=1) in vec3 a_nrm;
layout(location=2) in vec2 a_uv;
layout(location=3) in vec3 a_col;
uniform mat4 u_vp;
uniform mat4 u_view;
out vec3 v_vn;
out vec2 v_uv;
out vec3 v_col;
void main() {
    v_vn = mat3(u_view) * a_nrm;
    v_uv = a_uv;
    v_col = a_col;
    gl_Position = u_vp * vec4(a_pos, 1.0);
}"#;

const FS: &str = r#"#version 330 core
in vec3 v_vn;
in vec2 v_uv;
in vec3 v_col;
uniform sampler2D u_tex;
uniform int u_textured;
uniform int u_ghost;
uniform int u_wire;
uniform float u_alpha;
out vec4 o;
void main() {
    vec3 n = normalize(v_vn);
    if (!gl_FrontFacing) n = -n;
    // Clay matcap: key light from the upper left, soft fill, rim.
    float key = max(dot(n, normalize(vec3(-0.4, 0.6, 0.7))), 0.0);
    float fill = 0.35 + 0.25 * n.y;
    float rim = pow(1.0 - max(n.z, 0.0), 3.0) * 0.35;
    vec3 base = v_col;
    if (u_textured == 1 && v_col.r < 0.95) {
        base = texture(u_tex, vec2(v_uv.x, 1.0 - v_uv.y)).rgb;
    }
    if (u_ghost == 1) base = vec3(0.3, 0.32, 0.36);
    if (u_wire == 1) {
        // Selected edges orange, the rest dark.
        o = v_col.r >= 0.95 ? vec4(1.0, 0.62, 0.2, 0.9) : vec4(0.02, 0.025, 0.03, 0.55);
        return;
    }
    vec3 c = base * (fill + key * 0.75) + rim;
    o = vec4(pow(c, vec3(1.0 / 1.1)), u_ghost == 1 ? 0.25 : u_alpha);
}"#;

impl ModelViewShared {
    pub(crate) fn set_mesh(&mut self, m: MeshUpload) {
        self.pending_mesh = Some(m);
    }

    unsafe fn init(&mut self, gl: &glow::Context) -> Result<(), String> {
        let compile = |kind, src: &str| -> Result<glow::NativeShader, String> {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(gl.get_shader_info_log(s));
            }
            Ok(s)
        };
        let vs = compile(glow::VERTEX_SHADER, VS)?;
        let fs = compile(glow::FRAGMENT_SHADER, FS)?;
        let prog = gl.create_program()?;
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(prog) {
            return Err(gl.get_program_info_log(prog));
        }
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        let ibo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
        let s = (STRIDE * 4) as i32;
        for (loc, n, off) in [(0u32, 3, 0), (1, 3, 3), (2, 2, 6), (3, 3, 8)] {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_f32(loc, n, glow::FLOAT, false, s, off * 4);
        }
        gl.bind_vertex_array(None);
        self.gl = Some(ModelGl { prog, vao, vbo, ibo, ranges: Vec::new(), textures: HashMap::new() });
        Ok(())
    }

    /// Draws into the current framebuffer at `vp` (`[x, y_from_bottom, w, h]` pixels).
    pub(crate) fn paint(&mut self, gl: &glow::Context, vp: [i32; 4], p: &DrawParams) {
        unsafe {
            if self.gl.is_none() {
                if let Err(e) = self.init(gl) {
                    self.error = Some(e);
                    return;
                }
            }
            let mesh = self.pending_mesh.take();
            let texs: Vec<TexUpload> = std::mem::take(&mut self.pending_tex);
            let clear = std::mem::take(&mut self.clear_tex);
            let g = self.gl.as_mut().unwrap();
            if clear {
                for (_, t) in g.textures.drain() {
                    gl.delete_texture(t);
                }
            }
            if let Some(m) = mesh {
                gl.bind_vertex_array(Some(g.vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.vbo));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&m.verts), glow::DYNAMIC_DRAW);
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(g.ibo));
                gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes(&m.indices), glow::DYNAMIC_DRAW);
                gl.bind_vertex_array(None);
                g.ranges = m.ranges;
            }
            for t in texs {
                if let (Some([x, y]), Some(&tex)) = (t.region, g.textures.get(&t.key)) {
                    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                    gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        x as i32,
                        y as i32,
                        t.size[0] as i32,
                        t.size[1] as i32,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(&t.rgba),
                    );
                    gl.generate_mipmap(glow::TEXTURE_2D);
                    continue;
                }
                if t.region.is_some() {
                    continue;
                }
                let Ok(tex) = gl.create_texture() else { continue };
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    t.size[0] as i32,
                    t.size[1] as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    Some(&t.rgba),
                );
                gl.generate_mipmap(glow::TEXTURE_2D);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                if let Some(old) = g.textures.insert(t.key, tex) {
                    gl.delete_texture(old);
                }
            }

            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(vp[0], vp[1], vp[2], vp[3]);
            gl.viewport(vp[0], vp[1], vp[2], vp[3]);
            gl.clear_color(0.085, 0.09, 0.1, 1.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);

            gl.use_program(Some(g.prog));
            let loc = |n: &str| gl.get_uniform_location(g.prog, n);
            gl.uniform_matrix_4_f32_slice(loc("u_vp").as_ref(), false, &p.view_proj.to_cols_array());
            gl.uniform_matrix_4_f32_slice(loc("u_view").as_ref(), false, &p.view.to_cols_array());
            gl.uniform_1_i32(loc("u_tex").as_ref(), 0);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(Some(g.vao));
            // Solid ranges first, then the ghosts blended over them.
            let mut order: Vec<&DrawRange> = g.ranges.iter().filter(|r| !r.ghost).collect();
            order.extend(g.ranges.iter().filter(|r| r.ghost));
            gl.uniform_1_i32(loc("u_wire").as_ref(), 0);
            gl.uniform_1_f32(loc("u_alpha").as_ref(), if p.xray { 0.45 } else { 1.0 });
            if p.xray {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.depth_mask(false);
            }
            // Surfaces pushed back a little so the wire edges sit on top.
            gl.enable(glow::POLYGON_OFFSET_FILL);
            gl.polygon_offset(1.0, 1.0);
            for r in order {
                if r.ghost {
                    gl.enable(glow::BLEND);
                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                    gl.depth_mask(false);
                }
                gl.uniform_1_i32(loc("u_ghost").as_ref(), r.ghost as i32);
                let tex = r.tex.and_then(|k| g.textures.get(&k)).filter(|_| p.textured);
                gl.uniform_1_i32(loc("u_textured").as_ref(), tex.is_some() as i32);
                gl.bind_texture(glow::TEXTURE_2D, tex.copied());
                gl.draw_elements(glow::TRIANGLES, r.count, glow::UNSIGNED_INT, r.start * 4);
            }
            gl.disable(glow::POLYGON_OFFSET_FILL);
            if p.wire {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.depth_mask(false);
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::LINE);
                gl.uniform_1_i32(loc("u_wire").as_ref(), 1);
                gl.bind_texture(glow::TEXTURE_2D, None);
                for r in g.ranges.iter().filter(|r| !r.ghost) {
                    gl.draw_elements(glow::TRIANGLES, r.count, glow::UNSIGNED_INT, r.start * 4);
                }
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
            }
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::SCISSOR_TEST);
        }
    }
}

fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

/// Part colours for the clay view (distinct, muted).
fn part_tint(i: usize) -> [f32; 3] {
    const T: [[f32; 3]; 8] = [
        [0.80, 0.78, 0.74],
        [0.66, 0.74, 0.80],
        [0.80, 0.70, 0.62],
        [0.70, 0.79, 0.68],
        [0.78, 0.68, 0.78],
        [0.80, 0.77, 0.60],
        [0.62, 0.76, 0.76],
        [0.76, 0.64, 0.64],
    ];
    T[i % T.len()]
}

/// Geometry for the view. `material_key(obj, slot)` gives the texture of a
/// part (an index into the editor's material list), if any.
///
/// `regions`: colour by body section instead of by part.
pub(crate) fn build_upload(mesh: &EditMesh, regions: bool, material_key: impl Fn(usize, u16) -> Option<usize>) -> MeshUpload {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut ranges = Vec::new();
    let mut part = 0usize;
    for (oi, o) in mesh.export.objects.iter().enumerate() {
        let base = (verts.len() / STRIDE) as u32;
        for v in 0..o.positions.len() {
            let selected = mesh.selection.contains(&mesh.group_of(oi, v));
            verts.extend_from_slice(&o.positions[v]);
            verts.extend_from_slice(&o.normals[v]);
            verts.extend_from_slice(&o.uvs[v]);
            // Colour is filled per part below; selection (red 1.0) wins and
            // skips the texture in the shader.
            let col = if selected {
                [1.0, 0.55, 0.15]
            } else if regions {
                mesh.region_of_group(mesh.group_of(oi, v)).color()
            } else {
                [0.0, 0.0, 0.0]
            };
            verts.extend_from_slice(&col);
        }
        for slot in 0..o.materials.len().max(1) as u16 {
            let tint = part_tint(part);
            part += 1;
            // Visible triangles first, then the hidden ones (drawn as ghosts).
            for ghost in [false, true] {
                let start = indices.len() as i32;
                for (ti, t) in o.triangles.iter().enumerate() {
                    if o.tri_material[ti] != slot || mesh.deleted[oi][ti] || mesh.hidden[oi][ti] != ghost {
                        continue;
                    }
                    for &v in t {
                        let at = (base + v) as usize * STRIDE + 8;
                        if verts[at] == 0.0 && verts[at + 1] == 0.0 && verts[at + 2] == 0.0 {
                            verts[at..at + 3].copy_from_slice(&tint);
                        }
                        indices.push(base + v);
                    }
                }
                let count = indices.len() as i32 - start;
                if count > 0 {
                    ranges.push(DrawRange { start, count, tex: if ghost { None } else { material_key(oi, slot) }, ghost });
                }
            }
        }
    }
    MeshUpload { verts, indices, ranges }
}

/// Base-colour image of each material of a glb, by material name.
pub(crate) fn glb_base_colors(glb: &std::path::Path) -> HashMap<String, std::path::PathBuf> {
    let mut out = HashMap::new();
    let Ok(g) = gltf::Gltf::open(glb) else { return out };
    let dir = glb.parent().unwrap_or(std::path::Path::new("."));
    for m in g.materials() {
        let Some(name) = m.name() else { continue };
        let Some(info) = m.pbr_metallic_roughness().base_color_texture() else { continue };
        if let gltf::image::Source::Uri { uri, .. } = info.texture().source().source() {
            let p = dir.join(uri.replace("%20", " "));
            if p.is_file() {
                out.insert(name.to_string(), p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_hits_projected_point() {
        let cam = OrbitCam { target: Vec3::new(0.1, -0.2, 1.2), yaw: 0.7, pitch: 0.3, dist: 2.5 };
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 600.0));
        let p = Vec3::new(0.3, 0.1, 1.5);
        let s = cam.project(rect, p).unwrap();
        let (o, d) = cam.ray(rect, s);
        // The ray passes through the point.
        let t = (p - o).dot(d);
        assert!((o + d * t).distance(p) < 1e-3);
    }

    #[test]
    fn units_per_point_matches_projection() {
        let cam = OrbitCam::default();
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 480.0));
        let k = cam.units_per_point(rect, cam.target);
        let (r, _) = cam.axes();
        let a = cam.project(rect, cam.target).unwrap();
        let b = cam.project(rect, cam.target + r * k * 100.0).unwrap();
        assert!(((b.x - a.x) - 100.0).abs() < 0.5, "{}", b.x - a.x);
    }
}

#[cfg(test)]
mod perf {
    /// `cargo test transform_timing -- --ignored --nocapture` (Haze must be extracted).
    #[test]
    #[ignore]
    fn transform_timing() {
        use crate::modding::mesh_edit::EditMesh;
        use std::time::Instant;
        let glb = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("assets/heroes/haze/haze.glb");
        let mut m = EditMesh::new(crate::modding::hero_mesh::export_from_glb(&glb).unwrap());
        let p = m.pieces().into_iter().find(|p| p.tris.len() == 2520).unwrap();
        m.select_tris(p.obj, &p.tris);
        for (soft, sym) in [(0.0, true), (0.1, true)] {
            let t = Instant::now();
            m.begin_transform(soft, sym);
            eprintln!("begin soft {soft}: {:?}", t.elapsed());
            let t = Instant::now();
            m.apply_transform(glam::Mat4::from_translation(glam::Vec3::X * 0.1));
            eprintln!("apply: {:?}", t.elapsed());
            let t = Instant::now();
            let _ = super::build_upload(&m, false, |_, _| None);
            eprintln!("upload: {:?}", t.elapsed());
            let t = Instant::now();
            let (o, d) = (glam::Vec3::new(3.0, 0.0, 1.0), -glam::Vec3::X);
            let _ = m.raycast(o, d);
            eprintln!("raycast: {:?}", t.elapsed());
            m.end_transform();
        }
    }
}
