//! OpenID Connect sign-in (aio's `auth.oidc`): the authorization code flow
//! with PKCE (S256), served by the login doors at `GET oidc/start` (a 302 to
//! the provider) and `GET oidc/callback` (code → ID token, verified, then a
//! session and a 302 back to the page that asked).
//!
//! - **Discovery** from `<issuer>/.well-known/openid-configuration`, whose
//!   `issuer` must be the one configured; it and the JWKS are kept an hour.
//!   A token naming a key the JWKS lacks re-reads it (a rotated key), at
//!   most once per 30 s.
//! - **ID tokens**: RS256 or ES256 against the JWKS; `iss`, `aud`, `azp`,
//!   `exp`, `nbf`/`iat` (60 s skew), `sub` and the login's `nonce` checked.
//! - **State**: a one-shot token (10 min) carrying the PKCE verifier, the
//!   nonce, the return path and the hash of a binder cookie set at the
//!   start, so a callback replayed in another browser is refused.
//! - **Accounts**: `oidc:<issuer host/path>:<sub>`, a namespace of its own
//!   (a `sub` is case-sensitive; no local account is adopted), never
//!   password-verifiable. An email counts only with `email_verified: true`.
//!   A new identity gets an account only if sign-up is open
//!   ([`Oidc::signup`], else the app's), with [`Oidc::role`]'s role.
use serde_json::Value;
use std::sync::Mutex;

pub use aio_auth::oidc::{Oidc, account_id, return_path, select, verify};

fn b64_enc(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// What discovery says.
#[derive(Clone, Debug)]
struct Found {
    authorize: String,
    token: String,
    jwks: String,
}

const KEEP_MS: i64 = 3_600_000;
const REREAD_MS: i64 = 30_000;

/// A provider in use: its config, and what was read from it (cached).
pub(crate) struct Provider {
    pub(crate) cfg: Oidc,
    found: Mutex<Option<(Found, i64)>>,
    keys: Mutex<Option<(Vec<Value>, i64)>>,
    reread: Mutex<i64>,
}

fn get(url: &str) -> Result<Value, String> {
    let agent = crate::capabilities::agent(
        "sign-in",
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(10)))
            .http_status_as_error(false)
            .build(),
    );
    let mut r = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let status = r.status().as_u16();
    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| format!("{url}: {e}"))?;
    match status {
        200..300 => serde_json::from_str(&text).map_err(|e| format!("{url}: {e}")),
        s => Err(format!("{url} answered {s}")),
    }
}

/// Within `ms` of `then` (a clock stepped back is not within).
fn within(then: i64, now: i64, ms: i64) -> bool {
    (0..ms).contains(&(now - then))
}

impl Provider {
    pub(crate) fn new(cfg: Oidc) -> Self {
        Self { cfg, found: Mutex::default(), keys: Mutex::default(), reread: Mutex::default() }
    }

    /// The `redirect_uri` the app registered, if it set one.
    pub(crate) fn cfg_redirect(&self) -> Option<String> {
        self.cfg.redirect_uri_configured().map(String::from)
    }

    fn found(&self, now: i64) -> Result<Found, String> {
        if let Some((f, at)) = self.found.lock().unwrap_or_else(|e| e.into_inner()).clone()
            && within(at, now, KEEP_MS)
        {
            return Ok(f);
        }
        let url = format!("{}/.well-known/openid-configuration", self.cfg.issuer);
        let d = get(&url)?;
        // OIDC Discovery 4.3: a document for another issuer is not used.
        match d["issuer"].as_str().map(|i| i.trim_end_matches('/')) {
            Some(i) if i != self.cfg.issuer => {
                return Err(format!("{url} describes issuer {i:?}, not {:?}: set the issuer it uses", self.cfg.issuer));
            }
            None => eprintln!("WARN  [aio] auth: {url} names no issuer; the ID token's iss is still checked"),
            _ => {}
        }
        let s = |k: &str| d[k].as_str().map(String::from).ok_or_else(|| format!("{url}: no {k}"));
        let f = Found { authorize: s("authorization_endpoint")?, token: s("token_endpoint")?, jwks: s("jwks_uri")? };
        *self.found.lock().unwrap_or_else(|e| e.into_inner()) = Some((f.clone(), now));
        Ok(f)
    }

    /// The JWKS: cached, or `fresh` (at most once per [`REREAD_MS`]).
    fn keys(&self, jwks: &str, fresh: bool, now: i64) -> Result<Vec<Value>, String> {
        let kept = self.keys.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((k, at)) = &kept
            && within(*at, now, KEEP_MS)
        {
            let mut last = self.reread.lock().unwrap_or_else(|e| e.into_inner());
            if !fresh || within(*last, now, REREAD_MS) {
                return Ok(k.clone());
            }
            *last = now;
        }
        let keys = get(jwks)?["keys"].as_array().cloned().unwrap_or_default();
        *self.keys.lock().unwrap_or_else(|e| e.into_inner()) = Some((keys.clone(), now));
        Ok(keys)
    }

    fn id_token(&self, token: &str, jwks: &str, now: i64) -> Result<Value, String> {
        let check = |keys: &[Value]| verify(token, &self.cfg.issuer, &self.cfg.client_id, keys, now);
        match check(&self.keys(jwks, false, now)?) {
            Err("oidc_unknown_kid") => check(&self.keys(jwks, true, now)?).map_err(String::from),
            r => r.map_err(String::from),
        }
    }

    /// The provider's sign-in page for a login carrying `state` (PKCE and
    /// nonce as `start` made them).
    fn authorize_url(
        &self,
        now: i64,
        redirect: &str,
        state: &str,
        nonce: &str,
        challenge: &str,
    ) -> Result<String, String> {
        let f = self.found(now)?;
        let q = |v: &str| percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC).to_string();
        let sep = if f.authorize.contains('?') { '&' } else { '?' };
        Ok(format!(
            "{}{sep}response_type=code&client_id={}&redirect_uri={}&scope=openid%20profile%20email&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
            f.authorize,
            q(&self.cfg.client_id),
            q(redirect),
            q(state),
            q(nonce),
            q(challenge)
        ))
    }

    /// Trade `code` for the ID token's verified claims.
    fn exchange(&self, now: i64, code: &str, redirect: &str, verifier: &str) -> Result<Value, String> {
        let f = self.found(now)?;
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect),
            ("client_id", &self.cfg.client_id),
            ("code_verifier", verifier),
        ];
        if let Some(s) = &self.cfg.client_secret {
            form.push(("client_secret", s));
        }
        let agent = crate::capabilities::agent(
            "sign-in",
            ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(10)))
                .http_status_as_error(false)
                .build(),
        );
        let mut r = agent.post(&f.token).send_form(form).map_err(|e| format!("token exchange: {e}"))?;
        let status = r.status().as_u16();
        let text = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string())?;
        if !(200..300).contains(&status) {
            return Err(format!("token exchange answered {status}"));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("token exchange: {e}"))?;
        let token = v["id_token"].as_str().ok_or("token exchange: no id_token")?;
        self.id_token(token, &f.jwks, now)
    }
}

/// The cookie that binds a login to the browser that started it.
pub(crate) const BINDER: &str = "aio_oidc";

/// A random URL-safe string of `N` bytes.
fn nonce<const N: usize>() -> String {
    b64_enc(&super::random::<N>())
}

fn sha256(s: &str) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA256, s.as_bytes()).as_ref().to_vec()
}

/// What a door answers: status, headers, a text body.
pub(crate) type Page = (u16, Vec<(String, String)>, String);

fn page(status: u16, body: &str) -> Page {
    (status, vec![], body.into())
}

/// An app's sign-in (`port`, `claim` in `oidc/start`): its loopback port,
/// and the hash of the verifier it keeps.
fn app_of(q: &std::collections::HashMap<String, String>) -> Option<Option<(u16, String)>> {
    match (q.get("port"), q.get("claim")) {
        (None, None) => Some(None),
        (Some(p), Some(c)) => {
            let port = p.parse::<u16>().ok().filter(|p| *p != 0)?;
            let hex = c.len() == 64 && c.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            hex.then(|| Some((port, c.clone())))
        }
        _ => None,
    }
}

/// What an app's sign-in, confirmed in this browser, shows: the binder's
/// hash over the app's port and claim (pure).
fn confirmed_tag(binder: &str, port: u16, claim: &str) -> String {
    super::hex(&sha256(&format!("aio-oidc-app:{binder}:{port}:{claim}")))
}

/// An app's sign-in asks the person first: a link made elsewhere would
/// otherwise send their session to whatever listens on that port. The
/// form carries a tag only this browser's binder cookie makes.
fn confirm(port: u16, claim: &str, back: Option<&str>, secure: bool) -> Page {
    let binder = nonce::<32>();
    let esc = |v: &str| v.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    let back = back.map_or(String::new(), |b| {
        format!("<input type=\"hidden\" name=\"redirect\" value=\"{}\">", esc(&return_path(Some(b))))
    });
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Sign in to an app?</title>\
         <p>An app on this computer (port {port}) asks to sign in as you.</p>\
         <p>Continue only if you just started signing in from that app.</p>\
         <form method=\"get\" action=\"start\"><input type=\"hidden\" name=\"port\" value=\"{port}\">\
         <input type=\"hidden\" name=\"claim\" value=\"{claim}\">{back}\
         <input type=\"hidden\" name=\"go\" value=\"{}\"><button>Sign in to the app</button></form>",
        confirmed_tag(&binder, port, claim)
    );
    let headers = vec![
        ("content-type".into(), "text/html; charset=utf-8".into()),
        ("set-cookie".into(), binder_cookie(&binder, 600, secure)),
    ];
    (200, headers, body)
}

/// `GET oidc/start`: the 302 to the provider, and the binder cookie; an
/// app's sign-in only once confirmed in this browser (`binder`: its cookie).
pub(crate) fn start(
    p: &Provider,
    auth: &super::Auth,
    q: &std::collections::HashMap<String, String>,
    binder: Option<&str>,
    redirect: &str,
    secure: bool,
) -> Page {
    let Some(app) = app_of(q) else { return page(400, "port and claim go together: a port, and 64 hex digits") };
    let back = q.get("redirect").map(String::as_str);
    let binder = match (&app, binder, q.get("go")) {
        (None, ..) => nonce::<32>(),
        (Some((port, claim)), Some(b), Some(go)) if crate::sync::same(go, &confirmed_tag(b, *port, claim)) => b.into(),
        (Some((port, claim)), ..) => return confirm(*port, claim, back, secure),
    };
    let now = crate::store::now_ms();
    let (verifier, n) = (nonce::<32>(), nonce::<16>());
    let carried = serde_json::json!({
        "v": verifier,
        "r": return_path(back),
        "b": super::hex(&sha256(&binder)),
        "n": n,
        "app": app,
    });
    let state = match auth.one_shot_with("oidc", "state", 10 * 60_000, Some(&carried.to_string())) {
        Ok(s) => s,
        Err(e) => return page(503, &e.to_string()),
    };
    match p.authorize_url(now, redirect, &state, &n, &b64_enc(&sha256(&verifier))) {
        Ok(to) => {
            let cookie = binder_cookie(&binder, 600, secure);
            (302, vec![("location".into(), to), ("set-cookie".into(), cookie)], String::new())
        }
        Err(e) => {
            eprintln!("WARN  [aio] auth: oidc: {e}");
            page(502, "the identity provider can't be reached")
        }
    }
}

fn binder_cookie(v: &str, max_age: i64, secure: bool) -> String {
    let o = crate::http::CookieOpts {
        path: Some("/__aio/auth/oidc".into()),
        max_age: Some(max_age),
        http_only: true,
        secure,
        same_site: Some(crate::http::SameSite::Lax),
        ..Default::default()
    };
    crate::http::set_cookie(BINDER, v, &o).unwrap_or_default()
}

/// What a callback proved: the account to sign in, and where to go.
pub(crate) struct Landed {
    pub user: super::User,
    pub back: String,
    pub clear: String,
    /// An app's sign-in: its loopback port and claim.
    pub app: Option<(u16, String)>,
}

/// `GET oidc/callback`: the account the provider vouched for, or the page
/// that says why not.
pub(crate) fn callback(
    p: &Provider,
    auth: &super::Auth,
    q: &std::collections::HashMap<String, String>,
    binder: Option<&str>,
    redirect: &str,
    secure: bool,
) -> Result<Landed, Page> {
    if let Some(e) = q.get("error") {
        return Err(page(400, &format!("the identity provider said: {}", e.chars().take(100).collect::<String>())));
    }
    let (Some(code), Some(state)) = (q.get("code"), q.get("state")) else {
        return Err(page(400, "missing code/state"));
    };
    let stored = auth.consume_with("oidc", state).map_err(|e| page(503, &e.to_string()))?;
    let Some(c) = stored.and_then(|(_, c)| serde_json::from_str::<Value>(&c?).ok()) else {
        return Err(page(400, "invalid or expired state"));
    };
    let s = |k: &str| c[k].as_str().unwrap_or_default().to_string();
    if binder.is_none_or(|b| super::hex(&sha256(b)) != s("b")) {
        return Err(page(400, "state not bound to this browser"));
    }
    let bad = |why: String| {
        eprintln!("WARN  [aio] auth: oidc: an ID token was refused: {why}");
        page(401, "invalid id_token")
    };
    let claims = match p.exchange(crate::store::now_ms(), code, redirect, &s("v")) {
        Ok(c) => c,
        Err(e) if e.starts_with("oidc_") => return Err(bad(e)),
        Err(e) => {
            eprintln!("WARN  [aio] auth: oidc: {e}");
            return Err(page(502, "token exchange failed"));
        }
    };
    if claims["nonce"] != s("n") {
        return Err(bad("its nonce is not this login's".into()));
    }
    let sub = claims["sub"].as_str().unwrap_or_default();
    let id = account_id(&p.cfg.issuer, sub);
    if id.chars().count() > 256 {
        return Err(bad("its subject is too long for an account id".into()));
    }
    // An email counts only when the provider verified it.
    let email = claims["email"].as_str().filter(|_| claims["email_verified"] == true);
    let store = |e: Refusal| page(503, &e.to_string());
    use super::Refusal;
    let user = match auth.user(&id).map_err(store)? {
        Some(u) => {
            if let Some(e) = email.filter(|e| u.email.as_deref() != Some(e) || !u.verified) {
                auth.set_email(&id, e).map_err(store)?;
                auth.mark_verified(&id).map_err(store)?;
            }
            auth.user(&id).map_err(store)?.unwrap_or(u)
        }
        None => {
            if !p.cfg.signup_setting().unwrap_or(auth.policy().signup) {
                eprintln!(
                    "WARN  [aio] auth: oidc: no account {id:?} and sign-up is off: `ax auth <app> create {id:?}` admits it"
                );
                return Err(page(403, "signup_disabled"));
            }
            let mut shown = claims.clone();
            if email.is_none() {
                shown.as_object_mut().map(|o| o.remove("email"));
            }
            let role = p.cfg.role_of(&shown).map_err(|e| bad(format!("the role rule refused it: {e}")))?;
            auth.create_external(&id, &role, email).map_err(store)?
        }
    };
    if auth.policy().require_verified && !user.verified {
        eprintln!("WARN  [aio] auth: oidc: {id:?} has no verified email: `ax auth <app> verify {id:?}` admits it");
        return Err(page(403, "email_unverified"));
    }
    let app = serde_json::from_value(c["app"].clone()).unwrap_or_default();
    Ok(Landed { user, back: return_path(Some(&s("r"))), clear: binder_cookie("", 0, secure), app })
}
