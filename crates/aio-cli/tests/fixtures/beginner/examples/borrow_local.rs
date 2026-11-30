//! A borrow of a local in a hole (E0597).
use beginner::prelude::*;
#[component]
fn App() -> View {
    let title = String::from("Hello");
    let t: &str = &title;
    rsx! { h1 { "{t}" } }
}
fn main() {}
