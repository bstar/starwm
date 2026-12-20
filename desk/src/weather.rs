//! One bounded forecast process for every Playtronics output.
use super::*;
use std::process::{Child, Command, Stdio};
mod draw;
pub use draw::{bar, details, WIDTH};

struct Report {
    stale: bool,
    now: [String; 11],
    moon: [String; 5],
    hours: [[String; 5]; 8],
    days: [[String; 5]; 7],
}
fn parse(text: &str) -> Option<Report> {
    let mut lines = text.lines();
    let stale = match lines.next()? {
        "live" => false,
        "cached" => true,
        _ => return None,
    };
    fn row<const N: usize>(s: &str) -> Option<[String; N]> {
        s.split('\t')
            .map(String::from)
            .collect::<Vec<_>>()
            .try_into()
            .ok()
    }
    let now = row(lines.next()?)?;
    let moon = row(lines.next()?)?;
    let hours = lines
        .by_ref()
        .take(8)
        .map(row)
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    let days = lines
        .map(row)
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    Some(Report {
        stale,
        now,
        moon,
        hours,
        days,
    })
}

#[derive(Default)]
pub struct Weather {
    pub revision: u64,
    place: String,
    fahrenheit: bool,
    twelve: bool,
    report: Option<Report>,
    next: Option<Instant>,
    worker: Option<Child>,
    pub editing: Option<String>,
    error: bool,
}
fn path() -> std::path::PathBuf {
    ctl::path().with_file_name("weather")
}
fn finish(child: &mut Option<Child>) -> Option<Option<String>> {
    let c = child.as_mut()?;
    if matches!(c.try_wait(), Ok(None)) {
        return None;
    }
    Some(
        child
            .take()?
            .wait_with_output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok()),
    )
}
fn stop(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}
impl Drop for Weather {
    fn drop(&mut self) {
        stop(&mut self.worker);
    }
}
impl Weather {
    pub fn new(twelve: bool) -> Self {
        let config = std::fs::read_to_string(path()).unwrap_or_default();
        let mut w = Self::default();
        w.place = config.lines().next().unwrap_or("").trim().to_owned();
        w.fahrenheit = config.lines().nth(1) == Some("F");
        w.twelve = twelve;
        w
    }
    fn save(&self) {
        let file = path();
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let temp = file.with_extension("new");
        if let Err(e) = std::fs::write(&temp, format!("{}\n{}\n", self.place, self.unit()))
            .and_then(|_| std::fs::rename(temp, file))
        {
            eprintln!("starwm: weather settings: {e}");
        }
    }
    pub fn needs_city(&self) -> bool {
        self.place.is_empty()
    }
    fn unit(&self) -> &str {
        if self.fahrenheit {
            "F"
        } else {
            "C"
        }
    }
    pub fn key(&mut self, sym: u32) {
        let Some(city) = &mut self.editing else {
            return;
        };
        match sym {
            0xff1b => self.editing = None,
            RETURN | 0xff8d => {
                let value = city.trim().to_owned();
                self.editing = None;
                if !value.is_empty() {
                    self.place = value;
                    self.save();
                    self.reset();
                }
            }
            0xff08 => {
                city.pop();
            }
            _ => {
                let u = smithay::input::keyboard::xkb::keysym_to_utf32(sym.into());
                if let Some(c) = char::from_u32(u).filter(|c| !c.is_control()) {
                    if city.chars().count() < 52 {
                        city.push(c);
                    }
                }
            }
        }
        self.revision += 1;
    }
    pub fn action(&mut self, act: Act) {
        match act {
            Act::WeatherCity => {
                self.editing = if self.editing.is_some() {
                    None
                } else {
                    Some(String::new())
                };
            }
            Act::WeatherUnit => {
                self.fahrenheit = !self.fahrenheit;
                self.save();
                self.reset();
            }
            Act::WeatherRefresh if self.worker.is_none() => self.start(true),
            _ => {}
        }
        self.revision += 1;
    }
    fn reset(&mut self) {
        stop(&mut self.worker);
        self.report = None;
        self.next = None;
        self.error = false;
        self.revision += 1;
    }
    fn start(&mut self, force: bool) {
        if self.place.is_empty() {
            return;
        }
        self.worker = Command::new("python3")
            .args([
                "-I",
                "-c",
                include_str!("weather/forecast.py"),
                &self.place,
                self.unit(),
                if self.twelve { "12" } else { "24" },
            ])
            .arg(path().with_extension("json"))
            .arg(if force { "refresh" } else { "normal" })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        self.error = self.worker.is_none();
        self.next = Some(Instant::now() + Duration::from_secs(if self.error { 120 } else { 25 }));
        self.revision += 1;
    }
    pub fn poll(&mut self, twelve: bool) -> bool {
        let before = self.revision;
        if self.twelve != twelve {
            self.twelve = twelve;
            self.reset();
        }
        if self.worker.is_some() && self.next.is_some_and(|t| Instant::now() >= t) {
            stop(&mut self.worker);
            self.error = true;
            self.next = Some(Instant::now() + Duration::from_secs(120));
            self.revision += 1;
        }
        if let Some(result) = finish(&mut self.worker) {
            self.report = result.and_then(|r| parse(&r));
            self.error = self.report.is_none();
            let delay = if self.report.as_ref().is_some_and(|r| !r.stale) {
                900
            } else {
                120
            };
            self.next = Some(Instant::now() + Duration::from_secs(delay));
            self.revision += 1;
        }
        if self.worker.is_none() && self.next.is_none_or(|t| Instant::now() >= t) {
            self.start(false);
        }
        self.revision != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> String {
        let mut text=String::from("live\nBoston, Massachusetts\t30°F\t3\t0\t23°\t66%\t5 mph\t7:09 AM\t4:14 PM\t12:00 AM\t0.0 in\n0.36\tJan 7\tJan 15\tDec 24\tDec 31\n");
        for i in 0..8 {
            text.push_str(&format!("{i} AM\t30°\t20%\t{i}\t0\n"));
        }
        for i in 0..7 {
            text.push_str(&format!("Mon 21\t61\t30%\t{}\t{}\n", i + 20, i + 40));
        }
        text
    }
    #[test]
    fn weather_rejects_incomplete_data() {
        assert!(parse("live\nmissing").is_none());
        assert!(parse(&fixture().replace("live", "cached")).unwrap().stale);
    }
    #[test]
    fn forecast_centers_and_compacts_without_overlapping() {
        let mut weather = Weather::default();
        weather.report = parse(&fixture());
        let p = palette::named("midnight").unwrap();
        for scale in [1., 1.5, 2.] {
            let mut cv = Cv::new(1280, BAR, scale);
            for room in [12., 36., 100., 180., 500.] {
                let mut zones = vec![];
                bar(
                    &mut cv,
                    &p,
                    scale,
                    1280.,
                    640. - room / 2. - 8.,
                    640. + room / 2. + 8.,
                    &weather,
                    true,
                    &mut zones,
                );
                if room < 32. {
                    assert!(zones.is_empty());
                    continue;
                }
                let ((x, _, width, _), act) = zones[0];
                assert_eq!(act, Act::Weather);
                assert!((x + width / 2. - 640.).abs() < 0.01 && width <= room);
            }
            let (cv, h, zones) = details(&weather, &p, scale, None);
            assert_eq!(cv.h, (h as f32 * scale) as i32);
            assert_eq!(zones.len(), 3);
        }
    }
    #[test]
    fn location_editor_cancels_without_replacing_the_current_city() {
        let mut weather = Weather::default();
        weather.place = "Boston".into();
        weather.action(Act::WeatherCity);
        for c in "New York".chars() {
            weather.key(c as u32);
        }
        weather.key(0xff08);
        assert_eq!(weather.editing.as_deref(), Some("New Yor"));
        weather.key(0xff1b);
        assert!(weather.editing.is_none());
        assert_eq!(weather.place, "Boston");
    }
}
