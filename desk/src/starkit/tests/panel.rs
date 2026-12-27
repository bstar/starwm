use starkit::*;
use std::time::Duration;

#[derive(Default)]
struct Recording {
    shapes: Vec<(Rect, u32)>,
    labels: Vec<String>,
}
impl Canvas for Recording {
    fn width(&self, s: &str, _: f32) -> i32 {
        s.len() as i32 * 7
    }
    fn text(&mut self, _: Rect, s: &str, _: f32, _: u32, _: bool) {
        self.labels.push(s.to_owned())
    }
    fn shape(&mut self, r: Rect, _: f32, fill: u32, _: Option<u32>) {
        self.shapes.push((r, fill))
    }
    fn chevron(&mut self, _: i32, _: i32, _: u32) {}
}
fn panel() -> Panel<u8> {
    Panel::new().title("Appearance").content(
        Column::new()
            .push(Dropdown::new("Theme", [("Astronomy", 1), ("Tahiti", 2)]).selected(0))
            .push(Slider::new("Border opacity", 0..=100, 40, 3).suffix("%"))
            .push(Toggle::new("Shadows", false, 4, 5))
            .push(Row::new("Future", "Unavailable").disabled())
            .push(Button::new("Close", 6)),
    )
}
#[test]
fn shared_render_and_hit_geometry() {
    let mut c = Recording::default();
    let panel = panel();
    let f = panel.paint(
        &mut c,
        Theme::Astronomy,
        [0, 0, 500, 500],
        0,
        Interaction::default(),
    );
    assert_eq!(f.height, 48 + 5 * ROW_HEIGHT);
    assert_eq!(f.nodes[0].value, "Astronomy");
    assert_eq!(f.nodes[1].value, "40%");
    assert_eq!(f.nodes[2].role, Role::Switch);
    assert_eq!(f.nodes[2].target, Some(Target::Select(2, 1)));
    assert_eq!(f.nodes[3].target, None);
    for n in &f.nodes {
        let [x, y, w, h] = n.rect;
        assert_eq!(f.hit(x + w / 2, y + h / 2), n.target);
        assert!(!contains(n.rect, x + w, y));
    }
    let last = f.advance(None, true);
    assert_eq!(last, Some(Target::Button(4, 0)));
    assert_eq!(f.advance(last, false), Some(Target::Open(0)));
    assert_eq!(f.advance(last, true), Some(Target::Select(2, 1)));
}
#[test]
fn dropdown_captures_input_and_fits_above_bottom() {
    let f = panel().paint(
        &mut Recording::default(),
        Theme::Tahiti,
        [0, 48, 401, 140],
        0,
        Interaction {
            popup: Some(0),
            ..Default::default()
        },
    );
    assert_eq!(f.nodes.len(), 2);
    assert_eq!(f.nodes[1].target, Some(Target::Select(0, 1)));
    assert!(f
        .nodes
        .iter()
        .all(|n| n.rect[1] >= 48 && n.rect[1] + n.rect[3] <= 188));
    assert_eq!(f.hit(4, 52), None);
}
#[test]
fn slider_clamps_without_overflow() {
    let v = Slider::new("Balance", -100..=100, 102, ());
    assert_eq!(v.value, 100);
    assert_eq!(v.value_at(70, [20, 0, 100, 4]), 0);
    assert_eq!(v.value_at(-4, [20, 0, 100, 4]), -100);
    assert_eq!(v.step(i32::MAX), 100);
    assert_eq!(Slider::new("Fixed", 4..=4, 0, ()).fraction(), 0.);
}
#[test]
fn only_visible_rows_render() {
    let mut p = Panel::<usize>::new();
    for i in 0..10000 {
        p.content.rows.push(Button::new(i.to_string(), i).into())
    }
    let mut c = Recording::default();
    let f = p.paint(
        &mut c,
        Theme::Astronomy,
        [0, 50, 400, 102],
        5000 * ROW_HEIGHT,
        Interaction::default(),
    );
    assert_eq!(c.labels, ["5000", "5001"]);
    assert_eq!(f.hit(364, 72), Some(Target::Button(5000, 0)));
}
#[test]
fn themes_and_reduced_motion() {
    assert_ne!(Theme::Tahiti.ink().fg, Theme::Astronomy.ink().fg);
    let d = Duration::from_millis(160);
    assert_eq!(ease(d / 2, d, false), 0.5);
    assert_eq!(ease(Duration::ZERO, d, true), 1.);
    assert_eq!(ease(d, d, false), 1.);
}
#[test]
fn keyboard_reveals_clipped_rows_and_skips_previews() {
    let panel = panel();
    let t = panel.advance(Some(Target::Select(2, 1)), false).unwrap();
    assert_eq!(t, Target::Button(4, 0));
    assert_eq!(reveal(t.row(), 100, [0, 48, 300, 200]), 107);
    assert_eq!(reveal(0, 20, [0, 48, 300, 200]), -28);
    assert_eq!(reveal(1, 48, [0, 48, 300, 200]), 0);
}
