# aio-rs for coding agents

`ax agent` is the brief an agent reads before it touches an aio-rs app:
the rules that protect the person first, then how aio-rs works, then every
verb. It is made from the code (the verb table, the brief's sections), so
it matches the `ax` installed.

```sh
ax agent              # the page
ax agent --min        # compact forms
ax agent --max        # with the deep sections (windows, run, auth, errors, api, cli, pitfalls)
ax agent --list       # the sections
ax agent ui           # one section in full
ax agent --json       # the same, addressable
```

The guide itself is one command away, offline, as written for the app's
aio-rs: `ax docs <your words>` prints the section that answers them,
`ax docs` the [index by question](questions.md) ([ax docs](clients/ax.md#ax-docs)).

The sections: `rules`, `model`, `practice`, `test`, `debug`, `ship`,
`new`, `cell`, `ui`, `sync`, `data`, `windows`, `run`, `auth`, `errors`,
`api`, `cli`, `pitfalls` (`ax agent --list` says which are deep, shown
only with `--max` or by name).

Every app `ax create` makes has an `AGENTS.md` (and a `CLAUDE.md` that
imports it): the rules and the loop below, inline, then the brief, `ax
docs` and this guide by URL (no path of the machine it was made on).

## The rules

1. Never kill by process match (`pkill`, `killall`): `ax stop <app>`.
2. Never take over the person's screen: an agent's windows go on a nested
   display (`ax dev` does it by itself when it has no terminal);
   `ax build --smoke` and UI tests run headless.
3. Never script around `ax`: assert with `ax expect`, watch with
   `ax state --watch`, read `--json`.
4. Learn before editing: read the brief, then the code around.
5. Check, run, test: `cargo check`, `ax dev <app> --detach`, tests that
   prove it. `--detach` runs it in the background (aio's `am start`), back
   once it is up, every method callable by `ax call`; a bare `ax dev`
   holds the agent's shell, and `ax start` runs the release build, whose
   door takes only `#[client]` methods.
6. Clean up only what you made: a throwaway app runs with
   `AIORT_DATA=<dir>` for every verb; done, `ax stop` and delete that dir.

## The loop

| Step | Verbs |
|---|---|
| understand | `ax agent`, `ax docs <your words>`, `cargo doc -p aio-rs --no-deps` (read the files, never `--open`) |
| run | `ax dev <app> --detach` (`ax start <app>`: the release build), then `ax wait <app> --idle` before driving its window (its page is up at start; what it mounts later, an island, may not be) |
| look | `ax state`, `ax events`, `ax surface`, `ax shot`, `ax logs` |
| act | `ax call`, `ax trigger` |
| prove | `ax expect`, `ax test <app>` |
| debug | [debugging](debugging/README.md) |

Porting an aio app: [migration](migration/README.md), keeping aio's
optimizations ([performance](performance.md)).

## A throwaway run

```sh
AIORT_DATA=/tmp/try-notes ax dev notes --detach
AIORT_DATA=/tmp/try-notes ax call notes counter add 2
AIORT_DATA=/tmp/try-notes ax expect notes counter count eq 2
AIORT_DATA=/tmp/try-notes ax stop notes
rm -rf /tmp/try-notes
```

The same `AIORT_DATA` on every verb reaches the same copy; its data, logs
and cache stay in that folder (only its sockets live under
`$XDG_RUNTIME_DIR/aio-rt`, else the temp dir). `ax dev`'s build takes
`ax call` on any method; `ax start` runs the app as its release does, so
only `#[client]` methods are called there, and `ax trigger` clicks as a
person does.

## The brief's view examples

Every example `ax agent ui` shows in backticks is in a block below: the
first compiles and runs (a doctest of aio-rs); each after it compiles
with a warning or fails to compile, as the brief says of it. A test of `ax` checks that each of the
brief's examples is here, so the brief can't show code that doesn't build.

```rust
use aio::ui::prelude::*;

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: u32,
    pub title: String,
}

#[aio::cell(id = "todo")]
pub struct Todo {
    pub items: Vec<Item>,
    pub title: String,
}

#[aio::methods]
impl Todo {
    pub fn add(&mut self, title: String) {
        self.items.push(Item { id: self.items.len() as u32, title });
    }
}

aio::client!(Todo, todo);

#[derive(Clone, PartialEq)]
pub enum Page {
    Home,
    Item(u32),
}

/// The last run's sum: shown by every view, never saved.
static REPORT: Global<Option<u64>> = Global::new(|| None);

fn sum(n: u64) -> u64 {
    (1..=n).sum()
}

mod page {
    use super::{Item, Page, REPORT, sum};
    use crate::prelude::*;

    #[component]
    pub fn App() -> View {
        use_live();
        let on = signal(|| true);
        let note = signal(|| Some("a note".to_string()));
        let page = signal(|| Page::Item(7));
        let items = part(|t| &t.items);
        rsx! {
            button { "data-t": "add",
                onclick: move |_| {
                    let title = todo().title.clone() + "milk";
                    _ = act!(add(title));
                },
                "Add"
            }
            button { "data-t": "run",
                onclick: move |_| _ = spawn_forever(async move { REPORT.set(aio::effect::off_thread("sum", sum, 1000).await.ok()); }),
                "Run"
            }
            div { "data-t": "on", if on.get() { p { "on" } } else { p { "off" } } }
            div { "data-t": "note", if let Some(n) = note.get() { p { "{n}" } } }
            div { "data-t": "page", match page.get() { Page::Home => p { "home" }, Page::Item(id) => p { "{id}" } } }
            ul { "data-t": "rows", for t in items.get() { li { key: "{t.id}", "{t.title}" } } }
            ul { "data-t": "rows-by-component", for t in items.get() { Row { key: "{t.id}", item: t } } }
            p { "data-t": "report", "{REPORT.get().unwrap_or_default()}" }
        }
    }

    #[component]
    fn Row(item: Item) -> View {
        rsx! { li { "{item.id}: {item.title}" } }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(page::App);
assert_eq!((ui.text("on"), ui.text("note"), ui.text("page")), ("on".into(), "a note".into(), "7".into()));
ui.click("add");
assert_eq!((ui.text("rows"), ui.text("rows-by-component")), ("milk".into(), "0: milk".into()));
ui.click("run");
ui.until_text("report", "500500");
assert_eq!(ui.read(&REPORT), Some(500500));
# }
```

A `for` row with no `key:` compiles, keyed by its place. That is the
wrong key once rows are reordered, removed or edited (a row's state stays
at the place): a dev build and `ax lint` warn. Give the row a key.

```rust
use aio::ui::prelude::*;
fn rows() -> View {
    rsx! { ul { for n in 0..3 { li { "{n}" } } } }
}
```

A `while` (or a `loop`):

```rust,compile_fail
use aio::ui::prelude::*;
fn count(mut n: u32) -> View {
    rsx! { while n > 0 { p { "{n}" } } }
}
```

A row that is a block: the key inside it keys nothing, so its rows are
keyed by their place too (`ax lint` warns). Work a row's values out in its
component.

```rust
use aio::ui::prelude::*;
#[derive(Clone, PartialEq)]
struct Item {
    id: u32,
}
fn rows(items: Signal<Vec<Item>>) -> View {
    rsx! { ul { for t in items.get() { { let id = t.id; rsx! { li { key: "{id}" } } } } } }
}
```

A field that isn't `Copy`, moved out of the state (an `Arc`): clone it.

```rust,compile_fail,E0507
#[aio::cell(id = "todo")]
pub struct Todo {
    pub title: String,
}

#[aio::methods]
impl Todo {}

aio::client!(Todo, todo);

fn title() -> String {
    let title = todo().title;
    title
}
# fn main() {}
```

A method called on the state is a call through the views' door, as aio's
`cell.add(x)`: its `Result` is the caller's (`act!(add(title))` logs a
refusal instead).

```rust
#[aio::cell(id = "todo")]
pub struct Todo {
    pub items: Vec<String>,
}

#[aio::methods]
impl Todo {
    pub fn add(&mut self, title: String) -> aio::Result {
        aio::ensure!(!title.is_empty(), "a title");
        self.items.push(title);
        Ok(())
    }
}

aio::client!(Todo, todo);

fn add(title: String) -> Option<String> {
    todo().add(title).err().map(|e| e.why)
}
# fn main() {}
```

## The brief's test example

Each example `ax agent test` shows in backticks is in this block, a
doctest of aio-rs, checked as the view examples are.

```rust
use aio::prelude::*;
use aio::testing::TestCells;

#[cell(id = "todo")]
pub struct Todo {
    pub items: Vec<String>,
}

#[methods]
impl Todo {
    pub fn add(&mut self, title: String) -> Result {
        ensure!(!title.is_empty(), "a title, please");
        self.items.push(title);
        Ok(())
    }
}

# fn main() {
let mut t = TestCells::new();
let h = t.cell::<Todo>();
h.add("milk".into()).unwrap();
assert_eq!(h.state().items.len(), 1);
assert!(h.add(String::new()).is_err(), "a refusal is an Err");
# }
```

## The brief's access and error examples

Those of `ax agent auth` and `ax agent errors`, checked the same way.

```rust
use aio::prelude::*;
use aio::testing::TestCells;
use std::collections::BTreeMap;

#[cell(shared)]
pub struct Docs {
    pub owners: BTreeMap<String, String>, // doc -> its owner
    pub edited: Vec<String>,
}

fn own_doc(d: &Docs, who: &Caller, doc: &str) -> bool {
    matches!(&who.by, By::User(u) if d.owners.get(doc) == Some(u))
}

#[methods]
impl Docs {
    #[client(allow = own_doc)]
    pub fn edit(&mut self, doc: &str) {
        self.edited.push(doc.into());
    }

    #[client(role = "admin")]
    pub fn give(&mut self, doc: String, to: String) {
        self.owners.insert(doc, to);
    }
}

fn say(e: &Rejected) -> String {
    match e.code {
        Some(Code::AccessDenied) => "sign in to do that".into(),
        _ => e.why.clone(),
    }
}

# fn main() {
let mut t = TestCells::new();
let h = t.cell::<Docs>();
h.give("plan".into(), "ana".into()).unwrap();
let ana = t.as_client(&h, Caller { by: By::User("ana".into()), role: None });
ana.edit("plan").unwrap();
assert!(ana.edit("budget").is_err(), "not her doc");
assert_eq!(say(&ana.give("plan".into(), "bo".into()).unwrap_err()), "sign in to do that");
assert_eq!(say(&Rejected::new("a title, please")), "a title, please");
# }
```
