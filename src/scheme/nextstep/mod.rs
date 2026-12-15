//! NeXTSTEP 3.3: title and resize bars, the dock along the right edge,
//! miniwindows along the bottom, and the floating main menu.

pub mod appmenu;
pub mod config;
pub mod import;
pub mod tiff;
pub mod ufs;
pub mod wm;

use super::{Look, Scheme};

pub const SCHEME: Scheme = Scheme {
    id: "nextstep",
    name: "NeXTSTEP",
    nested_size: "1120x832",
    run: || {
        let mut w = wm::Wm::new()?;
        crate::desktop::publish(&SCHEME);
        w.run()?;
        Ok(w.restart)
    },
    import: |source| import::run(source, &config::data_dir()).map_err(|e| e.to_string()),
    wallpapers: None,
    data_dir: config::data_dir,
    icon_dirs: &[("apps", "tiff"), ("system", "tiff")],
    settings: || super::Settings { path: config::config_path(), template: config::default_text(), fonts: wm::ui_fonts() },
    look: Look {
        chrome: "nextstep",
        theme: "nextstep",
        desktop: 0x555555,
        face: 0xAAAAAA,
        light: 0xFFFFFF,
        shadow: 0x555555,
        text: 0x000000,
        title_bg: 0x000000,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0xAAAAAA,
        title_inactive_fg: 0x000000,
        select_bg: 0xFFFFFF,
        select_fg: 0x000000,
        font: "Helvetica",
    },
};
