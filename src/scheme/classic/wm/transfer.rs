//! Files onto the desktop: dropped there from a file manager (XDND,
//! through a proxy named on the root window and on the icons), or pasted
//! from the clipboard. They are copied, or moved, into the desktop folder.

use super::*;
use std::path::Path;

x11rb::atom_manager! {
    pub(super) DndAtoms: DndAtomsCookie {
        XdndAware,
        XdndProxy,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndSelection,
        XdndActionCopy,
        XdndActionMove,
        CLIPBOARD,
        UTF8_STRING,
        URI_LIST: b"text/uri-list",
        GNOME_FILES: b"x-special/gnome-copied-files",
        _STARWM_TRANSFER,
    }
}

const XDND_VERSION: u32 = 5;
/// Longer lists of files are not taken.
const LIMIT: u32 = 1 << 20;

pub(super) struct Dnd {
    win: Window,
    a: DndAtoms,
    /// The source of the drag over the desktop, and the action it asks.
    drag: Option<(Window, Atom)>,
    /// A conversion asked for: the targets still to try after this one,
    /// and the drop it is for, if it is one.
    pending: Option<(Vec<Atom>, Option<Drop>)>,
}

/// A drop under way: its source, the action, and the window the source
/// dropped on, which our answers name.
#[derive(Clone, Copy)]
struct Drop {
    source: Window,
    action: Atom,
    target: Window,
}

impl Wm {
    /// The window drops on the desktop go to, named as the root window's
    /// proxy.
    pub(super) fn create_dnd(&mut self) -> Res<()> {
        let a = DndAtoms::new(&self.conn)?.reply()?;
        let win = self.conn.generate_id()?;
        let aux = CreateWindowAux::new().override_redirect(1).event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.create_window(0, win, self.root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
        self.dnd = Some(Dnd { win, a, drag: None, pending: None });
        self.dnd_mark(win)?;
        self.dnd_mark(self.root)
    }

    /// Let drags find the desktop through `win`.
    pub(super) fn dnd_mark(&self, win: Window) -> Res<()> {
        let Some(d) = &self.dnd else { return Ok(()) };
        self.conn.change_property32(PropMode::REPLACE, win, d.a.XdndAware, AtomEnum::ATOM, &[XDND_VERSION])?;
        self.conn.change_property32(PropMode::REPLACE, win, d.a.XdndProxy, AtomEnum::WINDOW, &[d.win])?;
        Ok(())
    }

    fn dnd_send(&self, to: Window, kind: Atom, data: [u32; 5]) -> Res<()> {
        let ev = ClientMessageEvent::new(32, to, kind, data);
        self.conn.send_event(false, to, EventMask::NO_EVENT, ev)?;
        Ok(())
    }

    /// An XDND message; false if it is none.
    pub(super) fn dnd_message(&mut self, e: &ClientMessageEvent) -> Res<bool> {
        let Some(d) = &self.dnd else { return Ok(false) };
        let (a, me, t, l) = (d.a, d.win, e.type_, e.data.as_data32());
        let open = self.desk_dir.as_deref().is_some_and(Path::is_dir);
        // The source sends to our proxy, naming the window it found.
        let target = e.window;
        if t == a.XdndEnter {
            self.dnd.as_mut().unwrap().drag = Some((l[0], a.XdndActionCopy));
        } else if t == a.XdndPosition {
            let action = if l[4] == a.XdndActionMove { a.XdndActionMove } else { a.XdndActionCopy };
            self.dnd.as_mut().unwrap().drag = Some((l[0], action));
            self.dnd_send(l[0], a.XdndStatus, [target, u32::from(open), 0, 0, if open { action } else { NONE }])?;
        } else if t == a.XdndLeave {
            self.dnd.as_mut().unwrap().drag = None;
        } else if t == a.XdndDrop {
            let d = self.dnd.as_mut().unwrap();
            let action = d.drag.take().map_or(a.XdndActionCopy, |(_, act)| act);
            if !open {
                return self.dnd_send(l[0], a.XdndFinished, [target, 0, NONE, 0, 0]).map(|_| true);
            }
            d.pending = Some((Vec::new(), Some(Drop { source: l[0], action, target })));
            self.conn.convert_selection(me, a.XdndSelection, a.URI_LIST, a._STARWM_TRANSFER, l[2])?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// Something to paste onto the desktop: the clipboard has an owner.
    pub(super) fn can_paste(&self) -> bool {
        let Some(d) = &self.dnd else { return false };
        let owner = self.conn.get_selection_owner(d.a.CLIPBOARD).ok().and_then(|c| c.reply().ok());
        self.desk_dir.is_some() && owner.is_some_and(|o| o.owner != NONE)
    }

    /// Paste the files on the clipboard: as a file manager copies them,
    /// as a list of addresses, or as text naming them.
    pub(super) fn paste(&mut self) -> Res<()> {
        let Some(d) = &mut self.dnd else { return Ok(()) };
        let a = d.a;
        d.pending = Some((vec![a.URI_LIST, a.UTF8_STRING], None));
        self.conn.convert_selection(d.win, a.CLIPBOARD, a.GNOME_FILES, a._STARWM_TRANSFER, CURRENT_TIME)?;
        Ok(())
    }

    pub(super) fn selection_notify(&mut self, e: SelectionNotifyEvent) -> Res<()> {
        let Some(d) = &mut self.dnd else { return Ok(()) };
        if e.requestor != d.win {
            return Ok(());
        }
        let Some((mut rest, drop)) = d.pending.take() else { return Ok(()) };
        let (a, me) = (d.a, d.win);
        if e.property == NONE {
            if !rest.is_empty() {
                let next = rest.remove(0);
                d.pending = Some((rest, drop));
                self.conn.convert_selection(me, e.selection, next, a._STARWM_TRANSFER, e.time)?;
            } else if let Some(d) = drop {
                self.dnd_send(d.source, a.XdndFinished, [d.target, 0, NONE, 0, 0])?;
            }
            return Ok(());
        }
        let r = self.conn.get_property(true, me, e.property, AtomEnum::ANY, 0, LIMIT / 4)?.reply()?;
        let text = if r.format == 8 { String::from_utf8_lossy(&r.value).into_owned() } else { String::new() };
        let (cut, files) = file_list(&text, e.target == a.GNOME_FILES);
        let action = drop.map_or(a.XdndActionCopy, |d| d.action);
        let moving = cut || action == a.XdndActionMove;
        if let Some(dest) = self.desk_dir.clone() {
            bring(files.clone(), &dest, moving, self.era);
        }
        if let Some(d) = drop {
            let ok = !files.is_empty();
            self.dnd_send(d.source, a.XdndFinished, [d.target, u32::from(ok), if ok { action } else { NONE }, 0, 0])?;
        }
        Ok(())
    }
}

/// The files a transfer names, and whether they were cut rather than
/// copied. A file manager's own list starts with "copy" or "cut"; text
/// counts only where a line names a file that is there.
fn file_list(text: &str, gnome: bool) -> (bool, Vec<PathBuf>) {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).peekable();
    let mut cut = false;
    if gnome {
        match lines.peek() {
            Some(&"cut") => {
                cut = true;
                lines.next();
            }
            Some(&"copy") => {
                lines.next();
            }
            _ => {}
        }
    }
    let files = lines
        .filter_map(|l| match l.strip_prefix("file://") {
            // Past the host, which is empty or this machine's.
            Some(rest) => rest.find('/').map(|k| PathBuf::from(unescape(&rest[k..]))),
            None => l.starts_with('/').then(|| PathBuf::from(l)),
        })
        .filter(|p| p.exists())
        .collect();
    (cut, files)
}

/// An address's %XX escapes, undone.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).and_then(|&c| hex(c)), b.get(i + 2).and_then(|&c| hex(c))) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A name in `dir` for a copy of `name` that takes no other's place, in
/// the scheme's own words.
fn free_name(dir: &Path, name: &str, era: Era) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(k) if k > 0 => (&name[..k], &name[k..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| match (era, n) {
            (Era::Mac9, 1) => format!("{stem} copy{ext}"),
            (Era::Mac9, n) => format!("{stem} copy {n}{ext}"),
            (Era::Hoary, 1) => format!("{stem} (copy){ext}"),
            (Era::Hoary, n) => format!("{stem} (copy {n}){ext}"),
            (_, 1) => format!("Copy of {name}"),
            (_, n) => format!("Copy ({n}) of {name}"),
        })
        .find(|c| !dir.join(c).exists())
        .unwrap()
}

/// Copy or move the files into `dest`, in the background: the desktop
/// shows them when its folder changes.
fn bring(files: Vec<PathBuf>, dest: &Path, moving: bool, era: Era) {
    let dest = dest.to_path_buf();
    std::thread::spawn(move || {
        for f in files {
            let Some(name) = f.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let here = f.parent() == Some(dest.as_path());
            if here && moving {
                continue;
            }
            let to = dest.join(free_name(&dest, &name, era));
            let (cmd, flags) = if moving { ("mv", "-n") } else { ("cp", "-a") };
            let st = std::process::Command::new(cmd).arg(flags).arg("--").arg(&f).arg(&to).status();
            if !st.is_ok_and(|s| s.success()) {
                eprintln!("starwm: {cmd} {} {}: failed", f.display(), to.display());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let dir = std::env::temp_dir();
        let d = dir.display().to_string();
        let (cut, files) = file_list(&format!("cut\nfile://{}\n", d.replace(' ', "%20")), true);
        assert!(cut);
        assert_eq!(files, vec![dir.clone()]);
        let (cut, files) = file_list(&format!("# x\r\nfile://localhost{d}\r\nhttp://example.com/\r\n"), false);
        assert!(!cut);
        assert_eq!(files, vec![dir.clone()]);
        assert!(file_list("just some words", false).1.is_empty());
        assert_eq!(unescape("/a%20b%C3%A9"), "/a bé");
    }

    #[test]
    fn copies_are_named() {
        let dir = std::env::temp_dir().join(format!("starwm-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "").unwrap();
        assert_eq!(free_name(&dir, "b.txt", Era::Mac9), "b.txt");
        assert_eq!(free_name(&dir, "a.txt", Era::Mac9), "a copy.txt");
        assert_eq!(free_name(&dir, "a.txt", Era::Win98), "Copy of a.txt");
        std::fs::write(dir.join("a copy.txt"), "").unwrap();
        assert_eq!(free_name(&dir, "a.txt", Era::Mac9), "a copy 2.txt");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
