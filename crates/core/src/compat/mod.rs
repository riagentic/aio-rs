//! Working with aio, the Deno-based framework, from an aio-rs app.
//!
//! Every native build has [`data`]: reading and writing a ported app's
//! `state.db` in aio's layout (`aio_kv`, `#[aio_cell]` slices, the home
//! claim; docs/migration/data.md) and [`scatter`], the safe one-time move
//! of an app's older layout into its home (`[home] moved`). Every build has
//! [`js`]: numbers written as JavaScript writes them. Feature `compat`
//! adds the rest: aio's protocol v3 on `/ws` for aio pages and tools, an
//! aio-rs app calling an aio app ([`AioLink`]; on this machine as itself,
//! proven: [`AioPeer`]), aio's lock record and local socket ([`local`]),
//! aio apps calling this one with their `peer()`, proven (aio's local socket
//! and `x-aio-peer` on `/ws`: [`local`]) and `#[on_aio]`. Without the feature a `/ws`
//! client must say `x-aio-wire: 2` (or `?wire=2`) and `#[on_aio]` is a
//! build error.
#[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
pub(crate) mod crdt;
#[cfg(not(target_arch = "wasm32"))]
pub mod data;
pub use aio_json::js;
#[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
mod peer;
#[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
pub use peer::AioPeer;
/// The header an aio app proves itself with on `/ws` (aio's `PEER_HEADER`).
#[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
pub(crate) const PEER_HEADER: &str = "x-aio-peer";
#[cfg(all(feature = "compat", not(target_arch = "wasm32")))]
pub mod local;
#[cfg(not(target_arch = "wasm32"))]
pub mod scatter;
#[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
pub(crate) mod wire;
#[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
pub use wire::AioLink;

/// `#[on_aio] fn m` names `m` here, so the hook builds only with the feature.
#[cfg(feature = "compat")]
#[doc(hidden)]
pub const fn on_aio(method: &'static str) -> &'static str {
    method
}
/// Without feature `compat`: `#[on_aio]` says what it needs as the app builds.
#[cfg(not(feature = "compat"))]
#[doc(hidden)]
pub const fn on_aio(_: &'static str) -> &'static str {
    panic!("#[on_aio] needs aio-rs's feature `compat`: aio-rs = {{ features = [\"compat\"] }}")
}
