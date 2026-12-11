{ packageFor }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib) mkEnableOption mkIf mkOption types;

  cfg = config.services.bark;
  toml = pkgs.formats.toml { };
  configSource = toml.generate "bark-config.toml" cfg.settings;
in
{
  options.services.bark = {
    enable = mkEnableOption "Bark, a bar and control centre for niri";

    package = mkOption {
      type = types.package;
      default = packageFor pkgs;
      defaultText = lib.literalMD "The Bark package from this flake for the host platform.";
      description = "The Bark package to install and run.";
    };

    settings = mkOption {
      type = types.nullOr toml.type;
      default = null;
      example = {
        bar.edge = "top";
      };
      description = ''
        Bark configuration written to {file}`$XDG_CONFIG_HOME/bark/config.toml`.
        Leave it `null` to keep editing that file by hand (and apply changes
        with `bark msg reload`).
      '';
    };
  };

  config = mkIf cfg.enable {
    assertions = [
      {
        assertion = pkgs.stdenv.hostPlatform.isLinux;
        message = "services.bark is only supported on Linux.";
      }
    ];

    home.packages = [ cfg.package ];

    xdg.configFile = mkIf (cfg.settings != null) {
      "bark/config.toml".source = configSource;
    };

    systemd.user.services.bark = {
      Unit = {
        Description = "Bark bar and control centre";
        PartOf = [ "graphical-session.target" ];
        After = [ "graphical-session.target" ];
      }
      // lib.optionalAttrs (cfg.settings != null) { X-Restart-Triggers = [ configSource ]; };

      Service = {
        ExecStart = lib.getExe cfg.package;
        Restart = "on-failure";
        RestartSec = 2;
      };

      Install.WantedBy = [ "graphical-session.target" ];
    };
  };
}
