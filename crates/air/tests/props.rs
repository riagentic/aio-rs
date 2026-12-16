//! Props as the kit needs them: optional and default props, `Option`s that
//! take a value, handler props typed from a closure, attributes handed
//! through a component (`..attributes`), and props that follow state.
use air::testing::TestPage;
use air::*;
use std::cell::{Cell, RefCell};

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static BODIES: Cell<u32> = const { Cell::new(0) };
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

fn said() -> Vec<String> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

#[component]
fn Badge(
    /// Required: no default.
    text: String,
    #[props(default = 3)] size: u8,
    #[props(default, into)] class: String,
    #[props(into)] title: Option<String>,
    onpick: Option<EventHandler<String>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    rsx! {
        span {
            class: "badge {class}",
            "data-size": "{size}",
            title,
            onclick: move |_| if let Some(f) = onpick { f.call(text.clone()) },
            ..attributes,
            "{text}"
        }
    }
}

#[test]
fn left_out_props_take_their_defaults_and_options_take_a_value() {
    let p = TestPage::mount(|| {
        rsx! {
            Badge { "data-t": "a", text: "one" }
            Badge { "data-t": "b", text: "two", size: 5, class: "big", title: "Two" }
            Badge { "data-t": "c", text: "three", title: Some("Three".to_string()) }
        }
    });
    assert_eq!(p.text("a"), "one");
    assert_eq!(p.attr("a", "data-size").as_deref(), Some("3"), "`default = 3`");
    assert_eq!(p.attr("a", "class").as_deref(), Some("badge "), "`default`: empty");
    assert_eq!(p.attr("a", "title"), None, "an Option left out is None");
    assert_eq!(p.attr("b", "data-size").as_deref(), Some("5"));
    assert_eq!(p.attr("b", "class").as_deref(), Some("badge big"));
    assert_eq!(p.attr("b", "title").as_deref(), Some("Two"), "a value into an Option");
    assert_eq!(p.attr("c", "title").as_deref(), Some("Three"), "an Option as it is");
}

#[test]
fn a_closure_given_to_a_handler_prop_is_typed_by_it() {
    let mut p = TestPage::mount(|| {
        rsx! { Badge { "data-t": "a", text: "one", onpick: move |s| LOG.with(|l| l.borrow_mut().push(s)) } }
    });
    p.click("a");
    assert_eq!(said(), ["one"]);
}

#[test]
fn attributes_reach_the_element_and_win_over_its_own() {
    let mut p = TestPage::mount(|| {
        let on = signal(|| false);
        rsx! {
            Badge { "data-t": "a", id: "mine", aria_label: "Badge", "data-size": "9", text: "one",
                "aria-pressed": if on.get() { "true" } else { "false" } }
            button { "data-t": "flip", onclick: move |_| on.toggle(), "flip" }
        }
    });
    assert_eq!(p.attr("a", "id").as_deref(), Some("mine"), "a global attribute by name");
    assert_eq!(p.attr("a", "aria-label").as_deref(), Some("Badge"), "aria_label is aria-label");
    assert_eq!(p.attr("a", "data-size").as_deref(), Some("9"), "the caller's wins");
    assert_eq!(p.attr("a", "aria-pressed").as_deref(), Some("false"));
    p.click("flip");
    assert_eq!(p.attr("a", "aria-pressed").as_deref(), Some("true"), "an attribute handed in follows state");
}

#[component]
fn Forward(#[props(extends = GlobalAttributes)] attributes: Vec<Attribute>) -> View {
    rsx! { Badge { text: "fwd", ..attributes } }
}

#[test]
fn a_component_hands_its_attributes_on() {
    let p = TestPage::mount(|| rsx! { Forward { "data-t": "f", id: "x" } });
    assert_eq!((p.text("f"), p.attr("f", "id")), ("fwd".into(), Some("x".into())));
}

#[component]
fn Label(value: Prop<String>, #[props(default)] count: Prop<u32>, #[props(into)] hint: Prop<Option<String>>) -> View {
    BODIES.set(BODIES.get() + 1);
    rsx! {
        p { "data-t": "v", title: hint.get(), "{value} ({count})" }
    }
}

#[test]
fn a_prop_follows_what_it_was_given_and_the_body_runs_once() {
    BODIES.set(0);
    let mut p = TestPage::mount(|| {
        let name = signal(|| "a".to_string());
        let n = signal(|| 1u32);
        rsx! {
            Label { value: name.get(), count: n, hint: if n.get() > 1 { Some("many") } else { None } }
            button { "data-t": "name", onclick: move |_| name.set("b".into()), "name" }
            button { "data-t": "inc", onclick: move |_| n += 1, "inc" }
        }
    });
    assert_eq!((p.text("v"), p.attr("v", "title")), ("a (1)".into(), None));
    p.click("name");
    assert_eq!(p.text("v"), "b (1)", "an expression given to a Prop follows");
    p.click("inc");
    assert_eq!(p.text("v"), "b (2)", "a signal given to a Prop follows");
    assert_eq!(p.attr("v", "title").as_deref(), Some("many"), "a Prop<Option> takes a value");
    assert_eq!(BODIES.get(), 1, "no body re-ran");
}

#[test]
fn a_live_prop_or_attribute_is_worked_out_once_at_mount() {
    let mut p = TestPage::mount(|| {
        let name = signal(|| "a".to_string());
        rsx! {
            Label { value: { CALLS.set(CALLS.get() + 1); name.get() } }
            button { "data-t": "name", onclick: move |_| name.set("b".into()), "name" }
        }
    });
    assert_eq!((p.text("v"), CALLS.get()), ("a (0)".into(), 1), "a Prop: once");
    p.click("name");
    assert_eq!((p.text("v"), CALLS.get()), ("b (0)".into(), 2));
    let mut p = TestPage::mount(|| {
        let on = signal(|| false);
        rsx! {
            Badge { "data-t": "a", text: "one",
                "aria-pressed": { CALLS.set(CALLS.get() + 10); if on.get() { "true" } else { "false" } } }
            button { "data-t": "flip", onclick: move |_| on.toggle(), "flip" }
        }
    });
    assert_eq!((p.attr("a", "aria-pressed").as_deref(), CALLS.get()), (Some("false"), 12), "an attribute: once");
    p.click("flip");
    assert_eq!((p.attr("a", "aria-pressed").as_deref(), CALLS.get()), (Some("true"), 22));
}

/// A `Prop` is `Copy`, as a signal is: one prop in two `move` closures.
#[component]
fn Twice(at: &'static str, value: Prop<String>) -> View {
    let len = memo(move || value.with(String::len));
    let said = signal(String::new);
    rsx! { p { "data-t": at, onclick: move |_| said.set(value.get()), "{len} {said}" } }
}

#[test]
fn a_prop_is_copy_and_its_constant_ends_with_its_row() {
    let mut p = TestPage::mount(|| {
        let rows = signal(|| vec!["ab".to_string()]);
        let name = signal(|| "xyz".to_string());
        rsx! {
            for r in rows.get() { Twice { key: "{r}", at: "row", value: r } }
            Twice { at: "live", value: name.get() }
            button { "data-t": "clear", onclick: move |_| rows.write().clear(), "clear" }
            button { "data-t": "name", onclick: move |_| name.set("v".into()), "name" }
        }
    });
    let base = air::live();
    p.click("row");
    assert_eq!(p.text("row"), "2 ab", "a constant, read in a memo and a handler");
    p.click("name");
    p.click("live");
    assert_eq!(p.text("live"), "1 v", "a live one follows");
    p.click("clear");
    assert!(air::live().nodes < base.nodes, "the row's constant went with it");
}

#[test]
fn a_prop_given_a_constant_holds_no_state() {
    let p = TestPage::mount(|| rsx! { Label { value: "fixed", hint: "h" } });
    assert_eq!(p.text("v"), "fixed (0)");
    let before = air::live();
    drop(p);
    assert!(before.nodes > 0);
    assert_eq!(air::live(), air::Live::default(), "nothing left");
}

#[derive(Props, Clone)]
struct PanelProps {
    #[props(default = String::from("Panel"))]
    title: String,
    children: View,
}

#[allow(non_snake_case)]
fn Panel(p: PanelProps) -> View {
    let PanelProps { title, children } = p;
    rsx! { section { h2 { "data-t": "title", "{title}" } {children} } }
}

#[test]
fn a_hand_written_props_struct_gets_a_builder() {
    let p = TestPage::mount(|| rsx! { Panel { p { "data-t": "in", "inside" } } });
    assert_eq!((p.text("title"), p.text("in")), ("Panel".into(), "inside".into()));
}

#[test]
fn a_prop_without_a_closure_is_built_as_written() {
    let props = <BadgeProps as Props>::builder().text(|| "x").size(|| 7u8).build();
    assert_eq!((props.text.as_str(), props.size, props.title), ("x", 7, None));
}

#[component]
fn List<T: Clone + PartialEq + std::fmt::Display + 'static>(
    items: Prop<Vec<T>>,
    #[props(default)] lead: String,
) -> View {
    rsx! { ul { "data-t": "list", for (i, x) in items.get().into_iter().enumerate() { li { key: "{i}", "{lead}{x}" } } } }
}

#[test]
fn a_generic_component_takes_its_props_type_from_them() {
    let mut p = TestPage::mount(|| {
        let n = signal(|| vec![1u8, 2]);
        rsx! {
            List { items: n.get(), lead: "#" }
            button { "data-t": "more", onclick: move |_| n.write().push(3), "more" }
        }
    });
    assert_eq!(p.texts("list"), ["#1", "#2"]);
    p.click("more");
    assert_eq!(p.texts("list"), ["#1", "#2", "#3"]);
}

#[component]
fn Labelled(label: View, title: Option<View>, children: View) -> View {
    rsx! {
        section {
            h3 { "data-t": "label", {label} }
            if title.is_some() {
                p { "data-t": "title", {title.clone()} }
            }
            {children}
        }
    }
}

#[test]
fn a_view_prop_takes_a_view_or_text_and_text_that_reads_state_follows_it() {
    let mut p = TestPage::mount(|| {
        let n = signal(|| 1u32);
        rsx! {
            div { "data-t": "a", Labelled { label: rsx! { b { "Bold" } }, title: "Plain" } }
            div { "data-t": "b", Labelled { label: "{n} items", title: n } }
            div { "data-t": "c", Labelled { label: 7, title: None } }
            button { "data-t": "inc", onclick: move |_| n += 1, "inc" }
        }
    });
    let all = |p: &TestPage| ["a", "b", "c"].map(|t| p.text(t));
    assert_eq!(all(&p), ["BoldPlain", "1 items1", "7"], "a view, text, a number; None: no title");
    p.click("inc");
    assert_eq!(all(&p), ["BoldPlain", "2 items2", "7"], "a format string and a signal given as text follow");
}

#[component]
fn Scroll(to: Prop<Option<usize>>, #[props(default)] by: Option<u64>) -> View {
    rsx! { p { "data-t": "at", "{to:?} {by:?}" } }
}

/// `Some(500)` and `None` given to an optional prop take its type, as `500` does.
#[test]
fn an_option_written_as_a_literal_takes_the_props_type() {
    let p = TestPage::mount(|| rsx! { Scroll { to: Some(500), by: Some(7) } });
    assert_eq!(p.text("at"), "Some(500) Some(7)");
    let p = TestPage::mount(|| rsx! { Scroll { to: None, by: None } });
    assert_eq!(p.text("at"), "None None");
}

#[component]
fn Pin(g: u32, text: String) -> View {
    rsx! { svg { g { "data-t": "pin", text { x: g, "{text} {g}" } } } }
}

/// A prop may be named like an element (`g`, `text`): a prop is a name
/// before `:` or `,`, an element a name before `{`.
#[test]
fn a_prop_may_be_named_like_an_element() {
    let p = TestPage::mount(|| {
        let text = "b".to_string();
        rsx! { Pin { g: 1, text } }
    });
    assert_eq!(p.text("pin"), "b 1");
}

/// `{{` and `}}` are a brace in a prop's string too, as in a text and an
/// element's attribute, with a hole beside them or none.
#[test]
fn doubled_braces_in_a_props_string_are_one() {
    let p = TestPage::mount(|| {
        let (n, on) = (signal(|| 1), signal(|| true));
        rsx! {
            Badge { "data-t": "none", text: "fn main() {{}}" }
            Badge { "data-t": "hole", text: "{n} {{}}" }
            Badge { "data-t": "arm", text: if on.get() { "{{a}}" } else { "{n}" } }
        }
    });
    assert_eq!([p.text("none"), p.text("hole"), p.text("arm")], ["fn main() {}", "1 {}", "{a}"]);
}

/// Waits in a handler, then tells both its handlers.
#[component]
fn Saver(n: u32, gate: Signal<bool>, onsave: EventHandler<u32>, onlate: Option<EventHandler<u32>>) -> View {
    rsx! {
        button {
            "data-t": "button",
            onclick: move |_| async move {
                while !gate.get_untracked() {
                    yielded().await;
                }
                onsave.call(n);
                onlate.iter().for_each(|f| f.call(n));
            },
            "{n}"
        }
    }
}

/// Once around the tasks' queue.
async fn yielded() {
    let mut first = true;
    std::future::poll_fn(move |cx| {
        if !std::mem::take(&mut first) {
            return std::task::Poll::Ready(());
        }
        WAKERS.with(|w| w.borrow_mut().push(cx.waker().clone()));
        std::task::Poll::Pending
    })
    .await
}

thread_local!(static WAKERS: RefCell<Vec<std::task::Waker>> = const { RefCell::new(Vec::new()) });

#[test]
fn a_handler_held_across_an_await_calls_the_latest_one_its_component_was_given() {
    thread_local!(static N: Cell<Option<(Signal<u32>, Signal<bool>)>> = const { Cell::new(None) });
    fn app() -> View {
        let (n, gate) = (signal(|| 0), signal(|| false));
        N.set(Some((n, gate)));
        rsx! {
            Saver {
                n: n.get(),
                gate,
                onsave: { let given = n.get(); move |from: u32| LOG.with(|l| l.borrow_mut().push(format!("save {from} by {given}"))) },
                onlate: { let given = n.get(); move |from: u32| LOG.with(|l| l.borrow_mut().push(format!("late {from} by {given}"))) },
            }
        }
    }
    let mut p = TestPage::mount(app);
    let (n, gate) = N.get().unwrap();
    p.click("button");
    // New props more than once, while the click still waits.
    for k in 1..=3 {
        n.set(k);
        p.flush();
        assert_eq!(p.text("button"), k.to_string());
    }
    gate.set(true);
    WAKERS.with(|w| w.take()).into_iter().for_each(|w| w.wake());
    air::run_tasks();
    p.flush();
    assert_eq!(said(), ["save 0 by 3", "late 0 by 3"], "the handler's own value, the parent's latest closure");
}

#[path = "common/mod.rs"]
mod test_env;
