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
use crate::ui_kit::{self, Tone};
use crate::*;
use theme::{radius, size, space};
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

        self.draw_library_header(ui);
        if self.library.cat != LibCat::Backgrounds && self.game_catalog.source == super::game_catalog::LibSource::Game {
            self.draw_game_catalog(ui);
            return;
        }

        // Build the card list for the current category.
        struct Card {
            key: PathBuf,
            label: String,
            badge: Option<(&'static str, Tone)>,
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
                        badge: Some(("lib2_badge_layout", Tone::Accent)),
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
                        badge: Some(("lib2_badge_map", Tone::Neutral)),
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
                    let badge = if picked.is_look {
                        Some(("lib2_badge_look", Tone::Accent))
                    } else if picked.is_skin {
                        Some(("lib2_badge_skin", Tone::Warning))
                    } else {
                        None
                    };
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
                        badge: Some(("lib2_badge_vfx", Tone::Accent)),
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
            if q.is_empty() {
                ui_kit::empty_state(ui, Icon::Category, &self.i18n.t("lib2_empty_title"), &self.i18n.t("lib2_empty"));
            } else {
                ui_kit::empty_state(ui, Icon::Search, &self.i18n.t("lib_no_matches"), &self.i18n.t("lib_no_matches_body"));
            }
            return;
        }
        let pending = self.library.queue.len() + self.library.job.is_some() as usize;
        if pending > 0 {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::caption(self.i18n.tf("lib2_generating", "count", pending)));
            });
            ui.add_space(space::XS);
        }

        let card_w = size::THUMB;
        let gap = space::SM;
        let cols = ((ui.available_width() + gap) / (card_w + gap)).floor().max(1.0) as usize;
        let placeholder = match self.library.cat {
            LibCat::Backgrounds => Icon::Landscape,
            LibCat::Characters => Icon::Person,
            LibCat::Props => Icon::ViewInAr,
            LibCat::Vfx => Icon::AutoAwesome,
        };
        let wardrobe_lbl = self.i18n.t("wardrobe");
        let wardrobe_tip = self.i18n.t("wardrobe_tip");
        let card_tip = self.i18n.t("lib2_card_tip");
        let mut double_clicked: Option<LibPayload> = None;
        egui::ScrollArea::vertical().id_salt("editor_library_grid").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("editor_library_cards").spacing([gap, gap]).show(ui, |ui| {
                for (i, card) in cards.into_iter().enumerate() {
                    let tex = self.lib_thumb(&ctx, &card.key, card.source);
                    let waiting = tex.is_none() && self.thumb_pending(&card.key);
                    let selected = self.editor.bg_path.as_ref() == Some(&card.key)
                        || self.editor.active_model_glb.as_ref() == Some(&card.key);
                    let badge = card.badge.map(|(k, tone)| (self.i18n.t(k), tone));
                    let id = egui::Id::new(("lib_card", &card.key));
                    let label = card.label.clone();
                    let mut picked_outfit: Option<(String, PathBuf)> = None;
                    let mut double = false;
                    ui.vertical(|ui| {
                        let resp = ui
                            .dnd_drag_source(id, card.payload.clone(), |ui| {
                                paint_thumb_card(
                                    ui,
                                    &ThumbCard {
                                        tex: tex.as_ref(),
                                        label: &label,
                                        badge: badge.clone(),
                                        status: None,
                                        placeholder,
                                        waiting,
                                        selected,
                                        fit: false,
                                    },
                                )
                            });
                        let resp = resp.response | resp.inner;
                        double = resp.double_clicked();
                        resp.on_hover_text(format!("{label}\n{card_tip}"));
                        if let Some((hero, choices, current)) = &card.wardrobe {
                            if choices.len() > 1 {
                                let shown = choices.iter().find(|c| &c.0 == current).map(|c| c.1.clone()).unwrap_or_default();
                                egui::ComboBox::from_id_salt(("wardrobe", hero))
                                    .width(card_w)
                                    .selected_text(theme::caption(format!("{wardrobe_lbl} {shown}")))
                                    .show_ui(ui, |ui| {
                                        for (k, l) in choices {
                                            if ui.selectable_label(k == current, l).clicked() && k != current {
                                                picked_outfit = Some((hero.clone(), k.clone()));
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text(&wardrobe_tip);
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

    /// Library header: category tabs, search, source switch and import actions.
    fn draw_library_header(&mut self, ui: &mut egui::Ui) {
        use super::game_catalog::LibSource;
        let tabs: Vec<ui_kit::Tab<LibCat>> = [
            (LibCat::Backgrounds, Icon::Public, "lib2_backgrounds"),
            (LibCat::Characters, Icon::Person, "lib2_characters"),
            (LibCat::Props, Icon::ViewInAr, "lib2_props"),
            (LibCat::Vfx, Icon::AutoAwesome, "lib2_vfx"),
        ]
        .into_iter()
        .map(|(c, ic, k)| ui_kit::Tab::new(c, ic, self.i18n.t(k)))
        .collect();
        if let Some(c) = ui_kit::tab_bar(ui, "library_cats", self.library.cat, &tabs) {
            self.library.cat = c;
        }
        ui.add_space(space::SM);
        ui_kit::search_field(ui, &mut self.library.search, &self.i18n.t("lib2_search"));
        ui.add_space(space::SM);
        let game = self.library.cat != LibCat::Backgrounds && self.game_catalog.source == LibSource::Game;
        if self.library.cat != LibCat::Backgrounds {
            let src_tabs = [
                ui_kit::Tab::new(LibSource::Mine, Icon::Folder, self.i18n.t("gc_src_mine")),
                ui_kit::Tab::new(LibSource::Game, Icon::DeployedCode, self.i18n.t("gc_src_game")),
            ];
            if let Some(s) = ui_kit::segmented(ui, self.game_catalog.source, &src_tabs) {
                self.game_catalog.source = s;
            }
            ui.add_space(space::XS);
        }
        ui_kit::hint(ui, self.i18n.t(if game { "gc_src_game_tip" } else { "lib2_hint" }));
        if self.library.cat == LibCat::Characters {
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                self.draw_skin_import_button(ui);
                self.draw_blend_skin_button(ui);
            });
        }
        ui.add_space(space::SM);
    }

    /// True while a card's thumbnail is queued or being rendered.
    fn thumb_pending(&self, key: &Path) -> bool {
        self.library.queue.iter().any(|(g, _)| g == key)
            || matches!(&self.library.job, Some(ThumbJob::Loading { glb, .. } | ThumbJob::Capturing { glb, .. }) if glb == key)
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

/// One thumbnail card of the Library grids (user assets and game catalog).
pub(crate) struct ThumbCard<'a> {
    pub(crate) tex: Option<&'a egui::TextureHandle>,
    pub(crate) label: &'a str,
    /// Badge over the thumbnail's top-left corner (kind / origin).
    pub(crate) badge: Option<(String, Tone)>,
    /// Status icon over the top-right corner (e.g. already extracted).
    pub(crate) status: Option<(Icon, Tone)>,
    /// Icon shown while there is no thumbnail.
    pub(crate) placeholder: Icon,
    /// A thumbnail is being made (spinner instead of the placeholder).
    pub(crate) waiting: bool,
    pub(crate) selected: bool,
    /// Letterbox the image (square sprites) instead of filling the 16:9 frame.
    pub(crate) fit: bool,
}

/// Size of a [`ThumbCard`]: `size::THUMB` wide, 16:9 thumbnail + one text line.
pub(crate) fn thumb_card_size(ui: &egui::Ui) -> egui::Vec2 {
    let text_h = ui.fonts(|f| f.row_height(&theme::font_compact()));
    egui::vec2(size::THUMB, size::THUMB * 9.0 / 16.0 + space::XS * 3.0 + text_h)
}

/// Small pill painted over an image (card badges). Returns its rectangle.
pub(crate) fn paint_overlay_badge(painter: &egui::Painter, min: egui::Pos2, text: &str, tone: Tone) -> egui::Rect {
    let ink = if tone == Tone::Neutral { theme::OVERLAY_TEXT() } else { tone.color() };
    let g = painter.layout_no_wrap(text.to_string(), theme::font_strong_compact(), ink);
    let r = egui::Rect::from_min_size(min, egui::vec2(g.size().x + space::SM * 1.5, g.size().y + space::XXS * 2.0));
    painter.rect_filled(r, radius::PILL, theme::OVERLAY_BG());
    painter.galley(r.center() - g.size() * 0.5, g, ink);
    r
}

/// Paints a [`ThumbCard`]: hover lifts the card and fills it with
/// `HOVER_FILL`; selection draws an accent border; the name is truncated.
/// Returns the card's click response (double-click to use).
pub(crate) fn paint_thumb_card(ui: &mut egui::Ui, card: &ThumbCard) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(thumb_card_size(ui), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hovered = ui.rect_contains_pointer(rect);
    let lift = if hovered { space::XXS } else { 0.0 };
    let body = rect.translate(egui::vec2(0.0, -lift));
    let p = ui.painter();
    if hovered {
        p.rect_filled(body.translate(egui::vec2(0.0, lift + space::XXS)), radius::LG, theme::with_alpha(theme::SCRIM(), 60));
    }
    p.rect_filled(body, radius::LG, if hovered { theme::HOVER_FILL() } else { theme::BG_CARD() });
    let stroke = if card.selected {
        egui::Stroke::new(1.5_f32, theme::ACCENT_BLUE())
    } else if hovered {
        egui::Stroke::new(1.0_f32, theme::with_alpha(theme::ACCENT_BLUE(), 120))
    } else {
        egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
    };

    let pad = space::XS;
    let thumb = egui::Rect::from_min_size(
        body.min + egui::vec2(pad, pad),
        egui::vec2(body.width() - pad * 2.0, (body.width() - pad * 2.0) * 9.0 / 16.0),
    );
    let tp = ui.painter_at(thumb);
    tp.rect_filled(thumb, radius::MD, theme::BG_DARK());
    match card.tex {
        Some(t) => {
            let dst = if card.fit {
                let sz = t.size_vec2();
                let scale = (thumb.width() / sz.x).min(thumb.height() / sz.y);
                egui::Rect::from_center_size(thumb.center(), sz * scale)
            } else {
                thumb
            };
            egui::Image::from_texture(egui::load::SizedTexture::from_handle(t))
                .rounding(radius::MD)
                .paint_at(ui, dst);
        }
        None if card.waiting => {
            let sr = egui::Rect::from_center_size(thumb.center(), egui::Vec2::splat(size::ICON_LG));
            ui.put(sr, egui::Spinner::new().size(size::ICON_LG).color(theme::ACCENT_BLUE()));
        }
        None => {
            let ir = egui::Rect::from_center_size(thumb.center(), egui::Vec2::splat(size::ICON_LG));
            icons::image(ui.ctx(), card.placeholder, size::ICON_LG, theme::TEXT_FAINT()).paint_at(ui, ir);
        }
    }
    if let Some((text, tone)) = &card.badge {
        paint_overlay_badge(&tp, thumb.min + egui::vec2(space::XS, space::XS), text, *tone);
    }
    if let Some((icon, tone)) = card.status {
        let c = egui::pos2(thumb.right() - space::XS - size::ICON * 0.5, thumb.top() + space::XS + size::ICON * 0.5);
        tp.circle_filled(c, size::ICON * 0.5 + space::XXS, theme::OVERLAY_BG());
        let ir = egui::Rect::from_center_size(c, egui::Vec2::splat(size::ICON));
        icons::image(ui.ctx(), icon, size::ICON, tone.color()).paint_at(ui, ir);
    }

    let text_w = body.width() - pad * 2.0;
    let ink = if card.selected { theme::ACCENT_BLUE() } else { theme::TEXT_PRIMARY() };
    let mut job = egui::text::LayoutJob::simple_singleline(card.label.to_string(), theme::font_compact(), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
    let galley = ui.fonts(|f| f.layout_job(job));
    let ty = thumb.bottom() + (body.bottom() - thumb.bottom() - galley.size().y) * 0.5;
    ui.painter().galley(egui::pos2(thumb.left(), ty), galley, ink);
    ui.painter().rect_stroke(body, radius::LG, stroke);
    resp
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
