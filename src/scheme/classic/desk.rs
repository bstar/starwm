//! Files on the desktop: the icons of a folder's files, laid out after the
//! configuration's objects. The folder is STAR/WM's own desktop, shared by
//! every scheme that shows one, or the session's (`~/Desktop`), or any
//! other.

use super::config::Object;
use super::Era;
use crate::apps;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Which folder the desktop shows.
#[derive(Clone, Debug, PartialEq)]
pub enum DeskDir {
    /// `$XDG_DATA_HOME/starwm/Desktop`, the desktop of every scheme.
    Starwm,
    /// The session's desktop: XDG_DESKTOP_DIR, else `~/Desktop`.
    Xdg,
    /// No files: only the configuration's icons.
    None,
    Path(PathBuf),
}

impl DeskDir {
    pub fn parse(v: &str) -> Option<DeskDir> {
        Some(match v {
            "starwm" => DeskDir::Starwm,
            "xdg" => DeskDir::Xdg,
            "none" => DeskDir::None,
            "" => return None,
            p => DeskDir::Path(expand(p)),
        })
    }

    /// As the config file writes it.
    pub fn key(&self) -> String {
        match self {
            DeskDir::Starwm => "starwm".into(),
            DeskDir::Xdg => "xdg".into(),
            DeskDir::None => "none".into(),
            DeskDir::Path(p) => p.display().to_string(),
        }
    }

    /// The folder, made if it is STAR/WM's own and missing.
    pub fn path(&self) -> Option<PathBuf> {
        match self {
            DeskDir::Starwm => {
                let p = crate::config::data_dir("starwm", "STARWM_DESKTOP_DIR").join("Desktop");
                std::fs::create_dir_all(&p).ok()?;
                Some(p)
            }
            DeskDir::Xdg => Some(xdg_desktop()),
            DeskDir::None => None,
            DeskDir::Path(p) => Some(p.clone()),
        }
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

/// `~/x` and `$HOME/x` as paths.
fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/").or_else(|| p.strip_prefix("$HOME/")) {
        Some(rest) => home().join(rest),
        None if p == "~" => home(),
        None => PathBuf::from(p),
    }
}

/// XDG_DESKTOP_DIR from `user-dirs.dirs`, else `~/Desktop`.
fn xdg_desktop() -> PathBuf {
    let conf = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    let text = std::fs::read_to_string(conf.join("user-dirs.dirs")).unwrap_or_default();
    user_dirs_desktop(&text).unwrap_or_else(|| home().join("Desktop"))
}

fn user_dirs_desktop(text: &str) -> Option<PathBuf> {
    let line = text.lines().map(str::trim).find(|l| l.starts_with("XDG_DESKTOP_DIR="))?;
    let v = line["XDG_DESKTOP_DIR=".len()..].trim_matches('"');
    (!v.is_empty()).then(|| expand(v))
}

/// Where the files dragged on a scheme's desktop were put, by path: kept
/// in `$XDG_STATE_HOME/starwm/desktop-ID`, a line "X Y PATH" each.
fn places_file(scheme: &str) -> PathBuf {
    crate::config::state_home().join("starwm").join(format!("desktop-{scheme}"))
}

pub fn load_places(scheme: &str) -> HashMap<PathBuf, (i32, i32)> {
    parse_places(&std::fs::read_to_string(places_file(scheme)).unwrap_or_default())
}

fn parse_places(text: &str) -> HashMap<PathBuf, (i32, i32)> {
    let mut m = HashMap::new();
    for line in text.lines() {
        let mut f = line.splitn(3, ' ');
        let (Some(x), Some(y), Some(p)) = (f.next(), f.next(), f.next()) else { continue };
        if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
            m.insert(PathBuf::from(p), (x, y));
        }
    }
    m
}

/// Remember where a file was put; forget the files no longer there.
pub fn save_place(scheme: &str, path: &Path, at: (i32, i32)) {
    let mut m = load_places(scheme);
    m.retain(|p, _| p.exists());
    m.insert(path.to_path_buf(), at);
    let mut lines: Vec<String> = m.iter().map(|(p, (x, y))| format!("{x} {y} {}", p.display())).collect();
    lines.sort();
    let file = places_file(scheme);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, lines.join("\n") + "\n");
}

/// When the folder last changed: a file came, went or was renamed.
pub fn stamp(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|m| m.modified()).ok()
}

/// What a file is, for its icon.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Folder,
    Program,
    Text,
    Document,
    Picture,
    Sound,
    Video,
    Pdf,
    Web,
    Other,
}

fn kind(path: &Path, dir: bool) -> Kind {
    if dir {
        return Kind::Folder;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "txt" | "md" | "log" | "ini" | "conf" | "cfg" | "nfo" | "csv" | "json" | "toml" | "yaml" | "yml" | "rs" | "c" | "h" | "py" | "sh" => Kind::Text,
        "doc" | "docx" | "rtf" | "odt" | "wri" => Kind::Document,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "svg" | "ico" | "xcf" => Kind::Picture,
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "opus" | "mid" | "midi" => Kind::Sound,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "mpg" | "mpeg" | "wmv" | "m4v" => Kind::Video,
        "pdf" => Kind::Pdf,
        "html" | "htm" | "url" => Kind::Web,
        "exe" | "appimage" => Kind::Program,
        _ => {
            use std::os::unix::fs::PermissionsExt;
            let exec = std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
            if exec {
                Kind::Program
            } else {
                Kind::Other
            }
        }
    }
}

/// The icons a kind of file wears in an era, best first; the era's plain
/// document is the last resort.
fn icons(era: Era, k: Kind) -> &'static [&'static str] {
    if era == Era::Mac9 {
        return match k {
            Kind::Folder => &["folder"],
            Kind::Program => &["application"],
            _ => &["document"],
        };
    }
    if era == Era::Hoary {

        return match k {
            Kind::Folder => &["gnome-fs-directory"],
            Kind::Program => &["gnome-fs-executable", "gnome-mime-application-x-executable"],
            Kind::Text => &["gnome-mime-text", "gnome-fs-regular"],
            Kind::Document => &["gnome-mime-application-rtf", "gnome-mime-text", "gnome-fs-regular"],
            Kind::Picture => &["gnome-mime-image", "gnome-fs-regular"],
            Kind::Sound => &["gnome-mime-audio", "gnome-fs-regular"],
            Kind::Video => &["gnome-mime-video", "gnome-fs-regular"],
            Kind::Pdf => &["gnome-mime-application-pdf", "gnome-fs-regular"],
            Kind::Web => &["gnome-mime-text-html", "gnome-fs-regular"],
            Kind::Other => &["gnome-fs-regular"],
        };
    }
    // Windows: the shell's folder, program and document (shell32 4, 3,
    // 1), and the documents of the programs that open each kind.
    match k {
        Kind::Folder => &["shell32-4"],
        Kind::Program => &["shell32-3"],
        Kind::Text if era == Era::Xp => &["shell32-152", "notepad-2", "shell32-1"],
        Kind::Text => &["notepad-2", "shell32-1"],
        Kind::Document if era == Era::Xp => &["shell32-2", "wordpad-128", "shell32-1"],
        Kind::Document => &["wordpad-154", "shell32-1"],
        Kind::Picture => &["mspaint-3", "shell32-1"],
        Kind::Sound if era == Era::Xp => &["shell32-225", "wmplayer-120", "shell32-1"],
        Kind::Video if era == Era::Xp => &["wmplayer-120", "shell32-1"],
        Kind::Sound | Kind::Video => &["mplayer-11", "shell32-1"],
        Kind::Web => &["iexplore-32528", "shell32-1"],
        Kind::Pdf | Kind::Other => &["shell32-1"],
    }
}

/// A file of the desktop, as an object: its icon (or the icons to try),
/// its name, and what opens it.
pub struct File {
    pub path: PathBuf,
    pub object: Object,
    /// Icons to try in order when `object.icon` is not one there is.
    pub fallback: &'static [&'static str],
}

/// The files of a folder, folders first, then by name; hidden ones left
/// out. A desktop entry shows as its program: its name, icon and command.
pub fn scan(dir: &Path, era: Era) -> Vec<File> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(bool, String, File)> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = e.path();
        let is_dir = path.is_dir();
        let open = format!("@open {}", path.display());
        let (object, fallback) = match launcher(&path) {
            Some(app) => {
                let mut cmd = apps::command_line(&app.exec);
                if app.terminal {
                    if let Some((t, _)) = crate::config::first(crate::config::TERMINALS) {
                        cmd = format!("{t} -e {cmd}");
                    }
                }
                let classes = if app.wm_class.is_empty() { Vec::new() } else { vec![app.wm_class.to_lowercase()] };
                (Object { icon: app.icon, title: app.name, classes, command: cmd }, icons(era, Kind::Program))
            }
            None => {
                let list = icons(era, kind(&path, is_dir));
                (Object { icon: list[0].to_string(), title: name.clone(), classes: Vec::new(), command: open }, list)
            }
        };
        files.push((!is_dir, name.to_lowercase(), File { path, object, fallback }));
    }
    files.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    files.into_iter().map(|f| f.2).collect()
}

/// A `.desktop` file that starts a program.
fn launcher(path: &Path) -> Option<apps::App> {
    if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
        return None;
    }
    apps::parse_desktop(&std::fs::read_to_string(path).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_choice_of_folder() {
        assert_eq!(DeskDir::parse("starwm"), Some(DeskDir::Starwm));
        assert_eq!(DeskDir::parse("xdg"), Some(DeskDir::Xdg));
        assert_eq!(DeskDir::parse("none"), Some(DeskDir::None));
        assert_eq!(DeskDir::parse("/srv/x"), Some(DeskDir::Path("/srv/x".into())));
        assert_eq!(DeskDir::parse(""), None);
        assert_eq!(DeskDir::parse("/srv/x").unwrap().key(), "/srv/x");
    }

    #[test]
    fn reads_places_with_spaces_in_paths() {
        let m = parse_places("10 20 /home/u/My File.txt\nbad line\n-4 7 /x\n");
        assert_eq!(m.get(Path::new("/home/u/My File.txt")), Some(&(10, 20)));
        assert_eq!(m.get(Path::new("/x")), Some(&(-4, 7)));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn reads_the_desktop_of_user_dirs() {
        let home = home();
        let text = "# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DESKTOP_DIR=\"$HOME/Bureau\"\n";
        assert_eq!(user_dirs_desktop(text), Some(home.join("Bureau")));
        assert_eq!(user_dirs_desktop("XDG_MUSIC_DIR=\"$HOME/Music\"\n"), None);
    }

    #[test]
    fn lists_folders_first_and_hides_dot_files() {
        let dir = std::env::temp_dir().join(format!("starwm-desk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Zeta")).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::write(dir.join("Alpha.png"), "x").unwrap();
        std::fs::write(dir.join(".hidden"), "x").unwrap();
        std::fs::write(dir.join("calc.desktop"), "[Desktop Entry]\nType=Application\nName=Calculator\nExec=gnome-calculator %U\nIcon=calc\n").unwrap();
        let files = scan(&dir, Era::Win98);
        let names: Vec<&str> = files.iter().map(|f| f.object.title.as_str()).collect();
        assert_eq!(names, ["Zeta", "Alpha.png", "Calculator", "notes.txt"]);
        assert_eq!(files[0].object.icon, "shell32-4");
        assert_eq!(files[1].object.icon, "mspaint-3");
        assert_eq!(files[2].object.command, "gnome-calculator");
        assert_eq!(files[3].object.command, format!("@open {}", dir.join("notes.txt").display()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
