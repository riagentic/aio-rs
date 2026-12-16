//! Accounts and login doors. The account store, password hashes, TOTP and
//! login budgets live in the aio-rs-auth battery crate; the HTTP routes,
//! OIDC sign-in and client stay here with the server.
#[cfg(server)]
pub(crate) use aio_auth::auth::{hashed, serve};
#[cfg(server)]
pub(crate) use aio_auth::budget;
#[cfg(server)]
pub(crate) use aio_auth::{hex, random};
pub use aio_auth::auth::{
    Auth, EXTERNAL_PREFIX, Known, LOCK_AFTER, LOCK_MS, Login, Mail, RECOVERY_CODES, RESET_MS, Refusal, Result,
    Session, TOTP_PENDING_MS, USERS_RECHECK, USERS_WAIT, User, Users, VERIFY_MS, generated_password, normalize,
    policy_refusal, serving,
};
pub use aio_config::auth::{MAX_TTL_MS, Policy};
#[cfg(server)]
pub mod client;
#[cfg(feature = "oidc")]
pub mod oidc;
/// Without `oidc` no identity provider can be set, so none is served.
#[cfg(all(server, not(feature = "oidc")))]
pub(crate) mod oidc {
    pub(crate) enum Provider {}
    pub(crate) type Page = (u16, Vec<(String, String)>, String);
}
pub mod password {
    pub use aio_auth::password::{ITERATIONS, hash, verify};
}
#[cfg(server)]
pub(crate) mod routes;
pub mod totp {
    pub use aio_auth::totp::{STEP_MS, accept, base32, code, secret, unbase32, uri};
}
#[cfg(server)]
pub(crate) type Mailer = std::sync::Arc<dyn Fn(&Mail) -> std::result::Result<(), String> + Send + Sync>;
