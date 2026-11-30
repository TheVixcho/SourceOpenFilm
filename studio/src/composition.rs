use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::{GenericImageView, Rgba};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One editable texture belonging to the current model.
pub struct TextureSlot {
    /// File name as referenced by the GLB URI (e.g. `haze_v2_color_psd_c9873321.png`).
    pub original_name: String,
    /// Absolute path of the original PNG next to the `.glb`.
    pub original_path: PathBuf,
    /// Absolute path of the active re-skin variant, if any (under `<model_dir>/custom/`).
    pub variant_path: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// Lazily built egui preview of the currently active image (variant or original).
    preview: Option<TextureHandle>,
    preview_dirty: bool,
}

impl TextureSlot {
    fn active_path(&self) -> &Path {
        self.variant_path.as_deref().unwrap_or(&self.original_path)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CompositionMode {
    /// Flat list of textures with replace / tint / external edit (Phase 1).
    Manage,
    /// Direct 3D paint over the model (Phase 2, wired separately).
    Paint3D,
}

pub struct CompositionState {
    pub mode: CompositionMode,
    /// Directory the loaded model lives in; textures and `custom/` live here.
    pub model_dir: Option<PathBuf>,
    pub slots: Vec<TextureSlot>,
    pub selected: Option<usize>,
    // Tint controls for the selected texture.
    pub tint_rgb: [f32; 3],
    pub tint_strength: f32,
    pub brightness: f32,
    // 3D paint brush controls.
    pub brush_color: [f32; 3],
    pub brush_radius: f32,
    pub brush_opacity: f32,
    pub brush_hardness: f32,
    pub brush_erase: bool,
    /// Albedo textures actually bound to meshes of the loaded 3D scene.
    pub paintable_textures: Vec<String>,
    /// `None` = Auto (paint any surface the brush hits); `Some(name)` = lock to that texture.
    pub paint_target: Option<String>,
    /// Previous pointer position in viewport-local coordinates during an active drag stroke.
    pub last_paint_pos: Option<egui::Vec2>,
    /// Whether the active paint session has strokes that can be undone.
    pub can_undo_paint: bool,
    /// True while a live 3D paint session is active.
    pub painting: bool,
    /// Whether the live override table needs to be pushed to the viewport.
    pub overrides_dirty: bool,
}

impl Default for CompositionState {
    fn default() -> Self {
        Self {
            mode: CompositionMode::Manage,
            model_dir: None,
            slots: Vec::new(),
            selected: None,
            tint_rgb: [1.0, 1.0, 1.0],
            tint_strength: 0.5,
            brightness: 1.0,
            brush_color: [0.9, 0.2, 0.2],
            brush_radius: 18.0,
            brush_opacity: 0.85,
            brush_hardness: 0.45,
            brush_erase: false,
            paintable_textures: Vec::new(),
            paint_target: None,
            last_paint_pos: None,
            can_undo_paint: false,
            painting: false,
            overrides_dirty: false,
        }
    }
}

impl CompositionState {
    /// Rebuild the texture list from the GLB currently loaded in the viewport.
    /// Scans sibling PNGs and any existing variants under `custom/`.
    pub fn sync_to_model(&mut self, glb: Option<&PathBuf>) {
        let Some(glb) = glb else {
            self.model_dir = None;
            self.slots.clear();
            self.selected = None;
            self.paintable_textures.clear();
            self.paint_target = None;
            self.last_paint_pos = None;
            self.can_undo_paint = false;
            self.painting = false;
            return;
        };
        let dir = glb.parent().map(Path::to_path_buf);
        if self.model_dir.as_deref() == dir.as_deref() && !self.slots.is_empty() {
            return;
        }
        self.model_dir = dir.clone();
        self.slots.clear();
        self.selected = None;
        self.paintable_textures.clear();
        self.paint_target = None;
        self.last_paint_pos = None;
        self.can_undo_paint = false;
        self.painting = false;
        let Some(dir) = dir else {
            return;
        };

        let custom_dir = dir.join("custom");
        let mut names: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("png") {
                    if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                        names.push(n.to_string());
                    }
                }
            }
        }
        names.sort();

        for name in names {
            let original_path = dir.join(&name);
            let (width, height) = image::image_dimensions(&original_path).unwrap_or((0, 0));
            let variant = custom_dir.join(&name);
            let variant_path = variant.is_file().then_some(variant);
            self.slots.push(TextureSlot {
                original_name: name,
                original_path,
                variant_path,
                width,
                height,
                preview: None,
                preview_dirty: true,
            });
        }
        if !self.slots.is_empty() {
            // Prefer selecting an actual color/albedo texture over ORM/normal maps.
            let preferred = self
                .slots
                .iter()
                .position(|s| {
                    let lo = s.original_name.to_lowercase();
                    (lo.contains("_color_") || lo.contains("_tcolor_"))
                        && !lo.contains("_orm_")
                        && s.width > 1
                })
                .unwrap_or(0);
            self.selected = Some(preferred);
        }
        self.overrides_dirty = true;
    }

    /// Update the list of albedo textures bound to primitives in the 3D scene.
    pub fn sync_paintable_textures(&mut self, names: Vec<String>) {
        self.paintable_textures = names;
        if let Some(ref target) = self.paint_target {
            if !self.paintable_textures.iter().any(|n| n == target) {
                self.paint_target = None;
            }
        }
    }

    /// Build `tex_name -> (active_path, original_path)` for every paintable texture.
    pub fn paint_sources(&self) -> HashMap<String, (PathBuf, PathBuf)> {
        let mut map = HashMap::new();
        let Some(ref dir) = self.model_dir else {
            return map;
        };
        let custom_dir = dir.join("custom");
        for name in &self.paintable_textures {
            if let Some(slot) = self.slots.iter().find(|s| &s.original_name == name) {
                map.insert(
                    name.clone(),
                    (slot.active_path().to_path_buf(), slot.original_path.clone()),
                );
            } else {
                let orig = dir.join(name);
                if orig.is_file() {
                    let var = custom_dir.join(name);
                    let active = if var.is_file() { var } else { orig.clone() };
                    map.insert(name.clone(), (active, orig));
                }
            }
        }
        map
    }

    /// Current override table: original file name -> active variant path.
    pub fn override_table(&self) -> HashMap<String, PathBuf> {
        let mut map = HashMap::new();
        for s in &self.slots {
            if let Some(ref v) = s.variant_path {
                map.insert(s.original_name.clone(), v.clone());
            }
        }
        map
    }

    pub fn custom_dir(&self) -> Option<PathBuf> {
        self.model_dir.as_ref().map(|d| d.join("custom"))
    }

    /// Mark every saved `(tex_name, variant_path)` pair as modified and refresh previews.
    pub fn mark_variants(&mut self, saved: &[(String, PathBuf)]) {
        for (name, path) in saved {
            if let Some(slot) = self.slots.iter_mut().find(|s| &s.original_name == name) {
                slot.variant_path = Some(path.clone());
                slot.preview_dirty = true;
            }
        }
        if !saved.is_empty() {
            self.overrides_dirty = true;
        }
    }
}

/// Load an image file into an egui texture for preview.
fn load_preview(ctx: &egui::Context, name: &str, path: &Path) -> Option<TextureHandle> {
    let img = image::open(path).ok()?;
    // Downscale previews to keep memory bounded; textures can be 2k+.
    let img = if img.width() > 512 || img.height() > 512 {
        img.resize(512, 512, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(format!("comp_prev_{name}"), color, TextureOptions::LINEAR))
}

/// Write a tinted copy of `src` into `dst`. Multiplies the color channels by
/// `tint` blended at `strength`, then scales by `brightness`. Alpha is kept.
pub fn write_tinted_png(
    src: &Path,
    dst: &Path,
    tint: [f32; 3],
    strength: f32,
    brightness: f32,
) -> Result<(), String> {
    let img = image::open(src).map_err(|e| e.to_string())?;
    let (w, h) = img.dimensions();
    let mut out = image::RgbaImage::new(w, h);
    let s = strength.clamp(0.0, 1.0);
    for (x, y, px) in img.pixels() {
        let [r, g, b, a] = px.0;
        let apply = |c: u8, t: f32| -> u8 {
            let base = c as f32 / 255.0;
            let tinted = base * ((1.0 - s) + s * t);
            ((tinted * brightness).clamp(0.0, 1.0) * 255.0).round() as u8
        };
        out.put_pixel(
            x,
            y,
            Rgba([
                apply(r, tint[0]),
                apply(g, tint[1]),
                apply(b, tint[2]),
                a,
            ]),
        );
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    out.save(dst).map_err(|e| e.to_string())
}

pub enum CompositionAction {
    None,
    /// The override table changed; reload the viewport with these overrides.
    OverridesChanged(HashMap<String, PathBuf>),
    /// Open the given file in the system's default image editor.
    OpenExternal(PathBuf),
    Log(String),
    /// Start a live 3D paint session.
    BeginPaint,
    /// Save all painted textures in the live session into `custom/`.
    CommitPaint,
    /// Undo the last 3D paint stroke.
    UndoPaint,
    /// Discard the live paint session.
    CancelPaint,
}

pub fn draw_composition_page(
    ui: &mut egui::Ui,
    st: &mut CompositionState,
    i18n: &I18n,
) -> CompositionAction {
    let mut action = CompositionAction::None;

    if st.model_dir.is_none() || st.slots.is_empty() {
        theme::card_frame().show(ui, |ui| {
            ui.label(
                egui::RichText::new(i18n.t("comp_no_model"))
                    .color(theme::TEXT_MUTED()),
            );
        });
        return action;
    }

    // Mode switch: texture manager (Phase 1) vs 3D paint (Phase 2).
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            let ctx = ui.ctx().clone();
            for (mode, icon, key) in [
                (CompositionMode::Manage, Icon::Image, "comp_mode_manage"),
                (CompositionMode::Paint3D, Icon::Brush, "comp_mode_paint"),
            ] {
                let active = st.mode == mode;
                let lbl = i18n.t(key);
                let btn = icons::toggle_button(&ctx, active, icon, &lbl);
                if ui.add(btn).clicked() && st.mode != mode {
                    // Leaving paint mode without saving cancels the session.
                    if st.painting {
                        st.painting = false;
                        st.last_paint_pos = None;
                        action = CompositionAction::CancelPaint;
                    }
                    st.mode = mode;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(dir) = &st.model_dir {
                    let name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    ui.label(
                        egui::RichText::new(format!("· {name}"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }
            });
        });
    });

    if st.mode == CompositionMode::Manage {
        let a = draw_manage(ui, st, i18n);
        if let CompositionAction::None = action {
            action = a;
        }
    }

    // Emit override changes in both Manage and Paint3D modes.
    if st.overrides_dirty {
        if let CompositionAction::None = action {
            st.overrides_dirty = false;
            action = CompositionAction::OverridesChanged(st.override_table());
        }
    }

    action
}

/// Brush controls for the 3D paint mode. Drawn in the left panel by the caller;
/// the 3D viewport (with paint input capture) is drawn alongside it.
pub fn draw_paint_controls(
    ui: &mut egui::Ui,
    st: &mut CompositionState,
    i18n: &I18n,
) -> CompositionAction {
    let mut action = CompositionAction::None;

    theme::card_frame().show(ui, |ui| {
        ui.strong(egui::RichText::new(i18n.t("comp_mode_paint")).color(theme::ACCENT_AMBER()));
        ui.separator();

        // Texture target selector (Auto all albedo surfaces, or lock to one color texture).
        ui.horizontal(|ui| {
            ui.label(i18n.t("comp_paint_target"));
            let auto_label = i18n.t("comp_paint_auto");
            let cur = st
                .paint_target
                .clone()
                .unwrap_or_else(|| auto_label.clone());
            egui::ComboBox::from_id_salt("comp_paint_target_combo")
                .width(230.0)
                .selected_text(cur)
                .show_ui(ui, |ui| {
                    ui.add_enabled_ui(!st.painting, |ui| {
                        ui.selectable_value(&mut st.paint_target, None, auto_label.clone());
                        for name in &st.paintable_textures {
                            ui.selectable_value(
                                &mut st.paint_target,
                                Some(name.clone()),
                                name.clone(),
                            );
                        }
                    });
                });
        });

        ui.add_space(6.0);
        ui.label(egui::RichText::new(i18n.t("comp_brush")).color(theme::ACCENT_AMBER()));

        // Tool mode: Brush vs Eraser (restores original texture).
        ui.horizontal(|ui| {
            ui.selectable_value(&mut st.brush_erase, false, i18n.t("comp_tool_brush"));
            ui.selectable_value(&mut st.brush_erase, true, i18n.t("comp_tool_eraser"));
        });

        if !st.brush_erase {
            ui.horizontal(|ui| {
                ui.label(i18n.t("comp_brush_color"));
                ui.color_edit_button_rgb(&mut st.brush_color);
            });
        }
        ui.horizontal(|ui| {
            ui.label(i18n.t("comp_brush_size"));
            ui.add(egui::Slider::new(&mut st.brush_radius, 1.0..=128.0).suffix(" px"));
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("comp_brush_opacity"));
            ui.add(egui::Slider::new(&mut st.brush_opacity, 0.05..=1.0).max_decimals(2));
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("comp_brush_hardness"));
            ui.add(egui::Slider::new(&mut st.brush_hardness, 0.0..=1.0).max_decimals(2));
        });

        ui.add_space(6.0);
        if !st.painting {
            let can_start = !st.paintable_textures.is_empty();
            if ui
                .add_enabled(can_start, theme::primary_button(&i18n.t("comp_paint_start")))
                .clicked()
            {
                st.painting = true;
                st.last_paint_pos = None;
                action = CompositionAction::BeginPaint;
            }
            ui.label(
                egui::RichText::new(i18n.t("comp_paint_start_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::accent_button(&i18n.t("comp_paint_save"))).clicked() {
                    st.painting = false;
                    st.last_paint_pos = None;
                    action = CompositionAction::CommitPaint;
                }
                if ui
                    .add_enabled(st.can_undo_paint, egui::Button::new(i18n.t("comp_paint_undo")))
                    .clicked()
                {
                    action = CompositionAction::UndoPaint;
                }
                if ui.button(i18n.t("comp_paint_cancel")).clicked() {
                    st.painting = false;
                    st.last_paint_pos = None;
                    action = CompositionAction::CancelPaint;
                }
            });
            ui.label(
                egui::RichText::new(i18n.t("comp_paint_active_hint"))
                    .small()
                    .color(theme::ACCENT_GREEN()),
            );
        }
    });

    action
}

fn draw_manage(
    ui: &mut egui::Ui,
    st: &mut CompositionState,
    i18n: &I18n,
) -> CompositionAction {
    let mut action = CompositionAction::None;
    let ctx = ui.ctx().clone();

    ui.columns(2, |cols| {
        // LEFT: texture list.
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.strong(
                egui::RichText::new(i18n.t("comp_textures")).color(theme::ACCENT_AMBER()),
            );
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    for idx in 0..st.slots.len() {
                        let (name, modified) = {
                            let s = &st.slots[idx];
                            (s.original_name.clone(), s.variant_path.is_some())
                        };
                        let lbl = if modified {
                            format!("* {name}")
                        } else {
                            name.clone()
                        };
                        let is_sel = st.selected == Some(idx);
                        let text = if modified {
                            egui::RichText::new(lbl).color(theme::ACCENT_GREEN())
                        } else {
                            egui::RichText::new(lbl)
                        };
                        if ui.selectable_label(is_sel, text).clicked() {
                            st.selected = Some(idx);
                        }
                    }
                });
        });

        // RIGHT: selected texture detail + edit controls.
        theme::card_frame().show(&mut cols[1], |ui| {
            let Some(sel) = st.selected else {
                ui.label(i18n.t("comp_select_hint"));
                return;
            };

            // Build/refresh preview for the selected slot.
            {
                let slot = &mut st.slots[sel];
                if slot.preview_dirty || slot.preview.is_none() {
                    slot.preview =
                        load_preview(&ctx, &slot.original_name, slot.active_path());
                    slot.preview_dirty = false;
                }
            }

            let (name, w, h, has_variant) = {
                let s = &st.slots[sel];
                (s.original_name.clone(), s.width, s.height, s.variant_path.is_some())
            };

            ui.horizontal(|ui| {
                ui.strong(&name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{w}×{h}"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                    if has_variant {
                        ui.colored_label(theme::ACCENT_GREEN(), i18n.t("comp_reskinned"));
                    }
                });
            });
            ui.separator();

            if let Some(tex) = st.slots[sel].preview.as_ref() {
                let max = egui::vec2(ui.available_width().min(320.0), 320.0);
                let size = tex.size_vec2();
                let scale = (max.x / size.x).min(max.y / size.y).min(1.0);
                ui.vertical_centered(|ui| {
                    ui.image((tex.id(), size * scale));
                });
            }

            ui.add_space(6.0);

            // --- Tint / recolor controls ---
            ui.strong(egui::RichText::new(i18n.t("comp_tint")).color(theme::ACCENT_AMBER()));
            ui.horizontal(|ui| {
                ui.label(i18n.t("comp_tint_color"));
                ui.color_edit_button_rgb(&mut st.tint_rgb);
            });
            ui.horizontal(|ui| {
                ui.label(i18n.t("comp_tint_strength"));
                ui.add(egui::Slider::new(&mut st.tint_strength, 0.0..=1.0).max_decimals(2));
            });
            ui.horizontal(|ui| {
                ui.label(i18n.t("comp_brightness"));
                ui.add(egui::Slider::new(&mut st.brightness, 0.1..=2.0).max_decimals(2));
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::primary_button(&i18n.t("comp_apply_tint"))).clicked() {
                    if let Some(custom_dir) = st.custom_dir() {
                        let slot = &mut st.slots[sel];
                        let dst = custom_dir.join(&slot.original_name);
                        match write_tinted_png(
                            &slot.original_path,
                            &dst,
                            st.tint_rgb,
                            st.tint_strength,
                            st.brightness,
                        ) {
                            Ok(()) => {
                                slot.variant_path = Some(dst.clone());
                                slot.preview_dirty = true;
                                st.overrides_dirty = true;
                                action = CompositionAction::Log(format!(
                                    "Tinted texture saved: {}",
                                    dst.display()
                                ));
                            }
                            Err(e) => {
                                action = CompositionAction::Log(format!("Tint failed: {e}"));
                            }
                        }
                    }
                }

                if ui.button(i18n.t("comp_replace")).clicked() {
                    if let Some(file) = rfd::FileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "tga", "webp"])
                        .pick_file()
                    {
                        if let Some(custom_dir) = st.custom_dir() {
                            let slot = &mut st.slots[sel];
                            let dst = custom_dir.join(&slot.original_name);
                            let res = std::fs::create_dir_all(&custom_dir)
                                .map_err(|e| e.to_string())
                                .and_then(|_| {
                                    // Normalize to PNG at the original name so the
                                    // URI override matches regardless of source ext.
                                    image::open(&file)
                                        .map_err(|e| e.to_string())
                                        .and_then(|im| im.save(&dst).map_err(|e| e.to_string()))
                                });
                            match res {
                                Ok(()) => {
                                    slot.variant_path = Some(dst.clone());
                                    slot.preview_dirty = true;
                                    st.overrides_dirty = true;
                                    action = CompositionAction::Log(format!(
                                        "Replaced texture: {}",
                                        dst.display()
                                    ));
                                }
                                Err(e) => {
                                    action =
                                        CompositionAction::Log(format!("Replace failed: {e}"));
                                }
                            }
                        }
                    }
                }

                if ui.button(i18n.t("comp_edit_external")).clicked() {
                    // Ensure a variant exists so the user edits a copy, not the original.
                    if let Some(custom_dir) = st.custom_dir() {
                        let slot = &mut st.slots[sel];
                        let dst = custom_dir.join(&slot.original_name);
                        if slot.variant_path.is_none() {
                            let _ = std::fs::create_dir_all(&custom_dir);
                            if std::fs::copy(&slot.original_path, &dst).is_ok() {
                                slot.variant_path = Some(dst.clone());
                                slot.preview_dirty = true;
                                st.overrides_dirty = true;
                            }
                        }
                        let target = slot.variant_path.clone().unwrap_or(dst);
                        action = CompositionAction::OpenExternal(target);
                    }
                }

                if has_variant && ui.button(i18n.t("comp_revert")).clicked() {
                    let slot = &mut st.slots[sel];
                    if let Some(v) = slot.variant_path.take() {
                        let _ = std::fs::remove_file(&v);
                    }
                    slot.preview_dirty = true;
                    st.overrides_dirty = true;
                    action = CompositionAction::Log(format!("Reverted {}", name));
                }

                if ui.button(i18n.t("comp_reload_preview")).clicked() {
                    st.slots[sel].preview_dirty = true;
                }
            });
        });
    });

    action
}
