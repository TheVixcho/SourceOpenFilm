//! Animator page: workspace tab strip, the left panel + viewport columns, the
//! dopesheet timeline, and the handling of `AnimatorAction`s.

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

    /// Row of Animator workspace tabs: one per open character/animation, each
    /// selectable with a close (×) button, plus a "+" to open a new workspace.
    /// Lets the user work on several characters at once.
    pub(crate) fn draw_animator_tab_strip(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let active = self.active_animator_tab;
        // Build labels up front so we don't borrow self while drawing.
        let labels: Vec<String> = self
            .animator_tabs
            .iter()
            .map(|w| Self::animator_tab_label(w, &self.i18n))
            .collect();
        let can_close = self.animator_tabs.len() > 1;
        let mut switch_to: Option<usize> = None;
        let mut close_tab: Option<usize> = None;
        let mut make_new = false;

        egui::Frame::none()
            .fill(theme::BG_PANEL())
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(icons::image(&ctx, Icon::Animation, 15.0, theme::TEXT_MUTED()));
                    for (i, label) in labels.iter().enumerate() {
                        let is_active = i == active;
                        if ui
                            .selectable_label(is_active, label)
                            .on_hover_text(self.i18n.t("an_ws_switch_tip"))
                            .clicked()
                        {
                            switch_to = Some(i);
                        }
                        if can_close {
                            let x = egui::Button::new(
                                egui::RichText::new("×").color(theme::TEXT_MUTED()),
                            )
                            .frame(false);
                            if ui.add(x).on_hover_text(self.i18n.t("an_ws_close_tip")).clicked() {
                                close_tab = Some(i);
                            }
                        }
                        ui.add_space(2.0);
                    }
                    if ui
                        .add(icons::button(&ctx, Icon::Add, &self.i18n.t("an_ws_new")))
                        .on_hover_text(self.i18n.t("an_ws_new_tip"))
                        .clicked()
                    {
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

    /// Draws the Animator page (tab strip, panels, viewport, timeline).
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
        self.draw_animator_tab_strip(ui);
        let avail_h = ui.available_height();
        let timeline_h = 236.0_f32;
        let top_h = (avail_h - timeline_h - 8.0).max(240.0);

        let (bone_basis, face_cal, alt_bodygroups) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| (r.bone_rest_basis(), r.face_calibration(), r.alt_bodygroup_count()))
            .unwrap_or_else(|| (animator::BoneBasisMap::new(), None, 0));

        let mut anim_action = AnimatorAction::None;
        ui.allocate_ui(egui::vec2(ui.available_width(), top_h), |ui| {
            ui.columns(2, |cols| {
                crate::ui_kit::clip_columns(cols);
                anim_action = draw_animator_left_panel(
                    &mut cols[0],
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
                self.draw_animator_viewport(&mut cols[1], &bone_basis);
            });
        });

        ui.add_space(6.0);
        let tl_action = draw_animator_timeline(ui, &mut self.animator, &self.i18n);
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
                        let msg = format!(
                            "Saved '{}' -> {}",
                            custom.name,
                            dst.file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                        );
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
                    .add_filter("SourceOpenFilm Animations", &["json"])
                    .pick_file()
                {
                    match import_sofanim_file(&root, &file) {
                        Ok((dst, anim)) => {
                            self.animator.load_custom_animation(&anim);
                            self.reload_custom_animations();
                            let msg = format!("Imported '{}' -> {}", anim.name, dst.display());
                            self.animator.set_banner(format!("Imported '{}'", anim.name), false);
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
                        self.animator.set_banner(format!("Imported '{}'", anim.name), false);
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
                    self.animator.set_banner(
                        format!("Copied '{}' JSON to clipboard — ready to share!", anim.name),
                        false,
                    );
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
                        self.animator.set_banner("Deleted saved animation.", false);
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
                    self.editor.bottom_tab = editor::EditorBottomTab::Timeline;
                    self.page = WorkspacePage::Editor;
                    self.state.lock().unwrap().status =
                        format!("Added '{}' to Editor Timeline!", clip_name);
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
                self.state.lock().unwrap().status =
                    format!("Layered '{}' onto Editor at frame {}", anim.name, offset + 1);
            }
            AnimatorAction::FocusFace => {
                self.focus_camera_on_face();
            }
            AnimatorAction::FocusBody => {
                self.focus_camera_on_body();
            }
            AnimatorAction::PickBackdropImage => {
                if let Some(img) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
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
