//! What the runtime writes on stderr, sorted (aio electron-renderer-log):
//! the page's and the shell's own lines (`[page]`, `[aio-shell]`) and
//! anything else Electron says go to the app's log; only Chromium's known,
//! harmless chatter is dropped, in its exact shapes, and said once per kind.
use tokio::io::{AsyncBufReadExt, AsyncRead};

/// Harmless chatter, by kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noise {
    /// Mesa probing a GPU it has no driver for, then using one that works.
    Gpu,
    /// Chromium's X11 atom cache meeting a drop type it hadn't cached.
    X11,
    /// Chromium finding no D-Bus (a container, a bare X session): it goes on without.
    Dbus,
}

impl Noise {
    fn note(self) -> &'static str {
        match self {
            Noise::Gpu => {
                "GPU device-probe messages from Electron (harmless: a GPU with no Mesa driver, probed and skipped)"
            }
            Noise::X11 => {
                "Chromium's X11 drag-and-drop atom-cache messages (harmless: a drop type it had not cached, added on the spot)"
            }
            Noise::Dbus => "Chromium's D-Bus connection messages (harmless: no bus here, it goes on without one)",
        }
    }
}

/// The kind of noise `line` is, or `None`: a line to keep. Exact shapes
/// only, so a real error never matches a pattern that grew a little.
pub fn noise(line: &str) -> Option<Noise> {
    let l = line.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let gpu = l.starts_with("KMS: DRM_IOCTL_MODE_CREATE_DUMB failed")
        || l.strip_prefix("pci id for fd ").and_then(|r| r.split_once(':')).is_some_and(|(fd, _)| digits(fd))
        || l.starts_with("MESA-LOADER: failed to open")
        || l.starts_with("MESA-LOADER: failed to retrieve")
        || l.strip_prefix("failed to load driver: ").is_some_and(word);
    if gpu {
        return Some(Noise::Gpu);
    }
    // `[pid:tid:date/time:ERROR:<dir/>atom_cache.cc(N)] Add <type> to kAtomsToCache`
    // (`:N]` in newer builds).
    let x11 = chromium(l, "atom_cache.cc").and_then(|msg| {
        let ty = msg.strip_prefix("Add ")?.strip_suffix(" to kAtomsToCache")?;
        (!ty.is_empty() && !ty.contains(char::is_whitespace)).then_some(Noise::X11)
    });
    // `[pid:tid:date/time:ERROR:dbus/bus.cc(N)] Failed to connect to the bus: <why>`,
    // and with no bus, its tray asking whether a tray host is there:
    // `[...:ERROR:dbus/object_proxy.cc(N)] Failed to call method: org.freedesktop.DBus.NameHasOwner: object_path= /org/freedesktop/DBus: unknown error type:`
    let dbus = || {
        let bus =
            chromium(l, "bus.cc").filter(|m| m.starts_with("Failed to connect to the bus: ") && !m.contains('\n'));
        let owner = chromium(l, "object_proxy.cc").filter(|m| {
            *m == "Failed to call method: org.freedesktop.DBus.NameHasOwner: object_path= /org/freedesktop/DBus: unknown error type:"
        });
        bus.or(owner).map(|_| Noise::Dbus)
    };
    x11.or_else(dbus)
}

/// The message of Chromium's log line `l` from source file `name`
/// (`[pid:tid:date/time:ERROR:<dir/>name(N)] msg`, or `name:N]`) (pure).
fn chromium<'a>(l: &'a str, name: &str) -> Option<&'a str> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (stamp, rest) = l.strip_prefix('[')?.split_once(":ERROR:")?;
    let (file, msg) = rest.split_once("] ")?;
    let at = file.rfind(name)?;
    let (dir, tail) = (&file[..at], &file[at + name.len()..]);
    let line_no = tail.strip_prefix('(').and_then(|t| t.strip_suffix(')')).or(tail.strip_prefix(':'))?;
    let path = |b: u8| b.is_ascii_alphanumeric() || b"_./".contains(&b);
    (!stamp.is_empty()
        && stamp.bytes().all(|b| b.is_ascii_digit() || b":/.".contains(&b))
        && (dir.is_empty() || dir.ends_with('/') && dir.bytes().all(path))
        && digits(line_no))
    .then_some(msg)
}

/// Did the runtime end because its GPU can't be used (Chromium gives up
/// after the GPU process keeps failing)? `tail`: its last lines.
pub fn gpu_failed(tail: &[String]) -> bool {
    tail.iter().any(|l| {
        l.contains("GPU process isn't usable") || l.contains("Exiting GPU process due to errors during initialization")
    })
}

/// What a line saying the X server is full (Xlib's `Maximum number of
/// clients reached`) means, in one line; `None`: not that line.
pub fn full_x(line: &str, display: &str) -> Option<String> {
    line.contains("Maximum number of clients reached").then(|| {
        format!(
            "ERROR [aio] the X server {display} is full (\"Maximum number of clients reached\"): programs that never \
             closed their connections hold it (`xlsclients -display {display}` lists them); close them or restart the X session"
        )
    })
}

/// A kept line as the log has it: the runtime's routine one (its DevTools
/// port) at `INFO`, so `ax logs --level warn` drops it; the rest as said (pure).
fn levelled(l: &str) -> std::borrow::Cow<'_, str> {
    match l.starts_with("DevTools listening on ") {
        true => format!("INFO  {l}").into(),
        false => l.into(),
    }
}

/// The health part of a page that throws again and again.
const PAGE: &str = "page";

/// Repeats of one uncaught error in one count of the fold (main.js
/// `folding`: 5 s) from which the page is degraded: a frame loop that
/// throws, not a button pressed again.
const THROWS: u64 = 10;

/// How long without such a count until the page is well again (two counts).
const QUIET: std::time::Duration = std::time::Duration::from_secs(11);

/// The fold's count of an uncaught page error said again and again, past
/// [`THROWS`]: what health says of the page (pure).
fn throws(line: &str) -> Option<String> {
    let (error, n) = line.strip_prefix("ERROR [page] Uncaught ")?.strip_suffix(" more)")?.rsplit_once(" (×")?;
    let n: u64 = n.parse().ok().filter(|n| *n >= THROWS)?;
    Some(format!("the page throws repeatedly (×{n} in 5 s; ax logs --client has the stack): {error}"))
}

/// How many of its last lines a runtime that fails is quoted by.
const TAIL: usize = 5;

/// Carry `r` (the runtime's stderr) into this process's (the app's log),
/// noise dropped; returns the last lines kept, for the error when the
/// runtime ends badly.
pub async fn forward(r: impl AsyncRead + Unpin) -> Vec<String> {
    carry(r, QUIET).await
}

/// [`forward`], a page that stopped throwing well again after `quiet`.
async fn carry(r: impl AsyncRead + Unpin, quiet: std::time::Duration) -> Vec<String> {
    let mut r = tokio::io::BufReader::new(r);
    let (mut said, mut tail, mut full) = (vec![], std::collections::VecDeque::new(), false);
    // `ax dev --verbose` (the log at debug): every line, the noise too.
    let verbose = std::env::var("AIORT_LOG").is_ok_and(|v| matches!(v.trim(), "debug" | "trace"));
    let mut buf = vec![];
    let mut throwing: Option<tokio::time::Instant> = None;
    // Bytes, not text: a line that isn't UTF-8 (a path in another
    // encoding) is said as near as it can be, never the end of the log.
    loop {
        // A read cut short keeps what it read in `buf`.
        let read = r.read_until(b'\n', &mut buf);
        let n = match throwing {
            None => read.await,
            Some(until) => match tokio::time::timeout_at(until, read).await {
                Ok(n) => n,
                Err(_) => {
                    throwing = None;
                    aio::health::ok(PAGE);
                    continue;
                }
            },
        };
        if !n.is_ok_and(|n| n > 0) {
            break;
        }
        let l = String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).to_string();
        buf.clear();
        match noise(&l).filter(|_| !verbose) {
            Some(n) => {
                if !said.contains(&n) {
                    said.push(n);
                    eprintln!("INFO  [aio] suppressing {}", n.note());
                }
            }
            None => {
                eprintln!("{}", levelled(&l));
                if let Some(why) = throws(&l) {
                    aio::health::degrade(PAGE, &why);
                    throwing = Some(tokio::time::Instant::now() + quiet);
                }
                if !full && let Some(why) = full_x(&l, &std::env::var("DISPLAY").unwrap_or_default()) {
                    full = true;
                    eprintln!("{why}");
                }
                if !l.trim().is_empty() {
                    tail.push_back(l);
                    if tail.len() > TAIL {
                        tail.pop_front();
                    }
                }
            }
        }
    }
    // Its page went with the runtime.
    aio::health::ok(PAGE);
    tail.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtimes_devtools_line_is_info_and_the_rest_as_said() {
        let l = "DevTools listening on ws://127.0.0.1:9222/devtools/browser/0a1b";
        assert_eq!(levelled(l), format!("INFO  {l}"));
        for kept in
            ["[1:2:ERROR:gpu_init.cc(523)] Passthrough is not supported", "WARN  [page] x", "a DevTools listening on"]
        {
            assert_eq!(levelled(kept), kept);
        }
    }

    #[test]
    fn a_full_x_server_is_said_in_one_line() {
        let l = full_x("Maximum number of clients reached", ":0").unwrap();
        assert!(l.contains(":0 is full") && l.contains("xlsclients -display :0") && !l.contains('\n'), "{l}");
        assert_eq!(full_x("[1:2:ERROR:x11_util.cc] other", ":0"), None);
    }

    #[test]
    fn gpu_probe_noise_is_dropped_in_exactly_those_shapes() {
        // aio tests/electron-renderer-log.test.ts, both lists.
        for l in [
            "KMS: DRM_IOCTL_MODE_CREATE_DUMB failed: Permission denied",
            "pci id for fd 21: 10de:2204, driver (null)",
            "MESA-LOADER: failed to open nouveau: /usr/lib/dri/nouveau_dri.so",
            "MESA-LOADER: failed to retrieve device information",
            "failed to load driver: nouveau",
            "  KMS: DRM_IOCTL_MODE_CREATE_DUMB failed: Permission denied  ",
        ] {
            assert_eq!(noise(l), Some(Noise::Gpu), "{l}");
        }
        for l in [
            "failed to load driver: nouveau (and then the app crashed)",
            "FATAL:setuid_sandbox_host.cc(166)] The SUID sandbox helper binary was found",
            "Permission denied",
            "[1234:0828/165000.123:ERROR:gpu_init.cc(523)] Passthrough is not supported",
            "pci id for fd x: 10de",
            "",
        ] {
            assert_eq!(noise(l), None, "{l}");
        }
    }

    #[test]
    fn x11_atom_cache_noise_is_dropped_in_that_shape_only() {
        for l in [
            "[48213:48213:1020/141502.318204:ERROR:atom_cache.cc(229)] Add application/vnd.portal.files to kAtomsToCache",
            "[48213:48213:1020/141502.318204:ERROR:ui/gfx/x/atom_cache.cc:229] Add application/vnd.portal.filetransfer to kAtomsToCache",
            "[9:9:1020/1.2:ERROR:atom_cache.cc(229)] Add text/x-moz-url to kAtomsToCache",
        ] {
            assert_eq!(noise(l), Some(Noise::X11), "{l}");
        }
        for l in [
            "[48213:48213:1020/141502.318204:ERROR:atom_cache.cc(229)] Add a to kAtomsToCache, then crashed",
            "[48213:48213:1020/141502.318204:ERROR:atom_cache.cc(229)] something else entirely",
            "[48213:48213:1020/141502.318204:ERROR:x11_atom_cache_evil.cc(1)] Add x to kAtomsToCache",
            "Add application/vnd.portal.files to kAtomsToCache",
            "[1:ERROR:atom_cache.cc()] Add x to kAtomsToCache",
        ] {
            assert_eq!(noise(l), None, "{l}");
        }
    }

    #[test]
    fn dbus_noise_is_dropped_in_that_shape_only() {
        for l in [
            "[458061:1103/182641.318375:ERROR:dbus/bus.cc:406] Failed to connect to the bus: Failed to connect to socket /run/dbus/system_bus_socket: No such file or directory",
            "[9:9:1103/1.2:ERROR:bus.cc(399)] Failed to connect to the bus: Could not parse server address",
            "[2313755:1107/093252.776251:ERROR:dbus/object_proxy.cc:572] Failed to call method: org.freedesktop.DBus.NameHasOwner: object_path= /org/freedesktop/DBus: unknown error type: ",
        ] {
            assert_eq!(noise(l), Some(Noise::Dbus), "{l}");
        }
        for l in [
            "[458061:1103/182641.318375:ERROR:dbus/bus.cc:406] something else",
            "[458061:1103/182641.318375:ERROR:dbus/object_proxy.cc:590] Failed to call method",
            "[1:1103/1.2:ERROR:dbus/object_proxy.cc:572] Failed to call method: org.freedesktop.DBus.NameHasOwner: object_path= /org/freedesktop/DBus: org.freedesktop.DBus.Error.AccessDenied: no",
            "[1:1103/1.2:ERROR:dbus/object_proxy.cc:572] Failed to call method: org.example.Thing.Do: object_path= /org/freedesktop/DBus: unknown error type: ",
            "Failed to connect to the bus: x",
        ] {
            assert_eq!(noise(l), None, "{l}");
        }
    }

    #[test]
    fn a_gpu_that_cant_be_used_is_told_from_other_ends() {
        let t = |l: &str| vec!["x".to_string(), l.to_string()];
        assert!(gpu_failed(&t(
            "[9:9:0101/1.2:FATAL:gpu_data_manager_impl_private.cc(415)] GPU process isn't usable. Goodbye."
        )));
        assert!(gpu_failed(&t(
            "[1:1:ERROR:viz_main_impl.cc(183)] Exiting GPU process due to errors during initialization"
        )));
        assert!(!gpu_failed(&t("[1:1:FATAL:render_process.cc] renderer gone")));
        assert!(!gpu_failed(&[]));
    }

    #[test]
    fn a_page_error_counted_past_a_frame_loops_is_the_pages_health() {
        let said = throws("ERROR [page] Uncaught ReferenceError: s is not defined (×299 more)").unwrap();
        assert!(said.starts_with("the page throws repeatedly (×299 in 5 s;"), "{said}");
        assert!(said.ends_with("): ReferenceError: s is not defined"), "{said}");
        for no in [
            "ERROR [page] Uncaught ReferenceError: s is not defined (×3 more)",
            "ERROR [page] Uncaught ReferenceError: s is not defined",
            "WARN  [page] slow (×299 more)",
            "ERROR [page] failed (×299 more)",
        ] {
            assert_eq!(throws(no), None, "{no}");
        }
    }

    /// The page's health is the process's: the tests that carry a log take turns.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Degraded while it throws, and well again once it stopped for a while
    /// (on tokio's clock: a slow machine skips neither).
    #[tokio::test(start_paused = true)]
    async fn a_page_that_stops_throwing_is_well_again() {
        use tokio::io::AsyncWriteExt;
        let _turn = TURN.lock().await;
        let down = || aio::health::degraded().into_iter().find(|(n, _)| n == PAGE).map(|(_, e)| e.last_error);
        let (mut w, r) = tokio::io::duplex(1024);
        let carried = tokio::spawn(carry(r, std::time::Duration::from_millis(600)));
        w.write_all("ERROR [page] Uncaught TypeError: x (×60 more)\nhalf a".as_bytes()).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(down().is_some_and(|e| e.contains("throws repeatedly") && e.ends_with("TypeError: x")));
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert_eq!(down(), None);
        w.write_all(b" line\n").await.unwrap();
        drop(w);
        assert_eq!(carried.await.unwrap().last().unwrap(), "half a line", "the read cut short lost nothing");
    }

    #[tokio::test]
    async fn the_rest_is_kept_and_the_last_lines_are_returned() {
        let _turn = TURN.lock().await;
        let err = "a\nKMS: DRM_IOCTL_MODE_CREATE_DUMB failed: x\n\nb\nc\nd\ne\nf\nFATAL: gone\n";
        assert_eq!(forward(err.as_bytes()).await, ["c", "d", "e", "f", "FATAL: gone"]);
        assert!(forward(&b"pci id for fd 3: x\n"[..]).await.is_empty());
        assert_eq!(forward(&b"a\n\xff\r\nb"[..]).await, ["a", "\u{FFFD}", "b"], "not UTF-8: said, and the log goes on");
    }
}
