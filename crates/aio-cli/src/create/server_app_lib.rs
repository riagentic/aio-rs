//! The app: a server with its own page (aio's server-app). Its cell is
//! served where `aio.toml` `[server] listen` says; its page, this library
//! built for the browser, is in its binary (`ax build`) and links each
//! browser to the server's cell. One binary, installed as a service.
use aio::ui::prelude::*;

/// What the server keeps: saved on every change, its history kept, and
/// shared with each page. Each `#[client]` method is what a page may call.
#[aio::cell(persist, shared, id = "counter")]
pub struct Counter {
    pub count: i64,
}

#[aio::methods]
impl Counter {
    /// Count `by` more (or less).
    #[client]
    pub fn add(&mut self, by: i64) {
        self.count += by;
    }

    #[client]
    pub fn reset(&mut self) {
        self.count = 0;
    }
}

aio::client!(Counter, counter);

/// The page: the count, and the buttons that change it on the server; every
/// open page shows each change.
#[component]
pub fn App() -> View {
    use_live();
    let n = part(|c| &c.count);
    rsx! {
        style { {aio::use_css!("assets/style.css")} }
        main { class: "container", style: "max-width:40rem",
            h1 { "data-t": "count", "{n}" }
            div { style: "display:flex; gap:.5rem",
                button { class: aio::ui::btn("primary"), onclick: move |_| act!(add(1)), "Add" }
                button { class: aio::ui::btn("ghost"), onclick: move |_| act!(add(-1)), "Subtract" }
                button { class: aio::ui::btn("ghost"), disabled: n.get() == 0, onclick: move |_| act!(reset()), "Reset" }
            }
        }
    }
}

/// The page in a browser: a synced copy of the server's cell (over the
/// `/ws` of the server that served it), kept in the browser's storage so
/// it opens offline and sends what was done meanwhile once linked again.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web() {
    let id = option_env!("AIORT_APP_ID").unwrap_or(env!("CARGO_PKG_NAME"));
    wasm_bindgen_futures::spawn_local(async move {
        match aio::sync::Remote::<Counter>::open(id).await {
            Ok(r) => {
                _ = SOURCE.set(aio::Source::Remote(r));
                aio::web::launch(App);
            }
            Err(e) => aio::error!(cat: "web", "the server's counter didn't open: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::testing::TestUi;

    #[test]
    fn the_buttons_count_and_reset() {
        let mut ui = TestUi::new(App);
        ui.click("AddButton");
        ui.click("AddButton");
        ui.click("SubtractButton");
        assert_eq!(ui.text("count"), "1");
        ui.click("ResetButton");
        assert_eq!(ui.text("count"), "0");
    }
}
