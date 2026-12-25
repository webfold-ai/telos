{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.peregrine;
  yaml = pkgs.formats.yaml { };
  configFile = yaml.generate "peregrine-config.yml" cfg.settings;
in
{
  # `programs.omp` is the deprecated spelling of `programs.peregrine`.
  imports = [ (lib.mkAliasOptionModule [ "programs" "omp" ] [ "programs" "peregrine" ]) ];

  options.programs.peregrine = {
    enable = lib.mkEnableOption "Peregrine coding agent";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "inputs.peregrine.packages.${pkgs.stdenv.hostPlatform.system}.default";
      description = "Peregrine package to install.";
    };

    settings = lib.mkOption {
      type = lib.types.nullOr yaml.type;
      default = null;
      description = ''
        Settings written declaratively to {file}`~/.peregrine/agent/config.yml` (or `~/.omp/agent/config.yml` when only that legacy directory exists).
        On each `home-manager switch` the declared settings are copied into
        place as a writable regular file (not a read-only store symlink), so
        Peregrine can acquire its config lock and rewrite the file when persisting
        runtime changes (`/settings`, onboarding). Those runtime changes are
        overwritten by the declared values again on the next
        `home-manager switch`.
      '';
      example = {
        theme.dark = "titanium";
        startup.quiet = true;
      };
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    # Peregrine rewrites its config at runtime and acquires an advisory lock on it
    # first; on macOS the lock backend creates an flock sidecar next to the
    # target file. A `home.file` store symlink is read-only and lives under
    # /nix/store, so both the lock and the atomic rewrite fail with EACCES and
    # break every launch. Copy a writable regular file instead. The DAG entry
    # is written literally (rather than via `lib.hm.dag.entryAfter`) so the
    # home-manager-free module evaluation in `flake.nix` keeps working.
    home.activation.peregrineConfig = lib.mkIf (cfg.settings != null) {
      before = [ ];
      after = [ "writeBoundary" ];
      data = ''
        # Mirror Peregrine's config-root resolution: a legacy ~/.omp stays the
        # active root until ~/.peregrine exists, so never create ~/.peregrine
        # beside it (that would hide the existing settings and sessions).
        peregrineRoot="$HOME/.peregrine"
        if [ ! -e "$peregrineRoot" ] && [ -e "$HOME/.omp" ]; then
          peregrineRoot="$HOME/.omp"
        fi
        run mkdir -p "$peregrineRoot/agent"
        run install -m 600 ${configFile} "$peregrineRoot/agent/config.yml"
      '';
    };
  };
}
