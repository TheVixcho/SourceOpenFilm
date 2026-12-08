//! Export workspace UI, asynchronous OpenGL frame-to-PNG/JPG/ffmpeg video capture queue,
//! and `.sofedit.json` Editor project save, load, and crash-safe autosave.

use crate::*;
use crate::theme::{radius, size, space};
use crate::ui_kit::{self, Section, Tab, Tone};

impl StudioApp {
    /// Export page: a centred form (source, format, resolution & frame rate,
    /// range, layers, output) in a scroll area, above a sticky action bar with
    /// a summary and the Export button (+ progress while a job runs).
    pub(crate) fn draw_export_page(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::TopBottomPanel::bottom("export_action_bar")
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_PANEL())
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()))
                    .inner_margin(egui::Margin::symmetric(space::LG, space::SM)),
            )
            .show_inside(ui, |ui| {
                ui_kit::centered_column(ui, size::CONTENT_MAX, |ui| self.draw_export_action_bar(ui, busy));
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG_DARK()))
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("export_form_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(space::LG);
                        ui_kit::centered_column(ui, size::CONTENT_MAX, |ui| self.draw_export_form(ui));
                        ui.add_space(space::XL);
                    });
            });
    }

    fn draw_export_form(&mut self, ui: &mut egui::Ui) {
        let root = self.root();
        let i18n = &self.i18n;
        ui_kit::page_header(ui, Icon::IosShare, &i18n.t("export_heading"), Some(&i18n.t("export_hint")), |_| {});
        ui_kit::divider(ui);

        // --- Source: current Editor state, or a saved project ---
        Section::new("export_sec_source", &i18n.t("export_source")).icon(Icon::FolderOpen).show(ui, |ui| {
            let tabs = [
                Tab::new(ExportSource::CurrentEditor, Icon::Edit, i18n.t("export_source_editor")),
                Tab::new(ExportSource::SavedProject, Icon::Folder, i18n.t("export_source_saved")),
            ];
            if let Some(s) = ui_kit::tab_bar(ui, "export_source_tabs", self.export.source, &tabs) {
                self.export.source = s;
            }
            if self.export.source == ExportSource::SavedProject {
                ui.add_space(space::SM);
                // List saved .sofedit.json projects.
                let proj_dir = root.join("scenes/editor_projects");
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

                let mut browse = false;
                ui_kit::property_row(ui, &i18n.t("export_project"), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        browse = ui_kit::icon_button_sm(ui, Icon::FolderOpen, &i18n.t("export_project_browse")).clicked();
                        let cur = self
                            .export
                            .project_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str())
                            .map(str::to_string)
                            .unwrap_or_else(|| i18n.t("export_project_none"));
                        let w = ui.available_width() - space::XS;
                        egui::ComboBox::from_id_salt("export_project_combo")
                            .width(w)
                            .selected_text(cur)
                            .show_ui(ui, |ui| {
                                for p in &projects {
                                    let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                    ui.selectable_value(&mut self.export.project_path, Some(p.clone()), n);
                                }
                            });
                    });
                });
                if browse {
                    if let Some(f) = rfd::FileDialog::new()
                        .set_directory(if proj_dir.is_dir() { proj_dir.clone() } else { root.clone() })
                        .add_filter(i18n.t("export_project_filter"), &["json"])
                        .pick_file()
                    {
                        self.export.project_path = Some(f);
                    }
                }
                if projects.is_empty() && self.export.project_path.is_none() {
                    ui_kit::hint(ui, i18n.t("export_no_projects"));
                }
            }
        });

        // --- Format ---
        Section::new("export_sec_format", &i18n.t("export_format")).icon(Icon::Image).show(ui, |ui| {
            let tabs = [
                Tab::new(ExportFormat::Png, Icon::Image, i18n.t("export_fmt_png")),
                Tab::new(ExportFormat::Jpg, Icon::PhotoCamera, i18n.t("export_fmt_jpg")),
                Tab::new(ExportFormat::Video, Icon::Movie, i18n.t("export_fmt_video")),
            ];
            if let Some(f) = ui_kit::tab_bar(ui, "export_format_tabs", self.export.format, &tabs) {
                self.export.format = f;
            }
            ui.add_space(space::SM);
            match self.export.format {
                ExportFormat::Png => {
                    ui_kit::hint(ui, i18n.t("export_png_note"));
                }
                ExportFormat::Jpg => {
                    ui_kit::prop_slider_suffix(ui, &i18n.t("export_quality"), &mut self.export.jpg_quality, 60..=100, "%");
                }
                ExportFormat::Video => {
                    ui_kit::property_row(ui, &i18n.t("export_container"), |ui| {
                        let tabs = [
                            Tab::new(ExportVideoKind::Mp4, Icon::Movie, i18n.t("export_kind_mp4")),
                            Tab::new(ExportVideoKind::Mov, Icon::Movie, i18n.t("export_kind_mov")),
                            Tab::new(ExportVideoKind::Webm, Icon::Movie, i18n.t("export_kind_webm")),
                        ];
                        if let Some(k) = ui_kit::segmented_inline(ui, self.export.video_kind, &tabs) {
                            self.export.video_kind = k;
                        }
                    });
                }
            }
        });

        // --- Resolution & frame rate ---
        Section::new("export_sec_resolution", &i18n.t("export_sec_resolution"))
            .icon(Icon::AspectRatio)
            .show(ui, |ui| {
                ui_kit::property_row(ui, &i18n.t("export_resolution"), |ui| {
                    ui.label(theme::mono(format!("{} × {}", self.editor.res_w.max(16), self.editor.res_h.max(16))));
                });
                if self.export.format == ExportFormat::Video {
                    ui_kit::property_row(ui, &i18n.t("export_frame_rate"), |ui| {
                        let tabs: Vec<Tab<u32>> = [24u32, 30, 60]
                            .into_iter()
                            .map(|fps| Tab::new(fps, Icon::Videocam, i18n.tf("export_fps_value", "fps", fps)))
                            .collect();
                        let cur = self.render_fps;
                        // A frame rate outside the presets shows no selection until one is picked.
                        if let Some(v) = ui_kit::segmented_ex(
                            ui,
                            Some(cur),
                            &tabs,
                            ui_kit::SegWidth::Natural,
                            false,
                            false,
                            size::CONTROL_SM + space::XXS,
                        ) {
                            self.render_fps = v;
                        }
                    });
                }
                ui_kit::hint(ui, i18n.t("export_resolution_hint"));
            });

        // --- Range ---
        Section::new("export_sec_range", &i18n.t("export_sec_range")).icon(Icon::ViewTimeline).show(ui, |ui| {
            if matches!(self.export.format, ExportFormat::Png | ExportFormat::Jpg) {
                // Single-frame exports capture the current timeline frame.
                let f = self.editor.current_frame.round() as i32;
                ui_kit::property_row(ui, &i18n.t("export_range_frame"), |ui| {
                    ui.label(theme::mono(f.to_string()));
                });
                ui_kit::hint(ui, i18n.tf("export_frame_note", "frame", f));
            } else {
                let total = self.editor.total_frames.max(1);
                ui_kit::property_row(ui, &i18n.t("export_range_frames"), |ui| {
                    ui.label(theme::mono(format!("1 – {total}")));
                    ui.label(theme::caption(i18n.tf("export_range_count", "n", total)));
                });
                ui_kit::hint(ui, i18n.t("export_range_video_hint"));
            }
        });

        // --- Layers ---
        Section::new("export_sec_layers", &i18n.t("export_layers")).icon(Icon::Layers).show(ui, |ui| {
            ui_kit::hint(ui, i18n.t("export_layers_hint"));
            ui.add_space(space::XS);
            let l = &mut self.export.layers;
            ui_kit::prop_toggle(ui, &i18n.t("export_layer_background"), &mut l.background);
            ui_kit::prop_toggle(ui, &i18n.t("export_layer_lights"), &mut l.custom_lights);
            ui_kit::prop_toggle(ui, &i18n.t("export_layer_particles"), &mut l.particles);
            ui_kit::prop_toggle(ui, &i18n.t("export_layer_camera"), &mut l.camera_keyframes);
            ui_kit::prop_toggle(ui, &i18n.t("export_layer_postfx"), &mut l.post_fx);
            ui_kit::prop_toggle(ui, &i18n.t("export_layer_color"), &mut l.color_grade);
            ui.add_space(space::XS);
            // The character itself is always part of the export.
            ui_kit::callout(ui, Tone::Neutral, Icon::Info, i18n.t("export_layer_character_note"));
        });

        // --- Output ---
        Section::new("export_sec_output", &i18n.t("export_sec_output")).icon(Icon::Folder).show(ui, |ui| {
            let rel = match self.export.format {
                ExportFormat::Png | ExportFormat::Jpg => "renders/images",
                ExportFormat::Video => "renders/video",
            };
            let dir = root.join(rel);
            ui_kit::property_row(ui, &i18n.t("export_output_folder"), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let open = ui
                        .add_enabled_ui(dir.is_dir(), |ui| {
                            ui_kit::icon_button_sm(ui, Icon::OpenInNew, &i18n.t("export_output_open"))
                        })
                        .inner;
                    if open.clicked() {
                        spawn_open_with_os(&dir);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(theme::mono(format!("{rel}/"))).truncate())
                            .on_hover_text(dir.display().to_string());
                    });
                });
            });
            ui_kit::hint(ui, i18n.t("export_output_hint"));
        });
    }

    /// Sticky bar under the form: summary (or what is missing) on the left,
    /// progress and the primary Export button on the right.
    fn draw_export_action_bar(&mut self, ui: &mut egui::Ui, busy: bool) {
        // A model must be loaded in the Editor to capture frames.
        let has_model = self.preview_glb.is_some();
        let project_ready = self.export.source == ExportSource::SavedProject && self.export.project_path.is_some();
        let can_export = has_model || project_ready;

        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.set_min_height(size::CONTROL);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = ui
                    .add_enabled(
                        can_export && !busy,
                        ui_kit::Btn::primary(self.i18n.t("export_btn")).icon(Icon::IosShare),
                    )
                    .clicked();
                // While an export job is active: show progress and run a hidden GL
                // paint callback that drains one captured frame per repaint.
                if let Some(job) = self.export_job.as_ref() {
                    let total = job.frames.len().max(1);
                    let done = job.next;
                    ui.add_space(space::SM);
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .desired_width(size::INPUT_W * 0.75)
                            .desired_height(space::SM)
                            .rounding(radius::PILL),
                    );
                    ui.label(theme::caption(self.i18n.tf("export_progress", "frame", format!("{done}/{total}"))));
                    ui.spinner();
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
                // Left side: what will be exported, or what is missing.
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if !can_export {
                        let msg = if self.export.source == ExportSource::SavedProject {
                            self.i18n.t("export_pick_project")
                        } else {
                            self.i18n.t("export_no_model")
                        };
                        ui.add(icons::image(ui.ctx(), Icon::Warning, size::ICON, theme::WARNING()));
                        ui.add(egui::Label::new(egui::RichText::new(msg).color(theme::WARNING())).truncate());
                    } else {
                        ui.add(egui::Label::new(theme::muted(self.export_summary())).truncate());
                    }
                });
            });
        });

        if clicked {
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
    }

    /// One-line description of what Export will produce.
    fn export_summary(&self) -> String {
        let fmt = match (self.export.format, self.export.video_kind) {
            (ExportFormat::Png, _) => self.i18n.t("export_fmt_png"),
            (ExportFormat::Jpg, _) => self.i18n.t("export_fmt_jpg"),
            (ExportFormat::Video, ExportVideoKind::Mp4) => self.i18n.t("export_kind_mp4"),
            (ExportFormat::Video, ExportVideoKind::Mov) => self.i18n.t("export_kind_mov"),
            (ExportFormat::Video, ExportVideoKind::Webm) => self.i18n.t("export_kind_webm"),
        };
        let res = format!("{} × {}", self.editor.res_w.max(16), self.editor.res_h.max(16));
        let range = match self.export.format {
            ExportFormat::Png | ExportFormat::Jpg => {
                self.i18n.tf("export_summary_frame", "frame", self.editor.current_frame.round() as i32)
            }
            ExportFormat::Video => format!(
                "{}  ·  {}",
                self.i18n.tf("export_fps_value", "fps", self.render_fps.max(1)),
                self.i18n.tf("export_range_count", "n", self.editor.total_frames.max(1))
            ),
        };
        format!("{fmt}  ·  {res}  ·  {range}")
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
