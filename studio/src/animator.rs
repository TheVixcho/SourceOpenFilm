use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use crate::viewport3d::{
    bone_local_to_char_delta, char_delta_to_bone_local, eval_bone_delta_eased, eval_facial_pose,
    AnimEasing, BackgroundKind, BonePoseDelta, CustomAnimCategory, CustomAnimation, FaceCalOffset,
    FaceCalibration, FacialPose, ViewportSettings,
};
use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use glam::Quat;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub type BoneBasisMap = HashMap<String, (Quat, Quat)>;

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

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Debug, Default, PartialEq)]
pub enum AnimatorTimelineDrag {
    #[default]
    None,
    Scrub,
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
}

pub struct AnimatorState {
    pub sub_tab: AnimatorSubTab,
    pub bone_group: AnimatorBoneGroup,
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
    pub face_mirror: bool,
    pub active_face_pin: Option<&'static str>,
    pub face_preset_intensity: f32,
    pub face_cal_offset: FaceCalOffset,
    pub show_alt_bodygroups: bool,
    pub selected_bone: Option<String>,
    pub bone_search: String,
    pub library_search: String,
    pub pose_clipboard: HashMap<String, BonePoseDelta>,
    pub facial_clipboard: Option<FacialPose>,
    undo_stack: Vec<UndoSnapshot>,
    pub show_paste_json: bool,
    pub paste_json_buf: String,
    pub timeline_drag: AnimatorTimelineDrag,
    pub status_banner: Option<(String, bool)>,
}

impl Default for AnimatorState {
    fn default() -> Self {
        Self {
            sub_tab: AnimatorSubTab::Facial,
            bone_group: AnimatorBoneGroup::All,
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
            face_mirror: true,
            active_face_pin: None,
            face_preset_intensity: 1.0,
            face_cal_offset: FaceCalOffset::default(),
            show_alt_bodygroups: false,
            selected_bone: None,
            bone_search: String::new(),
            library_search: String::new(),
            pose_clipboard: HashMap::new(),
            facial_clipboard: None,
            undo_stack: Vec::new(),
            show_paste_json: false,
            paste_json_buf: String::new(),
            timeline_drag: AnimatorTimelineDrag::None,
            status_banner: None,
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
        self.sub_tab = match anim.category {
            CustomAnimCategory::Facial => AnimatorSubTab::Facial,
            CustomAnimCategory::Pose | CustomAnimCategory::FullBody => AnimatorSubTab::Pose,
        };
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
        vp.bg_kind = BackgroundKind::None;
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

    /// Apply a full-body pose preset in exact Character Space (`+X Left`, `+Y Up`, `+Z Forward`)
    /// calibrated directly on Haze GLB's universal Deadlock skeleton!
    pub fn apply_pose_preset(&mut self, preset: &str, bones: &[String], basis: &BoneBasisMap) {
        self.push_undo();
        let f = self.current_frame.round() as i32;

        let spine0 = find_primary_bone(bones, &["spine_0"]);
        let spine1 = find_primary_bone(bones, &["spine_1"]);
        let spine2 = find_primary_bone(bones, &["spine_2"]);
        let neck = find_primary_bone(bones, &["neck_0", "neck"]);
        let head = find_primary_bone(bones, &["head"]);
        let clav_l = find_primary_bone(bones, &["clavicle_l"]);
        let arm_u_l = find_primary_bone(bones, &["arm_upper_l"]);
        let arm_l_l = find_primary_bone(bones, &["arm_lower_l"]);
        let hand_l = find_primary_bone(bones, &["hand_l"]);
        let clav_r = find_primary_bone(bones, &["clavicle_r"]);
        let arm_u_r = find_primary_bone(bones, &["arm_upper_r"]);
        let arm_l_r = find_primary_bone(bones, &["arm_lower_r"]);
        let hand_r = find_primary_bone(bones, &["hand_r"]);
        let leg_u_l = find_primary_bone(bones, &["leg_upper_l"]);
        let leg_l_l = find_primary_bone(bones, &["leg_lower_l"]);
        let leg_u_r = find_primary_bone(bones, &["leg_upper_r"]);
        let leg_l_r = find_primary_bone(bones, &["leg_lower_r"]);

        let mut set_c = |opt: &Option<String>, char_rot: [f32; 3]| {
            if let Some(b) = opt {
                let (qw, qp) = basis_for(basis, b);
                let d = char_delta_to_bone_local(qw, qp, char_rot, [0.0; 3]);
                self.bone_keyframes.entry(b.clone()).or_default().insert(f, d);
            }
        };

        // Note: On Haze/Deadlock rest pose, arms hang down-and-slightly-out (~18 deg from -Y).
        // Character space: -pitch lifts arm/leg FORWARD (+Z), +pitch bends knee BACK (-Z);
        // +roll raises Left arm OUT/UP (+X), -roll raises Right arm OUT/UP (-X).
        match preset {
            "neutral" => {
                for b in [
                    &spine0, &spine1, &spine2, &neck, &head, &clav_l, &arm_u_l, &arm_l_l, &hand_l,
                    &clav_r, &arm_u_r, &arm_l_r, &hand_r, &leg_u_l, &leg_l_l, &leg_u_r, &leg_l_r,
                ] {
                    set_c(b, [0.0, 0.0, 0.0]);
                }
            }
            "relaxed" => {
                set_c(&spine0, [2.0, -4.0, 2.0]);
                set_c(&spine1, [3.0, -3.0, 1.0]);
                set_c(&spine2, [-3.0, 4.0, -2.0]);
                set_c(&neck, [-2.0, 3.0, 0.0]);
                set_c(&head, [-3.0, 6.0, -3.0]);
                set_c(&arm_u_l, [-6.0, 0.0, -14.0]);
                set_c(&arm_l_l, [-18.0, 0.0, 0.0]);
                set_c(&arm_u_r, [-6.0, 0.0, 14.0]);
                set_c(&arm_l_r, [-18.0, 0.0, 0.0]);
                set_c(&leg_u_l, [-5.0, 5.0, 4.0]);
                set_c(&leg_l_l, [8.0, 0.0, 0.0]);
                set_c(&leg_u_r, [5.0, -5.0, -3.0]);
                set_c(&leg_l_r, [4.0, 0.0, 0.0]);
            }
            "combat" => {
                set_c(&spine0, [8.0, -14.0, 0.0]);
                set_c(&spine1, [8.0, -12.0, 0.0]);
                set_c(&spine2, [4.0, -8.0, 0.0]);
                set_c(&neck, [-8.0, 14.0, 0.0]);
                set_c(&head, [-8.0, 18.0, -3.0]);
                set_c(&arm_u_l, [-42.0, -15.0, 12.0]);
                set_c(&arm_l_l, [-62.0, 0.0, 0.0]);
                set_c(&arm_u_r, [-52.0, 18.0, -12.0]);
                set_c(&arm_l_r, [-58.0, 0.0, 0.0]);
                set_c(&leg_u_l, [-22.0, 8.0, 8.0]);
                set_c(&leg_l_l, [28.0, 0.0, 0.0]);
                set_c(&leg_u_r, [16.0, -8.0, -8.0]);
                set_c(&leg_l_r, [18.0, 0.0, 0.0]);
            }
            "wave" => {
                set_c(&spine1, [-4.0, 8.0, -4.0]);
                set_c(&head, [-4.0, -6.0, -8.0]);
                set_c(&arm_u_l, [-6.0, 0.0, -12.0]);
                set_c(&arm_l_l, [-16.0, 0.0, 0.0]);
                set_c(&clav_r, [0.0, 0.0, -12.0]);
                set_c(&arm_u_r, [-20.0, 0.0, -96.0]);
                set_c(&arm_l_r, [-78.0, 0.0, -18.0]);
                set_c(&hand_r, [0.0, 0.0, 12.0]);
            }
            "victory" => {
                set_c(&spine1, [-7.0, 0.0, 0.0]);
                set_c(&spine2, [-6.0, 0.0, 0.0]);
                set_c(&head, [-14.0, 0.0, 0.0]);
                set_c(&clav_l, [0.0, 0.0, 14.0]);
                set_c(&arm_u_l, [-18.0, 0.0, 128.0]);
                set_c(&arm_l_l, [-26.0, 0.0, 0.0]);
                set_c(&clav_r, [0.0, 0.0, -14.0]);
                set_c(&arm_u_r, [-18.0, 0.0, -128.0]);
                set_c(&arm_l_r, [-26.0, 0.0, 0.0]);
                set_c(&leg_u_l, [0.0, 4.0, 8.0]);
                set_c(&leg_u_r, [0.0, -4.0, -8.0]);
            }
            "crossed" => {
                set_c(&spine1, [-4.0, 6.0, 0.0]);
                set_c(&head, [4.0, -8.0, -4.0]);
                set_c(&arm_u_l, [-36.0, -28.0, -14.0]);
                set_c(&arm_l_l, [-74.0, -24.0, 0.0]);
                set_c(&arm_u_r, [-34.0, 28.0, 14.0]);
                set_c(&arm_l_r, [-72.0, 24.0, 0.0]);
                set_c(&leg_u_l, [0.0, 4.0, 6.0]);
                set_c(&leg_u_r, [0.0, -4.0, -6.0]);
            }
            _ => {}
        }
    }

    /// Apply a quick hand/finger pose (`open`, `fist`, `point`, `peace`, `grip`) to Left or Right hand
    /// using the universal Deadlock `finger_{thumb,index,middle,ring,pinky}_{0,1,2}_{L,R}` skeleton.
    pub fn apply_hand_preset(&mut self, side: &str, preset: &str, bones: &[String]) {
        self.push_undo();
        let f = self.current_frame.round() as i32;
        let suffix = if side == "L" { "_L" } else { "_R" };
        // Deadlock Source 2 finger curl rotates cleanly around local Z (curl inward)
        let curl_sign = if side == "L" { 1.0_f32 } else { 1.0_f32 };

        let (thumb, index, middle, ring, pinky): (f32, f32, f32, f32, f32) = match preset {
            "open" => (0.0, 0.0, 0.0, 0.0, 0.0),
            "fist" => (45.0, 72.0, 76.0, 78.0, 80.0),
            "point" => (38.0, 4.0, 74.0, 76.0, 78.0),
            "peace" => (42.0, 4.0, 4.0, 76.0, 78.0),
            "grip" => (32.0, 42.0, 56.0, 60.0, 62.0),
            _ => return,
        };

        for (finger, deg) in [
            ("thumb", thumb),
            ("index", index),
            ("middle", middle),
            ("ring", ring),
            ("pinky", pinky),
        ] {
            for seg in [0, 1, 2] {
                let target = format!("finger_{finger}_{seg}{suffix}");
                if let Some(actual) = bones.iter().find(|b| b.eq_ignore_ascii_case(&target)) {
                    let seg_deg = if seg == 0 { deg * 0.85 } else { deg };
                    self.bone_keyframes.entry(actual.clone()).or_default().insert(
                        f,
                        BonePoseDelta {
                            rot_deg: [0.0, 0.0, seg_deg * curl_sign],
                            pos_offset: [0.0; 3],
                        },
                    );
                }
            }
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

pub fn matches_animator_bone_group(bone: &str, group: AnimatorBoneGroup) -> bool {
    let b = bone.to_lowercase();
    let is_left = b.contains("_l") || b.contains("left") || b.ends_with(".l");
    let is_right = b.contains("_r") || b.contains("right") || b.ends_with(".r");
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

// ── UI: Left Inspector Panel (Facial | Pose | Saved Library) ─────────────────

#[allow(clippy::too_many_arguments)]
pub fn draw_animator_left_panel(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    local_glbs: &[PathBuf],
    vp_anims: &[(String, f32)],
    bones: &[String],
    bone_basis: &BoneBasisMap,
    face_cal: Option<FaceCalibration>,
    alt_bodygroups: usize,
    saved_anims: &[SavedAnimEntry],
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    theme::card_frame().show(ui, |ui| {
        // Header: Model selector + quick Save & New buttons
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            ui.add(icons::image(&ctx, Icon::Animation, 16.0, theme::ACCENT_AMBER()));
            ui.strong(egui::RichText::new(i18n.t("an_title")).color(theme::ACCENT_AMBER()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(icons::accent_button(&ctx, Icon::Save, &i18n.t("an_btn_save")))
                    .clicked()
                {
                    action = AnimatorAction::SaveCurrent;
                }
                if ui.add(icons::button(&ctx, Icon::Add, &i18n.t("an_btn_new"))).clicked() {
                    st.new_blank();
                }
            });
        });

        ui.horizontal(|ui| {
            ui.label(i18n.t("ed_character"));
            let cur_lbl = st
                .model_glb
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("...");
            egui::ComboBox::from_id_salt("an_glb_combo")
                .selected_text(cur_lbl)
                .width(190.0)
                .show_ui(ui, |ui| {
                    for g in local_glbs {
                        let nm = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                        if ui.selectable_label(st.model_glb.as_ref() == Some(g), nm).clicked() {
                            st.model_glb = Some(g.clone());
                            st.selected_bone = None;
                            st.face_cal_offset = FaceCalOffset::default();
                            action = AnimatorAction::LoadModel(g.clone());
                        }
                    }
                });
            ui.separator();
            ui.label(i18n.t("an_name_label"));
            ui.add(egui::TextEdit::singleline(&mut st.anim_name).desired_width(145.0));
        });

        if let Some((ref msg, is_err)) = st.status_banner {
            let col = if is_err {
                theme::ACCENT_AMBER()
            } else {
                theme::ACCENT_GREEN()
            };
            ui.label(egui::RichText::new(msg).small().color(col));
        }

        ui.separator();

        // Sub-tabs: Facial | Body & Pose | Saved & Share
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            for (tab, icon, key) in [
                (AnimatorSubTab::Facial, Icon::Face, "an_tab_facial"),
                (AnimatorSubTab::Pose, Icon::AccessibilityNew, "an_tab_pose"),
                (AnimatorSubTab::Library, Icon::Layers, "an_tab_library"),
            ] {
                let active = st.sub_tab == tab;
                let lbl = if tab == AnimatorSubTab::Library {
                    format!("{} ({})", i18n.t(key), saved_anims.len())
                } else {
                    i18n.t(key)
                };
                let btn = icons::toggle_button(&ctx, active, icon, &lbl);
                if ui.add(btn).clicked() {
                    let was_facial = st.sub_tab == AnimatorSubTab::Facial;
                    st.sub_tab = tab;
                    if tab == AnimatorSubTab::Facial {
                        st.category = CustomAnimCategory::Facial;
                        st.show_face_pins = true;
                        if !was_facial && st.model_glb.is_some() {
                            action = AnimatorAction::FocusFace;
                        }
                    }
                }
            }
        });

        ui.separator();

        let body_h = ui.available_height().max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("animator_left_scroll")
            .max_height(body_h)
            .show(ui, |ui| match st.sub_tab {
                AnimatorSubTab::Facial => {
                    let a = draw_facial_subtab(ui, st, i18n, bones, bone_basis, face_cal, alt_bodygroups);
                    if !matches!(a, AnimatorAction::None) {
                        action = a;
                    }
                }
                AnimatorSubTab::Pose => {
                    let a = draw_pose_subtab(ui, st, i18n, bones, bone_basis, vp_anims);
                    if !matches!(a, AnimatorAction::None) {
                        action = a;
                    }
                }
                AnimatorSubTab::Library => {
                    let a = draw_library_subtab(ui, st, i18n, saved_anims);
                    if !matches!(a, AnimatorAction::None) {
                        action = a;
                    }
                }
            });
    });

    action
}

fn draw_facial_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
    face_cal: Option<FaceCalibration>,
    alt_bodygroups: usize,
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    ui.horizontal_wrapped(|ui| {
        if ui
            .add(theme::primary_button(&i18n.t("an_focus_face")))
            .clicked()
        {
            st.show_face_pins = true;
            action = AnimatorAction::FocusFace;
        }
        if ui.button(i18n.t("an_focus_body")).clicked() {
            action = AnimatorAction::FocusBody;
        }
        if ui.button(i18n.t("an_btn_reset_face")).clicked() {
            st.apply_facial_preset("neutral", bones, bone_basis);
        }
        ui.separator();
        ui.toggle_value(&mut st.face_mirror, i18n.t("an_face_mirror"));
        ui.toggle_value(&mut st.show_face_pins, i18n.t("an_face_pins_toggle"));
    });

    if bones.is_empty() {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(i18n.t("an_empty_model"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return action;
    }

    // Rig capability badge + auto-hidden bodygroup info
    if let Some(cal) = face_cal {
        let mode_key = if cal.has_full_face_bones {
            "an_rig_full_bones"
        } else if cal.has_eye_bones || cal.has_jaw_bone {
            "an_rig_hybrid"
        } else if cal.has_eyeball_mesh {
            "an_rig_gpu_eyeball"
        } else {
            "an_rig_gpu_morph"
        };
        ui.label(
            egui::RichText::new(i18n.t(mode_key))
                .small()
                .color(theme::ACCENT_GREEN()),
        );
    }
    ui.label(
        egui::RichText::new(i18n.t("an_face_pins_hint"))
            .small()
            .color(theme::TEXT_MUTED()),
    );

    // 1-click Natural Facial Expression Presets + Intensity Control
    ui.add_space(4.0);
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong(egui::RichText::new(i18n.t("an_facial_presets")).color(theme::ACCENT_BLUE()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::Slider::new(&mut st.face_preset_intensity, 0.25..=1.50)
                        .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32))
                        .prefix(format!("{} ", i18n.t("an_preset_intensity"))),
                );
            });
        });
        ui.horizontal_wrapped(|ui| {
            for (id, key) in [
                ("neutral", "an_expr_neutral"),
                ("happy", "an_expr_happy"),
                ("smirk", "an_expr_smirk"),
                ("angry", "an_expr_angry"),
                ("surprised", "an_expr_surprised"),
                ("sad", "an_expr_sad"),
                ("wink", "an_expr_wink"),
                ("suspicious", "an_expr_suspicious"),
                ("talk", "an_expr_talk"),
            ] {
                if ui.button(i18n.t(key)).clicked() {
                    st.apply_facial_preset(id, bones, bone_basis);
                }
            }
        });
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(i18n.t("an_visemes_label"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            for (id, lbl) in [
                ("vis_a", "Ah"),
                ("vis_e", "Ee"),
                ("vis_o", "Oh"),
                ("vis_m", "Mm"),
            ] {
                if ui.small_button(lbl).clicked() {
                    st.apply_facial_preset(id, bones, bone_basis);
                }
            }
        });
    });

    ui.add_space(4.0);

    // Fine Facial Muscle Sliders (auto-adapts cleanly to Mirror L/R vs Asymmetric mode!)
    let mut fp = st.eval_facial();
    let mut fp_changed = false;
    let mut fp_drag_started = false;
    let cur_f = st.current_frame.round() as i32;

    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong(egui::RichText::new(i18n.t("an_facial_controls")).color(theme::ACCENT_AMBER()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(i18n.t("ed_btn_del_key")).clicked() {
                    st.push_undo();
                    st.facial_keyframes.remove(&cur_f);
                }
                if ui.small_button(i18n.t("ed_btn_add_key")).clicked() {
                    st.push_undo();
                    st.facial_keyframes.insert(cur_f, fp);
                }
            });
        });

        let slider_row = |ui: &mut egui::Ui, label_key: &str, val: &mut f32, range: std::ops::RangeInclusive<f32>| -> (bool, bool) {
            let mut ds = false;
            let mut ch = false;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t(label_key)).small());
                let r = ui.add(egui::Slider::new(val, range).max_decimals(2));
                ds = r.drag_started();
                ch = r.changed();
            });
            (ds, ch)
        };

        // Mouth & Jaw
        ui.label(egui::RichText::new(i18n.t("an_sec_mouth")).small().strong().color(theme::ACCENT_BLUE()));
        {
            let (ds, ch) = slider_row(ui, "an_sl_smile", &mut fp.smile, -1.0..=1.0);
            fp_drag_started |= ds;
            fp_changed |= ch;
        }
        if !st.face_mirror || fp.smile_l.abs() > 0.001 || fp.smile_r.abs() > 0.001 {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t("an_sl_smile_lr")).small().color(theme::TEXT_MUTED()));
                let rl = ui.add(egui::DragValue::new(&mut fp.smile_l).prefix("L ").range(-1.0..=1.0).speed(0.02));
                let rr = ui.add(egui::DragValue::new(&mut fp.smile_r).prefix("R ").range(-1.0..=1.0).speed(0.02));
                fp_drag_started |= rl.drag_started() || rr.drag_started();
                fp_changed |= rl.changed() || rr.changed();
            });
        }
        for (k, v, r) in [
            ("an_sl_mouth_open", &mut fp.mouth_open, 0.0..=1.0),
            ("an_sl_pucker", &mut fp.mouth_pucker, -1.0..=1.0),
            ("an_sl_upper_lip", &mut fp.upper_lip_up, -1.0..=1.0),
            ("an_sl_lower_lip", &mut fp.lower_lip_dn, -1.0..=1.0),
            ("an_sl_mouth_shift", &mut fp.mouth_shift, -1.0..=1.0),
            ("an_sl_jaw_shift", &mut fp.jaw_shift, -1.0..=1.0),
            ("an_sl_sneer", &mut fp.sneer, 0.0..=1.0),
            ("an_sl_cheek", &mut fp.cheek_puff, -1.0..=1.0),
        ] {
            let (ds, ch) = slider_row(ui, k, v, r);
            fp_drag_started |= ds;
            fp_changed |= ch;
        }

        ui.separator();
        // Eyes & Eyebrows
        ui.label(egui::RichText::new(i18n.t("an_sec_eyes_brows")).small().strong().color(theme::ACCENT_BLUE()));
        {
            let (ds, ch) = slider_row(ui, "an_sl_brow_raise", &mut fp.brow_raise, -1.0..=1.0);
            fp_drag_started |= ds;
            fp_changed |= ch;
        }
        if !st.face_mirror || fp.brow_l.abs() > 0.001 || fp.brow_r.abs() > 0.001 {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t("an_sl_brow_lr")).small().color(theme::TEXT_MUTED()));
                let rl = ui.add(egui::DragValue::new(&mut fp.brow_l).prefix("L ").range(-1.0..=1.0).speed(0.02));
                let rr = ui.add(egui::DragValue::new(&mut fp.brow_r).prefix("R ").range(-1.0..=1.0).speed(0.02));
                fp_drag_started |= rl.drag_started() || rr.drag_started();
                fp_changed |= rl.changed() || rr.changed();
            });
        }
        for (k, v, r) in [
            ("an_sl_brow_angry", &mut fp.brow_angry, 0.0..=1.0),
            ("an_sl_brow_sad", &mut fp.brow_sad, 0.0..=1.0),
        ] {
            let (ds, ch) = slider_row(ui, k, v, r);
            fp_drag_started |= ds;
            fp_changed |= ch;
        }

        // Linked Blink slider + independent L/R drag values
        let mut blink_both = (fp.blink_l + fp.blink_r) * 0.5;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_sl_blink")).small());
            let r = ui.add(egui::Slider::new(&mut blink_both, 0.0..=1.0).max_decimals(2));
            if r.drag_started() {
                fp_drag_started = true;
            }
            if r.changed() {
                fp.blink_l = blink_both;
                fp.blink_r = blink_both;
                fp_changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("L / R:").small().color(theme::TEXT_MUTED()));
            let rl = ui.add(egui::DragValue::new(&mut fp.blink_l).prefix("L ").range(0.0..=1.0).speed(0.02));
            let rr = ui.add(egui::DragValue::new(&mut fp.blink_r).prefix("R ").range(0.0..=1.0).speed(0.02));
            fp_drag_started |= rl.drag_started() || rr.drag_started();
            fp_changed |= rl.changed() || rr.changed();
        });

        for (k, v, r) in [
            ("an_sl_eye_wide", &mut fp.eye_wide, 0.0..=1.0),
            ("an_sl_squint", &mut fp.squint, 0.0..=1.0),
            ("an_eye_gaze_x", &mut fp.eye_gaze_x, -1.0..=1.0),
            ("an_eye_gaze_y", &mut fp.eye_gaze_y, -1.0..=1.0),
        ] {
            let (ds, ch) = slider_row(ui, k, v, r);
            fp_drag_started |= ds;
            fp_changed |= ch;
        }
    });

    if fp_drag_started {
        st.push_undo();
    }
    if fp_changed {
        st.set_facial_pose(fp);
    }

    // Character-Space calibrated Head & Neck attitude controls
    let head = find_primary_bone(bones, &["head"]);
    let neck = find_primary_bone(bones, &["neck_0", "neck"]);
    if head.is_some() || neck.is_some() {
        ui.add_space(4.0);
        theme::card_frame().show(ui, |ui| {
            if let Some(ref hb) = head {
                let (mut hr, hpos) = st.eval_bone_char(hb, bone_basis);
                let mut changed = false;
                let mut started = false;
                ui.label(
                    egui::RichText::new(format!("{} ({hb})", i18n.t("an_head_ctrl")))
                        .small()
                        .strong()
                        .color(theme::ACCENT_AMBER()),
                );
                for (lbl, idx, range) in [
                    ("an_head_nod", 0usize, -60.0..=60.0),
                    ("an_head_turn", 1, -80.0..=80.0),
                    ("an_head_tilt", 2, -50.0..=50.0),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(i18n.t(lbl)).small());
                        let r = ui.add(egui::Slider::new(&mut hr[idx], range).suffix("°"));
                        started |= r.drag_started();
                        changed |= r.changed();
                    });
                }
                if started {
                    st.push_undo();
                }
                if changed {
                    st.set_bone_char(hb, hr, hpos, bone_basis);
                }
            }
            if let Some(ref nb) = neck {
                let (mut nr, npos) = st.eval_bone_char(nb, bone_basis);
                let mut changed = false;
                let mut started = false;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{} ({nb})", i18n.t("an_neck_ctrl"))).small());
                    let r0 = ui.add(egui::DragValue::new(&mut nr[0]).prefix("Nod ").speed(0.5).range(-45.0..=45.0));
                    let r1 = ui.add(egui::DragValue::new(&mut nr[1]).prefix("Turn ").speed(0.5).range(-60.0..=60.0));
                    let r2 = ui.add(egui::DragValue::new(&mut nr[2]).prefix("Tilt ").speed(0.5).range(-40.0..=40.0));
                    started |= r0.drag_started() || r1.drag_started() || r2.drag_started();
                    changed |= r0.changed() || r1.changed() || r2.changed();
                });
                if started {
                    st.push_undo();
                }
                if changed {
                    st.set_bone_char(nb, nr, npos, bone_basis);
                }
            }
        });
    }

    // Collapsible Landmark Calibration (for fine-tuning any exotic/custom hero!)
    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        egui::RichText::new(i18n.t("an_cal_heading"))
            .small()
            .strong()
            .color(theme::ACCENT_BLUE()),
    )
    .default_open(false)
    .show(ui, |ui| {
        if let Some(cal) = face_cal {
            let eff = cal.with_offset(st.face_cal_offset);
            ui.label(
                egui::RichText::new(format!(
                    "Eyes Y:{:+.3}  Brow Y:{:+.3}  Mouth Y:{:+.3}  W:{:.3}",
                    eff.eye_y(),
                    eff.brow_y,
                    eff.mouth_pos.y,
                    eff.mouth_half_w
                ))
                .small()
                .monospace()
                .color(theme::TEXT_MUTED()),
            );
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_eye_y")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.eye_dy, -0.04..=0.04).max_decimals(3));
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_brow_y")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.brow_dy, -0.04..=0.04).max_decimals(3));
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_mouth_y")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.mouth_dy, -0.04..=0.04).max_decimals(3));
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("an_cal_mouth_w")).small());
            ui.add(egui::Slider::new(&mut st.face_cal_offset.mouth_w_scale, 0.65..=1.45).max_decimals(2));
        });
        ui.horizontal_wrapped(|ui| {
            if ui.small_button(i18n.t("an_cal_reset")).clicked() {
                st.face_cal_offset = FaceCalOffset::default();
            }
            if alt_bodygroups > 0 {
                ui.checkbox(
                    &mut st.show_alt_bodygroups,
                    i18n.tf("an_show_alt_meshes", "count", alt_bodygroups),
                );
            }
        });
    });

    // Collapsible Individual Facial / Head / Hair Bones list + Character-Space inspector
    let face_bones: Vec<&String> = bones.iter().filter(|b| is_facial_bone(b)).collect();
    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        egui::RichText::new(format!("{} ({})", i18n.t("an_facial_bones_list"), face_bones.len()))
            .small()
            .strong()
            .color(theme::ACCENT_BLUE()),
    )
    .default_open(false)
    .show(ui, |ui| {
        draw_selected_bone_inspector(ui, st, i18n, bones, bone_basis);
        ui.add_space(4.0);
        for b in face_bones {
            let has_kfs = st.bone_keyframes.get(b).map(|m| !m.is_empty()).unwrap_or(false);
            let lbl = if has_kfs { format!("* {b}") } else { b.clone() };
            let is_sel = st.selected_bone.as_deref() == Some(b.as_str());
            if ui.selectable_label(is_sel, lbl).clicked() {
                st.selected_bone = Some(b.clone());
            }
        }
    });

    action
}

fn draw_pose_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
    vp_anims: &[(String, f32)],
) -> AnimatorAction {
    if bones.is_empty() {
        ui.label(
            egui::RichText::new(i18n.t("an_empty_model"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return AnimatorAction::None;
    }

    // Pose productivity tools: Copy / Paste / Mirror / Reset / Undo
    ui.horizontal_wrapped(|ui| {
        if ui.button(i18n.t("an_copy_pose")).clicked() {
            st.copy_current_pose();
            st.set_banner(i18n.t("an_pose_copied"), false);
        }
        let has_clip = !st.pose_clipboard.is_empty() || st.facial_clipboard.is_some();
        if ui
            .add_enabled(has_clip, egui::Button::new(i18n.t("an_paste_pose")))
            .clicked()
        {
            st.paste_pose(false, bones, bone_basis);
        }
        if ui
            .add_enabled(has_clip, egui::Button::new(i18n.t("an_paste_mirror")))
            .clicked()
        {
            st.paste_pose(true, bones, bone_basis);
        }
        if ui.button(i18n.t("an_mirror_pose")).clicked() {
            st.mirror_full_pose_at_current_frame(bones, bone_basis);
        }
        if ui
            .add_enabled(!st.undo_stack.is_empty(), egui::Button::new(i18n.t("an_undo")))
            .clicked()
        {
            st.undo();
        }
        if ui.button(i18n.t("an_reset_all_pose")).clicked() {
            st.push_undo();
            st.bone_keyframes.clear();
            st.facial_keyframes.clear();
        }
    });

    // Quick Body Pose Presets (calibrated in Character Space on Haze GLB!)
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(i18n.t("an_pose_presets")).small().color(theme::TEXT_MUTED()));
        for (id, key) in [
            ("neutral", "an_pose_neutral"),
            ("relaxed", "an_pose_relaxed"),
            ("combat", "an_pose_combat"),
            ("wave", "an_pose_wave"),
            ("victory", "an_pose_victory"),
            ("crossed", "an_pose_crossed"),
        ] {
            if ui.small_button(i18n.t(key)).clicked() {
                st.apply_pose_preset(id, bones, bone_basis);
            }
        }
    });

    // Quick Hand / Finger Presets (universal Deadlock finger rig!)
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(i18n.t("an_hands_presets")).small().color(theme::TEXT_MUTED()));
        for (id, key) in [
            ("open", "an_hand_open"),
            ("fist", "an_hand_fist"),
            ("point", "an_hand_point"),
            ("peace", "an_hand_peace"),
            ("grip", "an_hand_grip"),
        ] {
            if ui.small_button(format!("L {}", i18n.t(key))).clicked() {
                st.apply_hand_preset("L", id, bones);
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.add_space(46.0);
        for (id, key) in [
            ("open", "an_hand_open"),
            ("fist", "an_hand_fist"),
            ("point", "an_hand_point"),
            ("peace", "an_hand_peace"),
            ("grip", "an_hand_grip"),
        ] {
            if ui.small_button(format!("R {}", i18n.t(key))).clicked() {
                st.apply_hand_preset("R", id, bones);
            }
        }
    });

    // Optional base reference animation
    ui.horizontal(|ui| {
        ui.label(i18n.t("an_base_anim"));
        let base_lbl = st
            .base_anim
            .as_deref()
            .map(|n| n.rsplit('/').next().unwrap_or(n))
            .unwrap_or("Rest Pose (Neutral)");
        egui::ComboBox::from_id_salt("an_base_anim_combo")
            .selected_text(base_lbl)
            .width(210.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(st.base_anim.is_none(), i18n.t("an_rest_pose"))
                    .clicked()
                {
                    st.base_anim = None;
                }
                for (name, _) in vp_anims.iter().filter(|(n, _)| !n.starts_with("custom/")).take(200) {
                    let short = name.rsplit('/').next().unwrap_or(name);
                    if ui
                        .selectable_label(st.base_anim.as_deref() == Some(name.as_str()), short)
                        .clicked()
                    {
                        st.base_anim = Some(name.clone());
                    }
                }
            });
    });

    ui.separator();

    // Selected bone inspector (Character-Space calibrated!)
    draw_selected_bone_inspector(ui, st, i18n, bones, bone_basis);

    ui.separator();

    // Bone group chips + filter search
    ui.horizontal_wrapped(|ui| {
        for (grp, key) in [
            (AnimatorBoneGroup::All, "ed_bone_group_all"),
            (AnimatorBoneGroup::Face, "an_grp_face"),
            (AnimatorBoneGroup::Torso, "ed_bone_group_torso"),
            (AnimatorBoneGroup::ArmL, "ed_bone_group_arm_l"),
            (AnimatorBoneGroup::ArmR, "ed_bone_group_arm_r"),
            (AnimatorBoneGroup::Hands, "an_grp_hands"),
            (AnimatorBoneGroup::Legs, "ed_bone_group_legs"),
            (AnimatorBoneGroup::Props, "an_grp_props"),
        ] {
            ui.selectable_value(&mut st.bone_group, grp, i18n.t(key));
        }
    });
    ui.horizontal(|ui| {
        ui.label(i18n.t("ed_bone_search"));
        ui.text_edit_singleline(&mut st.bone_search);
    });

    let q = st.bone_search.trim().to_lowercase();
    for bone in bones {
        if !matches_animator_bone_group(bone, st.bone_group) {
            continue;
        }
        if !q.is_empty() && !bone.to_lowercase().contains(&q) {
            continue;
        }
        let has_kfs = st.bone_keyframes.get(bone).map(|m| !m.is_empty()).unwrap_or(false);
        let lbl = if has_kfs { format!("* {bone}") } else { bone.clone() };
        let is_sel = st.selected_bone.as_deref() == Some(bone.as_str());
        if ui.selectable_label(is_sel, lbl).clicked() {
            st.selected_bone = Some(bone.clone());
        }
    }

    AnimatorAction::None
}

fn draw_selected_bone_inspector(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    bones: &[String],
    bone_basis: &BoneBasisMap,
) {
    let Some(bone) = st.selected_bone.clone() else {
        ui.label(
            egui::RichText::new(i18n.t("an_pick_bone_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return;
    };

    let cur_frame = st.current_frame.round() as i32;
    theme::card_frame().show(ui, |ui| {
        let (mut c_rot, mut c_pos) = st.eval_bone_char(&bone, bone_basis);
        let kf_count = st.bone_keyframes.get(&bone).map(|m| m.len()).unwrap_or(0);
        let has_key_here = st
            .bone_keyframes
            .get(&bone)
            .map(|m| m.contains_key(&cur_frame))
            .unwrap_or(false);

        ui.horizontal(|ui| {
            ui.strong(egui::RichText::new(&bone).color(theme::ACCENT_GREEN()));
            if has_key_here {
                ui.colored_label(theme::ACCENT_AMBER(), "[K]");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(i18n.tf("ed_bone_keys_count", "count", kf_count))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });
        });

        let mut changed = false;
        let mut drag_started = false;
        for (lbl_key, idx) in [
            ("ed_bone_rot_tilt", 0usize),
            ("ed_bone_rot_turn", 1),
            ("ed_bone_rot_roll", 2),
        ] {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n.t(lbl_key)).small().color(theme::TEXT_MUTED()));
                let r = ui.add(egui::Slider::new(&mut c_rot[idx], -180.0..=180.0).suffix("°"));
                drag_started |= r.drag_started();
                changed |= r.changed();
            });
        }

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("ed_bone_pos")).small().color(theme::TEXT_MUTED()));
            let rx = ui.add(egui::DragValue::new(&mut c_pos[0]).prefix("L/R ").speed(0.004));
            let ry = ui.add(egui::DragValue::new(&mut c_pos[1]).prefix("U/D ").speed(0.004));
            let rz = ui.add(egui::DragValue::new(&mut c_pos[2]).prefix("Fwd ").speed(0.004));
            drag_started |= rx.drag_started() || ry.drag_started() || rz.drag_started();
            changed |= rx.changed() || ry.changed() || rz.changed();
        });

        if drag_started {
            st.push_undo();
        }
        if changed {
            st.set_bone_char(&bone, c_rot, c_pos, bone_basis);
        }

        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::primary_button(&i18n.t("ed_btn_add_key"))).clicked() {
                st.push_undo();
                let (qw, qp) = basis_for(bone_basis, &bone);
                let local = char_delta_to_bone_local(qw, qp, c_rot, c_pos);
                st.bone_keyframes
                    .entry(bone.clone())
                    .or_default()
                    .insert(cur_frame, local);
            }
            if ui.button(i18n.t("ed_btn_del_key")).clicked() {
                st.push_undo();
                if let Some(tr) = st.bone_keyframes.get_mut(&bone) {
                    tr.remove(&cur_frame);
                }
            }
            if mirror_bone_name(&bone).is_some()
                && ui.button(i18n.t("an_mirror_bone")).clicked()
            {
                if let Some(other) = st.mirror_selected_bone(bones, bone_basis) {
                    st.set_banner(format!("Mirrored -> {other}"), false);
                }
            }
            if ui.button(i18n.t("ed_btn_reset_bone")).clicked() {
                st.push_undo();
                st.bone_keyframes
                    .entry(bone.clone())
                    .or_default()
                    .insert(cur_frame, BonePoseDelta::default());
            }
        });
    });
}

fn draw_library_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    saved_anims: &[SavedAnimEntry],
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    theme::card_frame().show(ui, |ui| {
        ui.strong(egui::RichText::new(i18n.t("an_meta_heading")).color(theme::ACCENT_AMBER()));
        ui.label(
            egui::RichText::new(i18n.t("an_share_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(i18n.t("an_author_label"));
            ui.add(
                egui::TextEdit::singleline(&mut st.author)
                    .hint_text("Your name / handle")
                    .desired_width(160.0),
            );
            ui.label(i18n.t("an_category_label"));
            ui.selectable_value(&mut st.category, CustomAnimCategory::Facial, i18n.t("an_cat_facial"));
            ui.selectable_value(&mut st.category, CustomAnimCategory::Pose, i18n.t("an_cat_pose"));
            ui.selectable_value(&mut st.category, CustomAnimCategory::FullBody, i18n.t("an_cat_fullbody"));
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("an_desc_label"));
            ui.add(
                egui::TextEdit::singleline(&mut st.description)
                    .hint_text(i18n.t("an_desc_placeholder"))
                    .desired_width(f32::INFINITY),
            );
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("an_tags_label"));
            ui.add(
                egui::TextEdit::singleline(&mut st.tags_text)
                    .hint_text("facial, talk, emote")
                    .desired_width(f32::INFINITY),
            );
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            if ui
                .add(icons::accent_button(&ctx, Icon::Save, &i18n.t("an_btn_save")))
                .clicked()
            {
                action = AnimatorAction::SaveCurrent;
            }
            if ui
                .add(icons::primary_button(&ctx, Icon::Movie, &i18n.t("an_send_editor")))
                .clicked()
            {
                action = AnimatorAction::SendToEditorAsClip(st.to_custom_animation());
            }
            if ui.add(icons::button(&ctx, Icon::Share, &i18n.t("an_copy_share_json"))).clicked() {
                action = AnimatorAction::CopyShareJson(st.to_custom_animation());
            }
            if ui.add(icons::button(&ctx, Icon::Download, &i18n.t("an_import_file"))).clicked() {
                action = AnimatorAction::ImportFile;
            }
            if ui.add(icons::toggle_button(&ctx, st.show_paste_json, Icon::ContentCopy, &i18n.t("an_paste_json"))).clicked() {
                st.show_paste_json = !st.show_paste_json;
            }
            if ui.add(icons::button(&ctx, Icon::FolderOpen, &i18n.t("an_open_folder"))).clicked() {
                action = AnimatorAction::OpenAnimsFolder;
            }
        });

        if st.show_paste_json {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(i18n.t("an_paste_json_hint")).small().color(theme::TEXT_MUTED()));
            ui.add(
                egui::TextEdit::multiline(&mut st.paste_json_buf)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .code_editor(),
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !st.paste_json_buf.trim().is_empty(),
                        theme::primary_button(&i18n.t("an_import_pasted")),
                    )
                    .clicked()
                {
                    let buf = st.paste_json_buf.clone();
                    action = AnimatorAction::ImportJson(buf);
                }
                if ui.button(i18n.t("comp_paint_cancel")).clicked() {
                    st.show_paste_json = false;
                    st.paste_json_buf.clear();
                }
            });
        }
    });

    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.strong(
            egui::RichText::new(format!(
                "{} ({})",
                i18n.t("an_saved_list_heading"),
                saved_anims.len()
            ))
            .color(theme::ACCENT_BLUE()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut st.library_search)
                .hint_text(i18n.t("ed_anim_search"))
                .desired_width(170.0),
        );
    });

    if saved_anims.is_empty() {
        ui.label(
            egui::RichText::new(i18n.t("an_saved_empty"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return action;
    }

    let q = st.library_search.trim().to_lowercase();
    for entry in saved_anims {
        let a = &entry.anim;
        if !q.is_empty()
            && !a.name.to_lowercase().contains(&q)
            && !a.author.to_lowercase().contains(&q)
            && !a.target_hero.to_lowercase().contains(&q)
            && !a.tags.iter().any(|t| t.to_lowercase().contains(&q))
        {
            continue;
        }
        ui.add_space(4.0);
        egui::Frame::none()
            .fill(theme::BG_PANEL())
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (cat_col, cat_txt) = match a.category {
                        CustomAnimCategory::Facial => (theme::ACCENT_AMBER(), "FACIAL"),
                        CustomAnimCategory::Pose => (theme::ACCENT_BLUE(), "POSE"),
                        CustomAnimCategory::FullBody => (theme::ACCENT_GREEN(), "FULL"),
                    };
                    ui.colored_label(cat_col, egui::RichText::new(cat_txt).small().strong());
                    if entry.is_builtin {
                        ui.colored_label(
                            theme::ACCENT_AMBER(),
                            egui::RichText::new(i18n.t("an_badge_default")).small().strong(),
                        );
                    }
                    ui.strong(&a.name);
                    if !a.author.is_empty() {
                        ui.label(
                            egui::RichText::new(format!("by {}", a.author))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}f @ {}fps · {}b / {}f",
                                a.total_frames,
                                a.fps,
                                a.bone_keyframes.len(),
                                a.facial_keyframes.len()
                            ))
                            .small()
                            .color(theme::TEXT_MUTED()),
                        );
                    });
                });
                if !a.description.is_empty() || !a.target_hero.is_empty() {
                    let meta = if a.description.is_empty() {
                        format!("Hero: {}", a.target_hero)
                    } else {
                        format!("{} · Hero: {}", a.description, a.target_hero)
                    };
                    ui.label(egui::RichText::new(meta).small().color(theme::TEXT_MUTED()));
                }
                ui.horizontal_wrapped(|ui| {
                    let ctx = ui.ctx().clone();
                    if ui.add(icons::small_button(&ctx, Icon::Tune, &i18n.t("an_btn_edit"))).clicked() {
                        st.load_custom_animation(a);
                        st.set_banner(format!("Loaded '{}'", a.name), false);
                    }
                    if ui
                        .add(icons::primary_button(&ctx, Icon::Movie, &i18n.t("an_btn_use_clip")))
                        .clicked()
                    {
                        action = AnimatorAction::SendToEditorAsClip(a.clone());
                    }
                    if ui
                        .add(icons::small_button(&ctx, Icon::Layers, &i18n.t("an_btn_layer_editor")))
                        .on_hover_text(i18n.t("an_layer_editor_tip"))
                        .clicked()
                    {
                        action = AnimatorAction::LayerOntoEditor(a.clone());
                    }
                    if ui.add(icons::small_button(&ctx, Icon::Share, &i18n.t("an_btn_share_short"))).clicked() {
                        action = AnimatorAction::CopyShareJson(a.clone());
                    }
                    if !entry.is_builtin
                        && ui
                            .add(icons::icon_button(&ctx, Icon::Delete, 13.0, theme::TEXT_MUTED()))
                            .clicked()
                    {
                        action = AnimatorAction::DeleteSaved(entry.path.clone());
                    }
                });
            });
    }

    action
}

// ── UI: Bottom Dope-Sheet Keyframe Timeline (All + Facial + Per-Bone) ────────

pub fn draw_animator_timeline(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    theme::card_frame().show(ui, |ui| {
        if !ui.ctx().wants_keyboard_input() {
            let (space, left, right, key_k, shift, cmd_z) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::K),
                    i.modifiers.shift,
                    i.modifiers.command && i.key_pressed(egui::Key::Z),
                )
            });
            if space {
                st.playing = !st.playing;
            }
            if left {
                st.playing = false;
                st.current_frame = (st.current_frame - 1.0).max(1.0);
            }
            if right {
                st.playing = false;
                st.current_frame = (st.current_frame + 1.0).min(st.total_frames as f32);
            }
            if key_k {
                st.push_undo();
                if shift {
                    st.key_all_modified_bones();
                } else if let Some(b) = st.selected_bone.clone() {
                    let f = st.current_frame.round() as i32;
                    let d = st.eval_bone(&b);
                    st.bone_keyframes.entry(b).or_default().insert(f, d);
                } else {
                    let f = st.current_frame.round() as i32;
                    let fp = st.eval_facial();
                    st.facial_keyframes.insert(f, fp);
                }
            }
            if cmd_z {
                st.undo();
            }
        }

        // Top Transport & Keyframe Bar
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            if ui.button("|<").clicked() {
                st.current_frame = 1.0;
                st.playing = false;
            }
            let (play_icon, play_lbl) = if st.playing {
                (Icon::Pause, i18n.t("vp_pause"))
            } else {
                (Icon::PlayArrow, i18n.t("vp_play"))
            };
            if ui.add(icons::primary_button(&ctx, play_icon, &play_lbl)).clicked() {
                st.playing = !st.playing;
            }
            if ui.button("Stop").clicked() {
                st.playing = false;
                st.current_frame = 1.0;
            }
            ui.toggle_value(&mut st.looping, i18n.t("an_loop"));

            let f_int = st.current_frame.round() as i32;
            let secs = (st.current_frame - 1.0).max(0.0) / st.fps.max(1) as f32;
            ui.monospace(format!(
                "{} {:03}/{:03} ({:.2}s)",
                i18n.t("ed_frame"),
                f_int,
                st.total_frames,
                secs
            ));

            ui.separator();
            if ui.small_button("< Key").on_hover_text(i18n.t("an_prev_key")).clicked() {
                st.jump_prev_key();
            }
            if ui.small_button("Key >").on_hover_text(i18n.t("an_next_key")).clicked() {
                st.jump_next_key();
            }
            let ak_lbl = i18n.t("an_autokey");
            let ak_btn = if st.auto_key {
                egui::Button::new(egui::RichText::new(ak_lbl).color(Color32::WHITE).strong())
                    .fill(Color32::from_rgb(190, 56, 56))
            } else {
                egui::Button::new(ak_lbl)
            };
            if ui.add(ak_btn).clicked() {
                st.auto_key = !st.auto_key;
            }
            if ui.add(icons::small_button(&ctx, Icon::Key, &i18n.t("an_key_all"))).clicked() {
                st.push_undo();
                st.key_all_modified_bones();
            }

            ui.separator();
            ui.label(i18n.t("an_easing"));
            for (ease, key) in [
                (AnimEasing::Smooth, "an_ease_smooth"),
                (AnimEasing::Linear, "an_ease_linear"),
                (AnimEasing::Step, "an_ease_step"),
            ] {
                ui.selectable_value(&mut st.easing, ease, i18n.t(key));
            }

            ui.separator();
            ui.label("FPS:");
            for fps in [24u32, 30, 60] {
                ui.selectable_value(&mut st.fps, fps, format!("{fps}"));
            }
            ui.label(i18n.t("ed_total_frames"));
            ui.add(egui::DragValue::new(&mut st.total_frames).range(2..=1200).speed(1.0));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(icons::accent_button(&ctx, Icon::Movie, &i18n.t("an_send_editor")))
                    .clicked()
                {
                    action = AnimatorAction::SendToEditorAsClip(st.to_custom_animation());
                }
            });
        });

        ui.add_space(4.0);

        // Dope-Sheet Rows:
        // Row 0: All Keyed Bones & Facial summary
        // Row 1: Facial Expressions track (always visible, cyan diamonds!)
        // Row 2+: Each bone with keyframes
        let mut keyed_bones: Vec<String> = st
            .bone_keyframes
            .iter()
            .filter(|(_, m)| !m.is_empty())
            .map(|(b, _)| b.clone())
            .collect();
        keyed_bones.sort();

        let ruler_h = 20.0_f32;
        let row_h = 22.0_f32;
        let label_w = 156.0_f32;
        let total_rows = 2 + keyed_bones.len().max(1);
        let content_h = (ruler_h + 6.0 + total_rows as f32 * row_h + 6.0).max(122.0);
        let scroll_max_h = 166.0_f32;

        egui::ScrollArea::vertical()
            .id_salt("animator_dopesheet_scroll")
            .max_height(scroll_max_h)
            .show(ui, |ui| {
                let avail_w = ui.available_width().max(340.0);
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(avail_w, content_h), Sense::click_and_drag());

                let track_rect = Rect::from_min_max(
                    Pos2::new(rect.left() + label_w, rect.top()),
                    rect.right_bottom(),
                );
                let total_f = st.total_frames.max(2) as f32;
                let frame_to_x = |frame: f32| -> f32 {
                    let t = ((frame - 1.0) / (total_f - 1.0)).clamp(0.0, 1.0);
                    track_rect.left() + t * track_rect.width()
                };
                let x_to_frame = |x: f32| -> f32 {
                    let t = ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
                    1.0 + t * (total_f - 1.0)
                };

                if response.drag_started() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if pos.x >= track_rect.left() - 6.0 {
                            let row_idx = ((pos.y - (rect.top() + ruler_h + 4.0)) / row_h).floor() as i32;
                            let mut hit_key = false;
                            if row_idx == 1 {
                                // Facial Expressions track
                                if let Some((&kf, &fp)) = st.facial_keyframes.iter().find(|(&kf, _)| {
                                    (frame_to_x(kf as f32) - pos.x).abs() <= 7.0
                                }) {
                                    st.push_undo();
                                    st.timeline_drag = AnimatorTimelineDrag::MoveFacialKey {
                                        cur_frame: kf,
                                        pose: fp,
                                    };
                                    hit_key = true;
                                }
                            } else if row_idx >= 2 {
                                if let Some(bname) = keyed_bones.get((row_idx - 2) as usize) {
                                    if let Some(tr) = st.bone_keyframes.get(bname) {
                                        if let Some((&kf, &kd)) = tr.iter().find(|(&kf, _)| {
                                            (frame_to_x(kf as f32) - pos.x).abs() <= 7.0
                                        }) {
                                            st.push_undo();
                                            st.selected_bone = Some(bname.clone());
                                            st.timeline_drag = AnimatorTimelineDrag::MoveKey {
                                                bone: bname.clone(),
                                                cur_frame: kf,
                                                delta: kd,
                                            };
                                            hit_key = true;
                                        }
                                    }
                                }
                            }
                            if !hit_key {
                                st.timeline_drag = AnimatorTimelineDrag::Scrub;
                                st.current_frame = x_to_frame(pos.x).round().clamp(1.0, total_f);
                                st.playing = false;
                            }
                        }
                    }
                } else if response.dragged() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        match &mut st.timeline_drag {
                            AnimatorTimelineDrag::Scrub => {
                                st.current_frame = x_to_frame(pos.x).round().clamp(1.0, total_f);
                                st.playing = false;
                            }
                            AnimatorTimelineDrag::MoveFacialKey { cur_frame, pose } => {
                                let new_f = x_to_frame(pos.x).round().clamp(1.0, total_f) as i32;
                                if new_f != *cur_frame {
                                    st.facial_keyframes.remove(cur_frame);
                                    st.facial_keyframes.insert(new_f, *pose);
                                    *cur_frame = new_f;
                                    st.current_frame = new_f as f32;
                                }
                            }
                            AnimatorTimelineDrag::MoveKey {
                                bone,
                                cur_frame,
                                delta,
                            } => {
                                let new_f = x_to_frame(pos.x).round().clamp(1.0, total_f) as i32;
                                if new_f != *cur_frame {
                                    if let Some(tr) = st.bone_keyframes.get_mut(bone) {
                                        tr.remove(cur_frame);
                                        tr.insert(new_f, *delta);
                                    }
                                    *cur_frame = new_f;
                                    st.current_frame = new_f as f32;
                                }
                            }
                            AnimatorTimelineDrag::None => {}
                        }
                    }
                } else if response.drag_stopped() {
                    st.timeline_drag = AnimatorTimelineDrag::None;
                }

                if response.clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let row_idx = ((pos.y - (rect.top() + ruler_h + 4.0)) / row_h).floor() as i32;
                        if row_idx == 1 {
                            st.sub_tab = AnimatorSubTab::Facial;
                        } else if row_idx >= 2 {
                            if let Some(bname) = keyed_bones.get((row_idx - 2) as usize) {
                                st.selected_bone = Some(bname.clone());
                            }
                        }
                        if pos.x >= track_rect.left() {
                            st.current_frame = x_to_frame(pos.x).round().clamp(1.0, total_f);
                            st.playing = false;
                        }
                    }
                }

                // Right-click on any facial or bone keyframe diamond deletes it
                if response.secondary_clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let row_idx = ((pos.y - (rect.top() + ruler_h + 4.0)) / row_h).floor() as i32;
                        if row_idx == 1 {
                            let del_f = st
                                .facial_keyframes
                                .keys()
                                .copied()
                                .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= 8.0);
                            if let Some(kf) = del_f {
                                st.push_undo();
                                st.facial_keyframes.remove(&kf);
                            }
                        } else if row_idx >= 2 {
                            if let Some(bname) = keyed_bones.get((row_idx - 2) as usize) {
                                let del_f = st.bone_keyframes.get(bname).and_then(|tr| {
                                    tr.keys()
                                        .copied()
                                        .find(|&kf| (frame_to_x(kf as f32) - pos.x).abs() <= 8.0)
                                });
                                if let Some(kf) = del_f {
                                    st.push_undo();
                                    if let Some(tr) = st.bone_keyframes.get_mut(bname) {
                                        tr.remove(&kf);
                                    }
                                }
                            }
                        }
                    }
                }

                // Paint background & ruler
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, Rounding::same(6.0), theme::BG_DARK());
                painter.rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));

                let step = if st.total_frames <= 60 {
                    5
                } else if st.total_frames <= 180 {
                    10
                } else if st.total_frames <= 400 {
                    20
                } else {
                    50
                };
                let mut tick = 1;
                while tick <= st.total_frames {
                    let x = frame_to_x(tick as f32);
                    painter.line_segment(
                        [Pos2::new(x, rect.top() + 2.0), Pos2::new(x, rect.bottom() - 2.0)],
                        Stroke::new(1.0_f32, Color32::from_rgb(30, 35, 48)),
                    );
                    painter.text(
                        Pos2::new(x + 2.0, rect.top() + 3.0),
                        egui::Align2::LEFT_TOP,
                        format!("{tick}"),
                        egui::FontId::monospace(10.0),
                        theme::TEXT_MUTED(),
                    );
                    tick = if tick == 1 { step } else { tick + step };
                }

                let draw_diamond = |cx: f32, cy: f32, r: f32, fill: Color32, stroke: Color32| {
                    let pts = vec![
                        Pos2::new(cx, cy - r),
                        Pos2::new(cx + r, cy),
                        Pos2::new(cx, cy + r),
                        Pos2::new(cx - r, cy),
                    ];
                    painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.0_f32, stroke)));
                };

                // Row 0: All Keyframes summary
                let y0 = rect.top() + ruler_h + 4.0;
                let row0 = Rect::from_min_size(Pos2::new(rect.left() + 2.0, y0), Vec2::new(rect.width() - 4.0, row_h - 2.0));
                painter.rect_filled(row0, Rounding::same(3.0), theme::BG_PANEL());
                painter.text(
                    Pos2::new(rect.left() + 8.0, row0.center().y),
                    egui::Align2::LEFT_CENTER,
                    i18n.t("an_all_bones_row"),
                    egui::FontId::proportional(11.0),
                    theme::ACCENT_AMBER(),
                );
                for f in st.all_keyed_frames() {
                    let cx = frame_to_x(f as f32);
                    draw_diamond(cx, row0.center().y, 5.2, theme::ACCENT_AMBER(), Color32::WHITE);
                }

                // Row 1: Facial Expressions track
                let y1 = y0 + row_h;
                let row1 = Rect::from_min_size(Pos2::new(rect.left() + 2.0, y1), Vec2::new(rect.width() - 4.0, row_h - 2.0));
                painter.rect_filled(row1, Rounding::same(3.0), Color32::from_rgb(22, 32, 44));
                painter.text(
                    Pos2::new(rect.left() + 8.0, row1.center().y),
                    egui::Align2::LEFT_CENTER,
                    i18n.t("an_facial_track_row"),
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(100, 210, 255),
                );
                for &kf in st.facial_keyframes.keys() {
                    let cx = frame_to_x(kf as f32);
                    draw_diamond(cx, row1.center().y, 5.0, Color32::from_rgb(80, 200, 255), Color32::WHITE);
                }

                // Row 2+: Per-bone rows
                if keyed_bones.is_empty() && st.facial_keyframes.is_empty() {
                    let y2 = y0 + 2.0 * row_h;
                    painter.text(
                        Pos2::new(track_rect.left() + 10.0, y2 + row_h * 0.5),
                        egui::Align2::LEFT_CENTER,
                        i18n.t("an_dopesheet_empty"),
                        egui::FontId::proportional(11.5),
                        theme::TEXT_MUTED(),
                    );
                } else {
                    for (idx, bname) in keyed_bones.iter().enumerate() {
                        let ry = y0 + (idx + 2) as f32 * row_h;
                        let rrect = Rect::from_min_size(
                            Pos2::new(rect.left() + 2.0, ry),
                            Vec2::new(rect.width() - 4.0, row_h - 2.0),
                        );
                        let is_sel = st.selected_bone.as_deref() == Some(bname.as_str());
                        let fill = if is_sel {
                            theme::ACCENT_BLUE().linear_multiply(0.24)
                        } else if idx % 2 == 0 {
                            Color32::from_rgb(20, 23, 31)
                        } else {
                            Color32::from_rgb(24, 27, 36)
                        };
                        painter.rect_filled(rrect, Rounding::same(2.0), fill);
                        let label_col = if is_sel {
                            theme::ACCENT_GREEN()
                        } else if is_facial_bone(bname) {
                            Color32::from_rgb(130, 205, 250)
                        } else {
                            theme::TEXT_PRIMARY()
                        };
                        painter.text(
                            Pos2::new(rect.left() + 8.0, rrect.center().y),
                            egui::Align2::LEFT_CENTER,
                            bname,
                            egui::FontId::monospace(10.5),
                            label_col,
                        );
                        if let Some(tr) = st.bone_keyframes.get(bname) {
                            for &kf in tr.keys() {
                                let cx = frame_to_x(kf as f32);
                                let dcol = if is_sel {
                                    theme::ACCENT_GREEN()
                                } else {
                                    theme::ACCENT_BLUE()
                                };
                                draw_diamond(cx, rrect.center().y, 4.8, dcol, Color32::WHITE);
                            }
                        }
                    }
                }

                // Playhead line
                let px = frame_to_x(st.current_frame);
                painter.line_segment(
                    [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
                    Stroke::new(2.0_f32, Color32::from_rgb(245, 92, 92)),
                );
                let head_pts = vec![
                    Pos2::new(px - 5.0, rect.top()),
                    Pos2::new(px + 5.0, rect.top()),
                    Pos2::new(px, rect.top() + 8.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    head_pts,
                    Color32::from_rgb(245, 92, 92),
                    Stroke::NONE,
                ));
            });
    });

    action
}

#[cfg(test)]
mod animator_tests {
    use super::*;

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
}
