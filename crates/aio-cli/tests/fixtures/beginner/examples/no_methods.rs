//! A cell's impl without #[aio::methods].
#[aio::cell(id = "c")]
pub struct C {
    pub n: i64,
}
impl C {
    pub fn bump(&mut self) {
        self.n += 1;
    }
}
fn main() {
    let h = aio::Handle::<C>::memory();
    let _ = h.bump();
}
