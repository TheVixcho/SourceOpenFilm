//! Viewer → VPK Explorer: filter bar (load index, search, kind chips), a
//! virtualised list of the cloned VPK's entries, and the selection's live
//! preview with its extraction actions in a resizable right panel.

use super::preview::{loading_pill, paint_canvas_placeholder, paint_renderer, viewport_canvas, viewport_toolbar};
use super::{row_split, trunc};
use crate::ui_kit::{self, Tone};
use crate::*;
use theme::{size, space};

/// Icon for a VPK entry, from its extension.
fn entry_icon(low: &str) -> Icon {
    if low.ends_with(".vmdl_c") {
        Icon::ViewInAr
    } else if low.ends_with(".vpcf_c") {
        Icon::AutoAwesome
    } else if low.starts_with("maps/") || low.ends_with(".vmap_c") || low.ends_with(".vwrld_c") {
        Icon::Public
    } else if low.ends_with(".vanim_c") || low.ends_with(".vagrp_c") || low.ends_with(".vseq_c") {
        Icon::Animation
    } else if low.ends_with(".vtex_c") || low.ends_with(".vmat_c") {
        Icon::Texture
    } else {
        Icon::Article
    }
}

impl StudioApp {
    pub(crate) fn draw_browse_vpk_tab(&mut self, ui: &mut egui::Ui, busy: bool) {
        let bottom = ui.available_rect_before_wrap().bottom();
        let default_w = (ui.available_width() * 0.45).clamp(size::SIDE_PANEL, size::SIDE_PANEL_MAX);
        ui_kit::side_panel("viewer_vpk_preview", egui::panel::Side::Right)
            .default_width(default_w)
            .show_inside(ui, |ui| {
                // Live preview of the selected VPK model / particle / info.
                self.draw_vpk_preview_panel(ui, busy);
            });
        ui_kit::central_in(ui, bottom, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().inner_margin(egui::Margin { right: space::MD, ..Default::default() }))
                .show_inside(ui, |ui| self.draw_vpk_list(ui, busy));
        });
    }

    /// The list's scroll position restarts at the top when the filter changes
    /// (`vpk_page` is the list generation).
    fn reset_vpk_scroll(&mut self) {
        self.vpk_page = self.vpk_page.wrapping_add(1);
    }

    /// Filter bar + virtualised entry list.
    fn draw_vpk_list(&mut self, ui: &mut egui::Ui, busy: bool) {
        // Filter bar: load index (main action) + search.
        let mut load = false;
        let mut search_changed = false;
        ui.horizontal(|ui| {
            load = ui
                .add_enabled(!busy, ui_kit::Btn::primary(self.i18n.t("vpk_load_index")).icon(Icon::Download))
                .on_hover_text(self.i18n.t("browse_hint"))
                .clicked();
            search_changed = ui_kit::search_field(ui, &mut self.search_query, &self.i18n.t("vpk_search_hint")).changed();
        });
        if load {
            self.reset_vpk_scroll();
            self.load_vpk_index();
        }
        ui.add_space(space::SM);
        let mut filter_changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
            for (kind, key) in [
                (VpkFilterKind::Heroes, "vpk_filter_heroes"),
                (VpkFilterKind::Props, "vpk_filter_props"),
                (VpkFilterKind::Particles, "vpk_filter_particles"),
                (VpkFilterKind::Maps, "vpk_filter_maps"),
                (VpkFilterKind::Animations, "vpk_filter_animations"),
                (VpkFilterKind::All, "vpk_filter_all"),
            ] {
                filter_changed |= ui_kit::chip_value(ui, &mut self.vpk_filter_kind, kind, &self.i18n.t(key)).changed();
            }
        });
        if search_changed || filter_changed {
            self.reset_vpk_scroll();
        }

        let s2v_check = check_tool_status(&self.cfg.source2viewer_cli, &self.root());
        if !s2v_check.is_ready() {
            let s2v_dir = self.root().join("tools/source2viewer");
            ui.add_space(space::SM);
            ui_kit::callout(
                ui,
                Tone::Warning,
                Icon::Warning,
                self.i18n.tf("vpk_s2v_missing_warn", "path", s2v_dir.display()),
            );
            if ui.add(ui_kit::Btn::ghost(self.i18n.t("btn_settings")).icon(Icon::Settings)).clicked() {
                self.show_settings = true;
            }
        }
        self.draw_inline_progress(ui);

        let filtered: Vec<String> = {
            let q = self.search_query.to_lowercase();
            let g = self.state.lock().unwrap();
            g.vpk_entries
                .iter()
                .filter(|entry| {
                    vpk_entry_matches_filter(entry, &self.vpk_filter_kind)
                        && (q.is_empty() || entry.to_lowercase().contains(&q))
                })
                .cloned()
                .collect()
        };
        ui.add_space(space::SM);
        ui.label(theme::caption(self.i18n.tf("showing_results", "count", filtered.len())));
        ui.add_space(space::XS);

        if filtered.is_empty() {
            let (title, body) = if self.state.lock().unwrap().vpk_entries.is_empty() {
                (self.i18n.t("vpk_empty_title"), self.i18n.t("browse_hint"))
            } else {
                (self.i18n.t("lib_no_matches"), self.i18n.t("lib_no_matches_body"))
            };
            ui_kit::empty_state(ui, Icon::DeployedCode, &title, &body);
            return;
        }

        let mut newly_selected: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt(("vpk_list_scroll", self.vpk_page))
            .auto_shrink([false, false])
            .show_rows(ui, size::ROW, filtered.len(), |ui, range| {
                for i in range {
                    let entry = &filtered[i];
                    let is_sel = self.selected_vpk.as_deref() == Some(entry.as_str());
                    let low = entry.replace('\\', "/").to_lowercase();
                    let (dir, name) = match entry.rsplit_once('/') {
                        Some((d, n)) => (d, n),
                        None => ("", entry.as_str()),
                    };
                    let resp = ui_kit::list_row(ui, ("vpk_row", entry.as_str()), is_sel, |ui, _| {
                        let tint = if is_sel { theme::ACCENT_BLUE() } else { theme::TEXT_MUTED() };
                        ui.add(icons::image(ui.ctx(), entry_icon(&low), size::ICON, tint));
                        row_split(
                            ui,
                            |ui| {
                                ui.label(name);
                                trunc(ui, theme::caption(dir));
                            },
                            |_| {},
                        );
                    });
                    if resp.on_hover_text(entry).clicked() {
                        newly_selected = Some(entry.clone());
                    }
                }
            });
        if let Some(sel) = newly_selected {
            self.select_vpk_entry(sel);
        }
    }

    pub(crate) fn draw_vpk_preview_panel(&mut self, ui: &mut egui::Ui, busy: bool) {
        let sel = self.selected_vpk.clone();
        let settings = Arc::clone(&self.vpk_preview_settings);
        let (rect, loading_glb) = {
            let mut vp = settings.lock().unwrap();
            let short = sel.as_deref().map(|e| e.rsplit('/').next().unwrap_or(e).to_string());
            viewport_toolbar(ui, &self.i18n, "vpk_vp", &self.i18n.t("vpk_preview_heading"), short.as_deref(), &mut vp);
            if let Some(err) = self.vpk_preview_error.clone().or_else(|| vp.load_error.clone()) {
                ui_kit::callout(ui, Tone::Danger, Icon::Error, err);
                ui.add_space(space::XS);
            }
            let h = if sel.is_some() { ui.available_height() * 0.7 } else { ui.available_height() };
            let rect = viewport_canvas(ui, h, &mut vp);
            let loading_glb = vp
                .loading_glb
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(ToString::to_string);
            (rect, loading_glb)
        };

        if sel.is_none() {
            paint_canvas_placeholder(ui, rect, Some(Icon::DeployedCode), &self.i18n.t("vpk_preview_empty"));
        } else if let Some(ref renderer) = self.vpk_preview_renderer {
            paint_renderer(ui, rect, renderer, true);
        } else {
            paint_canvas_placeholder(ui, rect, None, "");
        }
        if let Some(loading_entry) = self.vpk_preview_loading.as_ref().cloned().or(loading_glb) {
            let short = loading_entry.rsplit('/').next().unwrap_or(&loading_entry).to_string();
            loading_pill(ui, rect, &self.i18n, &short);
        }
        ui.add_space(space::SM);

        egui::ScrollArea::vertical()
            .id_salt("vpk_preview_details")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(ref part) = self.vpk_preview_particle {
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
                    ui.add_space(space::SM);
                }
                if let Some(entry) = sel {
                    self.draw_vpk_selection_actions(ui, &entry, busy);
                }
            });
    }

    /// Extract (and, for maps, preview) the selected entry.
    fn draw_vpk_selection_actions(&mut self, ui: &mut egui::Ui, entry: &str, busy: bool) {
        let low = entry.replace('\\', "/").to_lowercase();
        let slug = sanitize_snake(Path::new(entry).file_stem().and_then(|s| s.to_str()).unwrap_or("asset"));
        let is_map = low.starts_with("maps/") || low.ends_with(".vmap_c") || low.ends_with(".vwrld_c");
        let existing_map = if is_map {
            self.state.lock().ok().and_then(|g| {
                g.local_maps
                    .iter()
                    .find(|p| {
                        p.file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| sanitize_snake(s) == slug)
                            .unwrap_or(false)
                    })
                    .cloned()
            })
        } else {
            None
        };
        trunc(ui, theme::mono(entry)).on_hover_text(entry);
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, ui_kit::Btn::accent(self.i18n.t("browse_extract")).icon(Icon::Download))
                .clicked()
            {
                self.run_extract(entry.to_string(), false, false);
            }
            if let Some(map_glb) = existing_map.clone() {
                if ui.add(ui_kit::Btn::secondary(self.i18n.t("vpk_preview_load_map")).icon(Icon::Public)).clicked() {
                    self.apply_vpk_preview_glb(map_glb);
                }
            }
        });
        if is_map && existing_map.is_none() {
            ui_kit::hint(ui, self.i18n.t("vpk_preview_map_hint"));
        } else if low.ends_with(".vanim_c") || low.ends_with(".vagrp_c") || low.ends_with(".vseq_c") {
            ui_kit::hint(ui, self.i18n.t("vpk_preview_anim_hint"));
        }
    }
}
