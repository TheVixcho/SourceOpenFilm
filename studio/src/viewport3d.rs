use eframe::glow::{self, HasContext};
use glam::{EulerRot, Mat4, Quat, Vec3};
use gltf::animation::util::ReadOutputs;
use gltf::Gltf;
use image::imageops::FilterType;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_SCENE_LIGHTS: usize = 16;
pub const MAX_SHADER_LIGHTS: usize = 40;

/// Canonical Y-up glTF coordinate of the main `dl_hideout` Lobby floor center
/// right in front of the Fortune Teller table (`[-154.64, -8.89, 284.30]`) and
/// `player_spawn_ent` (`[-156.06, -8.89, 294.59]`).
pub const HIDEOUT_LOBBY_LOCAL: [f32; 3] = [-155.5, -8.89, 289.5];

/// Frames the orbit camera cleanly inside the `dl_hideout` Lobby facing the
/// Fortune Teller crystal-ball table and main hall (assuming Lobby sits at `[0, 0, 0]`).
pub fn frame_camera_on_lobby_origin(vp: &mut ViewportSettings) {
    vp.pan_x = 0.0;
    vp.pan_y = 0.4;
    vp.pan_z = -2.2;
    vp.yaw = 0.25;
    vp.pitch = 0.16;
    vp.distance = 9.5;
}

/// Computes the world-space Lobby target when `dl_hideout` is placed with a model matrix.
fn frame_camera_on_hideout_matrix(vp: &mut ViewportSettings, model_mat: Mat4, use_editor_channels: bool) {
    let lobby_target = model_mat.transform_point3(Vec3::from(HIDEOUT_LOBBY_LOCAL))
        + Vec3::new(0.0, 1.4, -2.2);
    let base_center = if use_editor_channels {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::ZERO
    };
    let pan = lobby_target - base_center;
    vp.pan_x = pan.x;
    vp.pan_y = pan.y;
    vp.pan_z = pan.z;
    vp.yaw = 0.25;
    vp.pitch = 0.16;
    vp.distance = 9.5;
}
/// Returns `true` when `path` points to a `dl_hideout` map GLB/GLTF.
pub fn is_hideout_map(path: &Path) -> bool {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    fname.contains("dl_hideout") || parent == "dl_hideout"
}

/// Computes the `env_pos` translation (world Y-up) that places `dl_hideout`'s
/// Lobby floor directly at world `[0, 0, 0]` for a given scale & Y-rotation.
pub fn hideout_lobby_env_origin(scale: f32, rot_y_deg: f32) -> [f32; 3] {
    let s = scale.max(0.005);
    let q = Quat::from_rotation_y(rot_y_deg.to_radians());
    let shifted = q * (Vec3::from(HIDEOUT_LOBBY_LOCAL) * s);
    (-shifted).to_array()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum RenderMode {
    Unlit,
    Shaded,
    Clay,
    RaytracedLook,
    Deadlock,
}

/// Global stylized rendering controls for the authentic Valve / Deadlock NPR look
/// (Half-Lambert² + soft cel ramp + cool/warm shadow tint + directional Fresnel rim
/// + clean broad specular + selective dark-albedo contour + subtle AgX bloom).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeadlockStyle {
    /// Cool desaturated shadow color (RGB 0..1).
    pub shadow_tint: [f32; 3],
    /// Smoothstep transition width between cool shadow and warm key light (0.05..0.90).
    pub ramp_softness: f32,
    /// Directional Fresnel rim light strength (0.0..2.0).
    pub rim_intensity: f32,
    /// Stylized specular smoothstep cutoff (0.05..0.95).
    pub spec_cutoff: f32,
    /// Subtle dark-albedo selective silhouette contour strength (0.0..1.0).
    pub outline_strength: f32,
    /// Subtle soft bloom strength for emissives and highlights (0.0..0.8).
    pub bloom_strength: f32,
}

impl Default for DeadlockStyle {
    fn default() -> Self {
        Self {
            shadow_tint: [0.28, 0.31, 0.44],
            ramp_softness: 0.40,
            rim_intensity: 0.78,
            spec_cutoff: 0.45,
            outline_strength: 0.30,
            bloom_strength: 0.22,
        }
    }
}

impl DeadlockStyle {
    pub fn preset(id: &str) -> Self {
        match id {
            "hideout_warm" => Self {
                shadow_tint: [0.30, 0.24, 0.34],
                ramp_softness: 0.46,
                rim_intensity: 0.90,
                spec_cutoff: 0.42,
                outline_strength: 0.25,
                bloom_strength: 0.28,
            },
            "noir_comic" => Self {
                shadow_tint: [0.16, 0.20, 0.34],
                ramp_softness: 0.22,
                rim_intensity: 1.15,
                spec_cutoff: 0.55,
                outline_strength: 0.62,
                bloom_strength: 0.26,
            },
            _ => Self::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum BackgroundKind {
    None,
    Image,
    Env3D,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum LightKind {
    Sun,
    Point,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SceneLight {
    pub name: String,
    pub kind: LightKind,
    pub enabled: bool,
    pub color: [f32; 3],
    pub intensity: f32,
    pub pos: [f32; 3],
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub range: f32,
}

impl SceneLight {
    pub fn default_sun() -> Self {
        Self {
            name: "Sun Key".to_string(),
            kind: LightKind::Sun,
            enabled: true,
            color: [1.0, 0.95, 0.88],
            intensity: 1.3,
            pos: [0.0, 5.0, 0.0],
            azimuth_deg: 35.0,
            elevation_deg: 48.0,
            range: 20.0,
        }
    }

    pub fn default_point(idx: usize) -> Self {
        Self {
            name: format!("Point Light {}", idx),
            kind: LightKind::Point,
            enabled: true,
            color: [0.55, 0.78, 1.0],
            intensity: 2.5,
            pos: [-1.8, 2.0, 1.6],
            azimuth_deg: 0.0,
            elevation_deg: 45.0,
            range: 8.0,
        }
    }

    pub fn sun_direction(&self) -> Vec3 {
        let az = self.azimuth_deg.to_radians();
        let el = self.elevation_deg.to_radians();
        Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos()).normalize()
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ParticleEmitter {
    pub name: String,
    pub vpk_path: Option<String>,
    pub sprite_png: Option<String>,
    pub enabled: bool,
    pub pos: [f32; 3],
    pub color: [f32; 3],
    pub scale: f32,
    pub count: u32,
    pub speed: f32,
    pub gravity: f32,
    pub lifetime: f32,
    pub spread: f32,
    pub additive: bool,
    pub start_frame: i32,
    pub end_frame: i32,
}

impl ParticleEmitter {
    pub fn preset(kind: &str, start_frame: i32, end_frame: i32) -> Self {
        match kind {
            "sparks" => Self {
                name: "Sparks Burst".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 1.2, 0.0],
                color: [1.0, 0.65, 0.22],
                scale: 0.14,
                count: 40,
                speed: 2.4,
                gravity: -2.2,
                lifetime: 1.1,
                spread: 1.0,
                additive: true,
                start_frame,
                end_frame,
            },
            "smoke" => Self {
                name: "Smoke Plume".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 0.3, 0.0],
                color: [0.72, 0.76, 0.82],
                scale: 0.42,
                count: 32,
                speed: 0.9,
                gravity: 0.75,
                lifetime: 2.2,
                spread: 0.55,
                additive: false,
                start_frame,
                end_frame,
            },
            "embers" => Self {
                name: "Fire Embers".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 0.4, 0.0],
                color: [1.0, 0.36, 0.12],
                scale: 0.12,
                count: 48,
                speed: 1.2,
                gravity: 1.1,
                lifetime: 1.9,
                spread: 0.7,
                additive: true,
                start_frame,
                end_frame,
            },
            _ => Self {
                name: "Mystic Aura".to_string(),
                vpk_path: None,
                sprite_png: None,
                enabled: true,
                pos: [0.0, 1.0, 0.0],
                color: [0.35, 0.82, 1.0],
                scale: 0.18,
                count: 36,
                speed: 0.8,
                gravity: 0.35,
                lifetime: 1.8,
                spread: 0.85,
                additive: true,
                start_frame,
                end_frame,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct VideoPostFx {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub bloom: f32,
    pub vignette: f32,
    pub grain: f32,
    pub chromatic_aberration: f32,
    pub letterbox: f32,
    pub fade_in_frames: i32,
    pub fade_out_frames: i32,
}

impl Default for VideoPostFx {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            temperature: 0.0,
            bloom: 0.0,
            vignette: 0.0,
            grain: 0.0,
            chromatic_aberration: 0.0,
            letterbox: 0.0,
            fade_in_frames: 0,
            fade_out_frames: 0,
        }
    }
}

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

enum PaintCmd {
    Stroke(PaintRequest),
    EndStroke,
}

struct PaintLayer {
    rgba: image::RgbaImage,
    /// Untouched original texture (resized to match `rgba` if upscaled) for Eraser.
    original_rgba: image::RgbaImage,
    gl_tex: Option<glow::NativeTexture>,
    dirty_rect: Option<(u32, u32, u32, u32)>,
    full_upload: bool,
    modified: bool,
    /// Active drag stroke accumulator (prevents uneven alpha stacking & powers Undo).
    stroke_orig: HashMap<(u32, u32), [u8; 4]>,
    stroke_mask: HashMap<(u32, u32), f32>,
}

struct PaintUndoEntry {
    changes: HashMap<String, Vec<(u32, u32, [u8; 4])>>,
}

struct PaintSession {
    /// `None` = auto-paint whichever albedo texture the brush hits; `Some(name)` = lock to that texture.
    locked_tex: Option<String>,
    /// `tex_name -> (active_path, original_path)`.
    sources: HashMap<String, (PathBuf, PathBuf)>,
    layers: HashMap<String, PaintLayer>,
    pending: Vec<PaintCmd>,
    undo_stack: Vec<PaintUndoEntry>,
    stroke_open: bool,
}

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
    pub has_full_face_bones: bool,
    pub has_eyeball_mesh: bool,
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
            has_full_face_bones: false,
            has_eyeball_mesh: false,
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

    pub fn with_offset(mut self, off: FaceCalOffset) -> Self {
        self.eye_l.y += off.eye_dy;
        self.eye_r.y += off.eye_dy;
        self.brow_y += off.brow_dy;
        self.mouth_pos.y += off.mouth_dy;
        self.chin_y += off.mouth_dy * 0.6;
        self.mouth_half_w = (self.mouth_half_w * off.mouth_w_scale.clamp(0.5, 1.8)).clamp(0.018, 0.068);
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

fn default_sofanim_format() -> String {
    "sourceopenfilm_anim".to_string()
}
fn default_sofanim_version() -> u32 {
    1
}
fn default_sofanim_fps() -> u32 {
    30
}
fn default_sofanim_frames() -> i32 {
    60
}
fn default_sofanim_loop() -> bool {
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
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    joints: [f32; 4],
    weights: [f32; 4],
}

/// Compact 48-byte vertex layout for static/unskinned meshes with full `COLOR_0` support.
#[derive(Clone, Copy)]
#[repr(C)]
struct StaticVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

enum CpuVerts {
    Skinned(Vec<Vertex>),
    Static(Vec<StaticVertex>),
}

#[derive(Clone, Copy)]
#[repr(C)]
struct ParticleVertex {
    pos: [f32; 3],
    color: [f32; 4],
    size: f32,
}

#[derive(Clone)]
enum ChannelData {
    Translation(Vec<Vec3>),
    Rotation(Vec<Quat>),
    Scale(Vec<Vec3>),
}

#[derive(Clone)]
struct AnimChannel {
    node: usize,
    timestamps: Vec<f32>,
    interpolation: gltf::animation::Interpolation,
    data: ChannelData,
}

struct LazyAnimSource {
    doc: Gltf,
    /// Only populated for external `.gltf` URI buffers; `None` for `.glb` binary chunks
    /// so we borrow `doc.blob` with zero copy.
    uri_buffers: Vec<Option<Vec<u8>>>,
}

impl LazyAnimSource {
    fn buffer_slice(&self, idx: usize) -> Option<&[u8]> {
        if let Some(Some(ref v)) = self.uri_buffers.get(idx) {
            return Some(v.as_slice());
        }
        self.doc.blob.as_deref()
    }
}

#[derive(Clone)]
pub struct LoadedAnim {
    pub name: String,
    pub duration: f32,
    gltf_anim_idx: Option<usize>,
    channels: Option<Vec<AnimChannel>>,
    /// Optional facial expression track for custom `.sofanim.json` clips: `(keyframes, easing, fps)`.
    facial_track: Option<(BTreeMap<i32, FacialPose>, AnimEasing, f32)>,
}

struct CpuTexture {
    img_idx: usize,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

struct CpuPrimitive {
    vertices: CpuVerts,
    indices: Vec<u32>,
    node_idx: usize,
    is_baked_world: bool,
    skin_idx: Option<usize>,
    img_idx: Option<usize>,
    orm_img_idx: Option<usize>,
    emissive_img_idx: Option<usize>,
    tex_name: Option<String>,
    part_id: String,
    node_name: String,
    mat_name: String,
    base_color: [f32; 4],
    emissive_factor: [f32; 3],
    roughness_factor: f32,
    metallic_factor: f32,
    alpha_mode: i32,
    alpha_cutoff: f32,
    face_role: FacePrimRole,
    default_hidden: bool,
}

struct CpuScene {
    textures: Vec<CpuTexture>,
    primitives: Vec<CpuPrimitive>,
    nodes: Vec<NodeData>,
    node_by_name: HashMap<String, usize>,
    topo_order: Vec<usize>,
    skins: Vec<SkinData>,
    animations: Vec<LoadedAnim>,
    anim_by_name: HashMap<String, usize>,
    anim_source: Option<LazyAnimSource>,
    bounds_min: Vec3,
    bounds_max: Vec3,
    bounds_center: Vec3,
    bounds_radius: f32,
    static_world_mats: Vec<Mat4>,
    rest_world_rot: Vec<Quat>,
    rest_parent_rot: Vec<Quat>,
    face_cal: FaceCalibration,
    map_lights: Vec<SceneLight>,
    map_particles: Vec<ParticleEmitter>,
}

#[derive(Clone)]
struct NodeData {
    name: String,
    parent: Option<usize>,
    base_t: Vec3,
    base_r: Quat,
    base_s: Vec3,
}

#[derive(Clone)]
struct SkinData {
    joints: Vec<usize>,
    inv_bind: Vec<Mat4>,
}

/// One individually hideable sub-part (mesh primitive) of a loaded model.
#[derive(Clone, Debug)]
pub struct ScenePart {
    /// Stable unique identifier (`"<node_name>::<mat_name>"`).
    pub id: String,
    pub mat_name: String,
}

/// Mesh node group containing one or more sub-parts (primitives).
#[derive(Clone, Debug)]
pub struct ScenePartGroup {
    pub node_name: String,
    pub parts: Vec<ScenePart>,
}

struct GpuPrimitive {
    vao: glow::NativeVertexArray,
    vbo: glow::NativeBuffer,
    ebo: glow::NativeBuffer,
    index_count: i32,
    node_idx: usize,
    is_baked_world: bool,
    skin_idx: Option<usize>,
    tex: Option<glow::NativeTexture>,
    orm_tex: Option<glow::NativeTexture>,
    emissive_tex: Option<glow::NativeTexture>,
    tex_name: Option<String>,
    part_id: String,
    node_name: String,
    mat_name: String,
    base_color: [f32; 4],
    emissive_factor: [f32; 3],
    roughness_factor: f32,
    metallic_factor: f32,
    alpha_mode: i32,
    alpha_cutoff: f32,
    face_role: FacePrimRole,
    default_hidden: bool,
}

struct GpuScene {
    primitives: Vec<GpuPrimitive>,
    textures: Vec<glow::NativeTexture>,
    nodes: Vec<NodeData>,
    node_by_name: HashMap<String, usize>,
    topo_order: Vec<usize>,
    skins: Vec<SkinData>,
    animations: Vec<LoadedAnim>,
    anim_by_name: HashMap<String, usize>,
    anim_source: Option<LazyAnimSource>,
    bounds_min: Vec3,
    bounds_max: Vec3,
    bounds_center: Vec3,
    bounds_radius: f32,
    static_world_mats: Vec<Mat4>,
    rest_world_rot: Vec<Quat>,
    rest_parent_rot: Vec<Quat>,
    face_cal: FaceCalibration,
    map_lights: Vec<SceneLight>,
    map_particles: Vec<ParticleEmitter>,
}

impl GpuScene {
    /// Decode one animation's keyframe channels on first use (lazy loading avoids
    /// allocating hundreds of thousands of channels for unused animations on load).
    fn ensure_anim_loaded(&mut self, anim_idx: usize) {
        let Some(anim_entry) = self.animations.get(anim_idx) else {
            return;
        };
        if anim_entry.channels.is_some() {
            return;
        }
        let Some(gltf_idx) = anim_entry.gltf_anim_idx else {
            return;
        };
        let Some(ref src) = self.anim_source else {
            return;
        };
        let Some(anim) = src.doc.animations().nth(gltf_idx) else {
            return;
        };
        let mut channels = Vec::new();
        let mut duration = anim_entry.duration;
        for ch in anim.channels() {
            let reader = ch.reader(|b| src.buffer_slice(b.index()));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let timestamps: Vec<f32> = inputs.collect();
            if let Some(&last_t) = timestamps.last() {
                duration = duration.max(last_t);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let data = match outputs {
                ReadOutputs::Translations(it) => {
                    ChannelData::Translation(it.map(Vec3::from).collect())
                }
                ReadOutputs::Rotations(it) => {
                    ChannelData::Rotation(it.into_f32().map(safe_quat).collect())
                }
                ReadOutputs::Scales(it) => ChannelData::Scale(it.map(Vec3::from).collect()),
                ReadOutputs::MorphTargetWeights(_) => continue,
            };
            channels.push(AnimChannel {
                node: ch.target().node().index(),
                timestamps,
                interpolation: ch.sampler().interpolation(),
                data,
            });
        }
        if let Some(entry) = self.animations.get_mut(anim_idx) {
            entry.duration = duration;
            entry.channels = Some(channels);
        }
    }
}

pub struct ViewportSettings {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub pan_z: f32,
    pub fov_deg: f32,
    pub auto_rotate: bool,
    pub playing: bool,
    pub speed: f32,
    pub current_time: f32,
    pub show_grid: bool,
    pub show_skeleton: bool,
    pub render_mode: RenderMode,
    pub active_anim_name: Option<String>,
    pub loaded_glb: Option<PathBuf>,
    /// Path currently being decoded on a background thread, if any.
    pub loading_glb: Option<PathBuf>,
    pub anim_duration: f32,
    pub load_error: Option<String>,
    pub selected_bone: Option<String>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    pub bone_easing: AnimEasing,
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub use_facial_overrides: bool,
    pub editor_fps: f32,
    pub editor_frame: f32,
    pub editor_total_frames: i32,
    pub use_bone_overrides: bool,
    // Character root placement
    pub char_pos: [f32; 3],
    pub char_rot_deg: [f32; 3],
    pub char_scale: f32,
    // Background / Environment
    pub bg_kind: BackgroundKind,
    pub bg_path: Option<PathBuf>,
    pub loading_env: Option<PathBuf>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    // Custom Lights
    pub use_custom_lights: bool,
    pub use_map_lights: bool,
    pub lights: Vec<SceneLight>,
    pub ambient_strength: f32,
    pub show_light_gizmos: bool,
    // Particles & Video Post-FX
    pub particles: Vec<ParticleEmitter>,
    pub post_fx: VideoPostFx,
    pub use_post_fx: bool,
    /// Hidden sub-parts (`part_id`s) of the primary model.
    pub hidden_parts: BTreeSet<String>,
    /// When false (default), overlapping alternate bodygroups (`*_hero_picker`, `*_ui_grim`)
    /// are automatically hidden so faces render cleanly without Z-fighting.
    pub show_alt_bodygroups: bool,
    /// Optional per-character Face Editor landmark calibration offset.
    pub face_cal_offset: FaceCalOffset,
    /// Stylized Valve / Deadlock visual shader settings (`RenderMode::Deadlock`).
    pub deadlock_style: DeadlockStyle,
    /// When true (Editor + Editor Export), renders the persistent multi-channel GPU
    /// pool (`editor_channels`) keyed by stable channel ID instead of single `scene`.
    /// Switching active channels NEVER reloads GPU buffers or resets the camera.
    pub use_editor_channels: bool,
    /// Stable `ModelChannel.id` currently selected in the Editor.
    pub active_channel_id: Option<u64>,
    /// Per-frame render states for every channel in the Editor.
    pub editor_channels: Vec<ChannelRenderState>,
}

/// Per-frame render state for one persistent model channel in the Editor.
#[derive(Clone, Debug)]
pub struct ChannelRenderState {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub pos: [f32; 3],
    pub rot_deg: [f32; 3],
    pub scale: f32,
    pub anim_name: Option<String>,
    pub current_time: f32,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub hidden_parts: BTreeSet<String>,
    pub selected_bone: Option<String>,
}

/// Screen-space bounding box & pivot projected for a visible Editor channel,
/// used for instant click-to-select and direct drag-to-move in the 3D viewport.
#[derive(Clone, Debug)]
pub struct ProjectedChannelGizmo {
    pub id: u64,
    pub name: String,
    pub is_large_env: bool,
    pub center_x: f32,
    pub center_y: f32,
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub depth: f32,
}

struct EditorChannelGpu {
    path: PathBuf,
    load_gen: u64,
    loading: bool,
    scene: Option<GpuScene>,
}

impl Default for ViewportSettings {
    fn default() -> Self {
        Self {
            yaw: 0.45,
            pitch: 0.18,
            distance: 3.2,
            pan_x: 0.0,
            pan_y: 0.0,
            pan_z: 0.0,
            fov_deg: 42.0,
            auto_rotate: false,
            playing: true,
            speed: 1.0,
            current_time: 0.0,
            show_grid: true,
            show_skeleton: false,
            render_mode: RenderMode::Deadlock,
            active_anim_name: None,
            loaded_glb: None,
            loading_glb: None,
            anim_duration: 1.0,
            load_error: None,
            selected_bone: None,
            bone_keyframes: HashMap::new(),
            bone_easing: AnimEasing::Linear,
            facial_keyframes: BTreeMap::new(),
            use_facial_overrides: false,
            editor_fps: 30.0,
            editor_frame: 1.0,
            editor_total_frames: 240,
            use_bone_overrides: false,
            char_pos: [0.0, 0.0, 0.0],
            char_rot_deg: [0.0, 0.0, 0.0],
            char_scale: 1.0,
            bg_kind: BackgroundKind::None,
            bg_path: None,
            loading_env: None,
            env_pos: [0.0, 0.0, 0.0],
            env_rot_y: 0.0,
            env_scale: 1.0,
            use_custom_lights: false,
            use_map_lights: true,
            lights: vec![SceneLight::default_sun(), SceneLight::default_point(1)],
            ambient_strength: 0.25,
            show_light_gizmos: true,
            particles: Vec::new(),
            post_fx: VideoPostFx::default(),
            use_post_fx: false,
            hidden_parts: BTreeSet::new(),
            show_alt_bodygroups: false,
            face_cal_offset: FaceCalOffset::default(),
            deadlock_style: DeadlockStyle::default(),
            use_editor_channels: false,
            active_channel_id: None,
            editor_channels: Vec::new(),
        }
    }
}

pub struct ViewportRenderer {
    program: glow::NativeProgram,
    pick_program: glow::NativeProgram,
    line_program: glow::NativeProgram,
    particle_program: glow::NativeProgram,
    quad_program: glow::NativeProgram,
    bg_quad_program: glow::NativeProgram,
    quad_vao: glow::NativeVertexArray,
    grid_vao: glow::NativeVertexArray,
    grid_vertex_count: i32,
    shadow_vao: glow::NativeVertexArray,
    shadow_vertex_count: i32,
    skel_vao: glow::NativeVertexArray,
    skel_vbo: glow::NativeBuffer,
    part_vao: glow::NativeVertexArray,
    part_vbo: glow::NativeBuffer,
    joint_tex: glow::NativeTexture,
    white_tex: glow::NativeTexture,
    default_orm_tex: glow::NativeTexture,
    black_tex: glow::NativeTexture,
    particle_tex_cache: HashMap<String, glow::NativeTexture>,
    tex_overrides: HashMap<String, PathBuf>,
    override_gl_cache: HashMap<String, (PathBuf, Option<std::time::SystemTime>, u64, glow::NativeTexture)>,
    stale_gl_textures: Vec<glow::NativeTexture>,
    paint_session: Option<PaintSession>,
    fbo: Option<glow::NativeFramebuffer>,
    fbo_color: Option<glow::NativeTexture>,
    fbo_depth: Option<glow::NativeRenderbuffer>,
    fbo_size: (i32, i32),
    /// Offscreen RGBA32F FBO storing `(u, v, prim_id + 1, 1.0)` for GPU 3D paint picking.
    pick_fbo: Option<glow::NativeFramebuffer>,
    pick_tex: Option<glow::NativeTexture>,
    pick_depth: Option<glow::NativeRenderbuffer>,
    pick_size: (i32, i32),
    /// Offscreen FBO used to capture frames for Export (image/video).
    capture_fbo: Option<glow::NativeFramebuffer>,
    capture_tex: Option<glow::NativeTexture>,
    capture_size: (i32, i32),
    /// Pending capture-to-file requests, drained on the GL thread in `paint`.
    capture_queue: std::collections::VecDeque<CaptureRequest>,
    /// Number of capture requests completed so far (polled by the app).
    capture_done: u64,
    scene: Option<GpuScene>,
    /// Persistent multi-channel GPU scenes keyed by stable `ModelChannel.id`.
    /// Switching channels never frees or reloads GPU buffers.
    editor_channel_scenes: HashMap<u64, EditorChannelGpu>,
    /// Latest desired `(channel_id, Option<glb_path>)` list synced from Editor.
    desired_channel_specs: Vec<(u64, Option<PathBuf>)>,
    channel_specs_dirty: bool,
    channel_load_gen: u64,
    async_channel_results: Arc<Mutex<Vec<(u64, u64, PathBuf, Result<CpuScene, String>)>>>,
    editor_camera_initialized: bool,
    env_scene: Option<GpuScene>,
    bg_image_tex: Option<glow::NativeTexture>,
    load_gen: u64,
    async_load_result: Arc<Mutex<Option<(u64, PathBuf, Result<CpuScene, String>)>>>,
    bg_load_gen: u64,
    async_bg_result: Arc<Mutex<Option<(u64, PathBuf, Result<CpuScene, String>)>>>,
    /// Request to unload the primary scene (empty active channel).
    pending_clear: bool,
    pending_merge_anims: Option<PathBuf>,
    pending_bg: Option<(BackgroundKind, Option<PathBuf>)>,
    /// Saved custom animations from `assets/animations/*.sofanim.json` injected into scenes.
    custom_anims: Vec<CustomAnimation>,
    /// Projected screen-space joint positions from the most recent rendered frame.
    last_projected_bones: Vec<ProjectedBone>,
    /// Projected 3D facial control handles for the interactive Face Editor overlay.
    last_projected_face_pins: Vec<ProjectedFacePin>,
    /// Screen-space head basis for camera-aware Face Editor pin dragging.
    last_face_screen_basis: FaceScreenBasis,
    /// Projected 2D bounding boxes / pivots for every visible Editor channel.
    last_projected_channels: Vec<ProjectedChannelGizmo>,
    /// World-space bone positions (in character-local coordinates relative to bounds_center).
    last_bone_local_offsets: HashMap<String, Vec3>,
    pub settings: Arc<Mutex<ViewportSettings>>,
}

impl ViewportRenderer {
    pub fn new(gl: &glow::Context, settings: Arc<Mutex<ViewportSettings>>) -> Result<Self, String> {
        unsafe {
            let program = compile_program(gl, MESH_VS, MESH_FS)?;
            let pick_program = compile_program(gl, MESH_VS, PICK_FS)?;
            let line_program = compile_program(gl, LINE_VS, LINE_FS)?;
            let particle_program = compile_program(gl, PARTICLE_VS, PARTICLE_FS)?;
            let quad_program = compile_program(gl, QUAD_VS, POST_QUAD_FS)?;
            let bg_quad_program = compile_program(gl, BG_QUAD_VS, QUAD_FS)?;

            let quad_vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let (grid_vao, grid_vertex_count) = create_grid_vao(gl)?;
            let (shadow_vao, shadow_vertex_count) = create_shadow_disc_vao(gl)?;

            let skel_vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let skel_vbo = gl.create_buffer().map_err(|e| e.to_string())?;
            gl.bind_vertex_array(Some(skel_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(skel_vbo));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
            gl.bind_vertex_array(None);

            let part_vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let part_vbo = gl.create_buffer().map_err(|e| e.to_string())?;
            gl.bind_vertex_array(Some(part_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(part_vbo));
            let pstride = std::mem::size_of::<ParticleVertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, pstride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::FLOAT, false, pstride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 1, glow::FLOAT, false, pstride, 28);
            gl.bind_vertex_array(None);

            let joint_tex = gl.create_texture().map_err(|e| e.to_string())?;
            gl.bind_texture(glow::TEXTURE_2D, Some(joint_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);

            let white_tex = create_rgba_texture(gl, 1, 1, &[255, 255, 255, 255])?;
            // Default ORM: R=255 (AO=1.0), G=196 (Roughness≈0.77), B=0 (Metallic=0.0)
            let default_orm_tex = create_rgba_texture(gl, 1, 1, &[255, 196, 0, 255])?;
            let black_tex = create_rgba_texture(gl, 1, 1, &[0, 0, 0, 255])?;

            Ok(Self {
                program,
                pick_program,
                line_program,
                particle_program,
                quad_program,
                bg_quad_program,
                quad_vao,
                grid_vao,
                grid_vertex_count,
                shadow_vao,
                shadow_vertex_count,
                skel_vao,
                skel_vbo,
                part_vao,
                part_vbo,
                joint_tex,
                white_tex,
                default_orm_tex,
                black_tex,
                particle_tex_cache: HashMap::new(),
                tex_overrides: HashMap::new(),
                override_gl_cache: HashMap::new(),
                stale_gl_textures: Vec::new(),
                paint_session: None,
                fbo: None,
                fbo_color: None,
                fbo_depth: None,
                fbo_size: (0, 0),
                pick_fbo: None,
                pick_tex: None,
                pick_depth: None,
                pick_size: (0, 0),
                capture_fbo: None,
                capture_tex: None,
                capture_size: (0, 0),
                capture_queue: std::collections::VecDeque::new(),
                capture_done: 0,
                scene: None,
                editor_channel_scenes: HashMap::new(),
                desired_channel_specs: Vec::new(),
                channel_specs_dirty: false,
                channel_load_gen: 0,
                async_channel_results: Arc::new(Mutex::new(Vec::new())),
                editor_camera_initialized: false,
                env_scene: None,
                bg_image_tex: None,
                load_gen: 0,
                async_load_result: Arc::new(Mutex::new(None)),
                bg_load_gen: 0,
                async_bg_result: Arc::new(Mutex::new(None)),
                pending_clear: false,
                pending_merge_anims: None,
                pending_bg: None,
                custom_anims: Vec::new(),
                last_projected_bones: Vec::new(),
                last_projected_face_pins: Vec::new(),
                last_face_screen_basis: FaceScreenBasis::default(),
                last_projected_channels: Vec::new(),
                last_bone_local_offsets: HashMap::new(),
                settings,
            })
        }
    }

    pub fn request_load(&mut self, glb_path: PathBuf) {
        self.load_gen = self.load_gen.wrapping_add(1);
        let gen = self.load_gen;
        self.pending_clear = false;
        self.cancel_paint();
        {
            let mut g = self.settings.lock().unwrap();
            g.loading_glb = Some(glb_path.clone());
            g.load_error = None;
        }
        let slot = Arc::clone(&self.async_load_result);
        std::thread::spawn(move || {
            let res = load_cpu_scene(&glb_path, 1024, true);
            if let Ok(mut guard) = slot.lock() {
                // Only write if newer or slot empty.
                let replace = guard.as_ref().map(|(g, _, _)| gen >= *g).unwrap_or(true);
                if replace {
                    *guard = Some((gen, glb_path, res));
                }
            }
        });
    }

    /// Request clearing the primary model (empty active channel).
    #[allow(dead_code)]
    pub fn request_clear_scene(&mut self) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.pending_clear = true;
        if let Ok(mut g) = self.settings.lock() {
            g.loading_glb = None;
        }
        if let Ok(mut r) = self.async_load_result.lock() {
            *r = None;
        }
    }

    /// Synchronize the persistent multi-channel GPU pool with the Editor's
    /// `(channel_id, Option<glb_path>)` list. Unchanged `(id, path)` entries are
    /// NEVER reloaded or freed — switching active channels is instant (0 I/O).
    pub fn sync_editor_channel_models(&mut self, desired: &[(u64, Option<PathBuf>)]) {
        if self.desired_channel_specs.as_slice() != desired {
            self.desired_channel_specs = desired.to_vec();
            self.channel_specs_dirty = true;
        }
    }

    /// True if any Editor channel is currently decoding asynchronously.
    pub fn any_channel_loading(&self) -> bool {
        self.channel_specs_dirty
            || self.editor_channel_scenes.values().any(|e| e.loading)
    }

    /// Filenames of Editor channels currently decoding asynchronously.
    pub fn loading_channel_names(&self) -> Vec<String> {
        self.editor_channel_scenes
            .values()
            .filter(|e| e.loading)
            .filter_map(|e| e.path.file_name().and_then(|s| s.to_str()).map(ToString::to_string))
            .collect()
    }

    /// True when the active Editor channel's GPU scene is resident and not loading.
    pub fn is_active_channel_loaded(&self) -> bool {
        let active_id = self
            .settings
            .lock()
            .ok()
            .and_then(|g| g.active_channel_id);
        let Some(id) = active_id else {
            return false;
        };
        self.editor_channel_scenes
            .get(&id)
            .map(|e| !e.loading && e.scene.is_some())
            .unwrap_or(false)
    }

    /// Screen-space bounding boxes & pivots for visible Editor channels (for click-to-select & move).
    pub fn projected_channel_gizmos(&self) -> Vec<ProjectedChannelGizmo> {
        self.last_projected_channels.clone()
    }

    /// Local bounding center & radius for a channel (or sensible character defaults).
    pub fn channel_local_bounds(&self, id: u64) -> (Vec3, f32) {
        if let Some(sc) = self.editor_channel_scenes.get(&id).and_then(|e| e.scene.as_ref()) {
            (sc.bounds_center, sc.bounds_radius.max(0.25))
        } else {
            (Vec3::new(0.0, 1.0, 0.0), 1.2)
        }
    }

    /// World-space center and bounding radius for a channel (used by the Editor "Focus" button).
    pub fn channel_world_center_and_radius(&self, id: u64, pos: [f32; 3], scale: f32) -> (Vec3, f32) {
        let scl = scale.max(0.02);
        let (local_c, local_r) = self.channel_local_bounds(id);
        (Vec3::from(pos) + local_c * scl, (local_r * scl).max(0.5))
    }

    fn active_scene_ref(&self) -> Option<&GpuScene> {
        if let Ok(g) = self.settings.lock() {
            if g.use_editor_channels {
                return g
                    .active_channel_id
                    .and_then(|id| self.editor_channel_scenes.get(&id))
                    .and_then(|e| e.scene.as_ref());
            }
        }
        self.scene.as_ref()
    }

    pub fn request_merge_animations(&mut self, glb_path: PathBuf) {
        self.pending_merge_anims = Some(glb_path);
    }

    pub fn request_background(&mut self, kind: BackgroundKind, path: Option<PathBuf>) {
        self.pending_bg = Some((kind, path));
    }

    pub fn set_texture_overrides(&mut self, table: HashMap<String, PathBuf>) {
        self.tex_overrides = table;
    }

    /// Deduplicated, sorted list of albedo (`base_color_texture`) filenames bound to
    /// primitives of the currently loaded scene. Only these can be 3D-painted.
    pub fn paintable_tex_names(&self) -> Vec<String> {
        let Some(s) = self.active_scene_ref() else {
            return Vec::new();
        };
        let mut names: Vec<String> = s
            .primitives
            .iter()
            .filter_map(|p| p.tex_name.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Mesh nodes and their sub-parts (primitives) for the currently loaded scene,
    /// preserving scene order so users can hide/show accessories and body parts.
    pub fn scene_part_groups(&self) -> Vec<ScenePartGroup> {
        let Some(s) = self.active_scene_ref() else {
            return Vec::new();
        };
        let mut groups: Vec<ScenePartGroup> = Vec::new();
        let mut index_by_node: HashMap<String, usize> = HashMap::new();
        for p in &s.primitives {
            let part = ScenePart {
                id: p.part_id.clone(),
                mat_name: p.mat_name.clone(),
            };
            if let Some(&gi) = index_by_node.get(&p.node_name) {
                groups[gi].parts.push(part);
            } else {
                index_by_node.insert(p.node_name.clone(), groups.len());
                groups.push(ScenePartGroup {
                    node_name: p.node_name.clone(),
                    parts: vec![part],
                });
            }
        }
        groups
    }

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

    pub fn character_center(&self) -> Vec3 {
        self.active_scene_ref()
            .map(|s| s.bounds_center)
            .unwrap_or(Vec3::new(0.0, 1.0, 0.0))
    }

    pub fn set_custom_animations(&mut self, anims: Vec<CustomAnimation>) {
        self.custom_anims = anims;
        if let Some(ref mut scene) = self.scene {
            inject_custom_animations(scene, &self.custom_anims);
        }
        for entry in self.editor_channel_scenes.values_mut() {
            if let Some(ref mut sc) = entry.scene {
                inject_custom_animations(sc, &self.custom_anims);
            }
        }
    }

    pub fn projected_bones(&self) -> Vec<ProjectedBone> {
        self.last_projected_bones.clone()
    }

    pub fn projected_face_pins(&self) -> Vec<ProjectedFacePin> {
        self.last_projected_face_pins.clone()
    }

    pub fn face_screen_basis(&self) -> FaceScreenBasis {
        self.last_face_screen_basis
    }

    pub fn bone_local_offset(&self, bone_name: &str) -> Option<Vec3> {
        self.last_bone_local_offsets.get(bone_name).copied()
    }

    /// Optimal camera target offset (relative to bounds_center) to frame the character's
    /// eyes/nose dead-center in the Face Editor regardless of hero height or proportions.
    pub fn face_focus_offset(&self) -> Option<(Vec3, f32)> {
        let s = self.active_scene_ref()?;
        let head_off = self
            .last_bone_local_offsets
            .get("head")
            .copied()
            .unwrap_or(s.face_cal.head_origin - s.bounds_center);
        let mid_y = (s.face_cal.eye_y() + s.face_cal.mouth_pos.y) * 0.5;
        let front_z = s.face_cal.nose_pos.z * 0.45;
        let focus = head_off + Vec3::new(0.0, mid_y, front_z);
        let dist = (0.58 * s.face_cal.face_scale.clamp(0.75, 1.45)).clamp(0.46, 0.88);
        Some((focus, dist))
    }

    /// Number of auto-hidden alternate bodygroup primitives in the loaded scene
    /// (e.g. `necro.head_ui_grim`, `chessmaster.chessmaster_hero_picker`).
    pub fn alt_bodygroup_count(&self) -> usize {
        self.active_scene_ref()
            .map(|s| s.primitives.iter().filter(|p| p.default_hidden).count())
            .unwrap_or(0)
    }

    pub fn bone_rest_basis(&self) -> HashMap<String, (Quat, Quat)> {
        let Some(s) = self.active_scene_ref() else {
            return HashMap::new();
        };
        if s.skins.is_empty() && s.nodes.len() > 256 {
            return HashMap::new();
        }
        let mut map = HashMap::with_capacity(s.nodes.len());
        for (i, nd) in s.nodes.iter().enumerate() {
            if !nd.name.is_empty() {
                map.insert(nd.name.clone(), (s.rest_world_rot[i], s.rest_parent_rot[i]));
            }
        }
        map
    }

    pub fn face_calibration(&self) -> Option<FaceCalibration> {
        self.active_scene_ref().map(|s| s.face_cal)
    }

    pub fn loaded_anim_names(&self) -> Vec<(String, f32)> {
        self.active_scene_ref()
            .map(|s| {
                s.animations
                    .iter()
                    .map(|a| (a.name.clone(), a.duration))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn scene_bone_names(&self) -> Vec<String> {
        let Some(s) = self.active_scene_ref() else {
            return Vec::new();
        };
        if s.skins.is_empty() && s.nodes.len() > 256 {
            return Vec::new();
        }
        let mut names: Vec<String> = if let Some(skin) = s.skins.first() {
            skin.joints
                .iter()
                .filter_map(|&idx| {
                    let nm = &s.nodes[idx].name;
                    if nm.is_empty() {
                        None
                    } else {
                        Some(nm.clone())
                    }
                })
                .collect()
        } else {
            s.nodes
                .iter()
                .filter(|n| !n.name.is_empty())
                .map(|n| n.name.clone())
                .collect()
        };
        names.sort();
        names.dedup();
        names
    }

    fn process_pending(&mut self, gl: &glow::Context) {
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
                                (scene.bounds_radius * 2.5).max(1.2)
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

    fn get_or_load_sprite(&mut self, gl: &glow::Context, path: &str) -> Option<glow::NativeTexture> {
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

    fn free_gpu_scene(gl: &glow::Context, slot: &mut Option<GpuScene>) {
        if let Some(scene) = slot.take() {
            unsafe {
                for p in scene.primitives {
                    gl.delete_vertex_array(p.vao);
                    gl.delete_buffer(p.vbo);
                    gl.delete_buffer(p.ebo);
                }
                for t in scene.textures {
                    gl.delete_texture(t);
                }
            }
        }
    }

    fn ensure_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) {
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
                gl.delete_renderbuffer(r);
            }

            let Ok(fbo) = gl.create_framebuffer() else {
                return;
            };
            let Ok(color) = gl.create_texture() else {
                return;
            };
            let Ok(depth) = gl.create_renderbuffer() else {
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

            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);

            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color),
                0,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            self.fbo = Some(fbo);
            self.fbo_color = Some(color);
            self.fbo_depth = Some(depth);
            self.fbo_size = (w, h);
        }
    }

    fn ensure_pick_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) {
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

    unsafe fn upload_facial_uniforms_prog(
        gl: &glow::Context,
        program: glow::NativeProgram,
        cal: Option<&FaceCalibration>,
        pose: Option<FacialPose>,
    ) {
        let active = match (cal, pose) {
            (Some(c), Some(p)) if c.head_joint_idx >= 0 && !c.has_full_face_bones && !p.is_neutral() => {
                Some((c, p))
            }
            _ => None,
        };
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

    unsafe fn upload_deadlock_style_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        style: DeadlockStyle,
    ) {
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
                style.spec_cutoff.clamp(0.05, 0.95),
                style.outline_strength.clamp(0.0, 1.0),
                style.bloom_strength.clamp(0.0, 1.0),
            );
        }
    }

    unsafe fn bind_material_pbr_uniforms(
        gl: &glow::Context,
        program: glow::NativeProgram,
        prim: &GpuPrimitive,
        default_orm_tex: glow::NativeTexture,
        white_tex: glow::NativeTexture,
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
        if let Some(loc) = gl.get_uniform_location(program, "u_mat_pbr") {
            gl.uniform_4_f32(
                Some(&loc),
                prim.roughness_factor,
                prim.metallic_factor,
                prim.alpha_mode as f32,
                prim.alpha_cutoff,
            );
        }
        if let Some(loc) = gl.get_uniform_location(program, "u_emissive_factor") {
            gl.uniform_3_f32(
                Some(&loc),
                prim.emissive_factor[0],
                prim.emissive_factor[1],
                prim.emissive_factor[2],
            );
        }
    }

    fn transform_map_light(l: &SceneLight, mat: Mat4, scale: f32) -> SceneLight {
        let mut out = l.clone();
        match l.kind {
            LightKind::Point => {
                let wp = mat.transform_point3(Vec3::from(l.pos));
                out.pos = wp.to_array();
                out.range = (l.range * scale.max(0.05)).max(0.5);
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

    unsafe fn upload_lights_uniforms(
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
            let eff_amb = if !use_custom && !map_lights.is_empty() {
                ambient.max(0.48)
            } else {
                ambient
            };
            gl.uniform_1_f32(Some(&loc), eff_amb.clamp(0.0, 1.5));
        }
        if !active {
            return;
        }

        let mut pos_dir = [0.0_f32; MAX_SHADER_LIGHTS * 4];
        let mut col_int = [0.0_f32; MAX_SHADER_LIGHTS * 4];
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
            count += 1;
        };

        if use_custom {
            for l in lights.iter().filter(|l| l.enabled).take(MAX_SCENE_LIGHTS) {
                push_light(l);
            }
        } else {
            let fill_key = SceneLight {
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
                    g.use_post_fx,
                    g.hidden_parts.clone(),
                    g.show_alt_bodygroups,
                    g.face_cal_offset,
                    g.deadlock_style,
                    g.use_editor_channels,
                    g.active_channel_id,
                    if g.use_editor_channels {
                        g.editor_channels.clone()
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
                _ => gl.clear_color(0.085, 0.095, 0.12, 1.0),
            }
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

            if use_editor_channels && bg_kind == BackgroundKind::Image {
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

            if draw_overlays && show_grid {
                gl.use_program(Some(self.line_program));
                if let Some(loc) = gl.get_uniform_location(self.line_program, "u_vp") {
                    gl.uniform_matrix_4_f32_slice(Some(&loc), false, vp.as_ref());
                }
                if let Some(loc) = gl.get_uniform_location(self.line_program, "u_color") {
                    gl.uniform_4_f32(Some(&loc), 0.24, 0.28, 0.36, 1.0);
                }
                gl.bind_vertex_array(Some(self.grid_vao));
                gl.draw_arrays(glow::LINES, 0, self.grid_vertex_count);
            }

            let mode_int = match render_mode {
                RenderMode::Unlit => 0,
                RenderMode::Shaded => 1,
                RenderMode::Clay => 2,
                RenderMode::RaytracedLook => 3,
                RenderMode::Deadlock => 4,
            };

            // Collect world-transformed lights & atmospheric particle emitters from the active 3D map.
            let mut active_map_lights: Vec<SceneLight> = Vec::new();
            let mut active_map_particles: Vec<(Mat4, f32, ParticleEmitter)> = Vec::new();
            if use_map_lights {
                if use_editor_channels && bg_kind == BackgroundKind::Env3D {
                    if let Some(ref env) = self.env_scene {
                        let scl = env_scale.max(0.005);
                        let env_mat = Mat4::from_scale_rotation_translation(
                            Vec3::splat(scl),
                            Quat::from_rotation_y(env_rot_y.to_radians()),
                            Vec3::from(env_pos),
                        );
                        for l in &env.map_lights {
                            active_map_lights.push(Self::transform_map_light(l, env_mat, scl));
                        }
                        for em in &env.map_particles {
                            active_map_particles.push((env_mat, scl, em.clone()));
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
                            for l in &sc.map_lights {
                                active_map_lights.push(Self::transform_map_light(l, ch_mat, ch_scl));
                            }
                            for em in &sc.map_particles {
                                active_map_particles.push((ch_mat, ch_scl, em.clone()));
                            }
                        }
                    }
                } else if let Some(ref sc) = self.scene {
                    for l in &sc.map_lights {
                        active_map_lights.push(Self::transform_map_light(l, char_matrix, char_scl));
                    }
                    for em in &sc.map_particles {
                        active_map_particles.push((char_matrix, char_scl, em.clone()));
                    }
                }
            }

            if use_editor_channels && bg_kind == BackgroundKind::Env3D {
                if let Some(ref env) = self.env_scene {
                    let env_mat = Mat4::from_scale_rotation_translation(
                        Vec3::splat(env_scale.max(0.005)),
                        Quat::from_rotation_y(env_rot_y.to_radians()),
                        Vec3::from(env_pos),
                    );
                    gl.use_program(Some(self.program));
                    Self::upload_facial_uniforms_prog(gl, self.program, None, None);
                    Self::upload_deadlock_style_uniforms(gl, self.program, deadlock_style);
                    self.upload_lights_uniforms(gl, use_custom_lights, &lights_snap, ambient_strength, &active_map_lights);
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
                        if blend_pass {
                            gl.enable(glow::BLEND);
                            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                            gl.depth_mask(false);
                        }
                        for prim in &env.primitives {
                            if (prim.alpha_mode == 2) != blend_pass {
                                continue;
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
                if render_mode == RenderMode::RaytracedLook || render_mode == RenderMode::Deadlock {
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

                if draw_overlays {
                    self.last_projected_channels.clear();
                    self.last_projected_bones.clear();
                    self.last_projected_face_pins.clear();
                    self.last_bone_local_offsets.clear();
                }

                // Shared shader program setup across all persistent Editor channels.
                gl.use_program(Some(self.program));
                Self::upload_deadlock_style_uniforms(gl, self.program, deadlock_style);
                self.upload_lights_uniforms(gl, use_custom_lights, &lights_snap, ambient_strength, &active_map_lights);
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
                    if !ch.visible {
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
                    let ch_overrides = if !ch.bone_keyframes.is_empty() {
                        Some((&ch.bone_keyframes, editor_frame, AnimEasing::Linear))
                    } else {
                        None
                    };

                    let all_baked_static = sc.skins.is_empty()
                        && !sc.primitives.is_empty()
                        && sc.primitives.iter().all(|p| p.is_baked_world);
                    let ch_world_cow: std::borrow::Cow<'_, [Mat4]> = if all_baked_static {
                        std::borrow::Cow::Borrowed(&[])
                    } else if ch_anim.is_none() && ch_overrides.is_none() && ch_facial.is_none() {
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
                            evaluate_nodes(sc, ch_anim, ch.current_time, ch_overrides, ch_facial);
                        for m in &mut wm {
                            *m = ch_matrix * *m;
                        }
                        std::borrow::Cow::Owned(wm)
                    };
                    let ch_world: &[Mat4] = &ch_world_cow;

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
                            if (prim.alpha_mode == 2) != blend_pass {
                                continue;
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
                            if let Some(loc) = gl.get_uniform_location(self.program, "u_base_color") {
                                gl.uniform_4_f32_slice(Some(&loc), &prim.base_color);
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
                        evaluate_nodes(scene, anim, cur_time, overrides_ref, active_facial);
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
                                self.last_projected_bones.push(ProjectedBone {
                                    name: name.clone(),
                                    norm_x: (ndc.x + 1.0) * 0.5,
                                    norm_y: (1.0 - ndc.y) * 0.5,
                                    depth: ndc.z,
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
                let active_face_cal = scene.face_cal.with_offset(face_cal_offset);
                Self::upload_facial_uniforms_prog(gl, self.program, Some(&active_face_cal), active_facial);
                Self::upload_deadlock_style_uniforms(gl, self.program, deadlock_style);
                self.upload_lights_uniforms(gl, use_custom_lights, &lights_snap, ambient_strength, &active_map_lights);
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
                // then alpha-blended meshes (glasses, lace, magic jars) second.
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
                        if (prim.alpha_mode == 2) != blend_pass {
                            continue;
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
                        if let Some(loc) = gl.get_uniform_location(self.program, "u_base_color") {
                            gl.uniform_4_f32_slice(Some(&loc), &prim.base_color);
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
                            self.black_tex,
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

            // Render 3D Particle Emitters (User Emitters + Active Map Atmospheric FX)
            if !particles_snap.is_empty() || !active_map_particles.is_empty() {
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

                let t_sec = (editor_frame - 1.0).max(0.0) / editor_fps.max(1.0);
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

            let dl_bloom = if render_mode == RenderMode::Deadlock {
                deadlock_style.bloom_strength.clamp(0.0, 0.85)
            } else {
                0.0
            };
            let fx_active = if use_post_fx || dl_bloom > 0.01 { 1 } else { 0 };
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

            gl.bind_vertex_array(Some(self.quad_vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 6);
            gl.bind_vertex_array(None);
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

fn hash_u32(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x as f32) / (u32::MAX as f32)
}

fn simulate_emitter_particles(em: &ParticleEmitter, t_sec: f32, seed_base: u32) -> Vec<ParticleVertex> {
    let count = em.count.clamp(1, 256);
    let life = em.lifetime.max(0.15);
    let mut out = Vec::with_capacity(count as usize);

    for i in 0..count {
        let s = seed_base.wrapping_mul(1973) ^ (i + 1).wrapping_mul(9277);
        let r0 = hash_u32(s);
        let r1 = hash_u32(s.wrapping_add(11));
        let r2 = hash_u32(s.wrapping_add(29));
        let r3 = hash_u32(s.wrapping_add(53));

        let age = (t_sec + r0 * life) % life;
        let norm_age = age / life;

        let theta = r1 * std::f32::consts::TAU;
        let phi = (r2 * 2.0 - 1.0) * em.spread.clamp(0.05, 1.5);
        let spd = em.speed * (0.55 + 0.7 * r3);
        let vx = spd * phi.sin() * theta.cos();
        let vy = spd * phi.cos().abs();
        let vz = spd * phi.sin() * theta.sin();

        let px = em.pos[0] + vx * age;
        let py = em.pos[1] + vy * age + 0.5 * em.gravity * age * age;
        let pz = em.pos[2] + vz * age;

        let alpha = (1.0 - norm_age) * (norm_age * 5.0).min(1.0);
        let size = em.scale * (0.65 + 0.7 * (1.0 - norm_age));

        out.push(ParticleVertex {
            pos: [px, py, pz],
            color: [em.color[0], em.color[1], em.color[2], alpha.clamp(0.0, 1.0)],
            size,
        });
    }
    out
}

fn safe_quat(r: [f32; 4]) -> Quat {
    let q = Quat::from_xyzw(r[0], r[1], r[2], r[3]);
    if q.length_squared() > 1e-8 && q.is_finite() {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn pick_nice_default_anim(anims: &[LoadedAnim]) -> Option<&LoadedAnim> {
    for hint in ["ui_hero_select", "ui_hero_emote_01", "primary_stand_idle", "primary_idle", "idle"] {
        if let Some(found) = anims.iter().find(|a| a.name.to_lowercase().contains(hint)) {
            return Some(found);
        }
    }
    anims.first()
}

pub fn eval_facial_pose(
    track: &BTreeMap<i32, FacialPose>,
    frame: f32,
    easing: AnimEasing,
) -> FacialPose {
    if track.is_empty() {
        return FacialPose::default();
    }
    let f_floor = frame.floor() as i32;
    let prev = track.range(..=f_floor).next_back();
    let next = track.range((f_floor + 1)..).next();
    match (prev, next) {
        (Some((_, d)), None) | (None, Some((_, d))) => *d,
        (Some((&f0, d0)), Some((&f1, d1))) => {
            let raw_t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
            let alpha = match easing {
                AnimEasing::Linear => raw_t,
                AnimEasing::Smooth => raw_t * raw_t * (3.0 - 2.0 * raw_t),
                AnimEasing::Step => 0.0,
            };
            FacialPose::lerp(*d0, *d1, alpha)
        }
        (None, None) => FacialPose::default(),
    }
}

fn combine_facial_poses(base: Option<FacialPose>, overlay: Option<FacialPose>) -> Option<FacialPose> {
    match (base, overlay) {
        (None, None) => None,
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (Some(a), Some(b)) => Some(FacialPose {
            smile: (a.smile + b.smile).clamp(-1.25, 1.25),
            mouth_open: (a.mouth_open + b.mouth_open).clamp(0.0, 1.25),
            mouth_pucker: (a.mouth_pucker + b.mouth_pucker).clamp(-1.25, 1.25),
            brow_raise: (a.brow_raise + b.brow_raise).clamp(-1.25, 1.25),
            brow_angry: (a.brow_angry + b.brow_angry).clamp(0.0, 1.25),
            brow_sad: (a.brow_sad + b.brow_sad).clamp(0.0, 1.25),
            blink_l: (a.blink_l + b.blink_l).clamp(0.0, 1.0),
            blink_r: (a.blink_r + b.blink_r).clamp(0.0, 1.0),
            eye_wide: (a.eye_wide + b.eye_wide).clamp(0.0, 1.25),
            squint: (a.squint + b.squint).clamp(0.0, 1.25),
            cheek_puff: (a.cheek_puff + b.cheek_puff).clamp(-1.25, 1.25),
            sneer: (a.sneer + b.sneer).clamp(0.0, 1.25),
            eye_gaze_x: (a.eye_gaze_x + b.eye_gaze_x).clamp(-1.0, 1.0),
            eye_gaze_y: (a.eye_gaze_y + b.eye_gaze_y).clamp(-1.0, 1.0),
            smile_l: (a.smile_l + b.smile_l).clamp(-1.25, 1.25),
            smile_r: (a.smile_r + b.smile_r).clamp(-1.25, 1.25),
            brow_l: (a.brow_l + b.brow_l).clamp(-1.25, 1.25),
            brow_r: (a.brow_r + b.brow_r).clamp(-1.25, 1.25),
            jaw_shift: (a.jaw_shift + b.jaw_shift).clamp(-1.0, 1.0),
            mouth_shift: (a.mouth_shift + b.mouth_shift).clamp(-1.0, 1.0),
            upper_lip_up: (a.upper_lip_up + b.upper_lip_up).clamp(-1.0, 1.0),
            lower_lip_dn: (a.lower_lip_dn + b.lower_lip_dn).clamp(-1.0, 1.0),
        }),
    }
}

/// Apply `FacialPose` onto real Source 2 facial bones when present on the loaded hero
/// (Abrams/McGinnis 115-bone rigs, Necro/Doorman/Drifter/Wraith eye+jaw rigs),
/// using exact Character-Space -> Bone-Local transforms so axes are always anatomically accurate.
fn apply_facial_pose_to_bones(
    node_by_name: &HashMap<String, usize>,
    rest_world_rot: &[Quat],
    rest_parent_rot: &[Quat],
    t_arr: &mut [Vec3],
    r_arr: &mut [Quat],
    fp: FacialPose,
    cal: &FaceCalibration,
) {
    if fp.is_neutral() {
        return;
    }
    let s = cal.face_scale.max(0.4);
    let mut apply = |name: &str, rot_char_deg: [f32; 3], pos_char: [f32; 3]| {
        let Some(&idx) = node_by_name.get(name) else {
            return;
        };
        if idx >= rest_world_rot.len() {
            return;
        }
        let d = char_delta_to_bone_local(
            rest_world_rot[idx],
            rest_parent_rot[idx],
            rot_char_deg,
            [pos_char[0] * s, pos_char[1] * s, pos_char[2] * s],
        );
        t_arr[idx] += Vec3::from(d.pos_offset);
        let dq = Quat::from_euler(
            EulerRot::XYZ,
            d.rot_deg[0].to_radians(),
            d.rot_deg[1].to_radians(),
            d.rot_deg[2].to_radians(),
        );
        r_arr[idx] = (r_arr[idx] * dq).normalize();
    };

    // 1. Eyes (Necro, Abrams, McGinnis, Doorman, Drifter, Lash, Geist, Wraith, etc.)
    if cal.has_eye_bones && (fp.eye_gaze_x.abs() > 1e-4 || fp.eye_gaze_y.abs() > 1e-4) {
        let pitch = -fp.eye_gaze_y * 20.0; // +gaze_y = look UP -> -pitch about World +X
        let yaw = fp.eye_gaze_x * 26.0;    // +gaze_x = look LEFT -> +yaw about World +Y
        for eye_name in ["eye_0_L", "eye_0_R", "eye_L", "eye_R"] {
            apply(eye_name, [pitch, yaw, 0.0], [0.0; 3]);
        }
    }

    // 2. Jaw (only when jaw bone actually has skinned vertices!)
    if cal.has_jaw_bone && (fp.mouth_open.abs() > 1e-4 || fp.jaw_shift.abs() > 1e-4) {
        let jaw_pitch = fp.mouth_open * 22.0; // +pitch about World +X opens jaw downward
        let jaw_yaw = fp.jaw_shift * 9.0;
        apply("jaw", [jaw_pitch, jaw_yaw, 0.0], [0.0; 3]);
        apply("jaw_0", [jaw_pitch, jaw_yaw, 0.0], [0.0; 3]);
    }

    // 3. Eyelids (Abrams / McGinnis full facial rig)
    let sm_l = fp.eff_smile_l();
    let sm_r = fp.eff_smile_r();
    let br_l = fp.eff_brow_l();
    let br_r = fp.eff_brow_r();

    let ulid_l = fp.blink_l * 36.0 - fp.eye_wide * 13.0 + fp.brow_angry * 4.0;
    let ulid_r = fp.blink_r * 36.0 - fp.eye_wide * 13.0 + fp.brow_angry * 4.0;
    let llid_l = -fp.blink_l * 11.0 - (fp.squint + sm_l.max(0.0) * 0.18) * 15.0 + fp.eye_wide * 7.0;
    let llid_r = -fp.blink_r * 11.0 - (fp.squint + sm_r.max(0.0) * 0.18) * 15.0 + fp.eye_wide * 7.0;
    if ulid_l.abs() > 1e-3 {
        for b in ["lid_upper_mid_pivot_L", "lid_upper_inner_pivot_L", "lid_upper_outer_pivot_L"] {
            apply(b, [ulid_l, 0.0, 0.0], [0.0; 3]);
        }
    }
    if ulid_r.abs() > 1e-3 {
        for b in ["lid_upper_mid_pivot_R", "lid_upper_inner_pivot_R", "lid_upper_outer_pivot_R"] {
            apply(b, [ulid_r, 0.0, 0.0], [0.0; 3]);
        }
    }
    if llid_l.abs() > 1e-3 {
        for b in ["lid_lower_mid_pivot_L", "lid_lower_inner_pivot_L", "lid_lower_outer_pivot_L"] {
            apply(b, [llid_l, 0.0, 0.0], [0.0; 3]);
        }
    }
    if llid_r.abs() > 1e-3 {
        for b in ["lid_lower_mid_pivot_R", "lid_lower_inner_pivot_R", "lid_lower_outer_pivot_R"] {
            apply(b, [llid_r, 0.0, 0.0], [0.0; 3]);
        }
    }
    if fp.squint.abs() > 1e-4 {
        let sq = fp.squint * 0.008;
        for b in ["squint_inner_L", "squint_mid_L", "squint_outer_L", "squint_inner_R", "squint_mid_R", "squint_outer_R"] {
            apply(b, [0.0; 3], [0.0, sq, 0.002 * fp.squint]);
        }
    }

    // 4. Eyebrows (Abrams / McGinnis — supports independent L/R brows!)
    let inner_y_l = br_l * 0.011 - fp.brow_angry * 0.014 + fp.brow_sad * 0.012;
    let inner_y_r = br_r * 0.011 - fp.brow_angry * 0.014 + fp.brow_sad * 0.012;
    let mid_y_l = br_l * 0.012 - fp.brow_angry * 0.005 + fp.brow_sad * 0.003;
    let mid_y_r = br_r * 0.012 - fp.brow_angry * 0.005 + fp.brow_sad * 0.003;
    let outer_y_l = br_l * 0.010 + fp.brow_angry * 0.004 - fp.brow_sad * 0.009;
    let outer_y_r = br_r * 0.010 + fp.brow_angry * 0.004 - fp.brow_sad * 0.009;
    let inner_in = fp.brow_angry * 0.006;
    if inner_y_l.abs() > 1e-5 || inner_in.abs() > 1e-5 {
        apply("brow_inner_L", [0.0; 3], [-inner_in, inner_y_l, 0.002 * fp.brow_angry]);
    }
    if inner_y_r.abs() > 1e-5 || inner_in.abs() > 1e-5 {
        apply("brow_inner_R", [0.0; 3], [inner_in, inner_y_r, 0.002 * fp.brow_angry]);
    }
    let inner_mid = (inner_y_l + inner_y_r) * 0.35;
    if inner_mid.abs() > 1e-5 {
        apply("brow_mid", [0.0; 3], [0.0, inner_mid, 0.0]);
    }
    if mid_y_l.abs() > 1e-5 {
        apply("brow_mid_L", [0.0; 3], [0.0, mid_y_l, 0.0]);
        apply("aboveeye_mid_L", [0.0; 3], [0.0, mid_y_l * 0.7, 0.0]);
    }
    if mid_y_r.abs() > 1e-5 {
        apply("brow_mid_R", [0.0; 3], [0.0, mid_y_r, 0.0]);
        apply("aboveeye_mid_R", [0.0; 3], [0.0, mid_y_r * 0.7, 0.0]);
    }
    if outer_y_l.abs() > 1e-5 {
        apply("brow_outer_L", [0.0; 3], [0.0, outer_y_l, 0.0]);
    }
    if outer_y_r.abs() > 1e-5 {
        apply("brow_outer_R", [0.0; 3], [0.0, outer_y_r, 0.0]);
    }

    // 5. Mouth, Lips, Cheeks & Sneer (Abrams / McGinnis — supports independent L/R corners!)
    if sm_l.abs() > 1e-4 || sm_r.abs() > 1e-4 || fp.mouth_pucker.abs() > 1e-4 || fp.mouth_shift.abs() > 1e-4 || fp.upper_lip_up.abs() > 1e-4 || fp.lower_lip_dn.abs() > 1e-4 {
        let sh = fp.mouth_shift * 0.008;
        let cy_l = sm_l * 0.012;
        let cx_l = sm_l * 0.006 - fp.mouth_pucker * 0.010 + sh;
        let cz_l = -sm_l * 0.006 + fp.mouth_pucker * 0.009;
        let cy_r = sm_r * 0.012;
        let cx_r = -sm_r * 0.006 + fp.mouth_pucker * 0.010 + sh;
        let cz_r = -sm_r * 0.006 + fp.mouth_pucker * 0.009;
        apply("lip_corner_L", [0.0; 3], [cx_l, cy_l, cz_l]);
        apply("lip_corner_R", [0.0; 3], [cx_r, cy_r, cz_r]);
        apply("mouth_corner_L", [0.0; 3], [cx_l * 0.85, cy_l * 0.85, cz_l * 0.8]);
        apply("mouth_corner_R", [0.0; 3], [cx_r * 0.85, cy_r * 0.85, cz_r * 0.8]);
        apply("lip_upper_mid", [0.0; 3], [sh, fp.sneer * 0.007 + fp.upper_lip_up * 0.008, fp.mouth_pucker * 0.010]);
        apply("lip_lower_mid", [0.0; 3], [sh, -fp.lower_lip_dn * 0.008 - ((sm_l + sm_r) * 0.5).min(0.0) * 0.004, fp.mouth_pucker * 0.010]);
    }
    if fp.sneer.abs() > 1e-4 {
        let sn = fp.sneer * 0.009;
        for b in ["lip_upper_inner_L", "lip_upper_inner_R", "lip_upper_outer_L", "lip_upper_outer_R", "nostril_L", "nostril_R"] {
            apply(b, [0.0; 3], [0.0, sn, 0.003 * fp.sneer]);
        }
    }
    if fp.cheek_puff.abs() > 1e-4 || sm_l > 1e-4 || sm_r > 1e-4 {
        let ch_out_l = fp.cheek_puff * 0.011 + sm_l.max(0.0) * 0.004;
        let ch_up_l = sm_l.max(0.0) * 0.007;
        let ch_out_r = fp.cheek_puff * 0.011 + sm_r.max(0.0) * 0.004;
        let ch_up_r = sm_r.max(0.0) * 0.007;
        apply("cheek_mid_L", [0.0; 3], [ch_out_l, ch_up_l, fp.cheek_puff * 0.008]);
        apply("cheek_mid_R", [0.0; 3], [-ch_out_r, ch_up_r, fp.cheek_puff * 0.008]);
    }
}

pub fn eval_bone_delta(track: &BTreeMap<i32, BonePoseDelta>, frame: f32) -> BonePoseDelta {
    eval_bone_delta_eased(track, frame, AnimEasing::Linear)
}

pub fn eval_bone_delta_eased(
    track: &BTreeMap<i32, BonePoseDelta>,
    frame: f32,
    easing: AnimEasing,
) -> BonePoseDelta {
    if track.is_empty() {
        return BonePoseDelta::default();
    }
    let f_floor = frame.floor() as i32;
    let prev = track.range(..=f_floor).next_back();
    let next = track.range((f_floor + 1)..).next();
    match (prev, next) {
        (Some((_, d)), None) | (None, Some((_, d))) => *d,
        (Some((&f0, d0)), Some((&f1, d1))) => {
            let raw_t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
            let alpha = match easing {
                AnimEasing::Linear => raw_t,
                AnimEasing::Smooth => raw_t * raw_t * (3.0 - 2.0 * raw_t),
                AnimEasing::Step => 0.0,
            };
            BonePoseDelta {
                rot_deg: [
                    d0.rot_deg[0] + (d1.rot_deg[0] - d0.rot_deg[0]) * alpha,
                    d0.rot_deg[1] + (d1.rot_deg[1] - d0.rot_deg[1]) * alpha,
                    d0.rot_deg[2] + (d1.rot_deg[2] - d0.rot_deg[2]) * alpha,
                ],
                pos_offset: [
                    d0.pos_offset[0] + (d1.pos_offset[0] - d0.pos_offset[0]) * alpha,
                    d0.pos_offset[1] + (d1.pos_offset[1] - d0.pos_offset[1]) * alpha,
                    d0.pos_offset[2] + (d1.pos_offset[2] - d0.pos_offset[2]) * alpha,
                ],
            }
        }
        (None, None) => BonePoseDelta::default(),
    }
}

fn evaluate_nodes_raw(
    nodes: &[NodeData],
    topo_order: &[usize],
    anim: Option<&LoadedAnim>,
    time_raw: f32,
    overrides: Option<(&HashMap<String, BTreeMap<i32, BonePoseDelta>>, &HashMap<String, usize>, f32, AnimEasing)>,
    facial: Option<(&HashMap<String, usize>, &[Quat], &[Quat], FacialPose, &FaceCalibration)>,
) -> Vec<Mat4> {
    let n = nodes.len();
    let mut t_arr: Vec<Vec3> = nodes.iter().map(|nd| nd.base_t).collect();
    let mut r_arr: Vec<Quat> = nodes.iter().map(|nd| nd.base_r).collect();
    let mut s_arr: Vec<Vec3> = nodes.iter().map(|nd| nd.base_s).collect();

    if let Some(anim) = anim {
        let dur = anim.duration.max(0.0001);
        let t = time_raw % dur;
        for ch in anim.channels.as_deref().unwrap_or(&[]) {
            if ch.node >= n || ch.timestamps.is_empty() {
                continue;
            }
            let (i0, i1, alpha) = find_keyframes(&ch.timestamps, t);
            let step = matches!(ch.interpolation, gltf::animation::Interpolation::Step);
            let cubic = matches!(ch.interpolation, gltf::animation::Interpolation::CubicSpline);
            match &ch.data {
                ChannelData::Translation(vals) if !vals.is_empty() => {
                    let (a, b) = if cubic {
                        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
                    } else {
                        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
                    };
                    let val = if step { a } else { a.lerp(b, alpha) };
                    if val.is_finite() {
                        t_arr[ch.node] = val;
                    }
                }
                ChannelData::Rotation(vals) if !vals.is_empty() => {
                    let (a, b) = if cubic {
                        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
                    } else {
                        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
                    };
                    let val = if step { a } else { a.slerp(b, alpha) };
                    if val.length_squared() > 1e-8 && val.is_finite() {
                        r_arr[ch.node] = val.normalize();
                    }
                }
                ChannelData::Scale(vals) if !vals.is_empty() => {
                    let (a, b) = if cubic {
                        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
                    } else {
                        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
                    };
                    let val = if step { a } else { a.lerp(b, alpha) };
                    if val.is_finite() {
                        s_arr[ch.node] = val;
                    }
                }
                _ => {}
            }
        }
    }

    if let Some((node_by_name, rw, rp, fp, cal)) = facial {
        apply_facial_pose_to_bones(node_by_name, rw, rp, &mut t_arr, &mut r_arr, fp, cal);
    }

    if let Some((map, node_by_name, frame, easing)) = overrides {
        for (bone_name, track) in map {
            if let Some(&node_idx) = node_by_name.get(bone_name) {
                let d = eval_bone_delta_eased(track, frame, easing);
                t_arr[node_idx] += Vec3::from(d.pos_offset);
                let delta_q = Quat::from_euler(
                    EulerRot::XYZ,
                    d.rot_deg[0].to_radians(),
                    d.rot_deg[1].to_radians(),
                    d.rot_deg[2].to_radians(),
                );
                r_arr[node_idx] = (r_arr[node_idx] * delta_q).normalize();
            }
        }
    }

    let mut world = vec![Mat4::IDENTITY; n];
    for &idx in topo_order {
        let local = Mat4::from_scale_rotation_translation(s_arr[idx], r_arr[idx], t_arr[idx]);
        world[idx] = match nodes[idx].parent {
            Some(p) => world[p] * local,
            None => local,
        };
    }
    world
}

fn evaluate_nodes(
    scene: &GpuScene,
    anim: Option<&LoadedAnim>,
    time_raw: f32,
    overrides: Option<(&HashMap<String, BTreeMap<i32, BonePoseDelta>>, f32, AnimEasing)>,
    facial: Option<FacialPose>,
) -> Vec<Mat4> {
    let facial_arg = facial.filter(|f| !f.is_neutral()).map(|fp| {
        (
            &scene.node_by_name,
            scene.rest_world_rot.as_slice(),
            scene.rest_parent_rot.as_slice(),
            fp,
            &scene.face_cal,
        )
    });
    evaluate_nodes_raw(
        &scene.nodes,
        &scene.topo_order,
        anim,
        time_raw,
        overrides.map(|(m, f, e)| (m, &scene.node_by_name, f, e)),
        facial_arg,
    )
}

/// Compile and inject all user-authored `.sofanim.json` animations into a `GpuScene`
/// under `custom/<name>` so they appear natively in the Editor, Timeline, and Export.
fn inject_custom_animations(scene: &mut GpuScene, custom_anims: &[CustomAnimation]) {
    // Strip previously injected `custom/` animations (preserving GLB-native and merged GLTF anims
    // that don't collide with freshly built custom anims).
    scene
        .animations
        .retain(|a| !(a.gltf_anim_idx.is_none() && a.name.starts_with("custom/")));
    scene.anim_by_name.clear();
    for (i, a) in scene.animations.iter().enumerate() {
        scene.anim_by_name.insert(a.name.clone(), i);
    }

    for anim in custom_anims {
        if let Some(compiled) = compile_custom_animation_for_scene(scene, anim) {
            let key = compiled.name.clone();
            if let Some(&existing_idx) = scene.anim_by_name.get(&key) {
                scene.animations[existing_idx] = compiled;
            } else {
                let idx = scene.animations.len();
                scene.anim_by_name.insert(key, idx);
                scene.animations.push(compiled);
            }
        }
    }
}

fn sample_channel_t(ch: &AnimChannel, t: f32) -> Option<Vec3> {
    let ChannelData::Translation(ref vals) = ch.data else { return None; };
    if vals.is_empty() || ch.timestamps.is_empty() {
        return None;
    }
    let (i0, i1, alpha) = find_keyframes(&ch.timestamps, t);
    let step = matches!(ch.interpolation, gltf::animation::Interpolation::Step);
    let cubic = matches!(ch.interpolation, gltf::animation::Interpolation::CubicSpline);
    let (a, b) = if cubic {
        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
    } else {
        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
    };
    Some(if step { a } else { a.lerp(b, alpha) })
}

fn sample_channel_r(ch: &AnimChannel, t: f32) -> Option<Quat> {
    let ChannelData::Rotation(ref vals) = ch.data else { return None; };
    if vals.is_empty() || ch.timestamps.is_empty() {
        return None;
    }
    let (i0, i1, alpha) = find_keyframes(&ch.timestamps, t);
    let step = matches!(ch.interpolation, gltf::animation::Interpolation::Step);
    let cubic = matches!(ch.interpolation, gltf::animation::Interpolation::CubicSpline);
    let (a, b) = if cubic {
        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
    } else {
        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
    };
    Some(if step { a } else { a.slerp(b, alpha) }.normalize())
}

fn compile_custom_animation_for_scene(
    scene: &mut GpuScene,
    anim: &CustomAnimation,
) -> Option<LoadedAnim> {
    let fps = anim.fps.max(1) as f32;
    let total_frames = anim.total_frames.max(2);
    let duration = ((total_frames - 1).max(1) as f32) / fps;

    // Optionally resolve and decode a native base animation so facial/pose overlays
    // authored on top of an idle/run clip play back faithfully as a standalone clip.
    let base_idx = anim
        .base_anim
        .as_deref()
        .filter(|n| !n.starts_with("custom/"))
        .and_then(|n| scene.anim_by_name.get(n).copied());
    if let Some(bi) = base_idx {
        scene.ensure_anim_loaded(bi);
    }

    let base_channels: Vec<AnimChannel> = base_idx
        .and_then(|bi| scene.animations.get(bi))
        .and_then(|a| a.channels.clone())
        .unwrap_or_default();
    let base_dur = base_idx
        .and_then(|bi| scene.animations.get(bi))
        .map(|a| a.duration.max(0.0001))
        .unwrap_or(duration);

    let mut overridden_nodes: BTreeSet<usize> = BTreeSet::new();
    for bone_name in anim.bone_keyframes.keys() {
        if let Some(&nidx) = scene.node_by_name.get(bone_name) {
            overridden_nodes.insert(nidx);
        }
    }

    let mut channels: Vec<AnimChannel> = Vec::new();
    // Preserve non-overridden base channels directly when composing on top of a base clip.
    for ch in &base_channels {
        if !overridden_nodes.contains(&ch.node) {
            channels.push(ch.clone());
        } else if matches!(ch.data, ChannelData::Scale(_)) {
            channels.push(ch.clone());
        }
    }

    // Build sampled frame list (dense enough for Smooth easing & base composition).
    let step = if total_frames > 300 { 2 } else { 1 };
    let mut sample_frames: Vec<i32> = (1..=total_frames).step_by(step).collect();
    if *sample_frames.last().unwrap_or(&1) != total_frames {
        sample_frames.push(total_frames);
    }
    let timestamps: Vec<f32> = sample_frames
        .iter()
        .map(|&f| ((f - 1).max(0) as f32) / fps)
        .collect();

    let interp = if anim.easing == AnimEasing::Step {
        gltf::animation::Interpolation::Step
    } else {
        gltf::animation::Interpolation::Linear
    };

    for (bone_name, track) in &anim.bone_keyframes {
        if track.is_empty() {
            continue;
        }
        let Some(&node_idx) = scene.node_by_name.get(bone_name) else {
            continue;
        };
        let nd = &scene.nodes[node_idx];
        let base_t_ch = base_channels
            .iter()
            .find(|c| c.node == node_idx && matches!(c.data, ChannelData::Translation(_)));
        let base_r_ch = base_channels
            .iter()
            .find(|c| c.node == node_idx && matches!(c.data, ChannelData::Rotation(_)));

        let has_pos = base_t_ch.is_some()
            || track
                .values()
                .any(|d| d.pos_offset[0].abs() > 1e-5 || d.pos_offset[1].abs() > 1e-5 || d.pos_offset[2].abs() > 1e-5);

        let mut rots = Vec::with_capacity(sample_frames.len());
        let mut trans = if has_pos {
            Vec::with_capacity(sample_frames.len())
        } else {
            Vec::new()
        };

        for (&f, &ts) in sample_frames.iter().zip(timestamps.iter()) {
            let d = eval_bone_delta_eased(track, f as f32, anim.easing);
            let t_base = ts % base_dur;
            let br = base_r_ch
                .and_then(|c| sample_channel_r(c, t_base))
                .unwrap_or(nd.base_r);
            let dq = Quat::from_euler(
                EulerRot::XYZ,
                d.rot_deg[0].to_radians(),
                d.rot_deg[1].to_radians(),
                d.rot_deg[2].to_radians(),
            );
            rots.push((br * dq).normalize());

            if has_pos {
                let bt = base_t_ch
                    .and_then(|c| sample_channel_t(c, t_base))
                    .unwrap_or(nd.base_t);
                trans.push(bt + Vec3::from(d.pos_offset));
            }
        }

        channels.push(AnimChannel {
            node: node_idx,
            timestamps: timestamps.clone(),
            interpolation: interp,
            data: ChannelData::Rotation(rots),
        });
        if has_pos {
            channels.push(AnimChannel {
                node: node_idx,
                timestamps: timestamps.clone(),
                interpolation: interp,
                data: ChannelData::Translation(trans),
            });
        }
    }

    let facial_track = if anim.facial_keyframes.is_empty() {
        None
    } else {
        Some((anim.facial_keyframes.clone(), anim.easing, fps))
    };

    if channels.is_empty() && facial_track.is_none() {
        return None;
    }

    Some(LoadedAnim {
        name: anim.clip_name(),
        duration,
        gltf_anim_idx: None,
        channels: Some(channels),
        facial_track,
    })
}

fn find_keyframes(ts: &[f32], t: f32) -> (usize, usize, f32) {
    if ts.len() == 1 || t <= ts[0] {
        return (0, 0, 0.0);
    }
    let last = ts.len() - 1;
    if t >= ts[last] {
        return (last, last, 0.0);
    }
    let idx = ts.partition_point(|&v| v <= t).saturating_sub(1);
    let next = (idx + 1).min(last);
    let dt = (ts[next] - ts[idx]).max(1e-6);
    (idx, next, ((t - ts[idx]) / dt).clamp(0.0, 1.0))
}

unsafe fn upload_skin_texture(
    gl: &glow::Context,
    tex: glow::NativeTexture,
    skin: &SkinData,
    world_mats: &[Mat4],
) {
    let count = skin.joints.len().max(1);
    let mut floats = Vec::with_capacity(count * 16);
    for (k, &node_idx) in skin.joints.iter().enumerate() {
        let m = world_mats[node_idx] * skin.inv_bind[k];
        floats.extend_from_slice(&m.to_cols_array());
    }
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    let bytes = std::slice::from_raw_parts(floats.as_ptr() as *const u8, floats.len() * 4);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA32F as i32,
        4,
        count as i32,
        0,
        glow::RGBA,
        glow::FLOAT,
        Some(bytes),
    );
}

unsafe fn upload_identity_texture(gl: &glow::Context, tex: glow::NativeTexture) {
    let id = Mat4::IDENTITY.to_cols_array();
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    let bytes = std::slice::from_raw_parts(id.as_ptr() as *const u8, 64);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA32F as i32,
        4,
        1,
        0,
        glow::RGBA,
        glow::FLOAT,
        Some(bytes),
    );
}

fn read_gltf_buffers(doc: &Gltf, base_path: &Path) -> Result<Vec<Vec<u8>>, String> {
    let base_dir = base_path.parent().unwrap_or(Path::new("."));
    let mut buffers = Vec::new();
    for buf in doc.buffers() {
        match buf.source() {
            gltf::buffer::Source::Bin => {
                let blob = doc
                    .blob
                    .as_deref()
                    .ok_or_else(|| "GLB missing binary buffer".to_string())?;
                buffers.push(blob.to_vec());
            }
            gltf::buffer::Source::Uri(uri) => {
                let data = std::fs::read(base_dir.join(uri))
                    .map_err(|e| format!("Failed reading buffer {}: {}", uri, e))?;
                buffers.push(data);
            }
        }
    }
    Ok(buffers)
}

fn open_gltf_lenient(path: &Path) -> Result<Gltf, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Failed opening file: {}", e))?;
    let reader = std::io::BufReader::new(file);
    Gltf::from_reader_without_validation(reader).map_err(|e| format!("Failed reading GLB/GLTF: {}", e))
}

fn is_blend_or_layer_material(mat_name: &str) -> bool {
    let lower = mat_name.to_ascii_lowercase();
    lower.contains("_blend") || lower.contains("_layer") || lower.contains("_tintable")
}

/// Source 2 multi-layer/blend/tintable meshes encode blend weight 0 (unpainted Layer 0 default)
/// as `COLOR_0 = (0, 0, 0, 0)` (or `(0, 0, 0, a)` on blend/layer materials) rather than black
/// albedo. Normalize those sentinel values to neutral white `[1, 1, 1, 1]`.
fn normalize_vertex_color0(col: [f32; 4], is_blend_or_layer: bool) -> [f32; 4] {
    let is_black_rgb = col[0] < 0.01 && col[1] < 0.01 && col[2] < 0.01;
    if is_black_rgb && (col[3] < 0.01 || is_blend_or_layer) {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        col
    }
}

fn merge_animations_from_gltf(scene: &mut GpuScene, path: &Path) -> Result<Option<String>, String> {
    let doc = open_gltf_lenient(path)?;
    let buffers = read_gltf_buffers(&doc, path)?;
    let src_names: Vec<String> = doc
        .nodes()
        .map(|n| n.name().unwrap_or("").to_string())
        .collect();

    let mut first_added: Option<String> = None;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("custom");

    for (idx, anim) in doc.animations().enumerate() {
        let base_name = anim
            .name()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("{}_{}", stem, idx));
        let mut channels = Vec::new();
        let mut duration = 0.0_f32;
        for ch in anim.channels() {
            let src_node_idx = ch.target().node().index();
            let target_name = src_names.get(src_node_idx).map(String::as_str).unwrap_or("");
            let Some(&dest_node) = scene.node_by_name.get(target_name) else {
                continue;
            };
            let reader = ch.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let timestamps: Vec<f32> = inputs.collect();
            if let Some(&last_t) = timestamps.last() {
                duration = duration.max(last_t);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let data = match outputs {
                ReadOutputs::Translations(it) => ChannelData::Translation(it.map(Vec3::from).collect()),
                ReadOutputs::Rotations(it) => ChannelData::Rotation(it.into_f32().map(safe_quat).collect()),
                ReadOutputs::Scales(it) => ChannelData::Scale(it.map(Vec3::from).collect()),
                ReadOutputs::MorphTargetWeights(_) => continue,
            };
            channels.push(AnimChannel {
                node: dest_node,
                timestamps,
                interpolation: ch.sampler().interpolation(),
                data,
            });
        }
        if channels.is_empty() {
            continue;
        }
        let unique_name = if scene.anim_by_name.contains_key(&base_name) {
            format!("custom/{}_{}", stem, base_name)
        } else {
            base_name
        };
        if first_added.is_none() {
            first_added = Some(unique_name.clone());
        }
        scene.anim_by_name.insert(unique_name.clone(), scene.animations.len());
        scene.animations.push(LoadedAnim {
            name: unique_name,
            duration,
            gltf_anim_idx: None,
            channels: Some(channels),
            facial_track: None,
        });
    }

    if first_added.is_none() {
        return Err("No matching skeleton bone animations found in that file.".to_string());
    }
    Ok(first_added)
}

fn load_uri_buffers(doc: &Gltf, base_path: &Path) -> Result<Vec<Option<Vec<u8>>>, String> {
    let base_dir = base_path.parent().unwrap_or(Path::new("."));
    let mut uri_buffers = Vec::new();
    for buf in doc.buffers() {
        match buf.source() {
            gltf::buffer::Source::Bin => uri_buffers.push(None),
            gltf::buffer::Source::Uri(uri) => {
                let data = std::fs::read(base_dir.join(uri))
                    .map_err(|e| format!("Failed reading buffer {}: {}", uri, e))?;
                uri_buffers.push(Some(data));
            }
        }
    }
    Ok(uri_buffers)
}

/// Zero-copy direct-slice glTF accessor reader so we NEVER `.collect()` 400K-vertex shared
/// map buffers per primitive (eliminates the 360 GB OOM explosion on massive Source 2 maps!).
struct AccView<'a> {
    data: &'a [u8],
    offset: usize,
    stride: usize,
    count: usize,
    ctype: gltf::accessor::DataType,
    normalized: bool,
}

impl<'a> AccView<'a> {
    fn from_accessor(acc: gltf::Accessor<'_>, src: &'a LazyAnimSource, elem_comps: usize) -> Option<Self> {
        let view = acc.view()?;
        let data = src.buffer_slice(view.buffer().index())?;
        let comp_sz = match acc.data_type() {
            gltf::accessor::DataType::I8 | gltf::accessor::DataType::U8 => 1,
            gltf::accessor::DataType::I16 | gltf::accessor::DataType::U16 => 2,
            gltf::accessor::DataType::U32 | gltf::accessor::DataType::F32 => 4,
        };
        let stride = view.stride().unwrap_or(comp_sz * elem_comps);
        let offset = view.offset().checked_add(acc.offset())?;
        Some(Self {
            data,
            offset,
            stride,
            count: acc.count(),
            ctype: acc.data_type(),
            normalized: acc.normalized(),
        })
    }

    #[inline]
    fn f32_at(&self, base: usize) -> f32 {
        match self.data.get(base..base + 4) {
            Some(b) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            None => 0.0,
        }
    }

    #[inline]
    fn read_vec3(&self, i: usize, default: [f32; 3]) -> [f32; 3] {
        if i >= self.count {
            return default;
        }
        let base = self.offset + i * self.stride;
        if self.ctype == gltf::accessor::DataType::F32 {
            [self.f32_at(base), self.f32_at(base + 4), self.f32_at(base + 8)]
        } else {
            default
        }
    }

    #[inline]
    fn read_vec2(&self, i: usize) -> [f32; 2] {
        if i >= self.count {
            return [0.0, 0.0];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::F32 => [self.f32_at(base), self.f32_at(base + 4)],
            gltf::accessor::DataType::U16 => {
                let u0 = self.data.get(base..base + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0) as f32;
                let u1 = self.data.get(base + 2..base + 4).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0) as f32;
                if self.normalized { [u0 / 65535.0, u1 / 65535.0] } else { [u0, u1] }
            }
            gltf::accessor::DataType::U8 => {
                let u0 = self.data.get(base).copied().unwrap_or(0) as f32;
                let u1 = self.data.get(base + 1).copied().unwrap_or(0) as f32;
                if self.normalized { [u0 / 255.0, u1 / 255.0] } else { [u0, u1] }
            }
            _ => [0.0, 0.0],
        }
    }

    #[inline]
    fn read_color4(&self, i: usize, elem_comps: usize) -> [f32; 4] {
        if i >= self.count {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::F32 => [
                self.f32_at(base),
                self.f32_at(base + 4),
                self.f32_at(base + 8),
                if elem_comps >= 4 { self.f32_at(base + 12) } else { 1.0 },
            ],
            gltf::accessor::DataType::U8 => {
                let d = 255.0_f32;
                let g = |off: usize| self.data.get(base + off).copied().unwrap_or(255) as f32 / d;
                [g(0), g(1), g(2), if elem_comps >= 4 { g(3) } else { 1.0 }]
            }
            gltf::accessor::DataType::U16 => {
                let d = 65535.0_f32;
                let g = |off: usize| {
                    self.data
                        .get(base + off..base + off + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as f32 / d)
                        .unwrap_or(1.0)
                };
                [g(0), g(2), g(4), if elem_comps >= 4 { g(6) } else { 1.0 }]
            }
            _ => [1.0, 1.0, 1.0, 1.0],
        }
    }

    #[inline]
    fn read_joints4(&self, i: usize) -> [f32; 4] {
        if i >= self.count {
            return [0.0; 4];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::U8 => {
                let s = self.data.get(base..base + 4);
                match s {
                    Some(b) => [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32],
                    None => [0.0; 4],
                }
            }
            gltf::accessor::DataType::U16 => {
                let g = |off: usize| {
                    self.data
                        .get(base + off..base + off + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as f32)
                        .unwrap_or(0.0)
                };
                [g(0), g(2), g(4), g(6)]
            }
            _ => [0.0; 4],
        }
    }

    #[inline]
    fn read_weights4(&self, i: usize) -> [f32; 4] {
        if i >= self.count {
            return [1.0, 0.0, 0.0, 0.0];
        }
        let base = self.offset + i * self.stride;
        match self.ctype {
            gltf::accessor::DataType::F32 => [
                self.f32_at(base),
                self.f32_at(base + 4),
                self.f32_at(base + 8),
                self.f32_at(base + 12),
            ],
            gltf::accessor::DataType::U8 => {
                let d = if self.normalized { 255.0 } else { 1.0 };
                match self.data.get(base..base + 4) {
                    Some(b) => [b[0] as f32 / d, b[1] as f32 / d, b[2] as f32 / d, b[3] as f32 / d],
                    None => [1.0, 0.0, 0.0, 0.0],
                }
            }
            gltf::accessor::DataType::U16 => {
                let d = if self.normalized { 65535.0 } else { 1.0 };
                let g = |off: usize| {
                    self.data
                        .get(base + off..base + off + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as f32 / d)
                        .unwrap_or(0.0)
                };
                [g(0), g(2), g(4), g(6)]
            }
            _ => [1.0, 0.0, 0.0, 0.0],
        }
    }
}

fn load_cpu_scene(path: &Path, max_tex_dim: u32, load_animations: bool) -> Result<CpuScene, String> {
    let gltf_doc = open_gltf_lenient(path)?;
    let uri_buffers = load_uri_buffers(&gltf_doc, path)?;
    let total_uri_bytes: usize = uri_buffers
        .iter()
        .filter_map(|b| b.as_ref().map(|v| v.len()))
        .sum();
    let mut anim_source = LazyAnimSource {
        doc: gltf_doc,
        uri_buffers,
    };

    let base_dir = path.parent().unwrap_or(Path::new("."));

    // 1. Collect unique albedo, ORM, and emissive texture jobs (decoded AFTER freeing huge .bin buffers).
    enum TexSrc {
        File(PathBuf),
        Embedded(usize, usize, usize),
    }
    let mut seen_imgs = BTreeSet::new();
    let mut raw_tex_jobs: Vec<(usize, bool, TexSrc)> = Vec::new(); // (img_idx, is_aux, src)
    let mut tex_name_by_idx: HashMap<usize, Option<String>> = HashMap::new();
    let mut queue_img = |img: gltf::Image<'_>, is_aux: bool| {
        let idx = img.index();
        if !seen_imgs.insert(idx) {
            return;
        }
        let (tex_name, src) = match img.source() {
            gltf::image::Source::Uri { uri, .. } => {
                let nm = Path::new(uri)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(ToString::to_string);
                (nm, TexSrc::File(base_dir.join(uri)))
            }
            gltf::image::Source::View { view, .. } => {
                let nm = img.name().map(ToString::to_string);
                let start = view.offset();
                let end = start + view.length();
                (nm, TexSrc::Embedded(view.buffer().index(), start, end))
            }
        };
        tex_name_by_idx.insert(idx, tex_name);
        raw_tex_jobs.push((idx, is_aux, src));
    };
    for mat in anim_source.doc.materials() {
        let pbr = mat.pbr_metallic_roughness();
        if let Some(info) = pbr.base_color_texture() {
            queue_img(info.texture().source(), false);
        }
        if let Some(info) = pbr.metallic_roughness_texture() {
            queue_img(info.texture().source(), true);
        } else if let Some(info) = mat.occlusion_texture() {
            queue_img(info.texture().source(), true);
        }
        if let Some(info) = mat.emissive_texture() {
            queue_img(info.texture().source(), true);
        }
    }

    // 2. Scene graph nodes + ITERATIVE topological order (safe for 30,000+ node maps).
    let node_count = anim_source.doc.nodes().len();
    let mut node_by_name = HashMap::new();
    let mut nodes: Vec<NodeData> = anim_source
        .doc
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            let name = n.name().unwrap_or("").to_string();
            if !name.is_empty() {
                node_by_name.insert(name.clone(), n.index());
            }
            NodeData {
                name,
                parent: None,
                base_t: Vec3::from(t),
                base_r: safe_quat(r),
                base_s: Vec3::from(s),
            }
        })
        .collect();

    for n in anim_source.doc.nodes() {
        for child in n.children() {
            nodes[child.index()].parent = Some(n.index());
        }
    }

    let mut topo_order = Vec::with_capacity(node_count);
    let mut state = vec![0u8; node_count]; // 0=unvisited, 1=pushed, 2=done
    let mut stack: Vec<(usize, bool)> = Vec::new();
    for i in 0..node_count {
        if state[i] != 0 {
            continue;
        }
        stack.push((i, false));
        while let Some((cur, expanded)) = stack.pop() {
            if expanded {
                if state[cur] != 2 {
                    state[cur] = 2;
                    topo_order.push(cur);
                }
                continue;
            }
            if state[cur] != 0 {
                continue;
            }
            state[cur] = 1;
            stack.push((cur, true));
            if let Some(p) = nodes[cur].parent {
                if state[p] == 0 {
                    stack.push((p, false));
                }
            }
        }
    }

    let static_world_mats = evaluate_nodes_raw(&nodes, &topo_order, None, 0.0, None, None);

    // 3. Skins (zero-copy buffer slices).
    let mut skins = Vec::new();
    for skin in anim_source.doc.skins() {
        let reader = skin.reader(|b| anim_source.buffer_slice(b.index()));
        let inv_bind: Vec<Mat4> = reader
            .read_inverse_bind_matrices()
            .map(|iter| iter.map(|m| Mat4::from_cols_array_2d(&m)).collect())
            .unwrap_or_else(|| vec![Mat4::IDENTITY; skin.joints().len()]);
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        skins.push(SkinData { joints, inv_bind });
    }

    // 4. Compact indexed-only mesh extraction + automatic material batching for massive static maps!
    // Count total primitives across nodes so we batch static map geometry (> 256 prims) by material,
    // collapsing e.g. dl_midtown's 30,173 draw calls into ~550 GPU VBOs while preserving per-part
    // granularity on heroes/props!
    let mut total_static_prims = 0usize;
    for node in anim_source.doc.nodes() {
        if node.skin().is_none() {
            if let Some(mesh) = node.mesh() {
                total_static_prims += mesh.primitives().len();
            }
        }
    }
    let batch_static_map = total_static_prims > 256;

    #[derive(Hash, PartialEq, Eq)]
    struct StaticBatchKey {
        img_idx: Option<usize>,
        orm_img_idx: Option<usize>,
        emissive_img_idx: Option<usize>,
        alpha_mode: i32,
        alpha_cutoff_q: u8,
        base_color_q: [u8; 4],
        emissive_q: [u8; 3],
        rough_q: u8,
        metal_q: u8,
    }
    let q8 = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    struct StaticBatch {
        verts: Vec<StaticVertex>,
        indices: Vec<u32>,
        img_idx: Option<usize>,
        orm_img_idx: Option<usize>,
        emissive_img_idx: Option<usize>,
        tex_name: Option<String>,
        mat_name: String,
        base_color: [f32; 4],
        emissive_factor: [f32; 3],
        roughness_factor: f32,
        metallic_factor: f32,
        alpha_mode: i32,
        alpha_cutoff: f32,
    }
    let mut static_batches: HashMap<StaticBatchKey, usize> = HashMap::new();
    let mut batch_list: Vec<StaticBatch> = Vec::new();
    const MAX_VERTS_PER_BATCH: usize = 1_500_000;

    let mut primitives = Vec::new();
    let mut bmin = Vec3::splat(f32::MAX);
    let mut bmax = Vec3::splat(f32::MIN);
    let mut has_bounds = false;

    let mut used_part_ids: HashMap<String, usize> = HashMap::new();
    let mut remap: HashMap<u32, u32> = HashMap::new();

    for node in anim_source.doc.nodes() {
        let Some(mesh) = node.mesh() else {
            continue;
        };
        let node_idx = node.index();
        let node_name = node
            .name()
            .filter(|s| !s.is_empty())
            .or_else(|| mesh.name().filter(|s| !s.is_empty()))
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("mesh_{}", node_idx));
        let skin_idx = node.skin().map(|s| s.index());
        let world_mat = static_world_mats.get(node_idx).copied().unwrap_or(Mat4::IDENTITY);
        let normal_mat = glam::Mat3::from_mat4(world_mat).inverse().transpose();
        let normal_mat_ok = normal_mat.is_finite();

        for (prim_ord, prim) in mesh.primitives().enumerate() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let Some(pos_acc) = prim.get(&gltf::Semantic::Positions) else {
                continue;
            };
            let Some(pos_view) = AccView::from_accessor(pos_acc.clone(), &anim_source, 3) else {
                continue;
            };
            let nrm_view = prim
                .get(&gltf::Semantic::Normals)
                .and_then(|a| AccView::from_accessor(a, &anim_source, 3));
            let uv_view = prim
                .get(&gltf::Semantic::TexCoords(0))
                .and_then(|a| AccView::from_accessor(a, &anim_source, 2));
            let (col_view, col_comps) = match prim.get(&gltf::Semantic::Colors(0)) {
                Some(a) => {
                    let comps = match a.dimensions() {
                        gltf::accessor::Dimensions::Vec3 => 3,
                        gltf::accessor::Dimensions::Vec4 => 4,
                        _ => 4,
                    };
                    (AccView::from_accessor(a, &anim_source, comps), comps)
                }
                None => (None, 4),
            };

            let reader = prim.reader(|b| anim_source.buffer_slice(b.index()));
            let raw_indices: Vec<u32> = reader
                .read_indices()
                .map(|it| it.into_u32().collect())
                .unwrap_or_else(|| (0..pos_view.count as u32).collect());
            if raw_indices.is_empty() {
                continue;
            }

            let mat = prim.material();
            let mat_name = mat
                .name()
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("part_{}", prim_ord));
            let pbr = mat.pbr_metallic_roughness();
            let base_color = pbr.base_color_factor();
            let img_idx = pbr
                .base_color_texture()
                .map(|info| info.texture().source().index());
            let orm_img_idx = pbr
                .metallic_roughness_texture()
                .map(|info| info.texture().source().index())
                .or_else(|| mat.occlusion_texture().map(|info| info.texture().source().index()));
            let emissive_img_idx = mat
                .emissive_texture()
                .map(|info| info.texture().source().index());
            let emissive_factor = mat.emissive_factor();
            let roughness_factor = pbr.roughness_factor();
            let metallic_factor = pbr.metallic_factor();
            let (alpha_mode, alpha_cutoff) = match mat.alpha_mode() {
                gltf::material::AlphaMode::Opaque => (0, 0.5),
                gltf::material::AlphaMode::Mask => (1, mat.alpha_cutoff().unwrap_or(0.5)),
                gltf::material::AlphaMode::Blend => (2, 0.0),
            };
            let tex_name = img_idx.and_then(|i| tex_name_by_idx.get(&i).cloned().flatten());
            let is_blend_or_layer = is_blend_or_layer_material(&mat_name);

            remap.clear();
            if skin_idx.is_some() {
                let j_view = prim
                    .get(&gltf::Semantic::Joints(0))
                    .and_then(|a| AccView::from_accessor(a, &anim_source, 4));
                let w_view = prim
                    .get(&gltf::Semantic::Weights(0))
                    .and_then(|a| AccView::from_accessor(a, &anim_source, 4));

                let mut verts: Vec<Vertex> = Vec::with_capacity(raw_indices.len().min(pos_view.count));
                let mut indices: Vec<u32> = Vec::with_capacity(raw_indices.len());
                for old_i in raw_indices {
                    let new_i = if let Some(&mapped) = remap.get(&old_i) {
                        mapped
                    } else {
                        let oi = old_i as usize;
                        let p_arr = pos_view.read_vec3(oi, [0.0; 3]);
                        let p = Vec3::from(p_arr);
                        bmin = bmin.min(p);
                        bmax = bmax.max(p);
                        has_bounds = true;
                        let n_arr = nrm_view.as_ref().map(|v| v.read_vec3(oi, [0.0, 1.0, 0.0])).unwrap_or([0.0, 1.0, 0.0]);
                        let uv_arr = uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]);
                        let j_arr = j_view.as_ref().map(|v| v.read_joints4(oi)).unwrap_or([0.0; 4]);
                        let w_arr = w_view.as_ref().map(|v| v.read_weights4(oi)).unwrap_or([1.0, 0.0, 0.0, 0.0]);
                        let ni = verts.len() as u32;
                        verts.push(Vertex {
                            pos: p_arr,
                            normal: n_arr,
                            uv: uv_arr,
                            joints: j_arr,
                            weights: w_arr,
                        });
                        remap.insert(old_i, ni);
                        ni
                    };
                    indices.push(new_i);
                }

                let base_id = format!("{}::{}", node_name, mat_name);
                let count = used_part_ids.entry(base_id.clone()).or_insert(0);
                let part_id = if *count == 0 {
                    base_id
                } else {
                    format!("{}#{}", base_id, *count)
                };
                *count += 1;

                primitives.push(CpuPrimitive {
                    vertices: CpuVerts::Skinned(verts),
                    indices,
                    node_idx,
                    is_baked_world: false,
                    skin_idx,
                    img_idx,
                    orm_img_idx,
                    emissive_img_idx,
                    tex_name,
                    part_id,
                    node_name: node_name.clone(),
                    mat_name,
                    base_color,
                    emissive_factor,
                    roughness_factor,
                    metallic_factor,
                    alpha_mode,
                    alpha_cutoff,
                    face_role: FacePrimRole::None,
                    default_hidden: false,
                });
            } else if batch_static_map {
                // Stream compacted static vertices directly into per-material world-baked batch!
                let key = StaticBatchKey {
                    img_idx,
                    orm_img_idx,
                    emissive_img_idx,
                    alpha_mode,
                    alpha_cutoff_q: q8(alpha_cutoff),
                    base_color_q: [
                        q8(base_color[0]),
                        q8(base_color[1]),
                        q8(base_color[2]),
                        q8(base_color[3]),
                    ],
                    emissive_q: [
                        q8(emissive_factor[0]),
                        q8(emissive_factor[1]),
                        q8(emissive_factor[2]),
                    ],
                    rough_q: q8(roughness_factor),
                    metal_q: q8(metallic_factor),
                };
                let b_idx = if let Some(&existing) = static_batches.get(&key) {
                    if batch_list[existing].verts.len() + raw_indices.len().min(pos_view.count) > MAX_VERTS_PER_BATCH {
                        let new_idx = batch_list.len();
                        batch_list.push(StaticBatch {
                            verts: Vec::new(),
                            indices: Vec::new(),
                            img_idx,
                            orm_img_idx,
                            emissive_img_idx,
                            tex_name,
                            mat_name,
                            base_color,
                            emissive_factor,
                            roughness_factor,
                            metallic_factor,
                            alpha_mode,
                            alpha_cutoff,
                        });
                        static_batches.insert(key, new_idx);
                        new_idx
                    } else {
                        existing
                    }
                } else {
                    let new_idx = batch_list.len();
                    batch_list.push(StaticBatch {
                        verts: Vec::new(),
                        indices: Vec::new(),
                        img_idx,
                        orm_img_idx,
                        emissive_img_idx,
                        tex_name,
                        mat_name,
                        base_color,
                        emissive_factor,
                        roughness_factor,
                        metallic_factor,
                        alpha_mode,
                        alpha_cutoff,
                    });
                    static_batches.insert(key, new_idx);
                    new_idx
                };

                let batch = &mut batch_list[b_idx];
                let base_v = batch.verts.len() as u32;
                batch.indices.reserve(raw_indices.len());
                for old_i in raw_indices {
                    let new_i = if let Some(&mapped) = remap.get(&old_i) {
                        mapped
                    } else {
                        let oi = old_i as usize;
                        let p_raw = Vec3::from(pos_view.read_vec3(oi, [0.0; 3]));
                        let p_w = world_mat.transform_point3(p_raw);
                        if p_w.is_finite() {
                            bmin = bmin.min(p_w);
                            bmax = bmax.max(p_w);
                            has_bounds = true;
                        }
                        let n_raw = Vec3::from(nrm_view.as_ref().map(|v| v.read_vec3(oi, [0.0, 1.0, 0.0])).unwrap_or([0.0, 1.0, 0.0]));
                        let n_w = if normal_mat_ok {
                            (normal_mat * n_raw).normalize_or_zero()
                        } else {
                            n_raw
                        };
                        let n_arr = if n_w.length_squared() > 1e-6 { n_w.to_array() } else { [0.0, 1.0, 0.0] };
                        let uv_arr = uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]);
                        let col_arr = normalize_vertex_color0(
                            col_view.as_ref().map(|v| v.read_color4(oi, col_comps)).unwrap_or([1.0, 1.0, 1.0, 1.0]),
                            is_blend_or_layer,
                        );
                        let ni = base_v + (batch.verts.len() as u32 - base_v);
                        batch.verts.push(StaticVertex {
                            pos: p_w.to_array(),
                            normal: n_arr,
                            uv: uv_arr,
                            color: col_arr,
                        });
                        remap.insert(old_i, ni);
                        ni
                    };
                    batch.indices.push(new_i);
                }
            } else {
                // Small static mesh (prop/weapon/small map): compact StaticVertex per part
                let mut verts: Vec<StaticVertex> = Vec::with_capacity(raw_indices.len().min(pos_view.count));
                let mut indices: Vec<u32> = Vec::with_capacity(raw_indices.len());
                for old_i in raw_indices {
                    let new_i = if let Some(&mapped) = remap.get(&old_i) {
                        mapped
                    } else {
                        let oi = old_i as usize;
                        let p_arr = pos_view.read_vec3(oi, [0.0; 3]);
                        let p_w = world_mat.transform_point3(Vec3::from(p_arr));
                        if p_w.is_finite() {
                            bmin = bmin.min(p_w);
                            bmax = bmax.max(p_w);
                            has_bounds = true;
                        }
                        let n_arr = nrm_view.as_ref().map(|v| v.read_vec3(oi, [0.0, 1.0, 0.0])).unwrap_or([0.0, 1.0, 0.0]);
                        let uv_arr = uv_view.as_ref().map(|v| v.read_vec2(oi)).unwrap_or([0.0, 0.0]);
                        let col_arr = normalize_vertex_color0(
                            col_view.as_ref().map(|v| v.read_color4(oi, col_comps)).unwrap_or([1.0, 1.0, 1.0, 1.0]),
                            is_blend_or_layer,
                        );
                        let ni = verts.len() as u32;
                        verts.push(StaticVertex {
                            pos: p_arr,
                            normal: n_arr,
                            uv: uv_arr,
                            color: col_arr,
                        });
                        remap.insert(old_i, ni);
                        ni
                    };
                    indices.push(new_i);
                }

                let base_id = format!("{}::{}", node_name, mat_name);
                let count = used_part_ids.entry(base_id.clone()).or_insert(0);
                let part_id = if *count == 0 {
                    base_id
                } else {
                    format!("{}#{}", base_id, *count)
                };
                *count += 1;

                primitives.push(CpuPrimitive {
                    vertices: CpuVerts::Static(verts),
                    indices,
                    node_idx,
                    is_baked_world: false,
                    skin_idx: None,
                    img_idx,
                    orm_img_idx,
                    emissive_img_idx,
                    tex_name,
                    part_id,
                    node_name: node_name.clone(),
                    mat_name,
                    base_color,
                    emissive_factor,
                    roughness_factor,
                    metallic_factor,
                    alpha_mode,
                    alpha_cutoff,
                    face_role: FacePrimRole::None,
                    default_hidden: false,
                });
            }
        }
    }

    // Flush batched static map buckets into `primitives`
    for (bi, b) in batch_list.into_iter().enumerate() {
        if b.indices.is_empty() || b.verts.is_empty() {
            continue;
        }
        let part_id = format!("map_batch_{}::{}", bi, b.mat_name);
        primitives.push(CpuPrimitive {
            vertices: CpuVerts::Static(b.verts),
            indices: b.indices,
            node_idx: 0,
            is_baked_world: true,
            skin_idx: None,
            img_idx: b.img_idx,
            orm_img_idx: b.orm_img_idx,
            emissive_img_idx: b.emissive_img_idx,
            tex_name: b.tex_name,
            part_id,
            node_name: "map_world".to_string(),
            mat_name: b.mat_name,
            base_color: b.base_color,
            emissive_factor: b.emissive_factor,
            roughness_factor: b.roughness_factor,
            metallic_factor: b.metallic_factor,
            alpha_mode: b.alpha_mode,
            alpha_cutoff: b.alpha_cutoff,
            face_role: FacePrimRole::None,
            default_hidden: false,
        });
    }

    // 5. Fast animation metadata pass (skip retaining huge > 200 MB external .bin files for static maps!).
    let mut animations = Vec::new();
    let mut anim_by_name = HashMap::new();
    let allow_anims = load_animations && total_uri_bytes <= 200 * 1024 * 1024;
    if allow_anims {
        for (idx, anim) in anim_source.doc.animations().enumerate() {
            let name = anim
                .name()
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("animation_{}", idx));
            let mut duration = 0.0_f32;
            for sampler in anim.samplers() {
                let acc = sampler.input();
                if let Some(max_val) = acc.max() {
                    if let Some(d) = max_val
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_f64())
                    {
                        duration = duration.max(d as f32);
                        continue;
                    }
                }
                if acc.count() > 0 {
                    if let Some(view) = acc.view() {
                        if let Some(buf) = anim_source.buffer_slice(view.buffer().index()) {
                            let stride = view.stride().unwrap_or(4);
                            let off = view.offset() + acc.offset() + (acc.count() - 1) * stride;
                            if let Some(bytes) = buf.get(off..off + 4) {
                                let last_t = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                                if last_t.is_finite() {
                                    duration = duration.max(last_t);
                                }
                            }
                        }
                    }
                }
            }
            anim_by_name.insert(name.clone(), animations.len());
            animations.push(LoadedAnim {
                name,
                duration,
                gltf_anim_idx: Some(idx),
                channels: None,
                facial_track: None,
            });
        }
    }

    // Release giant external .bin buffers BEFORE decoding hundreds of PNG textures (cuts peak RAM by > 2 GB!).
    let has_embedded_tex = raw_tex_jobs
        .iter()
        .any(|(_, _, src)| matches!(src, TexSrc::Embedded(_, _, _)));
    let keep_anim_source = allow_anims && !anim_by_name.is_empty();
    if !keep_anim_source && !has_embedded_tex {
        anim_source.uri_buffers.clear();
    }

    // 6. Decode textures with a BOUNDED worker pool (max 6 threads — never spawns 1,115 threads!)
    //    and adaptive VRAM resolution cap for huge multi-hundred-texture city maps.
    let tex_count = raw_tex_jobs.len();
    let (albedo_cap, aux_cap) = if tex_count > 300 {
        (max_tex_dim.min(768), max_tex_dim.min(256))
    } else if tex_count > 80 {
        (max_tex_dim.min(768), max_tex_dim.min(256))
    } else {
        (max_tex_dim, max_tex_dim.min(512))
    };

    let decoded_textures: Vec<CpuTexture> = if raw_tex_jobs.is_empty() {
        Vec::new()
    } else {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next_idx = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 6)
            .min(raw_tex_jobs.len());
        let jobs_ref = &raw_tex_jobs;
        let src_ref = &anim_source;
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let next_ref = &next_idx;
                    scope.spawn(move || -> Vec<CpuTexture> {
                        let mut local = Vec::new();
                        loop {
                            let i = next_ref.fetch_add(1, Ordering::Relaxed);
                            if i >= jobs_ref.len() {
                                break;
                            }
                            let (img_idx, is_aux, ref src) = jobs_ref[i];
                            let cap_dim = if is_aux { aux_cap } else { albedo_cap };
                            let dyn_img = match src {
                                TexSrc::File(p) => image::open(p).ok(),
                                TexSrc::Embedded(bi, start, end) => src_ref
                                    .buffer_slice(*bi)
                                    .and_then(|b| b.get(*start..*end))
                                    .and_then(|slice| image::load_from_memory(slice).ok()),
                            };
                            if let Some(dyn_img) = dyn_img {
                                let im = if dyn_img.width() > cap_dim || dyn_img.height() > cap_dim {
                                    dyn_img.resize(cap_dim, cap_dim, FilterType::Triangle)
                                } else {
                                    dyn_img
                                };
                                let rgba = im.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                local.push(CpuTexture {
                                    img_idx,
                                    w,
                                    h,
                                    rgba: rgba.into_raw(),
                                });
                            }
                        }
                        local
                    })
                })
                .collect();
            let mut all = Vec::with_capacity(raw_tex_jobs.len());
            for h in handles {
                if let Ok(mut v) = h.join() {
                    all.append(&mut v);
                }
            }
            all
        })
    };

    let (bounds_min, bounds_max, bounds_center, bounds_radius) = if has_bounds {
        (
            bmin,
            bmax,
            (bmin + bmax) * 0.5,
            ((bmax - bmin).length() * 0.5).max(0.5),
        )
    } else {
        (
            Vec3::new(-0.5, 0.0, -0.5),
            Vec3::new(0.5, 2.0, 0.5),
            Vec3::new(0.0, 1.0, 0.0),
            1.5,
        )
    };

    // Compute exact bind-pose world & parent rotations for every node so Character-Space
    // sliders, presets, and L/R symmetry work natively on Source 2 skeletons (Haze, Necro, Abrams...).
    let mut rest_world_rot = vec![Quat::IDENTITY; nodes.len()];
    let mut rest_parent_rot = vec![Quat::IDENTITY; nodes.len()];
    for &idx in &topo_order {
        let pq = nodes[idx]
            .parent
            .map(|p| rest_world_rot[p])
            .unwrap_or(Quat::IDENTITY);
        rest_parent_rot[idx] = pq;
        rest_world_rot[idx] = (pq * nodes[idx].base_r).normalize();
    }

    // Detect overlapping alternate bodygroups (e.g. `necro.head_ui_grim`, `chessmaster.chessmaster_hero_picker`)
    // and hide them by default whenever primary non-alt mesh nodes exist in the same model.
    let is_alt_bodygroup_name = |name: &str| -> bool {
        let low = name.to_ascii_lowercase();
        low.ends_with("_hero_picker")
            || low.ends_with("_ui_grim")
            || low.ends_with("_picker")
            || low.ends_with("_lod1")
            || low.ends_with("_lod2")
            || low.contains(".head_ui_")
    };
    let has_non_alt_mesh = primitives.iter().any(|p| !is_alt_bodygroup_name(&p.node_name));
    if has_non_alt_mesh {
        for prim in &mut primitives {
            if is_alt_bodygroup_name(&prim.node_name) {
                prim.default_hidden = true;
            }
        }
    }

    // Calibrate facial rig anchor, primitive roles, and anatomical 3D landmarks directly
    // from each hero's own head/eye/brow geometry (works on Haze, Necro, Chessmaster, Abrams, etc.).
    let mut face_cal = FaceCalibration::default();
    if let Some(&head_node) = node_by_name.get("head") {
        let head_origin = static_world_mats[head_node].transform_point3(Vec3::ZERO);
        face_cal.head_origin = head_origin;
        if let Some(skin0) = skins.first() {
            if let Some(jpos) = skin0.joints.iter().position(|&n| n == head_node) {
                face_cal.head_joint_idx = jpos as i32;
            }
        }
        face_cal.has_full_face_bones = node_by_name.contains_key("brow_mid_L")
            || node_by_name.contains_key("lip_corner_L")
            || node_by_name.contains_key("lid_upper_mid_pivot_L");

        // Resolve eye & jaw joint indices in skin 0 so we verify they actually have skinned vertices!
        // (For example, `necro.glb` defines `jaw_0` in the skeleton with 0 weighted vertices.)
        let eye_joint_idxs: Vec<i32> = skins
            .first()
            .map(|s0| {
                ["eye_0_L", "eye_0_R", "eye_L", "eye_R"]
                    .iter()
                    .filter_map(|nm| node_by_name.get(*nm))
                    .filter_map(|&ni| s0.joints.iter().position(|&j| j == ni).map(|p| p as i32))
                    .collect()
            })
            .unwrap_or_default();
        let jaw_joint_idxs: Vec<i32> = skins
            .first()
            .map(|s0| {
                ["jaw", "jaw_0"]
                    .iter()
                    .filter_map(|nm| node_by_name.get(*nm))
                    .filter_map(|&ni| s0.joints.iter().position(|&j| j == ni).map(|p| p as i32))
                    .collect()
            })
            .unwrap_or_default();

        let hj = face_cal.head_joint_idx;
        let mut weighted_eye_verts = 0usize;
        let mut weighted_jaw_verts = 0usize;

        // Pass 1: Classify every primitive's facial role (`Skin`, `Eyeball`, `BrowsLashes`, `None`).
        // Primitives are already compacted to their own referenced vertices!
        let mut eye_rel_pts: Vec<Vec3> = Vec::new();
        let mut brow_rel_pts: Vec<Vec3> = Vec::new();
        let mut skin_rel_pts: Vec<(Vec3, Vec3)> = Vec::new(); // (rel_pos, normal)

        for prim in &mut primitives {
            if prim.skin_idx != Some(0) || hj < 0 {
                continue;
            }
            let CpuVerts::Skinned(ref verts) = prim.vertices else {
                continue;
            };
            if verts.is_empty() {
                continue;
            }
            // Count weighted eye/jaw verts on visible primitives
            if !prim.default_hidden {
                for v in verts {
                    for k in 0..4 {
                        if v.weights[k] > 0.08 {
                            let ji = (v.joints[k] + 0.5) as i32;
                            if eye_joint_idxs.contains(&ji) {
                                weighted_eye_verts += 1;
                            }
                            if jaw_joint_idxs.contains(&ji) {
                                weighted_jaw_verts += 1;
                            }
                        }
                    }
                }
            }

            let mat_low = prim.mat_name.to_ascii_lowercase();
            let node_low = prim.node_name.to_ascii_lowercase();
            // Rigid accessories, clothing, glasses, outer gear -> NEVER warp with facial skin!
            let is_rigid_accessory = [
                "glass", "goggle", "visor", "hat", "helmet", "scarf", "backpack", "bag",
                "clock", "weapon", "gun", "smoke", "fx", "earring", "clothes", "upper",
                "lower", "board", "piece", "satchel", "collar", "cape",
            ]
            .iter()
            .any(|k| mat_low.contains(k) || node_low.contains(k));
            if is_rigid_accessory {
                prim.face_role = FacePrimRole::None;
                continue;
            }

            // Compute bounding box relative to `head_origin` and head-weight ratio.
            let mut min_p = Vec3::splat(f32::MAX);
            let mut max_p = Vec3::splat(f32::MIN);
            let mut head_weighted_cnt = 0usize;
            for v in verts {
                let rel = Vec3::from(v.pos) - head_origin;
                min_p = min_p.min(rel);
                max_p = max_p.max(rel);
                let mut hw = 0.0_f32;
                for k in 0..4 {
                    if (v.joints[k] + 0.5) as i32 == hj {
                        hw += v.weights[k];
                    }
                }
                if hw >= 0.35 {
                    head_weighted_cnt += 1;
                }
            }

            if mat_low.contains("eye") && !mat_low.contains("brow") && !mat_low.contains("lash") {
                prim.face_role = FacePrimRole::Eyeball;
                if !prim.default_hidden {
                    for v in verts {
                        eye_rel_pts.push(Vec3::from(v.pos) - head_origin);
                    }
                }
            } else if mat_low.contains("eyebrow") || mat_low.contains("brow") || mat_low.contains("lash") {
                prim.face_role = FacePrimRole::BrowsLashes;
                if !prim.default_hidden {
                    for v in verts {
                        brow_rel_pts.push(Vec3::from(v.pos) - head_origin);
                    }
                }
            } else if mat_low.contains("hair") {
                let span_y = max_p.y - min_p.y;
                if min_p.z > 0.04 && span_y < 0.13 && max_p.y < 0.15 && head_weighted_cnt * 2 >= verts.len() {
                    prim.face_role = FacePrimRole::BrowsLashes;
                    if !prim.default_hidden {
                        for v in verts {
                            brow_rel_pts.push(Vec3::from(v.pos) - head_origin);
                        }
                    }
                } else {
                    prim.face_role = FacePrimRole::None;
                }
            } else if (mat_low.contains("head") || mat_low.contains("face") || mat_low.contains("skin"))
                && max_p.z > 0.05
                && head_weighted_cnt > 80
            {
                prim.face_role = FacePrimRole::Skin;
                if !prim.default_hidden {
                    for v in verts {
                        let mut hw = 0.0_f32;
                        for k in 0..4 {
                            if (v.joints[k] + 0.5) as i32 == hj {
                                hw += v.weights[k];
                            }
                        }
                        if hw >= 0.35 {
                            skin_rel_pts.push((Vec3::from(v.pos) - head_origin, Vec3::from(v.normal)));
                        }
                    }
                }
            }
        }

        // Fallback for single-mesh or custom GLBs whose face material doesn't include "head"/"face".
        if skin_rel_pts.is_empty() && hj >= 0 {
            for prim in &mut primitives {
                if prim.skin_idx != Some(0) || prim.face_role != FacePrimRole::None || prim.default_hidden {
                    continue;
                }
                let CpuVerts::Skinned(ref verts) = prim.vertices else {
                    continue;
                };
                let mat_low = prim.mat_name.to_ascii_lowercase();
                if mat_low.contains("glass") || mat_low.contains("hair") || mat_low.contains("weapon") || mat_low.contains("gun") {
                    continue;
                }
                let mut front_head = 0usize;
                for v in verts {
                    let rel = Vec3::from(v.pos) - head_origin;
                    let mut hw = 0.0_f32;
                    for k in 0..4 {
                        if (v.joints[k] + 0.5) as i32 == hj {
                            hw += v.weights[k];
                        }
                    }
                    if hw >= 0.45 && rel.z > 0.05 && rel.y > -0.12 && rel.y < 0.18 {
                        front_head += 1;
                    }
                }
                if front_head > 120 {
                    prim.face_role = FacePrimRole::Skin;
                    for v in verts {
                        let mut hw = 0.0_f32;
                        for k in 0..4 {
                            if (v.joints[k] + 0.5) as i32 == hj {
                                hw += v.weights[k];
                            }
                        }
                        if hw >= 0.35 {
                            skin_rel_pts.push((Vec3::from(v.pos) - head_origin, Vec3::from(v.normal)));
                        }
                    }
                }
            }
        }

        face_cal.has_eye_bones = weighted_eye_verts >= 16;
        face_cal.has_jaw_bone = weighted_jaw_verts >= 16;
        face_cal.has_eyeball_mesh = !eye_rel_pts.is_empty();

        // Pass 2: Geometric 3D landmark auto-detection from `eye_rel_pts`, `brow_rel_pts`, `skin_rel_pts`.
        let mut have_exact_eyes = false;
        if !eye_rel_pts.is_empty() {
            let mut lmin = Vec3::splat(f32::MAX);
            let mut lmax = Vec3::splat(f32::MIN);
            let mut rmin = Vec3::splat(f32::MAX);
            let mut rmax = Vec3::splat(f32::MIN);
            let mut lcnt = 0usize;
            let mut rcnt = 0usize;
            for &p in &eye_rel_pts {
                if p.x > 0.005 {
                    lmin = lmin.min(p);
                    lmax = lmax.max(p);
                    lcnt += 1;
                } else if p.x < -0.005 {
                    rmin = rmin.min(p);
                    rmax = rmax.max(p);
                    rcnt += 1;
                }
            }
            if lcnt >= 8 && rcnt >= 8 {
                let lc = (lmin + lmax) * 0.5;
                let rc = (rmin + rmax) * 0.5;
                let lext = lmax - lmin;
                let rext = rmax - rmin;
                let rad = ((lext.x.max(lext.y).max(lext.z) + rext.x.max(rext.y).max(rext.z)) * 0.25)
                    .clamp(0.014, 0.036);
                face_cal.eye_l = lc;
                face_cal.eye_r = rc;
                face_cal.eye_radius = rad;
                have_exact_eyes = true;
            }
        }
        if !have_exact_eyes {
            if let Some(&ey_idx) = node_by_name.get("eye_0_L").or_else(|| node_by_name.get("eye_L")) {
                let ep = static_world_mats[ey_idx].transform_point3(Vec3::ZERO) - head_origin;
                if ep.x.abs() > 0.015 && ep.x.abs() < 0.14 {
                    face_cal.eye_l = Vec3::new(ep.x.abs(), ep.y, ep.z);
                    face_cal.eye_r = Vec3::new(-ep.x.abs(), ep.y, ep.z);
                    face_cal.eye_radius = 0.021;
                    have_exact_eyes = true;
                }
            }
        }

        if !skin_rel_pts.is_empty() {
            // Find nose tip (max Z along midline |x| < 0.024)
            let nose_y_lo = if have_exact_eyes { face_cal.eye_y() - 0.068 } else { -0.04 };
            let nose_y_hi = if have_exact_eyes { face_cal.eye_y() - 0.006 } else { 0.075 };
            let mut nose = Vec3::new(0.0, 0.01, 0.15);
            let mut best_nz = -1e9_f32;
            for &(p, _) in &skin_rel_pts {
                if p.x.abs() < 0.024 && p.y >= nose_y_lo && p.y <= nose_y_hi && p.z > best_nz {
                    best_nz = p.z;
                    nose = Vec3::new(0.0, p.y, p.z);
                }
            }
            if best_nz > 0.05 {
                face_cal.nose_pos = nose;
                face_cal.face_scale = (nose.z / 0.165).clamp(0.72, 1.45);
                face_cal.front_z = (nose.z * 0.44).max(0.045);
            }

            // If no eyeball mesh/bones existed (e.g. Haze), anchor eyes relative to nose tip & face width.
            if !have_exact_eyes {
                let sc = face_cal.face_scale;
                let ey = nose.y + 0.047 * sc;
                let ex = 0.043 * sc;
                let ez = (nose.z - 0.032 * sc).max(0.06);
                face_cal.eye_l = Vec3::new(ex, ey, ez);
                face_cal.eye_r = Vec3::new(-ex, ey, ez);
                face_cal.eye_radius = (0.019 * sc).clamp(0.015, 0.030);
            }

            // Detect mouth lip-seam Y below nose tip via opposing upper/lower lip normals + vertex density!
            let sc = face_cal.face_scale;
            let expected_my = nose.y - 0.040 * sc;
            let mut best_my = expected_my;
            let mut best_score = -1.0_f32;
            let mut y = nose.y - 0.060 * sc;
            while y <= nose.y - 0.020 * sc {
                let mut up_n = 0u32;
                let mut dn_n = 0u32;
                let mut cnt = 0u32;
                for &(p, n) in &skin_rel_pts {
                    if (p.y - y).abs() < 0.006 * sc && p.x.abs() < 0.024 * sc && p.z > nose.z - 0.065 * sc {
                        cnt += 1;
                        if n.y > 0.25 {
                            up_n += 1;
                        } else if n.y < -0.25 {
                            dn_n += 1;
                        }
                    }
                }
                if cnt > 0 {
                    let prior = (-((y - expected_my) / (0.020 * sc)).powi(2)).exp();
                    let score = (up_n.min(dn_n) as f32 * 3.0 + cnt as f32 * 0.25) * (0.40 + 0.60 * prior);
                    if score > best_score {
                        best_score = score;
                        best_my = y;
                    }
                }
                y += 0.003 * sc;
            }
            let mut mouth_z = nose.z - 0.014 * sc;
            let mut best_mz = -1e9_f32;
            for &(p, _) in &skin_rel_pts {
                if (p.y - best_my).abs() < 0.012 * sc && p.x.abs() < 0.025 * sc && p.z > best_mz {
                    best_mz = p.z;
                }
            }
            if best_mz > 0.04 {
                mouth_z = best_mz;
            }
            face_cal.mouth_pos = Vec3::new(0.0, best_my, mouth_z);

            // Detect chin bottom on midline below mouth.
            let mut chin_y = best_my - 0.048 * sc;
            let mut min_cy = f32::MAX;
            for &(p, _) in &skin_rel_pts {
                if p.x.abs() < 0.025 * sc
                    && p.y < best_my - 0.015 * sc
                    && p.y > best_my - 0.088 * sc
                    && p.z > mouth_z - 0.058 * sc
                    && p.y < min_cy
                {
                    min_cy = p.y;
                }
            }
            if min_cy < best_my - 0.015 * sc {
                chin_y = min_cy;
            }
            face_cal.chin_y = chin_y;

            // Measure cheek/face half-width near mouth level to set natural mouth half-width.
            let mut face_hw = 0.0_f32;
            for &(p, _) in &skin_rel_pts {
                if (p.y - best_my).abs() < 0.022 * sc && p.z > mouth_z - 0.075 * sc {
                    face_hw = face_hw.max(p.x.abs());
                }
            }
            if face_hw > 0.04 {
                face_cal.mouth_half_w = (face_hw * 0.44).clamp(0.028 * sc, 0.050 * sc);
            } else {
                face_cal.mouth_half_w = 0.034 * sc;
            }
        }

        // Eyebrow Y: from actual brow strip mesh when present (e.g. Necro), else anatomically above eye_y.
        let eye_y = face_cal.eye_y();
        if !brow_rel_pts.is_empty() {
            let mut sum_y = 0.0_f32;
            let mut cnt = 0u32;
            for &p in &brow_rel_pts {
                if p.y > eye_y + face_cal.eye_radius * 0.60 {
                    sum_y += p.y;
                    cnt += 1;
                }
            }
            if cnt >= 6 {
                face_cal.brow_y = sum_y / cnt as f32;
            } else {
                face_cal.brow_y = eye_y + (face_cal.eye_radius * 1.15).max(0.022);
            }
        } else {
            face_cal.brow_y = eye_y + (face_cal.eye_radius * 1.15).max(0.022);
        }
    }

    let (map_lights, map_particles) =
        extract_map_lights_and_particles(path, &anim_source.doc, &static_world_mats);

    Ok(CpuScene {
        textures: decoded_textures,
        primitives,
        nodes,
        node_by_name,
        topo_order,
        skins,
        animations,
        anim_by_name,
        anim_source: if keep_anim_source {
            Some(anim_source)
        } else {
            None
        },
        bounds_min,
        bounds_max,
        bounds_center,
        bounds_radius,
        static_world_mats,
        rest_world_rot,
        rest_parent_rot,
        face_cal,
        map_lights,
        map_particles,
    })
}

fn make_map_point_light(name: &str, pos: [f32; 3], color: [f32; 3], intensity: f32, range: f32) -> SceneLight {
    SceneLight {
        name: name.to_string(),
        kind: LightKind::Point,
        enabled: true,
        color,
        intensity,
        pos,
        azimuth_deg: 0.0,
        elevation_deg: 45.0,
        range,
    }
}

fn make_map_emitter(
    name: &str,
    pos: [f32; 3],
    color: [f32; 3],
    scale: f32,
    count: u32,
    speed: f32,
    gravity: f32,
    lifetime: f32,
    spread: f32,
    additive: bool,
) -> ParticleEmitter {
    ParticleEmitter {
        name: name.to_string(),
        vpk_path: None,
        sprite_png: None,
        enabled: true,
        pos,
        color,
        scale,
        count,
        speed,
        gravity,
        lifetime,
        spread,
        additive,
        start_frame: 1,
        end_frame: 100_000,
    }
}

/// Curated programmatic lighting & atmospheric particles for the `dl_hideout` Lobby
/// (matched to the Fortune Teller table, fireplace, ritual candles, and atrium skylight
/// coordinates in Y-up glTF meters). Pure numeric descriptors with zero Valve assets.
fn build_hideout_lobby_fx() -> (Vec<SceneLight>, Vec<ParticleEmitter>) {
    let lights = vec![
        // Cool blue skylight / moon fill from the atrium glass ceiling
        SceneLight {
            name: "Hideout Skylight".to_string(),
            kind: LightKind::Sun,
            enabled: true,
            color: [0.64, 0.80, 0.98],
            intensity: 0.88,
            pos: [-155.0, 5.0, 296.0],
            azimuth_deg: 24.0,
            elevation_deg: 58.0,
            range: 40.0,
        },
        make_map_point_light("Fortune Crystal Ball", [-154.64, -7.25, 285.15], [0.22, 0.95, 0.58], 1.85, 8.0),
        make_map_point_light("Fortune Orb Overhead", [-154.62, -4.50, 285.10], [0.22, 0.86, 0.76], 1.25, 12.0),
        make_map_point_light("Fireplace Fire", [-135.40, -6.40, 285.75], [1.0, 0.55, 0.18], 2.25, 11.5),
        make_map_point_light("Fireplace Hearth Candles", [-135.60, -5.94, 298.50], [1.0, 0.64, 0.24], 1.35, 8.5),
        make_map_point_light("Atrium Warm Chandelier", [-154.59, -1.80, 298.59], [0.98, 0.76, 0.48], 1.85, 17.0),
        make_map_point_light("Atrium Moon Fill", [-154.94, 4.20, 305.00], [0.52, 0.80, 1.0], 1.45, 24.0),
        make_map_point_light("News Sconce", [-161.29, -6.50, 298.14], [1.0, 0.74, 0.48], 1.35, 11.5),
        make_map_point_light("Archway Ritual Candle L", [-162.26, -6.10, 279.81], [0.24, 0.95, 0.72], 1.05, 6.5),
        make_map_point_light("Archway Warm Candle R", [-146.81, -6.10, 279.76], [1.0, 0.68, 0.34], 1.05, 6.5),
        make_map_point_light("Sofa Warm Lamp", [-141.00, -3.50, 293.00], [0.96, 0.78, 0.56], 1.55, 14.0),
        make_map_point_light("West Corridor Lantern", [-176.30, -5.30, 291.00], [0.95, 0.72, 0.48], 1.45, 14.0),
        make_map_point_light("Watch Wing Warm Key", [-142.85, -6.20, 310.99], [0.98, 0.88, 0.76], 1.50, 14.0),
    ];

    let mut particles = vec![
        // Fortune Teller Crystal Ball emerald aura + wispy mist
        make_map_emitter("Fortune Crystal Aura", [-154.66, -7.65, 285.15], [0.22, 0.98, 0.62], 0.22, 34, 0.45, 0.25, 1.4, 0.9, true),
        make_map_emitter("Fortune Wispy Smoke", [-154.60, -8.70, 284.70], [0.45, 0.82, 0.74], 0.36, 22, 0.35, 0.45, 2.2, 0.55, false),
        // Fireplace flames & rising embers
        make_map_emitter("Fireplace Flames", [-135.08, -8.12, 285.76], [1.0, 0.52, 0.14], 0.30, 42, 0.85, 1.35, 1.2, 0.55, true),
        make_map_emitter("Fireplace Sparks", [-135.15, -7.85, 285.76], [1.0, 0.78, 0.32], 0.10, 28, 1.10, 0.90, 1.6, 0.65, true),
        // Atrium floating dust motes in skylight shafts
        make_map_emitter("Atrium Dust Motes", [-155.50, -7.20, 290.00], [0.85, 0.88, 0.96], 0.08, 36, 0.32, 0.08, 3.2, 1.35, true),
    ];

    // Candle flames around Fortune Teller ritual circle & Lobby sconces
    let candle_spots: [[f32; 3]; 13] = [
        [-151.08, -8.08, 285.14],
        [-152.15, -8.08, 287.66],
        [-157.23, -8.08, 287.63],
        [-158.25, -8.08, 285.14],
        [-157.17, -8.08, 282.61],
        [-152.16, -8.08, 282.61],
        [-135.23, -4.22, 283.18],
        [-135.32, -4.22, 288.22],
        [-135.56, -6.36, 298.57],
        [-135.55, -6.36, 303.40],
        [-143.61, -6.70, 282.40],
        [-146.82, -6.12, 279.98],
        [-162.26, -6.12, 279.98],
    ];
    for (ci, pos) in candle_spots.iter().enumerate() {
        particles.push(make_map_emitter(
            &format!("Candle {}", ci + 1),
            *pos,
            [1.0, 0.68, 0.25],
            0.13,
            10,
            0.22,
            0.55,
            0.65,
            0.22,
            true,
        ));
    }

    (lights, particles)
}

fn extract_map_lights_and_particles(
    path: &Path,
    doc: &Gltf,
    world_mats: &[Mat4],
) -> (Vec<SceneLight>, Vec<ParticleEmitter>) {
    let mut lights = Vec::new();
    let mut particles = Vec::new();

    // 1. Check companion `<stem>.map_fx.json` or `<dir>/map_fx.json` exported by extract_vpk.py.
    let mut fx_candidates = Vec::new();
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        fx_candidates.push(path.with_file_name(format!("{}.map_fx.json", stem)));
    }
    fx_candidates.push(path.with_file_name("map_fx.json"));

    let mut has_companion_lights = false;
    for fx_path in fx_candidates {
        if let Ok(txt) = std::fs::read_to_string(&fx_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                if let Some(arr) = val.get("lights").and_then(|v| v.as_array()) {
                    for (idx, item) in arr.iter().enumerate() {
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Map Light")
                            .to_string();
                        let kind = match item.get("kind").and_then(|v| v.as_str()).unwrap_or("point") {
                            "sun" | "directional" => LightKind::Sun,
                            _ => LightKind::Point,
                        };
                        let arr3 = |key: &str, def: [f32; 3]| -> [f32; 3] {
                            item.get(key)
                                .and_then(|v| v.as_array())
                                .filter(|a| a.len() >= 3)
                                .map(|a| [
                                    a[0].as_f64().unwrap_or(def[0] as f64) as f32,
                                    a[1].as_f64().unwrap_or(def[1] as f64) as f32,
                                    a[2].as_f64().unwrap_or(def[2] as f64) as f32,
                                ])
                                .unwrap_or(def)
                        };
                        let pos = arr3("pos", [0.0, 2.0, 0.0]);
                        let dir = Vec3::from(arr3("dir", [0.4, 0.8, 0.4])).normalize_or_zero();
                        let color = arr3("color", [1.0, 0.9, 0.78]);
                        let intensity = item.get("intensity").and_then(|v| v.as_f64()).unwrap_or(1.2) as f32;
                        let range = item.get("range").and_then(|v| v.as_f64()).unwrap_or(8.0) as f32;
                        let (azimuth_deg, elevation_deg) = if dir.length_squared() > 1e-6 {
                            (dir.x.atan2(dir.z).to_degrees(), dir.y.clamp(-1.0, 1.0).asin().to_degrees())
                        } else {
                            (35.0, 50.0)
                        };
                        lights.push(SceneLight {
                            name: format!("{} {}", name, idx + 1),
                            kind,
                            enabled: true,
                            color,
                            intensity: intensity.clamp(0.05, 5.0),
                            pos,
                            azimuth_deg,
                            elevation_deg,
                            range: range.clamp(1.0, 60.0),
                        });
                    }
                    has_companion_lights = !lights.is_empty();
                }
                if let Some(arr) = val.get("particles").and_then(|v| v.as_array()) {
                    for (idx, item) in arr.iter().enumerate() {
                        let name = item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Map FX")
                            .to_string();
                        let arr3 = |key: &str, def: [f32; 3]| -> [f32; 3] {
                            item.get(key)
                                .and_then(|v| v.as_array())
                                .filter(|a| a.len() >= 3)
                                .map(|a| [
                                    a[0].as_f64().unwrap_or(def[0] as f64) as f32,
                                    a[1].as_f64().unwrap_or(def[1] as f64) as f32,
                                    a[2].as_f64().unwrap_or(def[2] as f64) as f32,
                                ])
                                .unwrap_or(def)
                        };
                        let pos = arr3("pos", [0.0, 0.0, 0.0]);
                        let color = arr3("color", [1.0, 0.68, 0.25]);
                        let scale = item.get("scale").and_then(|v| v.as_f64()).unwrap_or(0.16) as f32;
                        let count = item.get("count").and_then(|v| v.as_u64()).unwrap_or(18) as u32;
                        let speed = item.get("speed").and_then(|v| v.as_f64()).unwrap_or(0.45) as f32;
                        let gravity = item.get("gravity").and_then(|v| v.as_f64()).unwrap_or(0.55) as f32;
                        let lifetime = item.get("lifetime").and_then(|v| v.as_f64()).unwrap_or(1.4) as f32;
                        let spread = item.get("spread").and_then(|v| v.as_f64()).unwrap_or(0.45) as f32;
                        let additive = item.get("additive").and_then(|v| v.as_bool()).unwrap_or(true);
                        particles.push(make_map_emitter(
                            &format!("{} {}", name, idx + 1),
                            pos,
                            color,
                            scale,
                            count,
                            speed,
                            gravity,
                            lifetime,
                            spread,
                            additive,
                        ));
                    }
                }
                break;
            }
        }
    }

    // 2. For `dl_hideout` without a companion `.map_fx.json`, supply our curated Lobby lighting & FX.
    if is_hideout_map(path) && !has_companion_lights {
        let (hi_lights, hi_parts) = build_hideout_lobby_fx();
        lights.extend(hi_lights);
        particles.extend(hi_parts);
    }

    // 3. Also read any embedded `KHR_lights_punctual` nodes in the glTF when not already populated.
    if lights.is_empty() {
        if let Ok(root_val) = serde_json::to_value(doc.as_json()) {
            let khr_lights = root_val
                .get("extensions")
                .and_then(|e| e.get("KHR_lights_punctual"))
                .and_then(|k| k.get("lights"))
                .and_then(|l| l.as_array());
            if let (Some(khr_lights), Some(nodes_arr)) = (khr_lights, root_val.get("nodes").and_then(|v| v.as_array())) {
                for (node_idx, nval) in nodes_arr.iter().enumerate() {
                    let Some(l_idx) = nval
                        .get("extensions")
                        .and_then(|e| e.get("KHR_lights_punctual"))
                        .and_then(|k| k.get("light"))
                        .and_then(|v| v.as_u64())
                        .map(|v| v as usize)
                    else {
                        continue;
                    };
                    let Some(ldef) = khr_lights.get(l_idx) else { continue; };
                    let ltype = ldef.get("type").and_then(|v| v.as_str()).unwrap_or("point");
                    let col = ldef
                        .get("color")
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| [
                            a[0].as_f64().unwrap_or(1.0) as f32,
                            a[1].as_f64().unwrap_or(1.0) as f32,
                            a[2].as_f64().unwrap_or(1.0) as f32,
                        ])
                        .unwrap_or([1.0, 0.95, 0.88]);
                    let raw_int = ldef.get("intensity").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                    let intensity = (raw_int / (raw_int + 80.0) * 1.4).max(0.45);
                    let range = ldef.get("range").and_then(|v| v.as_f64()).unwrap_or(12.0) as f32;
                    let wm = world_mats.get(node_idx).copied().unwrap_or(Mat4::IDENTITY);
                    let pos = wm.transform_point3(Vec3::ZERO).to_array();
                    let dir = (-wm.transform_vector3(Vec3::Z)).normalize_or_zero();
                    let kind = if ltype == "directional" {
                        LightKind::Sun
                    } else {
                        LightKind::Point
                    };
                    let lname = nval.get("name").and_then(|v| v.as_str()).unwrap_or("glTF Light");
                    lights.push(SceneLight {
                        name: lname.to_string(),
                        kind,
                        enabled: true,
                        color: col,
                        intensity,
                        pos,
                        azimuth_deg: dir.x.atan2(dir.z).to_degrees(),
                        elevation_deg: dir.y.clamp(-1.0, 1.0).asin().to_degrees(),
                        range: range.clamp(1.0, 80.0),
                    });
                }
            }
        }
    }

    (lights, particles)
}

fn upload_cpu_scene(gl: &glow::Context, cpu: CpuScene) -> Result<GpuScene, String> {
    let mut image_tex_map: HashMap<usize, glow::NativeTexture> = HashMap::new();
    let mut textures: Vec<glow::NativeTexture> = Vec::with_capacity(cpu.textures.len());
    for t in cpu.textures {
        if let Ok(gl_t) = unsafe { create_rgba_texture(gl, t.w as i32, t.h as i32, &t.rgba) } {
            image_tex_map.insert(t.img_idx, gl_t);
            textures.push(gl_t);
        }
    }

    let mut primitives = Vec::with_capacity(cpu.primitives.len());
    for p in cpu.primitives {
        let tex = p.img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let orm_tex = p.orm_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        let emissive_tex = p.emissive_img_idx.and_then(|i| image_tex_map.get(&i).copied());
        if let Ok((vao, vbo, ebo)) = unsafe { upload_primitive(gl, &p.vertices, &p.indices) } {
            primitives.push(GpuPrimitive {
                vao,
                vbo,
                ebo,
                index_count: p.indices.len() as i32,
                node_idx: p.node_idx,
                is_baked_world: p.is_baked_world,
                skin_idx: p.skin_idx,
                tex,
                orm_tex,
                emissive_tex,
                tex_name: p.tex_name,
                part_id: p.part_id,
                node_name: p.node_name,
                mat_name: p.mat_name,
                base_color: p.base_color,
                emissive_factor: p.emissive_factor,
                roughness_factor: p.roughness_factor,
                metallic_factor: p.metallic_factor,
                alpha_mode: p.alpha_mode,
                alpha_cutoff: p.alpha_cutoff,
                face_role: p.face_role,
                default_hidden: p.default_hidden,
            });
        }
    }

    Ok(GpuScene {
        primitives,
        textures,
        nodes: cpu.nodes,
        node_by_name: cpu.node_by_name,
        topo_order: cpu.topo_order,
        skins: cpu.skins,
        animations: cpu.animations,
        anim_by_name: cpu.anim_by_name,
        anim_source: cpu.anim_source,
        bounds_min: cpu.bounds_min,
        bounds_max: cpu.bounds_max,
        bounds_center: cpu.bounds_center,
        bounds_radius: cpu.bounds_radius,
        static_world_mats: cpu.static_world_mats,
        rest_world_rot: cpu.rest_world_rot,
        rest_parent_rot: cpu.rest_parent_rot,
        face_cal: cpu.face_cal,
        map_lights: cpu.map_lights,
        map_particles: cpu.map_particles,
    })
}

unsafe fn upload_primitive(
    gl: &glow::Context,
    vertices: &CpuVerts,
    indices: &[u32],
) -> Result<(glow::NativeVertexArray, glow::NativeBuffer, glow::NativeBuffer), String> {
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    let ebo = gl.create_buffer().map_err(|e| e.to_string())?;

    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    match vertices {
        CpuVerts::Skinned(verts) => {
            let v_bytes = std::slice::from_raw_parts(
                verts.as_ptr() as *const u8,
                std::mem::size_of_val(verts.as_slice()),
            );
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, v_bytes, glow::STATIC_DRAW);
            let stride = std::mem::size_of::<Vertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 24);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 4, glow::FLOAT, false, stride, 32);
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, 48);
            gl.vertex_attrib_4_f32(5, 1.0, 1.0, 1.0, 1.0);
        }
        CpuVerts::Static(verts) => {
            let v_bytes = std::slice::from_raw_parts(
                verts.as_ptr() as *const u8,
                std::mem::size_of_val(verts.as_slice()),
            );
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, v_bytes, glow::STATIC_DRAW);
            let stride = std::mem::size_of::<StaticVertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 24);
            // Locations 3 & 4 stay disabled (unused when u_is_skinned == 0)
            gl.vertex_attrib_4_f32(3, 0.0, 0.0, 0.0, 0.0);
            gl.vertex_attrib_4_f32(4, 1.0, 0.0, 0.0, 0.0);
            gl.enable_vertex_attrib_array(5);
            gl.vertex_attrib_pointer_f32(5, 4, glow::FLOAT, false, stride, 32);
        }
    }

    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
    let i_bytes = std::slice::from_raw_parts(
        indices.as_ptr() as *const u8,
        std::mem::size_of_val(indices),
    );
    gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, i_bytes, glow::STATIC_DRAW);

    gl.bind_vertex_array(None);
    Ok((vao, vbo, ebo))
}

unsafe fn create_rgba_texture(
    gl: &glow::Context,
    w: i32,
    h: i32,
    rgba: &[u8],
) -> Result<glow::NativeTexture, String> {
    let tex = gl.create_texture().map_err(|e| e.to_string())?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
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
    gl.generate_mipmap(glow::TEXTURE_2D);
    Ok(tex)
}

unsafe fn create_grid_vao(gl: &glow::Context) -> Result<(glow::NativeVertexArray, i32), String> {
    let mut pts: Vec<[f32; 3]> = Vec::new();
    let half = 6;
    for i in -half..=half {
        let f = i as f32 * 0.5;
        let extent = half as f32 * 0.5;
        pts.push([f, 0.0, -extent]);
        pts.push([f, 0.0, extent]);
        pts.push([-extent, 0.0, f]);
        pts.push([extent, 0.0, f]);
    }
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let bytes = std::slice::from_raw_parts(pts.as_ptr() as *const u8, pts.len() * 12);
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
    gl.bind_vertex_array(None);
    Ok((vao, pts.len() as i32))
}

unsafe fn create_shadow_disc_vao(gl: &glow::Context) -> Result<(glow::NativeVertexArray, i32), String> {
    let mut pts: Vec<[f32; 3]> = Vec::new();
    pts.push([0.0, 0.002, 0.0]);
    let segs = 32;
    for i in 0..=segs {
        let ang = (i as f32 / segs as f32) * std::f32::consts::TAU;
        pts.push([ang.cos() * 0.85, 0.002, ang.sin() * 0.85]);
    }
    let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
    let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let bytes = std::slice::from_raw_parts(pts.as_ptr() as *const u8, pts.len() * 12);
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 12, 0);
    gl.bind_vertex_array(None);
    Ok((vao, pts.len() as i32))
}

unsafe fn compile_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> Result<glow::NativeProgram, String> {
    let vs = gl.create_shader(glow::VERTEX_SHADER).map_err(|e| e.to_string())?;
    gl.shader_source(vs, vs_src);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        return Err(format!("VS compile error: {}", gl.get_shader_info_log(vs)));
    }
    let fs = gl.create_shader(glow::FRAGMENT_SHADER).map_err(|e| e.to_string())?;
    gl.shader_source(fs, fs_src);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        return Err(format!("FS compile error: {}", gl.get_shader_info_log(fs)));
    }
    let prog = gl.create_program().map_err(|e| e.to_string())?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(prog) {
        return Err(format!("Program link error: {}", gl.get_program_info_log(prog)));
    }
    Ok(prog)
}

const MESH_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_normal;
layout(location = 2) in vec2 a_uv;
layout(location = 3) in vec4 a_joints;
layout(location = 4) in vec4 a_weights;
layout(location = 5) in vec4 a_color;

uniform mat4 u_vp;
uniform mat4 u_model;
uniform int u_is_skinned;
uniform sampler2D u_joint_tex;

// Real-time anatomical GPU facial solver (auto-calibrated per hero: Haze, Necro, Chessmaster, etc.).
// Supports per-primitive roles (0=None/Rigid, 1=Skin, 2=Eyeball rigid sphere, 3=Brows/Lashes),
// TMJ jaw hinge rotation, spherical eyelid wrap, nose protection, and finite-difference normals.
uniform int u_face_active;
uniform int u_face_role;
uniform int u_head_joint;
uniform int u_has_eyeball_mesh;
uniform vec4 u_face_origin;    // xyz = head bind origin, w = face_scale
uniform vec4 u_face_eye;       // x = eye_x, y = eye_y, z = eye_z, w = eye_radius
uniform vec4 u_face_mouth;     // x = mouth_half_w, y = mouth_y, z = mouth_z, w = chin_y
uniform vec4 u_face_brow_nose; // x = brow_y, y = nose_y, z = nose_z, w = front_z
uniform vec4 u_face_a;         // smile_l, smile_r, mouth_open, mouth_pucker
uniform vec4 u_face_b;         // brow_l, brow_r, brow_angry, brow_sad
uniform vec4 u_face_c;         // blink_l, blink_r, eye_wide, squint
uniform vec4 u_face_d;         // cheek_puff, sneer, gaze_x, gaze_y
uniform vec4 u_face_e;         // jaw_shift, mouth_shift, upper_lip_up, lower_lip_dn

out vec3 v_world_pos;
out vec3 v_normal;
out vec2 v_uv;
out vec4 v_color;

mat4 get_joint(int idx) {
    return mat4(
        texelFetch(u_joint_tex, ivec2(0, idx), 0),
        texelFetch(u_joint_tex, ivec2(1, idx), 0),
        texelFetch(u_joint_tex, ivec2(2, idx), 0),
        texelFetch(u_joint_tex, ivec2(3, idx), 0)
    );
}

float g2(vec2 p, vec2 c, vec2 r) {
    vec2 d = (p - c) / max(r, vec2(0.002));
    return exp(-dot(d, d));
}

vec3 rot_eyeball_vec(vec3 v, float gaze_x, float gaze_y) {
    float yaw = gaze_x * 0.42;    // ~24 deg left/right
    float pitch = -gaze_y * 0.34; // ~19 deg up/down
    float cp = cos(pitch), sp = sin(pitch);
    vec3 p1 = vec3(v.x, v.y * cp - v.z * sp, v.y * sp + v.z * cp);
    float cy = cos(yaw), sy = sin(yaw);
    return vec3(p1.x * cy + p1.z * sy, p1.y, -p1.x * sy + p1.z * cy);
}

// Shared brow + eyelid displacement evaluated identically on Skin (role 1) and BrowsLashes (role 3)
// so separate brow/eyelash strips (e.g. Necro) stay locked onto the underlying face skin.
vec3 eval_brow_eyelid_disp(vec3 rel, float sc, float side_blend) {
    float eye_x = u_face_eye.x;
    float eye_y = u_face_eye.y;
    float eye_r = u_face_eye.w;
    float brow_y = u_face_brow_nose.x;
    float nose_y = u_face_brow_nose.y;

    float sx = rel.x >= 0.0 ? 1.0 : -1.0;
    vec2 xy = rel.xy;

    float smile_l = u_face_a.x;
    float smile_r = u_face_a.y;
    float side_smile = mix(smile_r, smile_l, side_blend);
    float duchenne = max(side_smile, 0.0);

    float brow_l = u_face_b.x;
    float brow_r = u_face_b.y;
    float side_brow = mix(brow_r, brow_l, side_blend);
    float brow_angry = u_face_b.z;
    float brow_sad = u_face_b.w;

    float blink_l = u_face_c.x;
    float blink_r = u_face_c.y;
    float side_blink = mix(blink_r, blink_l, side_blend);
    float eye_wide = u_face_c.z;
    float squint = u_face_c.w;

    // Keep nose bridge crisp and unaffected by adjacent brow/lid muscles
    float nose_prot = 1.0 - 0.80 * g2(xy, vec2(0.0, nose_y + 0.010 * sc), vec2(0.016 * sc, 0.022 * sc));

    vec3 d = vec3(0.0);

    // 1. Eyebrows (inner glabella, mid arch, outer tail)
    float eff_brow = side_brow + eye_wide * 0.14;
    if (abs(eff_brow) > 0.001 || brow_angry > 0.001 || brow_sad > 0.001) {
        float w_brow = g2(xy, vec2(sx * eye_x, brow_y), vec2(0.032 * sc, 0.018 * sc));
        d.y += eff_brow * 0.0125 * sc * w_brow;
        d.z += max(eff_brow, 0.0) * 0.0032 * sc * w_brow;

        float w_inner = g2(xy, vec2(sx * (eye_x * 0.48), brow_y - 0.003 * sc), vec2(0.022 * sc, 0.017 * sc));
        float w_outer = g2(xy, vec2(sx * (eye_x * 1.38), brow_y), vec2(0.023 * sc, 0.017 * sc));
        d.y += (-brow_angry * 0.0135 + brow_sad * 0.0120) * sc * w_inner;
        d.x -= sx * brow_angry * 0.0055 * sc * w_inner;
        d.z += brow_angry * 0.0045 * sc * w_inner;
        d.y += (brow_angry * 0.0045 - brow_sad * 0.0085) * sc * w_outer;
    }

    // 2. Spherical Eyelids (Blink L/R, Eye Wide, Squint + subtle Duchenne smile synergy)
    float eff_squint = clamp(squint + duchenne * 0.18, 0.0, 1.25);
    float hood = brow_angry * 0.14;
    if (side_blink > 0.001 || eye_wide > 0.001 || eff_squint > 0.001 || hood > 0.001) {
        float upper_split = smoothstep(eye_y - 0.003 * sc, eye_y + 0.005 * sc, rel.y);
        float lower_split = smoothstep(eye_y + 0.003 * sc, eye_y - 0.005 * sc, rel.y);
        float eye_span_x = max(eye_r * 1.18, 0.022 * sc);
        float lid_span_y = max(eye_r * 0.68, 0.013 * sc);

        float w_ulid = g2(xy, vec2(sx * eye_x, eye_y + eye_r * 0.46), vec2(eye_span_x, lid_span_y)) * upper_split;
        float w_llid = g2(xy, vec2(sx * eye_x, eye_y - eye_r * 0.46), vec2(eye_span_x, lid_span_y)) * lower_split;

        // Upper lid glides DOWN and slightly FORWARD over eyeball sphere curvature (no flat collapse!)
        float ulid_drop = side_blink * (eye_r * 0.72) + hood * (eye_r * 0.22) - eye_wide * (eye_r * 0.36);
        d.y -= ulid_drop * w_ulid;
        d.z += side_blink * (eye_r * 0.24) * w_ulid;

        // Lower lid rises subtly on blink/squint and opens softly on eye_wide
        float llid_lift = side_blink * (eye_r * 0.18) + eff_squint * (eye_r * 0.38) - eye_wide * (eye_r * 0.16);
        d.y += llid_lift * w_llid;
        d.z += (side_blink * 0.002 + eff_squint * 0.003) * sc * w_llid;
    }

    return d * nose_prot;
}

vec3 compute_face_deform(vec3 pos, int role) {
    if (u_face_active == 0 || u_is_skinned == 0 || u_head_joint < 0 || role == 0) {
        return vec3(0.0);
    }

    float sc = max(u_face_origin.w, 0.55);
    vec3 rel = pos - u_face_origin.xyz;

    // Role 2: Separate Eyeball mesh (e.g. Chessmaster's `chessmaster_eyes` without eye bones).
    // Performs exact 3D RIGID spherical rotation around each eyeball's measured center!
    if (role == 2) {
        float gaze_x = u_face_d.z;
        float gaze_y = u_face_d.w;
        if (abs(gaze_x) < 0.001 && abs(gaze_y) < 0.001) {
            return vec3(0.0);
        }
        float sx = rel.x >= 0.0 ? 1.0 : -1.0;
        vec3 eye_c = vec3(sx * u_face_eye.x, u_face_eye.y, u_face_eye.z);
        vec3 v = rel - eye_c;
        return rot_eyeball_vec(v, gaze_x, gaze_y) - v;
    }

    float head_w = 0.0;
    if (int(a_joints.x + 0.5) == u_head_joint) head_w += a_weights.x;
    if (int(a_joints.y + 0.5) == u_head_joint) head_w += a_weights.y;
    if (int(a_joints.z + 0.5) == u_head_joint) head_w += a_weights.z;
    if (int(a_joints.w + 0.5) == u_head_joint) head_w += a_weights.w;
    if (head_w < 0.25) {
        return vec3(0.0);
    }

    float eye_x = u_face_eye.x;
    float eye_y = u_face_eye.y;
    float eye_r = u_face_eye.w;
    float mouth_hw = u_face_mouth.x;
    float mouth_y = u_face_mouth.y;
    float mouth_z = u_face_mouth.z;
    float chin_y = u_face_mouth.w;
    float brow_y = u_face_brow_nose.x;
    float nose_y = u_face_brow_nose.y;
    float front_z = u_face_brow_nose.w;

    float face_mask = smoothstep(0.30, 0.78, head_w)
        * smoothstep(front_z * 0.45, front_z, rel.z)
        * smoothstep(brow_y + 0.068 * sc, brow_y + 0.022 * sc, rel.y)
        * smoothstep(chin_y - 0.032 * sc, chin_y + 0.006 * sc, rel.y)
        * smoothstep(0.118 * sc, 0.078 * sc, abs(rel.x));
    if (face_mask < 0.001) {
        return vec3(0.0);
    }

    // Smooth blend across X=0 so asymmetric L/R poses never create a vertical crease down the nose/lip center.
    float side_blend = smoothstep(-0.010 * sc, 0.010 * sc, rel.x);

    // Role 3: Separate eyebrow & eyelash strips (e.g. Necro `necro.head[1]`).
    if (role == 3) {
        return eval_brow_eyelid_disp(rel, sc, side_blend) * face_mask;
    }

    // Role 1: Full anatomical facial skin deformation.
    vec2 xy = rel.xy;
    float sx = rel.x >= 0.0 ? 1.0 : -1.0;

    float smile_l = u_face_a.x;
    float smile_r = u_face_a.y;
    float side_smile = mix(smile_r, smile_l, side_blend);
    float duchenne = max(side_smile, 0.0);
    float mouth_open = u_face_a.z;
    float pucker = u_face_a.w;

    float cheek_puff = u_face_d.x;
    float sneer = u_face_d.y;
    float gaze_x = u_face_d.z;
    float gaze_y = u_face_d.w;

    float jaw_shift = u_face_e.x;
    float mouth_shift = u_face_e.y;
    float upper_lip_up = u_face_e.z;
    float lower_lip_dn = u_face_e.w;

    // Nose-bridge protection keeps the nose solid and sculpted during smiles, yawns, and brow moves.
    float nose_prot = 1.0 - 0.84 * g2(xy, vec2(0.0, nose_y), vec2(0.017 * sc, 0.020 * sc));

    vec3 d = eval_brow_eyelid_disp(rel, sc, side_blend);

    // 1. Anatomical TMJ Jaw Hinge (rotates lower jaw cleanly around pivot behind the ear/cheek)
    if (mouth_open > 0.001 || abs(jaw_shift) > 0.001) {
        float below_lip = smoothstep(mouth_y + 0.003 * sc, mouth_y - 0.012 * sc, rel.y);
        float jaw_x = smoothstep(0.095 * sc, 0.048 * sc, abs(rel.x));
        float w_jaw = below_lip * jaw_x;
        if (mouth_open > 0.001) {
            vec3 jaw_piv = vec3(0.0, eye_y - 0.028 * sc, mouth_z - 0.085 * sc);
            float ang = mouth_open * 0.34; // ~19.5 deg natural jaw opening arc
            float ca = cos(ang), sa = sin(ang);
            vec3 v = rel - jaw_piv;
            vec3 v_rot = vec3(v.x, v.y * ca - v.z * sa, v.y * sa + v.z * ca);
            d += (v_rot - v) * w_jaw;
            // Subtle cheek thinning for volume conservation + tiny upper-lip clearance
            d.x -= sx * mouth_open * 0.0035 * sc * g2(xy, vec2(sx * (mouth_hw + 0.015 * sc), mouth_y + 0.010 * sc), vec2(0.025 * sc, 0.026 * sc));
            float w_ulip = g2(xy, vec2(0.0, mouth_y + 0.010 * sc), vec2(mouth_hw * 0.85, 0.011 * sc))
                * smoothstep(mouth_y - 0.002 * sc, mouth_y + 0.005 * sc, rel.y) * nose_prot;
            d.y += mouth_open * 0.0035 * sc * w_ulip;
        }
        if (abs(jaw_shift) > 0.001) {
            d.x += jaw_shift * 0.011 * sc * w_jaw;
        }
    }

    // 2. Curved Smile / Frown & Zygomatic Cheek Lift (independent L/R!)
    if (abs(side_smile) > 0.001) {
        float w_corner = g2(xy, vec2(sx * mouth_hw, mouth_y), vec2(0.024 * sc, 0.020 * sc)) * nose_prot;
        // Corners wrap smoothly BACK along the curved dental arch instead of floating forward
        d.y += side_smile * 0.0125 * sc * w_corner;
        d.x += sx * side_smile * 0.0065 * sc * w_corner;
        d.z -= side_smile * 0.0072 * sc * w_corner;

        // Natural zygomatic / cheek apple lift on positive smile
        float w_cheek = g2(xy, vec2(sx * (mouth_hw + 0.016 * sc), mouth_y + 0.030 * sc), vec2(0.030 * sc, 0.025 * sc)) * nose_prot;
        d.y += duchenne * 0.0070 * sc * w_cheek;
        d.z += duchenne * 0.0048 * sc * w_cheek;
    }

    // 3. Mouth Pucker / Wide Stretch & Horizontal Shift
    if (abs(pucker) > 0.001 || abs(mouth_shift) > 0.001) {
        float w_lips = g2(xy, vec2(0.0, mouth_y), vec2(mouth_hw * 1.25, 0.022 * sc)) * nose_prot;
        d.x -= rel.x * pucker * 0.24 * w_lips;
        d.z += pucker * 0.0115 * sc * w_lips;
        d.x += mouth_shift * 0.0095 * sc * w_lips;
    }

    // 4. Independent Upper Lip Raise / Lower Lip Drop (lip curl & speech visemes)
    if (abs(upper_lip_up) > 0.001) {
        float w_ul = g2(xy, vec2(0.0, mouth_y + 0.009 * sc), vec2(mouth_hw * 0.88, 0.012 * sc))
            * smoothstep(mouth_y - 0.002 * sc, mouth_y + 0.004 * sc, rel.y) * nose_prot;
        d.y += upper_lip_up * 0.0085 * sc * w_ul;
        d.z += max(upper_lip_up, 0.0) * 0.0035 * sc * w_ul;
    }
    if (abs(lower_lip_dn) > 0.001) {
        float w_ll = g2(xy, vec2(0.0, mouth_y - 0.009 * sc), vec2(mouth_hw * 0.88, 0.013 * sc))
            * smoothstep(mouth_y + 0.002 * sc, mouth_y - 0.004 * sc, rel.y);
        d.y -= lower_lip_dn * 0.0095 * sc * w_ll;
        d.z += max(lower_lip_dn, 0.0) * 0.0040 * sc * w_ll;
    }

    // 5. Cheek Puff & Sneer (nostril / upper-lip snarl)
    if (abs(cheek_puff) > 0.001) {
        float w_ch = g2(xy, vec2(sx * (mouth_hw + 0.019 * sc), mouth_y + 0.024 * sc), vec2(0.030 * sc, 0.028 * sc)) * nose_prot;
        d.x += sx * cheek_puff * 0.0115 * sc * w_ch;
        d.z += cheek_puff * 0.0095 * sc * w_ch;
    }
    if (sneer > 0.001) {
        float sn_y = mix(mouth_y, nose_y, 0.52);
        float w_sn = g2(xy, vec2(sx * 0.019 * sc, sn_y), vec2(0.020 * sc, 0.016 * sc));
        d.y += sneer * 0.0095 * sc * w_sn;
        d.x += sx * sneer * 0.0022 * sc * w_sn;
        d.z += sneer * 0.0042 * sc * w_sn;
    }

    // 6. Fallback painted-eye gaze shift ONLY on heroes with no eye bones & no separate eyeball mesh (e.g. Haze)
    // (When an Eyeball mesh exists, Role 2 rotates the actual 3D eyeballs cleanly!)
    if ((abs(gaze_x) > 0.001 || abs(gaze_y) > 0.001) && u_has_eyeball_mesh == 0) {
        float w_eye = g2(xy, vec2(sx * eye_x, eye_y), vec2(eye_r * 0.88, eye_r * 0.65));
        d.x += gaze_x * 0.0070 * sc * w_eye;
        d.y += gaze_y * 0.0052 * sc * w_eye;
    }

    return d * face_mask;
}

void main() {
    vec3 base_disp = compute_face_deform(a_pos, u_face_role);
    vec3 local_pos = a_pos + base_disp;
    vec3 local_nrm = a_normal;

    if (u_face_active != 0 && u_is_skinned != 0 && u_head_joint >= 0) {
        if (u_face_role == 2 && (abs(u_face_d.z) > 0.001 || abs(u_face_d.w) > 0.001)) {
            local_nrm = rot_eyeball_vec(a_normal, u_face_d.z, u_face_d.w);
        } else if (u_face_role == 1 && dot(base_disp, base_disp) > 1e-10) {
            // Finite-difference tangent normal recomputation for sculpted, natural facial lighting!
            vec3 n0 = normalize(a_normal);
            vec3 up = abs(n0.y) < 0.9 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
            vec3 t1 = normalize(cross(up, n0));
            vec3 t2 = normalize(cross(n0, t1));
            float eps = 0.003;
            vec3 p1 = (a_pos + t1 * eps) + compute_face_deform(a_pos + t1 * eps, u_face_role);
            vec3 p2 = (a_pos + t2 * eps) + compute_face_deform(a_pos + t2 * eps, u_face_role);
            vec3 dn = cross(p1 - local_pos, p2 - local_pos);
            if (dot(dn, dn) > 1e-12) {
                vec3 nn = normalize(dn);
                if (dot(nn, n0) < 0.0) nn = -nn;
                local_nrm = normalize(mix(n0, nn, 0.85));
            }
        }
    }

    mat4 skin_mat = u_model;
    if (u_is_skinned == 1) {
        float wsum = a_weights.x + a_weights.y + a_weights.z + a_weights.w;
        vec4 w = wsum > 0.0001 ? a_weights / wsum : vec4(1.0, 0.0, 0.0, 0.0);
        skin_mat =
            w.x * get_joint(int(a_joints.x)) +
            w.y * get_joint(int(a_joints.y)) +
            w.z * get_joint(int(a_joints.z)) +
            w.w * get_joint(int(a_joints.w));
    }
    vec4 world_pos = skin_mat * vec4(local_pos, 1.0);
    v_world_pos = world_pos.xyz;
    v_normal = normalize(mat3(skin_mat) * local_nrm);
    v_uv = a_uv;
    v_color = a_color;
    gl_Position = u_vp * world_pos;
}
"#;

const MESH_FS: &str = r#"#version 330 core
in vec3 v_world_pos;
in vec3 v_normal;
in vec2 v_uv;
in vec4 v_color;

uniform sampler2D u_albedo;
uniform sampler2D u_orm_tex;      // R = Baked AO, G = Roughness, B = Metallic
uniform sampler2D u_emissive_tex; // Emissive glow (eyes, magic jars, accents)
uniform vec4 u_base_color;
uniform vec4 u_mat_pbr;           // x = roughness_factor, y = metallic_factor, z = alpha_mode, w = alpha_cutoff
uniform vec3 u_emissive_factor;
uniform vec3 u_cam_pos;
uniform int u_mode;

uniform int u_use_custom_lights;
uniform float u_ambient;
uniform int u_light_count;
uniform vec4 u_light_pos_dir[40];
uniform vec4 u_light_col_int[40];

// Valve / Deadlock stylized NPR global parameters (u_mode == 4)
uniform vec4 u_dl_shadow_tint;    // rgb = cool shadow tint, a = ramp_softness
uniform vec4 u_dl_params;         // x = rim_intensity, y = spec_cutoff, z = outline_strength, w = bloom

out vec4 frag_color;

vec3 agx_tonemap(vec3 x) {
    // Troy Sobotka AgX analytical curve — smooth highlight desaturation (Source 2 / Deadlock look)
    const mat3 agx_mat = mat3(
        0.842479062253094, 0.0423282422610123, 0.0423756549057051,
        0.0784335999999992, 0.878468636469772, 0.0784336,
        0.0792237451477643, 0.0791661274605434, 0.879142973793104
    );
    const mat3 agx_mat_inv = mat3(
        1.19687900512017, -0.0528968517574562, -0.0529716355144438,
        -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
        -0.0990297440797205, -0.0989611768448433, 1.15107367264116
    );
    vec3 val = agx_mat * max(x, vec3(1e-6));
    val = clamp((log2(val) + 12.47393) / 16.5, 0.0, 1.0);
    vec3 x2 = val * val;
    vec3 x4 = x2 * x2;
    val = 15.5 * x4 * x2
        - 40.14 * x4 * val
        + 31.96 * x4
        - 6.868 * x2 * val
        + 0.4298 * x2
        + 0.1191 * val
        - 0.00232;
    return clamp(agx_mat_inv * val, 0.0, 1.0);
}

void main() {
    vec4 albedo_tex = texture(u_albedo, v_uv);
    float tex_alpha = albedo_tex.a * u_base_color.a;
    // Alpha mask discard (e.g. Haze headsmoke, hair cards) & alpha blend (glasses, lace, jars)
    if (u_mat_pbr.z > 0.5 && u_mat_pbr.z < 1.5 && tex_alpha < u_mat_pbr.w) {
        discard;
    }
    float out_alpha = (u_mat_pbr.z > 1.5) ? tex_alpha : 1.0;
    // glTF 2.0: baseColorTexture is sRGB while baseColorFactor & COLOR_0 are linear
    vec3 lin_factor = max(u_base_color.rgb * v_color.rgb, vec3(0.0));
    vec3 srgb_factor = pow(lin_factor, vec3(1.0 / 2.2));
    vec3 albedo = albedo_tex.rgb * srgb_factor;

    if (u_mode == 0) {
        frag_color = vec4(albedo, out_alpha);
        return;
    }

    vec3 n = normalize(v_normal);
    vec3 v = normalize(u_cam_pos - v_world_pos);

    // Mode 4: Authentic Valve / Deadlock Illustrated NPR Look
    // (Half-Lambert^2 + Soft Cel Ramp + Cool/Warm Shadow Tint + Directional Fresnel Rim
    //  + Stylized Specular Cutoff + Baked ORM AO + Emissive + Tinted Outline + AgX)
    if (u_mode == 4) {
        vec3 lin_albedo = pow(max(albedo_tex.rgb, vec3(0.0)), vec3(2.2)) * lin_factor;
        vec3 orm = texture(u_orm_tex, v_uv).rgb;
        float ao = mix(1.0, orm.r, 0.85);
        float metallic = clamp(orm.b * u_mat_pbr.y, 0.0, 1.0);
        float raw_rough = clamp(orm.g * u_mat_pbr.x, 0.05, 1.0);
        // Deadlock roughness simplification: matte & painterly on cloth/skin (0.58..0.90), crisper on metal/eyes (0.24..0.46)
        float rough = mix(mix(0.58, 0.90, raw_rough), mix(0.24, 0.46, raw_rough), metallic);

        vec3 shadow_col = pow(max(u_dl_shadow_tint.rgb, vec3(0.02)), vec3(2.2));
        float ramp_soft = clamp(u_dl_shadow_tint.a, 0.05, 0.90);
        float rim_int = u_dl_params.x;
        float spec_cut = clamp(u_dl_params.y, 0.05, 0.95);
        float outline_str = clamp(u_dl_params.z, 0.0, 1.0);

        float ramp_lo = clamp(0.45 - ramp_soft * 0.5, 0.02, 0.44);
        float ramp_hi = clamp(0.45 + ramp_soft * 0.5, 0.46, 0.98);

        vec3 diffuse_tint = vec3(0.0);
        vec3 spec_acc = vec3(0.0);
        vec3 rim_dir = normalize(vec3(-0.22, 0.68, -0.78));
        vec3 rim_tint = vec3(0.76, 0.88, 1.0);

        float spec_pow = mix(10.0, 44.0, 1.0 - rough);
        vec3 spec_col = mix(vec3(1.0, 0.96, 0.88), lin_albedo, metallic * 0.72);
        float spec_energy = mix(0.18, 0.62, metallic) * (1.15 - rough * 0.72);

        if (u_use_custom_lights == 1) {
            bool set_rim = false;
            diffuse_tint += shadow_col * max(u_ambient * 0.85, 0.22);
            for (int i = 0; i < 40; ++i) {
                if (i >= u_light_count) break;
                vec4 pd = u_light_pos_dir[i];
                vec4 ci = u_light_col_int[i];
                vec3 lcol = ci.rgb * ci.a;
                vec3 ldir;
                float atten = 1.0;
                if (pd.w <= 0.0) {
                    ldir = normalize(pd.xyz);
                } else {
                    vec3 diff = pd.xyz - v_world_pos;
                    float dist = length(diff);
                    ldir = dist > 0.0001 ? diff / dist : vec3(0.0, 1.0, 0.0);
                    float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                    atten = ratio * ratio;
                }
                if (!set_rim) {
                    rim_dir = normalize(vec3(-ldir.x * 0.65, 0.72, -ldir.z * 0.65));
                    set_rim = true;
                }
                float hl = pow(dot(n, ldir) * 0.5 + 0.5, 2.0);
                float ramp = smoothstep(ramp_lo, ramp_hi, hl);
                if (pd.w <= 0.0) {
                    diffuse_tint += mix(shadow_col * 0.45, lcol, ramp);
                } else {
                    diffuse_tint += lcol * ramp * atten * 0.72;
                }
                vec3 h = normalize(ldir + v);
                float raw_sp = pow(max(dot(n, h), 0.0), spec_pow);
                float sp_band = smoothstep(spec_cut, min(spec_cut + 0.22, 1.0), raw_sp);
                spec_acc += lcol * spec_col * sp_band * spec_energy * ao * ramp * atten;
            }
        } else {
            vec3 key_dir = normalize(vec3(0.55, 0.80, 0.68));
            vec3 key_col = vec3(1.22, 1.10, 0.94); // Warm illustrated key
            vec3 fill_dir = normalize(vec3(-0.72, 0.35, 0.35));

            float hl = pow(dot(n, key_dir) * 0.5 + 0.5, 2.0);
            float light_ramp = smoothstep(ramp_lo, ramp_hi, hl);
            diffuse_tint = mix(shadow_col, key_col, light_ramp);

            // Soft cool skylight fill on shadowed side for rich painterly volume
            float fill_hl = pow(dot(n, fill_dir) * 0.5 + 0.5, 2.0);
            diffuse_tint += vec3(0.16, 0.21, 0.31) * smoothstep(0.32, 0.85, fill_hl) * (1.0 - light_ramp * 0.65);

            vec3 h = normalize(key_dir + v);
            float raw_sp = pow(max(dot(n, h), 0.0), spec_pow);
            float sp_band = smoothstep(spec_cut, min(spec_cut + 0.22, 1.0), raw_sp);
            spec_acc = key_col * spec_col * sp_band * spec_energy * ao * light_ramp;
        }

        // Hemisphere ambient & painted AO tinting (tints creases gently toward cool shadow tone)
        vec3 hemi = mix(shadow_col * 0.35, vec3(0.21, 0.24, 0.30), n.y * 0.5 + 0.5);
        vec3 ao_tint = mix(shadow_col * 0.85 + vec3(0.08), vec3(1.0), ao);

        // Directional Rim Light (Fresnel * directional back/top mask * AO)
        float fresnel = pow(1.0 - max(dot(n, v), 0.0), 3.6);
        float rim_back = smoothstep(0.10, 0.80, dot(n, rim_dir));
        float rim_up = smoothstep(0.15, 0.85, max(n.y, 0.0)) * 0.55;
        float rim_mask = max(rim_back, rim_up) * ao;
        vec3 rim_col = mix(rim_tint, lin_albedo * 1.15 + vec3(0.24), 0.22);
        vec3 rim = fresnel * rim_mask * rim_col * rim_int * (1.25 - rough * 0.55);

        // Emissive glow (glowing eyes, magic jars, runes)
        vec3 emissive = pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * u_emissive_factor * 1.55;

        vec3 lit = lin_albedo * (diffuse_tint + hemi) * ao_tint + spec_acc + rim + emissive;

        // Subtle dark-albedo selective silhouette contour (never harsh thick black!)
        if (outline_str > 0.005 && u_mat_pbr.z < 1.5) {
            float ndotv = clamp(dot(n, v), 0.0, 1.0);
            float curv = clamp(length(fwidth(n)) * 2.0, 0.0, 1.0);
            float sil = smoothstep(0.75, 0.91, 1.0 - ndotv) * (0.40 + 0.60 * curv);
            sil *= (1.0 - clamp(length(rim) * 1.35 + length(emissive), 0.0, 0.92));
            vec3 ink = lin_albedo * mix(shadow_col, vec3(0.14, 0.13, 0.19), 0.50) * 0.42;
            lit = mix(lit, ink, sil * outline_str * 0.78);
        }

        frag_color = vec4(agx_tonemap(lit), out_alpha);
        return;
    }

    vec3 base = (u_mode == 2) ? vec3(0.72, 0.74, 0.78) : albedo;

    vec3 diff_acc = vec3(0.0);
    vec3 spec_acc = vec3(0.0);

    if (u_use_custom_lights == 1) {
        diff_acc += vec3(u_ambient);
        for (int i = 0; i < 40; ++i) {
            if (i >= u_light_count) break;
            vec4 pd = u_light_pos_dir[i];
            vec4 ci = u_light_col_int[i];
            vec3 lcol = ci.rgb * ci.a;
            vec3 ldir;
            float atten = 1.0;
            if (pd.w <= 0.0) {
                ldir = normalize(pd.xyz);
            } else {
                vec3 diff = pd.xyz - v_world_pos;
                float dist = length(diff);
                ldir = dist > 0.0001 ? diff / dist : vec3(0.0, 1.0, 0.0);
                float ratio = clamp(1.0 - dist / max(pd.w, 0.1), 0.0, 1.0);
                atten = ratio * ratio;
            }
            float ndotl = max(dot(n, ldir), 0.0);
            diff_acc += lcol * ndotl * atten;
            if (u_mode == 3) {
                vec3 h = normalize(ldir + v);
                float sp = pow(max(dot(n, h), 0.0), 32.0) * 0.45;
                spec_acc += lcol * sp * atten;
            }
        }
    } else {
        vec3 key_dir = normalize(vec3(0.6, 0.85, 0.7));
        vec3 fill_dir = normalize(vec3(-0.7, 0.4, 0.3));
        vec3 rim_dir = normalize(vec3(0.0, 0.6, -0.8));
        float key = max(dot(n, key_dir), 0.0);
        float fill = max(dot(n, fill_dir), 0.0) * 0.38;
        float rim = pow(1.0 - max(dot(n, v), 0.0), 2.5) * max(dot(n, rim_dir) * 0.5 + 0.5, 0.0) * 0.45;
        diff_acc = vec3(0.22, 0.24, 0.29) + vec3(1.0, 0.96, 0.90) * key + vec3(0.65, 0.78, 1.0) * fill + vec3(0.95, 0.75, 0.5) * rim;
        if (u_mode == 3) {
            vec3 half_v = normalize(key_dir + v);
            float spec = pow(max(dot(n, half_v), 0.0), 36.0) * 0.45;
            float fres = pow(1.0 - max(dot(n, v), 0.0), 4.0) * 0.25;
            spec_acc = vec3(1.0, 0.96, 0.9) * (spec + fres);
        }
    }

    vec3 emissive_std = (u_mode != 2)
        ? pow(max(texture(u_emissive_tex, v_uv).rgb, vec3(0.0)), vec3(2.2)) * u_emissive_factor * 1.35
        : vec3(0.0);
    vec3 col = base * diff_acc + spec_acc + emissive_std;
    if (u_mode == 3) {
        vec3 hemi = mix(vec3(0.05, 0.05, 0.05), vec3(0.14, 0.18, 0.24), n.y * 0.5 + 0.5);
        col += base * hemi;
        col = (col * (2.51 * col + 0.03)) / (col * (2.43 * col + 0.59) + 0.14);
    }

    col = pow(max(col, vec3(0.0)), vec3(1.0 / 2.2));
    frag_color = vec4(col, out_alpha);
}
"#;

const PARTICLE_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_color;
layout(location = 2) in float a_size;

uniform mat4 u_vp;
uniform float u_proj_scale;

out vec4 v_color;

void main() {
    vec4 clip = u_vp * vec4(a_pos, 1.0);
    gl_Position = clip;
    gl_PointSize = clamp((a_size * u_proj_scale) / max(clip.w, 0.1), 2.0, 200.0);
    v_color = a_color;
}
"#;

const PARTICLE_FS: &str = r#"#version 330 core
in vec4 v_color;
uniform sampler2D u_sprite;
uniform int u_has_tex;
out vec4 frag_color;

void main() {
    vec2 uv = gl_PointCoord;
    float d = length(uv - vec2(0.5)) * 2.0;
    float radial = clamp(1.0 - d * d, 0.0, 1.0);
    if (u_has_tex == 1) {
        vec4 texel = texture(u_sprite, uv);
        float mask = max(texel.a, dot(texel.rgb, vec3(0.333))) * radial;
        frag_color = vec4(texel.rgb * v_color.rgb, mask * v_color.a);
    } else {
        frag_color = vec4(v_color.rgb, radial * radial * v_color.a);
    }
    if (frag_color.a < 0.01) discard;
}
"#;

const LINE_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
uniform mat4 u_vp;
void main() {
    gl_Position = u_vp * vec4(a_pos, 1.0);
}
"#;

const LINE_FS: &str = r#"#version 330 core
uniform vec4 u_color;
out vec4 frag_color;
void main() {
    frag_color = u_color;
}
"#;

const QUAD_VS: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos[6] = vec2[](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 p = pos[gl_VertexID];
    v_uv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

const BG_QUAD_VS: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos[6] = vec2[](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 p = pos[gl_VertexID];
    v_uv = vec2(p.x * 0.5 + 0.5, 1.0 - (p.y * 0.5 + 0.5));
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

const QUAD_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
out vec4 frag_color;
void main() {
    frag_color = texture(u_tex, v_uv);
}
"#;

const POST_QUAD_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
uniform int u_fx_active;
uniform vec2 u_texel;
uniform vec4 u_grade;    // exposure, contrast, saturation, temperature
uniform vec4 u_fx;       // bloom, vignette, grain, chromatic_aberration
uniform vec3 u_frame_fx; // letterbox, fade_alpha, seed
out vec4 frag_color;

float rand2(vec2 co) {
    return fract(sin(dot(co, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
    if (u_fx_active == 0) {
        frag_color = texture(u_tex, v_uv);
        return;
    }

    if (u_frame_fx.x > 0.001 && (v_uv.y < u_frame_fx.x || v_uv.y > 1.0 - u_frame_fx.x)) {
        frag_color = vec4(0.0, 0.0, 0.0, 1.0);
        return;
    }

    vec2 centered = v_uv - vec2(0.5);
    float ca = u_fx.w * 0.007;
    vec2 ca_off = centered * ca;

    float r = texture(u_tex, v_uv + ca_off).r;
    float g = texture(u_tex, v_uv).g;
    float b = texture(u_tex, v_uv - ca_off).b;
    vec3 col = vec3(r, g, b);

    if (u_fx.x > 0.01) {
        vec3 glow = vec3(0.0);
        for (int ox = -1; ox <= 1; ++ox) {
            for (int oy = -1; oy <= 1; ++oy) {
                vec3 s = texture(u_tex, v_uv + vec2(ox, oy) * u_texel * 4.5).rgb;
                float lum = dot(s, vec3(0.2126, 0.7152, 0.0722));
                glow += s * smoothstep(0.48, 1.0, lum);
            }
        }
        col += (glow / 9.0) * u_fx.x * 1.15;
    }

    // Exposure, contrast, saturation, warm/cool temperature
    col *= pow(2.0, u_grade.x);
    col = (col - 0.5) * u_grade.y + 0.5;
    float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = mix(vec3(luma), col, u_grade.z);
    col += vec3(u_grade.w * 0.08, 0.0, -u_grade.w * 0.08);

    // Vignette
    if (u_fx.y > 0.001) {
        float dist = length(centered) * 1.414;
        col *= 1.0 - smoothstep(0.35, 1.15, dist) * u_fx.y * 0.85;
    }

    // Film grain
    if (u_fx.z > 0.001) {
        float n = (rand2(v_uv * 512.0 + vec2(u_frame_fx.y, u_frame_fx.z)) - 0.5) * u_fx.z;
        col += vec3(n);
    }

    col *= u_frame_fx.y;
    frag_color = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

const PICK_FS: &str = r#"#version 330 core
in vec2 v_uv;
uniform float u_prim_id;
out vec4 frag_color;
void main() {
    frag_color = vec4(v_uv.x, v_uv.y, u_prim_id, 1.0);
}
"#;

const MAX_PAINT_UNDO: usize = 32;

fn load_paint_layer(active_path: &Path, original_path: &Path) -> Result<PaintLayer, String> {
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

fn expand_dirty_rect(rect: &mut Option<(u32, u32, u32, u32)>, px: u32, py: u32) {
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

fn finalize_paint_stroke(sess: &mut PaintSession) {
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

fn point_segment_dist_sq(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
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

unsafe fn create_paint_gl_texture(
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

unsafe fn upload_paint_layer_gl(gl: &glow::Context, layer: &mut PaintLayer) {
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
unsafe fn process_paint_session_gl(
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

#[cfg(test)]
mod face_calibration_tests {
    use super::*;

    #[test]
    fn auto_calibrates_necro_chessmaster_and_haze_glbs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();

        let necro_path = root.join("assets/heroes/necro/necro.glb");
        if necro_path.is_file() {
            let cpu = load_cpu_scene(&necro_path, 64, false).expect("load necro.glb");
            // Alternate head_ui_grim must be hidden by default
            assert!(
                cpu.primitives
                    .iter()
                    .any(|p| p.node_name.contains("head_ui_grim") && p.default_hidden),
                "necro.head_ui_grim should be default_hidden"
            );
            // Eye bones are weighted, jaw_0 has 0 weighted verts -> shader TMJ jaw takes over!
            assert!(cpu.face_cal.has_eye_bones);
            assert!(!cpu.face_cal.has_jaw_bone, "necro jaw_0 has 0 skinned verts");
            assert!(cpu.face_cal.has_eyeball_mesh);
            // Eyebrows/lashes strip classified as BrowsLashes; outer hair stays None!
            assert!(cpu.primitives.iter().any(|p| !p.default_hidden && p.face_role == FacePrimRole::BrowsLashes));
            assert!(cpu.primitives.iter().any(|p| p.node_name == "necro.necro" && p.mat_name == "necro_hair" && p.face_role == FacePrimRole::None));
            // True anatomical landmarks
            assert!((cpu.face_cal.eye_y() - 0.038).abs() < 0.012, "necro eye_y={}", cpu.face_cal.eye_y());
            assert!((cpu.face_cal.mouth_pos.y - (-0.045)).abs() < 0.015, "necro mouth_y={}", cpu.face_cal.mouth_pos.y);
            assert!((cpu.face_cal.brow_y - 0.064).abs() < 0.015, "necro brow_y={}", cpu.face_cal.brow_y);
        }

        let chess_path = root.join("assets/heroes/chessmaster/chessmaster.glb");
        if chess_path.is_file() {
            let cpu = load_cpu_scene(&chess_path, 64, false).expect("load chessmaster.glb");
            // Duplicate hero_picker bodygroup must be hidden by default
            assert!(
                cpu.primitives
                    .iter()
                    .any(|p| p.node_name.contains("hero_picker") && p.default_hidden),
                "chessmaster_hero_picker should be default_hidden"
            );
            // Glasses and outer hair MUST stay rigid (FacePrimRole::None); eyes MUST be Eyeball!
            assert!(cpu.primitives.iter().any(|p| !p.default_hidden && p.mat_name == "chessmaster_glasses" && p.face_role == FacePrimRole::None));
            assert!(cpu.primitives.iter().any(|p| !p.default_hidden && p.mat_name == "chessmaster_vc_hair" && p.face_role == FacePrimRole::None));
            assert!(cpu.primitives.iter().any(|p| !p.default_hidden && p.mat_name == "chessmaster_eyes" && p.face_role == FacePrimRole::Eyeball));
            assert!(cpu.primitives.iter().any(|p| !p.default_hidden && p.mat_name == "chessmaster_head" && p.face_role == FacePrimRole::Skin));
            assert!(!cpu.face_cal.has_eye_bones);
            assert!(cpu.face_cal.has_eyeball_mesh);
            // True anatomical landmarks (high eyes at +0.074, mouth at -0.017, brows at +0.098!)
            assert!((cpu.face_cal.eye_y() - 0.074).abs() < 0.010, "chess eye_y={}", cpu.face_cal.eye_y());
            assert!((cpu.face_cal.brow_y - 0.098).abs() < 0.012, "chess brow_y={}", cpu.face_cal.brow_y);
            assert!((cpu.face_cal.mouth_pos.y - (-0.016)).abs() < 0.015, "chess mouth_y={}", cpu.face_cal.mouth_pos.y);
            // Verify Deadlock PBR maps: ORM AO/Roughness/Metallic, emissive, and alpha blend on glasses!
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "chessmaster_head" && p.orm_img_idx.is_some()));
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "chessmaster_glasses" && p.alpha_mode == 2 && p.emissive_img_idx.is_some()));
        }

        let haze_path = root.join("assets/heroes/haze/haze.glb");
        if haze_path.is_file() {
            let cpu = load_cpu_scene(&haze_path, 64, false).expect("load haze.glb");
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "hazev2_head" && p.face_role == FacePrimRole::Skin && p.orm_img_idx.is_some()));
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "hazev2_headsmoke" && p.face_role == FacePrimRole::None && p.alpha_mode == 1));
            assert!(!cpu.face_cal.has_eyeball_mesh);
            assert!((cpu.face_cal.eye_y() - 0.058).abs() < 0.015, "haze eye_y={}", cpu.face_cal.eye_y());
            assert!((cpu.face_cal.mouth_pos.y - (-0.030)).abs() < 0.015, "haze mouth_y={}", cpu.face_cal.mouth_pos.y);
        }
    }

    #[test]
    fn deadlock_style_defaults_and_presets_valid() {
        let def = DeadlockStyle::default();
        assert!((def.ramp_softness - 0.40).abs() < 1e-4);
        assert!(def.rim_intensity > 0.5 && def.spec_cutoff > 0.2);
        let noir = DeadlockStyle::preset("noir_comic");
        assert!(noir.outline_strength > def.outline_strength);
        assert!(noir.ramp_softness < def.ramp_softness);
    }

    #[test]
    #[ignore]
    fn benchmark_load_dl_midtown_gltf() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let map_path = root.join("assets/maps/dl_midtown/dl_midtown.gltf");
        if !map_path.is_file() {
            println!("dl_midtown.gltf not present, skipping");
            return;
        }
        let t0 = std::time::Instant::now();
        let cpu = load_cpu_scene(&map_path, 512, false).expect("load dl_midtown.gltf");
        let elapsed = t0.elapsed();
        let total_verts: usize = cpu.primitives.iter().map(|p| match &p.vertices {
            CpuVerts::Skinned(v) => v.len(),
            CpuVerts::Static(v) => v.len(),
        }).sum();
        let total_idx: usize = cpu.primitives.iter().map(|p| p.indices.len()).sum();
        let total_tex_bytes: usize = cpu.textures.iter().map(|t| t.rgba.len()).sum();
        let baked_count = cpu.primitives.iter().filter(|p| p.is_baked_world).count();
        println!(
            "dl_midtown loaded in {:.2}s: {} batched prims ({} baked), {} verts, {} indices, {} decoded textures ({:.1} MB RGBA), bounds_min={:?}, bounds_max={:?}, bounds_center={:?}, bounds_radius={:.1}",
            elapsed.as_secs_f32(),
            cpu.primitives.len(),
            baked_count,
            total_verts,
            total_idx,
            cpu.textures.len(),
            total_tex_bytes as f64 / (1024.0 * 1024.0),
            cpu.bounds_min,
            cpu.bounds_max,
            cpu.bounds_center,
            cpu.bounds_radius
        );
        assert!(!cpu.primitives.is_empty());
        assert!(cpu.primitives.len() < 4000, "should be batched down from 30,173 prims, got {}", cpu.primitives.len());
        assert!(baked_count > 100, "static map prims should be batched with is_baked_world=true");
        assert!(cpu.anim_source.is_none(), "giant 2.46GB .bin buffers should be dropped");
    }

    #[test]
    #[ignore]
    fn diagnose_load_dl_hideout_glb() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let map_path = root.join("assets/maps/dl_hideout/dl_hideout.glb");
        if !map_path.is_file() {
            println!("dl_hideout.glb not present, skipping");
            return;
        }
        let cpu = load_cpu_scene(&map_path, 512, false).expect("load dl_hideout.glb");
        let total_verts: usize = cpu.primitives.iter().map(|p| match &p.vertices {
            CpuVerts::Skinned(v) => v.len(),
            CpuVerts::Static(v) => v.len(),
        }).sum();
        let with_tex = cpu.primitives.iter().filter(|p| p.img_idx.is_some()).count();
        let without_tex = cpu.primitives.len() - with_tex;
        println!(
            "dl_hideout: {} prims ({} with albedo tex, {} without), {} verts, {} decoded textures, bounds_center={:?}, bounds_radius={:.1}",
            cpu.primitives.len(),
            with_tex,
            without_tex,
            total_verts,
            cpu.textures.len(),
            cpu.bounds_center,
            cpu.bounds_radius,
        );
        // Report img_idx values that failed to resolve to a decoded texture slot.
        let decoded: std::collections::BTreeSet<usize> = cpu.textures.iter().map(|t| t.img_idx).collect();
        let mut missing = std::collections::BTreeSet::new();
        for p in &cpu.primitives {
            if let Some(i) = p.img_idx {
                if !decoded.contains(&i) {
                    missing.insert(i);
                }
            }
        }
        println!("albedo img_idx referenced-but-not-decoded: {}", missing.len());
        assert!(!cpu.primitives.is_empty());
    }

    #[test]
    fn env_reframe_target_matches_env_transform() {
        // The camera-reframe math used when an Env3D map loads must place the
        // orbit target at the same world point the renderer puts the map's
        // bounds center, for any env scale / rotation / position the user set.
        let env_center = Vec3::new(-134.0, 59.0, -94.0);
        for &(scl, rot_deg, pos) in &[
            (1.0_f32, 0.0_f32, [0.0_f32, 0.0, 0.0]),
            (0.5, 90.0, [10.0, -2.0, 5.0]),
            (2.0, -45.0, [-3.0, 1.0, -7.0]),
        ] {
            // Reference: exactly what the render applies.
            let m = Mat4::from_scale_rotation_translation(
                Vec3::splat(scl.max(0.005)),
                Quat::from_rotation_y(rot_deg.to_radians()),
                Vec3::from(pos),
            );
            let expected = m.transform_point3(env_center);

            // Reproduce the reframe formula from the Env3D load handler.
            let s = scl.max(0.005);
            let yaw = rot_deg.to_radians();
            let (sy, cy) = yaw.sin_cos();
            let cx = env_center.x * cy + env_center.z * sy;
            let cz = -env_center.x * sy + env_center.z * cy;
            let got = Vec3::new(cx * s + pos[0], env_center.y * s + pos[1], cz * s + pos[2]);

            assert!(
                (got - expected).length() < 1e-3,
                "scl={scl} rot={rot_deg} pos={pos:?}: got {got:?} expected {expected:?}"
            );
        }
    }

    #[test]
    fn hideout_lobby_origin_maps_fortune_teller_area_to_zero() {
        for &(scl, rot_deg) in &[(1.0_f32, 0.0_f32), (0.5, 90.0), (1.5, -35.0)] {
            let origin = hideout_lobby_env_origin(scl, rot_deg);
            let m = Mat4::from_scale_rotation_translation(
                Vec3::splat(scl),
                Quat::from_rotation_y(rot_deg.to_radians()),
                Vec3::from(origin),
            );
            let mapped = m.transform_point3(Vec3::from(HIDEOUT_LOBBY_LOCAL));
            assert!(
                mapped.length() < 1e-3,
                "lobby local must land at origin (got {mapped:?})"
            );
        }
    }

    #[test]
    fn hideout_lobby_fx_provides_lights_and_particles() {
        let (lights, particles) = build_hideout_lobby_fx();
        assert!(lights.len() >= 10 && lights.len() <= MAX_SHADER_LIGHTS);
        assert!(particles.len() >= 10);
        // Crystal ball light sits near fortune_teller_table [-154.64, -7.25, 285.15]
        assert!(lights.iter().any(|l| (Vec3::from(l.pos) - Vec3::from(HIDEOUT_LOBBY_LOCAL)).length() < 8.0));
    }

    #[test]
    fn acc_view_reads_normalized_u8_color0() {
        let bytes = [171u8, 154, 128, 255, 255, 0, 128, 0];
        let view = AccView {
            data: &bytes,
            offset: 0,
            stride: 4,
            count: 2,
            ctype: gltf::accessor::DataType::U8,
            normalized: true,
        };
        let c0 = view.read_color4(0, 4);
        assert!((c0[0] - 171.0 / 255.0).abs() < 1e-4);
        assert!((c0[1] - 154.0 / 255.0).abs() < 1e-4);
        assert!((c0[2] - 128.0 / 255.0).abs() < 1e-4);
        let c1 = view.read_color4(1, 3);
        assert!((c1[0] - 1.0).abs() < 1e-4);
        assert!((c1[3] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn normalize_vertex_color0_handles_source2_unpainted_and_blend_zero() {
        assert!(is_blend_or_layer_material("concrete_indus_01_blend"));
        assert!(is_blend_or_layer_material("wood_rough_01_layer"));
        assert!(is_blend_or_layer_material("stone_block_01_tintable"));
        assert!(!is_blend_or_layer_material("hideout_vertex_color"));

        // Unpainted (0, 0, 0, 0) sentinel must normalize to white regardless of blend flag.
        assert_eq!(normalize_vertex_color0([0.0, 0.0, 0.0, 0.0], false), [1.0, 1.0, 1.0, 1.0]);
        // Blend/layer/tintable materials use (0, 0, 0, a) as blend weight 0 -> normalize to white.
        assert_eq!(normalize_vertex_color0([0.0, 0.0, 0.0, 1.0], true), [1.0, 1.0, 1.0, 1.0]);
        // Non-blend materials with intentional dark tint and alpha=1 keep their painted color.
        assert_eq!(normalize_vertex_color0([0.0, 0.0, 0.0, 1.0], false), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(normalize_vertex_color0([0.25, 0.5, 0.75, 1.0], true), [0.25, 0.5, 0.75, 1.0]);
    }
}
