# SourceOpenFilm — Human Architecture Guide

Welcome to the **SourceOpenFilm** codebase! This document explains how the project is organized so you can quickly find where any feature lives without hunting through giant files.

---

## 1. High-Level Data Flow

```text
Steam Deadlock (.vpk)
   │  (one-time read-only copy — Steam folder is NEVER modified)
   ▼
vpk_mirror/
   │  Source2Viewer-CLI + scripts/extract/{extract_vpk.py, parse_vpcf.py}
   ▼
assets/{heroes, props, maps, particles}/   (git-ignored local workspace)
   │   • .glb / .gltf meshes, skeletons, animations & normal/ORM/albedo PNGs
   │   • Map sidecars: lightmap_irradiance.png, lightmap_shadows.png, skybox_*.png,
   │                   *.map_fx.json (lights, fog, particles), *.map_materials.json
   │   • Particle sidecars: *.vpcf.json + extracted sprite PNGs
   ▼
studio/ (Rust + eframe/egui + OpenGL 3.3)
   ├── Viewer     → Browse library & VPKs with live 3D / VFX preview
   ├── Editor     → Multi-channel scene staging, Shaders, VFX, Camera/Light/Pose timeline
   ├── Animator   → 13-pin Facial Editor, Body Pose sliders & Dope-Sheet timeline (.sofanim.json)
   ├── Composition→ Textures: isolated 3D texture painting & per-hero texture library
   │               Backgrounds: drag & drop props onto a map → merged props .glb (scenes/backgrounds/)
   ├── Color      → DaVinci-style grading of the finished Editor shot (never edits the timeline)
   └── Export     → Direct OpenGL + ffmpeg video/image capture OR headless Blender Cycles baking
```

---

## 2. Rust Studio Layout (`studio/src/`)

The Rust application is split by domain so every file stays focused (~300–1,780 lines max):

### Application Shell & Pipelines (`main.rs` + `app/`)

- **`main.rs`** — Crate entrypoint (`fn main`), `PathsConfig`, `SharedState`, and `StudioApp` struct definition.
- **`app/workspace_shell.rs`** — Frame loop, background task polling, and active workspace routing.
- **`app/menu_bar.rs`** — Top menu bar (File / Edit / Load / View / Render / Settings / Help), global shortcuts (Ctrl+N/O/S, Ctrl+1…6, F1/F5/F11), the bottom DaVinci-style page switcher and the status bar.
- **`app/editor_page.rs`** — Source Filmmaker style Editor layout built with `show_inside` panels: icon tool rail → resizable tool panel → resizable timeline under the viewport → viewport; `handle_editor_action` runs every `EditorAction`.
- **`app/viewer_ui.rs`** — Asset Library browser, filterable VPK Explorer (Heroes, Maps, Props, Particles, Materials) with right-hand live 3D/particle preview, Sources tab, and first-launch VPK Clone Gate.
- **`app/viewport_panels.rs`** — Interactive 3D viewport wrappers: orbit/pan/zoom, Editor direct 3D model gizmos (`app/transform_gizmo.rs`: X/Y/Z arrows, rotation rings and a free-move centre on the active model in *Move Model* mode, rotation rings on the selected bone (Editor and Animator), arrows on the selected point light; `Alt + Drag`, *Place at Camera*), Animator 13-pin facial handles & joint gizmos, and dedicated 3D Paint viewport.
- **`app/vpk_pipeline.rs`** — Background threads invoking `extract_vpk.py`, `parse_vpcf.py`, read-only VPK cloning into `vpk_mirror/`, and headless Blender scene generation/Cycles RT snapshots.
- **`app/export_pipeline.rs`** — Export page UI, frame-accurate OpenGL FBO capture queue piped into `ffmpeg` (`MP4`/`WebM`/`MOV`/`PNG`/`JPG`), and `.sofedit.json` project save/load/autosave.
- **`app/settings_ui.rs`** — Tool path configuration (`config/paths.json`), GitHub Release/Beta Auto-Updater, Patch Notes, and Studio Theme picker.
- **`app/system_tools.rs`** — Cross-platform binary detection (`Source2Viewer-CLI`, `Blender`, `ffmpeg`, `python3`) and safe path helpers.

---

### Real-Time OpenGL 3.3 3D Engine (`viewport3d/`)

- **`viewport3d/mod.rs`** — Public engine types (`ViewportSettings`, `RenderMode`, `DeadlockStyle`, `MaterialOverride`, `SceneLight`), internal CPU/GPU scene structs, `ViewportRenderer` constructors/queries, and unit tests.
- **`viewport3d/render_pass.rs`** — `paint_internal`: executes each frame in order:
  1. Seamless cubemap **Skybox** pass (`SKYBOX_VS`/`SKYBOX_FS`)
  2. `1536x1536` directional **Shadow Map** depth pass (`SHADOW_FS`)
  3. **3D Map Environment** two-pass draw (opaque world first, translucent `F_GLASS` windows second)
  4. **Multi-Channel Models** two-pass draw (stylized Deadlock NPR heroes & props)
  5. **3D Billboards & Overlays** (particles, skeleton bones, light gizmos) + Post-FX composite
  - Deadlock mode heroes follow the `F_USE_NPR_LIGHTING` branch of `pbr.vfx` (decompiled read-only with `Source2Viewer-CLI --shader_combo` on a hero `.vmat_c`); the game's NPR globals are runtime values, so `DeadlockStyle` exposes them as sliders. Tonemapping uses the `CToneMappingLayer` curve of `postprocessing/basepostprocess_deadlock.vpost` (AgX kept as a toggle); SSAO runs in `POST_QUAD_FS` from the depth buffer.
  - Each model can carry `<model>.npr_materials.json` (written by `extract_vpk.py` on extraction, or `extract_vpk.py refresh-npr <glb>`): per-material `TextureNprTramsissiveColor1`, `g_vAlbedoContrastSaturationBrightness1`, `TextureRimLightMask1` and `F_SOLID_COLOR_OUTLINE` / `g_vSolidOutlineTint`, read from the hero `.vmat_c` files. `npr_material.rs` loads it and the values reach the shader per primitive (`u_npr0..2`).
- **`viewport3d/hideout_env.rs`** — Everything specific to Source 2 map environments and the **`dl_hideout` Lobby**:
  - Canonical lobby coordinates (`HIDEOUT_LOBBY_LOCAL`), camera framing, and environment origin alignment.
  - Companion `<map>.map_materials.json` loader (`F_GLASS`, `F_USE_NPR_LIGHTING`, `g_fVertexColorStrength1`, world brick/stone overlays, and skyscraper lit-window emissive layers).
  - Normalized `[0..1]` baked lightmap UV verification (`TEXCOORD_2` / `TEXCOORD_1`), 6-face Source 2 → OpenGL cubemap orientation, `.map_fx.json` lights/fog/particles, and curated Hideout fallback FX.
- **`viewport3d/game_lighting.rs`** — Game lighting for maps that have a `<map>.map_lighting.json` (written by `scripts/extract/map_lighting.py`, after the deadlockrigs map pipeline): the HDR SH2 lightmap (DC EXR + packed band PNG), light probe volumes (ambient-cube atlas, unit 14), the lights the game draws at runtime (stationary/dynamic omni, barn and sun, with baked shadow channels), the game's exposure and filmic curve, and `env_gradient_fog` / `env_cubemap_fog` (towards the mipmapped skybox, unit 15). Big textures are downsampled once into `lighting/cache/*.sofl`. When present, the map's legacy `.map_fx.json` lights and the copied map lights in the Lights list are not used. `SOF_GAME_DEBUG=1..4` shows irradiance / lightmap UVs / probes / albedo; `SOF_NO_FOG` turns the fog off.
- **`viewport3d/game_fog.rs`** — The map's volumetric fog (`env_volumetric_fog_controller` + volumes), ray-marched per pixel: density from the fog volumes, in-scatter from the baked fog irradiance volume (unit 11) plus the lights with fog enabled. Applied with the other fogs in `game_finish`.
- **`viewport3d/game_sky.rs`** — env_sky's HDR SkyTexture (`lighting/sky.exr`, written by `map_lighting.py`) as an equirect on unit 15: the skybox draws it with the game's exposure, filmic curve and vignette, and env_cubemap_fog fades to it in linear light. Also holds `game_tonemap`.
- **`viewport3d/game_parallax.rs`** — `environment_parallax_layered` windows (the Hideout's backdrop city, shop and apartment glass): the facade/glass mask, a shade layer and a room layer moved back along the view ray (`g_flLayer2Offset`/`3Offset`, clamped by the view angle limit), each layer's alpha its glow. Layer 2 uses the emissive overlay slot (unit 9), layer 3 unit 17, the packed masks unit 18. The extractor (`scripts/extract/map_parallax.py`) writes the `parallax` recipe; layers on the second UV set read `StaticVertex::uv2` (TEXCOORD_1, location 7).
- **`viewport3d/game_reflections.rs`** — the map's box projected cubemap reflections (after deadlockrigs `map_reflections.py`): `scripts/extract/map_lighting.py` decodes `env_cubemap_array` into equirect slices (`lighting/cubemaps/slice_NN.exr`) and lists each env map's frame, box, edge fade and priority under `env_maps`. The shader blends them by edge fade in priority order along the dominant reflection direction, blurs by sqrt(roughness) (texture array mips, unit 19; per-cubemap rows on unit 20), reflects the lightmap instead on rough lightmapped surfaces, and normalizes by the diffuse luminance over the cubemap's L1 luminance harmonic. Material roughness/metalness go through `g_vLayer{Roughness,Metalness}ContrastBrightness1` (`layer_cb` recipe, `u_layer_cb`).
- **`viewport3d/game_particles.rs`** — the map's `info_particle_system` effects. `scripts/extract/map_particles.py` (run by the map extraction after `map_lighting.py`) simulates each effect with the vendored Deadlock Bridge core (`scripts/extract/vendor/deadlock_bridge`, GPL-3.0-or-later via deadlockrigs), bakes a seamless loop at 30 steps/s from 6 s in, and writes every card or rope segment as a quad whose vertices carry the spritecard UVs (layer transform, sheet frame and next frame) and the game's particle lighting (probe ambient cube + realtime lights, self-illum/diffuse). The studio turns the cards to the camera (spritecard base axes, roll, yaw; ropes across their direction) and shades them with a program built from `MESH_FS` with its `main()` replaced, so fog, vignette and the filmic curve are the meshes' own. Light renderers become omni lights added to the map's runtime lights. Model renderers are exported separately (`scripts/extract/map_particle_models.py`): each model through Source2Viewer-CLI, merged into `<map>.particle_models.glb` under a node with the particle's matrix, tint and alpha folded into its materials, keeping one animation (idle/float); `app/map_setup.rs` makes that glb the game-lit map's entity layer (an editor channel locked to the map, animated, lit by the map). Sprites honour the renderer's size bounds (radius per unit of view depth clamped to min/max, faded between the start/end fade sizes); materials with depth feathering fade against a blit copy of the scene depth (soft particles); alpha-blended cards are sorted back to front every frame (per draw, then per quad). Colour-lookup layers (a 1D ramp indexed by the gamma-space luminance of the layers below, e.g. the fireplace fire's colour) are drawn too. Not drawn yet: projected renderers, UV-distortion layers.
- **`viewport3d/game_shadows.rs`** — One perspective shadow map (unit 16) for the dynamic, shadow casting barn light that matters at the camera (Hideout's moonlight), used by surfaces and by the volumetric fog's light in-scatter.
- **`viewport3d/albedo_fx.rs`** — `g_vAlbedoContrastSaturationBrightness1` / `g_vColorTint1` from the glTF `extras.vmat`, applied per primitive in the mesh shader.
- Debug env vars for game-lit maps: `SOF_GAME_DEBUG` (1–18 isolate terms), `SOF_NO_FOG`, `SOF_NO_VFOG`, `SOF_NO_VIGNETTE`, `SOF_NO_GAME_LIGHTS`, `SOF_GAME_LIGHT_ONLY=<i>`, `SOF_NO_GAME_SHADOWS`, `SOF_VFOG_SCALE`, `SOF_VFOG_LIGHT`, `SOF_POST_OFF`, `SOF_SKIP`, `SOF_LIGHT_DEBUG`; dev shots: `SOF_SHOT_FOV`, `SOF_SHOT_CUSTOM_LIGHTS`.
- **`app/dev_shot.rs`** — Dev harness: `SOF_SHOT=<dir>` opens the Editor on a map (`SOF_SHOT_MAP`), renders fixed cameras (`SOF_SHOT_CAMS="name:tx,ty,tz,yaw,pitch,dist;..."`, width `SOF_SHOT_W`) to PNGs and quits. Used to compare map looks with reference screenshots.
- **`viewport3d/shaders.rs`** — All GLSL 330 core shader sources (`MESH_VS`, `MESH_FS`, `SKYBOX_VS`, `SKYBOX_FS`, `SHADOW_FS`, `PICK_FS`, `PARTICLE_VS/FS`, `POST_QUAD_FS`).
- **`viewport3d/gltf_loader.rs`** — Zero-copy `AccView` glTF/GLB reader (avoids multi-GB allocations on large city maps), automatic static map material batching, and bounded multithreaded texture decoding.
- **`viewport3d/gpu_upload.rs`** — OpenGL VAO/VBO/EBO creation, mipmapped RGBA textures, seamless cubemaps, and GLSL program linking.
- **`viewport3d/fbo_uniforms.rs`** — Async background-to-GL upload queue, FBO resizing, and material/light/lightmap/fog uniform binding.
- **`viewport3d/facial_rig.rs`** — 13-pin anatomical facial calibration, `FacialPose` math, Character-Space bone basis helpers, and `.sofanim.json` data structures.
- **`viewport3d/skeletal_anim.rs`** — Iterative topological bone evaluation, lazy glTF animation channel decoding, custom `.sofanim` baking, and RGBA32F joint-matrix texture uploads.
- **`viewport3d/particles.rs`** — `ParticleEmitter`, compound multi-layer `.vpcf.json` asset parser, local VFX scanner, and deterministic billboard simulation.
- **`app/asset_library.rs`** — Editor *Library* tab: video-editor style card grid with thumbnails. Model thumbnails are rendered by a dedicated offscreen `ViewportRenderer` (`pump` from a 1×1 paint callback, one job at a time) and cached in `assets/_thumbs/`; maps are captured from the Editor view the first time they load (skybox until then); saved backgrounds get `thumb.png` when saved in the builder. Cards are `dnd_drag_source`s; dropping on the Editor viewport applies them at the ground hit point.
- **`app/skin_import.rs`** — Custom hero skins (mods installed with Deadlock Mod Manager or by hand into `game/citadel/addons/`). *Import skin…* in the Characters library picks a mod `.vpk` or `.zip` and runs `extract_vpk.py extract-skin` in the background. The script copies the mod into `assets/_mods/<skin>/`, which is the only read of the user's file, and finds the base hero models the mod changes. When the mod ships the model, it is exported straight from the mod package, with base files resolving through `--game`. When the mod only has materials or textures, the mod files and the base model are packed into an overlay VPK (`--vpk_create`) first. Output goes to `assets/heroes/<hero>/skins/<skin>/<hero>.glb`, plus `skin.json` and NPR materials read from the mod first. The glb keeps the hero's stem, so the face rig and NPR sidecars still match. `skin_of` / `model_card_label` give the "hero · skin" label and SKIN badge, and the VPK Explorer never mistakes a skin for the base model.
- **`editor/texture_looks.rs`**: each Editor channel can wear its own look. *Skin* swaps the channel's `.glb` for the base model or one of the hero's imported skins (`EditorAction::SwapModel`, which keeps clips, poses and transform). *Textures* picks the game textures, the Composition draft (`custom/*.png`) or a saved preset (`custom/library/<slug>/`). The choice is stored as `texture_look` (saved in `.sofedit.json`) and resolved into `texture_table`, which reaches the renderer as `ChannelRenderState::tex_overrides`. The renderer's override cache is keyed by image path (`refresh_override_cache` / `override_tex`), so two copies of a hero can wear different looks; a channel's look wins over the global Composition/Viewer table. In the Library, each saved preset is also a Characters card ("hero · preset", badge TEX) that adds the model already wearing that look.
- **`audio/` + `app/audio_browser.rs` + `editor/audio_track.rs`**: game sounds and Editor audio. `audio/catalog.rs` lists every `sounds/**.vsnd_c` of the base clone once with Source2Viewer-CLI and caches the list in `assets/_raw/sound_index.txt`, keyed by the VPK's mtime. It classifies each entry (dialogue `sounds/vo/<codename>/`, abilities, weapons, music…) and names heroes from `data/deadlockrigs/heroes.json` codenames. A sound is extracted when first used: `--vpk_filepath <path> -d` dumps the original mp3 / wav into a staging folder, which is then moved to `assets/sounds/<path under sounds/>`. Reads pass `--game`. `audio/engine.rs` plays through rodio (cpal → ALSA / PipeWire, symphonia decoders, pure Rust). The device opens on first use. There are two voices: the browsers' one-shot preview, and the timeline. The timeline voice starts every `AudioClip` at the playhead (seek into the file, `delay` for later clips) when playback starts, and restarts when the playhead jumps or the clips change. `StudioApp::update_audio` drives it each frame. Clips are stored in `EditorProject.audio_clips` with project-relative paths. They are drawn on audio lanes under the particle track, with the waveform from a background decode cache (`info_async`). Video export mixes them with ffmpeg: each input is trimmed with `-ss/-t`, then `volume`, `adelay`, `amix` and `apad` run, and the output is cut with `-t <video length>`. `atrim` and `-shortest` lose the audio on ffmpeg 9.
- **`modding/` + `app/mod_export_ui.rs`**: game-compatible mods. *Composition → Mod (.vpk)* takes the Composition overrides (original texture file name → edited PNG). Each name is the game texture's own name, so the matching `.vtex_c` is found in the imported skin's mod VPK, or else in the base clone, and copied raw with Source2Viewer-CLI. Every call passes `--game` pointing at the clone. `modding/vtex.rs` then swaps the pixels. RGB comes from the edit and alpha from the game texture. The mip chain is regenerated (linear light box filter) and encoded in the texture's own format (BC7/DXT1/DXT5 via `block_compression`, decoding via `texture2ddecoder`, both pure Rust). The fallback bits are refreshed as well. Header and blocks stay byte-identical, so no Valve compiler is needed. For a skin, all of the skin's files are carried over. The result is packed with `--vpk_create` into `renders/mods/<name>/pak01_dir.vpk`, which is git-ignored like the rest of `renders/`, along with an `INSTALL.txt`. The user installs it with Deadlock Mod Manager or into `game/citadel/addons/`; the studio never writes to the game folder. Model geometry cannot be compiled: no open `vmdl_c` compiler exists.
- **`editor/bone_pose.rs`** — Shift + drag on a joint (or *Mouse: bones* mode) rotates it around the camera up/right axes, converted to the bone-local delta stored on the timeline; *Joint limits* caps each bone's total rotation by anatomy class (fingers 95°, neck 70°, spine 50°…).
- **`viewport3d/shadows.rs`** — Characters/props (skinned, last frame's pose) cast into the sun shadow map, plus a second perspective shadow map from the one point light flagged `cast_shadows` (interiors such as the hideout lobby).
- **`app/map_setup.rs`** — Automatic map setup when a 3D map becomes the Editor background: adds the map entity layer (`default_ents.glb`: NPCs and animated props, all animations playing on the timeline clock via `ChannelRenderState::all_anims`), then copies the map's light entities into the editable Lights list (`map_lights_as_custom`) and marks the lamp lighting the framed area as the shadow light.
- **`viewport3d/paint_gpu.rs`** — Offscreen `RGBA32F` UV+PrimitiveID pick pass, 3D brush stroke rasterizer, dirty-rect texture sub-uploads, and 32-step undo stack.

---

### Workspaces & Shared UI

- **`editor/`** — Video-editor style multi-model staging:
  - `mod.rs`: `EditorState`, `ModelChannel`, clip split/trim/duplicate, keyframe move/delete, camera/light interpolation, and `.sofedit.json` serialization.
  - `left_panel.rs`: Inspector tabs (*Models*, *Parts*, *Shaders*, *Camera*, *Lights*, *Effects*, *Background*).
  - `vfx_panel.rs`: *Effects* tab scene VFX manager. Lists user emitters plus VFX embedded in the map / characters (`ViewportSettings::scene_fx_catalog`, published by the renderer each frame) and edits them through `scene_fx_overrides` (hide, size, density, delete/restore), saved in the project. The selected VFX (`vfx_highlight`) is marked in the viewport.
  - `effects.rs`: per-model timeline effects (`FxClip`: exposure, contrast, saturation, temperature, hue, tint) with value keyframes; each model and the environment has its own FX lane. Evaluated into `ModelFx` per channel (`ChannelRenderState::fx`) / `ViewportSettings::env_fx` and applied at the end of `MESH_FS` for that model only.
  - `transform_keys.rs`: per-model movement keyframes (`TransformKey`: position/rotation/scale + Linear/Smooth/Hold easing). Keyed models follow their path on playback/scrub/Export; while the playhead is parked the active model can be moved freely and keyed (`K`, *Key position*, or Auto-key).
  - `timeline_view.rs` / `timeline_header.rs` / `timeline_toolbar.rs`: time view (zoom/pan, `len = 0` = fit) and row layout (per-channel `track_scale`, `collapsed`); track headers; transport + shortcuts. Rows scroll vertically under a sticky ruler.
  - `viewport3d/face_pieces.rs`: before the face rig, head meshes that keep teeth / eyes / lashes in the skin mesh (Pocket, Shiv, Wraith…) are welded by position and split into connected pieces (rules from deadlockrigs' keys.py): skin → `Skin`, eyeballs (from eye joints or a mirrored pair of round pieces) → `Eyeball`, lower teeth → `MouthInner` (jaw hinge), upper teeth / hair / horns / body → rigid `None`, lashes → `BrowsLashes`.
  - `viewport3d/face_keys.rs`: port of deadlockrigs' handkeys.py. For heroes whose `data/deadlockrigs/heroes.json` entry uses the `handkeys.py` builder, the per-hero rules in `data/deadlockrigs/faces/*.json` (regions + move/turn/scale/push/lid ops, in Blender mm from the head bone) are evaluated at load into up to 52 ARKit shape keys (`CpuPrimitive::face_morph`, non-zero keys only). They are uploaded as an RGBA32F morph texture (unit 12) and blended in `MESH_VS` from the facial pose (`face_key_weights`); a primitive with morphs skips the procedural `compute_face_deform`. Painted eyes (Shiv, Haze) close by squashing the eye patch on the skin. Heroes without rules keep the procedural deformer.
  - `ik_panel.rs` + `viewport3d/ik.rs`: live IK rig. Each `ModelChannel` stores `ik_keys` (limb → frame → target / pole / blend, model space). `evaluate_nodes_raw` applies them after the clip and manual bone keys (analytic two-bone solve, end bone keeps its FK orientation); the renderer publishes `active_limb_poses()` for the Bones tool and the viewport IK handles.
  - `timeline_ui.rs`: Environment lane (map/image background) + FX lanes under every model, multi-channel clip tracks, selectable/draggable Bone, Camera & Light keyframes (`Delete`/`Backspace` to remove), and live Animation Browser.
- **`animator/`** — Character pose & facial animation authoring:
  - `mod.rs`: `AnimatorState`, facial/body/hand presets, L/R mirror math, and `.sofanim.json` save/load.
  - `panels_ui.rs`: *Facial*, *Body Pose*, *Bone Inspector*, and *Library* tabs.
  - `dopesheet_ui.rs`: Bottom Dope-Sheet timeline (`All`, `Facial`, and per-bone rows) with click selection, drag-to-move, and `Delete` + `Ctrl+Z` undo.
- **`composition.rs`** — 2D/3D hero texture painting workspace and persistent per-hero custom texture library (`assets/textures/<hero>/`).
- **`backgrounds/`** + **`app/background_builder.rs`** — Composition → *Backgrounds*. The user picks a map, drags props from the library into a dedicated viewport (`bg_renderer`, never the Editor's), and moves/rotates them (the selected prop carries the same transform gizmo as the Editor). *Save* merges every placed prop into ONE `.glb` (`glb_merge.rs` remaps all glTF indices into a single BIN chunk and copies textures next to it) expressed in the **map's local space**, plus a re-editable `.sofbg.json`. In the Editor (*Environment → Saved background*) the map loads as the 3D environment and the props `.glb` becomes a channel with `follow_env = true`, so it always mirrors the map transform.
- **`color/`** + **`app/color_page.rs`** — *Color* page (between Editor and Export). A serial chain of corrector nodes (Lift/Gamma/Gain/Offset wheels, contrast/pivot, saturation, hue, white balance, Y/R/G/B curves, HSL qualifier, `.cube` LUTs) is baked on the CPU into a 33³ 3D LUT; glow/sharpen/vignette/grain are summed into uniforms. `POST_QUAD_FS` applies it as the final stage only when `ViewportSettings::color_grade_active` (Color page and Export with the *Color grade* layer), so the Editor always shows the ungraded edit. Whole-frame video effects (`VideoPostFx`: letterbox, fades, bloom, vignette, grain, CA) are edited in Color → *Video FX* and only render when `ViewportSettings::finishing_active` (Color page / Export). The grade is stored in the `.sofedit.json` project (`color_grade`); presets go to `scenes/color_presets/`.
- **`render_mode_ui.rs`** — Viewport shading dropdown shared by every 3D viewport. `RenderMode::Stylized` shades flat cel bands in `MESH_FS` (mode 5); `POST_QUAD_FS` then traces ink contours from the scene FBO's depth texture (Laplacian of 1/depth) plus optional luma detail lines.
- **`theme.rs`**, **`icons.rs`**, **`i18n.rs`** — Dark Studio palettes, embedded Google Material Symbols, and English/Spanish JSON translations (`config/i18n/{en,es}.json`).

---

## 3. Python Helper Scripts (`scripts/`)

All Python scripts use the Python 3 standard library (plus optional Pillow for image resizing and `bpy` inside Blender) and strictly obey [PARAMETROS_A_RESPETAR_SIEMPRE.md](../PARAMETROS_A_RESPETAR_SIEMPRE.md):

- **`scripts/extract/extract_vpk.py`** — Lists VPK contents and extracts `.vmdl_c` models and `.vpk` maps into `assets/`, plus map lightmaps, skybox cubemaps, `.map_fx.json`, `.map_lighting.json` + `lighting/` (via `map_lighting.py`), and `.map_materials.json` (`refresh-map` subcommand updates map sidecars without re-exporting `.glb`). `extract-skin <mod.vpk|zip>` imports hero skin mods (`skin_import.py`, see `app/skin_import.rs`).
- **`scripts/extract/parse_vpcf.py`** — Decompiles Source 2 `.vpcf_c` particle systems via `Source2Viewer-CLI`, resolves child systems & sprite `.vtex_c` textures, and writes `.vpcf.json` descriptors for the real-time viewport.
- **`scripts/blender/deadlock_shader.py`** — Builds clean-room Deadlock stylized NPR node groups inside Blender 4.x/5.x (75/25 NPR-PBR wrap diffuse, 3-band stepped specular, upward rim light, DFAO crease tinting, and inverted-hull outlines).
- **`scripts/blender/import_glb.py` & `animations.py`** — Headless Blender scene setup, animation merging, and full Editor timeline `.blend` baking.
- **`scripts/render/render_video.py`** — Headless Blender frame rendering + `ffmpeg` video encoding.
- **`scripts/update/self_update.py`** — Checks GitHub Releases/Pre-Releases and performs safe atomic binary updates.
