//! Small inspector helpers shared by the Animator panels. Built only from theme
//! tokens and `ui_kit` so every row lines up with the rest of the app.
//! Candidates for promotion into `ui_kit` (see `part_grid`, `lr_row`, `drag3_row`).

use super::*;
use crate::theme::{radius, size, space};
use crate::ui_kit;
use std::ops::RangeInclusive;

/// Width left for the value box next to an inspector slider.
const VALUE_W: f32 = size::CONTROL * 2.0;

/// Property-row label from an i18n key, without the trailing colon that the
/// older inline labels carried ("Name:" -> "Name").
pub(super) fn plabel(i18n: &I18n, key: &str) -> String {
    i18n.t(key).trim_end().trim_end_matches(':').trim_end().to_string()
}

/// Slider property row with a fixed number of decimals (and optional suffix).
pub(super) fn slider_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    decimals: usize,
    suffix: &str,
) -> egui::Response {
    ui_kit::property_row(ui, label, |ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - VALUE_W).max(VALUE_W);
        ui.add(egui::Slider::new(value, range).max_decimals(decimals).suffix(suffix))
    })
}

/// Slider row that reports `(drag_started, changed)` (for undo snapshots).
pub(super) fn slider_row_ds(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
) -> (bool, bool) {
    let r = slider_row(ui, label, value, range, 2, "");
    (r.drag_started(), r.changed())
}

/// Two compact drag values (left / right side) in one property row.
/// Returns `(drag_started, changed)`.
pub(super) fn lr_row(
    ui: &mut egui::Ui,
    i18n: &I18n,
    label: &str,
    left: &mut f32,
    right: &mut f32,
    range: RangeInclusive<f32>,
) -> (bool, bool) {
    ui_kit::property_row(ui, label, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let w = ((ui.available_width() - space::XS) * 0.5).max(size::CONTROL);
        let l = format!("{} ", i18n.t("an_side_l"));
        let r = format!("{} ", i18n.t("an_side_r"));
        let rl = ui.add_sized(
            [w, size::CONTROL_SM],
            egui::DragValue::new(left).prefix(l).range(range.clone()).speed(0.02),
        );
        let rr = ui.add_sized(
            [w, size::CONTROL_SM],
            egui::DragValue::new(right).prefix(r).range(range).speed(0.02),
        );
        (rl.drag_started() || rr.drag_started(), rl.changed() || rr.changed())
    })
}

/// Three compact drag values in one property row, each with a short prefix and
/// an optional range. Returns `(drag_started, changed)`.
pub(super) fn drag3_row(
    ui: &mut egui::Ui,
    label: &str,
    values: &mut [f32; 3],
    prefixes: [String; 3],
    ranges: Option<[RangeInclusive<f32>; 3]>,
    speed: f64,
) -> (bool, bool) {
    ui_kit::property_row(ui, label, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let w = ((ui.available_width() - space::XS * 2.0) / 3.0).max(size::CONTROL);
        let mut started = false;
        let mut changed = false;
        for (i, prefix) in prefixes.into_iter().enumerate() {
            let mut dv = egui::DragValue::new(&mut values[i]).prefix(format!("{prefix} ")).speed(speed);
            if let Some(r) = &ranges {
                dv = dv.range(r[i].clone());
            }
            let resp = ui.add_sized([w, size::CONTROL_SM], dv);
            started |= resp.drag_started();
            changed |= resp.changed();
        }
        (started, changed)
    })
}

/// Grid of clickable "part" chips (face parts, body parts): a coloured dot that
/// mirrors the 3D pins plus the part name. Returns the index that was clicked.
pub(super) fn part_grid(ui: &mut egui::Ui, items: &[(String, Color32, bool)], per_row: usize) -> Option<usize> {
    let per_row = per_row.max(1);
    let gap = space::XS;
    let mut clicked = None;
    ui.spacing_mut().item_spacing.y = gap;
    for (row_i, row) in items.chunks(per_row).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let w = ((ui.available_width() - gap * (per_row as f32 - 1.0)) / per_row as f32).max(size::CONTROL);
            for (col_i, (label, col, selected)) in row.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, size::CONTROL), egui::Sense::click());
                if ui.is_rect_visible(rect) {
                    let p = ui.painter();
                    let fill = if *selected {
                        theme::mix(theme::BG_WIDGET(), *col, 0.22)
                    } else if resp.hovered() {
                        theme::BG_WIDGET_HOVER()
                    } else {
                        theme::BG_WIDGET()
                    };
                    p.rect_filled(rect, radius::MD, fill);
                    if *selected {
                        p.rect_stroke(rect, radius::MD, Stroke::new(1.5_f32, *col));
                    }
                    let dot = egui::pos2(rect.left() + space::MD, rect.center().y);
                    p.circle_filled(dot, space::XS, *col);
                    let font = if *selected { theme::font_strong() } else { theme::font_body() };
                    let text_rect = Rect::from_min_max(
                        egui::pos2(dot.x + space::SM + space::XS, rect.top()),
                        egui::pos2(rect.right() - space::XS, rect.bottom()),
                    );
                    let g = p.layout_no_wrap(label.clone(), font, theme::TEXT_PRIMARY());
                    p.with_clip_rect(text_rect).galley(
                        egui::pos2(text_rect.left(), rect.center().y - g.size().y * 0.5),
                        g,
                        theme::TEXT_PRIMARY(),
                    );
                }
                if resp.clicked() {
                    clicked = Some(row_i * per_row + col_i);
                }
            }
        });
    }
    clicked
}

/// Header row for the selected part: coloured dot + title on the left,
/// `actions` right-aligned.
pub(super) fn part_header(ui: &mut egui::Ui, color: Color32, title: &str, actions: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(space::MD, size::CONTROL_SM), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), space::XS, color);
        ui.label(theme::strong(title));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XXS;
            actions(ui);
        });
    });
}

/// One bone in a list: name, plus a key marker when the bone has keyframes.
pub(super) fn bone_row(ui: &mut egui::Ui, bone: &str, selected: bool, keyed: bool, keyed_tip: &str) -> bool {
    ui_kit::list_row_h(ui, ("an_bone_row", bone), selected, size::CONTROL_SM + space::XS, |ui, _hovered| {
        let ink = if selected { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
        ui.add(egui::Label::new(egui::RichText::new(bone).font(theme::font_body()).color(ink)).truncate());
        if keyed {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(icons::image(ui.ctx(), Icon::Key, size::ICON, theme::KEYFRAME()))
                    .on_hover_text(keyed_tip);
            });
        }
    })
    .clicked()
}
