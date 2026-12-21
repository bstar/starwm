use super::*;
use Font::{Mono, MonoMedium as Bold, SansMedium as Sans};
pub const WIDTH: i32 = 492;
const RAIN_BLUE: u32 = 0xFF84D6FF;
fn code(s: &str) -> u8 {
    s.parse().unwrap_or(255)
}
fn condition(n: u8) -> &'static str {
    match n {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51..=55 => "Drizzle",
        56..=57 | 66..=67 => "Freezing rain",
        61..=65 => "Rain",
        71..=77 | 85..=86 => "Snow",
        80..=82 => "Showers",
        95..=99 => "Thunderstorms",
        _ => "Unknown",
    }
}
fn moon(cv: &mut Cv, x: f32, y: f32, r: f32, phase: f32, p: &Palette) {
    let angle = phase * std::f32::consts::TAU;
    let steps = (2. * r) as i32;
    for j in 0..steps {
        let dy = j as f32 + 0.5 - r;
        let half = (r * r - dy * dy).max(0.).sqrt();
        cv.fill(x - half, y + dy - 0.5, half * 2., 1., p.line);
        let lit = half * (1. - angle.cos());
        cv.fill(
            if phase < 0.5 {
                x + half - lit
            } else {
                x - half
            },
            y + dy - 0.5,
            lit,
            1.,
            p.lilac(),
        );
    }
}
fn icon(cv: &mut Cv, p: &Palette, x: f32, y: f32, k: f32, n: u8, day: bool) {
    let dot = |cv: &mut Cv, a: f32, b: f32, r: f32, c| {
        cv.rrect(
            x + (a - r) * k,
            y + (b - r) * k,
            2. * r * k,
            2. * r * k,
            r * k,
            c,
        )
    };
    if n <= 2 {
        let (dx, dy) = if n == 0 { (0., 0.) } else { (-3., -3.) };
        if day {
            dot(cv, dx, dy, 3.5, p.peach());
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                dot(cv, dx + 6. * a.cos(), dy + 6. * a.sin(), 0.85, p.peach());
            }
        } else {
            dot(cv, dx, dy, 6., p.lilac());
            dot(cv, dx + 2.8, dy - 2., 5.4, p.panel);
        }
        if n == 0 {
            return;
        }
    }
    let c = if n >= 95 { p.lilac() } else { p.fg };
    let v = if n <= 2 {
        2.
    } else if n >= 45 {
        -2.
    } else {
        0.
    };
    dot(cv, -4., v + 1., 3., c);
    dot(cv, 0., v - 1., 4., c);
    dot(cv, 4., v + 1., 3., c);
    cv.fill(x - 4. * k, y + v * k, 8. * k, 4. * k, c);
    if n == 45 || n == 48 {
        for a in [4., 7.] {
            cv.fill(x - 5. * k, y + a * k, 10. * k, k, p.dim);
        }
    } else if n >= 95 {
        cv.stroke(
            &[
                ((x + k, y + 2. * k), (x - 2. * k, y + 6. * k)),
                ((x - 2. * k, y + 6. * k), (x + k, y + 6. * k)),
                ((x + k, y + 6. * k), (x - k, y + 9. * k)),
            ],
            1.4 * k,
            p.peach(),
        );
    } else if n >= 51 {
        for a in [-4., 0., 4.] {
            if matches!(n,71..=77|85..=86) {
                dot(cv, a, 5., 1.1, p.lilac())
            } else {
                cv.stroke(
                    &[((x + a * k, y + 4. * k), (x + (a - 1.) * k, y + 7. * k))],
                    1.3 * k,
                    RAIN_BLUE,
                );
            }
        }
    }
}
fn sun(cv: &mut Cv, x: f32, y: f32, rise: bool, c: u32) {
    // Leave the central ray open for the direction arrow.
    let x = x.floor() + 0.5;
    let base = y + 4.5;
    let dir = if rise { -1. } else { 1. };
    let tip = y - 5.5 + dir * 2.5;
    let wing = tip - dir * 2.5;
    let mut lines = vec![
        ((x - 9., base), (x + 9., base)),
        ((x - 5., base + 3.), (x + 5., base + 3.)),
        ((x, tip), (x, tip - dir * 5.)),
        ((x - 2.5, wing), (x, tip)),
        ((x + 2.5, wing), (x, tip)),
    ];
    for side in [-1., 1.] {
        lines.push(((x + side * 5., y - 1.), (x + side * 6.5, y - 2.5)));
        lines.push(((x + side * 7., y + 1.5), (x + side * 9., y + 1.)));
    }
    let point = |i: i32| {
        let angle = i as f32 * std::f32::consts::PI / 12.;
        (x + 4.5 * angle.cos(), base - 4.5 * angle.sin())
    };
    lines.extend((0..12).map(|i| (point(i), point(i + 1))));
    cv.stroke(&lines, 1.6, c);
}
pub fn bar(
    cv: &mut Cv,
    p: &Palette,
    s: f32,
    w: f32,
    left: f32,
    right: f32,
    weather: &Weather,
    hot: bool,
    zones: &mut Vec<Zone>,
) -> f32 {
    let mid = w / 2.;
    let room = 2. * (mid - left - 8.).min(right - mid - 8.);
    if room < 32. {
        return right;
    }
    let mut items = vec![];
    let (n, day) = if let Some(r) = &weather.report {
        let a = &r.now;
        items.push((a[1].clone(), p.fg, 13.));
        items.push((r.hours[0][2].clone(), p.acc, 12.));
        items.push((a[7].clone(), p.peach(), 12.));
        items.push((a[8].clone(), p.lilac(), 12.));
        (code(&a[2]), a[3] == "1")
    } else {
        let text = if weather.error {
            "Weather offline"
        } else if weather.place.is_empty() {
            "Set weather city"
        } else {
            "Weather…"
        };
        items.push((text.into(), p.dim, 11.));
        (1, true)
    };
    // Measure the ink of each symbol separately so both sides of every
    // divider have the same breathing room, even beside the narrow drop.
    const ICON: [f32; 4] = [18., 8., 20., 20.];
    const LABEL_GAP: f32 = 6.;
    const INSET: f32 = 10.;
    let widths: Vec<_> = items.iter().enumerate()
        .map(|(i, (text, _, size))| ICON[i] + LABEL_GAP + measure(Bold, *size, s, text))
        .collect();
    // Tighten the gutters before dropping the sun times on smaller outputs.
    let (count, pad, width) = [4, 2, 1].into_iter()
        .filter(|&count| count <= widths.len())
        .find_map(|count| {
            let content = widths[..count].iter().sum::<f32>() + 2. * INSET;
            [12., 8., 6.].into_iter().find_map(|pad| {
                let width = content + (count - 1) as f32 * (2. * pad + 1.);
                (width <= room).then_some((count, pad, width))
            })
        })
        .unwrap_or((0, 0., 32.));
    let start = mid - width / 2.;
    if hot {
        cv.rrect(start, 4., width, 28., 5., p.raise);
    }
    let mut x = start + INSET;
    let center = if count == 0 { mid } else { x + ICON[0] / 2. };
    icon(cv, p, center, 18., 1., n, day);
    for (i, (text, c, size)) in items.iter().take(count).enumerate() {
        if i > 0 {
            cv.vline(x + pad, 11., 14., p.line);
            x += 2. * pad + 1.;
            let a = x + ICON[i] / 2.;
            if i == 1 {
                cv.rrect(a - 3.5, 17., 7., 7., 3.5, RAIN_BLUE);
                for j in 0..6 {
                    let v = j as f32 * 0.6;
                    cv.fill(a - v, 12. + j as f32, v * 2. + 1., 1., RAIN_BLUE);
                }
            } else {
                sun(cv, a, 19., i == 2, *c)
            }
        }
        x += ICON[i] + LABEL_GAP;
        x += cv.text(Bold, *size, x, 22.5, text, *c);
    }
    if weather.error || weather.report.as_ref().is_some_and(|r| r.stale) {
        cv.fill(start + 3., 27., 4., 2., p.peach());
    }
    zones.push(((start, 0., width, BAR as f32), Act::Weather));
    start - 12.
}

pub fn details(w: &Weather, p: &Palette, s: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let h = if w.editing.is_some() {
        166
    } else if w.report.is_some() {
        568
    } else {
        146
    };
    let mut cv = Cv::new(WIDTH, h, s);
    let mut zones = vec![];
    let width = WIDTH as f32;
    cv.rrect(0., 0., width, h as f32, 9., p.panel);
    cv.ring(0., 0., width, h as f32, 9., p.line);
    cv.text(Bold, 11., 18., 27., "WEATHER", p.acc);
    for (x, len, text, act) in [
        (
            256.,
            90.,
            if w.editing.is_some() {
                "Cancel"
            } else {
                "Location"
            },
            Act::WeatherCity,
        ),
        (
            352.,
            44.,
            if w.fahrenheit { "°F" } else { "°C" },
            Act::WeatherUnit,
        ),
        (
            402.,
            72.,
            if w.worker.is_some() { "…" } else { "Refresh" },
            Act::WeatherRefresh,
        ),
    ] {
        cv.rrect(
            x,
            9.,
            len,
            26.,
            4.,
            if hover == Some(act) { p.line } else { p.raise },
        );
        cv.text_mid(Sans, 12., x + len / 2., 26., text, p.fg);
        zones.push(((x, 9., len, 26.), act));
    }
    cv.hline(1., 44., width - 2., p.line);
    if let Some(city) = &w.editing {
        cv.text(Sans, 13., 18., 68., "City or city, full region name", p.fg);
        cv.rrect(18., 80., 456., 37., 5., p.desk);
        cv.ring(18., 80., 456., 37., 5., p.acc);
        let shown = fit(Mono, 13., s, city, 426.);
        let end = cv.text(Mono, 13., 29., 103., &shown, p.fg);
        cv.fill(30. + end, 90., 1., 17., p.acc);
        cv.text(Mono, 11., 18., 143., "Enter  Search Open-Meteo", p.mint());
        cv.text_right(Mono, 11., 474., 143., "Esc  Cancel", p.dim);
        return (cv, h, zones);
    }
    let Some(r) = &w.report else {
        let title = if w.error {
            "Forecast unavailable"
        } else if w.place.is_empty() {
            "Choose your city"
        } else {
            "Updating forecast…"
        };
        cv.text(Sans, 19., 18., 80., title, p.fg);
        cv.text(
            Mono,
            11.,
            18.,
            109.,
            if w.error {
                "Check your city or connection and try Refresh."
            } else {
                "Location  ·  City, region  ·  Data from Open-Meteo"
            },
            p.dim,
        );
        return (cv, h, zones);
    };
    let a = &r.now;
    cv.text(Sans, 17., 18., 71., &fit(Sans, 17., s, &a[0], 270.), p.fg);
    cv.text_right(
        Mono,
        11.,
        474.,
        70.,
        &format!("{}  {}", if r.stale { "CACHED" } else { "LOCAL" }, a[9]),
        if r.stale { p.peach() } else { p.dim },
    );
    icon(&mut cv, p, 42., 108., 2.75, code(&a[2]), a[3] == "1");
    cv.text(Bold, 29., 78., 117., &a[1], p.fg);
    cv.text(Sans, 14., 198., 102., condition(code(&a[2])), p.fg);
    cv.text(
        Mono,
        11.,
        198.,
        123.,
        &format!("Feels {}   RH {}   Wind {}", a[4], a[5], a[6]),
        p.dim,
    );
    cv.rrect(14., 141., 464., 97., 6., p.desk);
    for (i, row) in r.hours.iter().enumerate() {
        let x = 43. + i as f32 * 58.;
        cv.text_mid(
            Mono,
            10.,
            x,
            160.,
            &row[0],
            if i == 0 { p.mint() } else { p.dim },
        );
        icon(&mut cv, p, x, 180., 1., code(&row[3]), row[4] == "1");
        cv.text_mid(Bold, 13., x, 207., &row[1], p.fg);
        cv.text_mid(Mono, 10., x, 226., &row[2], p.acc);
    }
    cv.text(Bold, 11., 18., 262., "SEVEN DAYS", p.mint());
    cv.text_right(
        Mono,
        11.,
        474.,
        262.,
        &format!("Today  ·  {} precip", a[10]),
        p.acc,
    );
    let range = |d: &[String; 5]| {
        (
            d[3].parse::<f32>().unwrap_or(0.),
            d[4].parse::<f32>().unwrap_or(0.),
        )
    };
    let low = r
        .days
        .iter()
        .map(|d| range(d).0)
        .fold(f32::INFINITY, f32::min);
    let high = r
        .days
        .iter()
        .map(|d| range(d).1)
        .fold(f32::NEG_INFINITY, f32::max);
    for (i, d) in r.days.iter().enumerate() {
        let y = 284. + i as f32 * 23.;
        cv.text(
            Bold,
            11.,
            18.,
            y,
            &d[0],
            if i == 0 { p.mint() } else { p.fg },
        );
        icon(&mut cv, p, 93., y - 4., 0.88, code(&d[1]), true);
        cv.text(Sans, 12., 114., y, condition(code(&d[1])), p.dim);
        cv.text_right(Mono, 11., 255., y, &d[2], p.acc);
        cv.text_right(Mono, 12., 306., y, &format!("{}°", d[3]), p.lilac());
        let (lo, hi) = range(d);
        let k = 114. / (high - low).max(1.);
        cv.rrect(316., y - 6., 114., 4., 2., p.line);
        cv.rrect(
            316. + (lo - low) * k,
            y - 6.,
            ((hi - lo) * k).max(2.),
            4.,
            2.,
            p.peach(),
        );
        cv.text_right(Bold, 12., 474., y, &format!("{}°", d[4]), p.fg);
    }
    cv.hline(18., 439., 456., p.line);
    for (i, label) in ["Sunrise", "Sunset"].iter().enumerate() {
        let y = 465. + i as f32 * 33.;
        let c = if i == 0 { p.peach() } else { p.lilac() };
        sun(&mut cv, 27., y - 4., i == 0, c);
        cv.text(Sans, 12., 44., y, label, p.dim);
        cv.text_right(Bold, 12., 170., y, &a[7 + i], c);
    }
    cv.vline(189., 452., 71., p.line);
    let phase = r.moon[0].parse::<f32>().unwrap_or(0.);
    let label = [
        "New moon",
        "Waxing crescent",
        "First quarter",
        "Waxing gibbous",
        "Full moon",
        "Waning gibbous",
        "Last quarter",
        "Waning crescent",
    ][(phase * 8.).round() as usize % 8];
    let light = 50. * (1. - (phase * std::f32::consts::TAU).cos());
    moon(&mut cv, 221., 473., 17., phase, p);
    cv.text(Sans, 14., 250., 469., label, p.lilac());
    cv.text(
        Mono,
        11.,
        250.,
        487.,
        &format!("{light:.0}% illuminated"),
        p.dim,
    );
    for i in 0..4 {
        let x = 211. + i as f32 * 68.;
        let q = ((phase * 4.).ceil() as usize + i) % 4;
        moon(&mut cv, x, 512., 6., q as f32 / 4., p);
        cv.text(Mono, 10., x + 10., 516., &r.moon[q + 1], p.dim);
    }
    cv.hline(18., 533., 456., p.line);
    cv.text(Mono, 10., 18., 554., "Open-Meteo  ·  Local times", p.dim);
    cv.text_right(Mono, 10., 474., 554., "Lunar dates approximate", p.dim);
    (cv, h, zones)
}
