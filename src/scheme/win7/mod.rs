//! Windows 7: Aero glass frames, the taskbar and its Start button, and the
//! Start menu.

pub mod comp;
pub mod config;
pub mod import;
pub mod paint;
pub mod wm;

use super::{Look, Scheme};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/win7", "STARWM_WIN7_DATA")
}

pub const SCHEME: Scheme = Scheme {
    id: "win7",
    name: "Windows 7",
    nested_size: "1366x768",
    run: || {
        let mut w = wm::Wm::new()?;
        crate::desktop::publish(&SCHEME);
        w.run()?;
        Ok(w.restart)
    },
    import: |source| {
        let dest = data_dir();
        let s = import::run(source, &dest).map_err(|e| e.to_string())?;
        println!(
            "starwm: {} theme images, {} icons, {} cursors, {} fonts and {} backgrounds written to {}",
            s.theme_images,
            s.icons,
            s.cursors,
            s.fonts,
            s.backgrounds,
            dest.display()
        );
        for line in &s.skipped {
            eprintln!("starwm: skipped {line}");
        }
        Ok(())
    },
    wallpapers: None,
    data_dir,
    icon_dirs: &[("icons", "png"), ("backgrounds", "jpg")],
    settings: || super::Settings { path: config::config_path(), template: config::default_text(), fonts: wm::ui_fonts() },
    look: Look {
        chrome: "win7",
        theme: "windows-7",
        desktop: 0x1E5B8F,
        face: 0xF0F0F0,
        light: 0xFFFFFF,
        shadow: 0xA0A0A0,
        text: 0x000000,
        title_bg: 0x74B8FC,
        title_fg: 0x000000,
        title_inactive_bg: 0xB9D1EA,
        title_inactive_fg: 0x434E54,
        select_bg: 0x3399FF,
        select_fg: 0xFFFFFF,
        font: "Segoe UI",
    },
};
