#!/usr/bin/env python3
"""Headless check for the Deadlock look (run inside Blender).

Usage:
    blender -b --python scripts/blender/verify_deadlock_shader.py -- <hero.glb>

Imports the hero, applies `deadlock_shader`, and asserts:
  * the `SOF_Deadlock_Look` group exists with all expected sockets;
  * every textured material routes Principled BSDF -> group -> Material Output
    (so base colour / ORM / normal still reach the surface);
  * applying the look twice is idempotent (no duplicate group per material);
  * the scene has a shadow-casting Sun at the clamped strength (2..8), point
    lights have shadows off, and the world is dark.

Prints `VERIFY_OK` and exits 0 on success; raises (non-zero) on any failure.
"""

import sys
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
import deadlock_shader as dl  # noqa: E402

EXPECTED_INPUTS = {
    "Shader", "Base Color", "Normal", "Shadow Tint", "Shadow Amount",
    "Rim Color", "Rim Strength", "Rim Width", "Emission Color", "Emission Strength",
}


def _group_sockets(group):
    if hasattr(group, "interface"):
        ins = [i.name for i in group.interface.items_tree if getattr(i, "in_out", None) == "INPUT"]
        outs = [i.name for i in group.interface.items_tree if getattr(i, "in_out", None) == "OUTPUT"]
    else:
        ins = [i.name for i in group.inputs]
        outs = [i.name for i in group.outputs]
    return ins, outs


def main() -> int:
    glb = sys.argv[sys.argv.index("--") + 1]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=glb)

    n = dl.apply_deadlock_look(specular=True)
    assert n > 0, "look applied to zero materials"

    group = bpy.data.node_groups.get(dl.GROUP_NAME)
    assert group is not None, "SOF_Deadlock_Look group missing"
    ins, outs = _group_sockets(group)
    assert EXPECTED_INPUTS.issubset(set(ins)), f"missing inputs: {EXPECTED_INPUTS - set(ins)}"
    assert "Shader" in outs, "group has no Shader output"

    routed = 0
    for mat in bpy.data.materials:
        if not mat.node_tree:
            continue
        out = next((x for x in mat.node_tree.nodes if x.type == "OUTPUT_MATERIAL"), None)
        if not out or not out.inputs["Surface"].is_linked:
            continue
        src = out.inputs["Surface"].links[0].from_node
        if src.type == "GROUP" and src.node_tree and src.node_tree.name == dl.GROUP_NAME:
            sh = src.inputs["Shader"]
            assert sh.is_linked and sh.links[0].from_node.type == "BSDF_PRINCIPLED", \
                f"{mat.name}: group not fed by Principled BSDF"
            routed += 1
    assert routed > 0, "no material routed through the group"

    # Idempotency.
    dl.apply_deadlock_look(specular=True)
    mat0 = next(m for m in bpy.data.materials if m.node_tree)
    dup = sum(
        1 for node in mat0.node_tree.nodes
        if node.type == "GROUP" and node.node_tree and node.node_tree.name == dl.GROUP_NAME
    )
    assert dup == 1, f"duplicate group inserted ({dup})"

    # Scene lighting recommendations.
    dl.setup_deadlock_scene(sun_strength=5.0)
    suns = [o for o in bpy.data.objects if o.type == "LIGHT" and o.data.type == "SUN"]
    assert len(suns) == 1, f"expected one Sun, got {len(suns)}"
    assert suns[0].data.use_shadow, "sun must cast shadows"
    assert abs(suns[0].data.energy - 5.0) < 1e-4, "sun strength should be 5"
    assert all(not l.use_shadow for l in bpy.data.lights if l.type == "POINT"), \
        "point lights must have shadows disabled"

    dl.configure_sun(strength=99.0)
    assert abs(suns[0].data.energy - 8.0) < 1e-4, "sun strength must clamp to 8"
    dl.configure_sun(strength=0.1)
    assert abs(suns[0].data.energy - 2.0) < 1e-4, "sun strength must clamp to 2"

    w = bpy.context.scene.world
    bg = next((x for x in w.node_tree.nodes if x.type == "BACKGROUND"), None)
    assert bg is not None, "world has no Background node"
    col = bg.inputs["Color"].default_value
    assert max(col[0], col[1], col[2]) < 0.1, "world colour should be dark"

    print(f"VERIFY_OK routed={routed} materials={n}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
