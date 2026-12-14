//! Page structure: sections, cards, toolbars, page headers and side panels.

use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Rect, Sense, Stroke, Ui, Vec2};

/// Thin horizontal hairline that spans the available width.
pub fn divider(ui: &mut Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
}

/// Non-collapsible section title (inspector style), optional icon.
pub fn section_header(ui: &mut Ui, icon: Option<Icon>, title: &str) {
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        if let Some(ic) = icon {
            ui.add(icons::image(ui.ctx(), ic, size::ICON, theme::TEXT_MUTED()));
        }
        ui.label(theme::heading(title));
    });
    ui.add_space(space::XXS);
}

/// Collapsible inspector section: chevron + title row, body below, hairline on
/// top. Open state persists per `id_salt`. Help text goes behind a `?` icon in
/// the header (`.help(..)`) instead of a paragraph in the body.
pub struct Section<'a> {
    id_salt: egui::Id,
    title: &'a str,
    icon: Option<Icon>,
    default_open: bool,
    subtitle: Option<String>,
    help: Option<String>,
}

impl<'a> Section<'a> {
    pub fn new(id_salt: impl std::hash::Hash, title: &'a str) -> Self {
        Self {
            id_salt: egui::Id::new(("ui_kit_section", id_salt)),
            title,
            icon: None,
            default_open: true,
            subtitle: None,
            help: None,
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    /// Short muted text on the right of the header (count, state).
    pub fn subtitle(mut self, s: impl Into<String>) -> Self {
        self.subtitle = Some(s.into());
        self
    }
    /// How-to text shown when hovering the `?` icon after the title.
    pub fn help(mut self, s: impl Into<String>) -> Self {
        self.help = Some(s.into());
        self
    }

    /// Shows the section. `actions` draws right-aligned header buttons.
    pub fn show_with_actions<R>(
        self,
        ui: &mut Ui,
        actions: impl FnOnce(&mut Ui),
        body: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let id = ui.make_persistent_id(self.id_salt);
        let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, self.default_open));

        let w = ui.available_width();
        let (row, resp) = ui.allocate_exact_size(Vec2::new(w, size::CONTROL), Sense::click());
        if resp.clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_persisted(id, open));
        }
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(row, radius::MD, theme::HOVER_FILL());
        }
        let mut x = row.left() + space::XS;
        let chev = if open { Icon::ExpandMore } else { Icon::ChevronRight };
        let cr = Rect::from_center_size(egui::pos2(x + size::ICON * 0.5, row.center().y), Vec2::splat(size::ICON));
        icons::image(ui.ctx(), chev, size::ICON, theme::TEXT_MUTED()).paint_at(ui, cr);
        x += size::ICON + space::XS;
        if let Some(ic) = self.icon {
            let ir = Rect::from_center_size(egui::pos2(x + size::ICON * 0.5, row.center().y), Vec2::splat(size::ICON));
            icons::image(ui.ctx(), ic, size::ICON, theme::ACCENT_BLUE()).paint_at(ui, ir);
            x += size::ICON + space::SM;
        }
        let g = ui.painter().layout_no_wrap(self.title.to_string(), theme::font_strong(), theme::TEXT_PRIMARY());
        let mut text_right = x + g.size().x;
        ui.painter().galley(egui::pos2(x, row.center().y - g.size().y * 0.5), g, theme::TEXT_PRIMARY());
        if let Some(sub) = &self.subtitle {
            let sg = ui.painter().layout_no_wrap(sub.clone(), theme::font_caption(), theme::TEXT_MUTED());
            let sx = text_right + space::SM;
            text_right = sx + sg.size().x;
            ui.painter().galley(egui::pos2(sx, row.center().y - sg.size().y * 0.5), sg, theme::TEXT_MUTED());
        }
        if let Some(help) = &self.help {
            help_icon(ui, id.with("help"), egui::pos2(text_right + space::SM, row.center().y), help);
        }
        // Header actions, right-aligned, drawn on top of the row.
        let actions_rect = Rect::from_min_max(egui::pos2(row.center().x, row.top()), row.max);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(actions_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.x = space::XXS;
        actions(&mut child);

        let r = if open {
            ui.add_space(space::XXS);
            let r = ui.scope(|ui| body(ui)).inner;
            ui.add_space(space::SM);
            Some(r)
        } else {
            None
        };
        divider(ui);
        r
    }

    pub fn show<R>(self, ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        self.show_with_actions(ui, |_| {}, body)
    }
}

/// Small `?` icon whose tooltip carries `text`. `left_center` is the middle of
/// its left edge. Clicking it does nothing (so it never toggles a parent row).
pub fn help_icon(ui: &mut Ui, id: egui::Id, left_center: egui::Pos2, text: &str) -> egui::Response {
    let r = Rect::from_min_size(
        egui::pos2(left_center.x, left_center.y - size::ICON * 0.5),
        Vec2::splat(size::ICON),
    );
    let resp = ui.interact(r.expand(space::XXS), id, Sense::click());
    let tint = if resp.hovered() { theme::TEXT_PRIMARY() } else { theme::TEXT_FAINT() };
    icons::image(ui.ctx(), Icon::Help, size::ICON, tint).paint_at(ui, r);
    resp.on_hover_ui(|ui| {
        ui.set_max_width(size::SIDE_PANEL_NARROW);
        ui.label(text);
    })
}

/// Inline `?` icon (takes its own space in the current layout).
pub fn help_inline(ui: &mut Ui, text: &str) -> egui::Response {
    let (id, r) = ui.allocate_space(Vec2::splat(size::ICON));
    help_icon(ui, id, r.left_center(), text)
}

/// Raised card around `add`.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    theme::card_frame().show(ui, add).inner
}

/// Subtle inset well (grouped controls inside a section, without a border).
pub fn well<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(theme::BG_CARD())
        .rounding(radius::LG)
        .inner_margin(egui::Margin::same(space::SM))
        .show(ui, add)
        .inner
}

/// Horizontal toolbar strip with vertically centred items.
pub fn toolbar<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(theme::BG_PANEL())
        .inner_margin(egui::Margin::symmetric(space::SM, space::XS))
        .show(ui, |ui| {
            // A fixed-height row: `horizontal_centered` would take all the
            // height left and push whatever follows (the viewport) down.
            let h = size::TOOLBAR - space::XS * 2.0;
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_height(h);
                ui.spacing_mut().item_spacing.x = space::XS;
                add(ui)
            })
            .inner
        })
        .inner
}

/// Vertical separator between toolbar groups.
pub fn toolbar_divider(ui: &mut Ui) {
    ui.add_space(space::XS);
    let h = size::CONTROL_SM - space::XS * 2.0;
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, h), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
    ui.add_space(space::XS);
}

/// Page header: icon + title (+ optional subtitle) on the left, `actions`
/// right-aligned on the same row.
pub fn page_header(ui: &mut Ui, icon: Icon, title: &str, subtitle: Option<&str>, actions: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.add(icons::image(ui.ctx(), icon, size::ICON_LG, theme::ACCENT_BLUE()));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(theme::title(title));
            if let Some(s) = subtitle {
                ui.label(theme::caption(s));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            actions(ui);
        });
    });
    ui.add_space(space::SM);
}

/// Styled, resizable page side panel (inspector / browser).
pub fn side_panel(id: impl Into<egui::Id>, side: egui::panel::Side) -> egui::SidePanel {
    egui::SidePanel::new(side, id)
        .resizable(true)
        .default_width(size::SIDE_PANEL)
        .width_range(size::SIDE_PANEL_MIN..=size::SIDE_PANEL_MAX)
        .frame(
            egui::Frame::none()
                .fill(theme::BG_PANEL())
                .inner_margin(egui::Margin::same(space::MD))
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE())),
        )
}

/// Frame for page-level central areas.
pub fn central_frame(margin: f32) -> egui::Frame {
    egui::Frame::none().fill(theme::BG_DARK()).inner_margin(egui::Margin::same(margin))
}

/// Centres content horizontally with a maximum width (forms, settings).
pub fn centered_column<R>(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let avail = ui.available_width();
    let w = avail.min(max_width);
    let pad = ((avail - w) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(w);
            add(ui)
        })
        .inner
    })
    .inner
}

/// Runs `add` in the space left after a side panel, but no lower than
/// `bottom` (the page's bottom edge read before the side panel was shown).
///
/// A side panel whose content is taller than the page stretches the parent
/// `Ui`, so a central panel added after it would reach below the page and
/// draw over the status bar.
pub fn central_in<R>(ui: &mut Ui, bottom: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = ui.available_rect_before_wrap();
    let r = egui::Rect::from_min_max(r.min, egui::pos2(r.max.x, bottom.min(r.max.y).max(r.min.y)));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r), add).inner
}
