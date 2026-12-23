// SPDX-License-Identifier: Zlib

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo::rustc-link-search={dir}/link");
    println!("cargo::rerun-if-changed=link");
}
