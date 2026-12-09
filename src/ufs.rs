//! Read-only userspace reader for NeXTSTEP disk images: NeXT disk label plus
//! big-endian 4.3BSD UFS. Lets `nextwm import` pull icons straight out of an
//! install image without root or a kernel ufs module.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

const SBOFF: u64 = 8192;
const FS_MAGIC: u32 = 0x0001_1954;
const ROOTINO: u32 = 2;

pub const S_IFMT: u16 = 0o170000;
pub const S_IFDIR: u16 = 0o040000;
pub const S_IFREG: u16 = 0o100000;
pub const S_IFLNK: u16 = 0o120000;

#[derive(Clone)]
pub struct Inode {
    pub ino: u32,
    pub mode: u16,
    pub size: u32,
    db: [u32; 12],
    ib: [u32; 3],
    blocks: u32,
    raw: Vec<u8>,
}

impl Inode {
    pub fn is_dir(&self) -> bool {
        self.mode & S_IFMT == S_IFDIR
    }
    pub fn is_file(&self) -> bool {
        self.mode & S_IFMT == S_IFREG
    }
    pub fn is_link(&self) -> bool {
        self.mode & S_IFMT == S_IFLNK
    }
}

pub struct Ufs {
    f: File,
    base: u64,
    iblkno: u32,
    cgoffset: u32,
    cgmask: u32,
    bsize: u32,
    fsize: u32,
    frag: u32,
    nindir: u32,
    inopb: u32,
    ipg: u32,
    fpg: u32,
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn pread(f: &mut File, off: u64, n: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; n];
    f.seek(SeekFrom::Start(off))?;
    let mut got = 0;
    while got < n {
        let k = f.read(&mut buf[got..])?;
        if k == 0 {
            break;
        }
        got += k;
    }
    Ok(buf)
}

fn has_sb(f: &mut File, base: u64) -> bool {
    pread(f, base + SBOFF, 2048).map(|sb| be32(&sb, 1372) == FS_MAGIC).unwrap_or(false)
}

impl Ufs {
    pub fn open(path: &std::path::Path) -> io::Result<Ufs> {
        let mut f = File::open(path)?;
        let label = pread(&mut f, 0, 8192)?;
        let mut base = None;
        if matches!(&label[0..4], b"NeXT" | b"dlV2" | b"dlV3") {
            // struct disk_label: d_secsize @92, d_front @112, first partition
            // base after boot0_blkno[2], bootfile[24], hostname[32] and the
            // root/rw partition letters.
            let secsize = be32(&label, 92) as u64;
            let front = u16::from_be_bytes([label[112], label[113]]) as u64;
            let pbase = be32(&label, 124 + 8 + 24 + 32 + 2) as u64;
            let cand = (front + pbase) * secsize;
            if has_sb(&mut f, cand) {
                base = Some(cand);
            }
        }
        if base.is_none() {
            base = (0..4096u64).map(|k| k * 1024).find(|&c| has_sb(&mut f, c));
        }
        let base = base.ok_or_else(|| bad("no NeXT/BSD UFS filesystem found in image"))?;
        let sb = pread(&mut f, base + SBOFF, 2048)?;
        let g = |o| be32(&sb, o);
        let fs = Ufs {
            f,
            base,
            iblkno: g(16),
            cgoffset: g(24),
            cgmask: g(28),
            bsize: g(48),
            fsize: g(52),
            frag: g(56),
            nindir: g(116),
            inopb: g(120),
            ipg: g(184),
            fpg: g(188),
        };
        if fs.bsize == 0 || fs.fsize == 0 || fs.ipg == 0 || fs.inopb == 0 || fs.bsize > 65536 {
            return Err(bad("implausible superblock"));
        }
        Ok(fs)
    }

    pub fn inode(&mut self, ino: u32) -> io::Result<Inode> {
        let cg = ino / self.ipg;
        let cgstart = self.fpg as u64 * cg as u64 + self.cgoffset as u64 * (cg & !self.cgmask) as u64;
        let fragno = cgstart + self.iblkno as u64 + ((ino % self.ipg) / self.inopb) as u64 * self.frag as u64;
        let off = self.base + fragno * self.fsize as u64 + (ino % self.inopb) as u64 * 128;
        let raw = pread(&mut self.f, off, 128)?;
        let mut db = [0u32; 12];
        let mut ib = [0u32; 3];
        for (i, d) in db.iter_mut().enumerate() {
            *d = be32(&raw, 40 + i * 4);
        }
        for (i, d) in ib.iter_mut().enumerate() {
            *d = be32(&raw, 88 + i * 4);
        }
        Ok(Inode {
            ino,
            mode: u16::from_be_bytes([raw[0], raw[1]]),
            size: be32(&raw, 12),
            db,
            ib,
            blocks: be32(&raw, 104),
            raw,
        })
    }

    fn collect(&mut self, blk: u32, level: u32, need: usize, out: &mut Vec<u32>) -> io::Result<()> {
        if out.len() >= need {
            return Ok(());
        }
        if blk == 0 {
            let n = (self.nindir as usize).saturating_pow(level).min(need - out.len());
            out.extend(std::iter::repeat(0).take(n));
            return Ok(());
        }
        let raw = pread(&mut self.f, self.base + blk as u64 * self.fsize as u64, self.bsize as usize)?;
        for i in 0..self.nindir as usize {
            if out.len() >= need {
                break;
            }
            let p = be32(&raw, i * 4);
            if level == 1 {
                out.push(p);
            } else {
                self.collect(p, level - 1, need, out)?;
            }
        }
        Ok(())
    }

    pub fn read(&mut self, node: &Inode) -> io::Result<Vec<u8>> {
        let size = node.size as usize;
        let need = size.div_ceil(self.bsize as usize);
        let mut blocks: Vec<u32> = node.db.iter().copied().take(need).collect();
        for (lvl, &ib) in node.ib.iter().enumerate() {
            self.collect(ib, lvl as u32 + 1, need, &mut blocks)?;
        }
        let mut out = Vec::with_capacity(size);
        for blk in blocks {
            let n = (self.bsize as usize).min(size - out.len());
            if n == 0 {
                break;
            }
            if blk == 0 {
                out.extend(std::iter::repeat(0).take(n));
            } else {
                out.extend(pread(&mut self.f, self.base + blk as u64 * self.fsize as u64, n)?);
            }
        }
        Ok(out)
    }

    pub fn readlink(&mut self, node: &Inode) -> io::Result<String> {
        let bytes = if node.blocks == 0 && node.size < 60 {
            node.raw[40..40 + node.size as usize].to_vec()
        } else {
            self.read(node)?
        };
        Ok(bytes.iter().map(|&b| b as char).collect())
    }

    pub fn listdir(&mut self, node: &Inode) -> io::Result<Vec<(String, u32)>> {
        let data = self.read(node)?;
        let mut out = Vec::new();
        let mut off = 0;
        while off + 8 <= data.len() {
            let ino = be32(&data, off);
            let reclen = u16::from_be_bytes([data[off + 4], data[off + 5]]) as usize;
            let namlen = u16::from_be_bytes([data[off + 6], data[off + 7]]) as usize;
            if reclen == 0 {
                off = (off / 512 + 1) * 512;
                continue;
            }
            if ino != 0 && namlen != 0 && off + 8 + namlen <= data.len() {
                let name: String = data[off + 8..off + 8 + namlen].iter().map(|&b| b as char).collect();
                if name != "." && name != ".." {
                    out.push((name, ino));
                }
            }
            off += reclen;
        }
        out.sort();
        Ok(out)
    }

    pub fn lookup(&mut self, path: &str) -> io::Result<Inode> {
        self.lookup_depth(path, 0)
    }

    fn lookup_depth(&mut self, path: &str, depth: u32) -> io::Result<Inode> {
        if depth > 16 {
            return Err(bad("symlink loop"));
        }
        let mut node = self.inode(ROOTINO)?;
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let mut done: Vec<&str> = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let entries = self.listdir(&node)?;
            let Some((_, ino)) = entries.iter().find(|(n, _)| n == part) else {
                return Err(io::Error::new(io::ErrorKind::NotFound, path.to_string()));
            };
            node = self.inode(*ino)?;
            if node.is_link() {
                let tgt = self.readlink(&node)?;
                let mut newp = if tgt.starts_with('/') { tgt } else { format!("{}/{}", done.join("/"), tgt) };
                for rest in &parts[i + 1..] {
                    newp.push('/');
                    newp.push_str(rest);
                }
                return self.lookup_depth(&newp, depth + 1);
            }
            done.push(part);
        }
        Ok(node)
    }

    /// Every path below `top` (symlinks not followed), depth-first.
    pub fn walk(&mut self, top: &str) -> io::Result<Vec<(String, Inode)>> {
        let start = self.lookup(top)?;
        let mut stack = vec![(top.trim_end_matches('/').to_string(), start)];
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        while let Some((path, node)) = stack.pop() {
            if !seen.insert(node.ino) {
                continue;
            }
            let Ok(entries) = self.listdir(&node) else { continue };
            for (name, ino) in entries {
                let Ok(child) = self.inode(ino) else { continue };
                let cpath = format!("{path}/{name}");
                if child.is_dir() {
                    stack.push((cpath.clone(), child.clone()));
                }
                out.push((cpath, child));
            }
        }
        Ok(out)
    }
}
