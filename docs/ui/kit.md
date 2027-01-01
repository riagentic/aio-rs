# The UI kit

`aio::kit` (feature `kit`; aio's `aio/ui`) has the controls every app
would otherwise write again, as `aio::ui` components over real elements.
Each does its WAI-ARIA keyboard pattern, takes `class` (added to its own)
and any other attribute (`"data-t"`, `id`, `aria-*`, which win over the
kit's own), and is styled by the kit's stylesheet through `--aio-*`
tokens: put the theme on the page first
([theming](theming.md#the-pages-css)), or the controls show as bare HTML.

- **Use the kit** for forms, dialogs, menus, tabs, long lists, keys and
  toasts: the keyboard, focus and ARIA work is done and tested.
- **Write your own** element when nothing here fits; style it with the
  same tokens so it matches.

| Group | Components and hooks |
|---|---|
| Form | `Button`, `Field`, `Input`, `Textarea`, `CodeArea`, `Select`, `Checkbox`, `RadioGroup`, `Switch`, `Slider`, `use_form`, `use_async_rule`, `move_item` |
| Overlay | `Modal`, `Confirm`, `ConfirmButton`, `ToastHost` + `toast(..)`, `Tooltip`, `Menu`, `Portal` / `PortalHost` |
| Layout | `Card`, `Stack`, `Row`, `Tabs`, `NavList`, `Table`, `Pagination`, `Breadcrumb`, `Direction` |
| Status | `Spinner`, `Progress`, `Skeleton`, `Alert`, `EmptyState`, `ConnectionStatus`, `Avatar` |
| Lists | `VirtualList`, `window(..)`, `Transition`, `TransitionGroup` |
| Keys | `GlobalKeys`, `use_global_key`, `use_global_keys`, `use_key_claim`, `Chord` |
| Data | `Chart` (lines, areas, bands, bars, dots; log and time axes; reference lines), and with feature `draw`: `Heatmap`, `Canvas` + `Draw` ([drawing](drawing.md)) |
| Other | `Markdown`, `ZoomPan`, `QrScanner` (QR codes from the camera), `Browser` (a guest web page), `Island` / `WebIsland` (plain JS inside a view), `SignIn`, `ConnectPage`, `TimeTravelPanel`, `Defer`, `use_held`, `use_spring`, `use_frame`, `use_interval`, `use_window_event`, `use_window_listener`, `use_back_button` |

The parts a person uses inside a control carry handles of their own for
tests and agents: a tab's, nav item's or menu item's id, `menuTrigger`,
`menuScrim`, `modalBackdrop`, `confirmOk`, `confirmCancel`, `toastDismiss`,
`alertDismiss`, `pagePrev`, `pageNext`, `page{n}`, `zoomIn`, `zoomOut`,
`zoomFit`, `zoomStage`, and the sign-in form's `signin…` parts.

## Setup

The kit's stylesheet comes with the theme: the app template's
`aio::use_css!("assets/style.css")` puts aio's CSS first, as `[ui]` asks
([theming](theming.md#the-pages-css)); `aio::kit::theme_css(hue)` is the
kit's theme alone (it styles the kit's classes and nothing else). An app with no
sheet of its own can place `UiStyles { hue: aio::hue!() }` once near its
root instead (aio's `<UiStyles/>`; `scheme` unset: the app's `[ui]
scheme`). `aio::kit::CSS` is the
kit's rules alone, without tokens. Forget it and the controls render as
bare HTML (a `Menu` draws its items inline); a debug build says so once
in the log, naming the control. A rule of the app's own that names a kit
class (`.aio-btn`, `.aio-menu`) counts as styling it.

The kit's colours are `--aio-ui-*` tokens, each defaulting to the theme's
(`--aio-ui-accent` to `--aio-accent`…): set the theme's token to change
the app, the kit's to change the controls only
([kit tokens](theming.md#the-kits-own-tokens)).

## Buttons and fields

<!-- ask: use ready-made buttons, fields and dialogs -->

```rust
use aio::kit::{Button, Checkbox, Field, Input, Opt, RadioGroup, Select, Size, Slider, Switch, Textarea, Variant};
use aio::ui::prelude::*;

#[component]
fn Profile() -> View {
    let name = signal(String::new);
    let bio = signal(String::new);
    let lang = signal(|| "en".to_string());
    let size = signal(|| "M".to_string());
    let news = signal(|| false);
    let sync = signal(|| true);
    let volume = signal(|| 5.0);
    let mut saved = signal(|| 0);
    let missing = memo(move || name.with(|n| n.trim().is_empty()));
    rsx! {
        Field { label: "Name", hint: "As others see it", required: true,
            error: missing.get().then(|| "Your name, please".to_string()),
            Input { "data-t": "name", value: name.get(), placeholder: "Ada", oninput: move |v| name.set(v) }
        }
        Field { label: "About you",
            Textarea { "data-t": "bio", value: bio.get(), rows: 4, oninput: move |v| bio.set(v) }
        }
        Field { label: "Language",
            Select { "data-t": "lang", value: lang.get(), onchange: move |v| lang.set(v),
                options: vec![
                    Opt { label: "English".into(), ..Opt::from("en") },
                    Opt { label: "Deutsch".into(), ..Opt::from("de") },
                ],
            }
        }
        RadioGroup { label: "Size", options: vec![Opt::from("S"), Opt::from("M"), Opt::from("L")],
            value: size.get(), onchange: move |v| size.set(v) }
        Checkbox { "data-t": "news", label: "Send me news", checked: news.get(), onchange: move |on| news.set(on) }
        Switch { "data-t": "sync", label: "Sync", checked: sync.get(), onchange: move |on| sync.set(on) }
        Field { label: "Volume",
            Slider { "data-t": "volume", value: volume.get(), max: 10.0, oninput: move |v| volume.set(v) }
        }
        Button { "data-t": "save", variant: Variant::Primary, size: Size::Lg, disabled: missing.get(),
            onclick: move |_| saved += 1, "Save" }
        p { "data-t": "out", "{saved} {lang} {size} {news} {sync} {volume}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Profile);
assert!(ui.disabled("save"), "nothing typed yet");
assert_eq!(ui.attr("name", "aria-invalid").as_deref(), Some("true"), "the Field's error marks its control");
ui.type_text("name", "Ada");
ui.select("lang", "de");
ui.check("news");
ui.click("sync");
ui.press("volume", "ArrowRight");
ui.click("save");
assert_eq!(ui.text("out"), "1 de M true false 6");
# }
```

| Component | Props (besides `class` and any attribute) |
|---|---|
| `Button` | `variant: Variant` (`Primary`, `Secondary` default, `Ghost`, `Danger`), `size: Size` (`Sm`, `Md` default, `Lg`), `r#type` (`"button"` by default, so it never submits a form by accident; `"submit"`), `disabled`, `onclick`, `onmounted`, children |
| `Field` | `label`, `hint` (text, state as `"{n} left"`, or any view), `error` (shown, and the control marked `aria-invalid`), `required`, children: the control, which it labels and describes |
| `Input` | `value`, `r#type` (`"text"`), `placeholder`, `disabled`, `invalid`, `oninput(String)`, `onchange(String)`, `onkeydown` |
| `Textarea` | `value`, `placeholder`, `rows` (3), `disabled`, `invalid`, `oninput(String)`, `onkeydown` |
| `Select` | `options: Vec<Opt>`, `value`, `disabled`, `invalid`, `onchange(String)` |
| `Checkbox` | `checked`, `label`, `disabled`, `onchange(bool)` |
| `Switch` | `checked`, `label`, `disabled`, `onchange(bool)`: a real checkbox with `role="switch"` (Space toggles it) |
| `Slider` | `value`, `min` (0), `max` (100), `step` (1), `disabled`, `oninput(f64)` (while it moves), `onchange(f64)` (let go): a real `input type="range"` in the theme's accent, named by the `Field` around it or an `aria-label`; the arrow keys, Home, End, Page Up and Page Down move it; `"aria-valuetext"` says a value that is not a plain number |
| `RadioGroup` | `options: Vec<Opt>`, `value`, `label` (or the `Field` around it), `name`, `disabled`, `onchange(String)`: native radios, arrows move |

- `Opt { value, label, disabled, view }`; `Opt::from("S")` is one whose
  label is its value; `.view(rsx! { .. })` shows any view beside its
  radio instead of the label, which still names it.
- Every control is controlled: it shows `value` / `checked` and tells its
  handler; keep the value in a signal or a cell and set it there.
- `aio::ui::btn("primary")` and `aio::ui::input_cls(extra, invalid)` give
  the same classes to a plain element.
- Forms with rules, touched fields and async checks: [forms](forms.md).

## Code

`CodeArea` is a code editor's light core for notes, dev tools, config
editors and learning apps: monospaced text, line numbers, the app's
highlighting and line marks, Tab that indents. The real control is a
`textarea`; a highlighted copy of its text lies under it, in one scroller.
The kit has no grammars: the app gives each line's runs of `(class,
text)`, from its own highlighter or none.

```rust
use aio::kit::{CodeArea, Field};
use aio::ui::prelude::*;

/// Runs of `(class, text)` per line: here `let` is a keyword.
fn highlight(code: &str) -> Vec<Vec<(String, String)>> {
    let run = |w: &str| (if w.trim() == "let" { "kw" } else { "" }.to_string(), w.to_string());
    code.split('\n').map(|l| l.split_inclusive(' ').map(run).collect()).collect()
}

#[component]
fn Lesson() -> View {
    let code = signal(|| "let a = 1\nlet b = a +".to_string());
    let runs = signal(|| 0);
    rsx! {
        style { ".kw {{ color: #a626a4; font-weight: 600 }} .lesson {{ height: 12em }}" }
        Field { label: "Your code",
            CodeArea { "data-t": "code", class: "lesson", value: code.get(), oninput: move |v| code.set(v),
                spans: highlight(&code.get()),
                // Line 2 (from 0: 1) has an error; line 1 runs now.
                marks: vec![(1, "error".to_string()), (0, "current".to_string())],
                tab_size: 2,
                onkeydown: move |e: KeyboardEvent| if e.key() == Key::Enter && e.modifiers().ctrl() { runs += 1 },
            }
        }
        p { "data-t": "runs", "{runs}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Lesson);
ui.type_text("code", " 1");
ui.press("code", "ctrl+Enter");
assert_eq!((ui.value("code"), ui.text("runs")), ("let a = 1\nlet b = a + 1".into(), "1".into()));
ui.press("code", "Tab"); // stays in the field
assert_eq!(ui.value("code"), "let a = 1\nlet b = a + 1 ");
# }
```

| Prop | Does |
|---|---|
| `value`, `oninput(String)` | the text, controlled as `Textarea`'s |
| `spans: Vec<Vec<(String, String)>>` | per line, its runs of `(class, text)`; a line whose runs don't spell it (highlighting not caught up yet) shows plain, so the copy never strays from the text |
| `marks: Vec<(usize, String)>` | `(line, class)`, lines from 0: the class goes on the line's row, number and text; `error` (a solid bar), `warning` (a dashed one) and `current` (a bold number) have a look, any other is the app's (`.heat-3 { background: .. }`) |
| `tab_size` (4) | Tab puts spaces to the next stop, or indents each line of a selection; Shift+Tab outdents; Escape, then Tab, leaves the field |
| `wrap` | long lines wrap (off: the box scrolls sideways) |
| `onkeydown` | the field's keys (Ctrl+Enter to run) |
| `onmounted` | the textarea's `MountedData`: its `selection()`, `set_selection(s)`, `insert_text(text)` ([views](views.md#a-text-fields-selection)) |
| `class`, `style` | size the box (it scrolls inside); every other attribute (`id`, `aria-label`, `readonly`, `placeholder`, `"data-t"`) goes on the textarea |

- Tab is done in the page, through the browser's own typing: never late,
  and Ctrl+Z takes it back. An IME's composition shows as typed and the
  copy under it hides until it ends.
- Its sheet and script come with it: an app without a `CodeArea` carries
  neither.
- Not an editor clone: no grammars, no multiple carets, no folding. A
  full editor (CodeMirror, Monaco) runs as an [island](islands.md).

## Tabs, menus and navigation

```rust
use aio::kit::{Breadcrumb, Crumb, Menu, MenuItem, NavItem, NavList, Pagination, Tab, Tabs};
use aio::ui::prelude::*;

#[component]
fn Settings() -> View {
    let tab = signal(|| "general".to_string());
    let picked = signal(String::new);
    let page = signal(|| 1u32);
    let section = signal(|| "home".to_string());
    rsx! {
        NavList { label: "Sections", value: section.get(), onchange: move |id| section.set(id),
            items: vec![NavItem::new("home", "Home"), NavItem::new("jobs", "Jobs"), NavItem::new("logs", "Logs").disabled()],
        }
        Breadcrumb { items: vec![Crumb::new("Home").href("/"), Crumb::new("Settings")] }
        Tabs { label: "Settings", value: tab.get(), onchange: move |id| tab.set(id),
            tabs: vec![
                Tab::new("general", "General", rsx! { p { "data-t": "panel", "general" } }),
                Tab::new("about", "About", rsx! { p { "data-t": "panel", "about" } }),
                Tab::new("beta", "Beta", rsx! {}).disabled(),
            ],
        }
        Menu { label: "More", trigger: rsx! { "⋯" },
            items: vec![
                MenuItem::new("export", "Export"),
                MenuItem::new("reset", "Reset").disabled(),
                MenuItem::new("delete", "Delete").danger(),
            ],
            onselect: move |id: String| picked.set(id),
        }
        Pagination { page: page.get(), pages: 12, onpage: move |p| page.set(p) }
        p { "data-t": "state", "{picked} {page}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Settings);
ui.click("about");
assert_eq!(ui.text("panel"), "about");
ui.press("about", "ArrowRight"); // skips the disabled tab, wraps to the first
assert_eq!(ui.text("panel"), "general");
ui.click("menuTrigger");
ui.click("export");
ui.click("pageNext");
ui.click("page4");
assert_eq!(ui.text("state"), "export 4");
ui.press("home", "ArrowDown"); // moves focus only
ui.press("jobs", "Enter");
assert_eq!(ui.attr("jobs", "aria-current").as_deref(), Some("page"));
# }
```

| Component | Props |
|---|---|
| `Tabs` | `tabs: Vec<Tab>`, `value` (unset: it keeps its own, from the first enabled tab), `label`, `rtl`, `scroll`, `onchange(id)`. Tabs that don't fit wrap to another row; `scroll: true` keeps one row that scrolls sideways. Arrows move (wrapping, skipping disabled tabs, mirrored right to left), Home and End jump; only the active tab is in the tab order, so Tab goes on into its panel. The panel renders only while active. |
| `Tab::new(id, label, panel)` | `.disabled()`; its id is its handle |
| `NavList` | a sidebar's rail of pages: `items: Vec<NavItem>`, `value` (unset: it keeps its own, from the first enabled item), `label` (the `nav` landmark's name), `onchange(id)`. The current item is `aria-current="page"`. One tab stop: ↑ and ↓ move focus (wrapping, skipping disabled items), Home and End jump, Enter or Space opens; Tab leaves, and coming back lands on the item last left (the current one once the page changed). |
| `NavItem::new(id, label)` | `.disabled()`; the label is text or any view (an icon and a name); its id is its handle |
| `Menu` | `trigger: View`, `items: Vec<MenuItem>`, `label` (the trigger's name when it isn't text), `onselect(id)`. Enter, Space or ↓ open it on the first item (↑ on the last), arrows and Home/End move, Escape closes it and puts focus back on the trigger, Tab or a click outside closes it. Handles: `menuTrigger`, `menuScrim`, each item's id. |
| `MenuItem::new(id, label)` | `.disabled()`, `.danger()` |
| `Breadcrumb` | `items: Vec<Crumb>`, `separator` (text or any view; `/` unset), `label` (`"Breadcrumb"`); the last crumb is the page you are on (`aria-current="page"`), never a link |
| `Crumb::new(label)` | `.href(url)` or `.onclick(handler)`; neither: plain text |
| `Pagination` | `page` (from 1), `pages`, `onpage(u32)`, `window` (5 numbered pages), `label`. Targets are clamped, the button for the page shown is disabled. Handles `pagePrev`, `pageNext`, `page{n}`. |

## Layout and data

```rust
use aio::kit::{Align, Avatar, Card, Column, Row, Stack, Table};
use aio::ui::prelude::*;

#[derive(Clone, PartialEq)]
struct Item {
    id: u32,
    name: String,
    qty: u32,
}

#[component]
fn Stock() -> View {
    let opened = signal(String::new);
    let rows = vec![Item { id: 1, name: "Milk".into(), qty: 2 }, Item { id: 2, name: "Eggs".into(), qty: 12 }];
    rsx! {
        Card { title: rsx! { "Stock" }, footer: rsx! { "2 items" },
            Stack { gap: "8px",
                Row { Avatar { name: "Ada Lovelace" } span { "Ada's shop" } }
                Table {
                    columns: vec![
                        Column::text("Item", |r: &Item| r.name.clone()),
                        Column::text("Qty", |r: &Item| r.qty.to_string()).align(Align::End).width("6rem"),
                    ],
                    rows,
                    key_of: |r: Item| r.id.to_string(),
                    onrow: move |(r, _i): (Item, usize)| opened.set(r.name),
                }
            }
        }
        p { "data-t": "opened", "{opened}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Stock);
ui.click("row-2");
assert_eq!(ui.text("opened"), "Eggs");
ui.press("row-1", "Enter");
assert_eq!(ui.text("opened"), "Milk");
# }
```

| Component | Props |
|---|---|
| `Card` | `title: View`, `footer: View` (both optional), children |
| `Stack` | `gap` (`"12px"`, any CSS length), `align`, children: a column |
| `Row` | `gap`, `align`, children: a wrapping row |
| `Table<R>` | `columns: Vec<Column<R>>`, `rows: Vec<R>`, `key_of` (a stable key per row; the index by default), `empty` (shown with no rows: `"No rows"`), `onrow((R, index))`: then a row is in the tab order and Enter or Space opens it. Row handles `row-{key}`. |
| `Column::text(header, \|r\| ..)`, `Column::view(header, \|r, i\| rsx! { .. })` | `.align(Align::Start / Center / End)`, `.width("6rem")` |
| `Avatar` | `name`, `src` (an image; else initials on a colour from the name), `size` (32 px), `color` |
| `Direction` | `rtl`, children: a part of the page that runs right to left; the kit inside follows it |

## Status

| Component | Props |
|---|---|
| `Spinner` | `label` (`"Loading"`), announced to screen readers |
| `Progress` | `value: Option<f64>` (`None`, or not finite: the indeterminate bar), `max` (100), `label`, `show_value` (the percent beside it) |
| `Skeleton` | `width`, `height` (CSS lengths), `circle`, `lines` (1); hidden from screen readers, so put `aria-busy` on the region |
| `Alert` | `tone: Tone` (`Info` default, `Success`, `Warn`, `Error`), `title`, `ondismiss` (then a × button, `alertDismiss`), children; only `Error` interrupts (`role="alert"`) |
| `EmptyState` | `title`, `icon` (a glyph or any view), `description`, `action: View`: what an empty list shows, and what to do |
| `ConnectionStatus` | `status: aio::Status` (`use_status().get()`): "Reconnecting…" while the link is down (with how many changes wait once past 80% of `PENDING_MAX`; full, that new ones are refused), then "Connected" for two seconds; once, in the root |
| `Tooltip` | `text`, `placement` (`Placement::Top` default, `Bottom`, `Left`, `Right`), `bubble_id`, children: shown on hover and on keyboard focus, closed by Escape (a dialog around it on the next); anchored to its trigger in the window, so a scrolling or clipping box around it never cuts it, and with no room on its side it flips to the other; a kit control inside is described by it, a plain element takes `bubble_id` (from `use_id`) as its `aria-describedby` |

## Dialogs and toasts

<!-- ask: open a dialog or show a toast -->

```rust
use aio::kit::{Confirm, ConfirmButton, Modal, ToastHost, Tone, Variant, toast, toasts};
use aio::ui::prelude::*;

#[component]
fn Lists() -> View {
    let ask = signal(|| false);
    let info = signal(|| false);
    let mut lists = signal(|| 3);
    rsx! {
        ToastHost {}
        button { "data-t": "delete", onclick: move |_| ask.set(true), "Delete one" }
        Confirm {
            open: ask.get(),
            title: "Delete the list?",
            message: "Its items go too.",
            confirm_label: "Delete",
            danger: true,
            onconfirm: move |_| { ask.set(false); lists -= 1; toast("Deleted", Tone::Success); },
            oncancel: move |_| ask.set(false),
        }
        ConfirmButton { "data-t": "wipe", variant: Variant::Danger, confirm: "Delete every list?",
            onconfirm: move |_| lists.set(0), "Delete all" }
        button { "data-t": "about", onclick: move |_| info.set(true), "About" }
        Modal { open: info.get(), title: "About", onclose: move |_| info.set(false),
            footer: rsx! { button { "data-t": "close", onclick: move |_| info.set(false), "Close" } },
            p { "Lists, version 1" }
        }
        p { "data-t": "count", "{lists}" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Lists);
ui.click("delete");
ui.click("confirmOk");
assert_eq!(ui.text("count"), "2");
assert_eq!(ui.run(toasts), ["Deleted"]);
ui.click("wipe");
ui.click("confirmCancel");
assert_eq!(ui.text("count"), "2", "cancelled: nothing happened");
ui.click("about");
ui.press("close", "Escape");
assert!(ui.absent("close"), "Escape closed the dialog");
# }
```

| Component or call | Props or arguments |
|---|---|
| `Modal` | `open`, `onclose` (Escape and a backdrop click, `modalBackdrop`, call it when `dismissable`, the default), `title`, `footer: View`, children. Focus stays inside while it is open and goes back where it was; the latest opened is on top; it renders nothing while closed. `aria-*` attributes go on the dialog (`aria-label` names one with no title), others on the backdrop. |
| `Confirm` | `open`, `onconfirm`, `oncancel` (also Escape and the backdrop), `title`, `message`, `confirm_label` (`"Confirm"`), `cancel_label` (`"Cancel"`), `danger`. Handles `confirmOk`, `confirmCancel`. |
| `ConfirmButton` | `confirm` (the question), `onconfirm` (only once confirmed), `confirm_title`, `confirm_label`, `cancel_label`, `variant` (`Danger` makes the confirm button danger too), `disabled`, children; focus returns to it when the dialog closes |
| `ToastHost` | once, in the root: a polite live region (an error toast is an alert) |
| `toast(text, tone)` | the usual notice: shows for 4 s |
| `toast_for(text, tone, stay)` | for another time: `stay: Option<Duration>`; `None`: until dismissed (its ×, `toastDismiss`) |
| `toast_handle(text, tone, stay)` | one your code takes away: `toast_for`, giving a `Toast` whose `.dismiss()` takes it away early (a "Saving…" until the save ends) |
| `toast_view(view, tone, stay)` | markup instead of text (a link, a bold word), giving its `Toast` as `toast_handle` does |
| `toasts()` | the messages showing, oldest first (for tests and agents; a `toast_view` is `""`) |
| `Portal { children }` / `PortalHost` | draws its children in the host (put it around the app once) while it lives: a popover that must escape an `overflow: hidden` box ([islands](islands.md)); `Portal { target: "side" }` draws in the `PortalHost { name: "side" }` showing anywhere on the page (aio's `target`; none showing: in place) |

Call `toast` on the UI thread (a handler, a view's task). From a method
or an effect, tell people with `cx.tell(..)` instead
([effects](../state/effects.md#telling-people)).

## Keys

<!-- ask: add a keyboard shortcut -->

```rust
use aio::kit::{Chord, GlobalKeys, use_global_key, use_global_keys, use_key_claim};
use aio::ui::prelude::*;

static COUNT: Global<i32> = Global::new(|| 0);

#[component]
fn App() -> View {
    rsx! { GlobalKeys { Editor {} } } // the app's root: bindings fire under it
}

#[component]
fn Editor() -> View {
    // Fires once while held: only movement keys repeat by default.
    use_global_key("mod+s", |_| *COUNT.write() += 1);
    use_global_key("ArrowDown", |_| *COUNT.write() += 1); // repeats
    use_global_key(Chord::parse("mod+z").unwrap().repeating(true), |_| *COUNT.write() -= 1);
    // A list in one hook (hooks can't be called in a loop): 1…9 set the count.
    use_global_keys((1..=9).map(|n| (n.to_string(), move |_| *COUNT.write() = n)));
    // Taken before any element hears it (aio's capture listener).
    use_key_claim("Tab", |_| {});
    rsx! {
        // The page keeps these keys from the browser inside this element.
        div { "data-t": "editor", tabindex: "0", "data-aio-prevent": "ArrowUp ArrowDown PageUp PageDown Home End Tab", "{COUNT}" }
    }
}
# fn main() {
let mut ui = aio::testing::TestUi::new(App);
ui.press("editor", "ctrl+s");
assert_eq!(ui.text("editor"), "1");
# }
```

- A chord is modifiers then a key, joined by `+`: `ctrl`, `shift`, `alt`,
  `meta`, `mod` (Ctrl, or ⌘ on macOS), then a character or a DOM key name
  (`Enter`, `esc`, `space`, `ArrowUp`/`up`, `F1`). `TestUi::press` and
  `ax trigger <app> window press ctrl+n` take the same words.
- Bindings don't fire while typing in a field (a text `input`, a
  `textarea`, a `select`, a `contenteditable` element; not a checkbox or a
  button) unless they say so (`Chord::in_fields`); a key pressed with
  nothing focused reaches them too, the app root's as air routes it (the
  page's own listeners, a game's on the window, hear it once, the person's;
  a claimed key not at all). An element that types though it is no
  field (a canvas editor) calls `aio::kit::field_key(&e)` in its `onkeydown`.
  Space and Enter that press a focused control (a button, a link, a
  checkbox or radio, a `summary`, a `role` of `button`, `switch`,
  `checkbox`, `menuitem`, `tab` or `link`) are the control's alike: a
  Space binding doesn't fire as well (`Chord::in_fields` fires there too;
  `KeyboardData::presses_control()` tells such a press).
- `e.prevent_default()` in a `keydown` handler works in a desktop window
  while the app answers within 50 ms ([views](views.md#events)). For a key
  that must hold always, put
  `data-aio-prevent` on the element instead (`Space` names the space
  bar: a focused button inside isn't pressed). A field keeps its own keys
  inside such an element; one it names itself (`data-aio-prevent="Tab"`
  on a `textarea` that indents) it doesn't, even as a dialog's last
  control. The pointer's defaults too ([views](views.md#events)).
- Only arrows, PageUp/PageDown and Backspace repeat when held (aio's
  `REPEATABLE_KEYS`); `Chord::repeating(bool)` overrides.
- A modifier is a key too (`"super"`, `"ctrl+shift"`: held as it goes
  down). `Chord::parse("super")?.tapped()` fires as the key is let go,
  and only if no other key or mouse button went down meanwhile: Super
  tapped alone opens a launcher. `use_global_key` only (`use_key_claim`
  takes keys as they go down). It fires while the window has focus, and
  only for what the desktop lets through: GNOME takes Super tapped alone
  for its overview, KDE Plasma for its launcher, Windows for Start, so
  there the window sees Super only if the person rebinds the desktop's key
  (GNOME: `org.gnome.mutter overlay-key`); macOS leaves ⌘ to the app. Alt
  tapped alone shows a window's menu bar on Windows and Linux, where it
  has one.

### Keyboard-first pages

The page does the WAI-ARIA keyboard patterns itself, from an attribute,
inside the key event (no round trip: the focus moves before the browser
acts on the key, and the view still hears it):

```rust
use aio::ui::prelude::*;

#[component]
fn Launcher() -> View {
    let size = signal(|| "m");
    rsx! {
        input { "data-t": "find", "aria-label": "Find", "data-aio-typing": true }
        // One Tab stop: ↑ ↓ Home End walk the rows.
        ul { "data-aio-roving": "",
            li { button { "data-t": "notes", "Notes" } }
            li { button { "data-t": "mail", "Mail" } }
        }
        // ← → move and pick (selection follows focus).
        div { role: "radiogroup", "aria-label": "Size", "data-aio-roving": "horizontal click",
            for s in ["s", "m", "l"] {
                button { key: "{s}", "data-t": s, role: "radio", "aria-checked": if size.get() == s { "true" } else { "false" },
                    onclick: move |_| size.set(s), "{s}"
                }
            }
        }
    }
}
# fn main() {
use aio::ui::prelude::{Key, Modifiers};
let mut ui = aio::testing::TestUi::new(Launcher);
ui.focus("notes");
ui.press_key(Key::ArrowDown, Modifiers::empty());
assert_eq!(ui.focused().as_deref(), Some("mail"));
ui.press_key(Key::Character("n".into()), Modifiers::empty());
assert_eq!(ui.value("find"), "n");
ui.press("m", "ArrowRight");
assert_eq!(ui.attr("l", "aria-checked").as_deref(), Some("true"));
# }
```

- `data-aio-roving` on a box (a list, a toolbar, a radio group, tabs): its
  controls (buttons, links, checkboxes, radios, `[tabindex]`) are one Tab
  stop. ↑ and ↓ move the focus among them, wrapping and skipping disabled
  ones; Home and End jump. The value's words: `horizontal` takes ← and →
  instead (mirrored right to left: the page's direction there, or `rtl` or
  `ltr` in the value), `horizontal vertical` both pairs, `click` clicks the
  item moved to. Tab leaves the box; Tab back in lands on the one it left,
  unless its marked item (`aria-selected`, `aria-checked`, `aria-pressed`
  or `aria-current`) changed since: then on that; with neither, on the
  marked one, else its first. The page sets the items' `tabindex` as the
  focus moves. A field inside keeps its arrows. The kit's `NavList` and
  `Tabs` are built on it.
- `data-aio-typing` on a field: a printable key pressed while no field
  has focus focuses it, and the character lands there (a launcher's or a
  list's search box). The first such field shown and enabled; in an open
  modal dialog, its own. No Ctrl, Alt or ⌘ shortcut moves there, nor Space
  on a control (it presses it). A global key bound to a plain character
  (`/`, `?`) fires as well: give it a modifier on such a page.
- A `switch` toggles with Space (the WAI-ARIA pattern); ← and → turning it
  off and on is an app's `onkeydown`.

## Forms

```rust
use aio::kit::{Field, Input, Problems, use_form};
use aio::ui::prelude::*;

#[derive(Clone, Default, PartialEq)]
struct Signup {
    name: String,
    age: Option<u32>,
}

/// One function names the field each problem is about.
fn check(s: &Signup) -> Problems {
    let mut p = Problems::new();
    if s.name.trim().is_empty() {
        p.push(("name", "Your name, please".into()));
    }
    if s.age.is_some_and(|a| a < 18) {
        p.push(("age", "18 or older".into()));
    }
    p
}

#[component]
fn Form() -> View {
    let f = use_form(Signup::default, check);
    rsx! {
        form { onsubmit: move |e| { e.prevent_default(); if let Some(_ok) = f.submit() { /* act!(..) */ } },
            Field { label: "Name", error: f.error("name"),
                Input { "data-t": "name", value: f.values().name, oninput: move |n| f.edit("name", |s| s.name = n), onchange: move |_| f.touch("name") }
            }
            Field { label: "Age", error: f.error("age"),
                Input { r#type: "number", oninput: move |n: String| f.edit("age", |s| s.age = n.parse().ok()) }
            }
            button { "data-t": "submit", r#type: "submit", "Sign up" }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Form);
assert_eq!(ui.attr("name", "aria-invalid"), None, "no error before a submit or a leave");
ui.click("submit");
assert_eq!(ui.attr("name", "aria-invalid").as_deref(), Some("true"));
# }
```

A field's error shows once it was left or a submit was tried.
`use_async_rule(f, "name", |s| s.name.clone(), debounce, |name| async ..)`
adds a rule that waits (a uniqueness lookup). Enter in a form with no
submit button submits it, as in aio; one whose button the view enables a
frame later is submitted once it is. `move_item(&mut rows, from, to)`
reorders a field array (aio's `useFieldArray`). Every part of it, with
validation, submitting and server errors: [forms](forms.md).

## Long lists

<!-- ask: show a list of thousands of rows -->

```rust
use aio::kit::VirtualList;
use aio::ui::prelude::*;

#[component]
fn Names(names: Vec<String>) -> View {
    rsx! {
        VirtualList {
            len: names.len(),
            row_height: 28.0,
            height: 400.0,
            row: move |i: usize| rsx! { div { class: "name", "{names[i]}" } },
        }
    }
}

#[component]
fn App() -> View {
    rsx! { Names { names: (0..10_000).map(|i| format!("person {i}")).collect::<Vec<_>>() } }
}

# fn main() {
let ui = aio::testing::TestUi::new(App);
let drawn = ui.count(".name");
assert!(drawn > 10 && drawn < 30, "{drawn} of 10000 rows are elements");
# }
```

| `VirtualList` prop | Is |
|---|---|
| `len` | how many rows |
| `row_height`, `height` | px; every row is `row_height` tall, the box `height` |
| `overscan` | rows drawn beyond each edge (3) |
| `scroll_to: Option<usize>` | a change scrolls that row to the top |
| `row: \|i\| rsx! { .. }` | the row at an index |

Only the rows the scroll shows, and `overscan` more each side, are
elements; a scroll within the rows drawn writes nothing; `scroll_to`
brings a row to the top. A keyboard list windowed by hand uses
`aio::kit::window(len, row, height, overscan, top)` and
`data-aio-reveal` on the cursor's row ([performance](../performance.md)).

## Motion

`Transition`, `TransitionGroup` (rows in, out, and sliding to where they
moved), `use_spring`, `use_frame` and `use_interval` are on
[animation](animation.md).

| Item | Is |
|---|---|
| `Transition { show, enter, exit, options, children }` | content that plays CSS keyframes as it comes and goes; the leaving content stays until its exit is over; `options: Timing` times both motions (aio's `options`) |
| `Motion::FADE`, `SLIDE`, `SCALE` (300 ms), `Motion::new("keyframes")`, `.ms(..)` | what plays |
| `TransitionGroup { items: Vec<(key, View)>, enter, exit, options, flip, flip_ms, row_class }` | a keyed list whose rows animate; `flip` slides moved rows |
| `use_spring(initial, Spring::default())` | a number springing to `.to(target)` (stiffness 170, damping 26); `.value()` |
| `use_frame(active, \|since_start, since_last\| ..)`, `use_interval(every, active, \|\| ..)` | per frame, on a timer, while `active` |

## Islands and other sites

```rust
use aio::kit::{Island, WebIsland};
use aio::ui::prelude::*;

#[derive(aio::serde::Serialize, Clone, PartialEq)]
#[serde(crate = "aio::serde")]
struct Chart {
    series: Vec<i32>,
}

/// The body of a function returning `mount(el, props, emit)`.
const CHART: Island = Island::js("return (el, p) => { el.textContent = p.series.join(','); };");

#[component]
fn Sales() -> View {
    rsx! {
        WebIsland::<Chart, ()> {
            island: CHART,
            props: Chart { series: vec![1, 2] },
            "data-t": "chart",
            loading: rsx! { span { "loading" } },
        }
    }
}
# fn main() {
let mut ui = aio::testing::TestUi::new(Sales);
ui.until_text("chart", "1,2");
# }
```

- An island is a box of the page drawn by the app's own JavaScript (a
  chart or map library, a React component with `Island::react`): props
  in, events out through `emit` to `onevent`. `mount` may return
  `{ update(props), unmount() }`; a prop change calls `update` in place.
- Its script runs in the page with the app's rights. A library the app
  doesn't vouch for goes in `Island::js(..).sandboxed()`: an iframe of its
  own origin, with no page DOM, wire, storage or cookies.
- The page loads nothing from the network: bundle the library into one
  script and give it with `include_str!`.
- `Browser { src }` shows someone else's site in the view (Electron's
  `<webview>`, sandboxed, its own session), when the window allows it
  ([views](views.md#the-window)); `keep_alive` remembers where it was,
  `host_keys` gives keys back to the app, `onevent` hears navigations.
- More on islands, foreign widgets, portals and other sites:
  [islands](islands.md).

## QR codes from the camera

```rust
use aio::kit::{QrScanner, QrState};
use aio::ui::prelude::*;

/// Where to pay: scanned, or pasted where there is no camera.
#[component]
fn PayTo() -> View {
    let to = signal(String::new);
    let scanning = signal(|| false);
    let camera = signal(|| true);
    rsx! {
        button { "data-t": "scan", onclick: move |_| scanning.set(true), "Scan" }
        if scanning.get() && camera.get() {
            QrScanner {
                "data-t": "camera",
                style: "height: 240px",
                onscan: move |text: String| {
                    to.set(text);
                    scanning.set(false);
                },
                onstate: move |s: QrState| camera.set(!matches!(s, QrState::NoCamera | QrState::Denied)),
            }
        }
        if !camera.get() {
            label { "data-t": "no-camera", "No camera: paste the address "
                input { "data-t": "paste", oninput: move |e| to.set(e.value()) }
            }
        }
        p { "data-t": "to", "{to}" }
    }
}
# fn main() {
let mut ui = aio::testing::TestUi::new(PayTo);
// A page without a camera (plain http): the scanner says so, the app offers a field.
ui.eval("Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined }); true");
ui.click("scan");
ui.until_contains("no-camera", "No camera");
ui.type_text("paste", "solana:7xKX");
ui.until_text("to", "solana:7xKX");
# }
```

- `QrScanner` shows the camera (the back one first) and calls `onscan`
  with each code's text: once, and again only after another code. It
  lets the camera go when it leaves the view.
- `torch: true` turns the camera's light on where it has one (a phone's
  back camera), for a code on a dark screen; `haptic: true` vibrates the
  device shortly on each code read, so the person stops aiming (Android:
  `[build.android] permissions = ["android.permission.VIBRATE"]`).
- `quiet: true` leaves out its own (English) words when there is no camera:
  say them in the app's language from `onstate`.
- A test has no camera: `getUserMedia` is refused there, so no test turns
  the real one on. `ui.camera_shows("https://pay.example/1")` gives the
  scanner a code to read ([UI tests](../testing/ui.md)).
- **Where it reads**: with the browser's own reader where there is one
  (`BarcodeDetector`: Electron and Chrome on macOS, Android's Chrome),
  else with aio's own ([`decode_qr`](#the-reader)), in the app: grey
  frames of at most 480 px a side, the next only once the last is read.
  An app that shows no scanner builds none of it.
- **The camera must be allowed**: the window's
  `Window { permissions: &["camera"] }`; on Android also
  `[build.android] camera = true` ([targets](../build/targets.md));
  in a browser, an https page (or localhost). The system asks once.
- **No camera**: the box says why (`role="status"`, `.aio-qr__note`), and
  `onstate` hears it: `Starting`, `Scanning`, `Denied`, `NoCamera`,
  `Failed(why)`. Offer to paste the text instead.
- Size it with `class` or `style`; the picture fills its box (`cover`).
- In a test, stand a canvas in for the camera
  (`navigator.mediaDevices.getUserMedia` answering
  `canvas.captureStream()`, set with `ui.eval` before it shows).

### The reader

`aio::kit::decode_qr(luma, width, height)` reads a QR code off a grey
picture (0 black, row by row): versions 1 to 40, every error-correction
level, numeric, alphanumeric and byte text (UTF-8, Latin-1 by its ECI);
turned, tilted, shaded, light on dark. `None`: no whole code, or kanji. A
picked image file or a pasted screenshot reads with it too.

## Markdown, zoom, deferred content

```rust
use aio::kit::{Defer, Markdown, Trigger, ZoomPan, ZoomView};
use aio::ui::prelude::*;

#[component]
fn Doc() -> View {
    let view = signal(ZoomView::default);
    rsx! {
        Markdown { "data-t": "md", source: "# Notes\n\n**Milk**, *eggs* and `bread`. [Shop](https://example.com/)\n\n| Item | Qty |\n|:--|--:|\n| Milk | 2 |\n\n- [x] bought" }
        ZoomPan { "data-t": "map", style: "width: 300px; height: 200px", onview: move |v| view.set(v),
            img { src: "map.png", alt: "Map" }
        }
        p { "data-t": "scale", {view.with(|v| v.scale.to_string())} }
        Defer { "data-t": "more", trigger: Trigger::Interaction, placeholder: rsx! { "Show the comments" },
            p { "data-t": "comments", "Comments" }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Doc);
assert_eq!(ui.count("[data-t=md] strong"), 1);
assert_eq!(ui.attr("css=[data-t=md] a", "target").as_deref(), Some("_blank"), "a link out opens outside");
assert_eq!(ui.count("[data-t=md] table td"), 2);
assert_eq!(ui.count("[data-t=md] li input[type=checkbox]:checked"), 1);
ui.click("zoomIn");
assert_ne!(ui.text("scale"), "1");
assert!(ui.absent("comments"));
ui.click("more");
assert!(ui.present("comments"));
# }
```

| Component | Props |
|---|---|
| `Markdown` | `source`: headings, paragraphs, **strong**, *em*, `code`, fenced code, quotes, lists (nested by an indent of 2 columns or more; an item may hold paragraphs and fences at that indent), task lists (`- [ ]`, `- [x]`: a checkbox that shows, never edits), pipe tables (`\| a \| b \|` over `\|:--\|--:\|`; a colon sets a column's side, `\\\|` is a pipe in a cell, a wide table scrolls in its own box), rules, links and images, as safe elements (no raw HTML; `javascript:` and `data:` links dropped; an `http(s)` link opens outside). `highlight: move \|(lang, text): (String, String)\| rsx! { .. }` makes a fence's code (spans of your classes; the kit has no grammars). `aio::kit::markdown::parse` gives the blocks. |
| `ZoomPan` | `min_scale` (0.1), `max_scale` (10), `initial: ZoomView { x, y, scale }`, `onview(ZoomView)`, `controls` (the ＋ － fit buttons: `zoomIn`, `zoomOut`, `zoomFit`; true), children; size it with `class` or `style`. The wheel zooms at the pointer, a drag pans (`zoomStage`). It takes the focus (`aria-label`: "Zoom and pan" unset): the arrow keys pan, `+` and `-` zoom about the centre, `0` resets to `initial`. `aio::kit::zoom_at` and `fit_view` are its pure math. |
| `Defer` | `trigger: Trigger` (`Now`, `After(d)`, `Idle`: after the first frame, `Viewport`: when it scrolls into view, `Hover`, `Interaction`: a click or key on it), `placeholder: View`, children |

## Other parts

| Item | Is |
|---|---|
| `TimeTravelPanel { timeline: use_time_travel().get(), onask: move \|a\| _ = time_travel(a) }` | the cell's history in a corner, hidden until Ctrl+.; undo, redo, pause, a step to go to (handles `timeTravel`, `ttUndo`, `ttRedo`, `ttPause`) |
| `ConnectPage { data, app }` | a client's connect page: an address and a pairing code, the app's servers on the LAN, the recent servers, why it shows (`use_connect_page`); the desktop and Android shells show it in a client's window by themselves ([desktop](../clients/desktop.md#the-connect-page)); parts `connectWhy`, `connectAddr`, `connectCode`, `connectGo`, `connectError`, `connectLook`, `near{n}`, `recent{n}`, `forget{n}` |
| `SignIn { client, on_signed }` (feature `server`) | a ready sign-in form: sign-up when the server allows it (`signup`), an email (`email`), the second-factor step, a forgotten password when the server sends mail (`forgot`), `title`; parts `signinId`, `signinEmail`, `signinPassword`, `signinCode`, `signinSubmit`… ([auth](../auth/README.md)) |
| `use_id(prefix)` | a stable, unique id per component, for `aria-controls`, `for` |
| `use_context_select(\|t: &T\| ..)` | a part of a `Signal<T>` context; follows only when it changes |
| `use_held(&pool, key)` | a held resource (a connection, a file) for this view, let go when the key changes or the view goes |
| `use_window_event(\|e\| ..)`, `WindowEvent` | the window's `MouseMove` (every `MOVE_MS`, 100 ms), `MouseDown`, `MouseUp`, `Click`, `Wheel`, `KeyDown`, `KeyUp`, `Resize { width, height }`, `Touch` (a finger down), `Shown` / `Hidden` (the tray, a minimize, a phone app in the background, another tab), `CloseRequested` (a close the app holds: `aio::ui::window::hold_close`), `Dropped { paths, x, y }` (files dropped on a desktop window); inside `GlobalKeys` |
| `use_window_listener("visibilitychange", \|e\| ..)` | any DOM event type the window hears (`online`, `scroll`, `pointermove` unthrottled…), its plain fields (`type`, `key`, `clientX`…) as JSON, each one; removed with the component (aio's `onWindowEvent(type)`) |
| `use_back_button(\|\| ..)` | Back while the view lives; true: taken ([routing](routing.md#back)) |
| `Browser { src, .. }` | someone else's site in the view ([islands](islands.md)) |

Labels and titles are markup, as aio's `string | VNode`: every label and
title is a `View` that takes text too: `Field`, `Checkbox`, `Switch`,
`Alert`, `Modal`, `Confirm`, `ConfirmButton`, `EmptyState`, `Tab::new`,
`MenuItem::new`, `Crumb::new`, `Column` headers, and `toast_view` for a
toast (`label: rsx! { b { "Name" } }`, or `label: "{n} picked"`, which
follows `n`).

## Gaps against aio

The kit matches aio's `aio/ui` component for component and adds the
controls aio apps wrote by hand (`Tabs`' right-to-left keys, `Defer`,
`ZoomPan`'s math, `TransitionGroup`); what aio has beyond it:

- **Data grids, date pickers**: neither has them; mount a library as an
  [island](islands.md). Charts, heat maps and 2-D drawing are the kit's
  own ([drawing](drawing.md)); aio had none.
- **Translations**: `aio::i18n` ([translations](i18n.md)); aio had none.
- **Icons, code highlighting grammars**: neither has them. `Markdown`'s
  `highlight` takes a highlighter of the app's.

## Common mistakes

- `TestUi::press` on a plain `div`: keys go to what has focus, and a
  `div` can't take it; give it `tabindex: "0"` or press on a control.
- No theme on the page: the controls render as bare HTML (a dev build
  says so once).
- A controlled control without its handler: `Switch { checked }` with no
  `onchange` never changes; keep the value in a signal or a cell.
- Two `ToastHost`s or `GlobalKeys`: one each, in the root.
- `prevent_default()` on a pointer or wheel event in a window: use `data-aio-prevent`.
- A `VirtualList` with rows of different heights: it assumes
  `row_height`; window by hand with `aio::kit::window` instead.
- A list row made of a plain `button` showing centred, with a border
  and a shadow: that is the look's button ([theming](theming.md)), not
  the kit. Give the row `class: "aio-plain"`: no look at all, and any
  rule of yours wins.
- `Button` inside a `form` expected to submit: its type is `"button"`;
  write `r#type: "submit"`.
- `toast(..)` from a cell method or effect: it belongs to the UI thread;
  use `cx.tell(..)`.
- A `Field` around two controls: it labels the first; give each its own.

## API

`cargo doc -p aio-rs --no-deps --all-features --open`, module `aio::kit`:
every component's props, each hook, `theme`, `markdown`.
