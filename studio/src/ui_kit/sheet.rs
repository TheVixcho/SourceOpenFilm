//! Modal sheet: a centred dialog over a dimming scrim. Escape or a click on the
//! scrim closes it.

use crate::icons::Icon;
use crate::theme::{self, radius, space};
use eframe::egui::{self, Order};

/// Shows a modal sheet while `*open` is true. `body` gets the content `Ui`;
/// returns its result when shown.
pub fn sheet<R>(
    ctx: &egui::Context,
    id_salt: impl std::hash::Hash,
    title: &str,
    open: &mut bool,
    width: f32,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    if !*open {
        return None;
    }
    let id = egui::Id::new(("ui_kit_sheet", id_salt));
    // Scrim (absorbs clicks behind the sheet).
    let screen = ctx.screen_rect();
    let scrim = egui::Area::new(id.with("scrim"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(r, 0.0, theme::SCRIM());
            resp
        })
        .inner;
    let mut close = scrim.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape));

    let out = egui::Area::new(id)
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            egui::Frame::window(ui.style())
                .fill(theme::BG_CARD())
                .rounding(radius::XL)
                .inner_margin(egui::Margin::same(space::LG + 4.0))
                .show(ui, |ui| {
                    ui.set_width(width.min(screen.width() - space::XXL * 2.0));
                    ui.horizontal(|ui| {
                        ui.label(theme::title(title));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if super::icon_button(ui, Icon::Close, "Close").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(space::MD);
                    egui::ScrollArea::vertical()
                        .max_height(screen.height() * 0.8)
                        // Content that grows after the first frame (progress
                        // bars) would otherwise stay clipped at that height.
                        .min_scrolled_height(screen.height() * 0.8)
                        .auto_shrink([false, true])
                        .show(ui, |ui| body(ui))
                        .inner
                })
                .inner
        })
        .inner;
    if close {
        *open = false;
    }
    Some(out)
}
