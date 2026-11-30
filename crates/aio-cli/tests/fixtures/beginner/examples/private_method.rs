//! A method without pub, called on a handle.
#[aio::cell(id = "c")]
pub struct C {
    pub n: i64,
}
#[aio::methods]
impl C {
    fn bump(&mut self) {
        self.n += 1;
    }
}
fn main() {
    let h = aio::Handle::<C>::memory();
    let _ = h.bump();
}
