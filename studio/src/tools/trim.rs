//! Cuts an unpacked tool down to what SourceOpenFilm uses. The list lives in
//! `scripts/tool_trim.json`, shared with the release packaging
//! (`packaging/bundle_tools.py`, which matches the patterns the same way).

use super::Tool;
use std::fs;
use std::path::{Path, PathBuf};

/// The patterns of `tool` (none when the list is missing or does not name it).
fn patterns(root: &Path, tool: Tool) -> Vec<String> {
    let read = || -> Option<serde_json::Value> {
        serde_json::from_str(&fs::read_to_string(root.join("scripts/tool_trim.json")).ok()?).ok()
    };
    read()
        .and_then(|v| v[tool.dir_name()].as_array().cloned())
        .map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Delete what `tool`'s patterns match under `dir`. Best effort: what cannot be
/// removed stays. Returns how many files or folders went.
pub fn apply(root: &Path, tool: Tool, dir: &Path) -> usize {
    let mut removed = 0;
    for pattern in patterns(root, tool) {
        let segments: Vec<&str> = pattern.split('/').collect();
        let mut found = Vec::new();
        collect(dir, &segments, &mut found);
        for p in found {
            // `symlink_metadata`: a link is removed itself, never followed.
            let done = match fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() => fs::remove_dir_all(&p).is_ok(),
                Ok(_) => fs::remove_file(&p).is_ok(),
                Err(_) => false,
            };
            removed += usize::from(done);
        }
    }
    removed
}

/// Entries under `dir` matching `segments`. Only names read from disk are
/// joined, so a pattern can never leave `dir`.
fn collect(dir: &Path, segments: &[&str], out: &mut Vec<PathBuf>) {
    let Some((&segment, rest)) = segments.split_first() else { return };
    let Ok(entries) = fs::read_dir(dir) else { return };
    let entries: Vec<_> = entries.flatten().collect();
    if segment == "**" {
        // Zero folders here, or one more level down.
        collect(dir, rest, out);
        for e in &entries {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                collect(&e.path(), segments, out);
            }
        }
        return;
    }
    for e in entries {
        if !matches(segment, &e.file_name().to_string_lossy()) {
            continue;
        }
        if rest.is_empty() {
            out.push(e.path());
        } else if e.file_type().is_ok_and(|t| t.is_dir()) {
            collect(&e.path(), rest, out);
        }
    }
}

/// `*` wildcard within one file name.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((head, tail)) => name.strip_prefix(head).is_some_and(|rest| {
            (0..=rest.len()).filter(|i| rest.is_char_boundary(*i)).any(|i| matches(tail, &rest[i..]))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_within_a_name() {
        assert!(matches("tcl*", "tcl8.6") && matches("python3.*", "python3.12") && matches("_tkinter*", "_tkinter.so"));
        assert!(matches("test", "test") && !matches("test", "tests") && !matches("lib/x", "x"));
        assert!(!matches("thread*", "Threading"));
    }

    #[test]
    fn removes_only_what_the_shipped_list_names() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let t = std::env::temp_dir().join(format!("sof_trim_{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let gone = ["lib/python3.12/test/a.py", "lib/python3.12/site-packages/numpy/core/tests/t.py", "lib/python3.12/json/__pycache__/x.pyc", "include/h.h", "lib/tcl8.6/x"];
        let kept = ["bin/python3", "lib/python3.12/threading.py", "lib/python3.12/site-packages/numpy/testing/a.py", "lib/python3.12/json/__init__.py", "lib/threading.py"];
        for f in gone.iter().chain(&kept) {
            fs::create_dir_all(t.join(f).parent().unwrap()).unwrap();
            fs::write(t.join(f), b"x").unwrap();
        }
        assert!(apply(root, Tool::Python, &t) >= gone.len());
        for f in gone {
            assert!(!t.join(f).exists(), "{f} should be gone");
        }
        for f in kept {
            assert!(t.join(f).exists(), "{f} should stay");
        }
        // Blender is never trimmed.
        assert_eq!(apply(root, Tool::Blender, &t), 0);
        let _ = fs::remove_dir_all(&t);
    }
}
