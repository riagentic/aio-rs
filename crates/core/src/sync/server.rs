//! The server side of sync (feature `server`): `/ws` and the local doors
//! served, and a copy's links over the network (a WebSocket, or polled).
use super::*;
use crate::Handle;
use crate::handle::Raw;
#[cfg(feature = "compat")]
use crate::link::{Client, Heard, Listed};
use crate::link::{Gate, MAX_MESSAGE, Sock, clients, live, session};
use axum::extract::ws::{Message as AxMsg, WebSocket, WebSocketUpgrade};
use tokio::net::TcpListener;
pub(crate) use tokio_tungstenite::tungstenite::Message as TMsg;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// The header an aio-rs client sends; without it the server speaks aio's protocol
/// (feature `compat`) or refuses.
const WIRE_HEADER: &str = "x-aio-wire";

/// aio-rs's JS client (`crates/aio/client`), served at `/__aio/client.js`.
const CLIENT_JS: &str = include_str!("../../client/index.js");

/// A network link as its WebSocket's messages (a socket, or polled).
pub(crate) type Ws = Box<dyn WsDuplex>;

pub(crate) trait WsDuplex:
    futures_util::Stream<Item = std::result::Result<TMsg, WsError>>
    + futures_util::Sink<TMsg, Error = WsError>
    + Send
    + Unpin
{
}
impl<D> WsDuplex for D where
    D: futures_util::Stream<Item = std::result::Result<TMsg, WsError>>
        + futures_util::Sink<TMsg, Error = WsError>
        + Send
        + Unpin
{
}

pub(crate) type WsError = tokio_tungstenite::tungstenite::Error;

/// Key guessing on one server's doors ([`crate::auth::budget::Guesses`]).
pub(crate) type Guessed = Arc<Mutex<crate::auth::budget::Guesses>>;

/// A request without a valid credential: 401 (`why`), or 429 with
/// `Retry-After` once its address `ip` guessed too often. `shown`: it showed
/// one (a missing one is never counted: a probe is not a guess).
pub(crate) fn unauthorized(g: &Guessed, ip: std::net::IpAddr, shown: bool, why: &str) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let now = crate::store::now_ms();
    let blocked = shown
        .then(|| {
            let mut g = lock(g);
            let new = g.blocked(ip, now).is_none();
            g.wrong(ip, now).map(|ms| (ms, new))
        })
        .flatten();
    match blocked {
        None => (StatusCode::UNAUTHORIZED, why.to_string()).into_response(),
        Some((ms, new)) => {
            let secs = (ms + 999) / 1000;
            if new {
                eprintln!("WARN  [aio] security: {ip} showed too many wrong keys: refused for {secs}s (429)");
            }
            let msg = format!("too many wrong keys from this address: try again in {secs}s");
            (StatusCode::TOO_MANY_REQUESTS, [(axum::http::header::RETRY_AFTER, secs.to_string())], msg).into_response()
        }
    }
}

/// The key a request shows: `Authorization: Bearer <key>` or `?token=`.
pub(crate) fn shown_key(headers: &axum::http::HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    crate::auth::routes::bearer(headers).or_else(|| query.get("token").cloned())
}

/// The token a `/ws` request shows in users mode (pure): its bearer, else
/// app `id`'s session cookie, and only then a `?token=` (a link).
fn users_token(headers: &axum::http::HeaderMap, query: &HashMap<String, String>, id: &str) -> Option<String> {
    crate::auth::routes::session_token(headers, id).or_else(|| query.get("token").cloned())
}

#[cfg(test)]
#[test]
fn a_phone_never_sends_a_key_in_the_clear() {
    let link = |addr: &str, token: &str, root: Option<&str>| Link {
        addr: addr.into(),
        token: token.into(),
        root: root.map(Into::into),
    };
    let why = cleartext_refusal("android", &link("192.168.1.5:8080", "k", None)).unwrap();
    assert!(why.contains("192.168.1.5:8080") && why.contains("ax pair"), "{why}");
    assert!(cleartext_refusal("android", &link("192.168.1.5:8080", "k", Some("pem"))).is_none(), "TLS, pinned");
    for here in ["127.0.0.1:8080", "localhost:9", "[::1]:9"] {
        assert!(cleartext_refusal("android", &link(here, "k", None)).is_none(), "{here} is the phone itself");
    }
    assert!(cleartext_refusal("android", &link("10.0.0.2:80", "", None)).is_none(), "no key to leak");
    assert!(cleartext_refusal("linux", &link("192.168.1.5:8080", "k", None)).is_none(), "a desktop's choice");
}

/// The headers a link's server fns see ([`crate::fns::Req::headers`]):
/// all but its credentials, which app code never needs to hold (pure).
fn fn_headers(mut h: axum::http::HeaderMap) -> axum::http::HeaderMap {
    for k in [axum::http::header::AUTHORIZATION, axum::http::header::COOKIE] {
        h.remove(k);
    }
    h
}

/// Serve `h` at `/ws` to clients that show `token`, until the listener fails
/// (at once for a cell without `shared`). An empty `token` admits no one
/// ([`Options::open`] serves without a key).
pub async fn serve<T: Cell>(h: Handle<T>, listener: TcpListener, token: String) -> std::io::Result<()> {
    serve_with(h, listener, Options { token, ..Default::default() }).await
}

/// Where a server tells same-machine tools it serves (`data/serving.json`).
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Serving {
    pub port: u16,
    pub tls: bool,
    /// The host part of `[server] listen`.
    #[serde(default)]
    pub host: Option<String>,
}

/// How a server serves.
#[derive(Default)]
pub struct Options {
    /// Its limits.
    pub limits: Limits,
    /// The key clients show.
    pub token: String,
    /// Also `POST /__aio/pair`: a device that sends the PIN gets aio's profile
    /// `{aio:1, name, title, port, tls, cert, key}` (`cert` = the root to pin).
    #[cfg(feature = "tls")]
    pub pairing: Option<Arc<crate::pairing::Pairing>>,
    /// The app the profile names (`[app] id`), as a client asks for it;
    /// empty: the cell's id.
    #[cfg(feature = "tls")]
    pub app: String,
    /// Serve over TLS (`wss://`).
    #[cfg(feature = "tls")]
    pub tls: Option<crate::tls::Tls>,
    /// Names it is reached as besides IPs, `localhost` and `.local`: a
    /// reverse proxy's or a custom domain.
    pub hosts: Vec<String>,
    /// The app's own routes and files, on every path aio doesn't serve.
    pub http: crate::http::Http,
    /// Accounts: clients show a session (`Authorization: Bearer`, from
    /// `POST /__aio/auth/login`) instead of the key, and the user is the
    /// session's, never what the client says. A socket whose session ends
    /// (logout, revoke, expiry, a new password) is closed at once.
    pub auth: Option<Arc<crate::auth::Auth>>,
    /// Served beyond loopback: a socket upgrade must say its Origin.
    pub strict_origin: bool,
    /// The header a reverse proxy overwrites with the client's address: its
    /// last hop is then the client ([`crate::gate`]).
    pub trust_proxy: Option<String>,
    /// The security headers ([`crate::security`]).
    pub security: crate::security::Security,
    /// Open on purpose (`[server] open`): links and routes need no key;
    /// minting a PIN still does. Ignored with `auth` or users.
    pub open: bool,
    /// Take a web page's console into the log (`POST /__aio/log`, `[server] page_log`).
    pub page_log: bool,
}

/// The most page console lines taken a second; the rest are counted and said.
pub const PAGE_LINES_PER_SEC: u32 = 100;

/// What a page posted to `/__aio/log` (`[{level, msg}]`): each line at its
/// level, cut at 4 KB, keys masked, without escapes, made safe for a
/// terminal (pure).
fn page_entries(body: &[u8]) -> Vec<(crate::log::Level, String)> {
    use crate::log::Level;
    let entries: Vec<Value> = serde_json::from_slice(body).unwrap_or_default();
    let line = |e: &Value| {
        let level = match e["level"].as_str() {
            Some("error") => Level::Error,
            Some("warn") => Level::Warn,
            Some("debug") => Level::Debug,
            _ => Level::Info,
        };
        // No escapes at all: a page's colours could pass for the log's own.
        let msg: String = e["msg"].as_str()?.chars().filter(|c| *c != '\u{1b}').take(4096).collect();
        Some((level, crate::log::safe(&crate::report::redact(&msg))))
    };
    entries.iter().filter_map(line).collect()
}

/// One client's page lines' pace: [`PAGE_LINES_PER_SEC`] a second.
#[derive(Default)]
struct PageBudget {
    since: Option<std::time::Instant>,
    taken: u32,
    dropped: u32,
}

impl PageBudget {
    /// A new second begun at `now`: the last one's drops to say, if any.
    fn take(&mut self, now: std::time::Instant) -> Option<String> {
        if self.since.is_some_and(|s| now.duration_since(s) < std::time::Duration::from_secs(1)) {
            return None;
        }
        self.since = Some(now);
        self.taken = 0;
        let n = std::mem::take(&mut self.dropped);
        (n > 0).then(|| format!("{n} page console lines were dropped (over {PAGE_LINES_PER_SEC} a second)"))
    }

    /// Still in its second at `now`.
    fn live(&self, now: std::time::Instant) -> bool {
        self.since.is_some_and(|s| now.duration_since(s) < std::time::Duration::from_secs(1))
    }

    /// Room for one more line this second (else it is counted as dropped).
    fn room(&mut self) -> bool {
        let ok = self.taken < PAGE_LINES_PER_SEC;
        if ok {
            self.taken += 1
        } else {
            self.dropped += 1
        }
        ok
    }
}

/// A client's address, each request's `ConnectInfo` ([`serve_http`]).
#[derive(Clone, Copy)]
pub(crate) struct Peer(pub(crate) std::net::SocketAddr);

/// How long a connection may take to send a request's head, or sit idle
/// between requests, before it is closed (hyper's default, which axum's
/// `serve` leaves off): no slow or silent client holds a socket for good.
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);

/// `body`, failing once [`HEAD_TIMEOUT`] passes with no bytes of it (a
/// trickle, or a length never sent): a client past its head holds a
/// connection no longer than one without a head does.
fn paced(body: axum::body::Body) -> axum::body::Body {
    use axum::body::HttpBody;
    if body.is_end_stream() {
        return body;
    }
    let chunks = futures_util::stream::unfold(Some(body.into_data_stream()), |s| async move {
        let mut s = s?;
        match tokio::time::timeout(HEAD_TIMEOUT, s.next()).await {
            Ok(c) => c.map(|c| (c, Some(s))),
            Err(_) => {
                let why = format!("no bytes of the body for {} s", HEAD_TIMEOUT.as_secs());
                Some((Err(axum::Error::new(std::io::Error::new(std::io::ErrorKind::TimedOut, why))), None))
            }
        }
    });
    axum::body::Body::from_stream(chunks)
}

/// Serve `app` on `l`'s connections (axum's `serve`, with [`HEAD_TIMEOUT`]),
/// each request told its client's address ([`Peer`]), until `l` ends.
async fn serve_http<L>(mut l: L, app: axum::Router) -> std::io::Result<()>
where
    L: axum::serve::Listener<Addr = std::net::SocketAddr>,
{
    use hyper_util::rt::{TokioIo, TokioTimer};
    loop {
        let (io, from) = l.accept().await;
        let app = hyper_util::service::TowerToHyperService::new(app.clone());
        let app = hyper::service::service_fn(move |mut req: hyper::Request<hyper::body::Incoming>| {
            req.extensions_mut().insert(axum::extract::ConnectInfo(Peer(from)));
            req.extensions_mut().insert(axum::extract::ConnectInfo(from));
            hyper::service::Service::call(&app, req)
        });
        let conn = hyper::server::conn::http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(HEAD_TIMEOUT)
            .serve_connection(TokioIo::new(io), app)
            .with_upgrades();
        tokio::spawn(async move { _ = conn.await });
    }
}

/// TCP plus a TLS handshake. Handshakes run apart (at most 10 s each), so a
/// slow client can't hold up the others.
#[cfg(feature = "tls")]
struct TlsListener {
    rx: tokio::sync::mpsc::Receiver<(tokio_rustls::server::TlsStream<tokio::net::TcpStream>, std::net::SocketAddr)>,
    addr: std::net::SocketAddr,
}

#[cfg(feature = "tls")]
impl TlsListener {
    fn new(l: TcpListener, cfg: Arc<rustls::ServerConfig>) -> std::io::Result<Self> {
        let addr = l.local_addr()?;
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let acceptor = tokio_rustls::TlsAcceptor::from(cfg);
        tokio::spawn(async move {
            loop {
                let (tcp, from) = tokio::select! {
                    r = l.accept() => match r {
                        Ok(c) => c,
                        Err(_) => { tokio::time::sleep(Duration::from_millis(50)).await; continue }
                    },
                    () = tx.closed() => return,
                };
                _ = tcp.set_nodelay(true);
                let (acceptor, tx) = (acceptor.clone(), tx.clone());
                tokio::spawn(async move {
                    if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(10), acceptor.accept(tcp)).await {
                        _ = tx.send((s, from)).await;
                    }
                });
            }
        });
        Ok(Self { rx, addr })
    }
}

#[cfg(feature = "tls")]
impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(c) => c,
            // The accept task ended: nothing more will come.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.addr)
    }
}

/// What a link must show to get in: the key (`None`: the local door, where
/// the OS admits only this user), or with `users`, a user's own token.
#[derive(Clone, Default)]
struct Creds {
    key: Option<Arc<String>>,
    users: Option<crate::auth::Users>,
    guessed: Guessed,
    /// `[server] open`: the key is not asked.
    open: bool,
}

/// One of the `clients` slots, given back however its holder ends: an
/// upgrade that never completes, a session that panics.
struct Slot(Arc<std::sync::atomic::AtomicUsize>);

impl Slot {
    /// One of `max`, or the refusal.
    fn take(
        open: &Arc<std::sync::atomic::AtomicUsize>,
        max: usize,
    ) -> std::result::Result<Self, Box<axum::response::Response>> {
        use axum::response::IntoResponse;
        let (slot, full) = (Self(open.clone()), open.fetch_add(1, Ordering::SeqCst) >= max);
        if !full {
            return Ok(slot);
        }
        let why = format!("too many clients (the limit is {max}): try again later");
        let said = crate::http::json(json!({ "error": why, "retryAfterMs": 5000 }));
        Err(Box::new((axum::http::StatusCode::SERVICE_UNAVAILABLE, said).into_response()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A client admitted on `/ws` or `/__aio/poll`: who it is, what it may
/// call, and what ends its socket. It holds one of the `clients` slots.
pub(crate) struct Admitted {
    /// With accounts: its session's user and token.
    signed: Option<(By, String)>,
    /// A user known by token, with their role.
    known: Option<(By, String)>,
    /// Re-checked while open: the users, the token, the session it resolved to.
    recheck: Option<(crate::auth::Users, String, crate::auth::Session)>,
    gate: Gate,
    push: Option<crate::link::Push>,
    from: String,
    ip: Option<std::net::IpAddr>,
    headers: axum::http::HeaderMap,
    /// A proven aio app, as `resolve_peer` made it (`x-aio-peer`).
    peer: Option<crate::Caller>,
    slot: Slot,
}

/// What a socket of `/ws` is: a WebSocket, or a polled one ([`crate::poll`]).
pub(crate) enum Socket {
    Ws(Box<WebSocket>),
    Polled((crate::mux::Sends, crate::mux::Takes)),
}

/// What `/ws` and `/__aio/poll` serve a client: the cell, the ones beside
/// it, the server fns, how clients are told apart and counted.
#[derive(Clone)]
pub(crate) struct Doors {
    h: Raw,
    /// An aio client's session on the cell, made by its typed shell.
    #[cfg(feature = "compat")]
    aio: AioSession,
    creds: Creds,
    auth: Option<Arc<crate::auth::Auth>>,
    limits: Limits,
    fns: Arc<crate::fns::Fns>,
    on_link: Option<crate::http::OnLink>,
    beside: Arc<Vec<Arc<dyn crate::link::Beside>>>,
    open_links: Arc<std::sync::atomic::AtomicUsize>,
    /// Who a proven aio app is ([`crate::http::Http::resolve_peer`]), the
    /// proxy whose relayed requests are from elsewhere, and the app's
    /// published types.
    #[cfg(feature = "compat")]
    peers: (Option<crate::link::Peers>, Option<String>, Option<Arc<str>>),
}

impl Doors {
    /// Admit a client by what it shows (the key, or with `users` its token;
    /// with accounts a live session), taking a slot; else the answer that
    /// refuses it.
    /// The largest message a link takes.
    pub(crate) fn max_message(&self) -> usize {
        self.limits.max_message
    }

    pub(crate) async fn admit(
        &self,
        headers: axum::http::HeaderMap,
        q: &HashMap<String, String>,
        ext: &axum::http::Extensions,
    ) -> std::result::Result<Admitted, Box<axum::response::Response>> {
        use axum::extract::ConnectInfo;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        let creds = &self.creds;
        let ip = ext.get::<ConnectInfo<Peer>>().map(|c| c.0.0.ip());
        let refuse = |shown: bool, why: &str| match ip {
            Some(ip) => Box::new(unauthorized(&creds.guessed, ip, shown, why)),
            None => Box::new((StatusCode::UNAUTHORIZED, why.to_string()).into_response()),
        };
        let mut known = None;
        // A user known by token: the socket re-checks it while open.
        let mut recheck = None;
        #[cfg(feature = "compat")]
        let peer = match self.prove(&headers, ip).await {
            Ok(c) => c,
            // aio's plain word: the reason (which apps run, their keys' paths) is the log's.
            Err(_) => return Err(refuse(true, "Unauthorized")),
        };
        #[cfg(not(feature = "compat"))]
        let peer: Option<crate::Caller> = None;
        let signed = match &self.auth {
            _ if peer.is_some() => None,
            None => {
                // A page in the browser shows its cookie, as on `/__aio/ui`.
                // With users, the signed-in cookie outranks a `?token=`:
                // a link can't make a tab act as the link's user.
                let id = self.h.kind().id;
                let shown = match &creds.users {
                    Some(_) => users_token(&headers, q, id),
                    None => shown_key(&headers, q)
                        .or_else(|| crate::http::parse_cookies(&headers).remove(&format!("aio_key_{id}"))),
                };
                match (&creds.key, &creds.users) {
                    (None, _) => {}
                    (Some(_), Some(u)) => match who_off(Some(u), shown.clone()).await {
                        Some(s) => {
                            recheck = shown.clone().map(|t| (u.clone(), t, s.clone()));
                            known = Some((By::User(s.user), s.role));
                        }
                        None => return Err(refuse(shown.is_some(), "wrong or missing token")),
                    },
                    (Some(key), None) if creds.open || shown.as_ref().is_some_and(|k| same(k, key)) => {}
                    (Some(_), None) => return Err(refuse(shown.is_some(), "wrong or missing key")),
                }
                None
            }
            // A session only in the header: tokens never go in URLs.
            Some(a) => {
                let (a, t) =
                    (a.clone(), crate::auth::routes::session_token(&headers, self.h.kind().id).unwrap_or_default());
                match tokio::task::spawn_blocking(move || (live(&a, &t), t)).await {
                    Ok((Some(s), t)) => Some((By::User(s.user), t)),
                    // Not a session: a service's key beside the accounts, if the app knows it.
                    Ok((None, t)) => match (&creds.users, who_off(creds.users.as_ref(), Some(t.clone())).await) {
                        (Some(u), Some(s)) => {
                            recheck = Some((u.clone(), t, s.clone()));
                            known = Some((By::User(s.user), s.role));
                            None
                        }
                        _ => return Err(refuse(!t.is_empty(), "sign in first")),
                    },
                    Err(_) => return Err(refuse(false, "sign in first")),
                }
            }
        };
        let slot = Slot::take(&self.open_links, self.limits.clients)?;
        let from = ext.get::<ConnectInfo<Peer>>().map_or("door".into(), |c| c.0.0.to_string());
        // A known user's role follows their token's re-check, live.
        let (gate, push) = match (&self.auth, &signed, &known, &creds.key) {
            _ if let Some(role) = peer.as_ref().and_then(|c| c.role.clone()) => {
                (Gate::Known(crate::link::Known::fixed(role)), None)
            }
            (Some(a), Some((_, t)), ..) => (Gate::Signed(a.clone(), t.clone()), None),
            (_, _, Some((_, role)), _) => {
                let (k, push) = crate::link::Known::live(role.clone());
                (Gate::Known(k), Some(push))
            }
            // Never the door's rights over the network.
            _ => (Gate::Key, None),
        };
        Ok(Admitted { signed, known, recheck, gate, push, from, ip, headers, peer, slot })
    }

    /// The caller a proven aio app is (aio's `provePeer` on `x-aio-peer`),
    /// with `resolve_peer`; without it, or without the header, none (the
    /// other credentials decide). A proof is taken from this machine only,
    /// never through a proxy; one that doesn't verify is refused (and
    /// counted as a wrong key), never taken as anonymous.
    #[cfg(feature = "compat")]
    async fn prove(
        &self,
        headers: &axum::http::HeaderMap,
        ip: Option<std::net::IpAddr>,
    ) -> std::result::Result<Option<crate::Caller>, String> {
        let (Some(f), Some(proof)) = (&self.peers.0, headers.get(crate::compat::PEER_HEADER)) else { return Ok(None) };
        let here = ip.is_some_and(loopback) && !crate::gate::relayed(headers, self.peers.1.as_deref());
        let proof = proof.to_str().unwrap_or_default().to_string();
        let proven = match here {
            false => Err("a peer proof from off this machine".to_string()),
            true => tokio::task::spawn_blocking(move || crate::compat::local::prove(&proof))
                .await
                .map_err(|e| e.to_string())?,
        };
        match proven {
            Ok(app) => Ok(crate::link::resolve(f, &app)),
            Err(why) => {
                eprintln!("WARN  [aio] auth: peer connection refused: {why}");
                Err(why)
            }
        }
    }

    /// Serve admitted client `a` on `s` until it ends, then give back its
    /// slot: every link of it on the one socket (`mux`), else one aio-rs
    /// link (`wire2`) or, with `compat`, an aio client.
    pub(crate) async fn serve(
        self,
        s: Socket,
        a: Admitted,
        mux: bool,
        #[cfg_attr(not(feature = "compat"), allow(unused_variables))] wire2: bool,
    ) {
        #[cfg(feature = "compat")]
        let (aio, types) = (self.aio, self.peers.2.clone());
        let Self { h, auth, limits, fns, on_link, beside, open_links, .. } = self;
        let Admitted { signed, known, recheck, gate, push, from, ip, headers, peer, slot } = a;
        let viewer = signed
            .as_ref()
            .or(known.as_ref())
            .map(|(by, _)| by.clone())
            .or_else(|| peer.as_ref().map(|c| c.by.clone()));
        let account = auth.clone().zip(signed.as_ref().map(|(_, t)| t.clone()));
        let caller = known
            .map(|(by, role)| match by {
                By::User(_) => crate::Caller { by, role: Some(role) },
                _ => crate::Caller::default(),
            })
            .or(peer);
        let calls = crate::fns::Served { fns, account, known: caller, from: (ip, fn_headers(headers)) };
        let slots = open_links;
        let run = async {
            let s = match s {
                Socket::Ws(s) if !mux => *s,
                s => {
                    let ends = match s {
                        Socket::Ws(w) => crate::mux::ends(*w),
                        Socket::Polled(ends) => ends,
                    };
                    let run: crate::mux::Run = Arc::new(move |w| {
                        let (h, beside, from, gate, viewer, calls, on_link) = (
                            h.clone(),
                            beside.clone(),
                            from.clone(),
                            gate.clone(),
                            viewer.clone(),
                            calls.clone(),
                            on_link.clone(),
                        );
                        Box::pin(linked(h, beside, w, limits, from, gate, viewer, calls, on_link))
                    });
                    return crate::mux::serve(ends, run, slots, limits.clients, limits.max_message).await;
                }
            };
            #[cfg(not(feature = "compat"))]
            let r = linked(h, beside, Sock::Ws(s), limits, from, gate, viewer, calls, on_link).await;
            #[cfg(feature = "compat")]
            let r = if wire2 {
                linked(h, beside, Sock::Ws(s), limits, from, gate, viewer, calls, on_link).await
            } else {
                let user = match &viewer {
                    Some(By::User(u)) => u.clone(),
                    _ => "peer".into(),
                };
                let _heard = Heard::new(on_link, &user, &from);
                let who = format!("{user} from {from} (aio)");
                let listed = Listed::new(Client::new(h.kind().id, user, "aio", from));
                let link = (listed.0, who);
                aio(h, beside, Sock::Ws(s), limits, gate, viewer, calls, link, types).await
            };
            r
        };
        // Dropping the session closes its socket.
        let r = match (auth, signed, recheck) {
            (Some(a), Some((_, t)), _) => tokio::select! {
                r = run => r,
                () = ended(a, t) => Err("a session ended: its socket is closed".into()),
            },
            (_, _, Some((u, t, was))) => tokio::select! {
                r = run => r,
                () = users_ended(u, t, was, push) => Err("its token no longer resolves: its socket is closed".into()),
            },
            _ => run.await,
        };
        drop(slot);
        if let Err(e) = r {
            eprintln!("WARN  [aio] sync: {e}");
        }
    }
}

/// `/ws`: clients that show the key (or with `users`, their token) get a
/// session; with accounts (`auth`), clients show a live session instead,
/// and its socket closes when the session ends.
fn ws(doors: Doors) -> axum::routing::MethodRouter {
    use crate::http::Query;
    use axum::http::{Extensions, HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    axum::routing::get(move |ws: WebSocketUpgrade, headers: HeaderMap, ext: Extensions, Query(q): Query| {
        let doors = doors.clone();
        async move {
            // A browser can't set a header on its socket: it says `?wire=2`.
            let wire2 = headers.get(WIRE_HEADER).is_some_and(|v| v == "2") || q.get("wire").is_some_and(|v| v == "2");
            // Every link of the client on this one socket (a page asks by protocol).
            let ws = if wire2 { ws.protocols([crate::mux::PROTOCOL]) } else { ws };
            let mux = wire2
                && (headers.get(crate::mux::HEADER).is_some_and(|v| v == "1") || ws.selected_protocol().is_some());
            let a = match doors.admit(headers, &q, &ext).await {
                Ok(a) => a,
                Err(r) => return *r,
            };
            if !wire2 && !cfg!(feature = "compat") {
                let why = "this app speaks aio-rs's wire 2 only: send `x-aio-wire: 2` or `?wire=2` (aio clients need aio-rs's feature `compat`)";
                return (StatusCode::UPGRADE_REQUIRED, why).into_response();
            }
            // No message is read past the link's limit (a mux frame's
            // channel and kind ride on top): one said bigger is refused
            // by its frame's head, never held whole.
            let most = doors.max_message().saturating_add(if mux { 16 } else { 0 });
            let mut reply = ws
                .max_message_size(most)
                .max_frame_size(most)
                .on_upgrade(move |s| doors.serve(Socket::Ws(Box::new(s)), a, mux, wire2))
                .into_response();
            if mux {
                reply.headers_mut().insert(crate::mux::HEADER, axum::http::HeaderValue::from_static("1"));
            }
            reply
        }
    })
}

/// One aio-rs link on `/ws`: to the cell its hello names, `h`'s or one
/// served beside it.
#[allow(clippy::too_many_arguments)]
async fn linked(
    h: Raw,
    beside: Arc<Vec<Arc<dyn crate::link::Beside>>>,
    mut w: Sock,
    limits: Limits,
    from: String,
    gate: Gate,
    viewer: Option<By>,
    calls: crate::fns::Served,
    on_link: Option<crate::http::OnLink>,
) -> std::result::Result<(), String> {
    let hooks = crate::link::Hooks { on_link, peers: None };
    let (mut pulse, mut bytes) = (crate::link::Pulse::new(), Pace::new(limits.bytes_per_sec));
    let hello = crate::link::hello(&mut w, &mut pulse, &limits, &mut bytes).await.ok_or("no hello")?;
    match beside.iter().find(|c| c.id() != h.kind().id && hello["cell"] == c.id()) {
        Some(c) => c.session(w, limits, from, gate, viewer, calls, hooks, hello).await,
        None => session(h, w, limits, from, gate, viewer, calls, hooks, Some(hello)).await,
    }
}

/// `/__aio/ui`: one tab of the app's UI page ([`crate::http::Http::ui`]).
/// It shows what `/ws` takes, the browser's way (the key's or the session's
/// cookie): the key, a user known by token, or with accounts a live session
/// (or none: a signed-out tab). Its frames go to the tab handler. A tab
/// whose session ends is closed.
fn ui_socket(
    id: &'static str,
    ui: crate::http::Ui,
    creds: Creds,
    auth: Option<Arc<crate::auth::Auth>>,
    limits: Limits,
    open: Arc<std::sync::atomic::AtomicUsize>,
) -> axum::routing::MethodRouter {
    use crate::http::Query;
    use axum::extract::ConnectInfo;
    use axum::http::{Extensions, HeaderMap};
    use axum::response::IntoResponse;
    axum::routing::get(move |ws: WebSocketUpgrade, headers: HeaderMap, ext: Extensions, Query(q): Query| {
        let (ui, creds, auth, open) = (ui.clone(), creds.clone(), auth.clone(), open.clone());
        async move {
            let ip = ext.get::<ConnectInfo<Peer>>().map_or(std::net::Ipv4Addr::LOCALHOST.into(), |c| c.0.0.ip());
            let session = crate::auth::routes::session_token(&headers, id);
            let mut recheck = None;
            // (user, credential): `None` is a signed-out tab.
            let who: Option<(Option<String>, String)> = match (&auth, &creds.users, &creds.key) {
                (Some(a), users, _) => {
                    let (a, t) = (a.clone(), session.unwrap_or_default());
                    match tokio::task::spawn_blocking(move || (live(&a, &t), t)).await.ok() {
                        Some((Some(s), t)) => Some((Some(s.user), t)),
                        Some((None, t)) => match (users, who_off(users.as_ref(), Some(t.clone())).await) {
                            (Some(u), Some(s)) => {
                                recheck = Some((u.clone(), t.clone(), s.clone()));
                                Some((Some(s.user), t))
                            }
                            _ => None,
                        },
                        None => None,
                    }
                }
                (None, Some(u), _) => match who_off(Some(u), session.clone()).await {
                    Some(s) => {
                        let t = session.unwrap_or_default();
                        recheck = Some((u.clone(), t.clone(), s.clone()));
                        Some((Some(s.user), t))
                    }
                    None => return unauthorized(&creds.guessed, ip, session.is_some(), "wrong or missing token"),
                },
                (None, None, Some(key)) => {
                    let cookie = crate::http::parse_cookies(&headers).remove(&format!("aio_key_{id}"));
                    match shown_key(&headers, &q).or(cookie) {
                        _ if creds.open => Some((None, key.to_string())),
                        Some(k) if same(&k, key) => Some((None, k)),
                        k => return unauthorized(&creds.guessed, ip, k.is_some(), "wrong or missing key"),
                    }
                }
                (None, None, None) => Some((None, String::new())),
            };
            // A tab is a client too (signed out as well): no more than `clients`.
            let slot = match Slot::take(&open, limits.clients) {
                Ok(s) => s,
                Err(r) => return *r,
            };
            let ended_with =
                auth.clone().zip(who.as_ref().filter(|_| auth.is_some() && recheck.is_none()).map(|(_, t)| t.clone()));
            ws.max_message_size(limits.max_message)
                .max_frame_size(limits.max_message)
                .on_upgrade(move |s| async move {
                    let _slot = slot;
                    let (ours, wire) = tokio::io::duplex(1 << 20);
                    let user = who.and_then(|(user, _)| user);
                    let tab = tokio::spawn((ui.tab)(crate::http::TabWire { user, wire }));
                    let pump = tab_pump(s, ours);
                    match (ended_with, recheck) {
                        (Some((a, t)), _) => tokio::select! { () = pump => {}, () = ended(a, t) => {} },
                        (_, Some((u, t, was))) => {
                            tokio::select! { () = pump => {}, () = users_ended(u, t, was, None) => {} }
                        }
                        _ => pump.await,
                    }
                    tab.abort();
                })
                .into_response()
        }
    })
}

/// A tab's socket to and from its handler's frames, until either side ends.
async fn tab_pump(s: WebSocket, wire: tokio::io::DuplexStream) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut w, mut r) = s.split();
    let (mut from, mut to) = tokio::io::split(wire);
    let page = async {
        while let Some(Ok(m)) = r.next().await {
            let b = match m {
                AxMsg::Binary(b) => b.to_vec(),
                AxMsg::Text(t) => t.as_bytes().to_vec(),
                AxMsg::Close(_) => break,
                _ => continue,
            };
            if to.write_u32(b.len() as u32).await.is_err() || to.write_all(&b).await.is_err() {
                break;
            }
        }
    };
    let view = async {
        while let Ok(n) = from.read_u32().await {
            let mut b = vec![0; (n as usize).min(MAX_MESSAGE)];
            if b.len() < n as usize || from.read_exact(&mut b).await.is_err() {
                break;
            }
            // A page that stops reading is let go, as a link is.
            let sent = tokio::time::timeout(SEND_TIMEOUT, w.send(AxMsg::Binary(b.into()))).await;
            if !matches!(sent, Ok(Ok(()))) {
                return;
            }
        }
        _ = tokio::time::timeout(SEND_TIMEOUT, w.send(AxMsg::Close(None))).await;
    };
    tokio::select! { () = page => {}, () = view => {} }
}

/// The local door ([`crate::door::serve`]).
pub use crate::door::serve as serve_door;

/// [`serve_door`], running `http`'s server functions too: what a peer
/// app calls ([`crate::peer`]), as `Access::Open` lets anyone.
pub async fn serve_door_with<T: Cell>(
    h: Handle<T>,
    l: crate::ipc::Listener,
    limits: Limits,
    http: &crate::http::Http,
) -> std::io::Result<()> {
    let calls = crate::fns::Served { fns: Arc::new(http.fns.clone()), ..crate::link::no_calls() };
    crate::door::serve_with(h.raw, l, limits, calls, crate::door::OPERATOR, http.door_hooks()).await
}

/// Serve `h` at `/ws` (and pairing, the app's HTTP, over TLS, as `opts` say)
/// until the listener fails.
pub async fn serve_with<T: Cell>(h: Handle<T>, listener: TcpListener, opts: Options) -> std::io::Result<()> {
    // A painted shell paints with the app's own cell and the others served.
    #[cfg(feature = "kit")]
    let opts = Options { http: opts.http.paint_cells(&h), ..opts };
    #[cfg(feature = "compat")]
    let aio = aio_session::<T>();
    serve_raw(
        h.raw,
        #[cfg(feature = "compat")]
        aio,
        listener,
        opts,
    )
    .await
}

/// An aio client's session on a served cell ([`crate::compat::wire::session`]).
#[cfg(feature = "compat")]
#[allow(clippy::type_complexity)]
pub(crate) type AioSession =
    fn(
        Raw,
        Arc<Vec<Arc<dyn crate::link::Beside>>>,
        Sock,
        Limits,
        Gate,
        Option<By>,
        crate::fns::Served,
        (u64, String),
        Option<Arc<str>>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<(), String>> + Send>>;

/// [`AioSession`] of cell `T`.
#[cfg(feature = "compat")]
pub(crate) fn aio_session<T: Cell>() -> AioSession {
    |h, beside, w, limits, gate, viewer, calls, link, types| {
        Box::pin(async move {
            crate::compat::wire::session(Handle::<T>::of(h), &beside, w, limits, gate, viewer, calls, link, types).await
        })
    }
}

/// This machine's address, an IPv4 one as a dual-stack (`[::]`) listener
/// sees it too (`::ffff:127.0.0.1`), as aio's `_isLoopbackAddr` takes it (pure).
#[cfg(feature = "compat")]
fn loopback(ip: std::net::IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

#[cfg(all(test, feature = "compat"))]
#[test]
fn a_peer_proof_is_from_this_machine_on_either_stack() {
    let at = |a: &str| loopback(a.parse().unwrap());
    for here in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        assert!(at(here), "{here}");
    }
    for away in ["::ffff:10.0.0.1", "10.0.0.1"] {
        assert!(!at(away), "{away}");
    }
}

/// [`serve_with`], the cell's type erased: made once, not once per cell.
async fn serve_raw(
    h: Raw,
    #[cfg(feature = "compat")] aio: AioSession,
    listener: TcpListener,
    opts: Options,
) -> std::io::Result<()> {
    use axum::extract::ConnectInfo;
    use axum::http::HeaderMap;
    #[cfg(feature = "tls")]
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    // Fail closed: only a cell that says `shared` has its state on the
    // network (`/ws`, `/__aio/ui`); another serves its HTTP routes alone.
    let k = h.kind();
    if !k.shared {
        eprintln!("INFO  [aio] {} isn't #[cell(shared)]: only its HTTP routes are served, never its state", k.id);
    }
    #[cfg(feature = "tls")]
    let Options {
        token,
        pairing,
        app: named,
        tls,
        limits,
        hosts,
        http,
        auth,
        strict_origin,
        trust_proxy,
        security,
        open,
        page_log,
    } = opts;
    #[cfg(not(feature = "tls"))]
    let (Options { token, limits, hosts, http, auth, strict_origin, trust_proxy, security, open, page_log }, tls) =
        (opts, None::<std::convert::Infallible>);
    auth.iter().for_each(crate::auth::serve);
    #[cfg(feature = "tls")]
    let title = if named.is_empty() { k.id.to_string() } else { named.clone() };
    #[cfg(not(feature = "tls"))]
    let title = k.id.to_string();
    // `[server] hosts` and the plugins' `allowed_origins`, merged (aio's `allowedOrigins`).
    let mut hosts = hosts;
    http.hosts.iter().for_each(|h| {
        if !hosts.contains(h) {
            hosts.push(h.clone())
        }
    });
    // Users known by token; with accounts, asked after the sessions (service keys).
    let users = http.users.clone();
    #[cfg(feature = "tls")]
    let own_cert = tls.as_ref().is_some_and(|t| t.own);
    #[cfg(not(feature = "tls"))]
    let own_cert = false;
    let page = crate::security::Page::new(&security, &hosts, own_cert).map(Arc::new).map_err(std::io::Error::other)?;
    let local = listener.local_addr()?;
    let token = Arc::new(token);
    let fns = Arc::new(http.fns.clone());
    let mut names: Vec<String> = fns.names().map(String::from).collect();
    names.sort();
    crate::boot::serving(http.route_count(), names);
    let (watched, started) = (h.clone(), std::time::Instant::now());
    let guessed = Guessed::default();
    let creds = Creds { key: Some(token.clone()), users: users.clone(), guessed: guessed.clone(), open };
    let mut app = axum::Router::new();
    if k.shared {
        let open_links = Arc::<std::sync::atomic::AtomicUsize>::default();
        if let Some(ui) = http.ui.clone() {
            app = app.route("/__aio/ui", ui_socket(k.id, ui, creds.clone(), auth.clone(), limits, open_links.clone()));
        }
        let beside = Arc::new(http.beside.clone());
        let doors = Doors {
            h,
            #[cfg(feature = "compat")]
            aio,
            creds,
            auth: auth.clone(),
            limits,
            fns,
            on_link: http.on_link.clone(),
            beside,
            open_links,
            #[cfg(feature = "compat")]
            peers: (http.peers.clone(), trust_proxy.clone(), http.types.clone()),
        };
        app = app.route("/ws", ws(doors.clone())).route("/__aio/poll", crate::poll::route(doors));
    }
    #[cfg(feature = "tls")]
    if let Some(pairing) = pairing {
        // Same-machine tools that hold the key mint PINs (`ax pair <app>`); a
        // request a proxy relayed is from elsewhere, whatever the socket says.
        let (minter, key, trust) = (pairing.clone(), token.clone(), Arc::new(trust_proxy.clone()));
        app = app.route(
            "/__aio/pin",
            axum::routing::post(
                move |ConnectInfo(Peer(from)): ConnectInfo<Peer>, headers: HeaderMap, body: axum::body::Bytes| {
                    let (pairing, key, trust) = (minter.clone(), key.clone(), trust.clone());
                    async move {
                        let shown = shown_key(&headers, &HashMap::new());
                        let here = from.ip().is_loopback() && !crate::gate::relayed(&headers, trust.as_deref());
                        if !here || !shown.is_some_and(|k| same(&k, &key)) {
                            return (
                                StatusCode::FORBIDDEN,
                                crate::http::json(json!({ "error": "only this machine's tools with the app's key" })),
                            )
                                .into_response();
                        }
                        let plain = serde_json::from_slice::<Value>(&body).ok().is_some_and(|v| v["plain"] == true);
                        let pin = if plain { pairing.new_pin() } else { pairing.new_pake_pin() };
                        eprintln!("INFO  [aio] a pairing code was made (valid 3 minutes)");
                        ([(axum::http::header::CACHE_CONTROL, "no-store")], crate::http::json(json!({ "pin": pin })))
                            .into_response()
                    }
                },
            )
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
        );
        let root = tls.as_ref().map(|t| t.root_pem.clone());
        let name = if named.is_empty() { k.id } else { &named };
        let profile = Arc::new(
            json!({ "aio": 1, "name": name, "title": name, "port": local.port(), "tls": root.is_some(), "cert": root, "key": *token }),
        );
        let fp = Arc::new(tls.as_ref().map(|t| crate::cpace::fingerprint(&t.leaf_der)).unwrap_or_default());
        app = app.route(
            "/__aio/pair",
            axum::routing::post(move |ConnectInfo(Peer(from)): ConnectInfo<Peer>, body: axum::body::Bytes| {
                let (pairing, profile, fp) = (pairing.clone(), profile.clone(), fp.clone());
                // CPace is a few big-number powers: off the async threads.
                async move {
                    tokio::task::spawn_blocking(move || pair_reply(&pairing, &profile, &fp, from.ip(), &body))
                        .await
                        .unwrap_or_else(|_| axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response())
                }
            })
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
        );
    }
    // A web page's console (aio's client log, a release too): `[page]` lines,
    // paced per client. Who may write them is who may read health: anonymous
    // only on this machine; else the key (its cookie too: a page sends it)
    // or a session.
    if page_log {
        let budgets = Arc::new(std::sync::Mutex::new(HashMap::<std::net::IpAddr, PageBudget>::new()));
        let who = Diagnostics { auth: auth.clone(), users: users.clone(), key: token.clone(), open };
        let (guessed, trust) = (guessed.clone(), Arc::new(trust_proxy.clone()));
        app = app.route(
            "/__aio/log",
            axum::routing::post(
                move |ConnectInfo(Peer(from)): ConnectInfo<Peer>,
                      headers: HeaderMap,
                      crate::http::Query(q): crate::http::Query,
                      body: axum::body::Bytes| {
                    let (budgets, who, guessed, trust) = (budgets.clone(), who.clone(), guessed.clone(), trust.clone());
                    async move {
                        let here = from.ip().is_loopback() && !crate::gate::relayed(&headers, trust.as_deref());
                        let cookie = crate::http::parse_cookies(&headers).remove(&format!("aio_key_{}", k.id));
                        let has_cookie = cookie.is_some();
                        let keyed = cookie.is_some_and(|c| same(&c, &who.key));
                        if !keyed && !who.admits(here, &headers, &q, k.id).await {
                            return unauthorized(
                                &guessed,
                                from.ip(),
                                has_cookie || shown_key(&headers, &q).is_some(),
                                "sign in first",
                            );
                        }
                        let client = crate::gate::client(from.ip(), &headers, trust.as_deref());
                        let now = std::time::Instant::now();
                        let mut all = budgets.lock().unwrap_or_else(|e| e.into_inner());
                        // A quiet client's drops are said as it is let go.
                        let mut said = vec![];
                        all.retain(|_, b| {
                            b.live(now) || {
                                said.extend(b.take(now).map(|over| (crate::log::Level::Warn, over)));
                                false
                            }
                        });
                        let b = all.entry(client).or_default();
                        for (level, line) in page_entries(&body) {
                            if let Some(over) = b.take(now) {
                                said.push((crate::log::Level::Warn, over));
                            }
                            if b.room() {
                                said.push((level, line));
                            }
                        }
                        drop(all);
                        for (level, line) in said {
                            crate::log::emit(level, module_path!(), Some("page"), format_args!("{line}"), &[]);
                        }
                        axum::http::StatusCode::NO_CONTENT.into_response()
                    }
                },
            )
            .layer(axum::extract::DefaultBodyLimit::max(256 * 1024)),
        );
    }
    // aio-rs's JS client (aio's `aio/state-core`), for a page drawn by
    // another view library: public, as any library is; what it reaches
    // (`/ws`) asks the key.
    app = app.route(
        "/__aio/client.js",
        axum::routing::get(|| async {
            use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
            ([(CONTENT_TYPE, "text/javascript; charset=utf-8"), (CACHE_CONTROL, "no-cache")], CLIENT_JS)
        }),
    );
    // For monitoring (aio's `/__aio/metrics`, `/__aio/health`, `/__aio/vitals`).
    for path in ["/__aio/health", "/__aio/metrics", "/__aio/vitals"] {
        let (h, guessed, trust) = (watched.clone(), guessed.clone(), Arc::new(trust_proxy.clone()));
        let beside = Arc::new(http.beside.clone());
        let who = Diagnostics { auth: auth.clone(), users: users.clone(), key: token.clone(), open };
        app = app.route(
            path,
            axum::routing::get(
                move |ConnectInfo(Peer(from)): ConnectInfo<Peer>,
                      headers: HeaderMap,
                      crate::http::Query(q): crate::http::Query| {
                    let (h, who, guessed, trust, beside) =
                        (h.clone(), who.clone(), guessed.clone(), trust.clone(), beside.clone());
                    async move {
                        let here = from.ip().is_loopback() && !crate::gate::relayed(&headers, trust.as_deref());
                        if !who.admits(here, &headers, &q, k.id).await {
                            return unauthorized(
                                &guessed,
                                from.ip(),
                                shown_key(&headers, &q).is_some(),
                                "sign in first",
                            );
                        }
                        let no_store = (axum::http::header::CACHE_CONTROL, "no-store");
                        match path {
                            "/__aio/metrics" => {
                                let text = monitored(&h, started);
                                ([(axum::http::header::CONTENT_TYPE, "text/plain; version=0.0.4"), no_store], text)
                                    .into_response()
                            }
                            "/__aio/vitals" => {
                                let (snap, loopback) = crate::vitals::snapshot();
                                let t = crate::vitals::get();
                                let mut doc = crate::vitals::doc(&snap, loopback, &t);
                                let main = h.vitals();
                                let cells: Vec<_> = std::iter::once((k.id, main.0, main.1))
                                    .chain(beside.iter().map(|b| {
                                        let (n, on) = b.vitals();
                                        (b.id(), n, on)
                                    }))
                                    .collect();
                                let more = crate::vitals::served(&crate::link::links(), &cells, &t);
                                more.as_object().into_iter().flatten().for_each(|(k, v)| doc[k] = v.clone());
                                ([no_store], crate::http::json(doc)).into_response()
                            }
                            _ => ([no_store], crate::http::json(health_now(&h))).into_response(),
                        }
                    }
                },
            ),
        );
    }
    // aio's `/__aio/snapshot` (`ax dev`'s tooling only): the whole state out, or in.
    if cfg!(feature = "dev") {
        let (h, auth, key, guessed, trust) =
            (watched.clone(), auth.clone(), token.clone(), guessed.clone(), Arc::new(trust_proxy.clone()));
        let snap = move |ConnectInfo(Peer(from)): ConnectInfo<Peer>,
                         method: axum::http::Method,
                         headers: HeaderMap,
                         crate::http::Query(q): crate::http::Query,
                         body: axum::body::Bytes| {
            let (h, auth, key, guessed, trust) = (h.clone(), auth.clone(), key.clone(), guessed.clone(), trust.clone());
            async move {
                let here = from.ip().is_loopback() && !crate::gate::relayed(&headers, trust.as_deref());
                if !snapshot_open(auth, &key, &headers, &q, here).await {
                    let why = "the whole state: this machine's tools with the app's key, or an admin";
                    return unauthorized(&guessed, from.ip(), shown_key(&headers, &q).is_some(), why);
                }
                let (code, text) = snapshot_reply(&h, &method, headers.contains_key("x-aio"), &q, &body).await;
                let ty = if code == 200 { "application/json" } else { "text/plain; charset=utf-8" };
                let code = axum::http::StatusCode::from_u16(code).unwrap_or(axum::http::StatusCode::BAD_REQUEST);
                (code, [(axum::http::header::CONTENT_TYPE, ty), (axum::http::header::CACHE_CONTROL, "no-store")], text)
                    .into_response()
            }
        };
        app = app.route(
            "/__aio/snapshot",
            axum::routing::get(snap.clone()).post(snap).layer(axum::extract::DefaultBodyLimit::max(SNAPSHOT_MAX_BODY)),
        );
    }
    #[cfg(feature = "tls")]
    if let Some(t) = &tls {
        // Before the key gate: the caller decides whether this server may be sent the key.
        let (key, cert) = (token.clone(), Arc::new(crate::pairing::served_cert(&t.leaf_der, &t.root_pem)));
        let guessed = guessed.clone();
        app = app.route(
            "/__aio/pin-proof",
            axum::routing::post(move |ConnectInfo(Peer(from)): ConnectInfo<Peer>, body: axum::body::Bytes| {
                let (key, cert, guessed) = (key.clone(), cert.clone(), guessed.clone());
                async move {
                    match crate::pairing::answer_pin_proof(&body, &key, &cert) {
                        Ok(v) => crate::http::json(v).into_response(),
                        // A wrong tag is a guess at the key, like a wrong key.
                        Err((401, why)) => match unauthorized(&guessed, from.ip(), true, &why) {
                            r if r.status() == StatusCode::TOO_MANY_REQUESTS => r,
                            _ => (StatusCode::UNAUTHORIZED, crate::http::json(json!({ "error": why }))).into_response(),
                        },
                        Err((code, why)) => {
                            let code = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
                            (code, crate::http::json(json!({ "error": why }))).into_response()
                        }
                    }
                }
            })
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
        );
    }
    if let Some(a) = auth.clone() {
        app = app.merge(crate::auth::routes::router(Arc::new(crate::auth::routes::Doors::new(
            a,
            k.id,
            tls.is_some(),
            trust_proxy.clone(),
            http.mail.clone(),
            http.oidc.clone(),
        ))));
    }
    let key = Arc::new(crate::http::Key {
        token: token.clone(),
        cookie: format!("aio_key_{}", k.id),
        secure: tls.is_some(),
        trust: trust_proxy.clone(),
        auth,
        session_cookie: crate::auth::routes::cookie_name(k.id),
        page: page.clone(),
        guessed,
        users,
        ancestors: crate::security::frame_ancestors(&hosts),
        open,
        title: title.clone(),
    });
    app = crate::doorstep::routes(app, &title, aio_config::icon::hue(k.id));
    let http = Arc::new(http);
    app = app.fallback(move |ConnectInfo(Peer(from)): ConnectInfo<Peer>, req: axum::extract::Request| {
        let (http, key) = (http.clone(), key.clone());
        async move { crate::http::answer(&http, &key, req, from.ip()).await }
    });
    let hosts = hosts.into_iter().chain(crate::gate::machine_name()).collect();
    let guard = Arc::new(Guard { hosts, strict_origin: strict_origin && !local.ip().is_loopback(), trust_proxy, page });
    let app = app.layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
        let guard = guard.clone();
        async move { gated(&guard, req, next).await }
    }));
    match tls {
        // No Nagle: a small answer goes at once, never held for the
        // client's delayed ACK (a call's round trip 41 ms → 30 µs).
        None => {
            use axum::serve::ListenerExt;
            serve_http(listener.tap_io(|t| _ = t.set_nodelay(true)), app).await
        }
        #[cfg(feature = "tls")]
        Some(t) => serve_http(TlsListener::new(listener, t.server)?, app).await,
        #[cfg(not(feature = "tls"))]
        Some(t) => match t {},
    }
}

/// The largest snapshot `POST /__aio/snapshot` takes (aio's 10 MB).
const SNAPSHOT_MAX_BODY: usize = 10_000_000;

/// Who may read or replace the whole state: this machine's tools with the
/// app's key (`here`: loopback, not relayed), or an admin's session.
async fn snapshot_open(
    auth: Option<Arc<crate::auth::Auth>>,
    key: &str,
    headers: &axum::http::HeaderMap,
    query: &HashMap<String, String>,
    here: bool,
) -> bool {
    let shown = shown_key(headers, query).unwrap_or_default();
    if here && same(&shown, key) {
        return true;
    }
    let Some(a) = auth else { return false };
    tokio::task::spawn_blocking(move || live(&a, &shown).is_some_and(|s| s.role == "admin")).await.unwrap_or(false)
}

/// aio's `handleSnapshot`: `GET` the snapshot; `POST` one (with `X-AIO`,
/// aio's CSRF guard) to load it, `?force=1` past the cell-set check. The
/// status and the answer's text.
async fn snapshot_reply(
    h: &Raw,
    method: &axum::http::Method,
    x_aio: bool,
    q: &HashMap<String, String>,
    body: &[u8],
) -> (u16, String) {
    match *method {
        axum::http::Method::GET | axum::http::Method::HEAD => match h.export_snapshot() {
            Ok(v) => (200, v.to_string()),
            Err(e) => (500, format!("snapshot refused: {e}")),
        },
        axum::http::Method::POST if !x_aio => (403, "Missing X-AIO header".into()),
        axum::http::Method::POST => {
            let Ok(snap) = serde_json::from_slice::<Value>(body) else { return (400, "Invalid JSON".into()) };
            let (h, force) = (h.clone(), q.get("force").is_some_and(|f| f == "1"));
            match tokio::task::spawn_blocking(move || h.load_snapshot(&snap, force)).await {
                Ok(Ok(())) => (200, "OK".into()),
                Ok(Err(e)) => (400, format!("snapshot refused: {e}")),
                Err(e) => (500, format!("snapshot refused: {e}")),
            }
        }
        _ => (405, "Method Not Allowed".into()),
    }
}

/// `GET /__aio/metrics`: Prometheus text.
fn monitored(h: &Raw, started: std::time::Instant) -> String {
    let id = h.kind().id;
    let degraded = crate::health::degraded();
    let m = crate::health::Metrics {
        uptime_s: started.elapsed().as_secs(),
        memory: crate::health::memory(),
        clients: lock(clients()).values().filter(|c| c.cell == id).count(),
        calls: crate::log::calls(),
        broadcast: crate::link::broadcast(),
        cell: (id.into(), h.enabled(), h.failures()),
        up: crate::health::now(id)["status"] == "healthy",
        degraded: degraded.into_iter().map(|(n, e)| (n, e.failures)).collect(),
        gauges: crate::health::gauges(),
    };
    crate::health::prometheus(&m)
}

/// `GET /__aio/health`: what `health.json` says, now, and the served cell.
fn health_now(h: &Raw) -> Value {
    let id = h.kind().id;
    let mut d = crate::health::now(id);
    d["cell"] = json!({ "id": id, "enabled": h.enabled(), "failures": h.failures() });
    d
}

/// What [`crate::gate`] holds a server's requests to.
#[derive(Default)]
struct Guard {
    hosts: Vec<String>,
    /// `strict_origin`, on a server open beyond loopback.
    strict_origin: bool,
    trust_proxy: Option<String>,
    page: Arc<crate::security::Page>,
}

/// Every request passes [`crate::gate`] first; every answer gets its
/// headers. Behind a trusted proxy, the request's peer is the client.
async fn gated(
    guard: &Guard,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::extract::ConnectInfo;
    use axum::http::{HeaderValue, StatusCode, header};
    use axum::response::IntoResponse;
    static WARNED: AtomicBool = AtomicBool::new(false);
    let trust = guard.trust_proxy.as_deref();
    if let Some(ConnectInfo(Peer(peer))) = req.extensions().get::<ConnectInfo<Peer>>().copied() {
        if let Some(w) = crate::gate::proxy_warning(peer.ip(), req.headers(), trust)
            && !WARNED.swap(true, Ordering::Relaxed)
        {
            eprintln!("WARN  [aio] security: {w}");
        }
        let client = crate::gate::client(peer.ip(), req.headers(), trust);
        let from = std::net::SocketAddr::new(client, peer.port());
        req.extensions_mut().insert(ConnectInfo(Peer(from)));
        req.extensions_mut().insert(ConnectInfo(from));
    }
    let refused = {
        let head = |k: header::HeaderName| req.headers().get(k).and_then(|v| v.to_str().ok());
        // HTTP/1.1 names the host in `Host`; HTTP/2 in the URI's authority.
        let host = head(header::HOST).or_else(|| req.uri().authority().map(|a| a.as_str()));
        // A body may be raw bytes (aio's routes read any) when a bearer key
        // rides along: no cross-site form or script can set `Authorization`
        // without a CORS preflight nothing here answers. A cookie or nothing
        // still needs JSON (CSRF).
        let post = req.method() == axum::http::Method::POST && !crate::gate::bearer(req.headers());
        let upgrade = head(header::UPGRADE).is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
        let need_origin = guard.strict_origin && upgrade;
        let refused = crate::gate::refusal(
            host,
            head(header::ORIGIN),
            post,
            head(header::CONTENT_TYPE),
            &guard.hosts,
            need_origin,
        );
        // A form navigation reaches the app's HTTP, which gives it the shell or this 415.
        let path = req.uri().path();
        let nav = !crate::http::reserved(path) && crate::gate::navigation(req.headers());
        refused.filter(|(code, _)| !(*code == 415 && nav))
    };
    let mut res = match refused {
        Some((code, why)) => {
            eprintln!("WARN  [aio] sync: refused a request: {why}");
            (StatusCode::from_u16(code).unwrap_or(StatusCode::FORBIDDEN), crate::http::json(json!({ "error": why })))
                .into_response()
        }
        None => next.run(req.map(paced)).await,
    };
    // An answer that set its own (a served file's sandbox, a nonce) keeps it.
    for (k, v) in &guard.page.headers {
        if let Ok(v) = HeaderValue::from_str(v) {
            res.headers_mut().entry(*k).or_insert(v);
        }
    }
    res
}

/// `POST /__aio/pair`: `{pin}` (plain) or CPace messages `{cpace, …}`, as aio.
#[cfg(feature = "tls")]
fn pair_reply(
    pairing: &crate::pairing::Pairing,
    profile: &Value,
    fp: &[u8],
    from: std::net::IpAddr,
    body: &[u8],
) -> axum::response::Response {
    use crate::cpace;
    use crate::pairing::Refused;
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    let reply = |status: StatusCode, v: Value| {
        (status, [(header::CACHE_CONTROL, "no-store")], crate::http::json(v)).into_response()
    };
    let refused = |r: Refused| match r {
        Refused::Invalid => reply(
            StatusCode::UNAUTHORIZED,
            json!({ "error": "invalid or expired pairing code", "hint": "codes are single-use and expire after 3 minutes: ask for a new one" }),
        ),
        Refused::TooMany => {
            reply(StatusCode::TOO_MANY_REQUESTS, json!({ "error": "too many tries", "hint": "wait for a new code" }))
        }
        Refused::PakeOnly => reply(
            StatusCode::BAD_REQUEST,
            json!({ "error": "this app pairs by PAKE only and never accepts the code itself; the code sent is burnt: update the client, then ask for a new code", "pake": true }),
        ),
        Refused::Busy => reply(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "too many PAKE exchanges are open: try again in 30s" }),
        ),
        Refused::Unknown => reply(
            StatusCode::UNAUTHORIZED,
            json!({ "error": "this PAKE exchange is unknown or expired (30s): start pairing again" }),
        ),
    };
    let Ok(b) = serde_json::from_slice::<Value>(body) else {
        return reply(
            StatusCode::BAD_REQUEST,
            json!({ "error": "bad request", "hint": "send {\"pin\": \"123456\"} or a CPace message" }),
        );
    };
    let now = std::time::Instant::now();
    if b.get("cpace").is_none() {
        let Some(pin) = b["pin"].as_str() else {
            return reply(
                StatusCode::BAD_REQUEST,
                json!({ "error": "bad request", "hint": "send {\"pin\": \"123456\"}" }),
            );
        };
        return match pairing.check(pin, from, now) {
            Ok(()) => reply(StatusCode::OK, profile.clone()),
            Err(r) => refused(r),
        };
    }
    if b["cpace"] != cpace::SUITE {
        return reply(
            StatusCode::BAD_REQUEST,
            json!({ "error": format!("unknown PAKE suite {}: this app speaks {}", b["cpace"], cpace::SUITE), "pake": true }),
        );
    }
    if b.get("id").is_none() {
        let (Some(sid), Some(ya)) = (cpace::unb64::<16>(&b["sid"]), cpace::unb64::<32>(&b["Ya"])) else {
            return reply(
                StatusCode::BAD_REQUEST,
                json!({ "error": "PAKE message 1 is { cpace, sid, Ya }: sid 16 bytes and Ya 32 bytes, base64" }),
            );
        };
        return match pairing.offer(&sid, &ya, fp, from, now) {
            Ok(o) => reply(
                StatusCode::OK,
                json!({ "cpace": cpace::SUITE, "id": o.id, "Yb": cpace::b64(&o.yb), "ADb": cpace::b64(&o.adb) }),
            ),
            Err(r) => refused(r),
        };
    }
    let (Some(id), Some(ta)) = (b["id"].as_str(), cpace::unb64::<64>(&b["Ta"])) else {
        return reply(
            StatusCode::BAD_REQUEST,
            json!({ "error": "PAKE message 2 is { cpace, id, Ta }: Ta 64 bytes, base64" }),
        );
    };
    match pairing.confirm(id, &ta, from, now) {
        Ok(c) => reply(
            StatusCode::OK,
            json!({ "Tb": cpace::b64(&c.tb), "box": cpace::b64(&cpace::seal(&c.isk, &c.sid, &profile.to_string(), cpace::random())) }),
        ),
        Err(r) => refused(r),
    }
}

/// Who may read health and metrics: fail closed. They describe the app (its
/// cells, sizes, clients, errors), so they are never anonymous on the
/// network: the key (a bearer, or `?token=`), a live session, or a user
/// known by token. Anonymous only on this machine (`here`: loopback, not
/// relayed by a proxy) and only on an app without accounts or users (as
/// aio, whose per-user apps answer them to a signed-in user only), or on
/// one that is `[server] open` on purpose.
#[derive(Clone)]
struct Diagnostics {
    auth: Option<Arc<crate::auth::Auth>>,
    users: Option<crate::auth::Users>,
    key: Arc<String>,
    open: bool,
}

impl Diagnostics {
    async fn admits(
        &self,
        here: bool,
        headers: &axum::http::HeaderMap,
        query: &HashMap<String, String>,
        id: &str,
    ) -> bool {
        if (self.open || here) && self.auth.is_none() && self.users.is_none() {
            return true;
        }
        let shown = shown_key(headers, query).unwrap_or_default();
        if same(&shown, &self.key) {
            return true;
        }
        let session = crate::auth::routes::session_token(headers, id).unwrap_or(shown);
        match (&self.auth, &self.users) {
            (Some(a), u) => {
                let (a, u) = (a.clone(), u.clone());
                let known = move || live(&a, &session).is_some() || u.is_some_and(|u| u.who(&session).is_some());
                tokio::task::spawn_blocking(known).await.unwrap_or(false)
            }
            (None, Some(u)) => {
                let u = u.clone();
                tokio::task::spawn_blocking(move || u.who(&session).is_some()).await.unwrap_or(false)
            }
            (None, None) => false,
        }
    }
}

/// Who `token` is to `u`, asked off the async threads: an async resolver
/// may await what this runtime drives, so its thread is never held.
async fn who_off(u: Option<&crate::auth::Users>, token: Option<String>) -> Option<crate::auth::Session> {
    let (u, t) = (u?.clone(), token?);
    tokio::task::spawn_blocking(move || u.who(&t)).await.ok().flatten()
}

/// Returns once the session of `token` is over: re-checked on every account
/// change and every few seconds (expiry). The checks keep a used session alive.
async fn ended(a: Arc<crate::auth::Auth>, token: String) {
    let mut changes = a.changes();
    loop {
        tokio::select! {
            r = changes.changed() => if r.is_err() { return },
            () = tokio::time::sleep(DEAD) => {}
        }
        let (a, t) = (a.clone(), token.clone());
        if !tokio::task::spawn_blocking(move || live(&a, &t).is_some()).await.unwrap_or(false) {
            return;
        }
    }
}

/// Returns once `token` no longer resolves to `was`'s user and role (aio's
/// `users:`/`resolveUser` re-check): asked again every
/// [`crate::auth::USERS_RECHECK`] and on every change its resolver ticks. A
/// resolver that panics ends it (fail closed); one slower than
/// [`crate::auth::USERS_WAIT`] keeps the last verdict, is said, and is not
/// called again until it answers. A changed role for the same user is
/// `push`ed: its links see that role's view at once; without one (a tab)
/// it ends it, and the reconnect has the new role.
async fn users_ended(
    u: crate::auth::Users,
    token: String,
    mut was: crate::auth::Session,
    push: Option<crate::link::Push>,
) {
    let mut changes = u.changes();
    let mut asked: Option<tokio::task::JoinHandle<Option<crate::auth::Session>>> = None;
    loop {
        match changes.as_mut() {
            Some(c) => tokio::select! {
                r = c.changed() => if r.is_err() { changes = None },
                () = tokio::time::sleep(crate::auth::USERS_RECHECK) => {}
            },
            None => tokio::time::sleep(crate::auth::USERS_RECHECK).await,
        }
        let mut call = asked.take().unwrap_or_else(|| {
            let (u, t) = (u.clone(), token.clone());
            tokio::task::spawn_blocking(move || u.who(&t))
        });
        match tokio::time::timeout(crate::auth::USERS_WAIT, &mut call).await {
            Ok(Ok(Some(s))) if s.user == was.user && s.role == was.role => {}
            // Another role for the same user: its links see that role's view now (aio's push).
            Ok(Ok(Some(s))) if s.user == was.user && push.is_some() => {
                push.iter().for_each(|p| p.set(s.role.clone()));
                was = s;
            }
            Ok(_) => return,
            Err(_) => {
                eprintln!(
                    "WARN  [aio] auth: the users resolver has not answered in {:?}: its socket keeps its last verdict",
                    crate::auth::USERS_WAIT
                );
                asked = Some(call);
            }
        }
    }
}

/// Why `link` may not go out in the clear on `os` (pure): on a phone, a
/// key never crosses a network unencrypted (a phone roams onto networks
/// nobody vouches for), so a plain link with a key to anything but this
/// device is refused; pair (`ax pair`) for a pinned TLS link.
fn cleartext_refusal(os: &str, link: &Link) -> Option<String> {
    let (host, _) = crate::capabilities::host_port(&link.addr);
    let here = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    (os == "android" && link.root.is_none() && !link.token.is_empty() && !here).then(|| {
        format!(
            "sync: a link to {} would send its key in the clear (ws://), which a phone never does: pair with the \
             server (ax pair) for a TLS link pinned to its root",
            link.addr
        )
    })
}

pub use crate::config::Transport;

static TRANSPORT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// How this process's copies reach their servers from now on (`[client]
/// transport`; aio's `transport`): [`Transport::Auto`] (the default) a
/// WebSocket, plain HTTP requests when the upgrade doesn't get through;
/// `Ws` or `Poll` only that. A local door is always its socket.
pub fn set_transport(t: Transport) {
    TRANSPORT.store(t as u8, Ordering::Relaxed);
}

fn transport() -> Transport {
    match TRANSPORT.load(Ordering::Relaxed) {
        1 => Transport::Ws,
        2 => Transport::Poll,
        _ => Transport::Auto,
    }
}

/// Did a WebSocket fail as one blocked on the way does (a proxy that
/// answers the upgrade with an error, or cuts it), not as the server
/// refusing or not being there?
fn blocked(e: &std::io::Error) -> bool {
    use std::io::ErrorKind as K;
    !matches!(
        e.kind(),
        K::PermissionDenied
            | K::ConnectionRefused
            | K::TimedOut
            | K::AddrNotAvailable
            | K::HostUnreachable
            | K::NetworkUnreachable
    ) && !e.to_string().starts_with("refused (503)")
}

/// A new socket to `link`'s `/ws` (`wire2`: asking for every link on it); is
/// it the server's yes to that.
async fn socket(
    link: &Link,
    wire2: bool,
    scheme: &str,
    #[cfg(feature = "tls")] connector: Option<tokio_tungstenite::Connector>,
    #[cfg(not(feature = "tls"))] _: (),
) -> std::io::Result<(Ws, bool)> {
    let bad = |m: String| std::io::Error::other(m);
    let stream = tokio::net::TcpStream::connect(&link.addr).await?;
    let mut req = format!("{scheme}://{}/ws", link.addr).into_client_request().map_err(|e| bad(e.to_string()))?;
    // No key: none shown (an empty one would count as a wrong guess).
    if !link.token.is_empty() {
        req.headers_mut()
            .insert("authorization", format!("Bearer {}", link.token).parse().map_err(|_| bad("bad token".into()))?);
    }
    if wire2 {
        req.headers_mut().insert(WIRE_HEADER, axum::http::HeaderValue::from_static("2"));
        req.headers_mut().insert(crate::mux::HEADER, axum::http::HeaderValue::from_static("1"));
    }
    let cfg = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE));
    #[cfg(feature = "tls")]
    let r = tokio_tungstenite::client_async_tls_with_config(req, stream, Some(cfg), connector)
        .await
        .map(|(w, r)| (Box::new(w) as Ws, r));
    #[cfg(not(feature = "tls"))]
    let r =
        tokio_tungstenite::client_async_with_config(req, stream, Some(cfg)).await.map(|(w, r)| (Box::new(w) as Ws, r));
    match r {
        Ok((w, r)) => Ok((w, wire2 && r.headers().get(crate::mux::HEADER).is_some_and(|v| v == "1"))),
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status() == 401 => {
            Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, WrongKey))
        }
        Err(tokio_tungstenite::tungstenite::Error::Io(e)) => Err(e),
        // The server says why (a limit): pass its words on.
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => {
            let why = r.body().as_deref().and_then(|b| serde_json::from_slice::<Value>(b).ok());
            let why = why.as_ref().and_then(|v| v["error"].as_str()).unwrap_or(r.status().as_str()).to_string();
            Err(bad(format!("refused ({}): {why}", r.status().as_u16())))
        }
        Err(e) => Err(bad(e.to_string())),
    }
}

/// A WebSocket link's messages as a tool reads them ([`Live`]).
pub(crate) fn msgs(w: Ws) -> impl crate::live::Duplex {
    use crate::link::Msg;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    let out = |m: Msg| {
        futures_util::future::ready(Ok(match m {
            Msg::Text(t) => TMsg::text(t),
            Msg::Ping(p) => TMsg::Ping(p.into()),
            Msg::Pong(p) => TMsg::Pong(p.into()),
            Msg::Close(code, why) => TMsg::Close(Some(CloseFrame { code: code.into(), reason: why.into() })),
        }))
    };
    w.sink_map_err(std::io::Error::other).with(out).map(|r| match r.map_err(std::io::Error::other)? {
        TMsg::Text(t) => Ok(Msg::Text(t.as_str().into())),
        TMsg::Ping(p) => Ok(Msg::Ping(p.to_vec())),
        TMsg::Pong(p) => Ok(Msg::Pong(p.to_vec())),
        TMsg::Close(c) => {
            Ok(c.map_or(Msg::Close(1000, String::new()), |c| Msg::Close(c.code.into(), c.reason.as_str().into())))
        }
        TMsg::Binary(_) | TMsg::Frame(_) => {
            Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a tool's link carries no binary"))
        }
    })
}

/// `link`'s `/ws` over the network (`wire2`: as an aio-rs client, every
/// link to this server on one socket).
pub(crate) async fn network(link: &Link, wire2: bool) -> std::io::Result<Ws> {
    #[cfg(feature = "tls")]
    let connector = match &link.root {
        Some(pem) => Some(tokio_tungstenite::Connector::Rustls(crate::tls::client(pem)?)),
        None => None,
    };
    #[cfg(not(feature = "tls"))]
    if link.root.is_some() {
        return Err(crate::left_out("tls", "a link pinned to a root (wss)"));
    }
    #[cfg(not(feature = "tls"))]
    let connector = ();
    let scheme = if link.root.is_some() { "wss" } else { "ws" };
    if let Some(why) = cleartext_refusal(std::env::consts::OS, link) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, why));
    }
    crate::capabilities::check("sync", &link.addr)?;
    if !wire2 {
        return Ok(Box::pin(socket(link, false, scheme, connector)).await?.0);
    }
    // Every link to this server on one socket: a WebSocket, or polled.
    // Boxed: a handshake's future is large, and on a 1 MB stack (Windows'
    // main thread) a debug build's nested copies of it overflowed.
    let polled = Box::pin(async { Ok((crate::poll::dial(link).await?, true)) });
    match transport() {
        Transport::Ws => crate::mux::link(link, Box::pin(socket(link, true, scheme, connector))).await,
        Transport::Poll => crate::mux::link(link, polled).await,
        Transport::Auto => {
            let either = async {
                match Box::pin(socket(link, true, scheme, connector)).await {
                    // Refused, or nothing listens: polling would be too.
                    Err(e) if blocked(&e) => match polled.await {
                        Ok(w) => {
                            eprintln!(
                                "WARN  [aio] sync: {} took no WebSocket ({e}): its links go over plain HTTP",
                                link.addr
                            );
                            Ok(w)
                        }
                        Err(_) => Err(e),
                    },
                    r => r,
                }
            };
            crate::mux::link(link, Box::pin(either)).await
        }
    }
}

#[cfg(test)]
#[test]
fn a_pages_console_lines_are_cut_masked_and_paced() {
    use crate::log::Level;
    let body =
        br#"[{"level":"warn","msg":"low"},{"level":"log","msg":"a\u001b[2Jb"},{"msg":7},{"msg":"\u001b[31mred"}]"#;
    let got = page_entries(body);
    assert_eq!(got.len(), 3, "a line with no text is none");
    assert_eq!(got[0], (Level::Warn, "low".into()));
    assert!(!got[1].1.contains('\u{1b}') && !got[1].1.contains("\\x1b"), "no terminal escapes: {:?}", got[1]);
    assert_eq!(got[2].1, "[31mred", "no colour either: a page's line can't pass for the log's own");
    assert!(page_entries(b"not json").is_empty());
    let mut b = PageBudget::default();
    let t0 = std::time::Instant::now();
    assert_eq!(b.take(t0), None);
    let taken = (0..150).filter(|_| b.room()).count();
    assert_eq!(taken, PAGE_LINES_PER_SEC as usize);
    assert_eq!(b.take(t0 + std::time::Duration::from_millis(500)), None, "the same second");
    let said = b.take(t0 + std::time::Duration::from_secs(1)).unwrap();
    assert!(said.starts_with("50 page console lines were dropped"), "{said}");
    assert!(b.room(), "a new second");
}
