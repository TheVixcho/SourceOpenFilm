//! Tools the program can install itself, so nobody has to download them by hand
//! or touch their PATH: Source2Viewer-CLI, ffmpeg and Python (needed), and
//! Blender (optional, only for the two-way Blender bridge).
//!
//! Each one is downloaded from its official releases (GitHub; download.blender.org
//! for Blender) into `<project>/tools/<name>/` (inside the project, never
//! anywhere else), checked against the published SHA-256, and can be updated
//! later from the same place. The program looks there first, before the PATH.
//!
//! * `release`: which release asset is the right one for this system.
//! * `blender`: the same for Blender's download server.
//! * `fetch`: download + safe extraction.
//! * `install`: the install / update steps and the version file.
//! * `trim`: drops the parts SourceOpenFilm never uses.

pub mod blender;
mod fetch;
mod install;
pub mod release;
mod trim;

pub use install::{check_latest, install, installed, Installed, Stage};
pub use release::{Os, Release};

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A tool the program can install.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    Source2Viewer,
    Ffmpeg,
    Python,
    Blender,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Source2Viewer, Tool::Ffmpeg, Tool::Python, Tool::Blender];

    /// Folder under `tools/`.
    pub fn dir_name(self) -> &'static str {
        match self {
            Tool::Source2Viewer => "source2viewer",
            Tool::Ffmpeg => "ffmpeg",
            Tool::Python => "python",
            Tool::Blender => "blender",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tool::Source2Viewer => "Source2Viewer-CLI",
            Tool::Ffmpeg => "ffmpeg",
            Tool::Python => "Python",
            Tool::Blender => "Blender",
        }
    }

    /// Where the official releases are.
    pub fn source(self) -> &'static str {
        match self {
            Tool::Source2Viewer => "github.com/ValveResourceFormat/ValveResourceFormat",
            Tool::Ffmpeg => "github.com/BtbN/FFmpeg-Builds",
            Tool::Python => "github.com/astral-sh/python-build-standalone",
            Tool::Blender => "download.blender.org/release",
        }
    }

    /// The executable inside `tools/<name>/`.
    pub fn exe_rel(self, os: Os) -> &'static str {
        match (self, os) {
            (Tool::Source2Viewer, Os::Windows) => "Source2Viewer-CLI.exe",
            (Tool::Source2Viewer, Os::Linux) => "Source2Viewer-CLI",
            (Tool::Ffmpeg, Os::Windows) => "bin/ffmpeg.exe",
            (Tool::Ffmpeg, Os::Linux) => "bin/ffmpeg",
            (Tool::Python, Os::Windows) => "python.exe",
            (Tool::Python, Os::Linux) => "bin/python3",
            (Tool::Blender, Os::Windows) => "blender.exe",
            (Tool::Blender, Os::Linux) => "blender",
        }
    }
}

/// `<root>/tools/<name>`.
pub fn dir(root: &Path, tool: Tool) -> PathBuf {
    root.join("tools").join(tool.dir_name())
}

/// The installed executable of `tool`, when it is there.
pub fn exe(root: &Path, tool: Tool) -> Option<PathBuf> {
    let os = Os::current()?;
    let p = dir(root, tool).join(tool.exe_rel(os));
    p.is_file().then_some(p)
}

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Remember the project folder, for code that has no config at hand (the
/// Python launcher).
pub fn set_root(root: &Path) {
    let _ = ROOT.set(root.to_path_buf());
}

/// The project's own Python (`tools/python`), when installed.
pub fn bundled_python() -> Option<PathBuf> {
    exe(ROOT.get()?, Tool::Python)
}
