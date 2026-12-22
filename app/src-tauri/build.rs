use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icons"); // embedded in the exe, tauri_build does not watch them
    // Build the Linux agent (cross-compiled with rust-lld, see agent/.cargo/config.toml) and embed it.
    let agent = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../agent");
    println!("cargo:rerun-if-changed={}", agent.join("src").display());
    println!("cargo:rerun-if-changed={}", agent.join("Cargo.toml").display());
    let status = Command::new(std::env::var("CARGO").unwrap_or("cargo".into()))
        .current_dir(&agent)
        .args(["build", "--release", "--target", "x86_64-unknown-linux-musl"])
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("cargo for agent");
    assert!(status.success(), "devres-agent build failed (rustup target add x86_64-unknown-linux-musl ?)");
    let bin = agent.join("target/x86_64-unknown-linux-musl/release/devres-agent");
    println!("cargo:rustc-env=DEVRES_AGENT_BIN={}", bin.canonicalize().unwrap().display());
    tauri_build::build()
}
