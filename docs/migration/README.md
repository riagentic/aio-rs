# Migrating from aio to aio-rs

<!-- ask: port an app from aio -->

Before you port: [compatibility](../aio-vs-aio-rs.md#app-compatibility),
[deviations](../aio-vs-aio-rs.md#how-aio-rs-deviates-from-aio),
[feature matrix](../aio-vs-aio-rs.md#feature-comparison).

aio is the Deno/TypeScript framework (command `am`); aio-rs is its Rust
counterpart (command `ax`). The two run side by side, and an app's data is
the same file for both: a port (the aio-rs app made from an aio app) opens
the aio app's `state.db` as it is, and the aio app can still open it
afterwards. aio's pages, `am` and other aio tools keep talking to the port
([wire](wire.md)).

**A port is a translation, not a rewrite.** Keep the aio app's structure,
its cells, its methods, its components, *and every optimization it has*:
ts becomes rs, tsx becomes rsx, construct by construct, using the tables
below. A port that re-implements the app "the simple way" (views reading
the whole state, a commit per keypress, rows rebuilt per change) works,
and is many times slower than the aio app it replaces.

1. [Project and boot](#1-project-and-boot)
2. [Construct by construct](#2-construct-by-construct)
3. [A worked example](#3-a-worked-example)
4. [The speed tricks aio apps rely on](#4-the-speed-tricks-aio-apps-rely-on)
5. [Data: the same state.db](#5-data-the-same-statedb)
6. [The wire: aio pages, tools and apps](#6-the-wire-aio-pages-tools-and-apps)
7. [Checklist](#7-checklist)
8. [0.1 → 0.2: Dioxus is gone](#8-01--02-dioxus-is-gone)
9. [0.2 → 0.3](#9-02--03)
10. [0.3 → 0.4](#10-03--04)
11. [0.4 → 0.5](0.4-to-0.5.md): its own page
12. [0.5 → 0.6](0.5-to-0.6.md): its own page; `ax pin` rewrites what is mechanical
13. [0.6 → 0.7](0.6-to-0.7.md): its own page

## 1. Project and boot

| aio | aio-rs |
|---|---|
| `deno.json` tasks, imports | a Cargo workspace: the app's library (cells, views) and a small launcher crate ([project](../basics/project.md)) |
| `aio.run({ appId, cells, ... })` options | `aio.toml` (`[app] id`, `[data]`, `[server]`, `[history]`…), parsed as the app builds by `aio::config!()` |
| `appId` | `[app] id`; for a port also `[app] port_of = "<the aio app's appId>"`, so it runs on that app's home and data |
| `main.ts` | `app/src/main.rs`: `aio_shell::start`, `aio::Source::for_app`, `aio_shell::run` |
| `src/cell/*.ts` | `src/*.rs` modules, one per aio cell file |
| `src/ui/*.tsx` | `src/ui/*.rs` modules, one per aio component file |
| `am create` | `ax create <name>` (`--template app`, `todo`, `canvas`, `cli`, `service`; `--aio-version`, `--target`, `--css tailwind`) |
| `am pin`, `am pin <v>\|main\|latest\|<path>`, `am fix` | `ax pin`, `ax pin <v>\|main\|latest\|<path>`: the app's aio-rs (Cargo.toml and Cargo.lock); a clone needs no repair |
| `am upgrade`, `am uninstall` | `ax upgrade`, `ax uninstall` |

`ax create` makes the whole layout; copy the aio app's cells and components
into it file by file.

### Every `aio.run` option

aio's boot options become `aio.toml` keys ([reference](../reference/aio-toml.md)),
cell flags, launch flags or nothing (built in). "None" says what to do instead.

| `aio.run` option | aio-rs |
|---|---|
| `appId`, `cells` | `[app] id`; the launcher opens each cell (`Source::for_app`), `aio::Cells::with(h, after)` orders their start |
| `localFirst` | built in: a synced copy predicts every call and confirms it with the server |
| `cellDefaults` | `persist: "none"`: `[data] only_persist = true`; `visible`: `aio::visible_by_default(f)` (a cell's own `#[cell(visible = f)]` wins) |
| `port`, `host`, `expose` | `[server] listen`; `--port`, `--host`, `--expose` per launch |
| `tls` | `[server] tls`, `cert`, `key` |
| `appDir`, `profiles`, `dbPath` | `[home] dir`, `[app] profiles = false`; the home rules ([files](../persistence/files.md)), `--home`, `--profile`, `--instance`; `[data] store` names the file; `Handle::memory()` is aio's `":memory:"` |
| `dbPragmas` | `[data] pragmas` |
| `checkIntegrityOnBoot` | built in: every boot runs `quick_check`, and a damaged store is set aside and recovered |
| `updates`, `feedback` | `[updates]`, `[feedback]` |
| `persist`, `persistKey`, `persistMode` | `#[cell(persist)]`; a port reads and writes aio's `aio_kv` rows in whichever layout the file has ([data](data.md)) |
| `persistDebounceMs` | `#[coalesce]` on a method, `#[cell(coalesce)]` on a cell (writes held up to `aio::PERSIST_DEBOUNCE`) |
| `ui` (title, size, entry, head, lang, dir, theme, chrome, tray) | `[app] name`, `lang`, `dir`; `[ui]`; `aio_shell::Window` in the launcher; `aio::head::use_head` ([desktop](../clients/desktop.md)) |
| `baseDir`, `serveDirs`, `assets` | the app's `assets/` (built in), `[server.dirs]`, `[server.public_dirs]` |
| `client` (`electron`, `browser`, `cli`, `server-only`) | `[app] mode` (`standalone`, `client-server`, `server`, `client`, `cli`) and `[app] ui = "browser"`; `--client=window\|browser\|server-only` per launch |
| `keepServer` | `aio_shell::Window { keep_server: true }`, or `--keep-server` per launch: the app serves on once its window closes |
| `localConnectHooks`, `onConnect`, `onDisconnect` | `Http::on_link(f)`, `Plugin::on_link(f)`: each link's `Presence`; `Http::door_links(true)` hears the local door's links too |
| `transport`, `--transport` | built in: the window talks over IPC, other local tools over the local door; a copy over `/ws`, or plain HTTP when it doesn't get through: `[client] transport`, `--transport` |
| `takeover`, `singleton` | always one instance per home; `--takeover` per launch; `--instance <n>` for a second, private one |
| `serverUrl` | `mode = "client"` with `[client] server`, a pairing (`ax pair`), the connect page, or `--server-url` per launch ([desktop](../clients/desktop.md#the-connect-page)) |
| `electron: { strictPin }`, `--strict-pin` | `[client] strict_pin`, `--strict-pin` |
| `electron: { unsandboxedChildWindows }` | `Window { web: Web { unsandboxed_windows: true, .. } }`, `Child { unsandboxed: true }` |
| `users`, `key` | the app's key (`AIORT_TOKEN`, else `data/sync.token`), `[server] open`; per-user tokens: `[accounts]` ([accounts](../auth/README.md)) |
| `pairing` | `[server] pairing`, `ax pair <app>` (the code), `ax pair <app> <host:port> <code>` |
| `resolveUser`, `sessions`, `auth` | `[accounts]` (users, roles, sessions, TOTP, OIDC) |
| `resolvePeer`, `peerTypes` | `Http::resolve_peer(\|app\| ..)`: the `Caller` a peer app is here, aio callers' too (feature `compat`); `aio::peer::Peer::find(app, ..)` calls one; `ax peer <app>` prints what it may call, as Rust signatures (the contract is a crate both apps use); `Http::peer_types(ts)` publishes `peerTypes` to aio callers |
| `db` | `#[table("name")]` fields, `aio::db::Db` ([SQL](../persistence/sql.md)) |
| `perfCheck`, `perfBudget` | `[perf]`, `[perf.methods]`, `[perf.effects]` |
| `budgets`, `memory`, `vitals`, `renderBudget` | `[budgets]`, `[memory]`, `[vitals]` (`render`, `transport`, `loop`, `queue`) |
| `dispatchStorm` | `[perf.storm]` |
| `circuitBreaker` | `aio::Cells::trip_after(max, window)` |
| `effectTimeoutMs` | `Effect::timeout(..)` per effect |
| `watch` | `ax dev --watch=false`, `--watch=src/ui` |
| `wire` (`omitTrailingUndefined`, `refuseShortCalls`) | built in: arguments are typed, a short call is refused by serde |
| `freezeState`, `strictCells`, `guardDispatches`, `refusalsReject` | built in: Rust ownership freezes the state; a cell is a type, opened or not at compile time; a panic refuses its call and the app goes on; a refusal is always `Err` |
| `journal` | built in: every commit is an event in the store, so a kill loses nothing committed |
| `singleton: false`, `libraryMode` | open cells in a library or a test with `Handle::memory()` / `Store::open(..)`: no boot, no lock |
| `childWindows`, `electron` (sandbox, permissions, `webviewTag`) | `aio::kit::Browser` and `open_window` for other sites, `aio_shell::Window { web, permissions, require_sandbox, show_cap_ms, confirm_unload, keys }`; `downloadWindow` is `[build.download_window]`, `allowLocalPeers` is `[server] local_peers`, `ignoreDebugEnv` is always on in a release build |
| `splash` | `[build.splash]` (its look keys, `show`); its `show` at run time: `Window { splash_show }` |
| `syncIntervalMs`, `fullStateThreshold` | `[server.limits] sync_interval` (`"50ms"`) and `full_state_percent` (50, aio's 0.5 as a percent) |
| `sync: { retention }` (default `"4h"`) | `[client] retention`, default `"off"`: a full queue (5000, aio's 500) refuses the new call instead of dropping the oldest one past 4 h, so a change made offline is never lost unasked. `retention = "4h"` is aio's behaviour, the drop said to `on_refused` |
| `maxConnections`, `wsLimits` | `[server.limits]` (`clients`, `max_message`, `calls_per_sec`, `bytes_per_sec`) |
| `allowedOrigins`, `strictOrigin`, `trustProxyHeader` | `[server] hosts`, `strict_origin`, `trust_proxy` |
| `security` | `[server.security]` |
| `appFlags` | `[app] flags`: a launch flag one typo from a declared one is refused with it; `aio::paths::Ask::app_args` hands the app every argument aio didn't take |
| launch flags `--cert`, `--aio-data-contract`, `--no-data-migrate` | `--tls-cert=<pem>` `--tls-key=<pem>` (or `[server] cert`, `key`); `AIORT_DATA_CONTRACT=<file>`, which `ax release` sets itself; not needed: an aio-rs app moves no older layout of its own, a port reads aio's where it is |
| `routes` | `aio::http::Http`, `Route::get(..)` |
| `plugins` | `aio::plugin::Plugin` |
| `schedules` | `#[every]`, `#[cron]` on a cell's methods |
| `isolate` | `AIORT_ISOLATE=todo,mail` starts only those cells; in a test, open only the cells you want (`TestCells`) |
| `beforeReduce`, `onAction` | `aio::before_call(f)`: it sees each call and may refuse it; `aio::on_action(f)` hears each committed one |
| `onEffect` | `aio::on_effect(f)` |
| `onStart`, `onStopping`, `onStop` | `#[on_start]`, `#[on_stop]` on a cell's methods |
| `fatalOnStart` | `Cells::fatal_on_start()`: a refused start hook fails the boot; without it a refusal is logged and reported and the app boots on |
| `onError` | `aio::report::on_problem(f)` ([errors](../debugging/errors.md)) |
| `onRestore` | `#[cell(restore = f)]` |
| `logging` | `[log]` |
| `diagnostics`, `redactActions` | `#[cell(diagnostics = false)]`, `#[redact]` |
| `diagnostics.checkpoint`, `onCheckpointRestore` | not needed: aio's checkpoint (`logs/checkpoint.json`, the whole state every 5 s in dev) put back what its 100 ms write debounce lost in a crash; aio-rs commits every call before it returns, so a crash loses nothing committed and the store is the record (`ax events`, `ax timetravel`, problem reports for the rest). A damaged store recovered from its good copy calls `#[cell(recovered = f)]` (`fn(Self, &aio::Recovered) -> Self`), the hook that picks the state to boot on |
| `reduce`, `execute` (`aio.run(initialState, config)`, removed in aio 1.0) | `#[methods]` (a method is the reducer's case, typed); `Effect` via `cx.run` for what `execute` did; `aio::before_call`, `aio::on_action` around them |

### Defaults that differ

The same key, another default: set it where the port must behave as the
aio app did.

| What | aio | aio-rs | aio's behaviour in the port |
|---|---|---|---|
| A full offline queue (500 calls) | drops the oldest call past `retention`, default `"4h"`; the server refuses calls older than that | `[client] retention = "off"`: nothing is dropped, a new call is refused (`QueueOverflow`) | `[client] retention = "4h"` |
| When a call is saved | the snapshot 100 ms after (`persistDebounceMs`) | before the call returns | `#[coalesce]` on the methods called per keystroke |
| History | dev builds only, the newest 2000 calls in memory | every build, in the store, 90 days (`[history] keep`) | `[history] keep` |

## 2. Construct by construct

### Cells and methods

| aio | aio-rs |
|---|---|
| `cell("todo", { state: {..}, methods: {..} })` | `#[aio::cell(id = "todo")] pub struct Todo {..}` + `#[aio::methods] impl Todo {..}` |
| a start value, `state: { nextId: 1, filter: "all" }` | `#[default(1)] pub next_id: u64`, `#[default("all")] pub filter: String` (a field without one starts at its type's default: `0`, `""`) |
| a method `add(s, title)` mutating `s` | `pub fn add(&mut self, title: String)` mutating `self` |
| `throw new Error("why")` in a method | `reject!("why")`, `ensure!(cond, "why")`; return `aio::Result` |
| a method's return value | `-> aio::Result<T>` |
| `persist: true` | `#[cell(persist)]` |
| `persist: "none"` | `#[cell(persist = false)]`: never saved, also opened on a file |
| `persist: { exclude: [..] }` | `#[transient]` on those fields |
| `version: N`, `onMigrate` | `#[cell(version = N, migrate = f)]` |
| `selectors: { f(s) {..} }` | `#[derived] fn f(&self) -> R` |
| `createSelector(s => s.a, s => s.b, (a, b) => ..)` | `#[derived(reads = [a, b])]` |
| a selector with `deps: ["other"]` | `#[derived] fn f(&self, other: &Arc<Other>) -> R` |
| a selector with arguments, `byId(s, id)` | `#[derived] fn by_id(&self, id: u32) -> R`: cached per argument |
| a method taking one object, `create(s, { name, email, note })` | `pub fn create(&mut self, c: NewContact)` with a `#[data]` struct of those fields ([below](#arguments-on-the-wire)) |
| `s.$call("other", ..)` | call the method directly, or `listens_to` across cells |
| `machine:` / guard lines on a status field | `aio::machine!` + `#[cell(machine = field)]`, or `ensure!` |
| `onInit` / `onDestroy` | `#[on_start]` / `#[on_stop]` |
| `beforeReduce` | `aio::before_call(..)` |
| `onEffect` | `aio::on_effect(..)` |
| `scope: "client"` (view state) | a cell without `persist`/`shared` in the view's module, or a `Global` |
| `redactActions` | `#[redact]`; a whole cell's (`"vault:*"`): `#[cell(redact)]` |
| `diagnostics: false` | `#[cell(diagnostics = false)]` |
| `definePlugin` | `aio::plugin::Plugin` |
| `validate: s => .. \|\| "why"` | `#[invariant] fn f(&self) -> aio::Result` (checked after every call; a failing one refuses it) |
| `args: { m: [z.number()..] }` | typed arguments: serde refuses the wrong type; ranges with `ensure!` |
| `listensTo` | `h.listens_to(&other, "method", f)` |
| `long: ["m"]` | `#[long]` on the async method `m`; an effect without `.timeout(..)`: it runs as long as it needs |
| `sync: true`, merge strategies | `#[cell(shared)]`; methods merge by replay (see the sync table) |
| `onPersist`, `onRestore` | `#[cell(save = f, restore = f)]` |
| the dev shape check (`<appId>:__shapes` stamps: a stored field the declaration dropped or retyped refuses a dev boot and is dropped with a warning in production; a field a method wrote off its type restored as the default) | built in: a saved field the cell no longer declares is kept in every save and said once; one its type can't read refuses the boot in every build, naming the cell and field, the file kept; bump `version` (with `migrate`) to change the shape; a method can't write a field off its type (Rust's types); `ax migrations <app>` lists each cell's stored version and its drift ([persistence](../persistence/README.md#changing-the-shape)) |
| `retired cells`, `am persist --drop` | `#[cell(retire = ["old"])]` |
| `worker: true` | not needed: every cell is native code on its own lock, so a slow method stalls only its own cell. Heavy work goes to `aio::effect::off_thread(key, f, input)` in an effect (a worker thread; in a browser a Web Worker), stopped when the effect ends (`aio::effect::cancelled()` in `f`; in a page at once); code that can't check runs in `aio::effect::off_process(key, f, input)` (a process of the app's binary), killed at once ([performance](../performance.md#6-keep-methods-short-heavy-work-off-the-thread)) |
| `workerRespawn` | built in: a panic in a method or `off_thread` work refuses that call, and the cell serves the next one from its last committed state, with no respawn to wait for and no crash loop to cap |
| `bindCell`, `composeCells` | `aio::client!(Cell, name)`; one cell holding others as fields (`#[aio_cell]` in a port) |

Keep aio's method names, also one `Handle` has itself (`start`, `state`,
`call`, `travel`, `pause`, `store`, `listen`, `events`…): `pub fn
start(..)` is `start` on the wire, in the log (so aio's journal replays)
and to `am dispatch cad.start`, and views call it `act!(start(..))`. Only
on a handle it is `h.start_(..)`, with a `_`: `h.start()` is the handle's
own ([naming](../state/cells.md#naming)).

#### Arguments on the wire

A method's arguments are a JSON array on the wire, one item per
argument, as in aio. An aio method taking one object is called with
`[{"name": .., "email": ..}]`: by aio's pages, `am dispatch`, aio's
journal (replayed at the port's first boot) and other apps. Port it as
one `#[data]` argument with aio's field names, and every one of them
still fits; split into `create(name, email, note)`, it takes
`["Ada", "ada@x.io", null]` and refuses theirs. A field aio may leave out
is an `Option`.

```rust
use aio::prelude::*;

#[data]
#[derive(Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewContact {
    pub name: String,
    pub email: String,
    pub note: Option<String>,
}

#[cell(id = "contacts")]
pub struct Contacts {
    pub people: Vec<NewContact>,
}

#[methods]
impl Contacts {
    pub fn create(&mut self, c: NewContact) {
        self.people.push(c);
    }
}

# fn main() {
let h = Handle::<Contacts>::memory();
// What an aio page sends for `contacts.create({ name, email })`.
h.call("create", serde_json::json!([{ "name": "Ada", "email": "ada@x.io" }])).unwrap();
assert_eq!(h.state().people[0].note, None);
# }
```

### Async, effects, schedules

| aio | aio-rs |
|---|---|
| `async save(s) { s.x = ..; await io(); s.y = .. }` | `pub async fn save(&mut self, ..) -> Result<R>` with `let v: T = io().await;` anywhere a statement goes (split into atomic steps) |
| `await cell.method()` (the async method's value or throw) | `h.method(..)?.await` ([`aio::Answer`](../state/effects.md#async-methods)) |
| `s.$do(effect)` | `cx.run(Effect::new("key", move \|h\| async move { .. h.done(v) }))` |
| `concurrency: "newest" / "first" / "queue"` on a method | `#[mode(newest)]` / `#[mode(first)]` (the second caller shares the first's answer) / the default (`#[mode(queue)]`) |
| an async method without `concurrency` (aio runs overlapping calls side by side) | `#[mode(parallel)]`: aio-rs's default queues them |
| `concurrency` of an effect | `.mode(Mode::Newest / First / Queue / Parallel)` |
| `effectTimeoutMs` | `[perf] call_ceiling` (ms); `#[long]` lifts it |
| `cancelOn: { m: ["self", "cell:stop"] }`, `s.$signal` | `#[mode(newest)]` on `m` (`"self"`); `cx.abort("m")` in `stop` (each other method named); the walk or loop under the await: `aio::effect::blocking(key, \|cancel\| ..)`, checking `cancel.cancelled()` as aio checked `$signal.aborted` |
| `ttl` | `#[ttl("1m")]` (a span, or ms) |
| `Date.now()`, `crypto.randomUUID()`, `Math.random()` in a method | `cx.now()`, `cx.id()`, `cx.rand()` |
| `schedules: { every: "5m" }`, `schedule.every` | `#[every("5m")]`, `cx.every(..)` |
| `schedule.cron` | `#[cron("0 9 * * 1")]`, `cx.cron(..)`: UTC as in aio (`[app] tz = "local"` reads local time) |
| `schedule.after`, a debounce | `cx.after(key, ms, method, args)` (the same key replaces); another cell's: `cx.on::<Other>().after(..)` |
| `transaction: true` / `{ serialize: true }`, `s.$commit()`, `s.$live` | `#[cell(transaction)]` / `transaction(serialize)`, `cx.commit()`, `cx.live_state::<Self>()`. aio's spinner idiom (`s.scanning = true; s.$commit()` before a long await, under `transaction` so a cancelled call writes nothing) needs none of them: an async method's part before its first await commits at once, and an aborted or superseded call's later steps are refused |
| `schedule.backoff` / `poll` | `cx.backoff(key, attempt, aio::Backoff::from(ms), ..)` |
| `notify()`, `appIcon()` | `cx.tell(aio::tell::Tell::notify(..))`, `cx.tell(Tell::Icon { window, tray, tooltip, fps })` |
| `onChange`, `useResource` | `h.on_change(..)`, `aio::kit::use_held` |

### Sync, access, server code

| aio | aio-rs |
|---|---|
| `shared` cells, the server broadcast | `#[cell(shared)]` |
| `visible` / `visible.forUser` | `#[cell(visible = f)]`, `fn(&Self, &By)` or `fn(&Self, &Caller)` |
| server-only fields (a read on the client throws) | `#[server] pub f: Hidden<T>` on a shared cell (a read on a copy panics) |
| `access` per method | `#[client]`, `#[client(role = "admin", allow = f)]` |
| no `access` (aio: every client may call it) | `#[methods(client)]` on the impl: every method, as in aio; or `#[client]` on each method a synced copy, a peer, an aio page or `am dispatch` calls: without it the server refuses them (`not a #[client] method`); the app's own window and `ax call` need none |
| optimistic calls, `useOptimistic` | built in: copies predict; `#[client(predict = false)]` to wait; `use_optimistic(base, apply)` for any other value |
| CRDT strategies (`counter`, `set-add`, `text`) | methods merge by replay; `aio::merge::text3` for prose; `remote.merge(field, Merge::..)` shows a field merged while a call waits |
| `serverFns`, `serverFn("pay").charge(..)` | `aio::fns::ServerFn` + `Http::server_fn`, `remote.run(F, args)` |
| `routes`, `route()` | `aio::http::Http`, `Route::get(..)` |
| `peer()` | `aio::peer::Peer::find(..)` |
| `app.blobs` | `aio::blobs::Blobs` |
| `createDB` | `aio::db::Db` |
| `vitals`, `budgets` | `[vitals]`, `[perf]`, `[budgets]` in `aio.toml` |

### Components, signals, hooks

| aio (AIR, TSX) | aio-rs (`aio::ui`, RSX) |
|---|---|
| `function Row(props) { return <li>..</li> }` | `#[component] fn Row(name: String) -> View { rsx! { li { .. } } }` |
| `<li class="row" data-t="x">{name}</li>` | `li { class: "row", "data-t": "x", "{name}" }` |
| `{items.map(i => <Row key={i.id} .. />)}` | `for i in items.get() { Row { key: "{i.id}", .. } }` (`key:` required) |
| `{cond && <X />}`, `cond ? <A/> : <B/>` | `if cond.get() { X {} }`, `if cond.get() { A {} } else { B {} }` |
| `onClick={() => ..}` | `onclick: move \|_\| ..` |
| reading `todo.items` in a render | `part(\|t\| &t.items)`, a handle read in a hole of `rsx!`: `.get()`, `.with(\|v\| ..)`, `"{p}"` (after `aio::client!(Todo, todo)`); unlike AIR, the body runs once |
| calling `todo.add(x)` from a handler | `todo().add(x)`, a call through the views' door that gives the method's `Result` (aio's rejected promise); `act!(add(x))` logs a refusal and gives `None` |
| reading the whole cell | `todo()`: in handlers only |
| `signal(v)` at module level | `static S: Global<T> = Global::new(\|\| v);` |
| `useLocal(v)` | `signal(\|\| v)` |
| `computed(..)` | `memo(..)` |
| `effect(..)` | `effect(..)` |
| `onMount`, `onCleanup`, `onUnmount` | `once`, `on_cleanup` |
| `afterRender(() => el.scrollIntoView(..))` | `"data-aio-reveal"` on the row, or `onmounted` + `MountedData::scroll_to` |
| `memo(Component)` | nothing: a body runs once; a prop that follows is a `Prop<T>` |
| `batch(..)` | nothing: a handler's writes reach the page in one flush |
| `useVirtualList` | `aio::kit::VirtualList`, `aio::kit::window` |
| `useForm`, `useFieldArray` | `aio::kit::use_form`, `use_field_array`, `move_item`; a form with a `schema`: `use_form_schema` and a `Schema` ([forms](../ui/forms.md#a-schema)) |
| `useForm(.., { schema })` with a Zod, Valibot or ArkType object | export it (`z.toJSONSchema`, `toJsonSchema`, `t.toJsonSchema()`, with the [message exports](../ui/forms.md#the-librarys-own-messages)) and read it unchanged: `Schema::<T, O>::json(include_str!(..))`; each `.refine` / `.transform` a typed step: `.before`, `.after`, `.check`, `.then` ([code rules](../ui/forms.md#code-rules-refine-and-transform)) |
| `field.dirty` | `form.changed(field!(name))` (`form.edited(name)`: it was edited at all) |
| Zod's `.email()`, `.url()`, `.regex(/…/)` in a form | `text().email(msg)`, `.url(msg)`, `.pattern("…", msg)`: aio's own regex, as written |
| `useRoute`, `navigate`, `<Route>`, `<Outlet>`, `<Link>` | `aio::routes!`, `aio::router!()`: `here()`, `go`, `Route`, `Outlet`, `Link` ([routing](../ui/routing.md)) |
| `useHead`, `collectHead` | `aio::head::use_head` (`aio_shell::page::use_head` re-exports it) |
| `useUser`, `<SignIn>` | `aio::kit::use_user()`, `aio::kit::SignIn` |
| `ErrorBoundary` | `ErrorBoundary { fallback: \|e: String\| rsx! { .. }, .. }` |
| `aio/ui`: `Alert` `Avatar` `Breadcrumb` `Button` `Card` `Checkbox` `Confirm` `ConfirmButton` `EmptyState` `Field` `Input` `Markdown` `Menu` `Modal` `Pagination` `Progress` `RadioGroup` `Row` `Select` `Skeleton` `Spinner` `Stack` `Switch` `Table` `Tabs` `Textarea` `ToastHost` `toast` `Tooltip` `ZoomPan` `fitView` `zoomAt` | `aio::kit`, the same names (`fit_view`, `zoom_at`) ([kit](../ui/kit.md)) |
| `UI_CSS`, `UiStyles`, `css`, `collectCss`, `cx` | `aio::kit::CSS`, `aio::kit::UiStyles { hue }`, `aio::ui::css`, `collect_css`, `aio::use_css!`, `aio::ui::cx(&[("on", cond)])` |
| `guestPreload` | built in: `aio::kit::Browser` loads aio-shell's guest script |
| aio's theme, `ui.theme`, `ui.hue`, `ui.layout` | `aio::kit::theme_css(hue)` (`"tokens"`: the kit's controls, plain elements untouched), `aio::kit::theme::LOOK` after it (`"full"`), `--aio-*` tokens, `[ui]` ([theming](../ui/theming.md)) |
| CSS files, `build.css` | `aio::use_css!(dark, &theme; "assets/style.css")`, `[build] css` |
| `<Transition>`, `useSpring` | `aio::kit::Transition`, `use_spring` |
| `island`, `reactIsland`, `<Browser>` | `aio::kit::WebIsland` (`Island::js`, `Island::react`), `aio::kit::Browser` |

### The rest of `aio/air`

| aio | aio-rs |
|---|---|
| `h`, `Fragment` | `rsx!`, or `h(tag)` and `comp(C, props)` without it ([views](../ui/views.md#without-rsx)); `Fragment {}` |
| `mount`, `hydrate`, `page` | `aio_shell::run(App, ..)` (the window), `aio::web::launch(App)` (the web build) |
| `renderToString`, `renderToStream` | `Http::painted(App)` paints and streams each navigation ([views](../ui/views.md#server-rendering-and-hydration)); `air::ssr::render_to_string`, `air::ssr::stream`; `ax preview <app> <component> --html` |
| `Show`, `Suspense`, `lazy` | `if`; `Suspense { fallback, .. }` with `resource(..).suspend()?`; `lazy(() => import(…))` is `aio::lazy!(view)` in a `Defer` (a web build fetches the view's code when it first shows) |
| `Defer` | `aio::kit::Defer` |
| `Portal` | `aio::kit::Portal`, `PortalHost` |
| `NavLink`, `Redirect`, `routePath`, `routeSearch`, `useNavigate` | from `aio::router!()`: `Link`, `Redirect`, `here()`, `params()`, `go(..)` |
| `TransitionGroup`, `fade`, `scale`, `slide` | `aio::kit::TransitionGroup`, `Motion` |
| `createContext`, `useContext`, `useContextSelector` | `provide(\|\| v)`, `context::<T>()`; `aio::kit::use_context_select` |
| `useSignal`, `untrack`, `trackedMemo` | `signal`; `s.get_untracked()`; `TrackedMemo` (or `part(..)` / `name_at(..)`) |
| `useRef` | `signal`, or `onmounted` for an element |
| `useId` | `aio::kit::use_id(prefix)` |
| `useInterval`, `useRaf` | `aio::kit::use_interval`, `use_frame` |
| `onWindowEvent`, `useDimensions` | `aio::kit::use_window_event(WindowEvent::Resize, ..)` |
| `onBackButton` | `aio::kit::use_back_button` |
| `useProjection` | `aio::client!(Cell, name, name_at)`: `name_at(\|c\| value)` |
| `useAio` | `act!(..)`, `aio::call!(door, m(..))` |
| `useConnected`, `isConnectionDegraded` | `use_status()`; `aio::kit::ConnectionStatus` |
| `useResource`, `resource` | `aio::kit::use_held`, or an effect writing the result into the cell |
| `on`, `watch` | `h.on_change(..)`, `h.listen(..)`; in a view `use_effect` |
| `useState`, `useMemo`, `useEffect`, `useCallback` (React names) | `use_signal`, `use_memo`, `use_effect`; a closure (no `useCallback` needed) |
| `useTimeTravel` | `use_time_travel()` + `aio::kit::TimeTravelPanel` ([time travel](../debugging/time-travel.md)) |
| `bindInput` | `value: "{v}", oninput: ..`, or `aio::kit::use_form` |
| `signOut` | `aio::auth::client::Client::logout` |
| `appVersion` | `aio::app_version!()` |
| `nativeFetch` | `aio::capabilities::agent(..)` (feature `outbound`), held to `[capabilities] network` |
| `print` | `aio_shell::page::print()` (the window's Ctrl+P too) |
| `__aioWindow` (`minimize`, `maximize`, `close`), `__aioShell.clearPartition` | `aio_shell::page::minimize()`, `maximize()`, `close()`, `hide()`, `show()`; `aio_shell::clear_partition(name)` |
| `requestNotificationPermission` | not needed: `cx.tell(Tell::notify(..))` asks the OS |
| `connectAioDevTools`, `connectReduxDevTools`, `setDevMode` | `ax components`, `ax events`, `ax ui`; a debug build is dev mode |

### Other exports of `aio`

| aio | aio-rs |
|---|---|
| `call` | `aio::call!(door, method(..))` |
| `self("tick")` | a method calls its own cell's method directly, or `cx.after(key, ms, "tick", args)` |
| `own` | `h.own(key, Some(Box::new(res)))` (`Door::own`): kept under its key, the one it replaces dropped; `None` drops it |
| `blocking`, `blocking.cancel` | `aio::effect::blocking(key, \|cancel\| ..)` inside an effect, `aio::effect::cancel_blocking(key)` |
| `spawn`, `runCommand` (`aio/server`) | `aio::process::Command::new(p).args(..).on_line(f)`, `.spawn()` (a `Child`: `write`, `close_stdin`, `pause`, `resume`, `kill`, `wait`) or `.run(timeout)`; aborting the effect kills the tree |
| `isCellWorker` | not needed: no code runs in a cell's own isolate; `aio::effect::cancelled()` tells `off_thread` work it was given up |
| `table`, `pk`, `integer`, `text`, `real`, `ref` | `#[table("name")]` on a `Vec`/map field of `#[data]` rows; columns are the row's Rust types |
| `bytes`, `count`, `dur` (formatting) | `aio::fmt::bytes`, `aio::fmt::count`, `aio::fmt::dur` |
| `serverUser`, `serverRequest` | `cx.by()`, `cx.role()` in a method; the request in a route or server function |
| `serverAuth`, `createAuthClient`, `authClient` | `[accounts]`; `aio::auth::client::Client` |
| `serverImport`, `aio/server-only`, `aio/client-only` | `#[cfg(..)]` and Cargo features: server code isn't in the web build ([dev](../build/dev.md)) |
| `degraded`, `degradedReport` | `aio::health::part(name)`, `aio::health::degraded()` |
| `errorCode`, `errorSummary` | `Rejected::code`, `Rejected::why` |
| `log` | `aio::info!`, `aio::warn!`, … ([errors](../debugging/errors.md#logs)) |
| `dur` | `aio::fmt::dur` |
| `aio.stop()`, `aio.restart()` | `aio::lifecycle::ask_stop()`, `aio::lifecycle::ask_restart()` |
| `sleep`, `until` (`UntilTimeoutError`), `race` | `aio::time::sleep` (in a view `aio::ui::clock::sleep`); `h.until(timeout, \|s\| ..)` (its timeout an `Err`); `tokio::select!` |
| `AioError` | `aio::Rejected` (`code`, `why`), `aio::Error`; its call's id in the log (`aio::log::call_id()`) |
| `generateTotpSecret`, `totpUri`, `verifyTotp` | `aio::auth::totp::secret()`, `aio::auth::totp::uri(..)`, `aio::auth::totp::accept(..)` |
| `UserStore` (`app.auth` headless) | `aio::auth::Auth` (`create`, `verify`, `set_password`, `unlock`, TOTP; `Auth::memory(policy)` in tests) |
| `JSX` | not needed: `rsx!` checks elements and attributes as it builds |
| `openExternal` (`aio/server`) | `aio_shell::os::open_url(url)`, `aio_shell::os::open_path(path)`, `reveal(path)`; a cell or view calling them needs `aio-shell` in the library's `[dependencies]` too ([a desktop app](../examples/desktop-app.md)) |
| `pickFile`, `pickDirectory`, `pickSave` | `aio_shell::page::pick(&Pick)` (`pick_many`; `Pick { folder: true, .. }`), `aio_shell::page::save(&Save)` |
| `serveFile` | `aio::http::serve_file(&req, path, content_type)` (ranges, etags); a folder: `Http::dir(prefix, dir)` |
| `parseCookies`, `serializeCookie` | `aio::http::parse_cookies(&headers)`, `aio::http::set_cookie(name, value, &CookieOpts)` |
| `emitChunk` | `cx.part(piece)` in a method (the caller's `Remote::stream`); `aio::fns::Chunks::send` in a server function |
| `peerHello` | `remote.hello()` (`aio::sync::Hello`: the server's app id and version, its aio-rs, the user it calls as); a server sees each client's in `ax clients <app>` |
| `connectCli`, `connectCliUDS` | `aio::Source::connect` / `aio::sync::Remote::connect(addr, token, user)`, or `mode = "client"`; on this machine `aio::peer::Peer::find(app, user)` (no port, no key; `.cell::<T>()`, a typed copy, needs aio-rs's feature `peer`, which `server` has): aio's one binary that is the server and its commands is [one binary, two roles](../clients/cli-apps.md#one-binary-two-roles) |
| `openBlobStore` | `aio::blobs::Blobs::of(&dirs)` |
| `appDirs`, `resolveHome`, `homeWasRequested` | `aio::paths::app_dirs()`, `aio::paths::plan(..)`, `aio::paths::Ask::parse(&args)` (`home`, `profile`, `instance`) |
| `initSchema`, `loadTables`, `syncTables`, `DEFAULT_PRAGMAS` | built in: `#[table]` fields are made, loaded and written by the boot and each commit; `aio::db::PRAGMAS`, `[data] pragmas` |
| `disconnectReduxDevTools` | `aio::kit::redux_devtools(false)` (`true` connects again); only a dev build carries the bridge |
| `VERSION` | `aio::VERSION` |
| `notify`, `appIcon` | `cx.tell(aio::tell::Tell::notify(..))`, `Tell::Icon { .. }` |
| `route`, `serverFn`, `serverFns`, `schedule` | see the tables above |
| `aio/updates` (`updates` cell) | `aio::update::Updates` |
| `aio/feedback` (`feedback` cell) | `aio::feedback::Feedback`, `aio::feedback::cell()` |
| `aio/cli` (`EXIT`, `fail`, `parseCli`) | `aio::cli` (`OK`, `ERROR`, `USAGE`, `fail`, `Spec`, `parse`; typed flags: `#[derive(Options)]`) ([CLI apps](../clients/cli-apps.md)) |
| `args`, `helpText` (`aio/cli`) | `aio::cli::args(&spec)`, `aio::cli::parse(&spec, argv)`; `Spec::help(text)`, printed for `--help` |
| `prompt`, `confirm`, `password`, `select`, `readLine`, `NoTerminalError`, `InputClosedError` | `aio::cli::Prompt` (`ask`, `confirm`, `password`, `select`; `Prompt::std()`), its `Err` saying no terminal or a closed stdin |
| `progress`, `spinner`, `table`, `watch` | `aio::cli::Progress::new`, `aio::cli::Spinner::new` (stderr), `aio::cli::table(&columns, rows, style)`, `aio::cli::watch(now, listen, render)` |
| `style`, `styleWith`, `plainWidth`, `defaultIO`, `CliExit` | `aio::cli::Style::stdout()`, `Style { color }`, `aio::cli::width(s)`; in tests `aio::testing::TestIo` (its `run` returns the exit code) |
| `aio/db` (`DB`, `createDB`, `reactiveDB`) | `aio::db::Db`, live queries ([SQL](../persistence/sql.md)) |
| `aio/sync` (HLC, `mergeField`, `rebase`, `compactSyncOps`) | internal: `aio::merge` for app merges; aio's ops are read by `compat` |
| `normalizeSyncConfig`, `SyncStatus`, `SyncStats`, `SyncConflict` | not needed: `#[cell(shared)]`, checked as it builds; `aio::Status` (`Remote::status()`), `aio::sync::Synced` (`Remote::on_sync`), `aio::merge::Conflict` (`Remote::on_conflict`) |
| `aio/extras` (`teachMessage`, `checkCells`, `deepFreeze`) | `aio::report::teach`; `ax lint`; not needed |
| `instances`, `readLock`, `resolveAppId` (`aio/extras`) | `ax apps` (every running app), `aio::paths::running(&data)` and its `health.json`; `[app] id` (`aio::config!()`) |
| `teachableError`, `createSliceSelector`, `markAsync`, `isScheduleEffect` | `aio::Rejected::new` with the fix in its words; `#[derived]`; not needed (`async fn` is in the type); `aio::testing::AskedFor::is_schedule()` |
| `aio/log` (`AioLogger`, `getLogger`, `setLogger`) | `aio::log::Sink`, `aio::log::sink()`, `aio::log::set_sink(Some(f))` |
| `aio/build` (`compileArgs`, `assetIncludes`, `scanCapabilities`), `aio/build-all` (`buildAll`, `TARGETS`) | `ax build` (`[build] targets` × `platforms`, `--list`); `[build] assets`; `[capabilities]` |
| `aio/ship` (`shipApp`, `buildShipManifest`, `generateSigningKey`, `verifyShipManifest`, `withPatches`, `githubWorkflow`) | `ax release` (signs, writes the manifest; `--patch-from`, `--workflow`), `ax keygen`; the app's updater checks the manifest |
| `aio/dev-android`, `aio/android-install` (`pickDevice`, `pickApk`, `staleApkRefusal`), `aio/electron-install` | `ax dev --android`; `ax install <app> --android` (`--device`, `--emulator`, `--apk`; refuses an APK older than its sources); `ax setup` |
| `aio/am` (`unknownCommandLine`), `aio/amui`, `aio/doctor` (`runDoctor`) | `ax` (an unknown verb: its likely one, exit 2), `ax ui`, `ax doctor` |
| `aio/aiol` (`lintProject`, `printReport`) | the compiler, and `ax lint [--json] [--fix]` |
| `aio/state-core` (`getCellSignal`, `getStateSignal`, `send`, `setTransport`, `handleMessage`, `ready`) | aio-rs's JS client (`/__aio/client.js`, `aio-rs-client`: `connect`, `cell.select`, `cell.get`, `cell.call`, `cell.ready`), its React and Solid bindings, `ax tsgen` ([JS client](../clients/js.md)) |
| `aio/jsx-runtime` | not needed: views are `rsx!` |
| `aio/air/compat` (React's hook spellings on AIR) | real React in an `Island::react`, its props and events typed both ways, the cells through `aio-rs-client/react` (`useCell`, `useCall`, `useStatus`); or the hooks' `rsx!` forms ([islands](../ui/islands.md#coming-from-aios-react-compat)) |

### JavaScript's numbers

Output a TS app built from numbers (an SVG path, a label, a file) stays
byte-identical with `aio::compat::js`, where Rust's `{:.1}` would differ
(a tie to even, `-0.0`, no exponent from 1e21):

| aio (TS) | aio-rs |
|---|---|
| `x.toFixed(d)` | `aio::compat::js::to_fixed(x, d)` |
| `Math.round(x)` | `aio::compat::js::round(x)` |
| `String(x)`, `` `${x}` `` | `aio::compat::js::number(x)` |

### Keys

| aio | aio-rs |
|---|---|
| `onGlobalKey("mod+k", f)` | `aio::kit::use_global_key("mod+k", f)` under `GlobalKeys` |
| a window keydown listener in capture mode | `use_key_claim("Tab", f)` |
| `REPEATABLE_KEYS` | built in: only movement repeats; `Chord::repeating(true)` |
| `e.preventDefault()` on arrows, Tab, Space | `e.prevent_default()` in `onkeydown` (desktop window, web build), or `"data-aio-prevent": "ArrowUp ArrowDown Tab Space"` on the element (everywhere) |
| `e.preventDefault()` on `pointerdown`, `wheel`, `contextmenu` | `"data-aio-prevent": "pointerdown wheel contextmenu"` on the element |
| `el.setPointerCapture(e.pointerId)` on a press | `"data-aio-capture": true` on the element |
| `form.requestSubmit()` on Enter | built in (`page::ENTER`) |
| keys held while a dialog opens | not needed: calls are synchronous |

### Tests

| aio | aio-rs |
|---|---|
| `testCell(cell, name, t => t.send.add(..))` | `#[test]` + `Handle::<C>::memory()`, `h.add(..)` |
| `t.expect.state(s => ..)` | `assert!(..h.state()..)` |
| `bootCells`, `advance(ms)` | `TestCells::new()`, `t.advance(Duration::from_millis(ms))`, `t.settle()` |
| `testUI(App, ..)`, `ui.SaveButton.click()` | `TestUi::new(App)`, `ui.click("SaveButton")` |
| `ui.expectCell(todo, ..)` | `HANDLE.read_untracked().state()` or `ui.expect_cell(&todo::Ui, ..)` |
| `testServer`, `testMultiClient` | `TestServer`, `Sim` |
| `cassette`, `stub` | `aio::cassette::Cassette` |
| `testComponent(C, props)` | `aio::testing::Mount::default().component(C, props)`; `ax preview <app> <component>` |
| `testBrowser`, `findChromium` | `aio::testing::TestBrowser` |
| `testPageFetch` | `TestServer::page()` |
| `totpCode` | `aio::testing::totp_code` |
| `uiNames`, `uiRects`, `generateUITypes`, `testGen` | `ui.names()`, `ui.handles()`, `ui.rect(t)`; `ax surface <app> --names`, `--rects`; `ax testgen <app>` writes the typed table (the running window, or the root view in a test); a name that matches nothing fails at once, listing what is there |
| `smoke`, `testApps` | `aio::testing::smoke(bundle)`, `ax smoke`; `aio::testing::TestApps` |
| `crashWorker` | a method or `off_thread` `fn` that panics (`panic!` under a test flag): the call is refused and the cell serves the next ([performance](../performance.md#6-keep-methods-short-heavy-work-off-the-thread)) |
| `freePort` | bind `127.0.0.1:0` |
| `createCassette` | `aio::cassette::Cassette::record(path)`, `::replay(text)`, `::open(path)` |
| `setDocument`, `ensureAppDirs`, `registerAppDirs` | not needed: `TestUi` draws on air's own page; a test's dirs are its test world's (`aio::paths::app_dirs()`), made private by `AppDirs::at` |
| `deno test` | `ax test <app>` (`cargo test`); the tests get `aio::testing` from `[dev-dependencies] aio = { …, features = ["testing"] }` |

### Build, release, CLI

| aio `am` | aio-rs `ax` |
|---|---|
| `am dev` | `ax dev <app>` (edits hot-patch in) |
| `am build`, `am compile` | `ax build <app>` (`--deb`, `--appimage`, `--windows`, `--android`, `--web`) |
| `am release`, `am publish`, signing keys | `ax keygen <app>`, `ax release <app>` ([release](../build/release.md)) |
| `run.sh` / `run.ps1` (`curl … \| sh -s owner/repo`) | `ax run owner/repo` (shown and asked first, one commit; [ax](../clients/ax.md#ax-run)) |
| an `ios-client` project | `ax build <app> --ios` ([targets](../build/targets.md#ios)) |
| a `server-app` target (with its systemd unit) | `mode = "client-server"`, `ui = "browser"`, kind `cli`: one binary with its web build as its page, and its supervisor files; supervised it serves with no window ([targets](../build/targets.md#a-server-with-its-own-page-aios-server-app)) |
| `am build` flags | `--compile`, `--electron`: not needed (always native; `desktop` is the default kind); `--cli`, `--service`: kind `cli` (a server's gets its supervisor files); `--remote`: `mode = "client"`; `--android-dev-url`: `ax dev --android`; `--analyze`: `ax build --sizes`; `--entry`, `--src`, `--display-name`: a `[build] targets` entry's `bin`, `title`; `--platform`: `--platforms`; `--channel-dir`: `ax release --dir`; `--github`, `--no-pages`: `ax release --workflow` (`--pages`); `--allow-server-only`, `--build-spec`, `--print-install-*`: not needed (server code is `cfg`-gated; `aio.toml` is built in; `ax install`, `ax data` own the paths) |
| `build.targets`, `--platforms` | `[build] targets`, `[build] platforms` ([targets](../build/targets.md)) |
| the `updates` cell, `canApply` | `aio::update::Updates`, `aio::update::can_apply` |

`am` verb by verb:

| `am` | `ax` |
|---|---|
| `start`, `stop`, `kill`, `restart`, `status` | the same |
| `watch` | `ax dev <app>` (edits patch in or restart it) |
| `instances` | `ax apps`, `ax status <app>` |
| `state`, `expect`, `snapshot`, `migrations`, `replay`, `record`, `timetravel` | the same |
| `timeline`, `actions` | `ax timeline <app> [cell]` (a stopped app's too), `ax events`, `ax timetravel` |
| `dispatch` | `ax call <app> <cell> <method> [arg…]` (`--as user` as a user; the operator's own door otherwise) |
| `persist`, `persist --drop` | `ax persist <app>` (what a coalesced run holds, written now), `--drop <cell>`; or `#[cell(retire = [..])]` |
| `ui`, `open`, `data`, `config`, `backup`, `restore`, `report`, `clients` | the same |
| `client <index>` | `ax components <app>` |
| `surface`, `trigger`, `shot`, `eval`, `preview`, `peer`, `feedback` | the same |
| `where`, `check` | none: `cargo build` checks every build; which code runs where is `#[cfg]` ([dev](../build/dev.md)) |
| `migrate`, `migrate --from=<v>`, `migrate --tests` | `ax lint <app> --from [<v>]` (left out: the app's pin), `--tests`: what aio-rs changed after it that the app still uses, each with its fix and page, exit 1 while any is left; `--fix` rewrites what is mechanical (aio's `aiol --safe-fix`) and leaves a TODO line at the rest, `--fix --dry` shows the diff first; `ax pin <app> <v>` does it as it moves ([0.5 → 0.6](0.5-to-0.6.md)) |
| `fix`, `link` | `ax lint --fix` (aio-rs's own layout upgrades), `ax doctor --harden`; no `dep/aio` symlink |
| `testgen` | `ax testgen <app>`: a Rust name table, a renamed element a compile error; with the app not running, its root view rendered in a test, as `am testgen` renders headlessly |
| `sql`, `tables`, `schedules`, `logs`, `errors`, `metrics`, `heap`, `cost`, `health`, `doctor` | the same |
| `top` | `ax top <app> [secs]` |
| `discover`, `profile`, `pair`, `pin`, `auth`, `trust` | the same (`ax pair <app>`: aio's fresh PIN; `ax pin`: aio's framework version) |
| `create`, `build`, `dev`, `lab`, `theme`, `prune`, `remove`, `installed`, `version`, `agent`, `help` | the same |
| `compile` | `ax build <app>` |
| `publish` | `ax keygen <app>`, `ax release <app>` |
| `add cell`, `add server` | `ax add <app> cell <name>`, `ax add <app> server <name>` (and `page <name>`): written and wired in |
| `upgrade <app>` | `ax install <app>`; `ax update <app>` for a signed release |
| `upgrade` (am itself), `uninstall` | rebuild or remove `ax` the way it was installed ([setup](../basics/setup.md)) |

`am` flags with another `ax` form (the rest are spelled the same):

| `am` | `ax` |
|---|---|
| `logs --lines N`, `errors --lines N`, `timeline --lines N` | `--last N` |
| `logs --filter w` | `ax logs <app> w` (a word) |
| `state --offline`, `--app=X` | none needed: a stopped app's stored state is read; the app is the first word (`--app` on every verb) |
| `state --wait=N` (print every N s) | `ax state <app> <cell> --watch` (a line at each change) |
| `state --prod` (the read-only client view) | none needed: a release build's door (`ax start`'s or an installed app's) answers as a client; per user, `--as <user>` |
| `state --ui [user]` (the client view of a user) | `ax state <app> <cell> --as <user>` |
| `create --dir d`, `--client`, `--jsr`, `--mirror` | `ax create <dir>`; `[app] mode` in its `aio.toml`; none (an app takes aio-rs from crates.io: `--aio-version`, `--aio <checkout>`) |
| `dev --client=…`, `ui --client` | `[app] mode`, the launch flag `--client=window\|browser\|server-only`; `ax ui --window\|--browser` |
| `build --all-platforms` | `ax build <app> --platforms all` |
| `backup --force`, `snapshot --force` | none needed: both are safe while the app runs |
| `preview --export=Name`, `--props=JSON` | `ax preview <app> <path::Name> [props]` (props as Rust fields) |
| `surface --path p`, `shot --out f`, `cost --cell c` | a word: `ax surface <app> p`, `ax shot <app> f`, `ax cost <app> c` |
| `kill --port n` | `ax kill --port n` (`ax kill --stale`: every app no verb reaches, no port needed) |
| `pin --latest` | `ax pin <app> latest` |
| `agent --task`, `lab --version`, `tables --tables` | `ax agent [section]`; `ax lab <app> <os> --os-version v`; `ax tables <app>` |

Typed from habit, each is refused with its `ax` form ([how the command
line is read](../clients/ax.md#how-the-command-line-is-read)).

`ax` has these without an `am` twin: `keygen`, `release`, `update`, `smoke`,
`install`, `lint`, `test`, `events`, `call`, `components`, `adopt`,
`import`, `runtime`, `setup`.

Every verb: [ax](../clients/ax.md).

## 3. A worked example

A list of contacts with a keyboard cursor and a filter, as aio apps write
it: a persisted cell with a cursor, a memoized filtered list, a windowed
view and a held-arrow binding.

### aio

```ts
// src/cell/contacts.ts
import { cell, createSelector } from "aio";

export interface Person { id: number; name: string; email: string }

export const contacts = cell("contacts", {
  version: 2,
  persist: true,
  state: { people: [] as Person[], filter: "", activeIndex: 0, nextId: 1 },
  methods: {
    add(s, name: string, email: string) {
      if (!name.trim()) throw new Error("a name, please");
      s.people.push({ id: s.nextId++, name, email });
    },
    setFilter(s, text: string) {
      s.filter = text;
      s.activeIndex = 0;
    },
    moveDown(s, max: number) {
      s.activeIndex = Math.min(Math.max(0, max - 1), s.activeIndex + 1);
    },
    moveUp(s) {
      s.activeIndex = Math.max(0, s.activeIndex - 1);
    },
  },
  selectors: {
    // Recomputed only when people or filter change: a cursor step reuses it.
    shown: createSelector(
      (s) => s.people,
      (s) => s.filter,
      (people, filter) =>
        people.filter((p) => p.name.toLowerCase().includes(filter.toLowerCase())),
    ),
  },
});
```

```tsx
// src/ui/ContactList.tsx
import { afterRender, onGlobalKey } from "aio/air";
import { contacts } from "../cell/contacts.ts";

const SHOWN = 40;

function Row({ p, active }: { p: Person; active: boolean }) {
  return (
    <li id={`c-${p.id}`} data-cursor={active || undefined}>
      {p.name} <span class="email">{p.email}</span>
    </li>
  );
}

export function ContactList() {
  const rows = contacts.shown();
  const active = Math.min(contacts.activeIndex, Math.max(0, rows.length - 1));
  onGlobalKey("ArrowDown", () => contacts.moveDown(rows.length));
  onGlobalKey("ArrowUp", () => contacts.moveUp());
  afterRender(() =>
    document.getElementById(`c-${rows[active]?.id}`)
      ?.scrollIntoView({ block: "nearest", behavior: "auto" })
  );
  const from = Math.max(0, active - SHOWN / 2);
  return (
    <ul t="contacts">
      {rows.slice(from, from + SHOWN).map((p, i) => (
        <Row key={p.id} p={p} active={from + i === active} />
      ))}
    </ul>
  );
}
```

The app ran with aio's default `persistDebounceMs` (100 ms), so the cursor's
steps were written at most ten times a second.

### aio-rs

The cell. Field names stay aio's on disk (`camelCase`), the id and version
stay aio's, `nextId` starts at 1 (`#[default(1)]`), `moveDown` stays a method, and the cursor methods are
`#[coalesce]` (aio's debounced writes). `createSelector` over `people` and
`filter` becomes `#[derived(reads = [people, filter])]`.

```rust
use aio::prelude::*;
use std::sync::Arc;

#[data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: u32,
    pub name: String,
    pub email: String,
}

#[cell(persist, id = "contacts", version = 2)]
#[serde(rename_all = "camelCase")]
pub struct Contacts {
    pub people: Vec<Person>,
    pub filter: String,
    pub active_index: usize,
    #[default(1)]
    pub next_id: u32,
}

#[methods]
impl Contacts {
    pub fn add(&mut self, name: String, email: String) -> Result {
        ensure!(!name.trim().is_empty(), "a name, please");
        self.people.push(Person { id: self.next_id, name, email });
        self.next_id += 1;
        Ok(())
    }

    pub fn set_filter(&mut self, text: String) {
        self.filter = text;
        self.active_index = 0;
    }

    #[coalesce]
    pub fn move_down(&mut self, max: usize) {
        self.active_index = (self.active_index + 1).min(max.saturating_sub(1));
    }

    #[coalesce]
    pub fn move_up(&mut self) {
        self.active_index = self.active_index.saturating_sub(1);
    }

    /// Kept, the same `Arc`, while `people` and `filter` stay the same.
    #[derived(reads = [people, filter])]
    pub fn shown(&self) -> Arc<Vec<Person>> {
        Arc::new(matching(&self.people, &self.filter))
    }
}

/// aio's selector body, shared by the cell and the view.
pub fn matching(people: &[Person], filter: &str) -> Vec<Person> {
    let f = filter.to_lowercase();
    people.iter().filter(|p| p.name.to_lowercase().contains(&f)).cloned().collect()
}

# fn main() {
// aio's testCell(contacts, ..) as a plain test.
let h = Handle::<Contacts>::memory();
h.add("Ada".into(), "ada@example.org".into()).unwrap();
h.add("Alan".into(), "alan@example.org".into()).unwrap();
assert_eq!(h.add(" ".into(), "".into()).unwrap_err().why, "a name, please");
assert_eq!(h.state().people[0].id, 1, "aio's nextId: 1");
let rows = h.state().shown();
h.move_down(rows.len()).unwrap();
assert_eq!(h.state().active_index, 1);
assert!(Arc::ptr_eq(&rows, &h.state().shown()), "the cursor step reused the rows");
h.set_filter("ala".into()).unwrap();
assert_eq!(h.state().shown().len(), 1);
# }
```

The view. Its body runs once, and what follows the cell is its holes and
memos (aio's AIR re-rendered the component instead). `contacts.activeIndex` read in a render
becomes `part(|c| &c.active_index)`; `contacts.shown()` becomes the same
selector body in a `memo` over the two fields it reads, so the rows are
built once per change of `people` or `filter`, never per cursor step; the
row takes its data by props and the cursor as a `Prop<bool>`;
`afterRender` + `scrollIntoView` becomes `data-aio-reveal`; the arrows are
kept from the browser with `data-aio-prevent`.

```rust,no_run
# use aio::prelude::*;
# use std::sync::Arc;
# #[data]
# #[derive(Clone, Debug, Default, PartialEq)]
# pub struct Person { pub id: u32, pub name: String, pub email: String }
# #[cell(persist, id = "contacts", version = 2)]
# #[serde(rename_all = "camelCase")]
# pub struct Contacts { pub people: Vec<Person>, pub filter: String, pub active_index: usize, pub next_id: u32 }
# #[methods]
# impl Contacts {
#     #[coalesce]
#     pub fn move_down(&mut self, max: usize) { self.active_index = (self.active_index + 1).min(max.saturating_sub(1)); }
#     #[coalesce]
#     pub fn move_up(&mut self) { self.active_index = self.active_index.saturating_sub(1); }
# }
# pub fn matching(people: &[Person], filter: &str) -> Vec<Person> {
#     let f = filter.to_lowercase();
#     people.iter().filter(|p| p.name.to_lowercase().contains(&f)).cloned().collect()
# }
use aio::act;
use aio::kit::{GlobalKeys, use_global_key};
use aio::ui::prelude::*;
// Both preludes name a `Result`; in the cell's file the methods mean `aio::Result`.
use aio::Result;

aio::client!(Contacts, contacts);

const SHOWN: usize = 40;

/// aio's `Row`: its data by props, kept by its key;
/// `active` follows the cursor (a `Prop`), so a step re-runs two holes.
#[component]
fn Row(name: String, email: String, active: Prop<bool>, at: usize) -> View {
    rsx! {
        li {
            "data-cursor": active.get().then_some(""),
            "data-aio-reveal": active.get().then(|| at.to_string()),
            "{name} "
            span { class: "email", "{email}" }
        }
    }
}

#[component]
pub fn ContactList() -> View {
    // The body runs once; the memos and holes follow people, filter and the cursor.
    let (people, filter) = (part(|c| &c.people), part(|c| &c.filter));
    // aio's createSelector: built again per change of people or filter, never per cursor step.
    let rows = memo(move || Arc::new(people.with(|p| filter.with(|f| matching(p, f)))));
    let index = part(|c| &c.active_index);
    let active = memo(move || index.get().min(rows.with(|r| r.len()).saturating_sub(1)));
    use_global_key("ArrowDown", move |_| _ = act!(move_down(rows.with(|r| r.len()))));
    use_global_key("ArrowUp", |_| _ = act!(move_up()));
    let shown = memo(move || {
        let from = active.get().saturating_sub(SHOWN / 2);
        rows.with(|r| r.iter().cloned().enumerate().skip(from).take(SHOWN).collect::<Vec<_>>())
    });
    rsx! {
        ul { "data-t": "contacts", "data-aio-prevent": "ArrowUp ArrowDown",
            for (i, p) in shown.get() {
                Row { key: "{p.id}", name: p.name.clone(), email: p.email.clone(), active: active.get() == i, at: i }
            }
        }
    }
}

#[component]
pub fn App() -> View {
    use_live();
    rsx! { GlobalKeys { ContactList {} } }
}
# fn main() {
let mut ui = aio::testing::TestUi::new(App);
// The keys are the window's (GlobalKeys): pressed on the focused page.
ui.burst(&["ArrowDown"]);
# }
```

What changed is syntax; what was kept is every decision: the same cell,
methods, memoized rows, windowed list, CSS cursor, debounced cursor writes
and key handling. A held ↓ costs the list and the two rows that changed,
and one write per 100 ms.

## 4. The speed tricks aio apps rely on

aio made most of these for free, so an aio app's code doesn't show them.
Each has its aio-rs form; the [performance guide](../performance.md) has
the details.

| aio | What it gave | aio-rs |
|---|---|---|
| one signal per cell (`trackCell`): a read subscribes to that cell | a cursor step runs only its readers | `part(\|c\| &c.field)`; split fast fields from slow ones |
| `persistDebounceMs` (100 ms) | no fsync per keystroke | `#[coalesce]`, `#[cell(coalesce)]` |
| Immer patches on the wire | a step costs bytes | built in: views get DOM edits for what changed |
| the broadcast coalescer (~150 ms), `flushAllUrgent` | background churn batched; a keystroke never waits | built in: `aio::ui::BACKGROUND` |
| `createSelector`, `memoLast` | derived rows not rebuilt per step | `#[derived]`, `#[derived(reads = [..])]` |
| caches on an array's identity (`groupBy`, indexes, a per-frame panel cache) | indexes built once per change | `aio::Cache` keyed on `Ver::of(&state)` or `part(..).ver()` |
| reading a cell's arrays without copying | no copy per read | `Arc` state; big fields as `Arc<…>` or `aio::imbl` |
| shallow-equal props, `memo` | unchanged rows skip | `#[component]` props (`PartialEq`) |
| renders batched per microtask | many writes, one paint | built in (`aio::ui`) |
| event delegation | few listeners | built in (`aio::ui`) |
| windowed lists, stable keys | bounded DOM | `kit::VirtualList`, or a window by hand with `key:` |
| `scrollIntoView({ block: "nearest", behavior: "auto" })` only when the cursor moved | no smooth scrolls piling up | `data-aio-reveal` |
| scroll re-anchoring per frame | at most one window change per frame | built in: `VirtualList` redraws only when its window moves |
| selection drawn by CSS attributes, `transition: none` on rows | a step changes two attributes | the same CSS, `"data-cursor": active` |
| cursor clamped in the view | no write when a list shrinks | `.min(len - 1)` in a `memo` |
| `REPEATABLE_KEYS` | held keys can't re-fire actions | built in; `Chord::repeating` |
| mousemove throttled | idle timers cost nothing | built in: `kit::MOVE_MS` |
| measure only on resize, publish after two equal reads | no measuring loops | the same logic, in `onresize` / `onmounted` handlers |
| drags painted into CSS variables, one write at the end | 60 fps drags | the same: CSS variables from the page, one call at the end |
| `ResizeObserver` + rAF | one refit per frame | the same, in an `Island` or `use_window_event(Resize)` |
| prefetch after the cursor rests, idle back-off | no I/O while navigating | `cx.after("prefetch", 180, ..)` (the same key replaces), `Mode::Newest` |
| work ranked by distance to the cursor, visible rows first | what is looked at resolves first | the same order in the effect that does it |
| object-URL caches, posters for animated media, a few loads at once | fast galleries | the same in the view; bytes in `aio::blobs` |
| theme switch without transitions for two frames | no flash | the same CSS rule |

## 5. Data: the same state.db

- `[app] port_of = "<the aio app's appId>"` runs the port on that app's home and store
  (`--home`, `--profile`, `$AIO_APPS_DIR`, `~/.<appId>`, and the app's own
  `[home]` rules). Both take the same lock, so the aio app and its port never run on
  the same data at once.
- A cell's `id` is its aio cell name, its serde names are aio's field names
  (`#[serde(rename_all = "camelCase")]`), and its `version` is aio's
  `__versions` stamp. An older stamp migrates (after a backup); a newer
  one refuses the boot.
- Every commit also writes the cell into aio's `aio_kv` rows, in aio's
  layout, in the same transaction, so the aio app reads what aio-rs wrote. aio-rs
  keeps its own history in tables of its own beside them.
- One aio-rs cell can own many aio cells (`#[aio_cell] settings: Settings`), and
  aio's `db:` tables map to `#[table("name")]` fields.

```rust
use aio::prelude::*;

#[cell(persist, id = "contacts", version = 2)]
#[serde(rename_all = "camelCase")]
pub struct Contacts {
    pub people: Vec<String>,
    pub active_index: usize,
}

#[methods]
impl Contacts {
    pub fn add(&mut self, name: String) {
        self.people.push(name);
    }
}

# fn main() {
let dir = tempfile::tempdir().unwrap();
let file = dir.path().join("state.db");
// The file as the aio app left it: its snapshot in aio_kv, the cell's version stamp.
let db = rusqlite::Connection::open(&file).unwrap();
db.execute_batch(r#"
    CREATE TABLE aio_kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);
    INSERT INTO aio_kv VALUES ('state', '{"contacts":{"people":["Ada"],"activeIndex":0}}');
    INSERT INTO aio_kv VALUES ('my-app:__versions', '{"contacts":2}');
"#).unwrap();

let h = Handle::<Contacts>::open_aio(&file, "my-app").unwrap();
assert_eq!(h.state().people, ["Ada"], "aio's state, as it was");
h.add("Alan".into()).unwrap();

// What the aio app reads back: its own row, in its own shape.
let v: String = db.query_row("SELECT v FROM aio_kv WHERE k = 'state'", [], |r| r.get(0)).unwrap();
let state: serde_json::Value = serde_json::from_str(&v).unwrap();
assert_eq!(state["contacts"]["people"], serde_json::json!(["Ada", "Alan"]));
# }
```

The whole format, the home rules and what makes aio refuse a file:
[data](data.md).

### Installed users

aio's own updater moves an installed aio app's users to its port: the
next update they take, from the update prompt or `updates.auto`, is the
port, on the same data, with aio's rollback if it never comes up.

1. Build the port with `[app] port_of = "<appId>"` (and the aio app's
   `[home]` rules and `[data] store`): it finds the installed app's home
   as aio does and opens its `state.db` as it is. ax builds a port with
   the shell's `port` feature: the part that takes aio's handover.
2. `ax release <app> --aio-key <aio key file>` (the aio app's release
   key, `aio ship keygen`'s JSON) lays out, beside the port's own
   release, `aio/<channel>/`: the port as aio's updater takes it and
   `<os>-<arch>.json` in aio's format 3, signed by that key, with the
   cells it reads as aio's data gate reads them. `--appimage` for an
   AppImage install, `--windows` for a Windows one; a macOS one is
   released on a Mac, which seals the `.app`. A Windows folder names
   the binary as aio did (aio's one-click `.exe` looks for it): ax
   reads the name from the aio app's release already in
   `<dir>/aio/<channel>/` (lay the port out over a copy of the channel),
   else takes `[app] name` spelled as aio spells a title when that is
   the appId too, and otherwise refuses rather than guess;
   `--aio-binary <name>` overrides it.
3. Upload `aio/<channel>/` where the aio app's `updates.source` points,
   files before the manifest, as `aio ship` would.

| aio install | What aio's updater installs |
|---|---|
| Linux binary | the port's binary, as a new version beside the old one in `old/<version>/` |
| Linux AppImage | the port's AppImage (`--appimage`) |
| Windows folder (the zip, or the one-click `.exe`'s `%LOCALAPPDATA%\aio-sfx`) | the port as aio's folder: `<aio's binary>.exe`, `run.bat`, its own runtime if it bundles one, else aio's shared-runtime marker (`windows-x86_64.electron-zip.json`) |
| macOS `.app` | the port's `.app`, sealed (ad hoc) on the Mac that released it, as `<aio's binary>-<version>-mac-<arch>.app.tar.gz` (`electron-app`) |
| Android | the port's APK over aio's (aio's application id and key, a higher version; [targets](../build/targets.md#over-aios-apk-a-ports-upgrade)) |

What the port does with aio's handover, as an aio build does:

- `--__aio-relaunch-after=<pid>`: it waits for the aio build to let go
  of the home (30 s), then starts;
- `data/update-pending.json`: each boot is counted; the window's first
  load (a server: its cells open; a CLI: its start) confirms it, deletes
  the marker and records the installed digest in `update-trust.json`;
- a third boot that never came that far puts the aio build back (its file,
  link, folder or `.app`, the port's kept in `old/<version>/`, on macOS as
  `.app.noindex` and unregistered from LaunchServices), writes
  `update-failed.json`, and aio, started again, says it rolled back and
  doesn't offer that release again;
- confirmed, it removes what aio's swap left beside the install (its
  download, as big as the app, and its staged copy), as aio's confirm
  does; the aio build stays in `old/`;
- a folder install (Windows, macOS): the port claims aio's
  `update-first-boot.json` (aio's helper puts the aio app back if no
  build does within 120 s); on Windows a folder is put back by a hidden
  helper once the port has exited, which starts aio again, and a
  one-click install's `.aio-sfx-version` names the port, so the old
  `.exe` opened again opens the port instead of its payload;
- asked `--aio-electron-runtime`, it names the Electron it starts from,
  so aio fetches it into the shared store before the swap.

Proven end to end with aio 1.0.28's `examples/updates` on Linux (a
binary and an AppImage install), Windows (the one-click `.exe`'s
install, opened again after the update: the port, not aio's payload)
and macOS (an arm64 `.app` in a user folder, opened through
LaunchServices): the data kept, a port that never comes up rolled back
to the aio build, and the next release installed and confirmed.

**By hand.** A user quits the aio app (both take
`<home>/.aio-instance.lock`: the port won't start beside it), installs
the port and starts it. Its first boot replays aio's journal tail and
runs each cell's `#[on_aio]` ([data](data.md#the-apps-side)). Then the
aio app goes: `am remove <app>` removes the program and keeps the data.
A last aio release whose `notes` (shown in aio's update prompt) name the
port's download tells them.

From then on the port updates itself: `[updates]`, `ax release`
([release](../build/release.md)).

Back: the aio app's last release, installed again, opens the file the
port wrote, as long as the port's cells kept aio's versions (a newer one
is aio's downgrade: [data](data.md#what-aio-rs-does)).

## 6. The wire: aio pages, tools and apps

With aio-rs's feature `compat`, a served aio-rs app speaks aio's protocol
3 on `/ws`, so aio's pages, `am` and other aio tools keep working against
it, and `aio::compat::AioLink` lets an aio-rs app call an aio app.
Pairing, discovery, peers and blobs use aio's formats without the feature.
Details: [wire](wire.md).

## 7. Checklist

- [ ] `ax create <name>`; `[app] id` set; `[app] port_of` set to the aio
      app's appId if the port must open its data.
- [ ] Every aio cell is a `#[cell]` with the same `id`, `version` and field
      names on disk (`rename_all = "camelCase"`), the same method names
      (one `Handle` has too, `start`, is `h.start_(..)` on a handle), the same refusals (`throw` → `reject!`/`ensure!`).
- [ ] Methods are pure: `Date.now()`, ids and randomness come from `cx`;
      I/O moved into effects or async methods.
- [ ] Every method called per keypress, scroll or pointer move is
      `#[coalesce]` (or the cell is `#[cell(persist, coalesce)]`).
- [ ] Every selector is `#[derived]`; every memoized one (`createSelector`,
      `memoLast`, an identity cache) is `#[derived(reads = [..])]` or an
      `aio::Cache`.
- [ ] No view reads the whole cell (`name()`): each reads its fields with
      `part`, in its holes. The dev build's `[hint]` lines are gone.
- [ ] Rows take their data as props; long lists draw a window with stable
      keys; the cursor is a CSS attribute with `data-aio-reveal`.
- [ ] Keys: `use_global_key` under `GlobalKeys`, `data-aio-prevent` where
      aio called `preventDefault`, `use_key_claim` where aio captured.
- [ ] Every aio test has its aio-rs test (`Handle`, `TestCells`, `TestUi`).
- [ ] The port opens a copy of real aio data, and the aio app opens it back
      afterwards.
- [ ] Installed users have a way over: `ax release --aio-key` published
      to the aio app's channel, or the APK over aio's
      ([above](#installed-users)).
- [ ] Measured against the aio app on the same machine: keypress to paint, CPU,
      memory, start time. The port is not done while it is slower.
- [ ] `ax lint` clean; `ax build <app> --smoke` passes.

## 8. 0.1 → 0.2: Dioxus is gone

aio-rs 0.1 drew the views with Dioxus 0.7; 0.2 draws them with air,
aio-rs's own fine-grained renderer ([design](../design/air.md)), and
Dioxus is deleted: no Dioxus crate is in aio-rs's graph, no feature
brings one back, and `ax dev` needs no `dx`. The views' API is
`aio::ui::prelude`, in air's shape. An app names `aio::ui` only: `ax
lint` refuses a `dioxus` path, a `dioxus` dependency, a page script's
`dioxus.send`, and a `for` row without `key:`. Most of the move is
mechanical, and the compiler finds every place left.
`scripts/aio-ui-migrate <app dir>` (in aio-rs; a clean git tree) does the
mechanical part: the renames below, then `cargo check` again and again,
fixing each `count()`, `.cloned()`, `.peek()` and uncomparable `.set(v)`
where the compiler points; it lists what is left for a person (a
`try_write` match, a `*part(..)` value). What it can't do is the one
change of meaning below: **a body runs once**.

### Cargo and tools

| 0.1 | 0.2 |
|---|---|
| `dioxus = { version = "=0.7.10", .. }` in `Cargo.toml` | gone: `aio = { .., features = ["kit"] }` brings the views (air) |
| aio-rs feature `kit` (Dioxus), `air` (air, opt-in), `liveview` | `kit` is air; `air` is a name for `kit` (an app on air before 0.2 builds as it is); `liveview` is gone |
| `aio-shell` with its default `dioxus` feature, or `default-features = false, features = ["air"]` | `aio-shell` with no feature: the views are air's (`features = ["air"]` still builds) |
| `aio-shell/web` (Dioxus's tabs) | `aio-shell/web`: the same tabs, on air |
| `dx` 0.7.10 (`ax setup` fetched it), `dx serve --hot-patch` | `ax dev`: CSS and `rsx!` markup live, Rust hot-patched by ax itself (Linux, macOS, Windows) |
| dx's own screen under `ax dev`, `logs/dev.log` (dx's output) | gone: ax's own lines in the terminal, a failed build in `logs/build.log` |
| `subsecond::HotFn::current(f).call(args)` | `aio_hotpatch::HotFn::current(f).call(args)` (crate `aio-rs-hotpatch`, through `aio-shell/dev`) |

### Names

| 0.1 (dioxus) | 0.2 (`aio::ui`) |
|---|---|
| `use dioxus::prelude::*;` | `use aio::ui::prelude::*;` |
| `-> Element` | `-> View` |
| `use_signal(\|\| v)` | `signal(\|\| v)` (a `Copy` `Signal`: no `let mut` but for `+=`) |
| `count()`, `count.cloned()` | `count.get()` |
| `count.peek()` | `count.read_untracked()`, or `count.get_untracked()` |
| `count.with_mut(f)` | `count.update(f)` |
| `count.set(v)` | `count.set(v)`: readers are told only when `v` differs; a value without `PartialEq`: `*count.write() = v` |
| `count.try_write()`, `count.try_peek()` (a `Result`) | `count.try_write()`, `count.try_read_untracked()` (an `Option`: `None` once its view is gone), `count.alive()` |
| `use_memo(f)` | `memo(f)` (a `Memo`: `.get()`, `.with(..)`, `.read()`) |
| `use_effect(f)` | `effect(f)` |
| `use_effect(use_reactive!(\|d\| ..))` | `watch(d, move \|d\| ..)` |
| `use_hook(f)` | `once(f)` |
| `use_drop(f)` | `on_cleanup(f)` |
| `use_callback(f)` | `callback(f)` |
| `use_context_provider(f)` | `provide(f)` |
| `use_context::<T>()`, `try_use_context::<T>()`, `consume_context::<T>()` | `context::<T>()`, `try_context::<T>()` |
| `provide_root_context(v)` | `provide_root(v)` |
| `use_future(f)` | `task(f)` |
| `spawn(fut)` | `spawn(fut)` (a task of the component), `spawn_forever(fut)` (of the app) |
| `use_resource(f)` (`r()`, `r.read()`) | `resource(f)` (`r.get()`, `r.with(..)`, `r.suspend()?`) |
| `ReadOnlySignal<T>` prop | `Prop<T>`: given an expression it follows it, given a constant it is that |
| `GlobalSignal<T>`, `Signal::global(f)` | `Global<T>`, `Global::new(f)` |
| `GlobalMemo<T>`, `Memo::global(f)` | `GlobalMemo<T>`, `GlobalMemo::new(f)` |
| `Runtime::try_current().is_some()` | `in_views()` |
| `ErrorBoundary { handle_error: \|e: ErrorContext\| .. }` | `ErrorBoundary { fallback: \|e: String\| .. }` |
| `SuspenseBoundary { fallback: \|_\| .. }` | `Suspense { fallback: rsx! { .. } }` |
| `document::eval(js)` | `eval(js)` |
| `dioxus.send(v)`, `await dioxus.recv()` in a page script | `aio.send(v)`, `await aio.recv()` |
| `*part(\|c\| &c.f)`, `part(..).len()`, `part(..)[i]` | `part(\|c\| &c.f).get()`, `part(..).with(\|v\| v.len())`, `part(..).with(\|v\| v[i].clone())` |
| `name_at(..)()`, `use_status()()`, `use_pending(..)()` | `.get()` on the `Memo` they give |
| `TestUi::read(&GLOBAL)` of a `GlobalSignal` | the same, of a `Global` |
| `TestUi::components()`: `renders` per re-render | `renders` (the body's runs: 1) and `updates` (its holes' writes) |

### A body runs once

Dioxus ran a component again whenever a signal it read changed; air runs
its body once, as it mounts, and what follows state is its holes: every
text, attribute, child, `if` and `for` of its `rsx!` that isn't a
literal, each an effect that writes only its own part of the page.

| 0.1 (re-rendered) | 0.2 (holes) |
|---|---|
| `let n = part(\|c\| &c.n).get(); rsx! { "{n}" }` | `let n = part(\|c\| &c.n); rsx! { "{n}" }`, or `{part(..).get()}` in `rsx!` |
| `let s = shop(); rsx! { "{s.stock}" }` | `rsx! { {shop().stock} }` (better: `part(\|s\| &s.stock)`) |
| `let ok = !draft.get().is_empty(); .. disabled: !ok` | `let ok = memo(move \|\| !draft.with(String::is_empty)); .. disabled: !ok.get()` |
| a prop `text: String` given `text.get()` (re-rendered with the parent) | `text: Prop<String>` (follows `text.get()`), or a `Signal` / `part` handle |
| `if let Some(x) = opt { .. }` in `rsx!` | the same (0.2.0 refused it); its branch is made again when what it binds changes |
| `match page { A => rsx! { .. }, .. }` as a node | `match page.get() { A => { .. }, .. }` (0.2.0 refused it); an arm's view is kept until another arm matches |
| `for x in xs { li { .. } }` | `for x in xs.get() { li { key: "{x.id}", .. } }`: `key:` on the row's first node, items `Clone + PartialEq` |
| `items.iter().map(\|i\| rsx! { .. })` | `for i in items.get() { Row { key: "{i.id}", .. } }` |
| a `Transition { class, .. }` box (`div.aio-transition`) | no box: its content's first element plays the animation |

A state read at the top of the body still compiles: it shows the value
as the view mounted and never changes. Read state where it is shown
(`"{n}"`, `.get()` inside `rsx!`) or in a `memo`; keep `once` for
one-time setup and `effect` / `watch` for work that follows state
([views](../ui/views.md#common-mistakes)). Neither the compiler nor `ax
lint --from` / `ax pin` finds such a read (a value read once on purpose,
a signal's first value, looks the same); run the app under `ax dev`: its
log's `[hint]` line names each body that reads a whole cell.

### The test kit is a dev-dependency in 0.2

`aio::testing` is aio-rs's `testing` feature now, so an app's `cargo
build` and `ax dev` never compile the test kit (a smaller, faster debug
build). An app made before 0.2 adds one line to the `Cargo.toml` that
holds its tests (its root package), with the source its `[dependencies]`
line has:

```toml
[dev-dependencies]
aio = { package = "aio-rs", git = "https://github.com/riagentic/aio-rs", tag = "v0.2.0", features = ["testing"] }
```

Its tests need no change. Without the line they fail to build
(`could not find testing in aio`), and `ax lint` names the line to add.
`ax test --video` needs nothing more (`video` brings `testing`).

### `ax pin` and `ax pair` in 0.2

`ax` 0.2 names these as aio does. `ax pin <app>` was a pairing code and is
now aio's `am pin`: which aio-rs the app uses, and `ax pin <version>`
moves it. A script that asked for a code says `ax pair <app>` now (same
flags: `--plain`); `ax pair <app> <host:port> <code>` pairs a device as
before. The unreleased framework verb is `ax pin` too.

| 0.1 | 0.2 |
|---|---|
| `ax pin <app> [--plain]` (a pairing code) | `ax pair <app> [--plain]` |
| `ax pair <app> <host:port> <code>` | the same |
| the framework verb, `[version] [--aio dir]` (unreleased) | `ax pin [app] [version]`, `ax pin <checkout dir>` |

## 9. 0.2 → 0.3

No `aio.toml` key is removed or renamed. Most of what breaks is found
by the compiler: new fields and variants, a few signatures; then a few
behaviors and `ax`'s builds, listed below. Move the dependency with `ax
pin 0.3.0`, then `cargo check` finds every place of the first two
tables.

### New fields and variants

A struct literal without `..` names every field, and a `match` without
`_` every variant: each one 0.3 adds breaks it.

| 0.2 | 0.3 |
|---|---|
| `aio_shell::Window { title, .. }` with every field named | `Window { title, ..Default::default() }` (new: `chrome`, `devtools`); the same for `guest::Child` (`permissions`, `unsandboxed`), `guest::Web` (`unsandboxed_windows`), `db::Opts` (`readonly`), `sync::Options` (`app`, `page_log`), `paths::Ask` (`cdp`, `channel`, `client`, `connect`, `height`, `server_url`, `strict_pin`, `width`), `auth::client::Me` (`oidc`), the kit's `CheckboxProps`, `SwitchProps`, `RadioGroupProps` (`bind`), and aio-config's `Config` (`dev`), `App` (`flags`, `profiles`), `Accounts` and `auth::Policy` (`totp`, `cookie`), `Build` (`out`), `Client` (`strict_pin`), `Data` (`only_persist`, `snapshot_every`), `History` (`travel`), `Home` (`dir`), `Log` (`dir`), `Server` (`page_log`), `Target` (`platforms`, `title`, `ui`), `Updates` (`sign_commit`) |
| `Opt { value, label, .. }` with every field named | `view: None`, or `..Opt::from(value)`; `ax lint <app> --from 0.2.0 --fix` (and `ax pin`) adds `view: None` to each literal |
| `Motion { keyframes, ms, delay_ms, easing, css }` | `tick: None` beside them, or `Motion::new(keyframes).ms(ms)` |
| a literal of `update::Release`, `update::Offer`, `update::Updates`, `vitals::Loop`, `health::Metrics`, `health::MemoryReport`, `report::Diagnostic`, `auth::Session` | the new fields named: `min_from: None, commit: None`; `reason`, `migrates`; `progress_of: None`; `drained`; `broadcast`; `trend`; `cell: None, call: None, numbers: vec![]`; `extra` (or `..Default::default()` where the type has it) |
| a `match` over `aio::update::Step` (`Downloaded`, `Installing`) | a `Step::Runtime(percent)` arm (the Electron runtime's download), or `_` |
| a `match` over `Merge`, `GuestEvent`, `Go`, `Placement` | arms for `Merge::Keys`, `Merge::SetRemove(_)`, `GuestEvent::PreloadRefused { .. }`, `Go::Css(_)`, `Go::Zoom(_)`, `Go::DevTools`, `Placement::Left`, `Placement::Right`, or `_` |

### Changed signatures

| 0.2 | 0.3 |
|---|---|
| `aio::discovery::probe_lan(port).await` | `probe_lan(port, aio::discovery::WAIT).await` (how long it listens) |
| `aio::config::listen(&server, &ask)` | `listen(&server, &ask, &\|k\| std::env::var_os(k).map(Into::into))`: the environment it reads `AIORT_PORT` from (`aio::paths::Env`) |
| `aio_shell::runtime::prefetch(version, sha)` | `prefetch(version, sha, &\|_\| {})`: a callback hears the percent |
| `aio_shell::switches::cdp(port, debug)` | `cdp(typed, env, debug, devtools)`: the launch's `--cdp`, `AIORT_CDP`, a dev build, the app's `Window { devtools }` |
| `aio::cli::watch::<T, _>(..)` with any `T: 'static` | `T: Send + Sync + 'static` |
| `let f: [&str; 12] = aio::paths::FLAGS;` | `[&str; 20]`, or `&aio::paths::FLAGS[..]` (new: `--channel=`, `--width=`, `--height=`, `--cdp=`, `--server-url=`, `--connect`, `--strict-pin`, `--client=`) |
| `let c: Code = e.code; f(c); g(c);` (`Code: Copy`) | `f(c.clone()); g(c);`, or match `&e.code` |
| `code.as_str()` on a `Code` value, a `&'static str` | the same, borrowing the code: `&str` |
| `impl IntoAttr for T { fn into_attr(self) -> AttrValue { .. } }` | `impl IntoAttr<'_> for T { fn into_attr(self) -> AttrValue<'_> { .. } }` |
| `Attribute::new(name, v)`, `live`, `derive`, `value()` with `AttrValue` | the same with `IntoAttr<'static>` / `AttrValue<'static>` |
| `move \|\| effect(f)` where the closure returns `()` | `move \|\| _ = effect(f)` (`effect` returns its `Effect`) |
| `FieldProps { hint: "…".into(), .. }`, `BreadcrumbProps { separator }`, `EmptyStateProps { icon }` as `Prop<String>` | `Option<View>`: `Some(rsx! { "…" })`; in `rsx!` (`hint: "…"`) nothing changes |
| `Hidden<&str>` deserialized | `Hidden<String>` (`T: DeserializeOwned`) |

### Behavior

| 0.2 | 0.3 |
|---|---|
| `args.text("name")`, `on`, `number`, `list` of a name the spec hasn't, or of another kind: `None` | it panics naming it: declare the flag in the spec, with its kind |
| `aio::health::on_memory(f)`: `f` once per change of level | `f` on every sample while high or critical: compare `report.level` with the last one for once per change |
| `[updates] every` on the `dev` and `test` channels | they look at least every minute and every 5 minutes: `[updates.every_by_channel]` with `dev = "1h"`, `test = "1h"` keeps a slower pace |
| accounts on with `Http::users`: the users ignored | they are service keys beside the accounts (a `Bearer` that is no session is asked of them): drop `Http::users` if they weren't meant to sign in |
| a client given a server's address alone (the connect page with no code, `aio::connect::open_at`) sent the app's own key | it sends no key: pair with the server's code, or name it with its key (`--server-url` with `AIORT_TOKEN`, `[client] server`) |
| `aio::kit::DevTimeTravel` mounted by the app shows every `client!` cell's history in any build | only in a build with aio's `dev` (`ax dev`); place `TimeTravelPanel` for a panel in every build |

### Builds and `ax`

| 0.2 | 0.3 |
|---|---|
| `ax dev` ran a debug build: `cfg!(debug_assertions)` true, overflow checks on | as a release build: `debug_assertions` off, overflow checks as the app's profiles say (on in an app made since 0.8.5), and `ax test` the same. Code that must run only under `ax dev` can't tell by `debug_assertions`; a plain `cargo test` still has them |
| a plain debug build (`cargo run`) had the dev tooling: the operator door (`ax call`, `ax ui`, `ax timetravel`), `AIORT_CDP`, `AIORT_WINDOW_SIZE`, the page's dev mode | only a build with the `dev` features (aio's and aio-shell's, as `ax dev` builds): `ax dev`, or `cargo run --features aio/dev,aio-shell/dev` |
| `aio-shell = { .., default-features = false }` and `aio::update::install` (the app's own update runtime) | add `features = ["updates"]`: the updater is a feature, on by default; ax turns it on by itself only for an `[updates] url` |
| `ax start` ran a debug build with that tooling | the release build's way, hardened, no tooling: `ax start <app> --cdp` asks for it |
| the dev binary at `<target>/<triple>/desktop-dev/<app>`, the build folder per app | `<target>/desktop-dev/<app>`, one shared folder per machine and toolchain (`~/.cache/aio-rt/target/<toolchain>` on Linux, `AIORT_TARGET_DIR` names another); `ax prune --yes` removes 0.2's |

### releases and old installs

- An install on aio-rs 0.2 refuses a manifest that names `commit` or
  `minFrom` and then can't update at all. Before using `--commit`,
  `--min-from` or `[updates] sign_commit = true`, publish a plain release
  built on 0.3 as a bridge and let installs take it. `ax release` warns
  each time.

### rolling back

- An update to 0.3 that never starts is rolled back by the updater: the
  version before restores the backup it took before the swap, so 0.2
  opens its data as it left it.
- A build on 0.2 of an app that came to 0.3 straight from aio can't open
  that aio `state.db` (0.3 doesn't stamp `user_version`; 0.2 refuses
  aio-rs's tables then). Go back by hand only to a backup made before
  (`ax restore`).
- 0.2 stamped `user_version = 2` in aio files it adopted. 0.3 leaves it
  (it can't be told from an app's own 2): an app that keeps its own
  `user_version` sets it again.

### Synced copies

- Only a refused key (401) signs a copy out now; other refusals
  (`PermissionDenied`) keep the waiting calls. A signed-out saved copy
  keeps its calls in `copy.signed-out-<ms>` beside its file: send them by
  hand, or delete the file.
- Orphaned queues are now `copy.orphan-<cell>-v<n>-<ms>` (was
  `copy.orphan-<cell>-v<n>`); a script that looked for the old name
  should match the prefix.

### Dev builds

- `ax dev` and `ax test` builds now act as dev builds (the `dev` feature
  counts, not only debug assertions): a log that no longer replays
  refuses the boot there instead of quarantining, and problem reports say
  `"build": "dev"`.

## 10. 0.3 → 0.4

No `aio.toml` key is removed or renamed, and the data needs nothing:
0.4 opens 0.3's store as it is. Move the dependency with `ax pin 0.4.0`,
then `cargo check` finds the new fields and the changed signatures
below; the behaviors after them the compiler can't find.

| 0.3 | 0.4 |
|---|---|
| `Viewer { user, role }` | `Viewer { user, role, linked: true, path: "/".into() }`, or `..Default::default()` (`linked`: it may link the app's cells; `path`: the address asked) |
| a literal of `aio::Inputs`, `report::Diagnostic`, `report::About`, `paths::Ask`, `web::storage::Doc`, aio-config's `Client`, `Feedback` | the new fields named: `made: None`; `state: None`; `args: false`; `transport: None`; `paths: vec![]`; `transport: Transport::Auto`; `args: false` (or `..Default::default()`) |
| a literal or full pattern of `aio::Call` | `state` (the state the call runs on) and `request` (`Option<&aio::Request>`) named, or `..` in the pattern |
| `let f: [&str; 20] = aio::paths::FLAGS;` | `[&str; 21]` (new: `--transport=`), or `&aio::paths::FLAGS[..]` |
| `use_async_rule::<Signup, String, _>(form, "name", part, wait, rule)` | `use_async_rule::<Signup, Signup, String, _>(..)`: `Form<T>` is `Form<T, O = T>`, `O` what its values parse into; a call that names no type parameters is unchanged |
| `impl<T> Helper for Form<T>` | `impl<T, O> Helper for Form<T, O>` where it must cover a `use_form_schema` form too |
| `can_apply(\|\| match busy() { true => Err("a recording".into()), false => Ok(()) })` (a `Veto`, a plain `fn`) | `can_apply(\|\| async { match busy() { true => Err("a recording".into()), false => Ok(()) } })`: awaited off the cell, so it may do work first; `aio::update::Veto` is gone |
| `h.apply()` refused with `the app says not now: …` | `apply` answers; the release stays offered and `state().error` says `the app says not now: …`: read it there |
| an async call cut off at the call ceiling: `Code::DispatchAborted` | `Code::EffectTimeout` (aio's `EFFECT_TIMEOUT`); one whose awaited I/O panicked: `Code::EffectError`, was `DispatchAborted` |
| an `#[on_stop]` refusal's problem kind `hook` | `hook:stop` (`error_code()`: `DESTROY_ERROR`); an `on_problem` that matched `"hook"` for it matches both |
| `aio::update::Updates`, `UpdatesCalls` or `share` with `aio-shell = { .., default-features = false }` | add `features = ["updates"]` to aio-shell (it turns on aio-rs's `updates`, the cell's feature), or aio-rs's `updates` alone where no shell is used; ax turns it on by itself for an `[updates] url` |
| `aio::http::painted(page, &paint)` | the same, and the painted `#main` is marked `data-aio-painted` and the splash hidden: a page script that waited for the splash to go sees it gone at once |
| `ax status notes \| grep running` (text into a pipe) | `ax status notes --text \| grep running`, or `AIORT_OUTPUT=text`; or read the JSON (`\| jq`), as with aio's `am`. `dev`, `lint`, `agent`, `testgen`, `record`, `peer`, `snapshot`, `logs`, `help` and `version` stay text |

## Retire

Workarounds an app may still carry for what aio-rs has since built in:
delete yours, use what replaces it. `ax pin` prints the entries of every
release a move crosses, and `ax lint` (area `builtin`) finds most of them
in the app's code.

- **0.2.0** a page script for the clipboard (`navigator.clipboard.writeText`): `aio_shell::page::copy(text).await`
- **0.2.0** a page script that closes the window (`window.close()`): `aio_shell::page::close()`
- **0.2.0** `env!("CARGO_PKG_VERSION")` as the app's version: `aio::app_version!()`, the number `ax build` gave it
- **0.4.0** an own client for a running aio app (its lock record, its socket): `aio::compat::AioPeer::find(app)`

Later releases: the `## Retire` section of their own page.
