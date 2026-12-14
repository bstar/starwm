//! The icons of the classic Mac OS: `ICN#` and `ics#` (a 1-bit image and
//! its mask), `icl8`, `ics8` and `icl4` (colour, in the system's fixed
//! palettes, masked by the `#` resource of their size), and the 32-bit
//! `il32`/`is32` with their `l8mk`/`s8mk` masks that Mac OS 8.5 added.
//! Icon Services keeps all of one icon's sizes together in an `icns`.

use crate::scheme::leopard::import::art::Rgba;

/// The 8-bit system palette: the 6x6x6 cube from white down (without
/// black), then ten-step ramps of red, green, blue and grey, then black.
pub fn clut8(i: u8) -> [u8; 3] {
    const RAMP: [u8; 10] = [0xEE, 0xDD, 0xBB, 0xAA, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    let i = i as usize;
    match i {
        0..=214 => [0xFF - (i / 36) as u8 * 0x33, 0xFF - (i / 6 % 6) as u8 * 0x33, 0xFF - (i % 6) as u8 * 0x33],
        215..=224 => [RAMP[i - 215], 0, 0],
        225..=234 => [0, RAMP[i - 225], 0],
        235..=244 => [0, 0, RAMP[i - 235]],
        245..=254 => [RAMP[i - 245]; 3],
        _ => [0, 0, 0],
    }
}

/// The 4-bit system palette.
pub const CLUT4: [u32; 16] = [
    0xFFFFFF, 0xFCF305, 0xFF6402, 0xDD0806, 0xF20884, 0x4600A5, 0x0000D4, 0x02ABEA, 0x1FB714, 0x006411, 0x562C05,
    0x90713A, 0xC0C0C0, 0x808080, 0x404040, 0x000000,
];

/// The elements of an `icns` by type.
pub fn elements(d: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    if d.len() < 8 || &d[0..4] != b"icns" {
        return out;
    }
    let be = |o: usize| d.get(o..o + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let end = be(4).min(d.len());
    let mut o = 8;
    while o + 8 <= end {
        let len = be(o + 4);
        if len < 8 || o + len > end {
            break;
        }
        out.push(([d[o], d[o + 1], d[o + 2], d[o + 3]], &d[o + 8..o + len]));
        o += len;
    }
    out
}

/// Bit `i` of a 1-bit image, most significant first.
fn bit(d: &[u8], i: usize) -> bool {
    d.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0)
}

/// One icon of `side` pixels from the parts of it there are, the deepest
/// first. `find` gives the bytes of a type.
pub fn decode<'a>(side: usize, find: impl Fn(&[u8; 4]) -> Option<&'a [u8]>) -> Option<Rgba> {
    let n = side * side;
    let (mono, rgb, mask8, c8, c4): (&[u8; 4], &[u8; 4], &[u8; 4], &[u8; 4], &[u8; 4]) = match side {
        32 => (b"ICN#", b"il32", b"l8mk", b"icl8", b"icl4"),
        16 => (b"ics#", b"is32", b"s8mk", b"ics8", b"ics4"),
        _ => return None,
    };
    // The 1-bit image and its mask, each n bits.
    let bw = find(mono).filter(|m| m.len() >= n / 4);
    let mask1 = |i: usize| bw.map_or(true, |m| bit(&m[n / 8..], i));
    let alpha = |i: usize| match find(mask8).filter(|m| m.len() >= n) {
        Some(m) => m[i],
        None => {
            if mask1(i) {
                255
            } else {
                0
            }
        }
    };
    let mut px = Vec::with_capacity(n * 4);
    if let Some(planes) = find(rgb).and_then(|d| unpack(d, n)) {
        for i in 0..n {
            px.extend_from_slice(&[planes[i], planes[n + i], planes[2 * n + i], alpha(i)]);
        }
    } else if let Some(d) = find(c8).filter(|d| d.len() >= n) {
        for i in 0..n {
            let [r, g, b] = clut8(d[i]);
            px.extend_from_slice(&[r, g, b, alpha(i)]);
        }
    } else if let Some(d) = find(c4).filter(|d| d.len() >= n / 2) {
        for i in 0..n {
            let v = if i % 2 == 0 { d[i / 2] >> 4 } else { d[i / 2] & 15 };
            let c = CLUT4[v as usize];
            px.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, alpha(i)]);
        }
    } else {
        let m = bw?;
        for i in 0..n {
            let v = if bit(m, i) { 0 } else { 255 };
            px.extend_from_slice(&[v, v, v, alpha(i)]);
        }
    }
    Some(Rgba { w: side, h: side, px })
}

/// The three planes of an `il32`/`is32`: run-length coded, or not.
fn unpack(d: &[u8], n: usize) -> Option<Vec<u8>> {
    if d.len() == n * 4 {
        let mut out = vec![0u8; n * 3];
        for (i, p) in d.chunks(4).enumerate() {
            (out[i], out[n + i], out[2 * n + i]) = (p[1], p[2], p[3]);
        }
        return Some(out);
    }
    let mut out = Vec::with_capacity(n * 3);
    let mut o = 0;
    while out.len() < n * 3 {
        let c = *d.get(o)? as usize;
        o += 1;
        if c < 0x80 {
            out.extend_from_slice(d.get(o..o + c + 1)?);
            o += c + 1;
        } else {
            out.extend(std::iter::repeat(*d.get(o)?).take(c - 0x80 + 3));
            o += 1;
        }
    }
    out.truncate(n * 3);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_palette() {
        assert_eq!(clut8(0), [0xFF, 0xFF, 0xFF]);
        assert_eq!(clut8(214), [0, 0, 0x33]);
        assert_eq!(clut8(215), [0xEE, 0, 0]);
        assert_eq!(clut8(245), [0xEE, 0xEE, 0xEE]);
        assert_eq!(clut8(255), [0, 0, 0]);
    }

    #[test]
    fn a_masked_mono_icon() {
        // 16x16: image all black, mask only the first pixel.
        let mut d = vec![0xFF; 32];
        d.extend_from_slice(&[0x80]);
        d.extend_from_slice(&[0; 31]);
        let img = decode(16, |t| (t == b"ics#").then_some(&d[..])).unwrap();
        assert_eq!(&img.px[0..4], &[0, 0, 0, 255]);
        assert_eq!(img.px[7], 0);
    }
}
