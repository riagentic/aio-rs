//! A method named as a handle's own, called as if it were the cell's.
fn main() {
    let h = aio::Handle::<beginner::Todo>::memory();
    h.start(1);
}
