use std::{env, process::Command};

fn main() {
    for path in [
        "tools/package.json",
        "tools/package-lock.json",
        "tools/prepare-highlight.mjs",
        "build.rs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let status = Command::new("node")
        .arg("tools/prepare-highlight.mjs")
        .arg(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"))
        .status()
        .expect("Preparing Highlight.js requires Node.js and npm on PATH");
    assert!(status.success(), "Failed to prepare Highlight.js");
}
