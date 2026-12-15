# minibricks

A lightweight, self-hosted Databricks. One Rust binary stores Delta Lake tables, runs SQL over them with DataFusion, runs scheduled SQL jobs and serves a web UI. It should stay small and cheap to run.

## Commands

Tools come from devenv (`devenv shell`). The Rust nightly is pinned in `rust-toolchain.toml`.

```sh
cargo build
cargo test --locked
cargo test -p minibricks-ui --locked
cargo clippy --all-targets --locked -- -D warnings
cargo clippy -p minibricks-ui --target wasm32-unknown-unknown --locked -- -D warnings
cargo fmt
shellcheck install.sh demo/seed.sh
cargo run -- serve
```

CI runs fmt, shellcheck, both clippy commands and both test commands with warnings as errors, so run them all before pushing.

## Layout

- `src/main.rs`: the CLI (`sql`, `serve`, `token`, `job`).
- `src/engine.rs`: DataFusion and Delta Lake. `src/catalog.rs`: catalogs, schemas and tables in SQLite.
- `src/server.rs`: the HTTP API. `src/tokens.rs`: API tokens. `src/jobs.rs`: jobs and the scheduler.
- `ui/`: the web UI, a Leptos app. `build.rs` compiles it to WebAssembly and `src/ui.rs` serves it from inside the binary.
- `tests/`: integration tests, one file per feature.
- `demo/`: the per-PR demo of the web UI on Cloudflare, with sample data.

## Code

- No AI slop. Every line should earn its place. Leave out anything the code doesn't need.
- Write a comment only when it explains a why the code can't show, and keep it to a line or two. Never restate what the code does.
- Match the code around you in naming, error handling and tests.

## Tooling

- Declare tools in `devenv.nix`, and only tools that have to be installed for the build or the workflow.
- Format all Nix with alejandra. Never nixfmt.

## Writing

Run every README, doc, commit message and PR description through the humanizer skill from [kidskoding/dotagents](https://github.com/kidskoding/dotagents). It should read like a person wrote it.

## UI

UI work uses the design skills from kidskoding/dotagents:

- **impeccable:** the UI is a tool people work in, so follow its Operate mode. Read `reference/craft-floor.md` before any UI edit and `reference/polish.md` before calling it done.
- **apple-design:** for type and motion. Transitions are quick and can be interrupted, and reduced motion is respected.
- **design-taste-frontend:** for its system rules: one button style, one radius scale, equal edges, visible focus and 44px tap targets on phones. Its rules for marketing pages (heroes, photos, effects) don't apply here.

On top of those:

- Type, spacing and color come from the shared tokens in `ui/app.css`. Color stays restrained and carries meaning.
- No gradients, emoji, glass, card grids, eyebrow labels or filler copy.
- Every view handles loading, empty, error and disabled states, and works from the keyboard.
- Before merging a UI change, open the demo link the demo workflow posts on the PR (see `demo/README.md`), look at it at desktop and phone widths, and put the screenshots in the PR.

## Pull requests

- Never push to master. Every change goes through a PR from its own branch.
- Keep each PR small and focused, with a short plain summary of what changed and why.
- Stack PRs when one builds on another. Merge from the bottom up and point the next one at master.
- Open a PR as a draft while working on it. When it's done, mark it ready, review it, and merge once CI is green and review comments are dealt with. Then delete the branch.
- Commits follow Conventional Commits.
