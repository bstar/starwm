//! Playtronics connectivity flyout. Only query services while the menu is visible.
use super::*;
use std::process::{Child, Command, Stdio};

pub const WIDTH: i32 = 352;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Wired,
    Connect,
    Profiles,
    Devices,
    Wifi(bool),
    Bluetooth(bool),
}
use Control::*;
impl Control {
    pub fn launch(self) -> Option<&'static str> {
        match self {
            Wired => Some("starport -- nmtui-connect"),
            Connect => Some("starconnections wifi"),
            Profiles => Some("starport -- nmtui-edit"),
            Devices => Some("starconnections bluetooth"),
            _ => None,
        }
    }
}

// Keep device names out of command arguments and bound stdout below pipe capacity.
const STATUS: &str = r#"
nmcli -t -e no -f TYPE,STATE,CONNECTION device status | awk -F: '
  $1=="ethernet" || $1=="wifi" {
    if (!seen[$1]++ || $2 ~ /^connected/) {
      type=$1; state=$2; sub(/^[^:]*:[^:]*:/,"")
      label[type]=(state ~ /^connected/ ? "Connected · " substr($0,1,96) : state)
    }
  } END { print label["ethernet"]; print label["wifi"] }'
nmcli -t -f WIFI radio || echo unknown
bluetoothctl show | awk '/Powered:/ {power=$2} END {print power}'
bluetoothctl devices Connected | awk '/^Device / {n++} END {print n+0}'
"#;
#[derive(Default)]
pub struct Network {
    child: Option<Child>,
    last: Option<Instant>,
    values: Vec<String>,
    pending: Option<Control>,
    changing: bool,
    error: bool,
    pub revision: u64,
}
impl Drop for Network {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
impl Network {
    pub fn start(&mut self, action: Option<Control>) {
        if self.child.is_some() {
            if !self.changing && action.is_some() {
                self.pending = action;
            }
            return;
        }
        let cmd = match action {
            Some(Wifi(true)) => "nmcli radio wifi on",
            Some(Wifi(false)) => "nmcli radio wifi off",
            Some(Bluetooth(true)) => "bluetoothctl power on",
            Some(Bluetooth(false)) => "bluetoothctl power off",
            None => STATUS,
            _ => return,
        };
        self.changing = action.is_some();
        self.last = Some(Instant::now());
        self.child = Command::new("timeout")
            .args(["-k", "1", "6", "sh", "-c", cmd])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        if self.child.is_none() {
            self.error = true;
            self.changing = false;
        }
        self.revision += 1;
    }
    pub fn poll(&mut self, visible: bool) -> bool {
        if let Some(child) = &mut self.child {
            if matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            let output = self.child.take().unwrap().wait_with_output();
            if self.changing {
                self.error = !output.is_ok_and(|v| v.status.success());
                self.start(None);
            } else {
                self.values = output
                    .ok()
                    .filter(|v| v.status.success())
                    .map(|v| {
                        String::from_utf8_lossy(&v.stdout)
                            .lines()
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                self.last = Some(Instant::now());
                self.revision += 1;
                if let Some(action) = self.pending.take() {
                    self.start(Some(action));
                }
            }
            return true;
        }
        if visible
            && self
                .last
                .is_none_or(|t| t.elapsed() > Duration::from_secs(4))
        {
            self.start(None);
        }
        false
    }
    fn value(&self, i: usize) -> &str {
        self.values
            .get(i)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unavailable")
    }
}
pub fn bar(cv: &mut Cv, p: &Palette, right: f32, hover: bool, zones: &mut Vec<Zone>) -> f32 {
    let x = right - 42.;
    if hover {
        cv.rrect(x, 5., 34., 26., 5., p.raise);
    }
    cv.stroke(
        &[
            ((x + 17., 14.), (x + 17., 18.)),
            ((x + 10., 18.), (x + 24., 18.)),
            ((x + 10., 18.), (x + 10., 22.)),
            ((x + 24., 18.), (x + 24., 22.)),
        ],
        1.5,
        p.dim,
    );
    for (dx, y, c) in [
        (17., 12., p.acc),
        (10., 24., p.mint()),
        (24., 24., p.lilac()),
    ] {
        cv.fill(x + dx - 2.5, y - 2.5, 5., 5., c);
    }
    zones.push(((x, 0., 34., BAR as f32), Act::Network));
    x
}
pub fn details(n: &Network, p: &Palette, s: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let h = 278;
    let mut cv = Cv::new(WIDTH, h, s);
    let mut zones = vec![];
    cv.rrect(0., 0., 352., 278., 7., p.panel);
    cv.ring(0., 0., 352., 278., 7., p.line);
    cv.text(Font::MonoMedium, 12., 16., 25., "CONNECTIONS", p.acc);
    if n.changing || n.error || n.values.is_empty() {
        let label = if n.changing {
            "Updating…"
        } else if n.error {
            "Change failed"
        } else if n.child.is_some() {
            "Checking…"
        } else {
            "Unavailable"
        };
        cv.text_right(Font::Mono, 11., 336., 25., label, p.peach());
    }
    let wifi = match n.value(2) {
        "enabled" => Some(true),
        "disabled" => Some(false),
        _ => None,
    };
    let bt = match n.value(3) {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    };
    let devices = match bt {
        Some(true) => format!("{} connected", n.value(4)),
        Some(false) => "Off".into(),
        None => "Unavailable".into(),
    };
    for (i, (name, status, color, action, power)) in [
        ("Ethernet", n.value(0), p.mint(), Wired, None),
        (
            "Wi-Fi",
            if wifi == Some(false) {
                "Off"
            } else {
                n.value(1)
            },
            p.acc,
            Connect,
            wifi,
        ),
        ("Bluetooth", devices.as_str(), p.lilac(), Devices, bt),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 40. + i as f32 * 62.;
        cv.hline(14., y, 324., p.line);
        let act = Act::Connection(action);
        let w = if power.is_some() { 270. } else { 336. };
        if hover == Some(act) {
            cv.rrect(8., y + 4., w, 54., 4., p.raise);
        }
        cv.fill(16., y + 17., 5., 5., color);
        cv.text(Font::SansMedium, 14., 30., y + 25., name, p.fg);
        cv.text(
            Font::Mono,
            11.,
            30.,
            y + 45.,
            &fit(Font::Mono, 11., s, status, 230.),
            p.dim,
        );
        cv.text_right(Font::SansMedium, 12., w - 4., y + 25., "Manage", color);
        zones.push(((8., y + 4., w, 54.), act));
        if let Some(on) = power {
            let toggle = Act::Connection(if i == 1 { Wifi(!on) } else { Bluetooth(!on) });
            cv.rrect(296., y + 22., 38., 18., 9., if on { color } else { p.line });
            cv.rrect(
                if on { 318. } else { 298. },
                y + 24.,
                14.,
                14.,
                7.,
                if on { p.on } else { p.fg },
            );
            if hover == Some(toggle) {
                cv.ring(295., y + 21., 40., 20., 10., p.fg);
            }
            if !n.changing && n.pending.is_none() {
                zones.push(((284., y + 6., 60., 50.), toggle));
            }
        }
    }
    cv.hline(14., 226., 324., p.line);
    let edit = Act::Connection(Profiles);
    if hover == Some(edit) {
        cv.rrect(8., 232., 336., 38., 4., p.raise);
    }
    cv.text(
        Font::SansMedium,
        13.,
        16.,
        256.,
        "Edit network profiles",
        p.acc,
    );
    zones.push(((8., 232., 336., 38.), edit));
    (cv, h, zones)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radio_switches_are_separate_from_management_actions() {
        let mut state = Network::default();
        state.values = ["connected", "unavailable", "disabled", "yes", "2"]
            .map(String::from)
            .into();
        for scale in [1., 2.] {
            let (_, _, zones) = details(&state, &palette::PALETTES[1], scale, None);
            for (x, y, control) in [
                (50., 68., Wired),
                (50., 133., Connect),
                (310., 133., Wifi(true)),
                (50., 195., Devices),
                (310., 195., Bluetooth(false)),
                (50., 250., Profiles),
            ] {
                assert_eq!(zone_at(&zones, x, y), Some(Act::Connection(control)));
            }
        }
    }
    #[test]
    fn unavailable_radios_have_no_power_action() {
        let (_, _, zones) = details(&Network::default(), &palette::PALETTES[0], 1., None);
        assert!(!zones
            .iter()
            .any(|z| matches!(z.1, Act::Connection(Wifi(_) | Bluetooth(_)))));
    }
}
