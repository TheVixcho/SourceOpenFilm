//! Roster → "Import all heroes": exports every playable hero from the game's
//! VPK (read-only) through the same extractor that imports one model at a time,
//! one hero after another, skipping the ones already in `assets/heroes/`.
//!
//! The hero list is deadlockrigs' `heroes.json` (kept up to date with the game):
//! one entry per game model under `models/heroes_wip|heroes_staging`, so forms
//! that share a model (Silver / werewolf, Graves / zombie, Baba / pigeon…) are
//! imported once.

use crate::app::wardrobe::hero_key;
use crate::ui_kit::{Btn, BtnSize};
use crate::*;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use theme::space;

/// Set while the batch runs; the Cancel button flips [`CANCEL`].
static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

/// One playable hero in the game files.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeroSource {
    /// Output folder under `assets/heroes/` (the model's file name).
    pub folder: String,
    pub name: String,
    /// Path inside the VPK (`models/heroes_wip/x/x.vmdl_c`).
    pub vpk_path: String,
}

/// Playable heroes from `data/deadlockrigs/heroes.json`, one per game model.
pub(crate) fn playable_heroes(root: &Path) -> Vec<HeroSource> {
    let Ok(text) = std::fs::read_to_string(root.join("data/deadlockrigs/heroes.json")) else {
        return Vec::new();
    };
    parse_heroes(&text)
}

fn parse_heroes(text: &str) -> Vec<HeroSource> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for h in list {
        let (Some(model), name) = (h.get("model").and_then(|m| m.as_str()), h.get("name").and_then(|n| n.as_str())) else {
            continue;
        };
        if !(model.starts_with("models/heroes_wip/") || model.starts_with("models/heroes_staging/")) || !seen.insert(model.to_string()) {
            continue;
        }
        let Some(folder) = Path::new(model).file_stem().and_then(|s| s.to_str()) else { continue };
        out.push(HeroSource {
            folder: folder.to_lowercase(),
            name: name.unwrap_or(folder).to_string(),
            vpk_path: format!("{model}_c"),
        });
    }
    out
}

impl StudioApp {
    /// Heroes of the game that are not in `assets/heroes/` yet.
    pub(crate) fn heroes_to_import(&self) -> (Vec<HeroSource>, usize) {
        let all = playable_heroes(&self.root());
        let have: std::collections::HashSet<String> = {
            let g = self.state.lock().unwrap();
            g.local_glbs.iter().filter(|p| Self::glb_matches_category(p, LibCategory::Roster)).map(|p| hero_key(p)).collect()
        };
        let total = all.len();
        (all.into_iter().filter(|h| !have.contains(&h.folder)).collect(), total)
    }

    /// The Roster's top bar: how many heroes are imported and the button that
    /// imports the missing ones (or shows progress and Cancel while it runs).
    pub(crate) fn draw_roster_import_bar(&mut self, ui: &mut egui::Ui) {
        let (missing, total) = self.heroes_to_import();
        if total == 0 {
            return;
        }
        let running = RUNNING.load(Ordering::Relaxed);
        let tools_missing = !self.installable_missing().is_empty();
        ui.horizontal(|ui| {
            ui.label(theme::caption(self.i18n.tf("roster_imported", "have", total - missing.len()).replace("{total}", &total.to_string())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if ui.add(Btn::danger(self.i18n.t("roster_cancel")).size(BtnSize::Sm)).clicked() {
                        CANCEL.store(true, Ordering::Relaxed);
                    }
                } else if !missing.is_empty() {
                    let tip = if tools_missing { self.i18n.t("roster_need_tools") } else { self.i18n.t("roster_import_tip") };
                    let btn = Btn::primary(self.i18n.tf("roster_import_all", "count", missing.len())).icon(Icon::Download).size(BtnSize::Sm);
                    if ui.add_enabled(!tools_missing && !self.is_busy(), btn).on_hover_text(tip).on_disabled_hover_text(self.i18n.t("roster_need_tools")).clicked() {
                        self.import_heroes(missing);
                    }
                }
            });
        });
        ui.add_space(space::XS);
    }

    fn is_busy(&self) -> bool {
        self.state.lock().map(|g| g.busy).unwrap_or(false)
    }

    /// Extract each hero in turn (read-only from the VPK); a failed hero is logged and
    /// the batch goes on. Progress, the final summary and Cancel go through the shared state.
    pub(crate) fn import_heroes(&self, heroes: Vec<HeroSource>) {
        if heroes.is_empty() || RUNNING.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut g = self.state.lock().unwrap();
            if g.busy {
                RUNNING.store(false, Ordering::SeqCst);
                return;
            }
            g.busy = true;
            g.progress = Some(0.0);
        }
        CANCEL.store(false, Ordering::SeqCst);
        let root = self.root();
        let script = root.join("scripts/extract/extract_vpk.py");
        let state = Arc::clone(&self.state);
        let total = heroes.len();
        Self::push_log(&state, format!(">> Importing {total} heroes from the game files (read-only)…"));
        thread::spawn(move || {
            let (mut done, mut failed) = (0usize, Vec::new());
            for (i, h) in heroes.iter().enumerate() {
                if CANCEL.load(Ordering::Relaxed) {
                    break;
                }
                let label = format!("{}/{} · {}", i + 1, total, h.name);
                let (lo, hi) = (i as f32 / total as f32, (i + 1) as f32 / total as f32);
                if let Ok(mut g) = state.lock() {
                    g.progress = Some(lo);
                    g.progress_label = label.clone();
                    g.status = format!("Importing heroes {label}");
                }
                match run_one(&script, &h.vpk_path, &state, &label, lo, hi) {
                    Ok(()) => {
                        done += 1;
                        refresh_workspace_state(&root, &state);
                    }
                    Err(e) => {
                        Self::push_log(&state, format!("ERROR importing {}: {e}", h.name));
                        failed.push(h.name.clone());
                    }
                }
            }
            refresh_workspace_state(&root, &state);
            let cancelled = CANCEL.load(Ordering::Relaxed);
            let mut g = state.lock().unwrap();
            g.busy = false;
            g.progress = None;
            g.progress_label.clear();
            g.status = if cancelled {
                format!("Hero import cancelled after {done}/{total}.")
            } else if failed.is_empty() {
                format!("Imported {done} heroes.")
            } else {
                format!("Imported {done} heroes; failed: {}.", failed.join(", "))
            };
            RUNNING.store(false, Ordering::SeqCst);
        });
    }
}

/// One `extract_vpk.py extract <path>` run; its PROGRESS lines are mapped into `lo..hi`.
fn run_one(script: &Path, vpk_path: &str, state: &Arc<Mutex<SharedState>>, label: &str, lo: f32, hi: f32) -> Result<(), String> {
    let mut child = python_command()
        .arg("-u")
        .arg(script)
        .arg("extract")
        .arg(vpk_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stderr = child.stderr.take().map(|mut p| {
        thread::spawn(move || {
            let mut s = String::new();
            let _ = p.read_to_string(&mut s);
            s
        })
    });
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if CANCEL.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            if let Some(rest) = line.strip_prefix("PROGRESS:") {
                if let Some((frac, msg)) = rest.split_once(':') {
                    if let (Ok(f), Ok(mut g)) = (frac.trim().parse::<f32>(), state.lock()) {
                        g.progress = Some(lo + (hi - lo) * f.clamp(0.0, 1.0));
                        g.status = format!("Importing heroes {label} — {}", msg.trim());
                    }
                }
            } else if !line.trim().is_empty() {
                StudioApp::push_log(state, line);
            }
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    let err = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    if CANCEL.load(Ordering::Relaxed) || ok {
        Ok(())
    } else {
        Err(err.trim().lines().last().unwrap_or("extractor failed").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_entry_per_game_model_and_only_heroes() {
        let json = r#"[
            {"slug":"haze","name":"Haze","model":"models/heroes_staging/haze/haze.vmdl"},
            {"slug":"silver","name":"Silver","model":"models/heroes_wip/werewolf/werewolf.vmdl"},
            {"slug":"silver_wolf","name":"Silver (wolf)","model":"models/heroes_wip/werewolf/werewolf.vmdl"},
            {"slug":"midboss","name":"Mid-Boss","model":"models/npc/midboss/midboss.vmdl"},
            {"slug":"kelvin","name":"Kelvin","model":"models/heroes_staging/kelvin_v2/kelvin_v2.vmdl"}
        ]"#;
        let h = parse_heroes(json);
        let folders: Vec<&str> = h.iter().map(|h| h.folder.as_str()).collect();
        assert_eq!(folders, ["haze", "werewolf", "kelvin_v2"]);
        assert_eq!(h[0].vpk_path, "models/heroes_staging/haze/haze.vmdl_c");
    }

    #[test]
    fn real_hero_list_is_the_playable_roster() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let h = playable_heroes(root);
        assert!(h.len() >= 40, "{} heroes", h.len());
        assert!(h.iter().any(|h| h.folder == "haze") && h.iter().any(|h| h.folder == "vampirebat"));
    }
}
