//! A fn of the app's own that isn't there: no aio hint.
use beginner::prelude::*;
#[component]
fn App() -> View {
    rsx! { button { onclick: move |_| refresh(), "Refresh" } }
}
fn main() {}
