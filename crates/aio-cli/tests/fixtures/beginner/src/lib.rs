//! The app a newcomer's mistakes are made in (`examples/`): one cell, its
//! client. `ax`'s test builds each example and checks what it is told.
use aio::ui::prelude::*;

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub id: aio::Uuid,
    pub title: String,
}

#[aio::cell(id = "todo")]
pub struct Todo {
    pub tasks: Vec<Task>,
    pub count: i64,
}

#[aio::methods]
impl Todo {
    pub fn add(&mut self, by: i64) {
        self.count += by;
    }

    pub fn start(&mut self, at: i64) {
        self.count = at;
    }

    pub fn rename(&mut self, title: &str) {
        self.tasks.iter_mut().for_each(|t| t.title = title.into());
    }
}

aio::client!(Todo, todo);

#[component]
pub fn Hello(name: String) -> View {
    rsx! { p { "{name}" } }
}

/// A type of the app's own named as aio's handle is: its errors get no aio hint.
pub struct Part<T>(pub T);
