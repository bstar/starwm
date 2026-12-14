//! The files of Windows for Workgroups 3.11's setup disks whose names end
//! in `_`: compressed as "KWAJ", most of them by Jeff Johnson's LZ77 with
//! Huffman codes (method 3).
//!
//! ```text
//! "KWAJ" 88 F0 27 D1  u16 method  u16 data offset  u16 flags
//! flags 0x01: u32 size   0x02: u16   0x04: u16 n, n bytes
//!       0x08: name, NUL-ended (8 at most)   0x10: extension (3 at most)
//!       0x20: u16 n, n bytes
//! ```
//!
//! Method 0 is stored, 1 is each byte XOR FF, 2 is SZDD's LZ77 without its
//! header, 3 the LZ+Huffman below; 4, MSZIP, came after Windows 3.11 and is not
//! read.
//! Method 3, as libmspack decodes it: bits are taken from the high end of
//! each byte; five Huffman tables are sent first (match lengths after a
//! match, match lengths after a run of literals, literal run lengths, the
//! high 6 bits of match offsets, and the literals), each in one of four
//! ways of writing code lengths; then the window of 4096 spaces is filled
//! from matches and literal runs until the input ends.

const MAX: usize = 64 << 20;

pub struct Header {
    pub method: u16,
    pub data: usize,
    pub size: Option<usize>,
    /// The file's name as it was before compression, when stored.
    pub name: Option<String>,
}

pub fn header(d: &[u8]) -> Option<Header> {
    if d.get(..8)? != b"KWAJ\x88\xF0\x27\xD1" {
        return None;
    }
    let u16_at = |i: usize| Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?));
    let method = u16_at(8)?;
    let data = u16_at(10)? as usize;
    let flags = u16_at(12)?;
    let mut i = 14;
    let mut size = None;
    if flags & 1 != 0 {
        size = Some((u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize).min(MAX));
        i += 4;
    }
    if flags & 2 != 0 {
        i += 2;
    }
    if flags & 4 != 0 {
        i += 2 + u16_at(i)? as usize;
    }
    let mut cstr = |i: &mut usize, max: usize| -> Option<String> {
        let rest = d.get(*i..)?;
        let n = rest.iter().take(max + 1).position(|&b| b == 0)?;
        *i += n + 1;
        Some(String::from_utf8_lossy(&rest[..n]).into_owned())
    };
    let stem = if flags & 8 != 0 { cstr(&mut i, 8) } else { None };
    let ext = if flags & 16 != 0 { cstr(&mut i, 3) } else { None };
    let name = stem.map(|s| match ext {
        Some(e) if !e.is_empty() => format!("{s}.{e}"),
        _ => s,
    });
    Some(Header { method, data, size, name })
}

/// The original file, when `d` is KWAJ in a method this reads.
pub fn expand(d: &[u8]) -> Option<Vec<u8>> {
    let h = header(d)?;
    let body = d.get(h.data..)?;
    let mut out = match h.method {
        0 => body.to_vec(),
        1 => body.iter().map(|b| b ^ 0xFF).collect(),
        2 => lzss(body, h.size.unwrap_or(MAX)),
        3 => lzh(body, h.size.unwrap_or(MAX))?,
        _ => return None,
    };
    if let Some(n) = h.size {
        out.truncate(n);
    }
    Some(out)
}

/// SZDD's LZ77, as method 2 has it.
fn lzss(d: &[u8], size: usize) -> Vec<u8> {
    let mut window = [b' '; 4096];
    let mut pos = 4096 - 16;
    let mut out = Vec::new();
    let mut i = 0;
    while out.len() < size && i < d.len() {
        let flags = d[i];
        i += 1;
        for bit in 0..8 {
            if out.len() >= size || i >= d.len() {
                break;
            }
            if flags >> bit & 1 == 1 {
                out.push(d[i]);
                window[pos] = d[i];
                pos = (pos + 1) & 4095;
                i += 1;
            } else {
                if i + 1 >= d.len() {
                    break;
                }
                let (lo, hi) = (d[i] as usize, d[i + 1] as usize);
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
    out
}

/// Bits from the high end of each byte; past the end, zeros and `end`.
struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    buf: u32,
    n: u32,
    over: usize,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 24 {
            let b = match self.d.get(self.at) {
                Some(&b) => b,
                None => {
                    self.over += 1;
                    0
                }
            };
            self.at += 1;
            self.buf |= (b as u32) << (24 - self.n);
            self.n += 8;
        }
    }
    fn peek(&mut self, k: u32) -> u32 {
        self.fill();
        self.buf >> (32 - k)
    }
    fn skip(&mut self, k: u32) {
        self.buf <<= k;
        self.n -= k;
    }
    fn read(&mut self, k: u32) -> u32 {
        let v = self.peek(k);
        self.skip(k);
        v
    }
    /// Whether the input is spent: the bits in hand are all padding.
    fn end(&self) -> bool {
        self.over > 0 && self.n <= self.over as u32 * 8
    }
}

/// Canonical Huffman codes from their lengths: (code, length) per symbol.
struct Huff {
    /// (length, code, symbol), by length then code.
    codes: Vec<(u32, u32, u16)>,
}

impl Huff {
    fn new(lens: &[u8]) -> Option<Huff> {
        let mut codes = Vec::new();
        let mut code = 0u32;
        for len in 1..=16u32 {
            for (s, &l) in lens.iter().enumerate() {
                if l as u32 == len {
                    codes.push((len, code, s as u16));
                    code += 1;
                }
            }
            code <<= 1;
        }
        // A table of one symbol, or of none, still has to be readable.
        if codes.is_empty() {
            return None;
        }
        Some(Huff { codes })
    }
    fn read(&self, b: &mut Bits) -> Option<u16> {
        let v = b.peek(16);
        for &(len, code, s) in &self.codes {
            if v >> (16 - len) == code {
                b.skip(len);
                return Some(s);
            }
        }
        None
    }
}

fn read_lens(b: &mut Bits, kind: u32, n: usize) -> Vec<u8> {
    let mut lens = vec![0u8; n];
    match kind {
        0 => {
            let c = match n {
                16 => 4,
                32 => 5,
                64 => 6,
                _ => 8,
            };
            lens.fill(c);
        }
        1 => {
            let mut c = b.read(4) as u8;
            lens[0] = c;
            for l in lens.iter_mut().skip(1) {
                if b.read(1) == 1 {
                    if b.read(1) == 0 {
                        c = c.wrapping_add(1);
                    } else {
                        c = b.read(4) as u8;
                    }
                }
                *l = c;
            }
        }
        2 => {
            let mut c = b.read(4) as u8;
            lens[0] = c;
            for l in lens.iter_mut().skip(1) {
                let sel = b.read(2);
                if sel == 3 {
                    c = b.read(4) as u8;
                } else {
                    c = c.wrapping_add(sel as u8).wrapping_sub(1);
                }
                *l = c;
            }
        }
        _ => {
            for l in lens.iter_mut() {
                *l = b.read(4) as u8;
            }
        }
    }
    lens
}

fn lzh(d: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut b = Bits { d, at: 0, buf: 0, n: 0, over: 0 };
    let types: Vec<u32> = (0..6).map(|_| b.read(4)).collect();
    let len1 = Huff::new(&read_lens(&mut b, types[0], 16))?;
    let len2 = Huff::new(&read_lens(&mut b, types[1], 16))?;
    let run = Huff::new(&read_lens(&mut b, types[2], 32))?;
    let offs = Huff::new(&read_lens(&mut b, types[3], 64))?;
    let lits = Huff::new(&read_lens(&mut b, types[4], 256))?;
    let mut window = [b' '; 4096];
    let mut pos = 0usize;
    let mut out = Vec::new();
    let mut lit_run = false;
    while !b.end() && out.len() < size {
        let len = if lit_run { len2.read(&mut b)? } else { len1.read(&mut b)? };
        if len > 0 {
            lit_run = false;
            let offset = (offs.read(&mut b)? as usize) << 6 | b.read(6) as usize;
            for _ in 0..len as usize + 2 {
                let x = window[(pos + 4096 - offset) & 4095];
                window[pos] = x;
                out.push(x);
                pos = (pos + 1) & 4095;
            }
        } else {
            let n = run.read(&mut b)? as usize + 1;
            lit_run = n != 32;
            for _ in 0..n {
                let x = lits.read(&mut b)? as u8;
                window[pos] = x;
                out.push(x);
                pos = (pos + 1) & 4095;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_files_and_their_names() {
        let mut d = b"KWAJ\x88\xF0\x27\xD1".to_vec();
        d.extend_from_slice(&[0, 0, 0, 0, 0x19, 0]);
        d.extend_from_slice(&5u32.to_le_bytes());
        d.extend_from_slice(b"HELLO\0TXT\0");
        let off = d.len() as u16;
        d[10..12].copy_from_slice(&off.to_le_bytes());
        d.extend_from_slice(b"world!!");
        let h = header(&d).unwrap();
        assert_eq!(h.name.as_deref(), Some("HELLO.TXT"));
        assert_eq!(expand(&d).unwrap(), b"world");
    }

    #[test]
    fn huffman_literals_and_a_match() {
        // Every table sent as kind 0: fixed lengths, so codes are the
        // symbols themselves in 4, 4, 5, 6 and 8 bits.
        let mut bits = String::from("000000000000000000000000");
        // A run of 3 literals: MATCHLEN1 0, LITLEN 2, then "abc".
        bits += "0000";
        bits += "00010";
        for c in b"abc" {
            bits += &format!("{c:08b}");
        }
        // After a literal run: MATCHLEN2 1 = a match of 3, offset 3.
        bits += "0001";
        bits += "000000";
        bits += "000011";
        while bits.len() % 8 != 0 {
            bits.push('0');
        }
        let data: Vec<u8> = bits.as_bytes().chunks(8).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 2).unwrap()).collect();
        assert_eq!(&lzh(&data, 6).unwrap(), b"abcabc");
    }
}
