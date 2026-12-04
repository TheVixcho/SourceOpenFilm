"""The models a map's particle effects draw (C_OP_RenderModels: the Hideout's fortune teller, her smoke, the
learn room's floating book) as one glTF the studio loads as the map's entity layer, game lit and animated.

Each model is exported by Source2Viewer-CLI (materials and animations, as the rest of the pipeline exports them)
and merged into `<map>.particle_models.glb` under a node with the particle's model-to-world matrix (taken at the
loop's first step), tinted and faded by the particle's colour and alpha. Only one animation per model is kept
(its idle, else its float, else the first), since the entity layer plays every animation it holds at once.
"""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

import numpy as np

UNIT = 0.0254
# Source (x, y, z) -> studio / glTF (y, z, x), as Source2Viewer's exports.
P = np.array([[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]])


def _read_glb(path: Path) -> tuple[dict, bytes]:
    data = path.read_bytes()
    json_len = struct.unpack_from("<I", data, 12)[0]
    j = json.loads(data[20:20 + json_len])
    rest = 20 + json_len
    binary = b""
    if rest + 8 <= len(data):
        bin_len = struct.unpack_from("<I", data, rest)[0]
        binary = data[rest + 8:rest + 8 + bin_len]
    return j, binary


def _write_glb(path: Path, j: dict, binary: bytes) -> None:
    js = json.dumps(j, separators=(",", ":")).encode()
    js += b" " * (-len(js) % 4)
    binary += b"\0" * (-len(binary) % 4)
    total = 12 + 8 + len(js) + 8 + len(binary)
    out = struct.pack("<III", 0x46546C67, 2, total)
    out += struct.pack("<II", len(js), 0x4E4F534A) + js
    out += struct.pack("<II", len(binary), 0x004E4942) + binary
    path.write_bytes(out)


def studio_matrix(m: np.ndarray) -> list[float]:
    """A model-to-world matrix in game units as a glTF node matrix (column-major) in studio metres."""
    out = np.eye(4)
    out[:3, :3] = P @ m[:3, :3] @ P.T
    out[:3, 3] = P @ m[:3, 3] * UNIT
    return [float(x) for x in out.T.reshape(-1)]


def _pick_animation(names: list[str]) -> int | None:
    lowered = [n.lower() for n in names]
    for key in ("idle", "float", "ambient"):
        for i, n in enumerate(lowered):
            if key in n and "test" not in n:
                return i
    for i, n in enumerate(lowered):
        if "test" not in n:
            return i
    return None


def _texture_refs(obj, offset: int):
    """Shift every `{"index": i}` texture reference inside a material by offset."""
    if isinstance(obj, dict):
        for k, v in obj.items():
            if k.endswith("Texture") and isinstance(v, dict) and "index" in v:
                v["index"] += offset
            _texture_refs(v, offset)
    elif isinstance(obj, list):
        for v in obj:
            _texture_refs(v, offset)


class Merger:
    def __init__(self, image_dir: Path, image_prefix: str):
        self.j: dict = {"asset": {"version": "2.0", "generator": "SourceOpenFilm map_particle_models"},
                        "scene": 0, "scenes": [{"nodes": []}], "buffers": [{"byteLength": 0}]}
        self.bin = bytearray()
        self.image_dir = image_dir
        self.image_prefix = image_prefix

    def _list(self, key: str) -> list:
        return self.j.setdefault(key, [])

    def add(self, glb: Path, matrix: list[float], name: str, tint, alpha: float) -> None:
        src, binary = _read_glb(glb)
        base = len(self.bin)
        self.bin += binary
        self.bin += b"\0" * (-len(self.bin) % 4)
        off = {k: len(self.j.get(k, [])) for k in
               ("accessors", "bufferViews", "meshes", "materials", "textures", "images", "samplers", "skins", "nodes")}

        for bv in src.get("bufferViews", []):
            bv = dict(bv, buffer=0, byteOffset=bv.get("byteOffset", 0) + base)
            self._list("bufferViews").append(bv)
        for a in src.get("accessors", []):
            a = dict(a)
            if "bufferView" in a:
                a["bufferView"] += off["bufferViews"]
            self._list("accessors").append(a)
        for img in src.get("images", []):
            img = dict(img)
            if "bufferView" in img:
                img["bufferView"] += off["bufferViews"]
            elif "uri" in img and not img["uri"].startswith("data:"):
                source = glb.parent / img["uri"]
                if source.is_file():
                    shutil.copy2(source, self.image_dir / source.name)
                img["uri"] = f"{self.image_prefix}/{Path(img['uri']).name}"
            self._list("images").append(img)
        self._list("samplers").extend(src.get("samplers", []))
        for t in src.get("textures", []):
            t = dict(t)
            if "source" in t:
                t["source"] += off["images"]
            if "sampler" in t:
                t["sampler"] += off["samplers"]
            self._list("textures").append(t)
        for m in src.get("materials", []):
            m = json.loads(json.dumps(m))
            _texture_refs(m, off["textures"])
            pbr = m.setdefault("pbrMetallicRoughness", {})
            factor = pbr.get("baseColorFactor", [1.0, 1.0, 1.0, 1.0])
            factor = [factor[0] * tint[0], factor[1] * tint[1], factor[2] * tint[2], factor[3] * alpha]
            pbr["baseColorFactor"] = [round(float(x), 5) for x in factor]
            if alpha < 0.999:
                m["alphaMode"] = "BLEND"
            self._list("materials").append(m)
        for mesh in src.get("meshes", []):
            mesh = json.loads(json.dumps(mesh))
            for prim in mesh.get("primitives", []):
                prim["attributes"] = {k: v + off["accessors"] for k, v in prim["attributes"].items()}
                if "indices" in prim:
                    prim["indices"] += off["accessors"]
                if "material" in prim:
                    prim["material"] += off["materials"]
                for target in prim.get("targets", []):
                    for k in target:
                        target[k] += off["accessors"]
            self._list("meshes").append(mesh)
        for s in src.get("skins", []):
            s = dict(s)
            s["joints"] = [n + off["nodes"] for n in s["joints"]]
            if "inverseBindMatrices" in s:
                s["inverseBindMatrices"] += off["accessors"]
            if "skeleton" in s:
                s["skeleton"] += off["nodes"]
            self._list("skins").append(s)
        for n in src.get("nodes", []):
            n = dict(n)
            if "children" in n:
                n["children"] = [c + off["nodes"] for c in n["children"]]
            if "mesh" in n:
                n["mesh"] += off["meshes"]
            if "skin" in n:
                n["skin"] += off["skins"]
            self._list("nodes").append(n)
        anims = src.get("animations", [])
        keep = _pick_animation([a.get("name", "") for a in anims])
        if keep is not None:
            a = json.loads(json.dumps(anims[keep]))
            for ch in a["channels"]:
                ch["target"]["node"] += off["nodes"]
            for smp in a["samplers"]:
                smp["input"] += off["accessors"]
                smp["output"] += off["accessors"]
            a["name"] = f"{name}/{a.get('name', 'anim')}"
            self._list("animations").append(a)
        scene = src.get("scenes", [{}])[src.get("scene", 0)]
        roots = [r + off["nodes"] for r in scene.get("nodes", [])]
        holder = {"name": name, "matrix": matrix, "children": roots}
        self._list("nodes").append(holder)
        self.j["scenes"][0]["nodes"].append(len(self.j["nodes"]) - 1)

    def write(self, path: Path) -> None:
        self.j["buffers"][0]["byteLength"] = len(self.bin)
        _write_glb(path, self.j, bytes(self.bin))


def export_models(cli: Path, vpk: Path, game_dir: Path, models: list[dict], map_dir: Path, stem: str, log) -> Path | None:
    """models: [{"model": path, "name": str, "matrix": 4x4 game units, "tint": rgb, "alpha": float}]."""
    if not models:
        return None
    image_dir = map_dir / "particles" / "models"
    image_dir.mkdir(parents=True, exist_ok=True)
    paths = sorted({m["model"] for m in models})
    with tempfile.TemporaryDirectory(prefix="sof_pmodels_") as tmp:
        cmd = [str(cli), "-i", str(vpk), "-f", ",".join(p if p.endswith("_c") else p + "_c" for p in paths),
               "--game", str(game_dir), "--gltf_export_format", "glb", "--gltf_export_materials",
               "--gltf_textures_adapt", "--gltf_export_animations", "--gltf_compose_additive", "-o", tmp]
        proc = subprocess.run(cmd, capture_output=True, text=True, errors="replace", check=False)
        if proc.returncode != 0:
            log(f"particle models: Source2Viewer-CLI failed ({proc.returncode})")
            return None
        merger = Merger(image_dir, "particles/models")
        added = 0
        for m in models:
            glb = Path(tmp) / Path(m["model"]).with_suffix(".glb")
            if not glb.is_file():
                log(f"particle models: '{m['model']}' was not exported")
                continue
            merger.add(glb, studio_matrix(np.asarray(m["matrix"])), m["name"], m["tint"], m["alpha"])
            added += 1
        if not added:
            return None
        out = map_dir / f"{stem}.particle_models.glb"
        merger.write(out)
        return out
