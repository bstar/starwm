//! Mac OS X 10.5 Leopard: the translucent menu bar with the Apple menu,
//! Aqua windows with their traffic lights and deep shadows, and the Dock.

pub mod config;
pub mod import;
pub mod wm;

use super::{Look, Scheme};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/leopard", "STARWM_LEOPARD_DATA")
}

pub const SCHEME: Scheme = Scheme {
    id: "leopard",
    name: "Mac OS X Leopard",
    nested_size: "1440x900",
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
            "starwm: {} pieces of artwork, {} Dock images, {} icons, {} fonts and {} desktop pictures written to {}",
            s.art,
            s.dock,
            s.icons,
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
        chrome: "leopard",
        theme: "mac-os-x",
        desktop: 0x3A6EA5,
        face: 0xE8E8E8,
        light: 0xFFFFFF,
        shadow: 0x8E8E8E,
        text: 0x000000,
        title_bg: 0xB8B8B8,
        title_fg: 0x000000,
        title_inactive_bg: 0xE0E0E0,
        title_inactive_fg: 0x7F7F7F,
        select_bg: 0x3875D7,
        select_fg: 0xFFFFFF,
        font: "Lucida Grande",
    },
};
