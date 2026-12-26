//! The session and the reloadable desktop must agree on the cursor theme
//! given to applications. Keep it local to this desktop (including STAR/PORT).
use super::config;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    System,
    Chicago,
    Stipple,
}

impl Style {
    pub const ALL: [Self; 3] = [Self::System, Self::Stipple, Self::Chicago];

    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Chicago => "Chicago",
            Self::Stipple => "Stipple",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Chicago => "chicago",
            Self::Stipple => "stipple",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL.into_iter().find(|s| s.key().eq_ignore_ascii_case(name))
    }

    pub fn path() -> PathBuf {
        config::state_home().join("starwm/playtronics/cursor-theme")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| match s.trim() {
                // The compact artwork is now the only Stipple theme.
                "stipple-mini" => Some(Self::Stipple),
                name => Self::parse(name),
            })
            .unwrap_or_default()
    }

    pub fn theme_path(self) -> PathBuf {
        self.export_path("v2")
    }

    pub fn export_path(self, version: &str) -> PathBuf {
        config::data_dir("starwm/playtronics", "STARWM_PLAYTRONICS_DATA")
            .join("cursors")
            .join(version)
            .join(format!("StarWM-{}", self.name()))
    }

    // Never change the environment of the running, multithreaded compositor.
    pub fn client(self, cmd: &mut Command) {
        if self == Self::System {
            return;
        }
        let path = self.theme_path();
        if !path.join("index.theme").is_file() {
            return;
        }
        let mut paths = path.parent().unwrap().as_os_str().to_owned();
        paths.push(":");
        paths.push(std::env::var_os("XCURSOR_PATH").unwrap_or_else(|| {
            "~/.local/share/icons:~/.icons:/usr/local/share/icons:/usr/share/icons:/usr/share/pixmaps".into()
        }));
        cmd.env("XCURSOR_PATH", paths)
            .env("XCURSOR_THEME", path.file_name().unwrap())
            .env("XCURSOR_SIZE", "24");
    }
}
