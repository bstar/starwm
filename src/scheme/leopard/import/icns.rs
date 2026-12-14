//! Mac OS X icon files (`.icns`): the 128, 48, 32 and 16 pixel bitmaps
//! (run-length coded RGB with an 8-bit mask beside them), and PNG-coded
//! larger sizes where a file has them, PNG or JPEG 2000 coded (10.5 keeps
//! its 256 and 512 pixel sizes as JPEG 2000).

use super::art::Rgba;

fn be32(b: &[u8], o: usize) -> usize {
    b.get(o..o + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// The elements of an icon file by type.
fn elements(d: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    if d.len() < 8 || &d[0..4] != b"icns" {
        return out;
    }
    let end = be32(d, 4).min(d.len());
    let mut o = 8;
    while o + 8 <= end {
        let len = be32(d, o + 4);
        if len < 8 || o + len > end {
            break;
        }
        out.push((&d[o..o + 4], &d[o + 8..o + len]));
        o += len;
    }
    out
}

/// The PackBits-like coding of the RGB bitmaps: three planes, one after
/// the other, each `n` bytes.
fn unpack(src: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(n * 3);
    let mut i = 0;
    while out.len() < n * 3 {
        let c = *src.get(i)? as usize;
        i += 1;
        if c < 0x80 {
            out.extend_from_slice(src.get(i..i + c + 1)?);
            i += c + 1;
        } else {
            let v = *src.get(i)?;
            i += 1;
            out.extend(std::iter::repeat_n(v, c - 125));
        }
    }
    out.truncate(n * 3);
    Some(out)
}

fn decode_png(b: &[u8]) -> Option<Rgba> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(b));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px = match info.color_type {
        png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
        png::ColorType::Rgb => buf[..w * h * 3].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..w * h * 2].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf[..w * h].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    Some(Rgba { w, h, px })
}

/// A JPEG 2000 coded size: gray or RGB, with or without alpha.
fn decode_jp2(b: &[u8]) -> Option<Rgba> {
    let img = hayro_jpeg2000::Image::new(b, &hayro_jpeg2000::DecodeSettings::default()).ok()?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut ctx = hayro_jpeg2000::DecoderContext::default();
    let data = img.decode(&mut ctx).ok()?.data_u8();
    let n = data.len() / (w * h);
    let px = match n {
        4 => data,
        3 => data.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        2 => data.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        1 => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    (px.len() == w * h * 4).then_some(Rgba { w, h, px })
}

/// Every size the file has that this reads, largest first.
pub fn sizes(d: &[u8]) -> Vec<Rgba> {
    let els = elements(d);
    let find = |t: &[u8]| els.iter().find(|e| e.0 == t).map(|e| e.1);
    let mut out = Vec::new();
    for t in [&b"ic10"[..], b"ic09", b"ic08", b"ic07"] {
        let img = find(t).and_then(|b| if b.starts_with(b"\x89PNG") { decode_png(b) } else { decode_jp2(b) });
        if let Some(img) = img {
            out.push(img);
        }
    }
    for (rgb, mask, side) in [(&b"it32"[..], &b"t8mk"[..], 128), (b"ih32", b"h8mk", 48), (b"il32", b"l8mk", 32), (b"is32", b"s8mk", 16)] {
        let Some(data) = find(rgb) else { continue };
        let n = side * side;
        let data = if rgb == b"it32" && data.len() > 4 && data[..4] == [0; 4] { &data[4..] } else { data };
        let planes = if data.len() == n * 4 {
            // Uncoded ARGB.
            Some(data.chunks(4).flat_map(|p| [p[1], p[2], p[3]]).collect::<Vec<u8>>()).map(|v| {
                let mut out = vec![0u8; n * 3];
                for (i, p) in v.chunks(3).enumerate() {
                    out[i] = p[0];
                    out[n + i] = p[1];
                    out[2 * n + i] = p[2];
                }
                out
            })
        } else {
            unpack(data, n)
        };
        let Some(planes) = planes else { continue };
        let alpha = find(mask).filter(|m| m.len() >= n);
        let mut px = Vec::with_capacity(n * 4);
        for i in 0..n {
            px.extend_from_slice(&[planes[i], planes[n + i], planes[2 * n + i], alpha.map_or(255, |m| m[i])]);
        }
        if out.iter().all(|o: &Rgba| o.w != side) {
            out.push(Rgba { w: side, h: side, px });
        }
    }
    out.sort_by_key(|i| std::cmp::Reverse(i.w));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_runs_and_literals() {
        // A run of 3, then 1 literal, per plane of 4.
        let src = [0x80, 7, 0x00, 9, 0x80, 1, 0x00, 2, 0x81, 5];
        assert_eq!(unpack(&src, 4).unwrap(), vec![7, 7, 7, 9, 1, 1, 1, 2, 5, 5, 5, 5]);
    }

    #[test]
    fn reads_a_16_pixel_icon() {
        let mut rgb = Vec::new();
        for v in [10u8, 20, 30] {
            rgb.extend_from_slice(&[0xFF, v]); // 130 bytes of v
            rgb.extend_from_slice(&[0xFB, v]); // and 126: a plane of 256
        }
        let mask = vec![200u8; 256];
        let mut d = b"icns".to_vec();
        let total = 8 + 8 + rgb.len() + 8 + mask.len();
        d.extend_from_slice(&(total as u32).to_be_bytes());
        d.extend_from_slice(b"is32");
        d.extend_from_slice(&((8 + rgb.len()) as u32).to_be_bytes());
        d.extend_from_slice(&rgb);
        d.extend_from_slice(b"s8mk");
        d.extend_from_slice(&((8 + mask.len()) as u32).to_be_bytes());
        d.extend_from_slice(&mask);
        let s = sizes(&d);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].w, 16);
        assert_eq!(&s[0].px[0..4], &[10, 20, 30, 200]);
    }
}

