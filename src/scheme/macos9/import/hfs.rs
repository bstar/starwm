//! HFS, the Mac OS Standard format Mac OS 9's install CD is in: the
//! Apple Partition Map, the master directory block, the catalog B-tree and
//! the extents overflow B-tree, with both forks of every file. Only what
//! reading files by path needs; nothing is ever written.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

pub fn be16(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |s| u16::from_be_bytes([s[0], s[1]]))
}
pub fn be32(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// Mac OS Roman's upper half.
const ROMAN: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// Mac OS Roman text as UTF-8.
pub fn roman(b: &[u8]) -> String {
    b.iter()
        .map(|&c| if c < 0x80 { c as char } else { ROMAN.chars().nth(c as usize - 0x80).unwrap_or('?') })
        .collect()
}

/// Where one fork of a file lies: its length and its runs of blocks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fork {
    pub size: u64,
    /// (start block, block count).
    extents: Vec<(u32, u32)>,
}

impl Fork {
    fn parse(size: u32, rec: &[u8]) -> Fork {
        let extents = (0..3).map(|i| (be16(rec, i * 4) as u32, be16(rec, i * 4 + 2) as u32)).filter(|e| e.1 > 0).collect();
        Fork { size: size as u64, extents }
    }
    fn blocks(&self) -> u32 {
        self.extents.iter().map(|e| e.1).sum()
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub data: Fork,
    pub rsrc: Fork,
    pub kind: [u8; 4],
    pub creator: [u8; 4],
    id: u32,
}

/// The byte offset of the HFS volume: the first Apple_HFS partition of an
/// Apple Partition Map, or 0 for a bare volume.
fn find_volume(f: &mut File) -> Res<u64> {
    let mut b = [0u8; 1026];
    f.seek(SeekFrom::Start(0))?;
    f.read_exact(&mut b)?;
    if &b[1024..1026] == b"BD" {
        return Ok(0);
    }
    if &b[0..2] != b"ER" {
        return Err("not an HFS volume or an Apple-partitioned disc image".into());
    }
    let mut map = [0u8; 512];
    let mut count = 1u64;
    let mut i = 1u64;
    // The map's entries are 512 bytes apart whatever the block size says.
    while i <= count && i < 256 {
        f.seek(SeekFrom::Start(i * 512))?;
        f.read_exact(&mut map)?;
        if &map[0..2] != b"PM" {
            break;
        }
        count = be32(&map, 4) as u64;
        let kind = &map[48..80];
        let kind = &kind[..kind.iter().position(|&c| c == 0).unwrap_or(32)];
        if kind == b"Apple_HFS" {
            return Ok(be32(&map, 8) as u64 * 512);
        }
        i += 1;
    }
    Err("the partition map has no Apple_HFS partition".into())
}

pub struct Volume {
    f: File,
    /// Where allocation block 0 starts.
    blocks_at: u64,
    block: u64,
    pub name: String,
    /// Every file by its path from the volume's root, with `/` between.
    pub files: HashMap<String, Entry>,
    /// Every folder's path.
    pub folders: Vec<String>,
    /// (file id, resource fork?) to (first block, start, count).
    overflow: HashMap<(u32, bool), Vec<(u32, u32, u32)>>,
}

impl Volume {
    pub fn open(path: &Path) -> Res<Volume> {
        let mut f = File::open(path)?;
        let base = find_volume(&mut f)?;
        let mut mdb = [0u8; 162];
        f.seek(SeekFrom::Start(base + 1024))?;
        f.read_exact(&mut mdb)?;
        if &mdb[0..2] != b"BD" {
            return Err("the partition holds no HFS volume".into());
        }
        if be16(&mdb, 124) == 0x482B {
            return Err("an HFS+ volume in an HFS wrapper".into());
        }
        let block = be32(&mdb, 20) as u64;
        if block == 0 || block % 512 != 0 || block > 1 << 24 {
            return Err("an HFS volume with a bad block size".into());
        }
        let blocks_at = base + be16(&mdb, 28) as u64 * 512;
        let ext_fork = Fork::parse(be32(&mdb, 130), &mdb[134..146]);
        let cat_fork = Fork::parse(be32(&mdb, 146), &mdb[150..162]);
        let mut vol = Volume { f, blocks_at, block, name: String::new(), files: HashMap::new(), folders: Vec::new(), overflow: HashMap::new() };

        for rec in leaves(&mut vol, &ext_fork)? {
            if rec.len() < 8 + 12 || rec[0] < 7 {
                continue;
            }
            let (rsrc, id, start) = (rec[1] == 0xFF, be32(&rec, 2), be16(&rec, 6) as u32);
            let runs = vol.overflow.entry((id, rsrc)).or_default();
            let mut at = start;
            for i in 0..3 {
                let (s, c) = (be16(&rec, 8 + i * 4) as u32, be16(&rec, 10 + i * 4) as u32);
                if c > 0 {
                    runs.push((at, s, c));
                    at += c;
                }
            }
        }
        let cat_fork = vol.complete(cat_fork, 4, false);

        let mut folders: HashMap<u32, (u32, String)> = HashMap::new();
        let mut files: Vec<(u32, String, Entry)> = Vec::new();
        for rec in leaves(&mut vol, &cat_fork)? {
            let klen = rec[0] as usize;
            if klen < 6 || rec.len() < klen + 2 {
                continue;
            }
            let parent = be32(&rec, 2);
            let n = (rec[6] as usize).min(klen - 6).min(31);
            let name = roman(&rec[7..7 + n]).replace('/', ":");
            let d = (klen + 2) & !1;
            match rec.get(d) {
                Some(1) if rec.len() >= d + 10 => {
                    folders.insert(be32(&rec, d + 6), (parent, name));
                }
                Some(2) if rec.len() >= d + 98 => {
                    let r = &rec[d..];
                    let mut kind = [0u8; 4];
                    let mut creator = [0u8; 4];
                    kind.copy_from_slice(&r[4..8]);
                    creator.copy_from_slice(&r[8..12]);
                    let e = Entry {
                        data: Fork::parse(be32(r, 26), &r[74..86]),
                        rsrc: Fork::parse(be32(r, 36), &r[86..98]),
                        kind,
                        creator,
                        id: be32(r, 20),
                    };
                    files.push((parent, name, e));
                }
                _ => {}
            }
        }
        vol.name = folders.get(&2).map(|f| f.1.clone()).unwrap_or_default();
        let mut memo: HashMap<u32, Option<String>> = HashMap::new();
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
        let ids: Vec<u32> = folders.keys().copied().collect();
        for id in ids {
            if let Some(p) = path_of(id, &folders, &mut memo, 0) {
                if !p.is_empty() {
                    vol.folders.push(p);
                }
            }
        }
        vol.folders.sort();
        for (parent, name, mut e) in files {
            let Some(dir) = path_of(parent, &folders, &mut memo, 0) else { continue };
            e.data = vol.complete(e.data, e.id, false);
            e.rsrc = vol.complete(e.rsrc, e.id, true);
            let p = if dir.is_empty() { name } else { format!("{dir}/{name}") };
            vol.files.insert(p, e);
        }
        Ok(vol)
    }

    /// A fork with the runs the overflow file holds past its first three.
    fn complete(&self, mut fork: Fork, id: u32, rsrc: bool) -> Fork {
        let need = fork.size.div_ceil(self.block) as u32;
        if fork.blocks() < need {
            if let Some(runs) = self.overflow.get(&(id, rsrc)) {
                let mut runs = runs.clone();
                runs.sort();
                let mut have = fork.blocks();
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
            self.f.seek(SeekFrom::Start(self.blocks_at + at))?;
            self.f.read_exact(&mut buf[done..done + n])?;
            done += n;
            pos += n as u64;
        }
        Ok(())
    }

    pub fn entry(&self, path: &str) -> Option<Entry> {
        self.files.get(path.trim_start_matches('/')).cloned()
    }

    fn read_fork(&mut self, path: &str, rsrc: bool, max: u64) -> Res<Vec<u8>> {
        let e = self.entry(path).ok_or_else(|| format!("no {path} on the volume"))?;
        let fork = if rsrc { e.rsrc } else { e.data };
        if fork.size > max {
            return Err(format!("{path} is too large").into());
        }
        let mut buf = vec![0u8; fork.size as usize];
        self.read_fork_at(&fork, 0, &mut buf)?;
        Ok(buf)
    }

    /// A file's data fork, up to `max` bytes long.
    pub fn read(&mut self, path: &str, max: u64) -> Res<Vec<u8>> {
        self.read_fork(path, false, max)
    }

    /// A file's resource fork, up to `max` bytes long.
    pub fn read_rsrc(&mut self, path: &str, max: u64) -> Res<Vec<u8>> {
        self.read_fork(path, true, max)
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

/// The leaf records of a B-tree, in order.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_roman_names() {
        assert_eq!(roman(b"Apple Menu Items"), "Apple Menu Items");
        assert_eq!(roman(&[b'A', 0xC4, 0xA5]), "Aƒ•");
        assert_eq!(ROMAN.chars().count(), 128);
    }

    #[test]
    fn a_fork_lists_its_runs() {
        let rec = [0, 10, 0, 2, 0, 20, 0, 1, 0, 0, 0, 0];
        let f = Fork::parse(100, &rec);
        assert_eq!(f.extents, vec![(10, 2), (20, 1)]);
        assert_eq!(f.blocks(), 3);
    }
}
