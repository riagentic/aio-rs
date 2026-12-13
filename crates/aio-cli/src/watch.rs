//! What `ax dev` watches (aio's `server/server-watcher.ts`): the app's
//! folders, and the files its last build read that lie outside them (cargo's
//! dep-info: `include_str!` files, a path dependency such as an aio-rs
//! checkout). A burst of saves is one change: 100 ms of quiet, 500 ms at
//! most. A sentinel file is touched every 30 s; a watcher that heard nothing
//! for 60 s went deaf and is made again (three times in a row at most).
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// A burst of saves ends after this much quiet…
pub const DEBOUNCE: Duration = Duration::from_millis(100);
/// …or this long after its first save: a writer that never pauses (a
/// formatter, a generator, a `git checkout`) must not hold a rebuild off.
pub const DEBOUNCE_MAX: Duration = Duration::from_millis(500);
/// How often the sentinel is touched, and how long a watcher may hear nothing.
const TOUCH: Duration = Duration::from_secs(30);
const DEAF: Duration = Duration::from_secs(60);
const REVIVALS: u32 = 3;

/// The wait for the next save of a burst begun `waited` ago (pure).
pub fn debounce(waited: Duration) -> Duration {
    DEBOUNCE.min(DEBOUNCE_MAX.saturating_sub(waited))
}

/// Wait out the burst `first` began: every path it saved, each once, sorted.
pub fn settle(rx: &mpsc::Receiver<Vec<PathBuf>>, first: Vec<PathBuf>) -> Vec<PathBuf> {
    let start = Instant::now();
    let mut all: BTreeSet<PathBuf> = first.into_iter().collect();
    loop {
        let got = match debounce(start.elapsed()) {
            d if d.is_zero() => rx.try_recv().ok(),
            d => rx.recv_timeout(d).ok(),
        };
        match got {
            Some(more) => all.extend(more),
            None => return all.into_iter().collect(),
        }
    }
}

/// The changed files as a person names them: relative to `cwd`, and three
/// at most, then how many more (pure; aio's `describeChanged`).
pub fn describe(paths: &[PathBuf], cwd: &Path) -> String {
    let rel: Vec<String> =
        paths.iter().map(|p| p.strip_prefix(cwd).unwrap_or(p).display().to_string().replace('\\', "/")).collect();
    match rel.len() {
        0 => "the app".into(),
        1..=3 => rel.join(", "),
        n => format!("{} +{} more", rel[..3].join(", "), n - 3),
    }
}

/// The files a cargo dep-info file names (`<bin>.d`: `out: dep dep…`, a
/// space in a path escaped `\ `), none under `skip` (pure).
pub fn dep_info(text: &str, skip: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = BTreeSet::new();
    for line in text.lines() {
        let Some((_, deps)) = line.split_once(": ") else { continue };
        let mut word = String::new();
        let mut chars = deps.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if chars.peek() == Some(&' ') => word.extend(chars.next()),
                ' ' => _ = out.insert(std::mem::take(&mut word)),
                c => word.push(c),
            }
        }
        out.insert(word);
    }
    out.into_iter()
        .filter(|w| !w.is_empty())
        .map(PathBuf::from)
        .filter(|p| !skip.iter().any(|s| p.starts_with(s)))
        .collect()
}

/// What no app's edit is: cargo's and rustup's own sources, and `target`.
pub fn not_the_apps(target: &Path) -> Vec<PathBuf> {
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let var = |k: &str, dflt: &str| std::env::var_os(k).map(PathBuf::from).or_else(|| home().map(|h| h.join(dflt)));
    [var("CARGO_HOME", ".cargo"), var("RUSTUP_HOME", ".rustup"), Some(target.to_path_buf())]
        .into_iter()
        .flatten()
        .collect()
}

/// Paths the watcher heard of, and whether only as [`only_touched`].
type Heard = (Vec<PathBuf>, bool);

struct Shared {
    tx: mpsc::Sender<Heard>,
    /// Watched whole.
    roots: Vec<PathBuf>,
    /// Single files, each by its folder (an editor's save replaces the file).
    files: Mutex<BTreeSet<PathBuf>>,
    sentinel: Option<PathBuf>,
    /// When the watcher last said anything ([`ticks`]).
    heard: AtomicI64,
    /// The watcher, made again once a root missing when it was made appears.
    w: std::sync::OnceLock<std::sync::Weak<Mutex<Option<notify::RecommendedWatcher>>>>,
}

/// A watcher on the app: a message on each real change, the paths changed.
pub struct Watch {
    shared: Arc<Shared>,
    w: Arc<Mutex<Option<notify::RecommendedWatcher>>>,
    /// The sentinel and its folder, removed by a signal that ends ax.
    named: [Option<usize>; 2],
}

/// `p` as the watcher names it: its real path (macOS' FSEvents says
/// `/private/var/…` for `/var/…`), else as given; on Windows without the
/// `\\?\` canonicalize adds, so a change names the file as the build's
/// snapshot does (else no `rsx!` edit is a markup reload).
pub fn real(p: &Path) -> PathBuf {
    plain(std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
}

/// `\\?\C:\x` as `C:\x` (pure); any other path as it is.
fn plain(p: PathBuf) -> PathBuf {
    let disk = p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|r| r.as_bytes().get(1) == Some(&b':'));
    disk.map_or_else(|| p.clone(), PathBuf::from)
}

/// Milliseconds on a clock that stands still while the machine sleeps and
/// never jumps: a laptop's lid closed for an hour is no deaf watcher.
fn ticks() -> i64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

impl Watch {
    /// A watcher on `roots` (those there), with its health sentinel. A file
    /// among them is watched by its folder, as [`Watch::add_files`] does.
    pub fn new(roots: &[PathBuf]) -> Result<(Self, mpsc::Receiver<Vec<PathBuf>>), String> {
        static N: AtomicU64 = AtomicU64::new(0);
        static SWEPT: std::sync::Once = std::sync::Once::new();
        SWEPT.call_once(|| sweep(&std::env::temp_dir(), &aio::lifecycle::alive));
        let (tx, raw) = mpsc::channel();
        let (out, rx) = mpsc::channel();
        std::thread::spawn(move || pass_on(&raw, &out));
        let sentinel = (!roots.is_empty())
            .then(|| {
                let n = N.fetch_add(1, Relaxed);
                let dir = std::env::temp_dir().join(format!("ax-watch-{}-{n}", std::process::id()));
                std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("sentinel"), "")).ok()?;
                Some(real(&dir).join("sentinel"))
            })
            .flatten();
        let (files, roots): (Vec<PathBuf>, _) = roots.iter().map(|r| real(r)).partition(|r| r.is_file());
        let files = Mutex::new(files.into_iter().collect());
        let heard = AtomicI64::new(ticks());
        let shared = Arc::new(Shared { tx, roots, files, sentinel, heard, w: Default::default() });
        let w = Arc::new(Mutex::new(Some(make(&shared)?)));
        _ = shared.w.set(Arc::downgrade(&w));
        if shared.sentinel.is_some() {
            let (s, w) = (Arc::downgrade(&shared), Arc::downgrade(&w));
            std::thread::spawn(move || health(s, w));
        }
        let named = shared.sentinel.as_ref().map_or([None; 2], |s| {
            [
                crate::hotpatch::cargo_out::remove_on_exit(s),
                s.parent().and_then(crate::hotpatch::cargo_out::remove_on_exit),
            ]
        });
        Ok((Watch { shared, w, named }, rx))
    }

    /// Watch `files` too (those outside the roots and there), each by its
    /// folder: an editor's save renames a new file over the old one, and a
    /// watch on the file itself would stay with the old one.
    pub fn add_files(&self, files: impl IntoIterator<Item = PathBuf>) {
        // `files` is let go before the watcher is asked: its thread takes
        // `files` for each event it hands on, and a watch waits for that thread.
        let new_dirs: BTreeSet<PathBuf> = {
            let mut known = self.shared.files.lock().unwrap_or_else(|e| e.into_inner());
            let dirs: BTreeSet<PathBuf> = known.iter().filter_map(|f| f.parent().map(Path::to_path_buf)).collect();
            let mut new = BTreeSet::new();
            for f in files.into_iter().map(|f| real(&f)) {
                if self.shared.roots.iter().any(|r| f.starts_with(r)) || !f.is_file() || !known.insert(f.clone()) {
                    continue;
                }
                new.extend(f.parent().filter(|d| !dirs.contains(*d)).map(Path::to_path_buf));
            }
            new
        };
        if let Some(w) = self.w.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            for dir in &new_dirs {
                _ = notify::Watcher::watch(w, dir, notify::RecursiveMode::NonRecursive);
            }
        }
    }

    /// Make the watcher again, on all it watched.
    #[cfg(test)]
    pub fn revive(&self) -> Result<(), String> {
        revive(&self.shared, &self.w)
    }
}

/// The sentinel folders in `tmp` that an `ax dev` ended without its drop
/// (Ctrl-C, a kill) left: `ax-watch-<pid>-<n>` holding a sentinel alone,
/// its pid gone (`alive`). Anything else, or another live ax's, stays.
fn sweep(tmp: &Path, alive: &dyn Fn(u32) -> bool) {
    for e in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix("ax-watch-")?.split_once('-')?.0.parse().ok());
        let ours = || std::fs::read_dir(e.path()).is_ok_and(|d| d.flatten().all(|f| f.file_name() == "sentinel"));
        if pid.is_some_and(|p| p != std::process::id() && !alive(p)) && ours() {
            _ = std::fs::remove_file(e.path().join("sentinel"));
            _ = std::fs::remove_dir(e.path());
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.named.into_iter().for_each(crate::hotpatch::cargo_out::keep_on_exit);
        if let Some(dir) = self.shared.sentinel.as_ref().and_then(|s| s.parent()) {
            _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn revive(s: &Arc<Shared>, w: &Mutex<Option<notify::RecommendedWatcher>>) -> Result<(), String> {
    let mut w = w.lock().unwrap_or_else(|e| e.into_inner());
    *w = None;
    *w = Some(make(s)?);
    s.heard.store(ticks(), Relaxed);
    Ok(())
}

/// Touch the sentinel; make a deaf watcher again. Ends with its [`Watch`].
fn health(s: std::sync::Weak<Shared>, w: std::sync::Weak<Mutex<Option<notify::RecommendedWatcher>>>) {
    let mut revived = 0;
    loop {
        std::thread::sleep(TOUCH);
        let (Some(s), Some(w)) = (s.upgrade(), w.upgrade()) else { return };
        if let Some(f) = &s.sentinel {
            _ = std::fs::write(f, ticks().to_string());
        }
        if ticks() - s.heard.load(Relaxed) <= DEAF.as_millis() as i64 {
            revived = 0;
            continue;
        }
        if revived == REVIVALS {
            eprintln!("ax dev: the file watcher still hears nothing after {REVIVALS} restarts: restart ax dev");
            return;
        }
        revived += 1;
        eprintln!("ax dev: the file watcher went deaf: starting it again ({revived}/{REVIVALS})");
        if let Err(e) = revive(&s, &w) {
            eprintln!("ax dev: the file watcher: {e}");
        }
    }
}

/// Is `kind`, said of a folder, only that an entry in it changed (pure)?
/// Windows says so beside the entry's own event: the folder is no edit of
/// its own (taken for one, `ax dev` built the app again where it patches
/// it). A folder made, moved or removed is a change: what it holds isn't said.
fn only_touched(kind: &notify::EventKind) -> bool {
    use notify::event::ModifyKind;
    matches!(kind, notify::EventKind::Modify(k) if !matches!(k, ModifyKind::Name(_)))
}

/// Hand on what the watcher hears, each path once a batch, but a folder
/// only touched. Off the watcher's thread: asking the disk at each event
/// there held the next ones up, and who adds files to it, for seconds.
fn pass_on(raw: &mpsc::Receiver<Heard>, out: &mpsc::Sender<Vec<PathBuf>>) {
    // Known for files: asked of the disk once, until one is made or moved there.
    let mut files: BTreeSet<PathBuf> = BTreeSet::new();
    while let Ok(first) = raw.recv() {
        let mut batch: BTreeMap<PathBuf, bool> = BTreeMap::new();
        for (paths, touched) in std::iter::once(first).chain(raw.try_iter().take(10_000)) {
            for p in paths {
                batch.entry(p).and_modify(|t| *t &= touched).or_insert(touched);
            }
        }
        let mut folder = |p: &PathBuf, touched: bool| {
            if !touched {
                files.remove(p);
            }
            let dir = touched && !files.contains(p) && p.is_dir();
            if touched && !dir {
                files.insert(p.clone());
            }
            dir
        };
        let ps: Vec<PathBuf> = batch.into_iter().filter(|(p, t)| !folder(p, *t)).map(|(p, _)| p).collect();
        if !ps.is_empty() && out.send(ps).is_err() {
            return;
        }
        // A flood of saves wakes this thread once a batch, not at each event.
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn make(s: &Arc<Shared>) -> Result<notify::RecommendedWatcher, String> {
    let on = s.clone();
    // Roots not there yet (an `assets` folder made later): heard by their
    // nearest folder that is, until they are made.
    let missing: Vec<PathBuf> = s.roots.iter().filter(|r| !r.exists()).cloned().collect();
    let nearest = |missing: &[PathBuf]| -> BTreeSet<PathBuf> {
        missing.iter().filter_map(|m| m.ancestors().skip(1).find(|a| a.exists())).map(Path::to_path_buf).collect()
    };
    let (before, waiting) = (nearest(&missing), missing.clone());
    let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        let Ok(e) = e else { return };
        on.heard.store(ticks(), Relaxed);
        if !crate::dev::changes(&e.kind) {
            return;
        }
        // One made (or a folder on its way): watched from now on, off this
        // thread (a watch waits for it).
        if e.paths.iter().any(|p| p.exists() && missing.iter().any(|m| m.starts_with(p)))
            && let Some(w) = on.w.get().and_then(std::sync::Weak::upgrade)
        {
            let on = on.clone();
            std::thread::spawn(move || {
                if let Err(e) = revive(&on, &w) {
                    eprintln!("ax dev: the file watcher: {e}");
                }
            });
        }
        let touched = only_touched(&e.kind);
        let files = on.files.lock().unwrap_or_else(|e| e.into_inner());
        let ps: Vec<PathBuf> = e
            .paths
            .into_iter()
            .filter(|p| Some(p) != on.sentinel.as_ref())
            // Judged inside its root: the app may itself sit in some `target` folder.
            .filter(|p| match on.roots.iter().find_map(|r| p.strip_prefix(r).ok()) {
                Some(rel) => crate::dev::relevant(rel),
                None => files.contains(p),
            })
            .collect();
        if !ps.is_empty() {
            _ = on.tx.send((ps, touched));
        }
    })
    .map_err(|e| e.to_string())?;
    use notify::{RecursiveMode::*, Watcher};
    for root in s.roots.iter().filter(|p| p.exists()) {
        w.watch(root, Recursive).map_err(|e| format!("{}: {e}", root.display()))?;
    }
    for dir in &before {
        _ = w.watch(dir, NonRecursive);
    }
    // Made before its folder was watched: unheard, so watched now.
    if waiting.iter().any(|m| m.exists()) || nearest(&waiting) != before {
        return make(s);
    }
    // `files` let go before a watch, as in `add_files`.
    let dirs: BTreeSet<PathBuf> = s
        .files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .chain(&s.sentinel)
        .filter_map(|f| f.parent().map(Path::to_path_buf))
        .collect();
    for dir in &dirs {
        _ = w.watch(dir, NonRecursive);
    }
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_whose_entry_changed_is_no_change_but_one_made_or_moved_is() {
        use notify::EventKind;
        use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
        assert!(only_touched(&EventKind::Modify(ModifyKind::Any)), "Windows, of `src` as a file in it is replaced");
        for whole in [
            EventKind::Create(CreateKind::Any),
            EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            EventKind::Remove(RemoveKind::Any),
        ] {
            assert!(!only_touched(&whole), "{whole:?}");
        }
        let d = tempfile::tempdir().unwrap();
        let (src, lib) = (d.path().join("src"), d.path().join("src/lib.rs"));
        std::fs::create_dir(&src).unwrap();
        std::fs::write(&lib, "").unwrap();
        let heard = |said: Vec<Heard>| {
            let ((tx, raw), (out, rx)) = (mpsc::channel(), mpsc::channel());
            said.into_iter().for_each(|h| tx.send(h).unwrap());
            drop(tx);
            pass_on(&raw, &out);
            rx.try_iter().flatten().collect::<Vec<_>>()
        };
        assert_eq!(heard(vec![(vec![lib.clone()], true), (vec![src.clone()], true)]), [lib], "the file alone");
        assert_eq!(heard(vec![(vec![src.clone()], false), (vec![src.clone()], true)]), [src], "moved here: heard");
    }

    #[test]
    fn a_burst_waits_100_ms_of_quiet_and_500_ms_at_most() {
        // aio's DEBOUNCE_MS, DEBOUNCE_MAX_MS.
        assert_eq!(plain(PathBuf::from(r"\\?\D:\a\lib.rs")), PathBuf::from(r"D:\a\lib.rs"));
        assert_eq!(plain(PathBuf::from(r"\\?\UNC\h\s")), PathBuf::from(r"\\?\UNC\h\s"), "a share: as it is");
        assert_eq!(plain(PathBuf::from("/w/lib.rs")), PathBuf::from("/w/lib.rs"));
        assert_eq!(debounce(Duration::ZERO), Duration::from_millis(100));
        assert_eq!(debounce(Duration::from_millis(450)), Duration::from_millis(50));
        assert_eq!(debounce(Duration::from_millis(900)), Duration::ZERO);
        // A writer that never pauses: the burst still ends.
        let (tx, rx) = mpsc::channel();
        let writer = std::thread::spawn(move || {
            for i in 0..200 {
                if tx.send(vec![PathBuf::from(format!("/w/f{}", i % 3))]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let t = Instant::now();
        let got = settle(&rx, vec![PathBuf::from("/w/f0")]);
        assert!(t.elapsed() < Duration::from_millis(900), "{:?}", t.elapsed());
        assert_eq!(got, ["/w/f0", "/w/f1", "/w/f2"].map(PathBuf::from), "each once");
        drop(rx);
        writer.join().unwrap();
    }

    #[test]
    fn changed_files_are_named_short() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(describe(&[p("/w/src/lib.rs")], Path::new("/w")), "src/lib.rs");
        assert_eq!(describe(&[p("/x/a.rs")], Path::new("/w")), "/x/a.rs");
        let five: Vec<PathBuf> = (0..5).map(|i| p(&format!("/w/{i}.rs"))).collect();
        assert_eq!(describe(&five, Path::new("/w")), "0.rs, 1.rs, 2.rs +2 more");
        assert_eq!(describe(&[], Path::new("/w")), "the app");
    }

    #[test]
    fn dep_info_names_the_files_a_build_read_but_not_cargos_own() {
        let d = "/t/x/desktop-dev/notes: /w/src/main.rs /w/aio.toml /w/my\\ notes/a.txt /h/.cargo/registry/s/lib.rs /t/out/gen.rs\n\n/w/src/main.rs:\n";
        let skip = [PathBuf::from("/h/.cargo"), PathBuf::from("/t")];
        assert_eq!(dep_info(d, &skip), ["/w/aio.toml", "/w/my notes/a.txt", "/w/src/main.rs"].map(PathBuf::from));
        // Windows: the drive's colon is no separator.
        let w = "C:\\t\\notes.exe: C:\\w\\src\\main.rs";
        assert_eq!(dep_info(w, &[]), [PathBuf::from("C:\\w\\src\\main.rs")]);
    }

    /// The paths heard until one is `p` (10 s at most).
    fn until(rx: &mpsc::Receiver<Vec<PathBuf>>, p: &Path) -> Vec<PathBuf> {
        let mut heard = vec![];
        while !heard.iter().any(|h: &PathBuf| h == p) {
            heard.extend(rx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("{p:?}: {heard:?}")));
        }
        heard
    }

    #[test]
    fn it_hears_its_folders_and_the_files_it_was_given_and_again_once_revived() {
        let d = tempfile::tempdir().unwrap();
        // What is heard is named by its real path (macOS: /private/var for /var).
        let root = real(d.path());
        // An app that itself sits in a `target` folder is still heard.
        let (src, other) = (root.join("target").join("src"), root.join("other"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("notes.txt"), "a").unwrap();
        let (w, rx) = Watch::new(std::slice::from_ref(&src)).unwrap();
        w.add_files([other.join("notes.txt"), other.join("gone.txt")]);
        std::fs::write(other.join("unwatched.txt"), "a").unwrap();
        std::fs::write(src.join("4913"), "vim's probe").unwrap();
        std::fs::write(src.join("lib.rs"), "x").unwrap();
        let heard = until(&rx, &src.join("lib.rs"));
        assert!(heard.iter().all(|p| p == &src.join("lib.rs")), "not vim's probe, not another file: {heard:?}");
        std::fs::write(other.join("notes.txt"), "b").unwrap();
        until(&rx, &other.join("notes.txt"));
        w.revive().unwrap();
        std::fs::write(src.join("lib.rs"), "y").unwrap();
        until(&rx, &src.join("lib.rs"));
        let sentinel = w.shared.sentinel.clone().unwrap();
        std::fs::write(&sentinel, "1").unwrap();
        std::fs::write(src.join("lib.rs"), "z").unwrap();
        assert!(!until(&rx, &src.join("lib.rs")).contains(&sentinel), "the sentinel is no change");
        drop(w);
        assert!(!sentinel.exists(), "removed with its watcher");
    }

    #[test]
    fn sentinels_left_by_a_dead_ax_are_swept_and_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let dir = |n: &str, files: &[&str]| {
            std::fs::create_dir(d.path().join(n)).unwrap();
            files.iter().for_each(|f| std::fs::write(d.path().join(n).join(f), "").unwrap());
        };
        dir("ax-watch-7-0", &["sentinel"]);
        dir("ax-watch-8-0", &["sentinel"]);
        dir("ax-watch-7-1", &["sentinel", "mine.txt"]);
        dir("ax-watch-x-0", &["sentinel"]);
        dir("other-7-0", &["sentinel"]);
        sweep(d.path(), &|pid| pid == 8);
        let mut left: Vec<String> =
            std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["ax-watch-7-1", "ax-watch-8-0", "ax-watch-x-0", "other-7-0"]);
        assert!(d.path().join("ax-watch-7-1/sentinel").exists(), "untouched");
    }

    #[test]
    fn a_folder_made_after_it_started_is_heard() {
        let d = tempfile::tempdir().unwrap();
        let root = real(d.path());
        let assets = root.join("ui").join("assets");
        let (_w, rx) = Watch::new(std::slice::from_ref(&assets)).unwrap();
        std::fs::create_dir_all(&assets).unwrap();
        // Saved again until heard: its first save may come before the folder is watched.
        let css = assets.join("a.css");
        let t = Instant::now();
        loop {
            std::fs::write(&css, "a").unwrap();
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(ps) if ps.contains(&css) => break,
                _ => assert!(t.elapsed() < Duration::from_secs(10), "assets/ made since ax dev started is never heard"),
            }
        }
    }

    #[test]
    fn a_file_it_watches_is_heard_at_each_save_that_renames_a_new_copy_over_it() {
        // vim, emacs, JetBrains' safe write, `sed -i`: the Cargo.toml ax dev watches.
        let d = tempfile::tempdir().unwrap();
        let root = real(d.path());
        let toml = root.join("Cargo.toml");
        std::fs::write(&toml, "a").unwrap();
        let (_w, rx) = Watch::new(std::slice::from_ref(&toml)).unwrap();
        for text in ["b", "c", "d"] {
            let copy = root.join("Cargo.toml.new");
            std::fs::write(&copy, text).unwrap();
            std::fs::rename(&copy, &toml).unwrap();
            let heard = until(&rx, &toml);
            assert!(!heard.contains(&copy), "not the copy, no root of its own: {heard:?}");
        }
    }

    #[test]
    fn files_added_while_it_hears_saves_never_lock_it_up() {
        let d = tempfile::tempdir().unwrap();
        let root = real(d.path());
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let (w, rx) = Watch::new(std::slice::from_ref(&src)).unwrap();
        let files: Vec<PathBuf> = (0..200)
            .map(|i| {
                let f = root.join(format!("dep{i}")).join("x.txt");
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(&f, "").unwrap();
                f
            })
            .collect();
        let saving = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let saver = std::thread::spawn({
            let (saving, src) = (saving.clone(), src.clone());
            move || {
                while saving.load(Relaxed) {
                    _ = std::fs::write(src.join("lib.rs"), "x");
                }
            }
        });
        let (done, added) = mpsc::channel();
        std::thread::spawn(move || {
            for f in files {
                w.add_files([f]);
            }
            _ = done.send(w);
        });
        let w = added.recv_timeout(Duration::from_secs(30));
        saving.store(false, Relaxed);
        saver.join().unwrap();
        assert!(w.is_ok(), "add_files and the watcher's thread wait for each other");
        drop(rx);
    }
}
