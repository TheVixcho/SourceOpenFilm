use std::collections::HashMap;
use std::fs;
use std::path::Path;

const EMBEDDED_EN: &str = include_str!("../../config/i18n/en.json");

#[derive(Debug, Clone)]
pub struct LangOption {
    pub code: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct I18n {
    pub current_code: String,
    pub available: Vec<LangOption>,
    fallback: HashMap<String, String>,
    active: HashMap<String, String>,
}

impl I18n {
    pub fn load(project_root: &Path, preferred_code: &str) -> Self {
        let fallback: HashMap<String, String> =
            serde_json::from_str(EMBEDDED_EN).unwrap_or_default();

        let mut i18n = Self {
            current_code: preferred_code.to_string(),
            available: Vec::new(),
            fallback,
            active: HashMap::new(),
        };
        i18n.scan_languages(project_root);
        i18n.set_language(project_root, preferred_code);
        i18n
    }

    pub fn scan_languages(&mut self, project_root: &Path) {
        let dir = project_root.join("config").join("i18n");
        let mut langs = Vec::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let Some(code) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let label = fs::read_to_string(&path)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
                    .and_then(|map| map.get("_meta_name").cloned())
                    .unwrap_or_else(|| code.to_uppercase());
                langs.push(LangOption {
                    code: code.to_string(),
                    label,
                });
            }
        }
        langs.sort_by(|a, b| a.code.cmp(&b.code));
        if langs.is_empty() {
            langs.push(LangOption {
                code: "en".to_string(),
                label: "English".to_string(),
            });
        }
        self.available = langs;
    }

    pub fn set_language(&mut self, project_root: &Path, code: &str) {
        let path = project_root
            .join("config")
            .join("i18n")
            .join(format!("{}.json", code));
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
                self.active = map;
                self.current_code = code.to_string();
                return;
            }
        }
        self.active = self.fallback.clone();
        self.current_code = "en".to_string();
    }

    pub fn t(&self, key: &str) -> String {
        self.active
            .get(key)
            .or_else(|| self.fallback.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    pub fn tf(&self, key: &str, var: &str, val: impl std::fmt::Display) -> String {
        self.t(key).replace(&format!("{{{}}}", var), &val.to_string())
    }
}
