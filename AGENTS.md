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

## Directory Map

| Path | Role |
| :--- | :--- |
| `studio/` | Native Rust (`eframe`/`egui` + OpenGL) application (`sourceopenfilm`). |
| `tools/source2viewer/` | Self-contained Linux `Source2Viewer-CLI` binary (git-ignored). |
| `assets/` | Extracted `.glb` models, maps, animations, and `.png` textures (git-ignored). |
| `scenes/templates/` | Base `.blend` lighting/camera templates. |
| `scenes/projects/` | Working cinematic `.blend` files (git-ignored). |
| `renders/` | Rendered frames and final videos (git-ignored). |
| `scripts/extract/` | VPK listing & GLB extraction scripts (`extract_vpk.py`). |
| `scripts/blender/` | Headless Blender import & animation/editor baking (`import_glb.py`, `animations.py`). |
| `scripts/render/` | Blender + ffmpeg video rendering (`render_video.py`). |
| `addon/sourceopenfilm/` | Blender N-panel addon & startup preview helper (`__init__.py`, `open_preview.py`). |
| `config/` | `paths.example.json` (tracked), `paths.json` (local, git-ignored), and `i18n/{en,es}.json`. |
| `vpk_mirror/` | Optional local clone of Deadlock VPKs (git-ignored). |
| `docs/` | Extra technical notes. |
| `logs/` | Dated extraction and render logs (git-ignored). |

---

## Conventions

- **Names:** `snake_case` everywhere for files, folders, and identifiers.
- **Projects:** `scenes/projects/<YYYY-MM-DD>_<name>.blend`.
- **Renders:** `renders/video/<project>_<fps>fps.<ext>`.
- **Logs:** `logs/<YYYY-MM-DD_HHMMSS>_<action>.log`.
