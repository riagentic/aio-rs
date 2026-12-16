//! A client for the login doors: the types and transport live in the
//! aio-rs-auth battery crate; this keeps the host's public client wrapper and
//! its sync-link helper.
pub use aio_auth::client::{AuthError, Login, Me, SESSION_HEADER, Signed, Signup, Via, text};
#[cfg(not(target_arch = "wasm32"))]
pub use aio_auth::client::{SSO_WAIT, Sso};
/// The login doors of the app at `addr` (`host:port`).
#[derive(Clone)]
pub struct Client {
    pub addr: String,
    /// The app's root (PEM) to pin: then TLS, else plain.
    pub root: Option<String>,
    via: Option<Via>,
}

impl PartialEq for Client {
    fn eq(&self, o: &Self) -> bool {
        let via = match (&self.via, &o.via) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.addr == o.addr && self.root == o.root && via
    }
}

impl Eq for Client {}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("addr", &self.addr).field("root", &self.root).finish_non_exhaustive()
    }
}

fn inner(addr: &str, root: &Option<String>, via: &Option<Via>) -> aio_auth::client::Client {
    match via {
        Some(via) => aio_auth::client::Client::via(via.clone()),
        None => aio_auth::client::Client::new(addr, root.clone()),
    }
}

impl Client {
    pub fn new(addr: impl Into<String>, root: Option<String>) -> Self {
        Self { addr: addr.into(), root, via: None }
    }

    /// Doors reached through `via` instead of a socket: a browser tab's
    /// page asks them itself (`aio_shell::web::client`), so the session
    /// cookie lands in the browser and each sign-in counts for its address.
    pub fn via(via: Via) -> Self {
        Self { addr: String::new(), root: None, via: Some(via) }
    }

    /// Its doors are a browser tab's own ([`Self::via`]): a provider
    /// sign-in is that tab's page, `/__aio/auth/oidc/start`.
    #[cfg(feature = "kit")]
    #[doc(hidden)]
    pub fn tab(&self) -> bool {
        self.via.is_some() || cfg!(target_arch = "wasm32")
    }

    /// A sign-in with the app's identity provider, for an app outside a
    /// browser (RFC 8252): open [`Sso::url`] in the browser, then
    /// [`Self::sso_done`]. The provider's answer comes back to a loopback
    /// port of this machine only, and counts only with the verifier kept here.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sso(&self) -> std::io::Result<Sso> {
        inner(&self.addr, &self.root, &self.via).sso()
    }

    /// The session of `s`, once the browser came back with the provider's
    /// answer (at most [`SSO_WAIT`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn sso_done(&self, s: Sso) -> Result<Signed, AuthError> {
        inner(&self.addr, &self.root, &self.via).sso_done(s).await
    }

    /// The link a signed-in copy connects over, with `s` as its key.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn link(&self, s: &Signed) -> crate::sync::Link {
        crate::sync::Link { addr: self.addr.clone(), token: s.token.clone(), root: self.root.clone() }
    }

    fn doors(&self) -> aio_auth::client::Client {
        inner(&self.addr, &self.root, &self.via)
    }

    /// Who `token` is (`None`: no live session), and what the server offers.
    pub async fn me(&self, token: Option<&str>) -> Result<Me, AuthError> {
        self.doors().me(token).await
    }

    /// Create an account (when the app allows it), with an `email` to verify.
    pub async fn signup(&self, id: &str, password: &str, email: Option<&str>) -> Result<Signup, AuthError> {
        self.doors().signup(id, password, email).await
    }

    pub async fn login(&self, id: &str, password: &str) -> Result<Login, AuthError> {
        self.doors().login(id, password).await
    }

    /// A login's second step. A wrong code spends `pending`: start again.
    pub async fn totp(&self, pending: &str, code: &str) -> Result<Signed, AuthError> {
        self.doors().totp(pending, code).await
    }

    /// End session `token`.
    pub async fn logout(&self, token: &str) -> Result<(), AuthError> {
        self.doors().logout(token).await
    }

    /// A new password: every session ends, and this one gets a new one.
    pub async fn password(&self, token: &str, old: &str, new: &str) -> Result<Signed, AuthError> {
        self.doors().password(token, old, new).await
    }

    /// Begin a second factor: its secret and `otpauth://` URI (a QR code).
    pub async fn totp_setup(&self, token: &str) -> Result<(String, String), AuthError> {
        self.doors().totp_setup(token).await
    }

    /// Turn the factor on with a `code` from it; it takes the password too.
    /// Its recovery codes, shown once: each signs in once in place of a code.
    pub async fn totp_enable(&self, token: &str, code: &str, password: &str) -> Result<Vec<String>, AuthError> {
        self.doors().totp_enable(token, code, password).await
    }

    /// A new set of recovery codes (the set before ends); it takes the password.
    pub async fn totp_recovery(&self, token: &str, password: &str) -> Result<Vec<String>, AuthError> {
        self.doors().totp_recovery(token, password).await
    }

    pub async fn totp_disable(&self, token: &str, password: &str) -> Result<(), AuthError> {
        self.doors().totp_disable(token, password).await
    }

    /// Mail a new verification token to the signed-in account.
    pub async fn verify_request(&self, token: &str) -> Result<(), AuthError> {
        self.doors().verify_request(token).await
    }

    /// Mail a new verification token to account `id`, if it waits for one;
    /// answers the same either way.
    pub async fn verify_resend(&self, id: &str) -> Result<(), AuthError> {
        self.doors().verify_resend(id).await
    }

    /// Prove the email with the mailed `token`.
    pub async fn verify(&self, token: &str) -> Result<(), AuthError> {
        self.doors().verify(token).await
    }

    /// Mail account `id` a password-reset token; answers the same whether or
    /// not it exists.
    pub async fn request_reset(&self, id: &str) -> Result<(), AuthError> {
        self.doors().request_reset(id).await
    }

    /// Set a new password with the mailed `token`: every session ends.
    pub async fn reset(&self, token: &str, password: &str) -> Result<(), AuthError> {
        self.doors().reset(token, password).await
    }
}
