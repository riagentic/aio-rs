//! A tool's link to a served cell ([`Live`]): over the app's local door in
//! every native build, over the network with feature `server`. What
//! `ax state` and `ax call` use, and another app on this machine
//! ([`crate::peer`]).
// Public as `aio::sync::{Live, Link}` (features `server`, `peer`); without
// `server`, only its local-door part is used.
#![cfg_attr(not(server), allow(dead_code))]
use crate::link::Msg;
use crate::{Rejected, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;

/// `call_confirmed` waits this long for its reply (bounded, never forever).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// How long reaching a server may take (TCP, TLS, the upgrade or the first
/// poll): one that takes the connection and never answers fails the dial,
/// so a copy starts offline or tries again instead of waiting for good.
pub(crate) const DIAL: Duration = Duration::from_secs(15);

/// A link's messages: the door's frames, or a WebSocket's.
pub(crate) type Msgs = Box<dyn Duplex>;

pub(crate) trait Duplex:
    futures_util::Stream<Item = std::io::Result<Msg>> + futures_util::Sink<Msg, Error = std::io::Error> + Send + Unpin
{
}
impl<D> Duplex for D where
    D: futures_util::Stream<Item = std::io::Result<Msg>>
        + futures_util::Sink<Msg, Error = std::io::Error>
        + Send
        + Unpin
{
}

pub(crate) fn frame(v: &Value) -> Msg {
    Msg::Text(v.to_string())
}

/// The next JSON message (pings and pongs skipped).
pub(crate) async fn next(w: &mut Msgs) -> Option<Value> {
    loop {
        match w.next().await?.ok()? {
            Msg::Text(t) => return serde_json::from_str(&t).ok(),
            Msg::Ping(_) | Msg::Pong(_) => continue,
            Msg::Close(..) => return None,
        }
    }
}

/// The server's first message, its state: else its refusal, said.
pub(crate) fn first_state(first: Option<Value>) -> std::io::Result<Value> {
    let first = first.ok_or_else(|| std::io::Error::other("no answer"))?;
    if first["t"] != "state" {
        let kind =
            if first["skew"] == true { std::io::ErrorKind::Unsupported } else { std::io::ErrorKind::PermissionDenied };
        return Err(std::io::Error::new(kind, format!("refused: {}", first["why"].as_str().unwrap_or("?"))));
    }
    Ok(first)
}

/// `link`: its door's frames, or (feature `server`) its `/ws`, at most [`DIAL`].
async fn dial(link: &Link) -> std::io::Result<Msgs> {
    if !crate::door::is_door(&link.addr) {
        #[cfg(server)]
        return crate::sync::dial(link, true).await;
        #[cfg(not(server))]
        return Err(crate::left_out("server", "a link over the network"));
    }
    let f = tokio::time::timeout(DIAL, crate::door::dial(&link.addr)).await.map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("{} didn't answer in {} s", link.addr, DIAL.as_secs()),
        )
    })??;
    Ok(door_msgs(f))
}

/// The door's frames as a link's messages.
pub(crate) fn door_msgs(f: crate::door::Frames) -> Msgs {
    let w = f.with(|m: Msg| futures_util::future::ready(Ok::<_, std::io::Error>(crate::door::encode(m)))).map(|r| {
        let not = || std::io::Error::new(std::io::ErrorKind::InvalidData, "not a door frame");
        r.and_then(|b| crate::door::decode(&b).ok_or_else(not))
    });
    Box::new(w)
}

/// Connect and send `hello`; the link and the server's first message (its
/// state, with its `limits`).
async fn open_raw(link: &Link, hello: &Value) -> std::io::Result<(Msgs, Value)> {
    let mut w = dial(link).await?;
    w.send(frame(hello)).await?;
    let first = tokio::time::timeout(Duration::from_secs(15), next(&mut w)).await.ok().flatten();
    Ok((w, first_state(first)?))
}

/// Where a copy's server is, and how to trust it.
#[derive(Clone, Debug)]
pub struct Link {
    /// `host:port`, or a local door (`door`, `Link::door`).
    pub addr: String,
    /// The key to show; a local door needs none.
    pub token: String,
    /// The server's root (PEM) to pin: then the link is TLS, else plain.
    pub root: Option<String>,
}

impl Link {
    /// The local door of the running app `app`'s cell `cell` on this
    /// machine (`AIORT_DATA` followed, as the app does).
    pub fn door(app: &str, cell: &str) -> std::io::Result<Self> {
        let (data, _, _) = crate::paths::locate(app)?;
        Ok(Self { addr: crate::door::at(app, &data, cell)?, token: String::new(), root: None })
    }
}

/// `view` with patch message `m` applied; an error when its ops don't fit or
/// what they make isn't what the server has (its `digest`).
pub(crate) fn patched(mut view: Value, m: &Value) -> std::result::Result<Value, String> {
    let ops: Vec<crate::patch::Op> = serde_json::from_value(m["ops"].clone()).map_err(|_| "bad ops".to_string())?;
    crate::patch::apply(&mut view, &ops)?;
    match m["digest"].as_str() {
        Some(d) if d != crate::patch::digest(&view) => Err("the patched copy isn't the server's (digest)".into()),
        _ => Ok(view),
    }
}

/// A live, untyped look at a served cell, for tools and scripts that don't
/// know its type (`ax state`, `ax call`): the server's view as JSON, kept
/// current. Nothing is predicted or queued: a call waits for the server's
/// answer, and a link that drops says so at once.
pub struct Live {
    w: Msgs,
    version: u64,
    seq: u64,
    view: Value,
}

impl Live {
    /// Connect to `link`'s cell `cell` as `user`.
    pub async fn connect(link: &Link, cell: &str, user: &str) -> std::io::Result<Self> {
        Self::open(link, cell, user, false).await
    }

    /// `connect` to another app's local door as a peer ([`crate::peer`]).
    pub(crate) async fn peer(link: &Link, cell: &str, user: &str) -> std::io::Result<Self> {
        Self::open(link, cell, user, true).await
    }

    /// `connect` to a debug build's local door as the app's own server code
    /// (aio's `dispatch --as-server`): its calls are `By::System`'s, so a
    /// `before_call` that refuses users lets them in. `user` is who asked,
    /// for the app's log. A release build's door refuses it.
    pub async fn as_server(link: &Link, cell: &str, user: &str) -> std::io::Result<Self> {
        let hello = json!({ "t": "hello", "cell": cell, "tool": true, "user": user, "peer": false, "server": true });
        Ok(Self::of(open_raw(link, &hello).await?))
    }

    async fn open(link: &Link, cell: &str, user: &str, peer: bool) -> std::io::Result<Self> {
        let hello = json!({ "t": "hello", "cell": cell, "tool": true, "user": user, "peer": peer });
        Ok(Self::of(open_raw(link, &hello).await?))
    }

    fn of((w, first): (Msgs, Value)) -> Self {
        Self {
            w,
            version: first["v"].as_u64().unwrap_or(0),
            seq: first["seq"].as_u64().unwrap_or(0),
            view: first["state"].clone(),
        }
    }

    /// What this user may see of the state, as the server last sent it.
    pub fn view(&self) -> &Value {
        &self.view
    }

    /// The last server event in the view.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// The version of the cell the server runs.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Wait until the view changes.
    pub async fn changed(&mut self) -> std::io::Result<()> {
        loop {
            let m = self.next().await?;
            if self.take(&m).await? {
                return Ok(());
            }
        }
    }

    /// Call `method` with `args` (a JSON list; `null` for none) and wait for the answer (up
    /// to `CALL_TIMEOUT`); its change is in `view` by then.
    pub async fn call(&mut self, method: &str, args: Value) -> Result<Value> {
        let gone = |e: std::io::Error| Rejected::lost(format!("{method}: the link dropped ({e}); it may have run"));
        self.w
            .send(frame(&json!({ "t": "call", "method": method, "args": args })))
            .await
            .map_err(|e| gone(std::io::Error::other(e)))?;
        let answer = async {
            loop {
                let m = self.next().await?;
                if m["t"] == "reply" {
                    return Ok(m);
                }
                self.take(&m).await?;
            }
        };
        let mut m = tokio::time::timeout(CALL_TIMEOUT, answer)
            .await
            .map_err(|_| Rejected::new(format!("{method}: no answer in {CALL_TIMEOUT:?}")))?
            .map_err(gone)?;
        // An async method: its answer is its end, after its last await.
        if m["async"] == true {
            let wait = crate::effect::call_ceiling() + CALL_TIMEOUT;
            let end = async {
                loop {
                    let e = self.next().await?;
                    if e["t"] == "end" {
                        return Ok(e);
                    }
                    self.take(&e).await?;
                }
            };
            m = tokio::time::timeout(wait, end)
                .await
                .map_err(|_| Rejected::new(format!("{method}: no end in {wait:?} (it may still run)")))?
                .map_err(gone)?;
        }
        match m.get("err").and_then(Value::as_str) {
            Some(e) => Err(Rejected { why: e.into(), code: crate::Code::of(&m["code"]) }),
            None => Ok(m["ok"].clone()),
        }
    }

    /// Run the app's server function `name` with `args` (its arguments as
    /// a JSON list; `[]` or `null` for a `ServerFn<(), R>`) and wait for its
    /// answer, as long as a person is deciding on it, else up to
    /// `CALL_TIMEOUT` (`ax call --fn`). Typed, by its `ServerFn`:
    /// [`run_fn`](Self::run_fn).
    pub async fn run(&mut self, name: &str, args: Value) -> Result<Value> {
        let gone = |e: std::io::Error| Rejected::lost(format!("{name}: the link dropped ({e}); it may have run"));
        self.w
            .send(frame(&json!({ "t": "sfn", "id": 1, "name": name, "args": args })))
            .await
            .map_err(|e| gone(std::io::Error::other(e)))?;
        let mut held = false;
        loop {
            let next = tokio::time::timeout(CALL_TIMEOUT, self.next());
            let m = match next.await {
                Ok(m) => m.map_err(gone)?,
                Err(_) if held => continue,
                Err(_) => {
                    return Err(Rejected::new(format!("{name}: no answer in {CALL_TIMEOUT:?} (it may still run)")));
                }
            };
            match m["t"].as_str() {
                Some("sfnr") => {
                    return match m["err"].as_str() {
                        Some(e) => Err(Rejected { why: e.into(), code: crate::Code::of(&m["code"]) }),
                        None => Ok(m["ok"].clone()),
                    };
                }
                Some("sfnh") => held = m["hold"] == true,
                _ => _ = self.take(&m).await.map_err(gone)?,
            }
        }
    }

    /// [`run`](Self::run), typed by the function's [`crate::fns::ServerFn`]
    /// (as a `Remote`'s `run`): no name to misspell, and its arguments and
    /// answer are checked by the compiler.
    #[cfg(server)]
    pub async fn run_fn<A: serde::Serialize, R: serde::de::DeserializeOwned>(
        &mut self,
        f: crate::fns::ServerFn<A, R>,
        args: A,
    ) -> Result<R> {
        let name = f.name();
        let args = serde_json::to_value(args).map_err(|e| Rejected::new(format!("{name}: its arguments: {e}")))?;
        let got = self.run(name, args).await?;
        serde_json::from_value(got).map_err(|e| Rejected::new(format!("{name}: its answer: {e}")))
    }

    /// Time travel on the running cell (`cmd`: undo, redo, goto with `to`,
    /// pause, resume, where): where it is then (see `TRAVEL_STEPS`). Only on
    /// the app's local door.
    pub async fn travel(&mut self, cmd: &str, to: Option<u64>) -> Result<Value> {
        let gone = |e: std::io::Error| Rejected::lost(format!("{cmd}: the link dropped ({e})"));
        self.w
            .send(frame(&json!({ "t": "travel", "cmd": cmd, "to": to })))
            .await
            .map_err(|e| gone(std::io::Error::other(e)))?;
        loop {
            let m = self.next().await.map_err(gone)?;
            if m["t"] == "travel" {
                return match m["err"].as_str() {
                    Some(e) => Err(Rejected::new(e)),
                    None => Ok(m),
                };
            }
            self.take(&m).await.map_err(gone)?;
        }
    }

    /// The open links to the cell, oldest first: `{id, user, wire, from,
    /// since}` each. Only on the app's local door.
    pub async fn clients(&mut self) -> std::io::Result<Vec<Value>> {
        self.w.send(frame(&json!({ "t": "clients" }))).await.map_err(std::io::Error::other)?;
        loop {
            let m = self.next().await?;
            if m["t"] == "clients" {
                return match m["err"].as_str() {
                    Some(e) => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, e)),
                    None => Ok(m["list"].as_array().cloned().unwrap_or_default()),
                };
            }
            self.take(&m).await?;
        }
    }

    /// An operator message of the local door (`{"t":"load","state":…}`,
    /// `shape`, `at` with `to`, `cost`, `peer`) and its answer; the change
    /// it made is in `view` by then. Time travel is [`Self::travel`].
    pub async fn ask(&mut self, msg: Value) -> std::io::Result<Value> {
        self.w.send(frame(&msg)).await.map_err(std::io::Error::other)?;
        loop {
            let m = self.next().await?;
            if m["t"] == msg["t"] {
                return match m["err"].as_str() {
                    Some(e) => Err(std::io::Error::other(e.to_string())),
                    None => Ok(m["ok"].clone()),
                };
            }
            self.take(&m).await?;
        }
    }

    async fn next(&mut self) -> std::io::Result<Value> {
        next(&mut self.w)
            .await
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the app closed the link"))
    }

    /// Fold a state or patch into the view; did it change? A gap or a
    /// patch that doesn't fit asks for the full view (never a guess).
    async fn take(&mut self, m: &Value) -> std::io::Result<bool> {
        let before = self.seq;
        match m["t"].as_str() {
            Some("state") => {
                self.seq = m["seq"].as_u64().unwrap_or(0);
                let changed = self.view != m["state"];
                self.view = m["state"].clone();
                Ok(changed)
            }
            Some("patch") if m["seq"].as_u64() > Some(before) => {
                let view = (m["prev"].as_u64() == Some(before)).then(|| patched(self.view.clone(), m));
                let Some(Ok(view)) = view else {
                    self.w.send(frame(&json!({ "t": "resync" }))).await.map_err(std::io::Error::other)?;
                    return Ok(false);
                };
                self.seq = m["seq"].as_u64().unwrap_or(before);
                self.view = view;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}
