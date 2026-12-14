//! Mac OS 9.2: the Platinum appearance, the menu bar with the Apple and
//! Application menus, and the Finder's desktop.

pub mod import;

#[cfg(test)]
mod tests {
    /// Lists STARWM_MAC9_ISO.
    #[test]
    #[ignore]
    fn mac9_list() {
        let src = std::env::var("STARWM_MAC9_ISO").unwrap();
        let v = super::import::hfs::Volume::open(std::path::Path::new(&src)).unwrap();
        let mut f: Vec<_> = v.files.iter().collect();
        f.sort_by(|a, b| a.0.cmp(b.0));
        for (p, e) in f {
            println!("{p}\t{}\t{}\t{}\t{}", String::from_utf8_lossy(&e.kind), String::from_utf8_lossy(&e.creator), e.data.size, e.rsrc.size);
        }
    }
}

#[cfg(test)]
mod run {
    /// Imports STARWM_MAC9_ISO into STARWM_MAC9_OUT.
    #[test]
    #[ignore]
    fn mac9_import() {
        let src = std::env::var("STARWM_MAC9_ISO").unwrap();
        let out = std::env::var("STARWM_MAC9_OUT").unwrap();
        let s = super::import::run(std::path::Path::new(&src), std::path::Path::new(&out)).unwrap();
        println!("{} fonts, {} icons, {} backgrounds; skipped {:?}", s.fonts, s.icons, s.backgrounds, s.skipped);
    }
}

#[cfg(test)]
mod sample {
    /// Draws the imported fonts in STARWM_MAC9_OUT/fonts to STARWM_MAC9_PNG.
    #[test]
    #[ignore]
    fn mac9_fonts() {
        use crate::bdf::Font;
        let dir = std::path::PathBuf::from(std::env::var("STARWM_MAC9_OUT").unwrap()).join("fonts");
        let fb = include_str!("../../../fonts/helvR12.bdf");
        let mut fonts: Vec<(String, Font)> = Vec::new();
        for (f, n) in [("Chicago", 12), ("Geneva", 9), ("Geneva", 10), ("Geneva", 12), ("Monaco", 9), ("NewYork", 12)] {
            fonts.push((format!("{f} {n}"), Font::load(&dir, f, n, fb)));
        }
        for n in [12, 10] {
            fonts.push((format!("Charcoal {n} (ttf)"), crate::gdi::font(&dir.join("Charcoal.ttf"), n, true).unwrap()));
        }
        let mut img = crate::canvas::Image::new(520, 20 * fonts.len() as i32 + 8, 0xFFDD_DDDD);
        for (i, (name, f)) in fonts.iter().enumerate() {
            let y = 18 + 20 * i as i32;
            img.text(f, 4, y, &format!("{name}: File Edit View Special Help \u{F8FF} \u{2318}Q"), 0xFF00_0000);
        }
        let px: Vec<u8> = img.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        let out = crate::scheme::leopard::import::art::Rgba { w: img.w as usize, h: img.h as usize, px };
        crate::scheme::leopard::import::save_png(std::path::Path::new(&std::env::var("STARWM_MAC9_PNG").unwrap()), &out).unwrap();
    }
}

#[cfg(test)]
mod dump {
    /// Writes STARWM_MAC9_PATH's forks from STARWM_MAC9_ISO to STARWM_MAC9_OUT.{data,rsrc}.
    #[test]
    #[ignore]
    fn mac9_dump() {
        let src = std::env::var("STARWM_MAC9_ISO").unwrap();
        let path = std::env::var("STARWM_MAC9_PATH").unwrap();
        let out = std::env::var("STARWM_MAC9_OUT").unwrap();
        let mut v = super::import::hfs::Volume::open(std::path::Path::new(&src)).unwrap();
        std::fs::write(format!("{out}.data"), v.read(&path, 1 << 30).unwrap()).unwrap();
        std::fs::write(format!("{out}.rsrc"), v.read_rsrc(&path, 1 << 30).unwrap()).unwrap();
        let r = std::fs::read(format!("{out}.rsrc")).unwrap();
        let mut counts: std::collections::BTreeMap<String, (usize, usize, Vec<i16>)> = Default::default();
        for x in super::import::rsrc::parse(&r) {
            let e = counts.entry(String::from_utf8_lossy(&x.kind).into_owned()).or_default();
            e.0 += 1;
            e.1 += x.compressed as usize;
            if e.2.len() < 12 { e.2.push(x.id); }
        }
        for (k, v) in counts { println!("{k:4} {:4} compressed {:4} ids {:?}", v.0, v.1, v.2); }
    }
}
