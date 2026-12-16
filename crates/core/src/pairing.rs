//! Pairing profiles, pin proof and the client side of PIN/PAKE pairing; the
//! CPace client, state machine and PIN proof live in the aio-rs-cpace battery
//! crate; the host keeps paths, profiles and links.
pub use aio_cpace::client::{Profile, pair, reached_at, reprove};
pub use aio_cpace::pairing::{Confirmed, OFFER_TTL, PER_ADDRESS, PIN_TTL, Offer, Pairing, Refused, TOTAL, pairing};
#[doc(hidden)]
pub use aio_cpace::pin_proof::proven_root;
pub use aio_cpace::pin_proof::{answer_pin_proof, pin_proof_for, pin_proof_tag, served_cert};

fn refused(status: u16, v: &serde_json::Value) -> std::io::Error {
    let kind = if status == 429 { std::io::ErrorKind::QuotaExceeded } else { std::io::ErrorKind::PermissionDenied };
    std::io::Error::new(kind, format!("pairing refused ({status}): {}", v["error"].as_str().unwrap_or("?")))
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

/// Whether `link`'s server still shows a certificate under its pinned
/// root: `Ok(true)` yes (or no pin to check, or no answer: offline is not
/// a changed certificate), `Ok(false)` it shows another one.
pub async fn pin_holds(link: &crate::sync::Link) -> std::io::Result<bool> {
    aio_cpace::client::pin_holds(&link.addr, link.root.as_deref()).await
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
