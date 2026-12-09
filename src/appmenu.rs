//! Application menus. Programs that can export their menu bar (Chromium,
//! Qt, GTK with an appmenu module) register it with the
//! `com.canonical.AppMenu.Registrar` D-Bus service, which this module
//! provides, and are then driven over the `com.canonical.dbusmenu` interface.

use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use zbus::blocking::{connection, Connection};
use zbus::message::Header;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const NAME: &str = "com.canonical.AppMenu.Registrar";
const PATH: &str = "/com/canonical/AppMenu/Registrar";
const DBUSMENU: &str = "com.canonical.dbusmenu";
/// How long a program gets to describe its menu before we give up on it.
const TIMEOUT: Duration = Duration::from_millis(300);

/// X window id -> (bus name, menu object path).
type Map = Arc<Mutex<HashMap<u32, (String, String)>>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub children: Vec<Item>,
}

struct Registrar {
    map: Map,
    notify: Box<dyn Fn() + Send + Sync>,
}

#[zbus::interface(name = "com.canonical.AppMenu.Registrar")]
impl Registrar {
    fn register_window(&self, window_id: u32, menu_object_path: ObjectPath<'_>, #[zbus(header)] header: Header<'_>) {
        if let Some(sender) = header.sender() {
            self.map.lock().unwrap().insert(window_id, (sender.to_string(), menu_object_path.to_string()));
            (self.notify)();
        }
    }

    fn unregister_window(&self, window_id: u32) {
        self.map.lock().unwrap().remove(&window_id);
        (self.notify)();
    }

    fn get_menu_for_window(&self, window_id: u32) -> zbus::fdo::Result<(String, OwnedObjectPath)> {
        let map = self.map.lock().unwrap();
        let (name, path) = map.get(&window_id).ok_or_else(|| zbus::fdo::Error::Failed("no menu".into()))?;
        let path = ObjectPath::try_from(path.as_str()).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        Ok((name.clone(), path.into()))
    }
}

pub struct AppMenus {
    conn: Connection,
    map: Map,
}

impl AppMenus {
    /// Become the session's menu registrar. `notify` is called, from another
    /// thread, whenever a window registers or withdraws a menu.
    pub fn start(notify: impl Fn() + Send + Sync + 'static) -> zbus::Result<AppMenus> {
        let map = Map::default();
        let registrar = Registrar { map: map.clone(), notify: Box::new(notify) };
        let conn = connection::Builder::session()?.name(NAME)?.serve_at(PATH, registrar)?.build()?;
        Ok(AppMenus { conn, map })
    }

    pub fn has(&self, win: u32) -> bool {
        self.map.lock().unwrap().contains_key(&win)
    }

    pub fn forget(&self, win: u32) {
        self.map.lock().unwrap().remove(&win);
    }

    /// The top-level menus of a window's menu bar.
    pub fn layout(&self, win: u32) -> Option<Vec<Item>> {
        let (dest, path) = self.map.lock().unwrap().get(&win)?.clone();
        let conn = self.conn.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch(&conn, &dest, &path));
        });
        rx.recv_timeout(TIMEOUT).ok()?.ok()
    }

    /// Choose a menu item.
    pub fn activate(&self, win: u32, id: i32) {
        let Some((dest, path)) = self.map.lock().unwrap().get(&win).cloned() else { return };
        let conn = self.conn.clone();
        std::thread::spawn(move || {
            let args = (id, "clicked", Value::I32(0), 0u32);
            let _ = conn.call_method(Some(dest.as_str()), path.as_str(), Some(DBUSMENU), "Event", &args);
        });
    }
}

type Node = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn fetch(conn: &Connection, dest: &str, path: &str) -> zbus::Result<Vec<Item>> {
    let args = (0i32, -1i32, Vec::<&str>::new());
    let reply = conn.call_method(Some(dest), path, Some(DBUSMENU), "GetLayout", &args)?;
    let (_revision, (_id, _props, children)): (u32, Node) = reply.body().deserialize()?;
    Ok(children.iter().filter_map(|c| item(c)).collect())
}

fn inner<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(b) => inner(b),
        other => other,
    }
}

/// Decode one `(ia{sv}av)` menu node; separators and hidden items are dropped.
fn item(v: &Value<'_>) -> Option<Item> {
    let Value::Structure(s) = inner(v) else { return None };
    let [id, props, children] = s.fields() else { return None };
    let (Value::I32(id), Value::Dict(props), Value::Array(children)) = (inner(id), inner(props), inner(children))
    else {
        return None;
    };
    let mut it = Item { id: *id, label: String::new(), enabled: true, children: Vec::new() };
    for (k, v) in props.iter() {
        match (inner(k), inner(v)) {
            (Value::Str(k), Value::Str(v)) if k.as_str() == "label" => it.label = strip_mnemonic(v.as_str()),
            (Value::Str(k), Value::Str(v)) if k.as_str() == "type" && v.as_str() == "separator" => return None,
            (Value::Str(k), Value::Bool(v)) if k.as_str() == "enabled" => it.enabled = *v,
            (Value::Str(k), Value::Bool(false)) if k.as_str() == "visible" => return None,
            _ => {}
        }
    }
    it.children = children.iter().filter_map(item).collect();
    (!it.label.is_empty()).then_some(it)
}

/// `_File` -> `File`, `Save __As` -> `Save _As`.
fn strip_mnemonic(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push(chars.next().unwrap());
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn mnemonics() {
        assert_eq!(super::strip_mnemonic("_File"), "File");
        assert_eq!(super::strip_mnemonic("Save __As…"), "Save _As…");
    }
}
