//! Composition → Mod: pack the character's edited textures (Composition →
//! Textures: tint, replace, 3D paint) into a Deadlock mod `pak01_dir.vpk`
//! (`modding::mod_export`). The file lands in `renders/mods/<name>/`; the
//! user installs it with Deadlock Mod Manager or copies it to `addons/`.

use crate::modding::mod_export::{self, ModExportJob};
use crate::*;

#[derive(Default)]
pub(crate) struct ModExportUi {
    pub(crate) name: String,
    /// Result of the last export: the VPK path, or an error.
    pub(crate) last: Arc<Mutex<Option<Result<PathBuf, String>>>>,
}

impl StudioApp {
    /// Save the live 3D paint session into `custom/` (Paint 3D → Save, and when
    /// leaving the Textures section so the strokes reach the mod export).
    pub(crate) fn commit_paint_session(&mut self) {
        self.composition.painting = false;
        self.composition.last_paint_pos = None;
        let (Some(custom_dir), Some(r)) = (self.composition.custom_dir(), self.paint_renderer.clone()) else {
            return;
        };
        let saved = r.lock().unwrap().commit_paint(&custom_dir);
        match saved {
            Ok(paths) if paths.is_empty() => {
                Self::push_log(&self.state, "3D paint session ended (no changes to save).");
            }
            Ok(paths) => {
                self.composition.mark_variants(&paths);
                for (_, p) in &paths {
                    Self::push_log(&self.state, format!("Paint saved: {}", p.display()));
                }
                let table = self.composition.override_table();
                if let Ok(mut guard) = r.lock() {
                    guard.set_texture_overrides(table);
                }
            }
            Err(e) => Self::push_log(&self.state, e),
        }
    }

    pub(crate) fn draw_mod_export_section(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(glb) = self.paint_glb.clone() else {
            theme::card_frame().show(ui, |ui| {
                ui.label(egui::RichText::new(self.i18n.t("mod_pick_model")).color(theme::TEXT_MUTED()));
            });
            return;
        };
        let overrides: Vec<(String, PathBuf)> = {
            let mut v: Vec<_> = self.composition.override_table().into_iter().collect();
            v.sort();
            v
        };
        if self.mod_export.name.trim().is_empty() {
            self.mod_export.name = format!("{} custom", super::skin_import::model_card_label(&glb));
        }
        let busy = self.state.lock().map(|g| g.busy).unwrap_or(false);

        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(icons::image(&ctx, Icon::Share, 15.0, theme::ACCENT_AMBER()));
                ui.strong(egui::RichText::new(self.i18n.t("mod_title")).color(theme::ACCENT_AMBER()));
            });
            ui.label(egui::RichText::new(self.i18n.t("mod_intro")).small().color(theme::TEXT_MUTED()));
            ui.add_space(6.0);

            ui.label(egui::RichText::new(self.i18n.tf("mod_textures", "count", overrides.len())).strong());
            if overrides.is_empty() {
                ui.label(egui::RichText::new(self.i18n.t("mod_no_edits")).color(theme::TEXT_MUTED()));
            } else {
                for (orig, path) in &overrides {
                    let stem = Path::new(orig).file_stem().and_then(|s| s.to_str()).unwrap_or(orig);
                    let saved = fs::metadata(path)
                        .and_then(|m| m.modified())
                        .ok()
                        .map(|t| chrono_like(t))
                        .unwrap_or_default();
                    ui.label(egui::RichText::new(format!("• {stem}  ({saved})")).small().monospace())
                        .on_hover_text(path.display().to_string());
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(self.i18n.t("mod_name"));
                ui.add(egui::TextEdit::singleline(&mut self.mod_export.name).desired_width(220.0));
            });
            ui.label(
                egui::RichText::new(self.i18n.tf(
                    "mod_output",
                    "path",
                    format!("renders/mods/{}/pak01_dir.vpk", mod_export::mod_slug(&self.mod_export.name)),
                ))
                .small()
                .color(theme::TEXT_MUTED()),
            );
            ui.add_space(4.0);
            let can = !busy && !overrides.is_empty();
            if ui
                .add_enabled(can, icons::small_button(&ctx, Icon::Save, &self.i18n.t("mod_export")))
                .clicked()
            {
                self.run_mod_export(glb.clone(), overrides.clone());
            }

            let last = self.mod_export.last.lock().ok().and_then(|g| g.clone());
            match last {
                Some(Ok(vpk)) => {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(self.i18n.tf("mod_done", "path", vpk.display())).color(theme::ACCENT_GREEN()));
                    if ui.add(icons::small_button(&ctx, Icon::FolderOpen, &self.i18n.t("mod_open_folder"))).clicked() {
                        if let Some(dir) = vpk.parent() {
                            spawn_open_with_os(dir);
                        }
                    }
                }
                Some(Err(e)) => {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(e).color(egui::Color32::from_rgb(230, 90, 80)));
                }
                None => {}
            }
        });

        theme::card_frame().show(ui, |ui| {
            ui.strong(self.i18n.t("mod_install_title"));
            ui.label(egui::RichText::new(self.i18n.t("mod_install_body")).small());
        });
    }

    fn run_mod_export(&self, glb: PathBuf, overrides: Vec<(String, PathBuf)>) {
        let root = self.root();
        let cli = match check_tool_status(&self.cfg.source2viewer_cli, &root) {
            ToolStatus::Ready(p) => p,
            other => {
                if let Ok(mut g) = self.mod_export.last.lock() {
                    *g = Some(Err(format!("Source2Viewer-CLI not found: {}", other.display_path())));
                }
                return;
            }
        };
        let job = ModExportJob { root, cli, glb, name: self.mod_export.name.clone(), overrides };
        let state = Arc::clone(&self.state);
        let last = Arc::clone(&self.mod_export.last);
        let label = self.i18n.t("mod_exporting");
        {
            let mut g = state.lock().unwrap();
            if g.busy {
                return;
            }
            g.busy = true;
            g.progress = Some(0.0);
            g.progress_label = label.clone();
            g.status = label.clone();
        }
        if let Ok(mut g) = last.lock() {
            *g = None;
        }
        Self::push_log(&state, format!(">> Exporting mod '{}'...", job.name));
        thread::spawn(move || {
            let progress = |p: f32, msg: &str| {
                if let Ok(mut g) = state.lock() {
                    g.progress = Some(p);
                    g.progress_label = msg.to_string();
                    g.status = format!("{label} — {msg}");
                }
            };
            let res = mod_export::export_mod(&job, &progress);
            let mut g = state.lock().unwrap();
            g.busy = false;
            g.progress = None;
            g.progress_label.clear();
            let out = match res {
                Ok(r) => {
                    g.status = format!("Mod ready: {}", r.vpk.display());
                    g.logs.push(format!("MOD_OK: {} ({} textures)", r.vpk.display(), r.textures));
                    for s in &r.skipped {
                        g.logs.push(format!("Skipped {s}"));
                    }
                    Ok(r.vpk)
                }
                Err(e) => {
                    g.status = format!("Mod export failed: {e}");
                    g.logs.push(format!("ERROR: {e}"));
                    Err(e)
                }
            };
            drop(g);
            if let Ok(mut l) = last.lock() {
                *l = Some(out);
            }
        });
    }
}

/// "YYYY-MM-DD HH:MM" (UTC) without a date crate.
fn chrono_like(t: std::time::SystemTime) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn date_format() {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_796_412_928);
        assert_eq!(super::chrono_like(t), "2026-12-04 19:35 UTC");
    }
}
