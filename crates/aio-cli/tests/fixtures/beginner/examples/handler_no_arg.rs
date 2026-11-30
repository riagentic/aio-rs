//! A handler without its event.
use beginner::prelude::*;
#[component]
fn App() -> View {
    rsx! { button { onclick: move || act!(add(1)), "Add" } }
}
fn main() {}
