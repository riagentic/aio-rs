//! The HTTP gate: re-exported from the aio-rs-net battery crate.
pub(crate) use aio_net::gate::{bearer, name_of};
pub use aio_net::gate::{client, machine_name, navigation, proxied_https, proxy_warning, refusal, relayed};
