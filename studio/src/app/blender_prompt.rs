//! "Blender is needed" sheet: shown when a step that runs Blender is started and
//! there is none. It installs the official build into `tools/blender` or leads
//! to Settings for the user's own copy. Blender stays optional.

use crate::tools::Tool;
use crate::ui_kit::{Btn, Tone};
use crate::*;
use theme::{size, space};

const BLENDER_SITE: &str = "https://www.blender.org/download/";

impl StudioApp {
    /// True when Blender can run; otherwise opens the sheet and returns false.
    pub(crate) fn require_blender(&self) -> bool {
        let ready = check_tool_status(&self.cfg.blender, &self.root()).is_ready();
        if !ready {
            self.tools_ui.set_blender_prompt(true);
        }
        ready
    }

    /// Every frame.
    pub(crate) fn draw_blender_prompt(&mut self, ctx: &egui::Context) {
        let mut open = self.tools_ui.blender_prompt_open();
        if !open {
            return;
        }
        self.ensure_tools_checked(ctx);
        let ready = check_tool_status(&self.cfg.blender, &self.root()).is_ready();
        let view = self.tool_view(Tool::Blender);
        let title = self.i18n.t("blender_prompt_title");
        let (mut close, mut own, mut action) = (false, false, None);
        ui_kit::sheet(ctx, "blender_prompt", &title, &mut open, size::INPUT_W_WIDE, |ui| {
            if ready {
                ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, self.i18n.t("blender_prompt_ready"));
                ui.add_space(space::SM);
                close = ui.add(Btn::primary(self.i18n.t("blender_prompt_close"))).clicked();
                return;
            }
            ui.add(egui::Label::new(egui::RichText::new(self.i18n.t("blender_prompt_body")).color(theme::TEXT_PRIMARY())).wrap());
            ui.add_space(space::MD);
            action = crate::app::tools_ui::draw_tool_install(ui, &self.i18n, &view);
            ui.add_space(space::MD);
            ui.horizontal_wrapped(|ui| {
                own = ui.add(Btn::secondary(self.i18n.t("blender_prompt_own")).icon(Icon::FolderOpen)).clicked();
                if ui.add(Btn::ghost(self.i18n.t("blender_prompt_site")).icon(Icon::OpenInNew).tooltip(BLENDER_SITE)).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(BLENDER_SITE));
                }
                close = ui.add(Btn::ghost(self.i18n.t("blender_prompt_later"))).clicked();
            });
        });
        if let Some(a) = action {
            self.apply_tool_action(Tool::Blender, a, ctx);
        }
        if own {
            self.show_settings = true;
            self.settings_cat = SettingsCategory::PathsAndTools;
        }
        self.tools_ui.set_blender_prompt(open && !close && !own);
    }
}
