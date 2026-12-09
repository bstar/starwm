//! Decoder for the TIFF flavours NeXTSTEP shipped its icons in: multi-image
//! files holding a 2-bit grey (+alpha, planar) version and a 12-bit RGB
//! (+alpha) version, uncompressed, LZW or PackBits, usually big-endian.

use crate::canvas::Image;

struct Rd<'a> {
    d: &'a [u8],
    le: bool,
}

impl Rd<'_> {
    fn u16(&self, o: usize) -> Option<u32> {
        let b = self.d.get(o..o + 2)?;
        Some(if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) } as u32)
    }
    fn u32(&self, o: usize) -> Option<u32> {
        let b = self.d.get(o..o + 4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Some(if self.le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
    }
}

#[derive(Default, Clone)]
struct Dir {
    w: u32,
    h: u32,
    bits: u32,
    compression: u32,
    photometric: u32,
    spp: u32,
    planar: u32,
    rows_per_strip: u32,
    extra: u32,
    has_extra: bool,
    offsets: Vec<u32>,
    counts: Vec<u32>,
}

fn values(r: &Rd, entry: usize) -> Option<Vec<u32>> {
    let typ = r.u16(entry + 2)?;
    let n = r.u32(entry + 4)? as usize;
    let size = match typ {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 => 4,
        _ => return Some(vec![]),
    };
    if n > 1 << 20 {
        return None;
    }
    let base = if size * n <= 4 { entry + 8 } else { r.u32(entry + 8)? as usize };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let o = base + i * size;
        out.push(match size {
            1 => *r.d.get(o)? as u32,
            2 => r.u16(o)?,
            _ => r.u32(o)?,
        });
    }
    Some(out)
}

fn read_dirs(r: &Rd) -> Vec<Dir> {
    let mut dirs = Vec::new();
    let mut off = r.u32(4).unwrap_or(0) as usize;
    let mut guard = 0;
    while off != 0 && guard < 16 {
        guard += 1;
        let Some(n) = r.u16(off) else { break };
        let mut d = Dir { bits: 1, compression: 1, spp: 1, planar: 1, rows_per_strip: u32::MAX, ..Default::default() };
        for i in 0..n as usize {
            let e = off + 2 + i * 12;
            let (Some(tag), Some(v)) = (r.u16(e), values(r, e)) else { continue };
            let first = v.first().copied().unwrap_or(0);
            match tag {
                256 => d.w = first,
                257 => d.h = first,
                258 => d.bits = first,
                259 => d.compression = first,
                262 => d.photometric = first,
                273 => d.offsets = v,
                277 => d.spp = first,
                278 => d.rows_per_strip = first,
                279 => d.counts = v,
                284 => d.planar = first,
                338 => {
                    d.extra = first;
                    d.has_extra = true;
                }
                _ => {}
            }
        }
        dirs.push(d);
        off = r.u32(off + 2 + n as usize * 12).unwrap_or(0) as usize;
    }
    dirs
}

fn unpackbits(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let len = n as usize + 1;
            if i + len > src.len() {
                break;
            }
            out.extend_from_slice(&src[i..i + len]);
            i += len;
        } else if n != -128 {
            let Some(&b) = src.get(i) else { break };
            out.extend(std::iter::repeat(b).take((1 - n as i32) as usize));
            i += 1;
        }
    }
    out
}

fn strip_data(data: &[u8], d: &Dir, idx: usize) -> Option<Vec<u8>> {
    let off = *d.offsets.get(idx)? as usize;
    let len = match d.counts.get(idx) {
        Some(&c) => c as usize,
        None => data.len().checked_sub(off)?,
    };
    let raw = data.get(off..off.checked_add(len)?.min(data.len()))?;
    match d.compression {
        1 => Some(raw.to_vec()),
        5 => {
            let mut dec = weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8);
            let mut out = Vec::new();
            // Tolerate truncated/trailing data: keep whatever was decoded.
            let _ = dec.into_vec(&mut out).decode(raw).status;
            Some(out)
        }
        32773 => Some(unpackbits(raw)),
        _ => None,
    }
}

fn sample(buf: &[u8], row_bytes: usize, row: usize, idx: usize, bits: u32) -> u32 {
    let base = row * row_bytes;
    match bits {
        8 => buf.get(base + idx).copied().unwrap_or(0) as u32,
        16 => buf.get(base + idx * 2).copied().unwrap_or(0) as u32,
        b => {
            let bit = idx * b as usize;
            let byte = buf.get(base + bit / 8).copied().unwrap_or(0) as u32;
            let shift = 8 - b as usize - (bit % 8);
            let v = (byte >> shift) & ((1 << b) - 1);
            v * 255 / ((1 << b) - 1)
        }
    }
}

fn decode_dir(data: &[u8], d: &Dir) -> Option<Image> {
    let (w, h) = (d.w as usize, d.h as usize);
    if w == 0 || h == 0 || w > 4096 || h > 4096 || !matches!(d.bits, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    let spp = d.spp as usize;
    let color = match d.photometric {
        0 | 1 => 1,
        2 => 3,
        _ => return None,
    };
    if spp < color {
        return None;
    }
    let has_alpha = spp > color && d.has_extra && d.extra != 0;
    let planes = if d.planar == 2 { spp } else { 1 };
    let per_row = if d.planar == 2 { 1 } else { spp };
    let row_bytes = (w * per_row * d.bits as usize + 7) / 8;
    let rps = (d.rows_per_strip as usize).min(h).max(1);
    let strips_per_plane = (h + rps - 1) / rps;

    // Assemble each plane into one contiguous buffer.
    let mut bufs = Vec::with_capacity(planes);
    for p in 0..planes {
        let mut buf = Vec::with_capacity(row_bytes * h);
        for s in 0..strips_per_plane {
            let want = row_bytes * rps.min(h - s * rps);
            let mut strip = strip_data(data, d, p * strips_per_plane + s)?;
            strip.resize(want, 0);
            buf.extend_from_slice(&strip);
        }
        bufs.push(buf);
    }

    let mut img = Image::new(w as i32, h as i32, 0);
    for y in 0..h {
        for x in 0..w {
            let get = |s: usize| {
                if d.planar == 2 {
                    sample(&bufs[s], row_bytes, y, x, d.bits)
                } else {
                    sample(&bufs[0], row_bytes, y, x * spp + s, d.bits)
                }
            };
            let (mut r, mut g, mut b) = if color == 1 {
                let mut v = get(0);
                if d.photometric == 0 {
                    v = 255 - v;
                }
                (v, v, v)
            } else {
                (get(0), get(1), get(2))
            };
            let mut a = 255;
            if has_alpha {
                a = get(color);
                if d.extra == 2 {
                    // unassociated: premultiply
                    r = r * a / 255;
                    g = g * a / 255;
                    b = b * a / 255;
                } else {
                    r = r.min(a);
                    g = g.min(a);
                    b = b.min(a);
                }
            }
            img.px[y * w + x] = a << 24 | r << 16 | g << 8 | b;
        }
    }
    Some(img)
}

/// Decode the best image in a TIFF file: the deepest one, or the 2-bit grey
/// one when `prefer_gray` is set (for the monochrome MegaPixel look).
pub fn decode(data: &[u8], prefer_gray: bool) -> Option<Image> {
    let le = match data.get(0..4)? {
        [b'I', b'I', 42, 0] => true,
        [b'M', b'M', 0, 42] => false,
        _ => return None,
    };
    let r = Rd { d: data, le };
    let mut dirs = read_dirs(&r);
    dirs.sort_by_key(|d| {
        let depth = (d.bits * if d.photometric == 2 { 3 } else { 1 }) as i32;
        if prefer_gray { depth } else { -depth }
    });
    dirs.iter().find_map(|d| decode_dir(data, d))
}

pub fn load(path: &std::path::Path, prefer_gray: bool) -> Option<Image> {
    decode(&std::fs::read(path).ok()?, prefer_gray)
}
