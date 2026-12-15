//! What `starwm settings` edits: a scheme's config file, kept as its lines,
//! and the form its template documents.
//!
//! Every scheme's template describes its keys the same way --
//! `# key = a|b|SPEC  what it does`, and for the lines that list things,
//! `# kind ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND` -- so the form is
//! read from the template of the scheme that is running and stays in step
//! with it. Editing changes only the lines edited; comments, order and lines
//! the form does not know are kept as written.

use std::io;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool,
    /// `#RRGGBB` or `#AARRGGBB`.
    Colour,
    /// The values offered, and whether others may be typed.
    Pick { options: Vec<String>, free: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub key: String,
    pub kind: Kind,
    /// The values as the template writes them, such as `NAME|PATH|none`.
    pub spec: String,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub label: String,
    /// May be left out of the line, as NeXTSTEP's `[NAME =]`.
    pub optional: bool,
}

/// A kind of line that lists something: a dock tile, a desktop object.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemKind {
    pub word: String,
    /// The fields, grouped as `|` separates them; `=` separates the fields
    /// of a group.
    pub groups: Vec<Vec<Field>>,
    pub doc: String,
}

impl ItemKind {
    pub fn fields(&self) -> impl Iterator<Item = &Field> {
        self.groups.iter().flatten()
    }

    pub fn field_count(&self) -> usize {
        self.groups.iter().map(Vec::len).sum()
    }

    /// The fields of `line`, which starts with this kind's word.
    pub fn split(&self, line: &str) -> Vec<String> {
        let rest = line.trim().strip_prefix(&self.word).unwrap_or("").trim();
        let mut out = Vec::new();
        let mut parts = rest.splitn(self.groups.len(), '|');
        for group in &self.groups {
            let part = parts.next().unwrap_or("").trim();
            match group.len() {
                1 => out.push(part.to_string()),
                _ => {
                    let (a, b) = match part.split_once('=') {
                        Some((a, b)) => (a.trim(), b.trim()),
                        None if group[0].optional => ("", part),
                        None => (part, ""),
                    };
                    out.push(a.to_string());
                    out.push(b.to_string());
                    out.extend(std::iter::repeat_n(String::new(), group.len() - 2));
                }
            }
        }
        out
    }

    /// The line for `fields`.
    pub fn join(&self, fields: &[String]) -> String {
        let mut it = fields.iter().map(|f| f.trim());
        let groups: Vec<String> = self
            .groups
            .iter()
            .map(|g| {
                let vals: Vec<(&Field, &str)> = g.iter().map(|f| (f, it.next().unwrap_or(""))).collect();
                let kept: Vec<&str> = vals.iter().filter(|(f, v)| !(f.optional && v.is_empty())).map(|(_, v)| *v).collect();
                kept.join(" = ")
            })
            .collect();
        let mut s = self.word.clone();
        for (k, g) in groups.iter().enumerate() {
            if k > 0 {
                s.push_str(" |");
            }
            if !g.is_empty() {
                s.push(' ');
                s.push_str(g);
            } else if k == 0 {
                s.push(' ');
            }
        }
        s.trim_end().to_string()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub settings: Vec<Setting>,
    pub items: Vec<ItemKind>,
}

/// A token of a template's value form rather than of its description.
fn spec_token(t: &str) -> bool {
    t.contains('|')
        || t.starts_with('#')
        || (!t.is_empty() && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '_' | '[' | ']' | ',' | '.' | '=')))
}

fn label(spec: &str) -> String {
    let s = spec.trim().trim_matches(|c| c == '[' || c == ']').trim();
    match s {
        "ICON" => "Icon".into(),
        "TITLE" => "Title".into(),
        "NAME" => "Name".into(),
        "COMMAND" => "Command".into(),
        "WM_CLASS" => "Window class".into(),
        s if s.starts_with("WM_CLASS") => "Window classes".into(),
        s => {
            let lower = s.replace('_', " ").to_lowercase();
            let mut c = lower.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

/// The form a template documents.
pub fn form(template: &str) -> Form {
    #[derive(PartialEq)]
    enum Last {
        None,
        Setting,
        Item,
    }
    let mut form = Form::default();
    let mut last = Last::None;
    for line in template.lines() {
        let Some(body) = line.strip_prefix('#') else {
            last = Last::None;
            continue;
        };
        let text = body.trim();
        let indent = body.len() - body.trim_start().len();
        if text.is_empty() {
            last = Last::None;
            continue;
        }
        if indent >= 4 {
            let doc = match last {
                Last::Setting => form.settings.last_mut().map(|s| &mut s.doc),
                Last::Item => form.items.last_mut().map(|i| &mut i.doc),
                Last::None => None,
            };
            if let Some(doc) = doc {
                if !doc.is_empty() {
                    doc.push(' ');
                }
                doc.push_str(text);
            }
            continue;
        }
        last = Last::None;
        let first = text.split_whitespace().next().unwrap_or("");
        if !first.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            continue;
        }
        let rest = text[first.len()..].trim_start();
        if let Some(v) = rest.strip_prefix('=') {
            // A setting: its value form, then what it does.
            let v = v.trim_start();
            let mut spec_end = 0;
            let mut pos = 0;
            for tok in v.split_whitespace() {
                let at = pos + v[pos..].find(tok).unwrap_or(0);
                if !spec_token(tok) {
                    break;
                }
                pos = at + tok.len();
                spec_end = pos;
            }
            let spec = v[..spec_end].trim().to_string();
            if spec.is_empty() || form.settings.iter().any(|s| s.key == first) {
                continue;
            }
            let alts: Vec<&str> = spec.split('|').map(str::trim).collect();
            let options: Vec<String> = alts.iter().filter(|a| a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')).map(|a| a.to_string()).collect();
            let kind = if options == ["true", "false"] {
                Kind::Bool
            } else if spec.starts_with('#') {
                Kind::Colour
            } else {
                Kind::Pick { free: options.len() < alts.len(), options }
            };
            form.settings.push(Setting { key: first.to_string(), kind, spec, doc: v[spec_end..].trim().to_string() });
            last = Last::Setting;
        } else if !rest.is_empty() && (rest.contains('|') || rest.split_whitespace().all(spec_token)) {
            if form.items.iter().any(|i| i.word == first) {
                continue;
            }
            let groups = rest
                .split('|')
                .map(|g| {
                    let subs: Vec<&str> = g.split('=').collect();
                    subs.iter()
                        .enumerate()
                        .map(|(k, s)| Field { label: label(s), optional: k + 1 < subs.len() && s.trim().starts_with('[') })
                        .collect()
                })
                .collect();
            form.items.push(ItemKind { word: first.to_string(), groups, doc: String::new() });
            last = Last::Item;
        }
    }
    form
}

/// A config file as its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub lines: Vec<String>,
}

/// The key of a `key = value` line.
fn setting_key(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.starts_with('#') {
        return None;
    }
    let (k, _) = t.split_once('=')?;
    let k = k.trim();
    (!k.is_empty() && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')).then_some(k)
}

impl Doc {
    pub fn parse(text: &str) -> Doc {
        Doc { lines: text.lines().map(str::to_string).collect() }
    }

    pub fn text(&self) -> String {
        let mut s = self.lines.join("\n");
        s.push('\n');
        s
    }

    /// The value set for `key`: the last line's, as the schemes read it.
    pub fn get(&self, key: &str) -> Option<String> {
        self.lines.iter().rev().find(|l| setting_key(l) == Some(key)).and_then(|l| l.split_once('=')).map(|(_, v)| v.trim().to_string())
    }

    /// Set `key` to `value`, or back to its default when `None`.
    pub fn set(&mut self, key: &str, value: Option<&str>) {
        let at: Vec<usize> = (0..self.lines.len()).filter(|&i| setting_key(&self.lines[i]) == Some(key)).collect();
        let line = value.map(|v| format!("{key} = {v}"));
        match (at.first(), line) {
            (Some(&first), Some(line)) => {
                self.lines[first] = line;
                for &i in at[1..].iter().rev() {
                    self.lines.remove(i);
                }
            }
            (Some(_), None) => {
                for &i in at.iter().rev() {
                    self.lines.remove(i);
                }
            }
            (None, Some(line)) => {
                // After the last setting, else before the first listed thing.
                let pos = (0..self.lines.len())
                    .rev()
                    .find(|&i| setting_key(&self.lines[i]).is_some())
                    .map(|i| i + 1)
                    .or_else(|| (0..self.lines.len()).find(|&i| { let t = self.lines[i].trim(); !t.is_empty() && !t.starts_with('#') }))
                    .unwrap_or(self.lines.len());
                self.lines.insert(pos, line);
            }
            (None, None) => {}
        }
    }

    /// The kind of line `i`, if it lists something.
    pub fn kind_of<'a>(&self, i: usize, form: &'a Form) -> Option<&'a ItemKind> {
        let l = self.lines.get(i)?;
        if l.trim().starts_with('#') || setting_key(l).is_some() {
            return None;
        }
        let word = l.split_whitespace().next()?;
        form.items.iter().find(|k| k.word == word)
    }

    /// The lines that list things, in order.
    pub fn items(&self, form: &Form) -> Vec<usize> {
        (0..self.lines.len()).filter(|&i| self.kind_of(i, form).is_some()).collect()
    }

    /// Write the file whole, replacing it in one step.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.text())?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scheme_template_gives_a_form() {
        for s in crate::scheme::SCHEMES {
            let f = form(&(s.settings)().template);
            assert!(f.settings.iter().any(|k| k.key == "command_key"), "{}: {:?}", s.id, f.settings);
            assert!(!f.items.is_empty(), "{}", s.id);
            for k in &f.items {
                assert!(k.field_count() >= 1, "{} {}", s.id, k.word);
            }
            for st in &f.settings {
                assert!(!st.key.is_empty() && !st.spec.is_empty(), "{} {:?}", s.id, st);
            }
        }
    }

    #[test]
    fn reads_kinds_values_and_items() {
        let t = "# x configuration\n#\n# background  = #RRGGBB     desktop colour\n\
                 # mono        = true|false  use the greys\n\
                 # wallpaper   = NAME|PATH|none   the desktop's bitmap\n#                  stretched\n\
                 # app_font    = FAMILY SIZE menu font\n\
                 # dock [NAME =] ICON | WM_CLASS[,WM_CLASS...] | COMMAND\n#     One tile.\n\
                 # icon WM_CLASS = ICON\n# group NAME\n# workspace = nautilus\n";
        let f = form(t);
        let keys: Vec<&str> = f.settings.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["background", "mono", "wallpaper", "app_font"]);
        assert_eq!(f.settings[0].kind, Kind::Colour);
        assert_eq!(f.settings[1].kind, Kind::Bool);
        assert_eq!(f.settings[2].kind, Kind::Pick { options: vec!["none".into()], free: true });
        assert_eq!(f.settings[2].doc, "the desktop's bitmap stretched");
        assert_eq!(f.settings[3].spec, "FAMILY SIZE");
        assert_eq!(f.settings[3].doc, "menu font");
        let dock = &f.items[0];
        assert_eq!(dock.doc, "One tile.");
        let labels: Vec<&str> = dock.fields().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["Name", "Icon", "Window classes", "Command"]);
        assert!(dock.groups[0][0].optional);
        let line = "dock Editor = authserver | Edit | kitty --class=Edit nvim | x";
        let v = dock.split(line);
        assert_eq!(v, ["Editor", "authserver", "Edit", "kitty --class=Edit nvim | x"]);
        assert_eq!(dock.join(&v), line);
        let v = dock.split("dock Terminal | | kitty");
        assert_eq!(v, ["", "Terminal", "", "kitty"]);
        assert_eq!(dock.join(&v), "dock Terminal | | kitty");
        let icon = &f.items[1];
        assert_eq!(icon.split("icon Gimp = paint"), ["Gimp", "paint"]);
        assert_eq!(icon.join(&["Gimp".into(), "paint".into()]), "icon Gimp = paint");
        assert_eq!(f.items[2].join(&["Games".into()]), "group Games");
    }

    #[test]
    fn edits_only_the_lines_it_changes() {
        let f = form("# mono = true|false\n# wallpaper = NAME\n# dock ICON | WM_CLASS | COMMAND\n");
        let mut d = Doc::parse("# head\nmono = false\n\ndock a | b | c\n# workspace = x\ndock d | e | f\n");
        assert_eq!(d.get("mono").as_deref(), Some("false"));
        assert_eq!(d.items(&f), [3, 5]);
        d.set("mono", Some("true"));
        d.set("wallpaper", Some("castle"));
        assert_eq!(d.text(), "# head\nmono = true\nwallpaper = castle\n\ndock a | b | c\n# workspace = x\ndock d | e | f\n");
        d.set("mono", None);
        assert_eq!(d.get("mono"), None);
        let mut e = Doc::parse("# only comments\ndock a | b | c\n");
        e.set("mono", Some("true"));
        assert_eq!(e.text(), "# only comments\nmono = true\ndock a | b | c\n");
    }
}
