//! Parts of deadlockrigs' `tools/handkeys.py` (GPL-3.0-or-later, release
//! 1.8.1) added on top of the region / key evaluator in `face_keys.rs`:
//! painted-eye looks and lid options (`fade`, `surface`), eye looks with
//! corrective combos and iris sizes, `hold`, `stick`, `ride` (with `own`),
//! the head's rest reshape (`rest`, `rest_iris`).
//!
//! Everything works on welded vertices in Blender axes (+x the hero's left,
//! −y forward, +z up, metres), like `Face`.

use super::{num, smoothstep, sub, vec3, Face};
use glam::{Quat, Vec2, Vec3};
use serde_json::Value;

/// Offsets per welded vertex.
pub(super) type Offsets = Vec<Vec3>;

const SIDES: [&str; 2] = ["Left", "Right"];

/// Unit vector of the smallest spread of `pts` (normal of their best plane).
fn plane_normal(pts: &[Vec3]) -> Vec3 {
    if pts.len() < 3 {
        return Vec3::Y;
    }
    let c = pts.iter().copied().sum::<Vec3>() / pts.len() as f32;
    let mut m = [[0.0_f64; 3]; 3];
    for p in pts {
        let d = (*p - c).to_array();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += d[i] as f64 * d[j] as f64;
            }
        }
    }
    // Jacobi eigen decomposition of the symmetric 3×3 covariance.
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let (mut p, mut q, mut big) = (0, 1, 0.0);
        for i in 0..3 {
            for j in (i + 1)..3 {
                if m[i][j].abs() > big {
                    big = m[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        if big < 1e-15 {
            break;
        }
        let theta = 0.5 * (m[q][q] - m[p][p]) / m[p][q];
        let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
        let t = if theta == 0.0 { 1.0 } else { t };
        let (c, s) = (1.0 / (t * t + 1.0).sqrt(), t / (t * t + 1.0).sqrt());
        let mut r = m;
        for k in 0..3 {
            r[k][p] = c * m[k][p] - s * m[k][q];
            r[k][q] = s * m[k][p] + c * m[k][q];
        }
        let mut r2 = r;
        for k in 0..3 {
            r2[p][k] = c * r[p][k] - s * r[q][k];
            r2[q][k] = s * r[p][k] + c * r[q][k];
        }
        m = r2;
        for k in 0..3 {
            let (a, b) = (v[k][p], v[k][q]);
            v[k][p] = c * a - s * b;
            v[k][q] = s * a + c * b;
        }
    }
    let i = (0..3).min_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap_or(2);
    Vec3::new(v[0][i] as f32, v[1][i] as f32, v[2][i] as f32).normalize_or(Vec3::Y)
}

impl Face<'_> {
    /// Per welded vertex: radius in the painted patch's ellipse (1 on its
    /// edge), infinite off the front skin (handkeys.py `painted_rho`).
    pub(super) fn painted_rho(&self, s: usize) -> Vec<f32> {
        let (Some([ru, rv, ..]), Some((c, _))) = (self.painted, self.eye_c[s]) else {
            return vec![f32::INFINITY; self.nw()];
        };
        (0..self.nw())
            .map(|i| {
                let on = self.skin[i] && self.p[i].y < c.y + 0.025;
                match (on, self.painted_uv(s, self.p[i])) {
                    (true, Some((u, v))) => (u / ru).hypot(v / rv),
                    _ => f32::INFINITY,
                }
            })
            .collect()
    }

    /// Gaze on a painted eye: the iris slides `du`, `dv` of its half axes in
    /// the patch's own plane; the rim stays put (handkeys.py `painted_slide`).
    fn painted_slide(&self, s: usize, du: f32, dv: f32) -> Offsets {
        let Some([ru, rv, ..]) = self.painted else { return vec![Vec3::ZERO; self.nw()] };
        let (along, across) = self.painted_axes(s);
        let rho = self.painted_rho(s);
        let near: Vec<Vec3> = (0..self.nw()).filter(|&i| rho[i] < 1.2).map(|i| self.p[i]).collect();
        let n = plane_normal(&near);
        let st: Vec2 = du * ru * along + dv * rv * across;
        let step = if n.y.abs() > 1e-4 { Vec3::new(st.x, -(n.x * st.x + n.z * st.y) / n.y, st.y) } else { Vec3::new(st.x, 0.0, st.y) };
        rho.iter().map(|&r| step * (1.0 - smoothstep(0.3, 1.0, r))).collect()
    }

    /// The four look keys of a painted eye (handkeys.py `painted_look`).
    pub(super) fn painted_look(&self, s: usize) -> Vec<(String, Offsets)> {
        let slide = self.spec["eyes"].get("slide").and_then(super::vec2).unwrap_or((0.38, 0.3));
        let (ou, uv) = slide;
        [("eyeLookUp", 0.0, uv), ("eyeLookDown", 0.0, -uv), ("eyeLookOut", ou, 0.0), ("eyeLookIn", -ou, 0.0)]
            .into_iter()
            .map(|(k, du, dv)| (format!("{k}{}", SIDES[s]), self.painted_slide(s, du, dv)))
            .collect()
    }

    /// Painted lid squash (handkeys.py `painted_lid`), fading out over the
    /// op's `fade` patch radii (default 1..1.9).
    pub(super) fn painted_lid(&self, s: usize, o: &Value, w: &[f32], t: f32) -> Offsets {
        let Some([_, rv, ..]) = self.painted else { return vec![Vec3::ZERO; self.nw()] };
        let (_, across) = self.painted_axes(s);
        let (f0, f1) = o.get("fade").and_then(super::vec2).unwrap_or((1.0, 1.9));
        let rho = self.painted_rho(s);
        let f = num(o, "close", 0.0);
        let upper = o.get("part").and_then(|v| v.as_str()).unwrap_or("upper") == "upper";
        (0..self.nw())
            .map(|i| {
                let Some((_, b)) = self.painted_uv(s, self.p[i]) else { return Vec3::ZERO };
                let fade = 1.0 - smoothstep(f0, f1, rho[i]);
                let dv = if upper { -f * (b + rv) } else { f * (rv - b) } * fade * w[i] * t;
                Vec3::new(across.x * dv, 0.0, across.y * dv)
            })
            .collect()
    }

    /// Lid "surface": a painted lid's moves in the patch plane slide along the
    /// rest skin's depth (handkeys.py `painted_surface`; the depth is
    /// interpolated from the nearest patch vertices instead of a Delaunay mesh).
    pub(super) fn painted_surface(&self, s: usize, out: &mut [Vec3]) {
        let rho = self.painted_rho(s);
        let moved: Vec<usize> = (0..self.nw()).filter(|&i| out[i].x.abs() + out[i].z.abs() > 0.0).collect();
        let Some(rmax) = moved.iter().map(|&i| rho[i]).filter(|r| r.is_finite()).reduce(f32::max) else { return };
        let src: Vec<(Vec2, f32)> = (0..self.nw())
            .filter(|&i| rho[i] < rmax + 0.3)
            .filter_map(|i| self.painted_uv(s, self.p[i]).map(|(u, v)| (Vec2::new(u, v), self.p[i].y)))
            .collect();
        if src.len() < 3 {
            return;
        }
        let depth = |q: Vec2| -> f32 {
            // Inverse-distance weighting of the 4 nearest patch vertices.
            let mut best: [(f32, f32); 4] = [(f32::INFINITY, 0.0); 4];
            for &(uv, y) in &src {
                let d = uv.distance_squared(q);
                if d < best[3].0 {
                    best[3] = (d, y);
                    best.sort_by(|a, b| a.0.total_cmp(&b.0));
                }
            }
            if best[0].0 < 1e-14 {
                return best[0].1;
            }
            let (mut sw, mut sy) = (0.0, 0.0);
            for (d, y) in best.iter().filter(|b| b.0.is_finite()) {
                let w = 1.0 / d.sqrt();
                sw += w;
                sy += w * y;
            }
            sy / sw.max(1e-12)
        };
        for &i in &moved {
            let (Some((u, v)), Some((u2, v2))) = (self.painted_uv(s, self.p[i]), self.painted_uv(s, self.p[i] + out[i])) else {
                continue;
            };
            let dy = depth(Vec2::new(u2, v2)) - depth(Vec2::new(u, v));
            out[i].y = if dy.is_finite() { dy } else { 0.0 };
        }
    }

    /// Look keys, corrective combos and iris sizes of a real eyeball
    /// (handkeys.py `eye_keys`). Also fills `rest` for `rest_iris`.
    pub(super) fn eye_keys(&self, rest: &mut [Vec3]) -> Vec<(String, Offsets)> {
        let cfg = &self.spec["eyes"];
        let mut out = Vec::new();
        if cfg.as_bool() == Some(false) {
            return out;
        }
        for s in 0..2 {
            let sx = if s == 0 { 1.0 } else { -1.0 };
            if self.is_painted(s) {
                if self.eye_c[s].is_some() {
                    out.extend(self.painted_look(s));
                }
                continue;
            }
            let (Some((c, _)), Some(m)) = (self.eye_c[s], self.ball[s].as_ref()) else { continue };
            let ball: Vec<usize> = (0..self.nw()).filter(|&i| m[i]).collect();
            let mut q: Vec<Vec3> = ball.iter().map(|&i| self.p[i]).collect();
            let g0 = cfg.get("gaze").and_then(vec3).unwrap_or(Vec3::new(0.0, -1.0, 0.0));
            let g = if s == 1 { super::mirror_point(g0) } else { g0 }.normalize_or(Vec3::NEG_Y);
            let mut pole = g;
            let side_key = if s == 0 { "L" } else { "R" };
            if let Some(a) = cfg.get("rest_iris").and_then(|r| r.get(side_key)).and_then(vec3) {
                // An iris painted off the ball's pole: turn it onto the gaze about +z.
                let a = a.normalize_or(g);
                let ang = g.y.atan2(g.x) - a.y.atan2(a.x);
                let rot = Quat::from_axis_angle(Vec3::Z, ang);
                for (k, &i) in ball.iter().enumerate() {
                    let turned = c + rot * (q[k] - c);
                    rest[i] = turned - q[k];
                    q[k] = turned;
                }
                pole = rot * a;
            }
            let k = g.cross(Vec3::Z).normalize_or(Vec3::X);
            let turn = |pts: &[Vec3], pitch: f32, yaw: f32| -> Vec<Vec3> {
                let r = Quat::from_axis_angle(Vec3::Z, yaw.to_radians()) * Quat::from_axis_angle(k, pitch.to_radians());
                pts.iter().map(|p| c + r * (*p - c)).collect()
            };
            let looks = [
                ("eyeLookUp", num(cfg, "up", 15.0), 0.0),
                ("eyeLookDown", -num(cfg, "down", 15.0), 0.0),
                ("eyeLookOut", 0.0, sx * num(cfg, "out", 22.0)),
                ("eyeLookIn", 0.0, -sx * num(cfg, "in", 22.0)),
            ];
            let full = |pitch: f32, yaw: f32| -> Offsets {
                let moved = turn(&q, pitch, yaw);
                let mut d = vec![Vec3::ZERO; self.nw()];
                for (k, &i) in ball.iter().enumerate() {
                    d[i] = moved[k] - q[k];
                }
                d
            };
            let name = SIDES[s];
            let single: Vec<Offsets> = looks.iter().map(|&(_, p, y)| full(p, y)).collect();
            for (i, (key, _, _)) in looks.iter().enumerate() {
                out.push((format!("{key}{name}"), single[i].clone()));
            }
            for up in [0usize, 1] {
                for across in [2usize, 3] {
                    let both = full(looks[up].1, looks[across].2);
                    let d: Offsets = (0..self.nw()).map(|i| both[i] - single[up][i] - single[across][i]).collect();
                    if d.iter().any(|v| v.abs().max_element() > 5e-4) {
                        out.push((format!("{}{name}_{}{name}", looks[up].0, looks[across].0), d));
                    }
                }
            }
            if cfg.get("iris").and_then(|v| v.as_bool()).unwrap_or(true) {
                out.extend(self.iris(&ball, &q, s, pole, c));
            }
        }
        out
    }

    /// `irisLarge` / `irisSmall`: the cap around the pole widens or narrows.
    fn iris(&self, ball: &[usize], q: &[Vec3], s: usize, pole: Vec3, c: Vec3) -> Vec<(String, Offsets)> {
        let (inner, outer) = (20.0_f32.to_radians(), 40.0_f32.to_radians());
        [("irisLarge", 1.3_f32), ("irisSmall", 0.75)]
            .into_iter()
            .map(|(key, k)| {
                let mut off = vec![Vec3::ZERO; self.nw()];
                for (j, &i) in ball.iter().enumerate() {
                    let d = q[j] - c;
                    let rho = d.length();
                    let u = d / rho.max(1e-9);
                    let alpha = u.dot(pole).clamp(-1.0, 1.0).acos();
                    let perp = (u - pole * u.dot(pole)).normalize_or_zero();
                    let fade = 1.0 - smoothstep(inner, outer, alpha);
                    let a2 = alpha * (1.0 + (k - 1.0) * fade);
                    let moved = c + (pole * a2.cos() + perp * a2.sin()) * rho;
                    off[i] = moved - q[j];
                }
                (format!("{key}{}", SIDES[s]), off)
            })
            .collect()
    }

    /// Spec `hold`: a region every key leaves still.
    pub(super) fn hold(&mut self, out: &mut [(String, Offsets)]) {
        let Some(h) = self.spec.get("hold").cloned() else { return };
        let keep: Vec<f32> = self.region(&h, None, false).into_iter().map(|w| 1.0 - w).collect();
        for (_, d) in out.iter_mut() {
            for (v, k) in d.iter_mut().zip(&keep) {
                *v *= *k;
            }
        }
    }

    /// Loose pieces in a `ride` region take the smoothed mean offsets of the
    /// nearest skin in `on` (handkeys.py `ride`); keys listed in `own` keep the
    /// piece's own moves on top.
    pub(super) fn ride(&mut self, out: &mut [(String, Offsets)], cfg: &Value) {
        let n = self.nw();
        let w = self.region(&cfg["region"], None, false);
        let idx: Vec<usize> = (0..n).filter(|&i| w[i] > 0.0 && !self.skin[i] && !self.balls[i]).collect();
        let on_w = self.region(&cfg["on"], None, false);
        let on: Vec<usize> = (0..n).filter(|&i| on_w[i] > 0.5 && self.skin[i]).collect();
        if idx.is_empty() || on.is_empty() {
            return;
        }
        let near = cfg.get("near").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
        let src: Vec<Vec<usize>> = idx
            .iter()
            .map(|&i| {
                let mut d: Vec<(f32, usize)> = on.iter().map(|&j| ((self.p[j] - self.p[i]).length_squared(), j)).collect();
                let k = near.min(d.len());
                d.select_nth_unstable_by(k - 1, |a, b| a.0.total_cmp(&b.0));
                d[..k].iter().map(|x| x.1).collect()
            })
            .collect();
        let pos: std::collections::HashMap<usize, usize> = idx.iter().enumerate().map(|(k, &i)| (i, k)).collect();
        let nb: Vec<Vec<usize>> = idx
            .iter()
            .map(|&i| self.adj[i].iter().filter_map(|&(j, _)| pos.get(&(j as usize)).copied()).collect())
            .collect();
        let own: Vec<String> = cfg
            .get("own")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).flat_map(|k| [sub(k, Some('L')), sub(k, Some('R'))]).collect())
            .unwrap_or_default();
        let smooth = cfg.get("smooth").and_then(|v| v.as_u64()).unwrap_or(4);
        for (name, d) in out.iter_mut() {
            let mut v: Vec<Vec3> = src.iter().map(|s| s.iter().map(|&j| d[j]).sum::<Vec3>() / s.len() as f32).collect();
            for _ in 0..smooth {
                let prev = v.clone();
                for k in 0..v.len() {
                    let deg = nb[k].len().max(1) as f32;
                    let avg = nb[k].iter().map(|&j| prev[j]).sum::<Vec3>() / deg;
                    v[k] = 0.5 * prev[k] + 0.5 * avg;
                }
            }
            let keep_own = own.iter().any(|o| o == name);
            for (k, &i) in idx.iter().enumerate() {
                d[i] = if keep_own { d[i] + v[k] * w[i] } else { d[i] + (v[k] - d[i]) * w[i] };
            }
        }
    }

    /// Spec `rest`: ops that reshape the head's rest (Celeste's smirk), each on
    /// the shape the ones before it left. Returns the total move.
    pub(super) fn rest_ops(&mut self) -> Offsets {
        let n = self.nw();
        let mut total = vec![Vec3::ZERO; n];
        let Some(ops) = self.spec.get("rest").and_then(|v| v.as_array()).cloned() else { return total };
        for o in ops {
            let d = if o.get("sym").and_then(|v| v.as_bool()).unwrap_or(false) {
                let l = self.op(&o, Some('L'), false, 1.0);
                let r = self.op(&o, Some('R'), true, 1.0);
                l.iter().zip(&r).map(|(a, b)| *a + *b).collect()
            } else {
                self.op(&o, None, false, 1.0)
            };
            for i in 0..n {
                self.p[i] += d[i];
                total[i] += d[i];
            }
            // Regions are measured on the new shape.
            self.cache.clear();
        }
        total
    }
}
