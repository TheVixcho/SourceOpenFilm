//! Composition → Model: painting on the model being edited.
//!
//! Each material's base-colour image is held at full size on the CPU. The
//! brush works in 3D (texels are painted by their distance to the brush on
//! the surface, so it crosses UV seams cleanly), and "Print" fills the
//! selected faces with a tiled image projected from the camera (a pattern on
//! trousers, a logo on a chest). Results are saved as Composition variants
//! (`<model dir>/custom/<texture>.png`), the same files Composition →
//! Textures and the mod export use.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glam::Vec3;

use super::model_view::TexUpload;
use crate::modding::mesh_edit::EditMesh;

/// Undo tiles are this many texels square.
const TILE: u32 = 64;
const UNDO_STROKES: usize = 12;

pub(crate) struct PaintTex {
    /// Material it belongs to.
    pub(crate) material: String,
    /// Where the edited image is saved.
    pub(crate) out: PathBuf,
    pub(crate) img: image::RgbaImage,
    /// Changed since the last save.
    pub(crate) dirty: bool,
}

#[derive(Default)]
pub(crate) struct TexturePaint {
    /// Material name → texture index (also the view's texture key).
    pub(crate) by_material: HashMap<String, usize>,
    pub(crate) textures: Vec<PaintTex>,
    /// Texture regions changed since the last upload: `(index, x0, y0, x1, y1)`.
    dirty_rects: Vec<(usize, u32, u32, u32, u32)>,
    stroke: Option<HashMap<(usize, u32, u32), Vec<u8>>>,
    undo: Vec<HashMap<(usize, u32, u32), Vec<u8>>>,
}

/// Where a texture's edit is saved inside `tex_dir` (a project's
/// `textures/`, or Composition's `<model dir>/custom/`), by its file name.
pub(crate) fn variant_path(tex_dir: &Path, _model_dir: &Path, original: &Path) -> PathBuf {
    tex_dir.join(original.file_name().map(|n| n.to_os_string()).unwrap_or_default())
}

/// The image to start from: the saved edit when there is one.
pub(crate) fn current_image(tex_dir: &Path, model_dir: &Path, original: &Path) -> PathBuf {
    let v = variant_path(tex_dir, model_dir, original);
    if v.is_file() { v } else { original.to_path_buf() }
}

/// Whether a written texture is one of Composition's variants (`<model dir>/custom/x.png`).
pub(crate) fn is_composition_variant(p: &Path) -> bool {
    p.parent().and_then(|d| d.file_name()).is_some_and(|n| n == "custom")
}

impl TexturePaint {
    pub(crate) fn add(&mut self, material: String, out: PathBuf, img: image::RgbaImage) -> usize {
        if let Some(&i) = self.by_material.get(&material) {
            return i;
        }
        self.textures.push(PaintTex { material: material.clone(), out, img, dirty: false });
        let i = self.textures.len() - 1;
        self.by_material.insert(material, i);
        i
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn any_dirty(&self) -> bool {
        self.textures.iter().any(|t| t.dirty)
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// The texture of a triangle's material, if loaded.
    fn tex_of(&self, mesh: &EditMesh, obj: usize, tri: u32) -> Option<usize> {
        let o = &mesh.export.objects[obj];
        let mat = o.materials.get(o.tri_material[tri as usize] as usize)?;
        self.by_material.get(mat).copied()
    }

    pub(crate) fn begin_stroke(&mut self) {
        self.stroke = Some(HashMap::new());
    }

    pub(crate) fn end_stroke(&mut self) {
        if let Some(s) = self.stroke.take() {
            if !s.is_empty() {
                self.undo.push(s);
                if self.undo.len() > UNDO_STROKES {
                    self.undo.remove(0);
                }
            }
        }
    }

    pub(crate) fn undo(&mut self) {
        let Some(tiles) = self.undo.pop() else { return };
        for ((ti, tx, ty), px) in tiles {
            let t = &mut self.textures[ti];
            let (w, h) = t.img.dimensions();
            let (x0, y0) = (tx * TILE, ty * TILE);
            let (x1, y1) = ((x0 + TILE).min(w), (y0 + TILE).min(h));
            let mut k = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    t.img.put_pixel(x, y, image::Rgba([px[k], px[k + 1], px[k + 2], px[k + 3]]));
                    k += 4;
                }
            }
            t.dirty = true;
            self.dirty_rects.push((ti, x0, y0, x1, y1));
        }
    }

    /// Saves the pre-stroke copy of the tile holding `(x, y)`.
    fn touch(&mut self, ti: usize, x: u32, y: u32) {
        let Some(stroke) = self.stroke.as_mut() else { return };
        let key = (ti, x / TILE, y / TILE);
        if stroke.contains_key(&key) {
            return;
        }
        let img = &self.textures[ti].img;
        let (w, h) = img.dimensions();
        let (x0, y0) = (key.1 * TILE, key.2 * TILE);
        let mut px = Vec::with_capacity((TILE * TILE * 4) as usize);
        for yy in y0..(y0 + TILE).min(h) {
            for xx in x0..(x0 + TILE).min(w) {
                px.extend_from_slice(&img.get_pixel(xx, yy).0);
            }
        }
        stroke.insert(key, px);
    }

    /// Visits the texels covered by a triangle (with a 1.5 texel margin so UV
    /// seams do not show), giving each its 3D position.
    fn raster(&self, mesh: &EditMesh, obj: usize, tri: u32, ti: usize, mut f: impl FnMut(u32, u32, Vec3)) {
        let o = &mesh.export.objects[obj];
        let t = o.triangles[tri as usize];
        let (w, h) = self.textures[ti].img.dimensions();
        let uv = t.map(|v| {
            let u = o.uvs[v as usize];
            glam::Vec2::new(u[0] * w as f32, (1.0 - u[1]) * h as f32)
        });
        let p = t.map(|v| Vec3::from_array(o.positions[v as usize]));
        let area2 = (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]);
        if area2.abs() < 1e-6 {
            return;
        }
        let edge_len = [(uv[2] - uv[1]).length(), (uv[0] - uv[2]).length(), (uv[1] - uv[0]).length()];
        let min = uv[0].min(uv[1]).min(uv[2]) - glam::Vec2::splat(2.0);
        let max = uv[0].max(uv[1]).max(uv[2]) + glam::Vec2::splat(2.0);
        // Rasterised in unwrapped UV space; texels wrap (tiling UVs).
        let (x0, y0) = (min.x.floor() as i64, min.y.floor() as i64);
        let (x1, y1) = ((max.x.ceil() as i64).min(x0 + 2 * w as i64), (max.y.ceil() as i64).min(y0 + 2 * h as i64));
        for y in y0..y1 {
            for x in x0..x1 {
                let q = glam::Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let b0 = (uv[1] - q).perp_dot(uv[2] - q) / area2;
                let b1 = (uv[2] - q).perp_dot(uv[0] - q) / area2;
                let b2 = 1.0 - b0 - b1;
                // Distance to each edge in texels (negative = outside).
                let d = [b0 * area2.abs() / edge_len[0].max(1e-6), b1 * area2.abs() / edge_len[1].max(1e-6), b2 * area2.abs() / edge_len[2].max(1e-6)];
                if d.iter().all(|&e| e > -1.5) {
                    let (c0, c1, c2) = (b0.clamp(0.0, 1.0), b1.clamp(0.0, 1.0), b2.clamp(0.0, 1.0));
                    let s = (c0 + c1 + c2).max(1e-6);
                    f(x.rem_euclid(w as i64) as u32, y.rem_euclid(h as i64) as u32, (p[0] * c0 + p[1] * c1 + p[2] * c2) / s);
                }
            }
        }
    }

    /// Paints the capsule from `a` to `b` (one frame of a stroke; `a == b`
    /// for a single dab). Returns whether anything changed.
    pub(crate) fn paint_segment(&mut self, mesh: &EditMesh, a: Vec3, b: Vec3, radius: f32, color: [u8; 3], opacity: f32, hardness: f32) -> bool {
        let tris = mesh.tris_near_segment(a, b, radius);
        let ab = b - a;
        let len2 = ab.length_squared();
        let dist = |p: Vec3| {
            let t = if len2 > 1e-12 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            p.distance(a + ab * t)
        };
        let mut changed = false;
        let mut hits: HashMap<(usize, u32, u32), f32> = HashMap::new();
        for (obj, tri) in tris {
            let Some(ti) = self.tex_of(mesh, obj, tri) else { continue };
            self.raster(mesh, obj, tri, ti, |x, y, p| {
                let d = dist(p) / radius;
                if d < 1.0 {
                    let w = if d < hardness { 1.0 } else { 1.0 - (d - hardness) / (1.0 - hardness).max(1e-3) };
                    let e = hits.entry((ti, x, y)).or_insert(0.0);
                    *e = e.max(w * opacity);
                }
            });
        }
        for ((ti, x, y), a) in hits {
            self.touch(ti, x, y);
            let px = self.textures[ti].img.get_pixel_mut(x, y);
            for c in 0..3 {
                px.0[c] = (px.0[c] as f32 + (color[c] as f32 - px.0[c] as f32) * a).round() as u8;
            }
            self.mark(ti, x, y);
            changed = true;
        }
        changed
    }

    fn mark(&mut self, ti: usize, x: u32, y: u32) {
        self.textures[ti].dirty = true;
        match self.dirty_rects.iter_mut().find(|r| r.0 == ti) {
            Some(r) => {
                r.1 = r.1.min(x);
                r.2 = r.2.min(y);
                r.3 = r.3.max(x + 1);
                r.4 = r.4.max(y + 1);
            }
            None => self.dirty_rects.push((ti, x, y, x + 1, y + 1)),
        }
    }

    /// Fills the selected faces with `pattern`, tiled every `tile` metres on
    /// the camera's view plane (`right`, `up`). `keep_shading` multiplies by
    /// the original texture's relative brightness so folds and seams stay.
    pub(crate) fn print(
        &mut self,
        mesh: &EditMesh,
        pattern: &image::RgbaImage,
        right: Vec3,
        up: Vec3,
        tile: f32,
        keep_shading: f32,
    ) -> usize {
        let tris = mesh.selected_tris();
        let (pw, ph) = pattern.dimensions();
        if pw == 0 || ph == 0 {
            return 0;
        }
        let aspect = ph as f32 / pw as f32;
        // Average brightness of the area, so the shading is relative to it.
        let lum = |p: &image::Rgba<u8>| (0.299 * p.0[0] as f32 + 0.587 * p.0[1] as f32 + 0.114 * p.0[2] as f32) / 255.0;
        let mut texels: Vec<(usize, u32, u32, Vec3)> = Vec::new();
        for &(obj, tri) in &tris {
            let Some(ti) = self.tex_of(mesh, obj, tri) else { continue };
            self.raster(mesh, obj, tri, ti, |x, y, p| texels.push((ti, x, y, p)));
        }
        texels.sort_by_key(|t| (t.0, t.1, t.2));
        texels.dedup_by_key(|t| (t.0, t.1, t.2));
        if texels.is_empty() {
            return 0;
        }
        let mean = texels.iter().map(|&(ti, x, y, _)| lum(self.textures[ti].img.get_pixel(x, y))).sum::<f32>() / texels.len() as f32;
        for &(ti, x, y, p) in &texels {
            let u = (p.dot(right) / tile).rem_euclid(1.0);
            let v = (-p.dot(up) / (tile * aspect)).rem_euclid(1.0);
            let s = pattern.get_pixel(((u * pw as f32) as u32).min(pw - 1), ((v * ph as f32) as u32).min(ph - 1));
            self.touch(ti, x, y);
            let px = self.textures[ti].img.get_pixel_mut(x, y);
            let shade = 1.0 + (lum(px) / mean.max(0.02) - 1.0).clamp(-0.6, 0.6) * keep_shading;
            let a = s.0[3] as f32 / 255.0;
            for c in 0..3 {
                let target = (s.0[c] as f32 * shade).clamp(0.0, 255.0);
                px.0[c] = (px.0[c] as f32 + (target - px.0[c] as f32) * a).round() as u8;
            }
            self.mark(ti, x, y);
        }
        texels.len()
    }

    /// Region uploads for the view (full-size textures).
    pub(crate) fn take_uploads(&mut self) -> Vec<TexUpload> {
        let rects = std::mem::take(&mut self.dirty_rects);
        rects
            .into_iter()
            .map(|(ti, x0, y0, x1, y1)| {
                let img = &self.textures[ti].img;
                let mut rgba = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
                for y in y0..y1 {
                    for x in x0..x1 {
                        rgba.extend_from_slice(&img.get_pixel(x, y).0);
                    }
                }
                TexUpload { key: ti, size: [x1 - x0, y1 - y0], rgba, region: Some([x0, y0]) }
            })
            .collect()
    }

    /// The edited textures to write, as `(material, path, image)`; marks them saved.
    pub(crate) fn take_saves(&mut self) -> Vec<(String, PathBuf, image::RgbaImage)> {
        self.textures
            .iter_mut()
            .filter(|t| t.dirty)
            .map(|t| {
                t.dirty = false;
                (t.material.clone(), t.out.clone(), t.img.clone())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modding::blend_mesh::{BlendExport, BlendObject};

    fn quad() -> EditMesh {
        let o = BlendObject {
            name: "q".into(),
            materials: vec!["m".into()],
            positions: vec![[0.0, -0.5, 0.0], [0.0, 0.5, 0.0], [0.0, 0.5, 1.0], [0.0, -0.5, 1.0]],
            normals: vec![[1.0, 0.0, 0.0]; 4],
            tangents: vec![[0.0, 1.0, 0.0, 1.0]; 4],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            bones: vec![[0; 4]; 4],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            tri_material: vec![0, 0],
        };
        EditMesh::new(BlendExport { dir: PathBuf::new(), bones: vec!["root".into()], objects: vec![o], images: HashMap::new() })
    }

    #[test]
    fn dab_paints_near_the_centre_only() {
        let mesh = quad();
        let mut tp = TexturePaint::default();
        tp.add("m".into(), PathBuf::from("x.png"), image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 255])));
        tp.begin_stroke();
        let c = Vec3::new(0.0, 0.0, 0.5);
        assert!(tp.paint_segment(&mesh, c, c, 0.2, [255, 0, 0], 1.0, 0.5));
        tp.end_stroke();
        let img = &tp.textures[0].img;
        assert_eq!(img.get_pixel(32, 32).0[0], 255);
        assert_eq!(img.get_pixel(2, 2).0[0], 0);
        tp.undo();
        assert_eq!(tp.textures[0].img.get_pixel(32, 32).0[0], 0);
    }

    #[test]
    fn print_covers_selected_faces() {
        let mut mesh = quad();
        mesh.select_object(0);
        let mut tp = TexturePaint::default();
        tp.add("m".into(), PathBuf::from("x.png"), image::RgbaImage::from_pixel(32, 32, image::Rgba([128, 128, 128, 255])));
        let pattern = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 255, 0, 255]));
        let n = tp.print(&mesh, &pattern, Vec3::Y, Vec3::Z, 0.25, 0.0);
        assert!(n >= 32 * 32);
        assert_eq!(tp.textures[0].img.get_pixel(5, 20).0, [0, 255, 0, 255]);
    }
}
