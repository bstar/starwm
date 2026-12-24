let
  pkgs = import (import ./nixpkgs.nix) {
    system = "x86_64-linux";
    config = {};
    overlays = [];
  };
  inherit (pkgs) lib;
  tools = with pkgs; [
    bash coreutils findutils gnused gnugrep gawk diffutils gnumake
    stdenv.cc stdenv.cc.bintools pkg-config rustc cargo python3
    wayland-scanner sway-unwrapped foot grim wtype imagemagick dbus libnotify
  ];
  libs = with pkgs; [
    wayland wayland-protocols libxkbcommon libinput libdrm libgbm
    seatd systemdLibs libglvnd mesa
  ];
in pkgs.mkShell {
  packages = tools;
  buildInputs = libs;
  toolPath = lib.makeBinPath tools;
  pcPath = lib.makeSearchPath "lib/pkgconfig" (map lib.getDev libs);
  LD_LIBRARY_PATH = lib.makeLibraryPath libs;
  XKB_CONFIG_ROOT = "${pkgs.xkeyboard_config}/share/X11/xkb";
  __EGL_VENDOR_LIBRARY_FILENAMES = "${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json";
  FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
  shellHook = ''
    export toolPath PATH="$toolPath" SHELL="${pkgs.bash}/bin/bash"
    export CARGO_TARGET_DIR="$PWD/target/nix" CARGO_NET_OFFLINE=true
    export PYTHONDONTWRITEBYTECODE=1
  '';
}
