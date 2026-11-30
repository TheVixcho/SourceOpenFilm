#!/usr/bin/env python3
"""Cross-platform GitHub Releases self-updater for SourceOpenFilm (Linux & Windows x64).

Supports two channels configured in Settings -> Updates:
  - "release": Main / Stable Releases only (prerelease == False)
  - "beta":    Beta + Main (both Pre-Release and Release, whichever was published most recently)

Strictly keeps all operations inside the SourceOpenFilm root directory and never touches
steamapps, user config (config/paths.json), vpk_mirror/, scenes/, renders/, or user assets.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import stat
import sys
import tarfile
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

DEFAULT_REPO = "TheVixcho/SourceOpenFilm"
USER_AGENT = "SourceOpenFilm-Updater/0.1.1"


def emit_progress(frac: float, label: str) -> None:
    clamped = max(0.0, min(1.0, frac))
    print(f"PROGRESS:{clamped:.3f}:{label}", flush=True)


def ensure_inside_root(path: Path, root: Path) -> Path:
    resolved = path.resolve()
    root_res = root.resolve()
    if any(part.lower() == "steamapps" for part in resolved.parts):
        raise ValueError(f"Safety block: forbidden steamapps path: {resolved}")
    if resolved != root_res and root_res not in resolved.parents:
        raise ValueError(f"Safety block: path escapes SourceOpenFilm root: {resolved}")
    return resolved


def parse_semver(text: str) -> tuple[int, int, int]:
    m = re.search(r"(\d+)\.(\d+)\.(\d+)", text or "")
    if not m:
        return (0, 0, 0)
    return (int(m.group(1)), int(m.group(2)), int(m.group(3)))


def parse_short_sha(release: dict) -> str:
    body = release.get("body") or ""
    name = release.get("name") or ""
    m = re.search(r"\b([0-9a-f]{7,40})\b", name + "\n" + body)
    return m.group(1)[:7] if m else ""


def parse_iso_ts(ts: str | None) -> float:
    if not ts:
        return 0.0
    try:
        dt = datetime.datetime.fromisoformat(ts.replace("Z", "+00:00"))
        return dt.timestamp()
    except Exception:
        return 0.0


def target_asset_name() -> str:
    return "SourceOpenFilm-windows-x64.zip" if sys.platform == "win32" else "SourceOpenFilm-linux-x64.tar.gz"


def fetch_releases(repo: str) -> list[dict]:
    url = f"https://api.github.com/repos/{repo}/releases?per_page=15"
    req = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": USER_AGENT,
        },
    )
    with urllib.request.urlopen(req, timeout=20) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    if not isinstance(data, list):
        return []
    return [r for r in data if isinstance(r, dict) and not r.get("draft")]


def select_best_release(
    releases: list[dict],
    channel: str,
    asset_name: str,
) -> tuple[dict, dict, dict | None] | None:
    """Pick the newest eligible release for `channel` (`release` or `beta`)
    that contains `asset_name`."""
    allow_prerelease = channel.strip().lower() in ("beta", "prerelease", "all", "beta_main")
    candidates: list[tuple[tuple[int, int, int], float, dict, dict, dict | None]] = []

    for rel in releases:
        is_pre = bool(rel.get("prerelease", False))
        if is_pre and not allow_prerelease:
            continue
        assets = rel.get("assets") or []
        main_asset = next((a for a in assets if a.get("name") == asset_name), None)
        if not main_asset:
            continue
        sha_asset = next((a for a in assets if a.get("name") == "SHA256SUMS.txt"), None)
        ver = parse_semver(f"{rel.get('tag_name', '')} {rel.get('name', '')}")
        pub_ts = parse_iso_ts(rel.get("published_at") or rel.get("created_at"))
        # Prefer newest published timestamp when both beta & main share version, or higher semver first
        candidates.append((ver, pub_ts, rel, main_asset, sha_asset))

    if not candidates:
        return None
    candidates.sort(key=lambda item: (item[0], item[1]), reverse=True)
    _, _, best_rel, best_asset, best_sha = candidates[0]
    return best_rel, best_asset, best_sha


def read_local_build_info(root: Path, fallback_version: str) -> tuple[str, str]:
    vfile = root / "version.json"
    if vfile.is_file():
        try:
            d = json.loads(vfile.read_text(encoding="utf-8"))
            return (
                str(d.get("version") or fallback_version),
                str(d.get("commit") or "")[:7],
            )
        except Exception:
            pass
    return (fallback_version, "")


def compute_update_available(
    local_ver_str: str,
    local_sha: str,
    remote_ver_tuple: tuple[int, int, int],
    remote_sha: str,
    remote_rel: dict,
    local_built_ts: float,
) -> bool:
    local_ver = parse_semver(local_ver_str)
    if remote_ver_tuple > local_ver:
        return True
    if remote_ver_tuple < local_ver:
        return False
    # Same semver: compare commit SHA if known, or compare release published timestamp if newer.
    if remote_sha and local_sha:
        return remote_sha.lower() != local_sha.lower()
    if remote_sha and not local_sha:
        remote_ts = parse_iso_ts(remote_rel.get("published_at") or remote_rel.get("created_at"))
        # For local dev builds without version.json, only offer update if remote build is newer than local binary.
        return remote_ts > (local_built_ts + 60.0) if local_built_ts > 0 else True
    return False


def download_to_file(url: str, dst: Path, start_pct: float, end_pct: float, label: str) -> None:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=60) as resp:
        total = int(resp.headers.get("Content-Length") or 0)
        done = 0
        with dst.open("wb") as fh:
            while True:
                chunk = resp.read(65536)
                if not chunk:
                    break
                fh.write(chunk)
                done += len(chunk)
                if total > 0:
                    frac = start_pct + (end_pct - start_pct) * (done / total)
                    mb_done = done / (1024 * 1024)
                    mb_tot = total / (1024 * 1024)
                    emit_progress(frac, f"{label} ({mb_done:.1f}/{mb_tot:.1f} MB)")


def verify_sha256(archive_path: Path, sha_url: str) -> None:
    req = urllib.request.Request(sha_url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=15) as resp:
        sums_txt = resp.read().decode("utf-8", errors="replace")
    expected = None
    for line in sums_txt.splitlines():
        parts = line.strip().split()
        if len(parts) >= 2 and parts[-1].endswith(archive_path.name):
            expected = parts[0].lower()
            break
    if not expected:
        return
    h = hashlib.sha256()
    with archive_path.open("rb") as fh:
        for block in iter(lambda: fh.read(65536), b""):
            h.update(block)
    actual = h.hexdigest().lower()
    if actual != expected:
        raise RuntimeError(f"SHA256 mismatch for {archive_path.name}: expected {expected}, got {actual}")


def safe_extract(archive_path: Path, dest_dir: Path, root: Path) -> Path:
    dest_dir = ensure_inside_root(dest_dir, root)
    if dest_dir.exists():
        shutil.rmtree(dest_dir)
    dest_dir.mkdir(parents=True, exist_ok=True)

    if archive_path.name.endswith(".zip"):
        with zipfile.ZipFile(archive_path, "r") as zf:
            for member in zf.infolist():
                target = (dest_dir / member.filename).resolve()
                if dest_dir not in target.parents and target != dest_dir:
                    raise RuntimeError(f"Blocked unsafe zip path: {member.filename}")
            zf.extractall(dest_dir)
    else:
        with tarfile.open(archive_path, "r:gz") as tf:
            for member in tf.getmembers():
                target = (dest_dir / member.name).resolve()
                if dest_dir not in target.parents and target != dest_dir:
                    raise RuntimeError(f"Blocked unsafe tar path: {member.name}")
            tf.extractall(dest_dir)

    subdirs = [p for p in dest_dir.iterdir() if p.is_dir()]
    if len(subdirs) == 1 and (subdirs[0] / "config").is_dir():
        return subdirs[0]
    return dest_dir


def copy_tree_overwrite(src: Path, dst: Path, root: Path) -> None:
    ensure_inside_root(dst, root)
    for item in src.rglob("*"):
        rel = item.relative_to(src)
        target = ensure_inside_root(dst / rel, root)
        if item.is_dir():
            target.mkdir(parents=True, exist_ok=True)
        elif item.is_file():
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(item, target)


def replace_running_executable(new_bin: Path, target_exe: Path, root: Path) -> None:
    target_exe = ensure_inside_root(target_exe, root)
    target_exe.parent.mkdir(parents=True, exist_ok=True)

    if sys.platform == "win32":
        backup = target_exe.with_name(target_exe.name + ".old")
        if backup.exists():
            try:
                backup.unlink()
            except OSError:
                pass
        if target_exe.exists():
            os.replace(target_exe, backup)
        shutil.copy2(new_bin, target_exe)
    else:
        tmp_new = target_exe.with_name(target_exe.name + ".new")
        shutil.copy2(new_bin, tmp_new)
        mode = tmp_new.stat().st_mode
        tmp_new.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
        os.replace(tmp_new, target_exe)


def build_check_payload(
    root: Path,
    repo: str,
    channel: str,
    current_version: str,
    exe_path: Path | None,
) -> tuple[dict, dict, dict | None]:
    releases = fetch_releases(repo)
    asset_name = target_asset_name()
    chosen = select_best_release(releases, channel, asset_name)
    local_ver, local_sha = read_local_build_info(root, current_version)
    local_mtime = exe_path.stat().st_mtime if exe_path and exe_path.is_file() else 0.0

    if not chosen:
        return (
            {
                "ok": True,
                "update_available": False,
                "current_version": local_ver,
                "current_sha": local_sha,
                "channel": channel,
                "asset_name": asset_name,
                "message": "No published release found for this platform yet.",
            },
            {},
            None,
        )

    rel, asset, sha_asset = chosen
    tag = str(rel.get("tag_name") or "")
    rel_name = str(rel.get("name") or tag)
    ver_tuple = parse_semver(f"{tag} {rel_name}")
    ver_str = f"{ver_tuple[0]}.{ver_tuple[1]}.{ver_tuple[2]}" if any(ver_tuple) else tag
    remote_sha = parse_short_sha(rel)
    has_update = compute_update_available(local_ver, local_sha, ver_tuple, remote_sha, rel, local_mtime)

    payload = {
        "ok": True,
        "update_available": has_update,
        "current_version": local_ver,
        "current_sha": local_sha,
        "latest_version": ver_str,
        "latest_sha": remote_sha,
        "tag": tag,
        "release_name": rel_name,
        "prerelease": bool(rel.get("prerelease", False)),
        "published_at": str(rel.get("published_at") or rel.get("created_at") or ""),
        "html_url": str(rel.get("html_url") or ""),
        "download_url": str(asset.get("browser_download_url") or ""),
        "asset_name": asset_name,
        "size_bytes": int(asset.get("size") or 0),
        "body": str(rel.get("body") or ""),
    }
    return payload, rel, sha_asset


def cmd_check(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    exe_path = Path(args.exe_path).resolve() if args.exe_path else None
    try:
        payload, _, _ = build_check_payload(
            root, args.repo, args.channel, args.current_version, exe_path
        )
        print("UPDATE_JSON:" + json.dumps(payload), flush=True)
        return 0
    except urllib.error.HTTPError as e:
        print(f"GitHub API HTTP {e.code}: {e.reason}", file=sys.stderr)
        return 1
    except Exception as e:
        print(f"Update check failed: {e}", file=sys.stderr)
        return 1


def cmd_apply(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    exe_path = Path(args.exe_path).resolve() if args.exe_path else (
        root / ("sourceopenfilm.exe" if sys.platform == "win32" else "sourceopenfilm")
    )
    ensure_inside_root(exe_path, root)
    tmp_dir = ensure_inside_root(root / "_update_tmp", root)

    try:
        emit_progress(0.05, "Checking GitHub Releases...")
        payload, _rel, sha_asset = build_check_payload(
            root, args.repo, args.channel, args.current_version, exe_path
        )
        dl_url = payload.get("download_url")
        if not dl_url:
            print("No compatible release archive found to download.", file=sys.stderr)
            return 1

        if tmp_dir.exists():
            shutil.rmtree(tmp_dir)
        tmp_dir.mkdir(parents=True, exist_ok=True)
        archive_path = ensure_inside_root(tmp_dir / payload["asset_name"], root)

        emit_progress(0.12, f"Downloading {payload['asset_name']}...")
        download_to_file(dl_url, archive_path, 0.12, 0.72, "Downloading update")

        if sha_asset and sha_asset.get("browser_download_url"):
            emit_progress(0.75, "Verifying SHA256 checksum...")
            verify_sha256(archive_path, str(sha_asset["browser_download_url"]))

        emit_progress(0.80, "Extracting update files...")
        stage_root = safe_extract(archive_path, tmp_dir / "extracted", root)

        emit_progress(0.88, "Updating scripts, i18n & default animations...")
        for rel_dir in ("config/i18n", "scripts", "addon", "assets/default_animations", "licenses"):
            src_d = stage_root / rel_dir
            if src_d.is_dir():
                copy_tree_overwrite(src_d, root / rel_dir, root)

        for rel_file in ("config/paths.example.json", "version.json", "README.md", "LICENSE"):
            src_f = stage_root / rel_file
            if src_f.is_file():
                dst_f = ensure_inside_root(root / rel_file, root)
                dst_f.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src_f, dst_f)

        emit_progress(0.95, "Installing updated application binary...")
        bin_name = "sourceopenfilm.exe" if sys.platform == "win32" else "sourceopenfilm"
        new_bin = stage_root / bin_name
        if new_bin.is_file():
            replace_running_executable(new_bin, exe_path, root)

        shutil.rmtree(tmp_dir, ignore_errors=True)
        emit_progress(1.0, f"Updated to {payload.get('release_name', payload.get('latest_version', 'latest'))}!")
        print("UPDATE_APPLIED:" + json.dumps(payload), flush=True)
        return 0
    except Exception as e:
        shutil.rmtree(tmp_dir, ignore_errors=True)
        print(f"Auto-update failed: {e}", file=sys.stderr)
        return 1


def main() -> int:
    parser = argparse.ArgumentParser(description="SourceOpenFilm self-updater")
    sub = parser.add_subparsers(dest="cmd", required=True)
    for name in ("check", "apply"):
        p = sub.add_parser(name)
        p.add_argument("--root", required=True)
        p.add_argument("--channel", default="release")
        p.add_argument("--current-version", default="0.1.1")
        p.add_argument("--repo", default=DEFAULT_REPO)
        p.add_argument("--exe-path", default="")
    args = parser.parse_args()
    if args.cmd == "check":
        return cmd_check(args)
    return cmd_apply(args)


if __name__ == "__main__":
    raise SystemExit(main())
