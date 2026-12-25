//! Share the public reading edition and keep the reader's activity private.
use super::*;
use std::process::{Child, Command, Stdio};

impl Story {
    pub(super) fn url(&self) -> String {
        format!(
            "https://standardebooks.org/ebooks/{}/text/{}",
            self.repo.replace('_', "/"),
            self.file.trim_end_matches(".xhtml")
        )
    }

    pub(super) fn full_text(&self) -> String {
        format!(
            "{}\n{} · {}\n\n{}\n\nStandard Ebooks · {}",
            self.title,
            self.byline().0,
            self.date,
            self.body.replace('\n', "\n\n"),
            self.url()
        )
    }

    pub(super) fn mailto(&self) -> String {
        fn encode(s: &str) -> String {
            use std::fmt::Write;
            let mut out = String::new();
            for b in s.bytes() {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    out.push(b as char);
                } else {
                    write!(&mut out, "%{b:02X}").unwrap();
                }
            }
            out
        }
        let subject = format!("{} — {}", self.title, self.author);
        format!(
            "mailto:?subject={}&body={}",
            encode(&subject),
            encode(&self.url())
        )
    }
}

// wl-copy must connect to this same compositor before it can return. Poll
// the child from the event loop even if the reader closes in the meantime.
pub(crate) struct CopyJob {
    child: Child,
    index: usize,
    message: &'static str,
}

pub(super) fn copy(d: &mut Desk, display: &str, action: Action) {
    let Some(r) = &mut d.reader else { return };
    if !r.sharing || d.campfire_copy.is_some() {
        return;
    }
    let story = &shelf()[r.index];
    let (text, message) = if action == CopyStory {
        (story.full_text(), "Story copied")
    } else {
        (story.url(), "Link copied")
    };
    let child = Command::new("wl-copy")
        .args(["--type", "text/plain;charset=utf-8", "--", &text])
        .env("WAYLAND_DISPLAY", display)
        .env_remove("WAYLAND_SOCKET")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    r.rev += 1;
    r.notice = None;
    match child {
        Ok(child) => {
            d.campfire_copy = Some(CopyJob {
                child,
                index: r.index,
                message,
            })
        }
        Err(_) => r.notice = Some(("Clipboard unavailable", Instant::now())),
    }
}

pub(crate) fn tick(d: &mut Desk) {
    if let Some(job) = &mut d.campfire_copy {
        if let Some(result) = job.child.try_wait().transpose() {
            if let Some(r) = d
                .reader
                .as_mut()
                .filter(|r| r.sharing && r.index == job.index)
            {
                let msg = if result.is_ok_and(|s| s.success()) {
                    job.message
                } else {
                    "Couldn’t copy"
                };
                r.notice = Some((msg, Instant::now()));
                r.rev += 1;
                d.dirty = true;
            }
            d.campfire_copy = None;
        }
    }
    if let Some(r) = &mut d.reader {
        if r.notice
            .is_some_and(|(_, t)| t.elapsed() >= Duration::from_secs(2))
        {
            r.notice = None;
            r.rev += 1;
            d.dirty = true;
        }
    }
}
