"""Bake a map's particle effects for the studio: every info_particle_system the map plays as it loads, simulated
by Divined's Deadlock Bridge (vendored under vendor/deadlock_bridge, GPL-3.0-or-later, via Deadlock Rigs'
tools/map_particles.py) and baked into a seamless loop from a few seconds in, once the effect has settled.

Each loop step is a list of draws (a renderer's cards or strips with one material). Every card or strip segment is
written as a quad of four vertices with what the studio cannot work out itself: the spritecard texture coordinates
of each layer (its transform and the sheet frame, and the next frame for the cross fade) and the colour the game
lights it with (the light probes' ambient cube at the effect plus the realtime lights, self illumination and
diffuse amounts). The studio only turns the cards to face its camera and shades them (viewport3d/game_particles.rs).

Outputs, next to the map's glb:
    <map>.map_particles.json   materials, effects and their draws per step
    particles/particles.bin    float32 vertices (VERTEX_FLOATS per vertex, four per quad)
    particles/tex/...png       the textures (and gradients) the layers sample

Usage: python3 scripts/extract/map_particles.py <map glb> [--slug dl_hideout] [--rate 30]
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import tempfile
import time
import zlib
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent / "vendor"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from deadlock_bridge import light_at as lightlib  # noqa: E402
from deadlock_bridge.core import content as contentlib  # noqa: E402
from deadlock_bridge.core import probes as probelib  # noqa: E402
from deadlock_bridge.core import texture as vtex  # noqa: E402
from deadlock_bridge.core import world as vworld  # noqa: E402
from deadlock_bridge.core import particles as plib  # noqa: E402
from deadlock_bridge.core.particles import bake  # noqa: E402
from deadlock_bridge.core.particles import renderers as R  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
UNIT = 0.0254
# What the game shows a while after the map loads: looping effects are past their start-up.
SIM_TIME = 6.0
VERTEX_FLOATS = 26
MAX_LAYERS = 2
FACE_CAMERA_RIBBON = 4  # the draw "facing" value of a ribbon facing the camera (5: stored facing)

CORNERS = np.array([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]])


def studio(v: np.ndarray) -> np.ndarray:
    """Source (x, y, z) rows -> studio / glTF (y, z, x): a cyclic swap, so cross products carry over."""
    v = np.asarray(v, np.float64)
    return v[..., [1, 2, 0]]


# ---------------------------------------------------------------- content and entities

def install_root() -> Path:
    """The folder holding game/citadel/pak01_dir.vpk (the clone or the install, both read only)."""
    paths = REPO / "config" / "paths.json"
    if paths.is_file():
        vpk = json.loads(paths.read_text()).get("deadlock_vpk")
        if vpk and Path(vpk).is_file():
            return Path(vpk).resolve().parents[2]
    return REPO / "vpk_mirror"


def source2viewer_cli() -> Path:
    paths = REPO / "config" / "paths.json"
    if paths.is_file():
        cli = json.loads(paths.read_text()).get("source2viewer_cli")
        if cli and Path(cli).is_file():
            return Path(cli)
    return REPO / "tools" / "source2viewer" / "Source2Viewer-CLI"


def read_entities(content, slug: str) -> list:
    world = vworld.World(content.read(f"maps/{slug}/world.vwrld_c"))
    entities, seen = [], set()

    def load(path):
        if path in seen:
            return
        seen.add(path)
        data = content.try_read(path + "_c")
        if data is None:
            return
        lump = vworld.EntityLump(data)
        entities.extend(lump.entities)
        for child in lump.child_lumps:
            load(child)

    for lump in world.entity_lumps:
        load(lump)
    return entities


def entity_matrix(e) -> np.ndarray:
    origin = e.get_vector("origin", 3, [0, 0, 0])
    scales = [s if s != 0 else 1.0 for s in e.get_vector("scales", 3, [1, 1, 1])]
    m = np.eye(4)
    m[:3, :3] = probelib.rotation_matrix(e.get_vector("angles", 3, [0, 0, 0])) * np.array(scales)[None, :]
    m[:3, 3] = origin
    return m


def control_points(entity, by_name: dict) -> dict:
    """The bridge's _control_points (blender/particles.py): CP0 the entity, cpointN what they name, then the literal
    data_cp, tint_cp and cpointN_value values."""
    def transform(e):
        m = entity_matrix(e)
        rotation = m[:3, :3] / np.maximum(np.linalg.norm(m[:3, :3], axis=0), 1e-9)
        return m[:3, 3].copy(), rotation

    def named(name):
        if not name or (name.startswith("!") and name.lower() != "!self"):
            return None
        target = entity if name.lower() == "!self" else by_name.get(name.lower())
        return transform(target) if target is not None else None

    points = {0: named(entity.get_str("cpoint0") or "") or transform(entity)}
    for i in range(1, 64):
        name = entity.get_str(f"cpoint{i}") or ""
        if name:
            points[i] = named(name) or points[0]

    def literal(index, value):
        if 0 <= index < 64 and value is not None:
            rotation = points[index][1] if index in points else None
            points[index] = (np.array(value, np.float64), rotation)

    literal(entity.get_int("data_cp", -1), entity.get_vector("data_cp_value", 3))
    literal(entity.get_int("tint_cp", -1), entity.get_vector("tint_cp_color", 3, [255, 255, 255]))
    for i in range(64):
        if entity.get_str(f"cpoint{i}_value"):
            literal(i, entity.get_vector(f"cpoint{i}_value", 3))
    return points


def started_at_spawn(entities) -> set:
    """Names a logic_auto starts (directly or through a logic_relay it triggers)."""
    relays = {e.targetname.lower(): e for e in entities if e.classname == "logic_relay" and e.targetname}
    started = set()
    for e in entities:
        if e.classname != "logic_auto":
            continue
        for _, target, action, *_ in e.connections:
            target = (target or "").lower()
            if action.lower() == "start":
                started.add(target)
            elif action.lower() == "trigger" and target in relays:
                for _, relay_target, relay_action, *_ in relays[target].connections:
                    if relay_action.lower() == "start":
                        started.add((relay_target or "").lower())
    return started


# ---------------------------------------------------------------- light at a point

def _decode_dds(data: bytes) -> np.ndarray:
    import OpenImageIO as oiio
    with tempfile.TemporaryDirectory(prefix="sof_dds_") as tmp:
        path = os.path.join(tmp, "x.dds")
        with open(path, "wb") as f:
            f.write(data)
        inp = oiio.ImageInput.open(path)
        if inp is None:
            raise RuntimeError(oiio.geterror())
        pixels = inp.read_image("float")
        inp.close()
    return np.asarray(pixels, np.float32)


class Light:
    """What the game lights a particle with at a point (game units): the probes' ambient cube (mean of its faces),
    the sky where no volume reaches, plus every realtime light (stationary ones behind the probes' baked shadows)."""

    def __init__(self, content, entities, log):
        try:
            volumes = probelib.read_probe_volumes(content, entities, _decode_dds, log)
        except Exception as error:  # noqa: BLE001
            log(f"light probes failed ({error}); particles are lit by the sky only")
            volumes = []
        sun = next((e for e in entities if e.classname == "light_environment" and not e.get_bool("startdisabled")), None)
        constant, vertical = probelib.sky_ambient(sun, lightlib.srgb_to_linear)
        self.field = probelib.ProbeField(volumes, constant, vertical)
        self.lights = [e for e in entities if e.classname.startswith("light_") and lightlib.is_realtime(e)]

    def at(self, position) -> np.ndarray:
        light = np.asarray(self.field.ambient_cube(position), np.float64).mean(axis=0)
        shadows = self.field.baked_shadows(position)
        for e in self.lights:
            light = light + lightlib.light_at(e, position, shadows)
        return light


# ---------------------------------------------------------------- textures

class Textures:
    """The layers' textures as PNGs under particles/tex (sRGB as stored), and gradients as 256 x 1 strips."""

    def __init__(self, content, out_dir: Path, log):
        self.content = content
        self.out_dir = out_dir
        self.log = log
        self.done: dict[str, str | None] = {}

    def texture(self, path: str) -> str | None:
        key = contentlib.normalize(path)
        if key in self.done:
            return self.done[key]
        rel = None
        try:
            data = self.content.try_read(contentlib.compiled(key))
            if data is None:
                self.log(f"texture '{key}' is missing")
            else:
                rel = self._write(key, vtex.CompiledTexture(data))
        except Exception as error:  # noqa: BLE001
            self.log(f"texture '{key}' failed: {error}")
        self.done[key] = rel
        return rel

    def _write(self, key: str, tex) -> str | None:
        from PIL import Image
        rel = "tex/" + key.rsplit(".", 1)[0].replace("/", "__") + ".png"
        out = self.out_dir / rel
        if tex.is_raw_image:
            out.write_bytes(tex.read_raw_image())
            return rel
        if tex.dds_supported():
            pixels = _decode_dds(tex.to_dds(0))
        else:
            pixels = tex.decode_rgba(0)
        if pixels is None:
            self.log(f"texture '{key}': format {tex.format} not decoded")
            return None
        pixels = np.asarray(pixels, np.float32)
        if pixels.ndim == 2:
            pixels = pixels[..., None]
        if pixels.shape[2] == 1:
            pixels = np.repeat(pixels, 3, axis=2)
        if pixels.shape[2] == 2:
            pixels = np.concatenate([pixels, np.zeros_like(pixels[..., :1])], axis=2)
        if pixels.shape[2] == 3:
            pixels = np.concatenate([pixels, np.ones_like(pixels[..., :1])], axis=2)
        if tex.is_hdr:
            # HDR sprites are rare; keep them displayable (linear -> sRGB, clipped).
            rgb = np.clip(pixels[..., :3], 0.0, 1.0)
            pixels[..., :3] = np.where(rgb <= 0.0031308, rgb * 12.92, 1.055 * rgb ** (1 / 2.4) - 0.055)
        img = (np.clip(pixels[..., :4], 0.0, 1.0) * 255.0 + 0.5).astype(np.uint8)
        Image.fromarray(img, "RGBA").save(out)
        return rel

    def gradient(self, stops) -> str:
        from PIL import Image
        key = json.dumps(stops)
        if key in self.done:
            return self.done[key]
        stops = [s for s in stops if len(s[1]) >= 3] or [(0.0, (1.0, 1.0, 1.0))]
        positions = np.array([s[0] for s in stops], np.float64)
        colors = np.array([s[1][:3] for s in stops], np.float64).reshape(-1, 3)
        x = (np.arange(256) + 0.5) / 256.0
        rgb = np.stack([np.interp(x, positions, colors[:, c]) for c in range(3)], axis=1)
        img = np.ones((1, 256, 4), np.uint8) * 255
        img[0, :, :3] = (np.clip(rgb, 0, 1) * 255 + 0.5).astype(np.uint8)
        rel = f"tex/gradient_{zlib.crc32(key.encode()) & 0xFFFFFFFF:08x}.png"
        Image.fromarray(img, "RGBA").save(self.out_dir / rel)
        self.done[key] = rel
        return rel


# ---------------------------------------------------------------- materials and vertices

def _num(value) -> float:
    try:
        return float(value)
    except (TypeError, ValueError):
        return 0.0


# The bridge's (VRF's) defaults: no clamp, no fade.
DEFAULT_SIZE_BOUNDS = (0.0, 1e8, 2e8, 5000.0)


class Materials:
    def __init__(self, textures: Textures, log):
        self.textures = textures
        self.log = log
        self.items: list[dict] = []
        self.index: dict[str, int] = {}
        self.noted: set[str] = set()

    def note(self, what: str):
        if what not in self.noted:
            self.noted.add(what)
            self.log(f"particles: {what}")

    def layers(self, shading: dict) -> list[tuple[int, dict]]:
        """The layers drawn (index into the renderer's layers, settings), in order: at most MAX_LAYERS textured ones
        (each with its own coordinates) and one colour lookup, which needs none."""
        out = []
        textured = 0
        for index, layer in enumerate(shading["layers"]):
            if layer["kind"] in (R.TEXTURE_DISTORTION, R.TEXTURE_DISTORTION_ZOOM):
                self.note("texture distortion layers are left out")
                continue
            if layer["kind"] == R.TEXTURE_COLOR_LOOKUP:
                if any(l["kind"] == R.TEXTURE_COLOR_LOOKUP for _, l in out):
                    self.note("colour lookup layers past the first are left out")
                    continue
                out.append((index, layer))
                continue
            if textured >= MAX_LAYERS:
                self.note("textured layers past the second are left out")
                continue
            if layer["kind"] == R.TEXTURE_ZOOM:
                self.note("zoom layers are drawn unzoomed")
            out.append((index, layer))
            textured += 1
        return out

    def get(self, shading: dict, size_bounds=None) -> int:
        layers = []
        for _, layer in self.layers(shading):
            if layer["gradient"] is not None:
                tex, clamp = self.textures.gradient(layer["gradient"]), True
            else:
                tex, clamp = (self.textures.texture(layer["texture"]) if layer["texture"] else None), False
            entry = {"tex": tex, "clamp": clamp, "channels": int(layer["channels"]),
                     "blend_mode": int(layer["blend_mode"]), "blend": round(_num(layer["blend"]), 4)}
            if layer["kind"] == R.TEXTURE_COLOR_LOOKUP:
                # Indexed by the luminance of the layers below, along its first row, clamped at the ends.
                entry["lookup"] = True
                entry["clamp"] = True
            layers.append(entry)
        remap = shading.get("alpha_remap")
        if shading.get("alpha_reference") is not None:
            self.note("per particle alpha reference drawn as plain alpha")
        mat = {
            "blend": int(shading["blend_mode"]),
            "overbright": round(_num(shading["overbright"]), 4),
            "desaturation": round(_num(shading["desaturation"]), 4),
            "alpha_remap": [round(_num(remap[0]), 4), round(_num(remap[1]), 4)] if remap else None,
            "blend_frames": bool(shading["blend_frames"]),
            "max_luminance_blend": bool(shading["max_luminance_blend"]),
            "opaque": bool(shading["opaque"]),
            "layers": layers,
        }
        feather = shading.get("feather")
        if feather:
            # Soft particles: fade out where the card nears the surface behind it (metres).
            mat["feather"] = [round(_num(feather[0]) * UNIT, 4), round(_num(feather[1]) * UNIT, 4)]
        if size_bounds is not None and tuple(size_bounds) != DEFAULT_SIZE_BOUNDS:
            # Radius per unit of view depth: [min, start fade, end fade, max].
            mat["size_bounds"] = [round(float(x), 5) for x in size_bounds]
        key = json.dumps(mat, sort_keys=True)
        if key not in self.index:
            self.index[key] = len(self.items)
            self.items.append(mat)
        return self.index[key]


def _placed(card: np.ndarray, layer: dict, offset) -> np.ndarray:
    """_SpritecardShader._placed: the card coordinate turned, scaled and offset about its centre."""
    if offset is not None:
        card = card + offset[:, :2]
    scale, off, rotation = layer["scale"], layer["offset"], layer["rotation"]
    if tuple(scale) == (1.0, 1.0) and tuple(off) == (0.0, 0.0) and rotation == 0.0 and not layer["clamp"]:
        return card
    c = card - 0.5
    if rotation:
        cs, sn = math.cos(rotation), math.sin(rotation)
        # The bridge turns the card coordinate itself (Vector Rotate about Z), before the sheet and V flip.
        c = np.stack([c[:, 0] * cs - c[:, 1] * sn, c[:, 0] * sn + c[:, 1] * cs], axis=1)
    inverse = np.array([1.0 / s if s else 0.0 for s in scale])
    origin = np.array([(off[0] + 0.5) % 1.0, (off[1] + 0.5) % 1.0])
    placed = c * inverse + origin
    if layer["clamp"]:
        placed = np.clip(placed, 0.0, 1.0)
    return placed


def _in_rect(placed: np.ndarray, rect) -> np.ndarray:
    """A placed card coordinate in a sheet frame's rectangle (V down, as the PNG's rows)."""
    if rect is None:
        return placed
    return rect[:, 0:2] + placed * (rect[:, 2:4] - rect[:, 0:2])


def _uvs(batch, shading: dict, layers, card: np.ndarray, per_vertex: np.ndarray) -> np.ndarray:
    """(n, 8): each drawn layer's coordinate and its next frame's. ``per_vertex`` maps vertices to batch rows."""
    out = np.zeros((len(card), 8))
    textured = [(i, l) for i, l in layers if l["kind"] != R.TEXTURE_COLOR_LOOKUP]
    for slot, (index, _) in enumerate(textured[:MAX_LAYERS]):
        layer = shading["layers"][index]
        offset = batch.offsets[index][per_vertex] if batch.offsets[index] is not None else None
        placed = _placed(card, layer, offset)
        rect = batch.rects[index]
        nxt = batch.next_rects[index]
        out[:, slot * 4:slot * 4 + 2] = _in_rect(placed, rect[per_vertex] if rect is not None else None)
        out[:, slot * 4 + 2:slot * 4 + 4] = _in_rect(placed, nxt[per_vertex] if nxt is not None else None)
    return out


def sprite_vertices(batch, shading, layers) -> np.ndarray:
    n = batch.count
    rows = np.repeat(np.arange(n), 4)
    corner = np.tile(CORNERS, (n, 1))
    v = np.zeros((n * 4, VERTEX_FLOATS), np.float32)
    v[:, 0:3] = studio(batch.position[rows]) * UNIT
    v[:, 3:6] = studio(batch.right[rows])
    v[:, 6:9] = studio(batch.up[rows])
    card = batch.card[rows]
    hw = batch.half_width[rows] * UNIT
    v[:, 9] = (corner[:, 0] * card[:, 2] + card[:, 0]) * hw
    v[:, 10] = (corner[:, 1] * card[:, 3] + card[:, 1]) * hw
    v[:, 11] = batch.roll[rows]
    v[:, 12] = batch.yaw[rows]
    v[:, 13:17] = batch.color[rows]
    uv_card = np.stack([(corner[:, 0] + 1.0) * 0.5, (1.0 - corner[:, 1]) * 0.5], axis=1)
    v[:, 17:25] = _uvs(batch, shading, layers, uv_card, rows)
    v[:, 25] = batch.frame_blend[rows] if len(batch.frame_blend) == n else 0.0
    return v


def ribbon_vertices(batch, shading, layers) -> np.ndarray:
    idx = batch.quads.reshape(-1)
    v = np.zeros((len(idx), VERTEX_FLOATS), np.float32)
    v[:, 0:3] = studio(batch.position[idx]) * UNIT
    v[:, 3:6] = studio(batch.axis[idx])
    if batch.facing is not None:
        v[:, 6:9] = studio(batch.facing[idx])
    v[:, 9] = batch.width[idx] * UNIT
    v[:, 13:17] = batch.color[idx]
    v[:, 17:25] = _uvs(batch, shading, layers, batch.card[idx], idx)
    fb = batch.frame_blend
    v[:, 25] = fb[idx] if len(fb) == len(batch.position) else 0.0
    return v


# ---------------------------------------------------------------- lights

def effect_light(batches: list, name: str) -> dict | None:
    """A light renderer's particles over the loop as one omni light, as the bridge's _animated_light places them:
    at their intensity weighted centre, colour x intensity at REFERENCE (100) units (with no reference, at a quarter
    of the reach, its guess), out to the furthest radius; averaged over the loop's steps (the map's flickers are
    small). In map_lighting.py's omni2 units."""
    centres, colors, reaches = [], [], []
    for batch in batches:
        weight = np.maximum(batch.intensity, 0.0)
        total = float(weight.sum())
        if not batch.count or total <= 0:
            colors.append(np.zeros(3))
            continue
        centre = (batch.position * weight[:, None]).sum(0) / total
        color = (batch.color * weight[:, None]).sum(0) / total
        reach = float(batch.radius.max())
        if batch.reference is None:
            weighted = (0.25 * reach) ** 2 * total
        else:
            weighted = float((weight * batch.reference ** 2).sum())
        centres.append(centre)
        colors.append(color * weighted / 100.0 ** 2)
        reaches.append(reach)
    if not centres:
        return None
    color = np.mean(colors, axis=0)
    if float(color.max()) <= 1e-5:
        return None
    return {
        "kind": "omni",
        "name": name,
        "pos": [round(x, 5) for x in (studio(np.mean(centres, axis=0)) * UNIT).tolist()],
        "color": [round(float(c), 6) for c in color],
        "range": round(max(reaches) * UNIT, 4),
        "skirt": 0.1,
    }


# ---------------------------------------------------------------- bake

def bake_map(slug: str, out_json: Path, rate: float, log) -> dict:
    content = contentlib.GameContent(str(install_root()))
    try:
        content.prefer_map(slug)
        entities = read_entities(content, slug)
        part_dir = out_json.parent / "particles"
        (part_dir / "tex").mkdir(parents=True, exist_ok=True)
        library = plib.library(content)
        light = Light(content, entities, log)
        textures = Textures(content, part_dir, log)
        materials = Materials(textures, log)
        by_name = {}
        for e in entities:
            if e.targetname:
                by_name.setdefault(e.targetname.lower(), e)
        started = started_at_spawn(entities)

        chunks, offset = [], 0
        effects, skipped, lights, models = [], {}, [], []
        for index, entity in enumerate(entities):
            if entity.classname != "info_particle_system":
                continue
            path = entity.get_str("effect_name") or ""
            if not path or entity.get_bool("startdisabled"):
                continue
            if not entity.get_bool("start_active", True) and entity.targetname.lower() not in started:
                continue
            definition = library.get(path)
            if definition is None:
                log(f"particle system '{path}' is missing")
                continue
            try:
                points = control_points(entity, by_name)
                seed = zlib.crc32(f"{entity.get_str('hammeruniqueid') or index}".encode()) & 0x7FFFFFFF
                ambient = light.at(points[0][0])
                frames = bake.loop(definition, points, seed, SIM_TIME, None, rate, ambient)
            except Exception as error:  # noqa: BLE001 - one broken effect must not lose the rest
                log(f"particle system '{path}' failed: {error}")
                continue
            draws = []
            light_batches: dict[int, list] = {}
            model_seen: set[int] = set()
            for step, frame in enumerate(frames):
                for _, renderer, batch in frame:
                    if isinstance(batch, R.Lights):
                        light_batches.setdefault(id(renderer), []).append(batch)
                        continue
                    if isinstance(batch, R.Models):
                        # Placed once, as the loop starts (map_particle_models.py).
                        if id(renderer) not in model_seen:
                            model_seen.add(id(renderer))
                            if batch.material:
                                materials.note("model particles keep their own materials (override left out)")
                            for k in range(batch.count):
                                if batch.alpha[k] <= 0.0:
                                    continue
                                models.append({
                                    "model": batch.paths[int(batch.model[k])],
                                    "name": f"{entity.targetname or Path(path).stem}_{k}",
                                    "matrix": batch.matrix[k].tolist(),
                                    "tint": [float(np.clip(c, 0.0, 1.0)) for c in batch.tint[k]],
                                    "alpha": float(np.clip(batch.alpha[k], 0.0, 1.0)),
                                })
                        continue
                    if isinstance(batch, R.Sprites):
                        layers = materials.layers(batch.shading)
                        verts, facing = sprite_vertices(batch, batch.shading, layers), int(batch.orientation)
                    elif isinstance(batch, R.Ribbons):
                        layers = materials.layers(batch.shading)
                        verts = ribbon_vertices(batch, batch.shading, layers)
                        facing = FACE_CAMERA_RIBBON if batch.facing is None else FACE_CAMERA_RIBBON + 1
                    else:
                        kind = type(batch).__name__
                        skipped[kind] = skipped.get(kind, 0) + 1
                        continue
                    if not len(verts):
                        continue
                    mat = materials.get(batch.shading, getattr(batch, "size_bounds", None))
                    chunks.append(verts)
                    draws.append([step, mat, facing, offset // 4, len(verts) // 4])
                    offset += len(verts)
            for batches in light_batches.values():
                lit = effect_light(batches, entity.targetname or Path(path).stem)
                if lit is not None:
                    lights.append(lit)
            if draws:
                effects.append({
                    "name": entity.targetname or Path(path).stem,
                    "effect": path,
                    "origin": [round(x, 4) for x in (studio(points[0][0]) * UNIT).tolist()],
                    "steps": len(frames),
                    "draws": draws,
                })
        data = np.concatenate(chunks) if chunks else np.zeros((0, VERTEX_FLOATS), np.float32)
        (part_dir / "particles.bin").write_bytes(np.ascontiguousarray(data, np.float32).tobytes())
        for kind, count in sorted(skipped.items()):
            log(f"particles: {kind} draws left out ({count})")
        for what, count in sorted(library.unsupported.items()):
            log(f"particles: simulator skipped {what} ({count})")
        payload = {
            "version": 1,
            "rate": rate,
            "vertex_floats": VERTEX_FLOATS,
            "bin": "particles/particles.bin",
            "materials": materials.items,
            "effects": effects,
            "lights": lights,
        }
        out_json.write_text(json.dumps(payload, separators=(",", ":")))
        stem = out_json.name.split(".map_particles.json")[0]
        stale = out_json.parent / f"{stem}.particle_models.glb"
        if stale.is_file():
            stale.unlink()
        if models:
            try:
                import map_particle_models

                root = install_root()
                glb = map_particle_models.export_models(
                    source2viewer_cli(), root / "game" / "citadel" / "pak01_dir.vpk", root / "game" / "citadel",
                    models, out_json.parent, stem, log)
                if glb is not None:
                    log(f"particle models: {len(models)} placed in {glb.name}")
            except Exception as error:  # noqa: BLE001 - sprites and ropes are still usable
                log(f"particle models failed: {error}")
        return payload
    finally:
        content.close()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("glb", type=Path)
    ap.add_argument("--slug", default=None, help="map name in the VPKs (default: the glb's folder name)")
    ap.add_argument("--rate", type=float, default=30.0)
    args = ap.parse_args()
    glb = args.glb.resolve()
    if "steamapps" in str(glb):
        print("refusing to write under steamapps", file=sys.stderr)
        return 2
    slug = args.slug or glb.parent.name
    out_json = glb.parent / f"{glb.stem}.map_particles.json"
    t0 = time.time()
    payload = bake_map(slug, out_json, args.rate, lambda m: print(m, flush=True))
    verts = sum(d[4] for e in payload["effects"] for d in e["draws"]) * 4
    print(f"MAP_PARTICLES_OK:{out_json} effects={len(payload['effects'])} materials={len(payload['materials'])} "
          f"vertices={verts} ({time.time() - t0:.1f}s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
