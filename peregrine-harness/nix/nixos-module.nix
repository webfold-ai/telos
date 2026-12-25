{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.peregrine;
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
      description = "Peregrine package to install system-wide.";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];
  };
}
