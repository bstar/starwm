//! Small app symbols, in the same 24-unit grid as the dock preview.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Symbol {
    Search,
    Browser,
    Code,
    Port,
    Note,
    Photo,
    Flux,
    Terminal,
    Fold,
    Files,
    Music,
    Mind,
    Admin,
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
            "chromium" | "chromium-browser" | "org.chromium.chromium" => (Browser, "Chromium"),
            "google-chrome" | "google-chrome-stable" | "com.google.chrome" => (Browser, "Chrome"),
            "firefox" | "org.mozilla.firefox" => (Browser, "Firefox"),
            "zen" | "app.zen_browser.zen" => (Browser, "Zen"),
            "brave-browser" | "com.brave.browser" => (Browser, "Brave"),
            "vivaldi-stable" | "vivaldi" | "com.vivaldi.vivaldi" => (Browser, "Vivaldi"),
            "microsoft-edge" | "microsoft-edge-stable" | "com.microsoft.edge" => (Browser, "Edge"),
            "starflux" | "starflux-native" | "flux" => (Flux, "star/FLUX"),
            "code" | "code-oss" => (Code, "Code"),
            "notes" | "org.gnome.texteditor" => (Note, "Notes"),
            "studio" => (Photo, "Studio"),
            "starport" => (Port, "star/PORT"),
            "term" | "terminal" | "foot" | "kitty" | "alacritty" | "com.mitchellh.ghostty" => {
                (Terminal, "Terminal")
            }
            "starfold" | "fold" => (Fold, "star/FOLD"),
            "files" | "org.gnome.nautilus" | "thunar" => (Files, "Files"),
            "playtronics-fleet" | "org.playtronics.settings" | "org.playtronics.settingsmenu" | "playtronics-settings"
            | "starwm-settings" | "playtronics-displays" | "org.playtronics.home"
            | "playtronics-home-settings" | "storage" | "org.playtronics.storage"
            | "org.playtronics.drives" | "playtronics-storage" | "org.playtronics.software"
            | "playtronics-software" | "org.playtronics.updates" | "playtronics-updates"
            | "playtronics-optimization" | "playtronics-nix-studio" | "org.playtronics.setup"
            | "org.starwm.connections" | "starconnections" => return (Admin, None),
            "starmind" | "org.playtronics.mind" | "org.playtronics.starmind" => (Mind, "star/MIND"),
            "staramp" | "staramp-native" | "amp" => (Music, "star/AMP"),
            "starcord" | "cord" => (Cord, "star/CORD"),
            "starweather" | "weather" => (Weather, "Weather"),
            "startwitter" | "twitter" => (Twitter, "X"),
            "starmail" | "mail" | "org.playtronics.mail" => (Mail, "star/MAIL"),
            "whatsapp" | "chrome-web.whatsapp.com__-default" => (WhatsApp, "WhatsApp"),
            "legcord" => (Chat, "Legcord"),
            "starmessages" | "messages" | "msgs" => (Chat, "star/MESSAGES"),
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
            Flux | Fold | Port => return ribbon_colors(p.is_newsprint()).1,
            Note => 0xffc285,
            Photo | Chat => 0x76e3ca,
            Cord => 0xa4adff,
            Weather => 0xffce80,
            Twitter => return p.fg,
            WhatsApp => 0x70e29d,
            Mail => 0x82d8fc,
            Terminal => 0xffbd87,
            Files => 0xa7e2ac,
            Admin | Mind | Music => return ribbon_colors(p.is_newsprint()).2,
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
            Flux => {
                // Phase Shift. Center the 23 by 21 mark inside the shared icon box.
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let point = |(x, y): (f32, f32)| (radius + (x - 11.5) * k, radius + (y - 12.5) * k);
                let top = [(0., 9.), (7., 2.), (23., 2.), (18., 7.), (9., 7.), (7., 9.)].map(point);
                let middle = [(0., 16.), (7., 9.), (20., 9.), (15., 14.), (9., 14.), (7., 16.)].map(point);
                let bottom = [(0., 23.), (7., 16.), (14., 16.), (7., 23.)].map(point);
                for (path, ink) in [(top.as_slice(), lagoon), (middle.as_slice(), violet), (bottom.as_slice(), orange)] {
                    cv.outline(cx - radius, cy - radius, radius * 2., &[path], ink);
                }
                return;
            }
            Port => {
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                // Launch Code. Align both halves of the prompt on the same pixel row.
                let k = size / 22.; // Fill the icon box with the 22-unit-wide mark.
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let mut band = |points: [(f32, f32); 4], ink| {
                    let path = points.map(|(x, y)| (radius + (x - 12.) * k, radius + (y - 12.) * k));
                    cv.outline(cx - radius, cy - radius, radius * 2., &[&path], ink);
                };
                band([(1., 4.), (7., 4.), (15., 12.), (9., 12.)], lagoon);
                band([(9., 12.), (15., 12.), (7., 20.), (1., 20.)], violet);
                band([(15., 17.), (23., 17.), (21., 20.), (13., 20.)], orange);
                return;
            }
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
            Fold => {
                // Concertina. The three panels share their fold edges.
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                for (left, top, right, end, ink) in [
                    (1., 4., 8., 7., violet),
                    (8., 7., 16., 3., lagoon),
                    (16., 3., 23., 6., orange),
                ] {
                    let path = [(left, top), (right, end), (right, end + 14.), (left, top + 14.)]
                        .map(|(x, y)| (radius + (x - 12.) * k, radius + (y - 12.) * k));
                    cv.outline(cx - radius, cy - radius, radius * 2., &[&path], ink);
                }
                return;
            }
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
            Admin => {
                // Control Core. The teeth and concentric rings share a center.
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let teeth: [_; 8] = std::array::from_fn(|i| {
                    let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    [(-2., -11.), (2., -11.), (3., -6.), (-3., -6.)].map(|(x, y)| {
                        (radius + (x * cos - y * sin) * k, radius + (x * sin + y * cos) * k)
                    })
                });
                cv.outline(cx - radius, cy - radius, radius * 2., &teeth.each_ref().map(|t| t.as_slice()), lagoon);
                for (r, ink) in [(9., lagoon), (6.8, violet), (3.6, orange)] {
                    let r = r * k;
                    cv.rrect(cx - r, cy - r, 2. * r, 2. * r, r, ink);
                }
                return;
            }
            Mind => {
                // Deep Thought. Split the profile along the curved temple.
                let k = (11. * k * cv.s).round() / (11. * cv.s);
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let point = |(x, y): (f32, f32)| (radius + (x - 12.) * k, radius + (y - 12.) * k);
                let face = [
                    (11., 1.), (13.59, 1.34), (16., 2.34), (18.07, 3.93), (19.66, 6.),
                    (20.66, 8.41), (21., 11.), (24., 16.), (19., 16.), (19., 20.),
                    (13., 20.), (17., 18.), (11., 13.), (8.38, 10.), (7.5, 7.), (8.38, 4.),
                ].map(point);
                let back = [
                    (1., 11.), (1.34, 8.41), (2.34, 6.), (3.93, 3.93), (6., 2.34),
                    (8.41, 1.34), (11., 1.), (8.38, 4.), (7.5, 7.), (8.38, 10.),
                    (11., 13.), (17., 18.), (13., 20.), (13., 23.), (6., 23.), (6., 19.),
                    (3.81, 17.38), (2.25, 15.5), (1.31, 13.38),
                ].map(point);
                for (path, ink) in [(face.as_slice(), lagoon), (back.as_slice(), violet)] {
                    cv.outline(cx - radius, cy - radius, radius * 2., &[path], ink);
                }
                for (x, y, r) in [(13., 8., 4.), (7., 14., 2.1)] {
                    let (x, y) = at(x, y);
                    let r = r * k;
                    cv.rrect(x - r, y - r, 2. * r, 2. * r, r, orange);
                }
                return;
            }
            Music => {
                let k = size / 22.;
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let point = |(x, y): (f32, f32)| (radius + (x - 12.) * k, radius + (y - 12.) * k);
                // Studio Tape. Reverse the reel contours to expose the panel underneath.
                let reel = |x: f32| -> [_; 16] {
                    std::array::from_fn(|i| {
                        let angle = -(i as f32) * std::f32::consts::TAU / 16.;
                        point((x + 3. * angle.cos(), 9. + 3. * angle.sin()))
                    })
                };
                let face = [(1., 4.), (23., 4.), (23., 14.), (1., 14.)].map(point);
                let base = [
                    (1., 14.), (23., 14.), (23., 20.), (20., 20.),
                    (17., 16.), (7., 16.), (4., 20.), (1., 20.),
                ].map(point);
                let tab = [(4., 20.), (7., 16.), (17., 16.), (20., 20.)].map(point);
                let mut paint = |paths: &[&[(f32, f32)]], ink| {
                    cv.outline(cx - radius, cy - radius, radius * 2., paths, ink);
                };
                paint(&[&face, &reel(7.), &reel(17.)], lagoon);
                paint(&[&base], violet);
                paint(&[&tab], orange);
                return;
            }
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
            Mail => {
                // Dispatch. The fold and jet trail are separate from the wing.
                let k = (10. * k * cv.s).round() / (10. * cv.s);
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let point = |(x, y): (f32, f32)| (radius + (x - 12.) * k, radius + (y - 12.) * k);
                let wing = [(1., 10.), (23., 2.), (15., 22.), (11., 15.), (19., 6.), (8., 13.)].map(point);
                let fold = [(8., 13.), (19., 6.), (11., 15.), (8., 20.)].map(point);
                let trail = [(1., 17.), (6., 15.), (5., 20.), (0., 22.)].map(point);
                for (path, ink) in [(wing.as_slice(), lagoon), (fold.as_slice(), violet), (trail.as_slice(), orange)] {
                    cv.outline(cx - radius, cy - radius, radius * 2., &[path], ink);
                }
                return;
            }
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
                let (orange, violet, lagoon) = ribbon_colors(cv.heavier);
                // Tilt the whole planet together. Leave clear space on either
                // side of the near arc so the orbit reads at 17px.
                // Snap the mask bounds, keeping the center at the exact row midpoint.
                let radius = (size * cv.s * 0.5).ceil() / cv.s;
                let point = |u: f32, v: f32| {
                    (radius + (0.866 * u + 0.5 * v) * k, radius + (-0.5 * u + 0.866 * v) * k)
                };
                let mut paint = |path: &[(f32, f32)], ink| {
                    cv.outline(cx - radius, cy - radius, radius * 2., &[path], ink);
                };
                let arc = |i: usize, sign: f32| {
                    let t = i as f32 * std::f32::consts::PI / 16.;
                    point(9.4 * t.cos(), sign * 9.4 * t.sin())
                };
                let mut north = std::array::from_fn::<_, 20, _>(|i| arc(i.min(16), -1.));
                north[17..].copy_from_slice(&[point(-6., 0.9), point(0., 1.4), point(6., 0.9)]);
                paint(&north, lagoon);
                let mut south = std::array::from_fn::<_, 12, _>(|i| arc(i.min(10) + 3, 1.));
                south[11] = point(0., 6.6);
                paint(&south, violet);
                let orbit: [_; 34] = std::array::from_fn(|i| {
                    let (step, w, h) = if i < 17 { (i, 12.9, 5.) } else { (33 - i, 10.6, 2.8) };
                    let t = step as f32 * (std::f32::consts::PI + 1.2) / 16. - 0.6;
                    point(w * t.cos(), h * t.sin())
                });
                paint(&orbit, orange);
                return;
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
    fn studio_tape_keeps_both_reels_open() {
        for scale in [1., 1.25, 1.5, 2.] {
            for size in [16.5, 17., 18., 19., 21.] {
                for light in [false, true] {
                    let mut cv = super::Cv::new(24, 24, scale);
                    cv.heavier = light;
                    Symbol::identify("staramp").0.paint(&mut cv, 12., 12., size, 0);
                    let (orange, violet, lagoon) = super::ribbon_colors(light);
                    for ink in [orange, violet, lagoon] {
                        assert!(cv.px.contains(&ink));
                    }
                    let y = ((12. - size / 8.) * scale) as usize;
                    for dx in [-5., 5.] {
                        let x = ((12. + dx * size / 24.) * scale) as usize;
                        assert_eq!(cv.px[y * cv.w as usize + x], 0);
                    }
                }
            }
        }
    }

    #[test]
    fn control_core_preserves_each_utility_title() {
        for app in ["playtronics-fleet", "org.playtronics.Settings", "starwm.dock.storage", "org.starwm.Connections", "playtronics-updates.desktop"] {
            assert!(Symbol::identify(app) == (Symbol::Admin, None));
        }
    }

    #[test]
    fn concertina_is_specific_to_fold() {
        assert!(Symbol::identify("starfold").0 == Symbol::Fold);
        assert!(Symbol::identify("thunar").0 == Symbol::Files);
    }

    #[test]
    fn browser_orbit_keeps_all_three_inks_at_dock_and_header_sizes() {
        for scale in [1., 1.25, 1.5, 2.] {
            for size in [16.5, 17., 18., 19.] {
                for light in [false, true] {
                    let mut cv = super::Cv::new(24, 24, scale);
                    cv.heavier = light;
                    Symbol::Browser.paint(&mut cv, 12., 12., size, 0);
                    let (orange, violet, lagoon) = super::ribbon_colors(light);
                    for ink in [orange, violet, lagoon] {
                        assert!(cv.px.contains(&ink), "{scale} {size} {ink:x}");
                    }
                }
            }
        }
    }

    #[test]
    fn launch_code_has_a_split_prompt_and_separate_cursor() {
        for scale in [1., 1.25, 1.5, 2.] {
            for size in [16.5, 17., 18., 19.] {
                for light in [false, true] {
                    let mut cv = super::Cv::new(24, 24, scale);
                    cv.heavier = light;
                    Symbol::Port.paint(&mut cv, 12., 12., size, 0);
                    let (orange, violet, lagoon) = super::ribbon_colors(light);
                    for (ink, lower) in [(lagoon, false), (violet, true), (orange, true)] {
                        let y = cv.px.iter().position(|&p| p == ink).unwrap() / cv.w as usize;
                        assert_eq!(y >= cv.h as usize / 2, lower);
                    }
                }
            }
        }
    }

    #[test]
    fn flux_and_port_have_distinct_symbols() {
        assert!(Symbol::identify("starflux").0 != Symbol::Terminal);
        for app in ["starflux", "starflux-native", "flux", "starwm.dock.starflux"] {
            assert!(Symbol::identify(app) == (Symbol::Flux, Some("star/FLUX")));
        }
        for app in ["starport", "starport.desktop", "starwm.dock.starport"] {
            assert!(Symbol::identify(app) == (Symbol::Port, Some("star/PORT")));
        }
    }
}
