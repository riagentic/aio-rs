//! A part iterated, not its value.
use beginner::prelude::*;
#[component]
fn App() -> View {
    let tasks = part(|c| &c.tasks);
    rsx! { ul { for t in tasks { li { key: "{t.id}", "{t.title}" } } } }
}
fn main() {}
