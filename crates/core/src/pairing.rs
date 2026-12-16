//! Pairing profiles, pin proof and the client side of PIN/PAKE pairing; the
//! server's PIN/PAKE state machine lives in the aio-rs-cpace battery crate.
pub use aio_cpace::pairing::{Confirmed, OFFER_TTL, PER_ADDRESS, PIN_TTL, Offer, Pairing, Refused, TOTAL, pairing};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ── The client side ──────────────────────────────────────────────────────

/// What pairing gives a new device (aio's profile).
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Profile {
    pub name: String,
    /// Where it is reached (an exported profile says; pairing knows already).
    #[serde(default)]
    pub host: Option<String>,
    pub port: u16,
    #[serde(default)]
    pub tls: bool,
    /// The root to pin (PEM), when the server speaks TLS.
    #[serde(default)]
    pub cert: Option<String>,
    /// The app's key.
    pub key: String,
}

/// Accepts any certificate (signatures still checked) and keeps the leaf:
/// pairing is what decides whether it is the server's.
#[derive(Debug)]
struct Seen(Mutex<Vec<u8>>, Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for Seen {
    fn verify_server_cert(
        &self,
        leaf: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = leaf.to_vec();
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.1.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.1.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.1.signature_verification_algorithms.supported_schemes()
    }
}

/// A connection to `addr`: TLS if the server speaks it (with the leaf it
/// showed), else plain (CPace then binds to no certificate, on both sides).
async fn connect(addr: &str) -> std::io::Result<(Box<dyn crate::http::Io>, Vec<u8>, String)> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let seen = Arc::new(Seen(Mutex::default(), provider.clone()));
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(seen.clone())
        .with_no_client_auth();
    let host = addr.rsplit_once(':').map_or(addr, |(h, _)| h).trim_matches(['[', ']']).to_string();
    let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(std::io::Error::other)?;
    crate::capabilities::check("pairing", addr)?;
    let tcp = tokio::net::TcpStream::connect(addr).await?;
    let s: Box<dyn crate::http::Io> = match tokio_rustls::TlsConnector::from(Arc::new(cfg)).connect(name, tcp).await {
        Ok(t) => Box::new(t),
        Err(_) => Box::new(tokio::net::TcpStream::connect(addr).await?),
    };
    let leaf = seen.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Ok((s, leaf, host))
}

/// One `POST /__aio/pair` on a fresh connection; the status, the JSON, the leaf seen.
async fn post(addr: &str, body: &serde_json::Value) -> std::io::Result<(u16, serde_json::Value, Vec<u8>)> {
    let (s, leaf, host) = connect(addr).await?;
    let (status, v) = crate::http::request(s, &host, "/__aio/pair", None, Some(body)).await?;
    Ok((status, v, leaf))
}

fn refused(status: u16, v: &serde_json::Value) -> std::io::Error {
    let kind = if status == 429 { std::io::ErrorKind::QuotaExceeded } else { std::io::ErrorKind::PermissionDenied };
    std::io::Error::new(kind, format!("pairing refused ({status}): {}", v["error"].as_str().unwrap_or("?")))
}

/// Pair with the app at `addr` using the PIN it shows. 8 digits: PAKE (the
/// PIN never leaves this device); 6: plain, as aio.
pub async fn pair(addr: &str, pin: &str) -> std::io::Result<Profile> {
    use crate::cpace;
    use serde_json::json;
    let parse = |v: serde_json::Value| {
        serde_json::from_value::<Profile>(v).map_err(|e| std::io::Error::other(format!("pairing: bad profile: {e}")))
    };
    if !pin.bytes().all(|b| b.is_ascii_digit()) || !(pin.len() == 6 || pin.len() == 8) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "a pairing code has 6 or 8 digits"));
    }
    if pin.len() == 6 {
        let (status, v, _) = post(addr, &json!({ "pin": pin })).await?;
        return if status == 200 { parse(v) } else { Err(refused(status, &v)) };
    }
    // The certificate seen goes into the generator: learn it first, then
    // check every connection shows the same one.
    let (_, leaf, _) = connect(addr).await?;
    let fp = cpace::fingerprint(&leaf);
    let sid: [u8; 16] = cpace::random();
    let st = cpace::start(pin, &fp, cpace::random(), sid);
    let (status, v, seen) =
        post(addr, &json!({ "cpace": cpace::SUITE, "sid": cpace::b64(&sid), "Ya": cpace::b64(&st.ya) })).await?;
    if status != 200 {
        return Err(refused(status, &v));
    }
    let bad = || std::io::Error::other("pairing: the answer doesn't verify (a wrong code, or something in between)");
    let (Some(yb), Some(id), Some(adb)) = (cpace::unb64::<32>(&v["Yb"]), v["id"].as_str(), cpace::unb64_vec(&v["ADb"]))
    else {
        return Err(bad());
    };
    if seen != leaf || adb != fp {
        return Err(bad());
    }
    let keys = cpace::finish(&st, &yb, &fp).ok_or_else(bad)?;
    let (status, v, seen) = post(addr, &json!({ "cpace": cpace::SUITE, "id": id, "Ta": cpace::b64(&keys.ta) })).await?;
    if status != 200 {
        return Err(refused(status, &v));
    }
    let tb = cpace::unb64::<64>(&v["Tb"]).ok_or_else(bad)?;
    if seen != leaf || !crate::sync::same_bytes(&tb, &keys.tb) {
        return Err(bad());
    }
    let text = cpace::unb64_vec(&v["box"]).and_then(|b| cpace::open(&keys.isk, &sid, &b)).ok_or_else(bad)?;
    parse(serde_json::from_str(&text).map_err(|_| bad())?)
}

pub use crate::sync::Serving;

fn serving(data: &std::path::Path) -> std::io::Result<Serving> {
    std::fs::read_to_string(data.join("serving.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or_else(
        || {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "the app isn't running, or has no server for other devices: start it, \
                 after giving it one in its aio.toml ([app] mode = \"client-server\", [server] listen = \"0.0.0.0:8100\")",
            )
        },
    )
}

/// The address others reach a server listening on `host` at: this
/// machine's first LAN address for a wildcard, else `host` (pure).
pub fn reached_at(host: Option<&str>, lan: &[std::net::IpAddr]) -> String {
    let host = host.unwrap_or("127.0.0.1");
    let wildcard = host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_unspecified());
    match lan.iter().find(|ip| !ip.is_loopback()) {
        Some(ip) if wildcard => ip.to_string(),
        _ if wildcard => "127.0.0.1".into(),
        _ => host.into(),
    }
}

/// The running app `name`'s profile (aio's `.aioapp`, its JSON as is): host,
/// port, the root to pin, the key. Whoever holds it can connect forever:
/// it is a credential. `true` with it: only this machine can use it.
pub fn local_profile(data: &std::path::Path, name: &str) -> std::io::Result<(serde_json::Value, bool)> {
    let s = serving(data)?;
    let cert = match s.tls {
        true => Some(std::fs::read_to_string(crate::paths::tool_home().join("tls/root.pem"))?),
        false => None,
    };
    let host = reached_at(s.host.as_deref(), &crate::tls::local_addrs());
    let local = host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()) || host == "localhost";
    let p = serde_json::json!({
        "aio": 1, "name": name, "title": name, "host": host, "port": s.port, "tls": s.tls, "cert": cert,
        "key": crate::config::token(data)?,
    });
    Ok((p, local))
}

/// Import a profile (`.aioapp` text) for client mode, as pairing does;
/// where it links to.
pub fn import(data: &std::path::Path, app: &str, text: &str) -> std::io::Result<String> {
    let p: Profile = serde_json::from_str(text)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("not an aio profile: {e}")))?;
    if p.name != app {
        return Err(std::io::Error::other(format!("the profile is of {}, not {app}", p.name)));
    }
    let addr = format!("{}:{}", p.host.as_deref().unwrap_or("127.0.0.1"), p.port);
    crate::paths::private_dir(data)?;
    save(data, &addr, &p)?;
    Ok(addr)
}

/// Ask the app serving from `data` on this machine for a new PIN (8 digits,
/// or 6 when `plain`). It needs the app's key, which only its user can read.
pub async fn mint(data: &std::path::Path, plain: bool) -> std::io::Result<String> {
    let serving = serving(data)?;
    let key = crate::config::token(data)?;
    let addr = format!("127.0.0.1:{}", serving.port);
    let tcp = tokio::net::TcpStream::connect(&addr)
        .await
        .map_err(|e| std::io::Error::new(e.kind(), format!("the app isn't running on {addr}: {e}")))?;
    let s: Box<dyn crate::http::Io> = if serving.tls {
        let root = std::fs::read_to_string(crate::paths::tool_home().join("tls/root.pem"))?;
        let name = rustls::pki_types::ServerName::try_from("127.0.0.1").map_err(std::io::Error::other)?;
        Box::new(tokio_rustls::TlsConnector::from(crate::tls::client(&root)?).connect(name, tcp).await?)
    } else {
        Box::new(tcp)
    };
    let (status, v) =
        crate::http::request(s, "127.0.0.1", "/__aio/pin", Some(&key), Some(&serde_json::json!({ "plain": plain })))
            .await?;
    match v["pin"].as_str() {
        Some(pin) if status == 200 => Ok(pin.to_string()),
        _ => Err(refused(status, &v)),
    }
}

// ── Pin proof (aio's `/__aio/pin-proof`) ─────────────────────────────────────
//
// An aio client whose pin no longer covers the certificate it sees asks the
// server to prove it holds the key, on that certificate, before sending it:
// client → {nonce, tag = HMAC(key, "…:c:" nonce)}, server → {proof =
// HMAC(key, "…:s:" nonce ":" cert), cert}. Only a caller that shows the key
// is answered, so nobody gets material to guess a weak key against. aio-rs's
// clients pin the root, so a new leaf needs no proof; a new root does
// ([`reprove`]), unless `[client] strict_pin` refuses it outright.

const PROOF: &str = "aio-pin-proof-v1";

fn hmac_hex(key: &str, msg: &str) -> String {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
    ring::hmac::sign(&k, msg.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// What a client sends beside its nonce: it holds the key.
pub fn pin_proof_tag(key: &str, nonce: &str) -> String {
    hmac_hex(key, &format!("{PROOF}:c:{nonce}"))
}

/// What the server answers: it holds the key, and serves `cert` (compared
/// without whitespace: PEM line breaks carry nothing).
pub fn pin_proof_for(key: &str, nonce: &str, cert: &str) -> String {
    let cert: String = cert.split_whitespace().collect();
    hmac_hex(key, &format!("{PROOF}:s:{nonce}:{cert}"))
}

/// The answer to one `POST /__aio/pin-proof` body: `{proof, cert}`, or the
/// status and why (401: a tag that isn't this key's). Pure.
pub fn answer_pin_proof(body: &[u8], key: &str, cert: &str) -> Result<serde_json::Value, (u16, String)> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| (400, "invalid request".to_string()))?;
    let nonce = v["nonce"].as_str().filter(|n| {
        (32..=128).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    });
    let Some(nonce) = nonce else { return Err((400, "nonce must be 32–128 lowercase hex characters".into())) };
    let Some(tag) = v["tag"].as_str() else { return Err((400, "tag must be a string".into())) };
    if !crate::sync::same(tag, &pin_proof_tag(key, nonce)) {
        return Err((401, "the tag is not this app's key's".into()));
    }
    Ok(serde_json::json!({ "proof": pin_proof_for(key, nonce, cert), "cert": cert }))
}

/// The root `cert` (a [`served_cert`]) names, when `proof` shows the
/// server holds `key` and serves `cert` with the `leaf` this client saw on
/// the same connection (a relayed answer names another one). Pure.
fn proven_root(key: &str, nonce: &str, proof: &str, cert: &str, leaf: &[u8]) -> Option<String> {
    use base64::Engine;
    const END: &str = "-----END CERTIFICATE-----";
    let (first, root) = cert.split_once(END)?;
    let b64: String = first.trim_start().strip_prefix("-----BEGIN CERTIFICATE-----")?.split_whitespace().collect();
    let shown = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let ok = !leaf.is_empty() && shown == leaf && crate::sync::same(proof, &pin_proof_for(key, nonce, cert));
    Some(root.trim_start().to_string()).filter(|r| ok && r.contains(END))
}

/// Ask the server at `addr`, whose certificate its pin no longer covers,
/// to prove it holds `key` (aio's `/__aio/pin-proof`), before the key is
/// sent: the HMAC only the key's holder makes over a fresh nonce and the
/// certificate it serves. The root to pin from now on, or why not. A weak
/// key is refused unsent: its tag would let whoever answers guess it offline.
pub async fn reprove(addr: &str, key: &str) -> std::io::Result<String> {
    let no = |why: &str| std::io::Error::new(std::io::ErrorKind::PermissionDenied, why.to_string());
    if crate::config::weak_token(key) {
        return Err(no("the app's key is weak, so it can't prove itself to a changed certificate"));
    }
    let (s, leaf, host) = connect(addr).await?;
    if leaf.is_empty() {
        return Err(no("the server no longer speaks TLS"));
    }
    let nonce: String = crate::random_bytes::<32>().iter().map(|b| format!("{b:02x}")).collect();
    let body = serde_json::json!({ "nonce": nonce, "tag": pin_proof_tag(key, &nonce) });
    let (status, v) = crate::http::request(s, &host, "/__aio/pin-proof", None, Some(&body)).await?;
    let (proof, cert) = (v["proof"].as_str().unwrap_or_default(), v["cert"].as_str().unwrap_or_default());
    match status {
        200 => proven_root(key, &nonce, proof, cert, &leaf).ok_or_else(|| no("its proof doesn't verify")),
        _ => Err(no(&format!("it could not prove it holds the app's key ({status})"))),
    }
}

/// Whether `link`'s server still shows a certificate under its pinned
/// root: `Ok(true)` yes (or no pin to check, or no answer: offline is not
/// a changed certificate), `Ok(false)` it shows another one.
pub async fn pin_holds(link: &crate::sync::Link) -> std::io::Result<bool> {
    let Some(root) = &link.root else { return Ok(true) };
    let host = link.addr.rsplit_once(':').map_or(&*link.addr, |(h, _)| h).trim_matches(['[', ']']).to_string();
    let name = rustls::pki_types::ServerName::try_from(host).map_err(std::io::Error::other)?;
    let wait = Duration::from_secs(5);
    let Ok(Ok(tcp)) = tokio::time::timeout(wait, tokio::net::TcpStream::connect(&link.addr)).await else {
        return Ok(true);
    };
    let tls = tokio_rustls::TlsConnector::from(crate::tls::client(root)?);
    match tokio::time::timeout(wait, tls.connect(name, tcp)).await {
        Ok(Err(e)) => Ok(!e
            .get_ref()
            .and_then(|e| e.downcast_ref::<rustls::Error>())
            .is_some_and(|e| matches!(e, rustls::Error::InvalidCertificate(_)))),
        _ => Ok(true),
    }
}

/// The certificate file a server serves, as aio does: the leaf, then its root.
pub fn served_cert(leaf_der: &[u8], root_pem: &str) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(leaf_der);
    let lines: Vec<&str> = b64.as_bytes().chunks(64).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
    format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n{root_pem}", lines.join("\n"))
}

/// Keep what pairing gave, for client mode: `data/paired.json` (0600).
pub fn save(data: &std::path::Path, addr: &str, p: &Profile) -> std::io::Result<()> {
    let host = addr.rsplit_once(':').map_or(addr, |(h, _)| h);
    let link = crate::sync::Link { addr: format!("{host}:{}", p.port), token: p.key.clone(), root: p.cert.clone() };
    crate::connect::keep(data, link)
}

/// The link pairing saved in `data`, if any.
pub fn saved(data: &std::path::Path) -> Option<crate::sync::Link> {
    crate::connect::saved(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_proof_answers_only_a_key_holder_on_the_served_cert() {
        let (key, nonce, cert) =
            ("k".repeat(32), "ab".repeat(16), "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n");
        let body = |tag: &str| serde_json::json!({ "nonce": nonce, "tag": tag }).to_string().into_bytes();
        let ok = answer_pin_proof(&body(&pin_proof_tag(&key, &nonce)), &key, cert).unwrap();
        assert_eq!(ok["cert"], cert);
        assert_eq!(ok["proof"], pin_proof_for(&key, &nonce, cert));
        // Line breaks carry nothing; another cert or key is another proof.
        assert_eq!(pin_proof_for(&key, &nonce, cert), pin_proof_for(&key, &nonce, &cert.replace('\n', "\r\n")));
        assert_ne!(pin_proof_for(&key, &nonce, cert), pin_proof_for(&key, &nonce, "other"));
        assert_ne!(pin_proof_tag(&key, &nonce), pin_proof_tag("other", &nonce));
        assert_eq!(answer_pin_proof(&body(&pin_proof_tag("wrong", &nonce)), &key, cert).unwrap_err().0, 401);
        for bad in [
            serde_json::json!({ "nonce": "AB".repeat(16), "tag": "x" }),
            serde_json::json!({ "nonce": "ab", "tag": "x" }),
            serde_json::json!({ "nonce": "a:".repeat(16), "tag": "x" }),
            serde_json::json!({ "nonce": nonce }),
        ] {
            assert_eq!(answer_pin_proof(bad.to_string().as_bytes(), &key, cert).unwrap_err().0, 400, "{bad}");
        }
        assert_eq!(answer_pin_proof(b"not json", &key, cert).unwrap_err().0, 400);
        // The client's side: the root is taken only from a proof of the key
        // over the leaf this connection saw.
        let leaf = [1u8, 2, 3, 4];
        let root = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        let served = served_cert(&leaf, root);
        let proof = pin_proof_for(&key, &nonce, &served);
        assert_eq!(proven_root(&key, &nonce, &proof, &served, &leaf).as_deref(), Some(root));
        assert_eq!(proven_root(&key, &nonce, &proof, &served, &[9]), None, "a relayed answer names another leaf");
        assert_eq!(proven_root("other", &nonce, &proof, &served, &leaf), None, "only the key's holder");
        assert_eq!(proven_root(&key, &nonce, &pin_proof_for(&key, "n2", &served), &served, &leaf), None, "a replay");
        let pem = served_cert(&[1, 2, 3], "ROOT\n");
        assert_eq!(pem, "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\nROOT\n");
    }

    #[test]
    fn a_profile_names_where_others_reach_the_app() {
        let lan: Vec<std::net::IpAddr> = vec![[127, 0, 0, 1].into(), [192, 168, 1, 20].into()];
        assert_eq!(reached_at(Some("0.0.0.0"), &lan), "192.168.1.20");
        assert_eq!(reached_at(Some("::"), &lan), "192.168.1.20");
        assert_eq!(reached_at(Some("0.0.0.0"), &lan[..1]), "127.0.0.1");
        assert_eq!(reached_at(Some("10.0.0.5"), &lan), "10.0.0.5");
        assert_eq!(reached_at(None, &lan), "127.0.0.1");
    }

    #[test]
    fn an_exported_profile_imports_as_a_pairing() {
        let (server, client) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let serving = Serving { port: 8443, tls: false, host: Some("10.0.0.5".into()) };
        std::fs::write(server.path().join("serving.json"), serde_json::to_string(&serving).unwrap()).unwrap();
        std::fs::write(server.path().join("sync.token"), "k".repeat(40)).unwrap();
        let (p, local) = local_profile(server.path(), "todo").unwrap();
        assert!(!local);
        assert_eq!(
            (p["aio"].as_u64(), p["host"].as_str(), p["port"].as_u64()),
            (Some(1), Some("10.0.0.5"), Some(8443))
        );
        assert_eq!(
            (p["tls"].as_bool(), p["cert"].is_null(), p["key"].as_str()),
            (Some(false), true, Some(&*"k".repeat(40)))
        );
        let e = import(client.path(), "notes", &p.to_string()).unwrap_err();
        assert!(e.to_string().contains("of todo, not notes"), "{e}");
        assert!(import(client.path(), "todo", "{}").is_err());
        assert_eq!(import(client.path(), "todo", &p.to_string()).unwrap(), "10.0.0.5:8443");
        let link = saved(client.path()).unwrap();
        assert_eq!((link.addr.as_str(), link.token.len(), link.root), ("10.0.0.5:8443", 40, None));
        let (_, local) = {
            let s = Serving { host: Some("127.0.0.1".into()), ..serving };
            std::fs::write(server.path().join("serving.json"), serde_json::to_string(&s).unwrap()).unwrap();
            local_profile(server.path(), "todo").unwrap()
        };
        assert!(local, "a loopback app's profile works here only");
    }

}
