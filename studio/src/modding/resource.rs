//! Compiled Source 2 resource container (every `*_c` file): a 16-byte header,
//! a table of typed blocks, then the blocks, each aligned to 16 bytes.
//!
//! Layout follows ValveResourceFormat (MIT) and the vendored Deadlock Bridge
//! reader (`scripts/extract/vendor/deadlock_bridge/core/resource.py`).
//! Blocks are kept as opaque bytes so a file can be rewritten with only the
//! blocks we understand changed (`modding::kv3` for KeyValues3 blocks).

use std::fmt;

/// Header version of every Deadlock resource.
pub const HEADER_VERSION: u16 = 12;
const BLOCK_ALIGN: usize = 16;

/// Alignment of a block's data. `RERL` (a plain struct, not KV3 or buffers)
/// only needs 8; everything else starts on 16 bytes.
fn block_align(kind: &[u8; 4]) -> usize {
    if kind == b"RERL" {
        8
    } else {
        BLOCK_ALIGN
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: [u8; 4],
    pub data: Vec<u8>,
}

impl Block {
    pub fn new(kind: &str, data: Vec<u8>) -> Self {
        let mut k = [0u8; 4];
        k.copy_from_slice(&kind.as_bytes()[..4]);
        Self { kind: k, data }
    }

    pub fn kind_str(&self) -> &str {
        std::str::from_utf8(&self.kind).unwrap_or("????")
    }
}

impl fmt::Debug for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({} bytes)", self.kind_str(), self.data.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub header_version: u16,
    /// Resource type version (e.g. 1 for models).
    pub version: u16,
    pub blocks: Vec<Block>,
}

fn u32_at(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
        .ok_or_else(|| format!("resource truncated at {o}"))
}

fn align(v: usize, a: usize) -> usize {
    v.div_ceil(a) * a
}

impl Resource {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 16 {
            return Err("resource is too small for its header".into());
        }
        let header_version = u16::from_le_bytes([bytes[4], bytes[5]]);
        let version = u16::from_le_bytes([bytes[6], bytes[7]]);
        if header_version != HEADER_VERSION {
            return Err(format!("unexpected resource header version {header_version}"));
        }
        let mut pos = 8 + u32_at(bytes, 8)? as usize;
        let count = u32_at(bytes, 12)? as usize;
        if count > 4096 {
            return Err(format!("implausible block count {count}"));
        }
        let mut blocks = Vec::with_capacity(count);
        for _ in 0..count {
            let kind: [u8; 4] = bytes
                .get(pos..pos + 4)
                .ok_or("block table truncated")?
                .try_into()
                .unwrap();
            let offset = pos + 4 + u32_at(bytes, pos + 4)? as usize;
            let size = u32_at(bytes, pos + 8)? as usize;
            let data = bytes
                .get(offset..offset + size)
                .ok_or_else(|| format!("block {} out of range", String::from_utf8_lossy(&kind)))?
                .to_vec();
            blocks.push(Block { kind, data });
            pos += 12;
        }
        Ok(Self { header_version, version, blocks })
    }

    /// Serializes the resource. Blocks are written in table order, each at a
    /// 16-byte aligned offset; the file size field covers the whole file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let table = 16;
        let mut out = vec![0u8; align(table + 12 * self.blocks.len(), BLOCK_ALIGN)];
        out[4..6].copy_from_slice(&self.header_version.to_le_bytes());
        out[6..8].copy_from_slice(&self.version.to_le_bytes());
        out[8..12].copy_from_slice(&8u32.to_le_bytes());
        out[12..16].copy_from_slice(&(self.blocks.len() as u32).to_le_bytes());
        for (i, b) in self.blocks.iter().enumerate() {
            let start = align(out.len(), block_align(&b.kind));
            out.resize(start, 0);
            out.extend_from_slice(&b.data);
            let entry = table + 12 * i;
            out[entry..entry + 4].copy_from_slice(&b.kind);
            let rel = (start - (entry + 4)) as u32;
            out[entry + 4..entry + 8].copy_from_slice(&rel.to_le_bytes());
            out[entry + 8..entry + 12].copy_from_slice(&(b.data.len() as u32).to_le_bytes());
        }
        let len = out.len() as u32;
        out[0..4].copy_from_slice(&len.to_le_bytes());
        out
    }

    pub fn block(&self, kind: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.kind_str() == kind)
    }

    pub fn block_mut(&mut self, kind: &str) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|b| b.kind_str() == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_synthetic() {
        let r = Resource {
            header_version: HEADER_VERSION,
            version: 1,
            blocks: vec![Block::new("RERL", vec![1, 2, 3]), Block::new("DATA", vec![9; 40])],
        };
        let bytes = r.to_bytes();
        assert_eq!(bytes.len() % 16, 8); // 48 header+table, then 3 → 51, align → 64 + 40
        let back = Resource::parse(&bytes).unwrap();
        assert_eq!(back, r);
        assert_eq!(back.to_bytes(), bytes);
    }
}
