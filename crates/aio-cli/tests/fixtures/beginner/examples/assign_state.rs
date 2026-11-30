//! The state changed in place, not by a method.
use beginner::prelude::*;
#[component]
fn App() -> View {
    rsx! { button { onclick: move |_| todo().count += 1, "Add" } }
}
fn main() {}
