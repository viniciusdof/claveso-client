//! Rebuilds the crate when a translation file under `locales/` changes.

fn main() {
    println!("cargo:rerun-if-changed=locales");
}
