//! Color page (DaVinci Resolve style grading on the FINISHED Editor timeline).
//!
//! The grade never edits Editor data: it is a serial chain of corrector nodes
//! applied as the very last stage of the frame (viewport on the Color page and
//! Export capture). Every per-pixel color operation of the chain — LUTs,
//! Lift/Gamma/Gain/Offset, contrast/pivot, saturation, hue, white balance,
//! custom curves and HSL-qualified corrections — is baked on the CPU into one
//! 33³ 3D LUT that the post shader samples. Spatial effects (glow, sharpen,
//! vignette, grain) cannot live in a LUT and are summed across enabled nodes
//! into a few shader uniforms.

pub mod ui;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Edge length of the baked 3D LUT.
pub const LUT_SIZE: usize = 33;

/// One color wheel (Lift / Gamma / Gain / Offset): a chroma puck + a master value.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Wheel {
    /// Puck position inside the unit disk (x right, y up).
    pub puck: [f32; 2],
    /// Master (luminance) adjustment.
    pub master: f32,
}

impl Wheel {
    /// RGB offset produced by the puck: pushes toward the hue at the puck angle
    /// while keeping the average of the three channels at zero.
    pub fn chroma(&self) -> [f32; 3] {
        let [x, y] = self.puck;
        let mag = (x * x + y * y).sqrt().min(1.0);
        if mag < 1e-5 {
            return [0.0; 3];
        }
        // Hue angle: red at 0°, matching DaVinci's wheel (red top-right-ish).
        let ang = y.atan2(x);
        let h = (ang.to_degrees() + 360.0) % 360.0 / 360.0;
        let c = hsv_to_rgb(h, 1.0, 1.0);
        let mean = (c[0] + c[1] + c[2]) / 3.0;
        [(c[0] - mean) * mag, (c[1] - mean) * mag, (c[2] - mean) * mag]
    }

    pub fn is_neutral(&self) -> bool {
        self.puck == [0.0, 0.0] && self.master == 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Primaries {
    pub lift: Wheel,
    pub gamma: Wheel,
    pub gain: Wheel,
    pub offset: Wheel,
    pub exposure: f32,
    pub contrast: f32,
    pub pivot: f32,
    pub saturation: f32,
    /// Hue rotation in degrees.
    pub hue: f32,
    /// White balance: warm (+) / cool (-).
    pub temperature: f32,
    /// Magenta (+) / green (-).
    pub tint: f32,
}

impl Default for Primaries {
    fn default() -> Self {
        Self {
            lift: Wheel::default(),
            gamma: Wheel::default(),
            gain: Wheel::default(),
            offset: Wheel::default(),
            exposure: 0.0,
            contrast: 1.0,
            pivot: 0.435,
            saturation: 1.0,
            hue: 0.0,
            temperature: 0.0,
            tint: 0.0,
        }
    }
}

/// Custom curves: `[x, y]` control points in 0..1, sorted by x, endpoints kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curves {
    pub master: Vec<[f32; 2]>,
    pub red: Vec<[f32; 2]>,
    pub green: Vec<[f32; 2]>,
    pub blue: Vec<[f32; 2]>,
}

pub fn identity_curve() -> Vec<[f32; 2]> {
    vec![[0.0, 0.0], [1.0, 1.0]]
}

impl Default for Curves {
    fn default() -> Self {
        Self {
            master: identity_curve(),
            red: identity_curve(),
            green: identity_curve(),
            blue: identity_curve(),
        }
    }
}

/// HSL qualifier: limits the node's correction to a color range (like DaVinci's key).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Qualifier {
    pub enabled: bool,
    /// Hue center (degrees) and half-width (degrees).
    pub hue_center: f32,
    pub hue_width: f32,
    pub sat_low: f32,
    pub sat_high: f32,
    pub lum_low: f32,
    pub lum_high: f32,
    /// Edge softness (0..0.5).
    pub softness: f32,
    pub invert: bool,
    /// Show the key as a grayscale matte (Highlight mode).
    pub highlight: bool,
}

impl Default for Qualifier {
    fn default() -> Self {
        Self {
            enabled: false,
            hue_center: 20.0,
            hue_width: 25.0,
            sat_low: 0.15,
            sat_high: 1.0,
            lum_low: 0.05,
            lum_high: 0.95,
            softness: 0.1,
            invert: false,
            highlight: false,
        }
    }
}

/// Spatial (non-LUT) effects carried by a node.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct SpatialFx {
    pub glow: f32,
    pub glow_threshold: f32,
    pub sharpen: f32,
    pub vignette: f32,
    pub vignette_softness: f32,
    pub grain: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorNode {
    pub id: u64,
    pub label: String,
    pub enabled: bool,
    pub primaries: Primaries,
    pub curves: Curves,
    pub qualifier: Qualifier,
    /// Optional `.cube` LUT applied first inside the node.
    pub lut_path: Option<String>,
    pub lut_strength: f32,
    pub fx: SpatialFx,
    /// Node-level key/opacity (0..1) — mix of the node output over its input.
    pub opacity: f32,
}

impl ColorNode {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            label: String::new(),
            enabled: true,
            primaries: Primaries::default(),
            curves: Curves::default(),
            qualifier: Qualifier::default(),
            lut_path: None,
            lut_strength: 1.0,
            fx: SpatialFx {
                glow_threshold: 0.7,
                vignette_softness: 0.5,
                ..Default::default()
            },
            opacity: 1.0,
        }
    }

    pub fn display_label(&self, index: usize) -> String {
        if self.label.trim().is_empty() {
            format!("{:02}", index + 1)
        } else {
            format!("{:02} {}", index + 1, self.label.trim())
        }
    }
}

/// The whole grade: a serial node chain (stored in the `.sofedit.json` project).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorGrade {
    pub enabled: bool,
    pub nodes: Vec<ColorNode>,
    #[serde(default)]
    pub next_id: u64,
}

impl Default for ColorGrade {
    fn default() -> Self {
        Self {
            enabled: true,
            nodes: vec![ColorNode::new(1)],
            next_id: 2,
        }
    }
}

/// Baked GPU payload: RGB float LUT (r fastest, then g, then b) + spatial uniforms.
#[derive(Clone, Debug)]
pub struct BakedGrade {
    pub generation: u64,
    pub size: usize,
    pub data: Vec<f32>,
    pub fx: SpatialFx,
}

/// Loaded `.cube` 3D LUT.
#[derive(Clone, Debug)]
pub struct CubeLut {
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// RGB triplets, red fastest.
    pub data: Vec<[f32; 3]>,
}

impl CubeLut {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut size = 0usize;
        let mut dmin = [0.0f32; 3];
        let mut dmax = [1.0f32; 3];
        let mut data = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let head = parts.next().unwrap_or("");
            let nums = |p: std::str::SplitWhitespace| -> Vec<f32> { p.filter_map(|s| s.parse().ok()).collect() };
            match head {
                "TITLE" => {}
                "LUT_3D_SIZE" => size = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0),
                "LUT_1D_SIZE" => return Err("1D .cube LUTs are not supported (use a 3D LUT).".into()),
                "DOMAIN_MIN" => {
                    let v = nums(parts);
                    if v.len() == 3 {
                        dmin = [v[0], v[1], v[2]];
                    }
                }
                "DOMAIN_MAX" => {
                    let v = nums(parts);
                    if v.len() == 3 {
                        dmax = [v[0], v[1], v[2]];
                    }
                }
                _ => {
                    let first: f32 = head.parse().map_err(|_| format!("Unexpected line in .cube: {line}"))?;
                    let rest = nums(parts);
                    if rest.len() != 2 {
                        return Err(format!("Bad LUT row: {line}"));
                    }
                    data.push([first, rest[0], rest[1]]);
                }
            }
        }
        if !(2..=256).contains(&size) {
            return Err("Missing or invalid LUT_3D_SIZE.".into());
        }
        if data.len() != size * size * size {
            return Err(format!("LUT has {} rows, expected {}.", data.len(), size * size * size));
        }
        Ok(Self { size, domain_min: dmin, domain_max: dmax, data })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let txt = std::fs::read_to_string(path).map_err(|e| format!("Cannot read LUT {}: {e}", path.display()))?;
        Self::parse(&txt)
    }

    /// Trilinear sample.
    pub fn sample(&self, c: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let mut idx = [0usize; 3];
        let mut frac = [0.0f32; 3];
        for i in 0..3 {
            let span = (self.domain_max[i] - self.domain_min[i]).max(1e-6);
            let t = ((c[i] - self.domain_min[i]) / span).clamp(0.0, 1.0) * (n - 1) as f32;
            let i0 = (t.floor() as usize).min(n - 2);
            idx[i] = i0;
            frac[i] = t - i0 as f32;
        }
        let at = |r: usize, g: usize, b: usize| self.data[r + g * n + b * n * n];
        let mut out = [0.0f32; 3];
        for (dr, wr) in [(0, 1.0 - frac[0]), (1, frac[0])] {
            for (dg, wg) in [(0, 1.0 - frac[1]), (1, frac[1])] {
                for (db, wb) in [(0, 1.0 - frac[2]), (1, frac[2])] {
                    let w = wr * wg * wb;
                    if w == 0.0 {
                        continue;
                    }
                    let v = at(idx[0] + dr, idx[1] + dg, idx[2] + db);
                    for k in 0..3 {
                        out[k] += v[k] * w;
                    }
                }
            }
        }
        out
    }
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Returns (hue degrees 0..360, saturation 0..1, value 0..1).
pub fn rgb_to_hsv(c: [f32; 3]) -> (f32, f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if max == c[0] {
        60.0 * (((c[1] - c[2]) / d).rem_euclid(6.0))
    } else if max == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    let s = if max > 1e-6 { d / max } else { 0.0 };
    (h, s, max)
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Monotone cubic (Fritsch–Carlson) interpolation through sorted control points.
pub fn eval_curve(points: &[[f32; 2]], x: f32) -> f32 {
    let n = points.len();
    if n == 0 {
        return x;
    }
    if n == 1 {
        return points[0][1];
    }
    if x <= points[0][0] {
        return points[0][1];
    }
    if x >= points[n - 1][0] {
        return points[n - 1][1];
    }
    let mut d = vec![0.0f32; n - 1];
    for i in 0..n - 1 {
        let dx = (points[i + 1][0] - points[i][0]).max(1e-6);
        d[i] = (points[i + 1][1] - points[i][1]) / dx;
    }
    let mut m = vec![0.0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) * 0.5 };
    }
    for i in 0..n - 1 {
        if d[i].abs() < 1e-7 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
            continue;
        }
        let a = m[i] / d[i];
        let b = m[i + 1] / d[i];
        let s = a * a + b * b;
        if s > 9.0 {
            let t = 3.0 / s.sqrt();
            m[i] = t * a * d[i];
            m[i + 1] = t * b * d[i];
        }
    }
    let k = points.windows(2).position(|w| x >= w[0][0] && x <= w[1][0]).unwrap_or(n - 2);
    let (x0, y0) = (points[k][0], points[k][1]);
    let (x1, y1) = (points[k + 1][0], points[k + 1][1]);
    let h = (x1 - x0).max(1e-6);
    let t = (x - x0) / h;
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * y0 + h10 * h * m[k] + h01 * y1 + h11 * h * m[k + 1]
}

fn is_identity_curve(p: &[[f32; 2]]) -> bool {
    p.iter().all(|q| (q[0] - q[1]).abs() < 1e-6)
}

fn smooth_band(v: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    let s = soft.max(1e-4);
    let a = ((v - (lo - s)) / s).clamp(0.0, 1.0);
    let b = (((hi + s) - v) / s).clamp(0.0, 1.0);
    a.min(b)
}

impl Qualifier {
    /// Key value 0..1 for an input color.
    pub fn key(&self, c: [f32; 3]) -> f32 {
        let (h, s, _v) = rgb_to_hsv(c);
        let l = luma(c);
        let dh = ((h - self.hue_center + 540.0).rem_euclid(360.0) - 180.0).abs();
        let soft_deg = self.softness * 180.0;
        let hk = if self.hue_width >= 180.0 {
            1.0
        } else {
            (1.0 - (dh - self.hue_width) / soft_deg.max(1e-3)).clamp(0.0, 1.0)
        };
        let sk = smooth_band(s, self.sat_low, self.sat_high, self.softness);
        let lk = smooth_band(l, self.lum_low, self.lum_high, self.softness);
        let k = hk * sk * lk;
        if self.invert {
            1.0 - k
        } else {
            k
        }
    }
}

/// Context-resolved per-node data needed during baking (loaded LUT files).
pub struct NodeEval<'a> {
    pub node: &'a ColorNode,
    pub lut: Option<&'a CubeLut>,
}

fn apply_primaries(p: &Primaries, mut c: [f32; 3]) -> [f32; 3] {
    let ex = 2f32.powf(p.exposure);
    // White balance as channel gains (normalized to keep luminance roughly stable).
    let wb = [1.0 + p.temperature * 0.10 + p.tint * 0.05, 1.0 - p.tint * 0.10, 1.0 - p.temperature * 0.10 + p.tint * 0.05];
    let lift_c = p.lift.chroma();
    let gamma_c = p.gamma.chroma();
    let gain_c = p.gain.chroma();
    let off_c = p.offset.chroma();
    for i in 0..3 {
        let mut v = c[i] * ex * wb[i];
        v += p.offset.master + off_c[i] * 0.25;
        let lift = p.lift.master + lift_c[i] * 0.25;
        let gain = 1.0 + p.gain.master + gain_c[i] * 0.5;
        v = gain * (v + lift * (1.0 - v));
        let gamma = (1.0 + p.gamma.master + gamma_c[i] * 0.5).max(0.05);
        v = v.max(0.0).powf(1.0 / gamma);
        v = (v - p.pivot) * p.contrast + p.pivot;
        c[i] = v;
    }
    if p.hue.abs() > 1e-4 {
        // Rotate chroma in YIQ space.
        let (y, i, q) = (
            0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2],
            0.596 * c[0] - 0.274 * c[1] - 0.322 * c[2],
            0.211 * c[0] - 0.523 * c[1] + 0.312 * c[2],
        );
        let (s, co) = p.hue.to_radians().sin_cos();
        let (i2, q2) = (i * co - q * s, i * s + q * co);
        c = [
            y + 0.956 * i2 + 0.621 * q2,
            y - 0.272 * i2 - 0.647 * q2,
            y - 1.106 * i2 + 1.703 * q2,
        ];
    }
    let l = luma(c);
    for v in &mut c {
        *v = l + (*v - l) * p.saturation;
    }
    c
}

fn apply_curves(cv: &Curves, mut c: [f32; 3]) -> [f32; 3] {
    if !is_identity_curve(&cv.master) {
        for v in &mut c {
            *v = eval_curve(&cv.master, v.clamp(0.0, 1.0));
        }
    }
    for (i, pts) in [&cv.red, &cv.green, &cv.blue].into_iter().enumerate() {
        if !is_identity_curve(pts) {
            c[i] = eval_curve(pts, c[i].clamp(0.0, 1.0));
        }
    }
    c
}

/// Evaluate one node on one color.
pub fn eval_node(ne: &NodeEval, input: [f32; 3]) -> [f32; 3] {
    let n = ne.node;
    let mut c = input;
    if let Some(lut) = ne.lut {
        let l = lut.sample(c);
        let s = n.lut_strength.clamp(0.0, 1.0);
        for i in 0..3 {
            c[i] += (l[i] - c[i]) * s;
        }
    }
    c = apply_primaries(&n.primaries, c);
    c = apply_curves(&n.curves, c);
    let mut key = n.opacity.clamp(0.0, 1.0);
    if n.qualifier.enabled {
        let k = n.qualifier.key(input);
        if n.qualifier.highlight {
            return [k, k, k];
        }
        key *= k;
    }
    [
        input[0] + (c[0] - input[0]) * key,
        input[1] + (c[1] - input[1]) * key,
        input[2] + (c[2] - input[2]) * key,
    ]
}

/// Evaluate the full serial chain on one color (clamped to display range between nodes,
/// like a display-referred node pipeline).
pub fn eval_chain(nodes: &[NodeEval], c: [f32; 3]) -> [f32; 3] {
    let mut c = c;
    for ne in nodes {
        if !ne.node.enabled {
            continue;
        }
        c = eval_node(ne, c);
        for v in &mut c {
            *v = v.clamp(0.0, 1.0);
        }
    }
    c
}

/// Loaded `.cube` cache keyed by path so rebakes don't re-parse files.
#[derive(Default)]
pub struct LutCache {
    entries: Vec<(PathBuf, Result<Arc<CubeLut>, String>)>,
}

impl LutCache {
    pub fn get(&mut self, path: &Path) -> Result<Arc<CubeLut>, String> {
        if let Some((_, r)) = self.entries.iter().find(|(p, _)| p == path) {
            return r.clone();
        }
        let r = CubeLut::load(path).map(Arc::new);
        self.entries.push((path.to_path_buf(), r.clone()));
        r
    }
}

impl ColorGrade {
    pub fn add_node_after(&mut self, idx: Option<usize>) -> usize {
        if self.next_id == 0 {
            self.next_id = self.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        }
        let node = ColorNode::new(self.next_id);
        self.next_id += 1;
        let at = idx.map(|i| (i + 1).min(self.nodes.len())).unwrap_or(self.nodes.len());
        self.nodes.insert(at, node);
        at
    }

    pub fn duplicate(&mut self, idx: usize) -> Option<usize> {
        let mut n = self.nodes.get(idx)?.clone();
        if self.next_id == 0 {
            self.next_id = self.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        }
        n.id = self.next_id;
        self.next_id += 1;
        self.nodes.insert(idx + 1, n);
        Some(idx + 1)
    }

    /// Bake the chain into a LUT + summed spatial effects. `lut_errors` receives
    /// one message per `.cube` that failed to load.
    pub fn bake(&self, generation: u64, cache: &mut LutCache, lut_errors: &mut Vec<String>) -> BakedGrade {
        let mut luts: Vec<Option<Arc<CubeLut>>> = Vec::with_capacity(self.nodes.len());
        for n in &self.nodes {
            luts.push(match n.lut_path.as_deref().filter(|p| !p.is_empty()) {
                Some(p) => match cache.get(Path::new(p)) {
                    Ok(l) => Some(l),
                    Err(e) => {
                        lut_errors.push(e);
                        None
                    }
                },
                None => None,
            });
        }
        let evals: Vec<NodeEval> = self
            .nodes
            .iter()
            .zip(luts.iter())
            .map(|(node, l)| NodeEval { node, lut: l.as_deref() })
            .collect();
        let n = LUT_SIZE;
        let mut data = Vec::with_capacity(n * n * n * 3);
        let inv = 1.0 / (n - 1) as f32;
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let out = eval_chain(&evals, [r as f32 * inv, g as f32 * inv, b as f32 * inv]);
                    data.extend_from_slice(&out);
                }
            }
        }
        let mut fx = SpatialFx::default();
        let mut thr_sum = 0.0;
        let mut thr_w = 0.0;
        let mut soft_sum = 0.0;
        let mut soft_w = 0.0;
        for nd in self.nodes.iter().filter(|n| n.enabled) {
            let o = nd.opacity.clamp(0.0, 1.0);
            fx.glow += nd.fx.glow * o;
            fx.sharpen += nd.fx.sharpen * o;
            fx.vignette += nd.fx.vignette * o;
            fx.grain += nd.fx.grain * o;
            if nd.fx.glow > 0.0 {
                thr_sum += nd.fx.glow_threshold * nd.fx.glow;
                thr_w += nd.fx.glow;
            }
            if nd.fx.vignette > 0.0 {
                soft_sum += nd.fx.vignette_softness * nd.fx.vignette;
                soft_w += nd.fx.vignette;
            }
        }
        fx.glow_threshold = if thr_w > 0.0 { thr_sum / thr_w } else { 0.7 };
        fx.vignette_softness = if soft_w > 0.0 { soft_sum / soft_w } else { 0.5 };
        fx.glow = fx.glow.min(3.0);
        fx.sharpen = fx.sharpen.min(3.0);
        fx.vignette = fx.vignette.min(1.0);
        fx.grain = fx.grain.min(1.0);
        BakedGrade { generation, size: n, data, fx }
    }
}

/// Live state for the Color page (UI selection + bake bookkeeping).
pub struct ColorState {
    pub grade: ColorGrade,
    pub selected: usize,
    pub palette: ui::Palette,
    pub curve_channel: usize,
    /// Before/after wipe position (0 = off). Left of the line shows the ungraded image.
    pub wipe: f32,
    pub wipe_enabled: bool,
    pub generation: u64,
    /// Last grade that was baked (to detect edits cheaply).
    baked_from: Option<ColorGrade>,
    pub baked: Option<Arc<BakedGrade>>,
    pub lut_cache: LutCache,
    pub lut_errors: Vec<String>,
    pub preset_name: String,
    pub presets: Vec<PathBuf>,
    pub drag_node: Option<usize>,
}

impl Default for ColorState {
    fn default() -> Self {
        Self {
            grade: ColorGrade::default(),
            selected: 0,
            palette: ui::Palette::Primaries,
            curve_channel: 0,
            wipe: 0.5,
            wipe_enabled: false,
            generation: 0,
            baked_from: None,
            baked: None,
            lut_cache: LutCache::default(),
            lut_errors: Vec::new(),
            preset_name: String::new(),
            presets: Vec::new(),
            drag_node: None,
        }
    }
}

impl ColorState {
    /// Rebake the GPU payload when the grade changed. Returns the current bake.
    pub fn ensure_baked(&mut self) -> Option<Arc<BakedGrade>> {
        if self.baked_from.as_ref() != Some(&self.grade) {
            self.generation = self.generation.wrapping_add(1);
            self.lut_errors.clear();
            let baked = self.grade.bake(self.generation, &mut self.lut_cache, &mut self.lut_errors);
            self.baked = Some(Arc::new(baked));
            self.baked_from = Some(self.grade.clone());
        }
        self.baked.clone()
    }

    pub fn set_grade(&mut self, grade: ColorGrade) {
        self.grade = grade;
        if self.grade.nodes.is_empty() {
            self.grade = ColorGrade::default();
        }
        self.selected = 0;
    }

    pub fn presets_dir(root: &Path) -> PathBuf {
        root.join("scenes").join("color_presets")
    }

    pub fn refresh_presets(&mut self, root: &Path) {
        let mut v: Vec<PathBuf> = std::fs::read_dir(Self::presets_dir(root))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.to_string_lossy().ends_with(".sofgrade.json"))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        self.presets = v;
    }

    pub fn save_preset(&mut self, root: &Path) -> Result<PathBuf, String> {
        let name = if self.preset_name.trim().is_empty() { "grade" } else { self.preset_name.trim() };
        let slug = crate::backgrounds::slugify(name);
        let dir = Self::presets_dir(root);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{slug}.sofgrade.json"));
        let txt = serde_json::to_string_pretty(&self.grade).map_err(|e| e.to_string())?;
        std::fs::write(&path, txt).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        self.refresh_presets(root);
        Ok(path)
    }

    pub fn load_preset(&mut self, path: &Path) -> Result<(), String> {
        let txt = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let g: ColorGrade = serde_json::from_str(&txt).map_err(|e| format!("Invalid grade preset: {e}"))?;
        self.set_grade(g);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_default(nodes: &[ColorNode], c: [f32; 3]) -> [f32; 3] {
        let ev: Vec<NodeEval> = nodes.iter().map(|node| NodeEval { node, lut: None }).collect();
        eval_chain(&ev, c)
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 2e-3)
    }

    #[test]
    fn default_node_is_identity() {
        let n = ColorNode::new(1);
        for c in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.2, 0.5, 0.8], [0.9, 0.1, 0.4]] {
            assert!(close(eval_default(&[n.clone()], c), c), "{c:?}");
        }
    }

    #[test]
    fn baked_default_grade_is_identity_lut() {
        let g = ColorGrade::default();
        let baked = g.bake(1, &mut LutCache::default(), &mut Vec::new());
        assert_eq!(baked.data.len(), LUT_SIZE * LUT_SIZE * LUT_SIZE * 3);
        let n = LUT_SIZE;
        let at = |r: usize, gg: usize, b: usize| {
            let i = (r + gg * n + b * n * n) * 3;
            [baked.data[i], baked.data[i + 1], baked.data[i + 2]]
        };
        let inv = 1.0 / (n - 1) as f32;
        for (r, gg, b) in [(0, 0, 0), (32, 32, 32), (5, 17, 29), (32, 0, 9)] {
            assert!(close(at(r, gg, b), [r as f32 * inv, gg as f32 * inv, b as f32 * inv]));
        }
    }

    #[test]
    fn gain_and_lift_move_whites_and_blacks() {
        let mut n = ColorNode::new(1);
        n.primaries.gain.master = -0.2;
        let w = eval_default(&[n.clone()], [1.0, 1.0, 1.0]);
        assert!((w[0] - 0.8).abs() < 1e-3);
        let mut n = ColorNode::new(1);
        n.primaries.lift.master = 0.1;
        let b = eval_default(&[n], [0.0, 0.0, 0.0]);
        assert!((b[0] - 0.1).abs() < 1e-3);
    }

    #[test]
    fn disabled_node_is_bypassed_and_saturation_zero_is_gray() {
        let mut n = ColorNode::new(1);
        n.primaries.saturation = 0.0;
        let g = eval_default(&[n.clone()], [0.9, 0.1, 0.1]);
        assert!((g[0] - g[1]).abs() < 1e-4 && (g[1] - g[2]).abs() < 1e-4);
        n.enabled = false;
        assert!(close(eval_default(&[n], [0.9, 0.1, 0.1]), [0.9, 0.1, 0.1]));
    }

    #[test]
    fn wheel_chroma_pushes_toward_hue() {
        let w = Wheel { puck: [1.0, 0.0], master: 0.0 };
        let c = w.chroma();
        assert!(c[0] > 0.0 && c[1] < 0.0 && c[2] < 0.0);
        assert!((c[0] + c[1] + c[2]).abs() < 1e-5);
    }

    #[test]
    fn curve_passes_through_points_and_is_monotone() {
        let pts = vec![[0.0, 0.0], [0.25, 0.15], [0.75, 0.85], [1.0, 1.0]];
        assert!((eval_curve(&pts, 0.25) - 0.15).abs() < 1e-5);
        assert!((eval_curve(&pts, 0.75) - 0.85).abs() < 1e-5);
        let mut prev = -1.0;
        for i in 0..=100 {
            let v = eval_curve(&pts, i as f32 / 100.0);
            assert!(v >= prev - 1e-5);
            prev = v;
        }
    }

    #[test]
    fn qualifier_limits_correction_to_selected_hue() {
        let mut n = ColorNode::new(1);
        n.qualifier.enabled = true;
        n.qualifier.hue_center = 0.0; // reds
        n.qualifier.hue_width = 20.0;
        n.qualifier.softness = 0.05;
        n.primaries.saturation = 0.0;
        let red = eval_default(&[n.clone()], [0.8, 0.1, 0.1]);
        let blue = eval_default(&[n], [0.1, 0.1, 0.8]);
        assert!((red[0] - red[1]).abs() < 0.05, "red should be desaturated: {red:?}");
        assert!(close(blue, [0.1, 0.1, 0.8]), "blue untouched: {blue:?}");
    }

    #[test]
    fn cube_lut_parses_and_samples() {
        let mut txt = String::from("TITLE \"invert\"\nLUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    txt.push_str(&format!("{} {} {}\n", 1 - r, 1 - g, 1 - b));
                }
            }
        }
        let lut = CubeLut::parse(&txt).unwrap();
        assert!(close(lut.sample([0.25, 0.5, 1.0]), [0.75, 0.5, 0.0]));
        assert!(CubeLut::parse("LUT_3D_SIZE 2\n0 0 0\n").is_err());
    }
}
