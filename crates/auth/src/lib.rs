//! Password hashes, TOTP second factors, the account store, login-door
//! budgets and the login-door client, kept apart from `aio-rs`'s runtime and
//! HTTP server.
#[cfg(not(target_arch = "wasm32"))]
pub mod auth;
#[cfg(not(target_arch = "wasm32"))]
pub mod budget;
#[cfg(feature = "client")]
pub mod client;
#[cfg(not(target_arch = "wasm32"))]
pub mod oidc;
#[cfg(not(target_arch = "wasm32"))]
pub mod password;
#[cfg(feature = "server")]
#[doc(hidden)]
pub mod routes;
#[cfg(not(target_arch = "wasm32"))]
pub mod totp;

/// The app's mail hook: the verify and reset doors hand it an [`auth::Mail`].
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub type Mailer = std::sync::Arc<dyn Fn(&auth::Mail) -> Result<(), String> + Send + Sync>;

/// The OS's random bytes, `N` of them.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b).expect("the OS random source");
    b
}

/// Bytes as lower-case hex.
#[doc(hidden)]
pub fn hex(b: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(b.len() * 2);
    for &x in b {
        out.push(DIGITS[usize::from(x >> 4)] as char);
        out.push(DIGITS[usize::from(x & 15)] as char);
    }
    out
}
