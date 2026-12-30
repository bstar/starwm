//! The native settings app uses the same choices and mutations as the ribbon.
use super::*;
use serde_json::json;
use std::path::PathBuf;
use workspaces::Scope;

pub(super) const APP: &str = "org.playtronics.Settings";
pub(super) const POPUP: &str = "org.playtronics.SettingsMenu";

pub(super) fn binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("starwm-settings")))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| "starwm-settings".into())
}

pub(super) fn toggle(state: &mut State, layer: &HostId) -> bool {
    let Some(d) = desk!(state).as_mut() else {
        return false;
    };
    let Some(output) = d.panels.iter().position(|p| p.bar.id() == *layer) else {
        return false;
    };
    if d.scheme != settings::ID || starwm::config::port() {
        return false;
    }
    let program = binary();
    if !program.is_file() && !on_path("starwm-settings") {
        return false;
    }
    d.menu_open = false;
    d.dirty = true;
    for w in &state.windows {
        if w.shell.kept.contains_key("settings-popup") {
            w.toplevel.send_close();
            if state.monitor_for(w.toplevel.wl_surface()) == output {
                return true;
            }
        }
    }
    d.placement.settings_output = Some(state.screens[output].name.clone());
    state.desk_run(&format!(
        "'{}' --dropdown",
        program.to_string_lossy().replace('\'', "'\\''")
    ));
    true
}

type Choice = (&'static str, String, bool, Act);

fn choices(d: &Desk, ws: usize) -> Vec<Choice> {
    let t = &d.themes.rows[ws];
    use workspaces::Background::*;
    let mut options = d.saver.choices();
    for (name, kind) in [("Pattern", Pattern), ("Anagram", Anagram), ("Image", Image)] {
        options.push(("Background", name.into(), t.background == kind, Act::Background(kind)));
    }
    for (_, rows) in desk_menu(
        t.accent.as_deref().unwrap_or(&d.cfg.palette),
        t.cycle,
        t.border,
        t.variant,
        settings::ID,
        t.pattern,
        Some(t.color_pattern),
        t.picture.as_ref().map(|pic| pic.1),
    ) {
        for (label, checked, action) in rows {
            let group = match action {
                Act::Scheme(_) => "Desktop",
                Act::Palette(_) => "Accent",
                Act::Pattern(_) => "Desktop pattern",
                Act::BorderStyle(_) => "Border style",
                Act::BorderOpacity(_) => "Border opacity",
                Act::BorderColor(_) => "Border color",
                Act::BorderCycle(_) => "Rainbow cycle",
                Act::ChooseImage => "Wallpaper",
                Act::ImageMode(_) => "Image placement",
                Act::Variant(_) => "Theme",
                _ => continue,
            };
            let checked = match action {
                Act::Pattern(i) => i == t.pattern,
                Act::Scheme(i) => starwm::scheme::SCHEMES[i].id == t.scheme,
                _ => checked,
            };
            options.push((group, label, checked, action));
        }
    }
    for on in [false, true] {
        let label = if on { "On" } else { "Off" };
        options.push((
            "Color mode",
            label.into(),
            t.color_pattern == on,
            Act::PatternColor(Some(!on)),
        ));
        options.push((
            "Drop shadows",
            label.into(),
            t.drop_shadows == on,
            Act::DropShadows(on),
        ));
        options.push((
            "Expanded dock",
            label.into(),
            t.expanded_dock == on,
            Act::ExpandedDock(on),
        ));
        options.push((
            "Fireflies",
            label.into(),
            t.fireflies.enabled == on,
            Act::Glow(fireflies::Control::Toggle(on)),
        ));
    }
    for (i, (key, values)) in fireflies::OPTIONS.iter().enumerate() {
        for (n, value) in values.iter().enumerate() {
            options.push((
                key,
                (*value).into(),
                t.fireflies.values[i] == n as u8,
                Act::Glow(fireflies::Control::Pick(i, n as u8)),
            ));
        }
    }
    options.push((
        "Fireflies defaults",
        "Reset defaults".into(),
        false,
        Act::Glow(fireflies::Control::Reset),
    ));
    options
}

pub(super) fn command(state: &mut State, args: &[String]) -> Result<String, String> {
    let d = desk!(state).as_mut().ok_or("no desktop")?;
    if args == ["frames"] {
        return Ok(serde_json::Value::Array(d.panels.iter().zip(&state.screens).map(|(panel, screen)| {
            let stats = &panel.settings_frames;
            json!({"output": screen.name, "opening": stats.last[1], "closing": stats.last[0]})
        }).collect()).to_string());
    }
    if let [action, output] = args {
        if action == "refresh-anagram" {
            let i = state.screens.iter().position(|s| &s.name == output).ok_or("Unknown display")?;
            let words = d.fireflies.words.get_mut(i).filter(|w| !w.idle())
                .ok_or("Anagram is not active on this display")?;
            words.restart();
            d.dirty = true;
            return Ok(String::new());
        }
    }
    if let [action, pid] = args {
        if action != "closing" {
            return Err("Expected settings closing PID".into());
        }
        let pid = pid.parse::<i32>().map_err(|_| "Expected a client PID")?;
        // The native popup remains mapped until its final slide frame.
        for w in &mut state.windows {
            if w.shell.kept.contains_key("settings-popup")
                && w.toplevel
                    .wl_surface()
                    .client()
                    .and_then(|c| c.get_credentials(&state.dh).ok())
                    .is_some_and(|c| c.pid == pid)
            {
                w.shell
                    .kept
                    .insert("settings-closing".into(), "pending".into());
            }
        }
        d.dirty = true;
        return Ok(String::new());
    }
    if args == ["open"] {
        let bar = d.panels[state.active].bar.id();
        state.desk_act(Act::Menu, &bar);
        return Ok(String::new());
    }
    let options = choices(d, d.workspace);
    if args.is_empty() || args == ["all"] {
        let mut options = options;
        if !args.is_empty() {
            for i in 0..d.themes.rows.len() {
                for (item, other) in options.iter_mut().zip(choices(d, i)) {
                    item.2 &= other.2;
                }
            }
        }
        let mut groups = serde_json::Map::new();
        for (key, name, selected, _) in options {
            let values = groups.entry(key).or_insert_with(|| json!([]));
            values.as_array_mut().unwrap().push(json!([name, selected]));
        }
        let workspace = local(d.workspace) + 1;
        let output = state
            .windows
            .iter()
            .find(|w| w.shell.kept.contains_key("settings-popup"))
            .and_then(|w| d.views.output(w.shell.workspace))
            .unwrap_or(state.active);
        let joined = placement::settings_join(state, output);
        return Ok(json!({"groups":groups,"workspace":workspace,"screensaver_active":d.saver.active,"join_footer":joined}).to_string());
    }
    if args == ["panels"] {
        d.menu_output = state.active;
        panel_library::act(state, panel_library::Action::Open);
        return Ok(String::new());
    }
    let [scope, key, value] = args else {
        return Err("settings current|all GROUP VALUE".into());
    };
    let scope = match scope.as_str() {
        "current" => Scope::Current,
        "all" => Scope::All,
        _ => return Err("Unknown workspace scope".into()),
    };
    let act = options
        .into_iter()
        .find(|(group, name, _, _)| *group == key && name == value)
        .ok_or("Unknown setting or value")?
        .3;
    if let Act::Saver(change) = act {
        d.saver.apply(change)?;
        d.dirty = true;
        return Ok(String::new());
    }
    let layer = d.menu.id();
    let previous = (d.menu_scope, d.menu_kind, d.menu_open);
    d.menu_scope = scope;
    d.menu_kind = Act::Menu;
    d.menu_open = true;
    state.desk_act(act, &layer);
    if let Some(d) = desk!(state).as_mut() {
        (d.menu_scope, d.menu_kind, d.menu_open) = previous;
        d.dirty = true;
    }
    Ok(String::new())
}

// Count distinct compositor updates. These are not scanout timestamps.
#[derive(Default)]
pub(super) struct FrameStats {
    start: Option<(Instant, u32, bool)>,
    last: [serde_json::Value; 2],
}

impl FrameStats {
    pub(super) fn record(
        &mut self,
        now: Instant,
        before: f32,
        after: f32,
        opening: bool,
        moving: bool,
    ) {
        if self
            .start
            .is_some_and(|(_, _, direction)| direction != opening)
        {
            self.start = None;
        }
        if moving || self.start.is_some() {
            let (start, count, _) = self.start.get_or_insert((now, 0, opening));
            *count += u32::from(before != after);
            if !moving {
                let elapsed = now.duration_since(*start).as_secs_f64();
                self.last[opening as usize] = json!({
                    "updates": *count, "ms": (elapsed * 1000.).round(),
                    "updates_per_second": (*count as f64 / elapsed.max(0.001)).round()
                });
                self.start = None;
            }
        }
    }
}

// Cache just the non-background ink to avoid rasterizing text and widgets
// on every frame. The ribbon and border are stationary anchors.
pub(super) struct BarInk {
    canvas: Cv,
    ink: Vec<(usize, u32)>,
    base: u32,
    amount: Option<u32>,
}
impl BarInk {
    pub(super) fn new(canvas: Cv, base: u32) -> Self {
        let left = (40. * canvas.s).round() as usize;
        let end = (canvas.h - canvas.hair()).max(0) as usize * canvas.w as usize;
        let ink = canvas.px[..end]
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, c)| *c != base && i % canvas.w as usize >= left)
            .collect();
        Self {
            canvas,
            ink,
            base,
            amount: None,
        }
    }
    pub(super) fn update(&mut self, amount: u32) -> Option<&Cv> {
        if self.amount == Some(amount) {
            return None;
        }
        self.amount = Some(amount);
        for &(i, color) in &self.ink {
            let mix = |mask: u32| {
                (((color & mask) * (256 - amount) + (self.base & mask) * amount) >> 8) & mask
            };
            self.canvas.px[i] = 0xff000000u32 | mix(0xff00ff) | mix(0xff00);
        }
        Some(&self.canvas)
    }
}

#[test]
fn bar_ink_restores_exact_pixels_without_dimming_the_ribbon_or_rule() {
    let mut cv = Cv::new(80, 36, 1.);
    cv.px.fill(0xffffffff);
    let mut ink = BarInk::new(cv, 0xff000000);
    let dim = ink.update(77).unwrap();
    assert_eq!(dim.px[15], 0xffffffff);
    assert_eq!(dim.px[45], 0xffb2b2b2);
    assert_eq!(dim.px[35 * 80 + 45], 0xffffffff);
    assert!(ink.update(77).is_none());
    assert_eq!(ink.update(0).unwrap().px[45], 0xffffffff);
}
