//! Password hashes, TOTP second factors, the account store and login-door
//! budgets, kept apart from `aio-rs`'s runtime and HTTP server.
pub mod auth;
pub mod budget;
pub mod oidc;
pub mod password;
pub mod totp;

/// The OS's random bytes, `N` of them.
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
