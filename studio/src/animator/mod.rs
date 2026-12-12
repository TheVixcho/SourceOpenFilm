//! Character Pose & Facial Animator state, presets, mirror math, and `.sofanim.json` storage.
//!
//! Submodules:
//! - [`panels_ui`]: inspector entry point (header, character & backdrop, tabs) and the Face tab
//! - [`pose_ui`]: Body & Pose tab and the bone inspector
//! - [`library_ui`]: Saved & Share tab
//! - [`widgets`]: small inspector helpers shared by the panels
//! - [`dopesheet_ui`]: Bottom Dope-Sheet keyframe timeline

use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use crate::viewport3d::{
    bone_local_to_char_delta, char_delta_to_bone_local, eval_bone_delta_eased, eval_facial_pose,
    AnimEasing, BackgroundKind, BonePoseDelta, CustomAnimCategory, CustomAnimation, FaceCalOffset,
    FaceCalibration, FacialPose, ViewportSettings,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use glam::Quat;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub type BoneBasisMap = HashMap<String, (Quat, Quat)>;


mod dopesheet_ui;
mod library_ui;
mod panels_ui;
mod pose_ui;
mod smooth;
mod smooth_ui;
mod widgets;

pub use dopesheet_ui::draw_animator_timeline;
pub use panels_ui::draw_animator_left_panel;

#[derive(Clone, Debug)]
pub struct SavedAnimEntry {
    pub path: PathBuf,
    pub anim: CustomAnimation,
    /// True for bundled practice dances/animations in `assets/default_animations/`.
    pub is_builtin: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AnimatorSubTab {
    Facial,
    Pose,
    Library,
}

/// A simplified facial feature group, matching the 3D face pins' `FacePinGroup`,
/// used to drive the Face Editor's "pick a face part" grid: selecting a part (in
/// the grid or by clicking its 3D point on the face) reveals only that part's
/// sliders, so first-time users never face every slider at once.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FaceCategory {
    Brows,
    Eyes,
    Gaze,
    Cheeks,
    Mouth,
    Jaw,
}

impl FaceCategory {
    pub const ALL: [FaceCategory; 6] = [
        FaceCategory::Brows,
        FaceCategory::Eyes,
        FaceCategory::Gaze,
        FaceCategory::Cheeks,
        FaceCategory::Mouth,
        FaceCategory::Jaw,
    ];

    /// i18n key of the short card title for this face part.
    pub fn title_key(self) -> &'static str {
        match self {
            FaceCategory::Brows => "an_cat_brows",
            FaceCategory::Eyes => "an_cat_eyes",
            FaceCategory::Gaze => "an_cat_gaze",
            FaceCategory::Cheeks => "an_cat_cheeks",
            FaceCategory::Mouth => "an_cat_mouth",
            FaceCategory::Jaw => "an_cat_jaw",
        }
    }

    /// Identity colour of this face part (theme categorical palette).
    pub fn color(self) -> Color32 {
        theme::categorical(match self {
            FaceCategory::Brows => 0,
            FaceCategory::Eyes => 6,
            FaceCategory::Gaze => 2,
            FaceCategory::Cheeks => 3,
            FaceCategory::Mouth => 1,
            FaceCategory::Jaw => 4,
        })
    }

    /// Which face part a 3D face pin belongs to (keeps the grid and the 3D pins
    /// in sync: clicking a pin opens its part, selecting a part highlights its pins).
    pub fn from_pin_id(pin_id: &str) -> Option<FaceCategory> {
        Some(match pin_id {
            "brow_in_l" | "brow_in_r" | "brow_out_l" | "brow_out_r" => FaceCategory::Brows,
            "lid_l" | "lid_r" => FaceCategory::Eyes,
            "gaze" => FaceCategory::Gaze,
            "cheek_l" | "cheek_r" => FaceCategory::Cheeks,
            "mouth_l" | "mouth_r" | "upper_lip" => FaceCategory::Mouth,
            "jaw" => FaceCategory::Jaw,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnimatorBoneGroup {
    All,
    Face,
    Torso,
    ArmL,
    ArmR,
    Hands,
    Legs,
    Props,
}

impl AnimatorBoneGroup {
    /// Body-part groups shown as cards in the Pose grid (excludes `All`, which is
    /// the "show everything" fallback behind the grid).
    pub const PARTS: [AnimatorBoneGroup; 7] = [
        AnimatorBoneGroup::Torso,
        AnimatorBoneGroup::ArmL,
        AnimatorBoneGroup::ArmR,
        AnimatorBoneGroup::Hands,
        AnimatorBoneGroup::Legs,
        AnimatorBoneGroup::Face,
        AnimatorBoneGroup::Props,
    ];

    /// i18n key of the short card title for this body part.
    pub fn title_key(self) -> &'static str {
        match self {
            AnimatorBoneGroup::All => "ed_bone_group_all",
            AnimatorBoneGroup::Face => "an_grp_face",
            AnimatorBoneGroup::Torso => "ed_bone_group_torso",
            AnimatorBoneGroup::ArmL => "ed_bone_group_arm_l",
            AnimatorBoneGroup::ArmR => "ed_bone_group_arm_r",
            AnimatorBoneGroup::Hands => "an_grp_hands",
            AnimatorBoneGroup::Legs => "ed_bone_group_legs",
            AnimatorBoneGroup::Props => "an_grp_props",
        }
    }

    /// i18n key of the one-line "what this part is" hint shown above its bones.
    pub fn hint_key(self) -> &'static str {
        match self {
            AnimatorBoneGroup::All => "an_grp_hint_all",
            AnimatorBoneGroup::Face => "an_grp_hint_face",
            AnimatorBoneGroup::Torso => "an_grp_hint_torso",
            AnimatorBoneGroup::ArmL => "an_grp_hint_arm_l",
            AnimatorBoneGroup::ArmR => "an_grp_hint_arm_r",
            AnimatorBoneGroup::Hands => "an_grp_hint_hands",
            AnimatorBoneGroup::Legs => "an_grp_hint_legs",
            AnimatorBoneGroup::Props => "an_grp_hint_props",
        }
    }

    /// Identity colour for the card (theme categorical palette; left/right
    /// arms kept visually distinct).
    pub fn color(self) -> Color32 {
        match self {
            AnimatorBoneGroup::All => theme::TEXT_MUTED(),
            AnimatorBoneGroup::Torso => theme::categorical(0),
            AnimatorBoneGroup::Face => theme::categorical(1),
            AnimatorBoneGroup::ArmL => theme::categorical(2),
            AnimatorBoneGroup::ArmR => theme::categorical(5),
            AnimatorBoneGroup::Hands => theme::categorical(6),
            AnimatorBoneGroup::Legs => theme::categorical(4),
            AnimatorBoneGroup::Props => theme::categorical(3),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectedAnimatorKey {
    All(i32),
    Facial(i32),
    Bone { bone: String, frame: i32 },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum AnimatorTimelineDrag {
    #[default]
    None,
    Scrub,
    MoveAllKeys {
        cur_frame: i32,
    },
    MoveKey {
        bone: String,
        cur_frame: i32,
        delta: BonePoseDelta,
    },
    MoveFacialKey {
        cur_frame: i32,
        pose: FacialPose,
    },
}

/// Keys hidden under the one being dragged. They come back when it moves on;
/// dropping replaces them.
#[derive(Clone, Debug, Default)]
pub struct KeyStash {
    facial: Option<FacialPose>,
    bones: HashMap<String, BonePoseDelta>,
}

#[derive(Clone, Debug, Default)]
struct UndoSnapshot {
    bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    facial_keyframes: BTreeMap<i32, FacialPose>,
}

pub enum AnimatorAction {
    None,
    LoadModel(PathBuf),
    SaveCurrent,
    ImportFile,
    ImportJson(String),
    CopyShareJson(CustomAnimation),
    OpenAnimsFolder,
    DeleteSaved(PathBuf),
    SendToEditorAsClip(CustomAnimation),
    LayerOntoEditor(CustomAnimation),
    FocusFace,
    FocusBody,
    /// Pick an image file to use as the Animator backdrop (skybox or panel).
    PickBackdropImage,
}

pub struct AnimatorState {
    pub sub_tab: AnimatorSubTab,
    pub model_glb: Option<PathBuf>,
    pub anim_name: String,
    pub author: String,
    pub description: String,
    pub category: CustomAnimCategory,
    pub tags_text: String,
    pub fps: u32,
    pub total_frames: i32,
    pub looping: bool,
    pub easing: AnimEasing,
    pub base_anim: Option<String>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub current_frame: f32,
    pub playing: bool,
    pub auto_key: bool,
    pub drag_rotate_bone: bool,
    pub show_joint_handles: bool,
    pub show_face_pins: bool,
    /// ARKit face rig panel (expressions, visemes, channels).
    pub face_rig: crate::face_presets_ui::FaceRigUi,
    pub face_mirror: bool,
    pub active_face_pin: Option<&'static str>,
    /// Face part whose sliders are shown in the Face Editor grid. `None` shows
    /// the "pick a face part" grid itself. Set by clicking a grid card or a 3D pin.
    pub active_face_category: Option<FaceCategory>,
    pub face_preset_intensity: f32,
    pub face_cal_offset: FaceCalOffset,
    pub show_alt_bodygroups: bool,
    pub selected_bone: Option<String>,
    /// Body part whose bones are shown in the Pose grid. `None` shows the
    /// "pick a body part" grid. Set by clicking a grid card or a 3D joint.
    pub active_body_part: Option<AnimatorBoneGroup>,
    /// Joint latched for Shift + drag posing in the viewport (like the Editor).
    /// Kept while the primary button is held so the drag continues off the dot.
    pub drag_bone: Option<String>,
    pub bone_search: String,
    pub library_search: String,
    pub pose_clipboard: HashMap<String, BonePoseDelta>,
    pub facial_clipboard: Option<FacialPose>,
    undo_stack: Vec<UndoSnapshot>,
    pub show_paste_json: bool,
    pub paste_json_buf: String,
    pub timeline_drag: AnimatorTimelineDrag,
    pub key_stash: KeyStash,
    pub selected_key: Option<SelectedAnimatorKey>,
    pub status_banner: Option<(String, bool)>,
    /// Animator backdrop: `None` (studio void), `SolidColor` (flat `bg_color`),
    /// or `Image` (flat panel behind the character). The Animator never loads
    /// 3D environments, VFX or post-FX: just the character on a clean backdrop.
    pub bg_kind: BackgroundKind,
    pub bg_color: [f32; 3],
    pub bg_image: Option<PathBuf>,
    /// Image backdrop shown as a full cover (skybox) vs a flat panel.
    pub bg_image_skybox: bool,
    /// Flat panel controls (friendly: size, distance back, vertical offset).
    pub bg_panel_height: f32,
    pub bg_panel_dist: f32,
    pub bg_panel_up: f32,
}

impl Default for AnimatorState {
    fn default() -> Self {
        Self {
            sub_tab: AnimatorSubTab::Facial,
            model_glb: None,
            anim_name: "my_custom_anim".to_string(),
            author: String::new(),
            description: String::new(),
            category: CustomAnimCategory::Facial,
            tags_text: "facial, custom".to_string(),
            fps: 30,
            total_frames: 60,
            looping: true,
            easing: AnimEasing::Smooth,
            base_anim: None,
            bone_keyframes: HashMap::new(),
            facial_keyframes: BTreeMap::new(),
            current_frame: 1.0,
            playing: false,
            auto_key: true,
            drag_rotate_bone: false,
            show_joint_handles: true,
            show_face_pins: true,
            face_rig: Default::default(),
            face_mirror: true,
            active_face_pin: None,
            active_face_category: None,
            face_preset_intensity: 1.0,
            face_cal_offset: FaceCalOffset::default(),
            show_alt_bodygroups: false,
            selected_bone: None,
            active_body_part: None,
            drag_bone: None,
            bone_search: String::new(),
            library_search: String::new(),
            pose_clipboard: HashMap::new(),
            facial_clipboard: None,
            undo_stack: Vec::new(),
            show_paste_json: false,
            paste_json_buf: String::new(),
            timeline_drag: AnimatorTimelineDrag::None,
            key_stash: KeyStash::default(),
            selected_key: None,
            status_banner: None,
            bg_kind: BackgroundKind::None,
            bg_color: [0.10, 0.11, 0.14],
            bg_image: None,
            bg_image_skybox: true,
            bg_panel_height: 3.0,
            bg_panel_dist: 2.5,
            bg_panel_up: 1.2,
        }
    }
}

/// Default Source 2 / Deadlock bind-pose rotation fallback when no live GLB basis is passed
/// (e.g. unit tests): spine/neck/head have +X=Up, +Y=Forward, +Z=Left.
fn fallback_basis(bone: &str) -> (Quat, Quat) {
    let b = bone.to_lowercase();
    if b == "head" || b.starts_with("neck") || b.starts_with("spine") || b == "pelvis" {
        let q = Quat::from_mat3(&glam::Mat3::from_cols(
            glam::Vec3::Y,
            glam::Vec3::Z,
            glam::Vec3::X,
        ));
        (q, q)
    } else {
        (Quat::IDENTITY, Quat::IDENTITY)
    }
}

fn basis_for(basis: &BoneBasisMap, bone: &str) -> (Quat, Quat) {
    basis
        .get(bone)
        .copied()
        .unwrap_or_else(|| fallback_basis(bone))
}

impl AnimatorState {
    pub fn push_undo(&mut self) {
        self.undo_stack.push(UndoSnapshot {
            bone_keyframes: self.bone_keyframes.clone(),
            facial_keyframes: self.facial_keyframes.clone(),
        });
        if self.undo_stack.len() > 30 {
            self.undo_stack.remove(0);
        }
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.bone_keyframes = prev.bone_keyframes;
            self.facial_keyframes = prev.facial_keyframes;
            true
        } else {
            false
        }
    }

    pub fn set_banner(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_banner = Some((msg.into(), is_error));
    }

    pub fn new_blank(&mut self) {
        self.push_undo();
        self.anim_name = "my_custom_anim".to_string();
        self.description.clear();
        self.bone_keyframes.clear();
        self.facial_keyframes.clear();
        self.base_anim = None;
        self.current_frame = 1.0;
        self.total_frames = 60;
        self.playing = false;
        self.status_banner = None;
    }

    pub fn load_custom_animation(&mut self, anim: &CustomAnimation) {
        self.push_undo();
        self.anim_name = anim.name.clone();
        self.author = anim.author.clone();
        self.description = anim.description.clone();
        self.category = anim.category;
        self.tags_text = anim.tags.join(", ");
        self.fps = anim.fps.max(1);
        self.total_frames = anim.total_frames.max(2);
        self.looping = anim.looping;
        self.easing = anim.easing;
        self.base_anim = anim.base_anim.clone();
        self.bone_keyframes = anim.bone_keyframes.clone();
        self.facial_keyframes = anim.facial_keyframes.clone();
        self.current_frame = 1.0;
        self.playing = false;
        self.selected_key = None;
        self.sub_tab = match anim.category {
            CustomAnimCategory::Facial => AnimatorSubTab::Facial,
            CustomAnimCategory::Pose | CustomAnimCategory::FullBody => AnimatorSubTab::Pose,
        };
    }

    pub fn delete_selected_key(&mut self) -> bool {
        let Some(sel) = self.selected_key.take() else {
            return false;
        };
        self.push_undo();
        let removed = match sel {
            SelectedAnimatorKey::Facial(f) => self.facial_keyframes.remove(&f).is_some(),
            SelectedAnimatorKey::Bone { bone, frame } => self
                .bone_keyframes
                .get_mut(&bone)
                .is_some_and(|tr| tr.remove(&frame).is_some()),
            SelectedAnimatorKey::All(f) => {
                let mut any = self.facial_keyframes.remove(&f).is_some();
                for tr in self.bone_keyframes.values_mut() {
                    if tr.remove(&f).is_some() {
                        any = true;
                    }
                }
                any
            }
        };
        if !removed {
            self.undo_stack.pop();
        }
        removed
    }

    /// Move the facial key and every bone key at `from` to `to` (one drag step).
    pub fn move_all_keys_on_frame(&mut self, from: i32, to: i32) {
        self.move_keys_step(from, to, true, true, None);
    }

    pub fn move_facial_key_step(&mut self, from: i32, to: i32) {
        self.move_keys_step(from, to, true, false, None);
    }

    pub fn move_bone_key_step(&mut self, bone: &str, from: i32, to: i32) {
        self.move_keys_step(from, to, false, false, Some(bone));
    }

    /// One drag step: put back what the key was covering at `from`, then lift it
    /// to `to`, remembering whatever it lands on.
    fn move_keys_step(&mut self, from: i32, to: i32, facial: bool, all_bones: bool, bone: Option<&str>) {
        use crate::editor::lift_entry;
        if from == to {
            return;
        }
        let mut back = std::mem::take(&mut self.key_stash);
        let mut hidden = KeyStash::default();
        if facial {
            hidden.facial = lift_entry(&mut self.facial_keyframes, from, to, back.facial.take());
        }
        for (name, tr) in self.bone_keyframes.iter_mut() {
            if all_bones || bone == Some(name.as_str()) {
                if let Some(d) = lift_entry(tr, from, to, back.bones.remove(name)) {
                    hidden.bones.insert(name.clone(), d);
                }
            }
        }
        self.key_stash = hidden;
    }

    pub fn to_custom_animation(&self) -> CustomAnimation {
        let hero_stem = self
            .model_glb
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("universal")
            .to_string();
        let tags: Vec<String> = self
            .tags_text
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let mut clean_tracks = HashMap::new();
        for (b, tr) in &self.bone_keyframes {
            if !tr.is_empty() {
                clean_tracks.insert(b.clone(), tr.clone());
            }
        }
        let name = if self.anim_name.trim().is_empty() {
            "untitled_anim".to_string()
        } else {
            self.anim_name.trim().to_string()
        };
        CustomAnimation {
            format: "sourceopenfilm_anim".to_string(),
            version: 1,
            name,
            author: self.author.trim().to_string(),
            description: self.description.trim().to_string(),
            category: self.category,
            target_hero: hero_stem,
            tags,
            fps: self.fps.max(1),
            total_frames: self.total_frames.max(2),
            looping: self.looping,
            easing: self.easing,
            base_anim: self.base_anim.clone(),
            bone_keyframes: clean_tracks,
            facial_keyframes: self.facial_keyframes.clone(),
        }
    }

    pub fn eval_bone(&self, bone: &str) -> BonePoseDelta {
        self.bone_keyframes
            .get(bone)
            .map(|tr| eval_bone_delta_eased(tr, self.current_frame, self.easing))
            .unwrap_or_default()
    }

    pub fn eval_bone_char(&self, bone: &str, basis: &BoneBasisMap) -> ([f32; 3], [f32; 3]) {
        let (qw, qp) = basis_for(basis, bone);
        bone_local_to_char_delta(qw, qp, self.eval_bone(bone))
    }

    pub fn eval_facial(&self) -> FacialPose {
        eval_facial_pose(&self.facial_keyframes, self.current_frame, self.easing)
    }

    pub fn set_facial_pose(&mut self, pose: FacialPose) {
        let f = self.current_frame.round() as i32;
        if self.auto_key {
            self.facial_keyframes.insert(f, pose);
        } else if self.facial_keyframes.contains_key(&f) {
            self.facial_keyframes.insert(f, pose);
        } else if let Some((&prev_f, _)) = self.facial_keyframes.range(..=f).next_back() {
            self.facial_keyframes.insert(prev_f, pose);
        } else {
            self.facial_keyframes.insert(1, pose);
        }
    }

    pub fn set_bone_delta(&mut self, bone: &str, delta: BonePoseDelta) {
        let f = self.current_frame.round() as i32;
        if self.auto_key {
            self.bone_keyframes
                .entry(bone.to_string())
                .or_default()
                .insert(f, delta);
        } else {
            let tr = self.bone_keyframes.entry(bone.to_string()).or_default();
            if tr.contains_key(&f) {
                tr.insert(f, delta);
            } else if let Some((&prev_f, _)) = tr.range(..=f).next_back() {
                tr.insert(prev_f, delta);
            } else {
                tr.insert(1, delta);
            }
        }
    }

    pub fn set_bone_char(
        &mut self,
        bone: &str,
        char_rot_deg: [f32; 3],
        char_pos: [f32; 3],
        basis: &BoneBasisMap,
    ) {
        let (qw, qp) = basis_for(basis, bone);
        let local = char_delta_to_bone_local(qw, qp, char_rot_deg, char_pos);
        self.set_bone_delta(bone, local);
    }

    /// Pose a bone by dragging it on screen, trackball style, exactly like the
    /// Editor's Shift + drag: a screen drag rotates the bone around the camera's
    /// up / right axes in world space, then the rotation is conjugated into the
    /// bone's local frame so it reads naturally at any camera angle.
    pub fn pose_bone_from_drag(
        &mut self,
        bone: &str,
        world_rot: Quat,
        cam_right: glam::Vec3,
        cam_up: glam::Vec3,
        dx: f32,
        dy: f32,
    ) {
        let sens = 0.009;
        let q_world = Quat::from_axis_angle(cam_up.normalize_or_zero(), dx * sens)
            * Quat::from_axis_angle(cam_right.normalize_or_zero(), dy * sens);
        self.rotate_bone_world(bone, world_rot, q_world);
    }

    /// Turn a bone by a world-space rotation (the gizmo's rings, screen drags).
    pub fn rotate_bone_world(&mut self, bone: &str, world_rot: Quat, q_world: Quat) {
        let old = self.eval_bone(bone);
        let rw = world_rot.normalize();
        let dq = rw.inverse() * q_world * rw;
        let q_old = Quat::from_euler(
            glam::EulerRot::XYZ,
            old.rot_deg[0].to_radians(),
            old.rot_deg[1].to_radians(),
            old.rot_deg[2].to_radians(),
        );
        let q_new = (q_old * dq).normalize();
        let (ex, ey, ez) = q_new.to_euler(glam::EulerRot::XYZ);
        let new = BonePoseDelta {
            rot_deg: [ex.to_degrees(), ey.to_degrees(), ez.to_degrees()],
            pos_offset: old.pos_offset,
        };
        self.set_bone_delta(bone, new);
    }

    pub fn key_all_modified_bones(&mut self) {
        let f = self.current_frame.round() as i32;
        let names: Vec<String> = self.bone_keyframes.keys().cloned().collect();
        for b in names {
            let d = self.eval_bone(&b);
            self.bone_keyframes.entry(b).or_default().insert(f, d);
        }
        if !self.facial_keyframes.is_empty() {
            let fp = self.eval_facial();
            self.facial_keyframes.insert(f, fp);
        }
    }

    pub fn copy_current_pose(&mut self) {
        let mut snap = HashMap::new();
        for b in self.bone_keyframes.keys() {
            let d = self.eval_bone(b);
            if !is_zero_delta(&d) {
                snap.insert(b.clone(), d);
            }
        }
        self.pose_clipboard = snap;
        let fp = self.eval_facial();
        self.facial_clipboard = if fp.is_neutral() { None } else { Some(fp) };
    }

    pub fn paste_pose(
        &mut self,
        mirrored: bool,
        available_bones: &[String],
        basis: &BoneBasisMap,
    ) {
        if self.pose_clipboard.is_empty() && self.facial_clipboard.is_none() {
            return;
        }
        self.push_undo();
        let f = self.current_frame.round() as i32;
        let avail: BTreeSet<&str> = available_bones.iter().map(String::as_str).collect();
        let clip = self.pose_clipboard.clone();
        for (bone, delta) in clip {
            if mirrored {
                let target = mirror_bone_name(&bone)
                    .filter(|m| avail.is_empty() || avail.contains(m.as_str()))
                    .unwrap_or_else(|| bone.clone());
                let md = mirror_delta_with_basis(&bone, &target, delta, basis);
                self.bone_keyframes.entry(target).or_default().insert(f, md);
            } else {
                self.bone_keyframes.entry(bone).or_default().insert(f, delta);
            }
        }
        if let Some(mut fp) = self.facial_clipboard {
            if mirrored {
                std::mem::swap(&mut fp.blink_l, &mut fp.blink_r);
                fp.eye_gaze_x = -fp.eye_gaze_x;
            }
            self.facial_keyframes.insert(f, fp);
        }
    }

    pub fn mirror_full_pose_at_current_frame(
        &mut self,
        available_bones: &[String],
        basis: &BoneBasisMap,
    ) {
        self.push_undo();
        let f = self.current_frame.round() as i32;
        let avail: BTreeSet<&str> = available_bones.iter().map(String::as_str).collect();
        let current_bones: Vec<(String, BonePoseDelta)> = self
            .bone_keyframes
            .keys()
            .map(|b| (b.clone(), self.eval_bone(b)))
            .collect();
        for (bone, delta) in current_bones {
            if let Some(other) = mirror_bone_name(&bone) {
                if avail.is_empty() || avail.contains(other.as_str()) {
                    let md = mirror_delta_with_basis(&bone, &other, delta, basis);
                    self.bone_keyframes.entry(other).or_default().insert(f, md);
                }
            } else {
                let md = mirror_delta_with_basis(&bone, &bone, delta, basis);
                self.bone_keyframes.entry(bone).or_default().insert(f, md);
            }
        }
        if !self.facial_keyframes.is_empty() {
            let mut fp = self.eval_facial();
            std::mem::swap(&mut fp.blink_l, &mut fp.blink_r);
            fp.eye_gaze_x = -fp.eye_gaze_x;
            self.facial_keyframes.insert(f, fp);
        }
    }

    pub fn mirror_selected_bone(
        &mut self,
        available_bones: &[String],
        basis: &BoneBasisMap,
    ) -> Option<String> {
        let bone = self.selected_bone.clone()?;
        let other = mirror_bone_name(&bone)?;
        if !available_bones.is_empty() && !available_bones.iter().any(|b| b == &other) {
            return None;
        }
        self.push_undo();
        let f = self.current_frame.round() as i32;
        let d = self.eval_bone(&bone);
        let md = mirror_delta_with_basis(&bone, &other, d, basis);
        self.bone_keyframes
            .entry(other.clone())
            .or_default()
            .insert(f, md);
        Some(other)
    }

    pub fn all_keyed_frames(&self) -> Vec<i32> {
        let mut set = BTreeSet::new();
        for tr in self.bone_keyframes.values() {
            for &f in tr.keys() {
                set.insert(f);
            }
        }
        for &f in self.facial_keyframes.keys() {
            set.insert(f);
        }
        set.into_iter().collect()
    }

    pub fn jump_prev_key(&mut self) {
        let cur = self.current_frame.round() as i32;
        let frames = self.all_keyed_frames();
        if let Some(&prev) = frames.iter().rev().find(|&&f| f < cur) {
            self.current_frame = prev as f32;
            self.playing = false;
        }
    }

    pub fn jump_next_key(&mut self) {
        let cur = self.current_frame.round() as i32;
        let frames = self.all_keyed_frames();
        if let Some(&next) = frames.iter().find(|&&f| f > cur) {
            self.current_frame = next as f32;
            self.playing = false;
        }
    }

    pub fn sync_to_viewport(&self, vp: &mut ViewportSettings) {
        let fps_f = self.fps.max(1) as f32;
        let t_sec = ((self.current_frame - 1.0).max(0.0)) / fps_f;
        vp.active_anim_name = self.base_anim.clone();
        vp.current_time = if self.base_anim.is_some() { t_sec } else { 0.0 };
        vp.playing = false;
        vp.editor_fps = fps_f;
        vp.editor_frame = self.current_frame;
        vp.editor_total_frames = self.total_frames;
        vp.selected_bone = self.selected_bone.clone();
        vp.bone_keyframes = self.bone_keyframes.clone();
        vp.bone_easing = self.easing;
        vp.use_bone_overrides = true;
        vp.facial_keyframes = self.facial_keyframes.clone();
        vp.use_facial_overrides = true;
        vp.face_cal_offset = self.face_cal_offset;
        vp.show_alt_bodygroups = self.show_alt_bodygroups;
        vp.char_pos = [0.0, 0.0, 0.0];
        vp.char_rot_deg = [0.0, 0.0, 0.0];
        vp.char_scale = 1.0;
        // The Animator shows the character on a clean backdrop only: a flat
        // colour or a single image (full cover or a flat panel), never a 3D
        // environment, VFX or post-FX.
        vp.bg_kind = self.bg_kind;
        vp.bg_color = self.bg_color;
        vp.bg_path = self.bg_image.clone();
        vp.bg_image_mode = if self.bg_image_skybox {
            crate::viewport3d::BgImageMode::Skybox
        } else {
            crate::viewport3d::BgImageMode::Panel
        };
        // Place the panel straight in front of the camera's default facing
        // (toward -Z), pushed back by the chosen distance, at the chosen height.
        vp.bg_panel_pos = [0.0, self.bg_panel_up, -self.bg_panel_dist];
        vp.bg_panel_height = self.bg_panel_height;
        vp.use_editor_channels = false;
        vp.particles.clear();
        vp.use_post_fx = false;
    }

    /// Apply a real facial expression preset (drives BOTH `FacialPose` + asymmetric channels
    /// AND subtle Character-Space `head`/`neck_0` attitude, scaled by `face_preset_intensity`).
    pub fn apply_facial_preset(&mut self, preset: &str, bones: &[String], basis: &BoneBasisMap) {
        self.push_undo();
        let f = self.current_frame.round() as i32;
        let head = find_primary_bone(bones, &["head"]);
        let neck = find_primary_bone(bones, &["neck_0", "neck"]);
        let intensity = if preset == "neutral" {
            1.0
        } else {
            self.face_preset_intensity.clamp(0.25, 1.50)
        };

        // Speech visemes only touch mouth/jaw channels so eyes, brows, and head pose stay intact!
        if let Some(vis) = match preset {
            "vis_a" => Some((0.72_f32, -0.10_f32, 0.25_f32, 0.30_f32, 0.05_f32)),
            "vis_e" => Some((0.28, -0.58, 0.15, 0.10, 0.35)),
            "vis_o" => Some((0.52, 0.82, 0.0, 0.18, -0.05)),
            "vis_m" => Some((0.0, 0.22, -0.25, -0.25, 0.0)),
            _ => None,
        } {
            let mut cur = self.eval_facial();
            cur.mouth_open = (vis.0 * intensity).clamp(0.0, 1.15);
            cur.mouth_pucker = (vis.1 * intensity).clamp(-1.15, 1.15);
            cur.upper_lip_up = (vis.2 * intensity).clamp(-1.0, 1.0);
            cur.lower_lip_dn = (vis.3 * intensity).clamp(-1.0, 1.0);
            cur.smile = (vis.4 * intensity).clamp(-1.15, 1.15);
            cur.smile_l = 0.0;
            cur.smile_r = 0.0;
            self.facial_keyframes.insert(f, cur);
            return;
        }

        let (raw_fp, head_char, neck_char) = match preset {
            "neutral" => (FacialPose::default(), [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            "happy" => (
                FacialPose {
                    smile: 0.78,
                    squint: 0.25,
                    brow_raise: 0.22,
                    cheek_puff: 0.12,
                    upper_lip_up: 0.10,
                    ..Default::default()
                },
                [-3.0, 5.0, -4.0],
                [-1.5, 2.5, -1.5],
            ),
            "angry" => (
                FacialPose {
                    smile: -0.45,
                    brow_angry: 0.92,
                    squint: 0.48,
                    sneer: 0.42,
                    mouth_open: 0.12,
                    upper_lip_up: 0.18,
                    ..Default::default()
                },
                [10.0, -3.5, -2.5],
                [4.0, -1.5, 0.0],
            ),
            "surprised" => (
                FacialPose {
                    brow_raise: 0.88,
                    eye_wide: 0.85,
                    mouth_open: 0.68,
                    mouth_pucker: 0.28,
                    ..Default::default()
                },
                [-7.5, 0.0, 0.0],
                [-3.0, 0.0, 0.0],
            ),
            "sad" => (
                FacialPose {
                    smile: -0.58,
                    brow_sad: 0.90,
                    blink_l: 0.25,
                    blink_r: 0.25,
                    lower_lip_dn: 0.15,
                    ..Default::default()
                },
                [12.0, 0.0, 6.0],
                [5.0, 0.0, 2.5],
            ),
            "wink" => (
                FacialPose {
                    smile: 0.55,
                    smile_l: 0.22,
                    blink_l: 1.0,
                    brow_r: 0.30,
                    cheek_puff: 0.10,
                    ..Default::default()
                },
                [-2.5, -7.0, 5.5],
                [0.0, -2.5, 2.0],
            ),
            "talk" => (
                FacialPose {
                    mouth_open: 0.58,
                    smile: 0.18,
                    brow_raise: 0.18,
                    mouth_pucker: 0.12,
                    upper_lip_up: 0.12,
                    ..Default::default()
                },
                [-2.5, 4.0, -2.5],
                [0.0, 1.5, 0.0],
            ),
            "suspicious" => (
                FacialPose {
                    squint: 0.65,
                    brow_angry: 0.35,
                    brow_l: 0.45,
                    brow_r: -0.35,
                    smile_r: -0.28,
                    mouth_shift: -0.22,
                    sneer: 0.18,
                    eye_gaze_x: 0.58,
                    ..Default::default()
                },
                [3.5, -11.0, 3.0],
                [1.5, -5.0, 0.0],
            ),
            "smirk" => (
                FacialPose {
                    smile_l: 0.78,
                    smile_r: -0.10,
                    brow_l: 0.32,
                    brow_r: -0.08,
                    squint: 0.22,
                    mouth_shift: 0.20,
                    ..Default::default()
                },
                [-3.0, 10.0, -5.0],
                [-1.5, 4.0, -2.0],
            ),
            _ => return,
        };

        let fp = if preset == "neutral" {
            raw_fp
        } else {
            raw_fp.scaled(intensity)
        };
        self.facial_keyframes.insert(f, fp);
        let h_sc = if preset == "neutral" { 1.0 } else { intensity.min(1.25) };
        if let Some(hb) = head {
            let (qw, qp) = basis_for(basis, &hb);
            let d = char_delta_to_bone_local(
                qw,
                qp,
                [head_char[0] * h_sc, head_char[1] * h_sc, head_char[2] * h_sc],
                [0.0; 3],
            );
            self.bone_keyframes.entry(hb).or_default().insert(f, d);
        }
        if let Some(nb) = neck {
            let (qw, qp) = basis_for(basis, &nb);
            let d = char_delta_to_bone_local(
                qw,
                qp,
                [neck_char[0] * h_sc, neck_char[1] * h_sc, neck_char[2] * h_sc],
                [0.0; 3],
            );
            self.bone_keyframes.entry(nb).or_default().insert(f, d);
        }
    }

    /// Directly manipulate facial expressions from a 3D Face Control Pin drag.
    /// `dx_face` (+ = toward character Left / +X) and `dy_face` (+ = toward character Up / +Y)
    /// are camera-aligned deltas normalized by projected face size so drag speed is consistent at any zoom.
    pub fn apply_face_pin_drag(&mut self, pin_id: &str, dx_face: f32, dy_face: f32) {
        let mut fp = self.eval_facial();
        let mir = self.face_mirror;
        let sx = dx_face * 1.45;
        let sy = dy_face * 1.65;

        match pin_id {
            "brow_in_l" | "brow_in_r" => {
                let is_l = pin_id == "brow_in_l";
                let inward = if is_l { -sx } else { sx };
                if mir {
                    // Drag down/inward -> angry furrow; drag up -> sad inner lift / brow raise
                    if sy < 0.0 || inward > 0.0 {
                        let pull = (-sy * 0.85 + inward.max(0.0) * 0.75).max(0.0);
                        if fp.brow_sad > 0.0 {
                            let take = fp.brow_sad.min(pull);
                            fp.brow_sad -= take;
                            fp.brow_angry = (fp.brow_angry + (pull - take)).clamp(0.0, 1.15);
                        } else {
                            fp.brow_angry = (fp.brow_angry + pull).clamp(0.0, 1.15);
                        }
                    }
                    if sy > 0.0 || inward < 0.0 {
                        let lift = (sy * 0.85 + (-inward).max(0.0) * 0.45).max(0.0);
                        if fp.brow_angry > 0.0 {
                            let take = fp.brow_angry.min(lift);
                            fp.brow_angry -= take;
                            fp.brow_sad = (fp.brow_sad + (lift - take)).clamp(0.0, 1.15);
                        } else {
                            fp.brow_sad = (fp.brow_sad + lift).clamp(0.0, 1.15);
                        }
                    }
                } else {
                    if is_l {
                        fp.brow_l = (fp.brow_l + sy).clamp(-1.15, 1.15);
                    } else {
                        fp.brow_r = (fp.brow_r + sy).clamp(-1.15, 1.15);
                    }
                    fp.brow_angry = (fp.brow_angry + inward * 0.8).clamp(0.0, 1.15);
                }
            }
            "brow_out_l" | "brow_out_r" => {
                let is_l = pin_id == "brow_out_l";
                if mir {
                    fp.brow_raise = (fp.brow_raise + sy).clamp(-1.15, 1.15);
                    fp.brow_l *= 0.85;
                    fp.brow_r *= 0.85;
                    if fp.brow_l.abs() < 0.01 {
                        fp.brow_l = 0.0;
                    }
                    if fp.brow_r.abs() < 0.01 {
                        fp.brow_r = 0.0;
                    }
                } else if is_l {
                    fp.brow_l = (fp.brow_l + sy).clamp(-1.15, 1.15);
                } else {
                    fp.brow_r = (fp.brow_r + sy).clamp(-1.15, 1.15);
                }
            }
            "lid_l" | "lid_r" => {
                let is_l = pin_id == "lid_l";
                let apply_lid = |blink: &mut f32, wide: &mut f32, dy: f32| {
                    if dy < 0.0 {
                        // Dragging down: reduce eye_wide first, then close eyelid
                        let amt = -dy * 1.15;
                        let take = (*wide).min(amt);
                        *wide -= take;
                        *blink = (*blink + (amt - take)).clamp(0.0, 1.0);
                    } else if dy > 0.0 {
                        // Dragging up: open eyelid first, then widen eye
                        let amt = dy * 1.15;
                        let take = (*blink).min(amt);
                        *blink -= take;
                        *wide = (*wide + (amt - take)).clamp(0.0, 1.15);
                    }
                };
                if mir {
                    let mut b = (fp.blink_l + fp.blink_r) * 0.5;
                    apply_lid(&mut b, &mut fp.eye_wide, sy);
                    fp.blink_l = b;
                    fp.blink_r = b;
                } else if is_l {
                    apply_lid(&mut fp.blink_l, &mut fp.eye_wide, sy);
                } else {
                    apply_lid(&mut fp.blink_r, &mut fp.eye_wide, sy);
                }
            }
            "gaze" => {
                fp.eye_gaze_x = (fp.eye_gaze_x + sx * 1.25).clamp(-1.0, 1.0);
                fp.eye_gaze_y = (fp.eye_gaze_y + sy * 1.25).clamp(-1.0, 1.0);
            }
            "cheek_l" | "cheek_r" => {
                let is_l = pin_id == "cheek_l";
                let outward = if is_l { sx } else { -sx };
                fp.cheek_puff = (fp.cheek_puff + outward * 1.10).clamp(-1.15, 1.15);
                fp.squint = (fp.squint + sy * 0.95).clamp(0.0, 1.15);
            }
            "mouth_l" | "mouth_r" => {
                let is_l = pin_id == "mouth_l";
                let outward = if is_l { sx } else { -sx };
                if mir {
                    fp.smile = (fp.smile + sy * 1.10).clamp(-1.15, 1.15);
                    fp.smile_l *= 0.85;
                    fp.smile_r *= 0.85;
                    if fp.smile_l.abs() < 0.01 {
                        fp.smile_l = 0.0;
                    }
                    if fp.smile_r.abs() < 0.01 {
                        fp.smile_r = 0.0;
                    }
                } else if is_l {
                    fp.smile_l = (fp.smile_l + sy * 1.15).clamp(-1.15, 1.15);
                } else {
                    fp.smile_r = (fp.smile_r + sy * 1.15).clamp(-1.15, 1.15);
                }
                // Dragging corners inward puckers lips; dragging outward widens them
                fp.mouth_pucker = (fp.mouth_pucker - outward * 1.05).clamp(-1.15, 1.15);
            }
            "upper_lip" => {
                fp.upper_lip_up = (fp.upper_lip_up + sy * 1.10).clamp(-1.0, 1.0);
                if sy > 0.0 && fp.upper_lip_up > 0.25 {
                    fp.sneer = (fp.sneer + sy * 0.65).clamp(0.0, 1.15);
                } else if sy < 0.0 && fp.sneer > 0.0 {
                    fp.sneer = (fp.sneer + sy * 0.85).clamp(0.0, 1.15);
                }
                fp.mouth_shift = (fp.mouth_shift + sx * 1.05).clamp(-1.0, 1.0);
            }
            "jaw" => {
                fp.mouth_open = (fp.mouth_open - sy * 1.05).clamp(0.0, 1.15);
                fp.jaw_shift = (fp.jaw_shift + sx * 1.05).clamp(-1.0, 1.0);
            }
            _ => return,
        }

        self.set_facial_pose(fp);
    }

    /// Right-clicking any 3D Face Control Pin resets just that pin's channels cleanly to neutral.
    pub fn reset_face_pin(&mut self, pin_id: &str) {
        self.push_undo();
        let mut fp = self.eval_facial();
        let mir = self.face_mirror;
        match pin_id {
            "brow_in_l" | "brow_in_r" => {
                fp.brow_angry = 0.0;
                fp.brow_sad = 0.0;
                if !mir {
                    if pin_id == "brow_in_l" {
                        fp.brow_l = 0.0;
                    } else {
                        fp.brow_r = 0.0;
                    }
                }
            }
            "brow_out_l" | "brow_out_r" => {
                if mir {
                    fp.brow_raise = 0.0;
                    fp.brow_l = 0.0;
                    fp.brow_r = 0.0;
                } else if pin_id == "brow_out_l" {
                    fp.brow_l = 0.0;
                } else {
                    fp.brow_r = 0.0;
                }
            }
            "lid_l" | "lid_r" => {
                if mir {
                    fp.blink_l = 0.0;
                    fp.blink_r = 0.0;
                    fp.eye_wide = 0.0;
                } else if pin_id == "lid_l" {
                    fp.blink_l = 0.0;
                } else {
                    fp.blink_r = 0.0;
                }
            }
            "gaze" => {
                fp.eye_gaze_x = 0.0;
                fp.eye_gaze_y = 0.0;
            }
            "cheek_l" | "cheek_r" => {
                fp.cheek_puff = 0.0;
                fp.squint = 0.0;
            }
            "mouth_l" | "mouth_r" => {
                if mir {
                    fp.smile = 0.0;
                    fp.smile_l = 0.0;
                    fp.smile_r = 0.0;
                    fp.mouth_pucker = 0.0;
                } else if pin_id == "mouth_l" {
                    fp.smile_l = 0.0;
                } else {
                    fp.smile_r = 0.0;
                }
            }
            "upper_lip" => {
                fp.upper_lip_up = 0.0;
                fp.sneer = 0.0;
                fp.mouth_shift = 0.0;
            }
            "jaw" => {
                fp.mouth_open = 0.0;
                fp.jaw_shift = 0.0;
                fp.lower_lip_dn = 0.0;
            }
            _ => return,
        }
        self.set_facial_pose(fp);
    }

    pub fn face_pin_label_key(pin_id: &str) -> &'static str {
        match pin_id {
            "brow_in_l" => "an_pin_brow_in_l",
            "brow_in_r" => "an_pin_brow_in_r",
            "brow_out_l" => "an_pin_brow_out_l",
            "brow_out_r" => "an_pin_brow_out_r",
            "lid_l" => "an_pin_lid_l",
            "lid_r" => "an_pin_lid_r",
            "gaze" => "an_pin_gaze",
            "cheek_l" => "an_pin_cheek_l",
            "cheek_r" => "an_pin_cheek_r",
            "mouth_l" => "an_pin_mouth_l",
            "mouth_r" => "an_pin_mouth_r",
            "upper_lip" => "an_pin_upper_lip",
            "jaw" => "an_pin_jaw",
            _ => "an_tab_facial",
        }
    }

    pub fn face_pin_hint_key(pin_id: &str) -> &'static str {
        match pin_id {
            "brow_in_l" | "brow_in_r" => "an_pin_hint_brow_in",
            "brow_out_l" | "brow_out_r" => "an_pin_hint_brow_out",
            "lid_l" | "lid_r" => "an_pin_hint_lid",
            "gaze" => "an_pin_hint_gaze",
            "cheek_l" | "cheek_r" => "an_pin_hint_cheek",
            "mouth_l" | "mouth_r" => "an_pin_hint_mouth",
            "upper_lip" => "an_pin_hint_upper_lip",
            "jaw" => "an_pin_hint_jaw",
            _ => "an_face_pins_hint",
        }
    }
}

pub fn mirror_delta_with_basis(
    src_bone: &str,
    dst_bone: &str,
    src_local: BonePoseDelta,
    basis: &BoneBasisMap,
) -> BonePoseDelta {
    let (qw_s, qp_s) = basis_for(basis, src_bone);
    let (qw_d, qp_d) = basis_for(basis, dst_bone);
    let (c_rot, c_pos) = bone_local_to_char_delta(qw_s, qp_s, src_local);
    // Mirror across character YZ symmetry plane (+X = Left): keep Pitch X, flip Yaw Y & Roll Z & pos X.
    let m_rot = [c_rot[0], -c_rot[1], -c_rot[2]];
    let m_pos = [-c_pos[0], c_pos[1], c_pos[2]];
    char_delta_to_bone_local(qw_d, qp_d, m_rot, m_pos)
}

pub fn is_zero_delta(d: &BonePoseDelta) -> bool {
    d.rot_deg.iter().all(|v| v.abs() < 1e-4) && d.pos_offset.iter().all(|v| v.abs() < 1e-5)
}

pub fn is_facial_bone(name: &str) -> bool {
    let b = name.to_lowercase();
    b.contains("head")
        || b.contains("neck")
        || b.contains("jaw")
        || b.contains("eye")
        || b.contains("brow")
        || b.contains("lid")
        || b.contains("lip")
        || b.contains("mouth")
        || b.contains("cheek")
        || b.contains("nose")
        || b.contains("nostril")
        || b.contains("squint")
        || b.contains("tongue")
        || b.contains("chin")
        || b.contains("ear")
        || b.contains("hair")
        || b.contains("face")
        || b.contains("teeth")
        || b.contains("smile")
        || b.contains("frown")
}

/// Which Pose grid body part a bone belongs to (first matching specific part;
/// used to keep the side-panel grid in sync with a joint clicked in 3D).
pub fn body_part_of_bone(bone: &str) -> Option<AnimatorBoneGroup> {
    AnimatorBoneGroup::PARTS
        .iter()
        .copied()
        .find(|&g| matches_animator_bone_group(bone, g))
}

/// True if `b` (lowercase) contains `_<side>` used as a left/right marker, i.e.
/// `_l` or `_r` followed by the end of the name or a non-letter (so `arm_lower_R`
/// is right-only: the `_l` inside "lower" is not a side token, the trailing `_r` is).
fn has_side_token(b: &str, side: char) -> bool {
    let bytes = b.as_bytes();
    let pat = [b'_', side as u8];
    let mut i = 0;
    while i + 2 <= bytes.len() {
        if bytes[i] == pat[0] && bytes[i + 1] == pat[1] {
            match bytes.get(i + 2) {
                None => return true,
                Some(c) if !c.is_ascii_alphabetic() => return true,
                _ => {}
            }
        }
        i += 1;
    }
    false
}

pub fn matches_animator_bone_group(bone: &str, group: AnimatorBoneGroup) -> bool {
    let b = bone.to_lowercase();
    let is_left = has_side_token(&b, 'l') || b.contains("left") || b.ends_with(".l");
    let is_right = has_side_token(&b, 'r') || b.contains("right") || b.ends_with(".r");
    let is_hand =
        b.contains("hand") || b.contains("finger") || b.contains("thumb") || b.contains("wrist");
    let is_arm = b.contains("arm")
        || b.contains("clavicle")
        || b.contains("shoulder")
        || b.contains("elbow")
        || b.contains("scapula");
    let is_leg = b.contains("leg")
        || b.contains("thigh")
        || b.contains("calf")
        || b.contains("knee")
        || b.contains("foot")
        || b.contains("ankle")
        || b.contains("ball")
        || b.contains("toe");
    let is_torso = b.contains("spine")
        || b.contains("pelvis")
        || b.contains("chest")
        || b.contains("hips")
        || b.contains("root_motion");
    let is_face = is_facial_bone(bone);

    match group {
        AnimatorBoneGroup::All => true,
        AnimatorBoneGroup::Face => is_face,
        AnimatorBoneGroup::Torso => is_torso,
        AnimatorBoneGroup::ArmL => is_left && (is_arm || is_hand),
        AnimatorBoneGroup::ArmR => is_right && (is_arm || is_hand),
        AnimatorBoneGroup::Hands => is_hand,
        AnimatorBoneGroup::Legs => is_leg,
        AnimatorBoneGroup::Props => !is_face && !is_torso && !is_arm && !is_hand && !is_leg,
    }
}

pub fn find_primary_bone(bones: &[String], patterns: &[&str]) -> Option<String> {
    for pat in patterns {
        let pat_lo = pat.to_lowercase();
        if let Some(found) = bones.iter().find(|b| b.to_lowercase() == pat_lo) {
            return Some(found.clone());
        }
    }
    for pat in patterns {
        let pat_lo = pat.to_lowercase();
        if let Some(found) = bones.iter().find(|b| {
            let bl = b.to_lowercase();
            bl.contains(&pat_lo)
                && !bl.contains("_end")
                && !bl.contains("twist")
                && !bl.contains("iktarget")
                && !bl.contains("aim")
                && !bl.starts_with("prop_")
                && !bl.contains("helper")
                && !bl.contains("_fx")
        }) {
            return Some(found.clone());
        }
    }
    None
}

pub fn mirror_bone_name(name: &str) -> Option<String> {
    if let Some(s) = name.strip_suffix("_L") {
        return Some(format!("{s}_R"));
    }
    if let Some(s) = name.strip_suffix("_R") {
        return Some(format!("{s}_L"));
    }
    if let Some(s) = name.strip_suffix("_l") {
        return Some(format!("{s}_r"));
    }
    if let Some(s) = name.strip_suffix("_r") {
        return Some(format!("{s}_l"));
    }
    if let Some(s) = name.strip_suffix(".L") {
        return Some(format!("{s}.R"));
    }
    if let Some(s) = name.strip_suffix(".R") {
        return Some(format!("{s}.L"));
    }
    if name.contains("_L_") {
        return Some(name.replacen("_L_", "_R_", 1));
    }
    if name.contains("_R_") {
        return Some(name.replacen("_R_", "_L_", 1));
    }
    if name.contains("Left") {
        return Some(name.replacen("Left", "Right", 1));
    }
    if name.contains("Right") {
        return Some(name.replacen("Right", "Left", 1));
    }
    None
}

// ── File storage & sharing (strictly inside <project_root>/assets/animations) ──

pub fn custom_anims_dir(root: &Path) -> PathBuf {
    root.join("assets/animations")
}

pub fn default_anims_dir(root: &Path) -> PathBuf {
    root.join("assets/default_animations")
}

pub fn sanitize_anim_stem(name: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('_');
            prev_sep = true;
        }
    }
    let cleaned = out.trim_matches('_').to_string();
    if cleaned.is_empty() {
        "custom_anim".to_string()
    } else {
        cleaned
    }
}

fn ensure_path_inside_root(path: &Path, root: &Path) -> Result<(), String> {
    let path_str = path.to_string_lossy().to_lowercase();
    if path_str.contains("steamapps") {
        return Err("Safety block: refusing to access steamapps.".to_string());
    }
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let check_target = if path.exists() {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    } else if let Some(parent) = path.parent() {
        parent
            .canonicalize()
            .unwrap_or_else(|_| parent.to_path_buf())
            .join(path.file_name().unwrap_or_default())
    } else {
        path.to_path_buf()
    };
    if !check_target.starts_with(&root_canon) {
        return Err(format!(
            "Safety block: output must stay inside {}",
            root_canon.display()
        ));
    }
    Ok(())
}

pub fn save_custom_animation(root: &Path, anim: &CustomAnimation) -> Result<PathBuf, String> {
    let dir = custom_anims_dir(root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating animations folder: {e}"))?;
    let stem = sanitize_anim_stem(&anim.name);
    let dst = dir.join(format!("{stem}.sofanim.json"));
    ensure_path_inside_root(&dst, root)?;
    let json = serde_json::to_string_pretty(anim)
        .map_err(|e| format!("Failed serializing animation: {e}"))?;
    fs::write(&dst, format!("{json}\n")).map_err(|e| format!("Failed writing animation: {e}"))?;
    Ok(dst)
}

pub fn scan_custom_animations(root: &Path) -> Vec<SavedAnimEntry> {
    let mut entries = Vec::new();
    for (dir, is_builtin) in [
        (custom_anims_dir(root), false),
        (default_anims_dir(root), true),
    ] {
        if !dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        collect_sofanim_files(&dir, &mut files);
        for p in files {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(anim) = serde_json::from_str::<CustomAnimation>(&raw) {
                    entries.push(SavedAnimEntry {
                        path: p,
                        anim,
                        is_builtin,
                    });
                }
            }
        }
    }
    // Show user animations first, then built-in Deadlock defaults (alphabetically within each group).
    entries.sort_by(|a, b| {
        a.is_builtin
            .cmp(&b.is_builtin)
            .then_with(|| a.anim.name.to_lowercase().cmp(&b.anim.name.to_lowercase()))
    });
    entries
}

fn collect_sofanim_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return; };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_sofanim_files(&p, out);
        } else if p.is_file() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.ends_with(".sofanim.json") {
                out.push(p);
            }
        }
    }
}

pub fn import_custom_animation_file(
    root: &Path,
    src: &Path,
) -> Result<(PathBuf, CustomAnimation), String> {
    let raw = fs::read_to_string(src).map_err(|e| format!("Failed reading file: {e}"))?;
    import_custom_animation_json(root, &raw)
}

pub fn import_custom_animation_json(
    root: &Path,
    raw_json: &str,
) -> Result<(PathBuf, CustomAnimation), String> {
    let anim: CustomAnimation = serde_json::from_str(raw_json.trim())
        .map_err(|e| format!("Invalid .sofanim.json animation data: {e}"))?;
    let dst = save_custom_animation(root, &anim)?;
    Ok((dst, anim))
}

pub fn delete_custom_animation(root: &Path, path: &Path) -> Result<(), String> {
    let dir = custom_anims_dir(root);
    ensure_path_inside_root(path, &dir)?;
    fs::remove_file(path).map_err(|e| format!("Failed deleting animation: {e}"))
}


#[cfg(test)]
mod animator_tests {
    use super::*;

    #[test]
    fn body_part_of_bone_classifies_common_source2_joints() {
        assert_eq!(body_part_of_bone("spine_2"), Some(AnimatorBoneGroup::Torso));
        assert_eq!(body_part_of_bone("arm_upper_L"), Some(AnimatorBoneGroup::ArmL));
        assert_eq!(body_part_of_bone("arm_lower_R"), Some(AnimatorBoneGroup::ArmR));
        assert_eq!(body_part_of_bone("leg_calf_L"), Some(AnimatorBoneGroup::Legs));
        assert_eq!(body_part_of_bone("head"), Some(AnimatorBoneGroup::Face));
    }

    #[test]
    fn shift_drag_poses_selected_bone_and_keys_it() {
        let mut st = AnimatorState::default();
        st.auto_key = true;
        st.current_frame = 5.0;
        let wr = Quat::IDENTITY;
        let right = glam::Vec3::X;
        let up = glam::Vec3::Y;
        // A horizontal drag must rotate the bone and store a keyframe at frame 5.
        st.pose_bone_from_drag("arm_upper_L", wr, right, up, 40.0, 0.0);
        let tr = st.bone_keyframes.get("arm_upper_L").expect("bone track created");
        assert!(tr.contains_key(&5), "drag should key the current frame");
        let d = &tr[&5];
        let moved = d.rot_deg.iter().any(|v| v.abs() > 1.0);
        assert!(moved, "drag should rotate the bone, got {:?}", d.rot_deg);
    }

    #[test]
    fn mirror_bone_pairs_source2_names() {
        assert_eq!(mirror_bone_name("arm_upper_L").as_deref(), Some("arm_upper_R"));
        assert_eq!(mirror_bone_name("eye_0_R").as_deref(), Some("eye_0_L"));
        assert_eq!(
            mirror_bone_name("arm_upper_L_TWIST").as_deref(),
            Some("arm_upper_R_TWIST")
        );
        assert_eq!(mirror_bone_name("head"), None);
        assert_eq!(mirror_bone_name("jaw_0"), None);
    }

    #[test]
    fn haze_head_char_space_maps_nod_to_local_z_and_turn_to_local_x() {
        // Source 2 Haze `head`: local +X = World +Y (Up), local +Y = World +Z (Fwd), local +Z = World +X (Left)
        let q_haze_head = Quat::from_mat3(&glam::Mat3::from_cols(
            glam::Vec3::Y,
            glam::Vec3::Z,
            glam::Vec3::X,
        ));
        let nod = char_delta_to_bone_local(q_haze_head, q_haze_head, [20.0, 0.0, 0.0], [0.0; 3]);
        assert!(nod.rot_deg[0].abs() < 1e-2);
        assert!(nod.rot_deg[1].abs() < 1e-2);
        assert!((nod.rot_deg[2] - 20.0).abs() < 1e-2);

        let turn = char_delta_to_bone_local(q_haze_head, q_haze_head, [0.0, 30.0, 0.0], [0.0; 3]);
        assert!((turn.rot_deg[0] - 30.0).abs() < 1e-2);
        assert!(turn.rot_deg[1].abs() < 1e-2);
        assert!(turn.rot_deg[2].abs() < 1e-2);

        let (back_rot, _) = bone_local_to_char_delta(q_haze_head, q_haze_head, turn);
        assert!((back_rot[1] - 30.0).abs() < 1e-2);
    }

    #[test]
    fn sofanim_roundtrip_with_facial_and_bones() {
        let tmp_root = std::env::temp_dir().join(format!(
            "sof_anim_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&tmp_root).unwrap();

        let mut st = AnimatorState::default();
        st.anim_name = "Haze Angry Glare".to_string();
        st.author = "creator".to_string();
        st.category = CustomAnimCategory::Facial;
        st.fps = 30;
        st.total_frames = 45;
        st.easing = AnimEasing::Smooth;
        let basis = BoneBasisMap::new();
        let bones = vec!["neck_0".to_string(), "head".to_string()];
        st.current_frame = 1.0;
        st.apply_facial_preset("neutral", &bones, &basis);
        st.current_frame = 21.0;
        st.apply_facial_preset("angry", &bones, &basis);

        let anim = st.to_custom_animation();
        assert_eq!(anim.clip_name(), "custom/Haze Angry Glare");
        assert_eq!(anim.facial_keyframes.len(), 2);

        let saved_path = save_custom_animation(&tmp_root, &anim).unwrap();
        assert!(saved_path.ends_with("assets/animations/haze_angry_glare.sofanim.json"));

        let scanned = scan_custom_animations(&tmp_root);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].anim.facial_keyframes.len(), 2);
        let mid_fp = eval_facial_pose(&scanned[0].anim.facial_keyframes, 11.0, AnimEasing::Smooth);
        assert!((mid_fp.brow_angry - 0.46).abs() < 1e-3);

        delete_custom_animation(&tmp_root, &saved_path).unwrap();
        assert!(scan_custom_animations(&tmp_root).is_empty());
        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn face_pin_drag_mirror_asymmetric_reset_and_visemes() {
        let mut st = AnimatorState::default();
        st.face_mirror = true;
        // Mirrored mouth corner drag upward smiles symmetrically
        st.apply_face_pin_drag("mouth_l", 0.0, 0.35);
        let fp = st.eval_facial();
        assert!(fp.smile > 0.3);
        assert!((fp.eff_smile_l() - fp.eff_smile_r()).abs() < 1e-4);

        // Turn off mirror -> asymmetric smirk on left mouth corner only
        st.face_mirror = false;
        st.apply_face_pin_drag("mouth_l", 0.0, 0.25);
        let fp2 = st.eval_facial();
        assert!(fp2.eff_smile_l() > fp2.eff_smile_r() + 0.2);

        // Right-click reset on mouth_l clears only left corner while preserving right
        st.reset_face_pin("mouth_l");
        let fp3 = st.eval_facial();
        assert_eq!(fp3.smile_l, 0.0);

        // Drag gaze pin & verify jaw drag opens mouth cleanly
        st.apply_face_pin_drag("gaze", 0.3, -0.2);
        st.apply_face_pin_drag("jaw", 0.0, -0.35);
        let fp4 = st.eval_facial();
        assert!(fp4.eye_gaze_x > 0.3);
        assert!(fp4.eye_gaze_y < -0.2);
        assert!(fp4.mouth_open > 0.3);

        // Viseme preserves eye gaze & brow pose while shaping only the mouth
        let bones = vec!["head".to_string()];
        let basis = BoneBasisMap::new();
        st.apply_facial_preset("vis_o", &bones, &basis);
        let fp5 = st.eval_facial();
        assert!(fp5.mouth_pucker > 0.6);
        assert!((fp5.eye_gaze_x - fp4.eye_gaze_x).abs() < 1e-4);
    }

    #[test]
    fn bundled_default_deadlock_animations_load_cleanly() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let entries = scan_custom_animations(root);
        let builtins: Vec<_> = entries.iter().filter(|e| e.is_builtin).collect();
        assert!(
            builtins.len() >= 6,
            "expected at least 6 bundled default Deadlock animations/dances, found {}",
            builtins.len()
        );
        for e in &builtins {
            assert!(!e.anim.name.is_empty());
            assert!(e.anim.fps >= 24);
            assert!(e.anim.total_frames >= 30);
            assert!(
                !e.anim.bone_keyframes.is_empty() && !e.anim.facial_keyframes.is_empty(),
                "default anim '{}' should include both bone and facial keyframes",
                e.anim.name
            );
        }
        assert!(
            builtins.iter().any(|e| e.anim.name.to_lowercase().contains("dance")),
            "default pack must include dance animations"
        );
    }

    #[test]
    fn dragging_a_key_over_another_keeps_it() {
        let pose = |x: f32| BonePoseDelta { rot_deg: [x, 0.0, 0.0], ..Default::default() };
        let mut st = AnimatorState::default();
        let tr = st.bone_keyframes.entry("head".to_string()).or_default();
        tr.insert(1, pose(1.0));
        tr.insert(30, pose(30.0));
        st.facial_keyframes.insert(1, FacialPose::default());
        st.facial_keyframes.insert(30, FacialPose::default());

        // Drag frame 1 -> 30 -> 45 -> 60, one step per pointer move.
        for (a, b) in [(1, 30), (30, 45), (45, 60)] {
            st.move_all_keys_on_frame(a, b);
            if b == 30 {
                assert_eq!(st.bone_keyframes["head"][&30].rot_deg[0], 1.0);
            }
        }
        st.key_stash = KeyStash::default(); // drop
        let tr = &st.bone_keyframes["head"];
        assert_eq!(tr.keys().copied().collect::<Vec<_>>(), vec![30, 60]);
        assert_eq!(tr[&30].rot_deg[0], 30.0);
        assert_eq!(tr[&60].rot_deg[0], 1.0);
        assert_eq!(st.facial_keyframes.keys().copied().collect::<Vec<_>>(), vec![30, 60]);

        // Single bone key: drop on top of another replaces it.
        let tr = st.bone_keyframes.get_mut("head").unwrap();
        tr.insert(10, pose(10.0));
        st.move_bone_key_step("head", 10, 30);
        st.key_stash = KeyStash::default();
        assert_eq!(st.bone_keyframes["head"][&30].rot_deg[0], 10.0);
        assert_eq!(st.bone_keyframes["head"].len(), 2);
    }

    #[test]
    fn keyframe_selection_move_and_delete_works() {
        let mut st = AnimatorState::default();
        st.facial_keyframes.insert(10, FacialPose::default());
        st.bone_keyframes
            .entry("head".to_string())
            .or_default()
            .insert(10, BonePoseDelta::default());
        st.bone_keyframes
            .entry("spine_0".to_string())
            .or_default()
            .insert(20, BonePoseDelta::default());

        // Move all keys at frame 10 -> 15
        st.move_all_keys_on_frame(10, 15);
        assert!(!st.facial_keyframes.contains_key(&10));
        assert!(st.facial_keyframes.contains_key(&15));
        assert!(st.bone_keyframes["head"].contains_key(&15));

        // Delete selected bone key at 20
        st.selected_key = Some(SelectedAnimatorKey::Bone {
            bone: "spine_0".to_string(),
            frame: 20,
        });
        assert!(st.delete_selected_key());
        assert!(!st.bone_keyframes["spine_0"].contains_key(&20));

        // Undo restores deleted key
        st.undo();
        assert!(st.bone_keyframes["spine_0"].contains_key(&20));
    }
}

#[cfg(test)]
mod default_pack_tests {
    use super::*;

    /// Every bundled program animation must parse, loop seamlessly and stay in range.
    #[test]
    fn bundled_default_animations_parse_and_loop() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let entries: Vec<_> = scan_custom_animations(root).into_iter().filter(|e| e.is_builtin).collect();
        let names: Vec<&str> = entries.iter().map(|e| e.anim.name.as_str()).collect();
        for want in ["Bounce & Clap", "Arm Wave Flow", "Hype Jump", "Shoulder Shimmy Step", "Point & Pose", "Side Shuffle Groove"] {
            assert!(names.iter().any(|n| n.contains(want)), "missing {want}: {names:?}");
        }
        for e in &entries {
            let a = &e.anim;
            assert!(a.total_frames >= 2 && a.fps > 0, "{}", a.name);
            for (bone, track) in &a.bone_keyframes {
                for (&f, _) in track {
                    assert!(f >= 1 && f <= a.total_frames, "{} {bone} key {f} out of range", a.name);
                }
                if a.looping && a.name.contains("Default:") && track.contains_key(&1) {
                    if let Some(last) = track.get(&a.total_frames) {
                        let first = &track[&1];
                        assert_eq!(format!("{first:?}"), format!("{last:?}"), "{} {bone} loop seam", a.name);
                    }
                }
            }
        }
    }
}
