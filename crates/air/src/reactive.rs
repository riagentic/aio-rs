//! The reactive core: signals, effects and the owners that dispose them.
//! aio's AIR signal core (`aio/src/state/signal.ts`) in Rust: a read inside
//! an effect subscribes it (`_trackStart`/`_trackEnd`), a write that changes
//! the value queues its subscribers, and the queue flushes at once unless a
//! batch is open (`batch` :396). Unlike AIR, nothing re-runs a component:
//! the only subscribers are the holes of a template (`dom`), memos and the
//! app's effects, so a write re-runs exactly the code that read it.
//!
//! One runtime per thread (the window's), handles are `Copy` keys into its
//! arena (generation-checked), so a hole's `move` closure takes a signal
//! without a clone. An effect re-run first disposes what its last run made
//! (child effects, signals, cleanups): AIR's per-render collectors
//! (`_effectCollectStart`) as an owner tree. Owners also carry context
//! (`provide` / `context`), found by walking up to the root.
//!
//! Misuse fails in every build, never only in debug: a read of a signal
//! whose owner ended, a write while a hole or a memo computes (a render
//! writing state), an effect loop (AIR's round guard), a hook outside a
//! view's body.
use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Key {
    idx: u32,
    ver: u32,
}

/// What a node is: it decides what may happen while it runs.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum Kind {
    /// A scope: owns, runs nothing.
    #[default]
    Owner,
    /// A value.
    Signal,
    /// An app's effect (and a resource's loader): may write.
    Effect,
    /// A template's hole: draws, never writes.
    Render,
    /// A memo's computation: computes, never writes.
    Memo,
}

type Run = Rc<RefCell<dyn FnMut()>>;

/// What few nodes have: context given to the views below, and the owners
/// a re-run keeps (a view's hooks, `Frame`).
#[derive(Default)]
struct Extra {
    ctx: Vec<(TypeId, Rc<dyn Any>)>,
    kept: Vec<Key>,
}

#[derive(Default)]
struct Node {
    ver: u32,
    live: bool,
    kind: Kind,
    /// Creation order: a flush runs owners before what they own.
    seq: u64,
    /// Its owner, for context (none: a root or detached).
    parent: Option<Key>,
    /// A signal's value (`RefCell<T>`), a callback's function.
    value: Option<Rc<dyn Any>>,
    /// A signal's subscribers, with the run they subscribed in (a stale
    /// entry is dropped when next notified: no removal on every re-run).
    subs: Few<(Key, u32)>,
    /// An effect's body, and its run count.
    run: Option<Run>,
    runs: u32,
    deps: Few<Key>,
    owned: Vec<Key>,
    cleanups: Vec<Box<dyn FnOnce()>>,
    extra: Option<Box<Extra>>,
    /// The root (window) it belongs to: where what it draws goes.
    root: u32,
    /// An effect its own writes don't run again ([`effect_quiet`]).
    quiet: bool,
    /// A memo queued to run again: a read makes it now ([`pull`]).
    dirty: bool,
    /// A memo's value (its signal): the memo that makes it ([`pull`]).
    maker: Option<Key>,
    /// A signal's writes so far: a [`TrackedMemo`](crate::TrackedMemo) entry is fresh while they stay.
    writes: u32,
    /// The registries that end what this owner has ([`owner_ends`]).
    ends: u8,
}

/// A list whose one item is held in place: most signals have one reader
/// and most holes read one signal, so neither allocates for it.
#[derive(Default)]
enum Few<T> {
    #[default]
    None,
    One(T),
    Many(Vec<T>),
}

impl<T: Copy> Few<T> {
    fn push(&mut self, v: T) {
        match self {
            Few::None => *self = Few::One(v),
            Few::One(a) => *self = Few::Many(vec![*a, v]),
            Few::Many(m) => m.push(v),
        }
    }

    /// Only the items `keep` says.
    fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        match self {
            Few::One(a) if !keep(a) => *self = Few::None,
            Few::Many(m) => m.retain(keep),
            _ => {}
        }
    }

    /// Emptied, a list's room kept for the next run's.
    fn clear(&mut self) {
        match self {
            Few::Many(m) => m.clear(),
            _ => *self = Few::None,
        }
    }
}

impl<T> std::ops::Deref for Few<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        match self {
            Few::None => &[],
            Few::One(a) => std::slice::from_ref(a),
            Few::Many(m) => m,
        }
    }
}

/// AIR's guard (`signal.ts:418`): this many flush rounds in a row is a loop.
const ROUNDS: u32 = 1000;

#[derive(Default)]
struct Rt {
    nodes: Vec<Node>,
    free: Vec<u32>,
    seq: u64,
    observer: Option<Key>,
    /// While a server render's hole runs once ([`probe`]): whether it read a signal.
    probe: Option<bool>,
    owner: Option<Key>,
    batch: u32,
    /// What runs again, with the run that was told: one that ran since
    /// (its memo's change woke it a second time) has nothing left to do.
    queue: Vec<(Key, u32)>,
    flushing: bool,
    /// Effects whose first run waits for the view to be drawn, and other
    /// work for then (`onmounted`), in the order asked.
    later: Vec<Later>,
    /// The bodies running now, innermost last; `None`: code that is no
    /// body (a hole, a memo, an effect) runs inside one.
    frames: Vec<Option<Rc<Frame>>>,
    /// The root the running code draws in.
    root: u32,
    /// The effect whose run this is, whatever reads follow meanwhile
    /// (`untrack`): its own writes don't wake a quiet one.
    running: Option<Key>,
    /// How many memos are [`Node::dirty`]: none, and a read pulls nothing.
    waiting: u32,
    /// Reads that follow nothing on purpose (`untrack`, a hook's first
    /// value): a body's read under one is no mistake (a dev build's hint).
    hushed: u32,
}

/// `rt.hushed` set for a while, then as it was (a panic unwinding too).
struct Hush(u32);

impl Hush {
    fn new(f: impl FnOnce(u32) -> u32) -> Self {
        rt(|rt| {
            let now = f(rt.hushed);
            Self(std::mem::replace(&mut rt.hushed, now))
        })
    }
}

impl Drop for Hush {
    fn drop(&mut self) {
        rt(|rt| rt.hushed = self.0);
    }
}

enum Later {
    Effect(Key),
    Call(u32, Box<dyn FnOnce()>),
}

thread_local!(static RT: RefCell<Rt> = RefCell::default());

fn rt<R>(f: impl FnOnce(&mut Rt) -> R) -> R {
    RT.with_borrow_mut(f)
}

impl Rt {
    fn node(&self, k: Key) -> Option<&Node> {
        self.nodes.get(k.idx as usize).filter(|n| n.live && n.ver == k.ver)
    }

    fn node_mut(&mut self, k: Key) -> Option<&mut Node> {
        self.nodes.get_mut(k.idx as usize).filter(|n| n.live && n.ver == k.ver)
    }

    /// A new node, owned by the current owner.
    fn alloc(&mut self, mut n: Node) -> Key {
        self.seq += 1;
        n.seq = self.seq;
        n.live = true;
        n.parent = self.owner;
        n.root = self.owner.and_then(|o| self.node(o)).map_or(self.root, |o| o.root);
        let idx = match self.free.pop() {
            Some(i) => {
                n.ver = self.nodes[i as usize].ver.wrapping_add(1);
                self.nodes[i as usize] = n;
                i
            }
            None => {
                self.nodes.push(n);
                self.nodes.len() as u32 - 1
            }
        };
        let k = Key { idx, ver: self.nodes[idx as usize].ver };
        if let Some(o) = self.owner
            && let Some(o) = self.node_mut(o)
        {
            o.owned.push(k);
        }
        k
    }

    fn kind(&self, k: Key) -> Option<Kind> {
        self.node(k).map(|n| n.kind)
    }
}

/// Restores the observer, the owner and the root when dropped (a panic unwinding too).
struct Restore(Option<Key>, Option<Key>, u32);

impl Drop for Restore {
    fn drop(&mut self) {
        rt(|rt| (rt.observer, rt.owner, rt.root) = (self.0, self.1, self.2));
    }
}

/// Restores the running effect when dropped (a panic unwinding too).
struct Running(Option<Key>);

impl Drop for Running {
    fn drop(&mut self) {
        rt(|rt| rt.running = self.0);
    }
}

/// Effect `e`'s run, until the guard drops.
fn running(e: Key) -> Running {
    rt(|rt| Running(rt.running.replace(e)))
}

/// Run as `owner` (in its root), reads followed by `observer`.
fn enter(observer: Option<Key>, owner: Option<Key>) -> Restore {
    rt(|rt| {
        let was = Restore(rt.observer, rt.owner, rt.root);
        if let Some(n) = owner.and_then(|o| rt.node(o)) {
            rt.root = n.root;
        }
        (rt.observer, rt.owner) = (observer, owner);
        was
    })
}

/// The root the running code draws in (0 until one is made).
pub(crate) fn current_root() -> u32 {
    RT.with_borrow(|rt| rt.root)
}

/// `root` is the current root from now on (outside any other).
pub(crate) fn set_root(root: u32) {
    rt(|rt| rt.root = root);
}

/// `f` with `root` as the current root (making a root's own owner).
pub(crate) fn in_root<R>(root: u32, f: impl FnOnce() -> R) -> R {
    let was = rt(|rt| std::mem::replace(&mut rt.root, root));
    struct Back(u32);
    impl Drop for Back {
        fn drop(&mut self) {
            rt(|rt| rt.root = self.0);
        }
    }
    let _b = Back(was);
    f()
}

/// Pops a frame (a body, or the barrier of code that is no body) when dropped.
struct PopFrame;

impl Drop for PopFrame {
    fn drop(&mut self) {
        rt(|rt| _ = rt.frames.pop());
    }
}

fn push_frame(f: Option<Rc<Frame>>) -> PopFrame {
    rt(|rt| rt.frames.push(f));
    PopFrame
}

/// The cleanups of `k` and all it owns, taken, in the order they run.
fn take_cleanups(k: Key) -> Vec<Box<dyn FnOnce()>> {
    let mut out = rt(|rt| {
        let (mut stack, mut out) = (vec![k], vec![]);
        while let Some(k) = stack.pop() {
            let Some(n) = rt.node_mut(k) else { continue };
            stack.extend(n.owned.iter().copied());
            if let Some(e) = &n.extra {
                stack.extend(e.kept.iter().copied());
            }
            n.ends = 0;
            out.append(&mut n.cleanups);
        }
        out
    });
    out.reverse();
    out
}

/// Run cleanups in order, under no owner and untracked: what one makes
/// (a script, a task) belongs to no view, never to whichever owner is
/// current as they run (often the one ending). One that panics is told to
/// the boundary above `at` (where they end, whoever ends it), and the
/// others still run.
fn run_cleanups(at: Option<Owner>, fs: Vec<Box<dyn FnOnce()>>) {
    if fs.is_empty() {
        return;
    }
    let _r = enter(None, None);
    fs.into_iter().for_each(|f| _ = crate::dom::caught_under(at, f));
}

/// Dispose `k` and all it owns: their cleanups run (while what they own is
/// still there: a cleanup reads its view's signals, as Solid's
/// do), then their slots are freed.
pub(crate) fn dispose(k: Key) {
    dispose_then(k, false)
}

/// [`dispose`]; `soon`: what the nodes held is kept in [`LEFT`] and dropped
/// by [`drop_left`] (a list's rows that left: the frame goes out first).
fn dispose_then(k: Key, soon: bool) {
    // A bare node (a probe): nothing to walk, run or drop.
    let bare = rt(|rt| {
        let Some(n) = rt.node_mut(k) else { return true };
        let bare = n.owned.is_empty()
            && n.cleanups.is_empty()
            && n.value.is_none()
            && n.run.is_none()
            && n.extra.is_none()
            && !n.dirty;
        if bare {
            n.live = false;
            n.subs = Few::None;
            n.deps = Few::None;
            rt.free.push(k.idx);
        }
        bare
    });
    if bare {
        return;
    }
    // Where a cleanup's panic goes (a build that aborts on one catches none).
    let above = cfg!(panic = "unwind").then(|| rt(|rt| rt.node(k).and_then(|n| n.parent)).map(Owner)).flatten();
    run_cleanups(above, take_cleanups(k));
    let (mut cleanups, trash) = rt(|rt| {
        let mut stack = vec![k];
        let (mut cleanups, mut trash) = (vec![], vec![]);
        while let Some(k) = stack.pop() {
            let Some(n) = rt.node_mut(k) else { continue };
            n.live = false;
            let was = std::mem::take(&mut n.dirty);
            trash.push((n.value.take(), n.run.take(), n.extra.as_mut().map(|e| std::mem::take(&mut e.ctx))));
            n.subs = Few::None;
            n.deps = Few::None;
            stack.append(&mut n.owned);
            if let Some(e) = n.extra.take() {
                stack.extend(e.kept);
            }
            cleanups.append(&mut n.cleanups);
            rt.free.push(k.idx);
            rt.waiting = rt.waiting.saturating_sub(u32::from(was));
        }
        (cleanups, trash)
    });
    // Values, bodies and cleanups outside the runtime's borrow (they may touch it).
    match soon {
        true => LEFT.with_borrow_mut(|l| l.push(Box::new(trash))),
        false => drop(trash),
    }
    cleanups.reverse();
    run_cleanups(above, cleanups);
}

thread_local!(static LEFT: RefCell<Vec<Box<dyn Any>>> = const { RefCell::new(Vec::new()) });

/// Drop what the views that ended soon (`Owner::dispose_soon`) held:
/// after a frame's edits are sent (the page applies them meanwhile), and
/// at the next event at the latest.
pub fn drop_left() {
    drop(LEFT.take());
}

/// Dispose what `k`'s last run made, keeping `k` (and what it keeps).
fn reset(k: Key) {
    let (owned, cleanups) = rt(|rt| match rt.node_mut(k) {
        Some(n) => {
            n.ends = 0;
            (std::mem::take(&mut n.owned), std::mem::take(&mut n.cleanups))
        }
        None => (vec![], vec![]),
    });
    // Every cleanup first (what it owned is still there), then the slots go.
    let mut run: Vec<Box<dyn FnOnce()>> = owned.iter().rev().flat_map(|o| take_cleanups(*o)).collect();
    run.extend(cleanups.into_iter().rev());
    run_cleanups(Some(Owner(k)), run);
    owned.into_iter().rev().for_each(dispose);
}

/// A dev build's and a test's hint: a signal, a memo or a cell's part read in a view's
/// body with nothing following it. A body runs once, so what it shows of
/// the value never changes (the docs' first common mistake). Said once per
/// place; not for a read air makes itself or one inside a dependency (aio's
/// kit, a library of views: no place of the app's to fix).
fn body_read(at: &'static std::panic::Location<'static>) {
    thread_local!(static SAID: RefCell<std::collections::HashSet<(&'static str, u32, u32)>> = RefCell::default());
    let own = not_the_apps(at.file(), file!());
    if own || !SAID.with_borrow_mut(|s| s.insert((at.file(), at.line(), at.column()))) {
        return;
    }
    crate::warn(
        "ui:body-read",
        &format!(
            "{at}: a view's body reads this once (a body runs once), so what it shows of it never changes. Read it \
             where it is shown (`\"{{n}}\"`, `{{n.get()}}` inside rsx!), in a `memo`, or under `follow(|| …)`; a \
             snapshot on purpose is `get_untracked()` (said once per place)"
        ),
    );
}

/// Is source file `at` air's own (beside `me`, this file) or a dependency's
/// (under cargo's registry or git checkouts)? Pure.
fn not_the_apps(at: &str, me: &str) -> bool {
    let (at, me) = (at.replace('\\', "/"), me.replace('\\', "/"));
    let dir = me.rsplit_once('/').map_or("", |(d, _)| d);
    (!dir.is_empty() && at.starts_with(dir)) || at.contains("/.cargo/registry/") || at.contains("/.cargo/git/")
}

// The entries a read looked at to tell a repeat (tests: it stays linear).
#[cfg(test)]
thread_local!(static LOOKED: Cell<u64> = const { Cell::new(0) });

#[track_caller]
fn track(s: Key) {
    let at = std::panic::Location::caller();
    rt(|rt| {
        let Some(e) = rt.observer else {
            if let Some(p) = &mut rt.probe {
                *p = true;
            } else if cfg!(any(feature = "dev", feature = "hints"))
                && rt.hushed == 0
                && rt.frames.last().is_some_and(Option::is_some)
            {
                body_read(at);
            }
            return;
        };
        let Some(runs) = rt.node(e).map(|n| n.runs) else { return };
        // Read already in this run: the signal's last reader is this one (a
        // look at the reader's reads was quadratic in a hole of many). One
        // read since by another (a memo it pulled) only costs a duplicate.
        let Some(sig) = rt.node_mut(s) else {
            _ = rt.node_mut(e).map(|n| n.deps.push(s));
            return;
        };
        #[cfg(test)]
        LOOKED.set(LOOKED.get() + 1);
        if sig.subs.last() == Some(&(e, runs)) {
            return;
        }
        sig.subs.push((e, runs));
        _ = rt.node_mut(e).map(|n| n.deps.push(s));
        let Some(sig) = rt.node_mut(s) else { return };
        // A signal never written keeps its readers' old runs: drop them as it doubles.
        let len = sig.subs.len();
        if len >= 64 && len.is_power_of_two() {
            let mut live = std::mem::take(&mut sig.subs);
            live.retain(|(e, r)| rt.node(*e).is_some_and(|n| n.runs == *r));
            if let Some(sig) = rt.node_mut(s) {
                sig.subs = live;
            }
        }
    });
}

/// Tell `s`'s readers it changed. `checked`: an app's write, refused
/// while a hole or a memo computes (the runtime's own writes are not).
fn notify(s: Key, checked: bool) {
    let flush = rt(|rt| {
        if checked
            && let Some(o) = rt.observer
            && let Some(k @ (Kind::Render | Kind::Memo)) = rt.kind(o)
        {
            let what = if k == Kind::Memo { "a memo" } else { "a view draws (a hole of rsx!)" };
            return Err(what);
        }
        let mut live = match rt.node_mut(s) {
            Some(n) => {
                n.writes = n.writes.wrapping_add(1);
                std::mem::take(&mut n.subs)
            }
            None => return Ok(false),
        };
        // Only subscriptions of an effect's current run stay.
        live.retain(|(e, r)| rt.node(*e).is_some_and(|n| n.runs == *r));
        let deaf = |e: Key| rt.running == Some(e) && rt.node(e).is_some_and(|n| n.quiet);
        let woken: Vec<(Key, u32)> = live.iter().copied().filter(|(e, _)| !deaf(*e)).collect();
        for (e, _) in &woken {
            if let Some(n) = rt.node_mut(*e)
                && n.kind == Kind::Memo
                && !n.dirty
            {
                n.dirty = true;
                rt.waiting += 1;
            }
        }
        rt.queue.extend(woken);
        if let Some(n) = rt.node_mut(s) {
            // Re-subscribed by the re-run; keep them so a write in a batch
            // before the flush still reaches them.
            n.subs = live;
        }
        Ok(rt.batch == 0 && !rt.flushing)
    });
    match flush {
        Err(what) => panic!(
            "air: a signal was written while {what} computes: drawing never writes state (write it in a handler, \
             an effect or a task, or compute it with a memo)"
        ),
        Ok(true) => drain(),
        Ok(false) => {}
    }
}

/// Run queued effects until none is left, owners first; one queued twice
/// runs once (AIR `_flushSubscribers`); then the effects and calls that
/// wait for the view to be drawn; until nothing is left of either, or
/// [`ROUNDS`] of those draw again (a loop).
fn drain() {
    let mut since = 0;
    for round in 0.. {
        run_queue();
        let later = rt(|rt| std::mem::take(&mut rt.later));
        if later.is_empty() {
            break;
        }
        if round == ROUNDS - 1 {
            since = crate::tree::seq();
        } else if round == ROUNDS {
            let names = crate::tree::mounted_since(since);
            let names = if names.is_empty() { "none (an effect's first run?)".into() } else { names };
            panic!(
                "air: views still drawn again after {ROUNDS} rounds: what runs once a view is drawn (`onmounted`, an \
                 effect's first run) writes what draws it again, on and on (a view that remounts on its own \
                 mount?); still mounting: {names}"
            );
        }
        rt(|rt| rt.batch += 1);
        struct Unbatch;
        impl Drop for Unbatch {
            fn drop(&mut self) {
                rt(|rt| rt.batch -= 1);
            }
        }
        let _u = Unbatch;
        for l in later {
            match l {
                Later::Effect(e) => {
                    run_effect(e);
                    drop_if_idle(e);
                }
                Later::Call(root, f) => in_root(root, f),
            }
        }
    }
}

fn run_queue() {
    struct Unflush;
    impl Drop for Unflush {
        fn drop(&mut self) {
            rt(|rt| rt.flushing = false);
        }
    }
    if rt(|rt| std::mem::replace(&mut rt.flushing, true)) {
        return;
    }
    let _u = Unflush;
    for round in 0.. {
        let next = rt(|rt| {
            if rt.queue.is_empty() {
                return None;
            }
            let mut q = std::mem::take(&mut rt.queue);
            let seq = |(k, _): &(Key, u32)| rt.node(*k).map_or(0, |n| n.seq);
            crate::sort_by(&mut q, |a, b| seq(a).cmp(&seq(b)));
            q.dedup();
            Some(q)
        });
        let Some(q) = next else { break };
        if round >= ROUNDS {
            rt(|rt| rt.queue.clear());
            panic!(
                "air: effects still re-running after {ROUNDS} rounds: an effect writes a signal it reads, on and on \
                 (an effect loop)"
            );
        }
        for (e, told) in q {
            // A memo a read made already ([`pull`]), and one that ran since
            // it was told, have nothing left to do.
            if RT.with_borrow(|rt| rt.node(e).is_none_or(|n| n.runs != told || (n.kind == Kind::Memo && !n.dirty))) {
                continue;
            }
            run_effect(e);
        }
    }
}

fn run_effect(e: Key) {
    // Its cleanups in its own root, whoever wrote what it read.
    let _root = enter(None, Some(e));
    reset(e);
    let body = rt(|rt| {
        let n = rt.node_mut(e)?;
        n.runs += 1;
        let was = std::mem::take(&mut n.dirty);
        n.deps.clear();
        let run = n.run.clone();
        rt.waiting = rt.waiting.saturating_sub(u32::from(was));
        run
    });
    let Some(body) = body else { return };
    let _f = push_frame(None);
    let (_r, _e) = (enter(Some(e), Some(e)), running(e));
    crate::dom::caught(|| (body.borrow_mut())());
}

/// An effect that read nothing and made, kept and provided nothing is
/// dropped after its first run: a static hole costs nothing later.
fn drop_if_idle(e: Key) {
    if idle(e) {
        dispose(e);
    }
}

/// A node of `kind` that runs `f` now and again whenever what it read
/// changes, owned by the current owner.
pub(crate) fn effect_of(kind: Kind, f: impl FnMut() + 'static) -> Key {
    // The first run by value: a hole that reads and makes nothing (most of
    // a row's) is freed without its body ever boxed.
    let mut f = Some(f);
    first_run(kind, &mut |keep| match keep {
        false => {
            f.as_mut().expect("run once here")();
            None
        }
        true => f.take().map(|f| Rc::new(RefCell::new(f)) as Run),
    })
}

/// [`effect_of`] past its body's type (one copy, not one per body): `body`
/// runs it (`false`), or hands it over boxed (`true`). In a batch: what
/// the run writes waits for it to end, and the body is in place by then.
fn first_run(kind: Kind, body: &mut dyn FnMut(bool) -> Option<Run>) -> Key {
    let e = rt(|rt| rt.alloc(Node { kind, ..Node::default() }));
    let mut kept = false;
    batch(|| {
        rt(|rt| _ = rt.node_mut(e).map(|n| n.runs += 1));
        {
            let _f = push_frame(None);
            let (_r, _e) = (enter(Some(e), Some(e)), running(e));
            // A memo has no value to give without its first: its maker fails with it.
            _ = crate::dom::caught_under((kind != Kind::Memo).then_some(Owner(e)), || body(false));
        }
        if !idle(e) {
            let run = body(true);
            kept = true;
            rt(|rt| _ = rt.node_mut(e).map(|n| n.run = run));
        }
    });
    if !kept {
        rt(|rt| {
            if rt.node_mut(e).map(|n| n.live = false).is_some() {
                rt.free.push(e.idx);
            }
        });
    }
    e
}

/// Has effect `e` read, made, kept and provided nothing (pure)?
fn idle(e: Key) -> bool {
    RT.with_borrow(|rt| {
        rt.node(e)
            .is_some_and(|n| n.deps.is_empty() && n.owned.is_empty() && n.cleanups.is_empty() && n.extra.is_none())
    })
}

/// `f()`, and whether it read a signal (a probe: nothing stays subscribed;
/// what `f` makes is the current owner's).
pub(crate) fn reads<R>(f: impl FnOnce() -> R) -> (R, bool) {
    let (k, owner) = rt(Rt::probe_node);
    let r = {
        let _r = enter(Some(k), owner);
        f()
    };
    (r, read_by(k))
}

impl Rt {
    /// A probe's node ([`reads`]), owned by no one, and the current owner.
    fn probe_node(&mut self) -> (Key, Option<Key>) {
        let owner = self.owner.take();
        let k = self.alloc(Node { kind: Kind::Memo, ..Node::default() });
        self.owner = owner;
        (k, owner)
    }
}

/// Did probe `k` read a signal? It goes.
fn read_by(k: Key) -> bool {
    let read = RT.with_borrow(|rt| rt.node(k).is_some_and(|n| !n.deps.is_empty()));
    dispose(k);
    read
}

/// A signal as read at one moment: its key and its writes then.
pub(crate) type Mark = (Key, u32);

/// `f()`, and the signals it read as they were (a probe: nothing stays
/// subscribed, the running code doesn't follow them; it may not write).
pub(crate) fn recorded<R>(f: impl FnOnce() -> R) -> (R, Vec<Mark>) {
    let (k, owner) = rt(|rt| {
        let owner = rt.owner.take();
        let k = rt.alloc(Node { kind: Kind::Memo, ..Node::default() });
        rt.owner = owner;
        (k, owner)
    });
    struct Probe(Key);
    impl Drop for Probe {
        fn drop(&mut self) {
            dispose(self.0);
        }
    }
    let probe = Probe(k);
    let r = {
        let _r = enter(Some(k), owner);
        f()
    };
    let marks = RT.with_borrow(|rt| {
        let deps = rt.node(k).map_or(&[][..], |n| &n.deps[..]);
        deps.iter().filter_map(|d| Some((*d, rt.node(*d)?.writes))).collect()
    });
    drop(probe);
    (r, marks)
}

/// Is every signal of `marks` alive and unwritten since?
pub(crate) fn fresh(marks: &[Mark]) -> bool {
    RT.with_borrow(|rt| marks.iter().all(|(k, w)| rt.node(*k).is_some_and(|n| n.writes == *w)))
}

/// Subscribe the running code to the signals of `marks`, as reading them would.
pub(crate) fn replay(marks: &[Mark]) {
    marks.iter().for_each(|(k, _)| track(*k));
}

/// A hole: `f` now and whenever what it read changes; it may not write.
/// What it builds belongs to the component current now; each re-run is
/// one of that component's updates.
pub(crate) fn render(mut f: impl FnMut() + 'static) {
    let c = crate::tree::current();
    let mut first = true;
    effect_of(Kind::Render, move || {
        let _in = crate::tree::enter(c);
        if std::mem::take(&mut first) {
            return f();
        }
        let t0 = crate::tree::start();
        f();
        crate::tree::updated(c, t0);
    });
}

/// A component's hole: [`render`] without the counting (its own body
/// runs count as its renders), kept while it lives even if it read and
/// made nothing (a static component is still in the tree).
pub(crate) fn render_comp(f: impl FnMut() + 'static) {
    let e = rt(|rt| rt.alloc(Node { kind: Kind::Render, run: Some(Rc::new(RefCell::new(f))), ..Node::default() }));
    rt(|rt| _ = rt.node_mut(e).map(|n| n.extra.get_or_insert_default()));
    batch(|| run_effect(e));
}

/// `f` once the view being built is drawn (its edits out, before the
/// page applies them): `onmounted`, a hook's first effect run.
pub(crate) fn later(f: impl FnOnce() + 'static) {
    rt(|rt| rt.later.push(Later::Call(rt.root, Box::new(f))));
    flush_if_idle();
}

fn flush_if_idle() {
    if rt(|rt| rt.batch == 0 && !rt.flushing) {
        drain();
    }
}

/// An owner of its own for what `f` makes (a row, a window), untracked;
/// [`Owner::dispose`] ends all of it.
pub fn scope<R>(f: impl FnOnce() -> R) -> (R, Owner) {
    let k = rt(|rt| rt.alloc(Node::default()));
    let r = with_owner(Owner(k), f);
    (r, Owner(k))
}

/// An owner for what `f` makes whose parent is the current owner (its
/// context), but which no one disposes but the caller: a list's row.
pub(crate) fn child_scope<R>(f: impl FnOnce() -> R) -> (R, Owner) {
    let k = rt(|rt| match rt.owner {
        Some(p) => rt.alloc_detached(p),
        None => rt.alloc(Node::default()),
    });
    let r = with_owner(Owner(k), f);
    (r, Owner(k))
}

/// A new owner kept by `by` (a hole): it lives across `by`'s re-runs and
/// ends with it, or by [`end_kept`].
pub(crate) fn kept_owner(by: Owner) -> Owner {
    Owner(rt(|rt| {
        let k = rt.alloc_detached(by.0);
        if let Some(h) = rt.node_mut(by.0) {
            h.extra.get_or_insert_default().kept.push(k);
        }
        k
    }))
}

/// End `o`, a [`kept_owner`] of `by`.
pub(crate) fn end_kept(o: Owner, by: Owner) {
    rt(|rt| {
        if let Some(e) = rt.node_mut(by.0).and_then(|h| h.extra.as_mut()) {
            e.kept.retain(|k| *k != o.0);
        }
    });
    dispose(o.0);
}

/// `f` under `o`, its reads followed by the running code (`tracked`) or by none.
pub(crate) fn under<R>(o: Owner, tracked: bool, f: impl FnOnce() -> R) -> R {
    let observer = if tracked { RT.with_borrow(|rt| rt.observer) } else { None };
    let _r = enter(observer, Some(o.0));
    f()
}

/// An owner: what was made under it lives until it is disposed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Owner(pub(crate) Key);

impl Owner {
    /// End it and all it made (cleanups run, signals end, holes stop).
    pub fn dispose(self) {
        dispose(self.0)
    }

    /// [`Self::dispose`], but what it held (values, closures) is dropped
    /// at [`drop_left`]: its holes stop now, the frame isn't kept waiting.
    pub(crate) fn dispose_soon(self) {
        dispose_then(self.0, true)
    }

    /// Is it still there?
    pub fn alive(self) -> bool {
        RT.with_borrow(|rt| rt.node(self.0).is_some())
    }

    /// Has it nothing (no node, no cleanup, no context)?
    pub(crate) fn holds_nothing(self) -> bool {
        RT.with_borrow(|rt| {
            rt.node(self.0).is_none_or(|n| n.owned.is_empty() && n.cleanups.is_empty() && n.extra.is_none())
        })
    }
}

/// The owner things made now belong to.
pub fn current_owner() -> Option<Owner> {
    RT.with_borrow(|rt| rt.owner.map(Owner))
}

/// `f` under `owner`, untracked.
pub fn with_owner<R>(owner: Owner, f: impl FnOnce() -> R) -> R {
    let _r = enter(None, Some(owner.0));
    f()
}

/// `f` under no owner, untracked: what it makes lives for the thread.
pub fn detached<R>(f: impl FnOnce() -> R) -> R {
    let _r = enter(None, None);
    f()
}

/// `f` when the current owner is disposed or re-runs (AIR `onCleanup`);
/// nothing to run it with no owner.
pub(crate) fn cleanup(f: impl FnOnce() + 'static) {
    cleanup_boxed(Box::new(f))
}

fn cleanup_boxed(f: Box<dyn FnOnce()>) {
    rt(|rt| {
        if let Some(o) = rt.owner
            && let Some(n) = rt.node_mut(o)
        {
            n.cleanups.push(f);
        }
    });
}

/// The registries that end what an owner has ([`owner_ends`]).
pub(crate) mod ends {
    pub(crate) const TASKS: u8 = 1;
    pub(crate) const SCRIPTS: u8 = 2;
}

/// The current owner (if alive), which calls `end` once as it ends or
/// re-runs, however often it is asked for registry `bit`: the caller keeps
/// its items (tasks, scripts) by owner and ends them there, where a
/// cleanup each piled up for the owner's life (a component's handlers
/// spawn on every event).
pub(crate) fn owner_ends(bit: u8, end: fn(Owner)) -> Option<Owner> {
    let (o, arm) = rt(|rt| {
        let o = rt.owner?;
        let n = rt.node_mut(o)?;
        let arm = n.ends & bit == 0;
        n.ends |= bit;
        Some((o, arm))
    })?;
    if arm {
        cleanup(move || end(Owner(o)));
    }
    Some(Owner(o))
}

/// Writes in `f` flush once, at its end (AIR `batch`; every event handler runs in one).
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    let r = {
        let _c = Batch::open();
        f()
    };
    flush_if_idle();
    r
}

/// A batch open while it lives (closed by a panic unwinding too).
struct Batch;

impl Batch {
    fn open() -> Self {
        rt(|rt| rt.batch += 1);
        Self
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        rt(|rt| rt.batch -= 1);
    }
}

/// `f`'s reads subscribe nothing (AIR `untrack`).
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let _b = (Unfollowed::new(None), Hush::new(|h| h + 1));
    f()
}

/// Restores the observer and the probe when dropped (a panic unwinding too).
struct Unfollowed(Option<Key>, Option<bool>);

impl Unfollowed {
    /// The observer taken, and the probe set to `probe`.
    fn new(probe: Option<bool>) -> Self {
        rt(|rt| Self(rt.observer.take(), std::mem::replace(&mut rt.probe, probe)))
    }
}

impl Drop for Unfollowed {
    fn drop(&mut self) {
        rt(|rt| (rt.observer, rt.probe) = (self.0, self.1));
    }
}

/// `f()` untracked, and whether it read a signal: a server render's hole
/// runs once when it read none (no node made; [`reads`] makes one).
pub(crate) fn probe<R>(f: impl FnOnce() -> R) -> (R, bool) {
    let _b = Unfollowed::new(Some(false));
    let r = f();
    (r, probed())
}

fn probed() -> bool {
    RT.with_borrow(|rt| rt.probe == Some(true))
}

/// Is code of the app's views running on this thread now (a view's body,
/// a hole, a handler, an effect, a task, or a test's `within` its root)?
pub fn in_views() -> bool {
    RT.with_borrow(|rt| rt.owner.is_some())
}

// ---------------------------------------------------------------- context

fn ctx_of<T: 'static>(rt: &Rt, from: Option<Key>) -> Option<Rc<dyn Any>> {
    let mut at = from;
    while let Some(k) = at {
        let n = rt.node(k)?;
        if let Some(c) = n.extra.as_ref().and_then(|e| e.ctx.iter().find(|(t, _)| *t == TypeId::of::<T>())) {
            return Some(c.1.clone());
        }
        at = n.parent;
    }
    None
}

/// Give `v` to the views below owner `at` (replacing one of its type).
pub(crate) fn provide_on<T: Clone + 'static>(at: Owner, v: T) {
    rt(|rt| {
        let Some(n) = rt.node_mut(at.0) else { return };
        let ctx = &mut n.extra.get_or_insert_default().ctx;
        let v: Rc<dyn Any> = Rc::new(v);
        match ctx.iter_mut().find(|(t, _)| *t == TypeId::of::<T>()) {
            Some(c) => c.1 = v,
            None => ctx.push((TypeId::of::<T>(), v)),
        }
    });
}

/// What a view above provided, if one did (in a view, a handler, an effect).
pub fn try_context<T: Clone + 'static>() -> Option<T> {
    let found = RT.with_borrow(|rt| ctx_of::<T>(rt, rt.owner));
    found.and_then(|c| c.downcast_ref::<T>().cloned())
}

/// What a view above provided ([`provide`]); panics if none did.
#[track_caller]
pub fn context<T: Clone + 'static>() -> T {
    try_context().unwrap_or_else(|| {
        panic!(
            "air: no {} was provided above this view (provide it in a view above, or use try_context)",
            std::any::type_name::<T>()
        )
    })
}

/// What the views above the current owner provided, skipping its own.
#[doc(hidden)]
pub fn parent_context<T: Clone + 'static>() -> Option<T> {
    let found = RT.with_borrow(|rt| {
        let up = rt.owner.and_then(|o| rt.node(o)).and_then(|n| n.parent);
        ctx_of::<T>(rt, up)
    });
    found.and_then(|c| c.downcast_ref::<T>().cloned())
}

// ------------------------------------------------------------------ hooks

/// A view's body as it runs: what its hooks keep, by call order, so a
/// body run again (it waited for a resource) gets the same state back.
pub(crate) struct Frame {
    /// The view's owner (its hole): context goes there.
    hole: Cell<Key>,
    slots: RefCell<Vec<Rc<dyn Any>>>,
    at: Cell<usize>,
    /// Owns what the hooks made; kept by the hole across its re-runs.
    keeper: Cell<Option<Key>>,
    /// Taken over by a view built again (a hot reload): a hook of another
    /// kind at a place starts afresh there instead of failing.
    adopted: Cell<bool>,
}

impl Frame {
    pub(crate) fn new() -> Rc<Self> {
        let hole = RT.with_borrow(|rt| rt.owner).expect("air: a view's frame is made under its hole");
        Rc::new(Self {
            hole: Cell::new(hole),
            slots: RefCell::default(),
            at: Cell::new(0),
            keeper: Cell::new(None),
            adopted: Cell::new(false),
        })
    }

    /// The owner its hooks' state lives under.
    fn keeper(&self) -> Key {
        if let Some(k) = self.keeper.get() {
            return k;
        }
        let k = rt(|rt| {
            let k = rt.alloc_detached(self.hole.get());
            if let Some(h) = rt.node_mut(self.hole.get()) {
                h.extra.get_or_insert_default().kept.push(k);
            }
            k
        });
        self.keeper.set(Some(k));
        k
    }

    /// The component's own owner: it lives across its body's re-runs and
    /// ends with it (what its handlers make and spawn).
    pub(crate) fn owner(&self) -> Owner {
        Owner(self.keeper())
    }

    /// Its hooks' state no longer ends with its hole (a hot reload keeps
    /// it for the view built again in its place).
    pub(crate) fn detach(&self) {
        let (Some(k), hole) = (self.keeper.get(), self.hole.get()) else { return };
        rt(|rt| {
            if let Some(e) = rt.node_mut(hole).and_then(|h| h.extra.as_mut()) {
                e.kept.retain(|x| *x != k);
            }
        });
    }

    /// Taken over by the view whose hole is the current owner: its hooks'
    /// state lives under that hole from now on.
    pub(crate) fn adopt(&self) {
        let hole = RT.with_borrow(|rt| rt.owner).expect("air: a view's frame is made under its hole");
        self.hole.set(hole);
        self.adopted.set(true);
        let Some(k) = self.keeper.get() else { return };
        rt(|rt| {
            let root = rt.node(hole).map_or(rt.root, |h| h.root);
            if let Some(n) = rt.node_mut(k) {
                n.parent = Some(hole);
                n.root = root;
            }
            if let Some(h) = rt.node_mut(hole) {
                h.extra.get_or_insert_default().kept.push(k);
            }
        });
    }

    /// Not taken over: its hooks' state ends.
    pub(crate) fn end(&self) {
        if let Some(k) = self.keeper.take() {
            dispose(k);
        }
    }
}

impl Rt {
    /// An owner node whose parent is `parent` but which no one's `owned` lists.
    fn alloc_detached(&mut self, parent: Key) -> Key {
        let was = self.owner.take();
        let k = self.alloc(Node::default());
        self.owner = was;
        let root = self.node(parent).map_or(self.root, |p| p.root);
        if let Some(n) = self.node_mut(k) {
            n.parent = Some(parent);
            n.root = root;
        }
        k
    }
}

/// Run `body` as a view's body (its hooks in `frame`), untracked.
pub(crate) fn body<R>(frame: &Rc<Frame>, f: impl FnOnce() -> R) -> R {
    frame.at.set(0);
    let _p = push_frame(Some(frame.clone()));
    let r = {
        // Its reads follow nothing; said in a dev build (`body_read`).
        let _b = (Unfollowed::new(None), Hush::new(|_| 0));
        f()
    };
    frame.adopted.set(false);
    r
}

fn frame(hook: &str) -> Rc<Frame> {
    let f = RT.with_borrow(|rt| rt.frames.last().cloned().flatten());
    f.unwrap_or_else(|| {
        panic!(
            "air: `{hook}` keeps something for a view, so it is called in a view's body (a component, the app's \
             root), at its top level; here no view's body runs (a handler, an effect, a hole, a loop's row or code \
             outside the views): make it in the view, or use Signal::new / spawn there"
        )
    })
}

/// The place of the next hook of the view whose body runs now.
pub(crate) fn hook_at(name: &str) -> usize {
    frame(name).at.get()
}

/// `f()` the first time this view's body runs, kept for its life; later
/// runs get a clone (a view runs once, unless it waited for a resource).
/// What `f` makes lives as long as the view. The other hooks are made of it.
#[track_caller]
pub fn once<T: Clone + 'static>(f: impl FnOnce() -> T) -> T {
    hook("once", f)
}

pub(crate) fn hook<T: Clone + 'static>(name: &str, f: impl FnOnce() -> T) -> T {
    let mut f = Some(f);
    let v = hook_any(name, TypeId::of::<T>(), &mut |o| Rc::new(with_owner(o, f.take().expect("made once"))));
    v.downcast_ref::<T>().expect("a hook of its type").clone()
}

/// [`hook`] past its value's type (one copy, not one per hook): the slot's
/// value if it is a `T` (`t`), else the one `make` makes under its keeper.
fn hook_any(name: &str, t: TypeId, make: &mut dyn FnMut(Owner) -> Rc<dyn Any>) -> Rc<dyn Any> {
    let fr = frame(name);
    let i = fr.at.get();
    fr.at.set(i + 1);
    let had = fr.slots.borrow().get(i).cloned();
    if let Some(v) = had {
        match (*v).type_id() == t {
            true => return v,
            // Its code changed (a hot reload): this hook and the ones after start afresh.
            false if fr.adopted.get() => fr.slots.borrow_mut().truncate(i),
            false => panic!(
                "air: this view called its hooks in another order than before (`{name}` at place {i}): call them at the top of the body, never in a branch or a loop"
            ),
        }
    }
    // A hook's first value is a snapshot on purpose (`signal(|| other.get())`).
    let v = {
        let _h = Hush::new(|h| h + 1);
        make(Owner(fr.keeper()))
    };
    fr.slots.borrow_mut().push(v.clone());
    v
}

/// Is a view's body running now (not a hole, a handler, an effect)?
#[doc(hidden)]
pub fn in_body() -> bool {
    RT.with_borrow(|rt| rt.frames.last().is_some_and(Option::is_some))
}

/// In a view's body: `f()`, with what it reads followed: when that
/// changes, the body runs again (AIR's re-render, opt in): its hooks hand
/// back what they made, its props are built again, and its view is made
/// anew. For a view whose shape follows state its body must read (the
/// router's `Route`); read state in a hole where it can be (a hole re-runs
/// alone). `f` reads; a memo keeps the re-runs to real changes.
#[track_caller]
pub fn follow<R>(f: impl FnOnce() -> R) -> R {
    let hole = frame("follow").hole.get();
    let was = rt(|rt| rt.observer.replace(hole));
    struct Back(Option<Key>);
    impl Drop for Back {
        fn drop(&mut self) {
            rt(|rt| rt.observer = self.0);
        }
    }
    let _b = Back(was);
    f()
}

/// In a view's body: give the views below `v` from this run on (replacing
/// what an earlier run gave): context that follows a body run again by
/// [`follow`]. Not a hook: call it on every run.
#[track_caller]
pub fn provide_now<T: Clone + 'static>(v: T) -> T {
    provide_on(view_owner("provide_now"), v.clone());
    v
}

/// The owner of the view whose body runs now (its hole), for `provide`.
pub(crate) fn view_owner(hook: &str) -> Owner {
    Owner(frame(hook).hole.get())
}

// ---------------------------------------------------------------- signals

/// A value that tells the views and effects that read it when it changes.
/// `Copy`: a handle into the thread's runtime, freed with its owner, so a
/// closure takes it without a clone. Reads in a hole, a memo or an effect
/// subscribe it (`get`, `with`, `read`, `"{count}"`); the `_untracked`
/// reads don't.
pub struct Signal<T> {
    key: Key,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Signal<T> {}

impl<T> PartialEq for Signal<T> {
    /// The same signal (not the same value).
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl<T> Eq for Signal<T> {}

/// A read guard: the value, borrowed while it lives.
pub struct ReadGuard<T: 'static> {
    cell: Rc<dyn Any>,
    // Borrowed from `cell`, which this guard keeps alive.
    guard: Option<std::cell::Ref<'static, T>>,
}

impl<T: 'static> Deref for ReadGuard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.guard.as_ref().expect("air: a live guard")
    }
}

impl<T: 'static> Drop for ReadGuard<T> {
    fn drop(&mut self) {
        self.guard.take();
        let _ = &self.cell;
    }
}

/// A write guard: readers are told when it drops.
pub struct WriteGuard<T: 'static> {
    key: Key,
    cell: Rc<dyn Any>,
    guard: Option<std::cell::RefMut<'static, T>>,
}

impl<T: 'static> Deref for WriteGuard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.guard.as_ref().expect("air: a live guard")
    }
}

impl<T: 'static> DerefMut for WriteGuard<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.guard.as_mut().expect("air: a live guard")
    }
}

impl<T: 'static> Drop for WriteGuard<T> {
    fn drop(&mut self) {
        self.guard.take();
        let _ = &self.cell;
        notify(self.key, !std::thread::panicking());
    }
}

fn typed<T: 'static>(c: &Rc<dyn Any>) -> &RefCell<T> {
    c.downcast_ref::<RefCell<T>>().expect("air: a signal of another type")
}

impl<T: 'static> Signal<T> {
    /// A signal owned by the current owner (a view's, or none: the thread's).
    /// In a view's body, [`signal`] keeps it across a re-run.
    pub fn new(v: T) -> Self {
        // Past its type: one copy, not one per type of signal.
        fn kept(value: Rc<dyn Any>) -> Key {
            rt(|rt| rt.alloc(Node { kind: Kind::Signal, value: Some(value), ..Node::default() }))
        }
        Self { key: kept(Rc::new(RefCell::new(v))), _t: PhantomData }
    }

    fn try_cell(&self) -> Option<Rc<dyn Any>> {
        RT.with_borrow(|rt| rt.node(self.key).and_then(|n| n.value.clone()))
    }

    #[track_caller]
    fn cell(&self) -> Rc<dyn Any> {
        self.try_cell().unwrap_or_else(|| {
            panic!(
                "air: a signal used after the view that made it ended (ask `alive()` or use try_write / \
                 try_read_untracked in work that may outlive its view)"
            )
        })
    }

    /// Is its value still there? A signal ends with the view that made it.
    pub fn alive(&self) -> bool {
        self.try_cell().is_some()
    }

    /// `f` of the value; subscribes.
    #[track_caller]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        track(self.key);
        self.with_untracked(f)
    }

    /// `f` of the value, subscribing nothing.
    #[track_caller]
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let c = self.cell();
        let v = typed::<T>(&c).try_borrow().expect("air: a signal read while it is written (a write guard is held)");
        f(&v)
    }

    /// The value, cloned; subscribes.
    #[track_caller]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// The value, cloned, subscribing nothing.
    #[track_caller]
    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        self.with_untracked(T::clone)
    }

    /// The value, borrowed until the guard drops; subscribes.
    #[track_caller]
    pub fn read(&self) -> ReadGuard<T> {
        track(self.key);
        self.read_untracked()
    }

    /// The value, borrowed, subscribing nothing.
    #[track_caller]
    pub fn read_untracked(&self) -> ReadGuard<T> {
        self.try_read_untracked().expect("air: a signal read after its view ended, or while it is written")
    }

    /// [`read_untracked`](Self::read_untracked), or `None` once the signal
    /// ended (or while it is written).
    pub fn try_read_untracked(&self) -> Option<ReadGuard<T>> {
        let cell = self.try_cell()?;
        let r = typed::<T>(&cell).try_borrow().ok()?;
        // SAFETY: the borrow is of `cell`'s RefCell, which the guard keeps
        // alive (an `Rc`) and drops only after the borrow (`Drop`).
        let guard = unsafe { std::mem::transmute::<std::cell::Ref<'_, T>, std::cell::Ref<'static, T>>(r) };
        Some(ReadGuard { cell, guard: Some(guard) })
    }

    /// The value, mutably borrowed; readers are told when the guard drops.
    #[track_caller]
    pub fn write(&self) -> WriteGuard<T> {
        self.try_write().expect("air: a signal written after its view ended, or while it is borrowed")
    }

    /// [`write`](Self::write), or `None` once the signal ended (or while it
    /// is borrowed): for work that may outlive its view.
    pub fn try_write(&self) -> Option<WriteGuard<T>> {
        let cell = self.try_cell()?;
        let w = typed::<T>(&cell).try_borrow_mut().ok()?;
        // SAFETY: as in `try_read_untracked`.
        let guard = unsafe { std::mem::transmute::<std::cell::RefMut<'_, T>, std::cell::RefMut<'static, T>>(w) };
        Some(WriteGuard { key: self.key, cell, guard: Some(guard) })
    }

    /// Change the value in place; readers are always told.
    #[track_caller]
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let r = {
            let c = self.cell();
            let mut v =
                typed::<T>(&c).try_borrow_mut().expect("air: a signal written while it is read (a read guard is held)");
            f(&mut v)
        };
        notify(self.key, true);
        r
    }

    /// The new value; readers are told only if it differs (AIR `set`'s
    /// `Object.is`): setting what is there already redraws nothing.
    #[track_caller]
    pub fn set(&self, v: T)
    where
        T: PartialEq,
    {
        if self.replace(v) {
            notify(self.key, true);
        }
    }

    /// The runtime's own write (a memo's value, a resource's state): no render check.
    pub(crate) fn set_quiet(&self, v: T)
    where
        T: PartialEq,
    {
        if self.try_cell().is_some() && self.replace(v) {
            notify(self.key, false);
        }
    }

    #[track_caller]
    fn replace(&self, v: T) -> bool
    where
        T: PartialEq,
    {
        let c = self.cell();
        let mut cur =
            typed::<T>(&c).try_borrow_mut().expect("air: a signal written while it is read (a guard is held)");
        let changed = *cur != v;
        if changed {
            *cur = v;
        }
        changed
    }

    /// Subscribe the running code to it without reading it.
    #[track_caller]
    pub(crate) fn track(&self) {
        track(self.key);
    }
}

impl Signal<bool> {
    /// Flip it; readers are told.
    #[track_caller]
    pub fn toggle(&self) {
        self.update(|v| *v = !*v)
    }
}

impl<T: std::fmt::Display + 'static> std::fmt::Display for Signal<T> {
    /// Subscribes: `"{count}"` in a view follows `count`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|v| v.fmt(f))
    }
}

impl<T: std::fmt::Debug + 'static> std::fmt::Debug for Signal<T> {
    /// Subscribes too: `"{pick:?}"` in a view follows `pick`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|v| v.fmt(f))
    }
}

impl<T: Clone + std::ops::Add<Output = T> + 'static> std::ops::AddAssign<T> for Signal<T> {
    /// `count += 1` in a handler.
    fn add_assign(&mut self, by: T) {
        self.update(|v| *v = v.clone() + by)
    }
}

impl<T: Clone + std::ops::Sub<Output = T> + 'static> std::ops::SubAssign<T> for Signal<T> {
    fn sub_assign(&mut self, by: T) {
        self.update(|v| *v = v.clone() - by)
    }
}

/// A view's own state, made the first time its body runs: `let n = signal(|| 0);`.
#[track_caller]
pub fn signal<T: 'static>(init: impl FnOnce() -> T) -> Signal<T> {
    hook("signal", || Signal::new(init()))
}

// ------------------------------------------------------------------ memos

/// A value made of signals and cell parts, made again when one it read
/// changes; its readers are told only when the value differs.
pub struct Memo<T> {
    out: Signal<T>,
    /// The computation (dead once it ran and read nothing).
    node: Key,
}

impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Memo<T> {}

impl<T> PartialEq for Memo<T> {
    fn eq(&self, other: &Self) -> bool {
        self.out == other.out
    }
}

impl<T: 'static> Memo<T> {
    /// Its value, made again first if a write it read waits in the queue
    /// (in a batch, a handler, a flush), as AIR's `computed` makes a dirty
    /// value on read (`signal.ts:859`), and first each memo it read that
    /// waits (a memo of a memo), however deep.
    fn pulled(&self) -> Signal<T> {
        pull(self.node);
        self.out
    }

    /// The value, cloned; subscribes.
    #[track_caller]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.pulled().get()
    }

    #[track_caller]
    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        self.pulled().get_untracked()
    }

    #[track_caller]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.pulled().with(f)
    }

    #[track_caller]
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.pulled().with_untracked(f)
    }

    #[track_caller]
    pub fn read(&self) -> ReadGuard<T> {
        self.pulled().read()
    }

    #[track_caller]
    pub fn read_untracked(&self) -> ReadGuard<T> {
        self.pulled().read_untracked()
    }

    pub fn alive(&self) -> bool {
        self.out.alive()
    }
}

impl<T: std::fmt::Display + 'static> std::fmt::Display for Memo<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.pulled().fmt(f)
    }
}

impl<T: std::fmt::Debug + 'static> std::fmt::Debug for Memo<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.pulled().fmt(f)
    }
}

/// Memo `e`'s run now if it is queued ([`Node::dirty`]), or if a memo it
/// read waits and its run makes a new value; the queue then skips them.
fn pull(e: Key) {
    if RT.with_borrow(|rt| rt.waiting > 0) {
        settle(e, 0);
    }
}

/// [`pull`] of `e`: the memos it read first, deepest first (`depth`: a
/// guard, memos never read themselves round).
fn settle(e: Key, depth: u32) {
    let makers: Vec<Key> = RT.with_borrow(|rt| match rt.node(e) {
        Some(n) if !n.dirty && depth < 256 => n.deps.iter().filter_map(|s| rt.node(*s)?.maker).collect(),
        _ => vec![],
    });
    for m in makers {
        settle(m, depth + 1);
    }
    if RT.with_borrow(|rt| rt.node(e).is_some_and(|n| n.dirty)) {
        run_effect(e);
    }
}

/// A memo made now, under the current owner (not a hook).
pub(crate) fn memo_now<T: PartialEq + 'static>(f: impl FnMut() -> T + 'static) -> Memo<T> {
    memo_dyn(Box::new(f), None)
}

/// [`memo_now`] whose first value is `v`, which `f` made just now reading
/// `marks` ([`recorded`]): `f` doesn't run again for it (a prop's probe).
pub(crate) fn memo_seeded<T: PartialEq + 'static>(f: Box<dyn FnMut() -> T>, v: T, marks: Vec<Mark>) -> Memo<T> {
    memo_dyn(f, Some((v, marks)))
}

/// [`memo_now`]'s work once per value type, not per closure.
fn memo_dyn<T: PartialEq + 'static>(mut f: Box<dyn FnMut() -> T>, mut seed: Option<(T, Vec<Mark>)>) -> Memo<T> {
    let out: Rc<Cell<Option<Signal<T>>>> = Rc::default();
    let owner = current_owner();
    let o = out.clone();
    let node = effect_of(Kind::Memo, move || {
        let v = match seed.take() {
            Some((v, marks)) if fresh(&marks) => {
                replay(&marks);
                v
            }
            _ => f(),
        };
        match o.get() {
            Some(s) => s.set_quiet(v),
            // Made by the memo's owner, not this effect: a re-run keeps it.
            None => o.set(Some(match owner {
                Some(w) => with_owner(w, || Signal::new(v)),
                None => detached(|| Signal::new(v)),
            })),
        }
    });
    let out = out.get().expect("air: a memo ran");
    rt(|rt| _ = rt.node_mut(out.key).map(|n| n.maker = Some(node)));
    Memo { out, node }
}

/// `f`'s value, made again when what it read changes (a hook).
#[track_caller]
pub fn memo<T: PartialEq + 'static>(f: impl FnMut() -> T + 'static) -> Memo<T> {
    memo_hook(Box::new(f))
}

fn memo_hook<T: PartialEq + 'static>(f: Box<dyn FnMut() -> T>) -> Memo<T> {
    hook("memo", || memo_dyn(f, None))
}

// ---------------------------------------------------------------- effects

/// An app's effect made now, its first run once the view is drawn.
pub(crate) fn effect_now(f: impl FnMut() + 'static) -> Effect {
    effect_kept(f, false)
}

/// Each run is timed into the render log where renders are (air's `dev`),
/// as the component made it's (`effect`).
fn effect_kept(mut f: impl FnMut() + 'static, quiet: bool) -> Effect {
    if crate::tree::start().is_none() {
        return effect_run(Rc::new(RefCell::new(f)), quiet);
    }
    let c = crate::tree::current();
    effect_run(
        Rc::new(RefCell::new(move || {
            let t0 = crate::tree::start();
            f();
            crate::tree::effected(c, t0);
        })),
        quiet,
    )
}

fn effect_run(run: Run, quiet: bool) -> Effect {
    let e = rt(|rt| rt.alloc(Node { kind: Kind::Effect, run: Some(run), quiet, ..Node::default() }));
    rt(|rt| rt.later.push(Later::Effect(e)));
    flush_if_idle();
    Effect(e)
}

/// An effect, to stop before its view goes ([`Effect::dispose`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect(Key);

impl Effect {
    /// It runs no more (its cleanups run now).
    pub fn dispose(self) {
        dispose(self.0)
    }
}

/// Run `f` after the view is drawn, and again whenever what it read
/// changes, its own writes too (aio's `rerunOnSelfWrite: true`) (a hook).
#[track_caller]
pub fn effect(f: impl FnMut() + 'static) -> Effect {
    hook("effect", || effect_now(f))
}

/// [`effect`], but a signal it read and then wrote itself doesn't run it
/// again (aio's default `effect`): `log.update(|l| l.push(x.get()))` can't
/// loop on `log` (a hook).
#[track_caller]
pub fn effect_quiet(f: impl FnMut() + 'static) -> Effect {
    hook("effect", || effect_kept(f, true))
}

/// Run `f(deps)` once the view is drawn (a hook). A view runs once, so
/// `deps` are the values it was made with; what must be followed is read
/// from a signal or a cell part inside `f`, as in [`effect`].
#[track_caller]
pub fn watch<D: Clone + PartialEq + 'static>(deps: D, mut f: impl FnMut(D) + 'static) {
    hook("watch", move || _ = effect_now(move || f(deps.clone())))
}

/// Run `f` when the view goes away (a hook). What `f` starts (an `eval`,
/// a `spawn`) is no view's: it lives as long as its handle, or until done.
#[track_caller]
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    hook("on_cleanup", || cleanup(f))
}

/// Give the views below this one `f()`, made once; they read it with
/// [`context`]. Returns it (a hook).
#[track_caller]
pub fn provide<T: Clone + 'static>(f: impl FnOnce() -> T) -> T {
    // Given each time the body runs: a view built again (a hot reload) has
    // the value its hook kept, and an owner that holds no context yet.
    let v = hook("provide", f);
    provide_on(view_owner("provide"), v.clone());
    v
}

/// Give every view of the app `v` (the root's context), now.
pub fn provide_root<T: Clone + 'static>(v: T) -> T {
    let root = RT.with_borrow(|rt| {
        let mut at = rt.owner?;
        while let Some(p) = rt.node(at).and_then(|n| n.parent) {
            at = p;
        }
        Some(at)
    });
    match root {
        Some(r) => provide_on(Owner(r), v.clone()),
        None => panic!("air: provide_root is called in the app's views (no view runs here)"),
    }
    v
}

// -------------------------------------------------------------- callbacks

/// A function a view hands down (a prop's handler): `Copy`, made once
/// ([`callback`]) or from a closure (`Into`), ended with its owner.
pub struct Callback<A = (), R = ()> {
    key: Key,
    _t: PhantomData<fn(A) -> R>,
}

/// A handler prop: `EventHandler<MouseEvent>`.
pub type EventHandler<T = ()> = Callback<T, ()>;

impl<A, R> Clone for Callback<A, R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<A, R> Copy for Callback<A, R> {}

impl<A, R> PartialEq for Callback<A, R> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

type CallFn<A, R> = RefCell<Box<dyn FnMut(A) -> R>>;

impl<A: 'static, R: 'static> Callback<A, R> {
    /// One owned by the current owner.
    pub fn new(f: impl FnMut(A) -> R + 'static) -> Self {
        let f: Rc<dyn Any> = Rc::new(RefCell::new(Box::new(f) as Box<dyn FnMut(A) -> R>));
        let key = rt(|rt| rt.alloc(Node { kind: Kind::Signal, value: Some(f), ..Node::default() }));
        Self { key, _t: PhantomData }
    }

    /// Call it (in a batch: what it writes is drawn once).
    #[track_caller]
    pub fn call(&self, a: A) -> R {
        let f = RT
            .with_borrow(|rt| rt.node(self.key).and_then(|n| n.value.clone()))
            .unwrap_or_else(|| panic!("air: a callback called after the view that made it ended"));
        let f = f.downcast_ref::<CallFn<A, R>>().expect("air: a callback of another type");
        // Its batch drawn once it returned: a body that runs again then may hand it its latest closure.
        let r = {
            let _c = Batch::open();
            let mut f = f.try_borrow_mut().expect("air: a callback called from inside itself");
            f(a)
        };
        flush_if_idle();
        r
    }

    /// A component's body runs again with new props, whose scope is `to`:
    /// this handler, if of the ones before (made under `from`, which ends),
    /// lives on in `to` and calls what `next` calls, and `next` is it. What
    /// a handler or a task of the component holds across an `.await` then
    /// calls the latest closure, where it called one that had ended.
    pub(crate) fn hand_on(&self, next: &mut Self, from: Owner, to: Owner) {
        // Its closure until now is dropped outside the runtime's borrow (it may touch it).
        let _was = rt(|rt| {
            let f = rt.node(next.key)?.value.clone();
            let n = rt.node_mut(self.key).filter(|n| n.parent == Some(from.0))?;
            n.parent = Some(to.0);
            let was = std::mem::replace(&mut n.value, f);
            if let Some(o) = rt.node_mut(from.0) {
                o.owned.retain(|k| *k != self.key);
            }
            if let Some(o) = rt.node_mut(to.0) {
                o.owned.push(self.key);
            }
            *next = *self;
            was
        });
    }

    /// Its closure is `f` from now on (the same handler, its latest body's run).
    fn replace(&self, f: impl FnMut(A) -> R + 'static) {
        let cell = RT.with_borrow(|rt| rt.node(self.key).and_then(|n| n.value.clone()));
        if let Some(Ok(mut old)) =
            cell.as_ref().and_then(|c| c.downcast_ref::<CallFn<A, R>>()).map(|c| c.try_borrow_mut())
        {
            *old = Box::new(f);
        }
    }
}

impl<A: 'static, R: Default + 'static> Default for Callback<A, R> {
    /// One that does nothing (answers `R::default()`): a handler prop left out.
    fn default() -> Self {
        Self::new(|_| R::default())
    }
}

impl<A: 'static, R: 'static, F: FnMut(A) -> R + 'static> From<F> for Callback<A, R> {
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

/// A handler made once (a hook), so a prop that takes it keeps it; it
/// calls the closure of its body's latest run (a body that ran again, as
/// after a [`follow`], hands it the closure that sees that run's values).
#[track_caller]
pub fn callback<A: 'static, R: 'static>(f: impl FnMut(A) -> R + 'static) -> Callback<A, R> {
    let mut f = Some(f);
    let cb = hook("callback", || Callback::new(f.take().expect("made once")));
    if let Some(f) = f {
        cb.replace(f);
    }
    cb
}

// -------------------------------------------------------------- optimistic

/// What shows while actions are on their way ([`use_optimistic`]): `Copy`.
pub struct Optimistic<T: 'static, A: 'static> {
    shown: Memo<T>,
    base: Memo<T>,
    /// The actions added, and the base they were added on.
    pending: Signal<(Option<T>, Vec<A>)>,
}

impl<T, A> Clone for Optimistic<T, A> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, A> Copy for Optimistic<T, A> {}

impl<T: Clone + PartialEq + 'static, A: 'static> Optimistic<T, A> {
    /// The value shown: the base with the pending actions applied (subscribes).
    #[track_caller]
    pub fn get(&self) -> T {
        self.shown.get()
    }

    #[track_caller]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.shown.with(f)
    }

    /// Show `a` at once, until the base changes (the call landed or was refused) or [`clear`](Self::clear).
    pub fn add(&self, a: A) {
        let base = self.base.get_untracked();
        self.pending.update(|(on, acts)| {
            if on.as_ref() != Some(&base) {
                *on = Some(base);
                acts.clear();
            }
            acts.push(a);
        });
    }

    /// Drop the pending actions: the base shows (a call that failed and changed nothing).
    pub fn clear(&self) {
        self.pending.update(|(on, acts)| {
            *on = None;
            acts.clear();
        });
    }

    /// Actions are pending.
    pub fn pending(&self) -> bool {
        let base = self.base.get();
        self.pending.with(|(on, acts)| on.as_ref() == Some(&base) && !acts.is_empty())
    }
}

impl<T: std::fmt::Display + 'static, A> std::fmt::Display for Optimistic<T, A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.shown.fmt(f)
    }
}

/// An optimistic value (aio's `useOptimistic`, a hook): `base()` (what the
/// app holds: a cell's part, a resource) with each action [`add`](Optimistic::add)ed
/// since applied by `apply`, shown at once. A change of the base drops the
/// actions: the real answer is in. `clear` drops them too (a refusal that
/// changed nothing, which aio's hook can't tell).
#[track_caller]
pub fn use_optimistic<T: Clone + PartialEq + 'static, A: 'static>(
    base: impl Fn() -> T + 'static,
    apply: impl Fn(&T, &A) -> T + 'static,
) -> Optimistic<T, A> {
    let base = memo(base);
    let pending = signal(|| (None::<T>, Vec::<A>::new()));
    let shown = memo(move || {
        let b = base.get();
        pending.with(|(on, acts)| match on.as_ref() == Some(&b) {
            true => acts.iter().fold(b.clone(), |v, a| apply(&v, a)),
            false => b,
        })
    });
    Optimistic { shown, base, pending }
}

// ---------------------------------------------------------------- selector

/// Which key is selected, told per key (Solid's `createSelector`): a row
/// reading `sel.is(k)` re-runs only when its own answer flips, so moving a
/// cursor over 1000 rows re-runs two holes, not 1000.
pub struct Selector<K> {
    inner: Rc<SelectorInner<K>>,
}

struct SelectorInner<K> {
    current: RefCell<Option<K>>,
    /// A signal per key asked: no one's (the selector's end ends those
    /// left); one no reader follows goes once their count doubles.
    buckets: RefCell<HashMap<K, Signal<bool>>>,
    /// The count of buckets that next drops the unread ones.
    prune_at: Cell<usize>,
    /// Its computation: a read makes it first if it waits ([`pull`]).
    node: Cell<Option<Key>>,
}

impl<K> Clone for Selector<K> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

impl<K> PartialEq for Selector<K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

/// A selector made now, under the current owner (not a hook).
pub fn selector<K: Hash + Eq + Clone + 'static>(src: impl Fn() -> K + 'static) -> Selector<K> {
    let inner = Rc::new(SelectorInner {
        current: RefCell::new(None),
        buckets: RefCell::default(),
        prune_at: Cell::new(64),
        node: Cell::new(None),
    });
    let i = inner.clone();
    cleanup(move || i.buckets.take().into_values().for_each(|b| dispose(b.key)));
    let i = inner.clone();
    let node = effect_of(Kind::Memo, move || {
        let k = src();
        let old = i.current.borrow_mut().replace(k.clone());
        if old.as_ref() == Some(&k) {
            return;
        }
        let set = |key: &K, on: bool| {
            let b = i.buckets.borrow().get(key).copied();
            if let Some(b) = b {
                b.set_quiet(on)
            }
        };
        untrack(|| {
            batch(|| {
                if let Some(o) = &old {
                    set(o, false)
                }
                set(&k, true)
            })
        });
    });
    inner.node.set(Some(node));
    Selector { inner }
}

impl<K: Hash + Eq + Clone + 'static> Selector<K> {
    /// Is `k` the selected key? Tracked per key.
    pub fn is(&self, k: K) -> bool {
        if let Some(n) = self.inner.node.get() {
            pull(n);
        }
        let b = self.inner.buckets.borrow().get(&k).copied();
        let b = b.unwrap_or_else(|| {
            self.prune();
            let on = self.inner.current.borrow().as_ref() == Some(&k);
            let s = detached(|| Signal::new(on));
            self.inner.buckets.borrow_mut().insert(k, s);
            s
        });
        b.get()
    }

    /// Drop the buckets no reader follows, once their count reached
    /// [`SelectorInner::prune_at`] (rows whose keys come and go: a feed).
    fn prune(&self) {
        let i = &self.inner;
        if i.buckets.borrow().len() < i.prune_at.get() {
            return;
        }
        let mut gone = vec![];
        i.buckets.borrow_mut().retain(|_, b| {
            let read = RT.with_borrow(|rt| {
                rt.node(b.key).is_some_and(|n| n.subs.iter().any(|(e, r)| rt.node(*e).is_some_and(|n| n.runs == *r)))
            });
            if !read {
                gone.push(b.key);
            }
            read
        });
        i.prune_at.set((i.buckets.borrow().len() * 2).max(64));
        gone.into_iter().for_each(dispose);
    }
}

// ----------------------------------------------------------------- counts

/// What is alive on this thread's runtime: a leak shows here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// Signals, effects, holes, memos, owners, callbacks.
    pub nodes: usize,
    /// Of them, the ones that run (effects, holes, memos).
    pub effects: usize,
    /// Subscriptions that still reach a running effect.
    pub subscriptions: usize,
    /// Cleanups waiting for their owner.
    pub cleanups: usize,
}

/// What is alive on this thread's runtime now.
pub fn live() -> Live {
    RT.with_borrow(|rt| {
        let mut l = Live::default();
        for n in rt.nodes.iter().filter(|n| n.live) {
            l.nodes += 1;
            l.effects += n.run.is_some() as usize;
            l.cleanups += n.cleanups.len();
            l.subscriptions += n.subs.iter().filter(|(e, r)| rt.node(*e).is_some_and(|n| n.runs == *r)).count();
        }
        l
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_body_read_hint_is_for_the_apps_own_code() {
        let me = "crates/air/src/reactive.rs";
        assert!(!super::not_the_apps("src/lib.rs", me) && !super::not_the_apps("crates/notes/src/ui/list.rs", me));
        assert!(super::not_the_apps("crates/air/src/global.rs", me), "air's own read");
        assert!(super::not_the_apps("/home/u/.cargo/git/checkouts/aio-rs-1a2b/3c4d/crates/aio/src/kit/form.rs", me));
        assert!(super::not_the_apps(r"C:\Users\u\.cargo\registry\src\index\aio-rs-0.7.0\src\kit\form.rs", me));
    }

    use super::*;

    #[test]
    fn an_effect_reruns_only_for_what_it_read() {
        let ((a, b, runs), o) = scope(|| {
            let (a, b) = (Signal::new(1), Signal::new(10));
            let runs = Rc::new(Cell::new(0));
            let r = runs.clone();
            effect_of(Kind::Effect, move || {
                a.get();
                r.set(r.get() + 1);
            });
            (a, b, runs)
        });
        assert_eq!(runs.get(), 1);
        b.set(11);
        assert_eq!(runs.get(), 1, "b was never read");
        a.set(1);
        assert_eq!(runs.get(), 1, "the same value tells no one");
        a.set(2);
        assert_eq!(runs.get(), 2);
        batch(|| {
            a.set(3);
            a.set(4);
        });
        assert_eq!(runs.get(), 3, "a batch flushes once");
        o.dispose();
        assert_eq!(live(), Live::default(), "an owner frees all it made");
    }

    #[test]
    fn a_quiet_effect_is_deaf_to_its_own_writes_and_a_disposed_one_runs_no_more() {
        let runs = Rc::new(Cell::new(0));
        let ((s, other, e), o) = scope(|| {
            let (s, other) = (Signal::new(0), Signal::new(0));
            let r = runs.clone();
            let e = effect_kept(
                move || {
                    r.set(r.get() + 1);
                    other.get();
                    let v = s.get();
                    s.set(v + 1);
                },
                true,
            );
            (s, other, e)
        });
        assert_eq!((runs.get(), s.get_untracked()), (1, 1), "its own write: heard by others, not by it");
        other.set(1);
        assert_eq!((runs.get(), s.get_untracked()), (2, 2));
        e.dispose();
        other.set(2);
        assert_eq!(runs.get(), 2, "disposed: runs no more");
        o.dispose();
    }

    #[test]
    fn a_quiet_effects_own_write_is_its_own_untracked_too() {
        let runs = Rc::new(Cell::new(0));
        let ((s, other), o) = scope(|| {
            let (s, other) = (Signal::new(0), Signal::new(0));
            let r = runs.clone();
            effect_kept(
                move || {
                    r.set(r.get() + 1);
                    other.get();
                    let v = s.get();
                    untrack(|| s.set(v + 1));
                },
                true,
            );
            (s, other)
        });
        assert_eq!((runs.get(), s.get_untracked()), (1, 1), "written untracked: still its own");
        other.set(1);
        assert_eq!((runs.get(), s.get_untracked()), (2, 2));
        o.dispose();
    }

    #[test]
    fn a_rerun_disposes_what_the_last_run_made() {
        let (s, o) = scope(|| {
            let s = Signal::new(0);
            effect_of(Kind::Effect, move || {
                s.get();
                effect_of(Kind::Effect, move || {}); // dropped at once: it reads nothing
                Signal::new(s.get_untracked());
            });
            s
        });
        let before = live();
        s.set(1);
        s.set(2);
        assert_eq!(live(), before, "each run's signal replaced the last");
        o.dispose();
        assert_eq!(live(), Live::default());
    }

    #[test]
    fn a_selector_reruns_only_the_rows_that_flip() {
        let ((cur, runs), o) = scope(|| {
            let cur = Signal::new(0usize);
            let sel = selector(move || cur.get());
            let runs = Rc::new(Cell::new(0));
            for i in 0..100 {
                let (sel, r) = (sel.clone(), runs.clone());
                render(move || {
                    sel.is(i);
                    r.set(r.get() + 1);
                });
            }
            (cur, runs)
        });
        assert_eq!(runs.get(), 100);
        cur.set(1);
        assert_eq!(runs.get(), 102, "row 0 off, row 1 on");
        o.dispose();
        assert_eq!(live(), Live::default());
    }

    /// The entries looked at to tell repeat reads in one re-run of a hole that reads `n` signals.
    fn looked_in_a_rerun(n: usize) -> u64 {
        let (sigs, o) = scope(|| {
            let sigs: Vec<Signal<u64>> = (0..n).map(|i| Signal::new(i as u64)).collect();
            let s = sigs.clone();
            render(move || _ = s.iter().map(|s| s.get()).sum::<u64>());
            sigs
        });
        LOOKED.set(0);
        sigs[0].set(u64::MAX / 2);
        let looked = LOOKED.get();
        o.dispose();
        looked
    }

    #[test]
    fn a_hole_reading_many_signals_looks_at_each_read_once() {
        // A look through the reader's reads made it n^2 / 2 (2000: 2 million).
        assert_eq!(looked_in_a_rerun(2000), 2000);
        assert_eq!(looked_in_a_rerun(16_000), 16_000);
    }

    #[test]
    fn a_memo_tells_only_a_changed_answer() {
        let ((s, runs), o) = scope(|| {
            let s = Signal::new(1);
            let even = memo_now(move || s.get() % 2 == 0);
            let runs = Rc::new(Cell::new(0));
            let r = runs.clone();
            render(move || {
                even.get();
                r.set(r.get() + 1);
            });
            (s, runs)
        });
        s.set(3);
        assert_eq!(runs.get(), 1, "still odd");
        s.set(4);
        assert_eq!(runs.get(), 2);
        o.dispose();
        assert_eq!(live(), Live::default());
    }

    #[test]
    fn a_memo_read_after_a_write_in_the_same_batch_is_fresh_and_made_once() {
        let runs = Rc::new(Cell::new(0));
        let ((n, d), o) = scope(|| {
            let n = Signal::new(0);
            let r = runs.clone();
            let d = memo_now(move || {
                r.set(r.get() + 1);
                n.get() * 2
            });
            (n, d)
        });
        batch(|| {
            n.set(1);
            assert_eq!(d.get_untracked(), 2, "read in the batch that wrote what it reads");
            assert_eq!(d.with(|v| *v), 2);
        });
        assert_eq!((d.get_untracked(), runs.get()), (2, 2), "made again once, not again at the flush");
        o.dispose();
        assert_eq!(live(), Live::default());
    }

    #[test]
    fn context_is_found_up_the_owners_and_the_nearest_wins() {
        let ((), o) = scope(|| {
            provide_on(current_owner().unwrap(), 1u8);
            let ((), inner) = scope(|| {
                assert_eq!(try_context::<u8>(), Some(1), "from the owner above");
                provide_on(current_owner().unwrap(), 2u8);
                assert_eq!(context::<u8>(), 2, "its own is nearer");
                assert_eq!(parent_context::<u8>(), Some(1), "skipping its own");
                assert_eq!(try_context::<u16>(), None);
            });
            inner.dispose();
        });
        o.dispose();
        assert_eq!(try_context::<u8>(), None, "outside any owner");
    }

    #[test]
    fn a_write_guard_tells_on_drop_and_a_dead_signal_says_so() {
        let ((s, runs), o) = scope(|| {
            let s = Signal::new(vec![1]);
            let runs = Rc::new(Cell::new(0));
            let r = runs.clone();
            render(move || {
                s.with(|v| v.len());
                r.set(r.get() + 1);
            });
            (s, runs)
        });
        s.write().push(2);
        assert_eq!(runs.get(), 2);
        assert_eq!(*s.read_untracked(), [1, 2]);
        o.dispose();
        assert!(!s.alive() && s.try_write().is_none() && s.try_read_untracked().is_none());
    }
}
