//! Shared by the session renderer and the desktop on hosts without cursor-shape.
use smithay::input::pointer::CursorIcon;
use xcursor::{parser::Image, CursorTheme};

pub fn settings() -> (String, u32) {
    let name = std::env::var("XCURSOR_THEME").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "default".into());
    let size = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse().ok()).filter(|n| (1..=512).contains(n)).unwrap_or(24);
    (name, size)
}

pub struct Theme {
    theme: CursorTheme,
    size: u32,
}

impl Theme {
    pub fn load() -> Self {
        let (name, size) = settings();
        Self { theme: CursorTheme::load(&name), size }
    }

    pub fn image(&self, icon: CursorIcon, scale: u32) -> Option<Image> {
        let want = self.size.saturating_mul(scale);
        std::iter::once(icon.name()).chain(icon.alt_names().iter().copied()).find_map(|name| {
            let bytes = std::fs::read(self.theme.load_icon(name)?).ok()?;
            xcursor::parser::parse_xcursor(&bytes)?.into_iter()
                .filter(|i| i.width > 0 && i.height > 0 && i.width <= 2048 && i.height <= 2048
                    && i.xhot < i.width && i.yhot < i.height
                    && i.pixels_rgba.len() == (i.width * i.height * 4) as usize)
                .min_by_key(|i| i.size.abs_diff(want))
        })
    }
}
