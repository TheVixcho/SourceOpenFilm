//! Composition → Model: edit a hero's (or skin's) model for a mod.
//!
//! Geometry (sculpt brushes, vertex selection with move / rotate / scale),
//! pieces (remove or hide clothing, weapons… split into connected pieces),
//! parts from another hero or from any glTF file (a downloaded boot), and
//! texture work on the same view (3D paint brush, printing an image on the
//! selected faces). All on a [`EditMesh`] (`modding::mesh_edit`).
//!
//! "Build" writes a mod VPK through the same writer as the .blend path
//! (`blend_skin::build_mod_from_export`) and imports it as a skin, so the
//! result shows up in the hero's wardrobe. Projects are saved under
//! `assets/heroes/<hero>/custom/models/<name>/`; painted textures are
//! Composition variants (`<model dir>/custom/`). The side panel lives in
//! `model_editor_panel.rs`.

use std::collections::HashSet;

use glam::{Mat4, Quat, Vec3};

use super::model_paint::{self, TexturePaint};
use super::model_view::{self, DrawParams, ModelViewShared, OrbitCam, TexUpload};
use crate::modding::blend_mesh::{BlendExport, ImageEntry};
use crate::modding::blend_skin::{self, ModTarget};
use crate::modding::hero_mesh;
use crate::modding::mesh_edit::{Brush, EditMesh, Piece};
use crate::modding::mod_export::mod_slug;
use crate::theme::{size, space};
use crate::ui_kit::{self, Btn, BtnSize, SegWidth, Tab, Tone, Variant};
use crate::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelTool {
    Sculpt,
    Select,
    Transform,
    Paint,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum XformMode {
    Move,
    Rotate,
    Scale,
}

/// A model read for editing, with the base-colour image of each material.
pub(crate) struct Loaded {
    export: BlendExport,
    textures: Vec<(String, PathBuf)>,
    /// The glb it comes from (for a saved project: the one it was made from).
    glb: PathBuf,
    project: Option<PathBuf>,
    name: Option<String>,
}

pub(crate) type Slot<T> = Arc<Mutex<Option<Result<T, String>>>>;

pub(crate) struct Stroke {
    pub(crate) anchor: Vec3,
    pub(crate) start: egui::Pos2,
    pub(crate) last: Vec3,
}

pub(crate) struct ModelEditorUi {
    pub(crate) loading: Slot<Loaded>,
    pub(crate) loading_what: Option<PathBuf>,
    /// Last model loaded on its own (a failed load is not retried every frame).
    pub(crate) auto_loaded: Option<PathBuf>,
    pub(crate) mesh: Option<EditMesh>,
    /// glb the mesh was read from; `project` when opened from a saved project.
    pub(crate) glb: Option<PathBuf>,
    pub(crate) project: Option<PathBuf>,
    /// Revision saved / built last (unsaved changes otherwise).
    pub(crate) clean_revision: u64,
    pub(crate) cam: OrbitCam,
    pub(crate) view: Arc<Mutex<ModelViewShared>>,
    pub(crate) uploaded: Option<(u64, usize, bool)>,
    pub(crate) paint: TexturePaint,
    /// Textures decoded in the background: `(material, save path, image)`.
    pub(crate) tex_incoming: Arc<Mutex<Vec<(String, PathBuf, image::RgbaImage)>>>,
    pub(crate) tex_requested: HashSet<String>,
    pub(crate) textured: bool,
    pub(crate) tool: ModelTool,
    pub(crate) brush: Brush,
    pub(crate) radius: f32,
    pub(crate) strength: f32,
    pub(crate) symmetric: bool,
    pub(crate) soft: f32,
    pub(crate) xform: XformMode,
    pub(crate) paint_color: egui::Color32,
    pub(crate) paint_opacity: f32,
    pub(crate) paint_hardness: f32,
    pub(crate) pattern: Option<(PathBuf, image::RgbaImage)>,
    pub(crate) pattern_tile: f32,
    pub(crate) keep_shading: f32,
    pub(crate) stroke: Option<Stroke>,
    pub(crate) hover: Option<(Vec3, egui::Pos2)>,
    pub(crate) pieces: Option<(u64, Vec<Piece>)>,
    pub(crate) name: String,
    pub(crate) last: Arc<Mutex<Option<Result<String, String>>>>,
    pub(crate) pending_import: Arc<Mutex<Option<(PathBuf, String)>>>,
    /// Texture variants written, for Composition → Textures to pick up.
    pub(crate) saved_variants: Arc<Mutex<Vec<(String, PathBuf)>>>,
    pub(crate) message: Option<Result<String, String>>,
    /// Blender-style keys, box select, overlays and plain-body settings.
    pub(crate) modeling: super::model_modal::Modeling,
}

impl Default for ModelEditorUi {
    fn default() -> Self {
        Self {
            loading: Default::default(),
            loading_what: None,
            auto_loaded: None,
            mesh: None,
            glb: None,
            project: None,
            clean_revision: 0,
            cam: OrbitCam::default(),
            view: Default::default(),
            uploaded: None,
            paint: TexturePaint::default(),
            tex_incoming: Default::default(),
            tex_requested: HashSet::new(),
            textured: true,
            tool: ModelTool::Sculpt,
            brush: Brush::Grab,
            radius: 0.06,
            strength: 0.5,
            symmetric: true,
            soft: 0.0,
            xform: XformMode::Move,
            paint_color: egui::Color32::from_rgb(200, 40, 40),
            paint_opacity: 0.8,
            paint_hardness: 0.6,
            pattern: None,
            pattern_tile: 0.3,
            keep_shading: 0.8,
            stroke: None,
            hover: None,
            pieces: None,
            name: String::new(),
            last: Default::default(),
            pending_import: Default::default(),
            saved_variants: Default::default(),
            message: None,
            modeling: Default::default(),
        }
    }
}

fn sorted_colors(glb: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = model_view::glb_base_colors(glb).into_iter().collect();
    v.sort();
    v
}

fn read_model(glb: &Path) -> Result<Loaded, String> {
    let export = hero_mesh::export_from_glb(glb)?;
    Ok(Loaded { export, textures: sorted_colors(glb), glb: glb.to_path_buf(), project: None, name: None })
}

fn read_project(dir: &Path, root: &Path) -> Result<Loaded, String> {
    let meta: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("edit.json")).map_err(|e| format!("edit.json: {e}"))?)
        .map_err(|e| format!("edit.json: {e}"))?;
    let glb = root.join(meta["source"].as_str().ok_or("edit.json has no source")?);
    let export = BlendExport::load(dir)?;
    let textures = sorted_colors(&glb);
    Ok(Loaded { export, textures, glb, project: Some(dir.to_path_buf()), name: meta["name"].as_str().map(String::from) })
}

/// The mod a skin was imported from (`skin.json` → `mod_vpk`), so a model
/// edited from a skin keeps the skin's own textures and materials.
fn skin_mod_vpk(glb: &Path, root: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(glb.parent()?.join("skin.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let p = root.join(v["mod_vpk"].as_str()?);
    p.is_file().then_some(p)
}

/// `assets/heroes/<hero>/custom/models/`.
pub(crate) fn projects_dir(root: &Path, glb: &Path) -> PathBuf {
    root.join("assets").join("heroes").join(super::wardrobe::hero_key(glb)).join("custom").join("models")
}

pub(crate) fn list_projects(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("edit.json").is_file()).collect();
    v.sort();
    v
}

pub(crate) fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Edited textures of a model: every PNG in `tex_dir` named like
/// one of the model's own textures, as mod-writer image entries.
fn edited_images(tex_dir: &Path, model_dir: &Path) -> Vec<ImageEntry> {
    fs::read_dir(tex_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) && model_dir.join(p.file_name().unwrap()).is_file())
        .map(|p| ImageEntry {
            name: p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string(),
            file: p.to_string_lossy().into_owned(),
            colorspace: "sRGB".into(),
        })
        .collect()
}

/// Writes edited textures as PNG; returns the `(texture file name, path)` written.
fn write_saves(saves: Vec<(String, PathBuf, image::RgbaImage)>) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    for (_, path, img) in saves {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        img.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.push((path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string(), path));
    }
    Ok(out)
}

/// Adds the edited (painted / printed) textures to a build; the writer
/// compares them with the game's.
pub(crate) fn prepare_build(export: &mut BlendExport, tex_dir: &Path, model_dir: &Path) {
    let images = edited_images(tex_dir, model_dir);
    let names: Vec<String> = export.objects.iter().flat_map(|o| o.materials.iter().cloned()).collect();
    for n in names {
        export.images.insert(n, images.clone());
    }
}

impl ModelEditorUi {
    pub(crate) fn dirty(&self) -> bool {
        self.mesh.as_ref().is_some_and(|m| m.revision != self.clean_revision) || self.paint.any_dirty()
    }

    pub(crate) fn model_dir(&self) -> Option<PathBuf> {
        self.glb.as_ref().and_then(|g| g.parent()).map(Path::to_path_buf)
    }

    /// Where painted textures go: the open project's `textures/`, else
    /// Composition's variants (`<model dir>/custom/`).
    pub(crate) fn tex_dir(&self) -> Option<PathBuf> {
        match &self.project {
            Some(p) => Some(p.join("textures")),
            None => self.model_dir().map(|d| d.join("custom")),
        }
    }

    pub(crate) fn start_load(&mut self, what: PathBuf, root: PathBuf, ctx: &egui::Context) {
        self.loading_what = Some(what.clone());
        *self.loading.lock().unwrap() = None;
        let slot = Arc::clone(&self.loading);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let r = if what.is_dir() { read_project(&what, &root) } else { read_model(&what) };
            *slot.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }

    /// Decodes (full size) the colour images not loaded yet; a saved edit wins over the original.
    pub(crate) fn request_textures(&mut self, list: &[(String, PathBuf)], ctx: &egui::Context) {
        let (Some(model_dir), Some(tex_dir)) = (self.model_dir(), self.tex_dir()) else { return };
        let todo: Vec<(String, PathBuf)> = list.iter().filter(|(m, _)| self.tex_requested.insert(m.clone())).cloned().collect();
        if todo.is_empty() {
            return;
        }
        let incoming = Arc::clone(&self.tex_incoming);
        let ctx = ctx.clone();
        thread::spawn(move || {
            for (material, orig) in todo {
                let out = model_paint::variant_path(&tex_dir, &model_dir, &orig);
                let src = model_paint::current_image(&tex_dir, &model_dir, &orig);
                if let Ok(img) = image::open(&src) {
                    incoming.lock().unwrap().push((material, out, img.to_rgba8()));
                    ctx.request_repaint();
                }
            }
        });
    }

    /// Reloads every texture from disk (after Composition → Textures changed them).
    pub(crate) fn reload_textures(&mut self, ctx: &egui::Context) {
        if self.paint.any_dirty() {
            return;
        }
        let Some(glb) = self.glb.clone() else { return };
        self.paint.clear();
        self.tex_requested.clear();
        self.view.lock().unwrap().clear_tex = true;
        self.uploaded = None;
        let list = sorted_colors(&glb);
        self.request_textures(&list, ctx);
    }

    pub(crate) fn take_loaded(&mut self, ctx: &egui::Context) -> Option<String> {
        let res = self.loading.lock().unwrap().take()?;
        self.loading_what = None;
        match res {
            Ok(l) => {
                let mesh = EditMesh::new(l.export);
                let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for o in &mesh.export.objects {
                    for p in &o.positions {
                        min = min.min(Vec3::from_array(*p));
                        max = max.max(Vec3::from_array(*p));
                    }
                }
                self.cam = OrbitCam::default();
                if min.x <= max.x {
                    self.cam.frame(min, max);
                }
                self.clean_revision = mesh.revision;
                self.mesh = Some(mesh);
                self.uploaded = None;
                self.pieces = None;
                self.paint.clear();
                self.tex_requested.clear();
                self.tex_incoming.lock().unwrap().clear();
                self.view.lock().unwrap().clear_tex = true;
                self.name = l.name.unwrap_or_default();
                self.glb = Some(l.glb);
                self.project = l.project;
                self.request_textures(&l.textures, ctx);
                self.stroke = None;
                self.message = None;
                None
            }
            Err(e) => Some(e),
        }
    }

    /// Hands new geometry and texture changes to the view.
    pub(crate) fn upload(&mut self) {
        let incoming: Vec<_> = std::mem::take(&mut *self.tex_incoming.lock().unwrap());
        let mut uploads: Vec<TexUpload> = Vec::new();
        for (material, out, img) in incoming {
            let size = [img.width(), img.height()];
            let key = self.paint.add(material, out, img);
            uploads.push(TexUpload { key, size, rgba: self.paint.textures[key].img.as_raw().clone(), region: None });
        }
        uploads.extend(self.paint.take_uploads());
        if !uploads.is_empty() {
            self.view.lock().unwrap().pending_tex.extend(uploads);
        }
        let Some(mesh) = &self.mesh else { return };
        let regions = self.modeling.show_regions;
        let state = (mesh.revision, self.paint.textures.len(), regions);
        if self.uploaded == Some(state) {
            return;
        }
        let keys = &self.paint.by_material;
        let up = model_view::build_upload(mesh, regions, |o, s| mesh.export.objects[o].materials.get(s as usize).and_then(|m| keys.get(m).copied()));
        self.view.lock().unwrap().set_mesh(up);
        self.uploaded = Some(state);
    }

    pub(crate) fn pieces(&mut self) -> &[Piece] {
        let Some(mesh) = &self.mesh else { return &[] };
        if self.pieces.as_ref().is_none_or(|p| p.0 != mesh.topology_revision) {
            self.pieces = Some((mesh.topology_revision, mesh.pieces()));
        }
        &self.pieces.as_ref().unwrap().1
    }

    /// The piece holding a triangle: `(object, its triangles)`.
    pub(crate) fn piece_at(&mut self, obj: usize, tri: usize) -> Option<(usize, Vec<u32>)> {
        self.pieces().iter().find(|p| p.obj == obj && p.tris.binary_search(&(tri as u32)).is_ok()).map(|p| (p.obj, p.tris.clone()))
    }

    pub(crate) fn undo(&mut self) {
        if self.tool == ModelTool::Paint && self.paint.can_undo() {
            self.paint.undo();
        } else if let Some(m) = self.mesh.as_mut() {
            m.undo();
        }
    }

    /// Viewport input: camera, brushes, selection, transforms and paint.
    pub(crate) fn viewport_input(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: egui::Rect) {
        if self.modeling_input(ui, resp, rect) {
            return;
        }
        let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        if resp.dragged_by(egui::PointerButton::Secondary) {
            if shift {
                self.cam.pan(resp.drag_delta(), rect);
            } else {
                self.cam.orbit(resp.drag_delta());
            }
        }
        if resp.dragged_by(egui::PointerButton::Middle) {
            self.cam.pan(resp.drag_delta(), rect);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll.abs() > 0.1 {
                self.cam.zoom(scroll);
            }
        }
        if self.mesh.is_none() {
            return;
        }

        // Keyboard, only while the pointer is over the view.
        if resp.hovered() && self.stroke.is_none() {
            let (undo, redo, del, frame) = ui.input(|i| {
                let z = i.key_pressed(egui::Key::Z) && i.modifiers.command;
                (
                    z && !i.modifiers.shift,
                    (z && i.modifiers.shift) || (i.key_pressed(egui::Key::Y) && i.modifiers.command),
                    i.key_pressed(egui::Key::Delete),
                    i.key_pressed(egui::Key::F),
                )
            });
            if undo {
                self.undo();
            }
            let mesh = self.mesh.as_mut().unwrap();
            if redo {
                mesh.redo();
            }
            if del && !mesh.selection.is_empty() {
                mesh.delete_selected_faces();
            }
            if frame {
                if let Some(c) = mesh.selection_center().or(self.hover.map(|h| h.0)) {
                    self.cam.target = c;
                }
            }
        }
        let pointer = resp.hover_pos().or(resp.interact_pointer_pos());
        let started = resp.drag_started_by(egui::PointerButton::Primary);
        // Transform: pressing on a piece that is not selected picks it (the
        // whole piece; Ctrl adds it), so it can be dragged right away.
        // Select: double-click picks a piece.
        let pick = (self.tool == ModelTool::Transform && (started || resp.clicked())) || (self.tool == ModelTool::Select && resp.double_clicked());
        if pick {
            let press = ui.input(|i| i.pointer.press_origin()).filter(|_| started).or(pointer);
            let hit = press.and_then(|p| {
                let (o, d) = self.cam.ray(rect, p);
                self.mesh.as_ref().unwrap().raycast(o, d)
            });
            if let Some(h) = hit {
                let mesh = self.mesh.as_ref().unwrap();
                let v = mesh.export.objects[h.obj].triangles[h.tri][0] as usize;
                let already = mesh.selection.contains(&mesh.group_of(h.obj, v));
                if !already || self.tool == ModelTool::Select {
                    if let Some((obj, tris)) = self.piece_at(h.obj, h.tri) {
                        let mesh = self.mesh.as_mut().unwrap();
                        if !ctrl {
                            mesh.clear_selection();
                        }
                        mesh.select_tris(obj, &tris);
                    }
                }
            }
        }
        let mesh = self.mesh.as_mut().unwrap();

        if let Some(p) = pointer {
            let moving = self.tool == ModelTool::Transform && resp.dragged();
            if !moving && (self.hover.is_none_or(|h| h.1 != p) || resp.dragged()) {
                let (o, d) = self.cam.ray(rect, p);
                self.hover = mesh.raycast(o, d).map(|h| (h.point, p));
            }
        } else {
            self.hover = None;
        }
        let hit_now = |mesh: &EditMesh, cam: &OrbitCam, p: egui::Pos2| {
            let (o, d) = cam.ray(rect, p);
            mesh.raycast(o, d)
        };

        let primary = resp.dragged_by(egui::PointerButton::Primary);
        let stopped = resp.drag_stopped_by(egui::PointerButton::Primary);
        let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.1);
        match self.tool {
            ModelTool::Sculpt => {
                if started {
                    if let Some(p) = pointer {
                        if let Some(h) = hit_now(mesh, &self.cam, p) {
                            mesh.begin_stroke(self.brush, h.point, self.radius, self.symmetric);
                            self.stroke = Some(Stroke { anchor: h.point, start: p, last: h.point });
                        }
                    }
                }
                if primary {
                    if let (Some(s), Some(p)) = (&self.stroke, pointer) {
                        if self.brush == Brush::Grab {
                            let (r, u) = self.cam.axes();
                            let k = self.cam.units_per_point(rect, s.anchor);
                            let d = p - s.start;
                            mesh.grab_to((r * d.x - u * d.y) * k);
                        } else if let Some(h) = hit_now(mesh, &self.cam, p) {
                            let sign = if ctrl { -1.0 } else { 1.0 };
                            // Strength is per second, so the stroke speed does not depend on frame rate.
                            mesh.dab(self.brush, h.point, self.radius, self.strength * sign * dt * 6.0, self.symmetric);
                        }
                    }
                }
                if stopped && self.stroke.take().is_some() {
                    mesh.end_stroke();
                }
            }
            ModelTool::Select => {
                if resp.double_clicked() {
                    // Picked above.
                } else if primary || resp.clicked() {
                    if let Some(h) = pointer.and_then(|p| hit_now(mesh, &self.cam, p)) {
                        mesh.select_sphere(h.point, self.radius, !ctrl, self.symmetric);
                    }
                }
            }
            ModelTool::Transform => {
                if started && !mesh.selection.is_empty() {
                    if let (Some(c), Some(p)) = (mesh.selection_center(), ui.input(|i| i.pointer.press_origin()).or(pointer)) {
                        mesh.begin_transform(self.soft, self.symmetric);
                        self.stroke = Some(Stroke { anchor: c, start: p, last: c });
                    }
                }
                if primary {
                    if let (Some(s), Some(p)) = (&self.stroke, pointer) {
                        let d = p - s.start;
                        let c = s.anchor;
                        let (r, u) = self.cam.axes();
                        let m = match self.xform {
                            XformMode::Move => Mat4::from_translation((r * d.x - u * d.y) * self.cam.units_per_point(rect, c)),
                            XformMode::Rotate => {
                                let axis = (self.cam.target - self.cam.eye()).normalize_or_zero();
                                Mat4::from_translation(c) * Mat4::from_quat(Quat::from_axis_angle(axis, d.x * 0.01)) * Mat4::from_translation(-c)
                            }
                            XformMode::Scale => {
                                let f = (-d.y * 0.005 + d.x * 0.005).exp();
                                Mat4::from_translation(c) * Mat4::from_scale(Vec3::splat(f)) * Mat4::from_translation(-c)
                            }
                        };
                        mesh.apply_transform(m);
                    }
                }
                if stopped && self.stroke.take().is_some() {
                    mesh.end_transform();
                }
            }
            ModelTool::Paint => {
                let c = self.paint_color.to_array();
                let color = [c[0], c[1], c[2]];
                if started {
                    self.paint.begin_stroke();
                    let hit = pointer.and_then(|p| hit_now(mesh, &self.cam, p));
                    if let Some(h) = hit {
                        self.paint.paint_segment(mesh, h.point, h.point, self.radius, color, self.paint_opacity, self.paint_hardness);
                    }
                    let last = hit.map(|h| h.point).unwrap_or(Vec3::NAN);
                    self.stroke = Some(Stroke { anchor: last, start: pointer.unwrap_or_default(), last });
                }
                if primary && !started {
                    if let Some(h) = pointer.and_then(|p| hit_now(mesh, &self.cam, p)) {
                        let from = self.stroke.as_ref().map(|s| s.last).filter(|l| l.is_finite()).unwrap_or(h.point);
                        if from.distance(h.point) > self.radius * 0.1 {
                            self.paint.paint_segment(mesh, from, h.point, self.radius, color, self.paint_opacity, self.paint_hardness);
                            if let Some(s) = self.stroke.as_mut() {
                                s.last = h.point;
                            }
                        }
                    }
                }
                if stopped && self.stroke.take().is_some() {
                    self.paint.end_stroke();
                }
                if resp.clicked() {
                    if let Some(h) = pointer.and_then(|p| hit_now(mesh, &self.cam, p)) {
                        self.paint.begin_stroke();
                        self.paint.paint_segment(mesh, h.point, h.point, self.radius, color, self.paint_opacity, self.paint_hardness);
                        self.paint.end_stroke();
                    }
                }
            }
        }
    }

    /// Prints the pattern on the selected faces, projected from the camera.
    pub(crate) fn print_pattern(&mut self) -> Result<usize, String> {
        let mesh = self.mesh.as_ref().ok_or("no model")?;
        let (_, img) = self.pattern.as_ref().ok_or("pick an image first")?;
        if mesh.selection.is_empty() {
            return Err("select the faces to print on first".into());
        }
        let (r, u) = self.cam.axes();
        self.paint.begin_stroke();
        let n = self.paint.print(mesh, img, r, u, self.pattern_tile, self.keep_shading);
        self.paint.end_stroke();
        if n == 0 {
            return Err("the selected faces have no texture to print on".into());
        }
        Ok(n)
    }

    /// Writes the painted textures (in the background) and remembers them
    /// for Composition → Textures.
    pub(crate) fn save_textures(&mut self) {
        let saves = self.paint.take_saves();
        if saves.is_empty() {
            return;
        }
        let done = Arc::clone(&self.saved_variants);
        let last = Arc::clone(&self.last);
        thread::spawn(move || match write_saves(saves) {
            Ok(v) => done.lock().unwrap().extend(v),
            Err(e) => *last.lock().unwrap() = Some(Err(e)),
        });
    }

    /// Writes the painted textures now (leaving the section); returns what was written.
    pub(crate) fn save_textures_now(&mut self) -> Vec<(String, PathBuf)> {
        let mut out = std::mem::take(&mut *self.saved_variants.lock().unwrap());
        match write_saves(self.paint.take_saves()) {
            Ok(v) => out.extend(v),
            Err(e) => *self.last.lock().unwrap() = Some(Err(e)),
        }
        out
    }

    pub(crate) fn save_project(&mut self, root: &Path) -> Result<PathBuf, String> {
        let glb = self.glb.clone().ok_or("no model")?;
        let mesh = self.mesh.as_ref().ok_or("no model")?;
        let dir = projects_dir(root, &glb).join(mod_slug(&self.name));
        mesh.to_export().save(&dir)?;
        // The project keeps its own copy of the textures from now on.
        let (old_tex, new_tex) = (self.tex_dir(), dir.join("textures"));
        if old_tex.as_ref() != Some(&new_tex) {
            for t in &mut self.paint.textures {
                let edited = t.dirty || t.out.is_file();
                let name = t.out.file_name().map(|n| n.to_os_string()).unwrap_or_default();
                t.out = new_tex.join(name);
                t.dirty |= edited;
            }
        }
        self.project = Some(dir.clone());
        let meta = serde_json::json!({ "source": rel(root, &glb), "name": self.name });
        fs::write(dir.join("edit.json"), serde_json::to_string_pretty(&meta).unwrap()).map_err(|e| e.to_string())?;
        self.clean_revision = self.mesh.as_ref().map(|m| m.revision).unwrap_or(0);
        let written = write_saves(self.paint.take_saves())?;
        self.saved_variants.lock().unwrap().extend(written);
        Ok(dir)
    }
}

impl StudioApp {
    pub(crate) fn draw_model_editor_section(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let root = self.root();
        // A finished build: import the VPK as a skin once the worker is free.
        let pending = self.model_editor.pending_import.lock().ok().and_then(|mut p| {
            let busy = self.state.lock().map(|g| g.busy).unwrap_or(true);
            if busy { None } else { p.take() }
        });
        if let Some((vpk, name)) = pending {
            self.run_skin_import_named(vpk, Some(name));
        }
        let mut saved: Vec<(String, PathBuf)> = std::mem::take(&mut *self.model_editor.saved_variants.lock().unwrap());
        saved.retain(|(_, p)| model_paint::is_composition_variant(p));
        if !saved.is_empty() {
            self.composition.mark_variants(&saved);
        }
        if let Some(e) = self.model_editor.take_loaded(&ctx) {
            self.model_editor.message = Some(Err(e));
        }
        let Some(picked) = self.paint_glb.clone() else {
            ui_kit::empty_state(ui, Icon::DeployedCode, &self.i18n.t("me_title"), &self.i18n.t("me_pick_model"));
            return;
        };
        // The model picked above loads by itself unless there are unsaved edits.
        let me = &mut self.model_editor;
        if me.loading_what.is_none() && me.auto_loaded.as_ref() != Some(&picked) && me.project.is_none() && !me.dirty() {
            me.auto_loaded = Some(picked.clone());
            me.start_load(picked.clone(), root.clone(), &ctx);
        }
        let busy = self.state.lock().map(|g| g.busy).unwrap_or(false);

        ui_kit::side_panel("model_editor_inspector", egui::panel::Side::Left).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("model_editor_tools").auto_shrink([false, false]).show(ui, |ui| {
                self.draw_model_tools(ui, &picked, &root, busy);
            });
        });
        egui::CentralPanel::default().frame(ui_kit::central_frame(0.0)).show_inside(ui, |ui| {
            self.draw_model_toolbar(ui);
            self.draw_model_viewport(ui, &ctx);
        });
    }

    /// Tool switch, undo / redo and view toggles above the model viewport.
    fn draw_model_toolbar(&mut self, ui: &mut egui::Ui) {
        let i18n = &self.i18n;
        let me = &mut self.model_editor;
        ui_kit::toolbar(ui, |ui| {
            let tabs = [
                Tab::new(ModelTool::Sculpt, Icon::Face, i18n.t("me_tool_sculpt")),
                Tab::new(ModelTool::Select, Icon::MyLocation, i18n.t("me_tool_select")),
                Tab::new(ModelTool::Transform, Icon::OpenWith, i18n.t("me_tool_move")),
                Tab::new(ModelTool::Paint, Icon::Brush, i18n.t("me_tool_paint")),
            ];
            let h = size::CONTROL_SM + space::XXS;
            if let Some(t) = ui_kit::segmented_ex(ui, Some(me.tool), &tabs, SegWidth::Natural, false, true, h) {
                me.tool = t;
            }
            ui_kit::toolbar_divider(ui);
            let paint_undo = me.tool == ModelTool::Paint && me.paint.can_undo();
            let (can_undo, can_redo) = me.mesh.as_ref().map(|m| (m.can_undo() || paint_undo, m.can_redo())).unwrap_or((false, false));
            let undo = Btn::icon_only(Variant::Ghost, Icon::Undo).size(BtnSize::Sm).tooltip(i18n.t("me_undo"));
            if ui.add_enabled(can_undo, undo).clicked() {
                me.undo();
            }
            let redo = Btn::icon_only(Variant::Ghost, Icon::Redo).size(BtnSize::Sm).tooltip(i18n.t("me_redo"));
            if ui.add_enabled(can_redo, redo).clicked() {
                if let Some(m) = me.mesh.as_mut() {
                    m.redo();
                }
            }
            ui_kit::toolbar_divider(ui);
            let view_toggle = |ui: &mut egui::Ui, on: &mut bool, icon: Icon, tip: String, keys: Option<&str>| {
                let mut b = Btn::icon_only(Variant::Ghost, icon).size(BtnSize::Sm).selected(*on).tooltip(tip);
                if let Some(k) = keys {
                    b = b.shortcut(k);
                }
                if ui.add(b).clicked() {
                    *on = !*on;
                }
            };
            view_toggle(ui, &mut me.textured, Icon::Texture, i18n.t("me_textured"), None);
            view_toggle(ui, &mut me.modeling.wire, Icon::GridOn, i18n.t("me_view_wire"), None);
            view_toggle(ui, &mut me.modeling.xray, Icon::Layers, i18n.t("me_view_xray"), Some("Alt+Z"));
        });
    }

    /// The model viewport: input, GL paint callback and overlays.
    fn draw_model_viewport(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let view_rect = ui.available_rect_before_wrap();
        ui.allocate_rect(view_rect, egui::Sense::hover());
        let me = &mut self.model_editor;
        let resp = ui.interact(view_rect, ui.id().with("model_editor_view"), egui::Sense::click_and_drag());
        me.viewport_input(ui, &resp, view_rect);
        me.upload();
        let params = DrawParams { view_proj: me.cam.proj(view_rect.aspect_ratio()) * me.cam.view(), view: me.cam.view(), textured: me.textured && !me.modeling.show_regions,
            wire: me.modeling.wire,
            xray: me.modeling.xray,
        };
        let view = Arc::clone(&me.view);
        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            let v = info.viewport_in_pixels();
            if let Ok(mut g) = view.lock() {
                g.paint(painter.gl(), [v.left_px, v.from_bottom_px, v.width_px, v.height_px], &params);
            }
        });
        ui.painter().add(egui::PaintCallback { rect: view_rect, callback: Arc::new(cb) });

        let painter = ui.painter_at(view_rect);
        let error = me.view.lock().unwrap().error.clone();
        let mut pills: Vec<(Option<Icon>, String, Tone)> = Vec::new();
        if me.loading_what.is_some() {
            pills.push((Some(Icon::Sync), self.i18n.t("me_loading"), Tone::Warning));
        }
        if let Some(e) = error {
            pills.push((Some(Icon::Error), e, Tone::Danger));
        }
        if !pills.is_empty() {
            ui_kit::overlay_stack(ui, view_rect.center(), egui::Align2::CENTER_CENTER, &pills);
        }
        // Brush ring at the surface under the pointer.
        if me.tool != ModelTool::Transform {
            if let Some((p, _)) = me.hover {
                if let Some(c) = me.cam.project(view_rect, p) {
                    let col = if me.tool == ModelTool::Paint { me.paint_color } else { theme::ACCENT_AMBER() };
                    painter.circle_stroke(c, me.radius / me.cam.units_per_point(view_rect, p), egui::Stroke::new(1.5_f32, col));
                    if me.symmetric && me.tool != ModelTool::Paint {
                        let mp = Vec3::new(p.x, -p.y, p.z);
                        if let Some(mc) = me.cam.project(view_rect, mp) {
                            painter.circle_stroke(mc, me.radius / me.cam.units_per_point(view_rect, mp), egui::Stroke::new(1.0_f32, theme::TEXT_MUTED()));
                        }
                    }
                }
            }
        } else if let Some(c) = me.mesh.as_ref().and_then(|m| m.selection_center()).and_then(|c| me.cam.project(view_rect, c)) {
            painter.circle_filled(c, space::XS, theme::ACCENT_AMBER());
        }
        let hint = match me.tool {
            ModelTool::Sculpt => "me_hint_sculpt",
            ModelTool::Select => "me_hint_select",
            ModelTool::Transform => "me_hint_move",
            ModelTool::Paint => "me_hint_paint",
        };
        ui_kit::overlay_pill(
            ui,
            view_rect.left_bottom() + egui::vec2(space::SM, -space::SM),
            egui::Align2::LEFT_BOTTOM,
            Some(Icon::Keyboard),
            &self.i18n.t(hint),
            Tone::Neutral,
        );
        let modal_hint = if me.modeling.modal.is_some() { self.i18n.t("me_modal_hint") } else { self.i18n.t("me_box_hint") };
        me.draw_modeling_overlay(&painter, view_rect, &modal_hint);
        if me.stroke.is_some() || resp.dragged() || me.modeling.modal.is_some() {
            ctx.request_repaint();
        }
    }

    pub(crate) fn run_model_mod_build(&mut self, root: &Path) {
        let me = &mut self.model_editor;
        let (Some(mesh), Some(glb), Some(model_dir), Some(tex_dir)) = (me.mesh.as_ref(), me.glb.clone(), me.model_dir(), me.tex_dir()) else { return };
        let ToolStatus::Ready(cli) = check_tool_status(&self.cfg.source2viewer_cli, root) else {
            *me.last.lock().unwrap() = Some(Err("Source2Viewer-CLI is needed to build the mod.".into()));
            return;
        };
        let export = mesh.to_export();
        let built_revision = mesh.revision;
        let saves = me.paint.take_saves();
        let target = ModTarget {
            root: root.to_path_buf(),
            cli,
            name: me.name.clone(),
            hero_model: None,
            base_mod: skin_mod_vpk(&glb, root),
        };
        let state = Arc::clone(&self.state);
        let last = Arc::clone(&me.last);
        let pending = Arc::clone(&me.pending_import);
        let saved_variants = Arc::clone(&me.saved_variants);
        let label = self.i18n.t("me_building");
        let done_label = self.i18n.t("me_done");
        {
            let mut g = state.lock().unwrap();
            if g.busy {
                return;
            }
            g.busy = true;
            g.progress = Some(0.0);
            g.progress_label = label.clone();
            g.status = label.clone();
        }
        me.clean_revision = built_revision;
        *last.lock().unwrap() = None;
        Self::push_log(&state, format!(">> Building model mod '{}' from {}...", target.name, glb.display()));
        thread::spawn(move || {
            let progress = |p: f32, msg: &str| {
                if let Ok(mut g) = state.lock() {
                    g.progress = Some(p);
                    g.progress_label = msg.to_string();
                    g.status = format!("{label} — {msg}");
                }
            };
            let res = (|| {
                progress(0.02, "Saving textures…");
                saved_variants.lock().unwrap().extend(write_saves(saves)?);
                let mut export = export;
                prepare_build(&mut export, &tex_dir, &model_dir);
                blend_skin::build_mod_from_export(&target, export, &progress)
            })();
            let mut g = state.lock().unwrap();
            g.busy = false;
            g.progress = None;
            g.progress_label.clear();
            let out = match res {
                Ok(r) => {
                    g.status = format!("Mod ready: {}", r.vpk.display());
                    g.logs.push(format!("MOD_OK: {} (model {}, textures {:?})", r.vpk.display(), r.hero_model, r.textures));
                    for n in &r.notes {
                        g.logs.push(format!("Note: {n}"));
                    }
                    *pending.lock().unwrap() = Some((r.vpk.clone(), r.slug.clone()));
                    Ok(format!("{done_label}\n{}", r.vpk.display()))
                }
                Err(e) => {
                    g.status = format!("Model mod failed: {e}");
                    g.logs.push(format!("ERROR: {e}"));
                    Err(e)
                }
            };
            drop(g);
            *last.lock().unwrap() = Some(out);
        });
    }

    /// Writes `renders/mods/<name>/<name>.blend`: the hero's armature and
    /// materials with the edited meshes (`scripts/blender/import_mod_mesh.py`).
    pub(crate) fn run_model_blend_export(&mut self, root: &Path) {
        if !self.require_blender() {
            return;
        }
        let me = &mut self.model_editor;
        let (Some(mesh), Some(glb)) = (me.mesh.as_ref(), me.glb.clone()) else { return };
        let ToolStatus::Ready(blender) = check_tool_status(&self.cfg.blender, root) else {
            *me.last.lock().unwrap() = Some(Err("Blender is needed to write a .blend.".into()));
            return;
        };
        let export = mesh.to_export();
        let slug = mod_slug(&me.name);
        let root = root.to_path_buf();
        let state = Arc::clone(&self.state);
        let last = Arc::clone(&me.last);
        let label = self.i18n.t("me_blend_writing");
        {
            let mut g = state.lock().unwrap();
            if g.busy {
                return;
            }
            g.busy = true;
            g.progress = None;
            g.status = label;
        }
        *last.lock().unwrap() = None;
        thread::spawn(move || {
            let res = (|| {
                let work = root.join("assets").join("_raw").join(format!("_blendout_{slug}"));
                let _ = fs::remove_dir_all(&work);
                export.save(&work)?;
                let out = root.join("renders").join("mods").join(&slug).join(format!("{slug}.blend"));
                let run = Command::new(&blender)
                    .args(["--background", "--factory-startup", "--python"])
                    .arg(root.join("scripts/blender/import_mod_mesh.py"))
                    .arg("--")
                    .arg("--glb")
                    .arg(&glb)
                    .arg("--mesh")
                    .arg(&work)
                    .arg("--out")
                    .arg(&out)
                    .output()
                    .map_err(|e| format!("Blender: {e}"))?;
                let _ = fs::remove_dir_all(&work);
                if !String::from_utf8_lossy(&run.stdout).contains("IMPORT_OK:") {
                    let err = String::from_utf8_lossy(&run.stderr);
                    return Err(format!("Blender could not write the file: {}", err.lines().last().unwrap_or("")));
                }
                Ok(out)
            })();
            let mut g = state.lock().unwrap();
            g.busy = false;
            let msg = match res {
                Ok(p) => {
                    g.status = format!(".blend ready: {}", p.display());
                    g.logs.push(format!("BLEND_OK: {}", p.display()));
                    Ok(p.display().to_string())
                }
                Err(e) => {
                    g.status = format!(".blend failed: {e}");
                    g.logs.push(format!("ERROR: {e}"));
                    Err(e)
                }
            };
            drop(g);
            *last.lock().unwrap() = Some(msg);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Haze test model: trousers printed with `assets/prints/print_test.png`
    /// (the game's own mesh, nothing added), built as a mod.
    /// `cargo test haze_print_model -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn haze_print_model() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let glb = root.join("assets/heroes/haze/haze.glb");
        let model_dir = glb.parent().unwrap().to_path_buf();
        let mut mesh = EditMesh::new(hero_mesh::export_from_glb(&glb).unwrap());
        let mat = |m: &EditMesh, p: &Piece| m.export.objects[p.obj].materials[p.slot as usize].clone();
        let z = |m: &EditMesh, o: usize, t: u32| m.export.objects[o].triangles[t as usize].map(|v| m.export.objects[o].positions[v as usize][2]);
        let pieces = mesh.pieces();
        // Trousers: the big body piece from the knees up; faces below the belt.
        let body = pieces.iter().find(|p| mat(&mesh, p) == "hazev2" && p.min.z > 0.4 && p.min.z < 0.6 && p.max.z > 1.5).unwrap().clone();
        let trousers: Vec<u32> = body.tris.iter().copied().filter(|&t| z(&mesh, body.obj, t).iter().all(|&h| h < 1.38)).collect();

        // Print on the trousers, seen from the front (Haze faces +X).
        mesh.select_tris(body.obj, &trousers);
        let colors = model_view::glb_base_colors(&glb);
        let orig = colors.get("hazev2").unwrap();
        let mut paint = TexturePaint::default();
        let name = "haze print";
        let project = projects_dir(&root, &glb).join(mod_slug(name));
        let tex_dir = project.join("textures");
        paint.add("hazev2".into(), model_paint::variant_path(&tex_dir, &model_dir, orig), image::open(orig).unwrap().to_rgba8());
        let pattern = image::open(root.join("assets/prints/print_test.png")).unwrap().to_rgba8();
        let n = paint.print(&mesh, &pattern, Vec3::Y, Vec3::Z, 0.32, 0.8);
        eprintln!("printed {n} texels");
        let written = write_saves(paint.take_saves()).unwrap();
        eprintln!("variant {:?}", written);

        // Save the project and build the mod.
        mesh.to_export().save(&project).unwrap();
        let meta = serde_json::json!({ "source": rel(&root, &glb), "name": name });
        fs::write(project.join("edit.json"), serde_json::to_string_pretty(&meta).unwrap()).unwrap();
        let mut export = mesh.to_export();
        let target = ModTarget {
            root: root.clone(),
            cli: root.join("tools/source2viewer/Source2Viewer-CLI"),
            name: name.into(),
            hero_model: None,
            base_mod: None,
        };
        prepare_build(&mut export, &tex_dir, &model_dir);
        let r = blend_skin::build_mod_from_export(&target, export, &|p, m| eprintln!("{p:.2} {m}")).unwrap();
        eprintln!("{r:#?}");
    }
}
