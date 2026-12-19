//! A number for this build of the library. A desktop loaded into a running
//! `starwm wayland` reaches into what the library keeps, by the layout the
//! library had when the desktop was built: it may only be loaded into the
//! build it was made against.

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.lock");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("build_id.rs");
    std::fs::write(&out, format!("pub const BUILD: u64 = {now};\n")).unwrap();
    runtime_beside(&out);
}

/// The program and its libraries share Rust's standard library, and are
/// told to look for it where the compiler was: put a copy beside them,
/// where they look first, so that the compiler can go.
fn runtime_beside(out: &std::path::Path) {
    // OUT_DIR is `<profile>/build/<package>/out`.
    let Some(profile) = out.ancestors().nth(4) else { return };
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let Ok(said) = std::process::Command::new(rustc).args(["--print", "target-libdir"]).output() else { return };
    let dir = std::path::PathBuf::from(String::from_utf8_lossy(&said.stdout).trim());
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let n = name.to_string_lossy();
        if n.starts_with("libstd-") && n.ends_with(".so") && !profile.join(&name).exists() {
            let _ = std::fs::copy(e.path(), profile.join(&name));
        }
    }
}
