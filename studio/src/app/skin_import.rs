//! Custom hero skins: import a mod `.vpk` (or the `.zip` it ships in), as used
//! with Deadlock Mod Manager or dropped by hand into `game/citadel/addons/`.
//!
//! The work is done by `scripts/extract/extract_vpk.py extract-skin`, which
//! copies the mod into `assets/_mods/` (the user's file is only read) and
//! exports each hero it changes to `assets/heroes/<hero>/skins/<skin>/<hero>.glb`.
//! The glb keeps the hero's file name so the studio still recognises the hero
//! (face rig, NPR materials); the library labels it "hero · skin".

use crate::*;

/// `(hero, skin)` when `glb` lives in `.../heroes/<hero>/skins/<skin>/`.
pub(crate) fn skin_of(glb: &Path) -> Option<(String, String)> {
    let skin_dir = glb.parent()?;
    let skins = skin_dir.parent()?;
    if !skins.file_name()?.to_str()?.eq_ignore_ascii_case("skins") {
        return None;
    }
    let hero = skins.parent()?.file_name()?.to_str()?.to_string();
    let skin = skin_dir.file_name()?.to_str()?.to_string();
    Some((hero, skin))
}

/// Library card label: "drifter · nicelistdrifter" for skins, the stem otherwise.
pub(crate) fn model_card_label(glb: &Path) -> String {
    match skin_of(glb) {
        Some((hero, skin)) => format!("{hero} · {}", skin.replace('_', " ")),
        None => glb.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string(),
    }
}

/// Where installed mods live (`<Deadlock>/game/citadel/addons`), if present.
/// Only used as the file picker's starting folder: the picked file is read, never written.
fn addons_dir(deadlock_dir: &str) -> Option<PathBuf> {
    let d = PathBuf::from(deadlock_dir.trim()).join("game").join("citadel").join("addons");
    d.is_dir().then_some(d)
}

impl StudioApp {
    /// "Import skin…" button for the Characters library.
    pub(crate) fn draw_skin_import_button(&mut self, ui: &mut egui::Ui) {
        let busy = self.state.lock().map(|g| g.busy).unwrap_or(false);
        let resp = ui.add_enabled(
            !busy,
            crate::ui_kit::Btn::secondary(self.i18n.t("skin_import"))
                .icon(Icon::Texture)
                .tooltip(self.i18n.t("skin_import_hint")),
        );
        if resp.clicked() {
            let mut dlg = rfd::FileDialog::new().add_filter(self.i18n.t("skin_file_filter"), &["vpk", "zip"]);
            if let Some(dir) = addons_dir(&self.cfg.deadlock_dir) {
                dlg = dlg.set_directory(dir);
            }
            if let Some(file) = dlg.pick_file() {
                self.run_skin_import(file);
            }
        }
    }

    pub(crate) fn run_skin_import(&self, src: PathBuf) {
        self.run_skin_import_named(src, None);
    }

    /// Imports a mod VPK as a skin; `name` overrides the file name (a built
    /// mod is always `pak01_dir.vpk`).
    pub(crate) fn run_skin_import_named(&self, src: PathBuf, name: Option<String>) {
        let root = self.root();
        let script = root.join("scripts/extract/extract_vpk.py");
        let state = Arc::clone(&self.state);
        let file_name = src.file_name().and_then(|s| s.to_str()).unwrap_or("mod").to_string();
        let status_msg = self.i18n.tf("skin_importing", "file", &file_name);
        let done_msg = self.i18n.t("skin_imported");
        let fail_msg = self.i18n.t("skin_failed");
        {
            let mut g = state.lock().unwrap();
            if g.busy {
                return;
            }
            g.busy = true;
            g.status = status_msg.clone();
            g.progress = Some(0.01);
            g.progress_label = status_msg.clone();
        }
        Self::push_log(&state, format!(">> Importing skin '{}'...", src.display()));

        thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read};
            let child = python_command()
                .arg("-u")
                .arg(&script)
                .arg("extract-skin")
                .arg(&src)
                .args(name.iter().flat_map(|n| ["--name".to_string(), n.clone()]))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    let mut g = state.lock().unwrap();
                    g.busy = false;
                    g.progress = None;
                    g.progress_label.clear();
                    g.status = format!("{fail_msg}: {e}");
                    return;
                }
            };
            let stderr_handle = child.stderr.take().map(|mut pipe| {
                thread::spawn(move || {
                    let mut buf = String::new();
                    let _ = pipe.read_to_string(&mut buf);
                    buf
                })
            });
            let mut skins: Vec<PathBuf> = Vec::new();
            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some((pct, msg)) = line.strip_prefix("PROGRESS:").and_then(|r| r.split_once(':')) {
                        if let (Ok(pct), Ok(mut g)) = (pct.trim().parse::<f32>(), state.lock()) {
                            g.progress = Some(pct.clamp(0.0, 1.0));
                            g.progress_label = msg.trim().to_string();
                            g.status = format!("{status_msg} — {}", msg.trim());
                        }
                        continue;
                    }
                    if let Some(p) = line.strip_prefix("SKIN_OK:") {
                        skins.push(PathBuf::from(p.trim()));
                    }
                    if !line.trim().is_empty() {
                        Self::push_log(&state, line);
                    }
                }
            }
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            let stderr_text = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            if ok && !skins.is_empty() {
                refresh_workspace_state(&root, &state);
            }
            let mut g = state.lock().unwrap();
            g.busy = false;
            g.progress = None;
            g.progress_label.clear();
            if ok && !skins.is_empty() {
                let names: Vec<String> = skins.iter().map(|p| model_card_label(p)).collect();
                g.status = format!("{done_msg}: {}", names.join(", "));
            } else {
                let err = stderr_text.trim().lines().last().unwrap_or("").to_string();
                g.status = if err.is_empty() { fail_msg } else { format!("{fail_msg}: {err}") };
                if !stderr_text.trim().is_empty() {
                    g.logs.push(format!("ERROR: {}", stderr_text.trim()));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_paths_are_recognised() {
        let p = Path::new("/r/assets/heroes/drifter/skins/nice_list/drifter.glb");
        assert_eq!(skin_of(p), Some(("drifter".into(), "nice_list".into())));
        assert_eq!(model_card_label(p), "drifter · nice list");
        let base = Path::new("/r/assets/heroes/drifter/drifter.glb");
        assert_eq!(skin_of(base), None);
        assert_eq!(model_card_label(base), "drifter");
    }
}
