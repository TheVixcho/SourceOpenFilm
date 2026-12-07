//! Classic application chrome: the top menu bar (File / Edit / Load / View /
//! Render / Settings / Help + workspace page tabs), global keyboard shortcuts,
//! the bottom status bar (progress, project, version / update, console) and the
//! small Help / confirmation windows.

use crate::*;
use app::asset_library::LibCat;

const MENU_ICON: f32 = 16.0;
const MENU_W: f32 = 260.0;

/// Workspace pages in menu / tab order: page, icon, i18n key, shortcut.
pub(crate) const PAGES: [(WorkspacePage, Icon, &str, &str); 7] = [
    (WorkspacePage::Home, Icon::Home, "page_home", "Ctrl+0"),
    (WorkspacePage::Viewer, Icon::ViewInAr, "page_viewer", "Ctrl+1"),
    (WorkspacePage::Composition, Icon::Brush, "page_composition", "Ctrl+2"),
    (WorkspacePage::Animator, Icon::Animation, "page_animator", "Ctrl+3"),
    (WorkspacePage::Editor, Icon::Movie, "page_editor", "Ctrl+4"),
    (WorkspacePage::Color, Icon::Palette, "page_color", "Ctrl+5"),
    (WorkspacePage::Export, Icon::IosShare, "page_export", "Ctrl+6"),
];

const UI_SCALES: [f32; 8] = [0.0, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5];

/// Menu entry: Material icon + label + right-aligned shortcut / check mark.
fn item(ctx: &egui::Context, icon: Icon, label: &str, hint: &str) -> egui::Button<'static> {
    let mut b = egui::Button::image_and_text(
        icons::image(ctx, icon, MENU_ICON, theme::TEXT_PRIMARY()),
        egui::RichText::new(label.to_string()),
    )
    .min_size(egui::vec2(MENU_W, 0.0));
    if !hint.is_empty() {
        b = b.shortcut_text(egui::RichText::new(hint.to_string()).color(theme::TEXT_MUTED()));
    }
    b
}

/// Toggle / radio entry: shows a check mark on the right when `on`.
fn check_item(ctx: &egui::Context, icon: Icon, label: &str, on: bool, shortcut: &str) -> egui::Button<'static> {
    let hint = match (on, shortcut.is_empty()) {
        (true, true) => "✓".to_string(),
        (true, false) => format!("✓  {shortcut}"),
        (false, _) => shortcut.to_string(),
    };
    item(ctx, icon, label, &hint)
}

fn ui_scale_label(i18n: &I18n, v: f32) -> String {
    if v <= 0.0 {
        i18n.t("set_ui_scale_auto")
    } else {
        format!("{:.0} %", v * 100.0)
    }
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

    pub(crate) fn draw_menu_bar(&mut self, ctx: &egui::Context, busy: bool) {
        egui::TopBottomPanel::top("menu_bar")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    if let Some(ref tex) = self.app_icon_tex {
                        ui.add(egui::Image::new((tex.id(), egui::vec2(18.0, 18.0))));
                    }
                    ui.label(egui::RichText::new(self.i18n.t("app_title")).strong());
                    ui.add_space(6.0);
                    self.menu_file(ui, ctx, busy);
                    self.menu_edit(ui);
                    self.menu_load(ui);
                    self.menu_view(ui, ctx);
                    self.menu_render(ui, busy);
                    self.menu_settings(ui, ctx);
                    self.menu_help(ui, ctx);
                });
            });
    }

    /// DaVinci Resolve style page switcher at the very bottom of the window.
    pub(crate) fn draw_page_switcher(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("page_switcher")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                let tabs: Vec<crate::ui_kit::Tab<WorkspacePage>> = PAGES
                    .iter()
                    .map(|(p, ic, k, _)| crate::ui_kit::Tab::new(*p, *ic, self.i18n.t(k)))
                    .collect();
                // Centre the row: measure it once, then pad on the left.
                let gap = ui.spacing().item_spacing.x;
                let row_w = crate::ui_kit::compact_tabs_width(ui, &tabs) + gap;
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - row_w) * 0.5).max(0.0));
                    // While Settings is open no page tab is highlighted; any tab leaves it.
                    let current = if self.show_settings { None } else { Some(self.page) };
                    if let Some(p) = crate::ui_kit::compact_tabs(ui, "page_tabs", current, &tabs) {
                        self.go_page(p);
                    }
                });
            });
    }

    fn menu_file(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui.menu_button(self.i18n.t("menu_file"), |ui| {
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
            ui.menu_image_text_button(
                icons::image(ctx, Icon::Update, MENU_ICON, theme::TEXT_PRIMARY()),
                self.i18n.t("menu_open_recent"),
                |ui| {
                    ui.set_min_width(MENU_W);
                    if recent.is_empty() {
                        ui.label(egui::RichText::new(self.i18n.t("menu_no_recent")).color(theme::TEXT_MUTED()));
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
                },
            );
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
            if ui.add(item(ctx, Icon::Logout, &self.i18n.t("menu_quit"), "Ctrl+Q")).clicked() {
                ui.close_menu();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
        ui.menu_button(self.i18n.t("menu_edit"), |ui| {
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
            ui.separator();
            if ui.add(item(&ctx, Icon::Settings, &self.i18n.t("menu_preferences"), "Ctrl+,")).clicked() {
                ui.close_menu();
                self.open_settings(SettingsCategory::General);
            }
        });
    }

    fn menu_load(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.menu_button(self.i18n.t("menu_load"), |ui| {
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
        ui.menu_button(self.i18n.t("menu_view"), |ui| {
            for (page, icon, key, sc) in PAGES {
                let on = !self.show_settings && self.page == page;
                if ui.add(check_item(ctx, icon, &self.i18n.t(key), on, sc)).clicked() {
                    self.go_page(page);
                    ui.close_menu();
                }
            }
            ui.separator();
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

    fn menu_render(&mut self, ui: &mut egui::Ui, busy: bool) {
        let ctx = ui.ctx().clone();
        ui.menu_button(self.i18n.t("menu_render"), |ui| {
            ui.label(egui::RichText::new(self.i18n.t("vp_render_mode")).small().color(theme::TEXT_MUTED()));
            let mut mode = self.viewport_settings.lock().unwrap().render_mode;
            let before = mode;
            for &m in RenderMode::ALL {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(MENU_W, theme::BTN_H), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 5.0, theme::BG_WIDGET_HOVER());
                }
                let icon_r = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 6.0 + MENU_ICON * 0.5, rect.center().y),
                    egui::Vec2::splat(MENU_ICON + 2.0),
                );
                render_mode_ui::paint_mode_icon(ui.painter(), icon_r, m);
                ui.painter().text(
                    egui::pos2(icon_r.right() + 8.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.i18n.t(m.label_key()),
                    theme::font_body(),
                    theme::TEXT_PRIMARY(),
                );
                if m == mode {
                    ui.painter().text(
                        egui::pos2(rect.right() - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        "✓",
                        theme::font_body(),
                        theme::ACCENT_BLUE(),
                    );
                }
                if resp.on_hover_text(self.i18n.t(m.desc_key())).clicked() {
                    mode = m;
                    ui.close_menu();
                }
            }
            if mode != before {
                self.viewport_settings.lock().unwrap().render_mode = mode;
            }
            ui.separator();
            if ui.add(item(&ctx, Icon::AspectRatio, &self.i18n.t("ed_ts_heading"), "")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Editor);
                self.editor.show_timeline = true;
                self.editor.bottom_tab = editor::EditorBottomTab::Timeline;
                self.editor.show_timeline_settings = true;
            }
            if ui.add(item(&ctx, Icon::Palette, &self.i18n.t("page_color"), "Ctrl+5")).clicked() {
                ui.close_menu();
                self.go_page(WorkspacePage::Color);
            }
            ui.separator();
            self.export_entries(ui, &ctx, busy);
        });
    }

    fn menu_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.menu_button(self.i18n.t("menu_settings"), |ui| {
            if ui.add(item(ctx, Icon::Settings, &self.i18n.t("menu_preferences"), "Ctrl+,")).clicked() {
                ui.close_menu();
                self.open_settings(SettingsCategory::General);
            }
            let missing = self.missing_tools_count();
            let tools_lbl = if missing > 0 {
                format!("{}  ({})", self.i18n.t("menu_paths_tools"), self.i18n.tf("tools_missing_badge", "count", missing))
            } else {
                self.i18n.t("menu_paths_tools")
            };
            if ui.add(item(ctx, if missing > 0 { Icon::Warning } else { Icon::Build }, &tools_lbl, "")).clicked() {
                ui.close_menu();
                self.open_settings(SettingsCategory::PathsAndTools);
            }
            ui.separator();
            let active_theme = theme::index_of(&self.cfg.theme);
            let mut chosen_theme: Option<usize> = None;
            ui.menu_image_text_button(
                icons::image(ctx, Icon::Palette, MENU_ICON, theme::TEXT_PRIMARY()),
                self.i18n.t("menu_theme"),
                |ui| {
                    for (i, def) in theme::THEMES.iter().enumerate() {
                        if ui.add(check_item(ctx, Icon::Palette, &self.i18n.t(def.name_key), i == active_theme, "")).clicked() {
                            chosen_theme = Some(i);
                            ui.close_menu();
                        }
                    }
                },
            );
            if let Some(i) = chosen_theme {
                let id = theme::id_of(i).to_string();
                if id != self.cfg.theme {
                    self.cfg.theme = id;
                    theme::apply_theme(ctx, i);
                    self.save_config();
                }
            }
            let mut chosen_lang: Option<String> = None;
            ui.menu_image_text_button(
                icons::image(ctx, Icon::Translate, MENU_ICON, theme::TEXT_PRIMARY()),
                self.i18n.t("language_label"),
                |ui| {
                    for opt in &self.i18n.available {
                        let on = opt.code == self.i18n.current_code;
                        if ui.add(check_item(ctx, Icon::Translate, &opt.label, on, "")).clicked() {
                            chosen_lang = Some(opt.code.clone());
                            ui.close_menu();
                        }
                    }
                },
            );
            if let Some(code) = chosen_lang {
                let root = self.root();
                self.i18n.set_language(&root, &code);
                self.cfg.language = code;
                self.save_config();
            }
            let mut chosen_scale: Option<f32> = None;
            ui.menu_image_text_button(
                icons::image(ctx, Icon::ZoomIn, MENU_ICON, theme::TEXT_PRIMARY()),
                self.i18n.t("set_ui_scale"),
                |ui| {
                    for v in UI_SCALES {
                        let on = (self.cfg.ui_scale - v).abs() < 0.001;
                        if ui.add(check_item(ctx, Icon::ZoomIn, &ui_scale_label(&self.i18n, v), on, "")).clicked() {
                            chosen_scale = Some(v);
                            ui.close_menu();
                        }
                    }
                },
            );
            if let Some(v) = chosen_scale {
                self.cfg.ui_scale = v;
                self.save_config();
            }
            ui.separator();
            if ui.add(item(ctx, Icon::Update, &self.i18n.t("btn_auto_update"), "")).clicked() {
                ui.close_menu();
                self.open_settings(SettingsCategory::Updates);
                self.check_for_updates();
            }
        });
    }

    fn menu_help(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.menu_button(self.i18n.t("menu_help"), |ui| {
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
            if ui.add(item(ctx, Icon::Favorite, &self.i18n.t("menu_credits"), "")).clicked() {
                self.show_credits = true;
                ui.close_menu();
            }
            if ui.add(item(ctx, Icon::Info, &self.i18n.t("menu_about"), "")).clicked() {
                self.show_about = true;
                ui.close_menu();
            }
        });
    }

    /// Bottom status bar: progress + status (left); project, console toggle,
    /// version / update and missing-tools badges (right). The console log
    /// expands above it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_status_bar(
        &mut self,
        ctx: &egui::Context,
        busy: bool,
        status: &str,
        progress: Option<f32>,
        progress_label: &str,
        logs: &[String],
        update_avail: Option<String>,
        checking_upd: bool,
    ) {
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show(ctx, |ui| {
                if self.logs_expanded || busy {
                    egui::ScrollArea::vertical()
                        .max_height(130.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in logs {
                                ui.monospace(egui::RichText::new(line).small().color(theme::TEXT_MUTED()));
                            }
                        });
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    if busy {
                        ui.spinner();
                        if let Some(p) = progress {
                            let pct = (p.clamp(0.0, 1.0) * 100.0).round() as u32;
                            let bar_text = if progress_label.is_empty() {
                                format!("{pct}%")
                            } else {
                                format!("{pct}% · {progress_label}")
                            };
                            ui.add(
                                egui::ProgressBar::new(p.clamp(0.0, 1.0))
                                    .desired_width(240.0)
                                    .text(bar_text)
                                    .animate(true),
                            );
                        }
                    }
                    ui.add(egui::Label::new(egui::RichText::new(status).color(theme::TEXT_MUTED())).truncate());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ver = egui::Button::new(
                            egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).color(theme::ACCENT_BLUE()),
                        )
                        .frame(false);
                        if ui.add(ver).on_hover_text(self.i18n.t("set_cat_patch_notes")).clicked() {
                            self.open_settings(SettingsCategory::PatchNotes);
                        }
                        if let Some(ref new_v) = update_avail {
                            let lbl = format!("{} v{}", self.i18n.t("btn_auto_update"), new_v);
                            if ui
                                .add_enabled(!checking_upd, icons::accent_button(ctx, Icon::Update, &lbl))
                                .on_hover_text(self.i18n.t("upd_toolbar_tip"))
                                .clicked()
                            {
                                self.open_settings(SettingsCategory::Updates);
                                self.check_for_updates();
                            }
                        }
                        let missing = self.missing_tools_count();
                        if missing > 0 {
                            let lbl = self.i18n.tf("tools_missing_badge", "count", missing);
                            if ui.add(icons::accent_button(ctx, Icon::Warning, &lbl)).clicked() {
                                self.open_settings(SettingsCategory::PathsAndTools);
                            }
                        }
                        ui.separator();
                        let console = format!("{} ({})", self.i18n.t("logs_toggle"), logs.len());
                        if ui.add(icons::toggle_button(ctx, self.logs_expanded, Icon::Terminal, &console)).clicked() {
                            self.logs_expanded = !self.logs_expanded;
                        }
                        ui.separator();
                        let project = self
                            .editor_project_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str())
                            .map(str::to_string)
                            .unwrap_or_else(|| self.i18n.t("status_unsaved_project"));
                        ui.label(egui::RichText::new(project).color(theme::TEXT_MUTED()));
                        ui.add(icons::image(ctx, Icon::Article, 14.0, theme::TEXT_MUTED()));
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
