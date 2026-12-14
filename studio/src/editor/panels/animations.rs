//! Editor → Animations: the active model's clips filtered by source (game,
//! included, own), a live 3D preview (click) and "add to timeline"
//! (double-click or the + button). Importing lives at the bottom.

use super::*;
use crate::animator::{source_chips, source_counts, AnimSource};
use crate::app::skin_import::model_card_label;
use crate::ui_kit::{Btn, Section, Variant};

/// Category filters for the game's own clips, in display order.
const CATEGORIES: [(AnimCategoryFilter, &str); 6] = [
    (AnimCategoryFilter::All, "ed_anim_cat_all"),
    (AnimCategoryFilter::IdleUi, "ed_anim_cat_idle"),
    (AnimCategoryFilter::Move, "ed_anim_cat_move"),
    (AnimCategoryFilter::Combat, "ed_anim_cat_combat"),
    (AnimCategoryFilter::Ability, "ed_anim_cat_ability"),
    (AnimCategoryFilter::Other, "ed_anim_cat_other"),
];

pub(super) struct AnimationsCtx<'a> {
    pub local_glbs: &'a [PathBuf],
    pub vp_anims: &'a [(String, f32)],
    pub fps: u32,
    pub busy: bool,
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    i18n: &I18n,
    cx: &AnimationsCtx,
    import_source_glb: &mut Option<PathBuf>,
    action: &mut EditorAction,
) {
    egui::TopBottomPanel::bottom("ed_anims_footer")
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            ui_kit::divider(ui);
            preview_card(ui, ed, i18n, cx.fps);
            import_section(ui, i18n, cx, import_source_glb, action);
        });

    egui::CentralPanel::default().frame(egui::Frame::none()).show_inside(ui, |ui| {
        let counts = source_counts(cx.vp_anims, &ed.included_clips);
        source_chips(ui, &mut ed.anim_browser_source, i18n, Some(counts));
        ui.add_space(space::SM);
        ui_kit::search_field(ui, &mut ed.anim_browser_search, &i18n.t("ed_anim_search"));
        // Idle / movement / combat… only make sense for the game's clips.
        let game = ed.anim_browser_source == AnimSource::Game;
        if game {
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
                for (cat, key) in CATEGORIES {
                    ui_kit::chip_value(ui, &mut ed.anim_browser_cat, cat, &i18n.t(key));
                }
            });
        }
        ui.add_space(space::SM);

        if cx.vp_anims.is_empty() {
            ui_kit::empty_state(ui, Icon::Animation, &i18n.t("tl_no_anims"), &i18n.t("ed_anim_empty"));
            return;
        }
        let needle = ed.anim_browser_search.trim().to_lowercase();
        let clips: Vec<&(String, f32)> = cx
            .vp_anims
            .iter()
            .filter(|(name, _)| {
                AnimSource::of(name, &ed.included_clips) == ed.anim_browser_source
                    && (!game || matches_anim_category(name, ed.anim_browser_cat))
                    && (needle.is_empty() || name.to_lowercase().contains(&needle))
            })
            .collect();
        if clips.is_empty() {
            ui_kit::empty_state(ui, Icon::Search, &i18n.t("tl_no_matches"), "");
            return;
        }
        clip_list(ui, ed, i18n, &clips, cx.fps);
    });
}

fn clip_list(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, clips: &[&(String, f32)], fps: u32) {
    let add_tip = i18n.t("tl_add_clip");
    let mut picked: Option<(String, f32, bool)> = None;
    egui::ScrollArea::vertical()
        .id_salt("ed_anim_list")
        .auto_shrink([false, false])
        .show_rows(ui, size::ROW, clips.len(), |ui, range| {
            for (name, dur) in clips[range].iter().map(|c| (&c.0, c.1)) {
                let previewing = ed.preview_anim.as_ref().is_some_and(|p| p.anim == *name);
                let selected = previewing || ed.clip_picker_anim.as_deref() == Some(name.as_str());
                let short = name.rsplit('/').next().unwrap_or(name);
                let mut add = false;
                let resp = ui_kit::list_row(ui, ("ed_anim_row", name.as_str()), selected, |ui, hovered| {
                    let (icon, tint) = if previewing {
                        (Icon::PlayArrow, theme::ACCENT())
                    } else {
                        (Icon::Animation, theme::TEXT_MUTED())
                    };
                    ui.add(icons::image(ui.ctx(), icon, size::ICON, tint));
                    row_text(ui, short, Some(&format!("{dur:.1} s")), previewing, false, row_actions_w(1));
                    if hovered && ui_kit::icon_button_sm(ui, Icon::Add, &add_tip).clicked() {
                        add = true;
                    }
                });
                if add || resp.double_clicked() {
                    picked = Some((name.clone(), dur, true));
                } else if resp.clicked() {
                    picked = Some((name.clone(), dur, false));
                }
                resp.on_hover_text(name);
            }
        });

    if let Some((name, dur, add_now)) = picked {
        ed.clip_picker_anim = Some(name.clone());
        ed.playing = false;
        ed.preview_anim = Some(AnimPreview { anim: name.clone(), duration: dur.max(0.05), time: 0.0, playing: true });
        if add_now {
            ed.add_clip(name, dur, fps);
        }
    }
}

/// Scrub / play / add controls of the clip being previewed.
fn preview_card(ui: &mut egui::Ui, ed: &mut EditorState, i18n: &I18n, fps: u32) {
    let Some(prev) = ed.preview_anim.as_mut() else {
        ui.add_space(space::XS);
        ui_kit::hint(ui, i18n.t("ed_anim_preview_hint"));
        ui.add_space(space::XS);
        return;
    };
    let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim).to_string();
    let dur = prev.duration.max(0.05);
    let total_f = ((dur * fps as f32).round() as i32).max(1);
    let cur_f = ((prev.time * fps as f32).round() as i32).clamp(0, total_f);

    ui.add_space(space::XS);
    ui.add(egui::Label::new(theme::strong(short)).truncate());
    ui.label(theme::mono(format!("{:.2}s / {:.2}s  ({}/{}f)", prev.time, dur, cur_f, total_f)));
    ui.spacing_mut().slider_width = ui.available_width();
    if ui.add(egui::Slider::new(&mut prev.time, 0.0..=dur).show_value(false)).dragged() {
        prev.playing = false;
    }

    let mut add = false;
    let mut close = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
        let (icon, key) = if prev.playing { (Icon::Pause, "vp_pause") } else { (Icon::PlayArrow, "vp_play") };
        if ui.add(sm(Btn::icon_only(Variant::Secondary, icon)).tooltip(i18n.t(key))).clicked() {
            prev.playing = !prev.playing;
        }
        if ui.add(sm(Btn::primary(i18n.t("tl_add_clip")).icon(Icon::Add))).clicked() {
            add = true;
        }
        if ui.add(sm(Btn::ghost(i18n.t("ed_anim_stop_preview")))).clicked() {
            close = true;
        }
    });
    ui.add_space(space::XS);

    let (name, clip_dur) = (prev.anim.clone(), prev.duration);
    if add {
        ed.add_clip(name, clip_dur, fps);
    }
    if close {
        ed.preview_anim = None;
    }
}

fn import_section(
    ui: &mut egui::Ui,
    i18n: &I18n,
    cx: &AnimationsCtx,
    import_source_glb: &mut Option<PathBuf>,
    action: &mut EditorAction,
) {
    Section::new("ed_anim_import", &i18n.t("ed_anim_import_heading"))
        .icon(Icon::UploadFile)
        .default_open(false)
        .show(ui, |ui| {
            let b = Btn::secondary(i18n.t("pnl_import_anim")).icon(Icon::UploadFile).fill_width();
            if ui.add_enabled(!cx.busy, b).clicked() {
                *action = EditorAction::ImportCustomAnim;
            }
            if cx.local_glbs.is_empty() {
                return;
            }
            ui.add_space(space::XS);
            let cur = import_source_glb.as_ref().map(|p| model_card_label(p)).unwrap_or_default();
            ui_kit::prop_combo(ui, "ed_import_local_glb", &i18n.t("pnl_anim_from_model"), cur, |ui| {
                for g in cx.local_glbs {
                    ui.selectable_value(import_source_glb, Some(g.clone()), model_card_label(g));
                }
            });
            if let Some(src) = import_source_glb.clone() {
                let b = Btn::secondary(i18n.t("ed_btn_import_local_glb")).icon(Icon::Download).fill_width();
                if ui.add_enabled(!cx.busy, b).clicked() {
                    *action = EditorAction::ImportLocalGlb(src);
                }
            }
        });
}
