//! Body sections for the model editor: the same idea as the Animator's body
//! part grid (bones grouped by name), applied to the mesh. Every vertex goes
//! to the section whose bones carry most of its skin weight, so a hero splits
//! into head, torso, hips, upper arms, forearms, hands, thighs, shins and
//! feet (left / right apart) plus "gear": everything driven by other bones
//! (weapons, backpacks, hoses, holsters…).
//!
//! Sections follow the skeleton, not the materials, so they cut through
//! clothing that is fused with the body (Haze's trousers end up split into
//! hips / thighs / shins), which is what modelling by body part needs.

use super::blend_mesh::BlendExport;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BodyRegion {
    Head,
    Torso,
    Hips,
    UpperArmL,
    ForearmL,
    HandL,
    UpperArmR,
    ForearmR,
    HandR,
    ThighL,
    ShinL,
    FootL,
    ThighR,
    ShinR,
    FootR,
    Gear,
}

impl BodyRegion {
    pub const ALL: [BodyRegion; 16] = [
        BodyRegion::Head,
        BodyRegion::Torso,
        BodyRegion::Hips,
        BodyRegion::Gear,
        BodyRegion::UpperArmL,
        BodyRegion::UpperArmR,
        BodyRegion::ForearmL,
        BodyRegion::ForearmR,
        BodyRegion::HandL,
        BodyRegion::HandR,
        BodyRegion::ThighL,
        BodyRegion::ThighR,
        BodyRegion::ShinL,
        BodyRegion::ShinR,
        BodyRegion::FootL,
        BodyRegion::FootR,
    ];

    /// Sections usually covered by clothing (what "plain body" smooths).
    pub const CLOTHED: [BodyRegion; 11] = [
        BodyRegion::Torso,
        BodyRegion::Hips,
        BodyRegion::UpperArmL,
        BodyRegion::UpperArmR,
        BodyRegion::ForearmL,
        BodyRegion::ForearmR,
        BodyRegion::ThighL,
        BodyRegion::ThighR,
        BodyRegion::ShinL,
        BodyRegion::ShinR,
        BodyRegion::Gear,
    ];

    /// i18n key of the section's name.
    pub fn key(self) -> &'static str {
        match self {
            BodyRegion::Head => "me_reg_head",
            BodyRegion::Torso => "me_reg_torso",
            BodyRegion::Hips => "me_reg_hips",
            BodyRegion::UpperArmL => "me_reg_upper_arm_l",
            BodyRegion::ForearmL => "me_reg_forearm_l",
            BodyRegion::HandL => "me_reg_hand_l",
            BodyRegion::UpperArmR => "me_reg_upper_arm_r",
            BodyRegion::ForearmR => "me_reg_forearm_r",
            BodyRegion::HandR => "me_reg_hand_r",
            BodyRegion::ThighL => "me_reg_thigh_l",
            BodyRegion::ShinL => "me_reg_shin_l",
            BodyRegion::FootL => "me_reg_foot_l",
            BodyRegion::ThighR => "me_reg_thigh_r",
            BodyRegion::ShinR => "me_reg_shin_r",
            BodyRegion::FootR => "me_reg_foot_r",
            BodyRegion::Gear => "me_reg_gear",
        }
    }

    /// The same section on the other side.
    pub fn mirrored(self) -> BodyRegion {
        use BodyRegion::*;
        match self {
            UpperArmL => UpperArmR,
            UpperArmR => UpperArmL,
            ForearmL => ForearmR,
            ForearmR => ForearmL,
            HandL => HandR,
            HandR => HandL,
            ThighL => ThighR,
            ThighR => ThighL,
            ShinL => ShinR,
            ShinR => ShinL,
            FootL => FootR,
            FootR => FootL,
            r => r,
        }
    }

    /// Overlay colour (linear RGB; red stays below the view's selection marker).
    pub fn color(self) -> [f32; 3] {
        use BodyRegion::*;
        match self {
            Head => [0.90, 0.62, 0.38],
            Torso => [0.42, 0.70, 0.90],
            Hips => [0.55, 0.50, 0.85],
            UpperArmL => [0.45, 0.82, 0.55],
            UpperArmR => [0.30, 0.66, 0.42],
            ForearmL => [0.62, 0.86, 0.45],
            ForearmR => [0.47, 0.70, 0.30],
            HandL => [0.90, 0.80, 0.40],
            HandR => [0.78, 0.66, 0.26],
            ThighL => [0.80, 0.50, 0.85],
            ThighR => [0.64, 0.36, 0.70],
            ShinL => [0.40, 0.78, 0.80],
            ShinR => [0.26, 0.60, 0.64],
            FootL => [0.85, 0.45, 0.50],
            FootR => [0.68, 0.32, 0.38],
            Gear => [0.55, 0.55, 0.58],
        }
    }
}

/// `_l` / `_r` as a side marker: followed by the end or a non-letter
/// (`arm_lower_R` is right only; the `_l` of "lower" does not count).
fn has_side(b: &str, side: u8) -> bool {
    let s = b.as_bytes();
    (0..s.len().saturating_sub(1)).any(|i| s[i] == b'_' && s[i + 1] == side && s.get(i + 2).is_none_or(|c| !c.is_ascii_alphabetic()))
        || b.ends_with(&format!(".{}", side as char))
}

/// Section of one bone, by its name.
pub fn region_of_bone(name: &str) -> BodyRegion {
    use BodyRegion::*;
    let b = name.to_lowercase();
    let any = |keys: &[&str]| keys.iter().any(|k| b.contains(k));
    // Equipment first: `weapon_hand_L` is the gun, not the hand.
    if any(&["weapon", "magazine", "cocking", "muzzle", "holster", "hose", "backpack", "pack", "gun", "prop", "iktarget", "offset", "attach", "_fx"]) {
        return Gear;
    }
    let left = has_side(&b, b'l') || b.contains("left");
    let right = has_side(&b, b'r') || b.contains("right");
    let side = |l: BodyRegion, r: BodyRegion| if right && !left { r } else if left { l } else { Torso };
    if any(&["hand", "finger", "thumb", "wrist", "palm"]) {
        return side(HandL, HandR);
    }
    if any(&["arm_lower", "lowerarm", "forearm", "elbow"]) {
        return side(ForearmL, ForearmR);
    }
    if any(&["arm", "clavicle", "shoulder", "scapula"]) {
        return side(UpperArmL, UpperArmR);
    }
    // Before the feet: `eyeball` is not a foot.
    if any(&["head", "neck", "jaw", "eye", "brow", "lid", "lip", "mouth", "cheek", "nose", "tongue", "chin", "ear", "hair", "face", "teeth"]) {
        return Head;
    }
    if any(&["ankle", "foot", "ball", "toe", "heel"]) {
        return side(FootL, FootR);
    }
    if any(&["leg_lower", "lowerleg", "calf", "knee", "shin"]) {
        return side(ShinL, ShinR);
    }
    if any(&["leg", "thigh"]) {
        return side(ThighL, ThighR);
    }
    if any(&["pelvis", "hip", "root", "waist", "butt"]) {
        return Hips;
    }
    if any(&["spine", "chest", "torso", "breast", "belly", "rib"]) {
        return Torso;
    }
    Gear
}

/// Section of every vertex of every object: the one with the most weight.
pub fn vertex_regions(export: &BlendExport) -> Vec<Vec<BodyRegion>> {
    let bone_region: Vec<BodyRegion> = export.bones.iter().map(|n| region_of_bone(n)).collect();
    export
        .objects
        .iter()
        .map(|o| {
            o.bones
                .iter()
                .zip(&o.weights)
                .map(|(b, w)| {
                    let mut acc: [(BodyRegion, f32); 4] = [(BodyRegion::Gear, 0.0); 4];
                    let mut n = 0;
                    for k in 0..4 {
                        if w[k] <= 0.0 {
                            continue;
                        }
                        let r = bone_region.get(b[k] as usize).copied().unwrap_or(BodyRegion::Gear);
                        match acc[..n].iter_mut().find(|a| a.0 == r) {
                            Some(a) => a.1 += w[k],
                            None => {
                                acc[n] = (r, w[k]);
                                n += 1;
                            }
                        }
                    }
                    acc[..n].iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0).unwrap_or(BodyRegion::Gear)
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use BodyRegion::*;

    #[test]
    fn classifies_deadlock_bones() {
        for (bone, r) in [
            ("head", Head),
            ("neck_0", Head),
            ("spine_2", Torso),
            ("pelvis", Hips),
            ("clavicle_L", UpperArmL),
            ("arm_upper_R", UpperArmR),
            ("arm_lower_L", ForearmL),
            ("forearm_tie_0_R", ForearmR),
            ("hand_L", HandL),
            ("finger_index_1_R", HandR),
            ("leg_upper_L", ThighL),
            ("leg_lower_R", ShinR),
            ("ankle_L", FootL),
            ("ball_R", FootR),
            ("eyeball_L", Head),
            ("weapon_hand_L", Gear),
            ("hose_top_L_backpack", Gear),
            ("back_waist_pack_top", Gear),
            ("holster_R", Gear),
            ("leg_L_IKTARGET", Gear),
        ] {
            assert_eq!(region_of_bone(bone), r, "{bone}");
            assert_eq!(region_of_bone(bone).mirrored().mirrored(), r);
        }
    }
}

#[cfg(test)]
mod real_tests {
    use super::super::mesh_edit::EditMesh;
    use super::BodyRegion;
    use std::path::PathBuf;

    /// `SOF_GLB=<hero.glb> cargo test region_stats_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn region_stats_real() {
        let glb = std::env::var("SOF_GLB")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("assets/heroes/haze/haze.glb"));
        let t = std::time::Instant::now();
        let mesh = EditMesh::new(super::super::hero_mesh::export_from_glb(&glb).unwrap());
        eprintln!("loaded in {:?}", t.elapsed());
        for s in mesh.region_stats() {
            let tris = mesh.region_tris(&[s.region]);
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for (o, t) in &tris {
                for &v in &mesh.export.objects[*o].triangles[*t as usize] {
                    let p = mesh.export.objects[*o].positions[v as usize];
                    lo = lo.min(p[2]);
                    hi = hi.max(p[2]);
                }
            }
            let y: f32 = tris.iter().map(|(o, t)| mesh.export.objects[*o].positions[mesh.export.objects[*o].triangles[*t as usize][0] as usize][1]).sum::<f32>() / tris.len().max(1) as f32;
            eprintln!("{:?}: {} tris, z {lo:.2}..{hi:.2}, mean y {y:.2}", s.region, s.tris);
        }
        // Plain body: gear off, clothed sections smoothed.
        let mut mesh = mesh;
        let t = std::time::Instant::now();
        mesh.select_regions(&[BodyRegion::Gear], super::super::mesh_edit::SelectOp::Set);
        let n = mesh.delete_selected_faces();
        let clothed: Vec<BodyRegion> = BodyRegion::CLOTHED.iter().copied().filter(|&r| r != BodyRegion::Gear).collect();
        let loose = mesh.loose_pieces(&mesh.pieces(), &clothed);
        eprintln!("loose pieces: {} ({} tris)", loose.len(), loose.iter().map(|p| p.1.len()).sum::<usize>());
        for (o, tris) in &loose {
            mesh.select_tris(*o, tris);
        }
        mesh.delete_selected_faces();
        mesh.select_regions(&clothed, super::super::mesh_edit::SelectOp::Set);
        let sel = mesh.selection.len();
        mesh.relax_selection(12, 0.0);
        eprintln!("gear {n} tris removed, {sel} vertices smoothed in {:?}", t.elapsed());
        assert!(mesh.region_tris(&[BodyRegion::Gear]).is_empty());
        // `SOF_OBJ=<file.obj>`: the result as OBJ (game axes), to look at.
        if let Ok(out) = std::env::var("SOF_OBJ") {
            use std::fmt::Write;
            let mut txt = String::new();
            let mut base = 1;
            for (oi, o) in mesh.export.objects.iter().enumerate() {
                for p in &o.positions {
                    writeln!(txt, "v {} {} {}", p[0], p[1], p[2]).unwrap();
                }
                for (ti, t) in o.triangles.iter().enumerate() {
                    if !mesh.deleted[oi][ti] {
                        writeln!(txt, "f {} {} {}", t[0] + base, t[1] + base, t[2] + base).unwrap();
                    }
                }
                base += o.positions.len() as u32;
            }
            std::fs::write(out, txt).unwrap();
        }
    }
}
