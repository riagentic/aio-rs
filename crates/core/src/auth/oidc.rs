//! OpenID Connect sign-in: re-exported from the aio-rs-auth battery crate.
//! The flow's HTTP agent is capability-checked by this crate.
pub(crate) use aio_auth::oidc::Provider;
pub use aio_auth::oidc::{Oidc, account_id, return_path, select, verify};
