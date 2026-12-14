//! Anatomical 13-pin facial rig calibration, `FacialPose` blending, Character-Space
//! bone basis conversion, and `.sofanim.json` `CustomAnimation` data structures.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BonePoseDelta {
    pub rot_deg: [f32; 3],
    pub pos_offset: [f32; 3],
}

/// Real FACS-inspired facial expression parameters.
/// Drives BOTH real Source 2 facial skeleton bones (Abrams/McGinnis 115-bone rigs,
/// Necro/Doorman/Drifter/Wraith eye+jaw rigs) AND anatomically calibrated GPU facial
/// deformation + rigid eyeball rotation + normal recomputation in `MESH_VS`.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FacialPose {
    #[serde(default)]
    pub smile: f32,
    #[serde(default)]
    pub mouth_open: f32,
    #[serde(default)]
    pub mouth_pucker: f32,
    #[serde(default)]
    pub brow_raise: f32,
    #[serde(default)]
    pub brow_angry: f32,
    #[serde(default)]
    pub brow_sad: f32,
    #[serde(default)]
    pub blink_l: f32,
    #[serde(default)]
    pub blink_r: f32,
    #[serde(default)]
    pub eye_wide: f32,
    #[serde(default)]
    pub squint: f32,
    #[serde(default)]
    pub cheek_puff: f32,
    #[serde(default)]
    pub sneer: f32,
    #[serde(default)]
    pub eye_gaze_x: f32,
    #[serde(default)]
    pub eye_gaze_y: f32,
    // Asymmetric & fine Face Editor channels (backwards-compatible via #[serde(default)])
    #[serde(default)]
    pub smile_l: f32,
    #[serde(default)]
    pub smile_r: f32,
    #[serde(default)]
    pub brow_l: f32,
    #[serde(default)]
    pub brow_r: f32,
    #[serde(default)]
    pub jaw_shift: f32,
    #[serde(default)]
    pub mouth_shift: f32,
    #[serde(default)]
    pub upper_lip_up: f32,
    #[serde(default)]
    pub lower_lip_dn: f32,
}

impl FacialPose {
    pub fn eff_smile_l(&self) -> f32 {
        (self.smile + self.smile_l).clamp(-1.25, 1.25)
    }

    pub fn eff_smile_r(&self) -> f32 {
        (self.smile + self.smile_r).clamp(-1.25, 1.25)
    }

    pub fn eff_brow_l(&self) -> f32 {
        (self.brow_raise + self.brow_l).clamp(-1.25, 1.25)
    }

    pub fn eff_brow_r(&self) -> f32 {
        (self.brow_raise + self.brow_r).clamp(-1.25, 1.25)
    }

    pub fn scaled(&self, k: f32) -> Self {
        let s = |v: f32, lo: f32, hi: f32| (v * k).clamp(lo, hi);
        Self {
            smile: s(self.smile, -1.25, 1.25),
            mouth_open: s(self.mouth_open, 0.0, 1.25),
            mouth_pucker: s(self.mouth_pucker, -1.25, 1.25),
            brow_raise: s(self.brow_raise, -1.25, 1.25),
            brow_angry: s(self.brow_angry, 0.0, 1.25),
            brow_sad: s(self.brow_sad, 0.0, 1.25),
            blink_l: s(self.blink_l, 0.0, 1.0),
            blink_r: s(self.blink_r, 0.0, 1.0),
            eye_wide: s(self.eye_wide, 0.0, 1.25),
            squint: s(self.squint, 0.0, 1.25),
            cheek_puff: s(self.cheek_puff, -1.25, 1.25),
            sneer: s(self.sneer, 0.0, 1.25),
            eye_gaze_x: s(self.eye_gaze_x, -1.0, 1.0),
            eye_gaze_y: s(self.eye_gaze_y, -1.0, 1.0),
            smile_l: s(self.smile_l, -1.25, 1.25),
            smile_r: s(self.smile_r, -1.25, 1.25),
            brow_l: s(self.brow_l, -1.25, 1.25),
            brow_r: s(self.brow_r, -1.25, 1.25),
            jaw_shift: s(self.jaw_shift, -1.0, 1.0),
            mouth_shift: s(self.mouth_shift, -1.0, 1.0),
            upper_lip_up: s(self.upper_lip_up, -1.0, 1.0),
            lower_lip_dn: s(self.lower_lip_dn, -1.0, 1.0),
        }
    }

    /// The same face with every mouth and jaw channel at rest.
    pub fn without_mouth(&self) -> Self {
        Self {
            smile: 0.0,
            smile_l: 0.0,
            smile_r: 0.0,
            mouth_open: 0.0,
            mouth_pucker: 0.0,
            mouth_shift: 0.0,
            jaw_shift: 0.0,
            upper_lip_up: 0.0,
            lower_lip_dn: 0.0,
            ..*self
        }
    }

    pub fn is_neutral(&self) -> bool {
        let vals = [
            self.smile,
            self.mouth_open,
            self.mouth_pucker,
            self.brow_raise,
            self.brow_angry,
            self.brow_sad,
            self.blink_l,
            self.blink_r,
            self.eye_wide,
            self.squint,
            self.cheek_puff,
            self.sneer,
            self.eye_gaze_x,
            self.eye_gaze_y,
            self.smile_l,
            self.smile_r,
            self.brow_l,
            self.brow_r,
            self.jaw_shift,
            self.mouth_shift,
            self.upper_lip_up,
            self.lower_lip_dn,
        ];
        vals.iter().all(|v| v.abs() < 1e-4)
    }

    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        let l = |x: f32, y: f32| x + (y - x) * t;
        Self {
            smile: l(a.smile, b.smile),
            mouth_open: l(a.mouth_open, b.mouth_open),
            mouth_pucker: l(a.mouth_pucker, b.mouth_pucker),
            brow_raise: l(a.brow_raise, b.brow_raise),
            brow_angry: l(a.brow_angry, b.brow_angry),
            brow_sad: l(a.brow_sad, b.brow_sad),
            blink_l: l(a.blink_l, b.blink_l),
            blink_r: l(a.blink_r, b.blink_r),
            eye_wide: l(a.eye_wide, b.eye_wide),
            squint: l(a.squint, b.squint),
            cheek_puff: l(a.cheek_puff, b.cheek_puff),
            sneer: l(a.sneer, b.sneer),
            eye_gaze_x: l(a.eye_gaze_x, b.eye_gaze_x),
            eye_gaze_y: l(a.eye_gaze_y, b.eye_gaze_y),
            smile_l: l(a.smile_l, b.smile_l),
            smile_r: l(a.smile_r, b.smile_r),
            brow_l: l(a.brow_l, b.brow_l),
            brow_r: l(a.brow_r, b.brow_r),
            jaw_shift: l(a.jaw_shift, b.jaw_shift),
            mouth_shift: l(a.mouth_shift, b.mouth_shift),
            upper_lip_up: l(a.upper_lip_up, b.upper_lip_up),
            lower_lip_dn: l(a.lower_lip_dn, b.lower_lip_dn),
        }
    }
}

/// Per-primitive facial deformation role so glasses, outer hair, scarves, and weapons
/// stay crisp and rigid while face skin, brow/lash strips, and eyeballs deform naturally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum FacePrimRole {
    None = 0,
    Skin = 1,
    Eyeball = 2,
    BrowsLashes = 3,
    /// Teeth / tongue / gums / inner mouth: only follows the jaw hinge.
    MouthInner = 4,
}

/// Optional fine-tuning offset applied on top of automatic 3D landmark detection
/// (lets users adapt exotic or non-humanoid models in seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceCalOffset {
    pub eye_dy: f32,
    pub brow_dy: f32,
    pub mouth_dy: f32,
    pub mouth_w_scale: f32,
}

impl Default for FaceCalOffset {
    fn default() -> Self {
        Self {
            eye_dy: 0.0,
            brow_dy: 0.0,
            mouth_dy: 0.0,
            mouth_w_scale: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacePinGroup {
    Brow,
    Eyelid,
    Gaze,
    Cheek,
    Mouth,
    Jaw,
}

/// One interactive 3D facial control handle projected onto the live viewport.
#[derive(Clone, Debug)]
pub struct ProjectedFacePin {
    pub id: &'static str,
    pub mirror_id: Option<&'static str>,
    pub group: FacePinGroup,
    pub norm_x: f32,
    pub norm_y: f32,
    pub rest_norm_x: f32,
    pub rest_norm_y: f32,
    pub depth: f32,
}

/// 2D screen-space basis of the posed character head so dragging any 3D face pin
/// feels completely intuitive at any camera orbit angle or head tilt.
#[derive(Clone, Copy, Debug)]
pub struct FaceScreenBasis {
    pub right_x: f32,
    pub right_y: f32,
    pub up_x: f32,
    pub up_y: f32,
    pub face_norm_scale: f32,
}

impl Default for FaceScreenBasis {
    fn default() -> Self {
        Self {
            right_x: 1.0,
            right_y: 0.0,
            up_x: 0.0,
            up_y: -1.0,
            face_norm_scale: 0.18,
        }
    }
}

/// Auto-calibrated 3D anatomical facial landmarks computed on GLB load relative to the `head` bone.
/// Measured directly from each hero's eye/head/brow geometry (works on Haze, Necro, Chessmaster,
/// Abrams, McGinnis, and any custom GLB).
#[derive(Clone, Copy, Debug)]
pub struct FaceCalibration {
    pub head_origin: Vec3,
    pub head_joint_idx: i32,
    pub face_scale: f32,
    pub front_z: f32,
    pub eye_l: Vec3,
    pub eye_r: Vec3,
    pub eye_radius: f32,
    pub brow_y: f32,
    pub nose_pos: Vec3,
    pub mouth_pos: Vec3,
    pub mouth_half_w: f32,
    pub chin_y: f32,
    pub has_eye_bones: bool,
    pub has_jaw_bone: bool,
    /// The shape keys already carry what the face bones do (Abrams, McGinnis).
    pub bone_keys: bool,
    pub has_full_face_bones: bool,
    pub has_eyeball_mesh: bool,
    /// Authored points of this head (see `face_marks`); else the pins use the estimate above.
    pub marks: Option<super::face_marks::FaceMarks>,
    pub has_mouth: bool,
    pub has_eyes: bool,
}

impl Default for FaceCalibration {
    fn default() -> Self {
        Self {
            head_origin: Vec3::new(0.0, 2.08, -0.01),
            head_joint_idx: -1,
            face_scale: 1.0,
            front_z: 0.075,
            eye_l: Vec3::new(0.043, 0.058, 0.140),
            eye_r: Vec3::new(-0.043, 0.058, 0.140),
            eye_radius: 0.020,
            brow_y: 0.080,
            nose_pos: Vec3::new(0.0, 0.011, 0.175),
            mouth_pos: Vec3::new(0.0, -0.030, 0.160),
            mouth_half_w: 0.034,
            chin_y: -0.082,
            has_eye_bones: false,
            has_jaw_bone: false,
            bone_keys: false,
            has_full_face_bones: false,
            has_eyeball_mesh: false,
            marks: None,
            has_mouth: true,
            has_eyes: true,
        }
    }
}

impl FaceCalibration {
    pub fn eye_x(&self) -> f32 {
        (self.eye_l.x.abs() + self.eye_r.x.abs()) * 0.5
    }

    pub fn eye_y(&self) -> f32 {
        (self.eye_l.y + self.eye_r.y) * 0.5
    }

    pub fn eye_z(&self) -> f32 {
        (self.eye_l.z + self.eye_r.z) * 0.5
    }

    /// Take the authored landmarks: they also drive the camera framing and the
    /// mouth of the jaw-less deform.
    pub fn set_marks(&mut self, m: super::face_marks::FaceMarks) {
        self.mouth_pos = Vec3::new(0.0, (m.lip_up.y + m.lip_lo.y) * 0.5, m.lip_up.z.max(m.lip_lo.z));
        self.mouth_half_w = m.corner.x;
        self.chin_y = m.jaw.y;
        self.brow_y = m.brow.y;
        self.marks = Some(m);
    }

    pub fn with_offset(mut self, off: FaceCalOffset) -> Self {
        self.eye_l.y += off.eye_dy;
        self.eye_r.y += off.eye_dy;
        self.brow_y += off.brow_dy;
        self.mouth_pos.y += off.mouth_dy;
        self.chin_y += off.mouth_dy * 0.6;
        let w_scale = off.mouth_w_scale.clamp(0.5, 1.8);
        if let Some(m) = self.marks.as_mut() {
            m.lid.y += off.eye_dy;
            m.lid_right.y += off.eye_dy;
            m.brow.y += off.brow_dy;
            m.brow_mid.y += off.brow_dy;
            m.corner.y += off.mouth_dy;
            m.corner.x *= w_scale;
            m.lip_up.y += off.mouth_dy;
            m.lip_lo.y += off.mouth_dy;
            m.jaw.y += off.mouth_dy * 0.6;
            self.mouth_half_w = m.corner.x;
        } else {
            self.mouth_half_w = (self.mouth_half_w * w_scale).clamp(0.018, 0.068);
        }
        self
    }
}

/// Convert intuitive character-space Euler angles (`[pitch_X, yaw_Y, roll_Z]` in degrees,
/// where +X = Left, +Y = Up, +Z = Forward) and character-space offset into a bone's exact
/// Source 2 local `BonePoseDelta` using its bind-pose rest rotations.
pub fn char_delta_to_bone_local(
    q_world: Quat,
    q_parent: Quat,
    char_rot_deg: [f32; 3],
    char_pos: [f32; 3],
) -> BonePoseDelta {
    let q_char = Quat::from_euler(
        EulerRot::XYZ,
        char_rot_deg[0].to_radians(),
        char_rot_deg[1].to_radians(),
        char_rot_deg[2].to_radians(),
    );
    let dq_local = (q_world.conjugate() * q_char * q_world).normalize();
    let (rx, ry, rz) = dq_local.to_euler(EulerRot::XYZ);
    let local_pos = q_parent.conjugate() * Vec3::from(char_pos);
    BonePoseDelta {
        rot_deg: [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()],
        pos_offset: local_pos.to_array(),
    }
}

/// Inverse of `char_delta_to_bone_local`: express a bone's local `BonePoseDelta`
/// as intuitive character-space `[pitch_X, yaw_Y, roll_Z]` degrees and `[left, up, forward]` meters.
pub fn bone_local_to_char_delta(
    q_world: Quat,
    q_parent: Quat,
    local: BonePoseDelta,
) -> ([f32; 3], [f32; 3]) {
    let dq_local = Quat::from_euler(
        EulerRot::XYZ,
        local.rot_deg[0].to_radians(),
        local.rot_deg[1].to_radians(),
        local.rot_deg[2].to_radians(),
    );
    let q_char = (q_world * dq_local * q_world.conjugate()).normalize();
    let (px, py, pz) = q_char.to_euler(EulerRot::XYZ);
    let world_pos = q_parent * Vec3::from(local.pos_offset);
    (
        [px.to_degrees(), py.to_degrees(), pz.to_degrees()],
        world_pos.to_array(),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AnimEasing {
    #[default]
    Smooth,
    Linear,
    Step,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CustomAnimCategory {
    #[default]
    Pose,
    Facial,
    FullBody,
}

/// Portable, shareable custom animation authored in the Animator workspace (`.sofanim.json`).
/// Stores bone deltas by bone name so animations work across Deadlock heroes.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CustomAnimation {
    #[serde(default = "default_sofanim_format")]
    pub format: String,
    #[serde(default = "default_sofanim_version")]
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: CustomAnimCategory,
    #[serde(default)]
    pub target_hero: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_sofanim_fps")]
    pub fps: u32,
    #[serde(default = "default_sofanim_frames")]
    pub total_frames: i32,
    #[serde(default = "default_sofanim_loop")]
    pub looping: bool,
    #[serde(default)]
    pub easing: AnimEasing,
    #[serde(default)]
    pub base_anim: Option<String>,
    #[serde(default)]
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    /// Real facial expression keyframes (1-based frame -> FacialPose).
    #[serde(default)]
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
}

pub(super) fn default_sofanim_format() -> String {
    "sourceopenfilm_anim".to_string()
}
pub(super) fn default_sofanim_version() -> u32 {
    1
}
pub(super) fn default_sofanim_fps() -> u32 {
    30
}
pub(super) fn default_sofanim_frames() -> i32 {
    60
}
pub(super) fn default_sofanim_loop() -> bool {
    true
}

impl CustomAnimation {
    pub fn clip_name(&self) -> String {
        let trimmed = self.name.trim();
        let label = if trimmed.is_empty() { "untitled" } else { trimmed };
        format!("custom/{}", label)
    }

    pub fn duration_secs(&self) -> f32 {
        let frames = (self.total_frames - 1).max(1) as f32;
        frames / self.fps.max(1) as f32
    }
}

/// Screen-space projected bone handle (normalized 0..1 inside the 3D viewport)
/// used for direct click-to-select bone picking in the Animator.
#[derive(Clone, Debug)]
pub struct ProjectedBone {
    pub name: String,
    pub norm_x: f32,
    pub norm_y: f32,
    pub depth: f32,
    /// Bone world rotation (x, y, z, w) — used for screen-space bone posing.
    pub world_rot: [f32; 4],
    /// Joint world position (the rotation gizmo's centre).
    pub world_pos: [f32; 3],
}

