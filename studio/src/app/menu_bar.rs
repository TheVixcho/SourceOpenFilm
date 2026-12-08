//! Application chrome: the top app bar (logo, main menu, page tabs, project,
//! Export and Settings), global keyboard shortcuts, the slim bottom status bar
//! (jobs, status, console) and the small Help / confirmation windows.

use crate::*;
use app::asset_library::LibCat;
use theme::{size, space};

const MENU_ICON: f32 = size::ICON;
const MENU_W: f32 = 268.0;

/// Workspace pages in tab order: page, icon, i18n key, shortcut.
pub(crate) const PAGES: [(WorkspacePage, Icon, &str, &str); 7] = [
    (WorkspacePage::Home, Icon::Home, "page_home", "Ctrl+0"),
    (WorkspacePage::Viewer, Icon::ViewInAr, "page_viewer", "Ctrl+1"),
    (WorkspacePage::Composition, Icon::Brush, "page_composition", "Ctrl+2"),
    (WorkspacePage::Animator, Icon::Animation, "page_animator", "Ctrl+3"),
    (WorkspacePage::Editor, Icon::Movie, "page_editor", "Ctrl+4"),
    (WorkspacePage::Color, Icon::Palette, "page_color", "Ctrl+5"),
    (WorkspacePage::Export, Icon::IosShare, "page_export", "Ctrl+6"),
];

/// Menu entry: Material icon + label + right-aligned shortcut.
fn item(ctx: &egui::Context, icon: Icon, label: &str, hint: &str) -> egui::Button<'static> {
    item_tinted(ctx, icon, theme::TEXT_MUTED(), label, hint)
}

fn item_tinted(ctx: &egui::Context, icon: Icon, tint: egui::Color32, label: &str, hint: &str) -> egui::Button<'static> {
    let mut b = egui::Button::image_and_text(
        icons::image(ctx, icon, MENU_ICON, tint),
        egui::RichText::new(label.to_string()).color(theme::TEXT_PRIMARY()),
    )
    .frame(false)
    .min_size(egui::vec2(MENU_W, size::CONTROL_SM + 2.0));
    if !hint.is_empty() {
        b = b.shortcut_text(egui::RichText::new(hint.to_string()).font(theme::font_caption()).color(theme::TEXT_MUTED()));
    }
    b
}

/// Toggle / radio entry: the leading icon becomes an accent check mark when `on`.
fn check_item(ctx: &egui::Context, icon: Icon, label: &str, on: bool, shortcut: &str) -> egui::Button<'static> {
    if on {
        item_tinted(ctx, Icon::Check, theme::ACCENT_BLUE(), label, shortcut)
    } else {
        item(ctx, icon, label, shortcut)
    }
}

/// Submenu header with an icon.
fn submenu<R>(ui: &mut egui::Ui, icon: Icon, label: String, add: impl FnOnce(&mut egui::Ui) -> R) {
    let ctx = ui.ctx().clone();
    ui.menu_image_text_button(icons::image(&ctx, icon, MENU_ICON, theme::TEXT_MUTED()), label, |ui| {
        ui.set_min_width(MENU_W);
        add(ui);
    });
}

impl StudioApp {
    fn go_page(&mut self, page: WorkspacePage) {
        self.page = page;
        self.show_settings = false;
    }

    fn open_settings(&mut self, cat: SettingsCategory) {
        self.show_settings = true;
        self.settings_cat = cat;
    }

    /// Editor + Library tool on a given category (File → Load → …).
    fn open_library(&mut self, cat: LibCat) {
        self.go_page(WorkspacePage::Editor);
        self.editor.sub_tab = editor::EditorSubTab::Library;
        self.editor.tool_panel_open = true;
        self.library.cat = cat;
    }

    fn toggle_fullscreen(ctx: &egui::Context) {
        let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
    }

    fn delete_editor_selection(&mut self) {
        let ed = &mut self.editor;
        if ed.selected_fx.is_some() {
            ed.delete_selected_fx();
        } else if ed.selected_key.is_some() {
            ed.delete_selected_key();
        } else if let Some(sel) = ed.selected_clip_idx {
            ed.delete_clip(sel);
        }
    }

    /// Ctrl+N/O/S/Shift+S/Q, Ctrl+1…6 (pages), Ctrl+, (preferences), F1, F5, F11.
    pub(crate) fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let consume = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if consume(KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) {
            self.go_page(WorkspacePage::Editor);
            self.save_editor_project();
        }
        if consume(cmd(Key::S)) {
            self.save_editor_project_quick();
        }
        if consume(cmd(Key::O)) {
            self.go_page(WorkspacePage::Editor);
            self.load_editor_project();
        }
        if consume(cmd(Key::N)) {
            self.confirm_new_project = true;
        }
        if consume(cmd(Key::Q)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if consume(cmd(Key::Comma)) {
            self.open_settings(SettingsCategory::General);
        }
        if consume(KeyboardShortcut::new(Modifiers::COMMAND, Key::Num0)) {
            self.go_page(WorkspacePage::Home);
        }
        for (i, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6].into_iter().enumerate() {
            if consume(cmd(key)) {
                self.go_page(PAGES[i + 1].0);
            }
        }
        if consume(KeyboardShortcut::new(Modifiers::NONE, Key::F11)) {
            Self::toggle_fullscreen(ctx);
        }
        if consume(KeyboardShortcut::new(Modifiers::NONE, Key::F1)) {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if consume(KeyboardShortcut::new(Modifiers::NONE, Key::F5)) {
            let root = self.root();
            self.i18n.scan_languages(&root);
            self.refresh_workspace();
        }
    }

    /// Top app bar: logo + main menu (left), page tabs (centre), project,
    /// alerts, Export and Settings (right).
    pub(crate) fn draw_menu_bar(&mut self, ctx: &egui::Context, busy: bool) {
        egui::TopBottomPanel::top("app_bar")
            .exact_height(size::APP_BAR)
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(space::MD, 0.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                let bar = ui.max_rect();
                // Left cluster.
                let left = ui
                    .scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(bar)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            let menu_icon = icons::image(ctx, Icon::Menu, size::ICON_MD, theme::TEXT_PRIMARY());
                            ui.menu_image_button(menu_icon, |ui| {
                                ui.set_min_width(MENU_W);
                                self.main_menu(ui, ctx, busy);
                            })
                            .response
                            .on_hover_text(self.i18n.t("menu_main"));
                            ui.add_space(space::XS);
                            let logo = if let Some(ref tex) = self.app_icon_tex {
                                ui.add(
                                    egui::Image::new((tex.id(), egui::vec2(size::ICON_LG, size::ICON_LG)))
                                        .sense(egui::Sense::click()),
                                )
                            } else {
                                ui.add(icons::image(ctx, Icon::Movie, size::ICON_LG, theme::ACCENT_BLUE()).sense(egui::Sense::click()))
                            };
                            let brand = ui.add(
                                egui::Label::new(theme::strong(self.i18n.t("app_title"))).sense(egui::Sense::click()),
                            );
                            if logo.clicked() || brand.clicked() {
                                self.go_page(WorkspacePage::Home);
                            }
                            ui.min_rect().right()
                        },
                    )
                    .inner;

                // Right cluster (measured first so the tabs can centre in the gap).
                let right = ui
                    .scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(bar)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = space::XS;
                            if ui_kit::icon_toggle(ui, Icon::Settings, self.show_settings, &self.i18n.t("menu_preferences"))
                                .clicked()
                            {
                                if self.show_settings {
                                    self.show_settings = false;
                                } else {
                                    self.open_settings(SettingsCategory::General);
                                }
                            }
                            if self.page != WorkspacePage::Export || self.show_settings {
                                let b = ui_kit::Btn::primary(self.i18n.t("page_export"))
                                    .icon(Icon::IosShare)
                                    .shortcut("Ctrl+6");
                                if ui.add(b).clicked() {
                                    self.go_page(WorkspacePage::Export);
                                }
                            }
                            ui_kit::toolbar_divider(ui);
                            let missing = self.missing_tools_count();
                            if missing > 0 {
                                let tip = self.i18n.tf("tools_missing_badge", "count", missing);
                                let b = ui_kit::Btn::icon_only(ui_kit::Variant::Ghost, Icon::Warning).tooltip(tip);
                                if ui.add(b).clicked() {
                                    self.open_settings(SettingsCategory::PathsAndTools);
                                }
                            }
                            let update = {
                                let g = self.state.lock().unwrap();
                                g.update_check.as_ref().filter(|u| u.update_available).map(|u| u.latest_version.clone())
                            };
                            if let Some(v) = update {
                                let b = ui_kit::Btn::accent(format!("v{v}"))
                                    .icon(Icon::Update)
                                    .small()
                                    .tooltip(self.i18n.t("upd_toolbar_tip"));
                                if ui.add(b).clicked() {
                                    self.open_settings(SettingsCategory::Updates);
                                    self.check_for_updates();
                                }
                            }
                            // Project name (saved state).
                            let (name, saved) = match self.editor_project_path.as_ref().and_then(|p| p.file_name()).and_then(|s| s.to_str()) {
                                Some(n) => (n.trim_end_matches(".sofedit.json").to_string(), true),
                                None => (self.i18n.t("status_unsaved_project"), false),
                            };
                            let tip = self
                                .editor_project_path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| self.i18n.t("status_unsaved_project"));
                            ui.label(theme::muted(name)).on_hover_text(tip);
                            ui.add(icons::image(
                                ctx,
                                if saved { Icon::Article } else { Icon::NoteAdd },
                                size::ICON,
                                theme::TEXT_MUTED(),
                            ));
                            ui.min_rect().left()
                        },
                    )
                    .inner;

                // Centre: page tabs.
                let tabs: Vec<ui_kit::Tab<WorkspacePage>> = PAGES
                    .iter()
                    .skip(1) // Home is the logo
                    .map(|(p, ic, k, _)| ui_kit::Tab::new(*p, *ic, self.i18n.t(k)))
                    .collect();
                let gap = space::LG;
                let avail = egui::Rect::from_min_max(
                    egui::pos2(left + gap, bar.top()),
                    egui::pos2((right - gap).max(left + gap + 1.0), bar.bottom()),
                );
                let want = ui_kit::compact_tabs_width(ui, &tabs).min(avail.width());
                // Prefer the true window centre; slide when a side cluster is in the way.
                let mut x0 = bar.center().x - want * 0.5;
                x0 = x0.clamp(avail.left(), (avail.right() - want).max(avail.left()));
                let tabs_rect = egui::Rect::from_min_max(egui::pos2(x0, bar.top()), egui::pos2(avail.right(), bar.bottom()));
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(tabs_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        let current = if self.show_settings { None } else { Some(self.page) };
                        if let Some(p) = ui_kit::compact_tabs(ui, "page_tabs", current, &tabs) {
                            self.go_page(p);
                        }
                    },
                );
            });
    }

    /// Main menu (the ☰ button): File, Edit, Load, View, Help, Quit.
    fn main_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        self.menu_file(ui, ctx, busy);
        self.menu_edit(ui);
        self.menu_load(ui);
        self.menu_view(ui, ctx);
        self.menu_help(ui, ctx);
        ui.separator();
        if ui.add(item(ctx, Icon::Settings, &self.i18n.t("menu_preferences"), "Ctrl+,")).clicked() {
            ui.close_menu();
            self.open_settings(SettingsCategory::General);
        }
        if ui.add(item(ctx, Icon::Logout, &self.i18n.t("menu_quit"), "Ctrl+Q")).clicked() {
            ui.close_menu();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn menu_file(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        submenu(ui, Icon::Article, self.i18n.t("menu_file"), |ui| {
            if ui.add(item(ctx, Icon::NoteAdd, &self.i18n.t("menu_new_project"), "Ctrl+N")).clicked() {
                self.confirm_new_project = true;
                ui.close_menu();
            }
            if ui.add(item(ctx, Icon::FolderOpen, &self.i18n.t("menu_open_project"), "Ctrl+O")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.load_editor_project();
            }
            let recent = self.recent_editor_projects(8);
            submenu(ui, Icon::History, self.i18n.t("menu_open_recent"), |ui| {
                    if recent.is_empty() {
                        ui.label(theme::muted(self.i18n.t("menu_no_recent")));
                    }
                    for p in recent {
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("?").to_string();
                        if ui
                            .add(item(ctx, Icon::Article, &name, ""))
                            .on_hover_text(p.display().to_string())
                            .clicked()
                        {
                            ui.close_menu();
                            self.go_page(WorkspacePage::Editor);
                            if self.load_editor_project_from_path(&p) {
                                self.editor_project_path = Some(p);
                            }
                        }
                    }
            });
            ui.separator();
            if ui.add(item(ctx, Icon::Save, &self.i18n.t("menu_save"), "Ctrl+S")).clicked() {
                ui.close_menu();
                self.save_editor_project_quick();
            }
            if ui.add(item(ctx, Icon::SaveAs, &self.i18n.t("menu_save_as"), "Ctrl+Shift+S")).clicked() {
                ui.close_menu();
                self.save_editor_project();
            }
            ui.separator();
            if ui.add(item(ctx, Icon::UploadFile, &self.i18n.t("menu_import_anim"), "")).clicked() {
                ui.close_menu();
                self.handle_editor_action(EditorAction::ImportCustomAnim);
            }
            if ui.add(item(ctx, Icon::AutoAwesome, &self.i18n.t("menu_import_vfx"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.handle_editor_action(EditorAction::ImportCustomVfx);
            }
            ui.separator();
            self.export_entries(ui, ctx, busy);
            ui.separator();
            if ui.add(item(ctx, Icon::FolderOpen, &self.i18n.t("btn_open_folder"), "")).clicked() {
                ui.close_menu();
                let root = self.root();
                self.open_with_system(&root);
            }
        });
    }

    /// Bake to Blender / render MP4 / Export page entries (File and Render menus).
    fn export_entries(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        let can_bake = self.selected_scene.is_some() && !busy;
        if ui
            .add_enabled(can_bake, item(ctx, Icon::OpenInNew, &self.i18n.t("ed_btn_bake_open"), ""))
            .on_disabled_hover_text(self.i18n.t("ed_no_scene"))
            .clicked()
        {
            ui.close_menu();
            self.handle_editor_action(EditorAction::BakeAndOpenBlender);
        }
        if ui
            .add_enabled(can_bake, item(ctx, Icon::Movie, &self.i18n.t("ed_btn_bake_render"), ""))
            .on_disabled_hover_text(self.i18n.t("ed_no_scene"))
            .clicked()
        {
            ui.close_menu();
            self.handle_editor_action(EditorAction::BakeAndRenderMp4);
        }
        if ui.add(item(ctx, Icon::IosShare, &self.i18n.t("menu_export_page"), "Ctrl+6")).clicked() {
            ui.close_menu();
            self.go_page(WorkspacePage::Export);
        }
    }

    fn menu_edit(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        submenu(ui, Icon::Edit, self.i18n.t("menu_edit"), |ui| {
            let f_int = self.editor.current_frame.round() as i32;
            let can_split = self.editor.splittable_clip_at(f_int).is_some();
            if ui.add_enabled(can_split, item(&ctx, Icon::ContentCut, &self.i18n.t("ed_split_clip"), "S")).clicked() {
                self.editor.split_clip_at_playhead();
                ui.close_menu();
            }
            let sel_clip = self.editor.selected_clip_idx.filter(|&i| i < self.editor.clips.len());
            if ui
                .add_enabled(sel_clip.is_some(), item(&ctx, Icon::ContentCopy, &self.i18n.t("ed_duplicate_clip"), ""))
                .clicked()
            {
                if let Some(i) = sel_clip {
                    self.editor.duplicate_clip(i);
                }
                ui.close_menu();
            }
            let has_sel = self.editor.selected_fx.is_some() || self.editor.selected_key.is_some() || sel_clip.is_some();
            if ui.add_enabled(has_sel, item(&ctx, Icon::Delete, &self.i18n.t("menu_delete_sel"), "Supr")).clicked() {
                self.delete_editor_selection();
                ui.close_menu();
            }
            ui.separator();
            if ui.add(item(&ctx, Icon::Key, &self.i18n.t("ed_xform_key_btn"), "K")).clicked() {
                self.editor.key_active_transform();
                ui.close_menu();
            }
            ui.separator();
            if ui.add(item(&ctx, Icon::PersonAdd, &self.i18n.t("ed_channel_add"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.handle_editor_action(EditorAction::AddChannel);
            }
            let act = self.editor.active_channel;
            if ui.add(item(&ctx, Icon::CenterFocusStrong, &self.i18n.t("tl_ch_focus"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.handle_editor_action(EditorAction::FocusChannel(act));
            }
            let can_remove = self.editor.channels.len() > 1;
            if ui.add_enabled(can_remove, item(&ctx, Icon::Delete, &self.i18n.t("tl_ch_remove"), "")).clicked() {
                ui.close_menu();
                self.handle_editor_action(EditorAction::RemoveChannel(act));
            }
        });
    }

    fn menu_load(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        submenu(ui, Icon::Download, self.i18n.t("menu_load"), |ui| {
            for (icon, key, cat) in [
                (Icon::Landscape, "menu_load_map", LibCat::Backgrounds),
                (Icon::PersonAdd, "menu_load_character", LibCat::Characters),
                (Icon::Category, "menu_load_prop", LibCat::Props),
                (Icon::AutoAwesome, "menu_load_vfx", LibCat::Vfx),
            ] {
                if ui.add(item(&ctx, icon, &self.i18n.t(key), "")).clicked() {
                    ui.close_menu();
                    self.open_library(cat);
                }
            }
            if ui.add(item(&ctx, Icon::Animation, &self.i18n.t("menu_load_anim"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.editor.show_timeline = true;
                self.editor.bottom_tab = editor::EditorBottomTab::Animations;
            }
            ui.separator();
            if ui.add(item(&ctx, Icon::DeployedCode, &self.i18n.t("menu_browse_vpk"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Viewer);
                self.viewer_tab = ViewerTab::BrowseVpk;
            }
            if ui.add(item(&ctx, Icon::Download, &self.i18n.t("pt_load_vpk"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.editor.sub_tab = editor::EditorSubTab::Effects;
                self.editor.tool_panel_open = true;
                self.handle_editor_action(EditorAction::LoadVpkParticleList);
            }
            if ui.add(item(&ctx, Icon::Sync, &self.i18n.t("tab_sources"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Viewer);
                self.viewer_tab = ViewerTab::Sources;
            }
            ui.separator();
            if ui.add(item(&ctx, Icon::Refresh, &self.i18n.t("btn_refresh"), "F5")).clicked() {
                ui.close_menu();
                let root = self.root();
                self.i18n.scan_languages(&root);
                self.refresh_workspace();
            }
        });
    }

    fn menu_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        submenu(ui, Icon::Visibility, self.i18n.t("menu_view"), |ui| {
            let in_editor = self.page == WorkspacePage::Editor && !self.show_settings;
            if ui
                .add_enabled(
                    in_editor,
                    check_item(ctx, Icon::LeftPanelOpen, &self.i18n.t("menu_tool_panel"), self.editor.tool_panel_open, ""),
                )
                .clicked()
            {
                self.editor.tool_panel_open = !self.editor.tool_panel_open;
            }
            if ui
                .add_enabled(
                    in_editor,
                    check_item(ctx, Icon::DockToBottom, &self.i18n.t("menu_timeline"), self.editor.show_timeline, ""),
                )
                .clicked()
            {
                self.editor.show_timeline = !self.editor.show_timeline;
            }
            if ui
                .add(check_item(ctx, Icon::Terminal, &self.i18n.t("logs_toggle"), self.logs_expanded, ""))
                .clicked()
            {
                self.logs_expanded = !self.logs_expanded;
            }
            ui.separator();
            if ui.add(item(ctx, Icon::Fullscreen, &self.i18n.t("menu_fullscreen"), "F11")).clicked() {
                ui.close_menu();
                Self::toggle_fullscreen(ctx);
            }
        });
    }

    fn menu_help(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        submenu(ui, Icon::Help, self.i18n.t("menu_help"), |ui| {
            if ui.add(item(ctx, Icon::Keyboard, &self.i18n.t("menu_shortcuts"), "F1")).clicked() {
                self.show_shortcuts = true;
                ui.close_menu();
            }
            if ui.add(item(ctx, Icon::NewReleases, &self.i18n.t("set_cat_patch_notes"), "")).clicked() {
                ui.close_menu();
                self.open_settings(SettingsCategory::PatchNotes);
            }
            ui.separator();
            if ui
                .add(item(ctx, Icon::Forum, &self.i18n.t("btn_help_discord"), ""))
                .on_hover_text(self.i18n.t("btn_help_discord_tip"))
                .clicked()
            {
                ui.close_menu();
                ctx.open_url(egui::OpenUrl::new_tab("https://discord.gg/AxJJRSh23z"));
            }
            if ui
                .add(item(ctx, Icon::Favorite, &self.i18n.t("btn_donate"), ""))
                .on_hover_text(self.i18n.t("btn_donate_tip"))
                .clicked()
            {
                ui.close_menu();
                ctx.open_url(egui::OpenUrl::new_tab("https://ko-fi.com/vixcho"));
            }
            ui.separator();
            if ui.add(item(ctx, Icon::Groups, &self.i18n.t("menu_credits"), "")).clicked() {
                self.show_credits = true;
                ui.close_menu();
            }
            if ui.add(item(ctx, Icon::Info, &self.i18n.t("menu_about"), "")).clicked() {
                self.show_about = true;
                ui.close_menu();
            }
        });
    }

    /// Slim bottom status bar: job progress + status (left); console toggle
    /// and version (right). The console log opens above it as a drawer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_status_bar(
        &mut self,
        ctx: &egui::Context,
        busy: bool,
        status: &str,
        progress: Option<f32>,
        progress_label: &str,
        logs: &[String],
        _update_avail: Option<String>,
        _checking_upd: bool,
    ) {
        if self.logs_expanded {
            egui::TopBottomPanel::bottom("console_drawer")
                .resizable(true)
                .default_height(180.0)
                .height_range(90.0..=420.0)
                .frame(
                    egui::Frame::none()
                        .fill(theme::BG_INPUT())
                        .inner_margin(egui::Margin::symmetric(space::MD, space::SM))
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(icons::image(ctx, Icon::Terminal, size::ICON, theme::TEXT_MUTED()));
                        ui.label(theme::strong(self.i18n.t("logs_toggle")));
                        ui_kit::badge(ui, &logs.len().to_string(), ui_kit::Tone::Neutral);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_kit::icon_button_sm(ui, Icon::Close, &self.i18n.t("btn_close")).clicked() {
                                self.logs_expanded = false;
                            }
                        });
                    });
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in logs {
                                ui.label(egui::RichText::new(line).font(theme::font_mono_compact()).color(theme::TEXT_MUTED()));
                            }
                        });
                });
        }
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(size::STATUS_BAR)
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(space::MD, 0.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = space::SM;
                    if busy {
                        ui.add(egui::Spinner::new().size(size::ICON - 2.0).color(theme::ACCENT_BLUE()));
                        if let Some(p) = progress {
                            let pct = (p.clamp(0.0, 1.0) * 100.0).round() as u32;
                            ui.add(
                                egui::ProgressBar::new(p.clamp(0.0, 1.0))
                                    .desired_width(160.0)
                                    .desired_height(6.0)
                                    .fill(theme::ACCENT_BLUE())
                                    .rounding(theme::radius::PILL),
                            );
                            let lbl = if progress_label.is_empty() {
                                format!("{pct}%")
                            } else {
                                format!("{pct}% · {progress_label}")
                            };
                            ui.label(egui::RichText::new(lbl).font(theme::font_caption()).color(theme::TEXT_PRIMARY()));
                        }
                    } else {
                        ui_kit::status_dot(ui, ui_kit::Tone::Success);
                    }
                    ui.add(egui::Label::new(egui::RichText::new(status).font(theme::font_caption()).color(theme::TEXT_MUTED())).truncate());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = space::XS;
                        let ver = egui::Label::new(
                            egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .font(theme::font_caption())
                                .color(theme::TEXT_MUTED()),
                        )
                        .sense(egui::Sense::click());
                        if ui.add(ver).on_hover_text(self.i18n.t("set_cat_patch_notes")).clicked() {
                            self.open_settings(SettingsCategory::PatchNotes);
                        }
                        ui_kit::toolbar_divider(ui);
                        let console = format!("{} ({})", self.i18n.t("logs_toggle"), logs.len());
                        let b = ui_kit::Btn::ghost(console)
                            .icon(Icon::Terminal)
                            .small()
                            .selected(self.logs_expanded);
                        if ui.add(b).clicked() {
                            self.logs_expanded = !self.logs_expanded;
                        }
                    });
                });
            });
    }

    /// Help / confirmation windows (drawn every frame, shown when flagged).
    pub(crate) fn draw_app_windows(&mut self, ctx: &egui::Context) {
        if self.confirm_new_project {
            let mut open = true;
            let mut decision: Option<u8> = None; // 0 = save + new, 1 = new, 2 = cancel
            egui::Window::new(self.i18n.t("menu_new_project"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(self.i18n.t("new_project_confirm"));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(icons::primary_button(ctx, Icon::Save, &self.i18n.t("new_project_save_first"))).clicked() {
                            decision = Some(0);
                        }
                        if ui.add(icons::button(ctx, Icon::NoteAdd, &self.i18n.t("new_project_discard"))).clicked() {
                            decision = Some(1);
                        }
                        if ui.add(icons::button(ctx, Icon::Close, &self.i18n.t("btn_cancel"))).clicked() {
                            decision = Some(2);
                        }
                    });
                });
            match decision {
                Some(0) => {
                    self.save_editor_project_quick();
                    self.go_page(WorkspacePage::Editor);
                    self.new_editor_project();
                    self.confirm_new_project = false;
                }
                Some(1) => {
                    self.go_page(WorkspacePage::Editor);
                    self.new_editor_project();
                    self.confirm_new_project = false;
                }
                Some(_) => self.confirm_new_project = false,
                None if !open => self.confirm_new_project = false,
                None => {}
            }
        }

        if self.show_shortcuts {
            let mut open = true;
            egui::Window::new(self.i18n.t("menu_shortcuts"))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcuts_grid").num_columns(2).spacing([24.0, 6.0]).striped(true).show(ui, |ui| {
                        for (keys, key) in [
                            ("Ctrl+N", "menu_new_project"),
                            ("Ctrl+O", "menu_open_project"),
                            ("Ctrl+S", "menu_save"),
                            ("Ctrl+Shift+S", "menu_save_as"),
                            ("Ctrl+0 … Ctrl+6", "sc_pages"),
                            ("Ctrl+,", "menu_preferences"),
                            ("F5", "btn_refresh"),
                            ("F11", "menu_fullscreen"),
                            ("Espacio / Space", "sc_play_pause"),
                            ("← / →  (Shift ×10)", "sc_step"),
                            ("Inicio / Fin · Home / End", "sc_first_last"),
                            ("S · Ctrl+B", "ed_split_clip"),
                            ("K", "ed_xform_key_btn"),
                            ("Supr / Del", "menu_delete_sel"),
                            ("Ctrl + rueda / wheel", "sc_time_zoom"),
                            ("Shift + rueda / wheel", "sc_time_pan"),
                            ("Ctrl + rueda sobre nombres", "sc_track_height"),
                            ("WASD + clic izq.", "sc_fly"),
                        ] {
                            ui.label(egui::RichText::new(keys).monospace().color(theme::ACCENT_BLUE()));
                            ui.label(self.i18n.t(key));
                            ui.end_row();
                        }
                    });
                });
            self.show_shortcuts = open;
        }

        if self.show_about {
            let mut open = true;
            egui::Window::new(self.i18n.t("menu_about"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(ref tex) = self.app_icon_tex {
                            ui.add(egui::Image::new((tex.id(), egui::vec2(48.0, 48.0))));
                        }
                        ui.vertical(|ui| {
                            ui.heading(self.i18n.t("app_title"));
                            ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).color(theme::ACCENT_BLUE()));
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(self.i18n.t("about_text"));
                    ui.label(egui::RichText::new(self.i18n.t("about_icons")).small().color(theme::TEXT_MUTED()));
                    ui.add_space(6.0);
                    if ui.add(icons::button(ctx, Icon::Favorite, &self.i18n.t("menu_credits"))).clicked() {
                        self.show_credits = true;
                    }
                });
            self.show_about = open;
        }

        if self.show_credits {
            let mut open = true;
            egui::Window::new(self.i18n.t("menu_credits"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    // (name, role i18n key, licence, url)
                    for (name, role, license, url) in [
                        ("TheVixcho", "credit_vixcho", "GPL-3.0-or-later", "https://github.com/TheVixcho/SourceOpenFilm"),
                        ("deadlockrigs · Sirsyorrz", "credit_deadlockrigs", "GPL-3.0-or-later", "https://github.com/Sirsyorrz/deadlockrigs"),
                        ("Source 2 Viewer (ValveResourceFormat)", "credit_s2v", "MIT", "https://valveresourceformat.github.io/"),
                        ("Blender", "credit_blender", "GPL", "https://www.blender.org/"),
                        ("FFmpeg", "credit_ffmpeg", "LGPL / GPL", "https://ffmpeg.org/"),
                        ("Google Material Symbols", "credit_icons", "Apache-2.0", "https://fonts.google.com/icons"),
                        ("egui / eframe", "credit_egui", "MIT / Apache-2.0", "https://github.com/emilk/egui"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.hyperlink_to(egui::RichText::new(name).strong(), url);
                            ui.label(egui::RichText::new(license).small().color(theme::TEXT_MUTED()));
                        });
                        ui.label(egui::RichText::new(self.i18n.t(role)).color(theme::TEXT_MUTED()));
                        ui.add_space(6.0);
                    }
                    ui.separator();
                    ui.label(egui::RichText::new(self.i18n.t("credit_valve")).small().color(theme::TEXT_MUTED()));
                });
            self.show_credits = open;
        }
    }
}
