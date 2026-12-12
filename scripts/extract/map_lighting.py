"""Baked lighting of a Source 2 map for the studio's "game lighting" mode.

Writes `<dest>/lighting/` (the map's HDR SH2 lightmap, its baked direct-light shadows, the light probe
atlas and the fog irradiance volume, decompiled by Source2Viewer) and `<dest>/<slug>.map_lighting.json`:
the lights the game draws at runtime, the probe volumes, the fogs and the fixed exposure, all converted to
the studio's axes (the glTF export's: Source (x, y, z) inches -> (y, z, x) metres).

The reading of the entities follows the deadlockrigs map pipeline (tools/map_environment.py and
tools/map_lighting.py, GPL-3.0-or-later, https://github.com/Sirsyorrz/deadlockrigs), whose maths in turn
follows ValveResourceFormat's renderer (MIT).

Only `directlight` 2 (dynamic) and 3 (stationary) lights are drawn at runtime: the lightmap already holds
the direct light of the baked ones (1) and the bounce of all of them.
"""
from __future__ import annotations

import json
import math
import re
import shutil
import subprocess
from pathlib import Path

UNIT = 0.0254
# A light2 has 2^brightness at this many units in front of it, falling off as 1 / d^2.
REFERENCE_UNITS = 100.0


# ---------------------------------------------------------------- entities

def _value(text: str):
    text = text.strip()
    if text.startswith(("resource_name:", "resource:")):
        return text.split(":", 1)[1].strip('"')
    if text.startswith("["):
        return [_value(v) for v in text.strip("[] ").split(",") if v.strip()]
    if text in ("true", "false"):
        return text == "true"
    text = text.strip('"')
    if re.fullmatch(r"-?[\d.]+(e[-+]?\d+)?", text):
        try:
            return float(text)
        except ValueError:
            return text
    return text


def parse_vents(text: str) -> list[dict]:
    """Source2Viewer's `.vents` dump -> entities, keys lowercased (maps mix `_x`, `_Y`, `_Z`)."""
    ents = []
    for block in re.split(r"^====\d+====\s*$", text, flags=re.M):
        kv = {}
        for line in block.splitlines():
            m = re.match(r"^(\S+)\s+(.*)$", line.strip())
            if m:
                kv[m.group(1).lower()] = _value(m.group(2))
        if kv.get("classname"):
            ents.append(kv)
    return ents


def _num(e: dict, key: str, default: float = 0.0) -> float:
    v = e.get(key, default)
    if isinstance(v, (int, float)) and not isinstance(v, bool):
        return float(v)
    try:
        return float(v)
    except (TypeError, ValueError):
        return float(default)


def _vec(e: dict, key: str, default=(0.0, 0.0, 0.0)) -> list[float]:
    v = e.get(key)
    if isinstance(v, str):
        v = [p for p in v.split() if p]
    try:
        out = [float(x) for x in (v or default)]
    except (TypeError, ValueError):
        out = list(default)
    return (out + [0.0, 0.0, 0.0])[:3]


def _enabled(e: dict) -> bool:
    return not e.get("startdisabled", False) and e.get("enabled", True) is not False


def _srgb_to_linear(c: float) -> float:
    c = c / 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _color(e: dict, key: str, default=(255, 255, 255)) -> list[float]:
    rgb = _vec(e, key, default)
    return [_srgb_to_linear(max(0.0, c)) for c in rgb]


def _kelvin_rgb(k: float) -> list[float]:
    """Colour temperature -> linear RGB normalised to its brightest channel (Tanner Helland's fit)."""
    t = max(1000.0, min(40000.0, k)) / 100.0
    r = 255.0 if t <= 66 else 329.698727446 * (t - 60) ** -0.1332047592
    g = 99.4708025861 * math.log(t) - 161.1195681661 if t <= 66 else 288.1221695283 * (t - 60) ** -0.0755148492
    b = 255.0 if t >= 66 else (0.0 if t <= 19 else 138.5177312231 * math.log(t - 10) - 305.0447927307)
    lin = [_srgb_to_linear(max(0.0, min(255.0, c))) for c in (r, g, b)]
    peak = max(lin) or 1.0
    return [c / peak for c in lin]


def _light_color(e: dict) -> list[float]:
    if int(_num(e, "colormode")):
        return _kelvin_rgb(_num(e, "colortemperature", 6600.0))
    return _color(e, "color")


def _axes(angles) -> tuple[list[float], list[float], list[float]]:
    """Source pitch/yaw/roll (degrees) -> forward (+X), left (+Y), up (+Z), Source axes."""
    p, y, r = (math.radians(float(a)) for a in (list(angles or []) + [0, 0, 0])[:3])
    sp, cp, sy, cy, sr, cr = math.sin(p), math.cos(p), math.sin(y), math.cos(y), math.sin(r), math.cos(r)
    forward = [cp * cy, cp * sy, -sp]
    left = [sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, sr * cp]
    up = [cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp]
    return forward, left, up


def to_studio(v, scale: float = 1.0) -> list[float]:
    """Source (x, y, z) -> studio / glTF (y, z, x)."""
    return [round(v[1] * scale, 6), round(v[2] * scale, 6), round(v[0] * scale, 6)]


def _smoothstep(x: float) -> float:
    x = min(max(x, 0.0), 1.0)
    return x * x * (3 - 2 * x)


# ---------------------------------------------------------------- lights

def runtime_lights(ents: list[dict]) -> list[dict]:
    """The omni2 / barn lights the game draws at runtime, plus a stationary or dynamic light_environment."""
    out: list[dict] = []
    for e in ents:
        kind = str(e.get("classname", ""))
        if kind == "light_environment":
            if not _enabled(e) or int(_num(e, "directlight", 1)) not in (2, 3):
                continue
            fwd, _, _ = _axes(e.get("angles"))
            lin = _num(e, "brightness") * _num(e, "brightnessscale", 1.0)
            out.append({
                "kind": "sun",
                "name": "light_environment",
                "dir": to_studio([-c for c in fwd]),
                "color": [round(c * lin, 6) for c in _light_color(e)],
                "shadow_index": int(_num(e, "bakedshadowindex", -1)) if int(_num(e, "directlight")) == 3 else -1,
                "cast_shadows": int(_num(e, "castshadows", 1)) != 0,
            })
            continue
        if kind not in ("light_omni2", "light_barn") or not _enabled(e):
            continue
        direct = int(_num(e, "directlight", 2))
        if direct not in (2, 3):
            continue
        linear = 2.0 ** _num(e, "brightness") * _num(e, "brightnessscale", 1.0)
        fwd, left, up = _axes(e.get("angles"))
        origin = _vec(e, "origin")
        size = _vec(e, "size_params")
        rng = _num(e, "range", 512.0)
        skirt = _num(e, "skirt", 0.1)
        base = {
            "name": str(e.get("targetname") or kind),
            "stationary": direct == 3,
            "shadow_index": int(_num(e, "bakedshadowindex", -1)) if direct == 3 else -1,
            "cast_shadows": int(_num(e, "castshadows", 1)) != 0,
            "range": round(rng * UNIT, 4),
            "skirt": round(max(skirt, 1e-3), 4),
            "fog": round(2.0 ** _num(e, "fogstrength") * _num(e, "fogscale", 1.0), 4) if int(_num(e, "fog")) else 0.0,
        }
        col = _light_color(e)
        if kind == "light_barn":
            # size[2] is 1 / the frustum eye's distance behind the opening (0 = orthographic)
            near = 1.0 / size[2] if size[2] > 0 else 30.0 * max(rng, size[0], size[1])
            shear = (_vec(e, "shear", (0, 0, 0)) + [0, 0])[:2]
            cx, cy = shear[0] / max(rng, 1e-3) * near, shear[1] / max(rng, 1e-3) * near
            eye = [o - near * f - cx * s - cy * u for o, f, s, u in zip(origin, fwd, left, up)]
            shape = 0.0 if e.get("lightcookie") else min(max(_num(e, "shape"), 0.0), 1.0)
            exponent = 2.0 / (0.875 * shape + 0.125) if shape > 0 else 0.0
            # brightness is defined REFERENCE units past the opening
            gain = ((near + REFERENCE_UNITS) / REFERENCE_UNITS) ** 2
            base.update({
                "kind": "barn",
                "pos": to_studio(eye, UNIT),
                "dir": to_studio(fwd),
                "side": to_studio(left),
                "up": to_studio(up),
                "near": round(near * UNIT, 5),
                "half": [round(size[0] * UNIT, 5), round(size[1] * UNIT, 5)],
                "shear": [round(cx * UNIT, 5), round(cy * UNIT, 5)],
                "soft": [round(_num(e, "soft_x", 0.25), 4), round(_num(e, "soft_y", 0.25), 4)],
                "exponent": round(exponent, 4),
                "skirt_near": round(_num(e, "skirt_near", 0.05), 4),
                "color": [round(c * linear * gain, 6) for c in col],
            })
        else:
            outer = _num(e, "outer_angle", 180.0)
            inner = min(_num(e, "inner_angle", 0.0), outer)
            base.update({
                "kind": "omni",
                "pos": to_studio(origin, UNIT),
                "dir": to_studio(fwd),
                "outer_deg": round(outer, 3),
                "inner_deg": round(inner, 3),
                "radius": round(min(size[0], size[1]) * UNIT / 2, 5) if size[0] and size[1] else 0.0,
                "color": [round(c * linear, 6) for c in col],
            })
        out.append(base)
    return out


# ---------------------------------------------------------------- probes, fog, exposure

def probe_volumes(ents: list[dict]) -> list[dict]:
    """env_(combined_)light_probe_volume boxes in the atlas, in the order the game's shaders try them."""
    vols = []
    for e in ents:
        if e.get("classname") not in ("env_light_probe_volume", "env_combined_light_probe_volume") or not _enabled(e):
            continue
        if "light_probe_atlas_x" not in e or not e.get("lightprobetexture"):
            continue
        mins, maxs = _vec(e, "box_mins"), _vec(e, "box_maxs")
        fwd, left, up = _axes(e.get("angles"))
        vols.append({
            "origin": to_studio(_vec(e, "origin"), UNIT),
            # the volume's local axes (Source +X, +Y, +Z) in studio axes; the atlas faces follow them
            "axes": [to_studio(fwd), to_studio(left), to_studio(up)],
            "mins": [round(v * UNIT, 5) for v in mins],
            "maxs": [round(v * UNIT, 5) for v in maxs],
            "size": [int(_num(e, f"light_probe_size_{a}")) for a in "xyz"],
            "offset": [int(_num(e, f"light_probe_atlas_{a}")) for a in "xyz"],
            "level": int(_num(e, "indoor_outdoor_level")),
        })
    vols.sort(key=lambda v: (-v["level"], math.prod(b - a for a, b in zip(v["mins"], v["maxs"]))))
    return vols


def _first(ents, cls, pred=lambda e: True):
    return next((e for e in ents if e.get("classname") == cls and _enabled(e) and pred(e)), None)


def exposure(ents: list[dict]) -> float:
    """The master post_processing_volume's fixed log2 exposure (auto exposure pinned min = max)."""
    e = _first(ents, "post_processing_volume", lambda e: e.get("master")) or _first(ents, "post_processing_volume")
    if not e:
        return 0.0
    lo, hi = _num(e, "minlogexposure"), _num(e, "maxlogexposure")
    ev = (lo + hi) / 2 if e.get("enableexposure", True) else 0.0
    return ev + _num(e, "exposurecompensation")


def gradient_fog(ents: list[dict]) -> dict | None:
    e = _first(ents, "env_gradient_fog")
    if not e:
        return None
    strength = _num(e, "fogstrength", 1.0)
    return {
        "start": _num(e, "fogstart") * UNIT, "end": _num(e, "fogend") * UNIT,
        "falloff": _num(e, "fogfalloffexponent", 1.0),
        "height_start": _num(e, "fogstartheight") * UNIT, "height_end": _num(e, "fogendheight") * UNIT,
        "vertical_exponent": _num(e, "fogverticalexponent", 1.0),
        "color": [c * strength for c in _color(e, "fogcolor")],
        "opacity": _num(e, "fogmaxopacity", 1.0),
    }


def cubemap_fog(ents: list[dict]) -> dict | None:
    e = _first(ents, "env_cubemap_fog")
    if not e:
        return None
    hs = _num(e, "cubemapfogheightstart") * UNIT
    width = _num(e, "cubemapfogheightwidth") * UNIT
    if "cubemapfogheightend" in e:
        width = _num(e, "cubemapfogheightend") * UNIT - hs
    return {
        "start": _num(e, "cubemapfogstartdistance") * UNIT, "end": _num(e, "cubemapfogenddistance") * UNIT,
        "falloff": _num(e, "cubemapfogfalloffexponent", 1.0), "height_start": hs, "height_width": width,
        "height_exponent": _num(e, "cubemapfogheightexponent", 1.0), "lod_bias": _num(e, "cubemapfoglodbiase"),
        "opacity": _num(e, "cubemapfogmaxopacity", 1.0),
    }


def volumetric_fog(ents: list[dict]) -> dict | None:
    c = _first(ents, "env_volumetric_fog_controller", lambda e: e.get("ismaster", True))
    if not c or not c.get("indirectenabled") or not c.get("fogirradiancevolume"):
        return None
    origin = _vec(c, "origin")
    lo = [o + v for o, v in zip(origin, _vec(c, "box_mins"))]
    hi = [o + v for o, v in zip(origin, _vec(c, "box_maxs"))]
    vols = []
    for e in ents:
        if e.get("classname") != "env_volumetric_fog_volume" or not _enabled(e) or _num(e, "fogstrength", 1.0) <= 0:
            continue
        fwd, left, up = _axes(e.get("angles"))
        vols.append({
            "origin": to_studio(_vec(e, "origin"), UNIT),
            "axes": [to_studio(fwd), to_studio(left), to_studio(up)],
            "mins": [v * UNIT for v in _vec(e, "box_mins")], "maxs": [v * UNIT for v in _vec(e, "box_maxs")],
            "strength": _num(e, "fogstrength", 1.0), "exponent": _num(e, "falloffexponent", 1.0),
            "sphere": int(_num(e, "shape")) == 1, "indirect": _num(e, "fogindirectstrength", 1.0),
            "tint": _color(e, "tintcolor"),
        })
    return {
        # box corners in Source order, kept as Source-axis bounds converted per axis
        "src_mins": [v * UNIT for v in lo], "src_maxs": [v * UNIT for v in hi],
        "dims": [int(_num(c, f"indirectvoxeldim{a}")) for a in "xyz"],
        "strength": _num(c, "fogstrength", 1.0), "indirect": _num(c, "indirectstrength", 1.0),
        "tint": _color(c, "tintcolor"), "draw_distance": _num(c, "drawdistance", 600.0) * UNIT,
        "fade_in": [_num(c, "fadeinstart", 20.0) * UNIT, _num(c, "fadeinend", 100.0) * UNIT],
        "volumes": vols,
    }


# ---------------------------------------------------------------- export

LIGHTING_FILES = (
    "directional_irradiance_sh2_dc", "directional_irradiance_sh2_lum",
    "directional_irradiance_sh2_r", "directional_irradiance_sh2_g", "directional_irradiance_sh2_b",
    "direct_light_shadows", "env_light_probe_volume_atlas", "fog_irradiance_volume",
)


def export_sky(cli: Path, map_vpk: Path, ents: list[dict], light_dir: Path) -> dict | None:
    """The env_sky material's HDR sky texture (sky.vfx g_tSkyTexture, an equirect EXR) as lighting/sky.exr.
    strength is what the cubemap fog reads (BrightnessExposureBias), render_strength what the camera sees
    (plus RenderOnlyExposureBias), as deadlockrigs' mapbuild.py does."""
    e = _first(ents, "env_sky")
    name = str(e.get("skyname") or "") if e else ""
    if not name:
        return None
    name = name.split(":", 1)[-1].strip('"')
    pak = map_vpk.parent.parent / "pak01_dir.vpk"
    vpks = [v for v in (map_vpk, pak) if v.is_file()]
    vmat_c = name if name.endswith("_c") else name + "_c"
    dump = ""
    for v in vpks:
        dump = subprocess.run([str(cli), "-i", str(v), "-f", vmat_c, "-d", "-o", "-"], capture_output=True,
                              text=True, encoding="utf-8", errors="replace", check=False).stdout
        if "SkyTexture" in dump:
            break
    m = re.search(r'"(?:g_tSkyTexture|SkyTexture)"\s+"([^"]+)"', dump)
    if not m:
        return None

    def bias(key):
        f = re.search(rf'"{key}"\s+"(-?[\d.e-]+)"', dump)
        return float(f.group(1)) if f else 0.0
    tex = re.sub(r"_SkyTexture\.[A-Za-z0-9]+$", "", m.group(1).replace("\\", "/"))
    tex = tex.rsplit(".", 1)[0] if tex.lower().endswith((".exr", ".png", ".vtex")) else tex
    tmp = light_dir / "_sky_tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    for v in vpks:
        subprocess.run([str(cli), "-i", str(v), "-f", tex + ".vtex_c", "-d", "-o", str(tmp)],
                       capture_output=True, text=True, errors="replace", check=False)
        found = list(tmp.rglob("*.exr"))
        if found:
            shutil.move(str(found[0]), light_dir / "sky.exr")
            break
    shutil.rmtree(tmp, ignore_errors=True)
    if not (light_dir / "sky.exr").is_file():
        return None
    b, rb = bias("g_flBrightnessExposureBias"), bias("g_flRenderOnlyExposureBias")
    brightness = _num(e, "brightnessscale", 1.0)
    return {"file": "sky.exr", "tint": _color(e, "tint_color"), "strength": brightness * 2 ** b,
            "render_strength": brightness * 2 ** (b + rb)}


def env_maps(ents: list[dict]) -> list[dict]:
    """Box projected reflection cubemaps (env_combined_light_probe_volume, env_cubemap_box) in the order the game
    blends them: highest indoor/outdoor level first, then the smaller box, then by array index. Studio axes and
    metres like probe_volumes; `index` is the slice of the map's env_cubemap_array. After the deadlockrigs map
    pipeline (tools/map_environment.py env_maps, GPL-3.0-or-later)."""
    maps = []
    for e in ents:
        if e.get("classname") not in ("env_combined_light_probe_volume", "env_cubemap_box") or not _enabled(e):
            continue
        if not e.get("cubemaptexture") or e.get("customcubemaptexture") or "array_index" not in e:
            continue
        mins, maxs = _vec(e, "box_mins"), _vec(e, "box_maxs")
        fwd, left, up = _axes(e.get("angles"))
        maps.append({
            "origin": to_studio(_vec(e, "origin"), UNIT),
            "axes": [to_studio(fwd), to_studio(left), to_studio(up)],
            "mins": [round(v * UNIT, 5) for v in mins],
            "maxs": [round(v * UNIT, 5) for v in maxs],
            "fade": [round(max(v, 0.0) * UNIT, 5) for v in _vec(e, "edge_fade_dists")],
            "level": int(_num(e, "indoor_outdoor_level")),
            "index": int(_num(e, "array_index")),
        })
    maps.sort(key=lambda m: (-m["level"], math.prod(b - a for a, b in zip(m["mins"], m["maxs"])), m["index"]))
    return maps


def export_env_maps(cli: Path, map_vpk: Path, slug: str, ents: list[dict], light_dir: Path) -> dict | None:
    """Decompile the map's cubemap array (one equirect EXR per slice, Source2Viewer's `_fNN`) into
    `lighting/cubemaps/` and list the boxes that use it."""
    maps = env_maps(ents)
    if not maps:
        return None
    out_dir = light_dir / "cubemaps"
    tmp = light_dir / "_cubemaps_tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    try:
        subprocess.run([str(cli), "-i", str(map_vpk), "-f", f"maps/{slug}/cubemaps/env_cubemap_array.vtex_c", "-d",
                        "-o", str(tmp)], capture_output=True, text=True, errors="replace", check=False)
        slices = {}
        for f in tmp.rglob("*.exr"):
            m = re.search(r"_f(\d+)\.exr$", f.name)
            if m:
                slices[int(m.group(1))] = f
        if not slices:
            return None
        shutil.rmtree(out_dir, ignore_errors=True)
        out_dir.mkdir(parents=True, exist_ok=True)
        for k, f in slices.items():
            shutil.move(str(f), out_dir / f"slice_{k:02d}.exr")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    maps = [m for m in maps if m["index"] in slices]
    return {"dir": "cubemaps", "slices": len(slices), "maps": maps} if maps else None


def export_map_lighting(cli: Path, map_vpk: Path, slug: str, dest_dir: Path, ents_text: str,
                        out_name: str | None = None) -> Path | None:
    """Decompile the lighting textures into `dest_dir/lighting/` and write `<out_name or slug>.map_lighting.json`.

    `slug` is the map's name inside the VPK; `out_name` the asset name when it was extracted under another one."""
    ents = parse_vents(ents_text)
    light_dir = dest_dir / "lighting"
    tmp = dest_dir / "_lighting_tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir(parents=True, exist_ok=True)
    try:
        listing = subprocess.run([str(cli), "-i", str(map_vpk), "-l"], capture_output=True, text=True,
                                 encoding="utf-8", errors="replace", check=False).stdout
        wanted = [f"maps/{slug}/lightmaps/{n}.vtex_c" for n in LIGHTING_FILES
                  if f"maps/{slug}/lightmaps/{n}.vtex_c" in listing]
        if not any("directional_irradiance_sh2_dc" in w for w in wanted):
            return None
        # No ForceLDR: the DC term and the probes are HDR (written as EXR).
        subprocess.run([str(cli), "-i", str(map_vpk), "-f", ",".join(wanted), "-d", "-o", str(tmp)],
                       capture_output=True, text=True, errors="replace", check=False)
        shutil.rmtree(light_dir, ignore_errors=True)
        (light_dir / "probes").mkdir(parents=True, exist_ok=True)
        (light_dir / "fog").mkdir(parents=True, exist_ok=True)
        for f in tmp.rglob("*"):
            if not f.is_file():
                continue
            if f.name.startswith("env_light_probe_volume_atlas_z"):
                shutil.move(str(f), light_dir / "probes" / f.name)
            elif f.name.startswith("fog_irradiance_volume_z"):
                shutil.move(str(f), light_dir / "fog" / f.name)
            else:
                shutil.move(str(f), light_dir / f.name)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    def has(name):
        return any(light_dir.glob(name + ".*"))

    lm = {"dc": next((p.name for p in light_dir.glob("directional_irradiance_sh2_dc.*")), None)}
    if has("directional_irradiance_sh2_lum"):
        lm["bands"] = [next(p.name for p in light_dir.glob("directional_irradiance_sh2_lum.*"))]
    else:
        lm["bands"] = [next(p.name for p in light_dir.glob(f"directional_irradiance_sh2_{c}.*"))
                       for c in "rgb" if has(f"directional_irradiance_sh2_{c}")]
    if has("direct_light_shadows"):
        lm["shadows"] = next(p.name for p in light_dir.glob("direct_light_shadows.*"))
    probe_slices = sorted((light_dir / "probes").glob("*.exr"), key=lambda p: int(p.stem.rsplit("_z", 1)[1]))
    payload = {
        "version": 1,
        "exposure": exposure(ents),
        "lightmap": lm,
        "lights": runtime_lights(ents),
        "probes": {"slices": len(probe_slices), "volumes": probe_volumes(ents)} if probe_slices else None,
        "gradient_fog": gradient_fog(ents),
        "cubemap_fog": cubemap_fog(ents),
        "volumetric_fog": volumetric_fog(ents),
        "sky": export_sky(cli, map_vpk, ents, light_dir),
        "env_maps": export_env_maps(cli, map_vpk, slug, ents, light_dir),
    }
    out = dest_dir / f"{out_name or slug}.map_lighting.json"
    out.write_text(json.dumps(payload, indent=1), encoding="utf-8")
    return out


def main() -> int:
    import argparse
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--cli", required=True)
    ap.add_argument("--map-vpk", required=True)
    ap.add_argument("--slug", required=True)
    ap.add_argument("--dest", required=True)
    ap.add_argument("--vents", help="an already decompiled default_ents.vents")
    a = ap.parse_args()
    dest = Path(a.dest)
    if "steamapps" in str(dest.resolve()):
        raise SystemExit("refusing to write under steamapps")
    if a.vents:
        text = Path(a.vents).read_text(encoding="utf-8", errors="replace")
    else:
        tmp = dest / "_vents_tmp"
        shutil.rmtree(tmp, ignore_errors=True)
        subprocess.run([a.cli, "-i", a.map_vpk, "-e", "vents_c", "-o", str(tmp), "-d"], capture_output=True,
                       check=False)
        files = list(tmp.rglob("default_ents.vents")) or list(tmp.rglob("*.vents"))
        text = files[0].read_text(encoding="utf-8", errors="replace") if files else ""
        shutil.rmtree(tmp, ignore_errors=True)
    out = export_map_lighting(Path(a.cli), Path(a.map_vpk), a.slug, dest, text)
    print(out or "no baked lighting found")
    return 0 if out else 1


if __name__ == "__main__":
    raise SystemExit(main())
