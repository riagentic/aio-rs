//! A Result dropped by a handler.
use beginner::prelude::*;
#[component]
fn App() -> View {
    rsx! { button { onclick: move |_| todo().add(1), "Add" } }
}
fn main() {}
