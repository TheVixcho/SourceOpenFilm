//! Runtime-switchable UI theme for SourceOpenFilm Studio.
//!
//! Historically the palette was a set of `pub const Color32` values baked into
//! the binary, so the app only had one dark look. On Windows the fixed dark
//! panels clashed with the system's light mode. The palette is now a runtime
//! value: every colour is read through a function (`theme::BG_DARK()`, ...) that
//! returns the active theme's colour, and the user picks a theme in Settings.
//!
//! The selector in Settings renders a live window miniature per theme, matching
//! the theme picker built for ProyecThor.

use eframe::egui::{self, Color32, Rounding, Stroke, Vec2};
use std::sync::RwLock;

/// One complete colour scheme. Field names mirror the historical constants so
/// the rest of the app keeps using the same vocabulary.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Deepest background (central canvas, window fill).
    pub bg_dark: Color32,
    /// Side/top panels.
    pub bg_panel: Color32,
    /// Card surfaces inside panels.
    pub bg_card: Color32,
    /// Interactive widget rest colour.
    pub bg_widget: Color32,
    /// Interactive widget hover colour.
    pub bg_widget_hover: Color32,
    /// Hairline borders.
    pub border_subtle: Color32,
    /// Primary accent (buttons, selection).
    pub accent_blue: Color32,
    /// Secondary accent (section headers, warnings).
    pub accent_amber: Color32,
    /// Success / ready accent.
    pub accent_green: Color32,
    /// Main text.
    pub text_primary: Color32,
    /// Muted / secondary text.
    pub text_muted: Color32,
    /// Extreme background (text inputs), slightly darker/lighter than bg_dark.
    pub extreme_bg: Color32,
    /// Ink colour used on top of the amber accent (dark text on bright amber).
    pub accent_ink: Color32,
    /// Whether egui's light base visuals should be used (affects shadows,
    /// default widget text, scrollbars that we do not override explicitly).
    pub is_light: bool,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Metadata + palette for one selectable theme.
pub struct ThemeDef {
    /// Stable id persisted in config.
    pub id: &'static str,
    /// i18n key for the display name.
    pub name_key: &'static str,
    /// i18n key for the short descriptive tag.
    pub tag_key: &'static str,
    pub palette: Palette,
}

/// All selectable themes. The first entry is the default (Aurora).
pub static THEMES: &[ThemeDef] = &[
    // 0 — Aurora (modern phone-app dark: vivid blue accent, soft surfaces).
    ThemeDef {
        id: "aurora",
        name_key: "theme_aurora",
        tag_key: "theme_aurora_tag",
        palette: Palette {
            bg_dark: rgb(11, 11, 16),
            bg_panel: rgb(20, 20, 27),
            bg_card: rgb(29, 29, 39),
            bg_widget: rgb(41, 41, 54),
            bg_widget_hover: rgb(55, 55, 72),
            border_subtle: rgb(47, 47, 62),
            accent_blue: rgb(10, 132, 255),
            accent_amber: rgb(255, 159, 10),
            accent_green: rgb(48, 209, 88),
            text_primary: rgb(246, 246, 250),
            text_muted: rgb(150, 150, 172),
            extreme_bg: rgb(8, 8, 12),
            accent_ink: rgb(24, 16, 0),
            is_light: false,
        },
    },
    // 1 — Dark (the original SourceOpenFilm look).
    ThemeDef {
        id: "dark",
        name_key: "theme_dark",
        tag_key: "theme_dark_tag",
        palette: Palette {
            bg_dark: rgb(16, 16, 16),
            bg_panel: rgb(24, 24, 24),
            bg_card: rgb(32, 32, 32),
            bg_widget: rgb(44, 44, 44),
            bg_widget_hover: rgb(60, 60, 60),
            border_subtle: rgb(54, 54, 54),
            accent_blue: rgb(120, 120, 120),
            accent_amber: rgb(170, 170, 170),
            accent_green: rgb(150, 150, 150),
            text_primary: rgb(232, 232, 232),
            text_muted: rgb(150, 150, 150),
            extreme_bg: rgb(10, 10, 10),
            accent_ink: rgb(16, 16, 16),
            is_light: false,
        },
    },
    // 1 — Light (for Windows light mode and daytime use).
    ThemeDef {
        id: "light",
        name_key: "theme_light",
        tag_key: "theme_light_tag",
        palette: Palette {
            bg_dark: rgb(240, 242, 246),
            bg_panel: rgb(248, 249, 252),
            bg_card: rgb(255, 255, 255),
            bg_widget: rgb(233, 236, 242),
            bg_widget_hover: rgb(221, 226, 235),
            border_subtle: rgb(205, 210, 220),
            accent_blue: rgb(26, 115, 232),
            accent_amber: rgb(201, 113, 20),
            accent_green: rgb(40, 150, 86),
            text_primary: rgb(28, 32, 40),
            text_muted: rgb(96, 104, 120),
            extreme_bg: rgb(255, 255, 255),
            accent_ink: rgb(255, 255, 255),
            is_light: true,
        },
    },
    // 2 — Midnight (deep blue, high-contrast dark).
    ThemeDef {
        id: "midnight",
        name_key: "theme_midnight",
        tag_key: "theme_midnight_tag",
        palette: Palette {
            bg_dark: rgb(9, 12, 24),
            bg_panel: rgb(14, 19, 38),
            bg_card: rgb(20, 27, 52),
            bg_widget: rgb(28, 38, 70),
            bg_widget_hover: rgb(40, 54, 96),
            border_subtle: rgb(36, 48, 86),
            accent_blue: rgb(70, 160, 255),
            accent_amber: rgb(240, 170, 60),
            accent_green: rgb(74, 200, 150),
            text_primary: rgb(226, 234, 250),
            text_muted: rgb(132, 148, 182),
            extreme_bg: rgb(6, 8, 18),
            accent_ink: rgb(10, 14, 26),
            is_light: false,
        },
    },
    // 3 — Deadlock (muted green, matches the game's palette).
    ThemeDef {
        id: "deadlock",
        name_key: "theme_deadlock",
        tag_key: "theme_deadlock_tag",
        palette: Palette {
            bg_dark: rgb(16, 22, 18),
            bg_panel: rgb(22, 31, 25),
            bg_card: rgb(29, 41, 33),
            bg_widget: rgb(39, 54, 43),
            bg_widget_hover: rgb(52, 71, 57),
            border_subtle: rgb(49, 67, 53),
            accent_blue: rgb(120, 190, 110),
            accent_amber: rgb(214, 160, 74),
            accent_green: rgb(140, 210, 120),
            text_primary: rgb(228, 234, 224),
            text_muted: rgb(150, 164, 148),
            extreme_bg: rgb(11, 16, 13),
            accent_ink: rgb(14, 20, 12),
            is_light: false,
        },
    },
    // 4 — Amethyst (violet).
    ThemeDef {
        id: "amethyst",
        name_key: "theme_amethyst",
        tag_key: "theme_amethyst_tag",
        palette: Palette {
            bg_dark: rgb(22, 15, 33),
            bg_panel: rgb(30, 20, 45),
            bg_card: rgb(40, 27, 60),
            bg_widget: rgb(54, 37, 80),
            bg_widget_hover: rgb(72, 50, 104),
            border_subtle: rgb(64, 45, 92),
            accent_blue: rgb(168, 110, 247),
            accent_amber: rgb(236, 158, 80),
            accent_green: rgb(110, 205, 150),
            text_primary: rgb(238, 230, 250),
            text_muted: rgb(166, 150, 188),
            extreme_bg: rgb(16, 10, 24),
            accent_ink: rgb(18, 12, 26),
            is_light: false,
        },
    },
    // 5 — Sandstone (warm light theme).
    ThemeDef {
        id: "sandstone",
        name_key: "theme_sandstone",
        tag_key: "theme_sandstone_tag",
        palette: Palette {
            bg_dark: rgb(238, 232, 222),
            bg_panel: rgb(245, 240, 231),
            bg_card: rgb(252, 249, 243),
            bg_widget: rgb(233, 225, 212),
            bg_widget_hover: rgb(222, 212, 196),
            border_subtle: rgb(209, 198, 180),
            accent_blue: rgb(180, 95, 60),
            accent_amber: rgb(186, 120, 35),
            accent_green: rgb(90, 140, 70),
            text_primary: rgb(50, 40, 30),
            text_muted: rgb(120, 106, 88),
            extreme_bg: rgb(252, 249, 243),
            accent_ink: rgb(255, 255, 255),
            is_light: true,
        },
    },
];

#[allow(dead_code)]
pub fn theme_count() -> usize {
    THEMES.len()
}

/// Resolve a persisted theme id to its index, defaulting to the dark theme.
pub fn index_of(id: &str) -> usize {
    THEMES
        .iter()
        .position(|t| t.id == id)
        .unwrap_or(0)
}

pub fn id_of(index: usize) -> &'static str {
    THEMES.get(index).unwrap_or(&THEMES[0]).id
}

static ACTIVE: RwLock<Palette> = RwLock::new(THEMES[0].palette);

fn active() -> Palette {
    *ACTIVE.read().unwrap()
}

/// Switch the active palette by theme index (clamped) and return it.
fn set_active(index: usize) -> Palette {
    let def = THEMES.get(index).unwrap_or(&THEMES[0]);
    *ACTIVE.write().unwrap() = def.palette;
    def.palette
}

// ── Colour accessors ─────────────────────────────────────────────────────────
// These keep the historical `theme::NAME` call sites working; the only change
// is that they are now function calls that read the active palette.

#[allow(non_snake_case)]
pub fn BG_DARK() -> Color32 {
    active().bg_dark
}
#[allow(non_snake_case)]
pub fn BG_PANEL() -> Color32 {
    active().bg_panel
}
#[allow(non_snake_case)]
pub fn BG_CARD() -> Color32 {
    active().bg_card
}
#[allow(non_snake_case)]
pub fn BG_WIDGET() -> Color32 {
    active().bg_widget
}
#[allow(non_snake_case, dead_code)]
pub fn BG_WIDGET_HOVER() -> Color32 {
    active().bg_widget_hover
}
#[allow(non_snake_case)]
pub fn BORDER_SUBTLE() -> Color32 {
    active().border_subtle
}
#[allow(non_snake_case)]
pub fn ACCENT_BLUE() -> Color32 {
    active().accent_blue
}
#[allow(non_snake_case)]
pub fn ACCENT_AMBER() -> Color32 {
    active().accent_amber
}
#[allow(non_snake_case)]
pub fn ACCENT_GREEN() -> Color32 {
    active().accent_green
}
#[allow(non_snake_case)]
pub fn TEXT_PRIMARY() -> Color32 {
    active().text_primary
}
#[allow(non_snake_case)]
pub fn TEXT_MUTED() -> Color32 {
    active().text_muted
}

/// Body text size for every widget and label (points, before UI zoom).
pub const FONT_BODY: f32 = 13.0;
/// Headings and page titles.
pub const FONT_HEADING: f32 = 16.0;
/// Text painted inside compact canvases (timeline clips, badges, rulers).
pub const FONT_COMPACT: f32 = 11.0;
/// Height shared by every button, toggle, dropdown and text field.
pub const BTN_H: f32 = 32.0;
/// Corner radius of buttons, inputs and menus (phone-app look).
pub const RADIUS: f32 = 10.0;
/// Corner radius of cards and windows.
pub const RADIUS_CARD: f32 = 16.0;

pub fn font_body() -> egui::FontId {
    egui::FontId::proportional(FONT_BODY)
}

pub fn font_compact() -> egui::FontId {
    egui::FontId::proportional(FONT_COMPACT)
}

pub fn font_mono_compact() -> egui::FontId {
    egui::FontId::monospace(FONT_COMPACT - 0.5)
}

pub fn font_heading() -> egui::FontId {
    egui::FontId::proportional(FONT_HEADING)
}

/// Apply the theme at `index` to egui and the global palette.
pub fn apply_theme(ctx: &egui::Context, index: usize) {
    let p = set_active(index);

    let mut style = (*ctx.style()).clone();
    // One type scale for the whole app: every widget and label (including
    // `.small()` text) uses the body size, headings are one step up.
    use egui::{FontId, TextStyle};
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(FONT_BODY)),
        (TextStyle::Body, FontId::proportional(FONT_BODY)),
        (TextStyle::Button, FontId::proportional(FONT_BODY)),
        (TextStyle::Monospace, FontId::monospace(FONT_BODY - 0.5)),
        (TextStyle::Heading, FontId::proportional(FONT_HEADING)),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(14.0, 6.0);
    // Every regular button / combo / text field shares this height.
    style.spacing.interact_size = Vec2::new(40.0, BTN_H);
    style.spacing.combo_height = 320.0;
    style.spacing.window_margin = egui::Margin::same(14.0);
    style.spacing.indent = 14.0;

    let mut v = if p.is_light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    v.window_fill = p.bg_dark;
    v.panel_fill = p.bg_panel;
    v.faint_bg_color = p.bg_card;
    v.extreme_bg_color = p.extreme_bg;
    v.override_text_color = Some(p.text_primary);
    v.selection.bg_fill = p.accent_blue.linear_multiply(0.38);
    v.selection.stroke = Stroke::new(1.0_f32, p.accent_blue);
    v.hyperlink_color = p.accent_blue;

    let round = Rounding::same(RADIUS);
    v.window_rounding = Rounding::same(RADIUS_CARD);
    v.menu_rounding = round;
    v.widgets.noninteractive.bg_fill = p.bg_card;
    v.widgets.noninteractive.weak_bg_fill = p.bg_card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_muted);
    v.widgets.noninteractive.rounding = round;

    v.widgets.inactive.bg_fill = p.bg_widget;
    v.widgets.inactive.weak_bg_fill = p.bg_widget;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.inactive.rounding = round;

    v.widgets.hovered.bg_fill = p.bg_widget_hover;
    v.widgets.hovered.weak_bg_fill = p.bg_widget_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent_blue.linear_multiply(0.6));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.hovered.rounding = round;

    v.widgets.active.bg_fill = p.accent_blue;
    v.widgets.active.weak_bg_fill = p.accent_blue;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent_blue);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.rounding = round;

    v.widgets.open.bg_fill = p.bg_widget;
    v.widgets.open.weak_bg_fill = p.bg_widget;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.open.rounding = round;

    style.visuals = v;
    ctx.set_style(style);
}

/// Back-compat wrapper: apply the default (dark) theme.
#[allow(dead_code)]
pub fn apply_studio_theme(ctx: &egui::Context) {
    apply_theme(ctx, 0);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD())
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE()))
        .rounding(Rounding::same(RADIUS_CARD))
        .inner_margin(egui::Margin::same(14.0))
}

pub fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).strong())
        .fill(ACCENT_BLUE())
        .rounding(Rounding::same(BTN_H / 2.0))
        .min_size(Vec2::new(0.0, BTN_H))
}

pub fn accent_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).color(active().accent_ink).strong())
        .fill(ACCENT_AMBER())
        .rounding(Rounding::same(BTN_H / 2.0))
        .min_size(Vec2::new(0.0, BTN_H))
}

/// Ink colour to draw on top of the amber accent for the current theme.
#[allow(dead_code)]
pub fn accent_ink() -> Color32 {
    active().accent_ink
}
