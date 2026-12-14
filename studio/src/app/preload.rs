//! What the splash screen (`app/splash.rs`) loads before the app opens: the
//! game's model / effect and sound indexes and the roster portraits, so their
//! pages are ready on first visit. Nothing here touches the network, and every
//! step gives up after a while (the work goes on in the background).

use crate::*;
use std::time::{Duration, Instant};

/// Longest a step may hold the splash.
const STEP_TIMEOUT: Duration = Duration::from_secs(15);
/// From this long on, the splash says Esc skips.
const SLOW: Duration = Duration::from_secs(3);
/// Short pause so the result of the tools check can be read.
const TOOLS_SHOWN: Duration = Duration::from_millis(350);
const PORTRAITS_PER_FRAME: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Tools,
    GameIndex,
    Sounds,
    Portraits,
    Done,
}

pub(crate) struct Preload {
    step: Step,
    entered: Instant,
    /// Frames spent on the step: its text is on screen before its work starts.
    frames: u32,
    missing_tools: usize,
    /// (model folder, display name).
    heroes: Vec<(String, String)>,
    next_hero: usize,
}

impl Default for Preload {
    fn default() -> Self {
        Self { step: Step::Tools, entered: Instant::now(), frames: 0, missing_tools: 0, heroes: Vec::new(), next_hero: 0 }
    }
}

impl Preload {
    fn go(&mut self, step: Step) {
        self.step = step;
        self.entered = Instant::now();
        self.frames = 0;
    }

    pub(crate) fn done(&self) -> bool {
        self.step == Step::Done
    }

    /// Give up on what is left (Esc).
    pub(crate) fn skip(&mut self) {
        self.go(Step::Done);
    }

    pub(crate) fn slow(&self) -> bool {
        !self.done() && self.entered.elapsed() > SLOW
    }

    /// 0..1 across the whole splash.
    pub(crate) fn progress(&self) -> f32 {
        match self.step {
            Step::Tools => 0.4,
            Step::GameIndex => 0.5,
            Step::Sounds => 0.65,
            Step::Portraits => 0.75 + 0.23 * self.next_hero as f32 / self.heroes.len().max(1) as f32,
            Step::Done => 1.0,
        }
    }

    /// (status, detail) lines.
    pub(crate) fn text(&self, i18n: &I18n) -> (String, String) {
        match self.step {
            Step::Tools => {
                let detail = if self.frames == 0 {
                    String::new()
                } else if self.missing_tools == 0 {
                    i18n.t("splash_tools_ok")
                } else {
                    i18n.tf("splash_tools_missing", "count", self.missing_tools)
                };
                (i18n.t("splash_tools"), detail)
            }
            Step::GameIndex => (i18n.t("splash_game_index"), i18n.t("splash_game_index_detail")),
            Step::Sounds => (i18n.t("splash_sounds"), i18n.t("splash_game_index_detail")),
            Step::Portraits => (i18n.t("splash_portraits"), self.heroes.get(self.next_hero).map(|h| h.1.clone()).unwrap_or_default()),
            Step::Done => (i18n.t("splash_ready"), String::new()),
        }
    }
}

impl StudioApp {
    /// The indexes need Source2Viewer-CLI and the game files; without them there
    /// is nothing to preload (their pages say what is missing).
    fn can_index_game(&self) -> bool {
        let root = self.root();
        check_tool_status(&self.cfg.source2viewer_cli, &root).is_ready() && audio::catalog::base_vpk(&root).is_file()
    }

    /// Hero folders of the imported models, when portraits were downloaded.
    fn preload_heroes(&self) -> Vec<String> {
        if !self.root().join("assets/portraits").is_dir() {
            return Vec::new();
        }
        let mut heroes: Vec<String> = self
            .state
            .lock()
            .unwrap()
            .local_glbs
            .iter()
            .filter(|g| g.components().any(|c| c.as_os_str() == "heroes"))
            .map(|g| app::wardrobe::hero_key(g))
            .collect();
        heroes.sort();
        heroes.dedup();
        heroes
    }

    /// One frame of preloading.
    pub(crate) fn preload_step(&mut self, ctx: &egui::Context, p: &mut Preload) {
        p.frames += 1;
        let timed_out = p.entered.elapsed() > STEP_TIMEOUT;
        match p.step {
            Step::Tools => {
                if p.frames == 1 {
                    p.missing_tools = self.missing_tools_count();
                } else if p.entered.elapsed() > TOOLS_SHOWN {
                    p.go(Step::GameIndex);
                }
            }
            Step::GameIndex => {
                if p.frames > 1 && (!self.can_index_game() || self.preload_game_index() || timed_out) {
                    p.go(Step::Sounds);
                }
            }
            Step::Sounds => {
                if p.frames > 1 && (!self.can_index_game() || self.preload_sound_index() || timed_out) {
                    let root = self.root();
                    p.heroes = self.preload_heroes().into_iter().map(|h| (h.clone(), self.roster.name(&root, &h))).collect();
                    p.go(Step::Portraits);
                }
            }
            Step::Portraits => {
                let root = self.root();
                for (hero, _) in p.heroes.iter().skip(p.next_hero).take(PORTRAITS_PER_FRAME) {
                    self.roster.portrait(ctx, &root, hero);
                }
                p.next_hero = (p.next_hero + PORTRAITS_PER_FRAME).min(p.heroes.len());
                if p.next_hero >= p.heroes.len() || timed_out {
                    p.go(Step::Done);
                }
            }
            Step::Done => {}
        }
    }
}
