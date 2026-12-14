//! Segmented controls and tabs, UI scale, column clipping.
//!
//! * [`segmented`]: the one tab / option-switch control of the app. A rounded
//!   track with a raised "thumb" behind the selected segment.
//! * [`tab_bar`]: full-width segmented control that falls back to icon-only
//!   segments, then to a dropdown, so it never wraps or overflows.
//! * [`compact_tabs`]: natural-width segmented control (app bar page tabs).

use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};

/// One tab: value, icon and (already translated) label, optional tooltip.
pub struct Tab<T> {
    pub value: T,
    pub icon: Icon,
    pub label: String,
    pub tip: Option<String>,
}

impl<T> Tab<T> {
    pub fn new(value: T, icon: Icon, label: impl Into<String>) -> Self {
        Self { value, icon, label: label.into(), tip: None }
    }
    /// Hover text (replaces the label tooltip of icon-only segments).
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = Some(tip.into());
        self
    }
}

const TRACK_PAD: f32 = 3.0;
const ICON_GAP: f32 = 6.0;
const CHEVRON_W: f32 = 14.0;

fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.fonts(|f| f.layout_no_wrap(text.to_string(), theme::font_strong(), Color32::WHITE).size().x)
}

/// Width a segment needs to show icon + label without clipping.
fn seg_width<T>(ui: &egui::Ui, tab: &Tab<T>, icon_only: bool, show_icon: bool) -> f32 {
    if icon_only {
        return size::CONTROL;
    }
    let icon = if show_icon { size::ICON + ICON_GAP } else { 0.0 };
    space::MD * 2.0 + icon + text_width(ui, &tab.label)
}

#[derive(Clone, Copy, PartialEq)]
pub enum SegWidth {
    /// Every segment gets an equal share of the available width.
    Fill,
    /// Each segment is as wide as its content.
    Natural,
    /// The selected segment shows icon + label at its natural width; the others
    /// share the rest as icon-only segments (narrow panels).
    Selected,
}

/// Low-level segmented control. Returns the clicked value (also when the
/// current one is clicked again, so callers can treat it as "go to").
pub fn segmented_ex<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    current: Option<T>,
    tabs: &[Tab<T>],
    width: SegWidth,
    icon_only: bool,
    show_icons: bool,
    height: f32,
) -> Option<T> {
    if tabs.is_empty() {
        return None;
    }
    let n = tabs.len();
    let widths: Vec<f32> = match width {
        SegWidth::Natural => tabs.iter().map(|t| seg_width(ui, t, icon_only, show_icons)).collect(),
        SegWidth::Fill => {
            let w = (ui.available_width() - TRACK_PAD * 2.0) / n as f32;
            vec![w.max(size::CONTROL); n]
        }
        SegWidth::Selected => {
            let avail = ui.available_width() - TRACK_PAD * 2.0;
            let sel = tabs.iter().position(|t| Some(t.value) == current);
            let sel_w = sel.map(|i| seg_width(ui, &tabs[i], false, true)).unwrap_or(0.0);
            let others = n - usize::from(sel.is_some());
            let rest = ((avail - sel_w) / others.max(1) as f32).max(size::CONTROL);
            (0..n).map(|i| if Some(i) == sel { sel_w } else { rest }).collect()
        }
    };
    let total = widths.iter().sum::<f32>() + TRACK_PAD * 2.0;
    let (track, _) = ui.allocate_exact_size(Vec2::new(total, height), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(track, radius::MD + 1.0, theme::BG_WIDGET());

    let anim_id = ui.id().with(("seg_thumb", track.min.x as i32, track.min.y as i32));
    let mut x = track.left() + TRACK_PAD;
    let mut clicked = None;
    let mut sel_rect = None;
    let mut seg_rects = Vec::with_capacity(n);
    for (i, t) in tabs.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(x, track.top() + TRACK_PAD),
            Vec2::new(widths[i], height - TRACK_PAD * 2.0),
        );
        x += widths[i];
        let id = ui.id().with(("seg", track.min.x as i32, track.min.y as i32, i));
        let mut resp = ui.interact(r, id, Sense::click());
        let seg_icon_only = icon_only || (width == SegWidth::Selected && Some(t.value) != current);
        if let Some(tip) = &t.tip {
            resp = resp.on_hover_text(tip);
        } else if seg_icon_only {
            resp = resp.on_hover_text(&t.label);
        }
        if resp.clicked() {
            clicked = Some(t.value);
        }
        if Some(t.value) == current {
            sel_rect = Some(r);
        }
        seg_rects.push((r, resp));
    }
    // Animated thumb behind the selected segment.
    if let Some(target) = sel_rect {
        let ctx = ui.ctx();
        let l = ctx.animate_value_with_time(anim_id.with("l"), target.left(), 0.12);
        let rr = ctx.animate_value_with_time(anim_id.with("r"), target.right(), 0.12);
        let thumb = Rect::from_min_max(Pos2::new(l, target.top()), Pos2::new(rr, target.bottom()));
        let p = theme::palette();
        let fill = if p.is_light { p.bg_card } else { theme::mix(p.bg_widget_hover, p.text_primary, 0.06) };
        painter.rect_filled(thumb.translate(Vec2::new(0.0, 1.0)), radius::MD, Color32::from_black_alpha(40));
        painter.rect_filled(thumb, radius::MD, fill);
    }
    for (i, (r, resp)) in seg_rects.iter().enumerate() {
        let t = &tabs[i];
        let selected = Some(t.value) == current;
        if resp.hovered() && !selected {
            painter.rect_filled(*r, radius::MD, theme::with_alpha(theme::BG_WIDGET_HOVER(), 160));
        }
        let ink = if selected { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
        let icon_tint = if selected { theme::ACCENT_BLUE() } else { ink };
        let clip = painter.with_clip_rect(r.shrink(2.0));
        if icon_only || (width == SegWidth::Selected && !selected) {
            let ir = Rect::from_center_size(r.center(), Vec2::splat(size::ICON_MD));
            icons::image(ui.ctx(), t.icon, size::ICON_MD, icon_tint).paint_at(ui, ir);
            continue;
        }
        let font = if selected { theme::font_strong() } else { theme::font_body() };
        let galley = clip.layout_no_wrap(t.label.clone(), font, ink);
        let content = galley.size().x + if show_icons { size::ICON + ICON_GAP } else { 0.0 };
        let mut cx = (r.center().x - content * 0.5).max(r.left() + space::SM);
        if show_icons {
            let ir = Rect::from_center_size(Pos2::new(cx + size::ICON * 0.5, r.center().y), Vec2::splat(size::ICON));
            icons::image(ui.ctx(), t.icon, size::ICON, icon_tint).paint_at(ui, ir);
            cx += size::ICON + ICON_GAP;
        }
        clip.galley(Pos2::new(cx, r.center().y - galley.size().y * 0.5), galley, ink);
    }
    clicked
}

/// Segmented control that fills the width. Returns a new value when clicked.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, current: T, tabs: &[Tab<T>]) -> Option<T> {
    segmented_ex(ui, Some(current), tabs, SegWidth::Fill, false, false, size::CONTROL)
        .filter(|v| *v != current)
}

/// Natural-width segmented control without icons (inline option switches).
pub fn segmented_inline<T: PartialEq + Copy>(ui: &mut egui::Ui, current: T, tabs: &[Tab<T>]) -> Option<T> {
    segmented_ex(ui, Some(current), tabs, SegWidth::Natural, false, false, size::CONTROL_SM + 2.0)
        .filter(|v| *v != current)
}

/// Draws the tabs and returns the newly clicked value (if any).
///
/// Full-width segments with icon + label when they fit, icon-only segments when
/// they do not, and a dropdown as the last resort.
pub fn tab_bar<T: PartialEq + Copy>(ui: &mut egui::Ui, id_salt: &str, current: T, tabs: &[Tab<T>]) -> Option<T> {
    if tabs.is_empty() {
        return None;
    }
    let avail = ui.available_width() - TRACK_PAD * 2.0;
    let n = tabs.len() as f32;
    let need = tabs.iter().map(|t| seg_width(ui, t, false, true)).fold(0.0_f32, f32::max);
    let need_no_icon = tabs.iter().map(|t| seg_width(ui, t, false, false)).fold(0.0_f32, f32::max);
    let r = if avail / n >= need {
        segmented_ex(ui, Some(current), tabs, SegWidth::Fill, false, true, size::CONTROL)
    } else if avail / n >= need_no_icon {
        segmented_ex(ui, Some(current), tabs, SegWidth::Fill, false, false, size::CONTROL)
    } else if tabs.iter().find(|t| t.value == current).is_some_and(|t| {
        avail >= seg_width(ui, t, false, true) + (n - 1.0) * size::CONTROL * 1.25
    }) {
        // Narrow: keep the current tab readable, the others as icons.
        segmented_ex(ui, Some(current), tabs, SegWidth::Selected, false, true, size::CONTROL)
    } else if avail / n >= size::CONTROL {
        segmented_ex(ui, Some(current), tabs, SegWidth::Fill, true, false, size::CONTROL)
    } else {
        return tab_dropdown(ui, id_salt, current, tabs);
    };
    r.filter(|v| *v != current)
}

/// Total width [`compact_tabs`] needs to show every tab in one row.
pub fn compact_tabs_width<T>(ui: &egui::Ui, tabs: &[Tab<T>]) -> f32 {
    tabs.iter().map(|t| seg_width(ui, t, false, true)).sum::<f32>() + TRACK_PAD * 2.0
}

/// Natural-width segmented tabs (app bar). Falls back to icon-only segments,
/// then to a dropdown. `current = None` highlights no tab; any click (even on
/// the current tab) is returned.
pub fn compact_tabs<T: PartialEq + Copy>(ui: &mut egui::Ui, id_salt: &str, current: Option<T>, tabs: &[Tab<T>]) -> Option<T> {
    if tabs.is_empty() {
        return None;
    }
    let full = compact_tabs_width(ui, tabs);
    let icons_only = size::CONTROL * tabs.len() as f32 + TRACK_PAD * 2.0;
    if full <= ui.available_width() {
        segmented_ex(ui, current, tabs, SegWidth::Natural, false, true, size::CONTROL)
    } else if icons_only <= ui.available_width() {
        segmented_ex(ui, current, tabs, SegWidth::Natural, true, false, size::CONTROL)
    } else {
        let widest = tabs.iter().map(|t| seg_width(ui, t, false, true)).fold(0.0_f32, f32::max);
        let width = (widest + CHEVRON_W + space::SM).min(ui.available_width().max(120.0));
        tab_dropdown_sized(ui, id_salt, current.unwrap_or(tabs[0].value), tabs, width)
    }
}

/// Dropdown form of [`tab_bar`]: full-width button with the current tab, list of all tabs.
pub fn tab_dropdown<T: PartialEq + Copy>(ui: &mut egui::Ui, id_salt: &str, current: T, tabs: &[Tab<T>]) -> Option<T> {
    let width = ui.available_width().max(120.0);
    tab_dropdown_sized(ui, id_salt, current, tabs, width)
}

fn tab_dropdown_sized<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id_salt: &str,
    current: T,
    tabs: &[Tab<T>],
    width: f32,
) -> Option<T> {
    let ctx = ui.ctx().clone();
    let popup_id = ui.make_persistent_id(("ui_kit_tab_dropdown", id_salt));
    let cur = tabs.iter().find(|t| t.value == current).unwrap_or(&tabs[0]);

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, size::CONTROL), Sense::click());
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    if ui.is_rect_visible(rect) {
        let fill = if open || resp.hovered() { theme::BG_WIDGET_HOVER() } else { theme::BG_WIDGET() };
        ui.painter().rect_filled(rect, radius::MD, fill);
        let pad = space::MD;
        let ink = theme::TEXT_PRIMARY();
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad + size::ICON * 0.5, rect.center().y),
            Vec2::splat(size::ICON),
        );
        icons::image(&ctx, cur.icon, size::ICON, theme::ACCENT_BLUE()).paint_at(ui, icon_rect);
        let text_rect = Rect::from_min_max(
            Pos2::new(icon_rect.right() + ICON_GAP, rect.top()),
            Pos2::new(rect.right() - pad - CHEVRON_W, rect.bottom()),
        );
        let galley = ui.painter().layout(cur.label.clone(), theme::font_strong(), ink, f32::INFINITY);
        let painter = ui.painter().with_clip_rect(text_rect);
        painter.galley(Pos2::new(text_rect.left(), rect.center().y - galley.size().y * 0.5), galley, ink);
        paint_chevron(ui.painter(), Pos2::new(rect.right() - pad - CHEVRON_W * 0.5, rect.center().y), theme::TEXT_MUTED());
    }
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    let mut clicked = None;
    egui::popup::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(width - space::MD);
        for t in tabs {
            let b = super::Btn::ghost(t.label.clone())
                .icon(t.icon)
                .selected(t.value == current)
                .fill_width();
            if ui.add(b).clicked() && t.value != current {
                clicked = Some(t.value);
            }
        }
    });
    clicked
}

/// Smallest window (logical points) laid out at 100 %. Only smaller windows
/// shrink the UI, never below `AUTO_MIN`.
const REF_W: f32 = 1200.0;
const REF_H: f32 = 740.0;
const AUTO_MIN: f32 = 0.85;

/// Apply the UI zoom for this frame. `setting` is `PathsConfig::ui_scale`
/// (0 = automatic: 100 %, shrinking a little only on very small windows).
/// Uses the physical window size, which does not depend on the current zoom.
pub fn apply_ui_scale(ctx: &egui::Context, setting: f32) {
    let target = if setting > 0.0 {
        setting.clamp(0.7, 1.6)
    } else {
        let native = ctx.native_pixels_per_point().unwrap_or(1.0).max(0.1);
        let phys = ctx.screen_rect().size() * ctx.pixels_per_point();
        let logical = phys / native;
        if logical.x < 50.0 || logical.y < 50.0 {
            return; // minimized / not laid out yet
        }
        (logical.x / REF_W).min(logical.y / REF_H).clamp(AUTO_MIN, 1.0)
    };
    // Snap to 5 % steps so a window resize doesn't re-layout text every pixel.
    let target = (target * 20.0).round() / 20.0;
    if (ctx.zoom_factor() - target).abs() > 0.001 {
        ctx.set_zoom_factor(target);
    }
}

/// Clip a column's painting to its own rectangle so oversized content never
/// draws over the neighbouring column (egui columns do not clip by default).
pub fn clip_columns(cols: &mut [egui::Ui]) {
    for c in cols.iter_mut() {
        let r = c.max_rect().intersect(c.clip_rect());
        c.set_clip_rect(r);
    }
}

pub(crate) fn paint_chevron(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = 3.5;
    p.add(Shape::line(
        vec![Pos2::new(c.x - s, c.y - s * 0.5), Pos2::new(c.x, c.y + s * 0.5), Pos2::new(c.x + s, c.y - s * 0.5)],
        Stroke::new(1.5_f32, color),
    ));
}
