//! Animations tab of the Editor bottom panel: searchable / filterable grid of
//! the active model's animations (click = live 3D preview, double-click = add a
//! clip) and a preview inspector with scrub, play / pause and "add to timeline".

use super::super::timeline_toolbar::{draw_bottom_tab_switcher, sm};
use super::super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Btn};

/// Category filters in display order.
const CATEGORIES: [(AnimCategoryFilter, &str); 7] = [
    (AnimCategoryFilter::All, "ed_anim_cat_all"),
    (AnimCategoryFilter::Custom, "ed_anim_cat_custom"),
    (AnimCategoryFilter::IdleUi, "ed_anim_cat_idle"),
    (AnimCategoryFilter::Move, "ed_anim_cat_move"),
    (AnimCategoryFilter::Combat, "ed_anim_cat_combat"),
    (AnimCategoryFilter::Ability, "ed_anim_cat_ability"),
    (AnimCategoryFilter::Other, "ed_anim_cat_other"),
];

/// Height of one animation tile.
const TILE_H: f32 = size::CONTROL_SM + space::XS;

/// Single-line galley truncated with an ellipsis to `max_w`.
fn truncated(ui: &egui::Ui, text: &str, font: egui::FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.fonts(|f| f.layout_job(job))
}

pub(in crate::editor) fn draw_editor_anim_browser(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    // Header: bottom tabs on the left, search on the right; category chips below.
    ui_kit::toolbar(ui, |ui| {
        draw_bottom_tab_switcher(ui, ed, vp_anims.len(), i18n);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let w = size::INPUT_W.min(ui.available_width());
            ui.allocate_ui(Vec2::new(w, size::CONTROL), |ui| {
                ui_kit::search_field(ui, &mut ed.anim_browser_search, &i18n.t("ed_anim_search"));
            });
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
        for (cat, key) in CATEGORIES {
            ui_kit::chip_value(ui, &mut ed.anim_browser_cat, cat, &i18n.t(key));
        }
    });
    ui.add_space(space::SM);

    if vp_anims.is_empty() {
        ui_kit::empty_state(ui, Icon::Animation, &i18n.t("tl_no_anims"), &i18n.t("ed_anim_empty"));
        return EditorAction::None;
    }

    let needle = ed.anim_browser_search.trim().to_lowercase();
    let filtered: Vec<&(String, f32)> = vp_anims
        .iter()
        .filter(|(name, _)| {
            matches_anim_category(name, ed.anim_browser_cat) && (needle.is_empty() || name.to_lowercase().contains(&needle))
        })
        .collect();

    let body_h = (ui.available_height() - space::SM).max(size::THUMB);
    let total_w = ui.available_width().max(size::SIDE_PANEL);
    let preview_w = (total_w * 0.28).clamp(size::SIDE_PANEL_NARROW - space::XL, size::SIDE_PANEL);
    let list_w = (total_w - preview_w - space::MD).max(size::SIDE_PANEL_MIN - space::XL);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::MD;
        // Each column stacks top-down: a plain `allocate_ui` would inherit
        // this row's left-to-right layout and lay the tile rows side by side.
        let column = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(Vec2::new(list_w, body_h), column, |ui| {
            ui.set_min_size(Vec2::new(list_w, body_h));
            draw_anim_grid(ui, ed, &filtered, list_w, body_h, i18n, fps);
        });
        ui.allocate_ui_with_layout(Vec2::new(preview_w, body_h), column, |ui| {
            draw_preview_panel(ui, ed, preview_w, body_h, i18n, fps);
        });
    });
    EditorAction::None
}

/// Scrollable grid of animation tiles.
fn draw_anim_grid(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    filtered: &[&(String, f32)],
    list_w: f32,
    body_h: f32,
    i18n: &I18n,
    fps: u32,
) {
    if filtered.is_empty() {
        ui_kit::empty_state(ui, Icon::Search, &i18n.t("tl_no_matches"), "");
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("ed_anim_browser_scroll")
        .max_height(body_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let min_tile = size::THUMB + space::XXL;
            let cols = ((list_w / (min_tile * 1.6)).floor() as usize).clamp(1, 3);
            let gap = space::XS;
            let tile_w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(min_tile);
            let mut clicked_anim: Option<(String, f32, bool)> = None;

            for row in filtered.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (name, dur) in row.iter().map(|e| (&e.0, e.1)) {
                        let frames = ((dur * fps as f32).round() as i32).max(1);
                        let previewing = ed.preview_anim.as_ref().map(|p| p.anim == *name).unwrap_or(false);
                        let picked = ed.clip_picker_anim.as_deref() == Some(name.as_str());
                        let custom = name.starts_with("custom/");
                        let resp = ui
                            .allocate_ui(Vec2::new(tile_w, TILE_H), |ui| {
                                ui.set_width(tile_w);
                                anim_tile(ui, name, dur, frames, previewing, picked, custom)
                            })
                            .inner;
                        if resp.double_clicked() {
                            clicked_anim = Some((name.clone(), dur, true));
                        } else if resp.clicked() {
                            clicked_anim = Some((name.clone(), dur, false));
                        }
                        resp.on_hover_text(format!("{} ({:.2}s · {}f)", name, dur, frames));
                    }
                });
                ui.add_space(space::XXS);
            }

            if let Some((name, dur, add_now)) = clicked_anim {
                ed.clip_picker_anim = Some(name.clone());
                ed.playing = false;
                ed.preview_anim = Some(AnimPreview {
                    anim: name.clone(),
                    duration: dur.max(0.05),
                    time: 0.0,
                    playing: true,
                });
                if add_now {
                    ed.add_clip(name, dur, fps);
                }
            }
        });
}

/// One tile: state icon (playing / custom / animation), name, duration.
fn anim_tile(
    ui: &mut egui::Ui,
    name: &str,
    dur: f32,
    frames: i32,
    previewing: bool,
    picked: bool,
    custom: bool,
) -> egui::Response {
    ui_kit::list_row_h(ui, ("ed_anim_tile", name), previewing || picked, TILE_H, |ui, _hovered| {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        let (icon, tint) = if previewing {
            (Icon::PlayArrow, theme::ACCENT())
        } else if custom {
            (Icon::Star, theme::KEYFRAME())
        } else {
            (Icon::Animation, theme::TEXT_MUTED())
        };
        let ir = Rect::from_center_size(Pos2::new(rect.left() + size::ICON * 0.5, rect.center().y), Vec2::splat(size::ICON));
        icons::image(ui.ctx(), icon, size::ICON, tint).paint_at(ui, ir);
        let dur_g = ui.painter().layout_no_wrap(
            format!("{:.1}s · {}f", dur, frames),
            theme::font_mono_compact(),
            theme::TEXT_MUTED(),
        );
        let dur_x = rect.right() - dur_g.size().x;
        let name_x = ir.right() + space::SM;
        let short = name.rsplit('/').next().unwrap_or(name);
        let ink = theme::TEXT_PRIMARY();
        let font = if previewing { theme::font_strong() } else { theme::font_body() };
        let name_g = truncated(ui, short, font, ink, dur_x - name_x - space::SM);
        p.galley(Pos2::new(name_x, rect.center().y - name_g.size().y * 0.5), name_g, ink);
        p.galley(Pos2::new(dur_x, rect.center().y - dur_g.size().y * 0.5), dur_g, theme::TEXT_MUTED());
    })
}

/// Live 3D preview inspector + "add to timeline".
fn draw_preview_panel(ui: &mut egui::Ui, ed: &mut EditorState, preview_w: f32, body_h: f32, i18n: &I18n, fps: u32) {
    egui::Frame::none()
        .fill(theme::BG_CARD())
        .rounding(radius::LG)
        .inner_margin(egui::Margin::same(space::MD))
        .show(ui, |ui| {
            ui.set_width(preview_w - space::MD * 2.0);
            ui.set_min_height(body_h - space::MD * 2.0);
            ui_kit::section_header(ui, Some(Icon::Animation), &i18n.t("ed_anim_preview_heading"));

            let Some(prev) = ed.preview_anim.as_mut() else {
                ui_kit::empty_state(ui, Icon::PlayArrow, &i18n.t("tl_no_preview"), &i18n.t("ed_anim_preview_hint"));
                return;
            };
            let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim).to_string();
            let dur = prev.duration.max(0.05);
            let total_f = ((dur * fps as f32).round() as i32).max(1);
            let cur_f = ((prev.time * fps as f32).round() as i32).clamp(0, total_f);

            ui.add(egui::Label::new(theme::strong(short)).truncate());
            ui.label(theme::mono(format!("{:.2}s / {:.2}s  ({}/{}f)", prev.time, dur, cur_f, total_f)));
            ui.add_space(space::XS);
            // Scrub slider to inspect any frame of the previewed animation live in 3D.
            ui.spacing_mut().slider_width = ui.available_width();
            let sl = ui.add(egui::Slider::new(&mut prev.time, 0.0..=dur).show_value(false));
            if sl.dragged() {
                prev.playing = false;
            }

            ui.add_space(space::SM);
            let mut add_requested = false;
            let mut close_preview = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
                let (icon, key) = if prev.playing { (Icon::Pause, "vp_pause") } else { (Icon::PlayArrow, "vp_play") };
                if ui.add(sm(Btn::icon_only(ui_kit::Variant::Secondary, icon)).tooltip(i18n.t(key))).clicked() {
                    prev.playing = !prev.playing;
                }
                if ui.add(sm(Btn::primary(i18n.t("tl_add_clip")).icon(Icon::Add))).clicked() {
                    add_requested = true;
                }
                if ui.add(sm(Btn::ghost(i18n.t("ed_anim_stop_preview")))).clicked() {
                    close_preview = true;
                }
            });

            let anim_name = prev.anim.clone();
            let anim_dur = prev.duration;
            if add_requested {
                ed.add_clip(anim_name, anim_dur, fps);
            }
            if close_preview {
                ed.preview_anim = None;
                ed.bottom_tab = EditorBottomTab::Timeline;
            }
        });
}
