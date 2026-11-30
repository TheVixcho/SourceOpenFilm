#!/usr/bin/env python3
"""Manage, import (.glb/.gltf/.fbx/.blend), apply, and RT-snapshot Deadlock animations in Blender."""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy


def parse_args() -> argparse.Namespace:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(description="SourceOpenFilm animation manager")
    sub = parser.add_subparsers(dest="cmd", required=True)

    sub.add_parser("list", help="List armatures and actions in the current .blend")

    p_apply = sub.add_parser("apply", help="Apply an action to a character armature")
    p_apply.add_argument("--anim", required=True, help="Action name to apply")
    p_apply.add_argument("--armature", default=None, help="Target armature name")

    p_imp = sub.add_parser("import-file", help="Import actions from .glb/.gltf/.fbx/.blend without duplicating meshes")
    p_imp.add_argument("--file", required=True, help="Source animation file (.glb, .gltf, .fbx, .blend)")
    p_imp.add_argument("--armature", default=None, help="Target armature name")
    p_imp.add_argument("--apply", default=None, help="Optional action name to activate after import")

    # Keep backwards-compatible alias
    p_glb = sub.add_parser("import-glb", help="Import actions from .glb")
    p_glb.add_argument("--glb", required=True, help="Source .glb file")
    p_glb.add_argument("--armature", default=None, help="Target armature name")
    p_glb.add_argument("--apply", default=None, help="Optional action name")

    p_rt = sub.add_parser("rt-snapshot", help="Render a Cycles raytraced preview frame to PNG")
    p_rt.add_argument("--out", required=True, help="Output PNG path")
    p_rt.add_argument("--anim", default=None, help="Optional action name")
    p_rt.add_argument("--frame", type=int, default=None, help="Frame number")
    p_rt.add_argument("--samples", type=int, default=32, help="Cycles samples")

    p_ed = sub.add_parser("apply-editor", help="Bake timeline clips and bone keyframes into .blend")
    p_ed.add_argument("--spec", required=True, help="Path to editor JSON spec")
    p_ed.add_argument("--armature", default=None, help="Target armature name")

    return parser.parse_args(argv)


def find_armature(name: str | None) -> bpy.types.Object:
    armatures = [obj for obj in bpy.data.objects if obj.type == "ARMATURE"]
    if not armatures:
        raise RuntimeError("No Armature object found in the scene.")
    if name:
        for arm in armatures:
            if arm.name == name:
                return arm
        raise RuntimeError(f"Armature '{name}' not found.")
    return armatures[0]


def assign_action(armature: bpy.types.Object, action: bpy.types.Action) -> None:
    armature.animation_data_create()
    armature.animation_data.action = action
    slots = getattr(action, "slots", None)
    if slots and len(slots) > 0:
        if getattr(armature.animation_data, "action_slot", None) is None:
            armature.animation_data.action_slot = slots[0]

    action.use_fake_user = True
    scene = bpy.context.scene
    start = max(1, math.floor(action.frame_range[0]))
    end = max(start + 1, math.ceil(action.frame_range[1]))
    scene.frame_start = start
    scene.frame_end = end
    scene.frame_current = start


def cmd_list() -> int:
    armatures = []
    for obj in bpy.data.objects:
        if obj.type == "ARMATURE":
            active = obj.animation_data.action.name if (obj.animation_data and obj.animation_data.action) else None
            armatures.append({"name": obj.name, "active_action": active})

    actions = []
    for act in sorted(bpy.data.actions, key=lambda a: a.name.lower()):
        actions.append({
            "name": act.name,
            "start": math.floor(act.frame_range[0]),
            "end": math.ceil(act.frame_range[1]),
        })

    print("ANIM_JSON:" + json.dumps({"armatures": armatures, "actions": actions}))
    return 0


def cmd_apply(anim_name: str, armature_name: str | None) -> int:
    if anim_name not in bpy.data.actions:
        print(f"Action '{anim_name}' not found in .blend.", file=sys.stderr)
        return 1
    arm = find_armature(armature_name)
    assign_action(arm, bpy.data.actions[anim_name])
    bpy.ops.wm.save_mainfile()
    print(f"ANIM_APPLIED:{arm.name}:{anim_name}")
    return 0


def cmd_import_file(file_path: str, armature_name: str | None, apply_name: str | None) -> int:
    src = Path(file_path).resolve()
    if not src.is_file():
        print(f"Animation file not found: {src}", file=sys.stderr)
        return 1

    target_arm = find_armature(armature_name)
    before_objs = set(bpy.data.objects)
    before_actions = set(bpy.data.actions)

    ext = src.suffix.lower()
    if ext in {".glb", ".gltf"}:
        bpy.ops.import_scene.gltf(filepath=str(src))
    elif ext == ".fbx":
        bpy.ops.import_scene.fbx(filepath=str(src))
    elif ext == ".blend":
        with bpy.data.libraries.load(str(src), link=False) as (data_from, data_to):
            data_to.actions = list(data_from.actions)
    else:
        print(f"Unsupported animation format '{ext}'. Use .glb, .gltf, .fbx, or .blend.", file=sys.stderr)
        return 1

    new_actions = [act for act in bpy.data.actions if act not in before_actions]
    for act in new_actions:
        act.use_fake_user = True

    if ext != ".blend":
        new_objs = [obj for obj in bpy.data.objects if obj not in before_objs]
        for obj in new_objs:
            bpy.data.objects.remove(obj, do_unlink=True)
        bpy.ops.outliner.orphans_purge(do_local_ids=True, do_linked_ids=True, do_recursive=True)

    if apply_name and apply_name in bpy.data.actions:
        assign_action(target_arm, bpy.data.actions[apply_name])
    elif new_actions and (target_arm.animation_data is None or target_arm.animation_data.action is None):
        assign_action(target_arm, new_actions[0])

    bpy.ops.wm.save_mainfile()
    print(f"ANIM_IMPORTED:{len(new_actions)}")
    return 0


def cmd_rt_snapshot(out_path: str, anim_name: str | None, frame: int | None, samples: int) -> int:
    scene = bpy.context.scene
    if anim_name and anim_name in bpy.data.actions:
        arm = find_armature(None)
        assign_action(arm, bpy.data.actions[anim_name])
    if frame is not None:
        scene.frame_set(frame)

    scene.render.engine = "CYCLES"
    scene.cycles.samples = max(8, samples)
    scene.cycles.use_denoising = True

    # Prefer GPU Cycles (OPTIX / CUDA) when available
    try:
        prefs = bpy.context.preferences.addons["cycles"].preferences
        for compute_type in ("OPTIX", "CUDA"):
            prefs.compute_device_type = compute_type
            prefs.get_devices()
            if any(d.type == compute_type for d in prefs.devices):
                for d in prefs.devices:
                    d.use = d.type == compute_type
                scene.cycles.device = "GPU"
                break
    except Exception:
        scene.cycles.device = "CPU"

    scene.render.resolution_x = 960
    scene.render.resolution_y = 720
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = str(Path(out_path).resolve())
    bpy.ops.render.render(write_still=True)
    print(f"RT_OK:{out_path}")
    return 0


def cmd_apply_editor(spec_path: str, armature_name: str | None) -> int:
    from mathutils import Euler

    spec_file = Path(spec_path).resolve()
    if not spec_file.is_file():
        print(f"Editor spec not found: {spec_file}", file=sys.stderr)
        return 1
    spec = json.loads(spec_file.read_text(encoding="utf-8"))

    arm = find_armature(armature_name)
    arm.animation_data_create()
    scene = bpy.context.scene
    scene.render.fps = int(spec.get("fps", 30))
    # Output resolution / aspect chosen in Timeline Settings (defaults 16:9).
    res_w = int(spec.get("res_w", 0))
    res_h = int(spec.get("res_h", 0))
    if res_w >= 16 and res_h >= 16:
        scene.render.resolution_x = res_w
        scene.render.resolution_y = res_h
        scene.render.resolution_percentage = 100

    # Rebuild NLA tracks cleanly
    for tr in list(arm.animation_data.nla_tracks):
        arm.animation_data.nla_tracks.remove(tr)

    clips = spec.get("clips", [])
    max_frame = 1

    # Helper: synthesize a Blender Action from a user-authored .sofanim.json clip (`custom/<name>`).
    project_root = Path(__file__).resolve().parents[2]
    custom_anims_dir = project_root / "assets" / "animations"

    def resolve_or_build_action(anim_name: str):
        act = bpy.data.actions.get(anim_name)
        if act is not None:
            return act
        if not anim_name.startswith("custom/") or not custom_anims_dir.is_dir():
            return None
        wanted = anim_name[len("custom/"):].strip().lower()
        for jf in custom_anims_dir.rglob("*.sofanim.json"):
            try:
                cdata = json.loads(jf.read_text(encoding="utf-8"))
            except Exception:
                continue
            cname = str(cdata.get("name", "")).strip().lower()
            if cname != wanted and jf.stem.replace(".sofanim", "").lower() != wanted:
                continue
            new_act = bpy.data.actions.new(name=anim_name)
            new_act.use_fake_user = True
            prev_act = arm.animation_data.action
            arm.animation_data.action = new_act
            slots = getattr(new_act, "slots", None)
            if slots and len(slots) > 0:
                arm.animation_data.action_slot = slots[0]
            for bname, f_map in cdata.get("bone_keyframes", {}).items():
                pbone = arm.pose.bones.get(bname)
                if not pbone:
                    continue
                pbone.rotation_mode = "QUATERNION"
                for f_s, dlt in f_map.items():
                    fr = max(1, int(f_s))
                    scene.frame_set(fr)
                    r = dlt.get("rot_deg", [0.0, 0.0, 0.0])
                    p = dlt.get("pos_offset", [0.0, 0.0, 0.0])
                    pbone.rotation_quaternion = Euler(
                        (math.radians(r[0]), math.radians(r[1]), math.radians(r[2])),
                        "XYZ",
                    ).to_quaternion()
                    pbone.location = (p[0], p[1], p[2])
                    pbone.keyframe_insert(data_path="rotation_quaternion", frame=fr)
                    pbone.keyframe_insert(data_path="location", frame=fr)
            arm.animation_data.action = prev_act
            return new_act
        return None

    if clips:
        track = arm.animation_data.nla_tracks.new()
        track.name = "SourceOpenFilm_Clips"
        arm.animation_data.action = None
        for idx, clip in enumerate(clips):
            anim_name = clip["anim"]
            act = resolve_or_build_action(anim_name)
            if not act:
                continue
            start_f = int(clip.get("start_frame", 1))
            end_f = max(start_f + 1, int(clip.get("end_frame", start_f + 30)))
            offset_f = max(0.0, float(clip.get("source_offset_frames", 0.0)))
            strip = track.strips.new(f"Clip_{idx}_{anim_name.split('/')[-1]}", start_f, act)
            if offset_f > 0.0:
                strip.action_frame_start = act.frame_range[0] + offset_f
                strip.action_frame_end = max(strip.action_frame_start + 1.0, strip.action_frame_start + (end_f - start_f))
            strip.frame_end = end_f
            max_frame = max(max_frame, end_f)

    bone_kfs = spec.get("bone_keyframes", {})
    if bone_kfs:
        edit_act_name = "SourceOpenFilm_BoneEdits"
        if edit_act_name in bpy.data.actions:
            bpy.data.actions.remove(bpy.data.actions[edit_act_name])
        edit_act = bpy.data.actions.new(name=edit_act_name)
        edit_act.use_fake_user = True
        arm.animation_data.action = edit_act
        slots = getattr(edit_act, "slots", None)
        if slots and len(slots) > 0 and getattr(arm.animation_data, "action_slot", None) is None:
            arm.animation_data.action_slot = slots[0]

        for bone_name, frames_map in bone_kfs.items():
            pbone = arm.pose.bones.get(bone_name)
            if not pbone:
                continue
            pbone.rotation_mode = "QUATERNION"
            for f_str, delta in frames_map.items():
                frame = max(1, int(f_str))
                max_frame = max(max_frame, frame)
                scene.frame_set(frame)
                rot_deg = delta.get("rot_deg", [0.0, 0.0, 0.0])
                pos_off = delta.get("pos_offset", [0.0, 0.0, 0.0])
                pbone.rotation_quaternion = Euler(
                    (math.radians(rot_deg[0]), math.radians(rot_deg[1]), math.radians(rot_deg[2])),
                    "XYZ",
                ).to_quaternion()
                pbone.location = (pos_off[0], pos_off[1], pos_off[2])
                pbone.keyframe_insert(data_path="rotation_quaternion", frame=frame)
                pbone.keyframe_insert(data_path="location", frame=frame)

        edit_track = arm.animation_data.nla_tracks.new()
        edit_track.name = "SourceOpenFilm_BoneEdits"
        arm.animation_data.action = None
        strip = edit_track.strips.new("BoneEdits", 1, edit_act)
        strip.blend_type = "COMBINE"
        strip.frame_end = max(2, max_frame)

    scene.frame_start = 1
    scene.frame_end = max(30, max_frame)
    scene.frame_current = 1

    # Apply Character root placement (glTF Y-up -> Blender Z-up)
    char_pos = spec.get("char_pos", [0.0, 0.0, 0.0])
    char_rot = spec.get("char_rot_deg", [0.0, 0.0, 0.0])
    char_scale = max(0.01, float(spec.get("char_scale", 1.0)))
    arm.location = (float(char_pos[0]), -float(char_pos[2]), float(char_pos[1]))
    arm.rotation_mode = "XYZ"
    arm.rotation_euler = (
        math.radians(float(char_rot[0])),
        -math.radians(float(char_rot[2])),
        math.radians(float(char_rot[1])),
    )
    arm.scale = (char_scale, char_scale, char_scale)

    # Hide any character sub-parts/accessories toggled off in the Editor
    hidden_parts = set(spec.get("hidden_parts", []))
    if hidden_parts:
        import bmesh
        for obj in list(bpy.data.objects):
            if obj.type != "MESH" or obj.data is None:
                continue
            mats = [slot.material.name if slot.material else f"part_{i}" for i, slot in enumerate(obj.material_slots)]
            if not mats:
                continue
            hidden_indices = {
                i for i, mname in enumerate(mats)
                if f"{obj.name}::{mname}" in hidden_parts
            }
            if len(hidden_indices) == len(mats):
                obj.hide_render = True
                obj.hide_viewport = True
            elif hidden_indices:
                bm = bmesh.new()
                bm.from_mesh(obj.data)
                del_faces = [f for f in bm.faces if f.material_index in hidden_indices]
                if del_faces:
                    bmesh.ops.delete(bm, geom=del_faces, context="FACES")
                    bm.to_mesh(obj.data)
                    obj.data.update()
                bm.free()

    # Clear any previous SourceOpenFilm 3D background collection
    env_col_name = "SOF_BackgroundEnv"
    if env_col_name in bpy.data.collections:
        old_col = bpy.data.collections[env_col_name]
        for obj in list(old_col.objects):
            bpy.data.objects.remove(obj, do_unlink=True)
        bpy.data.collections.remove(old_col)

    bg_kind = spec.get("bg_kind", "None")
    bg_path = spec.get("bg_path")
    scene.render.film_transparent = False
    # Export may request a transparent film (background layer hidden).
    if spec.get("transparent_bg", False):
        scene.render.film_transparent = True
        scene.render.image_settings.color_mode = "RGBA"

    if bg_kind == "Env3D" and bg_path and Path(bg_path).is_file():
        env_col = bpy.data.collections.new(env_col_name)
        scene.collection.children.link(env_col)
        before = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=str(Path(bg_path).resolve()))
        env_objs = [o for o in bpy.data.objects if o not in before]
        env_pos = spec.get("env_pos", [0.0, 0.0, 0.0])
        env_rot_y = float(spec.get("env_rot_y", 0.0))
        env_scale = max(0.005, float(spec.get("env_scale", 1.0)))

        parent_empty = bpy.data.objects.new("SOF_EnvRoot", None)
        env_col.objects.link(parent_empty)
        parent_empty.location = (float(env_pos[0]), -float(env_pos[2]), float(env_pos[1]))
        parent_empty.rotation_euler = (0.0, 0.0, math.radians(env_rot_y))
        parent_empty.scale = (env_scale, env_scale, env_scale)

        for o in env_objs:
            for c in list(o.users_collection):
                c.objects.unlink(o)
            env_col.objects.link(o)
            if o.parent is None:
                o.parent = parent_empty

        if scene.camera:
            scene.camera.data.clip_end = 5000.0

    elif bg_kind == "Image" and bg_path and Path(bg_path).is_file():
        if scene.world is None:
            scene.world = bpy.data.worlds.new("SOF_World")
        wt = scene.world.node_tree
        wt.nodes.clear()
        out_n = wt.nodes.new("ShaderNodeOutputWorld")
        bg_lit = wt.nodes.new("ShaderNodeBackground")
        bg_lit.inputs["Color"].default_value = (0.045, 0.052, 0.068, 1.0)
        bg_lit.inputs["Strength"].default_value = 0.8
        bg_cam = wt.nodes.new("ShaderNodeBackground")
        bg_cam.inputs["Strength"].default_value = 1.0
        img_n = wt.nodes.new("ShaderNodeTexImage")
        img_n.image = bpy.data.images.load(str(Path(bg_path).resolve()), check_existing=True)
        img_n.extension = "EXTEND"
        tex_coord = wt.nodes.new("ShaderNodeTexCoord")
        lp = wt.nodes.new("ShaderNodeLightPath")
        mix_sh = wt.nodes.new("ShaderNodeMixShader")
        wt.links.new(tex_coord.outputs["Window"], img_n.inputs["Vector"])
        wt.links.new(img_n.outputs["Color"], bg_cam.inputs["Color"])
        wt.links.new(lp.outputs["Is Camera Ray"], mix_sh.inputs["Fac"])
        wt.links.new(bg_lit.outputs["Background"], mix_sh.inputs[1])
        wt.links.new(bg_cam.outputs["Background"], mix_sh.inputs[2])
        wt.links.new(mix_sh.outputs["Shader"], out_n.inputs["Surface"])

    # Bake Custom Lights (Sun & Point) when enabled
    lights_col_name = "SOF_CustomLights"
    if lights_col_name in bpy.data.collections:
        old_lcol = bpy.data.collections[lights_col_name]
        for obj in list(old_lcol.objects):
            bpy.data.objects.remove(obj, do_unlink=True)
        bpy.data.collections.remove(old_lcol)

    if spec.get("use_custom_lights", False):
        from mathutils import Vector

        # Disable auto 3-point lights if custom lights are provided
        for obj in list(bpy.data.objects):
            if obj.type == "LIGHT" and obj.name in {"Key_Light", "Fill_Light", "Rim_Light"}:
                obj.hide_render = True
                obj.hide_viewport = True

        lcol = bpy.data.collections.new(lights_col_name)
        scene.collection.children.link(lcol)
        for idx, lspec in enumerate(spec.get("lights", [])):
            if not lspec.get("enabled", True):
                continue
            kind = lspec.get("kind", "Point")
            col = lspec.get("color", [1.0, 1.0, 1.0])
            intensity = float(lspec.get("intensity", 1.0))
            if kind == "Sun":
                ldata = bpy.data.lights.new(name=f"SOF_Sun_{idx}", type="SUN")
                ldata.color = (col[0], col[1], col[2])
                ldata.energy = intensity * 3.0
                lobj = bpy.data.objects.new(lspec.get("name", f"Sun_{idx}"), ldata)
                lcol.objects.link(lobj)
                az = math.radians(float(lspec.get("azimuth_deg", 35.0)))
                el = math.radians(float(lspec.get("elevation_deg", 45.0)))
                gdir = Vector((math.cos(el) * math.sin(az), math.sin(el), math.cos(el) * math.cos(az)))
                bdir = Vector((gdir.x, -gdir.z, gdir.y))
                lobj.location = bdir * 5.0
                lobj.rotation_euler = (-bdir).to_track_quat("-Z", "Y").to_euler()
            else:
                ldata = bpy.data.lights.new(name=f"SOF_Point_{idx}", type="POINT")
                ldata.color = (col[0], col[1], col[2])
                ldata.energy = intensity * 120.0
                ldata.shadow_soft_size = 0.25
                lobj = bpy.data.objects.new(lspec.get("name", f"Point_{idx}"), ldata)
                lcol.objects.link(lobj)
                lp = lspec.get("pos", [0.0, 2.0, 0.0])
                lobj.location = (float(lp[0]), -float(lp[2]), float(lp[1]))

    # Bake Camera Keyframes onto active scene camera
    cam_kfs = spec.get("camera_keyframes", [])
    if cam_kfs:
        from mathutils import Vector

        cam_obj = scene.camera
        if cam_obj is None:
            cam_data = bpy.data.cameras.new("SOF_Camera")
            cam_obj = bpy.data.objects.new("SOF_Camera", cam_data)
            scene.collection.objects.link(cam_obj)
            scene.camera = cam_obj

        cam_obj.data.clip_end = 5000.0
        cam_obj.rotation_mode = "XYZ"
        if cam_obj.animation_data and cam_obj.animation_data.action:
            cam_obj.animation_data.action = None

        for kf in cam_kfs:
            frame = max(1, int(kf.get("frame", 1)))
            max_frame = max(max_frame, frame)
            tgt = kf.get("target", [0.0, 1.0, 0.0])
            yaw = float(kf.get("yaw", 0.45))
            pitch = float(kf.get("pitch", 0.18))
            dist = max(0.2, float(kf.get("distance", 3.2)))
            fov_deg = max(15.0, min(110.0, float(kf.get("fov_deg", 42.0))))

            gx = float(tgt[0]) + dist * math.cos(pitch) * math.sin(yaw)
            gy = float(tgt[1]) + dist * math.sin(pitch)
            gz = float(tgt[2]) + dist * math.cos(pitch) * math.cos(yaw)

            cam_bl = Vector((gx, -gz, gy))
            tgt_bl = Vector((float(tgt[0]), -float(tgt[2]), float(tgt[1])))

            cam_obj.location = cam_bl
            cam_obj.rotation_euler = (tgt_bl - cam_bl).to_track_quat("-Z", "Y").to_euler()
            cam_obj.data.lens_unit = "FOV"
            cam_obj.data.angle = math.radians(fov_deg)
            cam_obj.keyframe_insert(data_path="location", frame=frame)
            cam_obj.keyframe_insert(data_path="rotation_euler", frame=frame)
            cam_obj.data.keyframe_insert(data_path="lens", frame=frame)
            scene.frame_end = max(scene.frame_end, max_frame)

    # Bake Particle Emitters (deadlock VPK sprites & preset FX) into SOF_Particles collection
    part_col_name = "SOF_Particles"
    if part_col_name in bpy.data.collections:
        old_pcol = bpy.data.collections[part_col_name]
        for obj in list(old_pcol.objects):
            bpy.data.objects.remove(obj, do_unlink=True)
        bpy.data.collections.remove(old_pcol)

    particles_spec = [p for p in spec.get("particles", []) if p.get("enabled", True)]
    if particles_spec:
        pcol = bpy.data.collections.new(part_col_name)
        scene.collection.children.link(pcol)
        # Shared unit octahedron vertices for small emitter/particle meshes
        oct_verts = [
            (0.0, 0.0, 0.5),
            (0.5, 0.0, 0.0),
            (0.0, 0.5, 0.0),
            (-0.5, 0.0, 0.0),
            (0.0, -0.5, 0.0),
            (0.0, 0.0, -0.5),
        ]
        oct_faces = [
            (0, 1, 2), (0, 2, 3), (0, 3, 4), (0, 4, 1),
            (5, 2, 1), (5, 3, 2), (5, 4, 3), (5, 1, 4),
        ]
        for idx, pspec in enumerate(particles_spec):
            pname = re.sub(r"[^a-zA-Z0-9_]+", "_", str(pspec.get("name", f"fx_{idx}")))[:28]
            col = pspec.get("color", [1.0, 0.7, 0.2])
            additive = bool(pspec.get("additive", True))

            dot_mesh = bpy.data.meshes.new(f"SOF_PartDotMesh_{idx}")
            dot_mesh.from_pydata([(v[0] * 0.25, v[1] * 0.25, v[2] * 0.25) for v in oct_verts], [], oct_faces)
            dot_mat = bpy.data.materials.new(name=f"SOF_PartMat_{idx}")
            dot_mat.use_nodes = True
            bsdf = dot_mat.node_tree.nodes.get("Principled BSDF")
            if bsdf is not None:
                bsdf.inputs["Base Color"].default_value = (float(col[0]), float(col[1]), float(col[2]), 1.0)
                if "Emission Color" in bsdf.inputs:
                    bsdf.inputs["Emission Color"].default_value = (float(col[0]), float(col[1]), float(col[2]), 1.0)
                if "Emission Strength" in bsdf.inputs:
                    bsdf.inputs["Emission Strength"].default_value = 5.0 if additive else 1.4
                if "Roughness" in bsdf.inputs:
                    bsdf.inputs["Roughness"].default_value = 0.25 if additive else 0.7
            dot_mesh.materials.append(dot_mat)
            dot_obj = bpy.data.objects.new(f"SOF_PartDot_{idx}", dot_mesh)
            dot_obj.hide_render = True
            dot_obj.hide_viewport = True
            pcol.objects.link(dot_obj)

            em_mesh = bpy.data.meshes.new(f"SOF_PartEmitMesh_{idx}")
            em_mesh.from_pydata([(v[0] * 0.2, v[1] * 0.2, v[2] * 0.2) for v in oct_verts], [], oct_faces)
            em_obj = bpy.data.objects.new(f"SOF_Particle_{pname}_{idx}", em_mesh)
            pp = pspec.get("pos", [0.0, 1.0, 0.0])
            em_obj.location = (float(pp[0]), -float(pp[2]), float(pp[1]))
            em_obj.show_instancer_for_render = False
            em_obj.show_instancer_for_viewport = True
            pcol.objects.link(em_obj)

            psys_mod = em_obj.modifiers.new(name="ParticleSystem", type="PARTICLE_SYSTEM")
            pset = psys_mod.particle_system.settings
            pset.count = max(8, min(2000, int(pspec.get("count", 80))))
            sf = max(1, int(pspec.get("start_frame", 1)))
            ef = max(sf + 1, int(pspec.get("end_frame", 240)))
            pset.frame_start = float(sf)
            pset.frame_end = float(ef)
            pset.lifetime = max(4.0, float(pspec.get("lifetime", 1.2)) * fps)
            pset.lifetime_random = 0.35
            pset.emit_from = "VOLUME"
            pset.normal_factor = float(pspec.get("speed", 1.5))
            pset.factor_random = float(pspec.get("spread", 0.5)) * 2.0
            pset.object_align_factor = (0.0, 0.0, float(pspec.get("speed", 1.5)) * 0.6)
            pset.render_type = "OBJECT"
            pset.instance_object = dot_obj
            pset.particle_size = max(0.02, float(pspec.get("scale", 0.14)) * 0.45)
            pset.size_random = 0.4
            pset.effector_weights.gravity = max(-2.0, min(2.0, -float(pspec.get("gravity", -0.5)) * 0.45))
            max_frame = max(max_frame, ef)
            scene.frame_end = max(scene.frame_end, max_frame)

    # Deadlock-style look on the WHOLE baked scene (hero + imported environment)
    # so the render matches the in-game look instead of flat/clay materials.
    # Mirrors the import-time look; honours the spec's `deadlock_look` flag.
    if spec.get("deadlock_look", True):
        try:
            sys.path.insert(0, str(Path(__file__).resolve().parent))
            import deadlock_shader as _dl
            n_look = _dl.apply_deadlock_look(specular=bool(spec.get("specular", True)))
            # Only add the shadow-casting sun / dark world when the scene has no
            # user-authored custom lights, so we never fight explicit lighting.
            if not spec.get("use_custom_lights", False):
                _dl.setup_deadlock_scene(sun_strength=float(spec.get("sun_strength", 5.0)))
            else:
                _dl.configure_point_lights()
            print(f"DEADLOCK_LOOK:{n_look}")
        except Exception as e:  # noqa: BLE001 - never fail the bake over styling
            print(f"DEADLOCK_LOOK_SKIPPED:{e}")

    bpy.ops.wm.save_mainfile()
    print(f"EDITOR_APPLIED:{arm.name}:{max_frame}")
    return 0


def main() -> int:
    args = parse_args()
    if args.cmd == "list":
        return cmd_list()
    if args.cmd == "apply":
        return cmd_apply(args.anim, args.armature)
    if args.cmd == "import-glb":
        return cmd_import_file(args.glb, args.armature, args.apply)
    if args.cmd == "rt-snapshot":
        return cmd_rt_snapshot(args.out, args.anim, args.frame, args.samples)
    if args.cmd == "apply-editor":
        return cmd_apply_editor(args.spec, args.armature)
    return cmd_import_file(args.file, args.armature, args.apply)


if __name__ == "__main__":
    raise SystemExit(main())
