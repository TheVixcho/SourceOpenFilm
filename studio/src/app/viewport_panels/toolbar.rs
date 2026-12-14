//! The Editor / Viewer viewport toolbar: one compact row with the title, the
//! view and display popovers, the Editor's mouse tool (Camera / Move / Pose,
//! keys V / G / P) and model actions, a help tooltip and, on the right, the
//! shading dropdown, the look popover and the Cycles RT photo.

use super::chrome::{self, toolbar_title};
use crate::*;
use theme::size;

/// What the toolbar asked for this frame (run after the viewport lock is released).
#[derive(Default)]
pub(super) struct ToolbarOut {
    pub place_at_cam: bool,
    pub cycles: bool,
}

/// Camera reset used by the View menu and double-click.
pub(super) fn reset_view(vp: &mut ViewportSettings) {
    vp.yaw = 0.45;
    vp.pitch = 0.18;
    vp.pan_x = 0.0;
    vp.pan_y = 0.0;
    vp.pan_z = 0.0;
}

/// Hint (shown in the Help tooltip) for the current mouse tool.
pub(super) fn hint_key(editor_mode: bool, tool: editor::bone_pose::ViewportTool) -> &'static str {
    use editor::bone_pose::ViewportTool;
    match (editor_mode, tool) {
        (false, _) => "vp_hint",
        (true, ViewportTool::Move) => "vp_hint_move",
        (true, ViewportTool::Pose) => "vp_hint_pose",
        (true, ViewportTool::Camera) => "vp_hint_editor",
    }
}

/// Camera / Move / Pose segmented switch (labels when there is room).
fn viewport_tool_switch(ui: &mut egui::Ui, i18n: &I18n, ed: &mut EditorState) {
    use editor::bone_pose::ViewportTool;
    let tabs: Vec<ui_kit::Tab<ViewportTool>> = ViewportTool::ALL
        .into_iter()
        .map(|t| {
            let (icon, label, tip) = match t {
                ViewportTool::Camera => (Icon::Videocam, "vp_tool_camera", "vp_tool_camera_tip"),
                ViewportTool::Move => (Icon::OpenWith, "vp_tool_move", "ed_move_3d_hint"),
                ViewportTool::Pose => (Icon::AccessibilityNew, "vp_tool_pose", "vp_tool_pose_tip"),
            };
            let name = i18n.t(label);
            let tip = format!("{name}  ·  {}\n{}", t.key_label(), i18n.t(tip));
            ui_kit::Tab::new(t, icon, name).tip(tip)
        })
        .collect();
    let labelled = ui_kit::compact_tabs_width(ui, &tabs) + size::INPUT_W < ui.available_width();
    let current = ed.viewport_tool();
    let picked = ui_kit::segmented_ex(
        ui,
        Some(current),
        &tabs,
        ui_kit::SegWidth::Natural,
        !labelled,
        true,
        size::CONTROL_SM,
    );
    if let Some(t) = picked.filter(|t| *t != current) {
        ed.set_viewport_tool(t);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn editor_toolbar(
    ui: &mut egui::Ui,
    i18n: &I18n,
    vp: &mut ViewportSettings,
    ed: &mut EditorState,
    show_style: &mut bool,
    has_scene: bool,
    busy: bool,
    editor_mode: bool,
) -> ToolbarOut {
    let mut out = ToolbarOut::default();
    ui_kit::toolbar(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let title_w = chrome::title_width(ui);
        if editor_mode {
            if let Some(ch) = ed.channels.get(ed.active_channel) {
                let col = editor::EditorState::channel_color(ed.active_channel);
                let file = ed.active_model_glb.as_deref().map(chrome::file_name);
                toolbar_title(ui, Some(col), &ch.name, file.as_deref(), title_w);
            } else {
                toolbar_title(ui, None, &i18n.t("vp_title"), None, title_w);
            }
        } else {
            let file = vp.loaded_glb.as_deref().map(chrome::file_name);
            toolbar_title(ui, None, &i18n.t("vp_title"), file.as_deref(), title_w);
        }
        ui_kit::toolbar_divider(ui);

        match chrome::view_menu(ui, i18n, true) {
            Some(None) => reset_view(vp),
            Some(Some(yaw)) => {
                vp.yaw = yaw;
                vp.pitch = 0.15;
            }
            None => {}
        }
        chrome::show_menu(
            ui,
            i18n,
            &mut [
                ("vp_autorotate", &mut vp.auto_rotate),
                ("vp_skeleton", &mut vp.show_skeleton),
                ("vp_grid", &mut vp.show_grid),
            ],
        );

        if editor_mode {
            ui_kit::toolbar_divider(ui);
            viewport_tool_switch(ui, i18n, ed);
            if ed.viewport_tool() == editor::bone_pose::ViewportTool::Pose {
                // Joint limits only matter while posing: a labelled toggle.
                let b = ui_kit::Btn::ghost(i18n.t("ed_bone_limits_btn"))
                    .small()
                    .selected(ed.bone_limits)
                    .tooltip(i18n.t("ed_bone_limits_tip"));
                if ui.add(b).clicked() {
                    ed.bone_limits = !ed.bone_limits;
                }
            }
            ui_kit::toolbar_divider(ui);
            let tip = format!("{}\n{}", i18n.t("ed_place_at_cam_btn"), i18n.t("ed_place_at_cam_hint"));
            if ui_kit::icon_button_sm(ui, Icon::CenterFocusStrong, &tip).clicked() {
                out.place_at_cam = true;
            }
        }
        ui_kit::toolbar_divider(ui);
        chrome::help_button(ui, i18n, hint_key(editor_mode, ed.viewport_tool()));

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if has_scene {
                if chrome::accent_action(
                    ui,
                    !busy,
                    Icon::AutoAwesome,
                    &i18n.t("vp_btn_cycles_rt"),
                    &i18n.t("vp_cycles_rt_tip"),
                ) {
                    out.cycles = true;
                }
                ui_kit::toolbar_divider(ui);
            }
            render_mode_menu(ui, "main_vp", &mut vp.render_mode, RenderMode::ALL, i18n);
            style_popover(ui, i18n, vp, show_style);
        });
    });
    out
}

/// "Look" icon next to the shading dropdown: opens the Deadlock style or the
/// Stylized ink controls in a popover (only for those two modes).
pub(super) fn style_popover(ui: &mut egui::Ui, i18n: &I18n, vp: &mut ViewportSettings, open: &mut bool) {
    let stylized = match vp.render_mode {
        RenderMode::Stylized => true,
        RenderMode::Deadlock => false,
        _ => return,
    };
    let title = i18n.t(if stylized { "st_style_btn" } else { "dl_style_btn" });
    let anchor = ui_kit::icon_toggle_sm(ui, Icon::Tune, *open, &title);
    chrome::popover(ui, &anchor, open, size::SIDE_PANEL_NARROW + size::CONTROL, |ui| {
        ui.label(theme::overline(&title));
        if stylized {
            stylized_style_bar(ui, &mut vp.stylized_style, i18n);
        } else {
            crate::render_mode_ui::deadlock_style_controls(ui, &mut vp.deadlock_style, i18n);
        }
    });
}

/// Viewer playback row (play / pause, speed, scrubber) under the canvas.
pub(super) fn viewer_transport(ui: &mut egui::Ui, i18n: &I18n, vp: &mut ViewportSettings) {
    ui_kit::toolbar(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let (icon, key) = if vp.playing { (Icon::Pause, "vp_pause") } else { (Icon::PlayArrow, "vp_play") };
        if ui
            .add(ui_kit::Btn::icon_only(ui_kit::Variant::Primary, icon).size(ui_kit::BtnSize::Sm).tooltip(i18n.t(key)))
            .clicked()
        {
            vp.playing = !vp.playing;
        }
        ui_kit::toolbar_divider(ui);
        ui.label(theme::caption(i18n.t("vp_speed")));
        let speeds: Vec<ui_kit::Tab<f32>> = [0.25_f32, 0.5, 1.0, 1.5]
            .iter()
            .map(|&s| ui_kit::Tab::new(s, Icon::PlayArrow, format!("{s}x")))
            .collect();
        if let Some(s) = ui_kit::segmented_inline(ui, vp.speed, &speeds) {
            vp.speed = s;
        }
        ui_kit::toolbar_divider(ui);
        let dur = vp.anim_duration.max(0.01);
        ui_kit::fit_slider(ui, egui::Slider::new(&mut vp.current_time, 0.0..=dur).suffix("s").max_decimals(2));
    });
}
