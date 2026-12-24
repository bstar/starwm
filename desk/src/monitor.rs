//! One sampler for all outputs. Sensor reads never block Wayland dispatch.
use super::*;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};
pub const WIDTH: i32 = 410;
const HISTORY: usize = 60;

#[derive(Default, Clone)]
struct Sample {
    cpu: Option<f32>,
    gpu: Option<f32>,
    ram: Option<f32>,
    used: f32,
    total: f32,
    cpu_temp: Option<f32>,
    gpu_temp: Option<f32>,
    rx: Option<f32>,
    tx: Option<f32>,
    interface: String,
}
impl Sample {
    fn values(&self) -> [Option<f32>; 5] {
        [self.cpu, self.ram, self.gpu, self.rx, self.tx]
    }
}
fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}
fn number(path: impl AsRef<Path>) -> Option<f32> {
    read(path).trim().parse::<f32>().ok().filter(|v| v.is_finite())
}
fn temperature(path: &Path) -> Option<f32> {
    number(path).map(|n| n / 1000.).filter(|v| (-40.0..150.0).contains(v))
}
fn counters(text: &str) -> Option<(u64, u64)> {
    let mut fields = text.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // Guest time is already included in user and nice time.
    let v = fields.take(8).map(str::parse::<u64>).collect::<Result<Vec<_>, _>>().ok()?;
    Some((v.iter().sum(), *v.get(3)? + v.get(4).copied().unwrap_or(0)))
}
fn usage(old: (u64, u64), new: (u64, u64)) -> Option<f32> {
    let total = new.0.checked_sub(old.0)?;
    let idle = new.1.checked_sub(old.1)?;
    (total > 0).then(|| 100. * total.saturating_sub(idle) as f32 / total as f32)
}
fn memory(text: &str) -> Option<(f32, f32)> {
    let kb = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    let total = kb("MemTotal:")?;
    let used = total.saturating_sub(kb("MemAvailable:")?);
    (total > 0).then_some((used as f32 / 1048576., total as f32 / 1048576.))
}
fn network(routes: &str, dev: &str) -> Option<(String, u64, u64)> {
    let default = routes
        .lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            let iface = f.next()?;
            if f.next()? != "00000000" {
                return None;
            }
            Some((f.nth(4)?.parse::<u32>().ok()?, iface))
        })
        .min()
        .map(|v| v.1);
    dev.lines()
        .filter_map(|line| {
            let (name, data) = line.split_once(':')?;
            let name = name.trim();
            if name == "lo" {
                return None;
            }
            let mut f = data.split_whitespace();
            Some((
                name.to_owned(),
                f.next()?.parse::<u64>().ok()?,
                f.nth(7)?.parse::<u64>().ok()?,
            ))
        })
        .max_by_key(|(name, r, t)| (Some(name.as_str()) == default, r.saturating_add(*t)))
}
fn sensors(dir: &str) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}
fn sample(tx: mpsc::SyncSender<Sample>) {
    let thermal = sensors("/sys/class/hwmon")
        .find(|p| matches!(read(p.join("name")).trim(), "k10temp" | "coretemp" | "zenpower"))
        .map(|p| p.join("temp1_input"));
    let gpu = sensors("/sys/class/drm")
        .filter(|p| p.join("device/gpu_busy_percent").is_file())
        .min()
        .map(|p| p.join("device"));
    let gpu_temp = gpu
        .as_ref()
        .and_then(|p| fs::read_dir(p.join("hwmon")).ok()?.flatten().next())
        .map(|d| d.path().join("temp1_input"));
    let mut prior_cpu = None;
    let mut prior_net = None;
    let mut last = Instant::now();
    loop {
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().max(0.001);
        last = now;
        let mut v = Sample::default();
        let cpu = counters(&read("/proc/stat"));
        v.cpu = prior_cpu.zip(cpu).and_then(|(a, b)| usage(a, b));
        prior_cpu = cpu;
        if let Some((used, total)) = memory(&read("/proc/meminfo")) {
            v.used = used;
            v.total = total;
            v.ram = Some(100. * used / total);
        }
        v.cpu_temp = thermal.as_deref().and_then(temperature);
        v.gpu_temp = gpu_temp.as_deref().and_then(temperature);
        v.gpu = gpu
            .as_ref()
            .and_then(|p| number(p.join("gpu_busy_percent")))
            .filter(|n| (0.0..=100.0).contains(n));
        let net = network(&read("/proc/net/route"), &read("/proc/net/dev"));
        if let Some((name, rx, up)) = &net {
            v.interface = name.clone();
            if let Some((old, a, b)) = prior_net {
                if old == *name {
                    v.rx = rx.checked_sub(a).map(|n| n as f32 / dt);
                    v.tx = up.checked_sub(b).map(|n| n as f32 / dt);
                }
            }
        }
        prior_net = net;
        if tx.send(v).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
#[derive(Default)]
pub struct Stats {
    rx: Option<mpsc::Receiver<Sample>>,
    history: VecDeque<Sample>,
    pub revision: u64,
}
impl Stats {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("starwm-stats".into())
            .spawn(move || sample(tx));
        Self {
            rx: Some(rx),
            ..Self::default()
        }
    }
    pub fn poll(&mut self) -> bool {
        let Some(v) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) else {
            return false;
        };
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(v);
        self.revision += 1;
        true
    }
    fn series(&self, i: usize) -> Vec<Option<f32>> {
        let values: Vec<_> = self.history.iter().map(|v| v.values()[i]).collect();
        let max = if i < 3 {
            100.
        } else {
            values.iter().flatten().copied().fold(1024., f32::max)
        };
        values.into_iter().map(|v| v.map(|n| (n / max).clamp(0., 1.))).collect()
    }
}
fn rate(v: Option<f32>) -> String {
    let Some(mut n) = v else { return "—".into() };
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if n < 1024. || unit == "GiB" {
            return if n >= 10. || unit == "B" {
                format!("{n:.0} {unit}/s")
            } else {
                format!("{n:.1} {unit}/s")
            };
        }
        n /= 1024.;
    }
    unreachable!()
}
fn pct(v: Option<f32>) -> String {
    v.map_or_else(|| "—".into(), |n| format!("{n:.0}%"))
}
fn colors(p: &Palette) -> [u32; 5] {
    if p.fg & 255 < p.panel & 255 {
        [p.acc, 0xff6345a8, 0xff007365, 0xff1764a5, 0xffa44866]
    } else {
        [p.acc, 0xffb9a0ff, 0xff63d9b0, 0xff72bfff, 0xffff93ac]
    }
}
fn graph(cv: &mut Cv, data: &[Option<f32>], x: f32, y: f32, w: f32, h: f32, color: u32) {
    let dx = w / (HISTORY - 1) as f32;
    let mut prev = None;
    let mut lines = vec![];
    for (i, n) in data.iter().enumerate() {
        let px = x + w - (data.len() - 1 - i) as f32 * dx;
        let point = n.map(|n| (px, y + h - n * (h - 1.) - 1.));
        if let Some((ax, ay)) = point {
            if let Some(start) = prev {
                lines.push((start, (ax, ay)));
            }
            if dx >= 2. {
                cv.fill(ax - dx / 2., ay, dx, y + h - ay, 0x23000000 | (color & 0xffffff));
            }
            if i + 1 == data.len() {
                cv.rrect(ax - 1.5, ay - 1.5, 3., 3., 1.5, color);
            }
        }
        prev = point;
    }
    if !lines.is_empty() {
        cv.stroke(&lines, 1.35, color);
    }
}
fn meter_colors(p: &Palette, v: &Sample) -> [u32; 3] {
    let [cool, warm, hot] = if p.fg & 255 < p.panel & 255 {
        [0x00676b, 0x895000, 0xa62c35]
    } else {
        [0x83dcd5, 0xffc16c, 0xff7178]
    };
    let blend = |a, b, fraction: f32| {
        0xff000000 | palette::mix(a, b, (fraction.clamp(0., 1.) * 255.).round() as u32)
    };
    let thermal = |temp: Option<f32>| {
        temp.map_or(p.dim, |t| {
            let base = blend(cool, warm, (t - 55.) / 20.);
            blend(base, hot, (t - 75.) / 20.)
        })
    };
    let ram = blend(colors(p)[1], hot, (v.ram.unwrap_or_default() - 70.) / 25.);
    [thermal(v.cpu_temp), thermal(v.gpu_temp), ram]
}

fn meters(cv: &mut Cv, p: &Palette, v: &Sample, left: f32) {
    const HEIGHT: f32 = 18.;
    let top = (BAR as f32 - HEIGHT) / 2.;
    let colors = meter_colors(p, v);
    // Keep every slot in place, even on machines without a GPU sensor.
    for (i, load) in [v.cpu, v.gpu, v.ram].into_iter().enumerate() {
        let x = left + 6. + i as f32 * 12.;
        let Some(load) = load else {
            cv.ring(x, top, 8., HEIGHT, 2., p.line);
            continue;
        };
        let ink = colors[i];
        cv.rrect(x, top, 8., HEIGHT, 2., 0x30000000 | (ink & 0xffffff));
        // Keep a visible temperature swatch even at zero utilization.
        let height = (HEIGHT * load / 100.).round().clamp(2., HEIGHT);
        cv.rrect(x, top + HEIGHT - height, 8., height, 2., ink);
    }
}

pub fn bar(cv: &mut Cv, p: &Palette, b: &Bar, right: f32, available: f32, zones: &mut Vec<Zone>) -> f32 {
    const WIDTH: f32 = 44.;
    let Some(v) = b.stats.history.back() else { return right };
    if available < WIDTH {
        return right;
    }
    let left = right - WIDTH;
    if b.hover == Some(Act::Monitor) || b.monitor_open {
        cv.rrect(left, 4., WIDTH, 28., 5., p.raise);
    }
    meters(cv, p, v, left);
    zones.push(((left, 0., WIDTH, BAR as f32), Act::Monitor));
    left - 6.
}

pub fn details(stats: &Stats, p: &Palette, s: f32) -> (Cv, i32, Vec<Zone>) {
    let h = 388;
    let mut cv = Cv::themed(WIDTH, h, s, p);
    cv.rrect(0., 0., WIDTH as f32, h as f32, 12., p.panel);
    cv.ring(0., 0., WIDTH as f32, h as f32, 12., p.line);
    let Some(v) = stats.history.back() else {
        return (cv, h, vec![]);
    };
    cv.text(Font::SansMedium, 17., 18., 31., "System monitor", p.fg);
    cv.text_right(Font::Mono, 11., 390., 30., "60 s history", p.dim);
    let colors = colors(p);
    for (i, label) in ["Processor", "Memory", "Graphics", "Download", "Upload"].iter().enumerate() {
        let y = 49. + i as f32 * 66.;
        cv.hline(18., y, 374., p.line);
        let value = v.values()[i];
        let detail = match i {
            0 | 2 => if i == 0 { v.cpu_temp } else { v.gpu_temp }.map_or_else(String::new, |t| format!("{t:.0} °C")),
            1 if v.total > 0. => format!("{:.1} / {:.1} GiB", v.used, v.total),
            1 => String::new(),
            _ => v.interface.clone(),
        };
        cv.text(Font::SansMedium, 14., 18., y + 26., label, p.fg);
        cv.text(Font::Mono, 11., 18., y + 45., &fit(Font::Mono, 11., s, &detail, 129.), p.dim);
        let text = if i < 3 { pct(value) } else { rate(value) };
        cv.text_right(Font::MonoMedium, 13., 390., y + 37., &text, colors[i]);
        cv.hline(152., y + 51., 137., p.line);
        graph(&mut cv, &stats.series(i), 153., y + 15., 134., 36., colors[i]);
    }
    (cv, h, vec![])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_meters_keep_cpu_gpu_memory_order_and_scale_independently() {
        let p = &palette::PALETTES[0];
        let mut v = Sample {
            cpu: Some(25.), gpu: Some(50.), ram: Some(100.),
            cpu_temp: Some(55.), gpu_temp: Some(75.), ..Sample::default()
        };
        let [cpu, gpu, ram] = meter_colors(p, &v);
        assert_eq!([cpu, gpu, ram], [0xff83dcd5, 0xffffc16c, 0xffff7178]);
        for scale in [1., 1.5, 2.] {
            let mut cv = Cv::new(44, BAR, scale);
            meters(&mut cv, p, &v, 0.);
            let pixel = |x: f32, y: f32| cv.px[(y * scale) as usize * cv.w as usize + (x * scale) as usize];
            for (x, top, color) in [(10., 22., cpu), (22., 18., gpu), (34., 9., ram)] {
                assert_eq!(pixel(x, top + 1.), color);
                assert_ne!(pixel(x, top - 1.), color);
                assert_eq!(pixel(x, 25.), color);
            }
        }
        v.cpu_temp = None;
        v.gpu_temp = Some(99.);
        v.ram = Some(70.);
        assert_eq!(meter_colors(p, &v), [p.dim, ram, colors(p)[1]]);
    }

    #[test]
    fn cpu_excludes_guest_and_counts_wait_as_idle() {
        let first = counters("cpu  20 10 5 60 5 0 0 0 20 10").unwrap();
        assert_eq!(first, (100, 65));
        assert_eq!(usage(first, (200, 140)), Some(25.));
        assert_eq!(usage(first, first), None);
        assert_eq!(usage(first, (1, 0)), None);
    }

    #[test]
    fn memory_counts_reclaimable_cache_as_available() {
        assert_eq!(
            memory("MemTotal: 8388608 kB\nMemFree: 0 kB\nMemAvailable: 2097152 kB"),
            Some((6., 8.))
        );
        assert_eq!(memory("MemTotal: 0 kB"), None);
    }

    #[test]
    fn network_follows_lowest_metric_default_route() {
        let routes = "eth0 00000000 0 3 0 0 50\nwlan0 00000000 0 3 0 0 600";
        let dev = "lo: 999 0 0 0 0 0 0 0 999\neth0: 10 1 2 3 4 5 6 7 20\nwlan0: 800 0 0 0 0 0 0 0 600";
        assert_eq!(network(routes, dev), Some(("eth0".into(), 10, 20)));
        assert_eq!(rate(Some(1536.)), "1.5 KiB/s");
        assert_eq!(rate(None), "—");
    }

    #[test]
    fn history_is_bounded_and_scales_network_independently() {
        let (tx, rx) = mpsc::channel();
        let mut stats = Stats {
            rx: Some(rx),
            ..Stats::default()
        };
        for n in 0..=60 {
            tx.send(Sample {
                cpu: Some(n as f32),
                rx: Some(4096.),
                tx: Some(512.),
                ..Sample::default()
            })
            .unwrap();
            assert!(stats.poll());
        }
        assert_eq!(stats.history.len(), 60);
        assert_eq!(stats.series(0)[0], Some(0.01));
        assert_eq!(stats.series(3)[59], Some(1.));
        assert_eq!(stats.series(4)[59], Some(0.5));
    }
}
