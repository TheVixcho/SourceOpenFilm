#!/usr/bin/env python3
"""Deadlock-style look for imported Source 2 heroes.

The glTF importer already wires the physically-based inputs the hero ships with:
Base Color (sRGB), Metallic + Roughness (split from the ORM texture) and Normal
(via a Normal Map node). This module layers the *stylised* part of Deadlock's
in-game look on top of that PBR base without throwing away those connections:

* Shadow tint   – pushes shaded areas toward a cool colour (characteristic of
                  Deadlock's lighting) via a subtle sheen/tint control.
* Rim light     – a view-dependent Fresnel edge added as emission; this is the
                  single most recognisable part of the Deadlock hero look.
* Specular      – a toggle + strength so you can tame or disable the highlight
                  per character when the ORM-driven specular is too strong.
* Emission      – toggle, colour and strength, auto-seeded from a `self_illum`
                  texture when the hero has one.

Everything lives inside one tidy `SOF_Deadlock_Look` node group (kept in a
labelled frame) so the material graph stays compact and organised. The group is
inserted between the hero's Principled BSDF and the Material Output, so the base
colour / ORM / normal the importer produced flow straight through it.

The scene-lighting helpers follow the tutorial's recommendations: point lights
with shadows OFF (and tunable radius / soft falloff / custom distance), a Sun as
the single shadow-casting key light at strength 5 (recommended 2–8 range), and a
dark, non-overexposing world colour.

Requires Blender 4.x / 5.x (the Principled BSDF `Emission Color` + `Emission
Strength` split and the current shader node-group socket API).
"""

from __future__ import annotations

import bpy

GROUP_NAME = "SOF_Deadlock_Look"

# Deadlock-ish defaults. Cool shadow tint, warm-white rim.
DEFAULT_SHADOW_TINT = (0.42, 0.55, 0.82)   # cool blue-grey shadows
DEFAULT_RIM_COLOR = (0.85, 0.90, 1.00)     # crisp cool-white rim
DEFAULT_RIM_STRENGTH = 1.35
DEFAULT_RIM_WIDTH = 3.2                     # Fresnel exponent; higher = thinner
DEFAULT_SHADOW_TINT_AMOUNT = 0.18
DEFAULT_SPECULAR = 0.35
DEFAULT_EMISSION_STRENGTH = 2.0


def _new_socket(group, in_out: str, name: str, socket_type: str):
    """Create a node-group interface socket across Blender 4.x/5.x APIs."""
    if hasattr(group, "interface"):
        return group.interface.new_socket(name=name, in_out=in_out, socket_type=socket_type)
    # Legacy (<4.0) fallback.
    if in_out == "INPUT":
        return group.inputs.new(socket_type, name)
    return group.outputs.new(socket_type, name)


def ensure_deadlock_group() -> bpy.types.NodeTree:
    """Build (or return the cached) `SOF_Deadlock_Look` shader node group.

    Design: the hero's Principled BSDF flows through unchanged and the only
    *additive* layer is a thin, view-dependent rim emission that appears on the
    silhouette edges (high Fresnel), never across the front-facing surface. The
    shadow tint is a subtle cool emission scaled by the rim's inverse so it, too,
    stays off the lit front and never washes the model to flat white.

    Inputs:
        Shader           – the hero's Principled BSDF output.
        Base Color       – tapped from the hero's diffuse (reserved for tinting).
        Normal           – the hero's normal (optional; identity when unconnected).
        Shadow Tint      – colour added faintly at grazing angles.
        Shadow Amount    – 0..1 intensity of that cool tint.
        Rim Color        – edge-light colour.
        Rim Strength     – edge-light intensity (0 disables).
        Rim Width        – Fresnel exponent (higher = thinner edge).
        Emission Color   – extra self-illum colour.
        Emission Strength– extra self-illum intensity (0 disables).
    Output:
        Shader           – combined shader for the Material Output.
    """
    existing = bpy.data.node_groups.get(GROUP_NAME)
    if existing is not None:
        return existing

    g = bpy.data.node_groups.new(GROUP_NAME, "ShaderNodeTree")

    _new_socket(g, "INPUT", "Shader", "NodeSocketShader")
    _new_socket(g, "INPUT", "Base Color", "NodeSocketColor")
    _new_socket(g, "INPUT", "Normal", "NodeSocketVector")
    s_tint = _new_socket(g, "INPUT", "Shadow Tint", "NodeSocketColor")
    s_amt = _new_socket(g, "INPUT", "Shadow Amount", "NodeSocketFloat")
    r_col = _new_socket(g, "INPUT", "Rim Color", "NodeSocketColor")
    r_str = _new_socket(g, "INPUT", "Rim Strength", "NodeSocketFloat")
    r_wid = _new_socket(g, "INPUT", "Rim Width", "NodeSocketFloat")
    e_col = _new_socket(g, "INPUT", "Emission Color", "NodeSocketColor")
    e_str = _new_socket(g, "INPUT", "Emission Strength", "NodeSocketFloat")
    _new_socket(g, "OUTPUT", "Shader", "NodeSocketShader")

    # Sensible socket defaults / UI ranges.
    s_tint.default_value = (*DEFAULT_SHADOW_TINT, 1.0)
    s_amt.default_value = DEFAULT_SHADOW_TINT_AMOUNT
    if hasattr(s_amt, "min_value"):
        s_amt.min_value, s_amt.max_value = 0.0, 1.0
    r_col.default_value = (*DEFAULT_RIM_COLOR, 1.0)
    r_str.default_value = DEFAULT_RIM_STRENGTH
    if hasattr(r_str, "min_value"):
        r_str.min_value, r_str.max_value = 0.0, 10.0
    r_wid.default_value = DEFAULT_RIM_WIDTH
    if hasattr(r_wid, "min_value"):
        r_wid.min_value, r_wid.max_value = 0.5, 12.0
    e_col.default_value = (1.0, 1.0, 1.0, 1.0)
    e_str.default_value = 0.0
    if hasattr(e_str, "min_value"):
        e_str.min_value, e_str.max_value = 0.0, 50.0

    nodes = g.nodes
    links = g.links
    gin = nodes.new("NodeGroupInput")
    gin.location = (-1000, 0)
    gout = nodes.new("NodeGroupOutput")
    gout.location = (760, 0)

    # Organising frame so the graph reads cleanly.
    frame = nodes.new("NodeFrame")
    frame.label = "Deadlock Stylized Rim & Bounce"
    frame.location = (-300, 220)

    # ── Upward hemisphere mask: rims pop along upper shoulders/head/collar
    #    rather than glowing underneath feet; shadow bounce concentrates below. ──
    sep_n = nodes.new("ShaderNodeSeparateXYZ")
    sep_n.location = (-960, 140)
    sep_n.parent = frame
    links.new(gin.outputs["Normal"], sep_n.inputs["Vector"])

    up_ramp = nodes.new("ShaderNodeMapRange")
    up_ramp.clamp = True
    up_ramp.location = (-760, 80)
    up_ramp.parent = frame
    up_ramp.inputs["From Min"].default_value = -0.15
    up_ramp.inputs["From Max"].default_value = 0.85
    up_ramp.inputs["To Min"].default_value = 0.18
    up_ramp.inputs["To Max"].default_value = 1.0
    links.new(sep_n.outputs["Z"], up_ramp.inputs["Value"])

    down_ramp = nodes.new("ShaderNodeMapRange")
    down_ramp.clamp = True
    down_ramp.location = (-760, -140)
    down_ramp.parent = frame
    down_ramp.inputs["From Min"].default_value = -0.80
    down_ramp.inputs["From Max"].default_value = 0.80
    down_ramp.inputs["To Min"].default_value = 1.0
    down_ramp.inputs["To Max"].default_value = 0.35
    links.new(sep_n.outputs["Z"], down_ramp.inputs["Value"])

    # ── Edge mask: Fresnel gives ~0 facing the camera and ~1 at grazing angles.
    #    Raising it to Rim Width keeps the rim a crisp silhouette band. ──
    fresnel = nodes.new("ShaderNodeFresnel")
    fresnel.location = (-760, 320)
    fresnel.parent = frame
    links.new(gin.outputs["Normal"], fresnel.inputs["Normal"])

    edge = nodes.new("ShaderNodeMath")          # sharpen edge (Rim Width)
    edge.operation = "POWER"
    edge.location = (-560, 320)
    edge.parent = frame
    links.new(fresnel.outputs["Fac"], edge.inputs[0])
    links.new(gin.outputs["Rim Width"], edge.inputs[1])

    rim_masked = nodes.new("ShaderNodeMath")    # weight rim toward upward facing planes
    rim_masked.operation = "MULTIPLY"
    rim_masked.location = (-360, 320)
    rim_masked.parent = frame
    links.new(edge.outputs["Value"], rim_masked.inputs[0])
    links.new(up_ramp.outputs["Result"], rim_masked.inputs[1])

    # ── Rim light: harmonize Rim Color slightly with Base Color (78/22 split) ──
    rim_tint_a = nodes.new("ShaderNodeVectorMath")
    rim_tint_a.operation = "SCALE"
    rim_tint_a.location = (-360, 500)
    rim_tint_a.parent = frame
    links.new(gin.outputs["Rim Color"], rim_tint_a.inputs[0])
    rim_tint_a.inputs["Scale"].default_value = 0.78

    rim_tint_b = nodes.new("ShaderNodeVectorMath")
    rim_tint_b.operation = "SCALE"
    rim_tint_b.location = (-360, 620)
    rim_tint_b.parent = frame
    links.new(gin.outputs["Base Color"], rim_tint_b.inputs[0])
    rim_tint_b.inputs["Scale"].default_value = 0.22

    rim_col = nodes.new("ShaderNodeVectorMath")
    rim_col.operation = "ADD"
    rim_col.location = (-160, 540)
    rim_col.parent = frame
    links.new(rim_tint_a.outputs["Vector"], rim_col.inputs[0])
    links.new(rim_tint_b.outputs["Vector"], rim_col.inputs[1])

    rim_amt = nodes.new("ShaderNodeMath")
    rim_amt.operation = "MULTIPLY"
    rim_amt.location = (-160, 340)
    rim_amt.parent = frame
    links.new(rim_masked.outputs["Value"], rim_amt.inputs[0])
    links.new(gin.outputs["Rim Strength"], rim_amt.inputs[1])

    rim_rgb = nodes.new("ShaderNodeVectorMath")  # scale harmonized Rim Color
    rim_rgb.operation = "SCALE"
    rim_rgb.location = (60, 360)
    rim_rgb.parent = frame
    links.new(rim_col.outputs["Vector"], rim_rgb.inputs[0])
    links.new(rim_amt.outputs["Value"], rim_rgb.inputs["Scale"])

    rim_emit = nodes.new("ShaderNodeEmission")
    rim_emit.location = (320, 360)
    links.new(rim_rgb.outputs["Vector"], rim_emit.inputs["Color"])
    rim_emit.inputs["Strength"].default_value = 1.0

    # ── Cool Shadow Bounce: focused on lower/shadow grazing angles so dark
    #    jackets and creases hold readable cool skylight volume. ──
    tint_masked = nodes.new("ShaderNodeMath")
    tint_masked.operation = "MULTIPLY"
    tint_masked.location = (-360, 20)
    tint_masked.parent = frame
    links.new(edge.outputs["Value"], tint_masked.inputs[0])
    links.new(down_ramp.outputs["Result"], tint_masked.inputs[1])

    tint_amt = nodes.new("ShaderNodeMath")
    tint_amt.operation = "MULTIPLY"
    tint_amt.location = (-160, 20)
    tint_amt.parent = frame
    links.new(tint_masked.outputs["Value"], tint_amt.inputs[0])
    links.new(gin.outputs["Shadow Amount"], tint_amt.inputs[1])

    tint_rgb = nodes.new("ShaderNodeVectorMath")
    tint_rgb.operation = "SCALE"
    tint_rgb.location = (60, 40)
    tint_rgb.parent = frame
    links.new(gin.outputs["Shadow Tint"], tint_rgb.inputs[0])
    links.new(tint_amt.outputs["Value"], tint_rgb.inputs["Scale"])

    tint_emit = nodes.new("ShaderNodeEmission")
    tint_emit.location = (320, 120)
    links.new(tint_rgb.outputs["Vector"], tint_emit.inputs["Color"])
    tint_emit.inputs["Strength"].default_value = 1.0

    # ── Extra emission (self-illum) ──
    extra_emit = nodes.new("ShaderNodeEmission")
    extra_emit.location = (320, -140)
    links.new(gin.outputs["Emission Color"], extra_emit.inputs["Color"])
    links.new(gin.outputs["Emission Strength"], extra_emit.inputs["Strength"])

    # ── Combine base shader + additive stylised layers ──
    add1 = nodes.new("ShaderNodeAddShader")
    add1.location = (520, 180)
    links.new(gin.outputs["Shader"], add1.inputs[0])
    links.new(rim_emit.outputs["Emission"], add1.inputs[1])

    add2 = nodes.new("ShaderNodeAddShader")
    add2.location = (580, 40)
    links.new(add1.outputs["Shader"], add2.inputs[0])
    links.new(tint_emit.outputs["Emission"], add2.inputs[1])

    add3 = nodes.new("ShaderNodeAddShader")
    add3.location = (640, -100)
    links.new(add2.outputs["Shader"], add3.inputs[0])
    links.new(extra_emit.outputs["Emission"], add3.inputs[1])

    links.new(add3.outputs["Shader"], gout.inputs["Shader"])
    return g


def _find_principled(mat: bpy.types.Material):
    if not mat.node_tree:
        return None
    for node in mat.node_tree.nodes:
        if node.type == "BSDF_PRINCIPLED":
            return node
    return None


def _find_self_illum_image(mat: bpy.types.Material):
    """Return a self-illum / emissive image node already present in the material."""
    if not mat.node_tree:
        return None
    for node in mat.node_tree.nodes:
        if node.type == "TEX_IMAGE" and node.image:
            name = node.image.name.lower()
            if "self_illum" in name or "selfillum" in name or "emiss" in name or "glow" in name:
                return node
    return None


def apply_deadlock_look_to_material(mat: bpy.types.Material) -> bool:
    """Insert the Deadlock look group between a material's BSDF and its output.

    Idempotent: materials already carrying the group are left untouched. Returns
    True when the look was applied, False when the material has no usable BSDF.
    """
    bsdf = _find_principled(mat)
    if bsdf is None:
        return False
    nt = mat.node_tree

    # Skip if already wired.
    for node in nt.nodes:
        if node.type == "GROUP" and node.node_tree and node.node_tree.name == GROUP_NAME:
            return True

    output = next((n for n in nt.nodes if n.type == "OUTPUT_MATERIAL"), None)
    if output is None:
        output = nt.nodes.new("OUTPUT_MATERIAL")
        output.location = (bsdf.location.x + 600, bsdf.location.y)

    group = ensure_deadlock_group()
    gnode = nt.nodes.new("ShaderNodeGroup")
    gnode.node_tree = group
    gnode.name = GROUP_NAME
    gnode.label = "Deadlock Look"
    gnode.location = (bsdf.location.x + 300, bsdf.location.y)

    # BSDF -> group.Shader -> output.Surface
    nt.links.new(bsdf.outputs["BSDF"], gnode.inputs["Shader"])
    nt.links.new(gnode.outputs["Shader"], output.inputs["Surface"])

    # Feed base colour into the group so stylised layers react to the hero.
    bc = bsdf.inputs.get("Base Color")
    if bc is not None and bc.is_linked:
        nt.links.new(bc.links[0].from_socket, gnode.inputs["Base Color"])
    elif bc is not None:
        gnode.inputs["Base Color"].default_value = bc.default_value

    # Feed the hero's normal so the rim follows surface detail.
    norm = bsdf.inputs.get("Normal")
    if norm is not None and norm.is_linked:
        nt.links.new(norm.links[0].from_socket, gnode.inputs["Normal"])

    # Tame specular & remap non-gloss materials into Deadlock's painted satin/matte band.
    spec = bsdf.inputs.get("Specular IOR Level")
    if spec is not None and not spec.is_linked:
        spec.default_value = DEFAULT_SPECULAR

    mat_lower = mat.name.lower()
    is_gloss = any(k in mat_lower for k in ("eye", "glass", "cornea", "lens", "visor", "metal"))
    rough_in = bsdf.inputs.get("Roughness")
    if rough_in is not None and not is_gloss:
        if rough_in.is_linked:
            src_socket = rough_in.links[0].from_socket
            if rough_in.links[0].from_node.name != "SOF_RoughnessRemap":
                remap = nt.nodes.new("ShaderNodeMapRange")
                remap.name = "SOF_RoughnessRemap"
                remap.label = "Deadlock Roughness"
                remap.clamp = True
                remap.location = (bsdf.location.x - 190, bsdf.location.y - 120)
                remap.inputs["From Min"].default_value = 0.0
                remap.inputs["From Max"].default_value = 1.0
                remap.inputs["To Min"].default_value = 0.34
                remap.inputs["To Max"].default_value = 0.90
                nt.links.new(src_socket, remap.inputs["Value"])
                nt.links.new(remap.outputs["Result"], rough_in)
        else:
            rough_in.default_value = max(0.45, rough_in.default_value * 0.65 + 0.30)

    # Subtle painted subsurface scatter on organic/skin materials (prevents plastic look).
    if any(k in mat_lower for k in ("skin", "face", "head", "ear", "hand", "neck")):
        sss = bsdf.inputs.get("Subsurface Weight")
        if sss is not None and not sss.is_linked and sss.default_value == 0.0:
            sss.default_value = 0.12
        sss_scale = bsdf.inputs.get("Subsurface Scale")
        if sss_scale is not None and not sss_scale.is_linked:
            sss_scale.default_value = 0.015

    # Broader Deadlock-calibrated rim falloff & shadow bounce balance.
    gnode.inputs["Rim Strength"].default_value = 0.95
    gnode.inputs["Rim Width"].default_value = 2.6

    # Auto-seed emission from a self-illum texture, if the hero has one.
    illum = _find_self_illum_image(mat)
    if illum is not None:
        nt.links.new(illum.outputs["Color"], gnode.inputs["Emission Color"])
        gnode.inputs["Emission Strength"].default_value = DEFAULT_EMISSION_STRENGTH

    return True


def apply_deadlock_look(specular: bool = True) -> int:
    """Apply the Deadlock look to every material in the file.

    When `specular` is False the Principled specular highlight is killed on all
    materials (the tutorial notes specular is optional per character).
    Returns the number of materials affected.
    """
    count = 0
    for mat in bpy.data.materials:
        if apply_deadlock_look_to_material(mat):
            count += 1
            if not specular:
                bsdf = _find_principled(mat)
                if bsdf is not None:
                    spec = bsdf.inputs.get("Specular IOR Level")
                    if spec is not None and not spec.is_linked:
                        spec.default_value = 0.0
    return count


# ── Scene lighting (tutorial + Deadlock studio light-rig principles) ─────────

def _ensure_fill_lights() -> None:
    """Create shadowless cool-fill & rim-kick point lights when none exist yet."""
    if any(o.type == "LIGHT" and o.data.type == "POINT" for o in bpy.data.objects):
        return
    rigs = [
        ("Deadlock_Fill", (-2.6, -2.0, 1.8), (0.58, 0.72, 1.0), 18.0),
        ("Deadlock_RimKick", (0.8, 2.8, 2.3), (0.90, 0.95, 1.0), 26.0),
    ]
    for name, loc, col, energy in rigs:
        ldata = bpy.data.lights.new(name=name, type="POINT")
        ldata.color = col
        ldata.energy = energy
        ldata.use_shadow = False
        obj = bpy.data.objects.new(name, ldata)
        obj.location = loc
        bpy.context.scene.collection.objects.link(obj)


def configure_point_lights() -> None:
    """Disable shadows on every point light and expose soft falloff controls.

    The tutorial recommends turning point-light shadows off to avoid noise, and
    tuning radius / soft falloff / custom distance for intensity shaping.
    """
    for light in bpy.data.lights:
        if light.type != "POINT":
            continue
        light.use_shadow = False
        # Soft, rounded falloff.
        if hasattr(light, "shadow_soft_size"):
            light.shadow_soft_size = max(light.shadow_soft_size, 0.25)
        if hasattr(light, "use_custom_distance"):
            light.use_custom_distance = True
            light.cutoff_distance = max(getattr(light, "cutoff_distance", 0.0), 12.0)


def configure_sun(strength: float = 5.0) -> bpy.types.Object:
    """Ensure a shadow-casting Sun is the key light at `strength` (clamped 2..8).

    Returns the sun object (creating one angled like Deadlock's key if absent).
    """
    strength = max(2.0, min(8.0, strength))
    sun_obj = next((o for o in bpy.data.objects if o.type == "LIGHT" and o.data.type == "SUN"), None)
    if sun_obj is None:
        data = bpy.data.lights.new(name="Deadlock_Sun", type="SUN")
        sun_obj = bpy.data.objects.new("Deadlock_Sun", data)
        bpy.context.scene.collection.objects.link(sun_obj)
        # High, slightly side-on key angle.
        sun_obj.rotation_euler = (0.9599, 0.0, 0.7854)  # ~55° tilt, 45° yaw
    sun = sun_obj.data
    sun.type = "SUN"
    sun.energy = strength
    sun.use_shadow = True
    sun.color = (1.0, 0.96, 0.9)
    if hasattr(sun, "angle"):
        sun.angle = 0.09  # soft penumbra
    return sun_obj


def configure_world(color=(0.016, 0.019, 0.027), strength: float = 0.35) -> None:
    """Dark, flat world so the lighting is not overexposed (tutorial advice)."""
    scene = bpy.context.scene
    if scene.world is None:
        scene.world = bpy.data.worlds.new("Deadlock_World")
    scene.world.use_nodes = True
    nt = scene.world.node_tree
    bg = nt.nodes.get("Background") or next((n for n in nt.nodes if n.type == "BACKGROUND"), None)
    if bg is None:
        bg = nt.nodes.new("ShaderNodeBackground")
        out = nt.nodes.get("World Output") or nt.nodes.new("ShaderNodeOutputWorld")
        nt.links.new(bg.outputs["Background"], out.inputs["Surface"])
    bg.inputs["Color"].default_value = (*color, 1.0)
    bg.inputs["Strength"].default_value = strength


def configure_color_management() -> None:
    """Apply AgX/Filmic highlight roll-off and safe view settings when supported."""
    vs = bpy.context.scene.view_settings
    available = {item.identifier for item in vs.bl_rna.properties["view_transform"].enum_items}
    for candidate in ("AgX", "Filmic"):
        if candidate in available:
            try:
                vs.view_transform = candidate
                break
            except Exception:
                pass
    looks = {item.identifier for item in vs.bl_rna.properties["look"].enum_items}
    for look_name in ("AgX - Medium High Contrast", "Medium High Contrast"):
        if look_name in looks:
            try:
                vs.look = look_name
                break
            except Exception:
                pass
    vs.exposure = 0.15


def setup_deadlock_scene(sun_strength: float = 5.0) -> None:
    """Apply all Deadlock lighting & color management recommendations in one call."""
    _ensure_fill_lights()
    configure_point_lights()
    configure_sun(sun_strength)
    configure_world()
    configure_color_management()
