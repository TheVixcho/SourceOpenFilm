//! Shared responsive widgets.
//!
//! * [`tab_bar`]: a row of equal-width tabs that fills the available width and
//!   collapses into an icon dropdown when the tabs no longer fit, so tab rows
//!   never wrap, overflow or overlap neighbouring panels on small screens.
//! * [`equal_buttons`]: N action buttons sharing one row at the same width.

use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};

/// One tab: value, icon and (already translated) label.
pub struct Tab<T> {
    pub value: T,
    pub icon: Icon,
    pub label: String,
}

impl<T> Tab<T> {
    pub fn new(value: T, icon: Icon, label: impl Into<String>) -> Self {
        Self { value, icon, label: label.into() }
    }
}

const ICON: f32 = 15.0;
const ICON_GAP: f32 = 6.0;
const CHEVRON_W: f32 = 14.0;

fn text_width(ui: &egui::Ui, text: &str, strong: bool) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let w = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x);
    // Bold text is slightly wider than the regular layout.
    if strong {
        w * 1.06
    } else {
        w
    }
}

/// Width a tab needs to show icon + label without clipping.
fn tab_min_width<T>(ui: &egui::Ui, tab: &Tab<T>) -> f32 {
    ui.spacing().button_padding.x * 2.0 + ICON + ICON_GAP + text_width(ui, &tab.label, true)
}

/// Draws the tabs and returns the newly clicked value (if any).
///
/// When every tab fits at the width of the widest one, the tabs are laid out in
/// one row and stretched to fill it; otherwise a single dropdown is shown.
pub fn tab_bar<T: PartialEq + Copy>(ui: &mut egui::Ui, id_salt: &str, current: T, tabs: &[Tab<T>]) -> Option<T> {
    if tabs.is_empty() {
        return None;
    }
    let avail = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let n = tabs.len() as f32;
    let need = tabs.iter().map(|t| tab_min_width(ui, t)).fold(0.0_f32, f32::max);
    let fill = (avail - gap * (n - 1.0)) / n;

    if fill >= need {
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        ui.horizontal(|ui| {
            for t in tabs {
                let btn = icons::toggle_button(&ctx, t.value == current, t.icon, &t.label);
                if ui.add_sized([fill, theme::BTN_H], btn).clicked() && t.value != current {
                    clicked = Some(t.value);
                }
            }
        });
        clicked
    } else {
        tab_dropdown(ui, id_salt, current, tabs)
    }
}

/// Total width [`compact_tabs`] needs to show every tab in one row.
pub fn compact_tabs_width<T>(ui: &egui::Ui, tabs: &[Tab<T>]) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    tabs.iter().map(|t| tab_min_width(ui, t)).sum::<f32>() + gap * (tabs.len().max(1) as f32 - 1.0)
}

/// Natural-width tabs (each as wide as its label) — for bars that hold other
/// things too, like the menu bar. Collapses into a compact dropdown when the
/// row does not fit in the available width. `current = None` highlights no
/// tab; any click (even on the current tab) is returned.
pub fn compact_tabs<T: PartialEq + Copy>(ui: &mut egui::Ui, id_salt: &str, current: Option<T>, tabs: &[Tab<T>]) -> Option<T> {
    if tabs.is_empty() {
        return None;
    }
    let gap = ui.spacing().item_spacing.x;
    let widths: Vec<f32> = tabs.iter().map(|t| tab_min_width(ui, t)).collect();
    let total = widths.iter().sum::<f32>() + gap * (tabs.len() as f32 - 1.0);
    if total <= ui.available_width() {
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        for (t, w) in tabs.iter().zip(widths) {
            let btn = icons::toggle_button(&ctx, Some(t.value) == current, t.icon, &t.label);
            if ui.add_sized([w, theme::BTN_H], btn).clicked() {
                clicked = Some(t.value);
            }
        }
        clicked
    } else {
        let widest = tabs.iter().map(|t| tab_min_width(ui, t)).fold(0.0_f32, f32::max);
        let width = (widest + CHEVRON_W + 8.0).min(ui.available_width().max(120.0));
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

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, theme::BTN_H), Sense::click());
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    if ui.is_rect_visible(rect) {
        let v = if open { &ui.visuals().widgets.open } else { ui.style().interact(&resp) };
        ui.painter().rect(rect, 6.0, theme::ACCENT_BLUE(), v.bg_stroke);
        let pad = ui.spacing().button_padding.x;
        let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + pad + ICON * 0.5, rect.center().y), Vec2::splat(ICON));
        icons::image(&ctx, cur.icon, ICON, Color32::WHITE).paint_at(ui, icon_rect);
        let text_rect = Rect::from_min_max(
            Pos2::new(icon_rect.right() + ICON_GAP, rect.top()),
            Pos2::new(rect.right() - pad - CHEVRON_W, rect.bottom()),
        );
        let font = egui::TextStyle::Button.resolve(ui.style());
        let galley = ui.painter().layout(cur.label.clone(), font, Color32::WHITE, f32::INFINITY);
        let painter = ui.painter().with_clip_rect(text_rect);
        painter.galley(Pos2::new(text_rect.left(), rect.center().y - galley.size().y * 0.5), galley, Color32::WHITE);
        paint_chevron(ui.painter(), Pos2::new(rect.right() - pad - CHEVRON_W * 0.5, rect.center().y), Color32::WHITE);
    }
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    let mut clicked = None;
    egui::popup::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        let w = tabs
            .iter()
            .map(|t| tab_min_width(ui, t))
            .fold(width - 12.0, f32::max);
        ui.set_min_width(w);
        for t in tabs {
            let btn = icons::toggle_button(&ctx, t.value == current, t.icon, &t.label);
            if ui.add_sized([w, theme::BTN_H], btn).clicked() && t.value != current {
                clicked = Some(t.value);
            }
        }
    });
    clicked
}

/// Reference window size (logical points) the layout is designed for. Smaller
/// windows get a proportionally smaller UI so nothing overlaps or clips.
const REF_W: f32 = 1680.0;
const REF_H: f32 = 940.0;
const AUTO_MIN: f32 = 0.70;

/// Apply the UI zoom for this frame. `setting` is `PathsConfig::ui_scale`
/// (0 = automatic). Uses the physical window size, which does not depend on the
/// current zoom, so this never oscillates.
pub fn apply_ui_scale(ctx: &egui::Context, setting: f32) {
    let target = if setting > 0.0 {
        setting.clamp(0.6, 1.6)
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

fn paint_chevron(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = 3.5;
    p.add(Shape::line(
        vec![Pos2::new(c.x - s, c.y - s * 0.5), Pos2::new(c.x, c.y + s * 0.5), Pos2::new(c.x + s, c.y - s * 0.5)],
        Stroke::new(1.5_f32, color),
    ));
}
