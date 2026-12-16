//! aio-rs: the core cells, store, log and door, with every battery crate
//! re-exported here unchanged so an app depends on `aio` alone.

pub use aio_core::*;

#[cfg(doctest)]
mod guide;
