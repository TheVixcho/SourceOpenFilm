//! Blender is not released on GitHub: the newest stable build of the supported
//! major version is read from the official download server
//! (download.blender.org/release/), with the SHA-256 Blender publishes beside
//! it. Only run when the user asks for Blender: it is an optional bridge.

use super::fetch;
use super::release::{Asset, Os, Release};

/// Major version the project's Blender scripts and add-on are written for.
pub const MAJOR: u32 = 5;
/// Where releases are listed (also shown to the user as the source).
pub const RELEASES: &str = "https://download.blender.org/release/";

/// The newest release of the [`MAJOR`] line that has a build for `os`.
pub fn latest(os: Os) -> Result<Release, String> {
    let index = fetch::get_text(RELEASES)?;
    for minor in minors(&index) {
        let folder = format!("{RELEASES}Blender{MAJOR}.{minor}/");
        let listing = fetch::get_text(&folder)?;
        // A folder can exist before its first final build for this system.
        let Some(version) = newest_version(&listing, os) else { continue };
        let name = asset_name(&version, os);
        let sums = fetch::get_text(&format!("{folder}blender-{version}.sha256"))?;
        let sha256 = sha_of(&sums, &name).ok_or_else(|| format!("no SHA-256 published for {name}"))?;
        let url = format!("{folder}{name}");
        let asset = Asset { name, url, size: 0, sha256: Some(sha256) };
        return Ok(Release { tag: version.clone(), label: version, asset });
    }
    Err(format!("no Blender {MAJOR}.x build for this system at {RELEASES}"))
}

fn asset_name(version: &str, os: Os) -> String {
    format!("blender-{version}{}", suffix(os))
}

fn suffix(os: Os) -> &'static str {
    match os {
        Os::Windows => "-windows-x64.zip",
        Os::Linux => "-linux-x64.tar.xz",
    }
}

/// Minor versions with a `Blender<MAJOR>.<minor>/` folder, newest first.
fn minors(index: &str) -> Vec<u32> {
    let mut out: Vec<u32> = index
        .split(&format!("Blender{MAJOR}."))
        .skip(1)
        .filter_map(|rest| {
            let (digits, after) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit())?);
            after.starts_with('/').then(|| digits.parse().ok())?
        })
        .collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out.dedup();
    out
}

/// Highest `X.Y.Z` with a final build for `os` in a release folder listing
/// (alpha, beta and candidate builds have other names and are ignored).
fn newest_version(listing: &str, os: Os) -> Option<String> {
    let tail = suffix(os);
    listing
        .split("blender-")
        .skip(1)
        .filter_map(|rest| {
            let version = &rest[..rest.find(tail)?];
            let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
            (parts.len() == 3 && parts[0] == MAJOR).then(|| (parts, version.to_string()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, v)| v)
}

/// The hash of `name` in a `sha256sum` style file.
fn sha_of(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let (hash, file) = (it.next()?, it.next()?);
        (file.trim_start_matches('*') == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"<a href="Blender2.93/">Blender2.93/</a>
<a href="Blender4.5/">Blender4.5/</a>
<a href="Blender5.0/">Blender5.0/</a>
<a href="Blender5.10/">Blender5.10/</a>
<a href="Blender5.2/">Blender5.2/</a>
<a href="BlenderBenchmark2.0/">BlenderBenchmark2.0/</a>"#;

    const LISTING: &str = r#"<a href="blender-5.0.0-linux-x64.tar.xz">blender-5.0.0-linux-x64.tar.xz</a>  10-Nov-2025  390M
<a href="blender-5.0.10-linux-x64.tar.xz">blender-5.0.10-linux-x64.tar.xz</a>  10-Jan-2026  390M
<a href="blender-5.0.9-linux-x64.tar.xz">blender-5.0.9-linux-x64.tar.xz</a>  10-Dec-2025  390M
<a href="blender-5.0.11-windows-x64.zip">blender-5.0.11-windows-x64.zip</a>  10-Feb-2026  400M
<a href="blender-5.0.10-macos-arm64.dmg">blender-5.0.10-macos-arm64.dmg</a>
<a href="blender-5.0.10.sha256">blender-5.0.10.sha256</a>"#;

    #[test]
    fn folders_of_the_major_newest_first() {
        assert_eq!(minors(INDEX), vec![10, 2, 0]);
        assert!(minors("<html></html>").is_empty());
    }

    #[test]
    fn newest_patch_per_system() {
        assert_eq!(newest_version(LISTING, Os::Linux).as_deref(), Some("5.0.10"));
        assert_eq!(newest_version(LISTING, Os::Windows).as_deref(), Some("5.0.11"));
        assert_eq!(newest_version("blender-5.1.0-alpha+main-linux-x64.tar.xz", Os::Linux), None);
    }

    #[test]
    fn hash_of_the_exact_file() {
        let h = "a".repeat(64);
        let sums = format!("{h}  blender-5.0.1-linux-x64.tar.xz\n{}  blender-5.0.1-windows-x64.zip\n", "B".repeat(64));
        assert_eq!(sha_of(&sums, "blender-5.0.1-linux-x64.tar.xz"), Some(h));
        assert_eq!(sha_of(&sums, "blender-5.0.1-windows-x64.zip"), Some("b".repeat(64)));
        assert_eq!(sha_of(&sums, "blender-5.0.1-macos-arm64.dmg"), None);
        assert_eq!(sha_of("<html>not found</html> x", "x"), None);
    }
}
