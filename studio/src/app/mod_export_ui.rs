//! Composition → Mod: pack the character's edited textures (Composition →
//! Textures: tint, replace, 3D paint) into a Deadlock mod `pak01_dir.vpk`
//! (`modding::mod_export`). The file lands in `renders/mods/<name>/`; the
//! user installs it with Deadlock Mod Manager or copies it to `addons/`.

use crate::modding::mod_export::{self, ModExportJob};
use crate::theme::{size, space};
use crate::ui_kit::{self, Tone};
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
        let Some(glb) = self.paint_glb.clone() else {
            ui_kit::empty_state(ui, Icon::Share, &self.i18n.t("mod_title"), &self.i18n.t("mod_pick_model"));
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

        // Left: mod settings, the export action and how to install it.
        ui_kit::side_panel("mod_export_inspector", egui::panel::Side::Left).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("mod_export_scroll").auto_shrink([false, false]).show(ui, |ui| {
                let title = self.i18n.t("mod_title");
                ui_kit::Section::new("mod_export", &title).icon(Icon::Share).show(ui, |ui| {
                    ui_kit::hint(ui, self.i18n.t("mod_intro"));
                    ui.add_space(space::SM);
                    ui_kit::property_row(ui, &self.i18n.t("mod_name"), |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.mod_export.name).desired_width(ui.available_width()));
                    });
                    ui_kit::hint(
                        ui,
                        self.i18n.tf(
                            "mod_output",
                            "path",
                            format!("renders/mods/{}/pak01_dir.vpk", mod_export::mod_slug(&self.mod_export.name)),
                        ),
                    );
                    ui.add_space(space::SM);
                    let can = !busy && !overrides.is_empty();
                    let export = ui_kit::Btn::primary(self.i18n.t("mod_export")).icon(Icon::IosShare).fill_width();
                    if ui.add_enabled(can, export).clicked() {
                        self.run_mod_export(glb.clone(), overrides.clone());
                    }

                    let last = self.mod_export.last.lock().ok().and_then(|g| g.clone());
                    match last {
                        Some(Ok(vpk)) => {
                            ui.add_space(space::SM);
                            ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, self.i18n.tf("mod_done", "path", vpk.display()));
                            ui.add_space(space::XS);
                            let open = ui_kit::Btn::secondary(self.i18n.t("mod_open_folder")).icon(Icon::FolderOpen).fill_width();
                            if ui.add(open).clicked() {
                                if let Some(dir) = vpk.parent() {
                                    spawn_open_with_os(dir);
                                }
                            }
                        }
                        Some(Err(e)) => {
                            ui.add_space(space::SM);
                            ui_kit::callout(ui, Tone::Danger, Icon::Error, e);
                        }
                        None => {}
                    }
                });
                let title = self.i18n.t("mod_install_title");
                ui_kit::Section::new("mod_install", &title).icon(Icon::Info).show(ui, |ui| {
                    ui_kit::hint(ui, self.i18n.t("mod_install_body"));
                });
            });
        });

        // Centre: the edited textures that go into the mod.
        egui::CentralPanel::default().frame(ui_kit::central_frame(space::LG)).show_inside(ui, |ui| {
            ui_kit::section_header(ui, Some(Icon::Texture), &self.i18n.tf("mod_textures", "count", overrides.len()));
            if overrides.is_empty() {
                ui_kit::empty_state(ui, Icon::Texture, &self.i18n.t("mod_no_edits_title"), &self.i18n.t("mod_no_edits"));
                return;
            }
            egui::ScrollArea::vertical().id_salt("mod_export_textures").auto_shrink([false, false]).show(ui, |ui| {
                for (orig, path) in &overrides {
                    let stem = Path::new(orig).file_stem().and_then(|s| s.to_str()).unwrap_or(orig);
                    let saved = fs::metadata(path)
                        .and_then(|m| m.modified())
                        .ok()
                        .map(chrono_like)
                        .unwrap_or_default();
                    ui_kit::list_row(ui, ("mod_tex", orig), false, |ui, _| {
                        ui.add(icons::image(ui.ctx(), Icon::Image, size::ICON, theme::TEXT_MUTED()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(theme::caption(saved));
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(theme::mono(stem)).truncate());
                            });
                        });
                    })
                    .on_hover_text(path.display().to_string());
                }
            });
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
