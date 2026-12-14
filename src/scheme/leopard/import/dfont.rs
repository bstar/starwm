//! Data-fork suitcases (`.dfont`): a classic Mac resource map kept in the
//! data fork, whose `sfnt` resources are TrueType fonts as they are.

fn be16(b: &[u8], o: usize) -> usize {
    b.get(o..o + 2).map_or(0, |s| u16::from_be_bytes([s[0], s[1]]) as usize)
}
fn be32(b: &[u8], o: usize) -> usize {
    b.get(o..o + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// The `sfnt` resources of a resource file.
pub fn sfnts(d: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let (data, map) = (be32(d, 0), be32(d, 4));
    if map + 30 > d.len() {
        return out;
    }
    let types = map + be16(d, map + 24);
    let ntypes = be16(d, types) + 1;
    for t in 0..ntypes.min(256) {
        let e = types + 2 + t * 8;
        if d.get(e..e + 4) != Some(b"sfnt") {
            continue;
        }
        let count = be16(d, e + 4) + 1;
        let refs = types + be16(d, e + 6);
        for r in 0..count.min(256) {
            let rr = refs + r * 12;
            let off = be32(d, rr + 4) & 0xFF_FFFF;
            let at = data + off;
            let len = be32(d, at);
            if let Some(b) = d.get(at + 4..at + 4 + len) {
                out.push(b);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sfnt_resources() {
        let font = b"\x00\x01\x00\x00FONT";
        let mut d = vec![0u8; 16];
        // Data: a length, then the resource.
        let data_at = 16;
        d.extend_from_slice(&(font.len() as u32).to_be_bytes());
        d.extend_from_slice(font);
        let map_at = d.len();
        let mut m = vec![0u8; 28];
        m[24..26].copy_from_slice(&28u16.to_be_bytes());
        // Type list: one type, then its reference list right after.
        m.extend_from_slice(&0u16.to_be_bytes());
        m.extend_from_slice(b"sfnt");
        m.extend_from_slice(&0u16.to_be_bytes());
        m.extend_from_slice(&10u16.to_be_bytes());
        m.extend_from_slice(&[0, 1, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
        d.extend_from_slice(&m);
        d[0..4].copy_from_slice(&(data_at as u32).to_be_bytes());
        d[4..8].copy_from_slice(&(map_at as u32).to_be_bytes());
        assert_eq!(sfnts(&d), vec![&font[..]]);
    }
}
