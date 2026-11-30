//! A list without keys.
use beginner::prelude::*;
#[component]
fn App() -> View {
    let tasks = part(|c| &c.tasks);
    rsx! { ul { for t in tasks.get() { li { "{t.title}" } } } }
}
fn main() {}
