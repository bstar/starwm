# STAR/Kit

A dependency-free Rust library for native Playtronics controls. The host owns the
window and application state. STAR/Kit draws in logical pixels and returns
semantic nodes with stable row and option indices for the current model.

```rust
use starkit::{Button, Column, Dropdown, Panel, Slider, Toggle};

#[derive(Debug)]
enum Message { Astronomy, Tahiti, Opacity, ShadowsOff, ShadowsOn, Reset }

let panel = Panel::<Message>::new().title("Appearance").content(
    Column::new()
        .push(Dropdown::new("Theme", [
            ("Astronomy", Message::Astronomy),
            ("Tahiti", Message::Tahiti),
        ]).selected(0))
        .push(Slider::new("Border opacity", 0..=100, 40, Message::Opacity).suffix("%"))
        .push(Toggle::new("Drop shadows", false, Message::ShadowsOff, Message::ShadowsOn))
        .push(Button::new("Reset view", Message::Reset))
);
assert_eq!(panel.content.rows.len(), 4);
```

For different button actions and choice payloads use `Panel<Action, Value>`.
A row may include secondary actions, for example a mute button beside a volume
slider. Disabled rows retain their label and value and have no input target.

## Host integration

1. Implement `Canvas` with your text metrics, shapes and chevron. Scale at the
   rendering boundary. Clip the canvas to the viewport before painting.
   STAR/WM implements the trait for `Cv` in `desk/src/draw.rs`.
2. Call `panel.paint(canvas, theme, viewport, scroll, interaction)` when input,
   geometry or values change. Scroll is signed, allowing custom content above
   the first row. A positive offset moves content upward.
3. Keep the returned `Frame` until the next paint. Use `hit` for pointer
   events and `advance` for keyboard focus. Use `Target::Open` to set
   `Interaction::popup`, then repaint. The picker captures input until dismissed.
4. Resolve `Target::Select(i, j)` via `panel.content.rows[i].options[j].1`,
   and button actions via `buttons[j].1`. A slider returns a track and a
   bounded integer value. Apply changes in the application, then rebuild
   affected rows. Drop old targets when replacing rows.
5. `Frame::nodes` exposes visible labels, roles, values, bounds and actions
   for host accessibility adapters. There is no built-in platform screen
   reader bridge yet.

See `desk/src/bin/starwm-settings` for the Wayland host. Run
`cargo test --locked -p starkit` from the workspace to test the API.
