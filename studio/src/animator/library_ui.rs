//! Animator "Saved & Share" tab: animation metadata, share / import actions
//! and the list of saved `.sofanim.json` animations.

use super::widgets::plabel;
use super::*;
use crate::theme::{size, space};
use crate::ui_kit::{self, Btn, BtnSize, Tab, Tone};

pub(super) fn draw_library_subtab(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    saved_anims: &[SavedAnimEntry],
) -> AnimatorAction {
    let mut action = AnimatorAction::None;

    let meta_title = i18n.t("an_meta_heading");
    ui_kit::Section::new("an_lib_meta", &meta_title).icon(Icon::Share).show(ui, |ui| {
        ui_kit::hint(ui, i18n.t("an_share_hint"));
        ui.add_space(space::XS);
        ui_kit::property_row(ui, &plabel(i18n, "an_author_label"), |ui| {
            ui.add_sized(
                [ui.available_width(), size::CONTROL_SM],
                egui::TextEdit::singleline(&mut st.author).hint_text(i18n.t("an_author_hint")),
            );
        });
        let cats = [
            Tab::new(CustomAnimCategory::Facial, Icon::Face, i18n.t("an_cat_facial")),
            Tab::new(CustomAnimCategory::Pose, Icon::AccessibilityNew, i18n.t("an_cat_pose")),
            Tab::new(CustomAnimCategory::FullBody, Icon::Person, i18n.t("an_cat_fullbody")),
        ];
        if let Some(c) = ui_kit::property_row(ui, &plabel(i18n, "an_category_label"), |ui| {
            ui_kit::segmented(ui, st.category, &cats)
        }) {
            st.category = c;
        }
        ui_kit::property_row(ui, &plabel(i18n, "an_desc_label"), |ui| {
            ui.add_sized(
                [ui.available_width(), size::CONTROL_SM],
                egui::TextEdit::singleline(&mut st.description).hint_text(i18n.t("an_desc_placeholder")),
            );
        });
        ui_kit::property_row(ui, &plabel(i18n, "an_tags_label"), |ui| {
            ui.add_sized(
                [ui.available_width(), size::CONTROL_SM],
                egui::TextEdit::singleline(&mut st.tags_text).hint_text(i18n.t("an_tags_hint")),
            );
        });

        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
            if ui
                .add(Btn::secondary(i18n.t("an_send_editor")).icon(Icon::Movie).size(BtnSize::Sm))
                .clicked()
            {
                action = AnimatorAction::SendToEditorAsClip(st.to_custom_animation());
            }
            if ui
                .add(Btn::ghost(i18n.t("an_copy_share_json")).icon(Icon::Share).size(BtnSize::Sm))
                .clicked()
            {
                action = AnimatorAction::CopyShareJson(st.to_custom_animation());
            }
            if ui
                .add(Btn::ghost(i18n.t("an_import_file")).icon(Icon::Download).size(BtnSize::Sm))
                .clicked()
            {
                action = AnimatorAction::ImportFile;
            }
            if ui
                .add(
                    Btn::ghost(i18n.t("an_paste_json"))
                        .icon(Icon::ContentCopy)
                        .size(BtnSize::Sm)
                        .selected(st.show_paste_json),
                )
                .clicked()
            {
                st.show_paste_json = !st.show_paste_json;
            }
            if ui_kit::icon_button_sm(ui, Icon::FolderOpen, &i18n.t("an_open_folder")).clicked() {
                action = AnimatorAction::OpenAnimsFolder;
            }
        });

        if st.show_paste_json {
            ui.add_space(space::XS);
            ui_kit::hint(ui, i18n.t("an_paste_json_hint"));
            ui.add(
                egui::TextEdit::multiline(&mut st.paste_json_buf)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .code_editor(),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                if ui
                    .add_enabled(
                        !st.paste_json_buf.trim().is_empty(),
                        Btn::secondary(i18n.t("an_import_pasted")).icon(Icon::Check).size(BtnSize::Sm),
                    )
                    .clicked()
                {
                    action = AnimatorAction::ImportJson(st.paste_json_buf.clone());
                }
                if ui.add(Btn::ghost(i18n.t("comp_paint_cancel")).size(BtnSize::Sm)).clicked() {
                    st.show_paste_json = false;
                    st.paste_json_buf.clear();
                }
            });
        }
    });

    let list_title = i18n.t("an_saved_list_heading");
    ui_kit::Section::new("an_lib_list", &list_title)
        .icon(Icon::VideoLibrary)
        .subtitle(saved_anims.len().to_string())
        .show(ui, |ui| {
            if saved_anims.is_empty() {
                ui_kit::empty_state(ui, Icon::VideoLibrary, &i18n.t("an_saved_empty_title"), &i18n.t("an_saved_empty"));
                return;
            }
            ui_kit::search_field(ui, &mut st.library_search, &i18n.t("ed_anim_search"));
            ui.add_space(space::XS);

            let q = st.library_search.trim().to_lowercase();
            for entry in saved_anims {
                let a = &entry.anim;
                if !q.is_empty()
                    && !a.name.to_lowercase().contains(&q)
                    && !a.author.to_lowercase().contains(&q)
                    && !a.target_hero.to_lowercase().contains(&q)
                    && !a.tags.iter().any(|t| t.to_lowercase().contains(&q))
                {
                    continue;
                }
                let a_act = saved_anim_row(ui, st, i18n, entry);
                if !matches!(a_act, AnimatorAction::None) {
                    action = a_act;
                }
            }
        });

    action
}

/// One saved animation: category badge, name and a caption line; actions
/// (add to Editor, edit, more…) appear on hover.
fn saved_anim_row(
    ui: &mut egui::Ui,
    st: &mut AnimatorState,
    i18n: &I18n,
    entry: &SavedAnimEntry,
) -> AnimatorAction {
    let a = &entry.anim;
    let mut action = AnimatorAction::None;
    let (cat_tone, cat_key) = match a.category {
        CustomAnimCategory::Facial => (Tone::Warning, "an_cat_facial"),
        CustomAnimCategory::Pose => (Tone::Accent, "an_cat_pose"),
        CustomAnimCategory::FullBody => (Tone::Success, "an_cat_fullbody"),
    };
    let stats = i18n
        .t("an_lib_stats")
        .replace("{frames}", &a.total_frames.to_string())
        .replace("{fps}", &a.fps.to_string())
        .replace("{bones}", &a.bone_keyframes.len().to_string())
        .replace("{faces}", &a.facial_keyframes.len().to_string());
    let mut caption = Vec::new();
    if !a.author.is_empty() {
        caption.push(i18n.tf("an_lib_by", "name", &a.author));
    }
    if !a.target_hero.is_empty() {
        caption.push(i18n.tf("an_lib_hero", "name", &a.target_hero));
    }
    caption.push(stats);
    let caption = caption.join("  ·  ");

    let more_id = ui.make_persistent_id(("an_lib_more", &entry.path));
    let more_open = ui.memory(|m| m.is_popup_open(more_id));
    let row_h = size::ROW + space::MD;
    let resp = ui_kit::list_row_h(ui, ("an_lib_row", &entry.path), false, row_h, |ui, hovered| {
        let show_actions = hovered || more_open;
        let actions_w = if show_actions { size::CONTROL_SM * 3.0 + space::XXS * 2.0 + space::XS } else { 0.0 };
        ui_kit::badge(ui, &i18n.t(cat_key), cat_tone);
        let text_w = (ui.available_width() - actions_w).max(size::CONTROL);
        ui.allocate_ui_with_layout(
            egui::vec2(text_w, row_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(space::SM);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    if entry.is_builtin {
                        ui_kit::badge(ui, &i18n.t("an_badge_default"), Tone::Neutral);
                    }
                    ui.add(egui::Label::new(theme::strong(&a.name)).truncate());
                });
                ui.add(egui::Label::new(theme::caption(&caption)).truncate());
            },
        );
        if !show_actions {
            return;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XXS;
            let more = ui_kit::icon_button_sm(ui, Icon::MoreVert, &i18n.t("an_lib_more"));
            if more.clicked() {
                ui.memory_mut(|m| m.toggle_popup(more_id));
            }
            egui::popup::popup_below_widget(ui, more_id, &more, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(size::INPUT_W * 0.75);
                if ui
                    .add(Btn::ghost(i18n.t("an_btn_layer_editor")).icon(Icon::Layers).size(BtnSize::Sm).fill_width())
                    .on_hover_text(i18n.t("an_layer_editor_tip"))
                    .clicked()
                {
                    action = AnimatorAction::LayerOntoEditor(a.clone());
                }
                if ui
                    .add(Btn::ghost(i18n.t("an_btn_share_short")).icon(Icon::Share).size(BtnSize::Sm).fill_width())
                    .clicked()
                {
                    action = AnimatorAction::CopyShareJson(a.clone());
                }
                if !entry.is_builtin
                    && ui
                        .add(Btn::ghost(i18n.t("an_lib_delete")).icon(Icon::Delete).size(BtnSize::Sm).fill_width())
                        .clicked()
                {
                    action = AnimatorAction::DeleteSaved(entry.path.clone());
                }
            });
            if ui_kit::icon_button_sm(ui, Icon::Tune, &i18n.t("an_btn_edit")).clicked() {
                st.load_custom_animation(a);
                st.set_banner(i18n.tf("an_msg_loaded", "name", &a.name), false);
            }
            if ui_kit::icon_button_sm(ui, Icon::Movie, &i18n.t("an_btn_use_clip")).clicked() {
                action = AnimatorAction::SendToEditorAsClip(a.clone());
            }
        });
    });
    if !a.description.is_empty() {
        resp.on_hover_text(&a.description);
    }
    action
}
