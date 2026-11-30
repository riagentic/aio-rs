//! What a newcomer writes that builds: act! straight in a handler, a
//! prop in two handlers, a &str argument.
use beginner::Hello;
use beginner::prelude::*;
#[component]
fn Row(name: String) -> View {
    rsx! {
        button { onclick: move |_| println!("{name}"), "a" }
        button { onclick: move |_| println!("{name}"), "b" }
    }
}
#[component]
fn App() -> View {
    let first = signal(|| 0);
    rsx! {
        button { onclick: move |_| act!(add(1)), "Add" }
        button { onclick: move |_| act!(rename("tea")), "Rename" }
        p { "{first}" }
        Row { name: "Ada" }
        Hello { name: "Ada" }
    }
}
fn main() {
    let _ = App;
}
