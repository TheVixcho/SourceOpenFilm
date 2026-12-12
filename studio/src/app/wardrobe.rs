//! Characters library → one card per hero with a *Wardrobe*: a drop-down of
//! everything that hero can wear (the game model, each imported skin, and the
//! saved Composition texture looks of each). The card's thumbnail, drag and
//! double-click all use the outfit picked in the wardrobe.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::asset_library::LibPayload;
use eframe::egui;

/// Display names (heroes.json) and portrait textures (`assets/portraits/<hero slug>.png`,
/// fetched by `scripts/fetch_portraits.py`) of the Viewer's roster, loaded once.
#[derive(Default)]
pub(crate) struct RosterCache {
    names: Option<std::collections::HashMap<String, String>>,
    portraits: std::collections::HashMap<String, Option<egui::TextureHandle>>,
}

impl RosterCache {
    /// "Holliday" for the folder `astro`; the folder name capitalised when unknown.
    pub(crate) fn name(&mut self, root: &Path, hero: &str) -> String {
        let names = self.names.get_or_insert_with(|| crate::audio::catalog::hero_names(root));
        crate::audio::catalog::owner_label(hero, names)
    }

    /// The hero's portrait (`assets/portraits/<slug of its name>.png`); `None` when it
    /// was not downloaded (or cannot be read).
    pub(crate) fn portrait(&mut self, ctx: &egui::Context, root: &Path, hero: &str) -> Option<egui::TextureHandle> {
        if !self.portraits.contains_key(hero) {
            let slug = self.name(root, hero).to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("_");
            let tex = image::open(root.join("assets").join("portraits").join(format!("{slug}.png"))).ok().map(|img| {
                let img = img.to_rgba8();
                let (w, h) = img.dimensions();
                let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
                ctx.load_texture(format!("roster_{hero}"), ci, egui::TextureOptions::LINEAR)
            });
            self.portraits.insert(hero.to_string(), tex);
        }
        self.portraits[hero].clone()
    }
}

/// One choice in a hero's wardrobe.
#[derive(Clone)]
pub(crate) struct Outfit {
    /// Stable id of the choice (the glb path, or the look's folder).
    pub(crate) key: PathBuf,
    /// Shown in the drop-down; `None` = the game model ("Original").
    pub(crate) label: Option<String>,
    pub(crate) is_skin: bool,
    pub(crate) is_look: bool,
    pub(crate) glb: PathBuf,
    pub(crate) payload: LibPayload,
}

/// Hero folder name: the path component after `heroes/`.
pub(crate) fn hero_key(glb: &Path) -> String {
    let parts: Vec<String> = glb.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("heroes"))
        .and_then(|i| parts.get(i + 1).filter(|_| i + 2 < parts.len()))
        .cloned()
        .unwrap_or_else(|| glb.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string())
}

/// Groups the hero glbs into wardrobes, heroes sorted by name and the game
/// model first in each. `looks` lists the saved texture looks of a glb as
/// `(folder, name, texture_looks key)`.
pub(crate) fn build_wardrobes(
    hero_glbs: &[PathBuf],
    looks: impl Fn(&Path) -> Vec<(PathBuf, String, String)>,
) -> BTreeMap<String, Vec<Outfit>> {
    let mut out: BTreeMap<String, Vec<Outfit>> = BTreeMap::new();
    for g in hero_glbs {
        let skin = super::skin_import::skin_of(g);
        let list = out.entry(hero_key(g)).or_default();
        let skin_label = skin.as_ref().map(|(_, s)| s.replace('_', " "));
        list.push(Outfit {
            key: g.clone(),
            label: skin_label.clone(),
            is_skin: skin.is_some(),
            is_look: false,
            glb: g.clone(),
            payload: LibPayload::Model(g.clone()),
        });
        for (dir, name, key) in looks(g) {
            let label = match &skin_label {
                Some(s) => format!("{s} · {name}"),
                None => name,
            };
            list.push(Outfit {
                key: dir,
                label: Some(label),
                is_skin: skin.is_some(),
                is_look: true,
                glb: g.clone(),
                payload: LibPayload::ModelLook(g.clone(), key),
            });
        }
    }
    for list in out.values_mut() {
        // Game model first, then skins by name; each glb's looks stay right after it.
        list.sort_by(|a, b| {
            let rank = |o: &Outfit| (o.is_skin, super::skin_import::skin_of(&o.glb).map(|s| s.1), o.is_look, o.label.clone());
            rank(a).cmp(&rank(b))
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_skins_and_looks_under_one_hero() {
        let base = PathBuf::from("/r/assets/heroes/astro/astro.glb");
        let skin = PathBuf::from("/r/assets/heroes/astro/skins/holliday_noir/astro.glb");
        let other = PathBuf::from("/r/assets/heroes/haze/haze.glb");
        let w = build_wardrobes(&[skin.clone(), other.clone(), base.clone()], |g| {
            if g == base.as_path() {
                vec![(PathBuf::from("/r/look"), "red".into(), "preset:red".into())]
            } else {
                vec![]
            }
        });
        assert_eq!(w.keys().cloned().collect::<Vec<_>>(), vec!["astro".to_string(), "haze".to_string()]);
        let astro = &w["astro"];
        assert_eq!(astro.len(), 3);
        assert_eq!(astro[0].key, base);
        assert!(astro[0].label.is_none());
        assert_eq!(astro[1].label.as_deref(), Some("red"));
        assert!(astro[1].is_look);
        assert_eq!(astro[2].label.as_deref(), Some("holliday noir"));
        assert!(astro[2].is_skin);
    }

    #[test]
    fn hero_key_from_paths() {
        assert_eq!(hero_key(Path::new("/r/assets/heroes/astro/astro.glb")), "astro");
        assert_eq!(hero_key(Path::new("/r/assets/heroes/astro/skins/x/astro.glb")), "astro");
        assert_eq!(hero_key(Path::new("/r/other/thing.glb")), "thing");
    }
}
