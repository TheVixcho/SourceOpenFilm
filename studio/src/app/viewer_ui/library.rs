//! Viewer → Library: searchable list of the user's extracted models, maps,
//! animations and particles in the centre; the selected asset's 3D preview,
//! textures and animations in a resizable inspector on the right.

use super::{row_split, trunc};
use crate::animator::AnimSource;
use crate::app::wardrobe::{build_wardrobes, hero_key};
use crate::ui_kit::{self, Section, Tone};
use crate::*;
use theme::{size, space};

/// Kind of a Library row (badge, icon, search tag).
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Hero,
    Prop,
    Anim,
    Map,
    Model,
    Fx,
}

impl RowKind {
    fn of(path: &Path) -> Self {
        let s = path.to_string_lossy().replace('\\', "/").to_lowercase();
        if s.contains("/heroes/") {
            RowKind::Hero
        } else if s.contains("/props/") {
            RowKind::Prop
        } else if s.contains("/animations/") {
            RowKind::Anim
        } else if s.contains("/maps/") {
            RowKind::Map
        } else {
            RowKind::Model
        }
    }

    /// Untranslated tag (search matches it as well as the translated badge).
    fn tag(self) -> &'static str {
        match self {
            RowKind::Hero => "hero",
            RowKind::Prop => "prop",
            RowKind::Anim => "anim",
            RowKind::Map => "map",
            RowKind::Model => "model",
            RowKind::Fx => "fx",
        }
    }

    fn i18n_key(self) -> &'static str {
        match self {
            RowKind::Hero => "lib_tag_hero",
            RowKind::Prop => "lib_tag_prop",
            RowKind::Anim => "lib_tag_anim",
            RowKind::Map => "lib_tag_map",
            RowKind::Model => "lib_tag_model",
            RowKind::Fx => "lib_tag_fx",
        }
    }

    fn icon(self) -> Icon {
        match self {
            RowKind::Hero => Icon::Person,
            RowKind::Prop => Icon::ViewInAr,
            RowKind::Anim => Icon::Animation,
            RowKind::Map => Icon::Public,
            RowKind::Model => Icon::Category,
            RowKind::Fx => Icon::AutoAwesome,
        }
    }
}

enum LibRow {
    Model(PathBuf, RowKind),
    Particle(LocalParticleAsset),
    /// A saved Animator clip: display name and clip name.
    Dance(String, String),
    /// One imported hero: folder name, display name, imported skins.
    Hero(String, String, usize),
}

/// The glb named after its folder is the whole baked map (`dl_hideout/dl_hideout.glb`);
/// the other glbs in a map folder are its fragments. Files outside `maps/` pass.
fn is_full_map(p: &Path) -> bool {
    let norm = p.to_string_lossy().replace('\\', "/").to_lowercase();
    if !norm.contains("/maps/") {
        return true;
    }
    let dir = p.parent().and_then(|d| d.file_name()).and_then(|s| s.to_str()).map(|s| s.to_lowercase());
    let stem = p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_lowercase());
    dir.is_some() && dir == stem
}

/// i18n key naming a known map, by its folder name.
fn map_name_key(stem: &str) -> Option<&'static str> {
    match stem {
        "dl_hideout" => Some("map_name_hideout"),
        "dl_hideout_winter" => Some("map_name_hideout_winter"),
        "dl_midtown" => Some("map_name_midtown"),
        _ => None,
    }
}

impl StudioApp {
    /// Row label of a model: a map gets its game name, anything else its file name.
    fn model_row_name(&self, g: &Path, kind: RowKind) -> String {
        let file = g.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if kind != RowKind::Map {
            return file;
        }
        let stem = g.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        map_name_key(&stem).map(|k| self.i18n.t(k)).unwrap_or(file)
    }

    pub(crate) fn draw_category_filter(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
            for (cat, key) in [
                (LibCategory::Roster, "lib_cat_roster"),
                (LibCategory::All, "lib_cat_all"),
                (LibCategory::Maps, "lib_cat_maps"),
                (LibCategory::Props, "lib_cat_props"),
                (LibCategory::Particles, "lib_cat_particles"),
                (LibCategory::Animations, "lib_cat_animations"),
            ] {
                ui_kit::chip_value(ui, &mut self.lib_category, cat, &self.i18n.t(key));
            }
        });
        if self.lib_category == LibCategory::Animations {
            ui.add_space(space::XS);
            crate::animator::source_chips(ui, &mut self.lib_anim_source, &self.i18n, None);
        }
    }

    fn library_rows(&mut self) -> Vec<LibRow> {
        let (glbs, maps, particles) = {
            let g = self.state.lock().unwrap();
            (g.local_glbs.clone(), g.local_maps.clone(), g.local_particles.clone())
        };
        let q = self.search_query.to_lowercase();
        let mut rows: Vec<LibRow> = Vec::new();
        if self.lib_category == LibCategory::Roster {
            // One card per hero; its skins are picked in the inspector.
            let root = self.root();
            let mut heroes: std::collections::BTreeMap<String, usize> = Default::default();
            for g in glbs.iter().filter(|g| Self::glb_matches_category(g, LibCategory::Roster)) {
                let skins = heroes.entry(hero_key(g)).or_insert(0);
                *skins += usize::from(super::super::skin_import::skin_of(g).is_some());
            }
            rows = heroes.into_iter().map(|(k, skins)| LibRow::Hero(k.clone(), self.roster.name(&root, &k), skins)).collect();
            rows.sort_by_cached_key(|r| match r {
                LibRow::Hero(_, name, _) => name.to_lowercase(),
                _ => String::new(),
            });
        } else if self.lib_category != LibCategory::Particles
            && (self.lib_category != LibCategory::Animations || self.lib_anim_source == AnimSource::Mine)
        {
            for g in glbs {
                // Skins are not rows of their own: they are chosen per hero in the inspector.
                if super::super::skin_import::skin_of(&g).is_some() {
                    continue;
                }
                // A map is one row: its fragments (props, triggers, nodes) stay out of the list.
                if Self::glb_matches_category(&g, LibCategory::Maps) && !is_full_map(&g) {
                    continue;
                }
                if Self::glb_matches_category(&g, self.lib_category) {
                    let kind = RowKind::of(&g);
                    rows.push(LibRow::Model(g, kind));
                }
            }
            if matches!(self.lib_category, LibCategory::All | LibCategory::Maps) {
                for m in maps.into_iter().filter(|m| is_full_map(m)) {
                    if !rows.iter().any(|r| matches!(r, LibRow::Model(p, _) if p == &m)) {
                        rows.push(LibRow::Model(m, RowKind::Map));
                    }
                }
            }
        }
        if self.lib_category == LibCategory::Animations {
            if self.lib_anim_source == AnimSource::Game {
                // The clips of the hero in the preview.
                rows.extend(self.preview_clips().into_iter().filter(|(n, _)| !n.starts_with("custom/")).map(|(n, _)| {
                    LibRow::Dance(n.rsplit('/').next().unwrap_or(&n).to_string(), n)
                }));
            } else {
                let included = self.lib_anim_source == AnimSource::Included;
                let saved = self.saved_custom_anims.iter().filter(|e| e.is_builtin == included);
                rows.extend(saved.map(|e| LibRow::Dance(e.anim.name.clone(), e.anim.clip_name())));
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
                LibRow::Hero(key, name, _) => key.to_lowercase().contains(&q) || name.to_lowercase().contains(&q),
                LibRow::Dance(name, _) => name.to_lowercase().contains(&q),
                LibRow::Model(p, kind) => {
                    let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                    n.contains(&q)
                        || self.model_row_name(p, *kind).to_lowercase().contains(&q)
                        || kind.tag().contains(&q)
                        || self.i18n.t(kind.i18n_key()).to_lowercase().contains(&q)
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
        rows
    }

    pub(crate) fn draw_library_tab(&mut self, ui: &mut egui::Ui) {
        let bottom = ui.available_rect_before_wrap().bottom();
        let default_w = (ui.available_width() * 0.45).clamp(size::SIDE_PANEL, size::SIDE_PANEL_MAX);
        ui_kit::side_panel("viewer_lib_inspector", egui::panel::Side::Right)
            .default_width(default_w)
            .show_inside(ui, |ui| {
                // Independent 3D preview (separate from the Editor).
                self.draw_preview_viewport(ui);
            });
        ui_kit::central_in(ui, bottom, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().inner_margin(egui::Margin { right: space::MD, ..Default::default() }))
                .show_inside(ui, |ui| self.draw_library_list(ui));
        });
    }

    /// Centre of the Library: search, category chips and the asset list.
    fn draw_library_list(&mut self, ui: &mut egui::Ui) {
        ui_kit::search_field(ui, &mut self.search_query, &self.i18n.t("lib_search_hint"));
        ui.add_space(space::SM);
        self.draw_category_filter(ui);
        ui.add_space(space::SM);

        if self.lib_category == LibCategory::Roster {
            self.draw_roster_import_bar(ui);
        }
        let rows = self.library_rows();
        ui.label(theme::caption(self.i18n.tf("showing_results", "count", rows.len())));
        ui.add_space(space::XS);

        if rows.is_empty() {
            let (title, body) = if self.search_query.trim().is_empty() {
                let body = match self.lib_anim_source {
                    _ if self.lib_category != LibCategory::Animations => "lib_empty",
                    AnimSource::Game => "anim_game_needs_hero",
                    AnimSource::Included => "anim_included_empty",
                    AnimSource::Mine => "anim_mine_empty",
                };
                (self.i18n.t("lib_empty_title"), self.i18n.t(body))
            } else {
                (self.i18n.t("lib_no_matches"), self.i18n.t("lib_no_matches_body"))
            };
            ui_kit::empty_state(ui, Icon::Category, &title, &body);
            return;
        }

        if self.lib_category == LibCategory::Roster {
            if let Some(hero) = self.draw_roster_grid(ui, &rows) {
                if let Some(g) = self.hero_outfit_glb(&hero) {
                    self.select_library_glb(g);
                }
            }
            return;
        }

        let tags: Vec<String> = [RowKind::Hero, RowKind::Prop, RowKind::Anim, RowKind::Map, RowKind::Model, RowKind::Fx]
            .iter()
            .map(|k| self.i18n.t(k.i18n_key()))
            .collect();
        let tag_of = |k: RowKind| tags[k as usize].clone();
        let mut clicked: Option<usize> = None;
        egui::ScrollArea::vertical()
            .id_salt("viewer_lib_list")
            .auto_shrink([false, false])
            .show_rows(ui, size::ROW, rows.len(), |ui, range| {
                for i in range {
                    let (name, kind, sel, tip) = match &rows[i] {
                        LibRow::Hero(key, name, _) => (name.clone(), RowKind::Hero, false, key.clone()),
                        LibRow::Dance(name, clip) => {
                            let sel = self.preview_settings.lock().unwrap().active_anim_name.as_deref() == Some(clip.as_str());
                            (name.clone(), RowKind::Anim, sel, clip.clone())
                        }
                        LibRow::Model(g, kind) => (
                            self.model_row_name(g, *kind),
                            *kind,
                            self.library_preview_glb.as_ref() == Some(g),
                            g.display().to_string(),
                        ),
                        LibRow::Particle(part) => (
                            part.name.clone(),
                            RowKind::Fx,
                            self.library_preview_particle.as_ref().map(|p| p.dir == part.dir).unwrap_or(false),
                            part.vpk_path.clone().unwrap_or_else(|| part.dir.display().to_string()),
                        ),
                    };
                    let tag = tag_of(kind);
                    let resp = ui_kit::list_row(ui, ("viewer_lib_row", i), sel, |ui, _| {
                        let tint = if sel { theme::ACCENT_BLUE() } else { theme::TEXT_MUTED() };
                        ui.add(icons::image(ui.ctx(), kind.icon(), size::ICON, tint));
                        row_split(
                            ui,
                            |ui| {
                                trunc(ui, name);
                            },
                            |ui| {
                                ui_kit::badge(ui, &tag, Tone::Neutral);
                            },
                        );
                    });
                    if resp.on_hover_text(tip).clicked() {
                        clicked = Some(i);
                    }
                }
            });

        match clicked.map(|i| &rows[i]) {
            Some(LibRow::Model(g, _)) => self.select_library_glb(g.clone()),
            Some(LibRow::Particle(part)) => {
                self.library_preview_glb = None;
                self.library_hero_textures.clear();
                self.library_active_preset_slug = None;
                self.library_preview_particle = Some(part.clone());
                self.request_preview_particle(part);
            }
            Some(LibRow::Dance(_, clip)) => self.preview_clip(clip.clone()),
            Some(LibRow::Hero(..)) | None => {}
        }
    }

    /// Clip names and durations of the model in the preview.
    fn preview_clips(&self) -> Vec<(String, f32)> {
        self.preview_renderer.as_ref().and_then(|r| r.lock().ok()).map(|g| g.loaded_anim_names()).unwrap_or_default()
    }

    /// Plays a clip in the preview, loading a hero first if it is empty.
    fn preview_clip(&mut self, clip: String) {
        if self.library_preview_glb.is_none() {
            let first = {
                let g = self.state.lock().unwrap();
                g.local_glbs.iter().find(|p| Self::glb_matches_category(p, LibCategory::Roster)).cloned()
            };
            let Some(hero) = first else {
                self.library_status = Some((self.i18n.t("anim_mocap_needs_hero"), true));
                return;
            };
            self.select_library_glb(hero);
        }
        let duration = self
            .saved_custom_anims
            .iter()
            .find(|e| e.anim.clip_name() == clip)
            .map(|e| e.anim.duration_secs())
            .or_else(|| self.preview_clips().into_iter().find(|(n, _)| *n == clip).map(|(_, d)| d))
            .unwrap_or(1.0);
        let mut pv = self.preview_settings.lock().unwrap();
        pv.active_anim_name = Some(clip);
        pv.current_time = 0.0;
        pv.anim_duration = duration.max(0.01);
        pv.playing = true;
    }

    /// Previews `g` in the Viewer's own renderer (no background) and loads its
    /// hero's Composition texture library. For a hero's model or one of its skins.
    pub(crate) fn select_library_glb(&mut self, g: PathBuf) {
        self.library_preview_particle = None;
        self.library_preview_glb = Some(g.clone());
        self.library_active_preset_slug = None;
        if Self::glb_matches_category(&g, LibCategory::Roster) {
            // The Editor's library remembers the same pick.
            self.library.wardrobe.insert(hero_key(&g), g.clone());
        }
        if let Some(ref r) = self.preview_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.set_texture_overrides(std::collections::HashMap::new());
            }
        }
        self.refresh_library_hero_textures();
        self.request_preview_load(g);
    }

    /// Every model of a hero: the game one first, then its imported skins.
    fn hero_glbs(&self, hero: &str) -> Vec<PathBuf> {
        let glbs = self.state.lock().unwrap().local_glbs.clone();
        let mine: Vec<PathBuf> =
            glbs.into_iter().filter(|g| Self::glb_matches_category(g, LibCategory::Roster) && hero_key(g) == hero).collect();
        build_wardrobes(&mine, |_| Vec::new()).remove(hero).unwrap_or_default().into_iter().map(|o| o.glb).collect()
    }

    /// The model to show when a hero is picked: the outfit last used, else the game's.
    fn hero_outfit_glb(&self, hero: &str) -> Option<PathBuf> {
        let glbs = self.hero_glbs(hero);
        self.library.wardrobe.get(hero).filter(|k| glbs.contains(k)).cloned().or_else(|| glbs.into_iter().next())
    }

    /// The Roster: one portrait card per imported hero. Returns the clicked hero.
    fn draw_roster_grid(&mut self, ui: &mut egui::Ui, rows: &[LibRow]) -> Option<String> {
        use theme::radius;
        const W: f32 = 104.0;
        let (root, ctx) = (self.root(), ui.ctx().clone());
        let current = self
            .library_preview_glb
            .as_ref()
            .filter(|g| Self::glb_matches_category(g, LibCategory::Roster))
            .map(|g| hero_key(g));
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("viewer_roster").auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(space::SM, space::SM);
                for row in rows {
                    let LibRow::Hero(key, name, skins) = row else { continue };
                    let tex = self.roster.portrait(&ctx, &root, key);
                    let selected = current.as_deref() == Some(key.as_str());
                    let pad = space::XS;
                    let img_h = (W - pad * 2.0) * 200.0 / 120.0;
                    let text_h = ui.fonts(|f| f.row_height(&theme::font_compact()));
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(W, img_h + pad * 3.0 + text_h), egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        let hovered = resp.hovered();
                        let p = ui.painter();
                        p.rect_filled(rect, radius::LG, if hovered { theme::HOVER_FILL() } else { theme::BG_CARD() });
                        let img = egui::Rect::from_min_size(rect.min + egui::vec2(pad, pad), egui::vec2(W - pad * 2.0, img_h));
                        p.rect_filled(img, radius::MD, theme::BG_DARK());
                        match &tex {
                            Some(t) => {
                                egui::Image::from_texture(egui::load::SizedTexture::from_handle(t))
                                    .rounding(radius::MD)
                                    .paint_at(ui, img);
                            }
                            None => {
                                let ir = egui::Rect::from_center_size(img.center(), egui::Vec2::splat(size::ICON_LG));
                                icons::image(ui.ctx(), Icon::Person, size::ICON_LG, theme::TEXT_FAINT()).paint_at(ui, ir);
                            }
                        }
                        if *skins > 0 {
                            let tp = ui.painter_at(img);
                            crate::app::asset_library::paint_overlay_badge(&tp, img.min + egui::vec2(space::XS, space::XS), &format!("+{skins}"), Tone::Warning);
                        }
                        let ink = if selected { theme::ACCENT_BLUE() } else { theme::TEXT_PRIMARY() };
                        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), theme::font_compact(), ink);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(W - pad * 2.0);
                        let galley = ui.fonts(|f| f.layout_job(job));
                        let ty = img.bottom() + (rect.bottom() - img.bottom() - galley.size().y) * 0.5;
                        ui.painter().galley(egui::pos2(img.left(), ty), galley, ink);
                        let stroke = if selected {
                            egui::Stroke::new(1.5_f32, theme::ACCENT_BLUE())
                        } else {
                            egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
                        };
                        ui.painter().rect_stroke(rect, radius::LG, stroke);
                    }
                    let tip = if *skins > 0 { format!("{name} · {}", self.i18n.tf("lib_roster_skins", "count", *skins)) } else { name.clone() };
                    if resp.on_hover_text(tip).clicked() {
                        clicked = Some(key.clone());
                    }
                }
            });
        });
        clicked
    }

    /// Inspector section "Skin": the previewed hero's game model and every imported
    /// skin, one click to wear it. Returns the model picked.
    pub(crate) fn draw_library_outfits(&mut self, ui: &mut egui::Ui, lib_glb: &Path) -> Option<PathBuf> {
        if !Self::glb_matches_category(lib_glb, LibCategory::Roster) {
            return None;
        }
        let hero = hero_key(lib_glb);
        let glbs = self.hero_glbs(&hero);
        let original = self.i18n.t("wardrobe_original");
        let title = self.i18n.t("lib_outfit_heading");
        let none_yet = self.i18n.t("lib_outfit_none");
        let mut picked = None;
        Section::new("viewer_lib_outfits", &title).icon(Icon::Texture).subtitle(glbs.len().saturating_sub(1).to_string()).show(ui, |ui| {
            for (i, g) in glbs.iter().enumerate() {
                let label = match super::super::skin_import::skin_of(g) {
                    Some((_, skin)) => skin.replace('_', " "),
                    None => original.clone(),
                };
                let sel = g == lib_glb;
                let resp = ui_kit::list_row(ui, ("viewer_lib_outfit", i), sel, |ui, _| {
                    let tint = if sel { theme::ACCENT_BLUE() } else { theme::TEXT_MUTED() };
                    ui.add(icons::image(ui.ctx(), Icon::Texture, size::ICON, tint));
                    trunc(ui, label);
                });
                if resp.clicked() && !sel {
                    picked = Some(g.clone());
                }
            }
            if glbs.len() <= 1 {
                ui.add_space(space::XS);
                ui.label(theme::caption(none_yet));
                self.draw_skin_import_button(ui);
            }
        });
        ui.add_space(space::SM);
        picked
    }
}
