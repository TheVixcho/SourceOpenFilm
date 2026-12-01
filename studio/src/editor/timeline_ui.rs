//! Editor bottom multi-track timeline (per-channel clips, selectable/draggable Bone,
//! Camera, and Light keyframes, particle bars) and live Animation Browser.

use super::*;

pub(super) fn draw_bottom_tab_switcher(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    anim_count: usize,
    i18n: &I18n,
) {
    let tl_lbl = i18n.t("ed_timeline");
    let an_lbl = format!("{} ({})", i18n.t("ed_bottom_anims"), anim_count);
    let tl_btn = if ed.bottom_tab == EditorBottomTab::Timeline {
        theme::primary_button(&tl_lbl)
    } else {
        egui::Button::new(tl_lbl)
    };
    if ui.add(tl_btn).clicked() {
        ed.bottom_tab = EditorBottomTab::Timeline;
        ed.preview_anim = None;
    }
    let an_btn = if ed.bottom_tab == EditorBottomTab::Animations {
        theme::accent_button(&an_lbl)
    } else {
        egui::Button::new(an_lbl)
    };
    if ui.add(an_btn).clicked() {
        ed.bottom_tab = EditorBottomTab::Animations;
        ed.playing = false;
    }
}

pub fn draw_editor_bottom_panel(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    particles: &[ParticleEmitter],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    match ed.bottom_tab {
        EditorBottomTab::Timeline => draw_editor_timeline(ui, ed, vp_anims.len(), particles, i18n, fps),
        EditorBottomTab::Animations => draw_editor_anim_browser(ui, ed, vp_anims, i18n, fps),
    }
}

pub(super) fn draw_editor_anim_browser(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    vp_anims: &[(String, f32)],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    theme::card_frame().show(ui, |ui| {
        // Top header bar: Bottom tabs + search + category chips.
        ui.horizontal_wrapped(|ui| {
            draw_bottom_tab_switcher(ui, ed, vp_anims.len(), i18n);
            ui.separator();

            ui.add(
                egui::TextEdit::singleline(&mut ed.anim_browser_search)
                    .hint_text(i18n.t("ed_anim_search"))
                    .desired_width(190.0),
            );
            if !ed.anim_browser_search.is_empty() && ui.small_button("x").clicked() {
                ed.anim_browser_search.clear();
            }
            ui.separator();

            for (cat, key) in [
                (AnimCategoryFilter::All, "ed_anim_cat_all"),
                (AnimCategoryFilter::Custom, "ed_anim_cat_custom"),
                (AnimCategoryFilter::IdleUi, "ed_anim_cat_idle"),
                (AnimCategoryFilter::Move, "ed_anim_cat_move"),
                (AnimCategoryFilter::Combat, "ed_anim_cat_combat"),
                (AnimCategoryFilter::Ability, "ed_anim_cat_ability"),
                (AnimCategoryFilter::Other, "ed_anim_cat_other"),
            ] {
                let active = ed.anim_browser_cat == cat;
                let lbl = i18n.t(key);
                let btn = if active {
                    theme::primary_button(&lbl)
                } else {
                    egui::Button::new(lbl)
                };
                if ui.add(btn).clicked() {
                    ed.anim_browser_cat = cat;
                }
            }
        });

        ui.add_space(4.0);

        if vp_anims.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(i18n.t("ed_anim_empty"))
                        .color(theme::TEXT_MUTED()),
                );
            });
            return;
        }

        let needle = ed.anim_browser_search.trim().to_lowercase();
        let filtered: Vec<&(String, f32)> = vp_anims
            .iter()
            .filter(|(name, _)| {
                matches_anim_category(name, ed.anim_browser_cat)
                    && (needle.is_empty() || name.to_lowercase().contains(&needle))
            })
            .collect();

        let body_h = 186.0_f32;
        let total_w = ui.available_width().max(480.0);
        let preview_w = (total_w * 0.28).clamp(240.0, 340.0);
        let list_w = (total_w - preview_w - 12.0).max(220.0);

        ui.horizontal_top(|ui| {
            // LEFT: Non-dropdown scrollable animation grid (click = live 3D preview, double-click = add clip).
            ui.allocate_ui(Vec2::new(list_w, body_h), |ui| {
                egui::Frame::none()
                    .fill(theme::BG_DARK())
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("ed_anim_browser_scroll")
                            .max_height(body_h - 12.0)
                            .show(ui, |ui| {
                                let cols = if list_w >= 680.0 {
                                    3
                                } else if list_w >= 420.0 {
                                    2
                                } else {
                                    1
                                };
                                let tile_w = ((list_w - 28.0) / cols as f32 - 6.0).max(140.0);
                                let mut clicked_anim: Option<(String, f32, bool)> = None;

                                egui::Grid::new("ed_anim_browser_grid")
                                    .num_columns(cols)
                                    .spacing(Vec2::new(6.0, 5.0))
                                    .show(ui, |ui| {
                                        for (idx, (name, dur)) in filtered.iter().enumerate() {
                                            let short = name.rsplit('/').next().unwrap_or(name);
                                            let frames = ((*dur * fps as f32).round() as i32).max(1);
                                            let is_previewing = ed
                                                .preview_anim
                                                .as_ref()
                                                .map(|p| p.anim == *name)
                                                .unwrap_or(false);
                                            let is_picked = ed.clip_picker_anim.as_deref() == Some(name.as_str());
                                            let is_custom = name.starts_with("custom/");
                                            let fill = if is_previewing {
                                                theme::ACCENT_BLUE()
                                            } else if is_picked {
                                                Color32::from_rgb(47, 89, 158)
                                            } else if is_custom {
                                                Color32::from_rgb(44, 52, 42)
                                            } else {
                                                theme::BG_WIDGET()
                                            };
                                            let stroke = if is_previewing {
                                                Stroke::new(1.5_f32, Color32::WHITE.linear_multiply(0.85))
                                            } else if is_custom {
                                                Stroke::new(1.0_f32, theme::ACCENT_AMBER().linear_multiply(0.7))
                                            } else {
                                                Stroke::new(1.0_f32, theme::BORDER_SUBTLE())
                                            };
                                            let tile_lbl = format!(
                                                "{}{}{}  ·  {:.1}s ({}f)",
                                                if is_previewing { "> " } else { "" },
                                                if is_custom { "* " } else { "" },
                                                short,
                                                dur,
                                                frames
                                            );
                                            let btn = egui::Button::new(
                                                egui::RichText::new(tile_lbl)
                                                    .small()
                                                    .color(if is_previewing {
                                                        Color32::WHITE
                                                    } else {
                                                        theme::TEXT_PRIMARY()
                                                    }),
                                            )
                                            .fill(fill)
                                            .stroke(stroke)
                                            .truncate()
                                            .min_size(Vec2::new(tile_w, 24.0));
                                            let resp = ui.add_sized(Vec2::new(tile_w, 24.0), btn);
                                            if resp.double_clicked() {
                                                clicked_anim = Some((name.clone(), *dur, true));
                                            } else if resp.clicked() {
                                                clicked_anim = Some((name.clone(), *dur, false));
                                            }
                                            resp.on_hover_text(format!("{} ({:.2}s · {}f)", name, dur, frames));

                                            if (idx + 1) % cols == 0 {
                                                ui.end_row();
                                            }
                                        }
                                    });

                                if let Some((name, dur, add_now)) = clicked_anim {
                                    ed.clip_picker_anim = Some(name.clone());
                                    ed.playing = false;
                                    ed.preview_anim = Some(AnimPreview {
                                        anim: name.clone(),
                                        duration: dur.max(0.05),
                                        time: 0.0,
                                        playing: true,
                                    });
                                    if add_now {
                                        ed.add_clip(name, dur, fps);
                                    }
                                }
                            });
                    });
            });

            // RIGHT: Live 3D Preview Inspector & Add to Timeline controls.
            ui.allocate_ui(Vec2::new(preview_w, body_h), |ui| {
                egui::Frame::none()
                    .fill(theme::BG_WIDGET())
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.set_min_height(body_h - 16.0);
                        ui.strong(
                            egui::RichText::new(i18n.t("ed_anim_preview_heading"))
                                .color(theme::ACCENT_AMBER()),
                        );
                        ui.separator();

                        if let Some(ref mut prev) = ed.preview_anim {
                            let short = prev.anim.rsplit('/').next().unwrap_or(&prev.anim).to_string();
                            let dur = prev.duration.max(0.05);
                            let total_f = ((dur * fps as f32).round() as i32).max(1);
                            let cur_f = ((prev.time * fps as f32).round() as i32).clamp(0, total_f);

                            ui.label(
                                egui::RichText::new(&short)
                                    .strong()
                                    .color(theme::ACCENT_BLUE()),
                            );
                            ui.monospace(format!(
                                "{:.2}s / {:.2}s  ({}/{}f)",
                                prev.time, dur, cur_f, total_f
                            ));

                            // Scrub slider to inspect any frame of the previewed animation live in 3D.
                            let sl = ui.add(
                                egui::Slider::new(&mut prev.time, 0.0..=dur)
                                    .show_value(false),
                            );
                            if sl.dragged() {
                                prev.playing = false;
                            }

                            ui.add_space(4.0);
                            let mut add_requested = false;
                            let mut close_preview = false;
                            ui.horizontal_wrapped(|ui| {
                                let play_lbl = if prev.playing {
                                    i18n.t("vp_pause")
                                } else {
                                    i18n.t("vp_play")
                                };
                                if ui.button(play_lbl).clicked() {
                                    prev.playing = !prev.playing;
                                }
                                if ui.add(theme::accent_button(&i18n.t("ed_btn_add_clip"))).clicked() {
                                    add_requested = true;
                                }
                                if ui.button(i18n.t("ed_anim_stop_preview")).clicked() {
                                    close_preview = true;
                                }
                            });

                            let anim_name = prev.anim.clone();
                            let anim_dur = prev.duration;
                            if add_requested {
                                ed.add_clip(anim_name, anim_dur, fps);
                            }
                            if close_preview {
                                ed.preview_anim = None;
                                ed.bottom_tab = EditorBottomTab::Timeline;
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(i18n.t("ed_anim_preview_hint"))
                                    .small()
                                    .color(theme::TEXT_MUTED()),
                            );
                        }
                    });
            });
        });
    });

    EditorAction::None
}

pub fn draw_editor_timeline(
    ui: &mut egui::Ui,
    ed: &mut EditorState,
    anim_count: usize,
    particles: &[ParticleEmitter],
    i18n: &I18n,
    fps: u32,
) -> EditorAction {
    let mut action = EditorAction::None;
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            draw_bottom_tab_switcher(ui, ed, anim_count, i18n);
            ui.separator();

            if ui.button("|<").clicked() {
                ed.current_frame = 1.0;
                ed.playing = false;
                ed.preview_anim = None;
            }
            let ctx = ui.ctx().clone();
            let (play_icon, play_lbl) = if ed.playing {
                (Icon::Pause, i18n.t("vp_pause"))
            } else {
                (Icon::PlayArrow, i18n.t("vp_play"))
            };
            if ui.add(icons::primary_button(&ctx, play_icon, &play_lbl)).clicked() {
                ed.playing = !ed.playing;
                if ed.playing {
                    ed.preview_anim = None;
                }
            }
            if ui.button("Stop").clicked() {
                ed.playing = false;
                ed.current_frame = 1.0;
            }

            let f_int = ed.current_frame.round() as i32;
            let secs = (ed.current_frame - 1.0).max(0.0) / fps.max(1) as f32;
            ui.monospace(format!(
                "{} {:04} / {:04}  ({:.2}s @ {}fps)",
                i18n.t("ed_frame"),
                f_int,
                ed.total_frames,
                secs,
                fps
            ));

            ui.separator();
            ui.label(i18n.t("ed_total_frames"));
            ui.add(egui::DragValue::new(&mut ed.total_frames).range(30..=5000).speed(2.0));

            // Timeline Settings (resolution / aspect) + project save/load.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(icons::button(&ctx, Icon::FolderOpen, &i18n.t("ed_load_project"))).clicked() {
                    action = EditorAction::LoadProject;
                }
                if ui.add(icons::accent_button(&ctx, Icon::Save, &i18n.t("ed_save_project"))).clicked() {
                    action = EditorAction::SaveProject;
                }
                ui.separator();
                let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
                let settings_lbl = format!("{}  ({}×{} · {:.2}:1)", i18n.t("ed_timeline_settings"), ed.res_w, ed.res_h, aspect);
                if ui.add(icons::toggle_button(&ctx, ed.show_timeline_settings, Icon::Tune, &settings_lbl)).clicked() {
                    ed.show_timeline_settings = !ed.show_timeline_settings;
                }
            });
        });

        // Keyboard shortcuts for clip editing (only when no text field is focused).
        if !ui.ctx().wants_keyboard_input() {
            let split_pressed = ui.input(|i| {
                (!i.modifiers.ctrl && !i.modifiers.alt && i.key_pressed(egui::Key::S))
                    || (i.modifiers.command && i.key_pressed(egui::Key::B))
            });
            if split_pressed {
                ed.split_clip_at_playhead();
            }
            let del_pressed = ui.input(|i| {
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)
            });
            if del_pressed {
                if ed.selected_key.is_some() {
                    ed.delete_selected_key();
                } else if let Some(sel) = ed.selected_clip_idx {
                    ed.delete_clip(sel);
                }
            }
        }

        // --- Quick Channel Strip + Clip Editing Toolbar (zero reload on channel switch) ---
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(i18n.t("ed_channel")).small().strong().color(theme::TEXT_MUTED()));
            for i in 0..ed.channels.len() {
                let active = i == ed.active_channel;
                let color = EditorState::channel_color(i);
                let label = ed.channels[i].name.clone();
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .small()
                        .color(if active { Color32::WHITE } else { color }),
                )
                .fill(if active { color } else { theme::BG_WIDGET() })
                .stroke(Stroke::new(1.0_f32, color));
                if ui.add(btn).clicked() && !active {
                    action = EditorAction::SwitchChannel(i);
                }
            }
            let ctx = ui.ctx().clone();
            if ui.add(icons::icon_button(&ctx, Icon::Add, 13.0, theme::TEXT_PRIMARY())).on_hover_text(i18n.t("ed_channel_add")).clicked() {
                action = EditorAction::AddChannel;
            }
            ui.separator();
            let f_int = ed.current_frame.round() as i32;
            let can_split = ed.splittable_clip_at(f_int).is_some();
            if ui
                .add_enabled(can_split, icons::small_button(&ctx, Icon::ContentCut, &i18n.t("ed_split_clip")))
                .clicked()
            {
                ed.split_clip_at_playhead();
            }

            if let Some(sel_idx) = ed.selected_clip_idx {
                if sel_idx < ed.clips.len() {
                    let short = ed.clips[sel_idx]
                        .anim
                        .rsplit('/')
                        .next()
                        .unwrap_or(&ed.clips[sel_idx].anim)
                        .to_string();
                    ui.separator();
                    ui.label(
                        egui::RichText::new(short)
                            .strong()
                            .small()
                            .color(theme::ACCENT_BLUE()),
                    );

                    // Move clip left/right quickly (1 frame with Shift, 5 frames normally).
                    let step = if ui.input(|i| i.modifiers.shift) { 1 } else { 5 };
                    if ui.small_button("<").on_hover_text(i18n.t("ed_clip_nudge_left")).clicked() {
                        let c = &mut ed.clips[sel_idx];
                        let len = (c.end_frame - c.start_frame).max(1);
                        c.start_frame = (c.start_frame - step).max(1);
                        c.end_frame = c.start_frame + len;
                    }
                    if ui.small_button(">").on_hover_text(i18n.t("ed_clip_nudge_right")).clicked() {
                        let c = &mut ed.clips[sel_idx];
                        let len = (c.end_frame - c.start_frame).max(1);
                        c.start_frame = (c.start_frame + step).min(4999);
                        c.end_frame = c.start_frame + len;
                        ed.total_frames = ed.total_frames.max(c.end_frame + 10);
                    }

                    // Trim Start (In): shifts source_offset_frames so cutting the start removes those frames.
                    let old_start = ed.clips[sel_idx].start_frame;
                    let max_in = (ed.clips[sel_idx].end_frame - 1).max(1);
                    let mut in_f = old_start;
                    if ui
                        .add(egui::DragValue::new(&mut in_f).prefix("In ").range(1..=max_in))
                        .changed()
                    {
                        let delta = in_f - old_start;
                        let c = &mut ed.clips[sel_idx];
                        c.start_frame = in_f;
                        c.source_offset_frames = (c.source_offset_frames + delta as f32).max(0.0);
                    }

                    let min_out = ed.clips[sel_idx].start_frame + 1;
                    let mut out_f = ed.clips[sel_idx].end_frame;
                    if ui
                        .add(egui::DragValue::new(&mut out_f).prefix("Out ").range(min_out..=5000))
                        .changed()
                    {
                        ed.clips[sel_idx].end_frame = out_f;
                        ed.total_frames = ed.total_frames.max(out_f + 10);
                    }

                    ui.add(
                        egui::DragValue::new(&mut ed.clips[sel_idx].source_offset_frames)
                            .prefix("Off ")
                            .range(0.0..=5000.0)
                            .speed(0.5)
                            .max_decimals(0),
                    );

                    if ui.button(i18n.t("ed_duplicate_clip")).clicked() {
                        ed.duplicate_clip(sel_idx);
                    }
                    if ui.button(i18n.t("ed_remove_clip")).clicked() {
                        ed.delete_clip(sel_idx);
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(i18n.t("ed_timeline_clip_hint"))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            });
        });

        // --- Timeline Settings popover: output resolution & aspect ---
        if ed.show_timeline_settings {
            ui.add_space(4.0);
            egui::Frame::none()
                .fill(theme::BG_WIDGET())
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                .rounding(Rounding::same(6.0))
                .inner_margin(egui::Margin::same(8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new(i18n.t("ed_ts_heading")).color(theme::ACCENT_AMBER()));
                        ui.label(egui::RichText::new(i18n.t("ed_ts_hint")).small().color(theme::TEXT_MUTED()));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(i18n.t("ed_ts_preset"));
                        // (label, w, h). Presets keep the long edge at common sizes.
                        for (lbl, w, h) in [
                            ("16:9", 1920u32, 1080u32),
                            ("9:16", 1080, 1920),
                            ("1:1", 1080, 1080),
                            ("4:3", 1440, 1080),
                            ("21:9", 2560, 1080),
                        ] {
                            let active = ed.res_w == w && ed.res_h == h;
                            let btn = if active {
                                theme::primary_button(lbl)
                            } else {
                                egui::Button::new(lbl)
                            };
                            if ui.add(btn).clicked() {
                                ed.res_w = w;
                                ed.res_h = h;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(i18n.t("ed_ts_width"));
                        ui.add(egui::DragValue::new(&mut ed.res_w).range(16..=7680).speed(2.0));
                        ui.label(i18n.t("ed_ts_height"));
                        ui.add(egui::DragValue::new(&mut ed.res_h).range(16..=4320).speed(2.0));
                        let aspect = ed.res_w as f32 / ed.res_h.max(1) as f32;
                        ui.label(egui::RichText::new(format!("{:.3}:1", aspect)).color(theme::TEXT_MUTED()));
                    });
                });
        }

        ui.add_space(4.0);

        // Per-channel animation-clip rows (one row per model so each character's
        // own clips and bone edits are visible at once) + shared Camera and
        // Particle tracks below. Only the ACTIVE channel's row is editable
        // (drag/trim/split); inactive rows are read-only and clicking one
        // switches to that channel.
        let n_ch = ed.channels.len().max(1);
        let ruler_h = 20.0_f32;
        // Rows shrink a little as more models are added so the timeline stays
        // within a sensible height instead of growing without bound.
        let track_h = if n_ch <= 3 {
            29.0_f32
        } else {
            (29.0_f32 - (n_ch - 3) as f32 * 2.0).max(18.0)
        };
        let gap = 5.0_f32;
        // Height grows with the channel count (channel rows + camera + particles).
        let desired_h = ruler_h + 4.0 + (n_ch as f32 + 2.0) * (track_h + gap) + 2.0;
        let avail_w = ui.available_width().max(320.0);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(avail_w, desired_h), Sense::click_and_drag());

        let label_w = 134.0_f32;
        let track_rect = Rect::from_min_max(
            Pos2::new(rect.left() + label_w, rect.top()),
            rect.right_bottom(),
        );
        let row_top = rect.top() + ruler_h + 4.0;
        // Y of channel `ci`'s clip row.
        let channel_row_y = |ci: usize| -> f32 { row_top + ci as f32 * (track_h + gap) };
        // The active channel's editable clip row (hit-testing/drag anchor).
        let track1_y = channel_row_y(ed.active_channel.min(n_ch - 1));
        // Shared tracks sit below all channel rows.
        let camera_y = row_top + n_ch as f32 * (track_h + gap);
        let particle_y = camera_y + track_h + gap;

        let total_f = ed.total_frames.max(30) as f32;
        let px_per_frame = (track_rect.width() / (total_f - 1.0)).max(0.05);
        let frame_to_x = |frame: f32| -> f32 {
            let t = ((frame - 1.0) / (total_f - 1.0)).clamp(0.0, 1.0);
            track_rect.left() + t * track_rect.width()
        };
        let x_to_frame = |x: f32| -> f32 {
            let t = ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
            1.0 + t * (total_f - 1.0)
        };

        // Precompute clip rectangles on Track 1 for hit-testing, dragging, and context menu.
        let handle_w = 7.0_f32;
        let build_clip_rects = |clips: &[TimelineClip]| -> Vec<(usize, Rect)> {
            clips
                .iter()
                .enumerate()
                .map(|(idx, clip)| {
                    let x0 = frame_to_x(clip.start_frame as f32);
                    let x1 = frame_to_x(clip.end_frame as f32).max(x0 + 8.0);
                    let r = Rect::from_min_max(
                        Pos2::new(x0, track1_y + 2.0),
                        Pos2::new(x1, track1_y + track_h - 2.0),
                    );
                    (idx, r)
                })
                .collect()
        };
        let clip_rects = build_clip_rects(&ed.clips);

        // Snap a candidate frame to frame 1, playhead, or neighboring clip boundaries (unless Alt is held).
        let alt_held = ui.input(|i| i.modifiers.alt);
        let snap_thresh_f = (6.0 / px_per_frame).round().max(1.0) as i32;
        let snap_frame = |cand: i32, skip_idx: usize, clips: &[TimelineClip], playhead: i32| -> i32 {
            if alt_held {
                return cand;
            }
            let mut best = cand;
            let mut best_dist = snap_thresh_f + 1;
            let mut try_target = |t: i32| {
                let d = (cand - t).abs();
                if d < best_dist {
                    best_dist = d;
                    best = t;
                }
            };
            try_target(1);
            try_target(playhead);
            for (i, c) in clips.iter().enumerate() {
                if i == skip_idx {
                    continue;
                }
                try_target(c.start_frame);
                try_target(c.end_frame);
            }
            best
        };

        // Hit-test keyframe diamonds/dots on active channel row, camera row, and light sub-row.
        let active_bone_frames = ed.channel_bone_frames(ed.active_channel.min(n_ch - 1));
        let hit_test_key = |ed_ref: &EditorState, pos: Pos2| -> Option<SelectedEditorKey> {
            if pos.x < track_rect.left() - 6.0 {
                return None;
            }
            if (pos.y - (track1_y + 5.0)).abs() <= 7.0 {
                if let Some(&f) = active_bone_frames
                    .iter()
                    .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
                {
                    return Some(SelectedEditorKey::Bone(f));
                }
            }
            if (pos.y - (camera_y + track_h * 0.5 + 8.0)).abs() <= 6.0 {
                if let Some(&f) = ed_ref
                    .light_keyframes
                    .keys()
                    .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
                {
                    return Some(SelectedEditorKey::Light(f));
                }
            }
            if pos.y >= camera_y - 2.0 && pos.y <= camera_y + track_h + 2.0 {
                if let Some(&f) = ed_ref
                    .camera_keyframes
                    .keys()
                    .find(|&&f| (frame_to_x(f as f32) - pos.x).abs() <= 7.5)
                {
                    return Some(SelectedEditorKey::Camera(f));
                }
            }
            None
        };

        // Begin drag: detect keyframe, clip left-trim, right-trim, move-body, or playhead scrub.
        if response.drag_started_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
            let press = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            if let Some(pos) = press {
                let mut hit = TimelineDrag::None;
                if let Some(k) = hit_test_key(ed, pos) {
                    ed.selected_key = Some(k);
                    ed.selected_clip_idx = None;
                    hit = TimelineDrag::MoveKey(k);
                } else {
                    for &(idx, c_rect) in clip_rects.iter().rev() {
                        if c_rect.contains(pos) {
                            ed.selected_clip_idx = Some(idx);
                            ed.selected_key = None;
                            let c = &ed.clips[idx];
                            if c_rect.width() >= 18.0 && pos.x <= c_rect.left() + handle_w {
                                hit = TimelineDrag::TrimLeft {
                                    idx,
                                    orig_start: c.start_frame,
                                    orig_offset: c.source_offset_frames,
                                    press_x: pos.x,
                                };
                            } else if c_rect.width() >= 18.0 && pos.x >= c_rect.right() - handle_w {
                                hit = TimelineDrag::TrimRight {
                                    idx,
                                    orig_end: c.end_frame,
                                    press_x: pos.x,
                                };
                            } else {
                                hit = TimelineDrag::MoveClip {
                                    idx,
                                    orig_start: c.start_frame,
                                    orig_end: c.end_frame,
                                    press_x: pos.x,
                                };
                            }
                            break;
                        }
                    }
                }
                if hit == TimelineDrag::None && pos.x >= track_rect.left() {
                    ed.selected_key = None;
                    hit = TimelineDrag::Scrub;
                    ed.current_frame = x_to_frame(pos.x).round();
                    ed.playing = false;
                }
                ed.timeline_drag = hit;
            }
        }

        // Update active drag.
        if response.dragged_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
            if let Some(pos) = response.interact_pointer_pos() {
                let playhead = ed.current_frame.round() as i32;
                match ed.timeline_drag {
                    TimelineDrag::Scrub | TimelineDrag::None => {
                        if pos.x >= track_rect.left() {
                            ed.current_frame = x_to_frame(pos.x).round();
                            ed.playing = false;
                        }
                    }
                    TimelineDrag::MoveKey(k) => {
                        let max_f = ed.total_frames.max(30);
                        let new_f = x_to_frame(pos.x).round().clamp(1.0, max_f as f32) as i32;
                        let updated = ed.move_timeline_key(k, new_f);
                        ed.selected_key = Some(updated);
                        ed.timeline_drag = TimelineDrag::MoveKey(updated);
                        ed.current_frame = new_f as f32;
                        ed.playing = false;
                    }
                    TimelineDrag::MoveClip {
                        idx,
                        orig_start,
                        orig_end,
                        press_x,
                    } => {
                        if idx < ed.clips.len() {
                            let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                            let len = (orig_end - orig_start).max(1);
                            let raw_start = (orig_start + delta).max(1);
                            let s_left = snap_frame(raw_start, idx, &ed.clips, playhead);
                            let s_right = snap_frame(raw_start + len, idx, &ed.clips, playhead) - len;
                            let snapped_start = if (s_left - raw_start).abs() <= (s_right - raw_start).abs() {
                                s_left
                            } else {
                                s_right
                            }
                            .max(1);
                            ed.clips[idx].start_frame = snapped_start;
                            ed.clips[idx].end_frame = snapped_start + len;
                            ed.total_frames = ed.total_frames.max(ed.clips[idx].end_frame + 10);
                        }
                    }
                    TimelineDrag::TrimLeft {
                        idx,
                        orig_start,
                        orig_offset,
                        press_x,
                    } => {
                        if idx < ed.clips.len() {
                            let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                            let max_start = (ed.clips[idx].end_frame - 1).max(1);
                            let raw_start = (orig_start + delta).clamp(1, max_start);
                            let snapped = snap_frame(raw_start, idx, &ed.clips, playhead)
                                .clamp(1, max_start);
                            let applied_delta = snapped - orig_start;
                            ed.clips[idx].start_frame = snapped;
                            ed.clips[idx].source_offset_frames =
                                (orig_offset + applied_delta as f32).max(0.0);
                        }
                    }
                    TimelineDrag::TrimRight {
                        idx,
                        orig_end,
                        press_x,
                    } => {
                        if idx < ed.clips.len() {
                            let delta = ((pos.x - press_x) / px_per_frame).round() as i32;
                            let min_end = ed.clips[idx].start_frame + 1;
                            let raw_end = (orig_end + delta).clamp(min_end, 5000);
                            let snapped = snap_frame(raw_end, idx, &ed.clips, playhead)
                                .clamp(min_end, 5000);
                            ed.clips[idx].end_frame = snapped;
                            ed.total_frames = ed.total_frames.max(snapped + 10);
                        }
                    }
                }
            }
        }

        if response.drag_stopped()
            || !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary))
        {
            ed.timeline_drag = TimelineDrag::None;
        }

        // Single click: select clip if hit AND place playhead so user can press S / Split right there.
        if response.clicked_by(egui::PointerButton::Primary) && track_rect.width() > 10.0 {
            if let Some(pos) = response.interact_pointer_pos() {
                // Clicking an INACTIVE channel's row switches to that channel so
                // its clips become editable (multi-model workflow).
                let mut switched = false;
                if n_ch > 1 && pos.x >= rect.left() {
                    for ci in 0..n_ch {
                        if ci == ed.active_channel {
                            continue;
                        }
                        let ry = channel_row_y(ci);
                        if pos.y >= ry && pos.y <= ry + track_h {
                            action = EditorAction::SwitchChannel(ci);
                            switched = true;
                            break;
                        }
                    }
                }
                if !switched {
                    if let Some(k) = hit_test_key(ed, pos) {
                        let kf = match k {
                            SelectedEditorKey::Bone(f)
                            | SelectedEditorKey::Camera(f)
                            | SelectedEditorKey::Light(f) => f,
                        };
                        ed.selected_key = Some(k);
                        ed.selected_clip_idx = None;
                        ed.current_frame = kf as f32;
                        ed.playing = false;
                    } else {
                        ed.selected_key = None;
                        for &(idx, c_rect) in clip_rects.iter().rev() {
                            if c_rect.contains(pos) {
                                ed.selected_clip_idx = Some(idx);
                                break;
                            }
                        }
                        if pos.x >= track_rect.left() {
                            ed.current_frame = x_to_frame(pos.x).round();
                            ed.playing = false;
                        }
                    }
                }
            }
        }

        // Right-click on a clip selects it & positions playhead for quick context actions.
        if response.secondary_clicked() && track_rect.width() > 10.0 {
            if let Some(pos) = response.interact_pointer_pos() {
                for &(idx, c_rect) in clip_rects.iter().rev() {
                    if c_rect.contains(pos) {
                        ed.selected_clip_idx = Some(idx);
                        ed.current_frame = x_to_frame(pos.x).round();
                        ed.playing = false;
                        break;
                    }
                }
            }
        }
        response.context_menu(|ui| {
            let f_int = ed.current_frame.round() as i32;
            let can_split = ed.splittable_clip_at(f_int).is_some();
            if ui
                .add_enabled(can_split, egui::Button::new(i18n.t("ed_split_clip")))
                .clicked()
            {
                ed.split_clip_at_playhead();
                ui.close_menu();
            }
            if let Some(sel_idx) = ed.selected_clip_idx {
                if sel_idx < ed.clips.len() {
                    if ui
                        .button(i18n.t("ed_duplicate_clip"))
                        .clicked()
                    {
                        ed.duplicate_clip(sel_idx);
                        ui.close_menu();
                    }
                    if ui
                        .button(i18n.t("ed_remove_clip"))
                        .clicked()
                    {
                        ed.delete_clip(sel_idx);
                        ui.close_menu();
                    }
                }
            }
        });

        // Recompute clip rects after any drag update so visual feedback is zero-latency.
        let clip_rects = build_clip_rects(&ed.clips);

        // Hover cursor feedback for keyframes (Grab), clip body (Grab), and left/right trim edges (ResizeHorizontal).
        let mut hovered_clip: Option<usize> = None;
        match ed.timeline_drag {
            TimelineDrag::TrimLeft { .. } | TimelineDrag::TrimRight { .. } => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            TimelineDrag::MoveClip { .. } | TimelineDrag::MoveKey(_) => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            _ => {
                if let Some(hp) = response.hover_pos() {
                    if hit_test_key(ed, hp).is_some() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    } else {
                        for &(idx, c_rect) in clip_rects.iter().rev() {
                            if c_rect.contains(hp) {
                                hovered_clip = Some(idx);
                                if c_rect.width() >= 18.0
                                    && (hp.x <= c_rect.left() + handle_w
                                        || hp.x >= c_rect.right() - handle_w)
                                {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                                } else {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, Rounding::same(6.0), theme::BG_DARK());
        painter.rect_filled(
            Rect::from_min_max(rect.left_top(), Pos2::new(track_rect.left(), rect.bottom())),
            Rounding::same(4.0),
            theme::BG_PANEL(),
        );

        let step = if ed.total_frames > 600 { 60 } else { 30 };
        let mut tick = 0;
        while tick <= ed.total_frames {
            let f = tick.max(1) as f32;
            let x = frame_to_x(f);
            painter.line_segment(
                [Pos2::new(x, rect.top() + 3.0), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0_f32, Color32::from_rgb(38, 43, 56)),
            );
            painter.text(
                Pos2::new(x + 3.0, rect.top() + 3.0),
                egui::Align2::LEFT_TOP,
                format!("{}", tick),
                egui::FontId::monospace(10.0),
                theme::TEXT_MUTED(),
            );
            tick += step;
        }

        // ── Per-channel clip rows: label + row background for every model ──
        for ci in 0..n_ch {
            let y = channel_row_y(ci);
            let color = EditorState::channel_color(ci);
            let is_active = ci == ed.active_channel;
            // Row background (active row slightly brighter + accent-tinted).
            let row_bg = if is_active {
                Color32::from_rgb(30, 35, 46)
            } else {
                Color32::from_rgb(22, 25, 33)
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + track_h)),
                Rounding::same(4.0),
                row_bg,
            );
            if is_active {
                painter.rect_stroke(
                    Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + track_h)),
                    Rounding::same(4.0),
                    Stroke::new(1.0_f32, color.linear_multiply(0.7)),
                );
            }
            // Left label area: colour chip + model name.
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(rect.left() + 6.0, y + track_h * 0.5 - 5.0),
                    Pos2::new(rect.left() + 14.0, y + track_h * 0.5 + 5.0),
                ),
                Rounding::same(2.0),
                color,
            );
            let name = ed.channel_name(ci);
            let name_col = if is_active { theme::TEXT_PRIMARY() } else { theme::TEXT_MUTED() };
            painter.text(
                Pos2::new(rect.left() + 20.0, y + track_h * 0.5),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(11.0),
                name_col,
            );

            // Clips for this channel. The active channel draws its editable clip
            // rects (with selection/hover); inactive channels draw read-only.
            if is_active {
                for &(idx, c_rect) in &clip_rects {
                    let clip = &ed.clips[idx];
                    let is_sel = ed.selected_clip_idx == Some(idx);
                    let is_hov = hovered_clip == Some(idx);
                    let fill = if is_sel {
                        theme::ACCENT_BLUE()
                    } else if is_hov {
                        color.linear_multiply(0.95)
                    } else {
                        color.linear_multiply(0.8)
                    };
                    painter.rect_filled(c_rect, Rounding::same(4.0), fill);
                    let border_col = if is_sel {
                        Color32::WHITE.linear_multiply(0.85)
                    } else {
                        Color32::WHITE.linear_multiply(0.35)
                    };
                    painter.rect_stroke(c_rect, Rounding::same(4.0), Stroke::new(1.0_f32, border_col));

                    // Trim handle grips on selected or hovered clips.
                    if (is_sel || is_hov) && c_rect.width() >= 18.0 {
                        let grip_col = Color32::WHITE.linear_multiply(0.75);
                        let gy0 = c_rect.top() + 4.0;
                        let gy1 = c_rect.bottom() - 4.0;
                        painter.line_segment(
                            [Pos2::new(c_rect.left() + 3.5, gy0), Pos2::new(c_rect.left() + 3.5, gy1)],
                            Stroke::new(2.0_f32, grip_col),
                        );
                        painter.line_segment(
                            [Pos2::new(c_rect.right() - 3.5, gy0), Pos2::new(c_rect.right() - 3.5, gy1)],
                            Stroke::new(2.0_f32, grip_col),
                        );
                    }

                    let short = clip.anim.rsplit('/').next().unwrap_or(&clip.anim);
                    let label = if clip.source_offset_frames >= 0.5 {
                        format!("{} (+{:.0}f)", short, clip.source_offset_frames)
                    } else {
                        short.to_string()
                    };
                    let clip_painter = ui.painter_at(c_rect.shrink2(Vec2::new(4.0, 0.0)));
                    clip_painter.text(
                        Pos2::new(c_rect.left() + 7.0, c_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                }
            } else {
                // Read-only clips for inactive channels.
                for clip in ed.channel_clips(ci) {
                    let x0 = frame_to_x(clip.start_frame as f32);
                    let x1 = frame_to_x(clip.end_frame as f32).max(x0 + 8.0);
                    let c_rect = Rect::from_min_max(
                        Pos2::new(x0, y + 2.0),
                        Pos2::new(x1, y + track_h - 2.0),
                    );
                    painter.rect_filled(c_rect, Rounding::same(4.0), color.linear_multiply(0.42));
                    painter.rect_stroke(
                        c_rect,
                        Rounding::same(4.0),
                        Stroke::new(1.0_f32, color.linear_multiply(0.6)),
                    );
                    let short = clip.anim.rsplit('/').next().unwrap_or(&clip.anim);
                    let clip_painter = ui.painter_at(c_rect.shrink2(Vec2::new(4.0, 0.0)));
                    clip_painter.text(
                        Pos2::new(c_rect.left() + 7.0, c_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        short,
                        egui::FontId::proportional(10.5),
                        Color32::WHITE.linear_multiply(0.85),
                    );
                }
            }

            // Bone keyframes for THIS channel, overlaid along the row's top edge.
            let key_y = y + 5.0;
            for f in ed.channel_bone_frames(ci) {
                let x = frame_to_x(f as f32);
                if is_active {
                    let is_sel_k = ed.selected_key == Some(SelectedEditorKey::Bone(f));
                    draw_diamond(&painter, x, key_y, if is_sel_k { Color32::WHITE } else { color });
                    if is_sel_k {
                        painter.circle_stroke(Pos2::new(x, key_y), 7.5, Stroke::new(1.5_f32, theme::ACCENT_AMBER()));
                    }
                } else {
                    painter.circle_filled(Pos2::new(x, key_y), 2.5, color.linear_multiply(0.75));
                }
            }
        }

        // ── Shared Camera + Particle tracks below the channel rows ──
        for (y, title) in [
            (camera_y, i18n.t("ed_track_camera")),
            (particle_y, i18n.t("ed_track_particles")),
        ] {
            painter.text(
                Pos2::new(rect.left() + 8.0, y + track_h * 0.5),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(11.5),
                theme::TEXT_PRIMARY(),
            );
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(track_rect.left(), y), Pos2::new(track_rect.right(), y + track_h)),
                Rounding::same(4.0),
                Color32::from_rgb(24, 28, 37),
            );
        }

        // Camera Keyframe Diamonds (shared, green)
        for &f in ed.camera_keyframes.keys() {
            let cx = frame_to_x(f as f32);
            let cy = camera_y + track_h * 0.5;
            let is_sel_k = ed.selected_key == Some(SelectedEditorKey::Camera(f));
            draw_diamond(&painter, cx, cy, if is_sel_k { Color32::WHITE } else { theme::ACCENT_GREEN() });
            if is_sel_k {
                painter.circle_stroke(Pos2::new(cx, cy), 7.5, Stroke::new(1.5_f32, theme::ACCENT_GREEN()));
            }
        }
        // Light keyframes share the camera track, drawn as amber dots slightly offset.
        for &f in ed.light_keyframes.keys() {
            let cx = frame_to_x(f as f32);
            let cy = camera_y + track_h * 0.5 + 8.0;
            let is_sel_k = ed.selected_key == Some(SelectedEditorKey::Light(f));
            painter.circle_filled(
                Pos2::new(cx, cy),
                if is_sel_k { 4.2 } else { 3.0 },
                if is_sel_k { Color32::WHITE } else { theme::ACCENT_AMBER() },
            );
            if is_sel_k {
                painter.circle_stroke(Pos2::new(cx, cy), 6.5, Stroke::new(1.5_f32, theme::ACCENT_AMBER()));
            }
        }

        // Particle Emitters (shared)
        for pt in particles {
            if !pt.enabled {
                continue;
            }
            let x0 = frame_to_x(pt.start_frame as f32);
            let x1 = frame_to_x(pt.end_frame as f32).max(x0 + 8.0);
            let p_rect = Rect::from_min_max(Pos2::new(x0, particle_y + 4.0), Pos2::new(x1, particle_y + track_h - 4.0));
            let col = if pt.vpk_path.is_some() {
                Color32::from_rgb(138, 72, 194)
            } else {
                Color32::from_rgb(56, 148, 128)
            };
            painter.rect_filled(p_rect, Rounding::same(4.0), col);
            painter.rect_stroke(p_rect, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::WHITE.linear_multiply(0.3)));
            painter.text(
                Pos2::new(p_rect.left() + 6.0, p_rect.center().y),
                egui::Align2::LEFT_CENTER,
                &pt.name,
                egui::FontId::proportional(10.5),
                Color32::WHITE,
            );
        }

        let px = frame_to_x(ed.current_frame);
        painter.line_segment(
            [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
            Stroke::new(2.0_f32, Color32::from_rgb(245, 95, 75)),
        );
        painter.circle_filled(Pos2::new(px, rect.top() + 5.0), 4.5, Color32::from_rgb(245, 95, 75));
    });

    action
}

pub(super) fn draw_diamond(painter: &egui::Painter, x: f32, cy: f32, color: Color32) {
    let r = 5.5_f32;
    let pts = vec![
        Pos2::new(x, cy - r),
        Pos2::new(x + r, cy),
        Pos2::new(x, cy + r),
        Pos2::new(x - r, cy),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        color,
        Stroke::new(1.0_f32, Color32::WHITE),
    ));
}
