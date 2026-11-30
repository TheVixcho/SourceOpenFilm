#!/usr/bin/env python3
"""List and parse Deadlock .vpcf_c particle systems (read-only via Source2Viewer-CLI)."""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

CONFIG_PATH = Path(__file__).resolve().parents[2] / "config" / "paths.json"


def enforce_clone_only(cfg: dict, root: Path) -> None:
    """Hard safety rule: never read the game's original VPKs directly."""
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


def load_config() -> dict:
    root = CONFIG_PATH.parents[1]
    target = CONFIG_PATH if CONFIG_PATH.is_file() else (root / "config" / "paths.example.json")
    with target.open("r", encoding="utf-8") as fh:
        cfg = json.load(fh)
    if cfg.get("project_root") in (".", "", None):
        cfg["project_root"] = str(root)
    for k in ("deadlock_vpk", "source2viewer_cli"):
        if k in cfg and isinstance(cfg[k], str):
            p = Path(cfg[k]).expanduser()
            if not p.is_absolute():
                p = (root / p).resolve()
            if k == "source2viewer_cli" and sys.platform == "win32" and not p.is_file():
                cand = p.with_suffix(".exe") if p.suffix.lower() != ".exe" else p
                fallback = root / "tools" / "source2viewer" / "Source2Viewer-CLI.exe"
                p = cand if cand.is_file() else (fallback if fallback.is_file() else p)
            cfg[k] = str(p)
    enforce_clone_only(cfg, root)
    return cfg


def snake_case(name: str) -> str:
    stem = Path(name).stem
    cleaned = re.sub(r"[^a-zA-Z0-9]+", "_", stem).strip("_").lower()
    return cleaned or "particle"


def cmd_list(cfg: dict, filter_text: str) -> int:
    cli = cfg["source2viewer_cli"]
    vpk = cfg["deadlock_vpk"]
    proc = subprocess.run(
        [cli, "-i", vpk, "-l", "-e", "vpcf_c"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if proc.returncode != 0:
        print(proc.stderr or proc.stdout, file=sys.stderr)
        return proc.returncode
    needle = filter_text.lower()
    for line in proc.stdout.splitlines():
        p = line.split(" CRC:", 1)[0].strip()
        if p and (not needle or needle in p.lower()):
            print(p)
    return 0


def parse_kv3_particle(text: str, vpk_path: str) -> dict:
    max_p = 32
    m_max = re.search(r"m_nMaxParticles\s*=\s*(\d+)", text)
    if m_max:
        max_p = max(4, min(256, int(m_max.group(1))))

    color = [1.0, 0.72, 0.35]
    m_col = re.search(r"m_(?:ConstantColor|Color1|ColorMin)\s*=\s*\[\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)", text)
    if m_col:
        color = [
            round(int(m_col.group(1)) / 255.0, 3),
            round(int(m_col.group(2)) / 255.0, 3),
            round(int(m_col.group(3)) / 255.0, 3),
        ]

    radius = 0.14
    m_rad = re.search(r"m_flConstantRadius\s*=\s*([0-9.]+)", text)
    if m_rad:
        val = float(m_rad.group(1))
        # Source 2 units (~inches) scaled cleanly to meters
        radius = max(0.03, min(1.2, val * 0.0254 if val > 2.0 else val * 0.15))

    additive = "PARTICLE_OUTPUT_BLEND_MODE_ADD" in text
    is_burst = "C_OP_InstantaneousEmitter" in text and "C_OP_ContinuousEmitter" not in text

    rate = 24.0
    m_rate = re.search(r"m_flEmitRate\s*=\s*\{[^}]*m_flLiteralValue\s*=\s*([0-9.]+)", text, re.S)
    if m_rate:
        rate = max(2.0, min(120.0, float(m_rate.group(1))))
    elif is_burst:
        rate = float(max(8, min(64, max_p)))

    lifetime = 1.6
    m_life = re.search(r"C_INIT_InitFloat.*?m_flRandomMax\s*=\s*([0-9.]+)", text, re.S)
    if m_life:
        val = float(m_life.group(1))
        if 0.1 <= val <= 10.0:
            lifetime = val

    gravity = -1.5 if ("spark" in vpk_path.lower() or "ember" in vpk_path.lower()) else 0.45
    if "smoke" in vpk_path.lower() or "steam" in vpk_path.lower():
        gravity = 0.85

    tex_res = None
    m_tex = re.search(r'm_hTexture\s*=\s*resource:"([^"]+)"', text)
    if m_tex:
        tex_res = m_tex.group(1).strip()
        if not tex_res.endswith("_c"):
            tex_res += "_c"

    return {
        "name": Path(vpk_path).stem,
        "vpk_path": vpk_path,
        "max_particles": max_p,
        "color": color,
        "radius": radius,
        "additive": additive,
        "rate": rate,
        "lifetime": lifetime,
        "gravity": gravity,
        "texture_vpk": tex_res,
    }


def extract_sprite_png(cfg: dict, tex_vpk: str, out_dir: Path) -> str | None:
    cli = cfg["source2viewer_cli"]
    vpk = cfg["deadlock_vpk"]
    out_dir.mkdir(parents=True, exist_ok=True)
    proc = subprocess.run(
        [cli, "-i", vpk, "-f", tex_vpk, "-d", "-o", str(out_dir)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if proc.returncode != 0:
        return None
    pngs = sorted(out_dir.rglob("*.png"))
    return str(pngs[0]) if pngs else None


def cmd_extract(cfg: dict, vpcf_path: str) -> int:
    cli = cfg["source2viewer_cli"]
    vpk = cfg["deadlock_vpk"]
    root = Path(cfg["project_root"])

    proc = subprocess.run(
        [cli, "-i", vpk, "-f", vpcf_path, "-d", "-o", "-"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        print(proc.stderr or f"Failed decompiling {vpcf_path}", file=sys.stderr)
        return 1

    info = parse_kv3_particle(proc.stdout, vpcf_path)
    tex_png = None
    if info["texture_vpk"]:
        dest = root / "assets" / "particles" / snake_case(vpcf_path)
        tex_png = extract_sprite_png(cfg, info["texture_vpk"], dest)
    info["sprite_png"] = tex_png
    print("PARTICLE_JSON:" + json.dumps(info))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Deadlock VPK particle inspector & extractor.")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_list = sub.add_parser("list", help="List .vpcf_c particle paths")
    p_list.add_argument("--filter", default="")

    p_ext = sub.add_parser("extract", help="Decompile .vpcf_c and extract sprite PNG")
    p_ext.add_argument("path", help="Internal VPK .vpcf_c path")

    args = parser.parse_args()
    cfg = load_config()
    if args.cmd == "list":
        return cmd_list(cfg, args.filter)
    return cmd_extract(cfg, args.path)


if __name__ == "__main__":
    raise SystemExit(main())
