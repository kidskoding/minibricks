{pkgs, ...}: {
  languages.rust = {
    enable = true;
    toolchainFile = ./rust-toolchain.toml;
  };

  packages = with pkgs; [
    bacon
    cargo-binstall
    cargo-cache
    cargo-chef
    cargo-flamegraph
    cargo-generate
    cargo-info
    cargo-lambda
    cargo-seek
    irust
    rusty-man
    # trunk
    wasm-pack
  ];

  git-hooks.hooks = {
    rustfmt.enable = true;
    clippy = {
      enable = true;
      settings.denyWarnings = true;
    };
    alejandra.enable = true;
    shellcheck.enable = true;
  };
}
