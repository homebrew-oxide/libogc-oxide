// SPDX-License-Identifier: Zlib

//! Lets programs find the linker scripts by name.

fn main() {
    println!("cargo::rerun-if-changed=link");
    println!(
        "cargo::rustc-link-search={}/link",
        env!("CARGO_MANIFEST_DIR")
    );
}
