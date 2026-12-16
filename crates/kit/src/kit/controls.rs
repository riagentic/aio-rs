//! The controls a dashboard needs beyond inputs (aio's `controls.ts`): radio
//! group, switch, tabs, nav list, progress, alert, tooltip, menu, breadcrumb,
//! skeleton, empty state, connection status. Keyboard first: each does its WAI-ARIA
//! pattern (tabs arrow between, a menu opens on ArrowDown and closes on
//! Escape back to its trigger, a tooltip closes on Escape).
use super::form::{Opt, use_field};
use super::{join, use_id};
use aio_core::ui::prelude::*;
use std::rc::Rc;

/// Native radios sharing one `name` in a `role="group"`: the browser gives
/// arrow keys, roving focus and "one of N" for free.
#[component]
pub fn RadioGroup(
    #[props(into)] options: Prop<Vec<Opt>>,
    #[props(default, into)] value: Prop<String>,
    /// Wired to a form's field ([`Form::bind`](super::Form::bind)).
    bind: Option<super::Bind>,
    /// The group's name; required unless a `Field` around it names it.
    #[props(into)]
    label: Prop<Option<String>>,
    #[props(into)] name: Option<String>,
    #[props(default)] disabled: Prop<bool>,
    onchange: Option<EventHandler<String>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let own = use_id("radio");
    let name = name.unwrap_or(own);
    let w = use_field(false, true);
    let value = match bind.clone() {
        Some(b) => Prop::from(memo(move || b.value())),
        None => value,
    };
    rsx! {
        div {
            class: join("aio-radios", &class.get()),
            role: "group",
            "aria-label": label.get(),
            "aria-labelledby": w.labelledby(),
            "aria-describedby": w.described(),
            ..attributes,
            for o in options.get() {
                label { key: "{o.value}", class: "aio-radio-row", "data-disabled": (disabled.get() || o.disabled).then_some(""),
                    input {
                        r#type: "radio",
                        class: "aio-radio",
                        name: "{name}",
                        value: "{o.value}",
                        checked: o.value == value.get(),
                        disabled: disabled.get() || o.disabled,
                        "aria-label": "{o.label}",
                        oninput: {
                            let (v, bind) = (o.value.clone(), bind.clone());
                            move |_| {
                                if let Some(b) = &bind {
                                    b.input(v.clone());
                                    b.blur();
                                }
                                if let Some(f) = onchange {
                                    f.call(v.clone())
                                }
                            }
                        },
                    }
                    span { {o.view.clone().unwrap_or_else(|| rsx! { "{o.label}" })} }
                }
            }
        }
    }
}

/// An on/off toggle: a real `<input type="checkbox" role="switch">` (Space
/// toggles it, a reader says on/off). `onchange` gets the new state.
#[component]
pub fn Switch(
    #[props(default)] checked: Prop<bool>,
    /// Wired to a form's bool field ([`Form::bind_check`](super::Form::bind_check)).
    bind: Option<super::Bind>,
    #[props(default)] disabled: Prop<bool>,
    /// Beside it: text or any view.
    label: Option<View>,
    onchange: Option<EventHandler<bool>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let labelled = label.is_some();
    let w = use_field(labelled, false);
    let named = use_id("switch");
    let (checked, onchange) = super::bound_check(bind, checked, onchange);
    let input = rsx! {
        input {
            r#type: "checkbox",
            role: "switch",
            class: if labelled { "aio-switch".into() } else { join("aio-switch", &class.get()) },
            checked,
            disabled,
            id: w.id.clone(),
            "aria-labelledby": labelled.then(|| format!("{named}-label")),
            "aria-describedby": w.described(),
            "aria-invalid": w.invalid().then_some("true"),
            oninput: move |e| if let Some(f) = onchange { f.call(e.checked()) },
            ..attributes,
        }
    };
    if !labelled {
        return input;
    }
    rsx! {
        label { class: join("aio-switch-row", &class.get()),
            {input}
            span { id: "{named}-label", {label} }
        }
    }
}

/// One tab of [`Tabs`]: its id (what `value` and `onchange` speak), its
/// label, and its panel (built while active).
#[derive(Clone, PartialEq)]
pub struct Tab {
    pub id: String,
    /// Text or any view.
    pub label: View,
    pub disabled: bool,
    pub panel: View,
}

impl Tab {
    pub fn new<M>(id: impl Into<String>, label: impl ::air::IntoViewValue<M>, panel: View) -> Self {
        Self { id: id.into(), label: label.into_view_value(), disabled: false, panel }
    }

    pub fn disabled(self) -> Self {
        Self { disabled: true, ..self }
    }
}

/// A tab id as a DOM id piece: whitespace and `%` percent-escaped by UTF-8
/// byte, so "General settings" stays one id and two ids never collide.
fn dom_id(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for c in id.chars() {
        if c == '%' || c.is_whitespace() {
            let mut b = [0u8; 4];
            for byte in c.encode_utf8(&mut b).bytes() {
                out.push_str(&format!("%{byte:02x}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A part of the page whose text runs right to left (`rtl`) or left to
/// right: a `dir` box with no layout of its own (`display: contents`), and
/// the kit controls inside follow it (aio read the closest `[dir]`). An app in
/// a right-to-left language wraps its root in one.
#[component]
pub fn Direction(rtl: Prop<bool>, children: View) -> View {
    rsx! {
        div { dir: if rtl.get() { "rtl" } else { "ltr" }, style: "display:contents", {children} }
    }
}

/// Tabs: arrows move (wrapping, skipping disabled tabs; mirrored right to
/// left: `rtl`, else the page's direction there, as a [`Direction`] sets
/// it), Home/End jump, in the page itself (`aio::page::ROVE`), and only
/// the active tab is in the tab order, so Tab moves on into the panel.
/// Controlled with `value`; else it remembers its own,
/// starting at the first enabled tab (also when the chosen one is gone).
/// Tabs that don't fit wrap to another row; `scroll` keeps them on one,
/// scrolling sideways.
#[component]
pub fn Tabs(
    #[props(into)] tabs: Prop<Vec<Tab>>,
    #[props(into)] value: Prop<Option<String>>,
    #[props(into)] label: Prop<Option<String>>,
    rtl: Prop<Option<bool>>,
    #[props(default)] scroll: Prop<bool>,
    onchange: Option<EventHandler<String>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let base = use_id("tabs");
    let first = memo(move || {
        tabs.with(|t| t.iter().find(|t| !t.disabled).or(t.first()).map(|t| t.id.clone()).unwrap_or_default())
    });
    let inner = signal(|| value.get_untracked().unwrap_or(first.get_untracked()));
    let controlled = value.is_live() || value.with_untracked(Option::is_some);
    let active = memo(move || {
        value.get().unwrap_or_else(|| {
            let i = inner.get();
            if tabs.with(|t| t.iter().any(|t| t.id == i)) { i } else { first.get() }
        })
    });
    let shown = memo(move || tabs.with(|t| t.iter().find(|t| t.id == active.get()).cloned()));
    let stop = memo(move || {
        let cur = active.get();
        if tabs.with(|t| t.iter().any(|t| t.id == cur && !t.disabled)) { cur } else { first.get() }
    });
    let select = move |id: String| {
        if !controlled {
            inner.set(id.clone());
        }
        if let Some(f) = onchange {
            f.call(id)
        }
    };
    let rows =
        memo(move || tabs.with(|t| t.iter().map(|t| (t.id.clone(), t.label.clone(), t.disabled)).collect::<Vec<_>>()));
    rsx! {
        div { class: join("aio-tabs", &class.get()), ..attributes,
            div { class: if scroll.get() { "aio-tablist aio-tablist--scroll" } else { "aio-tablist" }, role: "tablist", "aria-label": label,
                // The page moves and picks (`aio::page::ROVE`): no round trip per arrow.
                "data-aio-roving": match rtl.get() {
                    Some(true) => "horizontal vertical click rtl",
                    Some(false) => "horizontal vertical click ltr",
                    None => "horizontal vertical click",
                },
                for (id, name, off) in rows.get() {
                    button {
                        key: "{id}",
                        "data-t": "{id}",
                        r#type: "button",
                        id: "{base}-tab-{dom_id(&id)}",
                        class: if active.get() == id { "aio-tab aio-tab--active" } else { "aio-tab" },
                        role: "tab",
                        "aria-selected": if active.get() == id { "true" } else { "false" },
                        "aria-controls": "{base}-panel",
                        tabindex: if stop.get() == id { "0" } else { "-1" },
                        disabled: off,
                        onclick: {
                            let id = id.clone();
                            move |_| if !off { select(id.clone()) }
                        },
                        {name}
                    }
                }
            }
            div {
                class: "aio-tabpanel",
                role: "tabpanel",
                id: "{base}-panel",
                "aria-labelledby": shown.with(|s| s.as_ref().map(|t| format!("{base}-tab-{}", dom_id(&t.id)))),
                tabindex: "0",
                {shown.get().map(|t| t.panel)}
            }
        }
    }
}

/// One page of a [`NavList`]: its id (what `value` and `onchange` speak)
/// and its label.
#[derive(Clone, PartialEq)]
pub struct NavItem {
    pub id: String,
    /// Text or any view (an icon and a name, a count).
    pub label: View,
    pub disabled: bool,
}

impl NavItem {
    pub fn new<M>(id: impl Into<String>, label: impl ::air::IntoViewValue<M>) -> Self {
        Self { id: id.into(), label: label.into_view_value(), disabled: false }
    }

    pub fn disabled(self) -> Self {
        Self { disabled: true, ..self }
    }
}

/// A vertical rail of pages (a sidebar), the current one
/// `aria-current="page"`. One tab stop: ↑ and ↓ move focus (wrapping,
/// skipping disabled items), Home and End jump, Enter or Space opens the
/// page; Tab leaves, and coming back lands on the item last left (the
/// current one once the page changed). Controlled with `value`; else it
/// remembers its own, starting at the first enabled item.
#[component]
pub fn NavList(
    #[props(into)] items: Prop<Vec<NavItem>>,
    #[props(into)] value: Prop<Option<String>>,
    #[props(into)] label: Prop<Option<String>>,
    onchange: Option<EventHandler<String>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let first = memo(move || {
        items.with(|v| v.iter().find(|i| !i.disabled).or(v.first()).map(|i| i.id.clone()).unwrap_or_default())
    });
    let inner = signal(|| value.get_untracked().unwrap_or(first.get_untracked()));
    let controlled = value.is_live() || value.with_untracked(Option::is_some);
    let active = memo(move || {
        value.get().unwrap_or_else(|| {
            let i = inner.get();
            if items.with(|v| v.iter().any(|v| v.id == i)) { i } else { first.get() }
        })
    });
    // The stop before the page's script moves it (`aio::page::ROVE`).
    let stop = memo(move || {
        let cur = active.get();
        if items.with(|v| v.iter().any(|i| i.id == cur && !i.disabled)) { cur } else { first.get() }
    });
    let rows =
        memo(move || items.with(|v| v.iter().map(|i| (i.id.clone(), i.label.clone(), i.disabled)).collect::<Vec<_>>()));
    rsx! {
        nav { class: join("aio-nav", &class.get()), "aria-label": label, ..attributes,
            ul { class: "aio-nav__list", "data-aio-roving": "",
                for (id, name, off) in rows.get() {
                    li { key: "{id}",
                        button {
                            "data-t": "{id}",
                            r#type: "button",
                            class: "aio-nav__item",
                            "aria-current": (active.get() == id).then_some("page"),
                            tabindex: if stop.get() == id { "0" } else { "-1" },
                            disabled: off,
                            onclick: {
                                let id = id.clone();
                                move |_| if !off {
                                    if !controlled {
                                        inner.set(id.clone());
                                    }
                                    if let Some(f) = onchange { f.call(id.clone()) }
                                }
                            },
                            {name}
                        }
                    }
                }
            }
        }
    }
}

/// The percentage beside a bar, clamped as the bar is; `None` when there is
/// no value to show (indeterminate, a non-finite number, a zero max).
fn progress_pct(value: Option<f64>, max: f64) -> Option<u32> {
    let v = value.filter(|v| v.is_finite())?;
    (max.is_finite() && max != 0.0).then(|| (v / max * 100.0).round().clamp(0.0, 100.0) as u32)
}

/// A native `<progress>`; no `value` (or a non-finite one, an app's 0/0) is
/// the indeterminate bar, never a blank page.
#[component]
pub fn Progress(
    value: Prop<Option<f64>>,
    #[props(default = 100.0)] max: Prop<f64>,
    #[props(into)] label: Prop<Option<String>>,
    #[props(default)] show_value: bool,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let value = memo(move || value.get().filter(|v| v.is_finite()));
    let bar = rsx! {
        progress {
            class: join("aio-progress", &class.get()),
            value: value.get().map(|v| v.to_string()),
            max: max.get(),
            "aria-label": label,
            ..attributes,
        }
    };
    if !show_value {
        return bar;
    }
    let pct = memo(move || progress_pct(value.get(), max.get()));
    rsx! {
        span { class: "aio-progress-row",
            {bar}
            if pct.with(Option::is_some) {
                span { class: "aio-progress__value", "{pct.get().unwrap_or(0)}%" }
            }
        }
    }
}

/// What a callout or toast says about itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Info,
    Success,
    Warn,
    Error,
}

impl Tone {
    pub fn key(self) -> &'static str {
        ["info", "success", "warn", "error"][self as usize]
    }
}

/// A status callout in the page. Only an error interrupts (`role="alert"`);
/// the rest are notes. The dismiss button is there only with `ondismiss`.
#[component]
pub fn Alert(
    #[props(default)] tone: Prop<Tone>,
    /// Text or any view.
    title: Option<View>,
    ondismiss: Option<EventHandler<()>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    let dismiss = ondismiss.is_some();
    rsx! {
        div {
            class: join(&format!("aio-alert aio-alert--{}", tone.get().key()), &class.get()),
            role: if tone.get() == Tone::Error { "alert" } else { "note" },
            ..attributes,
            div { class: "aio-alert__body",
                if title.is_some() {
                    strong { class: "aio-alert__title", {title.clone()} }
                }
                div { {children} }
            }
            if dismiss {
                button { r#type: "button", class: "aio-alert__x", "aria-label": "Dismiss", "data-t": "alertDismiss",
                    onclick: move |_| if let Some(f) = ondismiss { f.call(()) }, "×" }
            }
        }
    }
}

/// What the connection pill says and how: `None`, nothing. `lost`: the link
/// was down since the page opened (only then is "Connected" news). A queue
/// that nears its end (`degraded`) or is full says how many changes wait.
fn conn_note(s: aio_core::Status, lost: bool) -> Option<(String, Tone)> {
    use aio_core::Conn;
    match s.conn {
        Conn::Blocked => Some((
            format!("{} changes wait for the server, as many as can: new ones are refused until it is back", s.pending),
            Tone::Error,
        )),
        Conn::Offline if s.degraded => {
            Some((format!("Reconnecting… {} changes wait, nearly as many as can", s.pending), Tone::Warn))
        }
        Conn::Offline => Some(("Reconnecting…".into(), Tone::Warn)),
        Conn::Online | Conn::Syncing if lost => Some(("Connected".into(), Tone::Success)),
        Conn::Online | Conn::Syncing => None,
    }
}

/// The page's connection pill (aio's built-in status overlay): "Reconnecting…"
/// while the link is down, then "Connected" for two seconds. Put it once in
/// the root: `ConnectionStatus { status: use_status().get() }`.
#[component]
pub fn ConnectionStatus(
    status: Prop<aio_core::Status>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let lost = signal(|| false);
    let note = memo(move || {
        let s = status.get();
        let was = lost.get() || matches!(s.conn, aio_core::Conn::Offline | aio_core::Conn::Blocked);
        conn_note(s, was).map(|(t, tone)| (t, tone, was))
    });
    // On reconnect, keep "Connected" for two seconds (cancelled if it drops again).
    let seen = once(|| Rc::new(std::cell::Cell::new(None::<bool>)));
    let runs = signal(|| 0u64);
    effect(move || {
        let up = !matches!(status.get().conn, aio_core::Conn::Offline | aio_core::Conn::Blocked);
        let was_up = seen.replace(Some(up));
        if !up {
            lost.set(true);
            if was_up != Some(false) {
                runs.update(|n| *n += 1);
            }
        } else if was_up == Some(false) {
            runs.update(|n| *n += 1);
            let token = *runs.read_untracked();
            spawn(async move {
                super::sleep(std::time::Duration::from_secs(2)).await;
                if *runs.read_untracked() == token {
                    lost.set(false);
                }
            });
        }
    });
    // The live region stays, empty while there is no news: one that comes
    // with its text is not read out.
    rsx! {
        div {
            class: note.get().map(|n| join(&format!("aio-conn aio-conn--{}", n.1.key()), &class.get())),
            role: "status",
            "data-t": "connStatus",
            ..attributes,
            {note.get().map(|n| n.0)}
        }
    }
}

/// Where a tooltip sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    Top,
    Bottom,
    /// Beside the trigger, on the screen's left or right (in any direction of text).
    Left,
    Right,
}

impl Placement {
    fn key(self) -> &'static str {
        match self {
            Placement::Top => "top",
            Placement::Bottom => "bottom",
            Placement::Left => "left",
            Placement::Right => "right",
        }
    }
}

/// The bubble id of the [`Tooltip`] around a kit control, which the control
/// is described by (`aria-describedby`).
#[derive(Clone, PartialEq)]
pub(super) struct Tip(pub String);

/// A tooltip on hover and on keyboard focus (CSS), closed by Escape and
/// back when the pointer or focus comes again. Anchored to its trigger in
/// the window, not in the trigger's box: a scrolling or clipping box
/// around it never cuts it, and with no room on its side it flips to the
/// other one. It describes the control a
/// screen reader is on, never its wrapper: a kit control inside takes the
/// bubble's id itself; a plain element takes `bubble_id` (yours, from
/// [`use_id`]) as its `aria-describedby`.
#[component]
pub fn Tooltip(
    #[props(into)] text: Prop<String>,
    #[props(default)] placement: Prop<Placement>,
    #[props(into)] bubble_id: Option<String>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    let own = use_id("tip");
    let id = bubble_id.unwrap_or_else(|| own.clone());
    provide(|| Tip(id.clone()));
    let hidden = signal(|| false);
    rsx! {
        span {
            class: join(&format!("aio-tip aio-tip--{}", placement.get().key()), &class.get()),
            "data-hidden": hidden.get().then_some(""),
            // A shown tooltip takes Escape, as an open menu does: a dialog around it gets the next one.
            onkeydown: move |e| if e.key() == Key::Escape && !hidden.get_untracked() {
                e.stop_propagation();
                hidden.set(true);
            },
            onfocusout: move |_| hidden.set(false),
            onmouseleave: move |_| hidden.set(false),
            ..attributes,
            span { class: "aio-tip__trigger", style: "anchor-name: --{own}", {children} }
            span { class: "aio-tip__bubble", role: "tooltip", id: "{id}", style: "position-anchor: --{own}", "{text}" }
        }
    }
}

/// One action of a [`Menu`].
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: String,
    /// Text or any view.
    pub label: View,
    pub disabled: bool,
    pub danger: bool,
}

impl MenuItem {
    pub fn new<M>(id: impl Into<String>, label: impl ::air::IntoViewValue<M>) -> Self {
        Self { id: id.into(), label: label.into_view_value(), disabled: false, danger: false }
    }

    pub fn disabled(self) -> Self {
        Self { disabled: true, ..self }
    }

    pub fn danger(self) -> Self {
        Self { danger: true, ..self }
    }
}

/// The enabled item from `i` walking `dir` (wrapping); a disabled one can't take focus.
fn menu_step(items: &[MenuItem], i: isize, dir: isize) -> Option<usize> {
    let n = items.len() as isize;
    (0..n).map(|s| (i + dir * s).rem_euclid(n.max(1)) as usize).find(|&k| !items[k].disabled)
}

/// An actions menu: Enter, Space or ArrowDown open it on the first item
/// (ArrowUp on the last), arrows and Home/End move, Escape closes it and
/// puts focus back on the trigger, Tab or a click outside closes it.
#[component]
pub fn Menu(
    trigger: View,
    #[props(into)] items: Prop<Vec<MenuItem>>,
    /// The trigger's name when it isn't text.
    #[props(into)]
    label: Prop<Option<String>>,
    onselect: Option<EventHandler<String>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let id = use_id("menu");
    let open = signal(|| false);
    let want = signal(|| None::<usize>);
    let els = signal(Vec::<Option<Rc<MountedData>>>::new);
    let button = signal(|| None::<Rc<MountedData>>);
    let focus = move |el: Option<Rc<MountedData>>| {
        if let Some(el) = el {
            spawn(async move { _ = el.set_focus(true).await });
        }
    };
    let list = memo(move || items.get());
    // Focus item `i` walking `dir`, opening the menu first if need be.
    let go = callback(move |(i, dir): (isize, isize)| {
        let to = list.with_untracked(|items| menu_step(items, i, dir));
        if open.get_untracked() {
            focus(to.and_then(|k| els.read_untracked().get(k).cloned().flatten()));
        } else {
            want.set(to);
            open.set(true);
        }
    });
    let close = move |refocus: bool| {
        if open.get_untracked() {
            open.set(false);
            if refocus {
                focus(button.read_untracked().clone());
            }
        }
    };
    rsx! {
        div {
            class: join("aio-menu", &class.get()),
            onkeydown: move |e| match e.key() {
                // Only an open menu takes Escape: a dialog around it gets the next one.
                Key::Escape if open.get_untracked() => {
                    e.prevent_default();
                    e.stop_propagation();
                    close(true);
                }
                Key::Tab => close(false),
                _ => {}
            },
            ..attributes,
            button {
                r#type: "button",
                class: "aio-menu__trigger",
                "data-t": "menuTrigger",
                "aria-haspopup": "menu",
                "aria-expanded": if open.get() { "true" } else { "false" },
                "aria-controls": open.get().then(|| id.clone()),
                "aria-label": label.get(),
                onmounted: move |e| *button.write() = Some(e.data()),
                onclick: move |_| if open.get_untracked() { close(true) } else { go.call((0, 1)) },
                onkeydown: move |e| match e.key() {
                    Key::ArrowDown => {
                        e.prevent_default();
                        go.call((0, 1));
                    }
                    Key::ArrowUp => {
                        e.prevent_default();
                        go.call((list.with_untracked(Vec::len) as isize - 1, -1));
                    }
                    _ => {}
                },
                {trigger}
            }
            if open.get() {
                div { class: "aio-menu__list", role: "menu", id: "{id}", "aria-label": label.get(),
                    for (i, it) in list.get().into_iter().enumerate() {
                        button {
                            key: "{it.id}",
                            "data-t": "{it.id}",
                            r#type: "button",
                            role: "menuitem",
                            class: if it.danger { "aio-menu__item aio-menu__item--danger" } else { "aio-menu__item" },
                            tabindex: "-1",
                            disabled: it.disabled,
                            onmounted: move |e: MountedEvent| {
                                let n = list.with_untracked(Vec::len);
                                let mut v = els.write();
                                v.resize(n, None);
                                if i < n {
                                    v[i] = Some(e.data());
                                }
                                drop(v);
                                if want.get_untracked() == Some(i) {
                                    want.set(None);
                                    focus(Some(e.data()));
                                }
                            },
                            onclick: {
                                let (id, off) = (it.id.clone(), it.disabled);
                                move |_| if !off {
                                    close(true);
                                    if let Some(f) = onselect { f.call(id.clone()) }
                                }
                            },
                            onkeydown: move |e: KeyboardEvent| {
                                let n = list.with_untracked(Vec::len) as isize;
                                let (to, dir) = match e.key() {
                                    Key::ArrowDown => (i as isize + 1, 1),
                                    Key::ArrowUp => (i as isize - 1, -1),
                                    Key::Home => (0, 1),
                                    Key::End => (n - 1, -1),
                                    _ => return,
                                };
                                e.prevent_default();
                                go.call((to, dir));
                            },
                            {it.label.clone()}
                        }
                    }
                }
                // After the list, under it by z-index: a click outside lands here.
                div { class: "aio-menu__scrim", "data-t": "menuScrim", onclick: move |_| close(false) }
            }
        }
    }
}

/// One step of a [`Breadcrumb`]: a link (`href` or `onclick`), or plain text.
#[derive(Clone, PartialEq)]
pub struct Crumb {
    /// Text or any view.
    pub label: View,
    pub href: Option<String>,
    pub onclick: Option<EventHandler<()>>,
}

impl Crumb {
    pub fn new<M>(label: impl ::air::IntoViewValue<M>) -> Self {
        Self { label: label.into_view_value(), href: None, onclick: None }
    }

    pub fn href(self, href: impl Into<String>) -> Self {
        Self { href: Some(href.into()), ..self }
    }

    pub fn onclick(self, f: EventHandler<()>) -> Self {
        Self { onclick: Some(f), ..self }
    }
}

/// A breadcrumb trail; the last crumb is the page you're on
/// (`aria-current="page"`), never a link to itself.
#[component]
pub fn Breadcrumb(
    #[props(into)] items: Prop<Vec<Crumb>>,
    /// Between two crumbs: text, state or any view; unset: `/`.
    separator: Option<View>,
    #[props(default = String::from("Breadcrumb"), into)] label: Prop<String>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let all = memo(move || {
        let v = items.get();
        let last = v.len().saturating_sub(1);
        v.into_iter().enumerate().map(|(i, c)| (i, i == last, c)).collect::<Vec<_>>()
    });
    rsx! {
        nav { class: join("aio-crumbs", &class.get()), "aria-label": label, ..attributes,
            ol { class: "aio-crumbs__list",
                for (i, last, c) in all.get() {
                    li { key: "{i}", class: "aio-crumbs__item",
                        if last || (c.href.is_none() && c.onclick.is_none()) {
                            span { "aria-current": last.then_some("page"), {c.label.clone()} }
                        } else if let Some(f) = c.onclick {
                            a { href: c.href.clone(), onclick: move |_| f.call(()), {c.label.clone()} }
                        } else {
                            // No handler: the page follows the link (one that hears its click keeps it).
                            a { href: c.href.clone(), {c.label.clone()} }
                        }
                        if !last {
                            span { class: "aio-crumbs__sep", "aria-hidden": "true", {separator.clone().unwrap_or_else(|| rsx! { "/" })} }
                        }
                    }
                }
            }
        }
    }
}

/// A loading placeholder, hidden from screen readers (put `aria-busy` on
/// the region instead). `width`/`height` are CSS lengths.
#[component]
pub fn Skeleton(
    #[props(into)] width: Prop<Option<String>>,
    #[props(into)] height: Prop<Option<String>>,
    #[props(default)] circle: Prop<bool>,
    #[props(default = 1)] lines: Prop<u32>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let cls = memo(move || join(if circle.get() { "aio-skel aio-skel--circle" } else { "aio-skel" }, &class.get()));
    let style = memo(move || {
        [width.get().map(|w| format!("width:{w}")), height.get().map(|h| format!("height:{h}"))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(";")
    });
    if lines.get_untracked() <= 1 && !lines.is_live() {
        return rsx! {
            span { class: cls, "aria-hidden": "true", style, ..attributes }
        };
    }
    rsx! {
        span { class: "aio-skel-stack", "aria-hidden": "true", ..attributes,
            for i in 0..lines.get().max(1) {
                span { key: "{i}", class: cls, style }
            }
        }
    }
}

/// What an empty list shows: what happened, and what to do about it.
#[component]
pub fn EmptyState(
    /// Text or any view.
    title: View,
    /// A glyph or any view; decorative.
    icon: Option<View>,
    description: Option<View>,
    action: Option<View>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    rsx! {
        div { class: join("aio-empty", &class.get()), ..attributes,
            if icon.is_some() {
                div { class: "aio-empty__icon", "aria-hidden": "true", {icon.clone()} }
            }
            p { class: "aio-empty__title", {title} }
            if description.is_some() {
                p { class: "aio-empty__desc", {description.clone()} }
            }
            if action.is_some() {
                div { class: "aio-empty__action", {action.clone()} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_id_is_one_dom_id() {
        assert_eq!(dom_id("General settings"), "General%20settings");
        assert_ne!(dom_id("a b"), dom_id("a%20b"));
        assert_eq!(dom_id("100%"), "100%25");
        assert_ne!(dom_id("\u{2003}"), dom_id(" 03"), "a wide space is not `%20` plus `03`");
        assert_eq!(dom_id("\u{2003}"), "%e2%80%83");
    }

    #[test]
    fn the_percentage_never_contradicts_the_bar() {
        assert_eq!(progress_pct(Some(42.0), 100.0), Some(42));
        assert_eq!(progress_pct(Some(150.0), 100.0), Some(100));
        assert_eq!(progress_pct(Some(-20.0), 100.0), Some(0));
        assert_eq!(progress_pct(Some(f64::NAN), 100.0), None);
        assert_eq!(progress_pct(Some(1.0), 0.0), None);
        assert_eq!(progress_pct(None, 100.0), None);
    }

    #[test]
    fn menu_focus_skips_disabled_items() {
        let items = [MenuItem::new("a", "A"), MenuItem::new("b", "B").disabled(), MenuItem::new("c", "C")];
        assert_eq!(menu_step(&items, 1, 1), Some(2));
        assert_eq!(menu_step(&items, 1, -1), Some(0));
        assert_eq!(menu_step(&items, 3, 1), Some(0), "wraps");
    }
}
