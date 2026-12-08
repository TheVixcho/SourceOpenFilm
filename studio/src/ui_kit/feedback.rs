//! Feedback: hints, badges, empty states, status dots and viewport overlay pills.

use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Ui, Vec2};

/// Semantic tone for badges, pills and dots.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

impl Tone {
    pub fn color(self) -> Color32 {
        match self {
            Tone::Neutral => theme::TEXT_MUTED(),
            Tone::Accent => theme::ACCENT_BLUE(),
            Tone::Success => theme::SUCCESS(),
            Tone::Warning => theme::WARNING(),
            Tone::Danger => theme::DANGER(),
        }
    }
}

/// Muted help text that wraps (replaces `.small()` + `TEXT_MUTED` labels).
pub fn hint(ui: &mut Ui, text: impl Into<String>) -> egui::Response {
    ui.add(egui::Label::new(theme::caption(text)).wrap())
}

/// Hint with a leading icon in a tinted well (notes, warnings, tips).
pub fn callout(ui: &mut Ui, tone: Tone, icon: Icon, text: impl Into<String>) {
    let c = tone.color();
    egui::Frame::none()
        .fill(theme::with_alpha(c, 28))
        .rounding(radius::MD)
        .inner_margin(egui::Margin::symmetric(space::SM + 2.0, space::SM))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.add(icons::image(ui.ctx(), icon, size::ICON, c));
                ui.add(egui::Label::new(egui::RichText::new(text).font(theme::font_caption()).color(theme::TEXT_PRIMARY())).wrap());
            });
        });
}

/// Small rounded label (counts, states, tags).
pub fn badge(ui: &mut Ui, text: &str, tone: Tone) -> egui::Response {
    let c = tone.color();
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::font_strong_compact(), c);
    let sz = Vec2::new(g.size().x + space::SM * 2.0, g.size().y + space::XS);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect_filled(rect, radius::PILL, theme::with_alpha(c, 34));
    ui.painter().galley(rect.center() - g.size() * 0.5, g, c);
    resp
}

/// Coloured dot (status indicators).
pub fn status_dot(ui: &mut Ui, tone: Tone) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(space::SM + 2.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, tone.color());
    resp
}

/// Centred empty state: big muted icon, title, body, optional action.
pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(space::XL);
        ui.add(icons::image(ui.ctx(), icon, size::ICON_XL, theme::TEXT_FAINT()));
        ui.add_space(space::SM);
        ui.label(theme::heading(title));
        if !body.is_empty() {
            ui.add_space(space::XXS);
            ui.add(egui::Label::new(theme::muted(body)).wrap());
        }
        ui.add_space(space::MD);
    });
}

/// Pill painted over a canvas / 3D viewport (status, hints, labels).
/// `anchor` is the point `align` refers to. Returns the pill rectangle.
pub fn overlay_pill(
    ui: &Ui,
    anchor: Pos2,
    align: Align2,
    icon: Option<Icon>,
    text: &str,
    tone: Tone,
) -> Rect {
    let painter = ui.painter();
    let ink = if tone == Tone::Neutral { theme::OVERLAY_TEXT() } else { tone.color() };
    let g = painter.layout_no_wrap(text.to_string(), theme::font_body(), ink);
    let icon_w = if icon.is_some() { size::ICON + space::XS + 2.0 } else { 0.0 };
    let sz = Vec2::new(g.size().x + icon_w + space::MD * 2.0, size::CONTROL_SM);
    let rect = align.anchor_size(anchor, sz);
    painter.rect_filled(rect, radius::PILL, theme::OVERLAY_BG());
    let mut x = rect.left() + space::MD;
    if let Some(ic) = icon {
        let r = Rect::from_center_size(Pos2::new(x + size::ICON * 0.5, rect.center().y), Vec2::splat(size::ICON));
        icons::image(ui.ctx(), ic, size::ICON, ink).paint_at(ui, r);
        x += icon_w;
    }
    painter.galley(Pos2::new(x, rect.center().y - g.size().y * 0.5), g, ink);
    rect
}

/// Vertical stack of overlay pills from a corner (e.g. loading states top-right).
/// Returns the y where the next pill would go.
pub fn overlay_stack(ui: &Ui, corner: Pos2, align: Align2, items: &[(Option<Icon>, String, Tone)]) -> f32 {
    let mut y = corner.y;
    let down = align.y() != egui::Align::Max;
    for (icon, text, tone) in items {
        let r = overlay_pill(ui, Pos2::new(corner.x, y), align, *icon, text, *tone);
        y = if down { r.bottom() + space::XS } else { r.top() - space::XS };
    }
    y
}
