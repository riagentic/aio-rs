//! Accounts: users with roles, password logins, TOTP second factors and
//! sessions, in the app's `auth.db` (aio's tables and hash format, so the
//! file moves between aio and aio-rs both ways).
//!
//! - **Ids** are one key however they are typed: Unicode NFC and trimmed;
//!   invisible characters refused; unique by their NFKC case fold, so
//!   `ａｄｍｉｎ` (full width) or `Ａdmin` can't stand beside `admin`.
//! - **Passwords**: PBKDF2-HMAC-SHA-256 (`password`). An unknown id costs
//!   the same hash, so timing says nothing. 5 wrong in a row lock the
//!   account 15 minutes; a locked account is said only to the right
//!   password (423), so the lock is no oracle for guessers.
//! - **Sessions**: 256-bit tokens, stored hashed. TTL, sliding (a session
//!   used past half its life is renewed), revoke one or all, a per-user cap
//!   that evicts the oldest. The role is read live from the user, so a
//!   demotion counts at once. Every revocation and user change ticks
//!   [`Auth::changes`]: sync closes the sockets of sessions that died.
//! - **TOTP**: a code works once, even across a restart (the step used is
//!   kept with the user); wrong codes count toward the same lockout.
//!   Recovery codes (a table of aio-rs's own, which aio ignores) sign in
//!   once each in place of a code, for a lost phone.
//! - A new password, or a removed user, revokes every session and burns
//!   every pending token.
use aio_config::auth::{MAX_TTL_MS, Policy};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use super::{password, totp};
use crate::{hex, random};

/// Consecutive wrong passwords or codes that lock an account…
pub const LOCK_AFTER: i64 = 5;
/// …for this long.
pub const LOCK_MS: i64 = 15 * 60_000;
/// Recovery codes a second factor gets ([`Auth::totp_recovery`]).
pub const RECOVERY_CODES: usize = 10;
/// A TOTP login's second step must come within this long of the first.
pub const TOTP_PENDING_MS: i64 = 5 * 60_000;
/// A mailed email-verification token lives this long…
pub const VERIFY_MS: i64 = 24 * 3_600_000;
/// …and a password-reset one this long.
pub const RESET_MS: i64 = 15 * 60_000;
/// Ids in this namespace belong to identity providers: no signup may claim one.
pub const EXTERNAL_PREFIX: &str = "oidc:";

/// Why an account action was refused. `code()` is aio's wire code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    InvalidId,
    ReservedId,
    PasswordTooShort,
    UserExists,
    InvalidCredentials,
    Locked,
    InvalidCode,
    PendingExpired,
    TotpOn,
    SetupFirst,
    Storage(String),
}

impl Refusal {
    pub fn code(&self) -> &str {
        match self {
            Self::InvalidId => "invalid_id",
            Self::ReservedId => "reserved_id",
            Self::PasswordTooShort => "password_too_short",
            Self::UserExists => "user_exists",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Locked => "account_locked",
            Self::InvalidCode => "invalid_code",
            Self::PendingExpired => "pending_expired",
            Self::TotpOn => "totp_already_enabled",
            Self::SetupFirst => "setup_first",
            Self::Storage(_) => "auth_unavailable",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(e) => write!(f, "auth storage: {e}"),
            r => f.write_str(r.code()),
        }
    }
}

impl std::error::Error for Refusal {}

pub type Result<T, E = Refusal> = std::result::Result<T, E>;

/// A mail the login doors send (an email verification, a password reset),
/// handed to the app's hook (`Http::mail`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    pub to: String,
    pub subject: String,
    pub text: String,
}

/// A user as the app sees it: never the password hash or the TOTP secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub role: String,
    pub created_at: i64,
    pub email: Option<String>,
    pub verified: bool,
    pub totp: bool,
}

/// A live session: whose, their role now, and until when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub user: String,
    pub role: String,
    pub expires_at: i64,
    /// What else the app's resolver knows of them ([`Known::extra`]);
    /// empty for an account's session.
    #[serde(skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Who a token is, as the app's resolver says ([`Users::resolve_with`]):
/// the user, their role, and anything else it knows (aio's extra
/// `AioUser` fields: a tenant, a display name), which routes and server
/// fns read (`aio::http::Req::extra`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub user: String,
    pub role: String,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Users the app knows by their token, without accounts (aio's `users` /
/// `resolveUser`): a service's callers, a fixed set of devices. A token
/// that resolves is that user with that role on every door (sockets,
/// routes, files, server fns); the shared key then opens none of them, so
/// every caller is someone.
///
/// An open socket's token goes back through the resolver every
/// [`USERS_RECHECK`] (aio's 5 s): one it no longer resolves to the same user
/// and role, or a resolver that panics, closes the socket (fail closed).
#[derive(Clone)]
pub struct Users {
    resolve: Arc<Resolve>,
    /// Ticks when a token may have died (a revoked session): sockets re-check at once.
    changes: Option<tokio::sync::watch::Receiver<u64>>,
}

/// How often an open socket's [`Users`] token is resolved again…
pub const USERS_RECHECK: std::time::Duration = std::time::Duration::from_secs(5);
/// …and how long a slow resolver is waited for: past it the socket keeps its
/// last verdict, and the call is not made again until it answers.
pub const USERS_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Token → who.
type Resolve = dyn Fn(&str) -> Option<Known> + Send + Sync;

/// The runtime a synced resolver waits on: aio's `rt` registers itself when
/// it starts, so a resolver on a sync thread uses the app's engine.
static RUNTIME: std::sync::OnceLock<fn() -> &'static tokio::runtime::Runtime> = std::sync::OnceLock::new();

#[doc(hidden)]
pub fn set_runtime(rt: fn() -> &'static tokio::runtime::Runtime) {
    let _ = RUNTIME.set(rt);
}

fn runtime() -> &'static tokio::runtime::Runtime {
    if let Some(f) = RUNTIME.get() {
        return f();
    }
    static FALLBACK: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    FALLBACK.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("aio-auth")
            .enable_all()
            .build()
            .expect("aio-auth runtime")
    })
}

/// `f` run to its end from sync code anywhere: a runtime's worker lends its
/// thread, any other thread waits on the app's runtime.
fn wait<F: Future + Send>(f: F) -> F::Output
where
    F::Output: Send,
{
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(h) if h.runtime_flavor() == RuntimeFlavor::MultiThread => tokio::task::block_in_place(|| h.block_on(f)),
        _ => std::thread::scope(|s| s.spawn(|| runtime().block_on(f)).join().ok()).expect("the resolver panicked"),
    }
}

impl Users {
    /// A fixed map, token → (user, role), compared in constant time. A
    /// token a guesser finds at network speed (`config::weak_token`) is said.
    pub fn map(tokens: impl IntoIterator<Item = (String, (String, String))>) -> Self {
        let tokens: Vec<(String, (String, String))> = tokens.into_iter().collect();
        for (_, (user, _)) in tokens.iter().filter(|(t, _)| aio_config::config::weak_token(t)) {
            eprintln!(
                "WARN  [aio] security: the token of user {user:?} is weak (under 16 characters or ~80 bits): it is \
                 guessable at network speed. Use 32 random characters (openssl rand -base64 24)"
            );
        }
        Self::resolve(move |shown| {
            // Every entry is compared, so the time says nothing of which matched.
            let ok = |t: &String| totp::same(t.as_bytes(), shown.as_bytes());
            tokens.iter().fold(None, |hit, (t, who)| if ok(t) && hit.is_none() { Some(who.clone()) } else { hit })
        })
    }

    /// The app's own resolver, token → (user, role); one that panics
    /// resolves no one.
    pub fn resolve(f: impl Fn(&str) -> Option<(String, String)> + Send + Sync + 'static) -> Self {
        Self::known(move |t| f(t).map(|(user, role)| Known { user, role, ..Default::default() }))
    }

    /// The app's own resolver, async (aio's `resolveUser`): a JWT checked
    /// against keys it fetches, a database lookup. It sees the app's state
    /// through the handles it captures, and may say more of the user
    /// ([`Known::extra`]). One that panics resolves no one.
    pub fn resolve_with<F, Fut>(f: F) -> Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Option<Known>> + Send + 'static,
    {
        Self::known(move |t| wait(f(t.to_string())))
    }

    fn known(f: impl Fn(&str) -> Option<Known> + Send + Sync + 'static) -> Self {
        Self { resolve: Arc::new(f), changes: None }
    }

    /// Sessions without accounts (aio's `sessions: true`, aio.toml
    /// `[accounts] sessions`): a token `auth` issued ([`Auth::issue`]) is its
    /// session's user and role while it lives; any other is asked of `then`
    /// (sessions first, as aio). A revoked session's sockets close at once.
    pub fn sessions(auth: Arc<Auth>, then: Option<Users>) -> Self {
        let changes = Some(auth.changes());
        let resolve = move |t: &str| match auth.session(t) {
            Ok(Some(s)) => Some(Known { user: s.user, role: s.role, extra: s.extra }),
            Ok(None) => {
                then.as_ref().and_then(|u| u.who(t)).map(|s| Known { user: s.user, role: s.role, extra: s.extra })
            }
            Err(e) => {
                eprintln!("WARN  [aio] sync: {e}");
                None
            }
        };
        Self { resolve: Arc::new(resolve), changes }
    }

    /// Ticks when a token may have died; `None`: only the timer re-checks.
    #[doc(hidden)]
    pub fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.changes.clone()
    }

    /// Who `token` is, as a session that does not end.
    pub fn who(&self, token: &str) -> Option<Session> {
        if token.is_empty() {
            return None;
        }
        let k = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.resolve)(token))).ok()??;
        Some(Session { user: k.user, role: k.role, expires_at: i64::MAX, extra: k.extra })
    }
}

/// What a correct password gives: a session, or (TOTP on) the token for the second step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Login {
    Signed { token: String, user: User },
    Totp { pending: String },
}

/// The accounts a running server serves; held weakly, so they go with it.
static SERVING: Mutex<Option<std::sync::Weak<Auth>>> = Mutex::new(None);

/// The accounts the running server signs its clients in with (aio
/// `serverAuth()`), for a server fn or route that manages them (an admin
/// screen) or, with `[accounts] sessions` alone, issues its sessions
/// (`issue`); `None` with neither, before the server opens them and once it
/// has stopped.
pub fn serving() -> Option<Arc<Auth>> {
    SERVING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(std::sync::Weak::upgrade)
}

#[doc(hidden)]
pub fn serve(auth: &Arc<Auth>) {
    *SERVING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(auth));
}

pub struct Auth {
    db: Mutex<Connection>,
    policy: Policy,
    /// Ticks on every revocation and user change (sockets re-check).
    changes: tokio::sync::watch::Sender<u64>,
    /// One password check at a time per account: a burst then counts
    /// exactly as the same attempts one by one.
    lanes: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// A test's clock; none: the wall clock.
    clock: Option<Arc<std::sync::atomic::AtomicI64>>,
}

fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn db<T>(r: rusqlite::Result<T>) -> Result<T> {
    r.map_err(|e| Refusal::Storage(e.to_string()))
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// A password to hand a person: 16 letters and digits, each drawn uniformly.
pub fn generated_password() -> String {
    const ABC: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::new();
    while out.len() < 16 {
        // 248 = 4 × 62: a byte past it would favour the first eight.
        out.extend(random::<32>().iter().filter(|b| **b < 248).map(|b| ABC[usize::from(b % 62)] as char));
    }
    out.truncate(16);
    out
}

/// A recovery code's 10 digits, however it was typed (`12345-67890`,
/// spaces), or none when it isn't one (pure).
fn recovery_digits(code: &str) -> Option<String> {
    let d: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    (d.len() == 10 && code.chars().all(|c| c.is_ascii_digit() || c == '-' || c == ' ')).then_some(d)
}

/// How a token is kept: a stolen `auth.db` holds no usable one.
#[doc(hidden)]
pub fn hashed(token: &str) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref())
}

/// The one key of an id: NFC, trimmed. An external account's id is
/// exact, as its provider's `sub` is (OIDC Core): never rewritten onto
/// another's.
pub fn normalize(id: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    if id.starts_with(EXTERNAL_PREFIX) {
        return id.to_string();
    }
    id.nfc().collect::<String>().trim().to_string()
}

/// What two ids must not share (Unicode's NFKC_Casefold, by NFKC, lower
/// case, NFKC): compatibility forms (full width, ligatures, `ℌ`) and case
/// fold to one.
fn folded(id: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    id.nfkc().flat_map(char::to_lowercase).nfkc().collect()
}

/// Unicode's format characters (Cf): zero-width joiners, direction overrides…
fn is_format(c: char) -> bool {
    matches!(c as u32,
        0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890..=0x891 | 0x8E2 | 0x180E | 0x200B..=0x200F
        | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD
        | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F)
}

/// Why a new account `id` with `password` can't be made, from the request
/// alone (no lookup, no hash: a refusal here costs nothing and says nothing).
pub fn policy_refusal(id: &str, password: &str) -> Option<Refusal> {
    let id = normalize(id);
    if id.is_empty()
        || id.chars().count() > 256
        || id.chars().any(|c| c.is_control() || c.is_whitespace() || is_format(c))
    {
        return Some(Refusal::InvalidId);
    }
    // Folded as far as uniqueness folds: `OIDC:` claims the namespace too.
    if folded(&id).starts_with(EXTERNAL_PREFIX) {
        return Some(Refusal::ReservedId);
    }
    (password.chars().count() < 8).then_some(Refusal::PasswordTooShort)
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY, pw TEXT NOT NULL, role TEXT NOT NULL, created_at INTEGER NOT NULL, email TEXT,
  verified INTEGER NOT NULL DEFAULT 0, totp TEXT, totp_on INTEGER NOT NULL DEFAULT 0,
  fails INTEGER NOT NULL DEFAULT 0, locked_until INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS sessions (
  token_hash TEXT PRIMARY KEY, user_id TEXT NOT NULL, role TEXT NOT NULL,
  created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS one_shot_tokens (
  token_hash TEXT PRIMARY KEY, kind TEXT NOT NULL, subject TEXT NOT NULL, payload TEXT, expires_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS totp_recovery (
  user_id TEXT NOT NULL, code_hash TEXT NOT NULL, secret_hash TEXT NOT NULL, PRIMARY KEY (user_id, code_hash)
);";

/// The password a sign-in showed: the hash of its stored hash.
#[derive(Clone, Debug)]
pub(crate) struct Proof(String);

const USER: &str = "SELECT id, role, created_at, email, verified, totp_on FROM users";

fn user_row(r: &rusqlite::Row) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        role: r.get(1)?,
        created_at: r.get(2)?,
        email: r.get(3)?,
        verified: r.get::<_, i64>(4)? == 1,
        totp: r.get::<_, i64>(5)? == 1,
    })
}

impl Auth {
    /// Open (or create) `auth.db` at `path`. A policy that can't hold is refused here.
    pub fn open(path: impl AsRef<Path>, policy: Policy) -> Result<Self> {
        Self::with(db(Connection::open(path))?, policy)
    }

    /// In memory (tests, a demo).
    pub fn memory(policy: Policy) -> Result<Self> {
        Self::with(db(Connection::open_in_memory())?, policy)
    }

    fn with(c: Connection, policy: Policy) -> Result<Self> {
        if !(1..=MAX_TTL_MS).contains(&policy.ttl_ms) {
            return Err(Refusal::Storage(format!("auth: ttl_ms {} is not 1 ms to a century", policy.ttl_ms)));
        }
        if policy.max_sessions == Some(0) {
            return Err(Refusal::Storage("auth: max_sessions must be at least 1".into()));
        }
        // `ax auth` and the app both write it: wait for the other's write.
        db(c.busy_timeout(std::time::Duration::from_secs(1)))?;
        db(c.pragma_update(None, "journal_mode", "WAL"))?;
        db(c.execute_batch(SCHEMA))?;
        let has_step: bool = db(c.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('users') WHERE name = 'totp_step')",
            [],
            |r| r.get(0),
        ))?;
        if !has_step {
            db(c.execute_batch("ALTER TABLE users ADD COLUMN totp_step INTEGER NOT NULL DEFAULT 0"))?;
        }
        let a = Self {
            db: Mutex::new(c),
            policy,
            changes: tokio::sync::watch::channel(0).0,
            lanes: Mutex::default(),
            clock: None,
        };
        let now = a.now();
        let c = lock(&a.db);
        db(c.execute("DELETE FROM sessions WHERE expires_at <= ?1", [now]))?;
        // A cap set or lowered while the app was off holds from the start.
        if let Some(max) = a.policy.max_sessions {
            let gone = db(c.execute(
                "DELETE FROM sessions WHERE rowid IN (SELECT rowid FROM (SELECT rowid, ROW_NUMBER() OVER \
                 (PARTITION BY user_id ORDER BY rowid DESC) AS n FROM sessions) WHERE n > ?1)",
                [max],
            ))?;
            if gone > 0 {
                eprintln!(
                    "INFO  [aio] auth: {gone} session(s) over max_sessions ({max}) ended; each user keeps the newest"
                );
            }
        }
        drop(c);
        Ok(a)
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Ticks after every revocation and user change.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|n| *n += 1);
    }

    fn now(&self) -> i64 {
        self.clock.as_ref().map_or_else(now_ms, |c| c.load(std::sync::atomic::Ordering::Relaxed))
    }

    #[cfg(test)]
    fn on_clock(mut self, clock: Arc<std::sync::atomic::AtomicI64>) -> Self {
        self.clock = Some(clock);
        self
    }

    // ── users ──────────────────────────────────────────────────────────

    /// A new account (role `"user"` unless given).
    pub fn create(&self, id: &str, password: &str, role: Option<&str>) -> Result<User> {
        if let Some(r) = policy_refusal(id, password) {
            return Err(r);
        }
        let id = normalize(id);
        let pw = password::hash(password);
        let c = lock(&self.db);
        let mine = folded(&id);
        let mut ids = db(c.prepare("SELECT id FROM users"))?;
        let taken = db(ids.query_map([], |r| r.get::<_, String>(0)))?.flatten().any(|o| folded(&o) == mine);
        drop(ids);
        if taken {
            return Err(Refusal::UserExists);
        }
        let (role, at) = (role.unwrap_or("user"), self.now());
        db(c.execute(
            "INSERT INTO users (id, pw, role, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, pw, role, at],
        ))?;
        Ok(User { id, role: role.into(), created_at: at, email: None, verified: false, totp: false })
    }

    /// An identity provider's account (`oidc:…`, as `oidc::account_id`
    /// spells it; the operator seeds one to admit it with sign-up off): its
    /// own namespace, exact (a `sub` is case-sensitive), no password that
    /// could ever match; `email` is the provider's verified one.
    pub fn create_external(&self, id: &str, role: &str, email: Option<&str>) -> Result<User> {
        if !id.starts_with(EXTERNAL_PREFIX) || id.chars().count() > 256 || id.chars().any(char::is_control) {
            return Err(Refusal::InvalidId);
        }
        let at = self.now();
        let n = db(lock(&self.db).execute(
            "INSERT OR IGNORE INTO users (id, pw, role, created_at, email, verified) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, password::decoy(), role, at, email, email.is_some()],
        ))?;
        if n == 0 {
            return Err(Refusal::UserExists);
        }
        self.changed();
        Ok(User {
            id: id.into(),
            role: role.into(),
            created_at: at,
            email: email.map(Into::into),
            verified: email.is_some(),
            totp: false,
        })
    }

    pub fn user(&self, id: &str) -> Result<Option<User>> {
        let c = lock(&self.db);
        db(c.query_row(&format!("{USER} WHERE id = ?1"), [normalize(id)], user_row).optional())
    }

    /// Every user, newest first.
    pub fn users(&self) -> Result<Vec<User>> {
        let c = lock(&self.db);
        let mut q = db(c.prepare(&format!("{USER} ORDER BY created_at DESC, rowid DESC")))?;
        db(db(q.query_map([], user_row))?.collect())
    }

    /// Check a password: the user, `Locked` (only for the right password),
    /// or `InvalidCredentials`.
    pub fn verify(&self, id: &str, password: &str) -> Result<User> {
        self.verified(id, password).map(|(u, _)| u)
    }

    /// [`Self::verify`], and which password it was ([`Self::signed_in`]).
    pub(crate) fn verified(&self, id: &str, password: &str) -> Result<(User, Proof)> {
        let id = normalize(id);
        let lane = lock(&self.lanes).entry(id.clone()).or_default().clone();
        let r = {
            let _one = lock(&lane);
            self.verify_now(&id, password)
        };
        let mut lanes = lock(&self.lanes);
        if lanes.get(&id).is_some_and(|l| Arc::strong_count(l) <= 2) {
            lanes.remove(&id);
        }
        r
    }

    fn verify_now(&self, id: &str, password: &str) -> Result<(User, Proof)> {
        let row = |c: &Connection| {
            c.query_row("SELECT pw FROM users WHERE id = ?1", [id], |r| r.get::<_, String>(0)).optional()
        };
        let pw = db(row(&lock(&self.db)))?;
        let ok = password::verify(password, pw.as_deref().unwrap_or(&password::decoy()));
        let Some(pw) = pw.filter(|_| !id.starts_with(EXTERNAL_PREFIX)) else {
            return Err(Refusal::InvalidCredentials);
        };
        if !ok {
            self.fail(id, "passwords")?;
            return Err(Refusal::InvalidCredentials);
        }
        let c = lock(&self.db);
        // Changed or removed while it was hashing: not this account any more.
        if db(row(&c))?.as_deref() != Some(&pw) {
            return Err(Refusal::InvalidCredentials);
        }
        let (locked_until, totp_on): (i64, i64) =
            db(c.query_row("SELECT locked_until, totp_on FROM users WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            }))?;
        if locked_until > self.now() {
            return Err(Refusal::Locked);
        }
        // With a second factor, the password alone doesn't reset the count.
        if totp_on == 0 {
            db(c.execute("UPDATE users SET fails = 0, locked_until = 0 WHERE id = ?1", [id]))?;
        }
        Ok((db(c.query_row(&format!("{USER} WHERE id = ?1"), [id], user_row))?, Proof(hashed(&pw))))
    }

    /// Is `proof` still `id`'s password? Asked after a session is made: a
    /// new password set before that ends no session made after it.
    fn stands(&self, id: &str, proof: &Proof) -> Result<bool> {
        let c = lock(&self.db);
        let pw = c.query_row("SELECT pw FROM users WHERE id = ?1", [id], |r| r.get::<_, String>(0)).optional();
        Ok(db(pw)?.is_some_and(|pw| hashed(&pw) == proof.0))
    }

    /// Count one wrong password or code; true when the account is locked after it.
    fn fail(&self, id: &str, what: &str) -> Result<bool> {
        let now = self.now();
        let c = lock(&self.db);
        let n = db(c.execute(
            "UPDATE users SET fails = CASE WHEN fails + 1 >= ?1 THEN 0 ELSE fails + 1 END, \
             locked_until = CASE WHEN fails + 1 >= ?1 THEN ?2 ELSE 0 END WHERE id = ?3 AND locked_until <= ?4",
            params![LOCK_AFTER, now + LOCK_MS, id, now],
        ))?;
        let until: i64 =
            db(c.query_row("SELECT locked_until FROM users WHERE id = ?1", [id], |r| r.get(0)).optional())?
                .unwrap_or(0);
        if until <= now {
            return Ok(false);
        }
        if n == 1 {
            eprintln!(
                "WARN  [aio] auth: account \"{id}\" locked for {} min after {LOCK_AFTER} wrong {what}",
                LOCK_MS / 60_000
            );
        }
        // Second steps already in flight can't keep guessing.
        db(c.execute("DELETE FROM one_shot_tokens WHERE subject = ?1 AND kind = 'totp'", [id]))?;
        Ok(true)
    }

    /// End a lockout (the operator's rescue).
    pub fn unlock(&self, id: &str) -> Result<bool> {
        self.update("UPDATE users SET fails = 0, locked_until = 0 WHERE id = ?2", None, id)
    }

    pub fn set_role(&self, id: &str, role: &str) -> Result<bool> {
        self.update("UPDATE users SET role = ?1 WHERE id = ?2", Some(role), id)
    }

    /// A new address is unverified until confirmed.
    pub fn set_email(&self, id: &str, email: &str) -> Result<bool> {
        self.update(
            "UPDATE users SET verified = CASE WHEN email IS ?1 THEN verified ELSE 0 END, email = ?1 WHERE id = ?2",
            Some(email),
            id,
        )
    }

    pub fn mark_verified(&self, id: &str) -> Result<bool> {
        self.update("UPDATE users SET verified = 1 WHERE id = ?2", None, id)
    }

    /// A mailed token proves the mailbox it went to: verified only while
    /// that is still the account's email (`None`: a token minted before
    /// tokens named it).
    #[doc(hidden)]
    pub fn mark_verified_at(&self, id: &str, mailed: Option<&str>) -> Result<bool> {
        match mailed {
            Some(to) => self.update("UPDATE users SET verified = 1 WHERE id = ?2 AND email IS ?1", Some(to), id),
            None => self.mark_verified(id),
        }
    }

    fn update(&self, sql: &str, v: Option<&str>, id: &str) -> Result<bool> {
        let id = normalize(id);
        let c = lock(&self.db);
        // Every statement here takes the value as ?1 (or none) and the id as ?2.
        let ok = db(c.execute(sql, params![v, id]))? > 0;
        drop(c);
        if ok {
            self.changed();
        }
        Ok(ok)
    }

    /// A new password: also ends any lockout, burns every pending token and
    /// revokes every session (an account rescued is rescued from everyone).
    pub fn set_password(&self, id: &str, password: &str) -> Result<bool> {
        if password.chars().count() < 8 {
            return Err(Refusal::PasswordTooShort);
        }
        let (id, pw) = (normalize(id), password::hash(password));
        let n = db(lock(&self.db).execute(
            "UPDATE users SET pw = ?1, fails = 0, locked_until = 0, \
             totp = CASE WHEN totp_on = 1 THEN totp ELSE NULL END WHERE id = ?2",
            params![pw, id],
        ))?;
        if n == 0 {
            return Ok(false);
        }
        self.end_all(&id)?;
        Ok(true)
    }

    /// Remove an account, its sessions and its pending tokens.
    pub fn remove(&self, id: &str) -> Result<bool> {
        let id = normalize(id);
        if db(lock(&self.db).execute("DELETE FROM users WHERE id = ?1", [&id]))? == 0 {
            return Ok(false);
        }
        db(lock(&self.db).execute("DELETE FROM totp_recovery WHERE user_id = ?1", [&id]))?;
        self.end_all(&id)?;
        Ok(true)
    }

    /// End everything `id` holds: its sessions (how many) and its pending
    /// tokens (password resets, second-factor steps).
    pub fn end_all(&self, id: &str) -> Result<usize> {
        let id = normalize(id);
        db(lock(&self.db).execute("DELETE FROM one_shot_tokens WHERE subject = ?1 AND kind != 'oidc'", [&id]))?;
        let n = self.revoke_user(&id)?;
        self.changed();
        Ok(n)
    }

    // ── logins ─────────────────────────────────────────────────────────

    /// The password step: a session, or the pending token for the TOTP step.
    pub fn login(&self, id: &str, password: &str) -> Result<Login> {
        let (user, proof) = self.verified(id, password)?;
        self.signed_in(user, &proof)
    }

    /// After a right password: a session, or the pending token for the TOTP step.
    /// Refused when the password is a new one since.
    pub(crate) fn signed_in(&self, user: User, proof: &Proof) -> Result<Login> {
        if user.totp {
            // Its step checks the password again.
            let pending = self.one_shot_with("totp", &user.id, TOTP_PENDING_MS, Some(&proof.0))?;
            return Ok(Login::Totp { pending });
        }
        Ok(Login::Signed { token: self.issue_on(&user, proof)?, user })
    }

    /// A session for `user`, unless `proof` is their password no more.
    fn issue_on(&self, user: &User, proof: &Proof) -> Result<String> {
        let token = self.issue(&user.id, &user.role)?;
        if self.stands(&user.id, proof)? {
            return Ok(token);
        }
        self.revoke(&token)?;
        Err(Refusal::InvalidCredentials)
    }

    /// The TOTP step. A pending token is spent by any answer; a wrong code
    /// counts toward the lockout.
    pub fn login_totp(&self, pending: &str, code: &str) -> Result<(String, User)> {
        let (id, proof) = self.consume_with("totp", pending)?.ok_or(Refusal::PendingExpired)?;
        let proof = Proof(proof.ok_or(Refusal::PendingExpired)?);
        let locked: i64 = db(lock(&self.db)
            .query_row("SELECT locked_until FROM users WHERE id = ?1", [&id], |r| r.get(0))
            .optional())?
        .unwrap_or(0);
        if locked > self.now() {
            return Err(Refusal::Locked);
        }
        if !self.spend_code(&id, code, true)? && !self.spend_recovery(&id, code)? {
            return Err(if self.fail(&id, "codes")? { Refusal::Locked } else { Refusal::InvalidCode });
        }
        db(lock(&self.db).execute("UPDATE users SET fails = 0, locked_until = 0 WHERE id = ?1", [&id]))?;
        let user = self.user(&id)?.ok_or(Refusal::InvalidCode)?;
        Ok((self.issue_on(&user, &proof)?, user))
    }

    /// Is `code` an unspent code of the user's secret (`enabled`: the active
    /// one, else the staged one)? Spends it: one atomic step forward.
    fn spend_code(&self, id: &str, code: &str, enabled: bool) -> Result<bool> {
        let c = lock(&self.db);
        let row: Option<(Option<String>, i64, i64)> = db(c
            .query_row("SELECT totp, totp_on, totp_step FROM users WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional())?;
        let Some((Some(secret), _, used)) = row.filter(|r| (r.1 == 1) == enabled) else { return Ok(false) };
        let Some(step) = totp::unbase32(&secret).and_then(|k| totp::accept(&k, code, self.now(), used)) else {
            return Ok(false);
        };
        Ok(db(c.execute("UPDATE users SET totp_step = ?1 WHERE id = ?2 AND totp_step < ?1", params![step, id]))? == 1)
    }

    /// Is `code` one of the user's unspent recovery codes, made for the
    /// secret now on? Spends it, and says in the log how many are left.
    fn spend_recovery(&self, id: &str, code: &str) -> Result<bool> {
        let Some(code) = recovery_digits(code) else { return Ok(false) };
        let c = lock(&self.db);
        let secret: Option<String> =
            db(c.query_row("SELECT totp FROM users WHERE id = ?1 AND totp_on = 1", [id], |r| r.get(0)).optional())?
                .flatten();
        let Some(secret) = secret else { return Ok(false) };
        let spent = "DELETE FROM totp_recovery WHERE user_id = ?1 AND code_hash = ?2 AND secret_hash = ?3";
        if db(c.execute(spent, params![id, hashed(&code), hashed(&secret)]))? == 0 {
            return Ok(false);
        }
        let left: i64 = db(c.query_row("SELECT COUNT(*) FROM totp_recovery WHERE user_id = ?1", [id], |r| r.get(0)))?;
        eprintln!("INFO  [aio] auth: \"{id}\" signed in with a recovery code; {left} left");
        Ok(true)
    }

    /// A fresh set of [`RECOVERY_CODES`] recovery codes for `id`'s second
    /// factor (the set before ends): each signs in once in place of a code,
    /// for a lost phone. Shown once; kept hashed, good for this secret only
    /// (a new enrolment needs a new set). The factor must be on.
    pub fn totp_recovery(&self, id: &str) -> Result<Vec<String>> {
        let id = normalize(id);
        let c = lock(&self.db);
        let secret: Option<String> =
            db(c.query_row("SELECT totp FROM users WHERE id = ?1 AND totp_on = 1", [&id], |r| r.get(0)).optional())?
                .flatten();
        let secret = hashed(&secret.ok_or(Refusal::SetupFirst)?);
        db(c.execute("DELETE FROM totp_recovery WHERE user_id = ?1", [&id]))?;
        let mut codes = vec![];
        while codes.len() < RECOVERY_CODES {
            // 10 digits, uniform: a draw past the last whole 10^10 is drawn again.
            let n = u64::from_le_bytes(random::<8>());
            if n >= u64::MAX - u64::MAX % 10_000_000_000 {
                continue;
            }
            let d = format!("{:010}", n % 10_000_000_000);
            let add = "INSERT OR IGNORE INTO totp_recovery (user_id, code_hash, secret_hash) VALUES (?1, ?2, ?3)";
            if db(c.execute(add, params![id, hashed(&d), secret]))? == 1 {
                codes.push(format!("{}-{}", &d[..5], &d[5..]));
            }
        }
        Ok(codes)
    }

    /// Stage a fresh TOTP secret for `id` (shown once, to enrol); it counts
    /// only after `totp_enable`.
    pub fn totp_setup(&self, id: &str) -> Result<String> {
        let (id, secret) = (normalize(id), totp::secret());
        let c = lock(&self.db);
        let on: Option<i64> =
            db(c.query_row("SELECT totp_on FROM users WHERE id = ?1", [&id], |r| r.get(0)).optional())?;
        match on {
            None => Err(Refusal::InvalidCredentials),
            Some(1) => Err(Refusal::TotpOn),
            Some(_) => {
                // A new secret starts its own count of used steps.
                db(c.execute("UPDATE users SET totp = ?1, totp_step = 0 WHERE id = ?2", params![secret, id]))?;
                Ok(secret)
            }
        }
    }

    /// Turn the staged secret on, proven by one of its codes.
    pub fn totp_enable(&self, id: &str, code: &str) -> Result<()> {
        let id = normalize(id);
        let staged: Option<String> =
            db(lock(&self.db).query_row("SELECT totp FROM users WHERE id = ?1", [&id], |r| r.get(0)).optional())?
                .flatten();
        if staged.is_none() {
            return Err(Refusal::SetupFirst);
        }
        if !self.spend_code(&id, code, false)? {
            return Err(Refusal::InvalidCode);
        }
        db(lock(&self.db).execute("UPDATE users SET totp_on = 1 WHERE id = ?1 AND totp IS NOT NULL", [&id]))?;
        self.changed();
        Ok(())
    }

    /// Clear the second factor (a lost phone: the user with their password,
    /// or the operator). True when one was set.
    pub fn totp_off(&self, id: &str) -> Result<bool> {
        db(lock(&self.db).execute("DELETE FROM totp_recovery WHERE user_id = ?1", [normalize(id)]))?;
        self.update(
            "UPDATE users SET totp_on = 0, totp = NULL WHERE id = ?2 AND (totp IS NOT NULL OR totp_on = 1)",
            None,
            id,
        )
    }

    #[doc(hidden)]
    pub fn one_shot(&self, kind: &str, subject: &str, ttl_ms: i64) -> Result<String> {
        self.one_shot_with(kind, subject, ttl_ms, None)
    }

    /// [`Self::one_shot`] carrying `payload` back to whoever spends it.
    #[doc(hidden)]
    pub fn one_shot_with(&self, kind: &str, subject: &str, ttl_ms: i64, payload: Option<&str>) -> Result<String> {
        let token = format!("aiot_{}", hex(&random::<32>()));
        let (c, now) = (lock(&self.db), self.now());
        db(c.execute("DELETE FROM one_shot_tokens WHERE expires_at <= ?1", [now]))?;
        db(c.execute(
            "INSERT INTO one_shot_tokens (token_hash, kind, subject, payload, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![hashed(&token), kind, subject, payload, now + ttl_ms],
        ))?;
        Ok(token)
    }

    /// A provider sign-in for an app (`aio::auth::client::Client::sso`): a code its
    /// loopback gets, spent once within two minutes with the verifier whose
    /// hash is `claim`.
    #[doc(hidden)]
    pub fn sso_code(&self, user: &str, claim: &str) -> Result<String> {
        self.one_shot_with("oidc-app", user, 2 * 60_000, Some(claim))
    }

    /// The account [`Self::sso_code`] handed over, if `verifier` is its
    /// app's. A wrong verifier spends the code too.
    #[doc(hidden)]
    pub fn sso_redeem(&self, code: &str, verifier: &str) -> Result<Option<User>> {
        match self.consume_with("oidc-app", code)? {
            Some((id, Some(claim))) if claim == hashed(verifier) => self.user(&id),
            _ => Ok(None),
        }
    }

    /// Spend a one-shot token: its subject, or `None` (unknown, expired, spent).
    #[doc(hidden)]
    pub fn consume(&self, kind: &str, token: &str) -> Result<Option<String>> {
        Ok(self.consume_with(kind, token)?.map(|r| r.0))
    }

    /// [`Self::consume`], with what it carried.
    #[doc(hidden)]
    pub fn consume_with(&self, kind: &str, token: &str) -> Result<Option<(String, Option<String>)>> {
        let (c, h) = (lock(&self.db), hashed(token));
        let row: Option<(String, Option<String>, i64)> = db(c
            .query_row(
                "SELECT subject, payload, expires_at FROM one_shot_tokens WHERE token_hash = ?1 AND kind = ?2",
                params![h, kind],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional())?;
        db(c.execute("DELETE FROM one_shot_tokens WHERE token_hash = ?1", [&h]))?;
        Ok(row.filter(|r| r.2 > self.now()).map(|r| (r.0, r.1)))
    }

    // ── sessions ───────────────────────────────────────────────────────

    /// A new session for `user` (the token is shown once: only its hash is kept).
    pub fn issue(&self, user: &str, role: &str) -> Result<String> {
        let token = format!("aios_{}", hex(&random::<32>()));
        let (c, now) = (lock(&self.db), self.now());
        db(c.execute(
            "INSERT INTO sessions (token_hash, user_id, role, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![hashed(&token), user, role, now, now + self.policy.ttl_ms],
        ))?;
        let Some(max) = self.policy.max_sessions else { return Ok(token) };
        let gone = db(c.execute(
            "DELETE FROM sessions WHERE user_id = ?1 AND expires_at > ?2 AND token_hash NOT IN (SELECT token_hash \
             FROM sessions WHERE user_id = ?1 AND expires_at > ?2 ORDER BY rowid DESC LIMIT ?3)",
            params![user, now, max],
        ))?;
        drop(c);
        if gone > 0 {
            eprintln!("INFO  [aio] auth: user {user} is over max_sessions ({max}): {gone} oldest session(s) ended");
            self.changed();
        }
        Ok(token)
    }

    /// The live session of `token`, with its user's role now; `None` when
    /// unknown, expired or revoked. One used past half its life is renewed.
    pub fn session(&self, token: &str) -> Result<Option<Session>> {
        Ok(self.sliding(token)?.map(|(s, _)| s))
    }

    /// [`Auth::session`], and whether this use renewed it (its cookie is
    /// then sent again, or the browser drops it at the old end).
    #[doc(hidden)]
    pub fn sliding(&self, token: &str) -> Result<Option<(Session, bool)>> {
        let (c, h, now) = (lock(&self.db), hashed(token), self.now());
        let row: Option<(String, String, i64, Option<String>)> = db(c
            .query_row(
                "SELECT s.user_id, s.role, s.expires_at, u.role FROM sessions s LEFT JOIN users u ON u.id = s.user_id \
                 WHERE s.token_hash = ?1",
                [&h],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional())?;
        let Some((user, role, mut expires_at, live)) = row else { return Ok(None) };
        if expires_at <= now {
            db(c.execute("DELETE FROM sessions WHERE token_hash = ?1", [&h]))?;
            return Ok(None);
        }
        let renewed = expires_at - now < self.policy.ttl_ms / 2;
        if renewed {
            expires_at = now + self.policy.ttl_ms;
            db(c.execute("UPDATE sessions SET expires_at = ?1 WHERE token_hash = ?2", params![expires_at, h]))?;
        }
        Ok(Some((Session { user, role: live.unwrap_or(role), expires_at, extra: Default::default() }, renewed)))
    }

    /// Renew a live session to a full TTL; false when it isn't live.
    pub fn refresh(&self, token: &str) -> Result<bool> {
        let now = self.now();
        let n = db(lock(&self.db).execute(
            "UPDATE sessions SET expires_at = ?1 WHERE token_hash = ?2 AND expires_at > ?3",
            params![now + self.policy.ttl_ms, hashed(token), now],
        ))?;
        Ok(n > 0)
    }

    /// End one session (logout).
    pub fn revoke(&self, token: &str) -> Result<bool> {
        let n = db(lock(&self.db).execute("DELETE FROM sessions WHERE token_hash = ?1", [hashed(token)]))?;
        if n > 0 {
            self.changed();
        }
        Ok(n > 0)
    }

    /// End every session of `user` (a kick, a breach); how many.
    pub fn revoke_user(&self, user: &str) -> Result<usize> {
        let n = db(lock(&self.db).execute("DELETE FROM sessions WHERE user_id = ?1", [normalize(user)]))?;
        if n > 0 {
            eprintln!("INFO  [aio] auth: all {n} session(s) of {user} ended");
            self.changed();
        }
        Ok(n)
    }

    /// Live sessions.
    pub fn sessions(&self) -> Result<usize> {
        let c = lock(&self.db);
        db(c.execute("DELETE FROM sessions WHERE expires_at <= ?1", [self.now()]))?;
        db(c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))).map(|n| n as usize)
    }
}

#[cfg(test)]
mod tests;
