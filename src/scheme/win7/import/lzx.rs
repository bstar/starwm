//! LZX as WIM archives use it: every 32 KiB chunk is compressed on its own
//! with a 32 KiB window, block sizes are 32768 unless said otherwise, and
//! the x86 CALL translation is always on with a translation size of
//! 12000000. Decodes one chunk; malformed input gives `None`, never a
//! panic.

const NUM_SLOTS: usize = 30;
const MAIN_SYMS: usize = 256 + NUM_SLOTS * 8;
const LEN_SYMS: usize = 249;
const ALIGNED_SYMS: usize = 8;
const PRE_SYMS: usize = 20;
const MAX_LEN: usize = 16;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
    /// Words read past the end (taken as zero).
    over: u32,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8]) -> Self {
        Bits { d, pos: 0, buf: 0, n: 0, over: 0 }
    }

    fn ensure(&mut self, k: u32) {
        while self.n < k {
            let w = match self.d.get(self.pos..self.pos + 2) {
                Some(s) => u16::from_le_bytes([s[0], s[1]]) as u64,
                None => {
                    self.over += 1;
                    0
                }
            };
            self.pos += 2;
            self.buf = (self.buf << 16) | w;
            self.n += 16;
        }
    }

    fn peek(&mut self, k: u32) -> u32 {
        self.ensure(k);
        ((self.buf >> (self.n - k)) & ((1u64 << k) - 1)) as u32
    }

    fn skip(&mut self, k: u32) {
        self.n -= k;
    }

    fn read(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        let v = self.peek(k);
        self.skip(k);
        v
    }

    /// Drop the bits of the current word (a whole word if none are left),
    /// as an uncompressed block's header requires.
    fn align(&mut self) {
        self.ensure(1);
        self.n = 0;
        self.buf = 0;
    }

    fn bytes(&mut self, k: usize) -> Option<&'a [u8]> {
        let s = self.d.get(self.pos..self.pos + k)?;
        self.pos += k;
        Some(s)
    }
}

/// A canonical Huffman code, decoded a length at a time.
struct Huff {
    count: [u16; MAX_LEN + 1],
    sorted: Vec<u16>,
}

impl Huff {
    fn new(lens: &[u8]) -> Option<Huff> {
        let mut count = [0u16; MAX_LEN + 1];
        for &l in lens {
            if l as usize > MAX_LEN {
                return None;
            }
            count[l as usize] += 1;
        }
        count[0] = 0;
        // Over-subscribed codes are malformed.
        let mut left: i32 = 1;
        for &c in &count[1..] {
            left = (left << 1) - c as i32;
            if left < 0 {
                return None;
            }
        }
        let mut sorted = Vec::with_capacity(lens.len());
        for l in 1..=MAX_LEN as u8 {
            sorted.extend(lens.iter().enumerate().filter(|(_, &x)| x == l).map(|(s, _)| s as u16));
        }
        Some(Huff { count, sorted })
    }

    fn decode(&self, b: &mut Bits) -> Option<u16> {
        let bits = b.peek(MAX_LEN as u32);
        let (mut first, mut idx) = (0i32, 0i32);
        for len in 1..=MAX_LEN {
            let code = (bits >> (MAX_LEN - len)) as i32;
            let count = self.count[len] as i32;
            if code - first < count {
                b.skip(len as u32);
                return self.sorted.get((idx + code - first) as usize).copied();
            }
            idx += count;
            first = (first + count) << 1;
        }
        None
    }
}

/// Code lengths, delta-coded against `lens` through a pretree.
fn read_lens(b: &mut Bits, lens: &mut [u8]) -> Option<()> {
    let mut pre = [0u8; PRE_SYMS];
    for p in pre.iter_mut() {
        *p = b.read(4) as u8;
    }
    let pt = Huff::new(&pre)?;
    let mut i = 0;
    while i < lens.len() {
        match pt.decode(b)? {
            s @ 0..=16 => {
                lens[i] = ((lens[i] as i32 - s as i32 + 17) % 17) as u8;
                i += 1;
            }
            s @ (17 | 18) => {
                let run = if s == 17 { 4 + b.read(4) } else { 20 + b.read(5) } as usize;
                let stop = (i + run).min(lens.len());
                lens[i..stop].fill(0);
                i = stop;
            }
            19 => {
                let run = 4 + b.read(1) as usize;
                let s = pt.decode(b)?;
                if s > 16 {
                    return None;
                }
                let v = ((lens[i] as i32 - s as i32 + 17) % 17) as u8;
                let stop = (i + run).min(lens.len());
                lens[i..stop].fill(v);
                i = stop;
            }
            _ => return None,
        }
    }
    Some(())
}

fn footer(slot: usize) -> u32 {
    if slot < 4 {
        0
    } else {
        ((slot as u32 - 2) / 2).min(17)
    }
}

/// Decompress one chunk that inflates to `out_len` bytes.
pub fn decompress(input: &[u8], out_len: usize) -> Option<Vec<u8>> {
    let mut base = [0u32; NUM_SLOTS];
    for s in 1..NUM_SLOTS {
        base[s] = base[s - 1] + (1 << footer(s - 1));
    }
    let mut out: Vec<u8> = Vec::with_capacity(out_len);
    let mut b = Bits::new(input);
    let mut main_lens = [0u8; MAIN_SYMS];
    let mut len_lens = [0u8; LEN_SYMS];
    let mut r = [1u32; 3];
    while out.len() < out_len {
        let kind = b.read(3);
        let size = if b.read(1) == 1 { 32768 } else { b.read(16) as usize };
        if size == 0 {
            return None;
        }
        let end = (out.len() + size).min(out_len);
        match kind {
            3 => {
                b.align();
                for x in r.iter_mut() {
                    let s = b.bytes(4)?;
                    *x = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                }
                let raw = b.bytes(end - out.len())?;
                out.extend_from_slice(raw);
                if size & 1 == 1 {
                    b.bytes(1);
                }
                b.n = 0;
                continue;
            }
            1 | 2 => {}
            _ => return None,
        }
        let aligned = if kind == 2 {
            let mut al = [0u8; ALIGNED_SYMS];
            for a in al.iter_mut() {
                *a = b.read(3) as u8;
            }
            Some(Huff::new(&al)?)
        } else {
            None
        };
        read_lens(&mut b, &mut main_lens[..256])?;
        read_lens(&mut b, &mut main_lens[256..])?;
        read_lens(&mut b, &mut len_lens)?;
        let main = Huff::new(&main_lens)?;
        let lent = Huff::new(&len_lens)?;
        while out.len() < end {
            let sym = main.decode(&mut b)? as usize;
            if sym < 256 {
                out.push(sym as u8);
                continue;
            }
            let s = sym - 256;
            let slot = s >> 3;
            let mut len = s & 7;
            if len == 7 {
                len += lent.decode(&mut b)? as usize;
            }
            len += 2;
            let off = match slot {
                0 => r[0],
                1 => {
                    r.swap(0, 1);
                    r[0]
                }
                2 => {
                    r.swap(0, 2);
                    r[0]
                }
                _ => {
                    let extra = footer(slot);
                    let v = match &aligned {
                        Some(al) if extra >= 3 => (b.read(extra - 3) << 3) + al.decode(&mut b)? as u32,
                        _ => b.read(extra),
                    };
                    let off = (base[slot] + v).checked_sub(2)?;
                    r[2] = r[1];
                    r[1] = r[0];
                    r[0] = off;
                    off
                }
            } as usize;
            if off == 0 || off > out.len() {
                return None;
            }
            let len = len.min(end - out.len());
            let from = out.len() - off;
            for k in 0..len {
                let c = out[from + k];
                out.push(c);
            }
        }
        if b.over > 2 {
            return None;
        }
    }
    undo_e8(&mut out);
    Some(out)
}

/// Turn the compressor's absolute CALL targets back into relative ones.
fn undo_e8(d: &mut [u8]) {
    if d.len() <= 10 {
        return;
    }
    let tail = d.len() - 10;
    let mut i = 0;
    while i < tail {
        if d[i] != 0xE8 {
            i += 1;
            continue;
        }
        let abs = i32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]);
        let pos = i as i32;
        let rel = if abs >= 0 {
            (abs < 12_000_000).then(|| abs - pos)
        } else {
            (abs >= -pos).then(|| abs + 12_000_000)
        };
        if let Some(rel) = rel {
            d[i + 1..i + 5].copy_from_slice(&rel.to_le_bytes());
        }
        i += 5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_bases_match_the_format() {
        let mut base = [0u32; NUM_SLOTS];
        for s in 1..NUM_SLOTS {
            base[s] = base[s - 1] + (1 << footer(s - 1));
        }
        assert_eq!(&base[..10], &[0, 1, 2, 3, 4, 6, 8, 12, 16, 24]);
        assert_eq!(footer(29), 13);
    }

    #[test]
    fn an_uncompressed_block() {
        // Type 3, default size bit 0, 16-bit size 4, then alignment,
        // R0..R2 and the four bytes.
        let mut bits: Vec<bool> = vec![false, true, true, false];
        bits.extend((0..16).map(|i| (4u16 >> (15 - i)) & 1 == 1));
        let mut d = Vec::new();
        for w in bits.chunks(16) {
            let mut v = 0u16;
            for (i, &b) in w.iter().enumerate() {
                v |= (b as u16) << (15 - i);
            }
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&[1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
        d.extend_from_slice(b"wxyz");
        assert_eq!(decompress(&d, 4).as_deref(), Some(&b"wxyz"[..]));
    }

    #[test]
    fn garbage_is_rejected_not_a_panic() {
        for seed in 0..64u32 {
            let d: Vec<u8> = (0..300u32).map(|i| (i.wrapping_mul(2654435761).wrapping_add(seed * 977) >> 13) as u8).collect();
            let _ = decompress(&d, 32768);
        }
    }
}
