# deadlock_bridge (vendored, core only)

Divined's **Deadlock Bridge** 0.1.0 (GPL-3.0-or-later), as vendored into
[Deadlock Rigs](https://github.com/Sirsyorrz/deadlockrigs) (`tools/deadlock_bridge`). Only `core/` (VPK and
resource readers, the particle simulator and its bake) is kept; `light_at.py` holds the Blender-free part of
`blender/lights.py` (`light_at` and helpers). The Blender side is left out.

Used by `scripts/extract/map_particles.py` to bake a map's particle effects for the studio. Reads the VPKs
read-only; writes nothing.
