//! It needs a few kilobytes of stack, not wasm-ld's megabyte.
fn main() {
    println!("cargo:rustc-link-arg=-zstack-size=16384");
    println!("cargo:rerun-if-changed=build.rs");
}
