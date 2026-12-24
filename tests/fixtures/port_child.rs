// Compile directly with the development shell's rustc. No Wayland connection.
type Res<T> = Result<T, String>;
mod config {
    pub fn port() -> bool { true }
    pub fn config_home() -> std::path::PathBuf {
        std::env::var_os("XDG_CONFIG_HOME").unwrap().into()
    }
}
#[path = "../../src/wl/child.rs"]
mod child;

fn main() -> Res<()> {
    let command = std::env::args().skip(1).collect::<Vec<_>>();
    if let Some(mut child) = child::initial_child(&command, "wayland-7")? {
        assert!(child.wait().unwrap().success());
    }
    Ok(())
}
