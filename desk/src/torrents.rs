//! Active transfers only. Commands reference IDs, never names or paths.
use super::*;
use serde_json::Value;
pub const WIDTH: i32 = 460;
const PAGE: usize = 6;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Select(usize),
    Page(usize),
    Priority(u64, usize),
    Run(u64, &'static str, Option<usize>),
    Folder,
}
#[derive(Default)]
pub struct View {
    pub index: usize,
    pub page: usize,
    pub priority: Option<(u64, usize)>,
}
fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}
fn size(bytes: u64) -> String {
    let mut x = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if x < 1024. || unit == "TiB" {
            return if x < 10. && unit != "B" {
                format!("{x:.1} {unit}")
            } else {
                format!("{x:.0} {unit}")
            };
        }
        x /= 1024.;
    }
    unreachable!()
}
fn eta(t: &Value) -> String {
    if n(&t["status"]) != 4 || n(&t["rateDownload"]) == 0 {
        return "—".into();
    }
    let seconds = t["eta"]
        .as_u64()
        .unwrap_or_else(|| n(&t["leftUntilDone"]) / n(&t["rateDownload"]));
    match seconds {
        0..=59 => "< 1 min".into(),
        60..=3599 => format!("{} min", seconds / 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds / 60 % 60),
    }
}
fn pct(t: &Value) -> f32 {
    t["percentDone"].as_f64().unwrap_or(0.).clamp(0., 1.) as f32
}
pub fn bar(
    cv: &mut Cv,
    p: &Palette,
    right: f32,
    items: &[Value],
    hover: bool,
    zones: &mut Vec<Zone>,
) -> f32 {
    let x = right - 84.;
    if hover {
        cv.rrect(x, 5., 78., 26., 5., p.raise);
    }
    let t = &items[0];
    let label = if items.len() > 1 {
        format!("{} DL", items.len())
    } else if n(&t["status"]) == 0 {
        "HOLD".into()
    } else if t["files"].as_array().is_none_or(Vec::is_empty) {
        "META".into()
    } else {
        format!("{:.0}%", 100. * pct(t))
    };
    cv.fill(x + 13., 10., 2., 9., p.mint());
    for i in 0..5 {
        let d = i as f32;
        cv.fill(x + 9. + d, 15. + d, 10. - 2. * d, 1., p.mint());
    }
    cv.hline(x + 8., 23., 12., p.mint());
    cv.text(Font::MonoMedium, 12., x + 28., 21., &label, p.fg);
    cv.fill(x + 28., 25., 42., 2., p.line);
    cv.fill(x + 28., 25., 42. * pct(t), 2., p.mint());
    zones.push(((x, 0., 78., BAR as f32), Act::Torrents));
    x
}
fn button(
    cv: &mut Cv,
    p: &Palette,
    zones: &mut Vec<Zone>,
    hover: Option<Act>,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    ink: u32,
    control: Control,
) {
    let act = Act::Transfer(control);
    cv.rrect(
        x,
        y,
        w,
        24.,
        5.,
        if hover == Some(act) { p.line } else { p.raise },
    );
    cv.text(Font::MonoMedium, 11., x + 9., y + 16., title, ink);
    zones.push(((x, y, w, 24.), act));
}
pub fn details(
    v: &vpn::Vpn,
    view: &View,
    p: &Palette,
    s: f32,
    hover: Option<Act>,
) -> (Cv, i32, Vec<Zone>) {
    let items = v.items();
    let mut cv = Cv::new(WIDTH, 496, s);
    let mut zones = vec![];
    cv.rrect(0., 0., 460., 496., 9., p.panel);
    cv.ring(0., 0., 460., 496., 9., p.line);
    let i = view.index.min(items.len().saturating_sub(1));
    let Some(t) = items.get(i) else {
        return (cv, 496, zones);
    };
    let id = n(&t["id"]);
    let files = t["files"].as_array().map(Vec::as_slice).unwrap_or_default();
    let page = view.page.min(files.len().saturating_sub(1) / PAGE);
    let status = n(&t["status"]);
    let phase = match status {
        0 => "Paused",
        1 | 2 => "Checking",
        3 => "Queued",
        _ if files.is_empty() => "Metadata",
        _ => "Downloading",
    };
    cv.text(Font::MonoMedium, 12., 18., 27., "TRANSFERS", p.acc);
    let online = v.state() == "Connected";
    let region = v.data["region"]
        .as_str()
        .unwrap_or("")
        .replace('-', " ")
        .to_uppercase();
    cv.text_right(
        Font::MonoMedium,
        11.,
        442.,
        27.,
        &if online {
            format!("VPN  /  {region}")
        } else {
            "VPN  /  BLOCKED".into()
        },
        if online { p.mint() } else { p.peach() },
    );
    let title = fit(
        Font::Sans,
        18.,
        s,
        t["name"].as_str().unwrap_or("Torrent"),
        if items.len() > 1 { 316. } else { 422. },
    );
    cv.text(Font::Sans, 18., 18., 59., &title, p.fg);
    if items.len() > 1 {
        button(
            &mut cv,
            p,
            &mut zones,
            hover,
            340.,
            39.,
            28.,
            "<",
            p.fg,
            Control::Select((i + items.len() - 1) % items.len()),
        );
        cv.text(
            Font::Mono,
            11.,
            374.,
            55.,
            &format!("{}/{}", i + 1, items.len()),
            p.dim,
        );
        button(
            &mut cv,
            p,
            &mut zones,
            hover,
            414.,
            39.,
            28.,
            ">",
            p.fg,
            Control::Select((i + 1) % items.len()),
        );
    }
    let total = n(&t["sizeWhenDone"]);
    let left = n(&t["leftUntilDone"]);
    let info = if total > 0 {
        format!(
            "{phase}   {} / {}",
            size(total.saturating_sub(left)),
            size(total)
        )
    } else {
        format!("{phase}   Waiting for file list")
    };
    cv.text(Font::Mono, 12., 18., 84., &info, p.dim);
    cv.text_right(
        Font::MonoMedium,
        13.,
        442.,
        84.,
        &format!("{:.1}%", 100. * pct(t)),
        p.mint(),
    );
    cv.rrect(18., 94., 424., 6., 3., p.raise);
    if pct(t) > 0. {
        cv.rrect(18., 94., (424. * pct(t)).max(6.), 6., 3., p.mint());
    }
    for (j, (label, value)) in [
        ("DOWN", format!("{}/s", size(n(&t["rateDownload"])))),
        ("UP", format!("{}/s", size(n(&t["rateUpload"])))),
        ("PEERS", n(&t["peersConnected"]).to_string()),
        ("REMAINING", eta(t)),
    ]
    .iter()
    .enumerate()
    {
        let x = [18., 138., 248., 332.][j];
        cv.text(Font::Mono, 10., x, 123., label, p.dim);
        cv.text(Font::MonoMedium, 13., x, 143., value, p.fg);
    }
    let (text, op) = if status == 0 {
        ("Resume", "resume")
    } else {
        ("Pause", "pause")
    };
    button(
        &mut cv,
        p,
        &mut zones,
        hover,
        18.,
        158.,
        84.,
        text,
        p.acc,
        Control::Run(id, op, None),
    );
    if !files.is_empty() {
        button(
            &mut cv,
            p,
            &mut zones,
            hover,
            110.,
            158.,
            84.,
            "Verify",
            p.fg,
            Control::Run(id, "verify", None),
        );
    }
    button(
        &mut cv,
        p,
        &mut zones,
        hover,
        316.,
        158.,
        126.,
        "Open downloads",
        p.fg,
        Control::Folder,
    );
    cv.hline(18., 196., 424., p.line);
    cv.text(
        Font::MonoMedium,
        11.,
        18.,
        218.,
        &format!("FILES  /  {}", files.len()),
        p.acc,
    );
    cv.text_right(Font::Mono, 10., 353., 218., "SIZE     DONE", p.dim);
    cv.text_right(Font::Mono, 10., 436., 218., "PRIORITY", p.dim);
    for (j, f) in files.iter().enumerate().skip(page * PAGE).take(PAGE) {
        let y = 228. + (j % PAGE) as f32 * 36.;
        let path = f["name"].as_str().unwrap_or("");
        let name = path.rsplit('/').next().unwrap_or("");
        let bytes = n(&f["size"]);
        let done = n(&f["done"]);
        let (label, c) = match f["priority"].as_i64() {
            Some(1) => ("High", p.mint()),
            Some(-1) => ("Low", p.lilac()),
            Some(-2) => ("Skip", p.dim),
            _ => ("Normal", p.fg),
        };
        cv.text(
            Font::Sans,
            12.,
            18.,
            y + 13.,
            &fit(Font::Sans, 12., s, name, 200.),
            p.fg,
        );
        let folder = path.rsplit('/').nth(1).unwrap_or("");
        cv.text(
            Font::Sans,
            10.,
            18.,
            y + 28.,
            &fit(Font::Sans, 10., s, folder, 207.),
            p.dim,
        );
        if view.priority == Some((id, j)) {
            for (x, w, text, op, ink) in [
                (222., 45., "High", "high", p.mint()),
                (270., 61., "Normal", "normal", p.fg),
                (334., 40., "Low", "low", p.lilac()),
                (377., 43., "Skip", "skip", p.peach()),
            ] {
                button(
                    &mut cv,
                    p,
                    &mut zones,
                    hover,
                    x,
                    y + 3.,
                    w,
                    text,
                    ink,
                    Control::Run(id, op, Some(j)),
                );
            }
            button(
                &mut cv,
                p,
                &mut zones,
                hover,
                423.,
                y + 3.,
                22.,
                "×",
                p.dim,
                Control::Priority(id, j),
            );
            continue;
        }
        cv.text_right(Font::Mono, 11., 302., y + 17., &size(bytes), p.dim);
        let progress = done as f32 / bytes.max(1) as f32;
        cv.text_right(
            Font::Mono,
            11.,
            353.,
            y + 17.,
            &format!("{:.0}%", 100. * progress),
            p.fg,
        );
        cv.fill(240., y + 26., 113., 1., p.line);
        cv.fill(240., y + 26., 113. * progress, 1., c);
        button(
            &mut cv,
            p,
            &mut zones,
            hover,
            370.,
            y + 1.,
            72.,
            label,
            c,
            Control::Priority(id, j),
        );
    }
    if files.is_empty() {
        cv.text(
            Font::Sans,
            14.,
            18.,
            265.,
            "Finding peers and fetching metadata…",
            p.dim,
        );
    }
    let err = [&v.data["torrentError"], &t["errorString"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|v| !v.is_empty());
    cv.text(
        Font::Mono,
        11.,
        18.,
        473.,
        &fit(
            Font::Mono,
            11.,
            s,
            err.unwrap_or("Click a priority to change it"),
            288.,
        ),
        if err.is_some() { p.peach() } else { p.dim },
    );
    if page > 0 {
        button(
            &mut cv,
            p,
            &mut zones,
            hover,
            316.,
            457.,
            28.,
            "<",
            p.fg,
            Control::Page(page - 1),
        );
    }
    cv.text_right(
        Font::Mono,
        11.,
        401.,
        473.,
        &format!("{}/{}", page + 1, files.len().div_ceil(PAGE).max(1)),
        p.dim,
    );
    if (page + 1) * PAGE < files.len() {
        button(
            &mut cv,
            p,
            &mut zones,
            hover,
            414.,
            457.,
            28.,
            ">",
            p.fg,
            Control::Page(page + 1),
        );
    }
    (cv, 496, zones)
}

#[test]
fn file_controls_follow_page_and_transfer() {
    let mut v = vpn::Vpn::default();
    let files =
        vec![serde_json::json!({"name":"album/song.flac","size":100,"done":30,"priority":0}); 7];
    v.data = serde_json::json!({"state":"Connected","region":"atlanta","torrents":[{"id":42,"name":"Album","status":4,"files":files,"eta":3670,"rateDownload":1200}]});
    assert_eq!(eta(&v.items()[0]), "1h 01m");
    for s in [1., 1.25, 2.] {
        let (_, _, zones) = details(
            &v,
            &View {
                index: 0,
                page: 1,
                priority: None,
            },
            &palette::PALETTES[3],
            s,
            None,
        );
        assert_eq!(
            zone_at(&zones, 390., 238.),
            Some(Act::Transfer(Control::Priority(42, 6)))
        );
        assert_eq!(
            zone_at(&zones, 320., 467.),
            Some(Act::Transfer(Control::Page(0)))
        );
        assert_eq!(zone_at(&zones, 390., 276.), None);
    }
}
#[test]
#[ignore]
fn preview_live_transfer() {
    let mut v = vpn::Vpn::default();
    v.poll();
    let (cv, _, _) = details(&v, &View::default(), &palette::PALETTES[3], 1., None);
    std::fs::write(
        std::env::var("TRANSFER_PREVIEW").unwrap(),
        cv.px
            .iter()
            .flat_map(|p| p.to_le_bytes())
            .collect::<Vec<_>>(),
    )
    .unwrap();
}
