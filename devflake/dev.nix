{ pkgs, lib, config, inputs, ... }:

{
  cachix.enable = false;

  languages.rust = {
    enable = true;
    channel = "stable";
    # Keep in step with rust-toolchain.toml and the updater's Containerfile.
    version = "1.100.0";
    components = [ "rustc" "cargo" "clippy" "rustfmt" "rust-analyzer" "rust-src" ];
  };

  languages.javascript = {
    enable = true;
    # Not nodejs-slim: the web side needs npm.
    package = pkgs.nodejs_24;
  };

  packages = with pkgs; [
    git
    zstd
    podman
    ripgrep
  ];
}
