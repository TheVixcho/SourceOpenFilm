# deadlockrigs data

`faces/*.json` (per-hero face rules) and `heroes.json` come from
[deadlockrigs](https://github.com/Sirsyorrz/deadlockrigs) by Sirsyorrz,
release 1.8.1, commit `c9905a12f451de9ade2a325178f357ad83409c7d`, licensed under the GNU General Public License v3.0 or later
(the same licence as SourceOpenFilm, see `/LICENSE`). They are used unchanged.

SourceOpenFilm evaluates these rules natively (`studio/src/viewport3d/face_keys.rs`)
to build ARKit shape keys from each hero's own head mesh.

`studio/src/viewport3d/face_keys/open_mouth.rs` is a Rust port of the code that
opens a sealed mouth and builds its bag (`open_mouth` in `tools/keys.py`, with
the mesh helpers of `tools/facegeo.py`, same commit).
