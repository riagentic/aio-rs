//! The app: its cell (the state, saved, and the only ways to change it)
//! and its window. `ax dev` hot-patches all of this library.
use aio::ui::prelude::*;

/// What the app keeps: each change shown at once and saved within 100 ms
/// (`coalesce`: aio's debounced writes), its history kept (`ax events`).
/// A field of a type of your own: put `#[aio::data]` on that type (it is
/// saved and sent; aio brings serde, so no dependency to add).
#[aio::cell(persist, coalesce, id = "counter")]
pub struct Counter {
    pub count: i64,
}

#[aio::methods]
impl Counter {
    /// Count `by` more (or less).
    pub fn add(&mut self, by: i64) {
        self.count += by;
    }

    pub fn reset(&mut self) {
        self.count = 0;
    }
}

aio::client!(Counter, counter);

/// The window: the count, and the buttons that change it. `part(|c| &c.count)`
/// is a handle on that field: a view reading it (`"{n}"`, `n.get()`)
/// re-renders only when the field changes (aio's signal per cell).
#[component]
pub fn App() -> View {
    use_live();
    let n = part(|c| &c.count);
    // aio's CSS as `[ui]` in aio.toml asks: the kit's theme in the app's one
    // hue (its icon's and splash's too), and the look while `theme = "full"`.
    let theme = aio::theme!();
    rsx! {
        // Light or dark as `[ui] scheme` says (the OS's, as it changes, by
        // default; `false`/`true` fix one). First aio's (what `aio::ui::btn`
        // and the kit's components are drawn with), then yours.
        style { {aio::use_css!(aio::ui::scheme(), &theme; "assets/style.css")} }
        main { class: "container",
            h1 { "data-t": "count", "{n}" }
            controls::Controls {}
        }
    }
}

/// Views in another module (a page, a panel): `client!` made `part`, `Ui`
/// (what `act!` calls through), `counter()` and the rest at the crate's
/// root, and a `prelude` with them and the view API. A module in a file of
/// its own (`mod controls;`, src/controls.rs) takes it with
/// `use crate::prelude::*;`.
mod controls {
    use super::prelude::*;

    #[component]
    pub fn Controls() -> View {
        let n = part(|c| &c.count);
        rsx! {
            button { class: aio::ui::btn("primary"), onclick: move |_| _ = act!(add(1)), "Add" }
            button { class: aio::ui::btn("ghost"), onclick: move |_| _ = act!(add(-1)), "Subtract" }
            button { class: aio::ui::btn("ghost"), disabled: n.get() == 0, onclick: move |_| _ = act!(reset()), "Reset" }
        }
    }
}

/// The app in a browser (`ax dev --web`, `ax build --web`): the same
/// window, its cell kept in the browser's storage under the app's id.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web() {
    let id = option_env!("AIORT_APP_ID").unwrap_or(env!("CARGO_PKG_NAME"));
    _ = SOURCE.set(aio::Source::Local(aio::Handle::saved(id)));
    aio::web::launch(App);
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::testing::TestUi;

    /// The cell alone, no window: its methods as the app calls them, in
    /// memory (milliseconds; a refused call is a value to assert on).
    #[test]
    fn the_count_adds_and_resets() {
        let h = aio::Handle::<Counter>::memory();
        h.add(2).unwrap();
        h.add(-1).unwrap();
        assert_eq!(h.state().count, 1);
        h.reset().unwrap();
        assert_eq!(h.state().count, 0);
    }

    /// The window, drawn in the engine the app's window runs.
    #[test]
    fn the_buttons_count_and_reset() {
        let mut ui = TestUi::new(App);
        assert_eq!(ui.text("count"), "0");
        assert!(ui.disabled("ResetButton"), "nothing to reset");
        ui.click("AddButton");
        ui.click("AddButton");
        ui.click("SubtractButton");
        assert_eq!(ui.text("count"), "1");
        ui.click("ResetButton");
        assert_eq!(ui.text("count"), "0");
    }
}
