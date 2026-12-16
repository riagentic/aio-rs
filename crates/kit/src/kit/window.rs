//! Window-level events (aio's `onWindowEvent`): a listener per component,
//! removed with it, that hears what reaches the app root
//! ([`GlobalKeys`](super::GlobalKeys)): every pointer move, press and key
//! anywhere in the window that no handler stopped on its way up, and the
//! window's size (its viewport's). The latest `f` runs, so it sees the latest render.
use aio_core::ui::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What reached the window.
#[derive(Clone, Debug)]
pub enum WindowEvent {
    /// The pointer moved, wherever it is: at most once per
    /// [`MOVE_MS`](super::MOVE_MS), the last move too.
    MouseMove(MouseEvent),
    MouseDown(MouseEvent),
    MouseUp(MouseEvent),
    Click(MouseEvent),
    Wheel(WheelEvent),
    /// One no global key binding took.
    KeyDown(KeyboardEvent),
    KeyUp(KeyboardEvent),
    /// The window's new size in CSS px, its viewport's (`innerWidth`,
    /// `innerHeight`), and its first. Told only when it changes: content
    /// that grows is no resize (an element's own size: its `onresize`).
    Resize {
        width: f64,
        height: f64,
    },
    /// A finger went down, wherever it is (a phone app's "the person is
    /// here" for its idle lock).
    Touch(TouchEvent),
    /// The window came back to the person: shown again from the tray or a
    /// minimize, a phone app back in front, a browser tab chosen again.
    Shown,
    /// The window left the person's sight: hidden to the tray, minimized,
    /// a phone app sent to the background, another browser tab chosen.
    Hidden,
    /// The person asked to close the window while the app holds its close
    /// ([`hold_close`](aio_core::ui::window::hold_close)): nothing closed; the
    /// app answers ([`quit`](aio_core::ui::window::quit), or lets go).
    CloseRequested,
    /// Files dropped onto the window from the desktop, by their paths, at
    /// the page's `x`, `y` in px (a desktop window; a browser gives a
    /// drop's files to the element's `ondrop`, never their paths).
    Dropped {
        paths: Vec<String>,
        x: f64,
        y: f64,
    },
    /// A native menu item the app declared (`aio_shell::Window { menu }`)
    /// was chosen: its `id`.
    Menu(String),
}

/// A listener: its id, and the latest `f`.
type Listener = (u64, Callback<WindowEvent>);

/// The window's listeners.
#[derive(Clone, Default)]
pub(super) struct Listeners {
    all: Rc<RefCell<Vec<Listener>>>,
    next: Rc<Cell<u64>>,
}

impl Listeners {
    pub(super) fn tell(&self, e: WindowEvent) {
        let all: Vec<_> = self.all.borrow().iter().map(|(_, f)| *f).collect();
        for f in all {
            f.call(e.clone());
        }
    }
}

/// Hear the window's events while this component lives (a hook). Needs a
/// [`GlobalKeys`](super::GlobalKeys) around the app.
pub fn use_window_event(f: impl FnMut(WindowEvent) + 'static) {
    let run = callback(f);
    let ls = try_context::<Listeners>().expect("use_window_event needs a GlobalKeys around the app");
    let id = once(|| {
        let id = ls.next.get();
        ls.next.set(id + 1);
        ls.all.borrow_mut().push((id, run));
        id
    });
    on_cleanup(move || ls.all.borrow_mut().retain(|(i, _)| *i != id));
}

/// Hear the window's `kind` events, any DOM event type (`"visibilitychange"`,
/// `"online"`, `"scroll"`, `"pointermove"` with no throttle), while this
/// component lives (a hook; aio's `onWindowEvent(type)`): `f` gets the
/// event's plain fields (`type`, `key`, `clientX`…) as JSON. Each event
/// crosses to the app: a frequent one costs a message each. Needs no
/// [`GlobalKeys`](super::GlobalKeys).
pub fn use_window_listener(kind: &str, f: impl FnMut(serde_json::Value) + 'static) {
    let run = callback(f);
    let (id, kind) = (serde_json::Value::from(super::use_id("win")), serde_json::Value::from(kind));
    let js = format!(
        "const f = (e) => {{ const o = {{}}; for (const k in e) {{ const v = e[k]; \
         if (v === null || ['number', 'string', 'boolean'].includes(typeof v)) o[k] = v }} aio.send(o) }}; \
         addEventListener({kind}, f, {{ passive: true }}); \
         (window.__aioOff = window.__aioOff || {{}})[{id}] = () => removeEventListener({kind}, f)"
    );
    task(move || async move {
        let mut e = eval(&js);
        while let Ok(v) = e.recv::<serde_json::Value>().await {
            run.call(v);
        }
    });
    on_cleanup(move || {
        _ = eval(&format!(
            "const off = window.__aioOff && window.__aioOff[{id}]; if (off) {{ delete window.__aioOff[{id}]; off() }}"
        ))
    });
}
