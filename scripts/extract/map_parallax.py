"""Recipes for Deadlock's environment_parallax_layered windows (the Hideout's backdrop city).

The shader draws a glass / facade surface over two interior layers that sit g_flLayer2Offset and
g_flLayer3Offset behind it (a shade or curtain, then the room) and glow. Layout after the deadlockrigs
map pipeline (tools/map_parallax.py, GPL-3.0-or-later), which follows the game's pixel shader:

* g_tMask red is the facade (1) versus glass (0), read at the surface UV;
* g_tMask2 red is the shade over the room, read at the layer 2 parallax UV;
* each layer's colour alpha is its glow mask;
* layer UVs move back along the view ray: uv - clamp(view_ts.xy, -limit, limit) * offset / 1024 / N.V;
* the emissive tints reach the shader as 2 ** level * linear(tint).

`parallax_recipe` reads one decompiled .vmat; `finish_parallax` packs the two masks into one texture and
stores the layers' mean colours (contrast pivots around them) once the textures are decoded.
"""

from __future__ import annotations

from pathlib import Path
from typing import Callable

PARALLAX_SHADER = "environment_parallax_layered"


def _float(kv: dict[str, str], key: str, default: float) -> float:
    try:
        return float(kv.get(key, default))
    except (TypeError, ValueError):
        return default


def _vec(kv: dict[str, str], key: str, default: list[float]) -> list[float]:
    raw = (kv.get(key) or "").strip()
    if not raw.startswith("["):
        return list(default)
    try:
        vals = [float(x) for x in raw.strip("[]").split()]
    except ValueError:
        return list(default)
    return (vals + list(default))[: len(default)]


def _srgb_to_linear(c: float) -> float:
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def parallax_recipe(kv: dict[str, str], resolve: Callable[[str], str | None], needed: set[str]) -> dict | None:
    """The `parallax` recipe of an environment_parallax_layered .vmat, or None for other shaders."""
    if PARALLAX_SHADER not in kv.get("shader", ""):
        return None
    rec: dict = {}
    for key, name in (("TextureColor2", "layer2"), ("TextureColor3", "layer3"),
                      ("TextureMask1", "mask1"), ("TextureMask2", "mask2")):
        raw = kv.get(key, "")
        vtex = resolve(raw)
        if vtex:
            needed.add(vtex)
            rec[f"{name}_tex"] = f"map_tex/{Path(vtex).stem}.png"
        elif raw.startswith("["):
            # A constant colour instead of a texture.
            rec[f"{name}_const"] = _vec(kv, key, [1.0, 1.0, 1.0, 1.0])
    if "layer2_tex" not in rec and "layer3_tex" not in rec:
        return None
    rec["offset"] = [round(_float(kv, f"g_flLayer{n}Offset", 0.0) / 1024.0, 6) for n in (2, 3)]
    rec["angle_limit"] = [round(_float(kv, f"g_flParallaxViewAngleLimit{n}", 1.0), 4) for n in (2, 3)]
    rec["secondary_uv"] = [int(_float(kv, f"g_bLayer{n}UseSecondaryUV", 1.0)) for n in (2, 3)]
    rec["emissive_level"] = [round(_float(kv, f"g_flEmissiveLevel{n}", 0.0), 4) for n in (2, 3)]
    tints = []
    for n in (2, 3):
        rgb = _vec(kv, f"g_vEmissiveTint{n}", [1.0, 1.0, 1.0])
        scale = 2.0 ** _float(kv, f"g_flEmissiveLevel{n}", 0.0)
        tints.append([round(_srgb_to_linear(c) * scale, 5) for c in rgb])
    rec["emissive_tint"] = tints
    rec["csb"] = [[round(c, 4) for c in _vec(kv, f"g_vAlbedoContrastSaturationBrightness{n}", [1.0, 1.0, 1.0])]
                  for n in (2, 3)]
    rec["vertex_color"] = [round(min(max(_float(kv, f"g_fVertexColorStrength{n}", 0.0), 0.0), 1.0), 3)
                           for n in (2, 3)]
    rec["bloom_override"] = round(max(_float(kv, "g_flOverrideBloomAmount1", 0.0), 0.0), 4)
    return rec


def _linear_mean(path: Path) -> list[float] | None:
    try:
        from PIL import Image
    except ImportError:
        return None
    try:
        with Image.open(path) as im:
            small = im.convert("RGB").resize((64, 64))
    except OSError:
        return None
    px = list(small.getdata())
    lut = [_srgb_to_linear(i / 255.0) for i in range(256)]
    return [round(sum(lut[p[c]] for p in px) / len(px), 5) for c in range(3)]


def finish_parallax(recipes: dict[str, dict], map_dir: Path) -> None:
    """Pack each parallax recipe's masks into one RG texture and store its layers' mean colours."""
    try:
        from PIL import Image
    except ImportError:
        return
    for name, rec in recipes.items():
        par = rec.get("parallax")
        if not par:
            continue
        par["mean"] = [
            _linear_mean(map_dir / par[f"layer{n}_tex"]) if par.get(f"layer{n}_tex") else [1.0, 1.0, 1.0]
            for n in (2, 3)
        ]
        channels = []
        size = None
        for n in (1, 2):
            tex = par.get(f"mask{n}_tex")
            img = None
            if tex and (map_dir / tex).is_file():
                with Image.open(map_dir / tex) as im:
                    img = im.convert("RGB").split()[0]
                    img.load()
                size = size or img.size
            channels.append(img)
        if size is None:
            size = (4, 4)
        packed = []
        for n, img in zip((1, 2), channels):
            if img is None:
                # Constant (or missing) mask: the facade solid, no shade.
                const = par.get(f"mask{n}_const", [1.0 if n == 1 else 0.0])[0]
                img = Image.new("L", size, int(round(min(max(const, 0.0), 1.0) * 255)))
            elif img.size != size:
                img = img.resize(size, Image.BILINEAR)
            packed.append(img)
        packed.append(Image.new("L", size, 0))
        out = f"map_tex/{name.lower()}_parallax_mask.png"
        Image.merge("RGB", packed).save(map_dir / out)
        par["mask_tex"] = out
