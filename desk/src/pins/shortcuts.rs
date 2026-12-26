//! The bottom dock starts with configured launchers. Save only the user's
//! pin/unpin choices so config edits and STAR/PORT defaults still take effect.
use super::*;
use std::{fs, io, path::Path};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shortcut {
    pub app: String,
    pub label: String,
    pub command: String,
    explicit: bool,
}

impl Shortcut {
    pub(super) fn visible(&self, docks: &[ctl::Dock]) -> bool {
        // A panel can replace a default launcher, but never a user's own pin.
        self.explicit || !docks.iter().any(|k| k.app.eq_ignore_ascii_case(&self.app))
    }
}

pub(super) fn defaults(cfg: &Config) -> Vec<Shortcut> {
    let mut dock = cfg.dock.clone();
    if starwm::config::port() {
        if !dock
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("term"))
        {
            dock.insert(
                0,
                (
                    "TERM".into(),
                    viewer_terminal(cfg.terminal.as_deref(), None),
                ),
            );
        }
        for (app, command) in viewer_apps() {
            if !dock
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(app.label))
            {
                dock.push((app.label.into(), command.into()));
            }
        }
    }
    dock.into_iter()
        .map(|(label, command)| Shortcut {
            app: app_id(&label, &command),
            label,
            command,
            explicit: false,
        })
        .collect()
}

// An absent command hides a configured launcher. Added pins keep their
// insertion order and the exact application identity used by the window.
type Changes = Vec<(String, Option<String>)>;

fn read(path: &Path) -> io::Result<Changes> {
    match fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

fn apply(mut base: Vec<Shortcut>, changes: Changes) -> Vec<Shortcut> {
    for (app, command) in changes {
        let same = |s: &Shortcut| s.app.eq_ignore_ascii_case(&app);
        match command {
            None => base.retain(|s| !same(s)),
            Some(command) => {
                if let Some(pin) = base.iter_mut().find(|s| same(s)) {
                    pin.explicit = true;
                } else {
                    base.push(Shortcut {
                        label: app.clone(),
                        app,
                        command,
                        explicit: true,
                    });
                }
            }
        }
    }
    base
}

fn save(
    path: &Path,
    base: Vec<Shortcut>,
    app: &str,
    command: Option<String>,
) -> io::Result<Vec<Shortcut>> {
    let mut changes = read(path)?;
    changes.retain(|(id, _)| !id.eq_ignore_ascii_case(app));
    let configured = base.iter().any(|s| s.app.eq_ignore_ascii_case(app));
    if configured || command.is_some() {
        changes.push((app.to_owned(), command));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(&changes)?)?;
    fs::rename(tmp, path)?;
    Ok(apply(base, changes))
}

pub(crate) fn load(cfg: &Config) -> Vec<Shortcut> {
    let changes = read(&ctl::path().with_file_name("dock-pins.json")).unwrap_or_else(|e| {
        eprintln!("starwm: reading dock pins: {e}");
        vec![]
    });
    apply(defaults(cfg), changes)
}

fn executable(command: &str) -> &str {
    command
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_matches(['"', '\''])
        .rsplit('/')
        .next()
        .unwrap_or_default()
}

fn desktop<'a>(id: &str, apps: &'a [launcher::App]) -> Option<&'a launcher::App> {
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    if id.is_empty() {
        return None;
    }
    // Prefer a stable desktop ID or StartupWMClass over a display name.
    let matches = |s: &str| s.eq_ignore_ascii_case(id);
    apps.iter()
        .find(|a| matches(&a.id))
        .or_else(|| apps.iter().find(|a| matches(program_id(a))))
        .or_else(|| apps.iter().find(|a| matches(&a.name)))
        .or_else(|| {
            let mut by_exe = apps.iter().filter(|a| matches(executable(&a.exec)));
            let only = by_exe.next()?;
            by_exe.next().is_none().then_some(only)
        })
}

pub(crate) fn program_id(entry: &launcher::App) -> &str {
    if !entry.startup_class.is_empty() {
        return &entry.startup_class;
    }
    match entry.id.as_str() {
        "starflux-preview" | "starflux-native" => "starflux",
        "staramp-native" => "staramp",
        "battlenet" => "battle.net.exe",
        "app.legcord.Legcord" => "legcord",
        id => id,
    }
}

fn program_command(entry: &launcher::App, cfg: &Config) -> String {
    if entry.terminal {
        viewer_terminal(cfg.terminal.as_deref(), Some(&entry.exec))
    } else {
        entry.exec.clone()
    }
}

fn launch_command(state: &State, surface: &WlSurface, app: &str, cfg: &Config) -> Option<String> {
    // The client-supplied app ID is a lookup key, never a shell command.
    // Do not persist window titles, open documents, URLs or process arguments.
    if let Some((_, cmd)) = viewer_apps().find(|(a, _)| a.binary == app || a.native == Some(app)) {
        return Some(cmd.into());
    }
    if app == "starport" && on_path("starport") {
        return Some("starport".into());
    }
    if let Some(entry) = desktop(app, &launcher::programs()) {
        return Some(program_command(entry, cfg));
    }

    // A locally built native app may have no desktop file. Only accept its
    // own executable, never the shared Xwayland server or a shell fragment.
    let client = surface.client()?;
    if state.xwl.as_ref().is_some_and(|x| x.client == client.id()) {
        return None;
    }
    let peer = client.get_credentials(&state.dh).ok()?;
    if peer.uid != unsafe { libc::geteuid() } {
        return None;
    }
    let path = fs::read_link(format!("/proc/{}/exe", peer.pid)).ok()?;
    if !path.is_absolute()
        || !path.is_file()
        || !path.file_name()?.to_str()?.eq_ignore_ascii_case(app)
    {
        return None;
    }
    Some(format!("'{}'", path.to_str()?.replace('\'', "'\\''")))
}

pub(crate) fn change(state: &mut State, pin: bool) {
    let Some(d) = desk_ref!(state).as_ref() else {
        return;
    };
    let Act::PanelMenu(source) = d.menu_kind else {
        return;
    };
    if !d.menu_open {
        return;
    }
    let Some(target) = d.panel_target.as_ref() else {
        return;
    };
    let app = target.app.clone();
    let program = match source {
        Source::Program(i) => d
            .launcher
            .as_ref()
            .and_then(|l| l.program(i))
            .filter(|entry| program_id(entry) == app),
        _ => None,
    };
    let surface = match source {
        Source::Window(slot) | Source::Title(slot) => state
            .windows
            .iter()
            .find(|w| w.shell.slot == slot && docked(&w.shell).is_none())
            .map(|w| w.toplevel.wl_surface())
            .filter(|s| Some(*s) == target.surface.as_ref() && window_id(s) == app),
        Source::Pin(i) if !pin && d.shortcuts.get(i).is_some_and(|s| s.app == app) => None,
        Source::Program(_) if program.is_some() => None,
        _ => return,
    };
    let result = (|| {
        if surface.is_none() && matches!(source, Source::Window(_) | Source::Title(_)) {
            return Err("Window changed");
        }
        if app.is_empty() || app.contains(char::is_control) {
            return Err("No application ID");
        }
        let base = defaults(&d.cfg);
        let command = if pin {
            let saved = base.iter().find(|s| s.app.eq_ignore_ascii_case(&app));
            Some(
                saved
                    .map(|s| s.command.clone())
                    .or_else(|| program.map(|entry| program_command(entry, &d.cfg)))
                    .or_else(|| launch_command(state, surface?, &app, &d.cfg))
                    .ok_or("No launcher found")?,
            )
        } else {
            None
        };
        save(
            &ctl::path().with_file_name("dock-pins.json"),
            base,
            &app,
            command,
        )
        .map_err(|e| {
            eprintln!("starwm: saving dock pins: {e}");
            "Could not save dock pins"
        })
    })();
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    d.menu_key.clear();
    d.hover = None;
    d.dirty = true;
    match result {
        Ok(shortcuts) => {
            d.pin_icons = expanded_dock::pin_icons(&shortcuts, &d.docks);
            d.shortcuts = shortcuts;
            d.menu_open = false;
            d.panel_target = None;
            for panel in &mut d.panels {
                panel.dock_key.clear();
            }
        }
        Err(message) => {
            if let Some(target) = &mut d.panel_target {
                target.error = Some(message.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_changes_persist_and_do_not_overwrite_configured_commands() {
        let root = std::env::temp_dir().join(format!("starwm-dock-pins-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("dock-pins.json");
        let cfg = settings::parse("dock TERM = starport\ndock FOLD = starport fold --standalone\n");
        let base = defaults(&cfg);
        let pinned = save(&path, base.clone(), "studio", Some("sketch --new".into())).unwrap();
        assert_eq!(pinned.len(), 3);
        assert_eq!(apply(base.clone(), read(&path).unwrap()), pinned);
        let same = save(&path, base.clone(), "studio", Some("sketch --new".into())).unwrap();
        assert_eq!(same, pinned);
        let hidden = save(&path, base.clone(), "starfold", None).unwrap();
        assert_eq!(hidden.len(), 2);
        assert_eq!(hidden[1].command, "sketch --new");
        let restored = save(&path, base.clone(), "starfold", Some("other".into())).unwrap();
        assert_eq!(restored.len(), pinned.len());
        assert_eq!(restored[1].command, "starport fold --standalone");
        assert!(restored[1].explicit);
        assert_eq!(apply(base.clone(), read(&path).unwrap()), restored);
        let remaining = save(&path, base.clone(), "studio", None).unwrap();
        assert_eq!(remaining, restored[..2]);
        fs::write(&path, "corrupt").unwrap();
        assert!(save(&path, base, "studio", Some("sketch".into())).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "corrupt");
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn explicit_pin_gets_an_icon_even_when_the_same_app_has_a_panel() {
        let mut dock = ctl::Dock {
            output: String::new(),
            app: "starfold".into(),
            edge: Edge::Left,
            size: 250,
            span: None,
            shown: false,
            run: String::new(),
        };
        for base in [
            vec![],
            defaults(&settings::parse("dock FOLD = starport fold --standalone\n")),
        ] {
            let pins = apply(
                base,
                vec![("starfold".into(), Some("starport fold --standalone".into()))],
            );
            for shown in [false, true] {
                dock.shown = shown;
                let icons = launchers(&pins, std::slice::from_ref(&dock));
                assert_eq!(icons.len(), 1);
                assert_eq!(pins[icons[0].0].app, "starfold");
            }
        }
    }

    #[test]
    fn window_ids_resolve_to_installed_launchers_and_never_become_commands() {
        let entry = |id, exec: &str, class: &str| {
            launcher::parse_desktop(id, &format!(
                "[Desktop Entry]\nType=Application\nName={id}\nStartupWMClass={class}\nExec={exec} %U\n"
            )).unwrap()
        };
        let apps = [
            entry("org.example.App", "/usr/bin/example --new", "Sketch"),
            entry(
                "org.example.Other",
                "/usr/bin/example --profile two",
                "Other",
            ),
            entry("org.example.Term", "/opt/bin/myterm", ""),
        ];
        assert_eq!(program_id(&apps[0]), "Sketch");
        assert_eq!(desktop("sketch", &apps), Some(&apps[0]));
        assert_eq!(desktop("org.example.App.desktop", &apps), Some(&apps[0]));
        assert_eq!(desktop("myterm", &apps), Some(&apps[2]));
        assert_eq!(
            program_command(&apps[0], &Config::default()),
            "/usr/bin/example --new"
        );
        for unknown in [
            "",
            "example",
            "sketch; echo test",
            "sh -c cmd",
            "/usr/bin/example",
        ] {
            assert!(desktop(unknown, &apps).is_none());
        }
    }
}
