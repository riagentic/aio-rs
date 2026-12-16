//! LAN discovery: re-exported from the aio-rs-net battery crate.
//!
//! [`announce`] installs `aio-rs`'s background runtime first; the rest is the
//! crate's unchanged.

pub use aio_net::discovery::{
    Announce, Found, INFO_MAX, PORT, WAIT, browse, port, probe, probe_info, probe_lan, respond, set_info, targets,
};

/// Answer the LAN's probes with `app` (and the payload, [`set_info`]) for as
/// long as the [`Announce`] is kept.
pub fn announce(app: Found) -> std::io::Result<Announce> {
    aio_net::set_runtime(crate::rt().handle().clone());
    aio_net::discovery::announce(app)
}
