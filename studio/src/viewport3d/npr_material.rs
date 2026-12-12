//! Per-material Deadlock NPR parameters read from the `<model>.npr_materials.json`
//! sidecar written by `scripts/extract/extract_vpk.py` (from each hero `.vmat`):
//! transmissive colour, albedo contrast/saturation/brightness, rim-light mask and
//! the solid-colour outline tint.

use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NprMaterial {
    /// `TextureNprTramsissiveColor1` (sRGB, 0 = none).
    pub(super) transmissive: [f32; 3],
    /// `g_vAlbedoContrastSaturationBrightness1`.
    pub(super) albedo_csb: [f32; 3],
    /// `TextureRimLightMask1` (average when it is a texture).
    pub(super) rim_mask: f32,
    /// `F_SOLID_COLOR_OUTLINE`: (`g_vSolidOutlineTint` sRGB, `TextureNprOutlineMask1`).
    pub(super) outline: Option<([f32; 3], f32)>,
    /// `F_DISABLE_NPR_OUTLINE`: the material has no outline at all.
    pub(super) outline_disabled: bool,
}

/// `g_vOutlineBrightColor` / `g_vOutlineDarkColor` of the game's NPR defaults (sRGB):
/// the outline of NPR materials that do not set their own tint.
pub(super) const DEFAULT_OUTLINE: [f32; 3] = [0.039216, 0.003922, 0.003922];

fn vec3(v: Option<&serde_json::Value>, default: [f32; 3]) -> [f32; 3] {
    v.and_then(|v| v.as_array())
        .filter(|a| a.len() >= 3)
        .map(|a| {
            [
                a[0].as_f64().unwrap_or(default[0] as f64) as f32,
                a[1].as_f64().unwrap_or(default[1] as f64) as f32,
                a[2].as_f64().unwrap_or(default[2] as f64) as f32,
            ]
        })
        .unwrap_or(default)
}

pub(super) fn parse_npr_materials(txt: &str) -> HashMap<String, NprMaterial> {
    let mut out = HashMap::new();
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(txt) else {
        return out;
    };
    for (name, val) in map {
        let outline = val.get("outline_tint").map(|_| {
            (
                vec3(val.get("outline_tint"), [0.1, 0.1, 0.1]),
                val.get("outline_mask").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            )
        });
        out.insert(
            name.to_ascii_lowercase(),
            NprMaterial {
                transmissive: vec3(val.get("transmissive"), [0.0; 3]),
                albedo_csb: vec3(val.get("albedo_csb"), [1.0; 3]),
                rim_mask: val.get("rim_mask").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                outline,
                outline_disabled: val.get("outline_disabled").and_then(|v| v.as_bool()).unwrap_or(false),
            },
        );
    }
    out
}

/// Load `<stem>.npr_materials.json` next to a model; empty when absent.
pub(super) fn load_npr_materials(model_path: &Path) -> HashMap<String, NprMaterial> {
    let Some(stem) = model_path.file_stem().and_then(|s| s.to_str()) else {
        return HashMap::new();
    };
    std::fs::read_to_string(model_path.with_file_name(format!("{stem}.npr_materials.json")))
        .map(|t| parse_npr_materials(&t))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sidecar_with_and_without_outline() {
        let txt = r#"{
            "HazeV2": {"transmissive": [0.33, 0.19, 0.11], "albedo_csb": [1.0, 1.12, 1.21],
                       "rim_mask": 1.0, "outline_tint": [0.45, 0.21, 0.07], "outline_mask": 1.0},
            "hazev2_headsmoke": {"transmissive": [0, 0, 0], "albedo_csb": [1, 1, 1], "rim_mask": 0.0}
        }"#;
        let m = parse_npr_materials(txt);
        let body = m["hazev2"];
        assert_eq!(body.albedo_csb, [1.0, 1.12, 1.21]);
        assert!((body.transmissive[0] - 0.33).abs() < 1e-6);
        assert_eq!(body.outline.unwrap().0, [0.45, 0.21, 0.07]);
        let smoke = m["hazev2_headsmoke"];
        assert_eq!(smoke.rim_mask, 0.0);
        assert!(smoke.outline.is_none());
        assert!(!smoke.outline_disabled);
    }

    #[test]
    fn disabled_outline_is_read_from_the_sidecar() {
        let m = parse_npr_materials(r#"{"glow": {"transmissive": [0, 0, 0], "outline_disabled": true}}"#);
        assert!(m["glow"].outline_disabled && m["glow"].outline.is_none());
    }

    #[test]
    fn missing_or_bad_sidecar_is_empty() {
        assert!(parse_npr_materials("not json").is_empty());
        assert!(load_npr_materials(Path::new("/nonexistent/x.glb")).is_empty());
    }
}
