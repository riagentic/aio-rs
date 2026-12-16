//! Network primitives kept apart from `aio-rs`'s store and runtime: the
//! security headers every answer carries, the HTTP gate (`gate`), and (with
//! `tls`) the local TLS root and certificate, LAN discovery and their runtime
//! support.
#[cfg(not(target_arch = "wasm32"))]
pub mod capabilities;
#[cfg(all(not(target_arch = "wasm32"), feature = "gate"))]
#[doc(hidden)]
pub mod doorstep;
#[cfg(all(not(target_arch = "wasm32"), feature = "gate"))]
pub mod gate;
#[cfg(all(not(target_arch = "wasm32"), feature = "gate"))]
pub mod http;
pub mod security;
#[cfg(all(not(target_arch = "wasm32"), feature = "gate"))]
pub mod side;

#[cfg(all(not(target_arch = "wasm32"), feature = "tls"))]
pub mod discovery;
#[cfg(all(not(target_arch = "wasm32"), any(feature = "tls", feature = "outbound")))]
mod hooks;
#[cfg(all(not(target_arch = "wasm32"), feature = "tls"))]
pub mod tls;

#[cfg(all(not(target_arch = "wasm32"), any(feature = "tls", feature = "outbound")))]
pub(crate) use hooks::runtime;
#[cfg(all(not(target_arch = "wasm32"), feature = "tls"))]
pub use hooks::set_paths;
#[cfg(all(not(target_arch = "wasm32"), any(feature = "tls", feature = "outbound")))]
pub use hooks::set_runtime;
#[cfg(all(not(target_arch = "wasm32"), feature = "tls"))]
pub(crate) use hooks::{private_dir, write_atomic};

#[cfg(all(not(target_arch = "wasm32"), feature = "tls"))]
fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b).expect("the OS random source");
    b
}

#[cfg(all(not(target_arch = "wasm32"), feature = "tls"))]
fn uuid_v4() -> uuid::Uuid {
    uuid::Builder::from_random_bytes(random()).into_uuid()
}
