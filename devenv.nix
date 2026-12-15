{pkgs, ...}: {
  languages.rust = {
    enable = true;
    toolchainFile = ./rust-toolchain.toml;
  };

  packages = with pkgs; [
    alejandra

    bacon
    cargo-cache
    cargo-chef
    cargo-flamegraph
    cargo-generate
    cargo-info
    cargo-lambda
    cargo-seek
    irust
    rusty-man
    trunk
    wasm-pack
  ];

  git-hooks.hooks = {
    alejandra.enable = true; 
    clippy = {
      enable = true;
      settings.denyWarnings = true;
    };
    rustfmt.enable = true;
    shellcheck.enable = true;
  };
}
