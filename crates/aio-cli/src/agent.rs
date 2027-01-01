//! `ax agent` (aio: `am agent`): the brief an agent reads before it
//! touches an aio-rs app: the rules that protect the human first, then how aio-rs
//! works and the order that works. The verbs section is made from the verb
//! table, so it lists exactly what this `ax` has. Three sizes (aio's):
//! `--min` the compact forms, the page by default, `--max` the deep sections
//! too; `--json` the same sections addressable.
use crate::verbs::VERBS;

/// One section: its slug (`ax agent <slug>`), its compact form (`--min`),
/// its whole text; `deep`: on `--max` (or by its slug) only.
struct Section {
    slug: &'static str,
    title: &'static str,
    deep: bool,
    min: &'static str,
    body: &'static str,
}

const SECTIONS: &[Section] = &[
    Section {
        slug: "rules",
        title: "RULES: protect the human, and don't burn the clock",
        deep: false,
        min: "never kill by process match (ax stop <app>) · never take over the screen ·
never script around ax (ax expect, ax state --watch, --json) · learn before
editing (this, then ax docs <your words>: the guide, offline) · check → run → test · clean up only what you made ·
leave running what the human asked to see",
        body: "1. NEVER kill by process match. NO: pkill -f, killall. YES: ax stop <app>. If it
   fails, report it; never escalate.
2. NEVER take over the human's screen. Windows an agent opens go on a nested
   display (Xvfb/Xephyr), never the human's; ax build --smoke runs headless.
   No window needed at all: ax surface <app> --headless reads its views drawn
   offscreen (no app running); a served app's cells answer ax call with no page open.
3. NEVER script around ax. Assert: ax expect. Watch: ax state --watch (one
   line per change, pushed). Every verb takes --json (a pipe gets it, but
   for the document verbs: dev, lint, agent, logs, help…; --text not) and
   exits 0 ok, 1 failed, 2 bad usage. New cell: ax add <app> cell <n>.
   <app>: its binary, [app] id, folder name or path, from its folder or the one above.
4. LEARN BEFORE EDITING. aio-rs is Rust (views: aio::ui), not aio's TypeScript: guessed code
   compiles to the wrong thing or not at all. Read this, then the guide, offline, as
   written for the app's aio-rs, every part with examples that compile: ax docs (the
   index by question), ax docs <your words> (the section that answers), ax docs
   ui/islands (a page; a port from aio: migration, keeping aio's optimizations:
   performance), then the code around.
5. check → run → test: cargo check, ax dev <app> --detach (in the background,
   back once it is up, or exit 1 with the build's error; ax call takes any method there), then tests that prove
   it. A bare ax dev holds the shell until it ends; ax start runs the release
   build, whose door takes only #[client] methods.
6. CLEAN UP only what you made. A throwaway app: AIORT_DATA=<dir> (all its dirs
   there; same value for every ax verb). Done: ax stop, delete that dir.
   But when the human asked to SEE the app, leave it running and say how it
   ends (ax stop <app>): what they are looking at is not yours to close.",
    },
    Section {
        slug: "model",
        title: "MODEL: one cell drives everything",
        deep: false,
        min: "#[cell(persist, shared)] struct = state, saved and synced · #[methods] impl =
the only writes, pure, &mut self → aio::Result · effects do the I/O · views read cells",
        body: "- A cell is a struct: #[aio::cell(persist)] saves it (state.db, an event per call),
  shared sends it to clients. Its #[methods] impl is the only way to change it:
  pure functions of (&mut self, args) → aio::Result<T>; a refusal (ensure!,
  reject!) changes nothing and says why.
- Methods do no I/O: no files, clock, randomness or threads (ax lint refuses
  them). The I/O happens around them (effects, flows) and hands results
  in as arguments.
- A call commits before it answers: nothing is ever \"not saved yet\".
- Views are aio::ui components that read cells; Handle::<Cell> calls methods.
- aio.toml is the one config; ax config <app> prints it as it runs.",
    },
    Section {
        slug: "practice",
        title: "PRACTICE: how an expert writes aio-rs",
        deep: false,
        min: "state in cells, views read, methods write · small state, derive the rest · bytes to
blobs, rows to SQL · say who reads and who calls before sharing · every bug a red test first",
        body: "- The framework over plumbing: a fetch handler, a store or a sync loop between
  the app's own window and its own server fights aio-rs. A shared cell is all three.
- Small state: keep what can't be computed, derive the rest (#[derived]). Many
  rows: SQL; bytes: blobs, their ids in state; one view's own state: signal.
- Write one field, not the whole struct: a change is sent and drawn by what moved.
- Who sees it (visible, #[server]) and who calls it (#[client]) are said when
  the cell becomes shared, not after.
- Refuse with the reason and the fix in the words: they are shown to the person.
  A warning in ax errors <app> is a bug report: read each one.
- Name what a person uses (its text, aria-label or \"data-t\"): tests, ax surface
  and screen readers all find it by that name.
- Each method a cell test, each flow a TestUi test, each bug a red test first.
- Ship what you ran built: ax dev's build is a debug one; try ax start <app>
  (the release build) before saying it is done or fast.
- A private copy beside the person's: --instance <name> on every verb.",
    },
    Section {
        slug: "test",
        title: "TEST: in-process, against the real cell",
        deep: false,
        min: "let mut t = TestCells::new(); let h = t.cell::<Cell>(); h.method(args) (typed: a
refusal is an Err) → assert on h.state() · UI tests through aio::testing (TestUi)
· integration tests are one binary: tests/it/main.rs, a mod line per file",
        body: "(Every example in backticks here compiles: docs/agents.md, \"The brief's
test example\", a doctest.)
- A cell test boots the real cell in memory (aio::testing::TestCells) and
  calls its methods typed, as the app does: `let mut t = TestCells::new();
  let h = t.cell::<Todo>(); h.add(\"milk\".into()).unwrap();`, then asserts on
  the state: `assert_eq!(h.state().items.len(), 1);`. t.seeded::<C>(json!({..}))
  starts from a state, t.settle() runs effects, t.advance(d) moves time.
- Refusals are values: assert the Err, never only that it didn't panic.
- UI tests go through aio::testing (auto names from the markup), headless.
- Sync under faults: aio::testing::Sim::start(h, clients, seed) then
  run(steps, calls, holds): a seeded script of calls, cuts and heals; every
  copy must settle on the server. A failure names its seed and script.
- A test reads its fixtures with include_str!/include_bytes!, never from the
  source dir at run time.
- Integration tests are one binary: tests/it/main.rs, a mod per file in
  tests/it/; a new test file is one line there. Each tests/<name>.rs alone
  links the whole app again (hundreds of MB).
- A failure a test expects: aio::testing::fails(|| ..) returns its message
  and leaves no trace (#[should_panic] keeps one, as for any failure).
- Hardware (USB/HID, serial): aio-rs has no device API; put the transport
  behind a trait, open the real one only outside aio::paths::in_sandbox(),
  and give the test world a simulated device the test seeds.",
    },
    Section {
        slug: "debug",
        title: "DEBUG: the order that works",
        deep: false,
        min: "read the error · ax logs · ax events (what ran) · ax state / ax expect (truth) ·
reproduce as a red test → fix → green; never widen a type or swallow an error",
        body: "1. Read the error: ax names the cause and the fix.
2. ax logs <app> · ax health <app> · ax report <app> (problem reports).
3. ax events <app> [cell] (what ran, with which args, by whom).
4. ax state <app> <cell> [path] / ax expect (what the running app holds).
5. ax call <app> <cell> <method> [arg…] (act as a user would, --as <user>).
6. The window, as a person (ax start's or ax dev's build: no flag): ax wait
   <app> --idle first (nothing in flight, the window still: ax start returns
   once its page loaded, before what it mounts later, an island) · ax surface
   <app> (what shows, named as TestUi names it) · ax trigger <app> <path> click
   (answers with the surface after; path: a handle, an auto name, text=…,
   \"css=#map canvas\"; real, trusted input: ax trigger <app> window press F1
   is a key with nothing focused, as a game's; events an ax eval dispatches
   are untrusted, and a game ignores them) · ax expect-ui <app> <path> eq|contains <text> [--wait s] (TestUi's
   until_text, until_contains; present, absent) · ax shot <app>. No sleep.
   Slow: ax cpu <app> [secs] (top functions by self time, script:line); a
   stutter: ax frames <app> [secs] (the long frames and what ran in them).
7. Reproduce as a red test, fix, green.
NO: widen a type, delete an assertion, swallow an error, sleep-and-retry, pkill.",
    },
    Section {
        slug: "ship",
        title: "SHIP: build, package, release",
        deep: false,
        min: "ax build <app> (this OS; --list the targets) · ax keygen + ax release <app> ·
ax lint before every commit",
        body: "- ax lint [dir]: what types can't check (credentials, impure methods, hooks,
  a11y), plus clippy. Exit 1 on errors.
- ax build <app>: the app's [build] targets, else an installable app for this
  OS in dist/, a release to try (thin LTO); --ship: as ax release builds it
  (the smallest); --quick: ~2 s after an edit (no LTO, bigger), never to
  ship. --smoke starts it headless and checks its log. --sizes: the binary
  against its budget, as shipped (a plain cargo build --release is bigger:
  no ax link flags), and its crates.
- A generated file the app embeds (a JS island's bundle, Tailwind's CSS):
  aio.toml's [build] css or [build.islands.<name>] (run, out, watch); every
  build ax makes (start, restart, watch, dev, build, test) runs it first,
  a plain cargo build never.
- ax keygen <app>, then ax release <app> [--channel c]: signed updates. A port
  of an app made with aio: --aio-key <aio's key file> lays it out for aio's
  updater too, which moves its users to the port.
- Android: ax build <app> --android (signed APKs), --aab (and the Google Play
  bundle, checked as Play checks it); ax test <app> --android on an emulator.
- A newer aio-rs: ax upgrade, then ax pin <app> <version>: it moves the app
  and rewrites what the releases crossed changed, a TODO(aio-rs <v>) line
  above what it can't (do those, then cargo check; ax lint --from --fix
  --dry shows the diff first).",
    },
    Section {
        slug: "new",
        title: "NEW: an app, from nothing to running",
        deep: false,
        min: "ax create <dir> [--template app|todo|cli|service|canvas|relay|server-app] · a lib
crate (cells, views) + a bin crate (main) + aio.toml ([app] id, never changed) ·
cargo check → ax dev <app> --detach → tests",
        body: "- ax create <dir> [--template t]: an app that runs, tests and builds as it
  is, its AGENTS.md included; t: app (a window on a saved counter, the
  default), todo (a window on a saved list: add, tick, filter; the nearest
  start for a list and a form), cli (a command-line tool), service (cells
  served, no window), canvas (a window drawing a world a pure function
  moves), relay (a partner API's calls made for the app's installs, its key
  held here), server-app (a server with its own page, for browsers). It
  then builds the app in the background (for ax dev, ax test, cargo check)
  while you write its code: the first of each takes the app alone.
- First, once per machine: ax setup (checks Rust and the C toolchain, fetches
  the shared runtime and wasm-bindgen; each missing piece is said with the command that gets
  it; exit 1 until all are there; --check only looks).
- An app is a workspace member: a lib crate with its cells and views (tests use
  it), and a small bin crate whose main boots it. aio.toml at the app's root
  is its one config ([app] id: its data's home, never changed once it ran;
  ax create sets it to the name, or --id, and refuses an installed app's;
  name, mode = standalone | client-server | client | server | cli, version = \"M.m\":
  builds are M.m.<git commit count>, -dirty.<hash> while uncommitted).
- A big app keeps its views by area in page crates (ax add <app> page <n>;
  --from src/ui/x.rs makes an existing view module the page):
  ax dev recompiles the edited crate alone (~0.5 s; one crate of 70 000
  lines: ~5 s). ax lint hints past 15 000 lines in one crate. The first
  page moves the cells (client!, prelude, what they use) and the server
  functions' modules to the core crate (core/, <app>-core; asked first,
  --yes: not); the library re-exports it (pub use <app>_core::*;, every
  path as before), a page reads a cell with use <app>_core::prelude::*;,
  ax add cell and ax add server write into core/ then.
- main: let cfg = aio::config!();  (the nearest aio.toml, parsed and checked
  as the app builds: a mistake is a compile error; no build.rs)
  let aio_shell::Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())?
  else { return Ok(()) };  (a second launch hands over and ends here), then
  SOURCE.set(aio::Source::for_app(&cfg, &dirs)?) and aio_shell::run(App,
  aio_shell::Window { width, height, ..aio_shell::Window::of(&cfg) }, &dirs)
  (title, lang and dir from [app]).
- aio-rs's features: none = the core (cells, log, replay, the local door for
  ax call/state); kit (the UI kit, client!, router!), net (sync, its server,
  TLS, pairing, sign-in), or one part: outbound, server, tls, oidc, br, imbl,
  secrets (the OS's secret store), updates.
  Keep the template's set: each other set is one more build of aio.
- The tests get aio::testing (TestCells, TestUi with kit) from the
  [dev-dependencies] line with features = [\"testing\"]: the app's own builds
  leave the test kit out. Then cargo check, ax dev <app> --detach, ax test <app>.
- An app of the older layout (a launcher build.rs calling aio::config::build,
  a build-dependency on aio-rs, a \"video\" feature) still builds, warned;
  ax lint --fix moves it to this one in one step.",
    },
    Section {
        slug: "cell",
        title: "CELL: flags, methods, effects, schedules",
        deep: false,
        min: "#[cell(id, persist, coalesce, shared, version, migrate, restore, save, visible, machine)] ·
fields #[transient] #[server] · methods #[client(role, allow, predict)] #[derived]
#[invariant] #[every]/#[cron] #[ttl] #[long] #[redact] #[coalesce] · #[name(\"start\")] fn start_x
(start, pause, state… are a handle's own) · cx.run(Effect) cx.after/every/at ·
HTTP: let body: String = aio::fetch(&url).await?; in a pub async fn",
        body: "- #[cell(...)]: id = \"…\" (the data's identity: never change it; else the
  struct's name in snake case), persist (saved, an event per call), coalesce (every plain
  call shown at once and written within 100 ms, aio's debounced writes: the
  default for an app's cell), shared (synced to clients),
  version + migrate = f (old data up), restore = f (repair on boot), save = f
  (what is written), visible = f (what each viewer is sent: fn(&Self, &By)
  or fn(&Self, &Caller) for their role), machine = field, diagnostics = false.
- Fields: #[transient] never saved; #[server] never sent (on a shared cell an
  aio::Hidden<T>: a read on a copy panics). A shared field named like a
  credential (password, api_key, token…) must be #[server]: a compile error.
  A field (or method argument) of the app's own type: #[aio::data] on that
  struct or enum (it derives serde through aio: no serde dependency).
- Methods (#[methods] impl): &mut self, plain args → () or aio::Result<T>;
  ensure!(cond, \"why\") / reject!(\"why\") refuse and change nothing.
  #[client] lets the network call it (role = \"admin\", allow = rule,
  predict = false); #[derived] cached reads (#[derived(reads = [rows])]: kept
  while those fields are, aio's memoLast); #[invariant] refuses a call
  that breaks it; #[every(\"5m\")] / #[cron(\"0 9 * * 1\")] (skip_if_running);
  pub async fn: awaits anywhere (let x: T = io.await?; in if/match/loop,
  in for over an owned list with a type: let ids: Vec<Id> = ..; for id in ids),
  each part atomic and logged; h.m(..)?.await is its end (value or refusal);
  #[mode(newest|first)];
  #[ttl(\"1m\")] reuses an answer; #[long] lifts the await ceiling; #[redact]
  keeps args out of logs; #[coalesce] on a cursor/scroll/selection method
  (called per keypress): each call shows at once, the run is written once,
  100 ms after it began (aio's persistDebounceMs), at a call that can't wait
  or at close. Named as a handle's own
  (busy, by, call, call_from, checkpoint, closing, done, enabled, events,
  export_snapshot, listen, listens_to, load_snapshot, on_change, on_pending,
  owns, pause, paused, pending, read, shutdown, snapshot, start, state, store,
  tells, travel, until, watch), a method is called with a _ on a handle:
  pub fn start(..) is h.start_(..) and act!(start(..)), start in the log, on
  the wire and to ax call; h.start() stays the handle's. Big state: fields
  in Arc or aio::imbl, so a call's copy is cheap.
- cx: cx.now(), cx.id(), cx.rand() (recorded, so replay is exact), cx.by();
  cx.run(Effect::new(\"key\", |h| async move { let r = io.await; _ = h.fetched(r); }))
  does the I/O after the commit and hands the result back as a call (Mode
  Queue | Newest | First, .timeout(d)); cx.after/every(key, ms, method, args),
  cx.at(key, ms since the epoch, ..), cx.backoff(key, attempt, Backoff, ..)
  and cx.cancel(key) schedule calls, saved, surviving a restart.
- HTTP (aio's fetch): let body: String = aio::fetch(&url).await?; in a pub
  async fn (feature outbound, which apps add: net's has it): a GET's text, the host
  listed in aio.toml's [capabilities] network; JSON: aio::serde_json::from_str.
  POST, headers: aio::capabilities::agent (docs/examples/integrations.md).",
    },
    Section {
        slug: "ui",
        title: "UI: aio::ui views on cells",
        deep: false,
        min: "use aio::ui::prelude::*; (the whole view API) · aio::client!(Cell, cell) → part(|c| &c.field)
a handle (.get(), \"{n}\") whose holes run again only when that field changes · a body runs
once: state shows through holes ({x.get()}, \"{n}\") · act!(method(args)) calls · use_live()
once at the root · another module: use crate::prelude::*; · data-t on what tests drive",
        body: "(Every example in backticks here compiles, or fails to as said: docs/agents.md,
\"The brief's view examples\", a doctest.)
- `use aio::ui::prelude::*;` is the whole view API: rsx!, #[component], View,
  signal(|| v) (a Copy Signal: .get(), .set(v) tells only on a change,
  .update(|v| ..), .read(), .write(), \"{s}\"), memo, effect (its handle:
  aio::ui::Effect), watch(deps, f), once(|| ..), on_cleanup, provide/context,
  task/spawn, spawn_forever, resource, Global, ErrorBoundary, Suspense, eval
  (page scripts talk to aio), KeyCode (a key's place; Code is a refusal's).
  Call signal, memo, effect, once.. at a view's top level (ax lint refuses
  one in a branch, a loop or a closure). Name no renderer crate (ax lint
  refuses aio-rs 0.1's): air is the renderer behind aio::ui. A body runs once;
  a text, attribute or {child} that reads state is a hole that runs again when
  it changes (a value read in the body is read once). A component's plain
  props follow its caller's state too: when what they read changes and they
  differ, its body runs again with its state kept.
- Markup: `if on.get() { p { \"on\" } } else { p { \"off\" } }`, a value that
  may be absent `if let Some(n) = note.get() { p { \"{n}\" } }`, a match
  `match page.get() { Page::Home => p { \"home\" }, Page::Item(id) => p { \"{id}\" } }`
  (a branch is made again only when what it binds changes), a list
  `for t in items.get() { li { key: \"{t.id}\", \"{t.title}\" } }` (rows Clone +
  PartialEq), its rows by a component `for t in items.get() { Row { key: \"{t.id}\", item: t } }`.
- A row with no key `for n in 0..3 { li { \"{n}\" } }` compiles, keyed by its
  place (wrong once rows are reordered, removed or edited: ax lint and a dev build warn);
  so does a row that is a block (its key keys nothing)
  `for t in items.get() { { let id = t.id; rsx! { li { key: \"{id}\" } } } }`:
  work a row's values out in its component.
- NO, a compile error: a while or a loop `while n > 0 { p { \"{n}\" } }`; a field that isn't Copy moved
  out of the state `let title = todo().title;` (E0507).
- aio::client!(Todo, todo) makes SOURCE/HANDLE, part(|t| &t.items) (a handle:
  .get()/.with(|v| ..); a hole reading it runs again only when that top-level
  field changes: aio's signal per cell; pick the field, then index it), todo()
  (the whole state, an Arc's: a hole reading it runs on every commit, so
  handlers only; a field that isn't Copy is cloned out: `todo().title.clone()`;
  its methods are calls through the door, as aio's: `todo().add(title)`
  gives the method's Result),
  use_status(), use_pending(Some(\"add\")), and the Ui door: `act!(add(title))`
  calls a method from a handler (a refusal is logged and gives None); a view's
  call shows at once, commits from effects and schedules at most once per
  150 ms. use_live() once in the root. All of these are made where client!
  is called; another module takes them and the view API with
  `use crate::prelude::*;`, a page crate with use <app>_core::prelude::*;
  (client! makes that prelude; without it: cannot find function part,
  cannot find type Ui).
- App-lifetime state that isn't saved (a run's report, a scan's result): a
  `static REPORT: Global<Option<u64>> = Global::new(|| None);` any view shows,
  filled by work that outlives the view that started it:
  `spawn_forever(async move { REPORT.set(aio::effect::off_thread(\"sum\", sum, 1000).await.ok()); })`
  (off_thread: CPU work on a worker thread, a Web Worker in a browser). A test
  reads it: `ui.read(&REPORT)`. State a restart must keep: a cell; one view's
  only: a signal; a value a view needs while it shows: a resource.
- aio's caches: #[derived(reads = [..])] (memoLast), aio::Cache (keyed caches
  on a source: Ver::of(&state) or part(..).ver()), rows as props (Prop<T>:
  a row's holes run only when its own props change), kit::VirtualList for long lists.
- Views are rsx! over real HTML and CSS; aio::kit has the
  components (Button, Field, Modal, Tabs, VirtualList…). Styles: style {
  {aio::use_css!(aio::ui::scheme(), &aio::theme!(); \"assets/style.css\")} }:
  scheme() is light or dark as [ui] scheme says (the OS's by default;
  false/true fix one), aio's CSS comes first as [ui] in aio.toml asks (the
  kit's classes, aio::ui::btn included, are unstyled without it; theme =
  \"full\" styles plain elements too, \"tokens\" only the kit, for a port
  that brings its own CSS), then the app's files; a saved edit shows at once
  under ax dev, no compile. The look's page shell is opt-in:
  main { class: \"container\", .. }. Never keep CSS or
  anything an edit should change in once(..): its value is made once, so a
  hot-patched edit never shows.
- Files: pick with a file input hidden in the label that opens it (e.files(),
  read_bytes; TestUi pick_files); save with aio::ui::save_file(name, mime,
  &bytes) (a Save dialog in a window, a download in a browser);
  aio::ui::data_url(mime, &bytes) is a picked picture's img src.
- No eval for basics: aio::ui::window has copy(text), focus(sel), reveal,
  set_scroll, pick/save (dialogs), open_path, show_logs, print, minimize,
  close, quit, set_size, center, hold_close.
- data-t=\"name\" is an element's handle for tests and agents; without one, an
  element is named from its label and role (SaveButton, EmailInput). A kit
  Tab's id is its handle too. A handle two showing elements share is
  refused (naming both): give each its own, or name it inside another
  (outer/t); ax lint warns of both.
- TestUi::new(App): click(t), type_text(t, s), paste(t, s) (all in one
  paste), until_text(t, s) / until_contains(t, part) (t may appear later),
  expect_cell (headless, real layout); failures() takes the refusals a
  test expects. t: a handle, an auto name, outer/t, text=Skip this version
  (the one element showing that text), or css=#id / css=.parts li:nth-child(2)
  (the one element it matches).
  Text is typed literally (\\n is no Enter: press(t, \"Enter\")); focus(t)
  clicks nothing and rings :focus-visible; present(t) counts auto names,
  has_handle(t) does not; shot() is a PNG once transitions ended, a
  :hover look only where hover() put the pointer (Mount::no_scrollbars()
  draws as headless Chromium); a click whose element moved between press
  and release fails; read(&GLOBAL) reads a global.
- e.prevent_default() does nothing in a window (the browser moved on before
  the view hears the key): put \"data-aio-prevent\": \"ArrowUp ArrowDown PageUp
  PageDown Home End Tab\" on the element whose keys the view handles (fields
  and modal dialogs inside keep theirs; Space names the space bar); the
  pointer's too: \"pointerdown wheel contextmenu auxclick\", and
  \"data-aio-capture\": true captures a press. The keyboard cursor's row:
  \"data-aio-reveal\": selected.then(|| i.to_string()) scrolls it into view,
  no eval per step.
- Keyboard-first in the page, no script: \"data-aio-roving\": \"\" on a list
  makes it one Tab stop walked with arrows/Home/End (\"horizontal click\":
  ←→, picking as it moves: a segmented choice); \"data-aio-typing\": true on
  a field takes typing while no field has focus.
- cell() in a view's body is read once and never follows (a dev build says
  where, once: [hint]); read the field in a hole with part(|c| ..),
  and build row lists once per list (aio::Cache), not per cursor step.
- Forms: Enter submits a form with no submit button (as in aio), and one whose
  button the view enables a frame later. Held keys: a binding fires once
  unless it is movement or Chord::repeating(true). WindowEvent::MouseMove
  comes at most every 100 ms.
- Keys app-wide: aio::kit::GlobalKeys around the app, use_global_key(chord,
  f) (keys pressed with nothing focused reach it too; not keys typed in a
  field), use_global_keys(list) for many in one hook; use_key_claim(chord,
  f) takes a chord before any element hears it (aio's capture listener).
  A chord: modifiers then a key, joined by + (ctrl, shift, alt, meta, mod =
  Ctrl or ⌘ on macOS; a character or a DOM key name: Enter, esc, space,
  ArrowUp/up, F1…): \"mod+k\", \"ctrl+shift+s\". TestUi press(t, \"ctrl+n\")
  and ax trigger <app> window press ctrl+n take the same words. A modifier
  tapped alone: Chord::parse(\"super\")?.tapped() (desktops take Super
  first: docs/ui/kit.md#keys).
- key: counts on a for row's first node only (a key on a later node
  remakes that node when it changes; ax lint warns). A {xs.map(..)} hole
  keys nothing: every row is made again when it changes; a for keeps them.
  To remount one element on a new key, a one-item for.
- The app's dirs from anywhere: aio::paths::app_dirs() (the booted ones;
  in a test, the test world's own).",
    },
    Section {
        slug: "sync",
        title: "SYNC: server, clients, who sees and calls what",
        deep: false,
        min: "mode = client-server · #[cell(shared)] synced, #[server] fields never sent ·
#[client] methods only, by role · visible = f per viewer · clients predict, the server confirms ·
offline calls wait (5000; full: refused)",
        body: "- A shared cell is served on GET /ws: each client gets a snapshot of its view,
  then patches. A client (aio::sync::Remote) predicts a call at once
  (aio::confirmed(&r, |t| t.add(x))?.await is the server's answer) and the
  server confirms it; a refusal rolls the prediction back.
- The network may call only #[client] methods (#[methods(client)]: all of the
  cell's), as their role/allow say; the
  app's own code any; ax call any in ax dev's build (ax start's: a client's).
- What a client sees: the state without #[server] fields, through
  visible = f (per user, per role, read again on each change).
- Offline, a client's calls apply to its copy and wait to be sent (at most
  aio::sync::PENDING_MAX, 5000: a full queue refuses a new call, unless
  [client] retention lets it drop an older one); Remote::connect_saved
  keeps them across a restart. A server function fails at once.
- Accounts: [accounts] in aio.toml (ax agent auth); ax auth <app> users |
  create | role …; a new role counts from the user's next call.",
    },
    Section {
        slug: "data",
        title: "DATA: where it lives, how it changes shape",
        deep: false,
        min: "persist → state.db in the app's data dir (ax data <app>) · an event per call,
[history] keep · a dropped field: bump version · version + migrate for a new shape · ax backup / restore · aio's state.db opens as is",
        body: "- A persisted cell lives in state.db in the app's data dir (ax data <app> says
  where; AIORT_DATA=<dir> moves all of it): its state, and an event per call
  kept as long as [history] keep says (ax events, ax timetravel).
- A new field with a default needs nothing. A dropped field's saved value is
  kept and said at each start: bump #[cell(version = N)] alone, and the new
  version reads what it declares and drops the rest. A renamed or
  retyped one: bump the version and give migrate = f (fn(Value, from) →
  Result<Self>); data that doesn't fit refuses to boot, after a backup,
  never reset.
- ax backup <app> [file] is safe while it runs; ax restore <app> <file>
  with the app closed (the replaced data is kept aside).
- A port of an app made with aio (Deno) opens its state.db as is
  (Source::open_aio); aio, too, still reads it: every commit also writes
  aio's aio_kv row.",
    },
    Section {
        slug: "windows",
        title: "WINDOWS: see and drive one without taking the screen",
        deep: true,
        min: "often no window is needed: ax surface <app> --headless, ax preview, TestUi · no terminal:
the window opens on a nested display by itself · ax wait --idle, then surface, trigger, shot",
        body: "- No window needed: ax surface <app> --headless (its views, drawn with no app
  running) · ax preview <app> <component> [props] · TestUi.
- Where it opens (ax dev, ax start; --display, or AIORT_DISPLAY): auto, the default: a
  nested display when the caller has no terminal (an agent); isolated: always
  nested; current: the person's desktop, only when they asked to see it; :N, yours.
- Look: ax surface <app> [path] [--rects] (names, and where each is) · ax shot
  <app> [file] [--selector css] [--full] [--size 390x844].
- Compare: ax shot <app> --update base.png, later --check base.png (exit 1 when it differs).
- Film: ax shot <app> --video out.mp4 --duration 10 · a UI test: ax test <app> --video out.
- Ask the page: ax eval <app> 'document.title' (JSON back, promises awaited).
- Stutter: ax frames <app> [secs] (long frames, what ran in them) · ax cpu <app>
  [secs] (functions by self time) · ax components <app> (what renders too often).
- More than one window: --window <n> on each of these.",
    },
    Section {
        slug: "run",
        title: "RUN: where a setting comes from, and one run's own",
        deep: true,
        min: "aio.toml is baked in at build: ax config <app> · one run: --instance, --profile, --port,
--expose, --client server-only, AIORT_* · ax doctor <app>: each setting and who decided it",
        body: "- aio.toml is read when the app is built, never at run time: an edit needs a
  build. ax config <app> prints it whole, defaults in. Keys: ax docs aio-toml.
- The app's own flags (ax start <app> -- <flags>): --instance <name> (a private copy)
  · --profile <name> (a second home) · --port <n> · --host <addr> · --expose (the
  network, over TLS) · --route <path> · --client window|browser|server-only
  (no window, served until stopped) · --takeover · --quit.
- Variables: AIORT_DATA=<dir> (all the app's files there) · AIORT_PORT ·
  AIORT_LOG=debug · AIORT_DISPLAY · AIORT_GPU=software. All: ax docs environment.
- ax doctor <app>: each setting, who decided it, and whether the app that runs is
  the code on disk.",
    },
    Section {
        slug: "auth",
        title: "AUTH: who gets in, who calls, who sees",
        deep: true,
        min: "closed by default: a key, or accounts' sessions · a call: #[client(role = …, allow = f)] ·
a read: visible = f, #[server] · test each rule with TestCells::as_client",
        body: "(The examples in backticks compile: docs/agents.md, \"The brief's access and
error examples\".)
- Getting in: a served app asks for its key (data/sync.token), on loopback too.
  --expose opens the network, over TLS. A phone or another PC: [server] pairing = true,
  then ax pair <app>. [server] open = true: no key at all, said at each boot.
- People: [accounts] on = true (signup off unless said): sessions replace the key.
  The form: aio::kit::SignIn; who it is: aio::kit::use_user(). From a shell:
  ax auth <app> users | create <id> --role admin | passwd | unlock | revoke.
- Calling: the network reaches only #[client] methods. `#[client(role = \"admin\")]`
  asks for a role; `#[client(allow = own_doc)]` asks your fn, on the state as it is:
  `fn own_doc(d: &Docs, who: &Caller, doc: &str) -> bool`. The proven caller is
  cx.by(), never an argument.
- The shared key proves nobody: with it alone no role is ever held, and a
  client's name is a claim.
- Seeing: visible = f per viewer, #[server] fields never. Hiding a button is no rule.
- A server function says who: Access::Open, Signed, Role(..), Check(f).
- Prove each rule as the caller meets it: `t.as_client(&h, Caller { by:
  By::User(\"ana\".into()), role: None })`. A running app's: ax peer <app> --as ana.",
    },
    Section {
        slug: "errors",
        title: "ERRORS: match the code, never the words",
        deep: true,
        min: "a refusal (Err) is an expected no, a panic is a bug: both change nothing · match on
e.code (Code::AccessDenied…), None: the app's own, show e.why · ax errors → ax report → ax record",
        body: "- A failed call is an aio::Rejected: `match e.code` for code, e.why for people:
  `Some(Code::AccessDenied) => \"sign in to do that\".into()`. Code None: the app's own
  ensure!/reject!, its words meant to be shown: `_ => e.why.clone()` (the _ arm is
  needed: new codes may come).
- What to do: ACCESS_DENIED sign in · ACTION_REFUSED no such method: a page older
  than the app, or a typo · CONNECTION_LOST the call may have run: read the state
  before sending it again · TX_CONFLICT call again · DISPATCH_CLOSED the app is
  closing: later · EFFECT_TIMEOUT give the method #[long] · QUEUE_OVERFLOW too many
  calls wait offline · PERSIST_ERROR the disk: the log says why.
- Bugs, never to be caught and hidden: REDUCE_ERROR (a method panicked) · EFFECT_ERROR
  (its awaited I/O did) · INIT_ERROR, DESTROY_ERROR, HOOK_ERROR (a start, a stop, a
  reaction) · DISPATCH_LOOP (cells calling each other).
- Where it is: ax errors <app> · ax report <app> [id] · ax logs <app> <word>
  --since 2h · ax events <app> <cell> --diff.
- Then: ax record <app> <cell> bug.rs makes what it just did a test.
- All codes: ax docs errors#the-codes.",
    },
    Section {
        slug: "api",
        title: "API: every export, documented",
        deep: true,
        min: "cargo doc -p aio-rs --no-deps: every module, type and fn, with its docs, as HTML
files (read <target>/doc/aio/; never --open) · aio::prelude for the app's daily names",
        body: "- cargo doc -p aio-rs --no-deps documents every export from the code itself, so
  it can't drift: it ends with Generated <target>/doc/aio/index.html, files
  to read (never --open: that is a browser on the person's screen).
  use aio::prelude::* brings cell, methods, data, Cx, Effect, Mode, Handle,
  By, Caller, Rejected, Code, Result, ensure!/reject!.
- A plugin is a crate whose fn returns an aio::plugin::Plugin (its cells,
  routes, server fns, hooks); aio::plugin::compose(cells, http, vec![..])
  adds them under the app's: the app wins, a collision refuses the boot.
- Modules by job: testing (TestCells, TestUi), sync (Remote, serve), ui and
  kit (views), cli (command lines), config (aio.toml), auth, health, report,
  log, backup, blobs, cron, http, video.
- Who calls is one type, aio::Caller { by, role }: a #[client] rule, a
  visible = f filter and a server fn (fns::Req { who, ip, headers }, from
  Http::server_fn(F, Access, |req, args| ..)) all see it.
- Refusals are aio::Rejected { why, code } (reject!/ensure!/Rejected::new
  make one): the why names the cause and the fix; code is aio::Code
  (AccessDenied, ActionRefused, ConnectionLost, EffectTimeout…;
  #[non_exhaustive]) for aio-rs's own, None for the app's. Match on the
  code, never on the words.",
    },
    Section {
        slug: "cli",
        title: "CLI: an app's own command line",
        deep: true,
        min: "aio::cli::Spec + args() (typed flags, --help, did-you-mean, --json refusals) ·
fail(why, code, json) · Prompt (refuses without a terminal) · table, Style, Progress, Spinner, watch",
        body: "- let a = aio::cli::args(&Spec::new(\"todo\").command(\"add\", \"add one\")
  .rest(\"text\").flag(Flag::switch(\"json\")));  a.command, a.rest, a.on(\"json\"),
  a.text(\"url\"), a.number(\"n\"), a.list(\"tag\"), a.pos(\"id\"). --help/--version
  print and exit 0; a wrong invocation exits 2 (aio::cli::USAGE).
- fail(why, ERROR, a.json): `error: why` on stderr, or {\"error\"} on stdout.
- Prompt::std().ask/confirm/select/password refuse without a terminal: take
  the value as a flag instead.
- table(&[Column::left(\"id\")], &rows, Style::stdout()), Progress::new(n, label),
  Spinner::new(label), watch(&h.state(), |f| h.listen(f), render).",
    },
    Section {
        slug: "pitfalls",
        title: "PITFALLS: what goes wrong most",
        deep: true,
        min: "state read in a view's body (let n = x.get(); before rsx!) never changes on screen ·
I/O in a method · a HashMap in state · a changed [app] id · a test reading files
at run time · a refusal nobody took · sleeping in a test instead of TestCells::advance",
        body: "- State read in a view's body (let n = count.get(); then \"{n}\"): a body runs
  once, so it shows the first value for good. Read it inside rsx!
  (\"{count}\", {part(|c| &c.n)}) or in a memo; ax dev and ax test name the line.
- I/O, clocks, randomness or threads in a method: ax lint refuses them; use
  cx.now()/cx.id()/cx.rand() and effects.
- State with a HashMap: order differs between runs; use BTreeMap, or `aio::imbl` (feature `imbl`).
- Changing [app] id or a cell id: it is the data's identity; a new id is a
  new app with no data.
- A test reading files through CARGO_MANIFEST_DIR at run time: use
  include_str!/include_bytes!.
- TestCells/TestUi fail at the end on refusals nobody took: take the
  expected ones with failures().
- Waiting in real time in a cell test: TestCells::advance(Duration) moves
  the schedule and the effects' clock (rewind(d) steps it back); settle()
  runs effects to their end.
- Calling a method from a view without act!/Ui: the view isn't told.
- A signal read in an if let / while let / match scrutinee
  (X.read_untracked()…, X.read()) stays borrowed in its block: a write to
  X there panics (already borrowed). Bind it first: let v =
  X.get_untracked(); if let Some(id) = v { .. } (ax lint warns).
- spawn(..) ends with its component: a dialog that closes drops it (a
  toast after it never comes). Work that outlives it:
  aio::ui::spawn_forever(..), writing with try_write.
- set_data in ondragstart: the drop never sees it (the view runs after the
  browser's dragstart); put \"data-drag\": \"<id>\" on the dragged element, and
  the drop reads it with e.data_transfer().get_as_text().",
    },
];

/// A verb's about cut to its first clause (pure): its lines joined, a
/// leading flag's name dropped, up to the first `;`, `:` or `.` that ends a
/// word outside brackets, so a row never stops mid-sentence; past 100
/// characters, without its asides in parentheses.
fn gist(about: &str) -> String {
    let text = about.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = match text.starts_with("--") {
        true => text.split_once(": ").map_or(text.as_str(), |(_, t)| t),
        false => &text,
    };
    let (mut depth, mut parens, mut clause, mut bare) = (0, 0, String::new(), String::new());
    for (i, c) in text.char_indices() {
        if depth == 0 && matches!(c, ';' | ':' | '.') && text[i + 1..].starts_with(' ') {
            break;
        }
        let aside = parens > 0;
        match c {
            '(' => (depth, parens) = (depth + 1, parens + 1),
            ')' => (depth, parens) = (depth - 1, parens - 1),
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        clause.push(c);
        if !aside && parens == 0 {
            bare.push(c);
        }
    }
    match clause.chars().count() > 100 {
        true => bare.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ","),
        false => clause,
    }
}

/// The verbs section, from the table.
fn verbs() -> String {
    let w = VERBS.iter().map(|v| v.usage.len()).filter(|n| *n < 48).max().unwrap_or(0) + 4;
    let rows = VERBS.iter().map(|v| {
        let about = gist(v.about);
        if v.usage.len() < 48 { format!("ax {:<w$}{about}", v.usage) } else { format!("ax {}\n    {about}", v.usage) }
    });
    rows.collect::<Vec<_>>().join("\n")
}

/// How much of the brief.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Min,
    Page,
    Max,
}

impl Size {
    /// `--min` or `--max` (or neither); both is a contradiction, refused.
    pub fn of(min: bool, max: bool) -> Result<Self, String> {
        match (min, max) {
            (true, true) => Err("pick one size: --min, --max, or neither (the page)".into()),
            (true, false) => Ok(Size::Min),
            (false, true) => Ok(Size::Max),
            (false, false) => Ok(Size::Page),
        }
    }
}

/// The brief at `size`, or the one section `task` names (in full unless
/// `--min`); `list` the slugs; `json` the sections as data.
pub fn brief(task: Option<&str>, size: Size, list: bool, json: bool) -> Result<String, String> {
    let slugs: Vec<&str> = SECTIONS.iter().map(|s| s.slug).chain(["verbs"]).collect();
    if list {
        let rows: Vec<(String, &str, String)> = SECTIONS
            .iter()
            .map(|s| (s.slug.to_string(), if s.deep { "deep" } else { "page" }, s.title.to_string()))
            .chain([("verbs".to_string(), "page", "VERBS: every ax command".to_string())])
            .collect();
        if json {
            let sections: Vec<_> = rows
                .iter()
                .map(|(slug, size, title)| serde_json::json!({ "task": slug, "size": size, "title": title }))
                .collect();
            return Ok(serde_json::json!({ "version": env!("CARGO_PKG_VERSION"), "sections": sections }).to_string());
        }
        return Ok(rows
            .iter()
            .map(|(slug, size, title)| format!("  {slug:<8}  {size:<4}  {title}"))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    if let Some(t) = task
        && !slugs.contains(&t)
    {
        return Err(format!("no section `{t}`: {} (ax agent --list)", slugs.join(", ")));
    }
    let picked = |slug: &str, deep: bool| task.map_or(!deep || size == Size::Max, |t| t == slug);
    let mut parts: Vec<(&str, String, String)> = SECTIONS
        .iter()
        .filter(|s| picked(s.slug, s.deep))
        .map(|s| (s.slug, s.title.to_string(), (if size == Size::Min { s.min } else { s.body }).to_string()))
        .collect();
    if picked("verbs", false) {
        parts.push(("verbs", "VERBS: every ax command (ax help <verb>: one in full)".into(), verbs()));
    }
    if json {
        let sections: Vec<_> = parts
            .iter()
            .map(|(slug, title, body)| serde_json::json!({ "task": slug, "title": title, "body": body }))
            .collect();
        let size = format!("{size:?}").to_lowercase();
        return Ok(
            serde_json::json!({ "version": env!("CARGO_PKG_VERSION"), "size": size, "sections": sections }).to_string()
        );
    }
    let mut out = vec![format!("# aio-rs {} for agents (ax agent --list: the sections)", env!("CARGO_PKG_VERSION"))];
    out.extend(parts.iter().map(|(_, title, body)| format!("## {title}\n\n{body}")));
    Ok(out.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(size: Size) -> String {
        brief(None, size, false, false).unwrap()
    }

    #[test]
    fn the_list_is_text_or_the_same_rows_as_json() {
        let text = brief(None, Size::Page, true, false).unwrap();
        assert!(text.lines().last().unwrap().contains("verbs"));
        let json: serde_json::Value = serde_json::from_str(&brief(None, Size::Page, true, true).unwrap()).unwrap();
        let rows = json["sections"].as_array().unwrap();
        assert_eq!(rows.len(), SECTIONS.len() + 1);
        assert_eq!(rows[0]["task"].as_str(), Some(SECTIONS[0].slug));
        assert_eq!(rows.last().unwrap()["task"].as_str(), Some("verbs"));
    }

    #[test]
    fn the_brief_opens_with_the_rules_and_lists_every_verb() {
        let page = all(Size::Page);
        let rules = page.find("## RULES").unwrap();
        let shown = SECTIONS.iter().skip(1).filter(|s| !s.deep);
        assert!(shown.clone().all(|s| page.find(&format!("## {}", s.title)).unwrap() > rules));
        assert!(page.contains("NEVER kill by process match") && page.contains("## NEW") && page.contains("## SYNC"));
        assert!(page.contains("when the human asked to SEE the app, leave it running"), "the rule agents broke");
        assert!(page.contains("ax surface <app> --headless reads its views drawn"), "the no-window path");
        // Made from the table: it can't miss or invent a verb.
        for v in VERBS {
            assert!(page.contains(&format!("ax {}", v.usage)), "{}", v.name);
        }
        let min = all(Size::Min);
        assert!(min.len() < page.len() && min.contains("never kill by process match"));
        assert!(min.contains("leave running what the human asked to see"));
    }

    /// A verb's row is its first whole clause: the about's first line
    /// stopped mid-sentence ("…as it is, on any").
    #[test]
    fn a_verb_row_is_its_first_whole_clause() {
        assert_eq!(
            gist("a new app that runs, on any\nmachine (its own; README); --name: x"),
            "a new app that runs, on any machine (its own; README)"
        );
        assert_eq!(
            gist("--idle: wait until it is idle (an island too): nothing in flight"),
            "wait until it is idle (an island too)"
        );
        let long = "a PNG of the window (default <id>.png; --json: {file}), once it painted (--wait: up to s seconds, 10 by default), over the DevTools protocol";
        assert_eq!(
            gist(long),
            "a PNG of the window, once it painted, over the DevTools protocol",
            "past 100: no asides"
        );
        assert_eq!(
            gist(
                "the app's [build] targets (aio.toml), else an installable app for this OS (one-line change in ~13 s, ~14% bigger)"
            ),
            "the app's [build] targets, else an installable app for this OS"
        );
        let rows = verbs();
        assert!(
            rows.contains(
                "\n    a new app in ./<dir> that runs, tests and builds as it is, on any machine after a clone\n"
            ),
            "{rows}"
        );
        assert!(VERBS.iter().all(|v| !gist(v.about).is_empty()));
    }

    #[test]
    fn three_sizes_the_deep_sections_on_max_only() {
        let (page, max) = (all(Size::Page), all(Size::Max));
        for s in SECTIONS.iter().filter(|s| s.deep) {
            let head = format!("## {}", s.title);
            assert!(!page.contains(&head) && max.contains(&head), "{}", s.slug);
        }
        assert!(max.len() > page.len() && max.contains("## PITFALLS") && max.contains("## CLI"));
        assert_eq!(Size::of(true, false), Ok(Size::Min));
        assert_eq!(Size::of(false, false), Ok(Size::Page));
        assert!(Size::of(true, true).unwrap_err().contains("pick one size"));
    }

    #[test]
    fn one_section_or_the_list() {
        let one = brief(Some("debug"), Size::Page, false, false).unwrap();
        assert!(one.contains("## DEBUG") && !one.contains("## RULES") && !one.contains("## VERBS"));
        // A deep section by its slug, at any size.
        assert!(brief(Some("pitfalls"), Size::Page, false, false).unwrap().contains("## PITFALLS"));
        assert!(brief(Some("verbs"), Size::Page, false, false).unwrap().contains("ax state <app>"));
        let e = brief(Some("nope"), Size::Page, false, false).unwrap_err();
        let all = "rules, model, practice, test, debug, ship, new, cell, ui, sync, data, windows, run, auth, errors, api, cli, pitfalls, verbs";
        assert!(e.contains(&format!("no section `nope`: {all}")), "{e}");
        let list = brief(None, Size::Page, true, false).unwrap();
        assert_eq!(list.lines().count(), SECTIONS.len() + 1);
        assert!(
            list.lines().next().unwrap().starts_with("  rules ") && list.contains("  cli       deep  CLI"),
            "{list}"
        );
    }

    /// The UI section's examples (its `code` spans) are the guide's
    /// compiled ones: each in docs/agents.md's Rust blocks, a doctest of
    /// aio, so it builds; a NO bullet's in its compile_fail blocks, so it
    /// doesn't. Whitespace aside: the brief wraps its lines.
    #[test]
    fn every_view_example_the_brief_shows_compiles_and_each_refused_one_fails() {
        let squash = |s: &str| s.split_whitespace().collect::<String>();
        let (mut builds, mut fails, mut open) = (String::new(), String::new(), None);
        for line in include_str!("../../../docs/agents.md").lines() {
            if let Some(info) = line.strip_prefix("```") {
                open = if open.is_some() { None } else { Some(info) };
                continue;
            }
            match open {
                Some(i) if i.contains("compile_fail") => fails.push_str(&squash(line)),
                Some(i) if i.starts_with("rust") => builds.push_str(&squash(line)),
                _ => {}
            }
        }
        let ui = SECTIONS.iter().find(|s| s.slug == "ui").unwrap().body;
        let (mut shown, mut refused) = (0, 0);
        for bullet in ui.split("\n- ") {
            let spans: Vec<&str> = bullet.split('`').skip(1).step_by(2).collect();
            assert_eq!(bullet.matches('`').count() % 2, 0, "an unclosed ` in: {bullet}");
            let no = bullet.starts_with("NO");
            for code in spans {
                let (blocks, what) = if no { (&fails, "a compile_fail block") } else { (&builds, "a compiled block") };
                assert!(blocks.contains(&squash(code)), "the brief shows `{code}`, in no {what} of docs/agents.md");
                *(if no { &mut refused } else { &mut shown }) += 1;
            }
        }
        assert!(shown >= 10 && refused >= 2, "{shown} examples, {refused} refused");
        // The rules 0.4.2's brief had wrong: markup it said didn't exist.
        assert!(!ui.contains("no if let") && ui.contains("`if let Some(n)") && ui.contains("`match page.get()"));
        for (slug, least) in [("auth", 4), ("errors", 3)] {
            let body = SECTIONS.iter().find(|s| s.slug == slug).unwrap().body;
            let spans: Vec<&str> = body.split('`').skip(1).step_by(2).collect();
            assert!(spans.len() >= least, "{slug}: {spans:?}");
            for code in spans {
                assert!(
                    builds.contains(&squash(code)),
                    "the brief shows `{code}`, in no compiled block of docs/agents.md"
                );
            }
        }
        // The test section's: typed calls, not the by-name ones a guess makes.
        let test = SECTIONS.iter().find(|s| s.slug == "test").unwrap().body;
        let spans: Vec<&str> = test.split('`').skip(1).step_by(2).collect();
        assert!(spans.len() >= 2 && spans[0].contains("t.cell::<Todo>()"), "{spans:?}");
        for code in spans {
            assert!(builds.contains(&squash(code)), "the brief shows `{code}`, in no compiled block of docs/agents.md");
        }
    }

    #[test]
    fn json_has_the_same_sections_addressable() {
        let v: serde_json::Value = serde_json::from_str(&brief(None, Size::Min, false, true).unwrap()).unwrap();
        assert_eq!(v["size"], "min");
        let tasks: Vec<&str> = v["sections"].as_array().unwrap().iter().map(|s| s["task"].as_str().unwrap()).collect();
        assert_eq!(
            tasks,
            ["rules", "model", "practice", "test", "debug", "ship", "new", "cell", "ui", "sync", "data", "verbs"]
        );
        assert_eq!(v["sections"][0]["body"], SECTIONS[0].min);
        let one: serde_json::Value =
            serde_json::from_str(&brief(Some("cli"), Size::Max, false, true).unwrap()).unwrap();
        assert_eq!(
            (one["sections"].as_array().unwrap().len(), &one["sections"][0]["task"]),
            (1, &serde_json::json!("cli"))
        );
    }
}
