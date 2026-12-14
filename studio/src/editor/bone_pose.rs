//! Direct bone posing in the Editor viewport (Shift + drag, or "Bones" mouse
//! mode) and anatomical joint limits ("lock" so a finger can never spin 180°).
//!
//! A screen drag becomes a world-space rotation around the camera's up / right
//! axes (trackball feel), converted into the bone-local delta the timeline stores.

use super::{EditorState, SelectedEditorKey};
use eframe::egui;
use crate::viewport3d::{eval_bone_delta, BonePoseDelta};
use glam::{EulerRot, Quat, Vec3};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseMode {
    /// Left drag orbits the camera (Shift + drag on a joint still poses bones).
    #[default]
    Camera,
    /// Left drag on the model poses the nearest joint.
    Bones,
}

/// What a left drag does in the Editor viewport. One exclusive choice built on
/// `move_model_mode` + `mouse_mode`, so "move" and "pose" are never on together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewportTool {
    /// Orbit the camera (click a model to select its channel).
    Camera,
    /// Move the selected model (transform gizmo).
    Move,
    /// Pose the nearest joint.
    Pose,
}

impl ViewportTool {
    pub const ALL: [ViewportTool; 3] = [ViewportTool::Camera, ViewportTool::Move, ViewportTool::Pose];

    /// Keyboard shortcut (no modifiers).
    pub fn key(self) -> egui::Key {
        match self {
            ViewportTool::Camera => egui::Key::V,
            ViewportTool::Move => egui::Key::G,
            ViewportTool::Pose => egui::Key::P,
        }
    }

    /// Shortcut as shown in tooltips.
    pub fn key_label(self) -> &'static str {
        match self {
            ViewportTool::Camera => "V",
            ViewportTool::Move => "G",
            ViewportTool::Pose => "P",
        }
    }
}

impl EditorState {
    pub fn viewport_tool(&self) -> ViewportTool {
        if self.mouse_mode == MouseMode::Bones {
            ViewportTool::Pose
        } else if self.move_model_mode {
            ViewportTool::Move
        } else {
            ViewportTool::Camera
        }
    }

    pub fn set_viewport_tool(&mut self, tool: ViewportTool) {
        self.move_model_mode = tool == ViewportTool::Move;
        self.mouse_mode = if tool == ViewportTool::Pose { MouseMode::Bones } else { MouseMode::Camera };
    }
}

/// V / G / P pick the viewport tool (no modifiers, no text focus).
pub fn handle_viewport_tool_shortcuts(ctx: &egui::Context, ed: &mut EditorState) {
    if ctx.wants_keyboard_input() {
        return;
    }
    let hit = ctx.input(|i| {
        if i.modifiers.any() {
            return None;
        }
        ViewportTool::ALL.into_iter().find(|t| i.key_pressed(t.key()))
    });
    if let Some(t) = hit {
        ed.set_viewport_tool(t);
    }
}

/// Maximum total rotation (degrees) away from the rest pose for a bone.
pub fn bone_limit_deg(name: &str) -> f32 {
    let n = name.to_ascii_lowercase();
    if n.contains("finger") || n.contains("thumb") || n.contains("index") || n.contains("pinky") || n.contains("ring_") || n.contains("middle_") {
        95.0
    } else if n.contains("eye") || n.contains("lid") {
        30.0
    } else if n.contains("jaw") {
        35.0
    } else if n.contains("neck") || n.contains("head") {
        70.0
    } else if n.contains("spine") || n.contains("chest") || n.contains("pelvis") || n.contains("hip") {
        50.0
    } else if n.contains("hand") || n.contains("wrist") {
        80.0
    } else if n.contains("ankle") || n.contains("foot") || n.contains("toe") || n.contains("ball") {
        55.0
    } else if n.contains("clavicle") || n.contains("shoulder") {
        40.0
    } else if n.contains("arm") || n.contains("elbow") {
        150.0
    } else if n.contains("leg") || n.contains("knee") || n.contains("thigh") || n.contains("calf") {
        125.0
    } else {
        120.0
    }
}

fn delta_quat(d: &BonePoseDelta) -> Quat {
    Quat::from_euler(
        EulerRot::XYZ,
        d.rot_deg[0].to_radians(),
        d.rot_deg[1].to_radians(),
        d.rot_deg[2].to_radians(),
    )
}

fn quat_to_deg(q: Quat) -> [f32; 3] {
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

/// Cap the total rotation angle of a delta quaternion (keeps its axis).
pub fn clamp_quat_angle(q: Quat, max_deg: f32) -> Quat {
    let q = if q.w < 0.0 { -q } else { q }.normalize();
    let (axis, angle) = q.to_axis_angle();
    let max = max_deg.to_radians();
    if angle <= max || !axis.is_finite() {
        q
    } else {
        Quat::from_axis_angle(axis.normalize(), max)
    }
}

/// Apply joint limits to a stored delta.
pub fn limit_delta(name: &str, d: BonePoseDelta) -> BonePoseDelta {
    let q = clamp_quat_angle(delta_quat(&d), bone_limit_deg(name));
    BonePoseDelta { rot_deg: quat_to_deg(q), pos_offset: d.pos_offset }
}

impl EditorState {
    /// Rotate `bone` by a screen drag (`dx`, `dy` pixels). `world_rot` is the
    /// bone's current world rotation, `cam_right` / `cam_up` the camera axes.
    pub fn pose_bone_from_drag(&mut self, bone: &str, world_rot: Quat, cam_right: Vec3, cam_up: Vec3, dx: f32, dy: f32) {
        let sens = 0.009;
        let q_world = Quat::from_axis_angle(cam_up.normalize_or_zero(), dx * sens)
            * Quat::from_axis_angle(cam_right.normalize_or_zero(), dy * sens);
        self.rotate_bone_world(bone, world_rot, q_world);
    }

    /// Turn a bone by a world-space rotation (the gizmo's rings, screen drags), keyed at the current frame and
    /// held to the bone's limits when those are on.
    pub fn rotate_bone_world(&mut self, bone: &str, world_rot: Quat, q_world: Quat) {
        let frame = self.current_frame.round() as i32;
        let old = self
            .bone_keyframes
            .get(bone)
            .map(|tr| eval_bone_delta(tr, self.current_frame))
            .unwrap_or_default();
        let rw = world_rot.normalize();
        // Conjugate the world rotation into the bone's local frame.
        let dq = rw.inverse() * q_world * rw;
        let mut q_new = (delta_quat(&old) * dq).normalize();
        if self.bone_limits {
            q_new = clamp_quat_angle(q_new, bone_limit_deg(bone));
        }
        let new = BonePoseDelta { rot_deg: quat_to_deg(q_new), pos_offset: old.pos_offset };
        self.bone_keyframes.entry(bone.to_string()).or_default().insert(frame, new);
        self.selected_bone = Some(bone.to_string());
        self.selected_key = Some(SelectedEditorKey::Bone(frame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finger_cannot_spin_half_a_turn() {
        let d = BonePoseDelta { rot_deg: [170.0, 0.0, 0.0], pos_offset: [0.0; 3] };
        let l = limit_delta("finger_index_1_L", d);
        let (_, angle) = delta_quat(&l).to_axis_angle();
        assert!((angle.to_degrees() - 95.0).abs() < 0.5, "{}", angle.to_degrees());
        // Small rotations are untouched.
        let small = BonePoseDelta { rot_deg: [20.0, 5.0, 0.0], pos_offset: [0.0; 3] };
        let s = limit_delta("finger_index_1_L", small);
        assert!((s.rot_deg[0] - 20.0).abs() < 1e-3 && (s.rot_deg[1] - 5.0).abs() < 1e-3);
    }

    #[test]
    fn viewport_tools_are_exclusive() {
        let mut ed = EditorState::default();
        assert_eq!(ed.viewport_tool(), ViewportTool::Camera);
        ed.set_viewport_tool(ViewportTool::Move);
        assert!(ed.move_model_mode && ed.mouse_mode == MouseMode::Camera);
        ed.set_viewport_tool(ViewportTool::Pose);
        assert!(!ed.move_model_mode && ed.mouse_mode == MouseMode::Bones);
        assert_eq!(ed.viewport_tool(), ViewportTool::Pose);
        ed.set_viewport_tool(ViewportTool::Camera);
        assert!(!ed.move_model_mode && ed.mouse_mode == MouseMode::Camera);
    }

    #[test]
    fn categories_get_sensible_limits() {
        assert!(bone_limit_deg("finger_thumb_0_R") < bone_limit_deg("arm_lower_R"));
        assert!(bone_limit_deg("neck_0") < bone_limit_deg("leg_upper_L"));
        assert!(bone_limit_deg("spine_1") <= 50.0);
    }

    #[test]
    fn drag_rotates_around_camera_axis_and_respects_lock() {
        let mut ed = EditorState::default();
        ed.bone_limits = true;
        // Bone aligned with world; horizontal drag spins around camera up (world Y).
        for _ in 0..200 {
            ed.pose_bone_from_drag("finger_index_1_L", Quat::IDENTITY, Vec3::X, Vec3::Y, 10.0, 0.0);
        }
        let d = eval_bone_delta(&ed.bone_keyframes["finger_index_1_L"], 1.0);
        let (axis, angle) = delta_quat(&d).to_axis_angle();
        assert!(angle.to_degrees() <= 95.5, "locked: {}", angle.to_degrees());
        assert!(axis.y.abs() > 0.99, "rotation is around the camera up axis: {axis:?}");
        ed.bone_limits = false;
        ed.pose_bone_from_drag("finger_index_1_L", Quat::IDENTITY, Vec3::X, Vec3::Y, 1000.0, 0.0);
        let d = eval_bone_delta(&ed.bone_keyframes["finger_index_1_L"], 1.0);
        let (_, angle) = delta_quat(&d).to_axis_angle();
        assert!(angle.to_degrees() > 95.5, "unlocked bones may exceed the limit");
    }
}
