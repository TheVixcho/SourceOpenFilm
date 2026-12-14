//! Preview pieces shared by the Library and the VPK Explorer: the viewport
//! header and canvas, loading / empty overlays, and the particle details
//! section. Also the Library's inspector (preview + textures + animations).

use crate::animator::{source_chips, source_counts, AnimSource};
use super::{row_split, trunc};
use crate::ui_kit::{self, Section, Tone};
use crate::*;
use theme::{radius, size, space};

/// Header row above a preview viewport: title and subject on the left,
/// grid / turntable toggles and the shading menu on the right.
pub(super) fn viewport_toolbar(
    ui: &mut egui::Ui,
    i18n: &I18n,
    id_salt: &str,
    title: &str,
    subject: Option<&str>,
    vp: &mut ViewportSettings,
) {
    ui.horizontal(|ui| {
        ui.set_min_height(size::CONTROL);
        row_split(
            ui,
            |ui| {
                ui.label(theme::heading(title));
                if let Some(s) = subject {
                    trunc(ui, theme::muted(s)).on_hover_text(s);
                }
            },
            |ui| {
                render_mode_menu(ui, id_salt, &mut vp.render_mode, RenderMode::ALL, i18n);
                ui_kit::icon_toggle_value(ui, &mut vp.show_grid, Icon::GridOn, &i18n.t("vp_grid"));
                ui_kit::icon_toggle_value(ui, &mut vp.auto_rotate, Icon::Rotate360, &i18n.t("vp_autorotate"));
            },
        );
    });
    ui.add_space(space::XS);
}

/// Allocates the viewport rectangle (full width, `height` high) with orbit /
/// pan / zoom handling.
pub(super) fn viewport_canvas(ui: &mut egui::Ui, height: f32, vp: &mut ViewportSettings) -> egui::Rect {
    let size = egui::vec2(ui.available_width().max(size::THUMB), height.max(size::THUMB));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    handle_orbit_pan_zoom(ui, &response, vp);
    rect
}

/// Paints a renderer into `rect` (`clean`: no editor overlays).
pub(super) fn paint_renderer(ui: &egui::Ui, rect: egui::Rect, renderer: &Arc<Mutex<ViewportRenderer>>, clean: bool) {
    let renderer = Arc::clone(renderer);
    let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
        let v = info.viewport_in_pixels();
        if let Ok(mut guard) = renderer.lock() {
            let r = [v.left_px, v.from_bottom_px, v.width_px, v.height_px];
            if clean {
                guard.paint_clean(painter.gl(), r);
            } else {
                guard.paint(painter.gl(), r);
            }
        }
    });
    ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}

/// Empty viewport: dark surface with a centred icon and wrapped hint.
pub(super) fn paint_canvas_placeholder(ui: &egui::Ui, rect: egui::Rect, icon: Option<Icon>, text: &str) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, radius::MD, theme::BG_DARK());
    let wrap = (rect.width() - space::XL * 2.0).max(size::THUMB);
    let galley = painter.layout(text.to_string(), theme::font_body(), theme::TEXT_MUTED(), wrap);
    let icon_h = if icon.is_some() { size::ICON_XL + space::SM } else { 0.0 };
    let top = rect.center().y - (icon_h + galley.size().y) * 0.5;
    if let Some(ic) = icon {
        let ir = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, top + size::ICON_XL * 0.5),
            egui::Vec2::splat(size::ICON_XL),
        );
        icons::image(ui.ctx(), ic, size::ICON_XL, theme::TEXT_FAINT()).paint_at(ui, ir);
    }
    let pos = egui::pos2(rect.center().x - galley.size().x * 0.5, top + icon_h);
    painter.galley(pos, galley, theme::TEXT_MUTED());
}

/// "Loading <name>…" pill over the centre of a viewport.
pub(super) fn loading_pill(ui: &egui::Ui, rect: egui::Rect, i18n: &I18n, name: &str) {
    ui_kit::overlay_pill(
        ui,
        rect.center(),
        egui::Align2::CENTER_CENTER,
        Some(Icon::Sync),
        &format!("{} {}…", i18n.t("vp_loading"), name),
        Tone::Accent,
    );
}

impl StudioApp {
    /// Particle details (sprite, colour, blend mode, emitter values) and the
    /// "add to Editor" action, as an inspector section.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_particle_details(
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
        let title = i18n.t("lib_part_details");
        Section::new("viewer_particle_details", &title).icon(Icon::AutoAwesome).show(ui, |ui| {
            ui.horizontal(|ui| {
                // Sprite texture thumbnail (if extracted)
                if let Some(ref sp) = asset.sprite_png {
                    let cached_ok = thumb_cache.as_ref().map(|(p, _)| p == sp).unwrap_or(false);
                    if !cached_ok {
                        if let Ok(im) = image::open(sp) {
                            let rgba = im.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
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
                            egui::Image::new((hnd.id(), egui::Vec2::splat(size::ICON_XL)))
                                .rounding(radius::SM),
                        )
                        .on_hover_text(sp.display().to_string());
                    }
                }
                ui.vertical(|ui| {
                    ui.label(theme::strong(&asset.name));
                    if let Some(ref vp) = asset.vpk_path {
                        trunc(ui, theme::caption(vp)).on_hover_text(vp);
                    }
                });
            });
            ui.add_space(space::XS);
            ui_kit::property_row(ui, &i18n.t("lib_part_color"), |ui| {
                // The particle's own colour (data, not a UI colour).
                let swatch: egui::Color32 = egui::Rgba::from_rgb(
                    asset.color[0].clamp(0.0, 1.0),
                    asset.color[1].clamp(0.0, 1.0),
                    asset.color[2].clamp(0.0, 1.0),
                )
                .into();
                let (sr, _) = ui.allocate_exact_size(egui::Vec2::splat(size::ICON), egui::Sense::hover());
                ui.painter().rect_filled(sr, radius::SM, swatch);
                let blend = if asset.additive { i18n.t("lib_part_additive") } else { i18n.t("lib_part_alpha") };
                ui_kit::badge(ui, &blend, Tone::Neutral);
            });
            ui_kit::property_row(ui, &i18n.t("lib_part_count"), |ui| ui.label(asset.count.to_string()));
            ui_kit::property_row(ui, &i18n.t("lib_part_radius"), |ui| ui.label(format!("{:.2} m", asset.scale)));
            ui_kit::property_row(ui, &i18n.t("lib_part_speed"), |ui| ui.label(format!("{:.1}", asset.speed)));
            ui_kit::property_row(ui, &i18n.t("lib_part_life"), |ui| ui.label(format!("{:.1} s", asset.lifetime)));
            ui.add_space(space::SM);
            if ui
                .add(ui_kit::Btn::secondary(i18n.t("lib_part_add_editor")).icon(Icon::AutoAwesome))
                .clicked()
            {
                let end_f = editor_total_frames.max(60);
                let emitters = asset.to_emitters([char_pos[0], char_pos[1] + 1.0, char_pos[2]], end_f);
                viewport_settings.lock().unwrap().particles.extend(emitters);
                Self::push_log(state, format!("Added particle '{}' to Editor.", asset.name));
            }
        });
    }

    /// Library inspector (right side panel): independent 3D preview with its own
    /// renderer/settings (never affects the Editor's model), then the previewed
    /// asset's textures and animations, or the particle details.
    pub(crate) fn draw_preview_viewport(&mut self, ui: &mut egui::Ui) {
        let settings = Arc::clone(&self.preview_settings);
        let subject = self
            .library_preview_glb
            .as_ref()
            .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string))
            .or_else(|| self.library_preview_particle.as_ref().map(|p| p.name.clone()));
        let rect = {
            let mut vp = settings.lock().unwrap();
            viewport_toolbar(ui, &self.i18n, "library_vp", &self.i18n.t("lib_preview"), subject.as_deref(), &mut vp);
            if let Some(ref err) = vp.load_error {
                ui_kit::callout(ui, Tone::Danger, Icon::Error, err.clone());
                ui.add_space(space::XS);
            }
            let has_details = self.library_preview_glb.is_some() || self.library_preview_particle.is_some();
            let h = if has_details {
                (ui.available_width() * 0.85).min(ui.available_height() * 0.6)
            } else {
                ui.available_height()
            };
            viewport_canvas(ui, h, &mut vp)
        };

        if subject.is_none() {
            paint_canvas_placeholder(ui, rect, Some(Icon::ViewInAr), &self.i18n.t("vp_empty"));
        } else if let Some(ref renderer) = self.preview_renderer {
            paint_renderer(ui, rect, renderer, false);
            let loading_name = settings
                .lock()
                .ok()
                .and_then(|g| g.loading_glb.clone())
                .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(ToString::to_string));
            if let Some(fname) = loading_name {
                loading_pill(ui, rect, &self.i18n, &fname);
            }
        } else {
            paint_canvas_placeholder(ui, rect, Some(Icon::ViewInAr), &self.i18n.t("vp_empty"));
        }
        ui.add_space(space::SM);

        egui::ScrollArea::vertical()
            .id_salt("lib_inspector_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Particle details when previewing an extracted particle.
                if let Some(ref part) = self.library_preview_particle {
                    let ctx = ui.ctx().clone();
                    Self::draw_particle_details(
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
                if let Some(lib_glb) = self.library_preview_glb.clone() {
                    if let Some(g) = self.draw_library_outfits(ui, &lib_glb) {
                        self.select_library_glb(g);
                        return;
                    }
                    if self.draw_library_looks(ui, &lib_glb) {
                        self.request_paint_load(lib_glb);
                        self.page = WorkspacePage::Composition;
                        return;
                    }
                    self.draw_library_animations(ui);
                }
            });
    }

    fn set_preview_overrides(&self, table: std::collections::HashMap<String, PathBuf>) {
        if let Some(ref r) = self.preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.set_texture_overrides(table);
            }
        }
    }

    /// Textures section: original look, the working draft and the hero's saved
    /// Composition presets (with thumbnails), plus texture-mod import. Returns
    /// true when "open in Composition" was clicked.
    fn draw_library_looks(&mut self, ui: &mut egui::Ui, lib_glb: &Path) -> bool {
        let mut jump_to_comp = false;
        let title = self.i18n.t("lib_hero_tex_heading");
        let open_tip = self.i18n.t("lib_hero_tex_open_comp_tip");
        let count = self.library_hero_textures.len().to_string();
        Section::new("viewer_lib_looks", &title)
            .icon(Icon::Brush)
            .subtitle(count)
            .show_with_actions(
                ui,
                |ui| {
                    if ui_kit::icon_button_sm(ui, Icon::Brush, &open_tip).clicked() {
                        jump_to_comp = true;
                    }
                },
                |ui| self.draw_library_looks_body(ui, lib_glb),
            );
        jump_to_comp
    }

    fn draw_library_looks_body(&mut self, ui: &mut egui::Ui, lib_glb: &Path) {
        let ctx = ui.ctx().clone();
        let working_draft = composition::active_working_custom_table(lib_glb);
        let active_slug = self.library_active_preset_slug.clone();

        let is_orig = active_slug.is_none();
        let original = self.i18n.t("lib_hero_tex_original");
        if ui_kit::list_row(ui, "lib_look_original", is_orig, |ui, _| {
            ui.add(icons::image(ui.ctx(), Icon::Face, size::ICON, theme::TEXT_MUTED()));
            trunc(ui, original);
        })
        .clicked()
            && !is_orig
        {
            self.library_active_preset_slug = None;
            self.set_preview_overrides(std::collections::HashMap::new());
        }
        if !working_draft.is_empty() {
            let is_draft = active_slug.as_deref() == Some("__working_custom__");
            let draft = self.i18n.t("lib_hero_tex_draft");
            let n = working_draft.len().to_string();
            if ui_kit::list_row(ui, "lib_look_draft", is_draft, |ui, _| {
                ui.add(icons::image(ui.ctx(), Icon::Edit, size::ICON, theme::TEXT_MUTED()));
                row_split(ui, |ui| { trunc(ui, draft); }, |ui| { ui.label(theme::caption(n)); });
            })
            .clicked()
            {
                self.library_active_preset_slug = Some("__working_custom__".to_string());
                self.set_preview_overrides(working_draft.clone());
            }
        }

        let mut apply_idx: Option<usize> = None;
        if self.library_hero_textures.is_empty() {
            ui.add_space(space::XS);
            ui_kit::hint(ui, self.i18n.t("lib_hero_tex_empty"));
        } else {
            let active_lbl = self.i18n.t("lib_hero_tex_active");
            let preview_tip = self.i18n.t("lib_hero_tex_preview");
            for (idx, entry) in self.library_hero_textures.iter_mut().enumerate() {
                let is_active = active_slug.as_deref() == Some(entry.slug.as_str());
                let n = self.i18n.tf("lib_tex_count", "count", entry.textures.len());
                let name = entry.name.clone();
                let row = ui_kit::list_row(ui, ("lib_look", idx), is_active, |ui, _| {
                    ui.add(icons::image(ui.ctx(), Icon::Texture, size::ICON, theme::TEXT_MUTED()));
                    row_split(
                        ui,
                        |ui| {
                            trunc(ui, theme::strong(&name));
                        },
                        |ui| {
                            if is_active {
                                ui_kit::badge(ui, &active_lbl, Tone::Accent);
                            }
                            ui.label(theme::caption(&n));
                        },
                    );
                });
                if row.on_hover_text(&preview_tip).clicked() {
                    apply_idx = Some(idx);
                }
                ui.horizontal(|ui| {
                    ui.add_space(space::LG + space::SM);
                    ui.vertical(|ui| entry.draw_thumbnails(ui, &ctx, size::CONTROL));
                });
            }
        }
        if let Some(i) = apply_idx {
            if let Some(entry) = self.library_hero_textures.get(i) {
                let table = entry.override_table();
                self.library_active_preset_slug = Some(entry.slug.clone());
                self.set_preview_overrides(table);
            }
        }

        // Import a Deadlock texture mod or hand-painted PNGs and apply
        // them to this character (saved as a reusable preset above).
        ui.add_space(space::SM);
        if ui
            .add(
                ui_kit::Btn::secondary(self.i18n.t("lib_tex_import_mod"))
                    .icon(Icon::UploadFile)
                    .tooltip(self.i18n.t("lib_tex_import_mod_tip")),
            )
            .clicked()
        {
            self.import_library_texture_mod(lib_glb);
        }
        ui_kit::hint(ui, self.i18n.t("lib_tex_import_hint"));
        if let Some((ref msg, is_err)) = self.library_status {
            ui.add_space(space::XS);
            if is_err {
                ui_kit::callout(ui, Tone::Danger, Icon::Error, msg.clone());
            } else {
                ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, msg.clone());
            }
        }
    }

    fn import_library_texture_mod(&mut self, lib_glb: &Path) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter(self.i18n.t("lib_tex_filter"), &["png", "jpg", "jpeg", "webp"])
            .set_title(self.i18n.t("lib_tex_import_mod"))
            .pick_files()
        else {
            return;
        };
        let valid: Vec<String> = self
            .preview_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|g| g.paintable_tex_names())
            .unwrap_or_default();
        match composition::import_texture_mod(lib_glb, "Imported mod", &files, &valid) {
            Ok((name, n)) => {
                self.refresh_library_hero_textures();
                // Apply the freshly imported preset right away.
                if let Some(entry) = self.library_hero_textures.iter().find(|e| e.name == name) {
                    let table = entry.override_table();
                    self.library_active_preset_slug = Some(entry.slug.clone());
                    self.set_preview_overrides(table);
                }
                self.library_status = Some((self.i18n.tf("lib_tex_import_ok", "count", n), false));
            }
            Err(e) => {
                self.library_status = Some((e, true));
            }
        }
    }

    /// Animations section: play / pause and the list of the previewed model's clips.
    fn draw_library_animations(&mut self, ui: &mut egui::Ui) {
        let anims: Vec<(String, f32)> = self
            .preview_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|g| g.loaded_anim_names())
            .unwrap_or_default();
        if anims.is_empty() {
            return;
        }
        let settings = Arc::clone(&self.preview_settings);
        let (playing, active) = {
            let pv = settings.lock().unwrap();
            (pv.playing, pv.active_anim_name.clone())
        };
        let counts = source_counts(&anims, &self.editor.included_clips);
        let included = &self.editor.included_clips;
        let source = &mut self.preview_anim_source;
        let i18n = &self.i18n;
        let title = self.i18n.t("lib_cat_animations");
        let tip = if playing { self.i18n.t("vp_pause") } else { self.i18n.t("vp_play") };
        let mut toggle_play = false;
        let mut pick: Option<(String, f32)> = None;
        Section::new("viewer_lib_anims", &title)
            .icon(Icon::Animation)
            .subtitle(anims.len().to_string())
            .show_with_actions(
                ui,
                |ui| {
                    let icon = if playing { Icon::Pause } else { Icon::PlayArrow };
                    if ui_kit::icon_toggle_sm(ui, icon, playing, &tip).clicked() {
                        toggle_play = true;
                    }
                },
                |ui| {
                    source_chips(ui, source, i18n, Some(counts));
                    ui.add_space(space::XS);
                    for (name, dur) in anims.iter().filter(|(n, _)| AnimSource::of(n, included) == *source) {
                        let short = name.rsplit('/').next().unwrap_or(name).to_string();
                        let sel = active.as_deref() == Some(name.as_str());
                        let resp = ui_kit::list_row(ui, ("lib_anim", name.as_str()), sel, |ui, _| {
                            row_split(
                                ui,
                                |ui| {
                                    trunc(ui, short.clone());
                                },
                                |ui| {
                                    ui.label(theme::caption(format!("{dur:.1} s")));
                                },
                            );
                        });
                        if resp.on_hover_text(name).clicked() {
                            pick = Some((name.clone(), *dur));
                        }
                    }
                },
            );
        let mut pv = settings.lock().unwrap();
        if toggle_play {
            pv.playing = !pv.playing;
        }
        if let Some((name, dur)) = pick {
            pv.active_anim_name = Some(name);
            pv.current_time = 0.0;
            pv.anim_duration = dur.max(0.01);
            pv.playing = true;
        }
    }
}
