//! Installing and updating a tool: download the latest official release, check
//! it, unpack it beside the old one and swap them, then record what was installed.

use super::release::{parse_release, Os, Release};
use super::{blender, dir, fetch, trim, Tool};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Where an install is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Downloading,
    Extracting,
    /// Python only: the packages the scripts import (numpy, pillow).
    Packages,
}

/// What `tools/<name>/.sof_tool.json` records about an install.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub tag: String,
    pub label: String,
    pub asset: String,
    pub sha256: Option<String>,
    pub installed_at_unix: u64,
}

impl Installed {
    /// Is this install the same file as `latest`?
    pub fn is_current(&self, latest: &Release) -> bool {
        match (&self.sha256, &latest.asset.sha256) {
            (Some(a), Some(b)) => a == b,
            _ => self.tag == latest.tag && self.asset == latest.asset.name,
        }
    }
}

const VERSION_FILE: &str = ".sof_tool.json";

/// What is installed under `tools/<name>/` by this installer (`None` for a tool
/// put there by hand, or not there at all).
pub fn installed(root: &Path, tool: Tool) -> Option<Installed> {
    serde_json::from_str(&fs::read_to_string(dir(root, tool).join(VERSION_FILE)).ok()?).ok()
}

/// The latest official release of `tool` for this system.
pub fn check_latest(tool: Tool) -> Result<Release, String> {
    let os = Os::current().ok_or("no prebuilt tools for this system: install it by hand")?;
    let repo = match tool {
        Tool::Blender => return blender::latest(os),
        _ => tool.source().trim_start_matches("github.com/"),
    };
    let json = fetch::get_json(&format!("https://api.github.com/repos/{repo}/releases/latest"))?;
    parse_release(tool, os, &json)
}

/// Download `rel` and install it as `tools/<name>/`, replacing what is there.
/// `on` gets the stage and its fraction done (0..1).
pub fn install(root: &Path, tool: Tool, rel: &Release, on: &mut dyn FnMut(Stage, f32)) -> Result<(), String> {
    let os = Os::current().ok_or("no prebuilt tools for this system: install it by hand")?;
    let tools_dir = root.join("tools");
    if crate::game_source::is_under_steamapps(&tools_dir) {
        return Err("refusing to install under steamapps".into());
    }
    // One folder per tool: two installs can run at the same time.
    let staging = tools_dir.join(".staging").join(tool.dir_name());
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let result = (|| {
        let archive = staging.join(&rel.asset.name);
        fetch::download(&rel.asset.url, &archive, rel.asset.sha256.as_deref(), &mut |d, t| {
            on(Stage::Downloading, if t > 0 { d as f32 / t as f32 } else { 0.0 })
        })?;
        let unpacked = staging.join(tool.dir_name());
        fetch::extract(&archive, &unpacked, &mut |f| on(Stage::Extracting, f))?;
        let _ = fs::remove_file(&archive);
        flatten_single_dir(&unpacked)?;
        let exe = unpacked.join(tool.exe_rel(os));
        if !exe.is_file() {
            return Err(format!("the download does not contain {}", tool.exe_rel(os)));
        }
        make_executable(&exe);
        // Swap in: the old folder moves aside first, and comes back if the move fails.
        let dest = dir(root, tool);
        let old = staging.join(format!("old-{}", tool.dir_name()));
        if dest.exists() {
            fs::rename(&dest, &old).map_err(|e| format!("cannot replace {}: {e} (is it in use?)", dest.display()))?;
        }
        if let Err(e) = fs::rename(&unpacked, &dest) {
            let _ = fs::rename(&old, &dest);
            return Err(format!("{}: {e}", dest.display()));
        }
        if tool == Tool::Source2Viewer {
            // The folder is tracked with a .gitkeep.
            let _ = fs::write(dest.join(".gitkeep"), b"");
        }
        if tool == Tool::Python {
            on(Stage::Packages, 0.0);
            pip_install(root, &dest.join(tool.exe_rel(os)))?;
        }
        trim::apply(root, tool, &dest);
        let rec = Installed {
            tag: rel.tag.clone(),
            label: rel.label.clone(),
            asset: rel.asset.name.clone(),
            sha256: rel.asset.sha256.clone(),
            installed_at_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        };
        fs::write(dest.join(VERSION_FILE), serde_json::to_string_pretty(&rec).unwrap_or_default()).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir(tools_dir.join(".staging")); // only when empty
    result
}

/// If `dir` holds a single folder (`ffmpeg-…/`, `python/`), move its contents up.
fn flatten_single_dir(dir: &Path) -> Result<(), String> {
    let entries: Vec<_> = fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().collect();
    if let [only] = entries.as_slice() {
        if only.path().is_dir() {
            let flat = dir.with_extension("flat");
            fs::rename(only.path(), &flat).map_err(|e| e.to_string())?;
            fs::remove_dir(dir).map_err(|e| e.to_string())?;
            fs::rename(&flat, dir).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = fs::metadata(p) {
        let mut perm = m.permissions();
        perm.set_mode(perm.mode() | 0o755);
        let _ = fs::set_permissions(p, perm);
    }
}

#[cfg(not(unix))]
fn make_executable(_: &Path) {}

/// Install the packages the scripts need (`scripts/requirements.txt`) into the
/// project's own Python, from PyPI (wheels only: nothing is compiled).
fn pip_install(root: &Path, python: &Path) -> Result<(), String> {
    let req = root.join("scripts/requirements.txt");
    let mut cmd = Command::new(python);
    cmd.args(["-m", "pip", "install", "--disable-pip-version-check", "--no-warn-script-location", "--only-binary=:all:"]);
    if req.is_file() {
        cmd.arg("-r").arg(&req);
    } else {
        cmd.args(["numpy", "pillow"]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let out = cmd.output().map_err(|e| format!("{}: {e}", python.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("pip failed: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no output")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::release::Asset;

    fn rel(tag: &str, sha: Option<&str>) -> Release {
        Release {
            tag: tag.into(),
            label: tag.into(),
            asset: Asset { name: "a.zip".into(), url: String::new(), size: 0, sha256: sha.map(String::from) },
        }
    }

    #[test]
    fn current_means_same_file() {
        let mut i = Installed { tag: "latest".into(), label: String::new(), asset: "a.zip".into(), sha256: Some("aa".into()), installed_at_unix: 0 };
        assert!(i.is_current(&rel("latest", Some("aa"))));
        // a rolling tag: a new file under the same tag is an update
        assert!(!i.is_current(&rel("latest", Some("bb"))));
        i.sha256 = None;
        assert!(i.is_current(&rel("latest", None)));
        assert!(!i.is_current(&rel("v2", None)));
    }

    #[test]
    fn flattens_one_top_folder_only() {
        let t = std::env::temp_dir().join(format!("sof_flat_{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let a = t.join("a");
        fs::create_dir_all(a.join("top/bin")).unwrap();
        fs::write(a.join("top/bin/x"), b"1").unwrap();
        flatten_single_dir(&a).unwrap();
        assert!(a.join("bin/x").is_file() && !a.join("top").exists());
        // several entries: left alone
        let b = t.join("b");
        fs::create_dir_all(b.join("d")).unwrap();
        fs::write(b.join("f"), b"1").unwrap();
        flatten_single_dir(&b).unwrap();
        assert!(b.join("d").is_dir() && b.join("f").is_file());
        let _ = fs::remove_dir_all(&t);
    }

    /// Real downloads of every tool into a temp project, then each is run.
    /// `cargo test real_install -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_install_of_all_tools() {
        let root = std::env::temp_dir().join(format!("sof_real_install_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("scripts")).unwrap();
        fs::write(root.join("scripts/requirements.txt"), "numpy\npillow\n").unwrap();
        for tool in Tool::ALL {
            let latest = check_latest(tool).expect("latest release");
            eprintln!("{}: {} ({} MB)", tool.title(), latest.label, latest.asset.size / 1_000_000);
            let mut last = (Stage::Downloading, -1.0f32);
            install(&root, tool, &latest, &mut |s, f| {
                if s != last.0 || f - last.1 > 0.25 {
                    eprintln!("  {s:?} {:.0}%", f * 100.0);
                    last = (s, f);
                }
            })
            .unwrap_or_else(|e| panic!("{}: {e}", tool.title()));
            let exe = crate::tools::exe(&root, tool).expect("exe is there");
            let arg = if tool == Tool::Ffmpeg { "-version" } else { "--version" };
            let out = Command::new(&exe).arg(arg).output().expect("runs");
            eprintln!("  runs: {}", String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("(no output)"));
            assert!(installed(&root, tool).unwrap().is_current(&latest));
            if tool == Tool::Python {
                let out = Command::new(&exe).args(["-c", "import numpy, PIL; print(numpy.__version__, PIL.__version__)"]).output().unwrap();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                eprintln!("  numpy/pillow: {}", String::from_utf8_lossy(&out.stdout).trim());
            }
        }
        let _ = fs::remove_dir_all(&root);
    }
}
