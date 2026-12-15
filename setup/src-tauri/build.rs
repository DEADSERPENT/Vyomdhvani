use std::{env, fs, path::PathBuf};

fn main() {
    // The payload is made by `python setup/pack_payload.py`. A development build without one still compiles
    // (the window opens and says there is nothing to install).
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("payload.bin");
    let src = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("payload.bin");
    println!("cargo:rerun-if-changed={}", src.display());
    if src.exists() {
        fs::copy(&src, &out).unwrap();
    } else {
        fs::write(&out, b"").unwrap();
    }
    tauri_build::build()
}
