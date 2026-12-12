# Safety & Legal Parameters (SourceOpenFilm)

Non-negotiable safety and legal rules enforced across the entire **SourceOpenFilm** codebase (Linux and Windows):

1. **Zero Valve SDKs or binaries:**
   SourceOpenFilm is a 100% independent, clean-room open-source application built with Rust (`eframe`/`egui` + OpenGL), Python 3, `Source2Viewer-CLI` (ValveResourceFormat), `Blender`, and `ffmpeg`. It never ships, calls, or depends on Valve binaries, proprietary SDKs, Wine, or Proton.

2. **Never write under `steamapps`:**
   Never create, modify, rename, or delete any file inside `steamapps/common/Deadlock` (or any path containing `steamapps`). Both Rust and Python scripts enforce hard path blocks against writes under `steamapps`.

3. **Game files are read only (install or optional clone):**
   SourceOpenFilm reads the user's own legally owned Deadlock `.vpk` files **read only**, straight from the game folder (Source2Viewer-CLI opens them in place) or from an optional local copy in `vpk_mirror/` (60+ GB). The user chooses which one in Home / Settings → Paths (config `game_source`: `install`, `clone`; `auto` = the copy when it exists). Nothing in the game folder is ever created, modified, renamed or deleted (rule 2). The choice is made in one place: `studio/src/game_source.rs` and `scripts/extract/game_source.py`.

4. **All outputs stay inside `SourceOpenFilm`:**
   Every extracted model, texture, map, render, project file, or log must be written strictly inside the `SourceOpenFilm` directory.

5. **Zero asset redistribution:**
   Extracted models, textures, maps, sounds, VPKs, and user projects (`assets/heroes/`, `assets/maps/`, `assets/props/`, `assets/textures/`, `assets/animations/`, `vpk_mirror/`, `scenes/projects/`, `scenes/editor_projects/`, `renders/`, `logs/`, `tools/source2viewer/`) are strictly git-ignored and must **never** be committed or redistributed in this repository. Only original, self-authored practice animations (`assets/default_animations/*.sofanim.json`) and open-source application code/icons are tracked.
