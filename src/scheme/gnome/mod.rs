//! GNOME 2 as Ubuntu 5.04, "Hoary Hedgehog", shipped it: the Human theme's
//! Metacity frames, a top panel with the Applications, Places and System
//! menus, a bottom panel with the window list, and Nautilus's desktop.

pub mod import;

use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/hoary", "STARWM_HOARY_DATA")
}

fn import(source: &std::path::Path) -> Result<(), String> {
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
    /// Imports STARWM_HOARY_ISO into STARWM_HOARY_OUT.
    #[test]
    #[ignore]
    fn hoary_import() {
        let src = std::env::var("STARWM_HOARY_ISO").unwrap();
        let out = std::env::var("STARWM_HOARY_OUT").unwrap();
        let s = super::import::run(std::path::Path::new(&src), std::path::Path::new(&out)).unwrap();
        eprintln!("{} fonts {} icons {} cursors {} backgrounds {:?}", s.fonts, s.icons, s.cursors, s.backgrounds, s.skipped);
        let _ = super::import;
    }
}
