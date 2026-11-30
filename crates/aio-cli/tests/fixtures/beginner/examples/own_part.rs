//! The app's own `Part`, misused: no aio hint.
use beginner::Part;
fn main() {
    let p = Part(1);
    let _ = p.get();
    let _: i32 = Part(2);
}
