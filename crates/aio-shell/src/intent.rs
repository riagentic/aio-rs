//! Android's other apps and system services, reached as Android does:
//! another app's activity started for its result ([`start`]: a wallet's
//! key vault, a payment app, a document scanner), a permission the app
//! names asked at run time ([`request_permissions`]), and a content
//! provider read ([`query`]). The activity's own `onActivityResult` routes
//! the answers, so an app replaces no template file for them. What the APK
//! must declare is in `aio.toml`: `[build.android] permissions` and
//! `queries`.
//!
//! The types build and test on every OS; off Android each call answers
//! `Unsupported`, so an app's code needs no `cfg`.
//!
//! ```no_run
//! # async fn f() -> std::io::Result<()> {
//! use aio_shell::intent::{Extra, Intent};
//! let ask = Intent::new("com.example.vault.ACTION_SIGN")
//!     .package("com.example.vault")
//!     .extra("token", Extra::Long(7))
//!     .extra("message", Extra::Bytes(b"hello".to_vec()));
//! let got = aio_shell::intent::start(&ask).await?;
//! if got.ok() {
//!     let signature = got.extras.iter().find(|(k, _)| k == "signature");
//! }
//! # Ok(()) }
//! ```
// What crosses to the activity is only used on Android; tested everywhere.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]
use aio::serde_json::{Value, json};
use base64::Engine;
use std::io;

/// A value an intent carries (`Intent.putExtra`), or a result gives back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extra {
    Str(String),
    Int(i32),
    Long(i64),
    Bool(bool),
    Bytes(Vec<u8>),
    Strs(Vec<String>),
    Longs(Vec<i64>),
    /// An `android.net.Uri`.
    Uri(String),
    Uris(Vec<String>),
    /// A list of `Bundle`s (`putParcelableArrayListExtra`), each its extras.
    Bundles(Vec<Vec<(String, Extra)>>),
    /// In a result only: a value of a type none of the above carries, as
    /// its Java class and `toString()`. Never sent.
    Other(String),
}

/// What to start: an action, and where it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    /// `Intent.setAction`: `"android.intent.action.VIEW"`, or the other
    /// app's own (`"com.example.vault.ACTION_SIGN"`).
    pub action: String,
    /// `Intent.setPackage`: only this app may answer. Android 11 and later
    /// sees another app only when the APK names it: `[build.android] queries`.
    pub package: Option<String>,
    /// With `package`, the activity's class (`Intent.setClassName`).
    pub class: Option<String>,
    /// `Intent.setData`: a URI.
    pub data: Option<String>,
    pub extras: Vec<(String, Extra)>,
}

impl Intent {
    pub fn new(action: impl Into<String>) -> Self {
        Self { action: action.into(), ..Self::default() }
    }

    pub fn package(mut self, package: impl Into<String>) -> Self {
        self.package = Some(package.into());
        self
    }

    pub fn class(mut self, class: impl Into<String>) -> Self {
        self.class = Some(class.into());
        self
    }

    pub fn data(mut self, uri: impl Into<String>) -> Self {
        self.data = Some(uri.into());
        self
    }

    pub fn extra(mut self, name: impl Into<String>, value: Extra) -> Self {
        self.extras.push((name.into(), value));
        self
    }

    /// As the activity reads it (`aio.rt.Host.startFor`).
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "action": self.action,
            "package": self.package,
            "class": self.class,
            "data": self.data,
            "extras": extras_json(&self.extras),
        })
    }
}

/// What the started activity answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityResult {
    /// Its result code: [`ActivityResult::OK`], `0` when cancelled (also by
    /// Back), or the other app's own.
    pub code: i32,
    /// The result intent's data URI.
    pub data: Option<String>,
    pub extras: Vec<(String, Extra)>,
    /// The result's extras as Android parcels them (`Parcel.marshall` of
    /// the `Bundle`), when they hold what this app has no class for (the
    /// other app's own `Parcelable`): then `extras` is empty and the app
    /// reads the bytes itself. Empty otherwise.
    pub raw: Vec<u8>,
}

impl ActivityResult {
    /// `Activity.RESULT_OK`.
    pub const OK: i32 = -1;

    pub fn ok(&self) -> bool {
        self.code == Self::OK
    }

    /// From the activity's answer (`aio.rt.Host.result`'s JSON; none: no
    /// result intent).
    pub(crate) fn from_json(code: i32, said: Option<&str>) -> io::Result<Self> {
        let Some(said) = said else { return Ok(Self { code, ..Self::default() }) };
        let v: Value = aio::serde_json::from_str(said).map_err(io::Error::other)?;
        let raw = match v["raw"].as_str() {
            Some(r) => b64().decode(r).map_err(io::Error::other)?,
            None => vec![],
        };
        Ok(Self { code, data: v["data"].as_str().map(String::from), extras: extras_of(&v["extras"])?, raw })
    }
}

fn b64() -> &'static base64::engine::GeneralPurpose {
    &base64::engine::general_purpose::STANDARD
}

/// Extras as JSON: each `{"k": name, "t": type letter, "v": value}` (pure).
fn extras_json(extras: &[(String, Extra)]) -> Value {
    let one = |(k, e): &(String, Extra)| {
        let (t, v) = match e {
            Extra::Str(s) => ("s", json!(s)),
            Extra::Int(n) => ("i", json!(n)),
            Extra::Long(n) => ("l", json!(n)),
            Extra::Bool(b) => ("b", json!(b)),
            Extra::Bytes(b) => ("y", json!(b64().encode(b))),
            Extra::Strs(s) => ("S", json!(s)),
            Extra::Longs(n) => ("L", json!(n)),
            Extra::Uri(u) => ("u", json!(u)),
            Extra::Uris(u) => ("U", json!(u)),
            Extra::Bundles(b) => ("B", b.iter().map(|x| extras_json(x)).collect()),
            Extra::Other(o) => ("o", json!(o)),
        };
        json!({ "k": k, "t": t, "v": v })
    };
    extras.iter().map(one).collect()
}

/// [`extras_json`], read back (pure): a value that is not what its type
/// letter says is an error, never dropped.
fn extras_of(v: &Value) -> io::Result<Vec<(String, Extra)>> {
    let bad =
        |k: &str| io::Error::new(io::ErrorKind::InvalidData, format!("the extra {k:?} is not what its type says"));
    let mut out = vec![];
    for e in v.as_array().map(Vec::as_slice).unwrap_or_default() {
        let (k, v) = (e["k"].as_str().unwrap_or_default(), &e["v"]);
        let strs = || v.as_array()?.iter().map(|s| s.as_str().map(String::from)).collect::<Option<Vec<_>>>();
        let got = match e["t"].as_str().unwrap_or_default() {
            "s" => v.as_str().map(|s| Extra::Str(s.into())),
            "i" => v.as_i64().and_then(|n| i32::try_from(n).ok()).map(Extra::Int),
            "l" => v.as_i64().map(Extra::Long),
            "b" => v.as_bool().map(Extra::Bool),
            "y" => v.as_str().and_then(|s| b64().decode(s).ok()).map(Extra::Bytes),
            "S" => strs().map(Extra::Strs),
            "L" => v.as_array().and_then(|a| a.iter().map(Value::as_i64).collect()).map(Extra::Longs),
            "u" => v.as_str().map(|s| Extra::Uri(s.into())),
            "U" => strs().map(Extra::Uris),
            "B" => match v.as_array() {
                Some(a) => Some(Extra::Bundles(a.iter().map(extras_of).collect::<io::Result<_>>()?)),
                None => None,
            },
            _ => v.as_str().map(|s| Extra::Other(s.into())),
        };
        out.push((k.to_string(), got.ok_or_else(|| bad(k))?));
    }
    Ok(out)
}

#[cfg(not(target_os = "android"))]
fn only_android<T>(what: &str) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, format!("{what} is Android's: nothing to ask on this OS")))
}

/// Start another app's activity and wait for its result
/// (`startActivityForResult`). One at a time: a second one started while
/// the first is up cancels the first (its result: code 0). An error when no
/// app on the device takes the intent, or the app has no window.
pub async fn start(intent: &Intent) -> io::Result<ActivityResult> {
    #[cfg(target_os = "android")]
    return crate::android::start_for(intent).await;
    #[cfg(not(target_os = "android"))]
    only_android(&format!("an activity ({})", intent.action))
}

/// Ask the person for `permissions` the APK declares (`[build.android]
/// permissions`), by full name: whether every one is granted now. Android
/// asks only for a dangerous one not yet granted, and at most as often as
/// it allows (twice refused: no prompt again, `false` at once).
pub async fn request_permissions(permissions: &[&str]) -> io::Result<bool> {
    #[cfg(target_os = "android")]
    return crate::android::request(permissions).await;
    #[cfg(not(target_os = "android"))]
    only_android(&format!("a permission ({})", permissions.join(", ")))
}

/// Read a content provider (`ContentResolver.query(uri, columns)`): its
/// rows, each column as text (`None`: null; a blob in base64). Blocking:
/// call it off the views (an effect, `spawn_blocking`). The provider's
/// permission, if it asks one, is the APK's to declare.
pub fn query(uri: &str, columns: &[&str]) -> io::Result<Vec<Vec<Option<String>>>> {
    #[cfg(target_os = "android")]
    return crate::android::query_rows(uri, columns);
    #[cfg(not(target_os = "android"))]
    only_android(&format!("a content provider ({uri}, {} columns)", columns.len()))
}

/// A provider's rows from the activity's JSON (`aio.rt.Host.query`): a
/// list of rows, each a list of texts or nulls (pure).
pub(crate) fn rows_of(said: &str) -> io::Result<Vec<Vec<Option<String>>>> {
    aio::serde_json::from_str(said).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of extra crosses to the activity and back unchanged, a
    /// bundle list's too.
    #[test]
    fn an_intents_extras_cross_to_the_activity_and_back() {
        let inner = vec![("path".to_string(), Extra::Uri("bip32:/m/44'/501'/0'".into()))];
        let ask = Intent::new("com.example.vault.ACTION_SIGN")
            .package("com.example.vault")
            .class("com.example.vault.SignActivity")
            .data("content://com.example.vault/keys/1")
            .extra("token", Extra::Long(i64::MAX))
            .extra("purpose", Extra::Int(-3))
            .extra("confirm", Extra::Bool(true))
            .extra("message", Extra::Bytes(vec![0, 255, 7]))
            .extra("name", Extra::Str("a \"quoted\" ✓".into()))
            .extra("names", Extra::Strs(vec!["a".into(), "b".into()]))
            .extra("ids", Extra::Longs(vec![1, -2]))
            .extra("uris", Extra::Uris(vec!["content://x/1".into()]))
            .extra("requests", Extra::Bundles(vec![inner.clone(), vec![]]));
        let v = ask.to_json();
        assert_eq!((v["action"].as_str(), v["package"].as_str()), (Some(&*ask.action), Some("com.example.vault")));
        assert_eq!(v["extras"][0], json!({ "k": "token", "t": "l", "v": i64::MAX }));
        assert_eq!(v["extras"][3], json!({ "k": "message", "t": "y", "v": "AP8H" }));
        assert_eq!(extras_of(&v["extras"]).unwrap(), ask.extras);
        assert_eq!(Intent::new("a").to_json()["package"], Value::Null);
    }

    /// A result: its code, data and extras; with none it is only its code;
    /// what this app has no class for comes as the parcel's bytes.
    #[test]
    fn a_result_is_read_from_what_the_activity_says() {
        let said = r#"{"data":"content://x/1","extras":[{"k":"sig","t":"y","v":"AQI="},{"k":"who","t":"o","v":"com.x.Key: k1"}]}"#;
        let got = ActivityResult::from_json(ActivityResult::OK, Some(said)).unwrap();
        assert!(got.ok() && got.raw.is_empty());
        assert_eq!(got.data.as_deref(), Some("content://x/1"));
        let want =
            [("sig".to_string(), Extra::Bytes(vec![1, 2])), ("who".to_string(), Extra::Other("com.x.Key: k1".into()))];
        assert_eq!(got.extras, want);
        let cancelled = ActivityResult::from_json(0, None).unwrap();
        assert_eq!((cancelled.ok(), cancelled.extras.len()), (false, 0));
        let raw = ActivityResult::from_json(-1, Some(r#"{"raw":"BAUG"}"#)).unwrap();
        assert_eq!((raw.raw, raw.extras), (vec![4, 5, 6], vec![]));
        // Not what its type says: an error, not a value silently gone.
        let bad = ActivityResult::from_json(-1, Some(r#"{"extras":[{"k":"n","t":"l","v":"7"}]}"#)).unwrap_err();
        assert!(bad.to_string().contains("\"n\""), "{bad}");
        assert!(ActivityResult::from_json(-1, Some("not json")).is_err());
    }

    #[test]
    fn a_providers_rows_are_texts_and_nulls() {
        let rows = rows_of(r#"[["1","main",null],["2","savings","AQI="]]"#).unwrap();
        assert_eq!(rows[0], [Some("1".into()), Some("main".into()), None]);
        assert_eq!(rows.len(), 2);
        assert!(rows_of("{}").is_err());
    }

    #[cfg(not(target_os = "android"))]
    #[tokio::test]
    async fn off_android_each_call_says_so() {
        let e = start(&Intent::new("a.b.C")).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Unsupported);
        assert!(e.to_string().contains("a.b.C"), "{e}");
        assert_eq!(request_permissions(&["a.P"]).await.unwrap_err().kind(), io::ErrorKind::Unsupported);
        assert_eq!(query("content://x", &["a"]).unwrap_err().kind(), io::ErrorKind::Unsupported);
    }
}
