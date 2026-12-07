"""Build a .blend from a studio model edit (Composition → Model), for further work in Blender.

    blender --background --factory-startup --python scripts/blender/import_mod_mesh.py -- \
        --glb <hero.glb> --mesh <dir with mesh.json + mesh.bin> --out <file.blend>

The hero's glb (Source2Viewer export) gives the armature and the materials; its meshes are
replaced by the edited ones from `mesh.json` / `mesh.bin` (`studio/src/modding/blend_mesh.rs`
layout: game axes, metres, armature space, Blender UVs, 4 weights per vertex).

The armature is turned so its own space is the game's (Z up both ways, only a yaw differs from
the glTF import), which is what `export_mod_mesh.py` reads back: the .blend can go straight
into "Skin from Blender…". Images are packed so the file stands alone.

Nothing is written except `--out`.
"""
import json
import math
import os
import sys

import bpy
import numpy as np
from mathutils import Matrix


def _args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = {}
    for k, v in zip(argv[::2], argv[1::2]):
        out[k.lstrip("-")] = v
    for k in ("glb", "mesh", "out"):
        if k not in out:
            raise SystemExit(f"missing --{k}")
    return out


def _arrays(manifest_obj, blob):
    dt = {"float32": np.float32, "uint32": np.uint32, "uint16": np.uint16}
    out = {}
    for name, a in manifest_obj["arrays"].items():
        n = int(np.prod(a["shape"]))
        arr = np.frombuffer(blob, dtype=dt[a["dtype"]], count=n, offset=a["offset"])
        out[name] = arr.reshape(a["shape"])
    return out


def main():
    args = _args()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=args["glb"])

    arms = [o for o in bpy.context.scene.objects if o.type == "ARMATURE"]
    if not arms:
        raise SystemExit("the glb has no armature")
    arm = arms[0]
    materials = {}
    for o in list(bpy.context.scene.objects):
        if o.type == "MESH":
            for slot in o.material_slots:
                if slot.material:
                    materials.setdefault(slot.material.name, slot.material)
            bpy.data.objects.remove(o, do_unlink=True)

    # Armature space = game axes: glTF import is game rotated by -90° about Z.
    bpy.ops.object.select_all(action="DESELECT")
    world = arm.matrix_world.copy()
    arm.parent = None
    arm.matrix_world = Matrix.Rotation(math.radians(90.0), 4, "Z") @ world
    arm.select_set(True)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    for o in list(bpy.context.scene.objects):
        if o.type == "EMPTY" and not o.children:
            bpy.data.objects.remove(o, do_unlink=True)

    with open(os.path.join(args["mesh"], "mesh.json"), encoding="utf-8") as f:
        manifest = json.load(f)
    with open(os.path.join(args["mesh"], "mesh.bin"), "rb") as f:
        blob = f.read()
    bones = manifest["bones"]

    for mo in manifest["objects"]:
        a = _arrays(mo, blob)
        pos, tris = a["positions"], a["triangles"]
        me = bpy.data.meshes.new(mo["name"])
        me.vertices.add(len(pos))
        me.vertices.foreach_set("co", pos.astype(np.float32).ravel())
        me.loops.add(len(tris) * 3)
        me.loops.foreach_set("vertex_index", tris.astype(np.int32).ravel())
        me.polygons.add(len(tris))
        me.polygons.foreach_set("loop_start", np.arange(0, len(tris) * 3, 3, dtype=np.int32))
        me.polygons.foreach_set("loop_total", np.full(len(tris), 3, dtype=np.int32))
        me.polygons.foreach_set("material_index", a["tri_material"].astype(np.int32).ravel())
        uv = me.uv_layers.new(name="UVMap")
        uv.data.foreach_set("uv", a["uvs"][tris.ravel()].astype(np.float32).ravel())
        me.update(calc_edges=True)
        me.validate(clean_customdata=False)
        me.polygons.foreach_set("use_smooth", np.ones(len(me.polygons), dtype=bool))
        me.normals_split_custom_set_from_vertices([tuple(n) for n in a["normals"]])
        for name in mo["materials"]:
            mat = materials.get(name) or bpy.data.materials.get(name) or bpy.data.materials.new(name)
            me.materials.append(mat)

        ob = bpy.data.objects.new(mo["name"], me)
        bpy.context.scene.collection.objects.link(ob)
        ob.parent = arm
        mod = ob.modifiers.new("Armature", "ARMATURE")
        mod.object = arm
        groups = {}
        bw, ww = a["bones"], a["weights"]
        for v in range(len(pos)):
            for k in range(4):
                w = float(ww[v][k])
                if w <= 0.0:
                    continue
                b = int(bw[v][k])
                name = bones[b] if b < len(bones) else None
                if name is None:
                    continue
                g = groups.get(name)
                if g is None:
                    g = groups[name] = ob.vertex_groups.new(name=name)
                g.add([v], w, "ADD")

    try:
        bpy.ops.file.pack_all()
    except RuntimeError as e:
        print(f"note: could not pack every image: {e}")
    out = os.path.abspath(args["out"])
    os.makedirs(os.path.dirname(out), exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=out, compress=True)
    print(f"IMPORT_OK:{out}")


main()
