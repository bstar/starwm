//! Small monochrome app symbols, in the same 24-unit grid as the dock preview.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Symbol {
    Search,
    Browser,
    Code,
    Note,
    Photo,
    Terminal,
    Files,
    Music,
    Chat,
    Cord,
    Weather,
    Twitter,
    WhatsApp,
    Mail,
    Display,
    Other,
}

impl Symbol {
    pub(super) fn identify(app: &str) -> (Self, Option<&'static str>) {
        use Symbol::*;
        let id = app
            .trim_start_matches("starwm.dock.")
            .trim_end_matches(".desktop")
            .to_ascii_lowercase();
        let (symbol, label) = match id.as_str() {
            "chromium" | "chromium-browser" => (Browser, "Chromium"),
            "google-chrome" | "google-chrome-stable" => (Browser, "Chrome"),
            "firefox" | "org.mozilla.firefox" => (Browser, "Firefox"),
            "zen" | "app.zen_browser.zen" => (Browser, "Zen"),
            "starflux" | "starflux-native" | "flux" => (Terminal, "STAR/Flux"),
            "code" | "code-oss" => (Code, "Code"),
            "notes" | "org.gnome.texteditor" => (Note, "Notes"),
            "studio" => (Photo, "Studio"),
            "starport" => (Code, "STAR/Port"),
            "term" | "terminal" | "foot" | "kitty" | "alacritty" | "com.mitchellh.ghostty" => {
                (Terminal, "Terminal")
            }
            "starfold" | "fold" => (Files, "STAR/Fold"),
            "files" | "org.gnome.nautilus" | "thunar" => (Files, "Files"),
            "staramp" | "staramp-native" | "amp" => (Music, "STAR/Amp"),
            "starcord" | "cord" => (Cord, "STAR/Cord"),
            "starweather" | "weather" => (Weather, "Weather"),
            "startwitter" | "twitter" => (Twitter, "X"),
            "starmail" | "mail" | "org.playtronics.mail" => (Mail, "Mail"),
            "whatsapp" | "chrome-web.whatsapp.com__-default" => (WhatsApp, "WhatsApp"),
            "legcord" => (Chat, "Legcord"),
            "starmessages" | "messages" | "msgs" => (Chat, "Messages"),
            "discord" => (Chat, "Discord"),
            v if v.contains("qemu-system-") => (Display, "QEMU"),
            v if v.starts_with("chrome-") => return (Browser, None),
            _ => return (Other, None),
        };
        (symbol, Some(label))
    }

    pub(super) fn color(self, p: &Palette) -> u32 {
        use Symbol::*;
        let rgb = match self {
            Browser | Display => 0x89c9ff,
            Code => 0xb9a0ff,
            Note => 0xffc285,
            Photo | Chat => 0x76e3ca,
            Cord => 0xa4adff,
            Weather => 0xffce80,
            Twitter => return p.fg,
            WhatsApp => 0x70e29d,
            Mail => 0x82d8fc,
            Terminal => 0xffbd87,
            Files => 0xa7e2ac,
            Music => 0xe8a4d5,
            Search | Other => return p.acc,
        };
        0xff000000
            | if p.is_newsprint() {
                palette::mix(rgb, 0x101010, 165)
            } else {
                rgb
            }
    }

    pub(super) fn paint(self, cv: &mut Cv, cx: f32, cy: f32, size: f32, color: u32) {
        use Symbol::*;
        let k = size / 24.;
        let at = |x: f32, y: f32| (cx + (x - 12.) * k, cy + (y - 12.) * k);
        let lines: &[(f32, f32, f32, f32)] = match self {
            Search => {
                cv.ring(cx - 9. * k, cy - 9. * k, 14. * k, 14. * k, 7. * k, color);
                &[(15., 15., 21., 21.)]
            }
            Cord => &[
                (9., 3., 5., 21.),
                (19., 3., 15., 21.),
                (3., 9., 22., 9.),
                (2., 15., 21., 15.),
            ],
            Weather => {
                cv.ring(cx - 5.5 * k, cy - 5.5 * k, 11. * k, 11. * k, 5.5 * k, color);
                for i in 0..8 {
                    let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    let ray = |r: f32| at(12. + r * cos, 12. + r * sin);
                    cv.stroke(&[(ray(8.5), ray(11.))], 1.75 * k, color);
                }
                return;
            }
            WhatsApp => {
                // Break the circle at the tail, so it reads as a speech bubble
                // at the same size and stroke weight as the other panel icons.
                let arc = |i: usize| {
                    let a = (150. + 330. * i as f32 / 28.).to_radians();
                    at(12. + 9.3 * a.cos(), 12. + 9.3 * a.sin())
                };
                let mut outline = Vec::with_capacity(30);
                for i in 0..28 {
                    outline.push((arc(i), arc(i + 1)));
                }
                outline.extend([(arc(28), at(2.7, 21.3)), (at(2.7, 21.3), arc(0))]);
                cv.stroke(&outline, 1.75 * k, color);
                cv.stroke(&[
                    (at(8.5, 8.), at(8.2, 9.7)),
                    (at(8.2, 9.7), at(9.5, 12.2)),
                    (at(9.5, 12.2), at(11.8, 14.5)),
                    (at(11.8, 14.5), at(14.3, 15.8)),
                    (at(14.3, 15.8), at(16., 15.5)),
                    (at(9., 7.8), at(10., 9.7)),
                    (at(14.3, 14.), at(16.2, 15.)),
                ], 2.2 * k, color);
                return;
            }
            Twitter => &[
                (4., 3., 9., 3.),
                (9., 3., 20., 21.),
                (20., 21., 15., 21.),
                (15., 21., 4., 3.),
                (20., 3., 13., 11.),
                (11., 13., 4., 21.),
            ],
            Code => &[
                (8., 6., 2., 12.),
                (2., 12., 8., 18.),
                (16., 6., 22., 12.),
                (22., 12., 16., 18.),
                (14., 3., 10., 21.),
            ],
            Terminal => &[
                (4., 5., 11., 12.),
                (11., 12., 4., 19.),
                (12., 19., 20., 19.),
            ],
            Files => &[
                (2., 6., 10., 6.),
                (10., 6., 12., 9.),
                (12., 9., 22., 9.),
                (22., 9., 22., 20.),
                (22., 20., 2., 20.),
                (2., 20., 2., 4.),
                (2., 4., 9., 4.),
                (9., 4., 11., 6.),
                (11., 6., 20., 6.),
                (20., 6., 20., 9.),
            ],
            Music => &[
                (4., 10., 4., 17.),
                (9., 5., 9., 19.),
                (14., 9., 14., 16.),
                (19., 3., 19., 21.),
            ],
            Note => &[
                (5., 3., 16., 3.),
                (16., 3., 20., 7.),
                (20., 7., 20., 21.),
                (20., 21., 5., 21.),
                (5., 21., 5., 3.),
                (9., 10., 16., 10.),
                (9., 14., 16., 14.),
                (9., 18., 13., 18.),
            ],
            Mail => &[
                (2., 5., 22., 5.), (22., 5., 22., 19.), (22., 19., 2., 19.),
                (2., 19., 2., 5.), (2., 6., 12., 13.), (12., 13., 22., 6.),
            ],
            Chat => &[
                (3., 3., 21., 3.),
                (21., 3., 21., 17.),
                (21., 17., 10., 17.),
                (10., 17., 5., 21.),
                (5., 21., 5., 17.),
                (5., 17., 3., 17.),
                (3., 17., 3., 3.),
                (7., 9., 17., 9.),
                (7., 13., 13., 13.),
            ],
            Photo => &[
                (3., 4., 21., 4.),
                (21., 4., 21., 20.),
                (21., 20., 3., 20.),
                (3., 20., 3., 4.),
                (3., 17., 9., 11.),
                (9., 11., 14., 16.),
                (14., 16., 17., 13.),
                (17., 13., 21., 17.),
                (16., 8., 16.2, 8.),
            ],
            Browser => {
                cv.ring(cx - 10. * k, cy - 10. * k, 20. * k, 20. * k, 10. * k, color);
                &[
                    (2., 12., 22., 12.),
                    (12., 2., 8., 7.),
                    (8., 7., 7., 12.),
                    (7., 12., 8., 17.),
                    (8., 17., 12., 22.),
                    (12., 2., 16., 7.),
                    (16., 7., 17., 12.),
                    (17., 12., 16., 17.),
                    (16., 17., 12., 22.),
                ]
            }
            Display => {
                cv.ring(cx - 10. * k, cy - 9. * k, 20. * k, 15. * k, 2. * k, color);
                &[(12., 18., 12., 20.), (7., 20., 17., 20.)]
            }
            Other => {
                cv.ring(cx - 10. * k, cy - 8. * k, 20. * k, 16. * k, 2. * k, color);
                &[(2., 9., 22., 9.)]
            }
        };
        let segments: Vec<_> = lines
            .iter()
            .map(|&(x, y, u, v)| (at(x, y), at(u, v)))
            .collect();
        cv.stroke(&segments, 1.75 * k, color);
    }
}

#[cfg(test)]
mod tests {
    use super::Symbol;

    #[test]
    fn flux_uses_the_prompt_and_port_uses_brackets() {
        for app in ["starflux", "starflux-native", "flux", "starwm.dock.starflux"] {
            assert!(Symbol::identify(app) == (Symbol::Terminal, Some("STAR/Flux")));
        }
        for app in ["starport", "starport.desktop", "starwm.dock.starport"] {
            assert!(Symbol::identify(app) == (Symbol::Code, Some("STAR/Port")));
        }
    }
}
