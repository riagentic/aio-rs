// The browser `TestUi` draws in: the pinned Electron runtime (the engine
// the app's window runs), headless, a hidden page per TestUi. It runs
// `electron.js` from a folder of its own (removed when it quits), kept
// warm between test runs ([`warm`]): one per user, runtime, flags and test
// page, each test process its client on a socket in a folder only the user
// may enter (a named pipe only the user may open, on Windows), quitting
// after 5 minutes with none. With `AIO_TEST_WARM=0`, or none to be had,
// one per test binary, driven over its stdin and stdout: the test process
// ending closes its stdin, which quits it. No port is opened either way.
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// How long the browser may take to start, or to answer one call (a cold
/// start on a loaded machine): `AIO_TEST_TIMEOUT` seconds, else 30.
fn wait() -> Duration {
    static WAIT: OnceLock<Duration> = OnceLock::new();
    *WAIT.get_or_init(|| {
        let secs = std::env::var("AIO_TEST_TIMEOUT").ok().and_then(|s| s.trim().parse().ok()).filter(|s| *s > 0);
        Duration::from_secs(secs.unwrap_or(30))
    })
}

/// How many test pages this machine's tests may have open at once:
/// `AIO_TEST_JOBS` (`ax test --jobs`), else the CPUs free as the first
/// opens, at least a quarter of this process's ([`floor`]; `again`: looked
/// at anew, for a test that waits: a machine that went quiet allows more).
/// A page draws on the CPU (WebGL too): more at once than there is
/// CPU for left each waiting past [`wait`] for a frame (an app's 3D
/// pages at a load of 90 on 32 cores: 6 of 14 tests failed, none one at a time).
fn jobs(again: bool) -> usize {
    static ASKED: OnceLock<Option<usize>> = OnceLock::new();
    static FREE: AtomicUsize = AtomicUsize::new(0);
    let asked = || std::env::var("AIO_TEST_JOBS").ok().and_then(|s| s.trim().parse().ok()).filter(|n| *n > 0);
    if let Some(n) = *ASKED.get_or_init(asked) {
        return n;
    }
    if again || FREE.load(Ordering::SeqCst) == 0 {
        FREE.fetch_max(floor(super::free_cpus(), cpus()), Ordering::SeqCst);
    }
    FREE.load(Ordering::SeqCst)
}

/// This process's CPUs.
fn cpus() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// The pages at once with `free` of `cpus` idle (pure): a busy machine
/// still shares its CPUs out, so a quarter of them is no overload, where
/// one page at a time made a whole suite crawl.
fn floor(free: usize, cpus: usize) -> usize {
    free.max(cpus / 4).max(1)
}

/// The pages this process has open now.
static OPEN: AtomicU64 = AtomicU64::new(0);

thread_local!(static TURNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// The turns this process holds, and its tests waiting for one.
static HELD: AtomicUsize = AtomicUsize::new(0);
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// A wait for a turn is told after this long, then every [`AGAIN`].
const SAY: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_secs(30);

/// A turn to have pages open: one of [`jobs`] lock files that every test
/// process of this machine shares (in the temp dir), held until dropped (a
/// process that dies lets go of its own). A test's second page shares its
/// first's turn, on a thread it started too: one test never waits for itself.
struct Turn {
    held: Option<std::fs::File>,
}

impl Turn {
    fn take() -> Self {
        Self::take_in(&std::env::temp_dir().join("aio-test-turns"), &jobs, SAY, &mut std::io::stderr())
    }

    /// `jobs(again)`: how many turns there are; a wait longer than `say` is
    /// told to `to` (the real stderr: the test harness keeps a test's own
    /// output until it ends, which a test that waits doesn't).
    fn take_in(dir: &std::path::Path, jobs: &dyn Fn(bool) -> usize, say: Duration, to: &mut dyn Write) -> Self {
        // A thread with no name is one a test started (the harness names
        // its own by their test): it goes on with the turn its process has.
        let shares = || std::thread::current().name().is_none() && HELD.load(Ordering::SeqCst) > 0;
        if TURNS.replace(TURNS.get() + 1) > 0 || shares() {
            return Self { held: None };
        }
        let since = Instant::now();
        WAITING.fetch_add(1, Ordering::SeqCst);
        // One thread of this process looks at a time; the rest wait here
        // for their turn to look, using no CPU.
        static LOOKING: Mutex<()> = Mutex::new(());
        let _looking = lock(&LOOKING);
        _ = std::fs::create_dir_all(dir);
        let open = |i: usize| {
            std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(i.to_string()))
        };
        let (mut allowed, mut next) = (jobs(false), say.max(since.elapsed()));
        let held = 'turn: loop {
            if shares() {
                break None;
            }
            // From the last down: a process that allows itself fewer (it
            // started on a busier machine) looks only at the first ones.
            for i in (0..allowed).rev() {
                match open(i) {
                    Ok(mut f) if f.try_lock().is_ok() => {
                        // Whose it is, for who waits.
                        _ = f.set_len(0).and_then(|_| f.write_all(me().as_bytes()));
                        break 'turn Some(f);
                    }
                    // No lock file to be had (a read-only temp dir): no turns.
                    Err(_) => break 'turn None,
                    Ok(_) => {}
                }
            }
            if since.elapsed() >= next {
                allowed = allowed.max(jobs(true));
                // A name left by one that is gone: an older aio-rs's test holds it, which says none.
                let there = |b: &String| {
                    let pid = b.rsplit_once("(pid ").and_then(|(_, p)| p.trim_end_matches(')').parse().ok());
                    pid.is_some_and(|p| crate::lifecycle::started(p).is_some())
                };
                let by = (0..allowed).map(|i| std::fs::read_to_string(dir.join(i.to_string())).unwrap_or_default());
                let by = by.map(|b| if there(&b) { b } else { "other tests".into() }).collect();
                let test = std::thread::current().name().unwrap_or("a test").to_string();
                let behind = WAITING.load(Ordering::SeqCst) - 1;
                _ = writeln!(to, "{}", waits(&test, since.elapsed(), allowed, by, behind, &busy()));
                next = since.elapsed() + AGAIN;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        WAITING.fetch_sub(1, Ordering::SeqCst);
        HELD.fetch_add(usize::from(held.is_some()), Ordering::SeqCst);
        Self { held }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TURNS.set(TURNS.get().saturating_sub(1));
        HELD.fetch_sub(usize::from(self.held.is_some()), Ordering::SeqCst);
    }
}

/// This test binary, as a turn it holds names it.
fn me() -> String {
    let exe = std::env::current_exe().ok().and_then(|e| e.file_stem().map(|s| s.to_string_lossy().into_owned()));
    format!("{} (pid {})", exe.unwrap_or_else(|| "a test binary".into()), std::process::id())
}

/// What a test waiting for a turn says (pure): `by`, who holds each.
fn waits(test: &str, waited: Duration, jobs: usize, mut by: Vec<String>, behind: usize, busy: &str) -> String {
    let mine = by.iter().all(|b| *b == me());
    by.sort();
    by.dedup();
    let mut by: Vec<&str> = by.iter().map(|b| if *b == me() { "this test binary" } else { b.as_str() }).collect();
    by.sort();
    let own = match mine && behind == 0 {
        true => "; a test whose own named thread opens a second TestUi waits for itself: leave that thread unnamed",
        false => "",
    };
    format!(
        "[TestUi] {test} has waited {}s for its turn: this machine's tests may have {jobs} pages open at once, and {} has them \
         ({behind} more tests of this binary wait too{busy}); more at once: ax test --jobs {n}, or AIO_TEST_JOBS={n}{own}",
        waited.as_secs(),
        by.join(", "),
        n = jobs * 2
    )
}

/// How busy the machine is, where it can be told.
fn busy() -> String {
    super::load().map_or(String::new(), |l| format!(", load {l:.0} on {} CPUs", cpus()))
}

/// Why a call may have gone unanswered, and what to do (pure).
fn unanswered(wait: Duration, open: u64, jobs: usize, load: &str) -> String {
    format!(
        "the test browser did not answer in {wait:?} ({open} pages of this test binary open at once, {jobs} allowed on this machine{load}): \
         fewer at once (ax test --jobs 1, or AIO_TEST_JOBS=1) or a longer wait (AIO_TEST_TIMEOUT=60, in seconds)"
    )
}

/// How long a browser may take to answer that it is there.
const PING: Duration = Duration::from_secs(5);

/// Lines of the browser's own stderr kept, for a failure to show.
const TAIL: usize = 20;

type Answer = Result<Value, String>;

/// What a page asked of a host a test answers ([`super::ui::Mount::fetch`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub method: String,
    pub url: String,
    /// A POST's or PUT's body; empty for none.
    pub body: String,
}

/// A test's answer to one of those requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    pub status: u16,
    /// Its `Content-Type`.
    pub kind: String,
    pub body: Vec<u8>,
}

impl Answered {
    pub fn new(status: u16, kind: &str, body: impl Into<Vec<u8>>) -> Self {
        Self { status, kind: kind.into(), body: body.into() }
    }
}

/// A test's answers to the page's requests to one host.
pub(crate) type Stub = Arc<dyn Fn(&Asked) -> Answered + Send + Sync>;
/// A page's answered hosts, and the browser it is in.
type Stubs = (std::sync::Weak<Browser>, Vec<(String, Stub)>);
/// Shared by the caller and the reader thread, per call or page id.
type ById<T> = Arc<Mutex<HashMap<u64, T>>>;

pub(crate) struct Browser {
    stdin: Mutex<Box<dyn Write + Send>>,
    asks: ById<mpsc::Sender<Answer>>,
    /// Each page's warnings and errors, newest last.
    console: ById<Vec<String>>,
    /// Each page's requests to the network, refused, not taken yet.
    refused: ById<Vec<String>>,
    /// Each page's exceptions nothing caught, not taken yet.
    threw: ById<Vec<String>>,
    /// Each page's answered hosts, with their answers.
    stubs: ById<Stubs>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    next: AtomicU64,
    /// It is gone, or answers nothing any more: the next page asks for another.
    dead: Arc<AtomicBool>,
    /// A warm one's: this process uses it, so no other ends it ([`warm`]).
    used: Mutex<Option<std::fs::File>>,
    /// The process it is, when this test started it for itself (a warm one is its own).
    _child: Option<Arc<Mutex<std::process::Child>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The runtime to drive: `AIORT_RUNTIME` (a runtime folder, as for an
/// app), else the pinned version in the shared store.
fn runtime() -> PathBuf {
    let dir = match std::env::var_os("AIORT_RUNTIME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => crate::paths::electron_pinned(),
    };
    crate::paths::electron_exe_for(std::env::consts::OS, &dir)
}

/// The flags the browser starts with (pure): no sandbox (it shows only
/// the test page), WebGL drawn on the CPU by SwiftShader (a canvas app's
/// 3D is tested and shot as it draws, the same pixels on every machine;
/// Linux with `AIORT_GPU=hardware`: on its GPU, `gpu` the switches) but
/// the page composited in software (through SwiftShader every test ran
/// about 10 times slower: an app's suite 6 s → 73 s), frames as fast as
/// they are drawn, not at a screen's pace (a hidden
/// window otherwise draws about once a second; measured with 30 pages at
/// once: 2.6 ms to a frame), at 1 CSS pixel to a device pixel on every
/// host (a Retina Mac's window is otherwise 2×: shots, wheel steps and
/// zoom differ), and on Linux no display at all. On macOS WebGL is
/// ANGLE's Metal, which every Mac has: the runtime's SwiftShader makes no
/// WebGL context there ("BindToCurrentSequence failed").
fn flags(os: &str, gpu: &[&'static str]) -> Vec<&'static str> {
    let mut f = vec![
        "--no-sandbox",
        "--disable-gpu-compositing",
        "--disable-gpu-vsync",
        "--disable-frame-rate-limit",
        // Hidden test windows keep their process's priority and timers.
        "--disable-renderer-backgrounding",
        "--disable-background-timer-throttling",
        "--disable-backgrounding-occluded-windows",
        "--force-device-scale-factor=1",
    ];
    match os {
        "macos" => {}
        "linux" => f.extend(gpu),
        _ => f.extend(["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]),
    }
    if os == "linux" {
        f.push("--ozone-platform=headless");
    }
    f
}

/// This test binary's browser, started on first use, and anew once it is
/// gone or stuck (one test fails of it, not every test after); a machine
/// without the runtime fails the test, saying how to get it.
#[track_caller]
pub(crate) fn browser() -> Arc<Browser> {
    static ONE: Mutex<Option<Started>> = Mutex::new(None);
    let b = living(&mut lock(&ONE), || start(page()).map(Arc::new));
    b.unwrap_or_else(|e| panic!("{e}"))
}

type Started = Result<Arc<Browser>, String>;

/// The browser in `one`, started first where there is none or it is dead.
fn living(one: &mut Option<Started>, start: impl FnOnce() -> Started) -> Started {
    if one.as_ref().is_some_and(|b| b.as_ref().is_ok_and(|b| b.dead.load(Ordering::SeqCst))) {
        *one = None;
    }
    one.get_or_insert_with(start).clone()
}

/// The test page: the window's own body (`aio::page`) with the test's bridge.
fn page() -> String {
    let page = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>test</title></head><body>{}</body></html>"#,
        crate::page::body(&format!("{}\nwindow.__aioTest = {};", super::ui::BRIDGE, crate::ui::SURFACE_JS))
    );
    // Any image source: the test's own gate holds the page's requests
    // (`Mount::network`, `Mount::fetch`) and says each one it refuses.
    crate::page::sealed(&page, "'self'", &crate::page::media(None))
}

/// The start of each browser's folder name; the test process's pid follows.
const LEFT: &str = "aio-test-browser-";

/// The folder of a browser whose test process `name` (a folder's name) is
/// gone (pure, given `alive`): a browser quits when its test does.
fn stale(name: &str, alive: &dyn Fn(u32) -> bool) -> bool {
    let pid = name.strip_prefix(LEFT).and_then(|r| r.split('-').next()).and_then(|p| p.parse().ok());
    pid.is_some_and(|p| !alive(p))
}

/// Take away the folders of browsers that are gone: on Windows a browser
/// can't remove its own (its runtime still holds files in it as it exits).
/// One that outlived its test (stuck: its closed stdin quits it) is ended.
fn sweep(tmp: &std::path::Path) {
    let alive = |pid| crate::lifecycle::started(pid).is_some();
    for e in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_some_and(|n| stale(n, &alive)) {
            end(&e.path());
        }
    }
}

/// The file in a browser's folder that says which process it is.
const PID: &str = "pid";

/// Say in folder `dir` that browser `pid` runs from it: its pid and when
/// it started, so a number handed out again is never taken for it.
fn record(dir: &std::path::Path, pid: u32) {
    _ = std::fs::write(dir.join(PID), format!("{pid} {}", crate::lifecycle::started(pid).unwrap_or_default()));
}

/// The browser running from folder `dir`: its pid; `None`: gone.
fn running(dir: &std::path::Path) -> Option<u32> {
    let said = std::fs::read_to_string(dir.join(PID)).ok()?;
    let (pid, at) = said.split_once(' ')?;
    let pid = pid.parse().ok()?;
    crate::lifecycle::started(pid).filter(|s| s == at).map(|_| pid)
}

/// End the browser running from folder `dir`, if one is, and take the folder away.
fn end(dir: &std::path::Path) {
    if let Some(pid) = running(dir) {
        #[cfg(unix)]
        // SAFETY: kill(2) on a process this user's tests started, known by its start too.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
        #[cfg(windows)]
        let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).output();
        // Its files are let go as it ends.
        let until = Instant::now() + Duration::from_secs(2);
        while running(dir).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    _ = std::fs::remove_dir_all(dir);
}

/// Linux: keep the test browser and its pages from dumping a useful core
/// (RLIMIT_CORE=0 for a file core, and an empty coredump_filter for a piped
/// core such as systemd-coredump's, which ignores RLIMIT_CORE).
fn no_core_dumps(cmd: &mut std::process::Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `pre_exec` runs after fork and before exec; `setrlimit`,
        // `open`, `write` and `close` are async-signal-safe and touch only
        // this child's own state.
        unsafe {
            cmd.pre_exec(|| {
                let lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                _ = libc::setrlimit(libc::RLIMIT_CORE, &lim);
                let path = b"/proc/self/coredump_filter\0";
                let fd = libc::open(path.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC);
                if fd >= 0 {
                    _ = libc::write(fd, b"0\n".as_ptr().cast(), 2);
                    libc::close(fd);
                }
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}

fn start(page: String) -> Result<Browser, String> {
    let exe = runtime();
    if !exe.is_file() {
        return Err(format!(
            "[TestUi] UI tests draw in the Electron {} runtime the app's window runs, and there is none at {}: \
             `ax setup` fetches it once (as the app's first run does), or set AIORT_RUNTIME to a runtime folder",
            crate::paths::ELECTRON,
            exe.display()
        ));
    }
    let gpu = match std::env::var("AIORT_GPU") {
        Ok(g) if g.trim() == "hardware" => "hardware",
        _ => "software",
    };
    let args = flags(std::env::consts::OS, crate::gpu::switches(Some(gpu), crate::gpu::usable));
    if std::env::var("AIO_TEST_WARM").map_or(true, |v| v.trim() != "0") {
        match warm::connect(&warm::home(), &exe, &args, &page, warm::GREET) {
            Ok(b) => return Ok(b),
            Err(e) => eprintln!("[TestUi] no warm browser ({e}): one of this test's own"),
        }
    }
    let tmp = std::env::temp_dir();
    sweep(&tmp);
    let dir = tmp.join(format!("{LEFT}{}-{}", std::process::id(), crate::uuid_v4().simple()));
    let home = folder(&dir, &page)?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg(&dir)
        .args(&args)
        .envs(home)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    no_core_dumps(&mut cmd);
    let spawned = cmd.spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            _ = std::fs::remove_dir_all(&dir);
            return Err(format!("[TestUi] {} did not start: {e}", exe.display()));
        }
    };
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
        return Err("[TestUi] the browser's pipes".into());
    };
    record(&dir, child.id());
    super::leaks::ours(child.id());
    let child = Arc::new(Mutex::new(child));
    let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let t = tail.clone();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
            let mut t = lock(&t);
            if t.len() == TAIL {
                t.pop_front();
            }
            t.push_back(line);
        }
    });
    driven(Box::new(stdin), Box::new(stdout), Some(child.clone()), tail.clone(), wait()).inspect_err(|_| {
        _ = lock(&child).kill();
        _ = lock(&child).wait();
        _ = std::fs::remove_dir_all(&dir);
    })
}

/// The browser's folder at `dir`: its script, its test `page`, and a HOME
/// of its own in it (Chromium's NSS store, caches and crash settings never
/// reach the person's home: `TestBrowser`'s rule), whose variables it gives.
fn folder(dir: &std::path::Path, page: &str) -> Result<Vec<(String, String)>, String> {
    let files = [
        ("main.js", include_str!("electron.js")),
        ("package.json", r#"{"name":"aio-test-browser","main":"main.js"}"#),
        ("page.html", page),
    ];
    std::fs::create_dir_all(dir)
        .and_then(|_| files.iter().try_for_each(|(f, s)| std::fs::write(dir.join(f), s)))
        .map_err(|e| format!("[TestUi] {}: {e}", dir.display()))?;
    super::browser::own_home(dir, std::env::consts::OS, &|k| std::env::var(k).ok())
        .inspect_err(|_| _ = std::fs::remove_dir_all(dir))
}

/// A browser driven over `write` and `read` (its lines), once it says it
/// is ready (in `wait`, else it is none); `child`, the process when this test started it, `tail` what it
/// said last on stderr.
fn driven(
    write: Box<dyn Write + Send>,
    stdout: Box<dyn std::io::Read + Send>,
    child: Option<Arc<Mutex<std::process::Child>>>,
    tail: Arc<Mutex<VecDeque<String>>>,
    wait: Duration,
) -> Result<Browser, String> {
    let asks: ById<mpsc::Sender<Answer>> = Default::default();
    let (console, refused): (ById<Vec<String>>, ById<Vec<String>>) = Default::default();
    let threw: ById<Vec<String>> = Default::default();
    let stubs: ById<Stubs> = Default::default();
    let dead: Arc<AtomicBool> = Arc::default();
    let (ready, up) = mpsc::channel();
    let (a, c, t, gone, r) = (asks.clone(), console.clone(), tail.clone(), child.clone(), refused.clone());
    let (st, th, over) = (stubs.clone(), threw.clone(), dead.clone());
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
            if m["ready"] == true {
                _ = ready.send(());
            } else if let Some(id) = m["id"].as_u64() {
                let answer = match m["error"].as_str() {
                    Some(e) => Err(e.to_string()),
                    None => Ok(m["result"].clone()),
                };
                if let Some(to) = lock(&a).remove(&id) {
                    _ = to.send(answer);
                }
            } else if let (Some(p), Some(s)) = (m["page"].as_u64(), m["console"].as_str()) {
                lock(&c).entry(p).or_default().push(s.to_string());
            } else if let (Some(p), Some(u)) = (m["page"].as_u64(), m["refused"].as_str()) {
                lock(&r).entry(p).or_default().push(u.to_string());
            } else if let (Some(p), Some(t)) = (m["page"].as_u64(), m["threw"].as_str()) {
                lock(&th).entry(p).or_default().push(t.to_string());
            } else if let Some(p) = m["page"].as_u64().filter(|_| m["paused"].is_object()) {
                // None: a page that just closed.
                let Some((browser, ss)) = lock(&st).get(&p).cloned() else { continue };
                let host = host_of(m["paused"]["request"]["url"].as_str().unwrap_or_default());
                let stub = ss.into_iter().find(|(h, _)| *h == host).map(|(_, s)| s);
                // Off this thread: the answer is a call, and this thread reads its reply.
                let paused = m["paused"].clone();
                std::thread::spawn(move || browser.upgrade().map(|b| answer(&b, p, &paused, stub)));
            }
        }
        // It went: every call waiting fails, saying how and what it said last.
        over.store(true, Ordering::SeqCst);
        let code = gone.map_or("the warm browser closed its socket".into(), |gone| {
            (0..20)
                .find_map(|_| {
                    let s = lock(&gone).try_wait().ok().flatten();
                    s.is_none().then(|| std::thread::sleep(Duration::from_millis(50)));
                    s
                })
                .map_or("still running, its output closed".into(), |s| s.to_string())
        });
        let why = format!("the test browser exited ({code}): {}", Vec::from(lock(&t).clone()).join("\n"));
        lock(&a).drain().for_each(|(_, to)| _ = to.send(Err(why.clone())));
    });
    if up.recv_timeout(wait).is_err() {
        let said = Vec::from(lock(&tail).clone()).join("\n");
        return Err(format!("[TestUi] the browser did not come up in {wait:?}: {said}"));
    }
    Ok(Browser {
        stdin: Mutex::new(write),
        asks,
        console,
        refused,
        threw,
        stubs,
        stderr: tail,
        next: AtomicU64::new(0),
        dead,
        used: Mutex::new(None),
        _child: child,
    })
}

/// A browser kept warm between test runs: one per user and key (the
/// runtime, its flags, the test page and its script: another aio-rs or
/// runtime starts its own), serving each test process on a socket
/// (`<key>.sock` in `aio-test-browsers-<uid>` of the temp dir, a folder
/// only the user may enter) or, on Windows, a named pipe whose DACL admits
/// only the user (as an app's door's), checked before a byte is sent. It
/// quits after [`IDLE`] seconds with no test; a test's pages close when it
/// ends. One test at a time starts it (a lock in that folder).
///
/// One that is stuck is found by its silence (a healthy one greets a test
/// at once) and replaced. Each test process using a browser holds
/// `<key>.users` locked (shared, let go however the process ends), so one
/// that others still use is never ended: this process then starts its own.
mod warm {
    use super::{Browser, driven, end, record, running};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    /// Seconds a warm browser waits for the next test before it quits.
    pub(super) const IDLE: u64 = 300;

    /// How long one may take to greet a test: its main loop's turn, some
    /// milliseconds on a quiet machine.
    pub(super) const GREET: Duration = Duration::from_secs(10);

    /// What the page reads of the environment it starts in: a test run
    /// with another time zone or language gets a browser of its own.
    const READ: [&str; 5] = ["TZ", "LANG", "LANGUAGE", "LC_ALL", "LC_TIME"];

    /// A connection: what writes to it, what reads from it.
    pub(super) type Conn = (Box<dyn Write + Send>, Box<dyn Read + Send>);

    /// The key of a warm browser (pure, given `env`).
    pub(super) fn key(exe: &Path, args: &[&str], page: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
        let vars: Vec<String> = READ.iter().map(|k| format!("{k}={}", env(k).unwrap_or_default())).collect();
        let text = format!(
            "{}\n{}\n{}\n{page}\n{}",
            exe.display(),
            args.join(" "),
            vars.join(" "),
            include_str!("electron.js")
        );
        crate::sha256::hex(&crate::sha256::Sha256::digest(text.as_bytes()))[..16].to_string()
    }

    /// The folder the warm browsers share.
    pub(super) fn home() -> PathBuf {
        #[cfg(unix)]
        // SAFETY: getuid has no preconditions.
        return std::env::temp_dir().join(format!("aio-test-browsers-{}", unsafe { libc::getuid() }));
        // Windows: the temp dir is the user's own.
        #[cfg(windows)]
        std::env::temp_dir().join("aio-test-browsers")
    }

    /// This key's warm browser in `dir`, started first if none answers in `greet`.
    pub(super) fn connect(
        dir: &Path,
        exe: &Path,
        args: &[&str],
        page: &str,
        greet: Duration,
    ) -> Result<Browser, String> {
        crate::paths::private_dir(dir).map_err(|e| e.to_string())?;
        sweep(dir);
        let k = key(exe, args, page, &|k| std::env::var(k).ok());
        let at = addr(dir, &k)?;
        let lock = |f: &str| File::create(dir.join(format!("{k}.{f}"))).map_err(|e| e.to_string());
        let greeted = || -> Result<Browser, String> {
            let users = lock("users")?;
            users.lock_shared().map_err(|e| e.to_string())?;
            let (write, read) = open(&at)?;
            let b = driven(write, read, None, Default::default(), greet)?;
            *super::lock(&b.used) = Some(users);
            Ok(b)
        };
        let looked = folders(dir, &k);
        if let Ok(b) = greeted() {
            return Ok(b);
        }
        let one = lock("lock")?;
        one.lock().map_err(|e| e.to_string())?;
        // Another test started it while this one waited.
        if folders(dir, &k) != looked
            && let Ok(b) = greeted()
        {
            return Ok(b);
        }
        // Its process is there yet greets no one: stuck. Ended, unless a
        // test of another process is still in it.
        let stuck: Vec<PathBuf> = folders(dir, &k).into_iter().filter(|f| running(f).is_some()).collect();
        if !stuck.is_empty() {
            let users = lock("users")?;
            users.try_lock().map_err(|_| "the warm one is stuck, and other tests are still in it".to_string())?;
            _ = writeln!(std::io::stderr(), "[TestUi] the warm browser answers no test: another takes its place");
            stuck.iter().for_each(|f| end(f));
        }
        if cfg!(unix) {
            _ = std::fs::remove_file(&at);
        }
        // A folder of its own: one that still quits takes only its own away.
        let folder = dir.join(format!("{k}-{}", crate::uuid_v4().simple()));
        let home = super::folder(&folder, page)?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg(&folder)
            .args(args)
            .envs(home)
            .env("AIO_TEST_SERVE", &at)
            .env("AIO_TEST_IDLE", IDLE.to_string())
            .env_remove("ELECTRON_RUN_AS_NODE");
        // Apart from the test: a Ctrl-C at its terminal is the test's, and
        // no pipe the test was given (cargo's) waits for the browser to quit.
        let spawned = crate::process::spawn_detached(&mut cmd, None, None);
        let mut child = spawned.map_err(|e| format!("{} did not start: {e}", exe.display()))?;
        record(&folder, child.id());
        super::super::leaks::ours(child.id());
        let until = std::time::Instant::now() + super::wait();
        loop {
            if let Ok(b) = greeted() {
                // Reaped by a thread, as it outlives this test (its parent).
                std::thread::spawn(move || child.wait());
                return Ok(b);
            }
            if child.try_wait().ok().flatten().is_some() || std::time::Instant::now() > until {
                _ = child.kill();
                _ = child.wait();
                _ = std::fs::remove_dir_all(&folder);
                return Err("it did not come up".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The folders of key `k`'s browsers (one, but for one that quits).
    pub(super) fn folders(dir: &Path, k: &str) -> Vec<PathBuf> {
        let mine = |n: &str| n.strip_prefix(k).is_some_and(|r| r.starts_with('-'));
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut f: Vec<PathBuf> = all.filter(|e| e.file_name().to_str().is_some_and(mine)).map(|e| e.path()).collect();
        f.sort();
        f
    }

    /// Take away what browsers of any key left in `dir`: the folder of one
    /// that is gone, and one still there with no test in it long after it
    /// should have quit (it touches its [`super::PID`] file as a test
    /// comes and as the last one goes), ended.
    pub(super) fn sweep(dir: &Path) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (name, folder) = (e.file_name(), e.path());
            let Some((k, _)) = name.to_str().and_then(|n| n.split_once('-')) else { continue };
            let touched = std::fs::metadata(folder.join(super::PID)).or_else(|_| e.metadata());
            let age = touched.and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
            let old = age.is_some_and(|a| a > Duration::from_secs(IDLE + 60));
            let unused = || File::create(dir.join(format!("{k}.users"))).is_ok_and(|f| f.try_lock().is_ok());
            // One just made has no pid yet: only an old folder is judged.
            if old && unused() {
                end(&folder);
            }
        }
    }

    #[cfg(unix)]
    fn addr(dir: &Path, k: &str) -> Result<String, String> {
        Ok(dir.join(format!("{k}.sock")).display().to_string())
    }

    #[cfg(unix)]
    fn open(at: &str) -> Result<Conn, String> {
        let s = std::os::unix::net::UnixStream::connect(at).map_err(|e| e.to_string())?;
        let read = s.try_clone().map_err(|e| e.to_string())?;
        Ok((Box::new(s), Box::new(read)))
    }

    /// The pipe's name: global, so the user's SID (hashed) in it.
    #[cfg(windows)]
    fn addr(_: &Path, k: &str) -> Result<String, String> {
        let me = crate::ipc::win::user_sid().map_err(|e| e.to_string())?;
        let who = &crate::sha256::hex(&crate::sha256::Sha256::digest(me.as_bytes()))[..12];
        Ok(format!(r"\\.\pipe\aio-test-browser-{who}-{k}"))
    }

    /// A connection to the pipe `at`, once it is known to be this user's
    /// alone: its owner this user, its DACL [`crate::ipc::win::private_sddl`]
    /// (set on a pipe the browser just made). Overlapped, on a thread of
    /// its own: a read waiting never holds up a write.
    #[cfg(windows)]
    fn open(at: &str) -> Result<Conn, String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (ready, up) = std::sync::mpsc::channel();
        let at = at.to_string();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread().enable_io().build() {
                Ok(rt) => rt,
                Err(e) => {
                    _ = ready.send(Err(e.to_string()));
                    return;
                }
            };
            rt.block_on(async move {
                let client = match tokio::net::windows::named_pipe::ClientOptions::new().open(&at) {
                    Ok(c) => c,
                    Err(e) => {
                        _ = ready.send(Err(e.to_string()));
                        return;
                    }
                };
                if let Err(e) = pipe::owned(&at, std::os::windows::io::AsRawHandle::as_raw_handle(&client)) {
                    _ = ready.send(Err(e));
                    return;
                }
                let (to, mut sent) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
                let (got, from) = std::sync::mpsc::channel::<Vec<u8>>();
                _ = ready.send(Ok((to, from)));
                let (mut r, mut w) = tokio::io::split(client);
                tokio::spawn(async move {
                    while let Some(b) = sent.recv().await {
                        if w.write_all(&b).await.is_err() {
                            break;
                        }
                    }
                });
                let mut b = vec![0u8; 1 << 16];
                while let Ok(n @ 1..) = r.read(&mut b).await {
                    if got.send(b[..n].to_vec()).is_err() {
                        break;
                    }
                }
            });
        });
        let (to, from) = up.recv().map_err(|e| e.to_string())??;
        Ok((Box::new(pipe::Out(to)), Box::new(pipe::In(from, vec![], 0))))
    }

    #[cfg(windows)]
    mod pipe {
        use crate::ipc::win::{Private, dacl_text, owner_sid, private_text, sid_text, user_sid};
        use std::ptr::null_mut;
        use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
        use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT, SetSecurityInfo};
        use windows_sys::Win32::Security::{
            ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, OWNER_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, PSID,
        };

        /// The owner and DACL of the kernel object `h`, as text.
        fn security(h: HANDLE) -> Result<(String, String), String> {
            let (mut owner, mut sd): (PSID, _) = (null_mut(), null_mut());
            let info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
            // SAFETY: an open handle; the descriptor is freed once, after both are read.
            unsafe {
                let e =
                    GetSecurityInfo(h, SE_KERNEL_OBJECT, info, &mut owner, null_mut(), null_mut(), null_mut(), &mut sd);
                if e != 0 {
                    return Err(std::io::Error::from_raw_os_error(e as i32).to_string());
                }
                let read = sid_text(owner).and_then(|o| dacl_text(sd).map(|d| (o, d)));
                LocalFree(sd);
                read.map_err(|e| e.to_string())
            }
        }

        /// Is the pipe `h` is open on this user's alone? A new one (its
        /// owner this user, its DACL the default) is made so first, through
        /// a handle of its own that may change its DACL.
        pub(super) fn owned(at: &str, h: std::os::windows::io::RawHandle) -> Result<(), String> {
            let me = user_sid().map_err(|e| e.to_string())?;
            let mine = private_text("").map_err(|e| e.to_string())?;
            let (owner, dacl) = security(h as HANDLE)?;
            if owner != me && owner_sid().ok().as_deref() != Some(owner.as_str()) {
                return Err(format!("{at} is another user's ({owner})"));
            }
            if dacl != mine {
                use std::os::windows::fs::OpenOptionsExt;
                use std::os::windows::io::AsRawHandle;
                // READ_CONTROL | WRITE_DAC.
                let f = std::fs::OpenOptions::new().access_mode(0x0002_0000 | 0x0004_0000).open(at);
                let f = f.map_err(|e| e.to_string())?;
                let p = Private::new().map_err(|e| e.to_string())?;
                let (mut present, mut acl, mut defaulted): (i32, *mut ACL, i32) = (0, null_mut(), 0);
                let info = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
                // SAFETY: a valid descriptor that outlives the calls; an open handle.
                let e = unsafe {
                    GetSecurityDescriptorDacl(p.descriptor(), &mut present, &mut acl, &mut defaulted);
                    SetSecurityInfo(
                        f.as_raw_handle() as HANDLE,
                        SE_KERNEL_OBJECT,
                        info,
                        null_mut(),
                        null_mut(),
                        acl,
                        std::ptr::null(),
                    )
                };
                if e != 0 {
                    return Err(std::io::Error::from_raw_os_error(e as i32).to_string());
                }
                let (_, now) = security(h as HANDLE)?;
                if now != mine {
                    return Err(format!("{at}'s DACL is {now}, not this user's alone"));
                }
            }
            Ok(())
        }

        /// The writing end: each write handed to the pipe's thread.
        pub(super) struct Out(pub(super) tokio::sync::mpsc::UnboundedSender<Vec<u8>>);

        impl std::io::Write for Out {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.send(b.to_vec()).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        /// The reading end: what the pipe's thread read, in order; ended with it.
        pub(super) struct In(pub(super) std::sync::mpsc::Receiver<Vec<u8>>, pub(super) Vec<u8>, pub(super) usize);

        impl std::io::Read for In {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if self.2 == self.1.len() {
                    match self.0.recv() {
                        Ok(next) => (self.1, self.2) = (next, 0),
                        Err(_) => return Ok(0),
                    }
                }
                let n = b.len().min(self.1.len() - self.2);
                b[..n].copy_from_slice(&self.1[self.2..self.2 + n]);
                self.2 += n;
                Ok(n)
            }
        }
    }
}

/// The host of `url` (`https://api.example.org:8443/x`: `api.example.org`; pure).
pub(crate) fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    if auth.starts_with('[') {
        auth.split_inclusive(']').next().unwrap_or(auth)
    } else {
        auth.split(':').next().unwrap_or(auth)
    }
}

/// The `Fetch.fulfillRequest` of a paused request with the stub's answer
/// (pure), readable from any origin (the test page is `aio://app`).
fn fulfil(request: &str, a: &Answered) -> Value {
    use base64::Engine;
    json!({
        "requestId": request,
        "responseCode": a.status,
        "responseHeaders": [
            { "name": "content-type", "value": a.kind },
            { "name": "access-control-allow-origin", "value": "*" },
        ],
        "body": base64::engine::general_purpose::STANDARD.encode(&a.body),
    })
}

/// Answer page `page`'s paused request with `stub`; with none, let it go on.
fn answer(browser: &Browser, page: u64, paused: &Value, stub: Option<Stub>) {
    let request = paused["requestId"].as_str().unwrap_or_default();
    let (method, params) = match stub {
        Some(stub) => {
            let r = &paused["request"];
            let asked = Asked {
                method: r["method"].as_str().unwrap_or("GET").into(),
                url: r["url"].as_str().unwrap_or_default().into(),
                body: r["postData"].as_str().unwrap_or_default().into(),
            };
            // A stub that panics is a 500 saying so, never a request left paused.
            let answered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stub(&asked)));
            let answered = answered.unwrap_or_else(|p| {
                let why =
                    p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                let why = format!("the test's answer to {} panicked: {}", asked.url, why.unwrap_or_default());
                Answered::new(500, "text/plain", why)
            });
            ("Fetch.fulfillRequest", fulfil(request, &answered))
        }
        None => ("Fetch.continueRequest", json!({ "requestId": request })),
    };
    _ = browser.call(json!({ "page": page, "method": method, "params": params }));
}

impl Browser {
    /// Send `m` and wait for its answer.
    fn call(&self, m: Value) -> Answer {
        self.ask(m.clone(), wait()).unwrap_or_else(|| {
            let why = unanswered(wait(), OPEN.load(Ordering::Relaxed), jobs(false), &busy());
            // Is it that page alone, or the whole browser? A stuck one is
            // let go of, and the next test gets another.
            let stuck = self.ask(json!({ "ping": true }), PING).is_none();
            if stuck {
                self.dead.store(true, Ordering::SeqCst);
                _ = lock(&self.used).take();
            }
            let stuck = if stuck { "; the browser itself is stuck: the next test starts another" } else { "" };
            Err(format!("{why}{stuck}: {m}"))
        })
    }

    /// Send `m` (an id added): its answer, or `None` after `wait`.
    fn ask(&self, mut m: Value, wait: Duration) -> Option<Answer> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        m["id"] = id.into();
        let (to, from) = mpsc::channel();
        lock(&self.asks).insert(id, to);
        let sent = writeln!(lock(&self.stdin), "{m}");
        if let Err(e) = sent {
            lock(&self.asks).remove(&id);
            return Some(Err(format!("the test browser is gone ({e}): {}", self.said())));
        }
        let answer = from.recv_timeout(wait).ok();
        lock(&self.asks).remove(&id);
        answer
    }

    fn said(&self) -> String {
        Vec::from(lock(&self.stderr).clone()).join("\n")
    }
}

/// One test's page in the browser; dropped, it closes.
pub(crate) struct Page {
    browser: Arc<Browser>,
    id: u64,
    _turn: Turn,
}

impl Page {
    /// A page `width` × `height` CSS px showing the test page, reaching
    /// this machine and `network`'s hosts (`*`: any) only.
    #[track_caller]
    pub(crate) fn open(width: u32, height: u32, network: &[String]) -> Self {
        let turn = Turn::take();
        let browser = browser();
        let r = browser.call(json!({ "open": { "width": width, "height": height, "network": network } }));
        let id = match r.and_then(|v| v["page"].as_u64().ok_or(format!("no page in {v}"))) {
            Ok(id) => id,
            Err(e) => panic!("{e}"),
        };
        OPEN.fetch_add(1, Ordering::Relaxed);
        Self { browser, id, _turn: turn }
    }

    /// A DevTools protocol call on the page; a refusal panics, naming it.
    #[track_caller]
    pub(crate) fn cmd(&self, method: &str, params: Value) -> Value {
        match self.browser.call(json!({ "page": self.id, "method": method, "params": params })) {
            Ok(v) => v,
            Err(e) => panic!("{method}: {e}"),
        }
    }

    /// `expr`'s value in the page (a promise awaited); a throw panics with it.
    #[track_caller]
    pub(crate) fn eval(&self, expr: &str) -> Value {
        let r =
            self.cmd("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true, "awaitPromise": true }));
        if let Some(e) = r.get("exceptionDetails") {
            let text = e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("an exception");
            panic!("the test page threw: {text}");
        }
        r["result"]["value"].clone()
    }

    /// The page as a person would see it now, a PNG.
    #[track_caller]
    pub(crate) fn shot(&self) -> Vec<u8> {
        use base64::Engine;
        let r = match self.browser.call(json!({ "shot": self.id })) {
            Ok(r) => r,
            Err(e) => panic!("a screenshot: {e}"),
        };
        base64::engine::general_purpose::STANDARD.decode(r["png"].as_str().unwrap_or_default()).unwrap_or_default()
    }

    /// The page's warnings and errors so far.
    pub(crate) fn console(&self) -> Vec<String> {
        lock(&self.browser.console).get(&self.id).cloned().unwrap_or_default()
    }

    /// Answer the page's requests to each of `stubs`' hosts with its stub,
    /// from now on.
    #[track_caller]
    pub(crate) fn answer(&self, stubs: Vec<(String, Stub)>) {
        if stubs.is_empty() {
            return;
        }
        let patterns: Vec<Value> = stubs.iter().map(|(h, _)| json!({ "urlPattern": format!("*://{h}/*") })).collect();
        lock(&self.browser.stubs).insert(self.id, (Arc::downgrade(&self.browser), stubs));
        self.cmd("Fetch.enable", json!({ "patterns": patterns }));
    }

    /// Take the page's requests the network rule refused so far.
    pub(crate) fn refused(&self) -> Vec<String> {
        lock(&self.browser.refused).remove(&self.id).unwrap_or_default()
    }

    /// Take the page's exceptions nothing caught so far.
    pub(crate) fn threw(&self) -> Vec<String> {
        lock(&self.browser.threw).remove(&self.id).unwrap_or_default()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::Relaxed);
        _ = self.browser.call(json!({ "close": self.id }));
        lock(&self.browser.console).remove(&self.id);
        lock(&self.browser.refused).remove(&self.id);
        lock(&self.browser.threw).remove(&self.id);
        lock(&self.browser.stubs).remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_folder_of_a_browser_whose_test_is_gone_is_stale() {
        let alive = |p| p == 7;
        assert!(stale("aio-test-browser-9-abc", &alive));
        assert!(!stale("aio-test-browser-7-abc", &alive), "its test still runs");
        assert!(!stale("aio-test-browser-abc", &alive), "no pid: not ours to take");
        assert!(!stale("other-9-abc", &alive));
    }

    /// Its HOME is its own folder's: what Chromium writes there (its NSS
    /// store, caches) never reaches the person's home.
    #[test]
    fn the_browser_writes_in_a_home_of_its_own() {
        let _page = Page::open(10, 10, &[]);
        let mine = format!("{LEFT}{}-", std::process::id());
        let tmp = std::env::temp_dir();
        // A warm one's: its folder beside its socket or pipe's lock.
        let warm = warm::home();
        let own =
            std::fs::read_dir(&tmp).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&mine));
        let homes: Vec<_> = own
            .map(|e| e.path())
            .chain(std::fs::read_dir(warm).into_iter().flatten().flatten().map(|e| e.path()))
            .map(|d| d.join("aio-home"))
            .collect();
        // On Linux it writes its cache there at once: HOME was taken.
        let wrote =
            |h: &std::path::PathBuf| if cfg!(target_os = "linux") { h.join(".cache").is_dir() } else { h.is_dir() };
        assert!(cfg!(target_os = "macos") || homes.iter().any(wrote), "{homes:?}");
    }

    /// Pages at once never pass the machine's budget, and a test's second
    /// page never waits for its first.
    #[test]
    fn a_page_waits_for_a_turn_but_never_for_its_own_test() {
        let dir = tempfile::tempdir().unwrap();
        let take = |d: &std::path::Path| Turn::take_in(d, &|_| 1, SAY, &mut std::io::sink());
        let first = take(dir.path());
        assert!(first.held.is_some());
        let second = take(dir.path());
        assert!(second.held.is_none(), "the same test's: shared");
        // A thread the test starts: its own too, or the test that joins it
        // waits for itself for good.
        let d = dir.path().to_path_buf();
        assert!(std::thread::spawn(move || take(&d).held.is_none()).join().unwrap(), "the test's thread: shared");
        // Another test (the harness names its thread) waits, and says so.
        let (said, hears) = mpsc::channel();
        struct Say(mpsc::Sender<String>);
        impl Write for Say {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                _ = self.0.send(String::from_utf8_lossy(b).into());
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let d = dir.path().to_path_buf();
        let other = std::thread::Builder::new()
            .name("tests::other".into())
            .spawn(move || Turn::take_in(&d, &|_| 1, Duration::from_millis(50), &mut Say(said)).held.is_some());
        let heard = hears.recv_timeout(Duration::from_secs(20)).expect("a test that waits says so");
        assert!(heard.contains("[TestUi] tests::other has waited"), "{heard}");
        assert!(!other.as_ref().unwrap().is_finished(), "another test waits while the only turn is taken");
        drop((second, first));
        assert!(other.unwrap().join().unwrap(), "and takes it once it is let go");
    }

    #[test]
    fn a_wait_for_a_turn_says_who_has_them_how_many_wait_and_what_to_do() {
        let by = vec![me(), "kit-1 (pid 7)".to_string(), me()];
        let said = waits("tests::a", Duration::from_secs(4), 3, by, 5, ", load 77 on 32 CPUs");
        assert_eq!(
            said,
            "[TestUi] tests::a has waited 4s for its turn: this machine's tests may have 3 pages open at once, and \
             kit-1 (pid 7), this test binary has them (5 more tests of this binary wait too, load 77 on 32 CPUs); more at once: \
             ax test --jobs 6, or AIO_TEST_JOBS=6"
        );
        let own = waits("tests::a", Duration::from_secs(4), 1, vec![me()], 0, "");
        assert!(own.contains("waits for itself"), "{own}");
    }

    #[test]
    fn a_busy_machine_still_draws_a_quarter_of_its_cpus_pages_at_once() {
        assert_eq!((floor(1, 32), floor(20, 32), floor(1, 8), floor(1, 2)), (8, 20, 2, 1));
    }

    #[test]
    fn an_unanswered_call_says_how_busy_the_machine_was_and_what_to_do() {
        let why = unanswered(Duration::from_secs(30), 6, 6, ", load 77 on 32 CPUs");
        assert_eq!(
            why,
            "the test browser did not answer in 30s (6 pages of this test binary open at once, 6 allowed on this machine, load 77 on 32 CPUs): \
             fewer at once (ax test --jobs 1, or AIO_TEST_JOBS=1) or a longer wait (AIO_TEST_TIMEOUT=60, in seconds)"
        );
        assert!(!unanswered(Duration::from_secs(5), 1, 1, "").contains("load"));
    }

    #[test]
    fn a_warm_browser_is_another_for_another_runtime_flags_page_or_time_zone() {
        let env = |k: &str| (k == "TZ").then(|| "UTC".to_string());
        let exe = std::path::Path::new("/r/electron");
        let k = warm::key(exe, &["--a"], "<p>", &env);
        assert_eq!(k.len(), 16);
        assert_eq!(k, warm::key(exe, &["--a"], "<p>", &env), "the same test run finds the same browser");
        assert_ne!(k, warm::key(std::path::Path::new("/s/electron"), &["--a"], "<p>", &env));
        assert_ne!(k, warm::key(exe, &["--b"], "<p>", &env));
        assert_ne!(k, warm::key(exe, &["--a"], "<q>", &env));
        assert_ne!(k, warm::key(exe, &["--a"], "<p>", &|_| None), "another time zone");
    }

    /// Its process there but answering nothing (stopped, as one stuck is):
    /// left alone while a test is in it, replaced once none is.
    #[cfg(unix)]
    #[test]
    fn a_stuck_warm_browser_is_replaced_but_never_under_a_test_that_uses_it() {
        let dir = tempfile::tempdir().unwrap();
        let (exe, page) = (runtime(), page());
        let args = flags(std::env::consts::OS, crate::gpu::switches(Some("software"), || false));
        let greet = Duration::from_millis(500);
        let connect = || warm::connect(dir.path(), &exe, &args, &page, greet);
        let folders = || warm::folders(dir.path(), &warm::key(&exe, &args, &page, &|k| std::env::var(k).ok()));
        // Slower to greet than that only on a loaded machine.
        let first = (0..20).find_map(|_| connect().ok()).expect("a warm browser");
        assert_eq!(first.ask(json!({ "ping": true }), wait()), Some(Ok(json!({}))));
        let was = folders();
        let pid = running(&was[0]).expect("its pid is in its folder");
        // SAFETY: kill(2) on the browser this test started.
        assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGSTOP) }, 0);
        let why = connect().err().expect("stuck");
        assert!(why.contains("other tests are still in it"), "{why}");
        assert_eq!(running(&was[0]), Some(pid), "a test still uses it: never ended");
        _ = lock(&first.used).take();
        let second = (0..20).find_map(|_| connect().ok()).expect("another in its place");
        assert_eq!(second.ask(json!({ "ping": true }), wait()), Some(Ok(json!({}))));
        assert_eq!(running(&was[0]), None, "the stuck one is ended");
        folders().iter().for_each(|f| end(f));
    }

    /// Browsers of any key long past their idle time, no test in them: ended;
    /// one used lately, or with a test in it, stays.
    #[cfg(unix)]
    #[test]
    fn a_browser_that_should_have_quit_is_ended_once_no_test_is_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut made = ["old-1", "new-1", "used-1"].map(|n| {
            let folder = dir.path().join(n);
            std::fs::create_dir(&folder).unwrap();
            let child = std::process::Command::new("sleep").arg("600").spawn().unwrap();
            record(&folder, child.id());
            if n != "new-1" {
                let f = std::fs::File::options().write(true).open(folder.join(PID)).unwrap();
                f.set_modified(std::time::SystemTime::now() - Duration::from_secs(warm::IDLE + 61)).unwrap();
            }
            (folder, child)
        });
        let used = std::fs::File::create(dir.path().join("used.users")).unwrap();
        used.lock_shared().unwrap();
        warm::sweep(dir.path());
        let ended = made.each_mut().map(|(_, c)| c.try_wait().unwrap().is_some());
        let there = made.each_ref().map(|(f, _)| f.exists());
        for (_, c) in &mut made {
            _ = c.kill();
            _ = c.wait();
        }
        assert_eq!((ended, there), ([true, false, false], [false, true, true]));
    }

    /// One that went (or was found stuck) fails the test it went under, and
    /// the next test gets another.
    #[test]
    fn a_dead_browser_is_replaced_for_the_next_test() {
        let gone =
            || driven(Box::new(std::io::sink()), Box::new(&b"{\"ready\":true}\n"[..]), None, Arc::default(), wait());
        let mut one = None;
        let first = living(&mut one, || gone().map(Arc::new)).unwrap();
        while !first.dead.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        let second = living(&mut one, || gone().map(Arc::new)).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        let mut none = Some(Err("no runtime".to_string()));
        assert!(living(&mut none, || gone().map(Arc::new)).is_err(), "said once, not tried by each test");
    }

    #[test]
    fn a_request_s_host_is_read_from_its_url() {
        assert_eq!(host_of("https://api.example.org:8443/v1?x=1"), "api.example.org");
        assert_eq!(host_of("http://user:pw@cdn.example.org/a"), "cdn.example.org");
        assert_eq!(host_of("https://[::1]:9/x"), "[::1]");
        assert_eq!(host_of("wss://example.org#a"), "example.org");
    }

    #[test]
    fn a_stub_s_answer_is_sent_as_given() {
        use base64::Engine;
        let f = fulfil("r1", &Answered::new(201, "image/png", [0x89, b'P']));
        assert_eq!((f["requestId"].as_str(), f["responseCode"].as_u64()), (Some("r1"), Some(201)));
        assert_eq!(f["responseHeaders"][0]["value"], "image/png");
        assert_eq!(f["responseHeaders"][1]["value"], "*", "readable from the aio:// test page");
        let body = base64::engine::general_purpose::STANDARD.decode(f["body"].as_str().unwrap()).unwrap();
        assert_eq!(body, [0x89, b'P']);
    }

    /// A session spellchecking fetched its dictionary from the internet
    /// (the network rule never sees it), and one landing while a test
    /// typed hung the page: 5 runs in 40 of 16 pages typing, 0 without.
    #[test]
    fn the_browser_spellchecks_nothing_and_fetches_no_dictionary() {
        let js = include_str!("electron.js");
        assert!(js.contains("s.setSpellCheckerLanguages([])"), "no dictionary download");
        assert!(js.contains("backgroundThrottling: false, spellcheck: false }"), "no spellcheck in the page");
    }

    #[test]
    fn linux_runs_with_no_display_and_none_in_a_sandbox() {
        let soft = crate::gpu::switches(Some("software"), || false);
        let flags = |os| flags(os, soft);
        assert_eq!(flags("linux").last(), Some(&"--ozone-platform=headless"));
        assert!(!flags("macos").contains(&"--ozone-platform=headless"));
        assert!(flags("macos").contains(&"--disable-renderer-backgrounding"), "a hidden window keeps its priority");
        assert!(flags("windows").contains(&"--disable-frame-rate-limit"));
        for os in ["linux", "windows", "macos"] {
            let f = flags(os);
            assert!(f.contains(&"--disable-gpu-compositing") && !f.contains(&"--disable-gpu"), "{os}: WebGL on");
            assert_eq!(f.contains(&"--use-angle=swiftshader"), os != "macos", "{os}: SwiftShader, but Metal on a Mac");
            assert!(f.contains(&"--force-device-scale-factor=1"), "a HiDPI host's test window is 1x too");
        }
        let hw = super::flags("linux", &["--use-angle=vulkan"]);
        assert!(hw.contains(&"--use-angle=vulkan") && !hw.contains(&"--use-angle=swiftshader"), "AIORT_GPU=hardware");
    }
}
