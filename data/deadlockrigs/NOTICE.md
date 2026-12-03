# deadlockrigs data

`faces/*.json` (per-hero face rules) and `heroes.json` come from
[deadlockrigs](https://github.com/Sirsyorrz/deadlockrigs) by Sirsyorrz,
commit `0be73c6cf076159eab766adf2ab0e24da3ec4b2e`, licensed under the GNU General Public License v3.0 or later
(the same licence as SourceOpenFilm, see `/LICENSE`). They are used unchanged.

SourceOpenFilm evaluates these rules natively (`studio/src/viewport3d/face_keys.rs`)
to build ARKit shape keys from each hero's own head mesh.
