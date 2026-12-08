//! Editor tool panel entry point and the pure filters its tabs share. The
//! panel UI itself lives in [`super::panels`] (one module per tool tab).

use super::*;

pub use super::panels::{draw_editor_tool_panel, draw_model_parts_ui};

pub(super) fn matches_bone_group(bone: &str, group: BoneGroupFilter) -> bool {
    let b = bone.to_lowercase();
    let is_left = b.contains("_l") || b.contains("left") || b.ends_with(".l");
    let is_right = b.contains("_r") || b.contains("right") || b.ends_with(".r");
    match group {
        BoneGroupFilter::All => true,
        BoneGroupFilter::Head => b.contains("head") || b.contains("neck") || b.contains("jaw") || b.contains("eye") || b.contains("brow"),
        BoneGroupFilter::Torso => b.contains("spine") || b.contains("pelvis") || b.contains("chest") || b.contains("hips") || b.contains("root"),
        BoneGroupFilter::ArmL => is_left && (b.contains("arm") || b.contains("clavicle") || b.contains("shoulder") || b.contains("hand") || b.contains("elbow") || b.contains("finger") || b.contains("wrist")),
        BoneGroupFilter::ArmR => is_right && (b.contains("arm") || b.contains("clavicle") || b.contains("shoulder") || b.contains("hand") || b.contains("elbow") || b.contains("finger") || b.contains("wrist")),
        BoneGroupFilter::Legs => b.contains("leg") || b.contains("thigh") || b.contains("calf") || b.contains("knee") || b.contains("foot") || b.contains("ankle") || b.contains("toe"),
    }
}

pub(super) fn short_part_label(raw: &str) -> &str {
    raw.split_once('.').map(|(_, rest)| rest).unwrap_or(raw)
}

pub(super) fn matches_vfx_category(entry: &str, cat: VfxCategoryFilter) -> bool {
    if cat == VfxCategoryFilter::All {
        return true;
    }
    let lo = entry.to_lowercase();
    match cat {
        VfxCategoryFilter::All => true,
        VfxCategoryFilter::Abilities => lo.contains("abilities/") || lo.contains("heroes"),
        VfxCategoryFilter::Weapons => lo.contains("weapon") || lo.contains("bullet") || lo.contains("impact") || lo.contains("muzzle"),
        VfxCategoryFilter::Ambient => lo.contains("ambient") || lo.contains("environment") || lo.contains("map") || lo.contains("fire") || lo.contains("smoke"),
        VfxCategoryFilter::Ui => lo.contains("status") || lo.contains("ui") || lo.contains("hud") || lo.contains("item"),
    }
}

pub(super) fn matches_anim_category(name: &str, cat: AnimCategoryFilter) -> bool {
    if cat == AnimCategoryFilter::All {
        return true;
    }
    let is_custom = name.starts_with("custom/");
    if cat == AnimCategoryFilter::Custom {
        return is_custom;
    }
    let lo = name.to_lowercase();
    let is_idle_ui = lo.contains("idle")
        || lo.contains("ui_")
        || lo.contains("emote")
        || lo.contains("select")
        || lo.contains("lobby")
        || lo.contains("shop")
        || lo.contains("stand")
        || lo.contains("pose");
    let is_move = lo.contains("run")
        || lo.contains("walk")
        || lo.contains("sprint")
        || lo.contains("dash")
        || lo.contains("jump")
        || lo.contains("fall")
        || lo.contains("land")
        || lo.contains("crouch")
        || lo.contains("slide")
        || lo.contains("zipline")
        || lo.contains("mantle")
        || lo.contains("air")
        || lo.contains("move");
    let is_combat = lo.contains("fire")
        || lo.contains("shoot")
        || lo.contains("attack")
        || lo.contains("melee")
        || lo.contains("punch")
        || lo.contains("reload")
        || lo.contains("aim")
        || lo.contains("parry")
        || lo.contains("hit")
        || lo.contains("gun")
        || lo.contains("weapon");
    let is_ability = lo.contains("cast")
        || lo.contains("ability")
        || lo.contains("ult")
        || lo.contains("skill")
        || lo.contains("channel")
        || lo.contains("throw")
        || lo.contains("summon")
        || lo.contains("magic")
        || lo.contains("spell")
        || lo.contains("death")
        || lo.contains("die")
        || lo.contains("stun")
        || lo.contains("sleep")
        || lo.contains("knock");
    match cat {
        AnimCategoryFilter::All => true,
        AnimCategoryFilter::Custom => is_custom,
        AnimCategoryFilter::IdleUi => is_idle_ui,
        AnimCategoryFilter::Move => is_move,
        AnimCategoryFilter::Combat => is_combat,
        AnimCategoryFilter::Ability => is_ability,
        AnimCategoryFilter::Other => !is_custom && !is_idle_ui && !is_move && !is_combat && !is_ability,
    }
}
