//! Editor page (Source Filmmaker style layout): a full-height tool rail on the
//! far left, the resizable / foldable tool panel next to it, the viewport in
//! the centre and the resizable timeline under the viewport. Also the single
//! entry point for every `EditorAction` (panels, timeline and menu bar).

use crate::*;

/// Data the Editor page needs from the frame snapshot.
pub(crate) struct EditorPageInputs<'a> {
    pub(crate) local_glbs: &'a [PathBuf],
    pub(crate) local_maps: &'a [PathBuf],
    pub(crate) scenes: &'a [PathBuf],
    pub(crate) vp_anims: &'a [(String, f32)],
    pub(crate) bone_names: &'a [String],
    pub(crate) local_particles: &'a [LocalParticleAsset],
    pub(crate) vpk_particles: &'a [String],
    pub(crate) busy: bool,
}

/// Flush panel surface with a hairline border (rail and timeline).
fn bordered_panel(margin: egui::Margin) -> egui::Frame {
    theme::panel_frame()
        .inner_margin(margin)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
}

impl StudioApp {
    pub(crate) fn draw_editor_page(&mut self, ui: &mut egui::Ui, inp: EditorPageInputs<'_>) {
        let (char_base_center, part_groups, scene_materials, limb_poses) = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|r| (r.character_center(), r.scene_part_groups(), r.active_channel_materials(), r.active_limb_poses()))
            .unwrap_or_else(|| (glam::Vec3::new(0.0, 1.0, 0.0), Vec::new(), Vec::new(), Vec::new()));

        let active_id = self.editor.channels.get(self.editor.active_channel).map(|c| c.id);
        let cloth_joints = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .and_then(|r| active_id.map(|id| r.channel_cloth_joint_count(id)));
        let mut actions: Vec<EditorAction> = Vec::new();
        editor::handle_rail_shortcuts(ui.ctx(), &mut self.editor);
        editor::bone_pose::handle_viewport_tool_shortcuts(ui.ctx(), &mut self.editor);

        // 1. Tool rail — full height, far left.
        egui::SidePanel::left("ed_tool_rail")
            .exact_width(editor::RAIL_W)
            .resizable(false)
            .frame(bordered_panel(egui::Margin::symmetric(0.0, theme::space::XS)))
            .show_inside(ui, |ui| {
                actions.push(editor::draw_tool_rail(
                    ui,
                    &mut self.editor,
                    &self.i18n,
                    self.selected_scene.is_some(),
                    inp.busy,
                ));
            });

        // A clip preview only lives while its list is on screen.
        if !(self.editor.tool_panel_open && self.editor.sub_tab == editor::EditorSubTab::Animations) {
            self.editor.preview_anim = None;
        }

        // 2. Tool panel — full height, resizable, foldable.
        if self.editor.tool_panel_open {
            ui_kit::side_panel("ed_tool_panel", egui::panel::Side::Left)
                .show_inside(ui, |ui| {
                    editor::draw_tool_panel_header(ui, &mut self.editor, &self.i18n);
                    if self.editor.sub_tab == editor::EditorSubTab::Library {
                        self.draw_editor_library(ui, inp.local_glbs, inp.local_maps, inp.local_particles);
                    } else if self.editor.sub_tab == editor::EditorSubTab::Audio {
                        self.draw_editor_audio_panel(ui);
                    } else {
                        let mut vp_guard = self.viewport_settings.lock().unwrap();
                        actions.push(draw_editor_tool_panel(
                            ui,
                            &mut self.editor,
                            &mut vp_guard,
                            char_base_center,
                            &self.i18n,
                            inp.local_glbs,
                            inp.local_maps,
                            &self.bg_builder.saved,
                            inp.scenes,
                            &mut self.preview_glb,
                            &mut self.import_source_glb,
                            &mut self.selected_scene,
                            inp.vp_anims,
                            inp.bone_names,
                            &part_groups,
                            &scene_materials,
                            inp.local_particles,
                            inp.vpk_particles,
                            self.render_fps,
                            inp.busy,
                            &limb_poses,
                            cloth_joints,
                        ));
                    }
                });
        }

        // 3. Timeline — under the viewport, drag its top edge to resize.
        if self.editor.show_timeline {
            use theme::size::{ROW, THUMB, TOOLBAR};
            let avail_h = ui.available_height();
            let vp_particles = self.viewport_settings.lock().unwrap().particles.clone();
            // Default: toolbar + ~6 track rows, at most ~a third of the page.
            let min_h = TOOLBAR + ROW * 3.0;
            let default_h = (avail_h * 0.36).clamp(TOOLBAR + ROW * 6.0, TOOLBAR + ROW * 12.0);
            egui::TopBottomPanel::bottom("ed_timeline_panel")
                .resizable(true)
                .default_height(default_h)
                .height_range(min_h..=(avail_h - THUMB * 1.5).max(min_h + ROW))
                .frame(bordered_panel(egui::Margin::symmetric(theme::space::SM, theme::space::XS)))
                .show_inside(ui, |ui| {
                    actions.push(draw_editor_bottom_panel(
                        ui,
                        &mut self.editor,
                        &vp_particles,
                        &self.i18n,
                        self.render_fps,
                    ));
                });
        }

        // 4. Viewport — everything that is left.
        egui::CentralPanel::default()
            .frame(ui_kit::central_frame(theme::space::XS))
            .show_inside(ui, |ui| {
                self.draw_viewport_panel(ui, inp.busy, true);
            });

        self.apply_library_drop();
        for a in actions {
            self.handle_editor_action(a);
        }
    }

    /// Run one Editor action (from the tool panel, timeline, rail or menu bar).
    pub(crate) fn handle_editor_action(&mut self, action: EditorAction) {
        match action {
            EditorAction::None => {}
            EditorAction::LoadGlb(glb) => {
                self.editor.clips.clear();
                self.editor.selected_clip_idx = None;
                if viewport3d::is_hideout_map(&glb) {
                    self.editor.char_pos = editor::EditorState::LOBBY_NATIVE;
                    self.editor.char_rot_deg = [0.0, 0.0, 0.0];
                    self.editor.char_scale = 1.0;
                    let mut vp = self.viewport_settings.lock().unwrap();
                    viewport3d::frame_camera_on_lobby_origin(&mut vp);
                }
                self.editor.set_active_model(Some(glb));
                self.sync_editor_channel_pool();
            }
            EditorAction::SwapModel(glb) => {
                self.editor.set_active_model(Some(glb));
                self.sync_editor_channel_pool();
            }
            EditorAction::ImportCustomAnim => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Animations", &["sofanim.json", "json", "bvh", "glb", "gltf", "fbx", "blend"])
                    .pick_file()
                {
                    self.import_custom_animation_file(file);
                }
            }
            EditorAction::ImportLocalGlb(glb) => {
                self.request_viewport_merge_anims(glb.clone());
                if let Some(sc) = self.selected_scene.clone() {
                    self.import_anims_into_blend(sc, glb);
                }
            }
            EditorAction::SetBackground(kind, path) => {
                self.set_editor_background(kind, path);
            }
            EditorAction::LoadVpkParticleList => {
                self.load_vpk_particles();
            }
            EditorAction::ExtractVpkParticle(vpcf_path) => {
                self.extract_vpk_particle(vpcf_path);
            }
            EditorAction::ImportCustomVfx => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("VFX Sprites & Particle JSON", &["png", "webp", "jpg", "jpeg", "tga", "json"])
                    .pick_file()
                {
                    let end_f = self.editor.total_frames.max(60);
                    let pos = [
                        self.editor.char_pos[0],
                        self.editor.char_pos[1] + 1.0,
                        self.editor.char_pos[2],
                    ];
                    let is_json = file
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case("json"))
                        .unwrap_or(false);
                    if is_json {
                        if let Ok(raw) = fs::read_to_string(&file) {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                                let dir = file.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root());
                                let asset = LocalParticleAsset::parse_from_json(&val, "custom_vfx", dir);
                                self.viewport_settings.lock().unwrap().particles.extend(asset.to_emitters(pos, end_f));
                                Self::push_log(&self.state, format!("Added custom VFX '{}'.", asset.name));
                            }
                        }
                    } else {
                        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("custom_vfx");
                        let slug = sanitize_snake(stem);
                        let dst_dir = self.root().join("assets/particles").join(&slug);
                        let _ = fs::create_dir_all(&dst_dir);
                        let fname = file.file_name().and_then(|s| s.to_str()).unwrap_or("sprite.png");
                        let dst_png = dst_dir.join(fname);
                        if fs::copy(&file, &dst_png).is_ok() {
                            let meta = serde_json::json!({
                                "name": slug,
                                "max_particles": 40,
                                "color": [1.0, 1.0, 1.0],
                                "radius": 0.24,
                                "additive": true,
                                "rate": 24.0,
                                "lifetime": 1.6,
                                "gravity": -0.25,
                                "sprite_png": dst_png.display().to_string()
                            });
                            let _ = fs::write(
                                dst_dir.join("particle.json"),
                                serde_json::to_string_pretty(&meta).unwrap_or_default(),
                            );
                            let asset = LocalParticleAsset::from_custom_sprite(dst_png);
                            self.viewport_settings.lock().unwrap().particles.extend(asset.to_emitters(pos, end_f));
                            self.refresh_workspace();
                            Self::push_log(&self.state, format!("Imported custom VFX sprite '{}' into assets/particles/{}.", fname, slug));
                        }
                    }
                }
            }
            EditorAction::BakeAndOpenBlender => {
                if let Some(sc) = self.selected_scene.clone() {
                    self.bake_editor_to_blend(sc, true, false);
                }
            }
            EditorAction::BakeAndRenderMp4 => {
                if let Some(sc) = self.selected_scene.clone() {
                    self.bake_editor_to_blend(sc, false, true);
                }
            }
            EditorAction::SwitchChannel(idx) => {
                // Instant switch: ZERO viewport reload, ZERO camera reset!
                self.editor.switch_channel(idx);
                self.preview_glb = self.editor.active_model_glb.clone();
            }
            EditorAction::FocusChannel(idx) => {
                self.editor.switch_channel(idx);
                self.preview_glb = self.editor.active_model_glb.clone();
                self.focus_camera_on_channel(idx);
            }
            EditorAction::PlaceActiveAtCamera => {
                self.place_active_model_at_camera();
            }
            EditorAction::AddChannel => {
                self.editor.add_channel();
                self.sync_editor_channel_pool();
            }
            EditorAction::RemoveChannel(idx) => {
                self.editor.remove_channel(idx);
                self.sync_editor_channel_pool();
            }
            EditorAction::ResetMapLights => {
                if let Some(map) = self.editor.bg_path.clone() {
                    self.pending_map_setup = Some(map);
                    self.poll_map_auto_setup();
                }
            }
            EditorAction::ApplySavedBackground(bg) => {
                self.apply_saved_background_to_editor(&bg);
            }
            EditorAction::DropSound(drop, frame, lane) => {
                self.drop_sound_on_timeline(drop, frame, lane);
            }
            EditorAction::RestartCloth => {
                if let Some(mut r) = self.viewport_renderer.as_ref().and_then(|r| r.lock().ok()) {
                    r.reset_cloth();
                }
            }
            EditorAction::SaveClothDefault => {
                if let Some(ch) = self.editor.channels.get(self.editor.active_channel) {
                    if let Some(glb) = ch.glb.as_deref() {
                        match crate::viewport3d::cloth_sim::save_profile(glb, &ch.cloth) {
                            Ok(p) => Self::push_log(&self.state, format!("Cloth default saved: {}", p.display())),
                            Err(e) => Self::push_log(&self.state, e),
                        }
                    }
                }
            }
            EditorAction::PlaceInLobby(env_origin) => {
                self.editor.env_pos = env_origin;
                let mut vp = self.viewport_settings.lock().unwrap();
                vp.env_pos = env_origin;
                viewport3d::frame_camera_on_lobby_origin(&mut vp);
            }
        }
    }
}
