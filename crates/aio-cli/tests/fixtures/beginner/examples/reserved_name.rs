//! A method named as a handle's own.
#[aio::cell(id = "c")]
pub struct C {
    pub n: i64,
}
#[aio::methods]
impl C {
    pub fn state(&mut self) {
        self.n = 0;
    }
}
fn main() {}
