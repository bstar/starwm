//! The graphics stack STAR/WM's X server and programs use is the host's.
//!
//! A shell inside a Nix development environment (STAR/FLUX's own runtime is
//! one) points Mesa, EGL, Vulkan and the dynamic linker at libraries in
//! `/nix/store`. Started from there, `starwm nested` handed that to Xwayland,
//! whose glamor then could not load a GBM backend that matches them: the
//! display came up without DRI3, and every Vulkan program on it (DXVK under
//! Proton, so most games) drew to a black window. On a host that is not
//! NixOS those paths are never the system's, so they are dropped at startup,
//! before Xwayland or anything on the desktop is started.
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

/// Variables that choose graphics drivers. A value naming the Nix store is
/// dropped whole.
const DRIVERS: &[&str] = &[
    "LIBGL_DRIVERS_PATH",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "__EGL_VENDOR_LIBRARY_DIRS",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_ADD_DRIVER_FILES",
    "GBM_BACKENDS_PATH",
    "LIBVA_DRIVERS_PATH",
];

const STORE: &[u8] = b"/nix/store/";

fn in_store(value: &OsStr) -> bool {
    value.as_bytes().windows(STORE.len()).any(|w| w == STORE)
}

/// What to change in `vars`: `None` removes a variable. Nothing for a
/// NixOS host, whose drivers can live in the store.
pub fn changes(nixos: bool, vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(OsString, Option<OsString>)> {
    if nixos {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (key, value) in vars {
        if DRIVERS.iter().any(|d| key == OsStr::new(d)) {
            if in_store(&value) {
                out.push((key, None));
            }
        } else if key == "LD_LIBRARY_PATH" {
            let kept: Vec<&[u8]> = value.as_bytes().split(|b| *b == b':').filter(|e| !e.is_empty() && !in_store(OsStr::from_bytes(e))).collect();
            if kept.len() != value.as_bytes().split(|b| *b == b':').filter(|e| !e.is_empty()).count() {
                out.push((key, (!kept.is_empty()).then(|| OsString::from_vec(kept.join(&b':')))));
            }
        }
    }
    out
}

/// Drop Nix graphics paths from this process's environment. Call first in
/// `main`, while there is one thread.
pub fn scrub() {
    for (key, value) in changes(Path::new("/etc/NIXOS").exists(), std::env::vars_os()) {
        match value {
            Some(v) => std::env::set_var(&key, v),
            None => std::env::remove_var(&key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(nixos: bool, vars: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
        changes(nixos, vars.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))))
            .into_iter()
            .map(|(k, v)| (k.into_string().unwrap(), v.map(|v| v.into_string().unwrap())))
            .collect()
    }

    #[test]
    fn store_drivers_are_dropped_and_host_ones_kept() {
        let got = run(
            false,
            &[
                ("LIBGL_DRIVERS_PATH", "/nix/store/abc-mesa-26.2.2/lib/dri"),
                ("VK_DRIVER_FILES", "/usr/share/vulkan/icd.d/radeon_icd.x86_64.json"),
                ("__EGL_VENDOR_LIBRARY_FILENAMES", "/nix/store/abc-mesa/share/glvnd/egl_vendor.d/50_mesa.json"),
                ("PATH", "/nix/store/abc-cargo/bin:/usr/bin"),
            ],
        );
        assert_eq!(got, vec![("LIBGL_DRIVERS_PATH".into(), None), ("__EGL_VENDOR_LIBRARY_FILENAMES".into(), None)]);
    }

    #[test]
    fn library_path_keeps_only_host_entries() {
        assert_eq!(
            run(false, &[("LD_LIBRARY_PATH", "/nix/store/a/lib:/opt/x/lib:/nix/store/b/lib")]),
            vec![("LD_LIBRARY_PATH".into(), Some("/opt/x/lib".into()))]
        );
        assert_eq!(run(false, &[("LD_LIBRARY_PATH", "/nix/store/a/lib")]), vec![("LD_LIBRARY_PATH".into(), None)]);
        assert!(run(false, &[("LD_LIBRARY_PATH", "/opt/x/lib")]).is_empty());
    }

    #[test]
    fn nixos_is_left_alone() {
        assert!(run(true, &[("LIBGL_DRIVERS_PATH", "/nix/store/abc-mesa/lib/dri")]).is_empty());
    }
}
