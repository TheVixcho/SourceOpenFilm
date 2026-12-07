//! Build a Deadlock mod (`pak01_dir.vpk`) from a character's edited textures.
//!
//! Inputs are the Composition overrides (original texture file name, as it
//! appears next to the `.glb`, -> edited PNG). Each name is the game texture's
//! own name (`drifter_lower_body_color_png_fb90403c`), so its `.vtex_c` is
//! found in the source package, copied raw, re-encoded with the new pixels
//! (`vtex::Vtex`) and packed at the same internal path with
//! Source2Viewer-CLI `--vpk_create`.
//!
//! The source package is the base game clone (`vpk_mirror/.../pak01_dir.vpk`)
//! or, for an imported skin (`skin.json`), the skin's own mod VPK first: then
//! every file of that mod is carried over so the result is the full skin with
//! the edits on top.
//!
//! Nothing is ever written outside the repo: the result goes to
//! `renders/mods/<name>/pak01_dir.vpk`, and the user installs it with Deadlock
//! Mod Manager ("Local file") or by copying it to `game/citadel/addons/`.

use super::vtex::Vtex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct ModExportJob {
    pub root: PathBuf,
    pub cli: PathBuf,
    pub glb: PathBuf,
    pub name: String,
    /// Original texture file name (`<vtex name>.png`) -> edited image.
    pub overrides: Vec<(String, PathBuf)>,
}

pub struct ModExportResult {
    pub vpk: PathBuf,
    pub textures: usize,
    pub skipped: Vec<String>,
}

pub fn mod_slug(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let s = s.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    if s.is_empty() {
        "my_mod".into()
    } else {
        s
    }
}

/// Packages to take textures from, in priority order.
fn source_packages(root: &Path, glb: &Path) -> Result<(Vec<PathBuf>, Option<PathBuf>), String> {
    let base = root.join("vpk_mirror/game/citadel/pak01_dir.vpk");
    if !base.is_file() {
        return Err("Clone the Deadlock VPK first (Viewer → VPK Sources).".into());
    }
    let mut pkgs = Vec::new();
    let mut skin_mod = None;
    if let Some(meta) = glb.parent().map(|d| d.join("skin.json")).filter(|p| p.is_file()) {
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&meta).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if let Some(rel) = v.get("mod_vpk").and_then(|s| s.as_str()) {
            let p = root.join(rel);
            if p.is_file() {
                pkgs.push(p.clone());
                skin_mod = Some(p);
            }
        }
    }
    pkgs.push(base);
    Ok((pkgs, skin_mod))
}

/// Runs Source2Viewer-CLI. Reads pass `--game` = the clone so the CLI never
/// goes looking for the Steam install.
pub(crate) fn run_cli(cli: &Path, game: Option<&Path>, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let mut cmd = Command::new(cli);
    cmd.args(args);
    if let Some(game) = game {
        cmd.arg("--game").arg(game);
    }
    let out = cmd.output().map_err(|e| format!("Source2Viewer-CLI: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = String::from_utf8_lossy(&out.stdout);
        return Err(format!("Source2Viewer-CLI failed: {}", err.trim().lines().last().unwrap_or(msg.trim())));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `lowercase file name -> internal path` of every `.vtex_c` in a package.
fn list_vtex(cli: &Path, game: Option<&Path>, pkg: &Path) -> Result<HashMap<String, String>, String> {
    let out = run_cli(cli, game, &["-i".as_ref(), pkg.as_os_str(), "-l".as_ref(), "-e".as_ref(), "vtex_c".as_ref()])?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let p = l.split(" CRC:").next()?.trim();
            let name = Path::new(p).file_name()?.to_str()?.to_ascii_lowercase();
            p.ends_with(".vtex_c").then(|| (name, p.to_string()))
        })
        .collect())
}

pub(crate) fn safe_dir(root: &Path, p: &Path) -> Result<(), String> {
    let bad = p.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("steamapps"));
    if bad || !p.starts_with(root) {
        return Err(format!("Safety block: refusing to write outside the project: {}", p.display()));
    }
    Ok(())
}

/// Edited pixels for a texture: RGB from the edit (resized to the texture if
/// needed), alpha kept from the game texture (it often holds a mask the
/// exported PNG does not show).
pub(crate) fn merged_pixels(vt: &Vtex, edited: &Path) -> Result<Vec<u8>, String> {
    let img = image::open(edited).map_err(|e| format!("{}: {e}", edited.display()))?.to_rgba8();
    let img = if img.dimensions() == (vt.width, vt.height) {
        img
    } else {
        image::imageops::resize(&img, vt.width, vt.height, image::imageops::FilterType::Lanczos3)
    };
    let original = vt.decode_rgba();
    let mut px = img.into_raw();
    for (p, o) in px.chunks_exact_mut(4).zip(original.chunks_exact(4)) {
        p[3] = o[3];
    }
    Ok(px)
}

pub fn export_mod(job: &ModExportJob, progress: &dyn Fn(f32, &str)) -> Result<ModExportResult, String> {
    let slug = mod_slug(&job.name);
    let out_dir = job.root.join("renders").join("mods").join(&slug);
    let stage = job.root.join("assets").join("_raw").join(format!("_modpack_{slug}"));
    safe_dir(&job.root, &out_dir)?;
    safe_dir(&job.root, &stage)?;
    if job.overrides.is_empty() {
        return Err("No edited textures: change a texture in Composition → Textures first.".into());
    }
    let (pkgs, skin_mod) = source_packages(&job.root, &job.glb)?;
    let game = job.root.join("vpk_mirror/game/citadel");
    let game = Some(game.as_path());
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;

    // A skin: start from all of its files.
    if let Some(ref m) = skin_mod {
        progress(0.05, "Copying the skin's files…");
        run_cli(&job.cli, game, &["-i".as_ref(), m.as_os_str(), "-o".as_ref(), stage.as_os_str()])?;
    }

    progress(0.1, "Finding the game textures…");
    let listings: Vec<HashMap<String, String>> =
        pkgs.iter().map(|p| list_vtex(&job.cli, game, p)).collect::<Result<_, _>>()?;

    let mut done = 0usize;
    let mut skipped = Vec::new();
    let total = job.overrides.len() as f32;
    for (i, (orig, edited)) in job.overrides.iter().enumerate() {
        let stem = Path::new(orig).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let want = format!("{stem}.vtex_c");
        let Some((pkg, internal)) =
            pkgs.iter().zip(&listings).find_map(|(p, l)| l.get(&want).map(|ip| (p, ip.clone())))
        else {
            skipped.push(format!("{orig}: not a game texture"));
            continue;
        };
        progress(0.12 + 0.78 * (i as f32 / total), &format!("Encoding {stem}…"));
        run_cli(
            &job.cli,
            game,
            &["-i".as_ref(), pkg.as_os_str(), "-f".as_ref(), internal.as_ref(), "-o".as_ref(), stage.as_os_str()],
        )?;
        let file = stage.join(&internal);
        let patched = std::fs::read(&file)
            .map_err(|e| e.to_string())
            .and_then(Vtex::parse)
            .and_then(|mut vt| {
                let px = merged_pixels(&vt, edited)?;
                vt.replace_image(&px)?;
                Ok(vt.into_bytes())
            });
        match patched {
            Ok(bytes) => {
                std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
                done += 1;
            }
            Err(e) => {
                // A skin keeps its own (unchanged) file; a base texture is dropped.
                if skin_mod.is_none() {
                    let _ = std::fs::remove_file(&file);
                }
                skipped.push(format!("{orig}: {e}"));
            }
        }
    }
    if done == 0 {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(format!("No texture could be converted: {}", skipped.join("; ")));
    }

    progress(0.92, "Packing pak01_dir.vpk…");
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let vpk = out_dir.join("pak01_dir.vpk");
    let _ = std::fs::remove_file(&vpk);
    let packed = run_cli(&job.cli, None, &["-i".as_ref(), stage.as_os_str(), "--vpk_create".as_ref(), vpk.as_os_str()]);
    let _ = std::fs::remove_dir_all(&stage);
    packed?;
    if !vpk.is_file() {
        return Err("Source2Viewer-CLI did not write the VPK.".into());
    }
    let _ = std::fs::write(
        out_dir.join("INSTALL.txt"),
        format!(
            "{name} - Deadlock mod made with SourceOpenFilm\n\n\
             Install with Deadlock Mod Manager: Add mod -> Local file -> pick pak01_dir.vpk.\n\
             Or by hand: copy pak01_dir.vpk into <Deadlock>/game/citadel/addons/ (rename it to a\n\
             free pakNN_dir.vpk if that name is taken). The addons folder must be listed in\n\
             gameinfo.gi; Deadlock Mod Manager sets that up.\n",
            name = job.name.trim()
        ),
    );
    progress(1.0, "Done");
    Ok(ModExportResult { vpk, textures: done, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(mod_slug("  Red Drifter!! v2 "), "red_drifter_v2");
        assert_eq!(mod_slug("¿?"), "my_mod");
    }

    #[test]
    fn refuses_steamapps() {
        let root = Path::new("/r");
        assert!(safe_dir(root, Path::new("/r/renders/mods/x")).is_ok());
        assert!(safe_dir(root, Path::new("/r/steamapps/x")).is_err());
        assert!(safe_dir(root, Path::new("/elsewhere/x")).is_err());
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;

    /// `SOF_MOD_GLB=<glb> SOF_MOD_EDIT=<orig name>=<png> cargo test real_mod_export -- --ignored`
    #[test]
    #[ignore]
    fn real_mod_export() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let glb = PathBuf::from(std::env::var("SOF_MOD_GLB").unwrap());
        let edit = std::env::var("SOF_MOD_EDIT").unwrap();
        let (orig, png) = edit.split_once('=').unwrap();
        let job = ModExportJob {
            cli: root.join("tools/source2viewer/Source2Viewer-CLI"),
            root,
            glb,
            name: "sof test mod".into(),
            overrides: vec![(orig.into(), PathBuf::from(png))],
        };
        let r = export_mod(&job, &|p, m| eprintln!("{p:.2} {m}")).unwrap();
        eprintln!("vpk {} textures {} skipped {:?}", r.vpk.display(), r.textures, r.skipped);
        assert_eq!(r.textures, 1);
    }
}
