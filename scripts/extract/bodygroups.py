"""A model's bodygroups, read from its decompiled (KV3 text) .vmdl.

Ported from deadlockrigs' tools/bodygroups.py (https://github.com/Sirsyorrz/deadlockrigs,
GPL-3.0-or-later, release 1.8.1).

A bodygroup shows its first choice by default, so meshes only reachable through a
later choice (alternate heads, hero-picker props, reload props) start hidden;
meshes outside every bodygroup are always on.
"""
from __future__ import annotations

import json
import re
import subprocess
from pathlib import Path

_LOD = re.compile(r"_lod\d+$")
_GROUP = r'_class = "BodyGroup"\s*name = "([^"]+)"(.*?)(?=_class = "BodyGroup"\s*name|\Z)'


def mesh_parts(vmdl_text: str) -> dict[str, bool]:
    """mesh name -> visible by default."""
    meshes = [m for m in re.findall(r'_class = "RenderMeshFile"\s*name = "([^"]+)"', vmdl_text) if not _LOD.search(m)]
    default_on: set[str] = set()
    listed: set[str] = set()
    groups = vmdl_text[max(vmdl_text.find('"BodyGroupList"'), 0):]
    for g in re.finditer(_GROUP, groups, re.S):
        choices = [re.findall(r'"([^"]+)"', c) for c in re.findall(r"meshes =\s*\[(.*?)\]", g.group(2), re.S)]
        for i, choice in enumerate(choices):
            listed.update(choice)
            if i == 0:
                default_on.update(choice)
    return {m: m in default_on or m not in listed for m in meshes}


def body_groups(vmdl_text: str) -> list[tuple[str, list[tuple[str, list[str]]]]]:
    """[(group, [(choice, meshes)])] for the bodygroups with a choice to make, LODs left out."""
    out = []
    groups = vmdl_text[max(vmdl_text.find('"BodyGroupList"'), 0):]
    for g in re.finditer(_GROUP, groups, re.S):
        choices = re.findall(r'_class = "BodyGroupChoice"\s*name = "([^"]*)"\s*meshes =\s*\[(.*?)\]', g.group(2), re.S)
        choices = [(c, [m for m in re.findall(r'"([^"]+)"', ms) if not _LOD.search(m)]) for c, ms in choices]
        if len(choices) > 1:
            out.append((g.group(1), choices))
    return out


def export_bodygroups(cli: Path, vpk: Path, game_dir: Path | None, model_path: str, work_dir: Path,
                      out_json: Path) -> Path | None:
    """Decompile `model_path` (a .vmdl, read only) into work_dir and write its
    default mesh visibility and bodygroup choices to out_json."""
    vmdl_c = model_path if model_path.endswith("_c") else model_path + "_c"
    dec = work_dir / "_vmdl"
    dec.mkdir(parents=True, exist_ok=True)
    cmd = [str(cli), "-i", str(vpk), "-f", vmdl_c, "-d", "-o", str(dec)]
    if game_dir is not None and game_dir.is_dir():
        cmd += ["--game", str(game_dir)]
    subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    found = sorted(dec.rglob("*.vmdl"))
    if not found:
        return None
    text = found[0].read_text(encoding="utf-8", errors="replace")
    visible = mesh_parts(text)
    if not visible:
        return None
    payload = {
        "source": model_path,
        "visible": visible,
        "groups": [{"name": g, "choices": [{"name": c, "meshes": m} for c, m in ch]} for g, ch in body_groups(text)],
    }
    out_json.write_text(json.dumps(payload, indent=1), encoding="utf-8")
    # The decompiled vmdl is kept next to the raw export for later readers.
    (work_dir / "model.vmdl").write_text(text, encoding="utf-8")
    return out_json
