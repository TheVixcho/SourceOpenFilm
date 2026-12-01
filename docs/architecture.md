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
   ├── Paint (3D) → Dedicated isolated 3D texture painting & per-hero texture library
   └── Export     → Direct OpenGL + ffmpeg video/image capture OR headless Blender Cycles baking
```

---

## 2. Rust Studio Layout (`studio/src/`)

The Rust application is split by domain so every file stays focused (~300–1,780 lines max):

### Application Shell & Pipelines (`main.rs` + `app/`)

- **`main.rs`** — Crate entrypoint (`fn main`), `PathsConfig`, `SharedState`, and `StudioApp` struct definition.
- **`app/workspace_shell.rs`** — Top navigation bar (Viewer / Editor / Animator / Paint / Export / Settings), background task polling, and active workspace routing.
- **`app/viewer_ui.rs`** — Asset Library browser, filterable VPK Explorer (Heroes, Maps, Props, Particles, Materials) with right-hand live 3D/particle preview, Sources tab, and first-launch VPK Clone Gate.
- **`app/viewport_panels.rs`** — Interactive 3D viewport wrappers: orbit/pan/zoom, Editor direct 3D model gizmos (`Alt + Drag`, *Place at Camera*), Animator 13-pin facial handles & joint gizmos, and dedicated 3D Paint viewport.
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
  5. **3D Billboards & Overlays** (particles, skeleton bones, light gizmos) + AgX / Post-FX composite
- **`viewport3d/hideout_env.rs`** — Everything specific to Source 2 map environments and the **`dl_hideout` Lobby**:
  - Canonical lobby coordinates (`HIDEOUT_LOBBY_LOCAL`), camera framing, and environment origin alignment.
  - Companion `<map>.map_materials.json` loader (`F_GLASS`, `F_USE_NPR_LIGHTING`, `g_fVertexColorStrength1`, world brick/stone overlays, and skyscraper lit-window emissive layers).
  - Normalized `[0..1]` baked lightmap UV verification (`TEXCOORD_2` / `TEXCOORD_1`), 6-face Source 2 → OpenGL cubemap orientation, `.map_fx.json` lights/fog/particles, and curated Hideout fallback FX.
- **`viewport3d/shaders.rs`** — All GLSL 330 core shader sources (`MESH_VS`, `MESH_FS`, `SKYBOX_VS`, `SKYBOX_FS`, `SHADOW_FS`, `PICK_FS`, `PARTICLE_VS/FS`, `POST_QUAD_FS`).
- **`viewport3d/gltf_loader.rs`** — Zero-copy `AccView` glTF/GLB reader (avoids multi-GB allocations on large city maps), automatic static map material batching, and bounded multithreaded texture decoding.
- **`viewport3d/gpu_upload.rs`** — OpenGL VAO/VBO/EBO creation, mipmapped RGBA textures, seamless cubemaps, and GLSL program linking.
- **`viewport3d/fbo_uniforms.rs`** — Async background-to-GL upload queue, FBO resizing, and material/light/lightmap/fog uniform binding.
- **`viewport3d/facial_rig.rs`** — 13-pin anatomical facial calibration, `FacialPose` math, Character-Space bone basis helpers, and `.sofanim.json` data structures.
- **`viewport3d/skeletal_anim.rs`** — Iterative topological bone evaluation, lazy glTF animation channel decoding, custom `.sofanim` baking, and RGBA32F joint-matrix texture uploads.
- **`viewport3d/particles.rs`** — `ParticleEmitter`, compound multi-layer `.vpcf.json` asset parser, local VFX scanner, and deterministic billboard simulation.
- **`viewport3d/paint_gpu.rs`** — Offscreen `RGBA32F` UV+PrimitiveID pick pass, 3D brush stroke rasterizer, dirty-rect texture sub-uploads, and 32-step undo stack.

---

### Workspaces & Shared UI

- **`editor/`** — Video-editor style multi-model staging:
  - `mod.rs`: `EditorState`, `ModelChannel`, clip split/trim/duplicate, keyframe move/delete, camera/light interpolation, and `.sofedit.json` serialization.
  - `left_panel.rs`: Inspector tabs (*Models*, *Parts*, *Shaders*, *Camera*, *Lights*, *Effects*, *Background*).
  - `timeline_ui.rs`: Multi-channel clip tracks, selectable/draggable Bone, Camera & Light keyframes (`Delete`/`Backspace` to remove), and live Animation Browser.
- **`animator/`** — Character pose & facial animation authoring:
  - `mod.rs`: `AnimatorState`, facial/body/hand presets, L/R mirror math, and `.sofanim.json` save/load.
  - `panels_ui.rs`: *Facial*, *Body Pose*, *Bone Inspector*, and *Library* tabs.
  - `dopesheet_ui.rs`: Bottom Dope-Sheet timeline (`All`, `Facial`, and per-bone rows) with click selection, drag-to-move, and `Delete` + `Ctrl+Z` undo.
- **`composition.rs`** — 2D/3D hero texture painting workspace and persistent per-hero custom texture library (`assets/textures/<hero>/`).
- **`theme.rs`**, **`icons.rs`**, **`i18n.rs`** — Dark Studio palettes, embedded Google Material Symbols, and English/Spanish JSON translations (`config/i18n/{en,es}.json`).

---

## 3. Python Helper Scripts (`scripts/`)

All Python scripts use the Python 3 standard library (plus optional Pillow for image resizing and `bpy` inside Blender) and strictly obey [PARAMETROS_A_RESPETAR_SIEMPRE.md](../PARAMETROS_A_RESPETAR_SIEMPRE.md):

- **`scripts/extract/extract_vpk.py`** — Lists VPK contents and extracts `.vmdl_c` models and `.vpk` maps into `assets/`, plus map lightmaps, skybox cubemaps, `.map_fx.json`, and `.map_materials.json` (`refresh-map` subcommand updates map sidecars without re-exporting `.glb`).
- **`scripts/extract/parse_vpcf.py`** — Decompiles Source 2 `.vpcf_c` particle systems via `Source2Viewer-CLI`, resolves child systems & sprite `.vtex_c` textures, and writes `.vpcf.json` descriptors for the real-time viewport.
- **`scripts/blender/deadlock_shader.py`** — Builds clean-room Deadlock stylized NPR node groups inside Blender 4.x/5.x (75/25 NPR-PBR wrap diffuse, 3-band stepped specular, upward rim light, DFAO crease tinting, and inverted-hull outlines).
- **`scripts/blender/import_glb.py` & `animations.py`** — Headless Blender scene setup, animation merging, and full Editor timeline `.blend` baking.
- **`scripts/render/render_video.py`** — Headless Blender frame rendering + `ffmpeg` video encoding.
- **`scripts/update/self_update.py`** — Checks GitHub Releases/Pre-Releases and performs safe atomic binary updates.
