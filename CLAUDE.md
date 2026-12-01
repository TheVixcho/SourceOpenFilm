# SourceOpenFilm

Linux-native Deadlock cinematics app: Rust `eframe`/`egui` + OpenGL 3.3 studio (`studio/`), Python pipeline (`scripts/`), Source2Viewer-CLI, Blender, ffmpeg.

## Hard rules (full text: PARAMETROS_A_RESPETAR_SIEMPRE.md)
- Never write anything under a path containing `steamapps`. All outputs stay inside this repo.
- `vpk_mirror/` and `.vpk` files are read-only inputs to Source2Viewer-CLI.
- No Valve binaries, Wine, or Proton. Never commit `assets/` (except `assets/default_animations/`), `scenes/projects/`, `renders/`, `logs/`, `vpk_mirror/`, `config/paths.json`.
- English code/docs/UI strings; translations in `config/i18n/<lang>.json`.
- NEVER touch or modified original files Deadlock

## Where things are (read on demand, not up front)
- Module map + conventions: `AGENTS.md`
- How subsystems connect: `docs/architecture.md`
- User-facing usage: `README.md`

## Working in this repo (61 GB, mostly ignored data)
- Search with `rg` / Grep (respect .gitignore). Never walk `vpk_mirror/` (36 GB), `assets/` (13 GB), `studio/target/` (12 GB).
- Rust: `cd studio && cargo build` / `cargo test`. Keep `.rs` files focused; split instead of growing past ~1500 lines.
- Logs: `logs/<YYYY-MM-DD_HHMMSS>_<action>.log` — open only the newest relevant one, with Grep or offset/limit.
