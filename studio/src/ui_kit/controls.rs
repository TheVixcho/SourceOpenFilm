//! Small input controls: switch, search field, chips.

use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Rect, Response, Sense, Ui, Vec2};

/// iOS / macOS style switch. Toggles `on` when clicked.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let h = 18.0;
    let w = 32.0;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, size::CONTROL_SM), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, ""));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
        let track = Rect::from_center_size(rect.center(), Vec2::new(w, h));
        let off = if resp.hovered() { theme::BG_WIDGET_HOVER() } else { theme::BG_WIDGET() };
        let fill = theme::mix(off, theme::ACCENT_BLUE(), t);
        ui.painter().rect_filled(track, radius::PILL, fill);
        let knob_r = h * 0.5 - 2.5;
        let cx = egui::lerp((track.left() + h * 0.5)..=(track.right() - h * 0.5), t);
        let knob = if theme::palette().is_light && t < 0.5 { theme::BG_CARD() } else { theme::ON_ACCENT() };
        ui.painter().circle_filled(egui::pos2(cx, track.center().y), knob_r, knob);
    }
    resp
}

/// Rounded search box with a leading search icon and a clear button.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, size::CONTROL), Sense::hover());
    ui.painter().rect_filled(rect, radius::MD, theme::BG_INPUT());
    let icon_r = Rect::from_center_size(
        egui::pos2(rect.left() + space::SM + size::ICON * 0.5, rect.center().y),
        Vec2::splat(size::ICON),
    );
    icons::image(ui.ctx(), Icon::Search, size::ICON, theme::TEXT_MUTED()).paint_at(ui, icon_r);
    let clear_w = if text.is_empty() { 0.0 } else { size::CONTROL_SM };
    let edit_rect = Rect::from_min_max(
        egui::pos2(icon_r.right() + space::XS, rect.top()),
        egui::pos2(rect.right() - space::XS - clear_w, rect.bottom()),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let resp = child.add(
        egui::TextEdit::singleline(text)
            .frame(false)
            .hint_text(egui::RichText::new(hint).color(theme::TEXT_FAINT()))
            .desired_width(edit_rect.width())
            .vertical_align(egui::Align::Center),
    );
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, radius::MD, egui::Stroke::new(1.0_f32, theme::ACCENT_BLUE()));
    }
    if !text.is_empty() {
        let cr = Rect::from_min_size(
            egui::pos2(rect.right() - space::XS - clear_w, rect.center().y - clear_w * 0.5),
            Vec2::splat(clear_w),
        );
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(cr));
        if c.add(super::Btn::icon_only(super::Variant::Ghost, Icon::Close).small()).clicked() {
            text.clear();
        }
    }
    resp
}

/// Filter chip: rounded pill that can be selected. Returns the response.
pub fn chip(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::font_body(), theme::TEXT_PRIMARY());
    let w = g.size().x + space::MD * 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, size::CONTROL_SM), Sense::click());
    if ui.is_rect_visible(rect) {
        let (fill, ink) = if selected {
            (theme::SELECTION_FILL(), theme::TEXT_PRIMARY())
        } else if resp.hovered() {
            (theme::BG_WIDGET_HOVER(), theme::TEXT_PRIMARY())
        } else {
            (theme::BG_WIDGET(), theme::TEXT_MUTED())
        };
        ui.painter().rect_filled(rect, radius::PILL, fill);
        if selected {
            ui.painter().rect_stroke(rect, radius::PILL, egui::Stroke::new(1.0_f32, theme::with_alpha(theme::ACCENT_BLUE(), 170)));
        }
        let g = ui.painter().layout_no_wrap(label.to_string(), theme::font_body(), ink);
        ui.painter().galley(rect.center() - g.size() * 0.5, g, ink);
    }
    resp
}

/// Chip bound to a value: selects `value` when clicked.
pub fn chip_value<T: PartialEq>(ui: &mut Ui, current: &mut T, value: T, label: &str) -> Response {
    let mut r = chip(ui, *current == value, label);
    if r.clicked() && *current != value {
        *current = value;
        r.mark_changed();
    }
    r
}
