//! Pin proof (aio's `/__aio/pin-proof`): an aio client whose pin no longer
//! covers the certificate it sees asks the server to prove it holds the key,
//! on that certificate, before sending it: client → `{nonce, tag =
//! HMAC(key, "…:c:" nonce)}`, server → `{proof = HMAC(key, "…:s:" nonce ":"
//! cert), cert}`. Only a caller that shows the key is answered, so nobody
//! gets material to guess a weak key against.

const PROOF: &str = "aio-pin-proof-v1";

fn hmac_hex(key: &str, msg: &str) -> String {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
    ring::hmac::sign(&k, msg.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Equal tokens, in time that doesn't depend on where they differ. An
/// empty one equals nothing: no key is no key shown (fail closed).
fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && same_bytes(a.as_bytes(), b.as_bytes())
}

fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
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
    if !same(tag, &pin_proof_tag(key, nonce)) {
        return Err((401, "the tag is not this app's key's".into()));
    }
    Ok(serde_json::json!({ "proof": pin_proof_for(key, nonce, cert), "cert": cert }))
}

/// The root `cert` (a [`served_cert`]) names, when `proof` shows the
/// server holds `key` and serves `cert` with the `leaf` this client saw on
/// the same connection (a relayed answer names another one). Pure.
#[doc(hidden)]
pub fn proven_root(key: &str, nonce: &str, proof: &str, cert: &str, leaf: &[u8]) -> Option<String> {
    use base64::Engine;
    const END: &str = "-----END CERTIFICATE-----";
    let (first, root) = cert.split_once(END)?;
    let b64: String = first.trim_start().strip_prefix("-----BEGIN CERTIFICATE-----")?.split_whitespace().collect();
    let shown = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let ok = !leaf.is_empty() && shown == leaf && same(proof, &pin_proof_for(key, nonce, cert));
    Some(root.trim_start().to_string()).filter(|r| ok && r.contains(END))
}

/// The certificate file a server serves, as aio does: the leaf, then its root.
pub fn served_cert(leaf_der: &[u8], root_pem: &str) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(leaf_der);
    let lines: Vec<&str> = b64.as_bytes().chunks(64).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
    format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n{root_pem}", lines.join("\n"))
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
}
