# AGENTS.md — AI Workflow Specification for SourceOpenFilm

## Purpose

**SourceOpenFilm** is an open-source, Linux-native cinematics application ("Blender tailored for Deadlock cinematics") powered by a **Rust (`eframe`/`egui` + OpenGL)** interface, **Source2Viewer-CLI** (read-only `.vpk` → `.glb`), **Blender** (scenes, lighting, 1-click animations, Cycles RT), and **ffmpeg** (MP4/WebM/MOV video export), with zero dependency on unofficial Valve SDKs.

---

## Hard Safety Rules

Before running any command or writing any file, the AI must strictly obey [PARAMETROS_A_RESPETAR_SIEMPRE.md](./PARAMETROS_A_RESPETAR_SIEMPRE.md):

1. **All output paths must stay inside the `SourceOpenFilm` root directory.**
2. **Reject any write under `steamapps`**: never create, modify, rename, or delete anything inside the user's Steam installation.
3. **Read-only VPK access**: `pak01_dir.vpk` (or the local `vpk_mirror/`) is only ever passed as an input to `Source2Viewer-CLI`.
4. **Centralized configuration**: read tool paths and defaults from `config/paths.json` (never commit `config/paths.json`; keep `config/paths.example.json` portable).
5. **No Valve binaries**: never invoke `deadlock.exe`, `dota2.exe`, Wine, or Proton.
6. **No asset redistribution**: `assets/`, `scenes/projects/`, `renders/`, `logs/`, `vpk_mirror/`, and downloaded `tools/source2viewer/` binaries remain git-ignored (`.gitignore`).
7. **English-first + i18n**: all code, docs, and default UI strings are in English; user-facing UI translations live in `config/i18n/<lang>.json` (`en.json` default, `es.json` optional).

---

## Directory & Module Map

For a full human-oriented walkthrough of how every subsystem connects, see [docs/architecture.md](./docs/architecture.md).

### Top-Level Directories

| Path | Role |
| :--- | :--- |
| `studio/` | Native Rust (`eframe`/`egui` + OpenGL 3.3) application (`sourceopenfilm`). |
| `tools/source2viewer/` | Self-contained `Source2Viewer-CLI` binary (git-ignored). |
| `assets/` | Extracted `.glb`/`.gltf` models, maps, lightmaps, skyboxes, particles, and `.png` textures (git-ignored except `assets/default_animations/`). |
| `scenes/templates/` | Base `.blend` lighting/camera templates. |
| `scenes/projects/` | Working cinematic `.blend` files (git-ignored). |
| `scenes/editor_projects/` | Saved `.sofedit.json` multi-channel Editor projects (git-ignored). |
| `scenes/backgrounds/` | Background Builder output: `<slug>/<slug>.glb` (merged props) + `.sofbg.json` layout (git-ignored). |
| `scenes/color_presets/` | Saved Color page grades (`.sofgrade.json`, git-ignored). |
| `renders/` | Rendered frames, final videos and exported Deadlock mods (`renders/mods/`) (git-ignored). |
| `scripts/extract/` | Read-only VPK listing, GLB/map/lightmap/skybox extraction (`extract_vpk.py`), baked game lighting export (`map_lighting.py`), `.vpcf` particle parser (`parse_vpcf.py`), and hero skin mod import (`skin_import.py`, `extract_vpk.py extract-skin`). |
| `scripts/blender/` | Headless Blender import, Deadlock NPR shader builder (`deadlock_shader.py`), and animation/editor baking (`import_glb.py`, `animations.py`). |
| `scripts/render/` | Blender + `ffmpeg` video rendering (`render_video.py`). |
| `scripts/update/` | GitHub Release / Pre-Release self-updater (`self_update.py`). |
| `addon/sourceopenfilm/` | Blender N-panel addon & startup preview helper (`__init__.py`, `open_preview.py`). |
| `config/` | `paths.example.json` (tracked), `paths.json` (local, git-ignored), and `i18n/{en,es}.json`. |
| `vpk_mirror/` | Optional local read-only clone of Deadlock VPKs (git-ignored). Without it, the game folder is read in place, read only. |
| `docs/` | Human-readable architecture & technical documentation (`docs/architecture.md`). |
| `logs/` | Dated extraction and render logs (git-ignored). |

### Rust Studio Modules (`studio/src/`)

Keep individual `.rs` files modular and focused (avoid monolithic multi-thousand-line files):

| Module | Responsibility |
| :--- | :--- |
| `main.rs` | Entrypoint, `PathsConfig`, `StudioApp` struct initialization, and top-level config/filter unit tests. |
| `app/workspace_shell.rs` | `eframe::App` frame loop, background job polling, and page dispatch. |
| `app/animator_page.rs`, `app/composition_page.rs` | Animator page (workspace tabs, inspector side panel, viewport, dopesheet, `AnimatorAction`s) and Composition page (section switch, model picker, `CompositionAction`s). |
| `app/ui_shot.rs` | UI screenshot harness (`SOF_UI_SHOT=<dir>`, `SOF_UI_SHOT_ONLY`, `SOF_UI_SHOT_SIZE`, `SOF_UI_SHOT_THEME`): walks every page/sub-tab, saves PNGs, exits. |
| `app/menu_bar.rs` | Top app bar (☰ main menu with File/Edit/Load/View/Help, logo → Home, page tabs, project, Export, Settings), global shortcuts, slim status bar + console drawer, app sheets (new project, shortcuts, about, credits). |
| `app/editor_page.rs` | Editor layout (tool rail, tool panel, viewport, resizable timeline) and `handle_editor_action`. |
| `app/viewer_ui.rs`, `app/viewer_ui/{library,preview,vpk_explorer}.rs` | Viewer workspace: Asset Library (list + preview side panel), VPK Explorer (virtualized list + preview), Sources, and Clone Gate. |
| `app/viewport_panels.rs`, `app/viewport_panels/{chrome,toolbar,animator_vp,paint_vp}.rs` | Interactive 3D viewport panels (Viewer, Editor channel gizmos, Animator 13-pin overlay, 3D Paint): one compact toolbar per viewport, popovers, overlay pills. |
| `app/dev_shot.rs` | Dev harness (`SOF_SHOT=<dir>`): renders a map from fixed cameras to PNGs and quits, for look comparisons. |
| `scripts/fetch_portraits.py`, `app/wardrobe.rs` (`RosterCache`), `app/viewer_ui/library.rs` | Viewer → Library opens on the **Roster**: one portrait card per imported hero (`assets/portraits/<hero slug>.png`, downloaded from deadlock.wiki/Heroes, local only, git-ignored). Skins never get list rows: picking a hero shows a *Skin* section in the inspector (game model + imported skins). |
| `tools/` (`release.rs`, `blender.rs`, `fetch.rs`, `install.rs`, `trim.rs`), `app/tools_ui.rs`, `app/blender_prompt.rs`, `scripts/requirements.txt`, `scripts/tool_trim.json`, `packaging/bundle_tools.py` | The program installs Source2Viewer-CLI (ValveResourceFormat), ffmpeg (BtbN builds) and Python (python-build-standalone 3.12 + numpy/pillow) into `<project>/tools/<name>/` from their official GitHub releases, and, optionally, Blender 5.x from download.blender.org: SHA-256 check, safe extraction (no path escapes), unused parts trimmed (`tool_trim.json`), version in `.sof_tool.json`, Install / Update buttons on Home and Settings → Paths. Blender is never required: a missing one opens the "Blender is needed" sheet (`require_blender()`). Release packages (installer, Linux `-full` archive) carry Python and ffmpeg, added by `bundle_tools.py`; Source2Viewer-CLI and Blender are never bundled. Windows & Linux x64 only. |
| `app/splash.rs`, `app/preload.rs` | Splash screen (small frameless window that becomes the main one) and what it preloads: the game model / effect and sound indexes and roster portraits (no network). `SOF_NO_SPLASH=1` skips it; `SOF_SPLASH_SHOT=<dir>` captures it. |
| `game_source.rs` (+ `scripts/extract/game_source.py`) | Where game files are read from: the Deadlock install read in place (read only) or the optional `vpk_mirror/` clone, as the user chose (`game_source` in `config/paths.json`, picked with `app/game_source_ui.rs`); the other is the fallback. Every reader goes through it. |
| `app/vpk_pipeline.rs` | Async VPK indexing, read-only `vpk_mirror/` cloning, asset extraction, and Blender baking/Cycles RT. |
| `app/export_pipeline.rs` | Export page, frame-by-frame OpenGL + `ffmpeg` video capture queue, and `.sofedit.json` save/load. |
| `app/settings_ui.rs`, `app/settings_ui/{pages,updates,about,theme_preview,widgets}.rs` | Settings page (side navigation: General, Appearance, Paths & tools, Updates, Patch notes, Shortcuts, About), config persistence, Auto-Updater. |
| `app/system_tools.rs` | Cross-platform binary discovery (`Source2Viewer-CLI`, `Blender`, `ffmpeg`, `python3`) and `paths.json` setup. |
| `viewport3d/mod.rs` | `ViewportSettings`, `ViewportRenderer` core state, scene/GPU structs, and engine unit tests. |
| `viewport3d/render_pass.rs` | Multi-pass OpenGL 3.3 frame renderer (skybox, shadow depth pass, PBR world & NPR heroes, overlays, capture). |
| `viewport3d/fbo_uniforms.rs` | Async load queue draining, FBO management (main, UV-pick, shadow), and shader uniform/texture binding. |
| `viewport3d/shaders.rs` | GLSL 330 core shaders (`MESH_VS`/`MESH_FS`, `SKYBOX_VS`/`FS`, `SHADOW_FS`, `PICK_FS`, `PARTICLE_*`, `POST_QUAD_FS`). |
| `viewport3d/gltf_loader.rs` | Zero-copy `AccView` glTF/GLB reader, static map material batching, and bounded texture worker pool. |
| `viewport3d/gpu_upload.rs` | OpenGL VAO/VBO/EBO uploaders, 2D mipmapped textures, 6-face seamless cubemaps, and shader compiler. |
| `viewport3d/npr_material.rs` | Per-material Deadlock NPR values (`<model>.npr_materials.json`: transmissive, albedo contrast/saturation/brightness, rim mask, outline tint). |
| `viewport3d/hideout_env.rs` | Source 2 map environments & `dl_hideout` Lobby framing, lightmaps, skybox cubemaps, fog, and VMAT material recipes. |
| `viewport3d/game_lighting.rs`, `game_fog.rs` | Game lighting for maps with `.map_lighting.json`: HDR SH2 lightmap, probes, runtime lights, exposure/filmic curve, gradient/cubemap/volumetric fog. |
| `viewport3d/game_sky.rs`, `game_shadows.rs`, `albedo_fx.rs` | Game-lit maps: HDR equirect sky (`lighting/sky.exr`) + filmic curve; shadow map of the dynamic barn light (moonlight); Source 2 albedo correction/tint from vmat extras. |
| `viewport3d/game_parallax.rs`, `scripts/extract/map_parallax.py` | `environment_parallax_layered` windows (backdrop city): glass over a parallax shade and room layer that glow; recipe `parallax` in `<map>.map_materials.json`. `SOF_NO_PARALLAX` disables. |
| `viewport3d/game_reflections.rs` | Box projected cubemap reflections for game-lit maps (`env_maps` in `<map>.map_lighting.json`, slices in `lighting/cubemaps/`). `SOF_NO_REFLECTIONS` disables; `SOF_GAME_DEBUG=19` shows the reflection term, `20` a mirror, `21` roughness. |
| `viewport3d/game_particles.rs`, `scripts/extract/map_particles.py`, `scripts/extract/vendor/deadlock_bridge/` | The map's own particle effects (candles, fireplace, street lights): baked loops from Divined's Deadlock Bridge simulator (vendored core, GPL) into `<map>.map_particles.json` + `particles/particles.bin`; drawn as camera-facing spritecards/ropes through the game fog/tonemap chain; their light renderers join the map's runtime lights. `SOF_NO_MAP_PARTICLES` disables. |
| `scripts/extract/map_particle_models.py`, `app/map_setup.rs` | Model particles (the Hideout fortune teller, her smoke, the floating book): exported by Source2Viewer-CLI and merged into `<map>.particle_models.glb` (one animation each), loaded as a game-lit map's entity layer instead of `default_ents.glb`. `SOF_SKIP=characters` hides the project's own channels in renders. |
| `viewport3d/facial_rig.rs` | 13-pin anatomical facial landmark calibration, `FacialPose`, Character-Space basis math, and `.sofanim` types. |
| `viewport3d/skeletal_anim.rs` | Skeletal hierarchy evaluation, lazy glTF keyframe sampling, `.sofanim` compilation, and skinning textures. |
| `viewport3d/particles.rs` | `ParticleEmitter`, multi-layer `.vpcf` JSON assets, local VFX discovery, and billboard simulation. |
| `app/asset_library.rs` | Editor → Library: thumbnail grid (backgrounds, characters, props, VFX), drag & drop onto the viewport, background thumbnail renderer + `assets/_thumbs/` cache. |
| `app/skin_import.rs` | Characters library *Import skin…*: runs `extract-skin` on a mod `.vpk`/`.zip`, and labels skin models (`<hero>/skins/<skin>/<hero>.glb`) as "hero · skin" everywhere models are listed. |
| `editor/texture_looks.rs` | Per-channel looks in the Editor: *Skin* (swap to another variant of the hero, clips kept) and *Textures* (game / Composition draft / saved preset), saved in `.sofedit.json`. |
| `audio/` | Audio: `catalog.rs` (cached index of the VPK's `sounds/**.vsnd_c`, grouped by kind / hero; on-demand extraction to `assets/sounds/` as mp3 / wav; importing the user's own files), `engine.rs` (rodio playback: one-shot preview plus the timeline voice synced to the playhead), and `mod.rs` (`AudioClip`, decode/waveform cache, ffmpeg mix for video export). |
| `app/game_catalog.rs` | Editor → Library *Game (VPK)* source: every `.vmdl_c` / `.vpcf_c` of the clone grouped by category and sub-folder (cached index in `assets/_raw/game_asset_index.txt`). A dropped entry is extracted with `extract_vpk.py extract` / `parse_vpcf.py extract` and then placed at the drop point. |
| `app/game_previews.rs` | Optional *Previews* for the Game (VPK) source: Library-style card grid; thumbnails only for on-screen cards (model → `extract_vpk.py preview` + the thumbnail renderer, VFX → `parse_vpcf.py extract --preview` sprite), two workers. |
| `app/audio_browser.rs` | Sound browser UI: *Viewer → Sounds* and *Editor → Audio* (game sounds, the user's files, the timeline's clips with volume / mute). |
| `editor/audio_track.rs` | Audio lanes of the Editor timeline: drawing (waveform), move / trim / change lane, and drops from the sound browsers (`EditorAction::DropSound`). |
| `app/mod_export_ui.rs` | Composition → *Mod (.vpk)*: export the character's edited textures as a Deadlock mod (`renders/mods/<name>/pak01_dir.vpk`). |
| `modding/vtex.rs` | Patch compiled `.vtex_c` textures: decode, regenerate mips, re-encode (BC7/DXT1/DXT5/RGBA, pure Rust) with header and layout kept byte-identical. |
| `modding/mod_export.rs` | Mod build: find each edited texture's `.vtex_c` (skin mod first, then the base clone), patch it, carry a skin's other files over, `--vpk_create`. |
| `editor/bone_pose.rs` | Viewport bone posing (Shift+drag / Bones mouse mode, camera-relative trackball) and anatomical joint limits. |
| `viewport3d/shadows.rs` | Channel shadow casters (sun map) and the key point-light perspective shadow map. |
| `app/map_setup.rs` | Auto map setup on map load: entity layer (`default_ents.glb`, all animations), map lights → Lights, shadow light pick. |
| `viewport3d/paint_gpu.rs` | GPU offscreen UV+PrimID pick pass, 3D texture brush rasterization, dirty-rect uploads, and undo stack. |
| `editor/{mod,effects,transform_keys,left_panel,timeline_ui}.rs`, `editor/panels/*.rs` | Multi-channel 3D Editor state, tool panel content (one file per tool under `editor/panels/`: character, bones, shaders, lights, environment, camera, effects, animations), and timeline/keyframe editor. |
| `editor/{tool_rail,timeline_toolbar,timeline_header,timeline_view}.rs` | Icon tool rail; timeline transport/zoom toolbar + shortcuts; track headers (fold, eye, resize); pure time-view / track-layout math (unit-tested). |
| `animator/{mod,panels_ui,pose_ui,library_ui,widgets,dopesheet_ui}.rs` | Pose & Facial Animator state, Facial/Pose/Library panels, and Dope-Sheet keyframe timeline. |
| `composition.rs` | 2D/3D texture painting studio and per-hero custom texture library. |
| `backgrounds/{mod,glb_merge}.rs` | Background Builder state, `.sofbg.json` save/load, and the multi-GLB → single-GLB merger (props saved in map-local space). |
| `app/background_builder.rs` | Composition → Backgrounds page: prop library drag & drop, dedicated `bg_renderer` viewport, prop gizmo/move, Editor hand-off. |
| `app/transform_gizmo.rs` | Blender-style screen-space transform gizmo (axis arrows, rotation rings, free-move centre; rings only for bones) used by the Editor, the Animator and the Background Builder. |
| `color/{mod,ui}.rs` | Color page grade model (serial corrector nodes, wheels, curves, HSL qualifier, `.cube` LUTs, spatial FX), CPU 33³ LUT bake, and widgets. |
| `app/color_page.rs` | Color page (after Editor): read-only timeline viewer with before/after wipe, node graph, palettes. Grade applies only on Color + Export. |
| `theme.rs`, `icons.rs`, `i18n.rs` | Design tokens (palettes, semantic colours, spacing/radius/size scales, Inter fonts in `studio/fonts/`), embedded Google Material Symbols, and JSON localization. |
| `ui_kit/` | Component kit used by every page (buttons, segmented tabs, sections, property rows, lists, toolbars, overlays, sheets, transport); `ui_kit/guard.rs` test forbids hard-coded colours/sizes/glyphs in UI files. Rules: `docs/ui_design_system.md`. |
| `viewport3d/ik.rs`, `editor/ik_panel.rs` | Live two-bone IK rig (arms/legs, limb defs from deadlockrigs, GPL-3.0): per-channel `ik_keys`, solved in `evaluate_nodes_raw`; Bones tool "IK Rig" section + draggable viewport handles. |
| `render_mode_ui.rs` | Blender-style viewport shading dropdown (`RenderMode`) with painter-drawn sphere icons, plus the Stylized ink settings bar. |

---

## Conventions

- **Names:** `snake_case` everywhere for files, folders, and identifiers.
- **UI:** build screens from `ui_kit` + `theme` tokens only (see `docs/ui_design_system.md`); new strings go through i18n (`scripts/i18n/merge_keys.py` adds keys to `config/i18n/*.json`).
- **Projects:** `scenes/projects/<YYYY-MM-DD>_<name>.blend`.
- **Renders:** `renders/video/<project>_<fps>fps.<ext>`; mods: `renders/mods/<name>/pak01_dir.vpk`.
- **Logs:** `logs/<YYYY-MM-DD_HHMMSS>_<action>.log`.
