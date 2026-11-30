# A folder scanner

A disk-usage app: it sizes the folders under the home folder, largest
first, and opens one to size what is in it. A scan can take minutes on a
big tree, so it shows that it is working, can be cancelled, gives way to
the next folder opened, stops at a budget and says so, and never lets a
stale answer land. It is aio's `examples/disk`, ported: aio's reference
for long-running work.

You will use:

- an async method, its part before the first await shown at once;
- `#[mode(newest)]`, `#[long]` and `cx.abort` for superseded and
  cancelled scans;
- `aio::effect::blocking` for the walk, on a worker thread, checking its
  `Cancel`;
- `#[on_start]` and `cx.after` to scan when the app opens;
- `aio_shell::os::reveal` to show a folder in the file manager;
- `aio::testing::TestCells` and `TestUi` for its tests.

Every Rust block on this page compiles as a test of aio-rs's desktop
host (`aio-rs-shell`, whose `os` module it calls), and the cell's logic
runs on a real folder.

Start from an app (`ax create disk`) and put the code below in
`src/lib.rs`. The cell calls `aio_shell::os`, so the library depends on
it too: in the app's `Cargo.toml`,
`aio-shell = { package = "aio-rs-shell", path = "<the aio-rs checkout>/crates/aio-shell" }`
beside `aio`.

## 1. The cell and the walk

```rust
use aio::effect::Cancel;
use aio::prelude::*;
use std::time::{Duration, Instant};

/// One folder's size; `partial`: its walk hit the budget, `bytes` is a floor.
#[data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub partial: bool,
}

/// A scan's answer, and whether it is the whole answer.
#[data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    pub entries: Vec<Entry>,
    pub partial: bool,
    pub more: bool,
}

/// What one scan may cost: a scan kicked at boot must cost a known amount.
const MAX_ENTRIES: usize = 200;
const BUDGET: Duration = Duration::from_secs(3);

/// Live measurements: a size read five minutes ago is a lie, so never saved.
#[cell(id = "disk", persist = false)]
pub struct Disk {
    pub path: String,
    pub entries: Vec<Entry>,
    pub scanning: bool,
    pub error: Option<String>,
    pub partial: bool,
    pub more: bool,
}

#[methods]
impl Disk {
    /// Size the folders in `path` (the home folder when none). A newer
    /// `open` supersedes this one; `stop` cancels it.
    #[mode(newest)]
    #[long]
    pub async fn open(&mut self, cx: &Cx, path: Option<String>) -> Result {
        let path = path.filter(|p| !p.is_empty()).unwrap_or_else(home);
        // Committed and shown before the walk starts: the spinner.
        *self = Disk { path: path.clone(), scanning: true, ..Disk::default() };
        cx.abort("more");
        let scan: std::result::Result<Scan, String> = walk(path, Vec::new()).await;
        match scan {
            Ok(s) => (self.entries, self.partial, self.more) = (s.entries, s.partial, s.more),
            Err(e) => self.error = Some(e),
        }
        self.scanning = false;
        Ok(())
    }

    /// "Scan more": the folders the last scan did not reach, added.
    #[mode(newest)]
    #[long]
    pub async fn more(&mut self) -> Result {
        ensure!(self.more && !self.scanning, "nothing more to scan");
        self.scanning = true;
        let listed: Vec<String> = self.entries.iter().map(|e| e.name.clone()).collect();
        let scan: std::result::Result<Scan, String> = walk(self.path.clone(), listed).await;
        match scan {
            Ok(s) => {
                self.entries.extend(s.entries);
                self.entries.sort_by_key(|e| std::cmp::Reverse(e.bytes));
                self.more = s.more;
                self.partial = s.more || self.entries.iter().any(|e| e.partial);
            }
            Err(e) => self.error = Some(e),
        }
        self.scanning = false;
        Ok(())
    }

    /// Cancel: the running scan's walk stops and its later steps never
    /// write; the flag clears on the click.
    pub fn stop(&mut self, cx: &Cx) {
        cx.abort("open");
        cx.abort("more");
        self.scanning = false;
    }

    /// Up one folder: a new scan.
    pub fn up(&mut self, cx: &Cx) -> Result {
        let parent = std::path::Path::new(&self.path).parent().map(|p| p.display().to_string());
        match parent {
            Some(p) => cx.after("up", 0, "open", (Some(p),)),
            None => Ok(()),
        }
    }

    /// The folder in the desktop's file manager.
    pub async fn reveal(&mut self, path: String) -> Result {
        let shown: std::result::Result<(), String> = show(path).await;
        shown.map_err(Rejected::new)
    }

    /// The app opens on its first scan.
    #[on_start]
    pub fn first(&mut self, cx: &Cx) -> Result {
        cx.after("first", 0, "open", (None::<String>,))
    }

    /// The largest folder, for scaling the bars.
    #[derived]
    pub fn largest(&self) -> u64 {
        self.entries.first().map_or(0, |e| e.bytes)
    }
}

/// The bytes under `path`, and whether the walk stopped early.
fn size(path: &std::path::Path, cancel: &Cancel, deadline: Instant) -> (u64, bool) {
    let Ok(dir) = std::fs::read_dir(path) else { return (0, false) }; // unreadable: 0, go on
    let (mut bytes, mut partial) = (0, false);
    for e in dir.flatten() {
        if cancel.cancelled() || Instant::now() >= deadline {
            return (bytes, true);
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                let (b, p) = size(&e.path(), cancel, deadline);
                (bytes, partial) = (bytes + b, partial || p);
            }
            Ok(t) if t.is_file() => bytes += e.metadata().map_or(0, |m| m.len()),
            _ => {} // a symlink is never followed: a loop is not a size
        }
    }
    (bytes, partial)
}

/// The folders in `path` but `skip`, largest first, within the budget, on
/// a worker thread; a cancelled call stops it at its next entry.
async fn walk(path: String, skip: Vec<String>) -> std::result::Result<Scan, String> {
    let scan = aio::effect::blocking("walk", move |cancel| {
        let deadline = Instant::now() + BUDGET;
        let (mut entries, mut partial) = (Vec::new(), false);
        for e in std::fs::read_dir(&path).map_err(|e| format!("{path}: {e}"))?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !e.file_type().is_ok_and(|t| t.is_dir()) || skip.contains(&name) {
                continue;
            }
            let more = entries.len() >= MAX_ENTRIES || Instant::now() >= deadline || cancel.cancelled();
            if more {
                return Ok(Scan { entries: largest_first(entries), partial: true, more });
            }
            let (bytes, p) = size(&e.path(), cancel, deadline);
            partial |= p;
            entries.push(Entry { name, path: e.path().display().to_string(), bytes, partial: p });
        }
        Ok(Scan { entries: largest_first(entries), partial, more: false })
    });
    scan.await.map_err(|e| e.why)?
}

fn largest_first(mut e: Vec<Entry>) -> Vec<Entry> {
    e.sort_by_key(|e| std::cmp::Reverse(e.bytes));
    e
}

async fn show(path: String) -> std::result::Result<(), String> {
    aio_shell::os::reveal(path).await.map_err(|e| e.to_string())
}

/// The home folder (the test world's in a test).
fn home() -> String {
    aio::paths::user_home().display().to_string()
}

# fn main() {
use aio::testing::TestCells;
let dir = tempfile::tempdir().unwrap();
for (name, bytes) in [("photos", 5000), ("notes", 10)] {
    std::fs::create_dir(dir.path().join(name)).unwrap();
    std::fs::write(dir.path().join(name).join("a"), vec![0; bytes]).unwrap();
}
let at = dir.path().display().to_string();
let mut t = TestCells::new();
let h = t.cell::<Disk>();
t.advance(Duration::from_millis(1)); // the start hook's scan, of the (test world's) home
t.settle();
assert_eq!(h.state().path, aio::paths::user_home().display().to_string());

h.open(Some(at.clone())).unwrap();
assert!(h.state().scanning, "the part before the await is shown at once");
t.settle();
let names: Vec<String> = h.state().entries.iter().map(|e| e.name.clone()).collect();
assert_eq!(names, ["photos", "notes"], "largest first");
assert_eq!((h.state().largest(), h.state().scanning, h.state().partial), (5000, false, false));

// Cancelled at once: the walk's answer never lands.
h.open(Some(at.clone())).unwrap();
h.stop().unwrap();
t.settle();
assert!(!h.state().scanning && h.state().entries.is_empty());

// Up: a scan of the parent folder.
h.open(Some(format!("{at}/photos"))).unwrap();
t.settle();
h.up().unwrap();
t.advance(Duration::from_millis(1)); // the scheduled open's moment
t.settle();
assert_eq!((h.state().path.as_str(), h.state().entries.len()), (at.as_str(), 2));
assert!(h.more().is_err(), "nothing more: refused before any walk");

// A test never reaches the person's file manager: refused, naming the folder.
let mut shown = h.reveal(at.clone()).unwrap();
t.settle();
assert!(shown.now().is_some_and(|r| r.is_err_and(|e| e.why.contains("not opened"))));
assert_eq!(t.failures().len(), 1, "the refusal, taken");
# }
```

- **The spinner is the first part.** An async method commits what it did
  before its first await at once, so `scanning: true` is on the screen
  while the walk runs. No `transaction` and no `commit()` needed: that is
  aio's `s.$commit()` idiom, built in.
- **No stale write.** `#[mode(newest)]` makes a new `open` supersede the
  running one, and `stop` aborts it (`cx.abort("open")`): either way the
  old call's later step (the `match` after the await) is refused, so its
  answer never overwrites the newer state. aio needed `transaction: true`
  for this.
- **Cancelling stops the work, not only the answer.** The walk runs in
  `aio::effect::blocking`, whose `Cancel` turns on when the call is
  aborted or superseded; `size` checks it at each entry, so a cancelled
  scan stops spending the disk at once.
- **Long, but bounded.** `#[long]` lifts the call ceiling, which makes an
  unbounded walk a real hazard: `MAX_ENTRIES` and `BUDGET` bound each
  scan, and `partial` and `more` say it was cut short. "Scan more" goes
  on from where it stopped (the listed names skipped), where a rescan
  would repeat the same first folders.
- **Never saved.** `persist = false`: a size is a measurement of now.

## 2. The window

The trail with the button whose meaning changes while a scan runs, the
budget notice, and a row per folder with its bar:

```rust
# use aio::prelude::*;
# #[data]
# #[derive(Clone, Debug, Default, PartialEq)]
# pub struct Entry { pub name: String, pub path: String, pub bytes: u64, pub partial: bool }
# #[cell(id = "disk", persist = false)]
# pub struct Disk { pub path: String, pub entries: Vec<Entry>, pub scanning: bool, pub error: Option<String>, pub partial: bool, pub more: bool }
# #[methods]
# impl Disk {
#     pub fn open(&mut self, path: Option<String>) { self.path = path.unwrap_or_default(); self.scanning = true; }
#     pub fn more(&mut self) {}
#     pub fn stop(&mut self) { self.scanning = false; }
#     pub fn up(&mut self) {}
#     pub fn reveal(&mut self, _path: String) {}
# }
use aio::ui::prelude::*;
use aio::Result;

aio::client!(Disk, disk);

#[component]
fn Row(entry: Entry, largest: u64) -> View {
    let width = if largest > 0 { (entry.bytes as f64 / largest as f64 * 100.0).max(2.0) } else { 0.0 };
    let (open, reveal) = (entry.path.clone(), entry.path.clone());
    let size = aio::fmt::bytes(entry.bytes);
    rsx! {
        div { class: "row",
            button { class: aio::ui::btn("ghost"), "data-t": "open-{entry.name}",
                onclick: move |_| _ = act!(open(Some(open.clone()))), "{entry.name}" }
            div { class: "bar", div { style: "width:{width}%" } }
            span { if entry.partial { "≥ " } "{size}" }
            button { class: aio::ui::btn("ghost"), onclick: move |_| _ = act!(reveal(reveal.clone())), "Open" }
        }
    }
}

#[component]
pub fn App() -> View {
    use_live();
    let (path, scanning, entries) = (part(|d| &d.path), part(|d| &d.scanning), part(|d| &d.entries));
    let (error, partial, more) = (part(|d| &d.error), part(|d| &d.partial), part(|d| &d.more));
    let largest = memo(move || entries.with(|e| e.first().map_or(0, |e| e.bytes)));
    rsx! {
        main { class: "container",
            div { class: "row",
                button { "data-t": "up", onclick: |_| _ = act!(up()), "↑ Up" }
                code { "{path}" }
                if scanning.get() {
                    button { "data-t": "cancel", onclick: |_| _ = act!(stop()), "Cancel" }
                } else {
                    button { "data-t": "rescan", onclick: move |_| _ = act!(open(Some(path.get()))), "Rescan" }
                }
            }
            if let Some(e) = error.get() {
                p { role: "alert", "{e}" }
            }
            if !scanning.get() && partial.get() {
                p { "data-t": "partial",
                    if more.get() {
                        "Stopped at this scan's budget: more folders remain. "
                        button { "data-t": "more", onclick: |_| _ = act!(more()), "Scan more" }
                    } else {
                        "A folder marked ≥ ran out of time: its size is a floor. Open it to size it alone."
                    }
                }
            }
            div { "data-t": "folders",
                for e in entries.get() {
                    Row { key: "{e.path}", entry: e.clone(), largest: largest.get() }
                }
            }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(App);
ui.click("rescan");
assert!(ui.present("cancel"), "the button turns to Cancel while it scans");
ui.click("cancel");
assert!(ui.present("rescan"));
# }
```

`entries`, `scanning` and the rest are each a `part`, so a scan's answer
redraws the list and the trail's button, never the whole window; rows
are kept by their path.

## 3. Run it

```sh
ax create disk                # then the code above in src/lib.rs, aio-shell beside aio
ax dev disk                   # the window, on a first scan of the home folder
ax test disk
ax call disk disk open /var/log   # a scan from outside; the window follows
ax state disk disk --watch    # each step of a scan as it commits
```

The launcher is the template's. `ax events disk` shows each scan's
steps: the call, the walk's answer, and a superseded one's refused step.

## What maps to what

| aio's `examples/disk` | Here |
|---|---|
| `persist: "none"` | `#[cell(persist = false)]` |
| `transaction: true` + `s.$commit()` (the spinner) | the async method's first part, committed at once |
| `cancelOn: { open: ["self", "disk:stop"] }` | `#[mode(newest)]`; `cx.abort("open")` in `stop` |
| `long: ["open", "more"]` | `#[long]` |
| `s.$signal` threaded into the walk | `aio::effect::blocking`'s `Cancel` |
| `disk.server.ts` behind a dynamic import | plain functions in the library: the cell runs in the app's native process |
| `onStart: () => disk.open()` | `#[on_start]` + `cx.after(.., "open", ..)` |
| `openExternal(path)` | `aio_shell::os::reveal(path)` (or `open_path`) |
| `selectors: { largest }` | `#[derived] fn largest` |

## API

`cargo doc -p aio-rs --no-deps`: modules `aio::effect` (`blocking`,
`Cancel`), `aio::testing`; `cargo doc -p aio-rs-shell`: `aio_shell::os`.
