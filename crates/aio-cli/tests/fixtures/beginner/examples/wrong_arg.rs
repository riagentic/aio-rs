//! A method called with the wrong type.
use beginner::prelude::*;
#[component]
fn App() -> View {
    rsx! { button { onclick: move |_| act!(add("1")), "Add" } }
}
fn main() {}
