//! Blender-style transform gizmo drawn over a 3D viewport: coloured axis arrows with cone
//! tips (drag to move along X / Y / Z), one rotation ring per axis (drag around it to
//! rotate), and a centre circle (drag to move freely in the camera plane).
//!
//! Pure screen-space geometry over egui: the caller supplies the viewport's
//! view-projection matrix and its screen rect, hit-tests the pointer with
//! [`Gizmo::hit`], paints with [`Gizmo::paint`], and turns pointer motion into
//! world-space edits with [`Gizmo::drag_move`] / [`Gizmo::drag_rotate`].

use eframe::egui;
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};

/// Arrow length on screen, in points.
const ARROW_PX: f32 = 88.0;
/// Rotation ring radius on screen, in points (a little inside the arrow tips).
const RING_PX: f32 = 66.0;
const CENTER_PX: f32 = 11.0;
const PICK_PX: f32 = 8.0;
const RING_SEGMENTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    /// Move along world axis 0 = X, 1 = Y, 2 = Z.
    Axis(usize),
    /// Rotate around world axis 0 = X, 1 = Y, 2 = Z.
    Ring(usize),
    /// Move in the camera plane.
    Free,
}

/// Which handles a gizmo offers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Arrows, rings and the centre circle.
    MoveRotate,
    /// Arrows and the centre circle only (lights, points).
    Move,
    /// Rings only (bones, which pose by turning).
    Rotate,
}

impl Mode {
    fn rings(self) -> bool {
        self != Mode::Move
    }

    fn moves(self) -> bool {
        self != Mode::Rotate
    }
}

const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// Axis colours (X red, Y green, Z blue), shared with every viewport via the theme.
pub(crate) fn axis_color(axis: usize) -> egui::Color32 {
    crate::theme::axis_color(axis)
}

/// Hovered / dragged handle highlight.
fn hover_color() -> egui::Color32 {
    crate::theme::KEYFRAME()
}

/// Light ink for the free-move centre (reads on any 3D render).
fn light_ink() -> egui::Color32 {
    crate::render_mode_ui::shade_light()
}

/// Dark outline behind handles so they read on bright renders.
fn outline_ink(alpha: u8) -> egui::Color32 {
    crate::theme::with_alpha(crate::render_mode_ui::shade_dark(), alpha)
}

pub(crate) struct Gizmo {
    vpm: Mat4,
    inv: Mat4,
    rect: egui::Rect,
    origin: Vec3,
    cam_pos: Vec3,
    mode: Mode,
    /// World length that spans ARROW_PX on screen at the origin.
    unit: f32,
    center: egui::Pos2,
}

impl Gizmo {
    /// `None` when the origin is behind the camera or off any sensible projection.
    pub(crate) fn new(vpm: Mat4, rect: egui::Rect, origin: Vec3, mode: Mode) -> Option<Self> {
        let inv = vpm.inverse();
        let cam_pos = inv.project_point3(Vec3::new(0.0, 0.0, -1.0));
        let far = inv.project_point3(Vec3::new(0.0, 0.0, 1.0));
        let forward = (far - cam_pos).normalize_or_zero();
        let depth = (origin - cam_pos).dot(forward);
        if depth <= 1e-3 {
            return None;
        }
        let mut g = Self { vpm, inv, rect, origin, cam_pos, mode, unit: 1.0, center: egui::Pos2::ZERO };
        g.center = g.to_screen(origin)?;
        // World size of ARROW_PX at the origin's depth: offset the origin along the
        // camera's screen-right direction and measure.
        let right = g.screen_ray(g.center + egui::vec2(ARROW_PX, 0.0))?;
        let at_depth = right.0 + right.1 * ((origin - right.0).dot(forward) / right.1.dot(forward).max(1e-6));
        g.unit = (at_depth - origin).length().max(1e-4);
        Some(g)
    }

    fn to_screen(&self, p: Vec3) -> Option<egui::Pos2> {
        let c = self.vpm * p.extend(1.0);
        if c.w <= 1e-5 {
            return None;
        }
        let n = c.truncate() / c.w;
        Some(egui::pos2(
            self.rect.left() + (n.x * 0.5 + 0.5) * self.rect.width(),
            self.rect.top() + (0.5 - n.y * 0.5) * self.rect.height(),
        ))
    }

    /// Camera ray (origin, unit direction) through a screen point.
    fn screen_ray(&self, pos: egui::Pos2) -> Option<(Vec3, Vec3)> {
        let nx = (pos.x - self.rect.left()) / self.rect.width().max(1.0) * 2.0 - 1.0;
        let ny = 1.0 - (pos.y - self.rect.top()) / self.rect.height().max(1.0) * 2.0;
        let p0 = self.inv.project_point3(Vec3::new(nx, ny, -1.0));
        let p1 = self.inv.project_point3(Vec3::new(nx, ny, 1.0));
        let d = (p1 - p0).normalize_or_zero();
        (d != Vec3::ZERO).then_some((p0, d))
    }

    fn tip(&self, axis: usize) -> Option<egui::Pos2> {
        self.to_screen(self.origin + AXES[axis] * self.unit)
    }

    /// Screen polyline of an axis ring, each point flagged as facing the camera.
    fn ring(&self, axis: usize) -> Vec<(egui::Pos2, bool)> {
        let (u, v) = (AXES[(axis + 1) % 3], AXES[(axis + 2) % 3]);
        let r = self.unit * RING_PX / ARROW_PX;
        let to_cam = (self.cam_pos - self.origin).normalize_or_zero();
        (0..=RING_SEGMENTS)
            .filter_map(|i| {
                let t = i as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
                let dir = u * t.cos() + v * t.sin();
                let p = self.to_screen(self.origin + dir * r)?;
                Some((p, dir.dot(to_cam) >= -0.05))
            })
            .collect()
    }

    /// The handle under `pos`, preferring the centre, then arrows, then rings.
    pub(crate) fn hit(&self, pos: egui::Pos2) -> Option<Handle> {
        if self.mode.moves() && pos.distance(self.center) <= CENTER_PX + 3.0 {
            return Some(Handle::Free);
        }
        let mut best: Option<(f32, Handle)> = None;
        let mut consider = |d: f32, h: Handle| {
            if d <= PICK_PX && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, h));
            }
        };
        for axis in (0..3).filter(|_| self.mode.moves()) {
            if let Some(tip) = self.tip(axis) {
                // Arrows seen end-on are too short to grab reliably; skip them.
                if tip.distance(self.center) > 14.0 {
                    consider(seg_dist(pos, self.center, tip) * 0.85, Handle::Axis(axis));
                }
            }
        }
        if self.mode.rings() {
            for axis in 0..3 {
                let pts = self.ring(axis);
                for w in pts.windows(2) {
                    // The front half only: behind-the-object arcs would steal clicks.
                    if w[0].1 && w[1].1 {
                        consider(seg_dist(pos, w[0].0, w[1].0), Handle::Ring(axis));
                    }
                }
            }
        }
        best.map(|(_, h)| h)
    }

    pub(crate) fn paint(&self, painter: &egui::Painter, hovered: Option<Handle>, active: Option<Handle>) {
        let lit = |h: Handle| hovered == Some(h) || active == Some(h);
        let dragging = active.is_some();
        let dim = |c: egui::Color32, f: f32| c.linear_multiply(f);

        if self.mode.rings() {
            for axis in 0..3 {
                let h = Handle::Ring(axis);
                if dragging && active != Some(h) {
                    continue;
                }
                let col = if lit(h) { hover_color() } else { axis_color(axis) };
                let w: f32 = if lit(h) { 3.4 } else { 2.2 };
                let pts = self.ring(axis);
                for s in pts.windows(2) {
                    let front = s[0].1 && s[1].1;
                    let c = if front { col } else { dim(col, 0.28) };
                    painter.line_segment([s[0].0, s[1].0], egui::Stroke::new(if front { w } else { 1.4_f32 }, c));
                }
            }
        }

        // Arrows, the far ones first so nearer ones overlap them.
        let mut order: Vec<usize> = if self.mode.moves() { (0..3).collect() } else { Vec::new() };
        order.sort_by(|&a, &b| {
            let da = (self.origin + AXES[a] * self.unit - self.cam_pos).length();
            let db = (self.origin + AXES[b] * self.unit - self.cam_pos).length();
            db.total_cmp(&da)
        });
        for axis in order {
            let h = Handle::Axis(axis);
            if dragging && active != Some(h) && active != Some(Handle::Free) {
                continue;
            }
            let Some(tip) = self.tip(axis) else { continue };
            let len = tip.distance(self.center);
            if len < 6.0 {
                continue;
            }
            let col = if lit(h) { hover_color() } else { axis_color(axis) };
            let dir = (tip - self.center) / len;
            let side = egui::vec2(-dir.y, dir.x);
            let head = (len * 0.24).clamp(9.0, 16.0);
            let base = tip - dir * head;
            // Shaft starts outside the centre circle.
            let start = self.center + dir * (CENTER_PX + 2.0).min(len * 0.5);
            let outline = egui::Stroke::new(1.0_f32, outline_ink(160));
            painter.line_segment([start, base], egui::Stroke::new(if lit(h) { 4.5_f32 } else { 3.2 }, outline_ink(120)));
            painter.line_segment([start, base], egui::Stroke::new(if lit(h) { 3.2_f32 } else { 2.2 }, col));
            let half = head * 0.42;
            painter.add(egui::Shape::convex_polygon(
                vec![tip, base + side * half, base - side * half],
                col,
                outline,
            ));
            // Axis letter just past the tip.
            painter.text(
                tip + dir * 9.0,
                egui::Align2::CENTER_CENTER,
                ["X", "Y", "Z"][axis],
                crate::theme::font_compact(),
                col,
            );
        }

        if !self.mode.moves() {
            painter.circle_filled(self.center, 3.0, light_ink());
            painter.circle_stroke(self.center, 3.0, egui::Stroke::new(1.0_f32, outline_ink(160)));
            return;
        }
        let free_col = if lit(Handle::Free) { hover_color() } else { light_ink() };
        painter.circle_filled(self.center, CENTER_PX, crate::theme::with_alpha(light_ink(), if lit(Handle::Free) { 60 } else { 22 }));
        painter.circle_stroke(self.center, CENTER_PX, egui::Stroke::new(1.8_f32, free_col));
        painter.circle_filled(self.center, 2.4, free_col);
    }

    /// World-space translation for a pointer move from `prev` to `cur` on a move handle.
    pub(crate) fn drag_move(&self, handle: Handle, prev: egui::Pos2, cur: egui::Pos2) -> Vec3 {
        match handle {
            Handle::Axis(axis) => {
                let Some(tip) = self.tip(axis) else { return Vec3::ZERO };
                let s = Vec2::new(tip.x - self.center.x, tip.y - self.center.y);
                let len2 = s.length_squared();
                if len2 < 36.0 {
                    return Vec3::ZERO;
                }
                let d = Vec2::new(cur.x - prev.x, cur.y - prev.y);
                AXES[axis] * (d.dot(s) / len2 * self.unit)
            }
            Handle::Free => {
                // Pointer rays meet the plane through the origin facing the camera.
                let n = (self.cam_pos - self.origin).normalize_or_zero();
                let hit = |p: egui::Pos2| -> Option<Vec3> {
                    let (o, d) = self.screen_ray(p)?;
                    let den = d.dot(n);
                    (den.abs() > 1e-5).then(|| o + d * ((self.origin - o).dot(n) / den))
                };
                match (hit(prev), hit(cur)) {
                    (Some(a), Some(b)) => b - a,
                    _ => Vec3::ZERO,
                }
            }
            Handle::Ring(_) => Vec3::ZERO,
        }
    }

    /// Rotation (radians, right-handed about the world axis) for a pointer move on a ring.
    pub(crate) fn drag_rotate(&self, axis: usize, prev: egui::Pos2, cur: egui::Pos2) -> f32 {
        let a = Vec2::new(prev.x - self.center.x, prev.y - self.center.y);
        let b = Vec2::new(cur.x - self.center.x, cur.y - self.center.y);
        if a.length_squared() < 4.0 || b.length_squared() < 4.0 {
            return 0.0;
        }
        // Screen y points down, so a positive perp-dot is a clockwise turn on screen;
        // seen from the side the axis points to, right-handed turns are counter-clockwise.
        let cw = a.perp_dot(b).atan2(a.dot(b));
        let facing = AXES[axis].dot(self.cam_pos - self.origin) >= 0.0;
        if facing { -cw } else { cw }
    }
}

/// World axis 0 = X, 1 = Y, 2 = Z.
pub(crate) fn axis(i: usize) -> Vec3 {
    AXES[i]
}

/// Apply a world-axis rotation to XYZ Euler degrees (the studio's channel / prop convention).
pub(crate) fn rotate_euler_deg(rot_deg: [f32; 3], axis: usize, radians: f32) -> [f32; 3] {
    let q = Quat::from_euler(EulerRot::XYZ, rot_deg[0].to_radians(), rot_deg[1].to_radians(), rot_deg[2].to_radians());
    let q = (Quat::from_axis_angle(AXES[axis], radians) * q).normalize();
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

pub(crate) fn cursor_for(handle: Handle) -> egui::CursorIcon {
    match handle {
        Handle::Axis(_) | Handle::Free => egui::CursorIcon::Move,
        Handle::Ring(_) => egui::CursorIcon::Alias,
    }
}

fn seg_dist(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(eye: Vec3) -> (Mat4, egui::Rect) {
        let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
        let proj = Mat4::perspective_rh_gl(50f32.to_radians(), 16.0 / 9.0, 0.05, 1000.0);
        (proj * view, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0)))
    }

    #[test]
    fn arrows_are_screen_sized_and_dragging_follows_them() {
        let (vpm, rect) = camera(Vec3::new(0.0, 2.0, 8.0));
        let g = Gizmo::new(vpm, rect, Vec3::ZERO, Mode::MoveRotate).unwrap();
        let tip = g.tip(0).unwrap();
        assert!((tip.distance(g.center) - ARROW_PX).abs() < 3.0);
        // Dragging the X arrow by its own screen length moves one gizmo unit along +X.
        let d = g.drag_move(Handle::Axis(0), g.center, tip);
        assert!((d - Vec3::X * g.unit).length() < 1e-3 * g.unit.max(1.0));
        assert_eq!(g.hit(g.center + (tip - g.center) * 0.6), Some(Handle::Axis(0)));
        assert_eq!(g.hit(g.center), Some(Handle::Free));
    }

    #[test]
    fn ring_turn_direction_matches_right_hand_rule() {
        // Looking down -Y from above: +Y faces the camera, so a counter-clockwise turn
        // on screen is a positive rotation about +Y.
        let (vpm, rect) = camera(Vec3::new(0.0, 8.0, 0.01));
        let g = Gizmo::new(vpm, rect, Vec3::ZERO, Mode::MoveRotate).unwrap();
        let c = g.center;
        // Right of centre, then above centre: counter-clockwise on screen.
        let a = g.drag_rotate(1, c + egui::vec2(50.0, 0.0), c + egui::vec2(0.0, -50.0));
        assert!((a - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{a}");
        // And the world agrees: +X turned +90° about +Y goes to -Z, which from this
        // camera (up = -Z on screen) is straight up.
        let r = Quat::from_axis_angle(Vec3::Y, a) * Vec3::X;
        let s = g.to_screen(r).unwrap();
        assert!(s.y < c.y - 10.0 && (s.x - c.x).abs() < 3.0);
    }

    #[test]
    fn rotate_mode_offers_rings_only() {
        let (vpm, rect) = camera(Vec3::new(0.0, 2.0, 8.0));
        let g = Gizmo::new(vpm, rect, Vec3::ZERO, Mode::Rotate).unwrap();
        // No arrows: halfway along where the X arrow would be is empty (the centre itself may sit on a ring
        // seen edge-on, which is grabbable).
        assert_eq!(g.hit(g.center + (g.tip(0).unwrap() - g.center) * 0.5), None);
        // The front of the Y ring (towards the camera, off the other rings) is grabbable.
        let front = g.to_screen(Vec3::new(0.7071, 0.0, 0.7071) * g.unit * RING_PX / ARROW_PX).unwrap();
        assert_eq!(g.hit(front), Some(Handle::Ring(1)));
    }

    #[test]
    fn euler_rotation_round_trips_about_y() {
        let r = rotate_euler_deg([0.0, 10.0, 0.0], 1, 20f32.to_radians());
        assert!((r[1] - 30.0).abs() < 1e-3 && r[0].abs() < 1e-3 && r[2].abs() < 1e-3, "{r:?}");
    }
}
