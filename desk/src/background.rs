//! One background job at a time. Only retain compositions for visible outputs.
use super::workspaces::{Scope, Themes};
use starwm::{
    canvas::Image,
    wallpaper::{self, Fit},
};
use std::{
    process::{Child, Stdio},
    sync::{mpsc, Arc},
};

pub type Picture = (Arc<str>, Fit);
#[derive(Clone, PartialEq)]
struct Request(Picture, i32, i32, u32);

#[derive(Default)]
pub struct Pictures {
    picker: Option<(Child, usize, Scope, Fit)>,
    loading: Option<(Request, mpsc::Receiver<Option<Image>>)>,
    cache: Vec<(Request, Option<Image>)>,
    visible: Vec<Request>,
}

impl Drop for Pictures {
    fn drop(&mut self) {
        if let Some((mut child, ..)) = self.picker.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Pictures {
    pub fn choose(&mut self, display: &str, ws: usize, scope: Scope, fit: Fit) {
        if self.picker.is_some() {
            return;
        }
        match starwm::wl::deskhost::client_command("zenity", display)
            .env("GDK_BACKEND", "wayland").env("GTK_USE_PORTAL","0")
            .args(["--file-selection", "--title=Choose desktop image", "--file-filter=Images | *.[pP][nN][gG] *.[jJ][pP][gG] *.[jJ][pP][eE][gG] *.[wW][eE][bB][pP]"])
            .stdout(Stdio::piped()).spawn() {
            Ok(child) => self.picker=Some((child,ws,scope,fit)),
            Err(e)=>eprintln!("Playtronics image picker: {e}"),
        }
    }

    pub fn poll(&mut self, themes: &mut Themes) -> bool {
        let mut changed = false;
        if self
            .picker
            .as_mut()
            .is_some_and(|p| !matches!(p.0.try_wait(), Ok(None)))
        {
            let (child, ws, scope, fit) = self.picker.take().unwrap();
            if let Ok(out) = child.wait_with_output() {
                if out.status.success() {
                    if let Ok(name) = String::from_utf8(out.stdout) {
                        let path: Arc<str> = name.strip_suffix('\n').unwrap_or(&name).into();
                        if std::path::Path::new(&*path).is_absolute() {
                            themes.update(ws, scope, |t| t.picture = Some((path.clone(), fit)));
                            themes.save();
                            self.cache.retain(|(k, _)| k.0 .0 != path);
                            changed = true;
                        }
                    }
                }
            }
        }
        if let Some((_, rx)) = &self.loading {
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return changed,
                Err(_) => None,
            };
            let (key, _) = self.loading.take().unwrap();
            if result.is_none() {
                eprintln!("Playtronics could not load desktop image");
            }
            self.cache.push((key, result));
            changed = true;
        }
        changed
    }

    pub fn get(&mut self, pic: &Picture, w: i32, h: i32, bg: u32) -> Option<&Image> {
        let key = Request(pic.clone(), w, h, bg);
        self.visible.push(key.clone());
        if let Some((_, result)) = self.cache.iter().find(|(k, _)| k == &key) {
            return result.as_ref();
        }
        if self.loading.is_none() {
            let (tx, rx) = mpsc::channel();
            self.loading = Some((key.clone(), rx));
            let _ = std::thread::Builder::new()
                .name("wallpaper".into())
                .spawn(move || {
                    let _ = tx.send(render(key));
                });
        }
        None
    }

    pub fn finish(&mut self) {
        self.cache.retain(|(k, _)| self.visible.contains(k));
        self.visible.clear();
    }
}

// Decode one frame outside the compositor. Force the codec and supply the file
// on stdin so filenames cannot be interpreted as ImageMagick operations.
fn render(Request((path, fit), w, h, bg): Request) -> Option<Image> {
    let path = std::path::Path::new(&*path);
    let codec = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "png:-[0]",
        "jpeg" | "jpg" => "jpeg:-[0]",
        "webp" => "webp:-[0]",
        _ => return None,
    };
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
        return None;
    }
    let output = std::process::Command::new("magick")
        .stdin(std::fs::File::open(path).ok()?)
        .args([
            "-limit",
            "thread",
            "2",
            "-limit",
            "width",
            "16384",
            "-limit",
            "height",
            "16384",
            "-limit",
            "memory",
            "512MiB",
            "-limit",
            "map",
            "0",
            "-limit",
            "disk",
            "0",
            codec,
            "-auto-orient",
            "-background",
            &format!("#{:06x}", bg & 0xffffff),
            "-alpha",
            "remove",
            "-alpha",
            "off",
            "-colorspace",
            "sRGB",
            "-format",
            "%w %h\\n",
            "-write",
            "info:-",
            "-depth",
            "8",
            "rgb:-",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let end = output.stdout.iter().position(|&b| b == b'\n')?;
    let (a, b) = std::str::from_utf8(&output.stdout[..end])
        .ok()?
        .split_once(' ')?;
    let (pw, ph) = (a.parse::<i32>().ok()?, b.parse::<i32>().ok()?);
    let data = &output.stdout[end + 1..];
    if pw <= 0 || ph <= 0 || data.len() != pw as usize * ph as usize * 3 {
        return None;
    }
    let mut pic = Image::new(pw, ph, 0);
    for (pixel, rgb) in pic.px.iter_mut().zip(data.chunks_exact(3)) {
        *pixel = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
    }
    Some(wallpaper::compose(&pic, fit, w, h, bg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keeps_only_visible_sizes_and_remembers_failures() {
        let mut pics = Pictures::default();
        let pic: Picture = ("/example.png".into(), Fit::Fit);
        pics.cache
            .push((Request(pic.clone(), 2, 2, 0), Some(Image::new(2, 2, 1))));
        pics.cache.push((Request(pic.clone(), 3, 3, 0), None));
        assert!(pics.get(&pic, 2, 2, 0).is_some());
        assert!(pics.get(&pic, 3, 3, 0).is_none());
        assert!(pics.loading.is_none());
        pics.finish();
        assert_eq!(pics.cache.len(), 2);
        pics.get(&pic, 2, 2, 0);
        pics.finish();
        assert_eq!(pics.cache.len(), 1);
        pics.finish();
        assert!(pics.cache.is_empty());
    }
}
