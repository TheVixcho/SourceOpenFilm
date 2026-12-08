//! Editor → Camera: camera keys on the timeline and framing (target, orbit,
//! distance, lens).

use super::*;
use crate::ui_kit::{Btn, Section};

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    char_base_center: glam::Vec3,
) {
    keys_section(ui, ed, vp, i18n);
    framing_section(ui, ed, vp, i18n, char_base_center);
}

fn keys_section(ui: &mut egui::Ui, ed: &mut EditorState, vp: &mut ViewportSettings, i18n: &I18n) {
    let cur_frame = ed.current_frame.round() as i32;
    Section::new("ed_cam_keys", &i18n.t("pnl_camera")).icon(Icon::Videocam).show(ui, |ui| {
        ui_kit::prop_toggle(ui, &i18n.t("pnl_cam_follow"), &mut ed.follow_camera_timeline);
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            let key_lbl = format!("{} @{cur_frame}", i18n.t("pnl_cam_key"));
            if ui.add(sm(Btn::accent(key_lbl).icon(Icon::Key))).clicked() {
                ed.camera_keyframes.insert(
                    cur_frame,
                    CameraKeyframe {
                        pan: [vp.pan_x, vp.pan_y, vp.pan_z],
                        yaw: vp.yaw,
                        pitch: vp.pitch,
                        distance: vp.distance,
                        fov_deg: vp.fov_deg,
                    },
                );
            }
            let has_key = ed.camera_keyframes.contains_key(&cur_frame);
            let del = sm(Btn::ghost(i18n.t("pnl_delete_key")).icon(Icon::Delete));
            if ui.add_enabled(has_key, del).clicked() {
                ed.camera_keyframes.remove(&cur_frame);
            }
            if !ed.camera_keyframes.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui_kit::badge(ui, &ed.camera_keyframes.len().to_string(), ui_kit::Tone::Neutral)
                        .on_hover_text(i18n.t("pnl_cam_key_count"));
                });
            }
        });
    });
}

fn framing_section(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp: &mut ViewportSettings,
    i18n: &I18n,
    char_base_center: glam::Vec3,
) {
    let mut frame_char = false;
    Section::new("ed_cam_framing", &i18n.t("pnl_cam_framing"))
        .icon(Icon::CenterFocusStrong)
        .show_with_actions(
            ui,
            |ui| {
                if ui_kit::icon_button_sm(ui, Icon::CenterFocusStrong, &i18n.t("ed_cam_frame_char")).clicked() {
                    frame_char = true;
                }
            },
            |ui| {
                let mut pan = [vp.pan_x, vp.pan_y, vp.pan_z];
                if ui_kit::prop_vec3(ui, &i18n.t("pnl_cam_target"), &mut pan, 0.05) {
                    [vp.pan_x, vp.pan_y, vp.pan_z] = pan;
                }
                let mut yaw_deg = vp.yaw.to_degrees();
                let s = egui::Slider::new(&mut yaw_deg, -180.0..=180.0).suffix("°");
                if slider_row(ui, &i18n.t("pnl_cam_yaw"), s).changed() {
                    vp.yaw = yaw_deg.to_radians();
                }
                let mut pitch_deg = vp.pitch.to_degrees();
                let s = egui::Slider::new(&mut pitch_deg, -75.0..=75.0).suffix("°");
                if slider_row(ui, &i18n.t("pnl_cam_pitch"), s).changed() {
                    vp.pitch = pitch_deg.to_radians();
                }
                let s = egui::Slider::new(&mut vp.distance, 0.3..=100.0).logarithmic(true);
                slider_row(ui, &i18n.t("pnl_cam_distance"), s);
                let s = egui::Slider::new(&mut vp.fov_deg, 15.0..=105.0).suffix("°");
                slider_row(ui, &i18n.t("pnl_cam_fov"), s);

                let scale = ed.char_scale.max(0.02);
                let world = [
                    ed.char_pos[0] + char_base_center.x * scale + vp.pan_x,
                    ed.char_pos[1] + char_base_center.y * scale + vp.pan_y,
                    ed.char_pos[2] + char_base_center.z * scale + vp.pan_z,
                ];
                let v = format!("{:.2}, {:.2}, {:.2}", world[0], world[1], world[2]);
                ui_kit::hint(ui, i18n.tf("pnl_cam_world_target", "v", v));
            },
        );
    if frame_char {
        vp.pan_x = 0.0;
        vp.pan_y = 0.0;
        vp.pan_z = 0.0;
        vp.yaw = 0.45;
        vp.pitch = 0.18;
        vp.distance = 3.0;
        vp.fov_deg = 42.0;
    }
}
