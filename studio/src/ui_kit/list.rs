//! List rows: full-width, hover highlight, selection fill, optional actions
//! that appear on hover.

use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Response, Sense, Ui, Vec2};

/// Draws one list row. `content(ui, hovered)` lays out the row left to right
/// (vertically centred); show secondary actions only when `hovered` to keep
/// lists calm. Returns the row's click response.
pub fn list_row(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    selected: bool,
    content: impl FnOnce(&mut Ui, bool),
) -> Response {
    list_row_h(ui, id_salt, selected, size::ROW, content)
}

/// [`list_row`] with a custom height (e.g. rows with a subtitle line).
pub fn list_row_h(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    selected: bool,
    height: f32,
    content: impl FnOnce(&mut Ui, bool),
) -> Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let id = ui.id().with(("ui_kit_list_row", id_salt));
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    if ui.is_rect_visible(rect) {
        if selected {
            ui.painter().rect_filled(rect, radius::MD, theme::SELECTION_FILL());
            let bar = egui::Rect::from_min_size(rect.min + Vec2::new(0.0, space::SM), Vec2::new(3.0, rect.height() - space::SM * 2.0));
            ui.painter().rect_filled(bar, radius::SM, theme::ACCENT_BLUE());
        } else if hovered {
            ui.painter().rect_filled(rect, radius::MD, theme::HOVER_FILL());
        }
    }
    let inner = rect.shrink2(Vec2::new(space::SM, 0.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = space::SM;
    content(&mut child, hovered);
    resp
}
