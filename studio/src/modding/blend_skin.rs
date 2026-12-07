//! Hero skin mod from a .blend: the .blend's skinned meshes become the hero's
//! model, written over the game's own compiled model (`vmdl_writer`), plus any
//! texture whose pixels differ from the game's (`vtex`), packed into a VPK.
//!
//! Works with .blend files made from the game's own model (Source2Viewer's
//! Blender import keeps the game's bone, material and texture names), which is
//! how hero skins are usually made:
//! - the hero is found from the material names (`astro_v2.001` → `astro`);
//! - each object goes to the game mesh whose draw calls use its material
//!   (body, gun...), and each material slot to that game material;
//! - a texture is overridden when the .blend image named after it differs from
//!   the game's pixels; the game materials then pick it up unchanged.
//!
//! The .blend is copied into the work folder and opened with its scripts
//! disabled. Everything is written inside the project; the VPK goes to
//! `renders/mods/<slug>/pak01_dir.vpk` for the user's mod loader.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::blend_mesh::{BlendExport, BlendObject};
use super::mod_export::{merged_pixels, mod_slug, run_cli, safe_dir};
use super::resource::Resource;
use super::rerl;
use super::vertex::{quantize_weights, Vertex};
use super::vmdl_writer::{NewDrawCall, NewMesh, Template};
use super::vtex::Vtex;

/// Blender metres → game units (inches).
const UNITS_PER_METRE: f32 = 1.0 / 0.0254;
/// Mean RGB difference (0–255) above which a texture counts as edited; block
/// compression alone stays near 1.
const EDIT_THRESHOLD: f64 = 3.0;

pub struct BlendSkinJob {
    pub root: PathBuf,
    pub cli: PathBuf,
    pub blender: PathBuf,
    pub blend: PathBuf,
    pub name: String,
    /// Objects to include; empty = every mesh deformed by an armature.
    pub objects: Vec<String>,
    /// Game model to replace (`models/.../x.vmdl_c`); None = detect.
    pub hero_model: Option<String>,
}

#[derive(Debug)]
pub struct BlendSkinResult {
    pub vpk: PathBuf,
    pub slug: String,
    pub hero_model: String,
    pub textures: Vec<String>,
    pub notes: Vec<String>,
}

fn base_vpk(root: &Path) -> Result<PathBuf, String> {
    let p = root.join("vpk_mirror/game/citadel/pak01_dir.vpk");
    p.is_file().then_some(p).ok_or_else(|| "Clone the Deadlock VPK first (Viewer → VPK Sources).".into())
}

/// `astro_v2.001` → `astro_v2`.
fn strip_blender_suffix(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, n)) if n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => name,
    }
}

fn file_stem(path: &str) -> &str {
    let f = path.rsplit('/').next().unwrap_or(path);
    f.split('.').next().unwrap_or(f)
}

/// `astro_barrelv2_color_png_84c6ba3a` → `astro_barrelv2_color_png`. Compiled
/// texture names end in a hash that changes whenever the game rebuilds them,
/// so a .blend made from an older build names the same texture differently.
fn strip_texture_hash(stem: &str) -> &str {
    match stem.rsplit_once('_') {
        Some((base, h)) if (6..=8).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()) => base,
        _ => stem,
    }
}

/// Smallest edge a .blend image needs to be taken as a texture edit; Source2Viewer
/// writes tiny placeholders for textures it could not decode.
const MIN_IMAGE_EDGE: u32 = 64;

/// Copies game files out of the base VPK into `dest` (internal paths kept).
fn extract(cli: &Path, vpk: &Path, game: &Path, paths: &[String], dest: &Path) -> Result<(), String> {
    let filter = paths.join(",");
    run_cli(cli, Some(game), &["-i".as_ref(), vpk.as_os_str(), "-f".as_ref(), filter.as_ref(), "-o".as_ref(), dest.as_os_str(), "-q".as_ref()])?;
    for p in paths {
        if !dest.join(p).is_file() {
            return Err(format!("{p} is not in the game files"));
        }
    }
    Ok(())
}

/// Like [`extract`], from a skin's VPK first and the game for what the skin
/// does not carry (a skin only ships the files it changes).
fn extract_layered(cli: &Path, vpk: &Path, base: &Path, game: &Path, paths: &[String], dest: &Path) -> Result<(), String> {
    if vpk == base {
        return extract(cli, base, game, paths, dest);
    }
    let _ = extract(cli, vpk, game, paths, dest);
    let missing: Vec<String> = paths.iter().filter(|p| !dest.join(p).is_file()).cloned().collect();
    if missing.is_empty() {
        return Ok(());
    }
    extract(cli, base, game, &missing, dest)
}

/// The hero model whose name prefixes the most material names.
fn detect_hero(cli: &Path, vpk: &Path, game: &Path, export: &BlendExport) -> Result<String, String> {
    let list = run_cli(cli, Some(game), &["-i".as_ref(), vpk.as_os_str(), "-l".as_ref(), "-e".as_ref(), "vmdl_c".as_ref(), "-f".as_ref(), "models/heroes".as_ref()])?;
    let mut best: Option<(usize, usize, String)> = None;
    for line in list.lines() {
        let path = line.split(" CRC:").next().unwrap_or("").trim();
        let mut parts = path.rsplit('/');
        let (Some(file), Some(dir)) = (parts.next(), parts.next()) else { continue };
        let stem = file.trim_end_matches(".vmdl_c");
        if stem != dir {
            continue;
        }
        let hits = export
            .objects
            .iter()
            .flat_map(|o| o.materials.iter())
            .filter(|m| strip_blender_suffix(m).starts_with(stem))
            .count();
        if hits > 0 && best.as_ref().is_none_or(|(h, l, _)| (hits, stem.len()) > (*h, *l)) {
            best = Some((hits, stem.len(), path.to_string()));
        }
    }
    best.map(|b| b.2).ok_or_else(|| "Could not tell which hero this .blend is (no material named after a hero model).".into())
}

fn run_blender(job: &BlendSkinJob, blend: &Path, out: &Path, objects: &[String]) -> Result<(), String> {
    let script = job.root.join("scripts/blender/export_mod_mesh.py");
    let mut cmd = Command::new(&job.blender);
    cmd.arg("--background").arg("--disable-autoexec").arg("--factory-startup").arg(blend);
    cmd.arg("--python").arg(&script).arg("--").arg("--out").arg(out).arg("--images");
    if !objects.is_empty() {
        cmd.arg("--objects").arg(objects.join(","));
    }
    let o = cmd.output().map_err(|e| format!("Blender: {e}"))?;
    let stdout = String::from_utf8_lossy(&o.stdout);
    if !o.status.success() || !stdout.contains("EXPORT_OK:mesh") {
        let err = String::from_utf8_lossy(&o.stderr);
        let last = err.lines().chain(stdout.lines()).filter(|l| !l.trim().is_empty()).last().unwrap_or("").to_string();
        return Err(format!("Blender export failed: {last}"));
    }
    Ok(())
}

/// Converts one object's triangles of one material slot into a draw call's
/// vertices (only the vertices those triangles use).
fn draw_call_part(
    obj: &BlendObject,
    slots: &[u16],
    bone_names: &[String],
    lookup: &HashMap<String, u8>,
    missing: &mut BTreeMap<String, usize>,
) -> (Vec<Vertex>, Vec<u32>) {
    let mut remap = HashMap::new();
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for (t, tri) in obj.triangles.iter().enumerate() {
        if !slots.contains(&obj.tri_material[t]) {
            continue;
        }
        for &vi in tri {
            let ni = *remap.entry(vi).or_insert_with(|| {
                let i = vi as usize;
                let mut bones = [0u8; 4];
                let mut w = [0f32; 4];
                for k in 0..4 {
                    if obj.weights[i][k] <= 0.0 {
                        continue;
                    }
                    let name = bone_names.get(obj.bones[i][k] as usize).map(String::as_str).unwrap_or("");
                    match lookup.get(name) {
                        Some(&b) => {
                            // Merge weights that land on the same mesh bone.
                            if let Some(j) = (0..k).find(|&j| w[j] > 0.0 && bones[j] == b) {
                                w[j] += obj.weights[i][k];
                            } else {
                                bones[k] = b;
                                w[k] = obj.weights[i][k];
                            }
                        }
                        None => *missing.entry(name.to_string()).or_default() += 1,
                    }
                }
                let p = obj.positions[i];
                let uv = obj.uvs[i];
                verts.push(Vertex {
                    pos: [p[0] * UNITS_PER_METRE, p[1] * UNITS_PER_METRE, p[2] * UNITS_PER_METRE],
                    normal: obj.normals[i],
                    // Flipping V mirrors tangent space: the bitangent sign
                    // inverts (checked against the game's own gun mesh).
                    tangent: { let t = obj.tangents[i]; [t[0], t[1], t[2], -t[3]] },
                    // Blender's UV origin is bottom-left, the game's top-left.
                    uv: [uv[0], 1.0 - uv[1]],
                    bones,
                    weights: quantize_weights(w),
                });
                (verts.len() - 1) as u32
            });
            indices.push(ni);
        }
    }
    (verts, indices)
}

fn mean_rgb_diff(a: &[u8], b: &[u8]) -> f64 {
    let mut sum = 0u64;
    let mut n = 0u64;
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            sum += (p[c] as i32 - q[c] as i32).unsigned_abs() as u64;
        }
        n += 3;
    }
    if n == 0 {
        0.0
    } else {
        sum as f64 / n as f64
    }
}

pub fn build_skin_mod(job: &BlendSkinJob, progress: &dyn Fn(f32, &str)) -> Result<BlendSkinResult, String> {
    let slug = mod_slug(&job.name);
    let work = job.root.join("assets").join("_raw").join(format!("_blendmod_{slug}"));
    safe_dir(&job.root, &work)?;
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(work.join("in")).map_err(|e| e.to_string())?;

    // 1. Export the meshes from a private copy of the .blend.
    progress(0.05, "Reading the .blend…");
    let blend_copy = work.join("in").join(job.blend.file_name().ok_or("bad .blend path")?);
    std::fs::copy(&job.blend, &blend_copy).map_err(|e| format!("{}: {e}", job.blend.display()))?;
    run_blender(job, &blend_copy, &work.join("export"), &job.objects)?;
    let export = BlendExport::load(&work.join("export"))?;
    let target = ModTarget { root: job.root.clone(), cli: job.cli.clone(), name: job.name.clone(), hero_model: job.hero_model.clone(), base_mod: None };
    build_mod_from_export(&target, export, &|p, m| progress(0.2 + 0.8 * p, m))
}

/// Where a mod built from edited geometry goes, and what it starts from.
pub struct ModTarget {
    pub root: PathBuf,
    pub cli: PathBuf,
    pub name: String,
    /// Game model to replace (`models/.../x.vmdl_c`); None = detect from the material names.
    pub hero_model: Option<String>,
    /// A skin's mod VPK to build on: its files are carried over and its model is the template.
    pub base_mod: Option<PathBuf>,
}

/// Steps shared by every geometry source (.blend, Composition's model editor):
/// fills missing weights, transplants the meshes into the game model, writes
/// the edited textures and packs `renders/mods/<slug>/pak01_dir.vpk`.
pub fn build_mod_from_export(t: &ModTarget, mut export: BlendExport, progress: &dyn Fn(f32, &str)) -> Result<BlendSkinResult, String> {
    let slug = mod_slug(&t.name);
    let base = base_vpk(&t.root)?;
    let game = base.parent().unwrap().to_path_buf();
    let vpk = t.base_mod.clone().unwrap_or_else(|| base.clone());
    let work = t.root.join("assets").join("_raw").join(format!("_modbuild_{slug}"));
    let stage = work.join("stage");
    let out_dir = t.root.join("renders").join("mods").join(&slug);
    for d in [&work, &out_dir] {
        safe_dir(&t.root, d)?;
    }
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    }
    for d in [&stage, &out_dir] {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut notes = Vec::new();
    for o in &mut export.objects {
        let n = o.fill_missing_weights();
        if n > 0 {
            notes.push(format!("{}: {n} vertices without bone weights took their nearest neighbour's", o.name));
        }
    }
    if let Some(m) = &t.base_mod {
        progress(0.1, "Copying the skin's files…");
        run_cli(&t.cli, Some(&game), &["-i".as_ref(), m.as_os_str(), "-o".as_ref(), stage.as_os_str(), "-q".as_ref()])?;
    }

    // 2. The game model it replaces, and its materials.
    progress(0.25, "Loading the game model…");
    let hero_model = match &t.hero_model {
        Some(m) => m.clone(),
        None => detect_hero(&t.cli, &vpk, &game, &export)?,
    };
    let game_dir = work.join("game");
    extract_layered(&t.cli, &vpk, &base, &game, &[hero_model.clone()], &game_dir)?;
    let template = Template::parse(&std::fs::read(game_dir.join(&hero_model)).map_err(|e| e.to_string())?)?;

    // 3. Objects → template meshes, material slots → game materials.
    let lod0: Vec<usize> = (0..template.meshes.len()).filter(|&i| template.meshes[i].lod_mask & 1 != 0).collect();
    // An object named after a template mesh ("drifter.hat" → "hat") goes to that mesh.
    let named_mesh = |obj_name: &str| -> Option<usize> {
        let n = obj_name.rsplit('.').next().unwrap_or(obj_name);
        lod0.iter().copied().find(|&mi| template.meshes[mi].name.eq_ignore_ascii_case(n))
    };
    let find_material = |blender_mat: &str, only: Option<usize>| -> Option<(usize, String)> {
        let stem = strip_blender_suffix(blender_mat);
        lod0.iter().filter(|&&mi| only.is_none_or(|o| o == mi)).find_map(|&mi| {
            template.meshes[mi].materials.iter().find(|p| file_stem(p) == stem).map(|p| (mi, p.clone()))
        })
    };
    // mesh index → material path → (object index, slots)
    let mut plan: BTreeMap<usize, Vec<(String, usize, Vec<u16>)>> = BTreeMap::new();
    for (oi, obj) in export.objects.iter().enumerate() {
        let only = named_mesh(&obj.name);
        let mapped: Vec<Option<(usize, String)>> =
            obj.materials.iter().map(|m| find_material(m, only).or_else(|| find_material(m, None))).collect();
        let primary = mapped.iter().flatten().next().cloned().or_else(|| {
            let mi = *lod0.first()?;
            let mat = template.meshes[mi].materials.last()?.clone();
            Some((mi, mat))
        });
        let Some((mesh, primary_mat)) = primary else {
            return Err(format!("{}: none of its materials {:?} exist on {hero_model}", obj.name, obj.materials));
        };
        if mapped.iter().all(|m| m.is_none()) {
            notes.push(format!("{}: materials {:?} are not on the game model; drawn with {primary_mat}", obj.name, obj.materials));
        }
        let slots_used: Vec<u16> = {
            let mut s: Vec<u16> = obj.tri_material.clone();
            s.sort_unstable();
            s.dedup();
            s
        };
        let entry = plan.entry(mesh).or_default();
        for slot in slots_used {
            let mat = match mapped.get(slot as usize).cloned().flatten() {
                Some((m, p)) if m == mesh => p,
                _ => primary_mat.clone(),
            };
            match entry.iter_mut().find(|(p, o, _)| *p == mat && *o == oi) {
                Some((_, _, s)) => s.push(slot),
                None => entry.push((mat, oi, vec![slot])),
            }
        }
    }

    // 4. Build the meshes.
    progress(0.4, "Writing the model…");
    let mut missing_bones = BTreeMap::new();
    let mut new_meshes = Vec::new();
    for (&mesh, parts) in &plan {
        let lookup = template.bone_lookup(mesh);
        // One draw call per material, in the template's material order.
        let mut by_mat: Vec<(String, Vec<&(String, usize, Vec<u16>)>)> = Vec::new();
        for p in parts {
            match by_mat.iter_mut().find(|(m, _)| *m == p.0) {
                Some((_, v)) => v.push(p),
                None => by_mat.push((p.0.clone(), vec![p])),
            }
        }
        let order = &template.meshes[mesh].materials;
        by_mat.sort_by_key(|(m, _)| order.iter().position(|o| o == m).unwrap_or(usize::MAX));
        let mut draw_calls = Vec::new();
        for (mat, group) in by_mat {
            let mut vertices = Vec::new();
            let mut indices = Vec::new();
            for (_, oi, slots) in group {
                let (v, i) = draw_call_part(&export.objects[*oi], slots, &export.bones, &lookup, &mut missing_bones);
                let base = vertices.len() as u32;
                vertices.extend(v);
                indices.extend(i.into_iter().map(|x| x + base));
            }
            if !indices.is_empty() {
                draw_calls.push(NewDrawCall { material: mat, vertices, indices });
            }
        }
        new_meshes.push(NewMesh { template_mesh: mesh, draw_calls });
    }
    if !missing_bones.is_empty() {
        notes.push(format!("weights on bones the game mesh does not have were dropped: {:?}", missing_bones.keys().collect::<Vec<_>>()));
    }
    let model = template.build(&new_meshes)?;
    let model_out = stage.join(&hero_model);
    std::fs::create_dir_all(model_out.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&model_out, model.to_bytes()).map_err(|e| e.to_string())?;

    // 5. Textures the .blend changed.
    progress(0.55, "Comparing textures…");
    let used_mats: Vec<String> = {
        let mut v: Vec<String> = plan.values().flatten().map(|p| p.0.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    let vmat_files: Vec<String> = used_mats.iter().map(|m| format!("{m}_c")).collect();
    extract_layered(&t.cli, &vpk, &base, &game, &vmat_files, &game_dir)?;
    // texture stem → internal path, for the textures of the materials in use
    let mut game_textures: HashMap<String, String> = HashMap::new();
    for f in &vmat_files {
        let res = Resource::parse(&std::fs::read(game_dir.join(f)).map_err(|e| e.to_string())?)?;
        if let Some(b) = res.block("RERL") {
            for (_, path) in rerl::parse(&b.data)? {
                if path.ends_with(".vtex") {
                    game_textures.insert(file_stem(&path).to_ascii_lowercase(), format!("{path}_c"));
                }
            }
        }
    }
    let used_blender_mats: Vec<&String> = plan
        .values()
        .flatten()
        .flat_map(|(_, oi, slots)| slots.iter().filter_map(|&s| export.objects[*oi].materials.get(s as usize)))
        .collect();
    // Same names without the compile hash, when that is unambiguous.
    let mut by_base: HashMap<String, Option<String>> = HashMap::new();
    for (stem, tex) in &game_textures {
        by_base
            .entry(strip_texture_hash(stem).to_string())
            .and_modify(|t| *t = None)
            .or_insert_with(|| Some(tex.clone()));
    }
    let mut candidates: BTreeMap<String, PathBuf> = BTreeMap::new();
    for m in used_blender_mats {
        for img in export.images.get(m).into_iter().flatten() {
            let stem = strip_blender_suffix(&img.name).to_ascii_lowercase();
            let tex = game_textures
                .get(&stem)
                .cloned()
                .or_else(|| by_base.get(strip_texture_hash(&stem)).cloned().flatten());
            let Some(tex) = tex else { continue };
            let png = export.dir.join(&img.file);
            match image::image_dimensions(&png) {
                Ok((w, h)) if w.min(h) >= MIN_IMAGE_EDGE => {
                    candidates.entry(tex).or_insert(png);
                }
                Ok((w, h)) => notes.push(format!("{}: {w}×{h} placeholder in the .blend, kept the game texture", img.name)),
                Err(e) => notes.push(format!("{}: {e}", img.name)),
            }
        }
    }
    let mut textures = Vec::new();
    if !candidates.is_empty() {
        let list: Vec<String> = candidates.keys().cloned().collect();
        extract_layered(&t.cli, &vpk, &base, &game, &list, &game_dir)?;
    }
    for (i, (tex, png)) in candidates.iter().enumerate() {
        progress(0.55 + 0.3 * i as f32 / candidates.len() as f32, &format!("Texture {}", file_stem(tex)));
        let mut vt = match Vtex::parse(std::fs::read(game_dir.join(tex)).map_err(|e| e.to_string())?) {
            Ok(v) => v,
            Err(e) => {
                notes.push(format!("{tex}: kept the game texture ({e})"));
                continue;
            }
        };
        let edited = merged_pixels(&vt, png)?;
        if mean_rgb_diff(&edited, &vt.decode_rgba()) < EDIT_THRESHOLD {
            continue;
        }
        vt.replace_image(&edited)?;
        let dest = stage.join(tex);
        std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&dest, vt.into_bytes()).map_err(|e| e.to_string())?;
        textures.push(tex.clone());
    }

    // 6. Pack.
    progress(0.9, "Packing the VPK…");
    let vpk_out = out_dir.join("pak01_dir.vpk");
    let _ = std::fs::remove_file(&vpk_out);
    run_cli(&t.cli, None, &["-i".as_ref(), stage.as_os_str(), "--vpk_create".as_ref(), vpk_out.as_os_str(), "-q".as_ref()])?;
    if !vpk_out.is_file() {
        return Err("Source2Viewer-CLI did not write the VPK".into());
    }
    let manifest = serde_json::json!({
        "name": t.name,
        "base_mod": t.base_mod.as_ref().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().into_owned()),
        "model": hero_model,
        "textures": textures,
        "made_with": "SourceOpenFilm",
    });
    let _ = std::fs::write(out_dir.join("manifest.json"), serde_json::to_string_pretty(&manifest).unwrap_or_default());
    std::fs::remove_dir_all(&stage).ok();
    progress(1.0, "Done");
    Ok(BlendSkinResult { vpk: vpk_out, slug, hero_model, textures, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_suffixes() {
        assert_eq!(strip_blender_suffix("astro_v2.001"), "astro_v2");
        assert_eq!(strip_blender_suffix("astro_v2"), "astro_v2");
        assert_eq!(strip_blender_suffix("a.b.12"), "a.b.12");
        assert_eq!(file_stem("models/x/astro_v2.vmat"), "astro_v2");
    }

    #[test]
    fn texture_hashes() {
        assert_eq!(strip_texture_hash("astro_barrelv2_color_png_84c6ba3a"), "astro_barrelv2_color_png");
        assert_eq!(strip_texture_hash("astro_gun_vmat_g_tcolor_9f6fd563"), "astro_gun_vmat_g_tcolor");
        assert_eq!(strip_texture_hash("astro_barrelv2_noglow_vmat_g_tnormalroughness_53b47c48"), "astro_barrelv2_noglow_vmat_g_tnormalroughness");
        assert_eq!(strip_texture_hash("default_color"), "default_color");
        assert_eq!(strip_texture_hash("astro_v2"), "astro_v2");
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;

    /// `SOF_BLEND=<file.blend> SOF_BLEND_OBJECTS=a,b SOF_BLEND_NAME=<name> cargo test real_blend_skin -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_blend_skin() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let job = BlendSkinJob {
            cli: root.join("tools/source2viewer/Source2Viewer-CLI"),
            blender: PathBuf::from(std::env::var("SOF_BLENDER").unwrap_or("blender".into())),
            blend: PathBuf::from(std::env::var("SOF_BLEND").unwrap()),
            name: std::env::var("SOF_BLEND_NAME").unwrap_or("blend skin test".into()),
            objects: std::env::var("SOF_BLEND_OBJECTS").map(|s| s.split(',').map(String::from).collect()).unwrap_or_default(),
            hero_model: std::env::var("SOF_BLEND_MODEL").ok(),
            root,
        };
        let r = build_skin_mod(&job, &|p, m| eprintln!("{p:.2} {m}")).unwrap();
        eprintln!("{r:#?}");
    }
}
