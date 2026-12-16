//! aio-rs: the core cells, store, log and door, with every battery crate
//! re-exported here unchanged so an app depends on `aio` alone.

pub use aio_core::*;
#[cfg(feature = "kit")]
pub use aio_kit::kit;
#[cfg(feature = "kit")]
pub use aio_kit::{field, lazy};

#[cfg(doctest)]
mod guide;
