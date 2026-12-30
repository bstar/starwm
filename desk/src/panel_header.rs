//! Scale Marks belongs to the panel cell. Clients keep their entire input area.
use super::*;

pub(super) const HEIGHT: i32 = 32;

pub(super) fn content((x, y, w, h): ctl::Rect, left: i32, divider: i32) -> ctl::Rect {
    let inset = HEIGHT + divider;
    (x + left, y + inset, w - 1, h - inset)
}

fn identity(app: &str) -> (&str, String, &'static str) {
    let (name, context) = match app {
        "startwitter" => ("X", "Following"),
        "applemusic" => ("Apple Music", "Library"),
        "starcord" => ("starcord", "Discord"),
        "starmessages" => ("starmessages", "iMessage"),
        "staramp" => ("staramp", "Player"),
        "starweather" => ("starweather", "Today"),
        "storage" => ("storage", "Volumes"),
        "whatsapp" => ("whatsapp", "Chats"),
        _ => (app, ""),
    };
    let (prefix, suffix) = match name.strip_prefix("star").filter(|s| !s.is_empty()) {
        Some(s) => ("star/", s),
        _ => ("", name),
    };
    (prefix, suffix.to_uppercase(), context)
}

pub(super) fn draw(
    app: &str,
    width: i32,
    s: f32,
    p: &Palette,
    badge: Option<badges::Badge>,
    icon: Option<&starwm::canvas::Image>,
) -> Cv {
    let mut cv = Cv::themed(width, HEIGHT, s, p);
    let w = width as f32;
    cv.fill(0., 0., w, 32., 0xff1e2124);
    cv.fill(0., 31., w, 1., 0xff3a4046);
    if let Some(b) = badge {
        b.paint(&mut cv, 22., 16., 20.);
    } else {
        expanded_dock::draw_pin(&mut cv, p, (10., 16., 24.), app, icon, 1., false, false);
    }
    let (prefix, name, context) = identity(app);
    let accent = match app {
        "starmessages" | "starcord" => 0xffc9b1ff,
        "whatsapp" => 0xff63d9b0,
        "staramp" => 0xff83dcd5,
        "applemusic" => 0xffff93ac,
        "starweather" => 0xffffc16c,
        _ => 0xff84d6ff,
    };
    let mut x = 44.;
    let mut right = w - 12.;
    let available = right - x;
    if available < TITLE_SIZE {
        return cv;
    }
    let title = fit(
        TITLE_FONT,
        TITLE_SIZE,
        s,
        &format!("{prefix}{name}"),
        available,
    );
    let start = if title.starts_with(prefix) {
        prefix
    } else {
        ""
    };
    x += cv.text(TITLE_FONT, TITLE_SIZE, x, 21., start, 0xffe6e8ea);
    x += cv.text(
        TITLE_FONT,
        TITLE_SIZE,
        x,
        21.,
        &title[start.len()..],
        accent,
    );
    if !context.is_empty() && right - x >= measure(TITLE_FONT, TITLE_SIZE, s, context) + 36. {
        right = cv.text_right(TITLE_FONT, TITLE_SIZE, right, 21., context, accent);
    }
    let count = ((right - x - 24.) / 6.).floor() as i32;
    for i in 0..count {
        let h = if i % 5 == 0 { 9. } else { 4. };
        cv.fill(x + 12. + 6. * i as f32, 23. - h, 1., h, 0xff626971);
    }
    cv
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_insets_keep_both_edges_and_stacked_bottoms() {
        assert_eq!(content((0, 30, 676, 800), 0, 0), (0, 62, 675, 768));
        assert_eq!(content((900, 830, 676, 80), 1, 1), (901, 863, 675, 47));
    }
    #[test]
    fn labels_preserve_brand_and_custom_names() {
        assert_eq!(
            identity("starmessages"),
            ("star/", "MESSAGES".into(), "iMessage")
        );
        assert_eq!(identity("startwitter").1, "X");
        assert_eq!(identity("staramp"), ("star/", "AMP".into(), "Player"));
        assert_eq!(identity("custom").1, "CUSTOM");
    }

    #[test]
    fn scale_marks_and_icons_survive_resizing() {
        let p = palette::PALETTES[0];
        for app in [
            "starmessages",
            "staramp",
            "starcord",
            "starport",
            "custom-docked-app",
        ] {
            for (w, scale) in [(120, 1.), (675, 1.), (320, 1.5), (676, 2.)] {
                let cv = draw(app, w, scale, &p, None, None);
                assert_eq!(cv.h, (HEIGHT as f32 * scale) as i32);
                assert!(cv.px.iter().all(|c| c >> 24 == 255));
                if w >= 320 {
                    assert!(cv.px.contains(&0xff626971));
                }
                if w == 675 {
                    // Check that the dock symbol painted inside the leading slot.
                    assert!(cv
                        .px
                        .chunks_exact(675)
                        .any(|row| row[10..34].iter().any(|&v| v != row[0])));
                }
            }
        }
    }
}
