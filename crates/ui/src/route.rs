//! Route navigation helpers and the view glue (`router!`, `routes!`):
//! re-exported from aio-rs-core's pure route module plus the view pieces.

pub use aio_core::route::*;

/// The page's base path, from its `<base href>` (an app served under
/// `/app/`), without the trailing `/`; empty at the site's root.
#[cfg(target_arch = "wasm32")]
fn page_base() -> String {
    let base = web_sys::window().and_then(|w| w.document()).and_then(|d| d.base_uri().ok().flatten());
    let path = base.as_deref().and_then(|u| Some(u.split_once("://")?.1.split_once('/')?.1)).unwrap_or("");
    base_of(path)
}

/// Where the app starts: a server's first paint where it was asked
/// ([`StartAt`]); in a browser the page's address (a reload or a shared
/// link lands where it was; the server answers every route with the app),
/// elsewhere the launch's `--route` ([`start`]).
pub fn start_place() -> String {
    #[cfg(feature = "kit")]
    if let Some(StartAt(at)) = crate::ui::try_context::<StartAt>() {
        return at;
    }
    #[cfg(feature = "kit")]
    {
        let at = crate::ui::window::route();
        if !at.is_empty() {
            return at;
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(l) = web_sys::window().map(|w| w.location()) {
        return unbased(&page_base(), &[l.pathname(), l.search(), l.hash()].map(Result::unwrap_or_default).concat());
    }
    start(std::env::args())
}

/// In a browser, the address bar shows `here` (a new entry, or `replace`
/// the current one; none when it already shows it), so the browser's Back
/// and a reload follow the app. Nothing elsewhere: the desktop's and
/// Android's pages have no address bar.
pub fn mirror(here: &Loc, replace: bool) {
    #[cfg(target_arch = "wasm32")]
    if let Some(w) = web_sys::window() {
        let (url, h) = (format!("{}{here}", page_base()), w.history());
        let shown = w.location().href().ok().and_then(|u| Some(u.split_once("://")?.1.split_once('/')?.1.to_string()));
        let Ok(h) = h else { return };
        let _ = if replace || shown.is_some_and(|s| format!("/{s}") == url) {
            h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url))
        } else {
            h.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url))
        };
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (here, replace);
}

/// History one step back, if it can: in a browser through the page's own
/// history (its `popstate` moves `h`, so the browser's Forward still
/// leads where the app was), elsewhere `h.go(-1)`.
pub fn step_back(h: &mut History) -> bool {
    #[cfg(target_arch = "wasm32")]
    if let Some(Ok(page)) = web_sys::window().map(|w| w.history()) {
        return h.can_go(-1) && page.back().is_ok();
    }
    h.go(-1)
}

/// The places the browser's own Back and Forward lead to (`popstate`):
/// none but in a browser.
pub fn pops() -> tokio::sync::mpsc::UnboundedReceiver<String> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    #[cfg(target_arch = "wasm32")]
    if let Some(w) = web_sys::window() {
        use wasm_bindgen::JsCast;
        let on = wasm_bindgen::closure::Closure::<dyn Fn()>::new(move || _ = tx.send(start_place()));
        _ = w.add_event_listener_with_callback("popstate", on.as_ref().unchecked_ref());
        // The page's for its life (one router per page).
        on.forget();
    }
    #[cfg(not(target_arch = "wasm32"))]
    drop(tx);
    rx
}

/// How many places Back can go through (Chromium keeps 50 too).
pub const HISTORY_MAX: usize = 50;

/// The app's history: where it is, where Back and Forward lead. One per
/// window, owned by the app (the page's `location` is never a route).
#[derive(Clone, Debug, PartialEq)]
pub struct History {
    entries: Vec<Loc>,
    at: usize,
}

impl History {
    /// Starting at `start` (a deep link, the last place); the root if it
    /// leaves the app.
    pub fn new(start: &str) -> Self {
        Self { entries: vec![Loc::parse(start).unwrap_or_else(|| Loc::parse("/").expect("root"))], at: 0 }
    }

    pub fn here(&self) -> &Loc {
        &self.entries[self.at]
    }

    /// Go to `to` (resolved from here), dropping what Forward led to. Going
    /// where the app already is replaces that entry, as a browser does (a
    /// nav bar's own item clicked twice adds no Back step). False if `to`
    /// leaves the app: nothing changes.
    pub fn push(&mut self, to: &str) -> bool {
        let Some(loc) = resolve(to, self.here()) else { return false };
        if loc != *self.here() {
            self.entries.truncate(self.at + 1);
            self.entries.push(loc);
            let over = self.entries.len().saturating_sub(HISTORY_MAX);
            self.entries.drain(..over);
            self.at = self.entries.len() - 1;
        }
        true
    }

    /// Go to `to` in place of here (a redirect: no Back step).
    pub fn replace(&mut self, to: &str) -> bool {
        let Some(loc) = resolve(to, self.here()) else { return false };
        self.entries[self.at] = loc;
        true
    }

    /// `delta` steps back (negative) or forward; false, with nothing
    /// changed, past either end.
    pub fn go(&mut self, delta: isize) -> bool {
        match self.at.checked_add_signed(delta).filter(|&i| i < self.entries.len()) {
            Some(i) => {
                self.at = i;
                true
            }
            None => false,
        }
    }

    /// The page's own history moved to `place` (the browser's Back or
    /// Forward, a `popstate`): the step it took when it is the place one
    /// step back or on, else `place` in place of here. False if it leaves
    /// the app or is where the app already is: nothing changes.
    pub fn sync(&mut self, place: &str) -> bool {
        let Some(loc) = Loc::parse(place) else { return false };
        if loc == *self.here() {
            return false;
        }
        match [-1, 1]
            .into_iter()
            .find(|&d| self.at.checked_add_signed(d).and_then(|i| self.entries.get(i)) == Some(&loc))
        {
            Some(d) => self.go(d),
            None => {
                self.entries[self.at] = loc;
                true
            }
        }
    }

    pub fn can_go(&self, delta: isize) -> bool {
        self.at.checked_add_signed(delta).is_some_and(|i| i < self.entries.len())
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

type Handler = std::rc::Rc<std::cell::RefCell<dyn FnMut() -> bool>>;

/// `router!`'s mark that the host's Back is wired (once per app instance).
#[doc(hidden)]
#[derive(Clone)]
pub struct HostBack;

/// The Back handlers of a window, newest last (aio's `onBackButton`).
#[derive(Clone, Default)]
pub struct Backs {
    next: u64,
    list: Vec<(u64, Handler)>,
}

impl Backs {
    /// Handle Back (Android's button, a mouse's back key): `f` returns true
    /// when it took it (closed a dialog, went up a screen), false to let the
    /// next one try. The newest runs first, so a dialog over a screen gets
    /// Back before the screen does. The id removes exactly this one.
    pub fn add(&mut self, f: impl FnMut() -> bool + 'static) -> u64 {
        self.next += 1;
        self.list.push((self.next, std::rc::Rc::new(std::cell::RefCell::new(f))));
        self.next
    }

    pub fn remove(&mut self, id: u64) {
        self.list.retain(|(k, _)| *k != id);
    }

    /// Back was pressed: the handlers, newest first, until one takes it.
    /// True if one did; false lets the caller do its default (history, then
    /// leave). A handler that panics is loud and counts as taken: a broken
    /// handler must not also close the app.
    pub fn press(&self) -> bool {
        self.list.iter().rev().any(|(_, f)| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f.borrow_mut()())).unwrap_or_else(|_| {
                eprintln!("WARN  [aio] a Back handler panicked; Back is taken as handled");
                true
            })
        })
    }
}

/// Typed routes: an enum whose variants are the app's pages, each with its
/// pattern; fields are the pattern's params, parsed (`FromStr`) and written
/// back (`Display`).
///
/// ```ignore
/// aio::routes! {
///     pub enum Page {
///         Home = "/",
///         User { id: u32 } = "/users/:id",
///         File { path: String } = "/files/*path",
///     }
/// }
/// assert_eq!(Page::parse("/users/7"), Some(Page::User { id: 7 }));
/// assert_eq!(Page::User { id: 7 }.href(), "/users/7");
/// ```
///
/// A page may name its title, formatted with its fields (`head()`):
/// `User { id: u32 } = "/users/:id" => "User {id}"`.
///
/// `parse` takes the first variant, in written order, whose pattern matches
/// and whose params parse (one page shows, where aio rendered every
/// matching `<Route>`).
///
/// The fields must be the pattern's params, by name: a typo fails the build.
///
/// ```compile_fail
/// aio::routes! {
///     enum Page {
///         User { idd: u32 } = "/users/:id",
///     }
/// }
/// ```
#[macro_export]
macro_rules! routes {
    ($(#[$m:meta])* $vis:vis enum $name:ident {
        $($(#[$vm:meta])* $v:ident $({ $($f:ident : $t:ty),* $(,)? })? = $pat:literal $(=> $title:literal)?),* $(,)?
    }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        $vis enum $name { $($(#[$vm])* $v $({ $($f: $t),* })?),* }

        // A field that is not a param of its pattern, or a param with no
        // field, fails the build (aio typed `useRoute`'s param names).
        const _: () = {$(
            assert!(
                $crate::route::fields_are_params($pat, &[$($(stringify!($f)),*)?]),
                concat!("routes!: the fields of ", stringify!($v), " must be the params of \"", $pat, "\"")
            );
        )*};

        impl $name {
            /// The page at `path` (a query or fragment is ignored), if any.
            pub fn parse(path: &str) -> Option<Self> {
                $(
                    if let Some(_p) = $crate::route::match_path($pat, path, true) {
                        #[allow(clippy::redundant_closure_call)]
                        let page = (|| Some($name::$v $({ $($f: $crate::route::param(&_p, stringify!($f))?),* })?))();
                        if page.is_some() {
                            return page;
                        }
                    }
                )*
                None
            }

            /// The path a link to this page uses.
            pub fn href(&self) -> String {
                match self {
                    $($name::$v $({ $($f),* })? => {
                        $crate::route::fill($pat, &[$($((stringify!($f), $f.to_string())),*)?])
                    })*
                }
            }

            /// What this page puts in `<head>` (for `aio_shell::page::use_head`):
            /// the title its `=> "…"` formats with its fields, if it has one.
            pub fn head(&self) -> $crate::__core::head::Head {
                match self {
                    $(#[allow(unused_variables)] $name::$v $({ $($f),* })? => $crate::__core::head::Head {
                        title: [$(format!($title))?].into_iter().next(),
                        ..Default::default()
                    },)*
                }
            }
        }
    };
}

/// The router for the views: `router!()` makes `NAV` (the window's
/// [`History`], from the launch's `--route` ([`start`]) or, in a browser,
/// the page's address ([`start_place`]), else `/`),
/// `here()` (the current place; reading it subscribes the view), `go(to)`,
/// `redirect(to)` (no Back step), `back()` (the [`Backs`] handlers, then
/// history), `use_back(f)` (a handler for the component's life), `Link`,
/// and for a tree of routes (aio's `<Route>`, `<Outlet>`) `Route`, `Outlet`,
/// `params()` and `Redirect`.
/// Global like `client!`'s: one per app instance (so per test).
#[macro_export]
macro_rules! router {
    () => {
        pub static NAV: $crate::ui::Global<$crate::route::History> = $crate::ui::Global::named(
            || $crate::route::History::new(&$crate::route::start_place()),
            concat!(module_path!(), "::NAV"),
        );

        /// The window's Back handlers (`use_back`).
        pub static BACKS: $crate::ui::Global<$crate::route::Backs> =
            $crate::ui::Global::named(Default::default, concat!(module_path!(), "::BACKS"));

        /// Where the app is. The first read also wires the host's Back
        /// (Android's button, a mouse's back key) to [`back`], and the links
        /// the app is opened with (`aio::ui::links`) to [`go`].
        pub fn here() -> $crate::route::Loc {
            if $crate::ui::try_context::<$crate::route::HostBack>().is_none() {
                $crate::ui::provide_root($crate::route::HostBack);
                $crate::ui::spawn_forever(async {
                    let mut asks = $crate::ui::back_presses();
                    while let Some(ask) = asks.recv().await {
                        _ = ask.send(back());
                    }
                });
                // A link the app is opened with (`[app] schemes`): it goes there.
                $crate::ui::spawn_forever(async {
                    let mut links = $crate::ui::links();
                    while let Some(url) = links.recv().await {
                        go(&$crate::route::of_link(&url));
                    }
                });
                // The browser's Back and Forward (a web build): history follows.
                $crate::ui::spawn_forever(async {
                    let mut pops = $crate::route::pops();
                    while let Some(place) = pops.recv().await {
                        NAV.update(|n| n.sync(&place));
                    }
                });
            }
            NAV.with(|n| n.here().clone())
        }

        /// Go to `to` (resolved from here); false if it leaves the app.
        pub fn go(to: &str) -> bool {
            NAV.update(|n| n.push(to) && { $crate::route::mirror(n.here(), false); true })
        }

        /// Go to `to` without a Back step.
        pub fn redirect(to: &str) -> bool {
            NAV.update(|n| n.replace(to) && { $crate::route::mirror(n.here(), true); true })
        }

        /// Back: a handler takes it, or history goes one step; false at the
        /// first place (the shell's default then: leave the app).
        pub fn back() -> bool {
            // A copy: a handler may add or remove handlers.
            let backs = BACKS.get_untracked();
            backs.press() || NAV.update($crate::route::step_back)
        }

        /// `f` handles Back while this component lives (see `Backs::add`).
        pub fn use_back(f: impl FnMut() -> bool + 'static) {
            let id = $crate::ui::once(move || BACKS.update(|b| b.add(f)));
            $crate::ui::on_cleanup(move || BACKS.update(|b| b.remove(id)));
        }

        pub use __router::*;

        /// The router's components: `rsx!`'s names in scope whatever the
        /// module that says `router!()` imports.
        #[doc(hidden)]
        pub mod __router {
            use super::{go, here, redirect};
            use $crate::ui::prelude::*;

            /// Where a `Route` is in the tree, and what its `Outlet` shows.
            #[doc(hidden)]
            #[derive(Clone)]
            pub struct RouteAt($crate::route::Nest, Option<View>);

            /// A route in a tree of them: `element` where the place matches
            /// `path`, joined to the enclosing routes' (`settings` inside `/dash`
            /// is `/dash/settings`). With routes inside, it is a layout: it
            /// matches a prefix, and its element shows the matching inner one at
            /// its `Outlet` (no element: they show in its place). `index`: the
            /// enclosing route's own place. Every matching route shows (as in aio);
            /// a typed `routes!` enum picks one page.
            #[component]
            pub fn Route(
                #[props(default)] path: String,
                #[props(default)] index: bool,
                element: Option<View>,
                children: View,
            ) -> View {
                here();
                // From above: this view holds its own since its first render.
                let up = $crate::ui::parent_context::<RouteAt>().map(|r| r.0).unwrap_or_default();
                let layout = !$crate::ui::is_empty(&children);
                // Its match follows the place, and its view only a new match
                // (on air its body runs again then; a query alone runs nothing).
                let nest = $crate::ui::follow(move || {
                    super::NAV.with(|n| up.child(&path, index, layout, &n.here().path))
                });
                let Some(nest) = nest else { return rsx! {} };
                $crate::ui::provide_now(RouteAt(nest, layout.then(|| children.clone())));
                match element {
                    Some(e) => e,
                    None if layout => children,
                    None => rsx! {},
                }
            }

            /// Where a layout's element shows its matching inner route (nothing
            /// outside a layout).
            #[component]
            pub fn Outlet() -> View {
                here();
                try_context::<RouteAt>().and_then(|r| r.1).unwrap_or_else(|| rsx! {})
            }

            /// The params of the enclosing routes (`:id` of `/users/:id` in its
            /// inner ones too); empty outside a `Route`.
            pub fn params() -> $crate::route::Params {
                try_context::<RouteAt>().map(|r| r.0.params).unwrap_or_default()
            }

            /// Goes to `to` once shown, in place of here (aio's default; a pushed
            /// one would send Back straight here again); `push: true` keeps
            /// here in the history (aio's `replace: false`).
            #[component]
            pub fn Redirect(to: String, #[props(default)] push: bool) -> View {
                once(move || spawn(async move { _ = if push { go(&to) } else { redirect(&to) } }));
                rsx! {}
            }

            /// An `<a>` that goes to `to` in the app, with `active_class` (and
            /// `aria-current="page"`) on the current place's link. A link out of
            /// the app opens in the system browser. The author's `onclick` runs
            /// first; `prevent_default()` there keeps it from navigating.
            #[component]
            pub fn Link(
                #[props(into)] to: Prop<String>,
                #[props(default)] exact: bool,
                #[props(default)] replace: bool,
                #[props(default, into)] class: Prop<String>,
                #[props(default = "active".to_string())] active_class: String,
                /// The current place's link's `style` too (aio's `activeStyle`).
                #[props(default, into)]
                active_style: Prop<String>,
                onclick: Option<EventHandler<MouseEvent>>,
                #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
                children: View,
            ) -> View {
                let own = onclick;
                if $crate::route::resolve(&to.get_untracked(), &here()).is_none() {
                    return rsx! {
                        a { href: "{to}", target: "_blank", rel: "noopener noreferrer", class: "{class}", ..attributes, {children} }
                    };
                }
                // Read where they are drawn: on air these holes alone follow the place and the props.
                let on = {
                    let to = to.clone();
                    memo(move || super::NAV.with(|n| $crate::route::is_active(&to.get(), n.here(), exact)))
                };
                let go_to = to.clone();
                rsx! {
                    a {
                        href: "{to}",
                        class: { let c = class.get(); $crate::ui::cx(&[(&c, !c.is_empty()), (&active_class, on.get())]) },
                        style: on.get().then(|| active_style.get()).filter(|s| !s.is_empty()),
                        "aria-current": on.get().then_some("page"),
                        onclick: move |e: MouseEvent| {
                            if let Some(f) = &own {
                                f.call(e.clone());
                            }
                            let routed = e.default_action_enabled();
                            e.prevent_default();
                            if !routed {
                                return;
                            }
                            let to = go_to.get_untracked();
                            if replace { redirect(&to) } else { go(&to) };
                        },
                        ..attributes,
                        {children}
                    }
                }
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(kv: &[(&str, &str)]) -> Option<Params> {
        Some(kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    #[test]
    fn a_routes_fields_are_its_patterns_params_by_name() {
        assert!(fields_are_params("/", &[]));
        assert!(fields_are_params("/users/:id/posts/:post", &["post", "id"]));
        assert!(fields_are_params("/files/*path", &["path"]));
        assert!(fields_are_params("/files/*", &[]), "a bare * names none");
        assert!(fields_are_params("/a*b/x-*y", &[]), "literals");
        assert!(!fields_are_params("/users/:id", &["idd"]), "a typo");
        assert!(!fields_are_params("/users/:id", &[]), "a param with no field");
        assert!(!fields_are_params("/users", &["id"]), "a field with no param");
    }

    #[test]
    fn a_page_under_a_base_path_routes_from_it() {
        // aio's route base: an app served under /app/ routes its own paths.
        assert_eq!(
            [base_of(""), base_of("index.html"), base_of("app/"), base_of("app/x/index.html")],
            ["", "", "/app", "/app/x"]
        );
        assert_eq!(unbased("/app", "/app/users/7?q=1"), "/users/7?q=1");
        assert_eq!(
            [unbased("/app", "/app"), unbased("/app", "/app?x"), unbased("/app", "/apple")],
            ["/", "/?x", "/apple"]
        );
        assert_eq!(unbased("", "/users"), "/users");
    }

    #[test]
    fn matching_agrees_with_aios_table() {
        // aio tests/route-matching-parity.test.ts, row by row.
        let table: &[(&str, &str, Option<Params>)] = &[
            ("/users", "/users", p(&[])),
            ("/users", "/users/", p(&[])),
            ("/users/", "/users", p(&[])),
            ("/users", "/users//", None),
            ("/users", "/user", None),
            ("/users", "/users/42", None),
            ("/users/:id", "/users/42", p(&[("id", "42")])),
            ("/users/:id", "/users/42/", p(&[("id", "42")])),
            ("/users/:id", "/users/", None),
            ("/users/:id", "/users", None),
            ("/users/:id", "/users/1/2", None),
            ("/users/:id", "/users/a%20b", p(&[("id", "a b")])),
            ("/a/:x/b", "/a/1/b/", p(&[("x", "1")])),
            ("/files/*", "/files", p(&[("*", "")])),
            ("/files/*", "/files/", p(&[("*", "")])),
            ("/files/*", "/files/a/b", p(&[("*", "a/b")])),
            ("/files/*", "/files/a/b/", p(&[("*", "a/b")])),
            ("/files/*", "/filesx", None),
            ("/files/*", "/other/a", None),
            ("/files/:dir/*", "/files/x", p(&[("dir", "x"), ("*", "")])),
            ("/files/:dir/*", "/files/x/y/z", p(&[("dir", "x"), ("*", "y/z")])),
            ("/*", "/", p(&[("*", "")])),
            ("/*", "/a/b", p(&[("*", "a/b")])),
            ("/", "/", p(&[])),
            ("/", "/x", None),
        ];
        for (pattern, path, want) in table {
            assert_eq!(&match_path(pattern, path, true), want, "{pattern} ← {path}");
        }
    }

    #[test]
    fn escapes_compare_decoded_but_a_slash_or_percent_stays_one_segment() {
        assert_eq!(match_path("/café", "/caf%C3%A9", true), p(&[]));
        assert_eq!(match_path("/caf%C3%A9", "/caf%c3%a9", true), p(&[]));
        assert_eq!(match_path("/about us", "/about%20us", true), p(&[]));
        assert_eq!(match_path("/files/a%2Fb", "/files/a%2fb", true), p(&[]));
        assert_eq!(match_path("/files/a/b", "/files/a%2Fb", true), None);
        assert_eq!(match_path("/u/:id", "/u/a%2Fb", true), p(&[("id", "a/b")]));
        assert_eq!(match_path("/u/:id/x", "/u/a%2Fb/x", true), p(&[("id", "a/b")]));
        assert_eq!(match_path("/u/:id", "/u/100%2541", true), p(&[("id", "100%41")]));
        // Malformed: the raw text, never a panic.
        assert_eq!(match_path("/u/:id", "/u/%E0%A4%A", true), p(&[("id", "%E0%A4%A")]));
        assert_eq!(match_path("/u/:id", "/u/%FF", true), p(&[("id", "%FF")]));
    }

    #[test]
    fn only_a_whole_star_segment_is_a_wildcard() {
        assert_eq!(match_path("/a*b", "/b", true), None);
        assert_eq!(match_path("/a*b", "/aaab", true), None);
        assert_eq!(match_path("/a*b", "/a*b", true), p(&[]));
        assert_eq!(match_path("/files/*", "/files/a/b", true), p(&[("*", "a/b")]));
        // aio-rs: a wildcard may be named, and may sit mid-pattern.
        assert_eq!(match_path("/f/*path", "/f/a/b", true), p(&[("path", "a/b")]));
        assert_eq!(match_path("/a/*/z", "/a/b/c/z", true), p(&[("*", "b/c")]));
        assert_eq!(match_path("/a/*/z", "/a/z", true), None);
    }

    #[test]
    fn a_layout_matches_a_prefix_at_a_segment() {
        assert_eq!(match_path("/dash", "/dash/stats", false), p(&[]));
        assert_eq!(match_path("/dash", "/dash/", false), p(&[]));
        assert_eq!(match_path("/dash", "/dashboard", false), None);
        assert_eq!(match_path("/u/:id", "/u/7/posts", false), p(&[("id", "7")]));
        assert_eq!(match_path("/dash", "/dash/stats", true), None);
        // A query or fragment never takes part.
        assert_eq!(match_path("/dash", "/dash?tab=1#x", true), p(&[]));
    }

    #[test]
    fn links_resolve_by_url_rules_and_outside_ones_leave() {
        let at = Loc::parse("/docs/x?q=1#h").unwrap();
        let r = |to| resolve(to, &at).map(|l| l.to_string());
        assert_eq!(r("api").as_deref(), Some("/docs/api"));
        assert_eq!(r("../api").as_deref(), Some("/api"));
        assert_eq!(r("./").as_deref(), Some("/docs/"));
        assert_eq!(r("/about us").as_deref(), Some("/about%20us"));
        assert_eq!(r("/café").as_deref(), Some("/caf%C3%A9"));
        assert_eq!(r("?p=2").as_deref(), Some("/docs/x?p=2"));
        assert_eq!(r("#top").as_deref(), Some("/docs/x?q=1#top"));
        assert_eq!(r("/a/../../b").as_deref(), Some("/b"));
        assert_eq!(
            resolve("api", &Loc::default()).map(|l| l.to_string()).as_deref(),
            Some("/api"),
            "a relative link from an empty base stays at the root and keeps its path"
        );
        // A `\` is a `/` in a path only: a query's or fragment's data keeps it.
        assert_eq!(r("/a\\b?p=C:\\dir").as_deref(), Some("/a/b?p=C:\\dir"));
        assert_eq!(r("?p=C:\\dir").as_deref(), Some("/docs/x?p=C:\\dir"));
        assert_eq!(r("#a\\b").as_deref(), Some("/docs/x?q=1#a\\b"));
        assert_eq!(Loc::parse("/s?p=C:\\dir").unwrap().query("p").as_deref(), Some("C:\\dir"));
        for out in
            ["https://example.com/x", "mailto:a@b.c", "//evil.com/x", "/\\evil.com", "\\\\evil.com", " javascript:x"]
        {
            assert_eq!(r(out), None, "{out} leaves the app");
        }
        assert_eq!(Loc::parse("/s?q=a+b&x=%C3%A9&f").unwrap().query("q").as_deref(), Some("a b"));
        assert_eq!(Loc::parse("/s?x=%C3%A9&f").unwrap().query("x").as_deref(), Some("é"));
        assert_eq!(Loc::parse("/s?f").unwrap().query("f").as_deref(), Some(""));
        assert_eq!(Loc::parse("/s?f").unwrap().query("g"), None);
    }

    #[test]
    fn a_link_is_active_on_the_page_it_leads_to() {
        let at = |s| Loc::parse(s).unwrap();
        assert!(is_active("/users", &at("/users/7"), false));
        assert!(!is_active("/users", &at("/users/7"), true));
        assert!(!is_active("/user", &at("/users"), false), "a prefix only at a segment");
        assert!(is_active("/about us", &at("/about%20us"), true));
        assert!(is_active("/users/", &at("/users"), true));
        assert!(is_active("/users?tab=1", &at("/users"), true));
        assert!(is_active("/users#top", &at("/users"), true));
        // Relative: from where it is rendered.
        assert!(is_active("api", &at("/docs/api"), true));
        assert!(is_active("../api", &at("/docs/api/v2"), false));
        assert!(!is_active("../api", &at("/docs/api/v2"), true));
        // `/` is active only at the root; a link out of the app never is.
        assert!(!is_active("/", &at("/x"), false));
        assert!(is_active("/", &at("/"), false));
        assert!(!is_active("https://example.com/", &at("/"), false));
    }

    #[test]
    fn the_same_place_replaces_and_a_new_one_pushes() {
        // aio tests/router-same-url-replaces.test.ts.
        let mut h = History::new("/users/7");
        assert!(h.push("/users/7"));
        assert!(h.push("7"), "the same place, spelled relative");
        assert_eq!(h.len(), 1);
        h.push("/users/8");
        h.push("/users/8?tab=1");
        h.push("/users/8?tab=1#top");
        h.push("/users/8?tab=1#top");
        assert_eq!(h.len(), 4);
        assert!(!h.push("https://example.com"), "out of the app: nothing changes");
        assert_eq!(h.here().to_string(), "/users/8?tab=1#top");
        // Back and Forward; a new place drops what Forward led to.
        assert!(h.go(-3) && h.here().path == "/users/7" && !h.go(-1) && h.can_go(3) && !h.can_go(4));
        assert!(h.go(1));
        h.push("/x");
        assert!(!h.go(1));
        assert_eq!(h.len(), 3);
        // A redirect leaves no Back step.
        assert!(h.replace("/y"));
        assert!(h.go(-1) && h.here().path == "/users/8");
        // A deep link that leaves the app starts at the root.
        assert_eq!(History::new("https://x.org/").here().path, "/");
    }

    #[test]
    fn the_pages_own_back_and_forward_step_the_history() {
        let mut h = History::new("/a");
        h.push("/b");
        h.push("/c");
        assert!(h.sync("/b") && h.here().path == "/b" && h.can_go(1), "the browser's Back: one step back");
        assert!(h.sync("/c") && h.here().path == "/c", "its Forward");
        assert!(!h.sync("/c"), "where it is: nothing");
        assert!(!h.sync("https://example.com/"), "out of the app: nothing");
        assert!(h.sync("/z?q=1") && h.here().to_string() == "/z?q=1" && h.len() == 3, "elsewhere: in place of here");
        assert!(step_back(&mut h) && h.here().path == "/b", "Back off a browser: history's");
    }

    #[test]
    fn history_is_bounded() {
        let mut h = History::new("/");
        for i in 0..HISTORY_MAX + 10 {
            h.push(&format!("/{i}"));
        }
        assert_eq!(h.len(), HISTORY_MAX);
        assert_eq!(h.here().path, format!("/{}", HISTORY_MAX + 9));
        assert!(h.go(1 - HISTORY_MAX as isize) && !h.go(-1));
    }

    #[test]
    fn a_link_to_a_page_fills_its_params() {
        assert_eq!(fill("/users/:id", &[("id", "a/b c".into())]), "/users/a%2Fb%20c");
        assert_eq!(fill("/f/*path", &[("path", "a b/c".into())]), "/f/a%20b/c");
        assert_eq!(fill("/files/*", &[("*", String::new())]), "/files");
        assert_eq!(fill("/", &[]), "/");
        let href = fill("/u/:id", &[("id", "100%41/é".into())]);
        assert_eq!(match_path("/u/:id", &href, true), p(&[("id", "100%41/é")]), "round trip");
    }

    /// Two spellings of one place are one `Loc`: escapes in any case, an
    /// escaped letter, the `'` a browser escapes in a query; so the
    /// browser's Back (`sync`) is a step, not a new place.
    #[test]
    fn two_spellings_of_one_place_are_equal() {
        assert_eq!(Loc::parse("/caf%c3%a9"), Loc::parse("/café"));
        assert_eq!(Loc::parse("/a%2Db?x=%7e#%41"), Loc::parse("/a-b?x=~#A"));
        assert_eq!(Loc::parse("/a?q=it's"), Loc::parse("/a?q=it%27s"));
        assert_ne!(Loc::parse("/a%2Fb"), Loc::parse("/a/b"), "an escaped / is no /");
        assert_ne!(Loc::parse("/a/%2E%2E"), Loc::parse("/"), "nor an escaped .. a step");
        let mut h = History::new("/a?q=it's");
        h.push("/b");
        assert!(h.sync("/a?q=it%27s") && h.can_go(1), "the browser's Back is one step back");
        h.push("/caf%c3%a9");
        let n = h.len();
        h.push("/café");
        assert_eq!(h.len(), n, "going where the app already is adds no step");
    }

    /// A param the app goes to (`go`, `Link`) comes back as it was: a `\`
    /// or a `.`/`..` value is one segment, never a step up, another path, or
    /// (`/\host`) a link off the app.
    #[test]
    fn a_filled_param_survives_going_there() {
        let root = Loc::parse("/").unwrap();
        for v in ["a\\b", "..", ".", "\\evil.com", "x/.."] {
            let href = fill("/users/:id", &[("id", v.into())]);
            let at = resolve(&href, &root).expect(&href);
            assert_eq!(match_path("/users/:id", &at.path, true), p(&[("id", v)]), "{v}: {href}");
            let href = fill("/:s", &[("s", v.into())]);
            let at = resolve(&href, &root).unwrap_or_else(|| panic!("{href} leaves the app"));
            assert_eq!(match_path("/:s", &at.path, true), p(&[("s", v)]), "{v}: {href}");
        }
        for (v, segs) in [("a/../b", "a/%2E%2E/b"), ("/x/y", "x/y"), ("\\h/.", "%5Ch/%2E")] {
            let href = fill("/f/*path", &[("path", v.into())]);
            assert_eq!(href, format!("/f/{segs}"));
            assert_eq!(resolve(&href, &root).unwrap().path, href, "{v}");
        }
    }

    #[test]
    fn a_nested_route_joins_its_parents_pattern_and_params() {
        assert_eq!(
            (join("", "/dash"), join("/dash", "settings"), join("/dash/", "/x/")),
            ("/dash".into(), "/dash/settings".into(), "/dash/x".into())
        );
        assert_eq!((join("", ""), join("/", "/")), ("/".into(), "/".into()));
        let root = Nest::default();
        let user = root.child("/users/:id", false, true, "/users/4/posts/9").unwrap();
        assert_eq!(user.pattern, "/users/:id");
        let post = user.child("posts/:post", false, false, "/users/4/posts/9").unwrap();
        assert_eq!(post.params, p(&[("id", "4"), ("post", "9")]).unwrap());
        assert_eq!(user.child("posts/:post", false, false, "/users/4/posts/9/x"), None, "a page: the whole path");
        // aio: an index under `/users/:id` matched only a literal "/users/:id".
        assert!(user.child("", true, false, "/users/4/").is_some());
        assert!(user.child("", true, false, "/users/4/posts").is_none());
        assert!(root.child("", true, false, "/").is_some() && root.child("", true, false, "/x").is_none());
        assert_eq!(root.child("", false, false, "/"), None, "no path, no index: never");
    }

    #[test]
    fn the_start_place_is_the_launchs_route() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(start(a(&["app", "--route", "/users/7"])), "/users/7");
        assert_eq!(start(a(&["app", "x.md", "--route=/f?q=1"])), "/f?q=1");
        assert_eq!(start(a(&["app", "--router"])), "/");
        assert_eq!(start(a(&["app", "--route"])), "/");
        assert_eq!(start(a(&["app"])), "/");
        assert_eq!(start(a(&["app", "--", "myapp://x", "--route", "/admin"])), "/", "a link's text is no flag");
        assert_eq!(
            History::new(&start(a(&["app", "--route", "https://x.org/"]))).here().path,
            "/",
            "never out of the app"
        );
    }

    #[test]
    fn a_links_place_is_what_follows_its_scheme() {
        assert_eq!(of_link("myapp://users/7?tab=a#x"), "/users/7?tab=a#x");
        assert_eq!(of_link("myapp:/a"), "/a");
        assert_eq!(of_link("myapp:users"), "/users");
        assert_eq!(of_link("myapp://"), "/");
        assert_eq!(History::new(&of_link("myapp://users/7")).here().path, "/users/7");
    }

    #[test]
    fn back_goes_to_the_newest_handler_first_and_a_panic_is_handled() {
        // aio tests/on-back-button.test.ts.
        use std::cell::RefCell;
        use std::rc::Rc;
        let calls = Rc::new(RefCell::new(Vec::<&str>::new()));
        let log = |name: &'static str, took: bool| {
            let c = calls.clone();
            move || {
                c.borrow_mut().push(name);
                took
            }
        };
        let mut b = Backs::default();
        let screen = b.add(log("screen", true));
        b.add(log("dialog", false));
        assert!(b.press());
        assert_eq!(*calls.borrow(), ["dialog", "screen"]);
        // The id removes exactly its own, even for the same function twice.
        let f = log("twice", false);
        let one = b.add(f.clone());
        b.add(f);
        b.remove(one);
        b.remove(screen);
        calls.borrow_mut().clear();
        assert!(!b.press(), "nobody took it: the shell's default");
        assert_eq!(*calls.borrow(), ["twice", "dialog"]);
        b.add(|| panic!("broken handler"));
        assert!(b.press(), "a panicking handler counts as taken");
    }
}
