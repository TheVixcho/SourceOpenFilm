//! Buttons. One painter for every variant so radius, padding, hover and press
//! feedback are identical across the app.

use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Color32, Response, Sense, Ui, Vec2, Widget};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    /// Filled accent: the main action of a view (one per view).
    Primary,
    /// Filled neutral: regular actions.
    Secondary,
    /// No fill until hovered: toolbar and inline actions.
    Ghost,
    /// Filled danger: destructive confirmations.
    Danger,
    /// Filled amber: secondary highlighted action (record, bake, keyframe).
    Accent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BtnSize {
    /// `size::CONTROL` high.
    Md,
    /// `size::CONTROL_SM` high (toolbars, dense rows).
    Sm,
}

/// Button builder: `ui.add(Btn::primary("Export").icon(Icon::IosShare))`.
pub struct Btn {
    label: Option<String>,
    icon: Option<Icon>,
    trailing_icon: Option<Icon>,
    variant: Variant,
    size: BtnSize,
    selected: bool,
    min_width: f32,
    fill_width: bool,
    tooltip: Option<String>,
    shortcut: Option<String>,
}

impl Btn {
    pub fn new(variant: Variant, label: impl Into<String>) -> Self {
        let label: String = label.into();
        Self {
            label: if label.is_empty() { None } else { Some(label) },
            icon: None,
            trailing_icon: None,
            variant,
            size: BtnSize::Md,
            selected: false,
            min_width: 0.0,
            fill_width: false,
            tooltip: None,
            shortcut: None,
        }
    }
    pub fn primary(label: impl Into<String>) -> Self {
        Self::new(Variant::Primary, label)
    }
    pub fn secondary(label: impl Into<String>) -> Self {
        Self::new(Variant::Secondary, label)
    }
    pub fn ghost(label: impl Into<String>) -> Self {
        Self::new(Variant::Ghost, label)
    }
    pub fn danger(label: impl Into<String>) -> Self {
        Self::new(Variant::Danger, label)
    }
    pub fn accent(label: impl Into<String>) -> Self {
        Self::new(Variant::Accent, label)
    }
    /// Icon-only button (always give it a tooltip).
    pub fn icon_only(variant: Variant, icon: Icon) -> Self {
        Self::new(variant, "").icon(icon)
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn trailing_icon(mut self, icon: Icon) -> Self {
        self.trailing_icon = Some(icon);
        self
    }
    pub fn small(mut self) -> Self {
        self.size = BtnSize::Sm;
        self
    }
    pub fn size(mut self, size: BtnSize) -> Self {
        self.size = size;
        self
    }
    /// Toggle state: a selected ghost/secondary button shows the selection fill.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
    /// Stretch to the available width.
    pub fn fill_width(mut self) -> Self {
        self.fill_width = true;
        self
    }
    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Shortcut shown in the tooltip (e.g. "Ctrl+S").
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    fn height(&self) -> f32 {
        match self.size {
            BtnSize::Md => size::CONTROL,
            BtnSize::Sm => size::CONTROL_SM,
        }
    }
}

/// Fill and ink for a variant in a given interaction state.
pub(crate) fn variant_colors(variant: Variant, selected: bool, hovered: bool, pressed: bool) -> (Color32, Color32) {
    let lift = |c: Color32, amount: f32| {
        let p = theme::palette();
        let towards = if p.is_light { Color32::BLACK } else { Color32::WHITE };
        theme::mix(c, towards, amount)
    };
    let state = |c: Color32| {
        if pressed {
            lift(c, 0.16)
        } else if hovered {
            lift(c, 0.08)
        } else {
            c
        }
    };
    match variant {
        Variant::Primary => (state(theme::ACCENT_BLUE()), theme::ON_ACCENT()),
        Variant::Danger => (state(theme::DANGER()), theme::ON_ACCENT()),
        Variant::Accent => (state(theme::ACCENT_AMBER()), theme::accent_ink()),
        Variant::Secondary => {
            if selected {
                (state(theme::ACCENT_BLUE()), theme::ON_ACCENT())
            } else {
                (state(theme::BG_WIDGET()), theme::TEXT_PRIMARY())
            }
        }
        Variant::Ghost => {
            if selected {
                (state(theme::SELECTION_FILL()), theme::TEXT_PRIMARY())
            } else if pressed {
                (theme::BG_WIDGET_HOVER(), theme::TEXT_PRIMARY())
            } else if hovered {
                (theme::HOVER_FILL(), theme::TEXT_PRIMARY())
            } else {
                (Color32::TRANSPARENT, theme::TEXT_PRIMARY())
            }
        }
    }
}

impl Widget for Btn {
    fn ui(self, ui: &mut Ui) -> Response {
        let h = self.height();
        let icon_sz = if self.label.is_some() { size::ICON } else { size::ICON_MD };
        let pad_x = if self.label.is_some() { space::MD } else { (h - icon_sz) * 0.5 };
        let font = if matches!(self.variant, Variant::Primary | Variant::Danger | Variant::Accent) {
            theme::font_strong()
        } else {
            theme::font_body()
        };
        let galley = self
            .label
            .as_ref()
            .map(|l| ui.painter().layout_no_wrap(l.clone(), font.clone(), Color32::PLACEHOLDER));
        let mut w = pad_x * 2.0;
        if self.icon.is_some() {
            w += icon_sz;
        }
        if let Some(g) = &galley {
            if self.icon.is_some() {
                w += space::SM - 2.0;
            }
            w += g.size().x;
        }
        if self.trailing_icon.is_some() {
            w += size::ICON + space::XS;
        }
        if self.label.is_none() && self.icon.is_some() {
            w = h;
        }
        w = w.max(self.min_width);
        if self.fill_width {
            w = w.max(ui.available_width());
        }
        let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
        if ui.is_rect_visible(rect) {
            let (fill, ink) = variant_colors(
                self.variant,
                self.selected,
                resp.hovered(),
                resp.is_pointer_button_down_on(),
            );
            ui.painter().rect_filled(rect, radius::MD, fill);
            if resp.has_focus() {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    radius::MD + 2.0,
                    egui::Stroke::new(1.5_f32, theme::with_alpha(theme::ACCENT_BLUE(), 160)),
                );
            }
            // Content is centred as a group.
            let content_w = w.min(
                (if self.icon.is_some() { icon_sz } else { 0.0 })
                    + galley.as_ref().map(|g| g.size().x).unwrap_or(0.0)
                    + if self.icon.is_some() && galley.is_some() { space::SM - 2.0 } else { 0.0 }
                    + if self.trailing_icon.is_some() { size::ICON + space::XS } else { 0.0 },
            );
            let mut x = rect.center().x - content_w * 0.5;
            let cy = rect.center().y;
            if let Some(ic) = self.icon {
                let r = egui::Rect::from_center_size(egui::pos2(x + icon_sz * 0.5, cy), Vec2::splat(icon_sz));
                icons::image(ui.ctx(), ic, icon_sz, ink).paint_at(ui, r);
                x += icon_sz + if galley.is_some() { space::SM - 2.0 } else { 0.0 };
            }
            if let Some(g) = galley {
                let gw = g.size().x;
                ui.painter().galley(egui::pos2(x, cy - g.size().y * 0.5), g, ink);
                x += gw;
            }
            if let Some(ic) = self.trailing_icon {
                let r = egui::Rect::from_center_size(
                    egui::pos2(x + space::XS + size::ICON * 0.5, cy),
                    Vec2::splat(size::ICON),
                );
                icons::image(ui.ctx(), ic, size::ICON, ink).paint_at(ui, r);
            }
        }
        let tip = match (&self.tooltip, &self.shortcut) {
            (Some(t), Some(k)) => Some(format!("{t}  ·  {k}")),
            (Some(t), None) => Some(t.clone()),
            (None, Some(k)) if self.label.is_some() => Some(k.clone()),
            _ => None,
        };
        if let Some(t) = tip {
            resp = resp.on_hover_text(t);
        }
        resp
    }
}

/// Square ghost icon button with tooltip (toolbar actions, row actions).
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    ui.add(Btn::icon_only(Variant::Ghost, icon).tooltip(tooltip))
}

/// Compact square ghost icon button (dense rows, track headers).
pub fn icon_button_sm(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    ui.add(Btn::icon_only(Variant::Ghost, icon).small().tooltip(tooltip))
}

/// Icon button that shows an "on" state (selection fill + accent icon).
pub fn icon_toggle(ui: &mut Ui, icon: Icon, on: bool, tooltip: &str) -> Response {
    ui.add(Btn::icon_only(Variant::Ghost, icon).selected(on).tooltip(tooltip))
}

/// Compact variant of [`icon_toggle`].
pub fn icon_toggle_sm(ui: &mut Ui, icon: Icon, on: bool, tooltip: &str) -> Response {
    ui.add(Btn::icon_only(Variant::Ghost, icon).small().selected(on).tooltip(tooltip))
}

/// Icon button that toggles a bool in place.
pub fn icon_toggle_value(ui: &mut Ui, value: &mut bool, icon: Icon, tooltip: &str) -> Response {
    let r = icon_toggle(ui, icon, *value, tooltip);
    if r.clicked() {
        *value = !*value;
    }
    r
}
