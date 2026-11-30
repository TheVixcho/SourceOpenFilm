use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use crate::viewport3d::{
    eval_bone_delta, BackgroundKind, BonePoseDelta, ChannelRenderState, DeadlockStyle, FacialPose,
    LightKind, ParticleEmitter, RenderMode, SceneLight, ScenePartGroup, VideoPostFx,
    ViewportSettings, MAX_SCENE_LIGHTS,
};
use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimelineClip {
    pub anim: String,
    pub start_frame: i32,
    pub end_frame: i32,
    /// Animation frame offset into the source clip (used when trimming the left edge or splitting).
    #[serde(default)]
    pub source_offset_frames: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TimelineDrag {
    #[default]
    None,
    Scrub,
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
    Character,
    Bones,
    Lights,
    Environment,
    Camera,
    Effects,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorBottomTab {
    Timeline,
    Animations,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AnimCategoryFilter {
    All,
    Custom,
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
    pub bottom_tab: EditorBottomTab,
    pub bone_group: BoneGroupFilter,
    pub anim_browser_search: String,
    pub anim_browser_cat: AnimCategoryFilter,
    /// Temporary live animation preview from the bottom Animation Browser (does not touch timeline clips).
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
    pub bg_kind: BackgroundKind,
    pub bg_path: Option<PathBuf>,
    pub env_pos: [f32; 3],
    pub env_rot_y: f32,
    pub env_scale: f32,
    pub particle_search: String,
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
    pub clip_picker_anim: Option<String>,
    pub default_clip_seeded: bool,
}

impl ModelChannel {
    pub fn new(id: u64, name: String, glb: Option<PathBuf>) -> Self {
        Self {
            id,
            name,
            glb,
            visible: true,
            clips: Vec::new(),
            bone_keyframes: HashMap::new(),
            facial_keyframes: BTreeMap::new(),
            char_pos: [0.0, 0.0, 0.0],
            char_rot_deg: [0.0, 0.0, 0.0],
            char_scale: 1.0,
            hidden_parts: BTreeSet::new(),
            clip_picker_anim: None,
            default_clip_seeded: false,
        }
    }
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            sub_tab: EditorSubTab::Character,
            bottom_tab: EditorBottomTab::Timeline,
            bone_group: BoneGroupFilter::All,
            anim_browser_search: String::new(),
            anim_browser_cat: AnimCategoryFilter::All,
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
            bg_kind: BackgroundKind::None,
            bg_path: None,
            env_pos: [0.0, 0.0, 0.0],
            env_rot_y: 0.0,
            env_scale: 1.0,
            particle_search: String::new(),
            selected_vpk_particle: None,
            res_w: 1920,
            res_h: 1080,
            show_timeline_settings: false,
            last_cam_applied_frame: -1,
            timeline_drag: TimelineDrag::None,
            default_clip_seeded: false,
            active_model_glb: None,
            channels: vec![ModelChannel::new(1, "Model 1".to_string(), None)],
            active_channel: 0,
            next_channel_id: 2,
            move_model_mode: false,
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
                    selected_bone: if is_active {
                        self.selected_bone.clone()
                    } else {
                        None
                    },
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

    /// Distinct timeline color for each model channel.
    /// dl_hideout lobby spawn as a scale-independent NATIVE map coordinate.
    /// Derived from the in-game lobby spot observed at env scale 0.77 and world
    /// position (48, 94.2, -313.5): native = world / 0.77. Multiply by the active
    /// env scale to place the character on the same spot at any scale.
    pub const LOBBY_NATIVE: [f32; 3] = [62.337_666, 122.337_67, -407.142_86];

    pub fn channel_color(idx: usize) -> egui::Color32 {
        // A small, readable palette; wraps around for many channels.
        const PALETTE: [egui::Color32; 6] = [
            egui::Color32::from_rgb(232, 146, 52),  // amber
            egui::Color32::from_rgb(92, 196, 128),  // green
            egui::Color32::from_rgb(64, 134, 244),  // blue
            egui::Color32::from_rgb(220, 96, 170),  // pink
            egui::Color32::from_rgb(180, 140, 255), // violet
            egui::Color32::from_rgb(240, 200, 64),  // yellow
        ];
        PALETTE[idx % PALETTE.len()]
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
            self.clip_picker_anim = ch.clip_picker_anim;
            self.default_clip_seeded = ch.default_clip_seeded;
            self.timeline_drag = TimelineDrag::None;
            self.preview_anim = None;
            self.selected_clip_idx = if self.clips.is_empty() { None } else { Some(0) };
            self.selected_bone = None;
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
    pub fn set_active_model(&mut self, glb: Option<PathBuf>) {
        if self.active_model_glb != glb {
            self.hidden_parts.clear();
            self.default_clip_seeded = false;
            self.preview_anim = None;
            self.selected_bone = None;
        }
        self.active_model_glb = glb.clone();
        if let Some(ch) = self.channels.get_mut(self.active_channel) {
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
    /// Multi-model persistent channels (v2+). Empty in legacy single-channel files.
    #[serde(default)]
    pub channels: Vec<SavedModelChannel>,
    #[serde(default)]
    pub active_channel: usize,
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
            channels: saved_channels,
            active_channel: self.active_channel,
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
                        clip_picker_anim: None,
                        default_clip_seeded: true,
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
                clip_picker_anim: None,
                default_clip_seeded: true,
            };
            self.channels = vec![ch];
            self.active_channel = usize::MAX;
            self.load_channel_into_live(0);
        }
    }
}

pub enum EditorAction {
    None,
    LoadGlb(PathBuf),
    ImportCustomAnim,
    ImportLocalGlb(PathBuf),
    SetBackground(BackgroundKind, Option<PathBuf>),
    LoadVpkParticleList,
    ExtractVpkParticle(String),
    BakeAndOpenBlender,
    BakeAndRenderMp4,
    SaveProject,
    LoadProject,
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
}

fn matches_bone_group(bone: &str, group: BoneGroupFilter) -> bool {
    let b = bone.to_lowercase();
    let is_left = b.contains("_l") || b.contains("left") || b.ends_with(".l");
    let is_right = b.contains("_r") || b.contains("right") || b.ends_with(".r");
    match group {
        BoneGroupFilter::All => true,
        BoneGroupFilter::Head => b.contains("head") || b.contains("neck") || b.contains("jaw") || b.contains("eye") || b.contains("brow"),
        BoneGroupFilter::Torso => b.contains("spine") || b.contains("pelvis") || b.contains("chest") || b.contains("hips") || b.contains("root"),
        BoneGroupFilter::ArmL => is_left && (b.contains("arm") || b.contains("clavicle") || b.contains("shoulder") || b.contains("hand") || b.contains("elbow") || b.contains("finger") || b.contains("wrist")),
        BoneGroupFilter::ArmR => is_right && (b.contains("arm") || b.contains("clavicle") || b.contains("shoulder") || b.contains("hand") || b.contains("elbow") || b.contains("finger") || b.contains("wrist")),
        BoneGroupFilter::Legs => b.contains("leg") || b.contains("thigh") || b.contains("calf") || b.contains("knee") || b.contains("foot") || b.contains("ankle") || b.contains("toe"),
    }
}

fn short_part_label(raw: &str) -> &str {
    raw.split_once('.').map(|(_, rest)| rest).unwrap_or(raw)
}

/// Reusable UI to toggle visibility of individual mesh nodes and sub-part
/// accessories (weapons, jars, backpacks, props, duplicate heads, etc.).
pub fn draw_model_parts_ui(
    ui: &mut egui::Ui,
    part_groups: &[ScenePartGroup],
    hidden_parts: &mut BTreeSet<String>,
    search: &mut String,
    i18n: &I18n,
    id_salt: &str,
) {
    let total_parts: usize = part_groups.iter().map(|g| g.parts.len()).sum();
    let hidden_count = part_groups
        .iter()
        .flat_map(|g| g.parts.iter())
        .filter(|p| hidden_parts.contains(&p.id))
        .count();

    ui.horizontal(|ui| {
        ui.strong(egui::RichText::new(i18n.t("ed_parts_heading")).color(theme::ACCENT_AMBER()));
        if hidden_count > 0 {
            ui.label(
                egui::RichText::new(format!("({} {})", hidden_count, i18n.t("ed_parts_hidden")))
                    .small()
                    .color(theme::ACCENT_BLUE()),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if hidden_count > 0 && ui.small_button(i18n.t("ed_parts_show_all")).clicked() {
                hidden_parts.clear();
            }
        });
    });

    if part_groups.is_empty() {
        ui.label(
            egui::RichText::new(i18n.t("ed_parts_none"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        return;
    }

    if total_parts > 6 {
        ui.add(
            egui::TextEdit::singleline(search)
                .hint_text(i18n.t("ed_parts_search"))
                .desired_width(f32::INFINITY),
        );
    }

    let needle = search.trim().to_lowercase();
    for (gi, group) in part_groups.iter().enumerate() {
        let node_short = short_part_label(&group.node_name);
        let node_matches = needle.is_empty() || group.node_name.to_lowercase().contains(&needle);

        if group.parts.len() == 1 {
            let part = &group.parts[0];
            if !node_matches && !part.mat_name.to_lowercase().contains(&needle) {
                continue;
            }
            let mut visible = !hidden_parts.contains(&part.id);
            let resp = ui.checkbox(&mut visible, node_short);
            if resp.changed() {
                if visible {
                    hidden_parts.remove(&part.id);
                } else {
                    hidden_parts.insert(part.id.clone());
                }
            }
            resp.on_hover_text(format!("{} · {}", group.node_name, part.mat_name));
        } else {
            let matching_parts: Vec<_> = group
                .parts
                .iter()
                .filter(|p| node_matches || p.mat_name.to_lowercase().contains(&needle))
                .collect();
            if matching_parts.is_empty() {
                continue;
            }
            let any_visible = group.parts.iter().any(|p| !hidden_parts.contains(&p.id));
            let mut group_vis = any_visible;
            ui.horizontal_top(|ui| {
                let cb = ui.checkbox(&mut group_vis, "");
                if cb.changed() {
                    for p in &group.parts {
                        if group_vis {
                            hidden_parts.remove(&p.id);
                        } else {
                            hidden_parts.insert(p.id.clone());
                        }
                    }
                }
                let header_lbl = format!("{} ({})", node_short, group.parts.len());
                egui::CollapsingHeader::new(header_lbl)
                    .id_salt((id_salt, gi, &group.node_name))
                    .default_open(gi == 0 || !needle.is_empty())
                    .show(ui, |ui| {
                        for part in &matching_parts {
                            let mut vis = !hidden_parts.contains(&part.id);
                            let resp = ui.checkbox(&mut vis, &part.mat_name);
                            if resp.changed() {
                                if vis {
                                    hidden_parts.remove(&part.id);
                                } else {
                                    hidden_parts.insert(part.id.clone());
                                }
                            }
                            resp.on_hover_text(&part.id);
                        }
                    });
            });
        }
    }
}

pub fn draw_editor_left_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_settings: &mut ViewportSettings,
    char_base_center: glam::Vec3,
    i18n: &I18n,
    local_glbs: &[PathBuf],
    local_maps: &[PathBuf],
    scenes: &[PathBuf],
    preview_glb: &mut Option<PathBuf>,
    import_source_glb: &mut Option<PathBuf>,
    selected_scene: &mut Option<PathBuf>,
    vp_anims: &[(String, f32)],
    bones: &[String],
    part_groups: &[ScenePartGroup],
    vpk_particles: &[String],
    fps: u32,
    busy: bool,
) -> EditorAction {
    let mut action = EditorAction::None;

    theme::card_frame().show(ui, |ui| {
        // Sub-tab switcher for clean, uncluttered navigation
        ui.horizontal_wrapped(|ui| {
            let ctx = ui.ctx().clone();
            for (tab, icon, key) in [
                (EditorSubTab::Character, Icon::Person, "ed_sub_character"),
                (EditorSubTab::Bones, Icon::AccessibilityNew, "ed_sub_bones"),
                (EditorSubTab::Lights, Icon::LightMode, "ed_sub_lights"),
                (EditorSubTab::Environment, Icon::Public, "ed_sub_environment"),
                (EditorSubTab::Camera, Icon::Videocam, "ed_sub_camera"),
                (EditorSubTab::Effects, Icon::AutoAwesome, "ed_sub_effects"),
            ] {
                let active = ed.sub_tab == tab;
                let lbl = i18n.t(key);
                let btn = icons::toggle_button(&ctx, active, icon, &lbl);
                if ui.add(btn).clicked() {
                    ed.sub_tab = tab;
                }
            }
        });

        ui.separator();

        let body_h = (ui.available_height() - 42.0).max(160.0);
        egui::ScrollArea::vertical()
            .max_height(body_h)
            .show(ui, |ui| match ed.sub_tab {
                EditorSubTab::Character => {
                    // --- Video-Editor Model Channels (zero-reload persistent layers) ---
                    ui.horizontal(|ui| {
                        let ctx = ui.ctx().clone();
                        ui.add(icons::image(&ctx, Icon::Layers, 15.0, theme::ACCENT_BLUE()));
                        ui.strong(egui::RichText::new(i18n.t("ed_channels_heading")).color(theme::ACCENT_BLUE()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(icons::small_button(&ctx, Icon::Add, &i18n.t("ed_channel_add"))).clicked() {
                                action = EditorAction::AddChannel;
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(i18n.t("ed_channels_hint"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                    ui.add_space(2.0);

                    let ch_count = ed.channels.len();
                    for i in 0..ch_count {
                        let active = i == ed.active_channel;
                        let color = EditorState::channel_color(i);
                        let ch_name = ed.channels[i].name.clone();
                        let ch_visible = ed.channels[i].visible;
                        let ch_file = if active {
                            ed.active_model_glb
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_string()
                        } else {
                            ed.channels[i]
                                .glb
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_string()
                        };

                        let row_fill = if active {
                            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36)
                        } else {
                            theme::BG_WIDGET()
                        };
                        let row_stroke = if active {
                            Stroke::new(1.5_f32, color)
                        } else {
                            Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
                        };
                        egui::Frame::none()
                            .fill(row_fill)
                            .stroke(row_stroke)
                            .rounding(Rounding::same(5.0))
                            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    // Select channel (instant, zero viewport reload)
                                    let btn_lbl = if ch_file.is_empty() {
                                        format!("{} ({})", ch_name, i18n.t("ed_channel_empty"))
                                    } else {
                                        ch_name.clone()
                                    };
                                    let btn = egui::Button::new(
                                        egui::RichText::new(btn_lbl)
                                            .strong()
                                            .color(if active { Color32::WHITE } else { color }),
                                    )
                                    .fill(if active { color } else { theme::BG_DARK() })
                                    .stroke(Stroke::new(1.0_f32, color));
                                    if ui.add(btn).clicked() && !active {
                                        action = EditorAction::SwitchChannel(i);
                                    }

                                    if !ch_file.is_empty() && ch_file != format!("{}.glb", ch_name) && ch_file != format!("{}.gltf", ch_name) {
                                        ui.label(
                                            egui::RichText::new(&ch_file)
                                                .small()
                                                .color(theme::TEXT_MUTED()),
                                        );
                                    }

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let ctx = ui.ctx().clone();
                                        if ch_count > 1 {
                                            if ui
                                                .add(icons::icon_button(&ctx, Icon::Delete, 13.0, theme::TEXT_MUTED()))
                                                .on_hover_text(i18n.t("ed_channel_remove"))
                                                .clicked()
                                            {
                                                action = EditorAction::RemoveChannel(i);
                                            }
                                        }
                                        if ui
                                            .add(icons::small_button(&ctx, Icon::MyLocation, &i18n.t("ed_channel_focus")))
                                            .on_hover_text(i18n.t("ed_channel_focus_hint"))
                                            .clicked()
                                        {
                                            action = EditorAction::FocusChannel(i);
                                        }
                                        let vis_icon = if ch_visible { Icon::Visibility } else { Icon::VisibilityOff };
                                        let vis_tint = if ch_visible { theme::ACCENT_GREEN() } else { theme::TEXT_MUTED() };
                                        let vis_tip = if ch_visible { i18n.t("ed_channel_show") } else { i18n.t("ed_channel_hide") };
                                        if ui
                                            .add(icons::icon_button(&ctx, vis_icon, 14.0, vis_tint))
                                            .on_hover_text(vis_tip)
                                            .clicked()
                                        {
                                            ed.channels[i].visible = !ed.channels[i].visible;
                                        }
                                    });
                                });
                            });
                    }

                    ui.separator();

                    // Active channel name & 3D model assignment
                    if let Some(ch) = ed.channels.get_mut(ed.active_channel) {
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("ed_channel_name"));
                            ui.add(
                                egui::TextEdit::singleline(&mut ch.name)
                                    .desired_width(140.0),
                            );
                        });
                    }

                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_character"));
                        let cur_glb = preview_glb
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str())
                            .unwrap_or("...");
                        egui::ComboBox::from_id_salt("ed_glb_combo")
                            .selected_text(cur_glb)
                            .show_ui(ui, |ui| {
                                for g in local_glbs {
                                    let n = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                    if ui.selectable_label(preview_glb.as_ref() == Some(g), n).clicked() {
                                        *preview_glb = Some(g.clone());
                                        action = EditorAction::LoadGlb(g.clone());
                                    }
                                }
                                if !local_maps.is_empty() {
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(i18n.t("ed_bg_env3d"))
                                            .small()
                                            .color(theme::ACCENT_AMBER()),
                                    );
                                    for m in local_maps {
                                        let n = m.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        if ui.selectable_label(preview_glb.as_ref() == Some(m), n).clicked() {
                                            *preview_glb = Some(m.clone());
                                            action = EditorAction::LoadGlb(m.clone());
                                        }
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        ui.label(i18n.t("anim_target_scene"));
                        let cur_sc = selected_scene
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str())
                            .unwrap_or("...");
                        egui::ComboBox::from_id_salt("ed_scene_combo")
                            .selected_text(cur_sc)
                            .show_ui(ui, |ui| {
                                for sc in scenes {
                                    let n = sc.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                    ui.selectable_value(selected_scene, Some(sc.clone()), n);
                                }
                            });
                    });

                    ui.separator();
                    ui.horizontal(|ui| {
                        let ctx = ui.ctx().clone();
                        ui.strong(egui::RichText::new(i18n.t("ed_char_transform")).color(theme::ACCENT_AMBER()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(icons::small_button(&ctx, Icon::Refresh, &i18n.t("ed_reset"))).clicked() {
                                ed.char_pos = [0.0, 0.0, 0.0];
                                ed.char_rot_deg = [0.0, 0.0, 0.0];
                                ed.char_scale = 1.0;
                            }
                            if ui
                                .add(icons::small_toggle_button(
                                    &ctx,
                                    ed.move_model_mode,
                                    Icon::OpenWith,
                                    &i18n.t("ed_move_3d_btn"),
                                ))
                                .on_hover_text(i18n.t("ed_move_3d_hint"))
                                .clicked()
                            {
                                ed.move_model_mode = !ed.move_model_mode;
                            }
                            if ui
                                .add(icons::small_button(&ctx, Icon::CenterFocusStrong, &i18n.t("ed_place_at_cam_btn")))
                                .on_hover_text(i18n.t("ed_place_at_cam_hint"))
                                .clicked()
                            {
                                action = EditorAction::PlaceActiveAtCamera;
                            }
                        });
                    });
                    ui.label(egui::RichText::new(i18n.t("ed_char_pos")).small().color(theme::TEXT_MUTED()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut ed.char_pos[0]).prefix("X ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut ed.char_pos[1]).prefix("Y ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut ed.char_pos[2]).prefix("Z ").speed(0.05));
                    });
                    ui.label(egui::RichText::new(i18n.t("ed_char_rot")).small().color(theme::TEXT_MUTED()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut ed.char_rot_deg[0]).prefix("Rx ").speed(1.0).range(-180.0..=180.0));
                        ui.add(egui::DragValue::new(&mut ed.char_rot_deg[1]).prefix("Ry ").speed(1.0).range(-180.0..=180.0));
                        ui.add(egui::DragValue::new(&mut ed.char_rot_deg[2]).prefix("Rz ").speed(1.0).range(-180.0..=180.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_char_scale"));
                        ui.add(egui::Slider::new(&mut ed.char_scale, 0.05..=8.0).max_decimals(2));
                    });

                    ui.separator();
                    draw_model_parts_ui(
                        ui,
                        part_groups,
                        &mut ed.hidden_parts,
                        &mut ed.part_search,
                        i18n,
                        "ed_parts",
                    );

                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let browse_lbl = format!(
                            "{} ({})",
                            i18n.t("ed_anim_browse_btn"),
                            vp_anims.len()
                        );
                        let is_open = ed.bottom_tab == EditorBottomTab::Animations;
                        let btn = if is_open {
                            theme::accent_button(&browse_lbl)
                        } else {
                            theme::primary_button(&browse_lbl)
                        };
                        if ui.add_enabled(!vp_anims.is_empty(), btn).clicked() {
                            ed.bottom_tab = if is_open {
                                ed.preview_anim = None;
                                EditorBottomTab::Timeline
                            } else {
                                EditorBottomTab::Animations
                            };
                        }
                        if let Some(ref pick) = ed.clip_picker_anim.clone() {
                            let short = pick.rsplit('/').next().unwrap_or(pick);
                            ui.label(egui::RichText::new(short).small().color(theme::TEXT_MUTED()));
                            if ui.small_button(i18n.t("ed_btn_add_clip")).clicked() {
                                let dur = vp_anims
                                    .iter()
                                    .find(|(n, _)| n == pick)
                                    .map(|(_, d)| *d)
                                    .unwrap_or(1.5);
                                ed.add_clip(pick.clone(), dur, fps);
                            }
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Button::new(i18n.t("ed_btn_import_anim")))
                            .clicked()
                        {
                            action = EditorAction::ImportCustomAnim;
                        }
                    });
                    if !local_glbs.is_empty() {
                        ui.horizontal(|ui| {
                            let cur_src = import_source_glb
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("...");
                            egui::ComboBox::from_id_salt("ed_import_local_glb")
                                .width(150.0)
                                .selected_text(cur_src)
                                .show_ui(ui, |ui| {
                                    for g in local_glbs {
                                        let n = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        ui.selectable_value(import_source_glb, Some(g.clone()), n);
                                    }
                                });
                            if let Some(src) = import_source_glb.clone() {
                                if ui
                                    .add_enabled(!busy, egui::Button::new(i18n.t("ed_btn_import_local_glb")))
                                    .clicked()
                                {
                                    action = EditorAction::ImportLocalGlb(src);
                                }
                            }
                        });
                    }
                }

                EditorSubTab::Bones => {
                    ui.label(egui::RichText::new(i18n.t("ed_bone_help")).small().color(theme::TEXT_MUTED()));
                    ui.add_space(4.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::All, i18n.t("ed_bone_group_all"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::Head, i18n.t("ed_bone_group_head"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::Torso, i18n.t("ed_bone_group_torso"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::ArmL, i18n.t("ed_bone_group_arm_l"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::ArmR, i18n.t("ed_bone_group_arm_r"));
                        ui.selectable_value(&mut ed.bone_group, BoneGroupFilter::Legs, i18n.t("ed_bone_group_legs"));
                    });

                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_bone_search"));
                        ui.text_edit_singleline(&mut ed.bone_search);
                    });

                    let cur_frame = ed.current_frame.round() as i32;
                    if let Some(bone) = ed.selected_bone.clone() {
                        ui.add_space(4.0);
                        theme::card_frame().show(ui, |ui| {
                            let mut delta = ed
                                .bone_keyframes
                                .get(&bone)
                                .map(|tr| eval_bone_delta(tr, ed.current_frame))
                                .unwrap_or_default();
                            let kf_count = ed.bone_keyframes.get(&bone).map(|m| m.len()).unwrap_or(0);

                            ui.horizontal(|ui| {
                                ui.strong(egui::RichText::new(&bone).color(theme::ACCENT_GREEN()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new(i18n.tf("ed_bone_keys_count", "count", kf_count))
                                            .small()
                                            .color(theme::TEXT_MUTED()),
                                    );
                                });
                            });

                            let mut changed = false;
                            ui.label(egui::RichText::new(i18n.t("ed_bone_rot_tilt")).small().color(theme::TEXT_MUTED()));
                            changed |= ui.add(egui::Slider::new(&mut delta.rot_deg[0], -180.0..=180.0).suffix("°")).changed();
                            ui.label(egui::RichText::new(i18n.t("ed_bone_rot_turn")).small().color(theme::TEXT_MUTED()));
                            changed |= ui.add(egui::Slider::new(&mut delta.rot_deg[1], -180.0..=180.0).suffix("°")).changed();
                            ui.label(egui::RichText::new(i18n.t("ed_bone_rot_roll")).small().color(theme::TEXT_MUTED()));
                            changed |= ui.add(egui::Slider::new(&mut delta.rot_deg[2], -180.0..=180.0).suffix("°")).changed();

                            ui.label(egui::RichText::new(i18n.t("ed_bone_pos")).small().color(theme::TEXT_MUTED()));
                            ui.horizontal(|ui| {
                                changed |= ui.add(egui::DragValue::new(&mut delta.pos_offset[0]).prefix("Tx ").speed(0.01)).changed();
                                changed |= ui.add(egui::DragValue::new(&mut delta.pos_offset[1]).prefix("Ty ").speed(0.01)).changed();
                                changed |= ui.add(egui::DragValue::new(&mut delta.pos_offset[2]).prefix("Tz ").speed(0.01)).changed();
                            });

                            if changed {
                                ed.bone_keyframes
                                    .entry(bone.clone())
                                    .or_default()
                                    .insert(cur_frame, delta);
                            }

                            ui.horizontal(|ui| {
                                if ui.add(theme::primary_button(&i18n.t("ed_btn_add_key"))).clicked() {
                                    ed.bone_keyframes
                                        .entry(bone.clone())
                                        .or_default()
                                        .insert(cur_frame, delta);
                                }
                                if ui.button(i18n.t("ed_btn_del_key")).clicked() {
                                    if let Some(tr) = ed.bone_keyframes.get_mut(&bone) {
                                        tr.remove(&cur_frame);
                                    }
                                }
                                if ui.button(i18n.t("ed_btn_reset_bone")).clicked() {
                                    ed.bone_keyframes
                                        .entry(bone.clone())
                                        .or_default()
                                        .insert(cur_frame, BonePoseDelta::default());
                                }
                            });
                        });
                    }

                    ui.separator();
                    let bq = ed.bone_search.to_lowercase();
                    for bone in bones {
                        if !matches_bone_group(bone, ed.bone_group) {
                            continue;
                        }
                        if !bq.is_empty() && !bone.to_lowercase().contains(&bq) {
                            continue;
                        }
                        let has_kfs = ed
                            .bone_keyframes
                            .get(bone)
                            .map(|m| !m.is_empty())
                            .unwrap_or(false);
                        let lbl = if has_kfs {
                            format!("* {}", bone)
                        } else {
                            bone.clone()
                        };
                        let is_sel = ed.selected_bone.as_deref() == Some(bone.as_str());
                        if ui.selectable_label(is_sel, lbl).clicked() {
                            ed.selected_bone = Some(bone.clone());
                        }
                    }
                }

                EditorSubTab::Lights => {
                    // Deadlock Stylized NPR Look controls (4 core Valve style parameters + Outline & Bloom)
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(
                                egui::RichText::new(i18n.t("dl_style_heading"))
                                    .color(theme::ACCENT_AMBER()),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let is_dl = vp_settings.render_mode == RenderMode::Deadlock;
                                let lbl = if is_dl {
                                    i18n.t("dl_style_active")
                                } else {
                                    i18n.t("dl_style_enable")
                                };
                                let btn = if is_dl {
                                    theme::primary_button(&lbl)
                                } else {
                                    egui::Button::new(lbl)
                                };
                                if ui.add(btn).clicked() {
                                    vp_settings.render_mode = RenderMode::Deadlock;
                                }
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_style_presets")).small().color(theme::TEXT_MUTED()));
                            for (pid, pkey) in [
                                ("classic", "dl_preset_classic"),
                                ("hideout_warm", "dl_preset_hideout"),
                                ("noir_comic", "dl_preset_noir"),
                            ] {
                                if ui.small_button(i18n.t(pkey)).clicked() {
                                    vp_settings.render_mode = RenderMode::Deadlock;
                                    vp_settings.deadlock_style = DeadlockStyle::preset(pid);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_shadow_tint")).small());
                            ui.color_edit_button_rgb(&mut vp_settings.deadlock_style.shadow_tint);
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_ramp_softness")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.ramp_softness, 0.05..=0.90)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_rim_intensity")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.rim_intensity, 0.0..=2.0)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_spec_cutoff")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.spec_cutoff, 0.05..=0.95)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_outline_strength")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.outline_strength, 0.0..=1.0)
                                    .max_decimals(2),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("dl_bloom_strength")).small());
                            ui.add(
                                egui::Slider::new(&mut vp_settings.deadlock_style.bloom_strength, 0.0..=0.80)
                                    .max_decimals(2),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    ui.separator();

                    ui.strong(egui::RichText::new(i18n.t("ed_lights_heading")).color(theme::ACCENT_AMBER()));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut vp_settings.use_custom_lights, i18n.t("ed_lights_use_custom"));
                        ui.checkbox(&mut vp_settings.show_light_gizmos, i18n.t("ed_lights_gizmos"));
                    });
                    // Light keyframes (animate lights over the timeline).
                    let cur_f = ed.current_frame.round() as i32;
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary_button(&i18n.t("ed_lights_add_key"))).clicked() {
                            ed.light_keyframes.insert(cur_f, vp_settings.lights.clone());
                        }
                        if ui.button(i18n.t("ed_lights_del_key")).clicked() {
                            ed.light_keyframes.remove(&cur_f);
                        }
                        ui.label(
                            egui::RichText::new(i18n.tf("ed_lights_key_count", "count", ed.light_keyframes.len()))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_lights_ambient"));
                        ui.add(egui::Slider::new(&mut vp_settings.ambient_strength, 0.0..=1.0).max_decimals(2));
                    });

                    ui.horizontal_wrapped(|ui| {
                        if vp_settings.lights.len() < MAX_SCENE_LIGHTS {
                            if ui.add(theme::primary_button(&i18n.t("ed_lights_add_sun"))).clicked() {
                                vp_settings.use_custom_lights = true;
                                vp_settings.lights.push(SceneLight::default_sun());
                            }
                            if ui.add(theme::accent_button(&i18n.t("ed_lights_add_point"))).clicked() {
                                vp_settings.use_custom_lights = true;
                                let idx = vp_settings.lights.len() + 1;
                                vp_settings.lights.push(SceneLight::default_point(idx));
                            }
                        }
                        if ui.button(i18n.t("ed_lights_preset_studio")).clicked() {
                            vp_settings.use_custom_lights = true;
                            vp_settings.ambient_strength = 0.25;
                            vp_settings.lights = vec![
                                SceneLight::default_sun(),
                                SceneLight::default_point(1),
                            ];
                        }
                        if ui.button(i18n.t("ed_lights_preset_dusk")).clicked() {
                            vp_settings.use_custom_lights = true;
                            vp_settings.ambient_strength = 0.16;
                            let mut sun = SceneLight::default_sun();
                            sun.name = "Dusk Sun".to_string();
                            sun.color = [1.0, 0.62, 0.34];
                            sun.intensity = 1.6;
                            sun.azimuth_deg = -45.0;
                            sun.elevation_deg = 22.0;
                            let mut rim = SceneLight::default_point(1);
                            rim.name = "Cyan Rim".to_string();
                            rim.color = [0.28, 0.72, 1.0];
                            rim.intensity = 3.2;
                            rim.pos = [1.4, 2.2, -1.8];
                            vp_settings.lights = vec![sun, rim];
                        }
                    });

                    let mut remove_idx: Option<usize> = None;
                    for (idx, light) in vp_settings.lights.iter_mut().enumerate() {
                        ui.add_space(4.0);
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut light.enabled, "");
                                let badge = match light.kind {
                                    LightKind::Sun => "SUN",
                                    LightKind::Point => "POINT",
                                };
                                ui.colored_label(theme::ACCENT_AMBER(), badge);
                                ui.add(egui::TextEdit::singleline(&mut light.name).desired_width(110.0));
                                ui.color_edit_button_rgb(&mut light.color);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("x").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("ed_lights_intensity"));
                                ui.add(egui::Slider::new(&mut light.intensity, 0.0..=10.0).max_decimals(2));
                            });
                            match light.kind {
                                LightKind::Sun => {
                                    ui.horizontal(|ui| {
                                        ui.label(i18n.t("ed_lights_azimuth"));
                                        ui.add(egui::Slider::new(&mut light.azimuth_deg, -180.0..=180.0).suffix("°"));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(i18n.t("ed_lights_elevation"));
                                        ui.add(egui::Slider::new(&mut light.elevation_deg, 5.0..=89.0).suffix("°"));
                                    });
                                }
                                LightKind::Point => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut light.pos[0]).prefix("X ").speed(0.08));
                                        ui.add(egui::DragValue::new(&mut light.pos[1]).prefix("Y ").speed(0.08));
                                        ui.add(egui::DragValue::new(&mut light.pos[2]).prefix("Z ").speed(0.08));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(i18n.t("ed_lights_range"));
                                        ui.add(egui::Slider::new(&mut light.range, 1.0..=40.0).max_decimals(1));
                                    });
                                }
                            }
                        });
                    }
                    if let Some(idx) = remove_idx {
                        vp_settings.lights.remove(idx);
                    }
                }

                EditorSubTab::Environment => {
                    ui.strong(egui::RichText::new(i18n.t("ed_bg_heading")).color(theme::ACCENT_BLUE()));
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(ed.bg_kind == BackgroundKind::None, i18n.t("ed_bg_none")).clicked() {
                            ed.bg_kind = BackgroundKind::None;
                            ed.bg_path = None;
                            action = EditorAction::SetBackground(BackgroundKind::None, None);
                        }
                        if ui.button(i18n.t("ed_bg_browse_img")).clicked() {
                            if let Some(img) = rfd::FileDialog::new()
                                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                .pick_file()
                            {
                                ed.bg_kind = BackgroundKind::Image;
                                ed.bg_path = Some(img.clone());
                                action = EditorAction::SetBackground(BackgroundKind::Image, Some(img));
                            }
                        }
                        if ui.button(i18n.t("ed_bg_browse_glb")).clicked() {
                            if let Some(glb) = rfd::FileDialog::new()
                                .add_filter("3D Environment", &["glb", "gltf"])
                                .pick_file()
                            {
                                ed.bg_kind = BackgroundKind::Env3D;
                                ed.bg_path = Some(glb.clone());
                                action = EditorAction::SetBackground(BackgroundKind::Env3D, Some(glb));
                            }
                        }
                    });

                    if !local_maps.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("ed_bg_pick_map"));
                            let cur_map = ed
                                .bg_path
                                .as_ref()
                                .filter(|_| ed.bg_kind == BackgroundKind::Env3D)
                                .and_then(|p| p.file_name())
                                .and_then(|s| s.to_str())
                                .unwrap_or("...");
                            egui::ComboBox::from_id_salt("ed_bg_map_combo")
                                .selected_text(cur_map)
                                .show_ui(ui, |ui| {
                                    for m in local_maps {
                                        let n = m.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                        if ui.selectable_label(ed.bg_path.as_ref() == Some(m), n).clicked() {
                                            ed.bg_kind = BackgroundKind::Env3D;
                                            ed.bg_path = Some(m.clone());
                                            action = EditorAction::SetBackground(BackgroundKind::Env3D, Some(m.clone()));
                                        }
                                    }
                                });
                        });
                    }

                    if ed.bg_kind == BackgroundKind::Env3D {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("ed_bg_env_pos")).small().color(theme::TEXT_MUTED()));
                            ui.add(egui::DragValue::new(&mut ed.env_pos[0]).prefix("X ").speed(0.25));
                            ui.add(egui::DragValue::new(&mut ed.env_pos[1]).prefix("Y ").speed(0.25));
                            ui.add(egui::DragValue::new(&mut ed.env_pos[2]).prefix("Z ").speed(0.25));
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("ed_bg_env_scale")).small().color(theme::TEXT_MUTED()));
                            ui.add(egui::DragValue::new(&mut ed.env_scale).prefix("S ").speed(0.02).range(0.005..=20.0));
                            ui.add(egui::DragValue::new(&mut ed.env_rot_y).prefix("Ry ").speed(1.0).range(-180.0..=180.0));
                            if ui.small_button(i18n.t("ed_reset")).clicked() {
                                ed.env_pos = [0.0, 0.0, 0.0];
                                ed.env_rot_y = 0.0;
                                ed.env_scale = 1.0;
                            }
                        });

                        // "Place in lobby" preset: anchor the active character at the
                        // dl_hideout lobby spot. The spawn is stored as the scale-
                        // independent native map coordinate and multiplied by the
                        // current env scale, so it lands on the same world spot at any
                        // env scale (0.77 -> (48, 94.2, -313.5); 1.0 -> 1:1 native).
                        let is_hideout = ed
                            .bg_path
                            .as_ref()
                            .and_then(|p| p.file_stem())
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_lowercase().contains("dl_hideout"))
                            .unwrap_or(false);
                        if is_hideout {
                            ui.add_space(2.0);
                            if ui
                                .add(icons::accent_button(&ui.ctx().clone(), Icon::MyLocation, &i18n.t("ed_bg_place_lobby")))
                                .on_hover_text(i18n.t("ed_bg_place_lobby_hint"))
                                .clicked()
                            {
                                let s = ed.env_scale.max(0.005);
                                let world = [
                                    EditorState::LOBBY_NATIVE[0] * s + ed.env_pos[0],
                                    EditorState::LOBBY_NATIVE[1] * s + ed.env_pos[1],
                                    EditorState::LOBBY_NATIVE[2] * s + ed.env_pos[2],
                                ];
                                ed.char_pos = world;
                                action = EditorAction::PlaceInLobby(world);
                            }
                        }
                    }
                }

                EditorSubTab::Camera => {
                    ui.strong(egui::RichText::new(i18n.t("ed_cam_heading")).color(theme::ACCENT_BLUE()));
                    ui.checkbox(&mut ed.follow_camera_timeline, i18n.t("ed_cam_follow_tl"));

                    let cur_frame = ed.current_frame.round() as i32;
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(theme::primary_button(&i18n.t("ed_cam_add_key"))).clicked() {
                            ed.camera_keyframes.insert(
                                cur_frame,
                                CameraKeyframe {
                                    pan: [vp_settings.pan_x, vp_settings.pan_y, vp_settings.pan_z],
                                    yaw: vp_settings.yaw,
                                    pitch: vp_settings.pitch,
                                    distance: vp_settings.distance,
                                    fov_deg: vp_settings.fov_deg,
                                },
                            );
                        }
                        if ui.button(i18n.t("ed_cam_del_key")).clicked() {
                            ed.camera_keyframes.remove(&cur_frame);
                        }
                        if ui.button(i18n.t("ed_cam_frame_char")).clicked() {
                            vp_settings.pan_x = 0.0;
                            vp_settings.pan_y = 0.0;
                            vp_settings.pan_z = 0.0;
                            vp_settings.yaw = 0.45;
                            vp_settings.pitch = 0.18;
                            vp_settings.distance = 3.0;
                            vp_settings.fov_deg = 42.0;
                        }
                    });

                    ui.separator();
                    ui.label(egui::RichText::new(i18n.t("ed_cam_target")).small().color(theme::TEXT_MUTED()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut vp_settings.pan_x).prefix("X ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut vp_settings.pan_y).prefix("Y ").speed(0.05));
                        ui.add(egui::DragValue::new(&mut vp_settings.pan_z).prefix("Z ").speed(0.05));
                    });

                    ui.label(egui::RichText::new(i18n.t("ed_cam_orbit")).small().color(theme::TEXT_MUTED()));
                    let mut yaw_deg = vp_settings.yaw.to_degrees();
                    let mut pitch_deg = vp_settings.pitch.to_degrees();
                    if ui.add(egui::Slider::new(&mut yaw_deg, -180.0..=180.0).prefix("Yaw ").suffix("°")).changed() {
                        vp_settings.yaw = yaw_deg.to_radians();
                    }
                    if ui.add(egui::Slider::new(&mut pitch_deg, -75.0..=75.0).prefix("Pitch ").suffix("°")).changed() {
                        vp_settings.pitch = pitch_deg.to_radians();
                    }

                    ui.label(egui::RichText::new(i18n.t("ed_cam_dist_fov")).small().color(theme::TEXT_MUTED()));
                    ui.add(egui::Slider::new(&mut vp_settings.distance, 0.3..=100.0).prefix("Zoom ").logarithmic(true));
                    ui.add(egui::Slider::new(&mut vp_settings.fov_deg, 15.0..=105.0).prefix("FOV ").suffix("°"));

                    let world_tgt = [
                        ed.char_pos[0] + char_base_center.x * ed.char_scale.max(0.02) + vp_settings.pan_x,
                        ed.char_pos[1] + char_base_center.y * ed.char_scale.max(0.02) + vp_settings.pan_y,
                        ed.char_pos[2] + char_base_center.z * ed.char_scale.max(0.02) + vp_settings.pan_z,
                    ];
                    ui.label(
                        egui::RichText::new(format!("Target: ({:.2}, {:.2}, {:.2})", world_tgt[0], world_tgt[1], world_tgt[2]))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }

                EditorSubTab::Effects => {
                    // ── Section 1: Classic Video Post-Effects ──
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut vp_settings.use_post_fx, i18n.t("fx_enable"));
                        if ui.small_button(i18n.t("fx_reset")).clicked() {
                            vp_settings.post_fx = VideoPostFx::default();
                            vp_settings.use_post_fx = false;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(i18n.t("fx_presets")).small().color(theme::TEXT_MUTED()));
                        if ui.button(i18n.t("fx_preset_cinematic")).clicked() {
                            vp_settings.use_post_fx = true;
                            vp_settings.post_fx = VideoPostFx {
                                exposure: 0.08,
                                contrast: 1.18,
                                saturation: 1.08,
                                temperature: 0.14,
                                bloom: 0.28,
                                vignette: 0.48,
                                grain: 0.12,
                                chromatic_aberration: 0.15,
                                letterbox: 0.55,
                                fade_in_frames: 12,
                                fade_out_frames: 15,
                            };
                        }
                        if ui.button(i18n.t("fx_preset_neon")).clicked() {
                            vp_settings.use_post_fx = true;
                            vp_settings.post_fx = VideoPostFx {
                                exposure: 0.15,
                                contrast: 1.28,
                                saturation: 1.42,
                                temperature: -0.25,
                                bloom: 0.65,
                                vignette: 0.42,
                                grain: 0.06,
                                chromatic_aberration: 0.45,
                                letterbox: 0.35,
                                fade_in_frames: 0,
                                fade_out_frames: 0,
                            };
                        }
                        if ui.button(i18n.t("fx_preset_noir")).clicked() {
                            vp_settings.use_post_fx = true;
                            vp_settings.post_fx = VideoPostFx {
                                exposure: -0.05,
                                contrast: 1.45,
                                saturation: 0.08,
                                temperature: -0.10,
                                bloom: 0.18,
                                vignette: 0.70,
                                grain: 0.38,
                                chromatic_aberration: 0.0,
                                letterbox: 0.65,
                                fade_in_frames: 18,
                                fade_out_frames: 24,
                            };
                        }
                    });

                    let fx = &mut vp_settings.post_fx;
                    let mut fx_changed = false;
                    theme::card_frame().show(ui, |ui| {
                        for (key, val, range) in [
                            ("fx_exposure", &mut fx.exposure, -2.0..=2.0),
                            ("fx_contrast", &mut fx.contrast, 0.4..=2.0),
                            ("fx_saturation", &mut fx.saturation, 0.0..=2.0),
                            ("fx_temperature", &mut fx.temperature, -1.0..=1.0),
                            ("fx_bloom", &mut fx.bloom, 0.0..=1.0),
                            ("fx_vignette", &mut fx.vignette, 0.0..=1.0),
                            ("fx_grain", &mut fx.grain, 0.0..=1.0),
                            ("fx_ca", &mut fx.chromatic_aberration, 0.0..=1.0),
                            ("fx_letterbox", &mut fx.letterbox, 0.0..=1.0),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(i18n.t(key));
                                if ui.add(egui::Slider::new(val, range).max_decimals(2)).changed() {
                                    fx_changed = true;
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("fx_fade_in"));
                            if ui.add(egui::DragValue::new(&mut fx.fade_in_frames).range(0..=240)).changed() {
                                fx_changed = true;
                            }
                            ui.label(i18n.t("fx_fade_out"));
                            if ui.add(egui::DragValue::new(&mut fx.fade_out_frames).range(0..=240)).changed() {
                                fx_changed = true;
                            }
                        });
                    });
                    if fx_changed {
                        vp_settings.use_post_fx = true;
                    }

                    ui.separator();

                    // ── Section 2: Deadlock VPK & Preset Particles ──
                    ui.strong(egui::RichText::new(i18n.t("pt_heading")).color(theme::ACCENT_BLUE()));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(i18n.t("pt_presets")).small().color(theme::TEXT_MUTED()));
                        for (kind, lbl) in [
                            ("sparks", "+ Sparks"),
                            ("smoke", "+ Smoke"),
                            ("embers", "+ Embers"),
                            ("mystic", "+ Mystic Aura"),
                        ] {
                            if ui.button(lbl).clicked() {
                                vp_settings.particles.push(ParticleEmitter::preset(kind, 1, ed.total_frames));
                            }
                        }
                    });

                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, theme::accent_button(&i18n.t("pt_load_vpk"))).clicked() {
                            action = EditorAction::LoadVpkParticleList;
                        }
                        if !vpk_particles.is_empty() {
                            ui.label(
                                egui::RichText::new(format!("{} .vpcf_c", vpk_particles.len()))
                                    .small()
                                    .color(theme::ACCENT_GREEN()),
                            );
                        }
                    });

                    if !vpk_particles.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(i18n.t("vpk_search"));
                            ui.add(egui::TextEdit::singleline(&mut ed.particle_search).desired_width(220.0));
                            let can_add = ed.selected_vpk_particle.is_some() && !busy;
                            if ui.add_enabled(can_add, theme::primary_button(&i18n.t("pt_add_vpk"))).clicked() {
                                if let Some(p) = ed.selected_vpk_particle.clone() {
                                    action = EditorAction::ExtractVpkParticle(p);
                                }
                            }
                        });
                        let q = ed.particle_search.to_lowercase();
                        egui::ScrollArea::vertical()
                            .id_salt("vpk_particle_list_scroll")
                            .max_height(115.0)
                            .show(ui, |ui| {
                                let mut shown = 0usize;
                                for entry in vpk_particles {
                                    if !q.is_empty() && !entry.to_lowercase().contains(&q) {
                                        continue;
                                    }
                                    shown += 1;
                                    if shown > 120 {
                                        break;
                                    }
                                    let short = entry.trim_start_matches("particles/");
                                    let is_sel = ed.selected_vpk_particle.as_deref() == Some(entry.as_str());
                                    if ui.selectable_label(is_sel, short).clicked() {
                                        ed.selected_vpk_particle = Some(entry.clone());
                                    }
                                }
                            });
                    }

                    let mut rm_p: Option<usize> = None;
                    for (idx, pt) in vp_settings.particles.iter_mut().enumerate() {
                        ui.add_space(4.0);
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut pt.enabled, "");
                                ui.colored_label(
                                    theme::ACCENT_AMBER(),
                                    if pt.vpk_path.is_some() { "VPK" } else { "FX" },
                                );
                                ui.add(egui::TextEdit::singleline(&mut pt.name).desired_width(130.0));
                                ui.color_edit_button_rgb(&mut pt.color);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("x").clicked() {
                                        rm_p = Some(idx);
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_pos"));
                                ui.add(egui::DragValue::new(&mut pt.pos[0]).prefix("X ").speed(0.06));
                                ui.add(egui::DragValue::new(&mut pt.pos[1]).prefix("Y ").speed(0.06));
                                ui.add(egui::DragValue::new(&mut pt.pos[2]).prefix("Z ").speed(0.06));
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_scale"));
                                ui.add(egui::Slider::new(&mut pt.scale, 0.03..=1.2).max_decimals(2));
                                ui.label(i18n.t("pt_count"));
                                ui.add(egui::DragValue::new(&mut pt.count).range(8..=400));
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_speed"));
                                ui.add(egui::DragValue::new(&mut pt.speed).range(0.0..=10.0).speed(0.08));
                                ui.label(i18n.t("pt_gravity"));
                                ui.add(egui::DragValue::new(&mut pt.gravity).range(-6.0..=6.0).speed(0.08));
                                ui.checkbox(&mut pt.additive, i18n.t("pt_additive"));
                            });
                            ui.horizontal(|ui| {
                                ui.label(i18n.t("pt_frames"));
                                ui.add(egui::DragValue::new(&mut pt.start_frame).prefix("In ").range(1..=4999));
                                ui.add(egui::DragValue::new(&mut pt.end_frame).prefix("Out ").range(2..=5000));
                            });
                        });
                    }
                    if let Some(idx) = rm_p {
                        vp_settings.particles.remove(idx);
                    }
                }
            });

        ui.separator();
        if selected_scene.is_some() {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, theme::accent_button(&i18n.t("ed_btn_bake_open")))
                    .clicked()
                {
                    action = EditorAction::BakeAndOpenBlender;
                }
                if ui
                    .add_enabled(!busy, theme::primary_button(&i18n.t("ed_btn_bake_render")))
                    .clicked()
                {
                    action = EditorAction::BakeAndRenderMp4;
                }
            });
        } else {
            ui.colored_label(theme::ACCENT_AMBER(), i18n.t("ed_no_scene"));
        }
    });

    action
}

fn matches_anim_category(name: &str, cat: AnimCategoryFilter) -> bool {
    if cat == AnimCategoryFilter::All {
        return true;
    }
    let is_custom = name.starts_with("custom/");
    if cat == AnimCategoryFilter::Custom {
        return is_custom;
    }
    let lo = name.to_lowercase();
    let is_idle_ui = lo.contains("idle")
        || lo.contains("ui_")
        || lo.contains("emote")
        || lo.contains("select")
        || lo.contains("lobby")
        || lo.contains("shop")
        || lo.contains("stand")
        || lo.contains("pose");
    let is_move = lo.contains("run")
        || lo.contains("walk")
        || lo.contains("sprint")
        || lo.contains("dash")
        || lo.contains("jump")
        || lo.contains("fall")
        || lo.contains("land")
        || lo.contains("crouch")
        || lo.contains("slide")
        || lo.contains("zipline")
        || lo.contains("mantle")
        || lo.contains("air")
        || lo.contains("move");
    let is_combat = lo.contains("fire")
        || lo.contains("shoot")
        || lo.contains("attack")
        || lo.contains("melee")
        || lo.contains("punch")
        || lo.contains("reload")
        || lo.contains("aim")
        || lo.contains("parry")
        || lo.contains("hit")
        || lo.contains("gun")
        || lo.contains("weapon");
    let is_ability = lo.contains("cast")
        || lo.contains("ability")
        || lo.contains("ult")
        || lo.contains("skill")
        || lo.contains("channel")
        || lo.contains("throw")
        || lo.contains("summon")
        || lo.contains("magic")
        || lo.contains("spell")
        || lo.contains("death")
        || lo.contains("die")
        || lo.contains("stun")
        || lo.contains("sleep")
        || lo.contains("knock");
    match cat {
        AnimCategoryFilter::All => true,
        AnimCategoryFilter::Custom => is_custom,
        AnimCategoryFilter::IdleUi => is_idle_ui,
        AnimCategoryFilter::Move => is_move,
        AnimCategoryFilter::Combat => is_combat,
        AnimCategoryFilter::Ability => is_ability,
        AnimCategoryFilter::Other => !is_custom && !is_idle_ui && !is_move && !is_combat && !is_ability,
    }
}

fn draw_bottom_tab_switcher(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    anim_count: usize,
    i18n: &I18n,
) {
    let tl_lbl = i18n.t("ed_timeline");
    let an_lbl = format!("{} ({})", i18n.t("ed_bottom_anims"), anim_count);
    let tl_btn = if ed.bottom_tab == EditorBottomTab::Timeline {
        theme::primary_button(&tl_lbl)
    } else {
        egui::Button::new(tl_lbl)
    };
    if ui.add(tl_btn).clicked() {
        ed.bottom_tab = EditorBottomTab::Timeline;
        ed.preview_anim = None;
    }
    let an_btn = if ed.bottom_tab == EditorBottomTab::Animations {
        theme::accent_button(&an_lbl)
    } else {
        egui::Button::new(an_lbl)
    };
    if ui.add(an_btn).clicked() {
        ed.bottom_tab = EditorBottomTab::Animations;
        ed.playing = false;
    }
}

pub fn draw_editor_bottom_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    particles: &[ParticleEmitter],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    match ed.bottom_tab {
        EditorBottomTab::Timeline => draw_editor_timeline(ui, ed, vp_anims.len(), particles, i18n, fps),
        EditorBottomTab::Animations => draw_editor_anim_browser(ui, ed, vp_anims, i18n, fps),
    }
}

fn draw_editor_anim_browser(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    theme::card_frame().show(ui, |ui| {
        // Top header bar: Bottom tabs + search + category chips.
        ui.horizontal_wrapped(|ui| {
            draw_bottom_tab_switcher(ui, ed, vp_anims.len(), i18n);
            ui.separator();

            ui.add(
                egui::TextEdit::singleline(&mut ed.anim_browser_search)
                    .hint_text(i18n.t("ed_anim_search"))
                    .desired_width(190.0),
            );
            if !ed.anim_browser_search.is_empty() && ui.small_button("x").clicked() {
                ed.anim_browser_search.clear();
            }
            ui.separator();

            for (cat, key) in [
                (AnimCategoryFilter::All, "ed_anim_cat_all"),
                (AnimCategoryFilter::Custom, "ed_anim_cat_custom"),
                (AnimCategoryFilter::IdleUi, "ed_anim_cat_idle"),
                (AnimCategoryFilter::Move, "ed_anim_cat_move"),
                (AnimCategoryFilter::Combat, "ed_anim_cat_combat"),
                (AnimCategoryFilter::Ability, "ed_anim_cat_ability"),
                (AnimCategoryFilter::Other, "ed_anim_cat_other"),
            ] {
                let active = ed.anim_browser_cat == cat;
                let lbl = i18n.t(key);
                let btn = if active {
                    theme::primary_button(&lbl)
                } else {
                    egui::Button::new(lbl)
                };
                if ui.add(btn).clicked() {
                    ed.anim_browser_cat = cat;
                }
            }
        });

        ui.add_space(4.0);

        if vp_anims.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(i18n.t("ed_anim_empty"))
                        .color(theme::TEXT_MUTED()),
                );
            });
            return;
        }

        let needle = ed.anim_browser_search.trim().to_lowercase();
        let filtered: Vec<&(String, f32)> = vp_anims
            .iter()
            .filter(|(name, _)| {
                matches_anim_category(name, ed.anim_browser_cat)
                    && (needle.is_empty() || name.to_lowercase().contains(&needle))
            })
            .collect();

        let body_h = 186.0_f32;
        let total_w = ui.available_width().max(480.0);
        let preview_w = (total_w * 0.28).clamp(240.0, 340.0);
        let list_w = (total_w - preview_w - 12.0).max(220.0);

        ui.horizontal_top(|ui| {
            // LEFT: Non-dropdown scrollable animation grid (click = live 3D preview, double-click = add clip).
            ui.allocate_ui(Vec2::new(list_w, body_h), |ui| {
                egui::Frame::none()
                    .fill(theme::BG_DARK())
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("ed_anim_browser_scroll")
                            .max_height(body_h - 12.0)
                            .show(ui, |ui| {
                                let cols = if list_w >= 680.0 {
                                    3
                                } else if list_w >= 420.0 {
                                    2
                                } else {
                                    1
                                };
                                let tile_w = ((list_w - 28.0) / cols as f32 - 6.0).max(140.0);
                                let mut clicked_anim: Option<(String, f32, bool)> = None;

                                egui::Grid::new("ed_anim_browser_grid")
                                    .num_columns(cols)
                                    .spacing(Vec2::new(6.0, 5.0))
                                    .show(ui, |ui| {
                                        for (idx, (name, dur)) in filtered.iter().enumerate() {
                                            let short = name.rsplit('/').next().unwrap_or(name);
                                            let frames = ((*dur * fps as f32).round() as i32).max(1);
                                            let is_previewing = ed
                                                .preview_anim
                                                .as_ref()
                                                .map(|p| p.anim == *name)
                                                .unwrap_or(false);
                                            let is_picked = ed.clip_picker_anim.as_deref() == Some(name.as_str());
                                            let is_custom = name.starts_with("custom/");
                                            let fill = if is_previewing {
                                                theme::ACCENT_BLUE()
                                            } else if is_picked {
                                                Color32::from_rgb(47, 89, 158)
                                            } else if is_custom {
                                                Color32::from_rgb(44, 52, 42)
                                            } else {
                                                theme::BG_WIDGET()
                                            };
                                            let stroke = if is_previewing {
                                                Stroke::new(1.5_f32, Color32::WHITE.linear_multiply(0.85))
                                            } else if is_custom {
                                                Stroke::new(1.0_f32, theme::ACCENT_AMBER().linear_multiply(0.7))
                                            } else {
                                                Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
                                            };
                                            let tile_lbl = format!(
                                                "{}{}{}  ·  {:.1}s ({}f)",
                                                if is_previewing { "> " } else { "" },
                                                if is_custom { "* " } else { "" },
                                                short,
                                                dur,
                                                frames
                                            );
                                            let btn = egui::Button::new(
                                                egui::RichText::new(tile_lbl)
                                                    .small()
                                                    .color(if is_previewing {
                                                        Color32::WHITE
                                                    } else {
                                                        theme::TEXT_PRIMARY()
                                                    }),
                                            )
                                            .fill(fill)
                                            .stroke(stroke)
                                            .truncate()
                                            .min_size(Vec2::new(tile_w, 24.0));
                                            let resp = ui.add_sized(Vec2::new(tile_w, 24.0), btn);
                                            if resp.double_clicked() {
                                                clicked_anim = Some((name.clone(), *dur, true));
                                            } else if resp.clicked() {
                                                clicked_anim = Some((name.clone(), *dur, false));
                                            }
                                            resp.on_hover_text(format!("{} ({:.2}s · {}f)", name, dur, frames));

                                            if (idx + 1) % cols == 0 {
                                                ui.end_row();
                                            }
                                        }
                                    });

                                if let Some((name, dur, add_now)) = clicked_anim {
                                    ed.clip_picker_anim = Some(name.clone());
                                    ed.playing = false;
                                    ed.preview_anim = Some(AnimPreview {
                                        anim: name.clone(),
                                        duration: dur.max(0.05),
                                        time: 0.0,
                                        playing: true,
                                    });
                                    if add_now {
                                        ed.add_clip(name, dur, fps);
                                    }
                                }
                            });
                    });
            });

            // RIGHT: Live 3D Preview Inspector & Add to Timeline controls.
            ui.allocate_ui(Vec2::new(preview_w, body_h), |ui| {
                egui::Frame::none()
                    .fill(theme::BG_WIDGET())
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.set_min_height(body_h - 16.0);
                        ui.strong(
                            egui::RichText::new(i18n.t("ed_anim_preview_heading"))
                                .color(theme::ACCENT_AMBER()),
                        );
                        ui.separator();

                        if let Some(ref mut prev) = ed.preview_anim {
                            let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim).to_string();
                            let dur = prev.duration.max(0.05);
                            let total_f = ((dur * fps as f32).round() as i32).max(1);
                            let cur_f = ((prev.time * fps as f32).round() as i32).clamp(0, total_f);

                            ui.label(
                                egui::RichText::new(&short)
                                    .strong()
                                    .color(theme::ACCENT_BLUE()),
                            );
                            ui.monospace(format!(
                                "{:.2}s / {:.2}s  ({}/{}f)",
                                prev.time, dur, cur_f, total_f
                            ));

                            // Scrub slider to inspect any frame of the previewed animation live in 3D.
                            let sl = ui.add(
                                egui::Slider::new(&mut prev.time, 0.0..=dur)
                                    .show_value(false),
                            );
                            if sl.dragged() {
                                prev.playing = false;
                            }

                            ui.add_space(4.0);
                            let mut add_requested = false;
                            let mut close_preview = false;
                            ui.horizontal_wrapped(|ui| {
                                let play_lbl = if prev.playing {
                                    i18n.t("vp_pause")
                                } else {
                                    i18n.t("vp_play")
                                };
                                if ui.button(play_lbl).clicked() {
                                    prev.playing = !prev.playing;
                                }
                                if ui.add(theme::accent_button(&i18n.t("ed_btn_add_clip"))).clicked() {
                                    add_requested = true;
                                }
                                if ui.button(i18n.t("ed_anim_stop_preview")).clicked() {
                                    close_preview = true;
                                }
                            });

                            let anim_name = prev.anim.clone();
                            let anim_dur = prev.duration;
                            if add_requested {
                                ed.add_clip(anim_name, anim_dur, fps);
                            }
                            if close_preview {
                                ed.preview_anim = None;
                                ed.bottom_tab = EditorBottomTab::Timeline;
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(i18n.t("ed_anim_preview_hint"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                        }
                    });
            });
        });
    });

    EditorAction::None
}

pub fn draw_editor_timeline(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    anim_count: usize,
    particles: &[ParticleEmitter],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    let mut action = EditorAction::None;
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            draw_bottom_tab_switcher(ui, ed, anim_count, i18n);
            ui.separator();

            if ui.button("|<").clicked() {
                ed.current_frame = 1.0;
                ed.playing = false;
                ed.preview_anim = None;
            }
            let ctx = ui.ctx().clone();
            let (play_icon, play_lbl) = if ed.playing {
                (Icon::Pause, i18n.t("vp_pause"))
            } else {
                (Icon::PlayArrow, i18n.t("vp_play"))
            };
            if ui.add(icons::primary_button(&ctx, play_icon, &play_lbl)).clicked() {
                ed.playing = !ed.playing;
                if ed.playing {
                    ed.preview_anim = None;
                }
            }
            if ui.button("Stop").clicked() {
                ed.playing = false;
                ed.current_frame = 1.0;
            }

            let f_int = ed.current_frame.round() as i32;
            let secs = (ed.current_frame - 1.0).max(0.0) / fps.max(1) as f32;
            ui.monospace(format!(
                "{} {:04} / {:04}  ({:.2}s @ {}fps)",
                i18n.t("ed_frame"),
                f_int,
                ed.total_frames,
                secs,
                fps
            ));

            ui.separator();
            ui.label(i18n.t("ed_total_frames"));
            ui.add(egui::DragValue::new(&mut ed.total_frames).range(30..=5000).speed(2.0));

            // Timeline Settings (resolution / aspect) + project save/load.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(icons::button(&ctx, Icon::FolderOpen, &i18n.t("ed_load_project"))).clicked() {
                    action = EditorAction::LoadProject;
                }
                if ui.add(icons::accent_button(&ctx, Icon::Save, &i18n.t("ed_save_project"))).clicked() {
                    action = EditorAction::SaveProject;
                }
                ui.separator();
                let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
                let settings_lbl = format!("{}  ({}×{} · {:.2}:1)", i18n.t("ed_timeline_settings"), ed.res_w, ed.res_h, aspect);
                if ui.add(icons::toggle_button(&ctx, ed.show_timeline_settings, Icon::Tune, &settings_lbl)).clicked() {
                    ed.show_timeline_settings = !ed.show_timeline_settings;
                }
            });
        });

        // Keyboard shortcuts for clip editing (only when no text field is focused).
        if !ui.ctx().wants_keyboard_input() {
            let split_pressed = ui.input(|i| {
                (!i.modifiers.ctrl && !i.modifiers.alt && i.key_pressed(egui::Key::S))
                    || (i.modifiers.command && i.key_pressed(egui::Key::B))
            });
            if split_pressed {
                ed.split_clip_at_playhead();
            }
            let del_pressed = ui.input(|i| {
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)
            });
            if del_pressed {
                if let Some(sel) = ed.selected_clip_idx {
                    ed.delete_clip(sel);
                }
            }
        }

        // --- Quick Channel Strip + Clip Editing Toolbar (zero reload on channel switch) ---
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("ed_channel")).small().strong().color(theme::TEXT_MUTED()));
            for i in 0..ed.channels.len() {
                let active = i == ed.active_channel;
                let color = EditorState::channel_color(i);
                let label = ed.channels[i].name.clone();
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .small()
                        .color(if active { Color32::WHITE } else { color }),
                )
                .fill(if active { color } else { theme::BG_WIDGET() })
                .stroke(Stroke::new(1.0_f32, color));
                if ui.add(btn).clicked() && !active {
                    action = EditorAction::SwitchChannel(i);
                }
            }
            let ctx = ui.ctx().clone();
            if ui.add(icons::icon_button(&ctx, Icon::Add, 13.0, theme::TEXT_PRIMARY())).on_hover_text(i18n.t("ed_channel_add")).clicked() {
                action = EditorAction::AddChannel;
            }
            ui.separator();
            let f_int = ed.current_frame.round() as i32;
            let can_split = ed.splittable_clip_at(f_int).is_some();
            if ui
                .add_enabled(can_split, icons::small_button(&ctx, Icon::ContentCut, &i18n.t("ed_split_clip")))
                .clicked()
            {
                ed.split_clip_at_playhead();
            }

            if let Some(sel_idx) = ed.selected_clip_idx {
                if sel_idx < ed.clips.len() {
                    let short = ed.clips[sel_idx]
                        .anim
                        .rsplit('/')
                        .next()
                        .unwrap_or(&ed.clips[sel_idx].anim)
                        .to_string();
                    ui.separator();
                    ui.label(
                        egui::RichText::new(short)
                            .strong()
                            .small()
                            .color(theme::ACCENT_BLUE()),
                    );

                    // Move clip left/right quickly (1 frame with Shift, 5 frames normally).
                    let step = if ui.input(|i| i.modifiers.shift) { 1 } else { 5 };
                    if ui.small_button("<").on_hover_text(i18n.t("ed_clip_nudge_left")).clicked() {
                        let c = &mut ed.clips[sel_idx];
                        let len = (c.end_frame - c.start_frame).max(1);
                        c.start_frame = (c.start_frame - step).max(1);
                        c.end_frame = c.start_frame + len;
                    }
                    if ui.small_button(">").on_hover_text(i18n.t("ed_clip_nudge_right")).clicked() {
                        let c = &mut ed.clips[sel_idx];
                        let len = (c.end_frame - c.start_frame).max(1);
                        c.start_frame = (c.start_frame + step).min(4999);
                        c.end_frame = c.start_frame + len;
                        ed.total_frames = ed.total_frames.max(c.end_frame + 10);
                    }

                    // Trim Start (In): shifts source_offset_frames so cutting the start removes those frames.
                    let old_start = ed.clips[sel_idx].start_frame;
                    let max_in = (ed.clips[sel_idx].end_frame - 1).max(1);
                    let mut in_f = old_start;
                    if ui
                        .add(egui::DragValue::new(&mut in_f).prefix("In ").range(1..=max_in))
                        .changed()
                    {
                        let delta = in_f - old_start;
                        let c = &mut ed.clips[sel_idx];
                        c.start_frame = in_f;
                        c.source_offset_frames = (c.source_offset_frames + delta as f32).max(0.0);
                    }

                    let min_out = ed.clips[sel_idx].start_frame + 1;
                    let mut out_f = ed.clips[sel_idx].end_frame;
                    if ui
                        .add(egui::DragValue::new(&mut out_f).prefix("Out ").range(min_out..=5000))
                        .changed()
                    {
                        ed.clips[sel_idx].end_frame = out_f;
                        ed.total_frames = ed.total_frames.max(out_f + 10);
                    }

                    ui.add(
                        egui::DragValue::new(&mut ed.clips[sel_idx].source_offset_frames)
                            .prefix("Off ")
                            .range(0.0..=5000.0)
                            .speed(0.5)
                            .max_decimals(0),
                    );

                    if ui.button(i18n.t("ed_duplicate_clip")).clicked() {
                        ed.duplicate_clip(sel_idx);
                    }
                    if ui.button(i18n.t("ed_remove_clip")).clicked() {
                        ed.delete_clip(sel_idx);
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(i18n.t("ed_timeline_clip_hint"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });
        });

        // --- Timeline Settings popover: output resolution & aspect ---
        if ed.show_timeline_settings {
            ui.add_space(4.0);
            egui::Frame::none()
                .fill(theme::BG_WIDGET())
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                .rounding(Rounding::same(6.0))
                .inner_margin(egui::Margin::same(8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new(i18n.t("ed_ts_heading")).color(theme::ACCENT_AMBER()));
                        ui.label(egui::RichText::new(i18n.t("ed_ts_hint")).small().color(theme::TEXT_MUTED()));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(i18n.t("ed_ts_preset"));
                        // (label, w, h). Presets keep the long edge at common sizes.
                        for (lbl, w, h) in [
                            ("16:9", 1920u32, 1080u32),
                            ("9:16", 1080, 1920),
                            ("1:1", 1080, 1080),
                            ("4:3", 1440, 1080),
                            ("21:9", 2560, 1080),
                        ] {
                            let active = ed.res_w == w && ed.res_h == h;
                            let btn = if active {
                                theme::primary_button(lbl)
                            } else {
                                egui::Button::new(lbl)
                            };
                            if ui.add(btn).clicked() {
                                ed.res_w = w;
                                ed.res_h = h;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_ts_width"));
                        ui.add(egui::DragValue::new(&mut ed.res_w).range(16..=7680).speed(2.0));
                        ui.label(i18n.t("ed_ts_height"));
                        ui.add(egui::DragValue::new(&mut ed.res_h).range(16..=4320).speed(2.0));
                        let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
                        ui.label(egui::RichText::new(format!("{:.3}:1", aspect)).color(theme::TEXT_MUTED()));
                    });
                });
        }

        ui.add_space(4.0);

        // Per-channel animation-clip rows (one row per model so each character's
        // own clips and bone edits are visible at once) + shared Camera and
        // Particle tracks below. Only the ACTIVE channel's row is editable
        // (drag/trim/split); inactive rows are read-only and clicking one
        // switches to that channel.
        let n_ch = ed.channels.len().max(1);
        let ruler_h = 20.0_f32;
        // Rows shrink a little as more models are added so the timeline stays
        // within a sensible height instead of growing without bound.
        let track_h = if n_ch <= 3 {
            29.0_f32
        } else {
            (29.0_f32 - (n_ch - 3) as f32 * 2.0).max(18.0)
        };
        let gap = 5.0_f32;
        // Height grows with the channel count (channel rows + camera + particles).
        let desired_h = ruler_h + 4.0 + (n_ch as f32 + 2.0) * (track_h + gap) + 2.0;
        let avail_w = ui.available_width().max(320.0);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(avail_w, desired_h), Sense::click_and_drag());

        let label_w = 134.0_f32;
        let track_rect = Rect::from_min_max(
            Pos2::new(rect.left() + label_w, rect.top()),
            rect.right_bottom(),
        );
        let row_top = rect.top() + ruler_h + 4.0;
        // Y of channel `ci`'s clip row.
        let channel_row_y = |ci: usize| -> f32 { row_top + ci as f32 * (track_h + gap) };
        // The active channel's editable clip row (hit-testing/drag anchor).
        let track1_y = channel_row_y(ed.active_channel.min(n_ch - 1));
        // Shared tracks sit below all channel rows.
        let camera_y = row_top + n_ch as f32 * (track_h + gap);
        let particle_y = camera_y + track_h + gap;

        let total_f = ed.total_frames.max(30) as f32;
        let px_per_frame = (track_rect.width() / (total_f - 1.0)).max(0.05);
        let frame_to_x = |frame: f32| -> f32 {
            let t = ((frame - 1.0) / (total_f - 1.0)).clamp(0.0, 1.0);
            track_rect.left() + t * track_rect.width()
        };
        let x_to_frame = |x: f32| -> f32 {
            let t = ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
            1.0 + t * (total_f - 1.0)
        };

        // Precompute clip rectangles on Track 1 for hit-testing, dragging, and context menu.
        let handle_w = 7.0_f32;
        let build_clip_rects = |clips: &[TimelineClip]| -> Vec<(usize, Rect)> {
            clips
                .iter()
                .enumerate()
                .map(|(idx, clip)| {
                    let x0 = frame_to_x(clip.start_frame as f32);
                    let x1 = frame_to_x(clip.end_frame as f32).max(x0 + 8.0);
                    let r = Rect::from_min_max(
                        Pos2::new(x0, track1_y + 2.0),
                        Pos2::new(x1, track1_y + track_h - 2.0),
                    );
                    (idx, r)
                })
                .collect()
        };
        let clip_rects = build_clip_rects(&ed.clips);

        // Snap a candidate frame to frame 1, playhead, or neighboring clip boundaries (unless Alt is held).
        let alt_held = ui.input(|i| i.modifiers.alt);
        let snap_thresh_f = (6.0 / px_per_frame).round().max(1.0) as i32;
        let snap_frame = |cand: i32, skip_idx: usize, clips: &[TimelineClip], playhead: i32| -> i32 {
            if alt_held {
                return cand;
            }
            let mut best = cand;
            let mut best_dist = snap_thresh_f + 1;
            let mut try_target = |t: i32| {
                let d = (cand - t).abs();
                if d < best_dist {
                    best_dist = d;
                    best = t;
                }
            };
            try_target(1);
            try_target(playhead);
            for (i, c) in clips.iter().enumerate() {
                if i == skip_idx {
                    continue;
                }
                try_target(c.start_frame);
                try_target(c.end_frame);
            }
            best
        };

        // Begin drag: detect clip left-trim, right-trim, move-body, or playhead scrub.
        if response.drag_started_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
            let press = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            if let Some(pos) = press {
                let mut hit = TimelineDrag::None;
                for &(idx, c_rect) in clip_rects.iter().rev() {
                    if c_rect.contains(pos) {
                        ed.selected_clip_idx = Some(idx);
                        let c = &ed.clips[idx];
                        if c_rect.width() >= 18.0 && pos.x <= c_rect.left() + handle_w {
                            hit = TimelineDrag::TrimLeft {
                                idx,
                                orig_start: c.start_frame,
                                orig_offset: c.source_offset_frames,
                                press_x: pos.x,
                            };
                        } else if c_rect.width() >= 18.0 && pos.x >= c_rect.right() - handle_w {
                            hit = TimelineDrag::TrimRight {
                                idx,
                                orig_end: c.end_frame,
                                press_x: pos.x,
                            };
                        } else {
                            hit = TimelineDrag::MoveClip {
                                idx,
                                orig_start: c.start_frame,
                                orig_end: c.end_frame,
                                press_x: pos.x,
                            };
                        }
                        break;
                    }
                }
                if hit == TimelineDrag::None && pos.x >= track_rect.left() {
                    hit = TimelineDrag::Scrub;
                    ed.current_frame = x_to_frame(pos.x).round();
                    ed.playing = false;
                }
                ed.timeline_drag = hit;
            }
        }

        // Update active drag.
        if response.dragged_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
            if let Some(pos) = response.interact_pointer_pos() {
                let playhead = ed.current_frame.round() as i32;
                match ed.timeline_drag {
                    TimelineDrag::Scrub | TimelineDrag::None => {
                        if pos.x >= track_rect.left() {
                            ed.current_frame = x_to_frame(pos.x).round();
                            ed.playing = false;
                        }
                    }
                    TimelineDrag::MoveClip {
                        idx,
                        orig_start,
                        orig_end,
                        press_x,
                    } => {
                        if idx < ed.clips.len() {
                            let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                            let len = (orig_end - orig_start).max(1);
                            let raw_start = (orig_start + delta).max(1);
                            let s_left = snap_frame(raw_start, idx, &ed.clips, playhead);
                            let s_right = snap_frame(raw_start + len, idx, &ed.clips, playhead) - len;
                            let snapped_start = if (s_left - raw_start).abs() <= (s_right - raw_start).abs() {
                                s_left
                            } else {
                                s_right
                            }
                            .max(1);
                            ed.clips[idx].start_frame = snapped_start;
                            ed.clips[idx].end_frame = snapped_start + len;
                            ed.total_frames = ed.total_frames.max(ed.clips[idx].end_frame + 10);
                        }
                    }
                    TimelineDrag::TrimLeft {
                        idx,
                        orig_start,
                        orig_offset,
                        press_x,
                    } => {
                        if idx < ed.clips.len() {
                            let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                            let max_start = (ed.clips[idx].end_frame - 1).max(1);
                            let raw_start = (orig_start + delta).clamp(1, max_start);
                            let snapped = snap_frame(raw_start, idx, &ed.clips, playhead)
                                .clamp(1, max_start);
                            let applied_delta = snapped - orig_start;
                            ed.clips[idx].start_frame = snapped;
                            ed.clips[idx].source_offset_frames =
                                (orig_offset + applied_delta as f32).max(0.0);
                        }
                    }
                    TimelineDrag::TrimRight {
                        idx,
                        orig_end,
                        press_x,
                    } => {
                        if idx < ed.clips.len() {
                            let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                            let min_end = ed.clips[idx].start_frame + 1;
                            let raw_end = (orig_end + delta).clamp(min_end, 5000);
                            let snapped = snap_frame(raw_end, idx, &ed.clips, playhead)
                                .clamp(min_end, 5000);
                            ed.clips[idx].end_frame = snapped;
                            ed.total_frames = ed.total_frames.max(snapped + 10);
                        }
                    }
                }
            }
        }

        if response.drag_stopped()
            || !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary))
        {
            ed.timeline_drag = TimelineDrag::None;
        }

        // Single click: select clip if hit AND place playhead so user can press S / Split right there.
        if response.clicked_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
            if let Some(pos) = response.interact_pointer_pos() {
                // Clicking an INACTIVE channel's row switches to that channel so
                // its clips become editable (multi-model workflow).
                let mut switched = false;
                if n_ch > 1 && pos.x >= rect.left() {
                    for ci in 0..n_ch {
                        if ci == ed.active_channel {
                            continue;
                        }
                        let ry = channel_row_y(ci);
                        if pos.y >= ry && pos.y <= ry + track_h {
                            action = EditorAction::SwitchChannel(ci);
                            switched = true;
                            break;
                        }
                    }
                }
                if !switched {
                    for &(idx, c_rect) in clip_rects.iter().rev() {
                        if c_rect.contains(pos) {
                            ed.selected_clip_idx = Some(idx);
                            break;
                        }
                    }
                    if pos.x >= track_rect.left() {
                        ed.current_frame = x_to_frame(pos.x).round();
                        ed.playing = false;
                    }
                }
            }
        }

        // Right-click on a clip selects it & positions playhead for quick context actions.
        if response.secondary_clicked() && track_rect.width() > 10.0 {
            if let Some(pos) = response.interact_pointer_pos() {
                for &(idx, c_rect) in clip_rects.iter().rev() {
                    if c_rect.contains(pos) {
                        ed.selected_clip_idx = Some(idx);
                        ed.current_frame = x_to_frame(pos.x).round();
                        ed.playing = false;
                        break;
                    }
                }
            }
        }
        response.context_menu(|ui| {
            let f_int = ed.current_frame.round() as i32;
            let can_split = ed.splittable_clip_at(f_int).is_some();
            if ui
                .add_enabled(can_split, egui::Button::new(i18n.t("ed_split_clip")))
                .clicked()
            {
                ed.split_clip_at_playhead();
                ui.close_menu();
            }
            if let Some(sel_idx) = ed.selected_clip_idx {
                if sel_idx < ed.clips.len() {
                    if ui
                        .button(i18n.t("ed_duplicate_clip"))
                        .clicked()
                    {
                        ed.duplicate_clip(sel_idx);
                        ui.close_menu();
                    }
                    if ui
                        .button(i18n.t("ed_remove_clip"))
                        .clicked()
                    {
                        ed.delete_clip(sel_idx);
                        ui.close_menu();
                    }
                }
            }
        });

        // Recompute clip rects after any drag update so visual feedback is zero-latency.
        let clip_rects = build_clip_rects(&ed.clips);

        // Hover cursor feedback for clip body (Grab) and left/right trim edges (ResizeHorizontal).
        let mut hovered_clip: Option<usize> = None;
        match ed.timeline_drag {
            TimelineDrag::TrimLeft { .. } | TimelineDrag::TrimRight { .. } => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            TimelineDrag::MoveClip { .. } => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            _ => {
                if let Some(hp) = response.hover_pos() {
                    for &(idx, c_rect) in clip_rects.iter().rev() {
                        if c_rect.contains(hp) {
                            hovered_clip = Some(idx);
                            if c_rect.width() >= 18.0
                                && (hp.x <= c_rect.left() + handle_w
                                    || hp.x >= c_rect.right() - handle_w)
                            {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            } else {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                            }
                            break;
                        }
                    }
                }
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, Rounding::same(6.0), theme::BG_DARK());
        painter.rect_filled(
            Rect::from_min_max(rect.left_top(), Pos2::new(track_rect.left(), rect.bottom())),
            Rounding::same(4.0),
            theme::BG_PANEL(),
        );

        let step = if ed.total_frames > 600 { 60 } else { 30 };
        let mut tick = 0;
        while tick <= ed.total_frames {
            let f = tick.max(1) as f32;
            let x = frame_to_x(f);
            painter.line_segment(
                [Pos2::new(x, rect.top() + 3.0), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0_f32, Color32::from_rgb(38, 43, 56)),
            );
            painter.text(
                Pos2::new(x + 3.0, rect.top() + 3.0),
                egui::Align2::LEFT_TOP,
                format!("{}", tick),
                egui::FontId::monospace(10.0),
                theme::TEXT_MUTED(),
            );
            tick += step;
        }

        // ── Per-channel clip rows: label + row background for every model ──
        for ci in 0..n_ch {
            let y = channel_row_y(ci);
            let color = EditorState::channel_color(ci);
            let is_active = ci == ed.active_channel;
            // Row background (active row slightly brighter + accent-tinted).
            let row_bg = if is_active {
                Color32::from_rgb(30, 35, 46)
            } else {
                Color32::from_rgb(22, 25, 33)
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + track_h)),
                Rounding::same(4.0),
                row_bg,
            );
            if is_active {
                painter.rect_stroke(
                    Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + track_h)),
                    Rounding::same(4.0),
                    Stroke::new(1.0_f32, color.linear_multiply(0.7)),
                );
            }
            // Left label area: colour chip + model name.
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(rect.left() + 6.0, y + track_h * 0.5 - 5.0),
                    Pos2::new(rect.left() + 14.0, y + track_h * 0.5 + 5.0),
                ),
                Rounding::same(2.0),
                color,
            );
            let name = ed.channel_name(ci);
            let name_col = if is_active { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
            painter.text(
                Pos2::new(rect.left() + 20.0, y + track_h * 0.5),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(11.0),
                name_col,
            );

            // Clips for this channel. The active channel draws its editable clip
            // rects (with selection/hover); inactive channels draw read-only.
            if is_active {
                for &(idx, c_rect) in &clip_rects {
                    let clip = &ed.clips[idx];
                    let is_sel = ed.selected_clip_idx == Some(idx);
                    let is_hov = hovered_clip == Some(idx);
                    let fill = if is_sel {
                        theme::ACCENT_BLUE()
                    } else if is_hov {
                        color.linear_multiply(0.95)
                    } else {
                        color.linear_multiply(0.8)
                    };
                    painter.rect_filled(c_rect, Rounding::same(4.0), fill);
                    let border_col = if is_sel {
                        Color32::WHITE.linear_multiply(0.85)
                    } else {
                        Color32::WHITE.linear_multiply(0.35)
                    };
                    painter.rect_stroke(c_rect, Rounding::same(4.0), Stroke::new(1.0_f32, border_col));

                    // Trim handle grips on selected or hovered clips.
                    if (is_sel || is_hov) && c_rect.width() >= 18.0 {
                        let grip_col = Color32::WHITE.linear_multiply(0.75);
                        let gy0 = c_rect.top() + 4.0;
                        let gy1 = c_rect.bottom() - 4.0;
                        painter.line_segment(
                            [Pos2::new(c_rect.left() + 3.5, gy0), Pos2::new(c_rect.left() + 3.5, gy1)],
                            Stroke::new(2.0_f32, grip_col),
                        );
                        painter.line_segment(
                            [Pos2::new(c_rect.right() - 3.5, gy0), Pos2::new(c_rect.right() - 3.5, gy1)],
                            Stroke::new(2.0_f32, grip_col),
                        );
                    }

                    let short = clip.anim.rsplit('/').next().unwrap_or(&clip.anim);
                    let label = if clip.source_offset_frames >= 0.5 {
                        format!("{} (+{:.0}f)", short, clip.source_offset_frames)
                    } else {
                        short.to_string()
                    };
                    let clip_painter = ui.painter_at(c_rect.shrink2(Vec2::new(4.0, 0.0)));
                    clip_painter.text(
                        Pos2::new(c_rect.left() + 7.0, c_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                }
            } else {
                // Read-only clips for inactive channels.
                for clip in ed.channel_clips(ci) {
                    let x0 = frame_to_x(clip.start_frame as f32);
                    let x1 = frame_to_x(clip.end_frame as f32).max(x0 + 8.0);
                    let c_rect = Rect::from_min_max(
                        Pos2::new(x0, y + 2.0),
                        Pos2::new(x1, y + track_h - 2.0),
                    );
                    painter.rect_filled(c_rect, Rounding::same(4.0), color.linear_multiply(0.42));
                    painter.rect_stroke(
                        c_rect,
                        Rounding::same(4.0),
                        Stroke::new(1.0_f32, color.linear_multiply(0.6)),
                    );
                    let short = clip.anim.rsplit('/').next().unwrap_or(&clip.anim);
                    let clip_painter = ui.painter_at(c_rect.shrink2(Vec2::new(4.0, 0.0)));
                    clip_painter.text(
                        Pos2::new(c_rect.left() + 7.0, c_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        short,
                        egui::FontId::proportional(10.5),
                        Color32::WHITE.linear_multiply(0.85),
                    );
                }
            }

            // Bone keyframes for THIS channel, overlaid along the row's top edge.
            let key_y = y + 5.0;
            for f in ed.channel_bone_frames(ci) {
                let x = frame_to_x(f as f32);
                if is_active {
                    draw_diamond(&painter, x, key_y, color);
                } else {
                    painter.circle_filled(Pos2::new(x, key_y), 2.5, color.linear_multiply(0.75));
                }
            }
        }

        // ── Shared Camera + Particle tracks below the channel rows ──
        for (y, title) in [
            (camera_y, i18n.t("ed_track_camera")),
            (particle_y, i18n.t("ed_track_particles")),
        ] {
            painter.text(
                Pos2::new(rect.left() + 8.0, y + track_h * 0.5),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(11.5),
                theme::TEXT_PRIMARY(),
            );
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + track_h)),
                Rounding::same(4.0),
                Color32::from_rgb(24, 28, 37),
            );
        }

        // Camera Keyframe Diamonds (shared, green)
        for &f in ed.camera_keyframes.keys() {
            draw_diamond(&painter, frame_to_x(f as f32), camera_y + track_h * 0.5, theme::ACCENT_GREEN());
        }
        // Light keyframes share the camera track, drawn as amber dots slightly offset.
        for &f in ed.light_keyframes.keys() {
            painter.circle_filled(
                Pos2::new(frame_to_x(f as f32), camera_y + track_h * 0.5 + 8.0),
                3.0,
                theme::ACCENT_AMBER(),
            );
        }

        // Particle Emitters (shared)
        for pt in particles {
            if !pt.enabled {
                continue;
            }
            let x0 = frame_to_x(pt.start_frame as f32);
            let x1 = frame_to_x(pt.end_frame as f32).max(x0 + 8.0);
            let p_rect = Rect::from_min_max(Pos2::new(x0, particle_y + 4.0), Pos2::new(x1, particle_y + track_h - 4.0));
            let col = if pt.vpk_path.is_some() {
                Color32::from_rgb(138, 72, 194)
            } else {
                Color32::from_rgb(56, 148, 128)
            };
            painter.rect_filled(p_rect, Rounding::same(4.0), col);
            painter.rect_stroke(p_rect, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::WHITE.linear_multiply(0.3)));
            painter.text(
                Pos2::new(p_rect.left() + 6.0, p_rect.center().y),
                egui::Align2::LEFT_CENTER,
                &pt.name,
                egui::FontId::proportional(10.5),
                Color32::WHITE,
            );
        }

        let px = frame_to_x(ed.current_frame);
        painter.line_segment(
            [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
            Stroke::new(2.0_f32, Color32::from_rgb(245, 95, 75)),
        );
        painter.circle_filled(Pos2::new(px, rect.top() + 5.0), 4.5, Color32::from_rgb(245, 95, 75));
    });

    action
}

fn draw_diamond(painter: &egui::Painter, x: f32, cy: f32, color: Color32) {
    let r = 5.5_f32;
    let pts = vec![
        Pos2::new(x, cy - r),
        Pos2::new(x + r, cy),
        Pos2::new(x, cy + r),
        Pos2::new(x - r, cy),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        color,
        Stroke::new(1.0_f32, Color32::WHITE),
    ));
}

#[cfg(test)]
mod channel_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn lobby_preset_lands_on_ingame_spot_at_each_scale() {
        // At env scale 0.77 the preset must reproduce the in-game world spot the
        // user gave; at scale 1.0 it must be the native 1:1 coordinate.
        let native = EditorState::LOBBY_NATIVE;

        // scale 0.77, pos 0 -> (48, 94.2, -313.5)
        let s = 0.77_f32;
        let p077 = [native[0] * s, native[1] * s, native[2] * s];
        assert!((p077[0] - 48.0).abs() < 0.05, "x@0.77 = {}", p077[0]);
        assert!((p077[1] - 94.2).abs() < 0.05, "y@0.77 = {}", p077[1]);
        assert!((p077[2] - (-313.5)).abs() < 0.05, "z@0.77 = {}", p077[2]);

        // scale 1.0 -> native coordinate itself (1:1).
        let p1 = [native[0], native[1], native[2]];
        assert!((p1[0] - 62.337_666).abs() < 0.01);
        assert!((p1[2] - (-407.142_86)).abs() < 0.01);

        // env_pos offset is additive.
        let pos = [10.0_f32, -2.0, 5.0];
        let got = [
            native[0] * s + pos[0],
            native[1] * s + pos[1],
            native[2] * s + pos[2],
        ];
        assert!((got[0] - (48.0 + 10.0)).abs() < 0.05);
        assert!((got[2] - (-313.5 + 5.0)).abs() < 0.05);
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
}
