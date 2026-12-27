//! The call context: the only way a method sees the outside world. Live, it
//! records each id and random number it hands out; on replay it hands back
//! the recorded ones, so a replayed event computes the same state.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{any::Any, cell::RefCell, sync::Arc};
use uuid::Uuid;

/// Who caused an event.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "lowercase")]
pub enum By {
    #[default]
    System,
    User(String),
    Agent(String),
    Schedule(String),
    Effect(String),
    Test,
}

/// What a call read from the outside world, saved with its event.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inputs {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rands: Vec<u64>,
    /// The caller's role, when the method read it ([`Cx::role`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// When the call was made, when the method read it ([`Cx::made`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<i64>,
}

impl Inputs {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.rands.is_empty() && self.role.is_none() && self.made.is_none()
    }
}

/// A synced call's id: a UUIDv7 made by the client. Its time bounds it: one
/// from a clock far ahead, or older than the kept call ids, is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op(Uuid);

impl Default for Op {
    fn default() -> Self {
        Self::new()
    }
}

impl Op {
    /// Calls made offline may wait this long before the server refuses them.
    pub const MAX_AGE_MS: i64 = 30 * 86_400_000;
    /// A client clock at most this far ahead is accepted.
    pub const MAX_AHEAD_MS: i64 = 5 * 60_000;

    pub fn new() -> Self {
        Self(crate::uuid_v7())
    }

    pub fn ms(&self) -> i64 {
        self.0.get_timestamp().map_or(0, |t| {
            let (s, n) = t.to_unix();
            (s as i64) * 1000 + i64::from(n / 1_000_000)
        })
    }

    pub fn parse(text: &str) -> Option<Self> {
        Uuid::parse_str(text).ok().filter(|u| u.get_version_num() == 7).map(Self)
    }

    /// Parse and check against the server's clock `now`.
    pub fn check(text: &str, now: i64) -> Result<Self, String> {
        let op = Self::parse(text).ok_or("a call id must be a UUIDv7")?;
        if op.ms() > now + Self::MAX_AHEAD_MS {
            return Err(format!(
                "this device's clock is {} s ahead of the server's: fix the clock",
                (op.ms() - now + 500) / 1000
            ));
        }
        if op.ms() < now - Self::MAX_AGE_MS {
            return Err("this call waited offline too long (over 30 days)".into());
        }
        Ok(op)
    }
}

impl std::fmt::Display for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

struct Derive {
    seed: [u8; 32],
    ms: u64,
}

impl Derive {
    fn new(cell: &str, by: &By, op: &Op) -> Self {
        let by = serde_json::to_string(by).unwrap_or_default();
        let seed = crate::sha256::Sha256::digest(format!("aio-ids\0{cell}\0{by}\0{op}").as_bytes());
        Self { seed, ms: u64::try_from(op.ms()).unwrap_or(0) }
    }

    /// The `n`th id: a UUIDv7 at the call's time, its other bits hashed.
    fn id(&self, n: usize) -> Uuid {
        let mut ctx = crate::sha256::Sha256::new();
        ctx.update(self.seed);
        ctx.update((n as u64).to_le_bytes());
        let h = ctx.finalize();
        let bits: [u8; 10] = h[..10].try_into().expect("10 bytes");
        uuid::Builder::from_unix_timestamp_millis(self.ms, &bits).into_uuid()
    }
}

/// A schedule change asked for by a method; saved with its event.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Set { key: String, due: i64, every: Option<i64>, cron: Option<String>, method: String, args: Value },
    Cancel(String),
}

/// When a schedule that was due at `due` (repeating every `every` ms, or on
/// `cron`) runs next, once it fired at `now` (pure): its next slot after
/// `now`, so missed slots fire once, not one by one; `None`: a one-shot,
/// done.
pub(crate) fn next_run(due: i64, every: Option<i64>, cron: Option<&str>, now: i64) -> Option<i64> {
    if let Some(next) = cron.and_then(|c| crate::cron::Cron::parse(c).ok()?.next(now.max(due))) {
        return Some(next);
    }
    every.map(|ms| if due.saturating_add(ms) <= now { now.saturating_add(ms) } else { due.saturating_add(ms) })
}

/// One thing a call asks for after it commits (an effect, an abort, a
/// tell); in a page an effect needn't be `Send` (`effect::Fut`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Asked = Box<dyn Any + Send>;
#[cfg(target_arch = "wasm32")]
pub(crate) type Asked = Box<dyn Any>;

/// What a live call asked for besides its state change.
#[derive(Default)]
pub(crate) struct Asks {
    pub inputs: Inputs,
    pub effects: Vec<Asked>,
    pub plans: Vec<Plan>,
    /// The caller's id for this call, kept so a re-sent call applies once.
    pub op: Option<String>,
    /// An async method's part: its continuation's place in `effects`, if it
    /// awaits; whether it ended; a transaction's publish asked for ([`Cx::commit`]).
    pub then: Option<usize>,
    pub ended: bool,
    pub publish: Option<i64>,
    /// The past goes once this call commits ([`Cx::erase_history`]).
    pub erase: bool,
}

pub struct Cx {
    at: i64,
    by: By,
    /// The network caller, and their role now (accounts on), as the gate proved it.
    who: Option<crate::Caller>,
    /// Where the network call came from, for [`crate::before_call`] alone.
    from: Option<Arc<crate::Request>>,
    replay: Option<Inputs>,
    /// A synced call's ids come from its call id (`derive_ids`), not chance.
    derive: Option<Derive>,
    used: RefCell<Inputs>,
    effects: RefCell<Vec<Asked>>,
    plans: RefCell<Vec<Plan>>,
    /// Where this async call's end goes ([`crate::Answer`]).
    reply: Option<crate::answer::Reply>,
    /// An async method's part: where its continuation is in `effects`, and
    /// whether it ended (returned its answer).
    then: std::cell::Cell<Option<usize>>,
    ended: std::cell::Cell<bool>,
    /// A transaction's part asked to publish what it wrote so far, at most
    /// once per this many ms (`commit`, `commit_every`).
    publish: std::cell::Cell<Option<i64>>,
    /// The cell's committed state now, when a transaction's part runs on its own copy.
    live: Option<Arc<dyn Any + Send + Sync>>,
    /// [`Cx::erase_history`] was asked.
    erase: std::cell::Cell<bool>,
}

impl Cx {
    pub(crate) fn live(at: i64, by: &By) -> Self {
        Self {
            at,
            by: by.clone(),
            who: None,
            from: None,
            replay: None,
            derive: None,
            used: RefCell::default(),
            effects: RefCell::default(),
            plans: RefCell::default(),
            reply: None,
            then: Default::default(),
            ended: Default::default(),
            publish: Default::default(),
            live: None,
            erase: Default::default(),
        }
    }

    /// A transaction's part: `live` is the cell's committed state now.
    pub(crate) fn with_live(self, live: Arc<dyn Any + Send + Sync>) -> Self {
        Self { live: Some(live), ..self }
    }

    /// The cell's committed state now (aio's `s.$live`). In a
    /// `#[cell(transaction)]` cell's async method, `self` is the state as
    /// it was when the method was called, with its own writes; this is what
    /// other calls committed since. Elsewhere it is the state before this
    /// call. What is written goes to `self`, never here.
    pub fn live_state<T: crate::Cell>(&self) -> Option<Arc<T>> {
        self.live.clone()?.downcast().ok()
    }

    /// Once this call commits, the cell's past is erased from disk: its
    /// logged calls with their arguments, its older snapshots and the good
    /// copy beside the file. What the state holds now stays. For "clear
    /// history", "delete my data": removing from the state alone leaves it in
    /// the log. Time travel then starts here. Not in a joint commit
    /// (`aio::transaction`) or for a cell with `#[transient]` values set: the
    /// log says why nothing was erased.
    pub fn erase_history(&self) {
        self.erase.set(true);
    }

    /// In a `#[cell(transaction)]` cell's async method: publish what it
    /// wrote so far at the end of this part, as one commit (aio's
    /// `s.$commit()`, a spinner before a long await); its reads go on from
    /// the state then. Elsewhere every part commits anyway.
    pub fn commit(&self) {
        self.publish.set(Some(0));
    }

    /// [`Self::commit`], at most once per `ms` (aio's `s.$commit(ms)`, a
    /// progress bar out of a loop): the first always publishes.
    pub fn commit_every(&self, ms: i64) {
        self.publish.set(Some(ms.max(0)));
    }

    /// An async method's part goes on after `effect` (its await).
    #[doc(hidden)]
    pub fn then<T: crate::Cell>(&self, effect: crate::Effect<T>) {
        #[cfg(not(target_arch = "wasm32"))]
        let effect = crate::Effect { reply: self.reply(), ..effect };
        let mut es = self.effects.borrow_mut();
        self.then.set(Some(es.len()));
        es.push(effect.asked());
    }

    /// A call whose end goes to `reply` (an async method's caller waits).
    pub(crate) fn with_reply(self, reply: Option<crate::answer::Reply>) -> Self {
        Self { reply, ..self }
    }

    /// Where this call's end goes, for the effect that resumes it; never on replay.
    #[doc(hidden)]
    pub fn reply(&self) -> Option<crate::answer::Reply> {
        self.reply.clone().filter(|_| self.replay.is_none())
    }

    /// Send `piece` to this call's caller now, before its answer (aio's
    /// `emitChunk`: chat tokens, progress): `Ok(true)` when it streams the
    /// call (`crate::sync::Remote::stream`) and keeps up; `Ok(false)` for
    /// any other caller (a plain call, the app's own UI, a schedule, a
    /// `#[mode(first)]` join, a `#[ttl]` answer) or a piece dropped for a
    /// slow one. A piece over 1 MiB is refused, for every caller.
    pub fn part(&self, piece: impl Serialize) -> crate::Result<bool> {
        let v = serde_json::to_value(piece).map_err(|e| crate::Rejected::new(format!("a piece isn't JSON: {e}")))?;
        let n = v.to_string().len();
        crate::ensure!(
            n <= crate::answer::PART_MAX,
            "a piece of {n} bytes: one is at most 1 MiB (bytes go through blobs)"
        );
        Ok(self.reply().is_some_and(|r| r.part(v)))
    }

    /// Where this call's pieces go from the work it awaits (aio's
    /// `emitChunk` from anywhere in the call): `let tx = cx.parts();
    /// let r = run(tx).await?;`, `tx.send(token)` in `run` going to the
    /// caller at once, in order, before the answer. Its rules are
    /// [`Self::part`]'s; once the call has answered, `send` is `false`.
    /// Pieces are never logged (nor are `cx.part`'s): only the call's
    /// arguments and what its awaits gave are, unless it is `#[redact]`.
    pub fn parts(&self) -> crate::Parts {
        self.reply().map(|r| r.parts()).unwrap_or_default()
    }

    /// An async method ended with `v`: sent to its caller once the call
    /// commits, and kept for its `#[ttl]`.
    pub(crate) fn answer(&self, value: Value, ttl: Option<(String, i64)>) {
        self.ended.set(true);
        let reply = self.reply();
        if self.replay.is_none() && (reply.is_some() || ttl.is_some()) {
            self.effects.borrow_mut().push(Box::new(crate::answer::Answered { reply, value, ttl }));
        }
    }

    /// A synced call `op` by `by`: its ids are derived, so the client that
    /// predicts it and the server that runs it make the same ones, and no
    /// client can choose them (and so overwrite another's row).
    pub(crate) fn synced(at: i64, cell: &str, by: &By, op: &Op) -> Self {
        Self { derive: Some(Derive::new(cell, by, op)), ..Self::live(at, by) }
    }

    /// On replay, effects and schedule changes are dropped: their results
    /// and rows were saved when the event first ran.
    pub(crate) fn replay(at: i64, inputs: Inputs, by: &By) -> Self {
        Self { replay: Some(inputs), ..Self::live(at, by) }
    }

    /// The call made by this network caller, from `from`.
    pub(crate) fn with_who(self, who: Option<&crate::Caller>, from: Option<&Arc<crate::Request>>) -> Self {
        Self { who: who.cloned(), from: from.cloned(), ..self }
    }

    /// Where the network call came from, unrecorded: for [`crate::before_call`].
    pub(crate) fn request(&self) -> Option<&crate::Request> {
        self.from.as_deref()
    }

    /// [`Self::request`], to hand on (a parked call).
    pub(crate) fn from(&self) -> Option<&Arc<crate::Request>> {
        self.from.as_ref()
    }

    /// The network caller, unrecorded: for [`crate::before_call`] and the
    /// `#[ttl]` answers kept per caller, never the method.
    pub(crate) fn caller(&self) -> Option<&crate::Caller> {
        self.who.as_ref()
    }

    /// The role, unrecorded: for [`crate::before_call`], never the method.
    pub(crate) fn caller_role(&self) -> Option<&str> {
        self.who.as_ref()?.role.as_deref()
    }

    pub(crate) fn into_asks(self) -> Asks {
        Asks {
            inputs: self.used.into_inner(),
            effects: self.effects.into_inner(),
            plans: self.plans.into_inner(),
            op: None,
            then: self.then.get(),
            ended: self.ended.get(),
            publish: self.publish.get(),
            erase: self.erase.get(),
        }
    }

    /// Start an effect after this call commits (never if it is refused).
    pub fn run<T: crate::Cell>(&self, effect: crate::Effect<T>) {
        self.effects.borrow_mut().push(effect.asked());
    }

    /// Tell the people using the app `t` after this call commits (aio
    /// `notify()`, `appIcon()`): shown by this cell's window and every synced
    /// client's ([`crate::tell`]). A blank notification is refused here.
    /// A notification goes to every connected user: raised in a user's call
    /// (one person's news), it is said once per app, as aio does.
    pub fn tell(&self, t: crate::tell::Tell) -> crate::Result {
        t.check()?;
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if matches!(t, crate::tell::Tell::Notify { .. })
            && let By::User(u) = self.by()
            && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            let msg = format!(
                "a notification raised in {u}'s call is shown to every connected user, not only {u}: keep one \
                 user's data out of its title and body (show it through their own state instead)"
            );
            eprintln!("WARN  [aio] {msg}");
            #[cfg(not(target_arch = "wasm32"))]
            crate::report::say("tell:every-user", &msg, crate::report::Severity::Warn);
        }
        self.effects.borrow_mut().push(Box::new(t));
        Ok(())
    }

    /// Stop the running and queued effects with this key after this call
    /// commits (a cancel button, or a call that makes their work moot):
    /// their tasks are dropped at their next await, so they call back
    /// nothing; one not started yet (held by `TestCells`) never starts.
    pub fn abort(&self, key: &str) {
        self.effects.borrow_mut().push(Box::new(crate::effect::Abort(key.into())));
    }

    /// Call `method(args)` once, `ms` from now. The same key replaces
    /// (debounce, autosave, retry). In every schedule, a `method` the cell
    /// doesn't have refuses the call that sets it.
    pub fn after(&self, key: &str, ms: i64, method: &str, args: impl Serialize) -> crate::Result {
        self.plan(key, self.at.saturating_add(ms.max(0)), None, method, args)
    }

    /// Call `method(args)` every `ms`, first `ms` from now. Runs missed while
    /// the app was off fire once.
    pub fn every(&self, key: &str, ms: i64, method: &str, args: impl Serialize) -> crate::Result {
        crate::ensure!(ms > 0, "schedule `{key}`: interval must be > 0");
        self.plan(key, self.at.saturating_add(ms), Some(ms), method, args)
    }

    /// Call `method(args)` at `at` (ms since the epoch).
    pub fn at(&self, key: &str, at: i64, method: &str, args: impl Serialize) -> crate::Result {
        self.plan(key, at, None, method, args)
    }

    /// Call `method(args)` on a cron schedule (`"0 9 * * 1"`: Mondays at 9),
    /// in UTC as aio, or local time with `[app] tz = "local"` (`aio::cron`
    /// has the clock rules).
    pub fn cron(&self, key: &str, expr: &str, method: &str, args: impl Serialize) -> crate::Result {
        let c = crate::cron::Cron::parse(expr).map_err(crate::Rejected::new)?;
        let due = c.next(self.at).ok_or_else(|| crate::Rejected::new(format!("cron `{expr}` never runs")))?;
        let args = crate::json(&args)?;
        let (key, method, cron) = (key.into(), method.into(), Some(expr.into()));
        self.plans.borrow_mut().push(Plan::Set { key, due, every: None, cron, method, args });
        Ok(())
    }

    /// aio's `schedule.backoff` / `poll`: `method(args)` once, after
    /// [`Backoff::ms`] for this `attempt`: a retry, or a poll, that waits
    /// longer each time. The same key replaces.
    pub fn backoff(&self, key: &str, attempt: u32, b: Backoff, method: &str, args: impl Serialize) -> crate::Result {
        self.after(key, b.ms(attempt), method, args)
    }

    /// Schedules of this cell that call a method of cell `O` (aio's
    /// `schedule.after(id, ms, other.method.action())`): kept and cancelled
    /// by key with this cell's own, fired on `O` by the app's cells
    /// ([`crate::Cells::start`], `TestCells`). A `method` `O` doesn't have
    /// refuses here.
    pub fn on<O: crate::Cell>(&self) -> On<'_> {
        On { cx: self, cell: O::ID, methods: O::METHODS }
    }

    /// Drop this cell's schedule `key` (set by `after`, `every`, `at`,
    /// `cron`, `backoff` or `on`) when this call commits; none by that key
    /// is fine. Running effects are [`Self::abort`]'s.
    pub fn cancel(&self, key: &str) {
        self.plans.borrow_mut().push(Plan::Cancel(key.into()));
    }

    fn plan(&self, key: &str, due: i64, every: Option<i64>, method: &str, args: impl Serialize) -> crate::Result {
        let args = crate::json(&args)?;
        self.plans.borrow_mut().push(Plan::Set {
            key: key.into(),
            due,
            every,
            cron: None,
            method: method.into(),
            args,
        });
        Ok(())
    }

    /// Who made this call: on a synced server, the signed-in user (with
    /// accounts on, proven by their session, never what a client says).
    /// Saved with the event, so replay sees the same caller.
    pub fn by(&self) -> &By {
        &self.by
    }

    /// The caller's role (aio's `auth.role`): with accounts on, the signed-in
    /// user's role at this call, read from the account, never what a client
    /// says; `None` for the app's own calls, a key holder and the door.
    /// Saved with the event once read, so replay sees the same role.
    pub fn role(&self) -> Option<&str> {
        let role = self.replay.as_ref().map_or(self.caller_role(), |r| r.role.as_deref());
        self.used.borrow_mut().role = role.map(Into::into);
        role
    }

    /// The call's time, in ms since the Unix epoch: one value per call.
    pub fn now(&self) -> i64 {
        self.at
    }

    /// When the call was made, in ms since the Unix epoch: a synced call's
    /// on the device that made it (its id's time; a clock more than
    /// `Op::MAX_AHEAD_MS` ahead of the server's is refused), else
    /// [`Self::now`]. Where aio orders edits by its hybrid logical clock, a
    /// method that wants the later of two edits made offline to win (by
    /// when it was made, not when it reached the server) compares this.
    /// Saved with the event once read, so replay sees the same.
    pub fn made(&self) -> i64 {
        let made = match (&self.replay, &self.derive) {
            (Some(r), _) => r.made.unwrap_or(self.at),
            (None, Some(d)) => i64::try_from(d.ms).unwrap_or(self.at),
            (None, None) => self.at,
        };
        self.used.borrow_mut().made = Some(made);
        made
    }

    /// A new UUIDv7.
    pub fn id(&self) -> Uuid {
        let mut u = self.used.borrow_mut();
        let n = u.ids.len();
        let id = self.replay.as_ref().and_then(|r| r.ids.get(n).copied()).unwrap_or_else(|| match &self.derive {
            Some(d) => d.id(n),
            None => crate::uuid_v7(),
        });
        u.ids.push(id);
        id
    }

    /// A random number.
    pub fn rand(&self) -> u64 {
        let mut u = self.used.borrow_mut();
        let n = self
            .replay
            .as_ref()
            .and_then(|r| r.rands.get(u.rands.len()).copied())
            .unwrap_or_else(|| crate::uuid_v4().as_u64_pair().0);
        u.rands.push(n);
        n
    }
}

/// Schedules on another cell ([`Cx::on`]).
pub struct On<'a> {
    cx: &'a Cx,
    cell: &'static str,
    methods: &'static [&'static str],
}

impl On<'_> {
    fn method(&self, key: &str, method: &str) -> crate::Result<String> {
        crate::ensure!(
            self.methods.contains(&method),
            "schedule `{key}`: {} has no method `{method}` (its methods: {})",
            self.cell,
            self.methods.join(", ")
        );
        Ok(format!("{}:{method}", self.cell))
    }

    /// [`Cx::after`] on the other cell.
    pub fn after(&self, key: &str, ms: i64, method: &str, args: impl Serialize) -> crate::Result {
        self.cx.after(key, ms, &self.method(key, method)?, args)
    }

    /// [`Cx::every`] on the other cell.
    pub fn every(&self, key: &str, ms: i64, method: &str, args: impl Serialize) -> crate::Result {
        self.cx.every(key, ms, &self.method(key, method)?, args)
    }

    /// [`Cx::at`] on the other cell.
    pub fn at(&self, key: &str, at: i64, method: &str, args: impl Serialize) -> crate::Result {
        self.cx.at(key, at, &self.method(key, method)?, args)
    }

    /// [`Cx::cron`] on the other cell.
    pub fn cron(&self, key: &str, expr: &str, method: &str, args: impl Serialize) -> crate::Result {
        self.cx.cron(key, expr, &self.method(key, method)?, args)
    }
}

/// How long a retry waits: `base · factorᵃᵗᵗᵉᵐᵖᵗ` ms, at most `max` (aio:
/// `backoff` doubles, `poll` keeps its interval: `factor` 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backoff {
    pub base: i64,
    pub factor: f64,
    pub max: i64,
}

impl Backoff {
    /// Doubling from `base` ms, at most an hour.
    pub fn from(base: i64) -> Self {
        Self { base, factor: 2.0, max: 3_600_000 }
    }

    /// The wait before try `attempt` (0: the first), in ms (at least 1).
    pub fn ms(self, attempt: u32) -> i64 {
        let ms = self.base.max(1) as f64 * self.factor.max(1.0).powi(attempt.min(1024) as i32);
        (ms.min(self.max.max(1) as f64).round() as i64).max(1)
    }
}
