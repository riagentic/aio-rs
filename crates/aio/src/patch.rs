//! Re-exported from the aio-rs-json battery crate.
#[allow(deprecated)]
pub use aio_json::patch::{APPEND_MIN, Op, Step, apply, diff, digest, js_digest, js_number, said};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use aio_json::patch::{diff_whole, json_len};
