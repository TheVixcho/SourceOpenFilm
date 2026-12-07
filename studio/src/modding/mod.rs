//! Game-compatible Deadlock mods built from the studio's edits.

// Compiled-format library (Source 2 container, KV3, RERL, vertex packing,
// Blender export reader): parts of each API are only used by tests and tools,
// hence the dead-code allows.
#[allow(dead_code)]
pub(crate) mod kv3;
#[allow(dead_code)]
pub(crate) mod resource;
#[allow(dead_code)]
pub(crate) mod vertex;
pub(crate) mod vmdl_writer;
#[allow(dead_code)]
pub(crate) mod rerl;
#[allow(dead_code)]
pub(crate) mod blend_mesh;
pub(crate) mod blend_skin;
pub(crate) mod hero_mesh;
#[allow(dead_code)]
pub(crate) mod mesh_edit;
pub(crate) mod mesh_regions;
pub(crate) mod vtex;
pub(crate) mod mod_export;

#[cfg(test)]
mod corpus_tests;
