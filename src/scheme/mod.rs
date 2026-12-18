//! Schemes: the desktops this window manager can be.
//!
//! A scheme is one period desktop -- its frames, its menus, its dock or
//! taskbar or desktop icons, its fonts and its importer for the originals.
//! Exactly one runs at a time. Switching scheme hands every window back to
//! the X server and starts the other one in place, the same way `starwm
//! restart` does, so the windows stay open and only one scheme's pictures
//! and fonts are ever in memory.
//!
//! Adding a desktop (Amiga Workbench, Windows 3.11, 98 or 2000, CDE, early
//! GNOME) is one more module here and one more line in [`SCHEMES`].

pub mod classic;
pub mod gnome;
pub mod suse;
pub mod leopard;
pub mod macos9;
pub mod nextstep;
pub mod playtronics;
pub mod rootless;
pub mod warp;
pub mod win7;

use std::error::Error;
use std::path::{Path, PathBuf};

/// Whether the window manager wants to be started again (`true`) or is done.
pub type Outcome = Result<bool, Box<dyn Error>>;

pub struct Scheme {
    /// What the config, the command line and STAR programs call it.
    pub id: &'static str,
    /// What a person calls it.
    pub name: &'static str,
    /// The X screen `starwm nested` makes when given no size.
    pub nested_size: &'static str,
    /// Manage `$DISPLAY` until told to stop.
    pub run: fn() -> Outcome,
    /// Copy the originals out of a disk image the user supplies.
    pub import: fn(&Path) -> Result<(), String>,
    /// Copy only the wallpapers out of another source, such as an
    /// installed copy that has more than the setup disks.
    pub wallpapers: Option<fn(&Path) -> Result<(), String>>,
    pub data_dir: fn() -> PathBuf,
    /// Where imported pictures are kept (directory, file extension), for
    /// `starwm icons`.
    pub icon_dirs: &'static [(&'static str, &'static str)],
    pub look: Look,
    /// What `starwm settings` needs to edit it, read only when asked for.
    pub settings: fn() -> Settings,
}

/// A scheme's config file, the template that documents it, and the regular
/// and the bold face of its dialogs.
pub struct Settings {
    pub path: PathBuf,
    pub template: String,
    pub fonts: (crate::bdf::Font, crate::bdf::Font),
}

/// The scheme's colours and face in terms any program can use, published to
/// STAR programs so their own chrome matches the desktop (see `desktop`).
/// Colours are 0xRRGGBB.
pub struct Look {
    /// The chrome STAR programs draw for it.
    pub chrome: &'static str,
    /// The STAR theme that dresses a program to match.
    pub theme: &'static str,
    pub desktop: u32,
    /// Dialogs, menus and buttons.
    pub face: u32,
    /// The lit and the shaded edge of a raised face.
    pub light: u32,
    pub shadow: u32,
    pub text: u32,
    pub title_bg: u32,
    pub title_fg: u32,
    pub title_inactive_bg: u32,
    pub title_inactive_fg: u32,
    pub select_bg: u32,
    pub select_fg: u32,
    /// The face of its screen font.
    pub font: &'static str,
}

pub const SCHEMES: &[Scheme] = &[nextstep::SCHEME, warp::SCHEME, win7::SCHEME, leopard::SCHEME, classic::WIN311, classic::WIN98, classic::WINNT4, classic::WINXP, classic::MACOS9, gnome::HOARY, suse::SUSE, playtronics::SCHEME];

pub const DEFAULT: &str = "nextstep";

pub fn find(id: &str) -> Option<&'static Scheme> {
    let id = id.trim().to_lowercase();
    // The names the two used to go by as programs of their own.
    let id = match id.as_str() {
        "next" | "nextwm" => "nextstep",
        "os2" | "os2-warp" | "warpwm" => "warp",
        "windows7" | "windows-7" | "aero" => "win7",
        "macosx" | "mac-os-x" | "osx" | "mac" | "aqua" | "10.5" => "leopard",
        "win31" | "win3" | "windows-3.11" | "3.11" | "wfw" | "wfw311" => "win311",
        "ubuntu" | "gnome" | "human" | "5.04" | "ubuntu-5.04" => "hoary",
        "kde" | "kde3" | "9.3" | "suse-9.3" | "suse93" | "plastik" => "suse",
        "os9" | "mac9" | "macos-9" | "9.2" | "platinum" => "macos9",

        other => other,
    };
    SCHEMES.iter().find(|s| s.id == id)
}

/// The file holding the scheme to start with: the one last chosen.
fn choice_path() -> PathBuf {
    crate::config::state_home().join("starwm/scheme")
}

/// The scheme last chosen, or the default.
pub fn chosen() -> &'static Scheme {
    std::fs::read_to_string(choice_path()).ok().and_then(|s| find(&s)).unwrap_or_else(|| find(DEFAULT).unwrap())
}

/// Remember `s` as the scheme to start with.
pub fn choose(s: &Scheme) -> std::io::Result<()> {
    let path = choice_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{}\n", s.id))
}

/// The schemes, for a desktop's menu: (id, name, whether it is the one
/// running). Playtronics is among them where it can be switched to.
pub fn menu(running: &str) -> impl Iterator<Item = (&'static str, &'static str, bool)> + '_ {
    let all = playtronics::offered();
    SCHEMES.iter().filter(move |s| all || s.id != playtronics::ID).map(move |s| (s.id, s.name, s.id == running))
}

/// The shell command that opens the settings window for scheme `id`,
/// for a desktop's menu to run.
pub fn settings_command(id: &str) -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "starwm".into());
    format!("'{}' settings {id}", exe.replace('\'', "'\\''"))
}

/// Remember `id` as the scheme to run, so that the restart that follows
/// starts it.
pub fn switch(id: &str) -> bool {
    match find(id).map(choose) {
        Some(Ok(())) => true,
        Some(Err(e)) => {
            eprintln!("starwm: cannot remember the scheme: {e}");
            false
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scheme_is_found_by_its_id_and_ids_are_distinct() {
        for s in SCHEMES {
            assert_eq!(find(s.id).map(|f| f.id), Some(s.id));
            assert_eq!(SCHEMES.iter().filter(|o| o.id == s.id).count(), 1);
        }
        assert!(find(DEFAULT).is_some());
        assert_eq!(find("OS2-Warp").map(|s| s.id), Some("warp"));
        assert!(find("amiga").is_none());
    }
}
