//! Plugins (aio's `definePlugin`): a crate hands an app a working piece of it,
//! its cells (with their schedules), routes, server functions and hooks, as
//! one value the app adds in one line instead of edits spread through its
//! code. A plugin is a crate whose function returns a [`Plugin`], linked at
//! build time by Cargo: no loader, no registry, nothing found at run time.
//!
//! ```ignore
//! // the `audit` crate
//! pub fn plugin(log: Handle<AuditLog>) -> Plugin {
//!     let csv = log.clone();
//!     Plugin::new("audit")
//!         .cell(log, &[])
//!         .route(Route::get("/audit.csv", move |_| {
//!             let csv = csv.clone();
//!             async move { Reply::text(csv.state().csv()) }
//!         }))
//!         .on_effect(|cell, key| eprintln!("audit: {cell} {key}"))
//! }
//! // the app
//! let (cells, http) = aio::plugin::compose(Cells::default().with(todo, &[]), http, vec![audit::plugin(log)])?;
//! let cells = cells.start()?;
//! ```
//!
//! The rules, aio's:
//!
//! 1. A plugin does only what the app could write itself: the same
//!    `Handle`, `Route`, `ServerFn` and hooks, no private API.
//! 2. The app wins: its routes match before any plugin's (a plugin's answers
//!    only a path none of the app's takes), and its server function of a
//!    name is the one served.
//! 3. A collision is an error at boot naming both sides: two plugins on one
//!    route (`/u/:id` and `/u/:name` are one; `GET` and `POST` are two), one
//!    cell or one server function; a cell both the app and a plugin hold; a
//!    plugin listed twice.
//! 4. Hooks compose: every plugin's `on_effect` and `on_link` hears, in
//!    plugin order, beside the app's; each is guarded, so one that panics
//!    stops none of the others.
//! 5. Capabilities do not widen: a plugin declares the network hosts and
//!    USB devices it needs ([`Plugin::network`], [`Plugin::usb`]); [`compose`]
//!    refuses it when the app's `[capabilities]` doesn't allow them. The
//!    app's `aio.toml` stays the one place that grants a capability.
//!
//! aio's `setup()` is the plugin's own function: it runs once, when the app
//! calls it, and one that can't set itself up returns an `Err` for the app's
//! `?`, so it never half-exists.
use crate::cells::Cells;
use crate::{Cell, Handle};

/// What a plugin adds to an app, under its name ([`compose`]).
pub struct Plugin {
    name: &'static str,
    cells: Cells,
    on_start: Vec<crate::cells::Hook>,
    #[cfg(not(target_arch = "wasm32"))]
    stops: Vec<(bool, Box<dyn FnOnce() + Send>)>,
    #[cfg(server)]
    http: crate::http::Http,
    on_effect: Vec<crate::Started>,
    #[cfg(not(target_arch = "wasm32"))]
    on_action: Vec<crate::Acted>,
    network: Vec<String>,
    usb: Vec<String>,
}

impl Plugin {
    /// `name` says which plugin in every collision.
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            cells: Cells::default(),
            on_start: vec![],
            #[cfg(not(target_arch = "wasm32"))]
            stops: vec![],
            #[cfg(server)]
            http: Default::default(),
            on_effect: vec![],
            #[cfg(not(target_arch = "wasm32"))]
            on_action: vec![],
            network: vec![],
            usb: vec![],
        }
    }

    /// A cell it owns, started after the cells `after` names.
    pub fn cell<T: Cell>(mut self, h: Handle<T>, after: &[&'static str]) -> Self {
        self.cells = self.cells.with(h, after);
        self
    }

    /// A route it serves (under the app's: rule 2).
    #[cfg(server)]
    pub fn route(mut self, r: crate::http::Route) -> Self {
        self.http = self.http.route(r);
        self
    }

    /// A server function it serves ([`crate::http::Http::server_fn`]).
    #[cfg(server)]
    pub fn server_fn<A, R, F, Fut>(mut self, f: crate::fns::ServerFn<A, R>, access: crate::fns::Access, run: F) -> Self
    where
        A: serde::de::DeserializeOwned + Send + 'static,
        R: serde::Serialize + 'static,
        F: Fn(crate::fns::Req, A) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = crate::Result<R>> + Send + 'static,
    {
        self.http = self.http.server_fn(f, access, run);
        self
    }

    /// Hear each client link open and close ([`crate::http::Http::on_link`]).
    #[cfg(server)]
    pub fn on_link(mut self, f: impl Fn(&crate::http::Presence) + Send + Sync + 'static) -> Self {
        self.http = self.http.on_link(f);
        self
    }

    /// Hear every effect as it starts ([`crate::on_effect`]).
    pub fn on_effect(mut self, f: impl Fn(&str, &str) + Send + Sync + 'static) -> Self {
        self.on_effect.push(std::sync::Arc::new(f));
        self
    }

    /// Hear every committed call ([`crate::on_action`], aio's plugin `onAction`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn on_action(mut self, f: impl Fn(&str, &crate::Event, &serde_json::Value) + Send + Sync + 'static) -> Self {
        self.on_action.push(std::sync::Arc::new(f));
        self
    }

    /// Hosts the app may also be reached as (aio's plugin `allowedOrigins`):
    /// names (`app.example.com`) or origins (`https://app.example.com`),
    /// added to `[server] hosts`, never replacing them, for the Host gate,
    /// the socket's Origin check and who may frame the page.
    #[cfg(server)]
    pub fn allowed_origins(mut self, hosts: &[&str]) -> Self {
        let name = |h: &str| {
            let h = h.split_once("://").map_or(h, |(_, rest)| rest);
            crate::gate::name_of(h.split('/').next().unwrap_or(h)).to_ascii_lowercase()
        };
        self.http.hosts.extend(hosts.iter().map(|h| name(h)).filter(|h| !h.is_empty()));
        self
    }

    /// The hosts this plugin reaches, in `[capabilities] network`'s own
    /// entries (`"api.example.org"`, `"*.example.org"`, `"lan"`, `"*"`).
    /// [`compose`] refuses the boot unless the app's `[capabilities]` network
    /// allows every one of them.
    pub fn network(mut self, hosts: &[&str]) -> Self {
        self.network.extend(hosts.iter().map(|h| (*h).to_string()));
        self
    }

    /// The USB devices this plugin uses, in `[capabilities] usb`'s own
    /// entries (`"2c97"`, `"2c97:0001"`, `"*"`). [`compose`] refuses the boot
    /// unless the app's `[capabilities]` usb allows every one of them.
    pub fn usb(mut self, devices: &[&str]) -> Self {
        self.usb.extend(devices.iter().map(|d| (*d).to_string()));
        self
    }

    /// Run `f` once the app's cells are live (aio's plugin `onStart`), after
    /// the app's own [`Cells::on_start`].
    pub fn on_start(mut self, f: impl FnOnce(&Cells) -> crate::Result + Send + 'static) -> Self {
        self.on_start.push(Box::new(f));
        self
    }

    /// [`crate::on_stopping`] for this plugin: stop its own producers first.
    pub fn on_stopping(mut self, f: impl FnOnce() + Send + 'static) -> Self {
        self.stops.push((true, Box::new(f)));
        self
    }

    /// [`crate::on_stop`] for this plugin (aio's plugin `onStop`): let go of what it holds.
    pub fn on_stop(mut self, f: impl FnOnce() + Send + 'static) -> Self {
        self.stops.push((false, Box::new(f)));
        self
    }

    /// Its hooks into the app: effects heard, stops queued, its cells with its starts.
    fn join(self, cells: Cells) -> Cells {
        self.on_effect.into_iter().for_each(|f| crate::on_effect(move |c, k| f(c, k)));
        #[cfg(not(target_arch = "wasm32"))]
        self.on_action.into_iter().for_each(|f| crate::on_action(move |c, e, s| f(c, e, s)));
        for (stopping, f) in self.stops {
            match stopping {
                true => crate::on_stopping(f),
                false => crate::on_stop(f),
            }
        }
        cells.and(self.cells).hooks(self.name, self.on_start)
    }
}

/// A thing two plugins claim, naming both.
fn collision(kind: &str, what: &str, first: &str, second: &str) -> crate::Error {
    crate::Error(format!(
        "plugin collision: {kind} {what} is claimed by both \"{first}\" and \"{second}\": whichever came second \
         would shadow the other. Drop one, or change the one you control"
    ))
}

/// Whether the app's network list covers `entry`, a plugin's declared scope
/// (pure). Concrete hosts ask `allows`; a wildcard, `lan` or `*` needs the
/// app to name it itself (or `*`), never widened by a narrower app entry.
fn network_covers(app: &[String], entry: &str) -> bool {
    if app.iter().any(|a| a == "*" || a.eq_ignore_ascii_case(entry)) {
        return true;
    }
    let e = entry.to_ascii_lowercase();
    if e == "*" || e == "lan" || e.starts_with("*.") {
        return false;
    }
    let (host, port) = crate::capabilities::host_port(&e);
    crate::capabilities::allows(app, &host, port)
}

/// Whether the app's USB list covers `entry`, a plugin's declared scope
/// (pure). A vendor or `*` is not covered by a narrower device entry.
fn usb_covers(app: &[String], entry: &str) -> bool {
    match aio_config::capabilities::usb_entry(entry) {
        Ok((None, None)) => app.iter().any(|a| a == "*"),
        Ok((Some(v), None)) => app.iter().any(|a| {
            matches!(aio_config::capabilities::usb_entry(a), Ok((av, ap)) if av.is_none() || (av == Some(v) && ap.is_none()))
        }),
        Ok((Some(v), Some(p))) => aio_config::capabilities::allows_usb(app, v, p),
        _ => false,
    }
}

/// A plugin's declared capabilities fit the app's `[capabilities]` (rule 5):
/// entries are well-formed, and when the app holds a list (it booted) each
/// plugin entry is covered by it. Pure but for the process's lists.
fn check_scope(p: &Plugin) -> crate::Result<(), crate::Error> {
    let network = crate::capabilities::network();
    for entry in &p.network {
        if let Some(why) = crate::capabilities::bad_entry(entry) {
            return Err(crate::Error(format!("plugin \"{}\" network capability: {why}", p.name)));
        }
        if let Some(app) = &network
            && !network_covers(app, entry)
        {
            return Err(crate::Error(format!(
                "plugin \"{}\" needs network {entry:?}, which this app's [capabilities] network does not allow: \
                 add it to aio.toml (or the plugin can't be added)",
                p.name
            )));
        }
    }
    let usb = crate::capabilities::usb();
    for entry in &p.usb {
        if let Err(why) = aio_config::capabilities::usb_entry(entry) {
            return Err(crate::Error(format!("plugin \"{}\" usb capability: {why}", p.name)));
        }
        if let Some(app) = &usb
            && !usb_covers(app, entry)
        {
            return Err(crate::Error(format!(
                "plugin \"{}\" needs usb {entry:?}, which this app's [capabilities] usb does not allow: \
                 add it to aio.toml (or the plugin can't be added)",
                p.name
            )));
        }
    }
    Ok(())
}

/// Check `plugins` against each other and the app (rules 3 and 5), before any
/// of them is added. Pure.
fn check(app: &[&'static str], plugins: &[Plugin]) -> crate::Result<(), crate::Error> {
    let mut cells: Vec<(&str, &str)> = vec![];
    for (i, p) in plugins.iter().enumerate() {
        if plugins[..i].iter().any(|q| q.name == p.name) {
            return Err(crate::Error(format!(
                "plugins: \"{}\" is listed twice: a plugin is added once (twice would run each hook twice)",
                p.name
            )));
        }
        check_scope(p)?;
        for id in p.cells.ids() {
            if app.contains(&id) {
                return Err(crate::Error(format!(
                    "plugin collision: cell `{id}` is both the app's and \"{}\"'s: one of them must go",
                    p.name
                )));
            }
            match cells.iter().find(|(c, _)| *c == id) {
                Some((_, by)) if *by != p.name => return Err(collision("cell", &format!("`{id}`"), by, p.name)),
                _ => cells.push((id, p.name)),
            }
        }
    }
    #[cfg(server)]
    {
        let mut routes: Vec<(&crate::http::Route, &str)> = vec![];
        let mut fns: Vec<(&str, &str)> = vec![];
        for p in plugins {
            for r in p.http.routes() {
                if let Some((first, by)) = routes.iter().find(|(o, by)| *by != p.name && o.overlaps(r)) {
                    let also = match first.pattern() == r.pattern() {
                        true => String::new(),
                        false => format!(" (the same route as {:?})", first.pattern()),
                    };
                    return Err(collision("route", &format!("{:?}{also}", r.pattern()), by, p.name));
                }
                routes.push((r, p.name));
            }
            for name in p.http.fns.names() {
                if let Some((_, by)) = fns.iter().find(|(n, _)| *n == name) {
                    return Err(collision("server function", &format!("`{name}`"), by, p.name));
                }
                fns.push((name, p.name));
            }
        }
    }
    Ok(())
}

/// The app's cells and HTTP with `plugins` added under them (the rules
/// above): their cells beside the app's, their routes and server functions
/// under the app's, their hooks beside it. A collision refuses the boot
/// before anything is added.
#[cfg(server)]
pub fn compose(
    cells: Cells,
    http: crate::http::Http,
    plugins: Vec<Plugin>,
) -> crate::Result<(Cells, crate::http::Http), crate::Error> {
    check(&cells.ids(), &plugins)?;
    let (mut cells, mut http) = (cells, http);
    for mut p in plugins {
        eprintln!("INFO  [aio] plugin {}: cells {}", p.name, p.cells.ids().join(", "));
        http = http.under(std::mem::take(&mut p.http));
        cells = p.join(cells);
    }
    Ok((cells, http))
}

/// [`compose`] for an app without a server: cells and hooks.
#[cfg(not(server))]
pub fn compose(cells: Cells, plugins: Vec<Plugin>) -> crate::Result<Cells, crate::Error> {
    check(&cells.ids(), &plugins)?;
    let mut cells = cells;
    for p in plugins {
        cells = p.join(cells);
    }
    Ok(cells)
}
