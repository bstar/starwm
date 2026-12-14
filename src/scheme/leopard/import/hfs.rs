//! HFS+ as Apple's install DVDs carry it: the Apple Partition Map that
//! holds the volume, the volume header, the catalog B-tree listing every
//! file and folder, and the extents overflow B-tree for fragmented files.
//! Only what reading files by path needs; nothing is ever written.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn be16(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |s| u16::from_be_bytes([s[0], s[1]]))
}
fn be32(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}
fn be64(b: &[u8], o: usize) -> u64 {
    (be32(b, o) as u64) << 32 | be32(b, o + 4) as u64
}

/// Where one fork of a file lies: its length and its runs of blocks.
#[derive(Clone, Debug, Default)]
pub struct Fork {
    pub size: u64,
    total_blocks: u32,
    /// (start block, block count).
    extents: Vec<(u32, u32)>,
}

impl Fork {
    fn parse(b: &[u8]) -> Fork {
        let extents = (0..8)
            .map(|i| (be32(b, 16 + i * 8), be32(b, 20 + i * 8)))
            .filter(|e| e.1 > 0)
            .collect();
        Fork { size: be64(b, 0), total_blocks: be32(b, 12), extents }
    }
    fn blocks(&self) -> u64 {
        self.extents.iter().map(|e| e.1 as u64).sum()
    }
}

/// The byte offset of the HFS+ volume in `f`: at 0 for a bare volume, else
/// the first Apple_HFS partition of an Apple Partition Map.
fn find_volume(f: &mut File) -> Res<u64> {
    let mut b = [0u8; 2048];
    f.seek(SeekFrom::Start(0))?;
    let n = f.read(&mut b)?;
    if n >= 1026 && matches!(&b[1024..1026], b"H+" | b"HX") {
        return Ok(0);
    }
    if &b[0..2] != b"ER" {
        return Err("not an HFS+ volume or an Apple-partitioned disc image".into());
    }
    let block = be16(&b, 2).max(512) as u64;
    let mut map = [0u8; 512];
    let mut count = 1u64;
    let mut i = 1u64;
    while i <= count && i < 256 {
        f.seek(SeekFrom::Start(i * block))?;
        f.read_exact(&mut map)?;
        if &map[0..2] != b"PM" {
            break;
        }
        count = be32(&map, 4) as u64;
        let start = be32(&map, 8) as u64;
        let kind = &map[48..80];
        let kind = &kind[..kind.iter().position(|&c| c == 0).unwrap_or(32)];
        if kind == b"Apple_HFS" || kind == b"Apple_HFSX" {
            return Ok(start * block);
        }
        i += 1;
    }
    Err("the partition map has no Apple_HFS partition".into())
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub data: Fork,
    pub id: u32,
}

pub struct Volume {
    f: File,
    base: u64,
    block: u64,
    pub name: String,
    /// Every file by its path from the volume's root, with `/` between.
    pub files: HashMap<String, Entry>,
    overflow: HashMap<u32, Vec<(u32, u32, u32)>>,
}

/// One B-tree: its fork, node size and the leaf records in order.
fn leaves(vol: &mut Volume, fork: &Fork) -> Res<Vec<Vec<u8>>> {
    let mut head = vec![0u8; 512];
    vol.read_fork_at(fork, 0, &mut head)?;
    let node_size = be16(&head, 32) as usize;
    if !(512..=32768).contains(&node_size) {
        return Err("a B-tree with a bad node size".into());
    }
    let mut node = be32(&head, 24);
    let mut out = Vec::new();
    let mut buf = vec![0u8; node_size];
    let mut seen = 0usize;
    let max_nodes = (fork.size / node_size as u64) as usize + 1;
    while node != 0 {
        seen += 1;
        if seen > max_nodes {
            return Err("a B-tree whose leaves loop".into());
        }
        vol.read_fork_at(fork, node as u64 * node_size as u64, &mut buf)?;
        if buf[8] as i8 != -1 {
            return Err("a B-tree leaf link to a node that is not a leaf".into());
        }
        let n = be16(&buf, 10) as usize;
        for i in 0..n {
            let a = be16(&buf, node_size - 2 * (i + 1)) as usize;
            let b = be16(&buf, node_size - 2 * (i + 2)) as usize;
            if a < 14 || b <= a || b > node_size {
                continue;
            }
            out.push(buf[a..b].to_vec());
        }
        node = be32(&buf, 0);
    }
    Ok(out)
}

fn name16(b: &[u8], o: usize) -> String {
    let n = be16(b, o) as usize;
    let units: Vec<u16> = (0..n).map(|i| be16(b, o + 2 + i * 2)).collect();
    String::from_utf16_lossy(&units).replace('/', ":")
}

impl Volume {
    pub fn open(path: &Path) -> Res<Volume> {
        let mut f = File::open(path)?;
        let base = find_volume(&mut f)?;
        let mut vh = [0u8; 512];
        f.seek(SeekFrom::Start(base + 1024))?;
        f.read_exact(&mut vh)?;
        if !matches!(&vh[0..2], b"H+" | b"HX") {
            return Err("the partition holds no HFS+ volume".into());
        }
        let block = be32(&vh, 40) as u64;
        if !block.is_power_of_two() || !(512..=65536).contains(&block) {
            return Err("an HFS+ volume with a bad block size".into());
        }
        let ext_fork = Fork::parse(&vh[192..272]);
        let cat_fork = Fork::parse(&vh[272..352]);
        let mut vol = Volume { f, base, block, name: String::new(), files: HashMap::new(), overflow: HashMap::new() };

        // The extents overflow file first: the catalog may need it.
        for rec in leaves(&mut vol, &ext_fork)? {
            let (fork_type, id, start) = (rec[2], be32(&rec, 4), be32(&rec, 8));
            if be16(&rec, 0) != 10 || fork_type != 0 || rec.len() < 12 + 64 {
                continue;
            }
            let runs = vol.overflow.entry(id).or_default();
            let mut at = start;
            for i in 0..8 {
                let (s, c) = (be32(&rec, 12 + i * 8), be32(&rec, 16 + i * 8));
                if c > 0 {
                    runs.push((at, s, c));
                    at += c;
                }
            }
        }
        let cat_fork = vol.complete(cat_fork, 4);

        // Folders by id (parent, name), and files.
        let mut folders: HashMap<u32, (u32, String)> = HashMap::new();
        let mut files: Vec<(u32, String, Entry)> = Vec::new();
        for rec in leaves(&mut vol, &cat_fork)? {
            let klen = be16(&rec, 0) as usize;
            let parent = be32(&rec, 2);
            let name = name16(&rec, 6);
            let d = 2 + klen;
            match be16(&rec, d) {
                1 => {
                    folders.insert(be32(&rec, d + 8), (parent, name));
                }
                2 if rec.len() >= d + 248 => {
                    let id = be32(&rec, d + 8);
                    files.push((parent, name, Entry { data: Fork::parse(&rec[d + 88..d + 168]), id }));
                }
                _ => {}
            }
        }
        vol.name = folders.get(&2).map(|f| f.1.clone()).unwrap_or_default();
        let mut paths: HashMap<u32, Option<String>> = HashMap::new();
        fn path_of(id: u32, folders: &HashMap<u32, (u32, String)>, memo: &mut HashMap<u32, Option<String>>, depth: u32) -> Option<String> {
            if id == 2 {
                return Some(String::new());
            }
            if let Some(p) = memo.get(&id) {
                return p.clone();
            }
            let (parent, name) = folders.get(&id)?;
            let p = if depth > 64 {
                None
            } else {
                path_of(*parent, folders, memo, depth + 1).map(|pp| if pp.is_empty() { name.clone() } else { format!("{pp}/{name}") })
            };
            memo.insert(id, p.clone());
            p
        }
        for (parent, name, mut e) in files {
            let Some(dir) = path_of(parent, &folders, &mut paths, 0) else { continue };
            e.data = vol.complete(e.data, e.id);
            let p = if dir.is_empty() { name } else { format!("{dir}/{name}") };
            vol.files.insert(p, e);
        }
        Ok(vol)
    }

    /// A fork with the runs the overflow file holds past its first eight.
    fn complete(&self, mut fork: Fork, id: u32) -> Fork {
        if fork.blocks() < fork.total_blocks as u64 {
            if let Some(runs) = self.overflow.get(&id) {
                let mut runs = runs.clone();
                runs.sort();
                let mut have = fork.blocks() as u32;
                for (at, s, c) in runs {
                    if at == have {
                        fork.extents.push((s, c));
                        have += c;
                    }
                }
            }
        }
        fork
    }

    /// Fill `buf` from byte `pos` of a fork.
    pub fn read_fork_at(&mut self, fork: &Fork, pos: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut done = 0usize;
        let mut pos = pos;
        while done < buf.len() {
            let mut skip = pos;
            let mut hit = None;
            for &(start, count) in &fork.extents {
                let len = count as u64 * self.block;
                if skip < len {
                    hit = Some((start as u64 * self.block + skip, len - skip));
                    break;
                }
                skip -= len;
            }
            let Some((at, room)) = hit else {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of a file"));
            };
            let n = (buf.len() - done).min(room as usize);
            self.f.seek(SeekFrom::Start(self.base + at))?;
            self.f.read_exact(&mut buf[done..done + n])?;
            done += n;
            pos += n as u64;
        }
        Ok(())
    }

    pub fn entry(&self, path: &str) -> Option<Entry> {
        self.files.get(path.trim_start_matches('/')).cloned()
    }

    /// A whole file, up to `max` bytes long.
    pub fn read(&mut self, path: &str, max: u64) -> Res<Vec<u8>> {
        let e = self.entry(path).ok_or_else(|| format!("no {path} on the volume"))?;
        if e.data.size > max {
            return Err(format!("{path} is too large").into());
        }
        let mut buf = vec![0u8; e.data.size as usize];
        self.read_fork_at(&e.data, 0, &mut buf)?;
        Ok(buf)
    }

    /// Paths of the files directly in `dir`.
    pub fn list(&self, dir: &str) -> Vec<String> {
        let dir = dir.trim_matches('/');
        let mut out: Vec<String> = self
            .files
            .keys()
            .filter(|p| p.rsplit_once('/').map_or(dir.is_empty(), |(d, _)| d == dir))
            .cloned()
            .collect();
        out.sort();
        out
    }
}

/// Sequential reads of a span of a fork.
pub struct ForkReader<'a> {
    pub vol: &'a mut Volume,
    pub fork: Fork,
    pub pos: u64,
    pub end: u64,
}

impl Read for ForkReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.end.saturating_sub(self.pos)).min(1 << 20) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.vol.read_fork_at(&self.fork, self.pos, &mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_lists_its_runs() {
        let mut b = [0u8; 80];
        b[7] = 100;
        b[15] = 3;
        b[19] = 10;
        b[23] = 2;
        b[27] = 20;
        b[31] = 1;
        let f = Fork::parse(&b);
        assert_eq!(f.size, 100);
        assert_eq!(f.extents, vec![(10, 2), (20, 1)]);
        assert_eq!(f.blocks(), 3);
    }

    #[test]
    fn utf16_names_with_slashes() {
        let b = [0, 3, 0, b'a', 0, b'/', 0, b'b'];
        assert_eq!(name16(&b, 0), "a:b");
    }
}
