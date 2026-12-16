//! Accounts and login doors. The account store, password hashes, TOTP, login
//! budgets, login routes, OIDC sign-in and the login client live in the
//! aio-rs-auth battery crate; the client wrapper here keeps the sync-link glue.
#[cfg(server)]
pub(crate) use aio_auth::auth::serve;
#[cfg(server)]
pub(crate) use aio_auth::budget;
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
    pub(crate) use aio_auth::oidc::Provider;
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
