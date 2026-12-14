//! LZX as cabinets use it (the Windows XP CD's `I386/*._`): one stream
//! across all of a folder's data blocks, a window of 2^15 to 2^21 bytes,
//! 32 KiB frames each ending on a 16-bit boundary, blocks with a 24-bit
//! size, and the x86 CALL translation if the stream's header asks for it.
//! Untrusted input: malformed data gives `None`, never a panic.

const MAX_LEN: usize = 16;
const LEN_SYMS: usize = 249;
const FRAME: usize = 32768;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
    /// Words read past the end (taken as zero).
    over: u32,
}

impl<'a> Bits<'a> {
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

    /// To the next byte, for an uncompressed block: a whole word is
    /// dropped when the stream is already on a boundary.
    fn align(&mut self) {
        self.ensure(16);
        if self.n > 16 {
            self.pos -= 2;
        }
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
    let mut pre = [0u8; 20];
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

/// The position slots of a window of 2^`bits` bytes.
fn slots(bits: u32) -> Option<usize> {
    Some(match bits {
        15 => 30,
        16 => 32,
        17 => 34,
        18 => 36,
        19 => 38,
        20 => 42,
        21 => 50,
        _ => return None,
    })
}

/// Decompress a folder's data (its blocks' bodies one after another) to
/// `out_len` bytes, with a window of 2^`window` bytes.
pub fn decompress(input: &[u8], window: u32, out_len: usize) -> Option<Vec<u8>> {
    let nslots = slots(window)?;
    let main_syms = 256 + nslots * 8;
    let mut base = vec![0u32; nslots];
    for s in 1..nslots {
        base[s] = base[s - 1] + (1 << footer(s - 1));
    }
    let mut out: Vec<u8> = Vec::with_capacity(out_len);
    let mut b = Bits { d: input, pos: 0, buf: 0, n: 0, over: 0 };
    let mut main_lens = vec![0u8; main_syms];
    let mut len_lens = [0u8; LEN_SYMS];
    let mut r = [1u32; 3];
    let intel_size = if b.read(1) == 1 { (b.read(16) << 16 | b.read(16)) as i32 } else { 0 };
    let mut intel = false;

    let (mut kind, mut left, mut odd) = (0u32, 0usize, false);
    let mut main: Option<Huff> = None;
    let mut lent: Option<Huff> = None;
    let mut aligned: Option<Huff> = None;
    let mut frame_end = 0;
    while out.len() < out_len {
        frame_end = (frame_end + FRAME).min(out_len);
        while out.len() < frame_end {
            if left == 0 {
                if kind == 3 && odd {
                    b.bytes(1)?;
                }
                kind = b.read(3);
                left = (b.read(16) << 8 | b.read(8)) as usize;
                odd = left & 1 == 1;
                if left == 0 {
                    return None;
                }
                match kind {
                    3 => {
                        intel = true;
                        b.align();
                        for x in r.iter_mut() {
                            let s = b.bytes(4)?;
                            *x = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                        }
                    }
                    1 | 2 => {
                        aligned = if kind == 2 {
                            let mut al = [0u8; 8];
                            for a in al.iter_mut() {
                                *a = b.read(3) as u8;
                            }
                            Some(Huff::new(&al)?)
                        } else {
                            None
                        };
                        read_lens(&mut b, &mut main_lens[..256])?;
                        read_lens(&mut b, &mut main_lens[256..])?;
                        if main_lens[0xE8] != 0 {
                            intel = true;
                        }
                        read_lens(&mut b, &mut len_lens)?;
                        main = Some(Huff::new(&main_lens)?);
                        lent = Some(Huff::new(&len_lens)?);
                    }
                    _ => return None,
                }
            }
            if kind == 3 {
                let n = left.min(frame_end - out.len());
                out.extend_from_slice(b.bytes(n)?);
                left -= n;
                continue;
            }
            let (main, lent) = (main.as_ref()?, lent.as_ref()?);
            while left > 0 && out.len() < frame_end {
                let sym = main.decode(&mut b)? as usize;
                if sym < 256 {
                    out.push(sym as u8);
                    left -= 1;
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
                        let off = (base.get(slot)? + v).checked_sub(2)?;
                        r[2] = r[1];
                        r[1] = r[0];
                        r[0] = off;
                        off
                    }
                } as usize;
                // A match may run on into the next frame, never past the
                // block or the end.
                if off == 0 || off > out.len() || len > left || out.len() + len > out_len {
                    return None;
                }
                let from = out.len() - off;
                for k in 0..len {
                    let c = out[from + k];
                    out.push(c);
                }
                left -= len;
            }
            if b.over > 2 {
                return None;
            }
        }
        // Each frame ends on a 16-bit boundary.
        if kind != 3 && b.n & 15 != 0 {
            let k = b.n & 15;
            b.skip(k);
        }
    }
    if intel && intel_size != 0 {
        for (f, frame) in out.chunks_mut(FRAME).enumerate() {
            undo_e8(frame, (f * FRAME) as i32, intel_size);
        }
    }
    Some(out)
}

/// Turn the compressor's absolute CALL targets back into relative ones.
fn undo_e8(d: &mut [u8], at: i32, size: i32) {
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
        let pos = at + i as i32;
        if abs >= -pos && abs < size {
            let rel = if abs >= 0 { abs - pos } else { abs + size };
            d[i + 1..i + 5].copy_from_slice(&rel.to_le_bytes());
        }
        i += 5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_sizes() {
        assert_eq!(slots(21), Some(50));
        assert_eq!(slots(14), None);
        assert_eq!(footer(49), 17);
    }

    #[test]
    fn garbage_is_rejected_not_a_panic() {
        for seed in 0..64u32 {
            let d: Vec<u8> = (0..300u32).map(|i| (i.wrapping_mul(2654435761).wrapping_add(seed * 977) >> 13) as u8).collect();
            let _ = decompress(&d, 21, 40000);
        }
    }
}
