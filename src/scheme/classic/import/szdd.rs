//! The files of Windows 3.x setup disks whose names end in `_`: compressed
//! by COMPRESS.EXE as "SZDD", LZ77 with a 4 KiB window.
//!
//! ```text
//! "SZDD" 88 F0 27 33 'A' <last letter of the name> u32 size
//! then groups of a flag byte and eight items, low bit first:
//! 1 = a literal byte, 0 = u16 (offset low 8, offset high 4 | length - 3 low 4)
//! ```

const MAX: usize = 64 << 20;

/// The original file, and the letter its name ended with (`_` replaced
/// it), when `d` is SZDD.
pub fn expand(d: &[u8]) -> Option<(Vec<u8>, char)> {
    if d.get(..8)? != b"SZDD\x88\xF0\x27\x33" {
        return None;
    }
    let last = *d.get(9)? as char;
    let size = (u32::from_le_bytes(d.get(10..14)?.try_into().ok()?) as usize).min(MAX);
    let mut window = [b' '; 4096];
    let mut pos = 4096 - 16;
    let mut out = Vec::with_capacity(size);
    let mut i = 14;
    while out.len() < size && i < d.len() {
        let flags = d[i];
        i += 1;
        for bit in 0..8 {
            if out.len() >= size || i >= d.len() {
                break;
            }
            if flags >> bit & 1 == 1 {
                let b = d[i];
                i += 1;
                out.push(b);
                window[pos] = b;
                pos = (pos + 1) & 4095;
            } else {
                let (lo, hi) = (*d.get(i)? as usize, *d.get(i + 1)? as usize);
                i += 2;
                let mut from = lo | (hi & 0xF0) << 4;
                for _ in 0..(hi & 15) + 3 {
                    let b = window[from];
                    from = (from + 1) & 4095;
                    out.push(b);
                    window[pos] = b;
                    pos = (pos + 1) & 4095;
                }
            }
        }
    }
    out.truncate(size);
    Some((out, last))
}

/// A setup disk's name for a file as it is installed: `USER.EX_` with
/// `E` as its last letter is `USER.EXE`.
pub fn real_name(name: &str, last: char) -> String {
    match name.strip_suffix('_') {
        Some(stem) if last.is_ascii_alphanumeric() => format!("{stem}{}", last.to_ascii_uppercase()),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_a_match() {
        // "abcabcabc": three literals, then a copy of 6 from where "abc"
        // went into the window (4080).
        let mut d = b"SZDD\x88\xF0\x27\x33AE".to_vec();
        d.extend(9u32.to_le_bytes());
        d.push(0b0000_0111);
        d.extend(b"abc");
        d.extend([0xF0, 0xF3]);
        let (out, last) = expand(&d).unwrap();
        assert_eq!(out, b"abcabcabc");
        assert_eq!(real_name("USER.EX_", last), "USER.EXE");
    }

    #[test]
    fn not_szdd() {
        assert!(expand(b"MZ").is_none());
    }
}
