//! Property rows: a fixed-width muted label column and a control that fills the
//! rest of the row. Inspector panels are built from these so labels and
//! controls line up everywhere.

use super::controls::toggle;
use crate::theme::{self, size, space};
use eframe::egui::{self, Response, Ui};

/// Label column + control. The closure gets a `Ui` already sized to the
/// remaining width.
pub fn property_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let label_w = size::LABEL_W.min(ui.available_width() * 0.42);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(label_w, size::CONTROL_SM), egui::Sense::hover());
        let g = ui.painter().layout(
            label.to_string(),
            theme::font_body(),
            theme::TEXT_MUTED(),
            label_w,
        );
        let truncated = g.size().x > label_w + 0.5 || g.rows.len() > 1;
        let painter = ui.painter().with_clip_rect(r);
        let galley = if truncated {
            let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), theme::font_body(), theme::TEXT_MUTED());
            job.wrap = egui::text::TextWrapping::truncate_at_width(label_w);
            ui.fonts(|f| f.layout_job(job))
        } else {
            g
        };
        painter.galley(egui::pos2(r.left(), r.center().y - galley.size().y * 0.5), galley, theme::TEXT_MUTED());
        if truncated {
            resp.on_hover_text(label);
        }
        add(ui)
    })
    .inner
}

/// Slider filling the row, value box on the right.
pub fn prop_slider<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
) -> Response {
    property_row(ui, label, |ui| {
        fit_slider(ui, egui::Slider::new(value, range))
    })
}

/// Slider with a suffix (units) shown in the value box.
pub fn prop_slider_suffix<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    suffix: &str,
) -> Response {
    property_row(ui, label, |ui| {
        fit_slider(ui, egui::Slider::new(value, range).suffix(suffix))
    })
}

/// Drag value filling the row.
pub fn prop_drag<N: egui::emath::Numeric>(ui: &mut Ui, label: &str, value: &mut N, speed: f64) -> Response {
    property_row(ui, label, |ui| {
        let w = ui.available_width();
        ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(value).speed(speed))
    })
}

/// X / Y / Z drag values with axis-coloured prefixes. Returns true if changed.
pub fn prop_vec3(ui: &mut Ui, label: &str, v: &mut [f32; 3], speed: f64) -> bool {
    property_row(ui, label, |ui| vec3_inline(ui, v, speed))
}

/// [`prop_vec3`] with a unit suffix on each field (e.g. "°" for rotations).
pub fn prop_vec3_suffix(ui: &mut Ui, label: &str, v: &mut [f32; 3], speed: f64, suffix: &str) -> bool {
    property_row(ui, label, |ui| vec3_inline_suffix(ui, v, speed, suffix))
}

/// The three axis drags without a label (for custom rows).
pub fn vec3_inline(ui: &mut Ui, v: &mut [f32; 3], speed: f64) -> bool {
    vec3_inline_suffix(ui, v, speed, "")
}

/// [`vec3_inline`] with a unit suffix.
pub fn vec3_inline_suffix(ui: &mut Ui, v: &mut [f32; 3], speed: f64, suffix: &str) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = space::XS;
    let w = ((ui.available_width() - space::XS * 2.0) / 3.0).max(40.0);
    for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
        let r = ui.add_sized(
            [w, size::CONTROL_SM],
            egui::DragValue::new(&mut v[i]).speed(speed).prefix(format!("{axis} ")).suffix(suffix),
        );
        // Axis colour cue under each field.
        let y = r.rect.bottom() - 1.0;
        ui.painter().hline(
            (r.rect.left() + 4.0)..=(r.rect.right() - 4.0),
            y,
            egui::Stroke::new(2.0_f32, theme::with_alpha(theme::axis_color(i), 200)),
        );
        changed |= r.changed();
    }
    changed
}

/// Label on the left, switch on the right.
pub fn prop_toggle(ui: &mut Ui, label: &str, value: &mut bool) -> Response {
    ui.horizontal(|ui| {
        let g = ui.painter().layout(label.to_string(), theme::font_body(), theme::TEXT_PRIMARY(), ui.available_width() - 48.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x, size::CONTROL_SM), egui::Sense::hover());
        ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y * 0.5), g, theme::TEXT_PRIMARY());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| toggle(ui, value))
            .inner
    })
    .inner
}

/// RGB colour picker in a property row.
pub fn prop_color(ui: &mut Ui, label: &str, rgb: &mut [f32; 3]) -> Response {
    property_row(ui, label, |ui| ui.color_edit_button_rgb(rgb))
}

/// Combo box filling the row. `selected_text` is what the closed box shows.
pub fn prop_combo<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    selected_text: impl Into<egui::WidgetText>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    property_row(ui, label, |ui| {
        let w = ui.available_width();
        egui::ComboBox::from_id_salt(id_salt)
            .width(w - space::SM)
            .selected_text(selected_text)
            .show_ui(ui, add_contents)
            .inner
    })
}

/// Adds `slider` so that it fills exactly the width left in the row.
///
/// A slider's total width is its track plus the value box, and the box grows
/// with the text ("0.0600 m"). Reserving a fixed guess for it makes rows a
/// few points too wide, and a resizable side panel takes its content's width,
/// so it would grow every frame. This measures what the value box took and
/// reserves that (plus a margin) from the next frame on.
pub fn fit_slider(ui: &mut Ui, slider: egui::Slider<'_>) -> Response {
    let id = ui.id().with(("fit_slider", ui.next_auto_id()));
    let reserve: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(size::CONTROL * 3.0);
    let track = (ui.available_width() - reserve).max(size::CONTROL);
    ui.spacing_mut().slider_width = track;
    let r = ui.add(slider);
    let used = r.rect.width() - track + space::SM;
    if used.is_finite() && (used - reserve).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used.max(0.0)));
    }
    r
}
