//! Install / update buttons for the tools the program can fetch itself
//! (Source2Viewer-CLI, ffmpeg, Python and, optionally, Blender), from their
//! official releases into `tools/` (see `crate::tools`). Nothing is installed
//! system-wide and the PATH is never touched. Used on Home, in Settings → Paths
//! and in the "Blender is needed" sheet (`app/blender_prompt.rs`).

use crate::tools::{self, Release, Stage, Tool};
use crate::ui_kit::{Btn, Tone};
use crate::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use theme::{size, space};

/// Progress of one tool's install.
#[derive(Clone, Debug)]
pub(crate) enum Job {
    Queued,
    Working { stage: Stage, frac: f32 },
    Done,
    Failed(String),
}

#[derive(Default)]
struct Shared {
    latest: HashMap<Tool, Result<Release, String>>,
    jobs: HashMap<Tool, Job>,
    checking: bool,
    /// The "Blender is needed" sheet is open.
    blender_prompt: bool,
}

/// Installer state of the app (shared with the download threads).
#[derive(Default)]
pub(crate) struct ToolsUi {
    shared: Arc<Mutex<Shared>>,
    auto_checked: bool,
}

impl ToolsUi {
    pub(crate) fn set_blender_prompt(&self, open: bool) {
        self.shared.lock().unwrap().blender_prompt = open;
    }

    pub(crate) fn blender_prompt_open(&self) -> bool {
        self.shared.lock().unwrap().blender_prompt
    }
}

/// What the install block of one tool shows.
pub(crate) struct ToolView {
    tool: Tool,
    installed: Option<tools::Installed>,
    present: bool,
    latest: Option<Result<Release, String>>,
    job: Option<Job>,
    checking: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolAction {
    Install,
    Check,
}

/// The install controls under a tool's row. Returns what the user pressed.
pub(crate) fn draw_tool_install(ui: &mut egui::Ui, i18n: &I18n, v: &ToolView) -> Option<ToolAction> {
    let mut action = None;
    match &v.job {
        Some(Job::Queued) => {
            ui.label(theme::caption(i18n.t("tm_queued")));
            return None;
        }
        Some(Job::Working { stage, frac }) => {
            let (key, frac) = match stage {
                Stage::Downloading => ("tm_downloading", *frac * 0.8),
                Stage::Extracting => ("tm_extracting", 0.8 + *frac * 0.2),
                Stage::Packages => ("tm_packages", 1.0),
            };
            let text = format!("{} {}%", i18n.t(key), (frac * 100.0).round() as u32);
            ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).desired_width(ui.available_width()).text(text).animate(true));
            return None;
        }
        Some(Job::Failed(e)) => ui_kit::callout(ui, Tone::Danger, Icon::Error, i18n.tf("tm_failed", "error", e)),
        Some(Job::Done) | None => {}
    }
    let mut text = match (&v.installed, v.present) {
        (Some(i), _) => i18n.tf("tm_installed", "version", &i.label),
        (None, true) => i18n.t("tm_manual"),
        (None, false) => i18n.t("tm_not_installed"),
    };
    if let Some(Ok(l)) = &v.latest {
        text = format!("{text}  ·  {}", i18n.tf("tm_latest", "version", &l.label));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::caption(text));
        match &v.latest {
            Some(Ok(l)) => {
                if v.installed.as_ref().is_some_and(|i| i.is_current(l)) {
                    ui_kit::badge(ui, &i18n.t("tm_up_to_date"), Tone::Success);
                } else {
                    // "Update" only for what the program installed; a copy found elsewhere gets its own.
                    let label = if v.installed.is_some() { i18n.tf("tm_update", "version", &l.label) } else { install_label(i18n, v.tool) };
                    if ui.add(Btn::accent(label).icon(Icon::Download)).on_hover_text(i18n.tf("tm_source", "source", v.tool.source())).clicked() {
                        action = Some(ToolAction::Install);
                    }
                }
            }
            Some(Err(e)) => {
                ui.label(theme::caption(i18n.tf("tm_check_failed", "error", e)));
                // Installing asks again, so a passing network error is no dead end.
                if !v.present && ui.add(Btn::accent(install_label(i18n, v.tool)).icon(Icon::Download)).clicked() {
                    action = Some(ToolAction::Install);
                }
            }
            None if !v.present && v.installed.is_none() => {
                if ui.add(Btn::accent(install_label(i18n, v.tool)).icon(Icon::Download)).clicked() {
                    action = Some(ToolAction::Install);
                }
            }
            None => {}
        }
        let check = ui.add_enabled(!v.checking, Btn::ghost(i18n.t("tm_check")).icon(Icon::Refresh).size(ui_kit::BtnSize::Sm));
        if check.clicked() {
            action = Some(ToolAction::Check);
        }
        if v.checking {
            ui.add(egui::Spinner::new().size(size::ICON).color(theme::ACCENT_BLUE()));
        }
    });
    action
}

fn install_label(i18n: &I18n, tool: Tool) -> String {
    i18n.t(if tool == Tool::Blender { "tm_install_blender" } else { "tm_install" })
}

/// Python the scripts run on: the project's own, else one on the PATH.
pub(crate) fn python_status(root: &Path) -> ToolStatus {
    if let Some(p) = tools::exe(root, Tool::Python) {
        return ToolStatus::Ready(p);
    }
    let names: &[&str] = if cfg!(windows) { &["python.exe", "py.exe"] } else { &["python3"] };
    for dir in std::env::var_os("PATH").iter().flat_map(std::env::split_paths) {
        for n in names {
            let p = dir.join(n);
            // The Microsoft Store's stub is not a Python.
            if p.is_file() && !p.to_string_lossy().to_lowercase().contains("windowsapps") {
                return ToolStatus::Ready(p);
            }
        }
    }
    ToolStatus::Missing(PathBuf::from("python"))
}

/// Absolute path of the installed executable, as the config stores tool paths
/// (the scripts read `paths.json` from other working folders). If the project
/// folder moves, the next start points it at the new place.
fn config_path(root: &Path, tool: Tool) -> Option<String> {
    tools::exe(root, tool).map(|p| p.display().to_string())
}

impl StudioApp {
    /// Point the config at the tools installed under `tools/`. Those in `force`
    /// (just installed or updated) even when the configured one works; the
    /// others only when it does not, so a user's own choice is kept.
    pub(crate) fn adopt_bundled_tools(&mut self, force: &[Tool]) {
        let root = self.root();
        let mut changed = false;
        for tool in [Tool::Ffmpeg, Tool::Source2Viewer, Tool::Blender] {
            let Some(want) = config_path(&root, tool) else { continue };
            let field = match tool {
                Tool::Ffmpeg => &mut self.cfg.ffmpeg,
                Tool::Blender => &mut self.cfg.blender,
                _ => &mut self.cfg.source2viewer_cli,
            };
            if *field != want && (force.contains(&tool) || !check_tool_status(field, &root).is_ready()) {
                *field = want;
                changed = true;
            }
        }
        if changed {
            self.save_config();
        }
    }

    pub(crate) fn tool_view(&self, tool: Tool) -> ToolView {
        let root = self.root();
        let g = self.tools_ui.shared.lock().unwrap();
        ToolView {
            tool,
            installed: tools::installed(&root, tool),
            present: match tool {
                Tool::Python => python_status(&root).is_ready(),
                Tool::Ffmpeg => check_tool_status(&self.cfg.ffmpeg, &root).is_ready(),
                Tool::Source2Viewer => check_tool_status(&self.cfg.source2viewer_cli, &root).is_ready(),
                Tool::Blender => check_tool_status(&self.cfg.blender, &root).is_ready(),
            },
            latest: g.latest.get(&tool).cloned(),
            job: g.jobs.get(&tool).cloned(),
            checking: g.checking,
        }
    }

    /// Needed tools the program can install that are not usable yet (Blender is
    /// optional, so it is not one of them).
    pub(crate) fn installable_missing(&self) -> Vec<Tool> {
        let root = self.root();
        let mut out = Vec::new();
        if !check_tool_status(&self.cfg.source2viewer_cli, &root).is_ready() {
            out.push(Tool::Source2Viewer);
        }
        if !check_tool_status(&self.cfg.ffmpeg, &root).is_ready() {
            out.push(Tool::Ffmpeg);
        }
        if !python_status(&root).is_ready() {
            out.push(Tool::Python);
        }
        out
    }

    /// Once per session, the first time a tools list is shown: ask GitHub which
    /// versions are the latest.
    pub(crate) fn ensure_tools_checked(&mut self, ctx: &egui::Context) {
        if !self.tools_ui.auto_checked {
            self.tools_ui.auto_checked = true;
            self.tools_check_updates(ctx);
        }
    }

    pub(crate) fn tools_check_updates(&self, ctx: &egui::Context) {
        let shared = Arc::clone(&self.tools_ui.shared);
        {
            let mut g = shared.lock().unwrap();
            if g.checking {
                return;
            }
            g.checking = true;
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for tool in Tool::ALL {
                let r = tools::check_latest(tool);
                shared.lock().unwrap().latest.insert(tool, r);
                ctx.request_repaint();
            }
            shared.lock().unwrap().checking = false;
            ctx.request_repaint();
        });
    }

    /// Install (or update) `list` one after the other, on a background thread.
    pub(crate) fn tools_install(&self, list: Vec<Tool>, ctx: &egui::Context) {
        let (shared, root, ctx) = (Arc::clone(&self.tools_ui.shared), self.root(), ctx.clone());
        {
            let mut g = shared.lock().unwrap();
            for t in &list {
                if matches!(g.jobs.get(t), Some(Job::Queued | Job::Working { .. })) {
                    return;
                }
            }
            for t in &list {
                g.jobs.insert(*t, Job::Queued);
            }
        }
        std::thread::spawn(move || {
            for tool in list {
                let cached = shared.lock().unwrap().latest.get(&tool).cloned();
                let release = match cached {
                    Some(Ok(r)) => Ok(r),
                    _ => tools::check_latest(tool),
                };
                let result = release.and_then(|rel| {
                    shared.lock().unwrap().latest.insert(tool, Ok(rel.clone()));
                    let mut last = std::time::Instant::now();
                    tools::install(&root, tool, &rel, &mut |stage, frac| {
                        shared.lock().unwrap().jobs.insert(tool, Job::Working { stage, frac });
                        if last.elapsed().as_millis() > 100 {
                            last = std::time::Instant::now();
                            ctx.request_repaint();
                        }
                    })
                });
                shared.lock().unwrap().jobs.insert(tool, result.map_or_else(Job::Failed, |_| Job::Done));
                ctx.request_repaint();
            }
        });
    }

    pub(crate) fn apply_tool_action(&mut self, tool: Tool, action: ToolAction, ctx: &egui::Context) {
        match action {
            ToolAction::Install => self.tools_install(vec![tool], ctx),
            ToolAction::Check => self.tools_check_updates(ctx),
        }
    }

    /// Every frame: finished installs switch the config to the new files.
    pub(crate) fn poll_tools(&mut self) {
        let done = {
            let mut g = self.tools_ui.shared.lock().unwrap();
            let done: Vec<Tool> = g.jobs.iter().filter(|(_, j)| matches!(j, Job::Done)).map(|(t, _)| *t).collect();
            for t in &done {
                g.jobs.remove(t);
            }
            done
        };
        if !done.is_empty() {
            self.adopt_bundled_tools(&done);
        }
    }

    /// The Python row (no path to edit: it is the program's own, or the PATH's).
    pub(crate) fn draw_python_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let root = self.root();
        let (tone, status, ready) = crate::app::settings_ui::widgets::tool_check_status(&self.i18n, &python_status(&root));
        ui.horizontal(|ui| {
            ui_kit::status_dot(ui, tone);
            ui.label(theme::strong("Python"));
            ui.add(egui::Label::new(theme::caption(self.i18n.t("tools_python_role"))).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui_kit::badge(ui, &status, tone));
        });
        let view = self.tool_view(Tool::Python);
        if ready {
            // The interpreter the scripts run on (the program's own wins over the PATH).
            ui.label(theme::mono(python_status(&root).display_path()));
        } else {
            ui_kit::hint(ui, self.i18n.t("tools_python_where"));
        }
        ui.add_space(space::XXS);
        if let Some(a) = draw_tool_install(ui, &self.i18n, &view) {
            self.apply_tool_action(Tool::Python, a, ctx);
        }
        ui.add_space(space::XS);
    }

    /// "Install missing tools" with what it does and costs; nothing when all
    /// the installable ones are there.
    pub(crate) fn draw_install_missing(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let missing = self.installable_missing();
        if missing.is_empty() {
            return;
        }
        let working = self.tools_ui.shared.lock().unwrap().jobs.values().any(|j| matches!(j, Job::Queued | Job::Working { .. }));
        ui_kit::hint(ui, self.i18n.t("tm_install_missing_hint"));
        ui.add_space(space::XS);
        let b = Btn::accent(self.i18n.tf("tm_install_missing", "count", missing.len())).icon(Icon::Download);
        if ui.add_enabled(!working, b).clicked() {
            self.tools_install(missing, ctx);
        }
        ui.add_space(space::SM);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The program's own Python is launched with no Python on the PATH at all.
    #[test]
    fn bundled_python_is_used_without_path() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("sof_py_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("tools/python/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("python3"), "#!/bin/sh\necho bundled\n").unwrap();
        std::fs::set_permissions(bin.join("python3"), std::fs::Permissions::from_mode(0o755)).unwrap();
        tools::set_root(&root);
        assert!(matches!(python_status(&root), ToolStatus::Ready(p) if p.starts_with(&root)));
        let out = crate::python_command().env("PATH", "").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "bundled");
        assert_eq!(config_path(&root, Tool::Python).map(PathBuf::from), tools::exe(&root, Tool::Python));
        let _ = std::fs::remove_dir_all(&root);
    }
}
