//! The login doors, at `/__aio/auth/*` (aio's routes and wire codes):
//! `GET me`; `POST signup`, `login`, `totp` (the second step), `logout`,
//! `password`, `totp/setup`, `totp/enable`, `totp/disable`, `totp/recovery`; with the app's
//! mail hook, `verify/request`, `verify/resend`, `verify`, `reset/request`,
//! `reset`. The anonymous mail doors answer 200 whether or not the account
//! exists, with the same work either way (a decoy token on a miss) and the
//! mail sent off the answer's path, so they tell a prober nothing; each is
//! budgeted per address and per account (an inbox is no mail-bomb target).
//! A session is
//! shown as `Authorization: Bearer`, or by a browser in the HttpOnly,
//! SameSite=Strict cookie a sign-in sets (`Secure` over TLS, or behind a
//! trusted proxy that says https); never in a URL. Every answer is
//! `no-store`. Password checks are budgeted per address (`budget`): work
//! first (a right password gets its unit back), then failures, which only
//! decide what a wrong one is answered; a right one is always served.
use crate::auth::{Auth, Login, Refusal, User};
use crate::budget::{self, Budgets};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

const MAX_BODY: usize = 16 * 1024;

#[doc(hidden)]
pub struct Doors {
    pub auth: Arc<Auth>,
    pub title: String,
    budgets: Mutex<Budgets>,
    /// Served over TLS: the session cookie is `Secure`.
    secure: bool,
    /// The trusted proxy's header ([`crate::gate`]).
    trust: Option<String>,
    /// The app's mail hook: the verify and reset doors need it.
    mail: Option<crate::Mailer>,
    /// The identity provider (`oidc/start`, `oidc/callback`).
    oidc: Option<Arc<crate::oidc::Provider>>,
}

type Answer = (u16, Value);

fn err(status: u16, code: &str) -> Answer {
    (status, json!({ "error": code }))
}

fn refused(r: &Refusal) -> Answer {
    let status = match r {
        Refusal::InvalidId | Refusal::ReservedId | Refusal::PasswordTooShort | Refusal::SetupFirst => 400,
        Refusal::InvalidCredentials | Refusal::InvalidCode | Refusal::PendingExpired => 401,
        Refusal::UserExists | Refusal::TotpOn => 409,
        Refusal::Locked => 423,
        Refusal::Storage(e) => {
            eprintln!("WARN  [aio] auth: {e}");
            503
        }
    };
    err(status, r.code())
}

fn signed(token: String, u: &User, status: u16) -> Answer {
    (status, json!({ "user": { "id": u.id, "role": u.role }, "token": token }))
}

impl Doors {
    #[doc(hidden)]
    pub fn new(
        auth: Arc<Auth>,
        title: &str,
        secure: bool,
        trust: Option<String>,
        mail: Option<crate::Mailer>,
        oidc: Option<Arc<crate::oidc::Provider>>,
    ) -> Self {
        Self { auth, title: title.into(), budgets: Mutex::default(), secure, trust, mail, oidc }
    }

    /// `GET oidc/start` and `oidc/callback` in a build without `oidc`: none.
    #[cfg(not(feature = "oidc"))]
    pub(crate) fn oidc(
        &self,
        _: &str,
        _: &std::collections::HashMap<String, String>,
        _: &axum::http::HeaderMap,
    ) -> crate::oidc::Page {
        match self.oidc.as_deref() {
            None => (404, vec![], "no identity provider".into()),
            Some(p) => match *p {},
        }
    }

    /// `GET oidc/start` and `oidc/callback`: pages (redirects), not JSON.
    /// Blocking (the provider is asked): run it off the async threads.
    #[cfg(feature = "oidc")]
    pub(crate) fn oidc(
        &self,
        op: &str,
        q: &std::collections::HashMap<String, String>,
        headers: &axum::http::HeaderMap,
    ) -> crate::oidc::Page {
        let Some(p) = &self.oidc else { return (404, vec![], "no identity provider".into()) };
        let secure = self.secure || aio_net::gate::proxied_https(headers, self.trust.as_deref());
        let host = headers.get("host").and_then(|h| h.to_str().ok()).unwrap_or("localhost");
        let scheme = if secure { "https" } else { "http" };
        let redirect = p.cfg_redirect().unwrap_or_else(|| format!("{scheme}://{host}/__aio/auth/oidc/callback"));
        // The first sign-in says what it sends: the provider must have it registered (aio's).
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if op == "oidc/start" && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!(
                "INFO  [aio] auth: OIDC sign-in sends redirect_uri={redirect}: the provider must list it exactly"
            );
        }
        let cookies = aio_net::http::parse_cookies(headers);
        let binder = cookies.get(crate::oidc::BINDER).map(String::as_str);
        match op {
            "oidc/start" => crate::oidc::start(p, &self.auth, q, binder, &redirect, secure),
            _ => {
                match crate::oidc::callback(p, &self.auth, q, binder, &redirect, secure) {
                    Err(page) => page,
                    // An app's: the code goes to its loopback, never a cookie here.
                    Ok(crate::oidc::Landed { user, clear, app: Some((port, claim)), .. }) => {
                        match self.auth.sso_code(&user.id, &claim) {
                            Err(e) => (503, vec![], e.to_string()),
                            Ok(code) => {
                                let to = format!("http://127.0.0.1:{port}/?code={code}");
                                (302, vec![("location".into(), to), ("set-cookie".into(), clear)], String::new())
                            }
                        }
                    }
                    Ok(l) => match self.auth.issue(&l.user.id, &l.user.role) {
                        Err(e) => (503, vec![], e.to_string()),
                        Ok(token) => {
                            let session = self.cookie("login", 200, &json!({ "token": token }), headers);
                            let mut h = vec![("location".to_string(), l.back), ("set-cookie".into(), l.clear)];
                            h.extend(session.map(|c| ("set-cookie".to_string(), c)));
                            (302, h, String::new())
                        }
                    },
                }
            }
        }
    }

    /// Send `m` by the app's hook: `wait`, its outcome; else off the answer's
    /// path (true). A failure is logged.
    fn send(&self, m: crate::auth::Mail, wait: bool) -> bool {
        let Some(f) = self.mail.clone() else { return false };
        let run = move || match f(&m) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("ERROR [aio] auth: a mail ({}) could not be sent: {e}", m.subject);
                false
            }
        };
        if wait {
            return run();
        }
        std::thread::spawn(run);
        true
    }

    /// The verification mail for `id` at `to`, with a fresh token.
    fn verify_mail(&self, id: &str, to: &str) -> Result<crate::auth::Mail, Refusal> {
        // The token names the address: it proves that mailbox, no later one.
        let token = self.auth.one_shot_with("verify", id, crate::auth::VERIFY_MS, Some(to))?;
        Ok(crate::auth::Mail {
            to: to.into(),
            subject: format!("Verify your {} account", self.title),
            text: format!("Your verification token: {token}\n\nPOST it to /__aio/auth/verify to activate the account."),
        })
    }

    /// Charge every key's mail budget; false when any is spent (then none
    /// is charged: a spent address must not drain another key's budget).
    fn mails(&self, keys: &[String], now: i64) -> bool {
        let mut b = self.budgets();
        if keys.iter().any(|k| b.mails.spent(k, budget::MAILS, now)) {
            return false;
        }
        keys.iter().all(|k| b.mails.charge(k, budget::MAILS, now))
    }

    /// The `Set-Cookie` for `v`'s session (a sign-in), or that clears it (a
    /// sign-out); `None` for other answers.
    fn cookie(&self, op: &str, status: u16, v: &Value, headers: &axum::http::HeaderMap) -> Option<String> {
        let secure = self.secure || aio_net::gate::proxied_https(headers, self.trust.as_deref());
        let name = cookie_name(&self.title);
        match v["token"].as_str() {
            Some(t) if status < 300 => session_cookie(&name, t, self.auth.policy().ttl_ms / 1000, secure),
            _ if op == "logout" => session_cookie(&name, "", 0, secure),
            _ => None,
        }
    }

    fn budgets(&self) -> std::sync::MutexGuard<'_, Budgets> {
        self.budgets.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The signed-in caller, from their bearer token.
    fn caller(&self, bearer: Option<&str>) -> Result<Option<User>, Refusal> {
        let Some(s) = bearer.map(|t| self.auth.session(t)).transpose()?.flatten() else { return Ok(None) };
        Ok(self.auth.user(&s.user)?.map(|u| User { role: s.role, ..u }))
    }

    /// A password checked under the address's budgets.
    fn check(&self, key: &str, id: &str, password: &str, now: i64) -> Result<(User, crate::auth::Proof), Answer> {
        if !self.budgets().work.charge(key, budget::WORK, now) {
            return Err(err(429, "too_many_attempts"));
        }
        match self.auth.verified(id, password) {
            Ok(u) => {
                self.budgets().work.refund(key);
                Ok(u)
            }
            Err(Refusal::InvalidCredentials) => Err(self.failed(key, now, "invalid_credentials")),
            Err(r) => Err(refused(&r)),
        }
    }

    fn failed(&self, key: &str, now: i64, code: &str) -> Answer {
        let mut b = self.budgets();
        b.fails.charge(key, budget::FAILS, now);
        eprintln!("WARN  [aio] auth: a failed sign-in from {key}");
        if b.fails.spent(key, budget::FAILS, now) { err(429, "too_many_attempts") } else { err(401, code) }
    }

    /// Answer `op` for a request from `ip` with `bearer` and `body`. Blocking
    /// (password hashes): run it off the async threads.
    pub(crate) fn answer(
        &self,
        post: bool,
        op: &str,
        ip: IpAddr,
        bearer: Option<&str>,
        body: &[u8],
        now: i64,
    ) -> Answer {
        self.answer_or(post, op, ip, bearer, body, now).unwrap_or_else(|a| a)
    }

    fn answer_or(
        &self,
        post: bool,
        op: &str,
        ip: IpAddr,
        bearer: Option<&str>,
        body: &[u8],
        now: i64,
    ) -> Result<Answer, Answer> {
        let key = budget::bucket(ip);
        let fail = |r: Refusal| refused(&r);
        if !post {
            return match op {
                "me" => {
                    let user = self.caller(bearer).map_err(fail)?.map(|u| json!({ "id": u.id, "role": u.role }));
                    let (mail, oidc) = (self.mail.is_some(), self.oidc.is_some());
                    let features = json!({ "signup": self.auth.policy().signup, "totp": self.auth.policy().totp, "oidc": oidc, "mail": mail });
                    Ok((200, json!({ "user": user, "features": features })))
                }
                _ => Err(err(404, "unknown_auth_route")),
            };
        }
        if body.len() > MAX_BODY {
            return Err(err(413, "body_too_large"));
        }
        let b: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let s = |k: &str| b[k].as_str().filter(|v| !v.is_empty());
        let me = || self.caller(bearer).map_err(fail)?.ok_or_else(|| err(401, "login_required"));
        let need_mail = || if self.mail.is_some() { Ok(()) } else { Err(err(501, "mail_not_configured")) };
        let verified = self.auth.policy().require_verified;
        match op {
            "signup" => {
                if !self.auth.policy().signup {
                    return Err(err(403, "signup_disabled"));
                }
                let (Some(id), Some(pw)) = (s("id"), s("password")) else {
                    return Err(err(400, "id_and_password_required"));
                };
                // Decided from the request alone: costs no budget.
                let email = s("email");
                if email.is_some_and(|e| !email_ok(e)) {
                    return Err(err(400, "invalid_email"));
                }
                if verified && email.is_none() {
                    return Err(err(400, "email_required"));
                }
                if let Some(r) = crate::auth::policy_refusal(id, pw) {
                    return Err(refused(&r));
                }
                if !self.budgets().signups.charge(&key, budget::SIGNUPS, now) {
                    return Err(err(429, "too_many_accounts"));
                }
                let u = self.auth.create(id, pw, None).map_err(fail)?;
                // The account exists now: a mail that fails is said, never a refusal.
                let mut sent = false;
                if let Some(e) = email {
                    self.auth.set_email(&u.id, e).map_err(fail)?;
                    if self.mail.is_some() {
                        sent = self.send(self.verify_mail(&u.id, e).map_err(fail)?, verified);
                    }
                }
                // Verification required: no session until the email is proven.
                if verified {
                    return Ok((201, json!({ "user": { "id": u.id, "role": u.role }, "verificationSent": sent })));
                }
                Ok(signed(self.auth.issue(&u.id, &u.role).map_err(fail)?, &u, 201))
            }
            "login" => {
                let (Some(id), Some(pw)) = (s("id"), s("password")) else {
                    return Err(err(400, "id_and_password_required"));
                };
                let (u, proof) = self.check(&key, id, pw, now)?;
                if verified && !u.verified {
                    return Err(err(403, "email_unverified"));
                }
                match self.auth.signed_in(u, &proof).map_err(fail)? {
                    Login::Totp { pending } => Ok((200, json!({ "totpRequired": true, "pending": pending }))),
                    Login::Signed { token, user } => Ok(signed(token, &user, 200)),
                }
            }
            "totp" => {
                let (Some(pending), Some(code)) = (s("pending"), s("code")) else {
                    return Err(err(400, "pending_and_code_required"));
                };
                if !self.budgets().work.charge(&key, budget::WORK, now) {
                    return Err(err(429, "too_many_attempts"));
                }
                match self.auth.login_totp(pending, code) {
                    Ok((token, u)) => {
                        self.budgets().work.refund(&key);
                        Ok(signed(token, &u, 200))
                    }
                    Err(Refusal::InvalidCode) => Err(self.failed(&key, now, "invalid_code")),
                    Err(r) => Err(refused(&r)),
                }
            }
            // An app's provider sign-in, handed over to its loopback.
            "oidc/redeem" => {
                if self.oidc.is_none() {
                    return Err(err(404, "no_identity_provider"));
                }
                let (Some(code), Some(verifier)) = (s("code"), s("verifier")) else {
                    return Err(err(400, "code_and_verifier_required"));
                };
                let u = self.auth.sso_redeem(code, verifier).map_err(fail)?;
                let u = u.ok_or_else(|| err(400, "sso_expired"))?;
                Ok(signed(self.auth.issue(&u.id, &u.role).map_err(fail)?, &u, 200))
            }
            "logout" => {
                if let Some(t) = bearer {
                    self.auth.revoke(t).map_err(fail)?;
                }
                Ok((200, json!({ "ok": true })))
            }
            "password" => {
                let u = me()?;
                let (Some(old), Some(new)) = (s("old"), s("new")) else {
                    return Err(err(400, "old_and_new_required"));
                };
                self.check(&key, &u.id, old, now)?;
                // Revokes every session, this one too: the caller gets a new one.
                if !self.auth.set_password(&u.id, new).map_err(fail)? {
                    return Err(err(401, "login_required"));
                }
                Ok(signed(self.auth.issue(&u.id, &u.role).map_err(fail)?, &u, 200))
            }
            "verify/request" => {
                need_mail()?;
                let u = me()?;
                let Some(to) = u.email.clone() else { return Err(err(400, "no_email_on_account")) };
                if u.verified {
                    return Ok((200, json!({ "ok": true, "alreadyVerified": true })));
                }
                if !self.mails(&[format!("verify:{}", u.id)], now) {
                    return Err(err(429, "too_many_attempts"));
                }
                let sent = self.send(self.verify_mail(&u.id, &to).map_err(fail)?, true);
                Ok(if sent { (200, json!({ "ok": true })) } else { err(503, "mail_failed") })
            }
            // The way back for an unverified account whose token expired: anonymous, so it tells nothing.
            "verify/resend" => {
                need_mail()?;
                if let Some(id) = s("id") {
                    let u = self.auth.user(id).map_err(fail)?;
                    let account = u.as_ref().map_or_else(|| crate::auth::normalize(id), |u| u.id.clone());
                    if self.mails(&[format!("resend:{key}"), format!("verify-resend:{account}")], now) {
                        let to = u.filter(|u| !u.verified && !u.id.starts_with(crate::auth::EXTERNAL_PREFIX));
                        match to.and_then(|u| Some((u.id, u.email?))) {
                            Some((id, to)) => _ = self.send(self.verify_mail(&id, &to).map_err(fail)?, false),
                            None => _ = self.auth.one_shot("verify", DECOY, crate::auth::VERIFY_MS).map_err(fail)?,
                        }
                    }
                }
                Ok((200, json!({ "ok": true })))
            }
            "verify" => {
                let token = s("token").ok_or_else(|| err(400, "token_required"))?;
                let spent = self.auth.consume_with("verify", token).map_err(fail)?;
                let (id, to) = spent.filter(|(i, _)| i != DECOY).ok_or_else(|| err(401, "invalid_or_expired_token"))?;
                // The account's email changed since it was mailed: that mailbox proves nothing.
                if !self.auth.mark_verified_at(&id, to.as_deref()).map_err(fail)? {
                    return Err(err(401, "invalid_or_expired_token"));
                }
                Ok((200, json!({ "ok": true })))
            }
            "reset/request" => {
                need_mail()?;
                if let Some(id) = s("id") {
                    let account = format!("reset-account:{}", crate::auth::normalize(id));
                    if self.mails(&[format!("reset:{key}"), account], now) {
                        // An external identity's password is its provider's: treated as a miss.
                        let u = self
                            .auth
                            .user(id)
                            .map_err(fail)?
                            .filter(|u| !u.id.starts_with(crate::auth::EXTERNAL_PREFIX));
                        let subject = u.as_ref().map_or(DECOY, |u| u.id.as_str());
                        let to = u.as_ref().and_then(|u| u.email.clone());
                        let token = self
                            .auth
                            .one_shot_with("reset", subject, crate::auth::RESET_MS, to.as_deref())
                            .map_err(fail)?;
                        if let Some(to) = to {
                            let text = format!(
                                "Your password reset token (valid 15 minutes): {token}\n\nPOST {{ token, password }} to /__aio/auth/reset."
                            );
                            let subject = format!("Reset your {} password", self.title);
                            self.send(crate::auth::Mail { to, subject, text }, false);
                        }
                    }
                }
                Ok((200, json!({ "ok": true })))
            }
            "reset" => {
                let (Some(token), Some(pw)) = (s("token"), s("password")) else {
                    return Err(err(400, "token_and_password_required"));
                };
                // Before the token is spent: a short password is a typo to fix, not a lost link.
                if pw.chars().count() < 8 {
                    return Err(refused(&Refusal::PasswordTooShort));
                }
                let spent = self.auth.consume_with("reset", token).map_err(fail)?;
                let (id, to) = spent.filter(|(i, _)| i != DECOY).ok_or_else(|| err(401, "invalid_or_expired_token"))?;
                if id.starts_with(crate::auth::EXTERNAL_PREFIX) {
                    return Err(err(403, "external_identity"));
                }
                // An account removed since: the token is spent on nothing.
                if !self.auth.set_password(&id, pw).map_err(fail)? {
                    return Err(err(401, "invalid_or_expired_token"));
                }
                // The mailbox it went to is proven too (if it is still the account's).
                self.auth.mark_verified_at(&id, to.as_deref()).map_err(fail)?;
                eprintln!("INFO  [aio] auth: a password reset completed for {id}");
                Ok((200, json!({ "ok": true })))
            }
            "totp/setup" | "totp/enable" if !self.auth.policy().totp => Err(err(403, "totp_disabled")),
            "totp/setup" => {
                let u = me()?;
                let secret = self.auth.totp_setup(&u.id).map_err(fail)?;
                let uri = crate::totp::uri(&secret, &u.id, &self.title);
                Ok((200, json!({ "secret": secret, "uri": uri })))
            }
            // Turning the factor on or off, and a new set of recovery codes,
            // take the password, not only a session.
            "totp/enable" | "totp/disable" | "totp/recovery" => {
                let u = me()?;
                let pw = s("password").ok_or_else(|| err(400, "password_required"))?;
                self.check(&key, &u.id, pw, now)?;
                match op {
                    "totp/enable" => {
                        self.auth.totp_enable(&u.id, s("code").unwrap_or_default()).map_err(fail)?;
                        let recovery = self.auth.totp_recovery(&u.id).map_err(fail)?;
                        Ok((200, json!({ "ok": true, "recovery": recovery })))
                    }
                    "totp/recovery" => Ok((200, json!({ "recovery": self.auth.totp_recovery(&u.id).map_err(fail)? }))),
                    _ => {
                        self.auth.totp_off(&u.id).map_err(fail)?;
                        Ok((200, json!({ "ok": true })))
                    }
                }
            }
            _ => Err(err(404, "unknown_auth_route")),
        }
    }
}

/// The subject of a token minted for no account (a miss costs as a hit).
const DECOY: &str = "\u{0}decoy";

/// Looks like an address: something, `@`, a name with a dot (aio's rule).
fn email_ok(e: &str) -> bool {
    e.split_once('@').is_some_and(|(local, host)| {
        !local.is_empty() && host.rsplit_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
    })
}

/// `Authorization: Bearer <token>` (the scheme is case-insensitive).
#[doc(hidden)]
pub fn bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    let v = headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = v.split_once(|c: char| c.is_ascii_whitespace())?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_string())
}

/// The session cookie of app `id` (per app: cookies ignore the port).
/// The `Set-Cookie` of a browser's session `token`, kept `max_age` seconds.
#[doc(hidden)]
pub fn session_cookie(name: &str, token: &str, max_age: i64, secure: bool) -> Option<String> {
    let opts = aio_net::http::CookieOpts {
        path: Some("/".into()),
        max_age: Some(max_age),
        http_only: true,
        secure,
        same_site: Some(aio_net::http::SameSite::Strict),
        ..Default::default()
    };
    aio_net::http::set_cookie(name, token, &opts)
}

#[doc(hidden)]
pub fn cookie_name(id: &str) -> String {
    format!("aio_session_{id}")
}

/// The session a request shows: its bearer, else app `id`'s session cookie.
#[doc(hidden)]
pub fn session_token(headers: &axum::http::HeaderMap, id: &str) -> Option<String> {
    bearer(headers).or_else(|| aio_net::http::parse_cookies(headers).remove(&cookie_name(id)).filter(|t| !t.is_empty()))
}

/// The doors as routes.
#[doc(hidden)]
pub fn router(doors: Arc<Doors>) -> axum::Router {
    use axum::extract::{ConnectInfo, Path};
    use axum::http::{HeaderMap, Method, StatusCode, header};
    use axum::response::IntoResponse;
    let door = move |method: Method,
                     ConnectInfo(from): ConnectInfo<std::net::SocketAddr>,
                     Path(op): Path<String>,
                     aio_net::http::Query(q): aio_net::http::Query,
                     headers: HeaderMap,
                     body: axum::body::Bytes| {
        let doors = doors.clone();
        async move {
            if method == Method::GET && (op == "oidc/start" || op == "oidc/callback") {
                // Each start is a kept row and a trip to the provider: as many as password checks.
                let (key, now) = (format!("oidc {}", budget::bucket(from.ip())), crate::auth::now_ms());
                if op == "oidc/start" && !doors.budgets().work.charge(&key, budget::WORK, now) {
                    let said = "too many sign-ins started: try again in a minute";
                    return (StatusCode::TOO_MANY_REQUESTS, [(header::CACHE_CONTROL, "no-store")], said)
                        .into_response();
                }
                let (d, h) = (doors.clone(), headers.clone());
                let (status, set, text) = tokio::task::spawn_blocking(move || d.oidc(&op, &q, &h))
                    .await
                    .unwrap_or_else(|_| (500, vec![], "sign-in failed".into()));
                let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                let mut res = (status, [(header::CACHE_CONTROL, "no-store")], text).into_response();
                for (k, v) in set {
                    if let (Ok(k), Ok(v)) = (header::HeaderName::try_from(k), axum::http::HeaderValue::from_str(&v)) {
                        res.headers_mut().append(k, v);
                    }
                }
                return res;
            }
            let (ip, bearer) = (from.ip(), session_token(&headers, &doors.title));
            let post = method == Method::POST;
            let d = doors.clone();
            let (op, (status, v)) = tokio::task::spawn_blocking(move || {
                let a = d.answer(post, &op, ip, bearer.as_deref(), &body, crate::auth::now_ms());
                (op, a)
            })
            .await
            .unwrap_or_else(|_| (String::new(), err(500, "auth_failed")));
            // `[accounts] cookie = false`: the session is the token alone.
            let jar = doors.auth.policy().cookie;
            let cookie = doors.cookie(&op, status, &v, &headers).filter(|_| jar);
            // A page that keeps its session in the cookie only gets no token to hold.
            let mut v = v;
            if jar
                && headers.get(crate::client::SESSION_HEADER).is_some_and(|h| h == "cookie")
                && let Some(o) = v.as_object_mut()
            {
                o.remove("token");
            }
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let mut res = (status, [(header::CACHE_CONTROL, "no-store")], aio_net::http::json(v)).into_response();
            if let Some(c) = cookie.and_then(|c| axum::http::HeaderValue::from_str(&c).ok()) {
                res.headers_mut().insert(header::SET_COOKIE, c);
            }
            res
        }
    };
    axum::Router::new()
        .route("/__aio/auth/{*op}", axum::routing::get(door.clone()).post(door))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An address past its mail budget cannot keep draining an account's
    /// own budget: none of the keys is charged once one is spent.
    #[test]
    fn a_spent_address_mail_budget_does_not_spend_an_accounts() {
        let auth = Arc::new(Auth::memory(aio_config::auth::Policy::default()).unwrap());
        auth.create("ann", "correct horse battery", None).unwrap();
        auth.set_email("ann", "ann@example.com").unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<crate::auth::Mail>();
        let mail: crate::Mailer = Arc::new(move |m| {
            _ = tx.send(m.clone());
            Ok(())
        });
        let doors = Doors::new(auth, "board", false, None, Some(mail), None);
        let now = 1_789_000_000_000;
        let a: IpAddr = "198.51.100.1".parse().unwrap();
        let b: IpAddr = "198.51.100.2".parse().unwrap();
        // Spend A's address budget on miss accounts (no mail goes out).
        for i in 0..budget::MAILS.0 {
            let body = format!(r#"{{"id":"nobody{i}"}}"#);
            let (s, _) = doors.answer(true, "reset/request", a, None, body.as_bytes(), now);
            assert_eq!(s, 200);
        }
        assert!(rx.try_recv().is_err(), "a miss sends nothing");
        // A's further asks for ann send nothing and must not charge ann's key.
        for _ in 0..budget::MAILS.0 {
            let (s, _) = doors.answer(true, "reset/request", a, None, br#"{"id":"ann"}"#, now);
            assert_eq!(s, 200);
        }
        assert!(rx.try_recv().is_err(), "a spent address sends nothing");
        // Another address still reaches ann: its per-account budget is whole.
        let (s, _) = doors.answer(true, "reset/request", b, None, br#"{"id":"ann"}"#, now);
        assert_eq!(s, 200);
        let got = rx.recv_timeout(std::time::Duration::from_secs(2)).expect("another address still reaches ann");
        assert_eq!(got.to, "ann@example.com");
        // The per-account budget is shared across addresses: once ten
        // mails went to ann, a new address gets no more.
        for i in 0..9 {
            let ip: IpAddr = format!("203.0.113.{}", i + 1).parse().unwrap();
            let (s, _) = doors.answer(true, "reset/request", ip, None, br#"{"id":"ann"}"#, now);
            assert_eq!(s, 200);
            rx.recv_timeout(std::time::Duration::from_secs(2)).expect("within ann's budget");
        }
        let ip: IpAddr = "203.0.113.99".parse().unwrap();
        let (s, _) = doors.answer(true, "reset/request", ip, None, br#"{"id":"ann"}"#, now);
        assert_eq!(s, 200);
        assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "ann's per-account budget is spent");
    }

    #[test]
    fn a_bearer_header_accepts_any_case_and_spacing() {
        let headers = |v: &str| -> axum::http::HeaderMap {
            let mut h = axum::http::HeaderMap::new();
            h.insert("authorization", v.parse().unwrap());
            h
        };
        for ok in ["Bearer tok", "bearer tok", "BEARER tok", "Bearer\ttok", "  bearer  tok  "] {
            assert_eq!(bearer(&headers(ok)).as_deref(), Some("tok"), "{ok:?}");
        }
        for bad in ["Bearer", "Bearer ", "bearer\t", "Basic tok", "Bearerx tok", ""] {
            assert_eq!(bearer(&headers(bad)), None, "{bad:?}");
        }
    }
}
