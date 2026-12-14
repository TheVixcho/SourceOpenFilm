//! Where an animation clip comes from, and the filter chips every animation
//! list of the app (Viewer, Animator, Editor) shares.

use crate::theme::space;
use crate::ui_kit;
use crate::I18n;
use eframe::egui;
use std::collections::HashSet;

/// The game model, the clips shipped with the program, or the ones the user
/// made or imported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimSource {
    #[default]
    Game,
    Included,
    Mine,
}

impl AnimSource {
    pub const ALL: [(AnimSource, &'static str); 3] =
        [(Self::Game, "anim_src_game"), (Self::Included, "anim_src_included"), (Self::Mine, "anim_src_mine")];

    /// Source of a loaded clip; `included` holds the bundled clips' names.
    pub fn of(clip_name: &str, included: &HashSet<String>) -> Self {
        if !clip_name.starts_with("custom/") {
            Self::Game
        } else if included.contains(clip_name) {
            Self::Included
        } else {
            Self::Mine
        }
    }
}

/// Source filter chips. `counts` (in `ALL` order) is shown after each name.
pub fn source_chips(ui: &mut egui::Ui, current: &mut AnimSource, i18n: &I18n, counts: Option<[usize; 3]>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(space::XS, space::XS);
        for (i, (source, key)) in AnimSource::ALL.into_iter().enumerate() {
            let label = match counts {
                Some(c) => format!("{} ({})", i18n.t(key), c[i]),
                None => i18n.t(key),
            };
            ui_kit::chip_value(ui, current, source, &label);
        }
    });
}

/// How many of `clips` fall in each source, in `AnimSource::ALL` order.
pub fn source_counts(clips: &[(String, f32)], included: &HashSet<String>) -> [usize; 3] {
    let mut counts = [0; 3];
    for (name, _) in clips {
        counts[AnimSource::of(name, included) as usize] += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_are_sorted_by_where_they_come_from() {
        let included: HashSet<String> = ["custom/Waltz".to_string()].into_iter().collect();
        assert_eq!(AnimSource::of("models/x/clips/idle", &included), AnimSource::Game);
        assert_eq!(AnimSource::of("custom/Waltz", &included), AnimSource::Included);
        assert_eq!(AnimSource::of("custom/my move", &included), AnimSource::Mine);
        let clips = [("idle".to_string(), 1.0), ("custom/Waltz".to_string(), 1.0), ("custom/a".to_string(), 1.0)];
        assert_eq!(source_counts(&clips, &included), [1, 1, 1]);
    }
}
