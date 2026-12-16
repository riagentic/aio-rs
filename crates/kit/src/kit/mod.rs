//! The UI kit (aio's `aio/ui`): the controls every app otherwise rewrites, as
//! air components over real elements (feature `kit`), styled by one stylesheet ([`CSS`])
//! and themed by `--aio-*` tokens ([`theme_css`]). Keyboard first: each
//! control does its WAI-ARIA keyboard pattern. Every component takes `class`
//! (appended to its own) and any other attribute (`"data-t"`, `id`, `aria-*`),
//! which wins over the kit's own. The parts a person uses inside a control
//! carry handles of their own: a tab's, nav item's or menu item's id, `menuTrigger`,
//! `menuScrim`, `modalBackdrop`, `confirmOk`, `confirmCancel`, `toastDismiss`,
//! `alertDismiss`, `pagePrev`, `pageNext`, `page{n}`, `zoomIn`, `zoomOut`,
//! `zoomFit`, `zoomStage`, and the sign-in form's `signin…` parts.
//!
//! On air a component's body runs once: a prop that may change is a
//! [`Prop`](aio_core::ui::prelude::Prop) (`value: name.get()` follows `name`),
//! and the parts of a control that show it are its holes.

mod back;
mod browser;
#[cfg(feature = "draw")]
mod canvas;
mod change;
mod chart;
mod code;
#[cfg(not(target_arch = "wasm32"))]
mod connect;
mod controls;
mod defer;
mod form;
mod forms;
#[cfg(feature = "draw")]
mod heatmap;
mod held;
mod island;
mod json_schema;
mod keys;
mod layout;
pub mod markdown;
mod modal;
mod motion;
mod portal;
mod qr;
#[doc(hidden)]
pub mod redux {
    pub use aio_core::__kit_redux::*;
}
mod schema;
#[cfg(any(server, target_arch = "wasm32"))]
mod signin;
pub mod theme;
mod transition;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod travel;
mod vlist;
mod window;
mod zoom;

#[cfg(not(target_arch = "wasm32"))]
pub use aio_core::__kit_js::{JsCell, use_js_client};
pub use back::use_back_button;
pub use browser::{Browser, Go, Guest, GuestEvent, GuestInput, HostKey, WEBVIEW_METHODS, go, run_js, webview};
#[cfg(feature = "draw")]
pub use canvas::{Canvas, CanvasPointer, Draw, Pixels, PointerKind};
pub use change::{use_on_change, use_on_change_now};
pub use chart::{Axis, Chart, ChartHover, Mark, RefLine, Scale, Series};
pub use code::{CodeArea, CodeAreaProps};
#[cfg(not(target_arch = "wasm32"))]
pub use connect::{ConnectPage, use_connect_page};
pub use controls::*;
pub use defer::{Defer, Load, Trigger, lazy_view, load};
pub use form::*;
pub use forms::{Bind, FieldArray, FieldOf, Form, Problems, move_item, use_async_rule, use_field_array, use_form};
#[cfg(feature = "draw")]
pub use heatmap::{Heatmap, Palette};
pub use held::use_held;
pub use island::{Island, IslandPort, WebIsland, use_island_port};
pub use json_schema::Said;
pub use keys::{
    Chord, ChordSpec, GlobalKeys, Hit, MOVE_MS, field_key, keycap_match, normalize_key, use_global_key,
    use_global_keys, use_key_claim,
};
pub use layout::*;
pub use markdown::Markdown;
pub use modal::*;
pub use motion::{FRAME, Spring, SpringValue, spring_step, use_frame, use_interval, use_spring};
#[doc(hidden)]
pub mod ucd {
    pub use aio_schema::ucd::*;
}
pub(crate) mod pattern {
    pub use aio_schema::{Pattern, Unicode};
}
pub use aio_schema::Unicode;
pub use portal::{Portal, PortalHost};
pub use qr::{QrScanner, QrState, decode_qr};
pub use redux::{ReduxDevTools, redux_devtools};
pub use schema::{Parse, Rule, Schema, optional, rule, text, use_form_schema};
#[cfg(any(server, target_arch = "wasm32"))]
pub use signin::SignIn;
pub use transition::{Motion, Timing, Transition, TransitionGroup, merge_rows, moved};
#[cfg(not(target_arch = "wasm32"))]
pub use travel::{DevTimeTravel, TimeTravelPanel};
pub use vlist::{VirtualList, window};
pub use window::{WindowEvent, use_window_event, use_window_listener};
pub use zoom::{ZoomPan, ZoomView, fit_view, zoom_at};

/// The focus to an element as it is drawn, unless it is inside it already
/// (an `autofocus` field; the one typed in, when a hot reload draws it again).
const FOCUS_IN: &str = "if (!el.contains(document.activeElement)) el.focus()";

/// The kit's stylesheet: every component's classes (`.aio-*`), and nothing
/// else: a plain element keeps its browser look. Hue-free: the colours are
/// tokens. The look of plain elements is [`theme::LOOK`].
pub const CSS: &str = include_str!("../../assets/kit.css");

/// The default theme for an app: its tokens (hue from its id, see
/// [`theme::hue`]) and the kit's components. It styles only the kit's
/// classes: a page of plain HTML looks as the browser and the app's own CSS
/// draw it, unless the page takes [`theme::LOOK`] too. Pass it to
/// [`aio_core::ui::page_css`] first. In the browser the kit's part comes
/// without comments or needless spaces (the same rules, smaller).
pub fn theme_css(hue: u16) -> String {
    theme::tokens_css(hue, false) + "\n" + kit_css()
}

/// [`CSS`] as the page takes it (shrunk in the browser).
fn kit_css() -> &'static str {
    #[cfg(target_arch = "wasm32")]
    return aio_core::shrunk!(css, CSS);
    #[cfg(not(target_arch = "wasm32"))]
    CSS
}

/// The kit's stylesheet as an element, once near the app's root (aio's
/// `<UiStyles/>`): the theme's tokens in hue `hue` (`aio::hue!()`: the
/// app's) and every control's rules, light or dark as
/// `scheme` says (unset: the app's `[ui] scheme`). The same sheet as
/// `style { {page_css(&[&theme_css(hue)], scheme)} }`, which an app adding
/// sheets of its own writes instead.
#[::air::component]
pub fn UiStyles(hue: u16, scheme: Option<aio_core::ui::Scheme>) -> aio_core::ui::prelude::View {
    let css = aio_core::ui::page_css(&[&theme_css(hue)], scheme.unwrap_or_else(aio_core::ui::scheme));
    ::air::rsx! { style { "data-aio-ui": "", {css} } }
}

pub(crate) use aio_core::ui::clock::{Instant, sleep};

/// A checkbox's state and handler: a bound one's from its form's field
/// (an edit writes and touches it), else the props as given.
fn bound_check(
    bind: Option<Bind>,
    checked: aio_core::ui::prelude::Prop<bool>,
    onchange: Option<aio_core::ui::prelude::EventHandler<bool>>,
) -> (aio_core::ui::prelude::Prop<bool>, Option<aio_core::ui::prelude::EventHandler<bool>>) {
    use aio_core::ui::prelude::*;
    let Some(b) = bind else { return (checked, onchange) };
    let shown = b.clone();
    let on = EventHandler::new(move |v: bool| {
        b.input(v.to_string());
        b.blur();
        if let Some(f) = onchange {
            f.call(v)
        }
    });
    (Prop::from(memo(move || shown.value() == "true")), Some(on))
}

/// The kit's class, then the caller's.
fn join(base: &str, extra: &str) -> String {
    #[cfg(feature = "dev")]
    note_unstyled(base);
    if extra.is_empty() { base.into() } else { format!("{base} {extra}") }
}

/// Why kit class `cls` shows as bare HTML on a page styled by `page`, if it
/// does: the kit's sheet styles `cls` and nothing on the page names it (the
/// kit's sheet, an adopted copy and the app's own rule all do; aio
/// `_kitStyled`).
pub fn unstyled(page: &str, cls: &str) -> Option<String> {
    let sel = format!(".{cls}");
    (CSS.contains(&sel) && !page.contains(&sel)).then(|| {
        format!(
            "a kit control (class \"{cls}\") rendered, but nothing on the page styles the kit: it shows as bare \
             HTML. Pass aio::kit::theme_css(..) (or the app's adopted aio-theme.css) to aio::ui::page_css. \
             Styling the kit in the app's own CSS? Any rule naming {sel} counts."
        )
    })
}

/// Say [`unstyled`] once per run, in debug builds, at the first control the
/// kit's sheet styles (aio's `_noteKitRender`).
#[cfg(feature = "dev")]
fn note_unstyled(base: &str) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static CHECKED: AtomicBool = AtomicBool::new(false);
    let cls = base.split(' ').next().unwrap_or(base);
    if CHECKED.load(Ordering::Relaxed) || !CSS.contains(&format!(".{cls}")) {
        return;
    }
    CHECKED.store(true, Ordering::Relaxed);
    if let Some(why) = unstyled(&aio_core::ui::page_sheet(), cls) {
        aio_core::warn!(cat: "ui", "{why}");
    }
}

/// Who a window's views are signed in as (`set_user`), per app instance.
#[cfg(not(target_arch = "wasm32"))]
static USER: aio_core::ui::Global<Option<(String, String)>> = aio_core::ui::Global::new(|| None);

/// Who this view is signed in as (aio's `useUser`), as `(id, role)`: its
/// `get()` is `None` while it is asked, then `Some(None)` signed out (or
/// no accounts). A hook; read it in a hole. In a page the page's server is
/// asked; in a desktop or Android window it is the session a `SignIn` of
/// this app signed in, until [`set_user`] says otherwise.
pub fn use_user() -> aio_core::ui::Resource<Option<(String, String)>> {
    #[cfg(target_arch = "wasm32")]
    return aio_core::ui::resource(|| async { aio_core::web::client().me(None).await.ok().and_then(|m| m.user) });
    #[cfg(not(target_arch = "wasm32"))]
    aio_core::ui::resource(|| {
        let user = USER.get();
        async move { user }
    })
}

/// The user a window's views are signed in as (`None`: signed out), for
/// [`use_user`]: `SignIn` sets it; a sign-out (after
/// `Client::logout`) or the app's own sign-in sets it here. On the views'
/// thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_user(user: Option<(String, String)>) {
    USER.signal().set(user);
}

/// A stable id per component instance (for `aria-controls`, `for` and
/// `name` pairs): made once.
pub fn use_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    aio_core::ui::once(|| format!("aio-{prefix}-{}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// A part of a context (aio's `useContextSelector`): the provider gives a
/// `Signal<T>` (`provide(|| Signal::new(t))`), and what reads the memo
/// follows only `f`'s answer, not every change to `T`.
/// With no provider above, `f` reads `T::default()` (aio's context default).
pub fn use_context_select<T: Default + 'static, R: PartialEq + 'static>(
    f: impl Fn(&T) -> R + 'static,
) -> aio_core::ui::Memo<R> {
    use aio_core::ui::prelude::*;
    let ctx = once(try_context::<Signal<T>>);
    memo(move || match ctx {
        Some(s) => f(&s.read()),
        None => f(&T::default()),
    })
}
