//! Viewport shading menu: a Blender-style dropdown that picks the `RenderMode`,
//! with a small procedurally painted sphere icon per mode.
//!
//! Icons are drawn with the egui painter (no texture assets), so they follow the
//! active theme and stay crisp at any UI scale.

use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use crate::ui_kit;
use crate::viewport3d::{DeadlockStyle, RenderMode, StylizedStyle};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};

/// Relative luminance (0..1) used to pick the darker / lighter theme ink.
fn luma(c: Color32) -> f32 {
    0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32
}

/// Darkest ink of the active theme (shadows, outlines over 3D renders).
pub(crate) fn shade_dark() -> Color32 {
    let (a, b) = (theme::BG_DARK(), theme::TEXT_PRIMARY());
    if luma(a) <= luma(b) {
        a
    } else {
        b
    }
}

/// Lightest ink of the active theme (highlights, handle centres over 3D renders).
pub(crate) fn shade_light() -> Color32 {
    let (a, b) = (theme::BG_DARK(), theme::TEXT_PRIMARY());
    if luma(a) > luma(b) {
        a
    } else {
        b
    }
}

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

    let galley = ui.painter().layout_no_wrap(label, theme::font_body(), theme::TEXT_PRIMARY());
    let pad = space::SM;
    let width = pad + size::ICON + space::SM - 2.0 + galley.size().x + space::XS + size::ICON + pad - space::XS;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, size::CONTROL_SM), Sense::click());
    let response = response.on_hover_text(i18n.t("vp_render_mode_tip"));

    if ui.is_rect_visible(rect) {
        let open = ui.memory(|m| m.is_popup_open(popup_id));
        let fill = if open {
            theme::SELECTION_FILL()
        } else if response.is_pointer_button_down_on() {
            theme::BG_WIDGET_HOVER()
        } else if response.hovered() {
            theme::HOVER_FILL()
        } else {
            theme::BG_WIDGET()
        };
        ui.painter().rect_filled(rect, radius::MD, fill);
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad + size::ICON * 0.5, rect.center().y),
            Vec2::splat(size::ICON),
        );
        paint_mode_icon(ui.painter(), icon_rect, *mode);
        let text_pos = Pos2::new(icon_rect.right() + space::SM - 2.0, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, theme::TEXT_PRIMARY());
        let chevron = Rect::from_center_size(
            Pos2::new(rect.right() - pad + space::XS - size::ICON * 0.5, rect.center().y),
            Vec2::splat(size::ICON),
        );
        icons::image(ui.ctx(), Icon::ExpandMore, size::ICON, theme::TEXT_MUTED()).paint_at(ui, chevron);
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
                .fold(size::INPUT_W - space::XL, f32::max);
            ui.set_min_width(row_w);
            ui.set_max_width(row_w);
            ui.spacing_mut().item_spacing.y = space::XXS;
            ui.label(theme::overline(i18n.t("vp_render_mode")));
            ui.add_space(space::XXS);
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

/// Drop the trailing colon of legacy label keys ("Ramp Softness:") so they
/// read as property-row labels.
fn prop_label(i18n: &I18n, key: &str) -> String {
    i18n.t(key).trim_end().trim_end_matches(':').to_string()
}

/// Controls for `RenderMode::Stylized` (ink colour, line width, cel bands...),
/// laid out as property rows (side panels and the viewport style popover).
pub fn stylized_style_bar(ui: &mut egui::Ui, st: &mut StylizedStyle, i18n: &I18n) {
    ui_kit::prop_color(ui, &prop_label(i18n, "st_ink"), &mut st.ink_color);
    ui_kit::prop_slider_suffix(ui, &prop_label(i18n, "st_line_width"), &mut st.line_width, 0.5..=4.0, " px");
    ui_kit::prop_slider(ui, &prop_label(i18n, "st_line_strength"), &mut st.line_strength, 0.0..=1.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "st_detail_lines"), &mut st.detail_lines, 0.0..=1.0)
        .on_hover_text(i18n.t("st_detail_lines_tip"));
    ui_kit::property_row(ui, &prop_label(i18n, "st_cel_bands"), |ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - size::CONTROL * 2.0).max(size::CONTROL * 2.0);
        ui.add(egui::Slider::new(&mut st.cel_bands, 2.0..=5.0).step_by(1.0).max_decimals(0))
    });
    ui_kit::prop_slider(ui, &prop_label(i18n, "st_paper_wash"), &mut st.paper_wash, 0.0..=1.0);
    ui.add_space(space::XS);
    if ui
        .add(ui_kit::Btn::ghost(i18n.t("st_reset")).icon(Icon::RestartAlt).size(ui_kit::BtnSize::Sm))
        .clicked()
    {
        *st = StylizedStyle::default();
    }
}

/// Core look of `RenderMode::Deadlock` (shadow tint, ramp, rim, spec, outline,
/// bloom, SSAO / AO, exposure) plus the three presets, as property rows.
pub fn deadlock_style_controls(ui: &mut egui::Ui, st: &mut DeadlockStyle, i18n: &I18n) {
    ui_kit::prop_color(ui, &prop_label(i18n, "dl_shadow_tint"), &mut st.shadow_tint);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_ramp_softness"), &mut st.ramp_softness, 0.05..=0.90);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_rim_intensity"), &mut st.rim_intensity, 0.0..=2.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_spec_cutoff"), &mut st.spec_cutoff, 0.05..=0.95);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_outline_strength"), &mut st.outline_strength, 0.0..=1.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_bloom_strength"), &mut st.bloom_strength, 0.0..=0.80);
    ui_kit::divider(ui);
    ui_kit::prop_toggle(ui, &prop_label(i18n, "dl_ssao"), &mut st.ssao_enabled);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_ao_strength"), &mut st.ao_strength, 0.0..=1.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_exposure"), &mut st.exposure_ev, -3.0..=3.0);
    ui_kit::divider(ui);
    ui_kit::property_row(ui, &prop_label(i18n, "dl_style_presets"), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
            for (pid, pkey) in [
                ("classic", "dl_preset_classic"),
                ("hideout_warm", "dl_preset_hideout"),
                ("noir_comic", "dl_preset_noir"),
            ] {
                if ui.add(ui_kit::Btn::secondary(i18n.t(pkey)).size(ui_kit::BtnSize::Sm)).clicked() {
                    *st = DeadlockStyle::preset(pid);
                }
            }
        });
    });
}

/// Graphics-quality controls of the Deadlock look: the `pbr.vfx` NPR lighting
/// parameters, ambient occlusion (material + SSAO), exposure and tonemapper.
pub fn deadlock_graphics_controls(ui: &mut egui::Ui, st: &mut DeadlockStyle, i18n: &I18n) {
    ui.add_space(space::XS);
    ui_kit::section_header(ui, Some(Icon::Tune), &i18n.t("dl_graphics_heading"));
    ui_kit::prop_toggle(ui, &i18n.t("dl_use_mat"), &mut st.use_material_params)
        .on_hover_text(i18n.t("dl_use_mat_hint"));
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_light_wrap"), &mut st.light_wrap, 0.5..=1.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_pbr_blend"), &mut st.diffuse_pbr_blend, 0.0..=1.0);
    ui_kit::property_row(ui, &prop_label(i18n, "dl_spec_steps"), |ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - size::CONTROL * 2.0).max(size::CONTROL * 2.0);
        ui.add(egui::Slider::new(&mut st.spec_steps, 1.0..=6.0).step_by(1.0).max_decimals(0))
    });
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_spec_strength"), &mut st.spec_strength, 0.0..=1.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_spec_tint"), &mut st.spec_tint, 0.0..=1.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_ambient_level"), &mut st.ambient_level, 0.0..=3.0);
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_ao_strength"), &mut st.ao_strength, 0.0..=1.0);
    ui_kit::prop_toggle(ui, &prop_label(i18n, "dl_ssao"), &mut st.ssao_enabled);
    ui.add_enabled_ui(st.ssao_enabled, |ui| {
        ui_kit::prop_slider(ui, &prop_label(i18n, "dl_ssao_radius"), &mut st.ssao_radius, 0.05..=2.0);
        ui_kit::prop_slider(ui, &prop_label(i18n, "dl_ssao_strength"), &mut st.ssao_strength, 0.0..=2.0);
    });
    ui_kit::prop_slider(ui, &prop_label(i18n, "dl_exposure"), &mut st.exposure_ev, -3.0..=3.0);
    ui_kit::prop_toggle(ui, &i18n.t("dl_filmic"), &mut st.filmic_tonemap)
        .on_hover_text(i18n.t("dl_filmic_hint"));
}

/// Menu row geometry (icon column, text gap, right padding).
const ROW_ICON: f32 = size::ICON_LG;
const ROW_PAD: f32 = space::SM;
const ROW_TEXT_GAP: f32 = space::SM;

fn name_font() -> egui::FontId {
    theme::font_body()
}

fn desc_font() -> egui::FontId {
    theme::font_compact()
}

/// Width a row needs to show its name and description without clipping.
fn row_width(ui: &egui::Ui, m: RenderMode, i18n: &I18n) -> f32 {
    let text_w = ui.fonts(|f| {
        let n = f.layout_no_wrap(i18n.t(m.label_key()), name_font(), theme::TEXT_PRIMARY()).size().x;
        let d = f.layout_no_wrap(i18n.t(m.desc_key()), desc_font(), theme::TEXT_MUTED()).size().x;
        n.max(d)
    });
    ROW_PAD + ROW_ICON + ROW_TEXT_GAP + text_w + ROW_PAD + space::XS
}

fn menu_row(ui: &mut egui::Ui, m: RenderMode, selected: bool, i18n: &I18n) -> egui::Response {
    let name = i18n.t(m.label_key());
    let desc = i18n.t(m.desc_key());
    let width = ui.available_width().max(row_width(ui, m, i18n));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, size::ROW + space::XS), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, radius::SM, theme::SELECTION_FILL());
        } else if resp.hovered() {
            p.rect_filled(rect, radius::SM, theme::HOVER_FILL());
        }
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + ROW_PAD + ROW_ICON * 0.5, rect.center().y),
            Vec2::splat(ROW_ICON),
        );
        paint_mode_icon(p, icon_rect, m);
        let x = icon_rect.right() + ROW_TEXT_GAP;
        p.text(
            Pos2::new(x, rect.top() + space::XS),
            egui::Align2::LEFT_TOP,
            name,
            if selected { theme::font_strong() } else { name_font() },
            theme::TEXT_PRIMARY(),
        );
        p.text(
            Pos2::new(x, rect.bottom() - space::XS),
            egui::Align2::LEFT_BOTTOM,
            desc,
            desc_font(),
            theme::TEXT_MUTED(),
        );
    }
    resp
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
        p.circle_filled(cc, rr, theme::mix(dark, light, t));
    }
}

/// Shadow / light ends of a sphere tinted with `hue` (derived from the theme).
fn ramp(hue: Color32, shadow: f32, light: f32) -> (Color32, Color32) {
    (theme::mix(hue, shade_dark(), shadow), theme::mix(hue, shade_light(), light))
}

/// Paint the sphere icon that represents `mode` inside `rect`. Colours are
/// mixed from the active theme so the icons follow every palette.
pub fn paint_mode_icon(p: &egui::Painter, rect: Rect, mode: RenderMode) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.44;
    let outline = Stroke::new(1.0_f32, theme::with_alpha(shade_dark(), 140));
    let warm = theme::ACCENT_AMBER();
    let cool = theme::ACCENT_BLUE();
    match mode {
        RenderMode::Unlit => {
            // Flat albedo: one color, no light — two texture "patches".
            p.circle_filled(c, r, theme::mix(warm, theme::DANGER(), 0.35));
            let patch = arc_points(c, r, 0.35, 0.35 + std::f32::consts::PI, 16);
            p.add(Shape::convex_polygon(patch, theme::mix(cool, shade_light(), 0.25), Stroke::NONE));
            p.circle_stroke(c, r, outline);
        }
        RenderMode::Shaded => {
            let (dark, light) = ramp(theme::mix(warm, theme::DANGER(), 0.2), 0.72, 0.3);
            shaded_sphere(p, c, r, dark, light);
            p.circle_stroke(c, r, outline);
        }
        RenderMode::Clay => {
            let (dark, light) = ramp(theme::TEXT_MUTED(), 0.6, 0.6);
            shaded_sphere(p, c, r, dark, light);
            p.circle_stroke(c, r, outline);
        }
        RenderMode::RaytracedLook => {
            let (dark, light) = ramp(cool, 0.8, 0.2);
            shaded_sphere(p, c, r, dark, light);
            // Hot specular highlight + reflection rim.
            p.circle_filled(Pos2::new(c.x - r * 0.38, c.y - r * 0.40), r * 0.17, shade_light());
            p.add(Shape::line(
                arc_points(c, r * 0.86, 0.25, 1.35, 10),
                Stroke::new(1.0_f32, theme::mix(cool, shade_light(), 0.6)),
            ));
            p.circle_stroke(c, r, outline);
            // Sparkle.
            let s = Pos2::new(rect.right() - r * 0.18, rect.top() + r * 0.22);
            let k = r * 0.32;
            let sc = warm;
            p.line_segment([Pos2::new(s.x - k, s.y), Pos2::new(s.x + k, s.y)], Stroke::new(1.2_f32, sc));
            p.line_segment([Pos2::new(s.x, s.y - k), Pos2::new(s.x, s.y + k)], Stroke::new(1.2_f32, sc));
        }
        RenderMode::Deadlock => {
            // Two-tone cel ramp with cool shadow + warm key + blue rim.
            p.circle_filled(c, r, theme::mix(cool, shade_dark(), 0.55));
            let lit = arc_points(c, r, 2.25, 2.25 + std::f32::consts::PI * 1.08, 20);
            p.add(Shape::convex_polygon(lit, theme::mix(warm, shade_light(), 0.3), Stroke::NONE));
            p.add(Shape::line(
                arc_points(c, r * 0.9, 0.05, 1.45, 10),
                Stroke::new(1.4_f32, theme::mix(cool, shade_light(), 0.55)),
            ));
            p.circle_stroke(c, r, outline);
        }
        RenderMode::Stylized => {
            // Paper sphere, thick ink contour, hatching on the shadow side.
            let ink = shade_dark();
            p.circle_filled(c, r, theme::mix(shade_light(), warm, 0.12));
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
