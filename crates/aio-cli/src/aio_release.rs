//! `ax release <app> --aio-key <file>`: the port's release also as aio's
//! own (aio 1.0.28's `aio ship`, manifest format 3), signed with the aio
//! app's key, so the aio app's updater offers and installs its port as a
//! newer version of itself. Laid out in `<dir>/aio/<channel>/`, the tree an
//! aio app's `updates.source` points at: `<os>-<arch>.json` (aio's words:
//! `linux`, `windows`, `darwin`; `x86_64`, `aarch64`) beside the artifact.
use aio::update as up;
use base64::Engine;
use std::path::{Path, PathBuf};

/// aio's persistence layout (its `PERSIST_SCHEMA_VERSION`): the one a port
/// writes in `aio_kv`.
const AIO_SCHEMA: u32 = 1;

/// An aio release signing key (`aio ship keygen`'s file:
/// `{"privateKey": JWK, "publicKey": JWK}`, Ed25519).
pub struct Key {
    /// As PKCS#8 v2, which `aio::update::sign_with` takes.
    pkcs8: Vec<u8>,
    /// The public JWK, as the file holds it: what an install pinned.
    public: aio::serde_json::Value,
}

/// The key in `file`.
pub fn key(file: &Path) -> Result<Key, String> {
    let say = |why: String| format!("--aio-key {}: {why}", file.display());
    let text = std::fs::read_to_string(file).map_err(|e| say(e.to_string()))?;
    let v: aio::serde_json::Value = aio::serde_json::from_str(&text).map_err(|e| say(format!("not JSON ({e})")))?;
    let jwk = |k: &str, f: &str| -> Result<[u8; 32], String> {
        let s = v[k][f].as_str().ok_or_else(|| say(format!("no {k}.{f}: not an aio signing key (aio ship keygen)")))?;
        let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).map_err(|e| say(format!("{k}.{f}: {e}")))?;
        b.try_into().map_err(|_| say(format!("{k}.{f}: not 32 bytes")))
    };
    if v["privateKey"]["crv"] != "Ed25519" || v["publicKey"]["x"] != v["privateKey"]["x"] {
        return Err(say("not an Ed25519 key pair (aio ship keygen makes one)".into()));
    }
    let (seed, public) = (jwk("privateKey", "d")?, jwk("publicKey", "x")?);
    let key = Key { pkcs8: pkcs8(&seed, &public), public: v["publicKey"].clone() };
    up::sign_with(&key.pkcs8, b"").map_err(|_| say("its private half isn't its public one's".into()))?;
    Ok(key)
}

/// An Ed25519 seed and its public key as PKCS#8 v2 (RFC 8410) (pure).
fn pkcs8(seed: &[u8; 32], public: &[u8; 32]) -> Vec<u8> {
    let head = [0x30, 0x53, 0x02, 0x01, 0x01, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
    [&head[..], seed, &[0xa1, 0x23, 0x03, 0x21, 0x00], public].concat()
}

/// A release as aio's manifest names it.
pub struct Release<'a> {
    /// The aio app's appId (`[app] port_of`).
    pub name: &'a str,
    pub version: &'a str,
    pub channel: &'a str,
    /// How an aio install takes it: `appimage`, `binary`, `electron-zip`.
    pub target: &'a str,
    /// aio's words for the platform (`linux`, `x86_64`).
    pub os: &'a str,
    pub arch: &'a str,
    /// The artifact's file, beside the manifest.
    pub file: &'a str,
    pub sha256: &'a str,
    pub size: u64,
    pub min_from: Option<&'a str>,
    pub data: &'a up::Contract,
    pub notes: &'a str,
    pub released_at: &'a str,
    pub commit: Option<&'a str>,
}

/// What aio's signature covers (its `manifestCore`): these fields in this
/// order, as `JSON.stringify` writes them (serde_json writes a string as it
/// does) (pure).
pub fn core(r: &Release) -> String {
    let s = |v: &str| aio::serde_json::to_string(v).expect("a string");
    format!(
        r#"{{"v":3,"name":{},"version":{},"sha256":{},"size":{},"channel":{},"target":{},"os":{},"arch":{},"url":{},"minFrom":{},"data":{},"notes":{},"releasedAt":{},"buildNumber":null,"commit":{}}}"#,
        s(r.name),
        s(r.version),
        s(r.sha256),
        r.size,
        s(r.channel),
        s(r.target),
        s(r.os),
        s(r.arch),
        s(r.file),
        s(r.min_from.unwrap_or_default()),
        s(&data(r.data)),
        s(r.notes),
        s(r.released_at),
        s(r.commit.unwrap_or_default()),
    )
}

/// aio's `canonicalData`: `{"schema":1,"cells":[[id, version, migratesFrom]…]}`
/// by id. A cell migrates from its own version only: what aio offers is
/// then never data the port's boot would refuse (pure).
fn data(c: &up::Contract) -> String {
    let cells: Vec<(&str, u32, u32)> = c.cells.iter().map(|(id, v)| (id.as_str(), *v, *v)).collect();
    let cells = aio::serde_json::to_string(&cells).expect("plain data");
    format!(r#"{{"schema":{AIO_SCHEMA},"cells":{cells}}}"#)
}

/// The signed manifest of `r`, as aio's `ship` writes it (pure but for the
/// signature).
pub fn manifest(r: &Release, key: &Key) -> Result<aio::serde_json::Value, String> {
    let signature = up::sign_with(&key.pkcs8, core(r).as_bytes()).map_err(|e| e.to_string())?;
    // aio decodes it with `atob`: standard base64, padded (sign_with's).
    let cells: aio::serde_json::Map<_, _> = r
        .data
        .cells
        .iter()
        .map(|(id, v)| (id.clone(), aio::serde_json::json!({ "version": v, "migratesFrom": v })))
        .collect();
    let mut m = aio::serde_json::json!({
        "manifestVersion": 3,
        "name": r.name,
        "version": r.version,
        "sha256": r.sha256,
        "size": r.size,
        "channel": r.channel,
        "target": r.target,
        "platform": { "os": r.os, "arch": r.arch },
        "url": r.file,
        "releasedAt": r.released_at,
        "notes": r.notes,
        "data": { "schema": AIO_SCHEMA, "cells": cells },
        "signature": signature,
        "publicKey": key.public,
    });
    if let Some(min) = r.min_from {
        m["minFrom"] = min.into();
    }
    if let Some(c) = r.commit {
        m["commit"] = c.into();
    }
    Ok(m)
}

/// aio's binary name for a title (its `slugify`, aio's `binaryName`):
/// lowercase, each run of other characters one dash. aio spells a
/// non-ASCII title with a hash: that one is given (`--aio-binary`).
pub fn binary_name(title: &str) -> Result<String, String> {
    if !title.is_ascii() {
        return Err(format!("--aio-key: \"{title}\" isn't ASCII: give aio's binary name, --aio-binary <name>"));
    }
    let lower = title.to_ascii_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    Ok(if words.is_empty() { "myapp".into() } else { words.join("-") })
}

/// aio's words for a platform: its `Deno.build.os` and `.arch`.
pub fn platform(os: &str, arch: &str) -> (&'static str, &'static str) {
    let os = match os {
        "macos" => "darwin",
        "windows" => "windows",
        _ => "linux",
    };
    (os, if arch == "aarch64" { "aarch64" } else { "x86_64" })
}

/// Lay `artifact` out in `out` beside its manifest for `target`, from the
/// aio-rs release `rel` (its version, channel, data, notes, time): the files.
pub fn lay_out(
    rel: &up::Release,
    aio_app: &str,
    (artifact, target): (&Path, &str),
    out: &Path,
    key: &Key,
) -> Result<Vec<PathBuf>, String> {
    let bytes = std::fs::read(artifact).map_err(|e| format!("{}: {e}", artifact.display()))?;
    let file = artifact.file_name().and_then(|f| f.to_str()).ok_or("bad artifact name")?;
    let (os, arch) = platform(&rel.os, &rel.arch);
    let sha = crate::release::sha256_hex(&bytes);
    let m = manifest(
        &Release {
            name: aio_app,
            version: &rel.version,
            channel: &rel.channel,
            target,
            os,
            arch,
            file,
            sha256: &sha,
            size: bytes.len() as u64,
            min_from: rel.min_from.as_deref(),
            data: &rel.data,
            notes: &rel.notes,
            released_at: &rel.released_at,
            commit: rel.commit.as_deref(),
        },
        key,
    )?;
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // A folder install reads its kind's manifest (aio's `kindManifestUrl`).
    let kind = if target == "electron-zip" { ".electron-zip" } else { "" };
    let (to, json) = (out.join(file), out.join(format!("{os}-{arch}{kind}.json")));
    std::fs::write(&to, &bytes).map_err(|e| format!("{}: {e}", to.display()))?;
    let text = aio::serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
    aio::paths::write_atomic(&json, format!("{text}\n").as_bytes(), false).map_err(|e| e.to_string())?;
    Ok(vec![json, to])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8032's first test key, as an aio key file holds it.
    pub fn rfc_key(dir: &Path) -> PathBuf {
        let b = |h: &str| {
            let v: Vec<u8> = (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect();
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v)
        };
        let d = b("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let x = b("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let p = dir.join("key.json");
        let pair = aio::serde_json::json!({
            "privateKey": { "kty": "OKP", "crv": "Ed25519", "d": d, "x": x, "key_ops": ["sign"], "ext": true },
            "publicKey": { "kty": "OKP", "crv": "Ed25519", "x": x, "key_ops": ["verify"], "ext": true },
        });
        std::fs::write(&p, pair.to_string()).unwrap();
        p
    }

    fn release(data: &up::Contract) -> Release<'_> {
        Release {
            name: "ex-notes",
            version: "1.3.0",
            channel: "prod",
            target: "appimage",
            os: "linux",
            arch: "x86_64",
            file: "notes-1.3.0-x86_64.AppImage",
            sha256: "ab",
            size: 42,
            min_from: None,
            data,
            notes: "line \"one\"\n\u{1}é",
            released_at: "2026-11-30T10:00:00.000Z",
            commit: None,
        }
    }

    #[test]
    fn the_core_is_aios_bytes() {
        let data = up::Contract { schema: 3, cells: [("notes".into(), 2), ("a".into(), 1)].into() };
        assert_eq!(
            core(&release(&data)),
            r#"{"v":3,"name":"ex-notes","version":"1.3.0","sha256":"ab","size":42,"channel":"prod","target":"appimage","os":"linux","arch":"x86_64","url":"notes-1.3.0-x86_64.AppImage","minFrom":"","data":"{\"schema\":1,\"cells\":[[\"a\",1,1],[\"notes\",2,2]]}","notes":"line \"one\"\n\u0001é","releasedAt":"2026-11-30T10:00:00.000Z","buildNumber":null,"commit":""}"#
        );
    }

    /// aio's own checks of a manifest laid out here (`AIO_DENO_SRC`: aio's
    /// `src`, as the compat tests take it): parsed, its signature and
    /// claims verified by `verifyShipManifest`, its version read off the
    /// port's `--version` line, and the data gate passed for its cells.
    #[test]
    fn aio_verifies_and_offers_a_ports_release() {
        let Some(src) = std::env::var_os("AIO_DENO_SRC") else {
            return eprintln!("skipped: set AIO_DENO_SRC to aio's src (and put deno on PATH) to check against aio");
        };
        let d = tempfile::tempdir().unwrap();
        let k = key(&rfc_key(d.path())).unwrap();
        let artifact = d.path().join("notes");
        std::fs::write(&artifact, b"the port").unwrap();
        let rel = up::Release {
            format: up::FORMAT,
            id: "notes".into(),
            version: "1.3.0".into(),
            channel: "prod".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            file: "notes".into(),
            sha256: String::new(),
            size: 0,
            released_at: "2026-11-30T10:00:00.000Z".into(),
            notes: "the port \"é\"".into(),
            data: up::Contract { schema: 3, cells: [("notes".into(), 2)].into() },
            roster: None,
            min_from: Some("1.0.0".into()),
            commit: Some("abc1234".into()),
        };
        let out = d.path().join("aio/prod");
        let laid = lay_out(&rel, "ex-notes", (&artifact, "binary"), &out, &k).unwrap();
        assert_eq!(laid, [out.join("linux-x86_64.json"), out.join("notes")]);
        let script = r#"
const [src, file, bytes] = Deno.args;
const ship = await import(`file://${src}/build/ship.ts`);
const check = await import(`file://${src}/server/updates-check.ts`);
const core = await import(`file://${src}/server/updates-core.ts`);
const got = check.parseShipManifest(await Deno.readTextFile(file), file);
if (!got.ok) throw new Error(got.error);
const m = got.manifest;
const v = await ship.verifyShipManifest(await Deno.readFile(bytes), m, {
  name: "ex-notes", channel: "prod", key: m.publicKey, platform: { os: "linux", arch: "x86_64" },
});
const d = core.decide({
  current: "1.2.0", manifest: m, local: { schema: 1, store: true, cells: { notes: 2 } },
  canInstall: ["binary"], installedTarget: "binary",
});
// aio 1.0.28 holds a staged build to the version its `--version` reports;
// 1.0.27 asks only that it exits 0 (no reportedVersions to ask).
const versions = typeof core.reportedVersions === "function" ? core.reportedVersions("ex-notes 1.3.0") : null;
console.log(JSON.stringify({ verified: v, versions, decided: d.kind }));
"#;
        std::fs::write(d.path().join("check.ts"), script).unwrap();
        let src = PathBuf::from(src);
        let run = std::process::Command::new("deno")
            .args(["run", "--quiet", "--no-lock", "-A"])
            .arg(format!("--config={}", src.join("../deno.json").display()))
            .arg(d.path().join("check.ts"))
            .arg(&src)
            .args([out.join("linux-x86_64.json"), out.join("notes")])
            .output()
            .expect("deno runs");
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{said}{}", String::from_utf8_lossy(&run.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_str(said.trim()).unwrap();
        assert_eq!(v["verified"]["ok"], true, "{v}");
        // `ex-notes 1.3.0`, what the port prints, is the version (aio 1.0.28+).
        assert!(v["versions"].is_null() || v["versions"] == aio::serde_json::json!(["1.3.0"]), "{v}");
        assert_eq!(v["decided"], "offer", "{v}");
    }

    /// aio's `slugify`: "ex-updates", "My  Notes!" → "my-notes", "" → "myapp".
    #[test]
    fn the_binary_is_named_as_aio_names_it() {
        assert_eq!(binary_name("ex-updates").unwrap(), "ex-updates");
        assert_eq!(binary_name("My  Notes!").unwrap(), "my-notes");
        assert_eq!(binary_name("--").unwrap(), "myapp");
        assert!(binary_name("Über").unwrap_err().contains("--aio-binary"));
    }

    #[test]
    fn a_key_signs_as_rfc_8032_says() {
        let d = tempfile::tempdir().unwrap();
        let k = key(&rfc_key(d.path())).unwrap();
        // RFC 8032 7.1, TEST 1: the empty message's signature.
        let sig = base64::engine::general_purpose::STANDARD.decode(up::sign_with(&k.pkcs8, b"").unwrap()).unwrap();
        assert!(sig.starts_with(&[0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72]), "{sig:x?}");
        // A public half that isn't the private one's: refused.
        let mut v: aio::serde_json::Value =
            aio::serde_json::from_slice(&std::fs::read(d.path().join("key.json")).unwrap()).unwrap();
        v["publicKey"]["x"] = v["privateKey"]["d"].clone();
        std::fs::write(d.path().join("bad.json"), v.to_string()).unwrap();
        assert!(key(&d.path().join("bad.json")).err().unwrap().contains("not an Ed25519 key pair"));
        std::fs::write(d.path().join("pub.json"), r#"{"publicKey":{"kty":"OKP"}}"#).unwrap();
        assert!(key(&d.path().join("pub.json")).is_err());
    }
}
