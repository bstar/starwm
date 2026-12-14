//! Resources of a 16-bit Windows NE executable (Windows 3.x and the 16-bit
//! half of Windows 9x: USER.EXE, display drivers, font files, PROGMAN.EXE).
//! Untrusted input: offsets are checked and the table is bounded.

pub use crate::scheme::win7::import::pe::Id;

fn u16le(b: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?) as usize)
}

pub struct Resource<'a> {
    pub kind: Id,
    pub name: Id,
    pub data: &'a [u8],
}

/// The NE header's offset in `exe`, if it is one.
fn header(exe: &[u8]) -> Option<usize> {
    if exe.get(..2)? != b"MZ" {
        return None;
    }
    let ne = u32::from_le_bytes(exe.get(0x3C..0x40)?.try_into().ok()?) as usize;
    (exe.get(ne..ne + 2)? == b"NE").then_some(ne)
}

pub fn is_ne(exe: &[u8]) -> bool {
    header(exe).is_some()
}

/// Every resource of `exe`, in table order.
pub fn resources(exe: &[u8]) -> Option<Vec<Resource<'_>>> {
    let ne = header(exe)?;
    let table = ne + u16le(exe, ne + 0x24)?;
    let shift = u16le(exe, table)?.min(16);
    let name_at = |off: usize| -> Id {
        let at = table + off;
        let n = exe.get(at).copied().unwrap_or(0) as usize;
        let s = exe.get(at + 1..at + 1 + n).unwrap_or(&[]);
        Id::Name(s.iter().map(|&b| b as char).collect())
    };
    let id = |raw: usize| if raw & 0x8000 != 0 { Id::Num((raw & 0x7FFF) as u32) } else { name_at(raw) };
    let mut out = Vec::new();
    let mut at = table + 2;
    for _ in 0..256 {
        let kind = u16le(exe, at)?;
        if kind == 0 {
            break;
        }
        let count = u16le(exe, at + 2)?.min(4096);
        let kind = id(kind);
        at += 8;
        for _ in 0..count {
            let (off, len, name) = (u16le(exe, at)? << shift, u16le(exe, at + 2)? << shift, u16le(exe, at + 6)?);
            at += 12;
            if let Some(data) = exe.get(off..off + len) {
                out.push(Resource { kind: kind.clone(), name: id(name), data });
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bitmap_resource() {
        let mut exe = vec![0u8; 0x40];
        exe[..2].copy_from_slice(b"MZ");
        exe[0x3C] = 0x40;
        let mut ne = vec![0u8; 0x40];
        ne[..2].copy_from_slice(b"NE");
        ne[0x24] = 0x40; // resource table right after the header
        exe.extend(ne);
        // shift 0; type 0x8002 (bitmap), one entry at 0xA0 of 3 bytes, id 0x8007.
        exe.extend([0, 0, 0x02, 0x80, 1, 0, 0, 0, 0, 0]);
        exe.extend([0xA0, 0, 3, 0, 0, 0, 0x07, 0x80, 0, 0, 0, 0]);
        exe.extend([0, 0]);
        exe.resize(0xA0, 0);
        exe.extend([1, 2, 3]);
        let r = resources(&exe).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].kind, Id::Num(2));
        assert_eq!(r[0].name, Id::Num(7));
        assert_eq!(r[0].data, &[1, 2, 3]);
    }

    #[test]
    fn not_ne() {
        assert!(resources(b"MZ").is_none());
    }
}
