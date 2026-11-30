//! A part compared, not its value.
use beginner::prelude::*;
#[component]
fn App() -> View {
    let n = part(|c| &c.count);
    rsx! { if n > 0 { p { "some" } } }
}
fn main() {}
