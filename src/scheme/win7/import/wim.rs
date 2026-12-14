//! Reading files out of a Windows Imaging (WIM) archive, such as a Windows 7
//! DVD's `sources/install.wim`: the header, the table of resources by SHA-1,
//! an image's metadata (its tree of directory entries), and resources stored
//! raw or in LZX chunks.
//!
//! The archive is untrusted: offsets are checked, sizes are bounded, and a
//! malformed chunk is an error rather than a panic.

use super::lzx;
use super::udf::ReadAt;
use std::collections::HashMap;
use std::io;

const MAX_RESOURCE: u64 = 256 << 20;

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("WIM: {what}"))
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

#[derive(Clone, Copy, Debug)]
struct ResHdr {
    /// Bytes in the archive.
    stored: u64,
    flags: u8,
    offset: u64,
    /// Bytes once expanded.
    size: u64,
}

impl ResHdr {
    fn parse(b: &[u8]) -> ResHdr {
        let mut s = [0u8; 8];
        s[..7].copy_from_slice(&b[..7]);
        ResHdr { stored: u64::from_le_bytes(s), flags: b[7], offset: u64le(b, 8), size: u64le(b, 16) }
    }

    fn compressed(&self) -> bool {
        self.flags & 0x04 != 0
    }
}

pub struct Wim<R: ReadAt> {
    src: R,
    chunk: usize,
    lzx: bool,
    by_hash: HashMap<[u8; 20], ResHdr>,
    metadata: Vec<ResHdr>,
}

/// One image's tree, expanded.
pub struct Image {
    meta: Vec<u8>,
    root: usize,
}

impl<R: ReadAt> Wim<R> {
    pub fn open(mut src: R) -> io::Result<Wim<R>> {
        let mut h = [0u8; 208];
        src.read_at(0, &mut h)?;
        if &h[..8] != b"MSWIM\0\0\0" {
            return Err(bad("not a WIM archive"));
        }
        let flags = u32le(&h, 16);
        let chunk = u32le(&h, 20) as usize;
        if flags & 0x2 != 0 && flags & 0x40000 == 0 {
            return Err(bad("compressed with something other than LZX"));
        }
        if flags & 0x2 != 0 && chunk != 32768 {
            return Err(bad("chunks other than 32 KiB are not supported"));
        }
        let table = ResHdr::parse(&h[48..72]);
        let mut wim = Wim { src, chunk: 32768, lzx: flags & 0x2 != 0, by_hash: HashMap::new(), metadata: Vec::new() };
        let t = wim.resource(&table)?;
        for e in t.chunks_exact(50) {
            let r = ResHdr::parse(&e[..24]);
            if r.flags & 0x10 != 0 {
                return Err(bad("solid resources are not supported"));
            }
            if r.flags & 0x02 != 0 {
                wim.metadata.push(r);
            } else {
                wim.by_hash.insert(e[30..50].try_into().unwrap(), r);
            }
        }
        Ok(wim)
    }

    pub fn images(&self) -> usize {
        self.metadata.len()
    }

    fn resource(&mut self, r: &ResHdr) -> io::Result<Vec<u8>> {
        if r.size > MAX_RESOURCE || r.stored > MAX_RESOURCE {
            return Err(bad("a resource is too large"));
        }
        let mut stored = vec![0; r.stored as usize];
        self.src.read_at(r.offset, &mut stored)?;
        if !r.compressed() || !self.lzx {
            stored.truncate(r.size as usize);
            if stored.len() as u64 != r.size {
                return Err(bad("short resource"));
            }
            return Ok(stored);
        }
        let size = r.size as usize;
        let n = size.div_ceil(self.chunk);
        let entry = if r.size > u32::MAX as u64 { 8 } else { 4 };
        let table_len = (n.saturating_sub(1)) * entry;
        if table_len > stored.len() {
            return Err(bad("chunk table overflows"));
        }
        let mut starts = vec![0usize];
        for i in 0..n.saturating_sub(1) {
            let o = i * entry;
            starts.push(if entry == 4 { u32le(&stored, o) as usize } else { u64le(&stored, o) as usize });
        }
        let data = &stored[table_len..];
        starts.push(data.len());
        let mut out = Vec::with_capacity(size);
        for i in 0..n {
            let (a, b) = (starts[i], starts[i + 1]);
            if a > b || b > data.len() {
                return Err(bad("chunk offsets out of order"));
            }
            let want = (size - i * self.chunk).min(self.chunk);
            let c = &data[a..b];
            if c.len() == want {
                out.extend_from_slice(c);
            } else {
                out.extend(lzx::decompress(c, want).ok_or_else(|| bad("a chunk does not decompress"))?);
            }
        }
        Ok(out)
    }

    /// Image `index`, counted from 1.
    pub fn image(&mut self, index: usize) -> io::Result<Image> {
        let r = *self.metadata.get(index.wrapping_sub(1)).ok_or_else(|| bad("no such image"))?;
        let meta = self.resource(&r)?;
        let sec = u32le(&meta, 0) as usize;
        let root = ((sec + 7) & !7).max(8);
        if root + 102 > meta.len() {
            return Err(bad("metadata too short"));
        }
        Ok(Image { meta, root })
    }

    /// The bytes of the file at `path` (`/`-separated, any case) in `img`.
    pub fn read(&mut self, img: &Image, path: &str) -> io::Result<Vec<u8>> {
        let hash = img.find(path).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.to_string()))?;
        if hash == [0; 20] {
            return Ok(Vec::new());
        }
        let r = *self.by_hash.get(&hash).ok_or_else(|| bad("a file's data is missing"))?;
        self.resource(&r)
    }
}

impl Image {
    fn dentry(&self, at: usize) -> Option<Dentry> {
        let m = &self.meta;
        let len = u64le(m, at) as usize;
        if len < 102 || at + len > m.len() {
            return None;
        }
        let name_len = u16le(m, at + 100) as usize;
        let name: Vec<u16> = m.get(at + 102..at + 102 + name_len)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let streams = u16le(m, at + 96) as usize;
        let mut hash: [u8; 20] = m[at + 64..at + 84].try_into().unwrap();
        // Past the entry: its alternate data streams, one of which may be
        // the unnamed one.
        let mut next = at + ((len + 7) & !7);
        for _ in 0..streams {
            let sl = u64le(m, next) as usize;
            if sl < 38 || next + sl > m.len() {
                return None;
            }
            if hash == [0; 20] && u16le(m, next + 36) == 0 {
                hash = m[next + 16..next + 36].try_into().unwrap();
            }
            next += (sl + 7) & !7;
        }
        Some(Dentry {
            name: String::from_utf16_lossy(&name),
            dir: u32le(m, at + 8) & 0x10 != 0,
            subdir: u64le(m, at + 16) as usize,
            hash,
            next,
        })
    }

    /// The children of the directory whose entries start at `at`.
    fn children(&self, mut at: usize) -> Vec<Dentry> {
        let mut out = Vec::new();
        while at != 0 && out.len() < 100_000 {
            match self.dentry(at) {
                Some(d) => {
                    at = d.next;
                    out.push(d);
                }
                None => break,
            }
        }
        out
    }

    fn find(&self, path: &str) -> Option<[u8; 20]> {
        let mut cur = self.dentry(self.root)?;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if !cur.dir {
                return None;
            }
            cur = self.children(cur.subdir).into_iter().find(|d| d.name.eq_ignore_ascii_case(part))?;
        }
        (!cur.dir).then_some(cur.hash)
    }

    /// The names in the directory at `path`.
    pub fn list(&self, path: &str) -> Vec<String> {
        let mut cur = match self.dentry(self.root) {
            Some(d) => d,
            None => return vec![],
        };
        for part in path.split('/').filter(|p| !p.is_empty()) {
            match self.children(cur.subdir).into_iter().find(|d| d.dir && d.name.eq_ignore_ascii_case(part)) {
                Some(d) => cur = d,
                None => return vec![],
            }
        }
        self.children(cur.subdir).into_iter().map(|d| d.name).collect()
    }
}

struct Dentry {
    name: String,
    dir: bool,
    subdir: usize,
    hash: [u8; 20],
    next: usize,
}
