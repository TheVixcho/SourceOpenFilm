//! Theme picker cards. Each card shows a miniature of THIS app (app bar with
//! page tabs and the Export button, side panel with a selected list row, the
//! viewport and the status bar) painted from that theme's own palette, so the
//! user sees the real result before applying it.
//!
//! Reading the fields of a non-active [`theme::Palette`] is intentional here:
//! it is a preview of another theme.

use crate::*;
use eframe::egui::{Color32, Pos2, Rect, Stroke, Vec2};
use theme::{radius, size, space};

/// Narrowest card before the grid drops a column.
const CARD_MIN_W: f32 = size::THUMB + size::SIDE_PANEL_NARROW * 0.25;
/// Miniature aspect ratio (height / width), close to a 16:10 window.
const MINI_ASPECT: f32 = 0.62;
/// At most this many cards per row.
const MAX_COLS: usize = 4;

impl StudioApp {
    /// Responsive grid of theme cards. Returns the index of a clicked theme.
    pub(crate) fn theme_grid(&self, ui: &mut egui::Ui) -> Option<usize> {
        let active = theme::index_of(&self.cfg.theme);
        let gap = space::MD;
        let avail = ui.available_width();
        let cols = (((avail + gap) / (CARD_MIN_W + gap)).floor() as usize).clamp(1, MAX_COLS);
        let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let mut chosen = None;
        for (row, chunk) in theme::THEMES.chunks(cols).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (k, def) in chunk.iter().enumerate() {
                    let i = row * cols + k;
                    let name = self.i18n.t(def.name_key);
                    let tag = self.i18n.t(def.tag_key);
                    let apply = self.i18n.t("theme_apply");
                    let active_lbl = self.i18n.t("theme_active");
                    let card = ThemeCard { palette: &def.palette, name: &name, tag: &tag, active: i == active };
                    let resp = card.show(ui, card_w, &active_lbl, &apply);
                    if resp.clicked() {
                        chosen = Some(i);
                    }
                }
            });
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
        chosen
    }
}

struct ThemeCard<'a> {
    palette: &'a theme::Palette,
    name: &'a str,
    tag: &'a str,
    active: bool,
}

impl ThemeCard<'_> {
    fn show(&self, ui: &mut egui::Ui, width: f32, active_lbl: &str, apply_lbl: &str) -> egui::Response {
        let pad = space::SM;
        let mini_h = ((width - pad * 2.0) * MINI_ASPECT).round();
        let footer_h = size::ROW + space::SM;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, pad + mini_h + footer_h), egui::Sense::click());
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let hovered = resp.hovered();
        let painter = ui.painter_at(rect.expand(2.0));

        // Card surface in the CURRENT theme so it sits naturally in Settings.
        let (border_w, border) = if self.active {
            (2.0_f32, theme::ACCENT_BLUE())
        } else if hovered {
            (1.0, theme::with_alpha(theme::ACCENT_BLUE(), 150))
        } else {
            (1.0, theme::BORDER_SUBTLE())
        };
        let fill = if hovered && !self.active { theme::HOVER_FILL() } else { theme::BG_CARD() };
        painter.rect(rect, radius::LG, fill, Stroke::new(border_w, border));

        let mini = Rect::from_min_size(rect.min + Vec2::splat(pad), Vec2::new(width - pad * 2.0, mini_h));
        paint_miniature(&painter, mini, self.palette);

        // Footer: name + tag on the left, Active / Apply on the right.
        let foot = Rect::from_min_max(Pos2::new(rect.left() + pad + space::XXS, mini.bottom()), rect.max - Vec2::new(pad, 0.0));
        let name_g = painter.layout_no_wrap(self.name.to_string(), theme::font_strong(), theme::TEXT_PRIMARY());
        let tag_g = painter.layout_no_wrap(self.tag.to_string(), theme::font_caption(), theme::TEXT_MUTED());
        let text_h = name_g.size().y + tag_g.size().y;
        let y0 = foot.center().y - text_h * 0.5;
        let name_h = name_g.size().y;
        painter.galley(Pos2::new(foot.left(), y0), name_g, theme::TEXT_PRIMARY());
        painter.galley(Pos2::new(foot.left(), y0 + name_h), tag_g, theme::TEXT_MUTED());

        if self.active || hovered {
            let (icon, label, ink) = if self.active {
                (Icon::CheckCircle, active_lbl, theme::ACCENT_BLUE())
            } else {
                (Icon::ArrowForward, apply_lbl, theme::TEXT_MUTED())
            };
            let g = painter.layout_no_wrap(label.to_string(), theme::font_caption(), ink);
            let gw = g.size().x;
            let gx = foot.right() - gw;
            painter.galley(Pos2::new(gx, foot.center().y - g.size().y * 0.5), g, ink);
            let ir = Rect::from_center_size(
                Pos2::new(gx - space::XS - size::ICON * 0.5, foot.center().y),
                Vec2::splat(size::ICON),
            );
            icons::image(ui.ctx(), icon, size::ICON, ink).paint_at(ui, ir);
        }

        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.on_hover_text(self.tag)
    }
}

/// Paints a miniature of the Studio window with palette `p` inside `r`.
fn paint_miniature(painter: &egui::Painter, r: Rect, p: &theme::Palette) {
    let rad = radius::SM;
    painter.rect(r, rad, p.bg_dark, Stroke::new(1.0_f32, p.border_subtle));
    let inner = r.shrink(1.0);
    let painter = painter.with_clip_rect(inner);
    let u = r.width() / 100.0; // 1 % of the miniature width
    let hairline = Stroke::new(1.0_f32, p.border_subtle);
    let bar = |x0: f32, y: f32, w: f32, h: f32, c: Color32| {
        painter.rect_filled(Rect::from_min_size(Pos2::new(x0, y - h * 0.5), Vec2::new(w, h)), h * 0.5, c);
    };

    // App bar.
    let bar_h = (u * 9.0).max(8.0);
    let app_bar = Rect::from_min_size(inner.min, Vec2::new(inner.width(), bar_h));
    painter.rect_filled(app_bar, egui::Rounding { nw: rad, ne: rad, sw: 0.0, se: 0.0 }, p.bg_panel);
    painter.hline(app_bar.x_range(), app_bar.bottom(), hairline);
    let cy = app_bar.center().y;
    // Logo + brand.
    painter.rect_filled(Rect::from_center_size(Pos2::new(app_bar.left() + u * 5.0, cy), Vec2::splat(u * 3.6)), u, p.accent_blue);
    bar(app_bar.left() + u * 8.5, cy, u * 11.0, u * 1.6, p.text_primary);
    // Page tabs: track + selected thumb + labels.
    let track = Rect::from_center_size(Pos2::new(app_bar.center().x, cy), Vec2::new(u * 40.0, bar_h * 0.66));
    painter.rect_filled(track, track.height() * 0.3, p.bg_widget);
    let seg_w = track.width() / 4.0;
    let thumb = Rect::from_min_size(track.min + Vec2::new(seg_w, 0.0), Vec2::new(seg_w, track.height())).shrink(u * 0.5);
    painter.rect_filled(thumb, thumb.height() * 0.3, theme::mix(p.bg_widget_hover, p.text_primary, 0.06));
    for k in 0..4 {
        let c = if k == 1 { p.text_primary } else { p.text_muted };
        bar(track.left() + seg_w * k as f32 + seg_w * 0.25, cy, seg_w * 0.5, u * 1.2, c);
    }
    // Export (primary) + settings.
    let export = Rect::from_center_size(Pos2::new(app_bar.right() - u * 13.0, cy), Vec2::new(u * 12.0, bar_h * 0.62));
    painter.rect_filled(export, export.height() * 0.3, p.accent_blue);
    bar(export.left() + export.width() * 0.25, cy, export.width() * 0.5, u * 1.2, p.on_accent);
    painter.circle_filled(Pos2::new(app_bar.right() - u * 4.0, cy), u * 1.6, p.text_muted);

    // Status bar.
    let status_h = (u * 4.5).max(5.0);
    let status = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - status_h), inner.max);
    painter.rect_filled(status, egui::Rounding { nw: 0.0, ne: 0.0, sw: rad, se: rad }, p.bg_panel);
    painter.hline(status.x_range(), status.top(), hairline);
    painter.circle_filled(Pos2::new(status.left() + u * 3.0, status.center().y), u * 0.9, p.accent_green);
    bar(status.left() + u * 5.0, status.center().y, u * 16.0, u * 1.0, p.text_muted);

    // Side panel with a section heading and list rows (one selected).
    let body = Rect::from_min_max(Pos2::new(inner.left(), app_bar.bottom()), Pos2::new(inner.right(), status.top()));
    let side = Rect::from_min_size(body.min, Vec2::new(u * 28.0, body.height()));
    painter.rect_filled(side, 0.0, p.bg_panel);
    painter.vline(side.right(), side.y_range(), hairline);
    let row_h = u * 6.0;
    let mut y = side.top() + u * 4.0;
    bar(side.left() + u * 3.0, y, u * 12.0, u * 1.4, p.text_primary);
    y += row_h;
    for k in 0..5 {
        if y + row_h * 0.5 > side.bottom() {
            break;
        }
        let row = Rect::from_center_size(Pos2::new(side.center().x, y), Vec2::new(side.width() - u * 3.0, row_h - u));
        let (fill, ink) = if k == 1 {
            (Some(theme::mix(p.accent_blue, p.bg_panel, 0.78)), p.text_primary)
        } else {
            (None, p.text_muted)
        };
        if let Some(f) = fill {
            painter.rect_filled(row, u, f);
            painter.rect_filled(Rect::from_min_size(row.min + Vec2::new(0.0, u), Vec2::new(u * 0.8, row.height() - u * 2.0)), u * 0.4, p.accent_blue);
        }
        painter.rect_filled(Rect::from_center_size(Pos2::new(row.left() + u * 3.0, y), Vec2::splat(u * 2.0)), u * 0.5, ink);
        bar(row.left() + u * 6.0, y, row.width() * (0.62 - 0.08 * (k % 3) as f32), u * 1.2, ink);
        y += row_h;
    }

    // Viewport: floor grid, a subject and an overlay pill.
    let view = Rect::from_min_max(Pos2::new(side.right() + 1.0, body.top()), body.max);
    let horizon = view.top() + view.height() * 0.62;
    let grid = Stroke::new(1.0_f32, theme::mix(p.border_subtle, p.bg_dark, 0.35));
    painter.hline(view.x_range(), horizon, grid);
    for k in 1..6 {
        let t = k as f32 / 6.0;
        let x_top = view.left() + view.width() * (0.3 + 0.4 * t);
        let x_bot = view.left() + view.width() * (-0.4 + 1.8 * t);
        painter.line_segment([Pos2::new(x_top, horizon), Pos2::new(x_bot, view.bottom())], grid);
    }
    let subject_c = Pos2::new(view.center().x, horizon - u * 6.0);
    painter.circle_filled(subject_c - Vec2::new(0.0, u * 6.5), u * 2.6, p.text_muted);
    painter.rect_filled(Rect::from_center_size(subject_c, Vec2::new(u * 6.0, u * 9.0)), u * 2.0, p.text_muted);
    let pill = Rect::from_min_size(view.min + Vec2::splat(u * 2.5), Vec2::new(u * 16.0, u * 4.0));
    painter.rect_filled(pill, pill.height() * 0.5, theme::with_alpha(if p.is_light { p.bg_card } else { p.bg_panel }, 220));
    painter.circle_filled(Pos2::new(pill.left() + u * 2.2, pill.center().y), u * 0.9, p.accent_amber);
    bar(pill.left() + u * 4.0, pill.center().y, u * 10.0, u * 1.0, p.text_primary);
}
