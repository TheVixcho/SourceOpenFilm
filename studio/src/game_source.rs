//! Where the game's files are read from.
//!
//! Two sources, both read only, and the user picks one (`Preference`, config
//! `game_source`):
//! - the game's own install (`<Deadlock>/game/`), read in place by
//!   Source2Viewer-CLI, so no clone is needed (60+ GB saved);
//! - the project's clone, `vpk_mirror/game/`, once the user has made it.
//! Whichever is picked, the other is the fallback when it is not available.
//!
//! Nothing is ever written to either: every output goes inside the project,
//! and writes under `steamapps` are refused (`is_under_steamapps`).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// The install's `game` folder, set from the user's Deadlock folder.
static INSTALL_GAME_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// `game` folder holding `citadel/pak01_dir.vpk` for a Deadlock folder the
/// user picked: the install root, its `game` folder, or `game/citadel` itself.
pub fn install_game_dir(deadlock_dir: &Path) -> Option<PathBuf> {
    let d = deadlock_dir;
    [d.join("game"), d.to_path_buf(), d.parent().map(Path::to_path_buf).unwrap_or_default()]
        .into_iter()
        .find(|g| g.join("citadel/pak01_dir.vpk").is_file())
}

/// The Deadlock folder `INSTALL_GAME_DIR` was last resolved from.
static LAST_SETTING: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Remember the user's Deadlock folder (call when the setting changes).
pub fn set_install_dir(deadlock_dir: &Path) {
    let dir = install_game_dir(deadlock_dir);
    if let Ok(mut w) = INSTALL_GAME_DIR.write() {
        *w = dir;
    }
    if let Ok(mut w) = LAST_SETTING.write() {
        *w = Some(deadlock_dir.to_path_buf());
    }
}

/// True when `deadlock_dir` differs from the folder last given to
/// [`set_install_dir`] (the setting was edited since).
pub fn install_setting_changed(deadlock_dir: &Path) -> bool {
    LAST_SETTING.read().map(|l| l.as_deref() != Some(deadlock_dir)).unwrap_or(true)
}

/// Which source the user wants the game files read from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preference {
    /// Not chosen yet (old configs): the clone when it exists, else the install.
    Auto,
    /// The game's own folder, read in place.
    Install,
    /// The clone in `vpk_mirror/`.
    Clone,
}

impl Preference {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "install" => Self::Install,
            "clone" => Self::Clone,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Install => "install",
            Self::Clone => "clone",
        }
    }
}

static PREFERENCE: RwLock<Preference> = RwLock::new(Preference::Auto);

/// Remember the user's choice (call when the setting changes).
pub fn set_preference(p: Preference) {
    if let Ok(mut w) = PREFERENCE.write() {
        *w = p;
    }
}

/// The clone's `game` folder, when a clone exists.
pub fn clone_game_dir(root: &Path) -> Option<PathBuf> {
    let g = root.join("vpk_mirror/game");
    g.join("citadel/pak01_dir.vpk").is_file().then_some(g)
}

/// The `game` folder to read from: the user's pick, else the other source.
pub fn game_dir(root: &Path) -> Option<PathBuf> {
    let clone = clone_game_dir(root);
    let install = INSTALL_GAME_DIR.read().ok().and_then(|g| g.clone());
    match PREFERENCE.read().map(|p| *p).unwrap_or(Preference::Auto) {
        Preference::Install => install.or(clone),
        Preference::Clone | Preference::Auto => clone.or(install),
    }
}

/// True when the files are being read from the clone (not the install).
pub fn using_clone(root: &Path) -> bool {
    let g = game_dir(root);
    g.is_some() && g == clone_game_dir(root)
}

/// `game/citadel` (pass to Source2Viewer's `--game`).
pub fn citadel_dir(root: &Path) -> Option<PathBuf> {
    game_dir(root).map(|g| g.join("citadel"))
}

/// The base package, `game/citadel/pak01_dir.vpk`.
pub fn base_vpk(root: &Path) -> Option<PathBuf> {
    citadel_dir(root).map(|c| c.join("pak01_dir.vpk"))
}

/// The folder of the map packages, `game/citadel/maps`.
pub fn maps_dir(root: &Path) -> Option<PathBuf> {
    citadel_dir(root).map(|c| c.join("maps"))
}

/// True for any path inside a Steam library: never write there.
pub fn is_under_steamapps(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("steamapps"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_game_dir_from_any_level() {
        let t = std::env::temp_dir().join(format!("sof_game_source_{}", std::process::id()));
        let citadel = t.join("Deadlock/game/citadel");
        std::fs::create_dir_all(&citadel).unwrap();
        std::fs::write(citadel.join("pak01_dir.vpk"), b"").unwrap();
        let want = Some(t.join("Deadlock/game"));
        assert_eq!(install_game_dir(&t.join("Deadlock")), want);
        assert_eq!(install_game_dir(&t.join("Deadlock/game")), want);
        assert_eq!(install_game_dir(&citadel), want);
        assert_eq!(install_game_dir(&t), None);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn preference_picks_the_source_and_falls_back() {
        let t = std::env::temp_dir().join(format!("sof_game_pref_{}", std::process::id()));
        for d in ["Deadlock/game/citadel", "root/vpk_mirror/game/citadel"] {
            std::fs::create_dir_all(t.join(d)).unwrap();
            std::fs::write(t.join(d).join("pak01_dir.vpk"), b"").unwrap();
        }
        let root = t.join("root");
        set_install_dir(&t.join("Deadlock"));
        set_preference(Preference::Install);
        assert!(!using_clone(&root));
        set_preference(Preference::Clone);
        assert!(using_clone(&root));
        // No clone yet: the install is read meanwhile.
        let _ = std::fs::remove_dir_all(root.join("vpk_mirror"));
        assert!(!using_clone(&root) && game_dir(&root).is_some());
        assert_eq!(Preference::parse("clone"), Preference::Clone);
        assert_eq!(Preference::parse("whatever"), Preference::Auto);
        set_preference(Preference::Auto);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn steamapps_paths() {
        assert!(is_under_steamapps(Path::new("/home/u/.steam/steam/SteamApps/common/Deadlock/game")));
        assert!(!is_under_steamapps(Path::new("/home/u/SourceOpenFilm/assets")));
    }
}
