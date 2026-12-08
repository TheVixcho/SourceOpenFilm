//! Shared chrome for every 3D viewport in this module: the outer frame, the
//! single toolbar row (title + icon groups), popovers, camera presets and
//! overlay pills clamped to the canvas. Built only from theme tokens + ui_kit.

use crate::*;
use eframe::egui::{Align2, Pos2, Rect, Response, Ui, Vec2};
use theme::{radius, size, space};
use ui_kit::Tone;

/// Outer frame of a viewport: flat panel surface with a hairline border; the
/// toolbar sits flush on top and the canvas fills the rest.
pub(super) fn viewport_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(theme::BG_PANEL())
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
        .rounding(radius::MD)
        .inner_margin(egui::Margin::same(1.0))
}

/// Toolbar title: optional identity swatch, strong name, muted detail (file
/// name). Truncates to `max_w` and shows the full text as a tooltip.
pub(super) fn toolbar_title(ui: &mut Ui, swatch: Option<egui::Color32>, name: &str, detail: Option<&str>, max_w: f32) {
    ui.add_space(space::XS);
    if let Some(c) = swatch {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(space::SM), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), space::XS, c);
    }
    let mut job = egui::text::LayoutJob::default();
    job.append(name, 0.0, egui::TextFormat::simple(theme::font_strong(), theme::TEXT_PRIMARY()));
    if let Some(d) = detail.filter(|d| !d.is_empty()) {
        job.append(d, space::SM, egui::TextFormat::simple(theme::font_caption(), theme::TEXT_MUTED()));
    }
    let full = match detail {
        Some(d) if !d.is_empty() => format!("{name}  {d}"),
        _ => name.to_string(),
    };
    ui.allocate_ui_with_layout(
        Vec2::new(max_w, size::CONTROL_SM),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(max_w);
            let r = ui.add(egui::Label::new(job).truncate());
            if r.rect.width() + 0.5 >= max_w {
                r.on_hover_text(full);
            }
        },
    );
    ui.add_space(space::XS);
}

/// Width the title may use: a share of the row so the icon groups always fit.
pub(super) fn title_width(ui: &Ui) -> f32 {
    (ui.available_width() * 0.3).clamp(size::CONTROL * 3.0, size::INPUT_W)
}

/// A popover anchored under `anchor` that stays open until the user clicks
/// outside it (or presses Escape). Unlike `egui::popup`, nested pickers (colour
/// buttons, combo boxes) inside it work. `open` is the persisted state.
pub(super) fn popover<R>(
    ui: &Ui,
    anchor: &Response,
    open: &mut bool,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    if anchor.clicked() {
        *open = !*open;
    }
    if !*open {
        return None;
    }
    let ctx = ui.ctx().clone();
    let right_half = anchor.rect.center().x > ctx.screen_rect().center().x;
    let (pos, pivot) = if right_half {
        (anchor.rect.right_bottom() + Vec2::new(0.0, space::XS), Align2::RIGHT_TOP)
    } else {
        (anchor.rect.left_bottom() + Vec2::new(0.0, space::XS), Align2::LEFT_TOP)
    };
    let area = egui::Area::new(anchor.id.with("popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .pivot(pivot)
        .constrain(true)
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::same(space::MD))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = space::XS;
                    add(ui)
                })
                .inner
        });
    let pressed_outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p) && !anchor.rect.contains(p))
    });
    // A nested picker (colour / combo) is its own popup: clicks inside it are not "outside".
    let nested_open = ctx.memory(|m| m.any_popup_open());
    if (pressed_outside && !nested_open) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
    Some(area.inner)
}

/// Popover open state kept in egui memory (for menus without an app field).
pub(super) fn popover_mem<R>(
    ui: &Ui,
    anchor: &Response,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let key = anchor.id.with("popover_open");
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let out = popover(ui, anchor, &mut open, width, add);
    ui.data_mut(|d| d.insert_temp(key, open));
    out
}

/// Closes the memory-backed popover anchored on `anchor_id` (after a menu action).
pub(super) fn close_popover_of(ui: &Ui, anchor_id: egui::Id) {
    ui.data_mut(|d| d.insert_temp(anchor_id.with("popover_open"), false));
}

/// Camera preset in a view popover: full-width ghost row.
pub(super) fn menu_item(ui: &mut Ui, icon: Option<Icon>, label: &str) -> bool {
    let mut b = ui_kit::Btn::ghost(label).fill_width().size(ui_kit::BtnSize::Sm);
    if let Some(i) = icon {
        b = b.icon(i);
    }
    ui.add(b).clicked()
}

/// "View" popover: reset (optional) + front / side / back presets. Returns the
/// chosen preset: `Some(None)` = reset, `Some(Some(yaw))` = preset yaw.
pub(super) fn view_menu(ui: &mut Ui, i18n: &I18n, with_reset: bool) -> Option<Option<f32>> {
    let anchor = ui_kit::icon_button_sm(ui, Icon::Videocam, &i18n.t("vp_view_menu"));
    let pick = popover_mem(ui, &anchor, size::SIDE_PANEL_NARROW - size::CONTROL * 2.0, |ui| {
        let mut pick = None;
        ui.label(theme::overline(i18n.t("vp_view_menu")));
        if with_reset && menu_item(ui, Some(Icon::Refresh), &i18n.t("vp_reset")) {
            pick = Some(None);
        }
        for (key, yaw) in [
            ("vp_front", 0.0_f32),
            ("vp_side", std::f32::consts::FRAC_PI_2),
            ("vp_back", std::f32::consts::PI),
        ] {
            if menu_item(ui, None, &i18n.t(key)) {
                pick = Some(Some(yaw));
            }
        }
        pick
    })
    .flatten();
    if pick.is_some() {
        close_popover_of(ui, anchor.id);
    }
    pick
}

/// "Show" popover with on/off switches. `rows` = (label key, value).
pub(super) fn show_menu(ui: &mut Ui, i18n: &I18n, rows: &mut [(&str, &mut bool)]) {
    let anchor = ui_kit::icon_button_sm(ui, Icon::Visibility, &i18n.t("vp_show_menu"));
    popover_mem(ui, &anchor, size::SIDE_PANEL_NARROW - size::CONTROL * 2.0, |ui| {
        ui.label(theme::overline(i18n.t("vp_show_menu")));
        for (key, v) in rows.iter_mut() {
            ui_kit::prop_toggle(ui, &i18n.t(key), v);
        }
    });
}

/// Help icon whose tooltip carries the viewport's mouse / keyboard hints.
pub(super) fn help_button(ui: &mut Ui, i18n: &I18n, hint_key: &str) {
    let tip = i18n.t(hint_key).replace("  |  ", "\n");
    ui_kit::icon_button_sm(ui, Icon::Help, &tip);
}

/// Width of an overlay pill (same metrics as `ui_kit::overlay_pill`).
fn pill_width(ui: &Ui, icon: Option<Icon>, text: &str) -> f32 {
    let text_w = ui.fonts(|f| f.layout_no_wrap(text.to_string(), theme::font_body(), theme::OVERLAY_TEXT()).size().x);
    let icon_w = if icon.is_some() { size::ICON + space::XS + 2.0 } else { 0.0 };
    text_w + icon_w + space::MD * 2.0
}

/// `ui_kit::overlay_pill` kept inside `bounds` (canvas rect): the pill is
/// shifted back in when the anchor would push it past an edge.
pub(super) fn pill_in(
    ui: &Ui,
    bounds: Rect,
    anchor: Pos2,
    align: Align2,
    icon: Option<Icon>,
    text: &str,
    tone: Tone,
) -> Rect {
    let r = align.anchor_size(anchor, Vec2::new(pill_width(ui, icon, text), size::CONTROL_SM));
    let inner = bounds.shrink(space::XS);
    let shift = |lo: f32, hi: f32, min: f32, max: f32| {
        if lo < min {
            min - lo
        } else if hi > max {
            (max - hi).max(min - lo)
        } else {
            0.0
        }
    };
    let d = Vec2::new(
        shift(r.left(), r.right(), inner.left(), inner.right()),
        shift(r.top(), r.bottom(), inner.top(), inner.bottom()),
    );
    ui_kit::overlay_pill(ui, anchor + d, align, icon, text, tone)
}

/// Pill with an identity-coloured outline (channel tags, pin labels).
pub(super) fn tag_pill(ui: &Ui, bounds: Rect, anchor: Pos2, align: Align2, text: &str, outline: egui::Color32) -> Rect {
    let r = pill_in(ui, bounds, anchor, align, None, text, Tone::Neutral);
    ui.painter()
        .rect_stroke(r, radius::PILL, egui::Stroke::new(1.0_f32, outline));
    r
}

/// Canvas loading / status pills stacked from the top-right corner of `rect`.
pub(super) fn status_stack(ui: &Ui, rect: Rect, items: &[(Option<Icon>, String, Tone)]) {
    if items.is_empty() {
        return;
    }
    ui_kit::overlay_stack(ui, rect.right_top() + Vec2::new(-space::SM, space::SM), Align2::RIGHT_TOP, items);
}

/// File name of a path (for pills and titles).
pub(super) fn file_name(p: &std::path::Path) -> String {
    p.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string()
}

/// Linear-ish 0..1 RGB from app data (light colour, brush colour) as a Color32.
pub(super) fn data_color(c: [f32; 3]) -> egui::Color32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::Rgba::from_srgba_unmultiplied(b(c[0]), b(c[1]), b(c[2]), 255).into()
}

/// Light ink for handles drawn over a 3D render.
pub(super) fn ink_light() -> egui::Color32 {
    crate::render_mode_ui::shade_light()
}

/// Dark outline for handles drawn over a 3D render.
pub(super) fn ink_dark(alpha: u8) -> egui::Color32 {
    theme::with_alpha(crate::render_mode_ui::shade_dark(), alpha)
}

/// Compact accent action for a toolbar (e.g. "Cycles RT photo").
pub(super) fn accent_action(ui: &mut Ui, enabled: bool, icon: Icon, label: &str, tip: &str) -> bool {
    ui.add_enabled(
        enabled,
        ui_kit::Btn::accent(label).icon(icon).size(ui_kit::BtnSize::Sm).tooltip(tip),
    )
    .clicked()
}

/// Compact icon toggle bound to a bool (toolbar mode tools).
pub(super) fn toggle_sm(ui: &mut Ui, value: &mut bool, icon: Icon, tip: &str) -> Response {
    let r = ui_kit::icon_toggle_sm(ui, icon, *value, tip);
    if r.clicked() {
        *value = !*value;
    }
    r
}
