//! A part of a field the state hasn't.
use beginner::prelude::*;
#[component]
fn App() -> View {
    let n = part(|c| &c.cnt);
    rsx! { p { "{n}" } }
}
fn main() {}
