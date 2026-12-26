//! Integer pixel cursors. The same glyph and hotspot feed both Wayland
//! surfaces and clients which load cursor files through libXcursor.
use super::Desk;
use super::{cursor_style::Style, Act, CursorIcon, Cv, Font, Palette, State, Zone};
use std::{fs, io, path::Path};
mod art;
mod client;
pub(crate) use client::Clients;

const SIDE: usize = 24;
const COLUMNS: usize = Style::ALL.len() - 1; // System uses the host theme.
const INK: u32 = 0xff111319;
const PAPER: u32 = 0xfffffef8;

struct Glyph {
    icon: CursorIcon,
    hot: [(i32, i32); COLUMNS],
    rows: [&'static [u8; COLUMNS * (SIDE + 1) - 1]; SIDE],
}

impl Glyph {
    fn pixel(&self, column: usize, x: usize, y: usize) -> u32 {
        match self.rows[y][column * (SIDE + 1) + x] {
            b'#' => INK,
            b'+' => PAPER,
            _ => 0,
        }
    }

    fn image(&self, column: usize, scale: i32) -> (Cv, (i32, i32)) {
        let size = SIDE as i32 * scale;
        let mut cv = Cv::new(size, size, 1.);
        for (y, row) in cv.px.chunks_exact_mut(size as usize).enumerate() {
            for (x, px) in row.iter_mut().enumerate() {
                *px = self.pixel(column, x / scale as usize, y / scale as usize);
            }
        }
        (cv, self.hot[column])
    }

    // Xcursor version 1, one image per nominal size. All words are LE.
    fn xcursor(&self, column: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut words = |values: &[u32]| {
            for value in values {
                bytes.extend(value.to_le_bytes());
            }
        };
        const IMAGE: u32 = 0xfffd0002;
        const COUNT: u32 = 4;
        words(&[u32::from_le_bytes(*b"Xcur"), 16, 0x10000, COUNT]);
        let mut offset = 16 + 12 * COUNT;
        for scale in 1..=COUNT {
            let side = SIDE as u32 * scale;
            words(&[IMAGE, side, offset]);
            offset += 36 + side * side * 4;
        }
        for scale in 1..=COUNT {
            let (cv, (x, y)) = self.image(column, scale as i32);
            words(&[
                36,
                IMAGE,
                cv.w as u32,
                1,
                cv.w as u32,
                cv.h as u32,
                x as u32 * scale,
                y as u32 * scale,
                0,
            ]);
            words(&cv.px);
        }
        bytes
    }
}

impl Style {
    fn column(self) -> Option<usize> {
        match self {
            Self::System => None,
            Self::Chicago => Some(0),
            Self::Stipple => Some(1),
        }
    }

    pub(super) fn image(self, icon: CursorIcon, scale: i32) -> Option<(Cv, (i32, i32))> {
        let column = self.column()?;
        art::GLYPHS
            .iter()
            .find(|g| g.icon == icon)
            .map(|g| g.image(column, scale))
    }

    pub(super) fn prepare(self) -> io::Result<()> {
        let Some(column) = self.column() else { return Ok(()) };
        let path = self.theme_path();
        if path.join("index.theme").is_file() {
            return Ok(());
        }
        // Publish a complete set in one rename. Running clients may still be
        // using a previous theme, so each theme has its own directory.
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir_all(temp.parent().unwrap())?;
        fs::create_dir(&temp)?;
        let result = write_theme(&temp, self.name(), column).and_then(|_| fs::rename(&temp, &path));
        if result.is_err() {
            let _ = fs::remove_dir_all(&temp);
            if path.join("index.theme").is_file() {
                return Ok(());
            }
        }
        result
    }

    fn save(self) -> io::Result<()> {
        let path = Self::path();
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&temp, format!("{}\n", self.key()))?;
        fs::rename(temp, path)
    }
}

fn write_theme(root: &Path, name: &str, column: usize) -> io::Result<()> {
    let icons = root.join("cursors");
    fs::create_dir(&icons)?;
    for g in art::GLYPHS {
        fs::write(icons.join(g.icon.name()), g.xcursor(column))?;
    }
    // Some alternative names are themselves distinct standard roles.
    // A canonical name always wins over an alias (e.g. move and copy).
    let alias = |name: &str, target: &str| {
        let path = icons.join(name);
        if path.exists() {
            return Ok(());
        }
        std::os::unix::fs::symlink(target, path)
    };
    alias("fleur", "move")?;
    for g in art::GLYPHS {
        for name in g.icon.alt_names() {
            alias(name, g.icon.name())?;
        }
    }
    for (name, role) in [
        ("dnd-copy", "copy"),
        ("dnd-link", "alias"),
        ("dnd-none", "no-drop"),
        ("dnd-move", "move"),
        ("dnd-no-drop", "no-drop"),
        ("dnd-grab", "grab"),
        ("open_hand", "grab"),
        ("closed_hand", "grabbing"),
        ("cross_reverse", "crosshair"),
        ("tcross", "crosshair"),
        ("pointing-hand", "pointer"),
        ("size-hor", "ew-resize"),
        ("size-ver", "ns-resize"),
        ("size-bdiag", "nesw-resize"),
        ("size-fdiag", "nwse-resize"),
        ("size-all", "move"),
        ("up_arrow", "n-resize"),
        ("sb_up_arrow", "n-resize"),
        ("sb_down_arrow", "s-resize"),
        ("sb_left_arrow", "w-resize"),
        ("sb_right_arrow", "e-resize"),
        ("X_cursor", "default"),
    ] {
        alias(name, role)?;
    }
    fs::write(
        root.join("index.theme"),
        format!("[Icon Theme]\nName=STAR/WM {name}\nInherits=default\n"),
    )
}

pub(super) fn select(state: &mut State, style: Style) -> Result<(), String> {
    let d = desk!(state).as_mut().ok_or("no desktop")?;
    if d.pointer_style == style {
        return Ok(());
    }
    style.save().map_err(|e| format!("cannot save cursor theme: {e}"))?;
    if let Err(e) = style.prepare() {
        eprintln!("starwm: cannot export Xcursor theme: {e}");
    }
    d.client_cursors.prepare(style);
    d.pointer_style = style;
    d.cursors.clear();
    d.menu_key.clear();
    d.dirty = true;
    state.host.shape = None;
    state.desk_pointer();
    if state.host.shape.is_none() {
        state.set_cursor();
    }
    Ok(())
}

/// Keep the session-wide setting separate from the workspace controls.
pub(super) fn selector(
    cv: &mut Cv,
    p: &Palette,
    zones: &mut Vec<Zone>,
    selected: Style,
    hover: Option<Act>,
    right: f32,
) -> f32 {
    let width = (right * 0.41).clamp(216., 312.);
    let left = right - width;
    let segment = width / Style::ALL.len() as f32;
    cv.text_right(Font::Mono, 10., left - 12., 25., "CURSOR", p.dim);
    cv.rrect(left, 7., width, 29., 5., p.line);
    for (i, style) in Style::ALL.into_iter().enumerate() {
        let act = Act::Cursor(style);
        let active = style == selected;
        let x = left + i as f32 * segment;
        let bg = if active {
            p.acc
        } else if hover == Some(act) {
            p.raise
        } else {
            p.panel
        };
        cv.rrect(x + 1., 8., segment - 2., 27., 4., bg);
        let label = crate::draw::measure(Font::SansMedium, 12., cv.s, style.name());
        let preview = if segment >= label + 32. {
            style.image(CursorIcon::Default, 1)
        } else {
            None
        };
        let offset = if preview.is_some() { 13. } else { 0. };
        if let Some((arrow, _)) = preview {
            let start = (x + (segment - label - 26.) / 2.).round();
            for (k, &pixel) in arrow.px.iter().enumerate() {
                if pixel != 0 {
                    cv.fill(start + (k % SIDE) as f32, 9. + (k / SIDE) as f32, 1., 1., pixel);
                }
            }
        }
        cv.text_mid(
            Font::SansMedium,
            12.,
            x + segment / 2. + offset,
            26.,
            style.name(),
            if active { p.on } else { p.fg },
        );
        zones.push(((x, 7., segment, 29.), act));
    }
    left - 74.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cursor_icon, Shape};
    use std::collections::HashSet;

    #[test]
    fn every_wayland_shape_has_distinct_pixel_art_and_an_exact_hotspot() {
        for style in Style::ALL.into_iter().filter(|s| *s != Style::System) {
            let mut seen = HashSet::new();
            for n in 1..=36 {
                let icon = cursor_icon(Shape::try_from(n as u32).unwrap());
                let (small, hot) = style.image(icon, 1).unwrap();
                assert!((0..24).contains(&hot.0) && (0..24).contains(&hot.1));
                assert!(small.px.iter().all(|&v| matches!(v, 0 | INK | PAPER)));
                assert!(small.px.contains(&INK) && small.px.contains(&PAPER));
                let (big, hot2) = style.image(icon, 2).unwrap();
                assert_eq!(hot, hot2);
                for (i, pixel) in big.px.iter().enumerate() {
                    assert_eq!(*pixel, small.px[(i / 96) * 24 + i % 48 / 2]);
                }
                assert!(seen.insert(small.px), "{style:?} duplicates {icon:?}");
            }
            assert_eq!(seen.len(), art::GLYPHS.len());
        }
        assert!(Style::System.image(CursorIcon::Default, 1).is_none());
    }

    #[test]
    fn both_themes_use_compact_artwork_on_standard_cursor_surfaces() {
        for glyph in art::GLYPHS {
            let bounds = |style: Style| {
                let (cv, _) = style.image(glyph.icon, 1).unwrap();
                assert_eq!((cv.w, cv.h), (24, 24));
                let mut min = (SIDE, SIDE);
                let mut max = (0, 0);
                for (i, &pixel) in cv.px.iter().enumerate() {
                    if pixel != 0 {
                        min = (min.0.min(i % SIDE), min.1.min(i / SIDE));
                        max = (max.0.max(i % SIDE), max.1.max(i / SIDE));
                    }
                }
                (max.0 - min.0 + 1, max.1 - min.1 + 1)
            };
            for style in [Style::Stipple, Style::Chicago] {
                let size = bounds(style);
                let limit = match glyph.icon {
                    CursorIcon::Default => (14, 19),
                    CursorIcon::Pointer => (18, 18),
                    CursorIcon::Text => (9, 18),
                    CursorIcon::VerticalText => (18, 9),
                    CursorIcon::Copy | CursorIcon::Alias | CursorIcon::ContextMenu | CursorIcon::DndAsk => (19, 20),
                    CursorIcon::Progress | CursorIcon::NoDrop => (20, 21),
                    _ => (19, 19),
                };
                assert!(
                    size.0 <= limit.0 && size.1 <= limit.1,
                    "{style:?} {:?}: {size:?}",
                    glyph.icon
                );
            }
        }
    }

    #[test]
    fn xcursor_files_round_trip_every_role_at_each_integer_scale() {
        for column in 0..COLUMNS {
            for glyph in art::GLYPHS {
                let images = xcursor::parser::parse_xcursor(&glyph.xcursor(column)).unwrap();
                assert_eq!(images.len(), 4);
                for (scale, image) in (1..=4).zip(images) {
                    let (cv, (x, y)) = glyph.image(column, scale);
                    assert_eq!((image.width, image.height), (cv.w as u32, cv.h as u32));
                    assert_eq!((image.xhot, image.yhot), ((x * scale) as u32, (y * scale) as u32));
                    assert!(image
                        .pixels_rgba
                        .chunks_exact(4)
                        .zip(cv.px)
                        .all(|(a, b)| a == b.to_le_bytes()));
                }
            }
        }
    }
}
