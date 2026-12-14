//! Splash screen: the app opens as a small frameless window that shows what is
//! loading (`app/preload.rs`), then turns into the main window. Under a tiling
//! window manager the card is centred in the tile instead.
//!
//! * `SOF_NO_SPLASH=1` opens the main window directly (the screenshot harnesses
//!   `SOF_UI_SHOT` / `SOF_SHOT` do so on their own).
//! * `SOF_SPLASH_SHOT=<dir>` saves `engine.png` (first stage), `splash.png`
//!   (ready) and, once the app is open, `app.png`, then quits. With `SOF_BLENDER_PROMPT=1` the second one shows the
//!   "Blender is needed" sheet.

use super::preload::Preload;
use crate::*;
use std::time::{Duration, Instant};
use theme::{radius, size, space};

pub(crate) const SPLASH_SIZE: [f32; 2] = [660.0, 380.0];
pub(crate) const MAIN_SIZE: [f32; 2] = [1480.0, 920.0];
pub(crate) const MAIN_MIN_SIZE: [f32; 2] = [1100.0, 680.0];
/// The splash does not flash by when there is nothing to load.
const MIN_SHOWN: Duration = Duration::from_millis(900);
/// Frames to wait for the window to grow before showing the app anyway.
const GROW_FRAMES: u32 = 30;
const PAD_X: f32 = 48.0;
const FOOTER_H: f32 = 84.0;
const BAR_H: f32 = 5.0;
const LOGO: f32 = 86.0;

pub(crate) fn enabled() -> bool {
    ["SOF_NO_SPLASH", "SOF_UI_SHOT", "SOF_SHOT"].iter().all(|k| std::env::var_os(k).is_none())
}

/// The eframe app: the splash first, then the studio.
pub(crate) enum BootApp {
    Splash(Box<Splash>),
    Running(Box<StudioApp>, Option<Shot>),
}

impl BootApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, cfg: PathsConfig, splash: bool) -> Self {
        if !splash {
            return BootApp::Running(Box::new(StudioApp::new(&cc.egui_ctx, cc.gl.as_ref(), cfg)), None);
        }
        theme::install_fonts(&cc.egui_ctx);
        theme::apply_theme(&cc.egui_ctx, theme::index_of(&cfg.theme));
        let i18n = I18n::load(Path::new(&cfg.project_root), &cfg.language);
        BootApp::Splash(Box::new(Splash {
            logo: load_app_icon_texture(&cc.egui_ctx),
            cfg,
            i18n,
            frames: 0,
            opened: Instant::now(),
            app: None,
            preload: Preload::default(),
            growing: None,
            shot: std::env::var_os("SOF_SPLASH_SHOT").map(|d| Shot::new(PathBuf::from(d))),
        }))
    }
}

impl eframe::App for BootApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let BootApp::Running(app, _) = self {
            app.raw_input_hook(ctx, raw_input);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        match self {
            BootApp::Splash(splash) => {
                if let Some((app, shot)) = splash.tick(ctx, frame) {
                    *self = BootApp::Running(app, shot);
                    ctx.request_repaint();
                }
            }
            BootApp::Running(app, shot) => {
                app.update(ctx, frame);
                if let Some(s) = shot {
                    s.app_frame(ctx);
                }
            }
        }
    }
}

pub(crate) struct Splash {
    cfg: PathsConfig,
    i18n: I18n,
    logo: Option<egui::TextureHandle>,
    frames: u32,
    opened: Instant,
    /// Built on the third frame, once the splash is on screen.
    app: Option<Box<StudioApp>>,
    preload: Preload,
    /// Frames since the window was asked to become the main one.
    growing: Option<u32>,
    shot: Option<Shot>,
}

impl Splash {
    /// One frame; the studio once everything is ready.
    fn tick(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> Option<(Box<StudioApp>, Option<Shot>)> {
        self.draw(ctx);
        ctx.request_repaint();
        self.frames += 1;
        let Some(app) = self.app.as_mut() else {
            if self.frames >= 3 && self.shot.as_mut().map_or(true, |s| s.splash_frame(ctx, "engine.png")) {
                self.app = Some(Box::new(StudioApp::new(ctx, frame.gl(), self.cfg.clone())));
            }
            return None;
        };
        if !self.preload.done() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.preload.skip();
            } else {
                app.preload_step(ctx, &mut self.preload);
            }
            return None;
        }
        if self.opened.elapsed() < MIN_SHOWN || self.shot.as_mut().is_some_and(|s| !s.splash_frame(ctx, "splash.png")) {
            return None;
        }
        match self.growing {
            None => {
                for cmd in [
                    egui::ViewportCommand::Decorations(true),
                    egui::ViewportCommand::MinInnerSize(MAIN_MIN_SIZE.into()),
                    egui::ViewportCommand::InnerSize(MAIN_SIZE.into()),
                    egui::ViewportCommand::Maximized(true),
                ] {
                    ctx.send_viewport_cmd(cmd);
                }
                self.growing = Some(0);
                None
            }
            // Wait for the new size so the app is not laid out (and rescaled) small.
            Some(n) if n < GROW_FRAMES && ctx.screen_rect().width() <= SPLASH_SIZE[0] + 1.0 => {
                self.growing = Some(n + 1);
                None
            }
            Some(_) => {
                let app = self.app.take()?;
                if self.shot.is_some() && std::env::var_os("SOF_BLENDER_PROMPT").is_some() {
                    app.tools_ui.set_blender_prompt(true);
                }
                Some((app, self.shot.take()))
            }
        }
    }

    fn draw(&self, ctx: &egui::Context) {
        let engine = self.app.is_none();
        let (status, mut detail) = if engine {
            (self.i18n.t("splash_engine"), self.i18n.t("splash_engine_detail"))
        } else {
            self.preload.text(&self.i18n)
        };
        if self.preload.slow() {
            detail = self.i18n.t("splash_skip");
        }
        let target = if engine { 0.15 } else { self.preload.progress() };
        let progress = ctx.animate_value_with_time(egui::Id::new("splash_progress"), target, 0.22);

        egui::CentralPanel::default().frame(egui::Frame::none().fill(theme::BG_DARK())).show(ctx, |ui| {
            let screen = ui.max_rect();
            let fits = screen.width() <= SPLASH_SIZE[0] + space::XXL && screen.height() <= SPLASH_SIZE[1] + space::XXL;
            let card = if fits { screen } else { egui::Rect::from_center_size(screen.center(), SPLASH_SIZE.into()) };
            let p = ui.painter_at(card);
            p.rect_filled(card, 0.0, theme::BG_PANEL());
            gradient(&p, card, egui::Color32::TRANSPARENT, theme::with_alpha(theme::ACCENT_BLUE(), 46));
            self.draw_brand(&p, card.min + egui::vec2(PAD_X, 54.0));
            self.draw_footer(&p, card, &status, &detail, progress);
            p.rect_stroke(card.shrink(0.5), 0.0, egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
        });
    }

    /// Logo, accent rule, name and tagline; the author below.
    fn draw_brand(&self, p: &egui::Painter, at: egui::Pos2) {
        let logo = egui::Rect::from_min_size(at + egui::vec2(0.0, 3.0), egui::Vec2::splat(LOGO));
        p.rect(logo, radius::XL, theme::BG_WIDGET(), egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
        if let Some(tex) = &self.logo {
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            p.image(tex.id(), logo.shrink(space::XS + 1.0), uv, egui::Color32::WHITE);
        }
        let rule = egui::Rect::from_min_size(egui::pos2(logo.right() + space::LG + 2.0, at.y + 9.0), egui::vec2(2.0, 74.0));
        p.rect_filled(rule, 1.0, theme::ACCENT_BLUE());
        let x = rule.right() + space::LG + 2.0;
        let title = self.i18n.t("app_title");
        p.text(egui::pos2(x, rule.center().y), egui::Align2::LEFT_BOTTOM, title, theme::font_display(), theme::TEXT_PRIMARY());
        let tagline = self.i18n.t("splash_tagline");
        p.text(egui::pos2(x, rule.center().y + space::XS), egui::Align2::LEFT_TOP, tagline, theme::font_body(), theme::ACCENT_BLUE());

        let credit = p.layout_no_wrap(self.i18n.t("splash_credit"), theme::font_caption(), theme::TEXT_MUTED());
        let badge = egui::Rect::from_min_size(
            egui::pos2(at.x, at.y - 54.0 + SPLASH_SIZE[1] - FOOTER_H - 34.0),
            egui::vec2(credit.size().x + space::SM * 2.0, size::CONTROL_SM),
        );
        p.rect(badge, radius::MD, theme::BG_DARK(), egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
        p.galley(badge.center() - credit.size() * 0.5, credit, theme::TEXT_MUTED());
    }

    /// Percentage, status and detail on the left, version on the right, and the
    /// edge to edge progress bar.
    fn draw_footer(&self, p: &egui::Painter, card: egui::Rect, status: &str, detail: &str, progress: f32) {
        let footer = egui::Rect::from_min_max(egui::pos2(card.left(), card.bottom() - FOOTER_H), card.max);
        p.rect_filled(footer, 0.0, theme::BG_DARK());
        p.hline(footer.x_range(), footer.top(), egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
        let mid = footer.center().y - BAR_H;
        let (upper, lower) = (mid - 1.0, mid + space::XS);
        let left = footer.left() + PAD_X;
        let percent = format!("{}%", (progress.clamp(0.0, 1.0) * 100.0).round() as u32);
        let shown = p.text(egui::pos2(left, upper), egui::Align2::LEFT_BOTTOM, percent, theme::font_strong(), theme::ACCENT_BLUE());
        p.text(egui::pos2(shown.right() + space::SM, upper), egui::Align2::LEFT_BOTTOM, status, theme::font_strong(), theme::TEXT_PRIMARY());
        let right = footer.right() - PAD_X;
        let version = self.i18n.tf("splash_version", "version", env!("CARGO_PKG_VERSION"));
        p.text(egui::pos2(right, upper), egui::Align2::RIGHT_BOTTOM, version, theme::font_caption(), theme::TEXT_MUTED());
        let license = p.text(egui::pos2(right, lower), egui::Align2::RIGHT_TOP, self.i18n.t("splash_license"), theme::font_caption(), theme::TEXT_FAINT());
        // A long detail is cut off before the licence line, never drawn over it.
        let clip = egui::Rect::from_min_max(egui::pos2(left, mid), egui::pos2(license.left() - space::MD, footer.bottom()));
        p.with_clip_rect(clip.intersect(p.clip_rect()))
            .text(egui::pos2(left, lower), egui::Align2::LEFT_TOP, detail, theme::font_caption(), theme::TEXT_MUTED());

        let track = egui::Rect::from_min_max(egui::pos2(card.left(), card.bottom() - BAR_H), card.max);
        p.rect_filled(track, 0.0, theme::BG_WIDGET());
        let mut fill = track;
        fill.set_width(track.width() * progress.clamp(0.0, 1.0));
        gradient(p, fill, theme::with_alpha(theme::ACCENT_BLUE(), 140), theme::ACCENT_BLUE());
    }
}

/// Left to right colour fade.
fn gradient(p: &egui::Painter, r: egui::Rect, left: egui::Color32, right: egui::Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), left);
    mesh.colored_vertex(r.right_top(), right);
    mesh.colored_vertex(r.right_bottom(), right);
    mesh.colored_vertex(r.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// `SOF_SPLASH_SHOT` development capture.
pub(crate) struct Shot {
    out: PathBuf,
    asked: bool,
    saved: Vec<&'static str>,
    app_frames: u32,
}

impl Shot {
    fn new(out: PathBuf) -> Self {
        let _ = fs::create_dir_all(&out);
        Self { out, asked: false, saved: Vec::new(), app_frames: 0 }
    }

    /// True once the delivered screenshot is saved as `name`.
    fn save(&mut self, ctx: &egui::Context, name: &str) -> bool {
        if !self.asked {
            self.asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            return false;
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(img) = shot else { return false };
        let [w, h] = img.size;
        let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
        let path = self.out.join(name);
        if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
            match buf.save(&path) {
                Ok(()) => println!("[splash_shot] {}", path.display()),
                Err(e) => eprintln!("[splash_shot] {}: {e}", path.display()),
            }
        }
        true
    }

    /// True once the splash capture `name` is on disk.
    fn splash_frame(&mut self, ctx: &egui::Context, name: &'static str) -> bool {
        if !self.saved.contains(&name) && self.save(ctx, name) {
            self.saved.push(name);
            self.asked = false;
        }
        self.saved.contains(&name)
    }

    fn app_frame(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
        self.app_frames += 1;
        if self.app_frames > 60 && self.save(ctx, "app.png") {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
