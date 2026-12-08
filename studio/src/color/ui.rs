//! Color page widgets: serial node graph (right side panel), node inspector,
//! Lift/Gamma/Gain/Offset wheels, custom curves, HSL qualifier, LUT and
//! spatial / whole-frame effects palettes (bottom panel).
//!
//! Canvas chrome (backgrounds, grids, node fills, wires, labels) comes from
//! theme tokens; only the colours being graded (hue ring, swatches, curve
//! channels) are computed from data.

use super::*;
use crate::i18n::I18n;
use crate::icons::{self, Icon};
use crate::theme::{self, radius, size, space};
use crate::ui_kit::{self, Btn, BtnSize, Section, Tab, Tone};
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

/// Graded pixel value (0..1 sRGB) to a paint colour. Data, not UI chrome.
fn to_c32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

/// Curve channel colour: luma uses the text colour, R/G/B the axis colours.
fn curve_color(channel: usize) -> Color32 {
    match channel {
        1 => theme::axis_color(0),
        2 => theme::axis_color(1),
        3 => theme::axis_color(2),
        _ => theme::TEXT_PRIMARY(),
    }
}

/// Number of equal columns (at most `n`) that fit side-panel-wide groups.
fn col_count(ui: &egui::Ui, n: usize) -> usize {
    let w = ui.available_width() + space::XL;
    ((w / (size::SIDE_PANEL_MIN + space::XL)).floor() as usize).clamp(1, n.max(1))
}

// ── Wheels and curves ────────────────────────────────────────────────────────

/// DaVinci-style color wheel: drag the puck to tint, slider below for master.
/// Double-click resets the puck. Returns true when changed.
pub fn color_wheel(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    reset_tip: &str,
    wheel: &mut Wheel,
    master_range: f32,
    diameter: f32,
) -> bool {
    let mut changed = false;
    ui.push_id(id, |ui| {
        ui.vertical(|ui| {
            ui.set_width(diameter);
            ui.allocate_ui_with_layout(
                Vec2::new(diameter, size::CONTROL_SM),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(theme::strong(label));
                    if !wheel.is_neutral() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_kit::icon_button_sm(ui, Icon::RestartAlt, reset_tip).clicked() {
                                *wheel = Wheel::default();
                                changed = true;
                            }
                        });
                    }
                },
            );
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
            let center = rect.center();
            let ring_w = space::XS;
            let radius = diameter * 0.5 - ring_w;
            let inner = radius - ring_w * 0.75;
            let painter = ui.painter_at(rect);
            // Hue ring (the colours being graded).
            let segs = 72;
            for i in 0..segs {
                let a0 = i as f32 / segs as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / segs as f32 * std::f32::consts::TAU;
                let col = to_c32(hsv_to_rgb(i as f32 / segs as f32, 0.75, 0.85));
                // Screen y is down; wheel y is up.
                let p0 = center + Vec2::new(a0.cos(), -a0.sin()) * radius;
                let p1 = center + Vec2::new(a1.cos(), -a1.sin()) * radius;
                painter.line_segment([p0, p1], Stroke::new(ring_w, col));
            }
            painter.circle_filled(center, inner, theme::BG_INPUT());
            let grid = Stroke::new(1.0_f32, theme::GRID_LINE());
            let arm = radius - space::SM;
            painter.line_segment([center - Vec2::new(arm, 0.0), center + Vec2::new(arm, 0.0)], grid);
            painter.line_segment([center - Vec2::new(0.0, arm), center + Vec2::new(0.0, arm)], grid);
            if resp.dragged() || resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    // Fine control: hold Shift for 1/4 speed when dragging.
                    let fine = ui.input(|i| i.modifiers.shift);
                    if resp.dragged() && fine {
                        let d = resp.drag_delta() / inner * 0.25;
                        wheel.puck[0] += d.x;
                        wheel.puck[1] -= d.y;
                    } else {
                        let v = (p - center) / inner;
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
            let pp = center + Vec2::new(wheel.puck[0], -wheel.puck[1]) * inner;
            let tint = wheel.chroma();
            let puck_r = space::XS + 1.0;
            painter.circle_filled(pp, puck_r, to_c32([0.5 + tint[0], 0.5 + tint[1], 0.5 + tint[2]]));
            painter.circle_stroke(pp, puck_r + 0.5, Stroke::new(1.5_f32, theme::TEXT_PRIMARY()));
            let value_w = ui.spacing().interact_size.x + ui.spacing().item_spacing.x;
            ui.spacing_mut().slider_width = (diameter - value_w).max(size::CONTROL);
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
        });
    });
    changed
}

/// Custom curve editor (square, `side` points). Click empty space to add a
/// point, drag to move, right-click a point to delete it (endpoints stay).
pub fn curve_editor(ui: &mut egui::Ui, points: &mut Vec<[f32; 2]>, color: Color32, side: f32) -> bool {
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, radius::SM, theme::BG_INPUT());
    let grid = Stroke::new(1.0_f32, theme::GRID_LINE());
    for i in 1..4 {
        let t = i as f32 / 4.0;
        let x = rect.left() + rect.width() * t;
        let y = rect.bottom() - rect.height() * t;
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], grid);
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], grid);
    }
    painter.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0_f32, theme::TEXT_FAINT()));
    let to_screen = |p: [f32; 2]| Pos2::new(rect.left() + p[0] * rect.width(), rect.bottom() - p[1] * rect.height());
    let from_screen = |p: Pos2| {
        [
            ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
            ((rect.bottom() - p.y) / rect.height()).clamp(0.0, 1.0),
        ]
    };
    let hit_r = space::SM;
    let drag_id = resp.id.with("drag_pt");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    let hit = |pos: Pos2, pts: &[[f32; 2]]| -> Option<usize> { pts.iter().position(|p| to_screen(*p).distance(pos) < hit_r) };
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
    let pt_r = space::XS;
    for p in points.iter() {
        painter.circle_filled(to_screen(*p), pt_r, color);
        painter.circle_stroke(to_screen(*p), pt_r + 0.5, Stroke::new(1.0_f32, theme::BG_INPUT()));
    }
    changed
}

// ── Node graph (right side panel) ────────────────────────────────────────────

/// Right side panel: header with "add node", the vertical serial node graph,
/// the selected node's inspector and help text.
pub fn node_panel(ui: &mut egui::Ui, st: &mut ColorState, i18n: &I18n) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        ui.set_min_height(size::CONTROL);
        ui.add(icons::image(&ctx, Icon::Layers, size::ICON, theme::TEXT_MUTED()));
        ui.label(theme::heading(i18n.t("col_nodes")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tip = format!("{}  ·  {}", i18n.t("col_add_node"), i18n.t("col_add_node_tip"));
            if ui_kit::icon_button(ui, Icon::Add, &tip).clicked() {
                st.selected = st.grade.add_node_after(Some(st.selected));
            }
        });
    });
    ui.add_space(space::XS);
    egui::ScrollArea::vertical()
        .id_salt("col_node_panel_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            node_graph(ui, st, i18n);
            ui.add_space(space::XS);
            ui_kit::hint(ui, i18n.t("col_nodes_hint"));
            ui.add_space(space::SM);
            node_inspector(ui, st, i18n);
            ui.add_space(space::SM);
            ui_kit::hint(ui, i18n.t("col_page_hint"));
        });
}

/// Label / enabled / key output of the selected node.
fn node_inspector(ui: &mut egui::Ui, st: &mut ColorState, i18n: &I18n) {
    let sel = st.selected.min(st.grade.nodes.len().saturating_sub(1));
    st.selected = sel;
    let Some(node) = st.grade.nodes.get_mut(sel) else {
        return;
    };
    let title = format!("{} {:02}", i18n.t("col_node"), sel + 1);
    Section::new("col_node_inspector", &title).icon(Icon::Tune).show(ui, |ui| {
        ui_kit::property_row(ui, &i18n.t("col_node_label"), |ui| {
            let w = ui.available_width();
            ui.add(egui::TextEdit::singleline(&mut node.label).hint_text(i18n.t("col_node_label")).desired_width(w));
        });
        ui_kit::prop_toggle(ui, &i18n.t("col_node_on"), &mut node.enabled);
        ui_kit::prop_slider(ui, &i18n.t("col_node_key_out"), &mut node.opacity, 0.0..=1.0);
    });
}

#[derive(Clone, Copy)]
enum NodeMenu {
    Toggle,
    Duplicate,
    Reset,
    Delete,
}

/// Vertical serial node graph (IN → 01 → 02 → … → OUT).
pub fn node_graph(ui: &mut egui::Ui, st: &mut ColorState, i18n: &I18n) {
    let ctx = ui.ctx().clone();
    let n = st.grade.nodes.len();
    let pad = space::SM;
    let io_h = size::CONTROL_SM;
    let io_w = size::THUMB * 0.5;
    let node_h = size::CONTROL * 1.75;
    let gap = space::XL;
    let first_top = pad + io_h + gap;
    let total_h = first_top + n as f32 * (node_h + gap) + io_h + pad;
    let (rect, _bg) = ui.allocate_exact_size(Vec2::new(ui.available_width(), total_h), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, radius::MD, theme::TRACK_BG());
    let cx = rect.center().x;
    let node_w = rect.width() - pad * 2.0;
    let wire = Stroke::new(space::XXS, theme::TEXT_MUTED());
    let pill = |r: Rect, text: String| {
        painter.rect_filled(r, radius::PILL, theme::BG_WIDGET());
        painter.text(r.center(), egui::Align2::CENTER_CENTER, text, theme::font_compact(), theme::TEXT_MUTED());
    };

    let src_r = Rect::from_min_size(Pos2::new(cx - io_w * 0.5, rect.top() + pad), Vec2::new(io_w, io_h));
    pill(src_r, i18n.t("col_src"));
    let mut prev_out = src_r.center_bottom();
    let mut node_rects = Vec::with_capacity(n);
    for i in 0..n {
        let top = rect.top() + first_top + i as f32 * (node_h + gap);
        let r = Rect::from_min_size(Pos2::new(rect.left() + pad, top), Vec2::new(node_w, node_h));
        node_rects.push(r);
        painter.line_segment([prev_out, r.center_top()], wire);
        prev_out = r.center_bottom();
    }
    let out_r = Rect::from_min_size(Pos2::new(cx - io_w * 0.5, prev_out.y + gap), Vec2::new(io_w, io_h));
    painter.line_segment([prev_out, out_r.center_top()], wire);
    pill(out_r, i18n.t("col_out"));

    let mut action: Option<(NodeMenu, usize)> = None;
    for (i, r) in node_rects.iter().enumerate() {
        let id = ui.id().with(("col_node", st.grade.nodes[i].id));
        let resp = ui.interact(*r, id, Sense::click_and_drag());
        let node = &st.grade.nodes[i];
        let selected = st.selected == i;
        let active = node.enabled && st.grade.enabled;
        let fill = if !active {
            theme::BG_CARD()
        } else if selected {
            theme::mix(theme::BG_WIDGET(), theme::ACCENT(), 0.18)
        } else if resp.hovered() {
            theme::BG_WIDGET_HOVER()
        } else {
            theme::BG_WIDGET()
        };
        painter.rect_filled(*r, radius::MD, fill);
        let stroke = if selected {
            Stroke::new(2.0_f32, theme::ACCENT())
        } else {
            Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
        };
        painter.rect_stroke(*r, radius::MD, stroke);
        painter.circle_filled(r.center_top(), space::XS, theme::TEXT_MUTED());
        painter.circle_filled(r.center_bottom(), space::XS, theme::TEXT_MUTED());
        painter.text(
            r.left_top() + Vec2::new(space::SM, space::SM),
            egui::Align2::LEFT_TOP,
            node.display_label(i),
            theme::font_strong_compact(),
            if node.enabled { theme::TEXT_PRIMARY() } else { theme::TEXT_FAINT() },
        );
        // Tiny swatches showing what the node does to mid-gray, a skin tone and a shadow blue.
        let probe = |c: [f32; 3]| eval_node(&NodeEval { node, lut: None }, c);
        for (k, c) in [[0.5, 0.5, 0.5], [0.8, 0.55, 0.45], [0.2, 0.3, 0.5]].into_iter().enumerate() {
            let sw = Rect::from_min_size(
                r.left_bottom() + Vec2::new(space::SM + k as f32 * (size::ICON + space::XS), -space::SM - space::MD),
                Vec2::new(size::ICON, space::MD),
            );
            painter.rect_filled(sw, radius::SM, to_c32(probe(c)));
        }
        // What the node carries besides primaries: LUT, qualifier, spatial effects.
        let mut badges: Vec<(Icon, String)> = Vec::new();
        if node.lut_path.is_some() {
            badges.push((Icon::Image, i18n.t("col_pal_lut")));
        }
        if node.qualifier.enabled {
            badges.push((Icon::Key, i18n.t("col_pal_qualifier")));
        }
        if node.fx != SpatialFx::default() && (node.fx.glow + node.fx.sharpen + node.fx.vignette + node.fx.grain) > 0.0 {
            badges.push((Icon::AutoAwesome, i18n.t("col_pal_effects")));
        }
        let mut bx = r.right() - space::SM;
        for (icon, _) in &badges {
            let br = Rect::from_center_size(Pos2::new(bx - size::ICON * 0.5, r.center().y), Vec2::splat(size::ICON));
            icons::image(&ctx, *icon, size::ICON, theme::ACCENT()).paint_at(ui, br);
            bx -= size::ICON + space::XS;
        }
        let resp = if badges.is_empty() {
            resp
        } else {
            let names: Vec<String> = badges.into_iter().map(|(_, s)| s).collect();
            resp.on_hover_text(names.join("  ·  "))
        };
        if resp.clicked() || resp.drag_started() {
            st.selected = i;
        }
        if resp.drag_started() {
            st.drag_node = Some(i);
        }
        resp.context_menu(|ui| {
            let (icon, key) = if node.enabled {
                (Icon::VisibilityOff, "col_node_disable")
            } else {
                (Icon::Visibility, "col_node_enable")
            };
            let items = [
                (NodeMenu::Toggle, icon, key, true),
                (NodeMenu::Duplicate, Icon::ContentCopy, "col_node_duplicate", true),
                (NodeMenu::Reset, Icon::RestartAlt, "col_node_reset", true),
                (NodeMenu::Delete, Icon::Delete, "col_node_delete", n > 1),
            ];
            for (what, icon, key, enabled) in items {
                if ui.add_enabled(enabled, Btn::ghost(i18n.t(key)).icon(icon).fill_width()).clicked() {
                    action = Some((what, i));
                    ui.close_menu();
                }
            }
        });
    }

    // Drag a node up/down to reorder it in the serial chain.
    if let Some(from) = st.drag_node {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let slot_top = rect.top() + first_top - gap * 0.5;
            let slot = ((pos.y - slot_top) / (node_h + gap)).floor().clamp(0.0, (n - 1) as f32) as usize;
            if ui.input(|i| i.pointer.any_down()) {
                if slot != from {
                    let y = slot_top + slot as f32 * (node_h + gap);
                    painter.line_segment(
                        [Pos2::new(rect.left() + pad, y), Pos2::new(rect.right() - pad, y)],
                        Stroke::new(2.0_f32, theme::ACCENT()),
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
            NodeMenu::Toggle => st.grade.nodes[i].enabled = !st.grade.nodes[i].enabled,
            NodeMenu::Duplicate => {
                if let Some(ni) = st.grade.duplicate(i) {
                    st.selected = ni;
                }
            }
            NodeMenu::Reset => {
                let id = st.grade.nodes[i].id;
                let label = st.grade.nodes[i].label.clone();
                st.grade.nodes[i] = ColorNode::new(id);
                st.grade.nodes[i].label = label;
            }
            NodeMenu::Delete => {
                if st.grade.nodes.len() > 1 {
                    st.grade.nodes.remove(i);
                    st.selected = st.selected.min(st.grade.nodes.len() - 1);
                }
            }
        }
    }
}

// ── Palettes (bottom panel) ──────────────────────────────────────────────────

/// Reset tooltip key of the palette's toolbar reset button (None: no reset).
fn reset_key(p: Palette) -> Option<&'static str> {
    match p {
        Palette::Primaries => Some("col_reset_primaries"),
        Palette::Curves => Some("col_curve_reset"),
        Palette::Video => Some("fx_reset"),
        _ => None,
    }
}

fn reset_palette(st: &mut ColorState, vp: &mut crate::viewport3d::ViewportSettings) {
    if st.palette == Palette::Video {
        vp.post_fx = crate::viewport3d::VideoPostFx::default();
        vp.use_post_fx = false;
        return;
    }
    let channel = st.curve_channel;
    let Some(node) = st.grade.nodes.get_mut(st.selected) else {
        return;
    };
    match st.palette {
        Palette::Primaries => node.primaries = Primaries::default(),
        Palette::Curves => {
            let pts = match channel {
                1 => &mut node.curves.red,
                2 => &mut node.curves.green,
                3 => &mut node.curves.blue,
                _ => &mut node.curves.master,
            };
            *pts = identity_curve();
        }
        _ => {}
    }
}

/// Palette toolbar: palette tabs on the left; reset and grade presets on the right.
fn palette_toolbar(
    ui: &mut egui::Ui,
    st: &mut ColorState,
    vp: &mut crate::viewport3d::ViewportSettings,
    i18n: &I18n,
) -> ColorUiAction {
    let mut action = ColorUiAction::None;
    let tabs: Vec<Tab<Palette>> = [
        (Palette::Primaries, Icon::Tune, "col_pal_primaries"),
        (Palette::Curves, Icon::Animation, "col_pal_curves"),
        (Palette::Qualifier, Icon::Key, "col_pal_qualifier"),
        (Palette::Lut, Icon::Image, "col_pal_lut"),
        (Palette::Effects, Icon::AutoAwesome, "col_pal_effects"),
        (Palette::Video, Icon::Movie, "col_pal_video"),
    ]
    .into_iter()
    .map(|(p, icon, key)| Tab::new(p, icon, i18n.t(key)))
    .collect();

    ui_kit::toolbar(ui, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Grade presets (rightmost): load menu, save, name.
            let load_tip = i18n.t("col_preset_load");
            let load = ui.add_enabled_ui(!st.presets.is_empty(), |ui| ui_kit::icon_button(ui, Icon::FolderOpen, &load_tip)).inner;
            let popup_id = ui.make_persistent_id("col_preset_menu");
            if load.clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup_id));
            }
            egui::popup::popup_below_widget(ui, popup_id, &load, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(size::INPUT_W * 0.75);
                for p in &st.presets {
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .trim_end_matches(".sofgrade.json")
                        .to_string();
                    if ui.add(Btn::ghost(name).fill_width()).clicked() {
                        action = ColorUiAction::LoadPreset(p.clone());
                    }
                }
            });
            if ui_kit::icon_button(ui, Icon::Save, &i18n.t("col_preset_save")).clicked() {
                action = ColorUiAction::SavePreset;
            }
            ui.add(
                egui::TextEdit::singleline(&mut st.preset_name)
                    .hint_text(i18n.t("col_preset_name_hint"))
                    .desired_width(size::INPUT_W * 0.5),
            )
            .on_hover_text(i18n.t("col_preset_name"));
            if let Some(key) = reset_key(st.palette) {
                ui_kit::toolbar_divider(ui);
                if ui_kit::icon_button(ui, Icon::RestartAlt, &i18n.t(key)).clicked() {
                    reset_palette(st, vp);
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if let Some(p) = ui_kit::compact_tabs(ui, "col_palettes", Some(st.palette), &tabs) {
                    st.palette = p;
                }
            });
        });
    });
    action
}

/// Palette toolbar + the controls of the current palette in a scroll area.
pub fn palettes(
    ui: &mut egui::Ui,
    st: &mut ColorState,
    vp: &mut crate::viewport3d::ViewportSettings,
    i18n: &I18n,
) -> ColorUiAction {
    let action = palette_toolbar(ui, st, vp, i18n);
    ui_kit::divider(ui);
    let mut body_action = ColorUiAction::None;
    let body_h = ui.available_height();
    egui::ScrollArea::vertical()
        .id_salt("col_palettes")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::none().inner_margin(egui::Margin::same(space::MD)).show(ui, |ui| {
                body_action = palette_body(ui, st, vp, i18n, body_h - space::MD * 2.0);
            });
        });
    match action {
        ColorUiAction::None => body_action,
        a => a,
    }
}

fn palette_body(
    ui: &mut egui::Ui,
    st: &mut ColorState,
    vp: &mut crate::viewport3d::ViewportSettings,
    i18n: &I18n,
    body_h: f32,
) -> ColorUiAction {
    let mut action = ColorUiAction::None;
    if st.palette == Palette::Video {
        video_fx_panel(ui, vp, i18n);
        return action;
    }

    let sel = st.selected.min(st.grade.nodes.len().saturating_sub(1));
    st.selected = sel;
    let Some(node) = st.grade.nodes.get_mut(sel) else {
        return action;
    };

    match st.palette {
        Palette::Primaries => primaries_palette(ui, &mut node.primaries, i18n, body_h),
        Palette::Curves => {
            let avail_w = ui.available_width();
            let side_w = (avail_w * 0.36).clamp(size::SIDE_PANEL_MIN, size::SIDE_PANEL);
            let side = (body_h.max(size::THUMB)).min(avail_w - side_w - space::XL).max(size::THUMB);
            ui.horizontal_top(|ui| {
                let (pts, col) = match st.curve_channel {
                    1 => (&mut node.curves.red, curve_color(1)),
                    2 => (&mut node.curves.green, curve_color(2)),
                    3 => (&mut node.curves.blue, curve_color(3)),
                    _ => (&mut node.curves.master, curve_color(0)),
                };
                curve_editor(ui, pts, col, side);
                ui.add_space(space::XL);
                ui.allocate_ui_with_layout(Vec2::new(side_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    let tabs: Vec<Tab<usize>> = ["col_curve_y", "col_curve_r", "col_curve_g", "col_curve_b"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, k)| Tab::new(i, Icon::Circle, i18n.t(k)))
                        .collect();
                    if let Some(c) = ui_kit::segmented(ui, st.curve_channel, &tabs) {
                        st.curve_channel = c;
                    }
                    // Colour cue under the segmented control for the active channel.
                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), space::XXS), Sense::hover());
                    let w = r.width() / 4.0;
                    let seg = Rect::from_min_size(
                        Pos2::new(r.left() + w * st.curve_channel as f32, r.top()),
                        Vec2::new(w, r.height()),
                    )
                    .shrink2(Vec2::new(space::MD, 0.0));
                    ui.painter().rect_filled(seg, radius::PILL, curve_color(st.curve_channel));
                    ui.add_space(space::SM);
                    ui_kit::hint(ui, i18n.t("col_curve_hint"));
                });
            });
        }
        Palette::Qualifier => qualifier_palette(ui, &mut node.qualifier, i18n),
        Palette::Lut => {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width().min(size::INPUT_W_WIDE), 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui_kit::property_row(ui, &i18n.t("col_lut_current"), |ui| {
                        let cur = node
                            .lut_path
                            .as_deref()
                            .and_then(|p| Path::new(p).file_name())
                            .and_then(|s| s.to_str())
                            .map(str::to_string);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if node.lut_path.is_some() && ui_kit::icon_button_sm(ui, Icon::Close, &i18n.t("col_lut_clear")).clicked() {
                                node.lut_path = None;
                            }
                            if ui_kit::icon_button_sm(ui, Icon::FolderOpen, &i18n.t("col_lut_browse")).clicked() {
                                action = ColorUiAction::BrowseLut;
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| match cur {
                                Some(name) => {
                                    ui.add(egui::Label::new(theme::strong(name)).truncate());
                                }
                                None => {
                                    ui.label(theme::muted(i18n.t("col_lut_none")));
                                }
                            });
                        });
                    });
                    ui_kit::prop_slider(ui, &i18n.t("col_lut_strength"), &mut node.lut_strength, 0.0..=1.0);
                    for e in &st.lut_errors {
                        ui.add_space(space::XS);
                        ui_kit::callout(ui, Tone::Danger, Icon::Error, e.clone());
                    }
                    ui.add_space(space::SM);
                    ui_kit::hint(ui, i18n.t("col_lut_hint"));
                },
            );
        }
        Palette::Video => {}
        Palette::Effects => {
            let fx = &mut node.fx;
            let cols = col_count(ui, 3);
            ui.columns(cols, |cs| {
                ui_kit::clip_columns(cs);
                Section::new("col_fx_glow_sec", &i18n.t("col_fx_glow")).show(&mut cs[0], |ui| {
                    ui_kit::prop_slider(ui, &i18n.t("col_fx_glow"), &mut fx.glow, 0.0..=2.0);
                    ui_kit::prop_slider(ui, &i18n.t("col_fx_glow_thr"), &mut fx.glow_threshold, 0.0..=1.0);
                });
                Section::new("col_fx_detail_sec", &i18n.t("col_grp_detail")).show(&mut cs[1 % cols], |ui| {
                    ui_kit::prop_slider(ui, &i18n.t("col_fx_sharpen"), &mut fx.sharpen, 0.0..=2.0);
                    ui_kit::prop_slider(ui, &i18n.t("col_fx_grain"), &mut fx.grain, 0.0..=0.5);
                });
                Section::new("col_fx_vignette_sec", &i18n.t("col_fx_vignette")).show(&mut cs[2 % cols], |ui| {
                    ui_kit::prop_slider(ui, &i18n.t("col_fx_vignette"), &mut fx.vignette, 0.0..=1.0);
                    ui_kit::prop_slider(ui, &i18n.t("col_fx_vignette_soft"), &mut fx.vignette_softness, 0.05..=1.0);
                });
            });
            ui.add_space(space::SM);
            ui_kit::hint(ui, i18n.t("col_fx_hint"));
        }
    }
    action
}

/// Wheels on the left, tone / colour property rows on the right.
fn primaries_palette(ui: &mut egui::Ui, p: &mut Primaries, i18n: &I18n, body_h: f32) {
    let avail_w = ui.available_width();
    let props_w = (avail_w * 0.36).clamp(size::SIDE_PANEL_MIN, size::SIDE_PANEL);
    let side_by_side = avail_w - props_w - space::XL >= size::THUMB * 3.0;
    let wheels_w = if side_by_side { avail_w - props_w - space::XL } else { avail_w };
    let gap = space::LG;
    // Wheel diameter: fit four in the width and the wheel + header + slider in the height.
    let chrome_h = size::CONTROL_SM * 2.0 + space::SM;
    let d = ((wheels_w - gap * 3.0) / 4.0)
        .min(body_h - chrome_h)
        .clamp(size::CONTROL * 2.5, size::THUMB * 1.25);
    let reset_tip = i18n.t("col_reset_wheel");

    let wheels = |ui: &mut egui::Ui, p: &mut Primaries| {
        ui.horizontal_top(|ui| {
            ui.add_space(((ui.available_width() - (d * 4.0 + gap * 3.0)) * 0.5).max(0.0));
            ui.spacing_mut().item_spacing.x = gap;
            color_wheel(ui, "lift", &i18n.t("col_lift"), &reset_tip, &mut p.lift, 0.5, d);
            color_wheel(ui, "gamma", &i18n.t("col_gamma"), &reset_tip, &mut p.gamma, 0.8, d);
            color_wheel(ui, "gain", &i18n.t("col_gain"), &reset_tip, &mut p.gain, 1.0, d);
            color_wheel(ui, "offset", &i18n.t("col_offset"), &reset_tip, &mut p.offset, 0.5, d);
        });
    };
    let props = |ui: &mut egui::Ui, p: &mut Primaries| {
        Section::new("col_prim_tone", &i18n.t("col_grp_tone")).show(ui, |ui| {
            ui_kit::prop_slider_suffix(ui, &i18n.t("col_exposure"), &mut p.exposure, -3.0..=3.0, " EV");
            ui_kit::prop_slider(ui, &i18n.t("col_contrast"), &mut p.contrast, 0.0..=2.0);
            ui_kit::prop_slider(ui, &i18n.t("col_pivot"), &mut p.pivot, 0.0..=1.0);
        });
        Section::new("col_prim_color", &i18n.t("col_grp_color")).show(ui, |ui| {
            ui_kit::prop_slider(ui, &i18n.t("col_saturation"), &mut p.saturation, 0.0..=2.0);
            ui_kit::prop_slider_suffix(ui, &i18n.t("col_hue"), &mut p.hue, -180.0..=180.0, "°");
            ui_kit::prop_slider(ui, &i18n.t("col_temperature"), &mut p.temperature, -1.0..=1.0);
            ui_kit::prop_slider(ui, &i18n.t("col_tint"), &mut p.tint, -1.0..=1.0);
        });
    };

    if side_by_side {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(wheels_w, 0.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                wheels(ui, p)
            });
            ui.add_space(space::XL);
            ui.allocate_ui_with_layout(Vec2::new(props_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(props_w);
                props(ui, p)
            });
        });
    } else {
        wheels(ui, p);
        ui.add_space(space::MD);
        props(ui, p);
    }
}

/// Key switches, hue band and saturation / luminance range in three groups.
fn qualifier_palette(ui: &mut egui::Ui, q: &mut Qualifier, i18n: &I18n) {
    let cols = col_count(ui, 3);
    ui.columns(cols, |cs| {
        ui_kit::clip_columns(cs);
        Section::new("col_q_key", &i18n.t("col_grp_key")).show(&mut cs[0], |ui| {
            ui_kit::prop_toggle(ui, &i18n.t("col_q_enable"), &mut q.enabled);
            ui_kit::prop_toggle(ui, &i18n.t("col_q_invert"), &mut q.invert);
            ui_kit::prop_toggle(ui, &i18n.t("col_q_highlight"), &mut q.highlight)
                .on_hover_text(i18n.t("col_q_highlight_tip"));
        });
        Section::new("col_q_hue_sec", &i18n.t("col_q_hue")).show(&mut cs[1 % cols], |ui| {
            // Hue strip with the selected band.
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), space::MD), Sense::hover());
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
                Stroke::new(2.0_f32, theme::TEXT_PRIMARY()),
            );
            ui.add_space(space::XS);
            ui_kit::prop_slider_suffix(ui, &i18n.t("col_q_hue"), &mut q.hue_center, 0.0..=360.0, "°");
            ui_kit::prop_slider_suffix(ui, &i18n.t("col_q_width"), &mut q.hue_width, 1.0..=180.0, "°");
        });
        Section::new("col_q_range", &i18n.t("col_grp_range")).show(&mut cs[2 % cols], |ui| {
            let pair = |ui: &mut egui::Ui, label: &str, lo: &mut f32, hi: &mut f32| {
                ui_kit::property_row(ui, label, |ui| {
                    let w = ((ui.available_width() - space::XS) * 0.5).max(size::CONTROL);
                    ui.spacing_mut().item_spacing.x = space::XS;
                    ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(lo).speed(0.005).range(0.0..=1.0));
                    ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(hi).speed(0.005).range(0.0..=1.0));
                });
            };
            pair(ui, &i18n.t("col_q_sat"), &mut q.sat_low, &mut q.sat_high);
            pair(ui, &i18n.t("col_q_lum"), &mut q.lum_low, &mut q.lum_high);
            ui_kit::prop_slider(ui, &i18n.t("col_q_soft"), &mut q.softness, 0.0..=0.5);
        });
    });
    ui.add_space(space::SM);
    ui_kit::hint(ui, i18n.t("col_q_hint"));
}

/// Whole-frame video effects (formerly in the Editor): exposure/contrast/saturation/
/// temperature, bloom, vignette, grain, chromatic aberration, letterbox and fades.
/// Applied before the node grade, only on the Color page and in Export.
pub fn video_fx_panel(ui: &mut egui::Ui, vp: &mut crate::viewport3d::ViewportSettings, i18n: &I18n) {
    use crate::viewport3d::VideoPostFx;
    ui.horizontal(|ui| {
        ui_kit::toggle(ui, &mut vp.use_post_fx);
        ui.label(i18n.t("fx_enable"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let presets = [
                ("fx_preset_noir", VideoPostFx {
                    exposure: -0.05, contrast: 1.45, saturation: 0.08, temperature: -0.10, bloom: 0.18,
                    vignette: 0.70, grain: 0.38, chromatic_aberration: 0.0, letterbox: 0.65,
                    fade_in_frames: 18, fade_out_frames: 24,
                }),
                ("fx_preset_neon", VideoPostFx {
                    exposure: 0.15, contrast: 1.28, saturation: 1.42, temperature: -0.25, bloom: 0.65,
                    vignette: 0.42, grain: 0.06, chromatic_aberration: 0.45, letterbox: 0.35,
                    fade_in_frames: 0, fade_out_frames: 0,
                }),
                ("fx_preset_cinematic", VideoPostFx {
                    exposure: 0.08, contrast: 1.18, saturation: 1.08, temperature: 0.14, bloom: 0.28,
                    vignette: 0.48, grain: 0.12, chromatic_aberration: 0.15, letterbox: 0.55,
                    fade_in_frames: 12, fade_out_frames: 15,
                }),
            ];
            // Right-to-left: listed in reverse so they read Cinematic, Neon, Noir.
            for (key, fx) in presets {
                if ui.add(Btn::secondary(i18n.t(key)).size(BtnSize::Sm)).clicked() {
                    vp.use_post_fx = true;
                    vp.post_fx = fx;
                }
            }
            ui.label(theme::caption(i18n.t("fx_presets")));
        });
    });
    ui.add_space(space::SM);
    let fx = &mut vp.post_fx;
    let changed = std::cell::Cell::new(false);
    let slider = |ui: &mut egui::Ui, key: &str, val: &mut f32, range: std::ops::RangeInclusive<f32>| {
        let r = ui_kit::property_row(ui, &i18n.t(key), |ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - ui.spacing().interact_size.x - space::SM).max(size::CONTROL);
            ui.add(egui::Slider::new(val, range).max_decimals(2))
        });
        if r.changed() {
            changed.set(true);
        }
    };
    let frames = |ui: &mut egui::Ui, key: &str, val: &mut i32| {
        let r = ui_kit::property_row(ui, &i18n.t(key), |ui| {
            let w = ui.available_width();
            ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(val).range(0..=240))
        });
        if r.changed() {
            changed.set(true);
        }
    };
    let cols = col_count(ui, 3);
    ui.columns(cols, |cs| {
        ui_kit::clip_columns(cs);
        Section::new("col_vfx_tone", &i18n.t("col_grp_tone")).show(&mut cs[0], |ui| {
            slider(ui, "fx_exposure", &mut fx.exposure, -2.0..=2.0);
            slider(ui, "fx_contrast", &mut fx.contrast, 0.4..=2.0);
            slider(ui, "fx_saturation", &mut fx.saturation, 0.0..=2.0);
            slider(ui, "fx_temperature", &mut fx.temperature, -1.0..=1.0);
        });
        Section::new("col_vfx_lens", &i18n.t("col_grp_lens")).show(&mut cs[1 % cols], |ui| {
            slider(ui, "fx_bloom", &mut fx.bloom, 0.0..=1.0);
            slider(ui, "fx_vignette", &mut fx.vignette, 0.0..=1.0);
            slider(ui, "fx_grain", &mut fx.grain, 0.0..=1.0);
            slider(ui, "fx_ca", &mut fx.chromatic_aberration, 0.0..=1.0);
        });
        Section::new("col_vfx_frame", &i18n.t("col_grp_frame")).show(&mut cs[2 % cols], |ui| {
            slider(ui, "fx_letterbox", &mut fx.letterbox, 0.0..=1.0);
            frames(ui, "fx_fade_in", &mut fx.fade_in_frames);
            frames(ui, "fx_fade_out", &mut fx.fade_out_frames);
        });
    });
    if changed.get() {
        vp.use_post_fx = true;
    }
    ui.add_space(space::SM);
    ui_kit::hint(ui, i18n.t("col_video_hint"));
}
