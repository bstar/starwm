//! Edit a draft in logical pixels. Never overwrite a concurrent display change.
use super::model::*;
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};
type Rects = BTreeMap<String, [i32; 4]>;
pub struct Layout {
    pub rects: Rects,
    pub info: BTreeMap<String, String>,
    live: Rects,
    path: PathBuf,
    original: String,
    pub drag: Option<(String, i32, i32)>,
    pub scale: f32,
}
fn normalize(r: &mut Rects) {
    let left = r.values().map(|a| a[0]).min().unwrap_or(0);
    let top = r.values().map(|a| a[1]).min().unwrap_or(0);
    for v in r.values_mut() {
        v[0] -= left;
        v[1] -= top
    }
}
fn connector(s: &str) -> &str {
    s.split('#')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches('"')
}
fn request(r: &Rects) -> Result<String, String> {
    let mut parts = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut queue = vec![r.keys().next().ok_or("No displays")?];
    while let Some(name) = queue.pop() {
        if !seen.insert(name) {
            continue;
        }
        let [x, y, w, h] = r[name];
        if !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c))
            || x + w > 32768
            || y + h > 32768
        {
            return Err("Invalid display geometry".into());
        }
        for (other, &[a, b, c, d]) in r {
            if other == name {
                continue;
            }
            let dx = (x + w).min(a + c) - x.max(a);
            let dy = (y + h).min(b + d) - y.max(b);
            if dx.min(dy) > 0 {
                return Err("Displays must not overlap".into());
            }
            if dx.min(dy) == 0 && dx.max(dy) > 0 {
                queue.push(other)
            }
        }
        parts.push(format!("{name}={x},{y},{w},{h}"))
    }
    if seen.len() != r.len() {
        return Err("Connect all displays along an edge".into());
    }
    Ok(format!("session-layout:{}", parts.join(";")))
}
impl Layout {
    pub fn new() -> Option<Self> {
        let mut live = Rects::new();
        let mut info = BTreeMap::new();
        for v in list(&json(&["starwm", "msg", "outputs", "--json"])) {
            let name = text(&v["name"]).to_string();
            live.insert(
                name.clone(),
                serde_json::from_value(v["rect"].clone()).ok()?,
            );
            info.insert(
                name,
                format!(
                    "{:.2} Hz · {}×",
                    v["refresh_mhz"].as_f64()? / 1000.,
                    v["scale"]
                ),
            );
        }
        if live.is_empty() {
            return None;
        }
        let path = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
            })
            .join("starwm/outputs");
        let original = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            _ => return None,
        };
        let mut rects = live.clone();
        for line in original.lines() {
            if let Some(v) = rects.get_mut(connector(line)) {
                let mut words = line.split('#').next()?.split_whitespace();
                if words.any(|w| w == "at") {
                    let (x, y) = words.next()?.split_once(',')?;
                    v[0] = x.parse::<i32>().ok()?.clamp(-32768, 32768);
                    v[1] = y.parse::<i32>().ok()?.clamp(-32768, 32768)
                }
            }
        }
        normalize(&mut rects);
        Some(Self {
            rects,
            live,
            info,
            original,
            path,
            drag: None,
            scale: 1.,
        })
    }
    pub fn begin(&mut self, i: usize, x: i32, y: i32) {
        if let Some((k, v)) = self.rects.iter().nth(i) {
            self.drag = Some((
                k.clone(),
                x - (v[0] as f32 * self.scale) as i32,
                y - (v[1] as f32 * self.scale) as i32,
            ))
        }
    }
    pub fn motion(&mut self, x: i32, y: i32) {
        let Some((key, ox, oy)) = &self.drag else {
            return;
        };
        let [_, _, w, h] = self.rects[key];
        let x = ((x - ox) as f32 / self.scale) as i32;
        let y = ((y - oy) as f32 / self.scale) as i32;
        let mut choices = vec![];
        for (k, &[a, b, c, d]) in &self.rects {
            if k == key {
                continue;
            }
            let snap = |v: i32, start: i32, len: i32, size: i32| {
                let t = [start, start + (len - size) / 2, start + len - size]
                    .into_iter()
                    .min_by_key(|z| (z - v).abs())
                    .unwrap();
                if (t - v).abs() as f32 * self.scale < 10. {
                    t
                } else {
                    v.clamp(start - size + 1, start + len - 1)
                }
            };
            let px = snap(x, a, c, w);
            let py = snap(y, b, d, h);
            choices.extend([(a - w, py), (a + c, py), (px, b - h), (px, b + d)])
        }
        if let Some((a, b)) = choices
            .into_iter()
            .min_by_key(|(a, b)| i64::from(a - x).pow(2) + i64::from(b - y).pow(2))
        {
            self.rects.insert(key.clone(), [a, b, w, h]);
        }
    }
    pub fn apply(&mut self) -> Result<String, String> {
        normalize(&mut self.rects);
        let req = request(&self.rects)?;
        let fresh = Self::new().ok_or("Cannot read displays")?;
        if self.path.is_symlink() || fresh.live != self.live || fresh.original != self.original {
            return Err("Displays changed. Revert before editing.".into());
        }
        let mut pending = self.rects.clone();
        let mut data = String::new();
        for line in self.original.lines() {
            if let Some([x, y, ..]) = pending.remove(connector(line)) {
                let (body, comment) = line.split_once('#').unwrap_or((line, ""));
                let mut words = body.split_whitespace();
                while let Some(w) = words.next() {
                    if w == "off" {
                        return Err("Display has a pending disable rule".into());
                    }
                    if w == "at" {
                        words.next();
                        continue;
                    }
                    data.push_str(w);
                    data.push(' ')
                }
                data.push_str(&format!("at {x},{y}"));
                if !comment.is_empty() {
                    data.push_str(" #");
                    data.push_str(comment)
                }
            } else {
                data.push_str(line)
            }
            data.push('\n')
        }
        for (k, [x, y, ..]) in pending {
            data.push_str(&format!("{k} at {x},{y}\n"))
        }
        let live = query(&["starwm", "msg", "session-layout-support"]) == "positions-v1";
        let tmp = self
            .path
            .with_extension(format!("new-{}", std::process::id()));
        fs::create_dir_all(self.path.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut file = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
        let result = (|| {
            file.write_all(data.as_bytes())
                .and_then(|_| file.sync_all())
                .map_err(|e| e.to_string())?;
            if live && query(&["starwm", "msg", &req]) != "applied" {
                return Err("Layout rejected".to_string());
            }
            if live {
                for _ in 0..30 {
                    if Self::new().is_some_and(|l| l.live == self.rects) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50))
                }
                if !Self::new().is_some_and(|l| l.live == self.rects) {
                    return Err("Layout was not confirmed".into());
                }
            }
            if self.path.is_symlink()
                || fs::read_to_string(&self.path).unwrap_or_default() != self.original
            {
                return Err("Outputs file changed".into());
            }
            fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(tmp);
            if live && Self::new().is_some_and(|l| l.live != self.live) {
                let _ = query(&["starwm", "msg", &request(&self.live)?]);
            }
            return Err(e);
        }
        self.original = data;
        if live {
            self.live = self.rects.clone();
            Ok("Applied".into())
        } else {
            Ok("Saved for next login".into())
        }
    }
}
#[test]
fn geometry() {
    let mut rects = Rects::from([
        ("A".into(), [0, 0, 800, 600]),
        ("B".into(), [800, 0, 400, 600]),
    ]);
    assert!(request(&rects).is_ok());
    for x in [799, 801] {
        rects.get_mut("B").unwrap()[0] = x;
        assert!(request(&rects).is_err())
    }
}
