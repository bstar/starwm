//! OS/2 Warp 4: the Workplace Shell's desktop objects, the WarpCenter bar
//! along the top, and pop-up menus.

pub mod config;
pub mod import;
pub mod wm;

use super::{Look, Scheme};

pub const SCHEME: Scheme = Scheme {
    id: "warp",
    name: "OS/2 Warp 4",
    nested_size: "1024x768",
    run: || {
        let mut w = wm::Wm::new()?;
        crate::desktop::publish(&SCHEME);
        w.run()?;
        Ok(w.restart)
    },
    import: |source| {
        let dest = config::data_dir();
        let s = import::run(source, &dest).map_err(|e| e.to_string())?;
        println!(
            "starwm: {} icons, {} bitmaps, {} fonts and {} backgrounds written to {}",
            s.icons,
            s.bitmaps,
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
    data_dir: config::data_dir,
    icon_dirs: &[("icons", "png"), ("backgrounds", "png")],
    settings: || super::Settings { path: config::config_path(), template: config::default_text(), fonts: wm::ui_fonts() },
    look: Look {
        chrome: "warp",
        theme: "os2-warp",
        desktop: 0x1C3F6E,
        face: 0xCCCCCC,
        light: 0xFFFFFF,
        shadow: 0x808080,
        text: 0x000000,
        title_bg: 0x2800AA,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0x808080,
        title_inactive_fg: 0xCCCCCC,
        select_bg: 0x808080,
        select_fg: 0xFFFFFF,
        font: "WarpSans",
    },
};
