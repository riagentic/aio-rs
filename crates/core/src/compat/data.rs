//! A ported app's aio data, as aio keeps it (docs/migration/data.md): its home
//! (`~/.<appId>`, profiles, `AIO_APPS_DIR`), the home claim, and the cell
//! snapshot in `state.db`'s `aio_kv`, read and written in aio's shapes so aio
//! can still open the file after aio-rs ran.
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use std::io;
use std::path::{Path, PathBuf};

/// aio's multi-layout row separator: `<persistKey>\x1f<cell>`.
const SEP: char = '\x1f';
/// aio's `PERSIST_SCHEMA_VERSION`: a file stamped newer is refused.
const SCHEMA: i64 = 1;

/// aio's `profileNameError`: why `name` can't be a profile, or `None`.
fn profile_error(name: &str) -> Option<String> {
    let shaped = (1..=32).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-');
    if !shaped {
        return Some(format!(
            "profile {name:?} is not a profile name: use 1-32 lowercase letters, digits and dashes, starting with a letter or digit"
        ));
    }
    if name == "default" {
        return Some("profile \"default\" is reserved: the default is no profile".into());
    }
    // The shape of an isolated home's lock tag (`app@1a2b3c4d`).
    if name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(format!("profile {name:?} looks like a lock tag (8 hex digits): pick another name"));
    }
    None
}

/// aio's `isProfilePath`: a separator, a leading `~` or `.`, or a drive.
fn is_path(v: &str) -> bool {
    let b = v.as_bytes();
    v.contains(['/', '\\']) || v.starts_with(['~', '.']) || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// aio's `expandProfilePath`: `~` is the user's home, a relative path the cwd's.
pub(crate) fn expand(v: &str, user: &Path) -> PathBuf {
    let p = match v.strip_prefix("~/").or_else(|| v.strip_prefix("~\\")) {
        Some(rest) => user.join(rest),
        None if v == "~" => user.to_path_buf(),
        None => PathBuf::from(v),
    };
    std::path::absolute(&p).unwrap_or(p)
}

/// App `app`'s aio home and its profile, as aio resolves it (`app-dirs.ts`):
/// `home` (`--home`) > `profile` (`--profile`/`AIO_PROFILE`: a name gives
/// `<base>-<name>`, a path that folder) > `<apps_dir>/<app>` > `<user>/.<app>`.
/// A folder named `<base>-<valid name>` is that profile, however it was named.
pub fn resolve(
    app: &str,
    home: Option<&str>,
    profile: Option<&str>,
    apps_dir: Option<&Path>,
    user: &Path,
) -> Result<(PathBuf, Option<String>), String> {
    let base = apps_dir.map_or_else(|| user.join(format!(".{app}")), |r| r.join(app));
    pick(&base, home, profile, user)
}

/// [`resolve`] from `base`, the home an app has when nothing is asked.
pub(crate) fn pick(
    base: &Path,
    home: Option<&str>,
    profile: Option<&str>,
    user: &Path,
) -> Result<(PathBuf, Option<String>), String> {
    let one = |v: &str, flag: &str, path: bool| {
        if v.trim().is_empty() {
            return Err(format!("{flag} is empty: name a profile"));
        }
        if path || is_path(v) {
            return Ok(expand(v, user));
        }
        profile_error(v).map_or_else(|| Ok(PathBuf::from(format!("{}-{v}", base.display()))), Err)
    };
    let by_profile = profile.map(|v| one(v, "--profile/AIO_PROFILE", false)).transpose()?;
    let by_home = home.map(|v| one(v, "--home", true)).transpose()?;
    let chosen = match (by_home, by_profile) {
        (Some(h), Some(p)) if h != p => {
            return Err(format!(
                "--profile ({} → {}) and --home ({} → {}) name two different folders: give one of them",
                profile.unwrap_or_default(),
                p.display(),
                home.unwrap_or_default(),
                h.display()
            ));
        }
        (h, p) => h.or(p),
    };
    let Some(chosen) = chosen else { return Ok((base.to_path_buf(), None)) };
    let name = chosen
        .to_string_lossy()
        .strip_prefix(&format!("{}-", base.display()))
        .filter(|n| profile_error(n).is_none())
        .map(String::from);
    Ok((chosen, name))
}

/// aio's `RESERVED_APP_NAMES`: `~/.<name>` is another program's folder.
const RESERVED: [&str; 21] = [
    "aio",
    "ssh",
    "gnupg",
    "config",
    "local",
    "cache",
    "pki",
    "docker",
    "kube",
    "aws",
    "azure",
    "gcloud",
    "mozilla",
    "thunderbird",
    "deno",
    "npm",
    "cargo",
    "rustup",
    "git",
    "vscode",
    "password-store",
];

/// What aio puts directly in a home (aio's `AIO_HOME_ENTRIES`).
const OURS: [&str; 8] =
    ["data", "logs", "cache", "app", "backups", "launch.json", ".aio-instance.lock", ".aio-instance.json"];

/// What a desktop drops in any folder a person opens (aio's `OS_FOLDER_LITTER`).
const LITTER: [&str; 7] =
    [".ds_store", "._.ds_store", ".localized", "thumbs.db", "ehthumbs.db", "desktop.ini", ".directory"];

/// Why app `app` may not keep its data in `home`, or `None` (aio's
/// `foreignAppHomeError` + `reservedAppHomeError`): a file; a folder holding
/// files (desktop litter aside) none of which are aio's; or `<user>/.<a
/// reserved name>` that isn't an app's already (`data/` and `logs/`),
/// whether it exists yet or not.
pub fn refusal(app: &str, home: &Path, user: &Path) -> Option<String> {
    let fix = "give the app another id, or name its folder with --home=<dir>";
    if home.exists() && !home.is_dir() {
        return Some(format!("app {app:?} would keep its data in {}, which is a file: {fix}", home.display()));
    }
    let mut theirs: Vec<String> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !LITTER.contains(&n.to_lowercase().as_str()))
        .collect();
    if !theirs.is_empty() && !theirs.iter().any(|n| OURS.contains(&n.as_str())) {
        theirs.sort();
        let more = theirs.len().saturating_sub(3);
        theirs.truncate(3);
        let more = if more > 0 { format!(", …{more} more") } else { String::new() };
        return Some(format!(
            "app {app:?} would keep its data in {}, among another program's files ({}{more}): {fix}",
            home.display(),
            theirs.join(", ")
        ));
    }
    let an_app = home.join("data").is_dir() && home.join("logs").is_dir();
    if RESERVED.contains(&app.to_lowercase().as_str()) && home == user.join(format!(".{app}")) && !an_app {
        return Some(format!(
            "app {app:?} would keep its data in {}, a folder of another program's: {fix}",
            home.display()
        ));
    }
    None
}

/// [`resolve`] with aio's environment: `AIO_PROFILE` when no `profile` is
/// given, `AIO_APPS_DIR`, and `$HOME` (else `%USERPROFILE%`).
pub fn home(app: &str, home: Option<&str>, profile: Option<&str>) -> Result<(PathBuf, Option<String>), String> {
    let var = |k| std::env::var(k).ok().filter(|v| !v.is_empty());
    let env_profile = var("AIO_PROFILE");
    let apps = var("AIO_APPS_DIR").map(|r| expand(&r, &crate::paths::home()));
    resolve(app, home, profile.or(env_profile.as_deref()), apps.as_deref(), &crate::paths::home())
}

/// An aio home, claimed: `<home>/.aio-instance.lock` held (exclusive OS lock,
/// the one aio takes), so aio and aio-rs never run on the same data at once.
#[derive(Clone, Debug)]
pub struct Home {
    pub home: PathBuf,
    /// `<home>/data` (mode 0700): aio's backup unit.
    pub data: PathBuf,
    pub(crate) claim: std::sync::Arc<crate::paths::Held>,
}

fn refused(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

impl Home {
    /// Claim `home` for app `app` (under `profile`). Refused, with nothing
    /// written, when another process holds it or its `meta.json` names
    /// another app or profile. (aio's journal is replayed by the store's boot.)
    pub fn open(home: &Path, app: &str, profile: Option<&str>) -> io::Result<Self> {
        let data = home.join("data");
        // The home holds logs and keys too: private, as aio makes it.
        crate::paths::private_dir(home)?;
        crate::paths::private_dir(&data)?;
        let mut o = std::fs::OpenOptions::new();
        o.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let claim = crate::paths::in_place(&mut o).open(home.join(".aio-instance.lock"))?;
        let info = home.join(".aio-instance.json");
        claim.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => {
                let pid = std::fs::read(&info)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .and_then(|v| v["pid"].as_u64())
                    .map_or_else(String::new, |p| format!(" (pid {p})"));
                io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!("{} is in use by another app{pid}: stop it first", home.display()),
                )
            }
            std::fs::TryLockError::Error(e) => e,
        })?;
        if let Ok(b) = std::fs::read(data.join("meta.json")) {
            let meta: Value =
                serde_json::from_slice(&b).map_err(|e| refused(format!("{}/meta.json: {e}", data.display())))?;
            if meta["appId"].as_str().is_some_and(|a| a != app) {
                return Err(refused(format!("{} belongs to app {}, not {app}", home.display(), meta["appId"])));
            }
            // A home from before profiles (1.0.9) names none: never refused.
            if meta["profile"].as_str().is_some_and(|p| Some(p) != profile) {
                return Err(refused(format!(
                    "{} is the home of profile {}, not {}",
                    home.display(),
                    meta["profile"],
                    profile.map_or("none".into(), |p| format!("{p:?}"))
                )));
            }
        }
        crate::paths::write_atomic(
            &info,
            json!({ "pid": std::process::id(), "appId": app }).to_string().as_bytes(),
            true,
        )?;
        // A new home says whose it is, as aio's does, so no other app or
        // profile ever opens it; aio's own meta.json is kept as it is.
        let meta = data.join("meta.json");
        if !meta.exists() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let now = crate::log::stamp(now as i64);
            let mut m = json!({ "appId": app, "aio": crate::BUILT_BY, "createdAt": now, "updatedAt": now });
            if let Some(p) = profile {
                m["profile"] = json!(p);
            }
            crate::paths::write_atomic(&meta, m.to_string().as_bytes(), true)?;
        }
        Ok(Home { home: home.into(), data, claim: std::sync::Arc::new(crate::paths::Held(claim)) })
    }

    /// `<home>/data/state.db`, for [`crate::Store::open_aio`].
    pub fn state_db(&self) -> PathBuf {
        self.data.join("state.db")
    }
}

/// Where aio's Android APK keeps key `key` in its store dir `dir`
/// (`filesDir/aio-store`, the activity's `AioNativeStore.fileFor`): the
/// key's readable part (each character outside `[A-Za-z0-9._-]` a `_`, at
/// most 64), `.`, Java's `hashCode` of the key in hex, `.json`.
pub fn android_store_file(dir: &Path, key: &str) -> PathBuf {
    let safe: String =
        key.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).take(64).collect();
    let hash = key.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
    dir.join(format!("{safe}.{:x}.json", hash as u32))
}

/// A port's first start on Android, over aio's APK of app `app` (the same
/// application id, so the same files dir `files`): aio's state there
/// (`aio-store`, key `aio:<app>`, the document aio's standalone runtime
/// wrote) made `store`, a `state.db` in aio's layout (`aio_kv`: `state`, and
/// `<app>:__versions` from the document's stamps), which `open_aio` then
/// starts from as it does from aio's desktop file. Once: only while `store`
/// is not there; aio's files are left as they are. Whether it imported; a
/// document that is not aio's (not a JSON object) is refused, never dropped.
pub fn import_android(files: &Path, app: &str, store: &Path) -> io::Result<bool> {
    let from = android_store_file(&files.join("aio-store"), &format!("aio:{app}"));
    if store.exists() || !from.is_file() {
        return Ok(false);
    }
    let bad = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
    let text = std::fs::read_to_string(&from)?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| bad(format!("{}: {e}", from.display())))?;
    let Some(versions) = doc.as_object().map(|d| d.get("__versions").cloned()) else {
        return Err(bad(format!("{}: aio's state is not an object of cells; left as it is", from.display())));
    };
    if let Some(dir) = store.parent() {
        crate::paths::private_dir(dir)?;
    }
    let making = store.with_extension("importing");
    _ = std::fs::remove_file(&making);
    let made = (|| {
        let db = Connection::open(&making).map_err(|e| format!("storage: {e}"))?;
        db.execute_batch("CREATE TABLE aio_kv (k TEXT PRIMARY KEY, v TEXT NOT NULL)")
            .map_err(|e| format!("storage: {e}"))?;
        db.execute("INSERT INTO aio_kv (k, v) VALUES ('state', ?1)", [&text]).map_err(|e| format!("storage: {e}"))?;
        put(&db, &format!("{app}:__schema"), &json!(SCHEMA))?;
        if let Some(v) = versions.filter(Value::is_object) {
            put(&db, &format!("{app}:__versions"), &v)?;
        }
        db.close().map_err(|(_, e)| format!("storage: {e}"))
    })();
    if let Err(e) = made {
        _ = std::fs::remove_file(&making);
        return Err(io::Error::other(e));
    }
    std::fs::rename(&making, store)?;
    Ok(true)
}

/// Set the files `names` in `data` aside as `<name>.pre-migration`, each
/// with its `-wal` and `-shm` and made private (0600), never deleted: a
/// store the app no longer opens ([`crate::config::Data::retire`], aio's
/// retired `state.db`). A name is set aside whole or not at all: one
/// already set aside (or with any file whose aside is taken) is left where
/// it is, so the first copy is never replaced and a database never parted
/// from its WAL. Returns what was set aside.
pub fn retire(data: &Path, names: &[String]) -> io::Result<Vec<PathBuf>> {
    let mut out = vec![];
    for name in names {
        let at = |ext: &str| (data.join(format!("{name}{ext}")), data.join(format!("{name}{ext}.pre-migration")));
        // The database last: a crash midway leaves it in place, set aside next time.
        let exts = ["-wal", "-shm", ""];
        if at("").1.exists() || exts.iter().map(|e| at(e)).any(|(from, to)| from.is_file() && to.exists()) {
            continue;
        }
        for ext in exts {
            let (from, to) = at(ext);
            if !from.is_file() {
                continue;
            }
            #[cfg(unix)]
            std::fs::set_permissions(&from, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
            std::fs::rename(&from, &to)?;
            out.push(to);
        }
    }
    Ok(out)
}

/// A cell field bound to aio's `db:` table: `(field, table, key, columns)`
/// ([`crate::CellData::TABLES`]).
pub type Bound = (&'static str, &'static str, Option<&'static str>, Option<crate::columns::Columns>);

/// A `#[aio_cell]` field ([`crate::CellData::AIO_CELLS`]): aio cell `cell`'s whole slice,
/// kept as the field's own cell type keeps it: its id, version, `migrate`,
/// `#[transient]` and `#[table]` fields.
#[derive(Clone, Copy, Debug)]
pub struct Slice {
    pub field: &'static str,
    pub cell: &'static str,
    pub version: u32,
    /// Its type converts state across versions (`migrate = f`).
    pub migrates: bool,
    pub transient: &'static [&'static str],
    pub include: &'static [&'static str],
    pub tables: &'static [Bound],
    pub migrate: fn(Value, u32) -> Result<Value, String>,
    /// A newer build's slice as this build's type reads it (its fields only).
    pub fit: fn(Value) -> Result<Value, String>,
}

impl Slice {
    /// Field `field`, of cell type `C`.
    pub const fn of<C: crate::CellData>(field: &'static str) -> Self {
        Slice {
            field,
            cell: C::ID,
            version: C::VERSION,
            migrates: C::MIGRATES,
            transient: C::TRANSIENT,
            include: C::PERSIST_INCLUDE,
            tables: C::TABLES,
            migrate: up::<C>,
            fit: fit::<C>,
        }
    }
}

/// A `#[aio_cell]` field's type: its cell type, as is or in a [`crate::Big`].
#[doc(hidden)]
pub trait SliceType {
    type Cell: crate::CellData;
}

impl<C: crate::CellData> SliceType for C {
    type Cell = C;
}

impl<C: crate::CellData> SliceType for crate::Big<C> {
    type Cell = C;
}

/// A slice read as `C` and written again: `C`'s fields only.
fn fit<C: crate::CellData>(v: Value) -> Result<Value, String> {
    serde_json::from_value::<C>(v).and_then(serde_json::to_value).map_err(|e| e.to_string())
}

/// `C`'s `migrate`, slice to slice.
fn up<C: crate::CellData>(old: Value, from: u32) -> Result<Value, String> {
    serde_json::to_value(C::migrate(old, from)?).map_err(|e| e.to_string())
}

/// A column as `PRAGMA table_info` says it.
#[derive(Clone, Debug, PartialEq)]
struct Column {
    name: String,
    ty: String,
    not_null: bool,
    /// Its default, as SQL text.
    default: Option<String>,
    pk: bool,
}

impl Column {
    /// What `ALTER TABLE … ADD COLUMN` adds.
    fn sql(&self) -> String {
        let mut s = format!("{} {}", quoted(&self.name), self.ty);
        if self.not_null {
            s.push_str(" NOT NULL");
        }
        if let Some(d) = &self.default {
            s.push_str(&format!(" DEFAULT {d}"));
        }
        s
    }

    /// Rows already there get a value: its default, or NULL when allowed.
    fn addable(&self) -> bool {
        !self.pk && (!self.not_null || self.default.is_some())
    }
}

fn table_info(db: &Connection, table: &str) -> Result<Vec<Column>, String> {
    let mut q = db.prepare(&format!("PRAGMA table_info({})", quoted(table))).map_err(|e| format!("storage: {e}"))?;
    q.query_map([], |r| {
        Ok(Column {
            name: r.get(1)?,
            ty: r.get(2)?,
            not_null: r.get(3)?,
            default: r.get(4)?,
            pk: r.get::<_, i64>(5)? > 0,
        })
    })
    .and_then(|r| r.collect())
    .map_err(|e| format!("storage: {e}"))
}

/// SQLite's type affinity (datatype3 §3.1): `INT` and `INTEGER` are one.
fn affinity(ty: &str) -> &'static str {
    let t = ty.to_uppercase();
    match () {
        _ if t.contains("INT") => "INTEGER",
        _ if ["CHAR", "CLOB", "TEXT"].iter().any(|x| t.contains(x)) => "TEXT",
        _ if t.is_empty() || t.contains("BLOB") => "BLOB",
        _ if ["REAL", "FLOA", "DOUB"].iter().any(|x| t.contains(x)) => "REAL",
        _ => "NUMERIC",
    }
}

/// Table `table`'s columns as `cols` (its SQL column list) declares them,
/// with the database in memory that made them.
fn declared(table: &str, cols: &str) -> Result<(Vec<Column>, Connection), String> {
    let scratch = Connection::open_in_memory().map_err(|e| format!("storage: {e}"))?;
    scratch
        .execute_batch(&format!("CREATE TABLE {} ({cols})", quoted(table)))
        .map_err(|e| format!("aio table {table}: its columns don't make a table: {e}"))?;
    Ok((table_info(&scratch, table)?, scratch))
}

/// aio's `initSchema` for one bound table: made as `cols` (its SQL column
/// list) declares it, and a stored older shape brought to it without losing
/// data (aio's `reconcileTable`, looser): a column renamed only in case takes
/// the declared case; a missing column is added with its default (a `NOT
/// NULL` one without a default holds NULL in the rows there, read as
/// [`filled`] says); an empty table that lacks something, or has what no
/// write fills, is made again (its indexes and triggers with it). A stored
/// column no longer declared stays with its data; when its `NOT NULL` can't
/// be met by a neutral value ([`bound_by`]), the rule goes, `keep` having
/// kept the file first. Only a missing primary key refuses: rows have no
/// value for it. A changed type or nullability is only said.
pub(crate) fn declare(
    db: &Connection,
    table: &str,
    cols: &str,
    keep: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let refused = |why: String| format!("aio table {table}: {why}");
    let made = format!("CREATE TABLE IF NOT EXISTS {} ({cols})", quoted(table));
    let (want, _) = declared(table, cols)?;
    if !has_table(db, table)? {
        return db.execute_batch(&made).map_err(|e| refused(e.to_string()));
    }
    let st = |e: rusqlite::Error| refused(e.to_string());
    let is_declared = |n: &str| want.iter().any(|c| c.name == n);
    let mut have = table_info(db, table)?;
    for w in &want {
        let Some(s) = have.iter_mut().find(|s| s.name != w.name && s.name.eq_ignore_ascii_case(&w.name)) else {
            continue;
        };
        if is_declared(&s.name) {
            continue;
        }
        db.execute_batch(&format!(
            "ALTER TABLE {} RENAME COLUMN {} TO {}",
            quoted(table),
            quoted(&s.name),
            quoted(&w.name)
        ))
        .map_err(st)?;
        crate::warn!(cat: "db", "table {table}: column {} renamed to {}, as declared", s.name, w.name);
        s.name = w.name.clone();
    }
    for (w, s) in want.iter().filter_map(|w| Some((w, have.iter().find(|s| s.name == w.name)?))) {
        if affinity(&w.ty) != affinity(&s.ty) {
            crate::warn!(cat: "db", "table {table}: column {} is stored as {} but declared {}; SQLite keeps the stored type", w.name, s.ty, w.ty);
        }
        if !w.pk && w.not_null != s.not_null {
            let (d, k) = if w.not_null { ("NOT NULL", "nullable") } else { ("nullable", "NOT NULL") };
            crate::warn!(cat: "db", "table {table}: column {} is declared {d} but stored {k}; the stored rule is the one in effect", w.name);
        }
    }
    let missing: Vec<&Column> = want.iter().filter(|w| !have.iter().any(|s| s.name == w.name)).collect();
    let unmet: Vec<&Column> =
        have.iter().filter(|s| !is_declared(&s.name) && s.not_null && s.default.is_none()).collect();
    if missing.is_empty() && unmet.is_empty() {
        return Ok(());
    }
    let n: i64 = db.query_row(&format!("SELECT COUNT(*) FROM {}", quoted(table)), [], |r| r.get(0)).map_err(st)?;
    if n == 0 {
        return remake(db, table, &made).map_err(refused);
    }
    if let Some(c) = missing.iter().find(|c| c.pk) {
        return Err(refused(format!(
            "it holds {n} row(s) and lacks its primary key {0}, which no default can fill: declare the key it has, or \
             move its rows to a new table\n  to start the app empty: ax reset <app> (the data is moved to a backup; \
             `ax restore` brings it back)",
            c.name
        )));
    }
    for c in missing {
        let (t, name) = (quoted(table), quoted(&c.name));
        let added = match c.addable() {
            true => db.execute_batch(&format!("ALTER TABLE {t} ADD COLUMN {}", c.sql())),
            false => Err(rusqlite::Error::InvalidQuery),
        };
        // A default SQLite works out for each row (CURRENT_TIMESTAMP) can't be
        // added to rows: they get it once.
        if added.is_err() {
            let fill = c.default.as_ref().map_or(String::new(), |d| format!("UPDATE {t} SET {name} = ({d});"));
            let tx = db.unchecked_transaction().map_err(st)?;
            tx.execute_batch(&format!("ALTER TABLE {t} ADD COLUMN {name} {}; {fill}", c.ty)).map_err(st)?;
            tx.commit().map_err(st)?;
        }
        let rows = match &c.default {
            Some(d) => format!("its {n} row(s) take its default {d}"),
            None if c.not_null => {
                format!(
                    "its {n} row(s) read it as empty (0, '', false): a DEFAULT in its declaration says another value"
                )
            }
            None => format!("its {n} row(s) have none (null)"),
        };
        crate::warn!(cat: "db", "table {table}: column {} added; {rows}", c.name);
    }
    for c in unmet.into_iter().filter(|c| !c.pk) {
        if !bound_by(db, table, &c.name)? {
            continue;
        }
        keep()?;
        db.execute_batch(&format!("ALTER TABLE {} ALTER COLUMN {} DROP NOT NULL", quoted(table), quoted(&c.name)))
            .map_err(st)?;
        crate::warn!(cat: "db", "table {table}: column {} is no longer declared: its NOT NULL is dropped, so new rows can leave it empty; its data stays", c.name);
    }
    Ok(())
}

/// Whether a rule of `table` may refuse column `col` a neutral value (or
/// drop another row for it): a unique index, a foreign key, a `CHECK`. NULL
/// passes all of them.
fn bound_by(db: &Connection, table: &str, col: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_index_list(?1) l, pragma_index_info(l.name) i WHERE l.\"unique\" AND i.name = ?2)
             OR EXISTS (SELECT 1 FROM pragma_foreign_key_list(?1) WHERE \"from\" = ?2 COLLATE NOCASE)
             OR EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 AND sql LIKE '%CHECK%')",
        [table, col],
        |r| r.get(0),
    )
    .map_err(|e| format!("storage: {e}"))
}

/// An empty table made again in its declared shape, its own indexes and
/// triggers kept (one that no longer fits is said and left out).
fn remake(db: &Connection, table: &str, made: &str) -> Result<(), String> {
    let st = |e: rusqlite::Error| e.to_string();
    let mut q = db
        .prepare("SELECT name, sql FROM sqlite_master WHERE tbl_name = ?1 AND type IN ('index', 'trigger') AND sql IS NOT NULL ORDER BY rowid")
        .map_err(st)?;
    let objects: Vec<(String, String)> =
        q.query_map([table], |r| Ok((r.get(0)?, r.get(1)?))).and_then(|r| r.collect()).map_err(st)?;
    let tx = db.unchecked_transaction().map_err(st)?;
    tx.execute_batch(&format!("DROP TABLE {}; {made}", quoted(table))).map_err(st)?;
    for (name, sql) in objects {
        if let Err(e) = tx.execute_batch(&sql) {
            crate::warn!(cat: "db", "table {table}: made again, but {name} no longer fits it ({e}): {sql}");
        }
    }
    tx.commit().map_err(st)?;
    crate::warn!(cat: "db", "table {table}: empty and its columns changed; made again as declared");
    Ok(())
}

/// aio's record of the bound tables it has written once
/// (`state-sync.ts`): an empty one of them is empty on purpose.
const SYNCED: &str = "aio_synced_tables";

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A column as a bound row's value goes in and comes out of it: a `bool` as
/// 0/1 in a `BOOLEAN` column, a list or an object as JSON text in a `JSON`
/// one, each value as its JSON text (aio-rs's [`crate::columns::boolean`],
/// [`crate::columns::json`]); in any other, a number, a string or null, as
/// aio stores them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plain,
    Bool,
    Json,
}

impl Kind {
    fn of(ty: &str) -> Self {
        match ty.to_ascii_uppercase().as_str() {
            "BOOLEAN" => Kind::Bool,
            "JSON" => Kind::Json,
            _ => Kind::Plain,
        }
    }
}

/// One of a table's columns: its name, whether it is the primary key, its
/// kind, and for a `NOT NULL` one without a default the neutral value that
/// meets it.
type Col = (String, bool, Kind, Option<rusqlite::types::Value>);

/// The neutral value of a column of type `ty`: an empty text, or 0.
fn neutral(ty: &str) -> rusqlite::types::Value {
    match (Kind::of(ty), affinity(ty)) {
        (Kind::Json, _) | (_, "TEXT" | "BLOB") => String::new().into(),
        _ => 0.into(),
    }
}

/// Table `table`'s columns; `None`: no such table.
fn columns(db: &Connection, table: &str) -> Result<Option<Vec<Col>>, String> {
    if !has_table(db, table)? {
        return Ok(None);
    }
    let col = |c: Column| {
        let need = (c.not_null && c.default.is_none()).then(|| neutral(&c.ty));
        (c.name, c.pk, Kind::of(&c.ty), need)
    };
    let mut cols: Vec<Col> = table_info(db, table)?.into_iter().map(col).collect();
    // A key of many columns is no one column's: such rows are written whole.
    if cols.iter().filter(|c| c.1).count() > 1 {
        cols.iter_mut().for_each(|c| c.1 = false);
    }
    Ok(Some(cols))
}

fn synced(db: &Connection, table: &str) -> Result<bool, String> {
    if !has_table(db, SYNCED)? {
        return Ok(false);
    }
    db.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {SYNCED} WHERE name = ?1)"), [table], |r| r.get(0))
        .map_err(|e| format!("storage: {e}"))
}

/// Every row of `table` (columns `cols`) as aio reads it (`SELECT *`): an
/// object of its columns, numbers, strings and nulls (a blob as its bytes);
/// a `BOOLEAN` column's 0/1 as a bool, a `JSON` column's text as its value.
fn rows(db: &Connection, table: &str, cols: &[Col]) -> Result<Vec<Value>, String> {
    use rusqlite::types::ValueRef;
    let err = |e: rusqlite::Error| format!("aio table {table}: {e}");
    let mut q = db.prepare(&format!("SELECT * FROM {}", quoted(table))).map_err(err)?;
    let names: Vec<(String, Kind)> = q
        .column_names()
        .map(|n| (n.to_string(), cols.iter().find(|c| c.0 == n).map_or(Kind::Plain, |c| c.2)))
        .collect();
    let rows = q
        .query_map([], |r| {
            let mut m = Map::new();
            for (i, (n, kind)) in names.iter().enumerate() {
                let v = match (r.get_ref(i)?, kind) {
                    (ValueRef::Integer(b @ (0 | 1)), Kind::Bool) => json!(b == 1),
                    (ValueRef::Text([]), Kind::Json) => Value::Null,
                    (ValueRef::Text(t), Kind::Json) => {
                        serde_json::from_slice(t).unwrap_or_else(|_| json!(String::from_utf8_lossy(t)))
                    }
                    (v, _) => plain(v),
                };
                m.insert(n.clone(), v);
            }
            Ok(Value::Object(m))
        })
        .and_then(|r| r.collect::<Result<Vec<_>, _>>())
        .map_err(err)?;
    Ok(rows)
}

/// A stored value as aio reads it.
fn plain(v: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef;
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => json!(b),
    }
}

/// A map binding's key for a row's key value (aio's `String(row[pk])`).
fn key_of(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), String::from)
}

/// A bound row, with its key when the binding has one.
type Row = (Option<String>, Map<String, Value>);

/// The rows a bound field holds, by key when it has one (the map's key
/// must be its row's, as aio checks).
fn rows_of(v: &Value, key: Option<&str>) -> Result<Vec<Row>, String> {
    let row = |r: &Value| r.as_object().cloned().ok_or_else(|| format!("a row is {r}, not an object"));
    match v {
        Value::Null => Ok(vec![]),
        Value::Array(a) => a.iter().map(|r| Ok((key.map(|k| key_of(&r[k])), row(r)?))).collect(),
        Value::Object(m) => m
            .iter()
            .map(|(k, r)| match key {
                Some(col) if key_of(&r[col]) == *k => Ok((Some(k.clone()), row(r)?)),
                Some(col) => Err(format!("the row under {k:?} has {col} = {}", r[col])),
                None => Err("a map needs #[table(\"name\", key = \"col\")]".into()),
            })
            .collect(),
        v => Err(format!("{v} is not rows")),
    }
}

/// The stored columns the app doesn't know: in none of the rows before nor
/// of the new ones, nor `known`. A key is never one.
fn unknown<'a>(cols: &'a [Col], known: &[String], of: &[&Value]) -> Vec<&'a Col> {
    let mut left: Vec<&Col> = cols.iter().filter(|c| !c.1 && !known.contains(&c.0)).collect();
    let mut seen = |r: &Value| {
        if let Some(r) = r.as_object().filter(|_| !left.is_empty()) {
            left.retain(|c| !r.contains_key(&c.0));
        }
    };
    for rows in of {
        match rows {
            Value::Array(a) => a.iter().for_each(&mut seen),
            Value::Object(m) => m.values().for_each(&mut seen),
            _ => {}
        }
    }
    left
}

/// A row's values as a key, for a row without one (pure): the empty ones
/// left out (a column added since holds NULL, read as empty), a number the
/// same whether the column stored it whole or not.
fn content(r: &Map<String, Value>, but: &[&Col]) -> String {
    let said = |v: &Value| match v {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) if s.is_empty() => None,
        Value::Number(n) => match n.as_i64().map_or_else(|| n.as_f64().unwrap_or(0.0).to_string(), |n| n.to_string()) {
            n if n == "0" => None,
            n => Some(n),
        },
        v => Some(v.to_string()),
    };
    let kept = r.iter().filter(|(k, _)| !but.iter().any(|c| c.0 == **k));
    let vals: std::collections::BTreeMap<_, _> = kept.filter_map(|(k, v)| Some((k, said(v)?))).collect();
    format!("{vals:?}")
}

/// Write `new`'s rows into `table` (columns `cols`): with a key and the
/// rows synced before (`old`), only what changed; else all of them. A row
/// aio couldn't store (a column the table lacks, a value SQLite can't hold)
/// refuses the commit, as aio refuses it. A column the app doesn't know
/// (`left`: [`unknown`]) keeps what its row held, found by the key, or
/// without one by the row's other values; in a new row it is empty.
fn sync(
    db: &Connection,
    table: &str,
    cols: &[Col],
    key: Option<&str>,
    old: Option<&Value>,
    new: &Value,
    left: &[&Col],
) -> Result<(), String> {
    use rusqlite::types::Value as Sql;
    let pk = key.or_else(|| cols.iter().find(|c| c.1).map(|c| c.0.as_str()));
    let keyed = |v: &Value| rows_of(v, pk);
    let new = keyed(new)?;
    let st = |e: rusqlite::Error| format!("storage: {e}");
    // A key or plain value as it is stored: a number stays one (an untyped
    // column keeps 5 apart from '5').
    let bind = |v: &Value| -> rusqlite::types::Value {
        match v {
            Value::String(s) => s.clone().into(),
            Value::Number(n) => n.as_i64().map_or_else(|| n.as_f64().unwrap_or(f64::NAN).into(), Into::into),
            v => v.to_string().into(),
        }
    };
    let mut neutral: Vec<(&str, &Sql)> = vec![];
    for c in left {
        if let Some(v) = &c.3
            && !bound_by(db, table, &c.0)?
        {
            neutral.push((&c.0, v));
        }
    }
    let left_sql = left.iter().map(|c| quoted(&c.0)).collect::<Vec<_>>().join(", ");
    let left_of = |r: &rusqlite::Row<'_>| (0..left.len()).map(|i| r.get::<_, Sql>(i)).collect::<Result<Vec<_>, _>>();
    let upsert = |r: &Map<String, Value>, held: Option<Vec<Sql>>| -> Result<(), String> {
        let mut names = vec![];
        let mut vals: Vec<Sql> = vec![];
        for (k, v) in r {
            let Some(col) = cols.iter().find(|c| c.0 == *k) else {
                return Err(format!("the table has no column {k}"));
            };
            names.push(quoted(k));
            vals.push(match (v, col.2) {
                (Value::Null, _) => rusqlite::types::Value::Null,
                // Every value as its JSON text: a string reads back a string.
                (v, Kind::Json) => v.to_string().into(),
                (v @ (Value::String(_) | Value::Number(_)), _) => bind(v),
                (Value::Bool(b), Kind::Bool) => i64::from(*b).into(),
                (v, _) => {
                    return Err(format!(
                        "{k} = {v}: a column holds a number, a string or null (as in aio); a bool needs a BOOLEAN \
                         column and a list or an object a JSON one (aio::columns::boolean, json)"
                    ));
                }
            });
        }
        match held {
            Some(held) => {
                names.extend(left.iter().map(|c| quoted(&c.0)));
                vals.extend(held);
            }
            None => {
                for (c, v) in &neutral {
                    names.push(quoted(c));
                    vals.push((*v).clone());
                }
            }
        }
        let marks = vec!["?"; names.len()].join(", ");
        let sql = format!("INSERT OR REPLACE INTO {} ({}) VALUES ({marks})", quoted(table), names.join(", "));
        db.execute(&sql, rusqlite::params_from_iter(vals)).map(drop).map_err(st)
    };
    // By key only while each row has its own: rows that share one (an
    // id-less row's null) are written whole, as a table without a key is.
    let distinct = |pk: &str, rows: &[Row]| {
        let mut seen = std::collections::HashSet::new();
        rows.iter().all(|(k, r)| r.get(pk).is_some_and(|v| !v.is_null()) && seen.insert(k.clone()))
    };
    let old = match (pk, old) {
        (Some(pk), Some(old)) => Some((pk, keyed(old)?)),
        _ => None,
    };
    match old.filter(|(pk, old)| distinct(pk, old) && distinct(pk, &new)) {
        Some((pk, old)) => {
            let kept: std::collections::HashSet<&Option<String>> = new.iter().map(|(k, _)| k).collect();
            for (_, r) in old.iter().filter(|(k, _)| !kept.contains(k)) {
                let sql = format!("DELETE FROM {} WHERE {} = ?1", quoted(table), quoted(pk));
                db.execute(&sql, [bind(&r[pk])]).map_err(st)?;
            }
            let old: std::collections::HashMap<_, _> = old.into_iter().collect();
            let held = format!("SELECT {left_sql} FROM {} WHERE {} = ?1", quoted(table), quoted(pk));
            for (_, r) in new.iter().filter(|(k, r)| old.get(k) != Some(r)) {
                let held = match left.is_empty() {
                    true => None,
                    false => db.query_row(&held, [bind(&r[pk])], left_of).optional().map_err(st)?,
                };
                upsert(r, held)?;
            }
        }
        None => {
            let by = pk.filter(|pk| distinct(pk, &new));
            let name = |r: &Map<String, Value>| match by {
                Some(pk) => key_of(&r[pk]),
                None => content(r, left),
            };
            let mut held: std::collections::HashMap<String, std::collections::VecDeque<Vec<Sql>>> = Default::default();
            if !left.is_empty() {
                let mut q = db.prepare(&format!("SELECT {left_sql} FROM {}", quoted(table))).map_err(st)?;
                let kept = q.query_map([], left_of).and_then(|r| r.collect::<Result<Vec<_>, _>>()).map_err(st)?;
                for (r, kept) in rows(db, table, cols)?.iter().zip(kept) {
                    if let Some(r) = r.as_object().filter(|r| by.is_none_or(|pk| r.contains_key(pk))) {
                        held.entry(name(r)).or_default().push_back(kept);
                    }
                }
            }
            db.execute(&format!("DELETE FROM {}", quoted(table)), []).map_err(st)?;
            for (_, r) in &new {
                let held = held.get_mut(&name(r)).filter(|_| !left.is_empty()).and_then(|h| h.pop_front());
                upsert(r, held)?;
            }
        }
    }
    db.execute_batch(&format!("CREATE TABLE IF NOT EXISTS {SYNCED} (name TEXT PRIMARY KEY NOT NULL)")).map_err(st)?;
    db.execute(&format!("INSERT OR IGNORE INTO {SYNCED} (name) VALUES (?1)"), [table]).map_err(st)?;
    Ok(())
}

/// A value missing from rows (or NULL: the column was added to rows that had
/// none) of a column declared `NOT NULL`, read as its declared default, else
/// as empty: `0`, `""`, `false`; of a `JSON` column, `json`, or left out (the
/// row type's own default). The columns filled.
pub(crate) fn filled(rows: &mut Value, table: &str, cols: &str, json: Option<&Value>) -> Result<Vec<String>, String> {
    let mut rows: Vec<_> = match rows {
        Value::Array(a) => a.iter_mut().filter_map(Value::as_object_mut).collect(),
        Value::Object(m) => m.values_mut().filter_map(Value::as_object_mut).collect(),
        _ => vec![],
    };
    let (cols, scratch) = declared(table, cols)?;
    let mut out = vec![];
    for c in cols.iter().filter(|c| c.not_null && !c.pk) {
        let mut lacks: Vec<_> = rows.iter_mut().filter(|r| r.get(&c.name).is_none_or(Value::is_null)).collect();
        if lacks.is_empty() {
            continue;
        }
        let v = match &c.default {
            Some(d) => scratch
                .query_row(&format!("SELECT ({d})"), [], |r| Ok(plain(r.get_ref(0)?)))
                .map_err(|e| format!("aio table {table}: the default of {}: {e}", c.name))?,
            None => plain(rusqlite::types::ValueRef::from(&neutral(&c.ty))),
        };
        let v = match (Kind::of(&c.ty), v) {
            (Kind::Bool, v) => Some(json!(v.as_i64().is_some_and(|n| n != 0))),
            (Kind::Json, v) => v.as_str().and_then(|t| serde_json::from_str(t).ok()).or_else(|| json.cloned()),
            (_, v) => Some(v),
        };
        for r in &mut lacks {
            match &v {
                Some(v) => _ = r.insert(c.name.clone(), v.clone()),
                None => _ = r.remove(&c.name),
            }
        }
        out.push(c.name.clone());
    }
    Ok(out)
}

/// The columns `(field.column, part of the key)` of these bound tables that
/// hold data and that `columns` no longer declares; a table bound without
/// `columns` declares none.
pub(crate) fn unused(db: &Connection, tables: &[Bound]) -> Result<Vec<(String, bool)>, String> {
    let mut out = vec![];
    for &(field, table, _, cols) in tables {
        let Some(cols) = cols else { continue };
        let (want, _) = declared(table, &cols.sql()?)?;
        for c in table_info(db, table)?.into_iter().filter(|c| !want.iter().any(|w| w.name == c.name)) {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {} WHERE {} IS NOT NULL)", quoted(table), quoted(&c.name));
            if db.query_row(&sql, [], |r| r.get(0)).map_err(|e| format!("storage: {e}"))? {
                out.push((format!("{field}.{}", c.name), c.pk));
            }
        }
    }
    Ok(out)
}

/// Is `col` part of the primary key of the table bound to field `field`?
pub(crate) fn keyed_by(db: &Connection, tables: &[Bound], field: &str, col: &str) -> Result<bool, String> {
    let Some(t) = tables.iter().find(|t| t.0 == field) else { return Ok(false) };
    Ok(table_info(db, t.1)?.iter().any(|c| c.name == col && c.pk))
}

/// The bound fields' rows, by field, as aio places them: of each table the
/// file has, but an empty one never synced (the field keeps its own value).
pub(crate) fn bound(db: &Connection, tables: &[Bound]) -> Result<Map<String, Value>, String> {
    let mut got = Map::new();
    for &(field, table, key, declared) in tables {
        let Some(cols) = columns(db, table)? else { continue };
        let rows = rows(db, table, &cols)?;
        if rows.is_empty() && !synced(db, table)? {
            continue;
        }
        let nulls = rows.iter().filter_map(Value::as_object).any(|r| r.values().any(Value::is_null));
        let mut v = match key {
            Some(k) => Value::Object(rows.into_iter().map(|r| (key_of(&r[k]), r)).collect()),
            None => Value::Array(rows),
        };
        if let Some(cols) = declared.filter(|_| nulls) {
            filled(&mut v, table, &cols.sql()?, None)?;
        }
        got.insert(field.into(), v);
    }
    Ok(got)
}

/// Cell `cell`'s bound fields taken out of `state` into the tables the file
/// has (what changed since `prev`, by key), each table marked synced; a
/// field without its table stays in `state`.
pub(crate) fn write_bound(
    db: &Connection,
    cell: &str,
    state: &mut Value,
    prev: Option<&Value>,
    tables: &[Bound],
) -> Result<(), String> {
    for &(field, table, key, declared_as) in tables {
        let Some(cols) = columns(db, table)? else { continue };
        let new = state.as_object_mut().and_then(|m| m.remove(field)).unwrap_or(Value::Null);
        let was = prev.and_then(|p| p.get(field));
        let old = was.filter(|_| synced(db, table).unwrap_or(false));
        if old != Some(&new) {
            // The rows before say what the app knows; without them, what it declares.
            let known = match (was, declared_as) {
                (None, Some(c)) => declared(table, &c.sql()?)?.0.into_iter().map(|c| c.name).collect(),
                _ => vec![],
            };
            let left = unknown(&cols, &known, &[was.unwrap_or(&Value::Null), &new]);
            sync(db, table, &cols, key, old, &new, &left)
                .map_err(|e| format!("{cell}.{field} (aio table {table}): {e}"))?;
        }
    }
    Ok(())
}

/// Where one app's cells live in `aio_kv`: found at open, kept by every write.
#[derive(Clone, Debug)]
pub(crate) struct Kv {
    app: String,
    /// aio's `persistKey` (`state` unless stamped otherwise).
    key: String,
    /// One row per cell (`<key>\x1f<cell>`), else one document row `<key>`.
    multi: bool,
    /// Stored fields the build doesn't declare, as (cell, key path in its
    /// slice): every write of the slice keeps them (`store::Odd::carried`).
    pub(crate) carried: Vec<(String, Vec<String>)>,
}

pub(crate) const KV_TABLE: &str = "CREATE TABLE IF NOT EXISTS aio_kv (k TEXT PRIMARY KEY, v TEXT NOT NULL)";

fn get(db: &Connection, k: &str) -> Result<Option<Value>, String> {
    let text: Option<String> = db
        .query_row("SELECT v FROM aio_kv WHERE k = ?1", [k], |r| r.get(0))
        .optional()
        .map_err(|e| format!("storage: {e}"))?;
    text.map(|t| serde_json::from_str(&t).map_err(|e| format!("aio_kv row {k:?} is not JSON: {e}"))).transpose()
}

fn put(db: &Connection, k: &str, v: &Value) -> Result<(), String> {
    db.execute(
        "INSERT INTO aio_kv (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![k, v.to_string()],
    )
    .map(|_| ())
    .map_err(|e| format!("storage: {e}"))
}

fn has_table(db: &Connection, name: &str) -> Result<bool, String> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)", [name], |r| r.get(0))
        .map_err(|e| format!("storage: {e}"))
}

/// The method of cell `k` that aio's `<cell>:<method>` is (pure): `k`'s own
/// under its id; under a `#[aio_cell]` field's cell `<cell>_<method>` when `k`
/// has it, else `<method>`. `None`: no cell of `k`'s, or an internal method.
pub(crate) fn method_of(k: &crate::kind::Kind, cell: &str, method: &str) -> Option<String> {
    if method.is_empty() || method.starts_with("__") {
        return None;
    }
    if cell == k.id {
        return Some(method.into());
    }
    k.aio_cells.iter().any(|s| s.cell == cell).then(|| {
        let own = format!("{cell}_{method}");
        if k.methods.contains(&own.as_str()) { own } else { method.into() }
    })
}

/// One aio journal entry past the store's watermark, as aio-rs replays it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Journaled {
    /// `<cell>:<method>`: the call, its arguments, who made it, when.
    Call { seq: i64, method: String, args: Value, by: crate::By, at: i64 },
    /// aio's time travel (or a cell's reaction): the saved fields it left the
    /// cell with, by field as the cell's state holds them.
    State { seq: i64, saved: Map<String, Value>, at: i64 },
    /// A call this build can't run: set aside in the cell's log, said.
    Aside { seq: i64, method: String, args: Value, by: crate::By, at: i64, why: String },
    /// No change to replay: aio's own bookkeeping, a call on a cell that saves
    /// nothing, or one the port's hook skips (said).
    Skip { seq: i64, why: Option<String> },
}

impl Journaled {
    pub(crate) fn seq(&self) -> i64 {
        match self {
            Self::Call { seq, .. } | Self::State { seq, .. } | Self::Aside { seq, .. } | Self::Skip { seq, .. } => *seq,
        }
    }
}

/// A journal entry, and what of it is for other cells than the one asking.
#[derive(Debug)]
struct Line {
    seq: i64,
    line: Value,
    rest: Option<Value>,
}

/// aio's journal past the store's watermark, as one cell replays it.
#[derive(Debug, Default)]
pub(crate) struct Tail {
    /// The cell's entries, in order; empty: the tail is left to other cells.
    pub(crate) items: Vec<Journaled>,
    /// Calls of other cells in it: they wait in the store for their own.
    pub(crate) others: Vec<String>,
    /// Why none of the file's entries may run ([`journal_tail`]).
    pub(crate) gap: Option<String>,
    pub(crate) journal: PathBuf,
    lines: Vec<Line>,
    /// The store holds entries that wait ([`WAITS`]), or will.
    waits: bool,
    wm: i64,
    /// The newest entry, or the last one the journal dropped.
    pub(crate) last: i64,
}

/// How far the store's snapshot holds aio's journal once a commit is done:
/// its watermark, and the entries below it that wait for their own cell.
#[derive(Clone, Debug)]
pub(crate) struct Folded {
    wm: i64,
    waits: Option<Value>,
}

impl Tail {
    /// The store's place in the journal once the cell's entries up to `seq` ran.
    pub(crate) fn folded(&self, seq: i64) -> Folded {
        let wait = |l: &Line| match l.seq <= seq {
            true => l.rest.clone(),
            false => (l.seq <= self.wm).then(|| l.line.clone()),
        };
        Folded { wm: self.wm.max(seq), waits: self.waits.then(|| self.lines.iter().filter_map(wait).collect()) }
    }

    /// The journal as this boot read it, kept beside it: aio drops the
    /// entries the watermark passed at its next save. Named as aio names its
    /// own copy, so aio's cleaning of old journals reaches it. What to say.
    pub(crate) fn keep(&self) -> String {
        let mut to = self.journal.as_os_str().to_owned();
        to.push(format!(".unreplayed-{}", self.last));
        let to = PathBuf::from(to);
        match if to.exists() { Ok(0) } else { std::fs::copy(&self.journal, &to) } {
            Ok(_) => format!("a copy of the journal is kept as {}", to.display()),
            Err(e) => format!("copying the journal to {} failed ({e})", to.display()),
        }
    }
}

/// What an app says of an aio journal call aio-rs can't run as it is named
/// (an aio method the port renamed, or a cell it folded or dropped): see
/// [`on_journal`].
#[derive(Clone, Debug, PartialEq)]
pub enum Replay {
    /// Run as this method of the port's cell, with these arguments.
    As(String, Value),
    /// Nothing to run (its change is the port's no more, or comes back
    /// another way): skipped, the reason said at boot.
    Skip(String),
    /// Not run, as without a hook: the call is set aside in the cell's log
    /// ([`crate::PARKED`]), said at boot; another cell's is left to it.
    Refuse,
}

type Hook = std::sync::Arc<dyn Fn(&str, &str, &Value) -> Replay + Send + Sync>;

static HOOK: std::sync::RwLock<Option<Hook>> = std::sync::RwLock::new(None);

/// How this port replays an aio crash journal's call it can't run as named:
/// `f(cell, method, args)`, asked once per such call when the store opens
/// (set it in `main`, before the store opens). Without it such a call is set
/// aside in the cell's log ([`crate::PARKED`]) and the cell boots without what
/// it did. aio's journal holds its last debounce window (100 ms by default)
/// of calls not yet in the snapshot; a [`Replay::Skip`]ped one is gone for
/// aio too, once this store has written.
pub fn on_journal(f: impl Fn(&str, &str, &Value) -> Replay + Send + Sync + 'static) {
    *HOOK.write().unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::new(f));
}

thread_local! {
    static REPLAYING: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// Inside the [`on_journal`] hook: the id of the port cell whose store is
/// replaying the journal. A call of an aio cell the port folded is asked of
/// every port cell's store: the hook answers [`Replay::As`] for the one that
/// owns it, [`Replay::Refuse`] (left to its own cell) for the others.
pub fn replaying() -> Option<&'static str> {
    REPLAYING.get()
}

/// The hook's answer for `cell:method` (None: no hook, or it refused).
fn hooked(k: &crate::kind::Kind, own: bool, seq: i64, cell: &str, method: &str, e: &Value) -> Option<Journaled> {
    let hook = HOOK.read().unwrap_or_else(|e| e.into_inner()).clone()?;
    REPLAYING.set(Some(k.id));
    let answer = hook(cell, method, &args_of(e));
    REPLAYING.set(None);
    match answer {
        Replay::Refuse => None,
        // Another cell's call, as a method this cell lacks: that cell's.
        Replay::As(m, _) if !own && !k.methods.contains(&m.as_str()) => None,
        Replay::Skip(why) => {
            Some(Journaled::Skip { seq, why: Some(format!("journal entry {seq} ({cell}:{method}): {why}")) })
        }
        Replay::As(m, _) if !k.methods.contains(&m.as_str()) => {
            let name = if cell == k.id { method.to_string() } else { format!("{cell}:{method}") };
            Some(aside_of(seq, &name, e, format!("the port named `{m}` for it, no method of {}", k.id)))
        }
        Replay::As(method, args) => Some(call_of(seq, method, args, e)),
    }
}

fn args_of(e: &Value) -> Value {
    match &e["payload"]["args"] {
        Value::Null => json!([]),
        a => a.clone(),
    }
}

fn by_of(e: &Value) -> crate::By {
    e["user"]["id"].as_str().map_or(crate::By::System, |u| crate::By::User(u.into()))
}

fn call_of(seq: i64, method: String, args: Value, e: &Value) -> Journaled {
    Journaled::Call { seq, method, args, by: by_of(e), at: e["ts"].as_i64().unwrap_or(0) }
}

/// Entry `e` as one that can't run (`why`): its arguments, or what else it
/// holds as the only one.
fn aside_of(seq: i64, method: &str, e: &Value, why: String) -> Journaled {
    let args = match &e["payload"] {
        Value::Null => json!([]),
        p if p["args"].is_array() => p["args"].clone(),
        p => json!([p]),
    };
    Journaled::Aside { seq, method: method.into(), args, by: by_of(e), at: e["ts"].as_i64().unwrap_or(0), why }
}

/// The cells whose version stamp on journal entry `e` (`"v": {cell: n}`)
/// isn't this build's (aio's `staleStamps`): a newer one always, an older
/// one when the cell converts its state (`migrate`). Another cell's stamp
/// is its own store's to judge.
fn stale(k: &crate::kind::Kind, e: &Value) -> Vec<String> {
    let Some(v) = e["v"].as_object() else { return vec![] };
    v.iter()
        .filter_map(|(c, stamped)| {
            let (now, migrates) = match c == k.id {
                true => (k.version, k.migrates),
                false => k.aio_cells.iter().find(|s| s.cell == c).map(|s| (s.version, s.migrates))?,
            };
            let n = stamped.as_i64();
            let older = n.is_some_and(|n| n < i64::from(now));
            (n != Some(i64::from(now)) && (!older || migrates)).then(|| format!("{c:?} v{stamped} → v{now}"))
        })
        .collect()
}

/// The journal aio keeps for the store at `store` (aio's `aio-boot.ts`): a
/// store given by `dbPath` has `<dbPath>.journal` beside it; aio's own
/// `<data>/state.db` has `<data>/journal`. Its sidecar is `<journal>.base`.
pub(crate) fn journal_of(store: &Path) -> PathBuf {
    let mut beside = store.as_os_str().to_owned();
    beside.push(".journal");
    let beside = PathBuf::from(beside);
    match store.file_name() == Some("state.db".as_ref()) && !beside.exists() {
        true => crate::paths::parent(store).join("journal"),
        false => beside,
    }
}

/// The field of cell `k`'s state that aio cell `cell`'s slice is: `None` the
/// whole state, outer `None` no cell of `k`'s.
fn field_of(k: &crate::kind::Kind, cell: &str) -> Option<Option<&'static str>> {
    match k.aio_cells.iter().find(|s| s.cell == cell) {
        Some(s) => Some(Some(s.field)),
        None => (cell == k.id).then_some(None),
    }
}

/// A time-travel (or reaction) line for cell `k`: the saved fields it holds
/// of `k`'s slices, and the line without them, for the other cells it names.
fn jumped(k: &crate::kind::Kind, seq: i64, e: &Value) -> (Option<Journaled>, Option<Value>) {
    let (mut mine, mut held, mut others) = (Map::new(), false, false);
    let (mut rest, mut deltas) = (e.clone(), false);
    for part in ["cells", "keyframes", "deltas"] {
        let Some(cells) = rest["payload"].get_mut(part).and_then(Value::as_object_mut) else { continue };
        held |= !cells.is_empty();
        cells.retain(|cell, fields| {
            let Some(field) = field_of(k, cell) else {
                others = true;
                return true;
            };
            match (part, field) {
                ("deltas", _) => deltas = true,
                (_, Some(field)) => _ = mine.insert(field.into(), fields.take()),
                (_, None) => mine.extend(fields.as_object_mut().map(std::mem::take).unwrap_or_default()),
            }
            false
        });
    }
    let kind = e["type"].as_str().unwrap_or_default();
    let aside = |why: String| Some(aside_of(seq, kind, e, why));
    let stale = stale(k, e);
    let own = match () {
        _ if !held => aside("it carries no state".into()),
        _ if deltas => aside("it carries only what changed since an entry before it".into()),
        _ if mine.is_empty() => None,
        _ if !stale.is_empty() => aside(format!("it was written at another version ({})", stale.join(", "))),
        _ => Some(Journaled::State { seq, saved: mine, at: e["ts"].as_i64().unwrap_or(0) }),
    };
    (own, others.then_some(rest))
}

/// Journal entry `e` for cell `k` (pure but for the port's hook): what it
/// does here, and what of it is for other cells. An entry of no cell at all
/// is the first asker's.
fn entry(k: &crate::kind::Kind, seq: i64, e: &Value, retired: i64) -> (Option<Journaled>, Option<Value>) {
    let kind = e["type"].as_str().unwrap_or_default();
    let nothing = || (Some(Journaled::Skip { seq, why: None }), None);
    // A call on a cell that saves nothing (aio's `unstored`), any cell's: no
    // stored state to replay. An older aio's line below the marker of a boot
    // that recovered it (`__aioLegacyRecovered`): what it did is in later ones.
    if e["unstored"] == true || (e["fmt"].is_null() && seq < retired) {
        return nothing();
    }
    let Some((cell, m)) = kind.split_once(':') else {
        // aio's bookkeeping: a no-op to every build of aio's, too.
        return match kind.starts_with("__") {
            true => nothing(),
            false => (Some(aside_of(seq, kind, e, "it is no cell's call".into())), None),
        };
    };
    if kind == TIME_TRAVEL {
        return jumped(k, seq, e);
    }
    if cell == "aio" {
        return (Some(aside_of(seq, kind, e, "it is aio's own, no cell's call".into())), None);
    }
    if field_of(k, cell).is_none() {
        // Another cell's call: the port's hook may own it (a cell it folded in).
        return match hooked(k, false, seq, cell, m, e) {
            Some(j) => (Some(j), None),
            None => (None, Some(e.clone())),
        };
    }
    let (stale, name) = (stale(k, e), if cell == k.id { m } else { kind });
    let own = match method_of(k, cell, m) {
        _ if e["redacted"] == true => {
            aside_of(seq, name, e, "aio withheld its arguments (redactActions), so it can't run again".into())
        }
        _ if !stale.is_empty() => aside_of(
            seq,
            name,
            e,
            format!(
                "it ran at another version ({}): its method's old code on the old shape, so it can't run again",
                stale.join(", ")
            ),
        ),
        None => aside_of(seq, name, e, "it is aio's own, no method".into()),
        Some(method) if !k.methods.contains(&method.as_str()) => {
            let why = format!("{} has no method `{method}` to run it again", k.id);
            hooked(k, true, seq, cell, m, e).unwrap_or_else(|| aside_of(seq, name, e, why))
        }
        Some(method) => call_of(seq, method, args_of(e), e),
    };
    (Some(own), None)
}

/// aio's journal line of a time-travel jump, or of a cell's reaction: the
/// saved fields of every cell it changed.
const TIME_TRAVEL: &str = "aio:__timeTravel";

/// What `journal` (aio's `journal.ts`, one JSON entry a line; see
/// [`journal_of`]) holds past `kv`'s watermark for cell `k`, in order, with
/// the entries that wait in the store for it; empty when neither holds
/// anything of `k`'s. An entry that can't run again is an
/// [`Journaled::Aside`], as aio skips it; other cells' entries wait for
/// their own cells' stores once `k`'s ran. A store older than what the
/// journal already dropped (`<journal>.base`) runs none of it, as in aio: a
/// call would run on a state it never ran on. A torn line (a crash
/// mid-append) is skipped, as aio does.
pub(crate) fn journal_tail(k: &crate::kind::Kind, db: &Connection, kv: &Kv, journal: PathBuf) -> Result<Tail, String> {
    let wm = kv.journal_wm(db)?;
    let waiting = kv.journal_waits(db)?;
    let text = match std::fs::read(&journal) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(format!("{}: {e}", journal.display())),
    };
    let beside = |ext: &str| {
        let mut p = journal.as_os_str().to_owned();
        p.push(ext);
        PathBuf::from(p)
    };
    // An older aio kept its watermark in `<journal>.wm` only: the higher one
    // holds (aio's `journal.ts`), or what the snapshot holds runs twice.
    let wm = std::fs::read_to_string(beside(".wm"))
        .ok()
        .and_then(|t| t.trim().parse::<i64>().ok())
        .map_or(wm, |f| f.max(wm));
    let dropped = std::fs::read(beside(".base"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok()?["wm"].as_i64())
        .filter(|dropped| *dropped > wm);
    let mut lines = waiting.clone();
    for (i, line) in String::from_utf8_lossy(&text).lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        match serde_json::from_str::<Value>(line) {
            Ok(e) if e["type"] == "__aioBatch" => lines.extend(e["entries"].as_array().cloned().unwrap_or_default()),
            Ok(e) => lines.push(e),
            Err(_) => eprintln!(
                "WARN  [aio] data: {} line {} is torn (a crash mid-write): skipped, as aio does",
                journal.display(),
                i + 1
            ),
        }
    }
    let seq_of = |e: &Value| e["seq"].as_i64();
    let last = lines.iter().filter_map(seq_of).chain(dropped).max().unwrap_or(0);
    let retired = lines.iter().filter(|e| e["type"] == "__aioLegacyRecovered").filter_map(seq_of).max().unwrap_or(0);
    let mut tail = Tail { journal, wm, last, waits: !waiting.is_empty(), ..Tail::default() };
    for (i, line) in lines.into_iter().enumerate() {
        let waited = i < waiting.len();
        let Some(seq) = seq_of(&line).filter(|s| waited || (*s > wm && dropped.is_none())) else { continue };
        let (own, rest) = entry(k, seq, &line, retired);
        if let Some(e) = rest.as_ref().filter(|_| !waited) {
            tail.others.push(e["type"].as_str().unwrap_or_default().into());
        }
        tail.items.extend(own);
        tail.lines.push(Line { seq, line, rest });
    }
    tail.items.sort_by_key(Journaled::seq);
    tail.gap = dropped.map(|dropped| {
        format!(
            "the old aio app's journal dropped its calls up to {dropped}, but the store holds only those up to {wm} (it was put back to an older copy): running the later ones would make a state that never was, so none runs, as in aio"
        )
    });
    // Nothing of this cell's: the tail is its own cells' to run.
    if tail.gap.is_none() && tail.items.iter().all(|j| matches!(j, Journaled::Skip { why: None, .. })) {
        return Ok(Tail::default());
    }
    tail.waits |= !tail.others.is_empty();
    Ok(tail)
}

/// The `aio_kv` row (`<app>:<this>`) of journal entries below the watermark
/// that wait for the store of the cell they are of. aio reads its own names
/// only, and leaves it.
const WAITS: &str = "__journal_waits";

impl Kv {
    /// aio's journal watermark (`<app>:__journal_wm`): the last journal
    /// entry the snapshot holds (0: none).
    pub(crate) fn journal_wm(&self, db: &Connection) -> Result<i64, String> {
        Ok(get(db, &format!("{}:__journal_wm", self.app))?.and_then(|v| v.as_i64()).unwrap_or(0))
    }

    /// The journal entries that wait for their own cell's store ([`WAITS`]).
    fn journal_waits(&self, db: &Connection) -> Result<Vec<Value>, String> {
        let got = get(db, &format!("{}:{WAITS}", self.app))?;
        Ok(got.and_then(|v| v.as_array().cloned()).unwrap_or_default())
    }

    /// Move aio's journal watermark as `to` says, in `db`'s transaction (with
    /// the snapshot that holds the entries up to it, as aio writes it).
    pub(crate) fn set_journal(&self, db: &Connection, to: &Folded) -> Result<(), String> {
        put(db, &format!("{}:__journal_wm", self.app), &json!(to.wm))?;
        to.waits.as_ref().map_or(Ok(()), |w| self.set_waits(db, w))
    }

    fn set_waits(&self, db: &Connection, waits: &Value) -> Result<(), String> {
        let key = format!("{}:{WAITS}", self.app);
        match waits.as_array().is_some_and(Vec::is_empty) {
            true => db.execute("DELETE FROM aio_kv WHERE k = ?1", [key]).map(drop).map_err(|e| format!("storage: {e}")),
            false => put(db, &key, waits),
        }
    }

    /// Read only: app `app`'s snapshot layout, or what makes aio refuse the
    /// file (aio-rs refuses it too). A file without `aio_kv` gets aio's defaults.
    pub(crate) fn find(db: &Connection, app: &str) -> Result<Self, String> {
        let fresh = Kv { app: app.into(), key: "state".into(), multi: false, carried: vec![] };
        if !has_table(db, "aio_kv")? {
            return Ok(fresh);
        }
        let schema = get(db, &format!("{app}:__schema"))?.and_then(|v| v.as_i64()).unwrap_or(0);
        if schema > SCHEMA {
            return Err(format!("{app}: aio data from a newer aio (schema {schema} > {SCHEMA})"));
        }
        if has_table(db, "aio_schema")? {
            let v: Option<i64> = db
                .query_row("SELECT version FROM aio_schema WHERE id = 1", [], |r| r.get(0))
                .optional()
                .map_err(|e| format!("storage: {e}"))?;
            if v.is_some_and(|v| v > SCHEMA) {
                return Err(format!("{app}: aio tables from a newer aio (aio_schema {} > {SCHEMA})", v.unwrap_or(0)));
            }
        }
        let key =
            get(db, &format!("{app}:__persistKey"))?.and_then(|v| v.as_str().map(String::from)).unwrap_or(fresh.key);
        let layout = get(db, &format!("{app}:__layout"))?;
        let single = get(db, &key)?;
        let rows: bool = db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM aio_kv WHERE k >= ?1 AND k < ?2)",
                params![format!("{key}{SEP}"), format!("{key}\x20")],
                |r| r.get(0),
            )
            .map_err(|e| format!("storage: {e}"))?;
        // aio's rule: the stamped layout, else the document row when it is
        // one, else the per-cell rows.
        let multi = match layout.as_ref().and_then(Value::as_str) {
            Some("multi") => true,
            Some("single") => false,
            _ => rows && !single.as_ref().is_some_and(Value::is_object),
        };
        if let Some(doc) = single.filter(|d| !multi && !d.is_object()) {
            let doc: String = doc.to_string().chars().take(80).collect();
            return Err(format!("{app}: \"{key}\" holds {doc}, not an object of cells"));
        }
        Ok(Kv { app: app.into(), key, multi, carried: vec![] })
    }

    /// Cell `cell`'s stored slice, raw (with its `__*` keys).
    fn raw(&self, db: &Connection, cell: &str) -> Result<Option<Value>, String> {
        Ok(if self.multi {
            get(db, &format!("{}{SEP}{cell}", self.key))?
        } else {
            get(db, &self.key)?.and_then(|mut d| d.get_mut(cell).map(Value::take))
        })
    }

    /// Has a downgrade boot parked cell `cell`'s slice (`__downgraded:<cell>`)?
    fn parked(&self, db: &Connection, cell: &str) -> Result<bool, String> {
        let park = format!("__downgraded:{cell}");
        Ok(match self.multi {
            true => get(db, &format!("{}{SEP}{park}", self.key))?.is_some(),
            false => get(db, &self.key)?.is_some_and(|d| d.get(&park).is_some()),
        })
    }

    fn versions(&self, db: &Connection) -> Result<Map<String, Value>, String> {
        Ok(get(db, &format!("{}:__versions", self.app))?.and_then(|v| v.as_object().cloned()).unwrap_or_default())
    }

    /// Cell `cell`'s state as aio saved it, without the `__*` keys aio never
    /// restores, and its version stamp (none: 0, as aio reads it). A field
    /// bound to a `db:` table (`tables`) is that table's rows, as aio places
    /// them: an empty table aio never synced leaves the slice's own array.
    pub(crate) fn slice(&self, db: &Connection, cell: &str, tables: &[Bound]) -> Result<Option<(Value, u32)>, String> {
        if !has_table(db, "aio_kv")? {
            return Ok(None);
        }
        let mut st = self.raw(db, cell)?;
        for (field, v) in bound(db, tables)? {
            let slice = st.get_or_insert_with(|| json!({}));
            if slice.is_null() {
                *slice = json!({});
            }
            let Some(m) = slice.as_object_mut() else {
                let held: String = slice.to_string().chars().take(80).collect();
                return Err(format!(
                    "{}: cell {cell} holds {held}, not an object its table {field} can go in",
                    self.app
                ));
            };
            m.insert(field, v);
        }
        let Some(mut st) = st else { return Ok(None) };
        let parked = self.parked(db, cell)?;
        if let Some(m) = st.as_object_mut() {
            m.retain(|k, _| !k.starts_with("__"));
            // An older build ran on it (aio's downgrade park): see `store::DOWNGRADED`.
            if parked {
                m.insert(crate::store::DOWNGRADED.into(), json!(true));
            }
        }
        let v = self.versions(db)?.get(cell).and_then(Value::as_u64).unwrap_or(0);
        Ok(Some((st, u32::try_from(v).unwrap_or(u32::MAX))))
    }

    /// The slices of `of` the file has, by field, each brought to its cell's
    /// version (`migrate`; a newer one refuses), and the first one that was
    /// older (`(cell, stamp)`, for the backup). `None`: the file has none.
    #[allow(clippy::type_complexity)]
    pub(crate) fn slices(
        &self,
        db: &Connection,
        of: &[Slice],
    ) -> Result<Option<(Map<String, Value>, Option<(&'static str, u32)>)>, String> {
        let (mut got, mut older) = (Map::new(), None);
        for s in of {
            let Some((mut v, at)) = self.slice(db, s.cell, s.tables)? else { continue };
            let downgraded = v.as_object_mut().and_then(|m| m.remove(crate::store::DOWNGRADED)).is_some();
            if at < s.version {
                older = older.or(Some((s.cell, at)));
            }
            let v = match at.cmp(&s.version) {
                std::cmp::Ordering::Less => {
                    (s.migrate)(v, at).map_err(|e| format!("{}: migrate from v{at} failed: {e}", s.cell))?
                }
                // A newer build's (a rollback): what this build declares; each
                // write keeps the rest (`Kv::write`).
                std::cmp::Ordering::Greater => {
                    eprintln!(
                        "WARN  [aio] {}: aio data from a newer build (v{at} > v{}): it boots, keeping that build's fields it doesn't declare",
                        s.cell, s.version
                    );
                    (s.fit)(v).map_err(|e| {
                        format!("{}: aio data from a newer build (v{at} > v{}) doesn't fit: {e}", s.cell, s.version)
                    })?
                }
                // Back from a rollback: the older build's own fields go, said
                // (aio's restore merge drops them).
                std::cmp::Ordering::Equal if downgraded => {
                    let fit = (s.fit)(v.clone()).map_err(|e| format!("{}: {e}", s.cell))?;
                    let gone: Vec<&str> = v
                        .as_object()
                        .into_iter()
                        .flat_map(|m| m.keys())
                        .filter(|k| fit.get(k.as_str()).is_none())
                        .map(String::as_str)
                        .collect();
                    if !gone.is_empty() {
                        eprintln!(
                            "WARN  [aio] {}: an older build ran on this data and wrote fields this build doesn't declare ({}); they are dropped, as aio drops them",
                            s.cell,
                            gone.join(", ")
                        );
                    }
                    fit
                }
                std::cmp::Ordering::Equal => v,
            };
            got.insert(s.field.into(), v);
        }
        Ok((!got.is_empty()).then_some((got, older)))
    }

    /// Cells `gone` taken out of the file, in `db`'s transaction: their
    /// slices (either layout) and `__versions` stamps. Whether one was there.
    pub(crate) fn retire(&self, db: &Connection, gone: &[&str]) -> Result<bool, String> {
        let st = |e: rusqlite::Error| format!("storage: {e}");
        let mut was = false;
        for c in gone {
            was |= db.execute("DELETE FROM aio_kv WHERE k = ?1", [format!("{}{SEP}{c}", self.key)]).map_err(st)? > 0;
        }
        if let Some(Value::Object(mut doc)) = get(db, &self.key)? {
            let n = doc.len();
            gone.iter().for_each(|c| _ = doc.remove(*c));
            if doc.len() < n {
                put(db, &self.key, &Value::Object(doc))?;
                was = true;
            }
        }
        let mut versions = self.versions(db)?;
        let n = versions.len();
        gone.iter().for_each(|c| _ = versions.remove(*c));
        if versions.len() < n {
            put(db, &format!("{}:__versions", self.app), &Value::Object(versions))?;
            was = true;
        }
        let waits = self.journal_waits(db)?;
        let of = |e: &Value| gone.iter().any(|c| e["type"].as_str().is_some_and(|t| t.split(':').next() == Some(c)));
        if waits.iter().any(of) {
            let kept = waits.into_iter().filter(|e| !of(e)).collect();
            self.set_waits(db, &kept)?;
            was = true;
        }
        Ok(was)
    }

    /// Write every slice of `of` that `state` changed since `prev` back as
    /// [`Kv::write`] does, each at its cell's version, in `db`'s transaction.
    pub(crate) fn write_slices(
        &self,
        db: &Connection,
        of: &[Slice],
        state: &Value,
        prev: &Value,
    ) -> Result<(), String> {
        for s in of {
            // Compared before it is copied: most commits change one slice.
            let (new, old) = (state.get(s.field), prev.get(s.field));
            if old != new || new.is_none() {
                let new = new.cloned().unwrap_or_else(|| json!({}));
                if old != Some(&new) {
                    self.write(db, s.cell, s.version, new, old, s.tables)?;
                }
            }
        }
        Ok(())
    }

    /// Write cell `cell` (at `version`) back as aio does: its slice in the
    /// file's layout with its stored `__*` keys kept, the other cells and
    /// keys as they were, and the stamps (`__schema`, `__persistKey`, a
    /// monotonic `__versions`; a version 0 cell is not stamped, as in aio).
    /// A field bound to a `db:` table that the file has goes into its rows
    /// instead (what changed since `prev`, by key), the table marked synced;
    /// without the table it stays in the slice, which aio then adopts.
    pub(crate) fn write(
        &self,
        db: &Connection,
        cell: &str,
        version: u32,
        mut state: Value,
        prev: Option<&Value>,
        tables: &[Bound],
    ) -> Result<(), String> {
        write_bound(db, cell, &mut state, prev, tables)?;
        let mut versions = self.versions(db)?;
        let stored = versions.get(cell).and_then(Value::as_u64).unwrap_or(0);
        let old = self.raw(db, cell)?;
        if let (Some(old), Some(m)) = (&old, state.as_object_mut()) {
            for (k, v) in old.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("__")) {
                m.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        // Fields the build doesn't declare stay as the slice holds them.
        for (_, p) in self.carried.iter().filter(|(c, _)| c == cell) {
            if let Some(x) = old.as_ref().and_then(|old| p.iter().try_fold(old, |v, k| v.get(k))) {
                crate::store::carry(&mut state, &[(p.clone(), x.clone())]);
            }
        }
        // A newer build's slice (a rollback, aio's downgrade): its fields this
        // build doesn't know stay, and a verbatim copy is parked once under
        // `__downgraded:<cell>`, as aio parks it.
        let newer = stored > u64::from(version);
        if let (true, Some(old)) = (newer, &old) {
            crate::filter::reattach(&mut state, old);
        }
        let park = format!("__downgraded:{cell}");
        if self.multi {
            put(db, &format!("{}{SEP}{cell}", self.key), &state)?;
            let parked = format!("{}{SEP}{park}", self.key);
            if let (true, Some(old), None) = (newer, &old, get(db, &parked)?) {
                put(db, &parked, old)?;
            }
        } else {
            let mut doc = get(db, &self.key)?.filter(Value::is_object).unwrap_or_else(|| json!({}));
            if let (true, Some(old), None) = (newer, &old, doc.get(&park)) {
                doc[&park] = old.clone();
            }
            doc[cell] = state;
            put(db, &self.key, &doc)?;
        }
        put(db, &format!("{}:__schema", self.app), &json!(SCHEMA))?;
        put(db, &format!("{}:__persistKey", self.app), &json!(self.key))?;
        if u64::from(version) > stored {
            versions.insert(cell.into(), json!(version));
            put(db, &format!("{}:__versions", self.app), &Value::Object(versions))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn at(
        app: &str,
        home: Option<&str>,
        profile: Option<&str>,
        apps: Option<&str>,
    ) -> Result<(String, Option<String>), String> {
        resolve(app, home, profile, apps.map(Path::new), Path::new("/u")).map(|(p, n)| (p.display().to_string(), n))
    }

    #[test]
    #[cfg(unix)]
    fn homes_resolve_as_in_aio() {
        assert_eq!(at("notes", None, None, None).unwrap(), ("/u/.notes".into(), None));
        assert_eq!(at("notes", None, None, Some("/srv/aio")).unwrap(), ("/srv/aio/notes".into(), None));
        assert_eq!(at("notes", None, Some("dev"), None).unwrap(), ("/u/.notes-dev".into(), Some("dev".into())));
        assert_eq!(
            at("notes", None, Some("dev"), Some("/srv")).unwrap(),
            ("/srv/notes-dev".into(), Some("dev".into()))
        );
        // A path names that folder; the folder of a profile is that profile.
        assert_eq!(at("notes", None, Some("~/.notes-qa"), None).unwrap(), ("/u/.notes-qa".into(), Some("qa".into())));
        assert_eq!(at("notes", Some("/data/n"), None, None).unwrap(), ("/data/n".into(), None));
        assert_eq!(at("notes", Some("/u/.notes-dev"), Some("dev"), None).unwrap().1, Some("dev".into()));
        assert!(at("notes", Some("/x"), Some("dev"), None).unwrap_err().contains("two different folders"));
        assert!(at("notes", Some("  "), None, None).unwrap_err().contains("empty"));
        for bad in ["Dev", "-x", "default", "1a2b3c4d", &"a".repeat(33)] {
            assert!(at("notes", None, Some(bad), None).is_err(), "{bad}");
        }
    }

    #[test]
    fn another_programs_folder_is_refused_as_in_aio() {
        let d = tempfile::tempdir().unwrap();
        let (user, home) = (d.path(), d.path().join(".notes"));
        // Absent, empty, desktop litter only, or aio's: an app's home.
        assert_eq!(refusal("notes", &home, user), None);
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join(".DS_Store"), b"").unwrap();
        std::fs::write(home.join("Thumbs.db"), b"").unwrap();
        assert_eq!(refusal("notes", &home, user), None);
        for f in ["c", "a", "b", "d"] {
            std::fs::write(home.join(f), b"").unwrap();
        }
        let e = refusal("notes", &home, user).unwrap();
        assert!(e.contains("another program's files (a, b, c, …1 more)"), "{e}");
        std::fs::create_dir(home.join("logs")).unwrap();
        assert_eq!(refusal("notes", &home, user), None, "aio's own entry: an app's");
        let file = d.path().join("f");
        std::fs::write(&file, b"").unwrap();
        assert!(refusal("notes", &file, user).unwrap().contains("a file"));
        // `~/.ssh` is never an app's, made yet or not; an app already there is.
        let ssh = user.join(".ssh");
        assert!(refusal("ssh", &ssh, user).unwrap().contains("another program's"));
        assert!(!ssh.exists());
        assert_eq!(refusal("ssh", &d.path().join("apps").join("ssh"), user), None, "only ~/.<name>");
        std::fs::create_dir_all(ssh.join("data")).unwrap();
        std::fs::create_dir_all(ssh.join("logs")).unwrap();
        assert_eq!(refusal("ssh", &ssh, user), None);
    }

    #[test]
    fn profile_paths_are_told_from_names() {
        for p in ["./x", "~", "~/x", "a/b", "a\\b", "C:x", ".x"] {
            assert!(is_path(p), "{p}");
        }
        for n in ["dev", "test-2", "c"] {
            assert!(!is_path(n), "{n}");
        }
    }
}
