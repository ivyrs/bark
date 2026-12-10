{ pkgs, lib, ... }:

{
  languages.rust = {
    enable = true;
    channel = "stable";
    components = [
      "rustc"
      "cargo"
      "clippy"
      "rust-analyzer"
      "rustfmt"
    ];
  };

  packages = with pkgs; [
    pkg-config
    gcc

    # GPUI on Wayland
    wayland
    libxkbcommon
    vulkan-loader
    fontconfig
    freetype

    bacon
    cargo-nextest
    watchexec
    just

    nixfmt # for devenv formatting
  ];

  # GPUI loads wayland, xkbcommon and vulkan with dlopen at runtime.
  env.LD_LIBRARY_PATH = lib.makeLibraryPath (
    with pkgs;
    [
      wayland
      libxkbcommon
      vulkan-loader
    ]
  );

  git-hooks.hooks = {
    clippy.enable = true;
    rustfmt.enable = true;
  };

  scripts.watch.exec = ''
    bacon clippy
  '';
}
