//! Characters library → "Skin from Blender…": turn a .blend made from a hero's
//! game model (Source2Viewer's Blender import) into a game-ready mod VPK
//! (`modding::blend_skin`), then import that VPK as a skin so it shows in the
//! studio exactly as the game will load it.

use std::collections::HashSet;

use crate::modding::blend_skin::{self, BlendSkinJob};
use crate::modding::mod_export::mod_slug;
use crate::theme::{size, space};
use crate::ui_kit::{self, Tone};
use crate::*;

#[derive(Clone, Debug)]
pub(crate) struct BlendObjectInfo {
    pub(crate) name: String,
    pub(crate) armature: Option<String>,
    pub(crate) materials: Vec<String>,
    pub(crate) vertices: u64,
    pub(crate) hidden: bool,
    /// Horizontal distance of the bounds centre from the origin, metres.
    pub(crate) offset: f32,
}

#[derive(Default)]
pub(crate) struct BlendSkinUi {
    pub(crate) open: bool,
    pub(crate) blend: Option<PathBuf>,
    pub(crate) name: String,
    pub(crate) objects: Arc<Mutex<Option<Result<Vec<BlendObjectInfo>, String>>>>,
    pub(crate) selected: HashSet<String>,
    selection_ready: bool,
    pub(crate) last: Arc<Mutex<Option<Result<String, String>>>>,
    /// Built VPK waiting to be imported as a skin `(vpk, skin name)`.
    pending_import: Arc<Mutex<Option<(PathBuf, String)>>>,
}

fn parse_objects(path: &Path) -> Result<Vec<BlendObjectInfo>, String> {
    let v: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for o in v.get("objects").and_then(|o| o.as_array()).into_iter().flatten() {
        let b = |i: usize, k: usize| o["bounds"][i][k].as_f64().unwrap_or(0.0) as f32;
        let (cx, cy) = ((b(0, 0) + b(1, 0)) * 0.5, (b(0, 1) + b(1, 1)) * 0.5);
        out.push(BlendObjectInfo {
            name: o["name"].as_str().unwrap_or("").to_string(),
            armature: o["armature"].as_str().map(String::from),
            materials: o["materials"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(String::from)).collect(),
            vertices: o["vertices"].as_u64().unwrap_or(0),
            hidden: o["hidden"].as_bool().unwrap_or(false),
            offset: (cx * cx + cy * cy).sqrt(),
        });
    }
    Ok(out)
}

impl BlendObjectInfo {
    /// Default choice: visible meshes deformed by an armature, standing at the
    /// origin (work copies moved aside in the .blend are left out).
    fn default_selected(&self) -> bool {
        self.armature.is_some() && !self.hidden && self.offset < 1.5
    }
}

impl StudioApp {
    pub(crate) fn draw_blend_skin_button(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.state.lock().map(|g| g.busy).unwrap_or(false);
        let btn = ui_kit::Btn::secondary(self.i18n.t("blend_skin"))
            .icon(Icon::Share)
            .size(ui_kit::BtnSize::Sm)
            .tooltip(self.i18n.t("blend_skin_hint"));
        let resp = ui.add_enabled(!busy, btn);
        if resp.clicked() && self.require_blender() {
            if let Some(file) = rfd::FileDialog::new().add_filter("Blender", &["blend"]).pick_file() {
                self.open_blend_skin(file);
            }
        }
        self.draw_blend_skin_window(&ctx);
    }

    fn open_blend_skin(&mut self, blend: PathBuf) {
        let root = self.root();
        let blender_status = check_tool_status(&self.cfg.blender, &root);
        let ui = &mut self.blend_skin;
        ui.name = blend.file_stem().and_then(|s| s.to_str()).unwrap_or("skin").to_string();
        ui.blend = Some(blend.clone());
        ui.open = true;
        ui.selected.clear();
        ui.selection_ready = false;
        if let Ok(mut l) = ui.last.lock() {
            *l = None;
        }
        if let Ok(mut o) = ui.objects.lock() {
            *o = None;
        }
        let blender = match blender_status {
            ToolStatus::Ready(p) => p,
            other => {
                *ui.objects.lock().unwrap() = Some(Err(format!("Blender not found: {}", other.display_path())));
                return;
            }
        };
        let objects = Arc::clone(&ui.objects);
        thread::spawn(move || {
            let res = (|| {
                let work = root.join("assets").join("_raw").join("_blendlist");
                let _ = fs::remove_dir_all(&work);
                fs::create_dir_all(work.join("in")).map_err(|e| e.to_string())?;
                let copy = work.join("in").join(blend.file_name().ok_or("bad path")?);
                fs::copy(&blend, &copy).map_err(|e| format!("{}: {e}", blend.display()))?;
                let out = Command::new(&blender)
                    .args(["--background", "--disable-autoexec", "--factory-startup"])
                    .arg(&copy)
                    .arg("--python")
                    .arg(root.join("scripts/blender/export_mod_mesh.py"))
                    .arg("--")
                    .arg("--out")
                    .arg(&work)
                    .arg("--list")
                    .output()
                    .map_err(|e| format!("Blender: {e}"))?;
                if !String::from_utf8_lossy(&out.stdout).contains("EXPORT_OK:list") {
                    let err = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("Blender could not read the file: {}", err.lines().last().unwrap_or("")));
                }
                let list = parse_objects(&work.join("objects.json"));
                let _ = fs::remove_dir_all(&work);
                list
            })();
            *objects.lock().unwrap() = Some(res);
        });
    }

    fn draw_blend_skin_window(&mut self, ctx: &egui::Context) {
        // A finished build: import the VPK as a skin once the worker is free.
        let pending = self.blend_skin.pending_import.lock().ok().and_then(|mut p| {
            let busy = self.state.lock().map(|g| g.busy).unwrap_or(true);
            if busy { None } else { p.take() }
        });
        if let Some((vpk, name)) = pending {
            self.run_skin_import_named(vpk, Some(name));
        }
        if !self.blend_skin.open {
            return;
        }
        let mut open = true;
        let busy = self.state.lock().map(|g| g.busy).unwrap_or(false);
        let title = self.i18n.t("blend_skin_title");
        let width = size::INPUT_W_WIDE + space::XXL * 2.0;
        ui_kit::sheet(ctx, "blend_skin", &title, &mut open, width, |ui| {
            if let Some(b) = &self.blend_skin.blend {
                ui.add(egui::Label::new(theme::mono(b.display().to_string())).truncate());
                ui.add_space(space::SM);
            }
            let objects = self.blend_skin.objects.lock().ok().and_then(|o| o.clone());
            match objects {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(self.i18n.t("blend_skin_reading"));
                    });
                }
                Some(Err(e)) => {
                    ui_kit::callout(ui, Tone::Danger, Icon::Error, e);
                }
                Some(Ok(list)) => {
                    if !self.blend_skin.selection_ready {
                        self.blend_skin.selected = list.iter().filter(|o| o.default_selected()).map(|o| o.name.clone()).collect();
                        self.blend_skin.selection_ready = true;
                    }
                    ui_kit::hint(ui, self.i18n.t("blend_skin_pick"));
                    ui.add_space(space::XS);
                    egui::ScrollArea::vertical().max_height(size::SIDE_PANEL_NARROW).show(ui, |ui| {
                        for o in list.iter().filter(|o| o.armature.is_some()) {
                            let mut on = self.blend_skin.selected.contains(&o.name);
                            let mut details = vec![self.i18n.tf("blend_skin_verts", "count", o.vertices), o.materials.join(", ")];
                            if o.hidden {
                                details.push(self.i18n.t("blend_skin_hidden"));
                            }
                            if o.offset >= 1.5 {
                                details.push(self.i18n.tf("blend_skin_away", "dist", format!("{:.1}", o.offset)));
                            }
                            let details = details.join("  ·  ");
                            let mut flipped = false;
                            let row = ui_kit::list_row_h(ui, ("blend_obj", &o.name), on, size::ROW + space::MD, |ui, _| {
                                flipped = ui_kit::toggle(ui, &mut on).changed();
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.add(egui::Label::new(theme::strong(&o.name)).truncate());
                                    ui.add(egui::Label::new(theme::caption(details.clone())).truncate());
                                });
                            });
                            if row.clicked() && !flipped {
                                on = !on;
                                flipped = true;
                            }
                            if flipped {
                                if on {
                                    self.blend_skin.selected.insert(o.name.clone());
                                } else {
                                    self.blend_skin.selected.remove(&o.name);
                                }
                            }
                        }
                        let loose = list.iter().filter(|o| o.armature.is_none()).count();
                        if loose > 0 {
                            ui.add_space(space::XS);
                            ui_kit::hint(ui, self.i18n.tf("blend_skin_loose", "count", loose));
                        }
                    });
                    ui.add_space(space::MD);
                    ui_kit::property_row(ui, &self.i18n.t("mod_name"), |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.blend_skin.name).desired_width(ui.available_width()));
                    });
                    ui_kit::hint(
                        ui,
                        self.i18n.tf("mod_output", "path", format!("renders/mods/{}/pak01_dir.vpk", mod_slug(&self.blend_skin.name))),
                    );
                    ui.add_space(space::SM);
                    let can = !busy && !self.blend_skin.selected.is_empty();
                    let build = ui_kit::Btn::primary(self.i18n.t("blend_skin_build")).icon(Icon::Build).fill_width();
                    if ui.add_enabled(can, build).clicked() {
                        self.run_blend_skin();
                    }
                }
            }
            match self.blend_skin.last.lock().ok().and_then(|g| g.clone()) {
                Some(Ok(msg)) => {
                    ui.add_space(space::SM);
                    ui_kit::callout(ui, Tone::Success, Icon::CheckCircle, msg);
                }
                Some(Err(e)) => {
                    ui.add_space(space::SM);
                    ui_kit::callout(ui, Tone::Danger, Icon::Error, e);
                }
                None => {}
            }
        });
        self.blend_skin.open = open;
    }

    fn run_blend_skin(&self) {
        let root = self.root();
        let (Some(blend), ToolStatus::Ready(cli), ToolStatus::Ready(blender)) = (
            self.blend_skin.blend.clone(),
            check_tool_status(&self.cfg.source2viewer_cli, &root),
            check_tool_status(&self.cfg.blender, &root),
        ) else {
            *self.blend_skin.last.lock().unwrap() = Some(Err("Source2Viewer-CLI and Blender are both needed.".into()));
            return;
        };
        let mut objects: Vec<String> = self.blend_skin.selected.iter().cloned().collect();
        objects.sort();
        let job = BlendSkinJob { root, cli, blender, blend, name: self.blend_skin.name.clone(), objects, hero_model: None };
        let state = Arc::clone(&self.state);
        let last = Arc::clone(&self.blend_skin.last);
        let pending = Arc::clone(&self.blend_skin.pending_import);
        let label = self.i18n.t("blend_skin_building");
        let done_label = self.i18n.t("blend_skin_done");
        {
            let mut g = state.lock().unwrap();
            if g.busy {
                return;
            }
            g.busy = true;
            g.progress = Some(0.0);
            g.progress_label = label.clone();
            g.status = label.clone();
        }
        *last.lock().unwrap() = None;
        Self::push_log(&state, format!(">> Building skin mod '{}' from {}...", job.name, job.blend.display()));
        thread::spawn(move || {
            let progress = |p: f32, msg: &str| {
                if let Ok(mut g) = state.lock() {
                    g.progress = Some(p);
                    g.progress_label = msg.to_string();
                    g.status = format!("{label} — {msg}");
                }
            };
            let res = blend_skin::build_skin_mod(&job, &progress);
            let mut g = state.lock().unwrap();
            g.busy = false;
            g.progress = None;
            g.progress_label.clear();
            let out = match res {
                Ok(r) => {
                    g.status = format!("Mod ready: {}", r.vpk.display());
                    g.logs.push(format!("MOD_OK: {} (model {}, textures {:?})", r.vpk.display(), r.hero_model, r.textures));
                    for n in &r.notes {
                        g.logs.push(format!("Note: {n}"));
                    }
                    *pending.lock().unwrap() = Some((r.vpk.clone(), r.slug.clone()));
                    Ok(format!("{done_label}\n{}", r.vpk.display()))
                }
                Err(e) => {
                    g.status = format!("Skin build failed: {e}");
                    g.logs.push(format!("ERROR: {e}"));
                    Err(e)
                }
            };
            drop(g);
            *last.lock().unwrap() = Some(out);
        });
    }
}
