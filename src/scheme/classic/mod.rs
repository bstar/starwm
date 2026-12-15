//! Classic Windows: 3.11, 98, NT 4.0 and XP. One window manager draws
//! them all, in the colours and metrics of each and with each one's shell:
//! the Program Manager of 3.x, the taskbar and Start menu of 98 and NT.

pub mod config;
pub mod desk;
pub mod import;
pub mod paint;
pub mod wm;

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Era {
    Win31,
    Win98,
    Nt4,
    /// Ubuntu 5.04's GNOME 2.10: Metacity's Human frames, the two panels
    /// and their menus.
    Hoary,
    /// Windows XP: Luna, its taskbar and its two-column Start menu.
    Xp,
    /// Mac OS 9.2: Platinum, the menu bar and the Finder's desktop.
    Mac9,
    /// SUSE Linux 9.3's KDE 3.4: Plastik frames, the kicker panel and its
    /// K menu.
    Suse,
}

impl Era {
    pub fn id(self) -> &'static str {
        match self {
            Era::Win31 => "win311",
            Era::Win98 => "win98",
            Era::Nt4 => "winnt4",
            Era::Hoary => "hoary",
            Era::Xp => "winxp",
            Era::Mac9 => "macos9",
            Era::Suse => "suse",
        }
    }

    pub fn data_dir(self) -> PathBuf {
        match self {
            Era::Win31 => crate::config::data_dir("starwm/win311", "STARWM_WIN311_DATA"),
            Era::Win98 => crate::config::data_dir("starwm/win98", "STARWM_WIN98_DATA"),
            Era::Hoary => crate::scheme::gnome::data_dir(),
            Era::Suse => crate::scheme::suse::data_dir(),
            Era::Xp => crate::config::data_dir("starwm/winxp", "STARWM_WINXP_DATA"),
            Era::Mac9 => crate::config::data_dir("starwm/macos9", "STARWM_MACOS9_DATA"),
            // NT 4.0's shell is Windows 95's, and so is its artwork: without
            // an import of its own it takes Windows 98's.
            Era::Nt4 => {
                let own = self.import_dir();
                if own.join("fonts").is_dir() {
                    own
                } else {
                    Era::Win98.data_dir()
                }
            }
        }
    }

    /// Where `starwm import` writes: always the era's own directory.
    pub fn import_dir(self) -> PathBuf {
        match self {
            Era::Nt4 => crate::config::data_dir("starwm/winnt4", "STARWM_WINNT4_DATA"),
            _ => self.data_dir(),
        }
    }
}

fn import(era: Era, source: &std::path::Path) -> Result<(), String> {
    let dest = era.import_dir();
    if era == Era::Mac9 {
        let s = crate::scheme::macos9::import::run(source, &dest).map_err(|e| e.to_string())?;
        println!("starwm: {} fonts, {} icons and {} backgrounds written to {}", s.fonts, s.icons, s.backgrounds, dest.display());
        for line in &s.skipped {
            eprintln!("starwm: skipped {line}");
        }
        return Ok(());
    }

    let s = import::run(era, source, &dest).map_err(|e| e.to_string())?;
    println!(
        "starwm: {} fonts, {} cursors, {} icons, {} bitmaps and {} wallpapers written to {}",
        s.fonts,
        s.cursors,
        s.icons,
        s.bitmaps,
        s.backgrounds,
        dest.display()
    );
    for line in &s.skipped {
        eprintln!("starwm: skipped {line}");
    }
    Ok(())
}

fn wallpapers(era: Era, source: &std::path::Path) -> Result<(), String> {
    let dest = era.import_dir();
    let n = import::wallpapers(source, &dest).map_err(|e| e.to_string())?;
    println!("starwm: {n} wallpapers from {} written to {}", source.display(), dest.display());
    Ok(())
}

pub const WIN311: super::Scheme = super::Scheme {
    id: "win311",
    name: "Windows for Workgroups 3.11",
    nested_size: "1024x768",
    run: || {
        let mut w = wm::Wm::new(Era::Win31)?;
        crate::desktop::publish(&WIN311);
        w.run()?;
        Ok(w.restart)
    },
    import: |s| import(Era::Win31, s),
    wallpapers: Some(|s| wallpapers(Era::Win31, s)),
    data_dir: || Era::Win31.data_dir(),
    icon_dirs: &[("icons", "png"), ("backgrounds", "png")],
    settings: || super::Settings { path: config::config_path(Era::Win31), template: config::default_text(Era::Win31), fonts: wm::ui_fonts(Era::Win31) },
    look: super::Look {
        chrome: "win311",
        theme: "windows-311",
        desktop: 0xC0C0C0,
        face: 0xC0C0C0,
        light: 0xFFFFFF,
        shadow: 0x808080,
        text: 0x000000,
        title_bg: 0x000080,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0xFFFFFF,
        title_inactive_fg: 0x000000,
        select_bg: 0x000080,
        select_fg: 0xFFFFFF,
        font: "System",
    },
};

pub const WIN98: super::Scheme = super::Scheme {
    id: "win98",
    name: "Windows 98",
    nested_size: "1024x768",
    run: || {
        let mut w = wm::Wm::new(Era::Win98)?;
        crate::desktop::publish(&WIN98);
        w.run()?;
        Ok(w.restart)
    },
    import: |s| import(Era::Win98, s),
    wallpapers: Some(|s| wallpapers(Era::Win98, s)),
    data_dir: || Era::Win98.data_dir(),
    icon_dirs: &[("icons", "png"), ("backgrounds", "png")],
    settings: || super::Settings { path: config::config_path(Era::Win98), template: config::default_text(Era::Win98), fonts: wm::ui_fonts(Era::Win98) },
    look: super::Look {
        chrome: "win98",
        theme: "windows-98",
        desktop: 0x008080,
        face: 0xC0C0C0,
        light: 0xFFFFFF,
        shadow: 0x808080,
        text: 0x000000,
        title_bg: 0x000080,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0x808080,
        title_inactive_fg: 0xC0C0C0,
        select_bg: 0x000080,
        select_fg: 0xFFFFFF,
        font: "MS Sans Serif",
    },
};

pub const WINNT4: super::Scheme = super::Scheme {
    id: "winnt4",
    name: "Windows NT 4.0",
    nested_size: "1024x768",
    run: || {
        let mut w = wm::Wm::new(Era::Nt4)?;
        crate::desktop::publish(&WINNT4);
        w.run()?;
        Ok(w.restart)
    },
    import: |s| import(Era::Nt4, s),
    wallpapers: Some(|s| wallpapers(Era::Nt4, s)),
    data_dir: || Era::Nt4.data_dir(),
    icon_dirs: &[("icons", "png"), ("backgrounds", "png")],
    settings: || super::Settings { path: config::config_path(Era::Nt4), template: config::default_text(Era::Nt4), fonts: wm::ui_fonts(Era::Nt4) },
    look: super::Look {
        chrome: "winnt4",
        theme: "windows-nt4",
        desktop: 0x008080,
        face: 0xC0C0C0,
        light: 0xFFFFFF,
        shadow: 0x808080,
        text: 0x000000,
        title_bg: 0x000080,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0x808080,
        title_inactive_fg: 0xC0C0C0,
        select_bg: 0x000080,
        select_fg: 0xFFFFFF,
        font: "MS Sans Serif",
    },
};

pub const WINXP: super::Scheme = super::Scheme {
    id: "winxp",
    name: "Windows XP",
    nested_size: "1024x768",
    run: || {
        let mut w = wm::Wm::new(Era::Xp)?;
        crate::desktop::publish(&WINXP);
        w.run()?;
        Ok(w.restart)
    },
    import: |s| import(Era::Xp, s),
    wallpapers: None,
    data_dir: || Era::Xp.data_dir(),
    icon_dirs: &[("icons", "png"), ("backgrounds", "jpg"), ("backgrounds", "png"), ("usertiles", "png")],
    settings: || super::Settings { path: config::config_path(Era::Xp), template: config::default_text(Era::Xp), fonts: wm::ui_fonts(Era::Xp) },
    look: super::Look {
        chrome: "winxp",
        theme: "windows-xp",
        desktop: 0x004E98,
        face: 0xECE9D8,
        light: 0xFFFFFF,
        shadow: 0xACA899,
        text: 0x000000,
        title_bg: 0x0054E3,
        title_fg: 0xFFFFFF,
        title_inactive_bg: 0x7A96DF,
        title_inactive_fg: 0xD8E4F8,
        select_bg: 0x316AC5,
        select_fg: 0xFFFFFF,
        font: "Tahoma",
    },
};

pub const MACOS9: super::Scheme = super::Scheme {
    id: "macos9",
    name: "Mac OS 9",
    nested_size: "1024x768",
    run: || {
        let mut w = wm::Wm::new(Era::Mac9)?;
        crate::desktop::publish(&MACOS9);
        w.run()?;
        Ok(w.restart)
    },
    import: |s| import(Era::Mac9, s),
    wallpapers: None,
    data_dir: || Era::Mac9.data_dir(),
    icon_dirs: &[("icons", "png"), ("backgrounds", "jpg"), ("backgrounds", "png")],
    settings: || super::Settings { path: config::config_path(Era::Mac9), template: config::default_text(Era::Mac9), fonts: wm::ui_fonts(Era::Mac9) },
    look: super::Look {
        chrome: "macos9",
        theme: "mac-os-9",
        desktop: 0x31427B,
        face: 0xDEDEDE,
        light: 0xFFFFFF,
        shadow: 0x9C9C9C,
        text: 0x000000,
        title_bg: 0xCECECE,
        title_fg: 0x000000,
        title_inactive_bg: 0xDEDEDE,
        title_inactive_fg: 0x8C8C8C,
        select_bg: 0x00639C,
        select_fg: 0xFFFFFF,
        font: "Charcoal",
    },
};
