//! The Editor / Viewer viewport toolbar: one compact row with the title, the
//! view and display popovers, the Editor's model tools, a help tooltip and, on
//! the right, the shading dropdown, the look popover and the Cycles RT photo.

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

/// Hint (shown in the Help tooltip) for the current mouse mode.
pub(super) fn hint_key(editor_mode: bool, move_mode: bool) -> &'static str {
    if editor_mode && move_mode {
        "vp_hint_move"
    } else if editor_mode {
        "vp_hint_editor"
    } else {
        "vp_hint"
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
            let tip = |a: &str, b: &str| format!("{}\n{}", i18n.t(a), i18n.t(b));
            if ui_kit::icon_button_sm(ui, Icon::CenterFocusStrong, &tip("ed_place_at_cam_btn", "ed_place_at_cam_hint")).clicked() {
                out.place_at_cam = true;
            }
            if ui_kit::icon_toggle_sm(ui, Icon::OpenWith, ed.move_model_mode, &tip("ed_move_3d_btn", "ed_move_3d_hint")).clicked() {
                ed.move_model_mode = !ed.move_model_mode;
            }
            let bones_mode = ed.mouse_mode == editor::bone_pose::MouseMode::Bones;
            let mm_key = if bones_mode { "ed_mouse_bones" } else { "ed_mouse_camera" };
            if ui_kit::icon_toggle_sm(ui, Icon::AccessibilityNew, bones_mode, &tip(mm_key, "ed_mouse_mode_tip")).clicked() {
                ed.mouse_mode = if bones_mode {
                    editor::bone_pose::MouseMode::Camera
                } else {
                    editor::bone_pose::MouseMode::Bones
                };
            }
            if ui_kit::icon_toggle_sm(ui, Icon::Key, ed.bone_limits, &tip("ed_bone_limits_btn", "ed_bone_limits_tip")).clicked() {
                ed.bone_limits = !ed.bone_limits;
            }
        }
        ui_kit::toolbar_divider(ui);
        chrome::help_button(ui, i18n, hint_key(editor_mode, ed.move_model_mode));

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
        ui.spacing_mut().slider_width = (ui.available_width() - size::CONTROL * 3.0).max(size::CONTROL * 2.0);
        ui.add(egui::Slider::new(&mut vp.current_time, 0.0..=dur).suffix("s").max_decimals(2));
    });
}
