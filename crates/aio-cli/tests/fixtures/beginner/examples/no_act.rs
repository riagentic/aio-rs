//! A cell method called as a plain function.
use beginner::prelude::*;
#[component]
fn App() -> View {
    rsx! { button { onclick: move |_| add(1), "Add" } }
}
fn main() {}
