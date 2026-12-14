//! Editor tool panel (right of the tool rail): one module per tool tab. Every
//! tab is a stack of `ui_kit::Section`s with property rows; lists use
//! `ui_kit::list_row` with secondary actions on hover.
//!
//! - [`character`]: model channels, transform + movement keys, model & look, parts
//! - [`animations`]: clips by source, live preview, add to timeline, import
//! - [`bones`]: IK rig, face rig, bone list and the selected bone's pose
//! - [`shaders`]: render mode, Deadlock look (basic / advanced) and material overrides
//! - [`lights`]: lighting settings, light list and the selected light's inspector
//! - [`environment`]: background source and 3D map placement
//! - [`camera`]: camera keys and framing
//! - [`effects`]: per-model effect clips (the scene VFX manager is `vfx_panel`)
//! - [`physics`]: cloth physics of the active model (shared `cloth_ui`)

use super::*;
use crate::theme::{size, space};
use crate::ui_kit;

mod animations;
mod bones;
mod camera;
mod character;
mod effects;
mod environment;
mod lights;
mod physics;
mod shaders;

pub use character::draw_model_parts_ui;

/// Content of the Editor tool panel for the selected tool (`ed.sub_tab`). The
/// Library and Audio tools are drawn by the app.
pub fn draw_editor_tool_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_settings: &mut ViewportSettings,
    char_base_center: glam::Vec3,
    i18n: &I18n,
    local_glbs: &[PathBuf],
    local_maps: &[PathBuf],
    saved_backgrounds: &[crate::backgrounds::SavedBackgroundRef],
    scenes: &[PathBuf],
    preview_glb: &mut Option<PathBuf>,
    import_source_glb: &mut Option<PathBuf>,
    selected_scene: &mut Option<PathBuf>,
    vp_anims: &[(String, f32)],
    bones: &[String],
    part_groups: &[ScenePartGroup],
    materials: &[SceneMaterialInfo],
    local_particles: &[LocalParticleAsset],
    vpk_particles: &[String],
    fps: u32,
    busy: bool,
    limb_poses: &[crate::viewport3d::LimbPose],
    cloth_joints: Option<usize>,
) -> EditorAction {
    let mut action = EditorAction::None;
    // Fills the panel itself (virtualised list + pinned preview).
    if ed.sub_tab == EditorSubTab::Animations {
        let ctx = animations::AnimationsCtx { local_glbs, vp_anims, fps, busy };
        animations::draw(ui, ed, i18n, &ctx, import_source_glb, &mut action);
        return action;
    }
    egui::ScrollArea::vertical()
        .id_salt("ed_tool_panel_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match ed.sub_tab {
            // Drawn by the app (needs thumbnails & renderers).
            EditorSubTab::Library | EditorSubTab::Audio | EditorSubTab::Animations => {}
            EditorSubTab::Character => {
                let ctx = character::CharacterCtx {
                    local_glbs,
                    local_maps,
                    scenes,
                    part_groups,
                };
                character::draw(ui, ed, i18n, &ctx, preview_glb, selected_scene, &mut action);
            }
            EditorSubTab::Bones => bones::draw(ui, ed, i18n, bones, limb_poses),
            EditorSubTab::Shaders => shaders::draw(ui, ed, vp_settings, i18n, materials),
            EditorSubTab::Lights => lights::draw(ui, ed, vp_settings, i18n, char_base_center, &mut action),
            EditorSubTab::Environment => {
                environment::draw(ui, ed, vp_settings, i18n, local_maps, saved_backgrounds, &mut action)
            }
            EditorSubTab::Camera => camera::draw(ui, ed, vp_settings, i18n, char_base_center),
            EditorSubTab::Physics => physics::draw(ui, ed, i18n, cloth_joints, &mut action),
            EditorSubTab::Effects => {
                effects::draw(ui, ed, i18n, fps);
                let a = super::vfx_panel::draw_vfx_panel(
                    ui,
                    ed,
                    vp_settings,
                    i18n,
                    local_particles,
                    vpk_particles,
                    busy,
                );
                if !matches!(a, EditorAction::None) {
                    action = a;
                }
            }
        });
    action
}

// ── Small shared widgets (built from theme tokens + ui_kit only) ─────────────

/// Width reserved at the end of a list row for `n` compact icon buttons.
pub(super) fn row_actions_w(n: usize) -> f32 {
    n as f32 * (size::CONTROL_SM + space::SM)
}

/// Round identity dot (channel colour, light colour, VFX colour).
pub(super) fn color_dot(ui: &mut egui::Ui, color: Color32) -> egui::Response {
    let d = space::SM + space::XXS;
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(d), Sense::hover());
    ui.painter().circle_filled(r.center(), d * 0.5, color);
    resp
}

/// Display colour of a linear RGB triple (matches `color_edit_button_rgb`).
pub(super) fn rgb_color(c: [f32; 3]) -> Color32 {
    egui::Rgba::from_rgb(c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)).into()
}

/// Single-line row text: title plus an optional muted meta part, truncated so
/// `reserve` points stay free for trailing row actions.
pub(super) fn row_text(ui: &mut egui::Ui, title: &str, meta: Option<&str>, strong: bool, dim: bool, reserve: f32) {
    use egui::text::{LayoutJob, TextFormat, TextWrapping};
    let w = (ui.available_width() - reserve).max(size::CONTROL);
    let ink = if dim { theme::TEXT_MUTED() } else { theme::TEXT_PRIMARY() };
    let font = if strong { theme::font_strong() } else { theme::font_body() };
    let mut job = LayoutJob::default();
    job.append(title, 0.0, TextFormat::simple(font, ink));
    if let Some(m) = meta.filter(|m| !m.is_empty()) {
        job.append(m, space::SM, TextFormat::simple(theme::font_caption(), theme::TEXT_MUTED()));
    }
    job.wrap = TextWrapping::truncate_at_width(w);
    let galley = ui.fonts(|f| f.layout_job(job));
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, size::CONTROL_SM), Sense::hover());
    let pos = egui::pos2(r.left(), r.center().y - galley.size().y * 0.5);
    ui.painter().with_clip_rect(r).galley(pos, galley, ink);
}

/// Slider in a property row (fills the row; the caller configures the slider).
pub(super) fn slider_row(ui: &mut egui::Ui, label: &str, slider: egui::Slider<'_>) -> egui::Response {
    ui_kit::property_row(ui, label, |ui| {
        ui_kit::fit_slider(ui, slider)
    })
}

/// Drag value in a property row (fills the row; keeps the caller's range/speed).
pub(super) fn drag_row(ui: &mut egui::Ui, label: &str, drag: egui::DragValue<'_>) -> egui::Response {
    ui_kit::property_row(ui, label, |ui| {
        let w = ui.available_width();
        ui.add_sized([w, size::CONTROL_SM], drag)
    })
}

/// Small key marker icon (keyed bones, limbs, frames).
pub(super) fn key_marker(ui: &mut egui::Ui, tip: &str) {
    ui.add(icons::image(ui.ctx(), Icon::Key, size::ICON, theme::KEYFRAME())).on_hover_text(tip);
}

/// Compact button (toolbar / row density).
pub(super) fn sm(b: ui_kit::Btn) -> ui_kit::Btn {
    b.size(ui_kit::BtnSize::Sm)
}

/// File name of a path, or "" when it has none.
pub(super) fn file_name(p: &std::path::Path) -> &str {
    p.file_name().and_then(|s| s.to_str()).unwrap_or("")
}
