//! QuickDraw pictures (`PICT`, version 2) as far as a picture that is one
//! pixel image goes: the indexed `PackBitsRect`/`BitsRect` and the 16- and
//! 32-bit `DirectBitsRect`, each drawn into the picture's frame. Desktop
//! patterns and pictures are no more than that.

use super::hfs::be16;
use crate::scheme::leopard::import::art::Rgba;

fn be32(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
fn w(d: &[u8], o: usize) -> Option<i32> {
    (o + 2 <= d.len()).then(|| be16(d, o) as i16 as i32)
}

/// Apple's PackBits: a count byte, then that many + 1 literals, or one
/// byte repeated 257 - count times.
fn unpack_bits(src: &[u8], want: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(want);
    let mut o = 0;
    while o < src.len() && out.len() < want {
        let c = src[o] as i8 as i32;
        o += 1;
        if c >= 0 {
            let n = c as usize + 1;
            out.extend_from_slice(&src[o..(o + n).min(src.len())]);
            o += n;
        } else if c != -128 {
            if let Some(&b) = src.get(o) {
                out.extend(std::iter::repeat_n(b, (1 - c) as usize));
            }
            o += 1;
        }
    }
    out
}

/// PackBits over 16-bit words, as 16-bit direct pixmaps are packed.
fn unpack_words(src: &[u8], want: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(want);
    let mut o = 0;
    while o < src.len() && out.len() < want {
        let c = src[o] as i8 as i32;
        o += 1;
        if c >= 0 {
            let n = (c as usize + 1) * 2;
            out.extend_from_slice(&src[o..(o + n).min(src.len())]);
            o += n;
        } else if c != -128 {
            let pair = [src.get(o).copied().unwrap_or(0), src.get(o + 1).copied().unwrap_or(0)];
            for _ in 0..(1 - c) {
                out.extend_from_slice(&pair);
            }
            o += 2;
        }
    }
    out
}

struct PixMap {
    row_bytes: usize,
    w: usize,
    h: usize,
    pack_type: i32,
    pixel_size: usize,
    cmp_count: usize,
}

fn pixmap(d: &[u8], o: usize) -> Option<PixMap> {
    let rb = be16(d, o) as usize;
    let (top, left, bottom, right) = (w(d, o + 2)?, w(d, o + 4)?, w(d, o + 6)?, w(d, o + 8)?);
    let is_pixmap = rb & 0x8000 != 0;
    Some(PixMap {
        row_bytes: rb & 0x3FFF,
        w: (right - left).max(0) as usize,
        h: (bottom - top).max(0) as usize,
        pack_type: if is_pixmap { w(d, o + 12)? } else { 0 },
        pixel_size: if is_pixmap { w(d, o + 28)? as usize } else { 1 },
        cmp_count: if is_pixmap { w(d, o + 30)? as usize } else { 1 },
    })
}

/// The rows of a pixmap's image starting at `o`: each `row_bytes` long.
/// Returns them and where the data ends.
fn rows(d: &[u8], mut o: usize, pm: &PixMap, row_bytes: usize, words: bool) -> Option<(Vec<Vec<u8>>, usize)> {
    let mut out = Vec::with_capacity(pm.h);
    for _ in 0..pm.h {
        if pm.row_bytes < 8 || pm.pack_type == 1 {
            out.push(d.get(o..o + row_bytes)?.to_vec());
            o += row_bytes;
            continue;
        }
        let (n, skip) = if pm.row_bytes > 250 { (be16(d, o) as usize, 2) } else { (*d.get(o)? as usize, 1) };
        let src = d.get(o + skip..o + skip + n)?;
        let mut row = if words { unpack_words(src, row_bytes) } else { unpack_bits(src, row_bytes) };
        row.resize(row_bytes, 0);
        out.push(row);
        o += skip + n;
    }
    Some((out, o))
}

/// The colour table after the pixmap at `o` (white and black for a
/// bitmap), and where what follows it starts.
fn colours(d: &[u8], o: usize) -> Option<(Vec<[u8; 3]>, usize)> {
    if be16(d, o) & 0x8000 == 0 {
        return Some((vec![[255; 3], [0; 3]], o + 10));
    }
    let q = o + 46;
    let flags = be16(d, q + 4);
    let n = be16(d, q + 6) as usize + 1;
    let mut clut = vec![[0; 3]; 256];
    for j in 0..n.min(256) {
        let e = q + 8 + 8 * j;
        let v = if flags & 0x8000 != 0 { j } else { be16(d, e) as usize & 0xFF };
        clut[v] = [*d.get(e + 2)?, *d.get(e + 4)?, *d.get(e + 6)?];
    }
    Some((clut, q + 8 + 8 * n))
}

/// Pixel `x` of a row of `bits`-deep indices.
fn index(row: &[u8], x: usize, bits: usize) -> usize {
    let bits = bits.clamp(1, 8);
    let bit = x * bits;
    (row.get(bit / 8).copied().unwrap_or(0) >> (8 - bits - bit % 8)) as usize & ((1 << bits) - 1)
}

/// The picture, or None for one this does not read.
pub fn decode(d: &[u8]) -> Option<Rgba> {
    let (top, left, bottom, right) = (w(d, 2)?, w(d, 4)?, w(d, 6)?, w(d, 8)?);
    let (fw, fh) = ((right - left).max(0) as usize, (bottom - top).max(0) as usize);
    if fw == 0 || fh == 0 || fw > 4096 || fh > 4096 || be16(d, 10) != 0x0011 || be16(d, 12) != 0x02FF {
        return None;
    }
    let mut img = Rgba { w: fw, h: fh, px: vec![255; fw * fh * 4] };
    let mut drew = false;
    let mut tile = None;
    let mut o = 14;
    loop {
        o = (o + 1) & !1;
        let op = be16(d, o);
        o += 2;
        match op {
            0x0000 | 0x001E => {}
            0x00FF => break,
            0x0C00 => o += 24,
            0x0001 => o += be16(d, o) as usize,
            0x0003 | 0x0004 | 0x0005 | 0x0008 | 0x000D | 0x0015 | 0x0016 | 0x00A0 => o += 2,
            0x0007 | 0x000B | 0x000C | 0x000E | 0x000F => o += 4,
            0x0002 | 0x0009 | 0x000A | 0x0010 => o += 8,
            0x001A | 0x001B | 0x001D | 0x001F => o += 6,
            0x00A1 => o += 4 + be16(d, o + 2) as usize,
            0x0090 | 0x0091 | 0x0098 | 0x0099 => {
                let pm = pixmap(d, o)?;
                let (clut, mut q) = colours(d, o)?;
                let (dt, dl) = (w(d, q + 8)?, w(d, q + 10)?);
                q += 18;
                if op == 0x0091 || op == 0x0099 {
                    q += be16(d, q) as usize;
                }
                let (rs, end) = rows(d, q, &pm, pm.row_bytes, false)?;
                for (y, row) in rs.iter().enumerate() {
                    for x in 0..pm.w {
                        put(&mut img, dl - left + x as i32, dt - top + y as i32, clut[index(row, x, pm.pixel_size)]);
                    }
                }
                drew = true;
                o = end;
            }
            // BkPixPat, PnPixPat, FillPixPat: a pattern with a pixmap of
            // its own, which a desktop pattern's picture is.
            0x0012 | 0x0013 | 0x0014 => {
                let kind = be16(d, o);
                o += 10;
                if kind == 1 {
                    let pm = pixmap(d, o)?;
                    let (clut, q) = colours(d, o)?;
                    let (rs, end) = rows(d, q, &pm, pm.row_bytes, false)?;
                    let mut t = Rgba { w: pm.w, h: pm.h, px: vec![255; pm.w * pm.h * 4] };
                    for (y, row) in rs.iter().enumerate() {
                        for x in 0..pm.w {
                            put(&mut t, x as i32, y as i32, clut[index(row, x, pm.pixel_size)]);
                        }
                    }
                    tile = Some(t);
                    o = end;
                } else {
                    o += 6;
                }
            }
            0x009A => {
                let pm = pixmap(d, o + 4)?;
                let mut q = o + 4 + 46;
                let (dt, dl) = (w(d, q + 8)?, w(d, q + 10)?);
                q += 18;
                let (rs, end) = match pm.pixel_size {
                    16 => rows(d, q, &pm, pm.w * 2, true)?,
                    32 if pm.pack_type == 4 => rows(d, q, &pm, pm.w * pm.cmp_count.max(3), false)?,
                    32 if pm.pack_type == 2 => rows(d, q, &pm, pm.w * 3, false)?,
                    32 => rows(d, q, &pm, pm.row_bytes, false)?,
                    _ => return None,
                };
                for (y, row) in rs.iter().enumerate() {
                    for x in 0..pm.w {
                        let c = match (pm.pixel_size, pm.pack_type) {
                            (16, _) => {
                                let v = u16::from_be_bytes([row[2 * x], row[2 * x + 1]]);
                                let e = |s: u16| (((v >> s) & 31) as u32 * 255 / 31) as u8;
                                [e(10), e(5), e(0)]
                            }
                            (_, 4) => {
                                let k = pm.cmp_count.max(3) - 3;
                                [row[(k) * pm.w + x], row[(k + 1) * pm.w + x], row[(k + 2) * pm.w + x]]
                            }
                            (_, 2) => [row[3 * x], row[3 * x + 1], row[3 * x + 2]],
                            _ => [row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]],
                        };
                        put(&mut img, dl - left + x as i32, dt - top + y as i32, c);
                    }
                }
                drew = true;
                o = end;
            }
            _ => break,
        }
        if o >= d.len() {
            break;
        }
    }
    if drew { Some(img) } else { tile }
}

fn put(img: &mut Rgba, x: i32, y: i32, c: [u8; 3]) {
    if x >= 0 && y >= 0 && (x as usize) < img.w && (y as usize) < img.h {
        let i = (y as usize * img.w + x as usize) * 4;
        img.px[i..i + 3].copy_from_slice(&c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packbits() {
        assert_eq!(unpack_bits(&[0xFE, 7, 1, 1, 2], 5), vec![7, 7, 7, 1, 2]);
        assert_eq!(unpack_words(&[0xFF, 1, 2], 4), vec![1, 2, 1, 2]);
    }

    #[test]
    fn not_a_picture() {
        assert!(decode(&[0; 40]).is_none());
    }
}
