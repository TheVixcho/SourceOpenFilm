//! Animator → Physics: cloth physics of the Animator's model, seen while the
//! animation plays in the Animator viewport. The settings can be saved as the
//! model's default (`<model>.cloth.json`), which new Editor channels of that
//! model start from.

use crate::cloth_ui::{self, ProfileButtons};
use crate::theme::space;
use crate::ui_kit;
use crate::viewport3d::{cloth_sim, ClothSettings};
use crate::*;

/// Animator-side cloth state.
#[derive(Default)]
pub(crate) struct AnimatorPhysicsUi {
    pub cloth: ClothSettings,
    /// Model whose default `cloth` was loaded.
    pub model: Option<PathBuf>,
}

impl StudioApp {
    /// Keep the Animator viewport's cloth in step with its model: load the
    /// model's saved default when the model changes. Call once per frame on
    /// the Animator page.
    pub(crate) fn sync_animator_cloth(&mut self) {
        let glb = self.animator.model_glb.clone();
        if self.anim_physics.model != glb {
            self.anim_physics.cloth = glb.as_deref().and_then(cloth_sim::load_profile).unwrap_or_default();
            self.anim_physics.model = glb;
            self.reset_viewport_cloth();
        }
        self.viewport_settings.lock().unwrap().cloth = self.anim_physics.cloth;
    }

    /// Animator → Physics panel content.
    pub(crate) fn draw_animator_physics(&mut self, ui: &mut egui::Ui) {
        let Some(glb) = self.animator.model_glb.clone() else {
            ui_kit::empty_state(ui, Icon::Wind, &self.i18n.t("cloth_heading"), &self.i18n.t("cloth_no_channel"));
            return;
        };
        let loaded = {
            let vp = self.viewport_settings.lock().unwrap();
            vp.loading_glb.is_none() && vp.loaded_glb.as_ref() == Some(&glb)
        };
        let joints = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .and_then(|r| loaded.then(|| r.cloth_joint_count()));

        let mut restart = false;
        egui::ScrollArea::vertical()
            .id_salt("an_physics_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui_kit::hint(ui, self.i18n.t("cloth_animator_hint"));
                ui.add_space(space::SM);
                let has_saved = cloth_sim::profile_path(&glb).is_file();
                let r = cloth_ui::draw_cloth_panel(
                    ui,
                    "an_cloth",
                    &mut self.anim_physics.cloth,
                    joints,
                    ProfileButtons { save: true, load: true, has_saved },
                    &self.i18n,
                );
                if r.save_default {
                    match cloth_sim::save_profile(&glb, &self.anim_physics.cloth) {
                        Ok(p) => Self::push_log(&self.state, format!("Cloth default saved: {}", p.display())),
                        Err(e) => Self::push_log(&self.state, e),
                    }
                }
                if r.load_default {
                    if let Some(s) = cloth_sim::load_profile(&glb) {
                        self.anim_physics.cloth = s;
                        restart = true;
                    }
                }
                restart |= r.restart;
            });
        self.viewport_settings.lock().unwrap().cloth = self.anim_physics.cloth;
        if restart {
            self.reset_viewport_cloth();
        }
    }

    fn reset_viewport_cloth(&self) {
        if let Some(mut r) = self.viewport_renderer.as_ref().and_then(|r| r.lock().ok()) {
            r.reset_cloth();
        }
    }
}
