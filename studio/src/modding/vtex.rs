//! Compiled Source 2 texture (`.vtex_c`) patching, for game-compatible mods.
//!
//! There is no open Source 2 texture compiler, so a mod texture is made by
//! taking the game's own `.vtex_c` and swapping its pixels: header, blocks and
//! format stay byte-identical, and the mip chain is regenerated and re-encoded in
//! the texture's own format. This is how Deadlock Mod Manager's Foundry
//! recolors skins.
//!
//! Layout (checked on all 317 hero colour textures): resource header +
//! `RED2`/`DATA` blocks (`DATA` = texture header and extra data), then the mips
//! stored uncompressed from the smallest to the largest. Files that do not
//! match this layout (LZ4-compressed mips, cube maps, arrays, volumes) are
//! refused instead of being written wrong.

use block_compression::{encode::compress_rgba8, BC7Settings, CompressionVariant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Dxt1,
    Dxt5,
    Rgba8888,
    Bgra8888,
    Bc7,
}

impl Format {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Dxt1),
            2 => Some(Self::Dxt5),
            4 => Some(Self::Rgba8888),
            28 => Some(Self::Bgra8888),
            20 => Some(Self::Bc7),
            _ => None,
        }
    }

    fn block_bytes(self) -> Option<usize> {
        match self {
            Self::Dxt1 => Some(8),
            Self::Dxt5 | Self::Bc7 => Some(16),
            Self::Rgba8888 | Self::Bgra8888 => None,
        }
    }

    fn level_size(self, w: u32, h: u32) -> usize {
        match self.block_bytes() {
            Some(b) => (w.div_ceil(4) * h.div_ceil(4)) as usize * b,
            None => (w * h * 4) as usize,
        }
    }
}

/// Extra data entry `VTEX_EXTRA_DATA_FALLBACK_BITS`.
const EXTRA_FALLBACK_BITS: u32 = 1;
/// Extra data entry `VTEX_EXTRA_DATA_COMPRESSED_MIP_SIZE` (LZ4 mips: unsupported).
const EXTRA_COMPRESSED_MIP_SIZE: u32 = 4;

pub struct Vtex {
    bytes: Vec<u8>,
    /// Offset of the first (smallest) mip = size of header + blocks.
    data_start: usize,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    pub mips: u32,
    /// `(offset, len)` of the fallback bits, if any.
    fallback: Option<(usize, usize)>,
}

fn u16_at(b: &[u8], o: usize) -> Result<u16, String> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| "truncated vtex_c".to_string())
}
fn u32_at(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "truncated vtex_c".to_string())
}

impl Vtex {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        let data_start = u32_at(&bytes, 0)? as usize;
        let block_off = u32_at(&bytes, 8)? as usize;
        let block_count = u32_at(&bytes, 12)? as usize;
        let mut data_block = None;
        for i in 0..block_count {
            let p = 8 + block_off + i * 12;
            if bytes.get(p..p + 4) == Some(b"DATA") {
                data_block = Some(p + 4 + u32_at(&bytes, p + 4)? as usize);
            }
        }
        let d = data_block.ok_or("vtex_c has no DATA block")?;
        let width = u16_at(&bytes, d + 20)? as u32;
        let height = u16_at(&bytes, d + 22)? as u32;
        let depth = u16_at(&bytes, d + 24)?;
        let fmt_code = *bytes.get(d + 26).ok_or("truncated vtex_c")?;
        let mips = *bytes.get(d + 27).ok_or("truncated vtex_c")? as u32;
        let format = Format::from_code(fmt_code).ok_or_else(|| format!("unsupported texture format {fmt_code}"))?;
        if depth != 1 || width == 0 || height == 0 || mips == 0 {
            return Err("only plain 2D textures can be patched".into());
        }
        let extra_off = u32_at(&bytes, d + 32)? as usize;
        let extra_count = u32_at(&bytes, d + 36)? as usize;
        let mut fallback = None;
        let mut p = d + 32 + extra_off;
        for _ in 0..extra_count {
            let kind = u32_at(&bytes, p)?;
            let off = p + 4 + u32_at(&bytes, p + 4)? as usize;
            let len = u32_at(&bytes, p + 8)? as usize;
            if kind == EXTRA_COMPRESSED_MIP_SIZE {
                return Err("LZ4-compressed mips are not supported yet".into());
            }
            if kind == EXTRA_FALLBACK_BITS && off + len <= data_start {
                fallback = Some((off, len));
            }
            p += 12;
        }
        let v = Self { bytes, data_start, width, height, format, mips, fallback };
        let expected = v.data_start + (0..mips).map(|l| v.level_len(l)).sum::<usize>();
        if expected != v.bytes.len() {
            return Err(format!(
                "unexpected vtex_c layout ({} bytes, expected {expected}): cube map, array or compressed mips",
                v.bytes.len()
            ));
        }
        Ok(v)
    }

    fn level_dims(&self, level: u32) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }

    fn level_len(&self, level: u32) -> usize {
        let (w, h) = self.level_dims(level);
        self.format.level_size(w, h)
    }

    /// Byte offset of a mip level (smallest stored first).
    fn level_offset(&self, level: u32) -> usize {
        self.data_start + (level + 1..self.mips).map(|l| self.level_len(l)).sum::<usize>()
    }

    /// Decode mip 0 to straight RGBA8.
    pub fn decode_rgba(&self) -> Vec<u8> {
        let off = self.level_offset(0);
        decode(self.format, &self.bytes[off..off + self.level_len(0)], self.width, self.height)
    }

    /// Replace every mip with `rgba` (`width`×`height` of this texture) and its
    /// box-filtered (linear light) mip chain, encoded in the texture's own format.
    pub fn replace_image(&mut self, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() != (self.width * self.height * 4) as usize {
            return Err("image size does not match the texture".into());
        }
        let alpha = rgba.chunks_exact(4).any(|p| p[3] < 255);
        let mut level_img = rgba.to_vec();
        let mut encoded: Vec<Vec<u8>> = Vec::with_capacity(self.mips as usize);
        for level in 0..self.mips {
            let (w, h) = self.level_dims(level);
            if level > 0 {
                let (pw, ph) = self.level_dims(level - 1);
                level_img = downsample(&level_img, pw, ph, w, h);
            }
            let enc = encode(self.format, &level_img, w, h, alpha);
            debug_assert_eq!(enc.len(), self.level_len(level));
            encoded.push(enc);
        }
        for (level, enc) in encoded.iter().enumerate() {
            let off = self.level_offset(level as u32);
            self.bytes[off..off + enc.len()].copy_from_slice(enc);
        }
        // The fallback bits hold a tiny copy of the texture for when the real
        // mips are not streamed in yet: refresh it with the matching mip when
        // the sizes agree, so no old colour flashes in.
        if let Some((off, len)) = self.fallback {
            if let Some(enc) = encoded.iter().find(|e| e.len() == len) {
                self.bytes[off..off + len].copy_from_slice(enc);
            }
        }
        Ok(())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

fn decode(format: Format, data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (wu, hu) = (w as usize, h as usize);
    let mut out = vec![0u8; wu * hu * 4];
    match format {
        Format::Rgba8888 => {
            let n = out.len();
            out.copy_from_slice(&data[..n]);
        }
        Format::Bgra8888 => {
            for (o, i) in out.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
                o.copy_from_slice(&[i[2], i[1], i[0], i[3]]);
            }
        }
        Format::Dxt1 | Format::Dxt5 | Format::Bc7 => {
            let bb = format.block_bytes().unwrap_or(16);
            let bw = wu.div_ceil(4);
            let mut block = [0u32; 16];
            for (bi, chunk) in data.chunks_exact(bb).enumerate() {
                match format {
                    Format::Dxt1 => texture2ddecoder::decode_bc1_block(chunk, &mut block),
                    Format::Dxt5 => texture2ddecoder::decode_bc3_block(chunk, &mut block),
                    _ => texture2ddecoder::decode_bc7_block(chunk, &mut block),
                }
                let (bx, by) = ((bi % bw) * 4, (bi / bw) * 4);
                for (k, px) in block.iter().enumerate() {
                    let (x, y) = (bx + k % 4, by + k / 4);
                    if x < wu && y < hu {
                        // texture2ddecoder packs BGRA into a little-endian u32.
                        let [b, g, r, a] = px.to_le_bytes();
                        out[(y * wu + x) * 4..][..4].copy_from_slice(&[r, g, b, a]);
                    }
                }
            }
        }
    }
    out
}

fn encode(format: Format, rgba: &[u8], w: u32, h: u32, alpha: bool) -> Vec<u8> {
    match format {
        Format::Rgba8888 => rgba.to_vec(),
        Format::Bgra8888 => rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        Format::Dxt1 | Format::Dxt5 | Format::Bc7 => {
            // Block encoders need whole 4×4 blocks: pad by repeating the edge.
            let (pw, ph) = (w.div_ceil(4) * 4, h.div_ceil(4) * 4);
            let padded = if (pw, ph) == (w, h) { rgba.to_vec() } else { pad(rgba, w, h, pw, ph) };
            let variant = match format {
                Format::Dxt1 => CompressionVariant::BC1,
                Format::Dxt5 => CompressionVariant::BC3,
                _ => CompressionVariant::BC7(if alpha { BC7Settings::alpha_basic() } else { BC7Settings::opaque_basic() }),
            };
            // Encode horizontal strips in parallel (blocks are independent).
            let strip_rows = 64u32;
            let row_bytes = format.level_size(pw, 4);
            let mut out = vec![0u8; format.level_size(pw, ph)];
            std::thread::scope(|s| {
                let mut rest = out.as_mut_slice();
                for y in (0..ph).step_by(strip_rows as usize) {
                    let rows = strip_rows.min(ph - y);
                    let (chunk, tail) = rest.split_at_mut(row_bytes * (rows / 4) as usize);
                    rest = tail;
                    let src = &padded[(y * pw * 4) as usize..((y + rows) * pw * 4) as usize];
                    s.spawn(move || compress_rgba8(variant, src, chunk, pw, rows, pw * 4));
                }
            });
            out
        }
    }
}

fn pad(rgba: &[u8], w: u32, h: u32, pw: u32, ph: u32) -> Vec<u8> {
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph {
        for x in 0..pw {
            let s = ((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize;
            let d = ((y * pw + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    out
}

fn srgb_to_linear(v: u8) -> f32 {
    let c = v as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Box filter to the next mip, in linear light for colour, straight for alpha.
fn downsample(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let lut: Vec<f32> = (0..=255u8).map(srgb_to_linear).collect();
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        for x in 0..dw {
            let mut acc = [0f32; 4];
            let mut n = 0.0;
            for oy in 0..2 {
                for ox in 0..2 {
                    let (sx, sy) = ((x * 2 + ox).min(sw - 1), (y * 2 + oy).min(sh - 1));
                    let p = &src[((sy * sw + sx) * 4) as usize..][..4];
                    for c in 0..3 {
                        acc[c] += lut[p[c] as usize];
                    }
                    acc[3] += p[3] as f32;
                    n += 1.0;
                }
            }
            let d = ((y * dw + x) * 4) as usize;
            for c in 0..3 {
                out[d + c] = linear_to_srgb(acc[c] / n);
            }
            out[d + 3] = (acc[3] / n + 0.5) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal synthetic vtex_c: header, DATA block, fallback bits, mips.
    fn synthetic(format_code: u8, w: u32, h: u32, mips: u32) -> Vec<u8> {
        let fmt = Format::from_code(format_code).unwrap();
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes()); // file size (header part), patched below
        b.extend_from_slice(&12u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8u32.to_le_bytes()); // block offset (from byte 8)
        b.extend_from_slice(&1u32.to_le_bytes()); // block count
        let data_off = 16 + 12;
        b.extend_from_slice(b"DATA");
        b.extend_from_slice(&((data_off - 20) as u32).to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes()); // size (unused here)
        let d = b.len();
        assert_eq!(d, data_off);
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&[0u8; 16]);
        b.extend_from_slice(&(w as u16).to_le_bytes());
        b.extend_from_slice(&(h as u16).to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.push(format_code);
        b.push(mips as u8);
        b.extend_from_slice(&0u32.to_le_bytes()); // picmip
        b.extend_from_slice(&0u32.to_le_bytes()); // extra offset (from d+32)
        b.extend_from_slice(&1u32.to_le_bytes()); // extra count
        let fb_len = fmt.level_size((w >> 1).max(1), (h >> 1).max(1));
        b.extend_from_slice(&EXTRA_FALLBACK_BITS.to_le_bytes());
        b.extend_from_slice(&8u32.to_le_bytes());
        b.extend_from_slice(&(fb_len as u32).to_le_bytes());
        b.extend(std::iter::repeat(0xAB).take(fb_len));
        let header = b.len() as u32;
        b[0..4].copy_from_slice(&header.to_le_bytes());
        for l in (0..mips).rev() {
            b.extend(std::iter::repeat(0).take(fmt.level_size((w >> l).max(1), (h >> l).max(1))));
        }
        b
    }

    #[test]
    fn bc7_round_trip_keeps_layout_and_colour() {
        let (w, h) = (64, 32);
        let src = synthetic(20, w, h, 7);
        let len = src.len();
        let header = src[..72].to_vec(); // everything before the fallback bits
        let mut v = Vtex::parse(src).unwrap();
        assert_eq!((v.width, v.height, v.format, v.mips), (w, h, Format::Bc7, 7));
        let img: Vec<u8> = (0..w * h).flat_map(|i| [200, 40, (i % 64) as u8 * 4, 255]).collect();
        v.replace_image(&img).unwrap();
        let back = v.decode_rgba();
        let err = img.iter().zip(&back).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(err <= 8, "BC7 error {err}");
        let out = v.into_bytes();
        assert_eq!(out.len(), len);
        // The header (incl. block table and texture header) is untouched apart from the fallback bits.
        assert_eq!(&out[..72], &header[..]);
        assert_ne!(&out[72..72 + 8], &[0xAB; 8], "fallback bits refreshed");
    }

    #[test]
    fn non_multiple_of_four_and_rgba() {
        let mut v = Vtex::parse(synthetic(4, 6, 3, 3)).unwrap();
        let img: Vec<u8> = (0..18).flat_map(|i| [i as u8, 1, 2, 255]).collect();
        v.replace_image(&img).unwrap();
        assert_eq!(v.decode_rgba(), img);
        let mut v = Vtex::parse(synthetic(1, 6, 3, 3)).unwrap();
        v.replace_image(&vec![128; 6 * 3 * 4]).unwrap();
    }

    #[test]
    fn rejects_wrong_layout() {
        let mut b = synthetic(20, 16, 16, 5);
        b.push(0);
        assert!(Vtex::parse(b).is_err());
    }

    /// Real file check: `VTEX_SAMPLE=<file.vtex_c> cargo test real_vtex -- --ignored`.
    #[test]
    #[ignore]
    fn real_vtex_round_trip() {
        let path = std::env::var("VTEX_SAMPLE").expect("set VTEX_SAMPLE");
        let bytes = std::fs::read(&path).unwrap();
        let v = Vtex::parse(bytes.clone()).unwrap();
        let img = v.decode_rgba();
        if let Some((off, len)) = v.fallback {
            let n = (len / 16) as f64;
            let side = (n.sqrt() * 4.0) as u32;
            let fb = decode(v.format, &bytes[off..off + len], side, side);
            eprintln!("fallback {len} bytes -> {side}x{side}, first px {:?}", &fb[..4]);
        }
        let mut v2 = Vtex::parse(bytes.clone()).unwrap();
        let t = std::time::Instant::now();
        v2.replace_image(&img).unwrap();
        eprintln!("re-encode {}x{} in {:?}", v.width, v.height, t.elapsed());
        let back = v2.decode_rgba();
        let mean: f64 = img.iter().zip(&back).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / img.len() as f64;
        eprintln!("mean abs error after re-encode: {mean:.3}");
        assert!(mean < 3.0);
        let out = std::env::var("VTEX_OUT").ok();
        if let Some(o) = out {
            std::fs::write(o, v2.into_bytes()).unwrap();
        }
    }
}
