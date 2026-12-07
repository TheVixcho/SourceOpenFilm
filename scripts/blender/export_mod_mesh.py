"""Export skinned meshes from a .blend for the studio's mod writer (`studio/src/modding/blend_mesh.rs`).

Run headless, with the .blend's own scripts disabled (a downloaded file is untrusted):

    blender --background --disable-autoexec --factory-startup <file.blend> \
        --python scripts/blender/export_mod_mesh.py -- --out <dir> [--list] [--objects a,b,c] [--images]

`--list` only writes `<dir>/objects.json`, listing every mesh with its armature, materials and bounds,
so the studio can offer a choice. Without it, the chosen meshes (default: every mesh deformed by an
armature) are written to `<dir>/mesh.json` + `<dir>/mesh.bin`:

- Modifiers are applied except Armature, so the geometry is in the armature's rest pose.
- Positions are in armature space, in metres, as in the .blend (the studio converts to game units).
- Vertices are split per corner (normal, tangent, UV), so each output vertex has a single value.
- Up to 4 bone weights per vertex, by vertex-group name, normalised.
- `--images` also saves every image the chosen materials use as PNG under `<dir>/images/`.

Nothing is written outside `--out`.
"""
import json
import os
import struct
import sys

import bmesh
import bpy
import numpy as np


def _args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = {"out": None, "list": False, "objects": None, "images": False}
    i = 0
    while i < len(argv):
        a = argv[i]
        if a == "--out":
            out["out"] = argv[i + 1]
            i += 1
        elif a == "--objects":
            out["objects"] = [s for s in argv[i + 1].split(",") if s]
            i += 1
        elif a == "--list":
            out["list"] = True
        elif a == "--images":
            out["images"] = True
        i += 1
    if not out["out"]:
        raise SystemExit("--out is required")
    return out


def _armature_of(obj):
    for m in obj.modifiers:
        if m.type == 'ARMATURE' and m.object is not None:
            return m.object
    if obj.parent is not None and obj.parent.type == 'ARMATURE':
        return obj.parent
    return None


def _material_names(obj):
    return [s.material.name if s.material else "" for s in obj.material_slots]


def _bounds(obj):
    from mathutils import Vector
    pts = [obj.matrix_world @ Vector(c) for c in obj.bound_box]
    return [[min(p[i] for p in pts) for i in range(3)], [max(p[i] for p in pts) for i in range(3)]]


def list_objects(out_dir):
    items = []
    for obj in bpy.data.objects:
        if obj.type != 'MESH':
            continue
        arm = _armature_of(obj)
        items.append({
            "name": obj.name,
            "armature": arm.name if arm else None,
            "materials": _material_names(obj),
            "vertices": len(obj.data.vertices),
            "hidden": bool(obj.hide_get() or obj.hide_render),
            "bounds": _bounds(obj),
        })
    arms = []
    for obj in bpy.data.objects:
        if obj.type == 'ARMATURE':
            arms.append({"name": obj.name, "bones": [b.name for b in obj.data.bones]})
    with open(os.path.join(out_dir, "objects.json"), "w", encoding="utf-8") as f:
        json.dump({"objects": items, "armatures": arms}, f, indent=1)


def _evaluated_rest_mesh(obj, depsgraph):
    """The object's mesh with every modifier but Armature applied, triangulated."""
    saved = []
    for m in obj.modifiers:
        if m.type == 'ARMATURE':
            saved.append((m, m.show_viewport))
            m.show_viewport = False
    depsgraph.update()
    eval_obj = obj.evaluated_get(depsgraph)
    mesh = bpy.data.meshes.new_from_object(eval_obj, preserve_all_data_layers=True, depsgraph=depsgraph)
    for m, v in saved:
        m.show_viewport = v
    depsgraph.update()
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    bm.to_mesh(mesh)
    bm.free()
    return mesh


def export_object(obj, depsgraph, bone_index, bones):
    arm = _armature_of(obj)
    mesh = _evaluated_rest_mesh(obj, depsgraph)
    uv_name = mesh.uv_layers.active.name if mesh.uv_layers.active else None
    if uv_name is None:
        raise SystemExit(f"{obj.name} has no UV map")
    mesh.calc_tangents(uvmap=uv_name)

    to_arm = (arm.matrix_world.inverted() if arm else np.eye(4)) @ obj.matrix_world
    m3 = np.array(to_arm.to_3x3())
    nmat = np.array(to_arm.to_3x3().inverted().transposed())
    mt = np.array(to_arm)

    nl = len(mesh.loops)
    nv = len(mesh.vertices)
    co = np.empty(nv * 3, np.float32)
    mesh.vertices.foreach_get("co", co)
    co = co.reshape(nv, 3) @ mt[:3, :3].T + mt[:3, 3]
    loop_v = np.empty(nl, np.int32)
    mesh.loops.foreach_get("vertex_index", loop_v)
    lnorm = np.empty(nl * 3, np.float32)
    mesh.loops.foreach_get("normal", lnorm)
    ltan = np.empty(nl * 3, np.float32)
    mesh.loops.foreach_get("tangent", ltan)
    lsign = np.empty(nl, np.float32)
    mesh.loops.foreach_get("bitangent_sign", lsign)
    uv = np.empty(nl * 2, np.float32)
    mesh.uv_layers[uv_name].data.foreach_get("uv", uv)
    lnorm = lnorm.reshape(nl, 3) @ nmat.T
    lnorm /= np.maximum(np.linalg.norm(lnorm, axis=1, keepdims=True), 1e-12)
    ltan = ltan.reshape(nl, 3) @ m3.T
    ltan /= np.maximum(np.linalg.norm(ltan, axis=1, keepdims=True), 1e-12)
    uv = uv.reshape(nl, 2)

    # Bone weights per original vertex (top 4, normalised).
    group_bone = {g.index: bone_index.get(g.name) for g in obj.vertex_groups}
    vb = np.zeros((nv, 4), np.int32)
    vw = np.zeros((nv, 4), np.float32)
    unweighted = 0
    for v in mesh.vertices:
        pairs = [(g.weight, group_bone.get(g.group)) for g in v.groups]
        pairs = sorted([p for p in pairs if p[1] is not None and p[0] > 0], reverse=True)[:4]
        total = sum(w for w, _ in pairs)
        if total <= 0:
            unweighted += 1
            continue
        for k, (w, b) in enumerate(pairs):
            vb[v.index, k] = b
            vw[v.index, k] = w / total

    # Split per corner: one output vertex per distinct (vertex, normal, tangent, sign, uv).
    key = np.concatenate([
        loop_v[:, None].astype(np.float64),
        np.round(lnorm, 4), np.round(ltan, 4), lsign[:, None], np.round(uv, 6),
    ], axis=1)
    _, first, inverse = np.unique(key, axis=0, return_index=True, return_inverse=True)
    inverse = inverse.reshape(-1)
    src_v = loop_v[first]

    tri_loops = np.empty(len(mesh.loop_triangles) * 3, np.int32)
    mesh.loop_triangles.foreach_get("loops", tri_loops)
    tri_mat = np.empty(len(mesh.loop_triangles), np.int32)
    mesh.loop_triangles.foreach_get("material_index", tri_mat)
    tris = inverse[tri_loops].astype(np.uint32).reshape(-1, 3)

    out = {
        "positions": co[src_v].astype(np.float32),
        "normals": lnorm[first].astype(np.float32),
        "tangents": np.concatenate([ltan[first], lsign[first][:, None]], axis=1).astype(np.float32),
        "uvs": uv[first].astype(np.float32),
        "bones": vb[src_v].astype(np.uint16),
        "weights": vw[src_v].astype(np.float32),
        "triangles": tris,
        "tri_material": tri_mat.astype(np.uint16),
    }
    materials = _material_names(obj) or [""]
    bpy.data.meshes.remove(mesh)
    return out, materials, unweighted


def main():
    args = _args()
    out_dir = os.path.abspath(args["out"])
    os.makedirs(out_dir, exist_ok=True)
    if args["list"]:
        list_objects(out_dir)
        print("EXPORT_OK:list")
        return

    objs = [o for o in bpy.data.objects if o.type == 'MESH']
    if args["objects"]:
        wanted = set(args["objects"])
        objs = [o for o in objs if o.name in wanted]
        missing = wanted - {o.name for o in objs}
        if missing:
            raise SystemExit(f"objects not found: {sorted(missing)}")
    else:
        objs = [o for o in objs if _armature_of(o) is not None and not o.hide_render]

    bones, bone_index = [], {}
    for o in objs:
        arm = _armature_of(o)
        for b in (arm.data.bones if arm else []):
            if b.name not in bone_index:
                bone_index[b.name] = len(bones)
                bones.append(b.name)

    depsgraph = bpy.context.evaluated_depsgraph_get()
    manifest = {"bones": bones, "objects": []}
    images = {}
    with open(os.path.join(out_dir, "mesh.bin"), "wb") as fbin:
        for o in objs:
            data, materials, unweighted = export_object(o, depsgraph, bone_index, bones)
            entry = {"name": o.name, "materials": materials, "unweighted_vertices": unweighted,
                     "vertex_count": int(len(data["positions"])), "triangle_count": int(len(data["tri_material"])),
                     "arrays": {}}
            for k, arr in data.items():
                arr = np.ascontiguousarray(arr)
                entry["arrays"][k] = {"offset": fbin.tell(), "dtype": str(arr.dtype), "shape": list(arr.shape)}
                fbin.write(arr.tobytes())
            manifest["objects"].append(entry)
            print(f"exported {o.name}: {entry['vertex_count']} vertices, {entry['triangle_count']} triangles", flush=True)
            for slot in o.material_slots:
                mat = slot.material
                if mat and mat.use_nodes and mat.node_tree:
                    for n in mat.node_tree.nodes:
                        if n.type == 'TEX_IMAGE' and n.image and n.image.size[0] > 0:
                            images.setdefault(mat.name, []).append(n.image)

    manifest["images"] = {}
    if args["images"]:
        img_dir = os.path.join(out_dir, "images")
        os.makedirs(img_dir, exist_ok=True)
        for mat, imgs in images.items():
            names = []
            for im in imgs:
                path = os.path.join(img_dir, im.name + ".png")
                if not os.path.exists(path):
                    copy = im.copy()
                    copy.filepath_raw = path
                    copy.file_format = 'PNG'
                    copy.save()
                    bpy.data.images.remove(copy)
                names.append({"name": im.name, "file": os.path.relpath(path, out_dir),
                              "colorspace": im.colorspace_settings.name})
            manifest["images"][mat] = names

    with open(os.path.join(out_dir, "mesh.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=1)
    print("EXPORT_OK:mesh", flush=True)


main()
