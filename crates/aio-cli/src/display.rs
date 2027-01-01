//! Where a window `ax dev` opens goes (aio: `am-display.ts`). A person at a
//! terminal gets their own desktop, as always. A caller with no terminal (an
//! agent, a script) gets a nested display (Xephyr, else Xvfb) so the window
//! never lands on, or takes focus from, the desktop the person is using.
//! `--display current` (or `AIORT_DISPLAY=current`) turns that off,
//! `isolated` always nests, `:N` names a display you run yourself. Linux
//! with no display at all nests too (else the window can't open). With
//! nothing to nest in, `auto` lets the window go where it always went, and
//! says so; `isolated` refuses to start. A contained run opens nothing in
//! the person's browser (`AIORT_NO_OPEN`); on a nested display it also gets
//! that display's access cookie (no other local account gets in), WebGL on
//! the GPU (SwiftShader where there is none) and a private D-Bus (no
//! notification or portal dialog reaches the person's desktop).
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Where the window goes.
#[derive(Debug, PartialEq)]
pub enum Choice {
    /// The caller's display, as is.
    Current,
    /// A nested display started for this run.
    Nested,
    /// A display named by the caller.
    Named(String),
}

/// The choice for `asked` (`--display`, else `AIORT_DISPLAY`), a caller
/// that is (or isn't) at a terminal, and a desktop there is (or isn't).
pub fn choose(asked: Option<&str>, interactive: bool, desktop: bool) -> Result<Choice, String> {
    match asked.unwrap_or("auto") {
        // No screen at all (a Linux box with no display): headless, else it can't open.
        "auto" if !desktop && cfg!(all(unix, not(target_os = "macos"))) => Ok(Choice::Nested),
        "auto" if interactive || !desktop => Ok(Choice::Current),
        "auto" | "isolated" => Ok(Choice::Nested),
        "current" => Ok(Choice::Current),
        d if d.starts_with(':') && d[1..].split('.').next().is_some_and(|n| n.parse::<u32>().is_ok()) => {
            Ok(Choice::Named(d.into()))
        }
        d => Err(format!("--display {d}: auto, isolated, current or :N")),
    }
}

/// [`choose`] for this run (`asked`, this terminal, this desktop), the
/// cookies of displays that are gone swept first: a run that uses a display
/// clears what a killed one left, nested or not.
pub fn pick(asked: Option<&str>) -> Result<Choice, String> {
    sweep_gone();
    choose(asked, std::io::IsTerminal::is_terminal(&std::io::stdin()), desktop())
}

/// [`sweep`] of the temp folder: the displays whose lock is gone.
fn sweep_gone() {
    sweep(&std::env::temp_dir(), |n| Path::new(&format!("/tmp/.X{n}-lock")).exists());
}

fn on_path(exe: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()))
}

/// aio's `NESTED_GPU_ARGS`: on a nested display Chromium's default GL
/// fails (a WebGL view draws black): with `gpu` ANGLE's Vulkan draws on the
/// GPU where there is one, else SwiftShader on the CPU (`AIORT_GPU`
/// decides by hand).
pub fn nested_gpu_args(gpu: bool) -> String {
    aio::gpu::switches(std::env::var("AIORT_GPU").ok().as_deref(), || gpu && aio::gpu::usable()).join(" ")
}

/// One `.Xauthority` record for display number `n` (pure): every length a
/// big-endian u16; family `0xffff` (FamilyWild, any host: a hostname that
/// changes strands nothing), no address, the number, MIT-MAGIC-COOKIE-1.
pub fn xauthority(n: u32, cookie: &[u8; 16]) -> Vec<u8> {
    let n = n.to_string();
    let mut out = 0xffffu16.to_be_bytes().to_vec();
    for f in [&b""[..], n.as_bytes(), b"MIT-MAGIC-COOKIE-1", cookie] {
        out.extend((f.len() as u16).to_be_bytes());
        out.extend(f);
    }
    out
}

/// A private D-Bus session: stopped when dropped, with everything it
/// started (portals, at-spi, gvfsd: its own process group). Linux: it ends
/// with its holder too, even a killed one.
pub struct Bus {
    pub address: String,
    child: Child,
}

impl Drop for Bus {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let group = -(self.child.id() as libc::pid_t);
            // SAFETY: kill(2) on the bus's own process group (it leads it).
            unsafe { libc::kill(group, libc::SIGTERM) };
            let until = Instant::now() + Duration::from_secs(2);
            // A helper still in the group after the bus is gone gets no second ask.
            // SAFETY: kill(2) with signal 0 only asks whether the group is there.
            while unsafe { libc::kill(group, 0) } == 0 && Instant::now() < until {
                _ = self.child.try_wait();
                std::thread::sleep(Duration::from_millis(20));
            }
            // SAFETY: as above: the bus's own group.
            unsafe { libc::kill(group, libc::SIGKILL) };
        }
        _ = self.child.kill();
        _ = self.child.wait();
        // Killed, it leaves its socket (`unix:path=…,guid=…`).
        let path = self.address.split([':', ',']).find_map(|kv| kv.strip_prefix("path="));
        if let Some(p) = path {
            _ = std::fs::remove_file(p);
        }
    }
}

/// Start a private D-Bus session (none without `dbus-daemon`). What it
/// starts on demand (a portal asked for the colour scheme, at-spi) sees
/// `display` (a nested display and its cookie) or no display at all, never
/// the person's: a helper there would hold one of its X clients.
pub fn bus(display: Option<(&str, &Path)>) -> Option<Bus> {
    bus_with(display, |_| {})
}

fn bus_with(display: Option<(&str, &Path)>, more: impl FnOnce(&mut Command)) -> Option<Bus> {
    let mut cmd = Command::new("dbus-daemon");
    cmd.args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    match display {
        Some((name, auth)) => cmd.env("DISPLAY", name).env("XAUTHORITY", auth),
        None => cmd.env_remove("DISPLAY").env_remove("XAUTHORITY"),
    };
    more(&mut cmd);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(target_os = "linux")]
    // SAFETY: only prctl between fork and exec (async-signal-safe).
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut cmd, || {
            match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            }
        });
    }
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut line = String::new();
    _ = std::io::BufReader::new(child.stdout.take()?).read_line(&mut line);
    let bus = Bus { address: line.trim().into(), child };
    (!bus.address.is_empty()).then_some(bus)
}

/// A session bus no one listens on: unset, the person's would be found
/// (`$XDG_RUNTIME_DIR/bus`).
const NO_BUS: &str = "unix:path=/nonexistent/aio-no-bus";

/// Put `cmd` on the private bus `bus` (none: on no session bus at all,
/// rather than the person's).
pub fn on_bus(cmd: &mut Command, bus: Option<&Bus>) {
    match bus {
        Some(b) => cmd.env("DBUS_SESSION_BUS_ADDRESS", &b.address),
        None => cmd.env("DBUS_SESSION_BUS_ADDRESS", NO_BUS),
    };
}

/// A contained run: nothing it opens reaches the person's browser.
pub fn contain(cmd: &mut Command) {
    cmd.env("AIORT_NO_OPEN", "1");
}

/// A display started here, with its own access cookie and private D-Bus:
/// all stopped and removed when dropped. Handed to the app (`ax start`), the
/// display ends by itself once its last window is gone (`-terminate`); held
/// for a whole run (`ax dev`, which restarts the app on it), it ends with
/// its holder (Linux: even when that is killed).
pub struct Nested {
    pub name: String,
    n: u32,
    pub auth: PathBuf,
    pub bus: Option<Bus>,
    child: Child,
    /// A held display's cookie, removed by a signal that ends ax (a handed
    /// one's outlives ax: the app still connects with it).
    named: Option<usize>,
}

impl Nested {
    /// Put `cmd`'s windows here, contained (`inherited`: the caller's own
    /// `AIORT_ELECTRON_ARGS`, kept after the GPU's so they still win; `gpu`:
    /// WebGL on the GPU where there is one, the app as people see it (a
    /// run that measures the app keeps SwiftShader: ~70 MB leaner, and
    /// its numbers the same on every machine)).
    pub fn onto(&self, cmd: &mut Command, inherited: Option<&str>, gpu: bool) {
        onto(cmd, Some(&self.name));
        contain(cmd);
        on_bus(cmd, self.bus.as_ref());
        let gpu = nested_gpu_args(gpu);
        let args = [Some(gpu.as_str()), inherited.map(str::trim).filter(|a| !a.is_empty())];
        cmd.env("XAUTHORITY", &self.auth)
            .env("AIORT_ELECTRON_ARGS", args.into_iter().flatten().collect::<Vec<_>>().join(" "));
    }
}

impl Drop for Nested {
    fn drop(&mut self) {
        // SIGTERM first: an X server removes its socket and lock only then.
        if self.child.try_wait().ok().flatten().is_none() {
            _ = Command::new("kill").arg("-TERM").arg(self.child.id().to_string()).status();
        }
        let until = Instant::now() + Duration::from_secs(5);
        while self.child.try_wait().ok().flatten().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        _ = self.child.kill();
        _ = self.child.wait();
        // Its socket and lock only while they are still its server's: once
        // that ended by itself (`-terminate`) the number may be another's.
        let lock = format!("/tmp/.X{}-lock", self.n);
        if std::fs::read_to_string(&lock).is_ok_and(|l| ours(&l, self.child.id())) {
            _ = std::fs::remove_file(format!("/tmp/.X11-unix/X{}", self.n));
            _ = std::fs::remove_file(&lock);
        }
        crate::hotpatch::cargo_out::keep_on_exit(self.named);
        _ = std::fs::remove_file(&self.auth);
    }
}

impl Nested {
    /// What an app's start record keeps of a display handed to it, for
    /// [`end_handed`].
    pub fn handed(&self) -> serde_json::Value {
        serde_json::json!({ "n": self.n, "pid": self.child.id() })
    }
}

/// End the display an app was handed (`of`: its [`Nested::handed`]), once
/// the app is gone: it ends by itself with its last window, but never when
/// the app opened none. Only while its number is still that server's.
pub fn end_handed(of: &serde_json::Value) {
    let (Some(n), Some(pid)) = (of["n"].as_u64(), of["pid"].as_u64().and_then(|p| u32::try_from(p).ok())) else {
        return;
    };
    if std::fs::read_to_string(format!("/tmp/.X{n}-lock")).is_ok_and(|l| ours(&l, pid)) {
        _ = Command::new("kill").arg("-TERM").arg(pid.to_string()).stderr(Stdio::null()).status();
    }
}

/// Whether an X lock file's text (the server's pid) names `pid` (pure).
fn ours(lock: &str, pid: u32) -> bool {
    lock.trim().parse() == Ok(pid)
}

/// A fresh cookie for display `n`, in a file only this user can read (its
/// own name: two displays of one process never share one).
fn cookie_file(n: u32) -> Result<PathBuf, String> {
    static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let mut cookie = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").map_err(|e| e.to_string())?, &mut cookie)
        .map_err(|e| e.to_string())?;
    let k = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("aio-display-{n}-{}-{k}.auth", std::process::id()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(
        &mut o.open(&file).map_err(|e| format!("{}: {e}", file.display()))?,
        &xauthority(n, &cookie),
    )
    .map_err(|e| e.to_string())?;
    Ok(file)
}

/// Remove the cookies in `dir` of displays that no longer run (`running`),
/// made over a minute ago (one just made is for a server still starting):
/// a display handed to an app (`ax start`) keeps its cookie as long as the
/// app may still connect, so nothing removed it when that display ended.
fn sweep(dir: &Path, running: impl Fn(u32) -> bool) {
    let old = |e: &std::fs::DirEntry| {
        e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_secs(60)))
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let n = name
            .to_str()
            .and_then(|f| f.strip_prefix("aio-display-")?.strip_suffix(".auth")?.split('-').next()?.parse().ok());
        if n.is_some_and(|n| !running(n)) && old(&e) {
            _ = std::fs::remove_file(e.path());
        }
    }
}

/// The display servers to try, in order (pure): `visible` with a desktop
/// to show it on prefers Xephyr (a window there that holds the app's),
/// else Xvfb (seen by no one); Xephyr needs that desktop, Xvfb nothing.
pub fn servers(visible: bool, desktop: bool, xephyr: bool, xvfb: bool) -> Vec<&'static str> {
    let mut v = Vec::new();
    if visible && desktop && xephyr {
        v.push("Xephyr");
    }
    if xvfb {
        v.push("Xvfb");
    }
    v
}

/// Start a nested display: the first of [`servers`] that comes up, `held`
/// by this process (see [`Nested`]).
pub fn start(visible: bool, held: bool) -> Result<Nested, String> {
    // One at a time in this process: two starts would pick the same free
    // number before either server took it.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE.lock().unwrap_or_else(|e| e.into_inner());
    sweep_gone();
    let all = servers(visible, desktop(), on_path("Xephyr"), on_path("Xvfb"));
    let mut why = Vec::new();
    for s in &all {
        // Another ax may take the number between the look and the start: the
        // server whose number is taken ends at once, and the next one is tried.
        let mut tried = start_one(s, held);
        for _ in 0..10 {
            match tried {
                Err((_, true)) => tried = start_one(s, held),
                _ => break,
            }
        }
        match tried {
            Ok(n) => return Ok(n),
            Err((e, _)) => why.push(format!("{s}: {e}")),
        }
    }
    Err(match (all.is_empty(), visible && on_path("Xephyr")) {
        (true, true) => "Xephyr needs a desktop (DISPLAY) to show on and there is none; no Xvfb either".into(),
        (true, false) => "no Xvfb (or Xephyr) to nest in".into(),
        (false, _) => why.join("; "),
    })
}

/// `server` on the first free number; why it didn't start, and whether it
/// ended by itself (the number taken meanwhile, most likely).
fn start_one(server: &str, held: bool) -> Result<Nested, (String, bool)> {
    let n = crate::smoke::free_display(|n| {
        Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() || Path::new(&format!("/tmp/.X{n}-lock")).exists()
    })
    .ok_or(("no free display number".to_string(), false))?;
    let name = format!(":{n}");
    let mut cmd = Command::new(server);
    match server {
        "Xephyr" => cmd.args([&name, "-screen", "1280x800", "-no-host-grab"]),
        _ => cmd.args([&name, "-screen", "0", "1280x800x24"]),
    };
    if !held {
        cmd.arg("-terminate");
    }
    #[cfg(target_os = "linux")]
    if held {
        // SAFETY: only prctl between fork and exec (async-signal-safe).
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            });
        }
    }
    let auth = cookie_file(n).map_err(|e| (e, false))?;
    let named = if held { crate::hotpatch::cargo_out::remove_on_exit(&auth) } else { None };
    cmd.args(["-nolisten", "tcp", "-auth"]).arg(&auth);
    let child = match cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(c) => c,
        Err(e) => {
            crate::hotpatch::cargo_out::keep_on_exit(named);
            _ = std::fs::remove_file(&auth);
            return Err((e.to_string(), false));
        }
    };
    // A handed display has no bus: it would outlive the app.
    let bus = if held { bus(Some((&name, &auth))) } else { None };
    let mut nested = Nested { name: name.clone(), n, auth, bus, child, named };
    let (sock, lock) = (format!("/tmp/.X11-unix/X{n}"), format!("/tmp/.X{n}-lock"));
    let until = Instant::now() + Duration::from_secs(30);
    // Up once the socket is there and its number this server's: another's
    // (two ax that looked at once) would be its display, its cookie not ours.
    while !(Path::new(&sock).exists() && std::fs::read_to_string(&lock).is_ok_and(|l| ours(&l, nested.child.id()))) {
        if let Ok(Some(s)) = nested.child.try_wait() {
            return Err((format!("display {name} ended at once ({s})"), true));
        }
        if Instant::now() > until {
            return Err((format!("display {name} did not start"), false));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(nested)
}

/// The nested display a run that chose [`Choice::Nested`] puts its window
/// on (`who` says it). `isolated` asked for: none is an error, never the
/// person's screen; `auto`: none says so and the window opens where it
/// always did. `held`: see [`Nested`].
pub fn nest(asked: Option<&str>, who: &str, held: bool) -> Result<Option<Nested>, String> {
    match start(true, held) {
        Ok(n) => {
            eprintln!("{who}: the app's window is on the nested display {} (--display current: yours)", n.name);
            Ok(Some(n))
        }
        Err(e) if asked == Some("isolated") => Err(format!(
            "--display isolated: no nested display ({e}); install Xvfb (ax setup --check says how), \
             or name one you run with --display :N"
        )),
        Err(e) if !desktop() => {
            eprintln!(
                "{who}: no nested display ({e}) and no desktop: the window can't open; install Xvfb (ax setup --check says how)"
            );
            Ok(None)
        }
        Err(e) => {
            eprintln!("{who}: no nested display ({e}): the window opens on yours");
            Ok(None)
        }
    }
}

/// Whether there is a person's desktop here to keep windows off.
pub fn desktop() -> bool {
    cfg!(all(unix, not(target_os = "macos")))
        && ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()))
}

/// Put `cmd`'s windows on `display` (none: leave it as it is).
pub fn onto(cmd: &mut Command, display: Option<&str>) {
    if let Some(d) = display {
        cmd.env("DISPLAY", d).env_remove("WAYLAND_DISPLAY");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_is_ours_only_when_it_names_our_server() {
        assert!(ours("      4242\n", 4242));
        assert!(!ours("      4243\n", 4242), "the number is another server's now");
        assert!(!ours("", 4242));
    }

    #[test]
    fn the_cookies_of_displays_that_ended_are_swept_and_no_other_file() {
        let d = tempfile::tempdir().unwrap();
        let made = |f: &str, ago: u64| {
            let file = std::fs::File::create(d.path().join(f)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(ago)).unwrap();
        };
        for f in [
            "aio-display-91-7-0.auth",
            "aio-display-92-7-1.auth",
            "aio-display-93-8.auth",
            "aio-display-x.auth",
            "notes.auth",
        ] {
            made(f, 120);
        }
        made("aio-display-94-9-0.auth", 1);
        sweep(d.path(), |n| n == 92);
        let mut left: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        let kept = ["aio-display-92-7-1.auth", "aio-display-94-9-0.auth", "aio-display-x.auth", "notes.auth"];
        assert_eq!(left, kept, "an ended display's cookie goes; a running or just made one stays");
    }

    #[test]
    fn only_a_caller_with_no_terminal_is_nested_by_itself() {
        // A person at a terminal keeps their desktop; an agent is contained.
        assert_eq!(choose(None, true, true), Ok(Choice::Current));
        assert_eq!(choose(None, false, true), Ok(Choice::Nested));
        // No desktop to protect: nothing to nest, but on Linux nothing to show on either.
        let none = || if cfg!(all(unix, not(target_os = "macos"))) { Choice::Nested } else { Choice::Current };
        assert_eq!(choose(None, false, false), Ok(none()));
        assert_eq!(choose(None, true, false), Ok(none()), "a terminal with no display (ssh) too");
        assert_eq!(choose(Some("isolated"), true, true), Ok(Choice::Nested));
        assert_eq!(choose(Some("current"), false, true), Ok(Choice::Current));
        assert_eq!(choose(Some(":7"), false, true), Ok(Choice::Named(":7".into())));
        assert_eq!(choose(Some(":7.0"), true, true), Ok(Choice::Named(":7.0".into())));
        assert!(choose(Some("elsewhere"), true, true).unwrap_err().contains("auto, isolated, current or :N"));
        assert!(choose(Some(":x"), true, true).is_err());
    }

    #[test]
    fn xephyr_only_with_a_desktop_to_show_it_on_else_xvfb() {
        assert_eq!(servers(true, true, true, true), ["Xephyr", "Xvfb"], "Xvfb when Xephyr can't start");
        assert_eq!(servers(true, false, true, true), ["Xvfb"], "no DISPLAY: Xephyr has nothing to show on");
        assert!(servers(true, false, true, false).is_empty());
        assert_eq!(servers(false, true, true, true), ["Xvfb"], "seen by no one");
    }

    /// Headless only (Xvfb, never a window on a screen); skipped without it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_nested_display_starts_and_goes_away_with_its_holder() {
        if !on_path("Xvfb") {
            return;
        }
        let d = start(false, false).unwrap();
        let (sock, lock) = (format!("/tmp/.X11-unix/X{}", d.n), format!("/tmp/.X{}-lock", d.n));
        let pid = d.child.id();
        let held = || std::fs::read_to_string(&lock).is_ok_and(|l| ours(&l, pid));
        assert!(Path::new(&sock).exists() && held());
        drop(d);
        // Its number may be the next ax's by now: only its own must be gone.
        // The server unlinks its socket and lock as it exits: wait for both
        // to go (or for another server's lock to take the number).
        let until = Instant::now() + Duration::from_secs(5);
        while held() || (Path::new(&sock).exists() && !Path::new(&lock).exists()) {
            assert!(Instant::now() < until, "nothing left behind");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A handed display no window ever opened on ends with its app, and one
    /// whose number is another server's by now is left alone.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_handed_display_with_no_window_is_ended_once_its_app_is_gone() {
        if !on_path("Xvfb") {
            return;
        }
        let mut d = start(false, false).unwrap();
        let of = d.handed();
        end_handed(&serde_json::json!({ "n": d.n, "pid": std::process::id() }));
        end_handed(&serde_json::Value::Null);
        std::thread::sleep(Duration::from_millis(200));
        assert!(d.child.try_wait().unwrap().is_none(), "another's number");
        end_handed(&of);
        let until = Instant::now() + Duration::from_secs(10);
        while d.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "still up");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Several ax start one at once: each gets a display of its own.
    #[cfg(target_os = "linux")]
    #[test]
    fn displays_started_at_once_by_several_processes_are_each_their_own() {
        if !on_path("Xvfb") {
            return;
        }
        // As other processes do: without `start`'s turn of this one.
        let all: Vec<_> = (0..6)
            .map(|_| {
                std::thread::spawn(|| (0..20).find_map(|_| start_one("Xvfb", false).ok()).expect("one in 20 tries"))
            })
            .collect();
        let all: Vec<Nested> = all.into_iter().map(|t| t.join().unwrap()).collect();
        let numbers: std::collections::BTreeSet<u32> = all.iter().map(|d| d.n).collect();
        assert_eq!(numbers.len(), 6, "{numbers:?}");
    }

    /// `ax dev` restarts the app on its display: a held one outlives its
    /// last window, a handed one doesn't. Headless only; skipped without Xvfb.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_held_display_outlives_its_last_window() {
        if !on_path("Xvfb") || !on_path("xdpyinfo") {
            return;
        }
        for held in [true, false] {
            let mut d = start(false, held).unwrap();
            let window = Command::new("xdpyinfo").env("DISPLAY", &d.name).env("XAUTHORITY", &d.auth).output();
            assert!(window.unwrap().status.success());
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(d.child.try_wait().unwrap().is_none(), held, "held {held}");
        }
    }

    #[test]
    fn a_cookie_record_is_what_libxau_reads() {
        let c = [7u8; 16];
        let r = xauthority(91, &c);
        let mut want = vec![0xff, 0xff, 0, 0, 0, 2, b'9', b'1', 0, 18];
        want.extend(b"MIT-MAGIC-COOKIE-1");
        want.extend([0, 16]);
        want.extend(c);
        assert_eq!(r, want);
    }

    /// Headless only (Xvfb), and its cookie works: `xdpyinfo` with it gets
    /// in, without it is refused. Skipped without the tools.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_nested_display_lets_in_only_its_cookie_and_has_its_own_bus() {
        if !on_path("Xvfb") || !on_path("xdpyinfo") {
            return;
        }
        let d = start(false, false).unwrap();
        let reach = |auth: Option<&Path>| {
            let mut c = Command::new("xdpyinfo");
            c.env("DISPLAY", &d.name).env_remove("XAUTHORITY").stdout(Stdio::null()).stderr(Stdio::null());
            if let Some(a) = auth {
                c.env("XAUTHORITY", a);
            }
            c.status().is_ok_and(|s| s.success())
        };
        assert!(reach(Some(&d.auth)), "the cookie gets in");
        assert!(!reach(Some(Path::new("/nonexistent"))), "nothing else does");
        let mut c = Command::new("true");
        d.onto(&mut c, Some(" --lang=de "), false);
        let env: std::collections::BTreeMap<_, _> = c
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned())))
            .collect();
        assert_eq!(
            env["AIORT_ELECTRON_ARGS"].as_deref(),
            Some(&*format!("{} --lang=de", nested_gpu_args(false))),
            "the caller's win"
        );
        assert_eq!(env["AIORT_NO_OPEN"].as_deref(), Some("1"));
        if let Some(b) = &d.bus {
            assert_eq!(env["DBUS_SESSION_BUS_ADDRESS"].as_deref(), Some(b.address.as_str()));
            assert_ne!(
                std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref(),
                Some(b.address.as_str()),
                "not the person's"
            );
        }
        let auth = d.auth.clone();
        drop(d);
        assert!(!auth.exists(), "the cookie goes with it");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_private_bus_answers_and_goes_away_with_its_holder() {
        if !on_path("dbus-daemon") || !on_path("dbus-send") {
            return;
        }
        let b = bus(None).unwrap();
        assert_ne!(std::env::var("DBUS_SESSION_BUS_ADDRESS").ok(), Some(b.address.clone()), "not the person's");
        let names = Command::new("dbus-send")
            .arg(format!("--bus={}", b.address))
            .args(["--print-reply", "--dest=org.freedesktop.DBus", "/", "org.freedesktop.DBus.ListNames"])
            .output()
            .unwrap();
        assert!(names.status.success(), "{}", String::from_utf8_lossy(&names.stderr));
        let pid = b.child.id();
        let sock = b.address.split([':', ',']).find_map(|kv| kv.strip_prefix("path=")).map(PathBuf::from);
        drop(b);
        assert!(!Path::new(&format!("/proc/{pid}")).exists(), "nothing left behind");
        assert!(sock.is_none_or(|s| !s.exists()), "its socket neither");
    }

    /// What the bus starts on demand goes with it, and sees no person's
    /// display: a service of its own (`sleep`), activated, then the bus dropped.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_private_bus_takes_what_it_started_along_and_never_shows_it_the_persons_display() {
        if !on_path("dbus-daemon") || !on_path("dbus-send") {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let services = d.path().join("dbus-1/services");
        std::fs::create_dir_all(&services).unwrap();
        let svc = "[D-BUS Service]\nName=org.aio.Sleeper\nExec=/bin/sleep 600\n";
        std::fs::write(services.join("org.aio.Sleeper.service"), svc).unwrap();
        let b = bus_with(Some((":95", Path::new("/nonexistent/auth"))), |c| {
            c.env("XDG_DATA_DIRS", d.path());
        })
        .unwrap();
        // Activation times out (`sleep` never takes the name), but it runs.
        _ = Command::new("dbus-send")
            .arg(format!("--bus={}", b.address))
            .args(["--reply-timeout=300", "--print-reply", "--dest=org.freedesktop.DBus", "/"])
            .args(["org.freedesktop.DBus.StartServiceByName", "string:org.aio.Sleeper", "uint32:0"])
            .output();
        let group = b.child.id().to_string();
        let started: Vec<String> = std::fs::read_dir("/proc")
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|p| p.bytes().all(|c| c.is_ascii_digit()) && *p != group)
            .filter(|p| {
                let stat = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default();
                stat.rsplit_once(") ").and_then(|(_, r)| r.split(' ').nth(2)) == Some(group.as_str())
            })
            .collect();
        let comm = |p: &String| std::fs::read_to_string(format!("/proc/{p}/comm")).unwrap_or_default();
        let sleeper = started.iter().find(|p| comm(p).trim() == "sleep").expect("the service it started, in its group");
        let env = std::fs::read(format!("/proc/{sleeper}/environ")).unwrap();
        let env: Vec<&[u8]> = env.split(|c| *c == 0).collect();
        assert!(env.contains(&&b"DISPLAY=:95"[..]), "the nested display, never the person's");
        assert!(!env.iter().any(|v| v.starts_with(b"WAYLAND_DISPLAY=")));
        drop(b);
        for p in &started {
            let st = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default();
            assert!(st.is_empty() || st.contains(") Z "), "{p} outlived its bus");
        }
    }

    #[test]
    fn a_contained_run_is_on_a_private_bus_or_none() {
        let mut c = Command::new("true");
        on_bus(&mut c, None);
        contain(&mut c);
        let env: Vec<_> = c.get_envs().map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned()))).collect();
        assert!(env.contains(&("DBUS_SESSION_BUS_ADDRESS".into(), Some(NO_BUS.into()))), "never the person's");
        assert!(env.contains(&("AIORT_NO_OPEN".into(), Some("1".into()))));
    }

    #[test]
    fn a_window_goes_onto_the_display_chosen() {
        let mut c = Command::new("true");
        onto(&mut c, Some(":91"));
        let envs: Vec<_> = c.get_envs().map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned()))).collect();
        assert!(envs.contains(&("DISPLAY".into(), Some(":91".into()))));
        assert!(envs.contains(&("WAYLAND_DISPLAY".into(), None)), "no way around it through Wayland");
        let mut c = Command::new("true");
        onto(&mut c, None);
        assert_eq!(c.get_envs().count(), 0);
    }
}
