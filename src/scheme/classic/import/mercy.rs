//! mercypak, the archive format of the Windows 98 QuickInstall CD's file
//! trees (`FULL.866`, `DRIVER.866`): an uncompressed list of directories,
//! then blocks of identical files stored once under every name they have.
//!
//! ```text
//! "MRCY" u32 directories u32 files
//! directories: u8 attributes, u8 length, name
//! blocks:      u8 names, { u8 length, name, u8 attributes, u16 date, u16 time }...,
//!              u32 size, data
//! ```
//!
//! Only the table is read here: each file's offset and size, for reading
//! later from wherever the archive lies.

use std::io;

const MAX_FILES: usize = 200_000;

pub struct Member {
    /// Upper case, `/` between components.
    pub path: String,
    pub offset: u64,
    pub size: u64,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// The members of an archive `len` bytes long, read through `read(offset,
/// length)`.
pub fn list(len: u64, read: &mut dyn FnMut(u64, usize) -> io::Result<Vec<u8>>) -> io::Result<Vec<Member>> {
    let head = read(0, 12)?;
    if head.get(..4) != Some(b"MRCY") || head.len() < 12 {
        return Err(bad("not a mercypak archive"));
    }
    let dirs = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    let files = (u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize).min(MAX_FILES);
    let mut at = 12u64;
    // Small reads through a window, so the table costs few reads.
    let mut win: (u64, Vec<u8>) = (0, Vec::new());
    let mut byte = |at: u64| -> io::Result<u8> {
        if at < win.0 || at >= win.0 + win.1.len() as u64 {
            win = (at, read(at, 64 << 10)?);
        }
        win.1.get((at - win.0) as usize).copied().ok_or_else(|| bad("truncated mercypak archive"))
    };
    for _ in 0..dirs.min(MAX_FILES) {
        let n = byte(at + 1)? as u64;
        at += 2 + n;
    }
    let mut out = Vec::new();
    while out.len() < files {
        let k = byte(at)? as usize;
        at += 1;
        if k == 0 {
            return Err(bad("an empty mercypak block"));
        }
        let mut names = Vec::with_capacity(k);
        for _ in 0..k {
            let n = byte(at)? as u64;
            let name: String = (0..n).map(|i| byte(at + 1 + i).map(|b| b as char)).collect::<io::Result<_>>()?;
            names.push(name);
            at += 1 + n + 5;
        }
        let size = u32::from_le_bytes([byte(at)?, byte(at + 1)?, byte(at + 2)?, byte(at + 3)?]) as u64;
        at += 4;
        if at + size > len {
            return Err(bad("a mercypak member runs past the end"));
        }
        for name in names {
            let path = name.split('\\').filter(|p| !p.is_empty()).map(|p| p.to_ascii_uppercase()).collect::<Vec<_>>().join("/");
            out.push(Member { path, offset: at, size });
        }
        at += size;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_names_one_file() {
        let mut a = b"MRCY".to_vec();
        a.extend(1u32.to_le_bytes());
        a.extend(2u32.to_le_bytes());
        a.extend([0x10, 3]);
        a.extend(b"WIN");
        a.push(2);
        for n in [&b"WIN\\A.TXT"[..], b"b.txt"] {
            a.push(n.len() as u8);
            a.extend(n);
            a.extend([0x20, 0, 0, 0, 0]);
        }
        a.extend(3u32.to_le_bytes());
        a.extend(b"abc");
        let len = a.len() as u64;
        let mut read = |o: u64, n: usize| Ok(a[o as usize..(o as usize + n).min(a.len())].to_vec());
        let m = list(len, &mut read).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].path, "WIN/A.TXT");
        assert_eq!(m[1].path, "B.TXT");
        assert_eq!((m[0].offset, m[0].size), (len - 3, 3));
    }
}
