//! Source 2 map environment & `dl_hideout` Lobby rendering helpers:
//! lobby framing, baked lightmap UV detection, VMAT material recipes, cubemap skybox
//! face orientation, atmospheric fog, and companion `.map_fx.json` light/particle loading.

use super::*;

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
pub(super) fn frame_camera_on_hideout_matrix(vp: &mut ViewportSettings, model_mat: Mat4, use_editor_channels: bool) {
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

#[derive(Clone, Copy)]
pub(super) struct MapFog {
    pub(super) color: [f32; 3],
    pub(super) start_m: f32,
    pub(super) end_m: f32,
    pub(super) max_density: f32,
}


#[derive(Clone)]
pub(super) struct MapMatRecipe {
    pub(super) is_glass: bool,
    pub(super) is_npr: bool,
    pub(super) vertex_color_strength: f32,
    pub(super) world_overlay_img_idx: Option<usize>,
    pub(super) world_overlay_tiling: f32,
    pub(super) emissive_overlay_img_idx: Option<usize>,
    pub(super) emissive_overlay_tint: [f32; 3],
    pub(super) layer2_img_idx: Option<usize>,
    /// Additive unlit card (`F_ADDITIVE_BLEND`): drawn with ONE/ONE blending.
    pub(super) additive: bool,
    /// `g_flUnlitAdditiveScale1` brightness multiplier for additive cards.
    pub(super) unlit_scale: f32,
    /// environment_parallax_layered shade and room layers.
    pub(super) parallax: Option<super::game_parallax::ParallaxCpu>,
    /// Layer 1 roughness and metalness remap: (contrast, offset) each, saturate(x * c + o).
    pub(super) layer_cb: Option<[f32; 4]>,
}

/// Source 2 shader of a Source2Viewer-exported material (`extras.vmat.ShaderName`), lowercase.
/// `g_flSelfIllumAlbedoFactor1` of a self-illuminated (`F_SELF_ILLUM`) Source 2
/// material, from the `.vmat` Source2Viewer stores in the glTF extras; 0 otherwise.
pub(super) fn vmat_self_illum_albedo(mat: &gltf::Material<'_>) -> f32 {
    let Some(raw) = mat.extras().as_ref() else {
        return 0.0;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw.get()) else {
        return 0.0;
    };
    let vmat = &v["vmat"];
    if vmat["IntParams"]["F_SELF_ILLUM"].as_i64().unwrap_or(0) == 0 {
        return 0.0;
    }
    vmat["FloatParams"]["g_flSelfIllumAlbedoFactor1"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32
}

pub(super) fn vmat_shader(mat: &gltf::Material<'_>) -> String {
    #[derive(serde::Deserialize)]
    struct Vmat {
        #[serde(rename = "ShaderName", default)]
        shader: String,
    }
    #[derive(serde::Deserialize)]
    struct Extras {
        vmat: Option<Vmat>,
    }
    mat.extras()
        .as_ref()
        .and_then(|raw| serde_json::from_str::<Extras>(raw.get()).ok())
        .and_then(|e| e.vmat)
        .map(|v| v.shader.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The lightmap UVs of a map primitive. Source2Viewer 21 writes them as the last
/// TEXCOORD of a primitive with two or more, except where the extra UV set is not
/// a lightmap one: `generic.vfx`, and `environment_blend.vfx` with fewer than three
/// sets (its second set is the blend / overlay UV). Same rule as deadlockrigs'
/// tools/map_rebatch.py.
pub(super) fn find_lightmap_uv_view<'a>(
    prim: &gltf::Primitive<'_>,
    src: &'a LazyAnimSource,
    shader: &str,
) -> Option<AccView<'a>> {
    let sets = (0..8).take_while(|&i| prim.get(&gltf::Semantic::TexCoords(i)).is_some()).count() as u32;
    if sets < 2 || shader == "generic.vfx" || (shader == "environment_blend.vfx" && sets < 3) {
        return None;
    }
    let acc = prim.get(&gltf::Semantic::TexCoords(sets - 1))?;
    let view = AccView::from_accessor(acc, src, 2)?;
    if view.count == 0 {
        return None;
    }
    let step = (view.count / 12).max(1);
    let mut any_non_zero = false;
    for i in (0..view.count).step_by(step) {
        let [u, v] = view.read_vec2(i);
        if !u.is_finite() || !v.is_finite() || u < -0.02 || u > 1.02 || v < -0.02 || v > 1.02 {
            return None;
        }
        if u > 0.001 || v > 0.001 {
            any_non_zero = true;
        }
    }
    if any_non_zero {
        Some(view)
    } else {
        None
    }
}

pub(super) fn load_map_material_recipes(
    path: &Path,
    queue_sidecar: &mut impl FnMut(PathBuf, u32) -> Option<usize>,
) -> HashMap<String, MapMatRecipe> {
    let mut out = HashMap::new();
    let base_dir = path.parent().unwrap_or(Path::new("."));
    let mut candidates = Vec::new();
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        candidates.push(path.with_file_name(format!("{}.map_materials.json", stem)));
    }
    candidates.push(path.with_file_name("map_materials.json"));

    for rp in candidates {
        let Ok(txt) = std::fs::read_to_string(&rp) else {
            continue;
        };
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&txt) else {
            continue;
        };
        for (name, val) in map {
            let is_glass = val.get("is_glass").and_then(|v| v.as_bool()).unwrap_or(false);
            let is_npr = val.get("is_npr").and_then(|v| v.as_bool()).unwrap_or(false);
            let vertex_color_strength = val
                .get("vertex_color_strength")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0) as f32;
            let world_overlay_img_idx = val
                .get("world_overlay_tex")
                .and_then(|v| v.as_str())
                .and_then(|rel| queue_sidecar(base_dir.join(rel), 1024));
            let world_overlay_tiling = val
                .get("world_overlay_tiling")
                .and_then(|v| v.as_f64())
                .unwrap_or(16.0) as f32;
            let emissive_overlay_img_idx = val
                .get("emissive_overlay_tex")
                .and_then(|v| v.as_str())
                .and_then(|rel| queue_sidecar(base_dir.join(rel), 1024));
            let emissive_overlay_tint = val
                .get("emissive_overlay_tint")
                .and_then(|v| v.as_array())
                .filter(|a| a.len() >= 3)
                .map(|a| [
                    a[0].as_f64().unwrap_or(1.0) as f32,
                    a[1].as_f64().unwrap_or(0.8) as f32,
                    a[2].as_f64().unwrap_or(0.65) as f32,
                ])
                .unwrap_or([1.0, 0.8, 0.65]);
            let layer2_img_idx = val
                .get("layer2_tex")
                .and_then(|v| v.as_str())
                .and_then(|rel| queue_sidecar(base_dir.join(rel), 1024));
            out.insert(
                name.to_ascii_lowercase(),
                MapMatRecipe {
                    is_glass,
                    is_npr,
                    vertex_color_strength,
                    world_overlay_img_idx,
                    world_overlay_tiling,
                    emissive_overlay_img_idx,
                    emissive_overlay_tint,
                    layer2_img_idx,
                    additive: val.get("additive").and_then(|v| v.as_bool()).unwrap_or(false),
                    unlit_scale: val.get("unlit_scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                    parallax: super::game_parallax::from_recipe(&val, base_dir, queue_sidecar),
                    layer_cb: val.get("layer_cb").and_then(|v| serde_json::from_value(v.clone()).ok()),
                },
            );
        }
        break;
    }
    out
}

/// Distance haze matching the sky: average colour of the four side faces,
/// starting past interior distances (40 m) and saturating far away.
pub(super) fn sky_haze_fog(faces: &[CpuTexture; 6]) -> MapFog {
    let mut sum = [0.0_f64; 3];
    let mut n = 0.0_f64;
    for idx in [0usize, 1, 4, 5] {
        for px in faces[idx].rgba.chunks_exact(4).step_by(7) {
            for c in 0..3 {
                sum[c] += px[c] as f64 / 255.0;
            }
            n += 1.0;
        }
    }
    let avg = if n > 0.0 {
        [(sum[0] / n) as f32, (sum[1] / n) as f32, (sum[2] / n) as f32]
    } else {
        [0.2, 0.22, 0.32]
    };
    MapFog {
        color: [avg[0] * 1.15, avg[1] * 1.15, avg[2] * 1.2],
        start_m: 40.0,
        end_m: 900.0,
        max_density: 0.45,
    }
}

pub(super) fn load_skybox_faces(base_dir: &Path) -> Option<Box<[CpuTexture; 6]>> {
    // OpenGL cubemap target order [+X, -X, +Y, -Y, +Z, -Z] aligned to verified Source 2 face edges.
    let specs: [(&str, u16); 6] = [
        ("skybox_rt.png", 90),
        ("skybox_lf.png", 270),
        ("skybox_up.png", 0),
        ("skybox_dn.png", 180),
        ("skybox_ft.png", 0),
        ("skybox_bk.png", 180),
    ];
    let mut loaded: Vec<CpuTexture> = Vec::with_capacity(6);
    for (i, (fname, rot_deg)) in specs.iter().enumerate() {
        let p = base_dir.join(fname);
        if !p.is_file() {
            return None;
        }
        let im = image::open(&p).ok()?;
        let rotated = match *rot_deg {
            90 => image::DynamicImage::ImageRgba8(image::imageops::rotate90(&im.to_rgba8())),
            180 => image::DynamicImage::ImageRgba8(image::imageops::rotate180(&im.to_rgba8())),
            270 => image::DynamicImage::ImageRgba8(image::imageops::rotate270(&im.to_rgba8())),
            _ => im,
        };
        let rgba = rotated.to_rgba8();
        let (w, h) = rgba.dimensions();
        loaded.push(CpuTexture {
            img_idx: i,
            w,
            h,
            rgba: rgba.into_raw(),
        });
    }
    loaded.try_into().ok().map(Box::new)
}

pub(super) fn make_map_point_light(name: &str, pos: [f32; 3], color: [f32; 3], intensity: f32, range: f32) -> SceneLight {
    SceneLight {
        cast_shadows: false,
        spot: None,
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

pub(super) fn make_map_emitter(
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
        size: 1.0,
    }
}

/// Curated programmatic lighting & atmospheric particles for the `dl_hideout` Lobby
/// (matched to the Fortune Teller table, fireplace, ritual candles, and atrium skylight
/// coordinates in Y-up glTF meters). Pure numeric descriptors with zero Valve assets.
pub(super) fn build_hideout_lobby_fx() -> (Vec<SceneLight>, Vec<ParticleEmitter>) {
    let lights = vec![
        // Deep stormy skylight / moon fill from the atrium glass ceiling (shadowed by roofs)
        SceneLight {
            cast_shadows: false,
            spot: None,
            name: "Hideout Skylight".to_string(),
            kind: LightKind::Sun,
            enabled: true,
            color: [0.46, 0.62, 0.92],
            intensity: 0.72,
            pos: [-155.0, 5.0, 296.0],
            azimuth_deg: 24.0,
            elevation_deg: 58.0,
            range: 40.0,
        },
        make_map_point_light("Fortune Crystal Ball", [-154.64, -7.25, 285.15], [0.20, 0.92, 0.56], 0.72, 3.4),
        make_map_point_light("Fortune Table Warm Fill", [-154.62, -5.20, 285.60], [0.96, 0.78, 0.54], 0.55, 8.5),
        make_map_point_light("Fireplace Fire", [-135.40, -6.40, 285.75], [1.0, 0.52, 0.16], 1.35, 10.5),
        make_map_point_light("Fireplace Hearth Candles", [-135.60, -5.94, 298.50], [1.0, 0.62, 0.24], 0.90, 7.5),
        make_map_point_light("Atrium Warm Chandelier", [-154.59, -1.80, 298.59], [0.98, 0.74, 0.44], 1.15, 14.5),
        make_map_point_light("Atrium Moon Fill", [-154.94, 4.20, 305.00], [0.48, 0.70, 0.96], 0.65, 18.0),
        make_map_point_light("News Sconce", [-161.29, -6.50, 298.14], [1.0, 0.70, 0.42], 0.85, 9.5),
        make_map_point_light("Archway Candle L", [-162.26, -6.10, 279.81], [1.0, 0.66, 0.30], 0.72, 5.5),
        make_map_point_light("Archway Candle R", [-146.81, -6.10, 279.76], [1.0, 0.66, 0.32], 0.72, 5.5),
        make_map_point_light("Sofa Warm Lamp", [-141.00, -3.50, 293.00], [0.98, 0.76, 0.50], 0.95, 11.5),
        make_map_point_light("West Corridor Lantern", [-176.30, -5.30, 291.00], [0.96, 0.68, 0.42], 0.90, 11.5),
        make_map_point_light("Watch Wing Warm Key", [-142.85, -6.20, 310.99], [0.98, 0.82, 0.66], 0.95, 12.0),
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

pub(super) fn extract_map_lights_and_particles(
    path: &Path,
    doc: &Gltf,
    world_mats: &[Mat4],
) -> (Vec<SceneLight>, Vec<ParticleEmitter>, Option<MapFog>) {
    let mut lights = Vec::new();
    let mut particles = Vec::new();
    let mut map_fog: Option<MapFog> = None;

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
                        let spot = item.get("spot").and_then(|sp| {
                            let d = sp.get("dir")?.as_array()?;
                            if d.len() < 3 {
                                return None;
                            }
                            Some(SpotCone {
                                dir: [
                                    d[0].as_f64()? as f32,
                                    d[1].as_f64()? as f32,
                                    d[2].as_f64()? as f32,
                                ],
                                inner_deg: sp.get("inner_deg").and_then(|v| v.as_f64()).unwrap_or(30.0) as f32,
                                outer_deg: sp.get("outer_deg").and_then(|v| v.as_f64()).unwrap_or(45.0) as f32,
                            })
                        });
                        let (azimuth_deg, elevation_deg) = if dir.length_squared() > 1e-6 {
                            (dir.x.atan2(dir.z).to_degrees(), dir.y.clamp(-1.0, 1.0).asin().to_degrees())
                        } else {
                            (35.0, 50.0)
                        };
                        lights.push(SceneLight {
                            cast_shadows: false,
                            spot,
                            name: format!("{} {}", name, idx + 1),
                            kind,
                            enabled: true,
                            color,
                            intensity: intensity.clamp(0.02, 6.0),
                            pos,
                            azimuth_deg,
                            elevation_deg,
                            range: range.clamp(1.0, 600.0),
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
                if let Some(fval) = val.get("fog") {
                    let fcol = fval
                        .get("color")
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| [
                            a[0].as_f64().unwrap_or(0.05) as f32,
                            a[1].as_f64().unwrap_or(0.07) as f32,
                            a[2].as_f64().unwrap_or(0.11) as f32,
                        ])
                        .unwrap_or([0.05, 0.07, 0.11]);
                    map_fog = Some(MapFog {
                        color: fcol,
                        start_m: fval.get("start_m").and_then(|v| v.as_f64()).unwrap_or(18.0) as f32,
                        end_m: fval.get("end_m").and_then(|v| v.as_f64()).unwrap_or(120.0) as f32,
                        max_density: fval.get("max_density").and_then(|v| v.as_f64()).unwrap_or(0.35) as f32,
                    });
                }
                break;
            }
        }
    }

    // 2. For `dl_hideout` without a companion `.map_fx.json`, supply our curated Lobby lighting & FX.
    // Only the map itself (not props extracted next to it), and only without baked game
    // lighting: game-lit maps light themselves, and these positions are guesses. Companion
    // layers named after the map (`dl_hideout.particle_models.glb`) are not the map.
    let is_map_itself = path
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| !s.contains('.') && s.to_ascii_lowercase().contains("dl_hideout"));
    if is_map_itself && !has_companion_lights && super::game_lighting::lighting_json(path).is_none() {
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
                        cast_shadows: false,
                        spot: None,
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

    (lights, particles, map_fog)
}
