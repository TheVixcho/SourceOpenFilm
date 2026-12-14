use super::*;

/// A tiny T-pose capture, facing +Z: the left arm swings down on frame 1.
fn capture() -> String {
    let mut s = String::from("HIERARCHY\nROOT Hips\n{\nOFFSET 0 0 0\nCHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n");
    let joint = |name: &str, off: &str| format!("JOINT {name}\n{{\nOFFSET {off}\nCHANNELS 3 Zrotation Xrotation Yrotation\n");
    for (side, x) in [("Left", 1.0), ("Right", -1.0)] {
        s += &joint(&format!("{side}UpLeg"), &format!("{} 0 0", x * 1.0));
        s += &joint(&format!("{side}Leg"), "0 -4 0");
        s += &joint(&format!("{side}Foot"), "0 -4 0");
        s += "End Site\n{\nOFFSET 0 0 1\n}\n}\n}\n}\n";
    }
    s += &joint("Spine", "0 2 0");
    for (side, x) in [("Left", 1.0), ("Right", -1.0)] {
        s += &joint(&format!("{side}Arm"), &format!("{} 2 0", x * 1.0));
        s += &joint(&format!("{side}ForeArm"), &format!("{} 0 0", x * 3.0));
        s += &joint(&format!("{side}Hand"), &format!("{} 0 0", x * 3.0));
        s += "End Site\n{\nOFFSET 0 0 0\n}\n}\n}\n}\n";
    }
    s += "}\n}\nMOTION\nFrames: 2\nFrame Time: 0.0333333\n";
    // 6 root values then 13 joints of 3 rotations; LeftArm is joint #8.
    let frame = |left_arm_z: f32| {
        let mut v = vec![0.0_f32, 8.0, 0.0];
        v.resize(6 + 13 * 3, 0.0);
        v[6 + 7 * 3] = left_arm_z;
        v.iter().map(f32::to_string).collect::<Vec<_>>().join(" ")
    };
    s += &format!("{}\n{}\n", frame(0.0), frame(-90.0));
    s
}

/// Hero with identity bone axes and arms hanging 45° down (A-pose).
fn hero() -> TargetSkeleton {
    let mut nodes: Vec<TargetNode> = Vec::new();
    let mut add = |name: &str, parent: Option<usize>, t: [f32; 3]| {
        nodes.push(TargetNode { name: name.into(), parent, t: Vec3::from(t), r: Quat::IDENTITY, s: Vec3::ONE });
        nodes.len() - 1
    };
    let pelvis = add("pelvis", None, [0.0, 1.0, 0.0]);
    for (side, x) in [("L", 1.0), ("R", -1.0)] {
        let up = add(&format!("leg_upper_{side}"), Some(pelvis), [0.1 * x, 0.0, 0.0]);
        let low = add(&format!("leg_lower_{side}"), Some(up), [0.0, -0.5, 0.0]);
        add(&format!("ankle_{side}"), Some(low), [0.0, -0.5, 0.0]);
    }
    let spine = add("spine_0", Some(pelvis), [0.0, 0.3, 0.0]);
    for (side, x) in [("L", 1.0), ("R", -1.0)] {
        let up = add(&format!("arm_upper_{side}"), Some(spine), [0.2 * x, 0.2, 0.0]);
        let low = add(&format!("arm_lower_{side}"), Some(up), [0.2 * x, -0.2, 0.0]);
        add(&format!("hand_{side}"), Some(low), [0.2 * x, -0.2, 0.0]);
    }
    TargetSkeleton { nodes }
}

/// Joint positions once `anim`'s keys at `frame` are applied to `skel`.
fn posed_positions(anim: &CustomAnimation, skel: &TargetSkeleton, frame: i32) -> Vec<Vec3> {
    let mut mats: Vec<Mat4> = Vec::new();
    for n in &skel.nodes {
        let d = anim
            .bone_keyframes
            .get(&n.name)
            .map(|t| crate::viewport3d::eval_bone_delta_eased(t, frame as f32, anim.easing))
            .unwrap_or_default();
        let dq = Quat::from_euler(EulerRot::XYZ, d.rot_deg[0].to_radians(), d.rot_deg[1].to_radians(), d.rot_deg[2].to_radians());
        let local = Mat4::from_scale_rotation_translation(n.s, n.r * dq, n.t + Vec3::from(d.pos_offset));
        mats.push(n.parent.map_or(Mat4::IDENTITY, |p| mats[p]) * local);
    }
    mats.iter().map(|m| m.w_axis.truncate()).collect()
}

/// World direction of the left upper arm once `anim`'s key at `frame` is applied.
fn left_arm_direction(anim: &CustomAnimation, skel: &TargetSkeleton, frame: i32) -> Vec3 {
    let pos = posed_positions(anim, skel, frame);
    let at = |name: &str| pos[skel.find(name).unwrap()];
    (at("arm_lower_L") - at("arm_upper_L")).normalize()
}

#[test]
fn t_pose_capture_drives_an_a_pose_hero() {
    let bvh = Bvh::parse(&capture()).unwrap();
    let skel = hero();
    let anim = retarget(&bvh, &skel, "Test").unwrap();
    assert_eq!(anim.total_frames, 2);
    // Two frames: too short to loop-blend, so both keys are the capture's own.
    let tpose = left_arm_direction(&anim, &skel, 1);
    assert!(tpose.distance(Vec3::X) < 1e-3, "A-pose arm should follow the T-pose: {tpose}");
    let down = left_arm_direction(&anim, &skel, 2);
    assert!(down.distance(Vec3::NEG_Y) < 1e-3, "arm should point down: {down}");
}

#[test]
fn a_leading_rest_pose_frame_is_skipped() {
    let text = capture().replace("Frames: 2", "Frames: 3");
    let down = text.trim_end().lines().last().unwrap().to_string();
    let bvh = Bvh::parse(&format!("{text}{down}\n")).unwrap();
    assert_eq!(bvh.first_motion_frame(), 1);
    let skel = hero();
    let anim = retarget(&bvh, &skel, "Test").unwrap();
    assert_eq!(anim.total_frames, 2);
    let arm = left_arm_direction(&anim, &skel, 1);
    assert!(arm.distance(Vec3::NEG_Y) < 1e-3, "clip must start on the motion: {arm}");
}

#[test]
fn mixamo_prefixes_are_ignored_and_junk_is_rejected() {
    assert_eq!(normalise("mixamorig:LeftUpLeg"), "leftupleg");
    assert!(Bvh::parse("not a bvh").is_err());
    let bvh = Bvh::parse(&capture()).unwrap();
    let empty = TargetSkeleton { nodes: Vec::new() };
    assert!(retarget(&bvh, &empty, "x").is_err());
}

#[test]
fn euler_stays_continuous_across_the_wrap() {
    let a = continuous_euler(Quat::from_rotation_x(179.0_f32.to_radians()), Vec3::ZERO);
    let b = continuous_euler(Quat::from_rotation_x(181.0_f32.to_radians()), a);
    assert!((b - a).length() < 3.0, "{a} -> {b}");
}

#[test]
fn key_reduction_keeps_only_the_corners() {
    let track: Vec<[f32; 6]> = (0..21).map(|i| [(10 - (i as i32 - 10).abs()) as f32 * 3.0, 0.0, 0.0, 0.0, 0.0, 0.0]).collect();
    assert_eq!(reduce_keys(&track), vec![0, 10, 20]);
}

/// Developer tool: retargets every `.bvh` in `SOF_MOCAP_DIR` onto
/// `SOF_MOCAP_HERO` and saves the clips under `assets/animations/`.
/// `SOF_MOCAP_NAMES=stem=Display name;…` names them.
#[test]
#[ignore]
fn retarget_captures_from_env() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let Ok(dir) = std::env::var("SOF_MOCAP_DIR") else { return };
    let hero = std::env::var("SOF_MOCAP_HERO").unwrap_or_else(|_| "haze".into());
    let names: HashMap<String, String> = std::env::var("SOF_MOCAP_NAMES")
        .unwrap_or_default()
        .split(';')
        .filter_map(|p| p.split_once('=').map(|(a, b)| (a.to_string(), b.to_string())))
        .collect();
    let skeleton = TargetSkeleton::from_glb(&root.join(format!("assets/heroes/{hero}/{hero}.glb"))).unwrap();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("bvh") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let bvh = Bvh::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut anim = retarget(&bvh, &skeleton, names.get(&stem).unwrap_or(&stem)).unwrap();
        anim.author = "CMU Graphics Lab Motion Capture Database".into();
        anim.description = format!(
            "Motion capture {stem} from mocap.cs.cmu.edu (BVH via github.com/una-dinosauria/cmu-mocap), \
             retargeted by SourceOpenFilm. CMU terms apply: free to include in products; do not resell the data."
        );
        let saved = crate::animator::save_custom_animation(root, &anim).unwrap();
        if let Ok(out) = std::env::var("SOF_MOCAP_DUMP") {
            // Joint positions of both rigs at eight evenly spaced frames, for plotting.
            let frames: Vec<i32> = (0..8).map(|i| 1 + i * (anim.total_frames - 1) / 7).collect();
            let rows: Vec<serde_json::Value> = frames
                .iter()
                .map(|&f| {
                    let src = bvh.pose(bvh.first_motion_frame() + (((f - 1) as f32 / FPS as f32) / bvh.frame_time).round() as usize);
                    let dst = posed_positions(&anim, &skeleton, f);
                    let joints: serde_json::Map<String, serde_json::Value> = SLOTS
                        .iter()
                        .filter_map(|slot| {
                            let d = dst[skeleton.find(slot.bone)?];
                            let j = bvh.joints.iter().position(|j| slot.sources.contains(&normalise(&j.name).as_str()))?;
                            Some((slot.bone.to_string(), serde_json::json!([d.to_array(), src.pos[j].to_array()])))
                        })
                        .collect();
                    serde_json::json!({ "frame": f, "joints": joints })
                })
                .collect();
            std::fs::write(format!("{out}/{stem}.json"), serde_json::Value::from(rows).to_string()).unwrap();
        }
        let keys: usize = anim.bone_keyframes.values().map(|t| t.len()).sum();
        println!("{stem}: {} frames, {keys} keys -> {}", anim.total_frames, saved.display());
    }
}
