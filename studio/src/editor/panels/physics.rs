//! Editor → Physics: cloth physics of the active model channel. Each channel
//! keeps its own settings (saved with the project); a new channel starts from
//! the model's default saved in Animator → Physics.

use super::*;
use crate::cloth_ui::{self, ProfileButtons};
use crate::ui_kit::{Btn, Section};

pub(super) fn draw(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, cloth_joints: Option<usize>, action: &mut EditorAction) {
    let active = ed.active_channel;
    let Some(ch) = ed.channels.get_mut(active) else {
        ui_kit::empty_state(ui, Icon::Wind, &i18n.t("cloth_heading"), &i18n.t("cloth_no_channel"));
        return;
    };
    let glb = ch.glb.clone();
    let has_saved = glb.as_deref().is_some_and(|g| crate::viewport3d::cloth_sim::profile_path(g).is_file());
    ui_kit::hint(ui, i18n.tf("cloth_channel", "name", &ch.name));
    ui.add_space(space::XS);
    let r = cloth_ui::draw_cloth_panel(
        ui,
        "ed_cloth",
        &mut ch.cloth,
        cloth_joints,
        ProfileButtons { save: glb.is_some(), load: glb.is_some(), has_saved },
        i18n,
    );
    if r.load_default {
        if let Some(s) = glb.as_deref().and_then(crate::viewport3d::cloth_sim::load_profile) {
            ch.cloth = s;
            *action = EditorAction::RestartCloth;
        }
    }
    if r.save_default {
        *action = EditorAction::SaveClothDefault;
    }
    if r.restart {
        *action = EditorAction::RestartCloth;
    }
    let cloth = ch.cloth;

    // Copy to the other models of the scene.
    if ed.channels.len() > 1 {
        ui.add_space(space::SM);
        Section::new("ed_cloth_all", &i18n.t("cloth_scene")).icon(Icon::Groups).default_open(false).show(ui, |ui| {
            ui_kit::hint(ui, i18n.t("cloth_scene_hint"));
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                if ui.add(sm(Btn::secondary(i18n.t("cloth_apply_all")).icon(Icon::ContentCopy))).clicked() {
                    for c in &mut ed.channels {
                        c.cloth = cloth;
                    }
                    *action = EditorAction::RestartCloth;
                }
                if ui.add(sm(Btn::ghost(i18n.t("cloth_disable_all")).icon(Icon::Close))).clicked() {
                    for c in &mut ed.channels {
                        c.cloth.enabled = false;
                    }
                }
            });
        });
    }
}
