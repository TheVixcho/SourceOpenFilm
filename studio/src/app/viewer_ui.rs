//! Viewer workspace UI: local Asset Library, filterable VPK Explorer with live 3D/VFX
//! preview panel, VPK Sources & first-launch Clone Gate, and External Tools status guide.

use crate::*;

impl StudioApp {
    pub(crate) fn missing_tools_count(&self) -> usize {
        let root = self.root();
        [
            check_tool_status(&self.cfg.source2viewer_cli, &root),
            check_tool_status(&self.cfg.blender, &root),
            check_tool_status(&self.cfg.ffmpeg, &root),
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
            ui.add_space(4.0);
            ui.add(
                egui::ProgressBar::new(p.clamp(0.0, 1.0))
                    .desired_width(ui.available_width())
                    .text(bar_text)
                    .animate(true),
            );
        }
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

        let missing_count = [&s2v_status, &blender_status, &ffmpeg_status]
            .iter()
            .filter(|s| !s.is_ready())
            .count();

        ui.horizontal(|ui| {
            ui.strong(
                egui::RichText::new(self.i18n.t("tools_heading")).color(theme::ACCENT_AMBER()),
            );
            ui.add_space(6.0);
            let (badge_color, badge_text) = if missing_count == 0 {
                (theme::ACCENT_GREEN(), self.i18n.t("tools_all_ready"))
            } else {
                (
                    theme::ACCENT_AMBER(),
                    self.i18n.tf("tools_missing_badge", "count", missing_count),
                )
            };
            egui::Frame::none()
                .fill(badge_color.linear_multiply(0.14))
                .stroke(egui::Stroke::new(1.0_f32, badge_color.linear_multiply(0.5)))
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(badge_text).small().color(badge_color));
                });
        });
        ui.label(
            egui::RichText::new(self.i18n.t("tools_hint"))
                .small()
                .color(theme::TEXT_MUTED()),
        );
        ui.add_space(4.0);

        let status_badge = |ui: &mut egui::Ui, i18n: &I18n, st: &ToolStatus| {
            let (col, txt) = match st {
                ToolStatus::Ready(_) => (theme::ACCENT_GREEN(), i18n.t("tools_status_ok")),
                ToolStatus::NotExecutable(_) => {
                    (theme::ACCENT_AMBER(), i18n.t("tools_status_not_exec"))
                }
                ToolStatus::Missing(_) => (theme::ACCENT_AMBER(), i18n.t("tools_status_missing")),
            };
            ui.label(egui::RichText::new(txt).small().strong().color(col));
        };

        let row_frame = egui::Frame::none()
            .fill(theme::BG_PANEL())
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(8.0));

        // 1. Source2Viewer-CLI
        row_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Source2Viewer-CLI");
                ui.label(
                    egui::RichText::new(format!("· {}", self.i18n.t("tools_s2v_role")))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, &self.i18n, &s2v_status);
                });
            });
            if editable {
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("set_source2viewer_path"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cfg.source2viewer_cli)
                            .desired_width(400.0),
                    );
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cfg.source2viewer_cli = f.display().to_string();
                        }
                    }
                    if ui.button(self.i18n.t("tools_open_s2v_folder")).clicked() {
                        let _ = fs::create_dir_all(&s2v_dir);
                        self.open_with_system(&s2v_dir);
                    }
                });
            } else {
                ui.monospace(s2v_status.display_path());
            }
            let where_color = if s2v_status.is_ready() {
                theme::TEXT_MUTED()
            } else {
                theme::ACCENT_AMBER()
            };
            ui.label(
                egui::RichText::new(self.i18n.tf("tools_s2v_where", "path", s2v_dir.display()))
                    .small()
                    .color(where_color),
            );
        });
        ui.add_space(4.0);

        // 2. Blender
        row_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Blender");
                ui.label(
                    egui::RichText::new(format!("· {}", self.i18n.t("tools_blender_role")))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, &self.i18n, &blender_status);
                });
            });
            if editable {
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("set_blender_path"));
                    ui.add(egui::TextEdit::singleline(&mut self.cfg.blender).desired_width(400.0));
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cfg.blender = f.display().to_string();
                        }
                    }
                });
            } else {
                ui.monospace(blender_status.display_path());
            }
            let where_color = if blender_status.is_ready() {
                theme::TEXT_MUTED()
            } else {
                theme::ACCENT_AMBER()
            };
            ui.label(
                egui::RichText::new(self.i18n.t("tools_blender_where"))
                    .small()
                    .color(where_color),
            );
        });
        ui.add_space(4.0);

        // 3. ffmpeg
        row_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("ffmpeg");
                ui.label(
                    egui::RichText::new(format!("· {}", self.i18n.t("tools_ffmpeg_role")))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(ui, &self.i18n, &ffmpeg_status);
                });
            });
            if editable {
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("set_ffmpeg_path"));
                    ui.add(egui::TextEdit::singleline(&mut self.cfg.ffmpeg).desired_width(400.0));
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cfg.ffmpeg = f.display().to_string();
                        }
                    }
                });
            } else {
                ui.monospace(ffmpeg_status.display_path());
            }
            let where_color = if ffmpeg_status.is_ready() {
                theme::TEXT_MUTED()
            } else {
                theme::ACCENT_AMBER()
            };
            ui.label(
                egui::RichText::new(self.i18n.t("tools_ffmpeg_where"))
                    .small()
                    .color(where_color),
            );
        });

        if !editable {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(theme::primary_button(&self.i18n.t("tools_open_settings")))
                    .clicked()
                {
                    self.show_settings = true;
                }
                if ui.button(self.i18n.t("tools_open_s2v_folder")).clicked() {
                    let _ = fs::create_dir_all(&s2v_dir);
                    self.open_with_system(&s2v_dir);
                }
            });
        }
    }

    /// Startup safety gate shown until a VPK clone exists. The app must operate
    /// on a clone, never on the game's original files.
    pub(crate) fn draw_clone_gate(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::card_frame().show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading(self.i18n.t("gate_heading"));
                ui.label(
                    egui::RichText::new(self.i18n.t("gate_body"))
                        .color(theme::TEXT_MUTED()),
                );
                ui.add_space(10.0);

                // Game folder to copy FROM (used only for the one-time clone).
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("gate_game_dir"));
                    ui.add(egui::TextEdit::singleline(&mut self.cfg.deadlock_dir).desired_width(460.0));
                    if ui.button(self.i18n.t("set_browse")).clicked() {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            self.cfg.deadlock_dir = folder.display().to_string();
                            self.save_config();
                        }
                    }
                });

                // Validate the folder holds the expected VPK before enabling clone.
                let dir = PathBuf::from(self.cfg.deadlock_dir.trim());
                let valid = dir.join("game/citadel/pak01_dir.vpk").is_file()
                    || dir.join("citadel/pak01_dir.vpk").is_file();
                if !self.cfg.deadlock_dir.trim().is_empty() && !valid {
                    ui.colored_label(theme::ACCENT_AMBER(), self.i18n.t("gate_invalid_dir"));
                }

                ui.add_space(8.0);
                if ui
                    .add_enabled(!busy && valid, theme::accent_button(&self.i18n.t("gate_clone_btn")))
                    .clicked()
                {
                    self.clone_deadlock_vpks();
                }
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(self.i18n.t("status_cloning_vpk"));
                    });
                    self.draw_inline_progress(ui);
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(self.i18n.t("gate_note"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });

            ui.add_space(10.0);
            theme::card_frame().show(ui, |ui| {
                self.draw_tools_guide(ui, false);
            });
        });
    }

    pub(crate) fn draw_particle_details_card(
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        asset: &LocalParticleAsset,
        thumb_cache: &mut Option<(PathBuf, egui::TextureHandle)>,
        viewport_settings: &Arc<Mutex<ViewportSettings>>,
        editor_total_frames: i32,
        char_pos: [f32; 3],
        i18n: &I18n,
        state: &Arc<Mutex<SharedState>>,
    ) {
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                // Sprite texture thumbnail (if extracted)
                if let Some(ref sp) = asset.sprite_png {
                    let cached_ok = thumb_cache
                        .as_ref()
                        .map(|(p, _)| p == sp)
                        .unwrap_or(false);
                    if !cached_ok {
                        if let Ok(im) = image::open(sp) {
                            let rgba = im.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            let ci = egui::ColorImage::from_rgba_unmultiplied(
                                [w as usize, h as usize],
                                rgba.as_raw(),
                            );
                            let hnd = ctx.load_texture(
                                format!("sof_part_sprite_{}", sp.display()),
                                ci,
                                egui::TextureOptions::LINEAR,
                            );
                            *thumb_cache = Some((sp.clone(), hnd));
                        }
                    }
                    if let Some((_, ref hnd)) = thumb_cache {
                        ui.add(
                            egui::Image::new((hnd.id(), egui::vec2(52.0, 52.0)))
                                .rounding(4.0),
                        )
                        .on_hover_text(sp.display().to_string());
                    }
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new(&asset.name).color(theme::ACCENT_AMBER()));
                        let swatch = egui::Color32::from_rgb(
                            (asset.color[0].clamp(0.0, 1.0) * 255.0) as u8,
                            (asset.color[1].clamp(0.0, 1.0) * 255.0) as u8,
                            (asset.color[2].clamp(0.0, 1.0) * 255.0) as u8,
                        );
                        let (sr, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        ui.painter().rect_filled(sr, 3.0, swatch);
                        ui.label(
                            egui::RichText::new(if asset.additive { "Additive" } else { "Alpha" })
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "Count: {} · Radius: {:.2}m · Speed: {:.1} · Life: {:.1}s",
                            asset.count, asset.scale, asset.speed, asset.lifetime
                        ))
                        .small()
                        .color(theme::TEXT_MUTED()),
                    );
                    if let Some(ref vp) = asset.vpk_path {
                        ui.label(egui::RichText::new(vp).small().color(theme::TEXT_MUTED()));
                    }
                    if ui
                        .add(icons::small_button(ctx, Icon::AutoAwesome, &i18n.t("lib_part_add_editor")))
                        .clicked()
                    {
                        let end_f = editor_total_frames.max(60);
                        let emitters = asset.to_emitters([char_pos[0], char_pos[1] + 1.0, char_pos[2]], end_f);
                        viewport_settings.lock().unwrap().particles.extend(emitters);
                        Self::push_log(state, format!("Added particle '{}' to Editor.", asset.name));
                    }
                });
            });
        });
    }

    /// Independent 3D preview panel for the Viewer library. Uses its own
    /// renderer/settings so it never affects the Editor's model.
    pub(crate) fn draw_preview_viewport(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            let mut vp = self.preview_settings.lock().unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.strong(egui::RichText::new(self.i18n.t("lib_preview")).color(theme::ACCENT_AMBER()));
                if let Some(ref p) = self.library_preview_glb {
                    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    ui.label(egui::RichText::new(format!("· {}", name)).color(theme::TEXT_MUTED()));
                } else if let Some(ref part) = self.library_preview_particle {
                    ui.label(egui::RichText::new(format!("· {}", part.name)).color(theme::ACCENT_AMBER()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
                    ui.toggle_value(&mut vp.show_grid, self.i18n.t("vp_grid"));
                    render_mode_menu(ui, "library_vp", &mut vp.render_mode, RenderMode::ALL, &self.i18n);
                });
            });
            if let Some(ref err) = vp.load_error {
                ui.colored_label(egui::Color32::LIGHT_RED, err);
            }

            let avail = ui.available_size();
            // Leave room below for the hero texture composition library + animation list or particle info.
            let reserve_bottom = if self.library_preview_particle.is_some() {
                125.0
            } else {
                245.0
            };
            let canvas = egui::vec2(avail.x.max(240.0), (avail.y - reserve_bottom).max(200.0));
            let (rect, response) = ui.allocate_exact_size(canvas, egui::Sense::click_and_drag());
            handle_orbit_pan_zoom(ui, &response, &mut vp);
            drop(vp);

            if let Some(ref renderer_arc) = self.preview_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
                let loading_name = self
                    .preview_settings
                    .lock()
                    .ok()
                    .and_then(|g| g.loading_glb.clone())
                    .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));
                if let Some(fname) = loading_name {
                    let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                    ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(190));
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{} {}…", self.i18n.t("vp_loading"), fname),
                        crate::theme::font_body(),
                        theme::ACCENT_AMBER(),
                    );
                }
            } else {
                ui.painter().rect_filled(rect, 6.0, theme::BG_DARK());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    self.i18n.t("vp_empty"),
                    crate::theme::font_body(),
                    theme::TEXT_MUTED(),
                );
            }

            // Particle details bar when previewing an extracted particle
            if let Some(ref part) = self.library_preview_particle {
                ui.add_space(4.0);
                let ctx = ui.ctx().clone();
                Self::draw_particle_details_card(
                    ui,
                    &ctx,
                    part,
                    &mut self.particle_sprite_thumb,
                    &self.viewport_settings,
                    self.editor.total_frames,
                    self.editor.char_pos,
                    &self.i18n,
                    &self.state,
                );
                return;
            }

            // --- Hero Composition Textures Library + Animations below the 3D preview ---
            if let Some(lib_glb) = self.library_preview_glb.clone() {
                let anims: Vec<(String, f32)> = self
                    .preview_renderer
                    .as_ref()
                    .and_then(|r| r.lock().ok())
                    .map(|g| g.loaded_anim_names())
                    .unwrap_or_default();
                let mut jump_to_comp = false;
                ui.separator();
                ui.columns(2, |cols| {
                    // LEFT: Per-hero saved Composition textures (shows actual texture thumbnails).
                    let tex_ui = &mut cols[0];
                    let ctx = tex_ui.ctx().clone();
                    tex_ui.horizontal(|ui| {
                        ui.add(icons::image(&ctx, Icon::Brush, 14.0, theme::ACCENT_AMBER()));
                        ui.strong(
                            egui::RichText::new(self.i18n.t("lib_hero_tex_heading"))
                                .color(theme::ACCENT_AMBER()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(icons::small_button(&ctx, Icon::Brush, &self.i18n.t("lib_hero_tex_open_comp")))
                                .clicked()
                            {
                                jump_to_comp = true;
                            }
                        });
                    });

                    let working_draft = composition::active_working_custom_table(&lib_glb);
                    tex_ui.horizontal_wrapped(|ui| {
                        let is_orig = self.library_active_preset_slug.is_none();
                        if ui
                            .selectable_label(is_orig, self.i18n.t("lib_hero_tex_original"))
                            .clicked()
                            && !is_orig
                        {
                            self.library_active_preset_slug = None;
                            if let Some(ref r) = self.preview_renderer {
                                if let Ok(mut guard) = r.lock() {
                                    guard.set_texture_overrides(std::collections::HashMap::new());
                                }
                            }
                        }
                        if !working_draft.is_empty() {
                            let is_draft =
                                self.library_active_preset_slug.as_deref() == Some("__working_custom__");
                            if ui
                                .selectable_label(
                                    is_draft,
                                    format!("* {} ({})", self.i18n.t("lib_hero_tex_draft"), working_draft.len()),
                                )
                                .clicked()
                            {
                                self.library_active_preset_slug = Some("__working_custom__".to_string());
                                if let Some(ref r) = self.preview_renderer {
                                    if let Ok(mut guard) = r.lock() {
                                        guard.set_texture_overrides(working_draft.clone());
                                    }
                                }
                            }
                        }
                    });

                    // Import a Deadlock texture mod or hand-painted PNGs and apply
                    // them to this character (saved as a reusable preset below).
                    tex_ui.horizontal_wrapped(|ui| {
                        let ctx2 = ui.ctx().clone();
                        if ui
                            .add(icons::button(&ctx2, Icon::UploadFile, &self.i18n.t("lib_tex_import_mod")))
                            .on_hover_text(self.i18n.t("lib_tex_import_mod_tip"))
                            .clicked()
                        {
                            if let Some(files) = rfd::FileDialog::new()
                                .add_filter("Textures", &["png", "jpg", "jpeg", "webp"])
                                .set_title(self.i18n.t("lib_tex_import_mod"))
                                .pick_files()
                            {
                                let valid: Vec<String> = self
                                    .preview_renderer
                                    .as_ref()
                                    .and_then(|r| r.lock().ok())
                                    .map(|g| g.paintable_tex_names())
                                    .unwrap_or_default();
                                match composition::import_texture_mod(&lib_glb, "Imported mod", &files, &valid) {
                                    Ok((name, n)) => {
                                        self.refresh_library_hero_textures();
                                        // Apply the freshly imported preset right away.
                                        if let Some(entry) = self
                                            .library_hero_textures
                                            .iter()
                                            .find(|e| e.name == name)
                                        {
                                            let table = entry.override_table();
                                            self.library_active_preset_slug = Some(entry.slug.clone());
                                            if let Some(ref r) = self.preview_renderer {
                                                if let Ok(mut guard) = r.lock() {
                                                    guard.set_texture_overrides(table);
                                                }
                                            }
                                        }
                                        self.library_status = Some((
                                            self.i18n.tf("lib_tex_import_ok", "count", n),
                                            false,
                                        ));
                                    }
                                    Err(e) => {
                                        self.library_status = Some((e, true));
                                    }
                                }
                            }
                        }
                        ui.label(
                            egui::RichText::new(self.i18n.t("lib_tex_import_hint"))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    });
                    if let Some((ref msg, is_err)) = self.library_status {
                        let col = if is_err { theme::ACCENT_AMBER() } else { theme::ACCENT_GREEN() };
                        tex_ui.label(egui::RichText::new(msg).small().color(col));
                    }

                    let mut apply_idx: Option<usize> = None;
                    let active_slug = self.library_active_preset_slug.clone();
                    if self.library_hero_textures.is_empty() {
                        tex_ui.label(
                            egui::RichText::new(self.i18n.t("lib_hero_tex_empty"))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("lib_hero_textures_scroll")
                            .max_height(155.0)
                            .show(tex_ui, |ui| {
                                for (idx, entry) in self.library_hero_textures.iter_mut().enumerate() {
                                    let is_active = active_slug.as_deref() == Some(entry.slug.as_str());
                                    theme::card_frame().show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.strong(&entry.name);
                                            ui.label(
                                                egui::RichText::new(format!("({} tex)", entry.textures.len()))
                                                    .small()
                                                    .color(theme::TEXT_MUTED()),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                let lbl = if is_active {
                                                    self.i18n.t("lib_hero_tex_active")
                                                } else {
                                                    self.i18n.t("lib_hero_tex_preview")
                                                };
                                                let btn = if is_active {
                                                    theme::accent_button(&lbl).small()
                                                } else {
                                                    egui::Button::new(lbl).small()
                                                };
                                                if ui.add(btn).clicked() {
                                                    apply_idx = Some(idx);
                                                }
                                            });
                                        });
                                        entry.draw_thumbnails(ui, &ctx, 44.0);
                                    });
                                }
                            });
                    }
                    if let Some(i) = apply_idx {
                        if let Some(entry) = self.library_hero_textures.get(i) {
                            let table = entry.override_table();
                            self.library_active_preset_slug = Some(entry.slug.clone());
                            if let Some(ref r) = self.preview_renderer {
                                if let Ok(mut guard) = r.lock() {
                                    guard.set_texture_overrides(table);
                                }
                            }
                        }
                    }

                    // RIGHT: Animations list + playback for the previewed model.
                    let anim_ui = &mut cols[1];
                    if !anims.is_empty() {
                        anim_ui.horizontal(|ui| {
                            let playing = self.preview_settings.lock().unwrap().playing;
                            let lbl = if playing { self.i18n.t("vp_pause") } else { self.i18n.t("vp_play") };
                            if ui.add(theme::primary_button(&lbl)).clicked() {
                                let mut pv = self.preview_settings.lock().unwrap();
                                pv.playing = !pv.playing;
                            }
                            let cur = self
                                .preview_settings
                                .lock()
                                .unwrap()
                                .active_anim_name
                                .clone()
                                .unwrap_or_else(|| "...".to_string());
                            let short = cur.rsplit('/').next().unwrap_or(&cur).to_string();
                            ui.label(
                                egui::RichText::new(self.i18n.tf("lib_anim_count", "count", anims.len()))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                            ui.label(egui::RichText::new(short).color(theme::ACCENT_GREEN()));
                        });
                        egui::ScrollArea::vertical()
                            .id_salt("lib_anim_list")
                            .max_height(155.0)
                            .show(anim_ui, |ui| {
                                for (name, dur) in &anims {
                                    let short = name.rsplit('/').next().unwrap_or(name);
                                    let sel = self
                                        .preview_settings
                                        .lock()
                                        .unwrap()
                                        .active_anim_name
                                        .as_deref()
                                        == Some(name.as_str());
                                    if ui
                                        .selectable_label(sel, format!("{short}  ({dur:.1}s)"))
                                        .clicked()
                                    {
                                        let mut pv = self.preview_settings.lock().unwrap();
                                        pv.active_anim_name = Some(name.clone());
                                        pv.current_time = 0.0;
                                        pv.anim_duration = dur.max(0.01);
                                        pv.playing = true;
                                    }
                                }
                            });
                    }
                });
                if jump_to_comp {
                    self.request_paint_load(lib_glb);
                    self.page = WorkspacePage::Composition;
                }
            }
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
            LibCategory::Heroes => s.contains("/heroes/"),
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

    pub(crate) fn draw_category_filter(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (cat, key) in [
                (LibCategory::All, "lib_cat_all"),
                (LibCategory::Heroes, "lib_cat_heroes"),
                (LibCategory::Maps, "lib_cat_maps"),
                (LibCategory::Props, "lib_cat_props"),
                (LibCategory::Particles, "lib_cat_particles"),
                (LibCategory::Animations, "lib_cat_animations"),
            ] {
                ui.selectable_value(&mut self.lib_category, cat, self.i18n.t(key));
            }
        });
    }

    pub(crate) fn draw_library_tab(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            ui.columns(2, |cols| {
                // LEFT: filterable list of models/maps/props/particles.
                let left = &mut cols[0];
                left.strong(egui::RichText::new(self.i18n.t("lib_heading")).color(theme::ACCENT_AMBER()));
                left.separator();
                self.draw_category_filter(left);
                left.horizontal(|ui| {
                    ui.label(self.i18n.t("search_label"));
                    ui.text_edit_singleline(&mut self.search_query);
                });

                let (glbs, maps, particles) = {
                    let g = self.state.lock().unwrap();
                    (g.local_glbs.clone(), g.local_maps.clone(), g.local_particles.clone())
                };
                let q = self.search_query.to_lowercase();

                enum LibRow {
                    Model(PathBuf, &'static str),
                    Particle(LocalParticleAsset),
                }
                let mut rows: Vec<LibRow> = Vec::new();
                if self.lib_category != LibCategory::Particles {
                    for g in glbs {
                        if Self::glb_matches_category(&g, self.lib_category) {
                            let s = g.to_string_lossy().replace('\\', "/").to_lowercase();
                            let tag = if s.contains("/heroes/") {
                                "Hero"
                            } else if s.contains("/props/") {
                                "Prop"
                            } else if s.contains("/animations/") {
                                "Anim"
                            } else if s.contains("/maps/") {
                                "Map"
                            } else {
                                "Model"
                            };
                            rows.push(LibRow::Model(g, tag));
                        }
                    }
                    if matches!(self.lib_category, LibCategory::All | LibCategory::Maps) {
                        for m in maps {
                            if !rows.iter().any(|r| matches!(r, LibRow::Model(p, _) if p == &m)) {
                                rows.push(LibRow::Model(m, "Map"));
                            }
                        }
                    }
                }
                if matches!(self.lib_category, LibCategory::All | LibCategory::Particles) {
                    for part in particles {
                        rows.push(LibRow::Particle(part));
                    }
                }

                rows.retain(|row| {
                    if q.is_empty() {
                        return true;
                    }
                    match row {
                        LibRow::Model(p, tag) => {
                            let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                            n.contains(&q) || tag.to_lowercase().contains(&q)
                        }
                        LibRow::Particle(part) => {
                            part.name.to_lowercase().contains(&q)
                                || part
                                    .vpk_path
                                    .as_deref()
                                    .map(|vp| vp.to_lowercase().contains(&q))
                                    .unwrap_or(false)
                        }
                    }
                });

                left.label(
                    egui::RichText::new(self.i18n.tf("showing_results", "count", rows.len()))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                egui::ScrollArea::vertical().max_height(left.available_height()).show(left, |ui| {
                    for row in &rows {
                        match row {
                            LibRow::Model(g, tag) => {
                                let name = g.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                let is_sel = self.library_preview_glb.as_ref() == Some(g);
                                let lbl = format!("[{}] {}", tag, name);
                                if ui.selectable_label(is_sel, lbl).clicked() {
                                    // Viewer-only preview: load into the independent preview renderer
                                    // with no background and load this hero's Composition texture library.
                                    self.library_preview_particle = None;
                                    self.library_preview_glb = Some(g.clone());
                                    self.library_active_preset_slug = None;
                                    if let Some(ref r) = self.preview_renderer {
                                        if let Ok(mut guard) = r.lock() {
                                            guard.set_texture_overrides(std::collections::HashMap::new());
                                        }
                                    }
                                    self.refresh_library_hero_textures();
                                    self.request_preview_load(g.clone());
                                }
                            }
                            LibRow::Particle(part) => {
                                let is_sel = self
                                    .library_preview_particle
                                    .as_ref()
                                    .map(|p| p.dir == part.dir)
                                    .unwrap_or(false);
                                let lbl = format!("[FX] {}", part.name);
                                if ui.selectable_label(is_sel, lbl).clicked() {
                                    self.library_preview_glb = None;
                                    self.library_hero_textures.clear();
                                    self.library_active_preset_slug = None;
                                    self.library_preview_particle = Some(part.clone());
                                    self.request_preview_particle(part);
                                }
                            }
                        }
                    }
                    if rows.is_empty() {
                        ui.label(
                            egui::RichText::new(self.i18n.t("lib_empty"))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    }
                });

                // RIGHT: independent 3D preview (separate from the Editor).
                self.draw_preview_viewport(&mut cols[1]);
            });
        });
    }

    pub(crate) fn draw_browse_vpk_tab(&mut self, ui: &mut egui::Ui, busy: bool) {
        theme::card_frame().show(ui, |ui| {
            ui.strong(egui::RichText::new(self.i18n.t("browse_heading")).color(theme::ACCENT_AMBER()));
            ui.label(
                egui::RichText::new(self.i18n.t("browse_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            ui.separator();

            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!busy, theme::primary_button(&self.i18n.t("vpk_load_index")))
                    .clicked()
                {
                    self.vpk_page = 0;
                    self.load_vpk_index();
                }
                ui.separator();
                if ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Heroes, self.i18n.t("vpk_filter_heroes")).clicked() {
                    self.vpk_page = 0;
                }
                if ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Props, self.i18n.t("vpk_filter_props")).clicked() {
                    self.vpk_page = 0;
                }
                if ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Particles, self.i18n.t("vpk_filter_particles")).clicked() {
                    self.vpk_page = 0;
                }
                if ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Maps, self.i18n.t("vpk_filter_maps")).clicked() {
                    self.vpk_page = 0;
                }
                if ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::Animations, self.i18n.t("vpk_filter_animations")).clicked() {
                    self.vpk_page = 0;
                }
                if ui.selectable_value(&mut self.vpk_filter_kind, VpkFilterKind::All, self.i18n.t("vpk_filter_all")).clicked() {
                    self.vpk_page = 0;
                }
            });

            let s2v_check = check_tool_status(&self.cfg.source2viewer_cli, &self.root());
            if !s2v_check.is_ready() {
                let s2v_dir = self.root().join("tools/source2viewer");
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        theme::ACCENT_AMBER(),
                        self.i18n.tf("vpk_s2v_missing_warn", "path", s2v_dir.display()),
                    );
                    if ui.button(self.i18n.t("btn_settings")).clicked() {
                        self.show_settings = true;
                    }
                });
            }

            self.draw_inline_progress(ui);
            ui.separator();

            let entries = self.state.lock().unwrap().vpk_entries.clone();
            let q = self.search_query.to_lowercase();
            let filtered: Vec<String> = entries
                .into_iter()
                .filter(|entry| {
                    vpk_entry_matches_filter(entry, &self.vpk_filter_kind)
                        && (q.is_empty() || entry.to_lowercase().contains(&q))
                })
                .collect();

            let avail_h = ui.available_height().max(260.0);
            ui.allocate_ui(egui::vec2(ui.available_width(), avail_h), |ui| {
                ui.columns(2, |cols| {
                    // LEFT: search, pagination, extract bar & list
                    let left = &mut cols[0];
                    left.horizontal(|ui| {
                        ui.label(self.i18n.t("search_label"));
                        if ui.text_edit_singleline(&mut self.search_query).changed() {
                            self.vpk_page = 0;
                        }
                    });

                    let per_page = 300usize;
                    let total = filtered.len();
                    let pages = (total + per_page - 1) / per_page.max(1);
                    if self.vpk_page >= pages.max(1) {
                        self.vpk_page = pages.saturating_sub(1);
                    }
                    left.horizontal(|ui| {
                        ui.label(egui::RichText::new(self.i18n.tf("showing_results", "count", total)).color(theme::TEXT_MUTED()));
                        if pages > 1 {
                            ui.separator();
                            if ui.button("<").clicked() && self.vpk_page > 0 {
                                self.vpk_page -= 1;
                            }
                            ui.label(format!("{}/{}", self.vpk_page + 1, pages));
                            if ui.button(">").clicked() && self.vpk_page + 1 < pages {
                                self.vpk_page += 1;
                            }
                        }
                    });

                    if let Some(sel) = self.selected_vpk.clone() {
                        left.horizontal_wrapped(|ui| {
                            ui.strong(format!("{} {}", self.i18n.t("selected_label"), sel));
                            if ui.add_enabled(!busy, theme::accent_button(&self.i18n.t("browse_extract"))).clicked() {
                                self.run_extract(sel, false, false);
                            }
                        });
                    }

                    left.separator();
                    let start = self.vpk_page * per_page;
                    let page_items: Vec<String> = filtered.iter().skip(start).take(per_page).cloned().collect();
                    let mut newly_selected: Option<String> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("vpk_list_scroll")
                        .max_height(left.available_height())
                        .show(left, |ui| {
                            for entry in &page_items {
                                let is_sel = self.selected_vpk.as_deref() == Some(entry.as_str());
                                if ui.selectable_label(is_sel, entry).clicked() {
                                    newly_selected = Some(entry.clone());
                                }
                            }
                        });
                    if let Some(sel) = newly_selected {
                        self.select_vpk_entry(sel);
                    }

                    // RIGHT: live preview of selected VPK model / particle / info
                    self.draw_vpk_preview_panel(&mut cols[1], busy);
                });
            });
        });
    }

    pub(crate) fn draw_vpk_preview_panel(&mut self, ui: &mut egui::Ui, busy: bool) {
        theme::card_frame().show(ui, |ui| {
            let sel = self.selected_vpk.clone();
            let mut vp = self.vpk_preview_settings.lock().unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.strong(egui::RichText::new(self.i18n.t("vpk_preview_heading")).color(theme::ACCENT_AMBER()));
                if let Some(ref entry) = sel {
                    let short = entry.rsplit('/').next().unwrap_or(entry);
                    ui.label(egui::RichText::new(format!("· {}", short)).color(theme::TEXT_MUTED()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.toggle_value(&mut vp.auto_rotate, self.i18n.t("vp_autorotate"));
                    ui.toggle_value(&mut vp.show_grid, self.i18n.t("vp_grid"));
                    render_mode_menu(ui, "vpk_vp", &mut vp.render_mode, RenderMode::ALL, &self.i18n);
                });
            });

            if let Some(ref err) = self.vpk_preview_error.clone().or_else(|| vp.load_error.clone()) {
                ui.colored_label(egui::Color32::LIGHT_RED, err);
            }

            let avail = ui.available_size();
            let reserve_bottom = if self.vpk_preview_particle.is_some() {
                125.0
            } else {
                68.0
            };
            let canvas = egui::vec2(avail.x.max(240.0), (avail.y - reserve_bottom).max(200.0));
            let (rect, response) = ui.allocate_exact_size(canvas, egui::Sense::click_and_drag());
            handle_orbit_pan_zoom(ui, &response, &mut vp);
            let loading_glb = vp
                .loading_glb
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(ToString::to_string);
            drop(vp);

            if let Some(ref renderer_arc) = self.vpk_preview_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint_clean(
                            painter.gl(),
                            [v.left_px, v.from_bottom_px, v.width_px, v.height_px],
                        );
                    }
                });
                ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
            } else {
                ui.painter().rect_filled(rect, 6.0, theme::BG_DARK());
            }

            if let Some(loading_entry) = self.vpk_preview_loading.as_ref().cloned().or(loading_glb) {
                let short = loading_entry.rsplit('/').next().unwrap_or(&loading_entry);
                let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, 34.0));
                ui.painter().rect_filled(badge, 6.0, egui::Color32::from_black_alpha(195));
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{} {}…", self.i18n.t("vp_loading"), short),
                    crate::theme::font_body(),
                    theme::ACCENT_AMBER(),
                );
            } else if sel.is_none() {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    self.i18n.t("vpk_preview_empty"),
                    crate::theme::font_body(),
                    theme::TEXT_MUTED(),
                );
            }

            if let Some(ref part) = self.vpk_preview_particle {
                ui.add_space(4.0);
                let ctx = ui.ctx().clone();
                Self::draw_particle_details_card(
                    ui,
                    &ctx,
                    part,
                    &mut self.particle_sprite_thumb,
                    &self.viewport_settings,
                    self.editor.total_frames,
                    self.editor.char_pos,
                    &self.i18n,
                    &self.state,
                );
            } else if let Some(entry) = sel {
                let low = entry.replace('\\', "/").to_lowercase();
                let slug = sanitize_snake(
                    Path::new(&entry)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("asset"),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!busy, theme::accent_button(&self.i18n.t("browse_extract")))
                        .clicked()
                    {
                        self.run_extract(entry.clone(), false, false);
                    }
                    if low.starts_with("maps/") || low.ends_with(".vmap_c") || low.ends_with(".vwrld_c") {
                        let existing_map = self.state.lock().ok().and_then(|g| {
                            g.local_maps.iter().find(|p| {
                                p.file_stem()
                                    .and_then(|s| s.to_str())
                                    .map(|s| sanitize_snake(s) == slug)
                                    .unwrap_or(false)
                            }).cloned()
                        });
                        if let Some(map_glb) = existing_map {
                            if ui.button(self.i18n.t("vpk_preview_load_map")).clicked() {
                                self.apply_vpk_preview_glb(map_glb);
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(self.i18n.t("vpk_preview_map_hint"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                        }
                    } else if low.ends_with(".vanim_c") || low.ends_with(".vagrp_c") || low.ends_with(".vseq_c") {
                        ui.label(
                            egui::RichText::new(self.i18n.t("vpk_preview_anim_hint"))
                                .small()
                                .color(theme::TEXT_MUTED()),
                        );
                    }
                });
            }
        });
    }

    pub(crate) fn draw_sources_tab(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::card_frame().show(ui, |ui| {
                ui.strong(egui::RichText::new(self.i18n.t("sources_heading")).color(theme::ACCENT_AMBER()));
                ui.separator();

                // VPK clone status (read-only info; the clone is the only source).
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("sources_clone_status"));
                    if self.has_clone() {
                        ui.colored_label(theme::ACCENT_GREEN(), self.i18n.t("sources_clone_ok"));
                    } else {
                        ui.colored_label(theme::ACCENT_AMBER(), self.i18n.t("sources_clone_missing"));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("sources_clone_path"));
                    ui.monospace(&self.cfg.deadlock_vpk);
                });
                let (main_maps, total_maps) = self.cloned_map_summary();
                ui.horizontal_wrapped(|ui| {
                    ui.label(self.i18n.t("sources_maps_status"));
                    if total_maps > 0 {
                        let preview = if main_maps.is_empty() {
                            format!("{} VPKs", total_maps)
                        } else {
                            format!("{} ({} total)", main_maps.join(", "), total_maps)
                        };
                        ui.colored_label(theme::ACCENT_GREEN(), preview);
                    } else {
                        ui.colored_label(theme::ACCENT_AMBER(), self.i18n.t("sources_maps_missing"));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new(self.i18n.t("sources_reclone"))).clicked() {
                        self.clone_deadlock_vpks();
                    }
                    if ui.add_enabled(!busy, theme::primary_button(&self.i18n.t("sources_clone_maps"))).clicked() {
                        self.clone_deadlock_maps();
                    }
                    if self.mirror_dir().exists()
                        && ui.add_enabled(!busy, egui::Button::new(self.i18n.t("sources_delete_clone"))).clicked()
                    {
                        let _ = fs::remove_dir_all(self.mirror_dir());
                        self.refresh_workspace();
                    }
                });
                self.draw_inline_progress(ui);

                ui.add_space(10.0);
                ui.separator();
                self.draw_tools_guide(ui, false);

                ui.add_space(10.0);
                ui.separator();
                // User-added folders with their own models / animations.
                ui.strong(egui::RichText::new(self.i18n.t("sources_folders_heading")).color(theme::ACCENT_AMBER()));
                ui.label(
                    egui::RichText::new(self.i18n.t("sources_folders_hint"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
                if ui.add(theme::primary_button(&self.i18n.t("sources_add_folder"))).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        let s = folder.display().to_string();
                        if !self.cfg.user_folders.contains(&s) {
                            self.cfg.user_folders.push(s);
                            self.save_config();
                            self.refresh_workspace();
                        }
                    }
                }
                let mut remove: Option<usize> = None;
                for (i, f) in self.cfg.user_folders.clone().iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.monospace(f);
                        if ui.button("x").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.cfg.user_folders.remove(i);
                    self.save_config();
                    self.refresh_workspace();
                }
            });
        });
    }
}

impl StudioApp {
    /// Viewer page: sub-tab bar + the selected tab.
    pub(crate) fn draw_viewer_workspace(&mut self, ui: &mut egui::Ui, busy: bool) {
        let tabs: Vec<crate::ui_kit::Tab<ViewerTab>> = [
            (ViewerTab::Library, Icon::ViewInAr, "tab_library"),
            (ViewerTab::BrowseVpk, Icon::DeployedCode, "tab_browse_vpk"),
            (ViewerTab::Sounds, Icon::GraphicEq, "tab_sounds"),
            (ViewerTab::Sources, Icon::Sync, "tab_sources"),
        ]
        .into_iter()
        .map(|(t, ic, k)| crate::ui_kit::Tab::new(t, ic, self.i18n.t(k)))
        .collect();
        if let Some(t) = crate::ui_kit::tab_bar(ui, "viewer_tabs", self.viewer_tab, &tabs) {
            self.viewer_tab = t;
        }
        ui.add_space(6.0);
        self.draw_viewer_page(ui, busy);
    }
}
