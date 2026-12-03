//! ARKit-style face controls on top of the studio's facial deformer.
//!
//! The 52 ARKit channel names, the expression presets and the viseme presets
//! are ported from deadlockrigs' `tools/expressions.py`
//! (https://github.com/Sirsyorrz/deadlockrigs, GPL-3.0-or-later).
//! `to_facial_pose` maps a set of ARKit weights onto `FacialPose`, the
//! parameters our GPU face deformer and facial bones understand; channels the
//! deformer has no dedicated shape for (tongue, lip rolls) are approximated.

use super::FacialPose;
use std::collections::BTreeMap;

/// ARKit channel weights (0..1), by channel name.
pub type ArkitWeights = BTreeMap<String, f32>;

pub const ARKIT: [&str; 52] = [
    "eyeBlinkLeft", "eyeBlinkRight", "eyeWideLeft", "eyeWideRight", "eyeSquintLeft", "eyeSquintRight",
    "eyeLookUpLeft", "eyeLookUpRight", "eyeLookDownLeft", "eyeLookDownRight",
    "eyeLookInLeft", "eyeLookInRight", "eyeLookOutLeft", "eyeLookOutRight",
    "browDownLeft", "browDownRight", "browInnerUp", "browOuterUpLeft", "browOuterUpRight",
    "cheekPuff", "cheekSquintLeft", "cheekSquintRight", "noseSneerLeft", "noseSneerRight",
    "jawOpen", "jawForward", "jawLeft", "jawRight", "mouthClose",
    "mouthSmileLeft", "mouthSmileRight", "mouthFrownLeft", "mouthFrownRight",
    "mouthStretchLeft", "mouthStretchRight", "mouthDimpleLeft", "mouthDimpleRight",
    "mouthPressLeft", "mouthPressRight", "mouthUpperUpLeft", "mouthUpperUpRight",
    "mouthLowerDownLeft", "mouthLowerDownRight", "mouthLeft", "mouthRight",
    "mouthPucker", "mouthFunnel", "mouthRollUpper", "mouthRollLower", "mouthShrugUpper", "mouthShrugLower",
    "tongueOut",
];

/// Slider groups for the UI: (i18n key, channels).
pub fn groups() -> Vec<(&'static str, Vec<&'static str>)> {
    let pick = |f: &dyn Fn(&str) -> bool| ARKIT.iter().copied().filter(|k| f(k)).collect::<Vec<_>>();
    vec![
        ("face_grp_eyes", pick(&|k| k.starts_with("eye"))),
        ("face_grp_brows", pick(&|k| k.starts_with("brow"))),
        ("face_grp_cheeks", pick(&|k| k.starts_with("cheek") || k.starts_with("nose"))),
        ("face_grp_jaw", pick(&|k| k.starts_with("jaw") || k == "mouthClose" || k == "tongueOut")),
        ("face_grp_mouth", pick(&|k| k.starts_with("mouth") && k != "mouthClose")),
    ]
}

fn both(out: &mut ArkitWeights, name: &str, v: f32) {
    out.insert(format!("{name}Left"), v);
    out.insert(format!("{name}Right"), v);
}

fn set(out: &mut ArkitWeights, pairs: &[(&str, f32)]) {
    for (k, v) in pairs {
        out.insert((*k).to_string(), *v);
    }
}

/// Swap Left / Right channels (and mouthLeft/jawLeft ↔ Right).
pub fn mirror(p: &ArkitWeights) -> ArkitWeights {
    p.iter()
        .map(|(k, v)| {
            let m = if let Some(b) = k.strip_suffix("Left") {
                format!("{b}Right")
            } else if let Some(b) = k.strip_suffix("Right") {
                format!("{b}Left")
            } else {
                k.clone()
            };
            (m, *v)
        })
        .collect()
}

fn smirk() -> ArkitWeights {
    let mut w = ArkitWeights::new();
    set(&mut w, &[("mouthSmileLeft", 0.8), ("mouthDimpleLeft", 0.3), ("cheekSquintLeft", 0.35), ("eyeSquintLeft", 0.2), ("mouthPressRight", 0.2)]);
    w
}

fn wink() -> ArkitWeights {
    let mut w = ArkitWeights::new();
    set(&mut w, &[("eyeBlinkLeft", 1.0), ("cheekSquintLeft", 0.4), ("mouthSmileLeft", 0.35), ("browDownLeft", 0.2)]);
    w
}

/// Expression presets in display order: (i18n key, weights).
pub fn expressions() -> Vec<(&'static str, ArkitWeights)> {
    let mk = |f: &dyn Fn(&mut ArkitWeights)| {
        let mut w = ArkitWeights::new();
        f(&mut w);
        w
    };
    vec![
        ("face_ex_smile", mk(&|w| { both(w, "mouthSmile", 0.8); both(w, "cheekSquint", 0.4); both(w, "eyeSquint", 0.2); })),
        ("face_ex_laugh", mk(&|w| { both(w, "mouthSmile", 1.0); set(w, &[("jawOpen", 0.35), ("browInnerUp", 0.2)]); both(w, "cheekSquint", 0.6); both(w, "eyeSquint", 0.45); both(w, "mouthUpperUp", 0.2); })),
        ("face_ex_smirk_l", smirk()),
        ("face_ex_smirk_r", mirror(&smirk())),
        ("face_ex_smug", mk(&|w| { set(w, &[("mouthSmileLeft", 0.5), ("mouthSmileRight", 0.2), ("browOuterUpLeft", 0.4)]); both(w, "eyeBlink", 0.35); both(w, "mouthPress", 0.3); })),
        ("face_ex_sad", mk(&|w| { both(w, "mouthFrown", 0.7); set(w, &[("browInnerUp", 0.85), ("mouthShrugLower", 0.4)]); both(w, "mouthPress", 0.2); both(w, "eyeLookDown", 0.15); })),
        ("face_ex_angry", mk(&|w| { both(w, "browDown", 1.0); both(w, "eyeSquint", 0.5); both(w, "noseSneer", 0.4); both(w, "mouthFrown", 0.4); both(w, "mouthPress", 0.4); })),
        ("face_ex_shout", mk(&|w| { both(w, "browDown", 1.0); set(w, &[("jawOpen", 0.6)]); both(w, "mouthUpperUp", 0.5); both(w, "mouthLowerDown", 0.4); both(w, "noseSneer", 0.6); both(w, "mouthStretch", 0.4); both(w, "eyeSquint", 0.3); })),
        ("face_ex_surprised", mk(&|w| { set(w, &[("browInnerUp", 1.0), ("jawOpen", 0.45), ("mouthFunnel", 0.3)]); both(w, "browOuterUp", 1.0); both(w, "eyeWide", 1.0); })),
        ("face_ex_scared", mk(&|w| { set(w, &[("browInnerUp", 1.0), ("jawOpen", 0.2)]); both(w, "browOuterUp", 0.4); both(w, "eyeWide", 0.8); both(w, "mouthStretch", 0.6); both(w, "mouthLowerDown", 0.3); })),
        ("face_ex_disgust", mk(&|w| { set(w, &[("noseSneerLeft", 1.0), ("noseSneerRight", 0.7), ("mouthUpperUpLeft", 0.7), ("mouthUpperUpRight", 0.4)]); both(w, "browDown", 0.5); both(w, "eyeSquint", 0.4); both(w, "mouthFrown", 0.3); both(w, "cheekSquint", 0.3); })),
        ("face_ex_pout", mk(&|w| { set(w, &[("mouthPucker", 0.4), ("mouthShrugLower", 0.6), ("browInnerUp", 0.4)]); both(w, "mouthFrown", 0.3); })),
        ("face_ex_kiss", mk(&|w| { set(w, &[("mouthPucker", 1.0)]); both(w, "eyeBlink", 0.4); })),
        ("face_ex_thinking", mk(&|w| { set(w, &[("browDownRight", 0.5), ("browOuterUpLeft", 0.6), ("eyeSquintRight", 0.3), ("mouthLeft", 0.4), ("mouthPressLeft", 0.3), ("eyeLookOutLeft", 0.3), ("eyeLookInRight", 0.3)]); both(w, "eyeLookUp", 0.4); })),
        ("face_ex_sleepy", mk(&|w| { both(w, "eyeBlink", 0.7); set(w, &[("browInnerUp", 0.2), ("jawOpen", 0.05)]); })),
        ("face_ex_blink", mk(&|w| both(w, "eyeBlink", 1.0))),
        ("face_ex_wink_l", wink()),
        ("face_ex_wink_r", mirror(&wink())),
    ]
}

/// Lip-sync mouth shapes: (label, weights).
pub fn visemes() -> Vec<(&'static str, ArkitWeights)> {
    let mk = |f: &dyn Fn(&mut ArkitWeights)| {
        let mut w = ArkitWeights::new();
        f(&mut w);
        w
    };
    vec![
        ("AA", mk(&|w| { set(w, &[("jawOpen", 0.55)]); both(w, "mouthLowerDown", 0.2); })),
        ("EE", mk(&|w| { set(w, &[("jawOpen", 0.15)]); both(w, "mouthStretch", 0.5); both(w, "mouthSmile", 0.2); both(w, "mouthUpperUp", 0.2); })),
        ("IH", mk(&|w| { set(w, &[("jawOpen", 0.2)]); both(w, "mouthStretch", 0.3); })),
        ("OH", mk(&|w| set(w, &[("jawOpen", 0.35), ("mouthFunnel", 0.7)]))),
        ("OO", mk(&|w| set(w, &[("jawOpen", 0.1), ("mouthPucker", 0.9)]))),
        ("MBP", mk(&|w| { both(w, "mouthPress", 0.6); set(w, &[("mouthRollUpper", 0.3), ("mouthRollLower", 0.3)]); })),
        ("FV", mk(&|w| { set(w, &[("mouthRollLower", 0.7), ("jawOpen", 0.05)]); both(w, "mouthUpperUp", 0.3); })),
        ("TH/L", mk(&|w| { set(w, &[("jawOpen", 0.25), ("tongueOut", 0.25)]); both(w, "mouthUpperUp", 0.15); })),
        ("CH/SH", mk(&|w| set(w, &[("jawOpen", 0.1), ("mouthFunnel", 0.5), ("mouthShrugUpper", 0.3)]))),
        ("Rest", ArkitWeights::new()),
    ]
}

/// Scale every weight by `k`.
pub fn scaled(w: &ArkitWeights, k: f32) -> ArkitWeights {
    w.iter().map(|(n, v)| (n.clone(), (v * k).clamp(0.0, 1.0))).collect()
}

/// Map ARKit weights onto the studio face deformer.
pub fn to_facial_pose(w: &ArkitWeights) -> FacialPose {
    let g = |k: &str| w.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
    let avg = |k: &str| 0.5 * (g(&format!("{k}Left")) + g(&format!("{k}Right")));
    let c = |v: f32, lo: f32| v.clamp(lo, 1.0);

    let out_l = g("browOuterUpLeft") - g("browDownLeft");
    let out_r = g("browOuterUpRight") - g("browDownRight");
    let outer_up = avg("browOuterUp");
    let inner_up = g("browInnerUp");
    let side_mean = 0.5 * (out_l + out_r);

    FacialPose {
        smile: 0.0,
        smile_l: c(g("mouthSmileLeft") - 0.8 * g("mouthFrownLeft") + 0.3 * g("mouthDimpleLeft"), -1.0),
        smile_r: c(g("mouthSmileRight") - 0.8 * g("mouthFrownRight") + 0.3 * g("mouthDimpleRight"), -1.0),
        mouth_open: c(g("jawOpen") + 0.3 * avg("mouthLowerDown") - 0.5 * g("mouthClose"), 0.0),
        mouth_pucker: c(g("mouthPucker") + 0.6 * g("mouthFunnel") - 0.6 * avg("mouthStretch"), -1.0),
        upper_lip_up: c(avg("mouthUpperUp") - 0.5 * g("mouthRollUpper") - 0.3 * avg("mouthPress") + 0.3 * g("mouthShrugUpper"), -1.0),
        lower_lip_dn: c(avg("mouthLowerDown") - 0.5 * g("mouthRollLower") - 0.4 * g("mouthShrugLower") - 0.2 * avg("mouthPress") + 0.3 * g("tongueOut"), -1.0),
        mouth_shift: c(g("mouthLeft") - g("mouthRight"), -1.0),
        jaw_shift: c(g("jawLeft") - g("jawRight"), -1.0),
        sneer: c(avg("noseSneer"), 0.0),
        cheek_puff: c(g("cheekPuff"), -1.0),
        brow_raise: c(outer_up * 0.8 + inner_up.min(outer_up) * 0.4, -1.0),
        brow_angry: c(avg("browDown"), 0.0),
        brow_sad: c(inner_up - 0.5 * outer_up, 0.0),
        brow_l: c(out_l - side_mean, -1.0),
        brow_r: c(out_r - side_mean, -1.0),
        blink_l: g("eyeBlinkLeft"),
        blink_r: g("eyeBlinkRight"),
        eye_wide: c(avg("eyeWide"), 0.0),
        squint: c(avg("eyeSquint").max(avg("cheekSquint") * 0.5), 0.0),
        eye_gaze_x: c(
            0.5 * ((g("eyeLookOutLeft") - g("eyeLookInLeft")) - (g("eyeLookOutRight") - g("eyeLookInRight"))),
            -1.0,
        ),
        eye_gaze_y: c(avg("eyeLookUp") - avg("eyeLookDown"), -1.0),
        ..FacialPose::default()
    }
}

/// Inverse of `to_facial_pose`: drive ARKit shape keys from a studio face pose
/// (so every existing face key animates heroes with real shape keys).
pub fn from_facial_pose(f: &FacialPose) -> ArkitWeights {
    let pos = |v: f32| v.max(0.0).min(1.0);
    let neg = |v: f32| (-v).max(0.0).min(1.0);
    let mut w = ArkitWeights::new();
    let mut put = |k: &str, v: f32| {
        if v > 1e-4 {
            w.insert(k.to_string(), v.min(1.0));
        }
    };
    let sl = f.smile_l + f.smile;
    let sr = f.smile_r + f.smile;
    put("mouthSmileLeft", pos(sl));
    put("mouthSmileRight", pos(sr));
    put("mouthFrownLeft", neg(sl));
    put("mouthFrownRight", neg(sr));
    put("jawOpen", pos(f.mouth_open));
    put("mouthPucker", pos(f.mouth_pucker));
    put("mouthStretchLeft", neg(f.mouth_pucker));
    put("mouthStretchRight", neg(f.mouth_pucker));
    put("mouthUpperUpLeft", pos(f.upper_lip_up));
    put("mouthUpperUpRight", pos(f.upper_lip_up));
    put("mouthRollUpper", neg(f.upper_lip_up));
    put("mouthLowerDownLeft", pos(f.lower_lip_dn));
    put("mouthLowerDownRight", pos(f.lower_lip_dn));
    put("mouthRollLower", neg(f.lower_lip_dn));
    put("mouthLeft", pos(f.mouth_shift));
    put("mouthRight", neg(f.mouth_shift));
    put("jawLeft", pos(f.jaw_shift));
    put("jawRight", neg(f.jaw_shift));
    put("noseSneerLeft", pos(f.sneer));
    put("noseSneerRight", pos(f.sneer));
    put("cheekPuff", pos(f.cheek_puff));
    let bl = f.brow_raise + f.brow_l;
    let br = f.brow_raise + f.brow_r;
    put("browOuterUpLeft", pos(bl));
    put("browOuterUpRight", pos(br));
    put("browDownLeft", pos(f.brow_angry + neg(bl)));
    put("browDownRight", pos(f.brow_angry + neg(br)));
    put("browInnerUp", pos(f.brow_sad + 0.5 * pos(f.brow_raise)));
    put("eyeBlinkLeft", pos(f.blink_l));
    put("eyeBlinkRight", pos(f.blink_r));
    put("eyeWideLeft", pos(f.eye_wide));
    put("eyeWideRight", pos(f.eye_wide));
    put("eyeSquintLeft", pos(f.squint));
    put("eyeSquintRight", pos(f.squint));
    put("eyeLookOutLeft", pos(f.eye_gaze_x));
    put("eyeLookInRight", pos(f.eye_gaze_x));
    put("eyeLookInLeft", neg(f.eye_gaze_x));
    put("eyeLookOutRight", neg(f.eye_gaze_x));
    put("eyeLookUpLeft", pos(f.eye_gaze_y));
    put("eyeLookUpRight", pos(f.eye_gaze_y));
    put("eyeLookDownLeft", neg(f.eye_gaze_y));
    put("eyeLookDownRight", neg(f.eye_gaze_y));
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_use_only_arkit_channels() {
        for (_, w) in expressions().into_iter().chain(visemes()) {
            for k in w.keys() {
                assert!(ARKIT.contains(&k.as_str()), "unknown channel {k}");
            }
        }
        assert_eq!(expressions().len(), 18);
        assert_eq!(visemes().len(), 10);
        let grouped: usize = groups().iter().map(|(_, g)| g.len()).sum();
        assert_eq!(grouped, ARKIT.len());
    }

    #[test]
    fn mapping_follows_the_preset_intent() {
        let ex: BTreeMap<_, _> = expressions().into_iter().collect();
        let smile = to_facial_pose(&ex["face_ex_smile"]);
        assert!(smile.smile_l > 0.5 && smile.smile_r > 0.5);
        let wink = to_facial_pose(&ex["face_ex_wink_l"]);
        assert!(wink.blink_l > 0.9 && wink.blink_r < 0.1);
        let wink_r = to_facial_pose(&ex["face_ex_wink_r"]);
        assert!(wink_r.blink_r > 0.9 && wink_r.blink_l < 0.1);
        let angry = to_facial_pose(&ex["face_ex_angry"]);
        assert!(angry.brow_angry > 0.9 && angry.sneer > 0.3);
        assert!(to_facial_pose(&ArkitWeights::new()).is_neutral());
        // The inverse keeps the main channels of a preset.
        let back = from_facial_pose(&to_facial_pose(&ex["face_ex_smile"]));
        assert!(back["mouthSmileLeft"] > 0.5 && back["mouthSmileRight"] > 0.5);
        let back = from_facial_pose(&to_facial_pose(&ex["face_ex_wink_l"]));
        assert!(back["eyeBlinkLeft"] > 0.9 && !back.contains_key("eyeBlinkRight"));
        let half = to_facial_pose(&scaled(&ex["face_ex_surprised"], 0.5));
        assert!(half.mouth_open > 0.1 && half.mouth_open < to_facial_pose(&ex["face_ex_surprised"]).mouth_open);
    }
}
