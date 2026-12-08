//! Regression guard for the design system: UI files must not hard-code colours,
//! font sizes, corner radii or use text glyphs as icons. Each UI file has a
//! budget (the count when it was last cleaned); the count may only go down.
//! When you clean a file, lower its budget here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Directories / files whose code draws UI.
const UI_ROOTS: &[&str] = &[
    "app",
    "editor",
    "animator",
    "color/ui.rs",
    "composition.rs",
    "render_mode_ui.rs",
];

/// Files under UI_ROOTS that are not UI (pipelines, dev harnesses).
const NOT_UI: &[&str] = &[
    "app/vpk_pipeline.rs",
    "app/dev_shot.rs",
    "app/system_tools.rs",
    "app/map_setup.rs",
];

/// Budgets: allowed hard-coded items per file. Files not listed must be 0.
const BUDGET: &[(&str, usize)] = &[
    // Baseline before the redesign; lower as files are cleaned (target: none listed).
    ("animator/dopesheet_ui.rs", 20),
    ("animator/mod.rs", 14),
    ("animator/panels_ui.rs", 27),
    ("app/asset_library.rs", 5),
    ("app/audio_browser.rs", 23),
    ("app/background_builder.rs", 11),
    ("app/blend_skin_ui.rs", 7),
    ("app/color_page.rs", 4),
    ("app/game_catalog.rs", 8),
    ("app/game_previews.rs", 2),
    ("app/menu_bar.rs", 7),
    ("app/mod_export_ui.rs", 6),
    ("app/model_editor.rs", 4),
    ("app/model_editor_panel.rs", 21),
    ("app/model_modal.rs", 6),
    ("app/model_sections_panel.rs", 11),
    ("app/settings_ui.rs", 29),
    ("app/skin_import.rs", 1),
    ("app/transform_gizmo.rs", 9),
    ("app/viewer_ui.rs", 16),
    ("app/viewport_panels.rs", 39),
    ("app/welcome.rs", 9),
    ("app/workspace_shell.rs", 2),
    ("color/ui.rs", 41),
    ("composition.rs", 1),
    ("editor/audio_track.rs", 9),
    ("editor/ik_panel.rs", 2),
    ("editor/left_panel.rs", 48),
    ("editor/mod.rs", 6),
    ("editor/timeline_header.rs", 8),
    ("editor/timeline_toolbar.rs", 5),
    ("editor/timeline_ui.rs", 33),
    ("editor/tool_rail.rs", 4),
    ("editor/vfx_panel.rs", 21),
    ("render_mode_ui.rs", 23),
];

const COLOR_PATTERNS: &[&str] = &[
    "Color32::from_rgb(",
    "Color32::from_rgba_unmultiplied(",
    "Color32::from_rgba_premultiplied(",
    "Color32::from_gray(",
    "Color32::from_black_alpha(",
    "Color32::from_white_alpha(",
    "Color32::LIGHT_RED",
    "Color32::RED",
    "Color32::GREEN",
    "Color32::YELLOW",
    "Color32::GOLD",
    "Color32::LIGHT_BLUE",
    "Color32::LIGHT_GREEN",
    "Color32::DARK_GRAY",
    "Color32::GRAY",
    "Color32::LIGHT_GRAY",
];

const GLYPHS: &[&str] = &["\"×\"", "\"✓\"", "\"♪\"", "\"★\"", "\"↺\"", "\"●\"", "\"•\"", "\"→\"", "\"🔇\"", "\"x\"", "\"|<\"", "\"< Key\"", "\"Key >\""];

fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn ui_files() -> Vec<PathBuf> {
    let src = src_dir();
    let mut out = Vec::new();
    for root in UI_ROOTS {
        let p = src.join(root);
        if p.is_file() {
            out.push(p);
        } else if p.is_dir() {
            let mut stack = vec![p];
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(&d).unwrap().flatten() {
                    let path = e.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.extension().map(|x| x == "rs").unwrap_or(false) {
                        out.push(path);
                    }
                }
            }
        }
    }
    out.retain(|p| {
        let rel = rel(p);
        !NOT_UI.contains(&rel.as_str())
    });
    out.sort();
    out
}

fn rel(p: &Path) -> String {
    p.strip_prefix(src_dir()).unwrap().to_string_lossy().replace('\\', "/")
}

/// Strip `#[cfg(test)]` modules roughly: everything after the first
/// `#[cfg(test)]` line is ignored (tests live at the end of files).
fn code_part(text: &str) -> &str {
    match text.find("#[cfg(test)]") {
        Some(i) => &text[..i],
        None => text,
    }
}

fn count_numeric_call(text: &str, call: &str) -> usize {
    let mut n = 0;
    let mut rest = text;
    while let Some(i) = rest.find(call) {
        let after = &rest[i + call.len()..];
        if after.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            n += 1;
        }
        rest = after;
    }
    n
}

/// Number of hard-coded design values in one file.
pub(crate) fn violations(text: &str) -> usize {
    let code = code_part(text);
    let mut n = 0;
    for pat in COLOR_PATTERNS {
        n += code.matches(pat).count();
    }
    for g in GLYPHS {
        n += code.matches(g).count();
    }
    n += count_numeric_call(code, ".size(");
    n += count_numeric_call(code, "Rounding::same(");
    n += count_numeric_call(code, "FontId::proportional(");
    n += count_numeric_call(code, "FontId::monospace(");
    n += code.matches(").small()").count();
    n += code.matches("small_button(").count();
    n
}

#[test]
fn ui_files_do_not_hardcode_design_values() {
    let budgets: BTreeMap<&str, usize> = BUDGET.iter().cloned().collect();
    let mut report = Vec::new();
    let mut total = 0;
    for f in ui_files() {
        let r = rel(&f);
        let text = std::fs::read_to_string(&f).unwrap();
        let v = violations(&text);
        total += v;
        let allowed = budgets.get(r.as_str()).copied().unwrap_or(0);
        if v > allowed {
            report.push(format!("{r}: {v} hard-coded design values (budget {allowed})"));
        }
    }
    assert!(
        report.is_empty(),
        "Use theme tokens / ui_kit components instead of hard-coded colours, sizes, radii and glyph icons.\n{}\n(total {total})",
        report.join("\n")
    );
}

/// Prints the per-file counts (run with `--nocapture` to refresh budgets).
#[test]
fn print_ui_hardcode_counts() {
    for f in ui_files() {
        let text = std::fs::read_to_string(&f).unwrap();
        let v = violations(&text);
        if v > 0 {
            println!("    (\"{}\", {}),", rel(&f), v);
        }
    }
}
