//! Blend modes of hero materials that the glTF export flattens: additive glows
//! (`F_ADDITIVE_BLEND`) would hide the face behind them as dark alpha cards, and
//! clear glass (`F_GLASS` with a near-white colour: Dynamo's visor, the watch and
//! gun glasses) would come out as an opaque shell. A tinted glass head (Viscous'
//! goo) has its eyes inside, so it is drawn see-through too.

use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HeroBlend {
    AsExported,
    Additive,
    ClearGlass,
    GooHead,
}

/// Share of a clear glass surface that stays visible.
pub(super) const CLEAR_GLASS_ALPHA: f32 = 0.12;
/// The same for a tinted glass head.
pub(super) const GOO_HEAD_ALPHA: f32 = 0.55;

pub(super) fn of(mat: &gltf::Material<'_>) -> HeroBlend {
    mat.extras()
        .as_ref()
        .and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok())
        .map(|v| from_vmat(&v["vmat"]))
        .unwrap_or(HeroBlend::AsExported)
}

fn from_vmat(vmat: &Value) -> HeroBlend {
    let flag = |k: &str| vmat["IntParams"][k].as_i64().unwrap_or(0) != 0;
    if flag("F_ADDITIVE_BLEND") {
        return HeroBlend::Additive;
    }
    if flag("F_GLASS") {
        // Other coloured glass (Viscous' body, tinted lenses) keeps its exported look.
        let rgb: Vec<f64> = vmat["VectorParams"]["TextureColor1"]
            .as_array()
            .map(|a| a.iter().take(3).filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        let (lo, hi) = rgb.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)));
        if rgb.len() == 3 && lo > 0.7 && hi - lo < 0.05 {
            return HeroBlend::ClearGlass;
        }
        if vmat["Name"].as_str().is_some_and(|n| n.ends_with("_head.vmat")) {
            return HeroBlend::GooHead;
        }
    }
    HeroBlend::AsExported
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn additive_and_clear_glass_are_recognised() {
        let glass = |c: [f64; 3]| json!({"IntParams": {"F_GLASS": 1}, "VectorParams": {"TextureColor1": c}});
        assert_eq!(from_vmat(&json!({"IntParams": {"F_ADDITIVE_BLEND": 1}})), HeroBlend::Additive);
        assert_eq!(from_vmat(&glass([0.85, 0.85, 0.85])), HeroBlend::ClearGlass);
        assert_eq!(from_vmat(&glass([0.37, 0.74, 0.39])), HeroBlend::AsExported);
        assert_eq!(from_vmat(&json!({})), HeroBlend::AsExported);
        let mut goo = glass([0.16, 0.74, 0.21]);
        goo["Name"] = json!("models/heroes_wip/viscous/materials/viscous_head.vmat");
        assert_eq!(from_vmat(&goo), HeroBlend::GooHead);
    }
}
