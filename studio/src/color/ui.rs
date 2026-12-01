//! Color page widgets: serial node graph, Lift/Gamma/Gain/Offset wheels,
//! custom curves, HSL qualifier, LUT and spatial effects palettes.

use super::*;
use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Palette {
    Primaries,
    Curves,
    Qualifier,
    Lut,
    Effects,
    /// Whole-frame video effects (letterbox, fades, CA, bloom…) — global, not per node.
    Video,
}

pub enum ColorUiAction {
    None,
    BrowseLut,
    SavePreset,
    LoadPreset(PathBuf),
}

fn to_c32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

/// DaVinci-style color wheel: drag the puck to tint, slider below for master.
/// Double-click resets. Returns true when changed.
pub fn color_wheel(ui: &mut egui::Ui, id: &str, label: &str, wheel: &mut Wheel, master_range: f32) -> bool {
    let mut changed = false;
    ui.push_id(id, |ui| ui.vertical(|ui| {
        ui.set_width(118.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(label).strong().small());
            if !wheel.is_neutral()
                && ui
                    .add(egui::Button::new(egui::RichText::new("↺").small()).frame(false))
                    .on_hover_text("Reset")
                    .clicked()
            {
                *wheel = Wheel::default();
                changed = true;
            }
        });
        let size = 108.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
        let center = rect.center();
        let radius = size * 0.5 - 4.0;
        let painter = ui.painter_at(rect);
        // Hue ring.
        let segs = 72;
        for i in 0..segs {
            let a0 = i as f32 / segs as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / segs as f32 * std::f32::consts::TAU;
            let col = to_c32(hsv_to_rgb(i as f32 / segs as f32, 0.75, 0.85));
            // Screen y is down; wheel y is up.
            let p0 = center + Vec2::new(a0.cos(), -a0.sin()) * radius;
            let p1 = center + Vec2::new(a1.cos(), -a1.sin()) * radius;
            painter.line_segment([p0, p1], Stroke::new(4.0_f32, col));
        }
        painter.circle_filled(center, radius - 3.0, Color32::from_gray(28));
        painter.line_segment(
            [center - Vec2::new(radius - 6.0, 0.0), center + Vec2::new(radius - 6.0, 0.0)],
            Stroke::new(1.0_f32, Color32::from_gray(55)),
        );
        painter.line_segment(
            [center - Vec2::new(0.0, radius - 6.0), center + Vec2::new(0.0, radius - 6.0)],
            Stroke::new(1.0_f32, Color32::from_gray(55)),
        );
        if resp.dragged() || resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                // Fine control: hold Shift for 1/4 speed when dragging.
                let fine = ui.input(|i| i.modifiers.shift);
                if resp.dragged() && fine {
                    let d = resp.drag_delta() / (radius - 3.0) * 0.25;
                    wheel.puck[0] += d.x;
                    wheel.puck[1] -= d.y;
                } else {
                    let v = (p - center) / (radius - 3.0);
                    wheel.puck = [v.x, -v.y];
                }
                let m = (wheel.puck[0].powi(2) + wheel.puck[1].powi(2)).sqrt();
                if m > 1.0 {
                    wheel.puck[0] /= m;
                    wheel.puck[1] /= m;
                }
                changed = true;
            }
        }
        if resp.double_clicked() {
            wheel.puck = [0.0, 0.0];
            changed = true;
        }
        let pp = center + Vec2::new(wheel.puck[0], -wheel.puck[1]) * (radius - 3.0);
        let tint = wheel.chroma();
        painter.circle_filled(pp, 5.0, to_c32([0.5 + tint[0], 0.5 + tint[1], 0.5 + tint[2]]));
        painter.circle_stroke(pp, 5.5, Stroke::new(1.5_f32, Color32::WHITE));
        let r = ui.add(
            egui::Slider::new(&mut wheel.master, -master_range..=master_range)
                .show_value(true)
                .max_decimals(3),
        );
        if r.changed() {
            changed = true;
        }
        if r.double_clicked() {
            wheel.master = 0.0;
            changed = true;
        }
    }));
    changed
}

/// Custom curve editor. Click empty space to add a point, drag to move,
/// right-click a point to delete it (endpoints stay).
pub fn curve_editor(ui: &mut egui::Ui, points: &mut Vec<[f32; 2]>, color: Color32) -> bool {
    let mut changed = false;
    let size = Vec2::new(ui.available_width().min(300.0).max(180.0), 200.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_gray(22));
    for i in 1..4 {
        let t = i as f32 / 4.0;
        let x = rect.left() + rect.width() * t;
        let y = rect.bottom() - rect.height() * t;
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0_f32, Color32::from_gray(40)));
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0_f32, Color32::from_gray(40)));
    }
    painter.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0_f32, Color32::from_gray(60)));
    let to_screen = |p: [f32; 2]| Pos2::new(rect.left() + p[0] * rect.width(), rect.bottom() - p[1] * rect.height());
    let from_screen = |p: Pos2| {
        [
            ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
            ((rect.bottom() - p.y) / rect.height()).clamp(0.0, 1.0),
        ]
    };
    let drag_id = resp.id.with("drag_pt");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    let hit = |pos: Pos2, pts: &[[f32; 2]]| -> Option<usize> {
        pts.iter().position(|p| to_screen(*p).distance(pos) < 8.0)
    };
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            dragging = hit(pos, points).or_else(|| {
                let np = from_screen(pos);
                points.push(np);
                points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                changed = true;
                points.iter().position(|p| *p == np)
            });
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(pos)) = (dragging, resp.interact_pointer_pos()) {
            let last = points.len() - 1;
            let mut np = from_screen(pos);
            // Endpoints keep their x; inner points stay between neighbours.
            if i == 0 {
                np[0] = 0.0;
            } else if i == last {
                np[0] = 1.0;
            } else {
                np[0] = np[0].clamp(points[i - 1][0] + 0.01, points[i + 1][0] - 0.01);
            }
            if points[i] != np {
                points[i] = np;
                changed = true;
            }
        }
    }
    if resp.drag_stopped() {
        dragging = None;
    }
    ui.data_mut(|d| d.insert_temp(drag_id, dragging));
    if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if hit(pos, points).is_none() {
                points.push(from_screen(pos));
                points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                changed = true;
            }
        }
    }
    if resp.secondary_clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if let Some(i) = hit(pos, points) {
                if i != 0 && i != points.len() - 1 {
                    points.remove(i);
                    changed = true;
                }
            }
        }
    }
    let steps = 96;
    let line: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let x = i as f32 / steps as f32;
            to_screen([x, eval_curve(points, x).clamp(0.0, 1.0)])
        })
        .collect();
    painter.add(egui::Shape::line(line, Stroke::new(2.0_f32, color)));
    for p in points.iter() {
        painter.circle_filled(to_screen(*p), 4.0, color);
        painter.circle_stroke(to_screen(*p), 4.5, Stroke::new(1.0_f32, Color32::BLACK));
    }
    changed
}

/// Horizontal serial node graph (Source → 01 → 02 → … → Output).
pub fn node_graph(ui: &mut egui::Ui, st: &mut ColorState, i18n: &I18n) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        ui.add(icons::image(&ctx, Icon::Layers, 15.0, theme::ACCENT_AMBER()));
        ui.strong(egui::RichText::new(i18n.t("col_nodes")).color(theme::ACCENT_AMBER()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let bypass_lbl = i18n.t("col_bypass_all");
            if ui
                .add(icons::small_toggle_button(&ctx, !st.grade.enabled, Icon::VisibilityOff, &bypass_lbl))
                .on_hover_text(i18n.t("col_bypass_all_tip"))
                .clicked()
            {
                st.grade.enabled = !st.grade.enabled;
            }
            if ui
                .add(icons::small_button(&ctx, Icon::Add, &i18n.t("col_add_node")))
                .on_hover_text(i18n.t("col_add_node_tip"))
                .clicked()
            {
                st.selected = st.grade.add_node_after(Some(st.selected));
            }
        });
    });

    let n = st.grade.nodes.len();
    let node_w = 92.0;
    let node_h = 54.0;
    let gap = 34.0;
    let io_w = 46.0;
    let total_w = io_w * 2.0 + n as f32 * node_w + (n as f32 + 1.0) * gap;
    egui::ScrollArea::horizontal().id_salt("col_node_scroll").show(ui, |ui| {
        let (rect, _bg) = ui.allocate_exact_size(Vec2::new(total_w.max(ui.available_width()), node_h + 26.0), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_gray(20));
        let cy = rect.center().y;
        let src_r = Rect::from_center_size(Pos2::new(rect.left() + io_w * 0.5 + 6.0, cy), Vec2::new(io_w - 8.0, 22.0));
        painter.rect_filled(src_r, 11.0, Color32::from_gray(48));
        painter.text(src_r.center(), egui::Align2::CENTER_CENTER, i18n.t("col_src"), egui::FontId::proportional(11.0), theme::TEXT_MUTED());
        let mut prev_out = src_r.right_center();
        let mut node_rects = Vec::with_capacity(n);
        for i in 0..n {
            let x = rect.left() + io_w + gap + i as f32 * (node_w + gap);
            let r = Rect::from_min_size(Pos2::new(x, cy - node_h * 0.5), Vec2::new(node_w, node_h));
            node_rects.push(r);
            painter.line_segment([prev_out, r.left_center()], Stroke::new(2.0_f32, Color32::from_rgb(120, 170, 90)));
            prev_out = r.right_center();
        }
        let out_r = Rect::from_center_size(Pos2::new(prev_out.x + gap + io_w * 0.5 - 6.0, cy), Vec2::new(io_w - 8.0, 22.0));
        painter.line_segment([prev_out, out_r.left_center()], Stroke::new(2.0_f32, Color32::from_rgb(120, 170, 90)));
        painter.rect_filled(out_r, 11.0, Color32::from_gray(48));
        painter.text(out_r.center(), egui::Align2::CENTER_CENTER, i18n.t("col_out"), egui::FontId::proportional(11.0), theme::TEXT_MUTED());

        let mut action: Option<(&'static str, usize)> = None;
        for (i, r) in node_rects.iter().enumerate() {
            let id = ui.id().with(("col_node", st.grade.nodes[i].id));
            let resp = ui.interact(*r, id, Sense::click_and_drag());
            let node = &st.grade.nodes[i];
            let selected = st.selected == i;
            let fill = if !node.enabled || !st.grade.enabled {
                Color32::from_gray(38)
            } else if selected {
                Color32::from_rgb(58, 66, 84)
            } else {
                Color32::from_gray(52)
            };
            painter.rect_filled(*r, 6.0, fill);
            painter.rect_stroke(
                *r,
                6.0,
                Stroke::new(if selected { 2.0_f32 } else { 1.0 }, if selected { theme::ACCENT_AMBER() } else { Color32::from_gray(80) }),
            );
            painter.circle_filled(r.left_center(), 4.0, Color32::from_rgb(120, 170, 90));
            painter.circle_filled(r.right_center(), 4.0, Color32::from_rgb(120, 170, 90));
            painter.text(
                r.left_top() + Vec2::new(7.0, 6.0),
                egui::Align2::LEFT_TOP,
                node.display_label(i),
                egui::FontId::proportional(12.0),
                if node.enabled { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() },
            );
            // Tiny swatch showing what the node does to mid-gray and a skin tone.
            let probe = |c: [f32; 3]| eval_node(&NodeEval { node, lut: None }, c);
            for (k, c) in [[0.5, 0.5, 0.5], [0.8, 0.55, 0.45], [0.2, 0.3, 0.5]].into_iter().enumerate() {
                let sw = Rect::from_min_size(r.left_bottom() + Vec2::new(7.0 + k as f32 * 16.0, -20.0), Vec2::new(14.0, 12.0));
                painter.rect_filled(sw, 2.0, to_c32(probe(c)));
            }
            let mut badges = String::new();
            if node.lut_path.is_some() {
                badges.push('L');
            }
            if node.qualifier.enabled {
                badges.push('Q');
            }
            if node.fx != SpatialFx::default() && (node.fx.glow + node.fx.sharpen + node.fx.vignette + node.fx.grain) > 0.0 {
                badges.push('F');
            }
            if !badges.is_empty() {
                painter.text(
                    r.right_bottom() + Vec2::new(-6.0, -6.0),
                    egui::Align2::RIGHT_BOTTOM,
                    badges,
                    egui::FontId::monospace(10.0),
                    theme::ACCENT_BLUE(),
                );
            }
            if resp.clicked() || resp.drag_started() {
                st.selected = i;
            }
            if resp.drag_started() {
                st.drag_node = Some(i);
            }
            resp.context_menu(|ui| {
                if ui.button(i18n.t(if node.enabled { "col_node_disable" } else { "col_node_enable" })).clicked() {
                    action = Some(("toggle", i));
                    ui.close_menu();
                }
                if ui.button(i18n.t("col_node_duplicate")).clicked() {
                    action = Some(("dup", i));
                    ui.close_menu();
                }
                if ui.button(i18n.t("col_node_reset")).clicked() {
                    action = Some(("reset", i));
                    ui.close_menu();
                }
                if ui.add_enabled(n > 1, egui::Button::new(i18n.t("col_node_delete"))).clicked() {
                    action = Some(("delete", i));
                    ui.close_menu();
                }
            });
        }

        // Drag a node left/right to reorder it in the serial chain.
        if let Some(from) = st.drag_node {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let slot = ((pos.x - rect.left() - io_w - gap * 0.5) / (node_w + gap)).floor().clamp(0.0, (n - 1) as f32) as usize;
                if ui.input(|i| i.pointer.any_down()) {
                    if slot != from {
                        let x = rect.left() + io_w + gap * 0.5 + slot as f32 * (node_w + gap);
                        painter.line_segment(
                            [Pos2::new(x, rect.top() + 4.0), Pos2::new(x, rect.bottom() - 4.0)],
                            Stroke::new(2.0_f32, theme::ACCENT_AMBER()),
                        );
                    }
                } else {
                    if slot != from {
                        let node = st.grade.nodes.remove(from);
                        st.grade.nodes.insert(slot, node);
                        st.selected = slot;
                    }
                    st.drag_node = None;
                }
            } else if !ui.input(|i| i.pointer.any_down()) {
                st.drag_node = None;
            }
        }

        if let Some((what, i)) = action {
            match what {
                "toggle" => st.grade.nodes[i].enabled = !st.grade.nodes[i].enabled,
                "dup" => {
                    if let Some(ni) = st.grade.duplicate(i) {
                        st.selected = ni;
                    }
                }
                "reset" => {
                    let id = st.grade.nodes[i].id;
                    let label = st.grade.nodes[i].label.clone();
                    st.grade.nodes[i] = ColorNode::new(id);
                    st.grade.nodes[i].label = label;
                }
                "delete" if st.grade.nodes.len() > 1 => {
                    st.grade.nodes.remove(i);
                    st.selected = st.selected.min(st.grade.nodes.len() - 1);
                }
                _ => {}
            }
        }
    });
    ui.label(egui::RichText::new(i18n.t("col_nodes_hint")).small().color(theme::TEXT_MUTED()));
}

/// Palette tabs + controls for the selected node.
pub fn palettes(
    ui: &mut egui::Ui,
    st: &mut ColorState,
    vp: &mut crate::viewport3d::ViewportSettings,
    i18n: &I18n,
) -> ColorUiAction {
    let mut action = ColorUiAction::None;
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        for (p, icon, key) in [
            (Palette::Primaries, Icon::Tune, "col_pal_primaries"),
            (Palette::Curves, Icon::Animation, "col_pal_curves"),
            (Palette::Qualifier, Icon::Key, "col_pal_qualifier"),
            (Palette::Lut, Icon::Image, "col_pal_lut"),
            (Palette::Effects, Icon::AutoAwesome, "col_pal_effects"),
            (Palette::Video, Icon::Movie, "col_pal_video"),
        ] {
            if ui.add(icons::toggle_button(&ctx, st.palette == p, icon, &i18n.t(key))).clicked() {
                st.palette = p;
            }
        }
        ui.separator();
        ui.label(i18n.t("col_preset_name"));
        ui.add(egui::TextEdit::singleline(&mut st.preset_name).desired_width(110.0));
        if ui.add(icons::small_button(&ctx, Icon::Save, &i18n.t("col_preset_save"))).clicked() {
            action = ColorUiAction::SavePreset;
        }
        if !st.presets.is_empty() {
            egui::ComboBox::from_id_salt("col_presets")
                .selected_text(i18n.t("col_preset_load"))
                .show_ui(ui, |ui| {
                    for p in &st.presets {
                        let name = p
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .trim_end_matches(".sofgrade.json")
                            .to_string();
                        if ui.selectable_label(false, name).clicked() {
                            action = ColorUiAction::LoadPreset(p.clone());
                        }
                    }
                });
        }
    });
    ui.separator();

    if st.palette == Palette::Video {
        video_fx_panel(ui, vp, i18n);
        return action;
    }

    let sel = st.selected.min(st.grade.nodes.len().saturating_sub(1));
    st.selected = sel;
    let Some(node) = st.grade.nodes.get_mut(sel) else {
        return action;
    };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("{} {:02}", i18n.t("col_node"), sel + 1)).strong().color(theme::ACCENT_AMBER()));
        ui.add(egui::TextEdit::singleline(&mut node.label).hint_text(i18n.t("col_node_label")).desired_width(130.0));
        ui.checkbox(&mut node.enabled, i18n.t("col_node_on"));
        ui.add(egui::Slider::new(&mut node.opacity, 0.0..=1.0).text(i18n.t("col_node_key_out")));
    });
    ui.add_space(4.0);

    match st.palette {
        Palette::Primaries => {
            let p = &mut node.primaries;
            ui.horizontal(|ui| {
                color_wheel(ui, "lift", &i18n.t("col_lift"), &mut p.lift, 0.5);
                color_wheel(ui, "gamma", &i18n.t("col_gamma"), &mut p.gamma, 0.8);
                color_wheel(ui, "gain", &i18n.t("col_gain"), &mut p.gain, 1.0);
                color_wheel(ui, "offset", &i18n.t("col_offset"), &mut p.offset, 0.5);
            });
            ui.add_space(4.0);
            egui::Grid::new("col_prim_grid").num_columns(4).spacing([14.0, 4.0]).show(ui, |ui| {
                ui.label(i18n.t("col_exposure"));
                ui.add(egui::Slider::new(&mut p.exposure, -3.0..=3.0).suffix(" EV"));
                ui.label(i18n.t("col_contrast"));
                ui.add(egui::Slider::new(&mut p.contrast, 0.0..=2.0));
                ui.end_row();
                ui.label(i18n.t("col_pivot"));
                ui.add(egui::Slider::new(&mut p.pivot, 0.0..=1.0));
                ui.label(i18n.t("col_saturation"));
                ui.add(egui::Slider::new(&mut p.saturation, 0.0..=2.0));
                ui.end_row();
                ui.label(i18n.t("col_hue"));
                ui.add(egui::Slider::new(&mut p.hue, -180.0..=180.0).suffix("°"));
                ui.label(i18n.t("col_temperature"));
                ui.add(egui::Slider::new(&mut p.temperature, -1.0..=1.0));
                ui.end_row();
                ui.label(i18n.t("col_tint"));
                ui.add(egui::Slider::new(&mut p.tint, -1.0..=1.0));
                if ui.button(i18n.t("col_reset_primaries")).clicked() {
                    *p = Primaries::default();
                }
                ui.end_row();
            });
        }
        Palette::Curves => {
            ui.horizontal(|ui| {
                for (i, (k, col)) in [
                    ("col_curve_y", Color32::from_gray(220)),
                    ("col_curve_r", Color32::from_rgb(235, 90, 90)),
                    ("col_curve_g", Color32::from_rgb(90, 210, 110)),
                    ("col_curve_b", Color32::from_rgb(100, 140, 245)),
                ]
                .into_iter()
                .enumerate()
                {
                    if ui
                        .selectable_label(st.curve_channel == i, egui::RichText::new(i18n.t(k)).color(col).strong())
                        .clicked()
                    {
                        st.curve_channel = i;
                    }
                }
                if ui.button(i18n.t("col_curve_reset")).clicked() {
                    let pts = match st.curve_channel {
                        1 => &mut node.curves.red,
                        2 => &mut node.curves.green,
                        3 => &mut node.curves.blue,
                        _ => &mut node.curves.master,
                    };
                    *pts = identity_curve();
                }
            });
            let (pts, col) = match st.curve_channel {
                1 => (&mut node.curves.red, Color32::from_rgb(235, 90, 90)),
                2 => (&mut node.curves.green, Color32::from_rgb(90, 210, 110)),
                3 => (&mut node.curves.blue, Color32::from_rgb(100, 140, 245)),
                _ => (&mut node.curves.master, Color32::from_gray(220)),
            };
            curve_editor(ui, pts, col);
            ui.label(egui::RichText::new(i18n.t("col_curve_hint")).small().color(theme::TEXT_MUTED()));
        }
        Palette::Qualifier => {
            let q = &mut node.qualifier;
            ui.horizontal(|ui| {
                ui.checkbox(&mut q.enabled, i18n.t("col_q_enable"));
                ui.checkbox(&mut q.invert, i18n.t("col_q_invert"));
                ui.checkbox(&mut q.highlight, i18n.t("col_q_highlight"))
                    .on_hover_text(i18n.t("col_q_highlight_tip"));
            });
            // Hue strip with the selected band.
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(360.0), 14.0), Sense::hover());
            let painter = ui.painter_at(r);
            let segs = 60;
            for i in 0..segs {
                let x0 = r.left() + r.width() * i as f32 / segs as f32;
                let x1 = r.left() + r.width() * (i + 1) as f32 / segs as f32;
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, r.top()), Pos2::new(x1, r.bottom())),
                    0.0,
                    to_c32(hsv_to_rgb(i as f32 / segs as f32, 0.8, 0.9)),
                );
            }
            let cx = r.left() + r.width() * (q.hue_center.rem_euclid(360.0) / 360.0);
            let w = r.width() * (q.hue_width / 360.0);
            painter.rect_stroke(
                Rect::from_min_max(Pos2::new(cx - w, r.top()), Pos2::new(cx + w, r.bottom())),
                0.0,
                Stroke::new(2.0_f32, Color32::WHITE),
            );
            egui::Grid::new("col_q_grid").num_columns(4).spacing([14.0, 4.0]).show(ui, |ui| {
                ui.label(i18n.t("col_q_hue"));
                ui.add(egui::Slider::new(&mut q.hue_center, 0.0..=360.0).suffix("°"));
                ui.label(i18n.t("col_q_width"));
                ui.add(egui::Slider::new(&mut q.hue_width, 1.0..=180.0).suffix("°"));
                ui.end_row();
                ui.label(i18n.t("col_q_sat"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut q.sat_low).speed(0.005).range(0.0..=1.0));
                    ui.add(egui::DragValue::new(&mut q.sat_high).speed(0.005).range(0.0..=1.0));
                });
                ui.label(i18n.t("col_q_lum"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut q.lum_low).speed(0.005).range(0.0..=1.0));
                    ui.add(egui::DragValue::new(&mut q.lum_high).speed(0.005).range(0.0..=1.0));
                });
                ui.end_row();
                ui.label(i18n.t("col_q_soft"));
                ui.add(egui::Slider::new(&mut q.softness, 0.0..=0.5));
                ui.end_row();
            });
            ui.label(egui::RichText::new(i18n.t("col_q_hint")).small().color(theme::TEXT_MUTED()));
        }
        Palette::Lut => {
            ui.horizontal(|ui| {
                let cur = node
                    .lut_path
                    .as_deref()
                    .and_then(|p| Path::new(p).file_name())
                    .and_then(|s| s.to_str())
                    .unwrap_or("—")
                    .to_string();
                ui.label(format!("{}: {cur}", i18n.t("col_lut_current")));
                if ui.add(icons::small_button(&ctx, Icon::FolderOpen, &i18n.t("col_lut_browse"))).clicked() {
                    action = ColorUiAction::BrowseLut;
                }
                if node.lut_path.is_some() && ui.button(i18n.t("col_lut_clear")).clicked() {
                    node.lut_path = None;
                }
            });
            ui.add(egui::Slider::new(&mut node.lut_strength, 0.0..=1.0).text(i18n.t("col_lut_strength")));
            for e in &st.lut_errors {
                ui.colored_label(Color32::LIGHT_RED, e);
            }
            ui.label(egui::RichText::new(i18n.t("col_lut_hint")).small().color(theme::TEXT_MUTED()));
        }
        Palette::Video => {}
        Palette::Effects => {
            let fx = &mut node.fx;
            egui::Grid::new("col_fx_grid").num_columns(4).spacing([14.0, 4.0]).show(ui, |ui| {
                ui.label(i18n.t("col_fx_glow"));
                ui.add(egui::Slider::new(&mut fx.glow, 0.0..=2.0));
                ui.label(i18n.t("col_fx_glow_thr"));
                ui.add(egui::Slider::new(&mut fx.glow_threshold, 0.0..=1.0));
                ui.end_row();
                ui.label(i18n.t("col_fx_sharpen"));
                ui.add(egui::Slider::new(&mut fx.sharpen, 0.0..=2.0));
                ui.label(i18n.t("col_fx_grain"));
                ui.add(egui::Slider::new(&mut fx.grain, 0.0..=0.5));
                ui.end_row();
                ui.label(i18n.t("col_fx_vignette"));
                ui.add(egui::Slider::new(&mut fx.vignette, 0.0..=1.0));
                ui.label(i18n.t("col_fx_vignette_soft"));
                ui.add(egui::Slider::new(&mut fx.vignette_softness, 0.05..=1.0));
                ui.end_row();
            });
            ui.label(egui::RichText::new(i18n.t("col_fx_hint")).small().color(theme::TEXT_MUTED()));
        }
    }
    action
}

/// Whole-frame video effects (formerly in the Editor): exposure/contrast/saturation/
/// temperature, bloom, vignette, grain, chromatic aberration, letterbox and fades.
/// Applied before the node grade, only on the Color page and in Export.
pub fn video_fx_panel(ui: &mut egui::Ui, vp: &mut crate::viewport3d::ViewportSettings, i18n: &I18n) {
    use crate::viewport3d::VideoPostFx;
    ui.horizontal(|ui| {
        ui.checkbox(&mut vp.use_post_fx, i18n.t("fx_enable"));
        if ui.small_button(i18n.t("fx_reset")).clicked() {
            vp.post_fx = VideoPostFx::default();
            vp.use_post_fx = false;
        }
        ui.separator();
        ui.label(egui::RichText::new(i18n.t("fx_presets")).small().color(theme::TEXT_MUTED()));
        let presets = [
            ("fx_preset_cinematic", VideoPostFx {
                exposure: 0.08, contrast: 1.18, saturation: 1.08, temperature: 0.14, bloom: 0.28,
                vignette: 0.48, grain: 0.12, chromatic_aberration: 0.15, letterbox: 0.55,
                fade_in_frames: 12, fade_out_frames: 15,
            }),
            ("fx_preset_neon", VideoPostFx {
                exposure: 0.15, contrast: 1.28, saturation: 1.42, temperature: -0.25, bloom: 0.65,
                vignette: 0.42, grain: 0.06, chromatic_aberration: 0.45, letterbox: 0.35,
                fade_in_frames: 0, fade_out_frames: 0,
            }),
            ("fx_preset_noir", VideoPostFx {
                exposure: -0.05, contrast: 1.45, saturation: 0.08, temperature: -0.10, bloom: 0.18,
                vignette: 0.70, grain: 0.38, chromatic_aberration: 0.0, letterbox: 0.65,
                fade_in_frames: 18, fade_out_frames: 24,
            }),
        ];
        for (key, fx) in presets {
            if ui.button(i18n.t(key)).clicked() {
                vp.use_post_fx = true;
                vp.post_fx = fx;
            }
        }
    });
    let fx = &mut vp.post_fx;
    let mut changed = false;
    egui::Grid::new("col_video_grid").num_columns(4).spacing([14.0, 4.0]).show(ui, |ui| {
        let rows: [(&str, &mut f32, std::ops::RangeInclusive<f32>); 9] = [
            ("fx_exposure", &mut fx.exposure, -2.0..=2.0),
            ("fx_contrast", &mut fx.contrast, 0.4..=2.0),
            ("fx_saturation", &mut fx.saturation, 0.0..=2.0),
            ("fx_temperature", &mut fx.temperature, -1.0..=1.0),
            ("fx_bloom", &mut fx.bloom, 0.0..=1.0),
            ("fx_vignette", &mut fx.vignette, 0.0..=1.0),
            ("fx_grain", &mut fx.grain, 0.0..=1.0),
            ("fx_ca", &mut fx.chromatic_aberration, 0.0..=1.0),
            ("fx_letterbox", &mut fx.letterbox, 0.0..=1.0),
        ];
        for (i, (key, val, range)) in rows.into_iter().enumerate() {
            ui.label(i18n.t(key));
            if ui.add(egui::Slider::new(val, range).max_decimals(2)).changed() {
                changed = true;
            }
            if i % 2 == 1 {
                ui.end_row();
            }
        }
        ui.end_row();
        ui.label(i18n.t("fx_fade_in"));
        if ui.add(egui::DragValue::new(&mut fx.fade_in_frames).range(0..=240)).changed() {
            changed = true;
        }
        ui.label(i18n.t("fx_fade_out"));
        if ui.add(egui::DragValue::new(&mut fx.fade_out_frames).range(0..=240)).changed() {
            changed = true;
        }
        ui.end_row();
    });
    if changed {
        vp.use_post_fx = true;
    }
    ui.label(egui::RichText::new(i18n.t("col_video_hint")).small().color(theme::TEXT_MUTED()));
}

