//! Which file of a tool's latest GitHub release is the right one for this system.

use super::Tool;
use serde_json::Value;

/// Operating systems the tools are installed on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Os {
    Windows,
    Linux,
}

impl Os {
    /// `None` on systems without prebuilt tools (install them by hand there).
    pub fn current() -> Option<Os> {
        if cfg!(target_os = "windows") {
            Some(Os::Windows)
        } else if cfg!(target_os = "linux") {
            Some(Os::Linux)
        } else {
            None
        }
    }
}

/// Python line the project's scripts run on.
pub const PYTHON_LINE: &str = "3.12";

/// One downloadable file of a release.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lower-case hex SHA-256 as published by GitHub (`digest` field), if any.
    pub sha256: Option<String>,
}

/// The latest release of a tool, reduced to the asset for this system.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    /// Short text for the user ("21.2", "3.12.16", "2026-12-11 12:45").
    pub label: String,
    pub asset: Asset,
}

/// What to show for a release: the tag, or the date / version that says more.
fn label_of(tool: Tool, tag: &str, release_name: &str, asset: &str) -> String {
    match tool {
        Tool::Python => asset.strip_prefix("cpython-").and_then(|r| r.split('+').next()).unwrap_or(tag).to_string(),
        Tool::Ffmpeg => release_name.split_once('(').and_then(|(_, r)| r.split_once(')')).map_or(tag, |(d, _)| d).to_string(),
        Tool::Source2Viewer | Tool::Blender => tag.to_string(),
    }
}

/// True when `name` is the file this system needs for `tool`.
fn wanted(tool: Tool, os: Os, name: &str) -> bool {
    match (tool, os) {
        (Tool::Source2Viewer, Os::Windows) => name == "cli-windows-x64.zip",
        (Tool::Source2Viewer, Os::Linux) => name == "cli-linux-x64.zip",
        (Tool::Ffmpeg, Os::Windows) => name == "ffmpeg-master-latest-win64-gpl.zip",
        (Tool::Ffmpeg, Os::Linux) => name == "ffmpeg-master-latest-linux64-gpl.tar.xz",
        (Tool::Python, os) => {
            let tail = match os {
                Os::Windows => "-x86_64-pc-windows-msvc-install_only_stripped.tar.gz",
                Os::Linux => "-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz",
            };
            name.starts_with(&format!("cpython-{PYTHON_LINE}.")) && name.ends_with(tail)
        }
        // Not released on GitHub (see `tools::blender`).
        (Tool::Blender, _) => false,
    }
}

/// Reads GitHub's `releases/latest` JSON.
pub fn parse_release(tool: Tool, os: Os, json: &Value) -> Result<Release, String> {
    let tag = json["tag_name"].as_str().ok_or("the release has no tag")?.to_string();
    let assets = json["assets"].as_array().ok_or("the release has no files")?;
    let mut found: Vec<Asset> = assets
        .iter()
        .filter_map(|a| {
            let name = a["name"].as_str()?;
            if !wanted(tool, os, name) {
                return None;
            }
            Some(Asset {
                name: name.to_string(),
                url: a["browser_download_url"].as_str()?.to_string(),
                size: a["size"].as_u64().unwrap_or(0),
                sha256: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|h| h.to_ascii_lowercase()),
            })
        })
        .collect();
    // Several patch versions of one line: the newest name.
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let asset = found.pop().ok_or_else(|| format!("no {} file for this system in release {tag}", tool.title()))?;
    let label = label_of(tool, &tag, json["name"].as_str().unwrap_or(""), &asset.name);
    Ok(Release { tag, label, asset })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asset(name: &str) -> Value {
        json!({"name": name, "browser_download_url": format!("https://example/{name}"), "size": 10, "digest": "sha256:ABCDEF"})
    }

    #[test]
    fn picks_the_file_for_each_tool_and_system() {
        let s2v = json!({"tag_name": "21.2", "assets": [asset("cli-linux-x64.zip"), asset("cli-windows-x64.zip"), asset("cli-windows-arm64.zip")]});
        assert_eq!(parse_release(Tool::Source2Viewer, Os::Windows, &s2v).unwrap().asset.name, "cli-windows-x64.zip");
        assert_eq!(parse_release(Tool::Source2Viewer, Os::Linux, &s2v).unwrap().asset.name, "cli-linux-x64.zip");
        let r = parse_release(Tool::Source2Viewer, Os::Linux, &s2v).unwrap();
        assert_eq!((r.tag.as_str(), r.asset.sha256.as_deref()), ("21.2", Some("abcdef")));

        let ff = json!({"tag_name": "latest", "name": "Latest Auto-Build (2026-12-11 12:45)", "assets": [asset("ffmpeg-master-latest-win64-gpl.zip"), asset("ffmpeg-master-latest-win64-gpl-shared.zip"), asset("ffmpeg-master-latest-linux64-gpl.tar.xz")]});
        assert_eq!(parse_release(Tool::Ffmpeg, Os::Windows, &ff).unwrap().asset.name, "ffmpeg-master-latest-win64-gpl.zip");
        assert_eq!(parse_release(Tool::Ffmpeg, Os::Linux, &ff).unwrap().asset.name, "ffmpeg-master-latest-linux64-gpl.tar.xz");
        assert_eq!(parse_release(Tool::Ffmpeg, Os::Linux, &ff).unwrap().label, "2026-12-11 12:45");
    }

    #[test]
    fn python_takes_the_newest_patch_of_the_line() {
        let py = json!({"tag_name": "20261211", "assets": [
            asset("cpython-3.12.15+20261211-x86_64-pc-windows-msvc-install_only_stripped.tar.gz"),
            asset("cpython-3.12.16+20261211-x86_64-pc-windows-msvc-install_only_stripped.tar.gz"),
            asset("cpython-3.12.16+20261211-x86_64-pc-windows-msvc-install_only.tar.gz"),
            asset("cpython-3.13.18+20261211-x86_64-pc-windows-msvc-install_only_stripped.tar.gz"),
            asset("cpython-3.12.16+20261211-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz")]});
        assert!(parse_release(Tool::Python, Os::Windows, &py).unwrap().asset.name.starts_with("cpython-3.12.16"));
        assert!(parse_release(Tool::Python, Os::Linux, &py).unwrap().asset.name.contains("linux-gnu"));
        assert_eq!(parse_release(Tool::Python, Os::Windows, &py).unwrap().label, "3.12.16");
    }

    #[test]
    fn missing_file_is_an_error() {
        let none = json!({"tag_name": "1", "assets": []});
        assert!(parse_release(Tool::Ffmpeg, Os::Linux, &none).is_err());
        assert!(parse_release(Tool::Ffmpeg, Os::Linux, &json!({})).is_err());
    }
}
