//! TLS for sync, like aio's auto-TLS: re-exported from the aio-rs-net battery crate.
//!
//! The root, server and own-certificate functions install `aio-rs`'s private
//! folder and atomic-write helpers first; the rest is the crate's unchanged.

fn install() {
    aio_net::set_paths(crate::paths::private_dir, crate::paths::write_atomic);
}

pub use aio_net::tls::{Tls, client, interfaces, local_addrs, permitted, sans};

/// This machine's root in `dir` (made on first use; the key 0600).
pub fn root(dir: &std::path::Path) -> std::io::Result<(String, rcgen::KeyPair)> {
    install();
    aio_net::tls::root(dir)
}

/// A server config for app `id`: a fresh leaf, signed by the root in `dir`.
pub fn server(dir: &std::path::Path, id: &str) -> std::io::Result<Tls> {
    install();
    aio_net::tls::server(dir, id)
}

/// The operator's own certificate and key (`[server] cert` and `key`).
pub fn own(cert: &std::path::Path, key: &std::path::Path) -> std::io::Result<Tls> {
    install();
    aio_net::tls::own(cert, key)
}
