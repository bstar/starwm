//! Windows bitmaps (DIBs) as found in BMP files, BITMAP resources, icons
//! and cursors, decoded to straight (not premultiplied) RGBA.

pub struct Rgba {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32le(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// A packed DIB (BITMAPINFOHEADER, palette, pixels). `icon`: the height is
/// doubled and an AND mask follows the colour pixels.
pub fn decode(d: &[u8], icon: bool) -> Option<Rgba> {
    let hs = u32le(d, 0) as usize;
    // OS/2's and Windows 3.x drivers' BITMAPCOREHEADER: 16-bit sizes and
    // a palette of three-byte entries.
    let core = hs == 12;
    if (hs < 40 && !core) || hs > d.len() {
        return None;
    }
    let (w, mut h, bpp, comp) = if core {
        (u16le(d, 4) as i32, u16le(d, 6) as i16 as i32, u16le(d, 10) as usize, 0)
    } else {
        (u32le(d, 4) as i32, u32le(d, 8) as i32, u16le(d, 14) as usize, u32le(d, 16))
    };
    let top_down = h < 0;
    h = h.abs();
    if icon {
        h /= 2;
    }
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 || !(comp == 0 || comp == 3) {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let colours = if bpp <= 8 {
        match if core { 0 } else { u32le(d, 32) as usize } {
            0 => 1 << bpp,
            n => n.min(256),
        }
    } else {
        0
    };
    let masks = if comp == 3 && hs == 40 { 12 } else { 0 };
    let pal_at = hs + masks;
    let entry = if core { 3 } else { 4 };
    let px_at = pal_at + colours * entry;
    let stride = (w * bpp).div_ceil(32) * 4;
    let mask_stride = w.div_ceil(32) * 4;
    let pixels = d.get(px_at..px_at + stride * h)?;
    let mask = if icon { d.get(px_at + stride * h..px_at + stride * h + mask_stride * h) } else { None };
    let mut out = vec![0u8; w * h * 4];
    let mut any_alpha = false;
    for y in 0..h {
        let row = &pixels[(if top_down { y } else { h - 1 - y }) * stride..][..stride];
        for x in 0..w {
            let (r, g, b, a) = match bpp {
                32 => (row[x * 4 + 2], row[x * 4 + 1], row[x * 4], row[x * 4 + 3]),
                24 => (row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 255),
                1 | 4 | 8 => {
                    let i = match bpp {
                        8 => row[x] as usize,
                        4 => ((row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 15) as usize,
                        _ => ((row[x / 8] >> (7 - x % 8)) & 1) as usize,
                    };
                    let p = pal_at + entry * i.min(colours.saturating_sub(1));
                    (*d.get(p + 2)?, *d.get(p + 1)?, *d.get(p)?, 255)
                }
                _ => return None,
            };
            any_alpha |= bpp == 32 && a != 0;
            let o = (y * w + x) * 4;
            out[o..o + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    if bpp == 32 && !any_alpha {
        // An XRGB bitmap: opaque, unless the icon's mask says otherwise.
        for p in out.chunks_exact_mut(4) {
            p[3] = 255;
        }
    }
    if let Some(mask) = mask {
        if bpp != 32 || !any_alpha {
            for y in 0..h {
                let row = &mask[(if top_down { y } else { h - 1 - y }) * mask_stride..][..mask_stride];
                for x in 0..w {
                    if (row[x / 8] >> (7 - x % 8)) & 1 == 1 {
                        out[(y * w + x) * 4 + 3] = 0;
                    }
                }
            }
        }
    }
    Some(Rgba { w, h, px: out })
}

/// An icon or cursor image: a PNG or a DIB with a mask.
pub fn icon_image(d: &[u8]) -> Option<Rgba> {
    if d.starts_with(b"\x89PNG") {
        let dec = png::Decoder::new(std::io::Cursor::new(d));
        let mut r = dec.read_info().ok()?;
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).ok()?;
        let (w, h) = (info.width as usize, info.height as usize);
        let px = match (info.color_type, info.bit_depth) {
            (png::ColorType::Rgba, png::BitDepth::Eight) => buf[..w * h * 4].to_vec(),
            (png::ColorType::Rgb, png::BitDepth::Eight) => buf[..w * h * 3].chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            _ => return None,
        };
        return Some(Rgba { w, h, px });
    }
    decode(d, true)
}

/// The images of an `.ico` or `.cur` file, with each one's hotspot (zero
/// for icons).
pub fn ico_file(d: &[u8]) -> Vec<(Rgba, (u16, u16))> {
    let n = u16le(d, 4) as usize;
    (0..n.min(64))
        .filter_map(|i| {
            let e = 6 + 16 * i;
            let (size, off) = (u32le(d, e + 8) as usize, u32le(d, e + 12) as usize);
            let img = icon_image(d.get(off..off + size)?)?;
            Some((img, (u16le(d, e + 4), u16le(d, e + 6))))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_two_by_two_24_bit_bitmap_bottom_up() {
        let mut d = vec![0u8; 40];
        d[0] = 40;
        d[4] = 2;
        d[8] = 2;
        d[12] = 1;
        d[14] = 24;
        // Bottom row first: blue, green; then red, white. Rows pad to 8.
        d.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        d.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);
        let img = decode(&d, false).unwrap();
        assert_eq!(&img.px[..8], &[255, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(&img.px[8..], &[0, 0, 255, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn truncated_input_is_none() {
        assert!(decode(&[40, 0, 0, 0], false).is_none());
    }
}
