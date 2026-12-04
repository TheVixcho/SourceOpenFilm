//! Texture looks for Editor channels: each model in the scene can wear the
//! game textures, the Composition working draft (`<model_dir>/custom/*.png`) or
//! any saved Composition preset (`custom/library/<slug>/`). Skin mods are their
//! own `.glb` (`heroes/<hero>/skins/<skin>/`), so a skin is picked by swapping
//! the channel's model, and a look is then layered on that model's textures.

use crate::composition;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Look key of the Composition working draft (`custom/*.png`).
pub const DRAFT: &str = "draft";
const PRESET_PREFIX: &str = "preset:";

pub fn preset_key(slug: &str) -> String {
    format!("{PRESET_PREFIX}{slug}")
}

/// A look the user can choose for a model: `key` is what the channel stores
/// (`None` = game textures).
#[derive(Clone, Debug, PartialEq)]
pub struct LookOption {
    pub key: Option<String>,
    pub label: String,
}

/// Looks available for `glb`: game textures, the draft (when it has edits) and
/// every saved preset.
pub fn look_options(glb: &Path, original_label: &str, draft_label: &str) -> Vec<LookOption> {
    let mut out = vec![LookOption { key: None, label: original_label.to_string() }];
    if !composition::active_working_custom_table(glb).is_empty() {
        out.push(LookOption { key: Some(DRAFT.into()), label: draft_label.to_string() });
    }
    for e in composition::list_hero_texture_library(glb) {
        out.push(LookOption { key: Some(preset_key(&e.slug)), label: e.name.clone() });
    }
    out
}

/// Texture overrides (`texture file name -> image`) of a look on `glb`.
pub fn resolve(glb: Option<&Path>, key: Option<&str>) -> HashMap<String, PathBuf> {
    let (Some(glb), Some(key)) = (glb, key) else {
        return HashMap::new();
    };
    if key == DRAFT {
        return composition::active_working_custom_table(glb);
    }
    let Some(slug) = key.strip_prefix(PRESET_PREFIX) else {
        return HashMap::new();
    };
    composition::list_hero_texture_library(glb)
        .into_iter()
        .find(|e| e.slug == slug)
        .map(|e| e.override_table())
        .unwrap_or_default()
}

/// Label of a stored look key (for collapsed combo boxes).
pub fn look_label(options: &[LookOption], key: Option<&str>) -> String {
    options
        .iter()
        .find(|o| o.key.as_deref() == key)
        .map(|o| o.label.clone())
        .unwrap_or_else(|| key.unwrap_or("").to_string())
}

/// The base model and every skin of the hero `glb` belongs to, from the local
/// model list (`(glb, label)`; base first).
pub fn hero_variants(glb: &Path, local_glbs: &[PathBuf]) -> Vec<PathBuf> {
    use crate::app::skin_import::skin_of;
    let hero = match skin_of(glb) {
        Some((hero, _)) => hero,
        None => glb.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string(),
    };
    let hero_l = hero.to_ascii_lowercase();
    let is_base = |g: &Path| {
        skin_of(g).is_none()
            && g.file_stem().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case(&hero_l)).unwrap_or(false)
            && g.to_string_lossy().replace('\\', "/").to_lowercase().contains("/heroes/")
    };
    let mut out: Vec<PathBuf> = local_glbs.iter().filter(|g| is_base(g)).cloned().collect();
    out.extend(
        local_glbs
            .iter()
            .filter(|g| skin_of(g).map(|(h, _)| h.eq_ignore_ascii_case(&hero_l)).unwrap_or(false))
            .cloned(),
    );
    if !out.iter().any(|g| g == glb) {
        out.insert(0, glb.to_path_buf());
    }
    out
}

/// Skin + texture-look pickers for the active channel (Editor → Character).
pub fn draw_look_picker(
    ui: &mut eframe::egui::Ui,
    ed: &mut super::EditorState,
    i18n: &crate::i18n::I18n,
    local_glbs: &[PathBuf],
    action: &mut super::EditorAction,
) {
    use crate::app::skin_import::{model_card_label, skin_of};
    use eframe::egui;
    let Some(glb) = ed.active_model_glb.clone() else {
        return;
    };
    if !glb.to_string_lossy().replace('\\', "/").to_lowercase().contains("/heroes/") {
        return;
    }
    let variants = hero_variants(&glb, local_glbs);
    if variants.len() > 1 {
        ui.horizontal(|ui| {
            ui.label(i18n.t("ed_skin"));
            let label = |g: &Path| match skin_of(g) {
                Some((_, skin)) => skin.replace('_', " "),
                None => i18n.t("ed_skin_default"),
            };
            egui::ComboBox::from_id_salt("ed_skin_combo")
                .selected_text(label(&glb))
                .show_ui(ui, |ui| {
                    for g in &variants {
                        if ui.selectable_label(*g == glb, label(g)).on_hover_text(model_card_label(g)).clicked() && *g != glb {
                            *action = super::EditorAction::SwapModel(g.clone());
                        }
                    }
                });
        });
    }
    let options = look_options(&glb, &i18n.t("ed_look_original"), &i18n.t("ed_look_draft"));
    if options.len() > 1 {
        let idx = ed.active_channel;
        let current = ed.channels.get(idx).and_then(|c| c.texture_look.clone());
        let mut picked: Option<Option<String>> = None;
        ui.horizontal(|ui| {
            ui.label(i18n.t("ed_look"));
            egui::ComboBox::from_id_salt("ed_look_combo")
                .selected_text(look_label(&options, current.as_deref()))
                .show_ui(ui, |ui| {
                    for o in &options {
                        if ui.selectable_label(o.key == current, &o.label).clicked() && o.key != current {
                            picked = Some(o.key.clone());
                        }
                    }
                });
        })
        .response
        .on_hover_text(i18n.t("ed_look_hint"));
        if let Some(look) = picked {
            ed.set_channel_texture_look(idx, look);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_group_base_and_skins() {
        let all: Vec<PathBuf> = [
            "/r/assets/heroes/drifter/drifter.glb",
            "/r/assets/heroes/drifter/skins/nice/drifter.glb",
            "/r/assets/heroes/haze/haze.glb",
            "/r/assets/heroes/haze/skins/red/haze.glb",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let v = hero_variants(&all[1], &all);
        assert_eq!(v, vec![all[0].clone(), all[1].clone()]);
        let v = hero_variants(&all[2], &all);
        assert_eq!(v, vec![all[2].clone(), all[3].clone()]);
    }

    #[test]
    fn resolve_unknown_is_empty() {
        assert!(resolve(None, Some(DRAFT)).is_empty());
        assert!(resolve(Some(Path::new("/nope/x.glb")), Some("preset:x")).is_empty());
        assert!(resolve(Some(Path::new("/nope/x.glb")), None).is_empty());
    }
}
