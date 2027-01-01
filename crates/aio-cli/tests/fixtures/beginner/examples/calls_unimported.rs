//! A cell's method called from another module, its calls trait not imported.
mod stock {
    #[aio::cell]
    pub struct Stock {
        pub left: u32,
    }

    #[aio::methods]
    impl Stock {
        pub fn take(&mut self) {
            self.left = self.left.saturating_sub(1);
        }
    }
}

mod shop {
    pub fn sell(h: &aio::Handle<crate::stock::Stock>) {
        _ = h.take();
    }
}

fn main() {
    let _ = shop::sell;
}
