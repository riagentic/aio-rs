# The guide, by question

<!-- Made by `scripts/docs-check --write` from the `ask:` line under each heading: edit it there. -->

What you want to do, and where the guide says how. `ax docs <your words>`
searches it and the whole guide offline, for the aio-rs your app builds on.

## Get started

| I want to… | Read |
|---|---|
| know whether aio-rs fits my app | [When to use aio-rs, and when not](basics/when.md) |
| install ax and Rust | [Install and set up](basics/setup.md) |
| start an app when the machine boots | [Install and set up: Run at startup, or as a service](basics/setup.md#run-at-startup-or-as-a-service) |
| uninstall ax or an app | [Install and set up: Uninstalling](basics/setup.md#uninstalling) |
| build my first app | [Quickstart](basics/quickstart.md) |
| understand what a cell is | [Concepts](basics/concepts.md) |
| know where my code runs: the window, the server, the page | [Architecture: Where each part of the code runs](basics/architecture.md#where-each-part-of-the-code-runs) |
| copy a short recipe for a common task | [Cookbook](basics/cookbook.md) |
| set my app's version number | [Versions and stability: Your app's version](basics/versioning.md#your-apps-version) |

## State

| I want to… | Read |
|---|---|
| know every flag a cell takes | [Cells and methods: Flags](state/cells.md#flags) |
| compute a value from the state, or refuse a state that breaks a rule | [Cells and methods: Derived values and invariants](state/cells.md#derived-values-and-invariants) |
| allow only some steps from one state to the next (a state machine) | [Cells and methods: State machines](state/cells.md#state-machines) |
| refuse a call and say why | [Methods in depth: Results and refusals](state/methods.md#results-and-refusals) |
| use the clock, a random value or a new id in a method | [Methods in depth: `cx`: the outside world, recorded](state/methods.md#cx-the-outside-world-recorded) |
| change several cells together | [Methods in depth: Work across cells](state/methods.md#work-across-cells) |
| run code when the app starts or stops | [Lifecycle: `#[on_start]` and `#[on_stop]`](state/lifecycle.md#on_start-and-on_stop) |
| react when another cell changes | [Composition: Observe: react to another cell](state/composition.md#observe-react-to-another-cell) |
| do I/O from a method: files, network, a slow call | [Effects, async methods and notifications: An effect](state/effects.md#an-effect) |
| write an async method that awaits | [Effects, async methods and notifications: Async methods](state/effects.md#async-methods) |
| send a notification or a toast | [Effects, async methods and notifications: Telling people](state/effects.md#telling-people) |
| run something every few minutes, or at a time of day | [Schedules, real-time and heavy work: Declared schedules](state/scheduling.md#declared-schedules) |
| run heavy work without freezing the window | [Schedules, real-time and heavy work: Heavy work off the cell's thread](state/scheduling.md#heavy-work-off-the-cells-thread) |
| stream, or write state many times a second | [Schedules, real-time and heavy work: Real time and high-frequency state](state/scheduling.md#real-time-and-high-frequency-state) |
| share state between devices through a server | [Sync, clients and access: A server and two copies](state/sync.md#a-server-and-two-copies) |
| answer an HTTP request, or call a function on the server | [Sync, clients and access: Server functions and routes](state/sync.md#server-functions-and-routes) |
| find and pair devices on the local network | [Sync, clients and access: Pairing and discovery](state/sync.md#pairing-and-discovery) |
| show each user only their own rows | [Visibility and contexts: Per-user and per-role views](state/visibility.md#per-user-and-per-role-views) |
| reuse cells and routes in several apps | [Plugins and other apps: Plugins](state/plugins.md#plugins) |

## Data

| I want to… | Read |
|---|---|
| choose what is saved and what is not | [Persistence: What is saved](persistence/README.md#what-is-saved) |
| limit how much history is kept | [Persistence: History](persistence/README.md#history) |
| rename, retype or drop a saved field (a migration) | [Persistence: Changing the shape](persistence/README.md#changing-the-shape) |
| find where an app keeps its data | [Files, backups and restore: Where files live](persistence/files.md#where-files-live) |
| back up and restore an app's data | [Files, backups and restore: Backups](persistence/files.md#backups) |
| store and query many rows with SQL | [Tables, SQL and blobs: A cell's rows as a table](persistence/sql.md#a-cells-rows-as-a-table) |
| store files, pictures and other big data | [Tables, SQL and blobs: Blobs, files and big data](persistence/sql.md#blobs-files-and-big-data) |
| keep working offline and merge later | [Offline and merging: Working offline](persistence/offline.md#working-offline) |

## UI

| I want to… | Read |
|---|---|
| show a cell in a view and call its methods | [Views: Reading and calling](ui/views.md#reading-and-calling) |
| write a list, an if or a match in rsx! | [Views: Markup](ui/views.md#markup) |
| stop a key's or the pointer's default action | [Views: Events](ui/views.md#events) |
| keep state that belongs to one view | [Views: Local state and hooks](ui/views.md#local-state-and-hooks) |
| why a text or a view does not update, is stuck, or a value never changes on screen (a signal, a cell) | [Views: A value never changes on screen](ui/views.md#a-value-never-changes-on-screen) |
| use ready-made buttons, fields and dialogs | [The UI kit: Buttons and fields](ui/kit.md#buttons-and-fields) |
| open a dialog or show a toast | [The UI kit: Dialogs and toasts](ui/kit.md#dialogs-and-toasts) |
| add a keyboard shortcut | [The UI kit: Keys](ui/kit.md#keys) |
| show a list of thousands of rows | [The UI kit: Long lists](ui/kit.md#long-lists) |
| build a form that checks what is typed | [Forms: A whole form](ui/forms.md#a-whole-form) |
| have several pages, links and Back | [Routing: Typed pages: `routes!`](ui/routing.md#typed-pages-routes) |
| style the app with my own CSS | [Theming and styles: The page's CSS](ui/theming.md#the-pages-css) |
| follow dark mode, or fix light or dark | [Theming and styles: Dark mode](ui/theming.md#dark-mode) |
| use Tailwind or Sass | [Theming and styles: A CSS toolchain: `[build] css`](ui/theming.md#a-css-toolchain-build-css) |
| animate a view | [Motion and animation](ui/animation.md) |
| use a JavaScript or React library in a view | [Islands and advanced views: Islands: JavaScript inside a view](ui/islands.md#islands-javascript-inside-a-view) |
| send a stream into an island | [Islands and advanced views: A stream in: `IslandPort`](ui/islands.md#a-stream-in-islandport) |
| show another web site in the app | [Islands and advanced views: Someone else's site: `Browser`](ui/islands.md#someone-elses-site-browser) |
| read an element's size, focus it or scroll to it | [Islands and advanced views: Elements: size, focus, scroll](ui/islands.md#elements-size-focus-scroll) |
| draw a chart | [Charts, heat maps and drawing: Charts](ui/drawing.md#charts) |
| draw on a canvas | [Charts, heat maps and drawing: Drawing: `Canvas`](ui/drawing.md#drawing-canvas) |
| translate the app | [Translations, dates and numbers](ui/i18n.md) |
| make a slow view fast | [Performance](performance.md) |
| find which component renders too often | [Performance: What renders: `ax components`](performance.md#what-renders-ax-components) |

## Testing

| I want to… | Read |
|---|---|
| choose the kind of test to write | [Testing](testing/README.md) |
| test a cell: its methods, effects and schedules | [Testing cells: `TestCells`: effects, time, several cells](testing/cells.md#testcells-effects-time-several-cells) |
| test the window: click, type, read | [Testing views: A first test](testing/ui.md#a-first-test) |
| name an element for a test | [Testing views: Finding elements](testing/ui.md#finding-elements) |
| wait in a test without sleeping | [Testing views: Waiting](testing/ui.md#waiting) |
| test code that calls an outside service | [Cassettes](testing/cassettes.md) |
| silence one lint finding | [Lint and proving the tests: Silencing one finding](testing/lint.md#silencing-one-finding) |

## Debugging

| I want to… | Read |
|---|---|
| look inside a running app | [Debugging: 2. Look at the running app](debugging/README.md#2-look-at-the-running-app) |
| read or filter the logs | [Debugging: 3. Logs](debugging/README.md#3-logs) |
| know what an error code means | [Errors: Refusals](debugging/errors.md#refusals) |
| step back through what happened | [Time travel and replay](debugging/time-travel.md) |
| check an app's health from outside | [Production and vitals: Health](debugging/production.md#health) |
| find what makes the window stutter | [Production and vitals: Vitals](debugging/production.md#vitals) |

## Security

| I want to… | Read |
|---|---|
| add users, logins and roles | [Accounts, keys and security: Accounts](auth/README.md#accounts) |
| decide who may call a method | [Accounts, keys and security: Who may call what](auth/README.md#who-may-call-what) |
| open the app to the network safely | [Accounts, keys and security: TLS and the network](auth/README.md#tls-and-the-network) |
| let the app reach a host (an address is refused) | [Accounts, keys and security: What the app may reach](auth/README.md#what-the-app-may-reach) |
| keep a secret out of state, logs and the wire | [Secrets and observability](auth/secrets.md) |
| store a password or token in the OS's keychain | [The OS's secret store](auth/keychain.md) |

## Devices

| I want to… | Read |
|---|---|
| talk to a USB device | [USB devices](devices/usb.md) |

## Shipping

| I want to… | Read |
|---|---|
| see an edit in the running app at once | [Development mode: The loop](build/dev.md#the-loop) |
| run a command when a file is saved, or serve a fresh file to the page | [Development mode: Data the page takes while it runs](build/dev.md#data-the-page-takes-while-it-runs) |
| ship a desktop app for Linux, Windows or macOS | [Targets: Desktop](build/targets.md#desktop) |
| ship an Android app | [Targets: Android](build/targets.md#android) |
| run the app in a browser | [Targets: Web](build/targets.md#web) |
| run the app as a server with no window | [Targets: Service](build/targets.md#service) |
| publish a release and update installed apps | [Release and update: The short version](build/release.md#the-short-version) |
| build and test the app in CI | [CI for an app: The workflow](build/ci.md#the-workflow) |

## Clients and tools

| I want to… | Read |
|---|---|
| write a command-line tool | [Command-line apps](clients/cli-apps.md) |
| set the window's size, title or behaviour | [The desktop window: The window's behaviour](clients/desktop.md#the-windows-behaviour) |
| put the app in the tray | [The desktop window: The tray](clients/desktop.md#the-tray) |
| copy, print, or open and save a file | [The desktop window: Dialogs, clipboard, print](clients/desktop.md#dialogs-clipboard-print) |
| run another program from the app | [The desktop window: Running a program from the app](clients/desktop.md#running-a-program-from-the-app) |
| send binary data to a client | [Transports and streams: Binary data](clients/transports.md#binary-data) |
| use a cell from a page in plain JavaScript | [Other view libraries: the JS client](clients/js.md) |

## Examples

| I want to… | Read |
|---|---|
| read a whole example app | [Examples](examples/README.md) |
| call an HTTP API | [Integrations: 1. Calling an HTTP API](examples/integrations.md#1-calling-an-http-api) |

## Reference

| I want to… | Read |
|---|---|
| look up a key of aio.toml | [`aio.toml` reference](reference/aio-toml.md) |
| look up an environment variable | [Environment variables](reference/environment.md) |
| find the ax command for a task | [ax command reference: Which verb answers which question](clients/ax.md#which-verb-answers-which-question) |
| click, type and assert in a running window from a script | [ax command reference: Drive a running app](clients/ax.md#drive-a-running-app) |
| find which function takes the time | [ax command reference: `ax cpu`](clients/ax.md#ax-cpu) |
| find a type or function | [API map](reference/api.md) |

## Coming from aio

| I want to… | Read |
|---|---|
| port an app from aio | [Migrating from aio to aio-rs](migration/README.md) |

## Help

| I want to… | Read |
|---|---|
| fix an app that does not start or shows nothing | [Troubleshooting](debugging/troubleshooting.md) |
