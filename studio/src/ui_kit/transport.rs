//! Playback transport shared by every timeline (Editor, Animator, Color):
//! go-to-start, previous frame, play/pause, next frame, go-to-end, stop, and
//! optional previous / next keyframe buttons, followed by a frame readout.

use super::buttons::{Btn, Variant};
use crate::i18n::I18n;
use crate::icons::Icon;
use crate::theme::{self, radius, size, space};
use eframe::egui::{self, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TransportAction {
    None,
    ToStart,
    PrevFrame,
    PlayPause,
    NextFrame,
    ToEnd,
    Stop,
    PrevKey,
    NextKey,
}

/// Which optional buttons the transport shows.
#[derive(Clone, Copy, Default)]
pub struct TransportOpts {
    pub show_stop: bool,
    pub show_keys: bool,
}

/// Draws the transport buttons. `playing` switches the play icon to pause.
pub fn transport(ui: &mut Ui, i18n: &I18n, playing: bool, opts: TransportOpts) -> TransportAction {
    let mut act = TransportAction::None;
    ui.spacing_mut().item_spacing.x = space::XXS;
    let b = |ui: &mut Ui, icon: Icon, tip: &str| {
        ui.add(Btn::icon_only(Variant::Ghost, icon).small().tooltip(i18n.t(tip))).clicked()
    };
    if opts.show_keys && b(ui, Icon::KeyboardArrowLeft, "tr_prev_key") {
        act = TransportAction::PrevKey;
    }
    if b(ui, Icon::FirstPage, "tl_first_frame") {
        act = TransportAction::ToStart;
    }
    if b(ui, Icon::ChevronLeft, "tl_prev_frame") {
        act = TransportAction::PrevFrame;
    }
    let (icon, tip) = if playing { (Icon::Pause, "tr_pause") } else { (Icon::PlayArrow, "tr_play") };
    if ui
        .add(Btn::icon_only(Variant::Primary, icon).small().tooltip(format!("{}  ·  Space", i18n.t(tip))))
        .clicked()
    {
        act = TransportAction::PlayPause;
    }
    if b(ui, Icon::ChevronRight, "tl_next_frame") {
        act = TransportAction::NextFrame;
    }
    if b(ui, Icon::LastPage, "tl_last_frame") {
        act = TransportAction::ToEnd;
    }
    if opts.show_stop && b(ui, Icon::Stop, "tl_stop") {
        act = TransportAction::Stop;
    }
    if opts.show_keys && b(ui, Icon::KeyboardArrowRight, "tr_next_key") {
        act = TransportAction::NextKey;
    }
    ui.spacing_mut().item_spacing.x = space::SM;
    act
}

/// Monospace "frame / total · mm:ss:ff" readout in an inset well.
pub fn timecode(ui: &mut Ui, frame: i32, total: i32, fps: u32) -> egui::Response {
    let fps = fps.max(1) as i32;
    let f0 = (frame - 1).max(0);
    let secs = f0 / fps;
    let text = format!("{frame:>4} / {total}  ·  {:02}:{:02}:{:02}", secs / 60, secs % 60, f0 % fps);
    egui::Frame::none()
        .fill(theme::BG_INPUT())
        .rounding(radius::MD)
        .inner_margin(egui::Margin::symmetric(space::SM, space::XXS))
        .show(ui, |ui| {
            ui.set_min_height(size::CONTROL_SM - space::XXS * 2.0);
            ui.centered_and_justified(|ui| ui.label(egui::RichText::new(text).font(theme::font_mono_compact()).color(theme::TEXT_PRIMARY())))
                .inner
        })
        .inner
}
