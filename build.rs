//! Builds the web UI in `ui/` to WebAssembly and generates its JavaScript
//! bindings into `OUT_DIR/ui`, where `src/ui.rs` embeds them in the binary.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let release = env::var("PROFILE").unwrap() == "release";

    for path in ["ui/src", "ui/Cargo.toml", "Cargo.lock"] {
        println!("cargo::rerun-if-changed={path}");
    }

    // A separate target directory, because the outer cargo holds a lock on
    // this one for as long as this script runs.
    let target_dir = root.join("target").join("ui");
    let mut cargo = Command::new(env::var_os("CARGO").unwrap());
    cargo
        .args(["build", "--package", "minibricks-ui"])
        .args(["--target", "wasm32-unknown-unknown"])
        .arg("--target-dir")
        .arg(&target_dir)
        .current_dir(&root)
        // These describe the outer build. Under `cargo clippy` the wrapper
        // would lint the UI here too, where its output is hidden.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CARGO_TARGET_DIR");
    if release {
        cargo.arg("--release");
    }
    let status = cargo.status().expect("couldn't run cargo to build the UI");
    if !status.success() {
        panic!(
            "building the UI failed. If the wasm32-unknown-unknown target is missing, \
             rustup installs it from rust-toolchain.toml once you run `rustup toolchain install`."
        );
    }

    let wasm = target_dir
        .join("wasm32-unknown-unknown")
        .join(if release { "release" } else { "debug" })
        .join("minibricks-ui.wasm");
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(wasm)
        .web(true)
        .unwrap()
        .out_name("ui")
        .generate(out.join("ui"))
        .expect("couldn't generate the UI's JavaScript bindings");
}
