# minibricks

Databricks but lightweight, self-hosted, and free.

minibricks is early and doesn't do anything useful yet. The goal for v1 is a single Rust binary that stores Delta Lake tables, runs SQL over them, runs scheduled jobs, and has a web UI, all on a laptop or a small server.

## Development

The Rust toolchain is pinned to a nightly in `rust-toolchain.toml`.

With [devenv](https://devenv.sh), run:

```sh
devenv shell
```

That gives you the pinned nightly with rust-analyzer, the cargo tools listed in `devenv.nix`, and git hooks that run rustfmt, clippy and nixfmt before each commit.

Without devenv, rustup reads `rust-toolchain.toml` and installs the same nightly the first time you run cargo:

```sh
cargo build
cargo test
```

## License

[MIT](LICENSE)
