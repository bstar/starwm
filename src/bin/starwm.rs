//! The program: all of it is in the library, which the desktops `starwm
//! wayland` draws itself are loaded against while it runs.

fn main() -> std::process::ExitCode {
    starwm::main()
}
