use super::*;
use Control::*;
pub const WIDTH: i32 = 460;
fn number(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}
fn bytes(v: &Value) -> String {
    let mb = number(v) as f64 / 1048576.;
    if mb >= 1024. {
        format!("{:.2} GiB", mb / 1024.)
    } else {
        format!("{mb:.1} MiB")
    }
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn movie(cv: &mut Cv, p: &Palette, s: f32, y: f32, m: &Value) {
    let d = &m["details"];
    let q = &m["quality"];
    cv.rrect(12., y, 436., 160., 6., p.raise);
    let title = d["title"].as_str().unwrap_or("Untitled").trim();
    cv.text(
        Font::Sans,
        15.,
        24.,
        y + 23.,
        &fit(Font::Sans, 15., s, title, 405.),
        p.fg,
    );
    let mode = m["mode"].as_str().unwrap_or("Media");
    let mut line = mode.to_owned();
    if let Some(r) = m["rendition"].as_str() {
        line += &format!(" · {r}p");
    }
    if let Some(enc) = m["encoder"].as_str() {
        line += &format!(" · {enc}");
    }
    if let Some(fps) = m["fps"].as_str().and_then(|n| n.parse::<f64>().ok()) {
        line += &format!(" · {fps:.2} fps");
    }
    if let Some(b) = q["bitrate_bps"].as_u64() {
        line += &format!(" · {:.1} Mbps target", b as f64 / 1e6);
    }
    cv.text(
        Font::MonoMedium,
        11.,
        24.,
        y + 46.,
        &fit(Font::MonoMedium, 11., s, &line, 408.),
        p.acc,
    );
    let secs = number(&d["duration_seconds"]);
    let mut meta = format!("Source {}×{}", number(&d["width"]), number(&d["height"]));
    if q["width"].is_number() {
        meta += &format!("  →  {}×{}", q["width"], q["height"]);
    }
    if secs > 0 {
        meta += &format!("   ·   {}h {:02}m", secs / 3600, secs / 60 % 60);
    }
    cv.text(Font::Sans, 13., 24., y + 69., &meta, p.fg);
    let mut state = if mode == "Original" {
        "Direct file".to_owned()
    } else if m["held"] == true {
        "Encoder on standby".to_owned()
    } else if m["workers"].is_number() {
        "FFmpeg running".to_owned()
    } else {
        "No encoder observed".to_owned()
    };
    if let Some(cores) = m["cores"].as_f64() {
        state += &format!(" · {cores:.1} cores");
    }
    cv.text(Font::Sans, 12., 24., y + 90., &state, p.fg);
    if m["segments"].is_number() {
        let cache = format!(
            "Cache · {} segments · {}",
            m["segments"],
            bytes(&m["cache"])
        );
        cv.text_right(Font::Sans, 12., 436., y + 90., &cache, p.dim);
    }
    let limit = number(&m["cache_limit"]);
    if limit > 0 && m["cache"].is_number() {
        cv.fill(24., y + 99., 412., 2., p.line);
        let fraction = (number(&m["cache"]) as f32 / limit as f32).min(1.);
        cv.fill(24., y + 99., 412. * fraction, 2., p.acc);
    }
    let rate = match m["mbps"].as_f64() {
        Some(v) => format!("{v:.1} Mbps sent · {}s avg", number(&m["window"])),
        None => "Measuring delivery…".to_string(),
    };
    cv.text(Font::MonoMedium, 12., 24., y + 123., &rate, p.fg);
    let rates = list(&m["rates"]);
    let peak = rates.iter().filter_map(Value::as_f64).fold(1_f64, f64::max);
    for (i, value) in rates.iter().rev().take(30).enumerate() {
        let height = (17. * value.as_f64().unwrap_or_default() / peak).max(1.) as f32;
        cv.fill(
            432. - i as f32 * 5.,
            y + 124. - height,
            3.,
            height,
            if height > 1. { p.acc } else { p.dim },
        );
    }
    let age = m["last_activity_seconds"].as_f64().unwrap_or_default() as u64;
    let activity = if number(&m["active_transfers"]) > 0 {
        "Transferring".into()
    } else {
        format!("Last request {age}s ago")
    };
    cv.text(Font::Sans, 12., 24., y + 146., &activity, p.dim);
    cv.text_right(
        Font::Sans,
        12.,
        436.,
        y + 146.,
        &format!(
            "{} requests · {} sent",
            number(&m["requests"]),
            bytes(&m["bytes"])
        ),
        p.dim,
    );
}
pub(crate) fn details(
    m: &Monitor,
    p: &Palette,
    s: f32,
    hover: Option<Act>,
) -> (Cv, i32, Vec<Zone>) {
    let data = &m.snapshot;
    let offline = m.status == Status::Offline && m.movies().is_empty();
    let clients = list(&data["clients"]);
    let films = m.movies().iter().skip(m.page * 2).take(2);
    let controls = data["settings"]["transport"].is_object();
    let rows = clients.len().min(4);
    let base = 136 + rows as i32 * 23;
    let footer = base
        + if m.movies().is_empty() {
            52
        } else {
            films.len() as i32 * 168
        };
    let h = if offline {
        154
    } else if m.settings {
        402
    } else {
        footer
            + if controls || m.movies().len() > 2 {
                62
            } else {
                28
            }
    };
    let mut cv = Cv::themed(WIDTH, h, s, p);
    let mut zones = vec![];
    cv.rrect(0., 0., 460., h as f32, 7., p.panel);
    cv.ring(0., 0., 460., h as f32, 7., p.line);
    cv.text(Font::MonoMedium, 13., 16., 26., "star/REEL", p.acc);
    let state = match m.status {
        Status::Online(n) => format!(
            "{} · {n} connected",
            if data["settings"]["transport"]["paused"] == true {
                "Paused"
            } else {
                "Ready"
            }
        ),
        Status::Waiting => "Preparing library".into(),
        Status::Offline => "Offline".into(),
        Status::Unknown => "No response".into(),
    };
    let color = if data["settings"]["transport"]["paused"] == true
        || number(&data["health"]["recent_errors"]) > 0
    {
        p.peach()
    } else {
        m.status.color(p)
    };
    cv.text_right(Font::MonoMedium, 12., 444., 26., &state, color);
    cv.fill(16., 39., 428., 1., p.line);
    let mut button = |cv: &mut Cv, x: f32, y: f32, w: f32, label: &str, act: Act, enabled: bool| {
        let enabled = enabled && !m.busy;
        let hot = enabled && hover == Some(act);
        cv.rrect(x, y, w, 30., 5., if hot { p.acc } else { p.raise });
        cv.text_mid(
            Font::Sans,
            13.,
            x + w / 2.,
            y + 20.,
            label,
            if hot {
                p.on
            } else if enabled {
                p.fg
            } else {
                p.dim
            },
        );
        if enabled {
            zones.push(((x, y, w, 30.), act));
        }
    };
    if offline {
        cv.text(
            Font::Sans,
            14.,
            16.,
            73.,
            "The movie server is offline.",
            p.fg,
        );
        button(
            &mut cv,
            12.,
            106.,
            436.,
            "Start server",
            Act::ReelStart,
            true,
        );
    } else if m.settings {
        let t = &m
            .draft
            .as_ref()
            .unwrap_or(data.get("settings").unwrap_or(&Value::Null))["transport"];
        for (i, (key, label)) in [
            ("paused", "Pause outgoing media"),
            ("hls_enabled", "Adaptive HLS"),
            ("originals_enabled", "Original files"),
            ("bandwidth_kbps", "Bandwidth limit"),
            ("max_transfers", "Concurrent transfers"),
        ]
        .iter()
        .enumerate()
        {
            let y = 51. + i as f32 * 39.;
            cv.text(Font::Sans, 14., 16., y + 20., label, p.fg);
            if let Some(b) = t[key].as_bool() {
                button(
                    &mut cv,
                    364.,
                    y,
                    80.,
                    if b { "On" } else { "Off" },
                    Act::ReelControl(Toggle(key)),
                    true,
                );
            } else {
                let n = number(&t[key]);
                let step = if i == 3 { 1000 } else { 1 };
                let value = if i != 3 {
                    n.to_string()
                } else if n == 0 {
                    "Unlimited".into()
                } else {
                    format!("{n} kbps")
                };
                cv.text_mid(Font::Mono, 12., 338., y + 20., &value, p.fg);
                for (x, l, delta) in [(232., "−", -step), (410., "+", step)] {
                    button(
                        &mut cv,
                        x,
                        y,
                        34.,
                        l,
                        Act::ReelControl(Step(key, delta)),
                        true,
                    );
                }
            }
        }
        cv.fill(16., 249., 428., 1., p.line);
        let dirty = m.draft.is_some();
        for (x, w, label, action, enabled) in [
            (16., 110., "Back", Back, !dirty),
            (134., 136., "Discard", Discard, dirty),
            (278., 166., "Apply settings", Apply, dirty),
        ] {
            button(
                &mut cv,
                x,
                261.,
                w,
                label,
                Act::ReelControl(action),
                enabled,
            );
        }
        let (left, right) = if m.confirm {
            (("Cancel", Cancel), ("Confirm disconnect", Disconnect))
        } else {
            (
                ("Clear idle cache", Clear),
                ("Disconnect transfers", Disconnect),
            )
        };
        for (x, (label, action)) in [(16., left), (234., right)] {
            button(
                &mut cv,
                x,
                308.,
                210.,
                label,
                Act::ReelControl(action),
                !dirty,
            );
        }
        let hint = if m.confirm {
            "Stop all open transfers? Players may reconnect."
        } else if !m.message.is_empty() {
            &m.message
        } else if dirty {
            "Changes apply to all clients after you choose Apply settings."
        } else {
            "Settings apply to this server until it restarts."
        };
        cv.text(
            Font::Sans,
            13.,
            16.,
            373.,
            &fit(Font::Sans, 13., s, hint, 424.),
            p.dim,
        );
    } else {
        cv.text(Font::Sans, 14., 16., 63., "Connected clients", p.fg);
        cv.text_right(
            Font::Mono,
            12.,
            444.,
            63.,
            &format!("{} HTTP transfers now", number(&data["transfers"])),
            p.dim,
        );
        for (i, client) in clients.iter().take(rows).enumerate() {
            let y = 86. + 23. * i as f32;
            cv.rrect(17., y - 8., 7., 7., 3.5, vpn::ICON_ACTIVE);
            let name = client["name"].as_str().unwrap_or("SSH client");
            let addr = client["address"].as_str().unwrap_or("");
            cv.text(
                Font::Sans,
                13.,
                33.,
                y,
                &fit(
                    Font::Sans,
                    13.,
                    s,
                    if name == addr { "SSH client" } else { name },
                    248.,
                ),
                p.fg,
            );
            cv.text_right(Font::Mono, 12., 444., y, addr, p.dim);
        }
        let y = base as f32;
        let health = &data["health"];
        if health.is_object() {
            let errors = number(&health["errors"]);
            let recent = number(&health["recent_errors"]);
            let label = if recent > 0 {
                format!("{recent} new errors · {errors} total")
            } else {
                format!("{errors} errors since startup")
            };
            cv.text(
                Font::Sans,
                12.,
                16.,
                y - 40.,
                &label,
                if recent > 0 { p.peach() } else { p.dim },
            );
            let minutes = health["uptime"].as_f64().unwrap_or_default() as u64 / 60;
            cv.text_right(
                Font::Sans,
                12.,
                444.,
                y - 40.,
                &format!(
                    "{} requests · up {}h {:02}m",
                    number(&health["requests"]),
                    minutes / 60,
                    minutes % 60
                ),
                p.dim,
            );
        }
        cv.fill(16., y - 30., 428., 1., p.line);
        cv.text(Font::MonoMedium, 11., 16., y - 12., "RECENT MOVIES", p.dim);
        cv.text_right(
            Font::Mono,
            11.,
            444.,
            y - 12.,
            &format!("{} total", bytes(&data["bytes"])),
            p.dim,
        );
        if m.movies().is_empty() {
            let msg = if !m.message.is_empty() {
                &m.message
            } else if data.is_null() {
                "Loading stream details…"
            } else {
                "No movie requests in the past 90 seconds."
            };
            cv.text(Font::Sans, 14., 16., y + 26., msg, p.dim);
        }
        for (i, film) in films.enumerate() {
            movie(&mut cv, p, s, y + i as f32 * 168., film)
        }
        let y = footer as f32 + 6.;
        if controls && m.movies().len() <= 2 {
            cv.text(
                Font::Sans,
                12.,
                16.,
                y + 20.,
                "Delivery rate and cache use per movie",
                p.dim,
            );
        }
        if controls {
            button(
                &mut cv,
                294.,
                y,
                150.,
                "Server controls",
                Act::ReelControl(Settings),
                true,
            );
        }
        if m.movies().len() > 2 {
            button(
                &mut cv,
                16.,
                y,
                72.,
                "Previous",
                Act::ReelControl(Page(m.page.saturating_sub(1))),
                m.page > 0,
            );
            cv.text_mid(
                Font::Mono,
                12.,
                127.,
                y + 20.,
                &format!("{} / {}", m.page + 1, m.movies().len().div_ceil(2)),
                p.fg,
            );
            button(
                &mut cv,
                166.,
                y,
                72.,
                "Next",
                Act::ReelControl(Page(m.page + 1)),
                (m.page + 1) * 2 < m.movies().len(),
            );
        }
    }
    (cv, h, zones)
}
