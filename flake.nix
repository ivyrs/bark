{
  description = "bark";
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    # gpui needs a newer rustc than nixpkgs ships yet.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    git-hooks = {
      url = "github:cachix/git-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };
  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      git-hooks,
      ...
    }:
    let
      lib = nixpkgs.lib;
      systems = builtins.filter (system: (lib.systems.elaborate system).isLinux) lib.systems.flakeExposed;
      forAllSystems = lib.genAttrs systems;

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };

      # GPUI loads these with dlopen at runtime.
      runtimeLibs =
        pkgs: with pkgs; [
          wayland
          libxkbcommon
          vulkan-loader
        ];

      # Bark built with the given cargo features (plugins).
      barkFor =
        system: features:
        let
          pkgs = pkgsFor system;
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
            patchelf --add-rpath ${lib.makeLibraryPath (runtimeLibs pkgs)} $out/bin/bark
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

      devShells = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          rust = pkgs.rust-bin.stable.latest.default.override {
            extensions = [
              "clippy"
              "rustfmt"
              "rust-analyzer"
              "rust-src"
            ];
          };
          hooks = git-hooks.lib.${system}.run {
            src = ./.;
            hooks = {
              clippy = {
                enable = true;
                packageOverrides = {
                  cargo = rust;
                  clippy = rust;
                };
              };
              rustfmt = {
                enable = true;
                packageOverrides = {
                  cargo = rust;
                  rustfmt = rust;
                };
              };
            };
          };
        in
        {
          default = pkgs.mkShell {
            packages = [
              rust
            ]
            ++ hooks.enabledPackages
            ++ (with pkgs; [
              pkg-config
              fontconfig
              freetype
              bacon
              cargo-nextest
              watchexec
              just
              nixfmt
            ])
            ++ runtimeLibs pkgs;

            LD_LIBRARY_PATH = lib.makeLibraryPath (runtimeLibs pkgs);
            # The clock and calendar tests read named time zones.
            TZDIR = "${pkgs.tzdata}/share/zoneinfo";

            # Installs the clippy and rustfmt pre-commit hooks.
            shellHook = hooks.shellHook;
          };
        }
      );
    };
}
