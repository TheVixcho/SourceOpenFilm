//! Viewer → Library: searchable list of the user's extracted models, maps,
//! animations and particles in the centre; the selected asset's 3D preview,
//! textures and animations in a resizable inspector on the right.

use super::{row_split, trunc};
use crate::ui_kit::{self, Tone};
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
}

impl StudioApp {
    pub(crate) fn draw_category_filter(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
            for (cat, key) in [
                (LibCategory::All, "lib_cat_all"),
                (LibCategory::Heroes, "lib_cat_heroes"),
                (LibCategory::Maps, "lib_cat_maps"),
                (LibCategory::Props, "lib_cat_props"),
                (LibCategory::Particles, "lib_cat_particles"),
                (LibCategory::Animations, "lib_cat_animations"),
            ] {
                ui_kit::chip_value(ui, &mut self.lib_category, cat, &self.i18n.t(key));
            }
        });
    }

    fn library_rows(&self) -> Vec<LibRow> {
        let (glbs, maps, particles) = {
            let g = self.state.lock().unwrap();
            (g.local_glbs.clone(), g.local_maps.clone(), g.local_particles.clone())
        };
        let q = self.search_query.to_lowercase();
        let mut rows: Vec<LibRow> = Vec::new();
        if self.lib_category != LibCategory::Particles {
            for g in glbs {
                if Self::glb_matches_category(&g, self.lib_category) {
                    let kind = RowKind::of(&g);
                    rows.push(LibRow::Model(g, kind));
                }
            }
            if matches!(self.lib_category, LibCategory::All | LibCategory::Maps) {
                for m in maps {
                    if !rows.iter().any(|r| matches!(r, LibRow::Model(p, _) if p == &m)) {
                        rows.push(LibRow::Model(m, RowKind::Map));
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
                LibRow::Model(p, kind) => {
                    let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                    n.contains(&q)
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

        let rows = self.library_rows();
        ui.label(theme::caption(self.i18n.tf("showing_results", "count", rows.len())));
        ui.add_space(space::XS);

        if rows.is_empty() {
            let (title, body) = if self.search_query.trim().is_empty() {
                (self.i18n.t("lib_empty_title"), self.i18n.t("lib_empty"))
            } else {
                (self.i18n.t("lib_no_matches"), self.i18n.t("lib_no_matches_body"))
            };
            ui_kit::empty_state(ui, Icon::Category, &title, &body);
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
                        LibRow::Model(g, kind) => (
                            g.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string(),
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
            Some(LibRow::Model(g, _)) => {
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
            Some(LibRow::Particle(part)) => {
                self.library_preview_glb = None;
                self.library_hero_textures.clear();
                self.library_active_preset_slug = None;
                self.library_preview_particle = Some(part.clone());
                self.request_preview_particle(part);
            }
            None => {}
        }
    }
}
