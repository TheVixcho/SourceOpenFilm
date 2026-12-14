//! Viewer workspace UI: local Asset Library, filterable VPK Explorer with live 3D/VFX
//! preview panel, VPK Sources & first-launch Clone Gate, and External Tools status guide.
//!
//! * [`library`]: Library tab (asset list + preview inspector).
//! * [`vpk_explorer`]: VPK Explorer tab (filter bar, virtual list, preview).
//! * [`preview`]: shared preview viewport pieces and the particle details.

mod library;
mod preview;
mod vpk_explorer;

use crate::ui_kit::{self, Section, Tone};
use crate::*;
use theme::{size, space};

/// List-row content split in two: `right` is laid out right-aligned first,
/// then `left` fills what is left (so long text truncates before the trailing
/// widgets). Use inside [`ui_kit::list_row`].
pub(crate) fn row_split(ui: &mut egui::Ui, left: impl FnOnce(&mut egui::Ui), right: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        right(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            left(ui);
        });
    });
}

/// Single-line label that truncates with an ellipsis and never steals clicks.
pub(crate) fn trunc(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).truncate().selectable(false))
}

/// Full-width path field with a browse icon button (inside a property row).
/// Returns true when the browse button was clicked.
pub(crate) fn path_field(ui: &mut egui::Ui, value: &mut String, browse_tip: &str) -> bool {
    let w = (ui.available_width() - size::CONTROL - ui.spacing().item_spacing.x).max(size::CONTROL);
    ui.add(egui::TextEdit::singleline(value).desired_width(w));
    ui_kit::icon_button(ui, Icon::FolderOpen, browse_tip).clicked()
}

/// Tone of an external tool's status badge.
fn tool_tone(st: &ToolStatus) -> Tone {
    match st {
        ToolStatus::Ready(_) => Tone::Success,
        ToolStatus::NotExecutable(_) | ToolStatus::Missing(_) => Tone::Warning,
    }
}

impl StudioApp {
    pub(crate) fn missing_tools_count(&self) -> usize {
        let root = self.root();
        [
            check_tool_status(&self.cfg.source2viewer_cli, &root),
            check_tool_status(&self.cfg.ffmpeg, &root),
            crate::app::tools_ui::python_status(&root),
        ]
        .iter()
        .filter(|s| !s.is_ready())
        .count()
    }

    /// Render an inline progress bar whenever a VPK extraction or clone job
    /// reports determinate progress in `SharedState`.
    pub(crate) fn draw_inline_progress(&self, ui: &mut egui::Ui) {
        let (busy, progress, label) = {
            let guard = self.state.lock().unwrap();
            (guard.busy, guard.progress, guard.progress_label.clone())
        };
        if !busy {
            return;
        }
        if let Some(p) = progress {
            let pct = (p.clamp(0.0, 1.0) * 100.0).round() as u32;
            let bar_text = if label.is_empty() {
                format!("{}%", pct)
            } else {
                format!("{}% — {}", pct, label)
            };
            ui.add_space(space::XS);
            ui.add(
                egui::ProgressBar::new(p.clamp(0.0, 1.0))
                    .desired_width(ui.available_width())
                    .text(bar_text)
                    .animate(true),
            );
        }
    }

    /// One external tool: name, role and status badge, then its path (editable
    /// with a browse button in Settings) and where it is expected. Returns true
    /// when "open the tool folder" was clicked.
    #[allow(clippy::too_many_arguments)]
    fn tool_block(
        ui: &mut egui::Ui,
        i18n: &I18n,
        name: &str,
        role_key: &str,
        status: &ToolStatus,
        where_text: String,
        path: Option<&mut String>,
        folder_tip: Option<&str>,
    ) -> bool {
        let mut open_folder = false;
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.set_min_height(size::CONTROL_SM);
            row_split(
                ui,
                |ui| {
                    ui.label(theme::strong(name));
                    trunc(ui, theme::caption(i18n.t(role_key)));
                },
                |ui| {
                    let txt = match status {
                        ToolStatus::Ready(_) => i18n.t("tools_status_ok"),
                        ToolStatus::NotExecutable(_) => i18n.t("tools_status_not_exec"),
                        ToolStatus::Missing(_) => i18n.t("tools_status_missing"),
                    };
                    ui_kit::badge(ui, &txt, tool_tone(status));
                },
            );
        });
        match path {
            Some(value) => {
                ui_kit::property_row(ui, &i18n.t("tools_path"), |ui| {
                    let extra = if folder_tip.is_some() { size::CONTROL + ui.spacing().item_spacing.x } else { 0.0 };
                    let w = (ui.available_width() - size::CONTROL - ui.spacing().item_spacing.x - extra).max(size::CONTROL);
                    ui.add(egui::TextEdit::singleline(value).desired_width(w));
                    if ui_kit::icon_button(ui, Icon::FolderOpen, &i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            *value = f.display().to_string();
                        }
                    }
                    if let Some(tip) = folder_tip {
                        open_folder = ui_kit::icon_button(ui, Icon::Folder, tip).clicked();
                    }
                });
            }
            None => {
                let p = status.display_path();
                trunc(ui, theme::mono(&p)).on_hover_text(p);
            }
        }
        if status.is_ready() {
            ui_kit::hint(ui, where_text);
        } else {
            ui_kit::callout(ui, Tone::Warning, Icon::Warning, where_text);
        }
        ui.add_space(space::XS);
        ui_kit::divider(ui);
        open_folder
    }

    /// Show live status and expected locations for Source2Viewer-CLI, Blender,
    /// and ffmpeg. When `editable` is true (Settings), also render editable path
    /// inputs and file pickers.
    pub(crate) fn draw_tools_guide(&mut self, ui: &mut egui::Ui, editable: bool) {
        let root = self.root();
        let s2v_dir = root.join("tools/source2viewer");
        let s2v_status = check_tool_status(&self.cfg.source2viewer_cli, &root);
        let blender_status = check_tool_status(&self.cfg.blender, &root);
        let ffmpeg_status = check_tool_status(&self.cfg.ffmpeg, &root);

        // Blender is optional and never counts as missing.
        let missing_count = [&s2v_status, &ffmpeg_status]
            .iter()
            .filter(|s| !s.is_ready())
            .count();

        ui.horizontal(|ui| {
            row_split(
                ui,
                |ui| {
                    ui.add(icons::image(ui.ctx(), Icon::Build, size::ICON, theme::TEXT_MUTED()));
                    trunc(ui, theme::heading(self.i18n.t("tools_heading")));
                },
                |ui| {
                    if missing_count == 0 {
                        ui_kit::badge(ui, &self.i18n.t("tools_all_ready"), Tone::Success);
                    } else {
                        ui_kit::badge(ui, &self.i18n.tf("tools_missing_badge", "count", missing_count), Tone::Warning);
                    }
                },
            );
        });
        ui_kit::hint(ui, self.i18n.t("tools_hint"));
        ui_kit::divider(ui);

        let folder_tip = self.i18n.t("tools_open_s2v_folder");
        let open_s2v = Self::tool_block(
            ui,
            &self.i18n,
            "Source2Viewer-CLI",
            "tools_s2v_role",
            &s2v_status,
            self.i18n.tf("tools_s2v_where", "path", s2v_dir.display()),
            editable.then_some(&mut self.cfg.source2viewer_cli),
            editable.then_some(folder_tip.as_str()),
        );
        Self::tool_block(
            ui,
            &self.i18n,
            "Blender",
            "tools_blender_role",
            &blender_status,
            self.i18n.t("tools_blender_where"),
            editable.then_some(&mut self.cfg.blender),
            None,
        );
        if !blender_status.is_ready() && ui.add(ui_kit::Btn::secondary(self.i18n.t("tm_install_blender")).icon(Icon::Download)).clicked() {
            self.tools_ui.set_blender_prompt(true);
        }
        Self::tool_block(
            ui,
            &self.i18n,
            "ffmpeg",
            "tools_ffmpeg_role",
            &ffmpeg_status,
            self.i18n.t("tools_ffmpeg_where"),
            editable.then_some(&mut self.cfg.ffmpeg),
            None,
        );
        let mut open_folder = open_s2v;

        if !editable {
            ui.add_space(space::SM);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(ui_kit::Btn::secondary(self.i18n.t("tools_open_settings")).icon(Icon::Settings))
                    .clicked()
                {
                    self.show_settings = true;
                }
                if ui.add(ui_kit::Btn::ghost(folder_tip.clone()).icon(Icon::Folder)).clicked() {
                    open_folder = true;
                }
            });
        }
        if open_folder {
            let _ = fs::create_dir_all(&s2v_dir);
            self.open_with_system(&s2v_dir);
        }
    }

    /// Startup safety gate shown until a VPK clone exists. The app must operate
    /// on a clone, never on the game's original files.
    pub(crate) fn draw_clone_gate(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(space::XL);
            ui_kit::centered_column(ui, size::CONTENT_MAX, |ui| {
                ui_kit::page_header(ui, Icon::DeployedCode, &self.i18n.t("gate_heading"), None, |_| {});
                ui.add(egui::Label::new(theme::muted(self.i18n.t("gate_body"))).wrap());
                ui.add_space(space::LG);

                // Game folder to copy FROM (used only for the one-time clone).
                let browse_tip = self.i18n.t("set_browse");
                let browse = ui_kit::property_row(ui, &self.i18n.t("gate_game_dir_label"), |ui| {
                    path_field(ui, &mut self.cfg.deadlock_dir, &browse_tip)
                });
                if browse {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.cfg.deadlock_dir = folder.display().to_string();
                        self.save_config();
                    }
                }

                // Validate the folder holds the expected VPK before enabling clone.
                let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
                let valid = dir.join("game/citadel/pak01_dir.vpk").is_file()
                    || dir.join("citadel/pak01_dir.vpk").is_file();
                if !self.cfg.deadlock_dir.trim().is_empty() && !valid {
                    ui.add_space(space::XS);
                    ui_kit::callout(ui, Tone::Warning, Icon::Warning, self.i18n.t("gate_invalid_dir"));
                }

                ui.add_space(space::MD);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !busy && valid,
                            ui_kit::Btn::primary(self.i18n.t("gate_clone_btn")).icon(Icon::ContentCopy),
                        )
                        .clicked()
                    {
                        self.clone_deadlock_vpks();
                    }
                    if busy {
                        ui.spinner();
                        ui.label(theme::muted(self.i18n.t("status_cloning_vpk")));
                    }
                });
                if busy {
                    self.draw_inline_progress(ui);
                }

                ui.add_space(space::MD);
                ui_kit::callout(ui, Tone::Neutral, Icon::Info, self.i18n.t("gate_note"));

                ui.add_space(space::XL);
                self.draw_tools_guide(ui, false);
            });
            ui.add_space(space::XL);
        });
    }

    /// The Viewer workspace: an asset library (with 3D preview), a filterable
    /// explorer of the cloned VPK, and VPK/folder configuration.
    pub(crate) fn draw_viewer_page(&mut self, ui: &mut egui::Ui, busy: bool) {
        match self.viewer_tab {
            ViewerTab::Library => self.draw_library_tab(ui),
            ViewerTab::BrowseVpk => self.draw_browse_vpk_tab(ui, busy),
            ViewerTab::Sources => self.draw_sources_tab(ui, busy),
            ViewerTab::Sounds => self.draw_sounds_tab(ui),
        }
    }

    /// Does this .glb/.gltf path match the current library category filter?
    pub(crate) fn glb_matches_category(path: &Path, cat: LibCategory) -> bool {
        let s = path.to_string_lossy().replace('\\', "/").to_lowercase();
        match cat {
            LibCategory::All => true,
            LibCategory::Heroes | LibCategory::Roster => s.contains("/heroes/"),
            LibCategory::Maps => s.contains("/maps/"),
            LibCategory::Props => {
                s.contains("/props/")
                    || (!s.contains("/heroes/")
                        && !s.contains("/maps/")
                        && !s.contains("/animations/")
                        && !s.contains("/particles/"))
            }
            LibCategory::Animations => s.contains("/animations/"),
            LibCategory::Particles => false,
        }
    }

    pub(crate) fn draw_sources_tab(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui_kit::centered_column(ui, size::CONTENT_MAX, |ui| {
                self.draw_clone_section(ui, busy);
                ui.add_space(space::LG);
                self.draw_tools_guide(ui, false);
                ui.add_space(space::LG);
                self.draw_user_folders_section(ui);
            });
        });
    }

    /// Sources → VPK clone status and clone / sync / delete actions.
    fn draw_clone_section(&mut self, ui: &mut egui::Ui, busy: bool) {
        let title = self.i18n.t("src_clone_title");
        Section::new("viewer_src_clone", &title).icon(Icon::DeployedCode).show(ui, |ui| {
            // VPK clone status (read-only info; the clone is the only source).
            ui_kit::property_row(ui, &self.i18n.t("src_clone_status"), |ui| {
                if self.has_clone() {
                    ui_kit::badge(ui, &self.i18n.t("sources_clone_ok"), Tone::Success);
                } else if self.has_game_data() {
                    ui_kit::badge(ui, &self.i18n.t("sources_reading_install"), Tone::Success);
                } else {
                    ui_kit::badge(ui, &self.i18n.t("sources_clone_missing"), Tone::Warning);
                }
            });
            ui_kit::property_row(ui, &self.i18n.t("src_clone_path"), |ui| {
                trunc(ui, theme::mono(&self.cfg.deadlock_vpk)).on_hover_text(&self.cfg.deadlock_vpk);
            });
            let (main_maps, total_maps) = self.cloned_map_summary();
            ui_kit::property_row(ui, &self.i18n.t("src_maps"), |ui| {
                if total_maps > 0 {
                    let preview = if main_maps.is_empty() {
                        self.i18n.tf("src_maps_count", "count", total_maps)
                    } else {
                        self.i18n
                            .t("src_maps_list")
                            .replace("{list}", &main_maps.join(", "))
                            .replace("{count}", &total_maps.to_string())
                    };
                    trunc(ui, preview.clone()).on_hover_text(preview);
                } else {
                    ui_kit::badge(ui, &self.i18n.t("sources_maps_missing"), Tone::Warning);
                }
            });
            ui.add_space(space::SM);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!busy, ui_kit::Btn::primary(self.i18n.t("sources_clone_maps")).icon(Icon::Sync))
                    .clicked()
                {
                    self.clone_deadlock_maps();
                }
                if ui
                    .add_enabled(!busy, ui_kit::Btn::secondary(self.i18n.t("sources_reclone")).icon(Icon::Refresh))
                    .clicked()
                {
                    self.clone_deadlock_vpks();
                }
                if self.mirror_dir().exists()
                    && ui
                        .add_enabled(!busy, ui_kit::Btn::danger(self.i18n.t("sources_delete_clone")).icon(Icon::Delete))
                        .clicked()
                {
                    let _ = fs::remove_dir_all(self.mirror_dir());
                    self.sync_game_source();
                    self.refresh_workspace();
                }
            });
            self.draw_inline_progress(ui);
        });
    }

    /// Sources → user-added folders with their own models / animations.
    fn draw_user_folders_section(&mut self, ui: &mut egui::Ui) {
        let title = self.i18n.t("sources_folders_heading");
        let count = self.cfg.user_folders.len().to_string();
        let remove_tip = self.i18n.t("src_folder_remove");
        let mut add = false;
        let mut remove: Option<usize> = None;
        Section::new("viewer_src_folders", &title).icon(Icon::Folder).subtitle(count).show(ui, |ui| {
            ui_kit::hint(ui, self.i18n.t("sources_folders_hint"));
            ui.add_space(space::XS);
            for (i, f) in self.cfg.user_folders.iter().enumerate() {
                let name = Path::new(f)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(f.as_str())
                    .to_string();
                ui_kit::list_row(ui, ("user_folder", i), false, |ui, hovered| {
                    ui.add(icons::image(ui.ctx(), Icon::Folder, size::ICON, theme::TEXT_MUTED()));
                    row_split(
                        ui,
                        |ui| {
                            ui.label(theme::strong(&name));
                            trunc(ui, theme::caption(f)).on_hover_text(f);
                        },
                        |ui| {
                            if hovered && ui_kit::icon_button_sm(ui, Icon::Delete, &remove_tip).clicked() {
                                remove = Some(i);
                            }
                        },
                    );
                });
            }
            ui.add_space(space::SM);
            add = ui
                .add(ui_kit::Btn::secondary(self.i18n.t("sources_add_folder")).icon(Icon::Add))
                .clicked();
        });
        if add {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                let s = folder.display().to_string();
                if !self.cfg.user_folders.contains(&s) {
                    self.cfg.user_folders.push(s);
                    self.save_config();
                    self.refresh_workspace();
                }
            }
        }
        if let Some(i) = remove {
            self.cfg.user_folders.remove(i);
            self.save_config();
            self.refresh_workspace();
        }
    }

    /// Viewer page: sub-tabs + the selected tab.
    pub(crate) fn draw_viewer_workspace(&mut self, ui: &mut egui::Ui, busy: bool) {
        let tabs: Vec<ui_kit::Tab<ViewerTab>> = [
            (ViewerTab::Library, Icon::ViewInAr, "tab_library"),
            (ViewerTab::BrowseVpk, Icon::DeployedCode, "tab_browse_vpk"),
            (ViewerTab::Sounds, Icon::GraphicEq, "tab_sounds"),
            (ViewerTab::Sources, Icon::Sync, "tab_sources"),
        ]
        .into_iter()
        .map(|(t, ic, k)| ui_kit::Tab::new(t, ic, self.i18n.t(k)))
        .collect();
        // The page runs edge to edge: give it the same inset as the other
        // pages and keep every child (virtualised lists included) inside it.
        let rect = ui.available_rect_before_wrap().shrink2(egui::vec2(space::MD, space::SM));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.horizontal(|ui| {
                if let Some(t) = ui_kit::compact_tabs(ui, "viewer_tabs", Some(self.viewer_tab), &tabs) {
                    self.viewer_tab = t;
                }
            });
            ui.add_space(space::SM);
            self.draw_viewer_page(ui, busy);
        });
    }
}
