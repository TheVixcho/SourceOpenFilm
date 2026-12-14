//! Editor → Library → *Game (VPK)*: every model (`.vmdl_c`: props,
//! architecture, characters, NPCs, gameplay entities…) and every VFX
//! (`.vpcf_c`, abilities per hero, weapons, impacts…) of the cloned
//! `pak01_dir.vpk`, grouped by category and sub-folder like the sound
//! browser. Drag an entry onto the viewport (or double-click it): it is
//! extracted into `assets/` on first use (the same scripts as the VPK
//! Explorer) and then placed where it was dropped. The VPK is only read.

use super::asset_library::{LibCat, LibPayload};
use crate::ui_kit::{self, Tone};
use crate::*;
use theme::{size, space};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum GameGroup {
    // Models
    Props,
    Architecture,
    Characters,
    Gameplay,
    Nature,
    Events,
    OtherModels,
    // VFX
    Abilities,
    Upgrades,
    Weapons,
    Npc,
    Items,
    Environment,
    Impacts,
    Status,
    Ui,
    OtherVfx,
}

impl GameGroup {
    const VFX: [GameGroup; 10] = [
        GameGroup::Abilities,
        GameGroup::Upgrades,
        GameGroup::Weapons,
        GameGroup::Npc,
        GameGroup::Items,
        GameGroup::Environment,
        GameGroup::Impacts,
        GameGroup::Status,
        GameGroup::Ui,
        GameGroup::OtherVfx,
    ];

    fn i18n_key(self) -> &'static str {
        match self {
            GameGroup::Props => "gc_props",
            GameGroup::Architecture => "gc_architecture",
            GameGroup::Characters => "gc_characters",
            GameGroup::Gameplay => "gc_gameplay",
            GameGroup::Nature => "gc_nature",
            GameGroup::Events => "gc_events",
            GameGroup::OtherModels | GameGroup::OtherVfx => "gc_other",
            GameGroup::Abilities => "gc_abilities",
            GameGroup::Upgrades => "gc_upgrades",
            GameGroup::Weapons => "gc_weapons",
            GameGroup::Npc => "gc_npc",
            GameGroup::Items => "gc_items",
            GameGroup::Environment => "gc_environment",
            GameGroup::Impacts => "gc_impacts",
            GameGroup::Status => "gc_status",
            GameGroup::Ui => "gc_ui",
        }
    }

    fn is_vfx(self) -> bool {
        Self::VFX.contains(&self)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GameAsset {
    pub(crate) vpk_path: String,
    pub(crate) group: GameGroup,
    /// Sub-folder (hero codename, `props_street`, `arch_factory`…).
    pub(crate) owner: String,
    pub(crate) name: String,
}

impl GameAsset {
    pub(crate) fn is_vfx(&self) -> bool {
        self.group.is_vfx()
    }
}

fn humanize(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

fn model_group(folder: &str) -> GameGroup {
    match folder {
        "heroes" | "heroes_wip" | "heroes_staging" | "npc" | "npc_units" => GameGroup::Characters,
        "props_gameplay" | "props_endgame" | "abilities" | "items" | "upgrades" | "weapons" | "w_models" | "particle"
        | "effects" | "shop" => GameGroup::Gameplay,
        "foliage" | "rocks" | "props_nature" | "clouds" | "shroom" => GameGroup::Nature,
        "halloween" | "thanksgiving" | "match_intro" | "seasonal" => GameGroup::Events,
        "test" | "dev" | "editor" | "ui" | "overlays" => GameGroup::OtherModels,
        f if f.starts_with("props") || matches!(f, "clutter" | "furniture" | "pipes" | "railings" | "barricades" | "catwalks" | "candles" | "billboard" | "vehicles") => {
            GameGroup::Props
        }
        _ => GameGroup::Architecture,
    }
}

fn vfx_group(folder: &str) -> GameGroup {
    match folder {
        "abilities" | "heroes" | "familiar" | "dynamo" => GameGroup::Abilities,
        "upgrades" => GameGroup::Upgrades,
        "weapon_fx" => GameGroup::Weapons,
        "npc" | "trooper" | "creatures" => GameGroup::Npc,
        "items" => GameGroup::Items,
        "environment" | "environmental" | "hideout" | "fire" | "burning_fx" | "vehicle" => GameGroup::Environment,
        "impact_fx" | "blood_impact" | "blood_fx" => GameGroup::Impacts,
        "modifiers" | "status_fx" => GameGroup::Status,
        "ui" => GameGroup::Ui,
        _ => GameGroup::OtherVfx,
    }
}

/// Classify one VPK entry (`None` for anything but models / particles).
pub(crate) fn classify(vpk_path: &str) -> Option<GameAsset> {
    let p = vpk_path.trim();
    let (stem_path, is_vfx) = if let Some(s) = p.strip_suffix(".vmdl_c") {
        (s, false)
    } else if let Some(s) = p.strip_suffix(".vpcf_c") {
        (s, true)
    } else {
        return None;
    };
    let parts: Vec<&str> = stem_path.split('/').collect();
    let top = parts.first().copied().unwrap_or("");
    let folder = parts.get(1).copied().filter(|_| parts.len() > 2).unwrap_or("");
    let group = match (is_vfx, top) {
        (false, "models") => model_group(folder),
        (false, _) => GameGroup::OtherModels,
        (true, "particles") => vfx_group(folder),
        (true, _) => GameGroup::OtherVfx,
    };
    // Sub-folder: the hero / set folder when the group is split by it.
    let sub = if parts.len() > 3 { parts[2] } else { folder };
    let owner = match group {
        // VFX: the folder under the category (hero, weapon, upgrade…).
        _ if is_vfx => sub.to_string(),
        GameGroup::Characters if folder != "npc" && folder != "npc_units" => sub.to_string(),
        GameGroup::Architecture if folder == "architecture" => sub.to_string(),
        _ => folder.to_string(),
    };
    let name = humanize(parts.last().copied().unwrap_or(stem_path));
    Some(GameAsset { vpk_path: p.to_string(), group, owner, name })
}

/// Where the extraction scripts put an asset (`extract_vpk.py extract` /
/// `parse_vpcf.py extract`), to reuse it without extracting again.
pub(crate) fn extracted_file(root: &Path, a: &GameAsset) -> Option<PathBuf> {
    let stem = Path::new(&a.vpk_path).file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let slug = sanitize_snake(stem);
    if slug.is_empty() {
        return None;
    }
    if a.group.is_vfx() {
        let f = root.join("assets/particles").join(&slug).join("particle.json");
        return f.is_file().then_some(f);
    }
    let low = a.vpk_path.to_lowercase();
    let cat = if (low.contains("/heroes/") || low.contains("/heroes_") || low.starts_with("models/heroes")) && !low.contains("props") {
        "heroes"
    } else {
        "props"
    };
    let dir = root.join("assets").join(cat).join(&slug);
    ["glb", "gltf"].iter().map(|e| dir.join(format!("{slug}.{e}"))).find(|p| p.is_file())
}

fn particle_from_json(file: &Path) -> Result<LocalParticleAsset, String> {
    let raw = fs::read_to_string(file).map_err(|e| e.to_string())?;
    let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok(LocalParticleAsset::parse_from_json(&val, "vpk_particle", dir))
}

pub(crate) struct GameIndex {
    pub(crate) entries: Vec<GameAsset>,
    owners: BTreeMap<GameGroup, Vec<(String, usize)>>,
    counts: BTreeMap<GameGroup, usize>,
}

#[derive(Default)]
enum IndexState {
    #[default]
    Idle,
    Loading,
    Ready(Arc<GameIndex>),
    Failed(String),
}

enum Ready {
    Glb(PathBuf),
    Vfx(LocalParticleAsset),
}

/// Library tab's source: the user's extracted assets or the whole game.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LibSource {
    #[default]
    Mine,
    Game,
}

#[derive(Default)]
pub(crate) struct GameCatalog {
    pub(crate) source: LibSource,
    group: Option<GameGroup>,
    owner: Option<String>,
    index: Arc<Mutex<IndexState>>,
    heroes: HashMap<String, String>,
    filter_key: Option<(String, LibCat, Option<GameGroup>, Option<String>)>,
    filtered: Vec<usize>,
    results: Arc<Mutex<HashMap<String, Result<Ready, String>>>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
    /// Placements waiting for their extraction: VPK path + world drop point.
    pending: Vec<(String, Option<glam::Vec3>)>,
    pub(crate) message: Option<String>,
    /// Card grid with thumbnails instead of the plain list.
    pub(crate) previews: super::game_previews::GamePreviews,
}

fn load_index(root: &Path, cli: &Path) -> Result<Vec<String>, String> {
    let vpk = crate::audio::catalog::base_vpk(root);
    if !vpk.is_file() {
        return Err("No Deadlock game files: set your Deadlock folder (Home or Settings → Paths).".into());
    }
    let stamp = fs::metadata(&vpk)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default();
    let cache = root.join("assets/_raw/game_asset_index.txt");
    if let Ok(raw) = fs::read_to_string(&cache) {
        let mut lines = raw.lines();
        if lines.next() == Some(stamp.as_str()) {
            return Ok(lines.map(str::to_string).collect());
        }
    }
    let out = Command::new(cli)
        .arg("-i")
        .arg(&vpk)
        .args(["-l", "-e", "vmdl_c,vpcf_c"])
        .output()
        .map_err(|e| format!("Source2Viewer-CLI: {e}"))?;
    if !out.status.success() {
        return Err(format!("Source2Viewer-CLI failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let list: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split(" CRC:").next())
        .map(str::trim)
        .filter(|p| p.ends_with(".vmdl_c") || p.ends_with(".vpcf_c"))
        .map(str::to_string)
        .collect();
    if let Some(dir) = cache.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(&cache, format!("{stamp}\n{}", list.join("\n")));
    Ok(list)
}

impl GameIndex {
    fn build(list: &[String]) -> Self {
        let mut entries: Vec<GameAsset> = list.iter().filter_map(|p| classify(p)).collect();
        entries.sort_by(|a, b| (a.group, &a.owner, &a.name).cmp(&(b.group, &b.owner, &b.name)));
        let mut owners: BTreeMap<GameGroup, BTreeMap<String, usize>> = BTreeMap::new();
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

/// Groups a Library tab shows from the game.
fn tab_groups(cat: LibCat) -> &'static [GameGroup] {
    match cat {
        LibCat::Characters => &[GameGroup::Characters],
        LibCat::Props => &[
            GameGroup::Props,
            GameGroup::Architecture,
            GameGroup::Gameplay,
            GameGroup::Nature,
            GameGroup::Events,
            GameGroup::OtherModels,
        ],
        LibCat::Vfx => &GameGroup::VFX,
        LibCat::Backgrounds => &[],
    }
}

impl StudioApp {
    fn game_index(&mut self) -> Option<Arc<GameIndex>> {
        let mut st = self.game_catalog.index.lock().unwrap();
        match &*st {
            IndexState::Ready(i) => return Some(Arc::clone(i)),
            IndexState::Loading | IndexState::Failed(_) => return None,
            IndexState::Idle => {}
        }
        let root = self.root();
        let cli = match check_tool_status(&self.cfg.source2viewer_cli, &root) {
            ToolStatus::Ready(p) => p,
            other => {
                *st = IndexState::Failed(format!("Source2Viewer-CLI not found: {}", other.display_path()));
                return None;
            }
        };
        *st = IndexState::Loading;
        drop(st);
        if self.game_catalog.heroes.is_empty() {
            self.game_catalog.heroes = crate::audio::catalog::hero_names(&root);
        }
        let slot = Arc::clone(&self.game_catalog.index);
        thread::spawn(move || {
            let res = load_index(&root, &cli).map(|l| Arc::new(GameIndex::build(&l)));
            *slot.lock().unwrap() = match res {
                Ok(i) => IndexState::Ready(i),
                Err(e) => IndexState::Failed(e),
            };
        });
        None
    }

    /// Splash preload of the game's model / effect index. True once there is
    /// nothing left to wait for; a failure is forgotten, so the Library reports
    /// it itself when it is opened.
    pub(crate) fn preload_game_index(&mut self) -> bool {
        if self.game_index().is_some() {
            return true;
        }
        let mut st = self.game_catalog.index.lock().unwrap();
        if matches!(*st, IndexState::Failed(_)) {
            *st = IndexState::Idle;
            return true;
        }
        !matches!(*st, IndexState::Loading)
    }

    fn owner_label(&self, owner: &str) -> String {
        self.game_catalog.heroes.get(owner).cloned().unwrap_or_else(|| humanize(owner))
    }

    /// Place a game asset at `at`: right away when it is already extracted,
    /// else after a background extraction.
    pub(crate) fn place_game_asset(&mut self, vpk_path: &str, at: Option<glam::Vec3>) {
        let root = self.root();
        let Some(asset) = classify(vpk_path) else { return };
        if let Some(file) = extracted_file(&root, &asset) {
            match self.ready_payload(&asset, &file) {
                Ok(p) => self.library.pending_drop = Some((p, at)),
                Err(e) => self.game_catalog.message = Some(e),
            }
            return;
        }
        self.game_catalog.pending.push((vpk_path.to_string(), at));
        if !self.game_catalog.in_flight.lock().unwrap().insert(vpk_path.to_string()) {
            return;
        }
        self.game_catalog.message = Some(self.i18n.tf("gc_extracting", "name", &asset.name));
        let (results, in_flight) = (Arc::clone(&self.game_catalog.results), Arc::clone(&self.game_catalog.in_flight));
        let vpk = vpk_path.to_string();
        thread::spawn(move || {
            let r = extract_game_asset(&root, &asset);
            results.lock().unwrap().insert(vpk.clone(), r);
            in_flight.lock().unwrap().remove(&vpk);
        });
    }

    fn ready_payload(&self, asset: &GameAsset, file: &Path) -> Result<LibPayload, String> {
        if asset.group.is_vfx() {
            particle_from_json(file).map(LibPayload::Vfx)
        } else {
            Ok(LibPayload::Model(file.to_path_buf()))
        }
    }

    /// Place assets whose extraction finished (called every frame).
    pub(crate) fn update_game_catalog(&mut self) {
        if self.game_catalog.pending.is_empty() || self.library.pending_drop.is_some() {
            return;
        }
        let pending = std::mem::take(&mut self.game_catalog.pending);
        let mut extracted_model = false;
        for (vpk, at) in pending {
            let res = self.game_catalog.results.lock().unwrap().remove(&vpk);
            match res {
                Some(Ok(ready)) if self.library.pending_drop.is_none() => {
                    let payload = match ready {
                        Ready::Glb(g) => {
                            extracted_model = true;
                            LibPayload::Model(g)
                        }
                        Ready::Vfx(a) => LibPayload::Vfx(a),
                    };
                    self.library.pending_drop = Some((payload, at));
                    self.game_catalog.message = None;
                }
                Some(Ok(ready)) => {
                    // One placement per frame: keep the rest for the next frames.
                    self.game_catalog.results.lock().unwrap().insert(vpk.clone(), Ok(ready));
                    self.game_catalog.pending.push((vpk, at));
                }
                Some(Err(e)) => {
                    Self::push_log(&self.state, format!("ERROR extracting {vpk}: {e}"));
                    self.game_catalog.message = Some(e);
                }
                None => self.game_catalog.pending.push((vpk, at)),
            }
        }
        if extracted_model {
            self.refresh_workspace();
        }
    }

    fn refilter_game(&mut self, index: &GameIndex, q: &str) {
        let cat = self.library.cat;
        let key = (q.to_lowercase(), cat, self.game_catalog.group, self.game_catalog.owner.clone());
        if self.game_catalog.filter_key.as_ref() == Some(&key) {
            return;
        }
        let groups = tab_groups(cat);
        let terms: Vec<&str> = key.0.split_whitespace().collect();
        self.game_catalog.filtered = index
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| groups.contains(&e.group))
            .filter(|(_, e)| key.2.map(|g| e.group == g).unwrap_or(true))
            .filter(|(_, e)| key.3.as_deref().map(|o| e.owner == o).unwrap_or(true))
            .filter(|(_, e)| {
                terms.is_empty() || {
                    let hay = format!("{} {} {}", e.name, e.vpk_path, self.owner_label(&e.owner)).to_lowercase();
                    terms.iter().all(|t| hay.contains(t))
                }
            })
            .map(|(i, _)| i)
            .collect();
        self.game_catalog.filter_key = Some(key);
    }

    /// The game catalog for the current Library tab.
    pub(crate) fn draw_game_catalog(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(index) = self.game_index() else {
            let msg = match &*self.game_catalog.index.lock().unwrap() {
                IndexState::Failed(e) => Some(e.clone()),
                _ => None,
            };
            match msg {
                Some(e) => ui_kit::callout(ui, Tone::Danger, Icon::Error, e),
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui_kit::hint(ui, self.i18n.t("gc_loading"));
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
            }
            return;
        };
        let groups = tab_groups(self.library.cat);
        if self.game_catalog.group.map(|g| !groups.contains(&g)).unwrap_or(false) {
            self.game_catalog.group = None;
            self.game_catalog.owner = None;
        }

        // Category + sub-folder pickers (each half of the row when both show).
        let mut group = self.game_catalog.group;
        let mut owner = self.game_catalog.owner.clone();
        let owner_group = if groups.len() == 1 { Some(groups[0]) } else { group };
        let owners = owner_group.and_then(|g| index.owners.get(&g));
        let n_pickers = (groups.len() > 1) as usize + owners.is_some() as usize;
        let popup_h = ctx.screen_rect().height() * 0.5;
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            let w = ((ui.available_width() - gap * (n_pickers.max(1) as f32 - 1.0)) / n_pickers.max(1) as f32
                - ui.spacing().icon_width)
                .max(size::CONTROL);
            if groups.len() > 1 {
                let label = |g: Option<GameGroup>| g.map(|g| self.i18n.t(g.i18n_key())).unwrap_or_else(|| self.i18n.t("gc_all"));
                egui::ComboBox::from_id_salt("gc_group")
                    .width(w)
                    .selected_text(label(group))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(group.is_none(), label(None)).clicked() {
                            group = None;
                            owner = None;
                        }
                        for &g in groups {
                            if let Some(n) = index.counts.get(&g) {
                                if ui.selectable_label(group == Some(g), format!("{}  ({n})", label(Some(g)))).clicked() {
                                    group = Some(g);
                                    owner = None;
                                }
                            }
                        }
                    });
            }
            if let Some(owners) = owners {
                let mut list: Vec<(String, &String, usize)> = owners.iter().map(|(o, n)| (self.owner_label(o), o, *n)).collect();
                list.sort();
                let cur = owner.as_deref().map(|o| self.owner_label(o)).unwrap_or_else(|| self.i18n.t("gc_all"));
                egui::ComboBox::from_id_salt("gc_owner")
                    .width(w)
                    .selected_text(cur)
                    .height(popup_h)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(owner.is_none(), self.i18n.t("gc_all")).clicked() {
                            owner = None;
                        }
                        for (label, o, n) in list {
                            if ui.selectable_label(owner.as_deref() == Some(o.as_str()), format!("{label}  ({n})")).clicked() {
                                owner = Some(o.clone());
                            }
                        }
                    });
            }
        });
        self.game_catalog.group = group;
        self.game_catalog.owner = owner;

        let q = self.library.search.trim().to_string();
        self.refilter_game(&index, &q);
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.set_min_height(size::CONTROL);
            ui.label(theme::caption(self.i18n.tf("gc_count", "count", self.game_catalog.filtered.len())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tip = format!("{}\n{}", self.i18n.t("gc_previews"), self.i18n.t("gc_previews_tip"));
                ui_kit::icon_toggle_value(ui, &mut self.game_catalog.previews.enabled, Icon::GridOn, &tip);
            });
        });
        if let Some(m) = &self.game_catalog.message {
            ui_kit::callout(ui, Tone::Accent, Icon::Info, m.clone());
            ui.add_space(space::XS);
        }

        let rows = self.game_catalog.filtered.clone();
        if rows.is_empty() {
            ui_kit::empty_state(ui, Icon::Search, &self.i18n.t("lib_no_matches"), &self.i18n.t("lib_no_matches_body"));
            return;
        }
        let root = self.root();
        let in_flight = self.game_catalog.in_flight.lock().unwrap().clone();
        let mut add: Option<String> = None;
        if self.game_catalog.previews.enabled {
            add = self.draw_game_grid(ui, &index, &rows, &in_flight);
        } else {
            let add_tip = self.i18n.t("gc_add_tip");
            let extracted_tip = self.i18n.t("gc_extracted");
            let row_tip = self.i18n.t("gc_row_tip");
            egui::ScrollArea::vertical()
                .id_salt("gc_list")
                .auto_shrink([false, false])
                .show_rows(ui, size::ROW, rows.len(), |ui, range| {
                    for &i in &rows[range] {
                        let e = &index.entries[i];
                        let busy = in_flight.contains(&e.vpk_path);
                        let extracted = extracted_file(&root, e).is_some();
                        let owner = (!e.owner.is_empty() && self.game_catalog.owner.is_none()).then(|| self.owner_label(&e.owner));
                        let payload = if e.group.is_vfx() {
                            LibPayload::GameVfx(e.vpk_path.clone())
                        } else {
                            LibPayload::GameModel(e.vpk_path.clone())
                        };
                        let mut add_clicked = false;
                        let row = ui_kit::list_row(ui, ("gc_row", &e.vpk_path), false, |ui, hovered| {
                            if busy {
                                ui.add_sized([size::CONTROL_SM, size::CONTROL_SM], egui::Spinner::new().size(size::ICON));
                            } else {
                                let icon = if e.group.is_vfx() { Icon::AutoAwesome } else { Icon::ViewInAr };
                                ui.add(icons::image(ui.ctx(), icon, size::ICON, theme::TEXT_MUTED()));
                            }
                            super::viewer_ui::row_split(
                                ui,
                                |ui| {
                                    ui.dnd_drag_source(egui::Id::new(("gc_drag", &e.vpk_path)), payload, |ui| {
                                        super::viewer_ui::trunc(ui, e.name.as_str());
                                    });
                                    if let Some(o) = owner {
                                        super::viewer_ui::trunc(ui, theme::caption(o));
                                    }
                                },
                                |ui| {
                                    if hovered && !busy && ui_kit::icon_button_sm(ui, Icon::Add, &add_tip).clicked() {
                                        add_clicked = true;
                                    }
                                    if extracted {
                                        ui.add(icons::image(ui.ctx(), Icon::CheckCircle, size::ICON, theme::SUCCESS()))
                                            .on_hover_text(&extracted_tip);
                                    }
                                },
                            );
                        });
                        if add_clicked || row.double_clicked() {
                            add = Some(e.vpk_path.clone());
                        }
                        row.on_hover_text(format!("{}\n{}", e.vpk_path, row_tip));
                    }
                });
        }
        if let Some(v) = add {
            self.place_game_asset(&v, None);
        }
        if !self.game_catalog.pending.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }
}

/// Extract one model / VFX with the project's scripts (worker thread).
fn extract_game_asset(root: &Path, asset: &GameAsset) -> Result<Ready, String> {
    let (script, mut cmd) = if asset.group.is_vfx() {
        (root.join("scripts/extract/parse_vpcf.py"), python_command())
    } else {
        (root.join("scripts/extract/extract_vpk.py"), python_command())
    };
    cmd.arg(&script).arg("extract").arg(&asset.vpk_path);
    if !asset.group.is_vfx() && asset.group != GameGroup::Characters {
        cmd.arg("--no-animations");
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.trim().lines().last().unwrap_or("extraction failed").to_string());
    }
    if asset.group.is_vfx() {
        let json = text.lines().find_map(|l| l.strip_prefix("PARTICLE_JSON:")).ok_or("No PARTICLE_JSON returned")?;
        let val: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let stem = Path::new(&asset.vpk_path).file_stem().and_then(|s| s.to_str()).unwrap_or("particle");
        let dir = root.join("assets/particles").join(sanitize_snake(stem));
        Ok(Ready::Vfx(LocalParticleAsset::parse_from_json(&val, "vpk_particle", dir)))
    } else {
        let glb = text.lines().find_map(|l| l.strip_prefix("GLB_OK:")).ok_or("No GLB returned")?;
        Ok(Ready::Glb(PathBuf::from(glb.trim())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_models() {
        let a = classify("models/props_street/bench_01.vmdl_c").unwrap();
        assert_eq!((a.group, a.owner.as_str(), a.name.as_str()), (GameGroup::Props, "props_street", "Bench 01"));
        let a = classify("models/architecture/arch_factory/wall_a.vmdl_c").unwrap();
        assert_eq!((a.group, a.owner.as_str()), (GameGroup::Architecture, "arch_factory"));
        let a = classify("models/heroes_wip/geist/geist.vmdl_c").unwrap();
        assert_eq!((a.group, a.owner.as_str()), (GameGroup::Characters, "geist"));
        let a = classify("models/npc_units/troopers/amber_trooper_01/amber_trooper_01.vmdl_c").unwrap();
        assert_eq!((a.group, a.owner.as_str()), (GameGroup::Characters, "npc_units"));
        assert_eq!(classify("models/props_gameplay/x.vmdl_c").unwrap().group, GameGroup::Gameplay);
        assert_eq!(classify("models/foliage/tree.vmdl_c").unwrap().group, GameGroup::Nature);
        assert_eq!(classify("models/null.vmdl_c").unwrap().group, GameGroup::Architecture);
        assert!(classify("sounds/a.vsnd_c").is_none());
    }

    #[test]
    fn classify_vfx() {
        let a = classify("particles/abilities/haze/haze_smoke.vpcf_c").unwrap();
        assert_eq!((a.group, a.owner.as_str()), (GameGroup::Abilities, "haze"));
        assert_eq!(classify("particles/weapon_fx/x/y.vpcf_c").unwrap().group, GameGroup::Weapons);
        assert_eq!(classify("particles/trooper/t.vpcf_c").unwrap().group, GameGroup::Npc);
        assert_eq!(classify("materials/dev/steam_test.vpcf_c").unwrap().group, GameGroup::OtherVfx);
    }

    #[test]
    fn extracted_paths_follow_the_scripts() {
        let root = Path::new("/nope");
        let a = classify("models/props_street/Bench-01.vmdl_c").unwrap();
        assert_eq!(extracted_file(root, &a), None);
        // Every tab's groups are distinct and VFX tabs only hold VFX.
        assert!(tab_groups(LibCat::Vfx).iter().all(|g| g.is_vfx()));
        assert!(tab_groups(LibCat::Props).iter().all(|g| !g.is_vfx()));
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;

    /// Needs the cloned VPK: `cargo test real_game_index -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_game_index() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let list = load_index(root, &root.join("tools/source2viewer/Source2Viewer-CLI")).unwrap();
        let idx = GameIndex::build(&list);
        for (g, n) in &idx.counts {
            let owners = idx.owners.get(g).map(|o| o.len()).unwrap_or(0);
            eprintln!("{g:?}: {n} ({owners} sub-folders)");
        }
        assert!(idx.entries.len() > 20_000);
    }
}
