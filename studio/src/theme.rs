//! Design system for SourceOpenFilm Studio: palettes, design tokens and the
//! egui style built from them.
//!
//! Rules for UI code (enforced by `ui_kit::guard` tests):
//! * Colours come from the accessors below (`theme::BG_PANEL()`,
//!   `theme::DANGER()`, `theme::categorical(i)`, ...). No `Color32::from_rgb`
//!   in UI files.
//! * Sizes come from the token constants ([`space`], [`radius`], [`size`],
//!   `FONT_*`). No literal font sizes or corner radii in UI files.
//! * Widgets come from `ui_kit` (buttons, segmented controls, sections,
//!   property rows, list rows, toolbars, overlays, sheets).
//!
//! The palette is a runtime value so the user can switch themes in Settings.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, Vec2};
use std::sync::RwLock;

/// One complete colour scheme. Field names mirror the historical constants so
/// the rest of the app keeps using the same vocabulary.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Deepest background (central canvas, viewport surround).
    pub bg_dark: Color32,
    /// Side/top panels.
    pub bg_panel: Color32,
    /// Card / raised surfaces inside panels.
    pub bg_card: Color32,
    /// Interactive widget rest colour.
    pub bg_widget: Color32,
    /// Interactive widget hover colour.
    pub bg_widget_hover: Color32,
    /// Hairline borders and separators.
    pub border_subtle: Color32,
    /// Primary accent (primary buttons, selection, focus).
    pub accent_blue: Color32,
    /// Secondary accent (keyframes, highlights, warnings).
    pub accent_amber: Color32,
    /// Success / ready accent.
    pub accent_green: Color32,
    /// Destructive actions and errors.
    pub danger: Color32,
    /// Main text.
    pub text_primary: Color32,
    /// Muted / secondary text.
    pub text_muted: Color32,
    /// Text inputs background.
    pub extreme_bg: Color32,
    /// Ink drawn on top of the amber accent.
    pub accent_ink: Color32,
    /// Ink drawn on top of the primary accent and the danger colour.
    pub on_accent: Color32,
    /// Light base visuals (affects shadows and anything not overridden).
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

const WHITE: Color32 = Color32::WHITE;

/// All selectable themes. The first entry is the default (Aurora).
pub static THEMES: &[ThemeDef] = &[
    // Aurora: neutral cool dark with a vivid blue accent (default).
    ThemeDef {
        id: "aurora",
        name_key: "theme_aurora",
        tag_key: "theme_aurora_tag",
        palette: Palette {
            bg_dark: rgb(13, 13, 17),
            bg_panel: rgb(22, 22, 28),
            bg_card: rgb(30, 30, 38),
            bg_widget: rgb(40, 40, 50),
            bg_widget_hover: rgb(52, 52, 65),
            border_subtle: rgb(44, 44, 56),
            accent_blue: rgb(64, 132, 255),
            accent_amber: rgb(255, 168, 38),
            accent_green: rgb(52, 199, 112),
            danger: rgb(240, 82, 82),
            text_primary: rgb(236, 236, 242),
            text_muted: rgb(146, 146, 164),
            extreme_bg: rgb(16, 16, 21),
            accent_ink: rgb(28, 18, 0),
            on_accent: WHITE,
            is_light: false,
        },
    },
    // Graphite: neutral grey surfaces, calm blue accent.
    ThemeDef {
        id: "dark",
        name_key: "theme_dark",
        tag_key: "theme_dark_tag",
        palette: Palette {
            bg_dark: rgb(17, 17, 17),
            bg_panel: rgb(25, 25, 25),
            bg_card: rgb(33, 33, 33),
            bg_widget: rgb(45, 45, 45),
            bg_widget_hover: rgb(58, 58, 58),
            border_subtle: rgb(50, 50, 50),
            accent_blue: rgb(86, 140, 230),
            accent_amber: rgb(230, 162, 60),
            accent_green: rgb(84, 184, 120),
            danger: rgb(226, 88, 88),
            text_primary: rgb(232, 232, 232),
            text_muted: rgb(150, 150, 150),
            extreme_bg: rgb(19, 19, 19),
            accent_ink: rgb(24, 16, 4),
            on_accent: WHITE,
            is_light: false,
        },
    },
    // Light: for light desktops and daytime use.
    ThemeDef {
        id: "light",
        name_key: "theme_light",
        tag_key: "theme_light_tag",
        palette: Palette {
            bg_dark: rgb(236, 238, 243),
            bg_panel: rgb(248, 249, 251),
            bg_card: rgb(255, 255, 255),
            bg_widget: rgb(234, 236, 241),
            bg_widget_hover: rgb(222, 226, 234),
            border_subtle: rgb(218, 222, 230),
            accent_blue: rgb(30, 110, 230),
            accent_amber: rgb(200, 116, 18),
            accent_green: rgb(30, 146, 80),
            danger: rgb(210, 50, 56),
            text_primary: rgb(26, 30, 38),
            text_muted: rgb(100, 108, 124),
            extreme_bg: rgb(255, 255, 255),
            accent_ink: WHITE,
            on_accent: WHITE,
            is_light: true,
        },
    },
    // Midnight: deep blue, high-contrast dark.
    ThemeDef {
        id: "midnight",
        name_key: "theme_midnight",
        tag_key: "theme_midnight_tag",
        palette: Palette {
            bg_dark: rgb(9, 12, 24),
            bg_panel: rgb(14, 19, 36),
            bg_card: rgb(20, 27, 50),
            bg_widget: rgb(28, 38, 68),
            bg_widget_hover: rgb(40, 54, 92),
            border_subtle: rgb(32, 43, 76),
            accent_blue: rgb(80, 160, 255),
            accent_amber: rgb(240, 170, 60),
            accent_green: rgb(74, 200, 150),
            danger: rgb(240, 96, 104),
            text_primary: rgb(226, 234, 250),
            text_muted: rgb(132, 148, 182),
            extreme_bg: rgb(10, 14, 28),
            accent_ink: rgb(10, 14, 26),
            on_accent: WHITE,
            is_light: false,
        },
    },
    // Deadlock: muted green, matches the game's palette.
    ThemeDef {
        id: "deadlock",
        name_key: "theme_deadlock",
        tag_key: "theme_deadlock_tag",
        palette: Palette {
            bg_dark: rgb(15, 20, 17),
            bg_panel: rgb(21, 29, 24),
            bg_card: rgb(28, 39, 32),
            bg_widget: rgb(38, 52, 42),
            bg_widget_hover: rgb(50, 68, 55),
            border_subtle: rgb(42, 58, 46),
            accent_blue: rgb(118, 186, 108),
            accent_amber: rgb(214, 160, 74),
            accent_green: rgb(140, 210, 120),
            danger: rgb(222, 96, 84),
            text_primary: rgb(228, 234, 224),
            text_muted: rgb(150, 164, 148),
            extreme_bg: rgb(12, 17, 14),
            accent_ink: rgb(14, 20, 12),
            on_accent: rgb(10, 18, 8),
            is_light: false,
        },
    },
    // Amethyst: violet.
    ThemeDef {
        id: "amethyst",
        name_key: "theme_amethyst",
        tag_key: "theme_amethyst_tag",
        palette: Palette {
            bg_dark: rgb(20, 14, 30),
            bg_panel: rgb(28, 19, 42),
            bg_card: rgb(37, 26, 56),
            bg_widget: rgb(50, 35, 75),
            bg_widget_hover: rgb(66, 47, 98),
            border_subtle: rgb(56, 40, 84),
            accent_blue: rgb(168, 110, 247),
            accent_amber: rgb(236, 158, 80),
            accent_green: rgb(110, 205, 150),
            danger: rgb(240, 96, 120),
            text_primary: rgb(238, 230, 250),
            text_muted: rgb(166, 150, 188),
            extreme_bg: rgb(17, 11, 26),
            accent_ink: rgb(18, 12, 26),
            on_accent: WHITE,
            is_light: false,
        },
    },
    // Sandstone: warm light theme.
    ThemeDef {
        id: "sandstone",
        name_key: "theme_sandstone",
        tag_key: "theme_sandstone_tag",
        palette: Palette {
            bg_dark: rgb(236, 230, 220),
            bg_panel: rgb(246, 241, 233),
            bg_card: rgb(252, 249, 243),
            bg_widget: rgb(234, 226, 213),
            bg_widget_hover: rgb(222, 212, 196),
            border_subtle: rgb(214, 203, 186),
            accent_blue: rgb(180, 95, 60),
            accent_amber: rgb(186, 120, 35),
            accent_green: rgb(90, 140, 70),
            danger: rgb(196, 56, 48),
            text_primary: rgb(50, 40, 30),
            text_muted: rgb(120, 106, 88),
            extreme_bg: rgb(252, 249, 243),
            accent_ink: WHITE,
            on_accent: WHITE,
            is_light: true,
        },
    },
];

#[allow(dead_code)]
pub fn theme_count() -> usize {
    THEMES.len()
}

/// Resolve a persisted theme id to its index, defaulting to Aurora (index 0).
pub fn index_of(id: &str) -> usize {
    THEMES.iter().position(|t| t.id == id).unwrap_or(0)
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

/// The active palette (for widgets that preview or blend colours).
#[allow(dead_code)]
pub fn palette() -> Palette {
    active()
}

// ── Colour accessors ─────────────────────────────────────────────────────────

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

// ── Semantic colours ─────────────────────────────────────────────────────────

/// Primary accent (alias of `ACCENT_BLUE` with an intent-revealing name).
#[allow(non_snake_case, dead_code)]
pub fn ACCENT() -> Color32 {
    active().accent_blue
}
/// Destructive actions, errors, recording.
#[allow(non_snake_case, dead_code)]
pub fn DANGER() -> Color32 {
    active().danger
}
/// Warnings and attention (keyframes use [`KEYFRAME`]).
#[allow(non_snake_case, dead_code)]
pub fn WARNING() -> Color32 {
    active().accent_amber
}
/// Success / ready / enabled.
#[allow(non_snake_case, dead_code)]
pub fn SUCCESS() -> Color32 {
    active().accent_green
}
/// Informational highlights.
#[allow(non_snake_case, dead_code)]
pub fn INFO() -> Color32 {
    active().accent_blue
}
/// Ink drawn on the primary accent and on the danger colour.
#[allow(non_snake_case, dead_code)]
pub fn ON_ACCENT() -> Color32 {
    active().on_accent
}
/// Ink drawn on the amber accent.
#[allow(dead_code)]
pub fn accent_ink() -> Color32 {
    active().accent_ink
}
/// Faint text: placeholders, disabled labels, ruler ticks.
#[allow(non_snake_case, dead_code)]
pub fn TEXT_FAINT() -> Color32 {
    let p = active();
    mix(p.text_muted, p.bg_panel, 0.45)
}
/// Text input / well background.
#[allow(non_snake_case, dead_code)]
pub fn BG_INPUT() -> Color32 {
    active().extreme_bg
}
/// Hover fill for list rows, ghost buttons and icon buttons.
#[allow(non_snake_case, dead_code)]
pub fn HOVER_FILL() -> Color32 {
    let p = active();
    mix(p.bg_widget, p.bg_panel, 0.35)
}
/// Fill of a selected row / segment that is not the strong primary state.
#[allow(non_snake_case, dead_code)]
pub fn SELECTION_FILL() -> Color32 {
    let p = active();
    mix(p.accent_blue, p.bg_panel, 0.78)
}
/// Translucent scrim behind overlays painted on top of the 3D viewport.
#[allow(non_snake_case, dead_code)]
pub fn OVERLAY_BG() -> Color32 {
    let p = active();
    let c = if p.is_light { p.bg_card } else { p.bg_dark };
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 215)
}
/// Text on top of [`OVERLAY_BG`].
#[allow(non_snake_case, dead_code)]
pub fn OVERLAY_TEXT() -> Color32 {
    active().text_primary
}
/// Modal scrim that dims the whole window behind a sheet.
#[allow(non_snake_case, dead_code)]
pub fn SCRIM() -> Color32 {
    if active().is_light {
        Color32::from_black_alpha(70)
    } else {
        Color32::from_black_alpha(140)
    }
}
/// Keyframe diamonds and key markers.
#[allow(non_snake_case, dead_code)]
pub fn KEYFRAME() -> Color32 {
    active().accent_amber
}
/// Playhead line and handle.
#[allow(non_snake_case, dead_code)]
pub fn PLAYHEAD() -> Color32 {
    active().danger
}
/// Timeline / dopesheet track backgrounds (even and odd rows).
#[allow(non_snake_case, dead_code)]
pub fn TRACK_BG() -> Color32 {
    active().bg_dark
}
#[allow(non_snake_case, dead_code)]
pub fn TRACK_BG_ALT() -> Color32 {
    let p = active();
    mix(p.bg_dark, p.bg_panel, 0.5)
}
/// Grid / ruler lines inside canvases.
#[allow(non_snake_case, dead_code)]
pub fn GRID_LINE() -> Color32 {
    active().border_subtle
}

/// Fixed categorical hues (tracks, channels, nodes, axis colours). Tuned to stay
/// readable on both dark and light themes; index wraps.
const CATEGORICAL: [Color32; 8] = [
    rgb(80, 145, 255),
    rgb(240, 150, 50),
    rgb(70, 190, 120),
    rgb(225, 90, 120),
    rgb(160, 110, 245),
    rgb(40, 185, 200),
    rgb(215, 190, 60),
    rgb(200, 120, 200),
];

/// Categorical colour `i` (wraps). Use for per-channel / per-track identity.
#[allow(dead_code)]
pub fn categorical(i: usize) -> Color32 {
    CATEGORICAL[i % CATEGORICAL.len()]
}

/// Gizmo / axis colours (X red, Y green, Z blue), shared by every viewport.
#[allow(dead_code)]
pub fn axis_color(axis: usize) -> Color32 {
    match axis {
        0 => rgb(232, 72, 85),
        1 => rgb(110, 200, 70),
        _ => rgb(64, 132, 255),
    }
}

/// Linear blend `a·(1-t) + b·t` (opaque).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// `c` with alpha `a` (0..=255), unmultiplied.
#[allow(dead_code)]
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

// ── Tokens ───────────────────────────────────────────────────────────────────

/// Spacing scale (points). Use these for `add_space`, margins and gaps.
#[allow(dead_code)]
pub mod space {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Corner radii.
#[allow(dead_code)]
pub mod radius {
    /// Chips, badges, small inline controls, canvas items (clips, keys).
    pub const SM: f32 = 4.0;
    /// Buttons, inputs, menus, list rows.
    pub const MD: f32 = 7.0;
    /// Cards, panels, popovers.
    pub const LG: f32 = 10.0;
    /// Sheets and dialogs.
    pub const XL: f32 = 14.0;
    /// Fully rounded (pills, toggles).
    pub const PILL: f32 = 999.0;
}

/// Component sizes.
#[allow(dead_code)]
pub mod size {
    /// Standard control height (buttons, inputs, combo boxes).
    pub const CONTROL: f32 = 32.0;
    /// Compact control height (toolbars, dense rows, timeline headers).
    pub const CONTROL_SM: f32 = 26.0;
    /// Height of a list row.
    pub const ROW: f32 = 34.0;
    /// Icon inside a labelled button.
    pub const ICON: f32 = 16.0;
    /// Icon inside icon-only buttons.
    pub const ICON_MD: f32 = 18.0;
    /// Large icons (rail, empty states use `ICON_XL`).
    pub const ICON_LG: f32 = 22.0;
    pub const ICON_XL: f32 = 40.0;
    /// Width of the label column in property rows.
    pub const LABEL_W: f32 = 112.0;
    /// Top app bar height.
    pub const APP_BAR: f32 = 48.0;
    /// Status bar height.
    pub const STATUS_BAR: f32 = 26.0;
    /// Toolbar height (inside pages / above viewports).
    pub const TOOLBAR: f32 = 38.0;
    /// Default / min / max width of page side panels.
    pub const SIDE_PANEL: f32 = 340.0;
    pub const SIDE_PANEL_MIN: f32 = 260.0;
    pub const SIDE_PANEL_MAX: f32 = 640.0;
    /// Default width of narrow secondary panels (inspectors, lists).
    pub const SIDE_PANEL_NARROW: f32 = 280.0;
    /// Icon rail width.
    pub const RAIL: f32 = 52.0;
    /// Width of form inputs (paths, names) when not filling the row.
    pub const INPUT_W: f32 = 240.0;
    pub const INPUT_W_WIDE: f32 = 440.0;
    /// Thumbnail card width in asset grids.
    pub const THUMB: f32 = 132.0;
    /// Max readable content width for forms / settings pages.
    pub const CONTENT_MAX: f32 = 880.0;
}

/// Caption / help text.
pub const FONT_CAPTION: f32 = 12.0;
/// Body text size for every widget and label.
pub const FONT_BODY: f32 = 13.5;
/// Section headings.
pub const FONT_HEADING: f32 = 15.0;
/// Page titles.
pub const FONT_TITLE: f32 = 20.0;
/// Hero display text (Home).
pub const FONT_DISPLAY: f32 = 28.0;
/// Text painted inside dense canvases (timeline clips, rulers, badges).
pub const FONT_COMPACT: f32 = 11.5;
/// Height shared by every standard button, toggle, dropdown and text field.
pub const BTN_H: f32 = size::CONTROL;
/// Corner radius of buttons, inputs and menus.
pub const RADIUS: f32 = radius::MD;
/// Corner radius of cards and windows.
pub const RADIUS_CARD: f32 = radius::LG;

/// Name of the semibold font family registered by [`install_fonts`].
pub const SEMIBOLD: &str = "semibold";

pub fn font_body() -> FontId {
    FontId::proportional(FONT_BODY)
}
pub fn font_caption() -> FontId {
    FontId::proportional(FONT_CAPTION)
}
pub fn font_compact() -> FontId {
    FontId::proportional(FONT_COMPACT)
}
pub fn font_mono_compact() -> FontId {
    FontId::monospace(FONT_COMPACT - 0.5)
}
pub fn font_heading() -> FontId {
    FontId::new(FONT_HEADING, semibold_family())
}
#[allow(dead_code)]
pub fn font_title() -> FontId {
    FontId::new(FONT_TITLE, semibold_family())
}
#[allow(dead_code)]
pub fn font_display() -> FontId {
    FontId::new(FONT_DISPLAY, semibold_family())
}
/// Semibold at body size (button labels, list titles, emphasised values).
#[allow(dead_code)]
pub fn font_strong() -> FontId {
    FontId::new(FONT_BODY, semibold_family())
}
#[allow(dead_code)]
pub fn font_strong_compact() -> FontId {
    FontId::new(FONT_COMPACT, semibold_family())
}
pub fn semibold_family() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

// Text helpers so call sites never pick sizes or colours by hand.

/// Page title text.
#[allow(dead_code)]
pub fn title(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(font_title()).color(TEXT_PRIMARY())
}
/// Section heading text.
#[allow(dead_code)]
pub fn heading(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(font_heading()).color(TEXT_PRIMARY())
}
/// Emphasised body text (semibold).
#[allow(dead_code)]
pub fn strong(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(font_strong()).color(TEXT_PRIMARY())
}
/// Secondary body text.
#[allow(dead_code)]
pub fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(font_body()).color(TEXT_MUTED())
}
/// Help / caption text (smaller, muted).
#[allow(dead_code)]
pub fn caption(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(font_caption()).color(TEXT_MUTED())
}
/// Small uppercase-style overline used above groups of controls.
#[allow(dead_code)]
pub fn overline(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into().to_uppercase())
        .font(FontId::new(FONT_CAPTION - 0.5, semibold_family()))
        .color(TEXT_MUTED())
}
/// Monospace value text (paths, timecodes).
#[allow(dead_code)]
pub fn mono(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).monospace().color(TEXT_PRIMARY())
}
/// Error text.
#[allow(dead_code)]
pub fn error_text(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(font_body()).color(DANGER())
}

// ── Fonts ────────────────────────────────────────────────────────────────────

/// Register Inter (SIL OFL 1.1, `studio/fonts/`) as the proportional font and
/// a semibold family. egui's bundled fonts stay as fallbacks for symbols.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        egui::FontData::from_static(include_bytes!("../fonts/Inter-Regular.ttf")),
    );
    fonts.font_data.insert(
        "inter_semibold".into(),
        egui::FontData::from_static(include_bytes!("../fonts/Inter-SemiBold.ttf")),
    );
    let fallbacks: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut prop = vec!["inter".to_string()];
    prop.extend(fallbacks.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, prop);
    let mut semi = vec!["inter_semibold".to_string()];
    semi.extend(fallbacks);
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), semi);
    ctx.set_fonts(fonts);
}

// ── egui style ───────────────────────────────────────────────────────────────

/// Apply the theme at `index` to egui and the global palette.
pub fn apply_theme(ctx: &egui::Context, index: usize) {
    let p = set_active(index);

    let mut style = (*ctx.style()).clone();
    use egui::TextStyle;
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(FONT_CAPTION)),
        (TextStyle::Body, FontId::proportional(FONT_BODY)),
        (TextStyle::Button, FontId::proportional(FONT_BODY)),
        (TextStyle::Monospace, FontId::monospace(FONT_BODY - 1.0)),
        (TextStyle::Heading, FontId::new(FONT_TITLE, semibold_family())),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(space::SM, space::SM);
    style.spacing.button_padding = Vec2::new(space::MD, space::XS);
    style.spacing.interact_size = Vec2::new(40.0, BTN_H);
    style.spacing.combo_height = 320.0;
    style.spacing.window_margin = egui::Margin::same(space::LG);
    style.spacing.menu_margin = egui::Margin::same(space::XS + 2.0);
    style.spacing.indent = space::LG;
    style.spacing.icon_width = 16.0;
    style.spacing.icon_width_inner = 9.0;
    style.spacing.icon_spacing = space::SM - 2.0;
    style.spacing.slider_width = 150.0;
    style.spacing.slider_rail_height = 4.0;
    style.spacing.text_edit_width = size::INPUT_W;
    style.spacing.scroll = egui::style::ScrollStyle::thin();
    style.interaction.tooltip_delay = 0.35;

    let mut v = if p.is_light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.window_fill = p.bg_card;
    v.panel_fill = p.bg_panel;
    v.faint_bg_color = p.bg_card;
    v.extreme_bg_color = p.extreme_bg;
    v.code_bg_color = p.extreme_bg;
    v.override_text_color = Some(p.text_primary);
    v.warn_fg_color = p.accent_amber;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = with_alpha(p.accent_blue, 90);
    v.selection.stroke = Stroke::new(1.0_f32, p.accent_blue);
    v.hyperlink_color = p.accent_blue;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.striped = false;
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;
    v.window_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.window_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 8.0),
        blur: 28.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if p.is_light { 40 } else { 110 }),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 6.0),
        blur: 18.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if p.is_light { 36 } else { 96 }),
    };

    let round = Rounding::same(radius::MD);
    v.window_rounding = Rounding::same(radius::XL);
    v.menu_rounding = Rounding::same(radius::LG);

    // Resting widgets are flat: a fill, no outline. Inputs get an outline from
    // `extreme_bg` contrast. Hover lifts the fill; active uses the accent.
    let none = Stroke::NONE;
    v.widgets.noninteractive.bg_fill = p.bg_card;
    v.widgets.noninteractive.weak_bg_fill = p.bg_card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_muted);
    v.widgets.noninteractive.rounding = round;

    v.widgets.inactive.bg_fill = p.bg_widget;
    v.widgets.inactive.weak_bg_fill = p.bg_widget;
    v.widgets.inactive.bg_stroke = none;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.inactive.rounding = round;

    v.widgets.hovered.bg_fill = p.bg_widget_hover;
    v.widgets.hovered.weak_bg_fill = p.bg_widget_hover;
    v.widgets.hovered.bg_stroke = none;
    v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, p.text_primary);
    v.widgets.hovered.rounding = round;
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = p.accent_blue;
    v.widgets.active.weak_bg_fill = mix(p.bg_widget_hover, p.accent_blue, 0.25);
    v.widgets.active.bg_stroke = none;
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, p.on_accent);
    v.widgets.active.rounding = round;
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = p.bg_widget_hover;
    v.widgets.open.weak_bg_fill = p.bg_widget_hover;
    v.widgets.open.bg_stroke = none;
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.open.rounding = round;

    style.visuals = v;
    ctx.set_style(style);
}

/// Back-compat wrapper: apply the default theme.
#[allow(dead_code)]
pub fn apply_studio_theme(ctx: &egui::Context) {
    apply_theme(ctx, 0);
}

/// Raised surface for grouping content inside a panel.
pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD())
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE()))
        .rounding(Rounding::same(RADIUS_CARD))
        .inner_margin(egui::Margin::same(space::MD))
}

/// Frame of a page-level side panel / toolbar surface (no rounding, flush).
#[allow(dead_code)]
pub fn panel_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_PANEL())
        .inner_margin(egui::Margin::same(space::MD))
}

/// Primary call-to-action button (text only). Prefer `ui_kit::button`.
pub fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).font(font_strong()).color(ON_ACCENT()))
        .fill(ACCENT_BLUE())
        .rounding(Rounding::same(RADIUS))
        .min_size(Vec2::new(0.0, BTN_H))
}

/// Amber call-to-action button (text only). Prefer `ui_kit::button`.
pub fn accent_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).font(font_strong()).color(accent_ink()))
        .fill(ACCENT_AMBER())
        .rounding(Rounding::same(RADIUS))
        .min_size(Vec2::new(0.0, BTN_H))
}
