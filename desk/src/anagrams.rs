use super::*;
use ctl::Rect;
use std::hash::{BuildHasher, RandomState};
// The 9 by 3 atlas contains the text-only phosphor dots, bloom and ghost.
// Each cell is a 120 x 120 grayscale opacity mask for one uppercase glyph.
const ATLAS: &[u8; 388800] = include_bytes!("anagrams.gray");
const WIDTH: [i32; 27] = [
    66, 61, 61, 66, 56, 51, 66, 66, 32, 36, 66, 56, 81, 66, 66, 51, 66, 61, 51, 56, 66, 66, 85, 66,
    66, 56, 22,
];

// Only shuffle complete rounds. The named subject always types first.
fn named_round(line: &str) -> Option<&str> {
    let (kind, pair) = line.split_once('|')?;
    match kind {
        "person" | "company" | "country" | "city" | "place" | "band" | "team"
        | "title" | "character" | "event" | "site" => {}
        _ => return None,
    }
    let (name, result) = pair.split_once('/')?;
    [name, result].iter().all(|s| (3..=4).contains(&s.split_whitespace().count()))
        .then_some(pair)
}

fn rounds() -> impl Iterator<Item = &'static str> {
    include_str!("anagrams.txt").lines().filter_map(named_round)
}

// One history for every output. The first eight bytes identify the library;
// each following byte stores the played flag and a bounded cooldown.
#[derive(Default)]
pub(super) struct Rotation {
    // Borrow the embedded text once; every output indexes the same collection.
    pairs: Box<[&'static str]>,
    history: Vec<u8>,
}

impl Rotation {
    const PLAYED: u8 = 128;
    const HEADER: usize = 8;

    fn restore(&mut self, data: Vec<u8>, last: &str) {
        self.pairs = rounds().collect();
        let n = self.pairs.len();
        let catalog = include_str!("anagrams.txt");
        let fingerprint = |text: &str| text.bytes().fold(0u64, |h, b| {
            h.wrapping_mul(257).wrapping_add(b as u64)
        }).to_le_bytes();
        let id = fingerprint(catalog);
        if data.len() == n + Self::HEADER && data.starts_with(&id) {
            self.history = data;
            return;
        }
        self.history = vec![0; n + Self::HEADER];
        self.history[..Self::HEADER].copy_from_slice(&id);
        // For an append-only upgrade, show the additions once before returning
        // to the old library. Never apply positional history to reordered rows.
        let old_len = data.len().saturating_sub(Self::HEADER);
        if old_len > 0 && old_len < n {
            if let Some((end, _)) = catalog.match_indices('\n').nth(old_len - 1) {
                if data.starts_with(&fingerprint(&catalog[..=end])) {
                    self.history[Self::HEADER..Self::HEADER + old_len].fill(Self::PLAYED);
                    return;
                }
            }
        }
        if let Some(index) = self.pairs.iter().position(|&pair| pair == last) {
            self.history[Self::HEADER + index] = Self::PLAYED | 1;
        }
    }

    fn draw(&mut self) -> &'static str {
        let flags = &mut self.history[Self::HEADER..];
        if flags.iter().all(|v| v & Self::PLAYED != 0) {
            for v in flags.iter_mut() {
                *v &= !Self::PLAYED;
            }
        }
        // If the history was corrupted, discard cooldowns before repeating a pair.
        if !flags.contains(&0) {
            for v in flags.iter_mut() {
                *v &= Self::PLAYED;
            }
        }
        let available = flags.iter().filter(|&&v| v == 0).count();
        let rank = RandomState::new().hash_one(available) as usize % available;
        let (index, _) = flags.iter().enumerate().filter(|&(_, &v)| v == 0).nth(rank).unwrap();
        for v in flags.iter_mut() {
            if *v & !Self::PLAYED != 0 {
                *v -= 1;
            }
        }
        // Keep the most recent five sixths out of the next cycle.
        flags[index] = Self::PLAYED | (flags.len() * 5 / 6).min(127) as u8;
        self.pairs[index]
    }

    fn next(&mut self) -> &'static str {
        let path = ctl::path().with_file_name("anagrams-history");
        if self.history.is_empty() {
            let data = std::fs::read(&path).unwrap_or_default();
            let last = std::fs::read_to_string(path.with_file_name("anagrams-last")).unwrap_or_default();
            self.restore(data, &last);
        }
        let next = self.draw();
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, &self.history).and_then(|_| std::fs::rename(tmp, path)) {
            eprintln!("starwm: saving anagram history: {e}");
        }
        next
    }
}

#[derive(Default)]
pub(super) struct Wallpaper {
    rect: Option<Rect>,
    output: String,
    source: Option<Source>,
    pub layers: Vec<Layer>,
    previous: Option<Rect>,
    start: Option<Instant>,
    current: &'static str,
    seed: u64,
    last: [(u64, u32); 2],
    clock: Option<std::rc::Rc<()>>,
}
// Each key finishes lighting before the next. Spaces get their own beat.
fn typing_alpha(t: usize, index: usize, count: usize) -> u32 {
    let beat = 156.min(2520 / count.max(1));
    let onset = 100 + index * beat;
    let rise = 38.min(beat).max(1);
    let x = t.saturating_sub(onset).min(rise) as f32 / rise as f32;
    (255. * x * x * (3. - 2. * x)).round() as u32
}
fn fade_in(t: usize, onset: usize) -> u32 {
    let x = t.saturating_sub(onset).min(205) as f32 / 205.;
    (255. * x * x * (3. - 2. * x)).round() as u32
}
fn glyph(c: char) -> usize {
    if c.is_ascii_uppercase() {
        c as usize - 65
    } else {
        26
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Desktop(usize),
    Screensaver,
}

impl Wallpaper {
    pub fn configure(&mut self, output: &str, rect: Rect, source: Option<Source>) {
        if self.output != output {
            self.output = output.to_owned();
            self.current = "";
            self.restart();
        }
        if self.source != source {
            self.source = source;
            self.restart();
        }
        self.rect = source.map(|_| rect);
    }

    // Cancel any pending hold so a refresh starts on the next frame.
    pub fn restart(&mut self) {
        self.clock = None;
        self.start = None;
    }

    // The general event loop can sleep for 250 ms. Drive only these two
    // subsurfaces on the target display's clock, sleeping through holds.
    pub fn schedule(
        &mut self,
        handle: Option<&starwm::wl::LoopHandle<'static, State>>,
        output: usize,
        refresh: u32,
    ) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        if self.rect.is_none() {
            self.clock = None;
            return;
        }
        if self.clock.is_some() {
            return;
        }
        let Some(handle) = handle else { return };
        let clock = std::rc::Rc::new(());
        let token = std::rc::Rc::downgrade(&clock);
        let interval =
            Duration::from_nanos(1_000_000_000_000 / refresh.clamp(30000, 144000) as u64);
        if handle
            .insert_source(
                Timer::from_duration(interval),
                move |deadline, _, state: &mut State| {
                    if token.upgrade().is_none() {
                        return TimeoutAction::Drop;
                    }
                    let Some(d) = desk!(state).as_mut() else {
                        return TimeoutAction::Drop;
                    };
                    let Some(words) = d.fireflies.words.get_mut(output) else { return TimeoutAction::Drop };
                    if state.host.configured {
                        let (changed, grew) = words.paint(&state.host, &mut d.fireflies.rotation);
                        if grew {
                            d.dirty = true;
                        } else if changed {
                            state.host.root.commit();
                        }
                    }
                    let now = Instant::now();
                    if let Some(start) = words.start {
                        let elapsed = now.saturating_duration_since(start);
                        let ms = elapsed.as_millis();
                        let wake = match ms {
                            4300..5333 => 5334,
                            7650..10266 => 10267,
                            11250..11467 => 11467,
                            _ => 0,
                        };
                        if wake != 0 {
                            return TimeoutAction::ToInstant(start + Duration::from_millis(wake));
                        }
                    }
                    let mut next = deadline + interval;
                    if next <= now {
                        next = now + interval
                    }
                    TimeoutAction::ToInstant(next)
                },
            )
            .is_ok()
        {
            self.clock = Some(clock)
        }
    }
    pub fn scheduled(&self) -> bool {
        self.clock.is_some()
    }
    pub fn idle(&self) -> bool {
        self.rect.is_none() && self.layers.is_empty()
    }
    fn advance(&mut self, pair: &'static str) {
        self.current = pair;
        self.seed = RandomState::new().hash_one(pair);
        self.start = Some(Instant::now());
        self.last = [(u64::MAX, 0); 2];
    }
    pub fn paint(&mut self, host: &Host, rotation: &mut Rotation) -> (bool, bool) {
        let Some(rect @ (x, y, w, h)) = self.rect else {
            let had = !self.layers.is_empty();
            self.layers.clear();
            self.previous = None;
            return (had, had);
        };
        let fresh = self.layers.is_empty();
        if fresh {
            self.layers = Layer::overlays::<2>(host).into();
        }
        if self.previous != Some(rect) {
            self.previous = Some(rect);

            self.last = [(u64::MAX, 0); 2];
        }
        if self
            .start
            .is_none_or(|t| t.elapsed().as_millis() >= 11467)
        {
            self.advance(rotation.next());
        }
        let t = self
            .start
            .map_or(0, |s| s.elapsed().as_millis() as usize * 3 / 4);
        let Some((a, b)) = self.current.split_once('/') else {
            return (false, false);
        };
        let mut order: Vec<_> = a
            .to_ascii_uppercase()
            .chars()
            .filter(char::is_ascii_uppercase)
            .enumerate()
            .collect();
        order.sort_by_key(|&(i, _)| {
            fireflies::hash(self.seed ^ i as u64)
        });
        let count = order.len().max(1);
        let mut changed = false;
        for (j, line) in [a, b].iter().enumerate() {
            let mut remaining = order.clone();
            let mut offset = 0;
            let mut visible = 0u64;
            let mut run = vec![];
            let length = line.chars().count();
            let mut caret = 0.0f32;
            for (index, c) in line.to_ascii_uppercase().chars().enumerate() {
                let key = typing_alpha(t, index, length);
                if j == 0 && key > 0 {
                    let advance = if c == ' ' { 34 } else { WIDTH[glyph(c)] };
                    caret = offset as f32 + advance as f32;
                }
                if c == ' ' {
                    offset += 34;
                    continue;
                }
                let k = glyph(c);
                let opacity = if k == 26 {
                    if j == 0 {
                        key.min(255 - fade_in(t, 4000))
                    } else {
                        fade_in(t, 5440)
                    }
                } else if let Some(r) = remaining.iter().position(|o| o.1 == c) {
                    let item = remaining.remove(r);
                    let rank = order.iter().position(|o| *o == item).unwrap_or(0);
                    // Both occurrences follow the same shuffled source rank.
                    let transfer = fade_in(t, 4000 + 1450 * rank / count);
                    if j == 0 {
                        key.min(255 - transfer)
                    } else {
                        transfer
                    }
                } else {
                    0
                };
                if opacity > 0 {
                    visible |= 1 << run.len()
                }
                run.push((offset, k, opacity));
                offset += WIDTH[k];
            }
            let fade = 8400usize.saturating_sub(t).min(700) as f32 / 700.;
            let alpha = (255. * fade * fade * (3. - 2. * fade)) as u32;
            if self.last[j] == (visible, alpha)
                && !(j == 0 && t <= 3200)
                && !(4000..=5700).contains(&t)
            {
                continue;
            }
            self.last[j] = (visible, alpha);
            changed = true;
            let layer = &mut self.layers[j];
            let caret_alpha = if j == 0 {
                let finish = 100 + (length - 1) * 156.min(2520 / length) + 280;
                (255 - fade_in(t, finish)) * 3 / 4
            } else {
                0
            };
            if (visible == 0 && caret_alpha == 0) || alpha == 0 {
                if layer.mapped {
                    layer.hide()
                }
                continue;
            }
            let width = offset + 26;
            let mut cv = Cv::new(width, 120, 1.);
            if caret_alpha > 0 {
                let weights = [0., 24., 70., 220., 255., 220., 70., 24., 0.];
                for dx in 1..weights.len() {
                    let weight = weights[dx] + (weights[dx - 1] - weights[dx]) * caret.fract();
                    let a = caret_alpha * weight.round() as u32 / 255;
                    for v in 36..94 {
                        cv.px[v * width as usize + caret as usize + 8 + dx] = (a << 24)
                            | ((a * 220 / 255) << 16)
                            | ((a * 217 / 255) << 8)
                            | (a * 244 / 255);
                    }
                }
            }
            for (left, k, opacity) in run {
                if opacity == 0 {
                    continue;
                }
                for v in 0..120usize {
                    for u in 0..(WIDTH[k] as usize + 26) {
                        let value = ATLAS[(k / 9 * 120 + v) * 1080 + k % 9 * 120 + u] as u32;
                        if value == 0 {
                            continue;
                        }
                        let a = value * alpha * opacity / 65025;
                        let px = &mut cv.px[v * width as usize + left as usize + u];
                        if a > (*px >> 24) {
                            let (r, g, b) = if j == 0 {
                                (220, 217, 244)
                            } else {
                                (121, 121, 255)
                            };
                            *px = (a << 24)
                                | ((a * r / 255) << 16)
                                | ((a * g / 255) << 8)
                                | (a * b / 255);
                        }
                    }
                }
            }
            let factor = (w as f32 / 2560.)
                .min(h as f32 / 1440.)
                .min(w as f32 * 0.84 / width as f32);
            let (lw, lh) = (
                (width as f32 * factor).round().max(1.) as i32,
                (120. * factor).round().max(1.) as i32,
            );
            let frac = if (self.seed as usize ^ j) & 1 == 0 {
                18
            } else {
                82
            };
            let row = if ((self.seed >> 1) as usize ^ j) & 1 == 0 {
                30
            } else {
                66
            };
            layer.put(x + (w - lw) * frac / 100, y + h * row / 100 - lh / 2);
            layer.show(host, &cv, lw, lh);
        }
        (changed, fresh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn white_text_types_one_key_at_a_time() {
        for n in 1..=63 {
            for t in 0..3100 {
                let mut previous = 255;
                for i in 0..n {
                    let value = typing_alpha(t, i, n);
                    if value > 0 {
                        assert_eq!(previous, 255);
                    }
                    previous = value;
                }
            }
            assert_eq!(typing_alpha(3000, n - 1, n), 255);
        }
    }
    #[test]
    fn phrase_rounds() {
        let mut seen = std::collections::HashSet::new();
        let mut signatures = std::collections::HashSet::new();
        assert!(named_round("Silent Albert Einstein/Ten elite brains listen").is_none());
        assert!(named_round("phrase|Clint Eastwood directs/Old West action credits").is_none());
        for row in include_str!("anagrams.txt").lines() {
            let line = named_round(row).unwrap_or_else(|| panic!("Invalid named round: {row}"));
            let (a, b) = line.split_once('/').unwrap();
            let mut signature: Vec<_> = a.to_ascii_uppercase().bytes().filter(u8::is_ascii_uppercase).collect();
            signature.sort_unstable();
            assert!(signatures.insert(signature), "{line}");
            for text in [a, b] {
                assert!((3..=4).contains(&text.split_whitespace().count()), "{text}");
                assert!(seen.insert(text.to_ascii_uppercase()));
            }
        }
        assert!(signatures.len() >= 2);
    }
    #[test]
    fn transfer_fades_in_rank_order() {
        for n in 3..=63 {
            for rank in 0..n {
                let onset = 4000 + 1450 * rank / n;
                assert_eq!(fade_in(onset, onset), 0);
                assert!((120..=135).contains(&fade_in(onset + 102, onset)));
                assert_eq!(fade_in(5700, onset), 255);
            }
        }
    }
    #[test]
    fn refresh_preserves_cycle_and_repaint_preserves_animation() {
        let mut w = Wallpaper::default();
        let rect = (0, 0, 1920, 1080);
        let desktop = Some(Source::Desktop(0));
        let mut rotation = Rotation::default();
        rotation.restore(Vec::new(), "");
        w.configure("A", rect, desktop);
        w.advance(rotation.draw());
        let start = w.start;
        w.configure("A", rect, desktop);
        assert_eq!(w.start, start);
        for source in [Some(Source::Screensaver), desktop, Some(Source::Desktop(1)), None, desktop] {
            w.configure("A", rect, source);
            assert!(w.start.is_none());
        }
        let mut recent = std::collections::VecDeque::new();
        let n = rounds().count();
        for _ in 0..100 {
            let saved = rotation.history;
            assert_eq!(saved.len(), n + 8);
            rotation = Rotation::default();
            rotation.restore(saved, "");
            let next = rotation.draw();
            assert!(!recent.contains(&next));
            recent.push_back(next);
            if recent.len() > (n * 5 / 6).min(127) { recent.pop_front(); }
        }
    }
    #[test]
    fn appended_rounds_play_before_the_old_catalog() {
        let mut rotation = Rotation::default();
        let first = include_str!("anagrams.txt").split_inclusive('\n').next().unwrap();
        let mut history = first.bytes().fold(0u64, |h, b| {
            h.wrapping_mul(257).wrapping_add(b as u64)
        }).to_le_bytes().to_vec();
        history.push(0);
        rotation.restore(history, "");
        let old = rotation.pairs[0];
        for _ in 1..rotation.pairs.len() {
            assert_ne!(rotation.draw(), old);
        }
    }
    #[test]
    fn restart_shuffle() {
        let mut starts = HashSet::new();
        let first = rounds().next().unwrap();
        for _ in 0..100 {
            let mut rotation = Rotation::default();
            rotation.restore(Vec::new(), first);
            let next = rotation.draw();
            assert_ne!(next, first);
            starts.insert(next);
        }
        assert!(starts.len() > 1);
    }
    #[test]
    fn complete_cycles() {
        let mut rotation = Rotation::default();
        rotation.restore(Vec::new(), "");
        let n = rounds().count();
        let mut prev = "";
        for _ in 0..100 {
            let mut seen = std::collections::HashSet::new();
            for _ in 0..n {
                let next = rotation.draw();
                assert_ne!(next, prev);
                prev = next;
                assert!(seen.insert(prev));
                let (a, b) = prev.split_once('/').unwrap();
                let key = |s: &str| {
                    let mut letters: Vec<_> = s
                        .to_ascii_uppercase()
                        .chars()
                        .filter(char::is_ascii_uppercase)
                        .collect();
                    letters.sort();
                    letters
                };
                assert_eq!(key(a), key(b));
                assert!(!a
                    .split_whitespace()
                    .any(|x| b.split_whitespace().any(|y| x.eq_ignore_ascii_case(y))));
                assert!(a.len() < 64 && b.len() < 64);
            }
        }
    }
}
