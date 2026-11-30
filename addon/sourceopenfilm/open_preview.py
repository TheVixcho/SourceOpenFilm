"""Helper run on Blender GUI startup to expose SourceOpenFilm sidebar & start animation preview."""

import sys
from pathlib import Path

import bpy

ADDON_DIR = Path(__file__).resolve().parent
if str(ADDON_DIR) not in sys.path:
    sys.path.insert(0, str(ADDON_DIR))

import __init__ as sof_addon  # noqa: E402

try:
    sof_addon.register()
except ValueError:
    pass


def _setup_viewport():
    for window in bpy.context.window_manager.windows:
        for area in window.screen.areas:
            if area.type == "VIEW_3D":
                for space in area.spaces:
                    if space.type == "VIEW_3D":
                        space.shading.type = "MATERIAL"
                        space.show_region_ui = True
    if "--autoplay" in sys.argv:
        try:
            bpy.ops.screen.animation_play()
        except Exception:
            pass
    return None


bpy.app.timers.register(_setup_viewport, first_interval=0.25)
