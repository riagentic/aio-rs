//! `cfg(server)`: the `server` feature, off in a browser build (wasm32),
//! so an app's library takes the feature for its native build alone.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(server)");
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32");
    if std::env::var_os("CARGO_FEATURE_SERVER").is_some() && !wasm {
        println!("cargo::rustc-cfg=server");
    }
}
