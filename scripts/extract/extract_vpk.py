#!/usr/bin/env python3
"""Read-only Deadlock VPK extractor powered by Source2Viewer-CLI."""

import argparse
import datetime
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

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
    """Hard safety rule: never read the game's original VPKs. When a clone
    exists (vpk_mirror/), force reads through it and refuse any path that points
    inside a Steam install (steamapps)."""
    mirror_vpk = root / "vpk_mirror" / "game" / "citadel" / "pak01_dir.vpk"
    if mirror_vpk.is_file():
        cfg["deadlock_vpk"] = str(mirror_vpk)
        cfg["vpk_mode"] = "cloned_mirror"
    vpk = Path(cfg.get("deadlock_vpk", ""))
    if any(part.lower() == "steamapps" for part in vpk.parts):
        raise SystemExit(
            "Safety block: refusing to read the game's original VPK. "
            "Clone the Deadlock VPK first (vpk_mirror/)."
        )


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
    low = vpk_internal_path.lower()
    if "heroes" in low:
        return "heroes"
    if low.endswith(".vmap_c") or low.endswith(".vwrld_c") or "maps/" in low or low.endswith(".vpk"):
        return "maps"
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


def emit_progress(frac: float, label: str) -> None:
    clamped = max(0.0, min(1.0, frac))
    print(f"PROGRESS:{clamped:.3f}:{label}", flush=True)


def extract_asset(
    cfg: dict,
    internal_path: str,
    category: str | None,
    name: str | None,
    with_animations: bool,
) -> int:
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

    raw_dir = ensure_safe_output(project_root / "assets" / "_raw" / asset_name, project_root)
    dest_dir = ensure_safe_output(project_root / "assets" / cat / asset_name, project_root)
    logs_dir = ensure_safe_output(project_root / "logs", project_root)
    logs_dir.mkdir(parents=True, exist_ok=True)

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
        input_vpk = deadlock_vpk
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
        ]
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
        export_map_fx_json(cli, input_vpk, raw_dir, dest_dir / f"{asset_name}.map_fx.json")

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


def export_map_fx_json(cli: Path, map_vpk: Path, raw_dir: Path, out_json: Path) -> None:
    """Extract numeric light and particle descriptors from a map's default_ents lump."""
    vents_dir = raw_dir / "_vents_tmp"
    if vents_dir.exists():
        shutil.rmtree(vents_dir)
    vents_dir.mkdir(parents=True, exist_ok=True)
    try:
        proc = subprocess.run(
            [str(cli), "-i", str(map_vpk), "-f", "default_ents.vents_c", "-o", str(vents_dir), "-d"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        if proc.returncode != 0:
            return
        vents_files = list(vents_dir.rglob("*.vents"))
        if not vents_files:
            return
        txt = vents_files[0].read_text(encoding="utf-8", errors="replace")
        lights: list[dict] = []
        particles: list[dict] = []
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
            org = _parse_vec3(kv.get("origin"))
            if not org:
                continue
            pos = [round(org[1] * 0.0254, 3), round(org[2] * 0.0254, 3), round(org[0] * 0.0254, 3)]
            if cls in ("light_omni2", "light_barn", "light_rect", "light_environment"):
                col_v = _parse_vec3(kv.get("color")) or [255.0, 235.0, 200.0]
                col = [round(max(0.0, min(1.0, c / 255.0)), 3) for c in col_v]
                try:
                    bright = float((kv.get("brightness") or "0").strip('"'))
                except ValueError:
                    bright = 0.0
                intensity = round(max(0.35, min(2.4, (2.0 ** max(-4.0, min(2.0, bright))) * 0.85)), 3)
                try:
                    rng_in = float((kv.get("range") or "256").strip('"'))
                except ValueError:
                    rng_in = 256.0
                rng_m = round(max(2.5, min(36.0, rng_in * 0.0254)), 2)
                lights.append({
                    "name": cls,
                    "kind": "sun" if cls == "light_environment" else "point",
                    "pos": pos,
                    "color": col,
                    "intensity": intensity,
                    "range": rng_m,
                })
            elif cls == "info_particle_system":
                if kv.get("start_active", "true").lower() == "false":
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
        if lights or particles:
            out_json.write_text(json.dumps({"lights": lights[:36], "particles": particles[:48]}, indent=2), encoding="utf-8")
    finally:
        if vents_dir.exists():
            shutil.rmtree(vents_dir, ignore_errors=True)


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

    args = parser.parse_args()
    cfg = load_config()

    if args.cmd == "list":
        return list_vpk(cfg, filter_text=args.filter, extensions=args.ext)
    return extract_asset(
        cfg,
        internal_path=args.path,
        category=args.category,
        name=args.name,
        with_animations=not args.no_animations,
    )


if __name__ == "__main__":
    raise SystemExit(main())
