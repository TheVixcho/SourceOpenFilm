//! The mouth parts of deadlockrigs' `tools/handkeys.py` and `tools/keys.py`
//! (GPL-3.0-or-later, release 1.8.1): in-between `_mid` keys, the dark mouth
//! interior (`bag`, with `stick`), and a generated tongue for heads that have
//! none (`tongue`: keys.py's `tongue_profile` / `tongue_tube`, placed by the
//! spec, with its `tongueOut` / `tongueOut_mid` moves).
//!
//! Welded vertices in Blender axes (+x the hero's left, −y forward, +z up,
//! metres), like `Face`.

use super::extras::Offsets;
use super::{num, smoothstep, sub, Face};
use glam::Vec3;
use serde_json::Value;

/// A generated tongue: vertices, triangles and its offsets per key.
pub(super) struct Tongue {
    pub co: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    pub keys: Vec<(String, Offsets)>,
}

/// Nearest hit (distance, triangle) of a ray between `min_t` and `max_t`
/// (Möller–Trumbore), as keys.py's `ray_cast`.
pub(super) fn ray_cast(o: Vec3, d: Vec3, tris: &[[Vec3; 3]], max_t: f32, min_t: f32) -> Option<(f32, usize)> {
    let mut best: Option<(f32, usize)> = None;
    for (i, t) in tris.iter().enumerate() {
        let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
        let pv = d.cross(e2);
        let det = e1.dot(pv);
        if det.abs() <= 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let tv = o - t[0];
        let u = tv.dot(pv) * inv;
        if u < 0.0 || u > 1.0 {
            continue;
        }
        let qv = tv.cross(e1);
        let v = d.dot(qv) * inv;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let dist = e2.dot(qv) * inv;
        if dist > min_t && dist < max_t && best.map_or(true, |(b, _)| dist < b) {
            best = Some((dist, i));
        }
    }
    best
}

/// Width along a tongue (u 0 tip .. 1 root): rounded tip, full width behind it.
fn tongue_profile(u: f32) -> f32 {
    (1.0 - (1.0 - (u / 0.16).min(1.0)).powi(2)).clamp(0.0, 1.0).sqrt().powf(0.7)
}

/// A closed tube of rings at `ys` (centre height `cz`, half width `hw`, half
/// height `hh`). Returns vertices, triangles and u per vertex.
fn tongue_tube(ys: &[f32], cz: &[f32], hw: &[f32], hh: &[f32], u: &[f32], n_ring: usize, tip_gap: f32, root_gap: f32) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<f32>) {
    let n = ys.len();
    let mut co = vec![Vec3::new(0.0, ys[0] - tip_gap, cz[0])];
    let mut uu = vec![0.0];
    for i in 1..n {
        for j in 0..n_ring {
            let a = std::f32::consts::TAU * j as f32 / n_ring as f32;
            let (sa, ca) = a.sin_cos();
            // flatter on top, rounder underneath
            let sz = sa.signum() * sa.abs().powf(if sa > 0.0 { 0.6 } else { 1.0 });
            co.push(Vec3::new(hw[i] * ca, ys[i], cz[i] + hh[i] * sz));
            uu.push(u[i]);
        }
    }
    co.push(Vec3::new(0.0, ys[n - 1] + root_gap, cz[n - 1]));
    uu.push(1.0);
    let nr = n - 1;
    let last_v = (co.len() - 1) as u32;
    let mut tris = Vec::new();
    for j in 0..n_ring {
        let k = (j + 1) % n_ring;
        tris.push([0, 1 + j as u32, 1 + k as u32]);
        for i in 0..nr - 1 {
            let (a0, a1) = ((1 + i * n_ring + j) as u32, (1 + i * n_ring + k) as u32);
            let (b0, b1) = (a0 + n_ring as u32, a1 + n_ring as u32);
            tris.push([a0, b1, a1]);
            tris.push([a0, b0, b1]);
        }
        let last = (1 + (nr - 1) * n_ring) as u32;
        tris.push([last + j as u32, last_v, last + k as u32]);
    }
    (co, tris, uu)
}

impl<'s> Face<'s> {
    fn skin_tris(&self, tris: &[[u32; 3]]) -> Vec<[u32; 3]> {
        tris.iter().copied().filter(|t| self.skin[t[0] as usize]).collect()
    }

    fn tri_co(&self, tris: &[[u32; 3]]) -> Vec<[Vec3; 3]> {
        tris.iter().map(|t| t.map(|i| self.p[i as usize])).collect()
    }

    /// Spec `mid`: an in-between corrective `<key>_mid` per listed key, how far
    /// the move is at half the key beyond half of it (driven peaking at 0.5).
    pub(super) fn mid_keys(&mut self, keys: &mut Vec<(String, Offsets)>) {
        let Some(list) = self.spec.get("mid").and_then(|v| v.as_array()).cloned() else { return };
        for name in list.iter().filter_map(|v| v.as_str()) {
            let names: Vec<String> = if name.contains("{S}") { vec![sub(name, Some('L')), sub(name, Some('R'))] } else { vec![name.to_string()] };
            for n in names {
                let Some(full) = keys.iter().find(|(k, _)| *k == n).map(|(_, d)| d.clone()) else { continue };
                let half = self.key(&n, 0.5);
                let d: Offsets = half.iter().zip(&full).map(|(h, f)| *h - 0.5 * *f).collect();
                keys.push((format!("{n}_mid"), d));
            }
        }
    }

    /// The mouth bag for the dark interior: skin in the region hidden from the
    /// front by skin, 1 when that skin is over `inner` mm away, 2 over `deep`
    /// mm (faces reaching 2 are darkened).
    pub(super) fn bag(&mut self, cfg: &Value, tris: &[[u32; 3]]) -> Vec<i8> {
        let n = self.nw();
        let reg = self.region(&cfg["region"], None, false);
        let skin_t = self.tri_co(&self.skin_tris(tris));
        let mut out = vec![0i8; n];
        let (inner, deep) = (num(cfg, "inner", 3.0) / 1000.0, num(cfg, "deep", 7.0) / 1000.0);
        let spread = num(cfg, "spread", 0.0).to_radians();
        let (s, c) = spread.sin_cos();
        for i in 0..n {
            if !(reg[i] > 0.5 && self.skin[i]) {
                continue;
            }
            let Some((t, _)) = ray_cast(self.p[i], Vec3::NEG_Y, &skin_t, 0.06, 1e-4) else { continue };
            let mut v = if t > deep { 2 } else if t > inner { 1 } else { 0 };
            // skin hidden only straight ahead escapes along a tilted ray
            if spread != 0.0 && v > 0 {
                for d in [Vec3::new(0.0, -c, s), Vec3::new(0.0, -c, -s), Vec3::new(s, -c, 0.0), Vec3::new(-s, -c, 0.0)] {
                    if ray_cast(self.p[i], d, &skin_t, 0.3, 1e-4).is_none() {
                        v = 0;
                        break;
                    }
                }
            }
            out[i] = v;
        }
        if let Some(dark) = cfg.get("dark") {
            let w = self.region(dark, None, false);
            for i in 0..n {
                if w[i] > 0.5 && self.skin[i] {
                    out[i] = 2;
                }
            }
        }
        out
    }

    /// Bag skin lying just behind the face takes the offsets of the face skin
    /// nearest it (spec `bag.stick`), so keys don't poke it through.
    pub(super) fn stick(&mut self, out: &mut [(String, Offsets)], tris: &[[u32; 3]]) {
        let Some(cfg) = self.spec.get("bag").cloned() else { return };
        let Some(st) = cfg.get("stick").cloned() else { return };
        let bag = self.bag(&cfg, tris);
        let w_reg = self.region(&st["region"], None, false);
        let inner: Vec<usize> = (0..self.nw()).filter(|&i| bag[i] > 0 && w_reg[i] > 0.0).collect();
        let face: Vec<usize> = (0..self.nw()).filter(|&i| self.skin[i] && bag[i] == 0).collect();
        if inner.is_empty() || face.is_empty() {
            return;
        }
        let mm = num(&st, "mm", 5.0) / 1000.0;
        let pairs: Vec<(usize, usize, f32)> = inner
            .iter()
            .map(|&i| {
                let (j, d2) = face.iter().map(|&j| (j, (self.p[j] - self.p[i]).length_squared())).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                (i, j, (1.0 - smoothstep(mm / 2.0, mm, d2.sqrt())) * w_reg[i])
            })
            .collect();
        for (_, d) in out.iter_mut() {
            for &(i, j, w) in &pairs {
                let delta = (d[j] - d[i]) * w;
                d[i] += delta;
            }
        }
    }

    /// A tongue lying on the floor of a mouth with none, placed by the spec,
    /// with offsets for every key: the followed ones move it like the floor
    /// under it, `tongueOut` slides it out over the lower lip.
    pub(super) fn tongue(&mut self, cfg: &Value, keys: &[(String, Offsets)], tris: &[[u32; 3]]) -> Option<Tongue> {
        const N_RING: usize = 14;
        const N_LEN: usize = 16;
        let o = self.origin;
        let tris_all = self.skin_tris(tris);
        let tc = self.tri_co(&tris_all);
        let top = o.z + num(cfg, "top", 0.0) / 1000.0;
        let cast = |p: Vec3, d: Vec3| ray_cast(p, d, &tc, 0.1, 1e-4);
        let (tip, root) = (num(cfg, "tip", 0.0), num(cfg, "root", 0.0));
        let ys: Vec<f32> = (0..N_LEN).map(|i| o.y + (tip + (root - tip) * i as f32 / (N_LEN - 1) as f32) / 1000.0).collect();
        let mut floor = Vec::with_capacity(N_LEN);
        let mut ceil = Vec::with_capacity(N_LEN);
        for &y in &ys {
            let p = Vec3::new(o.x, y, top);
            let (Some((down, _)), Some((up, _))) = (cast(p, Vec3::NEG_Z), cast(p, Vec3::Z)) else {
                eprintln!("face rig: the tongue runs out of the mouth (tip/root), skipped");
                return None;
            };
            floor.push(top - down);
            ceil.push((top + up).min(top));
        }
        // the tip's ray can drop through the slit between the lips
        if floor[0] < floor[1] - 0.005 {
            floor[0] = floor[1];
            ceil[0] = ceil[1];
        }
        let u: Vec<f32> = (0..N_LEN).map(|i| i as f32 / (N_LEN - 1) as f32).collect();
        let (width, height, gap) = (num(cfg, "width", 0.0), num(cfg, "height", 0.0), num(cfg, "gap", 0.0) / 1000.0);
        let mut hw = vec![0.0; N_LEN];
        let mut hh = vec![0.0; N_LEN];
        let mut cz = vec![0.0; N_LEN];
        for i in 0..N_LEN {
            let side = cast(Vec3::new(o.x, ys[i], (floor[i] + ceil[i]) / 2.0), Vec3::X).map_or(f32::INFINITY, |h| h.0);
            let prof = tongue_profile(u[i]);
            hw[i] = (width / 2000.0).min(0.85 * side) * prof;
            hh[i] = (height / 2000.0).min(0.45 * (ceil[i] - floor[i])) * prof.max(0.5);
            cz[i] = floor[i] + hh[i] * 0.85 + gap;
        }
        let (mut co, ttris, uu) = tongue_tube(&ys, &cz, &hw, &hh, &u, N_RING, 0.001, 0.002);
        for v in co.iter_mut() {
            v.x += o.x;
        }

        // the followed keys move each vertex like the floor under it
        let mut under: Vec<([u32; 3], [f32; 3])> = Vec::with_capacity(co.len());
        for &v in &co {
            let Some((t, ti)) = cast(v, Vec3::NEG_Z) else {
                eprintln!("face rig: a tongue vertex has no floor under it, skipped");
                return None;
            };
            let hit = v - Vec3::Z * t;
            let [a, b, c] = tc[ti];
            let (v0, v1, v2) = (b - a, c - a, hit - a);
            let (d00, d01, d11, d20, d21) = (v0.dot(v0), v0.dot(v1), v1.dot(v1), v2.dot(v0), v2.dot(v1));
            let den = d00 * d11 - d01 * d01;
            let (bv, bw) = ((d11 * d20 - d01 * d21) / den, (d00 * d21 - d01 * d20) / den);
            under.push((tris_all[ti], [1.0 - bv - bw, bv, bw]));
        }
        let follow: Vec<&str> = cfg.get("follow").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        let share = cfg.get("follow_share");
        let mut out: Vec<(String, Offsets)> = Vec::new();
        for (k, d) in keys {
            let base = k.strip_suffix("_mid").unwrap_or(k);
            if !follow.contains(&k.as_str()) && !(k.ends_with("_mid") && follow.contains(&base)) {
                continue;
            }
            let f = share.and_then(|s| s.get(base)).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let off: Offsets = under.iter().map(|(c, b)| (0..3).map(|j| d[c[j] as usize] * b[j]).sum::<Vec3>() * f).collect();
            out.push((k.clone(), off));
        }
        // out over the lower lip: the front half slides out whole and rises to
        // the lips, the back half stretches
        let mut ring_sum: Vec<(f32, f32, u32)> = Vec::new();
        for (v, &w) in co.iter().zip(&uu) {
            match ring_sum.iter_mut().find(|r| r.0 == w) {
                Some(r) => {
                    r.1 += v.z;
                    r.2 += 1;
                }
                None => ring_sum.push((w, v.z, 1)),
            }
        }
        let (lift_mm, reach) = (num(cfg, "lift", 0.0) / 1000.0, num(cfg, "reach", 0.0) / 1000.0);
        let (spread, droop_mm, hold) = (num(cfg, "spread", -0.1), num(cfg, "droop", 6.0) / 1000.0, num(cfg, "hold", 0.0));
        let mut t_out = Vec::with_capacity(co.len());
        let mut t_mid = Vec::with_capacity(co.len());
        for (v, &w) in co.iter().zip(&uu) {
            let r = ring_sum.iter().find(|r| r.0 == w).unwrap();
            let ring_z = r.1 / r.2 as f32;
            let lead = (1.0 - w).powf(1.5);
            let lift = (o.z + lift_mm - ring_z).max(0.0);
            let slide = 1.0 - smoothstep(0.35, 1.0, w);
            let droop = droop_mm * (1.0 - w / 0.35).clamp(0.0, 1.0).powi(2);
            let thin = -0.25 * (v.z - ring_z);
            t_out.push(Vec3::new(spread * (v.x - o.x) * lead, -reach * slide, (lift + thin) * slide - droop));
            // the tip reaches lip height before it slides through the lower lip
            t_mid.push(Vec3::new(0.0, hold * 0.5 * reach * slide, 0.5 * lift * slide + hold * 0.5 * droop));
        }
        for (name, add) in [("tongueOut", t_out), ("tongueOut_mid", t_mid)] {
            match out.iter_mut().find(|(k, _)| k == name) {
                Some((_, d)) => d.iter_mut().zip(&add).for_each(|(a, b)| *a += *b),
                None => out.push((name.to_string(), add)),
            }
        }
        Some(Tongue { co, tris: ttris, keys: out })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tube_is_closed_and_tapers_at_the_tip() {
        let n = 5;
        let ys: Vec<f32> = (0..n).map(|i| i as f32 * 0.01).collect();
        let u: Vec<f32> = (0..n).map(|i| i as f32 / (n - 1) as f32).collect();
        let hw: Vec<f32> = u.iter().map(|&x| 0.01 * tongue_profile(x)).collect();
        let (co, tris, uu) = tongue_tube(&ys, &[0.0; 5], &hw, &[0.004; 5], &u, 8, 0.001, 0.002);
        assert_eq!(co.len(), 2 + 4 * 8);
        assert_eq!(uu.len(), co.len());
        // closed: every edge is shared by exactly two triangles
        let mut edges = std::collections::HashMap::new();
        for t in &tris {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        assert!(edges.values().all(|&c| c == 2));
        assert!(tongue_profile(0.0) < 0.01 && (tongue_profile(0.5) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ray_hits_the_nearest_triangle() {
        let tri = |z: f32| [Vec3::new(-1.0, -1.0, z), Vec3::new(1.0, -1.0, z), Vec3::new(0.0, 1.0, z)];
        let tris = [tri(-0.5), tri(-0.2)];
        let (t, i) = ray_cast(Vec3::ZERO, Vec3::NEG_Z, &tris, 1.0, 1e-4).unwrap();
        assert!((t - 0.2).abs() < 1e-6 && i == 1);
        assert!(ray_cast(Vec3::ZERO, Vec3::Z, &tris, 1.0, 1e-4).is_none());
    }
}
