"""The realtime lights' light arriving at a point, as the game lights particles: blender/lights.py's light_at and
its helpers (and blender/lighting.py's colour helpers), without Blender. Vendored from Divined's deadlock_bridge
through Deadlock Rigs (GPL-3.0-or-later)."""
import math

import numpy as np

from .core.probes import rotation_matrix

LINEAR_BRIGHTNESS_DISTANCE = 100.0


def srgb_to_linear(c: float) -> float:
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def color_temperature(kelvin: float):
    """Blackbody colour (0-1 gamma space), ValveResourceFormat's approximation."""
    t = kelvin / 100.0
    red = 329.69873 * (t - 60.0) ** -0.13320476 if t > 66 else 255.0
    green = 288.12216 * (t - 60.0) ** -0.075514846 if t > 66 else 99.4708 * math.log(t) - 161.11957
    blue = (138.51773 * math.log(t - 10.0) - 305.0448 if t > 10 else 0.0) if t < 66 else 255.0

    def channel(v):
        return 0.0 if v != v else min(max(v, 0.0), 255.0) / 255.0

    return channel(red), channel(green), channel(blue)


def is_realtime(e) -> bool:
    light2 = e.classname in ("light_omni2", "light_barn", "light_rect")
    direct = e.get_int("directlight", 2 if light2 else 1)
    baked_index = e.get_int("bakedshadowindex", e.get_int("bakelightindex", -1))
    if direct in (2, 3):
        return True
    return direct == 1 and baked_index >= 0


def _color(e):
    if e.get_int("colormode") != 0:
        rgb = color_temperature(e.get_float("colortemperature", 6600.0))
    else:
        rgb = [c / 255.0 for c in e.get_vector("color", 3, [255, 255, 255])]
    return [srgb_to_linear(c) for c in rgb]


def _barn_frame(e):
    """A light_barn's frustum axes (x, y, depth) in the world."""
    r = rotation_matrix(e.get_vector("angles", 3, [0, 0, 0]))
    forward, up = r[:, 0], r[:, 2]
    side = np.cross(up, forward)  # the frustum's x axis: ValveResourceFormat's "right", the game's left
    side /= max(np.linalg.norm(side), 1e-9)
    return side, up, forward


def _smoothstep(edge0, edge1, x):
    t = min(max((x - edge0) / (edge1 - edge0), 0.0), 1.0) if edge1 != edge0 else float(x >= edge0)
    return t * t * (3.0 - 2.0 * t)


def light_at(e, position, baked_shadows=None) -> np.ndarray:
    """Linear light from a realtime light entity at a point (game units). ``baked_shadows``: the probes' four baked
    shadow channels there, for stationary lights."""
    if not is_realtime(e) or not e.get_bool("enabled", True) or e.get_bool("startdisabled"):
        return np.zeros(3)
    cls = e.classname
    p = np.asarray(position, np.float64)
    index = e.get_int("bakedshadowindex", e.get_int("bakelightindex", -1))
    visible = 1.0
    if baked_shadows is not None and 0 <= index < 4:
        visible = min(max(1.0 - float(baked_shadows[index]), 0.0), 1.0)
    if visible <= 0:
        return np.zeros(3)

    if cls == "light_environment":
        brightness = e.get_float("brightness", 1.0) * e.get_float("brightnessscale", 1.0)
        return np.array([srgb_to_linear(c / 255.0) for c in e.get_vector("color", 3, [255, 255, 255])]) * brightness * visible
    if cls not in ("light_omni2", "light_rect", "light_barn"):
        return np.zeros(3)

    color = np.array(_color(e)) * 2.0 ** e.get_float("brightness") * e.get_float("brightnessscale", 1.0) * visible
    rng = e.get_float("range", 512.0)
    skirt = e.get_float("skirt", 0.1)
    origin = np.array(e.get_vector("origin", 3, [0, 0, 0]))
    size = e.get_vector("size_params", 3, [0, 0, 0])

    if cls == "light_barn":
        side, up, forward = _barn_frame(e)
        soft_x, soft_y = e.get_float("soft_x", 0.25), e.get_float("soft_y", 0.25)
        skirt_near = e.get_float("skirt_near", 0.05)
        shear = e.get_vector("shear", 2, [0.0, 0.0])
        sx, sy = max(size[0], 1e-3), max(size[1], 1e-3)
        if size[2] <= 0:
            local = p - origin
            z = float(local @ forward)
            ndc = ((float(local @ side) - z * shear[0] / rng) / sx, (float(local @ up) - z * shear[1] / rng) / sy, z / rng)
            near_scale = 1.0 / skirt_near if skirt_near > 0 else 0.0
            far_scale = 1.0 / skirt if skirt > 0 else 0.0
            strength = 1.0
        else:
            near = 1.0 / size[2]
            cx, cy = shear[0] / rng * near, shear[1] / rng * near
            eye = origin - near * forward - cx * side - cy * up
            far = near + rng
            v = p - eye
            fz = float(v @ forward)
            if fz <= 1e-4:
                return np.zeros(3)
            ndc = ((float(v @ side) / fz * near - cx) / sx, (float(v @ up) / fz * near - cy) / sy,
                   far / (far - near) * (1.0 - near / fz))
            near_scale = (near + skirt_near * rng) / (far * skirt_near) if skirt_near > 0 else 0.0
            far_scale = (near + (1 - skirt) * rng) / (near * skirt) if skirt > 0 else 0.0
            falloff_sq = cx * cx + cy * cy + near * near
            scale_factor = (math.sqrt(falloff_sq) + LINEAR_BRIGHTNESS_DISTANCE) ** 2 / falloff_sq
            strength = falloff_sq * scale_factor / max(float(v @ v), 1e-6)
        if not (abs(ndc[0]) < 1 and abs(ndc[1]) < 1 and 0 < ndc[2] < 1):
            return np.zeros(3)
        if near_scale > 0:
            strength *= _smoothstep(0.0, 1.0, ndc[2] * near_scale)
        if far_scale > 0:
            strength *= _smoothstep(0.0, 1.0, (1.0 - ndc[2]) * far_scale)
        strength *= _smoothstep(1.0, 1.0 - soft_x, abs(ndc[0])) * _smoothstep(1.0, 1.0 - soft_y, abs(ndc[1]))
        return color * strength

    d = float(np.linalg.norm(p - origin))
    if d >= rng:
        return np.zeros(3)
    if skirt <= 0:
        fade = 1.0
    else:
        fade = _smoothstep(0.0, 1.0, (1.0 - d / rng) / min(skirt, 1.0))
    strength = fade * LINEAR_BRIGHTNESS_DISTANCE ** 2 / max(d * d, 1.0)
    outer = 90.0 if cls == "light_rect" else e.get_float("outer_angle", 180.0)
    if outer < 180.0 and d > 0:
        inner = 0.0 if cls == "light_rect" else e.get_float("inner_angle", 0.0)
        forward = rotation_matrix(e.get_vector("angles", 3, [0, 0, 0]))[:, 0]
        cos = float((p - origin) @ forward) / d
        cos_outer = min(math.cos(math.radians(outer)), 1 - 1e-7)
        cos_inner = math.cos(math.radians(min(max(inner, 0.0), outer - 0.001))) if inner > 0 else 1.0
        strength *= min(max((cos - cos_outer) / max(cos_inner - cos_outer, 1e-7), 0.0), 1.0)
    return color * strength
