//! RPM packages as SUSE Linux 9.3 shipped them: a lead, a signature header,
//! the header, and a `newc` cpio payload compressed with bzip2 (or gzip).
//!
//! The package is untrusted: header sizes are bounded, and so is every file
//! taken from the payload.

use bzip2::read::BzDecoder;
use flate2::read::GzDecoder;
use std::error::Error;
use std::io::{self, Read};

type Res<T> = Result<T, Box<dyn Error>>;

pub enum Item {
    File(Vec<u8>),
    Link(String),
}

fn header_len(b: &[u8], at: usize) -> Res<usize> {
    let h = b.get(at..at + 16).ok_or("an RPM cut short")?;
    if h[0..3] != [0x8e, 0xad, 0xe8] {
        return Err("an RPM header without its magic".into());
    }
    let n = u32::from_be_bytes(h[8..12].try_into()?) as usize;
    let size = u32::from_be_bytes(h[12..16].try_into()?) as usize;
    if n > 1 << 16 || size > 64 << 20 {
        return Err("an implausible RPM header".into());
    }
    Ok(16 + 16 * n + size)
}

/// Where the payload starts.
fn payload_start(b: &[u8]) -> Res<usize> {
    if b.len() < 96 || b[0..4] != [0xed, 0xab, 0xee, 0xdb] {
        return Err("not an RPM package".into());
    }
    let sig = header_len(b, 96)?;
    let main = 96 + sig.div_ceil(8) * 8;
    Ok(main + header_len(b, main)?)
}

fn hex(b: &[u8]) -> Res<u64> {
    let s = std::str::from_utf8(b)?;
    Ok(u64::from_str_radix(s, 16)?)
}

fn skip(r: &mut impl Read, n: u64) -> Res<()> {
    if io::copy(&mut r.take(n), &mut io::sink())? != n {
        return Err("a cpio archive cut short".into());
    }
    Ok(())
}

/// Every file and symbolic link of the package whose path `keep` wants,
/// regular files up to `max` bytes. Paths have no leading `/`.
pub fn files(pkg: &[u8], max: u64, mut keep: impl FnMut(&str) -> bool, mut got: impl FnMut(&str, Item)) -> Res<()> {
    let data = &pkg[payload_start(pkg)?..];
    let r: Box<dyn Read> = if data.starts_with(b"BZh") {
        Box::new(BzDecoder::new(data))
    } else if data.starts_with(&[0x1f, 0x8b]) {
        Box::new(GzDecoder::new(data))
    } else {
        return Err("an RPM payload that is neither bzip2 nor gzip".into());
    };
    let mut r = io::BufReader::with_capacity(1 << 20, r);
    let mut h = [0u8; 110];
    loop {
        r.read_exact(&mut h)?;
        if &h[0..6] != b"070701" && &h[0..6] != b"070702" {
            return Err("a payload that is not a newc cpio archive".into());
        }
        let field = |i: usize| hex(&h[6 + i * 8..14 + i * 8]);
        let mode = field(1)?;
        let size = field(6)?;
        let namesize = field(11)?;
        if namesize > 4096 {
            return Err("a cpio entry with too long a name".into());
        }
        let mut name = vec![0u8; namesize as usize];
        r.read_exact(&mut name)?;
        skip(&mut r, (4 - (110 + namesize) % 4) % 4)?;
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').to_string();
        if name == "TRAILER!!!" {
            return Ok(());
        }
        let path = name.trim_start_matches("./").trim_start_matches('/');
        let pad = (4 - size % 4) % 4;
        let kind = mode & 0o170000;
        let wanted = (kind == 0o100000 && size <= max || kind == 0o120000 && size <= 4096) && keep(path);
        if wanted {
            let mut buf = vec![0u8; size as usize];
            r.read_exact(&mut buf)?;
            let item = if kind == 0o120000 { Item::Link(String::from_utf8_lossy(&buf).into_owned()) } else { Item::File(buf) };
            got(path, item);
        } else {
            skip(&mut r, size)?;
        }
        skip(&mut r, pad)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn entry(out: &mut Vec<u8>, name: &str, mode: u32, data: &[u8]) {
        let n = name.len() + 1;
        write!(out, "070701{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}", 1, mode, 0, 0, 1, 0, data.len(), 0, 0, 0, 0, n, 0).unwrap();
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }

    fn header(out: &mut Vec<u8>, size: usize) {
        out.extend_from_slice(&[0x8e, 0xad, 0xe8, 1, 0, 0, 0, 0]);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(size as u32).to_be_bytes());
        out.extend(std::iter::repeat(0).take(size));
    }

    #[test]
    fn reads_files_and_links() {
        let mut c = Vec::new();
        entry(&mut c, "./opt/a.png", 0o100644, b"PNG");
        entry(&mut c, "./opt/b.png", 0o120777, b"a.png");
        entry(&mut c, "./opt/c.txt", 0o100644, b"skip");
        entry(&mut c, "TRAILER!!!", 0, b"");
        let mut gz = GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&c).unwrap();
        let mut pkg = vec![0xed, 0xab, 0xee, 0xdb];
        pkg.resize(96, 0);
        header(&mut pkg, 5);
        while pkg.len() % 8 != 0 {
            pkg.push(0);
        }
        header(&mut pkg, 3);
        pkg.extend(gz.finish().unwrap());
        let mut got = Vec::new();
        files(&pkg, 1 << 20, |p| p.ends_with(".png"), |p, i| {
            got.push(match i {
                Item::File(d) => format!("{p}={}", String::from_utf8_lossy(&d)),
                Item::Link(t) => format!("{p}->{t}"),
            })
        })
        .unwrap();
        assert_eq!(got, ["opt/a.png=PNG", "opt/b.png->a.png"]);
    }
}
