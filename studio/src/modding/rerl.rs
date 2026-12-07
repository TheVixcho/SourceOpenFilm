//! `RERL` block: the external resources a compiled file references, as
//! `(id, path)` pairs. The id is MurmurHash64B (seed `0xEDABCDEF`) of the
//! lowercase path, checked against Deadlock files in the tests.

pub const SEED: u64 = 0xEDAB_CDEF;

/// MurmurHash64B, the 64-bit variant built from two 32-bit lanes.
pub fn murmur64b(data: &[u8], seed: u64) -> u64 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    let mut h1 = (seed as u32) ^ data.len() as u32;
    let mut h2 = (seed >> 32) as u32;
    let mut chunks = data.chunks_exact(8);
    let mix = |k: u32| {
        let mut k = k.wrapping_mul(M);
        k ^= k >> R;
        k.wrapping_mul(M)
    };
    for c in &mut chunks {
        h1 = h1.wrapping_mul(M) ^ mix(u32::from_le_bytes(c[0..4].try_into().unwrap()));
        h2 = h2.wrapping_mul(M) ^ mix(u32::from_le_bytes(c[4..8].try_into().unwrap()));
    }
    let mut rest = chunks.remainder();
    if rest.len() >= 4 {
        h1 = h1.wrapping_mul(M) ^ mix(u32::from_le_bytes(rest[0..4].try_into().unwrap()));
        rest = &rest[4..];
    }
    if !rest.is_empty() {
        if rest.len() >= 3 {
            h2 ^= (rest[2] as u32) << 16;
        }
        if rest.len() >= 2 {
            h2 ^= (rest[1] as u32) << 8;
        }
        h2 ^= rest[0] as u32;
        h2 = h2.wrapping_mul(M);
    }
    h1 ^= h2 >> 18;
    h1 = h1.wrapping_mul(M);
    h2 ^= h1 >> 22;
    h2 = h2.wrapping_mul(M);
    h1 ^= h2 >> 17;
    h1 = h1.wrapping_mul(M);
    h2 ^= h1 >> 19;
    h2 = h2.wrapping_mul(M);
    ((h1 as u64) << 32) | h2 as u64
}

pub fn resource_id(path: &str) -> u64 {
    murmur64b(path.to_ascii_lowercase().as_bytes(), SEED)
}

fn u32_at(b: &[u8], o: usize) -> Result<usize, String> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize).ok_or_else(|| "RERL truncated".to_string())
}

/// `(id, path)` entries of a `RERL` block.
pub fn parse(b: &[u8]) -> Result<Vec<(u64, String)>, String> {
    let start = u32_at(b, 0)?;
    let count = u32_at(b, 4)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let e = start + 16 * i;
        let id = u64::from_le_bytes(b.get(e..e + 8).ok_or("RERL truncated")?.try_into().unwrap());
        let name_at = e + 8 + u32_at(b, e + 8)?;
        let rest = b.get(name_at..).ok_or("RERL name out of range")?;
        let end = rest.iter().position(|&c| c == 0).ok_or("RERL name unterminated")?;
        out.push((id, String::from_utf8_lossy(&rest[..end]).into_owned()));
    }
    Ok(out)
}

/// Serialises entries the way the game lays them out: the table right after
/// the 8-byte header, then the names, each null-terminated.
pub fn write(entries: &[(u64, String)]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&8u32.to_le_bytes());
    b.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    let names_at = 8 + 16 * entries.len();
    let mut names = Vec::new();
    for (i, (id, name)) in entries.iter().enumerate() {
        let field = 8 + 16 * i + 8;
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&((names_at + names.len() - field) as u32).to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        names.extend_from_slice(name.as_bytes());
        names.push(0);
    }
    b.extend(names);
    b
}

/// Adds `path` (e.g. `models/x/materials/y.vmat`) unless it is already listed.
pub fn with_path(entries: &[(u64, String)], path: &str) -> Vec<(u64, String)> {
    let mut out = entries.to_vec();
    if !out.iter().any(|(_, p)| p.eq_ignore_ascii_case(path)) {
        out.push((resource_id(path), path.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_round_trips() {
        let e = vec![(resource_id("a/b.vmat"), "a/b.vmat".to_string()), (resource_id("c.vtex"), "c.vtex".to_string())];
        assert_eq!(parse(&write(&e)).unwrap(), e);
        let more = with_path(&e, "d/e.vmat");
        assert_eq!(more.len(), 3);
        assert_eq!(with_path(&more, "D/E.vmat").len(), 3);
    }

    #[test]
    fn ids_match_deadlock() {
        assert_eq!(resource_id("models/heroes_staging/astro/materials/astro_v2.vmat"), 0xEF39_D631_4AB1_17C6);
        assert_eq!(resource_id("models/heroes_staging/astro/astro.vnmskel"), 0xBF0D_9734_B2BC_E26A);
        assert_eq!(resource_id("models/heroes_wip/drifter/materials/drifter_eyes.vmat"), 0x8435_92A0_D873_59A6);
        assert_eq!(resource_id("scripts/tagged_sounds/holliday_anim_sounds.vdata"), 0x04E8_057D_4329_721C);
    }
}
