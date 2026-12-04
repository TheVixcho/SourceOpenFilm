//! Playback through the default output device (rodio / cpal → ALSA or
//! PipeWire). Two independent voices: a one-shot preview (sound browsers) and
//! the Editor timeline, which plays every audio clip in sync with the playhead.
//! The device opens on first use, so the app runs fine without audio hardware.

use super::AudioClip;
use rodio::Source;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Preview {
    path: PathBuf,
    player: rodio::Player,
    duration_s: f32,
}

struct TimelineRun {
    players: Vec<rodio::Player>,
    /// Wall clock and playhead when the run started (detects jumps / loops).
    started: Instant,
    frame: f32,
    fps: f32,
    signature: u64,
}

pub struct AudioEngine {
    device: Option<rodio::MixerDeviceSink>,
    /// Why the output device could not be opened (shown in the UI).
    pub error: Option<String>,
    preview: Option<Preview>,
    timeline: Option<TimelineRun>,
    /// Master gain of the timeline voice (0..2).
    pub timeline_volume: f32,
    pub preview_volume: f32,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self {
            device: None,
            error: None,
            preview: None,
            timeline: None,
            timeline_volume: 1.0,
            preview_volume: 1.0,
        }
    }
}

fn open_source(path: &Path) -> Result<rodio::Decoder<std::io::BufReader<std::fs::File>>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    rodio::Decoder::try_from(file).map_err(|e| format!("{}: {e}", path.display()))
}

impl AudioEngine {
    fn mixer(&mut self) -> Option<&rodio::mixer::Mixer> {
        if self.device.is_none() && self.error.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut d) => {
                    d.log_on_drop(false);
                    self.device = Some(d);
                }
                Err(e) => self.error = Some(format!("Audio output unavailable: {e}")),
            }
        }
        self.device.as_ref().map(|d| d.mixer())
    }

    /// Play `path` from the start (stops the previous preview).
    pub fn play_preview(&mut self, path: &Path) -> Result<(), String> {
        self.stop_preview();
        let src = open_source(path)?;
        let duration_s = src
            .total_duration()
            .map(|d| d.as_secs_f32())
            .or_else(|| super::info_blocking(path).ok().map(|i| i.duration_s))
            .unwrap_or(0.0);
        let gain = self.preview_volume;
        if self.mixer().is_none() {
            return Err(self.error.clone().unwrap_or_default());
        }
        let Some(mixer) = self.device.as_ref().map(|d| d.mixer()) else {
            return Ok(());
        };
        let player = rodio::Player::connect_new(mixer);
        player.append(src.amplify(gain));
        self.preview = Some(Preview { path: path.to_path_buf(), player, duration_s });
        Ok(())
    }

    pub fn stop_preview(&mut self) {
        if let Some(p) = self.preview.take() {
            p.player.stop();
        }
    }

    /// `(file, position s, length s)` of the preview while it plays.
    pub fn preview_state(&mut self) -> Option<(PathBuf, f32, f32)> {
        let done = self.preview.as_ref().map(|p| p.player.empty()).unwrap_or(false);
        if done {
            self.preview = None;
        }
        self.preview
            .as_ref()
            .map(|p| (p.path.clone(), p.player.get_pos().as_secs_f32(), p.duration_s))
    }

    pub fn seek_preview(&mut self, pos_s: f32) {
        if let Some(p) = &self.preview {
            let _ = p.player.try_seek(Duration::from_secs_f32(pos_s.max(0.0)));
        }
    }

    pub fn stop_timeline(&mut self) {
        if let Some(run) = self.timeline.take() {
            for p in run.players {
                p.stop();
            }
        }
    }

    /// Keep the timeline voice in step with the Editor: call every frame.
    /// Starts every clip at the playhead when playback starts, and restarts
    /// when the playhead jumps (scrub while playing, loop) or the clips change.
    pub fn sync_timeline(&mut self, clips: &[AudioClip], root: &Path, playing: bool, frame: f32, fps: f32) {
        let fps = fps.max(1.0);
        if !playing || clips.is_empty() {
            self.stop_timeline();
            return;
        }
        let signature = clips_signature(clips, self.timeline_volume, fps);
        if let Some(run) = &self.timeline {
            let expected = run.frame + run.started.elapsed().as_secs_f32() * run.fps;
            let drift = (frame - expected).abs();
            if run.signature == signature && drift <= (0.2 * fps).max(3.0) {
                return;
            }
        }
        self.stop_timeline();
        let master = self.timeline_volume;
        let Some(mixer) = self.mixer() else {
            return;
        };
        let mut players = Vec::new();
        for c in clips.iter().filter(|c| !c.muted && c.gain > 0.0) {
            let rel_s = (frame - c.start_frame as f32) / fps;
            let len_s = c.len_frames() as f32 / fps;
            if rel_s >= len_s {
                continue;
            }
            let into = rel_s.max(0.0);
            let delay = Duration::from_secs_f32((-rel_s).max(0.0));
            let Ok(mut src) = open_source(&c.abs_path(root)) else {
                continue;
            };
            let start = c.offset_s + into;
            let take = Duration::from_secs_f32((len_s - into).max(0.0));
            let gain = c.gain * master;
            let player = rodio::Player::connect_new(mixer);
            if start <= 0.0 || src.try_seek(Duration::from_secs_f32(start)).is_ok() {
                player.append(src.take_duration(take).amplify(gain).delay(delay));
            } else {
                let skipped = src.skip_duration(Duration::from_secs_f32(start));
                player.append(skipped.take_duration(take).amplify(gain).delay(delay));
            }
            players.push(player);
        }
        self.timeline = Some(TimelineRun { players, started: Instant::now(), frame, fps, signature });
    }
}

fn clips_signature(clips: &[AudioClip], master: f32, fps: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    master.to_bits().hash(&mut h);
    fps.to_bits().hash(&mut h);
    for c in clips {
        c.path.hash(&mut h);
        c.start_frame.hash(&mut h);
        c.end_frame.hash(&mut h);
        c.offset_s.to_bits().hash(&mut h);
        c.gain.to_bits().hash(&mut h);
        c.muted.hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    /// Plays an extracted sound on the real output: `cargo test real_playback -- --ignored`.
    #[test]
    #[ignore]
    fn real_playback() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let file = root.join("assets/sounds/vo/haze/emote/haze_effort_dash_01.mp3");
        let mut e = super::AudioEngine::default();
        e.play_preview(&file).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
        let (_, pos, dur) = e.preview_state().expect("playing");
        eprintln!("pos {pos:.2}s / {dur:.2}s");
        assert!(pos > 0.1 && dur > 1.0, "{pos} {dur}");
    }
}
