//! Composition → Backgrounds: Background Builder workspace.
//!
//! Left: map picker, prop library (drag sources) and saved backgrounds.
//! Center: dedicated 3D viewport (its own renderer, never the Editor's) that
//! accepts dropped props and lets the user select / move them.
//! Right: placed-prop outliner, transform inspector and "Save .glb".

use crate::backgrounds::{self, SavedBackgroundRef};
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Tone};
use crate::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Drag & drop payload carried from the prop library to the viewport.
#[derive(Clone)]
struct PropPayload(PathBuf);

/// Camera matrices matching `render_pass.rs` in multi-channel mode.
pub(crate) fn camera_matrices(vp: &ViewportSettings, aspect: f32) -> (glam::Mat4, glam::Vec3) {
    let target = glam::Vec3::new(0.0, 1.0, 0.0) + glam::Vec3::new(vp.pan_x, vp.pan_y, vp.pan_z);
    let offset = glam::Vec3::new(
        vp.distance * vp.pitch.cos() * vp.yaw.sin(),
        vp.distance * vp.pitch.sin(),
        vp.distance * vp.pitch.cos() * vp.yaw.cos(),
    );
    let cam = target + offset;
    let view = glam::Mat4::look_at_rh(cam, target, glam::Vec3::Y);
    let near = if vp.distance > 40.0 { 0.25 } else { 0.05 };
    let far = (vp.distance * 25.0).max(4000.0).min(100_000.0);
    let proj = glam::Mat4::perspective_rh_gl(vp.fov_deg.clamp(15.0, 110.0).to_radians(), aspect.max(0.1), near, far);
    (proj * view, target)
}

/// Intersect the camera ray through `pos` with the horizontal plane `y = plane_y`.
pub(crate) fn ray_hit_plane(vp: &ViewportSettings, rect: egui::Rect, pos: egui::Pos2, plane_y: f32) -> Option<glam::Vec3> {
    let (vpm, _) = camera_matrices(vp, rect.width() / rect.height().max(1.0));
    let inv = vpm.inverse();
    let nx = (pos.x - rect.left()) / rect.width().max(1.0) * 2.0 - 1.0;
    let ny = 1.0 - (pos.y - rect.top()) / rect.height().max(1.0) * 2.0;
    let p0 = inv.project_point3(glam::Vec3::new(nx, ny, -1.0));
    let p1 = inv.project_point3(glam::Vec3::new(nx, ny, 1.0));
    let dir = (p1 - p0).normalize_or_zero();
    if dir.y.abs() < 1e-5 {
        return None;
    }
    let t = (plane_y - p0.y) / dir.y;
    (t > 0.0).then(|| p0 + dir * t)
}

fn snap_v(v: f32, step: f32) -> f32 {
    if step > 0.0 {
        (v / step).round() * step
    } else {
        v
    }
}

use super::transform_gizmo::{self, Gizmo, Handle as GizmoHandle, Mode as GizmoMode};

impl StudioApp {
    /// Push builder state to its renderer (map, channels, selection).
    fn sync_bg_builder_renderer(&mut self) {
        let b = &mut self.bg_builder;
        {
            let mut vp = self.bg_settings.lock().unwrap();
            vp.use_editor_channels = true;
            vp.bg_kind = if b.map.is_some() { BackgroundKind::Env3D } else { BackgroundKind::None };
            vp.bg_path = b.map.clone();
            vp.env_pos = b.env_pos;
            vp.env_rot_y = b.env_rot_y;
            vp.env_scale = b.env_scale;
            vp.use_bone_overrides = false;
            vp.use_facial_overrides = false;
            vp.playing = false;
            vp.editor_fps = 30.0;
            vp.editor_frame = 1.0;
            vp.active_channel_id = b.selected;
            vp.editor_channels = b
                .props
                .iter()
                .map(|p| viewport3d::ChannelRenderState {
                    id: p.id,
                    name: p.name.clone(),
                    visible: p.visible,
                    pos: p.pos,
                    rot_deg: p.rot_deg,
                    scale: p.scale,
                    anim_name: None,
                    current_time: 0.0,
                    bone_keyframes: HashMap::new(),
                    facial_keyframes: BTreeMap::new(),
                    hidden_parts: BTreeSet::new(),
                    material_overrides: HashMap::new(),
                    tex_overrides: HashMap::new(),
                    selected_bone: None,
                    fx: viewport3d::ModelFx::default(),
                    all_anims: false,
                    ik_keys: Default::default(),
                    cloth: Default::default(),
                })
                .collect();
        }
        if let Some(ref r) = self.bg_renderer {
            if let Ok(mut guard) = r.lock() {
                if b.map_dirty {
                    b.map_dirty = false;
                    let kind = if b.map.is_some() { BackgroundKind::Env3D } else { BackgroundKind::None };
                    guard.request_background(kind, b.map.clone());
                }
                let specs: Vec<(u64, Option<PathBuf>)> =
                    b.props.iter().map(|p| (p.id, Some(p.glb.clone()))).collect();
                guard.sync_editor_channel_models(&specs);
                guard.suppress_channel_autoframe();
            }
        }
    }

    fn set_builder_map(&mut self, map: Option<PathBuf>) {
        let b = &mut self.bg_builder;
        b.map = map.clone();
        b.map_dirty = true;
        b.dirty = true;
        b.env_rot_y = 0.0;
        b.env_scale = 1.0;
        let mut vp = self.bg_settings.lock().unwrap();
        if map.as_deref().map(viewport3d::is_hideout_map).unwrap_or(false) {
            // Same convention as the Editor: the Lobby floor sits at the world origin.
            b.env_pos = viewport3d::hideout_lobby_env_origin(1.0, 0.0);
            viewport3d::frame_camera_on_lobby_origin(&mut vp);
        } else {
            b.env_pos = [0.0; 3];
            vp.pan_x = 0.0;
            vp.pan_y = 0.0;
            vp.pan_z = 0.0;
            vp.distance = 12.0;
            vp.pitch = 0.3;
        }
        b.floor_y = 0.0;
    }

    /// Composition → Backgrounds page.
    pub(crate) fn draw_background_builder(&mut self, ui: &mut egui::Ui, local_glbs: &[PathBuf], local_maps: &[PathBuf]) {
        self.sync_bg_builder_renderer();
        let ctx = ui.ctx().clone();
        let root = self.root();

        ui_kit::side_panel("bgb_left", egui::panel::Side::Left).show_inside(ui, |ui| {
            self.draw_bgb_library(ui, &ctx, local_glbs, local_maps, &root);
        });
        ui_kit::side_panel("bgb_right", egui::panel::Side::Right).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("bgb_right_scroll").auto_shrink([false, false]).show(ui, |ui| {
                self.draw_bgb_inspector(ui, &ctx, &root);
            });
        });
        egui::CentralPanel::default()
            .frame(ui_kit::central_frame(0.0))
            .show_inside(ui, |ui| {
                self.draw_bgb_viewport(ui);
            });
    }

    fn draw_bgb_library(
        &mut self,
        ui: &mut egui::Ui,
        _ctx: &egui::Context,
        local_glbs: &[PathBuf],
        local_maps: &[PathBuf],
        root: &Path,
    ) {
        let mut pick_map: Option<Option<PathBuf>> = None;
        let mut load_saved: Option<PathBuf> = None;
        let mut add_at_center: Option<PathBuf> = None;

        // Saved backgrounds at the bottom; the prop library fills the rest.
        egui::TopBottomPanel::bottom("bgb_saved_panel")
            .frame(egui::Frame::none())
            .resizable(false)
            .show_inside(ui, |ui| {
                let title = self.i18n.t("bgb_saved");
                let mut refresh = false;
                let refresh_tip = self.i18n.t("btn_refresh");
                ui_kit::Section::new("bgb_saved", &title)
                    .icon(Icon::FolderOpen)
                    .subtitle(self.bg_builder.saved.len().to_string())
                    .show_with_actions(
                        ui,
                        |ui| {
                            if ui_kit::icon_button_sm(ui, Icon::Refresh, &refresh_tip).clicked() {
                                refresh = true;
                            }
                        },
                        |ui| {
                            if self.bg_builder.saved.is_empty() {
                                ui_kit::hint(ui, self.i18n.t("bgb_saved_none"));
                                return;
                            }
                            egui::ScrollArea::vertical()
                                .id_salt("bgb_saved_list")
                                .max_height(size::THUMB)
                                .show(ui, |ui| {
                                    for s in &self.bg_builder.saved {
                                        let cur = self.bg_builder.current_file.as_ref() == Some(&s.sofbg);
                                        let row = ui_kit::list_row(ui, ("bgb_saved", &s.sofbg), cur, |ui, _| {
                                            ui.add(icons::image(ui.ctx(), Icon::Landscape, size::ICON, theme::TEXT_MUTED()));
                                            ui.add(egui::Label::new(&s.name).truncate());
                                        });
                                        if row.on_hover_text(self.i18n.t("bgb_saved_load_tip")).clicked() {
                                            load_saved = Some(s.sofbg.clone());
                                        }
                                    }
                                });
                        },
                    );
                if refresh {
                    self.bg_builder.saved = backgrounds::list_saved_backgrounds(root);
                }
            });

        let title = self.i18n.t("bgb_map");
        ui_kit::Section::new("bgb_map", &title).icon(Icon::Public).show(ui, |ui| {
            let cur = self
                .bg_builder
                .map
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| self.i18n.t("bgb_map_none"));
            ui_kit::prop_combo(ui, "bgb_map_combo", &self.i18n.t("bgb_map"), cur, |ui| {
                if ui.selectable_label(self.bg_builder.map.is_none(), self.i18n.t("bgb_map_none")).clicked() {
                    pick_map = Some(None);
                }
                for m in local_maps {
                    let n = m.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if ui.selectable_label(self.bg_builder.map.as_ref() == Some(m), n).clicked() {
                        pick_map = Some(Some(m.clone()));
                    }
                }
            });
            if self.bg_builder.map.is_some() {
                let mut vp = self.bg_settings.lock().unwrap();
                ui_kit::prop_toggle(ui, &self.i18n.t("ed_bg_map_fx"), &mut vp.use_map_lights);
            }
        });

        let q = self.bg_builder.prop_search.to_lowercase();
        let props: Vec<&PathBuf> = local_glbs
            .iter()
            .filter(|p| Self::glb_matches_category(p, LibCategory::Props))
            .filter(|p| q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q))
            .collect();
        let title = self.i18n.t("bgb_props");
        ui_kit::Section::new("bgb_props", &title)
            .icon(Icon::ViewInAr)
            .subtitle(props.len().to_string())
            .show(ui, |ui| {
                ui_kit::hint(ui, self.i18n.t("bgb_props_hint"));
                ui.add_space(space::XS);
                ui_kit::search_field(ui, &mut self.bg_builder.prop_search, &self.i18n.t("bgb_search"));
                ui.add_space(space::XS);
                if props.is_empty() {
                    ui_kit::empty_state(ui, Icon::ViewInAr, &self.i18n.t("bgb_props"), &self.i18n.t("bgb_no_props"));
                    return;
                }
                let drag_tip = self.i18n.t("bgb_drag_tip");
                egui::ScrollArea::vertical()
                    .id_salt("bgb_prop_list")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - space::SM).max(size::THUMB))
                    .show(ui, |ui| {
                        for p in props {
                            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_string();
                            let id = egui::Id::new(("bgb_prop_src", p));
                            let inner = ui.dnd_drag_source(id, PropPayload(p.clone()), |ui| {
                                ui_kit::list_row(ui, ("bgb_prop", p), false, |ui, _| {
                                    ui.add(icons::image(ui.ctx(), Icon::DragIndicator, size::ICON, theme::TEXT_FAINT()));
                                    ui.add(egui::Label::new(&name).truncate());
                                })
                            });
                            if inner.inner.double_clicked() || inner.response.double_clicked() {
                                add_at_center = Some(p.clone());
                            }
                            inner.response.on_hover_text(format!("{}\n{}", p.display(), drag_tip));
                        }
                    });
            });

        if let Some(m) = pick_map {
            self.set_builder_map(m);
        }
        if let Some(path) = load_saved {
            match self.bg_builder.load(root, &path) {
                Ok(()) => {
                    let mut vp = self.bg_settings.lock().unwrap();
                    if self.bg_builder.map.as_deref().map(viewport3d::is_hideout_map).unwrap_or(false) {
                        viewport3d::frame_camera_on_lobby_origin(&mut vp);
                    }
                    drop(vp);
                    Self::push_log(&self.state, format!("Background loaded: {}", path.display()));
                }
                Err(e) => Self::push_log(&self.state, e),
            }
        }
        if let Some(glb) = add_at_center {
            let vp = self.bg_settings.lock().unwrap();
            let (_, target) = camera_matrices(&vp, 16.0 / 9.0);
            drop(vp);
            let y = self.bg_builder.floor_y;
            self.bg_builder.add_prop(glb, [target.x, y, target.z]);
        }
    }

    fn draw_bgb_inspector(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, root: &Path) {
        let i18n = &self.i18n;
        let b = &mut self.bg_builder;
        let mut save_clicked = false;
        let mut send_to_editor = false;

        // ---- placed props
        let title = i18n.t("bgb_outliner");
        ui_kit::Section::new("bgb_outliner", &title)
            .icon(Icon::Layers)
            .subtitle(b.props.len().to_string())
            .show(ui, |ui| {
                if b.props.is_empty() {
                    ui_kit::hint(ui, i18n.t("bgb_empty_hint"));
                    return;
                }
                egui::ScrollArea::vertical().id_salt("bgb_outliner").max_height(size::SIDE_PANEL_MIN).show(ui, |ui| {
                    let mut toggle_vis: Option<u64> = None;
                    let mut select: Option<u64> = None;
                    let hide_tip = i18n.t("bgb_toggle_visible");
                    for p in &b.props {
                        let sel = b.selected == Some(p.id);
                        let row = ui_kit::list_row(ui, ("bgb_prop_row", p.id), sel, |ui, hovered| {
                            ui.add(icons::image(ui.ctx(), Icon::ViewInAr, size::ICON, theme::TEXT_MUTED()));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if hovered || !p.visible {
                                    let vis_icon = if p.visible { Icon::Visibility } else { Icon::VisibilityOff };
                                    if ui_kit::icon_toggle_sm(ui, vis_icon, !p.visible, &hide_tip).clicked() {
                                        toggle_vis = Some(p.id);
                                    }
                                }
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    let text = if p.visible { egui::RichText::new(&p.name).font(theme::font_body()) } else { theme::muted(&p.name) };
                                    ui.add(egui::Label::new(text).truncate());
                                });
                            });
                        });
                        if row.clicked() {
                            select = Some(p.id);
                        }
                    }
                    if let Some(id) = select {
                        b.selected = Some(id);
                    }
                    if let Some(id) = toggle_vis {
                        if let Some(p) = b.props.iter_mut().find(|p| p.id == id) {
                            p.visible = !p.visible;
                            b.dirty = true;
                        }
                    }
                });
            });

        // ---- transform of the selected prop
        let title = i18n.t("bgb_transform");
        ui_kit::Section::new("bgb_transform", &title).icon(Icon::OpenWith).show(ui, |ui| {
            let mut dup = false;
            let mut del = false;
            let snap = b.snap;
            if let Some(p) = b.selected_prop_mut() {
                let before = (p.pos, p.rot_deg, p.scale);
                ui_kit::property_row(ui, &i18n.t("bgb_name"), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(ui.available_width()));
                });
                ui_kit::prop_vec3(ui, &i18n.t("bgb_pos"), &mut p.pos, 0.02);
                ui_kit::prop_vec3_suffix(ui, &i18n.t("bgb_rot"), &mut p.rot_deg, 0.5, "°");
                ui_kit::property_row(ui, &i18n.t("bgb_scale"), |ui| {
                    let w = ui.available_width();
                    ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut p.scale).speed(0.01).range(0.01..=100.0));
                });
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    let dup_btn = ui_kit::Btn::icon_only(ui_kit::Variant::Ghost, Icon::ContentCopy)
                        .size(ui_kit::BtnSize::Sm)
                        .tooltip(i18n.t("bgb_duplicate"))
                        .shortcut("Ctrl+D");
                    if ui.add(dup_btn).clicked() {
                        dup = true;
                    }
                    let del_btn = ui_kit::Btn::icon_only(ui_kit::Variant::Ghost, Icon::Delete)
                        .size(ui_kit::BtnSize::Sm)
                        .tooltip(i18n.t("bgb_delete"))
                        .shortcut("Delete");
                    if ui.add(del_btn).clicked() {
                        del = true;
                    }
                    ui_kit::toolbar_divider(ui);
                    if ui.add(ui_kit::Btn::ghost(i18n.t("bgb_reset_rot")).icon(Icon::RestartAlt).size(ui_kit::BtnSize::Sm)).clicked() {
                        p.rot_deg = [0.0; 3];
                        p.scale = 1.0;
                    }
                    if snap > 0.0 && ui.add(ui_kit::Btn::ghost(i18n.t("bgb_snap_now")).icon(Icon::GridOn).size(ui_kit::BtnSize::Sm)).clicked() {
                        p.pos = [snap_v(p.pos[0], snap), snap_v(p.pos[1], snap), snap_v(p.pos[2], snap)];
                    }
                });
                if before != (p.pos, p.rot_deg, p.scale) {
                    b.dirty = true;
                }
            } else {
                ui_kit::hint(ui, i18n.t("bgb_no_selection"));
            }
            if dup {
                b.duplicate_selected();
            }
            if del {
                b.remove_selected();
            }
        });

        // ---- placement options
        let title = i18n.t("bgb_placement");
        ui_kit::Section::new("bgb_placement", &title).icon(Icon::Tune).show(ui, |ui| {
            ui_kit::property_row(ui, &i18n.t("bgb_floor"), |ui| {
                let w = ui.available_width();
                ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut b.floor_y).speed(0.05).suffix(" m"))
                    .on_hover_text(i18n.t("bgb_floor_tip"));
            });
            ui_kit::property_row(ui, &i18n.t("bgb_snap"), |ui| {
                let w = ui.available_width();
                ui.add_sized([w, size::CONTROL_SM], egui::DragValue::new(&mut b.snap).speed(0.05).range(0.0..=10.0).suffix(" m"))
                    .on_hover_text(i18n.t("bgb_snap_tip"));
            });
        });

        // ---- save
        let title = i18n.t("bgb_save_heading");
        ui_kit::Section::new("bgb_save", &title).icon(Icon::Save).show(ui, |ui| {
            ui_kit::property_row(ui, &i18n.t("bgb_save_name"), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut b.name_input)
                        .hint_text(i18n.t("bgb_save_name_hint"))
                        .desired_width(ui.available_width()),
                );
            });
            if b.dirty {
                ui.horizontal(|ui| {
                    ui_kit::badge(ui, &i18n.t("bgb_unsaved"), Tone::Warning);
                });
            }
            if let Some(ref f) = b.current_file {
                ui.add(egui::Label::new(theme::caption(f.strip_prefix(root).unwrap_or(f).display().to_string())).truncate());
            }
            ui.add_space(space::XS);
            let can_save = b.props.iter().any(|p| p.visible);
            let save = ui_kit::Btn::primary(i18n.t("bgb_save_btn")).icon(Icon::Save).fill_width();
            if ui.add_enabled(can_save, save).on_disabled_hover_text(i18n.t("bgb_save_empty")).clicked() {
                save_clicked = true;
            }
            let send = ui_kit::Btn::secondary(i18n.t("bgb_send_editor"))
                .icon(Icon::Movie)
                .fill_width()
                .tooltip(i18n.t("bgb_send_editor_tip"));
            if ui.add_enabled(can_save, send).clicked() {
                save_clicked = true;
                send_to_editor = true;
            }
            if ui.add(ui_kit::Btn::ghost(i18n.t("bgb_new")).icon(Icon::NoteAdd).fill_width()).clicked() {
                b.clear();
            }
            ui.add_space(space::XS);
            ui_kit::hint(ui, i18n.t("bgb_save_hint"));
        });

        if save_clicked {
            match self.bg_builder.save(root) {
                Ok(path) => {
                    Self::push_log(&self.state, format!("Background saved: {}", path.display()));
                    // Library thumbnail from the builder's current view.
                    if let (Some(dir), Some(ref r)) = (path.parent(), &self.bg_renderer) {
                        if let Ok(mut g) = r.lock() {
                            g.enqueue_capture(viewport3d::CaptureRequest { w: 320, h: 180, out: dir.join("thumb.png") });
                        }
                    }
                    self.library.thumbs.remove(&path);
                    if send_to_editor {
                        if let Some(bg) = self.bg_builder.saved.iter().find(|s| s.sofbg == path).cloned() {
                            self.apply_saved_background_to_editor(&bg);
                            self.page = WorkspacePage::Editor;
                        }
                    }
                }
                Err(e) => Self::push_log(&self.state, format!("Background save failed: {e}")),
            }
        }
    }

    fn draw_bgb_viewport(&mut self, ui: &mut egui::Ui) {
        let gizmos = self
            .bg_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.projected_channel_gizmos())
            .unwrap_or_default();
        let loading = self
            .bg_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| r.loading_channel_names())
            .unwrap_or_default();

        ui_kit::toolbar(ui, |ui| {
            ui.add(icons::image(ui.ctx(), Icon::Landscape, size::ICON, theme::TEXT_MUTED()));
            ui.label(theme::strong(self.i18n.t("bgb_viewport")));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut vp = self.bg_settings.lock().unwrap();
                ui_kit::icon_button_sm(ui, Icon::Keyboard, &self.i18n.t("bgb_vp_hint"));
                ui_kit::toolbar_divider(ui);
                render_mode_menu(ui, "bgb_vp", &mut vp.render_mode, RenderMode::ALL, &self.i18n);
                let grid = ui_kit::Btn::icon_only(ui_kit::Variant::Ghost, Icon::GridOn)
                    .size(ui_kit::BtnSize::Sm)
                    .selected(vp.show_grid)
                    .tooltip(self.i18n.t("vp_grid"));
                if ui.add(grid).clicked() {
                    vp.show_grid = !vp.show_grid;
                }
            });
        });
        {
            let rect = ui.available_rect_before_wrap();
            let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());

            let hit_prop = |pos: egui::Pos2| -> Option<u64> {
                let nx = (pos.x - rect.left()) / rect.width().max(1.0);
                let ny = (pos.y - rect.top()) / rect.height().max(1.0);
                gizmos
                    .iter()
                    .filter(|g| nx >= g.min_x && nx <= g.max_x && ny >= g.min_y && ny <= g.max_y)
                    .min_by(|a, b| {
                        let area = |g: &viewport3d::ProjectedChannelGizmo| (g.max_x - g.min_x) * (g.max_y - g.min_y);
                        area(a).total_cmp(&area(b)).then(a.depth.total_cmp(&b.depth))
                    })
                    .map(|g| g.id)
            };

            // Drop a prop from the library.
            if let Some(payload) = response.dnd_release_payload::<PropPayload>() {
                if let Some(pos) = response.hover_pos().or_else(|| ui.input(|i| i.pointer.latest_pos())) {
                    let vp = self.bg_settings.lock().unwrap();
                    let floor = self.bg_builder.floor_y;
                    let hit = ray_hit_plane(&vp, rect, pos, floor).unwrap_or_else(|| {
                        let (_, t) = camera_matrices(&vp, rect.width() / rect.height().max(1.0));
                        glam::Vec3::new(t.x, floor, t.z)
                    });
                    drop(vp);
                    let s = self.bg_builder.snap;
                    self.bg_builder.add_prop(payload.0.clone(), [snap_v(hit.x, s), hit.y, snap_v(hit.z, s)]);
                }
            }

            // Transform gizmo on the selected prop: arrows move along an axis, rings
            // rotate, the centre circle moves in the camera plane.
            let gizmo = self
                .bg_builder
                .props
                .iter()
                .find(|p| Some(p.id) == self.bg_builder.selected)
                .map(|p| p.pos)
                .and_then(|pos| {
                    let vp = self.bg_settings.lock().unwrap();
                    let (vpm, _) = camera_matrices(&vp, rect.width() / rect.height().max(1.0));
                    Gizmo::new(vpm, rect, glam::Vec3::from(pos), GizmoMode::MoveRotate)
                });
            let gizmo_key = egui::Id::new("bgb_gizmo_drag");
            let mut gizmo_drag: Option<(GizmoHandle, [f32; 3])> = ui.data(|d| d.get_temp(gizmo_key)).flatten();
            if response.drag_started_by(egui::PointerButton::Primary) {
                let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
                let start = self.bg_builder.selected_prop_mut().map(|p| p.pos);
                gizmo_drag = press.and_then(|p| gizmo.as_ref()?.hit(p)).zip(start);
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                gizmo_drag = None;
            }
            if let (Some((handle, mut raw)), Some(g)) = (gizmo_drag, gizmo.as_ref()) {
                if let Some(pos) = response.interact_pointer_pos().filter(|_| response.dragged_by(egui::PointerButton::Primary)) {
                    let prev = pos - response.drag_delta();
                    let s = self.bg_builder.snap;
                    if let Some(p) = self.bg_builder.selected_prop_mut() {
                        if let GizmoHandle::Ring(axis) = handle {
                            p.rot_deg = transform_gizmo::rotate_euler_deg(p.rot_deg, axis, g.drag_rotate(axis, prev, pos));
                        } else {
                            let d = g.drag_move(handle, prev, pos);
                            raw = [raw[0] + d.x, raw[1] + d.y, raw[2] + d.z];
                            p.pos = [snap_v(raw[0], s), snap_v(raw[1], s), snap_v(raw[2], s)];
                        }
                    }
                    self.bg_builder.dirty = true;
                    gizmo_drag = Some((handle, raw));
                }
                ui.ctx().set_cursor_icon(transform_gizmo::cursor_for(handle));
            }
            ui.data_mut(|d| d.insert_temp(gizmo_key, gizmo_drag));
            let gizmo_hover = if gizmo_drag.is_none() {
                response.hover_pos().and_then(|p| gizmo.as_ref()?.hit(p))
            } else {
                None
            };
            if let Some(h) = gizmo_hover {
                ui.ctx().set_cursor_icon(transform_gizmo::cursor_for(h));
            }

            // Selection + move.
            let drag_key = egui::Id::new("bgb_drag_state");
            if response.drag_started_by(egui::PointerButton::Primary) && gizmo_drag.is_none() {
                let grabbed = response.interact_pointer_pos().and_then(&hit_prop);
                if let Some(id) = grabbed {
                    self.bg_builder.selected = Some(id);
                }
                let start = grabbed.and_then(|id| self.bg_builder.props.iter().find(|p| p.id == id)).map(|p| p.pos);
                ui.data_mut(|d| d.insert_temp(drag_key, start));
            }
            let moving: Option<[f32; 3]> = ui.data(|d| d.get_temp(drag_key)).flatten();
            if response.clicked_by(egui::PointerButton::Primary)
                && response.interact_pointer_pos().and_then(|p| gizmo.as_ref()?.hit(p)).is_none()
            {
                self.bg_builder.selected = response.interact_pointer_pos().and_then(&hit_prop);
            }
            if gizmo_drag.is_some() {
                // The gizmo owns this drag.
            } else {
                let mut vp = self.bg_settings.lock().unwrap();
                if let (Some(mut raw), true) = (moving, response.dragged_by(egui::PointerButton::Primary)) {
                    let shift = ui.input(|i| i.modifiers.shift);
                    if let Some(pos) = response.interact_pointer_pos() {
                        let prev = pos - response.drag_delta();
                        if shift {
                            raw[1] -= response.drag_delta().y * 0.0025 * vp.distance.max(0.5);
                        } else if let (Some(a), Some(b)) =
                            (ray_hit_plane(&vp, rect, prev, raw[1]), ray_hit_plane(&vp, rect, pos, raw[1]))
                        {
                            let d = b - a;
                            // Guard against grazing-angle explosions.
                            if d.length() < vp.distance * 2.0 {
                                raw[0] += d.x;
                                raw[2] += d.z;
                            }
                        }
                        ui.data_mut(|d| d.insert_temp(drag_key, Some(raw)));
                        let s = self.bg_builder.snap;
                        if let Some(p) = self.bg_builder.selected_prop_mut() {
                            p.pos = [snap_v(raw[0], s), snap_v(raw[1], s), snap_v(raw[2], s)];
                        }
                        self.bg_builder.dirty = true;
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                } else {
                    handle_orbit_pan_zoom(ui, &response, &mut vp);
                }
            }
            if response.drag_stopped() {
                ui.data_mut(|d| d.insert_temp::<Option<[f32; 3]>>(drag_key, None));
            }

            // Keyboard shortcuts while hovering the viewport.
            if response.hovered() && !ui.ctx().wants_keyboard_input() {
                let (del, dup, rot_l, rot_r, esc, focus) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                        i.modifiers.command && i.key_pressed(egui::Key::D),
                        i.key_pressed(egui::Key::R) && i.modifiers.shift,
                        i.key_pressed(egui::Key::R) && !i.modifiers.shift,
                        i.key_pressed(egui::Key::Escape),
                        i.key_pressed(egui::Key::F),
                    )
                });
                if del {
                    self.bg_builder.remove_selected();
                }
                if dup {
                    self.bg_builder.duplicate_selected();
                }
                if rot_l || rot_r {
                    if let Some(p) = self.bg_builder.selected_prop_mut() {
                        p.rot_deg[1] = (p.rot_deg[1] + if rot_r { 15.0 } else { -15.0 } + 180.0).rem_euclid(360.0) - 180.0;
                        self.bg_builder.dirty = true;
                    }
                }
                if esc {
                    self.bg_builder.selected = None;
                }
                if focus {
                    let sel = self.bg_builder.props.iter().find(|p| Some(p.id) == self.bg_builder.selected).map(|p| p.pos);
                    if let Some(pos) = sel {
                        let mut vp = self.bg_settings.lock().unwrap();
                        vp.pan_x = pos[0];
                        vp.pan_y = pos[1] - 0.5;
                        vp.pan_z = pos[2];
                        vp.distance = vp.distance.min(6.0);
                    }
                }
            }

            if let Some(ref renderer_arc) = self.bg_renderer {
                let renderer = Arc::clone(renderer_arc);
                let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                    let v = info.viewport_in_pixels();
                    if let Ok(mut guard) = renderer.lock() {
                        guard.paint(painter.gl(), [v.left_px, v.from_bottom_px, v.width_px, v.height_px]);
                        guard.drain_one_capture(painter.gl());
                    }
                });
                ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
            }

            let painter = ui.painter_at(rect);
            // Selection bracket around the selected prop.
            if let Some(sel) = self.bg_builder.selected {
                if let Some(g) = gizmos.iter().find(|g| g.id == sel) {
                    let r = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + g.min_x * rect.width(), rect.top() + g.min_y * rect.height()),
                        egui::pos2(rect.left() + g.max_x * rect.width(), rect.top() + g.max_y * rect.height()),
                    );
                    painter.rect_stroke(r, radius::SM, egui::Stroke::new(1.5_f32, theme::ACCENT_AMBER()));
                    painter.text(
                        r.left_top() + egui::vec2(0.0, -space::XXS),
                        egui::Align2::LEFT_BOTTOM,
                        &g.name,
                        crate::theme::font_body(),
                        theme::ACCENT_AMBER(),
                    );
                }
            }
            if let Some(ref g) = gizmo {
                g.paint(&painter, gizmo_hover, gizmo_drag.map(|(h, _)| h));
            }
            // Drop hint while dragging a prop over the viewport.
            if response.dnd_hover_payload::<PropPayload>().is_some() {
                painter.rect_stroke(rect.shrink(space::XXS), radius::MD, egui::Stroke::new(2.0_f32, theme::SUCCESS()));
                if let Some(p) = response.hover_pos() {
                    painter.circle_stroke(p, space::SM, egui::Stroke::new(2.0_f32, theme::SUCCESS()));
                }
            }
            let env_loading = self.bg_settings.lock().unwrap().loading_env.clone();
            let status = if let Some(m) = env_loading {
                Some((Icon::Sync, format!("{} {}…", self.i18n.t("vp_loading"), m.file_name().and_then(|s| s.to_str()).unwrap_or("")), Tone::Warning))
            } else if !loading.is_empty() {
                Some((Icon::Sync, format!("{} {}…", self.i18n.t("vp_loading"), loading.join(", ")), Tone::Warning))
            } else if self.bg_builder.map.is_none() && self.bg_builder.props.is_empty() {
                Some((Icon::Info, self.i18n.t("bgb_empty_hint"), Tone::Neutral))
            } else {
                None
            };
            if let Some((icon, text, tone)) = status {
                ui_kit::overlay_pill(ui, rect.center(), egui::Align2::CENTER_CENTER, Some(icon), &text, tone);
            }
        }
    }

    /// Apply a saved background in the Editor: its map as the 3D environment
    /// and its merged props `.glb` as a channel locked to the map transform.
    pub(crate) fn apply_saved_background_to_editor(&mut self, bg: &SavedBackgroundRef) {
        if let Some(ref map) = bg.map {
            let hideout = viewport3d::is_hideout_map(map);
            self.editor.bg_kind = BackgroundKind::Env3D;
            self.editor.bg_path = Some(map.clone());
            self.editor.env_scale = 1.0;
            self.editor.env_rot_y = 0.0;
            self.editor.env_pos = if hideout { viewport3d::hideout_lobby_env_origin(1.0, 0.0) } else { [0.0; 3] };
            {
                let mut vp = self.viewport_settings.lock().unwrap();
                vp.env_pos = self.editor.env_pos;
                vp.env_rot_y = 0.0;
                vp.env_scale = 1.0;
                vp.use_map_lights = true;
                if hideout {
                    viewport3d::frame_camera_on_lobby_origin(&mut vp);
                }
            }
            if self.page == WorkspacePage::Editor || self.page == WorkspacePage::Color {
                self.pending_editor_bg = None;
                self.request_viewport_background(BackgroundKind::Env3D, Some(map.clone()));
            } else {
                // Loaded when the Editor is entered (same as the startup autosave).
                self.pending_editor_bg = Some((BackgroundKind::Env3D, Some(map.clone())));
            }
        }
        self.editor.set_background_props_layer(&bg.name, bg.glb.clone());
        self.sync_editor_channel_pool();
        if let Some(ref map) = bg.map {
            self.begin_map_auto_setup(map);
        }
        Self::push_log(&self.state, format!("Editor background set to '{}'.", bg.name));
    }
}
