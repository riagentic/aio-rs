# Views

Views are `rsx!` components written against `aio::ui`
(`use aio::ui::prelude::*;`): real HTML and CSS, drawn by air, aio-rs's
own fine-grained renderer ([air](../design/air.md)). A component's body
runs once, as it mounts; what follows state is its holes (every text,
attribute, child, `if` and `for` of its `rsx!` that isn't a literal),
each writing only its own part of the page when what it read changes.
The same views are drawn by the shared Electron runtime on the
desktop, by the system WebView on Android and by the browser for
`ax build --web` ([targets](../build/targets.md)). A cell holds the state;
a view reads it and calls its methods. Views need aio-rs's feature `kit`
(the app template has it).

- **Use a view** for everything a person sees. Keep state the app must keep
  (a selection worth restoring, a draft) in a [cell](../state/cells.md);
  view-only state (hover, an open menu) in a view's signals.
- **Not a view**: a command-line tool ([cli apps](../clients/cli-apps.md))
  or a headless service (`ax create --template service`).

## A cell's client

```rust
use aio::act;
use aio::ui::prelude::*;

#[aio::cell(persist, coalesce, id = "tasks")]
pub struct Tasks {
    pub items: Vec<String>,
    pub draft: String,
}

#[aio::methods]
impl Tasks {
    pub fn type_draft(&mut self, text: String) {
        self.draft = text;
    }

    pub fn add(&mut self) -> aio::Result {
        aio::ensure!(!self.draft.trim().is_empty(), "type a task first");
        self.items.push(std::mem::take(&mut self.draft));
        Ok(())
    }
}

// SOURCE, HANDLE, part(..), tasks() (the whole state), use_status(),
// use_pending(method), use_time_travel(), use_live() and the door act! calls.
aio::client!(Tasks, tasks);

#[component]
pub fn App() -> View {
    use_live(); // once, in the root: commits from effects reach the views too
    rsx! {
        main { Draft {} List {} }
    }
}

#[component]
fn Draft() -> View {
    let draft = part(|t| &t.draft); // a handle: a hole reading it follows `draft` only
    rsx! {
        form { onsubmit: move |e| { e.prevent_default(); _ = act!(add()); },
            input { "data-t": "draft", value: "{draft}",
                oninput: move |e| act!(type_draft(e.value())) }
            button { r#type: "submit", disabled: draft.with(|d| d.trim().is_empty()), "Add" }
        }
    }
}

#[component]
fn List() -> View {
    let items = part(|t| &t.items);
    rsx! {
        ul { "data-t": "list",
            for (i, item) in items.get().into_iter().enumerate() {
                Item { key: "{i}", text: item }
            }
        }
    }
}

/// A row by props: kept by its key while the list around it changes.
#[component]
fn Item(text: String) -> View {
    rsx! { li { "{text}" } }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(App);
ui.type_text("draft", "milk");
ui.click("AddButton");
assert_eq!(ui.text("list"), "milk");
# }
```

In the app's launcher, `main` sets the client's source before the window
opens; until then (in tests) the cell is an in-memory one:

```rust,ignore
// ax create's template (app/src/main.rs), compiled by ax's own tests:
let cfg = aio::config!();
let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
_ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
aio_shell::run(app::App, aio_shell::Window { width: 900, height: 640, ..aio_shell::Window::of(&cfg) }, &dirs)
```

### How it fits together

```text
aio.toml ─ aio::config!() ─ main.rs: SOURCE.set(Source::for_app(..)) ─ aio_shell::run(App, ..)
                                              │
  a person clicks ─ handler ─ act!(add()) ─ the cell's method ─ commit ─ the holes that read
                                                                   │     a changed field run again
                                     effects, schedules, sync ─────┘     (at most every 150 ms)
```

- A **cell** owns the state and its rules; its methods are the only way
  to change it, and every change is an event in its log.
- A **view** reads the state in its holes (`part(..)`, `name()`), shows it, and turns what
  a person does into calls (`act!`).
- The **window** (the shared Electron runtime, Android's WebView, a
  browser tab) shows the page the views make; nothing in a view depends
  on which one it is.
- The same views run headless in `TestUi` (a real page, no window), so
  every example on this page is a test.

### What `client!` makes

`aio::client!(Cell, name)` makes these, once per app instance (so once
per test):

| Item | What it is |
|---|---|
| `SOURCE` | where the cell lives (`aio::Source::for_app(&cfg, &dirs)`: this process's store, or a synced copy of a server's) |
| `part(\|c\| &c.field)` | a handle on one top-level field (`.get()`, `.with(\|v\| ..)`, `"{p}"`, `.ver()`); a hole reading it runs again only when it changes |
| `name()` | the whole state (`Arc<Cell>`); a hole reading it runs again on every commit; the body reads it once |
| `use_live()` | in the root, once: commits from effects, schedules and sync reach the views too |
| `use_status()` | how the copy stands: `online`, `pending`, `degraded`, `conn`, `last_sync`, `rtt` |
| `use_pending(Some("method"))` | calls of that method in flight (`None`: all), for a spinner |
| `use_time_travel()`, `time_travel(ask)` | the cell's history and steps through it (`kit::TimeTravelPanel`) |
| `act!(method(args))` | calls a method from a handler |
| `prelude` | a module with all of these and the view API (`aio::ui::prelude`): another module of the crate takes them with `use crate::prelude::*;` (`use crate::todo::prelude::*;` for a `client!` in `mod todo`) |

These are made where `client!` is called. A page module that uses
`part`, `act!` or `use_live` without them fails with `cannot find
function part` and `cannot find type Ui` (`ax dev` and `ax lint` say
which line to add):

```rust
#[aio::cell(id = "notes")]
pub struct Notes {
    pub count: u32,
}

#[aio::methods]
impl Notes {
    pub fn add(&mut self) {
        self.count += 1;
    }
}

aio::client!(Notes, notes);

mod page {
    use crate::prelude::*; // part, act!'s Ui, notes(), use_live, and the view API

    #[component]
    pub fn Page() -> View {
        use_live();
        let n = part(|c| &c.count);
        rsx! { button { "data-t": "add", onclick: move |_| act!(add()), "{n}" } }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(page::Page);
ui.click("add");
assert_eq!(ui.text("add"), "1");
# }
```

`aio::client!(Cell, name, name_at)` also makes `name_at(|c| value)`: a
[`memo`](#local-state-and-hooks) of a value made from the state, its
readers told when that value changes.

## Reading and calling

<!-- ask: show a cell in a view and call its methods -->

- `part(|c| &c.field)` is a handle on one top-level field; reading it
  in a hole or a `memo` (`.get()`, `.with(|v| ..)`, `"{p}"`) follows that
  field only. Read in the body (`let n = part(..).get();` before `rsx!`)
  it is read once, as the view mounts, and never follows. Pick the field, then index it (`part(|c| &c.rows).with(|r| r[i].clone())`,
  not `part(|c| &c.rows[i])`). `.ver()` is the field's stamp, for caches
  ([performance](../performance.md#1-read-fields)).
- `name()` reads the whole state. Use it in handlers, which don't
  follow anything; a dev build names, once, each view body that reads it
  (`[hint]` in the log). It is an `Arc` of the state, shared: a field
  that isn't `Copy` is cloned out, `notes().title.clone()` (`notes().title`
  alone is E0507, cannot move out of an `Arc`); `notes().title.len()` and
  other reads by reference need no clone. `client!` makes no getter per
  field: `name().field.clone()` already is one call, and a hole reads
  `part(|c| &c.title)`, which follows the field and clones it for you.
- `act!(method(args))` calls the method; a refusal is logged and gives
  `None`, an answer `Some(value)`. A handler may return it as it is
  (`move |_| act!(add(1))`): a handler returns nothing, an `Option`
  (dropped) or a future (run). Where more than one cell's client is in
  reach, name its module: `act!(notes.add(text))` calls through
  `notes::Ui`. The bare form needs only the client's `Ui` in
  scope (`use crate::prelude::*;` in another module), never the
  `<Cell>Calls` trait. A view's call shows at once; commits
  from effects, schedules and other threads reach the views at most once
  per `aio::ui::BACKGROUND` (150 ms). A streaming UI lowers it for the
  app: `aio::ui::set_background(Duration::from_millis(30))` in `main`.
- A refusal is the cell's last word, not the view's message: check the
  input in the view first (as `Draft` disables its button), so a person
  never meets a refusal they can't read.

## Components, props and children

A component is a function returning `View`; `#[component]` turns its
arguments into props. Its body runs once. A `Prop<T>` (or a `Signal`, a
`Part`) follows what it is given (`value: name.get()`) by itself, in the
holes that read it. A plain prop is read where the component is placed:
when what it read changes (`data: lookup(p.pid)`, its source loaded
later), the props are built again and, if they differ (`PartialEq`; a
type without it always does), the body runs again with them: its own
state (signals, memos, hooks), its children's and the page's nodes (the
focus, a field's text and selection, scroll) are kept, and its new view
takes the old one's place node by node. A hook keeps what its first run
made (an `effect`'s or a `memo`'s closure too): one that must follow a
prop takes it as a `Prop`. No remount: a keyed row stays
the same component. Rows that take their data by props and a key stay
put when the list around them changes; a row whose item itself changed
is made anew (the item is the row's identity with its key), and its new
view takes the old row's place in the page node by node: focus, a
field's text and selection, and scroll stay, so a row a person clicks or
types in is still the element they are in. Its own signals start
afresh: what must outlive an item's change lives in the item.

```rust
use aio::ui::prelude::*;

#[derive(Clone, PartialEq)]
struct Contact {
    id: u32,
    name: String,
    fav: bool,
}

/// `children` is what the caller puts inside; `note` may be left out.
#[component]
fn Panel(title: String, #[props(default)] note: Option<String>, children: View) -> View {
    rsx! {
        section { class: "card",
            h2 { "{title}" }
            {note.clone().map(|n| rsx! { p { class: "muted", "data-t": "note", "{n}" } })}
            {children}
        }
    }
}

#[component]
fn Contacts() -> View {
    let people = signal(|| {
        vec![Contact { id: 1, name: "Ada".into(), fav: true }, Contact { id: 2, name: "Linus".into(), fav: false }]
    });
    let field = signal(|| None::<std::rc::Rc<MountedData>>);
    let none = memo(move || people.with(Vec::is_empty));
    rsx! {
        Panel { title: "Contacts", note: "people you know",
            ul {
                for c in people.get() {
                    // key: what keeps a row's element (and its state) with its data
                    li { key: "{c.id}", class: aio::ui::cx(&[("row", true), ("fav", c.fav)]), "{c.name}" }
                }
            }
            if none.get() {
                p { "data-t": "empty", "No one yet" }
            }
            // A ref: the element, once mounted, for what only it can do.
            input { "data-t": "search", onmounted: move |e| *field.write() = Some(e.data()) }
            button { "data-t": "find",
                onclick: move |_| async move {
                    if let Some(el) = field.get() {
                        _ = el.set_focus(true).await;
                    }
                },
                "Find"
            }
            // `false` leaves a boolean attribute out.
            button { "data-t": "clear", disabled: none.get(), onclick: move |_| people.write().clear(), "Clear" }
            svg { "data-t": "dot", width: "8", height: "8", circle { cx: "4", cy: "4", r: "4" } }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Contacts);
assert_eq!(ui.count("li.fav"), 1);
assert_eq!(ui.text("note"), "people you know");
ui.click("find");
assert_eq!(ui.focused().as_deref(), Some("search"));
ui.click("clear");
assert!(ui.present("empty"));
assert!(ui.disabled("clear"));
assert_eq!(ui.count("li"), 0);
# }
```

| Prop form | Means |
|---|---|
| `name: String` | required |
| `#[props(default)] n: u32` | may be left out: `Default` |
| `#[props(default = 3)] rows: u32` | may be left out: that value |
| `value: Prop<String>` | follows the expression given (`value: name.get()`); `.get()` reads it in a hole; `Copy`, as a signal |
| `note: Option<String>` | may be left out (`None`); `note: "x"` gives `Some` |
| `hint: Prop<Option<String>>` | may be left out (`None`); takes `"x"`, an `Option`, or a signal of an `Option` |
| `children: View` | what the caller writes inside; may be left out (empty); takes text too (`label: "Save"`, `label: 7`) |
| `onpick: EventHandler<String>` | a handler the caller passes; `onpick.call(v)` |
| `#[props(extends = GlobalAttributes)] attributes: Vec<Attribute>` | any HTML attribute, spread with `..attributes` |

No prop needs `into`: every prop converts what it is given. A plain
prop (`label: String`) takes anything `Into` its type (`label: "Save"`,
`size: 5` for a `u8`); an `Option<T>` a `T`, what converts to one, or an
`Option` (`Some(500)` and `None` take the prop's type, as `500` does); a `Prop<T>` the same, or a `Signal`, `Memo` or `Prop` of one,
which it follows. `#[props(into)]` is accepted and changes nothing. The
one exception: a prop whose type names the component's own type
parameter (`items: Vec<R>`) takes exactly that type.

Left out, a prop is its `#[props(default)]` (`Default`) or
`#[props(default = e)]` value; an `Option`, a `Prop<Option<T>>` and a
`View` are `None` or empty without either; any other left out is a
compile error naming it.

### Markup

<!-- ask: write a list, an if or a match in rsx! -->

| Want | Write |
|---|---|
| text with values | `"{name} ({count})"` (format args; `{x:?}` too): a hole, following what it reads |
| text with `format!`'s arguments | `"By threads ({} per SM)", g.threads_sm` (as many as its `{}`s take, then `w = 2` named ones; `{x}` beside them still reads `x`) |
| a value that follows state | any expression in a text, attribute or `{child}`: `{n.get() * 2}`, `disabled: !ok.get()` |
| an attribute | `class: "row"`, `"data-t": "x"`, `"aria-label": "Close"`; any string (`String`, `&str`, `Cow`), number or `bool`: `title: t(&name.get())` |
| an attribute by condition | `"aria-label": if open { "Hide {c.name}" } else { "Show {c.name}" }`: a string an attribute or prop ends in (an `if`'s, a `match` arm's, a block's last) reads its `{…}`s as one written alone does; each is then a `String` |
| a value that may be absent | `title: tip` where `tip: Option<String>`: `None` leaves it out |
| classes by condition | `class: aio::ui::cx(&[("row", true), ("on", on)])` |
| each attribute once | a name given twice on one element or component is a compile error (classes go in one: `class: "a b"`, or `cx`) |
| inline style | `style: "width: {w}px"`, or one property: `width: "{w}px"` |
| a condition | `if on.get() { X {} } else { Y {} }`: swaps only when it flips |
| a value that may be absent | `if let Some(n) = note.get() { p { "{n}" } }`: made again when what it binds changes |
| a match | `match page.get() { Page::A => { A {} } Page::B(id) if id > 9 => p { "{id}" }, _ => {} }`: an arm's view is kept until another arm matches (one that binds names: until they change) |
| a repeat | `for`, never `while` or `loop` (refused): a view says what shows, not how long to repeat |
| a list | `for x in xs.get() { li { key: "{x.id}", .. } }` (`key:` on every row's first node: a row without one is keyed by its place, and a dev build and `ax lint` warn; items are `Clone + PartialEq`). A row's component keeps its state by its key while rows move, come and go |
| a fresh start | `key:` outside a list: `Editor { key: "{doc.id}", .. }` is made again (its state afresh) when the key changes |
| several roots | a component may return them side by side: `rsx! { A {} B {} }` |
| an element made elsewhere | `{elem}` where `elem: View` |
| trusted HTML | `div { dangerous_inner_html: "{html}" }`: never with text a person typed; the kit's `Markdown` is safe |
| SVG | `svg { path { d: "M0 0L8 8" } }`, attributes as SVG names them |

### Without `rsx!`

`h(tag)` builds an element as code (aio's `h()`): the same templates
and holes `rsx!` makes, for views made by a function, a generator or a
port of aio's `h()` code. `comp(Component, props)` places a component.

```rust
use aio::ui::prelude::*;

fn counter() -> View {
    let n = signal(|| 0);
    h("div")
        .attr("class", "counter")
        .attr_with("title", move || format!("{} clicks", n.get()))
        .child(h("button").attr("data-t", "add").on("click", move |_: MouseEvent| n.update(|v| *v += 1)).child("Add"))
        .child(h("p").attr("data-t", "n").child(n))
        .view()
}

# fn main() {
let mut ui = aio::testing::TestUi::new(counter);
ui.click("add");
assert_eq!(ui.text("n"), "1");
# }
```

| Call | Does |
|---|---|
| `.attr(name, v)` | an attribute: a string, a `bool`, an `Option`, a `Signal` or `Memo` (followed) |
| `.attr_with(name, \|\| v)` | an attribute that follows what the closure reads |
| `.on(event, \|e: MouseEvent\| ..)` | a handler (`"click"`, `"input"`: the DOM's names); its event type says its data |
| `.child(c)`, `.children(cs)` | text, a number, a view, an element, an `Option`, a `Signal` (followed) |
| `.child_with(\|\| c)` | a child that follows what the closure reads |
| `.view()` | the `View`; an `H` is a child as it is |
| `comp(Row, RowProps { .. })` | component `Row`, in the tree by its name |

Inside `h("svg")` the elements are SVG's. `rsx!` stays the shorter way
to write markup: it checks props at compile time and `ax dev` reloads its
markup without a build.

### Events

<!-- ask: stop a key's or the pointer's default action -->

| Handler | Gets | Typical |
|---|---|---|
| `onclick`, `ondoubleclick`, `oncontextmenu` | `MouseEvent` | `move \|_\| act!(save())` |
| `oninput`, `onchange` | `FormEvent`: `e.value()`, `e.checked()` | a field |
| `onsubmit` | `FormEvent` | `e.prevent_default()`, then the call |
| `onkeydown`, `onkeyup` | `KeyboardEvent`: `e.key()`, `e.modifiers()` | a field's Enter |
| `onfocus`, `onblur` | `FocusEvent` | |
| `onpointerdown`, `onpointermove`, `onwheel` | `PointerEvent`, `WheelEvent` | a drag |
| `onmounted` | `MountedEvent`: `e.data()` | focus, scroll, measure |
| `onscroll`, `onresize` | | |

- A handler may be `async` (`move |_| async move { .. }`): it runs as a
  task of the component, dropped with it. A branch or a row of the component drawn
  again stops none of it.
- An event that reaches an element drawn again meanwhile (sent by the
  page before the redraw) is dropped; a dev build says so once per event
  name on the [diagnostic bus](../debugging/errors.md#hearing-problems-in-code) (`ui:stale-event`).
- `e.stop_propagation()` keeps the event from the elements around;
  `e.prevent_default()` keeps the page from what it does of itself. It
  works where the page waits for the handler: a `keydown` in a desktop
  window (while the app answers within 50 ms), and every event in a web
  build (wasm), in the handler's own run (not after an `await`). For the
  rest (the pointer in a window, Android, a tab served by the process, a
  key that must hold on a slow machine) name it on the element with
  `data-aio-prevent` ([kit](kit.md#keys)). A dev build says once
  (`ui:prevent-default`) when a call came too late.
- The pointer's defaults the same way: `"data-aio-prevent": "pointerdown
  wheel contextmenu auxclick"` (and `pointermove`, `pointerup`) on the
  element keeps them from the browser in the page, synchronously: no
  scroll, no context menu, no middle-click paste (a kept `pointerdown`
  sends no `mousedown`, as in any browser; `click` still comes).
  `"data-aio-capture": true` takes the pointer on a press inside
  (`setPointerCapture`): its moves and release reach the element until
  it is let go, out of it too. A canvas needs no page script:

  ```rust
  use aio::ui::prelude::*;

  #[component]
  fn Sheet() -> View {
      let (held, moves) = (signal(|| false), signal(|| 0u32));
      rsx! {
          div { class: "sheet", "data-aio-prevent": "pointerdown wheel contextmenu", "data-aio-capture": true,
              onpointerdown: move |_| held.set(true),
              onpointermove: move |_| if held.get() { moves += 1 },
              onpointerup: move |_| held.set(false),
              "{moves}"
          }
      }
  }
  # fn main() {}
  ```
- A key that should work anywhere in the window is a global key
  (`aio::kit::use_global_key`), not an `onkeydown` on a `div`.

## Local state and hooks

<!-- ask: keep state that belongs to one view -->

State only a view needs (an open menu, a hover, a half-typed search)
lives in a view's signals; state the app keeps lives in a cell. What keeps
something for a view (`signal`, `memo`, `effect`, `watch`, `once`,
`on_cleanup`, `provide`, `callback`, `task`, `resource`, the kit's `use_…`)
is called at the top of a component: they are matched by the order they
are called in, so never call one behind an `if`, in a loop, or after an
early `return`.

```rust
use aio::ui::prelude::*;

/// One per app instance (per test), shared by every component.
static THEME: Global<&'static str> = Global::new(|| "light");

#[component]
fn Counter() -> View {
    let mut n = signal(|| 1);
    let double = memo(move || n.get() * 2); // follows `n`
    let log = signal(Vec::<i32>::new);
    // Runs once the view is drawn, again when what it reads changes.
    effect(move || log.write().push(double.get()));
    rsx! {
        button { "data-t": "inc", onclick: move |_| n += 1, "{n}" }
        p { "data-t": "double", "{double}" }
        p { "data-t": "seen", "{log.read_untracked().len()}" }
        button { "data-t": "theme", onclick: move |_| *THEME.write() = "dark", "{THEME}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Counter);
ui.click("inc");
ui.click("inc");
assert_eq!(ui.text("double"), "6");
ui.click("theme");
assert_eq!(ui.read(&THEME), "dark");
# }
```

| Item | Is | aio (AIR) |
|---|---|---|
| `signal(\|\| v)` | a `Copy` value of this component; `n.get()` reads (a copy), `n.with(\|v\| ..)` and `n.read()` borrow, `n.set(v)` (readers told only if it differs), `n.update(\|v\| ..)`, `n.write()`, `n += 1`, `n.toggle()`, `"{n}"` | `useLocal`, `useSignal` |
| `static S: Global<T> = Global::new(\|\| v)` | one value for the whole app (per app instance), the same methods | module-level `signal()` |
| `.get_untracked()`, `.with_untracked(..)`, `.read_untracked()`, `untrack(\|\| ..)` | reads without following | `.peek()`, `untrack` |
| `memo(move \|\| ..)` | a derived value, re-made when what it reads changes; equal answers wake no reader | `computed()`, `useMemo` |
| `static M: TrackedMemo<K, V> = TrackedMemo::new(\|k\| ..)`, `M.get(&k)` | values made from state, by key, one cache for every component (per app instance): a hit follows what making it read, as a miss does, and is made again once that changed; `.max(n)` keeps the `n` used last | `trackedMemo()` |
| `use_optimistic(move \|\| base, \|v, a\| ..)` | the base (a part, a resource) with each `add(a)`ed action applied, shown at once; dropped when the base changes, or by `clear()` (a refusal that changed nothing); `pending()` | `useOptimistic` |
| `effect(move \|\| ..)` | runs once the view is drawn, again when what it reads changes, its own writes too; returns an `aio::ui::Effect` (not in the prelude: `aio::Effect` is a cell's), `e.dispose()` stops it | `effect(fn, { rerunOnSelfWrite: true })`, `useEffect` |
| `effect_quiet(move \|\| ..)` | `effect`, but a signal it read and then wrote itself doesn't run it again, so `log.update(\|l\| l.push(x.get()))` can't loop | `effect()` |
| `resource(move \|\| async move { .. })` | an async value, re-run when what it reads changes; `.get()` is `None` until ready, `.suspend()?` waits under a `Suspense`; `.restart()`, `.mutate(v)` shows `v` at once (the next load replaces it), `.dispose()` loads no more | `useResource`, `resource()` |
| `seeded_resource(move \|\| async move { .. })` | `resource` whose value a served page carries: the server waits for it while the page streams, the page's first frame starts from it ([server rendering](#server-rendering-and-hydration)); its value is `Serialize` and `Deserialize` | none |
| `watch(deps, move \|deps\| ..)` | runs once the view is drawn, again when `deps` (values the view made, e.g. of its props) differ | |
| `on_change(move \|\| .., \|next, prev\| ..)` | runs when the first closure's value changes (not at the start), with the old one; only what it reads is followed, the second runs untracked | `watch(source, fn)`, `effect(on(..))` |
| `callback(move \|x\| ..)` | a handler made once, for a prop: the same handler on every run of the body, calling the latest run's closure | `useCallback` |
| `task(move \|\| async move { .. })` | work for the view's life: started at mount, stopped at unmount | `onMount` + a loop |
| `once(\|\| ..)` | made once, as the view mounts | `onMount`, `useRef` |
| `on_cleanup(\|\| ..)` | runs as the component goes (unmount) | `onCleanup`, `onUnmount` |
| `spawn(async move { .. })` | a task of the component, dropped with it (in a handler; in the body, `task`) | |
| `spawn_forever(async move { .. })` | a task of the app, outliving the view that started it | |
| `provide(\|\| v)`, `context::<T>()`, `try_context::<T>()` | a value for every component inside | `createContext`, `useContext` |
| `eval(js)`, `e.data().eval(js)` | a script in the page (on an element: `el` in it): `aio.send(v)` hands a value to the view (`.recv::<T>().await`), `aio.sendBytes(u8)` an `ArrayBuffer`'s or a typed array's bytes as they are (`.recv_bytes().await`: audio, a file, no JSON or base64), `.send(v)` one to it (`await aio.recv()`), `return v` ends its body (`.join::<T>().await`), values typed by `EvalExt` (in the prelude); one that returned still sends (its listeners, its timers) and still takes `.send(v)` (a listener's `await aio.recv()`) while a handle on it lives; when its view ends or its last handle drops the page is told: what it sends from then on goes nowhere | |
| `aio::kit::use_context_select(\|t: &T\| ..)` | a part of a context, followed only when it changes | `useContextSelector` |
| `aio::kit::use_id("tab")` | a stable, unique id for `aria-controls`, `for` | `useId` |
| `aio::kit::use_held(&pool, key)` | a held resource for this view, let go when the key changes or the view goes | `useResource` (a held one) |
| `aio::kit::use_frame(active, \|since_start, since_last\| ..)` | runs once a frame while `active` | `useRaf` |
| `aio::kit::use_interval(every, active, \|\| ..)` | a timer while `active` | `useInterval` |
| `aio::kit::use_window_event(\|e\| ..)` | the window's pointer, wheel, key and resize events (inside `GlobalKeys`) | `onWindowEvent` |
| `aio::kit::use_window_listener(kind, \|e\| ..)` | any event type the window hears, each one, as JSON | `onWindowEvent(type)` |
| `aio::kit::use_back_button(\|\| ..)` | takes Back while the view lives ([routing](routing.md#back)) | `onBackButton` |

### App-lifetime state that isn't saved

A value the views show for as long as the app runs, but that nobody
wants back after a restart (a run's report, a scan's result), is no
cell field: a cell saves it and logs each change. It is a `Global`,
filled by work that outlives the view that started it:

- `static REPORT: Global<T>`: one value per app instance (per test),
  shown by any view, kept when the view that asked goes away.
- `spawn_forever(async move { .. })`: the work, outliving its view (a
  `spawn` or `task` stops with its component).
- `aio::effect::off_thread(key, f, input)` inside it for CPU-heavy work:
  a worker thread (a Web Worker in a browser), so the window stays
  responsive.

State a person would want back after a restart belongs in a cell; state
of one view only (a hover, an open menu), in its `signal`s; a value only
a view needs while it shows, in a `resource`.

```rust
use aio::ui::prelude::*;

/// The last run's sum: shown by every view, never saved.
static REPORT: Global<Option<u64>> = Global::new(|| None);

fn sum(n: u64) -> u64 {
    (1..=n).sum()
}

#[component]
fn Run() -> View {
    rsx! {
        button { "data-t": "run",
            onclick: move |_| _ = spawn_forever(async move {
                REPORT.set(aio::effect::off_thread("sum", sum, 1000).await.ok());
            }),
            "Run"
        }
        p { "data-t": "report", "{REPORT.get().unwrap_or_default()}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Run);
ui.click("run");
ui.until_text("report", "500500");
assert_eq!(ui.read(&REPORT), Some(500500)); // a test reads a Global as it is
# }
```

### Lifecycle

| Moment | Write |
|---|---|
| mount | the component's body (once, and again with new props: its hooks hand back what they made); `once(\|\| ..)`: runs once, its value kept |
| when what it read changed | `effect(move \|\| ..)` |
| the element is in the page | `onmounted: move \|e\| ..` on it |
| a change | the holes that read it: keep them free of side effects |
| unmount | `on_cleanup(\|\| ..)`; tasks from `spawn` and async handlers stop by themselves |

Children are drawn before their parents' effects run, so a parent's
`effect` sees its children mounted. Everything a component started
with `spawn`, `task`, `use_frame`, `use_interval` or a hook of the kit stops with
it: there is nothing to clean up by hand.

### Errors

A component may return an error with `?`; the nearest `ErrorBoundary`
shows its `fallback` (given the error's text) instead of the children
that failed:

```rust
use aio::ui::prelude::*;

#[component]
fn Amount(text: String) -> View {
    let n: u32 = text.parse()?; // a parse error fails this view
    rsx! { p { "data-t": "amount", "{n}" } }
}

#[component]
fn App() -> View {
    let broken = signal(|| false);
    rsx! {
        button { "data-t": "break", r#type: "button", onclick: move |_| broken.set(true), "Break" }
        ErrorBoundary {
            fallback: |_: String| rsx! { p { "data-t": "oops", "Can't show that amount" } },
            if broken.get() {
                Amount { text: "twelve" }
            } else {
                Amount { text: "12" }
            }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(App);
assert_eq!(ui.text("amount"), "12");
ui.click("break");
assert!(ui.present("oops"));
# }
```

The fallback may try again (aio's boundary reset): `retry()` in its body
gives the boundary's `Retry`, and `r.retry()` makes the children anew;
one that fails again shows the fallback again.

```rust
use aio::ui::prelude::*;

#[component]
fn Retrying() -> View {
    rsx! {
        ErrorBoundary {
            fallback: |e: String| {
                let r = retry();
                rsx! { button { "data-t": "again", onclick: move |_| r.retry(), "Try again ({e})" } }
            },
            Amount { text: "twelve" }
        }
    }
}
# #[component]
# fn Amount(text: String) -> View {
#     let n: u32 = text.parse()?;
#     rsx! { p { "{n}" } }
# }
# fn main() {
let mut ui = aio::testing::TestUi::new(Retrying);
ui.click("again");
assert!(ui.present("again"), "still failing: the fallback again");
# }
```

A view waiting for a [`resource`](#local-state-and-hooks) (`res.suspend()?`)
shows the nearest `Suspense { fallback: rsx! { .. }, .. }`'s fallback until
it loads. A panic in a view's code (its body, a hole, a handler or
`onmounted`, an effect, a task, a cleanup) is caught as an error is: the
nearest boundary shows its fallback, given the panic's message, so one
view's bug ends that view, not the window; with no boundary above, the
window logs it and goes on. It is still a bug: the log says where it
happened, and `TestUi` fails the test when no boundary is above. A build
that aborts on a panic (`panic = "abort"` in a profile, and a browser
build, wasm32, always) still ends there. An error a handler returns isn't
a boundary's: a refused call through `act!` is logged and gives `None`.

## Server state in a view

| Read | Gives | For |
|---|---|---|
| `part(\|c\| &c.field)` | a handle on one field, followed | everything shown |
| `use_status()` | `Status { online, pending, degraded, conn, last_sync, rtt }` | an offline banner |
| `aio::kit::ConnectionStatus { status: use_status().get() }` | the kit's "Reconnecting…" pill | once, in the root |
| `use_pending(Some("save"))` | calls of `save` in flight | a spinner on its button |
| `use_time_travel()` + `aio::kit::TimeTravelPanel` | the cell's history, Ctrl+. to open | a dev panel |

A synced copy shows a call at once and confirms it with the server
later; a refusal rolls the view back ([sync](../state/sync.md)). There is
no separate optimistic layer to keep: the copy is it. A value the copy
doesn't predict (a call with `#[client(predict = false)]`, another app's
answer, a resource) is shown ahead of its answer with `use_optimistic`
([hooks](#local-state-and-hooks)).

```rust
use aio::act;
use aio::ui::prelude::*;

#[aio::cell(persist, id = "drafts")]
pub struct Drafts {
    pub saved: u32,
}

#[aio::methods]
impl Drafts {
    pub fn save(&mut self) {
        self.saved += 1;
    }
}

aio::client!(Drafts, drafts);

#[component]
fn App() -> View {
    use_live();
    let status = use_status();
    let busy = use_pending(Some("save"));
    let saved = part(|d| &d.saved);
    rsx! {
        aio::kit::ConnectionStatus { status: status.get() }
        button { "data-t": "save", r#type: "button", disabled: busy.get() > 0, onclick: move |_| act!(save()),
            if busy.get() > 0 { "Saving…" } else { "Save" }
        }
        p { "data-t": "saved", "{saved}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(App);
ui.click("save");
assert_eq!(ui.text("saved"), "1");
assert_eq!(ui.text("save"), "Save");
# }
```

## Coming from aio's AIR or React

| aio (AIR) | aio-rs (`aio::ui`) |
|---|---|
| `<li class="row" data-t="x">{name}</li>` | `li { class: "row", "data-t": "x", "{name}" }` |
| `{items.map(i => <Row key={i.id} />)}` | `for i in items.get() { Row { key: "{i.id}" } }` |
| `{cond && <X />}` | `if cond.get() { X {} }` |
| `onClick={() => ..}` | `onclick: move \|_\| ..` |
| `signal(0)` at module level | `static N: Global<i32> = Global::new(\|\| 0);` |
| `useLocal(0)` in a component | `let n = signal(\|\| 0);` |
| `computed(() => a.value * 2)` | `let double = memo(move \|\| a.get() * 2);` |
| `effect(() => …)` | `effect(move \|\| …)` |
| `onMount` / `onCleanup` | `once(..)` / `on_cleanup(..)` |
| `useRef()` on an element | `onmounted: move \|e\| *el.write() = Some(e.data())` |
| `batch(..)` | nothing: a handler's writes reach the page in one flush |
| `untrack(..)` / `.peek()` | `.get_untracked()`, `.read_untracked()` |
| `<Show when>` / `<For each>` | `if` / `for` inside `rsx!` |
| `ErrorBoundary` | `ErrorBoundary { fallback: \|e: String\| rsx! { .. }, children }` |
| `<Suspense>` | `Suspense { fallback: rsx! { .. }, children }` |
| `afterRender(() => el.scrollIntoView())` | `"data-aio-reveal"` on the element, or `onmounted` |
| `useAio()` (all state) | `name()`, or better `part(..)` per field |
| `cell.field` read in a component | `part(\|c\| &c.field)`, read in a hole |
| `cell.method(x)` from a handler | `act!(method(x))` |
| `useConnected()` | `use_status()` |
| `cell.method.pending()` | `use_pending(Some("method"))` |
| `useHead({ title })` | `aio_shell::page::use_head(Head::title(..))` |
| `useState` / `useEffect` / `useMemo` (React) | `signal` / `effect` / `memo`, with no dependency arrays: they follow what they read |
| a React component | an island: `aio::kit::Island::react` ([islands](islands.md)) |

What changes in the way of thinking:

- **What runs again.** AIR re-renders the components that read a
  signal; air runs a component's body once, and what read a changed
  signal runs again: a hole (a text, an attribute, a child, an `if`, a
  `for`), a `memo` or an `effect`, never the body.
  State read once at the top of the body is a snapshot; props follow only
  as `Prop<T>`. Rows by props, parts by field: [performance](../performance.md).
- **No dependency arrays.** Memos and effects follow what they read, as
  AIR's do; React's `[deps]` have no counterpart.
- **Types.** Props, routes, a cell's fields and its methods' arguments
  are checked by the compiler; a misspelt field is a build error, not
  `undefined`.

## Server rendering and hydration

A served app's page is rendered on the server for each viewer, streamed,
then hydrated by the web build (aio's `renderToString`, `renderToStream`,
`collectHead` and `hydrate`). One call on the app's `Http`:
`Http::default().shell("dist/notes-web").painted(App)`.

- **What is painted.** `App` at the address asked (the `router!` starts
  there), with each served cell as that viewer's socket shows it: no
  `#[server]` field, `visible` applied, by its role. A visitor with no key
  and no session (a public sign-in page) sees empty cells.
- **The head.** What the views ask with `use_head` (title, `<meta>`,
  `<link>`) is in the page's `<head>`; the page's view finds it there and
  writes nothing again.
- **The state.** The page carries the cells it was painted with (a JSON
  script, `aio::ui::SEED_ID`); `Remote::open` starts from it (unless this
  browser kept a newer copy) and links meanwhile, so the first frame is
  the paint's, with no wait for the socket.
- **Hydration.** The view's first frame takes the painted nodes over in
  place: their ids, listeners and values move to them. Nothing is
  redrawn, so there is no flash and the scroll, focus and typed text stay
  (what was typed before the view ran is sent to it as an `input`). A text
  or an attribute that differs is written; a node of another kind is
  replaced, and the console says how many. A dev build's tooling (the
  Redux DevTools bridge) runs beside the app (`Root::beside`), not in
  `#main`, so a dev build hydrates node for node too.
- **Streamed.** A `Suspense` whose children wait for a
  `seeded_resource` shows its fallback in the page sent at once. The
  server keeps the views while those load (up to 5 s), then sends each
  one's children in place of its fallback, with the values they loaded.
  The page's script puts them in place as they arrive, before the view
  runs; the view's first frame starts from those values, with no load of
  its own, so it hydrates what came. No script is sent inline (the
  values are a JSON block). A plain `resource` is the client's to load:
  the server shows its fallback and sends no later value.
- **Only navigations are painted.** A script's fetch of the page (the
  service worker's offline copy) gets the shell as built. A client-server
  app's worker asks the server for each navigation first, so it is
  painted fresh; offline, the worker's shell starts the page as before.
- **Without a server.** `aio::ui::paint(App, &viewer, seed)` renders one
  page to a `Paint` (body, title, head with the seed);
  `air::ssr::render_to_string(view)` is the markup alone, and
  `air::ssr::stream(view, ..)` the markup now and each waiting view later.
- **How it renders.** A server root sends no edits: each template is
  kept as an instance with what its holes wrote, and the markup is written
  from them. A hole that reads no signal runs once and leaves nothing
  behind; one that reads runs as in a page, so a resource that loads, a
  `Suspense` and an `ErrorBoundary` settle as the client's would. Every
  SSR test checks the server's markup against the client's settled page
  (`TestPage::markup`).

Measured (`aio-cli`'s `a_served_page_is_painted_on_the_server_then_hydrated_in_place`,
loopback, median of 6): the board's rows show 7 ms after the navigation
painted, 35 ms when the page draws them itself (the module fetched,
compiled and linked first). On a real network the gap is the module's
download and a round trip more.

Streamed (`a_streamed_page_shows_at_once_and_fills_in_what_waited_before_its_view_hydrates`,
a view waiting 150 ms for its data, median of 5): the first byte comes
at 3 ms and the fallback shows at 9 ms; the count is in place at 155 ms,
as the last byte comes. A page rendered whole would send its first byte
then (154 ms).

Render speed (`cargo run --release -p aio-rs-air --example ssr_speed`,
a table of rows, three cells each, median of many renders):

| Rows | air | aio's `renderToString` |
|---|---|---|
| 2 | 1.9 µs | 4.7 µs |
| 50 | 27 µs | 100 µs |
| 1000 | 0.45 ms | 2.5 ms |

Rows from a signal cost 5% more (the list follows it).

## Gaps against aio

- **The React compat layer** (AIR running React-named hooks): real React
  runs instead, not an emulation of it: a React tree is an island of the
  page, its props and events typed both ways, or a served page of its
  own, and reads and calls the same cells through the JS client's hooks
  (`useCell`, `useCall`, `useStatus`; [step by
  step](islands.md#coming-from-aios-react-compat)). `rsx!` views keep one
  renderer, so events, focus, the audits and `TestUi` paths are the same
  on every page.

## The page

`aio::ui::window` has what a view asks of the page and the window around
it. No script of your own is needed for these. A library crate that
depends only on `aio` reaches them; `aio_shell::page` names the same
functions.

| Call | Does |
|---|---|
| `copy(text).await` | puts text on the clipboard; `false` if the page was refused |
| `reveal(selector, center)`, `reveal_id(id, center)`, `scroll_into_view(selector)` | scrolls an element into view (smooth to the top or centre; or immediately to its nearest edge) |
| `set_scroll(selector, y)`, `scroll_to(selector, x, y)`, `focus(selector)` | sets a scroll position (one axis, or both), moves the keyboard's focus |
| `next_frame().await` | waits for the page's next animation frame (after a change that needs layout) |
| `caret(selector).await`, `selection(selector).await`, `set_selection(selector, s)`, `insert_text(selector, text)` | a field's caret and selection, as `MountedData`'s ([below](#a-text-fields-selection)), for a field the view didn't draw |
| `pick(&Pick { .. }).await`, `pick_many`, `pick_file().await`, `save(&Save { .. }).await` | the system's open and save dialogs; the answer is a path |
| `aio::ui::save_file(name, mime, &bytes)` | hands the person bytes as a file (a Save dialog in a window, a download in a browser) |
| `open_path(path).await`, `reveal_path(path).await`, `show_logs().await` | a file or folder in its default app, a file shown in its folder, the app's logs folder |
| `print()` | the print dialog |
| `minimize()`, `maximize()`, `fullscreen(on)`, `hide()`, `show()`, `close()`, `quit()` | the window's verbs; `close` is the title bar's close, `quit` ends the app's run |
| `set_size(w, h)`, `set_position(x, y)`, `center()` | the window's size and place |
| `hold_close(true)` | the window's close asks the app first ([the desktop page](../clients/desktop.md#a-close-the-app-answers)) |
| `aio_shell::page::use_head(aio::head::Head::title("Inbox"))` | owns the window's title and `<meta>`/`<link>` tags while the component lives (a page's `routes!` variant gives its own: `page.head()`) |

```rust
use aio::ui::prelude::*;
use aio::ui::window;

#[component]
fn Toolbar() -> View {
    rsx! {
        button { onclick: move |_| async move { _ = window::copy("the text").await }, "Copy" }
        button { onclick: move |_| window::focus("#search"), "Search" }
        button { onclick: move |_| window::quit(), "Quit" }
    }
}
```

With no window (a `TestUi` test, a page in a browser) the window's verbs
do nothing, and a dialog answers an error, never a cancel.

### A text field's selection

A field's `MountedData` (its `onmounted`) reads and sets its selection
and puts text in it, on the desktop, the web and Android alike:

```rust
use aio::ui::prelude::*;

#[component]
fn Note() -> View {
    let field = signal(|| None::<std::rc::Rc<MountedData>>);
    let text = signal(|| "Hello world".to_string());
    rsx! {
        textarea { "data-t": "note", "aria-label": "Note", value: text.get(),
            oninput: move |e| text.set(e.value()),
            onmounted: move |e| *field.write() = Some(e.data()) }
        button { "data-t": "stamp", onclick: move |_| async move {
            let Some(f) = field.get() else { return };
            let s = f.selection().await.unwrap_or_default();
            _ = f.set_focus(true).await;
            // Selected text replaced, or put in at the caret; Ctrl+Z takes it back.
            _ = f.insert_text(&format!("[{}]", &text.get()[s.start..s.end])).await;
        }, "Stamp" }
        button { "data-t": "word", onclick: move |_| async move {
            if let Some(f) = field.get() { _ = f.set_selection(TextSelection::range(6, 11)).await }
        }, "Select world" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Note);
ui.click("word");
ui.click("stamp");
assert_eq!(ui.value("note"), "Hello [world]");
# }
```

- `TextSelection { start, end, backward }` counts bytes of the value, as
  Rust indexes the `String` (`&value[s.start..s.end]`); the page's UTF-16
  units are converted both ways. `TextSelection::caret(at)` is the caret
  alone.
- `insert_text` is the browser's own typing (`insertText`): the field's
  `input` fires (`oninput` hears it), the caret goes after it, and Ctrl+Z
  undoes it while the field has focus; a field without focus takes it with
  no undo step.
- A field's own keys: `data-aio-prevent="Tab"` on the field keeps Tab in
  it (surer than the view's `prevent_default()`, which waits on the app) and the view does what
  Tab means ([kit](kit.md#keys)). A code editor: the kit's
  [`CodeArea`](kit.md#code).

`aio::kit::use_window_event(|e| ..)` hears the window's pointer, wheel, key
and resize events (pointer moves at most every `kit::MOVE_MS`, 100 ms),
under a `kit::GlobalKeys` around the app. `WindowEvent::Resize` is the
window's viewport (`innerWidth`, `innerHeight`): told once at the start and
then only when it changes, never because the content grew. An element's own
size is its `onresize`.

## The window

`aio_shell::run(App, aio_shell::Window { .. }, &dirs)` opens it.
`Window::of(&cfg)` takes the title, `lang` and `dir` from `[app]`; the
rest are fields:

| Field | Does |
|---|---|
| `width`, `height` | its first size; the size a person leaves it at is kept per app |
| `icon` | window and taskbar icon, PNG bytes (`include_bytes!`) |
| `background` | `[light, dark]` until the page paints |
| `viewport` | the `<meta name="viewport">`; `Some("")`: none |
| `tray` | a tray icon and its menu (`aio_shell::desktop::Tray`); its clicks reach the views through `desktop::use_asks` |
| `head` | the app's own `<head>` markup, after aio's policy, which it can only tighten |
| `web` | other sites inside the app: `browser` (the kit's `Browser`), `windows` (child windows), `preloads`, `fullscreen`, `downloads`, `schemes` (a guest's beyond http(s)), `unsandboxed_windows`, `blocklist`, `asks`, `popup_windows`, `popup_tabs` |
| `permissions` | what the page may also hold (`"clipboard-read"`…) |
| `confirm_unload` | a page's `beforeunload` asks Leave / Stay |
| `keys` | the window's own keys (reload, print) given to the page |
| `require_sandbox` | no window rather than one without Chromium's sandbox: the app stops, saying why (aio's `requireSandbox`) |
| `show_cap_ms` | the longest wait for the page's first paint (5000 unset); `Some(0)` shows it at once |
| `keep_server` | the app serves on once the window closes, until asked to stop (aio's `keepServer`; `--keep-server` per launch) |
| `splash_show` | the app's say over `[build.splash]` at run time: `Always`, `FirstStart` or `Never` (aio's `splash.show`) |
| `devtools` | a build outside `ax dev` has DevTools too: F12, Ctrl+Shift+I and the launch's `--cdp=<port>`; off, an `ax dev` build's only, and a run the person started with `--devtools` (keys only) |
| `min_width`, `min_height` | the smallest size a person can drag it to (`[window]` sets these and the size, on top, fullscreen, throttling too) |
| `no_zoom`, `no_context_menu` | turn off the page zoom keys (Ctrl with `+`, `-`, `0`) and the default right-click menu (Cut, Copy, Paste, spelling) |
| `switches` | Chromium switches the app ships with, from the allow-list (`[window] switches`) |

- Notifications: `cx.tell(aio::tell::Tell::notify(..))` from a method
  ([effects](../state/effects.md)), or `aio_shell::desktop::notify(&Notice
  { title, body, route, .. })` from a view; a click brings the window
  forward and goes to `route`.
- Someone else's site: `aio::kit::Browser { src }` in a view (needs
  `web: Web { browser: true, .. }`), or a window of its own with
  `aio_shell::guest::open_window(&Child { url, .. })` (needs `windows:
  true`). Each runs sandboxed, in a session of its own, with only a preload
  the app declared.
- A piece of plain JavaScript inside a view (a chart library, a map):
  `aio::kit::WebIsland` ([kit](kit.md#islands-and-other-sites)).
- Size for a run only: `ax dev <app> --size 390x844`; a screenshot at a
  size: `ax shot <app> --size 390x844`.

Routes are [routing](routing.md); styles and dark mode are
[theming](theming.md).

## Common mistakes

`ax dev`, `ax test` and `ax lint` say aio's fix after a compiler error
whose fix is aio's (`= ax: …`, the last lines of the build's output); the
macros and aio's traits name theirs in the error itself (a cell's field
without `#[aio::data]`, a component's fn without `#[component]`, a cell's
impl without `#[aio::methods]`).

### A value never changes on screen

<!-- ask: why a text or a view does not update, is stuck, or a value never changes on screen (a signal, a cell) -->

- State read at the top of the body (`let n = part(..).get();`, `let s =
  name();`, then `"{n}"`): read once, as the view mounts, it never
  follows. Read it where it is shown (`"{n}"` with `let n = part(..)`,
  `{name().x}`, `n.get()` inside `rsx!`) or in a `memo`. `ax dev` and
  `ax test` say so once per place (`ui:body-read`: a signal, a memo or a
  part read in a body); a snapshot on purpose is `get_untracked()`.
- A prop that must follow state given as a plain value (`text: String`
  passed `text.get()`): props are evaluated once. Type it `Prop<T>`, or
  pass a `Signal` or a `part` handle.

### Other mistakes

- A `signal`, `memo`, `effect`, `once` or `use_…` behind an `if`, in a loop
  or after an early `return`: they are matched by call order (a hot
  reload and a body run again after a `Suspense` find them by it), so
  another one's value comes back. Call them at the top, unconditionally
  (`ax lint` refuses it).
- A signal read in a handler expecting the view to follow it: handlers
  don't subscribe; read it in a hole.
- Reading `name()` in a hole: it works, and runs the hole again on every
  commit of the cell. Read `part(..)` per field.
- `name().field` of a `String` or a `Vec` in a handler: E0507, cannot
  move out of an `Arc`. Clone it: `name().field.clone()`.
- `name().add(x)` in a handler, its `Result` dropped: rustc warns (an
  unused `Result`), and a refusal goes unseen. Take it (`if let Err(e) =
  name().add(x)`) or call `act!(add(x))`, which logs it.
- `cannot find function part` / `cannot find type Ui` in a module other
  than the one that calls `client!`: add `use crate::prelude::*;`.
- `part(|c| &c.rows[i])`: a reference into a list can't name its field, so
  the hole follows every commit. Pick the field, then index it.
- Forgetting `use_live()` in the root: views then miss commits that don't
  come from them (effects, sync, schedules). A dev build says so once per
  cell when a view reads it (`hint`).
- CSS or anything an edit should change kept in `once`: it is made
  once, so a hot-patched edit doesn't show. Make it in a hole.
- `e.prevent_default()` on a click, a wheel or a pointer event in a window
  comes too late (a dev build says so): put `data-aio-prevent` on the
  element ([kit](kit.md#keys)). On a `keydown` it works.
- A `for` row without `key:` on its first node: its rows are keyed by
  their place, which is wrong once rows are reordered, removed or edited
  (a row's state stays at the place). A dev build and `ax lint` say so.
- Two rows with one key (`key: "{s.line}"` where lines repeat): a test
  (`TestUi`, `TestPage`) fails, naming the component and the `for`'s
  `file:line:col`; a window draws every row, the second keyed by its
  repeat, and says it once (`ui:duplicate-key` in the log). Key by an id.
- A borrow in a hole: a hole's view outlives the body that made it, so
  what it holds must be owned. rustc says `E0716` (a temporary dropped
  while borrowed) or `E0597` (a local that doesn't live long enough) at
  the hole. Clone or own the value first:

  | Shape | Fix |
  |---|---|
  | `{match &rep.get().error { Some(e) => rsx! { p { "{e}" } }, None => rsx! {} }}` | `{match rep.get().error { Some(e) => …, None => … }}`: match the owned value |
  | `{rep.get().probes.get(i).map(\|p\| rsx! { span { "{p}" } })}` | `{rep.get().probes.get(i).cloned().map(\|p\| …)}`, or `let p = …;` before `rsx!` |
  | `let r = &name;` … `onclick: move \|_\| f(r.clone())` | `onclick: move \|_\| f(name.clone())`: a hole clones the names it reads; a reference to a local can't go with it |
- A 0.1 app's renderer left in (its paths, its dependency, a page
  script's `send`): `ax lint` refuses them, and the migration guide's
  section 8, [0.1 → 0.2](../migration/README.md), has the names.

## API

`cargo doc -p aio-rs --no-deps --all-features --open`: `aio::client!`,
`aio::act!`, `aio::ui` (`Part`, `cx`, `page_css`, `BACKGROUND`),
`aio::head`, `aio::kit`, `aio::testing::TestUi`, and the view API in
`aio::ui::prelude`; `cargo doc -p aio-rs-shell --no-deps --open`: `Window`,
`page`, `desktop`, `guest`.
