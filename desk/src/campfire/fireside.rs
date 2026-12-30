//! Winslow Homer's Camp Fire between daily editions.
use super::*;
use palette::mix;
use starwm::canvas::Image;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Fireside {
    pub showing: bool,
    background: Option<Backdrop>,
    waiting: bool,
    minutes: i32,
    frame: u32,
    tick: Option<Instant>,
}

// Count down to the next local date, including short and long DST days.
fn remaining(now: clock::At) -> i32 {
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    local.tm_year = now.year - 1900;
    local.tm_mon = now.month as i32;
    local.tm_mday = now.day + 1;
    local.tm_isdst = -1;
    let seconds = unsafe { libc::mktime(&mut local) - libc::time(std::ptr::null_mut()) };
    ((seconds.max(1) + 59) / 60) as i32
}

impl Reader {
    pub(super) fn wait(&mut self) {
        self.sharing = false;
        self.notice = None;
        self.fire.showing = true;
        self.fire.minutes = remaining(clock::At::now());
        self.fire.tick = None;
    }

    pub(super) fn tick_fire(&mut self, motion: bool) -> bool {
        let visible = self.fire.showing && self.list.is_none();
        // The artwork may arrive after the opening animation, even with motion off.
        if visible
            && self.fire.waiting
            && self
                .fire
                .background
                .as_ref()
                .is_some_and(|b| b.image.get().is_some())
        {
            self.fire.waiting = false;
            self.rev += 1;
            return true;
        }
        let animate = visible && motion;
        let interval = if animate { 200 } else { 1000 };
        if self
            .fire
            .tick
            .is_some_and(|t| t.elapsed() < Duration::from_millis(interval))
        {
            return false;
        }
        self.fire.tick = Some(Instant::now());
        let rev = self.rev;
        let now = clock::At::now();
        if self.advance_date(now) {
            self.save();
        }
        if self.fire.showing && self.list.is_none() {
            let minutes = remaining(now);
            if animate || minutes != self.fire.minutes {
                self.fire.minutes = minutes;
                if animate {
                    self.fire.frame = self.fire.frame.wrapping_add(1);
                }
                self.rev += 1;
            }
        }
        self.rev != rev
    }

    pub(super) fn fireside(&mut self, w: i32, h: i32, s: f32) -> (Cv, Vec<Zone>) {
        let mut cv = Cv::new(w, h, s);
        let key = (w, h, s.to_bits());
        if self.fire.background.as_ref().is_none_or(|b| b.key != key) {
            self.fire.background = Some(Backdrop::request(w, h, s));
        }
        let image = self.fire.background.as_ref().unwrap().image.get();
        self.fire.waiting = image.is_none();
        if let Some(painting) = image {
            cv.px.copy_from_slice(&painting.canvas.px);
            painting.firelight(&mut cv, self.fire.frame);
        } else {
            cv.fill(0., 0., w as f32, h as f32 - 50., 0xff241a16);
            footer(&mut cv, w as f32, h as f32 - 50.);
        }

        let (w, h) = (w as f32, h as f32);
        let height = h - 50.;
        let compact = height < 360. || w < 560.;
        let x = if compact { 26. } else { 48. };
        let y = (height * 0.18).clamp(51., 102.);
        let heading = if compact { 34. } else { 48. };
        cv.text(Serif, heading, x - 1., y, "Until tomorrow", 0xffffedcd);
        let mins = self.fire.minutes;
        let time = if mins >= 60 {
            format!("{}h {:02}m", mins / 60, mins % 60)
        } else {
            format!("{mins} min")
        };
        cv.text(
            Mono,
            if compact { 12. } else { 13. },
            x,
            y + if compact { 26. } else { 32. },
            &format!("Next story at midnight  ·  {time}"),
            0xffffcb90,
        );
        cv.text(
            Serif,
            if compact { 13. } else { 15. },
            x,
            height - 21.,
            "Camp Fire  ·  Winslow Homer, 1880",
            0xffead9c0,
        );
        let mut zones = Vec::new();
        self.draw_footer(&mut cv, &mut zones, w, h, 0, 1);
        (cv, zones)
    }
}

struct Painting {
    canvas: Cv,
    // A mask of warm brush marks around the painted flame, in device pixels.
    embers: Vec<(u32, u8)>,
}

// Share the last request across drawer lifetimes, including an in-flight
// decode. No window or desktop state crosses the worker boundary.
#[derive(Clone)]
struct Backdrop {
    key: (i32, i32, u32),
    image: Arc<OnceLock<Painting>>,
}

impl Backdrop {
    fn request(w: i32, h: i32, s: f32) -> Self {
        static LAST: Mutex<Option<Backdrop>> = Mutex::new(None);
        let key = (w, h, s.to_bits());
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = last.as_ref().filter(|b| b.key == key) {
            return previous.clone();
        }
        let request = Self {
            key,
            image: Arc::new(OnceLock::new()),
        };
        let image = request.image.clone();
        if std::thread::Builder::new()
            .name("campfire-art".into())
            .spawn(move || {
                let _ = image.set(Painting::new(w, h, s));
            })
            .is_ok()
        {
            *last = Some(request.clone());
        }
        request
    }
}

fn footer(canvas: &mut Cv, w: f32, height: f32) {
    canvas.fill(0., height, w, 32., 0xff212326);
    canvas.rrect(0., height + 18., w, 32., 12., 0xff212326);
    canvas.hline(0., height, w, 0x48ffb17a);
}

impl Painting {
    fn new(w: i32, h: i32, s: f32) -> Self {
        let mut canvas = Cv::new(w, h, s);
        let (w, height) = (w as f32, h as f32 - 50.);
        let mut embers = Vec::new();
        let rows = (height * s).round() as i32;
        if let Some((image, fire_x, fire_y, scale)) = homer(canvas.w, rows) {
            canvas.px[..image.px.len()].copy_from_slice(&image.px);
            for (i, &pixel) in image.px.iter().enumerate() {
                let red = ((pixel >> 16) & 255) as f32;
                if red < 95. {
                    continue;
                }
                let x = (i as i32 % image.w) as f32 - fire_x;
                let y = (i as i32 / image.w) as f32 - fire_y;
                let distance = (x / (0.15 * scale)).powi(2) + (y / (0.19 * scale)).powi(2);
                if distance < 1. {
                    let light = (red - 95.) * (1. - distance);
                    embers.push((i as u32, light as u8));
                }
            }
        } else {
            canvas.fill(0., 0., w, height, 0xff241a16);
        }
        // Leave the centre of the canvas untouched. Shade the margins behind
        // the text on narrow or unusually shallow displays.
        for y in 0..rows {
            let v = y as f32 / s;
            let upper = (1. - v / (height * 0.52).max(123.)).max(0.);
            let lower = (1. - (height - v) / 80.).max(0.);
            let alpha = (upper * 135. + lower * 183.) as u32;
            if alpha > 0 {
                canvas.fill(0., v, w, 1. / s, (alpha << 24) | 0x110d0a);
            }
        }
        footer(&mut canvas, w, height);
        Self { canvas, embers }
    }

    fn firelight(&self, cv: &mut Cv, frame: u32) {
        if frame == 0 {
            return;
        }
        let t = frame as f32;
        let pulse = 0.15 + 0.095 * (t * 0.47).sin() + 0.055 * (t * 1.29).sin();
        for &(i, light) in &self.embers {
            let pixel = &mut cv.px[i as usize];
            *pixel = 0xff000000 | mix(*pixel, 0xffdc87, (pulse * light as f32) as u32);
        }
    }
}

// The Met, 27.181. Frame the scene from the bottom so the campfire stays
// visible at every aspect ratio. Omit the narrow photographic border.
fn homer(w: i32, h: i32) -> Option<(Image, f32, f32, f32)> {
    use zune_jpeg::zune_core::{
        bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions,
    };
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
        ZCursor::new(&include_bytes!("camp-fire.jpg")[..]),
        opts,
    );
    let rgb = decoder.decode().ok()?;
    let info = decoder.info()?;
    let (iw, ih) = (i32::from(info.width), i32::from(info.height));
    let zoom = (w as f32 / (iw - 56) as f32).max(h as f32 / (ih - 42) as f32);
    let cw = (w as f32 / zoom).round() as i32;
    let ch = (h as f32 / zoom).round() as i32;
    let left = ((iw - cw) as f32 * 0.60).round() as i32;
    let top = ih - ch - 21;
    let mut crop = Image::new(cw, ch, 0);
    for (row, out) in crop.px.chunks_exact_mut(cw as usize).enumerate() {
        let start = 3 * ((row + top as usize) * iw as usize + left as usize);
        for (p, color) in out.iter_mut().zip(rgb[start..].chunks_exact(3)) {
            *p = u32::from_be_bytes([255, color[0], color[1], color[2]]);
        }
    }
    let fire_x = (iw as f32 * 0.609 - left as f32) * zoom;
    let fire_y = (ih as f32 * 0.811 - top as f32) * zoom;
    Some((crop.scaled(w, h), fire_x, fire_y, ih as f32 * zoom))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_twice_shares_art_and_refreshes_without_motion() {
        let mut reader = Reader::from_prefs("test".into(), serde_json::json!({}), clock::At::now());
        reader.wait();
        reader.draw(460, 340, 1.);
        let image = reader.fire.background.as_ref().unwrap().image.clone();
        assert!(Arc::ptr_eq(&image, &Backdrop::request(460, 340, 1.).image));
        let start = Instant::now();
        while image.get().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        reader.fire.waiting = true;
        reader.fire.tick = Some(Instant::now());
        assert!(reader.tick_fire(false));
        reader.draw(460, 340, 1.);
        assert!(!reader.fire.waiting);
    }

    #[test]
    fn the_fire_remains_in_frame_and_only_the_highlights_move() {
        for (w, h, s) in [(424, 648, 1.), (850, 270, 1.), (850, 648, 1.25)] {
            let painting = Painting::new(w, h, s);
            assert!(!painting.embers.is_empty());
            let mut cv = Cv::new(w, h, s);
            cv.px.copy_from_slice(&painting.canvas.px);
            painting.firelight(&mut cv, 0);
            assert_eq!(cv.px, painting.canvas.px);
            painting.firelight(&mut cv, 3);
            let count = cv
                .px
                .iter()
                .zip(&painting.canvas.px)
                .filter(|(a, b)| a != b)
                .count();
            assert!(count > 100 && count < cv.px.len() / 8);
            let footer = cv.w as usize * (((h - 50) as f32 * s).round() as usize);
            assert_eq!(cv.px[footer..], painting.canvas.px[footer..]);
        }
    }

    #[test]
    fn wait_preserves_progress_and_leaves_the_ending_for_the_reader() {
        let mut now = clock::At::now();
        (now.year, now.month, now.day) = (2026, 11, 25);
        let mut r = Reader::from_prefs("test".into(), serde_json::json!({}), now);
        r.draw(550, 410, 1.);
        assert!(r.pages.len() > 2);
        r.change(Next);
        let at = r.offset;
        r.change(Wait);
        r.change(Resume);
        assert_eq!((r.page, r.offset), (1, at));
        while r.page + 1 < r.pages.len() {
            r.change(Next);
        }
        assert!(r.finished(r.index));
        assert!(!r.fire.showing);
        r.change(Next);
        assert!(r.fire.showing);
        r.change(Resume);
        assert_eq!((r.page, r.offset), (0, 0));
        assert!(r.finished(r.index));
    }
}
