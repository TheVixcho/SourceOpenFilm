//! Animator page, laid out like the Editor: workspace tabs (+ name and Save) on
//! top, tool rail and tool panel on the left, 3D viewport, dopesheet below, and
//! the handling of `AnimatorAction`s.

use crate::theme::{radius, size, space};
use crate::ui_kit::{Btn, BtnSize};
use crate::*;

impl StudioApp {
    /// Label shown on an Animator workspace tab: the Editor-linked workspace is
    /// named after the Editor character; every other workspace is named after
    /// the animation the user is building (falling back to a short placeholder).
    pub(crate) fn animator_tab_label(ws: &AnimatorWorkspace, i18n: &I18n) -> String {
        if ws.from_editor {
            let who = ws
                .state
                .model_glb
                .as_ref()
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if who.is_empty() {
                i18n.t("an_ws_editor")
            } else {
                format!("{}: {}", i18n.t("an_ws_editor"), who)
            }
        } else {
            let n = ws.state.anim_name.trim();
            if n.is_empty() {
                i18n.t("an_ws_untitled")
            } else {
                n.to_string()
            }
        }
    }

    /// Make sure at least one Animator workspace exists, mirroring the live
    /// `self.animator`. Called the first time the Animator page is shown so the
    /// tab strip always has the current work as its first tab.
    pub(crate) fn ensure_animator_tabs(&mut self) {
        if self.animator_tabs.is_empty() {
            self.animator_tabs.push(AnimatorWorkspace {
                state: std::mem::take(&mut self.animator),
                from_editor: false,
            });
            self.active_animator_tab = 0;
            self.load_active_animator_tab();
        }
        if self.active_animator_tab >= self.animator_tabs.len() {
            self.active_animator_tab = self.animator_tabs.len().saturating_sub(1);
        }
    }

    /// Copy the live `self.animator` back into its workspace slot (before leaving
    /// it, e.g. on a tab switch or close).
    fn park_active_animator_tab(&mut self) {
        if let Some(ws) = self.animator_tabs.get_mut(self.active_animator_tab) {
            ws.state = std::mem::take(&mut self.animator);
        }
    }

    /// Load the active workspace slot into the live `self.animator`.
    fn load_active_animator_tab(&mut self) {
        if let Some(ws) = self.animator_tabs.get_mut(self.active_animator_tab) {
            self.animator = std::mem::take(&mut ws.state);
        }
    }

    /// Switch to another Animator workspace tab, parking the current one first.
    pub(crate) fn switch_animator_tab(&mut self, index: usize) {
        if index == self.active_animator_tab || index >= self.animator_tabs.len() {
            return;
        }
        self.park_active_animator_tab();
        self.active_animator_tab = index;
        self.load_active_animator_tab();
        self.load_animator_model_into_viewport();
    }

    /// Create a brand-new blank Animator workspace and switch to it.
    pub(crate) fn new_animator_tab(&mut self) {
        self.ensure_animator_tabs();
        self.park_active_animator_tab();
        self.animator_tabs.push(AnimatorWorkspace {
            state: AnimatorState::default(),
            from_editor: false,
        });
        self.active_animator_tab = self.animator_tabs.len() - 1;
        self.load_active_animator_tab();
        self.load_animator_model_into_viewport();
    }

    /// Close an Animator workspace tab. The last remaining tab is never closed.
    pub(crate) fn close_animator_tab(&mut self, index: usize) {
        if self.animator_tabs.len() <= 1 || index >= self.animator_tabs.len() {
            return;
        }
        // Park the live state so the Vec is the single source of truth, then drop.
        self.park_active_animator_tab();
        self.animator_tabs.remove(index);
        if self.active_animator_tab >= self.animator_tabs.len() {
            self.active_animator_tab = self.animator_tabs.len() - 1;
        } else if index < self.active_animator_tab {
            self.active_animator_tab -= 1;
        }
        self.load_active_animator_tab();
        self.load_animator_model_into_viewport();
    }

    /// When entering the Animator from the Editor, make sure there is a workspace
    /// linked to the Editor's active character (creating it, or refreshing its
    /// model), and switch to it so the user edits the character already on stage.
    pub(crate) fn sync_editor_animator_tab(&mut self) {
        let Some(glb) = self.editor.active_model_glb.clone() else {
            return;
        };
        self.ensure_animator_tabs();
        self.park_active_animator_tab();
        // Reuse the existing Editor-linked workspace if there is one.
        if let Some(pos) = self.animator_tabs.iter().position(|w| w.from_editor) {
            self.animator_tabs[pos].state.model_glb = Some(glb);
            self.active_animator_tab = pos;
        } else {
            let mut st = AnimatorState::default();
            st.model_glb = Some(glb);
            self.animator_tabs.push(AnimatorWorkspace { state: st, from_editor: true });
            self.active_animator_tab = self.animator_tabs.len() - 1;
        }
        self.load_active_animator_tab();
    }

    /// Load the active Animator workspace's character into the shared viewport,
    /// focusing the face when the Facial tab is active. No-op if already loaded.
    pub(crate) fn load_animator_model_into_viewport(&mut self) {
        let in_face = self.animator.sub_tab == AnimatorSubTab::Facial;
        if let Some(glb) = self.animator.model_glb.clone() {
            let loaded = self.viewport_settings.lock().unwrap().loaded_glb.clone();
            if loaded.as_ref() != Some(&glb) {
                if in_face {
                    self.pending_face_focus_glb = Some(glb.clone());
                }
                self.request_viewport_load(glb);
            } else if in_face {
                self.focus_camera_on_face();
            }
        }
    }

    /// Workspace tab strip: one tab per open character/animation (accent
    /// underline on the active one, close button on hover), plus "+" to open a
    /// new workspace. Lets the user work on several characters at once.
    pub(crate) fn draw_animator_tab_strip(&mut self, ui: &mut egui::Ui) {
        let active = self.active_animator_tab;
        // Build labels up front so we don't borrow self while drawing.
        let labels: Vec<String> = self
            .animator_tabs
            .iter()
            .map(|w| Self::animator_tab_label(w, &self.i18n))
            .collect();
        let can_close = self.animator_tabs.len() > 1;
        let switch_tip = self.i18n.t("an_ws_switch_tip");
        let close_tip = self.i18n.t("an_ws_close_tip");
        let new_tip = self.i18n.t("an_ws_new_tip");
        let mut switch_to: Option<usize> = None;
        let mut close_tab: Option<usize> = None;
        let mut make_new = false;

        egui::ScrollArea::horizontal()
            .id_salt("an_ws_tab_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XXS;
                    ui.add(icons::image(ui.ctx(), Icon::Animation, size::ICON, theme::TEXT_MUTED()));
                    ui.add_space(space::XS);
                    for (i, label) in labels.iter().enumerate() {
                        let (resp, close) = workspace_tab(ui, i, label, i == active, can_close, &close_tip);
                        if close {
                            close_tab = Some(i);
                        } else if resp.on_hover_text(&switch_tip).clicked() {
                            switch_to = Some(i);
                        }
                    }
                    ui.add_space(space::XS);
                    if ui_kit::icon_button_sm(ui, Icon::Add, &new_tip).clicked() {
                        make_new = true;
                    }
                });
            });

        // Apply at most one action per frame (close takes priority so the index
        // math stays simple).
        if let Some(i) = close_tab {
            self.close_animator_tab(i);
        } else if make_new {
            self.new_animator_tab();
        } else if let Some(i) = switch_to {
            self.switch_animator_tab(i);
        }
    }

    /// Tool rail: same behaviour as the Editor's (clicking the open tool folds
    /// the panel). `true` = the Face tool was just opened on a loaded model.
    fn draw_animator_tool_rail(&mut self, ui: &mut egui::Ui) -> bool {
        let mut focus_face = false;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = space::XXS;
            ui.add_space(space::XS);
            for (tool, icon, key) in ANIMATOR_TOOLS {
                let current = self.animator.sub_tab == tool;
                if editor::rail_button(ui, icon, &self.i18n.t(key), current && self.an_panel_open).clicked() {
                    if current {
                        self.an_panel_open = !self.an_panel_open;
                        continue;
                    }
                    self.animator.sub_tab = tool;
                    self.an_panel_open = true;
                    if tool == AnimatorSubTab::Facial {
                        self.animator.category = viewport3d::CustomAnimCategory::Facial;
                        self.animator.show_face_pins = true;
                        focus_face = self.animator.model_glb.is_some();
                    }
                }
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.add_space(space::XS);
                let (icon, key) = if self.an_panel_open {
                    (Icon::LeftPanelClose, "rail_hide_panel")
                } else {
                    (Icon::LeftPanelOpen, "rail_show_panel")
                };
                if editor::rail_button(ui, icon, &self.i18n.t(key), false).clicked() {
                    self.an_panel_open = !self.an_panel_open;
                }
            });
        });
        focus_face
    }

    /// Animation name, New and Save, drawn right to left. `true` = Save.
    fn draw_animator_save_controls(&mut self, ui: &mut egui::Ui) -> bool {
        ui.spacing_mut().item_spacing.x = space::XS;
        let save = Btn::primary(self.i18n.t("an_btn_save_short"))
            .icon(Icon::Save)
            .size(BtnSize::Sm)
            .tooltip(self.i18n.t("an_btn_save"));
        let save = ui.add(save).clicked();
        if ui_kit::icon_button_sm(ui, Icon::Add, &self.i18n.t("an_btn_new_tip")).clicked() {
            self.animator.new_blank();
        }
        ui.add_sized(
            [size::INPUT_W, size::CONTROL_SM],
            egui::TextEdit::singleline(&mut self.animator.anim_name)
                .font(theme::font_strong())
                .hint_text(self.i18n.t("an_ws_untitled"))
                .vertical_align(egui::Align::Center),
        )
        .on_hover_text(self.i18n.t("an_name_label"));
        save
    }

    /// Draws the Animator page: workspace tabs on top, the inspector as a
    /// resizable left panel, the dopesheet as a resizable bottom panel and the
    /// 3D viewport in the remaining centre.
    pub(crate) fn draw_animator_workspace(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        local_glbs: &[PathBuf],
        vp_anims: &[(String, f32)],
        bone_names: &[String],
    ) {
        let root = self.root();
        self.ensure_animator_tabs();
        self.sync_animator_cloth();

        let (bone_basis, face_cal, alt_bodygroups) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| (r.bone_rest_basis(), r.face_calibration(), r.alt_bodygroup_count()))
            .unwrap_or_else(|| (animator::BoneBasisMap::new(), None, 0));

        let mut anim_action = AnimatorAction::None;

        // 1. Workspace tab strip.
        egui::TopBottomPanel::top("an_ws_tabs")
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .inner_margin(egui::Margin::symmetric(space::SM, space::XXS)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.draw_animator_save_controls(ui) {
                            anim_action = AnimatorAction::SaveCurrent;
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            self.draw_animator_tab_strip(ui);
                        });
                    });
                });
            });

        // 2. Tool rail, full height.
        egui::SidePanel::left("an_tool_rail")
            .exact_width(editor::RAIL_W)
            .resizable(false)
            .frame(
                theme::panel_frame()
                    .inner_margin(egui::Margin::symmetric(0.0, space::XS))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
            )
            .show_inside(ui, |ui| {
                if self.draw_animator_tool_rail(ui) {
                    anim_action = AnimatorAction::FocusFace;
                }
            });

        // 3. Panel of the selected tool.
        if self.an_panel_open {
            ui_kit::side_panel("an_inspector", egui::panel::Side::Left).show_inside(ui, |ui| {
                if let Some(&(_, icon, key)) = ANIMATOR_TOOLS.iter().find(|t| t.0 == self.animator.sub_tab) {
                    if editor::panel_header(ui, icon, &self.i18n.t(key), &self.i18n.t("rail_hide_panel")) {
                        self.an_panel_open = false;
                    }
                }
                if self.animator.sub_tab == AnimatorSubTab::Physics {
                    self.draw_animator_physics(ui);
                    return;
                }
                let a = draw_animator_left_panel(
                    ui,
                    &mut self.animator,
                    &self.i18n,
                    local_glbs,
                    vp_anims,
                    bone_names,
                    &bone_basis,
                    face_cal,
                    alt_bodygroups,
                    &self.saved_custom_anims,
                );
                if !matches!(a, AnimatorAction::None) {
                    anim_action = a;
                }
            });
        }

        // 4. Dopesheet under the viewport; drag its top edge to resize.
        let avail_h = ui.available_height();
        let tl_min = size::TOOLBAR + size::ROW * 3.0;
        let tl_max = (avail_h - size::SIDE_PANEL_MIN).max(tl_min);
        let mut tl_action = AnimatorAction::None;
        egui::TopBottomPanel::bottom("an_timeline")
            .resizable(true)
            .default_height((avail_h * 0.34).clamp(tl_min, size::ROW * 9.0).min(tl_max))
            .height_range(tl_min..=tl_max)
            .frame(egui::Frame::none().fill(theme::BG_PANEL()).inner_margin(egui::Margin::same(space::XS)))
            .show_inside(ui, |ui| {
                tl_action = draw_animator_timeline(ui, &mut self.animator, &self.i18n);
            });

        // 5. Viewport: everything that is left.
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG_DARK()))
            .show_inside(ui, |ui| {
                self.draw_animator_viewport(ui, &bone_basis);
            });

        if matches!(anim_action, AnimatorAction::None) {
            anim_action = tl_action;
        }

        match anim_action {
            AnimatorAction::None => {}
            AnimatorAction::LoadModel(glb) => {
                self.animator.model_glb = Some(glb.clone());
                if self.animator.sub_tab == AnimatorSubTab::Facial {
                    self.pending_face_focus_glb = Some(glb.clone());
                }
                self.request_viewport_load(glb);
            }
            AnimatorAction::SaveCurrent => {
                let custom = self.animator.to_custom_animation();
                match save_custom_animation(&root, &custom) {
                    Ok(dst) => {
                        self.reload_custom_animations();
                        let msg = self
                            .i18n
                            .t("an_msg_saved")
                            .replace("{name}", &custom.name)
                            .replace("{file}", dst.file_name().and_then(|s| s.to_str()).unwrap_or(""));
                        self.animator.set_banner(msg.clone(), false);
                        self.state.lock().unwrap().status = msg.clone();
                        Self::push_log(&self.state, format!("ANIM_SAVED: {}", dst.display()));
                    }
                    Err(e) => {
                        self.animator.set_banner(e.clone(), true);
                        Self::push_log(&self.state, format!("ERROR saving animation: {e}"));
                    }
                }
            }
            AnimatorAction::ImportFile => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter(self.i18n.t("an_filter_anims"), &["json"])
                    .pick_file()
                {
                    match import_sofanim_file(&root, &file) {
                        Ok((dst, anim)) => {
                            self.animator.load_custom_animation(&anim);
                            self.reload_custom_animations();
                            let msg = format!("Imported '{}' -> {}", anim.name, dst.display());
                            self.animator.set_banner(self.i18n.tf("an_msg_imported", "name", &anim.name), false);
                            Self::push_log(&self.state, msg);
                        }
                        Err(e) => {
                            self.animator.set_banner(e.clone(), true);
                        }
                    }
                }
            }
            AnimatorAction::ImportJson(raw) => {
                match import_custom_animation_json(&root, &raw) {
                    Ok((dst, anim)) => {
                        self.animator.load_custom_animation(&anim);
                        self.animator.show_paste_json = false;
                        self.animator.paste_json_buf.clear();
                        self.reload_custom_animations();
                        self.animator.set_banner(self.i18n.tf("an_msg_imported", "name", &anim.name), false);
                        Self::push_log(&self.state, format!("ANIM_IMPORTED: {}", dst.display()));
                    }
                    Err(e) => {
                        self.animator.set_banner(e, true);
                    }
                }
            }
            AnimatorAction::CopyShareJson(anim) => {
                if let Ok(json) = serde_json::to_string_pretty(&anim) {
                    ctx.copy_text(json);
                    self.animator.set_banner(self.i18n.tf("an_msg_copied", "name", &anim.name), false);
                }
            }
            AnimatorAction::OpenAnimsFolder => {
                let dir = custom_anims_dir(&root);
                let _ = fs::create_dir_all(&dir);
                self.open_with_system(&dir);
            }
            AnimatorAction::DeleteSaved(path) => {
                match delete_custom_animation(&root, &path) {
                    Ok(()) => {
                        self.reload_custom_animations();
                        self.animator.set_banner(self.i18n.t("an_msg_deleted"), false);
                    }
                    Err(e) => {
                        self.animator.set_banner(e, true);
                    }
                }
            }
            AnimatorAction::SendToEditorAsClip(anim) => {
                // Built-in defaults already live in `assets/default_animations/`;
                // user animations persist into `assets/animations/` first.
                let is_builtin = self
                    .saved_custom_anims
                    .iter()
                    .any(|e| e.is_builtin && e.anim.name == anim.name);
                let save_res = if is_builtin {
                    Ok(())
                } else {
                    save_custom_animation(&root, &anim).map(|_| ())
                };
                if let Err(e) = save_res {
                    self.animator.set_banner(e, true);
                } else {
                    if self.editor.active_model_glb.is_none() {
                        if let Some(ref g) = self.animator.model_glb {
                            self.editor.set_active_model(Some(g.clone()));
                            self.preview_glb = Some(g.clone());
                        }
                    }
                    self.reload_custom_animations();
                    let clip_name = anim.clip_name();
                    let dur = anim.duration_secs();
                    self.editor.add_clip(clip_name.clone(), dur, self.render_fps);
                    self.page = WorkspacePage::Editor;
                    self.state.lock().unwrap().status = self.i18n.tf("an_msg_added_clip", "name", &clip_name);
                }
            }
            AnimatorAction::LayerOntoEditor(anim) => {
                // Overlay BOTH bone keyframes AND facial expression keyframes onto
                // Editor's current playhead frame (ideal for combining a custom
                // facial expression with any Deadlock walk/run/emote body clip!).
                let offset = (self.editor.current_frame.round() as i32 - 1).max(0);
                let mut max_f = self.editor.total_frames;
                for (bname, track) in anim.bone_keyframes {
                    let dst_track = self.editor.bone_keyframes.entry(bname).or_default();
                    for (f, delta) in track {
                        let target_f = (f + offset).max(1);
                        dst_track.insert(target_f, delta);
                        max_f = max_f.max(target_f + 10);
                    }
                }
                for (f, fp) in anim.facial_keyframes {
                    let target_f = (f + offset).max(1);
                    self.editor.facial_keyframes.insert(target_f, fp);
                    max_f = max_f.max(target_f + 10);
                }
                self.editor.total_frames = max_f;
                if self.editor.active_model_glb.is_none() {
                    if let Some(ref g) = self.animator.model_glb {
                        self.editor.set_active_model(Some(g.clone()));
                        self.preview_glb = Some(g.clone());
                    }
                }
                self.page = WorkspacePage::Editor;
                self.state.lock().unwrap().status = self
                    .i18n
                    .t("an_msg_layered")
                    .replace("{name}", &anim.name)
                    .replace("{frame}", &(offset + 1).to_string());
            }
            AnimatorAction::FocusFace => {
                self.focus_camera_on_face();
            }
            AnimatorAction::PickBackdropImage => {
                if let Some(img) = rfd::FileDialog::new()
                    .add_filter(self.i18n.t("an_filter_images"), &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    self.animator.bg_image = Some(img.clone());
                    self.animator.bg_kind = BackgroundKind::Image;
                    self.request_viewport_background(BackgroundKind::Image, Some(img));
                }
            }
        }
    }
}

/// One workspace tab: label, accent underline when active, hover fill, and a
/// close button that appears on hover (or on the active tab). Returns the tab's
/// click response and whether the close button was clicked.
fn workspace_tab(
    ui: &mut egui::Ui,
    index: usize,
    label: &str,
    selected: bool,
    closable: bool,
    close_tip: &str,
) -> (egui::Response, bool) {
    let font = if selected { theme::font_strong() } else { theme::font_body() };
    let ink = if selected { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, ink);
    let close_w = if closable { size::CONTROL_SM } else { 0.0 };
    let w = space::MD * 2.0 + galley.size().x + if closable { close_w - space::XS } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, size::CONTROL), egui::Sense::hover());
    let resp = ui.interact(rect, ui.id().with(("an_ws_tab", index)), egui::Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if hovered && !selected {
            p.rect_filled(rect, radius::MD, theme::HOVER_FILL());
        }
        if selected {
            let y = rect.bottom() - space::XXS * 0.5;
            p.hline(
                (rect.left() + space::XS)..=(rect.right() - space::XS),
                y,
                egui::Stroke::new(space::XXS, theme::ACCENT()),
            );
        }
        p.galley(egui::pos2(rect.left() + space::MD, rect.center().y - galley.size().y * 0.5), galley, ink);
    }
    let mut close = false;
    if closable && (hovered || selected) {
        let cr = egui::Rect::from_center_size(
            egui::pos2(rect.right() - space::XS - close_w * 0.5, rect.center().y),
            egui::Vec2::splat(close_w),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cr));
        close = ui_kit::icon_button_sm(&mut child, Icon::Close, close_tip).clicked();
    }
    (resp, close)
}
