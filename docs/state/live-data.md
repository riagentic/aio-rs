# Live data: what changes fast

A cell logs every call, for good: right for what a person did, wrong for a
meter that moves 20 times a second. This page says where each kind of fast
data goes. The question is always the same: **must it be there after a
restart?**

| The data | Where it goes |
|---|---|
| nothing to keep, shown as it comes (a level, a progress, tokens streaming in) | [`aio::ui::LiveValue`](#a-value-any-thread-sets): no call, no log |
| only one view needs it (hover, a drag) | a [`signal`](../ui/views.md#local-state-and-hooks) in that view |
| nothing to keep, but methods, rules, sync or `ax state` need it (what a probe found, who is online) | a cell of its own with [`persist = false`](#a-cell-that-is-never-saved) |
| a few live fields beside saved ones | `#[transient]` on them, and [`log_changes`](#live-fields-in-a-saved-cell) on the cell |
| kept, but many values in a burst (a slider, typing) | a saved cell with `coalesce` ([performance](../performance.md)) |
| kept, and big or endless (samples, a chat's whole text, files) | SQL rows or a [blob](../persistence/sql.md#blobs-files-and-big-data); the cell holds the summary |
| 60 frames a second (a waveform) | [drawn in the page](../ui/drawing.md#live-meters-draw-in-the-page), from where the data is |

Signs that fast data is in the wrong place: `ax heap <app>` shows one
cell's log far larger than its state; `ax events <app>` is full of the same
call; most of a cell's fields are `#[transient]` (`ax lint` hints at it).

## A value any thread sets

`LiveValue` is a `static` that any thread sets and the views follow,
within a frame (16 ms). Nothing is saved, logged or synced. When the work is
done, one call puts what must last into the cell:

```rust
use aio::ui::LiveValue;
use aio::ui::prelude::*;

#[aio::cell(persist)]
pub struct Chat {
    pub answers: Vec<String>,
}

#[aio::methods]
impl Chat {
    pub fn answered(&mut self, text: String) {
        self.answers.push(text);
    }
}

/// The answer as it streams in.
static TYPING: LiveValue<String> = LiveValue::new(String::new());

/// On any thread or task: tokens as they come, then one logged call.
fn stream(h: &aio::Handle<Chat>, tokens: &[&str]) {
    for t in tokens {
        TYPING.update(|text| text.push_str(t));
    }
    h.answered(TYPING.get()).unwrap();
}

#[component]
fn Typing() -> View {
    let text = TYPING.follow(); // a signal: what reads it follows each change
    rsx! { p { "data-t": "typing", "{text}" } }
}

# fn main() {
let h = aio::Handle::<Chat>::memory();
let mut ui = aio::testing::TestUi::new(Typing);
let worker = h.clone();
std::thread::spawn(move || stream(&worker, &["Hel", "lo"])).join().unwrap();
ui.settle();
assert_eq!(ui.text("typing"), "Hello");
assert_eq!(h.state().answers, ["Hello"]);
assert_eq!(h.store(|s| s.events().unwrap().len()), 1, "one event for the whole answer");
# }
```

- `set`, `update` and `get` work from any thread and never wait for the
  views: of many sets within a frame they show the last one.
- It is the process's, the same in every window. A value per item (a
  progress for each download) is a map in one `LiveValue`.
- `update` holds its lock while your closure runs: no slow work in it.

## A cell that is never saved

A live fact other code reads, guards or syncs is state, and state is a
cell. `#[cell(persist = false)]` keeps it in memory only: its calls never
reach the file, and it starts at its default each time.

```rust
use aio::prelude::*;

#[cell(persist = false)]
pub struct Probe {
    pub online: bool,
    pub ms: u32,
}

#[methods]
impl Probe {
    pub fn saw(&mut self, ms: u32) {
        (self.online, self.ms) = (true, ms);
    }
}

# fn main() {
let d = tempfile::tempdir().unwrap();
let file = d.path().join("state.db");
Handle::<Probe>::open(&file).unwrap().saw(12).unwrap();
assert!(!Handle::<Probe>::open(&file).unwrap().state().online);
# }
```

Views see a commit made off the UI thread at most once per
`aio::ui::BACKGROUND` (150 ms). A value that must show sooner is a
`LiveValue`.

## Live fields in a saved cell

`#[transient]` keeps a field out of the saved state. The call that set it
is still logged, with its arguments, so a poll each second writes a row
each second. `log_changes` logs what a call changed of the **saved** fields
instead: next to nothing for a live fact.

```rust
use aio::prelude::*;

#[cell(persist, log_changes)]
pub struct Server {
    pub name: String,
    #[transient]
    pub load: f32,
}

#[methods]
impl Server {
    pub fn rename(&mut self, name: String) {
        self.name = name;
    }
    pub fn polled(&mut self, load: f32) {
        self.load = load;
    }
}
# fn main() {}
```

When most fields are transient, split the cell: the saved ones in one, the
live ones in a cell with `persist = false`.

`#[transient]` is about saving only. Serde doesn't know it: the field is in
`serde_json::to_value(&state)`, in `ax state` and in what a synced copy
gets. `#[server]` keeps a field from clients ([visibility](visibility.md)).

## Calling a cell from a background task

A `Handle` is `Send` and cheap to clone; its methods are typed and work on
any thread. No `rt().spawn` with a method's name in a string is needed:

| From | Write |
|---|---|
| a method | `cx.run(Effect::new("scan", \|h: Handle<Scan>\| async move { .. h.found(x)? .. }))` ([effects](effects.md)) |
| a plain thread | `h.found(x)?` |
| an async task | `h.found(x)?` (a commit takes well under a millisecond); an async method's end: `h.scan(dir)?.await?` |
| an async task that calls in a tight loop | gather, then one call with the list: one commit for all |

A task outside every cell (a socket the app opened itself) is
`aio::rt().spawn(..)` with a cloned `Handle`; prefer an effect, which ends
with its cell and shows in `ax health`.
