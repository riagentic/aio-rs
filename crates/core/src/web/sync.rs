//! A synced copy in the page: the native copy's protocol (`/ws`, a snapshot
//! then patches, predicted calls confirmed by the server) over the page's
//! own socket. What it shows is the confirmed copy plus its calls still
//! waiting; those wait in the browser's storage too ([`super::storage`]),
//! so a call made offline survives a reload and is sent once the page is
//! linked again, and a twin tab of the same app shows and sends it as well
//! (the server applies a call id once). A dropped link is retried with
//! backoff and jitter (at most 10 s).
use super::storage::{self, Doc, Queued};
use super::{Local, say};
use crate::patch::{self, Op};
use crate::{By, Cell, Cx, Door, Rejected, Result, Status};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

pub use crate::status::PENDING_MAX;
/// The answered calls a tab remembers, so its writes never put one back.
const DONE_MAX: usize = 1024;

fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) type Listener<T> = Arc<dyn Fn(&Arc<T>) + Send + Sync>;
type Refusal = Arc<dyn Fn(&str, &Rejected) + Send + Sync>;
type OnConflict = Arc<dyn Fn(&[crate::merge::Conflict]) + Send + Sync>;
type Owned = Option<Box<dyn std::any::Any + Send>>;

struct Copy<T> {
    seq: u64,
    /// The server's view as sent (patches apply to this).
    view: Value,
    confirmed: Arc<T>,
    pending: Vec<Queued>,
    shown: Arc<T>,
    /// Who it calls as: the server names it on the first state.
    user: String,
    /// The server's view (and state) the oldest waiting call was made on.
    base: Option<(Value, Arc<T>)>,
    /// Fields shown merged ([`Remote::merge`]).
    merges: Vec<(String, crate::merge::Merge)>,
    /// The parts it holds ([`Remote::subscribe`]; empty: all of it).
    paths: Vec<String>,
    /// Calls queued and taken off since its last write: what it writes
    /// ([`Inner::write_calls`]), not the whole queue compared.
    added: Vec<Queued>,
    gone: Vec<String>,
}

/// The `[client] retention` `ax build` wrote into the page, if any.
fn retention() -> Option<std::time::Duration> {
    let meta = web_sys::window()?.document()?.get_element_by_id("aio-retention")?;
    Some(std::time::Duration::from_millis(meta.get_attribute("content")?.parse().ok()?))
}

/// A copy's hello, holding `paths` of the cell (empty: all of it).
fn hello_of<T: Cell>(paths: &[String]) -> Value {
    let mut hello = json!({ "t": "hello", "cell": T::ID, "v": T::VERSION });
    if !paths.is_empty() {
        hello["paths"] = json!(paths);
    }
    hello
}

/// `method` on `st` as the server runs it: its machine, then the method,
/// then the invariants.
fn apply<T: Cell>(st: &mut T, cx: &Cx, method: &str, args: Value) -> Result<Value> {
    st.advance(method)?;
    let out = st.apply(cx, method, args)?;
    st.check()?;
    Ok(out)
}

impl<T: Cell> Copy<T> {
    /// The confirmed copy + the calls still waiting (one that no longer
    /// applies is skipped; the server will refuse it), the fields of
    /// [`Remote::merge`] both changed shown merged.
    fn reshow(&mut self) {
        match self.pending.is_empty() {
            true => self.base = None,
            false => _ = self.base.get_or_insert_with(|| (self.view.clone(), self.confirmed.clone())),
        }
        let mut st = self.replayed(&self.confirmed);
        // A predicted call shows only in the parts the copy holds.
        if !self.paths.is_empty()
            && !self.pending.is_empty()
            && let Some(h) = serde_json::to_value(&st).ok().and_then(|v| crate::held::<T>(&self.paths, &v).ok())
        {
            st = h;
        }
        self.shown = Arc::new(match &self.base {
            Some((view, base)) if !self.merges.is_empty() => {
                match (serde_json::to_value(self.replayed(base)), serde_json::to_value(&st)) {
                    (Ok(local), Ok(mut shown)) => {
                        crate::merge::show(&self.merges, view, &local, &self.view, &mut shown);
                        crate::copy_of::<T>(shown).unwrap_or(st)
                    }
                    _ => st,
                }
            }
            _ => st,
        });
    }

    /// The calls still waiting, replayed on `from`.
    fn replayed(&self, from: &T) -> T {
        let by = By::User(self.user.clone());
        let mut st = from.clone();
        for q in self.pending.iter().filter(|q| !q.waits) {
            let mut next = st.clone();
            if apply(&mut next, &Cx::replay(q.at, q.inputs.clone(), &by), &q.method, q.args.clone()).is_ok() {
                st = next;
            }
        }
        st
    }

    /// The server's state, `next`, after its event `op`: confirmed, and
    /// what's shown made again, unless the event is own call `op`, the
    /// first waiting, and `next` is what its replay on the confirmed copy
    /// makes: then what's shown stands, as a native copy's.
    fn confirm(&mut self, next: T, op: &Value) {
        let first = self.pending.first().filter(|q| op.as_str() == Some(q.op.as_str()) && !q.waits);
        let stands = first.is_some_and(|q| {
            self.pending.len() > 1 && self.paths.is_empty() && self.merges.is_empty() && {
                let mut mine = (*self.confirmed).clone();
                let cx = Cx::replay(q.at, q.inputs.clone(), &By::User(self.user.clone()));
                apply(&mut mine, &cx, &q.method, q.args.clone()).is_ok()
                    && matches!((serde_json::to_value(&mine), serde_json::to_value(&next)), (Ok(a), Ok(b)) if a == b)
            }
        });
        self.confirmed = Arc::new(next);
        self.ran(op);
        if !stands {
            self.reshow();
        }
    }

    /// Own call `op` is in the confirmed copy (the server sends its change
    /// before its reply): no longer replayed on top of it.
    fn ran(&mut self, op: &Value) {
        if let Some(op) = op.as_str() {
            self.take_out(|q| q.op == op);
        }
    }

    /// The waiting calls `out` names taken off (noted for the write): how many.
    fn take_out(&mut self, out: impl Fn(&Queued) -> bool) -> usize {
        let (gone, kept) = std::mem::take(&mut self.pending).into_iter().partition::<Vec<_>, _>(|q| out(q));
        self.pending = kept;
        self.gone.extend(gone.iter().map(|q| q.op.clone()));
        gone.len()
    }

    /// Call `q` queued (noted for the write).
    fn put_in(&mut self, q: Queued) {
        self.added.push(q.clone());
        self.pending.push(q);
    }

    /// Before a server view comes: what to check it against for conflicts
    /// (its view, what it shows), unless no call waits or `own` is one of them.
    fn before(&self, own: &Value) -> Option<(Value, Value)> {
        if self.pending.is_empty() || self.pending.iter().any(|q| own.as_str() == Some(q.op.as_str())) {
            return None;
        }
        Some((self.view.clone(), serde_json::to_value(&*self.shown).ok()?))
    }

    fn doc(&self, calls: bool) -> Doc {
        Doc {
            cell: T::ID.into(),
            v: T::VERSION,
            user: self.user.clone(),
            seq: self.seq,
            view: self.view.clone(),
            pending: if calls { self.pending.clone() } else { Vec::new() },
            sched: Vec::new(),
            paths: self.paths.clone(),
            done: Vec::new(),
        }
    }
}

struct Inner<T: Cell> {
    key: String,
    copy: Mutex<Copy<T>>,
    /// The calls this tab saw answered, newest last.
    done: Mutex<VecDeque<String>>,
    out: Mutex<Option<UnboundedSender<String>>>,
    online: AtomicBool,
    last_sync: Mutex<Option<i64>>,
    /// A refused write was said (once, until one lands again).
    unsaved: AtomicBool,
    /// When the document is written next.
    saves: Mutex<storage::Saves>,
    listeners: Mutex<Vec<Listener<T>>>,
    refusals: Mutex<Vec<Refusal>>,
    conflicts: Mutex<Vec<OnConflict>>,
    owned: Mutex<std::collections::HashMap<String, Box<dyn std::any::Any + Send>>>,
    /// Async methods' callers waiting for their end (`end` frames), by call.
    ends: Mutex<std::collections::HashMap<String, crate::Reply>>,
    /// The server refused this page's credential (aio's "Signed out").
    signed_out: AtomicBool,
    /// Since when (ms) a state waits to be shown, the longest wait since
    /// last said, and whether anything renders it ([`Remote::rendered`]).
    screen: Mutex<(Option<i64>, i64, bool)>,
    /// What this link's server understands of what a copy may say.
    can: Mutex<Vec<String>>,
    /// The server's largest message, once heard.
    most: Mutex<Option<usize>>,
    /// How long a waiting call is kept once the queue is full ([`Remote::retain`]).
    keep: Mutex<Option<std::time::Duration>>,
    /// The document at `key` is this copy's (its last write went through):
    /// a call queued or answered is then its own key alone.
    meta: AtomicBool,
}

impl<T: Cell> Inner<T> {
    /// Write the document if a write is due.
    fn flush(&self) {
        if lock(&self.saves).flush() {
            self.write();
        }
    }

    /// Write the document to the browser's storage, with its calls while
    /// it isn't this copy's yet (then each call is written as it comes).
    fn write(&self) {
        let mine = self.meta.load(Ordering::Relaxed);
        let doc = lock(&self.copy).doc(!mine);
        let done: HashSet<String> = lock(&self.done).iter().rev().take(storage::DONE_KEPT).cloned().collect();
        self.kept(match mine {
            true => storage::save_doc(&Local, &self.key, doc, &done, say),
            false => storage::save(&Local, &self.key, doc, &done, say),
        });
    }

    /// Calls `added` queued and `gone` taken off the copy: each its own key
    /// (one write a call, however many wait), the answered ones' taken out;
    /// one taken off unanswered (signed out) stays kept, as by [`Self::write`].
    /// The whole document while it isn't this copy's yet.
    fn write_calls(&self, user: &str, added: &[Queued], gone: &[String]) {
        if !self.meta.load(Ordering::Relaxed) {
            return self.write();
        }
        let done = lock(&self.done);
        gone.iter().filter(|op| done.contains(*op)).for_each(|op| storage::drop_call(&Local, &self.key, op));
        self.kept(added.iter().try_for_each(|q| storage::put_call(&Local, &self.key, user, q)));
    }

    /// What a write came to: said once when the browser refuses.
    fn kept(&self, r: Result<(), String>) {
        self.meta.store(r.is_ok(), Ordering::Relaxed);
        match r {
            Ok(()) => self.unsaved.store(false, Ordering::Relaxed),
            Err(e) if !self.unsaved.swap(true, Ordering::Relaxed) => say(&format!(
                "sync {}: the copy can't be kept in this browser ({e}): it goes on in this page, but its unsent \
                 calls won't survive a reload",
                T::ID
            )),
            Err(_) => {}
        }
    }
}

/// A page event's listener.
type OnEvent = Closure<dyn FnMut(web_sys::Event)>;
/// One heard: where, which event, its listener.
type Listening = (web_sys::EventTarget, &'static str, OnEvent);

thread_local! {
    /// The page's events each copy hears, by the copy's address: taken
    /// off as the copy goes.
    static HEARD: std::cell::RefCell<std::collections::HashMap<usize, Vec<Listening>>> = Default::default();
}

impl<T: Cell> Inner<T> {
    /// Hear event `kind` on `on` with `f` while this copy lives.
    fn hear(self: &Arc<Self>, on: web_sys::EventTarget, kind: &'static str, f: OnEvent) {
        if on.add_event_listener_with_callback(kind, f.as_ref().unchecked_ref()).is_ok() {
            HEARD.with_borrow_mut(|h| h.entry(Arc::as_ptr(self) as usize).or_default().push((on, kind, f)));
        }
    }
}

/// The last copy dropped writes what is due and stops hearing the page.
impl<T: Cell> Drop for Inner<T> {
    fn drop(&mut self) {
        self.flush();
        let heard = HEARD.with_borrow_mut(|h| h.remove(&(self as *const Self as usize)));
        for (on, kind, f) in heard.into_iter().flatten() {
            _ = on.remove_event_listener_with_callback(kind, f.as_ref().unchecked_ref());
        }
    }
}

/// What a server's first state says it understands of a copy.
fn can_of(first: &Value) -> Vec<String> {
    first["can"].as_array().map(|l| l.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The largest message a server's first state says it takes.
fn most_of(first: &Value) -> Option<usize> {
    first["limits"]["maxMessage"].as_u64()?.try_into().ok()
}

/// A synced copy of a server's cell in the page. Reads and calls are local
/// at once; the server confirms. Reconnects on its own.
pub struct Remote<T: Cell> {
    /// Dropped through `via`: a page that opens no copy links not even that.
    inner: std::mem::ManuallyDrop<Arc<Inner<T>>>,
    pub(super) via: &'static Via<T>,
}

impl<T: Cell> Clone for Remote<T> {
    fn clone(&self) -> Self {
        Self { inner: std::mem::ManuallyDrop::new(Arc::clone(&self.inner)), via: self.via }
    }
}

impl<T: Cell> Drop for Remote<T> {
    fn drop(&mut self) {
        (self.via.drop)(self)
    }
}

type Confirmed<T> = fn(&Remote<T>, &str, Value) -> Result<(Value, crate::Answer)>;

/// A copy as a [`super::Source`] reaches it: by this table, which only
/// [`Remote::open_at`] names, so a page that opens no copy (a standalone
/// app's) links none of sync (~30 KB of its wasm).
pub(super) struct Via<T: Cell> {
    pub state: fn(&Remote<T>) -> Arc<T>,
    pub status: fn(&Remote<T>) -> Status,
    pub pending: fn(&Remote<T>, Option<&str>) -> usize,
    pub rendered: fn(&Remote<T>),
    pub listen: fn(&Remote<T>, Listener<T>),
    pub call: fn(&Remote<T>, &str, Value) -> Result<Value>,
    pub ask: fn(&Remote<T>, &str, Value) -> Result<crate::Answer>,
    pub confirmed: Confirmed<T>,
    pub own: fn(&Remote<T>, &str, Owned),
    drop: fn(&mut Remote<T>),
}

impl<T: Cell> Remote<T> {
    const VIA: &'static Via<T> = &Via {
        state: Self::state,
        status: Self::status,
        pending: |r, m| m.map_or_else(|| r.pending(), |m| r.pending_of(m)),
        rendered: Self::rendered,
        listen: |r, f| r.listen(move |s| f(s)),
        call: <Self as Door<T>>::call,
        ask: <Self as Door<T>>::ask,
        confirmed: <Self as Door<T>>::__confirmed,
        own: <Self as Door<T>>::own,
        // SAFETY: called once, by `Remote`'s drop; `inner` is not used after.
        drop: |r| unsafe { std::mem::ManuallyDrop::drop(&mut r.inner) },
    };

    fn of(inner: Arc<Inner<T>>) -> Self {
        Self { inner: std::mem::ManuallyDrop::new(inner), via: Self::VIA }
    }
}

/// What the page's socket says.
enum Heard {
    Open,
    Text(String),
    Closed,
}

/// The page's socket to one server, shared by its copies of every cell
/// ([`crate::mux`]: aio's page has one socket too); an older server that
/// doesn't say yes (`aio-mux`) carries one link.
struct Page {
    ws: web_sys::WebSocket,
    url: String,
    /// Open, and whether the server said yes.
    open: std::cell::Cell<Option<bool>>,
    /// Closed.
    gone: std::cell::Cell<bool>,
    chans: std::cell::RefCell<std::collections::HashMap<u32, UnboundedSender<Heard>>>,
    next: std::cell::Cell<u32>,
    _cbs: [Closure<dyn FnMut(JsValue)>; 3],
}

thread_local! {
    /// Each server's socket while a copy uses it.
    static PAGES: std::cell::RefCell<std::collections::HashMap<String, std::rc::Weak<Page>>> = Default::default();
}

impl Page {
    /// The socket to `url` the page's copies share, or (`shared: false`) one
    /// of this link's own.
    fn get(url: &str, shared: bool) -> std::result::Result<std::rc::Rc<Self>, Failed> {
        let live = |p: &std::rc::Rc<Page>| !p.gone.get();
        if let Some(p) =
            PAGES.with_borrow(|m| m.get(url).and_then(std::rc::Weak::upgrade)).filter(live).filter(|_| shared)
        {
            return Ok(p);
        }
        let ws = web_sys::WebSocket::new_with_str(url, crate::mux::PROTOCOL)
            .map_err(|e| Failed::Offline(format!("{e:?}")))?;
        let page = std::rc::Rc::new_cyclic(|weak: &std::rc::Weak<Page>| {
            let on = |f: fn(&Page, JsValue)| {
                let weak = weak.clone();
                Closure::<dyn FnMut(JsValue)>::new(move |e| {
                    if let Some(p) = weak.upgrade() {
                        f(&p, e)
                    }
                })
            };
            let cbs = [on(Page::opened), on(Page::heard), on(Page::closed)];
            ws.set_onopen(Some(cbs[0].as_ref().unchecked_ref()));
            ws.set_onmessage(Some(cbs[1].as_ref().unchecked_ref()));
            ws.set_onclose(Some(cbs[2].as_ref().unchecked_ref()));
            Self {
                ws,
                url: url.into(),
                open: Default::default(),
                gone: Default::default(),
                chans: Default::default(),
                next: std::cell::Cell::new(1),
                _cbs: cbs,
            }
        });
        if shared {
            PAGES.with_borrow_mut(|m| m.insert(url.into(), std::rc::Rc::downgrade(&page)));
        }
        Ok(page)
    }

    fn opened(&self, _: JsValue) {
        let mux = self.ws.protocol() == crate::mux::PROTOCOL;
        self.open.set(Some(mux));
        if !mux {
            self.unpool();
        }
        self.chans.borrow().values().for_each(|c| _ = c.send(Heard::Open));
    }

    fn heard(&self, e: JsValue) {
        let Some(t) = e.dyn_into::<web_sys::MessageEvent>().ok().and_then(|m| m.data().as_string()) else {
            return self.closed(JsValue::NULL);
        };
        if self.open.get() != Some(true) {
            // One link: the frame is its own.
            return self.chans.borrow().values().for_each(|c| _ = c.send(Heard::Text(t.clone())));
        }
        use crate::mux::{Frame, decode, encode};
        let Some((id, f)) = decode(&t) else { return self.closed(JsValue::NULL) };
        let chan = self.chans.borrow().get(&id).cloned();
        match (f, chan) {
            (Frame::Text(m), Some(c)) => _ = c.send(Heard::Text(m.into())),
            // The server's pings to each link, answered as a socket answers them.
            (Frame::Ping(p), Some(_)) => _ = self.ws.send_with_str(&encode(id, &Frame::Pong(p))),
            (Frame::Ping(_), None) => _ = self.ws.send_with_str(&encode(id, &Frame::Close(1000, ""))),
            (Frame::Close(..), Some(c)) => {
                self.chans.borrow_mut().remove(&id);
                _ = c.send(Heard::Closed);
            }
            _ => {}
        }
    }

    fn closed(&self, _: JsValue) {
        self.gone.set(true);
        self.unpool();
        self.chans.borrow_mut().drain().for_each(|(_, c)| _ = c.send(Heard::Closed));
    }

    fn unpool(&self) {
        PAGES.with_borrow_mut(|m| {
            if m.get(&self.url).is_some_and(|w| std::ptr::eq(w.as_ptr(), self)) {
                m.remove(&self.url);
            }
        });
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.ws.set_onopen(None);
        self.ws.set_onmessage(None);
        self.ws.set_onclose(None);
        _ = self.ws.close();
    }
}

/// One link to the server: its channel of the page's socket and what it
/// hears, closed when dropped.
struct Link {
    page: std::rc::Rc<Page>,
    id: u32,
    rx: UnboundedReceiver<Heard>,
}

impl Link {
    fn new(page: std::rc::Rc<Page>) -> Self {
        let (tx, rx) = unbounded_channel();
        let id = page.next.get();
        page.next.set(id + 1);
        if page.open.get().is_some() {
            _ = tx.send(Heard::Open);
        }
        page.chans.borrow_mut().insert(id, tx);
        Self { page, id, rx }
    }

    /// Send `m` on its channel; `false`: the socket is gone.
    fn send(&self, m: &str) -> bool {
        let m = match self.page.open.get() {
            Some(true) => crate::mux::encode(self.id, &crate::mux::Frame::Text(m)),
            _ => m.into(),
        };
        self.page.ws.send_with_str(&m).is_ok()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let open = self.page.chans.borrow_mut().remove(&self.id).is_some();
        // The server ends its session; the last link's socket just closes.
        if open && self.page.open.get() == Some(true) && std::rc::Rc::strong_count(&self.page) > 1 {
            _ = self.page.ws.send_with_str(&crate::mux::encode(self.id, &crate::mux::Frame::Close(1000, "")));
        }
    }
}

/// Did the server at `url` stop taking this page's credential? A browser
/// can't read a refused socket's 401, so it asks over HTTP, as aio's tab
/// does: no user on the session doors (an app with accounts: the socket
/// shows the session's cookie too), or the page itself refused, shown the
/// key the socket showed (an app's key: its cookie may be blocked, or never
/// sent to a page in another site's frame). A socket to another server
/// than the page's is never judged by the page's.
async fn dead(url: &str) -> bool {
    let host = web_sys::window().and_then(|w| w.location().host().ok()).unwrap_or_default();
    let Some(key) = super::shown_to(url, &host) else { return false };
    match super::fetch("/__aio/auth/me", None, None).await {
        Ok((200, me)) => me["user"].is_null(),
        Ok((401, _)) => true,
        Ok(_) => super::fetch("/", Some(key), None).await.is_ok_and(|(s, _)| s == 401),
        Err(_) => false,
    }
}

/// Why no link was made.
enum Failed {
    /// Not reachable now: tried again later.
    Offline(String),
    /// The server runs another version of the cell: tried again (it may be updated).
    Skew(String),
    /// The server won't have this copy: not tried again.
    Refused(String),
}

impl Link {
    async fn open(url: &str, hello: &Value) -> std::result::Result<(Self, Value), Failed> {
        let mut l = Self::new(Page::get(url, true)?);
        match l.rx.recv().await {
            Some(Heard::Open) => {}
            _ => return Err(Failed::Offline("the socket closed".into())),
        }
        // An older server: a socket of its own for each link past the first.
        if l.page.open.get() != Some(true) && l.id > 1 {
            l = Self::new(Page::get(url, false)?);
            match l.rx.recv().await {
                Some(Heard::Open) => {}
                _ => return Err(Failed::Offline("the socket closed".into())),
            }
        }
        if !l.send(&hello.to_string()) {
            return Err(Failed::Offline("the socket closed".into()));
        }
        let first = match l.rx.recv().await {
            Some(Heard::Text(t)) => serde_json::from_str::<Value>(&t).map_err(|e| Failed::Offline(e.to_string()))?,
            _ => return Err(Failed::Offline("the socket closed".into())),
        };
        let why = || format!("refused: {}", first["why"].as_str().unwrap_or("?"));
        match () {
            () if first["t"] == "state" => Ok((l, first)),
            () if first["skew"] == true => Err(Failed::Skew(why())),
            () => Err(Failed::Refused(why())),
        }
    }
}

impl<T: Cell> Remote<T> {
    /// App `app`'s copy of `T`, synced with the server that served this
    /// page. It starts from the copy this browser kept when there is one
    /// (offline-first: linked later); else it waits for the server's.
    pub async fn open(app: &str) -> std::io::Result<Self> {
        let loc = web_sys::window().ok_or_else(|| std::io::Error::other("no window"))?.location();
        let url = super::ws_url(
            &loc.protocol().unwrap_or_default(),
            &loc.host().unwrap_or_default(),
            &loc.search().unwrap_or_default(),
        );
        Self::open_at(app, &url).await
    }

    /// [`Self::open`] with the server at `url` (`wss://host/ws?wire=2…`).
    pub async fn open_at(app: &str, url: &str) -> std::io::Result<Self> {
        let key = storage::key(app, T::ID);
        super::syncing(app, T::ID);
        let saved =
            storage::load(&Local, &key, say).and_then(|d| storage::current(&Local, &key, d, T::ID, T::VERSION, say));
        // A saved copy holds what it held.
        let paths = saved.as_ref().map(|s| s.paths.clone()).unwrap_or_default();
        // A server's first paint of this page: its state, unless this
        // browser kept a newer copy; linked meanwhile (the paint is the view).
        let newer = |m: &Value, s: &Doc| m["user"] != s.user.as_str() || m["seq"].as_u64() >= Some(s.seq);
        let seed = super::seeded(T::ID).filter(|m| saved.as_ref().is_none_or(|s| newer(m, s)));
        let first = match seed {
            Some(_) => None,
            None => match Link::open(url, &hello_of::<T>(&paths)).await {
                Ok(l) => Some(l),
                Err(Failed::Offline(e)) if saved.is_some() => {
                    say(&format!("sync {}: {e}; starting offline from the saved copy", T::ID));
                    None
                }
                Err(Failed::Offline(e) | Failed::Skew(e) | Failed::Refused(e)) => {
                    return Err(std::io::Error::other(e));
                }
            },
        };
        let (seq, view, user, pending) = match (first.as_ref().map(|(_, m)| m).or(seed.as_ref()), saved) {
            (Some(m), saved) => {
                let user = m["user"].as_str().unwrap_or("peer").to_string();
                // Another user's calls are never sent as this one (they stay stored).
                let pending = saved.filter(|s| s.user == user).map(|s| s.pending).unwrap_or_default();
                (m["seq"].as_u64().unwrap_or(0), m["state"].clone(), user, pending)
            }
            (None, Some(s)) => (s.seq, s.view, s.user, s.pending),
            (None, None) => unreachable!("offline without a saved copy returned above"),
        };
        let st: Arc<T> = Arc::new(crate::held(&paths, &view).map_err(std::io::Error::other)?);
        let mut copy = Copy {
            seq,
            view,
            confirmed: st.clone(),
            pending,
            shown: st,
            user,
            base: None,
            merges: Vec::new(),
            paths,
            added: Vec::new(),
            gone: Vec::new(),
        };
        copy.reshow();
        let connected = first.is_some();
        let inner = Arc::new(Inner {
            key,
            copy: Mutex::new(copy),
            done: Mutex::default(),
            out: Mutex::default(),
            online: AtomicBool::new(false),
            last_sync: Mutex::new(connected.then(super::now_ms)),
            unsaved: AtomicBool::new(false),
            saves: Mutex::default(),
            listeners: Mutex::default(),
            refusals: Mutex::default(),
            conflicts: Mutex::default(),
            owned: Mutex::default(),
            ends: Mutex::default(),
            signed_out: AtomicBool::new(false),
            screen: Mutex::default(),
            can: Mutex::new(first.as_ref().map(|(_, m)| can_of(m)).unwrap_or_default()),
            most: Mutex::new(first.as_ref().and_then(|(_, m)| most_of(m))),
            keep: Mutex::new(retention()),
            meta: AtomicBool::new(false),
        });
        let r = Self::of(inner);
        r.mirror_twins();
        r.flush_on_hide();
        wasm_bindgen_futures::spawn_local(report(Arc::downgrade(&r.inner)));
        r.update(|_| {});
        let (weak, url) = (Arc::downgrade(&r.inner), url.to_string());
        wasm_bindgen_futures::spawn_local(run(weak, url, first.map(|(l, _)| l)));
        // Online once the pump runs.
        for _ in 0..if connected { 20 } else { 0 } {
            if r.online() {
                break;
            }
            super::sleep(5).await;
        }
        Ok(r)
    }

    /// A twin tab's write: the calls it queued that this tab lacks are
    /// shown and sent here too; those it saw answered go. Read from storage
    /// as it is now: an event comes when it comes, and one that comes late
    /// names a call the server has applied since (this tab saw the change,
    /// not the answer), which would show twice. A call's own key is that
    /// call alone: one queued (kept by its user), or answered (taken out).
    fn mirror_twins(&self) {
        let (weak, key) = (Arc::downgrade(&self.inner), self.inner.key.clone());
        let call = format!("{key}#");
        let heard = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            let Ok(e) = e.dyn_into::<web_sys::StorageEvent>() else { return };
            let Some(at) = e.key() else { return };
            let op = at.strip_prefix(&call).filter(|op| !op.ends_with(".corrupt"));
            let Some(inner) = weak.upgrade().filter(|_| at == key || op.is_some()) else { return };
            let theirs = match op {
                None => storage::load(&Local, &key, say),
                Some(op) => {
                    let (user, now) = (lock(&inner.copy).user.clone(), storage::Kv::get(&Local, &at));
                    let q = now.as_deref().and_then(storage::call_of).filter(|(u, _)| *u == user).map(|(_, q)| q);
                    // Taken out: that tab saw it answered.
                    let done = if now.is_none() { vec![op.to_string()] } else { Vec::new() };
                    Some(Doc { user, pending: q.into_iter().collect(), done, ..Doc::default() })
                }
            };
            let Some(theirs) = theirs else { return };
            let r = Remote::of(inner);
            let (new, gone) = {
                let (c, done) = (lock(&r.inner.copy), lock(&r.inner.done));
                let new = storage::adopt(&c.pending, &theirs, &c.user, &done.iter().cloned().collect());
                (new, storage::settled(&c.pending, &theirs, &c.user))
            };
            if new.is_empty() && gone.is_empty() {
                return;
            }
            lock(&r.inner.done).extend(gone.iter().cloned());
            r.update(|c| {
                c.take_out(|q| gone.contains(&q.op));
                new.iter().for_each(|q| c.put_in(q.clone()));
                crate::sort_by(&mut c.pending, |a, b| (a.at, &a.op).cmp(&(b.at, &b.op)));
            });
            new.iter().for_each(|q| r.send(q.msg()));
        });
        if let Some(w) = web_sys::window() {
            self.inner.hear(w.into(), "storage", heard);
        }
    }

    /// Write what is due as the page hides (a tab switched away, an app
    /// sent to the background) or goes (closed, navigated away): nothing
    /// waits for a timer that may never ring.
    fn flush_on_hide(&self) {
        let hide = || {
            let weak = Arc::downgrade(&self.inner);
            Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
                // A page going may still say it is visible as `pagehide` fires.
                let hidden =
                    e.type_() == "pagehide" || web_sys::window().and_then(|w| w.document()).is_none_or(|d| d.hidden());
                if let Some(inner) = weak.upgrade().filter(|_| hidden) {
                    inner.flush();
                }
            })
        };
        if let Some(w) = web_sys::window() {
            if let Some(d) = w.document() {
                self.inner.hear(d.into(), "visibilitychange", hide());
            }
            self.inner.hear(w.into(), "pagehide", hide());
        }
    }

    /// The server applied call `op` (its change came named, or its answer):
    /// never taken again from a twin tab, nor written back to the document.
    fn applied(&self, op: &Value) {
        let Some(op) = op.as_str() else { return };
        let mut done = lock(&self.inner.done);
        if !done.iter().any(|d| d == op) {
            done.push_back(op.into());
            if done.len() > DONE_MAX {
                done.pop_front();
            }
        }
    }

    /// One message from the server.
    fn take(&self, m: Value) {
        if matches!(m["t"].as_str(), Some("state" | "patch" | "reply")) {
            *lock(&self.inner.last_sync) = Some(super::now_ms());
        }
        match m["t"].as_str() {
            Some("state") => match crate::held::<T>(&self.paths(), &m["state"]) {
                Ok(st) => {
                    let before = lock(&self.inner.copy).before(&m["op"]);
                    let met = self.met(before, &m["state"]);
                    self.applied(&m["op"]);
                    self.change(|c| {
                        c.seq = m["seq"].as_u64().unwrap_or(0);
                        c.view = m["state"].clone();
                        c.confirm(st, &m["op"]);
                    });
                    lock(&self.inner.screen).0.get_or_insert_with(super::now_ms);
                    self.conflicted(&met);
                }
                Err(e) => say(&format!("sync {}: bad state: {e}", T::ID)),
            },
            Some("patch") => {
                let (prev, seq) = (m["prev"].as_u64().unwrap_or(0), m["seq"].as_u64().unwrap_or(0));
                let (mine, view, before, paths) = {
                    let c = lock(&self.inner.copy);
                    (c.seq, c.view.clone(), c.before(&m["op"]), c.paths.clone())
                };
                if seq <= mine {
                    return;
                }
                if prev != mine {
                    return self.send(json!({ "t": "resync" })); // a gap: never guess
                }
                let st = patched(&view, &m)
                    .and_then(|v| crate::held::<T>(&paths, &v).map(|st| (v, st)).map_err(|e| e.to_string()));
                match st {
                    Ok((view, st)) => {
                        let met = self.met(before, &view);
                        self.applied(&m["op"]);
                        self.change(|c| {
                            c.seq = seq;
                            c.view = view;
                            c.confirm(st, &m["op"]);
                        });
                        lock(&self.inner.screen).0.get_or_insert_with(super::now_ms);
                        self.conflicted(&met);
                    }
                    Err(e) => {
                        say(&format!("sync {}: patch to {seq} doesn't fit ({e}): resync", T::ID));
                        self.send(json!({ "t": "resync" }));
                    }
                }
            }
            Some("reply") => {
                let op = m["op"].as_str().unwrap_or_default().to_string();
                let method = lock(&self.inner.copy).pending.iter().find(|q| q.op == op).map(|q| q.method.clone());
                self.applied(&m["op"]);
                // Its change came first (and took it off): nothing to redo.
                self.change(|c| {
                    if c.take_out(|q| q.op == op) > 0 {
                        c.reshow();
                    }
                });
                let err = m.get("err").and_then(Value::as_str);
                let err = err.map(|e| Rejected { why: e.into(), code: crate::Code::of(&m["code"]) });
                // A plain method's end is its reply; an async one's comes after it.
                let end = {
                    let mut ends = lock(&self.inner.ends);
                    let now = |e: &crate::Reply| err.is_some() || T::async_mode(e.method()).is_none();
                    ends.get(&op).is_some_and(now).then(|| ends.remove(&op)).flatten()
                };
                if let Some(end) = end {
                    end.send(match &err {
                        Some(e) => Err(e.clone()),
                        None if m["again"] == true => Err(Rejected::lost(format!(
                            "{}: ran before, when this call was first sent; its answer went with that link",
                            end.method()
                        ))),
                        None => Ok(m["ok"].clone()),
                    });
                }
                if let (Some(e), Some(method)) = (err, method) {
                    say(&format!("sync {}: the server refused {method}: {e}", T::ID));
                    let fs = lock(&self.inner.refusals).clone();
                    fs.iter().for_each(|f| f(&method, &e));
                }
            }
            // An async method's end, after its reply.
            Some("end") => {
                let r = match m.get("err").and_then(Value::as_str) {
                    Some(e) => Err(Rejected { why: e.into(), code: crate::Code::of(&m["code"]) }),
                    None => Ok(m["ok"].clone()),
                };
                if let Some(end) = m["op"].as_str().and_then(|op| lock(&self.inner.ends).remove(op)) {
                    end.send(r);
                }
            }
            Some("tell") => match serde_json::from_value::<crate::tell::Tell>(m["d"].clone()) {
                Ok(t) => _ = crate::tell::show(&t),
                Err(e) => say(&format!("sync {}: a tell this build can't read: {e}", T::ID)),
            },
            _ => {}
        }
    }

    /// The parts the copy holds (the lock let go at once).
    fn paths(&self) -> Vec<String> {
        lock(&self.inner.copy).paths.clone()
    }

    fn send(&self, m: Value) {
        if let Some(tx) = lock(&self.inner.out).as_ref() {
            _ = tx.send(m.to_string());
        }
    }

    /// Change the copy, recompute what's shown, keep it in the browser,
    /// tell the listeners.
    /// Has the server refused this page's credential? New calls are
    /// refused; signing in again ([`super::restart`]) links it again.
    pub fn signed_out(&self) -> bool {
        self.inner.signed_out.load(Ordering::SeqCst)
    }

    /// Signed out: the waiting calls are refused with `ACCESS_DENIED` and
    /// taken off the copy, and no reconnect presents the dead credential.
    fn signed_out_now(&self) {
        self.inner.signed_out.store(true, Ordering::SeqCst);
        say(&format!("sync {}: signed out: the server refused this page's credential; sign in again", T::ID));
        let gone: Vec<(String, String)> =
            lock(&self.inner.copy).pending.iter().map(|q| (q.op.clone(), q.method.clone())).collect();
        self.update(|c| _ = c.take_out(|_| true));
        let why = Rejected::coded(crate::Code::AccessDenied, "signed out: not sent");
        let fs = lock(&self.inner.refusals).clone();
        for (op, method) in gone {
            if let Some(end) = lock(&self.inner.ends).remove(&op) {
                end.send(Err(why.clone()));
            }
            fs.iter().for_each(|f| f(&method, &why));
        }
        self.tell();
    }

    /// Change the copy, recompute what's shown, keep it ([`storage::Saves`]),
    /// tell the listeners.
    fn update(&self, f: impl FnOnce(&mut Copy<T>)) {
        self.change(|c| {
            f(c);
            c.reshow();
        });
    }

    /// Change the copy (`f` keeps what's shown right), save it, tell the listeners.
    fn change(&self, f: impl FnOnce(&mut Copy<T>)) {
        // A call queued or answered is written at once: a twin tab reads it.
        let (user, added, gone) = {
            let mut c = lock(&self.inner.copy);
            f(&mut c);
            (c.user.clone(), std::mem::take(&mut c.added), std::mem::take(&mut c.gone))
        };
        let save = lock(&self.inner.saves).changed(!added.is_empty() || !gone.is_empty());
        match save {
            storage::Save::Now => self.inner.write_calls(&user, &added, &gone),
            storage::Save::Arm => {
                let weak = Arc::downgrade(&self.inner);
                wasm_bindgen_futures::spawn_local(async move {
                    super::sleep(storage::SAVE_MS).await;
                    weak.upgrade().inspect(|i| i.flush());
                });
            }
            storage::Save::Armed => {}
        }
        self.tell();
    }

    fn tell(&self) {
        let shown = self.state();
        let ls = lock(&self.inner.listeners).clone();
        ls.iter().for_each(|f| f(&shown));
    }

    /// What the page shows: confirmed + its calls still waiting.
    pub fn state(&self) -> Arc<T> {
        lock(&self.inner.copy).shown.clone()
    }

    /// The server's state as last heard.
    pub fn confirmed(&self) -> Arc<T> {
        lock(&self.inner.copy).confirmed.clone()
    }

    /// The last server event in the copy.
    pub fn seq(&self) -> u64 {
        lock(&self.inner.copy).seq
    }

    /// Calls waiting for the server.
    pub fn pending(&self) -> usize {
        lock(&self.inner.copy).pending.len()
    }

    /// Calls to `method` waiting for the server.
    pub fn pending_of(&self, method: &str) -> usize {
        lock(&self.inner.copy).pending.iter().filter(|q| q.method == method).count()
    }

    pub fn online(&self) -> bool {
        self.inner.online.load(Ordering::SeqCst)
    }

    /// How the copy stands, for the UI.
    pub fn status(&self) -> Status {
        let (pending, oldest) = {
            let c = lock(&self.inner.copy);
            (c.pending.len(), c.pending.first().map(|q| q.at))
        };
        let keep = *lock(&self.inner.keep);
        Status {
            last_sync: *lock(&self.inner.last_sync),
            ..Status::of(self.online(), pending, oldest, keep, super::now_ms())
        }
    }

    /// As a native copy's `[client] retention`: once `PENDING_MAX` calls
    /// wait, a new call makes room by dropping the oldest one that has
    /// waited longer than `keep`, told to `on_refused`; `None`: a full queue
    /// refuses new calls. The page's own (`ax build` writes the app's
    /// `[client] retention` into it) unless this overrides it.
    pub fn retain(&self, keep: Option<std::time::Duration>) {
        *lock(&self.inner.keep) = keep;
        self.tell();
    }

    /// Call `f` with the shown state after each change.
    pub fn listen(&self, f: impl Fn(&Arc<T>) + Send + Sync + 'static) {
        lock(&self.inner.listeners).push(Arc::new(f));
    }

    /// Call `f(method, why)` when the server refuses a predicted call.
    pub fn on_refused(&self, f: impl Fn(&str, &Rejected) + Send + Sync + 'static) {
        lock(&self.inner.refusals).push(Arc::new(f));
    }

    /// As a native copy's [`crate::sync::Remote::on_conflict`].
    pub fn on_conflict(&self, f: impl Fn(&[crate::merge::Conflict]) + Send + Sync + 'static) {
        lock(&self.inner.conflicts).push(Arc::new(f));
    }

    /// As a native copy's [`crate::sync::Remote::subscribe`].
    pub fn subscribe(&self, paths: &[&str]) -> Result<()> {
        let paths = match paths.is_empty() {
            true => std::sync::Arc::from([]),
            false => crate::filter::paths_of(&json!(paths)).map_err(Rejected::new)?,
        };
        self.update(|c| {
            c.paths = paths.to_vec();
            if let Ok(s) = crate::held::<T>(&c.paths, &c.view) {
                c.confirmed = Arc::new(s);
            }
        });
        if lock(&self.inner.can).iter().any(|c| c == "paths") {
            self.send(json!({ "t": "paths", "paths": if paths.is_empty() { json!(["*"]) } else { json!(*paths) } }));
        }
        Ok(())
    }

    /// As a native copy's [`crate::sync::Remote::rendered`].
    pub fn rendered(&self) {
        let mut s = lock(&self.inner.screen);
        s.2 = true;
        if let Some(t) = s.0.take() {
            s.1 = s.1.max(super::now_ms() - t);
        }
    }

    /// As a native copy's [`crate::sync::Remote::merge`].
    pub fn merge(&self, field: &str, how: crate::merge::Merge) {
        self.update(|c| {
            c.merges.retain(|(f, _)| f != field);
            c.merges.push((field.into(), how));
        });
    }

    /// Where the server's view `now` met the copy's waiting calls.
    fn met(&self, before: Option<(Value, Value)>, now: &Value) -> Vec<crate::merge::Conflict> {
        let merges = lock(&self.inner.copy).merges.clone();
        before.map_or_else(Vec::new, |(base, local)| crate::merge::conflicts(&base, now, &local, &merges))
    }

    fn conflicted(&self, met: &[crate::merge::Conflict]) {
        if met.is_empty() {
            return;
        }
        let fs = lock(&self.inner.conflicts).clone();
        fs.iter().for_each(|f| f(met));
    }
}

/// `view` with patch message `m` applied; an error when its ops don't fit or
/// what they make isn't what the server has (its `digest`).
fn patched(view: &Value, m: &Value) -> std::result::Result<Value, String> {
    let ops: Vec<Op> = serde_json::from_value(m["ops"].clone()).map_err(|_| "bad ops".to_string())?;
    let mut view = view.clone();
    patch::apply(&mut view, &ops)?;
    match m["digest"].as_str() {
        Some(d) if d != patch::digest(&view) => Err("the patched copy isn't the server's (digest)".into()),
        _ => Ok(view),
    }
}

/// The copy's link, until every handle is gone: linked, it moves messages
/// both ways; dropped, it is opened again with jittered backoff.
async fn run<T: Cell>(weak: Weak<Inner<T>>, url: String, mut first: Option<Link>) {
    let mut wait = 250u32;
    let mut told = false;
    loop {
        let link = match first.take() {
            Some(l) => l,
            None => match Link::open(
                &url,
                &hello_of::<T>(&weak.upgrade().map(|i| lock(&i.copy).paths.clone()).unwrap_or_default()),
            )
            .await
            {
                Ok((l, m)) => {
                    let Some(inner) = weak.upgrade() else { return };
                    *lock(&inner.can) = can_of(&m);
                    *lock(&inner.most) = most_of(&m);
                    Remote::of(inner).take(m);
                    l
                }
                Err(Failed::Refused(e)) => return say(&format!("sync {}: {e}; not retrying", T::ID)),
                // A browser can't read a refused upgrade's 401: ask over HTTP
                // whether this page's credential died (aio's "Signed out").
                Err(Failed::Offline(_)) if dead(&url).await => {
                    let Some(inner) = weak.upgrade() else { return };
                    return Remote::of(inner).signed_out_now();
                }
                Err(Failed::Skew(e) | Failed::Offline(e)) => {
                    if !told {
                        say(&format!("sync {}: {e}; retrying", T::ID));
                        told = true;
                    }
                    let jitter = u32::from(crate::uuid_v4().as_bytes()[0]) * 2;
                    super::sleep(wait + jitter).await;
                    wait = (wait * 2).min(10_000);
                    if weak.strong_count() == 0 {
                        return;
                    }
                    continue;
                }
            },
        };
        (wait, told) = (250, false);
        pump(&weak, link).await;
        if weak.strong_count() == 0 {
            return;
        }
    }
}

/// Each second, how far the page's screen lags, to a server that paces by
/// it, once something renders the copy; until every handle is gone.
async fn report<T: Cell>(weak: Weak<Inner<T>>) {
    loop {
        super::sleep(1000).await;
        let Some(inner) = weak.upgrade() else { return };
        let lag = {
            let mut s = lock(&inner.screen);
            let now = s.0.map_or(0, |t| super::now_ms() - t);
            (s.2, std::mem::take(&mut s.1).max(now))
        };
        if lag.0 && lock(&inner.can).iter().any(|c| c == "seen") {
            Remote::of(inner).send(json!({ "t": "seen", "ms": lag.1.max(0) }));
        }
    }
}

/// One link: send what waits, then move messages both ways until it drops,
/// or every handle of the copy is gone (its sender with it): the copy is
/// held only while a message is taken.
async fn pump<T: Cell>(weak: &Weak<Inner<T>>, mut link: Link) {
    let Some(inner) = weak.upgrade() else { return };
    let (tx, mut out) = unbounded_channel::<String>();
    for q in lock(&inner.copy).pending.clone() {
        let m = q.msg().to_string();
        // Queued before this server's limit was known: sent, it would close
        // the link, and be sent again on the next one, forever.
        // Read and let go: what hears a refusal may make a call, which reads it.
        let most = *lock(&inner.most);
        match most.and_then(|most| crate::status::too_big(m.len(), most)) {
            Some(why) => Remote::of(inner.clone()).take(json!({ "t": "reply", "op": q.op, "err": why })),
            None => _ = tx.send(m),
        }
    }
    *lock(&inner.out) = Some(tx);
    inner.online.store(true, Ordering::SeqCst);
    Remote::of(inner).tell();
    loop {
        tokio::select! {
            h = link.rx.recv() => match h {
                Some(Heard::Text(t)) => match (serde_json::from_str::<Value>(&t), weak.upgrade()) {
                    (Ok(m), Some(inner)) => Remote::of(inner).take(m),
                    _ => break,
                },
                Some(Heard::Open) => {}
                Some(Heard::Closed) | None => break,
            },
            m = out.recv() => match m {
                Some(m) if link.send(&m) => {}
                _ => break,
            },
        }
    }
    let Some(inner) = weak.upgrade() else { return };
    let r = Remote::of(inner);
    r.inner.online.store(false, Ordering::SeqCst);
    *lock(&r.inner.out) = None;
    // Replied to, its end to come on this link: that end went with it.
    let sent: std::collections::HashSet<String> = lock(&r.inner.copy).pending.iter().map(|q| q.op.clone()).collect();
    let gone: Vec<_> = {
        let mut ends = lock(&r.inner.ends);
        let ops: Vec<String> = ends.keys().filter(|op| !sent.contains(*op)).cloned().collect();
        ops.into_iter().filter_map(|op| ends.remove(&op)).collect()
    };
    for end in gone {
        end.send(Err(crate::Rejected::lost(format!("{}: ran; its end went with that link", end.method()))));
    }
    r.tell();
}

impl<T: Cell> Remote<T> {
    /// Make the call on the copy and send it (an async method's caller waits
    /// at `end` for its end). In a full queue it makes room by dropping the
    /// oldest past [`Self::retain`], or is refused.
    fn predict(&self, method: &str, args: Value, end: Option<crate::Reply>) -> Result<Value> {
        let (out, q, gone, next, seen) = {
            let c = lock(&self.inner.copy);
            if self.inner.signed_out.load(Ordering::SeqCst) {
                return Err(crate::Rejected::coded(crate::Code::AccessDenied, "signed out: sign in again to call"));
            }
            let keep = *lock(&self.inner.keep);
            let room = crate::status::room(c.pending.len(), c.pending.first().map(|q| q.at), keep, super::now_ms())?;
            let op = crate::cx::Op::new();
            let cx = Cx::synced(super::now_ms(), T::ID, &By::User(c.user.clone()), &op);
            let waits = T::UNPREDICTED.contains(&method);
            let (out, next) = match waits {
                // Sent as is: the server alone runs it (and may refuse it).
                true => (Value::Null, None),
                false => {
                    let mut next = (*c.shown).clone();
                    (apply(&mut next, &cx, method, args.clone())?, Some(next))
                }
            };
            let at = cx.now();
            let q =
                Queued { op: op.to_string(), method: method.into(), args, inputs: cx.into_asks().inputs, at, waits };
            if let Some(most) = *lock(&self.inner.most)
                && let Some(why) = crate::status::too_big(q.msg().to_string().len(), most)
            {
                return Err(Rejected::new(why));
            }
            (out, q, room.map(|w| (c.pending[0].clone(), w)), next, c.shown.clone())
        };
        if let Some(end) = end {
            lock(&self.inner.ends).insert(q.op.clone(), end);
        }
        // The one it drops first: never taken back from a twin tab, nor written back.
        if let Some((g, _)) = &gone {
            self.applied(&Value::String(g.op.clone()));
        }
        self.change(|c| {
            if let Some((g, _)) = &gone {
                c.take_out(|w| w.op == g.op);
            }
            c.put_in(q.clone());
            // Shown at once: the call made on what was shown is what a
            // replay of every waiting call makes, at the cost of one call
            // however long the queue (a drop, a twin's calls since, held
            // parts or merges replay).
            let fast = gone.is_none() && c.paths.is_empty() && c.merges.is_empty() && Arc::ptr_eq(&c.shown, &seen);
            match (fast, next) {
                (true, Some(next)) => c.shown = Arc::new(next),
                (true, None) => {}
                (false, _) => c.reshow(),
            }
        });
        if let Some((gone, waited)) = gone {
            let why = crate::status::dropped(waited);
            say(&format!("sync {}: {}: {}", T::ID, gone.method, why.why));
            if let Some(end) = lock(&self.inner.ends).remove(&gone.op) {
                end.send(Err(why.clone()));
            }
            let fs = lock(&self.inner.refusals).clone();
            fs.iter().for_each(|f| f(&gone.method, &why));
        }
        self.send(q.msg());
        Ok(out)
    }
}

impl<T: Cell> Door<T> for Remote<T> {
    /// Predicted: applied to the copy at once and sent; works offline (queued).
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.predict(method, args, None)
    }

    /// Predicted like `call`; an async method's end comes from the server.
    fn ask(&self, method: &str, args: Value) -> Result<crate::Answer> {
        if T::async_mode(method).is_none() {
            return self.call(method, args).map(|v| crate::Answer::ready(Ok(v)));
        }
        let (end, answer) = crate::Reply::new(method);
        self.predict(method, args, Some(end))?;
        Ok(answer)
    }

    fn __confirmed(&self, method: &str, args: Value) -> Result<(Value, crate::Answer)> {
        let (end, answer) = crate::Reply::new(method);
        self.predict(method, args, Some(end)).map(|v| (v, answer))
    }

    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.state())
    }

    fn own(&self, key: &str, res: Option<Box<dyn std::any::Any + Send>>) {
        let old = match res {
            Some(r) => lock(&self.inner.owned).insert(key.into(), r),
            None => lock(&self.inner.owned).remove(key),
        };
        drop(old);
    }
}
