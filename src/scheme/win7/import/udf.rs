//! Enough of UDF (ECMA-167, as on a Windows 7 DVD) to find a file by path
//! and read it: the anchor, the partition, the file set, directories of
//! file identifiers, and file entries with short, long or embedded
//! allocation descriptors.
//!
//! The image is untrusted: every extent is checked against the image's size
//! and the walk is bounded in depth and in directory size.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const SECTOR: u64 = 2048;
const MAX_DIR_BYTES: u64 = 8 << 20;
const MAX_DEPTH: usize = 32;
const MAX_EXTENTS: usize = 4096;

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("UDF: {what}"))
}

fn u16le(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32le(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn u64le(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap()))
}

/// Something that reads at an offset: an image, or a file inside one.
pub trait ReadAt {
    /// Fill `buf` from `pos`; reading past the end is an error.
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<()>;
}

impl ReadAt for File {
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<()> {
        self.seek(SeekFrom::Start(pos))?;
        self.read_exact(buf)
    }
}

/// Where a file's bytes are: runs of the image, or bytes kept in its entry.
enum Data {
    Extents(Vec<(u64, u64)>),
    Inline(Vec<u8>),
}

/// A file in the image.
pub struct Node {
    pub dir: bool,
    pub size: u64,
    data: Data,
}

pub struct Udf {
    image: File,
    image_size: u64,
    /// Byte offset of the partition's first block.
    part: u64,
    root: Node,
}

/// A file of the image opened for reading.
pub struct FileIn<'a> {
    udf: &'a mut Udf,
    node: Node,
}

impl Udf {
    pub fn open(path: &Path) -> io::Result<Udf> {
        let image = File::open(path)?;
        let image_size = image.metadata()?.len();
        let mut u = Udf { image, image_size, part: 0, root: Node { dir: true, size: 0, data: Data::Inline(vec![]) } };
        let anchor = u.sector(256)?;
        if u16le(&anchor, 0) != 2 {
            return Err(bad("no anchor volume descriptor (not a UDF image)"));
        }
        let (vds_len, vds_at) = (u32le(&anchor, 16) as u64, u32le(&anchor, 20) as u64);
        let mut part = None;
        let mut fsd = None;
        for i in 0..(vds_len / SECTOR).min(64) {
            let d = u.sector(vds_at + i)?;
            match u16le(&d, 0) {
                5 => part = Some(u32le(&d, 188) as u64),
                6 => {
                    if u32le(&d, 212) as u64 != SECTOR {
                        return Err(bad("logical blocks are not 2048 bytes"));
                    }
                    fsd = Some(u32le(&d, 248 + 4) as u64);
                }
                8 => break,
                _ => {}
            }
        }
        let (part, fsd) = (part.ok_or_else(|| bad("no partition"))?, fsd.ok_or_else(|| bad("no logical volume"))?);
        u.part = part * SECTOR;
        let set = u.block(fsd)?;
        if u16le(&set, 0) != 256 {
            return Err(bad("no file set descriptor"));
        }
        u.root = u.entry(u32le(&set, 400 + 4) as u64)?;
        Ok(u)
    }

    fn sector(&mut self, n: u64) -> io::Result<Vec<u8>> {
        let mut b = vec![0; SECTOR as usize];
        self.raw(n * SECTOR, &mut b)?;
        Ok(b)
    }

    fn block(&mut self, lbn: u64) -> io::Result<Vec<u8>> {
        let mut b = vec![0; SECTOR as usize];
        self.raw(self.part + lbn * SECTOR, &mut b)?;
        Ok(b)
    }

    fn raw(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<()> {
        if pos.checked_add(buf.len() as u64).is_none_or(|end| end > self.image_size) {
            return Err(bad("an extent runs past the end of the image"));
        }
        self.image.read_at(pos, buf)
    }

    /// The file entry at logical block `lbn`.
    fn entry(&mut self, lbn: u64) -> io::Result<Node> {
        let e = self.block(lbn)?;
        let (size, l_ea, l_ad, start) = match u16le(&e, 0) {
            261 => (u64le(&e, 56), u32le(&e, 168) as usize, u32le(&e, 172) as usize, 176),
            266 => (u64le(&e, 56), u32le(&e, 208) as usize, u32le(&e, 212) as usize, 216),
            _ => return Err(bad("expected a file entry")),
        };
        let dir = e[16 + 11] == 4;
        let ads = e.get(start + l_ea..start + l_ea + l_ad).ok_or_else(|| bad("allocation descriptors overflow"))?;
        let data = match u16le(&e, 16 + 18) & 7 {
            3 => Data::Inline(ads[..ads.len().min(size as usize)].to_vec()),
            kind @ (0 | 1) => {
                let step = if kind == 0 { 8 } else { 16 };
                let mut runs = Vec::new();
                let mut left = size;
                for ad in ads.chunks_exact(step) {
                    let len = (u32le(ad, 0) & 0x3FFF_FFFF) as u64;
                    if len == 0 || left == 0 {
                        break;
                    }
                    if u32le(ad, 0) >> 30 == 3 {
                        return Err(bad("continued allocation descriptors are not supported"));
                    }
                    let len = len.min(left);
                    runs.push((self.part + u32le(ad, 4) as u64 * SECTOR, len));
                    left -= len;
                    if runs.len() > MAX_EXTENTS {
                        return Err(bad("too many extents"));
                    }
                }
                Data::Extents(runs)
            }
            _ => return Err(bad("extended allocation descriptors are not supported")),
        };
        Ok(Node { dir, size, data })
    }

    fn read_node(&mut self, n: &Node, pos: u64, buf: &mut [u8]) -> io::Result<()> {
        if pos.checked_add(buf.len() as u64).is_none_or(|end| end > n.size) {
            return Err(bad("read past the end of a file"));
        }
        match &n.data {
            Data::Inline(b) => {
                let s = b.get(pos as usize..pos as usize + buf.len()).ok_or_else(|| bad("short inline data"))?;
                buf.copy_from_slice(s);
            }
            Data::Extents(runs) => {
                let (mut pos, mut done, mut base) = (pos, 0usize, 0u64);
                for &(at, len) in runs {
                    if done == buf.len() {
                        break;
                    }
                    if pos < base + len {
                        let off = pos - base;
                        let n = ((len - off) as usize).min(buf.len() - done);
                        self.raw(at + off, &mut buf[done..done + n])?;
                        done += n;
                        pos += n as u64;
                    }
                    base += len;
                }
                if done < buf.len() {
                    return Err(bad("a file is shorter than its size"));
                }
            }
        }
        Ok(())
    }

    /// The entries of a directory: (name, file entry block, is directory).
    fn list(&mut self, dir: &Node) -> io::Result<Vec<(String, u64)>> {
        if dir.size > MAX_DIR_BYTES {
            return Err(bad("directory too large"));
        }
        let mut d = vec![0; dir.size as usize];
        self.read_node(dir, 0, &mut d)?;
        let mut out = Vec::new();
        let mut o = 0;
        while o + 38 <= d.len() {
            if u16le(&d, o) != 257 {
                break;
            }
            let chars = d[o + 18];
            let l_fi = d[o + 19] as usize;
            let lbn = u32le(&d, o + 20 + 4) as u64;
            let l_iu = u16le(&d, o + 36) as usize;
            let name_at = o + 38 + l_iu;
            let name = d.get(name_at..name_at + l_fi).unwrap_or(&[]);
            if chars & 0x0C == 0 && !name.is_empty() {
                out.push((decode_name(name), lbn));
            }
            o = (name_at + l_fi + 3) & !3;
        }
        Ok(out)
    }

    /// The file at `path` (components separated by `/`, any case).
    pub fn open_file(&mut self, path: &str) -> io::Result<FileIn<'_>> {
        let mut node = Node { dir: true, size: self.root.size, data: clone_data(&self.root.data) };
        for (depth, part) in path.split('/').filter(|p| !p.is_empty()).enumerate() {
            if depth > MAX_DEPTH || !node.dir {
                return Err(io::Error::new(io::ErrorKind::NotFound, path.to_string()));
            }
            let hit = self.list(&node)?.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(part));
            let (_, lbn) = hit.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.to_string()))?;
            node = self.entry(lbn)?;
        }
        Ok(FileIn { udf: self, node })
    }
}

fn clone_data(d: &Data) -> Data {
    match d {
        Data::Extents(r) => Data::Extents(r.clone()),
        Data::Inline(b) => Data::Inline(b.clone()),
    }
}

/// A dstring-less OSTA compressed unicode name.
fn decode_name(b: &[u8]) -> String {
    match b[0] {
        16 => {
            let units: Vec<u16> = b[1..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        _ => b[1..].iter().map(|&c| c as char).collect(),
    }
}

impl ReadAt for FileIn<'_> {
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<()> {
        self.udf.read_node(&self.node, pos, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_both_encodings() {
        assert_eq!(decode_name(b"\x08SOURCES"), "SOURCES");
        assert_eq!(decode_name(&[16, 0, b'w', 0, b'i', 0, b'm']), "wim");
    }
}
