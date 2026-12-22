//! One link's session, the server's side: a client (a copy, a tool, a peer
//! app) says hello, gets what it may see of the cell and patches after each
//! change, and calls. The same protocol runs over a WebSocket (`sync`, with
//! `net`) and over the app's local door (`door`: frames on a private socket,
//! in every build), so this user's tools reach any running app.
use crate::handle::Raw;
use crate::patch;
use crate::{By, Rejected, Result};
#[cfg(server)]
use crate::{Cell, Handle};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

pub use crate::config::Limits;

pub(crate) fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One frame of a link, whatever carries it.
pub(crate) enum Msg {
    Text(String),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    /// Closing, with a code (WebSocket's) and why.
    Close(u16, String),
}

/// A link's socket: the local door's frames, or (`net`) a WebSocket.
pub(crate) enum Sock {
    Door(crate::door::Frames),
    /// A link carried in the process: a window page's JS client
    /// (`aio::kit::use_js_client`), its frames by channel.
    #[cfg_attr(not(feature = "kit"), allow(dead_code))]
    Pipe(tokio::sync::mpsc::UnboundedReceiver<Msg>, tokio::sync::mpsc::UnboundedSender<Msg>),
    #[cfg(server)]
    Ws(axum::extract::ws::WebSocket),
    /// One link of a socket that carries several ([`crate::mux`]).
    #[cfg(server)]
    Chan(crate::mux::Chan),
    /// aio's local socket: a JSON frame a line ([`crate::compat::local`]),
    /// and a line read before the session began, its first.
    #[cfg(all(feature = "compat", server))]
    Lines(tokio_util::codec::Framed<crate::ipc::Stream, tokio_util::codec::LinesCodec>, Option<String>),
}

impl Sock {
    /// The next frame; `None` when the link is gone. Cancel-safe: a frame
    /// is taken whole or not at all.
    pub(crate) async fn recv(&mut self) -> Option<Msg> {
        match self {
            Self::Door(f) => crate::door::recv(f).await,
            Self::Pipe(rx, _) => rx.recv().await,
            #[cfg(server)]
            Self::Ws(w) => {
                use axum::extract::ws::{CloseFrame, Message as M};
                use tokio_tungstenite::tungstenite::error::{CapacityError, Error};
                let m = match w.recv().await? {
                    Ok(m) => m,
                    // Refused by its frame's head (the socket's limit is the link's): said, as `next_ax` does.
                    Err(e) => {
                        if let Ok(e) = e.into_inner().downcast::<Error>()
                            && let Error::Capacity(CapacityError::MessageTooLong { size, max_size }) = *e
                        {
                            let reason = format!("message too big: {size} bytes, the limit is {max_size}");
                            _ = w.send(M::Close(Some(CloseFrame { code: 1009, reason: reason.into() }))).await;
                        }
                        return None;
                    }
                };
                match m {
                    M::Text(t) => Some(Msg::Text(t.to_string())),
                    M::Ping(p) => Some(Msg::Ping(p.to_vec())),
                    M::Pong(p) => Some(Msg::Pong(p.to_vec())),
                    M::Binary(_) | M::Close(_) => None,
                }
            }
            #[cfg(server)]
            Self::Chan(c) => c.recv().await,
            #[cfg(all(feature = "compat", server))]
            Self::Lines(f, first) => match first.take() {
                Some(t) => Some(Msg::Text(t)),
                None => futures_util::StreamExt::next(f).await?.ok().map(Msg::Text),
            },
        }
    }

    pub(crate) async fn send(&mut self, m: Msg) -> std::io::Result<()> {
        match self {
            Self::Door(f) => crate::door::send(f, m).await,
            Self::Pipe(_, tx) => tx.send(m).map_err(|_| std::io::Error::other("the page's link is gone")),
            #[cfg(server)]
            Self::Ws(w) => {
                use axum::extract::ws::{CloseFrame, Message as M};
                let m = match m {
                    Msg::Text(t) => M::Text(t.into()),
                    Msg::Ping(p) => M::Ping(p.into()),
                    Msg::Pong(p) => M::Pong(p.into()),
                    Msg::Close(code, why) => M::Close(Some(CloseFrame { code, reason: why.into() })),
                };
                w.send(m).await.map_err(std::io::Error::other)
            }
            #[cfg(server)]
            Self::Chan(c) => c.send(m).await,
            // Lines carry text only; the socket closing is the link's end.
            #[cfg(all(feature = "compat", server))]
            Self::Lines(f, _) => match m {
                Msg::Text(t) => futures_util::SinkExt::send(f, t).await.map_err(std::io::Error::other),
                Msg::Close(..) => futures_util::SinkExt::<String>::close(f).await.map_err(std::io::Error::other),
                Msg::Ping(_) | Msg::Pong(_) => Ok(()),
            },
        }
    }

    /// Does this side ping the client? A WebSocket does (a silent link is
    /// dead within `DEAD`); the door and aio's socket don't need to: a
    /// process that goes away closes its socket, and a copy there pings, answered.
    fn pings(&self) -> bool {
        match self {
            Self::Door(_) => false,
            #[cfg(all(feature = "compat", server))]
            Self::Lines(..) => false,
            _ => true,
        }
    }
}

/// A client's link to the app, opened or closed ([`crate::http::Http::on_link`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presence {
    /// Opened (true) or closed.
    pub online: bool,
    /// The session's user with accounts; else who the client says (`peer`).
    pub user: String,
    /// The client's address.
    pub from: String,
}

pub(crate) type OnLink = Arc<dyn Fn(&Presence) + Send + Sync>;

/// Who another app on the door is to this one, by its id
/// ([`crate::http::Http::resolve_peer`]); `None`: no one in particular.
pub(crate) type Peers = Arc<dyn Fn(&str) -> Option<crate::Caller> + Send + Sync>;

/// What the app hears of its links, and who a peer app is to it.
#[derive(Clone, Default)]
pub(crate) struct Hooks {
    pub(crate) on_link: Option<OnLink>,
    pub(crate) peers: Option<Peers>,
}

/// A cell served beside the app's own on `/ws` ([`crate::http::Http::cell`]):
/// a link's hello names it.
#[cfg(server)]
pub(crate) trait Beside: Send + Sync {
    fn id(&self) -> &'static str;
    /// Its state's size (JSON bytes), and whether it is enabled (not tripped).
    fn vitals(&self) -> (usize, bool);
    /// [`session`] on this cell, its hello read.
    #[allow(clippy::too_many_arguments)]
    fn session(
        &self,
        w: Sock,
        limits: Limits,
        from: String,
        gate: Gate,
        signed: Option<By>,
        calls: Calls,
        hooks: Hooks,
        hello: Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<(), String>> + Send>>;
    /// With its copy as `seed`'s viewer sees it (a page's first paint).
    #[cfg(all(feature = "kit", server))]
    fn seed(&self, seed: crate::ui::Seed) -> crate::ui::Seed;
    /// The handle itself (a `Handle<U>`), for the test kit.
    #[cfg(feature = "testing")]
    fn any(&self) -> &(dyn std::any::Any + Send + Sync);
    /// What `seer` sees of it, as the aio cells it is ([`crate::compat::wire`]).
    #[cfg(feature = "compat")]
    fn aio_cells(&self, seer: &crate::Caller) -> Value;
    #[cfg(feature = "compat")]
    fn events(&self) -> tokio::sync::broadcast::Receiver<(u64, crate::Event)>;
    /// Its method aio's `<cell>:<method>` calls, if one of its aio cells is `cell`.
    #[cfg(feature = "compat")]
    fn aio_method(&self, cell: &str, method: &str) -> Option<String>;
    #[cfg(feature = "compat")]
    fn is_async(&self, method: &str) -> bool;
    /// `method` called by `by` through `gate` (blocking), followed to its
    /// end; its pieces to `parts`, when the caller streams it.
    #[cfg(feature = "compat")]
    fn ask(
        &self,
        gate: &Gate,
        by: &By,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        parts: Option<crate::answer::Pieces>,
    ) -> crate::Result<(Option<Value>, crate::Answer)>;
    /// What `seer` may call of it ([`crate::compat::wire::methods_for`]).
    #[cfg(feature = "compat")]
    fn aio_methods(&self, seer: &crate::Caller) -> Value;
    #[cfg(feature = "compat")]
    fn closing(&self) -> bool;
}

#[cfg(server)]
impl<U: Cell> Beside for Handle<U> {
    fn id(&self) -> &'static str {
        U::ID
    }

    fn vitals(&self) -> (usize, bool) {
        self.raw.vitals()
    }

    fn session(
        &self,
        w: Sock,
        limits: Limits,
        from: String,
        gate: Gate,
        signed: Option<By>,
        calls: Calls,
        hooks: Hooks,
        hello: Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<(), String>> + Send>> {
        Box::pin(session(self.raw.clone(), w, limits, from, gate, signed, calls, hooks, Some(hello)))
    }

    #[cfg(all(feature = "kit", server))]
    fn seed(&self, seed: crate::ui::Seed) -> crate::ui::Seed {
        seed.cell(self)
    }

    #[cfg(feature = "testing")]
    fn any(&self) -> &(dyn std::any::Any + Send + Sync) {
        self
    }

    #[cfg(feature = "compat")]
    fn aio_cells(&self, seer: &crate::Caller) -> Value {
        crate::compat::wire::cells::<U>(&View::of(&self.raw, seer).shown)
    }

    #[cfg(feature = "compat")]
    fn events(&self) -> tokio::sync::broadcast::Receiver<(u64, crate::Event)> {
        Handle::events(self)
    }

    #[cfg(feature = "compat")]
    fn aio_method(&self, cell: &str, method: &str) -> Option<String> {
        crate::compat::data::method_of(<U as crate::kind::KindOf>::KIND, cell, method)
    }

    #[cfg(feature = "compat")]
    fn is_async(&self, method: &str) -> bool {
        U::async_mode(method).is_some()
    }

    #[cfg(feature = "compat")]
    fn ask(
        &self,
        gate: &Gate,
        by: &By,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        parts: Option<crate::answer::Pieces>,
    ) -> crate::Result<(Option<Value>, crate::Answer)> {
        gate.ask(&self.raw.by(by.clone()), by, from, method, args, None, parts)
    }

    #[cfg(feature = "compat")]
    fn aio_methods(&self, seer: &crate::Caller) -> Value {
        crate::compat::wire::methods_for(&*self.raw.state(), seer)
    }

    #[cfg(feature = "compat")]
    fn closing(&self) -> bool {
        Handle::closing(self)
    }
}

/// The caller `f` makes of peer app `app`; a hook that panics is said and
/// makes no one in particular.
pub(crate) fn resolve(f: &Peers, app: &str) -> Option<crate::Caller> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(app))).unwrap_or_else(|_| {
        eprintln!("WARN  [aio] sync: the resolve_peer hook panicked for app {app}; it is no one in particular");
        None
    })
}

/// What runs a link's server fns ([`crate::fns`]); a build without `net`
/// has none.
#[cfg(server)]
pub(crate) type Calls = crate::fns::Served;
#[cfg(not(server))]
#[derive(Clone)]
pub(crate) struct Calls;

/// No server fns: a link that calls one is told so.
pub(crate) fn no_calls() -> Calls {
    #[cfg(server)]
    return crate::fns::Served {
        fns: Default::default(),
        account: None,
        known: None,
        from: (None, Default::default()),
    };
    #[cfg(not(server))]
    Calls
}

/// Where a link's calls come from, as [`crate::before_call`] sees it: none
/// on the local door.
pub(crate) fn request_of(calls: &Calls) -> Option<Arc<crate::Request>> {
    #[cfg(server)]
    {
        let (ip, headers) = &calls.from;
        let text = |(k, v): (&axum::http::HeaderName, &axum::http::HeaderValue)| {
            Some((k.as_str().to_string(), v.to_str().ok()?.to_string()))
        };
        let headers: Vec<(String, String)> = headers.iter().filter_map(text).collect();
        (ip.is_some() || !headers.is_empty()).then(|| Arc::new(crate::Request { ip: *ip, headers }))
    }
    #[cfg(not(server))]
    {
        _ = calls;
        None
    }
}

/// A copy pings its server this often…
pub const PING: Duration = Duration::from_secs(2);
/// …and drops a link it has heard nothing on for this long.
pub const DEAD: Duration = Duration::from_secs(5);
/// A server drops a client that takes longer than this to take a message.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Largest message either side accepts.
pub(crate) const MAX_MESSAGE: usize = 64 << 20;

/// A client link's pulse (aio's transport probe): when it was last heard,
/// and the round trip of the server's pings, graded by `[vitals]
/// transport`; a step up to warning or frozen is said in the log with
/// who it is, and the way back.
pub(crate) struct Pulse {
    pub(crate) heard: tokio::time::Instant,
    /// When `heard` was last put in the link's listing (at most each second).
    listed: tokio::time::Instant,
    pinged: Option<tokio::time::Instant>,
    track: crate::vitals::Track,
    /// Its listed id and who it is, once known.
    pub(crate) link: Option<(u64, String)>,
}

impl Pulse {
    pub(crate) fn new() -> Self {
        let now = tokio::time::Instant::now();
        Self { heard: now, listed: now, pinged: None, track: Default::default(), link: None }
    }

    /// A frame came: heard now, said in the link's listing once a second.
    fn heard(&mut self) {
        self.heard = tokio::time::Instant::now();
        if let Some((id, _)) = &self.link
            && self.heard - self.listed >= Duration::from_secs(1)
        {
            self.listed = self.heard;
            if let Some(c) = lock(clients()).get_mut(id) {
                c.heard = crate::store::now_ms();
            }
        }
    }

    /// Its pong came, `rtt` after the ping.
    fn pong(&mut self, rtt: Duration) {
        let ms = rtt.as_millis() as u64;
        let Some((id, who)) = &self.link else { return };
        // On loopback a stall is the client's own main thread, not the network.
        let loopback = lock(clients()).get_mut(id).is_some_and(|c| {
            c.rtt = Some(ms);
            c.from.parse::<std::net::SocketAddr>().is_ok_and(|a| a.ip().is_loopback())
        });
        let status = crate::vitals::get().transport.grade(ms);
        let step = self.track.step(status, crate::store::now_ms());
        crate::vitals::linked(*id, loopback, crate::vitals::Layer { status, measured: ms, since: self.track.since });
        if let Some(s) = step {
            crate::vitals::stepped("transport", s, &crate::vitals::transport_says(s, who, ms));
        }
    }
}

/// The next JSON message from a client; `None` when it's gone. Pings it
/// while waiting (its pong times the round trip: [`Pulse`]); a client not
/// heard from (any frame) for `DEAD` is gone.
///
/// With its size, for the caller to pace the link by ([`Pace::take_n`]) once
/// it has the message: a wait in here is dropped, the message with it, when
/// another branch of the caller's `select!` is first.
pub(crate) async fn next_ax(w: &mut Sock, pulse: &mut Pulse, max: usize) -> Option<(Value, f64)> {
    let mut ping = tokio::time::Instant::now() + PING;
    loop {
        tokio::select! {
            m = w.recv() => {
                pulse.heard();
                match m? {
                    // Too big: say so (1009 names the limit), never a silent drop.
                    Msg::Text(t) if t.len() > max => {
                        let why = format!("message too big: {} bytes, the limit is {max}", t.len());
                        _ = w.send(Msg::Close(1009, why)).await;
                        return None;
                    }
                    Msg::Text(t) => return Some((serde_json::from_str(&t).ok()?, t.len() as f64)),
                    Msg::Pong(_) => {
                        if let Some(at) = pulse.pinged.take() {
                            pulse.pong(at.elapsed());
                        }
                    }
                    // A WebSocket answers pings itself; the door's are answered here.
                    Msg::Ping(p) if !w.pings() => w.send(Msg::Pong(p)).await.ok()?,
                    Msg::Ping(_) => continue,
                    Msg::Close(..) => return None,
                }
            }
            _ = tokio::time::sleep_until(ping), if w.pings() => {
                if pulse.heard.elapsed() > DEAD {
                    return None;
                }
                w.send(Msg::Ping(Vec::new())).await.ok()?;
                pulse.pinged.get_or_insert_with(tokio::time::Instant::now);
                ping += PING;
            }
        }
    }
}

/// Send to a client. One that stopped reading is dropped after
/// `SEND_TIMEOUT` instead of holding its session forever; it gets the
/// full state when it comes back.
pub(crate) async fn send_ax(w: &mut Sock, v: &Value) -> std::result::Result<(), String> {
    send_text(w, v.to_string()).await
}

/// States and patches sent to clients this run: (bytes, messages).
static BROADCAST: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// What [`send_view`] has sent this run: (bytes, messages).
#[cfg(server)]
pub(crate) fn broadcast() -> (u64, u64) {
    let [b, m] = &BROADCAST;
    (b.load(std::sync::atomic::Ordering::Relaxed), m.load(std::sync::atomic::Ordering::Relaxed))
}

/// [`send_ax`] of a state or patch, counted for cell `meter`'s cost and
/// its link's bytes (`meter`: the cell and the link), and in [`broadcast`].
pub(crate) async fn send_view(
    w: &mut Sock,
    meter: Option<(&'static str, u64)>,
    v: &Value,
) -> std::result::Result<(), String> {
    let text = v.to_string();
    let [b, m] = &BROADCAST;
    b.fetch_add(text.len() as u64, std::sync::atomic::Ordering::Relaxed);
    m.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some((cell, link)) = meter {
        crate::cost::sent(cell, v, text.len());
        if let Some(c) = lock(clients()).get_mut(&link) {
            c.sent += text.len() as u64;
            c.last_sent = text.len() as u64;
        }
    }
    send_text(w, text).await
}

pub(crate) async fn send_text(w: &mut Sock, text: String) -> std::result::Result<(), String> {
    match tokio::time::timeout(SEND_TIMEOUT, w.send(Msg::Text(text))).await {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(_) => Err(format!("the client stopped reading for {SEND_TIMEOUT:?}; dropped")),
    }
}

/// What one client has been sent: its view and the event it is at.
pub(crate) struct View {
    pub(crate) seq: u64,
    pub(crate) shown: Arc<Value>,
    /// The view's JSON size when last measured (0: not yet), for [`whole`].
    pub(crate) size: usize,
    /// The paths it subscribed to (empty: the whole view).
    pub(crate) paths: Arc<[String]>,
    /// When a patch last carried the view's digest (`None`: none yet).
    pub(crate) digested: Option<tokio::time::Instant>,
}

impl View {
    #[cfg(all(feature = "compat", server))]
    pub(crate) fn of(h: &dyn Linked, viewer: &crate::Caller) -> Self {
        Self::at(h, viewer, Arc::from([]))
    }

    /// What `viewer` sees of the parts `paths` name (empty: all of it).
    pub(crate) fn at(h: &dyn Linked, viewer: &crate::Caller, paths: Arc<[String]>) -> Self {
        let (seq, shown) = h.shown(viewer);
        let shown = match paths.is_empty() {
            true => shown,
            false => Arc::new(crate::filter::pick(&shown, &paths)),
        };
        Self { seq, shown, size: 0, paths, digested: None }
    }

    fn full(&self) -> Value {
        let mut m = json!({ "t": "state", "seq": self.seq, "state": *self.shown });
        if !self.paths.is_empty() {
            m["paths"] = json!(*self.paths);
        }
        m
    }

    /// The patch from what was sent to what the viewer sees now, with the
    /// digest of the view it makes (and, `js`, its [`patch::js_digest`]);
    /// `None` if nothing they may see changed. A patch over `full_percent`
    /// of the view is the view instead. A big view's digest costs more than
    /// the rest of its patch, so it goes at most once a [`DIGEST_EVERY`]: a
    /// copy that drifted is resynced by the next one.
    fn advance(&mut self, h: &dyn Linked, viewer: &crate::Caller, full_percent: u32, js: bool) -> Option<Value> {
        let now = View::at(h, viewer, self.paths.clone());
        if now.seq <= self.seq {
            return None;
        }
        let ops = patch::diff(&self.shown, &now.shown);
        if ops.is_empty() {
            // Nothing visible changed: the client's patch chain stays as is.
            return None;
        }
        let (mut size, mut digested) = (self.size, self.digested);
        let whole = whole(&ops, full_percent, &mut size, || patch::json_len(&*now.shown));
        let msg = match whole {
            true => now.full(),
            false => {
                let mut m = json!({ "t": "patch", "prev": self.seq, "seq": now.seq, "ops": ops });
                let due = digested.is_none_or(|t| t.elapsed() >= DIGEST_EVERY);
                if due {
                    size = patch::json_len(&*now.shown);
                    digested = Some(tokio::time::Instant::now());
                }
                if due || size < DIGEST_FREE {
                    m["digest"] = patch::digest(&now.shown).into();
                    if js {
                        m["jsdigest"] = patch::js_digest(&now.shown).into();
                    }
                }
                m
            }
        };
        *self = View { size, digested, ..now };
        Some(msg)
    }
}

/// A view smaller than this (JSON bytes) has its digest on every patch.
const DIGEST_FREE: usize = 64 << 10;
/// A bigger view's patches carry its digest at most this often.
const DIGEST_EVERY: Duration = Duration::from_secs(1);

/// A patch shorter than this always goes as a patch: the view isn't weighed.
const WEIGH_FROM: usize = 256;

/// Is the view cheaper to send than `ops` (aio's `fullStateThreshold`): the
/// patch is over `percent` of the view's size. The view is measured
/// (`view`) only when the patch may be that big: a patch under half that
/// share of its size as last measured (`size`, kept here) is a patch.
pub(crate) fn whole(ops: &[patch::Op], percent: u32, size: &mut usize, view: impl FnOnce() -> usize) -> bool {
    if percent == 0 {
        return true;
    }
    let (n, p) = (patch::json_len(&ops) as u128, u128::from(percent));
    if n < WEIGH_FROM as u128 || (*size > 0 && n * 200 <= *size as u128 * p) {
        return false;
    }
    *size = view();
    n * 100 > *size as u128 * p
}

/// When a link's next change goes (aio's `syncIntervalMs`): the first of a
/// burst at once, then at most one per `every`, the changes between folded
/// into one patch; a change a person made (a user's or an agent's call)
/// goes at once. A link that is slow to take its messages is sent only the
/// newest view once it takes them again (backpressure: nothing queues). A
/// client whose screen lags ([`Stale`]) is sent `times` less often, a
/// person's change too (its own calls' changes still go with their reply).
pub(crate) struct Paced {
    every: Duration,
    last: Option<tokio::time::Instant>,
    due: Option<tokio::time::Instant>,
    pub(crate) stale: Stale,
}

/// A lagging screen's window is at least this, times its lag's step (so a
/// server that paces nothing, `sync_interval = "0s"`, still eases off).
const STALE_FLOOR: Duration = Duration::from_millis(50);

impl Paced {
    pub(crate) fn new(every: Duration) -> Self {
        Self { every, last: None, due: None, stale: Stale::default() }
    }

    fn window(&self) -> Duration {
        match self.stale.times {
            0 | 1 => self.every,
            n => self.every.max(STALE_FLOOR) * n,
        }
    }

    /// A change came (`urgent`: a person's): send it now, or `false`: when
    /// [`Self::due`] ends.
    pub(crate) fn now(&mut self, urgent: bool) -> bool {
        let now = tokio::time::Instant::now();
        let window = self.window();
        match self.last {
            Some(last) if (!urgent || self.stale.times > 1) && now < last + window => {
                self.due.get_or_insert(last + window);
                false
            }
            _ => true,
        }
    }

    /// The link is up to date as of now.
    pub(crate) fn sent(&mut self) {
        (self.last, self.due) = (Some(tokio::time::Instant::now()), None);
    }

    /// Ends when a held change is due; never, with none held.
    pub(crate) async fn due(&self) {
        match self.due {
            Some(at) => tokio::time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    }
}

/// aio's render-staleness backpressure: how far a client's screen lags
/// behind what it was sent (`ms`, as it says) sets how often it is sent
/// changes. Past 100 ms, half as often; past 300 ms, a quarter; three
/// reports in a row under 100 ms and it steps back one (aio's
/// `BP_STALENESS_*`, `BP_RECOVERY_PINGS`). A client that never says is
/// never slowed.
#[derive(Default)]
pub(crate) struct Stale {
    /// 1, 2 or 4 (0: never said).
    pub(crate) times: u32,
    lows: u32,
}

impl Stale {
    /// A report of `ms`; the step it made, if any (from, to).
    pub(crate) fn heard(&mut self, ms: u64) -> Option<(u32, u32)> {
        let was = self.times.max(1);
        let now = match ms {
            301.. => 4,
            101.. => 2,
            _ => {
                self.lows += 1;
                match self.lows >= 3 && was > 1 {
                    true => was / 2,
                    false => was,
                }
            }
        };
        if ms > 100 || now != was {
            self.lows = 0;
        }
        self.times = now;
        (now != was).then_some((was, now))
    }

    /// Hear `ms` from `who`, saying a step in the log.
    pub(crate) fn said(&mut self, ms: u64, who: &str) {
        match self.heard(ms) {
            Some((was, now)) if now > was => {
                crate::warn!(cat: "vitals", "{who}: its screen lags {ms} ms: its changes go {now}x apart (were {was}x)")
            }
            Some((was, now)) => {
                crate::info!(cat: "vitals", "{who}: its screen caught up: its changes go {now}x apart (were {was}x)")
            }
            None => {}
        }
    }
}

/// Did a person make the event (their change skips the pacing window)?
pub(crate) fn urgent(ev: &std::result::Result<(u64, crate::Event), RecvError>) -> bool {
    matches!(ev, Ok((_, e)) if matches!(e.by, By::User(_) | By::Agent(_)))
}

/// Who may call through one link. A debug build's local door: its tools may
/// call any method (the OS admits only this user); a release build's
/// (`Local`), a client with the key or a session: only `#[client]` methods
/// as their rules say, a session's role read again on each call (a changed
/// role counts at once).
#[derive(Clone)]
#[cfg_attr(not(server), allow(dead_code))]
pub(crate) enum Gate {
    Door,
    /// A release build's door: any process of this user may open it, so it
    /// gets what a client gets, never the operator's rights.
    Local,
    Key,
    Signed(Arc<crate::auth::Auth>, String),
    /// A user the app knows by token ([`crate::auth::Users`]), with this role.
    Known(Known),
}

/// A known user's role: fixed (a peer's), or pushed live when their token's
/// re-check says another ([`Known::live`]).
#[derive(Clone)]
pub(crate) struct Known {
    role: Arc<std::sync::Mutex<String>>,
    ticks: Option<tokio::sync::watch::Receiver<u64>>,
}

impl Known {
    pub(crate) fn fixed(role: String) -> Self {
        Self { role: Arc::new(std::sync::Mutex::new(role)), ticks: None }
    }

    /// The role, and how its re-check sets another.
    #[cfg_attr(not(server), allow(dead_code))]
    pub(crate) fn live(role: String) -> (Self, Push) {
        let (tx, rx) = tokio::sync::watch::channel(0);
        let role = Arc::new(std::sync::Mutex::new(role));
        (Self { role: role.clone(), ticks: Some(rx) }, Push { role, tx })
    }

    fn now(&self) -> String {
        self.role.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Sets a [`Known`] role: its links see the new role's view at once.
#[cfg_attr(not(server), allow(dead_code))]
pub(crate) struct Push {
    role: Arc<std::sync::Mutex<String>>,
    tx: tokio::sync::watch::Sender<u64>,
}

#[cfg_attr(not(server), allow(dead_code))]
impl Push {
    pub(crate) fn set(&self, role: String) {
        *self.role.lock().unwrap_or_else(|e| e.into_inner()) = role;
        self.tx.send_modify(|n| *n += 1);
    }
}

impl Gate {
    /// A call by `viewer` through this link, `op` its synced id if any.
    /// Blocking: it may read the session.
    #[cfg_attr(not(all(feature = "compat", server)), allow(dead_code))]
    pub(crate) fn call(
        &self,
        h: &Raw,
        viewer: &By,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
    ) -> Result<Option<Value>> {
        let role = match self {
            Gate::Door => {
                return match op {
                    Some(op) => h.call_from(method, args, op),
                    None => h.call(method, args).map(Some),
                };
            }
            Gate::Local | Gate::Key => None,
            Gate::Known(k) => Some(k.now()),
            Gate::Signed(a, t) => Some(
                live(a, t)
                    .ok_or_else(|| Rejected::coded(crate::Code::AccessDenied, "sign in first: this session ended"))?
                    .role,
            ),
        };
        h.call_by(&crate::Caller { by: viewer.clone(), role }, from, method, args, op)
    }

    /// [`Self::call`], followed to its end: an async method's answer to come.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ask(
        &self,
        h: &Raw,
        viewer: &By,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
        parts: Option<crate::answer::Pieces>,
    ) -> Result<(Option<Value>, crate::Answer)> {
        let role = match self {
            Gate::Door => return h.ask_by(None, None, method, args, op, parts),
            Gate::Local | Gate::Key => None,
            Gate::Known(k) => Some(k.now()),
            Gate::Signed(a, t) => Some(
                live(a, t)
                    .ok_or_else(|| Rejected::coded(crate::Code::AccessDenied, "sign in first: this session ended"))?
                    .role,
            ),
        };
        h.ask_by(Some(&crate::Caller { by: viewer.clone(), role }), from, method, args, op, parts)
    }

    /// Ticks when the role may have changed: an account change, or a known
    /// user's re-check.
    pub(crate) fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        match self {
            Gate::Signed(a, _) => Some(a.changes()),
            Gate::Known(k) => k.ticks.clone(),
            _ => None,
        }
    }

    /// The link's role now, for what it may see (`#[cell(visible = f)]`).
    /// Blocking: it may read the session.
    pub(crate) fn role(&self) -> Option<String> {
        match self {
            Gate::Door | Gate::Local | Gate::Key => None,
            Gate::Known(k) => Some(k.now()),
            Gate::Signed(a, t) => live(a, t).map(|s| s.role),
        }
    }
}

/// Whether the accounts changed (`false`: they never will again); never,
/// without accounts.
pub(crate) async fn changed(rx: &mut Option<tokio::sync::watch::Receiver<u64>>) -> bool {
    match rx {
        Some(r) => r.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

/// One open link, for `ax clients`.
pub(crate) struct Client {
    pub(crate) cell: &'static str,
    pub(crate) user: String,
    /// `aio-rs`, `tool` or `aio`.
    pub(crate) wire: &'static str,
    /// The peer's address, or `door`.
    pub(crate) from: String,
    pub(crate) since: i64,
    /// Its last ping's round trip (ms), once one came back.
    pub(crate) rtt: Option<u64>,
    /// The bytes of the states and patches it was sent.
    pub(crate) sent: u64,
    /// The bytes of the last one.
    pub(crate) last_sent: u64,
    /// When it was last heard (ms since the epoch).
    pub(crate) heard: i64,
    /// Changes it fell behind on, and got as one newer view (its backpressure).
    pub(crate) behind: u64,
}

impl Client {
    /// A link opened now, nothing sent yet.
    pub(crate) fn new(cell: &'static str, user: String, wire: &'static str, from: String) -> Self {
        let now = crate::store::now_ms();
        Self { cell, user, wire, from, since: now, rtt: None, sent: 0, last_sent: 0, heard: now, behind: 0 }
    }
}

/// Every open link of this process, by id.
pub(crate) fn clients() -> &'static Mutex<HashMap<u64, Client>> {
    static C: std::sync::OnceLock<Mutex<HashMap<u64, Client>>> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// A link listed while it lives.
pub(crate) struct Listed(pub(crate) u64);

impl Listed {
    pub(crate) fn new(c: Client) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        lock(clients()).insert(id, c);
        Self(id)
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        lock(clients()).remove(&self.0);
        crate::health::client_gone(self.0);
        crate::vitals::unlinked(self.0);
    }
}

/// Tells the app's [`crate::http::Http::on_link`] a link opened, and that
/// it closed when dropped.
pub(crate) struct Heard(Option<(OnLink, Presence)>);

impl Heard {
    pub(crate) fn new(hook: Option<OnLink>, user: &str, from: &str) -> Self {
        let link = Presence { online: true, user: user.into(), from: from.into() };
        Self(hook.inspect(|f| tell(f, &link)).map(|f| (f, link)))
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        if let Some((f, link)) = self.0.take() {
            tell(&f, &Presence { online: false, ..link });
        }
    }
}

/// Observe-only: a hook that panics is said, the link goes on.
pub(crate) fn tell(f: &OnLink, link: &Presence) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(link))).is_err() {
        eprintln!(
            "WARN  [aio] sync: the on_link hook panicked (link {} by {}); the link goes on",
            link.from, link.user
        );
    }
}

/// A time-travel ask (`{cmd: undo|redo|goto|pause|resume|where, to}`) on
/// `h`, as `by`, answered with where the cell is then: `{at, head, floor,
/// paused, steps: [{seq, method, at, ms?}]}` (`ms`: the method's own time,
/// for calls of this run). A step pauses the cell, as `pause` does
/// ([`Handle::pause`]: calls refused, schedules held), so it stays where
/// travel put it.
fn travel(h: &dyn Linked, by: &By, msg: &Value) -> Value {
    use crate::TimeAsk;
    let err = |e: String| json!({ "t": "travel", "err": e });
    let ask = match (msg["cmd"].as_str().unwrap_or("where"), msg["to"].as_u64()) {
        ("undo", _) => Some(TimeAsk::Undo),
        ("redo", _) => Some(TimeAsk::Redo),
        ("goto", Some(n)) => Some(TimeAsk::Goto(n)),
        ("pause", _) => Some(TimeAsk::Pause),
        ("resume", _) => Some(TimeAsk::Resume),
        ("where", _) => None,
        (c, _) => return err(format!("unknown time travel {c:?}: undo, redo, goto <seq>, pause, resume")),
    };
    match h.travel(by, ask) {
        Ok(tl) => {
            let steps: Vec<Value> = tl
                .steps
                .iter()
                .map(|e| {
                    let mut v = json!({ "seq": e.seq, "method": e.method, "at": e.at });
                    if let Some(d) = e.took {
                        v["ms"] = (d.as_secs_f64() * 1000.0).into();
                    }
                    v
                })
                .collect();
            json!({ "t": "travel", "at": tl.at, "head": tl.head, "floor": tl.floor, "paused": tl.paused, "steps": steps })
        }
        Err(e) => err(e.why),
    }
}

/// The open links to cell `cell`, oldest first.
pub(crate) fn listing(cell: &str) -> Value {
    let all = lock(clients());
    let mut ids: Vec<&u64> = all.iter().filter(|(_, c)| c.cell == cell).map(|(id, _)| id).collect();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            let c = &all[id];
            let degraded: Vec<Value> = crate::health::client_parts(*id)
                .into_iter()
                .map(|(name, e)| json!({ "name": name, "failures": e.failures, "since": e.since, "lastError": e.last_error }))
                .collect();
            json!({
                "id": id, "user": c.user, "wire": c.wire, "from": c.from, "since": c.since, "rtt": c.rtt,
                "sent": c.sent, "behind": c.behind, "degraded": degraded,
            })
        })
        .collect()
}

/// Every open link, for `/__aio/vitals`.
#[cfg(server)]
pub(crate) fn links() -> Vec<crate::vitals::Link> {
    let now = crate::store::now_ms();
    let mut all: Vec<_> = lock(clients())
        .iter()
        .map(|(id, c)| crate::vitals::Link {
            id: *id,
            cell: c.cell.into(),
            gap: (now - c.heard).max(0) as u64,
            last_bytes: c.last_sent,
            total_bytes: c.sent,
        })
        .collect();
    all.sort_by_key(|l| l.id);
    all
}

/// `l` as an aio hello says it.
pub(crate) fn limits_wire(l: &Limits) -> Value {
    json!({ "maxMessage": l.max_message, "callsPerSec": l.calls_per_sec })
}

#[cfg(peer)]
pub(crate) fn limits_from_wire(v: &Value) -> Option<Limits> {
    let max_message = usize::try_from(v["maxMessage"].as_u64()?).ok()?;
    let calls_per_sec = u32::try_from(v["callsPerSec"].as_u64()?).ok()?;
    Some(Limits { max_message, calls_per_sec, ..Limits::default() })
}

/// A token bucket: `take` waits for a token (it never refuses).
pub(crate) struct Pace {
    per_sec: f64,
    tokens: f64,
    last: tokio::time::Instant,
}

impl Pace {
    pub(crate) fn new(per_sec: u32) -> Self {
        let per_sec = f64::from(per_sec.max(1));
        Self { per_sec, tokens: per_sec * 2.0, last: tokio::time::Instant::now() }
    }

    pub(crate) async fn take(&mut self) {
        self.take_n(1.0).await;
    }

    /// Take `n` tokens, waiting as long as they take to come (more than a
    /// burst holds too: a big message waits its share).
    pub(crate) async fn take_n(&mut self, n: f64) {
        let now = tokio::time::Instant::now();
        self.tokens =
            (self.tokens + now.duration_since(self.last).as_secs_f64() * self.per_sec).min(self.per_sec * 2.0);
        self.last = now;
        if self.tokens < n {
            let wait = Duration::from_secs_f64((n - self.tokens) / self.per_sec);
            tokio::time::sleep(wait).await;
            self.tokens = n;
            self.last = tokio::time::Instant::now();
        }
        self.tokens -= n;
    }
}

/// The live session of `token`, or `None` (also when storage fails: closed).
pub(crate) fn live(a: &crate::auth::Auth, token: &str) -> Option<crate::auth::Session> {
    a.session(token).inspect_err(|e| eprintln!("WARN  [aio] sync: {e}")).ok().flatten()
}

/// A link's first message, its hello (`None`: none came in time).
pub(crate) async fn hello(w: &mut Sock, pulse: &mut Pulse, limits: &Limits, bytes: &mut Pace) -> Option<Value> {
    let (m, n) = tokio::time::timeout(Duration::from_secs(15), next_ax(w, pulse, limits.max_message)).await.ok()??;
    bytes.take_n(n).await;
    Some(m)
}

/// What a link needs of its cell: [`session`]'s body is made once for
/// every cell, on this (a copy per cell type was ~50 KB of each binary).
pub(crate) trait Linked: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u32;
    fn is_async(&self, method: &str) -> bool;
    fn quarantined(&self) -> Option<String>;
    fn closing(&self) -> bool;
    fn events(&self) -> tokio::sync::broadcast::Receiver<(u64, crate::Event)>;
    fn tells(&self) -> tokio::sync::broadcast::Receiver<crate::tell::Tell>;
    /// The event it is at, and what `viewer` sees of it then.
    fn shown(&self, viewer: &crate::Caller) -> (u64, Arc<Value>);
    /// Itself, calling as `by`.
    fn by(&self, by: By) -> Arc<dyn Linked>;
    /// [`Gate::ask`] on it.
    #[allow(clippy::too_many_arguments)]
    fn ask(
        &self,
        gate: &Gate,
        viewer: &By,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
        parts: Option<crate::answer::Pieces>,
    ) -> Result<(Option<Value>, crate::Answer)>;
    /// Time travel as `by` ([`Handle::travel`]).
    fn travel(&self, by: &By, ask: Option<crate::TimeAsk>) -> Result<crate::Timeline>;
    /// How long events `seqs` took, those that ran in this run.
    fn took(&self, seqs: &[u64]) -> Vec<(u64, Duration)>;
    /// Whether it is enabled (not tripped), and its effects running or queued.
    fn load(&self) -> (bool, usize);
    /// [`operate`]'s asks that read or write the store.
    fn operate_store(&self, by: &By, ask: &Value) -> std::result::Result<Value, String>;
}

impl Linked for Raw {
    fn id(&self) -> &'static str {
        self.kind().id
    }

    fn version(&self) -> u32 {
        self.kind().version
    }

    fn is_async(&self, method: &str) -> bool {
        (self.kind().async_mode)(method).is_some()
    }

    fn quarantined(&self) -> Option<String> {
        self.store(|s| s.quarantined().map(String::from))
    }

    fn closing(&self) -> bool {
        Raw::closing(self)
    }

    fn events(&self) -> tokio::sync::broadcast::Receiver<(u64, crate::Event)> {
        Raw::events(self)
    }

    fn tells(&self) -> tokio::sync::broadcast::Receiver<crate::tell::Tell> {
        Raw::tells(self)
    }

    fn shown(&self, viewer: &crate::Caller) -> (u64, Arc<Value>) {
        self.viewed(viewer)
    }

    fn by(&self, by: By) -> Arc<dyn Linked> {
        Arc::new(Raw::by(self, by))
    }

    fn ask(
        &self,
        gate: &Gate,
        viewer: &By,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
        parts: Option<crate::answer::Pieces>,
    ) -> Result<(Option<Value>, crate::Answer)> {
        gate.ask(self, viewer, from, method, args, op, parts)
    }

    fn travel(&self, by: &By, ask: Option<crate::TimeAsk>) -> Result<crate::Timeline> {
        Raw::by(self, by.clone()).travel(ask)
    }

    fn took(&self, seqs: &[u64]) -> Vec<(u64, Duration)> {
        self.store(|s| seqs.iter().filter_map(|q| Some((*q, s.took(*q)?))).collect())
    }

    fn load(&self) -> (bool, usize) {
        (self.enabled(), self.pending(None))
    }

    fn operate_store(&self, by: &By, ask: &Value) -> std::result::Result<Value, String> {
        match ask["t"].as_str() {
            Some("fields") => Ok(fields(self.kind())),
            Some("load") => {
                self.store(|s| s.load(by, ask["state"].clone())).map_err(|e| e.why)?;
                Ok(self.snapshot().0.into())
            }
            Some("flush") => self.store(|s| s.flush()).map(|_| json!(self.snapshot().0)).map_err(|e| e.why),
            Some("drop") => {
                let cell = ask["cell"].as_str().unwrap_or_default();
                self.store(|s| s.drop_cell(cell)).map(Value::Bool).map_err(|e| e.0)
            }
            Some("peer") => Ok(peer(&*self.state(), ask)),
            Some("at") => {
                let at = ask["to"].as_u64().unwrap_or_default();
                let st = self.store(|s| s.state_at(at)).map_err(|e| e.0)?;
                st.to_json().map_err(|e| e.to_string())
            }
            _ => self
                .store(|s| s.shape())
                .map(|shape| json!({ "v": self.kind().version, "shape": shape }))
                .map_err(|e| e.0),
        }
    }
}

/// [`session_of`] on `h`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn session(
    h: Raw,
    w: Sock,
    limits: Limits,
    from: String,
    gate: Gate,
    signed: Option<By>,
    calls: Calls,
    hooks: Hooks,
    said: Option<Value>,
) -> std::result::Result<(), String> {
    session_of(Arc::new(h), w, limits, from, gate, signed, calls, hooks, said).await
}

/// A link's session, untyped. Boxed here, so its body is made once, in
/// this crate, not again in each crate that serves a cell.
#[allow(clippy::too_many_arguments)]
fn session_of(
    h: Arc<dyn Linked>,
    w: Sock,
    limits: Limits,
    from: String,
    gate: Gate,
    signed: Option<By>,
    calls: Calls,
    hooks: Hooks,
    said: Option<Value>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<(), String>> + Send>> {
    Box::pin(linked(h, w, limits, from, gate, signed, calls, hooks, said))
}

/// One aio-rs client, until it leaves. A tool (`Live`) says `tool: true`: it
/// keeps no copy, so another cell version is fine; on the door it may
/// also ask for the open links. `gate`: what it may call. `signed`: the user
/// its session proved; none: the user its hello names (a shared key proves
/// no one in particular), or for a peer app the caller `hooks` make of it.
/// `said`: its hello, when the server read it to find the cell.
#[allow(clippy::too_many_arguments)]
async fn linked(
    h: Arc<dyn Linked>,
    mut w: Sock,
    limits: Limits,
    from: String,
    gate: Gate,
    signed: Option<By>,
    #[cfg_attr(not(server), allow(unused_mut, unused_variables))] mut calls: Calls,
    hooks: Hooks,
    said: Option<Value>,
) -> std::result::Result<(), String> {
    let (id, version) = (h.id(), h.version());
    let mut pulse = Pulse::new();
    let mut pace = Pace::new(limits.calls_per_sec);
    let mut bytes = Pace::new(limits.bytes_per_sec);
    let hello = match said {
        Some(v) => v,
        None => hello(&mut w, &mut pulse, &limits, &mut bytes).await.ok_or("no hello")?,
    };
    if hello["t"] != "hello" || hello["cell"] != id {
        _ = send_ax(&mut w, &json!({ "t": "refused", "why": format!("this server has cell {id}") })).await;
        return Err("refused a client: wrong cell".into());
    }
    let tool = hello["tool"] == true;
    // A JavaScript copy checks its patches by the digest it can make.
    let js = hello["digest"] == "js";
    // A quarantined cell serves no client its last snapshot as if it were
    // current (aio's): the client keeps trying, and a fixed build answers.
    if !tool && let Some(why) = h.quarantined() {
        return Err(format!("{id} is quarantined ({why}): no client is served until a fixed build starts"));
    }
    // Another app on the door ([`crate::peer`]) is a client there: what the
    // key lets in (`#[client]` methods, `visible`), never the operator's.
    let peer = matches!(gate, Gate::Door | Gate::Local) && hello["peer"] == true;
    let mut gate = if peer { Gate::Key } else { gate };
    let mut said = hello["user"].as_str().map(|u| By::User(u.into()));
    // A peer says its app id; the app's hook says who that is here.
    if let (true, Some(f)) = (peer, &hooks.peers) {
        let c = resolve(f, hello["user"].as_str().unwrap_or_default());
        gate = match c.as_ref().and_then(|c| c.role.clone()) {
            Some(role) => Gate::Known(Known::fixed(role)),
            None => Gate::Key,
        };
        said = Some(c.as_ref().map_or_else(|| By::User("peer".into()), |c| c.by.clone()));
        #[cfg(server)]
        {
            calls.known = c;
        }
    }
    let door = matches!(gate, Gate::Door);
    let req = request_of(&calls);
    // This user's tool on either build's door (never the network, never a peer app).
    let local = door || matches!(gate, Gate::Local);
    // A tool on a debug build's door may call as the app's own server code
    // (`ax call --as-server`, aio's `dispatch?as=server`): `By::System`, so
    // a `before_call` that refuses users lets it in. Said in the log.
    let as_server = hello["server"] == true;
    if as_server && !(door && tool) {
        let why = "calling as the server needs a debug build's door (ax dev's or a debug build)";
        _ = send_ax(&mut w, &json!({ "t": "refused", "why": why })).await;
        return Err(format!("refused a client: {why}"));
    }
    if as_server {
        said = Some(By::System);
        eprintln!("INFO  [aio] door: a tool of {} calls {} as the server", hello["user"].as_str().unwrap_or("?"), id);
    }
    let not_here = match gate {
        Gate::Local => "a release build's door serves a client's rights: the operator's tools need a debug build",
        _ => "only on the app's local door",
    };
    // Copies replay events with their own code: both sides must run the same
    // version of the cell, or the copy would drift.
    if !tool && hello["v"] != version {
        let why = format!(
            "this server runs {} v{}, the app has v{} — update {}",
            id,
            version,
            hello["v"],
            if hello["v"].as_u64() < Some(version.into()) { "the app" } else { "the server" }
        );
        _ = send_ax(&mut w, &json!({ "t": "refused", "why": why, "skew": true })).await;
        return Err(format!("refused a client: {why}"));
    }
    let viewer = match signed {
        // A client that predicts as someone else would make other ids: refused.
        Some(by) if said.as_ref().is_some_and(|s| *s != by) => {
            let By::User(me) = &by else { unreachable!("a session is a user") };
            let why = format!("this session is signed in as {me}");
            _ = send_ax(&mut w, &json!({ "t": "refused", "why": why })).await;
            return Err(format!("refused a client: {why}"));
        }
        Some(by) => by,
        None => said.unwrap_or_else(|| By::User("peer".into())),
    };
    let user = match &viewer {
        By::User(u) => u.clone(),
        _ => "peer".into(),
    };
    let wire = if tool { "tool" } else { "aio-rs" };
    // What a client is sent counts for `ax cost`; a tool's look doesn't.
    // A tool (`ax call`, the local door) is no client link.
    let _heard = Heard::new(hooks.on_link.filter(|_| !tool), &user, &from);
    let who = format!("{user} from {from}");
    let listed = Listed::new(Client::new(id, user, wire, from));
    let meter = (!tool).then_some((id, listed.0));
    pulse.link = (!tool).then(|| (listed.0, who.clone()));
    // What it sees goes by its role too, read again on every account change
    // (heard before the read: no change between them is missed).
    let mut accounts = gate.changes();
    let role = |g: &Gate| {
        let g = g.clone();
        tokio::task::spawn_blocking(move || g.role())
    };
    let mut seer = crate::Caller { by: viewer.clone(), role: role(&gate).await.map_err(|e| e.to_string())? };
    // Subscribe before the snapshot: nothing between them is lost.
    let mut events = h.events();
    let mut tells = h.tells();
    let paths = match crate::filter::paths_of(&hello["paths"]) {
        Ok(p) => p,
        Err(why) => {
            _ = send_ax(&mut w, &json!({ "t": "refused", "why": why })).await;
            return Err(format!("refused a client: {why}"));
        }
    };
    let mut view = View::at(&*h, &seer, paths);
    let mut first = view.full();
    first["limits"] = limits_wire(&limits);
    // What a copy may say past the first protocol (an older server ends a link on what it doesn't know).
    first["can"] = json!(["paths", "seen"]);
    first["v"] = version.into();
    // Who the copy calls as: a page learns it here (its session's user).
    first["user"] = match &viewer {
        By::User(u) => u.as_str(),
        _ => "peer",
    }
    .into();
    // Which build this is (aio's hello: `ver`, `app`), for the copy's `Remote::hello`.
    first["aio"] = crate::VERSION.into();
    if let Some(a) = crate::report::about() {
        first["app"] = json!({ "id": a.id, "version": a.version });
    }
    let mut pushes = crate::budgets::Pushes::default();
    let mut paced = Paced::new(limits.sync_interval);
    pushes.push(&first, crate::store::now_ms());
    send_view(&mut w, meter, &first).await?;
    let h = h.by(viewer.clone());
    // Server fns run beside the link; dropped with it, they are cancelled.
    let mut running = tokio::task::JoinSet::<Value>::new();
    let mut relayed = (0, 0);
    // Their parts, in order; a call's parts all go before its answer.
    #[cfg_attr(not(server), allow(unused_variables))]
    let (parts_tx, mut parts) = tokio::sync::mpsc::channel::<Value>(crate::answer::PARTS_WAITING);
    // What they say while running: a person is deciding (`deciding::start`).
    #[cfg_attr(not(server), allow(unused_variables))]
    let (held_tx, mut held) = tokio::sync::mpsc::unbounded_channel::<Value>();
    // Async methods' ends (`end {op, ok | err}`), each after its last change.
    let (ends_tx, mut ends) = tokio::sync::mpsc::unbounded_channel::<Value>();
    loop {
        tokio::select! {
            Some(Ok(answer)) = running.join_next(), if !running.is_empty() => {
                while let Ok(p) = parts.try_recv() {
                    send_ax(&mut w, &p).await?;
                }
                send_ax(&mut w, &answer).await?;
            }
            Some(p) = parts.recv() => send_ax(&mut w, &p).await?,
            Some(m) = held.recv() => send_ax(&mut w, &m).await?,
            Some(end) = ends.recv() => {
                // A streamed call's pieces all go before its end.
                while let Ok(p) = parts.try_recv() {
                    send_ax(&mut w, &p).await?;
                }
                while events.try_recv().is_ok() {}
                if let Some(p) = view.advance(&*h, &seer, limits.full_state_percent, js) {
                    pushes.push(&p, crate::store::now_ms());
                    send_view(&mut w, meter, &p).await?;
                }
                send_ax(&mut w, &end).await?;
            }
            Ok(t) = tells.recv(), if !tool => send_ax(&mut w, &json!({ "t": "tell", "d": t })).await?,
            more = changed(&mut accounts) => {
                if !more {
                    accounts = None;
                }
                let now = role(&gate).await.map_err(|e| e.to_string())?;
                // A new role sees another view: sent whole.
                if now != seer.role {
                    seer.role = now;
                    view = View::at(&*h, &seer, view.paths.clone());
                    send_view(&mut w, meter, &view.full()).await?;
                }
            }
            () = paced.due() => {
                paced.sent();
                if let Some(p) = view.advance(&*h, &seer, limits.full_state_percent, js) {
                    pushes.push(&p, crate::store::now_ms());
                    send_view(&mut w, meter, &p).await?;
                }
            }
            ev = events.recv() => match ev {
                Err(RecvError::Closed) => return Ok(()),
                // Held for the window, or now; a slow client just gets the newest view.
                ev => {
                    if let Err(RecvError::Lagged(n)) = &ev
                        && let Some(c) = lock(clients()).get_mut(&listed.0)
                    {
                        c.behind += *n;
                    }
                    if paced.now(urgent(&ev)) {
                        paced.sent();
                        if let Some(p) = view.advance(&*h, &seer, limits.full_state_percent, js) {
                            pushes.push(&p, crate::store::now_ms());
                            send_view(&mut w, meter, &p).await?;
                        }
                    }
                }
            },
            msg = next_ax(&mut w, &mut pulse, limits.max_message) => {
                let Some((msg, n)) = msg else { return Ok(()) };
                // A fast caller is read more slowly (TCP holds the rest): nothing dropped.
                bytes.take_n(n).await;
                if msg["t"] == "call" || msg["t"] == "sfn" {
                    pace.take().await;
                }
                match msg["t"].as_str() {
                    #[cfg(server)]
                    Some("sfn") => {
                        let (id, name) = (msg["id"].clone(), msg["name"].as_str().unwrap_or_default().to_string());
                        let chunks = match msg["stream"] == true {
                            true => crate::fns::Chunks::to(parts_tx.clone(), id.clone()),
                            false => crate::fns::Chunks::default(),
                        };
                        let (held, i) = (held_tx.clone(), id.clone());
                        let tell = move |hold| _ = held.send(json!({ "t": "sfnh", "id": i, "hold": hold }));
                        calls.start(&mut running, name, msg["args"].clone(), chunks, tell, move |r| match r {
                            Ok(v) => json!({ "t": "sfnr", "id": id, "ok": v }),
                            Err(f) => json!({ "t": "sfnr", "id": id, "err": f.why, "code": f.code }),
                        });
                    }
                    #[cfg(not(server))]
                    Some("sfn") => {
                        let why = format!("server fn {} is not served by this app", msg["name"]);
                        send_ax(&mut w, &json!({ "t": "sfnr", "id": msg["id"], "err": why, "code": null })).await?;
                    }
                    // Closing: drop the link without an answer, so the client
                    // keeps the call and re-sends it to the next run.
                    Some("call") if h.closing() => return Ok(()),
                    Some("call") => {
                        let (hh, g, by, req) = (h.clone(), gate.clone(), viewer.clone(), req.clone());
                        let (method, args) = (msg["method"].as_str().unwrap_or_default().to_string(), msg["args"].clone());
                        let op = msg["op"].as_str().map(String::from);
                        let is_async = h.is_async(&method);
                        // Its pieces (`cx.part`) go to this caller, when it streams the call.
                        let parts = (is_async && msg["stream"] == true)
                            .then(|| crate::answer::Pieces { tx: parts_tx.clone(), op: msg["op"].clone() });
                        let key = op.as_deref().filter(|_| !is_async).map(|op| format!("{}\0{by:?}\0{op}", h.id()));
                        let made = key.clone();
                        let r = tokio::task::spawn_blocking(move || {
                            let r = hh.ask(&g, &by, req.as_ref(), &method, args, op.as_deref(), parts);
                            if let (Some(k), Ok((Some(v), _))) = (made, &r) {
                                answered::keep(k, v);
                            }
                            r
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                        // Sent before (a link that dropped, a twin tab's): the answer it got.
                        let r = match (r, key) {
                            (Ok((None, a)), Some(k)) => Ok((answered::of(&k).await, a)),
                            (r, _) => r,
                        };
                        // An async method's end goes after its reply, once it comes.
                        let r = match r {
                            Ok((v, answer)) => {
                                if is_async {
                                    let (tx, op) = (ends_tx.clone(), msg["op"].clone());
                                    tokio::spawn(crate::task(async move {
                                        let end = match answer.await {
                                            Ok(v) => json!({ "t": "end", "op": op, "ok": v }),
                                            Err(e) => json!({ "t": "end", "op": op, "err": e.why, "code": e.code }),
                                        };
                                        _ = tx.send(end);
                                    }));
                                }
                                Ok(v)
                            }
                            Err(e) => Err(e),
                        };
                        // Its change first, then the reply; named, so its copy
                        // knows this change is its own (no conflict with itself).
                        while events.try_recv().is_ok() {}
                        if let Some(mut p) = view.advance(&*h, &seer, limits.full_state_percent, js) {
                            if msg["op"].is_string() {
                                p["op"] = msg["op"].clone();
                            }
                            pushes.push(&p, crate::store::now_ms());
                            send_view(&mut w, meter, &p).await?;
                        }
                        let mut reply = match &r {
                            Ok(v) => json!({ "t": "reply", "op": msg["op"], "ok": v.as_ref().unwrap_or(&Value::Null) }),
                            Err(e) => json!({ "t": "reply", "op": msg["op"], "err": e.why, "code": e.code }),
                        };
                        if !is_async && matches!(r, Ok(None)) {
                            // Re-sent: it ran before, and its answer is kept no more.
                            reply["again"] = true.into();
                        }
                        if is_async && reply.get("ok").is_some() {
                            // Its answer is the `end` that follows.
                            reply["async"] = true.into();
                        }
                        send_ax(&mut w, &reply).await?;
                    }
                    // How far its screen lags (aio's `vitals-ping {ms}`): it paces this link.
                    Some("seen") => paced.stale.said(msg["ms"].as_u64().unwrap_or(0), &who),
                    // What is degraded on the client's side, for this app's health (aio's `cdiag`).
                    Some("diag") => crate::health::client_says(listed.0, &who, &msg["down"]),
                    // What the client's own bus heard, onto this one (aio's diagnostic bus).
                    Some("heard") => crate::report::relay(&who, &msg, &mut relayed),
                    Some("resync") => {
                        view = View::at(&*h, &seer, view.paths.clone());
                        send_view(&mut w, meter, &view.full()).await?;
                    }
                    // Other parts of the cell: the view of them, whole. A
                    // refused list leaves the link on what it had, and says so.
                    Some("paths") => match crate::filter::paths_of(&msg["paths"]) {
                        Ok(p) => {
                            view = View::at(&*h, &seer, p);
                            send_view(&mut w, meter, &view.full()).await?;
                        }
                        Err(why) => send_ax(&mut w, &json!({ "t": "paths", "err": why })).await?,
                    },
                    // Time travel (aio's `tt-cmd`), the app's own tools only.
                    Some("travel") => {
                        let reply = if door {
                            let (hh, by) = (h.clone(), viewer.clone());
                            tokio::task::spawn_blocking(move || travel(&*hh, &by, &msg)).await.map_err(|e| e.to_string())?
                        } else {
                            json!({ "t": "travel", "err": not_here })
                        };
                        send_ax(&mut w, &reply).await?;
                    }
                    // `ax report <app> --new` (aio's `am report`): a report filed now, by this user's tool.
                    Some("report") => {
                        let reply = match local {
                            true => {
                                let (title, body) = (msg["title"].as_str().unwrap_or("filed by ax report").to_string(), msg["body"].as_str().unwrap_or_default().to_string());
                                let made = tokio::task::spawn_blocking(move || crate::report::file(&title, &body)).await.map_err(|e| e.to_string())?;
                                match made {
                                    Ok(p) => json!({ "t": "report", "ok": p.display().to_string() }),
                                    Err(e) => json!({ "t": "report", "err": e.to_string() }),
                                }
                            }
                            false => json!({ "t": "report", "err": "only on the app's local door" }),
                        };
                        send_ax(&mut w, &reply).await?;
                    }
                    // Who else is linked is the operator's to know: this user's tools only.
                    Some("clients") => {
                        let reply = if door {
                            json!({ "t": "clients", "list": listing(id) })
                        } else {
                            json!({ "t": "clients", "err": not_here })
                        };
                        send_ax(&mut w, &reply).await?;
                    }
                    // A loaded snapshot, the saved shape, diffs, cost, timings, fields, writes: the operator's tools only.
                    // What it may call is any caller's to ask, of itself (aio's `am peer <url>`).
                    Some(t @ ("load" | "shape" | "at" | "cost" | "took" | "fields" | "flush" | "drop")) if !door => {
                        send_ax(&mut w, &json!({ "t": t, "err": not_here })).await?;
                    }
                    Some(t @ ("load" | "shape" | "at" | "cost" | "took" | "peer" | "fields" | "flush" | "drop")) => {
                        let ask = match door {
                            true => msg.clone(),
                            false => {
                                let me = if let By::User(u) = &seer.by { u.as_str() } else { "peer" };
                                json!({ "t": "peer", "user": me, "role": seer.role })
                            }
                        };
                        let (hh, by) = (h.clone(), viewer.clone());
                        let r = tokio::task::spawn_blocking(move || operate(&*hh, &by, &ask))
                            .await
                            .map_err(|e| e.to_string())?;
                        while events.try_recv().is_ok() {}
                        if let Some(p) = view.advance(&*h, &seer, limits.full_state_percent, js) {
                            pushes.push(&p, crate::store::now_ms());
                            send_view(&mut w, meter, &p).await?;
                        }
                        let reply = match r {
                            Ok(v) => json!({ "t": t, "ok": v }),
                            Err(e) => json!({ "t": t, "err": e }),
                        };
                        send_ax(&mut w, &reply).await?;
                    }
                    _ => return Err(format!("unknown message {msg}")),
                }
            }
        }
    }
}

/// What a network caller (`ask`'s `user`, with its `role`) may call of `st`
/// (aio's `peer().describe()`): each method, its signature, and the answer of
/// its `#[client]` rule, asked with no arguments: one that reads them says
/// it depends on them (pure).
pub(crate) fn peer(st: &dyn crate::kind::AnyCell, ask: &Value) -> Value {
    let k = st.kind();
    let who = crate::Caller {
        by: By::User(ask["user"].as_str().unwrap_or("peer").into()),
        role: ask["role"].as_str().map(String::from),
    };
    let methods: Vec<Value> = k
        .methods
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let may = match st.allow(&who, m, &Value::Null) {
                Ok(()) => "yes".to_string(),
                Err(e) if e.code == Some(crate::Code::AccessDenied) => format!("no: {}", e.why),
                Err(_) => "by its arguments (its allow rule reads them)".into(),
            };
            json!({ "method": m, "sig": k.signatures.get(i), "client": k.client.contains(m), "may": may })
        })
        .collect();
    json!({ "cell": k.id, "v": k.version, "methods": methods })
}

/// `ax events --json`'s live readings of `h` (an operator's `took`): the
/// time each of events `seqs` took, when it ran in this run (`ms`, by seq),
/// and the cell's refused calls of late (`refused`: `{at, call, ms,
/// refused}`, never their arguments).
fn took(h: &dyn Linked, ask: &Value) -> Value {
    let seqs: Vec<u64> = ask["seqs"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    let ms = crate::object(h.took(&seqs).into_iter().map(|(q, d)| (q.to_string(), (d.as_secs_f64() * 1000.0).into())));
    let mine = format!("{}.", h.id());
    let refused: Vec<Value> = crate::report::timeline()
        .into_iter()
        .filter(|e| e["refused"].is_string() && e["call"].as_str().is_some_and(|c| c.starts_with(&mine)))
        .collect();
    json!({ "ms": ms, "refused": refused })
}

/// What a cell saves and sends, field by field (aio's trojan `fields`): saved
/// at all (`persist`), its `#[transient]` fields (kept, never saved) and its
/// `#[server]` ones (saved, never sent to a client) (pure).
pub(crate) fn fields(k: &crate::kind::Kind) -> Value {
    json!({ "persist": k.persist, "transient": k.transient, "server": k.server })
}

/// A local door's operator message `ask` on `h`, by `by`: `load` a state,
/// the `shape` this version saves, the state right after an event (`at`, for diffs) or
/// what the cell has sent its clients (`cost`, with whether it is `enabled`
/// and its effect backlog: `effects` running or queued), how long events of this
/// run took and its refused calls (`took`), what a caller may call
/// (`peer`), which fields are saved and which are sent (`fields`), write
/// what is held now (`flush`), `drop` a stored cell nothing declares.
/// The answer, or why not.
fn operate(h: &dyn Linked, by: &By, ask: &Value) -> std::result::Result<Value, String> {
    match ask["t"].as_str() {
        Some("cost") => {
            let mut c = crate::cost::report(h.id(), ask["window"].as_i64());
            let (enabled, effects) = h.load();
            (c["enabled"], c["effects"]) = (enabled.into(), effects.into());
            Ok(c)
        }
        Some("took") => Ok(took(h, ask)),
        // `ax persist --drop`: a stored cell no cell of this app declares.
        Some("drop") => {
            let cell = ask["cell"].as_str().ok_or("drop: `cell` names the stored cell")?;
            if crate::report::own(cell) {
                return Err(format!("{cell} is a cell of this app: only a cell no build declares is dropped"));
            }
            h.operate_store(by, ask)
        }
        Some("at") if !ask["to"].is_u64() => Err("at: `to` names an event (a number)".into()),
        // `load`, `fields`, `peer`, `at`, the `shape`; `flush` (`ax persist`): what is held written now.
        _ => h.operate_store(by, ask),
    }
}

/// The last plain calls' answers, by cell, caller and call id: a call sent
/// again (its link dropped, or a twin tab sent it first) gets its answer,
/// not only that it ran. In memory, bounded; past it, the caller is told
/// its answer is gone.
mod answered {
    use serde_json::Value;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    static LAST: Mutex<VecDeque<(String, Value)>> = Mutex::new(VecDeque::new());
    const MAX: usize = 512;
    /// A larger answer isn't kept.
    const BYTES: usize = 4096;

    pub(super) fn keep(key: String, v: &Value) {
        if v.to_string().len() > BYTES {
            return;
        }
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        last.push_back((key, v.clone()));
        if last.len() > MAX {
            last.pop_front();
        }
    }

    fn get(key: &str) -> Option<Value> {
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        last.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    /// Looked for twice: the first call may have committed just now, its
    /// answer about to be kept.
    pub(super) async fn of(key: &str) -> Option<Value> {
        if let Some(v) = get(key) {
            return Some(v);
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        get(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[crate::cell(shared)]
    pub struct Fz {
        pub n: i64,
        pub list: Vec<String>,
        pub map: std::collections::BTreeMap<String, Vec<u32>>,
        pub text: String,
        pub opt: Option<String>,
    }

    #[crate::methods]
    impl Fz {
        pub fn push(&mut self, s: String) {
            self.list.push(s);
        }
        pub fn insert(&mut self, at: usize, s: String) {
            let at = at % (self.list.len() + 1);
            self.list.insert(at, s);
        }
        pub fn remove(&mut self, at: usize) {
            if !self.list.is_empty() {
                let at = at % self.list.len();
                self.list.remove(at);
            }
        }
        pub fn set_at(&mut self, at: usize, s: String) {
            if !self.list.is_empty() {
                let at = at % self.list.len();
                self.list[at] = s;
            }
        }
        pub fn keep(&mut self, every: usize) {
            let every = every.max(2);
            let mut i = 0;
            self.list.retain(|_| {
                i += 1;
                i % every != 0
            });
        }
        pub fn put(&mut self, k: String, v: Vec<u32>) {
            self.map.insert(k, v);
        }
        pub fn grow(&mut self, k: String, x: u32) {
            self.map.entry(k).or_default().push(x);
        }
        pub fn del(&mut self, k: String) {
            self.map.remove(&k);
        }
        pub fn append(&mut self, t: String) {
            self.text.push_str(&t);
        }
        pub fn retext(&mut self, t: String) {
            self.text = t;
        }
        pub fn bump(&mut self, d: i64) {
            self.n += d;
        }
        pub fn set_opt(&mut self, o: Option<String>) {
            self.opt = o;
        }
    }

    /// Random calls, each link's messages applied to its copy: the copy is
    /// always the view a fresh link would get, for a whole view and a
    /// subscribed part, whatever share of the view makes a patch whole, and
    /// with or without a digest on the patch.
    #[test]
    fn a_patched_copy_is_always_the_view_after_random_calls() {
        for seed in 1..=12u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut rand = move |n: u64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % n.max(1)) as usize
            };
            let h = crate::Handle::<Fz>::memory();
            let viewer = crate::Caller::default();
            let parts: [Arc<[String]>; 2] = [Arc::from([]), Arc::from(["map".to_string(), "n".to_string()])];
            let mut links: Vec<(View, Value, u32)> = [0, 50, 100]
                .into_iter()
                .flat_map(|p| parts.iter().map(move |paths| (p, paths.clone())))
                .map(|(p, paths)| {
                    let v = View::at(&h.raw, &viewer, paths);
                    let copy = (*v.shown).clone();
                    (v, copy, p)
                })
                .collect();
            for step in 0..400 {
                let word = |r: usize| format!("w{r}{}", "x".repeat(r % 3 * 150));
                let r = rand(1000);
                let _ = match rand(12) {
                    0 => h.push(word(r)),
                    1 => h.insert(r, word(r)),
                    2 => h.remove(r),
                    3 => h.set_at(r, word(r)),
                    4 => h.keep(r % 5),
                    5 => h.put(format!("k{}", r % 7), (0..(r % 6) as u32).collect()),
                    6 => h.grow(format!("k{}", r % 7), r as u32),
                    7 => h.del(format!("k{}", r % 7)),
                    8 => h.append(word(r)),
                    9 => h.retext(word(r)),
                    10 => h.bump(r as i64 - 500),
                    11 if r % 20 == 0 => {
                        // A state loaded whole: no view made of the last one is reused.
                        h.store(|s| s.load(&crate::By::System, serde_json::json!({ "n": r, "text": word(r) })))
                            .map(|_| ())
                    }
                    _ => h.set_opt((r % 2 == 0).then(|| word(r))),
                };
                for (v, copy, percent) in &mut links {
                    // Now and then a link's digest is due as for a big view.
                    if rand(4) == 0 {
                        v.digested = None;
                    }
                    match v.advance(&h.raw, &viewer, *percent, true) {
                        None => {}
                        Some(m) if m["t"] == "state" => *copy = m["state"].clone(),
                        Some(m) => {
                            let ops: Vec<patch::Op> = serde_json::from_value(m["ops"].clone()).unwrap();
                            patch::apply(copy, &ops).unwrap();
                            if let Some(d) = m["digest"].as_str() {
                                assert_eq!(d, patch::digest(copy), "seed {seed} step {step}");
                                assert_eq!(m["jsdigest"].as_str(), Some(patch::js_digest(copy).as_str()));
                            }
                        }
                    }
                    // Made here from the state, as no link makes it.
                    let all = crate::kind::shown(&*h.raw.snapshot().1, &viewer);
                    let fresh = if v.paths.is_empty() { all } else { crate::filter::pick(&all, &v.paths) };
                    assert_eq!(*copy, fresh, "seed {seed} step {step} paths {:?} percent {percent}", v.paths);
                }
            }
        }
    }

    #[test]
    fn a_lagging_screen_steps_the_pace_as_aio_does() {
        let mut s = Stale::default();
        assert_eq!((s.heard(50), s.times), (None, 1), "keeps up");
        assert_eq!(s.heard(150), Some((1, 2)));
        assert_eq!(s.heard(400), Some((2, 4)));
        assert_eq!(s.heard(150), Some((4, 2)), "a lag past 100 ms sets 2, as aio's");
        assert_eq!(s.heard(400), Some((2, 4)));
        // Three low reports in a row step back one; a high one restarts the count.
        assert_eq!((s.heard(10), s.heard(10)), (None, None));
        assert_eq!(s.heard(10), Some((4, 2)));
        assert_eq!((s.heard(10), s.heard(500)), (None, Some((2, 4))));
        assert_eq!((s.heard(0), s.heard(0), s.heard(0)), (None, None, Some((4, 2))));
        assert_eq!((s.heard(0), s.heard(0), s.heard(0)), (None, None, Some((2, 1))));
        assert_eq!(s.heard(0), None, "never below 1");
    }

    #[tokio::test(start_paused = true)]
    async fn a_lagging_screen_is_sent_its_changes_further_apart_even_a_persons() {
        let mut p = Paced::new(Duration::from_millis(50));
        assert!(p.now(false), "the first at once");
        p.sent();
        assert!(!p.now(false) && p.now(true), "within the window: held, a person's at once");
        p.stale.heard(400);
        p.sent();
        tokio::time::advance(Duration::from_millis(60)).await;
        assert!(!p.now(true), "4x: even a person's waits");
        tokio::time::advance(Duration::from_millis(150)).await;
        assert!(p.now(false), "200 ms on");
        // A server that paces nothing still eases off a lagging screen.
        let mut p = Paced::new(Duration::ZERO);
        p.stale.heard(150);
        p.sent();
        assert!(!p.now(false));
        tokio::time::advance(Duration::from_millis(100)).await;
        assert!(p.now(false));
    }

    #[test]
    fn the_view_is_weighed_only_when_a_patch_may_be_its_share() {
        let op = |n: usize| vec![patch::Op::Set { path: vec![], value: json!("x".repeat(n)) }];
        let never = || -> usize { panic!("measured") };
        let mut size = 0;
        assert!(whole(&op(1), 0, &mut size, never), "0: always the view");
        assert!(!whole(&op(10), 50, &mut size, never), "a small patch is a patch, unmeasured");
        assert!(whole(&op(600), 50, &mut size, || 1000) && size == 1000, "over half of 1000");
        assert!(!whole(&op(300), 50, &mut size, || 1000), "under half: measured, a patch");
        size = 100_000;
        assert!(!whole(&op(1000), 50, &mut size, never), "far under its share of the last size");
        assert!(whole(&op(40_000), 50, &mut size, || 50_000), "the view shrank: measured again");
        assert_eq!(size, 50_000);
    }
}
