#!/usr/bin/env python3
"""Read-only Deadlock VPK extractor powered by Source2Viewer-CLI."""

import argparse
import datetime
import json
import math
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from map_parallax import finish_parallax, parallax_recipe  # noqa: E402
import game_source  # noqa: E402
from bodygroups import export_bodygroups  # noqa: E402

CONFIG_PATH = Path(__file__).resolve().parents[2] / "config" / "paths.json"


def resolve_cli_path(raw: str, root: Path) -> Path:
    p = Path(raw).expanduser()
    if not p.is_absolute():
        p = (root / p).resolve()
    if sys.platform == "win32" and not p.is_file():
        if p.suffix.lower() != ".exe":
            cand = p.with_suffix(".exe")
            if cand.is_file():
                return cand
        fallback = root / "tools" / "source2viewer" / "Source2Viewer-CLI.exe"
        if fallback.is_file():
            return fallback
    return p


def load_config() -> dict:
    root = CONFIG_PATH.parents[1]
    target = CONFIG_PATH if CONFIG_PATH.is_file() else (root / "config" / "paths.example.json")
    with target.open("r", encoding="utf-8") as fh:
        cfg = json.load(fh)
    if cfg.get("project_root") in (".", "", None):
        cfg["project_root"] = str(root)
    for k in ("deadlock_dir", "deadlock_vpk"):
        if k in cfg and isinstance(cfg[k], str):
            p = Path(cfg[k]).expanduser()
            if not p.is_absolute():
                p = (root / p).resolve()
            cfg[k] = str(p)
    if "source2viewer_cli" in cfg and isinstance(cfg["source2viewer_cli"], str):
        cfg["source2viewer_cli"] = str(resolve_cli_path(cfg["source2viewer_cli"], root))
    enforce_clone_only(cfg, root)
    return cfg


def enforce_clone_only(cfg: dict, root: Path) -> None:
    """Read from the clone (vpk_mirror/) when it exists, else from the game's
    install in place. Both are read only (game_source.py); outputs are checked
    by ensure_safe_output, which refuses anything under steamapps."""
    game_source.resolve(cfg, root)


def ensure_safe_output(path: Path, project_root: Path) -> Path:
    resolved = path.resolve()
    root = project_root.resolve()
    if any(part.lower() == "steamapps" for part in resolved.parts):
        raise ValueError(f"Safety block: forbidden path under steamapps: {resolved}")
    if resolved != root and root not in resolved.parents:
        raise ValueError(f"Safety block: output must stay inside {root}: {resolved}")
    return resolved


def snake_case(name: str) -> str:
    stem = Path(name).name
    for suffix in (".vmdl_c", ".vmap_c", ".vpk", ".glb", ".gltf"):
        if stem.endswith(suffix):
            stem = stem[: -len(suffix)]
    cleaned = re.sub(r"[^a-zA-Z0-9]+", "_", stem).strip("_").lower()
    return cleaned or "asset"


def infer_category(vpk_internal_path: str) -> str:
    low = vpk_internal_path.lower().replace("\\", "/")
    if low.endswith(".vmap_c") or low.endswith(".vwrld_c") or low.startswith("maps/") or "/maps/" in low or low.endswith(".vpk"):
        return "maps"
    if low.endswith((".vanim_c", ".vagrp_c", ".vseq_c")) or "/animations/" in low:
        return "animations"
    if ("/heroes/" in low or "/heroes_" in low or low.startswith("models/heroes")) and "props" not in low:
        return "heroes"
    return "props"


def list_vpk(cfg: dict, filter_text: str = "", extensions: str = "vmdl_c,vmap_c") -> int:
    cli = Path(cfg["source2viewer_cli"])
    vpk = Path(cfg["deadlock_vpk"])
    if not cli.is_file():
        project_root = Path(cfg["project_root"])
        bin_hint = "Source2Viewer-CLI.exe and its .dll files" if sys.platform == "win32" else "Source2Viewer-CLI and its .so files"
        print(
            f"Source2Viewer-CLI not found at: {cli}\n"
            f"Place {bin_hint} inside: {project_root / 'tools' / 'source2viewer'}",
            file=sys.stderr,
        )
        return 1
    needle = filter_text.lower()

    # Emit cloned map VPKs first (playable top-level maps before nested scenes/ui maps)
    # so maps like dl_midtown.vpk / street_test.vpk / dl_hideout.vpk are immediately visible.
    printed_maps = 0
    maps_dir = vpk.parent / "maps"
    if maps_dir.is_dir() and ("vmap" in extensions or "vwrld" in extensions or "vpk" in extensions or not extensions):
        rel_maps = sorted(
            (p.relative_to(maps_dir) for p in maps_dir.rglob("*.vpk") if p.is_file()),
            key=lambda rel: (len(rel.parts), rel.as_posix().lower()),
        )
        for rel in rel_maps:
            entry = f"maps/{rel.as_posix()}"
            if not needle or needle in entry.lower():
                print(entry)
                printed_maps += 1

    cmd = [str(cli), "-i", str(vpk), "-l"]
    if extensions:
        cmd.extend(["-e", extensions])

    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    if proc.returncode != 0:
        # pak01_dir.vpk contains models/animations, while compiled maps live in citadel/maps/*.vpk.
        # If we already listed cloned map VPKs and only pak01_dir had no matching extensions, succeed.
        if printed_maps > 0 and "No files matched" in (proc.stdout + proc.stderr):
            return 0
        print(proc.stderr or proc.stdout, file=sys.stderr)
        return proc.returncode

    for line in proc.stdout.splitlines():
        path_only = line.split(" CRC:", 1)[0].strip()
        if path_only and (not needle or needle in path_only.lower()):
            print(path_only)
    return 0


def organize_export(raw_dir: Path, dest_dir: Path, asset_name: str) -> Path | None:
    dest_dir.mkdir(parents=True, exist_ok=True)

    primary_asset: Path | None = None
    # First copy binary/texture companions so .gltf URIs resolve cleanly.
    for file in sorted(raw_dir.rglob("*")):
        if not file.is_file() or file.name.endswith("_physics.glb") or file.name.endswith("_physics.gltf"):
            continue
        ext = file.suffix.lower()
        if ext == ".glb":
            target = dest_dir / f"{asset_name}.glb" if primary_asset is None else dest_dir / file.name
            shutil.copy2(file, target)
            if primary_asset is None:
                primary_asset = target
        elif ext == ".gltf":
            # Keep original filename if accompanied by .bin, or rename if single .gltf.
            target = dest_dir / file.name
            shutil.copy2(file, target)
            if primary_asset is None:
                primary_asset = target
        elif ext in {".bin", ".png", ".jpg", ".jpeg", ".tga", ".webp"}:
            # Source2Viewer-CLI stores relative image and .bin URIs next to the .glb/.gltf
            shutil.copy2(file, dest_dir / file.name)
    return primary_asset


def resolve_map_vpk_entry(cli: Path, map_vpk: Path, internal_path: str) -> str:
    """Find the exact .vmap_c (or fallback world.vwrld_c) inside a map .vpk."""
    expected = internal_path[:-4] + ".vmap_c"
    proc = subprocess.run(
        [str(cli), "-i", str(map_vpk), "-l", "-e", "vmap_c,vwrld_c"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if proc.returncode != 0:
        return expected
    entries = [line.split(" CRC:", 1)[0].strip() for line in proc.stdout.splitlines() if line.strip()]
    for e in entries:
        if e.lower() == expected.lower():
            return e
    for e in entries:
        if e.lower().endswith(".vmap_c"):
            return e
    for e in entries:
        if e.lower().endswith("world.vwrld_c"):
            return e
    for e in entries:
        if e.lower().endswith(".vwrld_c"):
            return e
    return expected


def _vpk_entries(cli: Path, vpk: Path, extensions: str = "") -> list[str]:
    """Internal paths of a VPK (read-only listing), optionally filtered by extension."""
    cmd = [str(cli), "-i", str(vpk), "-l"]
    if extensions:
        cmd += ["-e", extensions]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    out = []
    for line in proc.stdout.splitlines():
        vp = line.split(" CRC:", 1)[0].strip()
        if vp:
            out.append(vp)
    return out


def emit_progress(frac: float, label: str) -> None:
    clamped = max(0.0, min(1.0, frac))
    print(f"PROGRESS:{clamped:.3f}:{label}", flush=True)


def extract_asset(
    cfg: dict,
    internal_path: str,
    category: str | None,
    name: str | None,
    with_animations: bool,
    input_vpk_override: Path | None = None,
    dest_dir_override: Path | None = None,
    npr_vpks: list[Path] | None = None,
    progress_span: tuple[float, float] = (0.0, 1.0),
) -> int:
    """Export one model/map into `assets/<category>/<name>/`.

    The overrides serve skin mods: the model is read from the mod package
    (`input_vpk_override`, base game files still resolve through `--game`),
    written to `dest_dir_override` and its NPR materials looked up in
    `npr_vpks` (priority order)."""
    project_root = Path(cfg["project_root"])
    cli = Path(cfg["source2viewer_cli"])
    deadlock_vpk = Path(cfg["deadlock_vpk"])

    if not cli.is_file():
        print(
            f"Source2Viewer-CLI not found at: {cli}\n"
            f"Place Source2Viewer-CLI and its .so files inside: {project_root / 'tools' / 'source2viewer'}",
            file=sys.stderr,
        )
        return 1

    asset_name = snake_case(name or internal_path)
    cat = category or infer_category(internal_path)

    raw_key = asset_name if dest_dir_override is None else f"_skin_{dest_dir_override.name}_{asset_name}"
    raw_dir = ensure_safe_output(project_root / "assets" / "_raw" / raw_key, project_root)
    dest_dir = ensure_safe_output(dest_dir_override or (project_root / "assets" / cat / asset_name), project_root)
    logs_dir = ensure_safe_output(project_root / "logs", project_root)
    logs_dir.mkdir(parents=True, exist_ok=True)

    span_lo, span_hi = progress_span

    def emit_progress(frac: float, label: str) -> None:  # noqa: F811 - scaled into the caller's span
        globals()["emit_progress"](span_lo + (span_hi - span_lo) * max(0.0, min(1.0, frac)), label)

    emit_progress(0.03, f"Preparing {asset_name}...")

    is_map_vpk = internal_path.startswith("maps/") and internal_path.endswith(".vpk")
    if is_map_vpk:
        input_vpk = deadlock_vpk.parent / internal_path
        if not input_vpk.is_file():
            print(
                f"Cloned map VPK not found: {input_vpk}. Sync/Clone Map VPKs first.",
                file=sys.stderr,
            )
            return 1
        emit_progress(0.06, "Inspecting map VPK...")
        vpk_filter = resolve_map_vpk_entry(cli, input_vpk, internal_path)
        # Large playable maps (e.g. dl_midtown.vpk ~1.1GB) exceed the 2 GiB GLB
        # binary chunk limit, so export them directly as .gltf + .bin.
        prefer_gltf = input_vpk.stat().st_size >= 400 * 1024 * 1024
        export_anims = False
    else:
        input_vpk = input_vpk_override or deadlock_vpk
        vpk_filter = internal_path
        prefer_gltf = False
        export_anims = with_animations and cat != "maps"

    formats_to_try = ["gltf"] if prefer_gltf else ["glb", "gltf"]
    stamp = datetime.datetime.now().strftime("%Y-%m-%d_%H%M%S")
    log_path = logs_dir / f"{stamp}_extract_{asset_name}.log"

    tex_re = re.compile(r"\[(\d+)/(\d+)\]\s+Exported texture:")
    anim_re = re.compile(r"Exporting animation\s+(\d+)/(\d+)", re.IGNORECASE)

    returncode = 1
    captured_lines: list[str] = []
    for idx_fmt, gltf_fmt in enumerate(formats_to_try):
        if raw_dir.exists():
            shutil.rmtree(raw_dir)
        raw_dir.mkdir(parents=True, exist_ok=True)

        cmd = [
            str(cli),
            "-i",
            str(input_vpk),
            "-o",
            str(raw_dir),
            "--gltf_export_format",
            gltf_fmt,
            "--gltf_export_materials",
            "--gltf_textures_adapt",
            "--threads",
            "4",
        ]
        game_dir = deadlock_vpk.parent
        if game_dir.is_dir():
            cmd.extend(["--game", str(game_dir)])
        if vpk_filter:
            cmd.extend(["-f", vpk_filter])
        if export_anims:
            cmd.extend(["--gltf_export_animations", "--gltf_compose_additive"])

        emit_progress(0.08, f"Running Source2Viewer-CLI ({gltf_fmt.upper()})...")
        captured_lines = []
        last_pct = 0.08
        last_emit_work = -100
        mesh_count = 0
        tex_done = 0
        tex_total = 0
        in_physics = False
        # Smooth progress scaling based on VPK size so large maps don't jump to 80% early
        # when Source2Viewer-CLI temporarily reports [3/3] before discovering more materials.
        vpk_mb = (input_vpk.stat().st_size / (1024 * 1024)) if is_map_vpk else 0.0
        work_scale = max(28.0, vpk_mb * 10.0) if is_map_vpk else 28.0

        popen = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            bufsize=1,
            errors="replace",
        )
        assert popen.stdout is not None
        for raw_line in popen.stdout:
            line = raw_line.rstrip("\r\n")
            captured_lines.append(line)

            if "Exporting physics" in line:
                in_physics = True
                last_pct = max(last_pct, 0.89)
                emit_progress(last_pct, "Exporting physics...")
                continue

            if "Writing model to file" in line:
                if "_physics." in line:
                    last_pct = max(last_pct, 0.91)
                    emit_progress(last_pct, "Writing physics...")
                else:
                    last_pct = max(last_pct, 0.86)
                    emit_progress(last_pct, f"Writing {asset_name}.{gltf_fmt}...")
                continue

            if "Dump written to" in line:
                last_pct = max(last_pct, 0.93)
                emit_progress(last_pct, "Finalizing export...")
                continue

            if "Dumping decompiled files" in line:
                last_pct = max(last_pct, 0.10)
                emit_progress(last_pct, "Decompiling VPK...")
                continue

            m_tex = tex_re.search(line)
            if m_tex and not in_physics:
                cur, tot = int(m_tex.group(1)), max(1, int(m_tex.group(2)))
                tex_done = max(tex_done, cur)
                tex_total = max(tex_total, tot)
                work = mesh_count + tex_done * 2
                curve = work / (work + work_scale)
                pct = max(last_pct, min(0.84, 0.10 + 0.74 * curve))
                if pct - last_pct >= 0.01 or work - last_emit_work >= 12 or cur == tot:
                    last_pct = pct
                    last_emit_work = work
                    lbl = (
                        f"Meshes {mesh_count} · Textures {tex_done}/{tex_total}"
                        if mesh_count > 10
                        else f"Textures {tex_done}/{tex_total}"
                    )
                    emit_progress(last_pct, lbl)
                continue

            m_anim = anim_re.search(line)
            if m_anim:
                cur, tot = int(m_anim.group(1)), max(1, int(m_anim.group(2)))
                pct = max(last_pct, min(0.85, 0.70 + 0.15 * (cur / tot)))
                if pct - last_pct >= 0.01 or cur == tot:
                    last_pct = pct
                    emit_progress(last_pct, f"Animations {cur}/{tot}")
                continue

            if "Creating mesh:" in line:
                mesh_count += 1
                work = mesh_count + tex_done * 2
                if mesh_count == 1 or work - last_emit_work >= 40:
                    curve = work / (work + work_scale)
                    pct = max(last_pct, min(0.83, 0.10 + 0.73 * curve))
                    last_pct = pct
                    last_emit_work = work
                    lbl = (
                        f"Meshes {mesh_count} · Textures {tex_done}/{tex_total}"
                        if tex_total > 0
                        else f"Building meshes ({mesh_count})..."
                    )
                    emit_progress(last_pct, lbl)

        returncode = popen.wait()
        combined = "\n".join(captured_lines)
        log_path.write_text(
            f"CMD: {' '.join(cmd)}\nRETURN: {returncode}\n\nOUTPUT:\n{combined}\n",
            encoding="utf-8",
        )
        if returncode == 0:
            break
        # Retry with .gltf only if GLB failed due to the 2 GiB GLB limit.
        if idx_fmt == 0 and ("2GiB" in combined or "Try exporting as .gltf" in combined):
            emit_progress(0.10, "Large map (>2GiB): retrying as .gltf...")
            continue
        break

    if returncode != 0:
        tail = "\n".join(captured_lines[-25:])
        print(f"Extraction failed (see {log_path}):\n{tail}", file=sys.stderr)
        return returncode

    emit_progress(0.94, "Copying files into assets/...")
    primary_glb = organize_export(raw_dir, dest_dir, asset_name)
    if primary_glb is None:
        print(f"No .glb/.gltf generated in {raw_dir}. Check {log_path}", file=sys.stderr)
        return 1

    if is_map_vpk:
        map_slug = Path(internal_path).stem  # the map's own name, whatever the asset is saved as
        sky_vmat, _ = export_map_fx_json(cli, input_vpk, raw_dir, dest_dir / f"{asset_name}.map_fx.json", map_slug)
        export_map_extras(
            cli=cli,
            deadlock_vpk=deadlock_vpk,
            map_vpk=input_vpk,
            dest_dir=dest_dir,
            asset_name=asset_name,
            gltf_path=primary_glb,
            raw_dir=raw_dir,
            sky_vmat=sky_vmat,
            map_slug=map_slug,
        )

    elif cat != "animations":
        if ".vmdl" in internal_path:
            emit_progress(0.955, "Reading bodygroups...")
            try:
                export_bodygroups(cli, input_vpk, deadlock_vpk.parent, internal_path, raw_dir,
                                  dest_dir / f"{asset_name}.bodygroups.json")
            except Exception as exc:  # optional sidecar: never fail the extraction for it
                print(f"Bodygroups skipped: {exc}", file=sys.stderr)
        emit_progress(0.97, "Reading NPR material parameters...")
        try:
            export_npr_materials(cli, npr_vpks or deadlock_vpk, primary_glb, dest_dir, asset_name, raw_dir, internal_path)
        except Exception as exc:  # optional sidecar: never fail the extraction for it
            print(f"NPR material parameters skipped: {exc}", file=sys.stderr)

    emit_progress(1.0, "Done")
    print(f"GLB_OK:{primary_glb}", flush=True)
    print(f"LOG:{log_path}", flush=True)
    return 0


def _parse_vec3(raw: str | None) -> list[float] | None:
    if not raw:
        return None
    m = re.search(r"\[\s*([-\d.e+]+)\s*,\s*([-\d.e+]+)\s*,\s*([-\d.e+]+)\s*\]", raw)
    if not m:
        return None
    return [float(m.group(1)), float(m.group(2)), float(m.group(3))]


# Matches MAX_SHADER_LIGHTS in studio/src/viewport3d/mod.rs.
MAX_MAP_LIGHTS = 64
# Lights at least this bright are kept even when far from the play area.
HERO_LIGHT_LUMENS = 50000.0


def _source_forward(angles: list[float] | None) -> list[float] | None:
    """Source [pitch, yaw, roll] → unit forward vector in studio axes ([y, z, x])."""
    if not angles:
        return None
    p_r = math.radians(angles[0])
    y_r = math.radians(angles[1])
    fx = math.cos(p_r) * math.cos(y_r)
    fy = math.cos(p_r) * math.sin(y_r)
    fz = -math.sin(p_r)
    return [round(fy, 4), round(fz, 4), round(fx, 4)]


def _f(kv: dict, key: str, default: float) -> float:
    try:
        return float((kv.get(key) or str(default)).strip('"'))
    except ValueError:
        return default


def _map_light_entry(cls: str, kv: dict, pos: list[float]) -> dict | None:
    """One Source 2 light entity → studio light (lumens-calibrated, with spot cone)."""
    col_v = _parse_vec3(kv.get("color")) or [255.0, 235.0, 200.0]
    col = [round(max(0.0, min(1.0, c / 255.0)), 3) for c in col_v]
    if cls == "light_environment":
        bright = _f(kv, "brightness", 1.0)
        entry = {
            "name": cls,
            "kind": "sun",
            "pos": pos,
            "color": col,
            "intensity": round(max(0.15, min(2.0, bright * 1.3)), 3),
            "range": 48.0,
        }
        ang = _parse_vec3(kv.get("angles"))
        fwd = _source_forward(ang)
        if fwd:
            dx, dy, dz = (-fwd[0], -fwd[1], -fwd[2])
            if dy < 0.08:
                dy = abs(dy) if abs(dy) > 0.08 else 0.35
            nrm = math.sqrt(dx * dx + dy * dy + dz * dz) or 1.0
            entry["dir"] = [round(dx / nrm, 4), round(dy / nrm, 4), round(dz / nrm, 4)]
        return entry

    lumens = _f(kv, "brightness_lumens", 0.0)
    if lumens <= 0.0:
        # Older entities: brightness is an exposure value (EV) around 100 lm.
        lumens = 100.0 * (2.0 ** max(-8.0, min(8.0, _f(kv, "brightness", 0.0))))
    lumens *= max(0.0, _f(kv, "brightnessscale", 1.0))
    if lumens < 1.0:
        return None
    # Photometric → shader units: perceptual compression keeps candles (~40 lm)
    # subtle and the green ritual light / moon shaft (2000–3800 lm) strong.
    intensity = round(max(0.03, min(6.0, (lumens / 500.0) ** 0.75)), 3)
    # Landmark lights (e.g. the green beacon on the backdrop tower, ~77M lm)
    # reach hundreds of metres; ordinary lights stay within a room.
    max_range = 600.0 if lumens >= HERO_LIGHT_LUMENS else 40.0
    rng_m = round(max(1.0, min(max_range, _f(kv, "range", 256.0) * 0.0254)), 2)
    entry = {
        "name": cls,
        "kind": "point",
        "pos": pos,
        "color": col,
        "intensity": intensity,
        "range": rng_m,
        "lumens": round(lumens, 1),
    }

    fwd = _source_forward(_parse_vec3(kv.get("angles")))
    outer = inner = None
    if cls == "light_omni2":
        o = _f(kv, "outer_angle", 180.0)
        if o < 179.0:
            outer, inner = o, min(_f(kv, "inner_angle", o * 0.5), o - 0.5)
    elif cls == "light_barn":
        outer, inner = 60.0, 35.0
    elif cls == "light_rect":
        outer, inner = 80.0, 50.0
    if fwd and outer is not None:
        entry["spot"] = {"dir": fwd, "inner_deg": round(inner, 2), "outer_deg": round(outer, 2)}
    return entry


def export_map_fx_json(cli: Path, map_vpk: Path, raw_dir: Path, out_json: Path,
                       map_slug: str | None = None) -> tuple[str | None, dict | None]:
    """Extract numeric light, fog, sky reference, and particle descriptors from default_ents.

    `map_slug` is the map's name inside the VPK when the asset is saved under another one
    (a variant such as `dl_hideout_winter` reads `maps/dl_hideout/...`)."""
    vents_dir = raw_dir / "_vents_tmp"
    if vents_dir.exists():
        shutil.rmtree(vents_dir)
    vents_dir.mkdir(parents=True, exist_ok=True)
    sky_vmat: str | None = None
    fog_info: dict | None = None
    try:
        proc = subprocess.run(
            [str(cli), "-i", str(map_vpk), "-e", "vents_c", "-o", str(vents_dir), "-d"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        if proc.returncode != 0:
            return None, None
        vents_files = list(vents_dir.rglob("*.vents"))
        if not vents_files:
            return None, None
        txt = vents_files[0].read_text(encoding="utf-8", errors="replace")
        # Baked game lighting (HDR lightmap, probes, runtime lights) for the studio's game look.
        try:
            sys.path.insert(0, str(Path(__file__).resolve().parent))
            import map_lighting

            slug = out_json.name.split(".map_fx.json")[0]
            map_lighting.export_map_lighting(cli, map_vpk, map_slug or slug, out_json.parent, txt, out_name=slug)
        except Exception as exc:  # keep the legacy extraction working
            print(f"map lighting skipped: {exc}", file=sys.stderr)
        # The map's particle effects, baked by the vendored Deadlock Bridge simulator.
        try:
            import map_particles

            map_particles.bake_map(map_slug or slug, out_json.parent / f"{slug}.map_particles.json", 30.0,
                                   lambda m: print(m, file=sys.stderr))
        except Exception as exc:  # the studio falls back to the map_fx emitters
            print(f"map particles skipped: {exc}", file=sys.stderr)
        lights: list[dict] = []
        particles: list[dict] = []
        anchors: list[list[float]] = []
        for blk in re.split(r"^====\d+====\s*$", txt, flags=re.M):
            blk = blk.strip()
            if not blk:
                continue
            kv: dict[str, str] = {}
            for line in blk.splitlines():
                m = re.match(r"^(\S+)\s+(.*)$", line.strip())
                if m:
                    kv[m.group(1)] = m.group(2).strip()
            cls = kv.get("classname", "").strip('"')
            if cls == "env_sky" and sky_vmat is None:
                m_sky = re.search(r'resource_name:"([^"]+)"', kv.get("skyname", ""))
                if m_sky:
                    sky_vmat = m_sky.group(1)
            elif (
                cls == "env_fog_controller"
                and fog_info is None
                # Disabled controllers (e.g. both in dl_hideout) must not fog the map:
                # applying them turned every distant mesh (the backdrop tower) black.
                and kv.get("fogenable", "false").strip('"').lower() in ("true", "1")
            ):
                fc = _parse_vec3(kv.get("fogcolor")) or [0.0, 9.0, 24.0]
                try:
                    fstart = float((kv.get("fogstart") or "1250").strip('"')) * 0.0254
                    fend = float((kv.get("fogend") or "20000").strip('"')) * 0.0254
                    fdens = float((kv.get("fogmaxdensity") or "0.85").strip('"'))
                except ValueError:
                    fstart, fend, fdens = 30.0, 500.0, 0.75
                fog_info = {
                    "color": [round(max(0.0, min(1.0, c / 255.0)), 4) for c in fc],
                    "start_m": round(max(4.0, fstart), 2),
                    "end_m": round(max(40.0, fend), 2),
                    "max_density": round(max(0.0, min(1.0, fdens)), 3),
                }
            org = _parse_vec3(kv.get("origin"))
            if not org:
                continue
            pos = [round(org[1] * 0.0254, 3), round(org[2] * 0.0254, 3), round(org[0] * 0.0254, 3)]
            if cls in ("info_citadel_hideout_interest_point", "info_team_spawn"):
                anchors.append(pos)
            if cls in ("light_omni2", "light_barn", "light_rect", "light_environment"):
                if kv.get("enabled", "true").strip('"').lower() == "false":
                    continue
                entry = _map_light_entry(cls, kv, pos)
                if entry:
                    lights.append(entry)
            elif cls == "info_particle_system":
                if kv.get("start_active", "true").strip('"').lower() == "false":
                    continue
                fx = kv.get("effect_name", "").lower()
                if "candle" in fx:
                    particles.append({"name": "Candle", "pos": pos, "color": [1.0, 0.68, 0.25], "scale": 0.13, "count": 10, "speed": 0.22, "gravity": 0.55, "lifetime": 0.65, "spread": 0.22, "additive": True})
                elif "fire" in fx:
                    particles.append({"name": "Fire", "pos": pos, "color": [1.0, 0.52, 0.14], "scale": 0.28, "count": 36, "speed": 0.85, "gravity": 1.3, "lifetime": 1.2, "spread": 0.55, "additive": True})
                elif "smoke" in fx:
                    particles.append({"name": "Smoke", "pos": pos, "color": [0.60, 0.72, 0.74], "scale": 0.34, "count": 20, "speed": 0.35, "gravity": 0.45, "lifetime": 2.0, "spread": 0.55, "additive": False})
                elif "fortune" in fx or "findingmatch" in fx or "magic" in fx:
                    particles.append({"name": "Mystic", "pos": pos, "color": [0.22, 0.96, 0.62], "scale": 0.22, "count": 30, "speed": 0.45, "gravity": 0.25, "lifetime": 1.4, "spread": 0.85, "additive": True})
        if not any(l["kind"] == "sun" for l in lights):
            lights.insert(0, {
                "name": "Skylight Sun",
                "kind": "sun",
                "pos": [0.0, 12.0, 0.0],
                "dir": [0.26, 0.84, -0.48],
                "color": [0.46, 0.62, 0.92],
                "intensity": 0.65,
                "range": 48.0,
            })
        if anchors and len(lights) > MAX_MAP_LIGHTS:
            def _min_dist(l: dict) -> float:
                if l["kind"] == "sun":
                    return -2.0
                if l.get("lumens", 0.0) >= HERO_LIGHT_LUMENS:
                    return -1.0
                px, py, pz = l["pos"]
                return min((px - ax) ** 2 + (py - ay) ** 2 + (pz - az) ** 2 for ax, ay, az in anchors)
            lights.sort(key=_min_dist)
        if anchors and len(particles) > 48:
            def _min_pdist(pt: dict) -> float:
                px, py, pz = pt["pos"]
                return min((px - ax) ** 2 + (py - ay) ** 2 + (pz - az) ** 2 for ax, ay, az in anchors)
            particles.sort(key=_min_pdist)
        if lights or particles or fog_info:
            payload: dict = {"lights": lights[:MAX_MAP_LIGHTS], "particles": particles[:48]}
            if fog_info:
                payload["fog"] = fog_info
            out_json.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    finally:
        if vents_dir.exists():
            shutil.rmtree(vents_dir, ignore_errors=True)
    return sky_vmat, fog_info


def _read_gltf_material_names(gltf_path: Path) -> list[str]:
    if gltf_path.suffix.lower() == ".glb":
        with gltf_path.open("rb") as fp:
            hdr = fp.read(20)
            if len(hdr) < 20:
                return []
            _magic, _ver, _length, clen, _ctype = struct.unpack("<5I", hdr)
            j = json.loads(fp.read(clen).decode("utf-8", errors="replace"))
    else:
        j = json.loads(gltf_path.read_text(encoding="utf-8", errors="replace"))
    return sorted({m.get("name", "").strip() for m in j.get("materials", []) if m.get("name", "").strip()})


def _vtex_ref_to_compiled(raw_tex: str) -> str:
    p = raw_tex.strip().strip('"').replace("\\", "/")
    if not p or p.startswith("["):
        return ""
    # .vmat references sometimes omit _c or point to intermediate *_Color1.png names;
    # resolve via stem hash in VPK when needed.
    return p


def _resize_png_cap(src: Path, dst: Path, max_dim: int) -> bool:
    dst.parent.mkdir(parents=True, exist_ok=True)
    try:
        from PIL import Image
        with Image.open(src) as im:
            im_rgba = im.convert("RGBA")
            if im_rgba.width > max_dim or im_rgba.height > max_dim:
                resample = getattr(Image, "Resampling", Image).BILINEAR
                im_rgba.thumbnail((max_dim, max_dim), resample)
            im_rgba.save(dst, format="PNG")
        return True
    except Exception:
        shutil.copy2(src, dst)
        return True


def normalize_sky_faces(dest_dir: Path, target: float = 225.0) -> float:
    """Re-expose the 6 `skybox_*.png` faces together.

    Sky cubemaps are HDR; decoding them with ForceLDR leaves night / storm skies
    almost black (dl_hideout averages rgb 7,7,12). Scale every face by one
    common factor so the 99.5th-percentile brightness lands at `target`.
    Returns the factor applied (1.0 = untouched).
    """
    try:
        from PIL import Image
    except Exception:
        return 1.0
    faces = [dest_dir / f"skybox_{f}.png" for f in ("ft", "bk", "lf", "rt", "up", "dn")]
    faces = [f for f in faces if f.is_file()]
    if not faces:
        return 1.0
    values: list[int] = []
    for f in faces:
        with Image.open(f) as im:
            values.extend(im.convert("L").tobytes())
    values.sort()
    p995 = values[min(len(values) - 1, int(len(values) * 0.995))]
    if p995 <= 0 or p995 >= target * 0.8:
        return 1.0
    scale = min(16.0, target / p995)
    for f in faces:
        with Image.open(f) as im:
            rgba = im.convert("RGBA")
        r, g, b, a = rgba.split()
        lut = [min(255, int(round(v * scale))) for v in range(256)]
        Image.merge("RGBA", (r.point(lut), g.point(lut), b.point(lut), a)).save(f, format="PNG")
    return scale


def export_map_extras(
    cli: Path,
    deadlock_vpk: Path,
    map_vpk: Path,
    dest_dir: Path,
    asset_name: str,
    gltf_path: Path,
    raw_dir: Path,
    sky_vmat: str | None = None,
    map_slug: str | None = None,
) -> None:
    """Extract map lightmaps, cubemap skybox, and missing VMAT overlay/glass/emissive layers."""
    extras_tmp = raw_dir / "_extras_tmp"
    if extras_tmp.exists():
        shutil.rmtree(extras_tmp)
    extras_tmp.mkdir(parents=True, exist_ok=True)

    try:
        # 1. Baked Lightmaps from map VPK (converted to fast 2048x2048 LDR PNGs)
        lm_dir = extras_tmp / "lm"
        lm_filter = ",".join([
            f"maps/{map_slug or asset_name}/lightmaps/directional_irradiance_sh2_dc.vtex_c",
            f"maps/{map_slug or asset_name}/lightmaps/direct_light_shadows.vtex_c",
        ])
        subprocess.run(
            [str(cli), "-i", str(map_vpk), "-f", lm_filter, "-d", "--texture_decode_flags", "ForceLDR", "-o", str(lm_dir)],
            capture_output=True, text=True, errors="replace", check=False,
        )
        for src_name, dst_name in [
            ("directional_irradiance_sh2_dc.png", "lightmap_irradiance.png"),
            ("direct_light_shadows.png", "lightmap_shadows.png"),
        ]:
            hits = list(lm_dir.rglob(src_name))
            if hits:
                _resize_png_cap(hits[0], dest_dir / dst_name, 2048)

        # 2. Skybox 6-face cubemap from env_sky material
        if deadlock_vpk.is_file():
            sky_tex_vtex = None
            if sky_vmat:
                sky_vmat_c = sky_vmat if sky_vmat.endswith(".vmat_c") else f"{sky_vmat}_c"
                r = subprocess.run(
                    [str(cli), "-i", str(deadlock_vpk), "-f", sky_vmat_c, "-d", "-o", "-"],
                    capture_output=True, text=True, encoding="utf-8", errors="replace", check=False,
                )
                m = re.search(r'"(?:g_tSkyTexture|SkyTexture)"\s+"([^"]+)"', r.stdout)
                if m:
                    tref = m.group(1).strip().replace("\\", "/")
                    tref_clean = re.sub(r"_SkyTexture\.[a-zA-Z0-9]+$", "", tref, flags=re.I)
                    if tref_clean.lower().endswith((".vtex", ".exr", ".png", ".tga", ".psd")):
                        tref_clean = tref_clean.rsplit(".", 1)[0]
                    sky_tex_vtex = tref_clean if tref_clean.endswith(".vtex_c") else f"{tref_clean}.vtex_c"
            if sky_tex_vtex:
                sky_tmp = extras_tmp / "sky"
                subprocess.run(
                    [str(cli), "-i", str(deadlock_vpk), "-f", sky_tex_vtex, "-d", "--texture_decode_flags", "ForceLDR", "-o", str(sky_tmp)],
                    capture_output=True, text=True, errors="replace", check=False,
                )
                for face in ("ft", "bk", "lf", "rt", "up", "dn"):
                    fhits = list(sky_tmp.rglob(f"*_{face}.png"))
                    if fhits:
                        _resize_png_cap(fhits[0], dest_dir / f"skybox_{face}.png", 1024)
                normalize_sky_faces(dest_dir)

            # 3. Material recipes (F_GLASS, F_USE_NPR_LIGHTING, g_fVertexColorStrength1,
            #    TextureColorWorldOverlay, TextureColor2 / SelfIllumMask2 on layered shaders)
            mat_names = _read_gltf_material_names(gltf_path)
            if mat_names:
                lst_vmat = subprocess.run(
                    [str(cli), "-i", str(deadlock_vpk), "-l", "-e", "vmat_c"],
                    capture_output=True, text=True, encoding="utf-8", errors="replace", check=False,
                )
                vmat_by_stem: dict[str, str] = {}
                for line in lst_vmat.stdout.splitlines():
                    p = line.split(" CRC:", 1)[0].strip()
                    if p.endswith(".vmat_c"):
                        stem = Path(p).name[:-7].lower()
                        vmat_by_stem.setdefault(stem, p)
                matched_vmats = sorted({vmat_by_stem[n.lower()] for n in mat_names if n.lower() in vmat_by_stem})
                if matched_vmats:
                    vmat_tmp = extras_tmp / "vmats"
                    for i in range(0, len(matched_vmats), 40):
                        chunk = ",".join(matched_vmats[i : i + 40])
                        subprocess.run(
                            [str(cli), "-i", str(deadlock_vpk), "-f", chunk, "-d", "--threads", "4", "-o", str(vmat_tmp)],
                            capture_output=True, text=True, errors="replace", check=False,
                        )
                    # Build lookup of all .vtex_c in pak01_dir once so *.png hints in .vmat map cleanly to .vtex_c
                    lst_vtex = subprocess.run(
                        [str(cli), "-i", str(deadlock_vpk), "-l", "-e", "vtex_c"],
                        capture_output=True, text=True, encoding="utf-8", errors="replace", check=False,
                    )
                    vtex_by_key: dict[str, str] = {}
                    for line in lst_vtex.stdout.splitlines():
                        vp = line.split(" CRC:", 1)[0].strip()
                        if vp.endswith(".vtex_c"):
                            vtex_by_key.setdefault(vp[:-7].lower(), vp)

                    def _resolve_vtex(raw_ref: str) -> str | None:
                        if not raw_ref or raw_ref.startswith("["):
                            return None
                        # e.g. "materials/brick/_source/overlay_world_brick_02_psd_813e30eb_ColorWorldOverlay.png"
                        # -> vtex_c path "materials/brick/_source/overlay_world_brick_02_psd_813e30eb.vtex_c"
                        base = raw_ref.strip().replace("\\", "/")
                        low = base.lower()
                        stem_key = re.sub(
                            r"_(?:colorworldoverlay|color2|color3|selfillummask2|layer3selfillummask|revealmask2|tintmask1|mask1|mask2)\.[a-z0-9]+$",
                            "",
                            low,
                        )
                        if stem_key in vtex_by_key:
                            return vtex_by_key[stem_key]
                        if "." in low:
                            stem_key = low.rsplit(".", 1)[0]
                            if stem_key in vtex_by_key:
                                return vtex_by_key[stem_key]
                        return None

                    needed_vtex: set[str] = set()
                    recipes: dict[str, dict] = {}
                    for vf in vmat_tmp.rglob("*.vmat"):
                        mname = vf.stem
                        txt = vf.read_text(encoding="utf-8", errors="replace")
                        kv: dict[str, str] = {}
                        for m_kv in re.finditer(r'^\s*"([^"]+)"\s+"([^"]*)"', txt, flags=re.M):
                            kv[m_kv.group(1)] = m_kv.group(2)

                        shader = kv.get("shader", "")
                        is_glass = kv.get("F_GLASS") == "1" or "glass_structure_trans" in mname.lower() or "displaycase_glass" in mname.lower()
                        is_npr = kv.get("F_USE_NPR_LIGHTING") == "1"
                        vcs = float(kv.get("g_fVertexColorStrength1", "1.0") or "1.0")
                        rec: dict = {
                            "shader": shader,
                            "is_glass": is_glass,
                            "is_npr": is_npr,
                            "vertex_color_strength": round(vcs, 3),
                        }
                        # Layer 1 roughness / metalness contrast and brightness (the glTF export leaves
                        # them out): saturate(x * contrast + (brightness - 0.5) * contrast + 0.5).
                        cb = []
                        for key in ("g_vLayerRoughnessContrastBrightness1", "g_vLayerMetalnessContrastBrightness1"):
                            nums = re.findall(r"[-+]?\d*\.?\d+(?:[eE][-+]?\d+)?", kv.get(key) or "")
                            c, b = ([float(x) for x in nums] + [1.0, 0.0][len(nums):])[:2] if nums else (1.0, 0.0)
                            cb += [round(c, 4), round((b - 0.5) * c + 0.5, 4)]
                        if cb != [1.0, 0.0, 1.0, 0.0]:
                            rec["layer_cb"] = cb
                        if kv.get("F_WORLD_OVERLAY") == "1":
                            wo_vtex = _resolve_vtex(kv.get("TextureColorWorldOverlay", ""))
                            if wo_vtex:
                                needed_vtex.add(wo_vtex)
                                try:
                                    tiling_in = float(kv.get("g_flWorldOverlayTiling", "640.0"))
                                except ValueError:
                                    tiling_in = 640.0
                                rec["world_overlay_tex"] = f"map_tex/{Path(wo_vtex).stem}.png"
                                rec["world_overlay_tiling"] = round(max(1.0, tiling_in * 0.0254), 2)

                        # Lit windows / secondary emissive layer on backdrop skyscrapers & windows
                        em2_ref = kv.get("TextureColor2", "")
                        if "environment_parallax_layered" in shader:
                            em2_vtex = _resolve_vtex(em2_ref) or _resolve_vtex(kv.get("TextureColor3", ""))
                            if em2_vtex:
                                needed_vtex.add(em2_vtex)
                                rec["emissive_overlay_tex"] = f"map_tex/{Path(em2_vtex).stem}.png"
                                etint = _parse_vec3(kv.get("g_vEmissiveTint2")) or [1.0, 0.80, 0.65]
                                rec["emissive_overlay_tint"] = [round(c, 3) for c in etint]
                            par = parallax_recipe(kv, _resolve_vtex, needed_vtex)
                            if par:
                                rec["parallax"] = par
                        elif "environment_blend" in shader and kv.get("TextureColor1", "").startswith("["):
                            # Material whose Layer 1 is a flat color vector (1x1 stub in GLB): grab Layer 2 texture!
                            l2_vtex = _resolve_vtex(em2_ref)
                            if l2_vtex and "default_color" not in l2_vtex.lower():
                                needed_vtex.add(l2_vtex)
                                rec["layer2_tex"] = f"map_tex/{Path(l2_vtex).stem}.png"

                        # Additive unlit cards (light shafts, the green glow behind the backdrop tower).
                        if kv.get("F_ADDITIVE_BLEND") == "1":
                            rec["additive"] = True
                            try:
                                rec["unlit_scale"] = round(float(kv.get("g_flUnlitAdditiveScale1", "1.0") or "1.0"), 3)
                            except ValueError:
                                rec["unlit_scale"] = 1.0

                        if is_glass or is_npr or vcs < 0.99 or "world_overlay_tex" in rec or "emissive_overlay_tex" in rec or "layer2_tex" in rec or rec.get("additive"):
                            recipes[mname] = rec

                    if needed_vtex:
                        tex_tmp = extras_tmp / "vtex"
                        vlist = sorted(needed_vtex)
                        for i in range(0, len(vlist), 30):
                            chunk = ",".join(vlist[i : i + 30])
                            subprocess.run(
                                [str(cli), "-i", str(deadlock_vpk), "-f", chunk, "-d", "--texture_decode_flags", "ForceLDR", "-o", str(tex_tmp)],
                                capture_output=True, text=True, errors="replace", check=False,
                            )
                        for png in tex_tmp.rglob("*.png"):
                            _resize_png_cap(png, dest_dir / "map_tex" / f"{png.stem}.png", 1024)

                    finish_parallax(recipes, dest_dir)
                    if recipes:
                        (dest_dir / f"{asset_name}.map_materials.json").write_text(
                            json.dumps(recipes, indent=2), encoding="utf-8"
                        )
    finally:
        if extras_tmp.exists():
            shutil.rmtree(extras_tmp, ignore_errors=True)


# ---------------------------------------------------------------------------
# Per-material NPR parameters (heroes / NPCs / interactive props)
# ---------------------------------------------------------------------------

def _parse_kv_vector(raw: str | None) -> list[float] | None:
    """Parse a vmat vector value such as "[0.33 0.19 0.11 0.0]"."""
    if not raw:
        return None
    raw = raw.strip()
    if not raw.startswith("["):
        return None
    try:
        return [float(x) for x in raw.strip("[]").split()]
    except ValueError:
        return None


def _scalar_or_texture(raw: str | None, default: float) -> tuple[float | None, str | None]:
    """Return (scalar, texture_ref). Default-mask textures collapse to scalars."""
    if not raw:
        return default, None
    vec = _parse_kv_vector(raw)
    if vec:
        return vec[0], None
    low = raw.lower()
    if "default_black" in low:
        return 0.0, None
    if "/default/default_" in low or low.startswith("materials/default/"):
        return 1.0, None
    return None, raw


def parse_npr_vmat(kv: dict[str, str]) -> dict | None:
    """Pull the Deadlock `pbr.vfx` NPR inputs out of a decompiled .vmat.

    Texture inputs that are not engine defaults are returned under `_tex_*` keys
    so the caller can decode them and replace them with an average value.
    """
    if kv.get("F_USE_NPR_LIGHTING") != "1":
        return None
    rec: dict = {}
    # Transmissive colour: vector, default black mask, or a real texture.
    t_raw = kv.get("TextureNprTramsissiveColor1", "")
    t_vec = _parse_kv_vector(t_raw)
    if t_vec and len(t_vec) >= 3:
        rec["transmissive"] = [round(c, 4) for c in t_vec[:3]]
    elif not t_raw or "default_black" in t_raw.lower():
        rec["transmissive"] = [0.0, 0.0, 0.0]
    elif "/default/" in t_raw.lower():
        rec["transmissive"] = [1.0, 1.0, 1.0]
    else:
        rec["_tex_transmissive"] = t_raw
    csb = _parse_kv_vector(kv.get("g_vAlbedoContrastSaturationBrightness1")) or [1.0, 1.0, 1.0]
    rec["albedo_csb"] = [round(c, 4) for c in (csb + [1.0, 1.0, 1.0])[:3]]
    rim, rim_tex = _scalar_or_texture(kv.get("TextureRimLightMask1"), 1.0)
    if rim is not None:
        rec["rim_mask"] = round(rim, 4)
    else:
        rec["_tex_rim_mask"] = rim_tex
    if kv.get("F_DISABLE_NPR_OUTLINE") == "1":
        rec["outline_disabled"] = True
    if kv.get("F_SOLID_COLOR_OUTLINE") == "1":
        tint = _parse_kv_vector(kv.get("g_vSolidOutlineTint")) or [0.1, 0.1, 0.1]
        rec["outline_tint"] = [round(c, 4) for c in tint[:3]]
        om, om_tex = _scalar_or_texture(kv.get("TextureNprOutlineMask1"), 1.0)
        rec["outline_mask"] = round(om, 4) if om is not None else 1.0
    return rec


def _png_average(png: Path) -> list[float] | None:
    try:
        from PIL import Image
        with Image.open(png) as im:
            px = im.convert("RGB").resize((1, 1), getattr(Image, "Resampling", Image).BOX).getpixel((0, 0))
        return [round(c / 255.0, 4) for c in px]
    except Exception:
        return None


def export_npr_materials(
    cli: Path,
    deadlock_vpk: Path | list[Path],
    gltf_path: Path,
    dest_dir: Path,
    asset_name: str,
    work_dir: Path,
    model_internal_path: str = "",
) -> Path | None:
    """Write `<asset>.npr_materials.json` with per-material NPR parameters.

    Matches every glTF material name to the `.vmat_c` of the same stem (preferring
    the model's own folder), decompiles them read-only and keeps the values the
    studio's Deadlock shader consumes.

    `deadlock_vpk` may be a list of packages in priority order (a skin mod
    first, then the base game), so a mod's own materials win.
    """
    mat_names = _read_gltf_material_names(gltf_path)
    if not mat_names:
        return None
    vpks = [Path(v) for v in deadlock_vpk] if isinstance(deadlock_vpk, list) else [Path(deadlock_vpk)]
    model_dir = str(Path(model_internal_path).parent).lower() if model_internal_path else ""
    hero_key = asset_name.lower()
    by_stem: dict[str, list[tuple[int, str]]] = {}
    for prio, vpk in enumerate(vpks):
        for vp in _vpk_entries(cli, vpk, "vmat_c"):
            if vp.endswith(".vmat_c"):
                by_stem.setdefault(Path(vp).name[:-7].lower(), []).append((prio, vp))

    def _pick(paths: list[tuple[int, str]]) -> tuple[int, str]:
        def score(entry: tuple[int, str]) -> tuple:
            prio, vp = entry
            low = vp.lower()
            return (
                -prio,
                bool(model_dir) and low.startswith(model_dir),
                f"/{hero_key}/" in low,
                low.startswith("models/heroes"),
                "_wip" not in low,
            )
        return max(paths, key=score)

    wanted = {n: _pick(by_stem[n.lower()]) for n in mat_names if n.lower() in by_stem}
    if not wanted:
        return None
    vmat_dir = work_dir / "npr_vmats"
    if vmat_dir.exists():
        shutil.rmtree(vmat_dir, ignore_errors=True)
    for prio, vpk in enumerate(vpks):
        vlist = sorted({vp for p, vp in wanted.values() if p == prio})
        for i in range(0, len(vlist), 40):
            subprocess.run(
                [str(cli), "-i", str(vpk), "-f", ",".join(vlist[i : i + 40]), "-d", "-o", str(vmat_dir)],
                capture_output=True, text=True, errors="replace", check=False,
            )

    records: dict[str, dict] = {}
    tex_refs: set[str] = set()
    for mname, (_prio, vp) in wanted.items():
        vf = vmat_dir / (vp[:-2])  # "<path>.vmat"
        if not vf.is_file():
            continue
        kv: dict[str, str] = {}
        for m_kv in re.finditer(r'^\s*"([^"]+)"\s+"([^"]*)"', vf.read_text(encoding="utf-8", errors="replace"), flags=re.M):
            kv[m_kv.group(1)] = m_kv.group(2)
        rec = parse_npr_vmat(kv)
        if rec is None:
            continue
        rec["vmat"] = vp
        for k in ("_tex_transmissive", "_tex_rim_mask"):
            if k in rec:
                tex_refs.add(rec[k])
        records[mname] = rec

    # Non-default mask textures: decode and reduce to their average value.
    if tex_refs:
        vtex: dict[str, tuple[Path, str]] = {}
        for vpk in reversed(vpks):  # higher priority packages overwrite
            for vp in _vpk_entries(cli, vpk, "vtex_c"):
                if vp.endswith(".vtex_c"):
                    vtex[vp[:-7].lower()] = (vpk, vp)

        def _resolve(ref: str) -> tuple[Path, str] | None:
            low = ref.replace("\\", "/").lower()
            low = re.sub(r"_(?:nprtramsissivecolor1|rimlightmask1)\.[a-z0-9]+$", "", low)
            return vtex.get(low) or vtex.get(low.rsplit(".", 1)[0])

        tex_dir = work_dir / "npr_tex"
        avg_by_ref: dict[str, list[float]] = {}
        for ref in tex_refs:
            hit = _resolve(ref)
            if not hit:
                continue
            src_vpk, vt = hit
            subprocess.run(
                [str(cli), "-i", str(src_vpk), "-f", vt, "-d", "--texture_decode_flags", "ForceLDR", "-o", str(tex_dir)],
                capture_output=True, text=True, errors="replace", check=False,
            )
            pngs = list(tex_dir.rglob(f"{Path(vt).name[:-7]}*.png"))
            avg = _png_average(pngs[0]) if pngs else None
            if avg:
                avg_by_ref[ref] = avg
        for rec in records.values():
            ref = rec.pop("_tex_transmissive", None)
            if ref is not None:
                rec["transmissive"] = avg_by_ref.get(ref, [0.0, 0.0, 0.0])
            ref = rec.pop("_tex_rim_mask", None)
            if ref is not None:
                avg = avg_by_ref.get(ref)
                rec["rim_mask"] = round(sum(avg) / 3.0, 4) if avg else 1.0

    if not records:
        return None
    out = dest_dir / f"{asset_name}.npr_materials.json"
    out.write_text(json.dumps(records, indent=2, sort_keys=True), encoding="utf-8")
    return out


def refresh_npr_materials(cfg: dict, glb_path_str: str) -> int:
    """Regenerate `<asset>.npr_materials.json` for an already-extracted model."""
    project_root = Path(cfg["project_root"])
    cli = Path(cfg["source2viewer_cli"])
    deadlock_vpk = Path(cfg["deadlock_vpk"])
    glb_path = Path(glb_path_str).expanduser().resolve()
    if not glb_path.is_file():
        print(f"Model GLB not found: {glb_path}", file=sys.stderr)
        return 1
    ensure_safe_output(glb_path.parent, project_root)
    work = ensure_safe_output(project_root / "assets" / "_raw" / f"_npr_{glb_path.stem}", project_root)
    work.mkdir(parents=True, exist_ok=True)
    try:
        vpks: list[Path] = [deadlock_vpk]
        skin_meta = glb_path.parent / "skin.json"
        if skin_meta.is_file():  # skin: the mod's own materials first
            mod = project_root / json.loads(skin_meta.read_text(encoding="utf-8")).get("mod_vpk", "")
            if mod.is_file():
                vpks.insert(0, mod)
        out = export_npr_materials(cli, vpks, glb_path, glb_path.parent, glb_path.stem, work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    if out is None:
        print(f"No NPR materials found for {glb_path.name}", flush=True)
        return 0
    print(f"NPR_OK:{out}", flush=True)
    return 0


def refresh_map_extras(cfg: dict, glb_path_str: str) -> int:
    """Refresh lightmaps, skybox cubemap, entities FX, and VMAT recipes for an already-extracted map."""
    project_root = Path(cfg["project_root"])
    cli = Path(cfg["source2viewer_cli"])
    deadlock_vpk = Path(cfg["deadlock_vpk"])
    glb_path = Path(glb_path_str).expanduser().resolve()
    if not glb_path.is_file():
        print(f"Map GLB not found: {glb_path}", file=sys.stderr)
        return 1
    asset_name = glb_path.stem
    dest_dir = glb_path.parent
    # A variant saved under another name (`dl_hideout_winter`) still reads its VPK's own name.
    map_slug = asset_name
    while not (deadlock_vpk.parent / "maps" / f"{map_slug}.vpk").is_file() and "_" in map_slug:
        map_slug = map_slug.rsplit("_", 1)[0]
    map_vpk = deadlock_vpk.parent / "maps" / f"{map_slug}.vpk"
    if not map_vpk.is_file():
        print(f"Map VPK not found: {map_vpk}", file=sys.stderr)
        return 1
    raw_dir = ensure_safe_output(project_root / "assets" / "_raw" / f"_refresh_{asset_name}", project_root)
    sky_vmat, _ = export_map_fx_json(cli, map_vpk, raw_dir, dest_dir / f"{asset_name}.map_fx.json", map_slug)
    export_map_extras(
        cli=cli,
        deadlock_vpk=deadlock_vpk,
        map_vpk=map_vpk,
        dest_dir=dest_dir,
        asset_name=asset_name,
        gltf_path=glb_path,
        raw_dir=raw_dir,
        sky_vmat=sky_vmat,
        map_slug=map_slug,
    )
    if raw_dir.exists():
        shutil.rmtree(raw_dir, ignore_errors=True)
    print(f"REFRESH_OK:{dest_dir}", flush=True)
    return 0


def preview_model(cfg: dict, internal_path: str) -> int:
    """Fast lightweight GLB export into assets/_raw/vpk_preview/ for right-pane VPK preview."""
    project_root = Path(cfg["project_root"])
    cli = Path(cfg["source2viewer_cli"])
    deadlock_vpk = Path(cfg["deadlock_vpk"])
    if not cli.is_file():
        print(f"Source2Viewer-CLI not found at: {cli}", file=sys.stderr)
        return 1

    asset_name = snake_case(internal_path)
    preview_root = ensure_safe_output(project_root / "assets" / "_raw" / "vpk_preview" / "models" / asset_name, project_root)
    raw_dir = ensure_safe_output(project_root / "assets" / "_raw" / "vpk_preview" / "_work" / asset_name, project_root)
    cached_glb = preview_root / f"{asset_name}.glb"
    if cached_glb.is_file():
        print(f"PREVIEW_GLB_OK:{cached_glb}", flush=True)
        return 0

    if raw_dir.exists():
        shutil.rmtree(raw_dir)
    raw_dir.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(cli),
        "-i",
        str(deadlock_vpk),
        "-o",
        str(raw_dir),
        "-f",
        internal_path,
        "--gltf_export_format",
        "glb",
        "--gltf_export_materials",
        "--gltf_textures_adapt",
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    if proc.returncode != 0:
        print(proc.stderr or proc.stdout, file=sys.stderr)
        return proc.returncode

    primary_glb = organize_export(raw_dir, preview_root, asset_name)
    if raw_dir.exists():
        shutil.rmtree(raw_dir, ignore_errors=True)
    if primary_glb is None:
        print(f"No preview GLB generated for {internal_path}", file=sys.stderr)
        return 1
    print(f"PREVIEW_GLB_OK:{primary_glb}", flush=True)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="SourceOpenFilm read-only VPK extractor.")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_list = sub.add_parser("list", help="List resources inside Deadlock VPK")
    p_list.add_argument("--filter", default="", help="Substring filter")
    p_list.add_argument("--ext", default="vmdl_c,vmap_c", help="Comma-separated extensions")

    p_ext = sub.add_parser("extract", help="Extract model/map to GLB inside assets/")
    p_ext.add_argument("path", help="Internal VPK path (e.g. models/heroes_staging/haze/haze.vmdl_c)")
    p_ext.add_argument("--category", choices=["heroes", "props", "maps", "animations"], default=None)
    p_ext.add_argument("--name", default=None, help="Target snake_case folder/file name")
    p_ext.add_argument("--no-animations", action="store_true", help="Skip exporting animations")

    p_prev = sub.add_parser("preview", help="Fast cached GLB preview inside assets/_raw/vpk_preview/")
    p_prev.add_argument("path", help="Internal VPK .vmdl_c path")

    p_ref = sub.add_parser("refresh-map", help="Refresh lightmaps, skybox, and VMAT layers for an extracted map GLB")
    p_ref.add_argument("glb", help="Path to existing extracted map .glb/.gltf")

    p_npr = sub.add_parser("refresh-npr", help="Regenerate per-material NPR parameters for an extracted model GLB")
    p_npr.add_argument("glb", help="Path to existing extracted model .glb")

    p_skin = sub.add_parser("extract-skin", help="Import a hero skin mod (.vpk or .zip) into assets/heroes/<hero>/skins/")
    p_skin.add_argument("source", help="Mod .vpk (or a .zip holding it); only read, copied into assets/_mods/")
    p_skin.add_argument("--name", default=None, help="Skin name (defaults to the file name)")

    args = parser.parse_args()
    cfg = load_config()

    if args.cmd == "list":
        return list_vpk(cfg, filter_text=args.filter, extensions=args.ext)
    if args.cmd == "preview":
        return preview_model(cfg, internal_path=args.path)
    if args.cmd == "refresh-map":
        return refresh_map_extras(cfg, glb_path_str=args.glb)
    if args.cmd == "extract-skin":
        from skin_import import extract_skin

        return extract_skin(cfg, src_str=args.source, name=args.name)
    if args.cmd == "refresh-npr":
        return refresh_npr_materials(cfg, glb_path_str=args.glb)
    return extract_asset(
        cfg,
        internal_path=args.path,
        category=args.category,
        name=args.name,
        with_animations=not args.no_animations,
    )


if __name__ == "__main__":
    raise SystemExit(main())
