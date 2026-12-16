//! Islands (aio's `island`, `reactIsland`): a box of the page drawn by the
//! app's own JS (an npm library, a React component, WebGL), with typed props
//! in and typed events out. The view owns where the box is; the JS owns what
//! is inside it, and the view never diffs there.
//!
//! An [`Island`]'s script is the body of a function that returns
//! `mount(el, props, emit)`, which draws into `el` and returns
//! `{ update(props), unmount() }` (both optional), or just its unmount
//! function. It runs once per page, shared by every box of that island;
//! `emit(v)` sends `v` to the box's `onevent`. A prop change calls `update`
//! in place (no remount, the JS keeps its state; with no `update`: unmount,
//! then mount anew); the box going away calls `unmount`. A script or `mount` that
//! throws leaves the box as it was (its `loading`) and says which half
//! failed in the app's log.
//!
//! A stream goes in by an [`IslandPort`], not by props: `port.send(&v)`
//! and `port.send_bytes(&b)` reach the handle's `on(data)` (the JSON value,
//! or a `Uint8Array`), one message each, nothing resent or compared.
//! What lives in the island is read and called by its handle's `state()`
//! and `call(method, args)`: `ax state <app> island:<path>`, and
//! [`TestUi::island_state`](aio_core::testing::TestUi::island_state) in a test.
//!
//! **Trust.** An island's script runs in the page itself: it shares the
//! page's DOM and its wire to the app, so it acts with the app's rights
//! (the page's policy still holds: no `eval`, no connection, no script from
//! elsewhere). That is right for the app's own code. A library the app
//! doesn't vouch for, or one fed untrusted input, goes in a
//! [`sandboxed`](Island::sandboxed) island: an iframe of an origin of its
//! own, with no page DOM, no wire, no storage and no cookies, reached only
//! through its props and `emit`. It draws into its own document (`el` is
//! its `<body>`, the box's size; the app's CSS is not there).
//!
//! The page loads nothing from the network: bundle the library into one
//! script (`esbuild x.js --bundle --format=iife --global-name=m
//! --footer:js='return m.default'`) and give it with `include_str!`.
use super::join;
use aio_core::ui::prelude::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::Location;
use std::rc::Rc;

/// An island's script, and how it mounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Island {
    src: &'static str,
    react: bool,
    sandbox: bool,
    /// Where it was made: its script's name in the page.
    at: &'static Location<'static>,
}

impl Island {
    /// A script returning `mount(el, props, emit)`. The page names it by
    /// where it was made (`aio-island/src/game.rs-L12.js`): stacks,
    /// profiles and DevTools show that name and the script's own lines.
    #[track_caller]
    pub const fn js(src: &'static str) -> Self {
        Self { src, react: false, sandbox: false, at: Location::caller() }
    }

    /// A React component (aio's `reactIsland`): a script returning
    /// `{ react, reactDomClient, component }` (React, `react-dom/client`, and
    /// the component or its module), all from the app's own bundle, so aio
    /// depends on no React. The component gets the props, and `emit`.
    #[track_caller]
    pub const fn react(src: &'static str) -> Self {
        Self { src, react: true, sandbox: false, at: Location::caller() }
    }

    /// Run it in a sandboxed iframe of its own (see the module's Trust):
    /// for a library the app doesn't vouch for. Each box gets its own
    /// frame; props, `update`, `unmount` and `emit` work as in the page.
    pub const fn sandboxed(self) -> Self {
        Self { sandbox: true, ..self }
    }

    /// The script's key in the page: one per script and kind.
    fn key(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.src, self.react, self.sandbox).hash(&mut h);
        format!("{:016x}", h.finish())
    }

    /// What the page calls its script.
    fn name(&self) -> String {
        let file = self.at.file().replace('\\', "/");
        format!("aio-island/{}-L{}.js", file.trim_start_matches('/'), self.at.line())
    }

    /// The expression for its `mount`: the script starts on the line it
    /// is put on (its lines are the script's), and names it.
    fn module(&self) -> String {
        let (head, tail) = match self.react {
            false => ("", ""),
            true => (REACT, ")"),
        };
        format!("{head}{RUN}{}\n}})(){tail}\n//# sourceURL={}\n", self.src, self.name())
    }

    /// Its script's load, on one line up to the script: the page notes
    /// where on that line the script begins (its length, and the address a
    /// profile calls it by), so `I.why`
    /// says a place on its first line as the script counts it. A minified
    /// bundle is all first line.
    fn load(&self) -> String {
        let name = json!(self.name());
        let mark = "new Error().stack.split('\\n')[1]";
        let rest =
            format!(") || [])[1] - 1 + SKIP, {}, (document.currentScript || 0).src]; const f = ", self.src.len());
        let before = if self.react { REACT.len() } else { 0 } + RUN.len();
        // The same width whatever the number.
        let skip = mark.len() + rest.len() - "SKIP".len() + 4 + before;
        format!(
            "I.at[{name}] = [+(/:(\\d+)\\)?$/.exec({mark}{}{}",
            rest.replacen("SKIP", &format!("{skip:>4}"), 1),
            self.module()
        )
    }
}

/// What opens the function an island's script is the body of.
const RUN: &str = "(function(){";

/// A React island's `mount`, made of what its script returned.
const REACT: &str = "((m) => { const C = m.component && m.component.default || m.component;\
     return (el, props, emit) => { const root = m.reactDomClient.createRoot(el);\
     const draw = (p) => root.render(m.react.createElement(C, Object.assign({}, p, { emit })));\
     draw(props); return { update: draw, unmount: () => root.unmount() }; }; })(";

/// A channel into a mounted island, for what is no prop: a stream of
/// ticks, frames, samples. Make one with [`use_island_port`], give it to
/// the [`WebIsland`] (`port`), and send from a handler, an effect or a
/// task of the view. Each message is handed to the `on(data)` of the
/// handle the island's `mount` returned, in the order sent; props are not
/// touched, and nothing is kept or compared. What is sent before the
/// island mounted waits for it; an island that failed to load, or left
/// the view, takes nothing.
#[derive(Clone, Default)]
pub struct IslandPort(Rc<RefCell<Port>>);

/// One message of a port, as sent.
enum Msg {
    Json(String),
    Bytes(Vec<u8>),
}

/// A port's island: still to mount (its messages wait), mounted, or gone.
enum Port {
    Waiting(Vec<Msg>),
    Open(Eval),
    Gone,
}

impl Default for Port {
    fn default() -> Self {
        Self::Waiting(vec![])
    }
}

impl PartialEq for IslandPort {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for IslandPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IslandPort")
    }
}

impl IslandPort {
    /// `v` as JSON to the island's `on(data)`: `data` is the parsed value.
    pub fn send(&self, v: &impl Serialize) {
        match serde_json::to_string(v) {
            Ok(json) => self.put(Msg::Json(format!("[1,{json}]"))),
            Err(e) => aio_core::warn!(cat: "ui", "[island] a message is no JSON: {e}"),
        }
    }

    /// `bytes` as they are to the island's `on(data)`: `data` is a
    /// `Uint8Array` of its own (no JSON, no base64).
    pub fn send_bytes(&self, bytes: &[u8]) {
        match &mut *self.0.borrow_mut() {
            Port::Waiting(held) => held.push(Msg::Bytes(bytes.to_vec())),
            Port::Open(ev) => _ = ev.send_bytes(bytes),
            Port::Gone => {}
        }
    }

    fn put(&self, m: Msg) {
        match &mut *self.0.borrow_mut() {
            Port::Waiting(held) => held.push(m),
            Port::Open(ev) => deliver(ev, m),
            Port::Gone => {}
        }
    }

    /// A box starts mounting: what was sent so far waits for it.
    fn wait(&self) {
        let mut p = self.0.borrow_mut();
        if !matches!(*p, Port::Waiting(_)) {
            *p = Port::default();
        }
    }

    /// The box mounted by `ev`: what waited goes in, in order.
    fn open(&self, ev: &Eval) {
        if let Port::Waiting(held) = std::mem::replace(&mut *self.0.borrow_mut(), Port::Open(ev.clone())) {
            held.into_iter().for_each(|m| deliver(ev, m));
        }
    }

    /// The box failed to mount, or left: what waited is dropped.
    fn close(&self) {
        *self.0.borrow_mut() = Port::Gone;
    }

    fn waiting(&self) -> bool {
        matches!(*self.0.borrow(), Port::Waiting(_))
    }
}

fn deliver(ev: &Eval, m: Msg) {
    _ = match m {
        Msg::Json(j) => ev.send_json(&j),
        Msg::Bytes(b) => ev.send_bytes(&b),
    };
}

/// A port for this view's island, kept while the view lives.
#[track_caller]
pub fn use_island_port() -> IslandPort {
    once(IslandPort::default)
}

/// The islands' scripts already sent to this page (one view per page).
#[derive(Clone, Default)]
struct Sent(Rc<RefCell<HashSet<String>>>);

/// What the page has of a box: the script and props (JSON) it has, the
/// script mounting it (props go to it as messages), and the task hearing it.
struct Shown {
    key: String,
    props: String,
    ev: Eval,
    task: Task,
}

/// A box drawn by `island`'s JS with `props` (sent as JSON; a change calls
/// its `update`, a new script remounts it). A stream goes in by `port`
/// ([`IslandPort`]: the same one while the box lives). `emit(v)` from the JS reaches
/// `onevent` as an `E`; one that doesn't parse as `E` is said in the log.
/// `loading` shows until it mounted. `children` are the view's, inside the
/// box: a script that only acts on its box (aio's `use=` actions: a tooltip,
/// a drag handle) leaves them be.
#[component]
pub fn WebIsland<P: Serialize + Clone + PartialEq + 'static, E: DeserializeOwned + 'static>(
    island: Prop<Island>,
    props: Prop<P>,
    #[props(default)] onevent: EventHandler<E>,
    port: Option<IslandPort>,
    loading: Option<View>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    let id = super::use_id("island");
    let sent = once(|| try_context::<Sent>().unwrap_or_else(|| provide_root(Sent::default())));
    // `None` until the box is in the page.
    let shown = once(|| Rc::new(RefCell::new(None::<Shown>)));
    let ready = signal(|| false);
    let now = memo(move || serde_json::to_string(&props.get()).unwrap_or_else(|_| "null".into()));
    // The script and its key, worked out once per script: a prop change
    // reads the key, and hashing a big bundle each time took milliseconds.
    let script = memo(move || {
        let island = island.get();
        (island.key(), island)
    });
    let start = {
        let (id, sent, port) = (id.clone(), sent.clone(), port.clone());
        callback(move |()| mount(&sent, script.get_untracked(), &id, now.get_untracked(), ready, onevent, port.clone()))
    };
    {
        let (id, shown) = (id.clone(), shown.clone());
        effect(move || {
            let ((key, _), now) = (script.get(), now.get());
            let mut s = shown.borrow_mut();
            match s.as_mut() {
                Some(s) if s.key != key => {
                    s.task.cancel();
                    ::air::exec(&unmount_js(&id));
                    ready.set(false);
                    *s = start.call(());
                }
                Some(s) if s.props != now => {
                    // A message to the mounted script: no script per change.
                    _ = s.ev.send_json(&format!("[0,{now}]"));
                    s.props = now;
                }
                _ => {}
            }
        });
    }
    {
        let id = id.clone();
        on_cleanup(move || {
            if let Some(p) = &port {
                p.close();
            }
            ::air::exec(&unmount_js(&id))
        });
    }
    rsx! {
        div {
            class: join("aio-island", &class.get()),
            "data-aio-island": "{id}",
            onmounted: move |_| {
                let mut s = shown.borrow_mut();
                if s.is_none() {
                    *s = Some(start.call(()));
                }
            },
            ..attributes,
            if !ready.get() {
                {loading.clone()}
            }
            {children}
        }
    }
}

/// Mount box `id` in the page, sending `island`'s script (by its `key`)
/// first if this page has none of it yet, and hear it: mounted, its
/// events, its failures.
fn mount<E: DeserializeOwned + 'static>(
    sent: &Sent,
    (key, island): (String, Island),
    id: &str,
    props: String,
    ready: Signal<bool>,
    onevent: EventHandler<E>,
    port: Option<IslandPort>,
) -> Shown {
    if let Some(p) = &port {
        p.wait();
    }
    let js = match island.sandbox {
        true => sandbox_js(&island.module(), id, &props),
        false => mount_js(&key, sent.0.borrow_mut().insert(key.clone()).then(|| island.load()).as_deref(), id, &props),
    };
    let ev = eval(&js);
    let mut heard = ev.clone();
    let task = spawn(async move {
        while let Ok(m) = heard.recv::<Value>().await {
            match m["t"].as_str() {
                Some("mounted") => {
                    if let Some(p) = &port {
                        p.open(&heard);
                    }
                    ready.set(true)
                }
                Some("event") => match serde_json::from_value::<E>(m["v"].clone()) {
                    Ok(e) => onevent.call(e),
                    Err(e) => aio_core::warn!(
                        cat: "ui",
                        "[island] an event is not a {}: {e}: {}",
                        std::any::type_name::<E>(),
                        m["v"]
                    ),
                },
                _ => {
                    // It never mounted: nothing will take what waits.
                    if let Some(p) = port.as_ref().filter(|p| p.waiting()) {
                        p.close();
                    }
                    aio_core::warn!(cat: "ui", "[island] {}", m["why"].as_str().unwrap_or("failed"))
                }
            }
        }
    });
    Shown { key, props, ev, task }
}

/// The page's islands: `mods` by key; by box id, `live` handles and `out`,
/// the channel back to the box's view (`TestUi::emit` sends on it too);
/// by script name, `at`: where on its line the script begins, and its
/// length; `why(e)`: an error as text, its stack's places in an island's
/// script counted as the script counts them.
const REG: &str = "const I = window.__aioIslands || (window.__aioIslands = { mods: {}, live: {}, out: {}, at: {}, \
     why: (e) => String(e && e.stack || e).replace(/(aio-island\\/[^\\s()]+?\\.js):1:(\\d+)/g, (m, n, c) => { \
     const a = I.at[n]; return a && c > a[0] ? n + ':1:' + (c - a[0]) : m; }) });";

/// What the view sends box `id`, each a message to the script that
/// mounted it: `[0, props]`, its new props, to its `update` (with none, it
/// is mounted again with them: aio actions, the cleanup, then the action
/// anew); `[1, value]` or bytes (a `Uint8Array`), a port's message, to its
/// `on` (with none, said once). Ends with the box.
const UPDATES: &str = "for (;;) { const m = await aio.recv(), h = I.live[ID]; if (!h) return;
         const b = m instanceof Uint8Array, msg = b || m[0] === 1;
         try {
           if (!msg) { if (h.update) h.update(m[1]); else { if (h.unmount) h.unmount(); I.live[ID] = h.go(m[1]); } }
           else if (h.on) h.on(b ? m : m[1]);
           else if (!h.deaf) { h.deaf = true; aio.send({ t: 'error', why: 'it was sent a message, but its mount returned no on(data)' }); }
         } catch (e) { aio.send({ t: 'error', why: (msg ? 'on()' : 'update()') + ' threw: ' + I.why(e) }); } }";

/// Mount box `id` with `key`'s `mount` (loading it by `src`, an
/// [`Island::load`], first when given), then say so, or which half failed. Its events go out on this
/// script's channel, which stays open, and its new props come in on it.
fn mount_js(key: &str, src: Option<&str>, id: &str, props: &str) -> String {
    let (key, id) = (json!(key), json!(id));
    let load = match src {
        Some(m) => format!(
            "if (!(K in I.mods)) {{ try {{ {m}; if (typeof f !== 'function') throw new Error('its script \
             returned no mount(el, props, emit) function'); I.mods[K] = f; }} catch (e) {{ return \
             aio.send({{ t: 'error', why: 'the script failed to load: ' + I.why(e) }}); }} }}"
        ),
        None => String::new(),
    };
    format!(
        "{REG} const K = {key}, ID = {id};{load}
         if (!(K in I.mods)) return aio.send({{ t: 'error', why: 'its script failed to load before' }});
         const el = document.querySelector('[data-aio-island=\"' + ID + '\"]');
         if (!el || I.live[ID]) return;
         I.out[ID] = (m) => aio.send(m);
         const go = (p) => {{ const h = I.mods[K](el, p, (v) => aio.send({{ t: 'event', v }}));
           return Object.assign(typeof h === 'function' ? {{ unmount: h }} : h || {{}}, {{ go }}); }};
         try {{ I.live[ID] = go({props}); }}
         catch (e) {{ return aio.send({{ t: 'error', why: 'its script loaded but mount() threw: ' + I.why(e) }}); }}
         aio.send({{ t: 'mounted' }});
         {UPDATES}"
    )
}

/// Mount box `id` in a sandboxed iframe of its own (`aio_core::ISLAND_SANDBOX`
/// inside), handing it `src` (the island's `mount` expression) and `props`
/// once it loaded; only that frame's messages are heard, and passed on as
/// a page island's are.
fn sandbox_js(src: &str, id: &str, props: &str) -> String {
    let (id, doc, src) = (json!(id), json!(sandbox_doc()), json!(src));
    format!(
        "{REG} const ID = {id};
         const el = document.querySelector('[data-aio-island=\"' + ID + '\"]');
         if (!el || I.live[ID]) return;
         I.out[ID] = (m) => aio.send(m);
         const f = document.createElement('iframe');
         f.setAttribute('sandbox', 'allow-scripts');
         f.className = 'aio-island-frame';
         f.style.cssText = 'border:0;width:100%;height:100%;display:block';
         f.srcdoc = {doc};
         const to = (m) => f.contentWindow && f.contentWindow.postMessage(m, '*');
         const hear = (e) => {{
           if (e.source !== f.contentWindow || !e.data) return;
           const m = e.data;
           if (m.t === 'event') aio.send({{ t: 'event', v: m.v }});
           else if (m.t === 'mounted') aio.send({{ t: 'mounted' }});
           else aio.send({{ t: 'error', why: String(m.why).slice(0, 4000) }});
         }};
         window.addEventListener('message', hear);
         f.addEventListener('load', () => to({{ t: 'mount', src: {src}, props: {props} }}), {{ once: true }});
         I.live[ID] = {{ update: (p) => to({{ t: 'update', props: p }}), on: (d) => to({{ t: 'on', data: d }}),
           unmount: () => {{ to({{ t: 'unmount' }}); window.removeEventListener('message', hear); f.remove(); }} }};
         el.appendChild(f);
         {UPDATES}"
    )
}

/// The `srcdoc` of a sandboxed island's iframe.
fn sandbox_doc() -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><style>html,body{{margin:0;height:100%}}</style><script>{}</script>",
        aio_core::ISLAND_SANDBOX
    )
}

/// Box `id` gone: its `unmount`. Its view is gone too: a throw is the page's.
fn unmount_js(id: &str) -> String {
    format!(
        "{REG} const ID = {}, h = I.live[ID]; delete I.live[ID]; delete I.out[ID]; \
         if (h && h.unmount) h.unmount();",
        json!(id)
    )
}
