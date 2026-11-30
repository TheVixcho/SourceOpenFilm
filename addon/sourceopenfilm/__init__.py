bl_info = {
    "name": "SourceOpenFilm — Deadlock Cinematics",
    "author": "SourceOpenFilm",
    "version": (0, 1, 0),
    "blender": (5, 0, 0),
    "location": "View3D > Sidebar (N) > SourceOpenFilm",
    "description": "One-click Deadlock animation switcher & GLB animation importer for Blender",
    "category": "Animation",
}

import math
from pathlib import Path
import bpy
from bpy.props import IntProperty, StringProperty
from bpy_extras.io_utils import ImportHelper


def _find_target_armature(context):
    if context.active_object and context.active_object.type == "ARMATURE":
        return context.active_object
    for obj in bpy.data.objects:
        if obj.type == "ARMATURE":
            return obj
    return None


def _apply_action(scene, armature, action):
    armature.animation_data_create()
    armature.animation_data.action = action
    slots = getattr(action, "slots", None)
    if slots and len(slots) > 0 and getattr(armature.animation_data, "action_slot", None) is None:
        armature.animation_data.action_slot = slots[0]
    action.use_fake_user = True
    start = max(1, math.floor(action.frame_range[0]))
    end = max(start + 1, math.ceil(action.frame_range[1]))
    scene.frame_start = start
    scene.frame_end = end
    scene.frame_current = start


class SOF_OT_ApplyAndPlay(bpy.types.Operator):
    bl_idname = "sourceopenfilm.apply_and_play"
    bl_label = "Load & Play"
    bl_description = "Apply this Deadlock animation to the character rig and start playback"

    action_name: StringProperty()

    def execute(self, context):
        arm = _find_target_armature(context)
        if arm is None:
            self.report({"WARNING"}, "No Armature found in scene")
            return {"CANCELLED"}
        action = bpy.data.actions.get(self.action_name)
        if action is None:
            self.report({"WARNING"}, f"Action not found: {self.action_name}")
            return {"CANCELLED"}

        _apply_action(context.scene, arm, action)
        if not context.screen.is_animation_playing:
            bpy.ops.screen.animation_play()
        return {"FINISHED"}


class SOF_OT_ImportGLBAnimations(bpy.types.Operator, ImportHelper):
    bl_idname = "sourceopenfilm.import_glb_animations"
    bl_label = "Import GLB Animations"
    bl_description = "Import animations from a Deadlock .glb without duplicating meshes"
    filename_ext = ".glb"
    filter_glob: StringProperty(default="*.glb;*.gltf", options={"HIDDEN"})

    def execute(self, context):
        arm = _find_target_armature(context)
        if arm is None:
            self.report({"WARNING"}, "No Armature found in scene")
            return {"CANCELLED"}

        before_objs = set(bpy.data.objects)
        before_actions = set(bpy.data.actions)
        bpy.ops.import_scene.gltf(filepath=self.filepath)

        new_actions = [a for a in bpy.data.actions if a not in before_actions]
        for a in new_actions:
            a.use_fake_user = True
        for obj in [o for o in bpy.data.objects if o not in before_objs]:
            bpy.data.objects.remove(obj, do_unlink=True)
        bpy.ops.outliner.orphans_purge(do_local_ids=True, do_linked_ids=True, do_recursive=True)

        self.report({"INFO"}, f"Imported {len(new_actions)} animations")
        return {"FINISHED"}


class SOF_OT_PageNav(bpy.types.Operator):
    bl_idname = "sourceopenfilm.page_nav"
    bl_label = "Page"
    delta: IntProperty(default=1)

    def execute(self, context):
        props = context.scene.sof_props
        props.anim_page = max(0, props.anim_page + self.delta)
        return {"FINISHED"}


class SOF_Props(bpy.types.PropertyGroup):
    anim_filter: StringProperty(name="Filter", default="")
    anim_page: IntProperty(name="Page", default=0, min=0)


class SOF_PT_Panel(bpy.types.Panel):
    bl_label = "SourceOpenFilm"
    bl_idname = "SOF_PT_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "SourceOpenFilm"

    def draw(self, context):
        layout = self.layout
        scene = context.scene
        props = scene.sof_props
        arm = _find_target_armature(context)

        if arm is None:
            layout.label(text="No character Armature in scene", icon="ERROR")
            return

        layout.label(text=f"Rig: {arm.name}", icon="ARMATURE_DATA")
        active = arm.animation_data.action.name if (arm.animation_data and arm.animation_data.action) else "None"
        layout.label(text=f"Active: {active.split('/')[-1]}", icon="ACTION")

        layout.operator("sourceopenfilm.import_glb_animations", icon="IMPORT")
        layout.separator()
        layout.prop(props, "anim_filter", text="", icon="VIEWZOOM")

        q = props.anim_filter.lower().strip()
        matches = [a for a in sorted(bpy.data.actions, key=lambda x: x.name.lower()) if not q or q in a.name.lower()]
        page_size = 20
        max_page = max(0, (len(matches) - 1) // page_size)
        page = min(props.anim_page, max_page)
        start_idx = page * page_size
        slice_actions = matches[start_idx : start_idx + page_size]

        row = layout.row(align=True)
        row.label(text=f"{len(matches)} anims (p.{page + 1}/{max_page + 1})")
        op_prev = row.operator("sourceopenfilm.page_nav", text="<")
        op_prev.delta = -1
        op_next = row.operator("sourceopenfilm.page_nav", text=">")
        op_next.delta = 1

        col = layout.column(align=True)
        for act in slice_actions:
            short = act.name.split("/")[-1]
            is_cur = arm.animation_data and arm.animation_data.action == act
            op = col.operator(
                "sourceopenfilm.apply_and_play",
                text=short,
                icon="PLAY" if not is_cur else "PAUSE",
                depress=bool(is_cur),
            )
            op.action_name = act.name


CLASSES = (
    SOF_Props,
    SOF_OT_ApplyAndPlay,
    SOF_OT_ImportGLBAnimations,
    SOF_OT_PageNav,
    SOF_PT_Panel,
)


def register():
    for cls in CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.sof_props = bpy.props.PointerProperty(type=SOF_Props)


def unregister():
    if hasattr(bpy.types.Scene, "sof_props"):
        del bpy.types.Scene.sof_props
    for cls in reversed(CLASSES):
        bpy.utils.unregister_class(cls)


if __name__ == "__main__":
    register()
