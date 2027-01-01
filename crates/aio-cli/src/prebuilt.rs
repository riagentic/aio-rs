//! Prebuilt framework libraries: a new machine's first build a download.
//!
//! A first `ax dev`, `ax test` or `ax build` on an empty build folder
//! compiles aio-rs and its dependencies before the app: ~40 s to minutes.
//! What it compiles depends only on the toolchain, the host, ax's profile
//! and the locked versions of aio-rs's own dependencies, never on the app.
//! Each aio-rs release builds them on each platform and publishes them
//! with its other files, and ax fetches them:
//!
//! - four packs ([`WHAT`]): `dev` (the `desktop-dev` folder `ax dev` and
//!   `ax test` share: aio-rs with its `dev` and `testing` features),
//!   `release` (`ax build`'s thin LTO units), `ship` (`ax release`'s and
//!   `ax build --ship`'s, the profile as written: fat LTO) and `web` (`ax
//!   build --web`'s wasm32 units, with the host's build scripts and macros
//!   it runs);
//! - the key ([`key`]): SHA-256 of `rustc -vV`, the pack, ax's layout, the
//!   build's setup ([`setup`]: rustflags and profile variables, cargo
//!   config files, the workspace's profiles) and the locked packages that
//!   aio-rs is built from ([`closure`]: name, version, source, checksum):
//!   not the app's other dependencies. `ax create` seeds the lock with the
//!   release's, so a new app's key is the release's;
//! - the release's `SHA256SUMS` lists `prebuilt-<key>.zip` (on Linux
//!   `prebuilt-<key>-glibc<x.y>.zip`, the oldest glibc it runs on), and
//!   `SHA256SUMS.sig` signs it with the key `ax upgrade` pins. Fail
//!   closed: an `https://` server only (or this machine's, `http://127.0.0.1`),
//!   and only signed by that key (`AIORT_PREBUILT_KEY` names another);
//! - the zip holds every unit of the build but the app's own packages
//!   (path packages): aio-rs from crates.io, C libraries a build script compiles
//!   (SQLite, zstd). No machine's paths: rustc remaps them (ax as rustc's
//!   wrapper, unseen by cargo), rustc's `.d` lists and PDBs are left out,
//!   the build folder and cargo's home in a build script's output are
//!   marks, what no flag remaps (C's output, a program only the build runs) has them
//!   swapped in place ([`scrub`]), and any file that still holds the home,
//!   cargo's or rustup's refuses the pack.
//!
//! A fetch is checked whole before anything reaches the build folder: an
//! entry outside the pack's folders, with `..`, a link, a file over
//! [`MAX_FILE`], or more than [`MAX_TOTAL`] in all refuses the archive.
//! It is unpacked into a folder of its own (gone after, whatever happened),
//! then each unit moved into the build folder under cargo's own lock; a unit
//! already there stays. The sources are fetched first and every file gets
//! one modification time after them, so cargo finds no source newer than
//! what was built from it. Each unit's fingerprint is made this machine's
//! (its source in this cargo home: [`crate::fingerprint`]). The download
//! takes what time it takes while bytes come (its progress in the log,
//! a cut connection asked again from where it stopped); [`STALL`] with
//! none gives it up. Any failure (offline, no pack for this machine, a
//! wrong sum, a bad signature, a stall) is said in one line, once per key
//! (an interrupted fetch is tried again), and the build goes on locally;
//! cargo stays the judge: a unit whose fingerprint doesn't match this
//! machine's is rebuilt here.
//! On by default for an app on an aio-rs release; `AIORT_PREBUILT=0` turns
//! it off, `AIORT_PREBUILT_URL` names another server, and `ax dev <app>
//! --warm --pack <dir>` writes the packs.
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// The packs, each with the profile folders it fills.
pub const WHAT: [(&str, &[&str]); 4] = [
    ("dev", &[crate::dev::PROFILE]),
    ("release", &["release"]),
    ("ship", &["release"]),
    ("web", &["wasm32-unknown-unknown/release", "release"]),
];
/// What a fetched archive may write into, under its profile's folder.
const KINDS: [&str; 3] = ["deps", "build", ".fingerprint"];
/// A fetched `SHA256SUMS` or its signature: at most this.
const MAX_LIST: u64 = 1 << 20;
/// The archive, as downloaded: at most this.
const MAX_ZIP: u64 = 4 << 30;
/// One unpacked file: at most this.
pub const MAX_FILE: u64 = 1 << 30;
/// All of them: at most this, and [`MAX_ENTRIES`] entries.
pub const MAX_TOTAL: u64 = 8 << 30;
const MAX_ENTRIES: usize = 100_000;
/// A download with no byte for this long is given up, and built here:
/// past the shell's own ask again from where it stopped (a minute).
pub const STALL: Duration = Duration::from_secs(90);
/// The build folder, in a build script's output packed: the folder it is
/// unpacked into instead.
const TARGET_MARK: &str = "/@aio-prebuilt-target@";
/// Cargo's home (where its sources are), in a build script's output packed:
/// the unpacking machine's instead.
const CARGO_MARK: &str = "/@aio-prebuilt-cargo@";
/// A build script's files that name the build folder (cargo's own).
const NAMES_TARGET: [&str; 3] = ["output", "root-output", "stderr"];
/// Set on rustc by `--pack` and every release build ([`crate::build::remap`]):
/// ax as `RUSTC_WRAPPER`, these flags (`\x1f` between) added to each
/// crate's call that lacks them: the machine's paths remapped.
pub(crate) const REMAP_ENV: &str = "AX_PREBUILT_REMAP";
/// The `RUSTC_WRAPPER` the person had (sccache): ax runs rustc through it.
pub(crate) const WRAPPED_ENV: &str = "AX_REMAP_WRAPPER";

/// The locked packages aio-rs is built from (pure): `aio-rs`, `aio-rs-shell`
/// and every package they depend on, one line each (name, version, source
/// or `path`, checksum), sorted. The app's other dependencies are not in it.
pub fn closure(lock: &str) -> String {
    let t = toml::from_str::<toml::Table>(lock).unwrap_or_default();
    let pkgs: Vec<&toml::Table> =
        t.get("package").and_then(|p| p.as_array()).into_iter().flatten().filter_map(|p| p.as_table()).collect();
    let field = |p: &toml::Table, k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    // A dependency as the lock names it: `name`, `name version` or `name version (source)`.
    let named = |dep: &str, p: &toml::Table| {
        let mut w = dep.split(' ');
        let (name, version) = (w.next().unwrap_or(""), w.next());
        field(p, "name") == name && version.is_none_or(|v| field(p, "version") == v)
    };
    let mut seen: HashSet<usize> = HashSet::new();
    let mut todo: Vec<usize> =
        (0..pkgs.len()).filter(|&i| ["aio-rs", "aio-rs-shell"].contains(&field(pkgs[i], "name").as_str())).collect();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        for dep in pkgs[i].get("dependencies").and_then(|d| d.as_array()).into_iter().flatten() {
            let dep = dep.as_str().unwrap_or("");
            todo.extend((0..pkgs.len()).filter(|&j| named(dep, pkgs[j])));
        }
    }
    let mut out: Vec<String> = seen
        .into_iter()
        .map(|i| {
            let p = pkgs[i];
            let source = Some(field(p, "source")).filter(|s| !s.is_empty()).unwrap_or("path".into());
            let sum = Some(field(p, "checksum")).filter(|s| !s.is_empty()).unwrap_or("-".into());
            format!("{} {} {source} {sum}", field(p, "name"), field(p, "version"))
        })
        .collect();
    out.sort();
    out.dedup();
    out.join("\n")
}

/// The pack's key (pure): everything its units depend on.
pub fn key(rustc: &str, what: &str, layout: &[String], setup: &str, lock: &str) -> String {
    let text = format!("aio-prebuilt 3\n{}\n{what}\n{}\n{setup}\n{}", rustc.trim(), layout.join(" "), closure(lock));
    aio::sha256::hex(&aio::sha256::Sha256::digest(text.as_bytes()))[..32].to_string()
}

/// ax's layout as the key has it: what it makes of the libraries, the same
/// whatever the app says of its own overflow checks, and as 0.8.4's ax wrote it.
fn key_layout() -> Vec<String> {
    let sets = ["strip=false", "inherits=\"dev\"", "debug-assertions=false", "overflow-checks=false"];
    let sets = sets.iter().flat_map(|s| ["--config".to_string(), format!("profile.desktop-dev.{s}")]);
    sets.chain(["--profile".to_string(), "desktop-dev".into()]).collect()
}

/// `profiles` with what they say of overflow checks in the libraries alone,
/// the app's own crates left out (pure): the packs hold only libraries.
fn lib_profiles(mut profiles: toml::Table) -> toml::Table {
    for (name, p) in profiles.iter_mut().filter_map(|(n, p)| Some((n.as_str(), p.as_table_mut()?))) {
        let own = p.remove("overflow-checks");
        let all = p.get_mut("package").and_then(|k| k.get_mut("*")).and_then(|k| k.as_table_mut());
        let said = all.and_then(|k| k.remove("overflow-checks"));
        let empty = |v: Option<&toml::Value>| v.and_then(|v| v.as_table()).is_some_and(|t| t.is_empty());
        if let Some(k) = p.get_mut("package").and_then(|k| k.as_table_mut())
            && empty(k.get("*"))
        {
            k.remove("*");
        }
        if empty(p.get("package")) {
            p.remove("package");
        }
        // ax's layout turns them off there; elsewhere `"*"` wins, off by default but in dev.
        let libs = if name == "desktop-dev" { own.map(|_| false.into()) } else { said.or(own) };
        if let Some(v) = libs.filter(|v| name != "release" || v.as_bool() != Some(false)) {
            p.insert("overflow-checks".into(), v);
        }
    }
    profiles
}

/// What else a unit's bytes depend on here, as text: the rustflags and
/// profile variables, the cargo config files that apply in `dir`, the
/// profiles of the workspace at `workspace`.
fn setup(dir: &Path, workspace: &Path) -> String {
    let flagged = |k: &str| {
        ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC_BOOTSTRAP"].contains(&k)
            || k.starts_with("CARGO_PROFILE_")
            || k.starts_with("CARGO_BUILD_") && k.ends_with("FLAGS")
            || k.starts_with("CARGO_TARGET_") && k != "CARGO_TARGET_DIR"
    };
    let mut vars: Vec<String> = std::env::vars().filter(|(k, _)| flagged(k)).map(|(k, v)| format!("{k}={v}")).collect();
    vars.sort();
    let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    let folders = dir.ancestors().map(|d| d.join(".cargo")).chain(cargo_home);
    let configs = folders.flat_map(|d| ["config.toml", "config"].map(|f| d.join(f)));
    let configs: Vec<String> = configs.filter_map(|f| std::fs::read_to_string(f).ok()).collect();
    let manifest = std::fs::read_to_string(workspace.join("Cargo.toml")).unwrap_or_default();
    let profiles = toml::from_str::<toml::Table>(&manifest)
        .ok()
        .and_then(|t| t.get("profile").and_then(|p| serde_json::to_string(&lib_profiles(p.as_table()?.clone())).ok()));
    format!("{}\n{}\n{}", vars.join("\n"), configs.join("\n"), profiles.unwrap_or_default())
}

/// A unit's file or folder name, `<name>-<16 hex>[.ext]` (`lib` dropped),
/// as `<name with _>-<hex>`: the same for its library, its fingerprint and
/// its build script's folders (pure).
pub fn unit_key(file: &str) -> Option<String> {
    let base = file.strip_prefix("lib").filter(|_| file.contains(['.'])).unwrap_or(file);
    let stem = base.split('.').next()?;
    let (name, hash) = stem.rsplit_once('-')?;
    (hash.len() == 16 && hash.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("{}-{hash}", name.replace('-', "_")))
}

/// An archive entry's path, if it is one a fetch of a pack filling
/// `profiles` may write (pure): `<profile>/<deps|build|.fingerprint>/…`.
pub fn allowed(entry: &str, profiles: &[&str]) -> bool {
    let rest = profiles.iter().find_map(|p| entry.strip_prefix(p).and_then(|r| r.strip_prefix('/')));
    let parts: Vec<&str> = rest.map_or(vec![], |r| r.split('/').collect());
    parts.len() >= 2
        && KINDS.contains(&parts[0])
        && parts.iter().all(|p| !p.is_empty() && *p != ".." && *p != "." && !p.contains('\\') && !p.contains(':'))
}

/// This build's key for pack `what`: rustc's (in `dir`, its toolchain),
/// ax's layout, the build's setup, the workspace's lock.
fn key_here(what: &str, dir: &Path, workspace: &Path) -> Result<String, String> {
    let out = std::process::Command::new("rustc").arg("-vV").current_dir(dir).output().map_err(|e| e.to_string())?;
    let rustc = String::from_utf8_lossy(&out.stdout);
    let lock = std::fs::read_to_string(workspace.join("Cargo.lock")).map_err(|e| format!("Cargo.lock: {e}"))?;
    Ok(key(&rustc, what, &key_layout(), &setup(dir, workspace), &lock))
}

/// The glibc this machine has (`getconf GNU_LIBC_VERSION`): None elsewhere.
fn glibc() -> Option<(u32, u32)> {
    let o = std::process::Command::new("getconf").arg("GNU_LIBC_VERSION").output().ok()?;
    let v = String::from_utf8_lossy(&o.stdout);
    let (a, b) = v.trim().strip_prefix("glibc ")?.split_once('.')?;
    Some((a.parse().ok()?, b.split('.').next()?.parse().ok()?))
}

/// The pack for key `k` that `sums` (a release's `SHA256SUMS`) lists and
/// this machine's glibc (`have`) runs, with its SHA-256 (pure).
pub fn listed(sums: &str, k: &str, have: Option<(u32, u32)>) -> Result<(String, String), String> {
    let prefix = format!("prebuilt-{k}");
    let mut needs = None;
    for line in sums.lines() {
        let Some((sha, name)) = line.split_once(char::is_whitespace) else { continue };
        let name = name.trim().trim_start_matches('*');
        let Some(rest) = name.strip_prefix(&prefix).and_then(|r| r.strip_suffix(".zip")) else { continue };
        let floor = rest.strip_prefix("-glibc").and_then(|v| v.split_once('.'));
        let floor = floor.and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)));
        match (rest.is_empty(), floor) {
            (true, _) => return Ok((name.to_string(), sha.to_lowercase())),
            (false, Some(f)) if have.is_some_and(|h| h >= f) => return Ok((name.to_string(), sha.to_lowercase())),
            (false, Some(f)) => needs = Some(f),
            _ => {}
        }
    }
    Err(match needs {
        Some((a, b)) => format!("its pack needs glibc {a}.{b}"),
        None => format!("the release has no pack for this machine ({k})"),
    })
}

/// A folder of ax's own, removed with everything in it when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(under: &Path, what: &str) -> Result<Self, String> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let dir = under.join(format!("{what}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The release of aio-rs `lock` builds from: its tag, when it is one from
/// aio-rs's repository or crates.io (pure).
pub fn release_of(lock: &str) -> Option<String> {
    let t = toml::from_str::<toml::Table>(lock).ok()?;
    let pkgs = t.get("package")?.as_array()?;
    let aio = pkgs.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some("aio-rs"))?;
    let src = aio.get("source")?.as_str()?;
    if src == "registry+https://github.com/rust-lang/crates.io-index" {
        let version = aio.get("version")?.as_str()?;
        return Some(format!("v{version}"));
    }
    let tag = src.strip_prefix(&format!("git+{}?tag=", crate::create::REPO))?.split('#').next()?;
    Some(tag.to_string()).filter(|t| !t.is_empty())
}

/// Where to fetch from and the key to check with (pure): `None` when off
/// (`off`, or no server: an aio-rs that is no release, none named; or no
/// key pinned); refused unless the server is `https://` (or this
/// machine's) and a key is given.
pub fn source(
    off: bool,
    url: Option<&str>,
    tag: Option<&str>,
    key: Option<&str>,
) -> Option<Result<(String, String), String>> {
    let url = match url.filter(|u| !u.is_empty()) {
        Some(u) => u.to_string(),
        None => format!("{}/releases/download/{}", crate::create::REPO, tag?),
    };
    if off {
        return None;
    }
    let local = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"].iter().any(|l| url.starts_with(l));
    Some(match key.map(str::trim).filter(|k| !k.is_empty()) {
        _ if !url.starts_with("https://") && !local => Err(format!("AIORT_PREBUILT_URL {url} isn't https://")),
        None => Err("no key to check their signature against (AIORT_PREBUILT_KEY)".into()),
        Some(k) => Ok((url.trim_end_matches('/').to_string(), k.to_string())),
    })
}

/// Fetch pack `what` for the workspace `meta` describes into its build
/// folder, once per key and server: what to say (nothing when off or done).
pub fn fetch(what: &str, meta: &serde_json::Value) -> Option<String> {
    let workspace = PathBuf::from(meta["workspace_root"].as_str()?);
    let target = PathBuf::from(meta["target_directory"].as_str()?);
    let profiles = WHAT.iter().find(|(w, _)| *w == what)?.1;
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let lock = std::fs::read_to_string(workspace.join("Cargo.lock")).unwrap_or_default();
    let tag = release_of(&lock);
    let pinned = env("AIORT_PREBUILT_KEY").or(crate::upgrade::pinned().map(String::from));
    let off = env("AIORT_PREBUILT").is_some_and(|v| v == "0");
    let said = |e: String| Some(format!("ax: no prebuilt aio-rs ({e}): building it here"));
    let (url, trusted) = match source(off, env("AIORT_PREBUILT_URL").as_deref(), tag.as_deref(), pinned.as_deref())? {
        Ok(s) => s,
        Err(e) => return said(e),
    };
    let k = match key_here(what, &workspace, &workspace) {
        Ok(k) => k,
        Err(e) => return said(e),
    };
    let mine = target.join("aio").join("prebuilt");
    let at = aio::sha256::hex(&aio::sha256::Sha256::digest(url.as_bytes()));
    let tried = mine.join(format!("{k}-{}.tried", &at[..8]));
    if tried.exists() {
        return None;
    }
    _ = std::fs::create_dir_all(&mine);
    // A download to wait for: the splash shows.
    crate::splash::busy();
    let started = std::time::Instant::now();
    // The sources too, alongside: they are older than what is moved in.
    let sources = std::process::Command::new("cargo")
        .args(["fetch", "--quiet"])
        .current_dir(&workspace)
        .stdout(std::process::Stdio::null())
        .spawn();
    let server = url.clone();
    let get = move |name: &str, to: &Path, cap: u64, p: &Progress| download(&format!("{server}/{name}"), to, cap, p);
    let before = move || _ = sources.map(|mut c| c.wait());
    let got = fetch_within(get, before, &k, &trusted, &target, profiles, STALL);
    // Once a fetch ended (an interrupted one is tried again).
    _ = std::fs::write(&tried, url.as_bytes());
    match got {
        Ok(n) => Some(format!(
            "ax: prebuilt aio-rs for {what} ({n} files) fetched and checked in {:.1} s",
            started.elapsed().as_secs_f64()
        )),
        Err(e) => said(e),
    }
}

/// `url` into `to`, at most `cap` bytes, its bytes counted into `p` (only
/// past the furthest it got: a host that sends it again from the start
/// makes no progress) and stopped when `p` says: its SHA-256.
fn download(url: &str, to: &Path, cap: u64, p: &Progress) -> Result<String, String> {
    let (mut over, mut last) = (false, 0);
    let got = aio_shell::runtime::download(url, to, &mut |n, _| {
        p.got.fetch_add(n.saturating_sub(last), Ordering::Relaxed);
        (over, last) = (n > cap, last.max(n));
        !over && !p.stop.load(Ordering::Relaxed)
    });
    match got {
        _ if over => Err(format!("{url}: over {} MB", cap >> 20)),
        r => r.map_err(|e| e.to_string()),
    }
}

/// A fetch's downloads: the bytes they got so far, whether to stop them,
/// whether they are done.
#[derive(Default)]
struct Progress {
    got: AtomicU64,
    stop: AtomicBool,
    done: AtomicBool,
}

/// A downloader: (file name, where to, at most bytes, its progress) → its SHA-256.
type Get = dyn Fn(&str, &Path, u64, &Progress) -> Result<String, String> + Send;

/// The pack for key `k` ([`staged`]), then `before` (the sources
/// fetched), then moved into `target`. A download with no byte for `stall`
/// is stopped and the build goes on here (the stage, left behind, goes
/// when it ends).
fn fetch_within(
    get: impl Fn(&str, &Path, u64, &Progress) -> Result<String, String> + Send + 'static,
    before: impl FnOnce() + Send + 'static,
    k: &str,
    trusted: &str,
    target: &Path,
    profiles: &'static [&'static str],
    stall: Duration,
) -> Result<usize, String> {
    let mine = target.join("aio").join("prebuilt");
    let stage = Scratch::new(&mine, "stage")?;
    let (tx, rx) = std::sync::mpsc::channel();
    let (k2, trusted, at, into) = (k.to_string(), trusted.to_string(), stage.0.clone(), target.to_path_buf());
    let p = std::sync::Arc::new(Progress::default());
    let p2 = p.clone();
    std::thread::spawn(move || {
        let staged = staged(&get, &k2, &trusted, &at, &into, profiles, &p2);
        p2.done.store(true, Ordering::Relaxed);
        before();
        // Past a stall nobody listens: the stage goes with the thread.
        _ = tx.send((staged, stage));
    });
    let (mut seen, mut since) = (0, std::time::Instant::now());
    loop {
        match rx.recv_timeout(stall.min(Duration::from_millis(250))) {
            Ok((staged, stage)) => return staged.and_then(|_| install(&stage.0, target, profiles)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("the fetch ended".into()),
            Err(_) if p.done.load(Ordering::Relaxed) => {}
            Err(_) => match p.got.load(Ordering::Relaxed) {
                got if got != seen => (seen, since) = (got, std::time::Instant::now()),
                _ if since.elapsed() >= stall => {
                    p.stop.store(true, Ordering::Relaxed);
                    return Err(format!("no byte came for {} s", stall.as_secs()));
                }
                _ => {}
            },
        }
    }
}

/// The release's lists, checked, then its pack for key `k`, checked,
/// unpacked into `stage` for build folder `target`: how many files.
fn staged(
    get: &Get,
    k: &str,
    trusted: &str,
    stage: &Path,
    target: &Path,
    profiles: &[&str],
    p: &Progress,
) -> Result<usize, String> {
    let list = |name: &str| -> Result<String, String> {
        let to = stage.join(name);
        get(name, &to, MAX_LIST, p)?;
        std::fs::read_to_string(&to).map_err(|e| format!("{name}: {e}"))
    };
    let sums = list("SHA256SUMS")?;
    let sig = list("SHA256SUMS.sig").map_err(|e| format!("no signature: {e}"))?;
    if !aio::update::verify(trusted, sums.as_bytes(), sig.trim()) {
        return Err("SHA256SUMS isn't signed by aio-rs's release key".into());
    }
    let (zip_name, want) = listed(&sums, k, glibc())?;
    let zip = stage.join(&zip_name);
    let got = get(&zip_name, &zip, MAX_ZIP, p)?;
    if got != want {
        return Err(format!("{zip_name}: its SHA-256 is {got}, SHA256SUMS says {want}"));
    }
    let n = unpack(&zip, &stage.join("units"), target, profiles, (MAX_FILE, MAX_TOTAL))?;
    // Each unit's source in this machine's cargo home, as cargo will look for it.
    if let Some(home) = crate::build::cargo_home() {
        crate::fingerprint::rehome(&stage.join("units"), profiles, &home);
    }
    Ok(n)
}

/// Every entry of `zip` into `into`, all checked first ([`allowed`], no
/// link), each held to `caps` (one file's, all files') as it is written;
/// the build folder's mark read as `target`.
fn unpack(zip: &Path, into: &Path, target: &Path, profiles: &[&str], caps: (u64, u64)) -> Result<usize, String> {
    let f = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    if a.len() > MAX_ENTRIES {
        return Err(format!("the archive has {} entries: refused whole", a.len()));
    }
    for i in 0..a.len() {
        let e = a.by_index(i).map_err(|e| e.to_string())?;
        let name = e.name().map_err(|e| e.to_string())?;
        if !allowed(name.trim_end_matches('/'), profiles) || e.is_symlink() {
            return Err(format!("the archive names {name}: refused whole"));
        }
    }
    // Side by side, a share of the entries each (its own reader of the zip).
    let total = std::sync::atomic::AtomicU64::new(0);
    let ways = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let len = a.len();
    let share = |w: usize| -> Result<usize, String> {
        let f = std::fs::File::open(zip).map_err(|e| e.to_string())?;
        let mut a = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        let mut n = 0;
        for i in (w..len).step_by(ways) {
            let mut e = a.by_index(i).map_err(|e| e.to_string())?;
            let name = e.name().map_err(|e| e.to_string())?.to_string();
            let to = into.join(&name);
            if e.is_dir() {
                std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
                continue;
            }
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            // Counted as it is, never as its header says: one byte over refuses it.
            let mut out = std::fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
            let got = std::io::copy(&mut (&mut e).take(caps.0 + 1), &mut out).map_err(|e| format!("{name}: {e}"))?;
            let all = total.fetch_add(got, std::sync::atomic::Ordering::Relaxed) + got;
            if got > caps.0 || all > caps.1 {
                return Err(format!("the archive unpacks to more than its cap at {name}: refused whole"));
            }
            if name.contains("/build/") && to.file_name().is_some_and(|f| NAMES_TARGET.iter().any(|t| f == *t)) {
                let text = std::fs::read_to_string(&to).map_err(|e| format!("{name}: {e}"))?;
                let text = text.replace(TARGET_MARK, &target.display().to_string());
                let text = match crate::build::cargo_home() {
                    Some(c) => text.replace(CARGO_MARK, &c.display().to_string()),
                    None => text,
                };
                std::fs::write(&to, text).map_err(|e| e.to_string())?;
            }
            #[cfg(unix)]
            if let Some(mode) = e.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode & 0o755));
            }
            n += 1;
        }
        Ok(n)
    };
    let done: Vec<Result<usize, String>> = std::thread::scope(|s| {
        let ways: Vec<_> = (0..ways).map(|w| s.spawn(move || share(w))).collect();
        ways.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("an unpack thread panicked".into()))).collect()
    });
    let n = done.into_iter().sum::<Result<usize, String>>()?;
    Ok(n)
}

/// The staged units (`stage/units`) moved into `target`, each whole, under
/// cargo's lock of each folder (no build runs meanwhile); a unit already
/// there is this machine's and stays: how many files moved.
fn install(stage: &Path, target: &Path, profiles: &[&str]) -> Result<usize, String> {
    let (mut n, at) = (0, std::time::SystemTime::now());
    for (from, to) in profiles.iter().map(|p| (stage.join("units").join(p), target.join(p))) {
        if !from.is_dir() {
            continue;
        }
        let lock = to.join(".cargo-lock");
        std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        let held = std::fs::File::options().create(true).truncate(false).write(true).open(&lock);
        let held = held.map_err(|e| format!("{}: {e}", lock.display()))?;
        held.lock().map_err(|e| format!("{}: {e}", lock.display()))?;
        for kind in KINDS {
            let Ok(entries) = std::fs::read_dir(from.join(kind)) else { continue };
            std::fs::create_dir_all(to.join(kind)).map_err(|e| e.to_string())?;
            for e in entries.flatten() {
                let dest = to.join(kind).join(e.file_name());
                if dest.exists() {
                    continue;
                }
                let files = walk(&e.path());
                // One time for all, after the sources' (fetched first): cargo
                // finds nothing newer than what was built from it.
                for f in &files {
                    _ = std::fs::File::options().write(true).open(f).and_then(|f| f.set_modified(at));
                }
                std::fs::rename(e.path(), &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
                n += files.len();
            }
        }
    }
    Ok(n)
}

/// As `RUSTC_WRAPPER` for `--pack` and release builds: rustc (through the
/// person's own wrapper, [`WRAPPED_ENV`]) with this machine's paths
/// remapped ([`REMAP_ENV`]), whatever rustflags cargo picked. `None`: ax
/// isn't that.
pub fn hook() -> Option<std::process::ExitCode> {
    let flags = std::env::var(REMAP_ENV).ok()?;
    let mut args = std::env::args_os().skip(1);
    let rustc = args.next()?;
    // Called as rustc's wrapper (`<ax> <rustc> …`), not as ax by a build it runs.
    if !Path::new(&rustc).file_stem().is_some_and(|s| s.to_string_lossy().starts_with("rustc")) {
        return None;
    }
    let args: Vec<std::ffi::OsString> = args.collect();
    let mut cmd = match std::env::var_os(WRAPPED_ENV) {
        Some(w) => {
            let mut c = std::process::Command::new(w);
            c.arg(&rustc);
            c
        }
        None => std::process::Command::new(&rustc),
    };
    cmd.args(&args).env_remove(REMAP_ENV).env_remove(WRAPPED_ENV);
    // A crate's compile, not cargo asking rustc what it is; a flag the
    // rustflags gave already is not given twice.
    let all = expanded(&args);
    if all.iter().any(|a| a == "--crate-name") {
        cmd.args(flags.split('\x1f').filter(|f| !f.is_empty() && !all.iter().any(|a| a == *f)));
    }
    let e = crate::hotpatch::become_(cmd);
    eprintln!("ax: can't run {}: {e}", rustc.to_string_lossy());
    Some(std::process::ExitCode::FAILURE)
}

/// rustc's arguments with each `@<file>` read in: cargo passes a long
/// call (on Windows, a crate with many features: web-sys) as such a
/// file, one argument a line.
fn expanded(args: &[std::ffi::OsString]) -> Vec<std::ffi::OsString> {
    let read = |f: &str| std::fs::read_to_string(f).map(|t| t.lines().map(Into::into).collect::<Vec<_>>());
    args.iter()
        .flat_map(|a| match a.to_str().and_then(|s| s.strip_prefix('@')).map(read) {
            Some(Ok(inside)) => inside,
            _ => vec![a.clone()],
        })
        .collect()
}

/// `ax dev <app> --warm --pack <out>`: the app's builds for `ax dev`, `ax
/// test` and `ax build` made in a build folder of their own, and each
/// pack's units of every package but the app's from it into
/// `<out>/prebuilt-<key>[-glibc<x.y>].zip`; then `<out>/SHA256SUMS` (every
/// file there), signed as `SHA256SUMS.sig` when `AIORT_PREBUILT_SIGN` names
/// a key file (aio-rs's release signs its own `SHA256SUMS` instead).
pub fn pack(pkg: &crate::dev::Pkg, name: &str, meta: &serde_json::Value, out: &Path) -> Result<String, String> {
    let workspace = PathBuf::from(meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?);
    let dir = pkg.dirs.first().cloned().unwrap_or_else(|| workspace.clone());
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let out = std::path::absolute(out).map_err(|e| e.to_string())?;
    // In the workspace (its ignored `target`): rustc's remap of it (`/build`)
    // covers the build folder too, and the tree stays clean.
    let fresh = Scratch::new(&workspace.join("target"), "ax-pack")?;
    let target = fresh.0.join("target");
    let home = std::env::home_dir().filter(|h| h.components().count() > 1);
    let cargo_home = crate::build::cargo_home();
    let remaps = crate::build::remaps(home.as_deref(), cargo_home.as_deref(), &workspace).join("\x1f");
    let ax = std::env::current_exe().map_err(|e| e.to_string())?;
    let envs: Vec<(String, String)> = vec![
        ("CARGO_TARGET_DIR".into(), target.display().to_string()),
        ("AIORT_PREBUILT".into(), "0".into()),
        ("RUSTC_WRAPPER".into(), ax.display().to_string()),
        (REMAP_ENV.into(), remaps),
    ];
    let feature = pkg.features_with(true).unwrap_or_default();
    // `ax dev`'s build (as its first one's libraries), `ax test`'s, and `ax build`'s.
    let dev = std::process::Command::new("cargo")
        .args(["build", "-p", &pkg.name])
        .args(crate::dev::layout())
        .args(["--features", &feature])
        .current_dir(&dir)
        .envs(envs.iter().cloned())
        .status();
    if !dev.map_err(|e| format!("can't run cargo: {e}"))?.success() {
        return Err(format!("{name}: ax dev's build to pack failed"));
    }
    crate::testrun::build(meta, pkg, false, &envs)?;
    // `ax build`'s (beside ax dev's), what ships (fat LTO) and the web
    // build's, the latter two each in a folder of their own (a pack has only
    // its own build's units). One this machine can't make is left out, said.
    let (ship_target, web_target) = (fresh.0.join("ship"), fresh.0.join("web"));
    let build = |flag: Option<&str>, at: &Path| {
        let ran = std::process::Command::new(&ax)
            .args(["build", name])
            .args(flag)
            .arg("--out")
            .arg(fresh.0.join("dist"))
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", at)
            .env("AIORT_PREBUILT", "0")
            .status();
        ran.is_ok_and(|s| s.success())
    };
    let made = [
        ("release", build(None, &target)),
        ("ship", build(Some("--ship"), &ship_target)),
        ("web", build(Some("--web"), &web_target)),
    ];
    let local = local_names(meta);
    // Each with what it reads as in a program only the build runs ([`scrub`]).
    // Rustup's home too: a linker names the toolchain's files (a PDB's
    // command line); it is in the home but where `RUSTUP_HOME` says else.
    let rustup =
        std::env::var_os("RUSTUP_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".rustup")));
    let needles: Vec<(String, &str)> = [(home, "~"), (cargo_home.clone(), "/cargo"), (rustup, "/rustup")]
        .into_iter()
        .filter_map(|(p, to)| Some((p?.display().to_string(), to)))
        .collect();
    let floor = glibc().map_or(String::new(), |(a, b)| format!("-glibc{a}.{b}"));
    let mut said = vec![];
    for (what, profiles) in WHAT {
        let built = match what {
            "web" => &web_target,
            "ship" => &ship_target,
            _ => &target,
        };
        if made.iter().any(|(w, ok)| *w == what && !ok) {
            said.push(format!("  {what}: not packed (its build failed here, said above)"));
            continue;
        }
        let k = key_here(what, &workspace, &workspace)?;
        let file = format!("prebuilt-{k}{floor}.zip");
        // Where each unit's source is in cargo's home, from rustc's own lists
        // of what it read: a unit's fingerprint names it, for the machine it
        // moves to ([`crate::fingerprint`]).
        let lists: Vec<String> = walk(built)
            .iter()
            .filter(|f| f.extension().is_some_and(|x| x == "d"))
            .filter_map(|f| std::fs::read_to_string(f).ok())
            .collect();
        let sources = cargo_home
            .as_deref()
            .map(|c| crate::fingerprint::sources(lists.iter().map(String::as_str), c))
            .unwrap_or_default();
        let n = write_zip(built, profiles, &local, &needles, &sources, &out.join(&file))?;
        let mb = std::fs::metadata(out.join(&file)).map_or(0, |m| m.len() >> 20);
        said.push(format!("  {what}: {file} ({n} files, {mb} MB)"));
    }
    let sums = crate::release::sums(&crate::release::every_file(&out)?);
    std::fs::write(out.join("SHA256SUMS"), &sums).map_err(|e| format!("SHA256SUMS: {e}"))?;
    if let Some(keyfile) = std::env::var_os("AIORT_PREBUILT_SIGN") {
        // A key file as `ax keygen --aio` writes it.
        let pkcs8 = crate::release::read_key(Path::new(&keyfile)).map_err(|e| format!("AIORT_PREBUILT_SIGN: {e}"))?;
        let sig = aio::update::sign_with(&pkcs8, sums.as_bytes()).map_err(|e| e.to_string())?;
        std::fs::write(out.join("SHA256SUMS.sig"), sig + "\n").map_err(|e| e.to_string())?;
    }
    Ok(format!("prebuilt aio-rs in {}:\n{}", out.display(), said.join("\n")))
}

/// The names the app's own units go by (pure): each path package's and
/// its targets', `-` as `_`. A pack holds every other unit.
pub fn local_names(meta: &serde_json::Value) -> HashSet<String> {
    let pkgs = meta["packages"].as_array().into_iter().flatten().filter(|p| p["source"].is_null());
    let names = pkgs.flat_map(|p| {
        let targets = p["targets"].as_array().into_iter().flatten().filter_map(|t| t["name"].as_str());
        p["name"].as_str().into_iter().chain(targets).map(|n| n.replace('-', "_")).collect::<Vec<_>>()
    });
    names.collect()
}

/// The files of `profiles`' units in build folder `fresh` but those of
/// the app's own packages (`local`) into the zip at `to`: how many. No
/// `.d` file (rustc's list of sources, by their paths here), no PDB (a
/// program's debug info, which cargo never checks: its paged streams split
/// a path where no swap or check finds it); the build
/// folder in a build script's output as [`TARGET_MARK`], cargo's home
/// ([`CARGO_MARK`], the second of `needles`) too. What no flag remaps is
/// [`scrub`]bed: a program only the build runs (what a crate bakes in,
/// `env!("CARGO_MANIFEST_DIR")`, what its linker records) and what a C
/// compiler made (a build script's `out`, the C objects rustc bundled into
/// an rlib: stable cargo gives `cc` no remap that wouldn't rerun every C
/// build on another machine, MSVC has none). Rust's own output (metadata,
/// codegen units) is remapped as it is built ([`crate::build::remaps`]),
/// never scrubbed. Then any file still holding one of `needles` (the home,
/// cargo's, rustup's; in UTF-8 or Windows' UTF-16, case-blind on Windows)
/// refuses the pack, each one named, as does a fingerprint that can't move
/// to another machine ([`crate::fingerprint::packed`], its source from
/// `sources`).
fn write_zip(
    fresh: &Path,
    profiles: &[&str],
    local: &HashSet<String>,
    needles: &[(String, &str)],
    sources: &std::collections::HashMap<u64, String>,
    to: &Path,
) -> Result<usize, String> {
    let file = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let mut z = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let (mut n, mut held) = (0, vec![]);
    for (profile, kind) in profiles.iter().flat_map(|p| KINDS.map(|k| (*p, k))) {
        let Ok(entries) = std::fs::read_dir(fresh.join(profile).join(kind)) else { continue };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            let unit = unit_key(&name);
            if unit.as_ref().is_none_or(|u| u.rsplit_once('-').is_some_and(|(n, _)| local.contains(n))) {
                continue;
            }
            for f in walk(&p).into_iter().filter(|f| f.extension().is_none_or(|x| x != "d" && x != "pdb")) {
                let rel = f.strip_prefix(fresh).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
                let mut bytes = std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?;
                if kind == "build" && f.file_name().is_some_and(|x| NAMES_TARGET.iter().any(|t| x == *t)) {
                    let mut text = String::from_utf8_lossy(&bytes).replace(&fresh.display().to_string(), TARGET_MARK);
                    if let Some((c, _)) = needles.get(1) {
                        text = text.replace(c.as_str(), CARGO_MARK);
                    }
                    let root = f.file_name().is_some_and(|x| x == "root-output");
                    bytes = if root { text } else { directives(&text) }.into_bytes();
                }
                // What C compilers and linkers made is swapped in place; Rust's is
                // remapped as it is built, and checked below as it is.
                let in_unit = rel.strip_prefix(profile).unwrap_or(&rel);
                let c_out = kind == "build" && in_unit.split('/').nth(3) == Some("out");
                if host_program(&f) || c_out {
                    bytes = scrub(&f, bytes, needles)?;
                } else if f.extension().is_some_and(|x| x == "rlib") {
                    bytes = swapped_bundled(bytes, needles);
                }
                if kind == ".fingerprint" && f.extension().is_some_and(|x| x == "json") {
                    let said = std::fs::read_to_string(f.with_extension("")).unwrap_or_default();
                    match crate::fingerprint::packed(&bytes, &said, sources) {
                        Ok(moved) => bytes = moved,
                        Err(e) => {
                            held.push(format!("{rel} (a fingerprint: {e})"));
                            continue;
                        }
                    }
                }
                if let Some(found) = holds(&bytes, needles) {
                    held.push(format!("{rel} ({found})"));
                    continue;
                }
                z.start_file(rel, opts.unix_permissions(file_mode(&f))).map_err(|e| e.to_string())?;
                std::io::Write::write_all(&mut z, &bytes).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
    }
    if !held.is_empty() {
        drop(z);
        _ = std::fs::remove_file(to);
        let more = held.len().saturating_sub(20);
        let tail = if more > 0 { format!("\n  and {more} more") } else { String::new() };
        return Err(format!(
            "these hold this machine's paths or can't move to another, not packed:\n  {}{tail}",
            held[..held.len() - more].join("\n  ")
        ));
    }
    z.finish().map_err(|e| e.to_string())?;
    Ok(n)
}

/// A build script's `output` as cargo reads it again (pure): its
/// `cargo:` lines; what else it said (a C build's log of the machine's
/// `PATH`) is no one's, and its `stderr` none.
fn directives(text: &str) -> String {
    text.lines().filter(|l| l.starts_with("cargo:")).map(|l| format!("{l}\n")).collect()
}

/// The first of `needles` in `bytes`, as UTF-8 or as UTF-16 (Windows'
/// own strings: a PE's, a PDB's) (pure).
fn holds<'a>(bytes: &[u8], needles: &'a [(String, &str)]) -> Option<&'a str> {
    let bytes = fold(bytes);
    let has = |pat: &[u8]| !pat.is_empty() && bytes.windows(pat.len()).any(|w| w == pat);
    needles.iter().map(|(s, _)| s.as_str()).find(|s| has(&fold(s.as_bytes())) || has(&fold(&utf16(s))))
}

/// `bytes` as this machine compares paths: Windows' case-blind (a PDB
/// lists its sources lowercased) (pure).
fn fold(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if cfg!(windows) { bytes.to_ascii_lowercase().into() } else { bytes.into() }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A program only the build runs (a proc macro, a build script, a DLL's
/// import files) (pure).
fn host_program(f: &Path) -> bool {
    let ext = f.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let name = f.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    ["so", "dylib", "dll", "exe"].contains(&ext)
        || name.contains(".dll.")
        || name.starts_with("build-script-")
        || name.starts_with("build_script_")
}

/// `bytes` with each of `needles` (a path, what it reads as) replaced by
/// what it reads as, padded with separators to its length: no offset or
/// length in the file moves, and the path still reads the same
/// (`~////x` is `~/x`). The longer first (cargo's home is in the home);
/// in UTF-8 and UTF-16 (pure).
fn swapped(mut bytes: Vec<u8>, needles: &[(String, &str)]) -> Vec<u8> {
    let mut by_length: Vec<&(String, &str)> = needles.iter().collect();
    by_length.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let mut seen = fold(&bytes).into_owned();
    for (path, to) in by_length {
        let Some(pad) = path.chars().count().checked_sub(to.chars().count()) else { continue };
        let padded: String = to.chars().chain(std::iter::repeat_n(sep, pad)).collect();
        for (from, into) in [(path.as_bytes().to_vec(), padded.as_bytes().to_vec()), (utf16(path), utf16(&padded))] {
            if from.len() != into.len() {
                continue;
            }
            let (from, mut i) = (fold(&from).into_owned(), 0);
            while let Some(at) = seen[i..].windows(from.len()).position(|w| w == from.as_slice()) {
                let found = i + at..i + at + from.len();
                bytes[found.clone()].copy_from_slice(&into);
                seen[found.clone()].copy_from_slice(&fold(&into));
                i = found.end;
            }
        }
    }
    bytes
}

/// The C objects in an rlib (a static library rustc bundled in) and the
/// members' long names (an MSVC library names its members by full path:
/// ring's objects, in cargo's sources) [`swapped`]; Rust's own members (its
/// metadata, its codegen units) and the symbol table as they are (pure).
fn swapped_bundled(bytes: Vec<u8>, needles: &[(String, &str)]) -> Vec<u8> {
    const MAGIC: &[u8] = b"!<arch>\n";
    if !bytes.starts_with(MAGIC) {
        return bytes;
    }
    let (mut out, mut names, mut at): (Vec<u8>, &[u8], usize) = (bytes.clone(), &[], MAGIC.len());
    while at + 60 <= bytes.len() {
        let head = &bytes[at..at + 60];
        let Some(size) = std::str::from_utf8(&head[48..58]).ok().and_then(|s| s.trim().parse::<usize>().ok()) else {
            break;
        };
        let (data, raw) = (at + 60, String::from_utf8_lossy(&head[..16]).trim_end().to_string());
        let end = data.saturating_add(size).min(bytes.len());
        // GNU's long names (`/<offset>` into `//`), BSD's (`#1/<length>`, the name first in the data).
        let name = if raw == "//" {
            names = &bytes[data..end];
            "//".to_string()
        } else if let Some(n) = raw.strip_prefix("#1/").and_then(|n| n.parse::<usize>().ok()) {
            String::from_utf8_lossy(&bytes[data..(data + n).min(end)]).trim_end_matches('\0').to_string()
        } else if let Some(off) = raw.strip_prefix('/').and_then(|o| o.parse::<usize>().ok()) {
            let rest = names.get(off..).unwrap_or_default();
            String::from_utf8_lossy(&rest[..rest.iter().position(|&c| c == b'\n').unwrap_or(rest.len())])
                .trim_end_matches('/')
                .to_string()
        } else {
            raw.trim_end_matches('/').to_string()
        };
        let rust = name.is_empty() || name == "lib.rmeta" || name.ends_with(".rcgu.o") || name.starts_with("__.SYMDEF");
        if !rust {
            out[data..end].copy_from_slice(&swapped(bytes[data..end].to_vec(), needles));
        }
        at = end + (size & 1);
    }
    out
}

/// A file no flag remaps (see [`write_zip`]) [`swapped`]; on macOS a
/// program changed is signed again (ad hoc, as its linker did), else it
/// would not load.
fn scrub(f: &Path, bytes: Vec<u8>, needles: &[(String, &str)]) -> Result<Vec<u8>, String> {
    let out = swapped(bytes.clone(), needles);
    let macho = [[0xcf, 0xfa, 0xed, 0xfe], [0xca, 0xfe, 0xba, 0xbe]].iter().any(|m| bytes.starts_with(m));
    if !cfg!(target_os = "macos") || !macho || out == bytes {
        return Ok(out);
    }
    let at = f.with_extension("ax-signed");
    std::fs::write(&at, &out).map_err(|e| e.to_string())?;
    let signed = std::process::Command::new("codesign").args(["--force", "--sign", "-"]).arg(&at).output();
    let back = std::fs::read(&at).map_err(|e| e.to_string());
    _ = std::fs::remove_file(&at);
    match signed {
        Ok(o) if o.status.success() => back,
        Ok(o) => Err(format!("{}: codesign: {}", f.display(), String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("{}: codesign: {e}", f.display())),
    }
}

fn file_mode(f: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(f).map_or(0o644, |m| m.permissions().mode() & 0o755)
    }
    #[cfg(not(unix))]
    {
        _ = f;
        0o644
    }
}

pub(crate) fn walk(p: &Path) -> Vec<PathBuf> {
    if p.is_file() {
        return vec![p.to_path_buf()];
    }
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(p) {
        let mut kids: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        kids.sort();
        for k in kids {
            out.extend(walk(&k));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"version = 4

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["aio-rs", "rand"]

[[package]]
name = "rand"
version = "0.9.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "cd"

[[package]]
name = "syn"
version = "2.0.1"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "ab"

[[package]]
name = "aio-rs"
version = "0.3.0"
source = "git+https://github.com/riagentic/aio-rs?tag=v0.3.0#123"
dependencies = ["syn 2.0.1"]
"#;

    #[test]
    fn the_key_is_the_toolchain_the_pack_the_setup_and_aio_rs_s_locked_closure_not_the_app() {
        assert_eq!(
            closure(LOCK),
            "aio-rs 0.3.0 git+https://github.com/riagentic/aio-rs?tag=v0.3.0#123 -\nsyn 2.0.1 registry+https://github.com/rust-lang/crates.io-index ab"
        );
        let l = vec!["--profile".to_string(), "desktop-dev".into()];
        let k = key("rustc 1.98.0", "dev", &l, "", LOCK);
        assert_eq!(k.len(), 32);
        let other_app = LOCK.replace("name = \"app\"", "name = \"notes\"").replace("0.9.0", "0.9.1");
        assert_eq!(key("rustc 1.98.0", "dev", &l, "", &other_app), k, "another app, its own libraries: the same");
        assert_ne!(key("rustc 1.98.0", "release", &l, "", LOCK), k, "another pack");
        assert_ne!(key("rustc 1.99.0", "dev", &l, "", LOCK), k);
        assert_ne!(key("rustc 1.98.0", "dev", &l, "", &LOCK.replace("2.0.1", "2.0.2")), k, "aio-rs's own moved");
        assert_ne!(key("rustc 1.98.0", "dev", &l, "RUSTFLAGS=-Ctarget-cpu=native", LOCK), k, "flags");
        assert_eq!(release_of(LOCK).as_deref(), Some("v0.3.0"));
        assert_eq!(release_of(&LOCK.replace("riagentic/aio-rs?tag", "fork/aio-rs?tag")), None, "a fork's");
        let registry = "[[package]]\nname = \"aio-rs\"\nversion = \"0.8.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
        assert_eq!(release_of(registry).as_deref(), Some("v0.8.0"), "crates.io");
        assert_eq!(release_of("[[package]]\nname = \"aio-rs\"\nversion = \"0.3.0\"\n"), None, "a checkout");
    }

    #[test]
    fn an_apps_own_overflow_checks_take_the_same_pack() {
        let of = |t: &str| lib_profiles(toml::from_str(t).unwrap());
        // As `ax create` wrote it up to 0.8.4, and since.
        let old = "[release]\nlto = true\n[desktop-dev]\ninherits = \"dev\"\noverflow-checks = false\n";
        let new = "[release]\nlto = true\noverflow-checks = true\n[release.package.\"*\"]\noverflow-checks = false\n\
                   [desktop-dev]\ninherits = \"dev\"\noverflow-checks = true\n";
        assert_eq!(of(old), toml::from_str(old).unwrap(), "as 0.8.4's key had it");
        assert_eq!(of(new), of(old));
        // Libraries checked too: other units.
        assert_ne!(of(&new.replace("[release.package.\"*\"]\noverflow-checks = false\n", "")), of(old));
        assert_ne!(
            of(&new
                .replace("[release.package.\"*\"]\noverflow-checks = false", "[release.package.\"*\"]\nopt-level = 3")),
            of(old)
        );
    }

    #[test]
    fn the_setup_has_the_flags_the_cargo_config_and_the_profiles() {
        let d = tempfile::tempdir().unwrap();
        let ws = d.path().join("ws");
        std::fs::create_dir_all(ws.join(".cargo")).unwrap();
        std::fs::write(ws.join("Cargo.toml"), "[workspace]\n[profile.dev.package.\"*\"]\nopt-level = 2\n").unwrap();
        std::fs::write(ws.join(".cargo/config.toml"), "[build]\nrustflags = [\"-Cfoo\"]\n").unwrap();
        let s = setup(&ws, &ws);
        assert!(s.contains("rustflags = [\"-Cfoo\"]") && s.contains("opt-level"), "{s}");
    }

    #[test]
    fn a_unit_is_named_by_its_package_and_hash_and_an_entry_stays_in_the_build_folder() {
        assert_eq!(unit_key("libsyn-0123456789abcdef.rlib").as_deref(), Some("syn-0123456789abcdef"));
        assert_eq!(unit_key("serde_derive-0123456789abcdef.d").as_deref(), Some("serde_derive-0123456789abcdef"));
        assert_eq!(unit_key("aio-rs-shell-0123456789abcdef").as_deref(), Some("aio_rs_shell-0123456789abcdef"));
        assert_eq!(unit_key("libc-0123456789abcdef").as_deref(), Some("libc-0123456789abcdef"), "a folder");
        assert_eq!(unit_key("notes"), None);
        assert!(allowed("desktop-dev/deps/libsyn-0123456789abcdef.rlib", &["desktop-dev"]));
        assert!(allowed("release/.fingerprint/syn-0123456789abcdef/lib-syn", &["release"]));
        let web = WHAT[3].1;
        assert!(allowed("wasm32-unknown-unknown/release/deps/libsyn-0123456789abcdef.rlib", web));
        assert!(allowed("release/build/syn-0123456789abcdef/out/x", web), "the host's build scripts it ran");
        for bad in [
            "../x",
            "desktop-dev/deps/../../x",
            "/etc/passwd",
            "desktop-dev/bin/x",
            "desktop-dev/deps",
            "desktop-dev/deps//x",
            "release/deps/x",
            "deps/x",
        ] {
            assert!(!allowed(bad, &["desktop-dev"]), "{bad}");
            assert!(!allowed(bad, WHAT[3].1) || bad.starts_with("release/"), "{bad}");
        }
    }

    #[test]
    fn a_release_s_server_or_this_machine_s_with_a_key_is_fetched() {
        let gh = "https://github.com/riagentic/aio-rs/releases/download/v0.3.0";
        assert_eq!(source(false, None, Some("v0.3.0"), Some("ed25519:x")), Some(Ok((gh.into(), "ed25519:x".into()))));
        assert_eq!(source(true, None, Some("v0.3.0"), Some("ed25519:x")), None, "AIORT_PREBUILT=0");
        assert_eq!(source(false, None, None, Some("ed25519:x")), None, "no release, no server named");
        assert_eq!(source(false, Some(""), None, None), None);
        assert!(source(false, None, Some("v0.3.0"), None).unwrap().unwrap_err().contains("AIORT_PREBUILT_KEY"));
        let http = source(false, Some("http://example.com"), None, Some("ed25519:x"));
        assert!(http.unwrap().unwrap_err().contains("https"));
        assert!(source(false, Some("https://example.com"), None, Some(" ")).unwrap().is_err(), "an empty key is none");
        assert_eq!(
            source(false, Some("http://127.0.0.1:8000/p/"), Some("v0.3.0"), Some("ed25519:x")),
            Some(Ok(("http://127.0.0.1:8000/p".into(), "ed25519:x".into()))),
            "this machine's, named"
        );
    }

    #[test]
    fn the_pack_listed_is_this_key_s_for_a_glibc_this_machine_has() {
        let sums = "aa  ax.tar.gz\nbb  prebuilt-k1-glibc2.35.zip\ncc  prebuilt-k2.zip\ndd  prebuilt-k1x.zip\n";
        assert_eq!(listed(sums, "k1", Some((2, 39))), Ok(("prebuilt-k1-glibc2.35.zip".into(), "bb".into())));
        assert_eq!(listed(sums, "k1", Some((2, 35))).unwrap().1, "bb");
        assert_eq!(listed(sums, "k1", Some((2, 31))), Err("its pack needs glibc 2.35".into()));
        assert!(listed(sums, "k1", None).is_err(), "no glibc here");
        assert_eq!(listed(sums, "k2", None), Ok(("prebuilt-k2.zip".into(), "cc".into())));
        assert!(listed(sums, "k3", Some((2, 39))).unwrap_err().contains("no pack"));
    }

    #[test]
    fn the_app_s_own_units_are_named_by_its_path_packages_and_their_targets() {
        let meta = serde_json::json!({ "packages": [
            { "name": "notes-app", "source": null, "targets": [{ "name": "notes" }, { "name": "notes_app" }] },
            { "name": "syn", "source": "registry+x", "targets": [{ "name": "syn" }] },
        ]});
        let names = local_names(&meta);
        assert_eq!(names, ["notes_app", "notes"].map(String::from).into_iter().collect::<HashSet<_>>());
    }

    const H: &str = "0123456789abcdef";

    /// A release's folder with key `k`'s pack: the zip of `entries`, the
    /// release's sums, signed by `pkcs8`.
    fn served(dir: &Path, k: &str, entries: &[(&str, &[u8])], pkcs8: &[u8]) {
        std::fs::create_dir_all(dir).unwrap();
        let zip = dir.join(format!("prebuilt-{k}.zip"));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        for (name, bytes) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
        let sha = aio::sha256::hex(&aio::sha256::Sha256::digest(std::fs::read(&zip).unwrap()));
        let sums = format!("{}  aio-rs.tar.gz\n{sha}  prebuilt-{k}.zip\n", "0".repeat(64));
        std::fs::write(dir.join("SHA256SUMS"), &sums).unwrap();
        std::fs::write(dir.join("SHA256SUMS.sig"), aio::update::sign_with(pkcs8, sums.as_bytes()).unwrap()).unwrap();
    }

    /// A downloader of the files in `dir`, held to its caps.
    fn from(dir: &Path) -> impl Fn(&str, &Path, u64, &Progress) -> Result<String, String> + Send + 'static {
        let dir = dir.to_path_buf();
        move |name: &str, to: &Path, cap: u64, _: &Progress| {
            let bytes = std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
            if bytes.len() as u64 > cap {
                return Err(format!("{name}: over the cap"));
            }
            std::fs::write(to, &bytes).map_err(|e| e.to_string())?;
            Ok(aio::sha256::hex(&aio::sha256::Sha256::digest(&bytes)))
        }
    }

    /// What is left of fetches in `target`'s own folder (stages are gone).
    fn left(target: &Path) -> Vec<String> {
        let dir = target.join("aio/prebuilt");
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into()).collect()
    }

    #[test]
    fn a_fetch_lands_whole_or_not_at_all_and_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let (server, target) = (d.path().join("server"), d.path().join("target"));
        let (pkcs8, public) = aio::update::keygen().unwrap();
        let lib = format!("desktop-dev/deps/libsyn-{H}.rlib");
        let fp = format!("desktop-dev/.fingerprint/syn-{H}/lib-syn");
        let out = format!("desktop-dev/build/serde-{H}/root-output");
        let mark = format!("{TARGET_MARK}/desktop-dev/build/serde-{H}/out");
        let said = format!("desktop-dev/build/serde-{H}/output");
        let include = format!("cargo:include={CARGO_MARK}/registry/src/s\n");
        let good: [(&str, &[u8]); 4] =
            [(&lib, b"rlib"), (&fp, b"fp"), (&out, mark.as_bytes()), (&said, include.as_bytes())];
        let fetch = |dir: &Path, key: &str| fetch_within(from(dir), || {}, "k", key, &target, &["desktop-dev"], STALL);
        // Refused: an entry outside the build's folders, a list not signed by the key, a wrong sum.
        served(&server.join("bad"), "k", &[(&lib, b"rlib"), ("desktop-dev/bin/evil", b"x")], &pkcs8);
        assert!(fetch(&server.join("bad"), &public).unwrap_err().contains("refused whole"));
        served(&server.join("good"), "k", &good, &pkcs8);
        let (_, other) = aio::update::keygen().unwrap();
        assert!(fetch(&server.join("good"), &other).unwrap_err().contains("isn't signed"));
        std::fs::write(server.join("good/SHA256SUMS.sig"), "AAAA").unwrap();
        assert!(fetch(&server.join("good"), &public).unwrap_err().contains("isn't signed"), "a bad signature");
        served(&server.join("sum"), "k", &good, &pkcs8);
        std::fs::write(server.join("sum/prebuilt-k.zip"), b"not the zip it lists").unwrap();
        assert!(fetch(&server.join("sum"), &public).unwrap_err().contains("SHA256SUMS says"));
        assert!(!target.join(&lib).exists(), "nothing of a refused fetch reached the build folder");
        assert!(left(&target).is_empty(), "no stage left: {:?}", left(&target));
        // Taken: each unit moved in, the build folder's mark read as this one, nothing left over.
        served(&server.join("good"), "k", &good, &pkcs8);
        assert_eq!(fetch(&server.join("good"), &public).unwrap(), 4);
        assert_eq!(std::fs::read(target.join(&lib)).unwrap(), b"rlib");
        let root_output = std::fs::read_to_string(target.join(&out)).unwrap();
        assert_eq!(root_output, format!("{}/desktop-dev/build/serde-{H}/out", target.display()));
        let cargo = crate::build::cargo_home().unwrap();
        let output = std::fs::read_to_string(target.join(&said)).unwrap();
        assert_eq!(output, format!("cargo:include={}/registry/src/s\n", cargo.display()), "this machine's cargo");
        assert!(left(&target).is_empty(), "{:?}", left(&target));
        // A unit already here is this machine's: it stays.
        std::fs::write(target.join(&lib), b"built here").unwrap();
        fetch(&server.join("good"), &public).unwrap();
        assert_eq!(std::fs::read(target.join(&lib)).unwrap(), b"built here");
    }

    #[test]
    fn a_fetch_stalled_or_past_its_size_builds_here() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        // Slow but coming: waited for, past the stall time (a busy machine's pauses far under it).
        let slow = |_: &str, _: &Path, _: u64, p: &Progress| -> Result<String, String> {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(100));
                p.got.fetch_add(1, Ordering::Relaxed);
            }
            Err("slow, ended".into())
        };
        let slow = fetch_within(slow, || {}, "k", "ed25519:x", &target, &["desktop-dev"], Duration::from_millis(1500));
        assert_eq!(slow.unwrap_err(), "slow, ended", "waited for to its end");
        // Nothing coming: stopped, said.
        let stalled = |_: &str, _: &Path, _: u64, p: &Progress| -> Result<String, String> {
            while !p.stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err("stopped".into())
        };
        let late =
            fetch_within(stalled, || {}, "k", "ed25519:x", &target, &["desktop-dev"], Duration::from_millis(100));
        assert!(late.unwrap_err().contains("no byte came"));
        std::thread::sleep(Duration::from_millis(300));
        assert!(left(&target).is_empty(), "its stage went with it: {:?}", left(&target));
        // A zip bomb: a file that unpacks past the cap, whatever its header says.
        let zip = d.path().join("bomb.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        z.start_file(format!("desktop-dev/deps/libx-{H}.rlib"), zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, &vec![0u8; 3 << 20]).unwrap();
        z.finish().unwrap();
        assert!(std::fs::metadata(&zip).unwrap().len() < 64 << 10, "small as it comes");
        let units = d.path().join("units");
        assert!(
            unpack(&zip, &units, &target, &["desktop-dev"], (2 << 20, 8 << 20)).unwrap_err().contains("refused whole"),
            "one file"
        );
        assert!(
            unpack(&zip, &units, &target, &["desktop-dev"], (8 << 20, 2 << 20)).unwrap_err().contains("refused whole"),
            "in all"
        );
        assert_eq!(unpack(&zip, &units, &target, &["desktop-dev"], (8 << 20, 8 << 20)).unwrap(), 1, "under both caps");
    }

    #[test]
    fn a_pack_has_every_unit_but_the_app_s_and_no_machines_paths() {
        let d = tempfile::tempdir().unwrap();
        let fresh = d.path().join("fresh");
        let deps = fresh.join("desktop-dev/deps");
        let build = fresh.join("desktop-dev/build");
        std::fs::create_dir_all(&deps).unwrap();
        std::fs::create_dir_all(build.join(format!("serde-{H}/out"))).unwrap();
        std::fs::write(deps.join(format!("libsyn-{H}.rlib")), b"rlib").unwrap();
        std::fs::write(deps.join(format!("syn-{H}.d")), b"/h0me/someone/.cargo/registry/src/syn/lib.rs").unwrap();
        std::fs::write(deps.join(format!("serde_derive-{H}.pdb")), b"/h0me/some").unwrap();
        // The app's own unit: built on each machine.
        std::fs::write(deps.join("libnotes-fedcba9876543210.rlib"), b"app").unwrap();
        let out = fresh.join(format!("desktop-dev/build/serde-{H}/out"));
        std::fs::write(build.join(format!("serde-{H}/root-output")), out.display().to_string()).unwrap();
        // A C library's build output, remapped as the Rust is.
        std::fs::write(out.join("libsqlite3.a"), b"/cargo/registry/src/x.c").unwrap();
        let local: HashSet<String> = ["notes".to_string()].into();
        let needles = [("/h0me/someone".to_string(), "~"), ("/h0me/someone/.cargo".to_string(), "/cargo")];
        let both = &needles[..];
        let none = std::collections::HashMap::new();
        // A build script's output names cargo's sources: as a mark.
        let said = "cargo:include=/h0me/someone/.cargo/registry/src/s/inc\n";
        std::fs::write(build.join(format!("serde-{H}/output")), said).unwrap();
        let zip = d.path().join("p.zip");
        assert_eq!(write_zip(&fresh, &["desktop-dev"], &local, both, &none, &zip).unwrap(), 4);
        let mut a = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        let names: Vec<String> = a.file_names().map(|n| n.unwrap().to_string()).collect();
        assert!(names.iter().all(|n| !n.contains("notes") && !n.ends_with(".d") && !n.ends_with(".pdb")), "{names:?}");
        let mut root = String::new();
        a.by_name(&format!("desktop-dev/build/serde-{H}/root-output")).unwrap().read_to_string(&mut root).unwrap();
        let rest = out.strip_prefix(&fresh).unwrap();
        assert_eq!(
            root,
            format!("{TARGET_MARK}{}{}", std::path::MAIN_SEPARATOR, rest.display()),
            "the folder as a mark"
        );
        let mut output = String::new();
        a.by_name(&format!("desktop-dev/build/serde-{H}/output")).unwrap().read_to_string(&mut output).unwrap();
        assert_eq!(output, format!("cargo:include={CARGO_MARK}/registry/src/s/inc\n"), "cargo's home as a mark");
        assert!(
            write_zip(&fresh, &["release"], &local, both, &none, &zip).is_ok_and(|n| n == 0),
            "another pack's folder"
        );
        // Rust's own output naming the home refuses the pack, each file named,
        // in UTF-16 too; a C library's build and a program the build runs are scrubbed.
        std::fs::write(deps.join(format!("libsyn-{H}.rlib")), b"rlib /h0me/someone/.cargo/registry/src/x/a.c").unwrap();
        std::fs::write(out.join("libsqlite3.a"), utf16("/h0me/someone/x.c")).unwrap();
        std::fs::write(build.join(format!("serde-{H}/build-script-build")), b"/h0me/someone/.cargo/x").unwrap();
        // A fingerprint ax can't move to another machine refuses it too.
        let fp = fresh.join(format!("desktop-dev/.fingerprint/syn-{H}"));
        std::fs::create_dir_all(&fp).unwrap();
        std::fs::write(fp.join("lib-syn.json"), b"{}").unwrap();
        std::fs::write(fp.join("lib-syn"), b"00").unwrap();
        let e = write_zip(&fresh, &["desktop-dev"], &local, both, &none, &zip).unwrap_err();
        assert!(e.contains("libsyn-") && !e.contains("libsqlite3.a") && !e.contains("build-script-build"), "{e}");
        assert!(e.contains("lib-syn.json (a fingerprint: cargo hashes it"), "{e}");
        assert!(!zip.exists(), "no pack is left");
        let sep = if cfg!(windows) { "\\" } else { "/" };
        let swept = swapped(b"<</h0me/someone/.cargo/x and /h0me/someone/y>>".to_vec(), both);
        let want = format!(
            "<</cargo{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}/x and ~{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}/y>>",
            s = sep
        );
        assert_eq!(String::from_utf8(swept).unwrap(), want, "each path as it reads, at its length");
        assert_eq!(swapped(utf16("/h0me/someone/z"), both), utf16(&format!("~{}/z", sep.repeat(12))));
        let upper = b"/H0ME/SOMEONE/z".to_vec();
        assert_eq!(holds(&upper, both).is_some(), cfg!(windows), "Windows' paths are case-blind");
        assert_eq!(swapped(upper.clone(), both) != upper, cfg!(windows));
        // An rlib: its C object swapped, Rust's metadata and codegen unit as they are.
        let member = |name: &str, data: &[u8]| {
            let mut m = format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 644, data.len()).into_bytes();
            m.extend(data);
            if data.len() % 2 == 1 {
                m.push(b'\n');
            }
            m
        };
        let c_name = "/h0me/someone/.cargo/r/x.o/";
        let rlib = [
            b"!<arch>\n".to_vec(),
            member("//", format!("{c_name}\n").as_bytes()),
            member("lib.rmeta/", b"/h0me/someone/a"),
            member("a.rcgu.o/", b"/h0me/someone/b"),
            member("/0", b"/h0me/someone/c"),
        ]
        .concat();
        let swept = String::from_utf8_lossy(&swapped_bundled(rlib.clone(), both)).to_string();
        assert_eq!(swept.len(), rlib.len(), "no offset moves");
        assert!(swept.contains("/h0me/someone/a") && swept.contains("/h0me/someone/b"), "Rust's own: as built");
        assert!(!swept.contains("/h0me/someone/c") && swept.contains(&format!("~{}/c", sep.repeat(12))), "{swept}");
        assert!(swept.contains(&format!("/cargo{}/r/x.o/", sep.repeat(14))), "a long name: {swept}");
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("args");
        std::fs::write(&file, "--crate-name\nweb_sys\n--remap-path-prefix=/h=~\n").unwrap();
        let at = format!("@{}", file.display());
        let got = expanded(&["-O".into(), at.clone().into(), "@/no/such/file".into()]);
        let want: Vec<std::ffi::OsString> =
            ["-O", "--crate-name", "web_sys", "--remap-path-prefix=/h=~", "@/no/such/file"].map(Into::into).into();
        assert_eq!(got, want, "a long call's arguments are seen as given");
        let said = format!("cargo:include={TARGET_MARK}/x\nPATH = Some(C:\\Users\\someone)\ncargo::rustc-link-lib=z\n");
        assert_eq!(directives(&said), format!("cargo:include={TARGET_MARK}/x\ncargo::rustc-link-lib=z\n"));
        assert_eq!(directives("warning: a log\n"), "");
        // A library that still names the home: the pack is refused.
        std::fs::write(deps.join(format!("libsyn-{H}.rlib")), b"rlib /h0me/someone/.cargo").unwrap();
        assert!(write_zip(&fresh, &["desktop-dev"], &local, both, &none, &zip).unwrap_err().contains("/h0me/someone"));
    }
}
