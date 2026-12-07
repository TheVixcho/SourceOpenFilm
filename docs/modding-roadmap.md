# Modding roadmap: model edits and full hero mods

Status (2026-12-07): F0 and F1 done (see [formats/source2-compiled.md](formats/source2-compiled.md)).
F3b works end to end from a .blend (Characters library → *Skin from Blender…*,
`modding::blend_skin`): first mod built is Holliday Noir (astro), in-game check pending.
Vertex/index buffers are written uncompressed (`m_bMeshoptCompressed = false`); meshopt encoding
is only needed if the game rejects that. F2 (new materials) and F3a are next.

Goal: build mods like the community "nicelistdrifter" skin from inside SourceOpenFilm, on Linux,
without Valve tools. That means a new mesh on the hero's skeleton, plus new materials, textures and UI
portraits, packed into an addon VPK.

## 1. What a full model mod contains (from `nicelistdrifter.vpk`)

| File | Count | What it is |
| :--- | ---: | :--- |
| `models/heroes_wip/drifter/drifter.vmdl_c` | 1 | Recompiled model. It has a new mesh, 1 LOD, no morphs, and meshopt-compressed buffers. It keeps the base skeleton (`drifter.vnmskel`), both animgraphs, the anim sounds, ANIM/ASEQ/AGRP, and PHYS. |
| `models/heroes_wip/drifter/drifter_backup.vmdl_c` | 1 | The author's copy of the original model. The game ignores it. |
| `models/heroes_wip/drifter/materials/*.vmat_c` | 11 | New materials that point at the new textures. |
| `models/heroes_wip/drifter/materials/*.vtex_c` | ~100 | New textures with new names and sizes. |
| `panorama/images/heroes/drifter_*_psd.vtex_c` | 7 | Hero cards, minimap icon and background art for the UI. |

According to RED2, the author made `holidaydrifter3.fbx` (plus `hatdmx.dmx` and `hatproxy.dmx`) and
compiled it with Valve's **ModelDoc** compiler, a Windows tool. We cannot use that tool
(PARAMETROS_A_RESPETAR_SIEMPRE.md forbids Valve binaries, Wine and Proton). Every compiled file has to
come from our own writers instead.

## 2. What exists today

- `extract_vpk.py extract-skin` and `app/skin_import.rs`: import any mod (including this one) as a skin
  for viewing.
- `modding/vtex.rs` and `modding/mod_export.rs`: **texture-only** mods. A game `.vtex_c` is used as
  the template, its pixels are swapped at the **same size and format**, and the result is packed with
  `--vpk_create` into `renders/mods/<name>/`.
- Not possible yet: new texture sizes or names, new materials, and any geometry change.

## 3. Strategy: template transplant, not a compiler

We never compile from source. We take a compiled game file as the template and change only the blocks
we understand. Everything else is copied byte for byte. `vtex.rs` already works this way. Because the
skeleton, animations, animgraph references, physics and hitboxes all come from the base model,
animations keep working and gameplay is unchanged.

Validation at every step:
1. **Round-trip golden tests**: write the file, decode it again with Source2Viewer-CLI (`-a`,
   `--gltf_export_format glb`), and compare the result with what we wrote.
2. **Corpus tests**: real game and mod files from `assets/_mods/` and the base clone. These tests are
   skipped when the files are missing, like `mod_export::real_tests`.
3. **In-game check**: done by the user by hand. The studio never starts the game or writes to its
   folder.

## 4. Phases

### F0: Reference corpus and format notes (small) — done
- Use `--kv_flatten` to diff the mod's `drifter.vmdl_c` block by block against the base one. Write
  down the minimum valid model: which blocks are required, the KV3 version and compression, the vertex
  formats (28 = packed normal/tangent, 30/42/6/37) and the meshopt versions.
- Output: `docs/formats/vmdl_c.md`, `docs/formats/vmat_c.md`, plus fixture paths for the tests.

### F1: Resource container and KV3 binary writer — done
- `studio/src/modding/resource.rs` and `studio/src/modding/kv3.rs`. Containers come back
  byte-identical, and KV3 decompressed buffers are identical (only the LZ4 output differs). Checked
  on 13 files and 60 blocks by `corpus_tests.rs`, and with Source2Viewer-CLI.
- Crate or module `sof_resource`. Read and write the resource header, the block table and RERL, plus
  KV3 binary in the version the template uses. This is phase 2 of the native-engine roadmap, so the
  work is shared.
- Done when: every `.vmat_c`, `.vmdl_c` and `.vtex_c` in the mod round-trips **byte-identical**
  (read → write → compare).

### F2: Materials and textures at any size
- `vtex` writer from scratch: new size, mips and format (BC7/BC1/BC3), header written by us.
- `vmat` writer by template: clone a hero `.vmat_c`, then set new texture references, the NPR
  parameters (`TextureNprTramsissiveColor1`, contrast/saturation, rim mask, outline tint) and RERL.
- Unlocks: recolours and retextures with new names and resolutions, and new materials per part.
- Done when: a re-coloured Drifter that uses brand-new texture files exports, decodes in
  Source2Viewer and renders in our viewport.

### F3a: Rigid accessories (first geometry milestone)
- Add a mesh skinned 100% to one bone, such as a hat on `head` (the mod's `hatdmx` is this kind of
  part). Only one new MVTX/MIDX/MDAT group is appended. The base meshes stay as they are.
- Vertex encoding follows the template layout: position f32×3, packed normal/tangent, texcoord f16×2,
  blend indices u8×4, blend weights unorm8×4. Buffers are encoded with meshopt (`meshopt` crate, MIT).

### F3b: Full mesh replacement — first version done (from .blend)
- Done: `scripts/blender/export_mod_mesh.py` exports the chosen objects (rest pose, split per corner,
  top-4 weights); `modding::vmdl_writer` replaces every template mesh with LOD 0 only (LOD mask 255)
  and keeps skeleton, ANIM, PHYS and the rest; edited textures are written over the game's vtex.
- Input is a glb whose skeleton matches the hero, from Blender or from the studio. It is checked
  first: bone names must exist in the template skeleton, at most 4 weights per vertex, and the
  triangle and vertex limits are enforced.
- The writer builds the per-mesh bone remap table, the draw calls, the bounds and the LOD masks, then
  writes the model DATA and RERL. ANIM, ASEQ, AGRP, PHYS and CTRL are copied from the base model.
- Ships with 1 LOD and no morphs, like the reference mod. Base face morphs are kept only when the
  topology of the head is unchanged.

### F3c / F5 (part): Composition → Model editor — first version done
- `modding::mesh_edit::EditMesh` edits a hero or skin glb (`hero_mesh::export_from_glb`): sculpt
  brushes (grab, inflate, smooth, flatten) with left/right mirroring; vertex selection with move,
  rotate and scale plus a soft falloff; removing parts or selected faces; undo and redo.
- **No new geometry or materials.** The game only accepts its own models, edited. Adding parts from
  other heroes or glTF files (and the cloned "new materials" they needed) was tried and removed on
  2026-12-07; a material that is not on the hero's model is drawn with the primary one.
- Body sections (`modding::mesh_regions`): every vertex goes to the section whose bones carry most
  of its weight (head, torso, hips, upper arm / forearm / hand, thigh / shin / foot per side, gear).
  Same bone-name idea as the Animator's body-part grid. The panel cards select, hide or isolate a
  section; "colour by section" tints the view.
- Blender-style editing (`app/model_modal.rs`, `mesh_edit/ops.rs`): G / R / S with X / Y / Z axis
  lock and typed values, Esc cancels; B box select (visible side only, or through with X-ray);
  A / Alt+A / Ctrl+I / Ctrl± / L / Ctrl+L / H / Shift+H / Alt+H / X; 1 / 3 / 7 views; wireframe and
  X-ray overlays; Smooth out (Taubin, keeps volume) with Tighten, Flatten, Symmetrize.
- "Take the clothing off": heroes have no body under their clothes, so it removes the gear
  section, selects the loose clothing shells (pieces under 1/4 of the biggest clothed piece:
  pockets, pouches, straps), smooths the clothed sections and fills them with one colour. On Haze:
  35k gear + 29k loose triangles removed, 9k vertices smoothed in 70 ms
  (`cargo test region_stats_real -- --ignored`).
- Output: "Build" writes the VPK (`blend_skin::build_mod_from_export`; a skin's own VPK is the base)
  and imports it as a skin, so it shows in the hero's wardrobe. "Export .blend"
  (`scripts/blender/import_mod_mesh.py`) writes the armature with the edited meshes in game axes,
  and it goes back in through "Skin from Blender…".
- Projects are saved in `assets/heroes/<hero>/custom/models/<name>/` (`mesh.json` + `mesh.bin` +
  `edit.json`).
- Composition's main section is now Model, with "Mesh & pieces" (this editor) and "Textures & 3D
  paint" (the older texture tools) inside it.
- Pieces: each object is split into connected pieces (`EditMesh::pieces`), which can be removed or
  hidden per triangle. Weapons are their own objects. Clothing that is modelled as one surface with
  the body (Haze's trousers and jacket) is selected by region with the Select tool.
- Paint inside the editor (`app/model_paint.rs`): a 3D brush (capsule per frame, crosses UV seams) and
  "Print", which tiles an image over the selected faces from the camera. Textures are saved in the
  open project's `textures/`, otherwise as Composition variants (`<model dir>/custom/`).
- Test model: Haze with printed trousers (`cargo test haze_print_model -- --ignored`), imported as
  the `haze_print` skin.
- Dev: `SOF_START_PAGE=model SOF_START_MODEL=<glb>`.
- Known limits: the vertex colour stream is dropped (Drifter's fluff); UVs are half precision on
  heroes whose layout uses them.

### F4: Blender bridge (required, see the Blender-interop rule)
- Export an "editable hero" from the studio: glb in rest pose with the game's bone names, plus a
  sidecar listing the material slots.
- The `addon/sourceopenfilm` Blender add-on gets *Validate* and *Send to SourceOpenFilm mod*, which
  writes to `exports/mods/<mod>/source/`. Blender stays optional, and the studio can do every step
  without it.

### F5: Mod Workshop page in the studio
- The mod project lives in `.sofmod.json`: the hero; the base (the game model or an imported skin
  such as nicelistdrifter, so you can start from an existing mod); the parts (replace, hide, or attach
  to a bone); the materials (NPR sliders with a live preview); the textures (Composition / 3D Paint);
  and the UI portraits (rendered with the Editor camera at the `_card`, `_mm`, `_sm` and `_vertical`
  sizes).
- Conflict check: warns when another imported mod overrides the same paths.

### F6: Packaging
- The output is only the VPK: `renders/mods/<name>/pakNN_dir.vpk`, plus a small `manifest.json`
  (credits, base game build) next to it. The user's mod loader installs it into the game, so the
  studio never writes to `game/citadel/addons/`.

## 5. Order and milestones

F0 → F1 → F2 (first shippable result: retexture mods with new materials) → F3a (accessories)
→ F3b (full model) → F4 and F5 in parallel → F6.

## 6. Risks

- **Engine acceptance**: the game may reject a KV3 version, compression or meshopt version that its
  own compiler would not write. Mitigation: copy the template's versions exactly, and test with
  F3a's single-mesh change before attempting F3b.
- **Game updates**: a hero patch can change the skeleton or animgraph and break the mod. Mitigation:
  store the base build and file CRCs in `manifest.json`, and offer *Rebuild against current game*.
- **Faces**: replacing the head can lose facial morphs. Keep the base head mesh, or flag the loss
  in the UI.
- **Third-party assets**: imported mods (nicelistdrifter included) may be used as local references
  and starting points. Their files are only redistributed with the author's permission, and the
  manifest carries the credits.
- **Fair play**: hitboxes, physics and collision always come from the base model. They are never
  editable.
