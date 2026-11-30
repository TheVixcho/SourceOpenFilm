# SourceOpenFilm

Open-source Linux cinematics workspace and editor for **Deadlock**, built with **Rust (`eframe`/`egui` + OpenGL)**, **Source2Viewer-CLI**, **Blender**, and **ffmpeg** — without running Valve binaries or modifying your official Steam installation.

## Features

- **style Workspace Switcher (`Viewer` / `Editor`):**
  - **Viewer:** browse Deadlock VPK models & maps, extract to `.glb` (with `--gltf_compose_additive`), manage `.blend` scenes, preview 444+ hero animations in a real-time 3D OpenGL viewport (`No Shaders`, `Shaded`, `Clay`, `RT Look` + `Cycles RT Frame`), and export `.mp4`/`.webm`/`.mov` videos.
  - **Editor:** multi-track timeline (**Animation Clips**, **Bone Keyframes**, **Camera Keyframes**), intuitive bone-group posing, **Sun & Point lights**, custom animation import (`.glb`, `.gltf`, `.fbx`, `.blend`), image or 3D environment backgrounds (such as `dl_hideout.glb`), and character placement/scaling — baked directly into Blender.
- **Settings & VPK Mirror:** configure your Deadlock folder or clone VPKs locally into `vpk_mirror/` so original Steam files are never touched.
- **i18n Support:** English by default (`config/i18n/en.json`) with live switching to Spanish (`config/i18n/es.json`) or custom language files.

## Requirements

Install the following tools on Linux before building and running **SourceOpenFilm**:

- **Rust** (`cargo` and `rustc` via [rustup](https://rustup.rs/))
- **Python 3** (standard library only; runs `scripts/extract/`, `scripts/blender/`, and `scripts/render/`)
- **Blender** (`5.0+`, e.g. `/usr/bin/blender`)
- **ffmpeg** (e.g. `/usr/bin/ffmpeg`)
- **Source2Viewer-CLI** (Linux x64 release placed in `tools/source2viewer/`)
- **Deadlock** installed via Steam (used **only** for the one-time VPK clone into `vpk_mirror/`)
- **Optional (IDE debugging):** `gdb` and the `ms-vscode.cpptools` extension (configured in `.vscode/launch.json`)

## Installation & Setup

### 1. Clone the repository & prepare config

```bash
git clone <your-repo-url> SourceOpenFilm
cd SourceOpenFilm

# Copy example config (auto-generated on first run if omitted)
cp config/paths.example.json config/paths.json
```

If your `blender` or `ffmpeg` binaries are in non-standard locations, update them in `config/paths.json` (never commit `config/paths.json`).

### 2. Install Source2Viewer-CLI

1. Download the **Linux x64** `Source2Viewer-CLI` release from:
   <https://github.com/ValveResourceFormat/ValveResourceFormat/releases>
2. Extract **all** files from the archive (including `Source2Viewer-CLI`, `libSkiaSharp.so`, `libspirv-cross.so`, etc.) into `tools/source2viewer/`.
3. Make the binary executable and verify it works:

```bash
chmod +x tools/source2viewer/Source2Viewer-CLI
./tools/source2viewer/Source2Viewer-CLI --version
```

### 3. Build & Run SourceOpenFilm

```bash
cd studio && cargo build --release && cd ..
./studio/target/release/sourceopenfilm
```

On first launch, **SourceOpenFilm** displays a **VPK Clone Gate**. Point it to your Deadlock folder (e.g. `~/.local/share/Steam/steamapps/common/Deadlock`) and click **Clone VPKs**. This copies the VPK files into `vpk_mirror/` (~36 GB) inside the project so original Steam files are never modified or read during extraction.

## Using Source2Viewer-CLI Manually

> **Safety rule:** Always point `Source2Viewer-CLI` at `vpk_mirror/game/citadel/pak01_dir.vpk` — **never** at your Steam `steamapps/` directory.

- **List resources inside the cloned VPK** (e.g. models `vmdl_c`, maps `vmap_c`, particles `vpcf_c`):
  ```bash
  ./tools/source2viewer/Source2Viewer-CLI \
    -i vpk_mirror/game/citadel/pak01_dir.vpk \
    -l -e vmdl_c
  ```

- **Extract & decompile a model or map to `.glb`** (with additive animations composed):
  ```bash
  ./tools/source2viewer/Source2Viewer-CLI \
    -i vpk_mirror/game/citadel/pak01_dir.vpk \
    -f models/heroes_staging/haze/haze.vmdl_c \
    -o assets/_raw/haze \
    --gltf_export_format glb \
    --gltf_compose_additive \
    -d
  ```

- **Or use the project's safety-checked wrapper scripts** (which automatically enforce `vpk_mirror/` and block `steamapps/`):
  ```bash
  python3 scripts/extract/extract_vpk.py list --ext vmdl_c,vmap_c
  python3 scripts/extract/extract_vpk.py extract models/heroes_staging/haze/haze.vmdl_c --category heroes
  ```

## Legal & Safety

- **No Valve assets are included in this repository.** Users extract assets locally from their own Steam installation.
- Read [PARAMETROS_A_RESPETAR_SIEMPRE.md](./PARAMETROS_A_RESPETAR_SIEMPRE.md) before modifying extraction paths.
- Licensed under the [MIT License](./LICENSE).
# SourceOpenFilm
