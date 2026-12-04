//! Optional thumbnails for the Library's *Game (VPK)* source: the list turns
//! into the same card grid as the user's assets. Only the cards on screen get
//! a preview, made on worker threads (two at a time) with the VPK Explorer's
//! fast paths: models → `extract_vpk.py preview` (a cached GLB under
//! `assets/_raw/vpk_preview/models/`, then the Library's thumbnail renderer),
//! VFX → `parse_vpcf.py extract --preview` (its sprite PNGs under
//! `assets/_raw/vpk_preview/particles/`). A full extraction is used as-is.

use super::asset_library::{LibPayload, ThumbSource};
use super::game_catalog::{extracted_file, GameAsset, GameIndex};
use crate::*;
use std::collections::HashSet;

const MAX_WORKERS: usize = 2;

#[derive(Default)]
pub(crate) struct GamePreviews {
    pub(crate) enabled: bool,
    /// VPK paths waiting for a preview (only the cards currently on screen).
    queue: Vec<GameAsset>,
    running: Arc<Mutex<HashSet<String>>>,
    /// Previews that could not be made (no retry this session).
    failed: Arc<Mutex<HashSet<String>>>,
}

fn slug(a: &GameAsset) -> String {
    sanitize_snake(
        Path::new(&a.vpk_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(""),
    )
}

fn first_png(dir: &Path) -> Option<PathBuf> {
    let mut top: Vec<PathBuf> = Vec::new();
    let mut nested: Vec<PathBuf> = Vec::new();
    for e in fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = first_png(&p) {
                nested.push(f);
            }
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .map(|x| x.eq_ignore_ascii_case("png"))
            .unwrap_or(false)
        {
            top.push(p);
        }
    }
    top.sort();
    nested.sort();
    top.into_iter().chain(nested).next()
}

/// What a card's preview is, when one exists on disk.
enum Preview {
    /// A model `.glb` for the thumbnail renderer.
    Model(PathBuf),
    /// A VFX sprite.
    Image(PathBuf),
    /// Made, but there is nothing to show (VFX without a sprite).
    Nothing,
}

fn find_preview(root: &Path, a: &GameAsset) -> Option<Preview> {
    let full = extracted_file(root, a);
    if a.is_vfx() {
        let dirs = [
            full.as_ref()
                .and_then(|f| f.parent().map(Path::to_path_buf)),
            Some(root.join("assets/_raw/vpk_preview/particles").join(slug(a))),
        ];
        let mut made = false;
        for d in dirs.into_iter().flatten() {
            if d.is_dir() {
                made = true;
                if let Some(p) = first_png(&d) {
                    return Some(Preview::Image(p));
                }
            }
        }
        return made.then_some(Preview::Nothing);
    }
    if let Some(g) = full {
        return Some(Preview::Model(g));
    }
    let s = slug(a);
    let g = root
        .join("assets/_raw/vpk_preview/models")
        .join(&s)
        .join(format!("{s}.glb"));
    g.is_file().then_some(Preview::Model(g))
}

fn make_preview(root: &Path, a: &GameAsset) -> bool {
    let mut cmd = python_command();
    if a.is_vfx() {
        cmd.arg(root.join("scripts/extract/parse_vpcf.py"))
            .arg("extract")
            .arg(&a.vpk_path)
            .arg("--preview");
    } else {
        cmd.arg(root.join("scripts/extract/extract_vpk.py"))
            .arg("preview")
            .arg(&a.vpk_path);
    }
    let ok = cmd.output().map(|o| o.status.success()).unwrap_or(false);
    // A VFX with no sprite still leaves nothing behind: mark it as made.
    if ok && a.is_vfx() {
        let _ = fs::create_dir_all(root.join("assets/_raw/vpk_preview/particles").join(slug(a)));
    }
    ok
}

impl StudioApp {
    /// Start preview workers for the queued (visible) cards.
    fn pump_game_previews(&mut self) {
        let pv = &mut self.game_catalog.previews;
        let root = audio::project_root();
        while pv.running.lock().unwrap().len() < MAX_WORKERS {
            let Some(a) = pv.queue.pop() else { break };
            if !pv.running.lock().unwrap().insert(a.vpk_path.clone()) {
                continue;
            }
            let (running, failed, root) = (
                Arc::clone(&pv.running),
                Arc::clone(&pv.failed),
                root.clone(),
            );
            thread::spawn(move || {
                if !make_preview(&root, &a) {
                    failed.lock().unwrap().insert(a.vpk_path.clone());
                }
                running.lock().unwrap().remove(&a.vpk_path);
            });
        }
    }

    /// Card grid of `rows` (indices into `index.entries`). Returns the entry
    /// to add when one was double-clicked or its + pressed.
    pub(crate) fn draw_game_grid(
        &mut self,
        ui: &mut egui::Ui,
        index: &GameIndex,
        rows: &[usize],
        in_flight: &HashSet<String>,
    ) -> Option<String> {
        let ctx = ui.ctx().clone();
        let root = self.root();
        let card_w = 124.0;
        let thumb_h = card_w * 9.0 / 16.0;
        let card_h = thumb_h + 20.0;
        let gap = 8.0;
        let cols = ((ui.available_width() + gap) / (card_w + gap))
            .floor()
            .max(1.0) as usize;
        let n_rows = rows.len().div_ceil(cols);
        let running = self.game_catalog.previews.running.lock().unwrap().clone();
        let failed = self.game_catalog.previews.failed.lock().unwrap().clone();
        let mut wanted: Vec<GameAsset> = Vec::new();
        let mut add = None;
        egui::ScrollArea::vertical()
            .id_salt("gc_grid")
            .auto_shrink([false, false])
            .show_rows(ui, card_h + gap, n_rows, |ui, range| {
                for r in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &i in rows.iter().skip(r * cols).take(cols) {
                            let e = &index.entries[i];
                            let tex = match find_preview(&root, e) {
                                Some(Preview::Model(g)) => {
                                    self.lib_thumb(&ctx, &g, ThumbSource::Model)
                                }
                                Some(Preview::Image(p)) => {
                                    self.lib_thumb(&ctx, &p.clone(), ThumbSource::Image(p))
                                }
                                Some(Preview::Nothing) => None,
                                None => {
                                    if !running.contains(&e.vpk_path)
                                        && !failed.contains(&e.vpk_path)
                                    {
                                        wanted.push(e.clone());
                                    }
                                    None
                                }
                            };
                            let waiting = tex.is_none()
                                && (running.contains(&e.vpk_path)
                                    || in_flight.contains(&e.vpk_path));
                            let badge = if e.is_vfx() { "VFX" } else { "VPK" };
                            let extracted = extracted_file(&root, e).is_some();
                            let payload = if e.is_vfx() {
                                LibPayload::GameVfx(e.vpk_path.clone())
                            } else {
                                LibPayload::GameModel(e.vpk_path.clone())
                            };
                            let resp = ui
                                .dnd_drag_source(
                                    egui::Id::new(("gc_card", &e.vpk_path)),
                                    payload,
                                    |ui| {
                                        paint_card(
                                            ui,
                                            card_w,
                                            thumb_h,
                                            card_h,
                                            tex.as_ref(),
                                            &e.name,
                                            badge,
                                            extracted,
                                            waiting,
                                        );
                                    },
                                )
                                .response;
                            if resp.double_clicked() {
                                add = Some(e.vpk_path.clone());
                            }
                            resp.on_hover_text(format!(
                                "{}\n{}\n{}",
                                e.name,
                                e.vpk_path,
                                self.i18n.t("gc_row_tip")
                            ));
                        }
                    });
                    ui.add_space(gap * 0.5);
                }
            });
        // Newest visible cards first; drop requests for cards scrolled away.
        let pv = &mut self.game_catalog.previews;
        wanted.reverse();
        pv.queue = wanted;
        self.pump_game_previews();
        if !self.game_catalog.previews.queue.is_empty() || !running.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        add
    }
}

/// One Library-style card: thumbnail, badge, extracted tick and name.
#[allow(clippy::too_many_arguments)]
fn paint_card(
    ui: &mut egui::Ui,
    w: f32,
    thumb_h: f32,
    h: f32,
    tex: Option<&egui::TextureHandle>,
    label: &str,
    badge: &str,
    extracted: bool,
    waiting: bool,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let r = egui::Rect::from_min_size(rect.min, egui::vec2(w, thumb_h));
    let p = ui.painter_at(rect);
    p.rect_filled(r, 5.0, theme::BG_WIDGET());
    match tex {
        Some(t) => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            // Fit (sprites are square, renders 16:9).
            let size = t.size_vec2();
            let scale = (r.width() / size.x).min(r.height() / size.y);
            let fit = egui::Rect::from_center_size(r.center(), size * scale);
            p.image(t.id(), fit, uv, egui::Color32::WHITE);
        }
        None if waiting => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "…",
                theme::font_heading(),
                theme::ACCENT_BLUE(),
            );
        }
        None => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                badge,
                theme::font_mono_compact(),
                theme::TEXT_MUTED(),
            );
        }
    }
    let br = egui::Rect::from_min_size(r.left_top() + egui::vec2(4.0, 4.0), egui::vec2(30.0, 14.0));
    p.rect_filled(br, 3.0, egui::Color32::from_black_alpha(170));
    p.text(
        br.center(),
        egui::Align2::CENTER_CENTER,
        badge,
        theme::font_mono_compact(),
        theme::ACCENT_AMBER(),
    );
    if extracted {
        p.text(
            r.right_top() + egui::vec2(-6.0, 4.0),
            egui::Align2::RIGHT_TOP,
            "✓",
            theme::font_compact(),
            theme::ACCENT_GREEN(),
        );
    }
    p.rect_stroke(r, 5.0, egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE()));
    let text_r = egui::Rect::from_min_max(egui::pos2(rect.left(), r.bottom() + 2.0), rect.max);
    ui.painter_at(text_r).text(
        egui::pos2(text_r.left() + 1.0, text_r.top()),
        egui::Align2::LEFT_TOP,
        label,
        theme::font_compact(),
        theme::TEXT_PRIMARY(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_found_on_disk() {
        let tmp = std::env::temp_dir().join(format!("sof_gp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let vfx =
            super::super::game_catalog::classify("particles/abilities/haze/Haze_Smoke.vpcf_c")
                .unwrap();
        assert!(find_preview(&tmp, &vfx).is_none());
        let d = tmp.join("assets/_raw/vpk_preview/particles/haze_smoke");
        fs::create_dir_all(d.join("layer_0")).unwrap();
        assert!(matches!(find_preview(&tmp, &vfx), Some(Preview::Nothing)));
        fs::write(d.join("layer_0/b.png"), b"x").unwrap();
        fs::write(d.join("a.png"), b"x").unwrap();
        assert!(
            matches!(find_preview(&tmp, &vfx), Some(Preview::Image(p)) if p.ends_with("haze_smoke/a.png"))
        );
        let m = super::super::game_catalog::classify("models/props_street/ac_tall.vmdl_c").unwrap();
        assert!(find_preview(&tmp, &m).is_none());
        let g = tmp.join("assets/_raw/vpk_preview/models/ac_tall/ac_tall.glb");
        fs::create_dir_all(g.parent().unwrap()).unwrap();
        fs::write(&g, b"x").unwrap();
        assert!(matches!(find_preview(&tmp, &m), Some(Preview::Model(p)) if p == g));
        let _ = fs::remove_dir_all(&tmp);
    }
}
