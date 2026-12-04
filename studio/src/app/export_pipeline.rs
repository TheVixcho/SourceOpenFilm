//! Export workspace UI, asynchronous OpenGL frame-to-PNG/JPG/ffmpeg video capture queue,
//! and `.sofedit.json` Editor project save, load, and crash-safe autosave.

use crate::*;

impl StudioApp {
    /// Export page: choose format (PNG/JPG frame, or video) and which layers to
    /// include, then export the current project.
    pub(crate) fn draw_export_page(&mut self, ui: &mut egui::Ui, busy: bool) {
        theme::card_frame().show(ui, |ui| {
            ui.heading(self.i18n.t("export_heading"));
            ui.label(
                egui::RichText::new(self.i18n.t("export_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            ui.separator();

            // --- Export source: current Editor state, or a saved project ---
            ui.strong(egui::RichText::new(self.i18n.t("export_source")).color(theme::ACCENT_AMBER()));
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.export.source,
                    ExportSource::CurrentEditor,
                    self.i18n.t("export_source_editor"),
                );
                ui.selectable_value(
                    &mut self.export.source,
                    ExportSource::SavedProject,
                    self.i18n.t("export_source_saved"),
                );
            });

            if self.export.source == ExportSource::SavedProject {
                // List saved .sofedit.json projects.
                let proj_dir = self.root().join("scenes/editor_projects");
                let mut projects: Vec<PathBuf> = Vec::new();
                if let Ok(entries) = fs::read_dir(&proj_dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if p.extension().and_then(|s| s.to_str()) == Some("json") {
                            projects.push(p);
                        }
                    }
                }
                projects.sort();
                projects.reverse();

                ui.horizontal(|ui| {
                    ui.label(self.i18n.t("export_project_file"));
                    let cur = self
                        .export
                        .project_path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .unwrap_or("...")
                        .to_string();
                    egui::ComboBox::from_id_salt("export_project_combo")
                        .width(320.0)
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for p in &projects {
                                let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                ui.selectable_value(&mut self.export.project_path, Some(p.clone()), n);
                            }
                        });
                    if ui.button(self.i18n.t("export_project_browse")).clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .set_directory(if proj_dir.is_dir() { proj_dir.clone() } else { self.root() })
                            .add_filter("SourceOpenFilm Project", &["json"])
                            .pick_file()
                        {
                            self.export.project_path = Some(f);
                        }
                    }
                });
                if projects.is_empty() && self.export.project_path.is_none() {
                    ui.label(
                        egui::RichText::new(self.i18n.t("export_no_projects"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }
            }

            ui.add_space(6.0);

            // --- Format ---
            ui.strong(egui::RichText::new(self.i18n.t("export_format")).color(theme::ACCENT_AMBER()));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.export.format, ExportFormat::Png, self.i18n.t("export_fmt_png"));
                ui.selectable_value(&mut self.export.format, ExportFormat::Jpg, self.i18n.t("export_fmt_jpg"));
                ui.selectable_value(&mut self.export.format, ExportFormat::Video, self.i18n.t("export_fmt_video"));
            });

            match self.export.format {
                ExportFormat::Png => {
                    ui.label(
                        egui::RichText::new(self.i18n.t("export_png_note"))
                            .small()
                            .color(theme::TEXT_MUTED()),
                    );
                }
                ExportFormat::Jpg => {
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("export_jpg_quality"));
                        ui.add(egui::Slider::new(&mut self.export.jpg_quality, 60..=100).suffix("%"));
                    });
                }
                ExportFormat::Video => {
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("export_video_container"));
                        ui.selectable_value(&mut self.export.video_kind, ExportVideoKind::Mp4, "MP4");
                        ui.selectable_value(&mut self.export.video_kind, ExportVideoKind::Mov, "MOV");
                        ui.selectable_value(&mut self.export.video_kind, ExportVideoKind::Webm, "WebM");
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t("render_fps"));
                        for fps in [24u32, 30, 60] {
                            ui.selectable_value(&mut self.render_fps, fps, format!("{}", fps));
                        }
                    });
                }
            }

            // For single-frame exports, show which frame will be captured.
            if matches!(self.export.format, ExportFormat::Png | ExportFormat::Jpg) {
                let f = self.editor.current_frame.round() as i32;
                ui.label(
                    egui::RichText::new(self.i18n.tf("export_frame_note", "frame", f))
                        .small()
                        .color(theme::TEXT_MUTED()),
                );
            }

            ui.add_space(8.0);

            // --- Layers ---
            ui.strong(egui::RichText::new(self.i18n.t("export_layers")).color(theme::ACCENT_AMBER()));
            ui.label(
                egui::RichText::new(self.i18n.t("export_layers_hint"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );
            let l = &mut self.export.layers;
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut l.background, self.i18n.t("export_layer_background"));
                ui.checkbox(&mut l.custom_lights, self.i18n.t("export_layer_lights"));
                ui.checkbox(&mut l.particles, self.i18n.t("export_layer_particles"));
                ui.checkbox(&mut l.camera_keyframes, self.i18n.t("export_layer_camera"));
                ui.checkbox(&mut l.post_fx, self.i18n.t("export_layer_postfx"));
                ui.checkbox(&mut l.color_grade, self.i18n.t("export_layer_color"));
            });
            // The character itself is always part of the export.
            ui.label(
                egui::RichText::new(self.i18n.t("export_layer_character_note"))
                    .small()
                    .color(theme::TEXT_MUTED()),
            );

            ui.add_space(10.0);
            // A model must be loaded in the Editor to capture frames.
            let has_model = self.preview_glb.is_some();
            let project_ready = self.export.source == ExportSource::SavedProject
                && self.export.project_path.is_some();
            let can_export = has_model || project_ready;

            if !can_export {
                let msg = if self.export.source == ExportSource::SavedProject {
                    self.i18n.t("export_pick_project")
                } else {
                    self.i18n.t("export_no_model")
                };
                ui.colored_label(theme::ACCENT_AMBER(), msg);
            } else if ui
                .add_enabled(!busy, theme::accent_button(&self.i18n.t("export_btn")))
                .clicked()
            {
                // When exporting a saved project, load it into memory first so
                // the capture reflects exactly the saved work.
                let mut ok = true;
                if self.export.source == ExportSource::SavedProject {
                    if let Some(proj) = self.export.project_path.clone() {
                        ok = self.load_editor_project_from_path(&proj);
                    } else {
                        ok = false;
                    }
                }
                if ok {
                    self.run_export();
                }
            }

            // While an export job is active: show progress and run a hidden GL
            // paint callback that drains one captured frame per repaint.
            if let Some(job) = self.export_job.as_ref() {
                let total = job.frames.len().max(1);
                let done = job.next;
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(self.i18n.tf("export_progress", "frame", format!("{done}/{total}")));
                });
                if let Some(ref renderer_arc) = self.viewport_renderer {
                    let renderer = Arc::clone(renderer_arc);
                    // A 1x1 offscreen paint callback: only drains a capture.
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 1.0), egui::Sense::hover());
                    let cb = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                        if let Ok(mut guard) = renderer.lock() {
                            guard.drain_one_capture(painter.gl());
                        }
                    });
                    ui.painter().add(egui::PaintCallback {
                        rect,
                        callback: Arc::new(cb),
                    });
                }
            }
        });
    }

    /// Prepare a frame-capture export of exactly what the Editor viewport shows.
    /// Applies the layer toggles to the live viewport, then queues an ExportJob
    /// that the GL thread fills frame by frame; ffmpeg encodes video at the end.
    pub(crate) fn run_export(&mut self) {
        let export = self.export.clone();
        let fps = self.render_fps.max(1);
        let res_w = self.editor.res_w.max(16);
        let res_h = self.editor.res_h.max(16);

        // Apply export layer toggles onto the live viewport so the captured
        // frames match the user's intent (hide background/lights/particles/fx).
        {
            let mut vp = self.viewport_settings.lock().unwrap();
            if !export.layers.custom_lights {
                vp.use_custom_lights = false;
            }
            if !export.layers.particles {
                vp.particles.clear();
            }
            if !export.layers.post_fx {
                vp.use_post_fx = false;
            }
            if !export.layers.camera_keyframes {
                self.editor.follow_camera_timeline = false;
            }
            if !export.layers.background {
                vp.bg_kind = BackgroundKind::None;
            }
        }
        if !export.layers.background {
            // Also drop the live 3D/image background so nothing renders behind.
            self.request_viewport_background(BackgroundKind::None, None);
        }

        // Decide the frame set: images capture the current frame; video walks
        // the whole timeline.
        let (frames, single_frame): (Vec<i32>, i32) = match export.format {
            ExportFormat::Png | ExportFormat::Jpg => {
                let f = self.editor.current_frame.round() as i32;
                (vec![f], f)
            }
            ExportFormat::Video => {
                let total = self.editor.total_frames.max(1);
                ((1..=total).collect(), 1)
            }
        };

        let root = self.root();
        let frames_dir = root.join("renders/frames/editor_export");
        // Fresh directory for each export to avoid stale frames.
        let _ = fs::remove_dir_all(&frames_dir);
        if let Err(e) = fs::create_dir_all(&frames_dir) {
            Self::push_log(&self.state, format!("Export dir error: {e}"));
            return;
        }

        {
            let mut guard = self.state.lock().unwrap();
            if guard.busy {
                return;
            }
            guard.busy = true;
            guard.status = self.i18n.t("export_capturing");
        }

        let capture_base = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|g| g.captures_done())
            .unwrap_or(0);

        // Ensure the persistent GPU pool has every Editor channel queued/loaded.
        self.sync_editor_channel_pool();

        // If this channel has no camera keyframes, freeze the current Editor
        // camera and reapply it to every exported frame, so the video keeps the
        // exact framing the user set (otherwise frames use a default far camera).
        let frozen_camera = if self.editor.camera_keyframes.is_empty() {
            let vp = self.viewport_settings.lock().unwrap();
            Some(CameraKeyframe {
                pan: [vp.pan_x, vp.pan_y, vp.pan_z],
                yaw: vp.yaw,
                pitch: vp.pitch,
                distance: vp.distance,
                fov_deg: vp.fov_deg,
            })
        } else {
            None
        };

        let audio = match (export.format, frames.first(), frames.last()) {
            (ExportFormat::Video, Some(&a), Some(&b)) => crate::audio::mix_inputs(&self.editor.audio_clips, &root, a, b, fps as f32),
            _ => Vec::new(),
        };
        self.export_job = Some(ExportJob {
            format: export.format,
            video_kind: export.video_kind,
            jpg_quality: export.jpg_quality,
            res_w,
            res_h,
            fps,
            frames,
            next: 0,
            capture_base,
            frames_dir,
            written: Vec::new(),
            single_frame,
            frozen_camera,
            done_capturing: false,
            audio,
        });
        Self::push_log(&self.state, ">> Export: capturing Editor frames...");
    }

    /// Advance the active export job each frame: push the next frame's render
    /// state to the viewport and enqueue its capture on the GL thread. When all
    /// frames are captured, hand off to ffmpeg (video) or finalize the image.
    pub(crate) fn process_export_job(&mut self) {
        let Some(job) = self.export_job.as_mut() else {
            return;
        };
        if job.done_capturing {
            return;
        }

        // How many captures has the renderer completed so far?
        let done = self
            .viewport_renderer
            .as_ref()
            .and_then(|r| r.lock().ok())
            .map(|g| g.captures_done())
            .unwrap_or(0);

        // Only queue the next frame once the previous one has been written, so
        // each capture reflects the correct per-frame timeline state.
        let expected = job.capture_base + job.next as u64;
        if done < expected {
            return; // still capturing the previously queued frame
        }

        if job.next >= job.frames.len() {
            job.done_capturing = true;
            self.finish_export_job();
            return;
        }

        let frame = job.frames[job.next];
        let out = job.frames_dir.join(format!("frame_{:04}.png", job.next + 1));
        job.written.push(out.clone());

        // Point the viewport at this timeline frame (pose + camera), then queue
        // the capture for the GL thread to render and save.
        {
            let mut vp = self.viewport_settings.lock().unwrap();
            self.editor.preview_anim = None;
            self.editor.current_frame = frame as f32;
            // Export always bakes in the timeline camera (keyframes).
            self.editor.sync_to_viewport(&mut vp, job.fps, true);
            // Without camera keyframes, keep the Editor's framing on every frame.
            if let Some(cam) = job.frozen_camera {
                vp.pan_x = cam.pan[0];
                vp.pan_y = cam.pan[1];
                vp.pan_z = cam.pan[2];
                vp.yaw = cam.yaw;
                vp.pitch = cam.pitch;
                vp.distance = cam.distance;
                vp.fov_deg = cam.fov_deg;
            }
        }
        let ch_specs = self.editor.channel_model_specs();
        if let Some(ref r) = self.viewport_renderer {
            if let Ok(mut guard) = r.lock() {
                guard.sync_editor_channel_models(&ch_specs);
                guard.enqueue_capture(viewport3d::CaptureRequest {
                    w: job.res_w as i32,
                    h: job.res_h as i32,
                    out,
                });
            }
        }
        job.next += 1;

        {
            let mut g = self.state.lock().unwrap();
            g.status = format!("Exporting frame {}/{}", job.next, job.frames.len());
        }
    }

    /// Encode / move the captured frames into the final output and clear the job.
    pub(crate) fn finish_export_job(&mut self) {
        let Some(job) = self.export_job.take() else {
            return;
        };
        let root = self.root();
        let ffmpeg = self.cfg.ffmpeg.clone();
        let state = Arc::clone(&self.state);
        let status_done = self.i18n.t("status_done");

        thread::spawn(move || {
            let result: Result<String, String> = (|| {
                match job.format {
                    ExportFormat::Png => {
                        let images_dir = root.join("renders/images");
                        let _ = fs::create_dir_all(&images_dir);
                        let src = job
                            .written
                            .first()
                            .ok_or_else(|| "No frame captured".to_string())?;
                        let dst = images_dir.join(format!("editor_{}_f{}.png", chrono_like_stamp(), job.single_frame));
                        fs::copy(src, &dst).map_err(|e| e.to_string())?;
                        Ok(format!("IMAGE_OK:{}", dst.display()))
                    }
                    ExportFormat::Jpg => {
                        let images_dir = root.join("renders/images");
                        let _ = fs::create_dir_all(&images_dir);
                        let src = job
                            .written
                            .first()
                            .ok_or_else(|| "No frame captured".to_string())?;
                        let dst = images_dir.join(format!("editor_{}_f{}.jpg", chrono_like_stamp(), job.single_frame));
                        // Quality 60-100 -> ffmpeg -q:v 2 (best) .. 31 (worst).
                        let q = job.jpg_quality.clamp(60, 100) as i32;
                        let qv = 2 + (100 - q) * 29 / 40;
                        let out = Command::new(&ffmpeg)
                            .args(["-y", "-i"])
                            .arg(src)
                            .args(["-q:v", &qv.to_string()])
                            .arg(&dst)
                            .output()
                            .map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).to_string());
                        }
                        Ok(format!("IMAGE_OK:{}", dst.display()))
                    }
                    ExportFormat::Video => {
                        let video_dir = root.join("renders/video");
                        let _ = fs::create_dir_all(&video_dir);
                        let (ext, codec): (&str, Vec<&str>) = match job.video_kind {
                            ExportVideoKind::Mp4 => ("mp4", vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"]),
                            ExportVideoKind::Mov => ("mov", vec!["-c:v", "prores_ks", "-profile:v", "3"]),
                            ExportVideoKind::Webm => ("webm", vec!["-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0"]),
                        };
                        let out_path = video_dir.join(format!(
                            "editor_export_{}_{}fps.{}",
                            chrono_like_stamp(),
                            job.fps,
                            ext
                        ));
                        let pattern = job.frames_dir.join("frame_%04d.png");
                        let mut cmd = Command::new(&ffmpeg);
                        cmd.args(["-y", "-framerate", &job.fps.to_string(), "-i"]).arg(&pattern);
                        if !job.audio.is_empty() {
                            // Timeline audio: trim / delay / mix every clip, the video sets the length.
                            let total_s = job.frames.len() as f32 / job.fps.max(1) as f32;
                            cmd.args(crate::audio::mix_input_args(&job.audio));
                            let acodec: &[&str] = match job.video_kind {
                                ExportVideoKind::Webm => &["-c:a", "libopus", "-b:a", "160k"],
                                ExportVideoKind::Mov => &["-c:a", "pcm_s16le"],
                                ExportVideoKind::Mp4 => &["-c:a", "aac", "-b:a", "192k"],
                            };
                            cmd.arg("-filter_complex")
                                .arg(crate::audio::mix_filter(&job.audio, 1, total_s))
                                .args(["-map", "0:v", "-map", "[aout]"])
                                .args(acodec)
                                .arg("-t")
                                .arg(format!("{total_s:.4}"));
                        }
                        cmd.args(&codec).arg(&out_path);
                        let out = cmd.output().map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).to_string());
                        }
                        Ok(format!("VIDEO_OK:{}", out_path.display()))
                    }
                }
            })();

            refresh_workspace_state(&root, &state);
            let mut guard = state.lock().unwrap();
            guard.busy = false;
            match result {
                Ok(msg) => {
                    guard.status = status_done;
                    guard.logs.push(msg);
                }
                Err(e) => {
                    guard.status = "Export failed.".to_string();
                    guard.logs.push(format!("EXPORT ERROR: {e}"));
                }
            }
        });
    }

    /// Save the current Editor scene as a self-contained `.sofedit.json`
    /// Build the current Editor + viewport state into a serializable project
    /// with all model paths normalized relative to the project root. Shared by
    /// the explicit "Save Project" dialog and the silent autosave.
    pub(crate) fn build_editor_project(&self) -> EditorProject {
        let (use_custom_lights, lights, ambient, particles, post_fx, use_post_fx, render_mode, deadlock_style, stylized_style) = {
            let vp = self.viewport_settings.lock().unwrap();
            (
                vp.use_custom_lights,
                vp.lights.clone(),
                vp.ambient_strength,
                vp.particles.clone(),
                vp.post_fx,
                vp.use_post_fx,
                vp.render_mode,
                vp.deadlock_style,
                vp.stylized_style,
            )
        };
        let root = self.root();
        let model_glb = self.preview_glb.as_ref().map(|p| {
            p.strip_prefix(&root).unwrap_or(p).display().to_string()
        });
        let mut project = self.editor.to_project(
            self.render_fps,
            model_glb,
            use_custom_lights,
            lights,
            ambient,
            particles,
            post_fx,
            use_post_fx,
        );
        for ch in &mut project.channels {
            if let Some(ref p_str) = ch.glb {
                let pb = PathBuf::from(p_str);
                ch.glb = Some(pb.strip_prefix(&root).unwrap_or(&pb).display().to_string());
            }
        }
        project.render_mode = render_mode;
        project.deadlock_style = deadlock_style;
        project.stylized_style = stylized_style;
        project.scene_fx_overrides = self
            .viewport_settings
            .lock()
            .unwrap()
            .scene_fx_overrides
            .iter()
            .filter(|(_, o)| !o.is_default())
            .map(|(k, o)| (k.clone(), *o))
            .collect();
        project.color_grade = Some(self.color.grade.clone());
        project.map_lights_as_custom = self.viewport_settings.lock().unwrap().map_lights_as_custom;
        project
    }

    /// Fixed autosave file so Editor work survives tab/page switches and app
    /// restarts without the user ever clicking "Save Project".
    pub(crate) fn autosave_path(&self) -> PathBuf {
        self.root()
            .join("scenes/editor_projects")
            .join("_autosave.sofedit.json")
    }

    /// Silently persist the Editor to the autosave file. Cheap enough to call on
    /// edits / page switches; never prompts and never logs on success.
    pub(crate) fn autosave_editor_project(&self) {
        if crate::app::dev_shot::active() {
            return;
        }
        let project = self.build_editor_project();
        let path = self.autosave_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(txt) = serde_json::to_string(&project) {
            let _ = fs::write(&path, txt);
        }
    }

    /// "Save As": pick a file (defaults to `scenes/editor_projects/`) and write
    /// the project there (no Blender involved).
    pub(crate) fn save_editor_project(&mut self) {
        let root = self.root();
        let dir = root.join("scenes/editor_projects");
        let _ = fs::create_dir_all(&dir);
        let default_name = self
            .editor_project_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}_scene.sofedit.json", chrono_like_date()));
        let picked = rfd::FileDialog::new()
            .set_directory(&dir)
            .set_file_name(&default_name)
            .add_filter("SourceOpenFilm Project", &["json"])
            .save_file();
        let Some(mut path) = picked else {
            return;
        };
        // Keep the `.sofedit.json` convention if the user didn't type an ext.
        if path.extension().is_none() {
            path.set_extension("sofedit.json");
        }
        self.write_editor_project(&path);
    }

    /// "Save": write to the current project file, or ask for one the first time.
    pub(crate) fn save_editor_project_quick(&mut self) {
        match self.editor_project_path.clone() {
            Some(p) => self.write_editor_project(&p),
            None => self.save_editor_project(),
        }
    }

    fn write_editor_project(&mut self, path: &Path) {
        let project = self.build_editor_project();
        match serde_json::to_string_pretty(&project) {
            Ok(txt) => match fs::write(path, txt) {
                Ok(()) => {
                    self.editor_project_path = Some(path.to_path_buf());
                    Self::push_log(&self.state, format!("Project saved: {}", path.display()));
                }
                Err(e) => Self::push_log(&self.state, format!("Save failed: {e}")),
            },
            Err(e) => Self::push_log(&self.state, format!("Serialize failed: {e}")),
        }
    }

    /// Most recent `.sofedit.json` files in `scenes/editor_projects/` (newest first).
    pub(crate) fn recent_editor_projects(&self, max: usize) -> Vec<PathBuf> {
        let dir = self.root().join("scenes/editor_projects");
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.ends_with(".json") && !n.starts_with('_'))
                        .unwrap_or(false)
            })
            .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        files.into_iter().take(max).map(|(_, p)| p).collect()
    }

    /// Start an empty Editor project (default channel, no map, default look).
    pub(crate) fn new_editor_project(&mut self) {
        let blank = EditorState::default();
        let vp_default = viewport3d::ViewportSettings::default();
        let project = blank.to_project(
            self.render_fps,
            None,
            false,
            Vec::new(),
            vp_default.ambient_strength,
            Vec::new(),
            vp_default.post_fx,
            false,
        );
        self.apply_editor_project(project, false);
        self.editor_project_path = None;
        Self::push_log(&self.state, "New project.".to_string());
    }

    /// Load a `.sofedit.json` project back into the Editor + viewport.
    pub(crate) fn load_editor_project(&mut self) {
        let root = self.root();
        let dir = root.join("scenes/editor_projects");
        let picked = rfd::FileDialog::new()
            .set_directory(if dir.is_dir() { dir } else { root.clone() })
            .add_filter("SourceOpenFilm Project", &["json"])
            .pick_file();
        let Some(path) = picked else {
            return;
        };
        if self.load_editor_project_from_path(&path) {
            self.editor_project_path = Some(path);
        }
    }

    /// Load a project file by path into the Editor + viewport. Returns `true`
    /// on success. Shared by the Timeline "Load Project" button and Export.
    pub(crate) fn load_editor_project_from_path(&mut self, path: &Path) -> bool {
        self.load_editor_project_from_path_inner(path, false)
    }

    pub(crate) fn load_editor_project_from_path_inner(&mut self, path: &Path, defer_bg: bool) -> bool {
        let txt = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                Self::push_log(&self.state, format!("Read failed: {e}"));
                return false;
            }
        };
        let project: EditorProject = match serde_json::from_str(&txt) {
            Ok(p) => p,
            Err(e) => {
                Self::push_log(&self.state, format!("Invalid project file: {e}"));
                return false;
            }
        };

        self.apply_editor_project(project, defer_bg);
        Self::push_log(&self.state, format!("Project loaded: {}", path.display()));
        true
    }

    /// Apply a project (loaded or new) onto the Editor + viewport.
    pub(crate) fn apply_editor_project(&mut self, project: EditorProject, defer_bg: bool) {
        let root = self.root();
        // Apply timeline/transform/bg/resolution onto the Editor.
        self.editor.apply_project(&project);
        // The Color page grade travels with the project (default grade if absent).
        self.color.set_grade(project.color_grade.clone().unwrap_or_default());
        self.render_fps = project.fps;

        // Apply viewport-owned fields (lights / particles / post-fx).
        {
            let mut vp = self.viewport_settings.lock().unwrap();
            vp.use_custom_lights = project.use_custom_lights;
            vp.map_lights_as_custom = project.map_lights_as_custom;
            vp.lights = project.lights.clone();
            vp.ambient_strength = project.ambient_strength;
            vp.particles = project.particles.clone();
            vp.post_fx = project.post_fx;
            vp.use_post_fx = project.use_post_fx;
            vp.render_mode = project.render_mode;
            vp.deadlock_style = project.deadlock_style;
            vp.stylized_style = project.stylized_style;
            vp.scene_fx_overrides = project.scene_fx_overrides.clone();
            vp.vfx_highlight = None;
        }

        // Resolve relative model paths for EVERY channel & sync persistent GPU pool.
        let resolve_rel = |rel: &Path| -> Option<PathBuf> {
            let candidate = root.join(rel);
            if candidate.is_file() {
                Some(candidate)
            } else if rel.is_file() {
                Some(rel.to_path_buf())
            } else {
                None
            }
        };
        for ch in &mut self.editor.channels {
            if let Some(ref p) = ch.glb.clone() {
                ch.glb = resolve_rel(p);
            }
        }
        if let Some(ref p) = self.editor.active_model_glb.clone() {
            self.editor.active_model_glb = resolve_rel(p);
        }
        self.sync_editor_channel_pool();

        // Restore or defer Editor background so picking/opening models in other pages never loads maps.
        let bg_path = project.bg_path.as_ref().map(PathBuf::from);
        if defer_bg {
            self.pending_editor_bg = Some((project.bg_kind, bg_path));
        } else {
            self.pending_editor_bg = None;
            self.request_viewport_background(project.bg_kind, bg_path);
        }
    }
}
