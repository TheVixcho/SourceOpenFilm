//! Small rows shared by Settings and Home: a full-width path field with a
//! Browse icon button, and a setup checklist row (status dot, name, role,
//! status badge, then the path field when open).
//!
//! Candidates for `ui_kit`: [`path_field`] and [`check_row`].

use crate::*;
use theme::{size, space};
use ui_kit::Tone;

/// Full-width path input with a Browse icon button at the end of the row.
/// `folder` picks a directory instead of a file. Returns true when the path
/// changed (typed or picked).
pub(crate) fn path_field(ui: &mut egui::Ui, i18n: &I18n, path: &mut String, folder: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let w = (ui.available_width() - size::CONTROL - space::XS).max(size::INPUT_W * 0.5);
        let edit = egui::TextEdit::singleline(path)
            .font(theme::font_mono_compact())
            .hint_text(egui::RichText::new(i18n.t("set_path_not_set")).color(theme::TEXT_FAINT()))
            .vertical_align(egui::Align::Center);
        changed |= ui.add_sized([w, size::CONTROL], edit).changed();
        if ui_kit::icon_button(ui, Icon::FolderOpen, &i18n.t("set_browse")).clicked() {
            let picked = if folder {
                rfd::FileDialog::new().pick_folder()
            } else {
                rfd::FileDialog::new().pick_file()
            };
            if let Some(p) = picked {
                *path = p.display().to_string();
                changed = true;
            }
        }
    });
    changed
}

/// One entry of a setup checklist.
pub(crate) struct Check<'a> {
    /// Stable id (persists the open state of collapsible rows).
    pub id: &'a str,
    pub name: &'a str,
    pub role: &'a str,
    /// Where to get / put the tool (shown when it is not ready).
    pub hint: &'a str,
    pub tone: Tone,
    pub status: String,
    pub ready: bool,
}

/// Tone, status label and readiness of an external tool.
pub(crate) fn tool_check_status(i18n: &I18n, st: &ToolStatus) -> (Tone, String, bool) {
    match st {
        ToolStatus::Ready(_) => (Tone::Success, i18n.t("tools_status_ok"), true),
        ToolStatus::NotExecutable(_) => (Tone::Warning, i18n.t("tools_status_not_exec"), false),
        ToolStatus::Missing(_) => (Tone::Warning, i18n.t("tools_status_missing"), false),
    }
}

/// Like [`tool_check_status`] for a tool the program works without: a missing
/// one is noted, not warned about.
pub(crate) fn optional_tool_status(i18n: &I18n, st: &ToolStatus) -> (Tone, String, bool) {
    match st {
        ToolStatus::Missing(_) => (Tone::Neutral, i18n.t("tools_status_optional"), false),
        _ => tool_check_status(i18n, st),
    }
}

/// Checklist row: status dot, name, role and a status badge; below it (when
/// open) the path field, the hint if not ready and `extra` controls.
///
/// `collapsible` rows open by default only when not ready and toggle on click;
/// otherwise the body is always shown. Returns true when the path changed.
pub(crate) fn check_row(
    ui: &mut egui::Ui,
    i18n: &I18n,
    c: &Check<'_>,
    path: &mut String,
    folder: bool,
    collapsible: bool,
    extra: impl FnOnce(&mut egui::Ui),
) -> bool {
    let open_id = ui.make_persistent_id(("setup_check_open", c.id, c.ready));
    let mut open = !collapsible || ui.data_mut(|d| *d.get_persisted_mut_or(open_id, !c.ready));

    let header = |ui: &mut egui::Ui, hovered: bool| {
        ui_kit::status_dot(ui, c.tone);
        ui.label(theme::strong(c.name));
        ui.add(egui::Label::new(theme::caption(c.role)).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if collapsible {
                let chev = if open { Icon::ExpandMore } else { Icon::ChevronRight };
                let tint = if hovered { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
                ui.add(icons::image(ui.ctx(), chev, size::ICON, tint));
            }
            ui_kit::badge(ui, &c.status, c.tone);
        });
    };
    if collapsible {
        if ui_kit::list_row(ui, ("setup_check", c.id), false, header).clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_persisted(open_id, open));
        }
    } else {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(egui::vec2(w, size::ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            header(ui, false);
        });
    }

    let mut changed = false;
    if open {
        egui::Frame::none()
            .inner_margin(egui::Margin { left: space::LG + space::XS, right: 0.0, top: 0.0, bottom: space::SM })
            .show(ui, |ui| {
                changed = path_field(ui, i18n, path, folder);
                if !c.ready && !c.hint.is_empty() {
                    ui_kit::hint(ui, c.hint);
                }
                extra(ui);
            });
    }
    changed
}
