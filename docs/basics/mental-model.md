# The mental model in one page

aio-rs has eight ideas. Everything else is built from them.

```
        person's click / key / API call / schedule
                         |
                         v
   +--------------------------------------------------+
   |                    ax / app                      |
   |  View (rsx!)  <-- Signal / act! --  Handle/Cell  |
   |       ^                                  |       |
   |       | render                           | call  |
   |  Component                              v       |
   |                                    Method       |
   |                                      |          |
   |                              +-------+-------+  |
   |                              |  Cell state   |  |
   |                              +-------+-------+  |
   +--------------------------------------|----------+
                                          v
                                   Event log + snapshots
                                   (Store: state.db)
                                          |
                         +----------------+----------------+
                         |                                 |
                    Effect / task                    sync / wire
                    (async work,                     (clients, server,
                     schedules)                      peers, browser)
```

1. **Cell**: the app's saved state, a plain Rust struct with
   `#[cell(persist)]`. A cell is the unit of replay, storage and sync.
2. **Method**: a function on a cell (`#[methods]`). It runs on a copy of the
   state; it commits only when it returns `Ok` and invariants hold, and then
   its event is appended to the log. One call is atomic.
3. **Event log**: the truth on disk. Boot = newest snapshot + events after
   it. Replay is exact because a method's outside inputs (`cx.time()`,
   `cx.id()`, `cx.rand()`) are recorded with the call.
4. **Effect / schedule**: work a method asks for after it commits (async
   call, `#[every]`, timer). Effects live outside the state and never change
   replay; a cell that never saves sets `persist = false`.
5. **View / component**: a pure function of state (`#[component]`,
   `rsx!`). It describes DOM; air renders it into the window or page and
   patches what changed.
6. **Signal / `act!`**: a view's local state (`use_signal`), and the bridge
   that calls a method and redraws. Server/live state reaches a view through
   a cell handle; ephemeral view state is a signal.
7. **Door / handle**: the running app's local socket for `ax` and tools
   (`ax state`, `ax call`, `ax surface`, `ax trigger`), and `Handle<T>` in
   Rust. A door talks JSON messages to the same methods; release builds give
   clients only `#[client]` methods.
8. **Shell / `ax`**: the one binary that builds, runs and inspects the app
   (`ax dev`, `ax test`, `ax start`, `ax build`, `ax release`). It pins
   aio-rs in the app's `Cargo.toml`, checks compatibility from the generated
   release table, and keeps the runtime and dev loop out of your code.

**The rule of thumb:** put whatever must survive a restart or sync in a
**cell**; put temporary UI state in a **signal**; put I/O in an **effect**;
put rendering in a **view**. Then `ax test` proves cells and `TestUi` proves
the page without a real screen.
