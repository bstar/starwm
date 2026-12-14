//! X cursor files (`Xcur`): a table of images at nominal sizes, each ARGB
//! with premultiplied alpha and a hotspot.

/// The first image of the size nearest `want`: (width, height, hotspot x,
/// hotspot y, straight RGBA bytes).
pub fn read(b: &[u8], want: u32) -> Option<(usize, usize, u32, u32, Vec<u8>)> {
    let u = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    if b.get(..4)? != b"Xcur" {
        return None;
    }
    let ntoc = u(12)? as usize;
    let mut best: Option<(u32, usize)> = None;
    for i in 0..ntoc.min(1024) {
        let e = 16 + i * 12;
        if u(e)? != 0xFFFD_0002 {
            continue;
        }
        let (size, pos) = (u(e + 4)?, u(e + 8)? as usize);
        if best.is_none_or(|(s, _)| size.abs_diff(want) < s.abs_diff(want)) {
            best = Some((size, pos));
        }
    }
    let (_, p) = best?;
    let (w, h) = (u(p + 16)? as usize, u(p + 20)? as usize);
    if w == 0 || h == 0 || w > 256 || h > 256 {
        return None;
    }
    let (hx, hy) = (u(p + 24)?, u(p + 28)?);
    let px = b.get(p + 36..p + 36 + w * h * 4)?;
    let mut out = Vec::with_capacity(w * h * 4);
    for c in px.chunks_exact(4) {
        let (bl, g, r, a) = (c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32);
        let un = |v: u32| if a == 0 { 0 } else { ((v * 255 + a / 2) / a).min(255) as u8 };
        out.extend_from_slice(&[un(r), un(g), un(bl), a as u8]);
    }
    Some((w, h, hx.min(w as u32 - 1), hy.min(h as u32 - 1), out))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_nearest_size() {
        let mut b = b"Xcur".to_vec();
        for v in [16u32, 0x10000, 2] {
            b.extend(v.to_le_bytes());
        }
        let img = |size: u32, w: u32, px: u32| {
            let mut c = vec![];
            for v in [36, 0xFFFD_0002, size, 1, w, w, 1, 2, 0] {
                c.extend(u32::to_le_bytes(v));
            }
            for _ in 0..w * w {
                c.extend(px.to_le_bytes());
            }
            c
        };
        let first = 16 + 24;
        let a = img(16, 2, 0x8040_2010);
        b.extend([0xFFFD_0002u32, 16, first].iter().flat_map(|v| v.to_le_bytes()));
        b.extend([0xFFFD_0002u32, 32, first + a.len() as u32].iter().flat_map(|v| v.to_le_bytes()));
        b.extend(&a);
        b.extend(img(32, 3, 0xFF00_00FF));
        let (w, h, hx, hy, px) = super::read(&b, 24 + 6).unwrap();
        assert_eq!((w, h, hx, hy), (3, 3, 1, 2));
        assert_eq!(&px[..4], &[0, 0, 255, 255]);
        let (w, _, _, _, px) = super::read(&b, 16).unwrap();
        assert_eq!(w, 2);
        assert_eq!(&px[..4], &[128, 64, 32, 128]);
        assert!(super::read(b"Xcux", 24).is_none());
    }
}
