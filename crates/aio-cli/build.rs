// aio-rs's own Cargo.lock, which `ax create` seeds a new app's with: the
// versions this release was built and its prebuilt libraries were made
// with (`src/prebuilt.rs`). The workspace's in a checkout, the crate's own
// when packaged; none: no seed.
fn main() {
    let dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let lock = [dir.join("Cargo.lock"), dir.join("../../Cargo.lock")].into_iter().find(|p| p.is_file());
    if let Some(p) = &lock {
        println!("cargo::rerun-if-changed={}", p.display());
    }
    let text = lock.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    std::fs::write(out.join("seed.lock"), text).expect("OUT_DIR is writable");
}
