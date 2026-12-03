use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::{GenericImageView, Rgba};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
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

#[derive(Clone, Serialize, Deserialize)]
pub struct TextureLibraryPresetMeta {
    pub name: String,
    pub created_at: String,
    pub textures: Vec<String>,
}

/// One saved modified-texture composition stored inside `<hero_dir>/custom/library/<slug>/`.
/// Each hero maintains its own independent set of saved texture compositions.
pub struct TextureLibraryEntry {
    pub slug: String,
    pub name: String,
    pub dir: PathBuf,
    pub textures: Vec<String>,
    thumbs: HashMap<String, Option<TextureHandle>>,
}

impl TextureLibraryEntry {
    /// Override map `original_tex_name -> saved_preset_png_path` ready to pass to any
    /// `ViewportRenderer::set_texture_overrides` without mutating working drafts.
    pub fn override_table(&self) -> HashMap<String, PathBuf> {
        let mut map = HashMap::new();
        for tex in &self.textures {
            let p = self.dir.join(tex);
            if p.is_file() {
                map.insert(tex.clone(), p);
            }
        }
        map
    }

    /// Draw square 2D thumbnails of the modified textures stored in this composition preset.
    pub fn draw_thumbnails(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, thumb_px: f32) {
        ui.horizontal_wrapped(|ui| {
            for tex_name in &self.textures {
                let path = self.dir.join(tex_name);
                if !path.is_file() {
                    continue;
                }
                let cache_id = format!("comp_lib_{}_{}", self.dir.display(), tex_name);
                let entry = self.thumbs.entry(tex_name.clone()).or_insert_with(|| {
                    load_image_handle(ctx, &cache_id, &path, 160)
                });
                if let Some(handle) = entry.as_ref() {
                    let (w, h) = image::image_dimensions(&path).unwrap_or((0, 0));
                    let sz = egui::vec2(thumb_px, thumb_px);
                    let resp = ui.add(
                        egui::Image::new((handle.id(), sz))
                            .rounding(4.0),
                    );
                    resp.on_hover_text(format!("{tex_name} ({w}x{h})"));
                }
            }
        });
    }
}

pub fn sanitize_preset_slug(name: &str) -> String {
    let mut slug = String::new();
    let mut last_us = false;
    for ch in name.trim().chars() {
        let lc = ch.to_ascii_lowercase();
        if lc.is_ascii_alphanumeric() {
            slug.push(lc);
            last_us = false;
        } else if !last_us && !slug.is_empty() {
            slug.push('_');
            last_us = true;
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }
    if slug.is_empty() {
        "custom_look".to_string()
    } else {
        slug
    }
}

/// Scan `<model_dir>/custom/library/*/preset.json` for all saved compositions of `glb`.
pub fn list_hero_texture_library(glb: &Path) -> Vec<TextureLibraryEntry> {
    let Some(dir) = glb.parent() else {
        return Vec::new();
    };
    list_library_in_dir(&dir.join("custom").join("library"))
}

/// Import external texture files (a Deadlock texture mod, or hand-painted PNGs)
/// as a new named preset for `glb`, so people can drop in their own mods and
/// apply them to the character in the Viewer.
///
/// Each source file is matched by file name against the model's real texture
/// slots (`valid_tex_names`), so a mod that keeps the original texture names
/// applies straight away. `.vtf` is not decoded here: users export PNG/JPG from
/// their mod tools (the Deadlock mod ecosystem distributes both). Returns the
/// preset display name and how many textures were matched, or an error.
pub fn import_texture_mod(
    glb: &Path,
    preset_name: &str,
    sources: &[PathBuf],
    valid_tex_names: &[String],
) -> Result<(String, usize), String> {
    let Some(model_dir) = glb.parent() else {
        return Err("No model loaded".to_string());
    };
    if sources.is_empty() {
        return Err("No files chosen".to_string());
    }
    let lib_dir = model_dir.join("custom").join("library");
    std::fs::create_dir_all(&lib_dir).map_err(|e| e.to_string())?;

    let clean_name = if preset_name.trim().is_empty() {
        "Imported mod".to_string()
    } else {
        preset_name.trim().to_string()
    };
    let slug = format!("mod_{}", sanitize_preset_slug(&clean_name));
    let preset_dir = lib_dir.join(&slug);
    if preset_dir.exists() {
        let _ = std::fs::remove_dir_all(&preset_dir);
    }
    std::fs::create_dir_all(&preset_dir).map_err(|e| e.to_string())?;

    // Case-insensitive lookup from file stem/name to the model's real slot name.
    let match_slot = |src: &Path| -> Option<String> {
        let fname = src.file_name()?.to_str()?.to_ascii_lowercase();
        let stem = src.file_stem()?.to_str()?.to_ascii_lowercase();
        valid_tex_names.iter().find_map(|real| {
            let r = real.to_ascii_lowercase();
            let r_stem = Path::new(real)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            (r == fname || r_stem == stem || r_stem == fname).then(|| real.clone())
        })
    };

    let mut saved = Vec::new();
    for src in sources {
        if !src.is_file() {
            continue;
        }
        let ext = src
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        // Save under the model's real texture slot name so the override lines up;
        // if nothing matches, skip it (it could not be applied anyway).
        let Some(slot) = match_slot(src) else {
            continue;
        };
        let dst = preset_dir.join(&slot);
        if std::fs::copy(src, &dst).is_ok() && !saved.contains(&slot) {
            saved.push(slot);
        }
    }

    if saved.is_empty() {
        let _ = std::fs::remove_dir_all(&preset_dir);
        return Err(
            "None of the chosen files matched this character's textures. Name each file like the texture it replaces."
                .to_string(),
        );
    }
    let count = saved.len();
    let meta = TextureLibraryPresetMeta {
        name: clean_name.clone(),
        created_at: format!("{:?}", std::time::SystemTime::now()),
        textures: saved,
    };
    let meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(preset_dir.join("preset.json"), meta_json).map_err(|e| e.to_string())?;
    Ok((clean_name, count))
}

/// Return any directly active modified PNGs under `<model_dir>/custom/*.png` (working draft).
pub fn active_working_custom_table(glb: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let Some(dir) = glb.parent() else {
        return map;
    };
    let custom_dir = dir.join("custom");
    if let Ok(entries) = std::fs::read_dir(&custom_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("png") {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    map.insert(name.to_string(), p);
                }
            }
        }
    }
    map
}

fn list_library_in_dir(lib_dir: &Path) -> Vec<TextureLibraryEntry> {
    let Ok(entries) = std::fs::read_dir(lib_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let meta_path = p.join("preset.json");
        let Ok(raw) = std::fs::read_to_string(&meta_path) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<TextureLibraryPresetMeta>(&raw) else {
            continue;
        };
        let valid_textures: Vec<String> = meta
            .textures
            .into_iter()
            .filter(|t| p.join(t).is_file())
            .collect();
        if valid_textures.is_empty() {
            continue;
        }
        let slug = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("preset")
            .to_string();
        out.push(TextureLibraryEntry {
            slug,
            name: meta.name,
            dir: p,
            textures: valid_textures,
            thumbs: HashMap::new(),
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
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
    /// Dedicated hidden-parts state for Composition's 3D Paint viewport (never mutates Editor).
    pub hidden_parts: BTreeSet<String>,
    pub part_search: String,
    /// Name input when saving modified textures into this hero's library.
    pub preset_name_input: String,
    /// Saved compositions belonging to `model_dir` (`<model_dir>/custom/library/`).
    pub library_entries: Vec<TextureLibraryEntry>,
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
            hidden_parts: BTreeSet::new(),
            part_search: String::new(),
            preset_name_input: String::new(),
            library_entries: Vec::new(),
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
            self.hidden_parts.clear();
            self.part_search.clear();
            self.library_entries.clear();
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
        self.hidden_parts.clear();
        self.part_search.clear();
        self.library_entries.clear();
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
        self.refresh_library();
        if self.preset_name_input.trim().is_empty() {
            self.preset_name_input = format!("Custom {}", self.library_entries.len() + 1);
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

    pub fn library_dir(&self) -> Option<PathBuf> {
        self.custom_dir().map(|d| d.join("library"))
    }

    pub fn refresh_library(&mut self) {
        self.library_entries = self
            .library_dir()
            .map(|d| list_library_in_dir(&d))
            .unwrap_or_default();
    }

    pub fn modified_slots_count(&self) -> usize {
        self.slots.iter().filter(|s| s.variant_path.is_some()).count()
    }

    /// Save all currently modified textures for this model into its own hero texture library
    /// (`<model_dir>/custom/library/<slug>/`) so they can be viewed & applied per-character.
    pub fn save_current_to_library(&mut self, name: &str) -> Result<String, String> {
        let Some(lib_dir) = self.library_dir() else {
            return Err("No model loaded".to_string());
        };
        let modified: Vec<(String, PathBuf)> = self
            .slots
            .iter()
            .filter_map(|s| s.variant_path.as_ref().map(|p| (s.original_name.clone(), p.clone())))
            .collect();
        if modified.is_empty() {
            return Err("No modified textures to save yet".to_string());
        }
        let clean_name = if name.trim().is_empty() {
            format!("Custom {}", self.library_entries.len() + 1)
        } else {
            name.trim().to_string()
        };
        let slug = sanitize_preset_slug(&clean_name);
        let preset_dir = lib_dir.join(&slug);
        if preset_dir.exists() {
            let _ = std::fs::remove_dir_all(&preset_dir);
        }
        std::fs::create_dir_all(&preset_dir).map_err(|e| e.to_string())?;

        let mut saved_names = Vec::with_capacity(modified.len());
        for (orig_name, src_path) in modified {
            if src_path.is_file() {
                let dst = preset_dir.join(&orig_name);
                std::fs::copy(&src_path, &dst).map_err(|e| e.to_string())?;
                saved_names.push(orig_name);
            }
        }
        if saved_names.is_empty() {
            let _ = std::fs::remove_dir_all(&preset_dir);
            return Err("No modified PNG files found on disk".to_string());
        }
        let meta = TextureLibraryPresetMeta {
            name: clean_name.clone(),
            created_at: format!("{:?}", std::time::SystemTime::now()),
            textures: saved_names,
        };
        let meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
        std::fs::write(preset_dir.join("preset.json"), meta_json).map_err(|e| e.to_string())?;

        self.refresh_library();
        self.preset_name_input = format!("Custom {}", self.library_entries.len() + 1);
        Ok(clean_name)
    }

    /// Load a saved hero texture preset from the library into active working `custom/` slots.
    pub fn load_library_preset(&mut self, idx: usize) -> Result<String, String> {
        let Some(entry) = self.library_entries.get(idx) else {
            return Err("Preset not found".to_string());
        };
        let Some(custom_dir) = self.custom_dir() else {
            return Err("No model loaded".to_string());
        };
        let entry_name = entry.name.clone();
        let entry_dir = entry.dir.clone();
        let entry_textures = entry.textures.clone();

        std::fs::create_dir_all(&custom_dir).map_err(|e| e.to_string())?;
        // Clear previous direct working PNGs inside `custom/` without touching `custom/library/`.
        if let Ok(existing) = std::fs::read_dir(&custom_dir) {
            for e in existing.flatten() {
                let p = e.path();
                if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("png") {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        for slot in &mut self.slots {
            slot.variant_path = None;
            slot.preview_dirty = true;
        }
        for tex_name in &entry_textures {
            let src = entry_dir.join(tex_name);
            let dst = custom_dir.join(tex_name);
            if src.is_file() {
                std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
                if let Some(slot) = self.slots.iter_mut().find(|s| &s.original_name == tex_name) {
                    slot.variant_path = Some(dst);
                    slot.preview_dirty = true;
                }
            }
        }
        self.overrides_dirty = true;
        Ok(entry_name)
    }

    /// Remove a saved composition preset from this hero's library.
    pub fn delete_library_preset(&mut self, idx: usize) -> Result<String, String> {
        let Some(entry) = self.library_entries.get(idx) else {
            return Err("Preset not found".to_string());
        };
        let name = entry.name.clone();
        if entry.dir.is_dir() {
            std::fs::remove_dir_all(&entry.dir).map_err(|e| e.to_string())?;
        }
        self.refresh_library();
        Ok(name)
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

/// Shared image decoder for texture previews & hero library thumbnails.
fn load_image_handle(
    ctx: &egui::Context,
    cache_id: &str,
    path: &Path,
    max_dim: u32,
) -> Option<TextureHandle> {
    let img = image::open(path).ok()?;
    let img = if img.width() > max_dim || img.height() > max_dim {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(cache_id, color, TextureOptions::LINEAR))
}

/// Load an image file into an egui texture for preview.
fn load_preview(ctx: &egui::Context, name: &str, path: &Path) -> Option<TextureHandle> {
    load_image_handle(ctx, &format!("comp_prev_{name}"), path, 512)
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
    /// Save modified composition textures into this hero's texture library.
    SaveToLibrary(String),
    /// Apply a saved preset from this hero's texture library into working composition.
    LoadLibraryPreset(usize),
    /// Delete a saved preset from this hero's texture library.
    DeleteLibraryPreset(usize),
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
            ui.separator();
            // Save current modified textures into this hero's texture library.
            let mod_count = st.modified_slots_count();
            let can_save_lib = !st.painting && mod_count > 0;
            ui.label(i18n.t("comp_save_lib_name"));
            ui.add(
                egui::TextEdit::singleline(&mut st.preset_name_input)
                    .desired_width(140.0),
            );
            if ui
                .add_enabled(can_save_lib, icons::accent_button(&ctx, Icon::Save, &i18n.t("comp_save_lib_btn")))
                .on_disabled_hover_text(i18n.t("comp_save_lib_empty"))
                .clicked()
            {
                let name = st.preset_name_input.clone();
                if matches!(action, CompositionAction::None) {
                    action = CompositionAction::SaveToLibrary(name);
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

        // Per-hero saved texture compositions strip (with actual 2D texture thumbnails).
        if !st.library_entries.is_empty() {
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(
                    egui::RichText::new(i18n.t("comp_hero_lib_heading"))
                        .small()
                        .color(theme::ACCENT_AMBER()),
                );
                ui.label(
                    egui::RichText::new(format!("({})", st.library_entries.len()))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });
            let ctx = ui.ctx().clone();
            let mut load_idx: Option<usize> = None;
            let mut del_idx: Option<usize> = None;
            egui::ScrollArea::horizontal()
                .id_salt("comp_hero_lib_scroll")
                .max_height(88.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (idx, entry) in st.library_entries.iter_mut().enumerate() {
                            theme::card_frame().show(ui, |ui| {
                                ui.set_min_width(175.0);
                                ui.horizontal(|ui| {
                                    ui.strong(&entry.name);
                                    ui.label(
                                        egui::RichText::new(format!("({} tex)", entry.textures.len()))
                                            .small()
                                            .color(theme::TEXT_MUTED()),
                                    );
                                });
                                entry.draw_thumbnails(ui, &ctx, 38.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(!st.painting, egui::Button::new(i18n.t("comp_lib_load")).small())
                                        .clicked()
                                    {
                                        load_idx = Some(idx);
                                    }
                                    if ui
                                        .add_enabled(!st.painting, icons::icon_button(&ctx, Icon::Delete, 13.0, theme::TEXT_MUTED()))
                                        .on_hover_text(i18n.t("comp_lib_delete"))
                                        .clicked()
                                    {
                                        del_idx = Some(idx);
                                    }
                                });
                            });
                        }
                    });
                });
            if let Some(i) = load_idx {
                if matches!(action, CompositionAction::None) {
                    action = CompositionAction::LoadLibraryPreset(i);
                }
            } else if let Some(i) = del_idx {
                if matches!(action, CompositionAction::None) {
                    action = CompositionAction::DeleteLibraryPreset(i);
                }
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sof_comp_test_{}_{}",
            label,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_tiny_png(path: &Path, rgba: [u8; 4]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let img = image::RgbaImage::from_pixel(4, 4, Rgba(rgba));
        img.save(path).unwrap();
    }

    #[test]
    fn sanitize_slug_normalizes_names() {
        assert_eq!(sanitize_preset_slug("Red Oni Haze!"), "red_oni_haze");
        assert_eq!(sanitize_preset_slug("   "), "custom_look");
        assert_eq!(sanitize_preset_slug("Gold-Blue_v2"), "gold_blue_v2");
    }

    #[test]
    fn hero_texture_library_saves_lists_loads_and_isolates_per_hero() {
        let root = temp_dir("hero_lib");
        let haze_dir = root.join("heroes/haze");
        let astro_dir = root.join("heroes/astro");
        std::fs::create_dir_all(&haze_dir).unwrap();
        std::fs::create_dir_all(&astro_dir).unwrap();

        let haze_glb = haze_dir.join("haze.glb");
        let astro_glb = astro_dir.join("astro.glb");
        std::fs::write(&haze_glb, b"glb").unwrap();
        std::fs::write(&astro_glb, b"glb").unwrap();

        write_tiny_png(&haze_dir.join("haze_v2_color_psd.png"), [20, 20, 20, 255]);
        write_tiny_png(&astro_dir.join("astro_v2_color_psd.png"), [180, 90, 30, 255]);

        // Modify Haze's texture in working custom/ and save into Haze's library.
        let mut st = CompositionState::default();
        st.sync_to_model(Some(&haze_glb));
        assert_eq!(st.slots.len(), 1);
        let custom_haze = haze_dir.join("custom/haze_v2_color_psd.png");
        write_tiny_png(&custom_haze, [220, 40, 40, 255]);
        st.mark_variants(&[("haze_v2_color_psd.png".to_string(), custom_haze.clone())]);

        let saved_name = st.save_current_to_library("Crimson Haze").unwrap();
        assert_eq!(saved_name, "Crimson Haze");

        // Haze's hero library has Crimson Haze; Astro's hero library remains completely empty.
        let haze_lib = list_hero_texture_library(&haze_glb);
        assert_eq!(haze_lib.len(), 1);
        assert_eq!(haze_lib[0].name, "Crimson Haze");
        assert!(haze_lib[0].override_table().contains_key("haze_v2_color_psd.png"));
        assert!(list_hero_texture_library(&astro_glb).is_empty());

        // Clearing active custom PNG then loading Crimson Haze from library restores it.
        let _ = std::fs::remove_file(&custom_haze);
        st.slots[0].variant_path = None;
        let loaded = st.load_library_preset(0).unwrap();
        assert_eq!(loaded, "Crimson Haze");
        assert!(custom_haze.is_file());
        assert!(st.slots[0].variant_path.is_some());

        // Deleting removes it cleanly from Haze's library.
        let deleted = st.delete_library_preset(0).unwrap();
        assert_eq!(deleted, "Crimson Haze");
        assert!(list_hero_texture_library(&haze_glb).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
