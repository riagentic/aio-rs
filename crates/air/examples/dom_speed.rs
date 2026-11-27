//! What air's own side of a change costs (its holes run, its list keyed,
//! its edits encoded; not the page's drawing): js-framework-benchmark's
//! table of 1000 rows, each operation the median of many runs, in µs:
//!
//! ```text
//! cargo run --release -p aio-rs-air --example dom_speed
//! ```
use air::{Root, Signal, View, rsx, selector};
use std::time::Instant;

#[derive(Clone, PartialEq)]
struct Row {
    id: u32,
    label: String,
}

fn rows(from: u32, n: u32) -> Vec<Row> {
    (from..from + n).map(|id| Row { id, label: format!("row {id}") }).collect()
}

fn table(list: Signal<Vec<Row>>, picked: Signal<u32>) -> View {
    let sel = selector(move || picked.get());
    rsx! {
        table { tbody {
            for r in list.get() {
                tr { key: "{r.id}", class: if sel.is(r.id) { "danger" } else { "" },
                    td { class: "id", "{r.id}" }
                    td { a { "{r.label}" } }
                    td { button { onclick: move |_| {}, "x" } }
                }
            }
        } }
    }
}

/// The median of `runs` runs of `step` on a fresh table set up by `setup`, in µs.
fn median(
    runs: usize,
    setup: impl Fn(Signal<Vec<Row>>, Signal<u32>),
    step: impl Fn(Signal<Vec<Row>>, Signal<u32>),
) -> f64 {
    let mut t: Vec<f64> = (0..runs)
        .map(|_| {
            let (list, picked) = air::detached(|| (Signal::new(vec![]), Signal::new(u32::MAX)));
            let root = Root::mount(move || table(list, picked));
            root.within(|| setup(list, picked));
            root.take_edits();
            let a = Instant::now();
            root.within(|| step(list, picked));
            std::hint::black_box(root.take_edits());
            let us = a.elapsed().as_secs_f64() * 1e6;
            drop(root);
            us
        })
        .collect();
    t.sort_by(f64::total_cmp);
    t[t.len() / 2]
}

fn main() {
    let filled = |l: Signal<Vec<Row>>, _| l.set(rows(0, 1000));
    let none = |_, _| {};
    let cases: [(&str, f64); 8] = [
        ("create 1000 rows", median(41, none, |l, _| l.set(rows(0, 1000)))),
        ("replace 1000 rows", median(41, filled, |l, _| l.set(rows(1000, 1000)))),
        (
            "update every 10th row",
            median(41, filled, |l, _| l.update(|v| v.iter_mut().step_by(10).for_each(|r| r.label += " !!!"))),
        ),
        ("select a row", median(101, filled, |_, p| p.set(500))),
        ("swap 2 rows", median(101, filled, |l, _| l.update(|v| v.swap(1, 998)))),
        ("remove a row", median(101, filled, |l, _| l.update(|v| _ = v.remove(500)))),
        ("append 1000 rows", median(41, filled, |l, _| l.update(|v| v.extend(rows(1000, 1000))))),
        ("clear 1000 rows", median(41, filled, |l, _| l.set(vec![]))),
    ];
    for (name, us) in cases {
        println!("{name:>22}: {us:>8.1} µs");
    }
}
