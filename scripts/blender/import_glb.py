#!/usr/bin/env python3
"""Import a Deadlock .glb asset into Blender with base lighting, camera, and preserved animations."""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

# Allow running as `blender --python import_glb.py` from any CWD.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import deadlock_shader  # noqa: E402

CONFIG_PATH = Path(__file__).resolve().parents[2] / "config" / "paths.json"


def parse_args() -> argparse.Namespace:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(description="SourceOpenFilm Blender GLB importer")
    parser.add_argument("--glb", required=True, help="Path to .glb file to import")
    parser.add_argument("--out", required=True, help="Output .blend path inside SourceOpenFilm")
    parser.add_argument("--fps", type=int, default=None, help="Scene FPS")
    parser.add_argument("--engine", default=None, help="Render engine (BLENDER_EEVEE or CYCLES)")
    parser.add_argument("--anim", default=None, help="Optional default action name to activate")
    parser.add_argument("--append-only", action="store_true", help="Keep existing scene objects")
    parser.add_argument(
        "--no-deadlock-look",
        action="store_true",
        help="Skip the Deadlock-style shader + lighting (plain imported PBR)",
    )
    parser.add_argument(
        "--no-specular",
        action="store_true",
        help="Disable the specular highlight on all materials",
    )
    parser.add_argument(
        "--sun-strength",
        type=float,
        default=5.0,
        help="Sun (key shadow light) strength, recommended 2-8 (default 5)",
    )
    return parser.parse_args(argv)


def load_config() -> dict:
    root = CONFIG_PATH.parents[1]
    target = CONFIG_PATH if CONFIG_PATH.is_file() else (root / "config" / "paths.example.json")
    if target.is_file():
        with target.open("r", encoding="utf-8") as fh:
            cfg = json.load(fh)
        if cfg.get("project_root") in (".", "", None):
            cfg["project_root"] = str(root)
        return cfg
    return {}


def assert_safe_output(out_path: Path, cfg: dict) -> Path:
    resolved = out_path.resolve()
    if any(part.lower() == "steamapps" for part in resolved.parts):
        raise ValueError(f"Forbidden output path under steamapps: {resolved}")
    root_str = cfg.get("project_root")
    if root_str:
        root = Path(root_str).resolve()
        if resolved != root and root not in resolved.parents:
            raise ValueError(f"Output .blend must stay inside {root}: {resolved}")
    return resolved


def configure_render(scene: bpy.types.Scene, engine: str, fps: int) -> None:
    available = [e.identifier for e in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items]
    scene.render.engine = engine if engine in available else available[0]
    scene.render.fps = fps
    scene.render.resolution_x = 1920
    scene.render.resolution_y = 1080
    scene.render.resolution_percentage = 100

    views = [v.name for v in scene.view_settings.bl_rna.properties["view_transform"].enum_items]
    if "AgX" in views:
        scene.view_settings.view_transform = "AgX"


def tune_materials() -> None:
    """Adjust imported PBR materials for clean EEVEE/Cycles shading."""
    for mat in bpy.data.materials:
        if not mat.node_tree:
            continue
        for node in mat.node_tree.nodes:
            if node.type == "BSDF_PRINCIPLED":
                if "Specular IOR Level" in node.inputs and not node.inputs["Specular IOR Level"].is_linked:
                    node.inputs["Specular IOR Level"].default_value = 0.35


def compute_bounds(objects: list[bpy.types.Object]) -> tuple[Vector, float]:
    mins = Vector((1e9, 1e9, 1e9))
    maxs = Vector((-1e9, -1e9, -1e9))
    found = False
    for obj in objects:
        if obj.type != "MESH":
            continue
        found = True
        for corner in obj.bound_box:
            world_pt = obj.matrix_world @ Vector(corner)
            mins.x = min(mins.x, world_pt.x)
            mins.y = min(mins.y, world_pt.y)
            mins.z = min(mins.z, world_pt.z)
            maxs.x = max(maxs.x, world_pt.x)
            maxs.y = max(maxs.y, world_pt.y)
            maxs.z = max(maxs.z, world_pt.z)
    if not found:
        return Vector((0.0, 0.0, 1.0)), 2.0
    center = (mins + maxs) * 0.5
    radius = max((maxs - mins).length * 0.5, 0.5)
    return center, radius


def add_three_point_lighting(center: Vector, radius: float) -> None:
    if any(obj.type == "LIGHT" for obj in bpy.data.objects):
        return
    # Fill + rim area lights shape the form; the shadow-casting key is the Sun
    # added by the Deadlock scene setup, so these are soft and shadowless to
    # avoid the noisy multi-shadow look the tutorial warns against.
    lights = [
        ("Fill_Light", "AREA", (-radius * 2.0, -radius * 1.2, radius * 1.1), 70.0 * radius, (0.76, 0.86, 1.0)),
        ("Rim_Light", "AREA", (0.0, radius * 2.0, radius * 1.8), 140.0 * radius, (0.88, 0.92, 1.0)),
    ]
    for name, ltype, offset, energy, color in lights:
        data = bpy.data.lights.new(name=name, type=ltype)
        data.energy = energy
        data.color = color
        data.use_shadow = False
        if ltype == "AREA":
            data.size = radius * 1.2
        obj = bpy.data.objects.new(name, data)
        bpy.context.scene.collection.objects.link(obj)
        obj.location = center + Vector(offset)
        obj.rotation_euler = (center - obj.location).to_track_quat("-Z", "Y").to_euler()


def add_cinematic_camera(scene: bpy.types.Scene, center: Vector, radius: float) -> None:
    if scene.camera is not None:
        return
    cam_data = bpy.data.cameras.new("Cinematic_Camera")
    cam_data.lens = 50.0
    cam_obj = bpy.data.objects.new("Cinematic_Camera", cam_data)
    scene.collection.objects.link(cam_obj)
    dist = radius * 3.0
    cam_obj.location = center + Vector((dist * 0.45, -dist, radius * 0.35))
    direction = (center + Vector((0.0, 0.0, radius * 0.1))) - cam_obj.location
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam_obj


def setup_world(scene: bpy.types.Scene) -> None:
    if scene.world is None:
        scene.world = bpy.data.worlds.new("Deadlock_World")
    if scene.world.node_tree:
        bg = scene.world.node_tree.nodes.get("Background")
        if bg:
            bg.inputs["Color"].default_value = (0.045, 0.052, 0.068, 1.0)
            bg.inputs["Strength"].default_value = 0.8


def pick_default_action(requested: str | None) -> bpy.types.Action | None:
    if requested and requested in bpy.data.actions:
        return bpy.data.actions[requested]
    preferred = ("ui_hero_select", "ui_hero_emote_01", "primary_stand_idle", "primary_idle", "idle")
    for hint in preferred:
        for action in bpy.data.actions:
            if action.name.endswith(hint) or hint in action.name.lower():
                return action
    return bpy.data.actions[0] if bpy.data.actions else None


def assign_action(armature: bpy.types.Object, action: bpy.types.Action, scene: bpy.types.Scene) -> None:
    armature.animation_data_create()
    armature.animation_data.action = action
    slots = getattr(action, "slots", None)
    if slots and len(slots) > 0 and getattr(armature.animation_data, "action_slot", None) is None:
        armature.animation_data.action_slot = slots[0]
    start = max(1, math.floor(action.frame_range[0]))
    end = max(start + 1, math.ceil(action.frame_range[1]))
    scene.frame_start = start
    scene.frame_end = end
    scene.frame_current = start


def main() -> int:
    args = parse_args()
    cfg = load_config()
    glb_path = Path(args.glb).resolve()
    out_path = assert_safe_output(Path(args.out), cfg)
    out_path.parent.mkdir(parents=True, exist_ok=True)

    if not args.append_only:
        bpy.ops.wm.read_factory_settings(use_empty=True)

    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(glb_path))
    imported = [obj for obj in bpy.data.objects if obj not in before]

    for action in bpy.data.actions:
        action.use_fake_user = True

    scene = bpy.context.scene
    fps = args.fps or int(cfg.get("default_fps", 30))
    engine = args.engine or str(cfg.get("default_render_engine", "BLENDER_EEVEE"))

    configure_render(scene, engine, fps)
    tune_materials()
    setup_world(scene)

    center, radius = compute_bounds(imported)
    add_three_point_lighting(center, radius)
    add_cinematic_camera(scene, center, radius)

    # Deadlock-style shader + lighting (default on). Applied after materials and
    # base lights exist so it can tune them in place.
    if not args.no_deadlock_look:
        n_mats = deadlock_shader.apply_deadlock_look(specular=not args.no_specular)
        deadlock_shader.setup_deadlock_scene(sun_strength=args.sun_strength)
        print(f"DEADLOCK_LOOK:{n_mats}")

    armatures = [obj for obj in imported if obj.type == "ARMATURE"]
    default_action = pick_default_action(args.anim)
    if armatures and default_action:
        assign_action(armatures[0], default_action, scene)
    else:
        scene.frame_start = 1
        scene.frame_end = 120

    bpy.ops.wm.save_as_mainfile(filepath=str(out_path))
    print(f"BLEND_OK:{out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
