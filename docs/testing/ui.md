# Testing views

`aio::testing::TestUi` mounts the app's real views in a hidden page of the
pinned Electron runtime, the engine the app's window runs, with no window
on any screen. Layout, CSS, focus, forms and scrolling are the browser's
own. The test drives the page as a person does: it finds elements by what
a person sees (a label and a role) or by a `data-t` handle, moves the
mouse, presses keys, and reads what shows. The views run in the test's
thread and talk to the page over the same wire the window uses.

`ax setup` fetches the runtime once (`AIORT_RUNTIME` points at another
runtime folder). `TestUi` needs the `kit` feature, which an app made by
`ax create` has.

## A first test

<!-- ask: test the window: click, type, read -->

```rust,no_run
use aio::act;
use aio::testing::TestUi;
use aio::ui::prelude::*;

#[aio::cell(persist, id = "todo")]
pub struct Todo {
    pub items: Vec<String>,
}

#[aio::methods]
impl Todo {
    pub fn add(&mut self, text: String) -> aio::Result {
        aio::ensure!(!text.trim().is_empty(), "say what to do");
        self.items.push(text);
        Ok(())
    }
}

aio::client!(Todo, todo);

#[component]
fn App() -> View {
    use_live();
    let items = part(|t| &t.items);
    let draft = signal(String::new);
    rsx! {
        form {
            onsubmit: move |e| {
                e.prevent_default();
                if act!(add(draft.get())).is_some() {
                    draft.set(String::new());
                }
            },
            input { placeholder: "What to do", value: "{draft}", oninput: move |e| draft.set(e.value()) }
            button { r#type: "submit", "Add" }
        }
        ul { "data-t": "list",
            for (i, item) in items.get().into_iter().enumerate() {
                li { key: "{i}", "{item}" }
            }
        }
        p { "data-t": "count", {format!("{} to do", items.with(Vec::len))} }
    }
}

# fn main() {
let mut ui = TestUi::new(App);
ui.type_text("WhatToDoInput", "buy milk");
ui.click("AddButton");
assert_eq!(ui.text("count"), "1 to do");
assert_eq!(ui.value("WhatToDoInput"), "", "the field was cleared");

ui.set_value("WhatToDoInput", "call Bo");
ui.press("WhatToDoInput", "Enter"); // Enter in a form's field submits it
assert_eq!(ui.text("list/CallBoItem"), "call Bo"); // a list item is named by its text
assert_eq!(HANDLE.read_untracked().state().items.len(), 2, "the cell, not only the page");

// An empty add is refused: take the refusal, or it fails the test at its end.
ui.click("AddButton");
assert_eq!(ui.failures(), ["add: say what to do"]);
# }
```

- `WhatToDoInput` and `AddButton` are automatic names: the accessible
  name, then the role, as one word. No `data-t` was needed.
- Each action settles before it returns: the views rendered, the page
  drew, its events came back. There is nothing to `await` and no sleep.
- `HANDLE` is the source `aio::client!` made for the app's cell: read it
  to assert on the cell beside the page.

## Mounting

| Call | Mounts |
|---|---|
| `TestUi::new(App)` | the app at 1180×6000 px, light, scrollbars shown |
| `TestUi::with(Card, CardProps { .. })` | one component alone with its props (aio's `testComponent`) |
| `Mount::default().size(390, 844).app(App)` | the app as the options below say |
| `Mount::default().dark().component(Card, props)` | one component, with options |

| `Mount` option | Does |
|---|---|
| `.size(w, h)` | the window's size in CSS px (a phone: `390, 844`); the default is tall, so every pane fits without scrolling |
| `.dark()` | `prefers-color-scheme: dark` |
| `.no_scrollbars()` | no scrollbars and no room kept for them: pixel-stable shots on every OS |
| `.before(\|\| ..)` | runs in the app's root scope before its first render: a seed, a route, a global; repeatable |
| `.network(&["api.example.org"])` | hosts the page may reach besides this machine (`"*"`: any) |
| `.saved()` | the app's `client!` cells kept in a store of this test's own, as the window keeps them, instead of in memory: what `restart` starts again from |

Each mount is a fresh app instance: its `Global`s, its `client!`
source and its context start over, so tests share nothing through them.
Each mount also gets its own sandbox (see [the sandbox](README.md#every-test-runs-in-a-sandbox)).

`ui.restart()` quits the app and starts it again in the same sandbox,
as a person closing and opening the window: the views go, the cells'
store shuts down as at a quit (a held `#[coalesce]` run saved), then a
fresh app instance boots its cells from that store. What a test proves
"still there after a restart", or a `#[transient]` field starting afresh:

```rust,no_run
# use aio::testing::Mount;
# use aio::ui::prelude::*;
# fn App() -> View { rsx! { button { "data-t": "add", "Add" } p { "data-t": "items", "[milk]" } } }
let mut ui = Mount::default().saved().app(App);
ui.click("add");
let ui = ui.restart();          // by value: the old app is gone
assert_eq!(ui.text("items"), "[milk]");
```

`before` hooks run at the first mount only: a restart starts the app as
its `main` does.
Every mount runs a contrast audit and prints, never fails, the text a
person can't read (`aio: text a person can't read: …`); assert on
`ui.contrast()` to make it a failure.

## Finding elements

<!-- ask: name an element for a test -->

Every method takes `t`, which names exactly one showing element:

| `t` | Finds |
|---|---|
| `count` | the element with `"data-t": "count"` |
| `SaveButton` | the auto name: accessible name + role, see below |
| `SaveButton2` | the second element with that auto name, in document order |
| `list/MilkItem` | `MilkItem` inside the element `list` (any depth; paths nest) |
| `text=Skip this version` | the one element showing exactly that text (spaces folded); the button around it when it is the button's whole text |
| `css=.rows li:nth-child(2)` | the one element a CSS selector matches; `list/css=li` inside `list` |
| `window` | for `focus` and keys only: no element, keys go to the document |

Two matches fail, naming them: a test never acts on a guess. Two
showing elements with one `data-t` handle are refused too (`2 elements
have data-t="fleet": <button> "Fleet" at side/fleet, <table> …`):
give each its own handle, or name one inside another (`side/fleet`); a
hidden one doesn't count while one shows, and `count`, `present` and
`handles` count them all (`ax lint` warns on a literal handle written
twice in one view). A `data-t` handle is checked first, then the auto names.

### Auto names

An element's name is its accessible name, then its role, PascalCased
into one word (five words and 32 characters at most):

| Element | Name |
|---|---|
| `button { "Save" }` | `SaveButton` |
| `button { "aria-label": "Close", "×" }` | `CloseButton` |
| `input { placeholder: "Email" }` | `EmailInput` |
| `label { r#for: "e", "Email" } input { id: "e" }` | `EmailInput` |
| `label { "Remember me" input { r#type: "checkbox" } }` | `RememberMeCheckbox` |
| `input { r#type: "radio", "aria-label": "Small" }` | `SmallRadio` |
| `select { "aria-label": "Size" }` | `SizeSelect` |
| `a { href: "/help", "Help" }` | `HelpLink` |
| `h2 { "Settings" }` | `SettingsHeading` |
| `img { alt: "Logo" }` | `LogoImg` |
| `li { "Milk" }`, `tr { .. }`, `form { .. }` | `MilkItem`, `Row`, `Form` (their own text, not their controls') |
| `div { role: "switch", "aria-label": "Wi-Fi" }` | `WiFiSwitch` |
| a field with no label | `Input`, then `Input2` |

- The accessible name is, in order: `aria-label`, the `<label for>`, a
  wrapping `<label>`, the element's own text (not for a field), its
  `placeholder`, its `alt`.
- The role is its `role` attribute, else the one its tag implies
  (`button`, `link`, `checkbox`, `radio`, `slider`, `textbox` (written
  `Input`), `combobox` (written `Select`), `heading`, `img`, `dialog`).
- A name that already ends with its role isn't doubled: `"Send button"`
  is `SendButton`.
- A plain `div` or `span` has no auto name: give it a `data-t` when a test
  must read it. A handle is also the stable choice where the visible copy
  will change (translations, marketing text).
- `data-t` is an ordinary attribute: it stays in the HTML, a CSS selector
  can match it, and `ax surface` shows it as `[handle]`.

`ui.names()` lists every auto name in document order, `ui.handles()`
every `data-t` (sorted, showing or not), and `ui.surface()` both, nested.
A name that misses fails, listing the handles and names that are there:
`no element with data-t="advise"; the handles there are: …; by name: …`.
A miss that looks like a selector says how to write one
(`(a CSS selector? css=.row)`).

### Showing means showing

`present(t)` is true when the element is in the document and not hidden
by CSS: `display: none` on it or on anything around it, the `hidden`
attribute, `visibility: hidden`. `absent(t)` is its opposite,
`has_handle(t)` asks for a `data-t` alone (no auto names), `count(css)`
counts selector matches. Every action refuses a hidden element, saying
why: `data-t="inside" can't be used: it is hidden (display: none on an
enclosing <div>)`.

## Acting

Each action is what a person's hand does, sent as real input over the
DevTools protocol, so the page's own rules apply. Then it settles.

| Action | Does |
|---|---|
| `click(t)` | moves the mouse to the centre of what shows of it, presses, releases (pointer and mouse events, then `click`); a submit button submits its form |
| `click_with(t, Modifiers::SHIFT)` | a click holding keys; on macOS Ctrl+click is the context click, use `Modifiers::META` for "Ctrl" there |
| `click_at(t, fx, fy)` | a click at a fraction of its box (`0.0, 0.0` top left) |
| `dblclick(t)` | two clicks, the second also a `dblclick` |
| `hover(t)` | the mouse over its centre (`:hover` shows, until the next action) |
| `drag_by(t, dx, dy)` | press at its centre, move by `(dx, dy)` px, release |
| `drag_along(t, &[(dx, dy), ..])` | press, move through each offset in turn, release at the last |
| `drag_to(t, onto)` | HTML drag and drop: `dragstart` … `drop`, `dragend`, one data transfer |
| `wheel(t, dx, dy)` | turns the wheel over it; what scrolls under it scrolls |
| `pointer(t)` | the mouse over it, for the rest: `.at(x, y)` px from its box's top left (default: its centre), `.button(MouseButton::Secondary)` (default `Primary`), `.with(Modifiers::ALT)`; then `.click()`, `.down()`, `.move_to(x, y)` (buttons still held, may leave it), `.up()`, `.wheel(dx, dy)`, chained: `ui.pointer("sheet").at(20.0, 30.0).button(MouseButton::Auxiliary).down().move_to(80.0, 30.0).up()`; the wheel with a key held (a zoom): `ui.pointer("sheet").with(Modifiers::CONTROL).wheel(0.0, -120.0)`. A point that doesn't show, or that another element covers, fails |
| `scroll(t, top, left)` | scrolls it to a position (`scroll` follows) |
| `resize(w, h)` | resizes the window; each `ResizeObserver` hears it |
| `focus(t)` | focus as Tab gives it: `:focus-visible` rings, nothing is clicked |
| `blur(t)` | takes focus away (`change` first when it was edited) |
| `type_text(t, s)` | focuses `t` and types `s` at the end, a character at a time |
| `set_value(t, s)` | focuses, selects all, types `s`: replaces the value |
| `paste(t, s)` | focuses, selects all, pastes `s` in one `paste` event, then one `input` (unless the app took it) |
| `clear(t)` | empties the field (select all, delete) |
| `select(t, value)` | picks the `<select>` option with that value: `input`, then `change` |
| `check(t)` / `uncheck(t)` | clicks a checkbox, radio or switch only when it isn't / is ticked |
| `run(\|\| ..)` | runs code in the app's root scope (an `act!`, a global write), then settles |
| `eval(js)` | runs JavaScript in the page, returns its value, then settles |
| `emit(t, &event)` | hands `event` to island `t`'s `onevent` as if its script emitted it: what the test page can't make, such as a `Browser`'s `GuestEvent` (the page has no `<webview>`) |
| `island_call(t, method, &[args])` | calls a method of island `t` (its handle's `call(method, args)`, a promise awaited), returns its answer, then settles ([islands](../ui/islands.md#state-and-methods-for-ax-and-tests)) |

What a person can't do, a test can't either. Each of these fails,
saying why:

- clicking, typing into or dragging a hidden element, or one with no box;
- changing a `disabled` control (`can't click data-t="save": it is
  disabled`), or one inside a disabled `<fieldset>`;
- `select` of an option that isn't there or is disabled (it names the
  options there), `check` on something with no checked state, `focus` on
  something that can't take focus;
- `scroll` past the end, or of a box that doesn't scroll (it says where it
  stopped);
- a click whose element moved between press and release (a late layout
  shift): it went elsewhere, and the failure says where;
- a submit the browser refuses (a `required` field left empty): `the form
  can't be submitted: …`.

`type_text` and `set_value` type text, never keys: `\n` is no Enter, `\t`
no Tab (a line input drops a typed line break, as a browser drops a
pasted one). Press keys with `press`.

### Keys

| Call | Presses |
|---|---|
| `press(t, "Enter")` | a key, by its DOM name (`F1`, `Insert`, `MediaPlayPause`), or its `code` (`KeyW`, `NumpadAdd`), on `t` (focused first, no click) |
| `press(t, "ctrl+s")` | a chord, as `use_global_key` writes it (`mod+k`: ⌘ on macOS, else Ctrl) |
| `press("window", "Escape")` | a key with nothing focused: what a global shortcut hears |
| `press_with(t, "Enter", Modifiers::CONTROL)` | a key holding modifiers (a modified Enter submits nothing) |
| `press_key(Key::ArrowDown, mods)` | a key on whatever has focus |
| `key_down(t, key, mods)` / `key_up(..)` | hold a key, then release it |
| `burst(&["alt+e", "a", "c"])` | chords as fast as a person types ahead: no step waits for the app |
| `TestUi::chord("mod+shift+k")` | the key and modifiers a chord means (pure) |

The browser does the rest: Enter in a form's line input clicks the
form's first submit button (with none, submits the form), Space on a
button clicks it, Tab moves focus, an arrow key moves between radios.
`ax trigger <app> window press ctrl+n` sends the same chord to a running
app.

A component alone, with its props, driven by keys and its form:

```rust,no_run
use aio::testing::{TestUi, fails};
use aio::ui::prelude::*;

#[component]
fn SignIn(remember: bool) -> View {
    let sent = signal(|| false);
    let name = signal(String::new);
    rsx! {
        form { onsubmit: move |e| { e.prevent_default(); sent.set(true) },
            label { "Name" input { required: true, value: "{name}", oninput: move |e| name.set(e.value()) } }
            label { "Remember me" input { r#type: "checkbox", checked: remember } }
            button { r#type: "submit", "Sign in" }
        }
        if sent.get() { p { "data-t": "hello", "Hello {name}" } }
    }
}

# fn main() {
let mut ui = TestUi::with(SignIn, SignInProps { remember: true });
assert!(ui.checked("RememberMeCheckbox"), "the prop reached the view");
assert!(ui.required("NameInput"));

// The browser refuses the empty required field, as it would a person.
let why = fails(|| ui.press("NameInput", "Enter"));
assert!(why.starts_with("the form can't be submitted"), "{why}");

ui.type_text("NameInput", "Ada");
ui.focus("NameInput");
assert_eq!(ui.info("NameInput").role, "textbox");
ui.press("NameInput", "Enter"); // submits, as the form's first submit button
assert_eq!(ui.text("hello"), "Hello Ada");
# }
```

## Reading

| Call | Answers |
|---|---|
| `text(t)` | its text, all descendants joined |
| `value(t)` | a field's value; a `<select>`'s chosen option's |
| `attr(t, "href")` | an attribute (`None`: not set) |
| `prop(t, "muted")` | a property as a script reads it (`muted`, `volume`, `indeterminate`: what the person gets); `Null`: unset, or no string, number or bool |
| `style(t, "color")` | a computed CSS property, custom ones too (`--gap`) |
| `rect(t)` | its box in the window, CSS px (`x`, `y`, `width`, `height`) |
| `checked(t)` | a checkbox, radio, or `role` with `aria-checked`, as last left |
| `disabled(t)`, `readonly(t)`, `required(t)` | its own attribute, or a disabled fieldset around it |
| `pressed(t)`, `expanded(t)` | `aria-pressed`, `aria-expanded` (always a `bool`) |
| `focused()` | the `data-t` of the element with focus (`None`: none, or no handle) |
| `info(t)` | its tag, role and accessible name |
| `present(t)`, `absent(t)`, `has_handle(t)`, `count(css)` | see [Showing means showing](#showing-means-showing) |
| `surface()` | what a person can see and use, nested, one line each |
| `html()` | the page's HTML without air's anchor comments, then what the app put on `<body>` (a tooltip, a portal) |
| `contrast()` | text under WCAG AA on its background (4.5:1, 3:1 large), as `<tag> "text" 2.10:1, needs 4.5:1` |
| `a11y()` | aio's run-time accessibility rules (`dev-a11y.ts`), as `<tag data-t="t">: why`: an `<img>` without `alt`, a click with no keyboard path (the page knows the handlers), a field with no label, a `<button>` without `type`, an `<a>` with a click and no `href`, a positive `tabindex`, `aria-hidden` on what takes focus, `aria-disabled` with a click that still runs (one whose click says why it can't run: `"data-aio-explains": true` on it) |
| `surface_tree()` | the surface as a tree of components (aio's `UISurfaceNode`): each one's name, key, path (`app/List/Row[42]`), the elements it drew itself and its text |
| `components()` | the mounted components: name, key, body runs (`renders`) and the updates its holes made |
| `read(&GLOBAL)` | a `Global`'s value in the app's root scope |
| `island_state(t)` | what island `t` says of itself (its handle's `state()`), as JSON |

An island's elements are the page's: read them by a path inside its box,
`ui.text("chart/css=.legend")`, `ui.click("editor/css=button.bold")`,
`ui.count("[data-t=chart] svg path")`. No `eval` is needed. What an
island keeps outside the DOM (a wasm world, a canvas scene) is its
`state()`. A sandboxed island's frame is closed to the page, and so to a
test: test it through its props and events.

A `surface()` line is `role "name" [handle] state`, indented by depth:

```text
  heading "Settings"
  textbox "Email" [email] = "ada@example.org"
  checkbox "Remember me" checked
  button "Save" [save] disabled
```

The same lines are what `ax surface <app>` prints for a running window,
and what a failure prints as the screen.

## Waiting

<!-- ask: wait in a test without sleeping -->

The views run when the test acts or waits, never behind its back.

| Call | Waits |
|---|---|
| `settle()` | until the views, the page and its events have nothing left to do; a commit made off the UI thread (an effect's) is shown first |
| `until_text(t, s)` | until `t` is there and shows exactly `s` (5 s) |
| `until_contains(t, part)` | until `t`'s text contains `part` (5 s) |
| `until(what, \|\| ..)` | until a condition, checked in the app's root scope, holds (5 s) |
| `until_within(d, what, \|\| ..)` | the same with your own patience |
| `expect_cell(&door, what, \|s\| ..)` | until a cell's state holds; the failure prints it (5 s) |
| `wait(d)` | lets `d` of real time pass for the app's timers (an interval, a toast's), then settles |
| `advance(d)` | moves the views' clock `d` on: their timers due by then fire, each at its moment, then settles; from then on their clock is virtual (`wait` is `advance`) |
| `advance_until(step, limit, what, \|ui\| ..)` | moves the views' clock on, `step` at a time, until the condition holds; fails once `limit` of their time passed |

- Each wait fails with what it waited for, the screen as `surface()`
  shows it, and a trace file; and the components that rendered in its
  last half second, and at least in its last step however long that took
  (`still rendering: Gallery/Thumb`), where one that
  never stops (it remounts on its own success) is the usual cause.
- `settle()` never gives up silently: a view and a page that keep
  answering each other fail (`the views and their page never settle`),
  naming the components still rendering; a view that remounts on its own
  task's end or its own `onmounted` fails in air, naming it.
- Time in a `TestUi` is real until `advance(d)`: then the views' clock
  (their sleeps, intervals, debounces, `use_live`'s wait) moves only by
  `advance`, so a 10 s timeout is tested at once. The page's own timers (a
  CSS transition, a page script's `setTimeout`) keep real time; test the
  cell's schedules with
  [`TestCells::advance`](cells.md#time-and-schedules-advance).
- `until` and `until_text` settle; they never move the views' clock. A
  view that polls (`use_interval`) or counts down shows nothing new under
  them once the clock is virtual. `advance_until` waits for such a view:
  `ui.advance_until(Duration::from_millis(16), Duration::from_secs(2),
  "the lobby lists a host", |ui| ui.present("host"))` steps the clock
  16 ms at a time, asks after each step, and takes no real time.

A view's own timer (a countdown, a debounce) reads the views' clock,
`aio::ui::clock::{Instant, sleep}`, never `std::time::Instant`: a
countdown that ticks with `sleep` but reads the wall clock races the
machine under a loaded suite, while `advance` moves the views' clock for both:

```rust,no_run
# use aio::ui::prelude::*;
# use std::time::Duration;
use aio::ui::clock::{Instant, sleep};

fn countdown() -> View {
    let left = signal(|| 8u64);
    task(move || async move {
        let start = Instant::now();
        while left.get_untracked() > 0 {
            sleep(Duration::from_millis(250)).await;
            left.set(8u64.saturating_sub((Instant::now() - start).as_secs()));
        }
    });
    rsx! { p { "data-t": "left", "{left}" } }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(countdown);
ui.advance(Duration::from_secs(10)); // 10 s at once, whatever the load
assert_eq!(ui.text("left"), "0");
# }
```

Every mount says each new `a11y()` finding once on stderr, as aio's dev
mode warns once; assert on `a11y()` to fail a test on them. A dev build
(`ax dev`) runs the same audits on the running page, a second after it
changes, each finding once in the log (`accessibility: …`, `text a person
can't read: …`) and in the page's overlay as a warning while it holds.
A subtree marked `"data-aio-audit": "off"` is in no audit, here and in a
dev build: an island's DOM that is a game's or a library's, not yours to
label (a `WebIsland` takes the attribute as any element does). What changes
in it costs a dev build no read of the page either.

## Components

The page knows each component's first and last node, so a path
can name one: `comp=Row[42]` (by its `key:`), `comp=Row` (the one `Row`
showing), `comp=List/comp=Row[42]/DeleteButton` (inside one). The same
names in two rows stop clashing:

```rust,no_run
# use aio::ui::prelude::*;
# fn app() -> View { rsx! {} }
# fn main() {
let mut ui = aio::testing::TestUi::new(app);
let row = ui.find("Todo", Some("2")); // "comp=Todo[2]"; fails listing them if none or several
ui.within(&row, |ui| ui.click("DoneButton"));
assert!(ui.checked("comp=Todo[2]/css=input"));
assert!(ui.absent("comp=Empty"), "a component that drew nothing doesn't show");
# }
```

`within(t, f)` takes every path in `f` inside `t` (an element or a
component); `count(css)` stays page-wide. `components()` counts what a
change cost: a component's body runs once (`renders` 1, again only after
a wait or a router's new match), and each of its holes that wrote the
page again is one of its `updates`, so "the cursor's reader updated 5
times, the rows' reader not at all" is an assertion.

## Seeded state and the cell beside the page

An app made with `aio::client!(Cell, name)` has a `HANDLE` (its
`aio::Source`), the `name()` read and the `act!` calls. A test reaches
the same source:

```rust,no_run
use aio::act;
use aio::testing::{Mount, TestUi, seeded_source};
use aio::ui::prelude::*;
use serde_json::json;

#[aio::cell(id = "inbox")]
pub struct Inbox {
    pub unread: u32,
    pub muted: bool,
}

#[aio::methods]
impl Inbox {
    pub fn read_all(&mut self) {
        self.unread = 0;
    }
}

aio::client!(Inbox, inbox);

static SHOW_ALL: Global<bool> = Global::new(|| false);

#[component]
fn App() -> View {
    use_live();
    let n = part(|s| &s.unread);
    rsx! {
        p { "data-t": "badge", "{n} unread" }
        button { disabled: n.get() == 0, onclick: move |_| act!(read_all()), "Mark all read" }
        button { onclick: move |_| *SHOW_ALL.write() = true, "Show all" }
    }
}

# fn main() {
// Start at the state under test: seeded before the first render.
let mut ui = Mount::default().before(|| *HANDLE.write() = seeded_source(json!({"unread": 3}))).app(App);
assert_eq!(ui.text("badge"), "3 unread");
ui.click("MarkAllReadButton");
ui.expect_cell(&*HANDLE.read_untracked(), "all read", |s| s.unread == 0);
assert!(ui.disabled("MarkAllReadButton"));

ui.click("ShowAllButton");
assert!(ui.read(&SHOW_ALL), "a global, read in the app's root scope");
ui.run(|| *SHOW_ALL.write() = false);

// A call from the test, as a view would make it.
ui.run(|| *HANDLE.write() = seeded_source(json!({"unread": 1})));
assert_eq!(ui.text("badge"), "1 unread");
# }
```

- `seeded_source::<C>(json)` merges the seed into the default state, as
  [`TestCells::seeded`](cells.md#seeded-state) does: a key the state lacks
  fails.
- `expect_cell` takes any door: the source (`&*HANDLE.read_untracked()`), a
  `Handle`, a `Remote`.
- `ui.run(f)` runs `f` where the app's globals live, then settles.

## A second device

Each `TestUi` is one app instance: its own views, globals, page and
cells (`client!`'s, in memory or `Mount::saved`). A second device is a
second `TestUi` beside the first, in the same test. The test carries
between them what the network would:

```rust,no_run
use aio::testing::TestUi;
use aio::ui::prelude::*;

#[aio::cell(id = "inbox")]
pub struct Inbox {
    pub notes: Vec<String>,
}

#[aio::methods]
impl Inbox {
    pub fn keep(&mut self, note: String) {
        self.notes.push(note);
    }
}

aio::client!(Inbox, inbox, inbox_at);

fn app() -> View {
    use_live();
    let n = inbox_at(|s| s.notes.len());
    let draft = signal(String::new);
    rsx! {
        input { "data-t": "draft", "aria-label": "Note", value: "{draft}", oninput: move |e| draft.set(e.value()) }
        p { "data-t": "count", "{n}" }
    }
}

# fn main() {
let mut desk = TestUi::new(app);
let mut phone = TestUi::new(app);
// The desktop sends; only the phone keeps.
desk.type_text("draft", "milk");
let sent = desk.value("draft");
phone.run(|| aio::act!(keep(sent.clone())));
assert_eq!(phone.text("count"), "1");
assert_eq!(desk.text("count"), "0");
# }
```

- Mount both on the test's own thread. They share its turn to have
  pages open: a `TestUi` on a thread the test spawned waits for a turn of
  its own, which a busy machine may never give while the first is open.
- The two share the test's sandbox (one home, one set of OS folders) and
  what is one per process: a `static` of the app's own, a passphrase the
  app keeps in one. Keep such state in the app's globals or cells, which
  each instance has of its own. Two homes with their own data folders,
  servers and sync between them are [`TestApps`](multi-app.md).
- `Mount::saved` and `restart` are for one `TestUi` on its thread: the
  saved store is the thread's.
- For real sync between the two, serve the cell with a `TestServer` and
  mount each side on a copy of it
  ([a served cell under the page](#a-served-cell-under-the-page)).

## Refusals nobody looked at

A view's call (`act!`, `call!`) that is refused gives the view `None` and
lands on the test's list. One nobody took fails the test at its end:
`refused and never looked at (take them with `failures`): add: say what
to do`. Take the expected ones with `ui.failures()` (`method: why`) and
assert on them. The same list holds the refusals of a served cell's
server (`ui_source` below), the page's refused network requests, and
its exceptions nothing caught: `page threw: Uncaught ReferenceError: s
is not defined (aio-island/src/game.rs-L12.js:2) ×671` (one line each,
a repeat counted). So a test that mounts an island and lets it run a few
frames fails on a typo in its per-frame code, which no Rust compiler
sees ([islands](../ui/islands.md#the-script)).

## The network

By default a UI test refuses the real network: the page's requests to
any host but this machine are cancelled, and each fails the test unless
taken (`network: the page asked for https://…: a UI test refuses the real
network (allow its host with Mount::network)`). aio-rs's own outbound
requests in the test binary are held to the same rule. Requests to
`127.0.0.1` (a `TestServer`, a local stub) go through.

Let a host in with `Mount::default().network(&["api.example.org"])`, or
better, put a [cassette](cassettes.md) in front of the call so the test
needs no network at all.

The page's own requests to a host (a picture, a video: what the window's
policy lets a page reach) are answered by the test with
`Mount::default().fetch("cdn.example.org", |asked| Answered::new(200,
"image/svg+xml", SVG))` (aio's `testUI({ fetch })`): from before the
first render, each one is handed to the closure (`asked.method`, `url`,
`body`) and gets its status, `Content-Type` and body, never reaching the
network (the DevTools protocol's `Fetch` domain, in the page's engine).

## A served cell under the page

`TestUi::new(App)` runs the cell in-process. To test the view against the
real wire, put a copy from a `TestServer` in `HANDLE`:

```rust,no_run
use aio::act;
use aio::prelude::*;
use aio::testing::{Mount, TestServer};
use aio::ui::prelude::*;
use std::time::Duration;

#[cell(shared, id = "votes")]
pub struct Votes {
    pub yes: u32,
}

#[methods]
impl Votes {
    #[client]
    pub fn vote(&mut self) {
        self.yes += 1;
    }

    pub fn reset(&mut self) {
        self.yes = 0;
    }
}

aio::client!(Votes, votes);

#[component]
fn App() -> View {
    use_live();
    let yes = part(|v| &v.yes);
    rsx! {
        p { "data-t": "yes", "{yes}" }
        button { onclick: move |_| act!(vote()), "Vote" }
        button { onclick: move |_| act!(reset()), "Reset" }
    }
}

# fn main() {
let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
let server = rt.block_on(TestServer::start(Handle::<Votes>::memory(), Default::default())).unwrap();
let source = rt.block_on(server.ui_source("ana", Duration::from_millis(30))).unwrap();
let mut ui = Mount::default().before(move || *HANDLE.write() = source).app(App);

ui.click("VoteButton");
assert_eq!(ui.text("yes"), "1", "predicted: shown at once");
ui.until("the server has it", || server.state().yes == 1); // a round trip later

ui.click("ResetButton"); // not a #[client] method: the server refuses it
ui.until("the refusal came back", || HANDLE.read_untracked().pending(None) == 0);
let refused = ui.failures();
assert!(refused[0].starts_with("reset: "), "{refused:?}");
# }
```

- `ui_source(user, latency)` connects as `user` and holds every message
  `latency` each way (zero: as fast as the socket). Calls cross the wire
  encoding, and the server decides who may call what (`#[client]`, roles,
  rules): the test sees what a signed-in person's window sees.
- The server's refusals are the test's: take them with `failures()`.
- For sign-in itself (forms, cookies), use
  [`TestServer::page`](multi-app.md#sign-in-cookies-and-routes).

## Measuring

| Call | Answers |
|---|---|
| `components()` | the mounted components as a tree (`MountedComponent { name, key, renders, updates, children }`): how often each body ran and each one's holes wrote the page |
| `wire_bytes()` | bytes the views sent the page so far: a step's cost on the wire |
| `shot()` | a PNG of the page once its CSS transitions and animations ended (5 s at most) |
| `contrast()` | the text that fails WCAG AA, see [Reading](#reading) |

```rust,no_run
use aio::testing::{Mount, TestUi};
use aio::ui::prelude::*;

#[component]
fn Row(n: u32) -> View {
    rsx! { li { "row {n}" } }
}

#[component]
fn List() -> View {
    let mut sel = signal(|| 0u32);
    rsx! {
        p { "data-t": "sel", "{sel}" }
        button { onclick: move |_| sel += 1, "Next" }
        ul { for n in 0..3u32 { Row { key: "{n}", n } } }
    }
}

# fn main() {
let mut ui = TestUi::new(List);
let before = ui.wire_bytes();
ui.click("NextButton");
let rows = &ui.components()[0].children;
assert!(rows.iter().all(|r| r.name == "Row" && r.renders == 1), "the rows didn't render again");
assert!(ui.wire_bytes() - before < 2_000, "one text changed, a small edit");

let shot = Mount::default().size(390, 844).dark().no_scrollbars().app(List).shot();
assert!(shot.starts_with(b"\x89PNG"), "a PNG to compare with a saved one");
# }
```

- A `shot()` is the window's engine drawing the live page, not a
  re-render. The mouse is moved off the page first unless `hover` put it
  somewhere, so a click leaves no stray `:hover` look.
- Compare shots across runs with `.no_scrollbars()` and a fixed `.size`:
  scrollbars differ by OS. `ax shot <app> --check base.png` does the same
  check on a running app.
- An effect loop (an effect that writes a signal it reads, running again
  and again with nothing from the page or the test in between) fails the
  test: `effects still re-running after 1000 rounds: an effect writes a
  signal it reads`.

## When a test fails

A failed lookup, wait or `expect_cell` prints why, the screen as
`surface()` lines, and the path of a trace file:

```text
timed out after 5s waiting for count to show "2": it shows "1"
  screen:
    button "Add"
    heading "1" [count]
  trace: /tmp/aio-traces/notes-1a2b3c/tests--adds_twice/ui-1789112956688.json
```

The trace (JSON) holds why it failed, the handles, the surface, the HTML
and the page's warnings and errors. It goes under the temp folder at
`aio-traces/<test binary>/<test>`, keeps the 20 newest, and is removed
when the test passes. A failure taken on purpose with
[`fails`](cells.md#testing-a-failure-on-purpose-fails) writes none. If it
can't be written, the failure is unchanged and names no file.

## A video of a test

```sh
ax test notes --video videos/            # a video per UI test, named after it
ax test notes adds --video demo.webm     # the tests matching "adds", one file
ax test notes --video videos/ --pace 400 # each step 400 ms on screen
```

The test doesn't change. After each step that changed the page, the
page is captured by the browser itself; when the test ends, the frames
are encoded (`.mp4` H.264 or `.webm` VP8, by the extension; a folder
gets `<module>-<test>.mp4`). The default pace is 800 ms. `ax test` sets
`AIO_TEST_VIDEO` and `AIO_TEST_VIDEO_PACE`; `cargo test` with those
variables does the same.

## Canvas and 3D

A canvas has no elements to find: its drawing is pixels. Keep what it
shows in a cell and its decisions in plain functions, and test those:

- **Decisions are pure functions.** "What did the pointer hit", "which
  tile is visible", "is this drag a pan or a rotate" are functions of the
  camera, the pointer and the world. Write them without a canvas and test
  them as ordinary Rust.
- **State is in a cell.** The selection, the camera pose, the tool: test
  them with [`TestCells`](cells.md), then assert that the view's controls
  change them (`ui.drag_by("css=canvas", 40.0, 0.0)`, then `expect_cell`).
- **The drawing is checked by its pixels.** WebGL runs in the test page
  (drawn on the CPU, the same pixels on every machine; on a Mac by its
  GPU, through Metal; on Linux by its GPU with `AIORT_GPU=hardware`, for
  a heavy 3D world's speed), so a canvas app
  starts and draws in a `TestUi`.
  Check it with `shot()` against a saved image, or read a pixel with
  `ui.eval("…getImageData(…)…")`; on a running app, `ax shot <app> --check
  base.png` and `ax eval <app> <code>`.
- **Don't fake the context.** A stub `getContext` proves the stub; a path
  that needs the real GPU belongs in the thin drawing layer a shot checks.

## The running app, from outside

The page reader `TestUi` uses is the one a running window has, so a
test's names work on the app:

| Command | Does |
|---|---|
| `ax surface <app> [path] [--names] [--rects]` | the window's surface, its auto names, its boxes |
| `ax surface <app> --headless` | the app's views mounted headless on its running cells (a service with no window) |
| `ax trigger <app> <path> <action> [text]` | `click`, `type`, `setValue`, `press`, `select`, `check`, `scroll`, `dragTo`… as a person does |
| `ax shot <app> [file] [--check base]` | a PNG of the window; `--check` exits 1 unless it looks like `base` |
| `ax eval <app> <code>` | JavaScript in the window, its value as JSON |
| `ax preview <app> <component> [props]` | one component alone with props, its surface (or `--html`) |
| `ax components <app> [--renders]` | the mounted components and their renders |

`--wait-client ms` waits for the window right after a start or a reload
([Debugging](../debugging/README.md)).

## The web build: `TestBrowser`

`aio::testing::TestBrowser` launches a headless Chromium a test owns, for
the web build (`ax build --web`): `TestBrowser::open(url)` finds one
(`$CHROMIUM_BIN`, `$CHROME_BIN`, else the Chrome for Testing headless
shell `ax setup` fetches, pinned: the same browser on every machine and
in CI, made to run headless; else the usual installs of Chromium, Chrome,
Edge and Brave), opens it on a profile of its own with a
DevTools port (`port()`), and kills it and removes the profile when
dropped. On Linux it reaches no display and no session bus. It only owns
the process: drive its page over the DevTools protocol.

## What aio has that aio-rs does without

| aio | aio-rs |
|---|---|
| happy-dom, no layout | a real engine: `rect`, `style`, `shot` and scrolling measure for real |
| `ui.App.SaveButton.click()` (a proxy) | `ui.click("SaveButton")`: names are strings, checked when the test runs |
| `am testgen` typed clients | `ax testgen <app>`: a Rust name table, a renamed element a compile error; the running window, or with none running the root view in a test (aio's headless render) ([ax](../clients/ax.md#ax-testgen)) |
| `testUI(App, { user })` | `TestServer::ui_source(user, latency)`: a real signed-in copy |
| `testPageFetch` (the page's HTTP and cookies) | `TestServer::page()`: the HTTP side, cookies kept |
| `wire: { strict: true }`, the JSON-loss table | none needed: arguments are Rust types the wire encodes; `ui_source` crosses the real wire |
| `ui.find("TodoRow", key)` returns a handle with the row's names | `ui.find("TodoRow", Some(key))` returns its path for `within` or a path's start (air) |
| `serverImport` stubs | a trait the effect calls, with a test implementation; or a [cassette](cassettes.md) |
| `smoke()` boot smoke | `aio::testing::smoke(bundle)` in a test (`ax smoke` underneath), `ax build --smoke` |
| `uiRects` from a measured client | `rect(t)` in the test; `ax surface <app> --rects` |
| `--video-scheme` | `Mount::dark()` |

## Common mistakes

- Sleeping before a read: every action settles, and `until_text` waits
  for a change made off the UI thread. A `std::thread::sleep` only makes
  the test slower and still racy.
- `ui.text("Save")` for a button: its auto name is `SaveButton`. Run
  `ui.names()` (or read the failure's list) once.
- Asserting only the page: check the cell too (`expect_cell`), or a view
  that shows the right thing for the wrong reason passes.
- A `data-t` on every element: auto names are what a person reads, and
  they break when the label a person reads breaks. Use a handle for text
  without a role and for copy that will change.
- `type_text(t, "x\n")` to submit: `\n` is text. `press(t, "Enter")`.
- Leaving refusals untaken: the test fails at its end. Take them with
  `failures()` and assert on them.
- Testing a schedule's effect through the page by waiting minutes: test
  it with `TestCells::advance`, the view with a seeded state.
- Sharing state between tests through a `static`: each mount resets the
  app's globals, but not a `static` of your own. Tests that must share one
  world (a demo world the app builds in the sandbox) take it in turn:
  `let _world = aio::testing::exclusive();` first in each.
- Waiting real seconds for a countdown: `advance` it (see
  [Waiting](#waiting)); a `wait` of real time fails on a busy machine.
- `until_text` on a view that polls, after an `advance`: the clock
  stands still, so nothing new shows. Use `advance_until`.
- Reading an island's DOM with `eval`: `ui.text("chart/css=.legend")`
  finds it; `island_state` reads the rest.

## API

`cargo doc -p aio-rs --no-deps --all-features --open`:
`aio::testing::TestUi`, `Mount`, `MountedComponent`, `Info`, `Key`,
`Modifiers`, `seeded_source`, `TestServer::ui_source`, `TestBrowser`,
`fails`; `aio::client!`, `aio::act!`, `aio::call!`, `aio::Source`.
