{
  description = "bark";
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    # gpui needs a newer rustc than nixpkgs ships yet; devenv uses this too.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };
  outputs = { self, nixpkgs, rust-overlay, ... }:
    let
      lib = nixpkgs.lib;
      systems = builtins.filter
        (system: (lib.systems.elaborate system).isLinux)
        lib.systems.flakeExposed;
      forAllSystems = lib.genAttrs systems;

      # Bark built with the given cargo features (plugins).
      barkFor =
        system: features:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ rust-overlay.overlays.default ];
          };
          rust = pkgs.rust-bin.stable.latest.minimal;
          rustPlatform = pkgs.makeRustPlatform {
            cargo = rust;
            rustc = rust;
          };
        in
        rustPlatform.buildRustPackage {
          pname = "bark";
          meta.mainProgram = "bark";
          version = "0.1.0";

          buildFeatures = features;

          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = with pkgs; [ pkg-config ];
          # The clock and calendar tests read named time zones.
          nativeCheckInputs = [ pkgs.tzdata ];
          preCheck = "export TZDIR=${pkgs.tzdata}/share/zoneinfo";
          buildInputs = with pkgs; [
            wayland
            libxkbcommon
            vulkan-loader
            fontconfig
            freetype
          ];

          # GPUI loads wayland, xkbcommon and vulkan with dlopen at runtime,
          # so they have to be on the binary's runpath.
          postFixup = ''
            patchelf --add-rpath ${
              lib.makeLibraryPath (
                with pkgs;
                [
                  wayland
                  libxkbcommon
                  vulkan-loader
                ]
              )
            } $out/bin/bark
          '';
        };
    in
    {
      homeManagerModules.default = import ./nix/home-manager.nix {
        packageFor = pkgs: features: barkFor pkgs.stdenv.hostPlatform.system features;
      };

      packages = forAllSystems (system: {
        default = barkFor system [ ];
      });
    };
}
