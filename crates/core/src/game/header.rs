//! Save header (spec §4.2), little-endian (checked against real saves of game 0.2.0).

use std::io::Read;
use std::path::Path;

pub const MAGIC: &[u8; 8] = b"DIGSAVEG";
const MAX_RECIPE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveHeader {
    pub format: u32,
    /// 16 hex characters.
    pub ground_stamp: String,
    /// e.g. `sites/flower_hill/flower_hill.toml`.
    pub recipe: String,
    pub tick: u32,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// `None` when the bytes are not a save (no magic, recipe length above 4096, too short).
pub fn parse_header(b: &[u8]) -> Option<SaveHeader> {
    if b.len() < 28 || &b[0..8] != MAGIC {
        return None;
    }
    let format = u32_at(b, 8)?;
    let ground_stamp = hex::encode(&b[12..20]);
    let len = u32_at(b, 20)? as usize;
    if len > MAX_RECIPE {
        return None;
    }
    let recipe = std::str::from_utf8(b.get(24..24 + len)?).ok()?.to_string();
    let tick = u32_at(b, 24 + len)?;
    Some(SaveHeader { format, ground_stamp, recipe, tick })
}

pub fn read_header(path: &Path) -> Option<SaveHeader> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(28 + MAX_RECIPE);
    f.by_ref().take((28 + MAX_RECIPE) as u64).read_to_end(&mut buf).ok()?;
    parse_header(&buf)
}

/// Builds a minimal save (header plus body) — for tests and fake game folders.
pub fn make_save(recipe: &str, ground_stamp: [u8; 8], tick: u32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(MAGIC);
    v.extend_from_slice(&39u32.to_le_bytes());
    v.extend_from_slice(&ground_stamp);
    v.extend_from_slice(&(recipe.len() as u32).to_le_bytes());
    v.extend_from_slice(recipe.as_bytes());
    v.extend_from_slice(&tick.to_le_bytes());
    v.extend_from_slice(body);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_rejects() {
        let s = make_save("sites/flower_hill/flower_hill.toml", [1, 2, 3, 4, 5, 6, 7, 8], 5029, b"body");
        let h = parse_header(&s).unwrap();
        assert_eq!(h.format, 39);
        assert_eq!(h.ground_stamp, "0102030405060708");
        assert_eq!(h.recipe, "sites/flower_hill/flower_hill.toml");
        assert_eq!(h.tick, 5029);
        assert!(parse_header(b"NOTASAVE").is_none());
        let mut bad = s.clone();
        bad[20..24].copy_from_slice(&5000u32.to_le_bytes());
        assert!(parse_header(&bad).is_none());
    }
}
