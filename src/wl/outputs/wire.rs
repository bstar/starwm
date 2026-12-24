// Exercise the events seen by an already-bound client without a display socket.
use super::*;

struct Server(CompositorState);
impl CompositorHandler for Server {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.0
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor
    }
    fn commit(&mut self, _: &WlSurface) {}
}
impl OutputHandler for Server {}
delegate_compositor!(Server);
delegate_output!(Server);

#[derive(Default)]
struct Probe(Vec<(i32, i32, houtput::Mode)>);

impl Dispatch<wl_registry::WlRegistry, ()> for Probe {
    fn event(
        _: &mut Self,
        reg: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "wl_output" {
                reg.bind::<houtput::WlOutput, _, _>(name, version.min(4), qh, ());
            }
        }
    }
}

impl Dispatch<houtput::WlOutput, ()> for Probe {
    fn event(
        p: &mut Self,
        _: &houtput::WlOutput,
        event: houtput::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let houtput::Event::Mode {
            flags: WEnum::Value(flags),
            width,
            height,
            ..
        } = event
        {
            p.0.push((width, height, flags));
        }
    }
}

#[test]
#[ignore = "requires Unix socket sends, exercised by tests/nix-check.sh"]
fn nested_resize_live_output_modes() {
    let mut display = Display::<Server>::new().unwrap();
    let mut dh = display.handle();
    let mut server = Server(CompositorState::new::<Server>(&dh));
    let output = Output::new(
        "STAR-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "STAR".into(),
            model: "WM".into(),
        },
    );
    output.create_global::<Server>(&dh);
    let mut screen = Monitor {
        name: output.name(),
        rect: (0, 0, 1920, 1080),
        refresh: 60000,
        scale: 1.,
    };
    publish_mode(&output, &screen);
    let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
    let client = dh.insert_client(a, Arc::new(ClientState::default())).unwrap();
    let conn = Connection::from_socket(b).unwrap();
    let mut queue = conn.new_event_queue::<Probe>();
    conn.display().get_registry(&queue.handle(), ());
    let mut probe = Probe::default();
    let mut pump = || {
        conn.flush().unwrap();
        display.dispatch_clients(&mut server).unwrap();
        dh.backend_handle().flush(Some(client.id())).unwrap();
        queue.prepare_read().unwrap().read().unwrap();
        queue.dispatch_pending(&mut probe).unwrap();
    };
    pump(); // registry
    pump(); // initial bind
    let sizes = [(800, 600), (1278, 720), (320, 240), (1920, 1080)];
    for (w, h) in sizes {
        screen.rect = (0, 0, w, h);
        publish_mode(&output, &screen);
    }
    pump();
    let flags = houtput::Mode::Current | houtput::Mode::Preferred;
    assert_eq!(
        probe.0,
        std::iter::once((1920, 1080))
            .chain(sizes)
            .map(|(w, h)| (w, h, flags))
            .collect::<Vec<_>>()
    );
    assert_eq!(output.modes().len(), 1);
}
