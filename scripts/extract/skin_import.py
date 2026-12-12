"""Import custom hero skins (mod VPKs) into `assets/heroes/<hero>/skins/<skin>/`.

A skin mod is a VPK (often shipped inside a .zip) as installed by Deadlock Mod
Manager or by hand into `game/citadel/addons/`. It overrides some of the base
game files of a hero: its model, its materials, its textures.

Safety (PARAMETROS_A_RESPETAR_SIEMPRE.md): the user's file is only read, once,
to copy it into `assets/_mods/<skin>/` (the game files stay read-only);
everything afterwards reads that
clone. Nothing is ever written outside this repo.

For every base hero model the mod touches, the model is exported from the mod
package (the base game resolves through `--game`) under the hero's own file name
so the studio keeps recognising the hero (face rig, NPR materials, presets).
A mod that only replaces textures/materials gets an overlay VPK: its files plus
the base hero model, packed with Source2Viewer-CLI `--vpk_create`.
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

from extract_vpk import (
    _vpk_entries,
    emit_progress,
    ensure_safe_output,
    extract_asset,
    snake_case,
)

CHUNK_RE = re.compile(r"_\d{3}\.vpk$", re.IGNORECASE)


def _stage_mod(src: Path, stage_dir: Path) -> list[Path]:
    """Copy the mod's VPK(s) into `stage_dir`, return the directory VPKs."""
    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    stage_dir.mkdir(parents=True, exist_ok=True)
    if src.suffix.lower() == ".zip":
        with zipfile.ZipFile(src) as zf:
            for info in zf.infolist():
                if info.is_dir() or not info.filename.lower().endswith(".vpk"):
                    continue
                # Flatten: never trust the archive's folders (no path traversal).
                target = stage_dir / Path(info.filename.replace("\\", "/")).name
                with zf.open(info) as fin, target.open("wb") as fout:
                    shutil.copyfileobj(fin, fout, 1 << 20)
    else:
        shutil.copy2(src, stage_dir / src.name)
        # Split packages: pakNN_dir.vpk + pakNN_000.vpk, ...
        if src.name.lower().endswith("_dir.vpk"):
            prefix = src.name[: -len("_dir.vpk")]
            for sib in src.parent.glob(f"{prefix}_[0-9][0-9][0-9].vpk"):
                shutil.copy2(sib, stage_dir / sib.name)
    return sorted(p for p in stage_dir.glob("*.vpk") if not CHUNK_RE.search(p.name))


def touched_hero_models(mod_files: list[str], base_models: list[str]) -> list[tuple[str, bool]]:
    """Base hero `.vmdl_c` paths a mod overrides, each with whether the mod ships it.

    Models the mod ships but the base game lacks (`drifter_backup`) are ignored.
    Texture/material files map to the hero models whose folder holds them,
    preferring the main model (`<hero>/<hero>.vmdl_c`)."""
    base = {m.lower(): m for m in base_models if m.lower().startswith("models/heroes")}

    def _main(paths: list[str]) -> list[str]:
        main = [m for m in paths if Path(m).stem.lower() == Path(m).parent.name.lower()]
        return main or paths

    mod_low = {f.lower() for f in mod_files}
    shipped = _main(sorted(base[f] for f in mod_low if f in base))
    out = [(m, True) for m in shipped]
    covered = {str(Path(m.lower()).parent) for m in shipped}
    by_dir: dict[str, list[str]] = {}
    for low, orig in base.items():
        by_dir.setdefault(str(Path(low).parent), []).append(orig)
    dirs = {str(Path(f).parent) for f in mod_low if not f.endswith(".vmdl_c")}
    for d, models in sorted(by_dir.items()):
        if d in covered:
            continue
        if any(md == d or md.startswith(d + "/") for md in dirs):
            out += [(m, False) for m in _main(sorted(models))]
    return out


def _build_overlay(cli: Path, mod_vpk: Path, base_vpk: Path, models: list[str], work: Path) -> Path | None:
    """Pack the mod's files plus the base hero models into one VPK."""
    src = work / "overlay_src"
    if src.exists():
        shutil.rmtree(src)
    src.mkdir(parents=True, exist_ok=True)
    subprocess.run([str(cli), "-i", str(base_vpk), "-f", ",".join(models), "-o", str(src), "-q"],
                   capture_output=True, text=True, errors="replace", check=False)
    # Mod files last so they win over anything of the same name.
    subprocess.run([str(cli), "-i", str(mod_vpk), "-o", str(src), "-q"],
                   capture_output=True, text=True, errors="replace", check=False)
    out = work / "overlay.vpk"
    out.unlink(missing_ok=True)
    proc = subprocess.run([str(cli), "-i", str(src), "--vpk_create", str(out), "-q"],
                          capture_output=True, text=True, errors="replace", check=False)
    shutil.rmtree(src, ignore_errors=True)
    if proc.returncode != 0 or not out.is_file():
        print(f"Overlay VPK failed: {proc.stderr.strip() or proc.stdout.strip()}", file=sys.stderr)
        return None
    return out


def extract_skin(cfg: dict, src_str: str, name: str | None) -> int:
    project_root = Path(cfg["project_root"])
    cli = Path(cfg["source2viewer_cli"])
    base_vpk = Path(cfg["deadlock_vpk"])
    src = Path(src_str).expanduser().resolve()
    if not src.is_file() or src.suffix.lower() not in (".vpk", ".zip"):
        print(f"Skin file must be a .vpk or .zip: {src}", file=sys.stderr)
        return 1
    if not cli.is_file():
        print(f"Source2Viewer-CLI not found at: {cli}", file=sys.stderr)
        return 1
    if not base_vpk.is_file():
        print("No Deadlock game files: set your Deadlock folder (Home or Settings -> Paths).", file=sys.stderr)
        return 1

    skin = snake_case(name or src.stem)
    emit_progress(0.02, f"Copying {src.name}...")
    stage = ensure_safe_output(project_root / "assets" / "_mods" / skin, project_root)
    try:
        mod_vpks = _stage_mod(src, stage)
    except (OSError, zipfile.BadZipFile) as exc:
        print(f"Could not read {src.name}: {exc}", file=sys.stderr)
        return 1
    if not mod_vpks:
        print(f"No .vpk inside {src.name}", file=sys.stderr)
        return 1

    emit_progress(0.06, "Reading the mod...")
    base_models = _vpk_entries(cli, base_vpk, "vmdl_c")
    jobs: list[tuple[Path, str, bool]] = []
    for mv in mod_vpks:
        jobs += [(mv, m, shipped) for m, shipped in touched_hero_models(_vpk_entries(cli, mv), base_models)]
    if not jobs:
        print(f"{src.name} does not change any hero model, material or texture.", file=sys.stderr)
        return 1

    work = ensure_safe_output(project_root / "assets" / "_raw" / f"_skin_{skin}", project_root)
    work.mkdir(parents=True, exist_ok=True)
    overlays: dict[Path, Path | None] = {}
    done: list[Path] = []
    for i, (mv, model, shipped) in enumerate(jobs):
        lo = 0.08 + 0.9 * i / len(jobs)
        hi = 0.08 + 0.9 * (i + 1) / len(jobs)
        pkg: Path | None = mv
        if not shipped:
            if mv not in overlays:
                emit_progress(lo, "Packing texture overlay...")
                models = [m for v, m, sh in jobs if v == mv and not sh]
                overlays[mv] = _build_overlay(cli, mv, base_vpk, models, work / mv.stem)
            pkg = overlays[mv]
            if pkg is None:
                continue
        hero = snake_case(Path(model).stem)
        dest = ensure_safe_output(project_root / "assets" / "heroes" / hero / "skins" / skin, project_root)
        rc = extract_asset(
            cfg, internal_path=model, category="heroes", name=hero, with_animations=True,
            input_vpk_override=pkg, dest_dir_override=dest, npr_vpks=[pkg, base_vpk],
            progress_span=(lo, hi),
        )
        shutil.rmtree(project_root / "assets" / "_raw" / f"_skin_{skin}_{hero}", ignore_errors=True)
        if rc != 0:
            continue
        meta = {
            "name": name or src.stem,
            "hero": hero,
            "model": model,
            "source": src.name,
            "mod_vpk": str(mv.relative_to(project_root)),
        }
        (dest / "skin.json").write_text(json.dumps(meta, indent=2), encoding="utf-8")
        done.append(dest / f"{hero}.glb")

    shutil.rmtree(work, ignore_errors=True)
    if not done:
        print("The skin could not be exported (see logs/).", file=sys.stderr)
        return 1
    for glb in done:
        print(f"SKIN_OK:{glb}", flush=True)
    emit_progress(1.0, "Done")
    return 0
