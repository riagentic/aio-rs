//! A panic in a view's code is that view's error: the nearest
//! `ErrorBoundary` shows its fallback, with the panic's message, and the
//! rest of the page goes on. One test per place a view's code runs.
use air::testing::TestPage;
use air::*;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn boom(at: &str) {
    panic!("boom in {at}")
}

/// A counter outside the boundary, and `child` inside it.
fn page(child: View) -> View {
    let n = signal(|| 0u32);
    rsx! {
        button { "data-t": "count", onclick: move |_| n += 1, "count" }
        p { "data-t": "n", "{n}" }
        ErrorBoundary {
            fallback: |e: String| {
                let r = retry();
                rsx! { button { "data-t": "caught", onclick: move |_| r.retry(), "{e}" } }
            },
            {child}
        }
    }
}

/// The boundary shows `what`, and the page outside it still works.
fn caught(p: &mut TestPage, what: &str) {
    assert_eq!(p.text("caught"), what);
    assert!(!p.present("risky"), "the children are gone");
    p.click("count");
    assert_eq!(p.text("n"), "1", "the page outside the boundary goes on");
}

/// A view that panics `at` once `armed` is clicked.
#[component]
fn Armed(at: &'static str) -> View {
    let armed = signal(|| false);
    let text = memo(move || {
        if armed.get() && at == "a hole" {
            boom(at);
        }
        "fine".to_owned()
    });
    effect(move || {
        if armed.get() && at == "an effect" {
            boom(at);
        }
    });
    rsx! {
        button { "data-t": "arm", onclick: move |_| armed.set(true), "arm" }
        p { "data-t": "risky", {text} }
        if !(armed.get() && at == "a cleanup") {
            Leaving {}
        }
    }
}

/// Its cleanup panics whenever it ends: also when a boundary ends it for
/// another panic, which stays the one shown (the first is the cause).
#[component]
fn Leaving() -> View {
    on_cleanup(|| boom("a cleanup"));
    rsx! { span { "leaving" } }
}

#[test]
fn a_panic_in_a_views_body_shows_the_boundarys_fallback() {
    #[component]
    fn Body() -> View {
        boom("a body");
        rsx! { p { "data-t": "risky" } }
    }
    let mut p = TestPage::mount(|| page(rsx! { Body {} }));
    caught(&mut p, "boom in a body");
}

#[test]
fn a_panic_in_a_hole_as_it_is_first_drawn_shows_the_boundarys_fallback() {
    fn text() -> String {
        boom("a first draw");
        String::new()
    }
    let mut p = TestPage::mount(|| page(rsx! { p { "data-t": "risky", {text()} } }));
    caught(&mut p, "boom in a first draw");
}

#[test]
fn a_memo_that_panics_as_it_is_made_fails_its_maker_with_that_panic() {
    #[component]
    fn Maker() -> View {
        let text = memo(|| -> String { panic!("boom in a first memo") });
        rsx! { p { "data-t": "risky", {text} } }
    }
    let mut p = TestPage::mount(|| page(rsx! { Maker {} }));
    caught(&mut p, "boom in a first memo");
}

#[test]
fn a_panic_in_a_handler_shows_the_boundarys_fallback() {
    #[component]
    fn Handler() -> View {
        rsx! { button { "data-t": "risky", onclick: |_| boom("a handler"), "go" } }
    }
    let mut p = TestPage::mount(|| page(rsx! { Handler {} }));
    p.click("risky");
    caught(&mut p, "boom in a handler");
}

/// `Armed` at `at`: fine, then armed, its boundary's fallback.
fn arm(at: &'static str) {
    let mut p = TestPage::mount(move || page(rsx! { Armed { at } }));
    assert_eq!(p.text("risky"), "fine");
    p.click("arm");
    caught(&mut p, &format!("boom in {at}"));
}

#[test]
fn a_panic_in_a_hole_shows_the_boundarys_fallback() {
    arm("a hole");
}

#[test]
fn a_panic_in_an_effect_shows_the_boundarys_fallback() {
    arm("an effect");
}

#[test]
fn a_panic_in_a_cleanup_shows_the_boundarys_fallback() {
    arm("a cleanup");
}

#[test]
fn a_panic_in_a_task_ends_it_and_shows_the_boundarys_fallback() {
    #[component]
    fn Task() -> View {
        let started = live_tasks();
        rsx! { button { "data-t": "risky", onclick: move |_| _ = spawn(async { boom("a task") }), "{started}" } }
    }
    let mut p = TestPage::mount(|| page(rsx! { Task {} }));
    let live = live_tasks();
    p.click("risky");
    caught(&mut p, "boom in a task");
    assert_eq!(live_tasks(), live, "the task that panicked is gone");
}

#[test]
fn a_boundary_retries_after_a_panic() {
    thread_local!(static BROKEN: Cell<bool> = const { Cell::new(true) });
    #[component]
    fn Flaky() -> View {
        if BROKEN.get() {
            boom("a flaky body");
        }
        rsx! { p { "data-t": "ok", "ok" } }
    }
    let mut p = TestPage::mount(|| page(rsx! { Flaky {} }));
    p.click("caught");
    assert_eq!(p.text("caught"), "boom in a flaky body", "still broken: caught again");
    BROKEN.set(false);
    p.click("caught");
    assert!(p.present("ok") && !p.present("caught"), "the children are back");
}

#[test]
fn a_cleanup_that_panics_as_a_panic_drops_the_page_never_aborts() {
    let failed = catch_unwind(|| {
        let _p = TestPage::mount(|| rsx! { Leaving {} });
        panic!("the test's own panic");
    });
    let e = failed.err().and_then(|e| e.downcast::<&str>().ok()).expect("the first panic goes on");
    assert_eq!(*e, "the test's own panic");
}

#[test]
fn a_panic_no_boundary_catches_fails_the_step_and_the_page_goes_on() {
    fn app() -> View {
        let n = signal(|| 0u32);
        rsx! {
            button { "data-t": "count", onclick: move |_| n += 1, "count" }
            p { "data-t": "n", "{n}" }
            button { "data-t": "risky", onclick: |_| boom("a handler"), "go" }
        }
    }
    let mut p = TestPage::mount(app);
    let failed = catch_unwind(AssertUnwindSafe(|| p.click("risky")));
    let e = failed.err().and_then(|e| e.downcast::<String>().ok()).expect("the step fails");
    assert!(e.contains("no ErrorBoundary") && e.contains("boom in a handler"), "{e}");
    p.click("count");
    assert_eq!(p.text("n"), "1", "the page goes on");
}

#[test]
fn a_panic_in_onmounted_shows_the_boundarys_fallback() {
    #[component]
    fn Mounted() -> View {
        rsx! { p { "data-t": "risky", onmounted: |_| boom("onmounted") } }
    }
    let mut p = TestPage::mount(|| page(rsx! { Mounted {} }));
    caught(&mut p, "boom in onmounted");
}

#[test]
fn a_panic_in_onmounted_a_handler_elsewhere_caused_is_its_own_boundarys() {
    fn app() -> View {
        let shown = signal(|| false);
        let risky = page(rsx! {
            if shown.get() {
                p { "data-t": "risky", onmounted: |_| boom("onmounted") }
            }
        });
        rsx! {
            ErrorBoundary {
                fallback: |e: String| rsx! { p { "data-t": "wrong", "{e}" } },
                button { "data-t": "show", onclick: move |_| shown.set(true), "show" }
            }
            {risky}
        }
    }
    let mut p = TestPage::mount(app);
    p.click("show");
    assert!(!p.present("wrong"), "the handler's boundary is not the one that failed");
    caught(&mut p, "boom in onmounted");
}

#[test]
fn what_a_task_wrote_before_it_panicked_is_drawn() {
    fn app() -> View {
        let n = signal(|| 0u32);
        rsx! {
            p { "data-t": "n", "{n}" }
            button {
                "data-t": "risky",
                onclick: move |_| {
                    _ = spawn(async move {
                        n.set(1);
                        boom("a task");
                    })
                },
                "go"
            }
        }
    }
    let mut p = TestPage::mount(app);
    let failed = catch_unwind(AssertUnwindSafe(|| p.click("risky")));
    assert!(failed.is_err(), "no boundary: the step fails");
    assert_eq!(p.text("n"), "1");
}

/// Rows 0..n; row 3's prop panics: that row fails, not the list.
#[component]
fn Rows(n: Signal<u32>) -> View {
    fn label(i: u32) -> String {
        if i == 3 {
            boom("a row");
        }
        format!("row {i}")
    }
    #[component]
    fn Item(label: String) -> View {
        rsx! { li { "{label}" } }
    }
    rsx! {
        ul { "data-t": "rows",
            for i in 0..n.get() {
                Item { key: "{i}", label: label(i) }
            }
        }
    }
}

#[test]
fn a_lists_row_that_panicked_with_no_boundary_leaves_the_list_whole() {
    fn app() -> View {
        let n = signal(|| 2u32);
        rsx! {
            button { "data-t": "more", onclick: move |_| n += 3, "more" }
            button { "data-t": "less", onclick: move |_| n -= 3, "less" }
            Rows { n }
        }
    }
    let mut p = TestPage::mount(app);
    let failed = catch_unwind(AssertUnwindSafe(|| p.click("more")));
    assert!(failed.is_err(), "no boundary: the step fails");
    assert_eq!(p.texts("rows"), ["row 0", "row 1", "row 2", "row 4"], "the other rows are drawn");
    p.click("less");
    assert_eq!(p.texts("rows"), ["row 0", "row 1"]);
}

/// A component whose new props make its body panic keeps its last view,
/// and the next good props replace it: never two of them.
#[test]
fn a_body_that_panicked_on_new_props_leaves_no_second_view() {
    #[component]
    fn Fussy(n: u32) -> View {
        if n == 1 {
            boom("a body");
        }
        rsx! { li { "v{n}" } }
    }
    fn app() -> View {
        let n = signal(|| 0u32);
        rsx! {
            button { "data-t": "next", onclick: move |_| n += 1, "next" }
            ul { "data-t": "rows", Fussy { n: n.get() } }
        }
    }
    let mut p = TestPage::mount(app);
    assert!(catch_unwind(AssertUnwindSafe(|| p.click("next"))).is_err());
    p.click("next");
    assert_eq!(p.texts("rows"), ["v2"]);
}

#[path = "common/mod.rs"]
mod test_env;
