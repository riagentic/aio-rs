//! A method returning a plain value.
#[aio::cell(id = "c")]
pub struct C {
    pub n: i64,
}
#[aio::methods]
impl C {
    pub fn next(&mut self) -> i64 {
        self.n += 1;
        self.n
    }
}
fn main() {}
