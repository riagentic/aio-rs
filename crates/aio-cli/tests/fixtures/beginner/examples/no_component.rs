//! A component without #[component].
use beginner::prelude::*;
#[allow(non_snake_case)]
fn Greet(name: String) -> View {
    rsx! { p { "{name}" } }
}
#[component]
fn App() -> View {
    rsx! { Greet { name: "Ada" } }
}
fn main() {}
