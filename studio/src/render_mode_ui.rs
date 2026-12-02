//! Viewport shading menu: a Blender-style dropdown that picks the `RenderMode`,
//! with a small procedurally painted sphere icon per mode.
//!
//! Icons are drawn with the egui painter (no texture assets), so they follow the
//! active theme and stay crisp at any UI scale.

use crate::i18n::I18n;
use crate::theme;
use crate::viewport3d::{DeadlockStyle, RenderMode, StylizedStyle};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};

const ICON_SIZE: f32 = 16.0;

/// Dropdown button showing the current mode's icon + name. Clicking opens a list of
/// `modes` (each with icon, name and a one-line description). Returns true when the
/// mode changed this frame.
pub fn render_mode_menu(
    ui: &mut egui::Ui,
    id_salt: &str,
    mode: &mut RenderMode,
    modes: &[RenderMode],
    i18n: &I18n,
) -> bool {
    let popup_id = ui.make_persistent_id(("render_mode_menu", id_salt));
    let label = i18n.t(mode.label_key());

    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label, font, theme::TEXT_PRIMARY());
    let pad = ui.spacing().button_padding;
    let chevron_w = 10.0;
    let size = Vec2::new(
        pad.x * 2.0 + ICON_SIZE + 6.0 + galley.size().x + 6.0 + chevron_w,
        (galley.size().y.max(ICON_SIZE) + pad.y * 2.0).max(ui.spacing().interact_size.y),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_text(i18n.t("vp_render_mode_tip"));

    if ui.is_rect_visible(rect) {
        let open = ui.memory(|m| m.is_popup_open(popup_id));
        let visuals = if open {
            &ui.visuals().widgets.open
        } else {
            ui.style().interact(&response)
        };
        ui.painter()
            .rect(rect, visuals.rounding, visuals.weak_bg_fill, visuals.bg_stroke);
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad.x + ICON_SIZE * 0.5, rect.center().y),
            Vec2::splat(ICON_SIZE),
        );
        paint_mode_icon(ui.painter(), icon_rect, *mode);
        let text_pos = Pos2::new(icon_rect.right() + 6.0, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, theme::TEXT_PRIMARY());
        paint_chevron(
            ui.painter(),
            Pos2::new(rect.right() - pad.x - chevron_w * 0.5, rect.center().y),
            visuals.fg_stroke.color,
        );
    }

    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    let mut changed = false;
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &response,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            // Size the popup to its widest row so descriptions never spill out.
            let row_w = modes
                .iter()
                .map(|&m| row_width(ui, m, i18n))
                .fold(200.0_f32, f32::max);
            ui.set_min_width(row_w);
            ui.set_max_width(row_w);
            ui.label(
                egui::RichText::new(i18n.t("vp_render_mode"))
                    .small()
                    .strong()
                    .color(theme::TEXT_MUTED()),
            );
            ui.add_space(2.0);
            for &m in modes {
                if menu_row(ui, m, *mode == m, i18n).clicked() {
                    if *mode != m {
                        *mode = m;
                        changed = true;
                    }
                    ui.memory_mut(|mem| mem.close_popup());
                }
            }
        },
    );
    changed
}

/// Compact inline controls for `RenderMode::Stylized` (line width, ink, cel bands...).
pub fn stylized_style_bar(ui: &mut egui::Ui, st: &mut StylizedStyle, i18n: &I18n) {
    egui::Frame::none()
        .fill(theme::BG_DARK())
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
        .rounding(egui::Rounding::same(5.0))
        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(i18n.t("st_ink")).small());
                ui.color_edit_button_rgb(&mut st.ink_color);
                ui.separator();
                ui.add(
                    egui::DragValue::new(&mut st.line_width)
                        .prefix(format!("{} ", i18n.t("st_line_width")))
                        .suffix(" px")
                        .speed(0.02)
                        .range(0.5..=4.0),
                );
                ui.add(
                    egui::DragValue::new(&mut st.line_strength)
                        .prefix(format!("{} ", i18n.t("st_line_strength")))
                        .speed(0.01)
                        .range(0.0..=1.0),
                );
                ui.add(
                    egui::DragValue::new(&mut st.detail_lines)
                        .prefix(format!("{} ", i18n.t("st_detail_lines")))
                        .speed(0.01)
                        .range(0.0..=1.0),
                )
                .on_hover_text(i18n.t("st_detail_lines_tip"));
                ui.separator();
                ui.add(
                    egui::DragValue::new(&mut st.cel_bands)
                        .prefix(format!("{} ", i18n.t("st_cel_bands")))
                        .speed(0.05)
                        .range(2.0..=5.0)
                        .max_decimals(0),
                );
                ui.add(
                    egui::DragValue::new(&mut st.paper_wash)
                        .prefix(format!("{} ", i18n.t("st_paper_wash")))
                        .speed(0.01)
                        .range(0.0..=1.0),
                );
                if ui.button(i18n.t("st_reset")).clicked() {
                    *st = StylizedStyle::default();
                }
            });
        });
}

/// Graphics-quality controls of the Deadlock look: the `pbr.vfx` NPR lighting
/// parameters, ambient occlusion (material + SSAO), exposure and tonemapper.
pub fn deadlock_graphics_controls(ui: &mut egui::Ui, st: &mut DeadlockStyle, i18n: &I18n) {
    ui.add_space(4.0);
    ui.separator();
    ui.label(
        egui::RichText::new(i18n.t("dl_graphics_heading"))
            .strong()
            .color(theme::ACCENT_AMBER()),
    );
    let slider = |ui: &mut egui::Ui, key: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t(key)).small());
            ui.add(egui::Slider::new(v, range).max_decimals(2));
        });
    };
    ui.checkbox(&mut st.use_material_params, egui::RichText::new(i18n.t("dl_use_mat")).small())
        .on_hover_text(i18n.t("dl_use_mat_hint"));
    slider(ui, "dl_light_wrap", &mut st.light_wrap, 0.5..=1.0);
    slider(ui, "dl_pbr_blend", &mut st.diffuse_pbr_blend, 0.0..=1.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(i18n.t("dl_spec_steps")).small());
        ui.add(egui::Slider::new(&mut st.spec_steps, 1.0..=6.0).step_by(1.0).max_decimals(0));
    });
    slider(ui, "dl_spec_strength", &mut st.spec_strength, 0.0..=1.0);
    slider(ui, "dl_spec_tint", &mut st.spec_tint, 0.0..=1.0);
    slider(ui, "dl_ambient_level", &mut st.ambient_level, 0.0..=3.0);
    slider(ui, "dl_ao_strength", &mut st.ao_strength, 0.0..=1.0);
    ui.checkbox(&mut st.ssao_enabled, egui::RichText::new(i18n.t("dl_ssao")).small());
    ui.add_enabled_ui(st.ssao_enabled, |ui| {
        slider(ui, "dl_ssao_radius", &mut st.ssao_radius, 0.05..=2.0);
        slider(ui, "dl_ssao_strength", &mut st.ssao_strength, 0.0..=2.0);
    });
    slider(ui, "dl_exposure", &mut st.exposure_ev, -3.0..=3.0);
    ui.checkbox(&mut st.filmic_tonemap, egui::RichText::new(i18n.t("dl_filmic")).small())
        .on_hover_text(i18n.t("dl_filmic_hint"));
}

const ROW_ICON_X: f32 = 8.0;
const ROW_ICON: f32 = 22.0;
const ROW_TEXT_GAP: f32 = 9.0;
const ROW_RIGHT_PAD: f32 = 12.0;

fn name_font() -> egui::FontId {
    crate::theme::font_body()
}

fn desc_font() -> egui::FontId {
    crate::theme::font_compact()
}

/// Width a row needs to show its name and description without clipping.
fn row_width(ui: &egui::Ui, m: RenderMode, i18n: &I18n) -> f32 {
    let text_w = ui.fonts(|f| {
        let n = f.layout_no_wrap(i18n.t(m.label_key()), name_font(), Color32::WHITE).size().x;
        let d = f.layout_no_wrap(i18n.t(m.desc_key()), desc_font(), Color32::WHITE).size().x;
        n.max(d)
    });
    ROW_ICON_X + ROW_ICON + ROW_TEXT_GAP + text_w + ROW_RIGHT_PAD
}

fn menu_row(ui: &mut egui::Ui, m: RenderMode, selected: bool, i18n: &I18n) -> egui::Response {
    let name = i18n.t(m.label_key());
    let desc = i18n.t(m.desc_key());
    let width = ui.available_width().max(row_width(ui, m, i18n));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 5.0, theme::ACCENT_BLUE().gamma_multiply(0.35));
        } else if resp.hovered() {
            p.rect_filled(rect, 5.0, theme::BG_WIDGET_HOVER());
        }
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + ROW_ICON_X + ROW_ICON * 0.5, rect.center().y),
            Vec2::splat(ROW_ICON),
        );
        paint_mode_icon(p, icon_rect, m);
        let x = icon_rect.right() + ROW_TEXT_GAP;
        p.text(
            Pos2::new(x, rect.top() + 4.0),
            egui::Align2::LEFT_TOP,
            name,
            name_font(),
            if selected { Color32::WHITE } else { theme::TEXT_PRIMARY() },
        );
        p.text(
            Pos2::new(x, rect.bottom() - 4.0),
            egui::Align2::LEFT_BOTTOM,
            desc,
            desc_font(),
            theme::TEXT_MUTED(),
        );
    }
    resp
}

fn paint_chevron(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = 3.2;
    p.add(Shape::line(
        vec![
            Pos2::new(c.x - s, c.y - s * 0.5),
            Pos2::new(c.x, c.y + s * 0.5),
            Pos2::new(c.x + s, c.y - s * 0.5),
        ],
        Stroke::new(1.4_f32, color),
    ));
}

/// Circle polygon for an arc from `a0` to `a1` (radians, screen space, y down).
fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// Fake radial shading: stacked discs shrinking toward the upper-left light.
fn shaded_sphere(p: &egui::Painter, c: Pos2, r: f32, dark: Color32, light: Color32) {
    let steps = 7;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let rr = r * (1.0 - t * 0.78);
        let off = (r - rr) * 0.62;
        let cc = Pos2::new(c.x - off, c.y - off);
        p.circle_filled(cc, rr, lerp_color(dark, light, t));
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Paint the sphere icon that represents `mode` inside `rect`.
pub fn paint_mode_icon(p: &egui::Painter, rect: Rect, mode: RenderMode) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.44;
    let outline = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
    match mode {
        RenderMode::Unlit => {
            // Flat albedo: one color, no light — two texture "patches".
            p.circle_filled(c, r, Color32::from_rgb(214, 136, 84));
            let patch = arc_points(c, r, 0.35, 0.35 + std::f32::consts::PI, 16);
            p.add(Shape::convex_polygon(patch, Color32::from_rgb(98, 150, 206), Stroke::NONE));
            p.circle_stroke(c, r, outline);
        }
        RenderMode::Shaded => {
            shaded_sphere(p, c, r, Color32::from_rgb(70, 52, 40), Color32::from_rgb(236, 170, 116));
            p.circle_stroke(c, r, outline);
        }
        RenderMode::Clay => {
            shaded_sphere(p, c, r, Color32::from_rgb(58, 60, 66), Color32::from_rgb(214, 216, 222));
            p.circle_stroke(c, r, outline);
        }
        RenderMode::RaytracedLook => {
            shaded_sphere(p, c, r, Color32::from_rgb(20, 28, 48), Color32::from_rgb(96, 148, 224));
            // Hot specular highlight + reflection rim.
            p.circle_filled(Pos2::new(c.x - r * 0.38, c.y - r * 0.40), r * 0.17, Color32::WHITE);
            p.add(Shape::line(
                arc_points(c, r * 0.86, 0.25, 1.35, 10),
                Stroke::new(1.0_f32, Color32::from_rgb(190, 220, 255)),
            ));
            p.circle_stroke(c, r, outline);
            // Sparkle.
            let s = Pos2::new(rect.right() - r * 0.18, rect.top() + r * 0.22);
            let k = r * 0.32;
            let sc = theme::ACCENT_AMBER();
            p.line_segment([Pos2::new(s.x - k, s.y), Pos2::new(s.x + k, s.y)], Stroke::new(1.2_f32, sc));
            p.line_segment([Pos2::new(s.x, s.y - k), Pos2::new(s.x, s.y + k)], Stroke::new(1.2_f32, sc));
        }
        RenderMode::Deadlock => {
            // Two-tone cel ramp with cool shadow + warm key + blue rim.
            p.circle_filled(c, r, Color32::from_rgb(66, 74, 112));
            let lit = arc_points(c, r, 2.25, 2.25 + std::f32::consts::PI * 1.08, 20);
            p.add(Shape::convex_polygon(lit, Color32::from_rgb(232, 178, 112), Stroke::NONE));
            p.add(Shape::line(
                arc_points(c, r * 0.9, 0.05, 1.45, 10),
                Stroke::new(1.4_f32, Color32::from_rgb(170, 210, 255)),
            ));
            p.circle_stroke(c, r, outline);
        }
        RenderMode::Stylized => {
            // Paper sphere, thick ink contour, hatching on the shadow side.
            let ink = Color32::from_rgb(24, 20, 30);
            p.circle_filled(c, r, Color32::from_rgb(238, 230, 214));
            let u = Vec2::new(1.0, 1.0).normalized();
            let v = Vec2::new(1.0, -1.0).normalized();
            for d in [0.30_f32, 0.55, 0.78] {
                let dist = r * d;
                let half = (r * r - dist * dist).max(0.0).sqrt() * 0.92;
                let m = c + u * dist;
                p.line_segment([m - v * half, m + v * half], Stroke::new(0.9_f32, ink));
            }
            p.circle_stroke(c, r, Stroke::new(1.6_f32, ink));
        }
    }
}
