#!/usr/bin/env python3
"""Put Python and ffmpeg inside a release folder, cut down to what is used.

    bundle_tools.py --stage <release folder> --download      # CI: latest official builds
    bundle_tools.py --stage <release folder> --from tools    # reuse installed copies

The result is <stage>/tools/{python,ffmpeg}/, laid out exactly as the in-app
installer leaves them (so the app shows their version and can update them),
trimmed with scripts/tool_trim.json, plus tools/THIRD_PARTY_TOOLS.md with the
licences and where the source code is.

Source2Viewer-CLI is never bundled (it changes too often; the app downloads and
updates it) and neither is Blender (optional, large, installed from the app).
Downloads are checked against the SHA-256 GitHub publishes.
"""

from __future__ import annotations

import argparse
import fnmatch
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ("python", "ffmpeg")
REPOS = {"python": "astral-sh/python-build-standalone", "ffmpeg": "BtbN/FFmpeg-Builds"}
PYTHON_LINE = "3.12"  # studio/src/tools/release.rs
EXE = {
    ("python", "linux"): "bin/python3",
    ("python", "windows"): "python.exe",
    ("ffmpeg", "linux"): "bin/ffmpeg",
    ("ffmpeg", "windows"): "bin/ffmpeg.exe",
}
# Encoders the Export page and render_video.py ask ffmpeg for.
ENCODERS = ("libx264", "libvpx-vp9", "prores_ks", "aac", "libopus", "pcm_s16le")
VERSION_FILE = ".sof_tool.json"
AGENT = "SourceOpenFilm-packaging"


def host_os() -> str:
    return "windows" if sys.platform == "win32" else "linux"


def refuse_steamapps(path: Path) -> None:
    if any(part.lower() == "steamapps" for part in path.resolve().parts):
        raise SystemExit(f"Safety block: forbidden steamapps path: {path}")


# ── Trimming (same matching as studio/src/tools/trim.rs) ──

def collect(folder: Path, segments: list[str], out: list[Path]) -> None:
    if not segments:
        return
    segment, rest = segments[0], segments[1:]
    try:
        entries = list(os.scandir(folder))
    except OSError:
        return
    if segment == "**":
        collect(folder, rest, out)
        for e in entries:
            if e.is_dir(follow_symlinks=False):
                collect(Path(e.path), segments, out)
        return
    for e in entries:
        if not fnmatch.fnmatchcase(e.name, segment):
            continue
        if not rest:
            out.append(Path(e.path))
        elif e.is_dir(follow_symlinks=False):
            collect(Path(e.path), rest, out)


def trim(tool: str, folder: Path) -> None:
    patterns = json.loads((ROOT / "scripts/tool_trim.json").read_text(encoding="utf-8")).get(tool, [])
    for pattern in patterns:
        found: list[Path] = []
        collect(folder, pattern.split("/"), found)
        for p in found:
            if p.is_dir() and not p.is_symlink():
                shutil.rmtree(p, ignore_errors=True)
            else:
                p.unlink(missing_ok=True)


# ── Download ──

def open_url(url: str):
    headers = {"User-Agent": AGENT}
    token = os.environ.get("GITHUB_TOKEN")
    if token and url.startswith("https://api.github.com/"):
        headers["Authorization"] = f"Bearer {token}"
    return urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=60)


def wanted(tool: str, system: str, name: str) -> bool:
    if tool == "ffmpeg":
        return name == {"windows": "ffmpeg-master-latest-win64-gpl.zip", "linux": "ffmpeg-master-latest-linux64-gpl.tar.xz"}[system]
    triple = {"windows": "x86_64-pc-windows-msvc", "linux": "x86_64-unknown-linux-gnu"}[system]
    return name.startswith(f"cpython-{PYTHON_LINE}.") and name.endswith(f"-{triple}-install_only_stripped.tar.gz")


def latest(tool: str, system: str) -> dict:
    with open_url(f"https://api.github.com/repos/{REPOS[tool]}/releases/latest") as r:
        release = json.load(r)
    assets = sorted((a for a in release["assets"] if wanted(tool, system, a["name"])), key=lambda a: a["name"])
    if not assets:
        raise SystemExit(f"{tool}: no file for {system} in release {release.get('tag_name')}")
    asset = assets[-1]
    digest = asset.get("digest") or ""
    if not digest.startswith("sha256:"):
        raise SystemExit(f"{tool}: GitHub publishes no SHA-256 for {asset['name']}")
    name, tag = release.get("name") or "", release["tag_name"]
    if tool == "python":
        label = asset["name"].removeprefix("cpython-").split("+")[0]
    else:
        label = name.partition("(")[2].partition(")")[0] or tag
    return {"tag": tag, "label": label, "asset": asset["name"], "sha256": digest[7:].lower(), "url": asset["browser_download_url"]}


def unpack(archive: Path, dest: Path) -> None:
    dest.mkdir(parents=True)
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as z:
            for name in z.namelist():
                target = (dest / name).resolve()
                if not target.is_relative_to(dest.resolve()):
                    raise SystemExit(f"unsafe path in {archive.name}: {name}")
            z.extractall(dest)
    else:
        with tarfile.open(archive) as t:
            t.extractall(dest, filter="data")
    only = list(dest.iterdir())
    if len(only) == 1 and only[0].is_dir():
        flat = dest.with_name(dest.name + ".flat")
        only[0].rename(flat)
        dest.rmdir()
        flat.rename(dest)


def download(tool: str, system: str, dest: Path) -> None:
    if tool == "python" and system != host_os():
        raise SystemExit("python: numpy and pillow can only be installed when packaging on the same system")
    info = latest(tool, system)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        archive = Path(tmp) / info["asset"]
        digest = hashlib.sha256()
        with open_url(info["url"]) as r, archive.open("wb") as out:
            while block := r.read(1 << 16):
                digest.update(block)
                out.write(block)
        if digest.hexdigest() != info["sha256"]:
            raise SystemExit(f"{tool}: SHA-256 mismatch for {info['asset']}")
        unpack(archive, Path(tmp) / tool)
        (Path(tmp) / tool).rename(dest)
    if tool == "python":
        subprocess.run(
            [str(dest / EXE[tool, system]), "-m", "pip", "install", "--disable-pip-version-check",
             "--no-warn-script-location", "--only-binary=:all:", "-r", str(ROOT / "scripts/requirements.txt")],
            check=True,
        )
    record = {k: info[k] for k in ("tag", "label", "asset", "sha256")}
    record["installed_at_unix"] = int(time.time())
    (dest / VERSION_FILE).write_text(json.dumps(record, indent=2), encoding="utf-8")


# ── Checks and notices ──

def output_of(args: list[str]) -> str:
    done = subprocess.run(args, capture_output=True, text=True, env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})
    if done.returncode != 0:
        raise SystemExit(f"{' '.join(args[:3])} failed after trimming:\n{done.stderr}")
    return done.stdout


def check(tool: str, exe: Path) -> str:
    """The trimmed tool still does what the app asks of it; returns its version line."""
    if tool == "ffmpeg":
        encoders = {line.split()[1] for line in output_of([str(exe), "-hide_banner", "-encoders"]).splitlines() if len(line.split()) > 1}
        missing = [e for e in ENCODERS if e not in encoders]
        if missing:
            raise SystemExit(f"ffmpeg lacks encoders the app uses: {', '.join(missing)}")
        return output_of([str(exe), "-version"]).splitlines()[0]
    # Everything the scripts import from the standard library and the two packages.
    probe = (
        "import argparse, bisect, collections, contextlib, copy, ctypes, datetime, hashlib, io, json, math, os, pathlib, re, "
        "shutil, stat, struct, subprocess, sys, tarfile, tempfile, threading, time, typing, urllib.request, ssl, zipfile, zlib;"
        "import numpy, PIL.Image;"
        "print(f'Python {sys.version.split()[0]}, NumPy {numpy.__version__}, Pillow {PIL.__version__}')"
    )
    return output_of([str(exe), "-I", "-c", probe]).strip()


def notices(versions: dict[str, str]) -> str:
    lines = [
        "# Third-party tools shipped in this folder",
        "",
        "SourceOpenFilm runs these as separate programs. They keep their own licences.",
        "",
    ]
    if "ffmpeg" in versions:
        line = versions["ffmpeg"]
        commit = line.split("-g")[1].split("-")[0].split()[0] if "-g" in line else ""
        source = f"https://github.com/FFmpeg/FFmpeg/tree/{commit}" if commit else "https://github.com/FFmpeg/FFmpeg"
        lines += [
            "## FFmpeg (ffmpeg/)",
            "",
            f"`{line}`",
            "",
            "Static GPL build by BtbN, licensed GPL-3.0-or-later (text in ffmpeg/LICENSE.txt).",
            f"Corresponding source: {source}; the build scripts and the exact versions of the",
            "bundled libraries (x264, x265, libvpx, opus and others): https://github.com/BtbN/FFmpeg-Builds",
            "",
        ]
    if "python" in versions:
        lines += [
            "## Python (python/)",
            "",
            f"`{versions['python']}`",
            "",
            "CPython, PSF-2.0 licence (python/lib/python3.*/LICENSE.txt on Linux, python/LICENSE.txt on Windows),",
            "built by python-build-standalone: https://github.com/astral-sh/python-build-standalone",
            "(its build also links OpenSSL, SQLite, zlib and other libraries; see that project).",
            "NumPy (BSD-3-Clause) and Pillow (MIT-CMU) keep their licences in their *.dist-info folders.",
            "",
        ]
    lines += ["Removed to save space: see scripts/tool_trim.json.", ""]
    return "\n".join(lines)


def size_mb(folder: Path) -> float:
    return sum(p.lstat().st_size for p in folder.rglob("*") if p.is_file() and not p.is_symlink()) / 1e6


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--stage", required=True, type=Path, help="release folder to add tools/ to")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--download", action="store_true", help="fetch the latest official builds")
    source.add_argument("--from", dest="from_dir", type=Path, help="copy from a folder holding python/ and ffmpeg/")
    parser.add_argument("--os", choices=("linux", "windows"), default=host_os())
    args = parser.parse_args()

    refuse_steamapps(args.stage)
    out = args.stage.resolve() / "tools"
    out.mkdir(parents=True, exist_ok=True)
    versions: dict[str, str] = {}
    for tool in TOOLS:
        dest = out / tool
        if dest.exists():
            raise SystemExit(f"{dest} already exists: start from a clean stage")
        if args.download:
            download(tool, args.os, dest)
        else:
            src = args.from_dir.resolve() / tool
            if not (src / EXE[tool, args.os]).is_file():
                raise SystemExit(f"{src} has no {EXE[tool, args.os]}")
            shutil.copytree(src, dest, symlinks=True)
        before = size_mb(dest)
        trim(tool, dest)
        print(f"{tool}: {before:.0f} MB -> {size_mb(dest):.0f} MB")
        if args.os == host_os():
            versions[tool] = check(tool, dest / EXE[tool, args.os])
            print(f"  {versions[tool]}")
        else:
            record = dest / VERSION_FILE
            versions[tool] = f"{tool} {json.loads(record.read_text())['label']}" if record.is_file() else tool
        trim(tool, dest)  # the check may have left caches
    (out / "THIRD_PARTY_TOOLS.md").write_text(notices(versions), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
