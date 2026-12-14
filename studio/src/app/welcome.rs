//! Home page (default landing page): hero title, the main project actions,
//! recent projects and the first-time setup checklist (external tools + the
//! safe copy of the game files). The checklist comes first, opened, while
//! something is missing; once everything is ready it folds away at the bottom.

use crate::app::settings_ui::widgets::{self, Check};
use crate::*;
use theme::{size, space};
use ui_kit::{Btn, Section, Tone};

/// Recent projects listed on Home.
const RECENT_MAX: usize = 8;

impl StudioApp {
    /// Fill every tool path with the best guess (PATH lookup, then default locations).
    fn autodetect_tools(&mut self) {
        let root = self.root();
        self.cfg.blender = default_tool_binary("blender");
        self.cfg.ffmpeg = default_tool_binary("ffmpeg");
        let on_path = check_tool_status("Source2Viewer-CLI", &root);
        self.cfg.source2viewer_cli = if on_path.is_ready() {
            on_path.display_path()
        } else {
            default_source2viewer_path(&root).display().to_string()
        };
        // What the program installed itself wins over a guess.
        self.adopt_bundled_tools(&[]);
        self.save_config();
    }

    fn home_go(&mut self, page: WorkspacePage) {
        self.page = page;
        self.show_settings = false;
    }

    pub(crate) fn draw_welcome(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, busy: bool) {
        let root = self.root();
        let missing = self.missing_tools_count();
        let setup_done = missing == 0 && self.has_game_data();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(space::XL, space::XXL))
                .show(ui, |ui| {
                    ui_kit::centered_column(ui, size::CONTENT_MAX, |ui| {
                        self.home_hero(ui);
                        ui.add_space(space::XXL);
                        if setup_done {
                            self.home_recent(ui);
                            ui.add_space(space::XL);
                            self.home_setup(ui, &root, busy, missing, true);
                        } else {
                            self.home_setup(ui, &root, busy, missing, false);
                            ui.add_space(space::XL);
                            self.home_recent(ui);
                        }
                    });
                });
        });
    }

    /// Title, subtitle and the main actions.
    fn home_hero(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(ref tex) = self.app_icon_tex {
                ui.add(egui::Image::new((tex.id(), egui::vec2(size::ICON_XL, size::ICON_XL))));
                ui.add_space(space::SM);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::XXS;
                ui.label(egui::RichText::new(self.i18n.t("wel_title")).font(theme::font_display()).color(theme::TEXT_PRIMARY()));
                ui.add(egui::Label::new(theme::muted(self.i18n.t("wel_subtitle"))).wrap());
            });
        });
        ui.add_space(space::XL);
        ui.horizontal_wrapped(|ui| {
            let new = Btn::primary(self.i18n.t("menu_new_project")).icon(Icon::NoteAdd).shortcut("Ctrl+N");
            if ui.add(new).clicked() {
                self.confirm_new_project = true;
            }
            let open = Btn::secondary(self.i18n.t("menu_open_project")).icon(Icon::FolderOpen).shortcut("Ctrl+O");
            if ui.add(open).clicked() {
                self.home_go(WorkspacePage::Editor);
                self.load_editor_project();
            }
            let start = Btn::ghost(self.i18n.t("wel_start")).trailing_icon(Icon::ArrowForward);
            if ui.add(start).clicked() {
                self.home_go(WorkspacePage::Viewer);
            }
        });
    }

    /// Recent projects (same list as File → Open recent).
    fn home_recent(&mut self, ui: &mut egui::Ui) {
        let recent = self.recent_editor_projects(RECENT_MAX);
        ui_kit::section_header(ui, Some(Icon::History), &self.i18n.t("menu_open_recent"));
        ui_kit::divider(ui);
        ui.add_space(space::XS);
        if recent.is_empty() {
            ui_kit::empty_state(ui, Icon::History, &self.i18n.t("menu_no_recent"), &self.i18n.t("wel_recent_empty"));
            return;
        }
        let open_lbl = self.i18n.t("wel_open");
        let mut picked: Option<PathBuf> = None;
        for p in recent {
            let file = p.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            let name = file.trim_end_matches(".json").trim_end_matches(".sofedit").to_string();
            let current = self.editor_project_path.as_ref() == Some(&p);
            let row = ui_kit::list_row(ui, ("home_recent", &file), current, |ui, hovered| {
                ui.add(icons::image(ui.ctx(), Icon::Article, size::ICON, theme::TEXT_MUTED()));
                ui.label(theme::strong(&name));
                ui.add(egui::Label::new(theme::caption(&file)).truncate());
                if hovered {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(theme::caption(&open_lbl));
                        ui.add(icons::image(ui.ctx(), Icon::ArrowForward, size::ICON, theme::ACCENT_BLUE()));
                    });
                }
            });
            if row.on_hover_text(p.display().to_string()).clicked() {
                picked = Some(p);
            }
        }
        if let Some(p) = picked {
            self.home_go(WorkspacePage::Editor);
            if self.load_editor_project_from_path(&p) {
                self.editor_project_path = Some(p);
            }
        }
    }

    /// Setup checklist: tools + game copy. `done` folds it into a collapsed section.
    fn home_setup(&mut self, ui: &mut egui::Ui, root: &Path, busy: bool, missing: usize, done: bool) {
        let title = self.i18n.t("wel_setup_heading");
        let section = Section::new("home_setup", &title).icon(Icon::Build).default_open(!done);
        let section = if done { section.subtitle(self.i18n.t("wel_setup_done")) } else { section };
        let mut autodetect = false;
        let autodetect_lbl = self.i18n.t("wel_autodetect");
        section.show_with_actions(
            ui,
            |ui| {
                let b = Btn::ghost(autodetect_lbl).icon(Icon::AutoAwesome).size(ui_kit::BtnSize::Sm);
                if ui.add(b).clicked() {
                    autodetect = true;
                }
            },
            |ui| {
                if !done {
                    ui_kit::hint(ui, self.i18n.t("wel_setup_hint"));
                    ui.add_space(space::XS);
                }
                let statuses = [
                    check_tool_status(&self.cfg.blender, root),
                    check_tool_status(&self.cfg.source2viewer_cli, root),
                    check_tool_status(&self.cfg.ffmpeg, root),
                ];
                let tools = [
                    ("blender", "Blender", self.i18n.t("tools_blender_role"), self.i18n.t("tools_blender_where")),
                    (
                        "s2v",
                        "Source2Viewer-CLI",
                        self.i18n.t("tools_s2v_role"),
                        self.i18n.tf("tools_s2v_where", "path", root.join("tools/source2viewer").display()),
                    ),
                    ("ffmpeg", "ffmpeg", self.i18n.t("tools_ffmpeg_role"), self.i18n.t("tools_ffmpeg_where")),
                ];
                let ctx = ui.ctx().clone();
                self.ensure_tools_checked(&ctx);
                self.draw_install_missing(ui, &ctx);
                let kinds = [Some(crate::tools::Tool::Blender), Some(crate::tools::Tool::Source2Viewer), Some(crate::tools::Tool::Ffmpeg)];
                let views = kinds.map(|t| t.map(|t| self.tool_view(t)));
                let mut tool_action = None;
                let mut changed = false;
                for (k, (id, name, role, hint)) in tools.iter().enumerate() {
                    let check_status = if k == 0 { widgets::optional_tool_status } else { widgets::tool_check_status };
                    let (tone, status, ready) = check_status(&self.i18n, &statuses[k]);
                    let check = Check { id, name, role, hint, tone, status, ready };
                    let path = match k {
                        0 => &mut self.cfg.blender,
                        1 => &mut self.cfg.source2viewer_cli,
                        _ => &mut self.cfg.ffmpeg,
                    };
                    changed |= widgets::check_row(ui, &self.i18n, &check, path, false, true, |ui| {
                        if let (Some(v), Some(t)) = (&views[k], kinds[k]) {
                            if let Some(a) = crate::app::tools_ui::draw_tool_install(ui, &self.i18n, v) {
                                tool_action = Some((t, a));
                            }
                        }
                    });
                }
                self.draw_python_row(ui, &ctx);
                if let Some((t, a)) = tool_action {
                    self.apply_tool_action(t, a, &ctx);
                }
                if changed {
                    self.save_config();
                }
                self.home_game_row(ui, busy);

                if missing > 0 {
                    ui.add_space(space::SM);
                    ui_kit::callout(ui, Tone::Warning, Icon::Warning, self.i18n.tf("wel_missing_note", "count", missing));
                }
            },
        );
        if autodetect {
            self.autodetect_tools();
        }
    }

    /// Deadlock folder (read-only source for the one-time clone) + Clone button.
    fn home_game_row(&mut self, ui: &mut egui::Ui, busy: bool) {
        let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
        let valid = dir.join("game/citadel/pak01_dir.vpk").is_file() || dir.join("citadel/pak01_dir.vpk").is_file();
        let cloned = crate::game_source::using_clone(&self.root());
        let (tone, status) = if cloned {
            (Tone::Success, self.i18n.t("wel_game_cloned"))
        } else if valid {
            // Read straight from the install (read only); a copy is optional.
            (Tone::Success, self.i18n.t("wel_game_direct"))
        } else {
            (Tone::Warning, self.i18n.t("tools_status_missing"))
        };
        let name = self.i18n.t("wel_game_title");
        let hint = self.i18n.t("wel_game_hint");
        let role = if cloned || valid { String::new() } else { self.i18n.t("wel_game_role") };
        let check = Check { id: "game", name: &name, role: &role, hint: &hint, tone, status, ready: cloned || valid };
        let mut path = self.cfg.deadlock_dir.clone();
        let changed = widgets::check_row(ui, &self.i18n, &check, &mut path, true, true, |_| {});
        if changed {
            self.cfg.deadlock_dir = path;
            self.save_config();
            self.sync_game_source();
        }
        if valid || self.has_clone() {
            ui.add_space(space::SM);
            self.draw_game_source_choice(ui, busy);
        }
    }
}
