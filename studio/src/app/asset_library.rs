//! Editor → Library: video-editor style asset browser. Backgrounds (maps and
//! Background Builder layouts), characters, props and VFX are shown as a
//! searchable thumbnail grid; drag a card onto the Editor viewport (or
//! double-click it) to load / place it.
//!
//! Thumbnails are cached as PNGs in `assets/_thumbs/` (git-ignored with the
//! rest of `assets/`). Models are rendered in the background by a dedicated
//! offscreen renderer, one at a time; maps are captured from the Editor the
//! first time they finish loading (their skybox is shown until then).

use crate::backgrounds::SavedBackgroundRef;
use crate::*;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LibCat {
    Backgrounds,
    Characters,
    Props,
    Vfx,
}

/// Drag & drop payload from a library card.
#[derive(Clone)]
pub(crate) enum LibPayload {
    Map(PathBuf),
    SavedBackground(SavedBackgroundRef),
    Model(PathBuf),
    /// A model dressed in a saved Composition texture look (`texture_looks` key).
    ModelLook(PathBuf, String),
    Vfx(LocalParticleAsset),
    /// A model / VFX of the game VPK, extracted on drop (`game_catalog`).
    GameModel(String),
    GameVfx(String),
}

pub(crate) enum ThumbState {
    Ready(egui::TextureHandle),
    Failed,
}

enum ThumbJob {
    Loading { glb: PathBuf, out: PathBuf, since: Instant },
    Capturing { glb: PathBuf, out: PathBuf, done_before: u64, since: Instant },
}

pub(crate) struct LibraryState {
    pub(crate) cat: LibCat,
    pub(crate) search: String,
    pub(crate) thumbs: HashMap<PathBuf, ThumbState>,
    queue: VecDeque<(PathBuf, PathBuf)>,
    job: Option<ThumbJob>,
    pub(crate) settings: Arc<Mutex<ViewportSettings>>,
    pub(crate) renderer: Option<Arc<Mutex<ViewportRenderer>>>,
    /// A drop (or double-click) waiting to be applied: payload + world drop point.
    pub(crate) pending_drop: Option<(LibPayload, Option<glam::Vec3>)>,
    /// Characters: outfit picked in each hero's wardrobe (hero → outfit key).
    pub(crate) wardrobe: HashMap<String, PathBuf>,
}

impl LibraryState {
    pub(crate) fn new(settings: Arc<Mutex<ViewportSettings>>, renderer: Option<Arc<Mutex<ViewportRenderer>>>) -> Self {
        Self {
            cat: LibCat::Backgrounds,
            search: String::new(),
            thumbs: HashMap::new(),
            queue: VecDeque::new(),
            job: None,
            settings,
            renderer,
            pending_drop: None,
            wardrobe: HashMap::new(),
        }
    }
}

/// Stable cache file for an asset thumbnail (path + size + mtime).
pub(crate) fn thumb_file(root: &Path, asset: &Path) -> PathBuf {
    let meta = fs::metadata(asset).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in asset.to_string_lossy().bytes().chain(size.to_le_bytes()).chain(mtime.to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    root.join("assets").join("_thumbs").join(format!("{h:016x}.png"))
}

/// Full maps only (`<name>/<name>.glb`), not their hundreds of exported pieces.
pub(crate) fn full_maps(maps: &[PathBuf]) -> Vec<PathBuf> {
    let full: Vec<PathBuf> = maps
        .iter()
        .filter(|p| {
            let dir = p.parent().and_then(|d| d.file_name()).and_then(|s| s.to_str()).map(|s| s.to_lowercase());
            let stem = p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_lowercase());
            dir.is_some() && dir == stem
        })
        .cloned()
        .collect();
    if full.is_empty() {
        maps.to_vec()
    } else {
        full
    }
}

fn load_png_texture(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let img = image::open(path).ok()?.thumbnail(320, 180).to_rgba8();
    let (w, h) = img.dimensions();
    let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture(format!("lib_thumb_{}", path.display()), ci, egui::TextureOptions::LINEAR))
}

impl StudioApp {
    /// Set the Editor background (menu, library drop, saved layouts) with the
    /// automatic map setup (entities, lights, shadows).
    pub(crate) fn set_editor_background(&mut self, kind: BackgroundKind, path: Option<PathBuf>) {
        self.pending_editor_bg = None;
        self.editor.bg_kind = kind;
        self.editor.bg_path = path.clone();
        if kind == BackgroundKind::Env3D {
            if let Some(ref p) = path {
                if viewport3d::is_hideout_map(p) {
                    self.editor.env_scale = 1.0;
                    self.editor.env_rot_y = 0.0;
                    let origin = viewport3d::hideout_lobby_env_origin(1.0, 0.0);
                    self.editor.env_pos = origin;
                    let mut vp = self.viewport_settings.lock().unwrap();
                    vp.env_scale = 1.0;
                    vp.env_rot_y = 0.0;
                    vp.env_pos = origin;
                    vp.use_map_lights = true;
                    viewport3d::frame_camera_on_lobby_origin(&mut vp);
                }
            }
        }
        self.request_viewport_background(kind, path.clone());
        match (kind, path) {
            (BackgroundKind::Env3D, Some(p)) => self.begin_map_auto_setup(&p),
            _ => self.clear_map_auto_setup(),
        }
    }

    /// Thumbnail texture for an asset (loading it from cache or queueing generation).
    pub(crate) fn lib_thumb(&mut self, ctx: &egui::Context, key: &Path, source: ThumbSource) -> Option<egui::TextureHandle> {
        if let Some(st) = self.library.thumbs.get(key) {
            return match st {
                ThumbState::Ready(t) => Some(t.clone()),
                ThumbState::Failed => None,
            };
        }
        let root = self.root();
        let (file, generate) = match source {
            ThumbSource::Image(p) => (Some(p), false),
            ThumbSource::Model => {
                let f = thumb_file(&root, key);
                (Some(f), true)
            }
            ThumbSource::Captured { file, fallback } => {
                if file.is_file() {
                    (Some(file), false)
                } else {
                    (fallback, false)
                }
            }
        };
        match file {
            Some(f) if f.is_file() => {
                let tex = load_png_texture(ctx, &f);
                let st = tex.clone().map(ThumbState::Ready).unwrap_or(ThumbState::Failed);
                self.library.thumbs.insert(key.to_path_buf(), st);
                tex
            }
            Some(f) if generate => {
                if !self.library.queue.iter().any(|(g, _)| g == key)
                    && !matches!(&self.library.job, Some(ThumbJob::Loading { glb, .. } | ThumbJob::Capturing { glb, .. }) if glb == key)
                {
                    self.library.queue.push_back((key.to_path_buf(), f));
                }
                None
            }
            _ => None,
        }
    }

    /// Drive background thumbnail generation (one model at a time).
    pub(crate) fn pump_thumbnails(&mut self, ctx: &egui::Context) {
        let Some(renderer) = self.library.renderer.clone() else { return };
        let settings = Arc::clone(&self.library.settings);
        match self.library.job.take() {
            None => {
                if let Some((glb, out)) = self.library.queue.pop_front() {
                    {
                        let mut vp = settings.lock().unwrap();
                        vp.bg_kind = BackgroundKind::None;
                        vp.use_editor_channels = false;
                        vp.use_map_lights = false;
                        vp.auto_rotate = false;
                        vp.playing = false;
                        vp.current_time = 0.0;
                        vp.render_mode = RenderMode::Deadlock;
                    }
                    if let Ok(mut r) = renderer.lock() {
                        r.request_load(glb.clone());
                    }
                    self.library.job = Some(ThumbJob::Loading { glb, out, since: Instant::now() });
                }
            }
            Some(ThumbJob::Loading { glb, out, since }) => {
                let (loaded, failed) = {
                    let vp = settings.lock().unwrap();
                    (
                        vp.loading_glb.is_none() && vp.loaded_glb.as_ref() == Some(&glb),
                        vp.load_error.is_some() && vp.loading_glb.is_none(),
                    )
                };
                if failed || since.elapsed().as_secs() > 90 {
                    self.library.thumbs.insert(glb, ThumbState::Failed);
                } else if loaded {
                    let bounds = renderer.lock().ok().and_then(|r| r.scene_bounds());
                    let (_, radius) = bounds.unwrap_or((glam::Vec3::Y, 1.0));
                    {
                        let mut vp = settings.lock().unwrap();
                        vp.yaw = 0.55;
                        vp.pitch = 0.10;
                        vp.pan_x = 0.0;
                        vp.pan_y = 0.0;
                        vp.pan_z = 0.0;
                        vp.fov_deg = 35.0;
                        vp.distance = (radius * 2.9).clamp(0.4, 400.0);
                    }
                    let done_before = renderer.lock().map(|r| r.captures_done()).unwrap_or(0);
                    if let Some(parent) = out.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if let Ok(mut r) = renderer.lock() {
                        r.enqueue_capture(viewport3d::CaptureRequest { w: 320, h: 180, out: out.clone() });
                    }
                    self.library.job = Some(ThumbJob::Capturing { glb, out, done_before, since: Instant::now() });
                } else {
                    self.library.job = Some(ThumbJob::Loading { glb, out, since });
                }
            }
            Some(ThumbJob::Capturing { glb, out, done_before, since }) => {
                let done = renderer.lock().map(|r| r.captures_done()).unwrap_or(0);
                if done > done_before {
                    let st = load_png_texture(ctx, &out).map(ThumbState::Ready).unwrap_or(ThumbState::Failed);
                    self.library.thumbs.insert(glb, st);
                    if let Ok(mut r) = renderer.lock() {
                        r.request_clear_scene();
                    }
                } else if since.elapsed().as_secs() > 30 {
                    self.library.thumbs.insert(glb, ThumbState::Failed);
                } else {
                    self.library.job = Some(ThumbJob::Capturing { glb, out, done_before, since });
                }
            }
        }
        if self.library.job.is_some() || !self.library.queue.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    /// Editor → Library tab body.
    pub(crate) fn draw_editor_library(
        &mut self,
        ui: &mut egui::Ui,
        local_glbs: &[PathBuf],
        local_maps: &[PathBuf],
        local_particles: &[LocalParticleAsset],
    ) {
        let ctx = ui.ctx().clone();
        let root = self.root();
        self.pump_thumbnails(&ctx);

        // Hidden 1×1 paint callback: lets the offscreen thumbnail renderer run GL work.
        if let Some(ref r) = self.library.renderer {
            let r = Arc::clone(r);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 1.0), egui::Sense::hover());
            let cb = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                if let Ok(mut g) = r.lock() {
                    g.pump(painter.gl());
                }
            });
            ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
        }

        theme::card_frame().show(ui, |ui| {
            let tabs: Vec<crate::ui_kit::Tab<LibCat>> = [
                (LibCat::Backgrounds, Icon::Public, "lib2_backgrounds"),
                (LibCat::Characters, Icon::Person, "lib2_characters"),
                (LibCat::Props, Icon::ViewInAr, "lib2_props"),
                (LibCat::Vfx, Icon::AutoAwesome, "lib2_vfx"),
            ]
            .into_iter()
            .map(|(c, ic, k)| crate::ui_kit::Tab::new(c, ic, self.i18n.t(k)))
            .collect();
            if let Some(c) = crate::ui_kit::tab_bar(ui, "library_cats", self.library.cat, &tabs) {
                self.library.cat = c;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.library.search)
                    .hint_text(self.i18n.t("lib2_search"))
                    .desired_width(f32::INFINITY),
            );
            ui.label(egui::RichText::new(self.i18n.t("lib2_hint")).small().color(theme::TEXT_MUTED()));
            if self.library.cat != LibCat::Backgrounds {
                ui.horizontal(|ui| {
                    use super::game_catalog::LibSource;
                    let src = &mut self.game_catalog.source;
                    ui.selectable_value(src, LibSource::Mine, self.i18n.t("gc_src_mine"));
                    ui.selectable_value(src, LibSource::Game, self.i18n.t("gc_src_game"))
                        .on_hover_text(self.i18n.t("gc_src_game_tip"));
                });
            }
            if self.library.cat == LibCat::Characters {
                self.draw_skin_import_button(ui);
                self.draw_blend_skin_button(ui);
            }
        });
        if self.library.cat != LibCat::Backgrounds && self.game_catalog.source == super::game_catalog::LibSource::Game {
            self.draw_game_catalog(ui);
            return;
        }

        // Build the card list for the current category.
        struct Card {
            key: PathBuf,
            label: String,
            badge: Option<&'static str>,
            source: ThumbSource,
            payload: LibPayload,
            /// Characters: `(hero, [(outfit key, label)], picked key)`.
            wardrobe: Option<(String, Vec<(PathBuf, String)>, PathBuf)>,
        }
        let q = self.library.search.trim().to_lowercase();
        let matches = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let mut cards: Vec<Card> = Vec::new();
        match self.library.cat {
            LibCat::Backgrounds => {
                for s in self.bg_builder.saved.clone() {
                    if !matches(&s.name) {
                        continue;
                    }
                    let thumb = s.sofbg.parent().map(|d| d.join("thumb.png")).unwrap_or_default();
                    let fallback = s.map.as_ref().map(|m| thumb_file(&root, m));
                    cards.push(Card {
                        key: s.sofbg.clone(),
                        label: s.name.clone(),
                        badge: Some("BG"),
                        source: ThumbSource::Captured { file: thumb, fallback },
                        payload: LibPayload::SavedBackground(s),
                        wardrobe: None,
                    });
                }
                for m in full_maps(local_maps) {
                    let name = m.file_stem().and_then(|s| s.to_str()).unwrap_or("map").to_string();
                    if !matches(&name) {
                        continue;
                    }
                    let sky = m.parent().map(|d| d.join("skybox_ft.png")).filter(|p| p.is_file());
                    cards.push(Card {
                        key: m.clone(),
                        label: name,
                        badge: Some("MAP"),
                        source: ThumbSource::Captured { file: thumb_file(&root, &m), fallback: sky },
                        payload: LibPayload::Map(m),
                        wardrobe: None,
                    });
                }
            }
            LibCat::Characters => {
                let heroes: Vec<PathBuf> =
                    local_glbs.iter().filter(|g| Self::glb_matches_category(g, LibCategory::Heroes)).cloned().collect();
                let wardrobes = super::wardrobe::build_wardrobes(&heroes, |g| {
                    crate::composition::list_hero_texture_library(g)
                        .into_iter()
                        .map(|e| (e.dir.clone(), e.name.clone(), editor::texture_looks::preset_key(&e.slug)))
                        .collect()
                });
                let original = self.i18n.t("wardrobe_original");
                for (hero, outfits) in wardrobes {
                    if !matches(&hero) && !outfits.iter().any(|o| o.label.as_deref().is_some_and(&matches)) {
                        continue;
                    }
                    let picked = self
                        .library
                        .wardrobe
                        .get(&hero)
                        .and_then(|k| outfits.iter().find(|o| &o.key == k))
                        .unwrap_or(&outfits[0])
                        .clone();
                    let source = if picked.is_look {
                        ThumbSource::Captured { file: picked.key.join("thumb.png"), fallback: Some(thumb_file(&root, &picked.glb)) }
                    } else {
                        ThumbSource::Model
                    };
                    let choices = outfits.iter().map(|o| (o.key.clone(), o.label.clone().unwrap_or_else(|| original.clone()))).collect();
                    let badge = if picked.is_look { Some("TEX") } else if picked.is_skin { Some("SKIN") } else { None };
                    let label = match &picked.label {
                        Some(l) => format!("{hero} · {l}"),
                        None => hero.clone(),
                    };
                    cards.push(Card {
                        key: if picked.is_look { picked.key.clone() } else { picked.glb.clone() },
                        label,
                        badge,
                        source,
                        payload: picked.payload.clone(),
                        wardrobe: Some((hero, choices, picked.key.clone())),
                    });
                }
            }
            LibCat::Props => {
                for g in local_glbs {
                    if Self::glb_matches_category(g, LibCategory::Heroes) || !Self::glb_matches_category(g, LibCategory::Props) {
                        continue;
                    }
                    let name = super::skin_import::model_card_label(g);
                    if !matches(&name) {
                        continue;
                    }
                    cards.push(Card {
                        key: g.clone(),
                        label: name,
                        badge: None,
                        source: ThumbSource::Model,
                        payload: LibPayload::Model(g.clone()),
                        wardrobe: None,
                    });
                }
            }
            LibCat::Vfx => {
                for a in local_particles {
                    if !matches(&a.name) {
                        continue;
                    }
                    let key = a.dir.join(&a.name);
                    cards.push(Card {
                        key,
                        label: a.name.clone(),
                        badge: Some("VFX"),
                        source: match a.sprite_png.clone() {
                            Some(p) => ThumbSource::Image(p),
                            None => ThumbSource::Captured { file: PathBuf::new(), fallback: None },
                        },
                        payload: LibPayload::Vfx(a.clone()),
                        wardrobe: None,
                    });
                }
            }
        }

        if cards.is_empty() {
            ui.label(egui::RichText::new(self.i18n.t("lib2_empty")).color(theme::TEXT_MUTED()));
            return;
        }
        let pending = self.library.queue.len() + self.library.job.is_some() as usize;
        if pending > 0 {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new(self.i18n.tf("lib2_generating", "count", pending)).small().color(theme::TEXT_MUTED()));
            });
        }

        let card_w = 124.0;
        let thumb_h = card_w * 9.0 / 16.0;
        let cols = ((ui.available_width() + 6.0) / (card_w + 8.0)).floor().max(1.0) as usize;
        let mut double_clicked: Option<LibPayload> = None;
        egui::ScrollArea::vertical().id_salt("editor_library_grid").show(ui, |ui| {
            egui::Grid::new("editor_library_cards").spacing([8.0, 8.0]).show(ui, |ui| {
                for (i, card) in cards.into_iter().enumerate() {
                    let tex = self.lib_thumb(&ctx, &card.key, card.source);
                    let id = egui::Id::new(("lib_card", &card.key));
                    let label = card.label.clone();
                    let badge = card.badge;
                    let mut picked_outfit: Option<(String, PathBuf)> = None;
                    let mut double = false;
                    ui.vertical(|ui| {
                    let resp = ui
                        .dnd_drag_source(id, card.payload.clone(), |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(card_w);
                                let (r, _) = ui.allocate_exact_size(egui::vec2(card_w, thumb_h), egui::Sense::hover());
                                let p = ui.painter_at(r);
                                p.rect_filled(r, 5.0, theme::BG_WIDGET());
                                match &tex {
                                    Some(t) => {
                                        p.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                                    }
                                    None => {
                                        p.text(r.center(), egui::Align2::CENTER_CENTER, "…", crate::theme::font_heading(), theme::TEXT_MUTED());
                                    }
                                }
                                if let Some(b) = badge {
                                    let br = egui::Rect::from_min_size(r.left_top() + egui::vec2(4.0, 4.0), egui::vec2(30.0, 14.0));
                                    p.rect_filled(br, 3.0, egui::Color32::from_black_alpha(170));
                                    p.text(br.center(), egui::Align2::CENTER_CENTER, b, crate::theme::font_mono_compact(), theme::ACCENT_AMBER());
                                }
                                p.rect_stroke(r, 5.0, egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
                                ui.add(egui::Label::new(egui::RichText::new(&label).small()).truncate());
                            });
                        })
                        .response;
                    double = resp.double_clicked();
                    resp.on_hover_text(format!("{label}\n{}", self.i18n.t("lib2_card_tip")));
                    if let Some((hero, choices, current)) = &card.wardrobe {
                        if choices.len() > 1 {
                            let shown = choices.iter().find(|c| &c.0 == current).map(|c| c.1.clone()).unwrap_or_default();
                            egui::ComboBox::from_id_salt(("wardrobe", hero))
                                .width(card_w - 8.0)
                                .selected_text(egui::RichText::new(format!("{} {shown}", self.i18n.t("wardrobe"))).small())
                                .show_ui(ui, |ui| {
                                    for (k, l) in choices {
                                        if ui.selectable_label(k == current, l).clicked() && k != current {
                                            picked_outfit = Some((hero.clone(), k.clone()));
                                        }
                                    }
                                })
                                .response
                                .on_hover_text(self.i18n.t("wardrobe_tip"));
                        }
                    }
                    });
                    if double {
                        double_clicked = Some(card.payload.clone());
                    }
                    if let Some((hero, k)) = picked_outfit {
                        self.library.wardrobe.insert(hero, k);
                    }
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
        });
        if let Some(p) = double_clicked {
            self.library.pending_drop = Some((p, None));
        }
    }

    /// Apply a library drop / double-click.
    pub(crate) fn apply_library_drop(&mut self) {
        let Some((payload, at)) = self.library.pending_drop.take() else { return };
        let target = {
            let vp = self.viewport_settings.lock().unwrap();
            glam::Vec3::new(vp.pan_x, 0.0, vp.pan_z)
        };
        let pos = at.unwrap_or(target);
        match payload {
            LibPayload::Map(m) => self.set_editor_background(BackgroundKind::Env3D, Some(m)),
            LibPayload::SavedBackground(bg) => self.apply_saved_background_to_editor(&bg),
            LibPayload::Model(glb) => {
                let active_empty = self.editor.active_model_glb.is_none() && self.editor.clips.is_empty();
                if !active_empty {
                    self.editor.add_channel();
                }
                self.editor.set_active_model(Some(glb.clone()));
                self.editor.char_pos = pos.to_array();
                self.sync_editor_channel_pool();
                Self::push_log(&self.state, format!("Added {} to the scene.", glb.display()));
            }
            LibPayload::ModelLook(glb, look) => {
                let active_empty = self.editor.active_model_glb.is_none() && self.editor.clips.is_empty();
                if !active_empty {
                    self.editor.add_channel();
                }
                self.editor.set_active_model(Some(glb.clone()));
                self.editor.char_pos = pos.to_array();
                let idx = self.editor.active_channel;
                self.editor.set_channel_texture_look(idx, Some(look));
                self.sync_editor_channel_pool();
                Self::push_log(&self.state, format!("Added {} with a saved texture look.", glb.display()));
            }
            LibPayload::GameModel(v) | LibPayload::GameVfx(v) => {
                self.place_game_asset(&v, Some(pos));
            }
            LibPayload::Vfx(asset) => {
                let end_f = self.editor.total_frames.max(60);
                let emitters = asset.to_emitters([pos.x, pos.y + 1.0, pos.z], end_f);
                self.viewport_settings.lock().unwrap().particles.extend(emitters);
                Self::push_log(&self.state, format!("Added VFX '{}'.", asset.name));
            }
        }
    }

    /// Store a map thumbnail from the Editor once a map is loaded (first time only).
    pub(crate) fn capture_map_thumbnail(&mut self, map: &Path) {
        let out = thumb_file(&self.root(), map);
        if out.is_file() {
            return;
        }
        if let Some(parent) = out.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut g) = r.lock() {
                g.enqueue_capture(viewport3d::CaptureRequest { w: 320, h: 180, out });
            }
        }
        self.library.thumbs.remove(map);
    }
}

/// Where a card's thumbnail comes from.
pub(crate) enum ThumbSource {
    /// An image on disk (VFX sprite).
    Image(PathBuf),
    /// Rendered by the background thumbnail renderer (characters / props).
    Model,
    /// A captured PNG (map / saved background) with an optional fallback image.
    Captured { file: PathBuf, fallback: Option<PathBuf> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_maps_are_listed() {
        let maps = vec![
            PathBuf::from("/a/assets/maps/dl_hideout/dl_hideout.glb"),
            PathBuf::from("/a/assets/maps/dl_hideout/n0_lr0_agg_merge_boiler_01_0.glb"),
            PathBuf::from("/a/assets/maps/dl_midtown/dl_midtown.glb"),
        ];
        let full = full_maps(&maps);
        assert_eq!(full.len(), 2);
        assert!(full.iter().all(|p| !p.to_string_lossy().contains("agg_merge")));
    }

    #[test]
    fn thumb_file_is_stable_and_unique_per_asset() {
        let root = Path::new("/r");
        let a = thumb_file(root, Path::new("/x/a.glb"));
        assert_eq!(a, thumb_file(root, Path::new("/x/a.glb")));
        assert_ne!(a, thumb_file(root, Path::new("/x/b.glb")));
        assert!(a.starts_with("/r/assets/_thumbs"));
    }
}
