//! CoreUI's artwork in Mac OS X 10.5: `ArtFile.bin`, the controls' bitmaps
//! named by sets of tags (`titlebarcontrols`, `close`, `active`, ...), and
//! `SArtFile.bin`, a numbered list of PNG and PDF images.

/// Straight (not premultiplied) RGBA.
pub struct Rgba {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

fn le16(b: &[u8], o: usize) -> usize {
    b.get(o..o + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]) as usize)
}
fn le32(b: &[u8], o: usize) -> usize {
    b.get(o..o + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// Premultiplied ARGB to straight RGBA.
fn rgba(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    for p in src.chunks_exact(4) {
        let a = p[0] as u32;
        let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
        out.extend_from_slice(&[un(p[1]), un(p[2]), un(p[3]), a as u8]);
    }
    out
}

const HEAD: usize = 104;

/// One image of the art file: a single bitmap, or a row of slices put
/// side by side. Grids of slices are left out.
fn image(e: &[u8]) -> Option<Rgba> {
    let (a, b, w) = (le16(e, 0), le16(e, 2), le16(e, 8));
    if e.len() <= HEAD || w == 0 || a != 1 || !(1..=9).contains(&b) {
        return None;
    }
    let total = (e.len() - HEAD) / 4;
    let h = total / w;
    if h == 0 || h > 1024 || total != w * h {
        return None;
    }
    let offs: Vec<usize> = (0..b).map(|i| le32(e, 32 + 4 * i)).collect();
    if b == 1 {
        return (offs[0] == HEAD).then(|| Rgba { w, h, px: rgba(&e[HEAD..HEAD + total * 4]) });
    }
    let mut px = vec![0u8; total * 4];
    let mut x0 = 0;
    for i in 0..b {
        let start = offs[i];
        let end = if i + 1 < b { offs[i + 1] } else { e.len() };
        if start < HEAD || end < start || end > e.len() || (end - start) % (4 * h) != 0 {
            return None;
        }
        let sw = (end - start) / 4 / h;
        if x0 + sw > w {
            return None;
        }
        let slice = rgba(&e[start..end]);
        for y in 0..h {
            let d = (y * w + x0) * 4;
            px[d..d + sw * 4].copy_from_slice(&slice[y * sw * 4..(y + 1) * sw * 4]);
        }
        x0 += sw;
    }
    (x0 == w).then_some(Rgba { w, h, px })
}

/// Every image of `ArtFile.bin` this understands, named by its tags joined
/// with `-` in the file's own order (alphabetical).
pub fn art_file(d: &[u8]) -> Vec<(String, Rgba)> {
    let (count, depth, ntags) = (le16(d, 0), le16(d, 2), le32(d, 4));
    let (tag_desc, tag_names, files, data) = (le32(d, 8), le32(d, 12), le32(d, 16), le32(d, 20));
    if depth == 0 || depth > 16 || ntags > 4096 || data > d.len() {
        return Vec::new();
    }
    let mut tags = std::collections::HashMap::new();
    for i in 0..ntags {
        let o = tag_desc + i * 8;
        let name_at = tag_names + le32(d, o);
        let Some(idx) = d.get(o + 4) else { break };
        let Some(rest) = d.get(name_at..) else { continue };
        let end = rest.iter().position(|&c| c == 0).unwrap_or(0);
        tags.insert(*idx, String::from_utf8_lossy(&rest[..end]).to_string());
    }
    let stride = 4 + depth;
    let mut entries: Vec<(usize, String)> = (0..count)
        .filter_map(|i| {
            let o = files + i * stride;
            let desc = d.get(o..o + stride)?;
            let name: Vec<&str> = desc[4..].iter().filter(|&&t| t != 0).filter_map(|t| tags.get(t).map(|s| s.as_str())).collect();
            Some((le32(desc, 0), name.join("-")))
        })
        .collect();
    entries.sort();
    let mut out = Vec::new();
    for (k, (off, name)) in entries.iter().enumerate() {
        let start = data + off;
        let end = entries.get(k + 1).map_or(d.len(), |n| data + n.0);
        if name.is_empty() || end <= start || end > d.len() || name.contains(['/', '.']) {
            continue;
        }
        if let Some(img) = image(&d[start..end]) {
            out.push((name.clone(), img));
        }
    }
    out
}

/// The PNG images of `SArtFile.bin` by their index.
pub fn s_art_file(d: &[u8]) -> Vec<(usize, &[u8])> {
    let (n, base) = (le16(d, 2), le32(d, 4));
    let mut out = Vec::new();
    for i in 0..n {
        let o = le32(d, 8 + 4 * i);
        let (kind, len, at) = (le16(d, o), le32(d, o + 8), le32(d, o + 12));
        let Some(b) = d.get(base + at..base + at + len) else { continue };
        if kind == 2 && b.starts_with(b"\x89PNG") {
            out.push((i, b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiplies() {
        assert_eq!(rgba(&[128, 64, 0, 128]), vec![128, 0, 255, 128]);
        assert_eq!(rgba(&[0, 9, 9, 9]), vec![0, 0, 0, 0]);
    }

    #[test]
    fn stitches_a_row_of_slices() {
        // Two slices, 1 and 2 pixels wide, 1 high.
        let mut e = vec![0u8; HEAD];
        e[0] = 1;
        e[2] = 2;
        e[8] = 3;
        e[32] = HEAD as u8;
        e[36] = (HEAD + 4) as u8;
        e.extend_from_slice(&[255, 1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3]);
        let img = image(&e).unwrap();
        assert_eq!((img.w, img.h), (3, 1));
        assert_eq!(&img.px[4..8], &[2, 2, 2, 255]);
    }
}
