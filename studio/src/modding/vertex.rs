//! Vertex attribute encodings of Deadlock hero meshes (28-byte vertices):
//! `POSITION` R32G32B32_FLOAT, `TEXCOORD` R16G16_SNORM ("LowPrecisionUv"),
//! `NORMAL` R32_UINT ("CompressedTangentFrame"), `BLENDINDICES` R8G8B8A8_UINT,
//! `blendweight` R8G8B8A8_UNORM.
//!
//! The tangent frame decoder is ValveResourceFormat's `DecompressNormalTangents2`
//! (VBIB.cs, MIT, Copyright (c) ValveResourceFormat contributors), ported here so
//! the encoder can be tested against it: bit 0 bitangent sign (1 = +1), bits 1-11
//! tangent angle (·τ/2047), bits 12-21 / 22-31 octahedral normal X / Y (10 bits).

use std::f32::consts::TAU;

pub const VERTEX_SIZE: usize = 28;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    /// xyz tangent, w bitangent sign (±1).
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    /// Mesh-local bone indices.
    pub bones: [u8; 4],
    /// Weights summing to 255.
    pub weights: [u8; 4],
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l <= 1e-20 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sign_nz(v: f32) -> f32 {
    if v >= 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// The normal the decoder rebuilds from 10-bit X/Y.
fn decode_normal(xbits: u32, ybits: u32) -> [f32; 3] {
    let x = (xbits as f32 / 1023.0) * 2.0 - 1.0;
    let y = (ybits as f32 / 1023.0) * 2.0 - 1.0;
    let z = 1.0 - x.abs() - y.abs();
    let neg = (-z).clamp(0.0, 1.0);
    let xp = if x >= 0.0 { 1.0 } else { 0.0 };
    let yp = if y >= 0.0 { 1.0 } else { 0.0 };
    let x = x + neg * (1.0 - xp) - neg * xp;
    let y = y + neg * (1.0 - yp) - neg * yp;
    normalize([x, y, z])
}

/// The decoder's tangent before rotation, derived from the normal only.
fn base_tangent(n: [f32; 3]) -> [f32; 3] {
    let s = if n[2] >= 0.0 { 1.0 } else { -1.0 };
    let r = 1.0 / (s + n[2]);
    [-s * (n[0] * n[0]) * r + 1.0, -s * ((n[0] * n[1]) * r), -s * n[0]]
}

pub fn pack_tangent_frame(normal: [f32; 3], tangent: [f32; 4]) -> u32 {
    let n = normalize(normal);
    // Octahedral projection, folded for the lower hemisphere.
    let l1 = n[0].abs() + n[1].abs() + n[2].abs();
    let (mut px, mut py) = (n[0] / l1, n[1] / l1);
    if n[2] < 0.0 {
        let (ox, oy) = (px, py);
        px = (1.0 - oy.abs()) * sign_nz(ox);
        py = (1.0 - ox.abs()) * sign_nz(oy);
    }
    let q = |v: f32| (((v * 0.5 + 0.5) * 1023.0).round() as i32).clamp(0, 1023) as u32;
    let (xb, yb) = (q(px), q(py));

    // Tangent angle around the normal the decoder will see.
    let dn = decode_normal(xb, yb);
    let ut = base_tangent(dn);
    let bt = cross(dn, ut);
    let t = [tangent[0], tangent[1], tangent[2]];
    let mut angle = dot(t, bt).atan2(dot(t, ut));
    if angle < 0.0 {
        angle += TAU;
    }
    let tb = ((angle / TAU * 2047.0).round() as u32) % 2047;
    let sign = (tangent[3] > 0.0) as u32;
    sign | (tb << 1) | (xb << 12) | (yb << 22)
}

/// Port of VRF's `DecompressNormalTangents2` for one frame.
pub fn unpack_tangent_frame(p: u32) -> ([f32; 3], [f32; 4]) {
    let sign = p & 1;
    let tb = ((p >> 1) & 0x7ff) as f32;
    let n = decode_normal((p >> 12) & 0x3ff, (p >> 22) & 0x3ff);
    let ut = base_tangent(n);
    let a = tb / 2047.0 * TAU;
    let c = cross(n, ut);
    let t = [ut[0] * a.cos() + c[0] * a.sin(), ut[1] * a.cos() + c[1] * a.sin(), ut[2] * a.cos() + c[2] * a.sin()];
    (n, [t[0], t[1], t[2], if sign == 0 { -1.0 } else { 1.0 }])
}

pub fn snorm16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Quantizes up to four weights to bytes that sum to exactly 255
/// (largest remainder), keeping bone order.
pub fn quantize_weights(w: [f32; 4]) -> [u8; 4] {
    let total: f32 = w.iter().map(|v| v.max(0.0)).sum();
    if total <= 0.0 {
        return [255, 0, 0, 0];
    }
    let scaled: Vec<f32> = w.iter().map(|v| v.max(0.0) / total * 255.0).collect();
    let mut out = [0u8; 4];
    let mut used = 0u32;
    for i in 0..4 {
        out[i] = scaled[i].floor() as u8;
        used += out[i] as u32;
    }
    let mut order: Vec<usize> = (0..4).collect();
    order.sort_by(|&a, &b| (scaled[b] - scaled[b].floor()).total_cmp(&(scaled[a] - scaled[a].floor())));
    for &i in order.iter().cycle().take((255 - used) as usize) {
        out[i] += 1;
    }
    out
}

/// DXGI formats the 28-byte layout's TEXCOORD may use.
pub const UV_SNORM16: i64 = 37;
pub const UV_HALF: i64 = 34;

pub fn encode(v: &Vertex, uv_format: i64, out: &mut Vec<u8>) {
    for c in v.pos {
        out.extend_from_slice(&c.to_le_bytes());
    }
    for c in v.uv {
        let bits = if uv_format == UV_HALF { half::f16::from_f32(c).to_bits() } else { snorm16(c) as u16 };
        out.extend_from_slice(&bits.to_le_bytes());
    }
    out.extend_from_slice(&pack_tangent_frame(v.normal, v.tangent).to_le_bytes());
    out.extend_from_slice(&v.bones);
    out.extend_from_slice(&v.weights);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn angle_between(a: [f32; 3], b: [f32; 3]) -> f32 {
        dot(normalize(a), normalize(b)).clamp(-1.0, 1.0).acos().to_degrees()
    }

    #[test]
    fn tangent_frames_round_trip() {
        // A spread of directions, including poles and the lower hemisphere.
        let mut worst_n = 0f32;
        let mut worst_t = 0f32;
        for i in 0..400 {
            let a = i as f32 * 0.731;
            let b = (i as f32 * 0.377).sin() * 1.5;
            let n = normalize([a.cos() * b.cos(), a.sin() * b.cos(), b.sin()]);
            // Any tangent perpendicular to n.
            let helper = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
            let t0 = normalize(cross(helper, n));
            let t1 = cross(n, t0);
            let r = i as f32 * 0.29;
            let t = normalize([t0[0] * r.cos() + t1[0] * r.sin(), t0[1] * r.cos() + t1[1] * r.sin(), t0[2] * r.cos() + t1[2] * r.sin()]);
            let s = if i % 2 == 0 { 1.0 } else { -1.0 };
            let (dn, dt) = unpack_tangent_frame(pack_tangent_frame(n, [t[0], t[1], t[2], s]));
            worst_n = worst_n.max(angle_between(n, dn));
            worst_t = worst_t.max(angle_between(t, [dt[0], dt[1], dt[2]]));
            assert_eq!(dt[3], s);
        }
        assert!(worst_n < 0.5, "normal error {worst_n}°");
        assert!(worst_t < 1.0, "tangent error {worst_t}°");
        for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]] {
            let (dn, _) = unpack_tangent_frame(pack_tangent_frame(n, [0.0, 1.0, 0.0, 1.0]));
            assert!(angle_between(n, dn) < 0.5, "{n:?} → {dn:?}");
        }
    }

    #[test]
    fn weights_sum_to_255() {
        for w in [[1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0], [0.34, 0.33, 0.33, 0.0], [0.1, 0.2, 0.3, 0.4], [0.0; 4]] {
            let q = quantize_weights(w);
            assert_eq!(q.iter().map(|&v| v as u32).sum::<u32>(), 255, "{w:?} → {q:?}");
        }
        assert_eq!(quantize_weights([1.0, 0.0, 0.0, 0.0]), [255, 0, 0, 0]);
    }

    #[test]
    fn layout_is_28_bytes() {
        let v = Vertex { pos: [1.0, 2.0, 3.0], normal: [0.0, 0.0, 1.0], tangent: [1.0, 0.0, 0.0, 1.0], uv: [0.5, 1.0], bones: [1, 2, 3, 4], weights: [255, 0, 0, 0] };
        let mut b = Vec::new();
        encode(&v, UV_SNORM16, &mut b);
        assert_eq!(b.len(), VERTEX_SIZE);
        assert_eq!(i16::from_le_bytes([b[12], b[13]]), 16384);
        assert_eq!(i16::from_le_bytes([b[14], b[15]]), 32767);
        assert_eq!(&b[20..24], &[1, 2, 3, 4]);
    }
}
