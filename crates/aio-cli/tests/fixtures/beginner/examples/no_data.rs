//! A type of the app's own in a cell, without #[aio::data].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub name: String,
}
#[aio::cell(id = "tags")]
pub struct Tags {
    pub tags: Vec<Tag>,
}
fn main() {}
