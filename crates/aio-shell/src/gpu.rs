//! How the window draws, and trying the GPU again. A runtime that ends
//! because its GPU failed leaves a mark (`<data>/electron/gpu-failed`): the
//! next start draws in software, the one after it asks the GPU once more (a
//! driver often fails once: an update, a sleep, a full card), and only a
//! second failure holds, until the app's next version or [`retry`].
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};

/// How the window draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawing {
    /// On the GPU (also while no window is up yet to say otherwise).
    Gpu,
    /// In software, 3D and animations slow.
    Software(Why),
}

/// Why the window draws in [software](Drawing::Software).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Why {
    /// The GPU failed here `times` times in a row: 1, and the next start
    /// asks it again by itself; from 2 on only [`retry`] does (and the
    /// app's next version). Also once it crashed so often in this run that
    /// Chromium gave it up: the next start asks it again.
    Failed { times: u32 },
    /// This machine has no GPU the window can draw on.
    NoGpu,
    /// `AIORT_GPU=software` says so.
    Asked,
}

/// This start's choice, and where its mark is.
static NOW: Mutex<Drawing> = Mutex::new(Drawing::Gpu);
static MARK: OnceLock<PathBuf> = OnceLock::new();
/// The GPU was given up in this run ([`gave_up`]).
static GAVE_UP: AtomicBool = AtomicBool::new(false);

/// How the window draws now, and why: for an app's "3D is slow here"
/// note. A machine without a GPU is known about 2 s after the window is up.
pub fn drawing() -> Drawing {
    *NOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Restart the app with its window on the GPU again, after it
/// [failed](Why::Failed) here: for a button beside that note. What is open
/// is kept as at any restart. It fails again: software, and
/// [`drawing`] counts one more. An error where the GPU didn't fail, and under
/// `ax dev`, which restarts the app itself.
pub fn retry() -> io::Result<()> {
    let (Drawing::Software(Why::Failed { .. }), Some(at)) = (drawing(), MARK.get()) else {
        return Err(io::Error::other("the GPU did not fail here: there is nothing to try again"));
    };
    // No mark: given up in this run alone, and the next start draws on it.
    if let Some(mark) = std::fs::read_to_string(at).ok().and_then(|m| Mark::read(&m)) {
        std::fs::write(at, Mark { again: true, ..mark }.line())?;
    }
    if cfg!(feature = "dev") {
        return Err(io::Error::other("the next start draws on the GPU: restart the app (ax dev runs it)"));
    }
    crate::update::restart_app()
}

/// What `gpu-failed` holds: the app's version, its failures in a row, and
/// whether the next start asks the GPU again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    version: String,
    times: u32,
    again: bool,
}

impl Mark {
    /// A mark from before 0.8.5 is its version alone: one failure.
    fn read(text: &str) -> Option<Self> {
        let mut l = text.lines();
        let version = l.next().unwrap_or_default().trim().to_string();
        let times = l.next().and_then(|n| n.trim().parse().ok()).unwrap_or(1);
        Some(Mark { version, times, again: l.next().is_some_and(|a| a.trim() == "again") })
    }

    fn line(&self) -> String {
        format!("{}\n{}\n{}", self.version, self.times, if self.again { "again\n" } else { "" })
    }
}

/// How a start of `version` draws after `mark`, and the mark it leaves for
/// the next one (pure): software after a failure; then the GPU once more;
/// after a second failure in a row, software until asked. An update (the
/// app's, often after a driver's) starts anew.
pub(crate) fn plan(mark: Option<&Mark>, version: &str) -> (Drawing, Option<Mark>) {
    match mark.filter(|m| m.version == version) {
        None => (Drawing::Gpu, None),
        Some(m) if m.again => (Drawing::Gpu, Some(m.clone())),
        Some(m) => {
            let next = Mark { again: m.times < 2, ..m.clone() };
            (Drawing::Software(Why::Failed { times: m.times }), Some(next))
        }
    }
}

/// This start's choice: its mark read (`dir`/gpu-failed) and moved on, and
/// kept for [`drawing`]. `AIORT_GPU` (`asked`) decides over it and leaves
/// the mark as it is.
pub(crate) fn start(dir: &Path, version: &str, asked: Option<&str>) -> Drawing {
    let at = MARK.get_or_init(|| dir.join("gpu-failed"));
    let mark = std::fs::read_to_string(at).ok().and_then(|m| Mark::read(&m));
    let (now, next) = match asked {
        Some("software") => (Drawing::Software(Why::Asked), None),
        Some(_) => (Drawing::Gpu, None),
        None => plan(mark.as_ref(), version),
    };
    if let Some(next) = next.filter(|n| Some(n) != mark.as_ref()) {
        _ = std::fs::write(at, next.line());
    }
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = now;
    now
}

/// Chromium gave the GPU up in this run (it crashed again and again): drawn
/// in software until a restart, which asks the GPU again ([`retry`]).
pub(crate) fn gave_up() {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(*now, Drawing::Software(Why::Failed { .. } | Why::Asked)) {
        let was = MARK.get().and_then(|at| std::fs::read_to_string(at).ok()).and_then(|m| Mark::read(&m));
        *now = Drawing::Software(Why::Failed { times: was.map_or(1, |m| m.times.saturating_add(1)) });
        GAVE_UP.store(true, SeqCst);
    }
}

/// This run ended: `failed` its GPU, or it went well (`None`: it ended badly
/// for another reason, which says nothing of the GPU). What the app's log
/// adds to the end's error.
pub(crate) fn ended(version: &str, failed: Option<bool>) -> &'static str {
    let Some(at) = MARK.get() else { return "" };
    // Drawn in software by choice: nothing was learnt of the GPU. Given up
    // in this run, it did not go well, however the run ends.
    let gave_up = GAVE_UP.load(SeqCst);
    if !gave_up && matches!(drawing(), Drawing::Software(Why::Failed { .. } | Why::Asked)) {
        return "";
    }
    let failed = failed.filter(|f| *f || !gave_up);
    match failed {
        None => "",
        Some(false) => {
            _ = std::fs::remove_file(at);
            ""
        }
        Some(true) => {
            let was = std::fs::read_to_string(at).ok().and_then(|m| Mark::read(&m));
            let times = was.filter(|m| m.version == version).map_or(1, |m| m.times.saturating_add(1));
            _ = std::fs::write(at, Mark { version: version.into(), times, again: false }.line());
            match times {
                1 => "; the GPU failed: the next start draws in software, the one after it tries the GPU again",
                _ => "; the GPU failed again: the app draws in software from its next start",
            }
        }
    }
}

/// What Chromium draws on, once it is known (main.js): software nobody
/// chose is a machine without a GPU.
pub(crate) fn told(software: bool) {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    if software && *now == Drawing::Gpu {
        *now = Drawing::Software(Why::NoGpu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_that_failed_once_is_asked_again_by_itself_and_twice_only_on_request() {
        let m = |times, again| Mark { version: "1.2.0".into(), times, again };
        let soft = |times| Drawing::Software(Why::Failed { times });
        assert_eq!(plan(None, "1.2.0"), (Drawing::Gpu, None));
        // Once: this start in software, the next on the GPU.
        assert_eq!(plan(Some(&m(1, false)), "1.2.0"), (soft(1), Some(m(1, true))));
        assert_eq!(plan(Some(&m(1, true)), "1.2.0"), (Drawing::Gpu, Some(m(1, true))));
        // Twice in a row: software, and it stays.
        assert_eq!(plan(Some(&m(2, false)), "1.2.0"), (soft(2), Some(m(2, false))));
        // Asked (`retry`), or the app's next version: the GPU.
        assert_eq!(plan(Some(&m(2, true)), "1.2.0").0, Drawing::Gpu);
        assert_eq!(plan(Some(&m(2, false)), "1.3.0"), (Drawing::Gpu, None));
        // Written and read back; a mark from before 0.8.5 is its version alone.
        for k in [m(1, false), m(2, true)] {
            assert_eq!(Mark::read(&k.line()), Some(k));
        }
        assert_eq!(Mark::read("1.2.0"), Some(m(1, false)));
    }

    /// The whole story on disk; the one test that touches this process's choice.
    #[test]
    fn a_failing_gpu_is_marked_told_and_forgotten_once_it_works() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("gpu-failed");
        let start = |asked| start(d.path(), "1.0.0", asked);
        assert_eq!(start(None), Drawing::Gpu);
        assert!(retry().is_err(), "nothing failed");
        assert!(ended("1.0.0", Some(true)).contains("tries the GPU again"));
        assert_eq!(start(None), Drawing::Software(Why::Failed { times: 1 }));
        assert_eq!(ended("1.0.0", Some(false)), "", "a good run in software says nothing of the GPU");
        assert!(at.exists());
        // By itself on the GPU again: it fails a second time.
        assert_eq!(start(None), Drawing::Gpu);
        assert_eq!(ended("1.0.0", None), "", "another failure says nothing of the GPU");
        assert!(ended("1.0.0", Some(true)).contains("failed again"));
        assert_eq!(start(None), Drawing::Software(Why::Failed { times: 2 }));
        assert_eq!(start(None), Drawing::Software(Why::Failed { times: 2 }), "it holds");
        // AIORT_GPU decides over the mark; a run that goes well on the GPU ends it.
        assert_eq!(start(Some("software")), Drawing::Software(Why::Asked));
        ended("1.0.0", Some(false));
        assert!(at.exists());
        assert_eq!(start(Some("hardware")), Drawing::Gpu);
        ended("1.0.0", Some(false));
        assert!(!at.exists());
        // A machine with no GPU: known once Chromium says what it draws on.
        assert_eq!(start(None), Drawing::Gpu);
        told(false);
        assert_eq!(drawing(), Drawing::Gpu);
        told(true);
        assert_eq!(drawing(), Drawing::Software(Why::NoGpu));
        assert!(retry().is_err());
        // Given up in a run: said, a clean end doesn't praise it, and the next start asks it.
        std::fs::write(&at, Mark { version: "1.0.0".into(), times: 1, again: true }.line()).unwrap();
        assert_eq!(start(None), Drawing::Gpu);
        gave_up();
        told(true);
        assert_eq!(drawing(), Drawing::Software(Why::Failed { times: 2 }));
        assert_eq!(ended("1.0.0", Some(false)), "");
        assert!(at.exists());
        GAVE_UP.store(false, SeqCst);
        assert_eq!(start(None), Drawing::Gpu);
        *NOW.lock().unwrap() = Drawing::Gpu;
    }
}
