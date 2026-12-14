//! Installer packages of Mac OS X 10.5: xar archives whose `Payload` is a
//! gzip-compressed cpio archive (the "odc" kind) of the files to install.

use flate2::read::{GzDecoder, ZlibDecoder};
use std::io::{self, Read};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Where a member of a xar archive lies in its heap.
#[derive(Debug, PartialEq)]
pub struct Member {
    pub offset: u64,
    pub length: u64,
    pub gzip: bool,
}

/// The header's size and the table of contents, from the archive's start.
pub fn toc(head: &[u8], read_more: impl FnOnce(u64, usize) -> io::Result<Vec<u8>>) -> Res<(u64, String)> {
    if head.len() < 28 || &head[0..4] != b"xar!" {
        return Err("not a xar archive".into());
    }
    let hs = u16::from_be_bytes([head[4], head[5]]) as u64;
    let clen = u64::from_be_bytes(head[8..16].try_into().unwrap());
    let ulen = u64::from_be_bytes(head[16..24].try_into().unwrap());
    if clen > 64 << 20 || ulen > 256 << 20 {
        return Err("a xar table of contents too large".into());
    }
    let raw = read_more(hs, clen as usize)?;
    let mut xml = String::new();
    ZlibDecoder::new(&raw[..]).take(ulen + 1).read_to_string(&mut xml)?;
    Ok((hs + clen, xml))
}

fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let a = s.find(&open)? + open.len();
    let b = s[a..].find(&format!("</{name}>"))? + a;
    Some(&s[a..b])
}

/// A member at the top of the archive by name: in the TOC, its `<data>`
/// comes in the same `<file>` before its `<name>`.
pub fn member(toc: &str, name: &str) -> Option<Member> {
    let want = format!("<name>{name}</name>");
    let at = toc.find(&want)?;
    let start = toc[..at].rfind("<file")?;
    let body = &toc[start..at];
    let data = tag(body, "data")?;
    Some(Member {
        offset: tag(data, "offset")?.trim().parse().ok()?,
        length: tag(data, "length")?.trim().parse().ok()?,
        gzip: data.contains("application/x-gzip"),
    })
}

fn octal(b: &[u8]) -> Res<u64> {
    let s = std::str::from_utf8(b)?;
    Ok(u64::from_str_radix(s.trim_matches(|c: char| c == '\0' || c == ' '), 8)?)
}

/// Walk a gzip-compressed odc cpio archive: `keep` says, by path (with the
/// leading `./` taken off), which regular files to read whole, up to
/// `max` bytes each; `got` receives them.
pub fn cpio_gz(src: impl Read, max: u64, mut keep: impl FnMut(&str) -> bool, mut got: impl FnMut(&str, Vec<u8>)) -> Res<()> {
    let mut r = io::BufReader::with_capacity(1 << 20, GzDecoder::new(src));
    let mut h = [0u8; 76];
    loop {
        r.read_exact(&mut h)?;
        if &h[0..6] != b"070707" {
            return Err("a payload that is not an odc cpio archive".into());
        }
        let mode = octal(&h[18..24])?;
        let namesize = octal(&h[59..65])?;
        let filesize = octal(&h[65..76])?;
        if namesize > 4096 {
            return Err("a cpio entry with too long a name".into());
        }
        let mut name = vec![0u8; namesize as usize];
        r.read_exact(&mut name)?;
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').to_string();
        if name == "TRAILER!!!" {
            return Ok(());
        }
        let path = name.trim_start_matches("./").trim_start_matches('/');
        let regular = mode & 0o170000 == 0o100000;
        if regular && filesize <= max && keep(path) {
            let mut buf = vec![0u8; filesize as usize];
            r.read_exact(&mut buf)?;
            got(path, buf);
        } else {
            let n = io::copy(&mut (&mut r).take(filesize), &mut io::sink())?;
            if n != filesize {
                return Err("a cpio archive cut short".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn entry(out: &mut Vec<u8>, name: &str, mode: u32, data: &[u8]) {
        let n = name.len() + 1;
        write!(out, "070707{:06o}{:06o}{:06o}{:06o}{:06o}{:06o}{:06o}{:011o}{:06o}{:011o}", 0, 0, mode, 0, 0, 1, 0, 0, n, data.len()).unwrap();
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(data);
    }

    #[test]
    fn reads_chosen_files_from_a_payload() {
        let mut c = Vec::new();
        entry(&mut c, ".", 0o040755, b"");
        entry(&mut c, "./a/b.png", 0o100644, b"PNGDATA");
        entry(&mut c, "./a/c.txt", 0o100644, b"skip me");
        entry(&mut c, "TRAILER!!!", 0, b"");
        let mut gz = GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&c).unwrap();
        let gz = gz.finish().unwrap();
        let mut got = Vec::new();
        cpio_gz(&gz[..], 1 << 20, |p| p.ends_with(".png"), |p, d| got.push((p.to_string(), d))).unwrap();
        assert_eq!(got, vec![("a/b.png".to_string(), b"PNGDATA".to_vec())]);
    }

    #[test]
    fn finds_a_member_in_the_toc() {
        let toc = "<xar><toc><file id=\"4\"><data><length>9</length><encoding style=\"application/octet-stream\"/><offset>100</offset></data><name>Scripts</name></file>\
                   <file id=\"3\"><data><length>5</length><encoding style=\"application/x-gzip\"/><offset>7</offset></data><name>Payload</name></file></toc></xar>";
        assert_eq!(member(toc, "Payload"), Some(Member { offset: 7, length: 5, gzip: true }));
        assert_eq!(member(toc, "Scripts").map(|m| m.offset), Some(100));
        assert_eq!(member(toc, "Bom"), None);
    }
}
