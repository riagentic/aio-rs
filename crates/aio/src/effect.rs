//! Effects: async I/O a method asks for. It starts only after the call
//! commits, and hands its result back as another method call, so the log
//! holds results, never I/O, and replay never repeats it.
use crate::{Cell, Handle};
use std::{future::Future, pin::Pin, time::Duration};

/// An effect's run. A page's I/O (its timers, `fetch`) is not `Send`: there the
/// effect runs on the page's one thread, so it needn't be.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Fut = Pin<Box<dyn Future<Output = ()> + Send>>;
#[cfg(target_arch = "wasm32")]
pub(crate) type Fut = Pin<Box<dyn Future<Output = ()>>>;

/// An effect's run: natively on its cell's handle, the cell's type erased
/// (the runtime that starts it is compiled once, not once per cell).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Run = Box<dyn FnOnce(crate::handle::Raw) -> Fut + Send>;
#[cfg(target_arch = "wasm32")]
pub(crate) type Run<T> = Box<dyn FnOnce(Handle<T>) -> Fut>;

/// `Send` natively; anything in a page (an effect's future).
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send> MaybeSend for T {}
#[cfg(target_arch = "wasm32")]
pub trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSend for T {}

/// How long each await of an async method may take by default, unless it is
/// `#[long]`: one that never settles is cut off (said in the log and a
/// report) and its later steps never run, its caller told, instead of
/// hanging forever. `[perf] call_ceiling` sets another ([`call_ceiling`]).
pub const CALL_CEILING: Duration = Duration::from_secs(30);

/// The app's await ceiling: `[perf] call_ceiling` (ms), else [`CALL_CEILING`];
/// in a page, always [`CALL_CEILING`].
pub fn call_ceiling() -> Duration {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::perf::ceiling();
    #[cfg(target_arch = "wasm32")]
    CALL_CEILING
}

/// aio's `call({ timeoutMs, retries })`: run `f`, each try cut off after
/// `timeout` (if set), and again up to `retries` more times while it fails;
/// the last failure if every try did.
pub async fn retry<R, E: std::fmt::Display, F: Future<Output = Result<R, E>>>(
    retries: u32,
    timeout: Option<Duration>,
    mut f: impl FnMut() -> F,
) -> crate::Result<R> {
    let mut left = retries;
    loop {
        let out = match timeout {
            Some(d) => match within(d, f()).await {
                Some(r) => r.map_err(|e| e.to_string()),
                None => Err(format!("timed out after {d:?}")),
            },
            None => f().await.map_err(|e| e.to_string()),
        };
        match out {
            Ok(r) => return Ok(r),
            Err(e) if left == 0 => return Err(crate::Rejected::new(e)),
            Err(_) => left -= 1,
        }
    }
}

/// Asked to stop: what [`blocking`] work checks between chunks.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, Default)]
pub struct Cancel(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(not(target_arch = "wasm32"))]
impl Cancel {
    /// Was it cancelled ([`cancel_blocking`], or the effect awaiting it
    /// aborted, timed out or dropped)? Stop soon, then.
    pub fn cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn set(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The effects running, by name, each counted (pure bookkeeping for [`busy`]).
#[cfg(not(target_arch = "wasm32"))]
static RUNNING: std::sync::Mutex<std::collections::BTreeMap<String, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// One effect running, counted in [`busy`] until dropped.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Running(String);

#[cfg(not(target_arch = "wasm32"))]
impl Running {
    pub(crate) fn new(name: String) -> Self {
        *RUNNING.lock().unwrap_or_else(|e| e.into_inner()).entry(name.clone()).or_default() += 1;
        Self(name)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Running {
    fn drop(&mut self) {
        let mut r = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = r.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                r.remove(&self.0);
            }
        }
    }
}

/// What this process is still doing (`ax wait --idle` asks it): each
/// effect running (`effect <cell>.<key>`), each [`blocking`] or
/// [`off_thread`] job (`blocking <key>`), and a commit its views are not
/// all told of yet; empty: nothing. Work an effect doesn't hold (a task
/// spawned on its own) is not seen. Native: a page has no door to ask it.
#[cfg(not(target_arch = "wasm32"))]
pub fn busy() -> Vec<String> {
    let mut out: Vec<String> = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
    out.extend(tokens().lock().unwrap_or_else(|e| e.into_inner()).keys().map(|k| format!("blocking {k}")));
    if crate::handle::TELLING.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        out.push("a commit its views are not all told of".into());
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
type Tokens = std::sync::Mutex<std::collections::HashMap<String, Vec<Cancel>>>;

#[cfg(not(target_arch = "wasm32"))]
fn tokens() -> &'static Tokens {
    static T: std::sync::OnceLock<Tokens> = std::sync::OnceLock::new();
    T.get_or_init(Default::default)
}

/// aio's `blocking(id, fn)`: run `f` on a worker thread (CPU work, a
/// directory walk, a sync-only API) and await its result, so the effect
/// holds no runtime thread. `f` gets a [`Cancel`] to check between chunks:
/// it is set by [`cancel_blocking`]`(key)` (aio's `blocking.cancel(id)`) and
/// when the effect awaiting it ends early (`cx.abort`, `Mode::Newest`, a
/// timeout, the app stopping). Cancelled, its answer is a refusal even if
/// `f` returned; a panic in `f` is one too.
#[cfg(not(target_arch = "wasm32"))]
pub async fn blocking<R: Send + 'static>(key: &str, f: impl FnOnce(&Cancel) -> R + Send + 'static) -> crate::Result<R> {
    /// Unlisted when done; dropped early, it cancels.
    struct Listed(String, Cancel);
    impl Drop for Listed {
        fn drop(&mut self) {
            self.1.set();
            let mut t = tokens().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(v) = t.get_mut(&self.0) {
                v.retain(|c| !std::sync::Arc::ptr_eq(&c.0, &(self.1).0));
                if v.is_empty() {
                    t.remove(&self.0);
                }
            }
        }
    }
    let c = Cancel::default();
    tokens().lock().unwrap_or_else(|e| e.into_inner()).entry(key.into()).or_default().push(c.clone());
    let listed = Listed(key.into(), c.clone());
    let worker = c.clone();
    let out = tokio::task::spawn_blocking(move || {
        /// This thread's work unlisted from [`cancelled`] however `f` ends.
        struct Clear;
        impl Drop for Clear {
            fn drop(&mut self) {
                CURRENT.with(|c| c.take());
            }
        }
        CURRENT.with(|c| c.replace(Some(worker.clone())));
        let _clear = Clear;
        f(&worker)
    })
    .await;
    let cancelled = c.cancelled();
    drop(listed);
    match out {
        _ if cancelled => Err(crate::Rejected::new(format!("blocking `{key}` was cancelled"))),
        Ok(r) => Ok(r),
        Err(e) => Err(crate::Rejected::new(format!("blocking `{key}` failed: {e}"))),
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// The [`Cancel`] of the [`blocking`] work this thread runs.
    static CURRENT: std::cell::RefCell<Option<Cancel>> = const { std::cell::RefCell::new(None) };
}

/// Was the [`off_thread`] or [`blocking`] work running on this thread
/// cancelled ([`cancel_blocking`], or the effect awaiting it aborted,
/// timed out or dropped)? An `off_thread` `fn` checks it between chunks,
/// as `blocking`'s work checks its [`Cancel`]. `false` off such work, and
/// in a page, where cancelled work is stopped at once (its worker ends).
pub fn cancelled() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return CURRENT.with(|c| c.borrow().as_ref().is_some_and(Cancel::cancelled));
    #[cfg(target_arch = "wasm32")]
    false
}

/// Cancel the [`blocking`] or [`off_thread`] work running under `key`:
/// how many were asked. In a page, [`off_thread`] work is stopped at once
/// (its worker ends).
pub fn cancel_blocking(key: &str) -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let t = tokens().lock().unwrap_or_else(|e| e.into_inner());
        t.get(key).map_or(0, |v| {
            v.iter().for_each(Cancel::set);
            v.len()
        })
    }
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    return crate::web::worker::cancel(key);
    #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
    {
        _ = key;
        0
    }
}

/// `f(input)` off the thread, on every target (aio's worker cells): on
/// the desktop, Android and a server as [`blocking`] (a worker thread);
/// in a web build in a Web Worker running the app's own module, so the
/// page stays responsive. `f` is a plain `fn` (it captures nothing: a
/// worker shares no memory with the page); its input and output cross as
/// JSON. A panic in `f` is a refusal; [`cancel_blocking`]`(key)`, or the
/// effect ending early, stops it: in a page at once (its worker ends),
/// natively when `f` next checks [`cancelled`] (its answer is a refusal
/// either way).
pub async fn off_thread<I, O>(key: &str, f: fn(I) -> O, input: I) -> crate::Result<O>
where
    I: serde::Serialize + serde::de::DeserializeOwned + Send + 'static,
    O: serde::Serialize + serde::de::DeserializeOwned + Send + 'static,
{
    #[cfg(not(target_arch = "wasm32"))]
    return blocking(key, move |_| f(input)).await;
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        let refused = |e: String| crate::Rejected::new(format!("blocking `{key}` failed: {e}"));
        let input = serde_json::to_vec(&input).map_err(|e| refused(e.to_string()))?;
        let out = crate::web::worker::run(key, runner::<I, O>, f as usize, input).await;
        let out = out.map_err(|e| match e.ends_with("was cancelled") {
            true => crate::Rejected::new(e),
            false => refused(e),
        })?;
        serde_json::from_slice(&out).map_err(|e| refused(e.to_string()))
    }
    #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
    {
        _ = key;
        Ok(f(input))
    }
}

/// In a worker: `f` (an `fn(I) -> O`'s table index) on `input` (JSON), its output as JSON.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn runner<I: serde::de::DeserializeOwned, O: serde::Serialize>(f: usize, input: &[u8]) -> Result<Vec<u8>, String> {
    // SAFETY: `f` is an `fn(I) -> O` of this module, taken by `off_thread::<I, O>`
    // in the page, which sent it with this runner of the same `I` and `O`.
    let f = unsafe { std::mem::transmute::<usize, fn(I) -> O>(f) };
    let input = serde_json::from_slice(input).map_err(|e| e.to_string())?;
    serde_json::to_vec(&f(input)).map_err(|e| e.to_string())
}

/// `f`'s output, unless `d` passes first: on tokio's clock natively, on the
/// page's timer in a browser.
pub(crate) async fn within<R>(d: Duration, f: impl Future<Output = R>) -> Option<R> {
    #[cfg(not(target_arch = "wasm32"))]
    return tokio::time::timeout(d, f).await.ok();
    #[cfg(target_arch = "wasm32")]
    {
        let late = std::pin::pin!(crate::web::sleep(d.as_millis().min(u32::MAX.into()) as u32));
        match futures_util::future::select(std::pin::pin!(f), late).await {
            futures_util::future::Either::Left((r, _)) => Some(r),
            futures_util::future::Either::Right(_) => None,
        }
    }
}

/// Two effects with the same key, the second starting while the first runs:
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// the second waits for the first (nothing lost, nothing cancelled).
    #[default]
    Queue,
    /// the first is cancelled (search as you type).
    Newest,
    /// the second is skipped (a refresh already running); its caller may
    /// wait for the first with `Handle::done` and read what it left.
    First,
}

/// Asked by `Cx::abort`: stop the running effects with this key.
pub(crate) struct Abort(pub String);

/// The key of effect `name` run for `args`: `scan` for `"/a"` and for `"/b"`
/// then neither cancel, skip nor wait for each other.
pub fn key(name: &str, args: &impl serde::Serialize) -> crate::Result<String> {
    // Written as `Value`'s `{}` writes it, without its `{:#}` (pretty) half
    // linked into every app.
    let args = serde_json::to_string(&crate::json(args)?).map_err(|e| crate::Rejected::new(e.to_string()))?;
    Ok(format!("{name}:{args}"))
}

/// Async work a call asks for, keyed: it starts once the call commits,
/// and only when handed to `cx.run`. One built and dropped never runs, so
/// the compiler warns:
///
/// ```compile_fail
/// #![deny(unused_must_use)]
/// use aio::prelude::*;
/// #[cell]
/// pub struct S { n: u32 }
/// #[methods]
/// impl S {
///     pub fn go(&mut self) { Effect::new("k", |_: Handle<S>| async {}); }
/// }
/// # fn main() {}
/// ```
/// ```
/// #![deny(unused_must_use)]
/// use aio::prelude::*;
/// #[cell]
/// pub struct S { n: u32 }
/// #[methods]
/// impl S {
///     pub fn go(&mut self, cx: &Cx) { cx.run(Effect::new("k", |_: Handle<S>| async {})); }
/// }
/// # fn main() {}
/// ```
#[must_use = "an effect runs only when handed to `cx.run(..)`"]
pub struct Effect<T: Cell> {
    pub(crate) key: String,
    pub(crate) mode: Mode,
    pub(crate) timeout: Option<Duration>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) run: Run,
    #[cfg(not(target_arch = "wasm32"))]
    cell: std::marker::PhantomData<T>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) run: Run<T>,
}

/// An effect as a call hands it to the runtime, its cell's type erased.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Erased {
    /// Its cell's type: an effect of another cell is never started on this one.
    pub cell: std::any::TypeId,
    pub key: String,
    pub mode: Mode,
    pub timeout: Option<Duration>,
    pub run: Run,
}

impl<T: Cell> Effect<T> {
    /// `Effect::new("fetch", move |h| async move { let r = get(url).await; _ = h.fetched(r); })`
    pub fn new<F>(key: &str, f: impl FnOnce(Handle<T>) -> F + MaybeSend + 'static) -> Self
    where
        F: Future<Output = ()> + MaybeSend + 'static,
    {
        // `f` itself runs in the task, not as the runtime starts it (under
        // the cell's locks): code before its future may use the cell.
        #[cfg(not(target_arch = "wasm32"))]
        let run: Run = Box::new(move |h| Box::pin(async move { f(Handle::of(h)).await }));
        #[cfg(target_arch = "wasm32")]
        let run: Run<T> = Box::new(move |h| Box::pin(f(h)));
        Self {
            key: key.into(),
            mode: Mode::Queue,
            timeout: None,
            run,
            #[cfg(not(target_arch = "wasm32"))]
            cell: std::marker::PhantomData,
        }
    }

    /// As a call's [`crate::cx::Asks`] hold it.
    pub(crate) fn asked(self) -> crate::cx::Asked {
        #[cfg(not(target_arch = "wasm32"))]
        let me = Erased {
            cell: std::any::TypeId::of::<T>(),
            key: self.key,
            mode: self.mode,
            timeout: self.timeout,
            run: self.run,
        };
        #[cfg(target_arch = "wasm32")]
        let me = self;
        Box::new(me)
    }

    pub fn mode(mut self, m: Mode) -> Self {
        self.mode = m;
        self
    }

    /// Key it by `args` too (see `key`).
    pub fn per(mut self, args: &impl serde::Serialize) -> crate::Result<Self> {
        self.key = key(&self.key, args)?;
        Ok(self)
    }

    /// Cancel it if it runs longer than `d`.
    pub fn timeout(mut self, d: Duration) -> Self {
        self.timeout = Some(d);
        self
    }
}
