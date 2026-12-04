//! Sound browser over the game's sounds (`audio::catalog`): Viewer → Sounds
//! (listen to dialogue, abilities, music…, extract as mp3 / wav) and Editor →
//! Audio (the same list, drag a sound onto the timeline, plus the timeline's
//! clips with volume / mute). Extraction runs on worker threads; what to do
//! once a file is ready (play, add to the timeline…) waits in `pending`.

use crate::audio::{self, catalog::{self, SoundEntry, SoundGroup}};
use crate::editor::audio_track::SoundDrop;
use crate::*;
use std::collections::{BTreeMap, HashMap, HashSet};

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
        egui::SidePanel::left("snd_groups")
            .resizable(true)
            .default_width(230.0)
            .width_range(180.0..=380.0)
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(4.0, 2.0)))
            .show_inside(ui, |ui| {
                theme::card_frame().show(ui, |ui| {
                    ui.set_min_height(ui.available_height() - 8.0);
                    match &index {
                        Some(i) => self.draw_group_tree(ui, i),
                        None => {
                            ui.label(egui::RichText::new(self.i18n.t("snd_groups")).strong());
                        }
                    }
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::none()).show_inside(ui, |ui| {
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(icons::image(ui.ctx(), Icon::GraphicEq, 16.0, theme::ACCENT_AMBER()));
                    ui.strong(egui::RichText::new(self.i18n.t("snd_title")).color(theme::ACCENT_AMBER()));
                });
                ui.label(egui::RichText::new(self.i18n.t("snd_intro")).small().color(theme::TEXT_MUTED()));
                ui.add_space(4.0);
                self.draw_now_playing(ui);
                ui.add_space(4.0);
                self.draw_sound_list(ui, index.as_deref(), BrowserMode::Viewer, ui.available_height() - 8.0);
            });
        });
    }

    fn draw_group_tree(&mut self, ui: &mut egui::Ui, index: &SoundIndex) {
        ui.label(egui::RichText::new(self.i18n.t("snd_groups")).strong());
        egui::ScrollArea::vertical().id_salt("snd_group_tree").show(ui, |ui| {
            let all = index.entries.len();
            if ui.selectable_label(self.sounds.group.is_none(), format!("{}  ({all})", self.i18n.t("snd_all"))).clicked() {
                self.sounds.group = None;
                self.sounds.owner = None;
            }
            for g in SoundGroup::ALL {
                let Some(&n) = index.counts.get(&g) else { continue };
                let sel = self.sounds.group == Some(g);
                if ui.selectable_label(sel && self.sounds.owner.is_none(), format!("{}  ({n})", self.i18n.t(g.i18n_key()))).clicked() {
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
                        ui.indent("snd_owners", |ui| {
                            for (label, o, n) in list {
                                let on = self.sounds.owner.as_deref() == Some(o.as_str());
                                if ui.selectable_label(on, format!("{label}  ({n})")).clicked() {
                                    self.sounds.owner = Some(o.clone());
                                }
                            }
                        });
                    }
                }
            }
        });
    }

    fn draw_now_playing(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(err) = self.audio.error.clone() {
            ui.label(egui::RichText::new(err).small().color(egui::Color32::from_rgb(230, 90, 80)));
        }
        ui.horizontal(|ui| {
            match self.audio.preview_state() {
                Some((path, pos, dur)) => {
                    if ui.add(icons::icon_button(&ctx, Icon::Stop, 16.0, theme::TEXT_PRIMARY())).on_hover_text(self.i18n.t("snd_stop")).clicked() {
                        self.audio.stop_preview();
                    }
                    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                    ui.label(egui::RichText::new(name).monospace().small());
                    let mut p = pos.min(dur.max(0.01));
                    let w = (ui.available_width() - 190.0).max(60.0);
                    ui.spacing_mut().slider_width = w;
                    if ui.add(egui::Slider::new(&mut p, 0.0..=dur.max(0.01)).show_value(false)).changed() {
                        self.audio.seek_preview(p);
                    }
                    ui.label(egui::RichText::new(format!("{} / {}", fmt_time(pos), fmt_time(dur))).small().monospace());
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                None => {
                    ui.label(egui::RichText::new(self.i18n.t("snd_nothing_playing")).small().color(theme::TEXT_MUTED()));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().slider_width = 70.0;
                ui.add(egui::Slider::new(&mut self.audio.preview_volume, 0.0..=1.5).show_value(false))
                    .on_hover_text(self.i18n.t("snd_volume"));
                ui.add(icons::image(&ctx, Icon::VolumeUp, 14.0, theme::TEXT_MUTED()));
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
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.sounds.search)
                    .hint_text(self.i18n.t("snd_search_hint"))
                    .desired_width((ui.available_width() - 40.0).max(80.0)),
            );
            if ui.add(icons::icon_button(&ctx, Icon::Refresh, 16.0, theme::TEXT_MUTED())).on_hover_text(self.i18n.t("snd_reload")).clicked() {
                *self.sounds.index.lock().unwrap() = IndexState::Idle;
                self.sounds.filter_key = None;
                let _ = fs::remove_file(self.root().join("assets/_raw/sound_index.txt"));
            }
        });
        if let Some(msg) = &self.sounds.message {
            ui.label(egui::RichText::new(msg).small().color(theme::ACCENT_GREEN()));
        }
        let Some(index) = index else {
            if let Some(m) = state_msg {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new(m).small());
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
            return;
        };
        self.refilter(index);
        ui.label(egui::RichText::new(self.i18n.tf("snd_count", "count", self.sounds.filtered.len())).small().color(theme::TEXT_MUTED()));

        let root = self.root();
        let row_h = 22.0;
        let in_flight = self.sounds.in_flight.lock().unwrap().clone();
        let mut clicked: Option<(String, Intent)> = None;
        let mut select: Option<String> = None;
        let mut stop = false;
        let rows = self.sounds.filtered.clone();
        egui::ScrollArea::vertical()
            .id_salt(("snd_list", mode == BrowserMode::Editor))
            .max_height(height.max(80.0))
            .auto_shrink([false, false])
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                for &i in &rows[range] {
                    let e = &index.entries[i];
                    let playing = self.sounds.playing_vpk.as_deref() == Some(e.vpk_path.as_str());
                    let extracted = catalog::extracted_path(&root, &e.vpk_path).is_some();
                    ui.horizontal(|ui| {
                        ui.set_height(row_h);
                        if in_flight.contains(&e.vpk_path) {
                            ui.add_sized([22.0, 18.0], egui::Spinner::new().size(12.0));
                        } else {
                            let (icon, tint) = if playing { (Icon::Stop, theme::ACCENT_AMBER()) } else { (Icon::PlayArrow, theme::TEXT_PRIMARY()) };
                            if ui.add(icons::icon_button(&ctx, icon, 14.0, tint)).clicked() {
                                if playing {
                                    stop = true;
                                } else {
                                    clicked = Some((e.vpk_path.clone(), Intent::Play));
                                }
                            }
                        }
                        if mode == BrowserMode::Editor
                            && ui.add(icons::icon_button(&ctx, Icon::Add, 14.0, theme::ACCENT_BLUE())).on_hover_text(self.i18n.t("snd_add_tip")).clicked()
                        {
                            clicked = Some((e.vpk_path.clone(), Intent::Add(None)));
                        }
                        let sel = self.sounds.selected.as_deref() == Some(e.vpk_path.as_str());
                        let owner = catalog::owner_label(&e.owner, &self.sounds.heroes);
                        let id = egui::Id::new(("snd_row", &e.vpk_path));
                        let resp = ui
                            .dnd_drag_source(id, SoundDrop::Vpk(e.vpk_path.clone()), |ui| {
                                let mut text = egui::RichText::new(&e.name);
                                if sel {
                                    text = text.color(theme::ACCENT_BLUE()).strong();
                                }
                                ui.add(egui::Label::new(text).selectable(false).truncate());
                            })
                            .response;
                        if !e.owner.is_empty() && self.sounds.owner.is_none() {
                            ui.label(egui::RichText::new(owner).small().color(theme::TEXT_MUTED()));
                        }
                        if extracted {
                            ui.label(egui::RichText::new("✓").small().color(theme::ACCENT_GREEN()))
                                .on_hover_text(self.i18n.t("snd_extracted"));
                        }
                        if resp.clicked() {
                            select = Some(e.vpk_path.clone());
                        }
                        if resp.double_clicked() {
                            clicked = Some((e.vpk_path.clone(), Intent::Play));
                        }
                        resp.on_hover_text(format!("{}\n{}", e.vpk_path, self.i18n.t("snd_row_tip")));
                    });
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
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&sel).small().monospace().color(theme::TEXT_MUTED()));
            });
            ui.horizontal_wrapped(|ui| {
                if ui.add(icons::small_button(&ctx, Icon::PlayArrow, &self.i18n.t("snd_play"))).clicked() {
                    self.request_sound(&sel, Intent::Play);
                }
                if ui.add(icons::small_button(&ctx, Icon::Add, &self.i18n.t("snd_add_editor"))).on_hover_text(self.i18n.t("snd_add_tip")).clicked() {
                    self.request_sound(&sel, Intent::Add(None));
                }
                if ui.add(icons::small_button(&ctx, Icon::FolderOpen, &self.i18n.t("snd_reveal"))).on_hover_text(self.i18n.t("snd_reveal_tip")).clicked() {
                    self.request_sound(&sel, Intent::Reveal);
                }
            });
        }
        if !self.sounds.pending.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Editor → Audio tool panel.
    pub(crate) fn draw_editor_audio_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let index = self.sound_index();
        egui::ScrollArea::vertical().id_salt("ed_audio_panel").show(ui, |ui| {
            // Clips on the timeline.
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(icons::image(&ctx, Icon::VolumeUp, 15.0, theme::ACCENT_BLUE()));
                    ui.strong(self.i18n.tf("snd_clips", "count", self.editor.audio_clips.len()));
                });
                if self.editor.audio_clips.is_empty() {
                    ui.label(egui::RichText::new(self.i18n.t("snd_clips_empty")).small().color(theme::TEXT_MUTED()));
                }
                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("snd_master"));
                    ui.add(egui::Slider::new(&mut self.audio.timeline_volume, 0.0..=2.0).fixed_decimals(2));
                });
                let fps = self.render_fps.max(1) as f32;
                let mut remove = None;
                let mut select = None;
                for c in &mut self.editor.audio_clips {
                    let sel = self.editor.selected_audio == Some(c.id);
                    ui.separator();
                    ui.horizontal(|ui| {
                        let mut t = egui::RichText::new(&c.name).small();
                        if sel {
                            t = t.color(theme::ACCENT_BLUE()).strong();
                        }
                        if ui.add(egui::Label::new(t).truncate().sense(egui::Sense::click())).clicked() {
                            select = Some(c.id);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "f{}–{}  ({})",
                                c.start_frame,
                                c.end_frame,
                                fmt_time(c.len_frames() as f32 / fps)
                            ))
                            .small()
                            .monospace()
                            .color(theme::TEXT_MUTED()),
                        );
                    });
                    ui.horizontal(|ui| {
                        let (icon, tip) = if c.muted { (Icon::VisibilityOff, "snd_unmute") } else { (Icon::VolumeUp, "snd_mute") };
                        if ui.add(icons::icon_button(&ctx, icon, 14.0, theme::TEXT_MUTED())).on_hover_text(self.i18n.t(tip)).clicked() {
                            c.muted = !c.muted;
                        }
                        ui.spacing_mut().slider_width = 110.0;
                        ui.add(egui::Slider::new(&mut c.gain, 0.0..=2.0).fixed_decimals(2)).on_hover_text(self.i18n.t("snd_gain"));
                        if ui.add(icons::icon_button(&ctx, Icon::Delete, 14.0, theme::TEXT_MUTED())).on_hover_text(self.i18n.t("snd_remove")).clicked() {
                            remove = Some(c.id);
                        }
                    });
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

            // The user's own files.
            theme::card_frame().show(ui, |ui| {
                ui.strong(self.i18n.t("snd_my_audio"));
                ui.label(egui::RichText::new(self.i18n.t("snd_my_audio_hint")).small().color(theme::TEXT_MUTED()));
                if ui.add(icons::small_button(&ctx, Icon::UploadFile, &self.i18n.t("snd_import"))).clicked() {
                    if let Some(files) = rfd::FileDialog::new().add_filter("Audio", &audio::AUDIO_EXTS).pick_files() {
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
                let files = self.sounds.custom_files.get_or_insert_with(|| {
                    let dir = audio::project_root().join("assets/sounds/custom");
                    let mut v: Vec<PathBuf> = fs::read_dir(dir)
                        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| audio::is_audio_file(p)).collect())
                        .unwrap_or_default();
                    v.sort();
                    v
                });
                let files = files.clone();
                let mut add = None;
                for f in files {
                    let name = f.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                    ui.horizontal(|ui| {
                        if ui.add(icons::icon_button(&ctx, Icon::PlayArrow, 14.0, theme::TEXT_PRIMARY())).clicked() {
                            if let Err(e) = self.audio.play_preview(&f) {
                                self.sounds.message = Some(e);
                            }
                        }
                        if ui.add(icons::icon_button(&ctx, Icon::Add, 14.0, theme::ACCENT_BLUE())).on_hover_text(self.i18n.t("snd_add_tip")).clicked() {
                            add = Some(f.clone());
                        }
                        ui.dnd_drag_source(egui::Id::new(("snd_file", &f)), SoundDrop::File(f.clone()), |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&name).small()).selectable(false).truncate());
                        });
                    });
                }
                if let Some(f) = add {
                    self.add_audio_file_to_timeline(&f, None);
                }
            });

            // Game sounds.
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(icons::image(&ctx, Icon::GraphicEq, 15.0, theme::ACCENT_AMBER()));
                    ui.strong(egui::RichText::new(self.i18n.t("snd_title")).color(theme::ACCENT_AMBER()));
                });
                ui.label(egui::RichText::new(self.i18n.t("snd_editor_hint")).small().color(theme::TEXT_MUTED()));
                if let Some(index) = &index {
                    self.draw_group_combos(ui, index);
                }
                self.draw_now_playing(ui);
                self.draw_sound_list(ui, index.as_deref(), BrowserMode::Editor, 360.0);
            });
        });
    }

    fn draw_group_combos(&mut self, ui: &mut egui::Ui, index: &SoundIndex) {
        let group_label = |g: Option<SoundGroup>| match g {
            Some(g) => self.i18n.t(g.i18n_key()),
            None => self.i18n.t("snd_all"),
        };
        let mut group = self.sounds.group;
        let mut owner = self.sounds.owner.clone();
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("snd_group_combo")
                .selected_text(group_label(group))
                .show_ui(ui, |ui| {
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
                egui::ComboBox::from_id_salt("snd_owner_combo").selected_text(cur).show_ui(ui, |ui| {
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
        });
        self.sounds.group = group;
        self.sounds.owner = owner;
    }
}
