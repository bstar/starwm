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

pub const HOARY: super::Scheme = super::Scheme {
    id: "hoary",
    name: "Ubuntu 5.04",
    nested_size: "1024x768",
    run: || {
        let mut w = super::classic::wm::Wm::new(super::classic::Era::Hoary)?;
        crate::desktop::publish(&HOARY);
        w.run()?;
        Ok(w.restart)
    },
    import,
    wallpapers: None,
    data_dir,
    icon_dirs: &[("icons", "png"), ("backgrounds", "png")],
    settings: || { use super::classic::{config, wm, Era}; super::Settings { path: config::config_path(Era::Hoary), template: config::default_text(Era::Hoary), fonts: wm::ui_fonts(Era::Hoary) } },
    look: super::Look {
        chrome: "hoary",
        theme: "ubuntu-human",
        desktop: 0x2C160A,
        face: 0xEFEBE7,
        light: 0xFFFFFF,
        shadow: 0xA7A4A1,
        text: 0x101010,
        title_bg: 0xAE7249,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0xEFEBE7,
        title_inactive_fg: 0x101010,
        select_bg: 0xAE7249,
        select_fg: 0xFFFFFF,
        font: "Bitstream Vera Sans",
    },
};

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
