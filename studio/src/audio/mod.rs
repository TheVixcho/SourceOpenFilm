//! Audio: game sounds and dialogue from the cloned VPK (`catalog`), playback
//! through the system output (`engine`, rodio + pure-Rust decoders), and the
//! Editor's audio clips (placed on the timeline, mixed into video exports by
//! ffmpeg).

pub mod catalog;
pub mod engine;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Audio file extensions the app plays and imports.
pub const AUDIO_EXTS: [&str; 4] = ["mp3", "wav", "ogg", "flac"];

pub fn is_audio_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

fn one() -> f32 {
    1.0
}

/// One sound on the Editor timeline. Frames follow the timeline (frame 1 =
/// time 0); `offset_s` is how much of the file's start was trimmed away.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AudioClip {
    pub id: u64,
    /// Project-relative path when the file is inside the project, else absolute.
    pub path: String,
    pub name: String,
    pub start_frame: i32,
    /// Exclusive end: the clip covers `[start_frame, end_frame)`.
    pub end_frame: i32,
    #[serde(default)]
    pub offset_s: f32,
    /// Length of the whole file in seconds.
    pub source_s: f32,
    #[serde(default = "one")]
    pub gain: f32,
    #[serde(default)]
    pub muted: bool,
    /// Audio lane (row) of the clip on the timeline.
    #[serde(default)]
    pub lane: u32,
}

impl AudioClip {
    pub fn abs_path(&self, root: &Path) -> PathBuf {
        let p = PathBuf::from(&self.path);
        if p.is_absolute() {
            p
        } else {
            root.join(p)
        }
    }

    pub fn len_frames(&self) -> i32 {
        (self.end_frame - self.start_frame).max(1)
    }

    /// Longest the clip can be (from its offset to the end of the file).
    pub fn max_len_frames(&self, fps: f32) -> i32 {
        (((self.source_s - self.offset_s).max(0.0) * fps).round() as i32).max(1)
    }
}

static PROJECT_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Remember the project root (set once at startup) so clip paths resolve anywhere.
pub fn set_project_root(root: &Path) {
    let _ = PROJECT_ROOT.set(root.to_path_buf());
}

pub fn project_root() -> PathBuf {
    PROJECT_ROOT.get().cloned().unwrap_or_default()
}

/// Store a path relative to `root` when it is inside it.
pub fn project_relative(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Decoded summary of a file: length and a peak envelope for the waveform.
#[derive(Debug)]
pub struct AudioInfo {
    pub duration_s: f32,
    /// Peak amplitude (0..1) per bucket of `1 / PEAKS_PER_S` seconds.
    pub peaks: Vec<f32>,
}

pub const PEAKS_PER_S: f32 = 50.0;

/// Decode `path` fully (pure Rust, symphonia) and measure it.
pub fn analyze(path: &Path) -> Result<AudioInfo, String> {
    use rodio::Source;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dec = rodio::Decoder::try_from(file).map_err(|e| format!("{}: {e}", path.display()))?;
    let ch = dec.channels().get().max(1) as usize;
    let rate = dec.sample_rate().get().max(1) as f32;
    let per_bucket = ((rate / PEAKS_PER_S).round() as usize).max(1) * ch;
    let mut peaks = Vec::new();
    let (mut n, mut peak, mut total) = (0usize, 0.0f32, 0usize);
    for s in dec {
        peak = peak.max((s as f32).abs());
        n += 1;
        total += 1;
        if n == per_bucket {
            peaks.push(peak.min(1.0));
            n = 0;
            peak = 0.0;
        }
    }
    if n > 0 {
        peaks.push(peak.min(1.0));
    }
    Ok(AudioInfo { duration_s: total as f32 / ch as f32 / rate, peaks })
}

#[derive(Default)]
struct InfoCache {
    done: HashMap<PathBuf, Option<Arc<AudioInfo>>>,
    pending: HashSet<PathBuf>,
}

fn cache() -> &'static Mutex<InfoCache> {
    static C: OnceLock<Mutex<InfoCache>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Measured info of `path`, decoding it now when not cached yet.
pub fn info_blocking(path: &Path) -> Result<Arc<AudioInfo>, String> {
    if let Some(Some(i)) = cache().lock().unwrap().done.get(path) {
        return Ok(Arc::clone(i));
    }
    let info = Arc::new(analyze(path)?);
    cache().lock().unwrap().done.insert(path.to_path_buf(), Some(Arc::clone(&info)));
    Ok(info)
}

/// Cached info of `path`, or `None` while it is decoded on a background thread
/// (for waveforms; never blocks the UI).
pub fn info_async(path: &Path) -> Option<Arc<AudioInfo>> {
    let mut c = cache().lock().unwrap();
    if let Some(i) = c.done.get(path) {
        return i.clone();
    }
    if c.pending.insert(path.to_path_buf()) {
        let p = path.to_path_buf();
        std::thread::spawn(move || {
            let info = analyze(&p).ok().map(Arc::new);
            let mut c = cache().lock().unwrap();
            c.pending.remove(&p);
            c.done.insert(p, info);
        });
    }
    None
}

/// One clip prepared for the ffmpeg mix of a video export.
#[derive(Clone, Debug, PartialEq)]
pub struct MixInput {
    pub path: PathBuf,
    /// Where the clip starts in the exported video.
    pub delay_s: f32,
    /// Where to start reading the file.
    pub offset_s: f32,
    pub dur_s: f32,
    pub gain: f32,
}

/// Clips audible in an export of the frames `[first_frame, last_frame]`.
pub fn mix_inputs(clips: &[AudioClip], root: &Path, first_frame: i32, last_frame: i32, fps: f32) -> Vec<MixInput> {
    let fps = fps.max(1.0);
    let end_s = (last_frame - first_frame + 1) as f32 / fps;
    clips
        .iter()
        .filter(|c| !c.muted && c.gain > 0.0)
        .filter_map(|c| {
            let start_s = (c.start_frame - first_frame) as f32 / fps;
            let len_s = c.len_frames() as f32 / fps;
            let cut = (-start_s).max(0.0);
            let delay_s = start_s.max(0.0);
            let dur_s = (len_s - cut).min(end_s - delay_s);
            (dur_s > 0.0).then(|| MixInput {
                path: c.abs_path(root),
                delay_s,
                offset_s: c.offset_s + cut,
                dur_s,
                gain: c.gain,
            })
        })
        .collect()
}

/// ffmpeg input arguments of `inputs`: each file is trimmed at the input
/// (`-ss offset -t dur`; `atrim` + `adelay` on several inputs loses audio on
/// ffmpeg 9).
pub fn mix_input_args(inputs: &[MixInput]) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = Vec::new();
    for m in inputs {
        a.extend(["-ss".into(), format!("{:.4}", m.offset_s).into(), "-t".into(), format!("{:.4}", m.dur_s).into(), "-i".into()]);
        a.push(m.path.clone().into_os_string());
    }
    a
}

/// ffmpeg filter that delays and mixes `inputs` (ffmpeg inputs
/// `first_index..`, already trimmed by [`mix_input_args`]) into `[aout]`,
/// padded with silence to `total_s`; cut the output with `-t total_s`
/// (`-shortest` drops the audio with image-sequence inputs).
pub fn mix_filter(inputs: &[MixInput], first_index: usize, total_s: f32) -> String {
    let mut f = String::new();
    for (i, m) in inputs.iter().enumerate() {
        let ms = (m.delay_s * 1000.0).round() as i64;
        f.push_str(&format!("[{}:a]volume={:.3},adelay={ms}:all=1[a{i}];", first_index + i, m.gain));
    }
    for i in 0..inputs.len() {
        f.push_str(&format!("[a{i}]"));
    }
    f.push_str(&format!(
        "amix=inputs={}:normalize=0:duration=longest,apad=whole_dur={total_s:.4}[aout]",
        inputs.len()
    ));
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(start: i32, end: i32, offset: f32) -> AudioClip {
        AudioClip {
            id: 1,
            path: "assets/sounds/a.mp3".into(),
            name: "a".into(),
            start_frame: start,
            end_frame: end,
            offset_s: offset,
            source_s: 10.0,
            gain: 1.0,
            muted: false,
            lane: 0,
        }
    }

    #[test]
    fn mix_inputs_place_and_trim() {
        let root = Path::new("/r");
        // Starts at frame 31 @30fps = 1 s into the video, 2 s long.
        let m = mix_inputs(&[clip(31, 91, 0.5)], root, 1, 300, 30.0);
        assert_eq!(m.len(), 1);
        assert!((m[0].delay_s - 1.0).abs() < 1e-4);
        assert!((m[0].dur_s - 2.0).abs() < 1e-4);
        assert!((m[0].offset_s - 0.5).abs() < 1e-4);
        assert_eq!(m[0].path, PathBuf::from("/r/assets/sounds/a.mp3"));
        // Cut by the end of the export.
        let m = mix_inputs(&[clip(31, 91, 0.0)], root, 1, 45, 30.0);
        assert!((m[0].dur_s - 0.5).abs() < 1e-4);
        // Muted / outside clips are dropped.
        let mut c = clip(31, 91, 0.0);
        c.muted = true;
        assert!(mix_inputs(&[c, clip(400, 420, 0.0)], root, 1, 300, 30.0).is_empty());
    }

    #[test]
    fn filter_mixes_every_input() {
        let a = MixInput { path: "a".into(), delay_s: 1.0, offset_s: 0.0, dur_s: 2.0, gain: 1.0 };
        let f = mix_filter(&[a.clone(), a.clone()], 1, 3.0);
        assert!(f.starts_with("[1:a]volume=1.000,adelay=1000:all=1[a0];[2:a]"));
        assert!(f.ends_with("[a0][a1]amix=inputs=2:normalize=0:duration=longest,apad=whole_dur=3.0000[aout]"));
        let args: Vec<String> = mix_input_args(&[a]).iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["-ss", "0.0000", "-t", "2.0000", "-i", "a"]);
    }

    #[test]
    fn clip_lengths() {
        let c = clip(10, 40, 4.0);
        assert_eq!(c.len_frames(), 30);
        assert_eq!(c.max_len_frames(30.0), 180);
        assert!(is_audio_file(Path::new("x/Y.MP3")) && !is_audio_file(Path::new("x.png")));
    }
}
