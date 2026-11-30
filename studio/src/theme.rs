use eframe::egui::{self, Color32, Rounding, Stroke, Vec2};

pub const BG_DARK: Color32 = Color32::from_rgb(17, 19, 25);
pub const BG_PANEL: Color32 = Color32::from_rgb(23, 26, 34);
pub const BG_CARD: Color32 = Color32::from_rgb(29, 33, 44);
pub const BG_WIDGET: Color32 = Color32::from_rgb(37, 42, 56);
pub const BG_WIDGET_HOVER: Color32 = Color32::from_rgb(49, 56, 75);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(46, 52, 69);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(64, 134, 244);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(232, 146, 52);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(92, 196, 128);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(232, 236, 244);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(150, 158, 176);

pub fn apply_studio_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.indent = 14.0;

    let mut v = egui::Visuals::dark();
    v.window_fill = BG_DARK;
    v.panel_fill = BG_PANEL;
    v.faint_bg_color = BG_CARD;
    v.extreme_bg_color = Color32::from_rgb(13, 15, 20);
    v.override_text_color = Some(TEXT_PRIMARY);
    v.selection.bg_fill = ACCENT_BLUE.linear_multiply(0.38);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_BLUE);

    let round = Rounding::same(6.0);
    v.window_rounding = round;
    v.menu_rounding = round;
    v.widgets.noninteractive.bg_fill = BG_CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.rounding = round;

    v.widgets.inactive.bg_fill = BG_WIDGET;
    v.widgets.inactive.weak_bg_fill = BG_WIDGET;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.rounding = round;

    v.widgets.hovered.bg_fill = BG_WIDGET_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_WIDGET_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_BLUE);
    v.widgets.hovered.rounding = round;

    v.widgets.active.bg_fill = ACCENT_BLUE;
    v.widgets.active.weak_bg_fill = ACCENT_BLUE;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.rounding = round;

    style.visuals = v;
    ctx.set_style(style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(10.0))
}

pub fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).strong())
        .fill(ACCENT_BLUE)
        .rounding(Rounding::same(6.0))
}

pub fn accent_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).color(Color32::from_rgb(18, 16, 14)).strong())
        .fill(ACCENT_AMBER)
        .rounding(Rounding::same(6.0))
}
