//! Where each hero's face points sit, so the face pins match the size and shape of
//! that head: the authored landmarks of the deadlockrigs face rules, plus our own
//! table (`face_marks.json`) for heads they do not cover and heads without a mouth.
//! Landmarks are written as Blender millimetres from the `head` joint.

use glam::Vec3;
use serde_json::Value;
use std::path::Path;

/// Head-relative points in model space (metres); side points are the left one (+x).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceMarks {
    pub lid: Vec3,
    pub brow: Vec3,
    pub brow_mid: Vec3,
    pub cheek: Vec3,
    pub corner: Vec3,
    pub lip_up: Vec3,
    pub lip_lo: Vec3,
    pub jaw: Vec3,
    /// The right-hand (-x) lid where it is not the left one mirrored (Bebop's lenses).
    pub lid_right: Vec3,
}

const OWN: &str = include_str!("face_marks.json");

fn point(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    let c = |i: usize| a.get(i).and_then(Value::as_f64).map(|x| x as f32 / 1000.0);
    // Blender (x, -forward, up) to model space (x, up, forward).
    Some(Vec3::new(c(0)?, c(2)?, -c(1)?))
}

/// `controls` of a face rule file (or an entry of our table, which has the same shape).
fn from_controls(c: &Value) -> Option<FaceMarks> {
    let l = &c["landmarks"];
    let lid = point(&l["lid"])?;
    Some(FaceMarks {
        lid,
        lid_right: point(&l["lid_right"]).map_or(lid, |p| p) * Vec3::new(-1.0, 1.0, 1.0),
        brow: point(&l["brow"])?,
        brow_mid: point(&c["brow_mid"])?,
        cheek: point(&l["cheek"])?,
        corner: point(&l["corner"])?,
        lip_up: point(&l["lipup"])?,
        lip_lo: point(&l["liplow"])?,
        jaw: point(&c["jaw"])?,
    })
}

fn own_entry(glb: &Path) -> Option<Value> {
    let stem = glb.file_stem()?.to_str()?.to_ascii_lowercase();
    serde_json::from_str::<Value>(OWN).ok()?.get(&stem).cloned()
}

/// The landmarks of the hero model at `glb`, if any are known.
pub(super) fn for_glb(glb: &Path) -> Option<FaceMarks> {
    if let Some(m) = own_entry(glb).and_then(|e| from_controls(&e)) {
        return Some(m);
    }
    from_controls(&super::face_keys::face_spec_for(glb)?.rules["controls"])
}

/// False for heads with no mouth to animate (Bebop, Mo & Krill, Dynamo, Sinclair).
pub(super) fn has_mouth(glb: &Path) -> bool {
    own_entry(glb).is_none_or(|e| e["mouth"].as_bool() != Some(false))
}

/// False for heads with no face at all (Paradox's visor).
pub(super) fn has_eyes(glb: &Path) -> bool {
    own_entry(glb).is_none_or(|e| e["eyes"].as_bool() != Some(false))
}

/// Shape keys that move a mouth.
pub(super) fn is_mouth_key(name: &str) -> bool {
    ["jaw", "mouth", "tongue"].iter().any(|p| name.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_millimetres_become_head_relative_metres() {
        let p = point(&serde_json::json!([31, -140, -31])).unwrap();
        assert!((p - Vec3::new(0.031, -0.031, 0.140)).length() < 1e-6);
    }

    #[test]
    fn own_table_parses_and_marks_mouthless_heads() {
        assert!(!has_mouth(Path::new("assets/heroes/dynamo/dynamo.glb")));
        assert!(has_mouth(Path::new("assets/heroes/haze/haze.glb")));
        assert!(!has_eyes(Path::new("chrono.glb")) && has_eyes(Path::new("dynamo.glb")));
        let table: Value = serde_json::from_str(OWN).unwrap();
        for (name, e) in table.as_object().unwrap() {
            assert!(e["landmarks"].is_null() || from_controls(e).is_some(), "{name}");
        }
    }
}
