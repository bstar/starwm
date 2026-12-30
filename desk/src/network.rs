//! Playtronics connectivity flyout. Only query services while the menu is visible.
use super::*;
use std::net::Ipv4Addr;
use std::process::{Child, Command, Stdio};

pub const WIDTH: i32 = 352;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    CopyIp(Ipv4Addr),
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
{
  ip -o -4 address show up scope global | awk '{split($4,a,"/"); sub(/@.*/,"",$2); print "ip:" $2 ":" a[1]}'
  nmcli -t -e no -f TYPE,DEVICE,STATE,CONNECTION device status
} | awk -F: '
  $1=="ip" && !addr[$2] { addr[$2]=$3; next }
  $1=="ethernet" || $1=="wifi" {
    if (!seen[$1]++ || $3 ~ /^connected/) {
      type=$1; dev=$2; state=$3; sub(/^[^:]*:[^:]*:[^:]*:/,"")
      label[type]=(state ~ /^connected/ ? "Connected · " substr($0,1,96) : state)
      ip[type]=(state ~ /^connected/ ? addr[dev] : "")
    }
  } END { print label["ethernet"]; print label["wifi"]; print ip["ethernet"]; print ip["wifi"] }'
nmcli -t -f WIFI radio || echo unknown
bluetoothctl show | awk '/Powered:/ {power=$2} END {print power}'
bluetoothctl devices Connected | awk '/^Device / {n++} END {print n+0}'
"#;
#[derive(Default)]
pub struct Network {
    child: Option<Child>,
    last: Option<Instant>,
    values: Vec<String>,
    copy: Option<(Ipv4Addr, Child)>,
    notice: Option<(Ipv4Addr, bool, Instant)>,
    pending: Option<Control>,
    changing: bool,
    error: bool,
    pub revision: u64,
}
impl Drop for Network {
    fn drop(&mut self) {
        for c in self
            .child
            .iter_mut()
            .chain(self.copy.iter_mut().map(|(_, c)| c))
        {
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
    fn address(&self, row: usize) -> Option<Ipv4Addr> {
        if row > 1 || (row == 1 && self.value(4) == "disabled") {
            return None;
        }
        self.value(row + 2).parse().ok()
    }
    pub fn copy_ip(&mut self, ip: Ipv4Addr, display: &str) {
        if self.copy.is_some() || !(0..2).any(|i| self.address(i) == Some(ip)) {
            return;
        }
        self.notice = None;
        match Command::new("wl-copy")
            .args(["--type", "text/plain;charset=utf-8", "--", &ip.to_string()])
            .env("WAYLAND_DISPLAY", display)
            .env_remove("WAYLAND_SOCKET")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
        {
            Ok(child) => self.copy = Some((ip, child)),
            Err(_) => self.notice = Some((ip, false, Instant::now())),
        }
        self.revision += 1;
    }
    pub fn poll(&mut self, visible: bool) -> bool {
        if let Some((ip, child)) = &mut self.copy {
            if let Some(result) = child.try_wait().transpose() {
                self.notice = Some((*ip, result.is_ok_and(|s| s.success()), Instant::now()));
                self.copy = None;
                self.revision += 1;
                return true;
            }
        }
        if self
            .notice
            .is_some_and(|(_, _, t)| t.elapsed() > Duration::from_secs(2))
        {
            self.notice = None;
            self.revision += 1;
            return true;
        }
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
    cv.fill(x + 16., 15., 2., 3., p.dim);
    cv.hline(x + 11., 18., 12., p.dim);
    for dx in [11., 22.] {
        cv.vline(x + dx, 18., 3., p.dim);
    }
    for (dx, y, c) in [
        (17., 13., p.acc),
        (11., 23., p.mint()),
        (23., 23., p.lilac()),
    ] {
        cv.fill(x + dx - 2., y - 2., 4., 4., c);
    }
    zones.push(((x, 0., 34., BAR as f32), Act::Network));
    x
}
pub fn details(n: &Network, p: &Palette, s: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let h = 278 + 32 * (0..2).filter(|&i| n.address(i).is_some()).count() as i32;
    let mut cv = Cv::themed(WIDTH, h, s, p);
    let mut zones = vec![];
    cv.rrect(0., 0., 352., h as f32, 7., p.panel);
    cv.ring(0., 0., 352., h as f32, 7., p.line);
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
    let wifi = match n.value(4) {
        "enabled" => Some(true),
        "disabled" => Some(false),
        _ => None,
    };
    let bt = match n.value(5) {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    };
    let devices = match bt {
        Some(true) => format!("{} connected", n.value(6)),
        Some(false) => "Off".into(),
        None => "Unavailable".into(),
    };
    let mut y = 40.;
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
        y += 62.;
        if let Some(ip) = n.address(i) {
            let copy = Act::Connection(CopyIp(ip));
            if hover == Some(copy) {
                cv.rrect(8., y - 6., 336., 32., 4., p.raise);
            }
            cv.text(Font::Mono, 11., 30., y + 14., "IPv4", p.dim);
            cv.text(Font::MonoMedium, 13., 74., y + 14., &ip.to_string(), p.fg);
            let label = match n.notice {
                Some((addr, true, _)) if addr == ip => "Copied",
                Some((addr, false, _)) if addr == ip => "Copy failed",
                _ if n.copy.as_ref().is_some_and(|(addr, _)| *addr == ip) => "Copying…",
                _ => "Copy IP",
            };
            cv.text_right(Font::SansMedium, 12., 332., y + 14., label, color);
            zones.push(((8., y - 6., 336., 32.), copy));
            y += 32.;
        }
    }
    cv.hline(14., y, 324., p.line);
    let edit = Act::Connection(Profiles);
    if hover == Some(edit) {
        cv.rrect(8., y + 6., 336., 38., 4., p.raise);
    }
    cv.text(
        Font::SansMedium,
        13.,
        16.,
        y + 30.,
        "Edit network profiles",
        p.acc,
    );
    zones.push(((8., y + 6., 336., 38.), edit));
    (cv, h, zones)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radio_switches_are_separate_from_management_actions() {
        let mut state = Network::default();
        state.values = ["connected", "unavailable", "", "", "disabled", "yes", "2"]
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
    fn addresses_have_separate_copy_targets() {
        let mut n = Network::default();
        n.values = [
            "Connected",
            "Connected",
            "192.168.1.3",
            "10.0.0.2",
            "enabled",
            "yes",
            "1",
        ]
        .map(String::from)
        .into();
        for scale in [1., 1.25, 2.] {
            let (_, h, zones) = details(&n, &palette::PALETTES[0], scale, None);
            assert_eq!(h, 342);
            for (row, y) in [(0, 112.), (1, 206.)] {
                for x in [91., 310.] {
                    assert_eq!(
                        zone_at(&zones, x, y),
                        Some(Act::Connection(CopyIp(n.address(row).unwrap())))
                    );
                }
            }
            assert_eq!(
                zone_at(&zones, 310., 165.),
                Some(Act::Connection(Wifi(false)))
            );
            assert_eq!(zone_at(&zones, 50., 314.), Some(Act::Connection(Profiles)));
        }
        n.values[2] = "invalid".into();
        n.values[4] = "disabled".into();
        assert_eq!(n.address(0), None);
        assert_eq!(n.address(1), None);
    }
    #[test]
    fn unavailable_radios_have_no_power_action() {
        let (_, _, zones) = details(&Network::default(), &palette::PALETTES[0], 1., None);
        assert!(!zones
            .iter()
            .any(|z| matches!(z.1, Act::Connection(Wifi(_) | Bluetooth(_)))));
    }
}
