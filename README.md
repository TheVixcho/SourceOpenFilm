# SourceOpenFilm (v0.2.1)

Open-source **Linux & Windows** cinematics studio and 3D editor for **Deadlock**, built with **Rust (`eframe`/`egui` + OpenGL)**, **Source2Viewer-CLI**, **Blender**, and **ffmpeg** — with **zero** unofficial Valve SDKs and **zero** modification of your Steam installation.

- **Community & Support:** Join our Discord server **The Cursed Apple** — <https://discord.gg/AxJJRSh23z>
- **Support the project:** Donations help keep the project alive — [![Ko-fi](https://img.shields.io/badge/Ko--fi-Donate-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/vixcho) <https://ko-fi.com/vixcho>
- **Built-in Auto-Updater & Patch Notes:** Update directly inside the app via **Auto-Update** (`Settings -> Updates`), choosing between **Main Only (`Release`)** or **Beta + Main (`Pre-Release & Release`)**. View full changelogs under **Settings -> Patch Notes** (or click the `v0.2.1` pill).

---

## Features

- **Viewer (Asset Library, Cloned VPK Explorer & Sources)**
  - One-time read-only **VPK + Maps Clone** into `vpk_mirror/` so your official Steam `Deadlock` directory is never touched.
  - Browse and extract Deadlock heroes, props, and playable maps (including massive `.gltf` maps like `dl_midtown.vpk` with real-time progress bar and compacted static batching).
  - Independent real-time 3D OpenGL preview viewport with 444+ animations.
  - **Custom hero skins:** *Editor → Library → Characters → Import skin…* takes a skin mod `.vpk` (or the `.zip` it ships in), the same files Deadlock Mod Manager installs into `game/citadel/addons/`. The mod is only read and copied into the project, and each hero it changes appears as "hero · skin" with its own textures, materials and model, ready to use like any other character.
  - **Game sounds & dialogue** (*Viewer → Sounds*): every sound in the game (95k+), grouped into dialogue per hero, abilities, weapons, music, ambience, UI… with search. Play any of them, and it's extracted on the fly to `assets/sounds/` as the original mp3 / wav.
- **Editor (Video-Editor Style Multi-Channel 3D Workspace)**
  - **Persistent Multi-Model Channels:** add multiple heroes, props, or maps; switching channels or clicking a 3D model in the viewport never reloads GPU assets or resets the camera.
  - **Direct 3D Manipulation:** toggle **Move Model** to get a Blender-style gizmo on the active model (coloured X/Y/Z arrows to move along an axis, rings to rotate, a centre circle to move freely; the selected light gets the arrows too, and the selected bone gets the rotation rings in the Editor and the Animator), or hold `Alt + Drag` anytime to drag models directly in the 3D viewport (`Shift + Drag` for vertical height), plus **Place at Camera** to drop the active model dead-center into your current camera view inside huge maps.
  - **Deadlock Illustrated Visual Mode:** hero shading ported from the NPR path of Deadlock's own `pbr.vfx` (stepped wrapped diffuse, stepped "bounce" ambient with transmissive tint, quantized GGX specular, light-driven rim, multi-bounce AO), the filmic tonemapper from `basepostprocess_deadlock.vpost`, SSAO, exposure and bloom, with presets and Graphics Quality sliders in Editor → Shaders.
  - **Multi-Track Timeline:** Animation Clips (split, trim, drag, duplicate), Bone & Facial Keyframes, Camera Keyframes, Light Keyframes, 3D Particles (`.vpcf_c` + presets), Image / 3D Map Backgrounds, and self-contained `.sofedit.json` project save/load.
  - **Audio tracks:** *Editor → Audio* lists the game's sounds and your own mp3 / wav / ogg / flac files. Drag one onto the timeline's audio lanes (or press +). Clips can be moved, trimmed and muted, with a volume per clip, and the waveform is drawn on the clip. They play in sync with the timeline and are mixed into video exports.
  - **Per-Model FX & Movement Keys:** exposure, contrast, saturation, temperature, hue and tint clips on each model's FX lane (plus an Environment lane), all keyframeable; position/rotation/scale keyframes (`K`) with Linear / Smooth / Hold easing.
  - **Library:** video-editor style thumbnail grid of backgrounds, characters, props and VFX — drag a card into the viewport to place it. Switch *Characters*, *Props* or *VFX* to **Game (VPK)** to browse every model (props, architecture and sets, characters and NPCs, gameplay entities…) and every VFX (abilities per hero, weapons, impacts, environment…) in the game, by category, with search. Drop one on the map: it's extracted the first time and placed where you dropped it. Tick **Previews** to see them as thumbnail cards like the rest of the Library; thumbnails are made for the cards on screen and cached.
  - **Skins & texture looks per character:** in *Character*, pick the hero's *Skin* (default or any imported skin mod) and its *Textures* (game textures, your Composition draft or any saved preset). Every model in the scene keeps its own look, and the look is saved with the project. Saved presets also show up in the Library as "hero · preset" cards.
  - **Direct Bone Posing:** `Shift + Drag` a joint (or switch the mouse to *Bones*) with optional joint limits so poses stay natural.
  - **Automatic Map Setup:** loading `dl_hideout` adds its animated NPCs & props, copies the map's lights into *Lights*, and enables character/prop shadows plus a key lamp shadow.
- **Color (DaVinci-style Grading)**
  - Serial node grading of the finished shot: Lift/Gamma/Gain/Offset wheels, Y/R/G/B curves, HSL qualifier, `.cube` LUTs, glow/sharpen/vignette/grain, before/after wipe, grade presets, and whole-frame Video FX (letterbox, fades, bloom…). Applied on the Color page and in Export only — the edit is never touched.
- **Animator & Face Editor**
  - Dedicated **Face Editor** with 13 interactive 3D facial control pins, automatic hero landmark calibration, mirror/asymmetric posing, and lip-sync visemes.
  - Body Pose editor with Character-Space sliders, clickable 3D joint handles, Dope-Sheet timeline, and portable `.sofanim.json` sharing.
  - **Motion capture import (`.bvh`):** select a hero, import the capture and it is retargeted to that hero's skeleton (rest-pose alignment, leg-length scale, seamless loop) as an editable `.sofanim.json`. Saved clips show up in *Library → Animations*; click one to preview it.
  - Opening the mouth now carries teeth, tongue and the modeled mouth interior with the jaw.
- **Composition & Export**
  - Real-time 3D texture painting with undo/reset and non-destructive texture overrides.
  - **Export as a Deadlock mod** (*Composition → Mod (.vpk)*): your tints, replaced textures and 3D paint are re-encoded into the game's own texture format and packed into a `pak01_dir.vpk` (`renders/mods/<name>/`), ready for Deadlock Mod Manager (*Local file*) or `game/citadel/addons/`. Imported skins keep all their files with your edits on top.
  - **Background Builder** (*Composition → Backgrounds*): drag & drop props onto a map and save them as one merged `.glb` (+ re-editable `.sofbg.json`) in `scenes/backgrounds/`, usable from *Editor → Environment*.
  - Direct OpenGL frame/video capture (`PNG`, `JPG`, `MP4`, `WebM`, `MOV` via `ffmpeg`) or headless **Blender** baking & **Cycles RT** snapshots.
- **UI & i18n**
  - Clean dark Studio theme using **Google Material Symbols** (Apache License 2.0).
  - English (`config/i18n/en.json`) and Spanish (`config/i18n/es.json`) built-in with live language switching.

---

## Download Pre-built Releases (Linux & Windows x64)

Every push automatically compiles and publishes ready-to-run x64 archives on the GitHub **Releases** page:

- **Linux x64:** `SourceOpenFilm-linux-x64-full.tar.gz` — extract and run `./sourceopenfilm` (Python and ffmpeg included)
- **Windows x64:** `SourceOpenFilm-windows-x64-setup.exe` — run the installer (no admin rights needed). It installs to `%LOCALAPPDATA%\Programs\SourceOpenFilm`, adds a Start menu entry and, optionally, a desktop shortcut. Uninstalling keeps your projects, renders and extracted assets.
- `SourceOpenFilm-windows-x64.zip` and `SourceOpenFilm-linux-x64.tar.gz` are also published: the built-in Auto-Updater downloads them. They carry no tools (the program can install them).

**The tools come with it or install themselves.** The installer and the `-full` archive include **Python** and **ffmpeg**, cut down to what the program uses. **Source2Viewer-CLI** changes too often to ship, so press **Install** (later **Update**) next to it on Home or Settings → Paths. **Blender** is optional: **Install Blender** downloads the official build (several hundred MB, about 1.5 GB unpacked), also offered when a step needs it, or point the program at the Blender you have. Everything goes into the program's own `tools/` folder from the official releases, with a SHA-256 check; nothing is installed system-wide and your PATH is untouched.

---

## Requirements (Linux & Windows)

| Tool | Purpose | Linux | Windows (10/11) |
| :--- | :--- | :--- | :--- |
| **Rust (`cargo`)** | Build `studio/` | [rustup.rs](https://rustup.rs/) | [rustup.rs](https://rustup.rs/) + MSVC C++ Build Tools |
| **Python 3** | VPK extraction, Blender & render scripts | Installed by the program in `tools/python/` (or your own `python3`) | Installed by the program in `tools\python\` (or your own Python 3.10+) |
| **Source2Viewer-CLI** | Read-only `.vpk` → `.glb`/`.gltf` decompiler | Installed by the program in `tools/source2viewer/` | Installed by the program in `tools\source2viewer\` |
| **Blender (4.x / 5.x)** | Optional `.blend` baking & Cycles RT | Your own (`PATH`, Flatpak, Snap) or installed by the program in `tools/blender/` | Your own `blender.exe` or installed by the program in `tools\blender\` |
| **ffmpeg** | MP4 / WebM / MOV / JPG export | Installed by the program in `tools/ffmpeg/` (or your own in `PATH`) | Installed by the program in `tools\ffmpeg\` (or your own in `PATH`) |
| **Deadlock (Steam)** | One-time read-only VPK clone into `vpk_mirror/` | Steam Native or Flatpak | Steam (`C:\Program Files (x86)\Steam\...`) |

---

## Setup & Build on Linux

### 1. Install system dependencies

- **Ubuntu / Debian:**
  ```bash
  sudo apt update
  sudo apt install -y build-essential pkg-config python3 blender ffmpeg \
    libasound2-dev libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libxkbcommon-dev libgl1-mesa-dev
  ```
- **Arch / CachyOS / Manjaro:**
  ```bash
  sudo pacman -S --needed base-devel pkgconf python blender ffmpeg alsa-lib gtk3 mesa
  ```
- **Fedora:**
  ```bash
  sudo dnf install -y gcc pkg-config python3 blender ffmpeg alsa-lib-devel gtk3-devel mesa-libGL-devel
  ```

### 2. Install Source2Viewer-CLI by hand (optional)

The program does this itself (Home → **Install missing tools**). Only follow these steps if you prefer to.

```bash
git clone https://github.com/<your-username>/SourceOpenFilm.git
cd SourceOpenFilm
```

1. Download the **Linux x64** `Source2Viewer-CLI` release from:
   <https://github.com/ValveResourceFormat/ValveResourceFormat/releases>
2. Extract **all** files (`Source2Viewer-CLI`, `libSkiaSharp.so`, `libspirv-cross.so`, etc.) into `tools/source2viewer/`.
3. Make it executable and test:
   ```bash
   chmod +x tools/source2viewer/Source2Viewer-CLI
   ./tools/source2viewer/Source2Viewer-CLI --version
   ```

### 3. Build & Run

```bash
cd studio
cargo build --release
cd ..
./studio/target/release/sourceopenfilm
```

---

## Setup & Build on Windows (10 / 11)

### 1. Install prerequisites

1. Install **Rust** from <https://rustup.rs/> (select the default **Visual Studio C++ Build Tools / MSVC** toolchain when prompted).
2. Install **Python 3** from <https://www.python.org/downloads/> (check **"Add python.exe to PATH"**).
3. Install **Blender** (<https://www.blender.org/download/>) and **ffmpeg**:
   ```powershell
   winget install Gyan.FFmpeg
   ```

### 2. Install Source2Viewer-CLI by hand (optional)

The program does this itself (Home → **Install missing tools**). Only follow these steps if you prefer to.

```powershell
git clone https://github.com/<your-username>/SourceOpenFilm.git
cd SourceOpenFilm
```

1. Download the **Windows x64** `Source2Viewer-CLI` release from:
   <https://github.com/ValveResourceFormat/ValveResourceFormat/releases>
2. Extract **all** files (`Source2Viewer-CLI.exe` and its companion `.dll` files) into `tools\source2viewer\`.
3. Verify it runs:
   ```powershell
   .\tools\source2viewer\Source2Viewer-CLI.exe --version
   ```

### 3. Build & Run

```powershell
cd studio
cargo build --release
cd ..
.\studio\target\release\sourceopenfilm.exe
```

> **Note:** On first launch, `config/paths.json` is auto-generated for your operating system (and is git-ignored). You can verify or edit tool paths anytime in **Settings**.

---

## First Launch & Default Animations

1. On first launch, the **VPK Clone Gate** asks for your Steam `Deadlock` directory and copies the VPK files into `vpk_mirror/` inside the project. Your Steam installation is never modified.
2. Open **Viewer → Browse VPK** to extract any hero (e.g. `haze`, `necro`, `chessmaster`) or playable map (e.g. `maps/dl_midtown.vpk`, `maps/dl_hideout.vpk`).
3. Open **Animator → Library** (or **Editor → Animations → Custom**) to try the **6 built-in Default Deadlock Animations & Dances** right away — click **Edit** to inspect and customize every bone/facial keyframe, or **Add to Editor** to drop them onto any hero!

---

## Repository Structure

See [docs/architecture.md](./docs/architecture.md) for a human-readable walkthrough of every module and how VPK extraction, the OpenGL 3D engine, timelines, and Blender baking connect together.

```text
SourceOpenFilm/
├── studio/                       # Native Rust (eframe/egui + OpenGL 3.3) application
│   ├── src/
│   │   ├── main.rs               # Entrypoint & top-level StudioApp state
│   │   ├── app/                  # Workspace shell, Viewer UI, VPK/Blender/Export pipelines, Settings
│   │   ├── viewport3d/           # Real-time 3D engine (shaders, glTF loader, hideout_env, particles, facial rig, GPU paint)
│   │   ├── editor/               # Multi-channel video-style Editor, left inspector & timeline
│   │   ├── animator/             # Facial & Body Pose Animator, presets & Dope-Sheet timeline
│   │   ├── composition.rs        # 2D/3D texture painting studio & per-hero texture library
│   │   ├── theme.rs              # Studio color palettes & themed widgets
│   │   ├── icons.rs              # Google Material Symbols loader & icon buttons
│   │   └── i18n.rs               # English & Spanish UI localization loader
│   └── icons/                    # App icon (sof_icon.png / sof.ico) & Google Material Symbols (Apache 2.0)
├── assets/
│   ├── default_animations/       # Tracked animations included with the program (.sofanim.json)
│   ├── heroes/                   # Git-ignored — locally extracted hero .glb models
│   ├── maps/                     # Git-ignored — locally extracted map .glb/.gltf worlds, lightmaps & skyboxes
│   ├── props/                    # Git-ignored — locally extracted props
│   ├── particles/                # Git-ignored — locally extracted .vpcf particle descriptors & sprites
│   └── animations/               # Git-ignored — user-created custom .sofanim.json animations
├── scripts/                      # Cross-platform Python 3 helpers (extract/, blender/, render/, update/)
├── docs/
│   └── architecture.md           # Human-friendly codebase guide & module map
├── addon/sourceopenfilm/         # Optional Blender N-panel addon & preview helper
├── config/
│   ├── paths.example.json        # Portable config template (tracked)
│   ├── paths.json                # Local machine paths (git-ignored, auto-generated)
│   └── i18n/{en,es}.json         # English & Spanish UI translations
├── scenes/
│   ├── templates/                # Optional base Blender templates
│   ├── projects/                 # Git-ignored — user .blend projects
│   └── editor_projects/          # Git-ignored — user .sofedit.json projects
├── renders/                      # Git-ignored — exported frames, images, videos & mods (renders/mods/)
├── tools/source2viewer/          # Git-ignored — user-downloaded Source2Viewer-CLI binaries
└── vpk_mirror/                   # Git-ignored — local cloned Deadlock VPKs
```

---

## Support the project

SourceOpenFilm is free and open-source. **Donations help keep the project alive** — covering development time and tooling so new features and fixes keep coming.

[![Donate on Ko-fi](https://img.shields.io/badge/Ko--fi-Donate-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/vixcho)

👉 **<https://ko-fi.com/vixcho>**

You can also donate directly from the app: click the **❤ Donate** button in the top bar.

## Legal, Safety & Credits

- **100% Clean-Room & Zero Valve Assets:** No Valve / Deadlock models, textures, maps, audio, VPKs, proprietary shaders, or SDK files are included or redistributed in this repository. Users supply and extract assets locally from their own legally owned Steam installation via `vpk_mirror/`.
- **Strict Safety Boundaries:** See [PARAMETROS_A_RESPETAR_SIEMPRE.md](./PARAMETROS_A_RESPETAR_SIEMPRE.md) and [CONTRIBUTING.md](./CONTRIBUTING.md).
- **Rig system:** limb definitions for the live IK rig and the ARKit expression / viseme presets come from [deadlockrigs](https://github.com/Sirsyorrz/deadlockrigs) by Sirsyorrz (GPL-3.0-or-later).
- **Map particles:** the particle simulator in `scripts/extract/vendor/deadlock_bridge` is Divined's Deadlock Bridge (core only, GPL-3.0-or-later), as vendored into deadlockrigs; the map lighting, parallax and reflection recipes also follow deadlockrigs' map pipeline.
- **Tools shipped or downloaded:** [FFmpeg](https://ffmpeg.org/) as built by [BtbN](https://github.com/BtbN/FFmpeg-Builds) (GPL-3.0-or-later); [Python](https://www.python.org/) (PSF-2.0) as built by [python-build-standalone](https://github.com/astral-sh/python-build-standalone), with [NumPy](https://numpy.org/) (BSD-3-Clause) and [Pillow](https://python-pillow.org/) (MIT-CMU); [Source 2 Viewer](https://valveresourceformat.github.io/) (MIT, downloaded, not shipped); [Blender](https://www.blender.org/) (GPL, downloaded on request, not shipped). Release packages state versions and source locations in `tools/THIRD_PARTY_TOOLS.md`.
- **Other references:** [RenderLock](https://github.com/cravvnn/RenderLock) (MIT) as reference for Source 2 lighting and NPR shading.
- **UI Icons:** [Google Material Symbols](https://fonts.google.com/icons) (`studio/icons/material/`), copyright Google LLC, licensed under the **Apache License 2.0** (full license text in [studio/icons/material/LICENSE](./studio/icons/material/LICENSE) and attribution in [studio/icons/material/NOTICE.md](./studio/icons/material/NOTICE.md)).
- **Bundled animations:** files in `assets/default_animations/` must be self-authored or redistributable, with the source recorded in each clip.
- **License & Trademarks:** **SourceOpenFilm** is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](./LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. Copyright (C) 2026 TheVixcho and SourceOpenFilm contributors. Releases up to v0.1.2-beta.2 were published under the MIT License. *Valve*, *Steam*, *Source*, *Source 2*, *Source Filmmaker*, and *Deadlock* are trademarks or registered trademarks of Valve Corporation. SourceOpenFilm is an independent, unofficial open-source community project and is not affiliated with, sponsored by, or endorsed by Valve Corporation.
