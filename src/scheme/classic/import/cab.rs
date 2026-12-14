//! Microsoft cabinets of one file, as on the Windows NT 4.0 CD (`I386/*._`
//! with "MSCF" inside): stored, MSZIP or LZX blocks (Windows XP's). Untrusted input: sizes are
//! checked and the output is bounded.

use flate2::{Decompress, FlushDecompress, Status};

const MAX_OUT: usize = 64 << 20;

fn u16at(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as usize)
}
fn u32at(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// (reserve per folder, reserve per data block, offset of the first folder).
fn header(d: &[u8]) -> Option<(usize, usize, usize)> {
    if d.get(..4)? != b"MSCF" {
        return None;
    }
    let flags = u16at(d, 30)?;
    if flags & 4 != 0 {
        let head = u16at(d, 36)?;
        Some((*d.get(38)? as usize, *d.get(39)? as usize, 40 + head))
    } else {
        Some((0, 0, 36))
    }
}

/// The name of the cabinet's first file.
pub fn first_name(d: &[u8]) -> Option<String> {
    header(d)?;
    let files = u32at(d, 16)?;
    let name = d.get(files + 16..)?;
    let end = name.iter().position(|&b| b == 0)?.min(255);
    let s: String = name[..end].iter().map(|&b| b as char).collect();
    (!s.is_empty() && !s.contains(['/', '\\']) && s != "." && s != "..").then_some(s)
}

/// The first file of the cabinet.
pub fn extract_first(d: &[u8]) -> Option<Vec<u8>> {
    let (folder_res, data_res, folder) = header(d)?;
    let files = u32at(d, 16)?;
    let size = u32at(d, files)?;
    let start = u32at(d, files + 4)?;
    let index = u16at(d, files + 8)?;
    if index >= u16at(d, 26)? || size > MAX_OUT {
        return None;
    }
    let f = folder + index * (8 + folder_res);
    let comp = u16at(d, f + 6)?;
    let (mut at, blocks, kind) = (u32at(d, f)?, u16at(d, f + 4)?, comp & 0xF);
    let mut out: Vec<u8> = Vec::new();
    // LZX is one stream across the blocks.
    let (mut lzx, mut lzx_len) = (Vec::new(), 0usize);
    for _ in 0..blocks {
        let packed = u16at(d, at + 4)?;
        let unpacked = u16at(d, at + 6)?;
        let body = d.get(at + 8 + data_res..at + 8 + data_res + packed)?;
        at += 8 + data_res + packed;
        match kind {
            0 => out.extend_from_slice(body),
            3 => {
                lzx.extend_from_slice(body);
                lzx_len += unpacked;
            }
            1 => {
                if body.get(..2)? != b"CK" {
                    return None;
                }
                // Each block may look back into the one before: give the
                // inflater that history as a stored block it then drops.
                let hist = &out[out.len().saturating_sub(32768)..];
                let mut input = Vec::with_capacity(hist.len() + 5 + body.len());
                if !hist.is_empty() {
                    let n = hist.len() as u16;
                    input.push(0);
                    input.extend_from_slice(&n.to_le_bytes());
                    input.extend_from_slice(&(!n).to_le_bytes());
                    input.extend_from_slice(hist);
                }
                input.extend_from_slice(&body[2..]);
                let mut z = Decompress::new(false);
                let mut buf = vec![0u8; hist.len() + unpacked + 64];
                match z.decompress(&input, &mut buf, FlushDecompress::Finish).ok()? {
                    Status::StreamEnd | Status::Ok => {}
                    Status::BufError => return None,
                }
                let n = z.total_out() as usize;
                if n < hist.len() {
                    return None;
                }
                out.extend_from_slice(&buf[hist.len()..n]);
            }
            _ => return None,
        }
        if out.len() > MAX_OUT || lzx_len > MAX_OUT {
            return None;
        }
    }
    if kind == 3 {
        out = super::lzx::decompress(&lzx, (comp >> 8 & 0x1F) as u32, lzx_len)?;
    }
    out.get(start..start + size).map(|s| s.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::DeflateEncoder, Compression};
    use std::io::Write;

    fn cab(name: &str, data: &[u8], blocks: &[Vec<u8>], kind: u16) -> Vec<u8> {
        let files = 36 + 8;
        let first = files + 16 + name.len() + 1;
        let mut d = b"MSCF".to_vec();
        d.extend_from_slice(&[0; 12]);
        d.extend_from_slice(&(files as u32).to_le_bytes());
        d.extend_from_slice(&[0; 6]);
        d.extend_from_slice(&[1, 0, 1, 0, 0, 0, 0, 0, 0, 0]); // folders, files, flags, set, index
        d.extend_from_slice(&(first as u32).to_le_bytes());
        d.extend_from_slice(&(blocks.len() as u16).to_le_bytes());
        d.extend_from_slice(&kind.to_le_bytes());
        d.extend_from_slice(&(data.len() as u32).to_le_bytes());
        d.extend_from_slice(&[0; 4 + 2 + 6]);
        d.extend_from_slice(name.as_bytes());
        d.push(0);
        let mut left = data.len();
        for b in blocks {
            d.extend_from_slice(&[0; 4]);
            d.extend_from_slice(&(b.len() as u16).to_le_bytes());
            d.extend_from_slice(&(left.min(32768) as u16).to_le_bytes());
            left -= left.min(32768);
            d.extend_from_slice(b);
        }
        d
    }

    #[test]
    fn stored_and_mszip() {
        let text = b"hello hello hello cabinet".repeat(4);
        let c = cab("NOTE.TXT", &text, &[text.clone()], 0);
        assert_eq!(first_name(&c).as_deref(), Some("NOTE.TXT"));
        assert_eq!(extract_first(&c).unwrap(), text);
        let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
        e.write_all(&text).unwrap();
        let mut block = b"CK".to_vec();
        block.extend(e.finish().unwrap());
        assert_eq!(extract_first(&cab("NOTE.TXT", &text, &[block], 1)).unwrap(), text);
    }

    #[test]
    fn not_a_cabinet() {
        assert!(extract_first(b"SZDD").is_none());
        assert!(first_name(b"MSCF").is_none());
    }
}

/// `STARWM_CAB=FILE STARWM_CAB_OUT=OUT cargo test cab_file -- --ignored`
#[test]
#[ignore]
fn cab_file() {
    let d = std::fs::read(std::env::var("STARWM_CAB").unwrap()).unwrap();
    let out = extract_first(&d).expect("extract");
    std::fs::write(std::env::var("STARWM_CAB_OUT").unwrap(), out).unwrap();
}
