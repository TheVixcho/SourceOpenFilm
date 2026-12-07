# Compiled Source 2 files: what the mod writers rely on

Status: F0 of [modding-roadmap.md](../modding-roadmap.md). Everything here was checked on the corpus
(`assets/_raw/modding_corpus/`, see `studio/src/modding/corpus_tests.rs`), which has the
nicelistdrifter mod files plus `drifter_backup.vmdl_c`, a base-game compile. Corpus checks: 13 files,
60 KV3 blocks. Sources: ValveResourceFormat (MIT) and the vendored Deadlock Bridge reader
(GPL-3.0-or-later).

## Resource container (`modding/resource.rs`)

- Header, 16 bytes: `u32 file_size`, `u16 header_version = 12`, `u16 resource_version` (1 for
  models, materials and textures), `u32 block_table_offset` (relative to byte 8, always 8),
  `u32 block_count`.
- Each block table entry is 12 bytes: `char[4] kind`, `u32 offset` (relative to the offset field
  itself), `u32 size`.
- Block data follows in table order. Each block starts on a **16-byte** boundary, except `RERL`,
  which starts on an **8-byte** one. The file ends right after the last block, and `file_size` is
  the full length.
- Round trip: every corpus file comes back **byte-identical**.

## KeyValues3 binary, version 5 (`modding/kv3.rs`)

All KV3 blocks in Deadlock files are v5 with format GUID `7c161274-e906-9846-aff2-e63eb59037e7`. They
are LZ4-compressed, except `ANIM`, which uses Zstd and is copied unchanged.

Header: 120 bytes, as 30 little-endian u32 words. `wN` is the word at byte `4·N`.

| Word | Meaning |
| :--- | :--- |
| w0 | magic `0x4B563305` |
| w1–w4 | format GUID |
| w5 | compression (0 none, 1 LZ4, 2 Zstd) |
| w6 | `u16` dictionary id (0) · `u16` LZ4 blob frame size (16384) |
| w7, w16, w8, w9 | buffer 1 lane counts: 1-byte, 2-byte, 4-byte and 8-byte |
| w10 | type-stream length in bytes |
| w11 | `u16` object count · `u16` array count (all array kinds) |
| w12 | buffer 1 size + buffer 2 size |
| w13 | compressed buffer 1 + compressed buffer 2 (**blob frames not included**) |
| w14, w15 | blob count, total uncompressed blob bytes |
| w17 | bytes of LZ4 blob frame sizes (u16 each, stored at the end of buffer 2) |
| w18–w21 | buffer 1 size and compressed size, buffer 2 size and compressed size |
| w22–w25 | buffer 2 lane counts (1/2/4/8 bytes) |
| w26 | nodes with their own type byte: root + object members + generic array items |
| w27 | object count |
| w28 | arrays the loader allocates: generic arrays, type 10 and type 24 typed arrays, and type 25 (aux) arrays **longer than 32 items** |
| w29 | items of those arrays; an empty generic array counts as 1 |

Words 26, 28 and 29 are undocumented elsewhere. The formulas above match all 60 corpus blocks. The
">32" cut-off falls somewhere between 28 and 34 items, because the corpus has no aux arrays with
29–33 items.

- Buffer 1 is laid out as: strings (NUL-terminated) and the aux 1-byte values, then the aux 2-byte
  lane, then the 4-byte lane (string count first, then aux values), then the aux 8-byte lane.
- Buffer 2 is laid out as: object member counts (u32 each), the 1/2/4/8-byte value lanes (each
  aligned from the buffer start), the type stream, blob lengths, trailer `0xFFEEDD00`, then the LZ4
  blob frame sizes.
- A type byte stores the kind in its low 6 bits. Bit `0x80` means a flag byte follows (1 =
  `resource:`) and bit `0x40` means a specifier byte follows.
- The compiler stores every non-empty array as a typed array: type 24 with a byte length, or type 25,
  whose items live in buffer 1's lanes. Constants are stored as types of their own (13/14 bool,
  15/16 int64 0/1, 17/18 double 0/1, 26/27 int32 0/1).
- Round trip: decompressed buffers and every header word except compressed sizes are identical. The
  re-encoded files read the same in Source2Viewer-CLI (`-a` dump). The rewritten
  `drifter.vmdl_c` exports a byte-identical glb.

## Model (`.vmdl_c`) as compiled for a hero

Blocks of nicelistdrifter's `drifter.vmdl_c` (22 blocks):

- **Per embedded mesh:** `MVTX` vertex buffer(s), `MIDX` index buffer(s), `MVTX` tools buffer(s)
  (per-vertex `color`, 8 bytes), and `MDAT` (a `CRenderMesh`).
- **Model-wide:** `ANIM`, `ASEQ`, `AGRP` (embedded animation), `PHYS`, `CTRL`, `RERL`, `RED2`,
  `DATA`.

### `CTRL`: links data to block indices
- `embedded_meshes[]` holds `m_Name`, `m_nMeshIndex`, `m_nDataBlock` (the MDAT), `m_vertexBuffers[]`,
  `m_indexBuffers[]` and `m_toolsBuffers[]`. Each buffer has `m_nBlockIndex`, `m_nElementCount`,
  `m_nElementSizeInBytes`, `m_inputLayoutFields[]` and `m_bMeshoptCompressed` (true in the corpus).
  `m_nMorphBlock`, `m_nVBIBBlock` and `m_nToolsVBBlock` are set to -1.
- It also holds `embedded_animation` (the anim, seqgroup and group data block indices) and
  `embedded_physics.phys_data_block`.
- Vertex layout of a hero mesh (28 bytes): `POSITION` R32G32B32_FLOAT (format 6), `NORMAL` packed
  normal+tangent (`m_bUseCompressedNormalTangent`), `TEXCOORD`, `BLENDINDICES` (4×u8) and
  `blendweight` (4×unorm8). Index buffers are 2-byte.

### `MDAT` (`CRenderMesh`)
- `m_sceneObjects[].m_drawCalls[]`: `m_material` (`resource:` vmat), `m_nStartIndex`,
  `m_nIndexCount`, `m_nBaseVertex`, `m_nVertexCount`, `m_nAppliedIndexOffset`, and the vertex and
  index buffer bindings. The scene object also has `m_vMinBounds` and `m_vMaxBounds`.
- `m_skeleton.m_bones[]`: name, parent name, `m_invBindPose` (3×4), and bone bbox and sphere. This
  is the mesh's own bone list; `DATA.m_remappingTable` maps it onto the model skeleton.
  `m_nBoneWeightCount = 4`.
- `m_hitboxsets` (the **hitboxes live here**), `m_attachments`, and `m_meshDeformParams`.

### `DATA` (model)
- `m_modelSkeleton`: names, parents, parent-space position and rotation, flags. It must stay
  identical to the base model so the animgraph and the `.vnmskel` keep working.
- `m_refMeshes` is empty: meshes are embedded through `CTRL`. The per-mesh arrays are
  `m_refMeshGroupMasks`, `m_refLODGroupMasks` (255 = all LODs), `m_remappingTableStarts`, and
  `m_meshGroups`.
- `m_remappingTable` maps mesh bone index → model bone index, with one slice per mesh.
- Also present: `m_animGraph2Refs`, `m_vecNmSkeletonRefs`, and `m_modelInfo.m_keyValueText`.

The nicelistdrifter author's model has 2 meshes, 1 LOD and no morphs. The base compile
(`drifter_backup`) has 3 LODs per mesh and a `DSTF` block.
