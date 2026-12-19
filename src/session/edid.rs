//! What a monitor says it is, from its EDID: the maker's three letters, its
//! name and its size. Read from sysfs, where the kernel leaves it.

/// Maker, model and size in millimetres; what is missing is left empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub make: String,
    pub model: String,
    pub serial: String,
    pub mm: (i32, i32),
}

/// Some makers by their PNP letters; the rest go by the letters.
fn maker(id: &str) -> &str {
    match id {
        "GBT" => "GIGA-BYTE TECHNOLOGY CO., LTD.",
        "GSM" => "LG Electronics",
        "SAM" => "Samsung Electric Company",
        "DEL" => "Dell Inc.",
        "AUS" => "ASUSTek COMPUTER INC",
        "ACR" => "Acer Technologies",
        "BNQ" => "BenQ Corporation",
        "AAA" | "APP" => "Apple Inc.",
        "HWP" => "HP Inc.",
        "LEN" => "Lenovo Group Limited",
        "AOC" => "AOC",
        "MSI" => "Microstep",
        "VSC" => "ViewSonic Corporation",
        "BOE" => "BOE",
        "SHP" => "Sharp Corporation",
        "AUO" => "AU Optronics",
        _ => id,
    }
}

pub fn parse(e: &[u8]) -> Option<Info> {
    if e.len() < 128 || e[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let id = u16::from_be_bytes([e[8], e[9]]);
    let letter = |shift: u16| (b'A' - 1 + ((id >> shift) & 0x1f) as u8) as char;
    let pnp: String = [letter(10), letter(5), letter(0)].iter().collect();
    let mut info = Info { make: maker(&pnp).to_string(), mm: (e[21] as i32 * 10, e[22] as i32 * 10), ..Default::default() };
    for d in e[54..126].chunks(18) {
        if d[0] != 0 || d[1] != 0 {
            // The first detailed timing gives the size to the millimetre.
            if info.mm.0 > 0 {
                let w = d[12] as i32 | ((d[14] as i32 & 0xf0) << 4);
                let h = d[13] as i32 | ((d[14] as i32 & 0x0f) << 8);
                if w > 0 && h > 0 {
                    info.mm = (w, h);
                }
            }
            continue;
        }
        let text = || String::from_utf8_lossy(&d[5..18]).split('\n').next().unwrap_or("").trim().to_string();
        match d[3] {
            0xfc => info.model = text(),
            0xff => info.serial = text(),
            _ => {}
        }
    }
    if info.model.is_empty() {
        info.model = format!("{:04X}", u16::from_le_bytes([e[10], e[11]]));
    }
    Some(info)
}

/// The EDID of a connector of the card at `card` (`/sys/class/drm/card1`).
pub fn read(card: &std::path::Path, connector: &str) -> Option<Info> {
    let name = card.file_name()?.to_str()?;
    parse(&std::fs::read(card.parent()?.join(format!("{name}-{connector}/edid"))).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_maker_name_and_size() {
        let mut e = vec![0u8; 128];
        e[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        // "GSM": G=7 S=19 M=13.
        let id: u16 = (7 << 10) | (19 << 5) | 13;
        e[8..10].copy_from_slice(&id.to_be_bytes());
        e[21] = 60;
        e[22] = 34;
        // A detailed timing of 597 x 336 mm.
        e[54] = 1;
        e[66] = (597 & 0xff) as u8;
        e[67] = (336 & 0xff) as u8;
        e[68] = (((597 >> 8) << 4) | (336 >> 8)) as u8;
        // The monitor's name.
        let d = 72;
        e[d + 3] = 0xfc;
        e[d + 5..d + 14].copy_from_slice(b"LG SDQHD\n");
        let info = parse(&e).unwrap();
        assert_eq!(info.make, "LG Electronics");
        assert_eq!(info.model, "LG SDQHD");
        assert_eq!(info.mm, (597, 336));
    }
}
