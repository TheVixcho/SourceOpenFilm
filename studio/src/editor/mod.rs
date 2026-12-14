//! Multi-channel 3D video-style Editor state, clip/keyframe operations, and `.sofedit.json` projects.
//!
//! Submodules:
//! - [`left_panel`] / [`panels`]: tool panel tabs (Character, Bones, Shaders, Lights, Environment, Camera, Effects)
//! - [`timeline_ui`]: multi-track timeline, keyframe selection/drag/delete, and Animation Browser

use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use crate::viewport3d::{
    eval_bone_delta, BackgroundKind, BonePoseDelta, ChannelRenderState, DeadlockStyle, FacialPose,
    LightKind, LocalParticleAsset, MaterialOverride, ParticleEmitter, RenderMode, SceneLight,
    SceneMaterialInfo, ScenePartGroup, VideoPostFx, ViewportSettings, MAX_SCENE_LIGHTS,
};
use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;


pub mod bone_pose;
pub mod effects;
pub mod transform_keys;
pub mod texture_looks;
mod ik_panel;
mod left_panel;
mod panels;
mod timeline_header;
mod timeline_toolbar;
mod timeline_ui;
mod timeline_view;
mod tool_rail;
pub mod audio_track;
mod vfx_panel;

pub use left_panel::{draw_editor_tool_panel, draw_model_parts_ui};
pub use tool_rail::{draw_tool_panel_header, draw_tool_rail, handle_rail_shortcuts, panel_header, rail_button, RAIL_W};
pub use timeline_ui::draw_editor_bottom_panel;
use left_panel::matches_anim_category;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimelineClip {
    pub anim: String,
    pub start_frame: i32,
    pub end_frame: i32,
    /// Animation frame offset into the source clip (used when trimming the left edge or splitting).
    #[serde(default)]
    pub source_offset_frames: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectedEditorKey {
    Bone(i32),
    Camera(i32),
    Light(i32),
    /// Position/rotation/scale key of the active model.
    Transform(i32),
}

/// What a dragged keyframe is covering at `frame` (see `Editor::key_drag_stash`).
#[derive(Clone)]
pub struct DisplacedKeys {
    frame: i32,
    facial: Option<FacialPose>,
    bones: Vec<(String, BonePoseDelta)>,
    camera: Option<CameraKeyframe>,
    light: Option<Vec<SceneLight>>,
    transform: Option<transform_keys::TransformKey>,
}

/// Move the entry at `from` to `to`. What it hid at `from` (`back`) returns
/// there; what it lands on is returned, so the caller can set it aside.
pub(crate) fn lift_entry<T>(map: &mut BTreeMap<i32, T>, from: i32, to: i32, back: Option<T>) -> Option<T> {
    let moved = map.remove(&from);
    if let Some(b) = back {
        map.insert(from, b);
    }
    moved.and_then(|m| map.insert(to, m))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TimelineDrag {
    #[default]
    None,
    Scrub,
    MoveKey(SelectedEditorKey),
    MoveClip {
        idx: usize,
        orig_start: i32,
        orig_end: i32,
        press_x: f32,
    },
    TrimLeft {
        idx: usize,
        orig_start: i32,
        orig_offset: f32,
        press_x: f32,
    },
    TrimRight {
        idx: usize,
        orig_end: i32,
        press_x: f32,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CameraKeyframe {
    pub pan: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_deg: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct CameraKeySpec {
    pub frame: i32,
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_deg: f32,
}

#[derive(Serialize)]
pub struct EditorBakeSpec {
    pub fps: u32,
    pub clips: Vec<TimelineClip>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub char_pos: [f32; 3],
    pub char_rot_deg: [f32; 3],
    pub char_scale: f32,
    pub hidden_parts: Vec<String>,
    pub bg_kind: BackgroundKind,
    pub bg_path: Option<String>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    pub use_custom_lights: bool,
    pub lights: Vec<SceneLight>,
    pub camera_keyframes: Vec<CameraKeySpec>,
    pub particles: Vec<ParticleEmitter>,
    pub post_fx: VideoPostFx,
    pub use_post_fx: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorSubTab {
    /// Video-editor style asset browser (thumbnail grid, drag & drop).
    Library,
    Character,
    Animations,
    Bones,
    Shaders,
    Lights,
    Environment,
    Camera,
    Effects,
    /// Cloth physics of the active model.
    Physics,
    /// Game sounds / dialogue browser and the timeline's audio clips.
    Audio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AnimCategoryFilter {
    All,
    IdleUi,
    Move,
    Combat,
    Ability,
    Other,
}

#[derive(Clone, Debug)]
pub struct AnimPreview {
    pub anim: String,
    pub duration: f32,
    pub time: f32,
    pub playing: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VfxCategoryFilter {
    All,
    Abilities,
    Weapons,
    Ambient,
    Ui,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BoneGroupFilter {
    All,
    Head,
    Torso,
    ArmL,
    ArmR,
    Legs,
}

pub struct EditorState {
    pub sub_tab: EditorSubTab,
    pub bone_group: BoneGroupFilter,
    pub anim_browser_search: String,
    pub anim_browser_cat: AnimCategoryFilter,
    pub anim_browser_source: crate::animator::AnimSource,
    /// Clip names of the animations bundled with the program.
    pub included_clips: std::collections::HashSet<String>,
    /// Temporary live animation preview from the Animations tool (does not touch timeline clips).
    pub preview_anim: Option<AnimPreview>,
    pub playing: bool,
    pub current_frame: f32,
    pub total_frames: i32,
    pub clips: Vec<TimelineClip>,
    pub selected_clip_idx: Option<usize>,
    pub bone_search: String,
    pub selected_bone: Option<String>,
    pub clip_picker_anim: Option<String>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub camera_keyframes: BTreeMap<i32, CameraKeyframe>,
    pub follow_camera_timeline: bool,
    /// Shared light keyframes (like the camera): snapshot of all scene lights
    /// per frame, interpolated between keyframes.
    pub light_keyframes: BTreeMap<i32, Vec<SceneLight>>,
    pub char_pos: [f32; 3],
    pub char_rot_deg: [f32; 3],
    pub char_scale: f32,
    pub hidden_parts: BTreeSet<String>,
    pub part_search: String,
    pub material_overrides: HashMap<String, MaterialOverride>,
    pub material_search: String,
    pub selected_material: Option<String>,
    pub bg_kind: BackgroundKind,
    pub bg_path: Option<PathBuf>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    pub particle_search: String,
    pub local_vfx_search: String,
    /// Filter text for the scene VFX list (Effects tab).
    pub vfx_filter: String,
    /// Tool panel next to the left tool rail is expanded.
    pub tool_panel_open: bool,
    /// Limb expanded in the IK Rig section (`arm_L`, ...).
    pub ik_selected: Option<String>,
    /// Limb whose IK handle is being dragged in the viewport.
    pub ik_drag: Option<String>,
    /// ARKit face rig panel (expressions, visemes, channels) for the active channel.
    pub face_rig: crate::face_presets_ui::FaceRigUi,
    /// Bottom timeline panel is shown.
    pub show_timeline: bool,
    /// Vertical zoom of every timeline track (Ctrl + wheel over the track names).
    pub track_zoom: f32,
    /// Horizontal timeline view: first visible frame…
    pub tl_view_start: f32,
    /// …and number of visible frames (0 = fit the whole timeline).
    pub tl_view_len: f32,
    pub vfx_cat: VfxCategoryFilter,
    pub selected_vpk_particle: Option<String>,
    /// Output resolution for the Editor viewport framing and export. Defaults
    /// to 16:9 1920x1080; changeable from Timeline Settings.
    pub res_w: u32,
    pub res_h: u32,
    /// Toggles the inline Timeline Settings (resolution/aspect) popover.
    pub show_timeline_settings: bool,
    /// Last frame for which the timeline camera was applied; used to apply the
    /// camera only on playback/scrub, not every tick (so manual camera edits
    /// and keyframing work while parked on a frame).
    pub last_cam_applied_frame: i32,
    /// Active mouse drag interaction on the timeline (scrub, move clip, trim edges).
    pub timeline_drag: TimelineDrag,
    /// While a key is dragged across the timeline: the key it is sitting on top
    /// of, set aside so it comes back when the dragged one moves on.
    pub key_drag_stash: Option<DisplacedKeys>,
    /// Currently selected keyframe diamond/dot on the Editor timeline (Bone, Camera, or Light).
    pub selected_key: Option<SelectedEditorKey>,
    /// True once the initial default clip was seeded (or clips were edited) so
    /// deleting all clips stays empty instead of re-seeding automatically.
    pub default_clip_seeded: bool,
    // --- Multi-model channels ---
    /// Model (.glb/.gltf) path of the ACTIVE channel; the fields above (clips,
    /// bone_keyframes, char_*) hold the active channel's live state.
    pub active_model_glb: Option<PathBuf>,
    /// All model channels. `channels[active_channel]` mirrors the live fields.
    pub channels: Vec<ModelChannel>,
    pub active_channel: usize,
    /// Monotonic unique ID generator for `ModelChannel.id` (never reused).
    pub next_channel_id: u64,
    /// Video-editor direct-manipulation mode: dragging in the 3D viewport moves
    /// the selected channel's 3D position instead of orbiting the camera.
    pub move_model_mode: bool,
    /// Timeline FX clips applied to the 3D environment only.
    pub env_fx_clips: Vec<effects::FxClip>,
    /// Selected effect clip (timeline FX lanes / Effects panel).
    pub selected_fx: Option<effects::FxSel>,
    pub fx_drag: Option<effects::FxDrag>,
    /// Effects panel edits the environment instead of the active model.
    pub fx_target_env: bool,
    pub next_fx_id: u64,
    /// Last frame the transform keys were applied at (detects scrub / playback).
    pub last_xform_frame: i32,
    /// Moving a keyed model while parked writes a key immediately.
    pub auto_key_transform: bool,
    /// Left-drag in the viewport: orbit camera or pose bones.
    pub mouse_mode: bone_pose::MouseMode,
    /// Joint limits ("lock"): bones move but never break (no 180° fingers).
    pub bone_limits: bool,
    /// Joint currently grabbed in the viewport.
    pub drag_bone: Option<String>,
    /// Index of the light being dragged by its viewport handle, if any.
    pub light_drag: Option<usize>,
    /// Light whose handle is selected (clicking its row or its handle), so the
    /// handle is highlighted and the panel can scroll it into view.
    pub selected_light: Option<usize>,
    /// Sounds on the timeline (game audio / dialogue / imported files).
    pub audio_clips: Vec<crate::audio::AudioClip>,
    /// Selected audio clip (by id).
    pub selected_audio: Option<u64>,
    pub audio_drag: Option<audio_track::AudioDrag>,
    pub next_audio_id: u64,
}

/// Per-model channel state (Editor multi-model). Each character/model has its
/// own stable ID, visibility, animation clips, bone/facial poses, and transform.
#[derive(Clone, Debug)]
pub struct ModelChannel {
    pub id: u64,
    pub name: String,
    pub glb: Option<PathBuf>,
    pub visible: bool,
    pub clips: Vec<TimelineClip>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub char_pos: [f32; 3],
    pub char_rot_deg: [f32; 3],
    pub char_scale: f32,
    pub hidden_parts: BTreeSet<String>,
    pub material_overrides: HashMap<String, MaterialOverride>,
    pub clip_picker_anim: Option<String>,
    pub default_clip_seeded: bool,
    /// Background-props layer: its transform always mirrors the 3D map's
    /// (env) transform so a Background Builder `.glb` stays aligned with its map.
    pub follow_env: bool,
    /// Timeline FX clips applied to this model only.
    pub fx_clips: Vec<effects::FxClip>,
    /// Position / rotation / scale keyframes (absolute timeline frames).
    pub transform_keys: BTreeMap<i32, transform_keys::TransformKey>,
    /// Map entity layer (e.g. hideout `default_ents.glb`): locked to the map and
    /// plays ALL its animations at once, driven by the timeline.
    pub map_entities: bool,
    /// Timeline row height relative to the global track height (drag the
    /// bottom edge of the track header to change it).
    pub track_scale: f32,
    /// Timeline row folded to a thin strip (FX lane hidden).
    pub collapsed: bool,
    /// Live IK keys per limb (`arm_L`, `leg_R`, ...), see `viewport3d::ik`.
    pub ik_keys: crate::viewport3d::ik::IkTracks,
    /// Texture look (`texture_looks`): `None` = game textures.
    pub texture_look: Option<String>,
    /// `texture_look` resolved to `texture file -> image` (rebuilt on change/load).
    pub texture_table: HashMap<String, PathBuf>,
    /// Cloth physics of this model (Editor → Physics).
    pub cloth: crate::viewport3d::ClothSettings,
}

impl ModelChannel {
    pub fn new(id: u64, name: String, glb: Option<PathBuf>) -> Self {
        Self {
            id,
            name,
            visible: true,
            clips: Vec::new(),
            bone_keyframes: HashMap::new(),
            facial_keyframes: BTreeMap::new(),
            char_pos: [0.0, 0.0, 0.0],
            char_rot_deg: [0.0, 0.0, 0.0],
            char_scale: 1.0,
            hidden_parts: BTreeSet::new(),
            material_overrides: HashMap::new(),
            clip_picker_anim: None,
            default_clip_seeded: false,
            follow_env: false,
            fx_clips: Vec::new(),
            transform_keys: BTreeMap::new(),
            map_entities: false,
            track_scale: 1.0,
            collapsed: false,
            ik_keys: Default::default(),
            texture_look: None,
            texture_table: HashMap::new(),
            // The model's default from Animator → Physics, if saved.
            cloth: glb.as_deref().and_then(crate::viewport3d::cloth_sim::load_profile).unwrap_or_default(),
            glb,
        }
    }
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            sub_tab: EditorSubTab::Character,
            bone_group: BoneGroupFilter::All,
            anim_browser_search: String::new(),
            anim_browser_cat: AnimCategoryFilter::All,
            anim_browser_source: Default::default(),
            included_clips: Default::default(),
            preview_anim: None,
            playing: false,
            current_frame: 1.0,
            total_frames: 240,
            clips: Vec::new(),
            selected_clip_idx: None,
            bone_search: String::new(),
            selected_bone: None,
            clip_picker_anim: None,
            bone_keyframes: HashMap::new(),
            facial_keyframes: BTreeMap::new(),
            camera_keyframes: BTreeMap::new(),
            follow_camera_timeline: true,
            light_keyframes: BTreeMap::new(),
            char_pos: [0.0, 0.0, 0.0],
            char_rot_deg: [0.0, 0.0, 0.0],
            char_scale: 1.0,
            hidden_parts: BTreeSet::new(),
            part_search: String::new(),
            material_overrides: HashMap::new(),
            material_search: String::new(),
            selected_material: None,
            bg_kind: BackgroundKind::None,
            bg_path: None,
            env_pos: [0.0, 0.0, 0.0],
            env_rot_y: 0.0,
            env_scale: 1.0,
            particle_search: String::new(),
            local_vfx_search: String::new(),
            vfx_filter: String::new(),
            tool_panel_open: true,
            ik_selected: None,
            ik_drag: None,
            face_rig: Default::default(),
            show_timeline: true,
            track_zoom: 1.0,
            tl_view_start: 1.0,
            tl_view_len: 0.0,
            vfx_cat: VfxCategoryFilter::All,
            selected_vpk_particle: None,
            res_w: 1920,
            res_h: 1080,
            show_timeline_settings: false,
            last_cam_applied_frame: -1,
            timeline_drag: TimelineDrag::None,
            key_drag_stash: None,
            selected_key: None,
            default_clip_seeded: false,
            active_model_glb: None,
            channels: vec![ModelChannel::new(1, "Model 1".to_string(), None)],
            active_channel: 0,
            next_channel_id: 2,
            move_model_mode: false,
            env_fx_clips: Vec::new(),
            selected_fx: None,
            fx_drag: None,
            fx_target_env: false,
            next_fx_id: 1,
            last_xform_frame: -1,
            auto_key_transform: false,
            mouse_mode: bone_pose::MouseMode::Camera,
            bone_limits: true,
            drag_bone: None,
            light_drag: None,
            selected_light: None,
            audio_clips: Vec::new(),
            selected_audio: None,
            audio_drag: None,
            next_audio_id: 1,
        }
    }
}

impl EditorState {
    pub fn ensure_default_clip(&mut self, anims: &[(String, f32)], fps: u32) {
        if !self.default_clip_seeded && self.clips.is_empty() && !anims.is_empty() {
            let preferred = anims
                .iter()
                .find(|(n, _)| {
                    let low = n.to_lowercase();
                    low.contains("ui_hero_emote") || low.contains("ui_hero_select")
                })
                .unwrap_or(&anims[0]);
            let len = ((preferred.1 * fps as f32).round() as i32).max(30);
            self.clips.push(TimelineClip {
                anim: preferred.0.clone(),
                start_frame: 1,
                end_frame: 1 + len,
                source_offset_frames: 0.0,
            });
            self.selected_clip_idx = Some(0);
            self.default_clip_seeded = true;
            self.total_frames = self.total_frames.max(len + 30);
        }
        if self.clip_picker_anim.is_none() && !anims.is_empty() {
            self.clip_picker_anim = Some(anims[0].0.clone());
        }
    }

    pub fn add_clip(&mut self, anim_name: String, dur_sec: f32, fps: u32) {
        let start = self.clips.iter().map(|c| c.end_frame).max().unwrap_or(1);
        let len = ((dur_sec * fps as f32).round() as i32).max(24);
        let end = start + len;
        self.clips.push(TimelineClip {
            anim: anim_name,
            start_frame: start,
            end_frame: end,
            source_offset_frames: 0.0,
        });
        self.selected_clip_idx = Some(self.clips.len() - 1);
        self.default_clip_seeded = true;
        self.total_frames = self.total_frames.max(end + 30);
    }

    /// Find the clip index that can be split at `cut_frame` (prefers the selected clip).
    pub fn splittable_clip_at(&self, cut_frame: i32) -> Option<usize> {
        if let Some(idx) = self.selected_clip_idx {
            if let Some(c) = self.clips.get(idx) {
                if cut_frame > c.start_frame && cut_frame < c.end_frame {
                    return Some(idx);
                }
            }
        }
        self.clips
            .iter()
            .enumerate()
            .rev()
            .find(|(_, c)| cut_frame > c.start_frame && cut_frame < c.end_frame)
            .map(|(i, _)| i)
    }

    /// Split a clip into two seamless halves at `self.current_frame`, preserving
    /// `source_offset_frames` so the right half continues smoothly from the cut point.
    pub fn split_clip_at_playhead(&mut self) -> bool {
        let cut = self.current_frame.round() as i32;
        let Some(idx) = self.splittable_clip_at(cut) else {
            return false;
        };
        let orig = self.clips[idx].clone();
        let right_offset = orig.source_offset_frames + (cut - orig.start_frame) as f32;
        self.clips[idx].end_frame = cut;
        let right = TimelineClip {
            anim: orig.anim,
            start_frame: cut,
            end_frame: orig.end_frame,
            source_offset_frames: right_offset,
        };
        self.clips.insert(idx + 1, right);
        self.selected_clip_idx = Some(idx + 1);
        self.default_clip_seeded = true;
        true
    }

    /// Remove the currently selected clip (or `idx` if valid).
    pub fn delete_clip(&mut self, idx: usize) -> bool {
        if idx >= self.clips.len() {
            return false;
        }
        self.clips.remove(idx);
        self.default_clip_seeded = true;
        self.timeline_drag = TimelineDrag::None;
        self.selected_clip_idx = if self.clips.is_empty() {
            None
        } else {
            Some(idx.min(self.clips.len() - 1))
        };
        true
    }

    /// Duplicate a clip right after its `end_frame`, keeping length and trim offset.
    pub fn duplicate_clip(&mut self, idx: usize) -> bool {
        let Some(orig) = self.clips.get(idx).cloned() else {
            return false;
        };
        let len = (orig.end_frame - orig.start_frame).max(1);
        let new_start = orig.end_frame;
        let new_end = new_start + len;
        let dup = TimelineClip {
            anim: orig.anim,
            start_frame: new_start,
            end_frame: new_end,
            source_offset_frames: orig.source_offset_frames,
        };
        self.clips.insert(idx + 1, dup);
        self.selected_clip_idx = Some(idx + 1);
        self.default_clip_seeded = true;
        self.total_frames = self.total_frames.max(new_end + 30);
        true
    }

    /// Resolve which animation and source timestamp (`seconds`) should play at timeline
    /// frame `f`. Honors `source_offset_frames`, holds the last frame of the preceding
    /// clip across gaps, and returns `None` when no clips exist.
    pub fn resolve_clip_at_frame(clips: &[TimelineClip], f: f32, fps: u32) -> Option<(String, f32)> {
        if clips.is_empty() {
            return None;
        }
        let fps_f = fps.max(1) as f32;
        // 1. Active clip containing `f` (if overlapping, prefer the one starting latest).
        if let Some(clip) = clips
            .iter()
            .filter(|c| f >= c.start_frame as f32 && f <= c.end_frame as f32)
            .max_by_key(|c| c.start_frame)
        {
            let local = (f - clip.start_frame as f32).max(0.0) + clip.source_offset_frames;
            return Some((clip.anim.clone(), local.max(0.0) / fps_f));
        }
        // 2. Gap or past end: hold the final frame of the closest preceding clip.
        if let Some(prev) = clips
            .iter()
            .filter(|c| (c.end_frame as f32) < f)
            .max_by_key(|c| c.end_frame)
        {
            let local = (prev.end_frame - prev.start_frame).max(0) as f32 + prev.source_offset_frames;
            return Some((prev.anim.clone(), local.max(0.0) / fps_f));
        }
        // 3. Before the earliest clip: hold the first clip's starting pose.
        let first = clips.iter().min_by_key(|c| c.start_frame)?;
        Some((first.anim.clone(), first.source_offset_frames.max(0.0) / fps_f))
    }

    pub fn eval_camera(&self, frame: f32) -> Option<CameraKeyframe> {
        if self.camera_keyframes.is_empty() {
            return None;
        }
        let f_floor = frame.floor() as i32;
        let prev = self.camera_keyframes.range(..=f_floor).next_back();
        let next = self.camera_keyframes.range((f_floor + 1)..).next();
        match (prev, next) {
            (Some((_, k)), None) | (None, Some((_, k))) => Some(*k),
            (Some((&f0, k0)), Some((&f1, k1))) => {
                let t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
                // Smoothstep for cinematic camera easing
                let s = t * t * (3.0 - 2.0 * t);
                let mut dyaw = k1.yaw - k0.yaw;
                while dyaw > std::f32::consts::PI {
                    dyaw -= std::f32::consts::TAU;
                }
                while dyaw < -std::f32::consts::PI {
                    dyaw += std::f32::consts::TAU;
                }
                Some(CameraKeyframe {
                    pan: [
                        k0.pan[0] + (k1.pan[0] - k0.pan[0]) * s,
                        k0.pan[1] + (k1.pan[1] - k0.pan[1]) * s,
                        k0.pan[2] + (k1.pan[2] - k0.pan[2]) * s,
                    ],
                    yaw: k0.yaw + dyaw * s,
                    pitch: k0.pitch + (k1.pitch - k0.pitch) * s,
                    distance: k0.distance + (k1.distance - k0.distance) * s,
                    fov_deg: k0.fov_deg + (k1.fov_deg - k0.fov_deg) * s,
                })
            }
            (None, None) => None,
        }
    }

    pub fn sync_to_viewport(&mut self, vp: &mut ViewportSettings, fps: u32, apply_camera: bool) {
        // Keyed models follow their position/rotation/scale path.
        self.apply_transform_keys();
        // Background-props layers stay locked to the 3D map transform.
        let env_rot = [0.0, self.env_rot_y, 0.0];
        if self.channels.get(self.active_channel).map(|c| c.follow_env).unwrap_or(false) {
            self.char_pos = self.env_pos;
            self.char_rot_deg = env_rot;
            self.char_scale = self.env_scale;
        }
        for ch in self.channels.iter_mut().filter(|c| c.follow_env) {
            ch.char_pos = self.env_pos;
            ch.char_rot_deg = env_rot;
            ch.char_scale = self.env_scale;
        }
        // Persist live edits into `self.channels[self.active_channel]` on EVERY frame
        // so switching channels, saving projects, or rendering multi-channel never desyncs!
        self.save_active_channel();

        let f = self.current_frame;
        if let Some(ref prev) = self.preview_anim {
            vp.active_anim_name = Some(prev.anim.clone());
            vp.current_time = prev.time;
        } else if let Some((anim, time)) = Self::resolve_clip_at_frame(&self.clips, f, fps) {
            vp.active_anim_name = Some(anim);
            vp.current_time = time;
        } else {
            vp.active_anim_name = None;
            vp.current_time = 0.0;
        }
        vp.playing = false;
        vp.editor_fps = fps.max(1) as f32;
        vp.editor_frame = f;
        vp.editor_total_frames = self.total_frames;
        vp.selected_bone = self.selected_bone.clone();
        vp.bone_keyframes = self.bone_keyframes.clone();
        vp.use_bone_overrides = true;
        vp.facial_keyframes = self.facial_keyframes.clone();
        vp.use_facial_overrides = true;
        vp.char_pos = self.char_pos;
        vp.char_rot_deg = self.char_rot_deg;
        vp.char_scale = self.char_scale;
        vp.hidden_parts = self.hidden_parts.clone();
        vp.env_pos = self.env_pos;
        vp.env_rot_y = self.env_rot_y;
        vp.env_scale = self.env_scale;
        vp.env_fx = effects::eval_fx(&self.env_fx_clips, f);

        // Populate persistent multi-channel render state (all channels live on GPU).
        vp.use_editor_channels = true;
        vp.active_channel_id = self.active_channel_id();
        vp.editor_channels = self
            .channels
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                let is_active = i == self.active_channel;
                let (anim_name, current_time) = if is_active {
                    if let Some(ref prev) = self.preview_anim {
                        (Some(prev.anim.clone()), prev.time)
                    } else {
                        Self::resolve_clip_at_frame(&ch.clips, f, fps)
                            .map(|(a, t)| (Some(a), t))
                            .unwrap_or((None, 0.0))
                    }
                } else {
                    Self::resolve_clip_at_frame(&ch.clips, f, fps)
                        .map(|(a, t)| (Some(a), t))
                        .unwrap_or((None, 0.0))
                };
                let ch_mat_overrides = if is_active {
                    self.material_overrides.clone()
                } else {
                    ch.material_overrides.clone()
                };
                // Map entity layers play every animation on the timeline clock.
                let (anim_name, current_time) = if ch.map_entities {
                    (None, ((f - 1.0).max(0.0)) / fps.max(1) as f32)
                } else {
                    (anim_name, current_time)
                };
                ChannelRenderState {
                    id: ch.id,
                    name: ch.name.clone(),
                    visible: ch.visible,
                    pos: ch.char_pos,
                    rot_deg: ch.char_rot_deg,
                    scale: ch.char_scale,
                    anim_name,
                    current_time,
                    bone_keyframes: ch.bone_keyframes.clone(),
                    facial_keyframes: ch.facial_keyframes.clone(),
                    hidden_parts: ch.hidden_parts.clone(),
                    material_overrides: ch_mat_overrides,
                    selected_bone: if is_active {
                        self.selected_bone.clone()
                    } else {
                        None
                    },
                    fx: effects::eval_fx(&ch.fx_clips, f),
                    all_anims: ch.map_entities,
                    ik_keys: ch.ik_keys.clone(),
                    tex_overrides: ch.texture_table.clone(),
                    cloth: ch.cloth,
                }
            })
            .collect();

        // The timeline camera is only pushed to the viewport when the caller
        // requests it (playback, scrubbing, or export). While the user is
        // parked composing, we leave the camera under manual control so they
        // can orbit/pan and then store a keyframe.
        if apply_camera {
            if let Some(cam) = self.eval_camera(f) {
                vp.pan_x = cam.pan[0];
                vp.pan_y = cam.pan[1];
                vp.pan_z = cam.pan[2];
                vp.yaw = cam.yaw;
                vp.pitch = cam.pitch;
                vp.distance = cam.distance;
                vp.fov_deg = cam.fov_deg;
            }
            // Animated lights (shared, like the camera).
            if let Some(lights) = self.eval_lights(f) {
                vp.use_custom_lights = true;
                vp.lights = lights;
            }
        }
    }

    /// Interpolated lights at `frame`, or None if there are no light keyframes.
    /// Lights are matched by index; intensity/color/position/angles are lerped.
    pub fn eval_lights(&self, frame: f32) -> Option<Vec<SceneLight>> {
        if self.light_keyframes.is_empty() {
            return None;
        }
        let f = frame.floor() as i32;
        let prev = self.light_keyframes.range(..=f).next_back();
        let next = self.light_keyframes.range((f + 1)..).next();
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        match (prev, next) {
            (Some((_, v)), None) | (None, Some((_, v))) => Some(v.clone()),
            (Some((&f0, v0)), Some((&f1, v1))) => {
                let t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
                let mut out = v0.clone();
                for (i, l) in out.iter_mut().enumerate() {
                    if let Some(b) = v1.get(i) {
                        l.intensity = lerp(l.intensity, b.intensity, t);
                        for c in 0..3 {
                            l.color[c] = lerp(l.color[c], b.color[c], t);
                            l.pos[c] = lerp(l.pos[c], b.pos[c], t);
                        }
                        l.azimuth_deg = lerp(l.azimuth_deg, b.azimuth_deg, t);
                        l.elevation_deg = lerp(l.elevation_deg, b.elevation_deg, t);
                    }
                }
                Some(out)
            }
            (None, None) => None,
        }
    }

    #[allow(dead_code)]
    pub fn all_bone_keyframe_frames(&self) -> BTreeSet<i32> {
        let mut set = BTreeSet::new();
        for map in self.bone_keyframes.values() {
            for &f in map.keys() {
                set.insert(f);
            }
        }
        set
    }

    /// `env_pos` origin (Y-up meters) that translates `dl_hideout`'s main Lobby
    /// (Fortune Teller table `[-154.64, -8.89, 284.30]` + spawn `[-156.06, -8.89, 294.59]`)
    /// directly onto world `[0, 0, 0]` so characters stand inside the Lobby.
    pub const LOBBY_NATIVE: [f32; 3] = [155.5, 8.89, -289.5];

    /// Identity colour of channel `idx` (theme categorical palette; wraps).
    pub fn channel_color(idx: usize) -> egui::Color32 {
        theme::categorical(idx)
    }

    /// Bone-keyframe frames for a given channel index. For the active channel it
    /// reads the live state; others read their stored channel data.
    pub fn channel_bone_frames(&self, idx: usize) -> BTreeSet<i32> {
        let mut set = BTreeSet::new();
        let map = if idx == self.active_channel {
            &self.bone_keyframes
        } else if let Some(ch) = self.channels.get(idx) {
            &ch.bone_keyframes
        } else {
            return set;
        };
        for m in map.values() {
            for &f in m.keys() {
                set.insert(f);
            }
        }
        set
    }

    /// Animation clips for a given channel index. For the active channel it reads
    /// the live `clips`; others read their stored channel data. Returns an empty
    /// slice for out-of-range indices.
    pub fn channel_clips(&self, idx: usize) -> &[TimelineClip] {
        if idx == self.active_channel {
            &self.clips
        } else if let Some(ch) = self.channels.get(idx) {
            &ch.clips
        } else {
            &[]
        }
    }

    /// Display name of a channel index (falls back to "Model N").
    pub fn channel_name(&self, idx: usize) -> String {
        self.channels
            .get(idx)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format!("Model {}", idx + 1))
    }

    // --- Multi-model channel management ---

    /// Save the live per-model fields into the active channel slot.
    fn save_active_channel(&mut self) {
        if let Some(ch) = self.channels.get_mut(self.active_channel) {
            ch.glb = self.active_model_glb.clone();
            ch.clips = self.clips.clone();
            ch.bone_keyframes = self.bone_keyframes.clone();
            ch.facial_keyframes = self.facial_keyframes.clone();
            ch.char_pos = self.char_pos;
            ch.char_rot_deg = self.char_rot_deg;
            ch.char_scale = self.char_scale;
            ch.hidden_parts = self.hidden_parts.clone();
            ch.material_overrides = self.material_overrides.clone();
            ch.clip_picker_anim = self.clip_picker_anim.clone();
            ch.default_clip_seeded = self.default_clip_seeded;
        }
    }

    /// Load a channel's state into the live per-model fields.
    fn load_channel_into_live(&mut self, idx: usize) {
        if let Some(ch) = self.channels.get(idx).cloned() {
            self.active_channel = idx;
            self.active_model_glb = ch.glb;
            self.clips = ch.clips;
            self.bone_keyframes = ch.bone_keyframes;
            self.facial_keyframes = ch.facial_keyframes;
            self.char_pos = ch.char_pos;
            self.char_rot_deg = ch.char_rot_deg;
            self.char_scale = ch.char_scale;
            self.hidden_parts = ch.hidden_parts;
            self.material_overrides = ch.material_overrides;
            self.selected_material = None;
            self.clip_picker_anim = ch.clip_picker_anim;
            self.default_clip_seeded = ch.default_clip_seeded;
            self.timeline_drag = TimelineDrag::None;
            self.selected_key = None;
            self.preview_anim = None;
            self.selected_clip_idx = if self.clips.is_empty() { None } else { Some(0) };
            self.selected_bone = None;
        }
    }

    pub fn delete_selected_key(&mut self) -> bool {
        let Some(sel) = self.selected_key.take() else {
            return false;
        };
        match sel {
            SelectedEditorKey::Bone(f) => {
                let mut any = self.facial_keyframes.remove(&f).is_some();
                for tr in self.bone_keyframes.values_mut() {
                    if tr.remove(&f).is_some() {
                        any = true;
                    }
                }
                any
            }
            SelectedEditorKey::Camera(f) => self.camera_keyframes.remove(&f).is_some(),
            SelectedEditorKey::Light(f) => self.light_keyframes.remove(&f).is_some(),
            SelectedEditorKey::Transform(f) => self.remove_active_transform_key(f),
        }
    }

    pub fn move_timeline_key(&mut self, key: SelectedEditorKey, new_f: i32) -> SelectedEditorKey {
        // A key dragged over another one only covers it: the covered key is set
        // aside and put back when the dragged one moves on. Dropping it there
        // (the drag ends) is what replaces it.
        let from = match key {
            SelectedEditorKey::Bone(f) | SelectedEditorKey::Camera(f) | SelectedEditorKey::Light(f) | SelectedEditorKey::Transform(f) => f,
        };
        if from == new_f {
            return key;
        }
        let back = self.key_drag_stash.take().filter(|d| d.frame == from);
        let mut hidden = DisplacedKeys { frame: new_f, facial: None, bones: Vec::new(), camera: None, light: None, transform: None };
        let mut back = back.unwrap_or(DisplacedKeys { frame: from, facial: None, bones: Vec::new(), camera: None, light: None, transform: None });
        match key {
            SelectedEditorKey::Bone(_) => {
                hidden.facial = lift_entry(&mut self.facial_keyframes, from, new_f, back.facial.take());
                for (name, tr) in self.bone_keyframes.iter_mut() {
                    let restore = back.bones.iter().position(|(n, _)| n == name).map(|i| back.bones.swap_remove(i).1);
                    if let Some(d) = lift_entry(tr, from, new_f, restore) {
                        hidden.bones.push((name.clone(), d));
                    }
                }
            }
            SelectedEditorKey::Camera(_) => hidden.camera = lift_entry(&mut self.camera_keyframes, from, new_f, back.camera.take()),
            SelectedEditorKey::Light(_) => hidden.light = lift_entry(&mut self.light_keyframes, from, new_f, back.light.take()),
            SelectedEditorKey::Transform(_) => {
                hidden.transform = self.move_active_transform_key(from, new_f, back.transform.take());
            }
        }
        let any = hidden.facial.is_some() || !hidden.bones.is_empty() || hidden.camera.is_some() || hidden.light.is_some() || hidden.transform.is_some();
        self.key_drag_stash = any.then_some(hidden);
        match key {
            SelectedEditorKey::Bone(_) => SelectedEditorKey::Bone(new_f),
            SelectedEditorKey::Camera(_) => SelectedEditorKey::Camera(new_f),
            SelectedEditorKey::Light(_) => SelectedEditorKey::Light(new_f),
            SelectedEditorKey::Transform(_) => SelectedEditorKey::Transform(new_f),
        }
    }

    /// Stable unique ID of the currently active channel.
    pub fn active_channel_id(&self) -> Option<u64> {
        self.channels.get(self.active_channel).map(|c| c.id)
    }

    /// Switch the active channel by its stable `id` (used when clicking a 3D model
    /// directly in the viewport). Returns true if switched.
    pub fn switch_channel_by_id(&mut self, id: u64) -> bool {
        if let Some(idx) = self.channels.iter().position(|c| c.id == id) {
            if idx != self.active_channel {
                self.switch_channel(idx);
                return true;
            }
        }
        false
    }

    /// Switch the active channel, persisting the current one first.
    pub fn switch_channel(&mut self, idx: usize) {
        if idx == self.active_channel || idx >= self.channels.len() {
            return;
        }
        self.save_active_channel();
        self.load_channel_into_live(idx);
    }

    /// Add a new empty model channel and make it active. Returns its index.
    pub fn add_channel(&mut self) -> usize {
        self.save_active_channel();
        let id = self.next_channel_id;
        self.next_channel_id += 1;
        let n = self.channels.len() + 1;
        let mut ch = ModelChannel::new(id, format!("Model {n}"), None);
        // Slightly offset new channels on X so newly added models don't overlap identically!
        ch.char_pos = [(self.channels.len() as f32) * 1.4, 0.0, 0.0];
        self.channels.push(ch);
        let idx = self.channels.len() - 1;
        self.load_channel_into_live(idx);
        idx
    }

    /// Add (or re-point) the Background Builder props layer: a channel locked to
    /// the map transform holding the merged props `.glb`. Returns its index.
    pub fn set_background_props_layer(&mut self, name: &str, glb: PathBuf) -> usize {
        self.save_active_channel();
        let label = format!("BG · {name}");
        let idx = match self.channels.iter().position(|c| c.follow_env && !c.map_entities) {
            Some(i) => i,
            None => {
                // Reuse an empty first channel instead of leaving a blank "Model 1".
                let reuse = self.channels.len() == 1
                    && self.channels[0].glb.is_none()
                    && self.active_model_glb.is_none()
                    && self.channels[0].clips.is_empty();
                if reuse {
                    0
                } else {
                    let id = self.next_channel_id;
                    self.next_channel_id += 1;
                    self.channels.push(ModelChannel::new(id, label.clone(), None));
                    self.channels.len() - 1
                }
            }
        };
        let active = self.active_channel;
        if let Some(ch) = self.channels.get_mut(idx) {
            ch.name = label;
            ch.glb = Some(glb);
            ch.follow_env = true;
            ch.char_pos = self.env_pos;
            ch.char_rot_deg = [0.0, self.env_rot_y, 0.0];
            ch.char_scale = self.env_scale;
            ch.default_clip_seeded = true;
            ch.hidden_parts.clear();
        }
        // Reload live fields so the active channel reflects the new model.
        self.active_channel = usize::MAX;
        self.load_channel_into_live(active.min(self.channels.len() - 1));
        idx
    }

    /// Add, re-point or remove the map entity layer (NPCs, animated props of the
    /// map, e.g. hideout `default_ents.glb`). `None` removes it.
    pub fn set_map_entities_layer(&mut self, glb: Option<PathBuf>) {
        let existing = self.channels.iter().position(|c| c.map_entities);
        let Some(glb) = glb else {
            if let Some(i) = existing {
                if self.channels.len() > 1 {
                    self.remove_channel(i);
                } else {
                    self.save_active_channel();
                    let ch = &mut self.channels[i];
                    ch.map_entities = false;
                    ch.follow_env = false;
                    ch.glb = None;
                    self.active_channel = usize::MAX;
                    self.load_channel_into_live(0);
                }
            }
            return;
        };
        self.save_active_channel();
        let active = self.active_channel;
        let idx = match existing {
            Some(i) => i,
            None => {
                let id = self.next_channel_id;
                self.next_channel_id += 1;
                self.channels.push(ModelChannel::new(id, "Map entities".to_string(), None));
                self.channels.len() - 1
            }
        };
        let ch = &mut self.channels[idx];
        ch.glb = Some(glb);
        ch.map_entities = true;
        ch.follow_env = true;
        ch.default_clip_seeded = true;
        ch.char_pos = self.env_pos;
        ch.char_rot_deg = [0.0, self.env_rot_y, 0.0];
        ch.char_scale = self.env_scale;
        self.active_channel = usize::MAX;
        self.load_channel_into_live(active.min(self.channels.len() - 1));
    }

    /// Remove a channel (keeps at least one). Adjusts the active channel.
    pub fn remove_channel(&mut self, idx: usize) {
        if self.channels.len() <= 1 || idx >= self.channels.len() {
            return;
        }
        // Persist current live state first (unless we're removing the active one).
        if idx != self.active_channel {
            self.save_active_channel();
        }
        self.channels.remove(idx);
        let new_active = if idx < self.active_channel {
            self.active_channel - 1
        } else {
            self.active_channel.min(self.channels.len() - 1)
        };
        self.active_channel = usize::MAX; // force load
        self.load_channel_into_live(new_active);
    }

    /// Set the active channel's model path (live + stored). Automatically gives
    /// generic channel names (`Model N`) a clean readable label from the model file.
    /// Dress a channel in a texture look (`texture_looks`; `None` = game textures).
    pub fn set_channel_texture_look(&mut self, idx: usize, look: Option<String>) {
        if let Some(ch) = self.channels.get_mut(idx) {
            ch.texture_table = texture_looks::resolve(ch.glb.as_deref(), look.as_deref());
            ch.texture_look = look;
        }
    }

    pub fn set_active_model(&mut self, glb: Option<PathBuf>) {
        if self.active_model_glb != glb {
            self.hidden_parts.clear();
            self.default_clip_seeded = false;
            self.preview_anim = None;
            self.selected_bone = None;
        }
        self.active_model_glb = glb.clone();
        if let Some(ch) = self.channels.get_mut(self.active_channel) {
            if ch.glb != glb {
                // A look belongs to one model's textures (a skin has its own).
                ch.texture_look = None;
                ch.texture_table.clear();
            }
            ch.glb = glb.clone();
            ch.hidden_parts = self.hidden_parts.clone();
            ch.default_clip_seeded = self.default_clip_seeded;
            if let Some(ref p) = glb {
                if ch.name.starts_with("Model ") || ch.name.trim().is_empty() {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        ch.name = stem.to_string();
                    }
                }
            }
        }
    }

    /// Desired `(channel_id, Option<glb_path>)` list for the persistent GPU pool.
    pub fn channel_model_specs(&self) -> Vec<(u64, Option<PathBuf>)> {
        self.channels
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                let glb = if i == self.active_channel {
                    self.active_model_glb.clone()
                } else {
                    ch.glb.clone()
                };
                (ch.id, glb)
            })
            .collect()
    }
}

fn default_true() -> bool {
    true
}

/// Serialized per-channel snapshot stored inside `.sofedit.json` for full multi-model persistence.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedModelChannel {
    pub name: String,
    pub glb: Option<String>,
    #[serde(default = "default_true")]
    pub visible: bool,
    pub clips: Vec<TimelineClip>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    #[serde(default)]
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub char_pos: [f32; 3],
    pub char_rot_deg: [f32; 3],
    pub char_scale: f32,
    #[serde(default)]
    pub hidden_parts: BTreeSet<String>,
    #[serde(default)]
    pub material_overrides: HashMap<String, MaterialOverride>,
    #[serde(default)]
    pub follow_env: bool,
    #[serde(default)]
    pub fx_clips: Vec<effects::FxClip>,
    #[serde(default)]
    pub transform_keys: BTreeMap<i32, transform_keys::TransformKey>,
    #[serde(default)]
    pub map_entities: bool,
    #[serde(default = "default_track_scale")]
    pub track_scale: f32,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub ik_keys: crate::viewport3d::ik::IkTracks,
    #[serde(default)]
    pub texture_look: Option<String>,
    #[serde(default)]
    pub cloth: crate::viewport3d::ClothSettings,
}

fn default_track_scale() -> f32 {
    1.0
}

/// Self-contained, Blender-free project format for the Editor. Captures
/// everything the user edited so the scene can be saved, reopened, and
/// exported without a `.blend` as the user-facing file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditorProject {
    /// Format version for forward compatibility.
    pub version: u32,
    /// Relative path (from project root) of the model `.glb`, if known.
    pub model_glb: Option<String>,
    pub fps: u32,
    pub total_frames: i32,
    pub res_w: u32,
    pub res_h: u32,
    pub clips: Vec<TimelineClip>,
    pub bone_keyframes: HashMap<String, BTreeMap<i32, BonePoseDelta>>,
    #[serde(default)]
    pub facial_keyframes: BTreeMap<i32, FacialPose>,
    pub camera_keyframes: BTreeMap<i32, CameraKeyframe>,
    pub follow_camera_timeline: bool,
    #[serde(default)]
    pub light_keyframes: BTreeMap<i32, Vec<SceneLight>>,
    pub char_pos: [f32; 3],
    pub char_rot_deg: [f32; 3],
    pub char_scale: f32,
    #[serde(default)]
    pub hidden_parts: BTreeSet<String>,
    #[serde(default)]
    pub material_overrides: HashMap<String, MaterialOverride>,
    pub bg_kind: BackgroundKind,
    pub bg_path: Option<String>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    // Viewport-owned scene data.
    pub use_custom_lights: bool,
    pub lights: Vec<SceneLight>,
    pub ambient_strength: f32,
    pub particles: Vec<ParticleEmitter>,
    pub post_fx: VideoPostFx,
    pub use_post_fx: bool,
    #[serde(default = "default_project_render_mode")]
    pub render_mode: RenderMode,
    #[serde(default)]
    pub deadlock_style: DeadlockStyle,
    #[serde(default)]
    pub stylized_style: crate::viewport3d::StylizedStyle,
    /// Edits to VFX embedded in the map / characters (resize, hide, remove).
    #[serde(default)]
    pub scene_fx_overrides: BTreeMap<String, crate::viewport3d::SceneFxOverride>,
    /// Multi-model persistent channels (v2+). Empty in legacy single-channel files.
    #[serde(default)]
    pub channels: Vec<SavedModelChannel>,
    #[serde(default)]
    pub active_channel: usize,
    /// Color page grade (node chain). Never touched by the Editor itself.
    #[serde(default)]
    pub color_grade: Option<crate::color::ColorGrade>,
    /// Timeline FX on the 3D environment.
    #[serde(default)]
    pub env_fx_clips: Vec<effects::FxClip>,
    /// Audio clips of the timeline.
    #[serde(default)]
    pub audio_clips: Vec<crate::audio::AudioClip>,
    /// The map's lights live in `lights` (copied on map load).
    #[serde(default)]
    pub map_lights_as_custom: bool,
}

fn default_project_render_mode() -> RenderMode {
    RenderMode::Deadlock
}

impl EditorState {
    /// Build a saveable project from the current Editor + viewport state (persists ALL channels!).
    pub fn to_project(
        &self,
        fps: u32,
        model_glb: Option<String>,
        use_custom_lights: bool,
        lights: Vec<SceneLight>,
        ambient_strength: f32,
        particles: Vec<ParticleEmitter>,
        post_fx: VideoPostFx,
        use_post_fx: bool,
    ) -> EditorProject {
        let saved_channels: Vec<SavedModelChannel> = self
            .channels
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                if i == self.active_channel {
                    SavedModelChannel {
                        name: ch.name.clone(),
                        glb: model_glb
                            .clone()
                            .or_else(|| self.active_model_glb.as_ref().map(|p| p.display().to_string())),
                        visible: ch.visible,
                        clips: self.clips.clone(),
                        bone_keyframes: self.bone_keyframes.clone(),
                        facial_keyframes: self.facial_keyframes.clone(),
                        char_pos: self.char_pos,
                        char_rot_deg: self.char_rot_deg,
                        char_scale: self.char_scale,
                        hidden_parts: self.hidden_parts.clone(),
                        material_overrides: self.material_overrides.clone(),
                        follow_env: ch.follow_env,
                        fx_clips: ch.fx_clips.clone(),
                        transform_keys: ch.transform_keys.clone(),
                        map_entities: ch.map_entities,
                        track_scale: ch.track_scale,
                        collapsed: ch.collapsed,
                        ik_keys: ch.ik_keys.clone(),
                        texture_look: ch.texture_look.clone(),
                        cloth: ch.cloth,
                    }
                } else {
                    SavedModelChannel {
                        name: ch.name.clone(),
                        glb: ch.glb.as_ref().map(|p| p.display().to_string()),
                        visible: ch.visible,
                        clips: ch.clips.clone(),
                        bone_keyframes: ch.bone_keyframes.clone(),
                        facial_keyframes: ch.facial_keyframes.clone(),
                        char_pos: ch.char_pos,
                        char_rot_deg: ch.char_rot_deg,
                        char_scale: ch.char_scale,
                        hidden_parts: ch.hidden_parts.clone(),
                        material_overrides: ch.material_overrides.clone(),
                        follow_env: ch.follow_env,
                        fx_clips: ch.fx_clips.clone(),
                        transform_keys: ch.transform_keys.clone(),
                        map_entities: ch.map_entities,
                        track_scale: ch.track_scale,
                        collapsed: ch.collapsed,
                        ik_keys: ch.ik_keys.clone(),
                        texture_look: ch.texture_look.clone(),
                        cloth: ch.cloth,
                    }
                }
            })
            .collect();
        EditorProject {
            version: 2,
            model_glb,
            fps,
            total_frames: self.total_frames,
            res_w: self.res_w,
            res_h: self.res_h,
            clips: self.clips.clone(),
            bone_keyframes: self.bone_keyframes.clone(),
            facial_keyframes: self.facial_keyframes.clone(),
            camera_keyframes: self.camera_keyframes.clone(),
            follow_camera_timeline: self.follow_camera_timeline,
            light_keyframes: self.light_keyframes.clone(),
            char_pos: self.char_pos,
            char_rot_deg: self.char_rot_deg,
            char_scale: self.char_scale,
            hidden_parts: self.hidden_parts.clone(),
            material_overrides: self.material_overrides.clone(),
            bg_kind: self.bg_kind,
            bg_path: self.bg_path.as_ref().map(|p| p.display().to_string()),
            env_pos: self.env_pos,
            env_rot_y: self.env_rot_y,
            env_scale: self.env_scale,
            use_custom_lights,
            lights,
            ambient_strength,
            particles,
            post_fx,
            use_post_fx,
            render_mode: RenderMode::Deadlock,
            deadlock_style: DeadlockStyle::default(),
            stylized_style: Default::default(),
            scene_fx_overrides: BTreeMap::new(),
            channels: saved_channels,
            active_channel: self.active_channel,
            color_grade: None,
            env_fx_clips: self.env_fx_clips.clone(),
            audio_clips: self.audio_clips.clone(),
            map_lights_as_custom: false,
        }
    }

    /// Apply a loaded project back onto the Editor state (timeline/channels/transform/bg).
    /// Viewport-owned fields (lights/particles/post-fx) are applied by the caller.
    pub fn apply_project(&mut self, p: &EditorProject) {
        self.total_frames = p.total_frames;
        self.res_w = p.res_w.max(16);
        self.res_h = p.res_h.max(16);
        self.camera_keyframes = p.camera_keyframes.clone();
        self.follow_camera_timeline = p.follow_camera_timeline;
        self.light_keyframes = p.light_keyframes.clone();
        self.bg_kind = p.bg_kind;
        self.bg_path = p.bg_path.as_ref().map(PathBuf::from);
        self.env_pos = p.env_pos;
        self.env_rot_y = p.env_rot_y;
        self.env_scale = p.env_scale;
        self.env_fx_clips = p.env_fx_clips.clone();
        self.audio_clips = p.audio_clips.clone();
        self.selected_audio = None;
        self.audio_drag = None;
        self.next_audio_id = self.audio_clips.iter().map(|c| c.id + 1).max().unwrap_or(1);
        self.selected_fx = None;
        self.fx_drag = None;
        self.last_xform_frame = -1;
        self.current_frame = 1.0;
        self.playing = false;

        if !p.channels.is_empty() {
            self.channels = p
                .channels
                .iter()
                .map(|sc| {
                    let id = self.next_channel_id;
                    self.next_channel_id += 1;
                    ModelChannel {
                        id,
                        name: sc.name.clone(),
                        glb: sc.glb.as_ref().map(PathBuf::from),
                        visible: sc.visible,
                        clips: sc.clips.clone(),
                        bone_keyframes: sc.bone_keyframes.clone(),
                        facial_keyframes: sc.facial_keyframes.clone(),
                        char_pos: sc.char_pos,
                        char_rot_deg: sc.char_rot_deg,
                        char_scale: sc.char_scale,
                        hidden_parts: sc.hidden_parts.clone(),
                        material_overrides: sc.material_overrides.clone(),
                        clip_picker_anim: None,
                        default_clip_seeded: true,
                        follow_env: sc.follow_env,
                        fx_clips: sc.fx_clips.clone(),
                        transform_keys: sc.transform_keys.clone(),
                        map_entities: sc.map_entities,
                        track_scale: sc.track_scale,
                        collapsed: sc.collapsed,
                        ik_keys: sc.ik_keys.clone(),
                        texture_table: texture_looks::resolve(sc.glb.as_deref().map(std::path::Path::new), sc.texture_look.as_deref()),
                        texture_look: sc.texture_look.clone(),
                        cloth: sc.cloth,
                    }
                })
                .collect();
            let act = p.active_channel.min(self.channels.len() - 1);
            self.active_channel = usize::MAX;
            self.load_channel_into_live(act);
        } else {
            let id = self.next_channel_id;
            self.next_channel_id += 1;
            let ch = ModelChannel {
                id,
                name: p
                    .model_glb
                    .as_deref()
                    .and_then(|s| std::path::Path::new(s).file_stem().and_then(|x| x.to_str()))
                    .unwrap_or("Model 1")
                    .to_string(),
                glb: p.model_glb.as_ref().map(PathBuf::from),
                visible: true,
                clips: p.clips.clone(),
                bone_keyframes: p.bone_keyframes.clone(),
                facial_keyframes: p.facial_keyframes.clone(),
                char_pos: p.char_pos,
                char_rot_deg: p.char_rot_deg,
                char_scale: p.char_scale,
                hidden_parts: p.hidden_parts.clone(),
                material_overrides: p.material_overrides.clone(),
                clip_picker_anim: None,
                default_clip_seeded: true,
                follow_env: false,
                fx_clips: Vec::new(),
                transform_keys: BTreeMap::new(),
                map_entities: false,
                track_scale: 1.0,
                collapsed: false,
                ik_keys: Default::default(),
                texture_look: None,
                texture_table: HashMap::new(),
                cloth: p
                    .model_glb
                    .as_deref()
                    .and_then(|g| crate::viewport3d::cloth_sim::load_profile(std::path::Path::new(g)))
                    .unwrap_or_default(),
            };
            self.channels = vec![ch];
            self.active_channel = usize::MAX;
            self.load_channel_into_live(0);
        }
        self.reseed_fx_ids();
    }
}

pub enum EditorAction {
    None,
    LoadGlb(PathBuf),
    /// Swap the active channel's model for another variant of the same hero
    /// (base / skin), keeping its clips, poses and transform.
    SwapModel(PathBuf),
    ImportCustomAnim,
    ImportLocalGlb(PathBuf),
    SetBackground(BackgroundKind, Option<PathBuf>),
    LoadVpkParticleList,
    ExtractVpkParticle(String),
    ImportCustomVfx,
    BakeAndOpenBlender,
    BakeAndRenderMp4,
    /// Switch the active model channel to this index (instant, zero reload).
    SwitchChannel(usize),
    /// Center the Editor camera smoothly on this channel.
    FocusChannel(usize),
    /// Move the active channel's 3D model to the exact center of the current camera view.
    PlaceActiveAtCamera,
    /// Add a new model channel.
    AddChannel,
    /// Remove the model channel at this index.
    RemoveChannel(usize),
    /// Place the active character at the dl_hideout lobby spawn (world pos) and
    /// focus the camera there.
    PlaceInLobby([f32; 3]),
    /// Apply a Background Builder layout: load its map + its merged props layer.
    ApplySavedBackground(crate::backgrounds::SavedBackgroundRef),
    /// Re-copy the 3D map's own lights into the editable Lights list.
    ResetMapLights,
    /// A sound was dropped on the timeline at `(frame, audio lane)`.
    DropSound(audio_track::SoundDrop, i32, Option<u32>),
    /// Restart the cloth simulation from the carried pose.
    RestartCloth,
    /// Save the active channel's cloth settings as its model's default.
    SaveClothDefault,
}


#[cfg(test)]
mod channel_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn lobby_preset_is_env_origin() {
        // Applying LOBBY_NATIVE to HIDEOUT_LOBBY_LOCAL must place the Hideout
        // Lobby floor right at world origin [0, 0, 0].
        let native = EditorState::LOBBY_NATIVE;
        let local = crate::viewport3d::HIDEOUT_LOBBY_LOCAL;
        assert!((native[0] + local[0]).abs() < 1e-4);
        assert!((native[1] + local[1]).abs() < 1e-4);
        assert!((native[2] + local[2]).abs() < 1e-4);
    }

    #[test]
    fn channels_preserve_per_model_state() {
        let mut ed = EditorState::default();
        ed.set_active_model(Some(PathBuf::from("a.glb")));
        ed.clips.push(TimelineClip { anim: "walk".into(), start_frame: 1, end_frame: 30, source_offset_frames: 0.0 });
        ed.char_pos = [1.0, 0.0, 0.0];

        let i1 = ed.add_channel();
        assert_eq!(i1, 1);
        assert_eq!(ed.active_channel, 1);
        assert!(ed.clips.is_empty(), "new channel starts empty");
        ed.set_active_model(Some(PathBuf::from("b.glb")));
        ed.clips.push(TimelineClip { anim: "run".into(), start_frame: 5, end_frame: 50, source_offset_frames: 0.0 });
        ed.char_pos = [2.0, 0.0, 0.0];

        // Back to channel 0: its state must be intact.
        ed.switch_channel(0);
        assert_eq!(ed.active_model_glb, Some(PathBuf::from("a.glb")));
        assert_eq!(ed.clips.len(), 1);
        assert_eq!(ed.clips[0].anim, "walk");
        assert_eq!(ed.char_pos, [1.0, 0.0, 0.0]);

        // Persistent channel specs preserve both stable IDs across switching!
        let specs = ed.channel_model_specs();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].1, Some(PathBuf::from("a.glb")));
        assert_eq!(specs[1].1, Some(PathBuf::from("b.glb")));
        assert_ne!(specs[0].0, specs[1].0);

        // Switching by stable ID back to channel 1 preserves its position & clip!
        let id1 = specs[1].0;
        assert!(ed.switch_channel_by_id(id1));
        assert_eq!(ed.active_channel, 1);
        assert_eq!(ed.char_pos, [2.0, 0.0, 0.0]);
        assert_eq!(ed.clips[0].anim, "run");

        // Multi-channel project save/load roundtrip preserves BOTH channels and visibility!
        ed.channels[0].visible = false;
        let proj = ed.to_project(30, Some("b.glb".into()), false, Vec::new(), 0.25, Vec::new(), VideoPostFx::default(), false);
        assert_eq!(proj.channels.len(), 2);
        let json = serde_json::to_string(&proj).unwrap();
        let back: EditorProject = serde_json::from_str(&json).unwrap();
        let mut ed2 = EditorState::default();
        ed2.apply_project(&back);
        assert_eq!(ed2.channels.len(), 2);
        assert_eq!(ed2.active_channel, 1);
        assert!(!ed2.channels[0].visible);
        assert_eq!(ed2.channels[0].char_pos, [1.0, 0.0, 0.0]);
        assert_eq!(ed2.char_pos, [2.0, 0.0, 0.0]);

        // Remove channel 1; only channel 0 remains.
        ed.remove_channel(1);
        assert_eq!(ed.channels.len(), 1);
        assert_eq!(ed.active_channel, 0);
        assert_eq!(ed.channel_model_specs().len(), 1);
    }

    #[test]
    fn timeline_reads_each_channels_own_clips_and_bones() {
        use crate::viewport3d::BonePoseDelta;
        let mut ed = EditorState::default();
        // Channel 0: one clip + a bone key at frame 10.
        ed.clips.push(TimelineClip { anim: "walk".into(), start_frame: 1, end_frame: 30, source_offset_frames: 0.0 });
        ed.bone_keyframes
            .entry("spine".into())
            .or_default()
            .insert(10, BonePoseDelta::default());

        // Channel 1: two clips + a bone key at frame 20.
        ed.add_channel();
        ed.clips.push(TimelineClip { anim: "run".into(), start_frame: 5, end_frame: 40, source_offset_frames: 0.0 });
        ed.clips.push(TimelineClip { anim: "jump".into(), start_frame: 41, end_frame: 60, source_offset_frames: 0.0 });
        ed.bone_keyframes
            .entry("arm".into())
            .or_default()
            .insert(20, BonePoseDelta::default());

        // Active channel (1) reports live data; the stored channel (0) reports its own.
        assert_eq!(ed.active_channel, 1);
        assert_eq!(ed.channel_clips(1).len(), 2);
        assert_eq!(ed.channel_clips(1)[0].anim, "run");
        assert_eq!(ed.channel_clips(0).len(), 1);
        assert_eq!(ed.channel_clips(0)[0].anim, "walk");
        assert!(ed.channel_bone_frames(0).contains(&10));
        assert!(ed.channel_bone_frames(1).contains(&20));
        assert!(!ed.channel_bone_frames(1).contains(&10));

        // Out-of-range index is empty, never panics.
        assert!(ed.channel_clips(99).is_empty());

        // After switching, channel 0's clips are the live ones and 1 reads stored.
        ed.switch_channel(0);
        assert_eq!(ed.channel_clips(0)[0].anim, "walk");
        assert_eq!(ed.channel_clips(1).len(), 2);
        assert_eq!(ed.channel_clips(1)[1].anim, "jump");
    }

    #[test]
    fn repeated_switching_keeps_each_channel() {
        let mut ed = EditorState::default();
        // Channel 0
        ed.set_active_model(Some(PathBuf::from("m0.glb")));
        ed.char_pos = [10.0, 0.0, 0.0];
        ed.char_scale = 1.1;
        ed.clips.push(TimelineClip { anim: "a0".into(), start_frame: 1, end_frame: 10, source_offset_frames: 0.0 });
        // Channel 1
        ed.add_channel();
        ed.set_active_model(Some(PathBuf::from("m1.glb")));
        ed.char_pos = [20.0, 0.0, 0.0];
        ed.char_scale = 2.2;
        ed.clips.push(TimelineClip { anim: "a1".into(), start_frame: 1, end_frame: 20, source_offset_frames: 0.0 });
        // Channel 2
        ed.add_channel();
        ed.set_active_model(Some(PathBuf::from("m2.glb")));
        ed.char_pos = [30.0, 0.0, 0.0];
        ed.char_scale = 3.3;
        ed.clips.push(TimelineClip { anim: "a2".into(), start_frame: 1, end_frame: 30, source_offset_frames: 0.0 });

        // Switch around several times and verify each channel keeps its data.
        for _ in 0..3 {
            ed.switch_channel(0);
            assert_eq!(ed.active_model_glb, Some(PathBuf::from("m0.glb")));
            assert_eq!(ed.char_pos, [10.0, 0.0, 0.0]);
            assert!((ed.char_scale - 1.1).abs() < 1e-6);
            assert_eq!(ed.clips[0].anim, "a0");

            ed.switch_channel(2);
            assert_eq!(ed.active_model_glb, Some(PathBuf::from("m2.glb")));
            assert_eq!(ed.char_pos, [30.0, 0.0, 0.0]);
            assert!((ed.char_scale - 3.3).abs() < 1e-6);
            assert_eq!(ed.clips[0].anim, "a2");

            ed.switch_channel(1);
            assert_eq!(ed.active_model_glb, Some(PathBuf::from("m1.glb")));
            assert_eq!(ed.char_pos, [20.0, 0.0, 0.0]);
            assert!((ed.char_scale - 2.2).abs() < 1e-6);
            assert_eq!(ed.clips[0].anim, "a1");
        }
    }

    #[test]
    fn clip_split_preserves_offset_and_delete_does_not_reseed() {
        let mut ed = EditorState::default();
        let anims = vec![("idle".to_string(), 3.0_f32)];
        ed.ensure_default_clip(&anims, 30);
        assert_eq!(ed.clips.len(), 1);
        assert_eq!(ed.clips[0].start_frame, 1);
        assert_eq!(ed.clips[0].end_frame, 91);

        // Split at frame 31 -> [1..31] (offset 0) and [31..91] (offset 30).
        ed.current_frame = 31.0;
        assert!(ed.split_clip_at_playhead());
        assert_eq!(ed.clips.len(), 2);
        assert_eq!(ed.clips[0].end_frame, 31);
        assert!((ed.clips[0].source_offset_frames - 0.0).abs() < 1e-6);
        assert_eq!(ed.clips[1].start_frame, 31);
        assert_eq!(ed.clips[1].end_frame, 91);
        assert!((ed.clips[1].source_offset_frames - 30.0).abs() < 1e-6);

        // Frame 46 on the right clip plays source frame (46 - 31) + 30 = 45 -> 1.5s @ 30fps.
        let (anim, t) = EditorState::resolve_clip_at_frame(&ed.clips, 46.0, 30).unwrap();
        assert_eq!(anim, "idle");
        assert!((t - 1.5).abs() < 1e-5);

        // Delete both clips: ensure_default_clip must NOT resurrect the deleted clip.
        assert!(ed.delete_clip(1));
        assert!(ed.delete_clip(0));
        assert!(ed.clips.is_empty());
        ed.ensure_default_clip(&anims, 30);
        assert!(ed.clips.is_empty());
        assert!(EditorState::resolve_clip_at_frame(&ed.clips, 10.0, 30).is_none());
    }

    #[test]
    fn light_keyframes_interpolate() {
        use crate::viewport3d::SceneLight;
        let mut ed = EditorState::default();
        let mut a = SceneLight::default_sun();
        a.intensity = 0.0;
        let mut b = SceneLight::default_sun();
        b.intensity = 2.0;
        ed.light_keyframes.insert(1, vec![a]);
        ed.light_keyframes.insert(11, vec![b]);
        // Midpoint (frame 6) -> intensity ~1.0
        let mid = ed.eval_lights(6.0).unwrap();
        assert!((mid[0].intensity - 1.0).abs() < 0.05, "got {}", mid[0].intensity);
        // Before first / after last clamps to the nearest key.
        assert!((ed.eval_lights(1.0).unwrap()[0].intensity - 0.0).abs() < 1e-6);
        assert!((ed.eval_lights(11.0).unwrap()[0].intensity - 2.0).abs() < 1e-6);
    }

    #[test]
    fn project_roundtrip_keeps_light_keyframes() {
        use crate::viewport3d::{SceneLight, VideoPostFx};
        let mut ed = EditorState::default();
        let mut l = SceneLight::default_sun();
        l.intensity = 1.5;
        ed.light_keyframes.insert(7, vec![l]);
        let proj = ed.to_project(30, None, false, Vec::new(), 0.25, Vec::new(), VideoPostFx::default(), false);
        // Serialize + deserialize like saving/loading the .sofedit.json.
        let json = serde_json::to_string(&proj).unwrap();
        let back: EditorProject = serde_json::from_str(&json).unwrap();
        assert_eq!(back.light_keyframes.len(), 1);
        assert!((back.light_keyframes[&7][0].intensity - 1.5).abs() < 1e-6);
        let mut ed2 = EditorState::default();
        ed2.apply_project(&back);
        assert_eq!(ed2.light_keyframes.len(), 1);
    }

    /// Dragging a key past another one must not eat it: the covered key comes
    /// back when the dragged one moves on, and only a drop on top replaces it.
    #[test]
    fn dragging_a_key_over_another_keeps_it() {
        let cam = |yaw: f32| CameraKeyframe { pan: [0.0; 3], yaw, pitch: 0.0, distance: 3.0, fov_deg: 40.0 };
        let mut ed = EditorState::default();
        ed.camera_keyframes.insert(1, cam(1.0));
        ed.camera_keyframes.insert(30, cam(30.0));
        ed.bone_keyframes.entry("head".into()).or_default().insert(1, crate::viewport3d::BonePoseDelta::default());
        ed.bone_keyframes.entry("head".into()).or_default().insert(30, crate::viewport3d::BonePoseDelta::default());
        // Drag the key at 1 to 60 in mouse-sized steps, through 30.
        let (mut cam_key, mut bone_key) = (SelectedEditorKey::Camera(1), SelectedEditorKey::Bone(1));
        for f in [10, 25, 30, 31, 45, 60] {
            cam_key = ed.move_timeline_key(cam_key, f);
            if f == 30 {
                assert_eq!(ed.camera_keyframes[&30].yaw, 1.0, "the dragged key is on top at 30");
            }
        }
        for f in [10, 30, 45, 60] {
            bone_key = ed.move_timeline_key(bone_key, f);
        }
        assert_eq!(cam_key, SelectedEditorKey::Camera(60));
        assert_eq!(ed.camera_keyframes.keys().copied().collect::<Vec<_>>(), vec![30, 60]);
        assert_eq!(ed.camera_keyframes[&30].yaw, 30.0, "the key at 30 is untouched");
        assert_eq!(ed.camera_keyframes[&60].yaw, 1.0);
        assert_eq!(ed.bone_keyframes["head"].keys().copied().collect::<Vec<_>>(), vec![30, 60]);
        // Dropping on a key replaces it.
        ed.key_drag_stash = None;
        ed.move_timeline_key(SelectedEditorKey::Camera(60), 30);
        assert_eq!(ed.camera_keyframes.len(), 1);
        assert_eq!(ed.camera_keyframes[&30].yaw, 1.0);
    }

    #[test]
    fn editor_keyframe_selection_move_and_delete() {
        use crate::viewport3d::SceneLight;
        let mut ed = EditorState::default();
        ed.camera_keyframes.insert(
            5,
            CameraKeyframe {
                pan: [0.0, 0.0, 0.0],
                yaw: 0.5,
                pitch: 0.2,
                distance: 3.0,
                fov_deg: 42.0,
            },
        );
        ed.light_keyframes.insert(8, vec![SceneLight::default_sun()]);
        ed.bone_keyframes
            .entry("head".to_string())
            .or_default()
            .insert(12, crate::viewport3d::BonePoseDelta::default());

        let moved_cam = ed.move_timeline_key(SelectedEditorKey::Camera(5), 14);
        assert_eq!(moved_cam, SelectedEditorKey::Camera(14));
        assert!(!ed.camera_keyframes.contains_key(&5));
        assert!(ed.camera_keyframes.contains_key(&14));

        ed.selected_key = Some(SelectedEditorKey::Light(8));
        assert!(ed.delete_selected_key());
        assert!(!ed.light_keyframes.contains_key(&8));

        ed.selected_key = Some(SelectedEditorKey::Bone(12));
        assert!(ed.delete_selected_key());
        assert!(!ed.bone_keyframes["head"].contains_key(&12));
    }
}
