//! Sound browser over the game's sounds (`audio::catalog`): Viewer → Sounds
//! (listen to dialogue, abilities, music…, extract as mp3 / wav) and Editor →
//! Audio (the same list, drag a sound onto the timeline, plus the timeline's
//! clips with volume / mute). Extraction runs on worker threads; what to do
//! once a file is ready (play, add to the timeline…) waits in `pending`.

use crate::audio::{self, catalog::{self, SoundEntry, SoundGroup}};
use crate::editor::audio_track::SoundDrop;
use crate::ui_kit::{self, Section, Tone};
use crate::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use theme::{size, space};

pub(crate) struct SoundIndex {
    entries: Vec<SoundEntry>,
    /// Folders (heroes, …) of each group with their sound count.
    owners: BTreeMap<SoundGroup, Vec<(String, usize)>>,
    counts: BTreeMap<SoundGroup, usize>,
}

#[derive(Default)]
enum IndexState {
    #[default]
    Idle,
    Loading,
    Ready(Arc<SoundIndex>),
    Failed(String),
}

/// What to do with a sound once its file is extracted.
#[derive(Clone, Debug)]
enum Intent {
    Play,
    /// Add to the Editor timeline at `(frame, lane)`; `None` = playhead.
    Add(Option<(i32, Option<u32>)>),
    Reveal,
}

#[derive(Default)]
pub(crate) struct SoundBrowser {
    pub(crate) search: String,
    pub(crate) group: Option<SoundGroup>,
    pub(crate) owner: Option<String>,
    index: Arc<Mutex<IndexState>>,
    heroes: HashMap<String, String>,
    filter_key: Option<(String, Option<SoundGroup>, Option<String>)>,
    filtered: Vec<usize>,
    results: Arc<Mutex<HashMap<String, Result<PathBuf, String>>>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
    pending: Vec<(String, Intent)>,
    selected: Option<String>,
    /// VPK path of the sound the preview voice is playing.
    playing_vpk: Option<String>,
    pub(crate) message: Option<String>,
    custom_files: Option<Vec<PathBuf>>,
}

#[derive(Clone, Copy, PartialEq)]
enum BrowserMode {
    Viewer,
    Editor,
}

fn fmt_time(s: f32) -> String {
    let s = s.max(0.0);
    format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0)
}

impl SoundIndex {
    fn build(list: Vec<String>, heroes: &HashMap<String, String>) -> Self {
        let mut entries: Vec<SoundEntry> = list.iter().filter_map(|p| catalog::classify(p, heroes)).collect();
        entries.sort_by(|a, b| (a.group, &a.owner, &a.name).cmp(&(b.group, &b.owner, &b.name)));
        let mut owners: BTreeMap<SoundGroup, BTreeMap<String, usize>> = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for e in &entries {
            *counts.entry(e.group).or_insert(0) += 1;
            if !e.owner.is_empty() {
                *owners.entry(e.group).or_default().entry(e.owner.clone()).or_insert(0) += 1;
            }
        }
        let owners = owners.into_iter().map(|(g, m)| (g, m.into_iter().collect())).collect();
        Self { entries, owners, counts }
    }
}

impl StudioApp {
    fn sound_index(&mut self) -> Option<Arc<SoundIndex>> {
        let mut st = self.sounds.index.lock().unwrap();
        match &*st {
            IndexState::Ready(i) => return Some(Arc::clone(i)),
            IndexState::Loading | IndexState::Failed(_) => return None,
            IndexState::Idle => {}
        }
        let cli = match check_tool_status(&self.cfg.source2viewer_cli, &self.root()) {
            ToolStatus::Ready(p) => p,
            other => {
                *st = IndexState::Failed(format!("Source2Viewer-CLI not found: {}", other.display_path()));
                return None;
            }
        };
        *st = IndexState::Loading;
        drop(st);
        let root = self.root();
        if self.sounds.heroes.is_empty() {
            self.sounds.heroes = catalog::hero_names(&root);
        }
        let heroes = self.sounds.heroes.clone();
        let slot = Arc::clone(&self.sounds.index);
        thread::spawn(move || {
            let res = catalog::load_index(&root, &cli).map(|l| Arc::new(SoundIndex::build(l, &heroes)));
            *slot.lock().unwrap() = match res {
                Ok(i) => IndexState::Ready(i),
                Err(e) => IndexState::Failed(e),
            };
        });
        None
    }

    /// Splash preload of the sound index (like `preload_game_index`).
    pub(crate) fn preload_sound_index(&mut self) -> bool {
        if self.sound_index().is_some() {
            return true;
        }
        let mut st = self.sounds.index.lock().unwrap();
        if matches!(*st, IndexState::Failed(_)) {
            *st = IndexState::Idle;
            return true;
        }
        !matches!(*st, IndexState::Loading)
    }

    /// Extract `vpk` (if needed) and then run `intent` on the file.
    fn request_sound(&mut self, vpk: &str, intent: Intent) {
        let root = self.root();
        if let Some(p) = catalog::extracted_path(&root, vpk) {
            self.run_sound_intent(vpk, &p, intent);
            return;
        }
        self.sounds.pending.push((vpk.to_string(), intent));
        if !self.sounds.in_flight.lock().unwrap().insert(vpk.to_string()) {
            return;
        }
        let cli = match check_tool_status(&self.cfg.source2viewer_cli, &root) {
            ToolStatus::Ready(p) => p,
            other => {
                self.sounds.in_flight.lock().unwrap().remove(vpk);
                self.sounds.results.lock().unwrap().insert(vpk.to_string(), Err(format!("Source2Viewer-CLI not found: {}", other.display_path())));
                return;
            }
        };
        let (results, in_flight, vpk) = (Arc::clone(&self.sounds.results), Arc::clone(&self.sounds.in_flight), vpk.to_string());
        thread::spawn(move || {
            let r = catalog::extract(&root, &cli, &vpk);
            results.lock().unwrap().insert(vpk.clone(), r);
            in_flight.lock().unwrap().remove(&vpk);
        });
    }

    fn run_sound_intent(&mut self, vpk: &str, file: &Path, intent: Intent) {
        match intent {
            Intent::Play => match self.audio.play_preview(file) {
                Ok(()) => self.sounds.playing_vpk = Some(vpk.to_string()),
                Err(e) => self.sounds.message = Some(e),
            },
            Intent::Add(at) => self.add_audio_file_to_timeline(file, at),
            Intent::Reveal => {
                if let Some(dir) = file.parent() {
                    spawn_open_with_os(dir);
                }
            }
        }
    }

    /// Put `file` on the Editor timeline at `at` (`None` = playhead).
    pub(crate) fn add_audio_file_to_timeline(&mut self, file: &Path, at: Option<(i32, Option<u32>)>) {
        match audio::info_blocking(file) {
            Ok(info) => {
                let (frame, lane) = at.unwrap_or((self.editor.current_frame.round() as i32, None));
                let root = self.root();
                self.editor.add_audio_clip(&root, file, info.duration_s, frame, lane, self.render_fps as f32);
                let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("audio").to_string();
                self.sounds.message = Some(self.i18n.tf("snd_added", "name", name));
            }
            Err(e) => self.sounds.message = Some(e),
        }
    }

    /// A sound dropped on the Editor timeline.
    pub(crate) fn drop_sound_on_timeline(&mut self, drop: SoundDrop, frame: i32, lane: Option<u32>) {
        match drop {
            SoundDrop::File(p) => self.add_audio_file_to_timeline(&p, Some((frame, lane))),
            SoundDrop::Vpk(v) => self.request_sound(&v, Intent::Add(Some((frame, lane)))),
        }
    }

    /// Run finished extractions' intents; keep the timeline voice in sync.
    /// Called every frame.
    pub(crate) fn update_audio(&mut self) {
        if !self.sounds.pending.is_empty() {
            let pending = std::mem::take(&mut self.sounds.pending);
            for (vpk, intent) in pending {
                let res = self.sounds.results.lock().unwrap().get(&vpk).cloned();
                match res {
                    Some(Ok(p)) => self.run_sound_intent(&vpk, &p, intent),
                    Some(Err(e)) => {
                        self.sounds.results.lock().unwrap().remove(&vpk);
                        self.sounds.message = Some(e);
                    }
                    None => self.sounds.pending.push((vpk, intent)),
                }
            }
        }
        if self.audio.preview_state().is_none() {
            self.sounds.playing_vpk = None;
        }
        let on_timeline = matches!(self.page, WorkspacePage::Editor | WorkspacePage::Color)
            && !self.show_settings
            && self.export_job.is_none()
            && self.editor.playing
            && self.editor.preview_anim.is_none();
        let root = self.root();
        self.audio
            .sync_timeline(&self.editor.audio_clips, &root, on_timeline, self.editor.current_frame, self.render_fps as f32);
    }

    /// Viewer → Sounds.
    pub(crate) fn draw_sounds_tab(&mut self, ui: &mut egui::Ui) {
        let index = self.sound_index();
        ui_kit::side_panel("snd_groups", egui::panel::Side::Left)
            .default_width(size::SIDE_PANEL_NARROW)
            .show_inside(ui, |ui| {
                ui_kit::section_header(ui, Some(Icon::Category), &self.i18n.t("snd_groups"));
                if let Some(i) = &index {
                    self.draw_group_tree(ui, i);
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(egui::Margin { left: space::MD, ..Default::default() }))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(icons::image(ui.ctx(), Icon::GraphicEq, size::ICON_LG, theme::ACCENT_BLUE()));
                    ui.label(theme::title(self.i18n.t("snd_title")));
                });
                ui_kit::hint(ui, self.i18n.t("snd_intro"));
                ui.add_space(space::SM);
                self.draw_now_playing(ui);
                ui.add_space(space::SM);
                let h = ui.available_height() - size::CONTROL * 2.0;
                self.draw_sound_list(ui, index.as_deref(), BrowserMode::Viewer, h);
            });
    }

    fn draw_group_tree(&mut self, ui: &mut egui::Ui, index: &SoundIndex) {
        egui::ScrollArea::vertical().id_salt("snd_group_tree").auto_shrink([false, false]).show(ui, |ui| {
            let all = index.entries.len();
            let all_lbl = self.i18n.t("snd_all");
            if group_row(ui, "snd_grp_all", self.sounds.group.is_none(), Some(Icon::GraphicEq), &all_lbl, all, false).clicked() {
                self.sounds.group = None;
                self.sounds.owner = None;
            }
            for g in SoundGroup::ALL {
                let Some(&n) = index.counts.get(&g) else { continue };
                let sel = self.sounds.group == Some(g);
                let label = self.i18n.t(g.i18n_key());
                if group_row(ui, ("snd_grp", g.i18n_key()), sel && self.sounds.owner.is_none(), Some(group_icon(g)), &label, n, false)
                    .clicked()
                {
                    self.sounds.group = Some(g);
                    self.sounds.owner = None;
                }
                if sel {
                    if let Some(owners) = index.owners.get(&g) {
                        let mut list: Vec<(String, &String, usize)> = owners
                            .iter()
                            .map(|(o, n)| (catalog::owner_label(o, &self.sounds.heroes), o, *n))
                            .collect();
                        list.sort();
                        for (label, o, n) in list {
                            let on = self.sounds.owner.as_deref() == Some(o.as_str());
                            if group_row(ui, ("snd_owner", o.as_str()), on, None, &label, n, true).clicked() {
                                self.sounds.owner = Some(o.clone());
                            }
                        }
                    }
                }
            }
        });
    }

    fn draw_now_playing(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(err) = self.audio.error.clone() {
            ui_kit::callout(ui, Tone::Danger, Icon::Error, err);
            ui.add_space(space::XS);
        }
        ui_kit::toolbar(ui, |ui| {
            let vol_w = size::THUMB * 0.6;
            match self.audio.preview_state() {
                Some((path, pos, dur)) => {
                    if ui_kit::icon_button_sm(ui, Icon::Stop, &self.i18n.t("snd_stop")).clicked() {
                        self.audio.stop_preview();
                    }
                    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                    ui.label(theme::strong(name));
                    let mut p = pos.min(dur.max(0.01));
                    let time = format!("{} / {}", fmt_time(pos), fmt_time(dur));
                    let time_w = ui.fonts(|f| f.layout_no_wrap(time.clone(), theme::font_mono_compact(), theme::TEXT_MUTED()).size().x);
                    let w = (ui.available_width() - time_w - vol_w - size::CONTROL_SM - space::LG * 2.0).max(size::CONTROL * 2.0);
                    ui.spacing_mut().slider_width = w;
                    if ui.add(egui::Slider::new(&mut p, 0.0..=dur.max(0.01)).show_value(false)).changed() {
                        self.audio.seek_preview(p);
                    }
                    ui.label(egui::RichText::new(time).font(theme::font_mono_compact()).color(theme::TEXT_MUTED()));
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                None => {
                    ui.add(icons::image(&ctx, Icon::MusicNote, size::ICON, theme::TEXT_FAINT()));
                    ui.label(theme::muted(self.i18n.t("snd_nothing_playing")));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().slider_width = vol_w;
                ui.add(egui::Slider::new(&mut self.audio.preview_volume, 0.0..=1.5).show_value(false))
                    .on_hover_text(self.i18n.t("snd_volume"));
                ui.add(icons::image(&ctx, Icon::VolumeUp, size::ICON, theme::TEXT_MUTED()));
            });
        });
    }

    fn refilter(&mut self, index: &SoundIndex) {
        let key = (self.sounds.search.to_lowercase(), self.sounds.group, self.sounds.owner.clone());
        if self.sounds.filter_key.as_ref() == Some(&key) {
            return;
        }
        let terms: Vec<&str> = key.0.split_whitespace().collect();
        self.sounds.filtered = index
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| key.1.map(|g| e.group == g).unwrap_or(true))
            .filter(|(_, e)| key.2.as_deref().map(|o| e.owner == o).unwrap_or(true))
            .filter(|(_, e)| {
                terms.is_empty() || {
                    let hay = format!("{} {} {}", e.name, e.vpk_path, catalog::owner_label(&e.owner, &self.sounds.heroes)).to_lowercase();
                    terms.iter().all(|t| hay.contains(t))
                }
            })
            .map(|(i, _)| i)
            .collect();
        self.sounds.filter_key = Some(key);
    }

    fn draw_sound_list(&mut self, ui: &mut egui::Ui, index: Option<&SoundIndex>, mode: BrowserMode, height: f32) {
        let ctx = ui.ctx().clone();
        let state_msg = match &*self.sounds.index.lock().unwrap() {
            IndexState::Loading | IndexState::Idle => Some(self.i18n.t("snd_loading_index")),
            IndexState::Failed(e) => Some(e.clone()),
            IndexState::Ready(_) => None,
        };
        let mut reload = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                reload = ui_kit::icon_button(ui, Icon::Refresh, &self.i18n.t("snd_reload")).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui_kit::search_field(ui, &mut self.sounds.search, &self.i18n.t("snd_search_hint"));
                });
            });
        });
        if reload {
            *self.sounds.index.lock().unwrap() = IndexState::Idle;
            self.sounds.filter_key = None;
            let _ = fs::remove_file(self.root().join("assets/_raw/sound_index.txt"));
        }
        if let Some(msg) = &self.sounds.message {
            ui.add_space(space::XS);
            ui_kit::callout(ui, Tone::Success, Icon::Info, msg.clone());
        }
        let Some(index) = index else {
            if let Some(m) = state_msg {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui_kit::hint(ui, m);
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
            return;
        };
        self.refilter(index);
        ui.add_space(space::XS);
        ui.label(theme::caption(self.i18n.tf("snd_count", "count", self.sounds.filtered.len())));
        ui.add_space(space::XS);

        let rows = self.sounds.filtered.clone();
        if rows.is_empty() {
            ui_kit::empty_state(ui, Icon::Search, &self.i18n.t("lib_no_matches"), &self.i18n.t("lib_no_matches_body"));
            return;
        }
        let root = self.root();
        let in_flight = self.sounds.in_flight.lock().unwrap().clone();
        let mut clicked: Option<(String, Intent)> = None;
        let mut select: Option<String> = None;
        let mut stop = false;
        let (play_tip, stop_tip, add_tip) = (self.i18n.t("snd_play"), self.i18n.t("snd_stop"), self.i18n.t("snd_add_tip"));
        let (extracted_tip, row_tip) = (self.i18n.t("snd_extracted"), self.i18n.t("snd_row_tip"));
        let show_kind = self.sounds.group.is_none();
        egui::ScrollArea::vertical()
            .id_salt(("snd_list", mode == BrowserMode::Editor))
            .max_height(height.max(size::ROW * 3.0))
            .auto_shrink([false, false])
            .show_rows(ui, size::ROW, rows.len(), |ui, range| {
                for &i in &rows[range] {
                    let e = &index.entries[i];
                    let playing = self.sounds.playing_vpk.as_deref() == Some(e.vpk_path.as_str());
                    let extracted = catalog::extracted_path(&root, &e.vpk_path).is_some();
                    let sel = self.sounds.selected.as_deref() == Some(e.vpk_path.as_str());
                    let owner = (!e.owner.is_empty() && self.sounds.owner.is_none())
                        .then(|| catalog::owner_label(&e.owner, &self.sounds.heroes));
                    let kind = show_kind.then(|| self.i18n.t(e.group.i18n_key()));
                    let busy = in_flight.contains(&e.vpk_path);
                    let mut play_clicked = false;
                    let mut add_clicked = false;
                    let row = ui_kit::list_row(ui, ("snd_row", &e.vpk_path), sel, |ui, hovered| {
                        if busy {
                            ui.add_sized([size::CONTROL_SM, size::CONTROL_SM], egui::Spinner::new().size(size::ICON));
                        } else {
                            let (icon, tip) = if playing { (Icon::Stop, &stop_tip) } else { (Icon::PlayArrow, &play_tip) };
                            play_clicked = ui_kit::icon_toggle_sm(ui, icon, playing, tip).clicked();
                        }
                        super::viewer_ui::row_split(
                            ui,
                            |ui| {
                                ui.dnd_drag_source(egui::Id::new(("snd_drag", &e.vpk_path)), SoundDrop::Vpk(e.vpk_path.clone()), |ui| {
                                    super::viewer_ui::trunc(ui, e.name.as_str());
                                });
                                if let Some(o) = owner {
                                    super::viewer_ui::trunc(ui, theme::caption(o));
                                }
                            },
                            |ui| {
                                if mode == BrowserMode::Editor && hovered && ui_kit::icon_button_sm(ui, Icon::Add, &add_tip).clicked() {
                                    add_clicked = true;
                                }
                                if extracted {
                                    ui.add(icons::image(ui.ctx(), Icon::CheckCircle, size::ICON, theme::SUCCESS()))
                                        .on_hover_text(&extracted_tip);
                                }
                                if let Some(k) = kind {
                                    ui_kit::badge(ui, &k, Tone::Neutral);
                                }
                            },
                        );
                    });
                    if play_clicked {
                        if playing {
                            stop = true;
                        } else {
                            clicked = Some((e.vpk_path.clone(), Intent::Play));
                        }
                    }
                    if add_clicked {
                        clicked = Some((e.vpk_path.clone(), Intent::Add(None)));
                    }
                    if row.clicked() {
                        select = Some(e.vpk_path.clone());
                    }
                    if row.double_clicked() {
                        clicked = Some((e.vpk_path.clone(), Intent::Play));
                    }
                    row.on_hover_text(format!("{}\n{}", e.vpk_path, row_tip));
                }
            });
        if stop {
            self.audio.stop_preview();
        }
        if let Some(s) = select {
            self.sounds.selected = Some(s);
        }
        if let Some((vpk, intent)) = clicked {
            self.sounds.selected = Some(vpk.clone());
            self.request_sound(&vpk, intent);
        }

        // Actions on the selected sound.
        if let Some(sel) = self.sounds.selected.clone() {
            ui.add_space(space::XS);
            let mut intent: Option<Intent> = None;
            ui_kit::toolbar(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_kit::icon_button_sm(ui, Icon::FolderOpen, &self.i18n.t("snd_reveal_tip")).clicked() {
                        intent = Some(Intent::Reveal);
                    }
                    if ui_kit::icon_button_sm(ui, Icon::Add, &self.i18n.t("snd_add_tip")).clicked() {
                        intent = Some(Intent::Add(None));
                    }
                    if ui_kit::icon_button_sm(ui, Icon::PlayArrow, &self.i18n.t("snd_play")).clicked() {
                        intent = Some(Intent::Play);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        super::viewer_ui::trunc(ui, theme::mono(&sel)).on_hover_text(&sel);
                    });
                });
            });
            if let Some(i) = intent {
                self.request_sound(&sel, i);
            }
        }
        if !self.sounds.pending.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Editor → Audio tool panel.
    pub(crate) fn draw_editor_audio_panel(&mut self, ui: &mut egui::Ui) {
        let index = self.sound_index();
        egui::ScrollArea::vertical().id_salt("ed_audio_panel").show(ui, |ui| {
            self.draw_timeline_clips_section(ui);
            self.draw_my_audio_section(ui);

            // Game sounds.
            let title = self.i18n.t("snd_title");
            Section::new("ed_audio_game", &title).icon(Icon::GraphicEq).show(ui, |ui| {
                ui_kit::hint(ui, self.i18n.t("snd_editor_hint"));
                ui.add_space(space::XS);
                if let Some(index) = &index {
                    self.draw_group_combos(ui, index);
                }
                self.draw_now_playing(ui);
                ui.add_space(space::XS);
                self.draw_sound_list(ui, index.as_deref(), BrowserMode::Editor, size::THUMB * 3.0);
            });
        });
    }

    /// Clips on the timeline: master volume, one row per clip (mute, name,
    /// length, remove on hover) and the selected clip's volume.
    fn draw_timeline_clips_section(&mut self, ui: &mut egui::Ui) {
        let title = self.i18n.t("snd_clips_title");
        let count = self.editor.audio_clips.len().to_string();
        Section::new("ed_audio_clips", &title).icon(Icon::VolumeUp).subtitle(count).show(ui, |ui| {
            ui_kit::prop_slider(ui, &self.i18n.t("snd_master"), &mut self.audio.timeline_volume, 0.0..=2.0);
            if self.editor.audio_clips.is_empty() {
                ui.add_space(space::XS);
                ui_kit::hint(ui, self.i18n.t("snd_clips_empty"));
                return;
            }
            ui.add_space(space::XS);
            let fps = self.render_fps.max(1) as f32;
            let (mute_tip, unmute_tip, remove_tip) = (self.i18n.t("snd_mute"), self.i18n.t("snd_unmute"), self.i18n.t("snd_remove"));
            let gain_lbl = self.i18n.t("snd_gain");
            let mut remove = None;
            let mut select = None;
            for c in &mut self.editor.audio_clips {
                let sel = self.editor.selected_audio == Some(c.id);
                let len = format!("f{}–{}  ·  {}", c.start_frame, c.end_frame, fmt_time(c.len_frames() as f32 / fps));
                let mut toggle_mute = false;
                let mut remove_clicked = false;
                let name = c.name.clone();
                let muted = c.muted;
                let row = ui_kit::list_row(ui, ("ed_audio_clip", c.id), sel, |ui, hovered| {
                    let (icon, tip) = if muted { (Icon::VolumeOff, &unmute_tip) } else { (Icon::VolumeUp, &mute_tip) };
                    toggle_mute = ui_kit::icon_toggle_sm(ui, icon, muted, tip).clicked();
                    super::viewer_ui::row_split(
                        ui,
                        |ui| {
                            let text = if muted { theme::muted(&name) } else { egui::RichText::new(&name) };
                            super::viewer_ui::trunc(ui, text);
                        },
                        |ui| {
                            if hovered && ui_kit::icon_button_sm(ui, Icon::Delete, &remove_tip).clicked() {
                                remove_clicked = true;
                            }
                            ui.label(egui::RichText::new(&len).font(theme::font_mono_compact()).color(theme::TEXT_MUTED()));
                        },
                    );
                });
                if toggle_mute {
                    c.muted = !c.muted;
                }
                if remove_clicked {
                    remove = Some(c.id);
                }
                if row.clicked() {
                    select = Some(c.id);
                }
                if sel {
                    ui.horizontal(|ui| {
                        ui.add_space(space::LG);
                        ui.vertical(|ui| {
                            ui_kit::prop_slider(ui, &gain_lbl, &mut c.gain, 0.0..=2.0);
                        });
                    });
                }
            }
            if let Some(id) = select {
                self.editor.select_audio(Some(id));
            }
            if let Some(id) = remove {
                self.editor.audio_clips.retain(|c| c.id != id);
                if self.editor.selected_audio == Some(id) {
                    self.editor.selected_audio = None;
                }
            }
        });
    }

    /// The user's own audio files (import, play, add, drag).
    fn draw_my_audio_section(&mut self, ui: &mut egui::Ui) {
        let title = self.i18n.t("snd_my_audio");
        Section::new("ed_audio_mine", &title).icon(Icon::MusicNote).show(ui, |ui| {
            ui_kit::hint(ui, self.i18n.t("snd_my_audio_hint"));
            ui.add_space(space::XS);
            if ui.add(ui_kit::Btn::secondary(self.i18n.t("snd_import")).icon(Icon::UploadFile)).clicked() {
                if let Some(files) = rfd::FileDialog::new().add_filter(self.i18n.t("snd_file_filter"), &audio::AUDIO_EXTS).pick_files() {
                    let root = self.root();
                    for f in files {
                        match catalog::import_file(&root, &f) {
                            Ok(p) => self.add_audio_file_to_timeline(&p, None),
                            Err(e) => self.sounds.message = Some(e),
                        }
                    }
                    self.sounds.custom_files = None;
                }
            }
            let files = self
                .sounds
                .custom_files
                .get_or_insert_with(|| {
                    let dir = audio::project_root().join("assets/sounds/custom");
                    let mut v: Vec<PathBuf> = fs::read_dir(dir)
                        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| audio::is_audio_file(p)).collect())
                        .unwrap_or_default();
                    v.sort();
                    v
                })
                .clone();
            if files.is_empty() {
                return;
            }
            ui.add_space(space::XS);
            let (play_tip, add_tip) = (self.i18n.t("snd_play"), self.i18n.t("snd_add_tip"));
            let mut add = None;
            let mut play = None;
            for f in files {
                let name = f.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                ui_kit::list_row(ui, ("snd_file_row", &f), false, |ui, hovered| {
                    if ui_kit::icon_button_sm(ui, Icon::PlayArrow, &play_tip).clicked() {
                        play = Some(f.clone());
                    }
                    super::viewer_ui::row_split(
                        ui,
                        |ui| {
                            ui.dnd_drag_source(egui::Id::new(("snd_file", &f)), SoundDrop::File(f.clone()), |ui| {
                                super::viewer_ui::trunc(ui, name.as_str());
                            });
                        },
                        |ui| {
                            if hovered && ui_kit::icon_button_sm(ui, Icon::Add, &add_tip).clicked() {
                                add = Some(f.clone());
                            }
                        },
                    );
                });
            }
            if let Some(f) = play {
                if let Err(e) = self.audio.play_preview(&f) {
                    self.sounds.message = Some(e);
                }
            }
            if let Some(f) = add {
                self.add_audio_file_to_timeline(&f, None);
            }
        });
    }

    fn draw_group_combos(&mut self, ui: &mut egui::Ui, index: &SoundIndex) {
        let group_label = |g: Option<SoundGroup>| match g {
            Some(g) => self.i18n.t(g.i18n_key()),
            None => self.i18n.t("snd_all"),
        };
        let mut group = self.sounds.group;
        let mut owner = self.sounds.owner.clone();
        ui_kit::prop_combo(ui, "snd_group_combo", &self.i18n.t("snd_category"), group_label(group), |ui| {
            if ui.selectable_label(group.is_none(), group_label(None)).clicked() {
                group = None;
                owner = None;
            }
            for g in SoundGroup::ALL {
                if let Some(n) = index.counts.get(&g) {
                    if ui.selectable_label(group == Some(g), format!("{}  ({n})", group_label(Some(g)))).clicked() {
                        group = Some(g);
                        owner = None;
                    }
                }
            }
        });
        if let Some(owners) = group.and_then(|g| index.owners.get(&g)) {
            let mut list: Vec<(String, &String)> = owners.iter().map(|(o, _)| (catalog::owner_label(o, &self.sounds.heroes), o)).collect();
            list.sort();
            let cur = owner.as_deref().map(|o| catalog::owner_label(o, &self.sounds.heroes)).unwrap_or_else(|| self.i18n.t("snd_all"));
            ui_kit::prop_combo(ui, "snd_owner_combo", &self.i18n.t("snd_folder"), cur, |ui| {
                if ui.selectable_label(owner.is_none(), self.i18n.t("snd_all")).clicked() {
                    owner = None;
                }
                for (label, o) in list {
                    if ui.selectable_label(owner.as_deref() == Some(o.as_str()), label).clicked() {
                        owner = Some(o.clone());
                    }
                }
            });
        }
        ui.add_space(space::XS);
        self.sounds.group = group;
        self.sounds.owner = owner;
    }
}

/// Icon of a sound category.
fn group_icon(g: SoundGroup) -> Icon {
    match g {
        SoundGroup::Dialogue => Icon::Forum,
        SoundGroup::Abilities => Icon::AutoAwesome,
        SoundGroup::Weapons => Icon::Build,
        SoundGroup::Music => Icon::MusicNote,
        SoundGroup::Ambience => Icon::Landscape,
        SoundGroup::Ui => Icon::Tune,
        SoundGroup::Player => Icon::Person,
        SoundGroup::Npc => Icon::Groups,
        SoundGroup::World => Icon::Public,
        SoundGroup::Other => Icon::GraphicEq,
    }
}

/// One row of the category tree: optional icon, label, count on the right;
/// `nested` rows (sub-folders) are indented.
fn group_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    selected: bool,
    icon: Option<Icon>,
    label: &str,
    count: usize,
    nested: bool,
) -> egui::Response {
    ui_kit::list_row(ui, id, selected, |ui, _| {
        if nested {
            ui.add_space(space::LG);
        }
        if let Some(ic) = icon {
            let tint = if selected { theme::ACCENT_BLUE() } else { theme::TEXT_MUTED() };
            ui.add(icons::image(ui.ctx(), ic, size::ICON, tint));
        }
        super::viewer_ui::row_split(
            ui,
            |ui| {
                super::viewer_ui::trunc(ui, label);
            },
            |ui| {
                ui.label(theme::caption(count.to_string()));
            },
        );
    })
}
