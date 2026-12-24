//! Playtronics audio flyout. The helper owns all PipeWire and profile I/O.
use super::*;
use serde_json::{json, Value};
use std::{
    io::Read,
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
};
use Font::{Mono, MonoMedium as Bold, SansMedium as Sans};
pub const WIDTH: i32 = 492;
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Power,
    Mute,
    Volume,
    Outputs,
    Inputs,
    Devices,
    Tuning,
    MicVolume,
    MicMute,
    Profiles,
    Pick(usize),
    Prev,
    Next,
    Point(usize),
    Band,
    Q(i8),
    Enable,
    More,
    Close,
    Retry,
}
use Control::*;
#[derive(Default)]
pub struct Audio {
    pub revision: u64,
    state: Value,
    worker: Option<(Child, Instant, Vec<u8>)>,
    pending: std::collections::VecDeque<Value>,
    last: Option<Instant>,
    list: Option<Control>,
    tuning: bool,
    page: usize,
    selected: usize,
    drag: Option<Control>,
    preview: Option<(f32, f32)>,
    origin: (f64, f64),
    error: String,
}
impl Drop for Audio {
    fn drop(&mut self) {
        if let Some((mut c, _, _)) = self.worker.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
fn num(v: &Value) -> f32 {
    v.as_f64().unwrap_or_default() as f32
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
impl Audio {
    pub fn open(&mut self) {
        self.tuning = false;
        self.list = None;
        self.drag = None;
        self.preview = None;
        self.last = None;
        self.revision += 1;
    }
    fn request(&mut self, req: Value) {
        if self.pending.len() < 12 {
            self.pending.push_back(req);
        }
        self.revision += 1;
    }
    pub fn poll(&mut self, visible: bool) -> bool {
        let old = self.revision;
        if !visible {
            self.drag = None;
            self.preview = None;
        }
        if let Some((child, start, buf)) = &mut self.worker {
            let mut bytes = [0; 8192];
            if let Some(out) = child.stdout.as_mut() {
                while let Ok(n) = out.read(&mut bytes) {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&bytes[..n]);
                    if buf.len() > 65536 {
                        break;
                    }
                }
            }
            if start.elapsed() > Duration::from_secs(12) || buf.len() > 65536 {
                let _ = child.kill();
            }
            if child.try_wait().ok().flatten().is_some() {
                let (mut child, _, mut buf) = self.worker.take().unwrap();
                if let Some(out) = child.stdout.take() {
                    let _ = out.take(65536).read_to_end(&mut buf);
                }
                match serde_json::from_slice::<Value>(&buf) {
                    Ok(v) if v["bands"].is_array() => {
                        if v["name"] != self.state["name"] {
                            self.selected = 0;
                        }
                        self.selected = self
                            .selected
                            .min(v["bands"].as_array().unwrap().len().saturating_sub(1));
                        if self.state != v || !self.error.is_empty() {
                            self.revision += 1;
                        }
                        self.state = v;
                        self.error.clear();
                    }
                    result => {
                        self.error = result
                            .ok()
                            .and_then(|v| v["error"].as_str().map(String::from))
                            .unwrap_or_else(|| "Audio helper unavailable".into());
                        self.revision += 1;
                    }
                }
                if self.pending.is_empty() && self.drag.is_none() {
                    self.preview = None;
                    self.revision += 1;
                }
                self.last = Some(Instant::now());
            }
        }
        if self.worker.is_none() {
            let read = visible
                && self.drag.is_none()
                && self
                    .last
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(3));
            if let Some(req) = self
                .pending
                .pop_front()
                .or_else(|| read.then(|| json!(["read", null])))
            {
                self.last = Some(Instant::now());
                match Command::new("starsound")
                    .arg("--panel")
                    .arg(req.to_string())
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(mut c) => {
                        let fd = c.stdout.as_ref().unwrap().as_raw_fd();
                        if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
                            let _ = c.kill();
                            let _ = c.wait();
                            self.error = "Cannot open audio pipe".into();
                            self.revision += 1;
                        } else {
                            self.worker = Some((c, Instant::now(), Vec::new()));
                        }
                    }
                    Err(_) => {
                        self.error = "Install bin/starsound on PATH".into();
                        self.revision += 1;
                    }
                }
            }
        }
        self.revision != old
    }
    fn edit(&mut self, i: usize, edit: Value) {
        self.request(json!(["band",{"index":i,"profile":self.state["name"],"edit":edit}]));
    }
    fn choices(&self) -> &[Value] {
        self.state[if self.list == Some(Outputs) {
            "outputs"
        } else if self.list == Some(Inputs) {
            "inputs"
        } else {
            "names"
        }]
        .as_array()
        .map_or(&[], Vec::as_slice)
    }
    pub fn action(&mut self, c: Control) {
        let b = &self.state["bands"][self.selected];
        match c {
            Mute => self.request(json!(["mute", null])),
            Power => self.request(json!(["power", null])),
            MicMute => self.request(json!(["mic_mute", null])),
            Devices | Tuning => {
                self.tuning = c == Tuning;
                self.list = None;
            }
            Profiles | Outputs | Inputs => {
                self.list = if self.list == Some(c) { None } else { Some(c) };
                self.page = 0;
            }
            Prev => self.page = self.page.saturating_sub(1),
            Next => {
                if (self.page + 1) * 7 < self.choices().len() {
                    self.page += 1;
                }
            }
            Pick(i) => {
                if let Some(v) = self.choices().get(i) {
                    let req = if self.list == Some(Outputs) {
                        json!(["route", v[0]])
                    } else if self.list == Some(Inputs) {
                        json!(["source", v[0]])
                    } else {
                        json!(["profile", v])
                    };
                    self.request(req);
                }
                self.list = None;
            }
            Enable if !b.is_null() => self.edit(self.selected, json!({"on":b["on"]!=true})),
            Q(dir) if !b.is_null() => self.edit(
                self.selected,
                json!({"q":((num(&b["q"])+dir as f32*0.1)*100.).round()/100.}),
            ),
            Band => {
                self.selected = (self.selected + 1)
                    % self.state["bands"].as_array().map_or(1, |v| v.len().max(1));
            }
            Retry => self.last = None,
            _ => {}
        }
        self.revision += 1;
    }
    pub fn start(&mut self, c: Control, x: f64, y: f64) {
        self.drag = Some(c);
        self.origin = (x, y);
        self.preview = None;
        if let Point(i) = c {
            self.selected = i;
        } else {
            self.motion(x, y);
        }
        self.revision += 1;
    }
    pub fn motion(&mut self, x: f64, y: f64) -> bool {
        let Some(c) = self.drag else { return false };
        if matches!(c, Point(_))
            && self.preview.is_none()
            && (x - self.origin.0).hypot(y - self.origin.1) < 3.
        {
            return true;
        }
        let pos = if matches!(c, Volume | MicVolume) {
            (((x as f32 - 86.) / 326.).clamp(0., 1.) * 100., 0.)
        } else {
            (
                20. * 1000f32.powf(((x as f32 - 48.) / 414.).clamp(0., 1.)),
                ((236. - y as f32) / 5.).clamp(-12., 12.),
            )
        };
        if self.preview != Some(pos) {
            self.preview = Some(pos);
            self.revision += 1;
        }
        true
    }
    pub fn release(&mut self) -> bool {
        let Some(c) = self.drag.take() else {
            return false;
        };
        if let Some((a, b)) = self.preview.take() {
            if matches!(c, Volume | MicVolume) {
                self.request(json!([
                    if c == MicVolume {
                        "mic_volume"
                    } else {
                        "volume"
                    },
                    a.round() as i32
                ]));
            } else if let Point(i) = c {
                let mut edit = json!({"hz":(a*100.).round()/100.});
                if matches!(
                    text(&self.state["bands"][i]["kind"]),
                    "bell" | "low_shelf" | "high_shelf"
                ) {
                    edit["db"] = json!((b * 10.).round() / 10.);
                }
                self.edit(i, edit);
            }
        }
        self.revision += 1;
        true
    }
}
fn eq_status(a: &Audio, p: &Palette) -> (&'static str, u32) {
    let v = &a.state;
    if !a.error.is_empty() {
        ("EQ ?", p.peach())
    } else if v["enabled"] != true {
        ("EQ OFF", p.dim)
    } else if v["bypassed"] == true {
        ("BYPASS", p.peach())
    } else if v["active"] == true {
        ("EQ LIVE", p.mint())
    } else {
        ("EQ IDLE", p.peach())
    }
}

pub fn details(a: &Audio, p: &Palette, s: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let h = if a.tuning || a.list.is_some() {
        420
    } else {
        270
    };
    let mut cv = Cv::themed(WIDTH, h, s, p);
    let mut zones = vec![];
    let v = &a.state;
    cv.rrect(0., 0., 492., h as f32, 9., p.panel);
    cv.ring(0., 0., 492., h as f32, 9., p.line);
    if !v.is_null() {
        zones.push(((368., 49., 108., 28.), Act::Sound(Power)));
    }
    let mut btn = |cv: &mut Cv, x: f32, y: f32, w: f32, t: &str, c: Control, col: u32| {
        let act = Act::Sound(c);
        cv.rrect(
            x,
            y,
            w,
            28.,
            5.,
            if hover == Some(act) { p.raise } else { p.desk },
        );
        cv.ring(
            x,
            y,
            w,
            28.,
            5.,
            if hover == Some(act) { p.acc } else { p.line },
        );
        cv.text_mid(
            Bold,
            11.,
            x + w / 2.,
            y + 18.,
            &fit(Bold, 11., s, t, w - 10.),
            col,
        );
        zones.push(((x, y, w, 28.), act));
    };
    cv.text(Bold, 12., 16., 27., "STAR / SOUND", p.acc);
    btn(
        &mut cv,
        144.,
        9.,
        87.,
        "Devices",
        Devices,
        if a.tuning { p.dim } else { p.acc },
    );
    btn(
        &mut cv,
        237.,
        9.,
        84.,
        "Tuning",
        Tuning,
        if a.tuning { p.acc } else { p.dim },
    );
    btn(&mut cv, 353., 9., 83., "Editor ↗", More, p.lilac());
    btn(&mut cv, 444., 9., 32., "×", Close, p.dim);
    if v.is_null() {
        cv.text(
            Sans,
            14.,
            18.,
            94.,
            if a.error.is_empty() {
                "Connecting to PipeWire…"
            } else {
                &a.error
            },
            p.dim,
        );
        btn(&mut cv, 18., 117., 88., "Retry", Retry, p.acc);
        return (cv, h, zones);
    }
    let enabled = v["enabled"] == true;
    let (status, color) = eq_status(a, p);
    let left = if a.tuning { 16. } else { 86. };
    if !a.tuning {
        cv.text(Bold, 11., 16., 67., "OUTPUT", p.acc);
    }
    btn(&mut cv, left, 49., 360. - left, &format!("{}  ▾", text(&v["output"])), Outputs, p.fg);
    // Keep the power target in the same place on both tabs and in the lists.
    let hot = hover == Some(Act::Sound(Power));
    cv.fill(368., 49., 108., 28., if hot { p.raise } else { p.desk });
    cv.fill(380., 60., 6., 6., color);
    cv.text(Bold, 11., 395., 67., status, color);
    if hot {
        cv.hline(368., 76., 108., color);
    }

    let muted = v["mute"] == true;
    btn(
        &mut cv,
        16.,
        85.,
        56.,
        if muted { "Unmute" } else { "Mute" },
        Mute,
        if muted { p.peach() } else { p.fg },
    );
    let volume = a
        .preview
        .filter(|_| a.drag == Some(Volume))
        .map_or(num(&v["volume"]), |v| v.0)
        .round();
    let end = 326. * (volume / 100.).clamp(0., 1.);
    cv.rrect(86., 97., 326., 4., 2., p.line);
    cv.rrect(86., 97., end, 4., 2., if muted { p.dim } else { p.acc });
    cv.rrect(81. + end, 94., 10., 10., 5., p.fg);
    cv.text_right(Bold, 12., 475., 103., &format!("{volume:.0}%"), p.fg);
    cv.hline(16., 120., 460., p.line);
    if a.tuning {
        btn(
            &mut cv,
            16.,
            131.,
            235.,
            &format!("{}  ▾", text(&v["name"])),
            Profiles,
            p.lilac(),
        );
        cv.text_right(
            Mono,
            11.,
            475.,
            149.,
            &format!("PREAMP   {:+.1} dB", num(&v["trim"])),
            p.mint(),
        );
    } else {
        cv.text(Bold, 11., 16., 149., "INPUT", p.mint());
        btn(
            &mut cv,
            86.,
            131.,
            390.,
            &format!("{}  ▾", text(&v["input"])),
            Inputs,
            p.fg,
        );
    }
    if let Some(list) = a.list {
        let options = a.choices();
        for (i, item) in options.iter().enumerate().skip(a.page * 7).take(7) {
            let t = if matches!(list, Outputs | Inputs) {
                text(&item[1])
            } else {
                text(item)
            };
            btn(
                &mut cv,
                16.,
                169. + (i % 7) as f32 * 30.,
                460.,
                t,
                Pick(i),
                if t == text(&v["output"]) || t == text(&v["input"]) || t == text(&v["name"]) {
                    p.acc
                } else {
                    p.fg
                },
            );
        }
        btn(&mut cv, 16., 383., 46., "‹", Prev, p.dim);
        btn(&mut cv, 70., 383., 46., "›", Next, p.dim);
        cv.text_right(
            Mono,
            11.,
            475.,
            402.,
            if list == Outputs {
                "Switching outputs disables EQ"
            } else if list == Inputs {
                "Select a microphone"
            } else {
                "Select a headphone profile"
            },
            p.dim,
        );
    } else if !a.tuning {
        if v["inputs"].as_array().is_some_and(|m| !m.is_empty()) {
            let muted = v["mic_mute"] == true;
            btn(
                &mut cv,
                16.,
                167.,
                56.,
                if muted { "Unmute" } else { "Mute" },
                MicMute,
                if muted { p.peach() } else { p.fg },
            );
            let level = a
                .preview
                .filter(|_| a.drag == Some(MicVolume))
                .map_or(num(&v["mic_volume"]), |v| v.0)
                .round();
            let end = 326. * (level / 100.).clamp(0., 1.);
            cv.rrect(86., 179., 326., 4., 2., p.line);
            cv.rrect(86., 179., end, 4., 2., if muted { p.dim } else { p.mint() });
            cv.rrect(81. + end, 176., 10., 10., 5., p.fg);
            cv.text_right(Bold, 12., 475., 185., &format!("{level:.0}%"), p.fg);
            zones.push(((78., 167., 342., 28.), Act::Sound(MicVolume)));
        }
        cv.hline(16., 208., 460., p.line);
        let msg = if !a.error.is_empty() {
            a.error.clone()
        } else if v["bypassed"] == true {
            "Temporary bypass · resume in Editor".into()
        } else if v["active"] == true {
            format!("Headphones   ·   {}", text(&v["name"]))
        } else if enabled {
            "Output changed · check Tuning".into()
        } else {
            "Direct playback".into()
        };
        cv.text(
            Sans,
            13.,
            16.,
            244.,
            &fit(Sans, 13., s, &msg, 440.),
            if !a.error.is_empty() {
                p.peach()
            } else {
                p.dim
            },
        );
    } else {
        cv.rrect(16., 170., 460., 156., 6., p.desk);
        for f in [
            20., 50., 100., 200., 500., 1000., 2000., 5000., 10000., 20000.,
        ] {
            let x = 48. + 414. * (f / 20f32).log10() / 3.;
            cv.vline(x, 176., 120., p.line);
            let t = if f >= 1000. {
                format!("{}k", f / 1000.)
            } else {
                format!("{f}")
            };
            cv.text_mid(Mono, 9., x, 316., &t, p.dim);
        }
        for db in [-12, -6, 0, 6, 12] {
            let y = 236. - db as f32 * 5.;
            cv.hline(48., y, 414., p.line);
            cv.text_right(Mono, 9., 42., y + 3., &db.to_string(), p.dim);
        }
        let mut last = None;
        for (i, db) in v["curve"].as_array().into_iter().flatten().enumerate() {
            let pt = (
                48. + 414. * i as f32 / 216.,
                236. - num(db).clamp(-12., 12.) * 5.,
            );
            if let Some(prev) = last {
                cv.stroke(&[(prev, pt)], 1.6, p.acc);
            }
            last = Some(pt);
        }
        let b = &v["bands"][a.selected];
        let val = |i: usize, b: &Value| {
            a.preview
                .filter(|_| a.drag == Some(Point(i)))
                .unwrap_or((num(&b["hz"]), num(&b["db"])))
        };
        let (hz, db) = val(a.selected, b);
        btn(
            &mut cv,
            16.,
            337.,
            51.,
            &format!("#{:02}", a.selected + 1),
            Band,
            p.acc,
        );
        btn(
            &mut cv,
            73.,
            337.,
            68.,
            if b["on"] == true { "On" } else { "Bypass" },
            Enable,
            p.mint(),
        );
        cv.text(
            Mono,
            11.,
            152.,
            355.,
            &format!("{hz:.0} Hz   {db:+.1} dB"),
            p.fg,
        );
        btn(&mut cv, 319., 337., 33., "−", Q(-1), p.fg);
        cv.text_mid(
            Mono,
            11.,
            396.,
            355.,
            &format!("Q {:.2}", num(&b["q"])),
            p.peach(),
        );
        btn(&mut cv, 443., 337., 33., "+", Q(1), p.fg);
        cv.hline(16., 377., 460., p.line);
        let (msg, color) = if !a.error.is_empty() {
            (a.error.as_str(), p.peach())
        } else if v["bypassed"] == true {
            ("Temporary bypass · resume in Editor", p.peach())
        } else if enabled && v["active"] != true {
            ("Output changed · disable EQ to reset", p.peach())
        } else if enabled {
            ("Processing default output", p.mint())
        } else {
            ("Direct playback", p.dim)
        };
        cv.text(Sans, 12., 16., 403., &fit(Sans, 12., s, msg, 275.), color);
        cv.text_right(Mono, 10., 475., 403., "Drag a band to tune", p.dim);
        for (i, b) in v["bands"].as_array().into_iter().flatten().enumerate() {
            let (hz, db) = val(i, b);
            let x = 48. + 414. * (hz.max(20.) / 20.).log10() / 3.;
            let y = 236. - db.clamp(-12., 12.) * 5.;
            let color = if b["on"] == true {
                [p.acc, p.mint(), p.peach(), p.lilac()][i % 4]
            } else {
                p.dim
            };
            if i == a.selected || hover == Some(Act::Sound(Point(i))) {
                cv.ring(x - 12., y - 12., 24., 24., 12., color);
            }
            cv.rrect(x - 8., y - 8., 16., 16., 8., color);
            cv.text_mid(Bold, 10., x, y + 3.5, &(i + 1).to_string(), p.desk);
            zones.push(((x - 11., y - 11., 22., 22.), Act::Sound(Point(i))));
        }
    }
    zones.push(((78., 85., 342., 28.), Act::Sound(Volume)));
    (cv, h, zones)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Audio {
        let mut a = Audio::default();
        a.state = json!({"name":"Studio","names":["Studio","Flat"],"volume":54,"output":"DAC","bands":[{"hz":20,"db":0,"on":true,"kind":"bell","q":1.4}]});
        a
    }
    #[test]
    fn equalizer_shows_the_route_on_both_tabs() {
        let mut a = fixture();
        let p = &palette::PALETTES[0];
        assert_eq!(eq_status(&a, p).0, "EQ OFF");
        a.state["enabled"] = json!(true);
        assert_eq!(eq_status(&a, p).0, "EQ IDLE");
        a.state["active"] = json!(true);
        assert_eq!(eq_status(&a, p).0, "EQ LIVE");
        a.state["bypassed"] = json!(true);
        assert_eq!(eq_status(&a, p).0, "BYPASS");
        for tab in [Devices, Tuning] {
            a.action(tab);
            let (_, _, zones) = details(&a, p, 1., None);
            assert_eq!(zone_at(&zones, 415., 63.), Some(Act::Sound(Power)));
        }
    }
    #[test]
    fn dropdown_drag_and_list_targets_follow_logical_coordinates() {
        let mut a = fixture();
        a.action(Tuning);
        for scale in [1., 1.5, 2.] {
            let (_, _, zones) = details(&a, &palette::PALETTES[0], scale, None);
            assert_eq!(zone_at(&zones, 48., 236.), Some(Act::Sound(Point(0))));
            assert_eq!(zone_at(&zones, 249., 99.), Some(Act::Sound(Volume)));
        }
        a.start(Volume, 249., 99.);
        a.motion(555., 99.);
        assert!(a.release());
        assert_eq!(a.pending.pop_front(), Some(json!(["volume", 100])));
        a.start(Point(0), 48., 236.);
        a.motion(186., 206.);
        a.release();
        assert_eq!(a.pending[0][1]["edit"], json!({"hz":200.0,"db":6.0}));
        a.action(Profiles);
        let (_, _, zones) = details(&a, &palette::PALETTES[0], 1., None);
        assert_eq!(zone_at(&zones, 48., 210.), Some(Act::Sound(Pick(1))));
        a.action(Pick(1));
        assert_eq!(a.pending.back(), Some(&json!(["profile", "Flat"])));
        assert_eq!(a.list, None);
    }
    #[test]
    fn selecting_a_band_does_not_change_the_filter() {
        let mut a = fixture();
        a.start(Point(0), 48., 236.);
        a.motion(49., 237.);
        assert!(a.release());
        assert!(a.pending.is_empty());
    }
}
