//! KDE 3.4 as SUSE Linux 9.3 shipped it: Plastik window frames, the Kicker
//! panel along the bottom with the green Geeko where the K button was, the
//! K menu, and KDesktop's icons on SUSE's blue wallpaper.

pub mod import;

use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/suse", "STARWM_SUSE_DATA")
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

pub const SUSE: super::Scheme = super::Scheme {
    id: "suse",
    name: "SUSE Linux 9.3",
    nested_size: "1024x768",
    run: || {
        let mut w = super::classic::wm::Wm::new(super::classic::Era::Suse)?;
        crate::desktop::publish(&SUSE);
        w.run()?;
        Ok(w.restart)
    },
    import,
    wallpapers: None,
    data_dir,
    icon_dirs: &[("icons", "png"), ("backgrounds", "png")],
    settings: || { use super::classic::{config, wm, Era}; super::Settings { path: config::config_path(Era::Suse), template: config::default_text(Era::Suse), fonts: wm::ui_fonts(Era::Suse) } },
    // SuSE.kcsrc, SUSE's KDE colours.
    look: super::Look {
        chrome: "suse",
        theme: "suse-kde",
        desktop: 0x415A9C,
        face: 0xEEEEEE,
        light: 0xFFFFFF,
        shadow: 0x848484,
        text: 0x000000,
        title_bg: 0x5281CD,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0xEEEEEE,
        title_inactive_fg: 0x000000,
        select_bg: 0x447BCD,
        select_fg: 0xFFFFFF,
        font: "Bitstream Vera Sans",
    },
};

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
