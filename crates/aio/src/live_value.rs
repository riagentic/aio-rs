//! [`LiveValue`]: a value any thread sets and the views follow.
use crate::ui::Nudge;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// Views show a new value at most this often: a frame.
const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// A value any thread sets and the views show within a frame: a meter, a
/// progress, tokens as they stream. It is not saved, logged or synced: what
/// must last goes into a cell, once, when it is done
/// (docs/state/live-data.md).
///
/// ```
/// use aio::ui::LiveValue;
/// use aio::ui::prelude::*;
///
/// static LEVEL: LiveValue<u32> = LiveValue::new(0);
///
/// #[component]
/// fn Meter() -> View {
///     let level = LEVEL.follow();
///     rsx! { p { "data-t": "level", "{level}" } }
/// }
///
/// let mut ui = aio::testing::TestUi::new(Meter);
/// std::thread::spawn(|| LEVEL.set(7)).join().unwrap();
/// ui.settle();
/// assert_eq!(ui.text("level"), "7");
/// ```
pub struct LiveValue<T> {
    value: Mutex<T>,
    followers: Mutex<Vec<Weak<Nudge>>>,
}

fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl<T> LiveValue<T> {
    pub const fn new(value: T) -> Self {
        Self { value: Mutex::new(value), followers: Mutex::new(Vec::new()) }
    }

    /// Set it, from any thread; the views that follow it show it. Never
    /// waits for them: of many sets within a frame they show the last.
    pub fn set(&self, value: T) {
        self.update(|v| *v = value);
    }

    /// Change it in place (`TEXT.update(|t| t.push_str(token))`). `f` holds
    /// its lock: no slow work in it, and no other call on the same value.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let out = f(&mut lock(&self.value));
        lock(&self.followers).retain(|n| n.upgrade().inspect(|n| n.send()).is_some());
        out
    }

    /// What it is now, from any thread.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        lock(&self.value).clone()
    }

    /// In a view's body: a signal that follows it while the view is shown.
    #[track_caller]
    pub fn follow(&'static self) -> air::Signal<T>
    where
        T: Clone + PartialEq,
    {
        let shown = air::signal(|| self.get());
        air::task(move || {
            let nudge = Arc::new(Nudge::default());
            lock(&self.followers).push(Arc::downgrade(&nudge));
            async move {
                loop {
                    // Also what was set since the body ran.
                    let now = self.get();
                    if *shown.read_untracked() != now {
                        shown.set(now);
                    }
                    crate::ui::sleep(FRAME).await;
                    nudge.wait().await;
                }
            }
        });
        shown
    }
}
