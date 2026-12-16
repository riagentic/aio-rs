// UI tests (aio's `testUI`): the real app in the page the app's window
// shows, drawn by the engine the window runs (the pinned Electron, with no
// window on screen). The views run here, in the test's thread, and reach
// the page over the same wire the window uses: DOM edits out, the page's
// events back. The test acts as a person does: elements found by their
// `data-t` handle or auto name, clicked at a point of their box with the
// mouse, typed into with the keyboard; what the page does then (focus,
// submit, scroll, observers) is the browser's own.
use super::electron::{Answered, Asked, Page};
use super::{PATIENCE, TRACES, UNSEEN, dump, failing_on_purpose, patience, wire_refusals};
pub use crate::ui::prelude::{Key, Modifiers, MouseButton};
use crate::ui::{Component, View};
use crate::{Cell, Door};
use base64::Engine;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Tall enough that every pane fits, so nothing needs scrolling to be clicked.
const VIEWPORT: (u32, u32) = (1180, 6000);

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// The test page's `window.__aioWire` (where the window's preload puts its
/// own): frames in by `__aioStep(frames)`, which hands back the frames the
/// page sent and the form submits the browser refused; `__aioFrame()` the
/// same once the page's queued work and the app's queries ran and the files
/// its events read were read, and when one
/// ran or anything watches its size or visibility, once it has drawn twice
/// (its scroll events and observers have run).
pub(crate) const BRIDGE: &str = r#"window.__aioWire = (() => {
  let on = null;
  const early = [], out = [], invalid = [];
  const bytes = (s) => { const b = atob(s), u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; };
  const text = (u) => { let s = ''; for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode.apply(null, u.subarray(i, i + 0x8000)); return btoa(s); };
  // A script asking (the interpreter checks each form it reads) is no submit.
  let asked = 0;
  for (const C of [HTMLFormElement, HTMLInputElement, HTMLSelectElement, HTMLTextAreaElement]) {
    const check = C.prototype.checkValidity;
    C.prototype.checkValidity = function () { asked++; try { return check.call(this); } finally { asked--; } };
  }
  document.addEventListener('invalid', (e) => {
    // Only a form control is invalid (a script may send `invalid` to anything).
    if (asked || !e.target.validity) return;
    const el = e.target, what = el.getAttribute('data-t') || el.getAttribute('name') || el.localName;
    invalid.push(el.validity.valueMissing ? `required field \`${what}\` is empty` : `field \`${what}\` is invalid: ${el.validationMessage}`);
  }, true);
  const take = () => ({ out: out.splice(0), invalid: invalid.splice(0) });
  window.__aioStep = (frames) => { for (const s of frames) { const f = bytes(s); on ? on(f) : early.push(f); } return take(); };
  window.__aioFrame = () => new Promise((r) => {
    const it = window.interpreter, done = () => r(take());
    // The app's queries (`__aioRun`) load as scripts: each has run first,
    // and what one did (a scroll, a focus) has drawn and told its events;
    // an event that reads its files (a submit's, a pick's) has read them.
    const ran = () => {
      if (window.__aioRunning || window.__airReading?.()) return setTimeout(ran);
      const drawn = window.__aioRan;
      window.__aioRan = false;
      if (drawn || (it && (it.resizeObserver || it.intersectionObserver))) requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done)));
      else setTimeout(done);
    };
    ran();
  });
  return { send: (u) => out.push(text(u)), listen: (f) => { on = f; early.splice(0).forEach(f); } };
})();"#;

/// How a `TestUi` mounts (aio's `testUI` options): the window size, light or
/// dark (`prefers-color-scheme`), scrollbars or none, what runs in the
/// app's root scope before its first render (a seed, a route), and the
/// hosts it may reach.
pub struct Mount {
    size: (u32, u32),
    dark: bool,
    scrollbars: bool,
    before: Vec<Box<dyn FnOnce()>>,
    network: Vec<String>,
    stubs: Vec<(String, super::electron::Stub)>,
    /// The app's cells' store ([`Mount::saved`]); empty: a new one.
    saved: Option<std::path::PathBuf>,
}

impl Default for Mount {
    fn default() -> Self {
        Self {
            size: VIEWPORT,
            dark: false,
            scrollbars: true,
            before: vec![],
            network: vec![],
            stubs: vec![],
            saved: None,
        }
    }
}

impl Mount {
    pub fn size(self, width: u32, height: u32) -> Self {
        Self { size: (width, height), ..self }
    }

    pub fn dark(self) -> Self {
        Self { dark: true, ..self }
    }

    /// No scrollbars, and no room kept for them, as headless Chromium draws
    /// a page (aio's shots); by default they show as in the app's window.
    pub fn no_scrollbars(self) -> Self {
        Self { scrollbars: false, ..self }
    }

    pub fn before(mut self, f: impl FnOnce() + 'static) -> Self {
        self.before.push(Box::new(f));
        self
    }

    /// Let the test reach `hosts` (`api.example.org`, `*` for any) besides
    /// this machine. By default a UI test refuses the real network (aio
    /// `testUI`): the page's requests elsewhere are cancelled and fail the
    /// test (take them with `failures`), and aio's own outbound requests in
    /// this test binary are held to this machine and the hosts its mounts
    /// allowed ([`crate::capabilities`]).
    pub fn network(mut self, hosts: &[&str]) -> Self {
        self.network.extend(hosts.iter().map(|h| h.to_string()));
        self
    }

    /// Answer the page's requests to `host` with `answer` (aio's `testUI({
    /// fetch })`): from before the first render, each request the page
    /// makes there (a picture, a video: what the window's policy lets a
    /// page reach) is handed to it, and never reaches the network.
    /// `Mount::fetch("cdn.example.org", |a| Answered::new(200, "image/svg+xml", SVG))`
    pub fn fetch(mut self, host: &str, answer: impl Fn(&Asked) -> Answered + Send + Sync + 'static) -> Self {
        self.stubs.push((host.into(), std::sync::Arc::new(answer)));
        self
    }

    /// The app's cells (`client!`'s, unless `main`-style code set
    /// `SOURCE` or a `before` set `HANDLE`) kept in a store of this test's
    /// own, as the app's window keeps them, instead of in memory: what
    /// [`TestUi::restart`] starts again from.
    pub fn saved(self) -> Self {
        Self { saved: Some(std::path::PathBuf::new()), ..self }
    }

    #[track_caller]
    pub fn app(self, app: fn() -> View) -> TestUi {
        self.mount(std::rc::Rc::new(app))
    }

    /// Mount one component alone, with its props (aio's `testComponent`).
    #[track_caller]
    pub fn component<P: Clone + 'static, M: 'static>(self, c: impl Component<P, M>, props: P) -> TestUi {
        self.mount(std::rc::Rc::new(move || c.call(props.clone())))
    }

    /// Open the page, then the views on air: a root shown, and a task
    /// that carries the page's frames to it and its edits back.
    #[track_caller]
    fn mount(mut self, app: std::rc::Rc<dyn Fn() -> View>) -> TestUi {
        let sandbox = crate::paths::sandbox().expect("a test sandbox");
        super::leaks::enter();
        if let Some(p) = self.saved.as_mut().filter(|p| p.as_os_str().is_empty()) {
            let dir = sandbox.root().join(format!("ui-{}", crate::uuid_v4().simple()));
            std::fs::create_dir_all(&dir).expect("the test's store folder");
            *p = dir.join("state.db");
        }
        SAVED.set(self.saved.clone().map(|p| (p, vec![])));
        UNSEEN.with_borrow_mut(|u| _ = u.get_or_insert_default());
        MOUNTED.set(MOUNTED.get() + 1);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        crate::capabilities::hold_for_tests(&self.network);
        let page = self.page();
        let (to_view, from_page) = tokio::sync::mpsc::unbounded_channel();
        let (to_page, from_view) = tokio::sync::mpsc::unbounded_channel();
        let local = tokio::task::LocalSet::new();
        let (task, view) = {
            let _in = rt.enter();
            let root = air::Root::new();
            for f in self.before {
                root.within(f);
            }
            let shown = app.clone();
            root.show(move || shown());
            let view = root.owner();
            (local.spawn_local(pump(root, from_page, to_page)), view)
        };
        Self::started(TestUi {
            task,
            local,
            view,
            to_view,
            from_view,
            video: super::video::Recorder::asked(),
            page,
            rt,
            hovering: false,
            sent: 0,
            scope: vec![],
            frozen: false,
            held: 0,
            again: self.saved.is_some().then(|| Again { mount: Mount { before: vec![], ..self }, app }),
            _sandbox: sandbox,
        })
    }

    /// The test's page, sized and themed as asked.
    #[track_caller]
    fn page(&self) -> Page {
        // An answered host is reached (the network rule lets it by), never the network.
        let reach: Vec<String> =
            self.network.iter().cloned().chain(self.stubs.iter().map(|(h, _)| h.clone())).collect();
        let page = Page::open(self.size.0, self.size.1, &reach);
        page.answer(self.stubs.clone());
        page.cmd("Emulation.setDeviceMetricsOverride", metrics(self.size));
        // A window on no screen has no focus of its own: the page behaves as
        // the focused window a person types into (`:focus`, Tab, focus events).
        page.cmd("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }));
        let scheme = super::video::scheme_asked(self.dark);
        page.cmd(
            "Emulation.setEmulatedMedia",
            json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }),
        );
        if !self.scrollbars {
            page.cmd("Emulation.setScrollbarsHidden", json!({ "hidden": true }));
        }
        page
    }

    /// The first settle, and the mount's audit.
    #[track_caller]
    fn started(mut ui: TestUi) -> TestUi {
        ui.settle();
        // Every mount is audited, as aio did: said, not failed (assert on `contrast()` for that).
        for f in ui.contrast() {
            eprintln!("aio: text a person can't read: {f}");
        }
        // Once per distinct finding in the test binary, as aio's dev mode warns once.
        static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);
        let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for f in ui.a11y() {
            if !said.contains(&f) {
                eprintln!("aio: accessibility: {f}");
                said.push(f);
            }
        }
        ui
    }
}

/// The views on air, on the window's wire: the page's frames to the root
/// (its events, its scripts' replies), the tasks run when woken, each
/// flush's edits to the page as one frame. A view's error no boundary
/// caught fails the test.
async fn pump(
    root: air::Root,
    mut from_page: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    to_page: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
) -> Result<(), String> {
    // Every `TestUi` of this thread shares its tasks' executor: a task made
    // ready wakes each one's pump (a second device beside the first).
    let woke = std::sync::Arc::new(tokio::sync::Notify::new());
    let pumps = PUMPS.with(std::sync::Arc::clone);
    {
        let mut p = pumps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        p.retain(|w| w.strong_count() > 0);
        p.push(std::sync::Arc::downgrade(&woke));
    }
    air::on_wake(move || {
        let p = pumps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        p.iter().filter_map(std::sync::Weak::upgrade).for_each(|w| w.notify_one());
    });
    loop {
        air::run_tasks();
        let edits = root.take_edits();
        if !edits.is_empty() {
            to_page.send(edits).map_err(|_| "the page is gone".to_string())?;
            // What rows that left held is dropped while the page applies the frame.
            air::drop_left();
        }
        let uncaught = root.uncaught();
        assert!(uncaught.is_empty(), "a view failed and no ErrorBoundary is above it: {}", uncaught.join("; "));
        // A fault the window draws past (a list's repeated key) fails a test.
        let faults = root.faults();
        assert!(faults.is_empty(), "{}", faults.join("; "));
        tokio::select! {
            f = from_page.recv() => match f {
                Some(f) => _ = root.event(&f),
                None => return Ok(()),
            },
            _ = woke.notified() => {}
        }
    }
}

/// Wait (up to `PATIENCE`) until every commit whose state can be read has
/// told its listeners: a view hears of a change made off the UI thread
/// only after the new state is readable, so a test could see the state,
/// act, and hit the screen from before it.
fn quiet() {
    let end = Instant::now() + PATIENCE;
    while crate::handle::TELLING.load(std::sync::atomic::Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::yield_now();
    }
}

/// The components of `after` that rendered or mounted since `before`
/// (pure): their paths (`Parent/Child`), once each.
fn churned(before: &[air::Mounted], after: &[air::Mounted]) -> Vec<String> {
    fn walk<'a>(cs: &'a [air::Mounted], at: &str, out: &mut Vec<(String, &'a air::Mounted)>) {
        for c in cs {
            let path = if at.is_empty() { c.name.to_string() } else { format!("{at}/{}", c.name) };
            out.push((path.clone(), c));
            walk(&c.children, &path, out);
        }
    }
    let (mut was, mut now) = (vec![], vec![]);
    walk(before, "", &mut was);
    walk(after, "", &mut now);
    let same = |a: &air::Mounted, b: &air::Mounted| {
        (&a.key, a.renders, a.updates, a.nodes) == (&b.key, b.renders, b.updates, b.nodes)
    };
    let mut out: Vec<String> = vec![];
    for (path, c) in now {
        if !was.iter().any(|(p, w)| *p == path && same(w, c)) && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// A failed wait names the components that rendered in its last this long.
const LATE: Duration = Duration::from_millis(500);

fn metrics((width, height): (u32, u32)) -> Value {
    json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false })
}

/// An element as a person or a screen reader meets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub tag: String,
    /// Its ARIA role: `role`, else the one its tag implies (`button`, `link`, `textbox`…).
    pub role: String,
    /// Its accessible name: `aria-label`, its `<label>`, its text, its `placeholder`.
    pub name: String,
}

/// An element's box in the window, CSS px ([`TestUi::rect`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Two animation frames: the second runs once a frame was drawn (what
/// observers and `scroll` saw is told).
const FRAMES: &str = "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))";

/// Every running CSS transition and animation that ends has ended (one
/// that ends starting another waits for that too; 5 s at most), then
/// [`FRAMES`]: the page as it rests.
const STILL: &str = "new Promise((r) => {
  const end = performance.now() + 5000;
  const step = () => {
    const ending = document.getAnimations().filter((a) => a.playState === 'running' && a.effect && Number.isFinite(a.effect.getComputedTiming().endTime));
    const left = end - performance.now();
    if (!ending.length || left <= 0) return requestAnimationFrame(() => requestAnimationFrame(r));
    const ended = Promise.all(ending.map((a) => a.finished.catch(() => {})));
    Promise.race([ended, new Promise((t) => setTimeout(t, left))]).then(() => requestAnimationFrame(step));
  };
  step();
})";

/// Text `s` put in at the caret of the focused field as a paste puts it
/// (the field's own rules apply: a line input drops a line break), told
/// by `input`; a focused editable element takes it as `insertText`.
const INSERT: &str = "(s) => {
  const el = document.activeElement;
  if (el && typeof el.setRangeText === 'function' && typeof el.selectionStart === 'number') {
    el.setRangeText(s, el.selectionStart, el.selectionEnd, 'end');
    el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: s }));
  } else document.execCommand('insertText', false, s);
}";

/// A paste of text `s` on the focused element, as the browser makes one:
/// `paste` (its `clipboardData` holds `s`), then, when no listener took
/// it, `beforeinput` and the text put in ([`INSERT`]'s way, as `insertFromPaste`).
const PASTE: &str = "(s) => {
  const el = document.activeElement || document.body, dt = new DataTransfer();
  dt.setData('text/plain', s);
  const go = el.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, composed: true, clipboardData: dt }));
  if (!go || !el.dispatchEvent(new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertFromPaste', data: s }))) return;
  if (typeof el.setRangeText === 'function' && typeof el.selectionStart === 'number') {
    el.setRangeText(s, el.selectionStart, el.selectionEnd, 'end');
    el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste', data: s }));
  } else document.execCommand('insertText', false, s);
}";

/// One mounted component ([`TestUi::components`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedComponent {
    /// Its name without its module.
    pub name: &'static str,
    /// Its `key:` in a list, as text.
    pub key: Option<String>,
    /// Times it rendered since it mounted, the first included. A body runs
    /// once (again only after a wait, a `follow` or new props): a state change shows
    /// in `updates`.
    pub renders: u32,
    /// Times one of its own holes wrote its part of the page again (what a
    /// change cost it; a child component's count is the child's).
    pub updates: u32,
    pub children: Vec<MountedComponent>,
}

/// The surface as a tree of components ([`TestUi::surface_tree`], aio's
/// `UISurfaceNode`): what each component drew, for a person or an agent
/// to read the screen by.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Surface {
    /// Its component's name; the app's own is `app`.
    pub component: String,
    /// Its `key:` in a list.
    pub key: Option<String>,
    /// From the app down: `app/List/Row[42]`.
    pub path: String,
    /// The elements a person can use or name that it drew itself (not a
    /// child component's), in document order.
    pub elements: Vec<SurfaceElement>,
    pub children: Vec<Surface>,
    /// Its visible text (spaces folded, cut at 200 characters).
    pub text: String,
}

/// An element of the [`Surface`].
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct SurfaceElement {
    /// What a test calls it: its `data-t` handle, else its auto name.
    pub name: String,
    pub tag: String,
    pub role: String,
    /// Its accessible name.
    pub label: String,
    pub handle: Option<String>,
    /// Its visible text (cut at 80 characters).
    pub text: String,
    /// A field's value.
    pub value: Option<String>,
    /// A checkbox's, a radio's or a switch's state.
    pub checked: Option<bool>,
    pub disabled: bool,
}

/// The app in a headless window, driven as a person drives it. Each `t`
/// names an element: its `data-t` handle, else its auto name
/// ([`names`](Self::names): `SaveButton`), `outer/t` one inside another,
/// `text=Skip this version` the one showing that text, or
/// `css=#cmd-0` / `css=.parts li:nth-child(2)` the one a CSS selector
/// matches (two showing that text, or matching, fail, saying so).
pub struct TestUi {
    /// The views' task (the app's views, on the window's wire).
    task: tokio::task::JoinHandle<Result<(), String>>,
    local: tokio::task::LocalSet,
    /// The app's root, where its globals live.
    view: air::Owner,
    to_view: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    from_view: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    /// Its steps as a video, when `AIO_TEST_VIDEO` asks.
    video: Option<super::video::Recorder>,
    page: Page,
    rt: tokio::runtime::Runtime,
    /// The pointer rests where `hover` put it (not where a click left it).
    hovering: bool,
    /// Bytes the views sent the page (their DOM edits and queries).
    sent: usize,
    /// The paths [`within`](TestUi::within) runs inside, outermost first.
    scope: Vec<String>,
    /// The views' clock moves only by [`advance`](TestUi::advance) (and `wait`).
    frozen: bool,
    /// The mouse buttons [`pointer`](TestUi::pointer) holds down (the
    /// DevTools protocol's `buttons` bits).
    held: u8,
    /// How to start it again ([`restart`](TestUi::restart)): its cells saved.
    again: Option<Again>,
    _sandbox: crate::paths::Sandbox,
}

/// A mount to make again: its settings, its store, its app.
struct Again {
    mount: Mount,
    app: std::rc::Rc<dyn Fn() -> View>,
}

thread_local! {
    /// The pumps of this thread's `TestUi`s, each woken when a task is ready.
    static PUMPS: std::sync::Arc<std::sync::Mutex<Vec<std::sync::Weak<tokio::sync::Notify>>>> = Default::default();
    /// How many `TestUi`s this thread has mounted now.
    static MOUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The store of the `TestUi` mounted [`Mount::saved`] on this thread,
    /// and the cells its app opened there.
    static SAVED: std::cell::RefCell<Option<(std::path::PathBuf, Vec<crate::handle::Raw>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Cell `T` on the saved store of the `TestUi` on this thread, its
/// schedules running; none mounted so: `None` (memory).
pub(crate) fn saved_source<T: Cell>() -> Option<crate::Source<T>> {
    SAVED.with_borrow_mut(|s| {
        let (path, open) = s.as_mut()?;
        let h =
            crate::Handle::<T>::open(&*path).unwrap_or_else(|e| panic!("[TestUi] its store {}: {e}", path.display()));
        drop({
            let _in = crate::rt().enter();
            h.start()
        });
        open.push(h.raw.clone());
        Some(crate::Source::Local(h))
    })
}

impl Drop for TestUi {
    fn drop(&mut self) {
        // Passed: its traces (of a failure it caught) are no longer news.
        if !std::thread::panicking() {
            let dir = trace_dir();
            _ = std::fs::remove_dir_all(&dir);
            dir.ancestors().skip(1).take(2).for_each(|d| _ = std::fs::remove_dir(d));
        }
        // The last one on its thread ends the count of refusals; one beside
        // another takes what there is so far.
        MOUNTED.set(MOUNTED.get().saturating_sub(1));
        let mine = match MOUNTED.get() {
            0 => UNSEEN.take().unwrap_or_default(),
            _ => UNSEEN.with_borrow_mut(|u| u.as_mut().map(std::mem::take).unwrap_or_default()),
        };
        let unseen = [mine, wire_refusals(), self.offline(), self.thrown()].concat();
        super::leaks::leave(super::leaks::tasks(&self.rt, 0).into_iter().collect());
        if !unseen.is_empty() && !std::thread::panicking() {
            panic!("refused and never looked at (take them with `failures`): {}", unseen.join("; "));
        }
    }
}

/// The mouse over one element ([`TestUi::pointer`]): where, which button,
/// which keys held; then what it does. Each step settles.
pub struct Pointer<'a> {
    ui: &'a mut TestUi,
    t: String,
    /// The point in the element's box (CSS px from its top-left); `None`: its centre.
    at: Option<(f64, f64)>,
    button: MouseButton,
    mods: Modifiers,
}

/// A button as the DevTools protocol names it, and its bit in `buttons`.
fn button(b: MouseButton) -> (&'static str, u8) {
    match b {
        MouseButton::Primary => ("left", 1),
        MouseButton::Secondary => ("right", 2),
        MouseButton::Auxiliary => ("middle", 4),
        MouseButton::Fourth => ("back", 8),
        MouseButton::Fifth => ("forward", 16),
        MouseButton::Unknown => ("none", 0),
    }
}

impl Pointer<'_> {
    /// At `(x, y)` CSS px from the element's top-left corner (default: the
    /// centre of what shows of it). A point that doesn't show fails.
    pub fn at(self, x: f64, y: f64) -> Self {
        Self { at: Some((x, y)), ..self }
    }

    /// With button `b` (default: the main one, `Primary`).
    pub fn button(self, b: MouseButton) -> Self {
        Self { button: b, ..self }
    }

    /// With keys `mods` held (`Modifiers::ALT | Modifiers::SHIFT`).
    pub fn with(self, mods: Modifiers) -> Self {
        Self { mods, ..self }
    }

    /// The point, in the window; checked to show, and to be the element's
    /// (not one on top of it).
    #[track_caller]
    fn point(&self, doing: &str) -> (f64, f64) {
        match self.at {
            Some((x, y)) => {
                let p = self.ui.must("point", json!({ "path": self.t, "px": [x, y], "doing": doing }));
                (p["x"].as_f64().unwrap_or(0.0), p["y"].as_f64().unwrap_or(0.0))
            }
            None => self.ui.point(&self.t, 0.5, 0.5, doing),
        }
    }

    /// One mouse event of `kind` with the button, `buttons` held after it.
    #[track_caller]
    fn send(&mut self, kind: &str, p: (f64, f64), clicks: u32) {
        let (name, bit) = button(self.button);
        let held = match kind {
            "mousePressed" => self.ui.held | bit,
            "mouseReleased" => self.ui.held & !bit,
            _ => self.ui.held,
        };
        let name = if kind == "mouseMoved" && held == 0 { "none" } else { name };
        let e = json!({ "type": kind, "x": p.0, "y": p.1, "button": name, "buttons": held, "clickCount": clicks, "modifiers": bits(self.mods) });
        self.ui.page.cmd("Input.dispatchMouseEvent", e);
        (self.ui.held, self.ui.hovering) = (held, false);
        self.ui.settle();
    }

    /// Press the button at the point (moving there first).
    #[track_caller]
    pub fn down(&mut self) -> &mut Self {
        let p = self.point("press");
        self.send("mouseMoved", p, 0);
        self.send("mousePressed", p, 1);
        self
    }

    /// Move to `(x, y)` px of the element's box, the buttons pressed still
    /// held: a drag may leave the element.
    #[track_caller]
    pub fn move_to(&mut self, x: f64, y: f64) -> &mut Self {
        let r = self.ui.rect(&self.t);
        self.at = Some((x, y));
        self.send("mouseMoved", (r.x + x, r.y + y), 0);
        self
    }

    /// Release the button where the pointer is.
    #[track_caller]
    pub fn up(&mut self) -> &mut Self {
        let p = match self.at {
            Some((x, y)) => {
                let r = self.ui.rect(&self.t);
                (r.x + x, r.y + y)
            }
            None => self.point("release"),
        };
        self.send("mouseReleased", p, 1);
        self
    }

    /// Press and release at the point: a click, or with `Secondary` a
    /// context click (`contextmenu`), with `Auxiliary` an `auxclick`.
    #[track_caller]
    pub fn click(&mut self) -> &mut Self {
        self.down().up()
    }

    /// Turn the wheel at the point by `(dx, dy)` px (`wheel`, keys held
    /// with it; what scrolls under it scrolls).
    #[track_caller]
    pub fn wheel(&mut self, dx: f64, dy: f64) -> &mut Self {
        let p = self.point("turn the wheel over");
        self.send("mouseMoved", p, 0);
        let e = json!({ "type": "mouseWheel", "x": p.0, "y": p.1, "deltaX": dx, "deltaY": dy, "modifiers": bits(self.mods) });
        self.ui.page.cmd("Input.dispatchMouseEvent", e);
        self.ui.settle();
        self
    }
}

/// The modifier keys as the DevTools protocol counts them (Alt 1, Ctrl 2, Meta 4, Shift 8).
fn bits(m: Modifiers) -> u32 {
    [(Modifiers::ALT, 1), (Modifiers::CONTROL, 2), (Modifiers::META, 4), (Modifiers::SHIFT, 8)]
        .iter()
        .filter(|(k, _)| m.contains(*k))
        .map(|(_, b)| b)
        .sum()
}

impl TestUi {
    /// Mount `app` (its globals are fresh: one app instance per test).
    #[track_caller]
    pub fn new(app: fn() -> View) -> Self {
        Mount::default().app(app)
    }

    /// Mount component `c` alone with `props` (aio's `testComponent`).
    #[track_caller]
    pub fn with<P: Clone + 'static, M: 'static>(c: impl Component<P, M>, props: P) -> Self {
        Mount::default().component(c, props)
    }

    /// Quit the app and start it again in the same test world, as a person
    /// closing and opening its window: its views unmounted, its cells' store
    /// shut down as at a quit (a held `#[coalesce]` run saved, snapshotted,
    /// closed), then a new page and a fresh app instance (its globals as it
    /// starts them; `Mount::before` doesn't run again) booting its cells
    /// from that store. Needs [`Mount::saved`]:
    /// `let mut ui = Mount::default().saved().app(App); …; let mut ui = ui.restart();`
    #[track_caller]
    pub fn restart(mut self) -> TestUi {
        let Some(Again { mount, app }) = self.again.take() else {
            panic!("restart starts the app again from its saved cells: mount it with Mount::default().saved()")
        };
        // One test still: what it left is told at its end, not here.
        super::leaks::enter();
        // The world (its store) outlives the app between the two.
        let world = crate::paths::sandbox().expect("a test sandbox");
        let open = SAVED.take().map(|(_, open)| open).unwrap_or_default();
        drop(self);
        let budget = patience();
        let cut: Vec<String> = crate::rt()
            .block_on(futures_util::future::join_all(open.iter().map(|h| h.shutdown(budget))))
            .into_iter()
            .flat_map(|d| d.aborted)
            .collect();
        assert!(cut.is_empty(), "restart: the quit cut work short: {}", cut.join("; "));
        drop(open);
        let ui = mount.mount(app);
        drop(world);
        super::leaks::leave(vec![]);
        ui
    }

    /// Take the refusals the view's calls met so far (`method: why`), and
    /// the page's refused requests and its exceptions nothing caught
    /// (`page threw: …`), so the test's end doesn't fail on them.
    #[track_caller]
    pub fn failures(&mut self) -> Vec<String> {
        let mine = UNSEEN.with_borrow_mut(|u| u.as_mut().map(std::mem::take).unwrap_or_default());
        [mine, wire_refusals(), self.offline(), self.thrown()].concat()
    }

    /// The page's exceptions nothing caught (an island's every frame), taken:
    /// one line each, a repeat counted.
    fn thrown(&self) -> Vec<String> {
        let mut seen: Vec<(String, usize)> = Vec::new();
        for t in self.page.threw() {
            match seen.iter_mut().find(|(s, _)| *s == t) {
                Some((_, n)) => *n += 1,
                None => seen.push((t, 1)),
            }
        }
        seen.into_iter()
            .map(|(t, n)| if n > 1 { format!("page threw: {t} ×{n}") } else { format!("page threw: {t}") })
            .collect()
    }

    /// The page's requests the network rule refused, taken.
    #[track_caller]
    fn offline(&self) -> Vec<String> {
        let say = |u: String| {
            format!(
                "network: the page asked for {u}: a UI test refuses the real network (allow its host with Mount::network)"
            )
        };
        self.page.refused().into_iter().map(say).collect()
    }

    /// Run the views until `until` is done; a view that panicked fails the test with its panic.
    #[track_caller]
    fn drive(&mut self, until: impl std::future::Future) {
        self.rt.block_on(self.local.run_until(until));
        if self.task.is_finished() {
            match self.rt.block_on(&mut self.task) {
                Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
                Err(e) => panic!("the views' task ended: {e}"),
                Ok(Err(e)) => panic!("the views' wire failed: {e}"),
                Ok(Ok(())) => panic!("the views ended"),
            }
        }
    }

    /// Run the views for `d` of real time; once their clock is virtual
    /// ([`advance`](Self::advance)) it stays where it is: a sleep on it
    /// would jump it to their next timer.
    #[track_caller]
    fn pause(&mut self, d: Duration) {
        if self.frozen {
            let end = Instant::now() + d;
            while Instant::now() < end {
                self.drive(tokio::task::yield_now());
                std::thread::sleep(Duration::from_millis(1));
            }
            return;
        }
        let sleep = {
            let _in = self.rt.enter();
            tokio::time::sleep(d)
        };
        self.drive(sleep);
    }

    /// Hand the page's frames to the views; a submit the browser refused
    /// (a required field left empty) fails the test. How many there were.
    #[track_caller]
    fn heard(&mut self, back: Value) -> usize {
        if let Some(why) = back["invalid"].as_array().and_then(|i| i.first()).and_then(Value::as_str) {
            panic!("the form can't be submitted: {why}");
        }
        let frames = back["out"].as_array().cloned().unwrap_or_default();
        for f in &frames {
            let bytes = f.as_str().and_then(|s| B64.decode(s).ok()).expect("a frame from the page");
            _ = self.to_view.send(bytes);
        }
        frames.len()
    }

    /// Run everything that is ready: the views' renders and tasks, their
    /// edits drawn in the page, the page's events back (mounted, focus,
    /// what its observers saw once it drew), until neither has more.
    #[track_caller]
    pub fn settle(&mut self) {
        self.settle_now();
        // A commit made off the UI thread waits up to `ui::BACKGROUND` to be
        // shown: the screen catches up before the test goes on.
        let end = Instant::now() + 2 * crate::ui::background();
        while crate::ui::telling() && Instant::now() < end {
            self.pause(Duration::from_millis(5));
            self.settle_now();
        }
        if let Some(v) = &mut self.video {
            v.snap(&self.page);
        }
    }

    /// [`settle`](Self::settle) without waiting for a commit still to be shown.
    #[track_caller]
    fn settle_now(&mut self) {
        quiet();
        let yields = || async {
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        };
        for _ in 0..10 {
            let mut late = vec![];
            for pass in 0.. {
                // The components that render in the last passes are the loop's.
                if pass == 990 {
                    late = self.drawn();
                }
                if pass == 1000 {
                    let busy = churned(&late, &self.drawn());
                    let busy =
                        if busy.is_empty() { "none (a page script or an effect?)".into() } else { busy.join(", ") };
                    panic!(
                        "the views and their page never settle: each answers the other on and on; still rendering: {busy}"
                    );
                }
                quiet();
                self.drive(yields());
                let frames: Vec<String> = std::iter::from_fn(|| self.from_view.try_recv().ok())
                    .map(|f| {
                        self.sent += f.len();
                        B64.encode(f)
                    })
                    .collect();
                let back = self.page.eval(&format!("__aioStep({})", json!(frames)));
                if self.heard(back) == 0 && frames.is_empty() {
                    break;
                }
            }
            let back = self.page.eval("__aioFrame()");
            if self.heard(back) == 0 {
                break;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn page(&self) -> &Page {
        &self.page
    }

    /// The window as a person sees it once it is still, a PNG: the live
    /// page, drawn by the window's engine (`std::fs::write("x.png",
    /// ui.shot())`), after its CSS transitions and animations ended (5 s
    /// at most; an endless one, a spinner, is drawn where it is). The
    /// pointer shows a `:hover` look only where [`hover`](Self::hover) put
    /// it: one a click left is moved off the page first.
    #[track_caller]
    pub fn shot(&self) -> Vec<u8> {
        if !self.hovering {
            self.mouse("mouseMoved", (-1.0, -1.0), false, Modifiers::empty(), 0);
        }
        self.page.eval(STILL);
        self.page.shot()
    }

    /// `js`'s value in the page (a promise awaited; a throw fails the
    /// test), then settle: what a test reads that no other call reads
    /// (`document.documentElement.scrollTop`, a canvas's pixels).
    #[track_caller]
    pub fn eval(&mut self, js: &str) -> Value {
        let v = self.page.eval(js);
        self.settle();
        v
    }

    /// `event` to the `onevent` of island `t` (a `WebIsland`, a `Browser`,
    /// or what is inside one), as if its script had emitted it, then
    /// settle: the events a test's page can't make. A `Browser`'s guest is
    /// one: the test page has no `<webview>`, so `ui.emit("web",
    /// &GuestEvent::LoadFailed { .. })` stands in for it.
    #[track_caller]
    pub fn emit(&mut self, t: &str, event: &impl serde::Serialize) {
        self.must("emit", json!({ "path": t, "v": event }));
        self.settle();
    }

    /// What island `t` (a `WebIsland`, or what is inside one) says of
    /// itself: its handle's `state()`, as JSON. An island with none fails
    /// the test, saying so. Its DOM is the page's: `ui.text("chart/css=.legend")`.
    #[track_caller]
    pub fn island_state(&self, t: &str) -> Value {
        self.must("island", json!({ "path": t }))
    }

    /// Call `method` of island `t` with `args` (its handle's
    /// `call(method, args)`; a promise is awaited), then settle: its answer, as JSON.
    #[track_caller]
    pub fn island_call(&mut self, t: &str, method: &str, args: &[Value]) -> Value {
        let v = self.must("island", json!({ "path": t, "method": method, "args": args }));
        self.settle();
        v
    }

    /// Global `g`'s value, read in the app's root scope (`ui.read(&DIALOG)`).
    #[track_caller]
    pub fn read<T: Clone + 'static>(&self, g: &'static crate::ui::Global<T>) -> T {
        self.in_root(|| g.get_untracked())
    }

    #[track_caller]
    fn in_root<R>(&self, f: impl FnOnce() -> R) -> R {
        let _in = self.rt.enter();
        let r = air::with_owner(self.view, || air::batch(f));
        // What it drew goes out with the views' next turn.
        _ = self.to_view.send(vec![]);
        r
    }

    /// Bytes the views have sent the page so far (their DOM edits and
    /// queries, as the window's wire carries them): a step's cost on the wire.
    pub fn wire_bytes(&self) -> usize {
        self.sent
    }

    /// The mounted components, as a tree (aio DevTools' `tree`): each one's
    /// name, its key in a list, its body runs (`renders`) and its holes'
    /// updates; each level in the order they were placed.
    pub fn components(&self) -> Vec<MountedComponent> {
        fn of(c: Vec<air::Mounted>) -> Vec<MountedComponent> {
            c.into_iter()
                .map(|c| MountedComponent {
                    name: c.name,
                    key: c.key,
                    renders: c.renders,
                    updates: c.updates,
                    children: of(c.children),
                })
                .collect()
        }
        of(self.drawn())
    }

    fn drawn(&self) -> Vec<air::Mounted> {
        let _in = self.rt.enter();
        air::with_owner(self.view, air::components)
    }

    /// The mounted components for the page's reader (`comp=` paths): each
    /// one's name, key, first and last node, and its parent's place.
    fn tree(&self) -> Value {
        fn flat(c: Vec<air::Mounted>, parent: Option<usize>, out: &mut Vec<Value>) {
            for c in c {
                let at = out.len();
                let (first, last) = c.nodes.unzip();
                out.push(json!({ "name": c.name, "key": c.key, "first": first, "last": last, "parent": parent }));
                flat(c.children, Some(at), out);
            }
        }
        let mut out = vec![];
        flat(self.drawn(), None, &mut out);
        out.into()
    }

    /// `op` of the page's reader (`aio::ui::SURFACE_JS`): its answer, or its
    /// refusal. A path is taken inside the [`within`](Self::within) scope.
    #[track_caller]
    fn js(&self, op: &str, mut arg: Value) -> Result<Value, String> {
        if !self.scope.is_empty()
            && let Some(o) = arg.as_object_mut()
            && o.contains_key("path")
        {
            let inside = self.scope.join("/");
            match o["path"].as_str() {
                Some("window") => {}
                Some(p) => o["path"] = format!("{inside}/{p}").into(),
                None => o["path"] = inside.into(),
            }
        }
        if op == "tree" || arg.to_string().contains("comp=") {
            arg["tree"] = self.tree();
        }
        let r = self.page.eval(&format!("__aioTest({}, {arg})", json!(op)));
        match r["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(r["ok"].clone()),
        }
    }

    /// [`js`](Self::js); a refusal fails the test with what the page shows.
    #[track_caller]
    fn must(&self, op: &str, arg: Value) -> Value {
        match self.js(op, arg) {
            Ok(v) => v,
            Err(why) => panic!("{why}{}", self.trace(&why)),
        }
    }

    /// Element `t` and its state (`data-t` handle, else auto name; `outer/t`
    /// inside `outer`; `text=Skip this version`: the one element showing that
    /// text, the button around it when it is the button's: see [`TestUi`]).
    #[track_caller]
    fn el(&self, t: &str) -> Value {
        self.must("el", json!({ "path": t }))
    }

    /// The name a test may use for each showing element a person can name,
    /// with no `data-t` needed (aio's auto names): its accessible name, then
    /// its role, as one word: `<button>Save</button>` is `SaveButton`, a
    /// field labelled "Email" is `EmailInput`, an unnamed one `Input`. The
    /// same name again, in document order, is `SaveButton2`, `SaveButton3`.
    #[track_caller]
    pub fn names(&self) -> Vec<String> {
        strings(&self.must("names", json!({})))
    }

    /// Run `f` in the app's root scope (where its globals live, and its tasks), then settle.
    #[track_caller]
    pub fn run<R>(&mut self, f: impl FnOnce() -> R) -> R {
        let r = self.in_root(f);
        self.settle();
        r
    }

    /// Let `d` of real time pass for the app's timers (intervals, springs,
    /// a toast's), then settle; after an [`advance`](Self::advance), `d` of
    /// the views' virtual time.
    #[track_caller]
    pub fn wait(&mut self, d: Duration) {
        if self.frozen {
            return self.advance(d);
        }
        let end = Instant::now() + d;
        // In slices: the render-loop tripwire counts within one.
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
            self.pause(left.min(Duration::from_millis(10)));
        }
        self.settle();
    }

    /// Move the views' clock `d` on (aio's `advance`): every timer of
    /// theirs due by then fires, in its order (a debounce, an interval, a
    /// toast's dismiss, `use_live`'s wait), then settle; a 10 s timeout is
    /// tested at once. From the first call on the views' clock is virtual:
    /// it stands still but for `advance`, and `wait(d)` is `advance(d)`. The
    /// page's own timers (a CSS transition, a page script's `setTimeout`)
    /// and the cells' schedules keep real time (schedules: `TestCells::advance`).
    #[track_caller]
    pub fn advance(&mut self, d: Duration) {
        let step = {
            let _in = self.rt.enter();
            if !std::mem::replace(&mut self.frozen, true) {
                tokio::time::pause();
            }
            // A paused clock jumps to the next timer whenever the views
            // idle: each fires at its moment, and what it starts counts from there.
            tokio::time::sleep(d)
        };
        self.drive(step);
        self.settle();
    }

    /// Move the views' clock on, `step` at a time, until `f` holds (it is
    /// asked first, and after each step settled): for a view that polls
    /// (`use_interval`) or counts down, where [`until`](Self::until) only
    /// settles and its timers never fire. Fails once `limit` of the
    /// views' time passed, with the screen. The clock is virtual from here
    /// on, as after [`advance`](Self::advance).
    /// `ui.advance_until(Duration::from_millis(16), Duration::from_secs(2), "the lobby lists a host", |ui| ui.present("host"))`
    #[track_caller]
    pub fn advance_until(&mut self, step: Duration, limit: Duration, what: &str, f: impl Fn(&Self) -> bool) {
        assert!(!step.is_zero(), "advance_until: a step of no time never gets there");
        let mut passed = Duration::ZERO;
        self.settle();
        while !f(self) {
            if passed >= limit {
                let why = format!("still not after {passed:?} of the views' time: {what}");
                panic!("{why}\n  screen:\n{}{}", self.surface(), self.trace(&why));
            }
            self.advance(step);
            passed += step;
        }
    }

    /// Settle until `f` holds (async work such as file I/O finishes off-thread); panics after 5 s.
    #[track_caller]
    pub fn until(&mut self, what: &str, f: impl Fn() -> bool) {
        self.until_within(patience(), what, f)
    }

    /// `until`, failing after `patience`; the failure shows the screen and leaves a trace.
    #[track_caller]
    pub fn until_within(&mut self, patience: Duration, what: &str, f: impl Fn() -> bool) {
        let (end, mut late) = (Instant::now() + patience, None);
        loop {
            self.mark(end, &mut late);
            self.settle();
            if self.in_root(&f) {
                // It may have turned true after that settle (a commit off
                // the UI thread): the screen catches up before the test acts.
                self.settle();
                return;
            }
            if Instant::now() >= end {
                let why = format!("timed out after {patience:?} waiting for: {what}{}", self.busy(&late));
                panic!("{why}\n  screen:\n{}{}", self.surface(), self.trace(&why));
            }
            self.pause(Duration::from_millis(10));
        }
    }

    /// The components as a wait's step begins, kept from the step in which
    /// its last stretch (`LATE` before `end`) begins: what a failure names
    /// spans that stretch and at least the whole last step, however long a
    /// step takes on a slow machine.
    fn mark(&self, end: Instant, late: &mut Option<Vec<air::Mounted>>) {
        if late.is_none() || Instant::now() + LATE < end {
            *late = Some(self.drawn());
        }
    }

    /// What a failed wait adds: the components that rendered in its last
    /// stretch (since `late`), a view that never stops among them.
    fn busy(&self, late: &Option<Vec<air::Mounted>>) -> String {
        let busy = late.as_ref().map(|l| churned(l, &self.drawn())).unwrap_or_default();
        if busy.is_empty() { String::new() } else { format!("\n  still rendering: {}", busy.join(", ")) }
    }

    /// Settle until element `t` is there and shows `want` (a change applied
    /// off-thread reaches the screen a render later; an element still to
    /// come is waited for); panics after 5 s with the screen.
    #[track_caller]
    pub fn until_text(&mut self, t: &str, want: &str) {
        self.until_shows(t, &format!("show {want:?}"), |s| s == want);
    }

    /// [`until_text`](Self::until_text) for a part of the text: `t` shows
    /// `part` somewhere in it ("The list did not load." of a longer note).
    #[track_caller]
    pub fn until_contains(&mut self, t: &str, part: &str) {
        self.until_shows(t, &format!("show {part:?} in its text"), |s| s.contains(part));
    }

    #[track_caller]
    fn until_shows(&mut self, t: &str, what: &str, ok: impl Fn(&str) -> bool) {
        let (end, mut late) = (Instant::now() + patience(), None);
        loop {
            self.mark(end, &mut late);
            let now = self.js("el", json!({ "path": t }));
            if now.as_ref().is_ok_and(|e| ok(e["text"].as_str().unwrap_or_default())) {
                return;
            }
            if Instant::now() >= end {
                let seen = match now {
                    Ok(e) => format!("it shows {:?}", e["text"].as_str().unwrap_or_default()),
                    Err(why) => why,
                };
                let why =
                    format!("timed out after {:?} waiting for {t} to {what}: {seen}{}", patience(), self.busy(&late));
                panic!("{why}\n  screen:\n{}{}", self.surface(), self.trace(&why));
            }
            self.pause(Duration::from_millis(10));
            self.settle();
        }
    }

    /// Wait until the cell's state satisfies `f` (aio's `expectCell`); a
    /// failure after 5 s says `what` and prints the state. `door` is the
    /// cell to read, any [`Door`]: its module's `Ui` (the views' door, the
    /// one `act!` calls), its source (`&*HANDLE.read_untracked()`), a `Handle`.
    ///
    /// ```ignore
    /// ui.click("AddButton");
    /// ui.expect_cell(&todos::Ui, "one todo", |s: &Todos| s.items.len() == 1);
    /// ```
    #[track_caller]
    pub fn expect_cell<T: Cell>(&mut self, door: &impl Door<T>, what: &str, f: impl Fn(&T) -> bool) {
        let (end, mut late) = (Instant::now() + patience(), None);
        loop {
            self.mark(end, &mut late);
            self.settle();
            if self.in_root(|| door.read(&f)) {
                self.settle();
                return;
            }
            if Instant::now() >= end {
                let state = self.in_root(|| door.read(|s| dump(s, 2000)));
                panic!("{what}{}\n  state: {state}{}", self.busy(&late), self.trace(what));
            }
            self.pause(Duration::from_millis(10));
        }
    }

    /// Is an element with this handle or auto name showing: in the document
    /// and not hidden by CSS (`display: none` on it or around it,
    /// `visibility`)? `<button>Lock</button>` is `LockButton` with no
    /// `data-t`: [`has_handle`](Self::has_handle) asks for the handle alone.
    #[track_caller]
    pub fn present(&self, t: &str) -> bool {
        self.must("present", json!({ "path": t })) == true
    }

    /// Is an element with `data-t` handle `t` showing (auto names don't count)?
    #[track_caller]
    pub fn has_handle(&self, t: &str) -> bool {
        self.must("present", json!({ "path": t, "handle": true })) == true
    }

    /// Every `data-t` handle in the page, sorted (showing or not).
    #[track_caller]
    pub fn handles(&self) -> Vec<String> {
        strings(&self.must("handles", json!({})))
    }

    /// Is nothing with this handle showing (never rendered, removed, or hidden)?
    #[track_caller]
    pub fn absent(&self, t: &str) -> bool {
        !self.present(t)
    }

    /// How many elements match a CSS selector.
    #[track_caller]
    pub fn count(&self, selector: &str) -> usize {
        self.must("count", json!({ "selector": selector })).as_u64().unwrap_or(0) as usize
    }

    /// Its text, all descendants joined.
    #[track_caller]
    pub fn text(&self, t: &str) -> String {
        self.el(t)["text"].as_str().unwrap_or_default().into()
    }

    /// A field's current value (a `<select>`'s: its chosen option's).
    #[track_caller]
    pub fn value(&self, t: &str) -> String {
        self.el(t)["value"].as_str().unwrap_or_default().into()
    }

    /// An attribute's value (`aria-pressed`, `href`, …); `None`: not set.
    #[track_caller]
    pub fn attr(&self, t: &str, name: &str) -> Option<String> {
        self.must("attr", json!({ "path": t, "name": name })).as_str().map(String::from)
    }

    /// A property's value now, as a script reads it (`muted`, `volume`,
    /// `indeterminate`: what the person gets, where the attribute may say
    /// otherwise); `Null`: unset, or no string, number or bool.
    #[track_caller]
    pub fn prop(&self, t: &str, name: &str) -> Value {
        self.must("prop", json!({ "path": t, "name": name }))
    }

    /// The OS turns dark (or light) while the app runs: the page's
    /// `prefers-color-scheme` changes, as on a phone at dusk.
    #[track_caller]
    pub fn set_os_dark(&mut self, dark: bool) {
        let scheme = if dark { "dark" } else { "light" };
        self.page.cmd(
            "Emulation.setEmulatedMedia",
            json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }),
        );
        self.settle();
    }

    /// A CSS property's computed value (`color`, a custom one: `--split-a`), trimmed.
    #[track_caller]
    pub fn style(&self, t: &str, property: &str) -> String {
        self.must("style", json!({ "path": t, "name": property })).as_str().unwrap_or_default().into()
    }

    /// Its box in the window, CSS px (`getBoundingClientRect`).
    #[track_caller]
    pub fn rect(&self, t: &str) -> Rect {
        let r = self.must("rect", json!({ "path": t }));
        let n = |k: &str| r[k].as_f64().unwrap_or(0.0);
        Rect { x: n("x"), y: n("y"), width: n("width"), height: n("height") }
    }

    /// Is the checkbox (or radio) checked, as the person last left it?
    #[track_caller]
    pub fn checked(&self, t: &str) -> bool {
        let Some(on) = self.el(t)["checked"].as_bool() else { panic!("data-t=\"{t}\" is no checkbox or radio") };
        on
    }

    /// Is it disabled: by its own `disabled`, or a disabled `<fieldset>` around it?
    #[track_caller]
    pub fn disabled(&self, t: &str) -> bool {
        self.el(t)["disabled"] == true
    }

    /// Is the field read-only (`readonly`)?
    #[track_caller]
    pub fn readonly(&self, t: &str) -> bool {
        self.el(t)["readonly"] == true
    }

    /// Must the field be filled in (`required`)?
    #[track_caller]
    pub fn required(&self, t: &str) -> bool {
        self.el(t)["required"] == true
    }

    /// Is the toggle button pressed (`aria-pressed="true"`)?
    #[track_caller]
    pub fn pressed(&self, t: &str) -> bool {
        self.attr(t, "aria-pressed").as_deref() == Some("true")
    }

    /// Is the disclosure or menu open (`aria-expanded="true"`)?
    #[track_caller]
    pub fn expanded(&self, t: &str) -> bool {
        self.attr(t, "aria-expanded").as_deref() == Some("true")
    }

    /// Its tag, role and accessible name.
    #[track_caller]
    pub fn info(&self, t: &str) -> Info {
        let e = self.el(t);
        let s = |k: &str| e[k].as_str().unwrap_or_default().to_string();
        Info { tag: s("tag"), role: s("role"), name: s("name") }
    }

    /// What a person can see and use, one line each, nested: every showing
    /// element with a handle, a role, or one implied by its tag (controls,
    /// links, headings), as `role "name" [handle] state` (aio's `surface()`,
    /// the digest a failure prints).
    #[track_caller]
    pub fn surface(&self) -> String {
        self.must("surface", json!({ "path": null, "rects": false })).as_str().unwrap_or_default().into()
    }

    /// aio's run-time accessibility rules (`dev-a11y.ts`) over what shows,
    /// one line each, as `<tag data-t="t">: why`: an image with no `alt`, a
    /// click with no keyboard path, a
    /// field with no label, a `<button>` with no `type`, an `<a>` with a
    /// click and no `href`, a positive `tabindex`, `aria-hidden` on what
    /// takes focus, `aria-disabled` with a click that still runs. Every
    /// mount says each new one once (as aio's dev mode); assert on it to fail.
    #[track_caller]
    pub fn a11y(&self) -> Vec<String> {
        strings(&self.must("a11y", json!({})))
    }

    /// The surface as a tree of components (aio's `surface()`): each
    /// component with its key, its path, the elements it drew and its text.
    #[track_caller]
    pub fn surface_tree(&self) -> Surface {
        serde_json::from_value(self.must("tree", json!({}))).expect("the page's surface tree")
    }

    /// The path of component `name` (with `key`, the one of that key in its
    /// list) (aio's `find(component, key)`): `comp=Row[42]`, for
    /// [`within`](Self::within) or as a path's start
    /// (`comp=Row[42]/DeleteButton`). Fails when none or several show,
    /// listing the components there.
    #[track_caller]
    pub fn find(&self, name: &str, key: Option<&str>) -> String {
        let t = match key {
            Some(k) => format!("comp={name}[{k}]"),
            None => format!("comp={name}"),
        };
        self.el(&t);
        t
    }

    /// Run `f` with every path taken inside element or component `t`
    /// (`ui.within(&ui.find("Row", Some("42")), |ui| ui.click("DeleteButton"))`):
    /// the same names in another row reach that row's. CSS counts
    /// (`count`) stay page-wide.
    #[track_caller]
    pub fn within<R>(&mut self, t: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        self.el(t);
        self.scope.push(t.to_string());
        struct Out<'a>(&'a mut TestUi);
        impl Drop for Out<'_> {
            fn drop(&mut self) {
                self.0.scope.pop();
            }
        }
        let out = Out(self);
        f(&mut *out.0)
    }

    /// Text a person can't read on its background (aio's contrast audit,
    /// from the computed styles): every showing element with text of its
    /// own whose colour over its backdrop is under WCAG AA (4.5:1, 3:1 for
    /// large text), as `<tag class="…"> "text" 2.10:1, needs 4.5:1`. A
    /// backdrop with an image can't be judged and is skipped, as is a
    /// subtree marked `data-aio-contrast="skip"` (an overlay on a video) or
    /// `data-aio-audit="off"` (no audit reads it).
    #[track_caller]
    pub fn contrast(&self) -> Vec<String> {
        crate::ui::audit::contrast(&self.must("contrast", json!({})))
    }

    /// The page's HTML, without air's anchor comments: what the app mounted, then
    /// what it put on `<body>` itself (a tooltip, a portal).
    #[track_caller]
    pub fn html(&self) -> String {
        self.must("html", json!({})).as_str().unwrap_or_default().into()
    }

    /// Write what a failure knows (why, the handles, the screen, the HTML,
    /// the page's warnings and errors) to a trace file in the test's own
    /// folder ([`trace_dir`]), keeping the newest `TRACES`; the line naming it, or "" when it can't be written (the
    /// failure itself is what matters).
    fn trace(&self, why: &str) -> String {
        if failing_on_purpose() {
            return String::new();
        }
        let read = |op: &str, arg: Value| self.js(op, arg).unwrap_or_else(|e| e.into());
        let body = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            json!({
                "why": why, "handles": read("handles", json!({})),
                "surface": read("surface", json!({ "path": null, "rects": false })),
                "html": read("html", json!({})), "console": self.page.console(),
            })
        }));
        let body = body.unwrap_or_else(|_| json!({ "why": why }));
        let dir = trace_dir();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let file = dir.join(format!("ui-{stamp}.json"));
        // Another test's passing `TestUi` removes the shared parent folders
        // while they are empty (its `Drop`), which can land between the steps
        // of `create_dir_all`: a NotFound is that race, tried again.
        let write = || std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, body.to_string()));
        let raced = |r: &std::io::Result<()>| matches!(r, Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let wrote = (0..5).map(|_| write()).find(|r| !raced(r));
        if !matches!(wrote, Some(Ok(()))) {
            return String::new();
        }
        let mut old: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        old.sort();
        for p in old.iter().take(old.len().saturating_sub(TRACES)) {
            _ = std::fs::remove_file(p);
        }
        format!("\n  trace: {}", file.display())
    }

    /// The point at fractions `(fx, fy)` of the part of element `t`'s box
    /// that shows in the window (scrolled in only when none does: a hover
    /// that scrolled would close what it opened); a hidden element, or one
    /// with no box, can't be `doing`.
    #[track_caller]
    fn point(&self, t: &str, fx: f64, fy: f64, doing: &str) -> (f64, f64) {
        let p = self.must("point", json!({ "path": t, "fx": fx, "fy": fy, "doing": doing }));
        (p["x"].as_f64().unwrap_or(0.0), p["y"].as_f64().unwrap_or(0.0))
    }

    /// One mouse event at `(x, y)`; `held`: the main button is down.
    #[track_caller]
    fn mouse(&self, kind: &str, (x, y): (f64, f64), held: bool, mods: Modifiers, clicks: u32) {
        let button = if kind == "mouseMoved" && !held { "none" } else { "left" };
        let e = json!({ "type": kind, "x": x, "y": y, "button": button, "buttons": u8::from(held), "clickCount": clicks, "modifiers": bits(mods) });
        self.page.cmd("Input.dispatchMouseEvent", e);
    }

    /// The mouse over element `t`, for what [`click`](Self::click) and
    /// [`drag_by`](Self::drag_by) don't say: another button, keys held, a
    /// point in CSS px from its box's top-left corner, a press, moves and a
    /// release apart, the wheel at a point.
    /// `ui.pointer("sheet").at(40.0, 25.0).button(MouseButton::Secondary).click()`,
    /// `ui.pointer("sheet").button(MouseButton::Auxiliary).with(Modifiers::ALT).down().move_to(90.0, 25.0).up()`.
    pub fn pointer(&mut self, t: &str) -> Pointer<'_> {
        Pointer { ui: self, t: t.into(), at: None, button: MouseButton::Primary, mods: Modifiers::empty() }
    }

    /// Move the mouse over the centre of what shows of the element (shows
    /// what `:hover` reveals; nothing scrolls while part of it shows).
    #[track_caller]
    pub fn hover(&mut self, t: &str) {
        let p = self.point(t, 0.5, 0.5, "hover");
        self.mouse("mouseMoved", p, false, Modifiers::empty(), 0);
        self.hovering = true;
        self.settle();
    }

    /// Click the element's centre, as a mouse would: move, press, release
    /// (pointer and mouse events, then `click`; a submit button submits its form).
    #[track_caller]
    pub fn click(&mut self, t: &str) {
        self.click_with(t, Modifiers::empty());
    }

    /// Click holding modifier keys (Ctrl+click to add, Shift+click to extend).
    /// As on a Mac, Ctrl+click there is the context click (no `click`): use
    /// `Modifiers::META` (Command) for what Ctrl does elsewhere.
    #[track_caller]
    pub fn click_with(&mut self, t: &str, mods: Modifiers) {
        self.click_at_with(t, 0.5, 0.5, mods);
    }

    /// Click at a point of the element, as fractions of its size (0.5, 0.5 = centre).
    /// A hidden element can't be clicked: that panics, saying why.
    #[track_caller]
    pub fn click_at(&mut self, t: &str, fx: f32, fy: f32) {
        self.click_at_with(t, fx, fy, Modifiers::empty());
    }

    /// A click whose element moved between press and release (a late
    /// layout shift) went elsewhere: that fails, saying where it went.
    #[track_caller]
    fn click_at_with(&mut self, t: &str, fx: f32, fy: f32, mods: Modifiers) {
        let p = self.point(t, fx.into(), fy.into(), "click");
        self.hovering = false;
        self.must("watch", json!({ "path": t }));
        self.mouse("mouseMoved", p, false, mods, 0);
        self.mouse("mousePressed", p, true, mods, 1);
        self.mouse("mouseReleased", p, false, mods, 1);
        self.must("pressed", json!({ "path": t }));
        self.settle();
    }

    /// Double click: two clicks, the second also a `dblclick` (as a browser sends them).
    #[track_caller]
    pub fn dblclick(&mut self, t: &str) {
        self.click(t);
        let p = self.point(t, 0.5, 0.5, "click");
        self.mouse("mousePressed", p, true, Modifiers::empty(), 2);
        self.mouse("mouseReleased", p, false, Modifiers::empty(), 2);
        self.settle();
    }

    /// Drag with the main button held from the element's centre by
    /// `(dx, dy)` pixels: down, move, up (pointer and mouse events).
    #[track_caller]
    pub fn drag_by(&mut self, t: &str, dx: f32, dy: f32) {
        self.drag_along(t, &[(dx, dy)]);
    }

    /// [`drag_by`](Self::drag_by) through each offset in turn (from the
    /// centre), released at the last: a drag that leaves the element.
    #[track_caller]
    pub fn drag_along(&mut self, t: &str, path: &[(f32, f32)]) {
        let (x, y) = self.point(t, 0.5, 0.5, "drag");
        self.hovering = false;
        let none = Modifiers::empty();
        self.mouse("mouseMoved", (x, y), false, none, 0);
        self.mouse("mousePressed", (x, y), true, none, 1);
        let mut at = (x, y);
        for (dx, dy) in path {
            at = (x + f64::from(*dx), y + f64::from(*dy));
            self.mouse("mouseMoved", at, true, none, 0);
            self.settle();
        }
        self.mouse("mouseReleased", at, false, none, 1);
        self.settle();
    }

    /// Resize the window to `width`×`height` px: laid out again, and each
    /// element whose box changed size is told (`resize`, its `ResizeObserver`).
    #[track_caller]
    pub fn resize(&mut self, width: u32, height: u32) {
        self.page.cmd("Emulation.setDeviceMetricsOverride", metrics((width, height)));
        // A page's own `ResizeObserver` hears of it with the next frame.
        self.page.eval(FRAMES);
        self.settle();
    }

    /// Turn the wheel over the element's centre by `(dx, dy)` pixels (`wheel`,
    /// and what scrolls under it scrolls).
    #[track_caller]
    pub fn wheel(&mut self, t: &str, dx: f64, dy: f64) {
        let (x, y) = self.point(t, 0.5, 0.5, "turn the wheel over");
        self.hovering = false;
        let e = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy });
        self.page.cmd("Input.dispatchMouseEvent", e);
        self.settle();
    }

    /// Pick `files` (name, MIME type, contents) in file input `t`, as a
    /// person does in its picker: `input` and `change` follow, their
    /// `e.files()` (and a form's `submit`) carrying them.
    #[track_caller]
    pub fn pick_files(&mut self, t: &str, files: &[(&str, &str, &[u8])]) {
        let files: Vec<Value> =
            files.iter().map(|(name, ty, b)| json!({ "name": name, "type": ty, "b64": B64.encode(b) })).collect();
        self.must("files", json!({ "path": t, "files": files }));
        self.settle();
    }

    /// HTML drag and drop of `t` onto `onto`: `dragstart`, `dragenter`,
    /// `dragover`, `drop`, `dragend`, sharing one data transfer.
    #[track_caller]
    pub fn drag_to(&mut self, t: &str, onto: &str) {
        self.must("drag", json!({ "path": t, "onto": onto }));
        self.settle();
    }

    /// Scroll the element to `top`/`left` pixels (`scroll` follows). It must
    /// be able to get there: a box that doesn't scroll (`overflow` visible)
    /// or a point past its end panics, saying where it stopped.
    #[track_caller]
    pub fn scroll(&mut self, t: &str, top: f64, left: f64) {
        let at = self.must("scroll", json!({ "path": t, "top": top, "left": left }));
        let n = |k: &str| at[k].as_f64().unwrap_or(0.0);
        assert!(
            (n("top") - top).abs() < 0.5 && (n("left") - left).abs() < 0.5,
            "data-t=\"{t}\" can't scroll to top {top}, left {left}: it stopped at top {}, left {} (it scrolls {}×{} px)",
            n("top"),
            n("left"),
            n("w"),
            n("h")
        );
        // The browser fires `scroll` with the next frame.
        self.page.eval(FRAMES);
        self.settle();
    }

    /// A key by its DOM name: "Enter", "Escape", "ArrowLeft", "a", " ".
    #[track_caller]
    fn key(name: &str) -> Key {
        let Ok(k) = name.parse() else {
            panic!(
                "no key is named {name:?} (DOM key names: Enter, ArrowLeft, a, …; a chord: \"ctrl+n\", \"mod+shift+k\")"
            )
        };
        k
    }

    /// A chord as `use_global_key` takes it ("ctrl+n", "mod+shift+k", see
    /// [`ChordSpec`](crate::kit::ChordSpec)): its key and modifiers (`mod`:
    /// ⌘ on macOS, else Ctrl). A lone key ("+" too) is itself (pure).
    #[track_caller]
    pub fn chord(spec: &str) -> (String, Modifiers) {
        if spec.chars().count() < 2 || !spec.contains('+') {
            return (spec.into(), Modifiers::empty());
        }
        let c = match crate::ui::chord::Chord::parse(spec) {
            Ok(c) => c,
            Err(e) => panic!("{e}"),
        };
        let cmd = if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CONTROL };
        let named = [(c.ctrl, Modifiers::CONTROL), (c.meta, Modifiers::META), (c.alt, Modifiers::ALT)];
        let mods = named
            .into_iter()
            .chain([(c.shift, Modifiers::SHIFT), (c.cmd, cmd)])
            .filter(|(on, _)| *on)
            .fold(Modifiers::empty(), |m, (_, b)| m | b);
        (c.key, mods)
    }

    /// Key `k` down and/or up on the focused element, as the keyboard sends it.
    #[track_caller]
    fn keys(&self, k: &Key, mods: Modifiers, down: bool, up: bool) {
        let name = match k {
            Key::Character(c) if c == "\n" => "Enter".to_string(),
            Key::Character(c) => c.clone(),
            k => k.to_string(),
        };
        let b = bits(mods);
        let mut e = super::cdp_key(&name, b).unwrap_or_else(|| json!({ "key": name, "code": name, "modifiers": b }));
        if down {
            let mut d = e.clone();
            let typed = d["text"].as_str().is_some_and(|t| !t.is_empty());
            d["type"] = if typed { "keyDown" } else { "rawKeyDown" }.into();
            // Editing shortcuts as the OS's own (macOS has no Ctrl+A of its own).
            if b & 6 != 0 && name.eq_ignore_ascii_case("a") {
                d["commands"] = json!(["selectAll"]);
            }
            self.page.cmd("Input.dispatchKeyEvent", d);
        }
        if up {
            e["type"] = "keyUp".into();
            e.as_object_mut().map(|o| o.remove("text"));
            self.page.cmd("Input.dispatchKeyEvent", e);
        }
    }

    /// Press one key on the focused element (`Key::Enter`, `Key::Character("a")`, …).
    #[track_caller]
    pub fn press_key(&mut self, key: Key, mods: Modifiers) {
        self.keys(&key, mods, true, true);
        self.settle();
    }

    /// Press chords one after another on the focused element as fast as a
    /// person types ahead (`["alt+e", "a", "c"]`): no step waits for the app
    /// to answer the one before, then the views settle. For what an app does
    /// with keys that come before its views caught up (aio key-settle).
    #[track_caller]
    pub fn burst(&mut self, chords: &[&str]) {
        for c in chords {
            let (key, mods) = Self::chord(c);
            self.keys(&Self::key(&key), mods, true, true);
        }
        self.settle();
    }

    /// Press a key, named as the DOM names it, on element `t` (focused
    /// first, with no click: see [`focus`](Self::focus)). Enter in a
    /// form's line input submits it (its first submit
    /// button is clicked; with none, the form all the same, as aio: `aio::page::ENTER`).
    /// A chord presses its modifiers too: `press("window", "ctrl+n")`, as
    /// `ax trigger <app> window press ctrl+n` ([`chord`](Self::chord)).
    #[track_caller]
    pub fn press(&mut self, t: &str, key: &str) {
        let (key, mods) = Self::chord(key);
        self.press_with(t, &key, mods);
    }

    /// `press`, holding modifiers (Ctrl+Enter; a modified Enter submits nothing).
    #[track_caller]
    pub fn press_with(&mut self, t: &str, key: &str, mods: Modifiers) {
        let k = Self::key(key);
        self.focus(t);
        self.press_key(k, mods);
    }

    /// Hold a key down on `t` (no keyup until `key_up`).
    #[track_caller]
    pub fn key_down(&mut self, t: &str, key: &str, mods: Modifiers) {
        let k = Self::key(key);
        self.focus(t);
        self.keys(&k, mods, true, false);
        self.settle();
    }

    /// Release a key held by `key_down`.
    #[track_caller]
    pub fn key_up(&mut self, t: &str, key: &str, mods: Modifiers) {
        let k = Self::key(key);
        self.focus(t);
        self.keys(&k, mods, false, true);
        self.settle();
    }

    /// Give `t` focus as Tab would, with no click (`focus` events, and its
    /// `:focus-visible` ring shows; nothing is clicked, chosen or
    /// submitted). One that can't take focus (no
    /// control, no `tabindex`, disabled) panics, saying why; `"window"`:
    /// none has it, keys go to the document.
    #[track_caller]
    pub fn focus(&mut self, t: &str) {
        self.must("focus", json!({ "path": t, "verb": "focus" }));
        self.settle();
    }

    /// The handle of the element with focus (`None`: none has, or it has no handle).
    #[track_caller]
    pub fn focused(&self) -> Option<String> {
        self.must("focused", json!({})).as_str().map(String::from)
    }

    /// Take focus away from `t` (`change` if it was edited, then `blur`).
    #[track_caller]
    pub fn blur(&mut self, t: &str) {
        self.must("blur", json!({ "path": t }));
        self.settle();
    }

    /// Type `text` literally, a character at a time, the app answering each
    /// before the next (as at a person's pace). A control character (`\n`,
    /// `\t`, `\u{7}`) goes in as text, as a paste would put it, never as a
    /// key: `\n` submits nothing (a line input drops it, as the browser
    /// does a pasted one). Keys are [`press`](Self::press)'s.
    #[track_caller]
    fn type_chars(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_control() {
                // Not `Input.insertText`: the browser takes its `\n` for Enter.
                self.page.eval(&format!("({INSERT})({})", json!(c.to_string())));
                self.settle();
            } else {
                self.press_key(Key::Character(c.to_string()), Modifiers::empty());
            }
        }
    }

    /// Type text literally at the end of `t`'s text (focused first, no
    /// click; a control character is text, never a key: see `press`).
    #[track_caller]
    pub fn type_text(&mut self, t: &str, text: &str) {
        self.must("usable", json!({ "path": t, "verb": "type into" }));
        self.focus(t);
        self.must("edit", json!({ "path": t, "verb": "type into", "all": false }));
        self.type_chars(text);
    }

    /// Replace the value of `t`: focus, select all (Ctrl+A), then type
    /// `text` literally (`"a\nb"` types no Enter: `press(t, "Enter")` does).
    #[track_caller]
    pub fn set_value(&mut self, t: &str, text: &str) {
        self.must("usable", json!({ "path": t, "verb": "type into" }));
        self.focus(t);
        self.keys(&Key::Character("a".into()), Modifiers::CONTROL, true, true);
        if text.is_empty() {
            // Settled: the app sees the emptied field before the next step.
            self.press_key(Key::Backspace, Modifiers::empty());
        }
        self.type_chars(text);
    }

    /// Replace the value of `t` with `text` pasted in one go (focus, select
    /// all, paste): one `paste` event carrying it (`text/plain`), then,
    /// unless the app took it (`prevent_default`), one `input`
    /// (`insertFromPaste`) with all of it, where `set_value` types a
    /// character at a time.
    #[track_caller]
    pub fn paste(&mut self, t: &str, text: &str) {
        self.must("usable", json!({ "path": t, "verb": "paste into" }));
        self.focus(t);
        self.keys(&Key::Character("a".into()), Modifiers::CONTROL, true, true);
        self.page.eval(&format!("({PASTE})({})", json!(text)));
        self.settle();
    }

    /// Empty the field `t` (as select all, delete).
    #[track_caller]
    pub fn clear(&mut self, t: &str) {
        self.set_value(t, "");
    }

    /// Pick the option of `<select>` `t` whose value is `value`: `input`,
    /// then `change`. An option that isn't there, or is disabled, can't be
    /// picked: that panics, naming the ones there.
    #[track_caller]
    pub fn select(&mut self, t: &str, value: &str) {
        self.must("select", json!({ "path": t, "verb": "select on", "value": value }));
        self.settle();
    }

    /// Tick box `t` (a click, only when it isn't ticked).
    #[track_caller]
    pub fn check(&mut self, t: &str) {
        self.set_checked(t, true);
    }

    /// Untick box `t` (a click, only when it is ticked).
    #[track_caller]
    pub fn uncheck(&mut self, t: &str) {
        self.set_checked(t, false);
    }

    /// A checkbox, radio or switch (native, or a role with `aria-checked`)
    /// clicked to `on`; anything else has no checked state, and panics.
    #[track_caller]
    fn set_checked(&mut self, t: &str, on: bool) {
        let verb = if on { "check" } else { "uncheck" };
        if self.must("checked", json!({ "path": t, "verb": verb })) != on {
            self.click(t);
        }
    }
}

/// Where this test's failure traces go: `<temp>/aio-traces/<test binary>/<test>`
/// (the test is its thread's name), removed once it passes.
fn trace_dir() -> std::path::PathBuf {
    let word = |s: &str| s.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '-' }).collect::<String>();
    let exe = std::env::current_exe().ok().and_then(|e| e.file_stem().map(|s| s.to_string_lossy().into_owned()));
    let test = std::thread::current().name().map_or_else(|| "test".into(), word);
    std::env::temp_dir().join("aio-traces").join(word(&exe.unwrap_or_default())).join(test)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_components_still_rendering_are_the_ones_mounted_or_drawn_again_since() {
        let c = |name, key: Option<&str>, renders, nodes, children| air::Mounted {
            name,
            key: key.map(String::from),
            renders,
            updates: 0,
            nodes: Some(nodes),
            children,
        };
        let row = |k, n| c("Row", Some(k), 1, (n, n), vec![]);
        let before =
            vec![c("List", None, 1, (1, 9), vec![row("a", 2), row("b", 3)]), c("Clock", None, 4, (10, 10), vec![])];
        assert!(churned(&before, &before).is_empty(), "nothing drew");
        let after =
            vec![c("List", None, 1, (1, 9), vec![row("a", 2), row("c", 11)]), c("Clock", None, 5, (10, 10), vec![])];
        assert_eq!(churned(&before, &after), ["List/Row", "Clock"], "a new row, a body run again; each once, by path");
        let remounted = vec![c("List", None, 1, (1, 9), vec![row("a", 12), row("b", 3)]), before[1].clone()];
        assert_eq!(churned(&before, &remounted), ["List/Row"], "the same key drawn anew");
    }

    #[test]
    fn modifiers_are_counted_as_the_devtools_protocol_counts_them() {
        assert_eq!(bits(Modifiers::empty()), 0);
        assert_eq!(bits(Modifiers::CONTROL | Modifiers::SHIFT), 10);
        assert_eq!(bits(Modifiers::ALT | Modifiers::META), 5);
    }

    #[test]
    fn a_claim_matches_by_key_place_as_the_app_does() {
        use crate::kit::{GlobalKeys, use_key_claim};
        use crate::ui::prelude::*;
        use std::sync::Mutex;
        static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());
        #[component]
        fn Claims() -> View {
            use_key_claim("ctrl+a", |_| HEARD.lock().unwrap().push("a".into()));
            use_key_claim("ctrl+1", |_| HEARD.lock().unwrap().push("1".into()));
            rsx! {}
        }
        #[component]
        fn ClaimApp() -> View {
            rsx! {
                GlobalKeys {
                    Claims {}
                    button { "data-t": "coach", "coach" }
                }
            }
        }
        HEARD.lock().unwrap().clear();
        let mut ui = TestUi::new(ClaimApp);
        ui.focus("coach");
        // A non-Latin letter (its US place KeyA) and AZERTY's digit row
        // (Digit1 types &): Chrome's capture-phase claim must match both.
        for (key, code) in [("ф", "KeyA"), ("&", "Digit1")] {
            let down = json!({
                "type": "rawKeyDown", "key": key, "code": code, "modifiers": bits(Modifiers::CONTROL)
            });
            ui.page.cmd("Input.dispatchKeyEvent", down.clone());
            let mut up = down;
            up["type"] = "keyUp".into();
            ui.page.cmd("Input.dispatchKeyEvent", up);
            ui.settle();
        }
        assert_eq!(*HEARD.lock().unwrap(), ["a", "1"]);
    }
}
