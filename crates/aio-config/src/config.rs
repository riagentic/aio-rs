//! `aio.toml`: an app's one config file. Every key has a visible default;
//! an unknown key is an error (a typo never silently does nothing).
//! Secrets (the sync token) never live here: see `token`.
use aio_macros::Lit;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Cells in the app's own process; nothing listens.
    #[default]
    Standalone,
    /// A window on cells another process serves (`[client] server`).
    Client,
    /// Cells here, served to clients (`[server] listen`), with a window.
    ClientServer,
    /// Cells here, served, no window.
    Server,
    Cli,
}

impl Mode {
    /// Whether an app of this mode opens a window: a server or a CLI doesn't.
    pub const fn has_window(self) -> bool {
        !matches!(self, Mode::Server | Mode::Cli)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mode: Mode,
    /// Who publishes it, `Name <email>`: system packages need it (`--deb`).
    #[serde(default)]
    pub maintainer: Option<String>,
    /// Ported from aio app `port_of` (its aio `appId`): it runs on that app's
    /// aio home (`~/.<port_of>`, its profiles, `AIO_APPS_DIR`) and `state.db`, which
    /// aio can still open after (docs/migration/data.md).
    #[serde(default)]
    pub port_of: Option<String>,
    /// `major.minor` (aio numbers builds from git: `1.2.<commit count>`)
    /// or a pinned `major.minor.patch`, perhaps with a stage (`1.2-beta`);
    /// none: the package's (`Cargo.toml`), as written.
    #[serde(default)]
    pub version: Option<String>,
    /// Where a client-server app shows its UI: `window` (the runtime's) or
    /// `browser` (aio's `client: "browser"`): its own page in the system
    /// browser (`aio_shell::web`), running until asked to stop.
    #[serde(default)]
    pub ui: Shown,
    /// The page's language, `<html lang>` (screen readers, spellcheck and
    /// translation read it, WCAG 3.1.1); unset: `en`.
    #[serde(default)]
    pub lang: Option<String>,
    /// Where the window's spellchecker finds a language the OS doesn't
    /// check ([`spellcheck_refused`]): `os` (only the OS's and dictionaries
    /// already on the machine: nothing fetched), `off`, `google` (Chromium's,
    /// from Google's CDN) or the `https://` folder of the app's own `.bdic` files.
    #[serde(default = "App::default_spellcheck")]
    pub spellcheck: String,
    /// The page's direction, `<html dir>`. Never guessed from `lang`.
    #[serde(default)]
    pub dir: Dir,
    /// The clock cron schedules read (`#[cron]`, `cx.cron`): `utc`, as aio's
    /// did, so a port's jobs fire when they did; `local`: this machine's time zone.
    #[serde(default)]
    pub tz: Tz,
    /// `false` (aio's `profiles: false`, a kiosk or a service): one home
    /// only; a launch naming another (`--profile`, `AIORT_PROFILE`,
    /// `AIO_PROFILE`, `--home`) is refused. `AIORT_DATA` and `--instance`
    /// still give a sandbox.
    #[serde(default = "yes")]
    pub profiles: bool,
    /// The app's own launch flags (aio's `appFlags`), `--name` each:
    /// declared, a launch flag one typo from one of them or of aio's own
    /// is refused with the one meant; any other goes to the app as ever.
    #[serde(default)]
    pub flags: Vec<String>,
    /// URL schemes the app opens on every platform (`myapp://users/7`): an
    /// install registers them with the OS, and each link reaches the app
    /// (`aio::ui::links`; a `router!` goes there), whether it was running
    /// or started by it. A link is untrusted input, never a command.
    /// Lower-case, none of the system's (`https`, `file`…).
    #[serde(default)]
    pub schemes: Vec<String>,
    /// The window's own icon, `assets/icon.png` beside `aio.toml`, put in
    /// by `aio::config!()`; empty: none (the desktop shell then draws the
    /// monogram, `aio::icon`, in the app's hue).
    #[serde(skip)]
    pub icon: &'static [u8],
}

impl Default for App {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            mode: Mode::default(),
            maintainer: None,
            port_of: None,
            version: None,
            ui: Shown::default(),
            lang: None,
            spellcheck: Self::default_spellcheck(),
            dir: Dir::default(),
            tz: Tz::default(),
            profiles: true,
            flags: vec![],
            schemes: vec![],
            icon: &[],
        }
    }
}

impl App {
    fn default_spellcheck() -> String {
        "os".into()
    }

    /// The name the monogram draws: the app's, else its id.
    pub fn label(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }
}

/// Why `[app] spellcheck` can't be `v`, or `None` (pure). Chromium checks a
/// language the OS doesn't (Linux: every one; Windows: one without a
/// language pack) with a `.bdic` dictionary, fetched from `google` or the
/// app's own folder: the folder is a URL ending in `/`
/// (`<url>en-us-10-1.bdic` is fetched, as Electron's
/// `hunspell_dictionaries.zip` names them). Naming it is the consent: its
/// host needs no `[capabilities] network` entry ([`Config::implied_network`]),
/// so `network` is no longer looked at.
pub fn spellcheck_refused(v: &str, network: &[String]) -> Option<String> {
    let _ = network;
    if ["os", "off", "google"].contains(&v) {
        return None;
    }
    let local = v.starts_with("http://127.0.0.1:") || v.starts_with("http://[::1]:");
    let named = !crate::capabilities::host_port(v).0.is_empty();
    (!((v.starts_with("https://") || local) && v.ends_with('/') && named)).then(|| {
        format!(
            "[app] spellcheck {v:?} is \"os\" (nothing fetched), \"off\", \"google\" or the https:// folder of \
             the app's own .bdic dictionaries, ending in / (\"https://example.org/dictionaries/\")"
        )
    })
}

/// `[app] tz`: the clock of cron schedules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Tz {
    #[default]
    Utc,
    /// This machine's local time (its DST changes too).
    Local,
}

/// `[app] dir`: which way the page's text runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    #[default]
    Ltr,
    Rtl,
    /// The browser's guess from the first strong character.
    Auto,
}

/// `[app] ui`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    #[default]
    Window,
    Browser,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct History {
    /// How long every step is kept before folding into a snapshot.
    #[serde(default = "History::default_keep", with = "span")]
    pub keep: Duration,
    /// Time travel (`ax timetravel`, the panel) may step through it (aio's
    /// `diagnostics.dev.timeTravel`). `false` refuses every step; the
    /// history is kept all the same.
    #[serde(default = "History::default_travel")]
    pub travel: bool,
    /// The store's newest events kept at most, all its cells together:
    /// older ones fold as past `keep`, so a chatty app's disk stays bounded.
    #[serde(default = "History::default_max_events")]
    pub max_events: u64,
    /// The most megabytes the store's history takes, all its cells
    /// together (events, and the older snapshots): older steps fold as
    /// past `keep`, whatever the size of a call or a state.
    #[serde(default = "History::default_max_mb")]
    pub max_mb: u64,
}

impl History {
    fn default_keep() -> Duration {
        Duration::from_secs(90 * 86_400)
    }

    fn default_max_events() -> u64 {
        10_000_000
    }

    fn default_max_mb() -> u64 {
        256
    }

    fn default_travel() -> bool {
        true
    }
}

impl Default for History {
    fn default() -> Self {
        Self {
            keep: Self::default_keep(),
            travel: true,
            max_events: Self::default_max_events(),
            max_mb: Self::default_max_mb(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// `host:port` to serve synced cells on. A clash stops startup.
    pub listen: Option<String>,
    /// Answer LAN discovery probes (UDP 8099, aio's format).
    #[serde(default)]
    pub discover: bool,
    /// Let new devices pair with a PIN (`POST /__aio/pair`).
    #[serde(default)]
    pub pairing: bool,
    /// Serve over TLS, with this machine's root (`aio::tls`).
    #[serde(default)]
    pub tls: bool,
    /// With `tls`: the operator's own certificate chain and key (PEM files,
    /// absolute paths: aio.toml is built into the app) instead of aio's
    /// local root, e.g. one a public CA signed.
    pub cert: Option<std::path::PathBuf>,
    pub key: Option<std::path::PathBuf>,
    /// The security headers ([`crate::security`]).
    #[serde(default)]
    pub security: crate::security::Security,
    /// Names it is reached as besides IPs, `localhost` and `.local` (a
    /// reverse proxy's, a custom domain); any other Host is refused.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// Served beyond loopback: a socket upgrade must say its Origin.
    #[serde(default)]
    pub strict_origin: bool,
    /// Behind a reverse proxy: the header it overwrites with the client's
    /// address (`x-forwarded-for`), whose last hop is then the client.
    #[serde(default)]
    pub trust_proxy: Option<String>,
    /// Each link's limits (`[server.limits]`).
    #[serde(default)]
    pub limits: Limits,
    /// Extra read-only dirs by path prefix (aio's `assets`), behind the key:
    /// `[server.dirs]` `"/media" = "media"`. A relative dir is in the app's
    /// files tier (`<data>/files`: never its key or store), an absolute one
    /// the operator's.
    #[serde(default)]
    pub dirs: std::collections::BTreeMap<String, std::path::PathBuf>,
    /// The same, for anyone without the key (aio's `publicDir`): only what a
    /// page shown before sign-in needs.
    #[serde(default)]
    pub public_dirs: std::collections::BTreeMap<String, std::path::PathBuf>,
    /// Open on purpose (aio's `key: false`): links and routes need no key, so
    /// anyone who reaches the port reads the state and calls methods. Said
    /// loudly at boot and by `ax doctor`; minting a PIN keeps the key. Not
    /// with `[accounts]`, whose sessions are the gate then.
    #[serde(default)]
    pub open: bool,
    /// Other processes of this user reach a release build's cells through
    /// its local door (`ax state`, `ax call`, other apps as peers), with a
    /// client's rights (aio's `allowLocalPeers`, which aio leaves off).
    /// `false`: a release build opens no door; a debug build always does.
    #[serde(default = "yes")]
    pub local_peers: bool,
    /// A web page's console in the app's log (`[page]` lines, aio's client
    /// log forwarding, a release too): its pages post it to `/__aio/log`,
    /// 100 lines a second at most. `false`: nothing is taken.
    #[serde(default = "yes")]
    pub page_log: bool,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            listen: None,
            discover: false,
            pairing: false,
            tls: false,
            cert: None,
            key: None,
            security: Default::default(),
            hosts: vec![],
            strict_origin: false,
            trust_proxy: None,
            limits: Default::default(),
            dirs: Default::default(),
            public_dirs: Default::default(),
            open: false,
            local_peers: true,
            page_log: true,
        }
    }
}

/// The framework's own paths: `/ws` and `/__aio…`, never an app's.
pub fn reserved(path: &str) -> bool {
    path == "/ws" || path.starts_with("/__aio")
}

/// Why `[server] dirs` / `public_dirs` can't be served as written, or `None`.
fn dirs_problem(s: &Server) -> Option<String> {
    use std::path::Component;
    let all = || s.dirs.iter().map(|d| ("dirs", d)).chain(s.public_dirs.iter().map(|d| ("public_dirs", d)));
    for (k, (prefix, dir)) in all() {
        let p = prefix.trim_end_matches('/');
        if !p.starts_with('/')
            || reserved(p)
            || p.split('/').skip(1).any(|s| s.is_empty() || (s.starts_with('.') && s != ".well-known"))
        {
            return Some(format!(
                "[server.{k}] {prefix:?} is not a prefix to serve at: a path like \"/media\" (not /, /ws or /__aio…)"
            ));
        }
        if dir.as_os_str().is_empty() || dir.components().any(|c| matches!(c, Component::ParentDir)) {
            return Some(format!(
                "[server.{k}] {prefix:?}: {:?} is a folder in the files tier or an absolute one, without ..",
                dir.display()
            ));
        }
    }
    let mut seen: Vec<&str> = all().map(|(_, (p, _))| p.trim_end_matches('/')).collect();
    seen.sort();
    seen.windows(2).find(|w| w[0] == w[1]).map(|w| format!("[server] {:?} is served twice", w[0]))
}

/// A server's limits. Each one tells the sender: a refused client gets
/// 503 with the reason, a too-big message a close (1009) naming the limit;
/// a fast sender is read more slowly, so nothing is ever dropped. Clients
/// learn them on connect, check sizes before sending and pace themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Open links at most.
    pub clients: usize,
    /// Largest message a client may send, in bytes.
    pub max_message: usize,
    /// Calls a link may make per second (bursts up to twice that).
    pub calls_per_sec: u32,
    /// Bytes a link may send per second (bursts up to twice that).
    pub bytes_per_sec: u32,
    /// A link is sent at most one change per this span (aio's
    /// `syncIntervalMs`): the first of a burst at once, the rest folded
    /// into one; a person's call goes at once. Zero: each change at once.
    #[serde(alias = "sync_interval_ms", with = "ms_span")]
    pub sync_interval: Duration,
    /// A change whose patch is more than this percent of the whole view is
    /// sent as the view (aio's `fullStateThreshold`, as a percent). `0`:
    /// always the view.
    pub full_state_percent: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            clients: 256,
            max_message: 4 << 20,
            calls_per_sec: 200,
            bytes_per_sec: 8 << 20,
            sync_interval: Duration::from_millis(50),
            full_state_percent: 50,
        }
    }
}

/// Accounts (`aio::auth`): served clients sign in as users, in `data/auth.db`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Accounts {
    /// On: the shared key no longer opens sync; a session does, and the
    /// user is the session's.
    #[serde(default)]
    pub on: bool,
    /// Sessions without accounts (aio's `sessions: true`): no users, no
    /// login doors; the app issues sessions itself (`auth::serving()`'s
    /// `issue`, say from a server fn that checked its own credential), and
    /// a session token is that user on every door until it expires or is
    /// revoked. `on` includes it.
    #[serde(default)]
    pub sessions: bool,
    /// Anyone may make an account (`POST /__aio/auth/signup`).
    #[serde(default)]
    pub signup: bool,
    /// How long a session lives unused (used past half, it is renewed).
    #[serde(default = "thirty_days", with = "span")]
    pub session: Duration,
    /// The most live sessions per user (default 10); a new one past it
    /// ends the oldest.
    #[serde(default = "ten")]
    pub max_sessions: Option<u32>,
    /// No sign-in until the account's email is verified (needs the app's
    /// mail hook, `Http::mail`, or the operator's `ax auth verify`).
    #[serde(default)]
    pub require_verified: bool,
    /// Users may turn on a second factor, TOTP (aio's `auth.totp`); `false`:
    /// enrollment is refused, a factor already on stays on.
    #[serde(default = "yes")]
    pub totp: bool,
    /// A sign-in sets the HttpOnly session cookie (aio's `auth.cookie`);
    /// `false`: the session is the answer's token alone, a bearer.
    #[serde(default = "yes")]
    pub cookie: bool,
}

fn ten() -> Option<u32> {
    Some(crate::auth::MAX_SESSIONS)
}

fn thirty_days() -> Duration {
    Duration::from_secs(30 * 86_400)
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            on: false,
            sessions: false,
            signup: false,
            session: thirty_days(),
            max_sessions: ten(),
            require_verified: false,
            totp: true,
            cookie: true,
        }
    }
}

impl Accounts {
    /// Why these accounts can't serve with `mail` (a mail hook) as it is
    /// (aio's boot refusal): anyone may sign up but no one may sign in
    /// unverified, and nothing sends the mail that verifies.
    pub fn unverifiable(&self, mail: bool) -> Option<String> {
        (self.on && self.signup && self.require_verified && !mail).then(|| {
            "[accounts] signup and require_verified: no one who signs up could ever sign in, as nothing sends the \
             mail that verifies; give the server a mail hook (Http::mail), or verify each account by hand with \
             signup off (ax auth <app> verify <id>)"
                .into()
        })
    }

    /// The policy `aio::auth` runs.
    pub fn policy(&self) -> crate::auth::Policy {
        let ttl_ms = i64::try_from(self.session.as_millis()).unwrap_or(i64::MAX);
        crate::auth::Policy {
            ttl_ms,
            max_sessions: self.max_sessions,
            signup: self.signup,
            require_verified: self.require_verified,
            totp: self.totp,
            cookie: self.cookie,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Client {
    /// `host:port` of the app's server.
    pub server: Option<String>,
    /// How long a call waiting for the server is kept once the queue is full
    /// (`"7d"`): then a new call drops the oldest past it, and says so. Unset
    /// or `"off"`: nothing is dropped; a full queue refuses new calls.
    #[serde(default, with = "span_or_off")]
    pub retention: Option<Duration>,
    /// Per method, `"cell.method" = "60s"` (or `"off"`: as long as it takes):
    /// how long a confirmed call waits for the server's answer (else 15s).
    #[serde(default, with = "spans_or_off")]
    pub timeouts: std::collections::BTreeMap<String, Option<Duration>>,
    /// A paired server whose certificate its pin no longer covers is
    /// refused until paired again (aio's `strictPin`); unset, one that
    /// proves it holds the app's key is pinned again (`--strict-pin` per launch).
    #[serde(default)]
    pub strict_pin: bool,
    /// How the copy reaches its server (aio's `transport`): `"auto"` (a
    /// WebSocket, plain HTTP requests when one doesn't get through), `"ws"`
    /// (WebSocket only) or `"poll"` (HTTP requests only).
    #[serde(default)]
    pub transport: Transport,
}

/// How a synced copy reaches its server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// A WebSocket; plain HTTP requests when the upgrade is blocked (a
    /// proxy or CDN that drops it).
    #[default]
    Auto,
    /// A WebSocket only.
    Ws,
    /// Plain HTTP requests only (long polls).
    Poll,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// Hosts aio's outbound requests may reach besides this machine;
    /// everything else is refused ([`crate::capabilities`]). A host this
    /// file names elsewhere (`[updates] url`, `[feedback] url`, `[app]
    /// spellcheck`) needs no entry for that use
    /// ([`Config::implied_network`]). A client's server (`[client] server`, a
    /// pairing, the connect page) is the person's pick, reached without one.
    #[serde(default)]
    pub network: Vec<String>,
    /// The USB devices `aio::hw` may see and open: `"2c97"` (a vendor's,
    /// its id as `lsusb` shows it), `"2c97:0001"` (one product) or `"*"`
    /// (any). Everything else is invisible to the app. The Android build
    /// declares them (the APK opens when one is plugged in); a Linux `.deb`
    /// installs their udev rule.
    #[serde(default)]
    pub usb: Vec<String>,
}

impl Capabilities {
    /// The first entry that is no host or device, with the fix.
    fn bad(&self) -> Option<String> {
        let net = self.network.iter().find_map(|e| crate::capabilities::bad_entry(e));
        net.or_else(|| self.usb.iter().find_map(|e| crate::capabilities::usb_entry(e).err()))
    }
}

/// Signed updates. Off without `url`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Updates {
    /// Where releases are: `<url>/<channel>/<os>-<arch>.json`. https only
    /// (a loopback `http://127.0.0.1` for tests), a folder (`file:///mnt/releases/notes`:
    /// a share, a USB stick), or `github:<owner>/<repo>`:
    /// its GitHub releases (`aio::update::release_dir`), or a repository
    /// (`git+https://`, `git+ssh://`, `git+file://`) whose `channel` branch
    /// or tag is built here when its commit or tag is signed by one of `keys`
    /// (`aio::update::git_remote`).
    #[serde(default)]
    pub url: Option<String>,
    /// The release keys this app trusts (`ed25519:<base64>`, from `ax keygen`);
    /// a git source's may be OpenSSH lines too (`ssh-ed25519 <base64>`).
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default = "stable")]
    pub channel: String,
    /// How often a running app looks for a release; `"off"`: only when the
    /// app asks (the `updates` cell's `check`).
    #[serde(default = "six_hours", with = "span_or_off")]
    pub every: Option<Duration>,
    /// `every` for some channels (`{ beta = "5m", nightly = "off" }`): where
    /// you ship into it now, a check a minute; where users are, a few a day.
    #[serde(default, with = "spans_or_off")]
    pub every_by_channel: std::collections::BTreeMap<String, Option<Duration>>,
    /// `true`: a release is downloaded in the background and installed at
    /// the next start (a server, with no one to ask: at once). `false`: it is
    /// only offered, and installs when the app says (the cell's `apply`).
    #[serde(default = "yes")]
    pub auto: bool,
    /// Offer prereleases (`2.1.0-rc.1`). Unset: only off `stable`, or to an
    /// app on a prerelease already.
    #[serde(default)]
    pub prerelease: Option<bool>,
    /// Installed versions kept, the running one included (at least 2: a
    /// rollback needs the one before).
    #[serde(default = "three")]
    pub keep: usize,
    /// Every release signs in the commit it was built from (as `ax release
    /// --commit`): only installs on aio-rs 0.3 or newer read such a manifest.
    #[serde(default)]
    pub sign_commit: bool,
}

fn stable() -> String {
    "stable".into()
}

fn six_hours() -> Option<Duration> {
    Some(Duration::from_secs(6 * 3600))
}

fn yes() -> bool {
    true
}

fn three() -> usize {
    3
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            url: None,
            keys: vec![],
            channel: stable(),
            every: six_hours(),
            every_by_channel: Default::default(),
            auto: true,
            prerelease: None,
            keep: 3,
            sign_commit: false,
        }
    }
}

impl Updates {
    /// How often an app on `channel` looks for a release; `None`: off.
    /// Unless `every_by_channel` names it, `dev` looks at least every
    /// minute and `test` every 5 minutes: where you ship into it now.
    pub fn every_on(&self, channel: &str) -> Option<Duration> {
        let most = match channel {
            "dev" => Duration::from_secs(60),
            "test" => Duration::from_secs(300),
            _ => Duration::MAX,
        };
        self.every_by_channel.get(channel).copied().unwrap_or(self.every.map(|e| e.min(most)))
    }
}

/// How hard each commit is saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Durability {
    /// Survives the app crashing; the last commits may be lost if the
    /// machine loses power (SQLite WAL, `synchronous = NORMAL`).
    #[default]
    Normal,
    /// Each commit is on disk before the call returns (`synchronous = FULL`).
    /// Phones always use it: the OS may kill the app at any moment.
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Data {
    #[serde(default)]
    pub durability: Durability,
    /// The store's file in `data/` (aio's `dbPath`, e.g. `vault.db`).
    #[serde(default = "Data::default_store")]
    pub store: String,
    /// Files in `data/` set aside at boot as `<name>.pre-migration` (with
    /// their `-wal` and `-shm`), never deleted: an old store the app no
    /// longer opens (an aio app retiring a stray `state.db`).
    #[serde(default)]
    pub retire: Vec<String>,
    /// Pragmas set on the store's file after aio's own (aio's `dbPragmas`,
    /// e.g. `"PRAGMA cache_size = -16000"`); one SQLite ignores refuses the
    /// boot. Not `journal_mode`, `synchronous` (that is `durability`) or
    /// `user_version`: the store relies on them.
    #[serde(default)]
    pub pragmas: Vec<String>,
    /// `false`: the state lives in memory only, never saved, and starts
    /// from its defaults on every launch (aio's `persist: false`; the launch
    /// flag `--no-persist` does it for one run).
    #[serde(default = "yes")]
    pub persist: bool,
    /// `true`: only `#[cell(persist)]` cells are saved; every other cell
    /// lives in memory and starts from its defaults each launch (aio's
    /// `cellDefaults: { persist: "none" }`). `false` (the default): every
    /// cell opened on the store is saved, unless `#[cell(persist = false)]`.
    #[serde(default)]
    pub only_persist: bool,
    /// How long a run of `#[coalesce]` calls is held before it goes into the
    /// log (aio's `persistDebounceMs`): a crash loses at most this much.
    #[serde(default = "Data::default_coalesce", alias = "coalesce_ms", with = "ms_span")]
    pub coalesce: Duration,
    /// How often a running app backs its store up into `<home>/backups`
    /// (`"1d"`, `"6h"`); `"off"` (the default): only when asked (`ax backup`).
    #[serde(default, with = "span_or_off")]
    pub backup_every: Option<Duration>,
    /// How often a running app makes its store's good copy again (aio's
    /// rolling `db.snapshot` that `checkIntegrityOnBoot` restores from):
    /// a damaged store comes back from it with at most this much lost.
    /// `"off"` (the default): once a day, at boot.
    #[serde(default, with = "span_or_off")]
    pub snapshot_every: Option<Duration>,
    /// Timed backups kept, the newest; older ones are removed (at least 1).
    #[serde(default = "Data::default_backup_keep")]
    pub backup_keep: usize,
}

/// The store's own pragmas, never an app's: `[data] pragmas` can't set them.
const STORE_PRAGMAS: [&str; 3] = ["journal_mode", "synchronous", "user_version"];

impl Data {
    fn default_store() -> String {
        "state.db".into()
    }

    fn default_coalesce() -> Duration {
        Duration::from_millis(100)
    }

    fn default_backup_keep() -> usize {
        7
    }
}

impl Default for Data {
    fn default() -> Self {
        Self {
            durability: Durability::default(),
            store: Self::default_store(),
            retire: vec![],
            pragmas: vec![],
            persist: true,
            only_persist: false,
            coalesce: Self::default_coalesce(),
            backup_every: None,
            snapshot_every: None,
            backup_keep: Self::default_backup_keep(),
        }
    }
}

/// `[home]`: where the app's home is, set by its author; `--home`,
/// `--profile` and `--instance` still win. `dir` is any app's; the others
/// are a ported app's own rules, as its aio code resolved them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields, default)]
pub struct Home {
    /// The home itself, absolute or `~/…` (aio's `appDir`): `data/`,
    /// `logs/` and `cache/` in it; a profile beside it (`<dir>-<name>`).
    pub dir: Option<String>,
    /// A variable naming the home (`PURSE_HOME`): it beats `AIO_APPS_DIR`.
    pub env: Option<String>,
    /// A folder beside the app's binary (`purse-data`): the home when it
    /// exists (a portable install). Not in a debug build.
    pub portable: Option<String>,
    /// A debug build's home in the user's folder (`.purse-dev`), so a dev
    /// run never opens the real data. A profile counts from the plain home.
    pub dev: Option<String>,
    /// The app's own older layouts, moved into its home once, before the
    /// store opens: `{ from = "$XDG_DATA_HOME/purse", files = ["data/vault.db"] }`.
    /// Any app's.
    pub moved: Vec<Moved>,
}

/// One older layout of `[home] moved`: each file lands at its own path in
/// the home (`data/vault.db` → `<home>/data/vault.db`), never over one there;
/// a database with its `-wal`, `-shm` and `-journal`, or not at all.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Moved {
    /// The folder: `~/…`, `$HOME/…` or `$XDG_DATA_HOME/…` (a test's own
    /// world in a test).
    pub from: String,
    /// The files in it, by their path there.
    pub files: Vec<String>,
}

/// The variable `[home] moved`'s `from` counts from, and the rest of it
/// (pure): `~/a` and `$HOME/a` are `("HOME", "a")`, `$XDG_DATA_HOME/a` is
/// `("XDG_DATA_HOME", "a")`; anything else is none.
pub fn moved_from(from: &str) -> Option<(&'static str, &str)> {
    [("~/", "HOME"), ("$HOME/", "HOME"), ("$XDG_DATA_HOME/", "XDG_DATA_HOME")]
        .into_iter()
        .find_map(|(p, var)| Some((var, from.strip_prefix(p)?)))
}

/// A path that stays in its folder: relative, each part a name (pure).
fn inside(p: &str) -> bool {
    !rooted_anywhere(p) && p.split(['/', '\\']).all(|c| !matches!(c, "" | "." | ".."))
}

/// `[log]`: what the log keeps. The app, error and warning logs hold at
/// most `3 × keep × file_mb` together, whatever the app does.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields, default)]
pub struct Log {
    /// The lowest level written: `trace`, `debug`, `info`, `warn`, `error`.
    pub level: crate::log::Level,
    /// Files kept per log (`app.log`, `app.1.log` …), at least 1.
    pub keep: usize,
    /// A file rotates at this size, in MB.
    pub file_mb: u64,
    /// How often a `heartbeat` line (uptime, calls, errors) is written;
    /// `None` (`"off"`): never.
    #[serde(with = "heartbeat")]
    pub heartbeat: Option<Duration>,
    /// Methods (`notes.tick`) whose calls are not logged even at `debug`.
    pub suppress: Vec<String>,
    /// Each run starts fresh files (aio's per-run `debug.log`): the last
    /// run's move to `app.1.log` …, `keep` runs (or size steps) kept.
    pub per_run: bool,
    /// The log folder of the app's own home, absolute or `~/…` (aio's
    /// `logging.dir`); a profile, an instance, `--home` or `AIORT_DATA`
    /// keeps its own `logs/`, so two copies never share a file.
    pub dir: Option<String>,
    /// Lines go to the terminal too. `false`: to the log files alone, for
    /// an app that draws the whole terminal itself (a full-screen
    /// `mode = "cli"` app), whose screen a boot report would break.
    pub terminal: bool,
}

impl Default for Log {
    fn default() -> Self {
        Self {
            level: crate::log::Level::Info,
            keep: 5,
            file_mb: 10,
            heartbeat: Some(Duration::from_secs(3600)),
            suppress: vec![],
            per_run: false,
            dir: None,
            terminal: true,
        }
    }
}

/// What `ax build <app>` makes, in order (the kinds: `ax build <app> --list`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// A kind (`"deb"`), or `{ name, kind, bin }`: a labelled one, to have
    /// two of a kind or build another binary of the workspace.
    #[serde(default)]
    pub targets: Vec<Target>,
    /// The desktop binary's size budget in MB, the app's own limit: the
    /// build fails above it and says which crates take the space. A number
    /// (`14.5`) or a size (`"14.5MB"`). Unset: no limit; a binary bigger
    /// than most (10 MB, a server 8) is only told.
    #[serde(default, deserialize_with = "crate::budgets::mb::deserialize", skip_serializing_if = "Option::is_none")]
    pub budget_mb: Option<f64>,
    /// Where `ax build` puts what it makes, and where `ax release`,
    /// `ax install` and `ax lab` look (aio's `build.out`): relative to the
    /// workspace, or absolute; unset: `dist`. `--out` wins for one run.
    #[serde(default)]
    pub out: Option<String>,
    /// A CSS toolchain run before every build ax makes (`ax start`,
    /// `restart`, `watch`, `dev`, `build`, `test`) and on every change in
    /// `ax dev` (Tailwind, Sass): a command line split on spaces, or argv as
    /// a list. Never through a shell.
    #[serde(default)]
    pub css: Option<Css>,
    /// Steps that make a file the app builds in (an island's script bundle),
    /// by name: each runs before every build ax makes (as `css` does), while
    /// its `out` is missing or older than a file it `watch`es.
    #[serde(default)]
    pub islands: std::collections::BTreeMap<String, IslandBuild>,
    #[serde(default)]
    pub android: AndroidBuild,
    #[serde(default)]
    pub macos: MacBuild,
    #[serde(default)]
    pub windows: WindowsBuild,
    /// The window a first start shows while Electron downloads, and its
    /// Retry / Quit question (aio's `electron.downloadWindow`).
    #[serde(default)]
    pub download_window: DownloadWindow,
    /// Every build then starts each Linux artifact it made headless, stops
    /// it and checks its log, as `--smoke` does.
    #[serde(default)]
    pub smoke: bool,
    /// The OS and CPU each desktop target is built for (`linux`,
    /// `linux-arm64`, `windows`, `windows-arm64`, `macos`, `macos-arm64`,
    /// `host`); unset: this machine. `ax build` checks the names.
    #[serde(default)]
    pub platforms: Vec<String>,
    /// Where a desktop app's Electron comes from: `shared` (one per machine,
    /// fetched at the first start) or `bundled` (an offline build: in the
    /// package beside the binary, trimmed; a macOS one is made on a Mac).
    #[serde(default)]
    pub runtime: RuntimeFrom,
    /// A bundled runtime's optional Chromium GPU extras (software Vulkan,
    /// DirectX shader compilers): `keep`, or `strip` for a smaller package
    /// that draws less well where no GPU driver works.
    #[serde(default)]
    pub chromium_extras: Extras,
    /// The splash: the app's image (and text) on screen from its start until
    /// its window has loaded, on the desktop, the web and Android.
    #[serde(default)]
    pub splash: Option<Splash>,
    /// Folders built into the app by URL prefix (aio's `assets`): `"/media"
    /// = "media"` (from `aio.toml`'s folder) is the app's `/media/…` in its
    /// window, its server, its web build and its APK.
    #[serde(default)]
    pub assets: std::collections::BTreeMap<String, std::path::PathBuf>,
    /// Their files, `(URL path, bytes)`, put in by `aio::config!()` (empty elsewhere).
    #[serde(skip)]
    pub asset_files: &'static [(&'static str, &'static [u8])],
    /// The app's web build, `(path in it, bytes)`: what `ax build` puts in
    /// a `ui = "browser"` app that serves (`AIORT_WEB_SHELL`, read by
    /// `aio::config!()`), its server's page when the app gives none.
    #[serde(skip)]
    pub shell_files: &'static [(&'static str, &'static [u8])],
}

// `budget_mb` is parsed finite and above zero: never NaN.
impl Eq for Build {}
impl Eq for AndroidBuild {}

/// The files of `[build] assets` under `at` (`aio.toml`'s folder): each
/// one's URL path, percent-encoded as a browser asks for it (`/media/a%20b.png`),
/// and its file, sorted. Dotfiles are left out (never served); a folder that
/// isn't there is refused. Read where `aio.toml` is (the build, not the app).
#[cfg(feature = "toml")]
pub fn asset_files(
    at: &std::path::Path,
    assets: &std::collections::BTreeMap<String, std::path::PathBuf>,
) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    fn walk(dir: &std::path::Path, url: &str, out: &mut Vec<(String, std::path::PathBuf)>) -> Result<(), String> {
        let rd = std::fs::read_dir(dir).map_err(|e| format!("[build] assets: {}: {e}", dir.display()))?;
        for e in rd {
            let e = e.map_err(|e| e.to_string())?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if name.contains([':', '*']) {
                return Err(format!(
                    "[build] assets: {}: a name with : or * can't be a URL path (rename it)",
                    e.path().display()
                ));
            }
            let (p, url) = (e.path(), format!("{url}/{}", encode(&name)));
            match p.is_dir() {
                true => walk(&p, &url, out)?,
                false if p.is_file() => out.push((url, p)),
                false => {}
            }
        }
        Ok(())
    }
    let mut out = vec![];
    for (prefix, dir) in assets {
        let d = at.join(dir);
        if !d.is_dir() {
            return Err(format!("[build] assets {prefix:?}: {} is not a folder", d.display()));
        }
        walk(&d, prefix.trim_end_matches('/'), &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// An asset's URL path (`asset_files`) as a relative file path: its
/// segments, `%XX` decoded.
pub fn asset_path(url: &str) -> std::path::PathBuf {
    let decode = |s: &str| {
        let b = s.as_bytes();
        let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
        while i < b.len() {
            match (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten() {
                Some(v) => (out.push(v), i += 3),
                None => (out.push(b[i]), i += 1),
            };
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    url.split('/').filter(|s| !s.is_empty()).map(decode).collect()
}

/// A path segment as a URL spells it: what isn't unreserved, percent-encoded.
#[cfg(feature = "toml")]
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// `[build.splash]` (aio's `build.splash`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Splash {
    /// A PNG, from `aio.toml`'s folder; `…@2x.png` is drawn at half its
    /// pixel size (crisp on a 2x screen). Built into the app.
    pub image: std::path::PathBuf,
    /// Under the image; `{title}` is the app's name, `{version}` its version
    /// (the string `--version` prints); `{got}`, `{total}`, `{pct}` read
    /// `0`, `?`, `?` (aio's set).
    #[serde(default)]
    pub text: Option<String>,
    /// It stays at least this long once shown.
    #[serde(default = "Splash::default_min", alias = "min_ms", with = "ms_span")]
    pub min: Duration,
    /// No window within this long: it goes anyway.
    #[serde(default = "Splash::default_max", alias = "max_ms", with = "ms_span")]
    pub max: Duration,
    /// Behind the image, `["#light", "#dark"]`; unset: the app's own colours.
    #[serde(default)]
    pub background: Option<[String; 2]>,
    /// When it shows: every start, only while a first start downloads
    /// Electron, or never (a download then shows the plain download window).
    #[serde(default)]
    pub show: SplashShow,
    /// The line under the bar while a first start downloads Electron in the
    /// splash: `{title}`, `{version}` (the app's),
    /// `{got}` and `{total}` (MB), `{pct}`. Unset: `[build.download_window] text`.
    #[serde(default)]
    pub download_text: Option<String>,
    /// The window's size in px `[width, height]`; unset: the image's.
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// How the image fills `size` when its shape differs.
    #[serde(default)]
    pub fit: Fit,
    /// The text in a strip below the image, or over its lower part.
    #[serde(default)]
    pub text_position: TextPosition,
    #[serde(default)]
    pub align: Align,
    /// The text's and bar's gap to the window's edges, px; unset: 24 at the
    /// sides, 18 at the bottom.
    #[serde(default)]
    pub margin: Option<u32>,
    /// The window's corner radius, px.
    #[serde(default)]
    pub radius: u32,
    /// A 1 px border in this colour; unset: none.
    #[serde(default)]
    pub border: Option<String>,
    /// The text, `["#light", "#dark"]`; unset: the app's.
    #[serde(default)]
    pub text_color: Option<[String; 2]>,
    /// The download bar's fill and its track, each `["#light", "#dark"]`.
    #[serde(default)]
    pub bar: Option<[String; 2]>,
    #[serde(default)]
    pub track: Option<[String; 2]>,
    /// The text's font family (Android: `sans-serif`, `serif`, `monospace`,
    /// `sans-serif-condensed`…); unset: the system's.
    #[serde(default)]
    pub font: Option<String>,
    /// The text's size (px on the desktop, points on Android); unset: the
    /// target's (13 px, 14 pt).
    #[serde(default)]
    pub font_size: Option<u16>,
    /// The text in bold.
    #[serde(default)]
    pub bold: bool,
    /// How long it fades out; unset: the target's (100 ms on the desktop,
    /// 200 ms on Android).
    #[serde(default, alias = "fade_ms", with = "opt_ms_span", skip_serializing_if = "Option::is_none")]
    pub fade: Option<Duration>,
    /// Where it opens: centred where the app's window opens, on the primary
    /// display, or on the one under the pointer.
    #[serde(default)]
    pub position: SplashPosition,
    /// `position = "window"`: once the app's window shows, the splash moves
    /// onto where it really is.
    #[serde(default = "yes")]
    pub follow_window: bool,
    /// The text's shadow; unset: the OS's (macOS and Linux on, Windows off).
    #[serde(default)]
    pub shadow: Option<bool>,
    /// The window's drop shadow; unset: the OS's (macOS on).
    #[serde(default)]
    pub window_shadow: Option<bool>,
    /// The ✕ that cancels a first start's download.
    #[serde(default = "yes")]
    pub cancel: bool,
    /// The bar while a first start downloads Electron.
    #[serde(default = "yes")]
    pub progress: bool,
    /// The bar's thickness: `solid` 6 pt, `thin` 3 pt.
    #[serde(default)]
    pub bar_style: BarStyle,
    /// The bar's height in px; unset: `bar_style`'s.
    #[serde(default)]
    pub bar_height: Option<u32>,
    /// Under the text (inside the margins), or along the window's bottom
    /// edge, full width.
    #[serde(default)]
    pub bar_position: BarPosition,
    /// The bar's corner radius in px; unset: half its height.
    #[serde(default)]
    pub bar_radius: Option<u32>,
    /// The PNG's bytes, put in by `aio::config!()` (empty elsewhere).
    #[serde(skip)]
    pub png: &'static [u8],
}

impl Default for Splash {
    fn default() -> Self {
        Self {
            image: Default::default(),
            text: None,
            min: Self::default_min(),
            max: Self::default_max(),
            background: None,
            show: Default::default(),
            download_text: None,
            size: None,
            fit: Default::default(),
            text_position: Default::default(),
            align: Default::default(),
            margin: None,
            radius: 0,
            border: None,
            font: None,
            fade: None,
            font_size: None,
            bold: false,
            text_color: None,
            bar: None,
            track: None,
            position: Default::default(),
            follow_window: true,
            shadow: None,
            window_shadow: None,
            cancel: true,
            progress: true,
            bar_style: Default::default(),
            bar_height: None,
            bar_position: Default::default(),
            bar_radius: None,
            png: &[],
        }
    }
}

/// `[build.splash] show` (aio's `show`, and its run-time `splash.show`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum SplashShow {
    #[default]
    Always,
    FirstStart,
    Never,
}

/// `[build.splash] fit`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum Fit {
    #[default]
    Contain,
    Cover,
}

/// `[build.splash] text_position`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum TextPosition {
    #[default]
    Below,
    Over,
}

/// `[build.splash] align`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

/// `[build.splash] position`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum SplashPosition {
    #[default]
    Window,
    Primary,
    Pointer,
}

/// `[build.splash] bar_style`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum BarStyle {
    #[default]
    Solid,
    Thin,
}

/// `[build.splash] bar_position`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum BarPosition {
    #[default]
    UnderText,
    BottomEdge,
}

impl Splash {
    fn default_min() -> Duration {
        Duration::from_millis(400)
    }
    fn default_max() -> Duration {
        Duration::from_secs(15)
    }
    /// Drawn at half its pixel size (`…@2x.png`).
    pub fn retina(&self) -> bool {
        self.image.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("@2x"))
    }
}

/// Is `p` absolute on some OS (`/srv/x`, `C:\x`, `C:/x`, `\\server\share`)?
/// aio.toml is checked where the app is built, maybe for another OS; the
/// app refuses one that isn't absolute where it runs.
fn absolute_anywhere(p: &str) -> bool {
    p.starts_with('/') || p.starts_with(r"\\") || (drive(p) && matches!(p.as_bytes().get(2), Some(b'/' | b'\\')))
}

/// Does `p` start at a root or a drive on some OS (`/x`, `\\x`, `C:x`)?
fn rooted_anywhere(p: &str) -> bool {
    p.starts_with(['/', '\\']) || drive(p)
}

fn drive(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// `#rgb` or `#rrggbb`.
pub fn hex_color(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 6) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `[build] runtime`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeFrom {
    #[default]
    Shared,
    Bundled,
}

/// `[build] chromium_extras`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum Extras {
    #[default]
    Keep,
    Strip,
}

/// `[build.android]`: the app's Android identity and release key.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct AndroidBuild {
    /// Its permanent identity on Android and in Play (`com.example.notes`);
    /// unset: `aio.rt.<id>`.
    #[serde(default)]
    pub application_id: Option<String>,
    /// The release keystore (relative: the app's dir), else the key aio
    /// makes. Its password is never here (a committed file): the build reads
    /// `AIO_ANDROID_KEYSTORE_PASSWORD`; `AIO_ANDROID_KEYSTORE` overrides it.
    #[serde(default)]
    pub keystore: Option<String>,
    /// The key in it (`AIO_ANDROID_KEY_ALIAS` overrides).
    #[serde(default)]
    pub key_alias: Option<String>,
    /// Also an Android App Bundle (`.aab`) for Play.
    #[serde(default)]
    pub aab: bool,
    /// URL schemes the app opens on Android only (`solana:`), beside
    /// `[app] schemes` (every platform): each link reaches the running app
    /// (`aio::ui::links`; a `router!` goes there). Lower-case, none of the
    /// system's (`https`, `content`…).
    #[serde(default)]
    pub schemes: Vec<String>,
    /// The page may ask for the camera (`getUserMedia({ video: true })`):
    /// the APK declares it, and Android asks the user once. Off: refused.
    #[serde(default)]
    pub camera: bool,
    /// The page may ask for the microphone (`getUserMedia({ audio: true })`):
    /// the APK declares it, and Android asks the user once. Off: refused.
    #[serde(default)]
    pub microphone: bool,
    /// `aio::secrets::set_biometric` may ask for the user's fingerprint or
    /// face: the APK declares it (`USE_BIOMETRIC`). Off: refused.
    #[serde(default)]
    pub biometric: bool,
    /// Android keeps the app's screen out of screenshots, recordings, casts
    /// and the Recents picture (`FLAG_SECURE`): for what a wallet or a
    /// password app shows.
    #[serde(default)]
    pub secure_screen: bool,
    /// Light or dark whatever the phone's setting; unset: the phone's.
    #[serde(default)]
    pub color_scheme: ColorScheme,
    /// Also one APK for every CPU type (`…-android-universal.apk`), for
    /// sharing as one file; the per-CPU APKs are still made.
    #[serde(default)]
    pub universal: bool,
    /// An `android/` file that replaces a template file the template has
    /// changed since, or a `MainActivity.java` without what the template's
    /// does, fails the build instead of warning.
    #[serde(default)]
    pub strict: bool,
    /// More permissions the APK declares, by full name
    /// (`"android.permission.POST_NOTIFICATIONS"`, another app's
    /// `"com.example.vault.ACCESS"`): a `<uses-permission>` each. A
    /// dangerous one is asked at run time
    /// (`aio_shell::intent::request_permissions`).
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Other apps this one must see (Android 11's package visibility), by
    /// package name: a `<queries><package>` each, so an intent to that
    /// package finds it (`aio_shell::intent::start`).
    #[serde(default)]
    pub queries: Vec<String>,
    /// Each per-CPU APK's size budget in MB, as `[build] budget_mb` is the
    /// desktop binary's: the build fails above it. Unset: no limit; one
    /// over 10 MB is only told.
    #[serde(default, deserialize_with = "crate::budgets::mb::deserialize", skip_serializing_if = "Option::is_none")]
    pub budget_mb: Option<f64>,
}

/// `[build.android] color_scheme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "kebab-case")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

/// Schemes an OS, a browser or aio-rs own: an app taking one would take
/// every web page, file, install or mail link, or the window's own page
/// (`aio`).
const SYSTEM_SCHEMES: [&str; 28] = [
    "about",
    "aio",
    "android-app",
    "blob",
    "callto",
    "chrome",
    "chrome-extension",
    "content",
    "data",
    "devtools",
    "file",
    "ftp",
    "geo",
    "http",
    "https",
    "intent",
    "javascript",
    "mailto",
    "market",
    "news",
    "shell",
    "sms",
    "smb",
    "tel",
    "vbscript",
    "view-source",
    "ws",
    "wss",
];

/// Why `s` can't be an app's URL scheme, if it can't: RFC 3986's form in
/// lower case (Android matches schemes case-sensitively), none of the system's.
pub fn scheme_refused(s: &str) -> Option<String> {
    let form = s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c));
    if !form {
        return Some(format!(
            "{s:?} is not a URL scheme: a lower-case letter, then lower-case letters, digits, + - or ."
        ));
    }
    // Windows' own: `ms-settings:`, `ms-windows-store:`…
    (SYSTEM_SCHEMES.contains(&s) || s.starts_with("ms-"))
        .then(|| format!("{s:?} is the system's: it would take every {s}: link"))
}

/// `[build.macos]`: the app's macOS identity, and the Mac it is built on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct MacBuild {
    /// Its permanent identity on macOS (`CFBundleIdentifier`,
    /// `com.example.notes`), the `.app`'s and its window's; unset:
    /// `aio.rt.<id>`.
    #[serde(default)]
    pub bundle_id: Option<String>,
    /// The Mac a build away from one runs on, over SSH (`[ssh options]
    /// [user@]host`, as `AIO_MACOS_SSH`, which it outranks).
    #[serde(default)]
    pub host: Option<String>,
    /// The Developer ID signing identity (`Developer ID Application: …`):
    /// the `.app` is signed with hardened runtime and a timestamp; unset:
    /// ad hoc only.
    #[serde(default)]
    pub sign_identity: Option<String>,
    /// A `notarytool` keychain profile (`xcrun notarytool store-credentials
    /// <name>`): the zip is submitted and the `.app` stapled; unset: no
    /// notarization.
    #[serde(default)]
    pub notary_profile: Option<String>,
}

/// `[build.download_window]` (aio's `electron.downloadWindow`): every key
/// optional, the defaults aio's. The texts take `{title}` and `{version}`
/// (Electron's); `text` also `{got}` and `{total}` (MB), `question`
/// `{reason}`. A colour set is used in light and dark mode alike; one not
/// set is the app's own, as the OS's mode is.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct DownloadWindow {
    /// Unset: "Getting {title} ready".
    #[serde(default)]
    pub heading: Option<String>,
    /// Unset: "Downloading Electron {version} — first start only · {got} / {total} MB".
    #[serde(default)]
    pub text: Option<String>,
    /// The Retry / Quit question; unset: aio's, which names what failed
    /// (`{reason}`) and how to fix it.
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
    /// The text's colour.
    #[serde(default)]
    pub color: Option<String>,
    /// The bar's fill and its track.
    #[serde(default)]
    pub bar: Option<String>,
    #[serde(default)]
    pub track: Option<String>,
    /// The Cancel button (closing the window cancels either way).
    #[serde(default = "yes")]
    pub cancel: bool,
}

impl Default for DownloadWindow {
    fn default() -> Self {
        Self {
            heading: None,
            text: None,
            question: None,
            background: None,
            color: None,
            bar: None,
            track: None,
            cancel: true,
        }
    }
}

/// `[build.windows]`: how the one-click download installs the app.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct WindowsBuild {
    /// A Start menu entry on the first install (aio's
    /// `build.windows.shortcut`); `false`: none.
    #[serde(default = "yes")]
    pub shortcut: bool,
    /// A code-signing certificate (`.pfx`/`.p12`): the app binary and the
    /// one-click download are signed with `signtool`; its password comes
    /// from `AIO_WINDOWS_PFX_PASSWORD`. Unset: unsigned.
    #[serde(default)]
    pub sign_pfx: Option<String>,
    /// The RFC 3161 timestamp URL for `signtool /tr`; unset: no timestamp.
    #[serde(default)]
    pub timestamp: Option<String>,
}

impl Default for WindowsBuild {
    fn default() -> Self {
        Self { shortcut: true, sign_pfx: None, timestamp: None }
    }
}

impl Config {
    /// The macOS bundle id: `[build.macos] bundle_id`, else `aio.rt.<id>`.
    pub fn mac_bundle_id(&self) -> String {
        self.build.macos.bundle_id.clone().unwrap_or_else(|| format!("aio.rt.{}", self.app.id))
    }
}

/// Apple's rule for a bundle id: two or more dot-separated segments of
/// letters, digits and `-`.
pub fn bundle_id_ok(id: &str) -> bool {
    id.split('.').count() >= 2
        && id.split('.').all(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// A BCP 47 language tag's shape: `-`-separated runs of letters and digits.
pub fn lang_ok(tag: &str) -> bool {
    tag.split('-').all(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Android's rule for a package name: two or more dot-separated segments,
/// each a letter then letters, digits or `_`.
pub fn application_id_ok(id: &str) -> bool {
    id.split('.').count() >= 2
        && id.split('.').all(|s| {
            s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// The `[build] css` command, as argv.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Lit)]
pub struct Css(pub Vec<String>);

impl<'de> Deserialize<'de> for Css {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        argv(d, "[build] css", "tailwindcss -i src/app.css -o assets/style.css").map(Self)
    }
}

/// A `[dev] on_save` command, as argv.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Lit)]
pub struct OnSave(pub Vec<String>);

impl<'de> Deserialize<'de> for OnSave {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        argv(d, "[dev] on_save", "node tools/live.js").map(Self)
    }
}

/// A command as argv, from a command line split on spaces or a list; `key`
/// and an `example` name it in an error. By hand, not through
/// `toml::Value`: its deserializer would be in every app.
fn argv<'de, D: serde::Deserializer<'de>>(d: D, key: &'static str, example: &str) -> Result<Vec<String>, D::Error> {
    struct Argv(&'static str);
    impl<'de> serde::de::Visitor<'de> for Argv {
        type Value = Vec<String>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "{}: a command or an argv list", self.0)
        }
        fn visit_str<E>(self, s: &str) -> Result<Vec<String>, E> {
            Ok(s.split_whitespace().map(String::from).collect())
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Vec<String>, A::Error> {
            let mut argv = vec![];
            while let Some(s) =
                a.next_element::<String>().map_err(|e| serde::de::Error::custom(format!("{}: {e}", self.0)))?
            {
                argv.push(s);
            }
            Ok(argv)
        }
    }
    let argv = d.deserialize_any(Argv(key))?;
    if argv.is_empty() || argv.iter().any(String::is_empty) {
        return Err(serde::de::Error::custom(format!("{key}: give it a command (`{example}`) or remove it")));
    }
    Ok(argv)
}

/// `[build.islands.<name>]`: a step that makes file `out` (an island's
/// bundle) from what it `watch`es, so the file need not be committed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct IslandBuild {
    /// The command, run in the app's folder: a command line split on
    /// spaces, or argv as a list. Never through a shell.
    #[serde(deserialize_with = "island_run")]
    pub run: Vec<String>,
    /// The file it writes, from the app's folder.
    pub out: std::path::PathBuf,
    /// Files and folders it reads, from the app's folder; none: it runs
    /// before every build.
    #[serde(default)]
    pub watch: Vec<std::path::PathBuf>,
}

fn island_run<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    argv(d, "[build.islands] run", "npm run build")
}

/// One build target, labelled `name`, of kind `kind` (else `name`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Lit)]
pub struct Target {
    pub name: String,
    pub kind: Option<String>,
    /// The workspace binary it builds (with its own `aio.toml`); unset: the
    /// app. aio's `entry` names it too.
    pub bin: Option<String>,
    /// The platforms it is built for, over `[build] platforms`.
    pub platforms: Vec<String>,
    /// The name it is installed and shown under (menu, bundle, window
    /// title), over `[app] name`.
    pub title: Option<String>,
    /// Where it shows its UI, over `[app] ui`.
    pub ui: Option<Shown>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Labelled {
    name: String,
    kind: Option<String>,
    #[serde(alias = "entry")]
    bin: Option<String>,
    #[serde(default)]
    platforms: Vec<String>,
    title: Option<String>,
    ui: Option<Shown>,
}

impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Kind;
        impl<'de> serde::de::Visitor<'de> for Kind {
            type Value = Labelled;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("[build] targets: a kind or { name, kind, bin, platforms, title, ui }")
            }
            fn visit_str<E>(self, name: &str) -> Result<Labelled, E> {
                Ok(Labelled { name: name.into(), kind: None, bin: None, platforms: vec![], title: None, ui: None })
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, m: A) -> Result<Labelled, A::Error> {
                Labelled::deserialize(serde::de::value::MapAccessDeserializer::new(m))
                    .map_err(|e| serde::de::Error::custom(format!("[build] targets: {e}")))
            }
        }
        let Labelled { name, kind, bin, platforms, title, ui } = d.deserialize_any(Kind)?;
        let trim = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Ok(Self { name: name.trim().to_string(), kind: trim(kind), bin: trim(bin), platforms, title: trim(title), ui })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub app: App,
    #[serde(default)]
    pub data: Data,
    #[serde(default)]
    pub home: Home,
    #[serde(default)]
    pub history: History,
    #[serde(default)]
    pub server: Server,
    #[serde(default)]
    pub client: Client,
    #[serde(default)]
    pub accounts: Accounts,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub updates: Updates,
    #[serde(default)]
    pub build: Build,
    #[serde(default)]
    pub log: Log,
    #[serde(default)]
    pub perf: crate::perf::Budgets,
    #[serde(default)]
    pub memory: Memory,
    #[serde(default)]
    pub budgets: crate::budgets::Budgets,
    #[serde(default)]
    pub feedback: Feedback,
    #[serde(default)]
    pub ui: Ui,
    #[serde(default)]
    pub vitals: crate::vitals::Vitals,
    #[serde(default)]
    pub dev: Dev,
    #[serde(default)]
    pub window: Window,
}

/// `[dev]`: what `ax dev` does with the app.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields, default)]
pub struct Dev {
    /// Watch only these folders of the app, relative to `aio.toml`
    /// (aio's `watch: [..]`); unset: its sources and assets. `--watch`
    /// wins for one run.
    pub watch: Vec<String>,
    /// A command run (in the app's folder, never through a shell) when a
    /// file under this path is saved, instead of a build: `"web/data" =
    /// "node tools/live.js"` hands new numbers to the running app.
    pub on_save: std::collections::BTreeMap<String, OnSave>,
    /// Folders a dev build serves its page by URL prefix, read from disk at
    /// each request (`[build] assets` builds them in): `"/live" =
    /// "web/live"` answers `/live/x.json` with the file as it is now. A
    /// prefix `[build] assets` has too is served from here under `ax dev`.
    pub assets: std::collections::BTreeMap<String, std::path::PathBuf>,
}

/// `[window]`: the desktop window's size and knobs, in `aio.toml`, so an
/// app ships them without code (`aio_shell::Window::of` reads them; a
/// field set in code wins).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields, default)]
pub struct Window {
    /// The window's first size in px; unset: 1180 by 800. Later starts
    /// open where and as large as the person left it.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// The smallest size a person can drag it to; unset: none.
    pub min_width: Option<u32>,
    pub min_height: Option<u32>,
    /// Above the other windows.
    pub always_on_top: bool,
    /// Opens fullscreen.
    pub fullscreen: bool,
    /// Chromium slows a hidden page's timers and stops its frames; `false`
    /// keeps their pace (a live meter, a voice detector, a game's server
    /// in the page).
    pub background_throttling: bool,
    /// Page zoom with Ctrl (Cmd) and `+`, `-`, `0` or the wheel, remembered.
    pub zoom: bool,
    /// The default right-click menu: Cut, Copy, Paste, Select all, and a
    /// misspelt word's suggestions.
    pub context_menu: bool,
    /// Chromium switches the app ships with, by name (`"ignore-gpu-blocklist"`,
    /// `"disable-gpu-vsync"`, `"use-angle=vulkan"`): only the display, GPU
    /// and throttling ones `AIORT_ELECTRON_ARGS` may carry; another is
    /// refused and said at start.
    pub switches: Vec<String>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            width: None,
            height: None,
            min_width: None,
            min_height: None,
            always_on_top: false,
            fullscreen: false,
            background_throttling: true,
            zoom: true,
            context_menu: true,
            switches: vec![],
        }
    }
}

impl Window {
    /// Why `[window]` is refused, or `Ok` (pure).
    pub fn check(&self) -> Result<(), String> {
        let sizes = [
            ("width", self.width),
            ("height", self.height),
            ("min_width", self.min_width),
            ("min_height", self.min_height),
        ];
        if let Some((k, v)) = sizes.iter().find(|(_, v)| v.is_some_and(|v| !(1..=16384).contains(&v))) {
            return Err(format!("aio.toml: [window] {k} = {} is not a size in px (1 to 16384)", v.unwrap_or(0)));
        }
        for (min, size, k) in [(self.min_width, self.width, "width"), (self.min_height, self.height, "height")] {
            if let (Some(min), Some(size)) = (min, size)
                && min > size
            {
                return Err(format!("aio.toml: [window] min_{k} = {min} is over {k} = {size}"));
            }
        }
        let name = |s: &str| {
            let n = s.trim_start_matches("--");
            let n = n.split_once('=').map_or(n, |(n, _)| n);
            !n.is_empty()
                && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !s.contains(char::is_whitespace)
        };
        match self.switches.iter().find(|s| !name(s)) {
            Some(s) => {
                Err(format!("aio.toml: [window] switches {s:?} is not a switch's name: \"ignore-gpu-blocklist\""))
            }
            None => Ok(()),
        }
    }
}

/// `[feedback]`: problem reports, filed by the user (the `feedback` cell)
/// or by the app when it breaks. Always kept on disk first; sent on to
/// `url` too when set.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields, default)]
pub struct Feedback {
    /// Each report is also POSTed here as JSON: https only (a loopback
    /// `http://127.0.0.1` for tests).
    pub url: Option<String>,
    /// How long a POST may take before the report counts as not delivered.
    #[serde(with = "span")]
    pub timeout: Duration,
    /// Reports kept on disk, newest first.
    pub keep: usize,
    /// Report a problem by itself when the app breaks; `false`: only the
    /// user's reports.
    pub auto: bool,
    /// A report's timeline carries each call's arguments (aio's timeline
    /// payloads): a `#[redact]` method's as `[redacted]`, keys masked, each
    /// cut at 1 KB. Off by default: a report may leave the machine.
    pub args: bool,
}

impl Default for Feedback {
    fn default() -> Self {
        Self { url: None, timeout: Duration::from_secs(15), keep: crate::report::KEEP, auto: true, args: false }
    }
}

/// `[ui]`: the page's default look (aio's `ui.theme`, `ui.hue`, `neutral`, `ui.layout`, dark mode);
/// `aio::kit::theme::sheet` makes its CSS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(default, deny_unknown_fields)]
pub struct Ui {
    pub theme: Look,
    /// Light or dark: the OS's, as it changes (aio's automatic dark mode), or one fixed.
    pub scheme: Scheme,
    /// The accent's hue in degrees, instead of the one hashed from the id.
    pub hue: Option<u16>,
    /// The page's greys: tinted with the hue, or near grey (aio's `"neutral": "soft"`).
    pub neutral: Neutral,
    /// With the look, the page layout: `.container` as a centred page and the
    /// `.card`/`.row`/`.stack`/`.grid` classes. Off: only how elements look.
    pub layout: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self { theme: Look::Auto, scheme: Scheme::System, hue: None, neutral: Neutral::Tinted, layout: true }
    }
}

/// Light or dark (`[ui] scheme`, `aio::ui::page_css`'s choice).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    /// The OS's, following it as it changes (`prefers-color-scheme`).
    #[default]
    System,
    Light,
    Dark,
}

impl From<bool> for Scheme {
    /// The app's own choice: `true` dark.
    fn from(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
}

/// The page's neutrals (its page, surfaces and borders); the accent keeps the hue either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Neutral {
    /// Tinted with the hue.
    #[default]
    Tinted,
    /// Near grey: a warm or magenta hue would tint large surfaces visibly.
    Soft,
}

/// How much of aio's look a page takes. Every one but `None` keeps the
/// `--aio-*` tokens and the kit's controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Only the tokens: elements look as the browser draws them.
    Tokens,
    /// The whole look, until the app ships a stylesheet of its own (then `Tokens`).
    #[default]
    Auto,
    /// The whole look, and the app's stylesheet over it.
    Full,
    /// No aio CSS at all: the app brings every rule (the kit is bare).
    None,
}

/// `[memory]`: when this process's memory is a problem, in percent of the
/// machine's (`health`). A misspelt key is an error, never a silent default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Lit)]
#[serde(deny_unknown_fields, default)]
pub struct Memory {
    /// High at this percent...
    pub high: u8,
    /// ...and clear again below this one.
    pub clear: u8,
    /// Critical: about to swap or be killed.
    pub critical: u8,
    /// Growth said once per this many MB (or a tenth of the machine).
    pub growth_mb: u64,
    /// How often memory is sampled (and `health.json` written): 1 s to
    /// 10 s (aio's `memory.interval`).
    #[serde(with = "span")]
    pub every: Duration,
}

impl Default for Memory {
    fn default() -> Self {
        Self { high: 50, clear: 40, critical: 80, growth_mb: 256, every: Duration::from_secs(10) }
    }
}

/// A config value as the Rust expression that makes it (`#[derive(Lit)]`):
/// an app's `aio.toml` is parsed when it is built (`aio::config!()`), and its
/// binary holds the result, without TOML's parser or the config's.
pub trait Lit {
    fn lit(&self, o: &mut String);
}

macro_rules! lit_display {
    ($($t:ty),*) => {$(
        impl Lit for $t {
            fn lit(&self, o: &mut String) {
                o.push_str(&self.to_string());
            }
        }
    )*};
}
lit_display!(bool, u8, u16, u32, u64, usize);

impl Lit for f64 {
    fn lit(&self, o: &mut String) {
        o.push_str(&format!("f64::from_bits({})", self.to_bits()));
    }
}

impl Lit for String {
    fn lit(&self, o: &mut String) {
        o.push_str(&format!("::std::string::String::from({self:?})"));
    }
}

impl Lit for std::path::PathBuf {
    fn lit(&self, o: &mut String) {
        o.push_str(&format!("::std::path::PathBuf::from({:?})", self.to_string_lossy()));
    }
}

impl Lit for Duration {
    fn lit(&self, o: &mut String) {
        o.push_str(&format!("::std::time::Duration::new({}, {})", self.as_secs(), self.subsec_nanos()));
    }
}

impl Lit for &'static [u8] {
    fn lit(&self, o: &mut String) {
        o.push_str("&[]");
    }
}

impl Lit for &'static [(&'static str, &'static [u8])] {
    fn lit(&self, o: &mut String) {
        o.push_str("&[]");
    }
}

impl<T: Lit, const N: usize> Lit for [T; N] {
    fn lit(&self, o: &mut String) {
        o.push('[');
        for v in self {
            v.lit(o);
            o.push(',');
        }
        o.push(']');
    }
}

impl<T: Lit> Lit for Option<T> {
    fn lit(&self, o: &mut String) {
        match self {
            Some(v) => {
                o.push_str("::std::option::Option::Some(");
                v.lit(o);
                o.push(')');
            }
            None => o.push_str("::std::option::Option::None"),
        }
    }
}

impl<T: Lit> Lit for Vec<T> {
    fn lit(&self, o: &mut String) {
        o.push_str("::std::vec![");
        for v in self {
            v.lit(o);
            o.push(',');
        }
        o.push(']');
    }
}

impl<K: Lit, V: Lit> Lit for std::collections::BTreeMap<K, V> {
    fn lit(&self, o: &mut String) {
        o.push_str("::std::collections::BTreeMap::from([");
        for (k, v) in self {
            o.push('(');
            k.lit(o);
            o.push(',');
            v.lit(o);
            o.push_str("),");
        }
        o.push_str("])");
    }
}

/// The app's one `aio.toml` for the crate in `dir`: the nearest from `dir`
/// up. The one rule: `aio::config!()` builds this file in, and `aio
/// config`, `ax build`, `ax doctor` read the same.
pub fn find(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    dir.ancestors().map(|d| d.join("aio.toml")).find(|f| f.is_file())
}

impl Config {
    /// The app's one hue (aio's `hue ?? appId`): `[ui] hue`, else its id's
    /// (`icon::hue`). Its page, icon, splash and download window share it.
    pub fn hue(&self) -> u16 {
        self.ui.hue.unwrap_or_else(|| crate::icon::hue(&self.app.id))
    }

    /// The config as the Rust expression that makes it (paths from `aio::`).
    pub fn rust(&self) -> String {
        let mut o = String::new();
        self.lit(&mut o);
        o
    }

    /// Parse and check `aio.toml` text.
    #[cfg(feature = "toml")]
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("aio.toml: {e}")).and_then(Self::check)
    }

    /// Check a config read from `aio.toml`: what its types alone can't say.
    pub fn check(c: Self) -> Result<Self, String> {
        crate::paths::id_ok(&c.app.id).map_err(|e| format!("aio.toml: {e}"))?;
        if let Some(port_of) = &c.app.port_of {
            crate::paths::id_ok(port_of).map_err(|e| format!("aio.toml: [app] port_of: {e}"))?;
        }
        if c.app.port_of.is_none() && (Home { dir: None, moved: vec![], ..c.home.clone() }) != Home::default() {
            return Err(
                "aio.toml: [home] env, portable and dev are a ported app's rules: each needs [app] port_of".into()
            );
        }
        // A folder an author fixes is one the app finds from any working directory.
        for (k, d) in [("[home] dir", &c.home.dir), ("[log] dir", &c.log.dir)] {
            if d.as_deref().is_some_and(|d| !(d.starts_with("~/") || absolute_anywhere(d))) {
                return Err(format!(
                    "aio.toml: {k} {:?} is absolute or ~/… (\"/srv/notes\", \"C:\\\\notes\", \"~/notes\")",
                    d.as_deref().unwrap_or_default()
                ));
            }
        }
        for m in &c.home.moved {
            if !moved_from(&m.from).is_some_and(|(_, rest)| inside(rest)) {
                return Err(format!(
                    "aio.toml: [home] moved from {:?} is a folder under ~/, $HOME/ or $XDG_DATA_HOME/",
                    m.from
                ));
            }
            if let Some(f) = m.files.iter().find(|f| !inside(f)) {
                return Err(format!("aio.toml: [home] moved file {f:?} is a path in its folder (\"data/vault.db\")"));
            }
        }
        // File names: a store or a home never reaches out of its folder.
        let h = &c.home;
        let names = [
            ("[data] store", Some(&c.data.store)),
            ("[home] portable", h.portable.as_ref()),
            ("[home] dev", h.dev.as_ref()),
        ]
        .into_iter()
        .chain(c.data.retire.iter().map(|n| ("[data] retire", Some(n))));
        for (k, n) in names.filter_map(|(k, n)| Some((k, n?))) {
            if n.is_empty() || n == "." || n == ".." || n.contains(['/', '\\']) {
                return Err(format!("aio.toml: {k} {n:?} is a file name, without folders"));
            }
        }
        for p in &c.data.pragmas {
            let name = crate::db::pragma_name(p)
                .ok_or_else(|| format!("aio.toml: [data] pragmas: {p:?} is not a PRAGMA statement"))?;
            if STORE_PRAGMAS.contains(&name.as_str()) {
                let why = if name == "synchronous" { "set [data] durability" } else { "the store relies on it" };
                return Err(format!("aio.toml: [data] pragmas can't set {name}: {why}"));
            }
        }
        if c.data.backup_keep == 0 {
            return Err("aio.toml: [data] backup_keep must keep at least 1 backup".into());
        }
        if c.data.coalesce > Duration::from_secs(60) {
            return Err(format!(
                "aio.toml: [data] coalesce = {:?} holds calls over a minute: a crash would lose them all",
                span_text(c.data.coalesce)
            ));
        }
        if c.data.retire.contains(&c.data.store) {
            return Err(format!("aio.toml: [data] retire names the store {:?} itself", c.data.store));
        }
        if h.env.as_ref().is_some_and(|k| k.is_empty() || k.contains(['=', '\0'])) {
            return Err("aio.toml: [home] env is not a variable name".into());
        }
        let need = |ok: bool, what: &str| {
            if ok { Ok(()) } else { Err(format!("aio.toml: mode {:?} needs {what}", c.app.mode)) }
        };
        match c.app.mode {
            Mode::ClientServer | Mode::Server => need(c.server.listen.is_some(), "[server] listen")?,
            // A client may get its server from pairing instead (`ax pair`).
            Mode::Standalone | Mode::Cli | Mode::Client => {}
        }
        if let Some(l) = &c.server.listen
            && !l.rsplit_once(':').is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
        {
            return Err(format!(
                "aio.toml: [server] listen {l:?} is host:port, the port 0 to 65535 (\"127.0.0.1:7420\", 0: a free one)"
            ));
        }
        if c.app.ui == Shown::Browser && c.app.mode != Mode::ClientServer {
            return Err(format!(
                "aio.toml: [app] ui = \"browser\" needs mode \"client-server\" (its server serves the page), not {:?}",
                c.app.mode
            ));
        }
        if let Some(v) = &c.app.version {
            crate::version::declared(v)?;
        }
        if c.app.lang.as_deref().is_some_and(|l| !lang_ok(l)) {
            return Err("aio.toml: [app] lang is a language tag: letters, digits and '-' (\"en\", \"pt-BR\")".into());
        }
        let dw = &c.build.download_window;
        for (k, v) in [("background", &dw.background), ("color", &dw.color), ("bar", &dw.bar), ("track", &dw.track)] {
            if v.as_deref().is_some_and(|v| !hex_color(v)) {
                return Err(format!("aio.toml: [build.download_window] {k} is #rgb or #rrggbb"));
            }
        }
        if let Some(s) = &c.build.splash {
            if s.image.extension().is_none_or(|e| !e.eq_ignore_ascii_case("png"))
                || s.image.is_absolute()
                || s.image.components().any(|p| p == std::path::Component::ParentDir)
            {
                return Err(
                    "aio.toml: [build.splash] image is a .png in the app's folder (\"assets/splash.png\")".into()
                );
            }
            let pairs =
                [("background", &s.background), ("text_color", &s.text_color), ("bar", &s.bar), ("track", &s.track)];
            for (k, v) in pairs {
                if v.as_ref().is_some_and(|b| !b.iter().all(|c| hex_color(c))) {
                    return Err(format!(
                        "aio.toml: [build.splash] {k} is [\"#light\", \"#dark\"], each #rgb or #rrggbb"
                    ));
                }
            }
            if s.border.as_deref().is_some_and(|c| !hex_color(c)) {
                return Err("aio.toml: [build.splash] border is #rgb or #rrggbb".into());
            }
            if s.size.is_some_and(|[w, h]| w == 0 || h == 0 || w > 4096 || h > 4096) {
                return Err("aio.toml: [build.splash] size is [width, height], each 1 to 4096".into());
            }
            if s.bar_height.is_some_and(|h| h == 0 || h > 64) {
                return Err("aio.toml: [build.splash] bar_height is px, 1 to 64".into());
            }
            if s.min > s.max {
                return Err("aio.toml: [build.splash] min is more than max".into());
            }
            // Electron's timers take an i32 of ms and fire at once past it:
            // no splash "at least" or "at most" can be that long.
            if s.max > Duration::from_secs(3600) {
                return Err("aio.toml: [build.splash] min and max are \"1h\" or less".into());
            }
            if s.margin.is_some_and(|m| m > 512) {
                return Err("aio.toml: [build.splash] margin is px, 0 to 512".into());
            }
            if s.fade.is_some_and(|f| f > Duration::from_secs(2)) {
                return Err("aio.toml: [build.splash] fade is \"0ms\" to \"2s\"".into());
            }
        }
        if c.ui.hue.is_some_and(|h| h >= 360) {
            return Err("aio.toml: [ui] hue is degrees, 0 to 359".into());
        }
        let m = c.memory;
        if !(m.clear < m.high && m.high <= m.critical && m.critical <= 100) || m.growth_mb == 0 {
            return Err("aio.toml: [memory] needs clear < high <= critical <= 100, and growth_mb of 1 or more".into());
        }
        if !(Duration::from_secs(1)..=Duration::from_secs(10)).contains(&m.every) {
            return Err(
                "aio.toml: [memory] every must be 1s to 10s (ax health calls a health.json older than 30 s stuck)"
                    .into(),
            );
        }
        c.vitals.check()?;
        c.window.check()?;
        if let Some(f) = c.app.flags.iter().find(|f| !f.starts_with("--") || f.len() < 3 || f.contains(['=', ' '])) {
            return Err(format!("aio.toml: [app] flags {f:?} is a flag's name: \"--verbose\""));
        }
        if let Some(t) =
            c.build.targets.iter().find(|t| t.ui == Some(Shown::Browser) && c.app.mode != Mode::ClientServer)
        {
            return Err(format!(
                "aio.toml: [build] targets {}: ui = \"browser\" needs mode \"client-server\" (its server serves the page)",
                t.name
            ));
        }
        if let Some(d) = c.dev.watch.iter().find(|d| d.is_empty() || rooted_anywhere(d) || d.contains("..")) {
            return Err(format!("aio.toml: [dev] watch {d:?} is a folder inside the app (\"src/ui\")"));
        }
        if let Some(p) = c.dev.on_save.keys().find(|p| !inside(p)) {
            return Err(format!("aio.toml: [dev] on_save {p:?} is a file or folder inside the app (\"web/data\")"));
        }
        if let Some((p, _)) = c.dev.assets.iter().find(|(_, d)| !inside(&d.to_string_lossy())) {
            return Err(format!("aio.toml: [dev] assets {p:?}: a folder inside the app (\"web/live\")"));
        }
        if let Some(e) = dirs_problem(&Server { dirs: c.dev.assets.clone(), ..Server::default() }) {
            return Err(format!(
                "aio.toml: {}",
                e.replace("[server.dirs]", "[dev] assets").replace("[server]", "[dev] assets")
            ));
        }
        if c.log.keep == 0 || c.log.file_mb == 0 {
            return Err("aio.toml: [log] keep and file_mb must be at least 1".into());
        }
        if !c.accounts.on && c.accounts.sessions && (c.accounts.signup || c.accounts.require_verified) {
            return Err(
                "aio.toml: [accounts] signup and require_verified need accounts (on = true), not sessions alone".into(),
            );
        }
        if c.accounts.on || c.accounts.sessions {
            let p = c.accounts.policy();
            if !(1000..=crate::auth::MAX_TTL_MS).contains(&p.ttl_ms) {
                return Err("aio.toml: [accounts] session must be 1s to 100 years".into());
            }
            if p.max_sessions == Some(0) {
                return Err("aio.toml: [accounts] max_sessions must be at least 1".into());
            }
        }
        if c.server.open && (c.accounts.on || c.accounts.sessions) {
            return Err("aio.toml: [server] open and [accounts] both say who gets in: give one".into());
        }
        // A name no request can carry would trust nothing, silently.
        if let Some(h) = &c.server.trust_proxy
            && !(!h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)))
        {
            return Err(format!(
                "aio.toml: [server] trust_proxy {h:?} is not a header name (e.g. \"x-forwarded-for\")"
            ));
        }
        crate::security::headers(&c.server.security, &c.server.hosts, true).map_err(|e| format!("aio.toml: {e}"))?;
        if let Some(e) = dirs_problem(&c.server) {
            return Err(format!("aio.toml: {e}"));
        }
        for (name, i) in &c.build.islands {
            if let Some(p) = std::iter::once(&i.out).chain(&i.watch).find(|p| !inside(&p.to_string_lossy())) {
                return Err(format!("aio.toml: [build.islands.{name}] {p:?}: a path in the app's folder"));
            }
        }
        // `[build] assets`: the same rules, in the app's folder.
        if let Some((p, _)) = c.build.assets.iter().find(|(_, d)| d.is_absolute() || d.has_root()) {
            return Err(format!("aio.toml: [build] assets {p:?}: a folder beside aio.toml (it is built into the app)"));
        }
        if let Some(e) = dirs_problem(&Server { dirs: c.build.assets.clone(), ..Server::default() }) {
            let e = e.replace("[server.dirs]", "[build] assets").replace("[server]", "[build] assets");
            return Err(format!("aio.toml: {}", e.replace("in the files tier or an absolute one", "beside aio.toml")));
        }
        if let Some(p) =
            c.build.assets.keys().find(|p| c.server.dirs.contains_key(*p) || c.server.public_dirs.contains_key(*p))
        {
            return Err(format!("aio.toml: {p:?} is both in [build] assets and [server] dirs"));
        }
        // Half a pair would serve aio's own certificate instead, silently.
        match (&c.server.cert, &c.server.key) {
            (None, None) => {}
            (Some(cert), Some(key)) => {
                if !c.server.tls {
                    return Err("aio.toml: [server] cert and key need tls = true".into());
                }
                if let Some(p) = [cert, key].into_iter().find(|p| !p.to_str().is_some_and(absolute_anywhere)) {
                    return Err(format!(
                        "aio.toml: [server] {}: an absolute path (aio.toml is built into the app, so a relative \
                         one has no folder to be relative to)",
                        p.display()
                    ));
                }
            }
            _ => {
                return Err(
                    "aio.toml: [server] cert and key go together: give both, or neither for aio-rs's own".into()
                );
            }
        }
        // No trust on first use: updates need the keys built in.
        if let Some(url) = &c.updates.url {
            if c.updates.keys.is_empty() {
                return Err("aio.toml: [updates] url needs keys (ax keygen <app>)".into());
            }
            let local = url.starts_with("http://127.0.0.1:") || url.starts_with("http://[::1]:");
            let github = url.strip_prefix("github:").map(crate::update::github_repo);
            if github == Some(None) {
                return Err("aio.toml: [updates] url github:<owner>/<repo> names no repository".into());
            }
            let git = crate::update::git_remote(url).is_some();
            let file = url.starts_with("file:///") || url.starts_with("file://localhost/");
            if !url.starts_with("https://") && !local && !file && github.is_none() && !git {
                return Err("aio.toml: [updates] url must be https://, file:/// (a folder), github:<owner>/<repo> or \
                     a repository (git+https://, git+ssh://, git+file://)"
                    .into());
            }
            // A key no signature checks against builds an app that never takes an update.
            let bad = |k: &String| match git {
                true => crate::update::ssh_key(k).err(),
                false => crate::update::raw_key(k).err(),
            };
            if let Some(e) = c.updates.keys.iter().find_map(bad) {
                return Err(format!("aio.toml: [updates] keys: {e} (ax keygen <app> prints the app's)"));
            }
        }
        if let Some(id) = c.build.android.application_id.as_deref().filter(|id| !application_id_ok(id)) {
            return Err(format!(
                "aio.toml: [build.android] application_id {id:?} is not an Android package name: two or more \
                 dot-separated segments, each starting with a letter (com.example.notes)"
            ));
        }
        let a = &c.build.android;
        for (key, names) in [("permissions", &a.permissions), ("queries", &a.queries)] {
            if let Some(n) = names.iter().find(|n| !application_id_ok(n)) {
                return Err(format!(
                    "aio.toml: [build.android] {key}: {n:?} is not a full Android name: dot-separated segments of                      letters, digits and _, each starting with a letter (android.permission.VIBRATE, com.example.vault)"
                ));
            }
        }
        if let Some(why) = c.app.schemes.iter().find_map(|s| scheme_refused(s)) {
            return Err(format!("aio.toml: [app] schemes: {why}"));
        }
        if let Some(why) = c.build.android.schemes.iter().find_map(|s| scheme_refused(s)) {
            return Err(format!("aio.toml: [build.android] schemes: {why}"));
        }
        if let Some(id) = c.build.macos.bundle_id.as_deref().filter(|id| !bundle_id_ok(id)) {
            return Err(format!(
                "aio.toml: [build.macos] bundle_id {id:?} is not a bundle id: two or more dot-separated \
                 segments of letters, digits and - (com.example.notes). It is used as written: it is the \
                 app's permanent identity"
            ));
        }
        if c.build.macos.notary_profile.is_some() && c.build.macos.sign_identity.is_none() {
            return Err(
                "aio.toml: [build.macos] notary_profile needs sign_identity (notarization requires a Developer ID signature)"
                    .into(),
            );
        }
        if let Some(pfx) = c.build.windows.sign_pfx.as_deref().filter(|p| p.trim().is_empty()) {
            return Err(format!("aio.toml: [build.windows] sign_pfx {pfx:?} names no certificate"));
        }
        if c.build.macos.host.as_deref().is_some_and(|h| h.trim().is_empty()) {
            return Err("aio.toml: [build.macos] host names no Mac: `[ssh options] [user@]host`".into());
        }
        for ch in std::iter::once(&c.updates.channel).chain(c.updates.every_by_channel.keys()) {
            if let Some(why) = crate::update::channel_refused(ch) {
                return Err(format!("aio.toml: [updates] {why}"));
            }
        }
        if let Some(url) = &c.feedback.url
            && !url.starts_with("https://")
            && !url.starts_with("http://127.0.0.1:")
            && !url.starts_with("http://[::1]:")
        {
            return Err("aio.toml: [feedback] url must be https://".into());
        }
        if c.feedback.keep == 0 {
            return Err("aio.toml: [feedback] keep must be at least 1".into());
        }
        // Spans in whole seconds and up before they took ms: a key that
        // loops or waits on one (a backup every ms) is refused below a second.
        let second = [
            ("[history] keep", Some(c.history.keep)),
            ("[feedback] timeout", Some(c.feedback.timeout)),
            ("[data] backup_every", c.data.backup_every),
            ("[data] snapshot_every", c.data.snapshot_every),
            ("[client] retention", c.client.retention),
            ("[updates] every", c.updates.every),
        ];
        let channels = c.updates.every_by_channel.values().map(|e| ("[updates] every_by_channel", *e));
        if let Some((key, _)) =
            second.into_iter().chain(channels).find(|(_, d)| d.is_some_and(|d| d < Duration::from_secs(1)))
        {
            return Err(format!("aio.toml: {key} must be at least 1s"));
        }
        // A per-method timeout names "cell.method": a key that names no
        // method silently waits the default, so a typo is refused.
        let names_a_method = |k: &String| match k.split_once('.') {
            // A cell's id may hold a dot itself: the method is after its last part.
            Some((cell, method)) => !cell.is_empty() && !method.is_empty(),
            None => false,
        };
        if let Some(k) = c.client.timeouts.keys().find(|k| !names_a_method(k)) {
            return Err(format!("aio.toml: [client.timeouts] {k:?} is \"cell.method\" (\"notes.import\")"));
        }
        if c.history.max_events == 0 {
            return Err("aio.toml: [history] max_events must be at least 1".into());
        }
        if c.history.max_mb == 0 {
            return Err("aio.toml: [history] max_mb must be at least 1".into());
        }
        if c.updates.keep < 2 {
            return Err("aio.toml: [updates] keep must be at least 2 (the running version and the one before)".into());
        }
        if let Some(e) = c.capabilities.bad() {
            return Err(format!("aio.toml: {e}"));
        }
        if let Some(e) = spellcheck_refused(&c.app.spellcheck, &c.capabilities.network) {
            return Err(format!("aio.toml: {e}"));
        }
        Ok(c)
    }

    /// The hosts this file names outside `[capabilities] network`, each with
    /// the one use it may be reached for without an entry there (pure):
    /// `updates` (`[updates] url`; `github:`: GitHub and its download hosts),
    /// `feedback` (`[feedback] url`), `spellcheck` (`[app] spellcheck`). The
    /// app's own requests and its page's images still need the list. `ax
    /// config` shows them.
    pub fn implied_network(&self) -> Vec<(&'static str, String)> {
        use crate::capabilities::{allows, host_port};
        // An entry as `network` writes it; this machine needs none.
        let entry = |url: &str| {
            let (host, port) = host_port(url);
            (!host.is_empty() && !allows(&[], &host, port)).then(|| match port {
                Some(p) if host.contains(':') => format!("[{host}]:{p}"),
                Some(p) => format!("{host}:{p}"),
                None => host,
            })
        };
        let updates: Vec<String> = match self.updates.url.as_deref() {
            // GitHub serves a release's files from its download hosts.
            Some(u) if u.starts_with("github:") => {
                vec!["github.com".into(), "*.githubusercontent.com".into()]
            }
            Some(u) if u.starts_with("git+file://") || u.starts_with("file://") => vec![],
            Some(u) => entry(crate::update::git_remote(u).unwrap_or(u)).into_iter().collect(),
            None => vec![],
        };
        let spellcheck = match self.app.spellcheck.as_str() {
            "os" | "off" => None,
            // Google's CDN sends each fetch on to another of its hosts.
            "google" => Some("*.gvt1.com".into()),
            url => entry(url),
        };
        let mut out: Vec<(&'static str, String)> = updates.into_iter().map(|h| ("updates", h)).collect();
        out.extend(self.feedback.url.as_deref().and_then(entry).map(|h| ("feedback", h)));
        out.extend(spellcheck.map(|h| ("spellcheck", h)));
        out
    }
}

/// A span's milliseconds (`"100ms"`, `"45s"`, `"30m"`, `"12h"`, `"90d"`: a
/// whole number, then one unit), `None` if it isn't one or overflows: the
/// one parser of `aio.toml`'s spans and of `#[every]`, `#[ttl]`, `#[long]`.
pub const fn span_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let (mut i, mut n) = (0, 0u64);
    while i < b.len() && b[i].is_ascii_digit() {
        n = match n.checked_mul(10) {
            Some(t) => match t.checked_add((b[i] - b'0') as u64) {
                Some(t) => t,
                None => return None,
            },
            None => return None,
        };
        i += 1;
    }
    if i == 0 {
        return None;
    }
    let unit: u64 = match b.split_at(i).1 {
        b"ms" => 1,
        b"s" => 1000,
        b"m" => 60_000,
        b"h" => 3_600_000,
        b"d" => 86_400_000,
        _ => return None,
    };
    n.checked_mul(unit)
}

/// A span (see [`span_ms`]; spaces around it are fine).
pub fn parse_span(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let unit = s.trim_start_matches(|c: char| c.is_ascii_digit());
    span_ms(s).map(Duration::from_millis).ok_or_else(|| match ["ms", "s", "m", "h", "d"].contains(&unit) && unit != s {
        true => format!("`{s}`: too long a span"),
        false => format!("`{s}`: expected a whole number and ms, s, m, h or d (\"30s\")"),
    })
}

/// A key a guesser finds at network speed: under 16 characters, or under
/// 80 bits by the alphabet its characters imply (an upper bound: a word
/// scores as random, so one called weak is weak). Pure.
pub fn weak_token(t: &str) -> bool {
    let n = t.chars().count() as f64;
    let hex = t.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        || t.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c));
    let has = |f: fn(&char) -> bool| t.chars().any(|c| f(&c));
    let alphabet = [
        (has(char::is_ascii_lowercase), 26.0),
        (has(char::is_ascii_uppercase), 26.0),
        (has(char::is_ascii_digit), 10.0),
        (has(|c| !c.is_ascii_alphanumeric()), 33.0),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, k)| k)
    .sum::<f64>();
    let bits = if hex {
        n * 4.0
    } else if alphabet > 0.0 {
        n * f64::log2(alphabet)
    } else {
        0.0
    };
    n < 16.0 || bits < 80.0
}

/// A span as `aio.toml` spells it: the largest unit it is a whole number of.
pub fn span_text(d: Duration) -> String {
    let ms = d.as_millis();
    let (n, unit) = [(86_400_000, "d"), (3_600_000, "h"), (60_000, "m"), (1000, "s")]
        .into_iter()
        .find(|(u, _)| ms > 0 && ms.is_multiple_of(*u))
        .unwrap_or(if ms == 0 { (1000, "s") } else { (1, "ms") });
    format!("{}{unit}", ms / n)
}

/// A span, or a bare number of ms (the keys that took ms before spans).
fn span_or_ms<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    struct V;
    impl serde::de::Visitor<'_> for V {
        type Value = Duration;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a span (\"100ms\", \"30s\", \"5m\") or a number of ms")
        }
        fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Duration, E> {
            parse_span(s).map_err(E::custom)
        }
        fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<Duration, E> {
            Ok(Duration::from_millis(n))
        }
        fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<Duration, E> {
            u64::try_from(n).map(Duration::from_millis).map_err(|_| E::custom(format!("{n}: a span is never negative")))
        }
    }
    d.deserialize_any(V)
}

mod span {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<std::time::Duration, D::Error> {
        super::parse_span(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
    pub fn serialize<S: Serializer>(d: &std::time::Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::span_text(*d))
    }
}

/// A span, or a bare number of ms (a key that took ms before spans).
pub(crate) mod ms_span {
    use serde::Deserializer;
    use std::time::Duration;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        super::span_or_ms(d)
    }
    pub use super::span::serialize;
}

/// An optional [`ms_span`].
pub(crate) mod opt_ms_span {
    use serde::{Deserializer, Serializer};
    use std::time::Duration;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Duration>, D::Error> {
        super::ms_span::deserialize(d).map(Some)
    }
    pub fn serialize<S: Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => super::span::serialize(d, s),
            None => s.serialize_none(),
        }
    }
}

/// A table of [`ms_span`]s.
pub(crate) mod ms_span_map {
    use serde::{Deserialize, Deserializer};
    use std::collections::BTreeMap;
    use std::time::Duration;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Duration>, D::Error> {
        #[derive(Deserialize)]
        struct One(#[serde(with = "super::ms_span")] Duration);
        Ok(BTreeMap::<String, One>::deserialize(d)?.into_iter().map(|(k, v)| (k, v.0)).collect())
    }
    pub fn serialize<S: serde::Serializer>(m: &BTreeMap<String, Duration>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(m.iter().map(|(k, d)| (k, super::span_text(*d))))
    }
}

/// `[log] heartbeat`: a span, `"off"`, or a bare number of seconds (0: off).
mod heartbeat {
    use serde::{Deserialize, Deserializer};
    use std::time::Duration;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Secs(u64),
        Text(String),
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Duration>, D::Error> {
        let every = match Raw::deserialize(d)? {
            Raw::Secs(n) => Duration::from_secs(n),
            Raw::Text(t) if t == "off" => Duration::ZERO,
            Raw::Text(t) => super::parse_span(&t).map_err(serde::de::Error::custom)?,
        };
        Ok(Some(every).filter(|d| !d.is_zero()))
    }
    pub use super::span_or_off::serialize;
}

/// A span, or `"off"`.
mod span_or_off {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<std::time::Duration>, D::Error> {
        match String::deserialize(d)?.as_str() {
            "off" => Ok(None),
            s => super::parse_span(s).map(Some).map_err(serde::de::Error::custom),
        }
    }
    pub fn serialize<S: serde::Serializer>(d: &Option<std::time::Duration>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&d.map_or("off".into(), super::span_text))
    }
}

/// A table of spans or `"off"`.
mod spans_or_off {
    use serde::{Deserialize, Deserializer};
    use std::collections::BTreeMap;
    type Spans = BTreeMap<String, Option<std::time::Duration>>;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Spans, D::Error> {
        // Inserted one by one: collecting would sort what is sorted already.
        let mut spans = Spans::new();
        for (k, v) in BTreeMap::<String, String>::deserialize(d)? {
            let span = match v.as_str() {
                "off" => None,
                s => Some(super::parse_span(s).map_err(|e| serde::de::Error::custom(format!("{k}: {e}")))?),
            };
            spans.insert(k, span);
        }
        Ok(spans)
    }
    pub fn serialize<S: serde::Serializer>(m: &Spans, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(m.iter().map(|(k, d)| (k, d.map_or("off".into(), super::span_text))))
    }
}
