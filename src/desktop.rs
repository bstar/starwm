//! Telling STAR programs which desktop they are on.
//!
//! While a scheme runs, `$XDG_STATE_HOME/star/desktop/<display>.toml` says
//! which one and what it looks like, and a STAR program that follows the
//! system theme (`theme = "system"`) dresses itself to match: the scheme's
//! STAR theme, its chrome, its palette. The file is starcore's
//! (`starcore::desktop` reads it); this side only writes it. A switch rewrites
//! it under the same pid, and a final exit removes it. A file left behind by a
//! crash names a pid that is gone, and readers ignore it.
//!
//! Writing a small file once per start costs nothing while the desktop runs,
//! and lets readers notice a switch with one `stat` of a file they already
//! know about, rather than a connection to the window manager.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::scheme::Scheme;

/// The file for `$DISPLAY`: `:12` is `12.toml`, `host:10.0` is `host_10.toml`.
/// The screen number is left out, since the scheme is the same on every
/// screen of a display.
fn path() -> Option<PathBuf> {
    let display = std::env::var("DISPLAY").ok()?;
    let name = key(&display)?;
    Some(crate::config::state_home().join("star/desktop").join(format!("{name}.toml")))
}

fn key(display: &str) -> Option<String> {
    let (host, rest) = display.rsplit_once(':')?;
    let number = rest.split('.').next().filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))?;
    let host: String = host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    Some(if host.is_empty() { number.to_string() } else { format!("{host}_{number}") })
}

fn render(s: &Scheme, display: &str, pid: u32) -> String {
    let l = &s.look;
    let mut t = String::new();
    let _ = writeln!(t, "# Written by starwm while it runs; read by starcore::desktop.");
    let _ = writeln!(t, "scheme = {:?}\nname = {:?}\nchrome = {:?}\ntheme = {:?}\nfont = {:?}", s.id, s.name, l.chrome, l.theme, l.font);
    let _ = writeln!(t, "display = {display:?}\npid = {pid}\n\n[palette]");
    for (k, v) in [
        ("desktop", l.desktop),
        ("face", l.face),
        ("light", l.light),
        ("shadow", l.shadow),
        ("text", l.text),
        ("title", l.title_bg),
        ("title_text", l.title_fg),
        ("title_inactive", l.title_inactive_bg),
        ("title_inactive_text", l.title_inactive_fg),
        ("select", l.select_bg),
        ("select_text", l.select_fg),
    ] {
        let _ = writeln!(t, "{k} = \"#{v:06x}\"");
    }
    t
}

/// Say that `s` is running. Best effort: a desktop that cannot write its
/// state directory still works, its STAR programs just keep their own looks.
pub fn publish(s: &Scheme) {
    let (Some(path), Ok(display)) = (path(), std::env::var("DISPLAY")) else { return };
    let text = render(s, &display, std::process::id());
    let tmp = path.with_extension("toml.tmp");
    // Renamed into place, so a reader never sees half a file.
    let wrote = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&tmp, text)).and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = wrote {
        eprintln!("starwm: cannot write {}: {e}", path.display());
    }
}

/// Say that no scheme runs any longer.
pub fn withdraw() {
    if let Some(path) = path() {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_display_names_its_file() {
        assert_eq!(key(":12").as_deref(), Some("12"));
        assert_eq!(key(":0.1").as_deref(), Some("0"));
        assert_eq!(key("localhost:10.0").as_deref(), Some("localhost_10"));
        assert_eq!(key("/tmp/.X11-unix/X0:0").as_deref(), Some("_tmp_.X11-unix_X0_0"));
        assert_eq!(key("wayland-1"), None);
        assert_eq!(key(":x"), None);
    }

    #[test]
    fn every_scheme_publishes_a_complete_file() {
        for s in crate::scheme::SCHEMES {
            let t = render(s, ":3", 42);
            assert!(t.contains(&format!("scheme = \"{}\"\n", s.id)), "{t}");
            assert!(t.contains("display = \":3\"\npid = 42\n"), "{t}");
            let colours = t.lines().skip_while(|l| *l != "[palette]").skip(1);
            assert_eq!(colours.filter(|l| l.len() == "x = \"#000000\"".len() + l.find(' ').unwrap() - 1).count(), 11, "{t}");
        }
    }
}
