//! The "Smooth" pop-up of the Animator dopesheet.
//!
//! Where every frame between two keyframes is keyed, a thin bar marks the
//! stretch above its keys. Hovering the stretch makes a small pill rise over
//! it; clicking the pill rebuilds the in-between keys so the motion passes
//! through the keys the user edited (see `smooth.rs`). It is optional: nothing
//! changes unless it is clicked, and Ctrl+Z undoes it.

use super::smooth::SmoothTarget;
use super::*;
use crate::theme::{radius, space};

const PILL_H: f32 = 20.0;
const GAP: f32 = 3.0;
const BAR_H: f32 = 3.0;
const RISE: f32 = 6.0;

/// Remembers which stretch had the pill last frame, so the pointer can travel
/// from the keys up onto the pill without it vanishing.
#[derive(Clone, Copy, Default)]
struct Active(Option<egui::Id>);

struct Stretch {
    id: egui::Id,
    target: SmoothTarget,
    first: i32,
    last: i32,
    row: Rect,
}

/// Paints the bars and pills over the dopesheet rows and applies a click.
/// `keyed_bones` is the row order used by the dopesheet (bone rows start at 2).
pub(super) fn draw_smooth_pills(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    keyed_bones: &[String],
    track_rect: Rect,
    frame_to_x: &dyn Fn(f32) -> f32,
    row_rect: &dyn Fn(usize) -> Rect,
) {
    let mut stretches = Vec::new();
    let mut add = |target: SmoothTarget, row: usize, st: &AnimatorState| {
        for (first, last) in st.smooth_runs(&target) {
            let id = egui::Id::new(("smooth_stretch", row, first, last));
            stretches.push(Stretch { id, target: target.clone(), first, last, row: row_rect(row) });
        }
    };
    add(SmoothTarget::All, 0, st);
    add(SmoothTarget::Facial, 1, st);
    for (i, bone) in keyed_bones.iter().enumerate() {
        add(SmoothTarget::Bone(bone.clone()), i + 2, st);
    }
    if stretches.is_empty() {
        return;
    }

    let dragging = !matches!(st.timeline_drag, AnimatorTimelineDrag::None);
    let pointer = if dragging { None } else { ui.input(|i| i.pointer.hover_pos()) };
    let last_active = ui.ctx().data(|d| d.get_temp::<Active>(egui::Id::new("smooth_active"))).unwrap_or_default().0;

    let span_x = |s: &Stretch| (frame_to_x(s.first as f32), frame_to_x(s.last as f32));
    let pill_rect_for = |s: &Stretch, w: f32| {
        let (x0, x1) = span_x(s);
        let cx = ((x0 + x1) * 0.5).clamp(track_rect.left() + w * 0.5, track_rect.right() - w * 0.5);
        Rect::from_center_size(Pos2::new(cx, s.row.top() - GAP - PILL_H * 0.5), Vec2::new(w, PILL_H))
    };

    // Text and icon decide the width.
    let label = i18n.t("an_smooth");
    let font = theme::font_strong_compact();
    let text_w = ui.painter().layout_no_wrap(label.clone(), font.clone(), theme::ON_ACCENT()).size().x;
    let icon_sz = 13.0;
    let pill_w = space::SM + icon_sz + space::XS + text_w + space::MD;

    // The stretch that already has the pill keeps it while the pointer is on its
    // keys, on the pill or anywhere in between: the pill of a lower row sits over
    // the row above, whose own stretch must not steal it on the way up.
    let zone_of = |s: &Stretch| {
        let (x0, x1) = span_x(s);
        let keys = Rect::from_x_y_ranges((x0 - space::SM)..=(x1 + space::SM), s.row.y_range());
        let pill = pill_rect_for(s, pill_w).expand2(Vec2::new(space::SM, GAP));
        let corridor = Rect::from_x_y_ranges(pill.x_range(), pill.top()..=s.row.top());
        (keys, pill, corridor)
    };
    let hit = pointer.and_then(|p| {
        let sticky = stretches.iter().find(|s| {
            Some(s.id) == last_active && {
                let (k, pl, c) = zone_of(s);
                k.contains(p) || pl.contains(p) || c.contains(p)
            }
        });
        sticky
            .or_else(|| stretches.iter().find(|s| zone_of(s).0.contains(p)))
            .map(|s| s.id)
    });
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("smooth_active"), Active(hit)));

    let mut clicked: Option<(SmoothTarget, i32, i32)> = None;
    let painter = ui.painter().clone();
    for s in &stretches {
        let on = hit == Some(s.id);
        let t = ui.ctx().animate_bool_with_time(s.id, on, 0.14);
        let (x0, x1) = span_x(s);

        // The bar over the keys: a quiet hint while idle, brighter when hovered.
        let bar = Rect::from_min_max(
            Pos2::new(x0 - space::XS, s.row.top() + 1.0),
            Pos2::new(x1 + space::XS, s.row.top() + 1.0 + BAR_H),
        );
        painter.rect_filled(bar, radius::PILL, theme::with_alpha(theme::ACCENT(), (70.0 + 150.0 * t) as u8));

        if t < 0.02 {
            continue;
        }
        let rise = (1.0 - t) * RISE;
        let base = pill_rect_for(s, pill_w);
        let pill = base.translate(Vec2::new(0.0, rise));
        let clickable = t > 0.6;
        let resp = if clickable { Some(ui.interact(pill, s.id.with("pill"), Sense::click())) } else { None };
        let hovered = resp.as_ref().is_some_and(|r| r.hovered());
        let alpha = (t * 255.0) as u8;

        let fill = if hovered { theme::mix(theme::ACCENT(), Color32::WHITE, 0.18) } else { theme::ACCENT() };
        let mut shadow = ui.visuals().popup_shadow;
        shadow.color = shadow.color.gamma_multiply(t);
        painter.add(shadow.as_shape(pill, egui::Rounding::same(PILL_H * 0.5)));
        painter.rect_filled(pill, PILL_H * 0.5, theme::with_alpha(fill, alpha));

        // Little tail pointing at the keys.
        let (tail_x, tail_y) = (pill.center().x.clamp(x0.min(x1), x0.max(x1)), pill.bottom());
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(tail_x - 4.0, tail_y - 0.5),
                Pos2::new(tail_x + 4.0, tail_y - 0.5),
                Pos2::new(tail_x, tail_y + 4.0),
            ],
            theme::with_alpha(fill, alpha),
            Stroke::NONE,
        ));

        let ink = theme::with_alpha(theme::ON_ACCENT(), alpha);
        let icon_rect = Rect::from_center_size(
            Pos2::new(pill.left() + space::SM + icon_sz * 0.5, pill.center().y),
            Vec2::splat(icon_sz),
        );
        icons::image(ui.ctx(), Icon::AutoAwesome, icon_sz, ink).paint_at(ui, icon_rect);
        painter.text(
            Pos2::new(icon_rect.right() + space::XS, pill.center().y),
            egui::Align2::LEFT_CENTER,
            &label,
            font.clone(),
            ink,
        );

        if let Some(r) = resp {
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let tip = i18n.t("an_smooth_tip");
            if r.on_hover_text(tip).clicked() {
                clicked = Some((s.target.clone(), s.first, s.last));
            }
        }
    }

    if let Some((target, a, b)) = clicked {
        st.push_undo();
        st.smooth_keys(&target, a, b);
    }
}
