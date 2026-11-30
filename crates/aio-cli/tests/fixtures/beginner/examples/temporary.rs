//! A borrow of a temporary in a hole (E0716).
use beginner::prelude::*;
#[component]
fn App() -> View {
    let n = part(|c| &c.count);
    let label = format!("{} items", n.get()).as_str();
    rsx! { p { "{label}" } }
}
fn main() {}
