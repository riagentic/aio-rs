//! A signal assigned, not set.
use beginner::prelude::*;
#[component]
fn App() -> View {
    let name = signal(String::new);
    rsx! { input { oninput: move |e| name = e.value() } p { "{name}" } }
}
fn main() {}
