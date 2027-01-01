# Testing

<!-- ask: choose the kind of test to write -->

Tests run in-process against the real cell: the same store, methods,
invariants, effects and views the app runs. `ax test <app> [filter]` runs
an app's tests (`cargo test` works too). `aio::testing` is aio-rs's
`testing` feature, which the tests get as a dev-dependency, so the app's
own builds never compile the test kit; `ax create` writes the line, and
makes an app whose template already has a cell test and a UI test:

```toml
[dev-dependencies]
aio = { package = "aio-rs", version = "0.8.5", features = ["testing"] }
```

Tests that use `aio::testing` without it don't build; `ax lint` names the
first such line and the fix.

| Page | Covers |
|---|---|
| [Testing cells](cells.md) | `Handle::memory`, `TestCells`: refusals, seeds, effects, virtual time, schedules, boot, migrations, access rules, fuzzing |
| [Testing views](ui.md) | `TestUi`: the real views in a headless page, names, clicks, keys, waits, shots, video, canvas |
| [Cassettes](cassettes.md) | an effect's I/O recorded once and replayed |
| [Servers, sync and many apps](multi-app.md) | `TestServer`, `Sim`: routes, sign-in, synced copies, cuts, several apps |
| [Lint and proving the tests](lint.md) | `ax lint`, and tests that can go red |
| [Proving the tests](proving.md) | the mutation ledger: breaks planted in the source and in a built `.deb`, each caught by a named test |
| [Real machines](labs.md) | `ax build --smoke`, `ax lab`: the built app on Windows, macOS, Linux |

Which harness:

- a method's logic, a refusal, an invariant: a `Handle::<C>::memory()`;
- effects, schedules, several cells, access rules, migrations:
  `TestCells` (a virtual clock: a 10-minute schedule runs at once);
- what a person sees and clicks: `TestUi`;
- the wire, HTTP routes, server functions, sync under bad networks:
  `TestServer` and `Sim`.

| aio | aio-rs | For |
|---|---|---|
| `testCell` | `Handle::<C>::memory()` | one cell's methods |
| `bootCells` + `advance` | `aio::testing::TestCells` | cells, effects, schedules on a virtual clock |
| `t.as(user)` | `TestCells::as_client(&h, caller)` | access rules as a network caller meets them |
| `t.fuzz` | `TestCells::fuzz`, `fuzz_methods` | seeded random calls against invariants |
| `t.init`, `expect.effects`, `perfBudget` | `TestCells::reset`, `last_effects`, `budget` | a cell reset mid-test, the last call's effects, a per-test budget |
| `testIO` | `aio::testing::TestIo` | a command-line run: stdin, a terminal or not, colour, what was written |
| `testApps` | `aio::testing::TestApps` | several apps, each its own dirs and server |
| `smoke()` | `aio::testing::smoke(bundle)` | the built bundle started and stopped, in a test |
| `testUI` | `aio::testing::TestUi` | views in the real page, headless |
| `testServer` | `aio::testing::TestServer` | real HTTP and WebSocket on loopback |
| `testMultiClient` | `aio::testing::Sim` | a server and synced copies under seeded cuts |
| `cassette` | `aio::cassette::Cassette` | an effect's I/O recorded once, replayed after |
| `testBrowser` | `aio::testing::TestBrowser` | a headless Chromium a test owns (the web build) |
| (the app's own) | `aio::testing::usb` | fake USB devices `aio::hw` talks to ([USB devices](../devices/usb.md#in-tests)) |
| `aiol` | `ax lint` | what types can't check: impure methods, credentials, hooks, a11y |

## Running tests

```sh
ax test notes                      # every test of the app (cargo test on each of its packages)
ax test notes adds                 # the tests whose name contains "adds"
ax test notes --video videos/      # and a video of each UI test
ax test notes --jobs 4             # four test binaries, and at most four UI pages, at a time
cargo test -p notes --lib          # plain cargo works too
```

- `ax test <app> [filter]` runs `cargo test` on every package of the app
  (its library holds the tests, its launcher the binary) and fails when
  no test ran: a green run tested something. What follows `--` goes to
  each test binary, as `cargo test`'s: `ax test notes -- --nocapture`.
- `--video out` records each UI test without changing it (a folder: one
  video per test; a `.mp4` or `.webm` file: one video), `--pace ms` per
  step on screen (800). See [a video of a test](ui.md#a-video-of-a-test).
- Built once, the app's test binaries run side by side where CPUs are
  free (half of the free ones at once, at least a quarter of all), each
  as `cargo test` runs it: its folder, its variables. Each one's output
  shows whole as it ends, and a failure at the end names the targets.
  Tests of two files may then run at the same time: give each its own
  port and files, as tests in one file need. `--jobs n` (or
  `AIO_TEST_JOBS=n`) runs n at once and opens at most n UI pages at once;
  `--jobs 1` runs them one by one, their output shown as it comes, and so
  do `--video` and `-- --nocapture`.
- UI tests need the pinned Electron runtime: `ax setup` fetches it once.
  They run headless, in parallel like any test (a hidden page per
  `TestUi`). The browser is kept warm between runs: one per user (its
  socket in a folder only that user may enter; on Windows a named pipe
  whose DACL admits only that user, as an app's door's, checked before
  a test sends a byte), per runtime, flags and aio-rs version, each
  test's pages closed when it ends, and it quits after 5 minutes with no
  test, so a run after an edit starts no browser (the template's two
  tests: ~0.7 s, ~1.6 s with a browser of their own; `AIO_TEST_WARM=0`
  starts one per test binary). One that is stuck (it greets no test in
  10 s) is ended and replaced, unless another test process still uses it:
  then the run starts its own; one that stops answering in a run fails
  the test it was in, and the next test gets another. A page draws on the CPU (WebGL
  too), so the pages open at once on the machine, across test binaries
  and runs, are as many as there were CPUs free when the first opened,
  at least a quarter of the CPUs (or `ax test`'s `--jobs`,
  `AIO_TEST_JOBS`): more at once than there is CPU for left each waiting
  for a frame. A test that waits longer than 3 s for its turn says so on
  stderr, captured output or not: who has the pages open, how many tests
  wait behind it, the machine's load and the setting. The wait counts
  against no timeout of the test. A call the browser doesn't
  answer in 30 s fails, saying how busy the machine was;
  `AIO_TEST_TIMEOUT=60` waits longer.
- Where tests go: a cell's tests in a `#[cfg(test)] mod tests` beside it
  (the template's shape), cross-cell and server tests in `tests/*.rs`.
  `cargo test --lib` is the fast loop; the whole run is the gate.
- A test that measures time fails on a busy machine. Put it in a module
  named `quiet` (`mod quiet { #[test] fn … }`): `ax test` runs those last,
  one at a time, with nothing beside them. Where the app's own timers are
  what is waited for, `advance` moves them with no time at all
  ([UI tests](ui.md)).
- One integration test binary per crate once there are more than a few.
  Each `tests/<name>.rs` is its own binary that links the whole app: 90
  of them in a CAD app were ~220 MB each, ~18 GB written to disk per test
  build. Put the files in `tests/it/` with a `tests/it/main.rs` of
  `mod <name>;` lines: cargo builds and links one, and `cargo test <name>::`
  still runs one file's tests. What it costs: the files share one process
  (environment variables, the current folder, a panic hook, statics), a
  crash or a compile error in one stops all. Small apps can keep Rust's default; past 4
  binaries `ax lint` and `ax test` say so, with the size each costs.

## What a test leaves running

A test that ends while something it started still runs is named on
stderr (aio's leak sanitizers):

```text
[aio test] tests::loads left running: effect Feed.fetch, a task (tokio::spawn),
process `sleep 600` (pid 4242). End what a test starts (…)
```

- What is seen: an effect still running and a task an effect or a view
  spawned (`tokio::spawn`), as the `TestCells` or `TestUi` goes; a child
  process the test's thread started, as the test ends (Linux). What a
  cell owns (`own`) ends with it, a child killed but not waited for is
  no leak, and a test that failed is told nothing more.
- What isn't: threads, open files and sockets, and processes a thread of
  the test's own started. Nothing says which of the tests running side by
  side they are of.
- `AIO_TEST_LEAKS=fail` fails such a test, for a CI run: there a child
  process must have ended as the test's last `TestCells` or `TestUi` goes,
  so declare its guard after the harness, or before it starts it.

## Test harness safety

The 2026-12-16 freeze came from a test helper, not from the library: a
pre-`main` constructor scrubbed every `AIO_*` env var, stripping the
`AIO_GTK_CHILD` guard that tells a re-executed GTK test it is the child. The
child took the parent branch again and spawned Xvfb plus another child
forever. Keep helpers that touch shared state or re-exec bounded:

- **Scrub by allow-list.** `crates/*/tests/common/mod.rs` clears ambient
  caller state before `main`; it removes only the app-runtime namespace
  `AIORT_*`, except the watched-child protocol flag `AIORT_WATCH_FD` (the
  parent passes it to a child it expects to outlive it until the watch
  closes). Never scrub `AIO_*` or any prefix used as a test-child protocol
  (`AIO_GTK_CHILD`, `AIO_TEST_*`, `AIO_LEAKS_CHILD`, …). Keep all copies of
  `common/mod.rs` identical; `scripts/test-hygiene` checks both.
- **Pass child mode explicitly and fail closed.** A test that re-execs
  `current_exe()` must tell the child it is the child (prefer an argument or
  a dedicated non-ambient flag), bound recursion depth, and panic when the
  child guard is missing instead of falling back into the parent branch.
- **Bound the child.** Give it a timeout, kill its process group on failure,
  reap it, and leave no Xvfb/child behind.
- **Test the global mutator.** A constructor (`#[unsafe(link_section =
  ".init_array")]`), `env_clear`, or prefix-based `remove_var` gets a pure
  predicate and a unit test of what is removed and what stays.
- **Run with a guard.** Locally and in CI keep test runs bounded:
  `timeout --kill-after=10 180 cargo test …`; where systemd user scopes exist,
  `systemd-run --user --scope -p TasksMax=1024 -p MemoryMax=32G -- <command>`
  stops a runaway fork bomb from taking the desktop down. `./ci.sh test`
  runs the GTK self-reexec tests first under `timeout`; `./ci.sh lint` runs
  `scripts/test-hygiene`.

## Cells

```rust
use aio::prelude::*;
use aio::testing::{RandomCall, Rng, TestCells};
use serde_json::{Value, json};

#[cell(persist)]
pub struct Account {
    pub balance: u64,
}

#[methods]
impl Account {
    pub fn deposit(&mut self, n: u64) {
        self.balance += n;
    }

    pub fn withdraw(&mut self, n: u64) -> Result {
        ensure!(n <= self.balance, "not enough");
        self.balance -= n;
        Ok(())
    }
}

fn amount(r: &mut Rng) -> Value {
    json!([r.below(300)])
}

# fn main() {
// One cell, its typed calls; a refusal is a value to assert on.
let h = Handle::<Account>::memory();
h.deposit(100).unwrap();
assert_eq!(h.withdraw(500).unwrap_err().why, "not enough");

// Seeded random calls: a panic, or a state the check refuses, names the seed.
let money: [RandomCall; 2] = [("deposit", &amount), ("withdraw", &amount)];
let mut t = TestCells::new();
let a = t.cell::<Account>();
let calls = t.fuzz(&a, 42, 200, &money, |s| s.balance < 60_000);
assert_eq!(calls.len(), 200);

// A cell booted from a state of your choosing.
let rich = t.seeded::<Account>(json!({"balance": 5}));
assert_eq!(rich.state().balance, 5);
# }
```

- `TestCells` holds effects until `settle()`, so a test first sees what a
  call asked for (`t.effects()`), and moves schedules only on
  `advance(d)`. Effects' timers (`aio::time::sleep`, timeouts) run on the
  same virtual clock: a 10 s backoff settles at once.
- A schedule or effect whose call fails fails the test at its end unless
  the test took it with `t.failures()`: nothing fails silently.
- `t.saved::<C>(version, json)` boots from data an older version saved,
  as the app's boot does, migration included.
- `aio::testing::fails(|| ..)` returns the message of a failure a test
  expects.
- Fixtures come in with `include_str!` / `include_bytes!`, never read from
  the source folder at run time.

## Views

```rust,no_run
use aio::act;
use aio::testing::TestUi;
use aio::ui::prelude::*;

#[aio::cell(persist, id = "counter")]
pub struct Counter {
    pub count: i64,
}

#[aio::methods]
impl Counter {
    pub fn add(&mut self, by: i64) {
        self.count += by;
    }
}

aio::client!(Counter, counter);

#[component]
fn App() -> View {
    use_live();
    let n = part(|c| &c.count);
    rsx! {
        h1 { "data-t": "count", "{n}" }
        button { onclick: move |_| act!(add(1)), "Add" }
    }
}

# fn main() {
let mut ui = TestUi::new(App);
ui.click("AddButton"); // named from its label and role
assert_eq!(ui.text("count"), "1");
assert_eq!(HANDLE.read_untracked().state().count, 1, "the cell, not only the page");
# }
```

`TestUi::new(App)` mounts the app in a hidden page of the pinned Electron
runtime, headless, with real layout and CSS (`ax setup` fetches the
runtime once). It drives the page as a person does:

- **Find**: `t` is a `data-t` handle, an automatic name made from the
  label and role (`SaveButton`, `EmailInput`), `outer/t`,
  `text=Skip this version` or `css=.rows li:nth-child(2)`; it must match
  exactly one element. `names()`, `handles()`, `present(t)`, `count(css)`.
- **Act**: `click`, `dblclick`, `hover`, `drag_to`, `wheel`, `scroll`,
  `type_text` (literal, `\n` is no Enter), `paste`, `set_value`, `clear`,
  `select`, `check`, `focus`, `press(t, "ctrl+s")`, `press_key`.
- **Read**: `text`, `value`, `attr`, `style`, `rect`, `checked`,
  `disabled`, `expanded`, `focused`, `html`, `contrast`, `surface()`.
- **Wait**: `until_text(t, s)`, `until_contains`, `until(..)`, `settle()`
  (a pending background render), `wait(duration)`.
- **Measure**: `components()` (each component's renders), `wire_bytes()`,
  `shot()` (a PNG once transitions ended, `Mount::no_scrollbars()` for
  pixel-stable shots).
- A refusal nobody looked at fails the test at its end; take the expected
  ones with `failures()`.
- `ax test <app> --video <dir>` records each UI test (`--pace ms` per
  step on screen).
- **Mount**: `aio::testing::Mount::default().size(390, 844).dark()
  .no_scrollbars().before(|| seed()).network(&["api.example.org"])
  .app(App)`; `TestUi::with(Component, props)` mounts one component
  alone. By default a UI test refuses the real network: requests
  elsewhere are cancelled and fail the test.
- **The cell beside the page**: `expect_cell(&HANDLE.read_untracked(), "saved", |c|
  ..)` waits until the cell holds; `read(&GLOBAL)` reads a global signal.
- **When it fails**: the message shows the screen as text (`surface()`)
  and writes a trace (the steps, the page's warnings and errors) under
  the temp folder's `aio-traces/<binary>/<test>`.
- **A served cell under the page**: `TestServer::ui_source(user,
  latency)` gives the view a copy over the real wire, with latency each
  way; the server decides who may call what, and its refusals are the
  test's.

## Servers and sync

```rust
use aio::prelude::*;
use aio::testing::{RandomCall, Rng, Sim, TestServer};
use serde_json::{Value, json};

#[cell(persist, shared)]
pub struct Tally {
    pub n: i64,
}

#[methods]
impl Tally {
    #[client]
    pub fn add(&mut self, by: i64) {
        self.n += by;
    }
}

fn small(r: &mut Rng) -> Value {
    json!([r.below(10)])
}

# fn main() {
let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
rt.block_on(async {
    // A real server on loopback, a fresh key, two real synced copies.
    let server = TestServer::start(Handle::<Tally>::memory(), Default::default()).await.unwrap();
    let (ana, bo) = (server.client("ana").await.unwrap(), server.client("bo").await.unwrap());
    ana.add(2).unwrap();
    bo.add(3).unwrap();
    server.converged(&[&ana, &bo]).await; // online, nothing waiting, the server's state
    assert_eq!(server.state().n, 5);
    let stranger = server.fetch_with("GET", "/ws", &[], "").await.unwrap();
    assert_ne!(stranger.status, 200, "no key, no socket");

    // Three copies over lines a seeded script cuts and heals.
    let calls: [RandomCall; 1] = [("add", &small)];
    let mut sim = Sim::start(Handle::<Tally>::memory(), 3, 7).await.unwrap();
    let script = sim.run(60, &calls, |t| t.n >= 0).await;
    assert!(!script.is_empty(), "a failure would name seed 7 and this script");
});
# }
```

- `TestServer::start(handle, http)` serves a cell as the app does, in a
  sandbox; `start_with(handle, opts)` takes `aio::sync::Options`
  (accounts, limits). `fetch` sends a request with the key, `fetch_with`
  with exactly the headers given (none: a stranger); an answer not whole
  in 5 s is a `TimedOut` error. `page()` is a browser page that keeps
  the cookies the server set (sign-in flows).
- `Sim::start(handle, clients, seed)` then `.run(steps, &calls, holds)`:
  each step a client calls (predicted at once, sent when its line is up),
  the server's own code calls, a line is cut or healed, or time passes;
  then every line heals and every copy must settle on the server's state,
  which `holds`. The same seed is the same script, whatever the timing.

## Recorded I/O

```rust
use aio::cassette::Cassette;

async fn price(item: &str) -> Result<u64, String> {
    Ok(item.len() as u64 * 100) // a real HTTP call in the app
}

# fn main() {
let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
rt.block_on(async {
    let rec = Cassette::record(None);
    let p: u64 = rec.call("price", &"tea", || price("tea")).await.unwrap();
    let play = Cassette::replay(&rec.text()).unwrap(); // include_str! of a saved tape
    let again: u64 = play.call("price", &"tea", || async { Err::<u64, _>("not called") }).await.unwrap();
    assert_eq!(p, again);
});
# }
```

`Cassette::open(path)` records on the first run and replays from then on
(`save()` writes it); `Cassette::passthrough()` calls through and records
nothing (the app's own build). A call is matched by its id and its
arguments: a call the tape lacks fails loudly, never reaches the network,
and errors are recorded and replayed like answers.

## Tests from a running app

- `ax record <app> <cell> <file> [range]` writes a Rust test from what
  the running app's cell just did: booted on the state before the range,
  its calls made again, the state they left asserted.
- `ax expect <app> <cell> <path> eq <value> [--wait 5]` asserts on the
  live state from a script (exit 1 when it fails); `ax call` drives it.
- `ax surface <app>`, `ax trigger <app> <path> click`, `ax shot <app>`
  drive and look at the running window as `TestUi` does a test's.
- `ax expect-ui <app> <path> eq|contains <text>` (`present`, `absent`;
  `--wait s`) asserts on what the window shows, in `TestUi`'s words, and
  `ax wait <app> --idle` waits until the app has nothing in flight and its
  window is still: a script's steps without a `sleep`
  ([ax expect-ui](../clients/ax.md#ax-expect-ui), [ax wait](../clients/ax.md#ax-wait)).
- `ax lint [dir]` checks what types can't: credentials in shared fields,
  impure methods (clock, files, threads), hooks, accessibility, cell ids,
  plus clippy; `--safe-fix` applies the safe fixes.

## Common mistakes

- `std::thread::sleep` in a test to "wait for" an effect: use
  `t.settle()`, `t.advance(d)`, `ui.until_text(..)` or `converged`.
- Ignoring refusals: a refusal nobody took fails the test at its end; take
  the expected ones with `failures()` and assert on them.
- Reading fixtures from the source tree at run time: use `include_str!`
  so the test runs from any folder (and in `ax test` on another machine).
- One `TestUi` app instance per test: globals are fresh each mount, so
  don't share state between tests through them.
- Testing a canvas or 3D view by its pixels: keep its state in a cell and
  test the cell; check the drawing with `shot()` against a saved image.

## What each tier proves

| Tier | Proves | Doesn't prove |
|---|---|---|
| `Handle::memory`, `TestCells` | the methods, invariants, effects, schedules, boot order and migrations, on a virtual clock | the wire, the page |
| `TestUi` | the views in the window's engine: layout, focus, forms, what a person can click and read | the real wire (unless `ui_source`), the OS window |
| `TestServer`, `Sim` | the key, `#[client]` rules, sign-in, the wire encoding, sync under cuts | a second process, the installed app |
| `ax build --smoke` | the bundle starts, opens its window and stops cleanly on that OS | that it looks right |
| `ax lab` | nothing on its own: a person looks | |

Use the cheapest tier that can fail for the bug at hand, and one more
above it for the path the app takes: a refusal in a cell test, the
button that shows it in a view test.

## Every test runs in a sandbox

`TestCells`, `TestUi` and `TestServer` each hold an
`aio::paths::Sandbox`: while one lives, the process runs in a fresh temp
world (`<temp>/aio-test-<pid>-<id>`), its home and every OS data dir
aio-rs would use under it. Opening app data under the person's real home
is refused (`a test may not touch real app data: …`), and nothing is
opened in the person's browser or apps. The last sandbox dropped removes
the world.

- `aio::paths::sandbox()` enters (or shares) the same world in a test of
  your own; `aio::paths::in_sandbox()` says which world runs, for code
  that must pick a simulated device over real hardware.
- The person's folders as app code reads them: `aio::paths::user_home()`
  (`HOME`, else `USERPROFILE`) and `aio::paths::xdg_data_home()`
  (`XDG_DATA_HOME`, else `~/.local/share`) answer the sandbox's in a test.
  `std::env::var("HOME")` (or an `XDG_*_HOME`) still names the person's
  real ones: `ax lint` warns on it.
- `in_sandbox()` is the guard for every side effect a test must not
  have: a process the app starts (a root helper, an installer), a write
  outside the app's own dirs (`/etc`, a system service). A UI test clicks
  "Apply" as a person does, so the code behind it must check. In the test
  world `aio::process::Command` refuses a program that raises privileges
  (`pkexec`, `sudo`, `doas`, `su`); `std::process::Command` is not watched.
- The shell's own side effects need no guard: in the test world
  `aio_shell::desktop::notify` shows nothing and answers `Ok` (a blank
  title is still refused), and `tooltip` and `icon` only keep what they
  were given (`icon_state()` reads it back).
- Other running apps: in the test world `aio::peer::Peer::find` and
  `aio::compat::AioPeer::find` see only apps whose data is in it (a
  `TestServer`'s, an `AppDirs::at` in a temp dir); the person's running
  apps are out of reach, so a test passes or fails the same on any
  machine. A test that must call one (an integration check against a
  real service) says so: `aio::paths::reach_running_apps()`, until the
  world ends; its own data stays in the sandbox. Outside the test world
  (a plain `#[test]` with no harness) the app has no dirs:
  `aio::paths::app_dirs()` fails `no app dirs yet`, and so does an
  `AioPeer` call, which files this app's identity in them.
- Tests that share one world of the process (a demo world the app
  builds, a `static` they change) take it in turn:
  `let _world = aio::testing::exclusive();`, once per test (a second take
  while the first lives fails the test); the others still run in parallel.
- A test that needs hardware puts the transport behind a trait and gives
  the test world a simulated device, or replays a [cassette](cassettes.md).
- A UI test's page and aio-rs's own outbound requests are held to this
  machine and the hosts its mount allows
  ([the network](ui.md#the-network)).

## Where temporary files go

| What | Where | Removed |
|---|---|---|
| a test's world (data, home) | `<temp>/aio-test-<pid>-<id>` | when its last harness drops |
| a failed UI test's trace | `<temp>/aio-traces/<test binary>/<test>/ui-<time>.json` (20 kept) | when the test passes again |
| a UI test video | where `--video` says | never: it is yours |
| a `TestBrowser` profile | a temp folder | when it drops |

`<temp>` is the OS's temp folder (`TMPDIR` on Linux and macOS). Nothing
a test makes lands in the person's home, so a run leaves nothing to clean
up but what it was asked to write.

## API

`cargo doc -p aio-rs --no-deps --all-features --open`: `aio::testing`
(`TestCells`, `TestUi`, `Mount`, `TestServer`, `TestApps`, `Sim`,
`TestBrowser`, `TestIo`, `patches`, `call_all`, `smoke`, `fails`,
`totp_code`), `aio::cassette`.
