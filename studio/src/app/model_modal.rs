//! Composition → Model: Blender-style editing on top of the tools.
//!
//! - **G / R / S** move, rotate or scale the selection with the mouse; **X / Y / Z**
//!   lock an axis (Shift + axis: everything but it), a typed number gives an
//!   exact value (metres, degrees, factor), **Enter** / left click confirms,
//!   **Esc** / right click cancels.
//! - **B** (or the Select tool's box mode) box-selects; Shift adds, Ctrl removes.
//! - **A** all, **Alt+A** none, **Ctrl+I** invert, **Ctrl + / −** grow / shrink,
//!   **L** the piece under the pointer, **Ctrl+L** everything linked,
//!   **H** hide, **Shift+H** hide the rest, **Alt+H** show all, **X** delete,
//!   **1 / 3 / 7** front / side / top views (Ctrl: the opposite side),
//!   **Alt+Z** X-ray.
//!
//! Also the "plain body" helpers used by the sections panel: smoothing out
//! clothing and filling it with one colour.

use glam::{Mat4, Quat, Vec3};

use super::model_editor::{ModelEditorUi, ModelTool, XformMode};
use super::model_view::OrbitCam;
use crate::modding::mesh_edit::SelectOp;
use crate::modding::mesh_regions::BodyRegion;
use crate::*;

/// A running keyboard transform (G / R / S).
pub(crate) struct Modal {
    pub(crate) kind: XformMode,
    pub(crate) axis: Option<usize>,
    /// Shift + axis: every axis but that one.
    pub(crate) plane: bool,
    pub(crate) start: egui::Pos2,
    pub(crate) center: Vec3,
    pub(crate) typed: String,
    /// What the HUD shows ("Move Z 0.120 m").
    pub(crate) label: String,
}

pub(crate) struct Modeling {
    /// Colour the view by body section.
    pub(crate) show_regions: bool,
    pub(crate) wire: bool,
    pub(crate) xray: bool,
    /// Box select skips vertices facing away (off: selects through).
    pub(crate) front_only: bool,
    /// The Select tool drags a box instead of painting the selection.
    pub(crate) box_mode: bool,
    /// B pressed: the next drag is a box.
    pub(crate) box_armed: bool,
    pub(crate) box_drag: Option<(egui::Pos2, SelectOp)>,
    pub(crate) modal: Option<Modal>,
    pub(crate) relax_iters: usize,
    pub(crate) tighten: f32,
    pub(crate) base_color: egui::Color32,
    pub(crate) fill_shading: f32,
    /// Section stats, gear size and loose pieces for the panel, by
    /// `(topology revision, hidden triangles)`.
    pub(crate) section_cache: Option<((u64, usize), SectionInfo)>,
}

#[derive(Clone, Default)]
pub(crate) struct SectionInfo {
    pub(crate) stats: Vec<crate::modding::mesh_edit::RegionStat>,
    pub(crate) gear: usize,
    pub(crate) loose: Vec<(usize, Vec<u32>)>,
}

impl Default for Modeling {
    fn default() -> Self {
        Self {
            show_regions: false,
            wire: false,
            xray: false,
            front_only: true,
            box_mode: false,
            box_armed: false,
            box_drag: None,
            modal: None,
            relax_iters: 12,
            tighten: 0.0,
            base_color: egui::Color32::from_rgb(178, 150, 132),
            fill_shading: 0.35,
            section_cache: None,
        }
    }
}

const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const AXIS_NAMES: [&str; 3] = ["X", "Y", "Z"];

pub(crate) fn axis_color(a: usize) -> egui::Color32 {
    [egui::Color32::from_rgb(230, 80, 80), egui::Color32::from_rgb(120, 210, 90), egui::Color32::from_rgb(90, 140, 240)][a]
}

impl Modal {
    /// The transform for the pointer at `p` (or the typed value).
    fn matrix(&mut self, cam: &OrbitCam, rect: egui::Rect, p: egui::Pos2) -> Mat4 {
        let c = self.center;
        let typed: Option<f32> = self.typed.parse().ok();
        let axis_txt = match (self.axis, self.plane) {
            (Some(a), false) => AXIS_NAMES[a].to_string(),
            (Some(a), true) => format!("not {}", AXIS_NAMES[a]),
            _ => String::new(),
        };
        let cs = cam.project(rect, c).unwrap_or(rect.center());
        match self.kind {
            XformMode::Move => {
                let delta = if let Some(v) = typed {
                    let a = self.axis.filter(|_| !self.plane).unwrap_or(0);
                    AXES[a] * v
                } else {
                    let d = p - self.start;
                    let (r, u) = cam.axes();
                    let world = (r * d.x - u * d.y) * cam.units_per_point(rect, c);
                    match (self.axis, self.plane) {
                        (Some(a), false) => {
                            // Follow the axis as drawn on screen.
                            let ax = AXES[a];
                            let sd = cam.project(rect, c + ax * 0.1).map(|q| q - cs).unwrap_or_default();
                            if sd.length_sq() > 4.0 {
                                ax * (d.dot(sd) / sd.length_sq() * 0.1)
                            } else {
                                ax * world.dot(ax)
                            }
                        }
                        (Some(a), true) => world - AXES[a] * world.dot(AXES[a]),
                        _ => world,
                    }
                };
                self.label = format!("Move {axis_txt}  {:.3}  {:.3}  {:.3} m", delta.x, delta.y, delta.z);
                Mat4::from_translation(delta)
            }
            XformMode::Rotate => {
                let fwd = (cam.target - cam.eye()).normalize_or_zero();
                let (axis, flip) = match self.axis {
                    Some(a) => (AXES[a], AXES[a].dot(fwd) < 0.0),
                    None => (fwd, false),
                };
                let angle = match typed {
                    Some(deg) => deg.to_radians(),
                    None => {
                        let (v0, v1) = (self.start - cs, p - cs);
                        let a = (v0.x * v1.y - v0.y * v1.x).atan2(v0.dot(v1));
                        if flip { -a } else { a }
                    }
                };
                self.label = format!("Rotate {axis_txt}  {:.1}°", angle.to_degrees());
                Mat4::from_translation(c) * Mat4::from_quat(Quat::from_axis_angle(axis, angle)) * Mat4::from_translation(-c)
            }
            XformMode::Scale => {
                let f = typed.unwrap_or_else(|| (p - cs).length() / (self.start - cs).length().max(1.0));
                let s = match (self.axis, self.plane) {
                    (Some(a), false) => {
                        let mut s = Vec3::ONE;
                        s[a] = f;
                        s
                    }
                    (Some(a), true) => {
                        let mut s = Vec3::splat(f);
                        s[a] = 1.0;
                        s
                    }
                    _ => Vec3::splat(f),
                };
                self.label = format!("Scale {axis_txt}  {f:.3}");
                Mat4::from_translation(c) * Mat4::from_scale(s) * Mat4::from_translation(-c)
            }
        }
    }
}

impl ModelEditorUi {
    /// Keyboard and box-select input. Returns true when it used the pointer
    /// this frame (a transform or a box is running), so the tools skip it.
    pub(crate) fn modeling_input(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: egui::Rect) -> bool {
        if self.mesh.is_none() {
            return false;
        }
        if self.modeling.modal.is_some() {
            self.modal_step(ui, rect);
            ui.ctx().request_repaint();
            return true;
        }
        if self.box_step(ui, resp, rect) {
            return true;
        }
        if !resp.hovered() || self.stroke.is_some() || ui.ctx().wants_keyboard_input() {
            return false;
        }
        let pointer = resp.hover_pos();
        let keys = ui.input(|i| {
            let m = i.modifiers;
            let k = |key| i.key_pressed(key);
            let plain = !m.command && !m.alt && !m.shift;
            [
                k(egui::Key::G) && plain,
                k(egui::Key::R) && plain,
                k(egui::Key::S) && plain,
                k(egui::Key::A) && plain,
                k(egui::Key::A) && m.alt,
                k(egui::Key::I) && m.command,
                (k(egui::Key::Plus) || k(egui::Key::Equals)) && m.command,
                k(egui::Key::Minus) && m.command,
                k(egui::Key::L) && !m.command,
                k(egui::Key::L) && m.command,
                k(egui::Key::H) && plain,
                k(egui::Key::H) && m.shift,
                k(egui::Key::H) && m.alt,
                k(egui::Key::X) && plain,
                k(egui::Key::B) && plain,
                k(egui::Key::Z) && m.alt,
                k(egui::Key::Num1),
                k(egui::Key::Num3),
                k(egui::Key::Num7),
                m.command,
                m.shift,
            ]
        });
        let [g, r, s, all, none, invert, grow, shrink, pick_linked, linked, hide, hide_rest, unhide, del, boxk, xray, v1, v3, v7, ctrl, shift] = keys;
        let mesh = self.mesh.as_mut().unwrap();
        if (g || r || s) && !mesh.selection.is_empty() {
            if let (Some(c), Some(p)) = (mesh.selection_center(), pointer) {
                mesh.begin_transform(self.soft, self.symmetric);
                let kind = if g { XformMode::Move } else if r { XformMode::Rotate } else { XformMode::Scale };
                self.modeling.modal = Some(Modal { kind, axis: None, plane: false, start: p, center: c, typed: String::new(), label: String::new() });
                return true;
            }
        }
        if all {
            mesh.select_all();
        }
        if none {
            mesh.clear_selection();
        }
        if invert {
            mesh.invert_selection();
        }
        if grow {
            mesh.grow_selection();
        }
        if shrink {
            mesh.shrink_selection();
        }
        if linked {
            mesh.select_linked();
        }
        if hide {
            mesh.hide_selected(false);
        }
        if hide_rest {
            mesh.hide_selected(true);
        }
        if unhide {
            mesh.unhide_all();
        }
        if del && !mesh.selection.is_empty() {
            mesh.delete_selected_faces();
        }
        if pick_linked {
            if let Some(h) = pointer.and_then(|p| {
                let (o, d) = self.cam.ray(rect, p);
                self.mesh.as_ref().unwrap().raycast(o, d)
            }) {
                if let Some((obj, tris)) = self.piece_at(h.obj, h.tri) {
                    let mesh = self.mesh.as_mut().unwrap();
                    if !shift {
                        mesh.clear_selection();
                    }
                    mesh.select_tris(obj, &tris);
                }
            }
        }
        if boxk {
            self.modeling.box_armed = true;
        }
        if xray {
            self.modeling.xray = !self.modeling.xray;
        }
        let half_pi = std::f32::consts::FRAC_PI_2;
        let view = if v1 {
            Some((if ctrl { std::f32::consts::PI } else { 0.0 }, 0.0))
        } else if v3 {
            Some((if ctrl { half_pi } else { -half_pi }, 0.0))
        } else if v7 {
            Some((0.0, if ctrl { -1.5 } else { 1.5 }))
        } else {
            None
        };
        if let Some((yaw, pitch)) = view {
            self.cam.yaw = yaw;
            self.cam.pitch = pitch;
        }
        false
    }

    fn modal_step(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let (p, ev) = ui.input(|i| {
            let k = |key| i.key_pressed(key);
            let digit = (0..10).find(|&d| {
                k([
                    egui::Key::Num0,
                    egui::Key::Num1,
                    egui::Key::Num2,
                    egui::Key::Num3,
                    egui::Key::Num4,
                    egui::Key::Num5,
                    egui::Key::Num6,
                    egui::Key::Num7,
                    egui::Key::Num8,
                    egui::Key::Num9,
                ][d])
            });
            let axis = [egui::Key::X, egui::Key::Y, egui::Key::Z].iter().position(|&a| k(a));
            (
                i.pointer.hover_pos(),
                (
                    axis,
                    i.modifiers.shift,
                    digit,
                    k(egui::Key::Period) || k(egui::Key::Comma),
                    k(egui::Key::Minus),
                    k(egui::Key::Backspace),
                    k(egui::Key::Enter) || i.pointer.button_pressed(egui::PointerButton::Primary),
                    k(egui::Key::Escape) || i.pointer.button_pressed(egui::PointerButton::Secondary),
                ),
            )
        });
        let (axis, shift, digit, dot, minus, back, confirm, cancel) = ev;
        let mesh = self.mesh.as_mut().unwrap();
        if cancel {
            mesh.cancel_transform();
            self.modeling.modal = None;
            return;
        }
        let m = self.modeling.modal.as_mut().unwrap();
        if let Some(a) = axis {
            // Same axis again: unlock (Blender cycles global → local → off).
            if m.axis == Some(a) && m.plane == shift {
                m.axis = None;
            } else {
                m.axis = Some(a);
                m.plane = shift;
            }
        }
        if let Some(d) = digit {
            m.typed.push(char::from(b'0' + d as u8));
        }
        if dot && !m.typed.contains('.') {
            m.typed.push('.');
        }
        if minus {
            if m.typed.starts_with('-') {
                m.typed.remove(0);
            } else {
                m.typed.insert(0, '-');
            }
        }
        if back {
            m.typed.pop();
        }
        let p = p.unwrap_or(m.start);
        let xf = m.matrix(&self.cam, rect, p);
        mesh.apply_transform(xf);
        if confirm {
            mesh.end_transform();
            self.modeling.modal = None;
        }
    }

    /// Box select: B arms it once, or the Select tool's box mode.
    fn box_step(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: egui::Rect) -> bool {
        let boxing = self.modeling.box_armed || (self.tool == ModelTool::Select && self.modeling.box_mode);
        if !boxing && self.modeling.box_drag.is_none() {
            return false;
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
            let op = if ctrl { SelectOp::Remove } else if shift { SelectOp::Add } else { SelectOp::Set };
            let start = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            self.modeling.box_drag = start.map(|s| (s, op));
        }
        if let Some((start, op)) = self.modeling.box_drag {
            if resp.drag_stopped() || !resp.dragged() {
                let end = resp.interact_pointer_pos().or(resp.hover_pos()).unwrap_or(start);
                let sel = egui::Rect::from_two_pos(start, end);
                let cam = self.cam;
                let eye = self.modeling.front_only.then(|| cam.eye());
                if let Some(mesh) = self.mesh.as_mut() {
                    mesh.select_screen(op, eye, |p| cam.project(rect, p).is_some_and(|q| sel.contains(q)));
                }
                self.modeling.box_drag = None;
                self.modeling.box_armed = false;
            }
            return true;
        }
        if self.modeling.box_armed && (resp.clicked() || resp.secondary_clicked()) {
            self.modeling.box_armed = false;
            return true;
        }
        // Box mode: a click on its own clears the selection (keeps it with Shift / Ctrl).
        if resp.clicked() && !resp.double_clicked() {
            let keep = ui.input(|i| i.modifiers.shift || i.modifiers.command);
            if let (false, Some(mesh)) = (keep, self.mesh.as_mut()) {
                mesh.clear_selection();
            }
            return true;
        }
        false
    }

    /// Box, locked axis and the running transform's readout over the view.
    pub(crate) fn draw_modeling_overlay(&self, painter: &egui::Painter, rect: egui::Rect, hint: &str) {
        let accent = theme::ACCENT_AMBER();
        if let (Some((start, _)), Some(p)) = (self.modeling.box_drag, painter.ctx().input(|i| i.pointer.hover_pos())) {
            let r = egui::Rect::from_two_pos(start, p);
            painter.rect_filled(r, 0.0, accent.gamma_multiply(0.08));
            painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, accent));
        }
        let mut lines: Vec<String> = Vec::new();
        if let Some(m) = &self.modeling.modal {
            if let (Some(a), Some(c)) = (m.axis, self.cam.project(rect, m.center)) {
                let axes: Vec<usize> = if m.plane { (0..3).filter(|&k| k != a).collect() } else { vec![a] };
                for k in axes {
                    if let Some(q) = self.cam.project(rect, m.center + AXES[k] * 0.1) {
                        let dir = (q - c).normalized() * rect.width().max(rect.height()) * 2.0;
                        painter.line_segment([c - dir, c + dir], egui::Stroke::new(1.0_f32, axis_color(k)));
                    }
                }
            }
            let typed = if m.typed.is_empty() { String::new() } else { format!("   [{}]", m.typed) };
            lines.push(format!("{}{typed}", m.label));
            lines.push(hint.to_string());
        } else if self.modeling.box_armed || (self.tool == ModelTool::Select && self.modeling.box_mode) {
            lines.push(hint.to_string());
        }
        if !lines.is_empty() {
            let text = lines.join("\n");
            let galley = painter.layout_no_wrap(text, egui::FontId::monospace(12.0), egui::Color32::WHITE);
            let pos = rect.center_top() + egui::vec2(-galley.size().x * 0.5, 10.0);
            painter.rect_filled(egui::Rect::from_min_size(pos, galley.size()).expand(6.0), 5.0, egui::Color32::from_black_alpha(170));
            painter.galley(pos, galley, egui::Color32::WHITE);
        }
    }

    /// Fills the selected faces' texture with one colour; `shading` keeps
    /// that much of the original light and dark (folds, seams).
    pub(crate) fn fill_selection(&mut self, color: egui::Color32, shading: f32) -> Result<usize, String> {
        let mesh = self.mesh.as_ref().ok_or("no model")?;
        if mesh.selection.is_empty() {
            return Err("select the faces to fill first".into());
        }
        let c = color.to_array();
        let swatch = image::RgbaImage::from_pixel(1, 1, image::Rgba([c[0], c[1], c[2], 255]));
        self.paint.begin_stroke();
        let n = self.paint.print(mesh, &swatch, Vec3::Y, Vec3::Z, 1.0, shading);
        self.paint.end_stroke();
        if n == 0 {
            return Err("the selected faces have no texture to fill".into());
        }
        Ok(n)
    }

    /// Plain body: removes the gear (weapons, packs, hoses…) and the loose
    /// clothing pieces (pockets, straps, pouches), smooths the
    /// clothed sections and fills them with the base colour. Head, hands and
    /// feet are kept. Each step can be undone.
    pub(crate) fn make_plain_body(&mut self) -> Result<usize, String> {
        let (iters, tighten, color, shading) = (self.modeling.relax_iters, self.modeling.tighten, self.modeling.base_color, self.modeling.fill_shading);
        let mesh = self.mesh.as_mut().ok_or("no model")?;
        mesh.unhide_all();
        let gear = mesh.region_tris(&[BodyRegion::Gear]);
        if !gear.is_empty() {
            mesh.select_regions(&[BodyRegion::Gear], SelectOp::Set);
            mesh.delete_selected_faces();
        }
        let clothed: Vec<BodyRegion> = BodyRegion::CLOTHED.iter().copied().filter(|&r| r != BodyRegion::Gear).collect();
        let loose = mesh.loose_pieces(&mesh.pieces(), &clothed);
        if !loose.is_empty() {
            mesh.clear_selection();
            for (o, tris) in &loose {
                mesh.select_tris(*o, tris);
            }
            mesh.delete_selected_faces();
        }
        mesh.select_regions(&clothed, SelectOp::Set);
        mesh.relax_selection(iters, tighten);
        let n = self.fill_selection(color, shading)?;
        Ok(n)
    }
}
