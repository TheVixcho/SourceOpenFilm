//! The game's sounds (`sounds/**/*.vsnd_c` in the cloned `pak01_dir.vpk`):
//! a cached index grouped by kind (dialogue per hero, abilities, weapons,
//! music…) and on-demand extraction to `assets/sounds/` as the original
//! mp3 / wav through Source2Viewer-CLI. The VPK is only read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SoundGroup {
    Dialogue,
    Abilities,
    Weapons,
    Music,
    Ambience,
    Ui,
    Player,
    Npc,
    World,
    Other,
}

impl SoundGroup {
    pub const ALL: [SoundGroup; 10] = [
        SoundGroup::Dialogue,
        SoundGroup::Abilities,
        SoundGroup::Weapons,
        SoundGroup::Music,
        SoundGroup::Ambience,
        SoundGroup::Ui,
        SoundGroup::Player,
        SoundGroup::Npc,
        SoundGroup::World,
        SoundGroup::Other,
    ];

    pub fn i18n_key(self) -> &'static str {
        match self {
            SoundGroup::Dialogue => "snd_grp_dialogue",
            SoundGroup::Abilities => "snd_grp_abilities",
            SoundGroup::Weapons => "snd_grp_weapons",
            SoundGroup::Music => "snd_grp_music",
            SoundGroup::Ambience => "snd_grp_ambience",
            SoundGroup::Ui => "snd_grp_ui",
            SoundGroup::Player => "snd_grp_player",
            SoundGroup::Npc => "snd_grp_npc",
            SoundGroup::World => "snd_grp_world",
            SoundGroup::Other => "snd_grp_other",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundEntry {
    /// Internal VPK path (`sounds/vo/haze/haze_happy_04.vsnd_c`).
    pub vpk_path: String,
    pub group: SoundGroup,
    /// Folder under the group (hero codename for dialogue / abilities).
    pub owner: String,
    /// Readable name (file stem without the hero prefix, codenames → names).
    pub name: String,
}

/// `codename -> display name` of every hero (`data/deadlockrigs/heroes.json`).
pub fn hero_names(root: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(dir) = crate::viewport3d::face_keys::rig_data_dir(root) else {
        return out;
    };
    let Ok(raw) = std::fs::read_to_string(dir.join("heroes.json")) else {
        return out;
    };
    if let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(&raw) {
        for h in list {
            if let (Some(code), Some(name)) = (h["codename"].as_str(), h["name"].as_str()) {
                out.entry(code.to_string()).or_insert_with(|| name.to_string());
                // The model folder too (`models/heroes_staging/archer/…` → Grey Talon).
                if let Some(folder) = h["model"].as_str().and_then(|m| m.split('/').nth(2)).filter(|f| !f.contains('.')) {
                    out.entry(folder.to_string()).or_insert_with(|| name.to_string());
                }
            }
        }
    }
    out
}

/// Display name of a folder owner (hero name for codenames).
pub fn owner_label(owner: &str, heroes: &HashMap<String, String>) -> String {
    if let Some(n) = heroes.get(owner) {
        return n.clone();
    }
    let s = owner.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// Classify one internal path (`None` for non-sound entries).
pub fn classify(vpk_path: &str, heroes: &HashMap<String, String>) -> Option<SoundEntry> {
    let p = vpk_path.trim();
    let rest = p.strip_prefix("sounds/")?;
    let stem_path = rest.strip_suffix(".vsnd_c")?;
    let parts: Vec<&str> = stem_path.split('/').collect();
    let group = match parts.first().copied().unwrap_or("") {
        "vo" => SoundGroup::Dialogue,
        "abilities" => SoundGroup::Abilities,
        "weapons" => SoundGroup::Weapons,
        "music" => SoundGroup::Music,
        "ambience" | "ambient" => SoundGroup::Ambience,
        "ui" | "hit_indicators" => SoundGroup::Ui,
        "player" | "cosmetics" => SoundGroup::Player,
        "npc" => SoundGroup::Npc,
        "world" | "physics" | "gameplay" | "environmental_hazard" | "mods" => SoundGroup::World,
        _ => SoundGroup::Other,
    };
    let owner = if parts.len() > 2 { parts[1].to_string() } else { String::new() };
    let stem = parts.last().copied().unwrap_or(stem_path);
    let stem = stem.strip_prefix(&format!("{owner}_")).unwrap_or(stem);
    let name = stem
        .split('_')
        .filter(|t| !t.is_empty())
        .map(|t| if group == SoundGroup::Dialogue { heroes.get(t).cloned().unwrap_or_else(|| t.to_string()) } else { t.to_string() })
        .collect::<Vec<_>>()
        .join(" ");
    Some(SoundEntry { vpk_path: p.to_string(), group, owner, name })
}

/// The base package to read: the clone, else the game's install (read only).
pub fn base_vpk(root: &Path) -> PathBuf {
    crate::game_source::base_vpk(root).unwrap_or_else(|| root.join("vpk_mirror/game/citadel/pak01_dir.vpk"))
}

fn index_cache(root: &Path) -> PathBuf {
    root.join("assets/_raw/sound_index.txt")
}

fn mtime_secs(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Every `sounds/**.vsnd_c` of the base VPK. Listed once with the CLI and
/// cached in `assets/_raw/sound_index.txt` (refreshed when the clone changes).
pub fn load_index(root: &Path, cli: &Path) -> Result<Vec<String>, String> {
    let vpk = base_vpk(root);
    if !vpk.is_file() {
        return Err("No Deadlock game files: set your Deadlock folder (Home or Settings → Paths).".into());
    }
    let stamp = mtime_secs(&vpk).to_string();
    let cache = index_cache(root);
    if let Ok(raw) = std::fs::read_to_string(&cache) {
        let mut lines = raw.lines();
        if lines.next() == Some(stamp.as_str()) {
            return Ok(lines.map(str::to_string).collect());
        }
    }
    let out = Command::new(cli)
        .arg("-i")
        .arg(&vpk)
        .args(["-l", "-e", "vsnd_c"])
        .output()
        .map_err(|e| format!("Source2Viewer-CLI: {e}"))?;
    if !out.status.success() {
        return Err(format!("Source2Viewer-CLI failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let list: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split(" CRC:").next())
        .map(str::trim)
        .filter(|p| p.starts_with("sounds/") && p.ends_with(".vsnd_c"))
        .map(str::to_string)
        .collect();
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&cache, format!("{stamp}\n{}", list.join("\n")));
    Ok(list)
}

/// `assets/sounds/<path under sounds/ without extension>`.
fn extracted_stem(root: &Path, vpk_path: &str) -> Option<PathBuf> {
    let rel = vpk_path.strip_prefix("sounds/")?.strip_suffix(".vsnd_c")?;
    if rel.split('/').any(|c| c == ".." || c.is_empty()) {
        return None;
    }
    Some(root.join("assets/sounds").join(rel))
}

/// The extracted file of a sound, when it was already extracted.
pub fn extracted_path(root: &Path, vpk_path: &str) -> Option<PathBuf> {
    let stem = extracted_stem(root, vpk_path)?;
    super::AUDIO_EXTS
        .iter()
        .map(|e| stem.with_extension(e))
        .find(|p| p.is_file())
}

/// Extract one sound to `assets/sounds/` in its original format (mp3 / wav)
/// and return the file. Cheap (~0.2 s), so it runs on demand.
pub fn extract(root: &Path, cli: &Path, vpk_path: &str) -> Result<PathBuf, String> {
    if let Some(p) = extracted_path(root, vpk_path) {
        return Ok(p);
    }
    let stem = extracted_stem(root, vpk_path).ok_or_else(|| format!("Not a sound: {vpk_path}"))?;
    let vpk = base_vpk(root);
    let game = vpk.parent().map(Path::to_path_buf).unwrap_or_default();
    let stage = root.join("assets/_raw/_snd_stage").join(format!(
        "{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let result = (|| {
        let out = Command::new(cli)
            .arg("-i")
            .arg(&vpk)
            .arg("--vpk_filepath")
            .arg(vpk_path)
            .arg("-d")
            .arg("-o")
            .arg(&stage)
            .arg("--game")
            .arg(&game)
            .output()
            .map_err(|e| format!("Source2Viewer-CLI: {e}"))?;
        let produced = find_audio(&stage).ok_or_else(|| {
            let err = String::from_utf8_lossy(&out.stderr);
            format!("No audio decoded from {vpk_path}: {}", err.trim().lines().last().unwrap_or("unknown format"))
        })?;
        let ext = produced.extension().and_then(|e| e.to_str()).unwrap_or("wav").to_ascii_lowercase();
        let dst = stem.with_extension(ext);
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        if std::fs::rename(&produced, &dst).is_err() {
            std::fs::copy(&produced, &dst).map_err(|e| e.to_string())?;
        }
        Ok(dst)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn find_audio(dir: &Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_audio(&p) {
                return Some(f);
            }
        } else if super::is_audio_file(&p) {
            return Some(p);
        }
    }
    None
}

/// Copy a user's own audio file into `assets/sounds/custom/` (kept inside the
/// project) and return the copy.
pub fn import_file(root: &Path, src: &Path) -> Result<PathBuf, String> {
    if !super::is_audio_file(src) {
        return Err(format!("Unsupported audio file: {}", src.display()));
    }
    let dir = root.join("assets/sounds/custom");
    if src.starts_with(&dir) {
        return Ok(src.to_path_buf());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = src.file_name().ok_or("No file name")?;
    let dst = dir.join(name);
    std::fs::copy(src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heroes() -> HashMap<String, String> {
        [("haze", "Haze"), ("forge", "McGinnis")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn classify_dialogue_names_heroes() {
        let e = classify("sounds/vo/haze/haze_ally_forge_wall_stun_kill_03.vsnd_c", &heroes()).unwrap();
        assert_eq!(e.group, SoundGroup::Dialogue);
        assert_eq!(e.owner, "haze");
        assert_eq!(e.name, "ally McGinnis wall stun kill 03");
        let e = classify("sounds/vo/haze/emote/haze_pain_big_05.vsnd_c", &heroes()).unwrap();
        assert_eq!((e.owner.as_str(), e.name.as_str()), ("haze", "pain big 05"));
    }

    #[test]
    fn classify_groups() {
        let h = heroes();
        assert_eq!(classify("sounds/music/a/b.vsnd_c", &h).unwrap().group, SoundGroup::Music);
        assert_eq!(classify("sounds/ambient/x.vsnd_c", &h).unwrap().group, SoundGroup::Ambience);
        assert_eq!(classify("sounds/ambient/x.vsnd_c", &h).unwrap().owner, "");
        assert_eq!(classify("sounds/test/x.vsnd_c", &h).unwrap().group, SoundGroup::Other);
        assert!(classify("models/x.vsnd_c", &h).is_none());
        assert!(classify("sounds/x.vtex_c", &h).is_none());
    }

    #[test]
    fn extracted_paths_stay_in_assets() {
        let root = Path::new("/r");
        assert_eq!(
            extracted_stem(root, "sounds/vo/haze/a_01.vsnd_c"),
            Some(PathBuf::from("/r/assets/sounds/vo/haze/a_01"))
        );
        assert_eq!(extracted_stem(root, "sounds/../../etc/x.vsnd_c"), None);
        assert_eq!(owner_label("rat_king", &HashMap::new()), "Rat king");
    }

    /// Needs the cloned VPK + Source2Viewer-CLI: `cargo test real_sound -- --ignored`.
    #[test]
    #[ignore]
    fn real_sound_extract_and_decode() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let cli = root.join("tools/source2viewer/Source2Viewer-CLI");
        let list = load_index(root, &cli).unwrap();
        assert!(list.len() > 1000, "{}", list.len());
        let h = hero_names(root);
        let vo = list.iter().filter_map(|p| classify(p, &h)).find(|e| e.group == SoundGroup::Dialogue && e.owner == "haze").unwrap();
        let file = extract(root, &cli, &vo.vpk_path).unwrap();
        assert!(file.starts_with(root.join("assets/sounds/vo/haze")), "{}", file.display());
        let info = crate::audio::analyze(&file).unwrap();
        eprintln!("{} -> {} ({:.2}s, {} peaks)", vo.vpk_path, file.display(), info.duration_s, info.peaks.len());
        assert!(info.duration_s > 0.1 && info.peaks.iter().any(|p| *p > 0.01));
    }
}
