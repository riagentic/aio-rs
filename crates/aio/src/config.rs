//! `aio.toml`: an app's one config file. Every key has a visible default;
//! an unknown key is an error (a typo never silently does nothing).
//! Secrets (the sync token) never live here: see `token`.
//!
//! Its types and checks are `aio-config`'s, shared with [`crate::config!`],
//! which parses the file as the app builds; what only a running app needs
//! (where it listens, its token) is here.
pub use aio_config::config::*;

/// The app's config, `aio.toml` parsed and checked as the app builds (a
/// mistake is a compile error at this call): `let cfg = aio::config!();`,
/// the nearest `aio.toml` from the crate's folder up (the file `aio
/// config`, `ax build` and `ax doctor` read too). `aio::config!("x.toml")`
/// names another, from the crate's folder (tests, fixtures). The app holds
/// no TOML parser and reads no config at run time: what varies per launch
/// is a typed flag or variable (`--home`, `--profile`, `--instance`,
/// `--port`, `--host`, `--expose`, `--channel`, `AIORT_DATA`, `AIORT_TOKEN`,
/// `AIORT_PORT`, `AIORT_UPDATE_CHANNEL`), each said in the boot report with who set it.
#[macro_export]
macro_rules! config {
    ($($file:literal)?) => {{
        use $crate as aio;
        $crate::__config_lit!($($file)?)
    }};
}

/// An older launcher's `build.rs` (`aio::config::build("../aio.toml")`):
/// it still builds, but does nothing now that [`crate::config!`] reads the
/// file itself, and says how to move on.
#[deprecated(
    note = "aio::config!() reads aio.toml itself: delete this build.rs and the [build-dependencies] aio-rs (`ax lint --fix` does both)"
)]
pub fn build(path: &str) {
    println!("cargo::rerun-if-changed={path}");
    println!(
        "cargo::warning=build.rs: aio::config::build is no longer needed (aio::config!() reads {path} itself); \
         run `ax lint --fix`: it deletes this build.rs and the aio-rs build-dependency (one host build of aio less)"
    );
}

/// Where a server listens, decided once (aio's `--port`/`--host`/`--expose`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listen {
    /// `host:port` (port 0: a free one).
    pub addr: String,
    /// Open beyond this machine.
    pub exposed: bool,
    /// Over TLS: `[server] tls`, or a launch that exposes it.
    pub tls: bool,
    /// Who decided, for the boot report.
    pub from: &'static str,
}

/// Where `s` listens for launch `ask` (pure): `--port` and `--host` over
/// `[server] listen` (else `127.0.0.1:0`); `--expose` is `0.0.0.0`. A
/// launch that opens the app to the network (`--expose`, a host not on
/// loopback) turns TLS on: the key never crosses a LAN in the clear.
pub fn listen(s: &Server, ask: &crate::paths::Ask, env: crate::paths::Env) -> Result<Listen, String> {
    let base = s.listen.as_deref().unwrap_or("127.0.0.1:0");
    let (host, port) =
        base.rsplit_once(':').ok_or_else(|| format!("[server] listen {base:?}: host:port (127.0.0.1:8080)"))?;
    // `AIORT_PORT`: the variable form of `--port` (aio's `AIO_PORT`); the flag wins.
    let by_env = env("AIORT_PORT").and_then(|v| v.into_os_string().into_string().ok()).filter(|v| !v.is_empty());
    let (asked_port, port_from) = match (&ask.port, by_env) {
        (Some(p), _) => (Some(p.clone()), "--port"),
        (None, Some(p)) => (Some(p), "AIORT_PORT"),
        (None, None) => (None, ""),
    };
    if let Some(p) = &asked_port
        && p.parse::<u16>().is_err()
    {
        return Err(format!("{port_from} {p}: a port number, 0 to 65535 (0: a free one)"));
    }
    if ask.expose && ask.host.is_some() {
        return Err("--expose and --host both say where to listen: give one".into());
    }
    if ask.tls_cert.is_some() != ask.tls_key.is_some() {
        return Err("--tls-cert and --tls-key go together: pass both (the chain and its key, PEM files)".into());
    }
    if ask.no_tls && ask.tls_cert.is_some() {
        return Err("--no-tls and --tls-cert both say how to serve: give one".into());
    }
    let host = match (&ask.host, ask.expose) {
        (Some(h), _) => h.trim_matches(['[', ']']).to_string(),
        (None, true) => "0.0.0.0".into(),
        (None, false) => host.trim_matches(['[', ']']).to_string(),
    };
    let ip = host.parse::<std::net::IpAddr>().ok();
    let exposed = ip.is_none_or(|ip| !ip.is_loopback()) && host != "localhost";
    let asked = ask.expose || ask.host.is_some();
    let from = match () {
        _ if ask.expose => "--expose",
        _ if ask.host.is_some() => "--host",
        _ if asked_port.is_some() => port_from,
        _ if s.listen.is_some() => "[server] listen",
        _ => "default",
    };
    let port = asked_port.as_deref().unwrap_or(port);
    let addr = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    Ok(Listen { addr, exposed, tls: !ask.no_tls && (s.tls || (asked && exposed) || ask.tls_cert.is_some()), from })
}

/// What to say of `l` at boot: how open it is, and a warning when the
/// network reaches it in the clear.
pub fn listen_says(l: &Listen, id: &str) -> String {
    match (l.exposed, l.tls) {
        (false, _) => format!("{id} listens on {} (this machine only; {})", l.addr, l.from),
        (true, true) => format!("{id} is open to the network on {} over TLS, behind its key ({})", l.addr, l.from),
        (true, false) => format!(
            "security: {id} is open to the network on {} over plain HTTP ({}): its key and state cross the network \
             in the clear. Set [server] tls = true, or serve it behind a TLS proxy (trust_proxy)",
            l.addr, l.from
        ),
    }
}

/// Who gets into a served app, for its boot's share line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// The app's key (`data/sync.token`, or `AIORT_TOKEN`).
    Key,
    /// Users known by token (`Http::users`).
    Users,
    /// Sessions the app issues (`[accounts] sessions`).
    Sessions,
    /// Accounts (`[accounts] on`).
    Accounts,
    /// `[server] open`.
    Open,
}

/// This machine's LAN IPv4, where a wildcard bind is reached: the address
/// the OS would route a packet off this machine from (none is sent).
pub fn lan_ipv4() -> Option<std::net::Ipv4Addr> {
    let s = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1 (RFC 5737): a UDP connect only picks the route.
    s.connect((std::net::Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// The share lines of an exposed boot (aio's `share:` and key-file lines;
/// pure): the address another device opens (a wildcard bind as `lan`, else
/// said to substitute it) and what it must show. The key itself is never
/// printed (logs mask it anyway): its file is named, and with `pairing`,
/// `ax pair` for a code.
pub fn share_says(
    l: &Listen,
    lan: Option<std::net::Ipv4Addr>,
    gate: Gate,
    key_file: &std::path::Path,
    pairing: bool,
) -> Vec<String> {
    let (host, port) = l.addr.rsplit_once(':').unwrap_or((l.addr.as_str(), "0"));
    let wildcard = matches!(host, "0.0.0.0" | "[::]");
    let (host, note) = match (wildcard, lan) {
        (true, Some(ip)) => (ip.to_string(), ""),
        (true, None) => (host.to_string(), " (substitute this machine's LAN address)"),
        (false, _) => (host.to_string(), ""),
    };
    let url = format!("{}://{host}:{port}/", if l.tls { "https" } else { "http" });
    let who = match gate {
        Gate::Key => format!(
            "with the app's key, sent as Authorization: Bearer (or once as ?token=, which sets a cookie); key file: {} (owner-only, or AIORT_TOKEN); a link carrying it: `ax profile <app> --link`",
            key_file.display()
        ),
        Gate::Users => "each user with their own token (Authorization: Bearer, or ?token=)".into(),
        Gate::Sessions => "with a session the app issued (Authorization: Bearer, or ?token=)".into(),
        Gate::Accounts => "users sign in there (POST /__aio/auth/login)".into(),
        Gate::Open => "OPEN: anyone who reaches it, with no key".into(),
    };
    let mut out = vec![format!("share: {url}{note} — {who}")];
    if pairing && gate == Gate::Key {
        out.push("pair a device: `ax pair <app>` makes a code it enters once".into());
    }
    out
}

/// The boot line about the OS firewall on an exposed app (aio's
/// `firewall:`; pure): Windows and macOS may ask the person at the screen
/// whether the app may be reached, and an unanswered question leaves it
/// healthy here and unreachable elsewhere. aio-rs opens no rule. Linux
/// asks nothing: no line.
pub fn firewall_says(os: &str, exposed: bool) -> Option<&'static str> {
    match (os, exposed) {
        ("windows", true) => Some(
            "firewall: Windows may ask whether this program can be reached from your networks — allow it. \
             Dismissed or denied (or with nobody at the screen), a block rule is kept: the app works on this \
             machine and looks unreachable from every other one. Fix it under \"Allow an app through Windows Firewall\"",
        ),
        ("macos", true) => Some(
            "firewall: if the macOS firewall is on, it asks whether to accept incoming connections — allow it. \
             Denied or dismissed, the app works on this Mac and looks unreachable from every other machine. Fix \
             it under System Settings → Network → Firewall → Options",
        ),
        _ => None,
    }
}

/// What boot and `ax doctor` say of an app served with `[server] open`.
pub fn open_says(id: &str) -> String {
    format!(
        "security: {id} is OPEN ([server] open = true): anyone who can reach its port reads its state and calls \
         its methods, with no key. If that is not meant, delete `open` (the key is then required)"
    )
}

/// The sync token: `AIORT_TOKEN`, else `data/sync.token` (made once, random,
/// mode 0600). Never in `aio.toml`, never logged. One set by hand that a
/// guesser could find ([`weak_token`]) is said, by where it came from.
pub fn token(data: &std::path::Path) -> std::io::Result<String> {
    let warn = |t: String, from: &str| {
        if weak_token(&t) {
            eprintln!(
                "WARN  [aio] security: the app key in {from} is weak (under 16 characters or 80 bits): a guesser can find \
                 it at network speed. Delete it for a random one, or set a long random key"
            );
        }
        t
    };
    if let Some(t) = env_token() {
        return Ok(warn(t, "AIORT_TOKEN"));
    }
    let p = data.join("sync.token");
    match token_file(&p)? {
        Some(t) if !t.is_empty() => return Ok(warn(t, "data/sync.token")),
        // Empty (a write cut short, a file blanked): no key, and `?token=`
        // would show this one. A new one in its place.
        Some(_) => {
            eprintln!("WARN  [aio] security: data/sync.token was empty: a new random key is made in its place");
            match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        None => {}
    }
    let t = format!("{}{}", crate::uuid_v4().simple(), crate::uuid_v4().simple());
    match crate::paths::write_private(&p, t.as_bytes()) {
        Ok(()) => Ok(t),
        // Another process made it first: its key is the key.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match token_file(&p)? {
            Some(t) if !t.is_empty() => Ok(warn(t, "data/sync.token")),
            _ => Err(e),
        },
        Err(e) => Err(e),
    }
}

/// The key [`token`] gives, read only: `None` while there is none (no
/// `AIORT_TOKEN`, no `data/sync.token` or an empty one). For a program
/// that reads another process's key (an admin command): it never makes one.
pub fn token_if_any(data: &std::path::Path) -> std::io::Result<Option<String>> {
    match env_token() {
        Some(t) => Ok(Some(t)),
        None => Ok(token_file(&data.join("sync.token"))?.filter(|t| !t.is_empty())),
    }
}

fn env_token() -> Option<String> {
    std::env::var("AIORT_TOKEN").ok().filter(|t| !t.is_empty())
}

/// The key file's text, trimmed (`None`: there is none).
fn token_file(p: &std::path::Path) -> std::io::Result<Option<String>> {
    match std::fs::read(p) {
        Ok(b) => String::from_utf8(b).map(|t| Some(t.trim().to_string())).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{} isn't text: write the key in it, or delete it for a new random key", p.display()),
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(std::io::Error::new(e.kind(), format!("{}: {e}", p.display()))),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_effective_config_reads_back_the_same() {
        let c = Config::parse("[app]\nid = \"todo\"\n[history]\nkeep = \"36h\"\n[updates]\nevery = \"off\"").unwrap();
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!((v["history"]["keep"].as_str(), v["updates"]["every"].as_str()), (Some("36h"), Some("off")));
        assert_eq!(v["accounts"]["session"], "30d");
        assert_eq!(serde_json::from_value::<Config>(v).unwrap(), c);
        assert_eq!([span_text(Duration::from_secs(90)), span_text(Duration::ZERO)], ["90s", "0s"]);
    }

    #[test]
    fn a_key_a_guesser_finds_is_weak() {
        for weak in ["", "secret", "password1234567", "0123456789abcdef", "aaaaaaaaaaaaaaaa"] {
            assert!(weak_token(weak), "{weak}");
        }
        for strong in ["0123456789abcdef0123", "Zx9-qL2!mN7#pR4$", "4f9c2e7a1b3d5f608e2c4a6b8d0f1e3a"] {
            assert!(!weak_token(strong), "{strong}");
        }
        assert!(!weak_token(&format!("{}{}", crate::uuid_v4().simple(), crate::uuid_v4().simple())));
    }

    #[test]
    fn updates_need_https_and_built_in_keys() {
        let c = |u: &str| {
            Config::parse(&format!("[app]\nid = \"todo\"\n[capabilities]\nnetwork = [\"*\"]\n[updates]\n{u}"))
        };
        assert_eq!(c("").unwrap().updates, Updates::default());
        assert!(c("url = \"https://x.example/todo\"").unwrap_err().contains("needs keys"));
        // A key no release can be checked with builds an app that never updates: refused at the build.
        let e = c("url = \"https://x.example/todo\"\nkeys = [\"ed25519:k\"]").unwrap_err();
        assert!(e.contains("[updates] keys") && e.contains("ax keygen"), "{e}");
        let k = "ed25519:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        assert!(c(&format!("url = \"http://x.example/todo\"\nkeys = [\"{k}\"]")).unwrap_err().contains("https"));
        let ok = c(&format!("url = \"https://x.example/todo\"\nkeys = [\"{k}\"]\nchannel = \"beta\"\nevery = \"1h\""))
            .unwrap();
        assert_eq!((ok.updates.channel.as_str(), ok.updates.every), ("beta", Some(Duration::from_secs(3600))));
        let d = c("").unwrap().updates;
        assert_eq!((d.auto, d.prerelease, d.keep, d.every), (true, None, 3, Some(Duration::from_secs(6 * 3600))));
        let keys = format!("keys = [\"{k}\"]");
        let u = c(&format!(
            "url = \"github:some_one/app.rs\"\n{keys}\nevery = \"off\"\nauto = false\nprerelease = true\nkeep = 5"
        ))
        .unwrap()
        .updates;
        assert_eq!((u.every, u.auto, u.prerelease, u.keep), (None, false, Some(true), 5));
        assert!(c(&format!("url = \"github:nobody\"\n{keys}")).unwrap_err().contains("names no repository"));
        assert!(c(&format!("url = \"github:a/..\"\n{keys}")).unwrap_err().contains("names no repository"));
        // A repository: its keys must be ones git can check signatures with.
        let (_, key) = crate::update::keygen().unwrap();
        let git = c(&format!("url = \"git+ssh://git@git.example/me/todo\"\nkeys = [\"{key}\"]\nchannel = \"main\""));
        assert_eq!(git.unwrap().updates.channel, "main");
        assert!(c("url = \"git+https://git.example/todo\"\nkeys = [\"ed25519:k\"]").unwrap_err().contains("keys: key"));
        assert!(c(&format!("url = \"git+http://git.example/todo\"\n{keys}")).unwrap_err().contains("git+https://"));
        let only = |net: &str, url: &str| {
            Config::parse(&format!(
                "[app]\nid = \"todo\"\n[capabilities]\nnetwork = [{net}]\n[updates]\nurl = \"{url}\"\nkeys = [\"{key}\"]"
            ))
        };
        let e = only("", "git+https://git.example/me/todo.git").unwrap_err();
        assert!(e.contains("reaches git.example: add \"git.example\""), "{e}");
        assert!(only("\"git.example\"", "git+ssh://git@git.example:2222/me/todo").is_ok());
        assert!(only("", "git+file:///srv/todo.git").is_ok(), "a folder on this machine reaches no host");
        assert!(only("", "file:///mnt/releases/todo").is_ok(), "a folder: a share, a USB stick");
        assert!(only("", "file:releases").unwrap_err().contains("file:///"), "a relative path is refused");
        assert!(c("keep = 1").unwrap_err().contains("at least 2"));
        assert!(c("every = \"never\"").is_err());
        let u = c("every = \"6h\"\nevery_by_channel = { dev = \"1m\", nightly = \"off\" }").unwrap().updates;
        assert_eq!(u.every_on("dev"), Some(Duration::from_secs(60)));
        assert_eq!((u.every_on("nightly"), u.every_on("stable")), (None, Some(Duration::from_secs(6 * 3600))));
        assert!(c("every_by_channel = { dev = \"soon\" }").is_err());
        // dev and test look often unless told otherwise; off stays off.
        let m = |n| Some(Duration::from_secs(n));
        assert_eq!((d.every_on("dev"), d.every_on("test"), d.every_on("stable")), (m(60), m(300), m(6 * 3600)));
        assert_eq!(c("every = \"30s\"").unwrap().updates.every_on("dev"), m(30));
        assert_eq!(c("every = \"off\"").unwrap().updates.every_on("dev"), None);
        assert_eq!(c("every_by_channel = { test = \"1h\" }").unwrap().updates.every_on("test"), m(3600));
        assert!(c("channel = \"../x\"").unwrap_err().contains("not a channel name"));
    }

    #[test]
    fn log_level_and_perf_budgets_are_config() {
        let c = Config::parse("[app]\nid = \"t\"").unwrap();
        assert_eq!((c.log.level, c.perf.clone()), (crate::log::Level::Info, crate::perf::Budgets::default()));
        let c = Config::parse(
            "[app]\nid = \"t\"\n[log]\nlevel = \"debug\"\n[perf]\nmethod = 50\n[perf.methods]\n\"t.import\" = 5000",
        )
        .unwrap();
        assert_eq!(c.log, Log { level: crate::log::Level::Debug, ..Log::default() });
        assert_eq!(c.perf.method("t.import"), Duration::from_secs(5));
        let c = Config::parse("[app]\nid = \"t\"\n[budgets]\nstate = \"1MB\"\nbroadcast_rate = \"20/s\"").unwrap();
        assert_eq!((c.budgets.state, c.budgets.broadcast_rate, c.budgets.payload), (Some(1 << 20), Some(20.0), None));
        assert!(Config::parse("[app]\nid = \"t\"\n[budgets]\nstate = \"1 XB\"").unwrap_err().contains("is not a size"));
        let c =
            Config::parse("[app]\nid = \"t\"\n[log]\nkeep = 2\nfile_mb = 1\nheartbeat = 0\nsuppress = [\"t.tick\"]")
                .unwrap();
        assert_eq!((c.log.keep, c.log.file_mb, c.log.heartbeat, c.log.suppress), (2, 1, None, vec!["t.tick".into()]));
        assert!(Config::parse("[app]\nid = \"t\"\n[log]\nkeep = 0").unwrap_err().contains("at least 1"));
        assert!(Config::parse("[app]\nid = \"t\"\n[log]\nfile_mb = 0").is_err());
        let c = Config::parse("[app]\nid = \"t\"\n[memory]\nhigh = 70\nclear = 60").unwrap();
        assert_eq!(c.memory, Memory { high: 70, clear: 60, ..Memory::default() });
        assert!(Config::parse("[app]\nid = \"t\"\n[memory]\nhihg = 70").is_err(), "a typo is an error");
        let f = |t: &str| {
            Config::parse(&format!("[app]\nid = \"t\"\n[capabilities]\nnetwork = [\"r.example\"]\n[feedback]\n{t}"))
                .map(|c| c.feedback)
        };
        assert_eq!(f("").unwrap(), Feedback::default());
        let set = f("url = \"https://r.example/in\"\ntimeout = \"5s\"\nkeep = 7\nauto = false\nargs = true").unwrap();
        assert_eq!(
            set,
            Feedback {
                url: Some("https://r.example/in".into()),
                timeout: Duration::from_secs(5),
                keep: 7,
                auto: false,
                args: true
            }
        );
        assert!(f("url = \"http://r.example/in\"").unwrap_err().contains("https"), "never in the clear");
        assert!(f("url = \"http://127.0.0.1:9/in\"").is_ok(), "a test's own loopback");
        assert!(f("keep = 0").unwrap_err().contains("at least 1"));
        assert!(f("kep = 3").is_err(), "a typo is an error");
        assert!(Config::parse("[app]\nid = \"t\"\n[memory]\nhigh = 90").unwrap_err().contains("high <= critical"));
        assert!(Config::parse("[app]\nid = \"t\"\n[memory]\nclear = 50").is_err(), "clear below high");
        assert!(Config::parse("[app]\nid = \"t\"\n[log]\nlevle = \"debug\"").is_err());
        assert!(Config::parse("[app]\nid = \"t\"\n[perf]\nreduce = 5").is_err());
    }

    #[test]
    fn the_look_its_hue_and_layout_are_config() {
        let c = Config::parse("[app]\nid = \"t\"").unwrap();
        assert_eq!(
            c.ui,
            Ui { theme: Look::Auto, scheme: Scheme::System, hue: None, neutral: Neutral::Tinted, layout: true }
        );
        let c = Config::parse(
            "[app]\nid = \"t\"\n[ui]\ntheme = \"full\"\nscheme = \"dark\"\nhue = 210\nneutral = \"soft\"\nlayout = false",
        )
        .unwrap();
        assert_eq!(
            c.ui,
            Ui { theme: Look::Full, scheme: Scheme::Dark, hue: Some(210), neutral: Neutral::Soft, layout: false }
        );
        assert!(Config::parse("[app]\nid = \"t\"\n[ui]\nscheme = \"auto\"").is_err());
        assert!(Config::parse("[app]\nid = \"t\"\n[ui]\nneutral = \"grey\"").is_err());
        for t in ["tokens", "none"] {
            assert!(Config::parse(&format!("[app]\nid = \"t\"\n[ui]\ntheme = \"{t}\"")).is_ok());
        }
        assert!(Config::parse("[app]\nid = \"t\"\n[ui]\ntheme = \"base\"").is_err());
        assert!(Config::parse("[app]\nid = \"t\"\n[ui]\nhue = 360").unwrap_err().contains("0 to 359"));
        assert!(Config::parse("[app]\nid = \"t\"\n[ui]\nheu = 3").is_err(), "a typo is an error");
    }

    #[test]
    fn the_pages_language_and_direction_are_config_never_guessed() {
        let c = Config::parse("[app]\nid = \"t\"").unwrap();
        assert_eq!((c.app.lang, c.app.dir), (None, Dir::Ltr));
        let c = Config::parse("[app]\nid = \"t\"\nlang = \"ar\"").unwrap();
        assert_eq!((c.app.lang.as_deref(), c.app.dir), (Some("ar"), Dir::Ltr), "ar alone is not rtl");
        for (d, want) in [("rtl", Dir::Rtl), ("auto", Dir::Auto), ("ltr", Dir::Ltr)] {
            assert_eq!(Config::parse(&format!("[app]\nid = \"t\"\ndir = \"{d}\"")).unwrap().app.dir, want);
        }
        assert!(Config::parse("[app]\nid = \"t\"\ndir = \"down\"").is_err());
        for bad in ["", " ", "en US", "x><script>", "pt-"] {
            let e = Config::parse(&format!("[app]\nid = \"t\"\nlang = \"{bad}\"")).unwrap_err();
            assert!(e.contains("[app] lang"), "{bad:?}: {e}");
        }
        assert!(Config::parse("[app]\nid = \"t\"\nlang = \"pt-BR\"").is_ok());
    }

    #[test]
    fn spellcheck_fetches_nothing_unless_the_app_names_where_and_reaches_it() {
        let app = |v: &str, net: &str| {
            Config::parse(&format!("[app]\nid = \"t\"\nspellcheck = \"{v}\"\n[capabilities]\nnetwork = {net}"))
        };
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().app.spellcheck, "os", "private by default");
        for v in ["os", "off"] {
            assert_eq!(app(v, "[]").unwrap().app.spellcheck, v);
        }
        let e = app("google", "[]").unwrap_err();
        assert_eq!(
            e,
            "aio.toml: [app] spellcheck \"google\" reaches redirector.gvt1.com: add \"*.gvt1.com\" to [capabilities] network"
        );
        assert!(app("google", "[\"redirector.gvt1.com\"]").is_err(), "it redirects to another host");
        assert!(app("google", "[\"*.gvt1.com\"]").is_ok());
        assert!(app("google", "[\"*\"]").is_ok());
        let own = "https://dl.example.org/dictionaries/";
        let e = app(own, "[]").unwrap_err();
        assert!(e.ends_with("reaches dl.example.org: add \"dl.example.org\" to [capabilities] network"), "{e}");
        assert!(app(own, "[\"dl.example.org\"]").is_ok());
        assert!(app("http://127.0.0.1:8080/d/", "[]").is_ok(), "this machine, for tests");
        for bad in
            ["", "on", "Google", "https://dl.example.org/d", "http://dl.example.org/d/", "file:///d/", "https:///"]
        {
            let e = app(bad, "[\"*\"]").unwrap_err();
            assert!(
                e.contains("is \"os\" (nothing fetched), \"off\", \"google\" or the https:// folder"),
                "{bad:?}: {e}"
            );
        }
    }

    /// `[app] version` is read as aio.toml is: `ax config`, `ax dev` and
    /// `ax test` refuse what `ax build` would, not only the build.
    #[test]
    fn an_app_version_that_isnt_one_is_refused_as_the_file_is_read() {
        let app = |v: &str| Config::parse(&format!("[app]\nid = \"t\"\nversion = \"{v}\""));
        let e = app("banana").unwrap_err();
        assert!(e.starts_with("aio.toml: [app] version \"banana\": an app's version is \"major.minor\""), "{e}");
        assert!(app("1.2.3.4").is_err() && app("1.2-gamma").is_err());
        assert!(app("1.2").is_ok() && app("1.2.3-rc").is_ok());
    }

    /// The one rule `ax dev`, `ax start`, `ax build --smoke` and the updater follow.
    #[test]
    fn only_a_server_and_a_cli_have_no_window() {
        let shown = [Mode::Standalone, Mode::Client, Mode::ClientServer, Mode::Server, Mode::Cli].map(Mode::has_window);
        assert_eq!(shown, [true, true, true, false, false]);
    }

    #[test]
    fn defaults_are_standalone_and_90_days() {
        let c = Config::parse("[app]\nid = \"todo\"").unwrap();
        assert_eq!((c.app.mode, c.history.keep), (Mode::Standalone, Duration::from_secs(90 * 86_400)));
    }

    #[test]
    fn modes_need_their_addresses() {
        let c = Config::parse("[app]\nid = \"t\"\nmode = \"client-server\"\n[server]\nlisten = \"0.0.0.0:7420\"\ndiscover = true\n[history]\nkeep = \"12h\"").unwrap();
        assert_eq!((c.app.mode, c.history.keep), (Mode::ClientServer, Duration::from_secs(12 * 3600)));
        assert_eq!((c.server.discover, c.server.pairing), (true, false));
        let c = Config::parse("[app]\nid = \"t\"\n[data]\ndurability = \"full\"").unwrap();
        assert_eq!(c.data.durability, Durability::Full);
        assert!(Config::parse("[app]\nid = \"t\"\n[data]\ndurability = \"max\"").is_err());
        assert!(Config::parse("[app]\nid = \"t\"\nmode = \"server\"").unwrap_err().contains("[server] listen"));
        // An address no socket takes fails the build, not the boot (or a bind with the OS's words).
        let at = |l: &str| Config::parse(&format!("[app]\nid = \"t\"\nmode = \"server\"\n[server]\nlisten = \"{l}\""));
        for ok in ["127.0.0.1:7420", "0.0.0.0:0", "[::1]:8443", "localhost:65535"] {
            assert!(at(ok).is_ok(), "{ok}");
        }
        for bad in ["nonsense", "127.0.0.1:99999", "127.0.0.1:", ":7420", "127.0.0.1:http", ""] {
            assert!(at(bad).unwrap_err().contains("[server] listen"), "{bad}");
        }
    }

    #[test]
    fn a_browser_ui_is_a_served_apps() {
        let at = "\n[server]\nlisten = \"127.0.0.1:7420\"";
        let c = Config::parse(&format!("[app]\nid = \"t\"\nmode = \"client-server\"\nui = \"browser\"{at}")).unwrap();
        assert_eq!(c.app.ui, Shown::Browser);
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().app.ui, Shown::Window, "the default");
        let e = Config::parse(&format!("[app]\nid = \"t\"\nmode = \"server\"\nui = \"browser\"{at}")).unwrap_err();
        assert!(e.contains("needs mode \"client-server\""), "{e}");
        assert!(Config::parse("[app]\nid = \"t\"\nui = \"tab\"").is_err());
    }

    #[test]
    fn store_pragmas_are_the_apps_but_never_the_stores_own() {
        let toml = |p: &str| Config::parse(&format!("[app]\nid = \"t\"\n[data]\npragmas = [{p}]"));
        assert_eq!(toml("\"PRAGMA cache_size = -16000\"").unwrap().data.pragmas, ["PRAGMA cache_size = -16000"]);
        assert!(toml("\"PRAGMA main.Synchronous = OFF\"").unwrap_err().contains("set [data] durability"));
        for own in ["journal_mode = DELETE", "user_version = 9"] {
            let e = toml(&format!("\"PRAGMA {own}\"")).unwrap_err();
            assert!(e.contains("the store relies on it"), "{e}");
        }
        assert!(toml("\"DROP TABLE log\"").unwrap_err().contains("is not a PRAGMA statement"));
    }

    #[test]
    fn a_store_name_and_a_ported_apps_home_rules() {
        assert_eq!(
            (Config::parse("[app]\nid = \"t\"").unwrap().data.store, Data::default().store),
            ("state.db".into(), "state.db".into())
        );
        let c = Config::parse(
            "[app]\nid = \"t\"\nport_of = \"purse\"\n[data]\nstore = \"vault.db\"\nretire = [\"state.db\"]\n[home]\nenv = \"PURSE_HOME\"\nportable = \"purse-data\"\ndev = \".purse-dev\"",
        )
        .unwrap();
        assert_eq!((c.data.store.as_str(), &c.data.retire[..]), ("vault.db", &["state.db".to_string()][..]));
        assert_eq!(c.home.env.as_deref(), Some("PURSE_HOME"));
        let bad = |extra: &str| Config::parse(&format!("[app]\nid = \"t\"\nport_of = \"r\"\n{extra}")).unwrap_err();
        for (extra, why) in [
            ("[data]\nstore = \"../x.db\"", "a file name"),
            ("[data]\nstore = \"\"", "a file name"),
            ("[data]\nretire = [\"a/b\"]", "a file name"),
            ("[home]\ndev = \"/abs\"", "a file name"),
            ("[home]\nportable = \"..\"", "a file name"),
            ("[data]\nretire = [\"state.db\"]", "the store"),
            ("[home]\nenv = \"\"", "variable name"),
            ("[home]\nhome = \"x\"", "unknown field"),
            ("[home]\ndir = \"data\"", "absolute or ~/"),
            ("[log]\ndir = \"./logs\"", "absolute or ~/"),
        ] {
            assert!(bad(extra).contains(why), "{extra}: {}", bad(extra));
        }
        assert!(Config::parse("[app]\nid = \"t\"\n[home]\nenv = \"X\"").unwrap_err().contains("needs [app] port_of"));
        // Any app's: a fixed home (aio's appDir), a log folder, one home only.
        let c =
            Config::parse("[app]\nid = \"t\"\nprofiles = false\n[home]\ndir = \"/srv/t\"\n[log]\ndir = \"~/logs/t\"")
                .unwrap();
        assert_eq!(
            (c.home.dir.as_deref(), c.log.dir.as_deref(), c.app.profiles),
            (Some("/srv/t"), Some("~/logs/t"), false)
        );
        assert!(Config::parse("[app]\nid = \"t\"").unwrap().app.profiles, "profiles by default");
        // Any OS's absolute paths, on every build host: the app may be built for another.
        for d in [r"C:\\srv\\t", "C:/srv/t", r"\\\\host\\share\\t", "/srv/t"] {
            assert!(Config::parse(&format!("[app]\nid = \"t\"\n[home]\ndir = \"{d}\"")).is_ok(), "{d}");
        }
        for d in ["C:srv", r"srv\\t", "~user/t"] {
            assert!(Config::parse(&format!("[app]\nid = \"t\"\n[log]\ndir = \"{d}\"")).is_err(), "{d}");
        }
        for d in ["../x", "/x", r"\\x", "C:x", "C:/x"] {
            let e = Config::parse(&format!("[app]\nid = \"t\"\n[dev]\nwatch = [\"{d}\"]")).unwrap_err();
            assert!(e.contains("[dev] watch"), "{d}: {e}");
        }
        let dev = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[dev]\n{t}"));
        let c = dev("on_save = { \"web/data\" = \"node tools/live.js\" }\nassets = { \"/live\" = \"web/live\" }").unwrap();
        assert_eq!(c.dev.on_save["web/data"].0, ["node", "tools/live.js"]);
        assert_eq!(c.dev.assets["/live"], std::path::Path::new("web/live"));
        for (bad, why) in [
            ("on_save = { \"../x\" = \"a\" }", "[dev] on_save \"../x\" is a file or folder inside the app"),
            ("on_save = { \"web\" = \"\" }", "[dev] on_save: give it a command"),
            ("assets = { \"/live\" = \"/srv\" }", "[dev] assets \"/live\": a folder inside the app"),
            ("assets = { \"live\" = \"web\" }", "[dev] assets"),
            ("assets = { \"/__aio/x\" = \"web\" }", "[dev] assets"),
        ] {
            assert!(dev(bad).unwrap_err().contains(why), "{bad}: {}", dev(bad).unwrap_err());
        }
        assert_eq!(Config::parse("[app]\nid = \"t\"\nflags = [\"--seed\"]").unwrap().app.flags, ["--seed"]);
        assert!(Config::parse("[app]\nid = \"t\"\nflags = [\"seed\"]").unwrap_err().contains("[app] flags"));
        let kiosk = "[build]\ntargets = [{ name = \"kiosk\", kind = \"desktop\", ui = \"browser\" }]";
        assert!(
            Config::parse(&format!("[app]\nid = \"t\"\n{kiosk}")).unwrap_err().contains("needs mode \"client-server\"")
        );
    }

    #[test]
    fn a_clients_retention_and_call_timeouts_are_config() {
        let c = |s: &str| Config::parse(&format!("[app]\nid = \"t\"\n[client]\n{s}"));
        let off = c("").unwrap().client;
        assert_eq!((off.retention, off.timeouts.len()), (None, 0));
        assert_eq!(c("retention = \"off\"").unwrap().client.retention, None);
        let on = c("retention = \"7d\"\n[client.timeouts]\n\"t.pay\" = \"60s\"\n\"t.sync\" = \"off\"").unwrap().client;
        assert_eq!(on.retention, Some(Duration::from_secs(7 * 86_400)));
        assert_eq!((on.timeouts["t.pay"], on.timeouts["t.sync"]), (Some(Duration::from_secs(60)), None));
        // A retention it can't honour speaks (aio used to fall back to 4h).
        assert!(c("retention = \"7days\"").unwrap_err().contains("7days"));
        assert!(c("[client.timeouts]\n\"t.pay\" = \"1 min\"").unwrap_err().contains("t.pay"));
        assert!(c("[client.timeouts]\n\"pay\" = \"60s\"").unwrap_err().contains("cell.method"));
        assert!(c("[client.timeouts]\n\".pay\" = \"60s\"").unwrap_err().contains("cell.method"));
    }

    #[test]
    fn served_dirs_are_prefixes_and_folders_that_stay_put() {
        let c = |s: &str| Config::parse(&format!("[app]\nid = \"t\"\n{s}"));
        let s = c("[server.dirs]\n\"/media\" = \"media\"\n\"/srv/\" = \"/srv/www\"\n[server.public_dirs]\n\"/logo\" = \"brand/logo\"")
            .unwrap()
            .server;
        assert_eq!(s.dirs["/media"], std::path::Path::new("media"));
        assert_eq!(s.public_dirs["/logo"], std::path::Path::new("brand/logo"));
        assert!(c("[server.public_dirs]\n\"/.well-known\" = \"acme\"").is_ok());
        for bad in [
            "\"/\" = \"a\"",
            "\"media\" = \"a\"",
            "\"/ws\" = \"a\"",
            "\"/__aio/x\" = \"a\"",
            "\"/a//b\" = \"a\"",
            "\"/.git\" = \"a\"",
        ] {
            assert!(c(&format!("[server.dirs]\n{bad}")).unwrap_err().contains("not a prefix"), "{bad}");
        }
        for bad in ["\"\"", "\"../data\"", "\"a/../../x\""] {
            assert!(c(&format!("[server.dirs]\n\"/m\" = {bad}")).unwrap_err().contains("without .."), "{bad}");
        }
        let twice = c("[server.dirs]\n\"/m\" = \"a\"\n[server.public_dirs]\n\"/m/\" = \"b\"").unwrap_err();
        assert!(twice.contains("\"/m\" is served twice"), "{twice}");
        assert!(c("[server.dir]\n\"/m\" = \"a\"").is_err(), "a typo is an error");
    }

    #[test]
    fn proxy_trust_names_a_header() {
        let c = |s: &str| Config::parse(&format!("[app]\nid = \"t\"\n[server]\n{s}"));
        let off = c("").unwrap().server;
        assert_eq!((off.strict_origin, off.trust_proxy), (false, None));
        let on = c("strict_origin = true\ntrust_proxy = \"x-forwarded-for\"").unwrap().server;
        assert_eq!((on.strict_origin, on.trust_proxy.as_deref()), (true, Some("x-forwarded-for")));
        assert_eq!(off.limits, Limits::default());
        let tuned = c("[server.limits]\nclients = 8\nbytes_per_sec = 1000").unwrap().server.limits;
        assert_eq!(tuned, Limits { clients: 8, bytes_per_sec: 1000, ..Limits::default() });
        assert!(c("[server.limits]\nclient = 8").is_err(), "a typo is an error");
        for bad in ["", "x-forwarded-for ", "a:b", "[object Object]"] {
            assert!(c(&format!("trust_proxy = {bad:?}")).unwrap_err().contains("not a header name"), "{bad}");
        }
    }

    #[test]
    fn a_launch_says_where_to_listen_and_exposing_turns_tls_on() {
        let s =
            |listen: Option<&str>, tls: bool| Server { listen: listen.map(String::from), tls, ..Default::default() };
        let ask = |a: &[&str]| crate::paths::Ask::parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        let none = &|_: &str| None;
        let l = |s: &Server, a: &[&str]| listen(s, &ask(a), none).map(|l| (l.addr, l.exposed, l.tls, l.from));
        let o = |a: &str, e, t, f| Ok((a.to_string(), e, t, f));
        assert_eq!(l(&s(None, false), &[]), o("127.0.0.1:0", false, false, "default"));
        assert_eq!(l(&s(Some("127.0.0.1:8080"), false), &[]), o("127.0.0.1:8080", false, false, "[server] listen"));
        assert_eq!(l(&s(Some("127.0.0.1:8080"), false), &["--port=9000"]), o("127.0.0.1:9000", false, false, "--port"));
        assert_eq!(l(&s(Some("127.0.0.1:8080"), false), &["--expose"]), o("0.0.0.0:8080", true, true, "--expose"));
        assert_eq!(
            l(&s(None, false), &["--host", "192.168.1.5", "--port", "1"]),
            o("192.168.1.5:1", true, true, "--host")
        );
        assert_eq!(l(&s(None, false), &["--host=::1"]), o("[::1]:0", false, false, "--host"));
        assert!(!l(&s(None, false), &["--host=localhost"]).unwrap().1);
        // Exposed by the author's own config: said loudly, never changed under them.
        let open = listen(&s(Some("0.0.0.0:8080"), false), &ask(&[]), none).unwrap();
        assert!((open.exposed, open.tls) == (true, false) && listen_says(&open, "notes").contains("plain HTTP"));
        let safe = listen(&s(Some("0.0.0.0:8080"), true), &ask(&[]), none).unwrap();
        assert!(listen_says(&safe, "notes").contains("over TLS, behind its key"));
        assert!(listen_says(&listen(&s(None, false), &ask(&[]), none).unwrap(), "notes").contains("this machine only"));
        // AIORT_PORT: aio's AIO_PORT, over [server] listen, under --port.
        let port = &|k: &str| (k == "AIORT_PORT").then(|| "9100".into());
        let by = |a: &[&str]| listen(&s(Some("127.0.0.1:8080"), false), &ask(a), port).map(|l| (l.addr, l.from));
        assert_eq!(by(&[]), Ok(("127.0.0.1:9100".into(), "AIORT_PORT")));
        assert_eq!(by(&["--port=9000"]), Ok(("127.0.0.1:9000".into(), "--port")));
        let bad = &|k: &str| (k == "AIORT_PORT").then(|| "http".into());
        assert!(listen(&s(None, false), &ask(&[]), bad).unwrap_err().starts_with("AIORT_PORT http: a port number"));
        assert!(l(&s(None, false), &["--port=http"]).unwrap_err().contains("a port number"));
        assert!(l(&s(None, false), &["--expose", "--host=203.0.113.4"]).unwrap_err().contains("give one"));
        // aio's TLS flags: `--no-tls` wins over the launch and [server] tls; a cert pair turns it on.
        assert_eq!(l(&s(None, false), &["--expose", "--no-tls"]), o("0.0.0.0:0", true, false, "--expose"));
        assert!(!l(&s(None, true), &["--no-tls"]).unwrap().2);
        assert!(l(&s(None, false), &["--tls-cert=c.pem", "--tls-key=k.pem"]).unwrap().2);
        assert!(l(&s(None, false), &["--tls-cert=c.pem"]).unwrap_err().contains("go together"));
        assert!(l(&s(None, false), &["--no-tls", "--tls-cert=c", "--tls-key=k"]).unwrap_err().contains("give one"));
    }

    #[test]
    fn an_exposed_boot_says_where_to_share_it_and_the_firewall() {
        let at = |addr: &str, tls: bool| Listen { addr: addr.into(), exposed: true, tls, from: "--expose" };
        let key = std::path::Path::new("/d/sync.token");
        let lan = Some(std::net::Ipv4Addr::new(192, 168, 1, 5));
        let say = share_says(&at("0.0.0.0:8443", true), lan, Gate::Key, key, true);
        assert!(say[0].starts_with("share: https://192.168.1.5:8443/ — with the app's key"), "{say:?}");
        assert!(say[0].ends_with("a link carrying it: `ax profile <app> --link`"), "{say:?}");
        assert!(say[0].contains("/d/sync.token") && say[1].contains("ax pair <app>"), "{say:?}");
        let say = share_says(&at("0.0.0.0:80", false), None, Gate::Accounts, key, true);
        assert_eq!(say.len(), 1, "a code pairs with the key only");
        assert!(
            say[0].starts_with("share: http://0.0.0.0:80/ (substitute this machine's LAN address) — users sign in")
        );
        let say = share_says(&at("10.0.0.9:1", true), lan, Gate::Sessions, key, false);
        assert!(say[0].starts_with("share: https://10.0.0.9:1/ — with a session the app issued"), "{say:?}");
        assert!(share_says(&at("0.0.0.0:1", true), lan, Gate::Open, key, false)[0].contains("OPEN"));
        assert!(firewall_says("windows", true).unwrap().contains("Allow an app through Windows Firewall"));
        assert!(firewall_says("macos", true).unwrap().starts_with("firewall: if the macOS firewall is on"));
        assert_eq!((firewall_says("linux", true), firewall_says("windows", false)), (None, None));
    }

    #[test]
    fn the_hosts_aio_toml_names_must_be_in_its_network() {
        let c = |s: &str| Config::parse(&format!("[app]\nid = \"t\"\n{s}"));
        let keys = "keys = [\"ed25519:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"]";
        let e = c(&format!("[updates]\nurl = \"https://dl.example.org/t\"\n{keys}")).unwrap_err();
        assert_eq!(
            e,
            "aio.toml: [updates] url reaches dl.example.org: add \"dl.example.org\" to [capabilities] network"
        );
        assert!(
            c(&format!(
                "[capabilities]\nnetwork = [\"dl.example.org\"]\n[updates]\nurl = \"https://dl.example.org/t\"\n{keys}"
            ))
            .is_ok()
        );
        // GitHub serves the files from its download hosts.
        let gh = |n: &str| c(&format!("[capabilities]\nnetwork = {n}\n[updates]\nurl = \"github:me/t\"\n{keys}"));
        assert!(gh("[\"github.com\"]").unwrap_err().contains("add \"*.githubusercontent.com\""));
        assert!(gh("[\"github.com\", \"*.githubusercontent.com\"]").is_ok());
        // A client's server is the person's pick: reached without an entry.
        assert!(c("[client]\nserver = \"10.0.0.5:8443\"").is_ok());
        assert!(c("[capabilities]\nnetwork = [\"https://x.example\"]").unwrap_err().contains("is not a host"));
        assert_eq!(c("[capabilities]\nusb = [\"2c97\", \"1209:5342\", \"*\"]").unwrap().capabilities.usb.len(), 3);
        let e = c("[capabilities]\nusb = [\"0x2c97\"]").unwrap_err();
        assert!(e.starts_with("aio.toml: [capabilities] usb \"0x2c97\" is not a device: a vendor id"), "{e}");
    }

    #[test]
    fn open_mode_is_an_explicit_choice_said_loudly() {
        let c = |s: &str| Config::parse(&format!("[app]\nid = \"t\"\n{s}"));
        assert!(!c("").unwrap().server.open, "the key is required by default");
        assert!(c("[server]\nopen = true").unwrap().server.open);
        assert!(c("[server]\nopen = true\n[accounts]\non = true").unwrap_err().contains("give one"));
        assert!(open_says("notes").starts_with("security: notes is OPEN"));
    }

    #[test]
    fn security_and_an_own_certificate_are_checked_at_parse() {
        use crate::security::{Directive, Hsts};
        let c = |s: &str| Config::parse(&format!("[app]\nid = \"t\"\n[server]\n{s}"));
        assert_eq!(c("").unwrap().server.security, crate::security::Security::default());
        let s = c("[server.security]\ncsp = \"strict\"\nnonce = true\nhsts = \"max-age=60\"\n\
                   directives = { \"base-uri\" = false, \"img-src\" = \"'self' https:\" }")
        .unwrap()
        .server
        .security;
        assert_eq!((s.csp.as_str(), s.nonce, &s.hsts), ("strict", true, &Hsts::Value("max-age=60".into())));
        assert_eq!(s.directives["base-uri"], Directive::Off(false));
        assert!(c("[server.security]\nreferrer = \"no-referrer\\n\"").unwrap_err().contains("HTTP header"));
        assert!(
            c("[server.security]\ndirectives = { \"img-src\" = \"{nonce}\" }").unwrap_err().contains("nonce is off")
        );
        assert!(c("[server.security]\ncsps = \"strict\"").is_err(), "a typo is an error");
        assert!(c("tls = true\ncert = \"/c.pem\"").unwrap_err().contains("go together"));
        assert!(c("cert = \"/c.pem\"\nkey = \"/k.pem\"").unwrap_err().contains("need tls = true"));
        assert!(c("tls = true\ncert = \"c.pem\"\nkey = \"k.pem\"").unwrap_err().contains("absolute path"));
        let own = c("tls = true\ncert = \"/etc/app/chain.pem\"\nkey = \"C:/app/key.pem\"").unwrap().server;
        assert_eq!(own.cert.as_deref(), Some(std::path::Path::new("/etc/app/chain.pem")));
    }

    #[test]
    fn accounts_are_off_and_bounded() {
        let base = "[app]\nid = \"t\"\n";
        let c = Config::parse(base).unwrap();
        assert_eq!((c.accounts.on, c.accounts.policy().ttl_ms), (false, 30 * 86_400_000));
        let on = Config::parse(&format!("{base}[accounts]\non = true\nsession = \"12h\"\nmax_sessions = 3")).unwrap();
        let p = on.accounts.policy();
        assert_eq!((p.ttl_ms, p.max_sessions, p.signup, p.require_verified), (12 * 3_600_000, Some(3), false, false));
        let strict = Config::parse(&format!("{base}[accounts]\non = true\nrequire_verified = true")).unwrap();
        assert!(strict.accounts.policy().require_verified);
        // Anyone may sign up, no one unverified may sign in: a mail hook verifies.
        let open =
            Config::parse(&format!("{base}[accounts]\non = true\nsignup = true\nrequire_verified = true")).unwrap();
        assert!(open.accounts.unverifiable(false).unwrap().contains("Http::mail"));
        assert_eq!(open.accounts.unverifiable(true), None);
        assert_eq!(strict.accounts.unverifiable(false), None, "no signup: the operator verifies");
        assert_eq!(strict.accounts.policy().max_sessions, Some(10), "bounded unless the app says");
        assert_eq!(c.accounts.policy().max_sessions, Some(10));
        assert!(Config::parse(&format!("{base}[accounts]\non = true\nsession = \"0s\"")).is_err());
        assert!(Config::parse(&format!("{base}[accounts]\non = true\nmax_sessions = 0")).is_err());
        assert!(Config::parse(&format!("{base}[accounts]\nuser = \"x\"")).is_err());
        // Sessions without accounts: bounded the same; no doors, so no signup.
        let s = Config::parse(&format!("{base}[accounts]\nsessions = true\nsession = \"1h\"")).unwrap();
        assert!(s.accounts.sessions && !s.accounts.on && s.accounts.policy().ttl_ms == 3_600_000);
        assert!(Config::parse(&format!("{base}[accounts]\nsessions = true\nsession = \"0s\"")).is_err());
        let e = Config::parse(&format!("{base}[accounts]\nsessions = true\nsignup = true")).unwrap_err();
        assert!(e.contains("need accounts (on = true)"), "{e}");
        let e = Config::parse(&format!("{base}[accounts]\nsessions = true\n[server]\nopen = true")).unwrap_err();
        assert!(e.contains("give one"), "{e}");
    }

    #[test]
    fn typos_and_bad_values_are_errors() {
        assert!(Config::parse("[app]\nid = \"t\"\nmdoe = \"server\"").unwrap_err().contains("unknown field"));
        assert!(Config::parse("[app]\nid = \"../x\"").is_err());
        assert_eq!(
            Config::parse("[app]\nid = \"t\"\nport_of = \"notes\"").unwrap().app.port_of.as_deref(),
            Some("notes")
        );
        assert!(Config::parse("[app]\nid = \"t\"\nport_of = \"../x\"").unwrap_err().contains("[app] port_of"));
        assert!(Config::parse("[app]\nid = \"t\"\n[history]\nkeep = \"3w\"").is_err());
        assert!(Config::parse("[app]\nid = \"t\"\n[history]\nmax_events = 0").unwrap_err().contains("max_events"));
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().history.max_events, 10_000_000);
        assert!(Config::parse("[app]\nid = \"t\"\n[history]\nmax_mb = 0").unwrap_err().contains("max_mb"));
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().history.max_mb, 256);
        assert!(parse_span("10").is_err());
        assert!(parse_span("213503982334602d").is_err(), "too long a span is an error, not wrapped round");
        assert!(Config::parse("[app]\nid = \"t\"\n[history]\nkeep = \"213503982334602d\"").is_err());
    }

    #[test]
    fn every_time_key_takes_a_span_and_its_old_number() {
        assert_eq!(parse_span("100ms"), Ok(Duration::from_millis(100)));
        assert_eq!(span_text(Duration::from_millis(1500)), "1500ms");
        assert!(parse_span("1.5s").unwrap_err().contains("ms, s, m, h or d"));
        assert!(parse_span("ms").unwrap_err().contains("expected a whole number"));
        let c = |toml: &str| Config::parse(&format!("[app]\nid = \"t\"\n{toml}"));
        let spans =
            c("[data]\ncoalesce = \"250ms\"\n[server.limits]\nsync_interval = \"1s\"\n[log]\nheartbeat = \"off\"\n\
                       [perf]\ncall_ceiling = \"2m\"\n[perf.methods]\n\"t.m\" = \"2s\"")
            .unwrap();
        let numbers = c("[data]\ncoalesce_ms = 250\n[server.limits]\nsync_interval_ms = 1000\n[log]\nheartbeat = 0\n\
                         [perf]\ncall_ceiling = 120000\n[perf.methods]\n\"t.m\" = 2000")
        .unwrap();
        assert_eq!(spans, numbers, "a `_ms` key and a bare number are the old spelling of the same span");
        assert_eq!((spans.data.coalesce, spans.log.heartbeat), (Duration::from_millis(250), None));
        assert_eq!(
            c("[log]\nheartbeat = 60").unwrap().log.heartbeat,
            Some(Duration::from_secs(60)),
            "seconds, as before"
        );
        assert!(c("[data]\ncoalesce = \"2m\"").unwrap_err().contains("over a minute"));
        assert!(c("[data]\nbackup_every = \"500ms\"").unwrap_err().contains("[data] backup_every must be at least 1s"));
        assert!(c("[history]\nkeep = 90").is_err(), "a span key that never took a number still doesn't");
        let v = serde_json::to_value(&spans).unwrap();
        assert_eq!((v["data"]["coalesce"].as_str(), v["perf"]["call_ceiling"].as_str()), (Some("250ms"), Some("2m")));
        assert_eq!(serde_json::from_value::<Config>(v).unwrap(), spans);
    }

    #[test]
    fn build_targets_are_kinds_or_labelled_in_order() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build]\ntargets = {t}"));
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().build.targets, vec![]);
        let t = c(r#"["desktop", { name = " pro ", kind = "desktop", bin = "notes-pro" }, { name = "deb" }]"#)
            .unwrap()
            .build
            .targets;
        let got: Vec<_> = t.iter().map(|t| (t.name.as_str(), t.kind.as_deref(), t.bin.as_deref())).collect();
        assert_eq!(got, [("desktop", None, None), ("pro", Some("desktop"), Some("notes-pro")), ("deb", None, None)]);
        assert!(c(r#"[{ name = "pro", knd = "desktop" }]"#).unwrap_err().contains("unknown field"));
        assert!(
            c("[1]")
                .unwrap_err()
                .contains("expected [build] targets: a kind or { name, kind, bin, platforms, title, ui }")
        );
    }

    #[test]
    fn an_apps_older_layout_is_declared_under_its_home() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[home]\nmoved = [{t}]"));
        let m = c(r#"{ from = "$XDG_DATA_HOME/t", files = ["data/vault.db", "logs/event.log"] }"#).unwrap().home.moved;
        assert_eq!((m[0].from.as_str(), m[0].files.len()), ("$XDG_DATA_HOME/t", 2), "any app's, no port_of");
        assert_eq!(moved_from("~/.t/x"), Some(("HOME", ".t/x")));
        assert_eq!(moved_from("$HOME/.t"), Some(("HOME", ".t")));
        assert_eq!(moved_from("$XDG_DATA_HOME/t"), Some(("XDG_DATA_HOME", "t")));
        for from in ["/var/lib/t", "$XDG_CONFIG_HOME/t", "~/", "~/../t", "t"] {
            let e = c(&format!("{{ from = {from:?}, files = [\"a\"] }}")).unwrap_err();
            assert!(e.contains("is a folder under ~/"), "{from}: {e}");
        }
        for f in ["", "/etc/passwd", "../x", "data/../../x", "C:\\\\x", "data//x"] {
            let e = c(&format!("{{ from = \"~/.t\", files = [{f:?}] }}")).unwrap_err();
            assert!(e.contains("is a path in its folder"), "{f}: {e}");
        }
    }

    #[test]
    fn a_heavy_app_declares_its_own_size_budget() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build]\n{t}"));
        assert_eq!(c("").unwrap().build.budget_mb, None);
        assert_eq!(c("budget_mb = 25").unwrap().build.budget_mb, Some(25.0));
        // A fraction, or a size as `[budgets]` writes one.
        for (t, mb) in [("14.5", 14.5), ("\"14.5MB\"", 14.5), ("\"25 MB\"", 25.0), ("\"512KB\"", 0.5), ("\"12\"", 12.0)]
        {
            assert_eq!(c(&format!("budget_mb = {t}")).unwrap().build.budget_mb, Some(mb), "{t}");
        }
        for bad in ["-1", "0", "\"0MB\"", "\"lots\"", "\"14.5 XB\"", "nan", "inf"] {
            let e = c(&format!("budget_mb = {bad}")).unwrap_err();
            assert!(e.contains("budget_mb is MB above zero"), "{bad}: {e}");
        }
        assert!(!c("").unwrap().build.smoke && c("smoke = true").unwrap().build.smoke, "smoke on every build");
        assert!(c("").unwrap().build.platforms.is_empty());
        assert_eq!(c("platforms = [\"linux\", \"windows\"]").unwrap().build.platforms, ["linux", "windows"]);
        assert!(c("platforms = \"linux\"").is_err(), "a list");
    }

    #[test]
    fn the_macos_bundle_id_is_declared_and_checked_never_rewritten() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"notes\"\n[build.macos]\n{t}"));
        assert_eq!(c("").unwrap().mac_bundle_id(), "aio.rt.notes");
        assert_eq!(c("bundle_id = \"com.example.my-notes\"").unwrap().mac_bundle_id(), "com.example.my-notes");
        for bad in ["notes", "com.acme.My App", "com..notes", "com.acme_x.notes", ".com.notes"] {
            let e = c(&format!("bundle_id = {bad:?}")).unwrap_err();
            assert!(e.contains("[build.macos] bundle_id") && e.contains("used as written"), "{bad}: {e}");
        }
        assert!(c("bundle = \"com.a.b\"").is_err(), "unknown keys are refused");
        let pinned = c("host = \"-p 2222 me@mac-mini\"").unwrap();
        assert_eq!(pinned.build.macos.host.as_deref(), Some("-p 2222 me@mac-mini"));
        assert!(c("host = \" \"").unwrap_err().contains("[build.macos] host names no Mac"));
    }

    #[test]
    fn the_windows_start_menu_entry_can_be_left_out() {
        // aio's build.windows.shortcut: on unless set false.
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"notes\"\n{t}")).map(|c| c.build.windows.shortcut);
        assert_eq!(c(""), Ok(true));
        assert_eq!(c("[build.windows]\nshortcut = false"), Ok(false));
        assert!(c("[build.windows]\nshortcuts = false").is_err(), "unknown keys are refused");
    }

    #[test]
    fn the_android_identity_and_key_are_declared_and_checked() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build.android]\n{t}"));
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().build.android, AndroidBuild::default());
        let a = c("application_id = \"com.example.notes\"\nkeystore = \"keys/up.jks\"\nkey_alias = \"up\"\naab = true")
            .unwrap()
            .build
            .android;
        assert_eq!(a.application_id.as_deref(), Some("com.example.notes"));
        assert_eq!((a.keystore.as_deref(), a.key_alias.as_deref(), a.aab), (Some("keys/up.jks"), Some("up"), true));
        for bad in ["notes", "com.3d.viewer", "com..x", "com.ex-ample"] {
            assert!(
                c(&format!("application_id = \"{bad}\"")).unwrap_err().contains("not an Android package name"),
                "{bad}"
            );
        }
        assert!(c("keystore_password = \"x\"").unwrap_err().contains("unknown field"), "never a password");
    }

    #[test]
    fn the_android_schemes_camera_and_colour_scheme_are_declared_and_checked() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build.android]\n{t}"));
        let a =
            c("schemes = [\"myapp\", \"my-app.b2+x\"]\ncamera = true\ncolor_scheme = \"dark\"").unwrap().build.android;
        assert_eq!(
            (a.schemes, a.camera, a.color_scheme),
            (vec!["myapp".into(), "my-app.b2+x".into()], true, ColorScheme::Dark)
        );
        let none = AndroidBuild::default();
        assert_eq!((none.schemes.len(), none.camera, none.color_scheme), (0, false, ColorScheme::System), "all opt-in");
        for bad in ["MyApp", "1app", "my app", "", "my_app"] {
            let e = c(&format!("schemes = [\"{bad}\"]")).unwrap_err();
            assert!(e.contains("[build.android] schemes") && e.contains("is not a URL scheme"), "{bad}: {e}");
        }
        for system in ["https", "intent", "javascript", "content", "file"] {
            let e = c(&format!("schemes = [\"{system}\"]")).unwrap_err();
            assert!(e.contains("is the system's"), "{system}: {e}");
        }
        assert!(c("camera = \"yes\"").unwrap_err().contains("invalid type"), "never coerced");
        assert!(c("color_scheme = \"night\"").unwrap_err().contains("unknown variant"));
    }

    #[test]
    fn the_apps_schemes_are_checked_as_androids_and_the_desktops_own_are_refused() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n{t}"));
        assert_eq!(c("schemes = [\"myapp\", \"my-app.b2+x\"]").unwrap().app.schemes, ["myapp", "my-app.b2+x"]);
        assert!(c("").unwrap().app.schemes.is_empty(), "opt-in");
        for bad in ["MyApp", "1app", "my app", "", "my_app", "my:app"] {
            let e = c(&format!("schemes = [\"{bad}\"]")).unwrap_err();
            assert!(e.contains("[app] schemes") && e.contains("is not a URL scheme"), "{bad}: {e}");
        }
        for system in ["http", "https", "file", "aio", "chrome", "javascript", "mailto", "ms-settings", "view-source"] {
            let e = c(&format!("schemes = [\"{system}\"]")).unwrap_err();
            assert!(e.contains("[app] schemes") && e.contains("is the system's"), "{system}: {e}");
        }
    }

    #[test]
    fn an_offline_build_is_asked_for_by_name_and_a_typo_is_refused() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build]\n{t}"));
        let b = Config::parse("[app]\nid = \"t\"").unwrap().build;
        assert_eq!((b.runtime, b.chromium_extras), (RuntimeFrom::Shared, Extras::Keep));
        let b = c("runtime = \"bundled\"\nchromium_extras = \"strip\"").unwrap().build;
        assert_eq!((b.runtime, b.chromium_extras), (RuntimeFrom::Bundled, Extras::Strip));
        assert!(c("runtime = \"bundle\"").unwrap_err().contains("unknown variant"));
        assert!(c("chromium_extras = \"none\"").unwrap_err().contains("unknown variant"));
    }

    #[test]
    fn the_css_step_is_argv_never_a_shell_and_a_bad_one_is_refused() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build]\ncss = {t}"));
        assert_eq!(Config::parse("[app]\nid = \"t\"").unwrap().build.css, None);
        let argv = |t: &str| c(t).unwrap().build.css.unwrap().0;
        assert_eq!(
            argv(r#"" tailwindcss  -i src/app.css -o assets/style.css ""#),
            ["tailwindcss", "-i", "src/app.css", "-o", "assets/style.css"]
        );
        assert_eq!(argv(r#"["sass", "a b.scss", "out.css"]"#), ["sass", "a b.scss", "out.css"]);
        for bad in [r#""  ""#, "[]", r#"["sass", ""]"#, r#"["sass", 1]"#, "3"] {
            assert!(c(bad).unwrap_err().contains("[build] css"), "{bad}");
        }
    }

    #[test]
    fn an_island_step_is_argv_and_paths_in_the_apps_folder() {
        let c = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[build.islands.chart]\n{t}"));
        let i = c("run = \"npm run build\"\nout = \"assets/chart.js\"\nwatch = [\"web/src\"]").unwrap();
        let i = &i.build.islands["chart"];
        assert_eq!(
            (i.run.join(" "), i.out.to_str(), i.watch.len()),
            ("npm run build".into(), Some("assets/chart.js"), 1)
        );
        assert!(c("run = \"\"\nout = \"a.js\"").unwrap_err().contains("[build.islands] run: give it a command"));
        assert!(c("run = \"x\"").unwrap_err().contains("out"), "out is needed");
        assert!(c("run = \"x\"\nout = \"a.js\"\nbuild = \"y\"").unwrap_err().contains("unknown field"));
        for bad in ["out = \"/tmp/a.js\"", "out = \"../a.js\"", "out = \"a.js\"\nwatch = [\"../web\"]"] {
            let e = c(&format!("run = \"x\"\n{bad}")).unwrap_err();
            assert!(e.contains("[build.islands.chart]") && e.contains("a path in the app's folder"), "{e}");
        }
    }

    /// A reader of another process's key gets it, or none: it never makes one.
    #[test]
    fn the_token_read_only_is_the_key_or_none_and_makes_none() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(token_if_any(d.path()).unwrap(), None);
        assert!(!d.path().join("sync.token").exists(), "none made");
        std::fs::write(d.path().join("sync.token"), "\n").unwrap();
        assert_eq!(token_if_any(d.path()).unwrap(), None, "an empty one is none");
        let a = token(d.path()).unwrap();
        assert_eq!(token_if_any(d.path()).unwrap(), Some(a));
    }

    #[test]
    fn the_token_is_made_once_and_private() {
        let d = std::env::temp_dir().join(format!("aio-token-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let a = token(&d).unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(token(&d).unwrap(), a);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.join("sync.token")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// An empty key file (a write cut short by a crash, a file blanked by
    /// hand) is no key: an empty key would be shown by `?token=`, to anyone.
    #[test]
    fn an_empty_token_file_gets_a_new_key() {
        let d = std::env::temp_dir().join(format!("aio-token-empty-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("sync.token"), "\n").unwrap();
        let a = token(&d).unwrap();
        assert_eq!(a.len(), 64, "{a:?}");
        assert_eq!(token(&d).unwrap(), a, "and kept");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.join("sync.token")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Processes starting at once each get the one key the first made,
    /// never "already exists" (nor one key each).
    #[test]
    fn processes_making_the_token_at_once_get_the_same_one() {
        for _ in 0..20 {
            let d = tempfile::tempdir().unwrap();
            let all: Vec<_> = (0..4)
                .map(|_| {
                    let d = d.path().to_path_buf();
                    std::thread::spawn(move || token(&d))
                })
                .collect();
            let got: Vec<String> = all.into_iter().map(|t| t.join().unwrap().unwrap()).collect();
            assert!(got.iter().all(|t| *t == got[0]), "{got:?}");
        }
    }

    /// A key file that isn't text says so, and what to do: never "already exists".
    #[test]
    fn a_token_file_that_isnt_text_says_so() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("sync.token"), [0xff, 0xfe]).unwrap();
        let e = token(d.path()).unwrap_err().to_string();
        assert!(e.contains("sync.token isn't text") && e.contains("delete it"), "{e}");
    }

    #[test]
    fn the_window_section_takes_sizes_knobs_and_switch_names_and_says_what_it_refuses() {
        let parse = |t: &str| Config::parse(&format!("[app]\nid = \"t\"\n[window]\n{t}"));
        let w = parse(
            "width = 900\nmin_width = 400\nbackground_throttling = false\nswitches = [\"ignore-gpu-blocklist\", \"--use-angle=vulkan\"]",
        )
        .unwrap()
        .window;
        assert_eq!((w.width, w.min_width, w.height), (Some(900), Some(400), None));
        assert!(!w.background_throttling && w.zoom && w.context_menu && !w.always_on_top);
        assert_eq!(w.switches, ["ignore-gpu-blocklist", "--use-angle=vulkan"]);
        let plain = Config::parse("[app]\nid = \"t\"").unwrap().window;
        assert!(plain.background_throttling && plain.zoom && plain.context_menu && plain.width.is_none());
        let no = |t: &str| parse(t).unwrap_err();
        assert!(no("width = 0").contains("[window] width = 0 is not a size"), "{}", no("width = 0"));
        assert!(no("width = 300\nmin_width = 400").contains("min_width = 400 is over width = 300"));
        assert!(no("switches = [\"a b\"]").contains("is not a switch's name"));
        assert!(parse("widht = 1").is_err(), "a misspelt key is refused");
    }
}
