// SPDX-License-Identifier: MIT OR Apache-2.0
// Detects whether logos-module-builder generated `generated/provider_gen.rs`.
// During Nix/Basecamp builds it always exists and enables the provider scaffold +
// `logos_module_install`. During local `cargo build` / `cargo test` without lidl-gen,
// the crate still compiles cleanly so unit tests and packaging checks work offline.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(has_provider_gen)");
    println!("cargo:rerun-if-changed=generated");
    println!("cargo:rerun-if-changed=generated/provider_gen.rs");
    let manifest_dir = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_owned()),
    );
    if manifest_dir
        .join("generated")
        .join("provider_gen.rs")
        .is_file()
    {
        println!("cargo:rustc-cfg=has_provider_gen");
    }
}
