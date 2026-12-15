//! KDE 3.4 as SUSE Linux 9.3 shipped it: Plastik window frames, the Kicker
//! panel along the bottom with the green Geeko where the K button was, the
//! K menu, and KDesktop's icons on SUSE's blue wallpaper.

pub mod import;

use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/suse", "STARWM_SUSE_DATA")
}

pub fn import(source: &std::path::Path) -> Result<(), String> {
    let dest = data_dir();
    let s = import::run(source, &dest).map_err(|e| e.to_string())?;
    println!(
        "starwm: {} fonts, {} icons, {} cursors and {} wallpapers written to {}",
        s.fonts,
        s.icons,
        s.cursors,
        s.backgrounds,
        dest.display()
    );
    for line in &s.skipped {
        eprintln!("starwm: skipped {line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Imports STARWM_SUSE_SRC (a CD, or a folder of the CDs) into
    /// STARWM_SUSE_OUT.
    #[test]
    #[ignore]
    fn suse_import() {
        let src = std::env::var("STARWM_SUSE_SRC").unwrap();
        let out = std::env::var("STARWM_SUSE_OUT").unwrap();
        let s = super::import::run(std::path::Path::new(&src), std::path::Path::new(&out)).unwrap();
        eprintln!("{} fonts {} icons {} cursors {} backgrounds {:?}", s.fonts, s.icons, s.cursors, s.backgrounds, s.skipped);
    }
}
