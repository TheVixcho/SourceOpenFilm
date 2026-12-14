//! Skeletal node evaluation, lazy glTF keyframe sampling, `.sofanim` compilation,
//! bone-driven facial fallback, and RGBA32F joint-matrix texture uploads.

use super::follow;
use std::collections::HashSet;
use super::*;

pub(super) fn safe_quat(r: [f32; 4]) -> Quat {
    let q = Quat::from_xyzw(r[0], r[1], r[2], r[3]);
    if q.length_squared() > 1e-8 && q.is_finite() {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

pub(super) fn pick_nice_default_anim(anims: &[LoadedAnim]) -> Option<&LoadedAnim> {
    for hint in ["ui_hero_select", "ui_hero_emote_01", "primary_stand_idle", "primary_idle", "idle"] {
        if let Some(found) = anims.iter().find(|a| a.name.to_lowercase().contains(hint)) {
            return Some(found);
        }
    }
    anims.first()
}

pub fn eval_facial_pose(
    track: &BTreeMap<i32, FacialPose>,
    frame: f32,
    easing: AnimEasing,
) -> FacialPose {
    if track.is_empty() {
        return FacialPose::default();
    }
    let f_floor = frame.floor() as i32;
    let prev = track.range(..=f_floor).next_back();
    let next = track.range((f_floor + 1)..).next();
    match (prev, next) {
        (Some((_, d)), None) | (None, Some((_, d))) => *d,
        (Some((&f0, d0)), Some((&f1, d1))) => {
            let raw_t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
            let alpha = match easing {
                AnimEasing::Linear => raw_t,
                AnimEasing::Smooth => raw_t * raw_t * (3.0 - 2.0 * raw_t),
                AnimEasing::Step => 0.0,
            };
            FacialPose::lerp(*d0, *d1, alpha)
        }
        (None, None) => FacialPose::default(),
    }
}

pub(super) fn combine_facial_poses(base: Option<FacialPose>, overlay: Option<FacialPose>) -> Option<FacialPose> {
    match (base, overlay) {
        (None, None) => None,
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (Some(a), Some(b)) => Some(FacialPose {
            smile: (a.smile + b.smile).clamp(-1.25, 1.25),
            mouth_open: (a.mouth_open + b.mouth_open).clamp(0.0, 1.25),
            mouth_pucker: (a.mouth_pucker + b.mouth_pucker).clamp(-1.25, 1.25),
            brow_raise: (a.brow_raise + b.brow_raise).clamp(-1.25, 1.25),
            brow_angry: (a.brow_angry + b.brow_angry).clamp(0.0, 1.25),
            brow_sad: (a.brow_sad + b.brow_sad).clamp(0.0, 1.25),
            blink_l: (a.blink_l + b.blink_l).clamp(0.0, 1.0),
            blink_r: (a.blink_r + b.blink_r).clamp(0.0, 1.0),
            eye_wide: (a.eye_wide + b.eye_wide).clamp(0.0, 1.25),
            squint: (a.squint + b.squint).clamp(0.0, 1.25),
            cheek_puff: (a.cheek_puff + b.cheek_puff).clamp(-1.25, 1.25),
            sneer: (a.sneer + b.sneer).clamp(0.0, 1.25),
            eye_gaze_x: (a.eye_gaze_x + b.eye_gaze_x).clamp(-1.0, 1.0),
            eye_gaze_y: (a.eye_gaze_y + b.eye_gaze_y).clamp(-1.0, 1.0),
            smile_l: (a.smile_l + b.smile_l).clamp(-1.25, 1.25),
            smile_r: (a.smile_r + b.smile_r).clamp(-1.25, 1.25),
            brow_l: (a.brow_l + b.brow_l).clamp(-1.25, 1.25),
            brow_r: (a.brow_r + b.brow_r).clamp(-1.25, 1.25),
            jaw_shift: (a.jaw_shift + b.jaw_shift).clamp(-1.0, 1.0),
            mouth_shift: (a.mouth_shift + b.mouth_shift).clamp(-1.0, 1.0),
            upper_lip_up: (a.upper_lip_up + b.upper_lip_up).clamp(-1.0, 1.0),
            lower_lip_dn: (a.lower_lip_dn + b.lower_lip_dn).clamp(-1.0, 1.0),
        }),
    }
}

/// Apply `FacialPose` onto real Source 2 facial bones when present on the loaded hero
/// (Abrams/McGinnis 115-bone rigs, Necro/Doorman/Drifter/Wraith eye+jaw rigs),
/// using exact Character-Space -> Bone-Local transforms so axes are always anatomically accurate.
pub(super) fn apply_facial_pose_to_bones(
    node_by_name: &HashMap<String, usize>,
    rest_world_rot: &[Quat],
    rest_parent_rot: &[Quat],
    t_arr: &mut [Vec3],
    r_arr: &mut [Quat],
    fp: FacialPose,
    cal: &FaceCalibration,
) {
    if fp.is_neutral() || cal.bone_keys {
        return;
    }
    let s = cal.face_scale.max(0.4);
    let mut apply = |name: &str, rot_char_deg: [f32; 3], pos_char: [f32; 3]| {
        let Some(&idx) = node_by_name.get(name) else {
            return;
        };
        if idx >= rest_world_rot.len() {
            return;
        }
        let d = char_delta_to_bone_local(
            rest_world_rot[idx],
            rest_parent_rot[idx],
            rot_char_deg,
            [pos_char[0] * s, pos_char[1] * s, pos_char[2] * s],
        );
        t_arr[idx] += Vec3::from(d.pos_offset);
        let dq = Quat::from_euler(
            EulerRot::XYZ,
            d.rot_deg[0].to_radians(),
            d.rot_deg[1].to_radians(),
            d.rot_deg[2].to_radians(),
        );
        r_arr[idx] = (r_arr[idx] * dq).normalize();
    };

    // 1. Eyes (Necro, Abrams, McGinnis, Doorman, Drifter, Lash, Geist, Wraith, etc.)
    if cal.has_eye_bones && (fp.eye_gaze_x.abs() > 1e-4 || fp.eye_gaze_y.abs() > 1e-4) {
        let pitch = -fp.eye_gaze_y * 20.0; // +gaze_y = look UP -> -pitch about World +X
        let yaw = fp.eye_gaze_x * 26.0;    // +gaze_x = look LEFT -> +yaw about World +Y
        for eye_name in ["eye_0_L", "eye_0_R", "eye_L", "eye_R"] {
            apply(eye_name, [pitch, yaw, 0.0], [0.0; 3]);
        }
    }

    // 2. Jaw (only when jaw bone actually has skinned vertices!)
    if cal.has_jaw_bone && (fp.mouth_open.abs() > 1e-4 || fp.jaw_shift.abs() > 1e-4) {
        let jaw_pitch = fp.mouth_open * 22.0; // +pitch about World +X opens jaw downward
        let jaw_yaw = fp.jaw_shift * 9.0;
        apply("jaw", [jaw_pitch, jaw_yaw, 0.0], [0.0; 3]);
        apply("jaw_0", [jaw_pitch, jaw_yaw, 0.0], [0.0; 3]);
    }

    // 3. Eyelids (Abrams / McGinnis full facial rig)
    let sm_l = fp.eff_smile_l();
    let sm_r = fp.eff_smile_r();
    let br_l = fp.eff_brow_l();
    let br_r = fp.eff_brow_r();

    let ulid_l = fp.blink_l * 36.0 - fp.eye_wide * 13.0 + fp.brow_angry * 4.0;
    let ulid_r = fp.blink_r * 36.0 - fp.eye_wide * 13.0 + fp.brow_angry * 4.0;
    let llid_l = -fp.blink_l * 11.0 - (fp.squint + sm_l.max(0.0) * 0.18) * 15.0 + fp.eye_wide * 7.0;
    let llid_r = -fp.blink_r * 11.0 - (fp.squint + sm_r.max(0.0) * 0.18) * 15.0 + fp.eye_wide * 7.0;
    if ulid_l.abs() > 1e-3 {
        for b in ["lid_upper_mid_pivot_L", "lid_upper_inner_pivot_L", "lid_upper_outer_pivot_L"] {
            apply(b, [ulid_l, 0.0, 0.0], [0.0; 3]);
        }
    }
    if ulid_r.abs() > 1e-3 {
        for b in ["lid_upper_mid_pivot_R", "lid_upper_inner_pivot_R", "lid_upper_outer_pivot_R"] {
            apply(b, [ulid_r, 0.0, 0.0], [0.0; 3]);
        }
    }
    if llid_l.abs() > 1e-3 {
        for b in ["lid_lower_mid_pivot_L", "lid_lower_inner_pivot_L", "lid_lower_outer_pivot_L"] {
            apply(b, [llid_l, 0.0, 0.0], [0.0; 3]);
        }
    }
    if llid_r.abs() > 1e-3 {
        for b in ["lid_lower_mid_pivot_R", "lid_lower_inner_pivot_R", "lid_lower_outer_pivot_R"] {
            apply(b, [llid_r, 0.0, 0.0], [0.0; 3]);
        }
    }
    if fp.squint.abs() > 1e-4 {
        let sq = fp.squint * 0.008;
        for b in ["squint_inner_L", "squint_mid_L", "squint_outer_L", "squint_inner_R", "squint_mid_R", "squint_outer_R"] {
            apply(b, [0.0; 3], [0.0, sq, 0.002 * fp.squint]);
        }
    }

    // 4. Eyebrows (Abrams / McGinnis — supports independent L/R brows!)
    let inner_y_l = br_l * 0.011 - fp.brow_angry * 0.014 + fp.brow_sad * 0.012;
    let inner_y_r = br_r * 0.011 - fp.brow_angry * 0.014 + fp.brow_sad * 0.012;
    let mid_y_l = br_l * 0.012 - fp.brow_angry * 0.005 + fp.brow_sad * 0.003;
    let mid_y_r = br_r * 0.012 - fp.brow_angry * 0.005 + fp.brow_sad * 0.003;
    let outer_y_l = br_l * 0.010 + fp.brow_angry * 0.004 - fp.brow_sad * 0.009;
    let outer_y_r = br_r * 0.010 + fp.brow_angry * 0.004 - fp.brow_sad * 0.009;
    let inner_in = fp.brow_angry * 0.006;
    if inner_y_l.abs() > 1e-5 || inner_in.abs() > 1e-5 {
        apply("brow_inner_L", [0.0; 3], [-inner_in, inner_y_l, 0.002 * fp.brow_angry]);
    }
    if inner_y_r.abs() > 1e-5 || inner_in.abs() > 1e-5 {
        apply("brow_inner_R", [0.0; 3], [inner_in, inner_y_r, 0.002 * fp.brow_angry]);
    }
    let inner_mid = (inner_y_l + inner_y_r) * 0.35;
    if inner_mid.abs() > 1e-5 {
        apply("brow_mid", [0.0; 3], [0.0, inner_mid, 0.0]);
    }
    if mid_y_l.abs() > 1e-5 {
        apply("brow_mid_L", [0.0; 3], [0.0, mid_y_l, 0.0]);
        apply("aboveeye_mid_L", [0.0; 3], [0.0, mid_y_l * 0.7, 0.0]);
    }
    if mid_y_r.abs() > 1e-5 {
        apply("brow_mid_R", [0.0; 3], [0.0, mid_y_r, 0.0]);
        apply("aboveeye_mid_R", [0.0; 3], [0.0, mid_y_r * 0.7, 0.0]);
    }
    if outer_y_l.abs() > 1e-5 {
        apply("brow_outer_L", [0.0; 3], [0.0, outer_y_l, 0.0]);
    }
    if outer_y_r.abs() > 1e-5 {
        apply("brow_outer_R", [0.0; 3], [0.0, outer_y_r, 0.0]);
    }

    // 5. Mouth, Lips, Cheeks & Sneer (Abrams / McGinnis — supports independent L/R corners!)
    if sm_l.abs() > 1e-4 || sm_r.abs() > 1e-4 || fp.mouth_pucker.abs() > 1e-4 || fp.mouth_shift.abs() > 1e-4 || fp.upper_lip_up.abs() > 1e-4 || fp.lower_lip_dn.abs() > 1e-4 {
        let sh = fp.mouth_shift * 0.008;
        let cy_l = sm_l * 0.012;
        let cx_l = sm_l * 0.006 - fp.mouth_pucker * 0.010 + sh;
        let cz_l = -sm_l * 0.006 + fp.mouth_pucker * 0.009;
        let cy_r = sm_r * 0.012;
        let cx_r = -sm_r * 0.006 + fp.mouth_pucker * 0.010 + sh;
        let cz_r = -sm_r * 0.006 + fp.mouth_pucker * 0.009;
        apply("lip_corner_L", [0.0; 3], [cx_l, cy_l, cz_l]);
        apply("lip_corner_R", [0.0; 3], [cx_r, cy_r, cz_r]);
        apply("mouth_corner_L", [0.0; 3], [cx_l * 0.85, cy_l * 0.85, cz_l * 0.8]);
        apply("mouth_corner_R", [0.0; 3], [cx_r * 0.85, cy_r * 0.85, cz_r * 0.8]);
        apply("lip_upper_mid", [0.0; 3], [sh, fp.sneer * 0.007 + fp.upper_lip_up * 0.008, fp.mouth_pucker * 0.010]);
        apply("lip_lower_mid", [0.0; 3], [sh, -fp.lower_lip_dn * 0.008 - ((sm_l + sm_r) * 0.5).min(0.0) * 0.004, fp.mouth_pucker * 0.010]);
    }
    if fp.sneer.abs() > 1e-4 {
        let sn = fp.sneer * 0.009;
        for b in ["lip_upper_inner_L", "lip_upper_inner_R", "lip_upper_outer_L", "lip_upper_outer_R", "nostril_L", "nostril_R"] {
            apply(b, [0.0; 3], [0.0, sn, 0.003 * fp.sneer]);
        }
    }
    if fp.cheek_puff.abs() > 1e-4 || sm_l > 1e-4 || sm_r > 1e-4 {
        let ch_out_l = fp.cheek_puff * 0.011 + sm_l.max(0.0) * 0.004;
        let ch_up_l = sm_l.max(0.0) * 0.007;
        let ch_out_r = fp.cheek_puff * 0.011 + sm_r.max(0.0) * 0.004;
        let ch_up_r = sm_r.max(0.0) * 0.007;
        apply("cheek_mid_L", [0.0; 3], [ch_out_l, ch_up_l, fp.cheek_puff * 0.008]);
        apply("cheek_mid_R", [0.0; 3], [-ch_out_r, ch_up_r, fp.cheek_puff * 0.008]);
    }
}

pub fn eval_bone_delta(track: &BTreeMap<i32, BonePoseDelta>, frame: f32) -> BonePoseDelta {
    eval_bone_delta_eased(track, frame, AnimEasing::Linear)
}

pub fn eval_bone_delta_eased(
    track: &BTreeMap<i32, BonePoseDelta>,
    frame: f32,
    easing: AnimEasing,
) -> BonePoseDelta {
    if track.is_empty() {
        return BonePoseDelta::default();
    }
    let f_floor = frame.floor() as i32;
    let prev = track.range(..=f_floor).next_back();
    let next = track.range((f_floor + 1)..).next();
    match (prev, next) {
        (Some((_, d)), None) | (None, Some((_, d))) => *d,
        (Some((&f0, d0)), Some((&f1, d1))) => {
            let raw_t = ((frame - f0 as f32) / (f1 - f0).max(1) as f32).clamp(0.0, 1.0);
            let alpha = match easing {
                AnimEasing::Linear => raw_t,
                AnimEasing::Smooth => raw_t * raw_t * (3.0 - 2.0 * raw_t),
                AnimEasing::Step => 0.0,
            };
            BonePoseDelta {
                rot_deg: [
                    d0.rot_deg[0] + (d1.rot_deg[0] - d0.rot_deg[0]) * alpha,
                    d0.rot_deg[1] + (d1.rot_deg[1] - d0.rot_deg[1]) * alpha,
                    d0.rot_deg[2] + (d1.rot_deg[2] - d0.rot_deg[2]) * alpha,
                ],
                pos_offset: [
                    d0.pos_offset[0] + (d1.pos_offset[0] - d0.pos_offset[0]) * alpha,
                    d0.pos_offset[1] + (d1.pos_offset[1] - d0.pos_offset[1]) * alpha,
                    d0.pos_offset[2] + (d1.pos_offset[2] - d0.pos_offset[2]) * alpha,
                ],
            }
        }
        (None, None) => BonePoseDelta::default(),
    }
}

pub(super) fn evaluate_nodes_raw(
    nodes: &[NodeData],
    topo_order: &[usize],
    anim: Option<&LoadedAnim>,
    time_raw: f32,
    overrides: Option<(&HashMap<String, BTreeMap<i32, BonePoseDelta>>, &HashMap<String, usize>, f32, AnimEasing)>,
    facial: Option<(&HashMap<String, usize>, &[Quat], &[Quat], FacialPose, &FaceCalibration)>,
    extra_anims: &[&LoadedAnim],
    ik: Option<(&[super::ik::Limb], &super::ik::IkTracks, f32)>,
) -> Vec<Mat4> {
    let n = nodes.len();
    let mut t_arr: Vec<Vec3> = nodes.iter().map(|nd| nd.base_t).collect();
    let mut r_arr: Vec<Quat> = nodes.iter().map(|nd| nd.base_r).collect();
    let mut s_arr: Vec<Vec3> = nodes.iter().map(|nd| nd.base_s).collect();

    if let Some(anim) = anim {
        apply_anim_channels(anim, time_raw, n, &mut t_arr, &mut r_arr, &mut s_arr);
    }
    for extra in extra_anims {
        apply_anim_channels(extra, time_raw, n, &mut t_arr, &mut r_arr, &mut s_arr);
    }

    if let Some((node_by_name, rw, rp, fp, cal)) = facial {
        apply_facial_pose_to_bones(node_by_name, rw, rp, &mut t_arr, &mut r_arr, fp, cal);
    }

    if let Some((map, node_by_name, frame, easing)) = overrides {
        for (bone_name, track) in map {
            if let Some(&node_idx) = node_by_name.get(bone_name) {
                let d = eval_bone_delta_eased(track, frame, easing);
                t_arr[node_idx] += Vec3::from(d.pos_offset);
                let delta_q = Quat::from_euler(
                    EulerRot::XYZ,
                    d.rot_deg[0].to_radians(),
                    d.rot_deg[1].to_radians(),
                    d.rot_deg[2].to_radians(),
                );
                r_arr[node_idx] = (r_arr[node_idx] * delta_q).normalize();
            }
        }
    }

    let compose = |r_arr: &[Quat]| {
        let mut world = vec![Mat4::IDENTITY; n];
        for &idx in topo_order {
            let local = Mat4::from_scale_rotation_translation(s_arr[idx], r_arr[idx], t_arr[idx]);
            world[idx] = match nodes[idx].parent {
                Some(p) => world[p] * local,
                None => local,
            };
        }
        world
    };
    let world = compose(&r_arr);
    // Live IK on top of the clip + manual bone keys.
    if let Some((limbs, tracks, frame)) = ik {
        if !limbs.is_empty() && !tracks.is_empty() {
            let parents: Vec<Option<usize>> = nodes.iter().map(|nd| nd.parent).collect();
            if super::ik::apply_ik(limbs, tracks, frame, &parents, &world, &mut r_arr) {
                return compose(&r_arr);
            }
        }
    }
    world
}

pub(super) fn evaluate_nodes(
    scene: &GpuScene,
    anim: Option<&LoadedAnim>,
    time_raw: f32,
    overrides: Option<(&HashMap<String, BTreeMap<i32, BonePoseDelta>>, f32, AnimEasing)>,
    facial: Option<FacialPose>,
    ik: Option<(&super::ik::IkTracks, f32)>,
) -> Vec<Mat4> {
    let facial_arg = facial.filter(|f| !f.is_neutral()).map(|fp| {
        (
            &scene.node_by_name,
            scene.rest_world_rot.as_slice(),
            scene.rest_parent_rot.as_slice(),
            fp,
            &scene.face_cal,
        )
    });
    let user_motion = overrides.is_some() || ik.is_some();
    let mut world = evaluate_nodes_raw(
        &scene.nodes,
        &scene.topo_order,
        anim,
        time_raw,
        overrides.map(|(m, f, e)| (m, &scene.node_by_name, f, e)),
        facial_arg,
        &[],
        ik.map(|(tracks, frame)| (scene.ik_limbs.as_slice(), tracks, frame)),
    );
    if !(scene.followers.is_empty() && scene.grips.is_empty()) && (anim.is_some() || user_motion) {
        carry_followers(scene, anim, time_raw, user_motion, &mut world);
    }
    world
}

/// Move cloth and props along with the body (see `follow`).
fn carry_followers(scene: &GpuScene, anim: Option<&LoadedAnim>, time_raw: f32, user_motion: bool, world: &mut [Mat4]) {
    // The clip whose baked bones already fit its own body pose.
    let authored = anim.and_then(|a| match a.sofanim {
        Some(base) => base.and_then(|b| scene.animations.get(b)),
        None => Some(a),
    });
    let animated: HashSet<usize> = authored.and_then(|a| a.channels.as_ref()).map(|c| c.iter().map(|c| c.node).collect()).unwrap_or_default();
    // A plain game clip is its own reference: no need to evaluate it twice.
    let own = anim.is_some_and(|a| a.sofanim.is_none()) && !user_motion;
    let pose = match authored {
        Some(a) if own => Some((world.to_vec(), a)),
        Some(a) => Some((evaluate_nodes_raw(&scene.nodes, &scene.topo_order, Some(a), time_raw, None, None, &[], None), a)),
        None => None,
    };
    follow::apply(&scene.followers, world, &scene.static_world_mats, pose.as_ref().map(|(p, _)| (p.as_slice(), &animated)));
    // Weapons follow their own clip; without one, the idle grip.
    if !scene.grips.iter().any(|g| g.nodes.iter().any(|(n, _)| animated.contains(n))) {
        follow::hold(&scene.grips, &scene.nodes, world, &scene.static_world_mats);
    }
}

/// Pose with EVERY animation of the scene playing at once (each looping on its
/// own duration). Used for map entity layers (e.g. `default_ents.glb`) where
/// each glTF animation drives a different NPC / prop.
pub(super) fn evaluate_nodes_all_anims(scene: &GpuScene, time_raw: f32) -> Vec<Mat4> {
    let anims: Vec<&LoadedAnim> = scene.animations.iter().filter(|a| a.channels.is_some()).collect();
    evaluate_nodes_raw(&scene.nodes, &scene.topo_order, None, time_raw, None, None, &anims, None)
}

/// Compile and inject all user-authored `.sofanim.json` animations into a `GpuScene`
/// under `custom/<name>` so they appear natively in the Editor, Timeline, and Export.
pub(super) fn inject_custom_animations(scene: &mut GpuScene, custom_anims: &[CustomAnimation]) {
    // Strip previously injected `custom/` animations (preserving GLB-native and merged GLTF anims
    // that don't collide with freshly built custom anims).
    scene
        .animations
        .retain(|a| !(a.gltf_anim_idx.is_none() && a.name.starts_with("custom/")));
    scene.anim_by_name.clear();
    for (i, a) in scene.animations.iter().enumerate() {
        scene.anim_by_name.insert(a.name.clone(), i);
    }

    for anim in custom_anims {
        if let Some(compiled) = compile_custom_animation_for_scene(scene, anim) {
            let key = compiled.name.clone();
            if let Some(&existing_idx) = scene.anim_by_name.get(&key) {
                scene.animations[existing_idx] = compiled;
            } else {
                let idx = scene.animations.len();
                scene.anim_by_name.insert(key, idx);
                scene.animations.push(compiled);
            }
        }
    }
}

pub(super) fn sample_channel_t(ch: &AnimChannel, t: f32) -> Option<Vec3> {
    let ChannelData::Translation(ref vals) = ch.data else { return None; };
    if vals.is_empty() || ch.timestamps.is_empty() {
        return None;
    }
    let (i0, i1, alpha) = find_keyframes(&ch.timestamps, t);
    let step = matches!(ch.interpolation, gltf::animation::Interpolation::Step);
    let cubic = matches!(ch.interpolation, gltf::animation::Interpolation::CubicSpline);
    let (a, b) = if cubic {
        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
    } else {
        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
    };
    Some(if step { a } else { a.lerp(b, alpha) })
}

pub(super) fn sample_channel_r(ch: &AnimChannel, t: f32) -> Option<Quat> {
    let ChannelData::Rotation(ref vals) = ch.data else { return None; };
    if vals.is_empty() || ch.timestamps.is_empty() {
        return None;
    }
    let (i0, i1, alpha) = find_keyframes(&ch.timestamps, t);
    let step = matches!(ch.interpolation, gltf::animation::Interpolation::Step);
    let cubic = matches!(ch.interpolation, gltf::animation::Interpolation::CubicSpline);
    let (a, b) = if cubic {
        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
    } else {
        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
    };
    Some(if step { a } else { a.slerp(b, alpha) }.normalize())
}

pub(super) fn compile_custom_animation_for_scene(
    scene: &mut GpuScene,
    anim: &CustomAnimation,
) -> Option<LoadedAnim> {
    let fps = anim.fps.max(1) as f32;
    let total_frames = anim.total_frames.max(2);
    let duration = ((total_frames - 1).max(1) as f32) / fps;

    // Optionally resolve and decode a native base animation so facial/pose overlays
    // authored on top of an idle/run clip play back faithfully as a standalone clip.
    let base_idx = anim
        .base_anim
        .as_deref()
        .filter(|n| !n.starts_with("custom/"))
        .and_then(|n| scene.anim_by_name.get(n).copied());
    if let Some(bi) = base_idx {
        scene.ensure_anim_loaded(bi);
    }

    let base_channels: Vec<AnimChannel> = base_idx
        .and_then(|bi| scene.animations.get(bi))
        .and_then(|a| a.channels.clone())
        .unwrap_or_default();
    let base_dur = base_idx
        .and_then(|bi| scene.animations.get(bi))
        .map(|a| a.duration.max(0.0001))
        .unwrap_or(duration);

    let mut overridden_nodes: BTreeSet<usize> = BTreeSet::new();
    for bone_name in anim.bone_keyframes.keys() {
        if let Some(&nidx) = scene.node_by_name.get(bone_name) {
            overridden_nodes.insert(nidx);
        }
    }

    let mut channels: Vec<AnimChannel> = Vec::new();
    // Preserve non-overridden base channels directly when composing on top of a base clip.
    for ch in &base_channels {
        if !overridden_nodes.contains(&ch.node) {
            channels.push(ch.clone());
        } else if matches!(ch.data, ChannelData::Scale(_)) {
            channels.push(ch.clone());
        }
    }

    // Build sampled frame list (dense enough for Smooth easing & base composition).
    let step = if total_frames > 300 { 2 } else { 1 };
    let mut sample_frames: Vec<i32> = (1..=total_frames).step_by(step).collect();
    if *sample_frames.last().unwrap_or(&1) != total_frames {
        sample_frames.push(total_frames);
    }
    let timestamps: Vec<f32> = sample_frames
        .iter()
        .map(|&f| ((f - 1).max(0) as f32) / fps)
        .collect();

    let interp = if anim.easing == AnimEasing::Step {
        gltf::animation::Interpolation::Step
    } else {
        gltf::animation::Interpolation::Linear
    };

    for (bone_name, track) in &anim.bone_keyframes {
        if track.is_empty() {
            continue;
        }
        let Some(&node_idx) = scene.node_by_name.get(bone_name) else {
            continue;
        };
        let nd = &scene.nodes[node_idx];
        let base_t_ch = base_channels
            .iter()
            .find(|c| c.node == node_idx && matches!(c.data, ChannelData::Translation(_)));
        let base_r_ch = base_channels
            .iter()
            .find(|c| c.node == node_idx && matches!(c.data, ChannelData::Rotation(_)));

        let has_pos = base_t_ch.is_some()
            || track
                .values()
                .any(|d| d.pos_offset[0].abs() > 1e-5 || d.pos_offset[1].abs() > 1e-5 || d.pos_offset[2].abs() > 1e-5);

        let mut rots = Vec::with_capacity(sample_frames.len());
        let mut trans = if has_pos {
            Vec::with_capacity(sample_frames.len())
        } else {
            Vec::new()
        };

        for (&f, &ts) in sample_frames.iter().zip(timestamps.iter()) {
            let d = eval_bone_delta_eased(track, f as f32, anim.easing);
            let t_base = ts % base_dur;
            let br = base_r_ch
                .and_then(|c| sample_channel_r(c, t_base))
                .unwrap_or(nd.base_r);
            let dq = Quat::from_euler(
                EulerRot::XYZ,
                d.rot_deg[0].to_radians(),
                d.rot_deg[1].to_radians(),
                d.rot_deg[2].to_radians(),
            );
            rots.push((br * dq).normalize());

            if has_pos {
                let bt = base_t_ch
                    .and_then(|c| sample_channel_t(c, t_base))
                    .unwrap_or(nd.base_t);
                trans.push(bt + Vec3::from(d.pos_offset));
            }
        }

        channels.push(AnimChannel {
            node: node_idx,
            timestamps: timestamps.clone(),
            interpolation: interp,
            data: ChannelData::Rotation(rots),
        });
        if has_pos {
            channels.push(AnimChannel {
                node: node_idx,
                timestamps: timestamps.clone(),
                interpolation: interp,
                data: ChannelData::Translation(trans),
            });
        }
    }

    let facial_track = if anim.facial_keyframes.is_empty() {
        None
    } else {
        Some((anim.facial_keyframes.clone(), anim.easing, fps))
    };

    if channels.is_empty() && facial_track.is_none() {
        return None;
    }

    Some(LoadedAnim {
        name: anim.clip_name(),
        duration,
        gltf_anim_idx: None,
        sofanim: Some(base_idx),
        channels: Some(channels),
        facial_track,
    })
}

pub(super) fn find_keyframes(ts: &[f32], t: f32) -> (usize, usize, f32) {
    if ts.len() == 1 || t <= ts[0] {
        return (0, 0, 0.0);
    }
    let last = ts.len() - 1;
    if t >= ts[last] {
        return (last, last, 0.0);
    }
    let idx = ts.partition_point(|&v| v <= t).saturating_sub(1);
    let next = (idx + 1).min(last);
    let dt = (ts[next] - ts[idx]).max(1e-6);
    (idx, next, ((t - ts[idx]) / dt).clamp(0.0, 1.0))
}

pub(super) unsafe fn upload_skin_texture(
    gl: &glow::Context,
    tex: glow::NativeTexture,
    skin: &SkinData,
    world_mats: &[Mat4],
) {
    let count = skin.joints.len().max(1);
    let mut floats = Vec::with_capacity(count * 16);
    for (k, &node_idx) in skin.joints.iter().enumerate() {
        let m = world_mats[node_idx] * skin.inv_bind[k];
        floats.extend_from_slice(&m.to_cols_array());
    }
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    let bytes = std::slice::from_raw_parts(floats.as_ptr() as *const u8, floats.len() * 4);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA32F as i32,
        4,
        count as i32,
        0,
        glow::RGBA,
        glow::FLOAT,
        Some(bytes),
    );
}

pub(super) unsafe fn upload_identity_texture(gl: &glow::Context, tex: glow::NativeTexture) {
    let id = Mat4::IDENTITY.to_cols_array();
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    let bytes = std::slice::from_raw_parts(id.as_ptr() as *const u8, 64);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA32F as i32,
        4,
        1,
        0,
        glow::RGBA,
        glow::FLOAT,
        Some(bytes),
    );
}

/// Sample every channel of `anim` at `time_raw` (looped) into the TRS arrays.
fn apply_anim_channels(
    anim: &LoadedAnim,
    time_raw: f32,
    n: usize,
    t_arr: &mut [Vec3],
    r_arr: &mut [Quat],
    s_arr: &mut [Vec3],
) {
        let dur = anim.duration.max(0.0001);
        let t = time_raw % dur;
        for ch in anim.channels.as_deref().unwrap_or(&[]) {
            if ch.node >= n || ch.timestamps.is_empty() {
                continue;
            }
            let (i0, i1, alpha) = find_keyframes(&ch.timestamps, t);
            let step = matches!(ch.interpolation, gltf::animation::Interpolation::Step);
            let cubic = matches!(ch.interpolation, gltf::animation::Interpolation::CubicSpline);
            match &ch.data {
                ChannelData::Translation(vals) if !vals.is_empty() => {
                    let (a, b) = if cubic {
                        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
                    } else {
                        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
                    };
                    let val = if step { a } else { a.lerp(b, alpha) };
                    if val.is_finite() {
                        t_arr[ch.node] = val;
                    }
                }
                ChannelData::Rotation(vals) if !vals.is_empty() => {
                    let (a, b) = if cubic {
                        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
                    } else {
                        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
                    };
                    let val = if step { a } else { a.slerp(b, alpha) };
                    if val.length_squared() > 1e-8 && val.is_finite() {
                        r_arr[ch.node] = val.normalize();
                    }
                }
                ChannelData::Scale(vals) if !vals.is_empty() => {
                    let (a, b) = if cubic {
                        (vals[(i0 * 3 + 1).min(vals.len() - 1)], vals[(i1 * 3 + 1).min(vals.len() - 1)])
                    } else {
                        (vals[i0.min(vals.len() - 1)], vals[i1.min(vals.len() - 1)])
                    };
                    let val = if step { a } else { a.lerp(b, alpha) };
                    if val.is_finite() {
                        s_arr[ch.node] = val;
                    }
                }
                _ => {}
            }
        }
}
