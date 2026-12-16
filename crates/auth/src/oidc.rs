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
