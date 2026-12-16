//! OpenID Connect configuration, JWKS selection and ID-token verification
//! (kept with the auth/crypto battery): the HTTP flow, discovery cache and
//! accounts glue stay in `aio-rs-core`.
use base64::Engine;
use serde_json::Value;
use std::sync::Arc;

/// A new account's role from its verified claims; an `Err` refuses the login.
type Role = Arc<dyn Fn(&Value) -> Result<String, String> + Send + Sync>;

/// One identity provider (used by `aio::http::Http::oidc`).
#[derive(Clone)]
pub struct Oidc {
    pub issuer: String,
    pub client_id: String,
    /// A confidential client's secret; none for a public (PKCE-only) one.
    pub client_secret: Option<String>,
    role: Option<Role>,
    signup: Option<bool>,
    redirect_uri: Option<String>,
}

impl Oidc {
    pub fn new(issuer: impl Into<String>, client_id: impl Into<String>) -> Self {
        let issuer = issuer.into().trim_end_matches('/').to_string();
        Self { issuer, client_id: client_id.into(), client_secret: None, role: None, signup: None, redirect_uri: None }
    }

    pub fn secret(mut self, s: impl Into<String>) -> Self {
        self.client_secret = Some(s.into());
        self
    }

    /// A new account's role from its claims (default `"user"`); `claims`
    /// holds `email` only when the provider verified it. Existing accounts
    /// keep theirs.
    pub fn role(mut self, f: impl Fn(&Value) -> Result<String, String> + Send + Sync + 'static) -> Self {
        self.role = Some(Arc::new(f));
        self
    }

    /// The configured `redirect_uri`, if any (for the server glue).
    #[doc(hidden)]
    pub fn redirect_uri_configured(&self) -> Option<&str> {
        self.redirect_uri.as_deref()
    }

    /// The configured `signup` override, if any.
    #[doc(hidden)]
    pub fn signup_setting(&self) -> Option<bool> {
        self.signup
    }

    /// The role for claims: the app's rule, or `"user"`.
    #[doc(hidden)]
    pub fn role_of(&self, claims: &Value) -> Result<String, String> {
        match &self.role {
            Some(f) => f(claims),
            None => Ok("user".into()),
        }
    }

    /// May an identity with no account get one at its first sign-in?
    /// Default: the app's own sign-up switch.
    pub fn signup(mut self, open: bool) -> Self {
        self.signup = Some(open);
        self
    }

    /// The `redirect_uri` as registered with the provider, verbatim
    /// (default: this server's `/__aio/auth/oidc/callback` as the request
    /// reached it, https behind TLS or a trusted proxy that says so). It
    /// is sent as it is, so one that isn't an absolute `http(s)://` URL
    /// panics here, at boot, as aio refuses it, never on the provider's page.
    pub fn redirect_uri(mut self, uri: impl Into<String>) -> Self {
        let uri = uri.into();
        let host = uri.strip_prefix("https://").or_else(|| uri.strip_prefix("http://"));
        if !host.is_some_and(|h| !h.is_empty() && !h.starts_with('/') && !uri.chars().any(char::is_whitespace)) {
            panic!(
                "Oidc::redirect_uri({uri:?}): it is sent to the provider as it is, so it must be an absolute http(s) URL, \
                 the callback registered there (\"https://app.example.com/__aio/auth/oidc/callback\"); or leave it out to \
                 derive it from the request"
            );
        }
        self.redirect_uri = Some(uri);
        self
    }
}

/// The account id of `sub` at `issuer`.
pub fn account_id(issuer: &str, sub: &str) -> String {
    let iss = issuer.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
    format!("{}{iss}:{sub}", crate::auth::EXTERNAL_PREFIX)
}

/// Where a sign-in may return: a path on this site, else `/` (no open
/// redirect: no scheme, no `//host`, no `\`, no control character); bytes
/// outside printable ASCII percent-encoded.
pub fn return_path(p: Option<&str>) -> String {
    let Some(p) = p.filter(|p| p.starts_with('/') && !p[1..].starts_with(['/', '\\'])) else { return "/".into() };
    if p.chars().any(char::is_control) {
        return "/".into();
    }
    p.bytes()
        .map(|b| match b {
            b'\\' => "/".into(),
            0x21..=0x7e => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The key a token's `kid` names; a token naming none may use a sole key.
pub fn select<'a>(keys: &'a [Value], kid: Option<&str>) -> Option<&'a Value> {
    match kid {
        Some(kid) => keys.iter().find(|k| k["kid"] == kid),
        None => (keys.len() == 1).then(|| &keys[0]),
    }
}

fn b64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok()
}

/// The header and the signed part of a JWT, and its signature.
fn parts(token: &str) -> Option<(Value, &str, Vec<u8>)> {
    let (signed, sig) = token.rsplit_once('.')?;
    let (h, _) = signed.split_once('.')?;
    Some((serde_json::from_slice(&b64(h)?).ok()?, signed, b64(sig)?))
}

/// Whether `jwk` signed `msg` with `sig` under `alg` (RS256 or ES256).
fn signed_by(jwk: &Value, alg: &str, msg: &[u8], sig: &[u8]) -> bool {
    use ring::signature as s;
    let f = |k: &str| jwk[k].as_str().and_then(b64);
    match (alg, jwk["kty"].as_str()) {
        ("RS256", Some("RSA")) => f("n").zip(f("e")).is_some_and(|(n, e)| {
            s::RsaPublicKeyComponents { n, e }.verify(&s::RSA_PKCS1_2048_8192_SHA256, msg, sig).is_ok()
        }),
        ("ES256", Some("EC")) if jwk["crv"] == "P-256" => f("x").zip(f("y")).is_some_and(|(x, y)| {
            let point = [&[4u8][..], &x, &y].concat();
            s::UnparsedPublicKey::new(&s::ECDSA_P256_SHA256_FIXED, point).verify(msg, sig).is_ok()
        }),
        _ => false,
    }
}

/// An ID token's claims once it is proven (pure: the keys and the time are
/// arguments); else the refusal's code.
pub fn verify(token: &str, issuer: &str, client_id: &str, keys: &[Value], now_ms: i64) -> Result<Value, &'static str> {
    let (header, signed, sig) = parts(token).ok_or("oidc_bad_token")?;
    let alg = header["alg"].as_str().filter(|a| ["RS256", "ES256"].contains(a)).ok_or("oidc_alg_unsupported")?;
    let key = select(keys, header["kid"].as_str()).ok_or("oidc_unknown_kid")?;
    if !signed_by(key, alg, signed.as_bytes(), &sig) {
        return Err("oidc_bad_signature");
    }
    let body = signed.split_once('.').and_then(|(_, p)| b64(p)).ok_or("oidc_bad_token")?;
    let c: Value = serde_json::from_slice(&body).map_err(|_| "oidc_bad_token")?;
    if c["iss"].as_str().map(|i| i.trim_end_matches('/')) != Some(issuer.trim_end_matches('/')) {
        return Err("oidc_bad_iss");
    }
    let aud = &c["aud"];
    let many = aud.as_array().is_some_and(|a| a.len() > 1);
    if !(aud == client_id || aud.as_array().is_some_and(|a| a.iter().any(|x| x == client_id))) {
        return Err("oidc_bad_aud");
    }
    match &c["azp"] {
        Value::Null if many => return Err("oidc_azp_required"),
        Value::Null => {}
        azp if azp != client_id => return Err("oidc_bad_azp"),
        _ => {}
    }
    let at = |k: &str| c[k].as_f64().map(|s| (s * 1000.0) as i64);
    if at("exp").is_none_or(|exp| exp < now_ms) {
        return Err("oidc_expired");
    }
    if ["nbf", "iat"].iter().any(|k| at(k).is_some_and(|t| t > now_ms + 60_000)) {
        return Err("oidc_not_yet_valid");
    }
    if c["sub"].as_str().is_none_or(str::is_empty) {
        return Err("oidc_no_sub");
    }
    Ok(c)
}

/// The HTTP agent for a sign-in request, capability-checked by the host app.
#[cfg(feature = "oidc")]
#[doc(hidden)]
pub type Agent = fn(&'static str, ureq::config::Config) -> ureq::Agent;

/// Without `oidc` no identity provider can be set, so none is served.
#[cfg(all(not(feature = "oidc"), feature = "server"))]
#[doc(hidden)]
pub enum Provider {}

/// What a door answers: status, headers, a text body.
#[cfg(all(not(feature = "oidc"), feature = "server"))]
pub(crate) type Page = (u16, Vec<(String, String)>, String);

#[cfg(feature = "oidc")]
mod flow {
    use super::*;
    use base64::Engine;
    use std::sync::Mutex;

    fn b64_enc(b: &[u8]) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
    }

    #[cfg(feature = "oidc")]
    fn same(a: &str, b: &str) -> bool {
        !a.is_empty() && a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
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
    #[doc(hidden)]
    pub struct Provider {
        pub(crate) cfg: Oidc,
        agent: Agent,
        found: Mutex<Option<(Found, i64)>>,
        keys: Mutex<Option<(Vec<Value>, i64)>>,
        reread: Mutex<i64>,
    }

    fn get(agent: &Agent, url: &str) -> Result<Value, String> {
        let agent = agent(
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
        #[doc(hidden)]
        pub fn new(cfg: Oidc, agent: Agent) -> Self {
            Self { cfg, agent, found: Mutex::default(), keys: Mutex::default(), reread: Mutex::default() }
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
            let d = get(&self.agent, &url)?;
            // OIDC Discovery 4.3: a document for another issuer is not used.
            match d["issuer"].as_str().map(|i| i.trim_end_matches('/')) {
                Some(i) if i != self.cfg.issuer => {
                    return Err(format!(
                        "{url} describes issuer {i:?}, not {:?}: set the issuer it uses",
                        self.cfg.issuer
                    ));
                }
                None => eprintln!("WARN  [aio] auth: {url} names no issuer; the ID token's iss is still checked"),
                _ => {}
            }
            let s = |k: &str| d[k].as_str().map(String::from).ok_or_else(|| format!("{url}: no {k}"));
            let f =
                Found { authorize: s("authorization_endpoint")?, token: s("token_endpoint")?, jwks: s("jwks_uri")? };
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
            let keys = get(&self.agent, jwks)?["keys"].as_array().cloned().unwrap_or_default();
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
            let agent = (self.agent)(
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
        b64_enc(&crate::random::<N>())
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
        crate::hex(&sha256(&format!("aio-oidc-app:{binder}:{port}:{claim}")))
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
        auth: &crate::auth::Auth,
        q: &std::collections::HashMap<String, String>,
        binder: Option<&str>,
        redirect: &str,
        secure: bool,
    ) -> Page {
        let Some(app) = app_of(q) else { return page(400, "port and claim go together: a port, and 64 hex digits") };
        let back = q.get("redirect").map(String::as_str);
        let binder = match (&app, binder, q.get("go")) {
            (None, ..) => nonce::<32>(),
            (Some((port, claim)), Some(b), Some(go)) if same(go, &confirmed_tag(b, *port, claim)) => b.into(),
            (Some((port, claim)), ..) => return confirm(*port, claim, back, secure),
        };
        let now = crate::auth::now_ms();
        let (verifier, n) = (nonce::<32>(), nonce::<16>());
        let carried = serde_json::json!({
            "v": verifier,
            "r": return_path(back),
            "b": crate::hex(&sha256(&binder)),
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
        let o = aio_net::http::CookieOpts {
            path: Some("/__aio/auth/oidc".into()),
            max_age: Some(max_age),
            http_only: true,
            secure,
            same_site: Some(aio_net::http::SameSite::Lax),
            ..Default::default()
        };
        aio_net::http::set_cookie(BINDER, v, &o).unwrap_or_default()
    }

    /// What a callback proved: the account to sign in, and where to go.
    pub(crate) struct Landed {
        pub user: crate::auth::User,
        pub back: String,
        pub clear: String,
        /// An app's sign-in: its loopback port and claim.
        pub app: Option<(u16, String)>,
    }

    /// `GET oidc/callback`: the account the provider vouched for, or the page
    /// that says why not.
    pub(crate) fn callback(
        p: &Provider,
        auth: &crate::auth::Auth,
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
        if binder.is_none_or(|b| crate::hex(&sha256(b)) != s("b")) {
            return Err(page(400, "state not bound to this browser"));
        }
        let bad = |why: String| {
            eprintln!("WARN  [aio] auth: oidc: an ID token was refused: {why}");
            page(401, "invalid id_token")
        };
        let claims = match p.exchange(crate::auth::now_ms(), code, redirect, &s("v")) {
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
        use crate::auth::Refusal;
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
}

#[cfg(feature = "oidc")]
pub use flow::Provider;
#[cfg(feature = "oidc")]
pub(crate) use flow::{BINDER, Landed, Page, callback, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_uri_that_isnt_an_absolute_url_is_refused_at_boot() {
        let ok = Oidc::new("https://id.example", "app").redirect_uri("https://app.example/__aio/auth/oidc/callback");
        assert_eq!(ok.redirect_uri.as_deref(), Some("https://app.example/__aio/auth/oidc/callback"));
        for bad in ["/__aio/auth/oidc/callback", "app.example/cb", "ftp://app.example/cb", "https://", "https:// x"] {
            let r = std::panic::catch_unwind(|| Oidc::new("https://id.example", "app").redirect_uri(bad));
            let why = r.err().and_then(|p| p.downcast::<String>().ok()).unwrap_or_default();
            assert!(why.contains("must be an absolute http(s) URL"), "{bad}: {why}");
        }
    }

    #[test]
    fn a_return_path_never_leaves_the_site() {
        assert_eq!(return_path(Some("/orders/7?x=1")), "/orders/7?x=1");
        for bad in [None, Some(""), Some("https://evil.example/"), Some("//evil.example"), Some("/\\evil"), Some("x")] {
            assert_eq!(return_path(bad), "/", "{bad:?}");
        }
        assert_eq!(return_path(Some("/a\r\nSet-Cookie: x")), "/");
        assert_eq!(return_path(Some("/café a")), "/caf%C3%A9%20a");
        assert_eq!(return_path(Some("/a\\b")), "/a/b");
    }

    #[test]
    fn a_declared_kid_must_match_and_only_a_sole_key_stands_in() {
        let keys = [serde_json::json!({ "kid": "a" }), serde_json::json!({ "kid": "b" })];
        assert_eq!(select(&keys, Some("b")).unwrap()["kid"], "b");
        assert!(select(&keys, Some("c")).is_none());
        assert!(select(&keys, None).is_none(), "two keys: a token must say which");
        assert_eq!(select(&keys[..1], None).unwrap()["kid"], "a");
        assert!(select(&keys[..1], Some("c")).is_none(), "a named kid never falls back");
    }

    #[test]
    fn external_ids_are_issuer_and_subject() {
        assert_eq!(account_id("https://login.example.com/", "AbC"), "oidc:login.example.com:AbC");
        assert_eq!(account_id("http://127.0.0.1:9/realm", "x"), "oidc:127.0.0.1:9/realm:x");
    }
}
