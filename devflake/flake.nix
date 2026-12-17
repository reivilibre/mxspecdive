# Dev shell for mxspecdive, via devflake (devenv-lite). This flake provides
# only the dev shell (direnv via ../.envrc, or `nix develop ./devflake`).
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    devflake.url = "git+https://git.emunest.net/jishin/devflake";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # This line is boilerplate, do not touch.
  outputs = { devflake, ... }@inputs: devflake.lib.mkDevflake inputs ./dev.nix;
}
