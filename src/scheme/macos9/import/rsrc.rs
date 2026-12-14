//! Resource forks: the map of types and ids, and each resource's bytes.
//! Compressed resources (attribute bit 0 and Apple's `A89F6572` header)
//! are listed but come back compressed; `dcmp` turns the usual ones back.

use super::hfs::{be16, be32, roman};

#[derive(Clone, Debug)]
pub struct Res {
    pub kind: [u8; 4],
    pub id: i16,
    pub name: Option<String>,
    pub compressed: bool,
    pub data: Vec<u8>,
}

/// Every resource of a fork, in map order.
pub fn parse(fork: &[u8]) -> Vec<Res> {
    let mut out = Vec::new();
    if fork.len() < 16 {
        return out;
    }
    let (data_off, map_off) = (be32(fork, 0) as usize, be32(fork, 4) as usize);
    let Some(map) = fork.get(map_off..) else { return out };
    let (types, names) = (be16(map, 24) as usize, be16(map, 26) as usize);
    let n_types = be16(map, types).wrapping_add(1) as usize;
    if be16(map, types) == 0xFFFF {
        return out;
    }
    for t in 0..n_types {
        let te = types + 2 + t * 8;
        if te + 8 > map.len() {
            break;
        }
        let mut kind = [0u8; 4];
        kind.copy_from_slice(&map[te..te + 4]);
        let count = be16(map, te + 4) as usize + 1;
        let refs = types + be16(map, te + 6) as usize;
        for r in 0..count {
            let re = refs + r * 12;
            if re + 12 > map.len() {
                break;
            }
            let id = be16(map, re) as i16;
            let name_off = be16(map, re + 2);
            let attrs = map[re + 4];
            let off = (be32(map, re + 4) & 0xFF_FFFF) as usize;
            let at = data_off + off;
            let len = be32(fork, at) as usize;
            let Some(data) = fork.get(at + 4..(at + 4).saturating_add(len)) else { continue };
            let name = (name_off != 0xFFFF)
                .then(|| {
                    let p = names + name_off as usize;
                    let n = *map.get(p)? as usize;
                    map.get(p + 1..p + 1 + n).map(roman)
                })
                .flatten();
            let compressed = attrs & 1 != 0 && data.len() >= 8 && be32(data, 0) == 0xA89F_6572;
            out.push(Res { kind, id, name, compressed, data: data.to_vec() });
        }
    }
    out
}

/// The first resource of `kind` and `id`.
pub fn find<'a>(all: &'a [Res], kind: &[u8; 4], id: i16) -> Option<&'a Res> {
    all.iter().find(|r| &r.kind == kind && r.id == id)
}
