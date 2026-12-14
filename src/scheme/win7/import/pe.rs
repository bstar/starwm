//! Resources of a Windows PE executable (32- or 64-bit): the tree of types,
//! names and languages, each leaf's bytes found through the section table.
//! Untrusted input: offsets are checked and the tree is bounded.

fn u16le(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32le(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// A resource type or name: a number or a string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Id {
    Num(u32),
    Name(String),
}

impl Id {
    pub fn is(&self, s: &str) -> bool {
        matches!(self, Id::Name(n) if n.eq_ignore_ascii_case(s))
    }
}

pub struct Resource<'a> {
    pub kind: Id,
    pub name: Id,
    pub data: &'a [u8],
}

/// Every resource of `pe` (the first language of each), in file order.
pub fn resources(pe: &[u8]) -> Option<Vec<Resource<'_>>> {
    if pe.get(..2)? != b"MZ" {
        return None;
    }
    let nt = u32le(pe, 0x3C) as usize;
    if pe.get(nt..nt + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = u16le(pe, nt + 6) as usize;
    let opt = nt + 24;
    let opt_size = u16le(pe, nt + 20) as usize;
    let dirs = match u16le(pe, opt) {
        0x10B => opt + 96,
        0x20B => opt + 112,
        _ => return None,
    };
    let rsrc_rva = u32le(pe, dirs + 2 * 8) as usize;
    if rsrc_rva == 0 {
        return Some(vec![]);
    }
    let table = opt + opt_size;
    let secs: Vec<(usize, usize, usize)> = (0..sections.min(96))
        .map(|i| {
            let s = table + i * 40;
            (u32le(pe, s + 12) as usize, (u32le(pe, s + 8) as usize).max(u32le(pe, s + 16) as usize), u32le(pe, s + 20) as usize)
        })
        .collect();
    let to_off = |rva: usize| secs.iter().find(|(va, len, _)| rva >= *va && rva < va + len).map(|(va, _, raw)| rva - va + raw);
    let base = to_off(rsrc_rva)?;
    let rs = pe.get(base..)?;
    let name_at = |o: usize| -> Id {
        let n = u16le(rs, o) as usize;
        let units: Vec<u16> = (0..n.min(256)).map(|i| u16le(rs, o + 2 + 2 * i)).collect();
        Id::Name(String::from_utf16_lossy(&units))
    };
    let entries = |dir: usize| -> Vec<(Id, u32)> {
        let n = (u16le(rs, dir + 12) as usize + u16le(rs, dir + 14) as usize).min(65536);
        (0..n)
            .map(|i| {
                let e = dir + 16 + 8 * i;
                let id = u32le(rs, e);
                let id = if id & 0x8000_0000 != 0 { name_at((id & 0x7FFF_FFFF) as usize) } else { Id::Num(id) };
                (id, u32le(rs, e + 4))
            })
            .collect()
    };
    let mut out = Vec::new();
    for (kind, t) in entries(0) {
        if t & 0x8000_0000 == 0 {
            continue;
        }
        for (name, n) in entries((t & 0x7FFF_FFFF) as usize) {
            if n & 0x8000_0000 == 0 {
                continue;
            }
            let Some((_, leaf)) = entries((n & 0x7FFF_FFFF) as usize).into_iter().next() else { continue };
            if leaf & 0x8000_0000 != 0 {
                continue;
            }
            let leaf = leaf as usize;
            let (rva, size) = (u32le(rs, leaf) as usize, u32le(rs, leaf + 4) as usize);
            let Some(off) = to_off(rva) else { continue };
            if let Some(data) = pe.get(off..off + size) {
                out.push(Resource { kind: kind.clone(), name, data });
            }
        }
    }
    Some(out)
}
