//! App-wide key bindings (aio's `onGlobalKey` and its chord strings): `"mod+s"`,
//! `"ctrl+shift+s"`, `"alt+f1"`, `"ctrl++"`, `"?"`. A chord names a keycap
//! and matches its modifiers exactly (`mod` = Ctrl or ⌘); a binding lives as
//! long as the component that made it. Bindings fire under [`GlobalKeys`],
//! the app root, and not while typing in a field unless they say so; a key
//! pressed with nothing focused (`<body>`) reaches them too (air routes it
//! to the app root). [`use_key_claim`] takes a chord before
//! anything else hears it (aio's window listener in capture mode).
use aio_core::ui::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub use aio_core::ui::chord::{Chord, Hit, keycap_match, normalize_key};

thread_local! {
    /// The key a field saw on its way up to the root, this keystroke.
    static FROM_FIELD: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Put on the `onkeydown` of an element that types though the page can't
/// tell (a canvas editor, a `div` that takes keys): global bindings then
/// leave the keystroke to it. Fields (`input`, `textarea`, `select`,
/// `contenteditable`) need nothing: the page tells their keystrokes apart.
pub fn field_key(e: &KeyboardEvent) {
    FROM_FIELD.with(|f| *f.borrow_mut() = Some(e.key().to_string()));
}

struct Binding {
    id: u64,
    chord: Chord,
    run: Callback<KeyboardEvent>,
}

#[derive(Clone, Default)]
struct Keys {
    all: Rc<RefCell<Vec<Binding>>>,
    next: Rc<Cell<u64>>,
    /// The last key pressed, while nothing else has been since: its
    /// release fires the [`Chord::tapped`] ones.
    down: Rc<RefCell<Option<KeyboardEvent>>>,
}

impl Keys {
    /// One keystroke: the bindings it fires (on a Shift-held press, one
    /// naming Shift beats one leaving it free). Typed in a field, or Space
    /// or Enter pressing a focused control (a button, a link, a checkbox:
    /// the control acts on it), only the bindings that say
    /// [`Chord::in_fields`] hear it. A keystroke a binding took goes no
    /// further (`true`).
    fn fire(&self, e: KeyboardEvent) -> bool {
        let typing = FROM_FIELD.with(|f| f.borrow_mut().take()).is_some_and(|k| k == e.key().to_string());
        if !e.is_auto_repeating() {
            *self.down.borrow_mut() = Some(e.clone());
        }
        self.run(&e, e.clone(), typing, false)
    }

    /// A key let go: the [`Chord::tapped`] bindings its press fires, if
    /// nothing else was pressed since.
    fn release(&self, e: KeyboardEvent) -> bool {
        let down = self.down.borrow_mut().take().filter(|d| d.key() == e.key());
        down.is_some_and(|d| self.run(&d, e, false, true))
    }

    /// The bindings (`tapped` or not) keydown `d` fires, handed `e`.
    fn run(&self, d: &KeyboardEvent, e: KeyboardEvent, typing: bool, tapped: bool) -> bool {
        let key = d.key().to_string();
        let typing = typing || d.in_field() || d.presses_control();
        let (code, mods, again) = (d.code().to_string(), d.modifiers(), d.is_auto_repeating());
        let (runs, matched): (Vec<Callback<KeyboardEvent>>, bool) = {
            let all = self.all.borrow();
            let hits: Vec<_> = all
                .iter()
                .filter(|b| b.chord.tapped == tapped && (!typing || b.chord.in_fields))
                .filter_map(|b| Some((b, b.chord.hit(&key, &code, mods)?)))
                .collect();
            // A held key's repeat fires only the bindings that repeat; the
            // others take it all the same (nothing else hears it).
            let taken = |b: &Binding| !again || b.chord.repeats;
            let set = hits.iter().any(|(b, h)| *h == Hit::Set && taken(b));
            let runs = hits
                .iter()
                .filter(|(b, h)| taken(b) && !(*h == Hit::Free && mods.contains(Modifiers::SHIFT) && set))
                .map(|(b, _)| b.run)
                .collect();
            (runs, !hits.is_empty())
        };
        if matched {
            e.stop_propagation();
        }
        for r in runs {
            r.call(e.clone());
        }
        matched
    }
}

/// The claims ([`use_key_claim`]): bindings of their own, and whether any is
/// mounted (the element the page tells them to is there only then).
#[derive(Clone, Copy)]
struct Claims {
    keys: Signal<Keys>,
    any: Signal<bool>,
}

impl Claims {
    /// The page's copy of the claimed chords, and the element for them.
    fn changed(self) {
        let all = self.keys.read_untracked().all.clone();
        let chords: Vec<serde_json::Value> = all
            .borrow()
            .iter()
            .map(|b| {
                let c = &b.chord;
                serde_json::json!({ "key": c.key, "ctrl": c.ctrl, "meta": c.meta, "alt": c.alt, "shift": c.shift,
                    "cmd": c.cmd, "exact": c.exact, "in_fields": c.in_fields })
            })
            .collect();
        _ = eval(&format!("window.__aioClaims = {}", serde_json::Value::from(chords)));
        let any = !all.borrow().is_empty();
        if *self.any.read_untracked() != any {
            self.any.set(any);
        }
    }
}

/// The page's half of [`use_key_claim`] (installed once, by [`GlobalKeys`]):
/// a claimed key is stopped in the window's capture phase, before any
/// element hears it, and routed to the claims' element alone, no second
/// event in the page (the pointer's moves to theirs alike). `hits` is
/// [`Chord::hit`] by the key's name (the Rust side also matches by the
/// key's place).
const PAGE_KEYS: &str = r#"(() => {
  if (window.__aioKeys) return;
  window.__aioKeys = true;
  window.__aioClaims = window.__aioClaims || [];
  const root = () => document.querySelector('[data-aio-keys]');
  // A field takes typing (air's page.js, `Raw::field`, says the same).
  const field = (t) => t instanceof HTMLInputElement ? !/^(checkbox|radio|button|submit|reset|range|color|file|image)$/.test(t.type)
    : t instanceof Element && (t.matches('textarea, select') || t.isContentEditable);
  const one = (s) => { const a = [...s]; return a.length === 1 ? a[0] : null; };
  const PUNCT = { '/': ['Slash', '?'], '=': ['Equal', '+'], '-': ['Minus', '_'], '[': ['BracketLeft', '{'], ']': ['BracketRight', '}'], '\\': ['Backslash', '|'], ';': ['Semicolon', ':'], "'": ['Quote', '"'], ',': ['Comma', '<'], '.': ['Period', '>'], '`': ['Backquote', '~'] };
  // The same keycap matching as Chord::hit (ui/chord.rs): by typed key,
  // else by a US key's place for digits, letters on a non-Latin layout,
  // and punctuation's shifted twin or Alt's glyph.
  const keycap = (bind, c, e) => {
    if (e.key.toLowerCase() === bind.toLowerCase()) return true;
    const d = one(bind);
    if (d && d >= '0' && d <= '9') return e.code === 'Digit' + d;
    const typed = one(e.key), noAscii = e.key === 'Dead' || e.key === 'Unidentified' || (typed !== null && typed.codePointAt(0) > 0x7f);
    const twin = PUNCT[bind];
    if (twin) return e.code === twin[0] && ((c.shift && e.key === twin[1]) || (c.alt && noAscii));
    return !!(d && /[a-zA-Z]/.test(d) && noAscii && e.code === 'Key' + bind.toUpperCase());
  };
  const hits = (c, e) => {
    if ((!c.in_fields && field(e.target)) || !keycap(c.key, c, e)) return false;
    const symbol = [...c.key].length === 1 && c.key.toLowerCase() === c.key.toUpperCase() && !/\d/.test(c.key);
    const want = (named, free) => named ? true : c.exact && !free ? false : null;
    const mods = [[want(c.ctrl, c.cmd), e.ctrlKey], [want(c.meta, c.cmd), e.metaKey], [want(c.alt, false), e.altKey], [want(c.shift, symbol), e.shiftKey]];
    return !mods.some(([w, on]) => w !== null && w !== on) && (!c.cmd || e.ctrlKey || e.metaKey);
  };
  addEventListener('keydown', (e) => {
    const at = root()?.querySelector('[data-aio-claimed]');
    if (!e.isTrusted || !at || !window.__aioClaims.some((c) => hits(c, e))) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    window.__airRoute(e, at);
  }, true);
  // The pointer's moves reach the window's listeners at most once per
  // MOVE_MS, the last one too (aio throttled its idle re-arm): not every
  // move crosses to the app.
  let last = 0, timer = 0, move = null;
  const send = () => {
    timer = 0;
    last = performance.now();
    const at = root()?.querySelector('[data-aio-moves]');
    if (at && move) window.__airRoute(move, at);
    move = null;
  };
  addEventListener('mousemove', (e) => {
    if (!e.isTrusted) return;
    move = e;
    if (timer) return;
    const left = MOVE_MS - (performance.now() - last);
    if (left <= 0) send(); else timer = setTimeout(send, left);
  }, { capture: true, passive: true });
})()"#;

/// How often at most the pointer's moves reach the window's listeners
/// ([`WindowEvent::MouseMove`](super::WindowEvent)), the last one too.
pub const MOVE_MS: u32 = 100;

/// The app root that global bindings and window listeners
/// ([`use_window_event`](super::use_window_event)) listen on: put it around
/// the app once; it fills the window. It takes focus when nothing inside
/// has it, so keys reach it from the start; a key pressed while nothing
/// has focus (on `<body>`) reaches it too (air routes it here).
#[component]
pub fn GlobalKeys(#[props(extends = GlobalAttributes)] attributes: Vec<Attribute>, children: View) -> View {
    use super::window::{Listeners, WindowEvent as W};
    let keys = provide(Keys::default);
    let win = provide(Listeners::default);
    let claims = provide(|| Claims { keys: Signal::new(Keys::default()), any: Signal::new(false) });
    let tell = callback(move |e| win.tell(e));
    // Shown and Hidden, from the shell (a window hidden to the tray) and
    // from the page (a phone app, a browser tab): each change told once
    // (a view starts in sight).
    let seen = once(|| std::rc::Rc::new(std::cell::Cell::new(true)));
    let sight = callback(move |shown: bool| {
        if seen.replace(shown) != shown {
            tell.call(if shown { W::Shown } else { W::Hidden })
        }
    });
    task(move || async move {
        use aio_core::ui::window::Told;
        let mut news = aio_core::ui::window::hear();
        while let Some(t) = news.recv().await {
            match t {
                Told::Shown => sight.call(true),
                Told::Hidden => sight.call(false),
                Told::CloseRequested => tell.call(W::CloseRequested),
                Told::Dropped { paths, x, y } => tell.call(W::Dropped { paths, x, y }),
                Told::Menu(id) => tell.call(W::Menu(id)),
            }
        }
    });
    task(move || async move {
        let mut e = eval(
            "const tell = () => aio.send(!document.hidden); tell(); document.addEventListener('visibilitychange', tell)",
        );
        while let Ok(shown) = e.recv::<bool>().await {
            sight.call(shown);
        }
    });
    // The window's size, not the root's: that grows with its content, so an
    // app that grows on a resize would hear one after the other, forever.
    task(move || async move {
        let mut e = eval(
            "let w, h; const tell = () => { if (innerWidth === w && innerHeight === h) return; \
             w = innerWidth; h = innerHeight; aio.send([w, h]) }; addEventListener('resize', tell); tell()",
        );
        while let Ok((width, height)) = e.recv::<(f64, f64)>().await {
            tell.call(W::Resize { width, height });
        }
    });
    rsx! {
        div {
            class: "aio-keys",
            "data-aio-keys": "",
            tabindex: "-1",
            onmounted: move |e| {
                _ = eval(&PAGE_KEYS.replace("MOVE_MS", &MOVE_MS.to_string()));
                e.run(super::FOCUS_IN)
            },
            onkeydown: move |e| {
                if !keys.fire(e.clone()) {
                    tell.call(W::KeyDown(e))
                }
            },
            onkeyup: move |e| {
                if !keys.release(e.clone()) {
                    tell.call(W::KeyUp(e))
                }
            },
            onmousedown: move |e| {
                keys.down.take();
                tell.call(W::MouseDown(e))
            },
            onmouseup: move |e| tell.call(W::MouseUp(e)),
            onclick: move |e| tell.call(W::Click(e)),
            onwheel: move |e| tell.call(W::Wheel(e)),
            ontouchstart: move |e| tell.call(W::Touch(e)),
            ..attributes,
            // The page tells the pointer's moves here, MOVE_MS apart.
            div { "data-aio-moves": "", hidden: true, onmousemove: move |e| tell.call(W::MouseMove(e)) }
            if (claims.any).get() {
                div {
                    "data-aio-claimed": "",
                    hidden: true,
                    onkeydown: move |e| {
                        // Claimed: nothing else hears it, the root's bindings neither
                        // (a key held before is no longer tapped alone).
                        e.stop_propagation();
                        keys.down.take();
                        let k = claims.keys.read_untracked().clone();
                        k.fire(e);
                    },
                }
            }
            {children}
        }
    }
}

/// Take `chord` before anything else hears it, wherever the focus is (a
/// dialog's field, a button, nothing), while this component is mounted
/// (aio's window listener in capture mode that stops the key): `f` gets it,
/// and no element's handler, binding or browser default does. Not while
/// typing in a field unless the chord says so ([`Chord::in_fields`]). Mount
/// it only while it should take the key (a component under an `if`). Needs
/// a [`GlobalKeys`] around the app.
pub fn use_key_claim(chord: impl Into<ChordSpec>, f: impl FnMut(KeyboardEvent) + 'static) {
    let chord = chord.into().chord();
    assert!(!chord.tapped, "use_key_claim takes a key as it goes down: a tapped chord is use_global_key's");
    let run = callback(f);
    let claims = try_context::<Claims>().expect("use_key_claim needs a GlobalKeys around the app");
    let keys = claims.keys.read_untracked().clone();
    let id = once(|| {
        let id = keys.next.get();
        keys.next.set(id + 1);
        keys.all.borrow_mut().push(Binding { id, chord: chord.clone(), run });
        id
    });
    // Told once it rendered (the claims' element is the root's to render).
    effect(move || claims.changed());
    let moved = keys.all.borrow_mut().iter_mut().find(|b| b.id == id).is_some_and(|b| {
        let moved = b.chord != chord;
        b.chord = chord;
        moved
    });
    if moved {
        claims.changed();
    }
    on_cleanup(move || {
        claims.keys.read_untracked().all.borrow_mut().retain(|b| b.id != id);
        claims.changed();
    });
}

/// Run `f` on `chord` (a spec, or a [`Chord`]) while this component is
/// mounted. Needs a [`GlobalKeys`] above it. A bad spec panics: it is the
/// app's code, not its data.
pub fn use_global_key(chord: impl Into<ChordSpec>, f: impl FnMut(KeyboardEvent) + 'static) {
    use_global_keys([(chord, f)]);
}

/// [`use_global_key`] for a list, as one hook (hooks can't be called in a
/// loop): `use_global_keys(PAGES.iter().map(|&p| (p.key, move |_| page.set(p))))`.
/// The list is the first render's; a later render may change its chords.
pub fn use_global_keys<C: Into<ChordSpec>, F: FnMut(KeyboardEvent) + 'static>(list: impl IntoIterator<Item = (C, F)>) {
    let keys = try_context::<Keys>().expect("use_global_key needs a GlobalKeys around the app");
    let (chords, mut runs): (Vec<Chord>, Vec<F>) = list.into_iter().map(|(c, f)| (c.into().chord(), f)).unzip();
    let id = once(|| {
        let id = keys.next.get();
        keys.next.set(id + 1);
        let bound =
            chords.iter().zip(runs.drain(..)).map(|(c, f)| Binding { id, chord: c.clone(), run: Callback::new(f) });
        keys.all.borrow_mut().extend(bound);
        id
    });
    for (b, c) in keys.all.borrow_mut().iter_mut().filter(|b| b.id == id).zip(chords) {
        b.chord = c;
    }
    on_cleanup(move || keys.all.borrow_mut().retain(|b| b.id != id));
}

/// A chord as [`use_global_key`] and [`use_key_claim`] take it: a `&str` or
/// `String` ([`Chord::parse`]) or a [`Chord`]. The words, case-insensitive, joined
/// by `+`: modifiers first — `ctrl` (`control`), `meta` (`cmd`, `command`,
/// `super`), `alt` (`option`), `shift`, and `mod` (Ctrl, or ⌘ on macOS: a
/// shortcut's usual key) — then one key: a character (`k`, `/`, `+` as in
/// `ctrl++`) or a DOM key name (`Enter`/`return`, `Escape`/`esc`, `space`,
/// `Tab`, `Backspace`, `Delete`/`del`, `Insert`, `Home`, `End`, `PageUp`,
/// `PageDown`, `ArrowUp`/`up` and the other arrows, `F1`…`F24`, a modifier
/// itself: `super`, `ctrl+shift`, [`Chord::tapped`] alone). Modifiers
/// not named must be up ([`Chord::loose`] lets them be). `"mod+k"`,
/// `"ctrl+shift+s"`, `"alt+f4"`, `"?"`. `ax trigger <app> window press
/// <chord>` and `TestUi::press` take the same words.
pub struct ChordSpec(Result<Chord, String>);

impl ChordSpec {
    /// Its chord; a bad spec panics (it is the app's code).
    fn chord(self) -> Chord {
        self.0.unwrap_or_else(|e| panic!("{e}"))
    }
}

impl From<&str> for ChordSpec {
    fn from(s: &str) -> Self {
        Self(Chord::parse(s))
    }
}

impl From<String> for ChordSpec {
    fn from(s: String) -> Self {
        Self(Chord::parse(&s))
    }
}

impl From<Chord> for ChordSpec {
    fn from(c: Chord) -> Self {
        Self(Ok(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(spec: &str) -> Chord {
        Chord::parse(spec).unwrap()
    }

    #[test]
    fn chords_parse_into_a_key_and_its_modifiers() {
        let ctrl = |key: &str| Chord { key: key.into(), ctrl: true, exact: true, ..Chord::default() };
        assert_eq!(c("ctrl+s"), ctrl("s"));
        assert_eq!(c("Ctrl+Shift+S"), Chord { shift: true, ..ctrl("S") });
        assert_eq!(c("mod+k"), Chord { key: "k".into(), cmd: true, exact: true, ..Chord::default() });
        assert_eq!(c("alt+f1").key, "F1");
        let esc = c("cmd+option+esc");
        assert!(esc.meta && esc.alt && esc.key == "Escape");
        assert_eq!(c("ctrl++"), ctrl("+"));
        assert_eq!(c("+").key, "+");
        assert_eq!(c("?").key, "?");
        assert!(Chord::parse("hyper+k").unwrap_err().contains("\"hyper\" is not a modifier"));
        assert!(Chord::parse("ctrl+").unwrap_err().contains("no key after the last +"));
    }

    #[test]
    fn key_names_take_their_keyboard_event_spelling() {
        assert_eq!(normalize_key("enter"), "Enter");
        assert_eq!(normalize_key("esc"), "Escape");
        assert_eq!(normalize_key("space"), " ");
        assert_eq!(normalize_key("f5"), "F5");
        assert_eq!(normalize_key("f25"), "f25");
        assert_eq!(normalize_key("K"), "K");
        assert_eq!(normalize_key("left"), "ArrowLeft");
        assert_eq!(
            ["super", "cmd", "ctrl", "option", "shift"].map(normalize_key),
            ["Meta", "Meta", "Control", "Alt", "Shift"]
        );
    }

    #[test]
    fn a_modifier_is_a_key_held_as_it_goes_down() {
        let meta = c("super");
        assert_eq!(meta, Chord { key: "Meta".into(), meta: true, exact: true, ..Chord::default() });
        assert!(meta.hit("Meta", "MetaLeft", Modifiers::META).is_some());
        assert!(meta.hit("Meta", "MetaLeft", Modifiers::META | CTRL).is_none());
        assert!(c("ctrl+shift").hit("Shift", "ShiftLeft", CTRL | SHIFT).is_some());
        assert!(meta.tapped().tapped);
    }

    const CTRL: Modifiers = Modifiers::CONTROL;
    const SHIFT: Modifiers = Modifiers::SHIFT;

    #[test]
    fn a_chord_matches_its_modifiers_exactly() {
        let save = c("ctrl+s");
        assert_eq!(save.hit("s", "KeyS", CTRL), Some(Hit::Set), "exact: Shift is named up");
        for m in [Modifiers::empty(), CTRL | Modifiers::ALT, Modifiers::META] {
            assert_eq!(save.hit("s", "KeyS", m), None, "{m:?}");
        }
        assert_eq!(c("ctrl+shift+s").hit("S", "KeyS", CTRL | SHIFT), Some(Hit::Set), "the key matches in any case");
        let palette = c("mod+k");
        assert!(palette.hit("k", "KeyK", CTRL).is_some() && palette.hit("k", "KeyK", Modifiers::META).is_some());
        assert!(
            palette.hit("k", "KeyK", CTRL | SHIFT).is_none() && palette.hit("k", "KeyK", Modifiers::empty()).is_none()
        );
        assert!(c("alt+f1").hit("F1", "F1", Modifiers::ALT).is_some());
        assert!(c("alt+f1").hit("F1", "F1", Modifiers::ALT | CTRL).is_none());
        let zoom = c("ctrl++");
        assert_eq!(zoom.hit("+", "Equal", CTRL | SHIFT), Some(Hit::Free), "Shift types +: free");
        assert!(c("ctrl+?").hit("?", "Slash", CTRL | SHIFT).is_some());
        assert!(c("mod+e").loose().hit("E", "KeyE", CTRL | SHIFT).is_some(), "loose: Shift doesn't matter");
    }

    #[test]
    fn a_chord_names_a_keycap_not_the_character_it_types() {
        assert!(c("ctrl+shift+1").hit("!", "Digit1", CTRL | SHIFT).is_some(), "Shift+1 types !");
        assert!(c("ctrl+1").hit("&", "Digit1", CTRL).is_some(), "AZERTY digit row");
        assert!(c("ctrl+1").hit("!", "Digit1", CTRL | SHIFT).is_none(), "Shift is a real modifier on a digit");
        assert!(c("alt+f").hit("ƒ", "KeyF", Modifiers::ALT).is_some(), "macOS Alt+F types ƒ");
        assert!(c("ctrl+a").hit("ф", "KeyA", CTRL).is_some(), "a non-Latin layout");
        assert!(c("ctrl+m").hit(",", "KeyM", CTRL).is_none(), "an ASCII key is never re-read");
        assert!(c("ctrl+shift+/").hit("?", "Slash", CTRL | SHIFT).is_some());
        assert!(c("alt+/").hit("÷", "Slash", Modifiers::ALT).is_some());
        assert!(!keycap_match("/", "!", "Slash", true, false), "AZERTY's Slash key types !");
    }
}
