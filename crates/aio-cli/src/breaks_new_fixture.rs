//! An app's code written for aio-rs 0.5 (`breaks_old_fixture.rs`), and as
//! `breaks::tests` rewrites it (`breaks_new_fixture.rs`): that one
//! compiles against this aio-rs, as a test module of ax.
use aio::kit::*;
use aio::compat::js::number as js_number;
use aio::ui::prelude::*;

pub fn number(x: f64) -> String {
    js_number(x)
}

pub fn spelled_out(x: f64) -> String {
    aio::compat::js::number(x)
}

#[component]
pub fn Panel() -> View {
    let theme = theme_css(200) + aio::kit::theme::LOOK;
    let wide = (aio::kit::theme_css(90) + aio::kit::theme::LOOK).len();
    rsx! {
        style { {theme} }
        p { "{wide}" }
        Chart { label: "Load", series: vec![Series::line("load", vec![(0.0, 1.0)])] }
        button { onclick: move |_| { toast_view(rsx! { "hi" }, Tone::Info, None); }, "Hi" }
    }
}

pub fn note(n: u8) {
    match n {
        0 => { toast_view(rsx! { "zero" }, Tone::Info, None); },
        _ => {
            let _ = n;
            toast_view(rsx! { "more" }, Tone::Info, None);
        }
    }
}
