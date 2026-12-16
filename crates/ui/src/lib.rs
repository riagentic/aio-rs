//! aio-rs ui: the view API (`ui`), routing and page scripts, built on air and
//! aio-rs core.

/// The core this battery builds on, for macro expansions (hidden).
#[doc(hidden)]
pub mod __core {
    pub use aio_core::{
        __theme_parts, Answer, Cell, CellData, Door, Handle, Result, Source, Status, Typed, call, head, serde_json, ui,
    };
    #[cfg(not(target_arch = "wasm32"))]
    pub use aio_core::{TimeAsk, Timeline};
}

#[cfg(feature = "kit")]
#[doc(hidden)]
pub mod __kit_redux;
#[cfg(feature = "kit")]
pub mod head;
#[cfg(any(not(target_arch = "wasm32"), feature = "web", feature = "kit"))]
pub mod held;
#[cfg(feature = "kit")]
pub mod i18n;
pub mod route;
// Page text made smaller as the app builds (`shrunk!`): tooling, not API.
#[doc(hidden)]
pub mod shrink;
pub mod ui;
pub mod web;
