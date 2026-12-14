//! Real-time OpenGL 3.3 3D viewport engine for SourceOpenFilm.
//!
//! Submodules:
//! - [`hideout_env`]: `dl_hideout` Lobby framing, lightmaps, skybox cubemaps, fog & VMAT recipes
//! - [`particles`]: `.vpcf` multi-layer VFX assets & 3D billboard particle simulation
//! - [`facial_rig`]: 13-pin anatomical facial solver, `FacialPose`, and `.sofanim` types
//! - [`skeletal_anim`]: skeletal hierarchy evaluation & custom animation compilation
//! - [`gltf_loader`]: zero-copy glTF/GLB loader & static world material batching
//! - [`gpu_upload`]: OpenGL VAO/VBO/texture/cubemap builders & shader compiler
//! - [`shaders`]: GLSL 330 core vertex & fragment shaders
//! - [`paint_gpu`]: GPU UV-pick 3D texture painting & undo stack
//! - [`render_pass`]: main multi-pass 3D frame draw & offscreen capture

use eframe::glow::{self, HasContext};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use gltf::animation::util::ReadOutputs;
use gltf::Gltf;
use image::imageops::FilterType;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_SCENE_LIGHTS: usize = 64;
pub const MAX_SHADER_LIGHTS: usize = 64;


pub mod hideout_env;
mod color_grade;
mod shadows;
mod facial_rig;
mod fbo_uniforms;
mod albedo_fx;
mod game_fog;
mod game_bloom;
mod game_parallax;
mod game_reflections;
mod game_shadows;
mod game_sky;
mod game_lighting;
mod game_particles;
mod gltf_loader;
mod gpu_upload;
pub mod face_arkit;
pub(crate) mod face_keys;
mod face_pieces;
pub mod cloth_sim;
mod follow;
mod hero_blend;
mod donor_teeth;
mod face_marks;
pub(crate) use face_marks::FaceMarks;
pub mod ik;
mod npr_material;
mod paint_gpu;
mod particles;
mod render_pass;
mod shaders;
mod skeletal_anim;

pub use facial_rig::*;
pub use hideout_env::*;
pub use paint_gpu::{CaptureRequest, PaintRequest};
pub use cloth_sim::{ClothPreset, ClothSettings};
pub use particles::{scan_local_particles, LocalParticleAsset, ParticleEmitter};
pub use skeletal_anim::{eval_bone_delta, eval_bone_delta_eased, eval_facial_pose};

use gltf_loader::*;
use gpu_upload::*;
use paint_gpu::*;
use particles::*;
use shaders::*;
use skeletal_anim::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum RenderMode {
    Unlit,
    Shaded,
    Clay,
    RaytracedLook,
    Deadlock,
    /// Hand-drawn look: flat cel bands on a paper wash + screen-space ink contours
    /// (silhouettes and creases from depth, optional detail lines from color).
    Stylized,
}

impl RenderMode {
    /// Every mode, in the order the viewport shading menu lists them.
    pub const ALL: &'static [RenderMode] = &[
        RenderMode::Deadlock,
        RenderMode::Stylized,
        RenderMode::RaytracedLook,
        RenderMode::Shaded,
        RenderMode::Clay,
        RenderMode::Unlit,
    ];

    /// i18n key of the mode's display name.
    pub fn label_key(self) -> &'static str {
        match self {
            RenderMode::Unlit => "vp_mode_unlit",
            RenderMode::Shaded => "vp_mode_shaded",
            RenderMode::Clay => "vp_mode_clay",
            RenderMode::RaytracedLook => "vp_mode_rt",
            RenderMode::Deadlock => "vp_mode_deadlock",
            RenderMode::Stylized => "vp_mode_stylized",
        }
    }

    /// i18n key of the one-line description shown in the shading menu.
    pub fn desc_key(self) -> &'static str {
        match self {
            RenderMode::Unlit => "vp_mode_unlit_desc",
            RenderMode::Shaded => "vp_mode_shaded_desc",
            RenderMode::Clay => "vp_mode_clay_desc",
            RenderMode::RaytracedLook => "vp_mode_rt_desc",
            RenderMode::Deadlock => "vp_mode_deadlock_desc",
            RenderMode::Stylized => "vp_mode_stylized_desc",
        }
    }
}

/// User edits applied on top of a VFX emitter that ships inside a map or a
/// character GLB (`map_particles`). Keyed by [`SceneFxEntry::key`].
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SceneFxOverride {
    /// Temporarily hidden (eye toggle).
    pub hidden: bool,
    /// Deleted from the scene; listed under "Removed" so it can be restored.
    pub removed: bool,
    /// Overall size multiplier (sprites + travel volume).
    pub size: f32,
    /// Particle count multiplier.
    pub density: f32,
}

impl Default for SceneFxOverride {
    fn default() -> Self {
        Self { hidden: false, removed: false, size: 1.0, density: 1.0 }
    }
}

impl SceneFxOverride {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn apply(&self, em: &mut ParticleEmitter) {
        em.size *= self.size.clamp(0.05, 20.0);
        em.count = ((em.count as f32) * self.density.clamp(0.0, 8.0)).round().max(1.0) as u32;
        if self.hidden || self.removed {
            em.enabled = false;
        }
    }
}

/// Where a scene VFX comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneFxSource {
    /// The 3D map / environment background.
    Map,
    /// A model channel (character, prop) in the Editor; carries the channel id.
    Channel(u64),
    /// The single previewed model outside the Editor.
    Model,
}

/// One VFX emitter embedded in a loaded map or model, published by the renderer
/// every frame so the UI can list and edit it.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFxEntry {
    /// Stable key for [`ViewportSettings::scene_fx_overrides`].
    pub key: String,
    pub source: SceneFxSource,
    pub name: String,
    pub color: [f32; 3],
}

impl SceneFxEntry {
    pub fn make_key(source: &SceneFxSource, idx: usize, name: &str) -> String {
        match source {
            SceneFxSource::Map => format!("map::{idx}::{name}"),
            SceneFxSource::Channel(id) => format!("ch{id}::{idx}::{name}"),
            SceneFxSource::Model => format!("model::{idx}::{name}"),
        }
    }
}

/// Settings for `RenderMode::Stylized` (ink-drawing look).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct StylizedStyle {
    /// Contour line width in pixels (0.5..4.0).
    pub line_width: f32,
    /// Contour opacity (0.0..1.0).
    pub line_strength: f32,
    /// Interior detail lines traced from color/texture edges (0.0..1.0).
    pub detail_lines: f32,
    /// Ink color (RGB 0..1).
    pub ink_color: [f32; 3],
    /// Number of flat cel shading bands (2..5).
    pub cel_bands: f32,
    /// How much the shading is washed toward paper white (0.0..1.0).
    pub paper_wash: f32,
}

impl Default for StylizedStyle {
    fn default() -> Self {
        Self {
            line_width: 1.4,
            line_strength: 0.92,
            detail_lines: 0.35,
            ink_color: [0.07, 0.06, 0.09],
            cel_bands: 3.0,
            paper_wash: 0.25,
        }
    }
}

/// Global controls for the Deadlock look. The hero path is a port of the NPR branch of
/// Deadlock's own `pbr.vfx` (`F_USE_NPR_LIGHTING`): stepped wrapped direct diffuse,
/// "bounce" ambient sampled along a stepped direction, quantized GGX specular, rim
/// light lit by the incoming light, multi-bounce AO, then the filmic tonemapper of
/// `postprocessing/basepostprocess_deadlock.vpost`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DeadlockStyle {
    /// NPR transmissive / bounce tint that fills the shadowed side (`TextureNprTramsissiveColor1`).
    pub shadow_tint: [f32; 3],
    /// Softness of the diffuse light/shadow step (0.05..0.90); `1 - softness` = `g_flNPRDiffuseStepSharpness`.
    pub ramp_softness: f32,
    /// Rim light strength (0.0..2.0), scales `g_flNPRRimLightStrength`.
    pub rim_intensity: f32,
    /// Specular band sharpness (0.05..0.95), `g_flNPRSpecularStepSharpness`.
    pub spec_cutoff: f32,
    /// Optional dark silhouette contour (0.0..1.0).
    pub outline_strength: f32,
    /// Soft bloom for emissives and highlights (0.0..0.8).
    pub bloom_strength: f32,
    /// Direct light wrap (0.5..1.0), `g_flNPRDirectLightWrap`. Higher = terminator further around.
    pub light_wrap: f32,
    /// Blend of the stepped NPR diffuse towards physical N·L (0..1), `g_flNPRDiffusePbrBlend`.
    pub diffuse_pbr_blend: f32,
    /// Number of specular bands (1..6), `g_nNPRSpecularSteps`.
    pub spec_steps: f32,
    /// Dielectric specular reflectance (0..1), `g_flNPRSpecularReflectance`.
    pub spec_strength: f32,
    /// How much the specular takes the albedo hue (0..1), `g_flNPRSpecularTint`.
    pub spec_tint: f32,
    /// Ambient (bounce) light multiplier on characters and props (0..3).
    pub ambient_level: f32,
    /// Material ambient-occlusion texture strength (0..1).
    pub ao_strength: f32,
    /// Screen-space ambient occlusion on the whole frame.
    pub ssao_enabled: bool,
    /// SSAO sampling radius in metres (0.05..2.0).
    pub ssao_radius: f32,
    /// SSAO darkening strength (0..2).
    pub ssao_strength: f32,
    /// Exposure compensation in EV (-3..3).
    pub exposure_ev: f32,
    /// `true` = Deadlock filmic tonemapper, `false` = legacy AgX.
    pub filmic_tonemap: bool,
    /// Use each hero material's own `.vmat` NPR values (transmissive, albedo
    /// contrast/saturation/brightness, rim mask, outline tint) when extracted.
    pub use_material_params: bool,
}

impl Default for DeadlockStyle {
    /// The game's own NPR constants (`materials/dev/npr_dummy.vmat`, which RenderLock also
    /// finds on the heroes): step sharpness 0.9, wrap 0.8, PBR blend 0.25, 4 specular
    /// steps of sharpness 0.956, reflectance 0.04, tint 0.628, rim strength 2.0.
    fn default() -> Self {
        Self {
            shadow_tint: [0.12, 0.08, 0.06],
            ramp_softness: 0.10,
            rim_intensity: 1.0,
            spec_cutoff: 0.956,
            outline_strength: 0.10,
            bloom_strength: 0.22,
            light_wrap: 0.80,
            diffuse_pbr_blend: 0.25,
            spec_steps: 4.0,
            spec_strength: 0.04,
            spec_tint: 0.628,
            ambient_level: 1.0,
            ao_strength: 1.0,
            ssao_enabled: true,
            ssao_radius: 0.35,
            ssao_strength: 0.85,
            exposure_ev: 0.0,
            filmic_tonemap: true,
            use_material_params: true,
        }
    }
}

impl DeadlockStyle {
    pub fn preset(id: &str) -> Self {
        let base = Self::default();
        match id {
            "hideout_warm" => Self {
                shadow_tint: [0.40, 0.24, 0.16],
                ramp_softness: 0.46,
                rim_intensity: 0.90,
                spec_cutoff: 0.42,
                outline_strength: 0.08,
                bloom_strength: 0.28,
                ambient_level: 1.15,
                exposure_ev: 0.15,
                ..base
            },
            "noir_comic" => Self {
                shadow_tint: [0.16, 0.20, 0.34],
                ramp_softness: 0.05,
                rim_intensity: 1.15,
                spec_cutoff: 0.98,
                outline_strength: 0.62,
                bloom_strength: 0.26,
                light_wrap: 0.60,
                diffuse_pbr_blend: 0.05,
                ambient_level: 0.75,
                ssao_strength: 1.2,
                ..base
            },
            _ => base,
        }
    }
}

/// Per-material customization applied at draw time for a 3D model's material slot.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MaterialOverride {
    /// Multiplier on `baseColorFactor` RGB (`[1, 1, 1]` = original).
    pub tint_rgb: [f32; 3],
    /// Multiplier on material roughness (`1.0` = original; `<1.0` glossy, `>1.0` matte).
    pub roughness_scale: f32,
    /// Additive metallic shift (`0.0..=1.0`).
    pub metallic_add: f32,
    /// Additive self-illumination color (`[0, 0, 0]` = original).
    pub emissive_boost: [f32; 3],
}

impl Default for MaterialOverride {
    fn default() -> Self {
        Self {
            tint_rgb: [1.0, 1.0, 1.0],
            roughness_scale: 1.0,
            metallic_add: 0.0,
            emissive_boost: [0.0, 0.0, 0.0],
        }
    }
}

impl MaterialOverride {
    pub fn is_identity(&self) -> bool {
        (self.tint_rgb[0] - 1.0).abs() < 1e-3
            && (self.tint_rgb[1] - 1.0).abs() < 1e-3
            && (self.tint_rgb[2] - 1.0).abs() < 1e-3
            && (self.roughness_scale - 1.0).abs() < 1e-3
            && self.metallic_add.abs() < 1e-3
            && self.emissive_boost.iter().all(|v| v.abs() < 1e-3)
    }

    pub fn preset(id: &str) -> Self {
        match id {
            "matte_cloth" => Self {
                tint_rgb: [1.0, 1.0, 1.0],
                roughness_scale: 1.45,
                metallic_add: 0.0,
                emissive_boost: [0.0, 0.0, 0.0],
            },
            "polished_metal" => Self {
                tint_rgb: [1.0, 1.0, 1.0],
                roughness_scale: 0.30,
                metallic_add: 0.85,
                emissive_boost: [0.0, 0.0, 0.0],
            },
            "wet_leather" => Self {
                tint_rgb: [0.92, 0.92, 0.96],
                roughness_scale: 0.35,
                metallic_add: 0.15,
                emissive_boost: [0.0, 0.0, 0.0],
            },
            "neon_glow" => Self {
                tint_rgb: [1.0, 1.0, 1.0],
                roughness_scale: 0.55,
                metallic_add: 0.10,
                emissive_boost: [0.25, 0.95, 0.72],
            },
            _ => Self::default(),
        }
    }
}

/// Summary of one unique material slot discovered on a loaded model.
#[derive(Clone, Debug)]
pub struct SceneMaterialInfo {
    pub mat_name: String,
    pub roughness_factor: f32,
    pub metallic_factor: f32,
    pub part_count: usize,
    pub has_orm: bool,
    pub has_emissive: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum BackgroundKind {
    None,
    /// Flat solid colour fill (Animator / simple backdrops). Uses `bg_color`.
    SolidColor,
    Image,
    Env3D,
}

/// How an image background is shown: wrapped around everything like a sky, or as
/// a flat panel standing in the 3D scene behind the character (Blender-like).
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum BgImageMode {
    /// Full-screen cover: the image fills the whole backdrop.
    Skybox,
    /// Flat photo panel placed in the world behind the character.
    Panel,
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
    /// This light renders a shadow map (one key point light + the sun).
    #[serde(default)]
    pub cast_shadows: bool,
    /// Spot cone for point lights (Source 2 `light_omni2` with an outer angle,
    /// `light_barn`, `light_rect`). `None` = omnidirectional.
    #[serde(default)]
    pub spot: Option<SpotCone>,
}

/// Cone of a spot light: direction the light points to, inner / outer half angles.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SpotCone {
    pub dir: [f32; 3],
    pub inner_deg: f32,
    pub outer_deg: f32,
}

impl SceneLight {
    pub fn default_sun() -> Self {
        Self {
            cast_shadows: false,
            spot: None,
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
            cast_shadows: false,
            spot: None,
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


#[derive(Clone, Copy)]
#[repr(C)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    joints: [f32; 4],
    weights: [f32; 4],
    /// glTF `COLOR_0` (white when absent). Hero materials with `F_VERTEX_COLOR`
    /// (e.g. hair) keep their real color here over a white `g_tColor` texture.
    color: [f32; 4],
}

/// Compact 64-byte vertex layout for static/unskinned meshes with `COLOR_0`, baked lightmap `TEXCOORD_2/1`
/// and (parallax windows only) the secondary `TEXCOORD_1`.
#[derive(Clone, Copy)]
#[repr(C)]
struct StaticVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
    uv1: [f32; 2],
    /// Second UV set of environment_parallax_layered layers (zero elsewhere).
    uv2: [f32; 2],
}


#[derive(Clone)]
enum CpuVerts {
    Skinned(Vec<Vertex>),
    Static(Vec<StaticVertex>),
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
    /// `Some` for a clip compiled from a `.sofanim.json`: the index of its base
    /// clip (if any). `None` for clips that come with their own baked bones.
    sofanim: Option<Option<usize>>,
    /// Optional facial expression track for custom `.sofanim.json` clips: `(keyframes, easing, fps)`.
    facial_track: Option<(BTreeMap<i32, FacialPose>, AnimEasing, f32)>,
}

struct CpuTexture {
    img_idx: usize,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

#[derive(Clone)]
struct CpuPrimitive {
    vertices: CpuVerts,
    indices: Vec<u32>,
    node_idx: usize,
    is_baked_world: bool,
    is_glass: bool,
    is_npr: bool,
    vertex_color_strength: f32,
    skin_idx: Option<usize>,
    img_idx: Option<usize>,
    orm_img_idx: Option<usize>,
    emissive_img_idx: Option<usize>,
    normal_img_idx: Option<usize>,
    world_overlay_img_idx: Option<usize>,
    world_overlay_tiling: f32,
    emissive_overlay_img_idx: Option<usize>,
    emissive_overlay_tint: [f32; 3],
    tex_name: Option<String>,
    part_id: String,
    node_name: String,
    mat_name: String,
    base_color: [f32; 4],
    emissive_factor: [f32; 3],
    /// Source 2 self-illum `g_flSelfIllumAlbedoFactor1`: how much the glow takes
    /// the albedo colour (Deadlock eyes glow in their iris colour, not white).
    emissive_albedo: f32,
    roughness_factor: f32,
    metallic_factor: f32,
    alpha_mode: i32,
    alpha_cutoff: f32,
    face_role: FacePrimRole,
    default_hidden: bool,
    /// ARKit shape keys touching this primitive: (key index into the scene's
    /// `face_key_names`, delta per vertex in model space).
    face_morph: Vec<(u16, Vec<[f32; 3]>)>,
}

struct CpuScene {
    textures: Vec<CpuTexture>,
    primitives: Vec<CpuPrimitive>,
    nodes: Vec<NodeData>,
    /// ARKit shape key names built for this model (deadlockrigs face rules).
    face_key_names: Vec<String>,
    node_by_name: HashMap<String, usize>,
    topo_order: Vec<usize>,
    skins: Vec<SkinData>,
    /// Cloth and props outside the body hierarchy (see `follow`).
    followers: Vec<follow::Follower>,
    grips: Vec<follow::Grip>,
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
    lightmap_irr_img_idx: Option<usize>,
    lightmap_sh_img_idx: Option<usize>,
    skybox_faces: Option<Box<[CpuTexture; 6]>>,
    map_fog: Option<MapFog>,
    /// Baked map lighting (HDR lightmap, probes, runtime lights), when extracted.
    game_lighting: Option<game_lighting::GameLightingCpu>,
    /// The map's baked particle effects (`<map>.map_particles.json`), game-lit maps only.
    game_particles: Option<game_particles::ParticlesCpu>,
    /// Per-material NPR parameters (lowercase material name), from `<model>.npr_materials.json`.
    npr_mats: HashMap<String, npr_material::NprMaterial>,
    /// Source 2 albedo correction + tint per lowercase material name (game-lit maps).
    albedo_fx: HashMap<String, albedo_fx::AlbedoFx>,
    /// g_flOverrideBloomAmount1 by lowercase material name (negative: parallax shader).
    bloom_override: HashMap<String, f32>,
    /// environment_parallax_layered layers by lowercase material name.
    parallax: HashMap<String, game_parallax::ParallaxCpu>,
    /// Layer 1 roughness / metalness (contrast, offset) remaps by lowercase material name.
    layer_cb: HashMap<String, [f32; 4]>,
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
    is_flat_stub: bool,
    is_glass: bool,
    is_npr: bool,
    vertex_color_strength: f32,
    skin_idx: Option<usize>,
    tex: Option<glow::NativeTexture>,
    orm_tex: Option<glow::NativeTexture>,
    emissive_tex: Option<glow::NativeTexture>,
    normal_tex: Option<glow::NativeTexture>,
    world_overlay_tex: Option<glow::NativeTexture>,
    world_overlay_tiling: f32,
    emissive_overlay_tex: Option<glow::NativeTexture>,
    emissive_overlay_tint: [f32; 3],
    tex_name: Option<String>,
    part_id: String,
    node_name: String,
    mat_name: String,
    base_color: [f32; 4],
    emissive_factor: [f32; 3],
    /// Source 2 self-illum `g_flSelfIllumAlbedoFactor1`: how much the glow takes
    /// the albedo colour (Deadlock eyes glow in their iris colour, not white).
    emissive_albedo: f32,
    roughness_factor: f32,
    metallic_factor: f32,
    alpha_mode: i32,
    alpha_cutoff: f32,
    face_role: FacePrimRole,
    default_hidden: bool,
    /// ARKit morph deltas (RGBA32F): slot k, vertex v at (v % width, k * rows + v / width).
    morph_tex: Option<glow::NativeTexture>,
    /// Scene key index of each slot.
    morph_slots: Vec<u16>,
    morph_width: i32,
    morph_rows: i32,
    /// Deadlock NPR parameters of this primitive's `.vmat`, when known.
    npr: Option<npr_material::NprMaterial>,
    albedo_fx: Option<albedo_fx::AlbedoFx>,
    bloom_override: f32,
    parallax: Option<game_parallax::ParallaxGpu>,
    layer_cb: [f32; 4],
}

struct GpuScene {
    primitives: Vec<GpuPrimitive>,
    textures: Vec<glow::NativeTexture>,
    nodes: Vec<NodeData>,
    /// ARKit shape key names (indices used by `GpuPrimitive::morph_slots`).
    face_key_names: Vec<String>,
    node_by_name: HashMap<String, usize>,
    /// IK-able arms / legs found in the skeleton (see `ik::find_limbs`).
    ik_limbs: Vec<ik::Limb>,
    /// Cloth and props outside the body hierarchy (see `follow`).
    followers: Vec<follow::Follower>,
    grips: Vec<follow::Grip>,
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
    lightmap_irr_tex: Option<glow::NativeTexture>,
    lightmap_sh_tex: Option<glow::NativeTexture>,
    skybox_tex: Option<glow::NativeTexture>,
    map_fog: Option<MapFog>,
    game_lighting: Option<game_lighting::GameLightingGpu>,
    game_particles: Option<game_particles::ParticlesGpu>,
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
        let base_duration = anim_entry.duration;
        let Some(ref src) = self.anim_source else {
            return;
        };
        let Some((channels, duration)) = decode_anim_channels(src, gltf_idx, base_duration) else {
            return;
        };
        if let Some(entry) = self.animations.get_mut(anim_idx) {
            entry.duration = duration;
            entry.channels = Some(channels);
        }
    }
}

/// Decode one glTF animation's keyframe channels (lazy animation loading).
fn decode_anim_channels(src: &LazyAnimSource, gltf_idx: usize, base_duration: f32) -> Option<(Vec<AnimChannel>, f32)> {
    let anim = src.doc.animations().nth(gltf_idx)?;
    let mut channels = Vec::new();
    let mut duration = base_duration;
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
    Some((channels, duration))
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
    /// Flat fill colour used when `bg_kind == BackgroundKind::SolidColor`.
    pub bg_color: [f32; 3],
    /// Whether an `Image` background wraps the view (skybox) or stands as a flat
    /// panel in the scene.
    pub bg_image_mode: BgImageMode,
    /// Flat image panel transform (Panel mode): world position of its centre,
    /// its world height (width follows the image aspect), and an in-plane spin.
    pub bg_panel_pos: [f32; 3],
    pub bg_panel_height: f32,
    pub bg_panel_aspect: f32,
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
    /// Ink-drawing look settings (`RenderMode::Stylized`).
    pub stylized_style: StylizedStyle,
    /// Per-emitter edits for VFX embedded in maps / characters (by `SceneFxEntry::key`).
    pub scene_fx_overrides: BTreeMap<String, SceneFxOverride>,
    /// Written by the renderer: every embedded VFX currently loaded.
    pub scene_fx_catalog: Vec<SceneFxEntry>,
    /// VFX highlighted in the viewport: `user::<idx>` or a `SceneFxEntry::key`.
    pub vfx_highlight: Option<String>,
    /// When true (Editor + Editor Export), renders the persistent multi-channel GPU
    /// pool (`editor_channels`) keyed by stable channel ID instead of single `scene`.
    /// Switching active channels NEVER reloads GPU buffers or resets the camera.
    pub use_editor_channels: bool,
    /// Stable `ModelChannel.id` currently selected in the Editor.
    pub active_channel_id: Option<u64>,
    /// Per-frame render states for every channel in the Editor.
    pub editor_channels: Vec<ChannelRenderState>,
    /// Cloth physics of the single model (Animator → Physics).
    pub cloth: ClothSettings,
    /// Color page grade (baked 3D LUT + spatial FX), applied as the final post stage.
    pub color_grade: Option<Arc<crate::color::BakedGrade>>,
    /// Apply `color_grade` this frame (Color page + Export only, never the Editor).
    pub color_grade_active: bool,
    /// Before/after wipe: x in 0..1 left of which the image stays ungraded (0 = off).
    pub color_wipe: f32,
    /// Finishing stage visible (Color page / Export): enables the global video
    /// post-FX (`post_fx`). The Editor always shows the un-finished image.
    pub finishing_active: bool,
    /// Timeline FX applied to the 3D environment (map) only.
    pub env_fx: ModelFx,
    /// The map's own lights were copied into `lights` (editable in Lights), so
    /// the renderer must not add them a second time (map particles still play).
    pub map_lights_as_custom: bool,
}

/// Per-model color effects evaluated from the Editor's FX timeline clips.
/// All-zero = identity, so an unset uniform never changes a model's look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelFx {
    /// Exposure in EV stops.
    pub exposure: f32,
    /// Contrast multiplier minus one.
    pub contrast: f32,
    /// Saturation multiplier minus one.
    pub saturation: f32,
    /// Warm (+) / cool (-) shift.
    pub temperature: f32,
    /// Hue rotation in degrees.
    pub hue: f32,
    pub tint: [f32; 3],
    /// Tint mix 0..1.
    pub tint_strength: f32,
}

impl ModelFx {
    #[allow(dead_code)]
    pub fn is_identity(&self) -> bool {
        *self == ModelFx::default()
    }
}

pub(crate) type OverrideCache = HashMap<PathBuf, (Option<std::time::SystemTime>, u64, glow::NativeTexture)>;

/// Load new / changed override images (path, mtime and size are checked) and
/// drop the ones no longer wanted.
pub(crate) fn refresh_override_cache<'a>(gl: &glow::Context, cache: &mut OverrideCache, wanted: impl IntoIterator<Item = &'a PathBuf>) {
    let wanted: std::collections::HashSet<&PathBuf> = wanted.into_iter().collect();
    let stale: Vec<PathBuf> = cache.keys().filter(|k| !wanted.contains(k)).cloned().collect();
    for k in stale {
        if let Some((_, _, t)) = cache.remove(&k) {
            unsafe { gl.delete_texture(t) };
        }
    }
    for path in wanted {
        let (mtime, fsize) = std::fs::metadata(path).map(|m| (m.modified().ok(), m.len())).unwrap_or((None, 0));
        if cache.get(path).map(|(mt, sz, _)| *mt == mtime && *sz == fsize).unwrap_or(false) {
            continue;
        }
        if let Ok(im) = image::open(path) {
            let rgba = im.to_rgba8();
            let (w, h) = rgba.dimensions();
            if let Ok(t) = unsafe { create_rgba_texture(gl, w as i32, h as i32, rgba.as_raw()) } {
                if let Some((_, _, old)) = cache.insert(path.clone(), (mtime, fsize, t)) {
                    unsafe { gl.delete_texture(old) };
                }
            }
        }
    }
}

/// Override texture for a primitive's albedo: the channel's look first, then
/// the global table.
pub(crate) fn override_tex(
    cache: &OverrideCache,
    global: &HashMap<String, PathBuf>,
    channel: Option<&HashMap<String, PathBuf>>,
    name: &str,
) -> Option<glow::NativeTexture> {
    let path = channel.and_then(|c| c.get(name)).or_else(|| global.get(name))?;
    cache.get(path).map(|(_, _, t)| *t)
}

/// `cloth_sims` key of the single (non-channel) scene.
const SINGLE_CLOTH_KEY: u64 = u64::MAX;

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
    pub material_overrides: HashMap<String, MaterialOverride>,
    pub selected_bone: Option<String>,
    /// Timeline FX for this model at the current frame.
    pub fx: ModelFx,
    /// Play every animation of the model at once (map entity layers).
    pub all_anims: bool,
    /// Live IK tracks (limb id → frame → key), see `ik`.
    pub ik_keys: ik::IkTracks,
    /// This model's texture look (texture file name -> edited image), on top
    /// of the global overrides: a Composition preset or the working draft.
    pub tex_overrides: HashMap<String, PathBuf>,
    /// Cloth physics of this model.
    pub cloth: ClothSettings,
}

/// Joint positions of one IK limb of the active channel (model space) and the
/// end joint projected to the viewport (normalized 0..1, None when off-screen).
#[derive(Clone, Debug)]
pub struct LimbPose {
    pub id: String,
    pub upper: [f32; 3],
    pub lower: [f32; 3],
    pub end: [f32; 3],
    pub end_screen: Option<[f32; 2]>,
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

/// A scene light projected to normalized screen coordinates [0,1], so the Editor
/// can draw a drag handle on it and move it directly in the viewport instead of
/// typing X/Y/Z numbers.
#[derive(Clone, Debug)]
pub struct ProjectedLight {
    /// Index into `ViewportSettings::lights`.
    pub index: usize,
    pub is_sun: bool,
    pub color: [f32; 3],
    pub norm_x: f32,
    pub norm_y: f32,
    #[allow(dead_code)]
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
            bg_color: [0.10, 0.11, 0.14],
            bg_image_mode: BgImageMode::Skybox,
            bg_panel_pos: [0.0, 1.2, -2.5],
            bg_panel_height: 3.0,
            bg_panel_aspect: 1.777,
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
            stylized_style: StylizedStyle::default(),
            scene_fx_overrides: BTreeMap::new(),
            scene_fx_catalog: Vec::new(),
            vfx_highlight: None,
            use_editor_channels: false,
            active_channel_id: None,
            editor_channels: Vec::new(),
            cloth: ClothSettings::default(),
            color_grade: None,
            color_grade_active: false,
            color_wipe: 0.0,
            finishing_active: false,
            env_fx: ModelFx::default(),
            map_lights_as_custom: false,
        }
    }
}

pub struct ViewportRenderer {
    program: glow::NativeProgram,
    shadow_program: glow::NativeProgram,
    pick_program: glow::NativeProgram,
    line_program: glow::NativeProgram,
    particle_program: glow::NativeProgram,
    /// The map's baked spritecard particles (game_particles.rs).
    game_particle_program: glow::NativeProgram,
    quad_program: glow::NativeProgram,
    /// Game bloom bright pass (game_bloom.rs) and its quarter-res target.
    bloom_program: glow::NativeProgram,
    game_bloom: Option<game_bloom::BloomTarget>,
    bg_quad_program: glow::NativeProgram,
    bg_panel_program: glow::NativeProgram,
    skybox_program: glow::NativeProgram,
    quad_vao: glow::NativeVertexArray,
    skybox_vao: glow::NativeVertexArray,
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
    black_tex: glow::NativeTexture,
    default_orm_tex: glow::NativeTexture,
    default_normal_tex: glow::NativeTexture,
    shadow_fbo: Option<glow::NativeFramebuffer>,
    shadow_tex: Option<glow::NativeTexture>,
    key_shadow_fbo: Option<glow::NativeFramebuffer>,
    key_shadow_tex: Option<glow::NativeTexture>,
    /// Dynamic game light shadow map (game_shadows.rs).
    game_shadow_fbo: Option<glow::NativeFramebuffer>,
    game_shadow_tex: Option<glow::NativeTexture>,
    /// Last frame's channel transform + node world matrices (shadow casters).
    last_channel_world: HashMap<u64, (Mat4, Vec<Mat4>)>,
    particle_tex_cache: HashMap<String, glow::NativeTexture>,
    tex_overrides: HashMap<String, PathBuf>,
    /// Override textures by file: `path -> (mtime, size, texture)`, shared by the
    /// global table (Composition / Viewer) and per-channel looks (Editor).
    override_gl_cache: OverrideCache,
    stale_gl_textures: Vec<glow::NativeTexture>,
    paint_session: Option<PaintSession>,
    fbo: Option<glow::NativeFramebuffer>,
    fbo_color: Option<glow::NativeTexture>,
    /// Depth texture (sampled by the post pass for Stylized ink contours).
    fbo_depth: Option<glow::NativeTexture>,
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
    /// The last painted frame's view-projection (screen overlays such as the transform gizmo).
    last_view_proj: Option<Mat4>,
    last_active_limbs: Vec<LimbPose>,
    /// Projected 3D facial control handles for the interactive Face Editor overlay.
    last_projected_face_pins: Vec<ProjectedFacePin>,
    /// Screen-space head basis for camera-aware Face Editor pin dragging.
    last_face_screen_basis: FaceScreenBasis,
    /// Projected 2D bounding boxes / pivots for every visible Editor channel.
    last_projected_channels: Vec<ProjectedChannelGizmo>,
    /// Projected screen positions of the custom scene lights (drag handles).
    last_projected_lights: Vec<ProjectedLight>,
    /// World-space bone positions (in character-local coordinates relative to bounds_center).
    last_bone_local_offsets: HashMap<String, Vec3>,
    created_at: std::time::Instant,
    /// Cloth simulation per model instance: Editor channel id, or
    /// `SINGLE_CLOTH_KEY` for the single scene.
    cloth_sims: HashMap<u64, cloth_sim::ClothSim>,
    /// Color page 3D LUT texture and the bake generation it holds.
    color_lut_tex: Option<glow::NativeTexture>,
    color_lut_gen: u64,
    pub settings: Arc<Mutex<ViewportSettings>>,
}

impl ViewportRenderer {
    pub fn new(gl: &glow::Context, settings: Arc<Mutex<ViewportSettings>>) -> Result<Self, String> {
        unsafe {
            let program = compile_program(gl, MESH_VS, &mesh_fs_source())?;
            let shadow_program = compile_program(gl, MESH_VS, SHADOW_FS)?;
            let pick_program = compile_program(gl, MESH_VS, PICK_FS)?;
            let line_program = compile_program(gl, LINE_VS, LINE_FS)?;
            let particle_program = compile_program(gl, PARTICLE_VS, PARTICLE_FS)?;
            let game_particle_program = compile_program(
                gl,
                game_particles::GAME_PARTICLE_VS,
                &game_particles::fragment_source(&mesh_fs_source()),
            )?;
            let post_fs = POST_QUAD_FS.replacen(
                "vec3 editor_stage() {",
                &format!("{}\n{}\nvec3 editor_stage() {{", game_bloom::CURVE_GLSL, game_bloom::APPLY_GLSL),
                1,
            );
            let quad_program = compile_program(gl, QUAD_VS, &post_fs)?;
            let bloom_program =
                compile_program(gl, QUAD_VS, &game_bloom::BRIGHT_FS.replacen("// CURVE", game_bloom::CURVE_GLSL, 1))?;
            let bg_quad_program = compile_program(gl, BG_QUAD_VS, QUAD_FS)?;
            let bg_panel_program = compile_program(gl, BG_PANEL_VS, QUAD_FS)?;
            let skybox_program = compile_program(gl, SKYBOX_VS, &SKYBOX_FS.replacen("// GAME_VIGNETTE", &format!("{}\n{}", game_lighting::GAME_VIGNETTE_GLSL, game_sky::GAME_SKY_GLSL), 1))?;

            let quad_vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let skybox_vao = create_skybox_vao(gl)?;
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
            let black_tex = create_rgba_texture(gl, 1, 1, &[0, 0, 0, 255])?;
            // Default ORM: R=255 (AO=1.0), G=196 (Roughness≈0.77), B=0 (Metallic=0.0)
            let default_orm_tex = create_rgba_texture(gl, 1, 1, &[255, 196, 0, 255])?;
            // Default neutral tangent normal (0, 0, 1) -> [128, 128, 255, 255]
            let default_normal_tex = create_rgba_texture(gl, 1, 1, &[128, 128, 255, 255])?;

            Ok(Self {
                program,
                shadow_program,
                pick_program,
                line_program,
                particle_program,
                game_particle_program,
                quad_program,
                bloom_program,
                game_bloom: None,
                bg_quad_program,
                bg_panel_program,
                skybox_program,
                quad_vao,
                skybox_vao,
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
                black_tex,
                default_orm_tex,
                default_normal_tex,
                shadow_fbo: None,
                shadow_tex: None,
                key_shadow_fbo: None,
                key_shadow_tex: None,
                game_shadow_fbo: None,
                game_shadow_tex: None,
                last_channel_world: HashMap::new(),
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
                last_view_proj: None,
                last_active_limbs: Vec::new(),
                last_projected_face_pins: Vec::new(),
                last_face_screen_basis: FaceScreenBasis::default(),
                last_projected_channels: Vec::new(),
                last_projected_lights: Vec::new(),
                last_bone_local_offsets: HashMap::new(),
                created_at: std::time::Instant::now(),
                cloth_sims: HashMap::new(),
                color_lut_tex: None,
                color_lut_gen: 0,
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

    /// Request clearing the primary model (e.g. pure particle preview).
    pub fn request_clear_scene(&mut self) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.pending_clear = true;
        if let Ok(mut g) = self.settings.lock() {
            g.loading_glb = None;
            g.load_error = None;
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

    /// Keep the user's camera when channels finish loading (no auto-framing of
    /// the first loaded channel). Used by the Background Builder, where props are
    /// dropped into an already framed map.
    pub fn suppress_channel_autoframe(&mut self) {
        self.editor_camera_initialized = true;
    }

    /// World-space lights of the loaded 3D environment (map transform applied),
    /// once `map` has finished loading. Used to seed the editable Lights list.
    pub fn env_world_lights(&self, map: &Path) -> Option<Vec<SceneLight>> {
        let g = self.settings.lock().ok()?;
        if g.loading_env.is_some() || g.bg_kind != BackgroundKind::Env3D || g.bg_path.as_deref() != Some(map) {
            return None;
        }
        let env = self.env_scene.as_ref()?;
        let scl = g.env_scale.max(0.005);
        let env_mat = Mat4::from_scale_rotation_translation(
            Vec3::splat(scl),
            Quat::from_rotation_y(g.env_rot_y.to_radians()),
            Vec3::from(g.env_pos),
        );
        Some(env.map_lights.iter().map(|l| Self::transform_map_light(l, env_mat, scl)).collect())
    }

    /// Whether the loaded 3D map `map` is drawn with its baked game lighting.
    pub fn env_has_game_lighting(&self, map: &Path) -> bool {
        let Ok(g) = self.settings.lock() else { return false };
        g.loading_env.is_none()
            && g.bg_kind == BackgroundKind::Env3D
            && g.bg_path.as_deref() == Some(map)
            && self.env_scene.as_ref().is_some_and(|e| e.game_lighting.is_some())
    }

    /// Process async loads and at most one queued capture without drawing to
    /// the screen (background thumbnail generation).
    pub fn pump(&mut self, gl: &glow::Context) {
        self.process_pending(gl);
        self.drain_one_capture(gl);
    }

    /// Bounds (center, radius) of the single loaded scene (thumbnail framing).
    pub fn scene_bounds(&self) -> Option<(Vec3, f32)> {
        self.scene.as_ref().map(|s| (s.bounds_center, s.bounds_radius.max(0.05)))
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

    /// Screen-projected custom lights from the last frame (for viewport handles).
    pub fn projected_lights(&self) -> Vec<ProjectedLight> {
        self.last_projected_lights.clone()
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

    /// Cloth joints of the active model (0 = nothing to simulate).
    pub fn cloth_joint_count(&self) -> usize {
        self.active_scene_ref().map_or(0, |s| cloth_sim::cloth_joint_count(&s.nodes))
    }

    /// Cloth joints of an Editor channel's model.
    pub fn channel_cloth_joint_count(&self, id: u64) -> usize {
        self.editor_channel_scenes
            .get(&id)
            .and_then(|e| e.scene.as_ref())
            .map_or(0, |s| cloth_sim::cloth_joint_count(&s.nodes))
    }

    /// Drop the cloth state so the next frame starts from the carried pose.
    pub fn reset_cloth(&mut self) {
        self.cloth_sims.clear();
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

    /// Unique materials on the active scene (in draw order) for the Editor Shaders tab.
    pub fn active_channel_materials(&self) -> Vec<SceneMaterialInfo> {
        let Some(s) = self.active_scene_ref() else {
            return Vec::new();
        };
        let mut list: Vec<SceneMaterialInfo> = Vec::new();
        let mut idx_by_name: HashMap<String, usize> = HashMap::new();
        for p in &s.primitives {
            if let Some(&idx) = idx_by_name.get(&p.mat_name) {
                let entry = &mut list[idx];
                entry.part_count += 1;
                entry.has_orm |= p.orm_tex.is_some();
                entry.has_emissive |= p.emissive_tex.is_some();
            } else {
                idx_by_name.insert(p.mat_name.clone(), list.len());
                list.push(SceneMaterialInfo {
                    mat_name: p.mat_name.clone(),
                    roughness_factor: p.roughness_factor,
                    metallic_factor: p.metallic_factor,
                    part_count: 1,
                    has_orm: p.orm_tex.is_some(),
                    has_emissive: p.emissive_tex.is_some(),
                });
            }
        }
        list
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

    /// IK limbs of the active Editor channel at the current frame.
    pub fn active_limb_poses(&self) -> Vec<LimbPose> {
        self.last_active_limbs.clone()
    }

    pub fn projected_bones(&self) -> Vec<ProjectedBone> {
        self.last_projected_bones.clone()
    }

    /// The view-projection the last frame was painted with.
    pub fn last_view_proj(&self) -> Option<Mat4> {
        self.last_view_proj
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
        let face_bone = s
            .skins
            .first()
            .and_then(|k| k.joints.get(usize::try_from(s.face_cal.head_joint_idx).ok()?))
            .map(|&n| s.nodes[n].name.as_str())
            .unwrap_or("head");
        let head_off = self
            .last_bone_local_offsets
            .get(face_bone)
            .copied()
            .unwrap_or(s.face_cal.head_origin - s.bounds_center);
        // Heads with authored landmarks are framed by their own face size (a rat
        // snout or a lizard head is far bigger than a human face).
        let (mid_y, front_z, dist) = match s.face_cal.marks {
            Some(m) => {
                let extent = (m.brow.y - m.jaw.y).max(m.cheek.x * 2.2);
                ((m.brow.y + m.jaw.y) * 0.5, m.lip_up.z * 0.5, (extent * 3.8).clamp(0.46, 1.9))
            }
            None => (
                (s.face_cal.eye_y() + s.face_cal.mouth_pos.y) * 0.5,
                s.face_cal.nose_pos.z * 0.45,
                (0.58 * s.face_cal.face_scale.clamp(0.75, 1.45)).clamp(0.46, 0.88),
            ),
        };
        Some((head_off + Vec3::new(0.0, mid_y, front_z), dist))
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

}

#[cfg(test)]
mod face_calibration_tests {
    use super::*;

    /// The vmdl's bodygroups hide alternate meshes, and heroes.json's head
    /// split puts the keys on the head only (both need extracted heroes).
    #[test]
    fn bodygroups_and_head_split_on_real_heroes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let drifter = root.join("assets/heroes/drifter/drifter.glb");
        if drifter.is_file() && drifter.with_file_name("drifter.bodygroups.json").is_file() {
            let cpu = load_cpu_scene(&drifter, 64, false).expect("load drifter.glb");
            assert!(cpu.primitives.iter().any(|p| p.node_name.ends_with("drifter_head_title") && p.default_hidden));
            assert!(cpu.primitives.iter().any(|p| p.node_name.ends_with("drifter_head_neutral") && !p.default_hidden));
        }
        let haze = root.join("assets/heroes/haze/haze.glb");
        if haze.is_file() {
            let cpu = load_cpu_scene(&haze, 64, false).expect("load haze.glb");
            assert!(cpu.face_key_names.iter().any(|n| n == "eyeLookUpLeft"), "painted eyes look");
            // split.Head = ["hazev2_head"]: only the head carries keys.
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "hazev2_head" && !p.face_morph.is_empty()));
            assert!(cpu.primitives.iter().all(|p| matches!(p.mat_name.as_str(), "hazev2_head" | "mouth_interior" | "tongue" | "donor_teeth") || p.face_morph.is_empty()));
            // Haze has no teeth of her own: Paige's, with the lower row on the jaw.
            if root.join("assets/heroes/bookworm/bookworm.glb").is_file() {
                assert!(cpu.primitives.iter().any(|p| p.mat_name == "donor_teeth" && !p.face_morph.is_empty()));
            }
        }
        let abrams = root.join("assets/heroes/abrams/abrams.glb");
        if abrams.is_file() {
            // His keys are poses of his own face bones, teeth included.
            let cpu = load_cpu_scene(&abrams, 64, false).expect("load abrams.glb");
            assert!(cpu.face_cal.bone_keys);
            let open = cpu.face_key_names.iter().position(|n| n == "jawOpen").expect("jawOpen") as u16;
            let teeth_open = cpu.primitives.iter().any(|p| p.mat_name == "abrams_teeth" && p.face_morph.iter().any(|(k, _)| *k == open));
            assert!(teeth_open, "his teeth open with the jaw");
        }
    }

    /// Generated mouth parts (deadlockrigs `tongue`, `bag`, `mid`) on every
    /// local hero with face rules. `cargo test mouth_parts -- --nocapture`.
    #[test]
    fn mouth_parts_on_real_heroes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let Ok(dirs) = std::fs::read_dir(root.join("assets/heroes")) else { return };
        for d in dirs.flatten() {
            let name = d.file_name().to_string_lossy().to_string();
            let glb = d.path().join(format!("{name}.glb"));
            let Some(fs) = face_keys::face_spec_for(&glb).filter(|_| glb.is_file()) else { continue };
            let cpu = load_cpu_scene(&glb, 64, false).expect("load glb");
            // Mouthless heads (face_marks) have their mouth keys removed.
            if !cpu.face_cal.has_mouth {
                continue;
            }
            let tongue = cpu.primitives.iter().find(|p| p.mat_name == "tongue" && matches!(p.vertices, CpuVerts::Skinned(ref v) if v.len() > 100));
            let interior: usize = cpu.primitives.iter().filter(|p| p.mat_name == "mouth_interior").map(|p| p.indices.len() / 3).sum();
            let mids = cpu.face_key_names.iter().filter(|n| n.ends_with("_mid")).count();
            let out_key = cpu.face_key_names.iter().position(|n| n == "tongueOut");
            let tongue_moves = tongue.zip(out_key).map_or(0.0, |(t, k)| {
                t.face_morph.iter().find(|m| m.0 as usize == k).map_or(0.0, |m| m.1.iter().map(|v| Vec3::from(*v).length()).fold(0.0, f32::max))
            });
            eprintln!("{name}: tongue {} (tongueOut max {:.1} mm), interior {interior} tris, {mids} mid keys", tongue.is_some(), tongue_moves * 1000.0);
            if let (Some(t), Some(k)) = (tongue, out_key) {
                // At rest the tongue sits behind the face's front; out, its tip passes it.
                let CpuVerts::Skinned(ref tv) = t.vertices else { unreachable!() };
                let front = cpu.primitives.iter().filter(|p| p.mat_name != "tongue" && !p.face_morph.is_empty())
                    .filter_map(|p| match &p.vertices { CpuVerts::Skinned(v) => Some(v), _ => None })
                    .flat_map(|v| v.iter().map(|x| x.pos[2])).fold(f32::MIN, f32::max);
                let rest_z = tv.iter().map(|x| x.pos[2]).fold(f32::MIN, f32::max);
                let m = &t.face_morph.iter().find(|m| m.0 as usize == k).unwrap().1;
                let out_z = tv.iter().zip(m).map(|(x, d)| x.pos[2] + d[2]).fold(f32::MIN, f32::max);
                eprintln!("  face front {:.1} mm, tongue tip at rest {:.1} mm, out {:.1} mm", front * 1e3, rest_z * 1e3, out_z * 1e3);
                assert!(rest_z < front, "{name}: the tongue pokes out at rest");
                assert!(out_z > rest_z + 0.005, "{name}: tongueOut does not push the tongue forward");
            }
            if fs.rules.get("tongue").is_some() && fs.rules.get("open").is_none() {
                // Verified heroes must keep their tongue; newly imported ones are only reported.
                let checked = ["necro", "unicorn", "vampirebat", "shiv", "bookworm", "drifter"].contains(&name.as_str());
                if checked {
                    assert!(tongue.is_some(), "{name}: spec tongue but no tongue built");
                    assert!(tongue_moves > 0.005, "{name}: tongueOut barely moves the tongue");
                } else if tongue.is_none() || tongue_moves <= 0.005 {
                    eprintln!("  warning: {name}: spec tongue but no usable tongue was built");
                }
            }
            if fs.rules.get("bag").is_some() {
                if ["necro", "unicorn", "vampirebat", "shiv", "bookworm", "drifter"].contains(&name.as_str()) {
                    assert!(interior > 0, "{name}: spec bag but no dark interior");
                } else if interior == 0 {
                    eprintln!("  warning: {name}: spec bag but no dark interior");
                }
            }
        }
    }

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
            // Verify Deadlock PBR maps: ORM AO/Roughness/Metallic, emissive, and the glasses' additive blend!
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "chessmaster_head" && p.orm_img_idx.is_some()));
            assert!(cpu.primitives.iter().any(|p| p.mat_name == "chessmaster_glasses" && p.alpha_mode == 3 && p.emissive_img_idx.is_some()));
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
    fn skinned_vertex_layout_matches_gl_attribute_offsets() {
        // gpu_upload binds COLOR_0 (location 5) at byte 64 with an 80-byte stride.
        assert_eq!(std::mem::size_of::<Vertex>(), 80);
        assert_eq!(std::mem::offset_of!(Vertex, color), 64);
    }

    #[test]
    fn deadlock_style_defaults_and_presets_valid() {
        let def = DeadlockStyle::default();
        assert!((def.ramp_softness - 0.10).abs() < 1e-4, "game NPR step sharpness 0.9");
        assert!(def.rim_intensity > 0.5 && def.spec_cutoff > 0.9);
        let noir = DeadlockStyle::preset("noir_comic");
        assert!(noir.outline_strength > def.outline_strength);
        assert!(noir.ramp_softness < def.ramp_softness);
        assert!(def.filmic_tonemap && def.ssao_enabled);
        assert!((0.5..=1.0).contains(&def.light_wrap));
        assert_eq!(def.spec_steps, 4.0);
    }

    #[test]
    fn deadlock_style_loads_projects_saved_before_graphics_options() {
        // Older .sofedit.json files only stored the six original fields.
        let old = r#"{"shadow_tint":[0.3,0.3,0.4],"ramp_softness":0.5,"rim_intensity":1.0,
            "spec_cutoff":0.4,"outline_strength":0.2,"bloom_strength":0.1}"#;
        let st: DeadlockStyle = serde_json::from_str(old).expect("old style must load");
        assert!((st.ramp_softness - 0.5).abs() < 1e-6);
        assert_eq!(st.ssao_enabled, DeadlockStyle::default().ssao_enabled);
        assert_eq!(st.exposure_ev, 0.0);
        assert!(st.use_material_params);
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
        // `SOF_DIAG_MAP=<glb>` points it at another map (e.g. the winter lobby).
        let map_path = std::env::var_os("SOF_DIAG_MAP")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("assets/maps/dl_hideout/dl_hideout.glb"));
        if !map_path.is_file() {
            println!("{} not present, skipping", map_path.display());
            return;
        }
        let t0 = std::time::Instant::now();
        let cpu = load_cpu_scene(&map_path, 512, false).expect("load map");
        println!("load_cpu_scene took {:.1}s", t0.elapsed().as_secs_f32());
        let total_verts: usize = cpu.primitives.iter().map(|p| match &p.vertices {
            CpuVerts::Skinned(v) => v.len(),
            CpuVerts::Static(v) => v.len(),
        }).sum();
        let with_tex = cpu.primitives.iter().filter(|p| p.img_idx.is_some()).count();
        let without_tex = cpu.primitives.len() - with_tex;
        let glass_cnt = cpu.primitives.iter().filter(|p| p.is_glass).count();
        let npr_cnt = cpu.primitives.iter().filter(|p| p.is_npr).count();
        let ov_cnt = cpu.primitives.iter().filter(|p| p.world_overlay_img_idx.is_some()).count();
        let em_ov_cnt = cpu.primitives.iter().filter(|p| p.emissive_overlay_img_idx.is_some()).count();
        let lm_verts: usize = cpu
            .primitives
            .iter()
            .filter_map(|p| match &p.vertices {
                CpuVerts::Static(v) => Some(v.iter().filter(|vx| vx.uv1[0] >= 0.0).count()),
                _ => None,
            })
            .sum();
        println!(
            "dl_hideout: {} prims ({} with albedo tex, {} without), {} verts ({} with lm uv1), {} decoded textures, glass={}, npr={}, world_ov={}, emissive_ov={}, lm_irr={}, lm_sh={}, skybox_faces={}, fog={}, bounds_center={:?}, bounds_radius={:.1}",
            cpu.primitives.len(),
            with_tex,
            without_tex,
            total_verts,
            lm_verts,
            cpu.textures.len(),
            glass_cnt,
            npr_cnt,
            ov_cnt,
            em_ov_cnt,
            cpu.lightmap_irr_img_idx.is_some(),
            cpu.lightmap_sh_img_idx.is_some(),
            cpu.skybox_faces.is_some(),
            cpu.map_fog.is_some(),
            cpu.bounds_center,
            cpu.bounds_radius,
        );
        assert!(cpu.lightmap_irr_img_idx.is_some(), "expected lightmap_irradiance.png");
        assert!(cpu.lightmap_sh_img_idx.is_some(), "expected lightmap_shadows.png");
        assert!(cpu.skybox_faces.is_some(), "expected 6 skybox_*.png faces");
        assert!(glass_cnt > 0, "expected F_GLASS window primitives");
        assert!(em_ov_cnt > 0, "expected emissive skyscraper overlay primitives");
        assert!(lm_verts > 10_000, "expected baked lightmap UV vertices");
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

    #[test]
    fn material_override_defaults_and_presets_work() {
        let def = MaterialOverride::default();
        assert!(def.is_identity());

        let metal = MaterialOverride::preset("polished_metal");
        assert!(!metal.is_identity());
        assert!(metal.metallic_add > 0.5);
        assert!(metal.roughness_scale < 0.5);

        let neon = MaterialOverride::preset("neon_glow");
        assert!(neon.emissive_boost.iter().any(|&v| v > 0.5));
    }

    #[test]
    fn compound_local_particle_asset_expands_all_child_layers_to_emitters() {
        let val = serde_json::json!({
            "name": "abrams_charge",
            "vpk_path": "particles/abilities/abrams/abrams_charge.vpcf_c",
            "max_particles": 64,
            "color": [0.1, 0.45, 0.85],
            "radius": 0.14,
            "additive": true,
            "rate": 24.0,
            "lifetime": 1.6,
            "gravity": 0.45,
            "layers": [
                {"name": "abrams_charge_base", "max_particles": 16, "color": [0.2, 0.6, 1.0], "radius": 0.4, "additive": true},
                {"name": "abrams_charge_streaks", "max_particles": 32, "color": [0.8, 0.9, 1.0], "radius": 0.14, "additive": true}
            ]
        });
        let asset = LocalParticleAsset::parse_from_json(&val, "fallback", PathBuf::from("/tmp/none"));
        assert_eq!(asset.layers.len(), 2);
        let emitters = asset.to_emitters([1.0, 2.0, 3.0], 120);
        assert_eq!(emitters.len(), 2);
        assert_eq!(emitters[0].name, "abrams_charge_base");
        assert_eq!(emitters[1].name, "abrams_charge_streaks");
        assert_eq!(emitters[0].pos, [1.0, 2.0, 3.0]);
        assert_eq!(emitters[0].end_frame, 120);
    }
}

#[cfg(test)]
mod background_merge_tests {
    use super::*;
    use crate::backgrounds::glb_merge::{merge_glbs, MergeInput};

    /// Bake real extracted assets into one GLB and load it back with the studio's
    /// own loader (skipped when the local, git-ignored assets are not present).
    #[test]
    fn merged_real_assets_load_in_studio_loader() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let sources: Vec<PathBuf> = [
            "assets/heroes/haze/haze.glb",
            "assets/heroes/astro/astro.glb",
            "assets/heroes/shiv/shiv.glb",
        ]
        .iter()
        .map(|p| root.join(p))
        .filter(|p| p.is_file())
        .collect();
        if sources.len() < 2 {
            return;
        }
        let out_dir = std::env::temp_dir().join(format!("sof_bg_real_{}", std::process::id()));
        let out = out_dir.join("real_bg.glb");
        let inputs: Vec<MergeInput> = sources
            .iter()
            .enumerate()
            .map(|(i, s)| MergeInput {
                source: s.clone(),
                name: format!("prop_{i}"),
                translation: [i as f32 * 2.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            })
            .collect();
        // Head meshes may split into several face pieces, so compare the parts
        // (node + material), not the primitive count. The face rig's generated
        // mouth parts are not in the file (a merged prop gets no face rules).
        let parts = |c: &CpuScene| -> usize {
            c.primitives
                .iter()
                .filter(|p| !matches!(p.mat_name.as_str(), "tongue" | "mouth_interior" | "donor_teeth"))
                .map(|p| (p.node_name.clone(), p.mat_name.clone()))
                .collect::<BTreeSet<_>>()
                .len()
        };
        let mut expected_prims = 0;
        for s in &sources {
            expected_prims += parts(&load_cpu_scene(s, 64, false).expect("source loads"));
        }
        merge_glbs(&inputs, &out).expect("merge real assets");
        gltf::Gltf::open(&out).expect("merged GLB parses + validates");
        let cpu = load_cpu_scene(&out, 64, false).expect("studio loader reads merged GLB");
        assert_eq!(parts(&cpu), expected_prims);
        let _ = std::fs::remove_dir_all(&out_dir);
    }
}

#[cfg(test)]
mod jaw_mask_tests {
    use super::*;

    fn ss(e0: f32, e1: f32, x: f32) -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// CPU port of the jaw masks in `MESH_VS`: (old in-face-mask jaw weight, new jaw weight, face front mask).
    fn masks(c: &FaceCalibration, rel: Vec3, head_w: f32) -> (f32, f32, f32) {
        let sc = c.face_scale.clamp(0.55, 1.65).max(0.55);
        let (mouth_y, mouth_z, chin_y) = (c.mouth_pos.y, c.mouth_pos.z, c.chin_y);
        let below_lip = ss(mouth_y + 0.003 * sc, mouth_y - 0.012 * sc, rel.y);
        let jaw_x = ss(0.095 * sc, 0.048 * sc, rel.x.abs());
        let face_mask = ss(0.30, 0.78, head_w)
            * ss(c.front_z * 0.45, c.front_z, rel.z)
            * ss(c.brow_y + 0.068 * sc, c.brow_y + 0.022 * sc, rel.y)
            * ss(chin_y - 0.032 * sc, chin_y + 0.006 * sc, rel.y)
            * ss(0.118 * sc, 0.078 * sc, rel.x.abs());
        let new_w = below_lip
            * jaw_x
            * ss(mouth_z - 0.160 * sc, mouth_z - 0.110 * sc, rel.z)
            * ss(chin_y - 0.045 * sc, chin_y - 0.008 * sc, rel.y)
            * ss(0.30, 0.78, head_w);
        (below_lip * jaw_x * face_mask, new_w, face_mask)
    }

    /// Heroes with a modeled mouth interior: the open jaw must now carry the inner
    /// mouth (previously frozen behind the face-front mask) without moving the
    /// upper face or the neck.
    #[test]
    fn open_jaw_carries_inner_mouth_but_not_upper_face_or_neck() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for hero in ["vampirebat", "wraith", "necro", "haze"] {
            let p = root.join(format!("assets/heroes/{hero}/{hero}.glb"));
            if !p.is_file() {
                continue;
            }
            let cpu = load_cpu_scene(&p, 32, false).expect("load hero");
            let c = cpu.face_cal;
            if c.head_joint_idx < 0 {
                continue;
            }
            let sc = c.face_scale.clamp(0.55, 1.65).max(0.55);
            let (mut old_n, mut new_n, mut inner_n, mut bad_up, mut bad_neck) = (0, 0, 0, 0, 0);
            for prim in cpu.primitives.iter().filter(|p| {
                !p.default_hidden && matches!(p.face_role, FacePrimRole::Skin | FacePrimRole::MouthInner)
            }) {
                let CpuVerts::Skinned(ref verts) = prim.vertices else { continue };
                for v in verts {
                    let mut hw = 0.0;
                    for k in 0..4 {
                        if (v.joints[k] + 0.5) as i32 == c.head_joint_idx {
                            hw += v.weights[k];
                        }
                    }
                    if hw < 0.25 {
                        continue;
                    }
                    let rel = Vec3::from(v.pos) - c.head_origin;
                    let (old_w, new_w, front) = masks(&c, rel, hw);
                    if old_w > 0.05 {
                        old_n += 1;
                    }
                    if new_w > 0.05 {
                        new_n += 1;
                        if front < 0.05 {
                            inner_n += 1;
                        }
                    }
                    if new_w > 0.01 && rel.y > c.mouth_pos.y + 0.01 * sc {
                        bad_up += 1;
                    }
                    if new_w > 0.01 && rel.y < c.chin_y - 0.05 * sc {
                        bad_neck += 1;
                    }
                }
            }
            if std::env::var("SOF_JAW_DEBUG").is_ok() {
                eprintln!("{hero} cal: scale {:.3} front_z {:.3} mouth {:?} chin {:.3} eye_y {:.3} piv_z {:.3}",
                    c.face_scale, c.front_z, c.mouth_pos, c.chin_y, c.eye_y(), c.mouth_pos.z - 0.085 * sc);
                // Histogram of depth (z) for head-weighted verts in the lower-face band.
                let mut hist = std::collections::BTreeMap::new();
                for prim in cpu.primitives.iter().filter(|p| !p.default_hidden) {
                    let CpuVerts::Skinned(ref verts) = prim.vertices else { continue };
                    for v in verts {
                        let rel = Vec3::from(v.pos) - c.head_origin;
                        if rel.x.abs() < 0.03 * sc && rel.y < c.mouth_pos.y - 0.004 && rel.y > c.chin_y {
                            *hist.entry(((rel.z * 100.0).floor() as i32, prim.mat_name.clone(), prim.face_role as i32)).or_insert(0) += 1;
                        }
                    }
                }
                for ((z, m, r), n) in hist {
                    eprintln!("   z={:>5.2} {m} role{r}: {n}", z as f32 / 100.0);
                }
            }
            eprintln!("{hero}: old jaw verts {old_n}, new {new_n}, newly-carried inner {inner_n}, upper {bad_up}, neck {bad_neck}");
            assert_eq!(bad_up, 0, "{hero}: jaw must not move the upper face");
            assert_eq!(bad_neck, 0, "{hero}: jaw must not move the neck");
            assert!(new_n >= old_n, "{hero}: new jaw must cover at least the old lips/chin");
            assert!(inner_n > 0, "{hero}: the open jaw must carry the inner mouth");
            if hero == "vampirebat" {
                assert!(
                    cpu.primitives.iter().any(|p| p.mat_name == "mina_teeth" && p.face_role == FacePrimRole::MouthInner),
                    "vampirebat teeth must follow the jaw"
                );
            }
        }
    }
}

#[cfg(test)]
mod map_entities_tests {
    use super::*;

    /// The hideout entity layer must load with its skins and animations, and
    /// playing ALL animations at once must actually move the NPCs / props.
    #[test]
    fn hideout_entities_play_all_animations() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let p = root.join("assets/maps/dl_hideout/default_ents.glb");
        if !p.is_file() {
            return;
        }
        let mut cpu = load_cpu_scene(&p, 32, true).expect("load default_ents");
        assert!(cpu.animations.len() >= 10, "anims: {}", cpu.animations.len());
        assert!(!cpu.skins.is_empty());
        assert!(cpu.primitives.iter().any(|pr| pr.skin_idx.is_some()));
        let src = cpu.anim_source.take().expect("lazy anim source");
        for a in &mut cpu.animations {
            if let Some(idx) = a.gltf_anim_idx {
                if let Some((chs, dur)) = decode_anim_channels(&src, idx, a.duration) {
                    a.channels = Some(chs);
                    a.duration = dur;
                }
            }
        }
        let anims: Vec<&LoadedAnim> = cpu.animations.iter().filter(|a| a.channels.is_some()).collect();
        let rest = evaluate_nodes_raw(&cpu.nodes, &cpu.topo_order, None, 0.0, None, None, &[], None);
        let mut moving_at = |t: f32| {
            let posed = evaluate_nodes_raw(&cpu.nodes, &cpu.topo_order, None, t, None, None, &anims, None);
            rest.iter().zip(&posed).filter(|(a, b)| !a.abs_diff_eq(**b, 1e-3)).count()
        };
        let moved_a = moving_at(0.7);
        let moved_b = moving_at(1.9);
        eprintln!("default_ents: {} anims, nodes moved {moved_a} / {moved_b}", anims.len());
        assert!(moved_a > 20 && moved_b > 20, "entity animations must move many nodes");
    }
}


#[cfg(test)]
mod ik_real_skeleton_tests {
    use super::*;

    /// IK on a real Deadlock hero: every limb is found, and moving each
    /// hand / foot target 15 cm puts the joint exactly there.
    #[test]
    fn ik_moves_real_hero_limbs_onto_targets() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let glb = root.join("assets/heroes/pocket/pocket.glb");
        if !glb.is_file() {
            println!("pocket.glb not present, skipping");
            return;
        }
        let cpu = load_cpu_scene(&glb, 64, false).expect("load pocket");
        let limbs = ik::find_limbs(&cpu.node_by_name);
        let ids: Vec<&str> = limbs.iter().map(|l| l.id.as_str()).collect();
        assert!(ids.contains(&"arm_L") && ids.contains(&"arm_R") && ids.contains(&"leg_L") && ids.contains(&"leg_R"), "{ids:?}");

        let fk = evaluate_nodes_raw(&cpu.nodes, &cpu.topo_order, None, 0.0, None, None, &[], None);
        let mut tracks = ik::IkTracks::new();
        let mut want = Vec::new();
        for l in &limbs {
            let (a, b, c) = (fk[l.upper].w_axis.truncate(), fk[l.lower].w_axis.truncate(), fk[l.end].w_axis.truncate());
            // Pull the hand / foot 15 cm toward the upper joint so it stays reachable.
            let target = c + (a - c).normalize() * 0.15;
            want.push((l.end, target));
            tracks.insert(
                l.id.clone(),
                BTreeMap::from([(1, ik::IkKey { target: target.to_array(), pole: ik::default_pole(a, b, c).to_array(), blend: 1.0 })]),
            );
        }
        let posed = evaluate_nodes_raw(&cpu.nodes, &cpu.topo_order, None, 0.0, None, None, &[], Some((&limbs, &tracks, 1.0)));
        for (end, target) in want {
            let got = posed[end].w_axis.truncate();
            assert!((got - target).length() < 2e-3, "joint {} at {got:?}, wanted {target:?}", cpu.nodes[end].name);
        }
        // Bones outside the limbs are untouched.
        if let Some(&head) = cpu.node_by_name.get("head") {
            assert!((posed[head].w_axis - fk[head].w_axis).length() < 1e-5);
        }
    }
}

#[cfg(test)]
mod face_pieces_real_tests {
    use super::*;

    /// Shiv keeps teeth and eyes inside `shiv_head`; Pocket keeps its eyes in
    /// `pocket_head` with no eye bones. Both must come out as separate pieces.
    #[test]
    fn real_heads_split_into_teeth_and_eyes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let roles = |hero: &str, mat: &str| -> Option<Vec<FacePrimRole>> {
            let glb = root.join(format!("assets/heroes/{hero}/{hero}.glb"));
            if !glb.is_file() {
                return None;
            }
            let cpu = load_cpu_scene(&glb, 32, false).expect("load");
            Some(cpu.primitives.iter().filter(|p| p.mat_name == mat).map(|p| p.face_role).collect())
        };
        if let Some(r) = roles("shiv", "shiv_head") {
            assert!(r.contains(&FacePrimRole::Skin), "{r:?}");
            assert!(r.contains(&FacePrimRole::Eyeball), "{r:?}");
            assert!(r.contains(&FacePrimRole::MouthInner), "lower teeth ride the jaw: {r:?}");
            assert!(r.contains(&FacePrimRole::None), "upper teeth stay rigid: {r:?}");
        }
        if let Some(r) = roles("pocket", "pocket_head") {
            assert!(r.contains(&FacePrimRole::Skin) && r.contains(&FacePrimRole::Eyeball), "{r:?}");
        }
    }

    /// Diagnostic: face roles of every primitive that is not plain body/props.
    #[test]
    #[ignore]
    fn probe_face_roles() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut heroes: Vec<String> = std::fs::read_dir(root.join("assets/heroes"))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        heroes.sort();
        for hero in heroes {
            let glb = root.join(format!("assets/heroes/{hero}/{hero}.glb"));
            if !glb.is_file() {
                continue;
            }
            let cpu = load_cpu_scene(&glb, 32, false).expect("load");
            let mut line = Vec::new();
            for p in &cpu.primitives {
                if p.face_role == FacePrimRole::None && !p.mat_name.contains("teeth") && !p.mat_name.contains("eye") {
                    continue;
                }
                line.push(format!("{}[{:?} t{}]", p.mat_name, p.face_role, p.indices.len() / 3));
            }
            eprintln!("{hero:12} {}", line.join("  "));
        }
    }

    /// Diagnostic over real heroes: which pieces does each head mesh split into?
    #[test]
    #[ignore]
    fn probe_real_head_pieces() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for hero in std::env::var("SOF_PROBE_HEROES").map(|v| v.split(',').map(str::to_string).collect::<Vec<_>>()).unwrap_or_else(|_| ["pocket", "haze", "vampirebat", "chessmaster", "astro", "bebop", "necro", "shiv", "unicorn", "wraith"].iter().map(|s| s.to_string()).collect()) {
            let hero = hero.as_str();
            let glb = root.join(format!("assets/heroes/{hero}/{hero}.glb"));
            if !glb.is_file() {
                continue;
            }
            let cpu = load_cpu_scene(&glb, 32, false).expect("load");
            let Some(&head) = cpu.node_by_name.get("head") else { continue };
            let origin = cpu.static_world_mats[head].transform_point3(Vec3::ZERO);
            let eye = |n: &str| cpu.node_by_name.get(n).map(|&i| cpu.static_world_mats[i].transform_point3(Vec3::ZERO) - origin);
            let eyes = [eye("eye_0_L").or_else(|| eye("eye_L")), eye("eye_0_R").or_else(|| eye("eye_R"))];
            for p in &cpu.primitives {
                if p.face_role != FacePrimRole::Skin {
                    continue;
                }
                let CpuVerts::Skinned(ref v) = p.vertices else { continue };
                let pos: Vec<Vec3> = v.iter().map(|x| Vec3::from(x.pos) - origin).collect();
                let hj = cpu.skins[0].joints.iter().position(|&n| n == head).map(|x| x as f32).unwrap_or(-1.0);
                let hw: Vec<f32> = v
                    .iter()
                    .map(|x| (0..4).filter(|&k| (x.joints[k] - hj).abs() < 0.5).map(|k| x.weights[k]).sum())
                    .collect();
                let res = face_pieces::split_head(&pos, &p.indices, &hw, eyes);
                let summary: Vec<String> = res
                    .map(|ps| ps.iter().map(|g| format!("{:?}:{}", g.role, g.indices.len() / 3)).collect())
                    .unwrap_or_else(|| vec!["(one piece)".into()]);
                println!("{hero:12} {:28} eyes={} -> {}", p.mat_name, eyes.iter().flatten().count(), summary.join(" "));
            }
        }
    }
}

#[cfg(test)]
mod face_keys_real_tests {
    use super::*;

    /// Gather the head of a loaded hero (head-weighted skin-0 primitives) as a `HeadMesh`.
    fn head_keys(hero: &str) -> Option<(Vec<Vec3>, face_keys::FaceKeys)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let glb = root.join(format!("assets/heroes/{hero}/{hero}.glb"));
        if !glb.is_file() {
            return None;
        }
        let fs = face_keys::face_spec_for(&glb).expect("face spec");
        let spec = fs.rules;
        let cpu = load_cpu_scene(&glb, 32, false).expect("load");
        let head = *cpu.node_by_name.get("head")?;
        let origin = cpu.static_world_mats[head].transform_point3(Vec3::ZERO);
        let joints = &cpu.skins[0].joints;
        let hj = joints.iter().position(|&n| n == head)? as f32;
        let (mut pos, mut tris, mut bw, mut mat, mut bl, mut br) = (vec![], vec![], vec![], vec![], vec![], vec![]);
        for p in &cpu.primitives {
            let CpuVerts::Skinned(ref v) = p.vertices else { continue };
            if p.skin_idx != Some(0) || p.default_hidden {
                continue;
            }
            let head_share = v.iter().filter(|x| (0..4).any(|k| (x.joints[k] - hj).abs() < 0.5 && x.weights[k] > 0.3)).count();
            if head_share * 3 < v.len() {
                continue;
            }
            let base = pos.len() as u32;
            for x in v {
                pos.push(Vec3::from(x.pos));
                bw.push((0..4).filter(|&k| x.weights[k] > 0.0).map(|k| (cpu.nodes[joints[x.joints[k] as usize]].name.clone(), x.weights[k])).collect::<Vec<_>>());
                mat.push(p.mat_name.clone());
                let eye = p.face_role == FacePrimRole::Eyeball;
                bl.push(eye && x.pos[0] > 0.0);
                br.push(eye && x.pos[0] <= 0.0);
            }
            tris.extend(p.indices.iter().map(|i| i + base));
        }
        let mesh = face_keys::HeadMesh { pos: &pos, tris: &tris, bone_w: &bw, mat: &mat, ball: [&bl, &br], head: origin, bones: &Default::default(), morphs: &Default::default(), bag_side: &[] };
        let keys = face_keys::build_face_keys(&spec, &mesh, fs.painted)?;
        Some((pos.iter().map(|p| *p - origin).collect(), keys))
    }

    #[test]
    fn real_heroes_get_sane_arkit_keys() {
        for hero in ["haze", "vampirebat", "pocket", "shiv"] {
            let t0 = std::time::Instant::now();
            let Some((rel, keys)) = head_keys(hero) else { continue };
            let names: Vec<&str> = keys.iter().map(|(n, _)| n.as_str()).collect();
            let mut moving = 0;
            for (name, d) in &keys {
                let mut max = 0.0_f32;
                for v in d {
                    assert!(v.iter().all(|c| c.is_finite()), "{hero} {name}: NaN");
                    max = max.max(Vec3::from(*v).length());
                }
                assert!(max < 0.06, "{hero} {name}: moves {max} m");
                if max > 1e-4 {
                    moving += 1;
                }
            }
            // jawOpen moves the chin / lower lip down; blink moves the upper lid down.
            let get = |n: &str| keys.iter().find(|(k, _)| k == n).map(|(_, d)| d);
            let jaw = get("jawOpen").expect("jawOpen");
            let down: f32 = jaw.iter().zip(&rel).filter(|(_, p)| p.y < 0.0 && p.z > 0.05).map(|(d, _)| d[1].min(0.0)).sum();
            println!("{hero}: {} keys ({moving} moving) in {:.2}s, jaw down sum {down:.3}", names.len(), t0.elapsed().as_secs_f32());
            assert!(down < -0.01, "{hero}: jawOpen should pull the lower face down");
            assert!(moving >= 30, "{hero}: only {moving} keys move");
            if let Some(blink) = get("eyeBlinkLeft") {
                let lid: f32 = blink.iter().map(|d| d[1].min(0.0)).sum();
                println!("{hero}: blink down sum {lid:.4}");
            }
        }
    }
}

#[cfg(test)]
mod face_keys_dump {
    use super::*;

    /// Diagnostic (ignored): write head vertices (front view) for a few keys to $SOF_FACE_DUMP.
    #[test]
    #[ignore]
    fn dump_face_keys() {
        let Ok(out) = std::env::var("SOF_FACE_DUMP") else { return };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for hero in ["vampirebat", "shiv", "pocket", "haze"] {
            let glb = root.join(format!("assets/heroes/{hero}/{hero}.glb"));
            let Ok(cpu) = load_cpu_scene(&glb, 32, false) else { continue };
            let head = cpu.node_by_name["head"];
            let o = cpu.static_world_mats[head].transform_point3(Vec3::ZERO);
            let mut txt = String::new();
            for (pose, keys) in [
                ("neutral", vec![]),
                ("jawOpen", vec!["jawOpen"]),
                ("blinkL", vec!["eyeBlinkLeft"]),
                ("smile", vec!["mouthSmileLeft", "mouthSmileRight"]),
            ] {
                let ids: Vec<u16> = keys.iter().filter_map(|k| cpu.face_key_names.iter().position(|n| n == k)).map(|i| i as u16).collect();
                for p in &cpu.primitives {
                    let CpuVerts::Skinned(ref v) = p.vertices else { continue };
                    if p.face_morph.is_empty() {
                        continue;
                    }
                    for (vi, x) in v.iter().enumerate() {
                        let mut q = Vec3::from(x.pos) - o;
                        for (k, d) in &p.face_morph {
                            if ids.contains(k) {
                                q += Vec3::from(d[vi]);
                            }
                        }
                        txt.push_str(&format!("{pose},{},{:.5},{:.5},{:.5}\n", p.face_role as i32, q.x, q.y, q.z));
                    }
                }
            }
            std::fs::write(format!("{out}/{hero}.csv"), txt).unwrap();
            println!("{hero}: keys {}", cpu.face_key_names.len());
        }
    }
}

/// The mesh fragment shader with the game lighting functions spliced in.
fn mesh_fs_source() -> String {
    MESH_FS.replacen(
        "out vec4 frag_color;\n",
        &format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\nout vec4 frag_color;\n",
            albedo_fx::ALBEDO_FX_GLSL,
            game_parallax::GAME_PARALLAX_GLSL,
            game_lighting::GAME_VIGNETTE_GLSL,
            game_sky::GAME_SKY_GLSL,
            game_lighting::GAME_LIGHTING_GLSL,
            game_reflections::GAME_REFLECTIONS_GLSL,
            game_shadows::GAME_SHADOWS_GLSL,
            game_fog::GAME_FOG_GLSL
        ),
        1,
    )
}
