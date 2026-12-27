# Native validator package. See docs/validator.md.
let
  pkgs = import (import ./nixpkgs.nix) {
    system = "x86_64-linux";
    config = {};
    overlays = [];
  };
  inherit (pkgs) lib;
  libs = with pkgs; [
    wayland libxkbcommon libinput libdrm libgbm seatd systemdLibs libglvnd
  ];
in pkgs.rustPlatform.buildRustPackage {
  pname = "starwm";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml ./Cargo.lock ./.cargo/config.toml ./build.rs
      ./src ./desk/Cargo.toml ./desk/src ./fonts
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  cargoBuildFlags = [ "--workspace" "--locked" ];
  # The Nix Cargo hook sets target rustflags, shadowing [build].rustflags.
  # Extend that target's flags so both dylibs and the binary share libstd.
  env.CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-Cprefer-dynamic";
  nativeBuildInputs = [ pkgs.pkg-config pkgs.patchelf ];
  buildInputs = libs;
  doCheck = false;
  installPhase = ''
    runHook preInstall
    cd target/${pkgs.stdenv.hostPlatform.rust.rustcTarget}/release
    mkdir -p "$out/bin"
    cp starwm libstarwm.so libstarwm_desk.so libstd-*.so "$out/bin/"

    cp starwm-settings "$out/bin/"
    cp -r ${./desk/src/bin/starwm-settings/art} "$out/bin/settings-art"
    ln -s starwm-settings "$out/bin/playtronics-settings"
    patchelf --force-rpath --set-rpath "$out/bin:$(patchelf --print-rpath "$out/bin/starwm-settings"):${lib.makeLibraryPath libs}" --add-needed "${pkgs.wayland}/lib/libwayland-client.so.0" "$out/bin/starwm-settings"
    for file in "$out/bin"/{starwm,libstarwm*.so}; do
      # Resolve the bundled libstd before rustc's own runtime directory.
      patchelf --set-rpath "$out/bin:$(patchelf --print-rpath "$file"):${lib.makeLibraryPath libs}" "$file"
    done
    runHook postInstall
  '';
  doInstallCheck = true;
  installCheckPhase = ''
    bash ${./tests/wayland-help.sh} "$out/bin/starwm"
    loader=$(patchelf --print-interpreter "$out/bin/starwm")
    for file in "$out/bin"/{starwm,libstarwm*.so}; do
      deps=$(env -i "$loader" --list "$file")
      grep -F "=> $out/bin/libstd-" <<< "$deps"
      if [[ $file != "$out/bin/libstarwm.so" ]]; then
        grep -F "=> $out/bin/libstarwm.so " <<< "$deps"
      fi
    done
  '';
}
