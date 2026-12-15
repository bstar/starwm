//! The first picture of a GIF, as Mac Help's pictures are: a colour table,
//! LZW-coded indices, perhaps interlaced, perhaps with a transparent index.

use crate::scheme::leopard::import::art::Rgba;

fn le16(d: &[u8], o: usize) -> usize {
    d.get(o..o + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]) as usize)
}

/// A colour table of `1 << (bits + 1)` entries at `o`.
fn table(d: &[u8], o: usize, bits: u8) -> Option<(Vec<[u8; 3]>, usize)> {
    let n = 1usize << ((bits & 7) + 1);
    let t = d.get(o..o + 3 * n)?;
    Some((t.chunks(3).map(|c| [c[0], c[1], c[2]]).collect(), o + 3 * n))
}

/// The data sub-blocks from `o`, joined, and where they end.
fn blocks(d: &[u8], mut o: usize) -> Option<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    loop {
        let n = *d.get(o)? as usize;
        o += 1;
        if n == 0 {
            return Some((out, o));
        }
        out.extend_from_slice(d.get(o..o + n)?);
        o += n;
    }
}

pub fn decode(d: &[u8]) -> Option<Rgba> {
    if !(d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a")) {
        return None;
    }
    let (w, h) = (le16(d, 6), le16(d, 8));
    let flags = *d.get(10)?;
    let mut o = 13;
    let mut global = Vec::new();
    if flags & 0x80 != 0 {
        (global, o) = table(d, o, flags)?;
    }
    let mut clear: Option<u8> = None;
    loop {
        match *d.get(o)? {
            // An extension: a graphic control one may name the clear index.
            0x21 => {
                let label = *d.get(o + 1)?;
                let (body, next) = blocks(d, o + 2)?;
                if label == 0xF9 && body.len() >= 4 && body[0] & 1 != 0 {
                    clear = Some(body[3]);
                }
                o = next;
            }
            0x2C => break,
            _ => return None,
        }
    }
    // The image: its place on the canvas, its size, its own colours.
    let (ix, iy, iw, ih) = (le16(d, o + 1), le16(d, o + 3), le16(d, o + 5), le16(d, o + 7));
    let iflags = *d.get(o + 9)?;
    o += 10;
    let colours = if iflags & 0x80 != 0 {
        let (t, next) = table(d, o, iflags)?;
        o = next;
        t
    } else {
        global
    };
    let min = *d.get(o)?;
    let (data, _) = blocks(d, o + 1)?;
    let mut dec = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, min.clamp(2, 11));
    // All of it, up to the end code; what comes after that is ignored.
    let mut idx = Vec::with_capacity(iw * ih);
    let _ = dec.into_vec(&mut idx).decode(&data);
    if idx.is_empty() {
        return None;
    }
    idx.resize(iw * ih, 0);
    // Interlaced rows come every 8th from 0, every 8th from 4, every 4th
    // from 2, then every 2nd from 1.
    let rows: Vec<usize> = if iflags & 0x40 != 0 {
        [(0, 8), (4, 8), (2, 4), (1, 2)].iter().flat_map(|&(s, step)| (s..ih).step_by(step)).collect()
    } else {
        (0..ih).collect()
    };
    let mut px = vec![0u8; w * h * 4];
    for (k, &y) in rows.iter().enumerate() {
        for x in 0..iw {
            let i = idx[k * iw + x];
            let (cx, cy) = (ix + x, iy + y);
            if cx >= w || cy >= h || clear == Some(i) {
                continue;
            }
            let [r, g, b] = colours.get(i as usize).copied().unwrap_or([0, 0, 0]);
            px[(cy * w + cx) * 4..][..4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    Some(Rgba { w, h, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_two_by_two_picture() {
        // GIF87a, 2x2, a 2-colour table (black, white), the indices
        // 0 1 / 1 0 in LZW with a minimum code size of 2.
        let mut d = b"GIF87a\x02\x00\x02\x00\x80\x00\x00".to_vec();
        d.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
        d.extend_from_slice(&[0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0, 2]);
        let mut enc = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 2);
        let lzw = enc.encode(&[0, 1, 1, 0]).unwrap();
        d.push(lzw.len() as u8);
        d.extend_from_slice(&lzw);
        d.extend_from_slice(&[0, 0x3B]);
        let img = decode(&d).unwrap();
        assert_eq!((img.w, img.h), (2, 2));
        assert_eq!(&img.px[0..4], &[0, 0, 0, 255]);
        assert_eq!(&img.px[4..8], &[255, 255, 255, 255]);
        assert_eq!(&img.px[12..16], &[0, 0, 0, 255]);
    }
}
