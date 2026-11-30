//! A cell method called on a part.
use beginner::prelude::*;
#[component]
fn App() -> View {
    let n = part(|c| &c.count);
    rsx! { button { onclick: move |_| n.add(1), "Add" } }
}
fn main() {}
