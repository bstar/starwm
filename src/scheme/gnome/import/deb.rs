//! Debian packages: an `ar` archive whose `data.tar.gz` holds the files.
//! The package is untrusted: sizes are checked against what is there, and
//! a member is never larger than the limit given.

use flate2::read::GzDecoder;
use std::io::Read;

/// The members of an `ar` archive: (name, bytes).
pub fn ar(b: &[u8]) -> Option<Vec<(String, &[u8])>> {
    let mut out = vec![];
    let mut p = b.strip_prefix(b"!<arch>\n").map(|_| 8)?;
    while p + 60 <= b.len() {
        let h = &b[p..p + 60];
        let name = String::from_utf8_lossy(&h[..16]).trim().trim_end_matches('/').to_string();
        let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        let data = b.get(p + 60..p + 60 + size)?;
        out.push((name, data));
        p += 60 + size + size % 2;
    }
    Some(out)
}

fn octal(f: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(f).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

fn cstr(f: &[u8]) -> String {
    let end = f.iter().position(|&c| c == 0).unwrap_or(f.len());
    String::from_utf8_lossy(&f[..end]).into_owned()
}

/// Every regular file in a tar stream, its path without a leading "./",
/// handed to `each` with its bytes; files over `limit` bytes are skipped.
/// `want` decides from the path whether the bytes are read at all.
pub fn tar(mut r: impl Read, limit: u64, want: impl Fn(&str) -> bool, mut each: impl FnMut(&str, Vec<u8>)) -> std::io::Result<()> {
    let mut long: Option<String> = None;
    let mut h = [0u8; 512];
    loop {
        if r.read_exact(&mut h).is_err() || h.iter().all(|&c| c == 0) {
            return Ok(());
        }
        let size = octal(&h[124..136]).ok_or_else(|| std::io::Error::other("bad tar size"))?;
        let kind = h[156];
        let mut name = match long.take() {
            Some(n) => n,
            None => {
                let n = cstr(&h[..100]);
                let prefix = if &h[257..262] == b"ustar" { cstr(&h[345..500]) } else { String::new() };
                if prefix.is_empty() { n } else { format!("{prefix}/{n}") }
            }
        };
        let padded = size.div_ceil(512) * 512;
        let read = if kind == b'L' {
            size <= 65536
        } else {
            (kind == b'0' || kind == 0) && size <= limit && want(name.trim_start_matches("./"))
        };
        if read {
            let mut data = vec![0u8; size as usize];
            r.read_exact(&mut data)?;
            std::io::copy(&mut (&mut r).take(padded - size), &mut std::io::sink())?;
            if kind == b'L' {
                long = Some(cstr(&data));
                continue;
            }
            while let Some(n) = name.strip_prefix("./") {
                name = n.to_string();
            }
            each(&name, data);
        } else {
            let skipped = std::io::copy(&mut (&mut r).take(padded), &mut std::io::sink())?;
            if skipped < padded {
                return Ok(());
            }
        }
    }
}

/// The files of a package's data archive, as `tar` hands them.
pub fn files(deb: &[u8], limit: u64, want: impl Fn(&str) -> bool, each: impl FnMut(&str, Vec<u8>)) -> std::io::Result<()> {
    let members = ar(deb).ok_or_else(|| std::io::Error::other("not a Debian package"))?;
    let (_, data) = members
        .into_iter()
        .find(|(n, _)| n == "data.tar.gz")
        .ok_or_else(|| std::io::Error::other("no data.tar.gz in the package"))?;
    tar(GzDecoder::new(data), limit, want, each)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, size: usize, kind: u8) -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        let s = format!("{size:011o}");
        h[124..135].copy_from_slice(s.as_bytes());
        h[156] = kind;
        h
    }

    fn pad(v: &mut Vec<u8>) {
        while v.len() % 512 != 0 {
            v.push(0);
        }
    }

    #[test]
    fn reads_a_package() {
        let mut t = header("./usr/share/a.txt", 5, b'0');
        t.extend_from_slice(b"hello");
        pad(&mut t);
        t.extend(header("./usr/", 0, b'5'));
        let long = "./usr/share/icons/a-very-long-name/".repeat(4) + "x.png";
        t.extend(header("././@LongLink", long.len() + 1, b'L'));
        t.extend_from_slice(long.as_bytes());
        t.push(0);
        pad(&mut t);
        t.extend(header("ignored", 3, b'0'));
        t.extend_from_slice(b"abc");
        pad(&mut t);
        t.extend(header("./skip.bin", 3, b'0'));
        t.extend_from_slice(b"zzz");
        pad(&mut t);
        t.extend(vec![0u8; 1024]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &t).unwrap();
        let gz = gz.finish().unwrap();
        let mut deb = b"!<arch>\n".to_vec();
        for (n, d) in [("debian-binary", &b"2.0\n"[..]), ("data.tar.gz", &gz[..])] {
            deb.extend(format!("{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", n, 0, 0, 0, 100644, d.len()).into_bytes());
            deb.extend_from_slice(d);
            if d.len() % 2 == 1 {
                deb.push(b'\n');
            }
        }
        let mut got = vec![];
        files(&deb, 1 << 20, |p| !p.ends_with(".bin"), |p, d| got.push((p.to_string(), d))).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], ("usr/share/a.txt".to_string(), b"hello".to_vec()));
        assert_eq!(got[1], (long.trim_start_matches("./").to_string(), b"abc".to_vec()));
        assert!(files(b"not a deb", 10, |_| true, |_, _| {}).is_err());
    }
}
