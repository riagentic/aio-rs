//! aio-rs: the core cells, store, log and door, with every battery crate
//! re-exported here unchanged so an app depends on `aio` alone.

pub use aio_core::*;
#[cfg(feature = "kit")]
pub use aio_kit::kit;
#[cfg(all(feature = "kit", not(target_arch = "wasm32")))]
pub use aio_kit::page;
#[cfg(feature = "kit")]
pub use aio_kit::{field, lazy};
#[cfg(all(feature = "testing", not(target_arch = "wasm32")))]
pub mod testing {
    pub use aio_testing::*;
}

#[cfg(doctest)]
mod guide;
