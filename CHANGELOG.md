# Changelog

All notable changes to aio-rs are written here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/): before 1.0.0 a minor
version may break things.

## [Unreleased]

## [0.8.5] - 2027-01-01

### Added

- `aio_shell::gpu`: `drawing()` says how the window draws and why (the GPU, or
  software because it failed here, because there is none, or because
  `AIORT_GPU` says so), `retry()` restarts the app on the GPU.
- `ax lint`: a signal, memo, part or `Prop` read in a view's body for what it
  shows is a warning: a body runs once, so it never changes on screen.
- `ax test`: tests in a module named `quiet` run last, one at a time, with
  nothing beside them: for what measures time.
- `QrScanner { quiet: true }` leaves the words to the app (its own are
  English). `TestUi::camera_shows(text)` gives a test's page a camera that
  sees that code.
- `aio::report` in a web build (`problem`, `on_problem`, `file`): an app
  that calls it needs no `cfg`. `ax build --web` names each read of std's
  clock, which panics in a browser.
- `Web { asks }`: a guest's page asks the app for the camera, the microphone,
  the place, the clipboard, or an HTTP sign-in (`aio_shell::guest_asks`,
  `allow_guest`, `forget_guest`, `sign_in_guest`), and its downloads are told as they come
  (`GuestAsk::Download`, `cancel_download`).
- `aio_shell::set_blocklist`: another list of refused hosts, without a start.
- A `blocklist` line may be `host/path`: what starts so there is refused.

### Changed

- New apps check their own sums in release builds too: `left -= 1` on a 0
  refuses the call, and nothing wrong is saved; it wrapped to 4294967295.
  Libraries go unchecked, and the template grows by 384 bytes. An existing
  app takes it with `overflow-checks = true` in `[profile.release]` and
  `[profile.desktop-dev]`, and `overflow-checks = false` in
  `[profile.release.package."*"]`.
- A window drawn in software keeps its WebGL, slow; it had none. An app that
  can show other sites goes without (Chromium's guard).
- No test turns the person's camera or microphone on: `getUserMedia` is
  refused in a `TestUi`, and a global shortcut takes no keys there.
- `ax agent` says when the app here builds on another aio-rs than the page is
  for, and has every integration test in one binary as its rule.
- `ax setup` takes [mbx](https://github.com/jdx/mr-boxington) as well as
  sccache for its optional build cache, and says when both are on.
- `ax` runs cargo through mbx once `mbx setup` was run, also where Rust's own
  cargo comes first on `PATH`.
- `ax test` says why a view never changes: state read in its body, by file and
  line (`ui:body-read`), as `ax dev` did. A read of the whole state there is
  a warning too, no longer an info line.
- `aio_shell::Web` has a new field, `asks`: a literal without
  `..Default::default()` needs it.

### Fixed

- One GPU failure made an app draw in software until its next version. The
  next start still does; the one after it tries the GPU again, and only a
  second failure in a row holds.
- `ax pin` counted the releases an app is behind from Cargo.toml's `"0.8.2"`,
  not from the 0.8.4 that Cargo.lock builds. `ax create` says it takes the
  newest fix.
- A cell's method called where its `…Calls` trait isn't imported: ax's hint
  names the `use` to add; it asked whether the method is `pub`.
- `ax state`, `ax timeline` and the like on an installed app with its own
  `[data] store` name: "no store at …/state.db" outside its workspace.
- ax's folder sizes, and the build cap, counted a hard-linked file twice.
- Linux, macOS: ax's folder sizes, and the build cap, counted a hard-linked
  file twice.
- `ax build` could say "another build runs in it" when none did: a process
  just starting holds a copy of the lock for a moment. It waits that out.
- `ax start` from a script or an agent left its nested display (a Xephyr
  window) open for good when the app never opened a window. `ax stop`, and
  the app's next start, end it.
- `ax state <app> island:<path> --watch` says it can't watch an island,
  instead of looking for a cell of that name.
- `ax dev` hot-patches with a build cache: with sccache as `RUSTC_WRAPPER`
  its build failed ("incremental compilation is prohibited"), and under mbx
  an edit beside a library's thread-local was a rebuild.
- `ax upgrade` with mbx set up: its build ahead left mbx out, and failed on a
  library mbx had linked ("output file … is not writeable"). With mbx
  removed, ax makes what it linked writable once, and plain cargo goes on.
- Android: an arm64 release build could die at start (SIGBUS), coming and
  going with the app's size: the NDK's linker folded code it must not. It
  folds none on arm64 now. Build and ship such an app again.
- Android: an activity made again (a language or font weight change, a lost
  page) left the old view running, and both drew on the new page ("air: no
  node N", then blank). The old view ends first.
- `ax dev` on a new app right after a release: cargo's saved index could miss
  that release ("failed to select a version for … `aio-rs-hotpatch`"). ax
  asks crates.io for it and builds again.
- `ax dev --detach` said the app runs when its first build had failed. It
  prints the build's error and exits 1; the session waits for the fix.
- The guide's install commands and dependency lines named 0.8.0 (one 0.4.0):
  they are this release's, and `scripts/docs-check` holds them to it.
- Linux: on an account with no `~/.config` yet, an installed app's links
  (`[app] schemes`) didn't open it: `xdg-mime` needs that folder.
- `ax dev` started again after an uncommitted edit built the app again: the
  `-dirty` mark on its version counted as another build. It starts on its
  last build, and patches in what changed since.
- The log named the sites of a session kept in memory only (a private tab's):
  a failed load, a refused permission, a blocked pop-up.
- `set_blocking`, `set_color_scheme`, `set_frame_script` and
  `clear_partition` never returned: the window's answer was not heard.

## [0.8.4] - 2026-12-27

### Added

- `cx.erase_history()`: once the call commits, the cell's past is erased from
  disk (logged arguments, older snapshots, the good copy), for "clear
  history" and "delete my data".
- `Web { blocklist }`: hosts (ads, trackers, malware) a `Browser`'s guest
  and a child window are refused, their subdomains too;
  `aio_shell::set_blocking` turns it off and on.
- `Web { popup_windows }`: a guest's sized `window.open` after a click opens
  a real window with `window.opener`, so "Sign in with …" pop-ups finish.
- `Web { popup_tabs }`: a guest's new windows (`target=_blank` forms and
  frames, `window.open`) come to the app as `GuestEvent::NewWindow`, not to
  the system browser.
- `Web { plain_user_agent }`: pages are told a plain Chrome's user agent,
  without the app's and Electron's names, which some sign-ins refuse.
- `aio_shell::set_color_scheme`: the dark or light that pages see
  (`prefers-color-scheme`), guests' too.
- `aio_shell::set_frame_script`: an app's script in the iframes of guests'
  pages, other sites' too.
- `[build.android] secure_screen`: Android keeps the app's screen out of
  screenshots, recordings, casts and the Recents picture, without an own
  `MainActivity.java`; one that lacks it is refused.

### Changed

- The size budget is the app's own limit: a build fails over `[build]
  budget_mb` only when the app sets it. With none, a binary over 10 MB (a
  server: 8; half again on Windows) is said and packed; it failed before.
  APKs, held to a fixed 10 MB until now, take `[build.android] budget_mb`.

### Fixed

- A window that fails (its engine crashed or was killed) says why in the
  app's log and, in a release build on a desktop, on screen. The log ended
  with a plain "stopped".
- A build on a Mac over ssh that fails shows what the Mac said (its
  smoke report was thrown away).
- The one-click Windows `.exe` no longer holds the build machine's home
  path, its user's name in it (the `.zip` never did): download it again
  from a new build. Every release build now checks what it made.
- `ax build` after a plain `cargo build --release` no longer refuses its
  own binary for the home paths in the libraries cargo kept: those are
  built again.
- `<app> --quit` with none running ends at once, saying so, instead of
  waiting on an error window (it still exits with a failure).
- Windows: `<app>.exe --install` installs and starts nothing, as the other
  systems' `install.sh`; a script that wants the app open starts it. The
  one-click download still opens it.
- A graphics driver that keeps crashing is said: after the third crash in
  an hour, when Chromium turns 3D off until a restart, a message tells the
  person so, once. Each crash is the problem `window:gpu`
  (`aio::report::on_problem`); the log alone had it.
- In a web build, the scripts an app sends its page (`aio::ui::eval`, an
  island's mount and unmount) run in the order sent, as in the window.

## [0.8.3] - 2026-12-22

Still beta: an app on 0.8.2 has nothing to change, and its API is the same.
The fixes of a full audit.

### Fixed

Updates:

- An update that fails to start puts the old version back together with
  the data as it was; an interrupted one is finished or undone at the next
  start, never left half done; a portable copy is never replaced by an
  installed one's runtime.
- A renamed AppImage still starts at login, and after an update.
- A quit the app held back no longer turns close-to-tray off.

Data:

- A computed NaN or infinity no longer makes a snapshot the next boot
  can't read.
- A file that can't be opened for now (locked, no permission) is no longer
  taken for a damaged one and replaced by the older good copy; a good copy
  that can't be written stops no boot.
- History older than a day no longer shows a `#[transient]` field's value
  from before a restart, nor does a rewind there save what came of it.
- A quarantined cell keeps its one-shot timers for the fixed build.
- Reading the diagnostics' context inside a cell's own state no longer
  hangs the app; a timed `Command` ends on time though a daemon it left
  holds its output; an off-process call's file is private to its user.

Sync and sign-in:

- A paced call is no longer lost to other changes; a call larger than the
  server takes is refused once, not sent forever, from the web page and
  the JS client too; polling clients split a big batch.
- A client can no longer make the server hold unlimited replies, sockets
  or slots, nor start unlimited single sign-ons (30 a minute per address).
- Two servers starting at once share one TLS root, and a key that doesn't
  match its certificate is made again.
- A password reset during a sign-in with the old password wins.
- Discovery on Windows takes answers longer than its buffer.

Interface:

- A component whose body panics on new props is drawn once, not twice.
- `rsx!` writes a literal attribute as Rust reads it (`1_000` is `1000`);
  a select's `value` picks an option a list made; HTML in a
  `foreignObject` is HTML; a server-drawn `textarea` or `title` shows no
  `<!--a-->`; a cleanup runs in its own window's root.
- A field a waiting rule refused stays refused when the same value is set
  again; `multipleOf: 0.01` takes `148148.05`; a chart of one value near
  1e16 has an axis; `zh_TW.UTF-8` picks `zh-TW`.

`ax`:

- `ax pin` to an older release moves every aio-rs crate to it (cargo kept
  the newer ones), and back from a branch rewrites the README's line.
- `ax dev`: an edit isn't lost when another crate of the same save fails to
  compile; undoing a hot-patched edit restarts the old code; the web page's
  errors go once the code is fixed; `--no-watch` fails when the app does.
- `ax keygen` on Windows writes to the user's folder, never the project's,
  and new projects ignore `*.pass`.
- `ax lint --fix` keeps a build-dependency its build.rs uses and no longer
  writes old text back over the layout it just moved; `ax add` takes a
  trailing comma or an empty member list, and puts `mod` lines below the
  crate's docs.
- After a passing `ax test`, a test binary named as the app's stays.

## [0.8.2] - 2026-12-20

Still beta: an app on 0.8.1 has nothing to change, and its API is the same.

### Added

- `ax lint` and `ax test` warn when a crate has more than 4 integration
  test binaries, with each one's size where built, and say how to make
  them one (`tests/it/main.rs` with a module per file): each binary links
  the whole app (90 of ~220 MB in one app, ~18 GB written per test build).
- After a passing `ax test`, the older builds of each test binary it ran
  (cargo's copies for other features or flags, never removed by cargo)
  go once an hour old, unless running: three builds of each binary had
  piled up to 53 GB in a day in one app. Both of cargo's folder layouts.
- `ax setup` lists sccache as an optional tool, found only when cargo
  runs rustc through it (`RUSTC_WRAPPER`): each git worktree otherwise
  builds every dependency again.

### Fixed

- A killed `ax smoke` or test run no longer leaves its Xvfb display or
  headless Chromium running for good: both now end with the process (the
  thread, for a test's Chromium) that started them, even a killed one.
- The build folder of a git worktree that is gone is removed before the
  next build, used today or not: agents make and remove worktrees all
  day, each folder a whole build (tens of GB), and the cap spares
  today's builds, so they piled up (338 GB in seven hours on one machine).
  `ax prune` lists them too. A folder starts being tracked the first time
  ax runs in its worktree.

## [0.8.1] - 2026-12-18

Still beta: an app on 0.8.0 has nothing to change, and its API is the same.

### Changed

- Release tooling: the size gate (`scripts/dx-metrics`) takes growth meant
  through `deps.toml [accepted]` (the crate split's debug folder, the
  APK's 0.7-0.8 features), each with its reason.

## [0.8.0] - 2026-12-18

The first beta: the 1.0 core (cells, methods, `rsx!`/`aio::ui` basics,
`aio.toml`, the store format and the wire) is frozen behind the default,
`kit`, `web` and `testing` features and follows 1.0 semver rules from here;
experimental capabilities sit behind the `unstable` marker. `aio` is now a
thin facade over `aio-rs-core` and separately versioned battery crates.

### Added

- `aio::ui::window::new_window(&NewWindow)` opens secondary windows of the
  app's own views at a route (their own views tree and wire connection,
  shared cells; `id()` and `route()` name each window and `router!` starts
  there), with window-scoped verbs, bounds, events and dialogs.
- Native app menus through `aio_shell::Window { menu: &[Menu] }`
  (`MenuEntry` items, roles and accelerators; choices arrive as
  `WindowEvent::Menu(id)`).
- `[build.macos] sign_identity`/`notary_profile` sign with a Developer ID
  and notarize/staple the app; `[build.windows] sign_pfx`/`timestamp` sign
  app bundles and the one-click `.exe` with `signtool` (password in
  `AIO_WINDOWS_PFX_PASSWORD`).
- `ax build <app> --ios --standalone` bundles a standalone app's web build
  and serves it on loopback to its iOS WKWebView, with no server elsewhere.
- Plugins declare capability scopes with `Plugin::network` and
  `Plugin::usb`; `aio::plugin::compose` refuses scopes the app's
  `[capabilities]` does not cover.
- The frozen 1.0 core features (`default`, `kit`, `web`, `testing`) are
  separate from experimental batteries, which enable `unstable`; a
  core-only API snapshot holds the boundary and `docs/basics/versioning.md`
  states the policy.
- `aio-rs` is the facade over `aio-rs-core` (cells, store, log, door),
  `aio-rs-ui` (the view API, routing, the pure route helpers, held resources, page scripts, page-text shrinking, the Redux DevTools bridge, the `<head>` hook and the live language signal),
  `aio-rs-kit` (the view kit and page shell), `aio-rs-testing` (the test harnesses) and
  battery crates: `aio-rs-i18n`, `aio-rs-cpace`, `aio-rs-auth`,
  `aio-rs-schema`, `aio-rs-json`, `aio-rs-hw`, `aio-rs-net`,
  `aio-rs-update` and `aio-rs-secrets` hold translations, calendar date helpers and human-readable formatting, CPace, the PIN/PAKE pairing state machine, PIN proof and pairing client, accounts/password/TOTP/OIDC
  verification/login budgets, login routes, the login client and the OIDC authorization-code flow, update manifests/signatures/patches/versions, JSON Schema patterns, Unicode tables and typed SQL table columns, JSON state helpers, USB
  device access, the network primitives (HTTP gate and security headers,
  binary side channels, route matching and queries, reply encoding, static files, streamed body readers, local TLS, LAN discovery, capability-checked outbound),
  OS/web secret stores and the test harnesses,
  all re-exported through `aio` unchanged.
- `ax create` pins aio-rs from crates.io at this `ax`'s release (a
  `version = "0.8.0"` workspace dependency, resolved through `Cargo.lock`)
  instead of a git tag; `ax pin`, `ax lint --from`, prebuilt pack lookup and
  generated release workflows understand a crates.io pin as well as git and
  checkout paths. The release workflow publishes every workspace crate to
  crates.io through crates.io trusted publishing (GitHub's OIDC token, no
  stored registry token) before building the prebuilt packs from that
  release.
- `scripts/release-table` derives the `ax` build contract from release
  manifests; the compatibility CI matrix runs current `ax` against every
  released minor.
- `ax help --long` prints the detailed help, `docs/basics/mental-model.md`
  gives the one-page model, and a rustdoc Pages workflow builds the API
  site.

- `aio::ui::window::scroll_into_view(selector)`,
  `aio::ui::window::scroll_to(selector, x, y)` and
  `aio::ui::window::next_frame().await` (re-exported by `aio_shell::page`),
  so a list can move to its cursor row, a view can pan both axes and wait
  for the page's next frame with no eval string of its own.
- `ax lint` hints at a tracked read (`get()`/`read()`) of a signal or
  `Global` inside an `effect` that also writes it: every write runs the
  effect again.

### Changed

- `ax create`'s templates no longer turn on `outbound`: `app`, `todo`,
  `canvas` (`kit`) and `cli` (none) stay in the frozen 1.0 core, and
  `server-app` keeps only `kit` and `server`. An app that calls
  `aio::fetch` or `aio::capabilities::agent` adds `outbound` itself.
  `aio-rs-shell` takes its HTTPS client (feedback, updates) from
  `aio-rs-net`, so a desktop app no longer gets `aio`'s experimental
  `outbound` (and `unstable`) through its launcher.
- CPace's Elligator2 uses formally verified field arithmetic from
  `fiat-crypto` (the implementation `curve25519-dalek` already uses) instead
  of hand-written 51-bit limb arithmetic; the scalar multiplication stays
  dalek's and every known-answer vector is unchanged.
- `ax upgrade` builds `ax` from source, at the release's tag, when no newer
  release has files to install (or the version named has none), where it
  stopped. It says so first: a build takes minutes and no release signature
  covers it.
- `ax start`, `ax dev` and `ax test` stamp the app's version from
  `[app] version` as `ax build` does (`AIORT_APP_VERSION`), so
  `aio::app_version!()` no longer falls back to the package's version in
  those builds.
- Each linked git worktree of an app builds in its own folder in the shared
  target store (`<toolchain>-wt-<hash>`): two working copies no longer
  share workspace-crate fingerprints and link each other's crate. The main
  checkout keeps the shared folder, `ax create` and `ax setup --warm` use
  the folder of the app they make, and plain cargo's `.cargo/local.toml`
  names the same folder as ax (with the active toolchain when no toolchain
  file is set).

### Fixed

- `TestUi` again waits for commits between showing their state and telling
  their listeners before it acts on the screen, so a click after an
  off-thread change meets the screen that change made instead of the one
  before it.
- The Canvas painter caches bitmap images by their dimensions and bytes, so
  two `Pixels` with the same bytes at different sizes no longer share one
  bitmap and draw in the wrong dimensions.
- `TransitionGroup` forgets a row's finished exit when the row is shown again
  and gives each leave its own token, so an earlier exit timer no longer
  removes a row that left again before its new exit is over.
- `Route::overlaps` reports a `GET` route and a `HEAD`-only route on the
  same shape as overlapping in either order, so plugin route collision
  checks see that both answer `HEAD`.
- `SignIn` leaves the two-factor code step (its pending token) on errors
  that did not spend it, such as an empty code submission or an unreachable
  server, instead of sending the person back to the password.
- `Tabs` keeps its single tab stop on an enabled tab when a controlled
  `value` names a disabled one, matching `NavList`, instead of putting
  `tabindex="0"` on a disabled button (no focusable tab at all).
- A JSON Schema `pattern`'s compiler has a work budget, so nested repeats
  that emit no instructions (`((?:){100000}){100000}`) are refused quickly
  instead of looping billions of times before the size check.
- `Db::snapshot` replaces its previous file through the Windows-safe rename
  retry, so a rolling snapshot no longer fails immediately when another
  program holds the target.
- Markdown link and image targets with a protocol-relative or backslash
  authority (`//host`, `\\host`, `/\host`) are dropped instead of being
  rendered as relative links that leave the app's origin.
- `aio::auth::totp::unbase32` refuses base32 with an impossible leftover length
  (`A`, `AAA`, `AAAAAA`) or non-zero pad bits (`MZ`), instead of decoding it as
  bytes.
- `Blobs::read` refuses a backwards range (`start > end`) as `Blobs::stream`
  already does, instead of silently returning no bytes.
- Long-poll takes, `ax dev --web` build waits and the USB test fake register
  their notification before checking state, so a frame, build change or unplug
  arriving between the two no longer waits out the timeout.
- Web links the shell opens escape characters in userinfo (`https://a b@h/`,
  `https://a@b@h/`, non-ASCII names) and strip ASCII tab and newline as URL
  parsers do, instead of emitting raw spaces, controls or an extra `@`.
- Windows reserved device names with an extension (`CON.txt`, `NUL.tar.gz`,
  `COM1.log`) are treated as missing files (404) like bare ones, instead of
  failing their stat and answering 500.
- The CSP policy composes the per-answer nonce with an app's `script-src`
  directive even when that directive already names a literal `'nonce-…'`
  source, instead of dropping the runtime nonce and blocking the shell's
  scripts.
- JSON Schema `propertyNames` checks every key of the object, declared
  properties included, instead of only the additional ones.
- The shared Electron runtime's directory name is parsed from the right
  (`<version>-<os>-<arch>`), so a prerelease version such as
  `45.0.0-beta.1-linux-x64` is recognized by `ax prune`, app records and
  migration instead of being treated as an unknown folder.
- `aio::http::painted` finds a page's closing `</title>` after its opening
  `<title>`, so a `</title>` in an earlier comment no longer panics the
  first paint as it slices past the opening tag.
- A required JSON Schema field whose rule is a `$ref` to a nullable
  definition takes an empty input or `null` as null, as the same nullable
  rule written inline does, instead of answering `Required`.
- JSON Schema reading refuses non-boolean `nullable` and `uniqueItems`
  values instead of silently treating them as false, as its no-rule-skipped
  contract requires.
- A `no-store` response drops even a handler's own `ETag`, as its
  validator contract says, instead of leaving a stale tag on an uncached
  answer.
- `aio::auth::password::verify` requires the stored hash to be a full
  32-byte PBKDF2-SHA-256 output: a truncated hash could match a password
  whose derived hash shared its prefix.
- HTTP `Range` parsing ignores a malformed range whose end precedes its
  start (`bytes=20-19`) even when its start is past the file's end, instead
  of answering 416 for a header RFC 9110 says to ignore.
- `aio::fmt::dur` rounds before choosing the format: 9.96 s reads `10s`
  (not `10.0s`) and 59.6 s carries to `1m 00s` (not `60s`).
- `aio::route::resolve` keeps the path of a relative target from an empty
  base `Loc` (`Loc::default()`), resolving `"api"` to `/api` instead of
  dropping it at `/`.
- A JSON Schema `pattern` with a numeric backreference to a group that
  doesn't exist (`\1` with no group) is refused as ECMAScript does,
  instead of compiling to a reference that silently matches empty.
- JSON Schema reading refuses an empty `type`, `enum`, `anyOf`, `oneOf` or
  `allOf` list and a non-string `required` entry instead of silently
  skipping that rule, as its no-rule-skipped contract requires.
- `aio::ui::css` finds an at-rule's opening `{` or `;` outside strings and
  comments, so a prelude like `@supports (content: "{")` no longer opens
  the block at the quoted brace and breaks the lifted rule.
- `aio::ui::css` keeps whitespace inside strings and comments when it
  keys a rule, so `content: "a  b"` and `content: "a b"` get different
  scoped classes instead of sharing the first rule's CSS.
- `If-None-Match` parsing ignores commas inside a quoted ETag, so a tag
  such as `"a,b"` matches instead of being split into two fragments.
- `Pagination` uses saturating arithmetic for its next page and page
  window, so `page = u32::MAX` no longer panics in a debug build; a zero
  `window` gives no page buttons.
- `ConnectionStatus` clears its "Connected" note two seconds after a
  reconnect as documented: a sticky `lost` flag kept it shown for the rest
  of the page's life. Reconnecting again cancels the pending clear.
- `aio::ui::css` ignores block comments when balancing braces before an
  at-rule and inside one: a `{` in a comment no longer keeps the next
  `@keyframes`/`@font-face` from being lifted out of the scoped class, and
  a `}` in a comment no longer cuts its block short.
- `Tabs` builds its DOM ids from tab ids by UTF-8 byte percent-encoding:
  Unicode whitespace such as U+2003 no longer encodes to `%2003` and
  collides with an ASCII space followed by `03`, which duplicated ids and
  broke the panel's `aria-labelledby`.
- The JavaScript client applies a root `append` patch (`path: []`, as the
  server sends for a grown root string) instead of throwing on an undefined
  path step.
- Password-reset mail is budgeted per account across addresses again: the
  per-account key included the caller's address, so every new address got
  ten more reset mails to the same inbox. It is now `reset-account:<id>`
  beside the address's `reset:<address>`.
- JSON Schema `time` and `date-time` checks reject a malformed zone tail
  such as `12:30:00Z01:00`: the zone's first byte must be `Z`/`z` alone or a
  `+`/`-` offset.
- A static file named by its content with no extension (`LICENSE.<hash>`)
  is recognized as immutable again, as one with an extension is: it gets
  the year-long cache header.
- The login doors' mail budget check spends nothing when one of its keys
  (the address or the account) is already spent: an address past its mail
  limit no longer kept draining a target account's own budget, which could
  stop password-reset or verification mail from another address.
- A wrong app-key cookie on `POST /__aio/log` counts as a guess (and can
  lock the address out with 429) as on every other door: it was accepted as
  a credential without spending the guess budget, so the key could be
  guessed there without rate limiting.
- Resetting a form (or one field) cancels its waiting rule instead of
  starting a new check for the value it was reset to, and a late answer for
  the old value no longer lands on the reset form.
- The `updates` cell ignores `dismiss` while an install is downloading or
  running: a client could call it mid-install, reset the phase to `Idle`, and
  let a second `apply` start while the first was still installing.
- A JSON Schema `pattern` with a huge `{n}` repeat count (`a{1000000000}`,
  even on an empty group) is refused at compile time instead of expanding
  past the instruction budget and hanging the schema check.
- `Chart`'s log axis gives a span of one decade to a range fixed to one value
  (instead of a zero-width span that put `NaN` in every point's path), and
  picks 2 and 5 ticks for a set range spanning one decade (`5..50`).
- A persistence filter's lone `"*"` exclude reaches top-level keys (clearing
  them, or just the literal `"*"` key when the data has one) and `graft` puts
  them back: `persist(exclude = ["*"])` left the saved state unchanged.
- `Authorization: Bearer` is parsed with a case-insensitive scheme (and any
  ASCII whitespace after it) in auth sessions, HTTP routes and `ax control`:
  a client sending `bearer <token>` is signed in as RFC 7235 spells it.
- A side channel's `Seqs::accept` keeps its expectation on an old or duplicate
  frame: a frame arriving out of order no longer rewinds the sequence, which
  made the next fresh frame look like a gap.
- `aio::i18n::date` reads an English region from a tag with an encoding suffix
  (`en_US.UTF-8`), not only an exact `en-US`, so it writes `3/9/2026` as
  English does.
- HTTP compression updates a `content-length` header a route set when it
  re-encodes the body, and drops it when a file is gzipped as it streams:
  the header no longer names the uncompressed length.
- `[server.security] nonce = true` stamps only real `<script>` start tags: a
  literal `<script>` in a script's body, a style, an attribute value or an
  HTML comment no longer has a nonce written into it, and a quoted attribute
  value that looks like `nonce=` no longer hides a missing nonce.
- `aio::shrink::js` reads a `/` after a keyword that expects an expression
  (`export default /a  b/`), a postfix `++`/`--`, a regex literal or an
  object literal as division, not the start of a regex: `shrunk!` no longer
  panics on valid scripts like `x++ / 2`, and spaces inside a regex are kept.
- `ax dev` finds cargo's final app binary beside its dep-info under Cargo
  1.100's `build/<package>/<unit>/out` layout too: resuming a build no
  longer missed a changed `include_str!` file outside the crate (running
  the stale page), and `bust`/`set_aside` reach cargo's real binary path.
- `aio::update::compare` compares prerelease identifiers dot by dot and
  numeric runs past `u64` by their digits, so `1.0.0-alpha.1` is below
  `1.0.0-alpha-beta` and two long numeric identifiers no longer compare
  equal.
- `aio::date::next_day` returns the instant the local date next changes when
  a clock change skips midnight (for example `America/Sao_Paulo` on
  2018-11-04): it returned an hour away instead of the transition.
- A `Merge::Keys` field drops a key either side removed even when the other
  side changed it, as remove-wins promises; a local edit could bring back a
  key the server had deleted.
- `use_key_claim` matches claimed chords in the page's capture phase the
  same way `Chord::hit` does in the app: by a letter's or digit's US key
  place on non-Latin/AZERTY layouts and by punctuation's shifted twin or
  Alt glyph. Those keys were not stopped before focused elements heard them.
- `aio::compat::js::number` kept the wrong shortest form at a power of
  two whose lower even neighbour rounds to the previous double
  (`2^-24` printed `5.960464477539062e-8`; JavaScript prints `…063`).
- `WindowEvent::Hidden` is told when the window starts out of sight (a
  background tab or phone app, or a launch with `--hidden`), not only on a
  later visibility change. `use_window_listener` removes its page entry on
  unmount instead of keeping the listener closure.
- On Linux, the shell, the cold and warm Electron test browsers and the
  headless test browser start their Chromium process with no core dump
  (`RLIMIT_CORE=0`, and an empty `coredump_filter` for piped core handlers
  such as `systemd-coredump`, which ignores the limit): a crashed renderer
  is heard and the page reloaded at once, instead of waiting for a large
  Chromium core to be written.
- `ax upgrade --aio` replaces an `ax` the install script put there, and on
  Windows the `ax` that is running: cargo refused both.
- The shell logged Chromium's own `background-sync` and
  `automatic-fullscreen` permission checks as warnings about the app's
  page (`UNASKED` in main.js), though neither is the page asking for a
  permission.

## [0.7.2] - 2026-12-13

The first 0.7 to install: 0.7.0 and 0.7.1 are tags without release files.
An app has nothing to change from them.

### Fixed

- `ax dev` asked the disk at each event its file watcher heard (0.7.1): on
  Windows a flood of saves held it up for seconds. Once a batch now, off
  the watcher's thread.

## [0.7.1] - 2026-12-13

A tag without release files, as 0.7.0, held back for the fix in 0.7.2.
An app has nothing to change from 0.7.0.

### Changed

- Every crate builds from its package alone, as a registry serves it. The
  reader of `rsx!` is a crate of its own for it, `aio-rs-air-rsx`, under
  `aio-rs-air-macro` and `ax`: an app builds one crate more, what `rsx!`
  expands to is the same.

### Fixed

- `ax release` of a new server app with `[updates]` was refused on Linux:
  its binary is a hair over the 7 MB a server had as its size budget. A
  server's default is 8 MB now (12 on Windows); `[build] budget_mb` sets
  an app's own.
- Windows: `ax dev` built the app again, where it patches the running one,
  when an editor saved a file by renaming a new copy over it: the folder's
  own event was taken for an edit.
- `ax lint` (and `ax dev`) said the test of the saved shape that every new
  app has (`saved_shape(..).check()`) checks nothing.

## [0.7.0] - 2026-12-13

An app starts on the data an older build saved, whatever changed in its
code, as an aio app does; `ax reset` starts one over with its data in a
backup. With it what apps built for themselves until now: window helpers
and events, charts, tables in Markdown, a slider, translations, dates, a
channel into an island, start at login, page zoom and a right-click menu.
Few apps have anything to change: [0.6 to 0.7](docs/migration/0.6-to-0.7.md)
lists what breaks and what acts differently, and `ax pin` does the rest.

### Added

- `aio::kit::IslandPort` (`use_island_port()`, `WebIsland { port }`): a
  channel into a mounted island for what is no prop. `port.send(&v)` and
  `port.send_bytes(&b)` reach the `on(data)` of the handle the island's
  `mount` returned (the JSON value, or a `Uint8Array`), one message each,
  in order: a message costs its own bytes on the wire and no `update`.
  Sandboxed islands get them too. `air::Eval::send_bytes` carries the
  bytes (a new edit, 19, in air's page).
- An island's handle may have `state()` and `call(method, args)`: what
  `ax` and a test read and call of what lives in the island.
  `TestUi::island_state(t)` and `TestUi::island_call(t, method, &args)`
  reach them; the page reader has them as op `island`.
- `ax state <app> island:<path>`, `ax call <app> island:<path> <method>
  [arg…]` and `ax expect <app> island:<path> <path> <op> [value]` read,
  call and assert on what lives in an island of the window, by an
  element's path, as on a cell.
- `ax` says when a `[build] css` step is seen to bundle JavaScript
  (esbuild, rollup, a `.js` output): an island's bundle has its own step,
  `[build.islands.<name>]`.
- Several `TestUi`s may be mounted beside each other on a test's thread:
  each is an app instance with its own views, globals, page and cells, so
  a second device is a second `TestUi`.
- `TestUi::advance_until(step, limit, what, |ui| ..)`: moves the views'
  clock on, a step at a time, until the condition holds, for a view that
  polls or counts down (`until` only settles).
- `ax lint` hints at three more shapes of a test that can pass without
  checking anything: asserts only in a loop that may run zero times
  (`empty-loop`), only that something isn't empty (`nonempty-only`), and
  an error swallowed around the only assert (`swallowed-error`).
- A test that leaves something running is told what, as it ends (aio's
  leak sanitizers): effects still running, tasks spawned in a `TestCells`
  or `TestUi`, and on Linux the child processes its thread started.
  `AIO_TEST_LEAKS=fail` fails such a test.
- `ax test` names the test targets that failed in its last line.
- docs: [0.6 to 0.7](docs/migration/0.6-to-0.7.md): what breaks, what acts
  differently, what an app may drop. `ax pin` to 0.7.0 prints the last as
  `now built in`, and adds `Window`'s new fields to a literal that names
  every field.
- docs: a stream into an island, an island's state and methods, wasm and
  binary assets fetched from the app's own origin
  ([islands](docs/ui/islands.md)); a second device in one test, reading
  an island's DOM without `eval`, the wheel with a key held
  ([UI tests](docs/testing/ui.md)).
- An uncaught error in the page is logged with its stack, each frame on a
  line of its own (it was the message and one line number), and a repeat
  is still one line and a count. A page that throws the same error again
  and again (a frame loop) is a degraded part: `ax health` fails and
  `ax status` says `the page throws repeatedly` until it stopped.
- `ax logs`, `ax errors` and `ax cpu` place what an island's script did in
  its source (`web/src/scene.ts:120:7`) when the bundle has a source map,
  inline or beside it ([islands](docs/ui/islands.md#the-script)).
- `ax frames <app> [secs]`: the frames the window held 50 ms or more,
  folded by the function that held each most.
- `[dev] on_save = { "web/data" = "node tools/live.js" }`: `ax dev` runs
  the command when a file under the path is saved, instead of a build, its
  output in the session's log ([dev](docs/build/dev.md#data-the-page-takes-while-it-runs)).
- `[dev] assets = { "/live" = "web/live" }`: `ax dev` serves the folder to
  the page from disk (the window and `--web`), so a fresh file needs no
  route and no `server` feature.
- `"data-aio-audit": "off"` on an element keeps its subtree out of the
  page's audits (accessibility, contrast, control drift), in a dev build
  and in `TestUi`: an island's DOM changing every frame no longer has the
  page read again ([UI tests](docs/testing/ui.md)).
- `ax docs`: the guide, offline, as written for the aio-rs the app builds
  on. `ax docs send a stream into an island` prints the section that
  answers, `ax docs islands` a page, `ax docs` alone the new index
  [by question](docs/questions.md). `ax agent` and a new app's `AGENTS.md`
  name it.
- `llms.txt`: the guide's list for a model that reads the repository.
- `ax agent` has the sections aio's brief had: `practice` on the page,
  and `windows`, `run`, `auth` and `errors` by name or with `--max`.
- An async method may await inside a `for`: over an argument, a typed
  `let`, a `.collect::<Vec<T>>()` or a range with a number's type. Each
  step saves what is left of the list, so a replay goes the same way. A
  borrowed list, an iterator or a `HashMap` is refused, naming the fix.
  Also new there: `let Some(x): Option<T> = io.await else { .. };`,
  `let (a, b): (A, B) = io.await;`, `_ = io.await;` and a loop's value
  (`let x: T = loop { .. break v; .. };`). An untyped `let` in a loop's
  body needs a type only when it is used after an await.
- `aio::confirmed(&door, |t| t.add(title))?.await`: a plain method's
  typed call with the server's answer (or refusal) to await, as aio's
  `await cell.add(title)`; on a synced copy, native and in a page, a
  view's `Ui` or a local cell. Typed calls still return the copy's
  prediction at once.
- `#[methods(client)]` opens every method of a cell to synced clients at
  once, as aio's cells are (`#[methods(client(role = "member"))]`: to a
  role); a method's own `#[client(..)]` holds, hooks and schedules stay
  the app's. Without it methods stay closed, and `ax lint` hints at a
  shared cell with no `#[client]` method.
- `ax pin` says what a move makes needless: per release crossed, what
  aio-rs gained that apps wrote themselves (`now built in`), and where
  this app still has such code (`still done by hand`). `ax lint` has the
  same findings as hints, area `builtin`: a page script for the clipboard,
  for closing the window or for a download, `env!("CARGO_PKG_VERSION")`
  beside `[app] version`, an aio app's lock record read by hand, an own
  `ureq`, a JS bundler in `[build] css`; and a warning for own update
  handover code beside `[app] port_of` (it ran twice)
  ([lint](docs/testing/lint.md#builtin)).
- `ax lint` warns on `className` and `htmlFor` in `rsx!`: React's
  spelling, an attribute that does nothing.
- `ax lint` hints on an app rule for a class the kit's look styles too
  (`.row`, `.grid`, `.card`…) that leaves some of the look's properties
  in force, in an app that takes the look beside its own CSS.
- `ax dev <app> --rebuild`: build first, never start on the last build as
  it is.
- `ax agent` and a new app's `AGENTS.md` say to leave running what the
  person asked to see, and name the way with no window (`ax surface <app>
  --headless`).
- `ax remove <app> --force` stops a running app first, then removes it.
- `ax eval <app> --file <file>` (`-`: stdin): the code from a file, for
  more than one argument holds (128 KB); an error names long code by its
  first line and size, not in full.
- Android: `aio_shell::intent` reaches other apps and system services
  with no template file replaced: `start(&Intent)` starts another app's
  activity and gives its result (typed extras; another app's own
  `Parcelable` as raw parcel bytes), `request_permissions` asks for a
  dangerous permission at run time, `query` reads a content provider.
  `[build.android] permissions` and `queries` declare what the APK needs.
  Off Android each call answers `Unsupported`.
- Android: what a cell tells (`cx.tell(Tell::notify(..))`) is shown as the
  phone's notification; a tap brings the app forward and goes to its
  route. Android 13 and later needs `[build.android] permissions =
  ["android.permission.POST_NOTIFICATIONS"]`.
- `aio::kit::QrScanner { torch, haptic }`: the camera's light for a code
  on a dark screen (where the camera has one), and a short vibration on
  each code read.
- `aio_shell::oneclick::front()`: the compressed Windows one-click
  download the app was started from. Its own `current_exe()` is a copy in
  the cache, so an app that looks beside the file the person opened asks
  here (`AIORT_ONECLICK`, set by the front).
- `<app> --update-now`: an installed app looks for a release as it starts,
  stages one it is offered whatever `[updates] auto` says, installs it and
  starts again as the new version: an update a script or a rehearsal can
  drive with no click.
- LAN discovery carries an app's own payload: `aio::discovery::set_info`
  (at most 1 KB of JSON on every answer), `probe_info` (answers with
  their payloads), `announce` (answer probes without `[server] listen`)
  and `browse` (a list kept current, an app gone once it is stale).
- `aio::sync::Live::run_fn(F, args)`: a server function run by its
  `ServerFn`, typed, as `Remote::run`; `Live::run(name, json)` stays for
  tools that have only the name.
- `[log] terminal = false`: the boot report and every log line go to the
  log files alone, for an app that draws the whole terminal itself (a
  full-screen `mode = "cli"` app). What stops the start is still said on
  the terminal.
- `aio::http::BodyReader::idle(d)`: a streamed body's read that gets no
  byte for `d` fails with `TimedOut`, so a client that stalls mid-upload
  no longer holds a blocking thread until it hangs up.
- `aio::process::Child::send(bytes)`: a write to a program's stdin from a
  cell method or a view, with no `await`. Writes are queued and reach the
  program in the order asked, `write`s among them, so an app needs no
  runtime plumbing of its own for it.
- `Slider`: a themed `input type="range"` with `min`, `max`, `step`,
  `oninput(f64)` and `onchange(f64)`, named by its `Field`.
- `aio::i18n` and `tr!`: a message catalog in a `static`, the language as
  a signal (`set_lang`, which `<html lang>` follows), plural forms by
  language (English, Czech, Slovak, Polish, Russian, Ukrainian, French and
  the languages with none), `Catalog::missing()` for a test, and numbers
  and dates as a language writes them. No dependency.
- `aio::date`: the calendar aio-rs uses, public: the local date at an
  instant (`local`), the next local midnight (`next_day`), RFC 3339 to and
  from an instant, days to and from a date, the weekday, the UTC offset.
- `aio::fmt::or_dash(option)`: a value's text, or `—` for none.
- `aio::rusqlite`: the SQLite binding aio-rs stores with, re-exported, so
  an app with a database of its own keeps no `rusqlite` version in step.
- `ax reload <app>` loads the window's page again, past its cache.
- `aio::ui::window`: what a view asks of its page and window with no
  script of its own, reachable from a crate that depends only on `aio`:
  `copy`, `reveal`, `set_scroll`, `focus`, a field's selection, `pick`,
  `pick_many`, `pick_file`, `save`, `open_path`, `reveal_path`, `show_logs`
  (the app's logs folder in the file manager), `print`, `minimize`,
  `maximize`, `fullscreen`, `hide`, `show`, `close`, and new: `quit()`
  (ends the app's run from a view), `set_size`, `set_position`, `center`.
  `aio_shell::page` re-exports them, with `Pick` and `Save`.
- `WindowEvent::Touch`, `Shown`, `Hidden`, `CloseRequested` and `Dropped {
  paths, x, y }` (files dropped on a desktop window, by their paths).
  `aio::ui::window::hold_close(true)` makes the window's close ask the app
  first. A `match` on `WindowEvent` with no `_` arm needs one now.
- `[window]` in `aio.toml`: `width`, `height`, `min_width`, `min_height`,
  `always_on_top`, `fullscreen`, `background_throttling`, `zoom`,
  `context_menu` and `switches` (allow-listed Chromium switches the app
  ships with). `Window::of(&cfg)` reads them. `Window` has the new fields
  `min_width`, `min_height`, `no_zoom`, `no_context_menu` and `switches`: a
  literal naming every field of `aio_shell::Window` adds
  `..Default::default()`.
- Page zoom in the app's window: Ctrl (Cmd) with `+`, `-`, `0`, or Ctrl
  with the wheel (not on a Mac), remembered with the window's place; `aio::ui::window::set_zoom`.
  Ctrl with the wheel over an element that hears the wheel stays its own.
- A default right-click menu: Cut, Copy, Paste and Select all in a text
  field, a misspelt word's spelling suggestions, Copy on selected text.
  An element with an `oncontextmenu` keeps its own menu.
- A window that stops responding (an input unanswered for 15 s) asks the
  person: Wait, Reload or Quit.
- `<app> --devtools` opens DevTools' keys (F12) for one run of any build,
  for field debugging; it opens no port.
- `aio_shell::desktop::start_at_login(on, hidden)` and `starts_at_login()`:
  the app starts when the person logs in (XDG autostart, a LaunchAgent,
  the `Run` key), in the tray with the new launch flag `--hidden`. The
  entry outlives an installed app's updates and goes with its uninstall.
- Dev-build hints for silent traps: a signal, a memo or a cell's part read
  in a view's body with nothing following it (`ui:body-read`, once per
  place; `get_untracked()` is the snapshot on purpose), and a view reading
  a cell when no view called `use_live()` (once per cell).
- `act!(notes.add(text))`: the cell's module named, where more than one
  client's `Ui` is in reach.
- Two more dev tripwires in the page's audit, as aio has them: a control
  left showing what its view does not hold (`control drift`), and a dark
  OS with a page still light under the kit's light text.
- `aio::ui::set_background(every)`: how often commits made off the UI
  thread reach the views, per app (150 ms by default, `aio::ui::BACKGROUND`),
  for a streaming UI.
- `aio::use_css!("assets/style.css")`: the page's CSS by convention, the
  scheme and aio's CSS taken from `[ui]` in `aio.toml`.
- `aio::ui::LiveValue`: a value any thread sets and the views show within a
  frame (a meter, a progress, tokens streaming in), not saved or logged;
  a commit made off the UI thread reaches them every 150 ms at most. A new
  page, [live data](docs/state/live-data.md), says where each kind of fast
  data goes, and `ax lint` hints at a cell that is mostly `#[transient]`
  and logs every call.
- `ax reset <app> [--cell id]` (`aio::backup::reset`): start an app, or one
  cell, on its defaults. The store is backed up first to
  `backups/<id>-<time>.aio-backup`, so the data is moved, never deleted;
  `ax restore` puts it back. The app must be closed.
- `aio::testing::saved_shape("saved-shape.json").cell::<T>().check()`
  (written by `ax create`, hinted at by `ax lint`): a
  test that compares the cells' declared shape (fields, methods, version)
  with the last one kept in the repo and fails on a field or method that
  is gone, or a field of another type, without a version bump: where a
  rename is caught now that the boot no longer refuses it.
- `#[cell(retire_methods = ["name"])]`: methods a cell no longer has. Their
  logged calls change nothing when the log replays, and the refusal of an
  event whose method is gone now names it.

### Changed

- A new build starts on the data the build before it saved, as an aio app
  does. A field the build no longer declares no longer refuses the boot:
  every save keeps it (said once), so a rename put right or a rollback
  finds it; a version bump still drops it for good. A new field of a
  nested struct takes the cell's declared default without
  `#[serde(default)]`, and a `#[data]` struct that derives `Default` reads
  every missing field at that default (items of lists, method arguments).
  Only a real type clash refuses, and the message prints the `version` and
  `migrate` lines to add and `ax reset <app> --cell <id>`. A test
  that expected `TestCells::saved` to refuse an undeclared field now gets
  the cell.
- A logged call that no longer applies to the build (its method removed,
  its arguments changed) no longer stops the boot of a cell that isn't
  `shared`: it is set aside in the log as `$parked:<method>`
  (`Store::parked`, `ax events`, `ax migrations`), said in the log and a
  report, and the cell boots and keeps working, in debug and release
  builds alike. A `shared` cell keeps the quarantine. And a running app's
  cell is snapshotted once its calls pause for a second (longer for a big
  state), so a boot after a kill has next to nothing to replay.
- A build with other columns in a `#[table]` boots. A column it no longer
  declares stays in the table with its data, unused (said once, the file
  from before kept as `.bak`), and inserts work though it is `NOT NULL`;
  it refused the boot. An added column takes its declared default, or
  reads as empty when it is `NOT NULL` without one; that refused the boot
  of a table with rows. Still refused, the rows untouched: a primary key
  removed, or added to a table with rows
  ([changing the columns](docs/persistence/sql.md#a-cells-rows-as-a-table)).
- A port boots whatever the old aio app's journal holds after a crash. A
  call it can't run (no such method, refused by the new code, its arguments
  withheld) is set aside as `$parked:<method>` like any logged call that no
  longer applies, said once, and the journal is copied to
  `<journal>.unreplayed-<n>`, as aio does; it refused the boot with "start
  the aio app once". Time-travel entries are applied, calls of several
  cells run each in its own cell's store, and `Replay::Refuse` in
  `on_journal` now means "set aside".
- A method that panics refuses its own call only, however often: three
  panics within a minute stopped the whole cell until the app restarted.
  A cell the breaker (`Cells::trip_after(max, Some(window))`) disabled is
  enabled again `window` after the trip, unless the app disabled it
  meanwhile; with no window it waits for `Cells::enable`, as before.
- `ax test` runs an app's test binaries side by side while CPUs are free
  (it ran them one by one), and `--jobs n` really does: cargo's lock on the
  build folder had kept them in turn. An app of 14 test targets: 12 s one
  by one, 3.5 s four at a time, on 8 busy cores. Tests of two files that
  share a port or a file need their own, or `ax test <app> --jobs 1`.
- A dev build's page says in its console which of its cells say neither
  `persist` nor `persist = false`: a native app saves such a cell, a page
  starts it afresh on each load.
- A plain call sent again (its link dropped before its reply, or a twin
  tab of the page sent it first) gets the server's answer, which failed
  with `ran before …`: the server keeps its last 512 answers.
- A host `aio.toml` names in `[updates] url`, `[feedback] url` or `[app]
  spellcheck` needs no `[capabilities] network` entry beside it (a
  `github:` source took three); the build refused one left out. It is
  open to that use alone: the app's own requests, a redirect elsewhere
  and the page's images still go by the list. `ax config` prints these
  hosts as `implied_network` (`Config::implied_network`). Entries already
  there may go unless the app's own code or page reaches the host.
- A cell's method may have any name, also one of `Handle`'s own (`start`,
  `pause`, `state`, `call`…), which `#[methods]` refused: `pub fn start(..)`
  is `start` in the log, on the wire and in `act!(start(..))`, and
  `h.start_(..)` on a handle, where `h.start()` stays the handle's. What
  `Handle` gains later takes no name from a cell. `#[name("start")] pub fn
  start_game(..)` stays right.
- A keyed row whose item changed is still made anew, but its new view
  now takes the old row's place in the page node by node, as a component
  drawn again with new props does: the field a person types in, the row
  they clicked, keep focus, selection, scroll and typed text. State kept
  in the row's own signals still starts afresh: keep it in the item, or
  give the row its data by a `Prop`.
- `ax pin <app> <version>` takes the app's version text along: each link
  into aio-rs's guide in its `AGENTS.md`, `README.md` and `aio.toml`, the
  brief's `Its aio-rs: …` line and the README's `takes aio-rs from git
  (…)` move to the new release (aio-rs 0.1's guide by a folder of the
  machine becomes its URL). What the README and `Cargo.toml` say of an app
  made on a checkout moves too. The app's own words stay.
- Each release's migration page ends in a `## Retire` section: the
  workarounds it makes needless, the list `ax pin` prints. `scripts/docs-check`
  fails a release page without one, and a test holds the pages to the list.
- An aio name for the same thing runs as ax's and says so in one line,
  where it was refused: the verbs `instances` (`ax apps`) and `compile`
  (`ax build`), and `--lines` of `logs`, `errors` and `timeline` (`--last`).
  What takes other words or flags is still refused with the ax form.
- `ax release` of a version already released with other bytes names the
  way on without a commit too: `--app-version <the next build>`.
- `ax help --commands` lists the verbs by what you are doing (make an
  app, run it, its state, its window, debug it, check it, ship it…);
  `ax help <word>` for a word that is no verb lists the verbs about it
  (`ax help screenshot`); a long usage (`ax help release`) shows one
  optional part a line.
- `ax state <app>` with no cell answers every cell's state as one object
  (as `ax snapshot <app>`); it was a usage error.
- `ax release --key` (and the keys folder) takes an Ed25519 key as PEM
  (`-----BEGIN PRIVATE KEY-----`), as PKCS#8 without its public key (as openssl
  writes it) and as a JWK, beside the base64 PKCS#8 `ax keygen` writes;
  a file that is none of them is told the forms.
- macOS: an update's `.app` that was sealed (`codesign`) is verified
  (`codesign --verify --deep --strict`) before it takes the app's place,
  as aio did; one that does not verify is not installed and the running
  version stays. A bundle never sealed, or a Mac without `codesign`,
  relies on the release's signed hashes as before.
- In the test world `aio_shell::desktop::notify` answers `Ok` and shows
  nothing (it failed with "no window", so apps guarded each call with
  `in_sandbox()`), and `tooltip` and `icon` only keep what they are
  given. A blank title is still refused.
- `Markdown` reads pipe tables (with column sides and `\|`) and task lists
  (`- [ ]`, `- [x]`), and takes `highlight`: a fence's `(language, text)` to
  the elements of its code. `markdown::Block` has a `Table` variant,
  `markdown::Inline` a `Task` one: a `match` over either needs an arm for it.
- `Chart` is in the kit: it no longer needs the `draw` feature (`Heatmap`
  and `Canvas` still do). It draws areas (`Series::area`) and bands
  (`Series::band`: a range between a low and a high), reference lines
  (`refs: vec![RefLine::y(80.0, "limit")]`), a time axis (`Axis::time`:
  ms since the epoch, ticks at round local times) and tells the point
  under the pointer to `onhover`, for a readout of the app's own. `Mark`
  has `Area` and `Band`, `Scale` has `Time`: a `match` over either needs
  an arm for them.
- `Tooltip` is anchored to its trigger in the window (CSS anchor
  positioning, where the browser has it): a scrolling or clipping box
  around it no longer cuts the bubble, and with no room on its side it
  flips to the other one. Where it had room it shows where it did.
- A release web page whose Rust panicked shows a plain "Something went
  wrong" bar with a Reload button, where it showed a dead page
  (`window.__aioCrashed` replaces it).
- `e.prevent_default()` works where the page waits for the handler: a
  `keydown` in a desktop window (answered within 50 ms) and every event of
  a web build. `data-aio-prevent` stays for the rest; a dev build says once
  per call (`ui:prevent-default`) when a call came too late to matter.
  `air::Root::default_prevented()` and `air::PREVENTED` carry it for a host.
- A `for` in `rsx!` with no `key:` on its row's first node compiles: its
  rows are keyed by their place, as aio's are. A dev build says so once per
  list (`ui:unkeyed-for`) and `ax lint` warns (it was an error), since the
  place is the wrong key once rows are reordered, removed or edited.
- New apps (`ax create`) take `[ui] theme = "auto"` and the short
  `style { {aio::use_css!("assets/style.css")} }`: aio's look for plain
  elements while `assets/style.css` holds no rule, then only the tokens and
  the kit's controls, so an app's own CSS never meets a look it did not
  ask for (aio's `theme: "auto"`). Existing apps keep what they have
  (`theme = "full"` and the longer `use_css!` form work as before); to
  move one, set `theme = "auto"` and use the short form.
- A hot reload (`ax dev`, a markup edit or a patch) keeps the page's nodes
  where the new view's are alike, as aio's does: focus, scroll, typed text,
  a mounted island and a `<Browser>`'s `<webview>` survive a view edit.
  Before, the whole page was removed and built again. A redraw of an
  island's box (new props of its parent too) keeps the nodes its script
  made.
- The copies set aside beside a store no longer pile up: a boot keeps the
  newest three of each kind (`state.db.v<n>-<seq>.bak`, `.damaged-<ms>`,
  `.replaced-<ms>`), and a start that upgrades many cells makes one
  `.bak`, not one a cell. Move one out of `data/` to keep it for good.
  Backups (`ax backup`, `ax reset`) are never removed.
- `[history] max_mb` (default 256): the store's history (the events and
  the older snapshots, all its cells together) takes at most this much;
  older steps fold, as past `keep`. An app with a longer history loses the
  oldest steps of `ax timetravel` at its first start; a higher `max_mb`
  keeps them.
- A saved snapshot that isn't JSON any more no longer stops the app: the
  cell starts from the one before it and the calls since, said in the log
  and a report, the file as it was kept as `.bak`. Where the log no longer
  holds them, the refusal names `ax reset`.
- An app that stops on an error as it starts exits in a contained run (an
  agent's `ax start`, `AIORT_NO_OPEN`), so `ax start` says why at once. It
  showed its message on the nested display and waited for an OK, "up, but
  its window isn't ready".
- An effect started with no tokio runtime on the thread (a ported store's
  missed schedules firing as the cell opens at boot) runs on aio's own
  runtime; it was dropped with an error line.
- A `#[coalesce]` call from a view compares the state once, not twice:
  the views are told which fields changed by the comparison the call made.
  A step beside a plain `Vec` of 1000 rows compares 1000 rows, not 2000
  (a field held as `aio::Big` compares none, as before).
- Smaller apps: the tasks aio starts for itself are one type to tokio, not
  one each: 83 KB less in the template's release binary (1.5%).
- A cell adds 12% less to a release binary (28.4 → 24.9 KB each in an app
  of 22 small cells): what `client!` and a `Global` share is compiled
  once, not once per cell.

### Fixed

- A handler a component was given (`onsave: EventHandler<..>`) and called
  after an `.await`, in a handler or a task of its own, ended the window
  (`a callback called after the view that made it ended`) when the parent
  had given the component new props meanwhile. It stays valid now, and calls
  the latest closure the parent gave.
- `serde_json` is 1.0.157 at least, also in an app that moves to this
  release: earlier ones could overflow the stack on JSON from outside
  (RUSTSEC-2026-0650), and had two smaller holes (RUSTSEC-2026-0649,
  RUSTSEC-2026-0659).
- `ax pin` no longer says a struct's field is gone when the struct moved to
  another crate and is re-exported at its old path (`aio_shell::page::Pick
  { title, .. }`).
- A `{` never closed in a text of `rsx!` is a compile error; it was shown
  as written, its value never read.
- A compile error in `rsx!` points at the value that is wrong, where it
  underlined the whole call: a bad format string (`"{x:!}"`, also in a
  component's prop), a name that does not exist, a value that can't be
  shown, a `for` over what is no iterator, a prop the component has not.
- `ax trigger` on what quits the app (a Quit button) and `ax call` of a
  method that does say `delivered; the app ended` and exit 0. They failed
  with `the window is not open yet` or `the link dropped`. An app that
  crashed on it is still an error.
- The kit's `Slider` draws its own track (`--aio-ui-line`) and its filled
  part (`--aio-ui-accent`): for a pale accent Chromium drew a near-black
  track on a light page.
- The kit's `Markdown` keeps nested lists nested (ordered, unordered, task
  lists, mixed), and an item's wrapped text, paragraphs and code fences in
  the item; a blank line between two items no longer starts a new list.
  `markdown::parse` gives what an item holds under its text as
  `Inline::Nested(blocks)`, last in the item: a `match` on `Inline` without
  a `_` arm needs one for it.
- `WindowEvent::Resize` says the window's viewport (`innerWidth`,
  `innerHeight`), and only when it changes. It was the size of the app's
  root, so an app that grew its content on a resize heard resizes forever.
  For an element's own size use its `onresize`.
- `ax pin` names the migration pages of the releases it crosses also when
  it rewrote nothing: they say what acts differently.
- A refused `ax pin <version or checkout>` ended in a line on an app by
  that name.
- A logged call whose method is gone, and `saved_shape`'s finding on it,
  name the fix of a rename too: `#[name("old")]` on the renamed fn.
- `ax start --cdp` named its port as open though the app's build opened
  none (an app on aio-rs 0.2): it says so.
- `ax start` and `ax dev` of an app whose launcher package has helper
  binaries of its own (`[[bin]]`) sometimes ran a helper in its place:
  whichever cargo built last. They run the app's.
- `ax shot` right after `ax start` was a blank window, and `ax wait
  --idle` called it idle, in an app that computes before its view first
  draws: both wait for that draw now.
- The warning on a frame over 256 KB (`the view draws that much for one
  change`) no longer names a page's first one: its whole stylesheet and
  first screen go over once.
- `ax lint` hinted at a class of the kit's look once per rule of it, with
  what its other rules set still in the list, and at an assert in a loop
  over a table in a typed `let` (`let cases: &[..] = &[..]`) or collected
  from one.
- `ax docs` (and `ax pin`'s check) in an app on a Mac or Windows said the
  app's own aio-rs isn't readable: it asked cargo for the crates of every
  system, and those another system alone builds were never fetched.
- Windows: the first start after an update ran the app as `\\?\C:\…`, so
  its own path (its login entry, what it starts) read that way.
- `{{` and `}}` in a component's string prop (`source: "fn main() {{}}"`)
  stayed doubled when the string had no `{value}` beside them.
- `GlobalKeys` and `Modal` took the focus from a field inside them as they
  were drawn: from an `autofocus` one, and, at each hot reload, from the
  one being typed in.
- A hot reload (`ax dev`) lost what a view provides to the views below
  (`provide`): an app in a `GlobalKeys` showed a blank part, with
  `use_window_event needs a GlobalKeys around the app`, until a restart.
- `ax trigger <app> window press ctrl+r` (and the window's other keys: zoom,
  print, DevTools) did nothing: a key sent to the page passed the window's
  own keys by. They take it now, as a keyboard's.
- `ax snapshot <app>` (and `ax state <app>` with no cell) left out a cell
  with nothing in the store: one changed a moment ago, or one that is
  never saved. And `ax state notes` in the folder of `notes` was read as
  a cell of that name; it is the app, unless it has such a cell.
- Two `ax` that start a nested display at the same moment no longer end up
  on one: each makes sure the server on its number is its own, and takes
  another number when it isn't.
- A warm test browser that is stuck (left so by a killed run) no longer
  fails every run after it until it is killed by hand: one that greets no
  test in 10 s is ended and replaced, never while another test process
  uses it. One that outlives its idle time or its own test process is
  ended by the next run, and one quitting no longer takes away the socket
  and folder of the one started after it.
- A UI test that waits for its turn to open a page (the pages open at once
  are limited machine-wide) says so after 3 s: who has them open, how many
  tests wait, the load, the setting (`AIO_TEST_JOBS`). On a loaded machine
  a whole suite waited for minutes without a word, one page at a time; now
  a quarter of the CPUs are always allowed, and more as the machine frees up.
- A test that opens a second `TestUi` on a thread it started no longer
  waits for itself for good where one page at a time is allowed.
- A `for` row whose item changed under the person's hands (a click that
  selects it, a key typed into its field) was removed and inserted
  again, so it lost focus: a list's `onkeydown` missed the next key, and
  an editable row took one character at a time. See Changed.
- `TestUi` (and `ax trigger`) counted the overflow of every box around an
  element against it, also for a `position: fixed` or `absolute` one that
  those boxes do not cut: a click on a fixed dialog inside a short
  `overflow: hidden` root failed as "cut off from view". Only the boxes
  that contain it count now.
- `ax dev` started on its last build as "nothing changed" when a file the
  build read (an `include_str!` bundle) was saved while that build ran: it
  compared the file's time with the binary's, written later. It compares
  with the moment the build began.
- `ax release <app> --workflow` named a tag one too low: committing the
  workflow it wrote moves the app's version up by one, so the workflow's
  own tag check failed. It names the version after that commit.
- `ax pin` moved an app to a release without a `#[cell(..)]` flag (or a
  `#[methods]` attribute) it uses and said nothing; the build then failed
  on `unknown cell flag`. The flags are in the API listings now
  (`scripts/api/aio-rs-macros.flags.txt`), and such a move is refused,
  naming each use, as for a removed item (between releases that list
  them: 0.7 and newer).
- `ax build` and `ax install` refused an app whose thin-LTO build was
  over `[build] budget_mb` though the build that ships (fat LTO, ~14%
  smaller) fits: the budget is checked on the shipped build (`ax release`,
  `--ship`, `--sizes`); a faster, bigger build over it is only told.
- `ax upgrade <version>` of a tag whose builds were never published
  stopped at a bare 404: it says the release has no files and how to build
  that version.
- A macOS build from Linux or Windows failed to link when a dependency
  is also a `cdylib` (`unsupported linker arg: -exported_symbols_list`):
  the export list of that dylib, which is never shipped, is left out.
- `aio::app_version!()` in a plain `cargo build` reported `Cargo.toml`'s
  version even when `aio.toml` pinned another (`[app] version = "1.4.2"`),
  so `ax build` and a workflow's `cargo build` disagreed. A pinned version
  is now reported as written by both. A `major.minor` one is still
  numbered only by ax (it counts commits): pin it where a tag must match.
- Windows: a portable copy (its home the `[home] portable` folder beside
  it) updates itself in place, as an AppImage does; only the copy in
  `%LOCALAPPDATA%\Programs\<id>` could.
- An updated AppImage kept its first file name, so
  `notes-1.2.0-x86_64.AppImage` held 1.3.0. Once the update is in place
  the file takes the new version's name, and a menu entry that starts it
  follows. A name the person gave stays.
- Unix: a program started with `aio::process` kept running when the app
  ended with no stop (a crash, `kill -9`); only Windows ended it, with its
  job. A small `sh` watchdog, started with the app's first program, now
  kills each tree still running once the app is gone.
- Windows: an app whose home was made by an elevated run (owned by the
  Administrators group) stopped at start from a plain run with only
  "Access is denied. (os error 5)": the folder's access list could not be
  set again. A folder that already admits only this user, SYSTEM and
  Administrators is used as it is; one that can't be made private says
  which folder, why, and the `icacls` line that fixes it.
- With no `XDG_RUNTIME_DIR` (a `su` or `sudo -u` shell, a cron job, a
  container) every user's apps put their sockets under one `/tmp/aio-rt`:
  the first user owned it and no other user's app could start. Each user
  now has `<temp dir>/aio-rt-<uid>/`. A newer `ax` or peer still finds an
  app built before this change where it put its sockets (read only, and
  only in a dir of the same user's).
- A macro's named argument in an `rsx!` hole (`{format!("{n} left", n =
  left.len())}`) did not compile (`cannot find value n`): the name was
  taken for a variable the hole reads. Only its value is.
- A page with a `<th scope="col">` threw in `TestUi` and `ax surface`
  (`Cannot read properties of undefined (reading 'some')`): the header's
  `scope` property was taken for one of the surface's own scopes.
- A large frame for the page (over 48 KB) crosses Electron's IPC in pieces,
  a key's answer too: Chromium hands a large message over as a
  shared-memory file, and a page was seen holding one open per frame for
  good. A frame over 256 KB is said once in the log (`[vitals]`).
- On a Linux that can't start Chromium's sandbox (Ubuntu 23.10+ without the
  `.deb`'s AppArmor profile), an app that shows other sites (`Browser`,
  child windows) ran their pages unsandboxed: other sites are now off
  there, said in the log with the ways to get them back. The app's own
  page still opens.
- The GPU that draws the page is named in the log once the window is up
  (`[gpu] the page draws on ANGLE (…)`, software said as such). A GPU that
  failed to start once kept every later start in software for good: the
  app's next version tries it again.
- The page's own `location.reload()` did nothing in the app's window (the
  shell refused it as a navigation): it reloads the page, and the app draws
  it anew.
- `ax record` of a range holding a time-travel move that changed the state
  (an undo, redo, go-to or a load) still wrote its state assertion as exact:
  the test makes the calls again but skips the move, so that assertion could
  never pass. The state is asserted only when the move put back the state
  the cell already had; otherwise it is shown, not asserted.
- A link's query or fragment with a `\` (`/files?path=C:\dir`, `#a\b`) had
  it read as a path separator and turned into `/`, so the app saw
  `C:/dir`: a `\` is a `/` in a path only, as a browser reads a special
  URL, and the rest keeps it as data.
- An async method's branchy awaited `let` that ends its block (`if … {
  let x: T = match … { … await … }; }`) expanded to a call of a join
  method never defined: it didn't compile.
- A rollback onto a newer build's data whose calls after its snapshot
  were never saved (a crash) booted a dead, quarantined cell: the older
  build now boots from the snapshot, skips those calls, and saves no
  snapshot itself (not even at a checkpoint), so a roll-forward still
  finds them in the log and replays them.
- `ax trigger <app> <path> click` reported a failure when the click was
  delivered but the page paused before the read after it (a long handler, a
  frame's `debugger`): an agent could send the click again, and the page do
  it twice. It says the page is busy, as for any delivered input.
- `ax cost --window` with a second count too big for an `i64` (`9223372036854775808`)
  multiplied with overflow and panicked in a debug build: it is over the hour
  and refused, as any other is.
- `[log] suppress` matched `cell.method` by splitting at the first dot, so a
  cell whose id holds one (`a.b`) had its key silently ignored.
- `[perf.methods]` checked its keys against a cell's methods by splitting at
  the first dot, so a cell whose id holds one (`a.b`) never had its typos
  found, and a valid key for it was reported as another cell's typo.
- A wasm build with the views (`kit`) but without `web` failed on internal
  paths (`crate::held`, `notify`): a UI library can build for the page on
  its own now (the app's page still adds `web`).
- A `[capabilities] network` entry whose port isn't one (`api.example.org:80x`,
  `api.example.org:`) was read as the host alone, letting every port
  through. It is refused now, and such an entry in a list lets nothing.
- A wildcard `[capabilities] network` entry with a port
  (`*.cdn.example:443`) was accepted but matched nothing, since the port
  was read as part of the suffix: the port now narrows the wildcard, as
  it does a host.
- A cron schedule's next run was searched five years ahead, less than
  the longest wait a valid one has: a leap day schedule (`0 0 29 2 *`)
  found no run between 2096 and 2104 and never fired. It searches nine
  years now, and a day that never comes (Feb 30) still ends it.
- A serialized transaction call whose caller aborted its await while it
  waited for its turn ran anyway when the turn freed, committing work
  nobody waited for. It is dropped instead; the queue is bounded
  (100,000 waiting calls) rather than holding their arguments without end.
- air: an eval whose view ended kept its page slot (and its closure)
  forever; so did a script that failed to load or never settled. The slot
  now goes once the script ran. An eval sent text that is not JSON
  aborted the rest of its frame; it is said and skipped. A field the app
  never writes kept every typed value (a long text in a `textarea` grew
  quadratically); the newest 64 are kept.
  Server painting and hydration keep a `textarea`'s children when the
  view sets no `value`, where the draft was lost before.
- `ax dev`: `--fresh`, `--display` and `--size` written after a bare `--`
  belong to the app. A `--fresh` there no longer threw away an app
  instance's home.
- `ax start`/`ax restart`: the launch is recorded as its flags and, after
  `--`, the app's own words, so a restart's words replace the recorded
  ones whole instead of appending (`ax start cli a.md`, `ax restart cli
  b.md` ran with both). The app's own process keeps the `--` too: a word
  after it (`--home=/evil`) is data, never an aio flag (a start dropped
  the `--`, so the app read such a word as its own `--home`).
- `ax --app=name` is read as `--app name` (it was passed to the app as a
  word).
- `[client.timeouts]` refuses a key that is not `cell.method` (`pay`,
  `.pay`, `notes.`): it named no method, so it silently waited the default.
- `ax build` refuses two kinds at once (`--web --android` built only the
  web page, silently); `--list` and `--sizes` stand alone.
- `ax watch --wait` now governs its first start too (it waited 30 s);
  `ax surface <app> <path> --headless` is refused rather than ignored;
  `ax keygen app extra` is "one word too many" at once, not a run that
  fails later (usage prose after a `|` alternative is no word).
- `ax agent --list --json` is JSON, as `--json` promises.
- A `--wait` or duration past a day is held at a day, and one a
  `Duration` can't hold is a usage error (exit 2): `--wait 1e300` and a
  huge `ax stop --wait` panicked. `ax prune --days x` and an unknown
  `ax add` kind exit 2 (usage), not 1.
- The window is titled by the app's id when `[app] name` is unset (it was
  empty). A splash `min`/`max` over an hour is refused (Electron fired it
  at once), and the splash image must be a PNG at build, as the icon must.
  A PNG header naming a size no real image has (over 65,535 px a side) is
  refused, so the icon and splash sizes can't overflow.
- Every browser session (a guest, a child window) fetches spell-check
  dictionaries from where `[app] spellcheck` says, not Chromium's CDN.
- `aio://app/file/…` refuses a `..` step and a NUL byte.
- A whole backup restored on Windows whose file list held `\` or a drive
  prefix (`..\..\evil`, `C:evil`) wrote outside the app's data dir: such a
  step is refused, as `/`, `.` and `..` already were.
- `aio::http::set_cookie` with an `expires` before 1970 or past year 9999
  panicked (`httpdate` writes neither), taking the answer down with it: an
  earlier date is 1970 (already expired) and a later one 9999's last second.
- `ax replay`/`ax record` with a range past what SQLite's sequence holds
  (`9223372036854775808`, `18446744073709551615..`) wrapped to a negative
  bound and replayed every event, not none.
- A persist `exclude` path with a `*` over a list (`feeds.*.busy`) deleted
  the same key inside each item's own children (`feeds[0].meta.busy`) and
  left `feeds[0].busy` behind in some shapes: the `*` is the index there
  now, and reaches only the item's named key.
- A static file answer with a matching strong `If-Range` (`Range:
  bytes=…`) sent the whole file instead of the range, so a resuming client
  re-downloaded everything: a strong tag that matches now takes the range,
  while a weak tag, another tag or a date still sends the whole file.
- An HTTP route's `*name` segment, or a `*` before the last one
  (`/a/*/edit`), never matched: `*name` was read as a literal, and a
  mid-pattern `*` took the rest and ignored the segments after it. Both
  match as `aio::route` reads them now, and the plugin collision check
  erases a star's name (`/u/*` and `/u/*rest` are one route).
- Two plugins on one route spelled with trailing slashes (`/u` and `/u/`,
  or `/` and `//`) booted: the matcher trims a pattern's trailing slashes,
  so they are one route, and the collision check says so now.
- A form schema's whole-number bounds (`minimum`, `maximum`,
  `exclusiveMinimum`, `exclusiveMaximum`) and `multipleOf` were compared as
  an `f64`, which can't tell neighbours past 2^53 apart: a value one past a
  `maximum` of `9007199254740992`, or an odd one under `multipleOf: 2`,
  passed. Whole numbers are compared exactly now, and a form's text is read
  as its whole number exactly too.
- A form schema compared `enum`, `const` and `uniqueItems` by how a number
  was written: `1.0` was not the `1` a schema names, and a list holding
  both counted them as two items. Numbers compare by value there now, as
  JSON Schema says (whole numbers still exactly past 2^53).
- The script shrinker (`aio::shrink::js`, which a web build and the kit's
  scripts go through) read a regular expression after a control
  statement's `)` as a division (`if (a) /[//]/.test(b)` became
  `if(a)/[`, the rest of the line taken for a comment): a statement starts
  there, so a `/` is a regular expression, even one holding `//` or `/*`
  in a class, and it is kept as written now.

## [0.6.6] - 2026-12-09

`ax` starts an app on an older aio-rs, the one it was built against, as old aio does.
- `ax <verb> | head` no longer ends in a panic when the reader closes the
  pipe early.
- `ax agent sync` named the accounts' table of `aio.toml` `[auth]`; it is
  `[accounts]`.

### Fixed

- `ax` no longer asks cargo for an aio-rs-shell feature the app's own aio-rs
  lacks (`port` for a `[app] port_of`, `door`, `updates`, `native-splash`).
  An app on aio-rs before that feature (a port on the 0.5.0 compat line) failed before compiling: `depends on aio-rs-shell with feature port
  but aio-rs-shell does not have that feature`. It now builds as its own
  release's ax builds it, and ax says once which feature it left out.
  What the app's shell has is read from a path checkout's manifest, else
  Cargo.lock, else its git tag; `build::SHELL_SINCE` dates each feature.

## [0.6.5] - 2026-12-09

A cell that mostly holds live facts folds its history again: two fixes
from the 0.5 compat line, brought to 0.6.

### Added

- `#[cell(log_changes)]`: an event keeps what its call changed of the
  saved state (`{"$tx": {"$patch": ops}}`), not its arguments. A cell
  whose `#[transient]` fields hold probes or progress logs next to nothing
  for them, writes no saved state on a live-only call, and `[history]
  keep` always folds it, at the newest snapshot, without replay.
- `#[name = "start"]` reads as `#[name("start")]` (the 0.5 compat line's
  spelling), so an app ported on it builds unchanged.

### Fixed

- A history fold no exact snapshot can make is skipped before it replays:
  with a `#[transient]` field holding something, every fold replayed the
  whole log since the last snapshot inside the cell's call and then gave
  up — an app whose cells always hold live facts froze for tens of
  seconds, more often as the log grew, and the log never shrank.

## [0.6.4] - 2026-12-06

A window that holds every screen (`page::cover`), and fixes: `AioLink`'s
and `AioPeer`'s call futures are `Send`, `ax pin` in a workspace and off a
checkout, `ax lint --from`'s rewrites.

### Added

- `aio_shell::page::cover(on)`: every other screen covered, or uncovered.
  On each display but the window's, a blank window in the app's
  background, fullscreen and above all, that takes no focus and can't be
  closed; a screen plugged in while covered is covered too. With
  `fullscreen(true)`, an app holds every screen (a break, a kiosk).

### Fixed

- `AioLink::call`, `call_for` and `stream`, and `AioPeer`'s, returned a
  future that wasn't `Send` (it held its streamed pieces' callback as a
  `dyn FnMut` across its awaits), so an app couldn't await one in a cell
  method or `tokio::spawn`, only on a thread of its own. They are `Send`
  now (`stream` when its `on_part` is).
- `ax pin`, when cargo couldn't resolve the move: it said "nothing
  changed" and put the Cargo.toml files back, but not a Cargo.lock cargo
  had already written. Cargo.lock is put back too.

- `ax pin <version>` of an app that took aio-rs from a checkout (a
  `path` dependency) failed: `cargo update -p aio-rs` matched nothing,
  the lock's checkout crates no longer named in Cargo.toml. Moved off a
  checkout, Cargo.lock now takes what is new (`cargo update
  --workspace`), the rest kept.

- `ax pin` of an app in a workspace whose crates take aio-rs from its
  `[workspace.dependencies]` (`aio.workspace = true`) said "no aio-rs
  dependency": it read the app's folder alone. It now reads and moves the
  workspace's Cargo.toml files and Cargo.lock; so does `ax lint --from`'s
  pin.
- `ax lint --from` and `ax pin` rewrote only 0.6's breaks: an app moved
  from 0.2, 0.3 or 0.4 met the older ones in `cargo check` or a failing
  test. They now rewrite an `Opt { .. }` literal without `view` (0.3:
  `view: None`), `scroll_to(true)` / `scroll_to(false)` (0.5:
  `ScrollBehavior::Smooth` / `Instant`) and a number of ms given to
  `TestCells`' `advance`, `settle_for` and `budget` (0.5:
  `Duration::from_millis(ms)`; `advance(-ms)` a TODO, `rewind`), and leave
  a TODO above an `rsx!` `main` without `class: "container"` (0.5: a bare
  `main` lost the theme's centred column). A state read at the top of a
  body (0.2: a body runs once) is not found: it is also how a value is
  read once on purpose; the dev build's `[hint]` names each place
  ([migration](docs/migration/README.md#a-body-runs-once)).
- An async method's caller could have its answer, or hear it was
  aborted, before the call left `Handle::pending`: read at once on
  another thread, `pending` still counted it (seen on GitHub's Windows
  runner). Its effect now leaves the calls in flight just before its end
  is sent.

## [0.6.3] - 2026-12-02

A fix release from 0.6.2's run on GitHub's Windows runner: a store's fold
could fail with "database is locked" when its background thinning
committed at the same moment. No API change.

### Fixed

- A fold (`Store::fold_before`, and `[history] keep`'s, run every 256
  commits) read whether its snapshot was still there before it wrote: in
  WAL mode that read pins the file as it was, so a thinning of old
  snapshots that committed in between failed the fold with "database is
  locked" instead of waiting for it. The fold now writes first, waiting
  for the lock, and then reads the file as it is.

## [0.6.2] - 2026-12-02

A fix release from 0.6.1's run on GitHub's runners and on cargo 1.100: a
sync connect overflowed Windows' 1 MB main thread in a debug build, the
test browser refused its pipe to Windows' built-in Administrator, a copy
could come back from `connect` not yet online on a busy machine, and
`ax dev`'s hot-patch missed cargo 1.100's fingerprints. No API change.

### Fixed

- A sync copy's connect (`Remote::connect`, `Source::connect`,
  `TestServer::client`, `Sim::start`) took 600-800 KB of stack in a debug
  build: on Windows' 1 MB main thread a program that connected from
  `main` overflowed it. The handshake's futures are boxed: about 100 KB.

- `aio::testing`'s browser, run as Windows' built-in Administrator
  (GitHub's runners' user): its pipe was refused as "not this user's
  alone", the DACL Windows writes back (`LA`) compared with one written
  with the full SID. Both are now as Windows writes them.

- A copy that connected could come back not yet `online()` on a busy
  machine (its link task started past the 1 s waited for): `connect`
  now waits up to 10 s, returning as soon as the link is up.

- `ax dev`'s hot-patch with cargo 1.100, whose build folder keeps each
  unit's fingerprint in `build/<package>/<unit>/fingerprint` (no
  `.fingerprint`): the patched library's and binary's fingerprints were
  not found, and cargo could trust a patch's build as its own. Both
  layouts are read.

## [0.6.1] - 2026-12-01

A fix release from 0.6.0's first run on GitHub's runners: `ax dev`'s
hot-patch kept a library's thread-locals only when builds were
incremental, a release build in a symlinked folder kept the folder's real
path, an AppImage runtime download gave up at a short answer, and
curve25519-dalek moves past RUSTSEC-2026-0620. No API change.

### Security

- curve25519-dalek 5.1, past RUSTSEC-2026-0620 (a wrong scalar product
  in its AVX-512 backend), for pairing's CPace (feature `tls`).

### Fixed

- `ax dev`'s hot-patch: with `CARGO_INCREMENTAL=0` in the shell (as CI
  sets it), a patched library reached its thread-locals through dynamic
  TLS, a fresh copy each: a counter started over. Hot-patch builds are
  incremental whatever the shell says, and a patch whose code still
  reaches a thread-local that way asks for a rebuild instead.

- A release build in a folder reached through a symlink (a macOS temp
  folder: `/var` is `/private/var`) kept the folder's real path in its
  binary: the real paths of the home, cargo's home and the workspace are
  remapped too, and the check for the home reads its real path as well.

- `ax build --appimage`: a host that answered the runtime's download with
  a short page (GitHub's runners got 1 KB once) failed the build at once.
  A wrong body is asked for again twice, and the error says its size.

## [0.6.0] - 2026-12-01

Feedback from real app ports, an outside review measured against aio, and
a regret hunt that used aio and aio-rs side by side and fixed each place
aio still did better. New: aio apps call aio-rs apps with their own
`peer()`, unchanged, so apps move over one at a time; `#[mode(parallel)]`
(aio's default for async methods); a `server-app` template, a light `peer`
client for command-line tools, form rules on a par with Zod, Valibot and ArkType,
cancellable workers, TOTP recovery codes, `ax pair <app> <code>` over the
LAN, `aio::fetch`, `#[default(v)]` on a cell's field, Android App Bundles
(`ax build --aab`), and `ax release --aio-key`, which moves aio's own
users to a port through aio's updater. Faster: prebuilt aio-rs packs make
a new app's first `ax test` and `ax release` compile only the app's own
crates on any machine, a warm test browser, a web first visit of 121 KB,
and an offline queue whose cost no longer grows with its length. Safer:
retired signing keys kept, page media held to the app's network list, a
strict check that no machine path reaches a build, and a start error shown
to the person instead of nothing. A newcomer's compile errors name the
fix. This release breaks the API in places: `ax pin` and
`ax lint --from 0.5.0 --fix` rewrite what they can, and the
[0.5 to 0.6 migration guide](docs/migration/0.5-to-0.6.md) lists every
change with its before and after.

### Security

- **Breaking:** the window's and the web build's page load images and
  media only from the app's own files, `data:`, `blob:`, this machine and
  the hosts of `[capabilities] network`, as the app's other requests
  (they came from anywhere: a beacon in injected markup, or CSS reading a
  field's value into an image URL, reached any host). A refused one is
  said in the log with the line to add; `"lan"` or `"*"` in the list
  keeps any. `aio::page::policy` and `sealed` take the image sources
  (`aio::page::media`), and `aio::page::WEB` is `aio::page::web(media)`.

- A `.deb` with `runtime = "bundled"` runs Chromium's sandbox on Ubuntu
  23.10 and later: it installs an AppArmor profile that lets its runtime
  alone make user namespaces, as Ubuntu's own profiles for browsers do,
  where AppArmor 4 reads it (its removal takes it away), and the runtime
  finds it loaded instead of starting with `--no-sandbox`. No setuid-root
  helper is made. `aio_shell::runtime::sandbox_missing` takes whether one
  is loaded (`apparmor_profiled`).

- `ax keygen <app> --rotate` run a second time overwrote
  `<id>.previous.key`: the first key was gone, and a copy that trusted
  only it (it never ran a release of the second) could not follow any
  later roster. Each retired key is kept now (`<id>.previous.2.key`, …)
  and `ax release` signs the roster with every one of them.
- Electron 44.9.3 -> 44.11.6, the newest 44 release: six rounds of
  Chromium, V8, ANGLE, Dawn, Skia, PDFium, FFmpeg and WebRTC security
  fixes (44.10.1 to 44.11.5), Node.js 24.22.3, and the kit's
  high-contrast tokens now follow the system (`prefers-contrast` ignored
  it before 44.11.6). Every platform's SHA-256 is pinned from its
  `SHASUMS256.txt`; the first start of an upgraded app fetches it once.
- Windows: a folder made private before (`data/` and `logs/` of an older
  version, under `C:\ProgramData`) got its DACL, but what was in it kept
  the parent's: every local user could read `sync.token`, the app's full
  key, by its path. The DACL is now passed on to what the folder holds
  (once: a folder that has it already is left alone).
- The local door, private files and private folders admit root (Unix)
  and SYSTEM and an elevated Administrator (Windows) besides the app's
  user: they manage an app run as its own service account, and could read
  its key anyway. A private DACL now names SYSTEM and the Administrators
  group, as root reads a 0700 folder.

- A release build's path remap no longer depends on cargo taking
  `build.rustflags`: a `[target] rustflags` in a cargo config dropped it,
  shipping the build machine's paths. ax runs as rustc's wrapper and adds
  the flags to every crate's call (a `RUSTC_WRAPPER` you set still runs).
- A request's body had no time limit once its head was in: a client that
  sent a head and then a trickle of body (or none), on a public route,
  `/__aio/pair` or another path that reads before it checks the key, held
  its connection for good, past the 30 s head timeout. A body that sends
  nothing for 30 s now fails: a route answers 408.
- A server's render (`air::ssr`, a served page's first paint) wrote a
  `style`'s or a `script`'s text as it was: text from data holding
  `</style>` ended the element, and what followed was the page's markup.
  An end tag in such text is written `<\/` now.
- The server (`[server] listen`) kept a connection open for as long as
  its client liked: one that sent half a request head (slowloris), or
  none, or sat idle between requests held a socket for good, so a few
  thousand of them, no key needed, left the app no descriptors. A
  connection now has 30 s for each request's head and closes after 30 s
  idle, as hyper's default is (axum's `serve` left it off).
- A link on `/ws` took a message of up to 64 MB whole before it was held
  to `[server.limits] max_message` (4 MB by default): a client with the
  key could make the server hold 64 MB per link. A message is refused by
  its frame's head now, past the link's own limit, and the close still
  names it (1009).
- A server with an empty key (`aio::sync::serve(h, l, String::new())`,
  `Options::default()`) let in anyone who showed an empty one
  (`/ws?token=`, a route's `?token=`, an empty key cookie, `/__aio/pin`
  from this machine). An empty key matches nothing now; `open = true` is
  how a server asks for none.
- A client whose links share one socket (mux, every aio-rs client and
  page) and that stopped reading held that socket and its `clients` slot
  for good: the socket's own answers (a pong, a link's close) waited on
  it without end. They wait at most `SEND_TIMEOUT` (10 s) now, as a
  link's own sends do.
- `[capabilities] network` held a request through a proxy (`HTTPS_PROXY`,
  which aio's HTTPS client reads) to the proxy's host alone: one on this
  machine let every host through. Each target is held now, proxied or not.
- An aio-rs setting (`AIORT_*`, the sync key) whose value is not UTF-8 went
  on to Electron and every other program the app started: it is removed
  as any other is.
- An aio page's `sync-req` took one call of `[limits] calls_per_sec` and
  then ran each op it queued: one frame held tens of thousands of calls.
  Each op is a call now.
- `AioLink` grew an array by an aio app's patch of its length: a huge one
  ended the process. Only a shrink applies (as Immer says it).
- Windows: a private file (the control key, aio's lock record,
  `sync.token`, sessions, reports) took its folder's permissions: in a
  folder other users may read (a shared `--data`, `AIO_APPS_DIR`, the
  `C:\Temp` fallback) it was theirs to read too. It is made with a DACL
  that admits only the user now, as the app's named pipes are.
- Windows: a private folder (`data/`, `logs/`, aio's lock folder
  `%TEMP%\aio` or `C:\Temp\aio`) took its parent's permissions, and one another
  user made first, or a junction planted there, was used as it was. A new
  one is made with an inheritable DACL that admits only the user (what is
  made in it takes the same); one there already must be a real folder of
  the user's own, and is given it, as `chmod 0700` on Unix.
- Under a nonce policy (`[server.security] nonce`) a `<SCRIPT>` or
  `<Script>` got no nonce, so the browser refused it: a blank page. Tags
  and attributes are matched in any case now.
- An aio page that named one degraded part after another (`cdiag`) grew
  the server's memory for its session's life, each frame costing more
  than the last. The server keeps the 16 parts its health shows.

### Added

- `ax pair <app> <code>` pairs this device with the app's server found on
  the LAN by discovery (`[server] discover = true`), with no address to
  type, as aio's client picks it from its list of apps on the network.
  None answering, or several of the app (the code is one's), is an error
  that lists them and says how to name one. `aio::connect::pair_lan` is
  the same for an app's own client.

- TOTP recovery codes (aio has none: a lost phone was a lost account
  until its operator turned the factor off). Turning a second factor on
  answers 10 codes (`12345-67890`), shown once; each signs in once in
  place of a code, in the sign-in form too. They are kept hashed, good
  only for the secret they were made for, count toward the lockout when
  wrong, and end with the factor; the log says when one is used and how
  many are left. `POST /__aio/auth/totp/recovery` (with the password),
  `Auth::totp_recovery` and `Client::totp_recovery` make a new set. They
  live in a table of their own, which aio ignores on the same `auth.db`.
  **Breaking:** `aio::auth::client::Client::totp_enable` returns the
  codes (`Vec<String>`, was `()`).

- Feature `peer`: a typed copy of another running app's cell on this
  machine (`Peer::cell`, `aio::sync::Remote` on its local door) without
  the `server` stack (axum, hyper, tungstenite, the HTTP server). A
  command line that calls a running server took `server` for it: aio's
  `cli-tool`, ported, is 5.0 MB with `peer`, 6.9 MB with `server`.
  `server` has `peer`.
- An example page, [a folder scanner](docs/examples/disk.md): aio's
  `examples/disk` (its reference for long-running work) ported, with a
  spinner, cancel, a newer scan superseding, a bounded walk on a worker
  thread and no stale write, each tested as aio-rs-shell's doctests.
- `#[default(v)]` on a cell's field: its value in a new cell and in saved
  data that lacks it (aio's `state: { nextId: 1, filter: "all" }`; a
  string literal for a `String`), the other fields their type's default.
  A start value took `#[cell(custom_default)]` and an `impl Default`
  naming every field, and the migration guide's own worked example lost
  aio's `nextId: 1` (its port numbered from 0).
- `[history] max_events` (default 10 000 000): the store keeps at most
  its newest events, all cells together, and folds older ones as past
  `keep`. History was bounded by time alone: an app making a million
  calls a day kept 90 days of them, gigabytes. `Store::keep_events` sets
  it on a store opened by hand; the boot report shows it. aio-config's
  `History` has the field (a literal naming every field adds it, or ends
  in `..Default::default()`).

- A soak (aio's `soak.ts`): a served app with a saved cell under steady
  load (4 synced copies, about 20 calls a second, a scheduled tick, a
  copy reconnecting every 5 s) fails when its memory grows over 0.5 MB a
  minute: 10 minutes in GitHub CI's new `soak` job,
  `AIO_SOAK_MINUTES=4320` for 72 h ([proving](docs/testing/proving.md#the-soak)).
- The proof matrix: `proof-matrix.json` says where each target (Linux,
  Windows, macOS, updates and packages, the web build in Chromium and
  WebKit, a Windows VM and a Windows PC, a real Mac, Android on an
  emulator and a phone, the 72 h soak, aio interop) was last proven, at
  which commit, and the CI job or log that shows it. `python3 -I
  scripts/proof` marks a row BEHIND once its target's files changed
  after it, and says how to prove each target with no row yet
  ([when to use aio-rs](docs/basics/when.md#how-proven-each-part-is)).
- `ax kill --port n` (aio's `am kill --port=N`): ends the running app or
  instance serving on port `n`, the one `ax apps` shows on it.
- `ax` names the `ax` form of an `am` flag it spells otherwise, not the
  nearest spelling: `logs <app> --lines 5` says `unknown flag --lines
  (aio's; ax: --last N)`. One table holds them: `--lines`, `logs
  --filter`, `state --offline`/`--prod`/`--ui`/`--wait`, `create
  --client`/`--mirror`/`--jsr`, `ui --client`, `build --all-platforms`,
  `backup --force`, `preview --export`/`--props`, `surface --path`, `shot
  --out`, `cost --cell`, `agent --task`, `pin --latest`, `lab --version`,
  `tables --tables`.
  The verb `port` points at the migration guide (it was "did you mean
  cost?"), `am` at `ax upgrade` and `ax uninstall`.
- `Rule::pattern(re, msg)` and `Rule::url(msg)` in a form's schema: a
  port keeps the aio app's own regular expression (Zod's `.regex(/…/)`,
  matched as JavaScript does, the engine `Schema::json` reads `pattern`
  with) instead of a hand-written check that drifts from it, and Zod's
  `.url()` ([forms](docs/ui/forms.md#a-schema)).
- The migration guide says what an aio app's port gets otherwise:
  defaults that differ (a full offline queue: aio drops calls past 4 h,
  aio-rs refuses new ones), the state a view reads beside the door it
  calls, a one-object method argument kept as a `#[data]` struct so aio's
  pages, `am dispatch` and aio's journal still fit, selectors with
  arguments, every `am` flag with another `ax` form, and how an
  installed aio app's users move to its port (below)
  ([migration](docs/migration/README.md#installed-users)).
- aio's own updater installs an aio app's port: `ax release <app>
  --aio-key <aio key file>` also lays the port out as the aio app's
  release (`aio/<channel>/`: aio's signed format-3 manifest, the data its
  cells read; a Windows port as aio's folder, its binary named as the
  aio app's release already in the channel names it, refused rather than
  guessed when none says (`--aio-binary` overrides); a macOS port as
  aio's sealed `.app.tar.gz`, released on a Mac), and a port (ax turns on
  the shell's new `port` feature) takes aio's handover as an aio build
  does: the relaunch wait, the boot count of `update-pending.json`, the
  confirm and its sweep of aio's download, the rollback to the aio build
  after two boots that never came up (a `.app` set aside as aio does),
  Windows' first-boot token and one-click stamp, and the answer to
  `--aio-electron-runtime`. Proven with aio 1.0.28 on Linux (binary and
  AppImage), Windows (the one-click `.exe`'s install) and macOS, a
  rollback included.
- docs/aio-vs-aio-rs.md names where aio is still ahead, with numbers and
  the plan that closes each: build times, the web page's size, setup,
  build files and API stability; `scripts/numbers` measures aio-rs's side
  again
  ([compared](docs/aio-vs-aio-rs.md#builds-the-web-setup-and-stability)).
- A `Schema::json`'s messages in the app's words or language:
  `.says(f)` gets what broke (`Said`: keyword, limit, the value's type,
  the plain English) and gives the message; `Said::table(json)` reads a
  table of them, and the fixtures' `gen.ts` writes one from a Zod locale,
  so a port that ran Zod in German says what it said. A `says` that reads
  the app's language re-words the errors when it changes
  ([forms](docs/ui/forms.md#in-the-apps-words-or-language)).
- A form's `pattern` (`Schema::json`) takes lookbehind, backreferences
  (`\1`, `\k<name>`) and Unicode properties, as ECMAScript does;
  ArkType's ISO date and Zod's `z.emoji()` were refused
  ([forms](docs/ui/forms.md#one-schema-with-a-typescript-client-json-schema)).
  Every property ECMAScript has (Unicode 17: `\p{Lu}`,
  `\p{Script=Greek}`, `\p{scx=Deva}`, `\p{Hex_Digit}`, ..., each equal
  to V8's set): `Schema::json_with(TEXT, aio::unicode!(TEXT))` links in
  only the tables `TEXT` names
  ([forms](docs/ui/forms.md#unicode-properties)).
- `Schema::json` reads every keyword Zod 4, Valibot 1 and ArkType 2 write:
  nested objects and lists of them, unions (`anyOf`, `oneOf`), `allOf`
  (Zod's several `.regex`), `$ref` to `#` and `$defs` (a tree too),
  `prefixItems`, `propertyNames`, `minProperties`, `maxProperties`,
  OpenAPI's `nullable`, and any `format` beside its `pattern` (Zod's
  `cuid2`, `ulid`, `e164`, `base64`, ...). It agrees with each library on
  a few hundred values (`tests/fixtures/forms`, made by the libraries),
  but where it says otherwise on purpose, listed on the page. A union's
  problem is the one of the alternative that got furthest. ArkType's
  `message` is read as the field's message, and the page has the Zod and
  Valibot exports that carry their own messages
  ([forms](docs/ui/forms.md#the-librarys-own-messages)).
- A `Schema::json` keeps a library's code rules as typed Rust steps:
  `.before(field, rule)` (Zod's `.trim()`, `z.preprocess`) on a field's
  input, `.after(field, rule)` (a field's `.refine`, `.transform`) once
  its own checks pass, and on any `Schema`, `.check(field, ok, msg)`
  (the object's `.refine` with a `path`) and `.then(f)` (`.superRefine`,
  the object's `.transform`) on the parsed value: a port keeps every rule
  ([forms](docs/ui/forms.md#code-rules-refine-and-transform)).
- `Form::changed(field!(name))`: the field differs from where it started
  (aio's `field.dirty`); `edited` says it was edited at all.
- `ax create <name> --template server-app` (aio's `server-app`): a
  client-server app shown in the browser, its cell served and its page a
  synced copy of it (`Remote::open`), built by `ax build` as one CLI
  binary with its page in it and its supervisor files
  ([ax create](docs/clients/ax.md#ax-create)).
- `aio::effect::off_process(key, f, input)`: `off_thread` with a hard
  stop (aio's `worker.terminate()`): `f` runs in a new process of the
  app's binary, killed at once on `cancel_blocking`, the effect ending
  early or the app's stop, with no `cancelled()` check in `f`; a panic or
  crash in it is a refusal. `aio_shell::start` runs the job in that
  process (else `aio::effect::serve_off_process()`); an `ax dev` app's
  hot-patched `f` runs patched in the app's process (said in the log); a
  page and Android run it as `off_thread`
  ([performance](docs/performance.md#6-keep-methods-short-heavy-work-off-the-thread)).
- `ax build` of a `ui = "browser"` app that serves (client-server or
  server) builds its web build into its binary (`aio::config!()`,
  `Build::shell_files`): its server's page when the app names none, so a
  server-app is one file with its wasm page. `--smoke` waits for the
  server to listen before asking for its page
  ([targets](docs/build/targets.md#a-server-with-its-own-page-aios-server-app)).
- `ax test` refreshes the app's `ax testgen` table first, as a union: new
  names its root shows on fresh cells are added, names from a running
  window stay while the app's code still says them, and a stale name is
  said: dropped when no test uses it, else deprecated so each use warns
  ([ax testgen](docs/clients/ax.md#ax-testgen)).
- `aio::kit::redux_devtools(on)`: a dev build's Redux DevTools bridge
  turned off at run time (aio's `disconnectReduxDevTools`), letting go of
  the extension, and on again from the state then
  ([time travel](docs/debugging/time-travel.md#in-redux-devtools)).
- `Remote::hello()` (`aio::sync::Hello`): what a copy's server said of
  itself as the link opened, aio's `peerHello`: its app's id and version,
  its aio-rs version, the user the copy calls as. A server's first state
  now carries them ([sync](docs/state/sync.md#offline-and-reconnects)).
- A TestUi name (or an `ax trigger`'s) that matches nothing says the one
  it most likely meant: `no element with data-t="Toggel" (did you mean
  toggle?); the handles there are: …`, case aside and up to two letters
  off (a quarter of a long name's).
- `ax testgen <app>` with the app not running: its root view (`--root`,
  default `App`) is mounted alone in TestUi on fresh cells, by a test of
  the app's written for the run, and its names make the table, as aio's
  `am testgen` renders headlessly. It needed the app running before
  ([ax](docs/clients/ax.md#ax-testgen)).
- aio's `server-app` target: a `client-server` app built as `cli` gets
  the supervisor files a server gets (systemd, launchd, Windows' service
  manager; the user's and the system's), and started by one
  (`AIO_SUPERVISED=1`) it serves with no window and opens no browser, as
  `--client=server-only`, and a stop (`ax stop`) stays down (exit 143);
  a Windows service of it answers the service manager. `ax build
  --smoke` starts such a bundle headless and asks for `/__aio/health`,
  `/`, each file its page names and each `.wasm` its scripts name, each
  to answer 200 (aio's `server-app` smoke)
  ([targets](docs/build/targets.md#a-server-with-its-own-page-aios-server-app)).
- `aio::effect::cancelled()`: `off_thread` work sees that it was given
  up (`cancel_blocking`, its effect aborted, timed out or ended by the
  app's stop) and stops between chunks, as `blocking`'s work checks its
  `Cancel`. Natively an `off_thread` `fn` had no way to know and ran to
  its end; in a page its worker is ended at once, as before. The
  performance guide shows work that can't check run in a process of its
  own, killed at once (aio's worker cells end their thread)
  ([performance](docs/performance.md#6-keep-methods-short-heavy-work-off-the-thread)).
- `ax build <app> --aab`: the APKs and the Android App Bundle for Google
  Play, without `[build.android] aab = true` (aio makes one from a signed
  release). Every bundle is checked as Play checks it before the build
  says it is made: a target of API 36 or higher, not debuggable, the
  app's library for every CPU type; what Play would refuse fails the
  build with the reason (an EC keystore named, say). The build names its
  upload key and the upload steps
  ([Google Play](docs/build/targets.md#google-play)).
- `scripts/android-gate` also installs the sample app from its Play
  bundle, as Play would: split APKs made by Google's bundletool (pinned
  by its SHA-256) installed over the APK release, its data kept. Then
  it presses Back: the app's own `aio::kit::use_back_button` handler
  must take it ([ci](docs/build/ci.md#the-android-gate)).
- A warm `ax test`: the UI tests' browser is kept warm between runs on
  Linux and macOS (one per user, runtime, flags and aio-rs version, on a
  socket in a folder only that user may enter; each test's pages closed
- Prebuilt aio-rs: a new machine's first `ax test`, `ax dev`, `ax
  build`, `ax build --web` and `ax release` (and `ax setup`'s warm build)
  download aio-rs and its dependencies built, C libraries included,
  instead of compiling them. Each release publishes four packs per
  platform (`dev`: the folder `ax dev` and `ax test` share; `release`:
  `ax build`'s thin LTO; `ship`: `ax release`'s and `ax build --ship`'s
  fat LTO; `web`: `ax build --web`'s wasm32 units), listed in its signed
  `SHA256SUMS` and checked against the key `ax upgrade` pins; a pack is
  found by the toolchain, the build's setup and the locked versions
  aio-rs is built from, and `ax create` seeds a new app's `Cargo.lock`
  with aio-rs's own, so they match. Any mismatch (another toolchain, an
  aio-rs checkout, offline, a bad signature, an older glibc) builds
  locally, said once; cargo still rebuilds any unit whose fingerprint
  differs. On by default; `AIORT_PREBUILT=0` turns it off. Measured end
  to end with packs from this tree, the template, an empty build folder:
  Linux (12 of a loaded machine's cores, loopback): first `ax test`
  4.4 s (28.9 s compiling; aio: 7.7 s), `ax dev`'s build 2.5 s (18.2 s),
  `ax build` 19.3 s (73.3 s), `ax release` 26.7 s (73.5 s), `ax build
  --web` 27.9 s (75.1 s); packs 131, 104, 104 and 74 MB. macOS arm64
  (6 cores): first `ax test` 4.1 s served on loopback, 15.1 s over a
  ~100 Mbit/s LAN (22.7 s compiling); packs 128, 103 and 103 MB (no
  wasm32 target there). Windows x64 (an 8-thread VM, MSVC, over an SSH
  tunnel): first `ax test` 10.6 s (48.4 s), `ax release` 43.2 s
  (112.3 s), `ax build --web` 22.1 s (59.4 s); packs 166, 128, 128 and
  88 MB. A pack doesn't
  shrink an edit's rebuild: the web build's one-line edit stays ~5 s
  either way (and thin or fat LTO alike: its link is not the cost).
  Release builds now pass `--remap-path-prefix` only through ax as
  rustc's wrapper, so their cargo hashes name no machine's paths.
- A warm `ax test`: the UI tests' browser is kept warm between runs (one
  per user, runtime, flags and aio-rs version, on a socket in a folder
  only that user may enter, on Windows a named pipe whose DACL admits
  only that user, checked before use; each test's pages closed
  when it ends; it quits after 5 minutes with no test; `AIO_TEST_WARM=0`
  starts one per test binary). The template's two tests after an edit:
  0.68 s, was 1.65 s (median of 7); on Windows the whole `ax test`
  1.7 s, was 2.1-2.7 s. The browser starts holding none of the test's
  handles (`ax test` reads cargo until the last one closes). The
  template has a cell test too,
  in memory (`ax test <app> the_count`: 0.34 s).
- `ax add <app> page <name> --from src/ui/x.rs`: an existing view module
  (and its folder of submodules) becomes the page: its paths into the
  library name the core crate, its `mod` line becomes `use ::<name> as x;`
  so every path to it stays, the library's dependencies come along, and
  it is tried on a copy (nothing changes unless it builds). `ax lint`'s
  big-crate warning names it.
- `AIORT_ELECTRON_ARGS` takes `--disable-gpu-vsync` and
  `--disable-frame-rate-limit`: a 3D page's frames as fast as the GPU
  draws them, to measure it (the limit is what paces
  `requestAnimationFrame`: vsync off alone kept 61 fps). They were refused
  ([desktop](docs/clients/desktop.md#headless-hosts-vms-and-containers)).
- `aio_shell::page::fullscreen(on)`: the app puts its window in fullscreen
  or back at run time, the window's own (as `Window { fullscreen }` opens
  it), which Escape never leaves: a game keeps Escape for its menu with
  no permission, and a `Window { fullscreen }` app on Windows or Linux
  (no OS key leaves it there) gives the person the way out. The docs said
  F11 left it; nothing did. The page's `requestFullscreen()` keeps Escape
  only with `Window { permissions: &["keyboardLock"] }`, now named in
  `Window::permissions` ([desktop](docs/clients/desktop.md#the-windows-behaviour)).
- `aio::lifecycle::listening()`: whether the process takes a stop the
  graceful way now (`stop_asked()` was called, so a signal no longer ends
  it at once). A service reports itself running once it holds, instead of
  guessing when the app's start has got there.

- A server runs as a system service on every OS: `ax build`'s `cli`
  bundle of a `mode = "server"` app now carries a system supervisor for
  macOS and Windows too, beside the user's: `<bundle>.system.plist`, a
  launchd daemon (at boot, as the role account `_<id>`, its data in
  `/usr/local/var/<id>`), and `<bundle>.system.ps1`, whose `-Install`
  registers a Windows service (at boot, as the virtual account `NT
  SERVICE\<id>`, started again 5 s after a crash; `-Uninstall` removes it).
  The app answers Windows' service control manager by itself, with no code
  of its own: `aio_shell::start` connects to it when it started the
  process, `serve` reports running and stopped, and the SCM's stop (or the
  machine's shutdown) is aio's graceful stop. Before, macOS and Windows had
  only a logon agent or task, which ran while that user was logged in
  ([targets](docs/build/targets.md#as-a-system-service)).
- `aio::config::token_if_any(data)`: the app's key, read only (`None`
  while there is none). `aio::config::token` makes one when it is
  missing, so a command reading another process's key (an admin's) wrote
  a new `sync.token` as itself ([auth](docs/auth/README.md#the-key)).
- `ax lint` `[runtime]` (error): a future tokio makes at once (`sleep`,
  `timeout`, `tokio::spawn`…) as `block_on`'s argument.
  `aio::rt().block_on(tokio::time::timeout(d, f))` builds its timer
  before the runtime is entered and panics ("no reactor running"), on
  whatever rare path runs it; made inside `async { .. }` it works
  ([lint](docs/testing/lint.md#the-rest)).

- `aio::paths::reach_running_apps()`: a test that must call the person's
  running apps (`Peer::find`, `AioPeer::find`) says so, for its test
  world's life. By default the test world now finds only its own apps,
  `AioPeer` too, on every OS.

- `compat::AioLink::stream` and `AioPeer::stream`: a streamed method's
  pieces (aio's `peer().stream()`, `emitChunk`; an aio-rs app's
  `cx.part`), each to `on_part` before its answer, the wait counted from
  the last piece. `AioPeer::call_for` waits as long as you say.

- Keyboard-first pages with no script of the app's: `data-aio-roving` on
  a list, toolbar or radio group makes it one Tab stop that ↑ ↓ Home End
  walk (WAI-ARIA's roving tabindex; `horizontal`: ← →, `click`: picking as
  the focus moves, a segmented choice), coming back to the one it left, or
  to its marked item once that changed; `data-aio-typing` on a field takes the typing done while
  no field has focus (a launcher's search box). The page does both inside
  the key event, before the browser acts on it (`aio::page::ROVE`,
  `TYPING`; 2.5 KB of page script).
- `Chord::tapped()`: a binding that fires as its key is let go, with no
  other key or mouse button pressed meanwhile: `Chord::parse("super")?
  .tapped()` is Super tapped alone. A modifier is a chord's key now
  (`"super"`, `"alt"`, `"ctrl+shift"`), held as it goes down; it never
  matched before. The keys guide says what GNOME, KDE Plasma, Windows and
  macOS take before the window sees it.
- `KeyboardData::presses_control()` (air): Space or Enter pressed a
  focused control (a button, a link, a checkbox or radio, a `summary`, an
  element in such a role), which acts on it itself; `air::Raw::presses`
  carries it from the page.
- `#[name("start")]` on a `#[methods]` fn: the method's name in the log,
  on the wire, to `ax call` and `listens_to`, its fn named otherwise. A
  port keeps an aio method named like one of `Handle`'s (`start`,
  `state`, `travel`…), so aio's journal replays and `am dispatch
  cad.start` works; a renamed fn keeps the name its logged calls have.
- `ax create <dir> --name <package>`: the folder may have any name (one
  starting with a digit, say); the package, its binary and the default id
  are `--name`'s. A folder name that can't be a package's says so.
- `ax components --renders` times each effect run too (`effect`, by the
  component that made it), and splits a dev build's last 20 keydowns:
  `key ArrowDown 310.20 ms: handler 2.10, call notes.step 61.00 (clone
  0.0, apply 21.0, check 18.0, commit 22.0), effects 92.00 (Panel 88.00),
  renders 0.50, flush 1.00`: what runs between a key and its answer,
  where `--renders` showed view bodies and holes only.
- `Heatmap { label }`: what its cells are, their accessible name (it was
  always "Heat map"), said with their size and range.
- `ZoomPan` by keyboard: it takes the focus (a focus ring shows) and the
  arrow keys pan, `+` and `-` zoom about the centre, `0` goes back to
  `initial`. Before, only a pointer could pan it.
- `data-aio-prevent` names the space bar: `Space`. A key is named as
  `KeyboardEvent.key` says it, and Space's is `" "`, which the
  space-separated list can't hold: a global Space binding also pressed the
  focused button, and nothing could stop it.
- `data-aio-prevent` keeps the pointer's defaults too: `pointerdown`,
  `pointermove`, `pointerup`, `wheel`, `contextmenu`, `auxclick`, in the
  page as they happen (a view's `prevent_default()` comes too late in a
  window); and `data-aio-capture` takes the pointer on a press inside
  (`setPointerCapture`). A canvas that drags, zooms on the wheel and has
  its own context menu needs no page script
  ([views](docs/ui/views.md#events)).
- `data-aio-explains` on an `aria-disabled` element whose click says why
  it can't run (a greyed command that stays where it is): the
  accessibility audit (`TestUi::a11y`, a dev build's page, `ax lint`) no
  longer warns that its click still runs. A panel of such commands said it
  once per greyed row in every test binary.
- `TestUi::pointer(t)`: the mouse over an element for what `click` and
  `drag_by` don't say: another button (`MouseButton::Secondary`,
  `Auxiliary`), keys held, a point in px from its box's top left, a
  press, moves and a release apart, the wheel at a point:
  `ui.pointer("sheet").at(40.0, 25.0).button(MouseButton::Auxiliary).down().move_to(90.0, 25.0).up()`.
- `ax test --jobs n`: how many test binaries run at once, and UI pages
  open at once on the machine (default: the CPUs free; `AIO_TEST_JOBS`).
- `Mount::saved()` and `TestUi::restart()`: a UI test quits its app and
  starts it again from the cells' store, as a person closing and opening
  the window (a held `#[coalesce]` run saved at the quit): "still there
  after a restart" and a `#[transient]` field starting afresh are
  testable.
- `ax test --jobs n` (`AIO_TEST_JOBS`): n test binaries side by side,
  each one's output shown whole as it ends, and at most n UI pages open
  at once on the machine. By default the binaries run one after another
  as before (side by side was no faster on a loaded machine).
  `AIO_TEST_TIMEOUT` (seconds, 30) is how long the test browser may take
  to answer one call.
- `aio::compat::js`: numbers as JavaScript writes them, for a port of a
  TS app whose output (an SVG path, a label) must stay byte-identical:
  `to_fixed(x, d)` (`toFixed`: a tie away from zero, `-0` as `0`),
  `round(x)` (`Math.round`: a tie towards +∞, `-0` kept) and `number(x)`
  (`String(x)`: `1e+21`, `NaN`, `Infinity`). Checked against node on
  200 000 random numbers.
- `aio::ui::save_file(name, mime, &bytes)`: bytes saved as a page saves a
  download: in a window the system's Save dialog asks where (a phone's
  too), in a browser a download; and `aio::ui::data_url(mime, &bytes)`, a
  picked picture as an `img`'s `src`. An app no longer writes the script
  and its own base64. Picking a file stays a file input, opened by its
  label ([forms](docs/ui/forms.md#inputs)).
- `[build.islands.<name>]` in `aio.toml`: a step that makes a file the
  app builds in (an island's script bundle: `run`, `out`, `watch`). `ax
  dev`, `ax build` and `ax test` run it first while `out` is missing or
  older than a file it watches, and `ax dev` watches those files: a bundle
  built by hand, committed and forgotten after an edit no longer ships
  stale. A step that leaves `out` unwritten fails the build
  ([aio.toml](docs/reference/aio-toml.md#buildislands)).
- A page script sends bytes to its view: `aio.sendBytes(u8)` (an
  `ArrayBuffer` or a typed array, as they are), taken by
  `Eval::recv_bytes()` (`air::Eval::recv_sent`, `air::Sent`). Audio or a file
  no longer goes as base64 in JSON: 1 MB reaches the view in about 2 ms
  in a desktop window, against 7.5 ms (measured, 20 MB in 1 MB parts).
- `Window { permissions }` takes `"camera"` and `"microphone"` apart
  (`"media"` is still both): a voice app's page gets the microphone and
  not the camera. On the desktop and on Android; a refusal names the one
  missing ([desktop](docs/clients/desktop.md)).
- `[build.android] microphone = true`: the APK declares the microphone
  (`RECORD_AUDIO`, `MODIFY_AUDIO_SETTINGS`) and the page may record
  (`getUserMedia({ audio: true })`, with the video or alone); Android
  granted the camera only.
- `Window { always_on_top, fullscreen, unthrottled }`: Electron's
  `alwaysOnTop`, fullscreen at launch, and `backgroundThrottling: false`
  (a window hidden to the tray keeps its page's timers and frames at
  pace, and the page `visible`) ([desktop](docs/clients/desktop.md#the-windows-behaviour)).
- `aio_shell::desktop::global_shortcut(keys, run)`: Electron's OS-wide
  shortcut, run in the app's views wherever the focus is; refused keys
  are an error, and on Wayland it goes through the desktop's
  GlobalShortcuts portal ([desktop](docs/clients/desktop.md#global-shortcuts)).
- A fake microphone and camera for an agent's run: the builds of `ax dev`
  and `ax start` take Chromium's `--use-fake-device-for-media-stream` and
  `--use-file-for-fake-audio-capture=<wav>` (and the video one) in
  `AIORT_ELECTRON_ARGS`, so a voice feature is driven with a recorded
  utterance and `ax eval`; a release refuses them, and
  `--use-fake-ui-for-media-stream` (a grant past the window's
  permissions) is refused everywhere
  ([desktop](docs/clients/desktop.md#inspecting-a-running-window)).

- An island's script is named in the page by where its `Island` was made
  (`//# sourceURL=aio-island/src/chart.rs-L12.js`), and its lines are the
  bundle's own: a stack, a CPU profile, DevTools and `ax logs` (`src=`)
  name the island and the bundle's line, where they said a revoked
  `blob:` URL two lines off ([islands](docs/ui/islands.md#the-script)).

- A dev build says any frame the page held past `[vitals] render`'s
  warning tier, whatever held it (an island's own frame loop, which the
  render probe never timed), with the script that held it most, from the
  browser's `long-animation-frame` timing: `[vitals] frame: the page held
  a frame 480 ms, most by drawMinimap (aio-island/src/game.rs-L12.js at
  char 91204, 455 ms)`, at most every 10 s with how many more came. A
  release watches nothing ([vitals](docs/debugging/production.md#vitals)).

- An upgrade rewrites the app's code (aio's D10: every breaking change
  ships its rewrite where it is mechanical). `ax pin <app> <version>`,
  after it moves, rewrites what each release it crosses changed: a moved
  item's paths and `use`s (`aio::patch::js_number` is
  `aio::compat::js::number`), a renamed prop (`Chart { title }` is
  `label`, which still compiled as the HTML attribute), a call whose value
  changed (`toast_view(..);`), `theme_css(..) + aio::kit::theme::LOOK` to
  keep the look. Only what resolves to the item, in macros too; a second
  run changes nothing; above each use it can't rewrite surely it writes a
  `// TODO(aio-rs 0.6.0): …` line naming the release's migration page. A
  removed item a rewrite moves no longer refuses the move. `ax lint <app>
  --from [version] --fix` does the same for an app moved by hand (`--from`
  alone: the app's pin, as aio's `am migrate`), and `--dry` prints the
  diff, writing nothing ([0.5 → 0.6](docs/migration/0.5-to-0.6.md),
  [ax pin](docs/clients/ax.md#ax-pin)). The paths renamed before 0.1
  (`ax lint --fix`) are rows of the same table: a string or a longer name
  is no longer matched, and `use aio::testing::Call;` becomes `use
  aio::testing::RandomCall as Call;`, so the code below it still builds.

- `ax cpu <app> [secs]`: the window's JavaScript sampled for `secs`
  seconds (5 by default) by the DevTools protocol's `Profiler`, saved as a
  `.cpuprofile` DevTools opens (`--out`), and said as the 20 functions
  with the most self time, each with its script and line (an island's
  `aio-island/…` name) ([ax](docs/clients/ax.md#ax-cpu)). `ax profile`
  stays the app's client profile (aio's `am profile`, `--out`, `--link`),
  which a sampler under the same name had made unreachable.
- `aio::fetch(&url)`: a GET's text, aio's `await (await fetch(url)).text()`,
  held to `[capabilities] network` as aio's own requests, 30 s at most, off
  the async threads: one line in an async method, `let body: String =
  aio::fetch(&url).await?;`, where an app added a version-matched `ureq`,
  built an agent and ran it in `spawn_blocking`. `aio::ureq` is that client
  for any other request ([effects](docs/state/effects.md#async-methods)).

- `#[mode(parallel)]` (`Mode::Parallel`): overlapping calls of an async
  method run their awaits side by side, each step still atomic and
  logged; `cx.abort`, the call ceiling, `#[long]`, pending counts and
  replay work as for the other modes. It is aio's default for an async
  method without `concurrency`; aio-rs's default stays `queue`, so a port
  of a method many callers wait on at once (a broker's) says
  `#[mode(parallel)]`. The migration guides said aio's default was
  `queue`.

- aio apps call an aio-rs app with aio's own `peer()`, unchanged (feature
  `compat`): until now an aio caller reached the app's lock record and
  socket, then timed out, as the socket answered only `am`. The socket
  now serves aio's protocol 3 to a `peer()` caller (state, `subscribe`,
  calls, async methods acked at their end), so a desktop app
  (`standalone`, no port) is reachable; a served app files its plain TCP
  port in its record, where aio's `peer()` goes instead. The caller is
  proven as aio proves it (`x-aio-peer` on `/ws`, the identity hello on
  the socket: its lock record, pid and `control.key`), and
  `Http::resolve_peer` makes its `Caller`; a proof that doesn't verify
  is refused, never taken as anonymous. `stream()` gets each `cx.part` as
  a chunk before the answer, `describe()` what this caller may call, and
  `Http::peer_types(ts)` is aio's `peerTypes` (`am peer <app>
  --types=<file>`). `on_link` hears these links with the resolved user (a
  socket link with `door_links(true)`, aio's `localConnectHooks`).

- A call by name may leave trailing arguments out, as aio's callers do
  (`p.call("broker", "models")` for `models(task?)`): each missing
  `Option` is `None`; a missing value refuses saying how many the method
  takes; extra ones are dropped, said, as aio drops them.

- `cx.parts()`: an `aio::Parts` the work an async method awaits streams
  pieces with, each at once (aio's `emitChunk` from anywhere in the
  call), with `cx.part`'s rules; `false` once the call has answered.
  Pieces are never logged.

### Changed

- **Breaking:** `aio::web::storage::{Doc, Queued, Due}` no longer
  implement serde's `Serialize`/`Deserialize`: `Doc::parse` and
  `Doc::text` read and write the same JSON.
- **Breaking:** `client!`'s reader (`todo()`) gives the state with the
  views' door (`aio::ui::Current`), not an `Arc`: it derefs to the state's
  `Arc`, and a method of the cell called on it is a call through `Ui`, as
  aio's `cell.add(x)`: `todo().add(x)` gives the method's `Result` (it was
  E0596, "cannot borrow data in an `Arc` as mutable"). Fix: `let s:
  Arc<Todo> = todo();` becomes `let s = Arc::clone(&todo());` (or `let s =
  todo();` where no `Arc` is asked for), and so does an argument of type
  `Arc<Todo>`; `todo().clone()` is the handle now. `&todo()` still passes
  as `&Arc<Todo>` and as `&Todo`, and a `#[derived]` value stays cached.
- **Breaking:** `aio::paths::FLAGS` is `[&str; 22]`: aio's updater's
  `--__aio-relaunch-after=` is a launch flag a port takes (an app's own
  parser never sees it). `&aio::paths::FLAGS[..]` fits either.
- **Breaking:** `aio::page::KEYS` is gone: the page script that copied a
  key pressed on `<body>` to the app root (air routes it now, above).
- **Breaking:** `compat::AioPeer::call` waits up to `CALL_TIMEOUT` for its
  answer, as `AioLink::call` and a native `Peer::call` do; it waited
  forever. `call_for(.., None)` waits as long as the aio app takes (a
  queued request).
- **Breaking:** six helpers the kit's controls use inside are private:
  `aio::kit::tab_step`, `progress_pct`, `conn_note`, `initials`,
  `avatar_hue` and `page_window`. They were public by accident, named in
  no docs, and bound the controls' insides.
- **Breaking:** air's node ids are 64-bit: `Mounted.nodes` is
  `Option<(u64, u64)>` and `Raw.ids` a `Vec<u64>`. The `u32` counter,
  never reused, wrapped after 2^32 ids (some six days of a dashboard
  replacing 8000 nodes a second) and its edits landed on other nodes. Ids
  go to the page as LEB128: edit frames are a quarter smaller (1000 rows
  made: 49.9 kB to 37.7 kB), air's `dom_speed` unchanged, the web build
  0.8 kB bigger.
- **Breaking:** `Chart`'s accessible name is `label`, as every other
  component's is (`title` is a visible one elsewhere): write
  `Chart { label: "Load", .. }` for `Chart { title: "Load", .. }`.
- **Breaking:** `toast_view` gives the `Toast`, as `toast_handle` does, so
  a markup toast can be dismissed early too. A handler or match arm that
  ended in `toast_view(..)` ends in `toast_view(..);` now.
- **Breaking:** `video::plan` returns a `Result`: a frame name with a line
  break is refused with a clear error. ffmpeg's concat list is read a line
  at a time and has no escape for one (ffmpeg 6.1: "unknown keyword" for
  the raw, quoted and backslashed forms), so the encode failed with
  ffmpeg's own message about a list line.
- **Breaking:** air's script ids are 64-bit as well:
  `TestPage.scripts` is a `Vec<(u64, String)>` and `TestPage::answer`
  takes a `u64`. Past 2^32 scripts the `u32` counter wrapped to 0, the id
  of a script that keeps no reply. They go to the page as LEB128 and come
  back as an `f64`, as node ids do; the web build is 155 bytes smaller.
- **Breaking:** public types grew. `aio_shell::guest::PERMISSIONS` is a
  `[&str; 15]` (`"camera"` and `"microphone"` added): code that names its
  length writes `&[&str]`. A struct literal naming every field of
  `aio_shell::Window` (`always_on_top`, `fullscreen`, `unthrottled`),
  `aio::config::Build` (`islands`), `aio::config::AndroidBuild`
  (`microphone`) or `air::Raw` (`presses`) adds them, or ends with
  `..Default::default()` so a field added later breaks nothing.
- **Breaking: `aio::kit::theme_css` styles only the kit's classes**: the
  tokens and the kit's controls, as aio's `<UiStyles/>`. The look of plain
  elements (a centred `button`, a boxed `kbd`, headings, tables) and the
  layout classes are `aio::kit::theme::LOOK`, which a page takes after it:
  a port that brings its own CSS looks as it did, with the kit's components
  styled. The `ax create` templates pass both; an app made from one adds
  `aio::kit::theme::LOOK` to its `use_css!` to keep its look. `UiStyles`
  and `aio::kit::CSS` are the kit's alone too.
- **Breaking:** a `TestUi` test fails on an exception its page didn't
  catch, as on a refusal nobody took: `page threw: Uncaught
  ReferenceError: s is not defined (aio-island/src/game.rs-L12.js:2) ×3`
  (where it was thrown, a repeat counted); `ui.failures()` takes them. A
  test that mounts an island and lets it run catches a typo in its
  JavaScript, which no compiler sees
  ([islands](docs/ui/islands.md#checking-the-script)).
- A newcomer's mistakes in views and cells name their fix: a cell's field
  of a type without `#[aio::data]` says so before serde's errors do (whose
  hint, a `serde` derive, would need a dependency the app hasn't); a
  component's fn without `#[component]`, a cell's impl without
  `#[aio::methods]` and a handler that drops a `Result` each say what to
  write. `ax dev`, `ax test` (it said nothing past cargo's words) and `ax
  lint` add aio's fix after a borrow in a hole (E0597, E0716), a cell's
  method called without `act!`, state assigned in place, a part or signal
  used as its value, and a method a `Handle` can't see. A test builds
  each mistake and checks what it is told.
- A handler may return what `act!` gives: `onclick: move |_| act!(add(1))`
  (was `_ = act!(add(1))`, which still builds); the templates and the
  guide write it so.

- `ax call <app> todo.add milk` (aio's `todo.add()`, `am dispatch
  todo:add`) is `ax call <app> todo add milk`; it read `todo.add` as the
  cell and looked for the app in the folder ("no app here (no Cargo
  workspace)"). A verb missing its app outside an app's folder now asks
  which one, with its form (`call: which app? … ax call <app> <cell>
  <method> …`).
- The templates' aio-rs features include `outbound` (`aio::fetch`): their
  launcher's aio-rs-shell turned it on already, so the release binary is
  byte for byte the same size (the window template, stripped: 5 096 664
  bytes with and without, 3 builds each), but the library's own set now
  is the one `ax setup` and `ax create` build ahead, and an app's first
  HTTP call rebuilds nothing (it re-checked aio-rs, ~13 s). aio-rs's
  HTTPS client is native-only, so `outbound` adds nothing to a web build
  (its dependency graph for wasm32 unchanged; it took ureq, rustls and
  ring there).
- `ax create` builds the new app ahead in the background for an agent
  too (it did at a terminal only), and `ax dev --warm` (what `ax setup`
  and `ax create` run) also builds what a plain `cargo check` needs, so an
  agent's first check, run and test take the app alone. Scripts that time
  a cold build pass `--no-warm` (dx-metrics, mutants, update-proof,
  android-gate). An agent's notes app on a fresh home after `ax setup`
  (2 build jobs, 40 s of writing it): state checked 56 s after `ax
  create`, tests green 59 s (16 s and 19 s after the writing; aio: 18 s
  and 42 s) ([setup](docs/basics/setup.md)).
- A `cli` template app's `AGENTS.md` runs one command and reads its store
  (`cargo run … -- add milk`, `ax state`, `ax events --diff`), and `ax
  create --json` says so: its loop said `ax start` and `ax call`, which a
  tool that runs once and ends doesn't take.
- `ax agent` and an app's `AGENTS.md` run the app for an agent with `ax
  dev <app> --detach` (in the background, every method callable), as aio's
  brief runs `am start`: their loop said `ax start`, whose door refuses the
  template's methods to `ax call`, and `ax dev`, which holds an agent's
  shell. `ax create --json`'s next steps and `ax call`'s refusal say it too.
  The brief's NEW section starts at `ax create` and names every template;
  its verbs are one whole clause each (a row stopped mid-sentence); SHIP
  says `ax build --ship` and `ax release --aio-key`, SYNC the offline
  queue, CELL the HTTP call ([agents](docs/agents.md)).
- `ax trigger` answers with what the window shows after it, as `ax
  surface` says it (aio's `am trigger` answers with the fresh surface): an
  agent acts and sees in one call ([ax](docs/clients/ax.md#ax-trigger)).

- A prebuilt download is no longer given up after 5 minutes: it takes
  what time it takes while bytes come (its progress in the log every
  10%, a cut connection asked again from where it stopped) and is given
  up after 90 s with none. A fetch cut short by ending ax is tried again
  on the next build.
- A synced copy keeps up to 5000 calls waiting for the server
  (`PENDING_MAX`, was 500, as aio's; the JS client's too), and a long
  queue no longer slows each call: a call made offline is shown from what
  was shown, not by replaying every waiting call, a save shares the
  queue's calls instead of copying them, and on a new link each answer
  replays one call, not the queue (2000 waiting, a note added: 47.7 ms →
  0.44 ms; a counter: 0.43 → 0.01 ms; 10 000 waiting: 0.63 ms). A waiting
  call holds about 0.5 KB of memory and 100-200 bytes on disk (a page's
  storage: about 170 characters). `ConnectionStatus` says how many
  changes wait once past 80% of it, and when it is full, that new ones
  are refused.

- A page keeps each waiting call under a `localStorage` key of its own
  beside its copy's document (`<key>#<call id>`), as aio's IndexedDB
  keeps one record per op: queueing or answering one writes that key
  alone, however many wait (a call queued in a headless Chrome, 10 / 1000
  / 5000 waiting: 0.21 / 0.04 / 0.15 ms, was 0.78 ms at 1000 and 7.9 ms
  at 5000), where each wrote the whole queue. Twin tabs hear each
  other's calls one key at a time. An older build's document, its calls
  inside, has them moved out on first read (an older build reading the
  new one sees no calls waiting).

- The browser tests (`aio::testing::TestBrowser`: the web build, islands,
  the JS client) run in Chrome's headless shell 158.0.8127.88 (Chrome for
  Testing), which `ax setup` fetches and checks against its pinned
  SHA-256: the same browser on every machine and in CI. An installed
  browser was used before, and a Mac with only Brave failed them: Brave
  157 headless never answers on its DevTools port. `$CHROMIUM_BIN` still
  wins; where no shell is built (Arm Linux and Windows), an installed
  Chrome, Chromium or Edge is used, as before.
- A web build is about 30% smaller where it doesn't use what it left
  out: the template app's first visit (the page, its scripts, the glue
  and the wasm, gzip -9) is 121.1 KB, from 174.4 KB, under aio's own
  template (127.1 KB). A page links the sync client only when it opens
  a synced copy; a page cell's effects, schedules and async answers only
  when one of its methods can ask for them (takes `cx`, is async,
  `#[ttl]` or scheduled); `aio::theme!()` makes its colour tokens as the
  app builds, not in every page at start; a page's stored documents are
  read and written over `serde_json::Value`, not by a serde parser per
  field type; a client's live views are woken by a flag, not a tokio
  channel; the page's scripts, the glue and air's interpreter lose their
  comments and needless spaces (`aio::shrink::js` reads strings,
  templates and regular expressions; lines stay lines), no longer only
  indentation and comment lines. `scripts/dx-metrics` gates the first visit (`web_visit_gz`)
  at 124,000 B on any machine, under aio's 127,093 B.
- `ax create --aio <dir>` (and `ax pin <app> <dir>`) take a relative
  `dir` that names no checkout from the current folder from the app's
  folder (`--aio ../aio-rs` meant beside the app), and `ax create` prints
  the checkout it found: the `Cargo.toml` path, named from the app, has
  another count of `../` than the one typed.
- A form checks its values once per change, not once per hole that shows
  an error, and a `Schema::json` reads again only the fields that changed:
  a keystroke in a 40-field form of email patterns, every error shown,
  took 850 µs and takes 20 µs (release, best of 3).
- A form's email check (`Rule::email`, `format: "email"` with no
  `pattern`) is Valibot's: dot-separated words `@` a host whose last
  label is two letters or more. `a@b.c`, `.a@x.io` and `a..b@x.io`
  passed. A `uri` with `//` needs a host (`http://` passed); a
  `date-time` needs its seconds, a `time` may leave them out (Valibot's
  `isoTime()`).
- aio-rs's `server` feature is nothing in a browser build (wasm32): an
  app's library, which the page is built from too, takes it for its
  native build alone; its web build is the same without it.
- An app's Android signing key that aio-rs makes is RSA 4096, the only
  kind Google Play signs with as an app signing key, so the app's
  installs can later take its updates from Play; it was EC P-256. A key
  made before is kept (the installs need it), and each release build
  says what it costs, with the fix while the app has no users yet
  ([signing](docs/build/targets.md#identity-and-signing)).
- `ax build` builds the release in thin LTO when the app's profile says
  fat (the template's): a one-line change rebuilds in ~13 s, not ~30 s
  (aio: 15 s), the binary ~14% bigger (still ~6x smaller than aio's).
  What ships stays the smallest: `ax release`, `ax build --sizes` and the
  new `ax build --ship` build the profile as written (fat LTO), and `ax
  release --no-build` takes only a `--ship` build from `dist/`
  (`dist/<id>.manifest.json` says which: `"release": "try" | "ship" |
  "quick"`). A Mac building over ssh builds as asked. `scripts/dx-metrics`
  measures `--ship`, what ships. `ax build --web` builds the profile as
  written: its site is what ships, every visitor's download, and thin LTO
  made the template's first visit 121.8 → 144.9 KB gzipped to rebuild its
  wasm ~1.7 s sooner (3.4 s, not 5.1 s, after a one-line edit).
- The prebuilt installers (`install.sh`, `install.ps1`) install Rust when
  there is none (rustup, as https://rustup.rs does: into the home, no sudo
  or administrator), where they stopped with "install Rust first": one
  line sets a machine up, as aio's installs Deno. The C toolchain stays
  the system's: `ax setup` names its install line.
- `ax dev <app> --warm` (what `ax setup` and `ax create` run, and a
  session that ends behind) builds what `ax test` runs too: aio-rs with
  its test kit is another build of it, so a new app's first `ax test`
  compiled aio-rs and its dependencies (35 s on 3 cores). Now it compiles
  the app alone: 6.0 s for the template on 3 cores of a loaded machine,
  under aio's 7.7 s.
- `ax test` runs a library's doc tests only when its source may hold one
  (a code fence or a `doc = …` attribute): rustdoc's pass over a crate
  with none took 0.11 s of each warm run of the template's tests.
- An `ax build` that takes 15 s or more (the template's fat-LTO release
  after a one-line edit: 30 s) names `ax build --quick`, a release to try
  in ~2 s after an edit; `ax agent` says it too. The release profile
  stays fat LTO, measured against thin LTO: thin is 14-24 % bigger and
  still 13-18 s after an edit, so neither ships nor tries better
  ([release build time](docs/build/README.md#release-build-time)).
- ax's build folder has a cap by default (20 GB; `ax setup --build-cap
  <size|off>` sets another or none): it grew without end, to tens of GB.
  Once a day, before an `ax dev`, `start`, `test`, `build` or `release`,
  the least recently used profiles past it go (never one used today or
  one a cargo builds in), and in every profile so do incremental caches
  unused 14 days (rustc starts one per new hash of a crate and never
  removes the old: most of a busy folder); each said. A disk under 10 %
  free is said with the folder's size, and `ax doctor` says its size, its
  disk, and a missing Rust, rustup, cargo or C toolchain. `ax prune`
  offers those caches too. `ax test` and `ax release` check the disk's
  room before building, as `ax build` does.
- `ax lint`: a crate of more than 15 000 lines of Rust is a warning (was
  a hint), at its `[package]` line, saying how to split it: `ax add <app>
  page <name>`, then a view module's code moved into the page. `# aio-ok(perf):
  <why>` above `[package]` keeps one crate on purpose.
- `aio::patch::js_number` is `aio::compat::js::number`. The old path
  still builds through 0.6, deprecated (its warning names the new one;
  `ax pin` and `ax lint --from 0.5.0 --fix` rewrite it), and goes in 0.7.0.
- Every line the runtime writes to the log carries a level: `INFO` for
  routine ones (the start and boot report, `window ready`, a stop, an
  update's steps, the DevTools port), `WARN` for a part that degraded or
  failed while the app went on (a sync link, a timed backup, a refused
  sign-in, an update that failed), `ERROR` for lost work or data and a
  failed start (a held run not saved, a store refusing writes, a panic, a
  page that did not load). `ax logs --level warn` starts at the first
  warning, and the runtime's warnings and errors now reach
  `warning.log`, `error.log`, the closing count and `ax errors`, which
  counted only the app's own. A tool that matched a line by its start
  (`[aio] boot`) skips the level word first
  ([debugging](docs/debugging/README.md#3-logs)).
- A dev build's problems badge shrinks to a dot 5 s after the last new
  problem (its count on hover, a click opens the list; a repeat keeps it
  small, a new problem shows it whole): it sat on a fullscreen game's HUD
  corner and in every screenshot. `AIORT_DEV_OVERLAY=off` leaves it out
  of a window's run ([errors](docs/debugging/errors.md#in-the-window)).
- `ax agent`: the CELL section lists every name a method can't have (a
  handle's own: `start`, `pause`, `state`…) and the way to keep one
  (`#[name("start")] pub fn start_game`); the TEST section shows a cell
  test's typed calls (`t.cell::<C>()`, `h.add(..)`), a doctest, not the
  by-name ones; DEBUG, and the loop of a new app's `AGENTS.md`, run
  `ax wait <app> --idle` after `ax start` before driving the window (an
  island mounts after the page's load, which `ax start` waits for).
- `ax agent`'s DEBUG shows `ax trigger`'s paths (`text=…`, `"css=#map
  canvas"`) and `ax trigger <app> window press F1`, and says events an
  `ax eval` dispatches are untrusted (a game ignores them), so an agent
  drives a game with real input instead.
- `aio::peer` is in every native build: an app that only calls other apps
  on this machine (`Peer::find`, `call`, `describe`, `blobs`) no longer
  needs feature `server` (axum, hyper, tungstenite: 39 crates; a fresh
  debug build of aio-rs 61 s → 44 s, 730 → 540 MB). `Peer::cell`, a
  typed copy, still needs it. `aio::sync::{Live, Link, CALL_TIMEOUT}` are
  the same items.
- `Tabs` and `NavList` move the focus in the page, inside the key event
  (`data-aio-roving`): an arrow no longer waits for a round trip to the
  app before the focus moves, so keys pressed fast never start from the
  old item. Keys, focus, selection and right to left work as before.
- One typed page script: an element's `e.data().eval(js)` hands values as
  serde types (`.recv::<T>()`, `.recv_bytes()`, `.send(v)`, `.join::<T>()`),
  as `eval(js)` does; it gave JSON text. Both are `Eval` now, typed by `EvalExt`.
  **Breaking:** only for code that calls them without the prelude's glob
  (`use aio::ui::prelude::*`): it takes `aio::ui::EvalExt` in its `use`.
- A new app's plain `cargo build` / `cargo test` builds in ax's shared
  build folder, not a `./target` of its own (GBs built twice): its
  `.cargo/config.toml` includes `.cargo/local.toml`, which ax writes on
  each machine with that folder (git ignores it). An app made before:
  `ax lint`'s hint on a stray `target/` names the line to add.
- `ax shot --json` names the file it wrote by its absolute path (the
  default `<id>-<time>.png` included), and so does a `--video`'s.
- `ax call` refused by `ax start`'s build (a method that isn't
  `#[client]`) says how to get in: `ax dev <app>` or `ax restart <app>
  --cdp`, whose door calls any method. A new app's `AGENTS.md` loop and
  `ax agent` say which methods `ax call` reaches under each.
- `ax trigger <app> <path> scroll` with no position scrolls the element
  into view (as little as needed). An action missing what it takes says
  what that is: `press needs a key: … press <key>`, `scroll down: a
  position, top[,left] in pixels`, not "needs a text".
- Every verb reads `<app>` the same way: the app's binary (or a `[build]`
  target's label), its `[app] id`, its folder's name or a path to its
  folder, from its workspace or the folder above it. Before, a verb found
  the app by its binary alone and took any other word as an id: `ax shot
  <id>` worked where `ax test <id>` failed, a verb above the app's folder
  reached another home and its sockets, and `ax timeline <id>` or `ax heap
  <id>` read `state.db`, not the app's `[data] store`. Above its folder a
  verb runs in it, as after `cd`, the files its command line names kept
  where they were typed. A word that names no app here stays an installed
  app's id; when the verb fails, it says what it tried and what is here.
  `ax lint <app>` takes an app as well as a folder.
- A nested display's window (`ax start`, `ax dev` with no terminal, so
  `ax shot` too) draws WebGL on the machine's GPU (ANGLE's Vulkan) where
  the Vulkan loader finds one that is no CPU's, else on SwiftShader as
  before: a 3D app's speed and look are checked as people see them (its
  boot said `gpu hardware`, its page drew in software). It costs the
  window ~70 MB more (the GPU driver), so what measures the app (`ax
  build --smoke`, its boot and memory lines) stays on SwiftShader, as a
  `TestUi` window does (the same pixels on every machine). An `ax shot
  --check` base made there before may differ in its WebGL pixels.
  `AIORT_GPU=software` or `hardware` decides by hand everywhere.
- The boot report's `gpu` row says how a nested display draws WebGL
  (`hardware, WebGL on ANGLE's swiftshader (software)`), where it said
  `hardware (default)` while the page drew in software.
- `[perf]` says a method whose commit, which its caller waits for, is
  over a frame (16 ms) more than 10 times a second (a cursor step on a
  key held down), naming `#[coalesce]`; the budget still leaves the
  commit out.
- A disk store thins its old snapshots, off the calls, at most hourly
  while it is written: all of the last day stay, then one per hour for
  the week before, then one per day. Every event still travels back
  exactly (the log keeps them all); a step to an old event replays up to
  a day of its cell's events. A busy cell (10 000 calls a day, 20 KB of
  state) over 90 days keeps 269 snapshots (5.6 MB) instead of 3 512
  (73 MB): its file is 270 MB instead of 338, and so is its good copy.
  A fold past a week stops at the kept snapshot before `keep` instead of
  replaying up to a day's events on a call.
- Sync costs less per change for a big state: a patch of a view over
  64 KB carries the view's digest (`digest`, `jsdigest`) at most once a
  second instead of on every patch; hashing a 50 000-item view took 3 ms
  of the server's 6.5 ms and as much of the copy's. A copy that drifted
  is still resynced by the next digest. Wire-compatible: every client
  already took a patch without one.
- A served cell that no `visible` screens is viewed once per change for
  all its links, not once per link: ten links on a 50 000-item cell took
  24 ms of the server's time per change, now 8 ms.
- A synced copy (`Remote`) takes a patch with one copy of its view less,
  and shows the server's state as it is, without copying it, when none of
  its calls waits. With the changes above, a change reaching five copies
  of a 50 000-item cell (one process, loopback) takes 24 ms instead of
  52 ms; of a 5 000-item one, 2.5 ms instead of 7.
- air keeps a signal's one reader and a hole's one read in place, with no
  list allocated for them: a 1000-row table is made 5% faster (2 fewer
  allocations a row) and replaced 9% faster.
- The JS client keeps a cell's copy in `storage` once per `KEEP_MS`
  (500 ms) for new states, and at once for a call made or answered and
  as the page hides or goes: a patch of a 5000-row cell cost 0.5 ms of
  the page's CPU (a whole copy stringified and written each time), now
  0.02 ms, and twin tabs re-read it as seldom. No waiting call is lost to
  a tab closed or killed.
- A boot checks the store's file (`quick_check`) once, not once per persist
  cell: 8 cells on a 97 MB store boot in 90 ms instead of 629.
- `ax backup` and timed backups write the backup with no journal and no
  sync per file (it is flushed once, then renamed): 1000 files in 33 ms
  instead of 17 s. A whole restore flushes each folder once: 5.3 s
  instead of 7.9 s for 1000 files.
- The server sends without Nagle's delay (`TCP_NODELAY`): a call's answer
  and its patch no longer wait for the client's delayed ACK. Over
  loopback a call's round trip went from 41 ms to 30 µs, and a copy's
  stream of calls from about 250 to about 25 000 a second.
- A keyed list's change keys its rows without cloning a key, and a row
  still in its place without a hash lookup: a swap, a removal or an update
  of some rows takes about a third less of air's work (`air`'s
  `dom_speed` example).
- A `Table` cell of a start-aligned column with no set width carries no
  inline style (`text-align:start` came on every cell): a 1000-row,
  3-column table sends 16% fewer bytes to the page (427 kB to 360 kB).
- The desktop window's runtime runs on two worker threads instead of one
  per core: 30 fewer threads and 0.5 MB less memory in the app's process
  on a 32-core machine; boot time unchanged.
- `ax dev` with nothing changed since the last build runs it without a
  cargo run first.
- `ax upgrade` runs a release's files from a new folder only its user can
  write; it used a predictable name in the shared temp folder, where
  another user could swap the install script between its check and its run.
- An app bundle's `install.sh` and `uninstall.sh` say `[app] name` as
  written: `$`, backticks or `$(…)` in it no longer run, or stop the
  install halfway.
- An app's Android signing key is made with keytool reading its password
  from the key's file, never its command line.
- A release web build whose wasm holds the build machine's home path is
  refused, as the desktop binary already was.
- ax reads, scales and writes PNGs itself (an app's icon and splash, `ax
  shot`'s screenshots): the `image` crate is gone, 10 crates fewer in ax's
  build.
- `ax smoke` and `ax build --smoke` end as soon as nothing of the app runs
  after its stop, up to 3 s sooner each.
- A panic in a view's code (its body, a hole, a handler or `onmounted`,
  an effect, a task, a cleanup) is caught as a view's error is: the
  nearest `ErrorBoundary` shows its fallback with the panic's message,
  and the window goes on (it ended the window before). With no boundary
  above, the window logs it; `TestUi` still fails the test. A build that
  aborts on a panic (`panic = "abort"`, and a wasm32 build always) still
  ends there. A boundary shows its first error, not what ending its views
  throws after it.
- An island's new props reach its running script as a message (its
  `update` gets them parsed from the wire), no longer as a fresh `blob:`
  script per change: an island fed live by a cell (a ticker, a cursor, a
  game's state) no longer compiles a script for each update. 1000 updates
  of a 64-number prop, in the page: 1001 scripts → 1, task time 744 → 261
  ms, script time 74 → 2.5 ms, heap churn 5.3 → 2.2 MB.
- The app's log folds a page line said again and again (an island that
  throws every frame): said once, then `(×n more)` at most every 5 s,
  where it took a line each time.
- A web build's page preloads the app's module and its wasm from its
  head: the wasm's download starts with the page scripts', not three
  round trips later. The template's first visit to its first paint, at
  150 ms and 1.6 Mbit/s: 1.63 → 1.22 s.

- A `#[redact]` call's event keeps the change it made to the saved state
  (`{"$redacted": {"$patch": <ops>}}`), not the whole state: a field set
  in a 40 KB cell logs ~80 bytes instead of 40 KB. Replay puts it on the
  state before it, exactly; logs written before (the whole state) still
  replay. `ax replay` and `ax record` no longer call a redacted event
  again with its stand-in arguments.

- A POST with `Authorization: Bearer <key>` may send any body (raw
  bytes to an app's `POST /upload`, as aio's routes take): no page can
  set that header cross-site without a CORS preflight. A cookie or no
  credential still needs `application/json` (415 otherwise).

### Fixed

- `aio::secrets` on macOS with no screen to ask on (an SSH session, a
  launchd daemon) no longer waits forever for a Keychain dialog no one
  sees: with no keychain in the home (macOS hung there even when told to
  fail rather than ask) or a locked one, it says `Unsupported` ("unlock
  it, or ask the user each time") at once. Such a process tells the
  Keychain to ask nothing; an app in a logged-in session asks as before.

- `aio::testing::TestBrowser` refuses a browser that opens its DevTools
  port but never answers on it (Brave 157 headless on macOS), saying to
  run `ax setup` for the pinned headless shell or set `CHROMIUM_BIN`,
  instead of handing back one whose first call hangs.

- A window or browser tab that closed while its views were sending it a
  frame (a dev build's page audit asks the page each second) ended with
  "the page is gone", said as `ERROR [aio-shell] window` on Android and
  as a warning for a tab. A page that goes is the end, however it is
  noticed.
- `ax setup`'s and `ax create`'s builds ahead were made with the Rust of
  the folder ax ran in (rustup's default) into that toolchain's build
  folder, not with the app's pinned one into the folder its `cargo
  check`, `ax dev` and `ax test` use: ax pinned `RUSTUP_TOOLCHAIN` for its
  children, and the `ax dev --warm` it started in the app took that pin as
  the person's. An agent's first notes app rebuilt aio-rs three times:
  create to tests green 155 s, now 59 s. A pin an ax set is marked as its
  own, and a child ax picks its folder's.
- A `cli` template app saved no snapshot as it ended: `ax state` of the
  stopped tool said "no snapshot of `notes` yet", and each run replayed
  the whole log. Its launcher ends with `aio::shutdown`.
- `ax help create` named five of the seven templates: `relay` and
  `server-app` too now, and a test holds it (and `ax agent new`) to the
  template list.
- The migration guide, as a port of aio's examples met it: `am add
  cell` / `add server` are `ax add` (it said "by hand"); aio's
  `persist: "none"` is `#[cell(persist = false)]`; an aio method with no
  `access` is open to every client, so its port is `#[client]`;
  `openExternal`'s `aio_shell::os` needs `aio-shell` in the library;
  `Peer::cell` needs a feature (`peer`, below); `cancelOn`, `$signal`, `long`
  and the `$commit()` spinner have their async-method forms (no
  `transaction` needed). Command-line apps gained aio's
  `cli-tool` shape: one binary that is the server (`serve`) and the
  commands that find it on the machine (`Peer::find`, no port or key).

- A method named like one of `Handle`'s (`done`, `start`, `state`…) is
  the build's one error: `#[methods]` still makes the cell, so the
  refusal (with its `#[name("done")]` fix) no longer comes with an
  error at every use of the cell (`Todos: aio::Cell` is not satisfied).

- A prebuilt pack only spared the build of a machine whose cargo home
  sat at the packer's path: cargo hashes a crates.io or git unit's
  source path into its fingerprint, so under any other home (another
  user, the release's packs made on CI) every unit was stale and
  compiled again. A pack now names each unit's source relative to
  cargo's home, and as it is unpacked ax computes each fingerprint again
  for this machine's cargo home, after its dependencies', only when it
  gets cargo's own hash out of every packed unit (else they stay as
  they are); packing refuses a unit it couldn't move. Another home and
  user, first `ax test`: 2 crates compiled (the app's), was 88 (Linux);
  2 on macOS and Windows too, `ax release` 2, `ax build --web` 1. Any
  other difference still rebuilds: an app asking another feature of
  serde got serde and the 5 packed crates built on it compiled again.
- A prebuilt pack carried its build machine's paths where no flag
  remaps them, and its check let them through: cargo's source folders,
  what a C compiler made (a build script's `out`, the C objects rustc
  bundles into an rlib) and the programs only the build runs (what a
  build script bakes in, `env!("CARGO_MANIFEST_DIR")`; what a linker
  records, the toolchain's folder too). They are now swapped in place
  for `~`, `/cargo` and `/rustup`, padded to the path's length so
  no offset in the file moves (a macOS program signed again), cargo's
  home in a build script's output is a mark read as the unpacking
  machine's, and the check is strict: a file still holding the home,
  cargo's or rustup's, in UTF-8 or UTF-16 (case-blind on Windows),
  refuses the pack, each one named. PDBs are left out, as rustc's `.d`
  lists are: cargo never checks them, and their paged streams split a
  path where no swap or check finds it. Rust's own output stays
  remapped as it is built and is never swapped. Stable cargo gives `cc` no remap of its own
  (`CARGO_TRIM_PATHS_*` is set to none for every build script) and a
  `CFLAGS` prefix map would rerun every C build on another machine;
  MSVC has none.
- `ax release --platforms macos-arm64 --patch-from <v>` on Linux or
  Windows made no patch ("No such file or directory"): it unpacked the
  Mac's bundles with `ditto`, which only a Mac has. Off a Mac the zip is
  unpacked as written.
- The Windows one-click download is half its size: 2.6 MB for the
  template where it was the 4.9 MB exe (aio's: 25.8 MB). `ax build` puts
  a ~370 KB front (aio-rs-config's `aio-oneclick`, with the app's icon)
  before the exe compressed with zstd, already in the tree; opened, it
  runs the exe, unpacked once per version into the app's cache. A bundled-runtime
  download stays the exe with the zipped runtime appended
  ([targets](docs/build/targets.md#windows)).
- Uninstalling the last app that used a shared Electron takes that
  runtime away (117-130 MB downloaded, ~280 MB on disk), where it stayed
  until `ax prune` or another app's 30-day clean-up (aio's did too):
  `uninstall.sh` runs the app's own `--uninstall` first, Windows'
  Settings › Apps and `ax remove` do the same, and each drops the app's
  records, then removes what no other installed app names and nothing
  runs from.
- A desktop app that stops on an error says so on screen: opened from
  its icon (no terminal), a release build that can't start or whose
  `main` returns an error shows the OS's own message (Windows' message
  box, a macOS alert, the Linux GTK dialog) with the reason and its log's
  path, where it used to vanish with the reason only in its log. Never
  with a terminal, under a supervisor, in a smoke test, in Windows'
  session 0 or with `AIORT_DIALOG=none`
  ([production](docs/debugging/production.md#an-error-that-stops-it-on-screen)).
- An uninstall (`uninstall.sh`, Windows' `--uninstall` from Settings ›
  Apps, `ax remove`) takes the app's cache too (aio-rt's `cache/<id>`,
  what the app makes again): only its data stays, as said. On Windows a
  folder already gone no longer prints "The system cannot find the file
  specified." from a scripted `--uninstall`.
- Windows: an app no longer refuses to start, silently, once any aio-rs
  app was run as administrator (or from an elevated terminal): what that
  run made in the user's temp folder is owned by the Administrators
  group, and the private-folder check took only the running process's
  own owner. A folder this user owns, made elevated or not, is used
  either way; another user's is still refused.
- Linux: the first start's "Getting ready" window and its Retry / Quit
  question are drawn by the app itself over GTK 3, as aio draws them: a
  bold heading, the app's colours on the bar and the buttons, Cancel its
  one button, centred on the app's window, grouped under the app's icon.
  They were zenity's, with a dead, greyed-out OK button and zenity's
  icon, and a desktop without zenity or yad (KDE, a minimal install) got
  a browser page instead. zenity, yad, then the page, only where GTK
  can't draw, said once in the log. The template's binary grows ~40 KB.
- `ax build --web` on Windows shipped the machine's cargo folder (the
  user's name) in its module, and refused it: cargo passes a crate with
  many features (web-sys) to rustc as a response file (`@file`), and ax
  as rustc's wrapper only looked for `--crate-name` among the arguments
  it saw, so that crate was compiled without `--remap-path-prefix`. The
  file is read in now; a pack built on Windows is clean too.
- `ax build` and `ax release` on Windows with Rust's MSVC toolchain no
  longer need MinGW's `windres` for the exe's icon: ax writes the
  resource file itself (`rc`'s `.res`), which MSVC's linker takes as it
  is. A cross build from Linux, or a MinGW toolchain, still uses
  `windres`.
- A program aio-rs starts to outlive it (`ax start`, `ax ui`, `ax dev
  --detach`, `ax dev --warm`, the update helper and relaunch, the warm
  test browser, an armed on-exit command) is started apart by one
  helper: its own session or, on Windows, its own group with no
  console and out of the job where the job lets it, and none of the
  starter's handles but its log. On Windows `std` passes every
  inheritable handle: a browser or app holding the pipe a parent reads
  (cargo's to a test, as `ax test` reads cargo) kept that reader waiting
  until it quit (`ax test` hung ~5 minutes). A test checks a pipe given
  inheritable still ends for its reader while such a child runs.

- A page's synced copy (`aio::sync::Remote` in the web build) ignored
  `[client] retention`: its full queue always refused. It keeps the same
  rule as a native copy now (one function decides for both), with the
  app's `[client] retention`, which `ax build` writes into the page;
  `Remote::retain` overrides it, as a native copy's.

- A store's WAL grew by every call under calls without a pause (40 000
  one-number calls: 40-345 MB, varying with the disk) and stayed at its
  high-water mark until the store closed: the checkpoint thread's disk
  sync could not end while the WAL kept growing, and a commit's own try
  found it busy. Once the thread's pass finds the WAL past 16 MB, the next
  commit finishes it (only what came during the pass) and the WAL starts
  over; past 64 MB a commit waits its turn and checkpoints, the last
  resort. The WAL is cut to nothing after a second without calls, and it
  keeps at most 4 MB when it starts over (`journal_size_limit`).

- `compat`: an aio-rs app whose lock folder sits deep (a long
  `XDG_RUNTIME_DIR` or temp folder; macOS allows 103 bytes per socket
  path) opened no aio socket: it named a hashed socket in that same
  folder, still too long, so `am instances`, `am state` and aio's peers
  never reached it. Such a socket goes in aio's own fallback, its
  private `/tmp/aio`, as aio puts its own.
- The tests against aio's own code (`compat_wire`: aio's sync client;
  `compat_peer`: an aio app on its socket) skipped in every gate, and
  passed: nothing set `AIO_DENO_SRC`. `scripts/aio-src` fetches aio's
  `src` at the commit it pins (one line to bump), `./ci.sh test` sets it,
  and GitHub CI runs them on Linux, Windows (aio's named pipe) and macOS
  with Deno and aio's src cached per pin; under CI such a test fails
  where it would skip. A new one, `prune_aio`, holds `ax prune` and aio's prune
  (`am prune`, an aio app's auto-prune) to one plan on the store they
  share: each keeps the runtimes and windows the other's records name.
- A download's progress said a file under 1 MB was "0 MB": `ax build`
  fetching the AppImage runtime printed `runtime-x86_64: 10% of 0 MB`.
  It says `923 KB` now, and tenths of a MB below 10 MB.
- A refused call in a browser said nothing: `call!`'s and `act!`'s
  refusals went to stderr, which a page drops. They show on the page's
  console now.
- `ax dev` ended by Ctrl-C, SIGTERM or its terminal closing left its
  watch sentinel (`ax-watch-*`) and its nested display's cookie
  (`aio-display-*.auth`) in the temp folder until a later run swept them:
  the handler that already passes the signal on to cargo removes them
  first now. A SIGKILL's are still swept by the next run: every `ax dev`
  and `ax start` sweeps the cookies of displays that are gone, not only
  one that starts a nested display.
- Windows: a running app's `instance.lock` (and a port's
  `.aio-instance.lock`) could be deleted under it, std's open sharing
  delete, and its data folder with it: the app ran on, `ax status` said
  stopped, and a second start took a new lock beside it, two apps on one
  folder (the orphan `ax kill --stale` finds on Linux and macOS). A held
  lock can't be deleted now, nor its folder.
- `ax test -- --nocapture` took `--nocapture` for the app ("no binary
  `--nocapture`"), and `ax test <app> -- x` took `x` for a filter: what
  follows `--` goes to each test binary now, as after `cargo test`'s (`--list`
  lists and passes). `ax test <app> <filter> --android` (or `--mutants`)
  ran the desktop tests, the flag dropped: refused now.
- `Handle::open` (and `Store::open`) on an aio app's `state.db` said to
  import it with "ax port --data", a verb ax doesn't have. It names the
  aio app now and the two opens that take its file: `[app] port_of =
  "<appId>"`, or `Handle::open_aio(path, "<appId>")`. Typed, "ax port"
  says the same, where it asked "did you mean cost?".
- A form field with a `pattern` (`Schema::json`) aborted the app (stack
  overflow) on a long text: a paste of 200 000 characters into a field
  checked by `^[a-z]*$`, or Zod's email pattern. The matcher keeps its
  stack on the heap now, and a pattern that backtracks without end gives
  up as no match after 10 million steps instead of hanging the page.
- `Schema::json` named a problem by the JSON name (`firstName`), so the
  input bound to `field!(first_name)` never showed it (serde's
  `rename_all`): a problem is on the Rust field now.
- The docs said a thin client has no connect page (it has had
  `kit::ConnectPage` since 0.3.0), that Rust doesn't run on iOS (aio-rs
  doesn't build an app's Rust for iOS yet; Rust does), and that aio is
  in beta (1.0.28 is its final release, in maintenance).
- A served app sent SIGTERM after its server answered but before its
  wait for a stop began (a supervisor's stop while it boots, `ax build
  --smoke`'s) was ended at once, not stopped cleanly; the stop is kept
  for that wait now.
- A client-server app that a supervisor starts with `--client=window` or
  `browser` was taken for a supervised server: an update exited for a
  supervisor that starts a window app's process again instead of
  installing itself. Only an app shown with no window is the
  supervisor's to update now.
- `ax build --smoke-strict` failed every server build: the supervisor
  files beside its bundle (`.service`, `.plist`, `.ps1`) were listed as
  artifacts not smoke-tested. They start the bundle, whose smoke is
  theirs.
- `[build.android] aab`'s bundle was signed with the APKs' own key, EC
  (or a port's Android debug key), and Play takes only an RSA upload key
  of 2048 bits or more: every such bundle was refused at upload. With no
  keystore named, it is signed with an upload key aio-rs makes for the
  app on first use, `~/.config/aio-rt/keys/<id>.upload.p12` (RSA 4096);
  the APKs keep their key ([Google Play](docs/build/targets.md#google-play)).
- Android: the APKs and the bundle target API 36 (Android 16), the level
  Google Play takes new apps and updates at since 2026-08-31: a bundle
  targeting 35, as made before, is refused at upload. Built with the
  Android Gradle Plugin 8.13.2 (aio's; 8.7.3 before). Back reaches the
  app through the system's dispatcher from Android 13 on (the manifest
  opts in): Android 16 calls `onBackPressed` no more for an app
  targeting 36, so Back would have closed it without asking its
  handlers. An own `android/…/MainActivity.java` without the dispatcher
  is named by the build ([targets](docs/build/targets.md#android)).
- `ax test --android` builds the APK of the device's CPU alone, yet with
  `[build.android] aab` or `universal` it also wrote
  `dist/<id>-<version>-android.aab` and `…-universal.apk` from that one
  CPU, over the whole ones of the same name: a bundle uploaded after it
  reached that CPU's phones only. The bundle and the universal APK are
  made by a build of every CPU type alone.
- A synced copy sending a long queue on a new link still replayed the
  whole queue for each answer when the answer wasn't the call's own
  replay: any call that takes the server's random number, id or time.
  200 such calls ran 20 499 times on the copy (350 took over 10 s on a
  loaded machine); now an answer leaves what's shown to be made again
  once it is read, the frames that wait already are taken in one go and
  the listeners told once after them, and a copy nobody listens to
  never makes it: 200 calls run at most 600 times.
- A synced copy's `on_conflict` could miss a server change that came
  while a call was being made: the call was sent before the copy showed
  it, and a change taken in between was met against the copy without
  it. The call is now shown (and kept) before it is sent.
- `ax wait <app> --idle` after an `ax trigger` that said "delivered; the
  page is still busy" judged the page with a read the protocol doesn't
  order after input still queued. `ax trigger` now keeps where it last
  moved each window's pointer (`pointer.json` in the app's logs), and `ax
  wait --idle` first moves it there again (no change for hover) and waits
  for the answer, which comes once the input before it is done
  ([ax wait](docs/clients/ax.md#ax-wait)).
- `ax release --no-build` released whatever `ax build` left in `dist/`,
  `ax build --quick`'s too (no LTO, never to ship): it is refused now.
- `ax setup` said a Rust without rustup (a distribution's) ready, yet only
  rustup reads an app's `rust-toolchain.toml`, the Rust aio-rs builds
  with; it checks `cargo -V` and `rustup -V` too now, and names the
  rustup install. On macOS the C toolchain counted as found when its
  probe failed (`xcrun` with no Command Line Tools prints an error): a
  probe must succeed now, and macOS asks `xcode-select -p`, which opens
  no install dialog.
- `ax start` (and `restart`, `watch`) built the app without its build
  steps, so it started a stale page bundle: an edit under an island's
  sources never showed. `ax test` ran only the `[build.islands]` steps.
  Every build ax makes (`ax start`, `restart`, `watch`, `dev`, `build`,
  `test`) now runs `[build] css` and each stale `[build.islands]` step
  first, the same way ([aio.toml](docs/reference/aio-toml.md#build)).
- A boot refused because the saved data has a field the build no longer
  declares said only "bump the cell's version with a `migrate`", and the
  docs said such a field was dropped at the next save. The refusal now
  names the fix, `#[cell(.., version = N)]` (with no `migrate` the new
  version drops the field; a cell's own `migrate` gets it at its old
  `from`), and a docs page shows it
  ([persistence](docs/persistence/README.md#dropping-a-field)).
- `ax migrations` said a cell stored by a newer build "refuses it" while
  the app ran on it: a newer build's data that fits boots (a rollback). It
  now says the app boots on what it declares and keeps the rest.
- Each prop change of a `WebIsland` hashed its whole script again (an
  11 MB bundle: 1.4 ms in a release, ~19 ms in a debug build, per
  change); its key is worked out once per script now.

- A keydown with no key (a plain `Event`, as some scripts and autofill send)
  threw in the page's typing script (`e.key is not iterable`).

- A key pressed with nothing focused reached the page twice: the page
  copied it to the app root as a second, untrusted event that bubbled to
  the window, so a game's own `keydown` listener heard every key twice (a
  menu toggle opened and closed at once). air now routes such a key to the
  root's handlers itself: the page's listeners hear each key once, the
  person's, and `data-aio-prevent` on the root still holds. A claimed key
  (`use_key_claim`) and the pointer's moves for `use_window_event` are
  routed the same way, with no copy in the page.
- `ax trigger <app> <path> click` said it clicked when the element moved
  between press and release (a late layout shift) and the click landed
  elsewhere; it fails now saying where the click went, as `TestUi::click`.
- `ax trigger <app> window press F1` was refused ("no key is named F1"),
  and `TestUi::press` sent F1 with no key code: a press now takes every
  key of a keyboard by its DOM name (`F1`-`F24`, `Insert`, `CapsLock`,
  `Control`, the media keys) or its `KeyboardEvent.code` (`KeyW`,
  `Digit1`, `Numpad7`, `NumpadAdd`, `Backquote`, `ShiftRight`), each sent
  with its code and key code; punctuation carries its keycap's code (`?`:
  `Slash`). An unknown name's error lists the names.
- `ax shot` gave up on a frame after 10 s with only "CDP
  Page.captureScreenshot: no answer in 10s" (a busy 3D scene under
  software rendering takes 10-20 s): `--wait <s>` waits longer, as `ax
  eval`'s, and a slower frame's error names it.
- `ax trigger` failed with "CDP …: no answer in 10s" (exit 1) when the
  page took long to run or paint what a click started, though the click
  had landed: an agent retried it and did it twice. A delivered action
  whose page is still busy now answers `delivered; the page is still busy
  after 10s` (exit 0) and names `ax wait <app> --idle`; input left to send
  goes on without waiting, in order.
- A window whose GPU failed to start once drew in software at every later
  start, even after `AIORT_GPU=hardware` had run well on it: the mark
  (`<data>/gpu-failed`) was never taken away, so the way back held for one
  run. A run that goes well on the GPU now takes it away, and while it
  holds each start says so as a `gpu` warning, with the way back (it was
  an info line of the boot report only).
- A desktop window whose GPU process crashed once (a driver reset, the
  GPU process killed) lost WebGL in its own page until the app restarted,
  and nothing said so: Chromium refused 3D to the page's site as one that
  had crashed the GPU. That guard, meant for websites, is off for an app
  that shows no other site (no `Web { browser }` or `windows`): its WebGL
  comes back once Chromium has started the GPU process again; one that
  can show other sites keeps it. Each crash is said in the log (`WARN
  [gpu] the GPU process ended (crashed, exit 11): …`), with what follows
  the third, and, where the guard is kept, that a restart brings WebGL
  back.
- A dev build compiled its 35 KB page audit into the page every second
  (a script, a `blob:` parse and a run: a dropped frame a second that
  only dev builds had), and on a page that changes every frame (a game's
  HUD) read every element's style each second too. The reader goes in
  once and each second's ask is one line; a change is read once the page
  has held still for a second, or every 10 s while it never does, in the
  page's idle time. A page of 300 labels, one changed every frame: its
  scripts 9.2 → 3.4 ms a second, all its work 14.9 → 8.2 (best of 3).
- A window's page loaded again by anything but the window's own reload
  key (DevTools' `Page.reload`, an agent's CDP) stayed empty, its title
  only, until the app restarted: every new page now gets the app's views
  on a new connection, however it came. A frame of the old page still on
  its way is dropped, not applied to the new one.
- `ax eval` gave up on a promise after 10 s with only "CDP Runtime.evaluate:
  no answer in 10s", and refused `--wait`: `--wait <s>` waits longer, and
  a slower promise's error names it.
- Windows: an app run as a service stopped whenever any user logged off:
  Windows tells session 0 of every user's logoff, and `stop_asked()` took
  it as a stop (a clean one, so the service manager did not start it
  again). In session 0 a logoff is no stop now, and is handled, so the
  default handler doesn't end the process either; in a user's own session
  it still is.

- `aio::lifecycle::ask_stop()` asked before anything listened (a stop
  that came while the app started: a service's stop, `ax stop`) ended the
  process at once: exit 1 on Windows, SIGTERM's default on Unix, with no
  clean close of the store. It never ends the process now: the next
  `stop_asked()` resolves at once, and a window still starting is not
  shown. A watched child whose parent goes still ends when it doesn't
  listen.
- A page script that returned (`eval`) no longer took what its view
  sent: the page let its route go at its return, so `.send(v)` answered
  `Ok` and a listener's `await aio.recv()` never got it. The route lives
  while a handle on the script does; the page is told when the last one
  drops (or its view ends), so nothing is kept for good
  ([views](docs/ui/views.md)); air's `TestPage::ended` lists the
  scripts the page was told ended.
- `ax events --json` on a running app showed no event's time and no
  refused call, and the app logged `door: unknown message {"t":"took"}`
  for each cell at each poll: the door's session never routed `took`,
  which it answers. It does now, on the local door only.
- `ax start` of an app with no window (`mode = "server"` or `"cli"`)
  started a nested display for it and said "the app's window is on the
  nested display". It gets no display now, contained as before. A start
  whose nested display can't start is contained too (no tab in the
  person's browser), as `ax dev`'s is.

- `ax pin`'s preflight refused a move for names, not uses: any line
  naming a removed item's last name counted (`s.trim()` for a removed
  `runtime::trim`, a `"Tab"` string, a local `mod place`), so `--force`
  was the norm. It reads the app's Rust with syn now: a use is a path or
  `use` that resolves to the item (in full, through a `use`'s name,
  rename or module, a glob's unshadowed bare name, a struct literal's
  field, an `impl Trait for`'s item). A method call or field on a value
  is a maybe, said and not refused (`removedMaybeInUse` in `--json`). A
  listing item whose generics or bounds changed no longer counts as
  removed.
- `ax pin`'s preflight refused a move for an item the target only hid
  (`#[doc(hidden)]`): it still compiles, but the API listings didn't name
  it. `scripts/public-api` lists each crate's hidden items too
  (`scripts/api/<crate>.hidden.txt`, checked by `--check`); such a use
  is said ("hidden now: may change without notice", `hiddenInUse` in
  `--json`), not refused.
- A test calling an aio app (`compat::AioPeer`) left its lock record
  (`app@….lock`) in aio's lock folder, and the next test world proved
  itself with the last one's deleted key: a test never calls
  `aio::shutdown`. The test world's end now takes both back, and the
  record is filed only once there is an aio app to call.

- `aio::peer::Peer::find` missed an app running from another home
  (`--home`, a profile), a ported app running as the aio app it ports
  (`[app] port_of`), and looked in the caller's own `AIORT_DATA`. Each
  running app now files a record beside its doors (its id, data dir and
  `port_of`, gone at its clean stop) and `find` reads them: found by
  either id, wherever it runs; two running instances are refused, naming
  both (`Peer::at` picks one). In a test, only the test world's apps.

- `compat::AioPeer` refused an app whose socket answers the identity hello
  before its `proto` (an aio-rs app serving aio's callers; aio's own
  socket refusing another app's process): "not an aio app: it said
  "ack"". The verdict is taken in either order, as aio's own client takes
  it, and a refusal is said in the app's words.

- A store dropped as its thread ends (a handle a thread-local holds, as a
  view's global does when a test calls a cell on a plain thread, outside
  `TestUi`) aborted the process ("cannot access a Thread Local Storage
  value during or after destruction"): its close wrote through the
  thread's joint-commit storage, already gone. It now commits on its own
  there, its held calls saved.

- Two nested displays (`ax start`, `ax dev`, `ax build --smoke`) started
  at once could take one display number, and one that ended removed the
  socket of the next server on its number: they now start one at a time
  in a process, and a display removes its socket and lock only while they
  are its server's. The cookies of handed displays that ended are swept.
- A global Space or Enter binding fired on a focused button, link,
  checkbox or switch, and the browser pressed the control as well: a
  binding and a button that flip one toggle flipped it twice, so nothing
  changed. Such a press is the control's now, as a field's typing is: the
  binding fires there only if it says `Chord::in_fields`.
- A component drawn again with new props threw in the page and lost the
  update once anything listened for `onresize` or `onvisible`: air asked
  the observers to stop watching its text nodes (`GlobalKeys` listens for
  `onresize`, so every app with global keys). The rest of that frame was
  lost too: a `use_key_claim` whose component went in it stayed in the
  page and took its key (a claimed Space ate the spaces typed in a field).
  Only an element it observed is let go now.
- A method's argument that didn't decode was refused unnamed (`bad
  arguments: invalid type: null, expected f64`). The refusal names it
  (`bad arguments: r: …`), and a float found `null` says a NaN or ±∞ is
  sent as null; a wrong count says how many the method takes, and which.
- In `rsx!` a string an attribute's or a prop's value ends in (an `if`'s
  or `else`'s, a `match` arm's, a block's last) showed its `{name}`s as
  written: `"aria-label": if open { "Hide {c.name}" } else { "Show {c.name}" }`
  read `Show {c.name}` aloud. It is formatted as a string written alone
  is. A hole whose `match` arm is a block with no `,` after it took the
  names read in it for the next arm's pattern, and so never cloned them.
- `ax shot`, `ax eval`, `ax trigger` and the other window verbs, given
  another name of an app than the one it runs under on that data, blamed
  a server, a release build or an old aio-rs. They now say `no app runs as
  <name> on this data, but <id> does: name it <id>`.
- A key's answer in a desktop window resent only the frames of the last
  250 ms: a page held longer by a script while frames were on their way
  got an answer missing one, and the preload held the answer's frames
  (the key's edits too) until it came. It resends exactly the frames
  after the last one the page applied (usually none; kept at most 5 s,
  1024 frames, 4 MB).
- A key in a desktop window held the page 50 ms (its drawing too) each
  time the app answered it slower than that: 20 keys of a held arrow
  blocked it 1069 ms in all with a 200 ms key handler, 71-98 ms now. A
  key while an answer is still owed is no longer waited for. Said once:
  `[vitals] key answers take N ms > 50 ms: a key no longer waits while
  one is owed`.
- A dev build's Redux DevTools bridge turned each `client!` cell's whole
  state into JSON on every commit, with no extension in the page (every
  desktop window): a 1 MB cell's step took 112-133 ms in a debug build,
  26-29 ms now (22 ms with no bridge). Once the page says it has no
  extension, the bridge follows no commit.
- Windows: a call made offline right before `std::process::exit` was
  mostly lost, now and then with the process stuck at its exit. The
  copy's writer thread, killed by the exit while it made the file's
  security descriptor, left the system's lock for it held; the exit's own
  save then needed it. The descriptor is now made once, when the copy
  opens.
- `shutdown(budget)` waited for good on a reaction that never returned:
  saving a held `#[coalesce]` run and the last snapshot each waited for
  the file's turn with no limit. The first now waits until the deadline,
  the snapshot up to the budget again; past that the log keeps the state.
- In a reaction (`Handle::listens_to`), `state()` read the state from
  before the call it reacts to and before the reaction's own calls: what a
  joint commit writes is shown only once it commits. The thread inside
  it now reads its own writes; other threads still see them at the commit.
- On macOS a CLI or server bundle's `install.sh` puts the app in aio-rt's
  `~/Library` folders, where `ax installed`, `ax remove` and the app's
  updates look (it used Linux's); `uninstall.sh --data` honours
  `AIORT_APPS_DIR`.
- A server's or CLI's `.deb` no longer depends on the window runtime's
  libraries (GTK, NSS, ALSA, xdg-utils) or adds a menu entry.
- aio-rs's `install.ps1` installs over a running `ax.exe` (it failed with
  "Cannot create a file when that file already exists").
- A UI tab (`Http::ui`) whose page stopped reading held its socket and its
  handler for good: its frames were sent with no time limit. A send that
  takes `SEND_TIMEOUT` (10 s) now ends the tab, as it ends a link.
- `aio::peer::blob` waited for good on a server that took the connection
  and never answered, or went silent mid-blob, holding a blocking thread.
  Connecting, and each read, now have 15 s, as a dial does.
- A copy (`Remote`, `Live`, a window's client) whose server took the
  connection but never answered (hung, or a proxy that swallows the
  upgrade) waited for it for good: its connect never returned, so a copy
  with a saved state never started offline and a reconnect never tried
  again. Reaching a server has 15 s now; then the try fails as an
  unreachable server's does.
- A polled link's client (`[client] transport = "poll"`, or the fallback)
  sized its read by the length the server said: a server, or anyone in
  the middle of a plain link, could crash the app (a length past memory
  panicked or aborted it). It reads what arrives now, at most 256 MB an
  answer and 8 KB a header line, and refuses more.
- On Windows, LAN discovery (`[server] discover`) stopped answering for
  good once a prober left before its answer came: Windows fails the next
  receive on a UDP socket whose last datagram bounced (`WSAECONNRESET`),
  and that ended the answering loop; a probe's own wait ended early the
  same way. Such a bounce is skipped now.
- A program the app started (`aio::process`) that ignored or outlasted its
  TERM at the app's stop outlived the app: the KILL after its grace was left
  to a thread the exit ended. The stop now kills it before it returns.
- Unix: every program the app started inherited the copies of its stderr
  that the log keeps (the terminal, the log pipe's read end): one left
  running (a browser `xdg-open` started, a daemon) kept whoever read the
  app's stderr (`ax dev`, a supervisor) waiting until it ended. They are
  close-on-exec now.
- A page cell (`#[cell(persist)]` in `ax build --web`) whose saved state its
  `migrate` refused started fresh and saved over it at its first call. The
  state it held is kept at `<key>.unread-v<n>` in the page's storage first
  now, and said.
- A split web build's lazy view whose own chunk failed to load dropped the
  common chunk too: the next try instantiated it again over live memory.
- `--instance=c:x` (a colon) is refused: on Windows it named a folder of
  that drive's current one, not an instance.
- Unix: a watched child (`ax dev`'s app, a test's) handed `AIORT_WATCH_FD`
  on to every program it started: an aio-rs app among them read an fd
  that wasn't its parent's and stopped at once. The child drops it now,
  as on Windows.
- A page whose key was only in its address (`?token=`, its cookie
  blocked or not sent) was signed out, its waiting calls refused, when
  its socket failed while the server answered: the page asked the server
  without its key. It shows the key its socket shows now, and a copy of
  another server than the page's (`Remote::open_at`) is never judged by
  the page's own.
- Under the page's offline cache (`sw.js`), a page whose key was only in
  its address was never signed out when its key died: the cache answered
  its check (`GET /` with the key) with the cached page. A request with
  the page's session header (`x-aio-session`) passes the cache now.
- In the page, a dropped synced copy kept its link and server session
  (its pump held it) and its `storage` and `pagehide` listeners; a dropped
  page cell's schedule still fired (on a copy no one held, which saved
  over the cell's storage), and each re-armed timer left a callback
  behind; and a web worker that ended (a cancelled or failed job) left
  its two. Each goes with what it served now.
- A page's notification icon was `./icon-192.png`, resolved against the
  route the page shows (`/a/b` asked `/a/icon-192.png`): it is the app's
  own now.
- A USB `read` of `usize::MAX` ("whatever comes") overflowed: a panic in a
  debug build, a 0-byte transfer in release. A read asks at most 16 MiB.
- `video::plan` wrote a frame name with a `'` as it was: ffmpeg read
  another file. It is escaped now.
- A ported app (`[app] port_of`): an aio page's op stamped past any clock
  ended its session in a debug build; a cell slice that is not an object
  beside its `#[table]` ended the boot with a panic (it is refused, the
  file kept); `[data] retire` could part a database from its WAL; and a
  scattered layout's journal (and its watermark) could move without its
  database, to be replayed onto another store. Each now refuses, or
  moves whole.
- A page script still running when its view ended (a listener that never
  returns: `use_dark`'s, an island's) was dropped by the views alone: the
  page kept it and went on sending what it heard. The page is told now
  (air's new `EVAL_END` edit): what such a script sends goes nowhere.
- `Root::event` said a script's reply was taken (`true`) even once the
  script had ended; it says `false` now, as for any frame nothing took.
- A store's recovery from its good copy moved the damaged file aside
  before the copy was in place: a failed copy (or a crash between the two
  renames) left no store, and the next boot started empty. `ax restore`
  had the same window. The new file is made whole first and replaces the
  old one in one rename; the old one is kept aside as before.
- The copy of a store kept before an upgrade (`state.db.v<old>-<seq>.bak`)
  was written at its final name: a full disk or a crash left a half file
  there, and the next boot migrated without making it again. It is made
  under a temp name and renamed in once whole and checked.
- A failed `Db::snapshot`, good copy or backup left its half copy taking
  the disk; a timed backup a crash cut short stayed in the backups folder;
  a killed temp database's `-wal` and `-shm` stayed beside the store. All
  are removed now.
- `shrink::css` ended a comment at the `*` of its own `/*` (`/*/ … */`).
- `fmt::bytes` printed a size just under a unit as `1024.0 KB`; it is
  `1.0 MB` now.
- A cell's shutdown could deadlock with an effect's call still running
  at its deadline when other cells react to it: the last snapshot took the
  cell's lock before the file's turn, the call the other way round.
- A burst of quick calls parked behind a `#[cell(transaction(serialize))]`
  call started each next one from inside the last: 50 000 overflowed the
  stack. They start one after another now.
- A synced copy whose saved file failed to read was read again for 315 ms
  on the async thread opening it, stalling its runtime; it is read on a
  blocking thread now.
- A new instance removes the `health.json` a crash left: until it wrote its
  own, `ax status` called it started and `ax stop` signalled the old pid.
- `ax shot` and the window verbs used the port of an earlier `--cdp`
  launch after the app was started another way; a closed port is passed
  over for the app's own door now.
- `ax dev`: a watched folder made after it started (`assets/`) is watched
  once it appears; the watcher folders a killed `ax dev` left in the temp
  folder are removed by the next one; a binary with a hyphen in its name
  is rebuilt after a library's patch (its cargo fingerprint was kept).
- `ax dev` on Linux x86_64 patched code that read or wrote a static in
  place (a `static mut`, or a static of another file) at a wrong address;
  such an edit is a rebuild now.
- `ax pin` wrote `Cargo.toml` in place: a kill midway left it cut short.
  It is written whole and renamed over.
- Two first Android builds at once could keep a signing key whose
  password file was the other build's: no update could be signed again.
- `Chart`: an `Axis::range` given backwards (or a set end past the data's
  other end) put NaN in its ticks and path; it is the same range now.
- `QrScanner`'s note came with its `role="status"` region, so a screen
  reader could miss "No camera found"; the region stays now.
- `shrink::js` took the indentation off a string continued onto the next
  line with a `\`, and dropped such a line starting with `//`.
- A `[build] css` step naming an npm tool (`npx`, `tailwindcss`) was
  "program not found" on Windows: npm's tools are `.cmd` scripts.
- Closing an app's window while a child window (`open_window`) was open
  left the runtime running with no window of the app's, and the app
  waiting on it: the app now ends with its window.
- The daily runtime clean-up and `ax prune` deleted any old folder in the
  shared store's root, so an `AIO_SHARED_ELECTRON_DIR` naming a folder
  that holds anything else lost it: only `<version>-<os>-<arch>` folders
  are runtimes. A record that can't be read now keeps a runtime in the
  clean-up's last check too, as it did in its plan.
- A runtime lock left empty (a full disk, a kill between making and
  writing it) blocked every start of every app on the shared store for
  good: it is taken over once 2 minutes old.
- An update swap stopped before starting anything when an old version a
  swap before had set aside could not be removed: the old version now
  runs and the swap is retried, as when the set-aside itself fails.
- A stage a crash left half-made (`.<version>.partial`) was taken for the
  staged release, which then failed to install and was dismissed.
- An update install stopped midway (a kill, a power cut) or whose helper
  could not start left a fresh start's data in `archive/` and booted the
  old version on an empty data dir. Each install writes its journal
  (`pending.json`) first, and the next start undoes what it finds. A
  failed new version whose data can't be put back no longer boots the old
  version on the wrong data: the start says where the data is and tries
  again next time.
- Two update stagings at once (the background check and the `updates`
  cell's `apply`, or `ax update` and the app) broke each other's half-made
  stage: they take turns (`staging.lock`).
- A swap helper killed while it waited for the new version's first boot
  left nothing to roll a broken new version back. The new version's start
  now finds no helper alive (`swap.ready` holds its pid) and has one watch
  it again, which rolls it back if its window never opens.
- An update's bundle is streamed to disk and picked up where it stopped
  when cut or stalled, as the runtime's download is (still through the
  app's network permissions): a 200 MB release took 218 MB of memory to
  stage, now 22 MB.
- An update swap (macOS, Windows, AppImage) killed while copying left
  half a bundle in the app's place; a new version that could not be
  started left nothing running; a rollback that failed left no app. The
  new version is swapped in in one step (two renames back to back for a
  folder on Windows), one that can't start is rolled back, and a rollback
  that fails keeps the new version in place and running.
- An offline build (`[build] runtime = "bundled"`) checked the Electron it
  bundles against the mirror's `SHASUMS256.txt`, so a mirror could serve
  another Electron: it is checked against the hash the build pins.
- A runtime, a staged update and an update swapped into place were not
  flushed to disk before they were marked whole: a power cut could leave
  an empty Electron stamped complete (never fetched again) or an empty
  binary staged. They are flushed first.
- A runtime download had an hour in all and started over on any cut, so
  a link slower than about 30 KB/s never got Electron. A download now
  picks up where it stopped (`Range`) after a cut or a minute with no
  byte, five tries in a row at most without progress.
- Window verbs told one after another (`page::hide` then `page::show`)
  could reach the runtime in the other order: they are queued and sent in
  the order they were told.
- `page::pick`, `pick_many` and `save` asked before the window was open
  (or after it closed) failed with "the window is not open": the runtime
  shows the dialog as the app's own then.
- The splash's and the download window's helper folders (`aio-dialog-*`
  in the temp dir) were left behind by a start that was killed: the next
  one clears those whose process is gone.
- `[build.splash] margin` and `fade` had no upper bound: a fade near
  `u64::MAX` ms overflowed when the splash closed. `margin` is 0 to 512
  px, `fade` at most 2 s.
- A `window.json` whose numbers no screen has (`x` near `i32::MAX`)
  overflowed placing the window: it is ignored, as an unreadable one is.
- An install helper given up at its start stayed a zombie for the app's
  whole run.
- A line of the runtime's stderr that is not UTF-8 ended the forwarding
  of its log for the rest of the run: it is said as near as it can be.
- The fallback file dialog (zenity, kdialog, osascript, PowerShell) no
  longer stays on screen after its app stopped.
- A truncated runtime binary panicked when its fuses were read: it is
  refused with the reason.
- `ax stop` and `<app> --quit` failed with "the running app said """
  when the app stopped before answering (asked while it was still
  starting, or on a busy machine): the app answers first, then stops.
- A stop (SIGTERM, `ax stop`) waits at most 5 s to tell the runtime to
  quit; a runtime reading nothing held it forever.
- A close-to-tray app whose tray could not be made hid its window on
  close with no way to bring it back.
- The macOS splash could vanish while the app's window moved under it,
  and the Windows splash could keep stale text: the helpers' files are
  written whole and a refused write is tried again.
- `AIORT_RUNTIME=` (set empty) counts as unset everywhere: a fresh
  machine fetches the runtime instead of failing with "no runtime".
- A page reloaded (a crashed renderer's) no longer leaves a hot-reload
  sender behind for the rest of the run.
- `ax dev`: its watcher could lock up for good when a save came while it
  added the build's files; a `Cargo.toml` saved by renaming a new copy over
  it (vim, JetBrains, `sed -i`) was heard once only; with the build folder
  inside the workspace, `aio.toml` and the other files the build read went
  unwatched; saves made during a CSS step, the restart-storm wait or an
  Android build were dropped; a long session grew by each file it read; a
  laptop's sleep counted towards giving up on the watcher; a second `ax
  dev` of the same app is refused instead of taking the first's session.
- `ax dev --web` (any flag first) in the app's folder, and `ax dev --app
  <name>`, are read as meant; a piped `ax test <app>` beside the app's
  folder steps into it.
- `ax start`: an app not up in time keeps its nested display; a start log
  with bytes that aren't UTF-8 is still read; each app is waited for (no
  zombies in `ax watch`). `ax stop` and `ax kill` refuse an app held by `ax
  restore` instead of killing the restore; `ax stop --all` honours
  `--home`, `--profile` and `--instance`. `ax logs -f` follows a rotation
  whose new file is longer than the old.
- `ax expect` compares integers past 2^53 exactly.
- `ax lint`: code under `cfg(not(test))` is checked; a cell's attribute is
  read past `persist(..)`; `#[public]` fields and an app's own `File` or
  `Command` are no errors; folders named `target*` are linted; `--fix`
  leaves a manifest with nothing to migrate alone.
- `ax add`: a cell id the app has is refused; the mod line goes after
  inner attributes; `server` adds to a native table that exists; its
  writes are all or nothing. `ax pin` to a checkout finds air's and
  hotpatch's folders.
- aio-rs's `install.sh` renames `ax` into place: an install cut short no
  longer leaves no `ax` or half of one.
- Bundles (`.tar.gz`, zips, `.deb`, AppImage) are made under a name of
  their own and renamed once whole: a build cut short keeps the last one,
  never a truncated file that `ax release --no-build` would publish.
- An app's `install.sh` run again for the installed version copies it
  beside the old folder first: a copy cut short keeps the app working.
- An Android build remaps the workspace's paths (as the desktop build
  does), not the app's folder alone.
- A shallow clone (CI's default checkout) builds as `M.m.0-shallow`, which
  `ax release` refuses, instead of a build number of 1.
- `ax build` no longer panics on a staged `git mv` of a file whose name has
  non-ASCII letters, and hashes the right path for it.
- `ax remove` takes an app id only (a path named a folder elsewhere), and
  rewrites `mimeapps.list` atomically.
- An app without `[app] name` is named by its id in every package (no
  hidden `.app`, no empty `Name=`).
- `ax dev --web`: a markup edit after a hot patch reaches the page; an edit
  to another workspace crate, a build script or a test rebuilds instead of
  being patched away; a failed build keeps the last site served.
- A store in memory (`Handle::memory()`, a `#[cell(persist = false)]`
  cell in an app) keeps its newest 1024 calls (and at most a snapshot's
  256 more) and folds the older ones: its log grew in memory for as long
  as the app ran (108 000 rows an hour for a selection moved 30 times a
  second), with a copy of its whole state every 256 calls. Time travel
  reaches the calls kept.
- A schedule past the clock's end (`cx.after(key, i64::MAX, …)`,
  `cx.every` with a huge interval, from a person's choice) waits there:
  the sum overflowed, so the call panicked (refused, and three stop the
  cell) in a debug build and in a release build set the schedule in the
  past, a repeating one firing on every tick.
- A synced copy's saved file (`Remote::connect_saved`, `connect_later`)
  stays the open copy's when another open of it fails (a wrong key, an
  unreadable file, another app's server): the failed open had taken it,
  and every call the open copy made from then on was never saved, lost
  at the next start.
- A synced copy sends calls in the order it queued and predicted them:
  calls made at once on several threads could reach the server in
  another order (12-19 of 480 in a test), so the confirmed state could
  differ from the one shown. A call's reply waiter is set before it is
  queued, so a link coming up at that moment can't send it and lose a
  fast reply (`call_confirmed` waited out its timeout, an async call's
  end never came).
- A synced copy dropped while it waited for a server (`connect_later`
  with none yet, or one that refused it) ends its link's task: the task
  waited for a relink forever.
- A synced copy whose waiting calls are kept aside (another user's, a
  dead session's) keeps the calls made while they were being written
  aside: they were dropped with them, never sent, refused or said (~20
  in a test making a call every 50 µs).
- A saved copy whose waiting calls can't be kept aside (another
  user's, another version's, a damaged file's; the folder refusing
  writes, a file held on Windows) fails the open, naming the file and
  leaving it as it is: the copy opened anyway and its first save wrote
  over those calls.
- `on_change` (`Handle`, `Source`) lets go of its reaction once its
  `Watching` is dropped: the listener stayed on the cell for its life,
  called at every commit, holding what it captured (a view mounted again
  added one each time; one holding its own cell's handle kept the cell
  alive for good).
- A queued effect's key (`Mode::Queue`, the default; `.per(&id)` makes
  one per id) is forgotten once its last effect ends: each key's queue
  end was kept for the cell's life.
- Cells reacting to each other (`listens_to`) across two files (a cell
  in memory is a file of its own) never deadlock: a call on each at once,
  on two threads, held one file's turn and waited for the other's,
  forever. Every reacting file's turn is now taken under one turn for
  the process first, as aio's one reduce.
- An effect's closure runs in its task: code before its future (`|h| {
  let n = h.pending(None); async move { .. } }`) ran as the runtime
  started it, under the cell's locks, and any use of the cell there
  (`pending`, `busy`, a call) hung the call that asked for the effect.
- Two `aio::deciding::start()` holds at once (a picker over a dialog)
  keep a server fn call's clock held until both end: the first to end
  started its clock again, and it could time out under the open one.
- A `Canvas` drag the browser took over (a touch that became a scroll:
  `pointercancel`, no `pointerup`) never ended for the app: it heard a
  `Down` and no `Up`. A cancelled pointer comes `Up` now.
- A `Heatmap` in a right-to-left page put its rows' names on the far side
  of the cells and its colour key's low number beside the high colour: its
  parts mirrored while the cells did not. It lays out left to right now,
  as its cells are drawn.
- A `Modal`'s `aria-*` attributes went on its backdrop (`role=
  "presentation"`), so a dialog with no title had no name: `aria-label`,
  `aria-describedby` and the rest go on the dialog now.
- Escape on a `Tooltip` inside a `Modal` closed the dialog too: dismissing
  a hint lost the form under it. A shown tooltip takes Escape, as an open
  `Menu` does; the next one closes the dialog.
- A `Chart` was named by an SVG `<title>`, which the browser also shows as
  a tooltip over the chart, beside the kit's own hover tip. It is named by
  `aria-label` now.
- The kit's success and warning marks (an `Alert`'s, a toast's, the
  connection pill, a `CodeArea` warning line) were fixed colours: an app's
  `--aio-ok` and `--aio-warn` reached none of them. They read the new kit
  tokens `--aio-ui-ok` and `--aio-ui-warn`, which default to the theme's.
- `ConnectionStatus` made its `role="status"` region only when it had
  news, text and all: a screen reader reads out changes to a live region
  already there, so "Reconnecting…" could go unsaid. The region stays now,
  empty while there is nothing to say.
- A `Heatmap`'s cell value came in a `role="status"` tip made with its
  text, so a keyboard user moving through the cells heard nothing. The
  value is read out from a live region that stays; the visible tip is
  hidden from screen readers.
- `ax record` no longer panics on a cell id with two underscores in a row
  (`struct Foo_Bar`), one ending in `_`, or one starting with a letter
  outside ASCII.
- `ax timeline --from`, `ax record` on a stopped app and `ax surface
  --headless` failed to build the test they write in an app with a
  `#[cell]` or an `aio::client!` in a `#[cfg(test)]` module (`ax add
  server`'s test has one): what only tests see is left out.
- `ax test --mutants` says why cargo mutants failed: a break no test
  noticed, a test hung by a break, or tests that fail with nothing broken.
- `ax testgen` writes a table that compiles for a handle named by any Rust
  keyword (`try`, `final`, `self`, …).
- `cargo test -p aio-rs` and `cargo test --workspace` without the `usb`
  feature build again: the `usb` example needs it.
- `TestUi`: after `advance`, a wait (`until`, `until_text`,
  `expect_cell`) no longer moves the views' clock: its polls fired timers
  nothing advanced to.
- `TestUi`: a `Mount::fetch` answer that panics answers the page's
  request 500, saying so; the request was left waiting for good.
- A second `aio::testing::exclusive()` on a thread that holds it fails
  the test, naming the mistake, instead of hanging it.
- `TestServer::fetch` and `fetch_with` give up with a `TimedOut` error
  after 5 s without a whole answer (a route that streams on, or hangs).
- A dropped `TestServer` stops its `ui_source` relays, and a dropped
  `Sim` its lines: on a shared runtime (`aio::rt()`) they listened on for
  the rest of the test binary.
- The guide: the agents' throwaway run and the quickstart's `--fresh`
  work as written; the testing guide's aio-rs line takes this release.
- `ax lint`'s `no-assertions` took a test whose check is a helper's for
  one that checks nothing: a call to a fn of the project that asserts, or
  calls one that does, or is `#[track_caller]`, is a check now.
- `ax lint` read files git ignores (scratch bundles in `.gitignore`) and
  left a text file over 1 MiB unread (an island's built bundle); it reads
  what git keeps, of any size, now.
- UI tests on a loaded machine failed with `test browser did not answer
  in 30s` (an app's 3D pages at a load of 90 on 32 cores: 5 of 13 UI
  tests; none one at a time): each test binary opened as many pages at
  once as it had test threads, and each page draws on the CPU, WebGL
  too. The pages open at once on the machine, across test binaries and
  runs, are now as many as there were CPUs free (13 of 13 passed), and
  the failure says how busy the machine was and what to do.
- A number written as JavaScript writes it (`js_digest`, a page's
  digest) took the upper of two shortest neighbours equally near an exact
  tie (`2.2727432250976563`); JavaScript takes the even one (`…62`), so
  such a number's digest differed from the page's.
- `TestUi::pick_files` refused a file input hidden behind its label (the
  usual picker button: the label opens it), saying it was hidden. A person
  picks it through the label, and so does the test; one with no label
  showing is still refused.
- `[ui] theme`, `neutral` and `layout` in `aio.toml` did nothing for an
  app made by `ax create`: its page took `theme_css(aio::hue!())`, the same
  sheet whatever they said. The template takes `aio::theme!()` now, the
  sheet `[ui]` asks for as the app builds, and writes `theme = "full"`; a
  port sets `"tokens"` for the kit's controls alone. An app made before
  writes `let theme = aio::theme!();` for its theme line.
- In a contained run (`AIORT_NO_OPEN`, a headless test or an agent's
  `ax dev`), a download from the app's page (`aio::ui::save_file`) went
  nowhere: the Save dialog it waited on had no screen. It lands in the
  app's data folder, `downloads/`, and the log says where. Elsewhere the
  dialog is titled "Save as", not the download's `blob:` address.
- A window no longer says "window panicked … restart the app" (nor marks
  its views panicked for `ax dev`) for a panic something caught (a
  boundary, `use_interval`'s guard): only when its thread has ended by one.
- A view's error no boundary caught was said twice in a desktop window's
  log (by air, then by the window): once now.
- The desktop and Android page of an app without routes couldn't fetch
  its own built-in files (`connect-src 'none'`): a wasm or ML runtime
  that loads its `.wasm` and model files with `fetch` failed. The page
  may fetch its own origin now, routes or not (`connect-src 'self'`,
  `aio://app`), and still no other host.
- A macOS app's page that asked for the camera or the microphone ended
  the app: its bundle's `Info.plist`, in whose name macOS asks, had no
  usage text for them. It has both now.

## [0.5.0] - 2026-11-26

Feedback from three app ports, five bug-hunt rounds and a public API
cleanup. New: the OS's secret store (`aio::secrets`, in a page too, through
a passkey), USB devices (`aio::hw`, with fake devices for tests), deep
links, a QR scanner, charts, heat maps and a 2-D canvas drawn from Rust
(`draw`), a light code editor (`CodeArea`) and a text selection API, a
side rail (`NavList`), `ax expect-ui` and `ax wait --idle` for agents, and
a core crate `ax add page` makes so pages reach the app's cells. The
runtime is compiled once instead of once per cell: clean builds up to 63%
faster and apps up to 20% smaller. Releases are signed and `ax upgrade`
checks the signature. This release breaks the API in places; the
[0.4 to 0.5 migration guide](docs/migration/0.4-to-0.5.md) lists every
change with its before and after.

### Security

- `ax upgrade` checks the release's `SHA256SUMS` against its signature
  (`SHA256SUMS.sig`) and aio-rs's release key, pinned in ax
  (`crates/aio-cli/release.pub`), before it runs the install script: a
  release with no signature, or another key's, is refused. (The SHA-256
  check alone proved the files matched the list, not who made the list.)
  Releases before 0.5.0 are unsigned: `ax upgrade` to one of them from an
  ax that pins a key refuses; its `install.sh` still installs it.
- A release is never unsigned: the release workflow stops on a tag without
  the `AIO_RELEASE_KEY` secret or a pinned key (a dry run without the
  secret, as a fork's pull request, is unsigned), and `ax release --aio`
  refuses a key that isn't the pinned one (CONTRIBUTING.md, Signing).
- chrono, unmaintained (RUSTSEC-2026-0543), is gone. The runtime keeps
  its own calendar and asks the OS for the local offset (`localtime_r`,
  Windows' time zone API, the page's `Date`): no date crate in an app,
  and cron's DST rules checked against the tz database in its tests.
  `ax` reads dates with jiff.
- An app's update follows a key roster from a release newer than itself
  only: an old manifest served again (its roster still vouched by a
  trusted key) brought back a key a later roster had dropped, so a leaked
  key could sign the next release again.
- A network call its `#[client]` rule refuses no longer supersedes a
  running `#[mode(newest)]` call of the same method: before, any caller
  could abort an admin's call with one refused call (`DispatchAborted`).
- Android: the page takes its wire to the app only from the activity. A
  sandboxed island (`Island::js(..).sandboxed()`) posting its own
  `aio-port` took the wire over: it heard every event the page sent
  (the keys typed in any field) and could send the page DOM edits and
  scripts.
- The `#[client]` rule is asked before a kept `#[ttl]` answer is handed
  out or a running `#[mode(first)]` call is joined: a caller the state now
  refuses (an `allow` rule) no longer gets the answer it was let in for.
- **Breaking:** a `Browser`'s guest shows http(s) and `about:blank`
  only: any `src` was loaded (`file:`, `chrome:`, `javascript:`,
  `data:`), from the element, `Guest::load_url` or the page's `loadURL`.
  Another scheme loads only when the window lists it (`Web { schemes:
  &["data"] }`, added); its first page, every load and its page's own
  navigations are asked, and each refusal is said (`<Browser> load
  REFUSED`).
- Android: a navigation goes to another app only from the page's own
  frame after a tap, as on the desktop: any frame's, a script's by itself
  too, was handed to the app that opens it (the browser, the dialer, a
  store) with no gesture.
- Windows: the window's file route (`aio://app/file/…`,
  `aio::ui::local_file_url`) refuses a UNC or device path (`//host/share`,
  `\\?\`, `\\.\`) on every OS: opening `\\host\share\x.png` connected to
  that host over SMB and handed it the user's NTLM hash.

- A native saved copy (`Remote::connect_saved`, a client's
  `data/copy.json`) keeps who it is: opened as another user, or linked
  to a server that now says another user (a relink to another account),
  it was shown offline and its waiting calls were sent as the new user.
  Now it is never shown and its calls are never sent: with calls waiting
  it is kept aside (`copy.other-user-<ms>`) and said (`sync:other-user`),
  as a page's copy already was. A copy saved before is no one's.

- The window fetches no spellcheck dictionary unless `[app] spellcheck`
  says where. Chromium's spellchecker on Linux (and on Windows for a
  language without a language pack) fetched the person's dictionary from
  Google's CDN on first launch, in the browser process: past the page's
  policy and the app's network list, telling Google the machine's address
  and language. Now a dictionary already in the profile is used, and a
  language left unchecked is said once in the log, naming the fix
  ([privacy](docs/clients/desktop.md#privacy)).

### Added

- The app's core crate, made on demand: a page crate (`ax add <app> page
  <name>`) could read no cell, since the cells live in the library and
  the library depends on its pages. The first `ax add page` of an app
  whose library holds its cells now moves them (their methods, `client!`
  and its `prelude`, the types and functions they use, each module that
  holds a cell) to `core/` (`<app>-core`), which the library and every
  page depend on; the library re-exports it whole (`pub use
  <app>_core::*;`), so `crate::prelude`, `crate::tally::Tally`, the
  launchers' `app::SOURCE` and Android's library read as before. It says
  what moves and asks first (`--yes`: not; `--json`: the plan, nothing
  done without `--yes`), tries it on a copy (`cargo check` of every crate
  and target) and writes it only if that builds; else nothing changes and
  the compiler's errors are said. A new page reads the app's cell through
  the core crate's prelude (`use <app>_core::prelude::*;`, a field of it
  shown); `ax add cell` and `ax add server` write into `core/` from then
  on. Modules declaring server functions move there too, so a page's view
  can run one through a synced copy (`r.run(<app>_core::tools::LIST,
  ()).await`, an app in `client` mode). An app without
  pages stays one crate. `ax dev` patches an edit in a page in ~0.1 s, in
  the core crate in ~0.24 s (the template with two pages)
  ([ax add](docs/clients/ax.md#ax-add)).
- `[app] spellcheck` (`aio_shell::Window { spellcheck }`, `Window::of`
  reads it): where the window's spellchecker finds a language the OS
  doesn't check. `"os"` (default): the OS's (macOS, Windows' language
  packs) and dictionaries already on the machine, nothing fetched;
  `"off"`: no spellchecking; `"google"`: Chromium's from Google's CDN
  (needs `"*.gvt1.com"` in `[capabilities] network`); an `https://` folder
  ending in `/`: the app's own `.bdic` files (Electron's
  `hunspell_dictionaries.zip`), its host in the network list. A source the
  list doesn't reach fails the build with the line to add
  ([privacy](docs/clients/desktop.md#privacy)).

- `aio::hw` (feature `usb`): USB devices from the app's own code (a
  hardware key, a lab instrument, a board): `list()`, `watch()` (the
  devices there, then each plugged in or out), `open(&Filter)` (vendor,
  product, serial), `Device::claim(n)`, and on the `Interface` bulk and
  interrupt `read` and `write`, `control_in` and `control_out`, each with
  its timeout. Async on aio's own runtime (any executor awaits it) and
  cancel-safe: a dropped or timed-out read leaves its transfer queued for
  the next read (no byte lost), a dropped write is cancelled. Errors by
  their kind (`NotConnected` unplugged, `BrokenPipe` a stall, `TimedOut`,
  `ResourceBusy`, …). Desktop through nusb (pure Rust over usbfs, WinUSB,
  IOKit: no libusb); Android through the USB host API (the user asked once
  per device, the shell's `Host.usbList`, `usbOpen`, `usbChanged`); the
  web: the same API, `Unsupported`. On Linux a refused open names the
  udev rule that allows it ([USB devices](docs/devices/usb.md)).
- `[capabilities] usb`: the devices `aio::hw` may see (`"2c97"` a vendor,
  `"1209:5342"` a product, `"*"` any); every other one is invisible, and
  opening it by its ids says the entry to add. `ax build --android`
  declares USB host (optional) and offers the APK for those devices
  (`res/xml/aio_usb.xml`); `ax build --deb` installs their udev rule
  (`/usr/lib/udev/rules.d/70-<app>.rules`).
- `aio::testing::usb`: fake USB devices for tests: declare descriptors
  (`Device::new(vendor, product).strings(..).interface(..)`), script
  answers (`.respond(|transfer, io| reply)`, `io.send(ep, bytes)`), plug
  and unplug at will (`plug`, `Plugged::unplug`, `send`, `transfers`).
  The app's code under test uses `aio::hw` unchanged; in the test world
  `aio::hw` never reaches the machine's devices.
- `aio::client!` also makes `prelude`, a module with its items (`part`,
  `Ui` that `act!` calls through, the cell's reader, `use_live`…) and the
  view API: another module of the crate (a page) needs one line,
  `use crate::prelude::*;`, where each page module failed with dozens of
  `cannot find function part` / `cannot find type Ui` errors until it
  found `use crate::*;`. `ax dev` and `ax lint` add that line to those
  errors as the fix, `ax create`'s template draws its buttons from a
  second module that uses it, and `ax add cell`'s file says it
  ([views](docs/ui/views.md#what-client-makes)).
- `ax lint` warns of a literal `data-t` equal to the id of a kit `Tab`
  the same component makes (`Tab::new("gpu", …)` beside a
  `Select { "data-t": "gpu" }`): a tab's id is its handle, so `ax trigger`
  and tests met two elements by one name, though `data-t` was written once.
- The guide says how to read a field that isn't `Copy` from a client's
  state (`todo().title.clone()`; why no getter is made) and how to keep
  app-lifetime state that isn't saved: a `Global` filled by
  `spawn_forever` + `off_thread`, read by a test with `ui.read(&GLOBAL)`
  ([views](docs/ui/views.md#app-lifetime-state-that-isnt-saved)); `ax
  agent ui` says both.
- `aio::secrets` in a page (`ax build --web`): the same `set`, `get`,
  `delete` and `set_biometric`, on web standards only. The first `set`
  makes the app's passkey; each call derives the secret's AES-GCM key from
  the passkey's PRF (WebAuthn's `prf` extension, user verification
  required) with HKDF in WebCrypto, and `localStorage` keeps only the
  ciphertext. A browser or passkey without PRF, or a page not on https or
  on an IP, is `Unsupported` saying so: nothing falls back to plain or a
  key kept beside it. Before, every call in a page was `Unsupported`. An
  app without `secrets` builds none of it
  ([keychain](docs/auth/keychain.md#the-web-a-passkey)).
- `aio::kit::CodeArea`: a code editor's light core (notes, dev tools,
  config editors, learning apps): a real `textarea` over a highlighted
  copy of its text in one scroller, line numbers, the app's highlighting
  (`spans`: runs of `(class, text)` per line; the kit has no grammars),
  line marks (`(line, class)`; `error`, `warning`, `current` have a
  look), `tab_size` (Tab indents to the next stop or every selected line,
  Shift+Tab outdents, in the page and undoable; Escape, then Tab, leaves),
  `wrap`, `onkeydown` (Ctrl+Enter), `onmounted`. IME-safe; labelled by a
  `Field`. Its sheet and script come with it: an app without one carries
  neither ([kit](docs/ui/kit.md#code)).
- A text field's selection, written as well as read: `MountedData::
  selection()`, `set_selection(TextSelection)` and `insert_text(text)`
  (the browser's own typing: `input` fires, Ctrl+Z undoes it), in bytes
  of the value as Rust indexes it, on the desktop, the web and Android;
  `aio_shell::page::selection`, `set_selection` and `insert_text` by
  selector, beside `caret` ([views](docs/ui/views.md#a-text-fields-selection)).
- `data-aio-prevent` on a field keeps the keys it names (Tab in a
  `textarea` that indents), even as a modal dialog's last control: a
  field's keys were always its own, so Tab left it whatever the view did.
- `aio::kit::Chart` (feature `draw`, as `Heatmap` and `Canvas`: an app
  that draws nothing compiles none of them, ~21 MB off its debug build):
  lines, bars and dots on linear, log or category axes as SVG, with ticks at round numbers, a legend for two series or
  more, the nearest point's values on hover and a description a screen
  reader hears; `Chart { series: vec![Series::line("load", points)] }` is
  a whole chart. A line of more points than its plot has pixel columns
  is thinned to each column's first, lowest, highest and last point
  ([drawing](docs/ui/drawing.md)).
- `aio::kit::Heatmap`: rows × cols of `f32` as colours (`Palette::Viridis`,
  `Magma`, `Cividis`, `CoolWarm` or stops), one canvas bitmap of a byte a
  cell, with labels, a colour key, the hovered value, `sel` and
  `onpick((row, col))` by click or keys.
- `aio::kit::Canvas` with `Draw`: a 2-D drawing made in Rust (rects,
  lines, paths, text, images, `Pixels`, transforms; colours may be
  tokens), painted in the page at its pixel ratio, again when the list,
  the size or the theme changes; `onpointer` in the drawing's
  coordinates, `onsize`. Its painter is a kit island an app that draws
  nothing doesn't build.
- Tokens `--aio-series-1` … `--aio-series-8` (the kit's sheet): a chart's
  series colours, light and dark.
- `aio::fmt::short`: a number in three significant digits, short (`1.5k`,
  `2.4M`, `0.001`, `1e-5`).

- `aio::kit::NavList` and `NavItem`: a sidebar's rail of pages, the
  current one `aria-current="page"` (marked by a bar and weight, not
  colour alone), one tab stop with ↑/↓, Home and End moving focus and
  Enter opening; Tab comes back to the item last left. 44 px tall under a
  coarse pointer ([kit](docs/ui/kit.md#tabs-menus-and-navigation)).
- `.aio-plain`: a button with no look (a sidebar entry, a list row), in
  the kit's sheet: with `theme = "full"` the look's button (centred,
  padded, shadowed, 44 px on a phone) no longer has to be undone property
  by property ([theming](docs/ui/theming.md#what-the-look-styles)).
- `Tabs { scroll: true }`: one row of tabs that scrolls sideways.
- `aio::capabilities::network()`: this process's `[capabilities] network`
  list, `None` when it is not held.
- `aio::http::content_name(name, bytes)`: a file's name by its content
  (`page.<16 hex>.js`). The web build names `page.js`, `start.js` and the
  splash so, and the shell serves a file whose name is its content's with
  `Cache-Control: public, max-age=31536000, immutable`: a navigation no
  longer revalidates them (a 304 each), and a streamed page's parts
  don't wait on `page.js`'s round trip to be parsed.
- `aio::config::Mode::has_window()`: whether an app of that mode opens a
  window (a server or a CLI doesn't), the one rule `ax dev`, `ax start`,
  `ax build` (`--smoke`, a bundled runtime) and the updater follow; each
  kept its own list before.
- `aio::secrets` (feature `secrets`): the OS's secret store, one API
  everywhere: `set(name, &bytes)`, `get(name)` (a `Secret`: wiped when
  dropped, never printed), `delete(name)`, async (the OS may ask the
  user). The Keychain on macOS; the Secret Service (GNOME
  Keyring, KWallet, KeePassXC) on Linux, through libsecret loaded at run
  time; DPAPI-sealed files on Windows; files sealed by a Keystore key on
  Android, and `set_biometric` there, opened only after the user's
  fingerprint or face. No crate added. Each home of the app has its own
  (a profile, a dev build, `--home`); the test world keeps them in its
  sandbox, never the OS's store. Where there is no store (the web, Linux
  with no Secret Service, a logon without the user's keys) each call is
  `Unsupported`, never a plain file
  ([the OS's secret store](docs/auth/keychain.md)).
- `[build.android] biometric`: the APK declares the fingerprint or face
  (`USE_BIOMETRIC`) for `aio::secrets::set_biometric`.
- A whole backup leaves out `data/secrets/` (sealed for this machine), and
  a restore keeps it as it is, as `sync.token`.

- `GuestEvent::LoadFailed { url, code, description }`: a `Browser`'s guest
  could not open an address (`did-fail-load`, its main frame; `-3`, a
  load given up for another, is none). It said nothing before: the panel
  stayed blank.
- `aio::kit::Guest`, a typed handle on a `Browser`'s guest by its element
  id: `load_url`, `url`, `reload`, `stop`, `go_back`, `go_forward`,
  `send_input(&GuestInput::Key(..) | Click(..))`.
- `TestUi::emit(t, &event)`: an event to island `t`'s `onevent` as if its
  script emitted it, so a test stands in for a `Browser`'s guest (a test
  page has no `<webview>`).
- `aio::log::parse_stamp`: an RFC 3339 time (as `aio::log::stamp` writes
  it, or with an offset) as ms since the epoch.
- `air::Prop::new(v)`: a constant prop.
- `air::GlobalMemo::read_untracked` and `with_untracked`, as `Memo` has.
- `[home] moved = [{ from, files }]`: an app's own older layout
  (`$XDG_DATA_HOME/<id>`, `~/…`) moved into its home once, before the
  store opens, on `aio::compat::scatter`'s safe move (never over a file
  there, a database with its `-wal`, `-shm` and `-journal` or not at all);
  only into the app's own home, never a profile's, an instance's or a
  test's. `aio::compat::scatter` (`moved`) is in every native build now,
  not only with feature `compat`.
- `aio::paths::user_home()` and `aio::paths::xdg_data_home()`: the
  person's folders, the sandbox's in a test; `ax lint` warns on
  `env::var("HOME")`, `"USERPROFILE"` and `"XDG_*_HOME"` in app code.
- Credits: `ax build` writes the credits of every crate the app links
  (name, version, licence, repository, licence texts; from cargo, no
  network, the same bytes for the same lock) and `aio::credits!()` builds
  them in, for an About; `None` in a build ax didn't make.
- `ax lint` points at a `target/` a plain `cargo` made beside ax's shared
  build folder, with its size and the fix.
- `aio::kit::use_global_keys(list)`: many global key bindings in one hook
  (hooks can't be called in a loop), such as `1`…`9` mapped to pages. A
  chord may be a `String` too.
- `aio::kit::toast_handle(text, tone, stay)`: a toast and its `Toast`, to
  dismiss it early.
- `KeyboardData::in_field()` (air): the key was pressed in a field that
  takes typing; `air::Raw::field` carries it from the page.
- `TestUi::prop(t, name)`: a property as a script reads it (`muted`,
  `volume`, `indeterminate`), where `attr` reads the attribute.
- `ax lint` warns on a DOM property no attribute sets and air doesn't set
  (`src_object`, `text_content`, `inner_text`, `scroll_top`,
  `scroll_left`): written as an attribute, it did nothing.
- `aio::testing::exclusive()`: the test world to one test at a time
  (`let _world = aio::testing::exclusive();`), for tests that share a
  world of the process (a demo world, a `static`), instead of a hand-made
  `static ONE: Mutex` in every test file. Dropped at once (`let _ = …`)
  it doesn't compile.
- `aio::ui::clock::{Instant, sleep}`, the views' clock, is public: a view's
  own countdown or debounce on it moves with `TestUi::advance`, where one
  read on `std::time::Instant` raced the machine under a loaded suite
  ([Waiting](docs/testing/ui.md#waiting)).
- `ax lint` (`render`): a literal `data-t` handle on two elements that
  show together (a branch's arms aside) is a warning.
- Deep links on every platform: `[app] schemes = ["notes"]`. An install
  registers them for this user (Linux: the menu entry's `MimeType=
  x-scheme-handler/…` and `xdg-mime default`; Windows: `HKCU\Software\
  Classes\<scheme>`, its command `"<exe>" -- "%1"`; macOS: the `.app`'s
  `CFBundleURLTypes`; Android: an intent filter each, beside
  `[build.android] schemes`), and its uninstall takes away the ones still
  its own (`uninstall.sh`, `ax remove`, `--uninstall`). The app hears each
  link through one door, `aio::ui::links()` (a `router!` goes there),
  whether the link started it or it was running: a later launch hands its
  link over (Linux, Windows), macOS's Apple event reaches the running
  `.app` (it pumps AppKit's events while it waits, AppKit loaded only for
  an app with schemes), Android's intent the open activity. Names are
  checked as the app builds (none of the system's: `http`, `https`,
  `file`, `aio`, `chrome`, `ms-*`…); a link is untrusted input, handed
  over as data, never run ([deep links](docs/clients/desktop.md#deep-links)).
  aio-config's `App` has the field `schemes`: a literal naming every
  field adds `schemes: vec![]` (or `..Default::default()`).
- `aio::kit::QrScanner`: the camera's picture and the text of each QR
  code in it (`onscan`), on the desktop, Android and in a browser. The
  browser's own reader where there is one (`BarcodeDetector`), else
  `aio::kit::decode_qr`, aio's own (versions 1 to 40, every level,
  turned, tilted, shaded, light on dark), on grey frames the page hands
  the app one at a time. Without a camera, or refused, it says why
  (`onstate`: `QrState`). An app that shows none builds none of it; one
  that does grows by about 70 KB in a web build (the reader 42 KB of it)
  ([kit](docs/ui/kit.md#qr-codes-from-the-camera)).
- `ax create <name> --template relay`: a server that makes a partner
  API's calls for the app's installs with the partner's key, which it
  reads from `RELAY_KEY` and nothing else holds. Only the calls it lists
  pass (method, path, query keys), each part an install fills in kept in
  its place; per-install and per-address limits a minute; it keeps
  nothing and logs nothing of a call. One binary, 5.5 MB on Linux
  ([relay](docs/examples/relay.md)).
- `Source::for_server_with(cfg, dirs, http)`: `for_server` serving the
  app's own routes too, without the sync client `for_app_with` holds.
- ax checks the disk of its build folder before `ax dev`, `start`,
  `build` and `run`: under 5 GB free it warns, under 1 GB it refuses, each
  time with what `ax prune --yes` (and `--days 0`) would free. A full disk
  showed only as cargo's "No space left on device" deep in a build.
- `ax prune` prunes ax's build folder too: each toolchain's profiles
  (`1.98.0/desktop-dev`, `1.98.0/wasm32-unknown-unknown/debug`) with their
  size; one unused `--days` (30) days goes, never one a cargo builds in
  (it holds cargo's lock). ax 0.2's old build folder is said with its size.
- `ax setup --build-cap 40G` (`off`): before each `ax dev`, `start` and
  `build`, the least recently used build profiles past the cap go (never
  one used today), each said.
- `ax apps` says each app's home size (`"bytes"` in `--json`).
- The template's `Cargo.toml` shows how to optimize a CPU-heavy crate of
  the app's own in debug builds (`[profile.dev.package.<crate>] opt-level
  = 3`, which every debug profile of ax inherits): unoptimized, it ran
  10-30x slower under `ax dev`.
- `ax expect-ui <app> <path> eq|contains <text>` and `present|absent
  [--wait s]`: what the running window shows asserted, and waited for, in
  `TestUi`'s words (`until_text`, `until_contains`), as `ax expect` does
  for a cell's state; exit 1 with what it shows. A result only a view
  holds (a `Global`) can be awaited without a sleep.
- `ax wait <app> --idle [--for ms] [--wait s]`: until the app has nothing
  in flight (an effect, a `blocking` or `off_thread` job, a commit its
  views aren't told of) and its window has been still for `--for` ms (no
  DOM change, no animation that ends running); exit 1 naming what is
  busy. `aio::effect::busy()` says what the app is still doing, and the
  window's door answers it (`Aio.busy`).
- aio-shell's `door` feature: the window's `ui` door alone (`dev` has it).
- A text in `rsx!` takes `format!`'s arguments after it:
  `span { "By threads ({} per SM)", g.threads_sm }`, as many as its
  `{}`s take (`{0}`, `{:.*}`, `{:1$}` counted as `format!` does), then
  named ones (`w = 2`); a `{x}` beside them still reads `x`. A value
  after a text with no `{}` says to put it in the string
  (`"{g.threads_sm}"`), where it said `expected a { … } block`.
- `air::Root::faults()`: what views did wrong that drawing went past (a
  list's repeated key), taken; `TestPage` and `TestUi` fail on them.

### Changed

- Internal: a synced copy's client (`Remote<T>`) is compiled once too, a
  typed shell over one type-erased client; its replay of waiting calls
  stays typed. No API change. With `aio/server` (a client-server app), the
  10-cell sample's crates build in 3.16 s (was 3.99 s) and its release
  binary is 7.47 MB (was 7.98 MB); the template: 2.20 s (was 2.46 s). A
  predicted call: 9.08 µs (was 9.21 µs).
- Internal: the runtime compiles its store, handle, sync server and boot
  once, not once per cell. `Store<T>`, `Handle<T>` and `Source<T>` are thin
  typed shells over one type-erased core (the state behind a trait
  object, the cell's constants and constructors in a table made once per
  cell type). The transaction and `db:` table code links only into apps
  with a cell that uses it. No API change (`scripts/api` unchanged).
  Measured back to back on one Linux x86_64 machine (`desktop-dev`
  profile, the app's crates rebuilt, median of 3; release binary):

  | app | clean build | after a cell method edit | release binary |
  |---|---|---|---|
  | `ax create` template (1 cell) | 1.10 → 0.76 s | 0.44 → 0.48 s | 5.18 → 5.22 MB (+0.9%) |
  | template + 9 cells (`ax add cell`) | 3.68 → 1.35 s | 0.74 → 0.54 s | 6.78 → 5.43 MB (−20%) |
  | `--template service` | 1.84 → 1.28 s | 0.61 → 0.53 s | 6.06 → 6.07 MB (+0.2%) |

  The 10-cell app's release build takes 21.0 s, down from 35.6 s. An
  `ax dev` hot-patch after a cell method edit takes 350 ms in the template
  (was 450-476 ms) and 673 ms in the 10-cell app (was 1730 ms); medians of
  6. Runtime (`rt_gate`, release, p10 over 10 interleaved runs): a call in
  memory takes 3.90 µs, against 3.94 µs before. A boot, a saved call and a
  call's accounting are unchanged.
- A web build is ~8 KB smaller (the template's: 449 KB, from 458 KB): its
  page scripts as its glue (no indentation or comment lines), the token
  sheet's comments left out, a declaration's last `;` dropped from the
  kit's sheet, no second JSON printer (an effect's key) and no standard
  library sort beside aio-rs's own (the page's saved state). A list's
  rows keep one hash table per key type, not two.
- ax reads and writes objects with object 0.39 (from 0.37): one hashbrown
  in the workspace, a crate fewer in ax's graph.
- **Breaking:** a module named `prelude` beside an `aio::client!(..)`
  call collides with the one it makes now: rename yours, or move the
  `client!` into a module of its own
  ([migration](docs/migration/0.4-to-0.5.md#views)).
- `ax lint`'s view checks (hooks, signal guards, `rsx!` markup) run only
  on crates that can hold views: those depending on aio-rs or air, by
  their own dependency, through `[workspace.dependencies]` or through a
  path crate that does. A library of the app with neither (a parser, an
  emulator) was told its token cursor's `self.peek()` was a signal
  borrowed across a `while let`. The guard finding says why it took the
  value for a signal, and how to mark one that isn't
  ([lint](docs/testing/lint.md#what-it-checks)).
- `ax agent`'s brief is checked against the guide: every example its UI
  section shows in backticks is in docs/agents.md's compiled doctest, and
  every one it refuses in a `compile_fail` block of it.
- `ax create` writes no `[app] maintainer` (it took git's `user.name` and
  `user.email` into `aio.toml`, a file the repo shares): the line is there
  commented out. `ax build --deb` asks for it before the build, and
  refuses a placeholder at a domain kept for examples (`example.org`,
  `.invalid`, as an older `ax create` wrote with no git identity).
- `Tabs` that don't fit wrap to another row, where a scrollbar showed
  under them; `scroll: true` keeps the old row.
- `ax start` builds the app with the window's door (aio-shell's `door`;
  local, in the user's private sockets folder): `ax shot`, `ax eval`, `ax
  surface`, `ax trigger` work on an app it started, as on `ax dev`'s,
  with no `--cdp` (said "start it with --cdp" of a dev build that had a
  window). An app on an aio-rs without the feature builds as before; a
  release build still opens no door, and the message says what to run:
  `ax restart <app>` in its workspace.
- A handle two showing elements share is refused naming the path of
  handles that names each alone (`<button> "Fleet" at side/fleet`), in
  `TestUi`, `ax trigger` and `ax expect-ui` alike.
- **Breaking: ax's plumbing is out of the API**: `aio_shell`'s `runtime`,
  `splash`, `place`, `prune`, `pidlock`, `macmove`, `oneclick`, `fuses`,
  `swap`, `switches`, `inspect` and `delta`, `html_open`, every
  `aio_shell::update` item but `cell` and `stub`, `instance::{hand_over,
  programs, quit_at, DEV_ARGS}`, `guest::preload_refusal` and
  `page::char_index` are `#[doc(hidden)]`: ax's, changed in any release.
  So are the macro-made constants of `aio::Cell` and `aio::CellData` but
  `ID`, `VERSION`, `METHODS`, `SIGNATURES`, `CLIENT`, `SCHEDULES`,
  `SERVER` and `TRANSIENT`, and their `advance`, `changed_fields`,
  `machine_errors`, `machine_ends`, `async_mode` and `redacts`. Code that
  named one still compiles; it may break in any release: ask for what it
  needs in an issue.
- **Breaking: `aio::auth::budget` is gone from the API** (the login
  doors' per-address budgets: the server's own), and `aio::cost` (what
  `ax cost` reads) is `#[doc(hidden)]`.
- **Breaking: every time in `aio.toml` is a span**, one parser
  (`aio::config::span_ms`) for all of them and for `#[every]`, `#[ttl]`
  and `#[long]`, with `ms` as a unit now (`"250ms"`): `[data] coalesce`,
  `[server.limits] sync_interval`, `[build.splash] min`, `max` and `fade`,
  `[perf] method`, `effect`, `call_ceiling`, `methods` and `effects`, and
  `[log] heartbeat` (or `"off"`). The old `coalesce_ms`, `sync_interval_ms`,
  `min_ms`, `max_ms` and `fade_ms` keys and bare numbers (ms; seconds for
  `heartbeat`) still read; `#[ttl("1m")]` and `#[long("2m")]` join
  `#[ttl(60000)]`. In Rust the fields are `Duration`s: `Data::coalesce`,
  `Limits::sync_interval`, `Splash::{min, max, fade}`, `perf::Budgets`'
  five and `Log::heartbeat` (`Option`): write
  `Duration::from_millis(n)` where a number was. A span under a second is
  refused where a second was the least before (`[history] keep`,
  `[data] backup_every`, `[updates] every`…).
- **Breaking: `[vitals]` times are spans too** (`frozen = "2s"`; a number
  is ms, as before): `render`, `transport` and `loop`. `[vitals.queue]`
  stays a count of effects waiting, its own type now: `aio::vitals::Tier`'s
  fields are `Duration`s (`grade` still takes ms), `Vitals::queue` is an
  `aio::vitals::Counts`.
- **Breaking: `TestCells` takes `Duration`s**, as `TestUi` does:
  `advance(d)`, `settle_for(d)` and `budget::<C>(method, d)` (were ms):
  `t.advance(Duration::from_secs(60))`. A step back is `rewind(d)`
  (was `advance(-ms)`).
- **Breaking: `Rejected::code()` is gone**: the field says the same
  (`e.code`, as `e.why`): `e.code() == Some(Code::X)` is
  `e.code == Some(Code::X)`.
- **Breaking: no name means two things in one app's scope**: with
  `aio::prelude::*` and `aio::ui::prelude::*` both in, `Code` and `Effect`
  were ambiguous (an error where named). The view prelude's key code is
  `KeyCode` (`e.code() == KeyCode::KeyA`), and air's `Effect` handle
  stays out of it (`aio::ui::Effect`): `Code` and `Effect` are the cell's.
  `aio::report::Code` is `aio::report::Problem` (`Problem::of(kind)`,
  `Diagnostic::problem()`), so `Code` is only a refusal's wire code;
  `aio::ui::Tab` is `aio::ui::BrowserTab` and `aio::http::Tab`
  `aio::http::TabWire`, so `Tab` is only the kit's tab.
- **Breaking: `MountedData::scroll_to` takes a `ScrollBehavior`**, as
  `scroll` does, not a `bool`: `scroll_to(ScrollBehavior::Smooth)` for
  `scroll_to(true)`, `ScrollBehavior::Instant` for `false`.
- **Breaking: `GuestEvent` is `#[non_exhaustive]`**: each release gave
  guests more to say (`LoadFailed` in this one), and each broke a `match`
  over them; one ends with `_ => {}` now and no new kind breaks it.
- **Breaking:** aio-config's `App` has `schemes` (deep links, above): a
  literal naming every field adds `schemes: vec![]`. The config structs
  stay exhaustive, built with `..Default::default()`, which no new key
  breaks: `#[non_exhaustive]` would forbid that literal outside aio-rs,
  and `aio::config!()` writes the config as one in the app's crate.
- A commit runs statements prepared once per connection, where it
  prepared four or more each time: a call in memory takes about half the
  time (7 -> 3.6 µs, release), a saved one a fifth less (13 -> 10 µs).
- **Breaking:** `[build] budget_mb` takes a fraction (`14.5`) or a size
  as `[budgets]` writes one (`"14.5MB"`): `Build::budget_mb` is
  `Option<f64>`.
- **Breaking: `toast`, `toast_for` and `toast_view` return `()`**: a toast
  is a statement, so a match arm needs no `_ =`. The handle comes from
  `toast_handle`.
- **Breaking: the kit theme's page shell is opt-in**: `class="container"`
  on `<main>` (or any box) makes the centred, padded column a bare
  `<main>` was; on a `<header>` or `<footer>`, the full-bleed bar lined up
  with it that a top-level header or footer was. A bare `<main>` is the
  app's to lay out (a sidebar grid needed `max-width: none; margin: 0`).
  The `ax create` templates write the class.
- **Breaking: `GuestEvent::Navigated` has `in_page`**: `true` when the same
  document moved (a hash, `pushState`), `false` for a new document, a
  reload of the same address too, so an app drops what the last document
  was given (a pending approval) on exactly that. A pattern naming every
  field adds `in_page` (or `..`).
- `Browser` brings its own look (its guest fills its box) without the
  kit's sheet: a page without it no longer warns that `aio-browser` is
  unstyled. Any rule of the app's wins over it, as before.
- **Breaking: `TestUi` refuses a `data-t` handle two showing elements
  share**, naming both and the path that names each (`2 elements have
  data-t="fleet": <button> "Fleet" at side/fleet, <table> "gpu 1" (no
  path of handles names it)`), where it read the first: name one
  inside another (`side/fleet`) or give each its own. A hidden one doesn't
  count while one shows; `count`, `present` and `handles` are as before.
- In the test world, `aio::process::Command` refuses a program that
  raises privileges (`pkexec`, `sudo`, `doas`, `su`): a test's click
  never runs a root helper. The testing guide names
  `aio::paths::in_sandbox()` as the guard for processes and host writes.
- **Breaking: `aio::update` fails with `UpdateError`**, not `String`
  (`#[non_exhaustive]`: `BadSignature`, `UntrustedKey`, `Refused`,
  `Http { status, .. }`, `NoPatch`, `KeyFormat`, `Io`, …), each one's text
  as before. `check`, `check_served`, `follow`, `patch_for`, `sign`,
  `sign_with`, `sign_patches`, `roster`, `keygen`, `public_key`,
  `ssh_fingerprint`, `allowed_signers`, `git_ref_commit`, `local_data` and
  `Runtime::{check, apply}` return it. An app's own `Runtime` returns
  `UpdateError::Other(why)` (an `io::Error` converts with `?`); a caller
  that wants the old text writes `.map_err(|e| e.to_string())`. A veto
  (`can_apply`, `veto`) is still the app's own `String`.
- **Breaking: `aio::http::CookieOpts::expires` is a `SystemTime`**, not
  chrono's `DateTime<Utc>`; **`aio::cron::Cron::next_in` is gone** (chrono's
  `TimeZone` in its signature): `Cron::next` follows `cron::set_local`.
- `ax shot` puts every CSS transition and animation that ends at its end
  before the shot (an endless one stays where it is): an entrance's
  opacity half-way left whole pages dim in a shot.
- Every crate declares `rust-version = "1.98"`, the toolchain
  `rust-toolchain.toml` pins (`./ci.sh` keeps them the same).
- Every `unsafe` block says why it is sound (`// SAFETY:`), and clippy's
  `undocumented_unsafe_blocks` keeps it so (`[workspace.lints]`).
- `#[component]` and `#[derive(Props)]` point their misuse errors at the
  token at fault, not the whole item; `#[methods]` on a type without a
  name is an error, never a panic in the macro.
- **Breaking: `air::Prop<T>` is `Copy` for every `T`**, as a signal is:
  one prop goes into two `move` closures with no `memo(move || p.get())`
  first. A constant's value is held by the view that gave it (as a live
  prop's memo is), so its variants `Const` and `Live` are private:
  `Prop::new(v)` or `v.into()` makes a constant, `Prop::from(memo)` a live one.
- `act!(method(args))` needs only the client's `Ui` in scope, no
  `<Cell>Calls` import: it calls through the cell's typed calls, which
  `#[methods]` also makes as a type of their own.
- A store's checkpoints (its WAL copied into the file: two disk syncs)
  run on a thread of the file's own, not in the call that passed 1000
  WAL pages: before, one call in ~150 waited 10-40 ms on the disk, and
  the views with it. 5000 calls in a row: 32 such waits, 300 ms in all,
  mean 75 µs a call, before; 5 waits, 40-50 ms, mean 24 µs after. At one
  call per 2 ms: 20 waits (270 ms, the longest 38 ms) before; 4 (24 ms,
  the longest 9 ms) after.
- `Source::open` and `Source::open_aio` take any path (`impl
  AsRef<Path>`), as `Handle::open` and `Store::open` do:
  `Source::open("state.db")`.
- `aio::feedback::cell()` opens the `feedback` cell on its first ask
  (once `aio::boot` has set up reports), no longer at boot: an app that
  never asks (a service) carries none of it. `open()` gives the one open.
- Smaller binaries: a link's session, the local door's operator asks, the
  HTTP fallback and JSON objects' builders are made once, not once per
  served cell or per call site. With the lazy `feedback` cell, the
  template service (`[updates]` on) is 6,994,136 -> 6,680,280 bytes.
- Disposing a probe (a prop worked out at mount, a server render's hole)
  skips the owner walk: mounting rows with props is a little faster.

### Fixed

- A state slow to copy is copied ahead (on a thread of its own) only
  while copies stay slow: 3 of the last 8 at 250 µs or more, and no more
  once 8 in a row were fast. One copy of 250 µs turned it on for good: on
  a busy machine a single preempted copy did, and every later call then
  handed its copy to that thread and woke it, 5-40% on a call's cost.
- A dev build no longer says, in every new app, that a view's body
  "reads all of" its cell once, at the `client!` line: that was Redux
  DevTools' own read of the cell as it mounts. A view's own whole read is
  still said.
- A second `ax add server` left a launcher line `cargo fmt` rewraps, so
  the app's `ax check` failed its format step: each module's functions
  are now served through a `let http = <name>::http(..);` line of their
  own before the source.
- `ax add <app> page core` (or `std`, `alloc`, `proc_macro`, `test`) is
  refused: its crate took the name of one of Rust's own, which it hid
  from the app.
- A dev build's Redux DevTools lost the calls made while its bridge
  connected: a cell's instance began recording only once the page
  answered (up to 250 ms after the first frame, plus an eval's round
  trip), so a first click was folded into the start state and its
  action dropped (`init {n: 1}`, then only the second click). The cells
  live as it mounts get their instance at once, its history starts from
  the state it mounts with, and the commits made while the page
  connects are kept and told in order.
- `ax start` on a nested display (`--display isolated`, or no terminal)
  removed the display's access cookie once the window was up: Chromium's
  GPU process connects after that, was refused ("Authorization required,
  but no authorization protocol specified"), failed its ANGLE/EGL start
  and was restarted again and again, flooding the app's log and leaving
  the window without its GPU process. Removed before any client had
  connected (an app with no window), the X server never read it and let
  every local account in. The cookie is kept in the app's
  `logs/display.auth` (private; replaced at its next start).
- The vitals render probe counted a slow paint under software rendering
  (no GPU: SwiftShader on a nested display, llvmpipe in a VM) as the app's:
  a render warning and a "1 problem" badge. It is said once at info,
  labelled "software rendering", and never graded.
- Two rows of a `for` with one key no longer panic the window dead (in
  every build, with no place of the app's): the window draws every row,
  the second keyed by its repeat, and says once, through the log and
  the problem bus (`ui:duplicate-key`), the component and the `for`'s
  `file:line:col`. A test (`TestUi`, `TestPage`) fails with that message
  in every build (before: in a debug build only). A server render draws
  every row too.
- A borrow error in an `rsx!` hole (`E0716` for a temporary a view keeps,
  `E0597` for a local a handler borrows) is said at the hole, not over
  the whole `rsx!`: the code the macro makes for a hole carries its
  place. The views guide's Common mistakes shows the three shapes and
  their fix.
- A saved copy that couldn't be read for a moment (Windows' sharing
  violation while another program held it, a refused permission, a disk
  error) was taken as damaged: moved aside as `copy.unreadable-<ms>` and
  the copy started over, the calls made offline in it no longer shown or
  sent. Only damaged content is moved aside now; a file that can't be
  read is tried again for 315 ms, then the open fails naming it, and the
  file stays as it was.
- A scheme an update added to `[app] schemes` was never registered on
  Linux and Windows (only an install registers, and an update swaps the
  program in place): its links didn't open the app. An installed app now
  sets what differs at each start, in the background: its menu entry's
  `MimeType` and `xdg-mime` handlers (Linux), a handler that is missing or
  this app's at another path (Windows; another app's stays).
- `ax agent` said views have no `if let` or `match` nodes, so agents
  wrote `{x.map(|e| rsx! {..})}` holes instead; both are markup, and the
  brief shows them. Its other stale lines too: `{xs.map(|x| rsx! {..})}`
  given as keyed rows (it doesn't compile, and such a hole keys nothing),
  a prop following state only as a `Signal`, `Part` or `Prop` (plain
  props follow since this release), `h.done(x)` as an effect's answer
  (a method call is), `cx.at` and `cx.backoff`'s arguments, a `VList`
  (`VirtualList`), `use_css!(false, ..)` for the template's
  `aio::ui::scheme()`, `ax setup` fetching dx, a pipe getting JSON from
  every verb, the `cli` mode, the `secrets` and `updates` features,
  `#[cell(id)]`, `Code` in `aio::prelude`, `TestCells::advance` taking a
  `Duration`, and `TestUi` refusing a handle two elements share.
- `ax lint` took any argument-less `.peek()` for a signal's guard (aio-rs
  0.1's Dioxus signals; air's have none), and `self.read()` (the type's
  own method) too.
- `ax lint`'s fix for a `for` over a block was a `{items.iter().map(..)}`
  hole, which doesn't compile; it says to key a row component now.
  docs/testing/lint.md listed the finding as a warning: it is an error.
- The web build's page kept no key an element names in
  `data-aio-prevent` (arrows scrolled the page, Tab left a list) and
  scrolled no `data-aio-reveal` row into view: its page scripts left both
  out. They are the window's now.
- A constant `value` on a `textarea` or a `select` (`textarea { value:
  "hi" }`) showed nothing: it was written as the attribute, which neither
  shows. It is set as the property, as a changing one was.
- With `theme = "full"` the look's button reached the kit's quiet ones:
  a `Menu`'s items were centred and shadowed, tabs had a shadow, rounded
  corners and a press nudge. They start from `.aio-plain` now.
- `ax logs --text` (and `--quiet`) were refused (`no flag --text`): the
  verb read its flags again past the gate every verb shares; `ax help
  <verb> --json` read `--json` as a verb. A test runs each verb's parser
  with `--json` and `--text`; `ax help dev` says that its flags after
  `<app>`, `--json` too, go to the app.
- `ax expect … --wait -1` (or `inf`, `1e30`) panicked; it is bad usage
  now (exit 2).
- A `TestUi` step waits for the files its event reads: a form's submit
  read its files as the event went out, and a click that submitted it
  could end before they were read (the submit unheard on a loaded
  machine). `pick_files` waited for its own; every settle does now.
- `TestBrowser` and `TestUi`'s runtime start with
  `--disable-renderer-backgrounding`, `--disable-background-timer-throttling`
  and `--disable-backgrounding-occluded-windows`, as test browsers do: a
  hidden or minimized test page kept its full priority only by chance (on
  macOS a loaded runner starved one past a DevTools call's wait).
- Web: a twin tab could show a call twice and keep it queued twice. It
  took the call from a storage event that came late (after the server
  had applied the call, which the twin saw only as a change), and the tab
  that made the call wrote it back to storage once it was applied
  (applied seen in the change, answer still to come). Offline before its
  own send was answered, the twin then stored it beside the next call. A
  tab now reads the document as it is when a twin writes, writes a call
  it saw applied or answered at once, and the document names the calls
  answered lately (`Doc::done`), which no tab takes or keeps again.
  **Breaking:** `aio::web::storage::Doc` has a field `done`.

- A start removes the temp files a crash left mid-write in the app's data
  folder (`.<name>.<id>.tmp`, those over a minute old): only a store's
  open did, beside its own file, so an app with no saved cell (or
  `[data] store` elsewhere) kept them.
- Android: a new private file (`aio::paths::write_private`: the sync
  token, paired keys) and a blob's name are put in place whole, by a
  rename that never replaces a file (`renameat2(RENAME_NOREPLACE)`), where
  the app's sandbox refuses the hard link: they were written in place,
  and a crash mid-write left part of one.
- The desktop window keeps the app's cookies: Chromium keeps none for
  `aio://`, so the HttpOnly session cookie a sign-in route sets
  (`[accounts] cookie = true`) was dropped and the window was never signed
  in by it. The shell keeps them in the window's cookie store (on disk,
  until they expire) and sends them with each request to the app's
  routes, by path; the page's script still never sees an HttpOnly one.
- A later launch of an app shown in the browser (`[app] ui = "browser"`)
  opens its page again (it got "ok" and nothing showed); one of an app
  served only (`mode = "server"`) says it is already running, where it
  serves and how to stop it, where it ended silently.
- A launch's text after a bare `--` is never one of aio's flags
  (`--takeover`, `--home`, `--quit`, `--route`…): `aio::paths::Ask`,
  `Ask::app_args` (it hands the rest over as given), `--route` and
  `--quit` stop there, as `[app] flags`' check already did. A link the OS
  hands over (Windows: after `--`) can't smuggle one in.
- Links that come while nothing listens (`aio::ui::links`) are held up to
  the newest 16, where every one was kept.
- `ax lint` checks the closures a cell method runs (`.map(|_|
  rand::random())`, one it keeps and calls) for the clock, randomness and
  I/O: it skipped every closure. A closure handed to `Effect::new` (there,
  or kept in a name the method only hands to it) and an `async` block are
  still the effect's.
- `ax dev`: an app that exits 0 on its own (a command-line tool done)
  "finished; a save runs it again", where it said "waiting: save a fix".
- `ax dev`'s `[aio] boot: … settings in the log` line is said once the
  boot report ends: it waited for the app's next line, so it came after a
  hot patch or at stop. `aio::boot::say` writes its rows in one write
  (`aio::boot::said`, added, the lines).
- `[app] version` is checked as `aio.toml` is read (`aio::config!()`,
  `ax config`, `ax dev`, `ax test`, the app's start): `version =
  "banana"` passed everything but `ax build`. Its form lives in
  `aio_config::version` (`declared`), which `ax build` reads too.
- `ax release` reads the app's `aio.toml` and checks its signing key
  before the release build: a missing key, or one `[updates] keys` doesn't
  trust, failed only after the build. `--unsigned` makes one key for all
  the platforms of a run.
- `ax status --json` prints ax's one object (`{"ok":…,"value":[…]}`,
  with `error` and `exit` when an app isn't started), as every verb does:
  it printed a bare list, and an unknown app as text on stderr.
- `ax` exits 2 for a wrong command line also when the verb finds it as it
  runs (`--last abc`, `--css sass`, an unknown `--template`, a bad
  `--wait`, `--window`, `--port`, flags that don't go together): it
  exited 1, as for a failure, where the docs say 2.
- A failed `TestUi` step (`click`, `text`, `press`, `eval`, a wait, …),
  `TestCells::settle`, `settle_for`, `advance`, `reset` and
  `aio::testing::expect` point at the test's line: the panic named a line
  in aio's own code.
- A `TestUi` wait that timed out named no component still rendering when
  one step of the wait took longer than its last half second (a slow
  machine): the components are now taken as each step begins, so the
  last step is always in what it names.
- A saved copy that was online, its last handle dropped, wrote its last
  save only once its link had closed (up to half a second later, in the
  background): a reopen or a read of the file right after could miss it.
  The drop writes it before it ends, as an offline copy's did.

- A second launch's arguments reach the app however long its start
  takes: the running instance takes launches from `aio_shell::start` on
  (it did from its window's start, after the app's own setup: past a
  launch's 30 s wait, the launch failed), and one taken before the app
  listens is kept for `aio_shell::launches()`'s first listener (the last
  16; it was dropped: a first start downloading Electron lost every file
  opened meanwhile). An app shown in the browser or served only takes
  them too.
- A desktop notification is held for its click until it is clicked,
  closed or failed, the last 64 at most: Windows may never say `close`
  for one moved to the Action Center, so every one shown stayed in the
  runtime's memory for good.
- A page's synced copy no longer serialises its whole view and writes
  the browser's storage on every patch: a call made is kept at once, the
  server's patches at most every 250 ms (a burst is one write) and as
  the page hides or closes, so nothing is lost on close.

- A cron line with a `*`-led day step beside another given day field
  (`0 0 */2 * 1`) is said once in the log, as aio said it: here either
  day field matching is enough, where Vixie cron needs both.

- `health.json` is replaced whole every 10 s without two disk syncs each
  time (disk wear, a laptop's or phone's disk woken): a status lost to
  a power cut is harmless.

- `data/sync.token`: two processes starting at once (an app and `ax`)
  no longer fail with "already exists": the second reads the key the
  first made (it could also read it half-written, call it empty and
  make another). A key file that isn't text says so and what to do,
  where it said "already exists". `aio::paths::write_private` writes a
  file whole (a temp file linked in), never seen part-written.

- Blobs: a blob's name file (`<id>.json`) is written whole to a temp
  file, synced, and linked in: a crash (or a full disk) between its
  creation and its write left it empty, and the blob's name was lost for
  good (where there are no hard links, Android's app sandbox, it is made
  in place as before).

- `aio::peer::blob(link, id, start, end)` returns bytes `start..end` only:
  a server that ignored the range (from 0) or sent more than asked had
  its whole answer read into memory and returned.

- `aio::process`: a `Child` waited for and dropped later signalled its
  process group by the program's pid after the program was reaped: by
  then a process that took the pid over (and led a group of its own, as
  a shell's job does) got the SIGTERM and SIGKILL. The program is now
  reaped only after its group's last signal.

- A cell's diagnostic (a refused reaction, a timed-out effect, a refused
  `#[on_stop]`, a cell disabled after failures) sometimes came without
  its cell's name and state: when another thread was showing a commit of
  that cell at that moment, the state wasn't read. It now always is.

- An async call whose effect panicked was sometimes answered "ended
  before it answered" (`DISPATCH_ABORTED`) instead of "its effect
  panicked" (`EFFECT_ERROR`): when the effect panicked before the call
  itself had finished on its own thread, that thread decided the answer.
  The panic now decides it, whichever goes last.

- A macro call written as a node in `rsx!` (`0 => rsx! { p {} }` in a
  `match` arm, `format! { … }`) was read as a component named `rsx!`, and
  rustc said "expected one of `(`, `[`, or `{`" at the whole `rsx!`. It
  is an error at the macro's name now, with the way to write it.
- An element given two handlers for one event (`h(..).on("click", a)
  .on("click", b)`) ran only the first; it runs each, in order, as the
  DOM does.
- `h(tag)` with more than 65 535 children (`.children(rows)` of a big
  file) wrote a template the page misread (`air: unknown edit`); it says
  what to do instead now: one child of views, or a `VirtualList`.
- A `Breadcrumb` crumb with an `href` and no `onclick` was a dead link:
  it always had a click handler (one that did nothing), so the page kept
  the click. It has none now and the page follows it.
- A link in a box that hears clicks never followed: the page kept every
  click on a link that any handler on its way up heard, so under
  `GlobalKeys` (its root hears clicks) no `a { href }` worked, the kit's
  `target: "_blank"` links (Markdown's, `SignIn`'s, the router's external
  `Link`) neither. Only a link whose own handler (or one inside it) hears
  the click is the app's to follow now.
- A hole or effect that reads a signal and a memo of it (`"{n} {label}"`,
  `label` a memo of `n`) ran twice per write: once for the signal, again
  for the memo's new value, which its first run had read already. A run
  told before it ran again is skipped.
- A hole, memo or effect that reads many signals re-ran in time
  quadratic in them: each read looked through the reads before it
  (16 000 signals, a release build: 25 ms a re-run, 0.3 ms now). A read
  in the same run is told by the signal's last reader.
- `rsx!`'s error for a `for` whose row has no `key:` pointed at the whole
  `rsx!`; it points at the `for` now, and says that a row starting with
  an `if`, a `match` or text goes in an element that has the key.
- `VirtualList` given a `scroll_to` at mount opened at the top: the
  scroll waited for the list's element, which came after it looked, and
  never looked again.
- `selector` kept a signal for every key ever asked until its owner
  ended: rows whose keys come and go (a feed, a paged list) grew it
  without end. Keys no row reads now go as the count doubles. And
  `sel.is(k)` in the batch that moved the selection (a handler) answered
  for the old key.
- A component's handlers piled up state for the component's life on
  every event: each `async` handler (and each `spawn` in one) left a
  cleanup behind, and each page script (`eval`, and `MountedData`'s
  `set_focus`, `scroll_to`, `get_client_rect`) left its entry and a
  cleanup, its answer read or not (a flip `TransitionGroup` measured every
  row on every change). An owner now ends its tasks and scripts with one
  cleanup, and a script goes with the last handle on it.
- A large frame from the app (a big first render, an image as a `data:`
  URL) held the window's runtime: it joined the frame's reads again at
  every read, so 16 MB copied 2 GB and froze every window 0.6 s, 64 MB
  8 s. Each frame is joined once, as is a long control line (an
  animated icon), which was split again at every read.
- `desktop::tooltip` called before the window was up (in `main`, at
  start) was lost: the tray kept its declared tooltip. The runtime gets
  it when it connects and the tray shows it when it is made; an icon set
  while the runtime connects is no longer lost either.
- A character the app's control line to the window split across two
  reads (lines queued up, or a long one) arrived as two replacement
  characters: a notice's title, a dialog's title or start folder, a tray
  tooltip. The runtime reads the line as UTF-8 text whole.
- Windows: a launch (or `ax stop`, `--quit`, `--takeover`) that reached
  the running app just as another connected failed at once, `All pipe
  instances are busy`, as if the app were not answering: it waits for the
  pipe's next instance, as the async connect did.
- A launch that connected to the running app and never sent its line (a
  frozen process) held up every later launch and `ax stop` on Windows:
  each hand-over is read on its own.
- A second launch while the app was starting (its lock taken, its door
  for launches not open yet: a double click, two files opened at once)
  waited 30 s and failed, its arguments lost. It is handed over once the
  door opens.
- A dialog (`page::pick`, `pick_many`, `save`), `open_window` or
  `clear_partition` still open when the window's runtime went (a
  `keep_server` app's window closed or crashed) waited for ever, and a
  dialog held the clocks of the server fn calls in flight for ever: each
  fails now, `the window closed before …`.
- Each published aio-rs crate carries its MIT licence text (`LICENSE`),
  so an app's credits (`aio::credits!()`) and the crates' packages
  include it, not only the licence's name.

- A window with a tray died at start on Linux with no display (none set,
  or the runtime's headless one: `ax build --smoke` without Xvfb): GTK
  ended the runtime on the tray, so the window never came. It now opens
  without the tray, and the log says so once.
- `ax setup --check` names Xvfb for `ax build --smoke` also when Xephyr
  is here: without Xvfb the smoke runs on the runtime's headless display,
  unlike a user's (no tray).
- A `format!` inside an `rsx!` hole or handler whose string reads a name a
  `let` in that same hole bound (`{ let fee = 3; format!("{n}{fee}") }`)
  failed with E0425 pointing at the whole `rsx!`: the hole tried to clone
  `fee` in from outside. A format string's `{name}`s follow the same rules
  as the hole's other names now.
- aio's scattered-layout move (`compat`) found `$XDG_DATA_HOME` in the
  person's environment in a test too; it asks `aio::paths::xdg_data_home()`.
- A database's `-journal` (a rollback journal) moves with it in
  `aio::compat::scatter`, as its `-wal` and `-shm` do.
- Global key bindings fired while typing in a plain `input` (typing
  "Night 2" fired the `2` and `space` bindings): a field was told apart
  only by `aio::kit::field_key` in its `onkeydown`. The page now tells it
  from the key's target (a text `input`, `textarea`, `select`,
  `contenteditable`; not a checkbox or a button), as aio did; `field_key`
  stays for an element that types though it is no field. A key typed in
  a kit field now reaches `use_window_event`, as one typed in a plain
  field did.
- The vitals render probe graded a display's wait for its next frame as
  the app's: a nested or virtual display (`ax start --cdp`), or a window
  behind others, draws about once a second, so an update "took ~1000 ms
  to paint", a render warning and a "1 problem" badge in every shot. An
  update is now timed from when its frame began, when that is later: a
  script or a layout that holds the page still counts in full.
- An event that doesn't bubble reached no handler unless air listed it:
  a media element's (`onloadeddata`, `onplay`, `ontimeupdate`, …),
  `ontoggle`, `oncancel`, `onclose`, `oninvalid`, `onscrollend` never ran.
  air now listens in the capture phase too and asks the event whether it
  bubbles; a test drives every event a handler takes through the page.
- `muted` set by a view was the element's `defaultMuted` alone (sound
  played), and `volume`, `current_time`, `playback_rate` and a constant
  `indeterminate` did nothing: they are set as properties (an element
  without one, a custom element, takes the attribute). The server's paint
  writes `muted`, and hydration hands them to the painted node.
- A synced copy showed its own call twice for a moment: the server sends
  a call's change, then its reply, and in between the copy replayed the
  call on a state that already had it (a list showed 1, 2, 1). The change
  that names the call now ends its prediction.
- `aio::testing::TestBrowser` (a web build's tests) had no WebGL: it
  started Chromium with `--disable-gpu`; it draws WebGL on the CPU
  (SwiftShader) now, as `TestUi`'s window does.
- `TestUi` had no WebGL on macOS: the runtime's SwiftShader makes no
  context there; a Mac's test window draws WebGL with ANGLE's Metal.
- A `TestUi` test typing into a field could hang (`the test browser did
  not answer in 30s`): each test page spellchecked, fetching its
  dictionary from the internet past the network rule, and one that landed
  as a word was typed hung the page. The test browser spellchecks nothing
  now and fetches no dictionary.
- A `TestUi` wait that times out (`until…`, `expect_cell`) and `the
  views and their page never settle` name the components still rendering
  (`still rendering: Gallery/Thumb`), such as one that remounts on its own
  success.
- A view that remounts on its own task's end or its own `onmounted`, on
  and on, hung its window (and a `TestUi` test) inside air: air now fails
  as it does for an effect loop, naming the components (`air: tasks still
  making each other ready after 10000 rounds … still running: Thumb`,
  `air: views still drawn again after 1000 rounds … still mounting: Thumb`).
- `ax agent`'s guide and the migration guide named Dioxus's `.peek()`;
  air's is `.read_untracked()` / `.get_untracked()` (no trait to import).
- A memo of a memo could still glitch: an effect older than the outer
  memo, reading it and a signal the inner one follows, ran once with the
  outer memo's old value and once more with the new one. A read now
  first makes each memo it depends on that waits, however deep.
- A whole backup (`ax backup`, `backup_every`) of a data dir holding a
  file over 1 GB failed with "string or blob too big": SQLite holds at
  most 1e9 bytes in one value. A file is now kept in 256 MB parts, read
  and restored a part at a time instead of whole in memory, and a
  restored store no longer keeps the files' space. A backup holding a
  file over 256 MB needs this version to restore.
- `db::Select` put table and column names into its statement unquoted,
  so a plain name that is also an SQL keyword (`order`, `group`,
  `limit`) made a syntax error. Every name is quoted now.
- The vitals hint for a backed-up effect queue missed a queue of exactly
  the frozen threshold (1000 by default), which is already graded frozen.
- A span in `aio.toml` too long to count (`keep = "213503982334602d"`)
  overflowed: a panic in a debug build (the build's config check), and
  in a release build a wrapped value (some hours) taken silently. It is
  an error.
- Problem reports took two problems alike in their first 200 characters
  as one: the same long panic text at two places (where it was comes
  after the text) was reported once, the second place never. A problem
  is the same only when its whole message is.
- `db.execute("SAVEPOINT …")` (or `db.query`) outside a transaction was
  run, and SQLite takes it there as a BEGIN: the next callers' writes
  were acknowledged but held uncommitted in it, a `ROLLBACK TO` undid
  them, and `db.transaction` failed. A statement that leaves a
  transaction open outside one is rolled back and refused; nested in
  `db.transaction`, a savepoint is fine.
- One line on stderr that wasn't UTF-8 (a child process's, a C
  library's) ended the log copier: nothing more reached `app.log` or the
  terminal, and the next write to stderr panicked (then aborted in the
  panic hook). Such a line is logged as best it reads, and the copier
  goes on.
- An empty `data/sync.token` (a write cut short by a crash, a file
  blanked by hand) was taken as the app key: the empty key, which a
  request shows by `?token=` or an empty bearer, so anyone reaching the
  app was let in. An empty file gets a new random key.
- `Command::run` with a timeout dropped what the program wrote when the
  clock ran out while its output was still being read (the program had
  exited; a child of its own still held its stdout): `stdout` came back
  empty. What it wrote is kept, as the docs say.
- `[server] local_peers = false` was ignored by an app whose store is in
  memory (`[data] persist = false`, `--no-persist`): a release build
  opened its local door all the same, and this user's other processes
  could reach it. It opens none, as with a store on disk.
- A multiplexed socket whose session ended (signed out, revoked, a token
  that no longer resolves) kept the client slots its links beyond the
  first had taken: each such sign-out of a client with several cells
  open leaked them, until the server turned everyone away. They are given
  back however the socket ends.
- A multiplexed socket's frame with a non-ASCII character after its
  channel number (`1é`) panicked the server's task for that socket
  instead of being refused, and the client slots it held were never given
  back: enough such frames from any admitted client and the server turned
  everyone away ("too many clients"). It is not a frame.
- A transaction with `conflict = "warn"` that lengthened a text (256
  bytes or more) committed only its tail: when another call had changed
  that text meanwhile, the result was the other call's text with this
  one's tail glued on, neither value, though the warning says it commits
  over the other write. It sets the text as written.
- `lifecycle::terminate`, `alive` and `wait_gone` took pid 0 as a
  process, but to `kill` it is the caller's own process group: a
  `"pid": 0` in a damaged `health.json` made `ax stop` signal (or
  SIGKILL) itself and its shell job. pid 0 is no process.
- Two spellings of one place (`/caf%c3%a9` and `/café`, `%2D` and `-`, a
  query's `'` and the `%27` a browser makes of it) were two `Loc`s,
  though the docs say they are equal: going where the app already was
  added a Back step, and the browser's Back to such a place replaced the
  page in history instead of stepping back (Forward was lost). A `Loc`
  spells its escapes one way.
- A route param filled into a link (`fill`, `routes!`'s `href()`) kept a
  `\`, `.` or `..` as written, and going there read it as a `/` or a
  step: `/u/a\b` matched no user, `..` led to `/`, and a slug of
  `\evil.com` made `/\evil.com`, a link off the app (opened in a new
  tab). Such a value is one segment, escaped, and comes back as it was.
- A mailed verification or password-reset token verified whatever email
  the account had when it was spent: after `Auth::set_email`, an old
  token marked the new, never-mailed address verified. A token proves
  the address it went to, and only while that is still the account's.
- Pairing on a dual-stack listener (`[::]`) counted every IPv4 client
  (`::ffff:a.b.c.d`) as one address: 8 wrong PINs from one host locked
  out every IPv4 device, and 2 open exchanges were shared by all of
  them. An IPv4 client is its own address, as sign-in budgets have it.
- An account signed in by OpenID Connect was looked up by its id
  normalized (NFC, trimmed) but kept exactly: a `sub` spelled differently
  (a decomposed accent, a trailing space) found another account and was
  signed in as it, with its role and its email overwritten; a `sub` not
  in NFC signed in once, then never again ("user exists"). An external
  id is exact, as a provider's `sub` is.
- A browser's session cookie never slid with its session: a session used
  past half its life is renewed on the server, but the cookie kept the
  life it was given at sign-in, so the browser dropped it and a user
  active every day was signed out after `[accounts] session` all the
  same. A renewed session's cookie is sent again with its new life.
- A form from a JSON Schema refused a required nullable field (Zod's
  `.nullable()`, which is `required`) when left empty or null, with
  "Required". It is null, as Zod has it.
- A form from a JSON Schema refused a typed-in member of an `enum` with no
  `type` that isn't a string (Valibot's `picklist([1, 2])`: "2" was not
  one of them). The text is the member it spells.
- A cassette numbered repeated calls (equal arguments) as they finished,
  but replays them as they start: calls that overlapped got each other's
  answers on replay. They are numbered as they start.
- A cassette keyed a call whose arguments hold a hash map in that map's
  order, which changes with each process: a tape recorded in one run
  failed in the next ("no recorded call"). A map's entries key in sorted
  order; a tape recorded before is read the same way.
- An async method's call replied to, whose end then went with a dropped
  link, now fails with `ConnectionLost` as the link drops (native and
  web): before, `ask`/`stream`'s answer never came, `call_confirmed`
  waited out its ceiling (or forever) saying it stayed queued, and its
  piece handler was kept.
- A side channel whose receiver stopped reading (a frozen tab) is let go
  10 s after its handler returns: before, its writer, socket and up to
  4 MB of queue were kept forever.
- A `cron` schedule in local time searched from inside the hour that
  repeats when clocks go back (an app started, or woken, at 02:10 CET on
  the night of the change) got the first 02:30, already past: it fired at
  once, and again on every pass, for up to an hour. That wall time has
  been: the next run is the next day's.
- `[history] keep`: after a cell's version upgrade, the boot's fold of
  history older than `keep` replayed across the upgrade and refused the
  boot ("event N is from before the upgrade"). It now folds at the
  upgrade's snapshot.
- An older build on a newer build's data (aio's downgrade) folded its
  history into a snapshot of its own version, so the newer build's fields
  came back as defaults on roll-forward. A fold now leaves a snapshot of
  another version as it is.
- A schedule cancelled or moved by an earlier one due in the same batch
  (after a sleep or a restart) still fired once. It no longer does.
- The README and the aio-vs-aio-rs page installed and named 0.4.0;
  `scripts/docs-check` now holds them to the workspace's version.
- `call_confirmed` whose reply went with a dropped link returned
  `Ok(null)` when its re-send was answered: the server ran it before and
  its answer is gone. It now fails with `ran before …` (`ConnectionLost`).
- A call made just as a copy's link came back could miss both the queue
  that link took and the link itself: it waited, unsent, for the next
  reconnect (`Syncing`, `call_confirmed` timing out).
- A `#[cell(transaction)]` async call re-sent while it awaited (its reply
  lost with a link) ran a second time, side effects and all, and its
  caller got the second run's conflict or storage error. The re-send now
  joins the running call and gets its end.
- air: a `memo` read after a write it follows, in the same handler, batch
  or effect, gave its old value. A memo waiting to run again is made on
  read (as AIR's `computed`).
- air: an effect or hole older than a memo it reads (a `GlobalMemo` made
  on its first read) ran once with the memo's old value, then again.
- air: a `Prop` or attribute given an expression that reads state ran it
  twice at mount. It runs once.
- air: an error thrown by an `ErrorBoundary`'s own fallback showed a blank
  boundary (or looped to the 1000-round panic); it goes to the boundary
  above.
- aio's journal replay read the watermark from the store only: an older
  aio's, kept in `<journal>.wm`, was ignored and the snapshot's calls ran
  twice. The higher of the two holds, as in aio.
- A journal call stamped with another version (`"v"`) ran through the new
  method on migrated state. It is skipped and said, as aio skips it (an
  older stamp only for a cell with `migrate`).
- `on_journal`'s `Replay::As` for another aio cell's call refused the boot
  of a port cell lacking that method; it is now left to that cell.
  `aio::compat::data::replaying()` names the port cell asking.
- `scatter` moved `./data.db.journal` to `<data>/journal` beside a store
  of another name, where replay never looks: it now lands at
  `<store>.journal`.
- A `#[table]` with a composite key, or id-less rows, collapsed rows that
  share a key: removed rows stayed and came back at boot. Such tables are
  written whole.
- A row removed from a `#[table]` whose key column has no type stayed
  (its key bound as text). The key is bound as stored.
- Updates with `auto = true`: a release the user dismissed was still
  staged by the next check and installed at the next start. It is now
  neither.
- Updates: a release staged on the old channel (or a prerelease no longer
  followed) installed at the next start after `set_channel`. A start now
  installs only one of the channel it follows.
- `ax build` of a macOS target over ssh built it as `M.m.0-nogit.<hash>`
  (the copy has no `.git`), so `ax release --no-build` found it "not
  built". The Mac now builds the version resolved here.
- The release workflow of an `ax create --aio` app repointed its
  `Cargo.toml`s and then refused to release the `-dirty` build. The edits
  are now hidden from git (`--skip-worktree`).
- An `aio.toml` edit under `ax dev` was hot-patched with the old build's
  features (an added `[updates] url` left the updater off). It now
  rebuilds, with the features it turns on.
- A saved copy (`Remote::connect_saved`, a client's `data/copy.json`)
  that couldn't be read (torn by a disk fault, edited by hand, another
  aio-rs's format) counted as none and was saved over at the start: the
  calls made offline in it were lost without a word. It is moved aside
  (`copy.unreadable-<ms>`) and said (`sync:unreadable-copy`), as a page
  keeps its `.corrupt` document.
- A saved copy's save that failed (a full disk, a folder unwritable a
  moment) was counted as written: the drop and the exit wrote nothing
  more, and a call made offline then was lost when the app closed,
  though the disk took writes again. It is written at the next save, the
  drop or the exit.
- A store (or a guarded `aio::db` file) another program held locked past
  the boot's 5 s wait was taken for damaged: set aside, and the app
  booted on its good copy (up to a day older), or the boot was refused as
  damaged. A locked file is left to the open, which says it is locked.
- `aio::compat::scatter`'s copy across filesystems removed the original
  before the copy's new name was flushed: a power cut between the two
  could leave only a `.partial` the next start doesn't take. The folder
  is flushed first.
- Timed backups (`backup_every`) dated ahead of the clock (the clock set
  back, a folder from another machine) made backups one after another
  with no pause, and each new one, its name sorting first, was pruned at
  once. One dated ahead counts as new, and the one just made is never
  pruned.
- The log copier read stderr by whole lines: one with no newline (a
  child dumping a blob) grew its memory without bound and landed whole in
  `app.log`, past `[log] file_mb`. A line is cut at 64 KiB, saying how
  many bytes were dropped.
- `aio::log::parse_stamp` took a signed offset field (`+-1:00`,
  `+01:-5`) as an offset. Each part is two digits.
- An aio page's sync stamp at the far end of time (`-1e300`) overflowed
  the server's clock check: a panic of its link in a debug build.
- A page's offline queue that couldn't be read twice kept only the second
  (`<key>.corrupt` was written over), and one the browser refused to keep
  (storage full) was said to be kept. A second goes to `<key>.corrupt-2`
  (then `-3`…), and a refused one is said as not kept.
- `ax dev`: a Rust edit that didn't compile as a hot patch kept rustc's
  colour codes (cargo asks for them whatever the terminal) in
  `build.log` and `ax errors` (`--json` too), and the window's overlay
  said "build failed" with no error in it. They are plain text.
- `ax shot <app>` run in the app's folder (as its `AGENTS.md` loop does)
  left its `<id>-<time>.png` there, untracked: the next `ax build` was
  `-dirty` and `ax release` refused it. An `ax create` app's `.gitignore`
  leaves the shots out (`/<id>-*.png`).
- The README of an app made with `ax create --aio <checkout>` said a
  fresh clone builds as it is, taking aio-rs from git: it takes it from
  the checkout, so a clone builds only with that checkout beside it, as
  its `Cargo.toml` says.
- `ax lint` let a cell method read the clock through jiff
  (`Timestamp::now`, `Zoned::now`) or draw from `fastrand`: a replay gave
  another state. They are errors, as chrono's and rand's are.
- `ax start` and `ax restart` told what to run next as `aio status`,
  `aio logs`, `aio stop`, `aio errors` and `aio dev`, commands that don't
  exist: they say `ax …`.
- `ax dev` of an app with no window (`[app] mode` `server` or `cli`: the
  `service` and `cli` templates) started a nested display and a splash
  window waiting for a window that never came, and said a stylesheet or
  markup edit shows at once. It starts neither and says what it takes
  live: a Rust edit.
- `ax lint` refused ax's global `--text` and `--quiet` (exit 2), which
  every other verb takes: a script adding `--text` to each `ax` call (as
  0.4.0's note on piped JSON says) failed its lint step. `--text` is as
  it is; `--quiet` prints nothing without an error.
- The verb `new` (cargo's habit) for a new app answered "did you mean
  dev?": `new` and `init` name `ax create <name>`.
- `ax release` of an app whose `aio.toml` doesn't trust its signing key
  (a new app has no `[updates]` yet) said so and no more: it names the
  line to add, `keys = ["ed25519:…"]` with the key's own value.
- `[server] listen` was taken as any text: `"127.0.0.1:99999"` or
  `"nonsense:http"` built, and the app failed at boot with the OS's bind
  error. It is `host:port`, the port 0 to 65535, or the build says so.
- `[updates] keys` with a key that isn't one (`"ed25519:…"` cut short, a
  typo) built for an `https://`, `file://` or `github:` source: the app
  shipped could never check a release, so no update could ever fix it.
  The build refuses it, as it did for a git source's.
- `ax create core` (or `std`, `build`, `deps`, `examples`,
  `incremental`) made an app that never built: a binary named `core` or
  `std` hides Rust's own crate from its code, and cargo keeps the others
  for its build folders. Such a name is refused, with another to use.
- A new app failed `ax check` (and a CI's `cargo fmt --check`) at its
  first step: every template is written in aio-rs's style, which plain
  `cargo fmt` reflows. An `ax create` app has that style's
  `rustfmt.toml`.
- `ax add` put each new `mod` line after the last one, so a second part
  (`tasks`, then `api`) left them out of the order `cargo fmt` keeps and
  `ax check` failed at its format step. They go in that order.
- `ax add <app> server <name>` in a window app turned aio's `server`
  feature on for every target, the page's too, where it doesn't build:
  `ax check`, `ax dev --web` and `ax build --web` failed after it. The
  feature goes on the native builds alone.
- `ax check` with no terminal (CI, an agent) printed its `ax test` step's
  answer as JSON among its text, and its steps' output on stdout, so
  `ax check --json` wasn't one object. The steps say text, on stderr.

- An attribute or prop given twice in one `rsx!` element or component
  (`class: "a", class: "b"`, `aria_label` and `"aria-label"`, `key`) was
  taken silently, the second replacing the first; it is a compile error
  at the second now (two handlers of one event still both run).

- `input { value: v }` with `v` going from `Some` to `None` removed the
  `value` attribute and left the field showing the old text (what a field
  shows is its property): `None` clears it now, as `dangerous_inner_html`'s.

- `Some(500)` given to an optional prop (`Option<usize>`,
  `Prop<Option<usize>>`, as `VirtualList`'s `scroll_to`) didn't compile:
  the literal was an `i32`. `Some(<literal>)` and `None` take the prop's
  type now, as a bare `500` does.

- `callback(f)` kept the closure of its body's first run: a body run
  again (after a `follow`, a wait) handed it a new `f` that was dropped,
  so `use_window_event`, `use_back_button` and a handler prop called a
  closure that saw the first run's values (their docs said the latest
  runs). It is the same handler still, calling the latest run's closure.

- A cleanup (`on_cleanup`, a hook's end) ran under whatever owner was
  current, often the view that was ending: an `eval` or a `spawn` in it
  belonged to that view and ended at once (an `eval`'s answer was "the
  script's view ended"), or lived on with an unrelated one. Cleanups run
  under no owner now: what they start lives as long as its handle, or
  until it is done.

- `key:` on an element or a component outside a `for` row was ignored
  (`ax lint` warned it was): it makes what it is on again, its state
  afresh, when the key changes now (React's remount: `Editor { key:
  "{doc.id}", .. }` starts over for another document). `ax lint` warns
  only on a key on a row's later node (it keys no row).

- A component's plain props were read once: `for p in procs.get() { Row {
  key: "{p.pid}", data: lookup(p.pid) } }` kept the row's first props
  when `lookup`'s source arrived later ("no data" forever). A plain prop
  is followed now: when what it read changes and the props built again
  differ (`PartialEq`, field by field; a `Prop`, a view, a handler and
  attributes follow by themselves), the body runs again with them, its
  own and its children's state kept, and its new view takes the old one's
  place in the page node by node (the focus, a field's typed text and
  scroll stay; a new `MORPH` edit). **Breaking:** a hand-written props
  struct placed by `rsx!` is `Clone` (`#[derive(Clone, Props)]`, as the
  docs show); `#[component]`'s is `Clone` when its fields are (it asked
  every type parameter before: `EventHandler<E>` needs no `E: Clone`).

## [0.4.2] - 2026-11-11

A fix release from porting a large app: aio crash-journal replay for a
port that renamed aio's methods, a maximized window behind the splash,
Windows local files, and `ax build --platforms macos` with a `[patch]`.

### Added

- `aio::compat::data::on_journal(f)`: a port that renamed aio's methods
  (or folded aio cells into one) says how to replay an aio crash journal's
  call it can't run as named: `Replay::As(method, args)`, `Replay::Skip(why)`
  (said at boot) or `Replay::Refuse`. Without it such a call still refuses
  the boot ("start the aio app once and stop it").

### Fixed

- Desktop: an app whose window was last left maximized showed it at once
  (Electron's `maximize()` shows a hidden window), so the shell never said
  it was shown and the OS splash covered it until its 30 s cap. The window
  is now maximized when it shows, and "shown" is always said once.
- Windows: `aio::ui::local_file_url` made `aio://app/fileC%3A%5C…` of a
  `C:\…` path, which the shell could not serve (a cached video or image
  never showed). It is now `aio://app/file/C%3A/…`, and the shell reads it
  back as `C:/…`.
- `ax build --platforms macos` over ssh refused an app that uses aio-rs
  through a `[patch]` to a checkout ("no aio-rs checkout"): the resolved
  metadata now names it.

## [0.4.1] - 2026-11-09

A fix release: `ax upgrade` past a tag with no release files, `ax pin`
in an app with a `[patch]`, no zig fetched by setup, SQLite's security
fix, and the Windows (MSVC) and CI-runner fixes GitHub's CI found.

### Fixed

- `ax upgrade` takes the newest release that has its files: a tag whose
  release is still being built (or was never published) is skipped and
  named, never a 404; and `latest` never installs an older ax than the
  one running.
- `ax pin <version>` in an app with a `[patch]` of aio-rs: the `[patch]`
  stays as it is (it was moved too, so it pointed at its own source and
  cargo refused the move), and `ax pin` says the `[patch]` is what builds.
- `ax setup` (and so the installers and `ax upgrade`) no longer fetches
  zig: the first `ax build --platforms macos` away from a Mac does;
  setup says whether it is here.
- Windows: `ax dev` started again with nothing changed runs the last
  build as it is after a rebuild-and-restart too (the app still running
  held the kept binary, so it wasn't kept, and the next start built the
  app crate again).
- Windows with MSVC: a call made offline just before
  `std::process::exit` is saved (MSVC's C runtime skips `atexit` there;
  the program's TLS callback saves it now).

### Security

- SQLite: rusqlite 0.41 with libsqlite3-sys 0.39, past
  [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459)
  (C SQLite's CVE-2026-119375).

### Testing

- The runtime gate (`tests/rt_gate.rs`) is skipped on a CI runner (`CI`
  set), saying so: a shared machine's speed swings several-fold, so its
  one-machine ceilings gate in `./ci.sh` on that machine, for each
  release.
- Tests that depended on the machine: the Windows console probe gets a
  console of its own, the hot-patch stop waits for the grandchild's pid,
  `am`'s caller is read as the code reads it (`USERNAME`), a frozen sync
  link is frozen before the server changes, the pace test's ticker has
  ended before its last change, and the virtual-time timeout test's
  device answers well after virtual time ran out.

## [0.4.0] - 2026-11-08

aio-rs 0.4.0 has what aio had and 0.3 lacked, and is faster where an app
is edited. `ax dev --web` hot-patches the page's Rust with the state
kept (a view's logic on the page in 0.18 s, a cell method in 0.17 s;
aio's reload 0.41 and 0.84 s), and a big app in page crates (`ax add
<app> page`) takes a page's view edit in 0.47-0.52 s (aio's `am dev`
1.6-1.8 s on an app of the same size). New from aio: server rendering,
streaming and hydration (2.5-5.5× faster than aio's `renderToString`),
code splitting and Web Workers in a web build, the JS client for React,
Solid, Svelte and Vue with `ax tsgen`, Redux DevTools, path
subscriptions, render-staleness backpressure, an HTTP fallback
transport, `h()`, `TrackedMemo`, form schemas (JSON Schema too), macOS
apps built on Linux and Windows, an iPhone and iPad thin client, `am`
reaching an aio-rs app, and `ax run`, `ax where`, `ax check`, `ax
watch`, `ax add` and aio's other verbs. A window answers a key in the
frame after it, a draw with aio at the frame's floor with less CPU per
key; a new store opens in 13 ms (was 31). An app on 0.3 moves with the
[migration guide's 0.3 → 0.4
section](docs/migration/README.md#10-03--04).

### Breaking

- **New fields** in public structs: a struct literal without `..` names
  them ([migration](docs/migration/README.md#10-03--04)). aio: `Call`
  (`state`, `request`), `Inputs` (`made`), `http::Viewer` (`linked`,
  `path`), `report::Diagnostic` (`state`), `report::About` (`args`),
  `paths::Ask` (`transport`), `web::storage::Doc` (`paths`). aio-config:
  `Client` (`transport`), `Feedback` (`args`).
- **Changed signatures**
  ([migration](docs/migration/README.md#10-03--04)): `aio::paths::FLAGS`
  is `[&str; 21]`, naming `--transport=` too; the kit's `Form<T>` is
  `Form<T, O = T>`, `O` what its values parse into, and `use_async_rule`
  takes a `Form<T, O>` (a call that names its type parameters adds `O`).
- `aio::update::can_apply` takes an async closure (`can_apply(|| async {
  … })`) and `aio::update::Veto` is gone. A "not now" no longer refuses
  the `apply` call: the call answers, the release stays offered and
  `error` says `the app says not now: …`.
- An async call cut off at the call ceiling answers `EFFECT_TIMEOUT`,
  one whose awaited I/O panicked `EFFECT_ERROR` (both were
  `DISPATCH_ABORTED`); an `#[on_stop]` refusal's problem kind is
  `hook:stop` (was `hook`), its code `DESTROY_ERROR`.
- `aio::http::painted` marks a painted `#main` (`data-aio-painted`) and
  hides the splash.
- **The `updates` cell is a feature**: `aio::update::Updates`,
  `UpdatesCalls` and `share` need aio-rs's `updates`, which aio-rs-shell's
  `updates` (on by default, and turned on by ax for an `[updates] url`)
  turns on. An app with the shell's defaults off that names the cell adds
  `features = ["updates"]` to aio-rs-shell
  ([migration](docs/migration/README.md#10-03--04)). Without it a debug
  build of the template is 20 MB smaller.
- **`ax` answers a pipe in JSON** (aio's `am`), as with `--json`: a
  script that read its text through a pipe adds `--text` (or
  `AIORT_OUTPUT=text`; `AIORT_OUTPUT=json`: JSON at a terminal too).
  `dev`, `lint`, `agent`, `testgen`, `record`, `peer`, `snapshot`,
  `logs`, `help` and `version` stay text; `ax ui` and the repo's scripts
  set `AIORT_OUTPUT=text`.

### Added

- **`ax dev --web` hot-patches Rust** in the running page: an edit of
  the page's crate is compiled, linked into a side module against the
  running module (its statics' addresses, its functions' table slots)
  and loaded into the page's memory and function table; views and cell
  methods run the new code with their state kept, no reload, no
  wasm-bindgen run. A view's logic shows in 0.18 s (a build and a
  reload, 0.58 s, before; aio's reload 0.41 s), a cell method in 0.17 s
  (0.76 s; aio 0.84 s), medians of 10 warm edits. An edit a patch can't
  take (a new JS import, a function called as another type, another
  crate's file) is a build and a reload. The dev build gives every
  function a table slot and each JS import a wrapper (~0.04 s more a
  build).
- `ax dev --web` and the Android dev page take markup edits live: an
  `rsx!` text or static attribute reaches every open tab at the first
  save, nothing built, the views built again in place with their state
  kept (~10 ms; a build and a reload, 1.0 s, before).
- `ax dev` after edits made with it off (a pull, an editor without a
  session): the last fat build starts at once and the edit, compiled
  beside its start, is patched in as its window comes up, state kept:
  0.42 s for the template, 1.33 s before (aio's `am dev` 0.8 s). A
  change no patch takes (a manifest, the lock, `aio.toml`, a type's
  shape) builds as before.
- **`ax add <app> cell|server|page <name>`** (aio's `am add`): a saved
  cell with a method and its test, or a server function with its test,
  written into the app and wired in (its `mod` line, opened or served by
  each launcher in `app/src` and the browser build); or a page crate
  (`pages/<name>`, package `<app>-<name>`) with a view, a member of the
  app's workspace and a dependency of its library, which `ax dev`
  recompiles alone for an edit in it, however big the app grows. A name
  the app has is refused, nothing written.
- **Server rendering and hydration** (aio's `renderToString`,
  `collectHead`, `hydrate`): `Http::painted(App)` paints each navigation
  of a served web build on the server for its viewer (the route asked,
  its cells as that viewer's socket shows them, the head its views ask
  for) with the cells' state as a seed `Remote::open` starts from; the
  page's view then hydrates the painted nodes in place, with no flash or
  redraw, scroll, focus and typed text kept. `aio::ui::paint(App,
  &viewer, seed)` and `aio::ui::Seed` paint for a server of the app's
  own; a page asked again while its cells are unchanged reuses its
  copies. `air::ssr::render_to_string` and `render` write markup from
  template instances, a hole that reads no signal run once: 1.9 µs, 27
  µs and 0.45 ms for a table of 2, 50 and 1000 rows, 2.5-5.5× faster
  than aio's `renderToString` (`crates/air/examples/ssr_speed.rs`).
  `aio::route::StartAt` starts a server render's router there;
  `air::testing::TestPage::markup` is the settled page as the server
  writes it.
- **Streamed rendering** (aio's `renderToStream`, out of order): a
  painted page whose `Suspense` waits for a `seeded_resource` is sent at
  once with the fallback, then each one's children in place as they load
  (up to 5 s) with the values they loaded, swapped in before the view
  runs, so its first frame starts from them. No inline script
  (`<template data-aio-swap>` and a JSON block); the paint runs off the
  async threads, its scripts nonced before the first part.
  `air::ssr::stream`, `Streaming`, `SWAP_JS`, `aio::page::SWAP`,
  `aio::ui::seeded_resource`.
- **Code splitting of a web build** (aio's `lazy`): `aio::lazy!(view)`
  is a `Load` for `Defer`. `ax build --web` moves the code only lazy
  views reach into chunks beside the bundle (one per view, one for what
  two share) and says their sizes; the page fetches a view's chunk the
  first time it shows. A page with a heavy lazy view: first download 762
  → 543 KB gzipped (607 → 428 KB brotli); aio's `lazy` defers evaluating
  a module of its one bundle. On the desktop, Android and in a dev build
  the view is in the one binary
  ([islands](docs/ui/islands.md#lazy-views-lazy)).
- **Work off the page's thread** (aio's browser workers and worker
  cells): `aio::effect::off_thread(key, f, input)` runs a plain `fn` on
  a worker thread natively and in a Web Worker in a web build (the app's
  own module, a pool of a core less than the device has);
  `cancel_blocking(key)` stops it, in a page at once; a panic is a
  refusal with its message
  ([effects](docs/state/effects.md#heavy-work-retries-and-timeouts)).
- **The JS client for other view libraries** (aio's `aio/state-core`): a
  page drawn by React, Solid, Svelte, Vue or plain DOM holds a copy of
  an app's cells over wire 2 (every cell on one socket), follows their
  patches (a selector of an untouched part keeps its value), calls
  `#[client]` methods (predicted, by the call or by method name with
  `cell.predict`, a refusal rolled back with its code) and keeps calls
  made offline across reloads, shared by twin tabs and sent once. Each
  patch is checked by a digest JavaScript reproduces (`jsdigest`; a
  mismatch resyncs; `aio::patch::js_digest`). No dependency. Every
  served app hands it out at `/__aio/client.js`; the package
  `aio-rs-client` (not on npm yet) adds `/react` (`useCell`, `useCall`,
  `useStatus`), `/solid` and `/vue`, its stores keep Svelte's contract.
  In the desktop window `aio::kit::use_js_client(cells)` carries it over
  the window's own wire; an `Island::react` reads the page's own cells
  ([JS client](docs/clients/js.md)).
- `ax tsgen <app> [--out file]`: TypeScript types of an app's shared
  cells from its source (serde's `rename_all`, `rename`, `skip`,
  `flatten`, tagged and untagged enums; `#[server]` fields left out) and
  each `#[client]` method's arguments and answer, as a typed `CellRef`
  for the JS client.
- **Redux DevTools** in a dev build (`aio::kit::ReduxDevTools`, beside
  the app in `aio_shell`'s dev window and a dev web page): each
  `client!` cell an instance, each commit an action (a view's call with
  its arguments) with the state after it; a jump travels
  (`TimeAsk::Goto`), the dispatcher calls a method, pause, commit,
  revert and reset work. aio's bridge took no jump.
- `aio::kit::webview(id, method, args)`: every method of Electron's
  `<webview>` by name (`aio::kit::WEBVIEW_METHODS`), its value as JSON,
  `capturePage` as a PNG data URL, `printToPDF` in base64.
- `[feedback] args` (off by default): a report's timeline carries each
  call's arguments (aio's timeline payloads), a `#[redact]` method's as
  `[redacted]`, keys masked, 1 KB each.
- A web page's Rust panic is said on its console with its place (`[aio]
  panicked at src/app.rs:12:5: …`), so it reaches the server's log
  (`[server] page_log`) and a dev page's overlay.
- **Path subscriptions** (aio's `subs`, finer):
  `Remote::connect_paths(link, user, paths)` and
  `Remote::subscribe(paths)` hold only those dot paths of a cell; the
  server sends those parts and only their patches, calls predicted in
  the parts held, kept across reconnects and in a saved copy. The wire
  stays compatible both ways (`can` in the first state). aio pages'
  `subs {subs, exact: true}` (feature `compat`) narrows to the paths
  themselves.
- **Render-staleness backpressure** (aio's): a copy whose views render
  it (`use_live`, `Remote::rendered()`) tells its server each second how
  far its screen lags (`seen {ms}`; an aio page's `vitals-ping {ms}`
  counts the same); past 100 ms its patches go 2x apart, past 300 ms 4x,
  three reports under 100 ms step back. A price changed each 3 ms beside
  a 5000-row catalog: a frozen screen gets 20 patches (2.8 KB) where it
  got 78 (10.7 KB), and the process spends 256 ms of CPU against 405 ms.
- `[client] transport = "auto" | "ws" | "poll"`, `--transport=`,
  `aio::sync::set_transport` (aio's `transport`): a copy's links over
  plain HTTP requests (`/__aio/poll`, long polls carrying mux's frames,
  resends applied once) when a proxy or CDN drops the WebSocket upgrade;
  `auto` falls back on its own.
- `Cx::made()`: when a call was made on its device (bounded by the
  server's clock, kept for replay), for last-writer-wins by when an edit
  was made (aio's HLC `lww`).
- **The call gate sees the state and the request** (aio's
  `beforeReduce(action, state)`): `call.state::<T>()`, and for a network
  call `call.request` (`aio::Request`: the client's address and its
  link's headers). Neither is recorded; replay never asks the gate
  ([lifecycle](docs/state/lifecycle.md#one-gate-for-every-call)).
- `aio::visible_by_default(f)` (aio's `cellDefaults.visible`): one
  filter for every cell without its own `#[cell(visible = f)]`; a field
  it leaves out reaches the client as its default, one that panics shows
  the default state
  ([visibility](docs/state/visibility.md#one-filter-for-every-cell)).
- aio's `where` objects over `aio::db::Db`: `Select::from(table)` with
  `Where` (`eq`, `ne`, `lt`, `lte`, `gt`, `gte`, `like`, `is_in`, `and`,
  `or`), `order_by`, `limit`, `offset`, or aio's JSON object
  (`Where::object`); `db.select(&q)`
  ([SQL](docs/persistence/sql.md#where-objects)).
- `aio::kit::use_user()` everywhere (aio's `useUser`): in a page it asks
  the server, in a desktop or Android window it is whom `SignIn` signed
  in; `aio::kit::set_user(None)` signs a window out.
  `Peer::describe_all()` (aio's app-wide `describe()`): every cell whose
  door is open.
- air: `h(tag)` builds a view without `rsx!` (aio's `h()`): `.attr`,
  `.attr_with`, `.on`, `.child`, `.child_with`, `.children`, `.view()`,
  the same templates and holes `rsx!` makes; SVG inside `h("svg")`;
  `comp(Component, props)` places a component.
- air: `TrackedMemo` (aio's `trackedMemo`): values made from state, by
  key, one cache per app instance shared by every component; a hit
  subscribes the reader to what making it read, `.max(n)` keeps the `n`
  used last.
- `use_optimistic(base, apply)` in `aio::ui::prelude` (aio's
  `useOptimistic`): the base with each `add`ed action applied, dropped
  when the base changes; `clear()` drops them on a refusal that changed
  nothing, which aio's hook can't tell; `pending()`.
- kit: `Schema` and `use_form_schema` (aio's `useForm` with a Standard
  Schema): each field's rule declared once (`text()`, `rule::<T>()`,
  `.trim()`, `.required`, `.min_len`, `.max_len`, `.email`,
  `.parse::<N>()`, `.range`, `.check`, `.map`, `.then`, `optional(..)`),
  the values parsed into the app's type, each problem on its field,
  cross-field ones with `p.problem(field, msg)`, checks that wait
  (`.wait(field, debounce, check)`; aio refuses an async schema).
  `Form::parsed()`, `Form::submit_parsed()`.
- `Schema::json`: a form's schema read from JSON Schema as Zod
  (`z.toJSONSchema`), Valibot and ArkType export it, so one schema
  serves a TypeScript client and the Rust form: types, lengths,
  `pattern` (ECMAScript, lookahead too), `format`, bounds, `multipleOf`,
  `enum`, `const`, arrays, `required`, nullable fields, ajv-errors'
  `errorMessage`; a keyword it can't check is an error, never a rule
  skipped
  ([forms](docs/ui/forms.md#one-schema-with-a-typescript-client-json-schema)).
- kit: `UiStyles { hue }` (aio's `<UiStyles/>`): the kit's whole sheet
  near the root, light or dark as `scheme` says.
- Motions read the element's box (aio's `TransitionFn` got the element):
  `--aio-w` and `--aio-h`, measured before the first frame, so
  `Motion::of("open", |t| format!("height:calc(var(--aio-h) * {t})"))`
  opens to its own height. `Timing` as `options` on `Transition` and
  `TransitionGroup` (aio's `options`): one duration, delay and easing
  over both motions, a `const` shared by many; `Motion::timed`.
- `#[derive(aio::cli::Options)]`: a CLI's flags as a typed struct: each
  field's type is its flag's kind and value type (`bool`, `Option<T>`,
  `Vec<T>`, `T` required unless `#[cli(default = v)]`, any `FromStr`),
  `#[cli(positional)]`, `#[cli(rest)]`, `#[cli(command)]`, doc comments
  as help; a default of another type is a compile error.
  `Flag::typed::<T>()` refuses a value that doesn't parse (`--port
  expects a u16, got "70000"`).
- `TestCells::random_calls(&h, n)` (aio's `t.randomActions(n)`): a fresh
  seed each run, printed and named by a failure, so `fuzz_methods`
  replays it. `TestCells::real_time()` and `settle_for(ms)` (aio's
  `t.settle(ms)`): effects' timers on the wall clock.
  `TestCells::last_asked()` (aio's `t.getEffects()`): what the last call
  asked for as values (`aio::testing::AskedFor`). `Cassette::lenient()`:
  arguments that don't serialize kept as text and replayed in order
  (aio's `String(args)`).
- `ax check <app> [--release]` (aio's `am check`, `deno task check` and
  `test`): `cargo fmt --check`, `ax lint`, the library checked for
  `wasm32-unknown-unknown` where the app has a web build, `ax test`,
  stopping at the first that fails; `--release` adds `ax build --sizes`
  and `--smoke`.
- `ax lint`: a `perf` warning for blocking std I/O in async code (aio's
  sync-I/O hint) naming the async one or `aio::effect::blocking`; a
  `perf` hint at a crate of more than 15 000 lines (keep its views in
  page crates); a `css` warning for a class two stylesheets define with
  one property set two ways (aio's `aiol`); aio's `[fixable]` marks
  (`[fixable: --safe-fix]`, `[fixable: --fix]`, `fixable` in `--json`).
- `tests/rt_gate.rs`, the runtime's benchmark gate (aio's D12): a cell's
  start, a store's open, a call and a saved call fail at a p10 over
  twice what they measured (Linux x86_64, debug and release), run by
  `./ci.sh` in the release build; a new store's disk syncs are counted
  (at most 4 to open and close, 2 to reopen). A test holds every log
  within `keep × file_mb` at every write (aio's `logBudget`; `per_run`
  with `keep = 1` is `--no-backup-logs`).
- `report::Diagnostic::state` (aio's `onError` `stateSnapshot`): a
  failing call's, effect's or hook's cell state, screened as a problem
  report's; `Diagnostic::error_code()` gives aio's code. `aio::Code`
  gains aio's `EFFECT_ERROR`, `EFFECT_TIMEOUT`, `HOOK_ERROR` and
  `DESTROY_ERROR`.
- `ax call --as-server` (aio's `am dispatch --as-server`): a call as the
  app's own server code, `By::System`, on a debug build's door
  (`aio::sync::Live::as_server`); `ax call <app> --fn <name>` (aio's
  plain actions): a server function over any cell's door, `k=v` words
  its one object, `--body` too (`Live::run`).
- `ax kill --stale` (aio's): ends each app no verb reaches, one running
  on a data folder deleted or made again, found by the OS's open files.
  `ax report <app> --new [--title t]` (aio's `am report`): a report
  filed now, by the running app or from a stopped one's log. `ax watch
  <app> [dir…]` (aio's `am watch`): the app built and restarted after
  each burst of saves, a failed build said and the running app kept. `ax
  build --force`: the app's own crates compiled anew.
- `ax where <app> [item]` (aio's `am where`): where code runs (`server`,
  `both`, `window/page`, `window`, `wasm-only`, `native-only`,
  `tests-only`, `never`), from the crate graph and each `cfg` on the
  way, with the crates, modules and cfgs that put it there
  ([architecture](docs/basics/architecture.md#ask-ax-where)).
- `ax pin`'s preflight (aio's): a move to an aio-rs that removed what
  the app uses is refused, each use named `file:line: item` from both
  releases' API listings; `--force` moves all the same.
- **`am` reaches an aio-rs app** (feature `compat`): its lock record in
  aio's lock folder (`am instances` lists it) and aio's local socket,
  NDJSON lines of aio's envelope (`am state`, `am dispatch` through the
  app's doors).
- **`aio::compat::AioPeer`: an aio app on this machine, called as this
  app, proven** (aio's `peer()` over its local socket, a named pipe on
  Windows): `find(app)`, `call(cell, method, args)` (waits as long as the
  aio app takes, as aio's `ackTimeoutMs: 0`), `link()`. Its first use
  files the app's aio lock record (without a socket when it serves no
  cell) and the per-run `control.key` so aio can check its `x-aio-peer`
  proof. `AioLink::call_for(.., wait)` bounds a call's wait, or not.
- aio's variables: `AIORT_BUILD_VERSION` (and aio's `AIO_BUILD_VERSION`)
  for `--app-version`, `AIORT_SOCKET_TIMEOUT_MS`
  (`AIO_SOCKET_TIMEOUT_MS`), `ax test --video-scheme light|dark`
  (`AIO_TEST_VIDEO_SCHEME`, `AIO_VIDEO_SCHEME`).
- `ax run <link> [app]`: an app straight from its git repository (a git
  URL, `github:user/repo`, `user/repo` or a folder), cloned into ax's
  cache, one commit checked out (`--ref`), then started as `ax start`
  does (`--dev`: `ax dev`).
- `ax build --platforms macos,macos-arm64` on Linux and Windows: zig
  0.15.2 links the app (no Apple SDK), the arm64 binary signed ad hoc by
  its linker, the `.app` zipped with its modes and links; it opens on
  Apple silicon as it is. A `.dmg` still needs a Mac.
- `ax build <app> --ios` (kind `ios`, aio's `ios-client`): the Xcode
  project of an iPhone and iPad thin client in `dist/<id>-ios/`, a
  WKWebView on the app's server; Xcode builds and signs it. The server's
  pairing page (`[server] pairing`): a browser that opens a keyed server
  with no key pairs with a 6-digit code (`ax pair <app> --plain`), and
  installs to the Home Screen (manifest, icon, an offline shell).
- `ax release <app> --workflow --pages` (aio's `ship github`): the
  workflow deploys the channel to GitHub Pages too; `--web` puts the
  app's web build at the site's root.
- `irm <url>/install.ps1 | iex`: the Windows installer runs as aio's one
  line; a failure is said and leaves the window open. Offline install
  from a folder is documented (`AIO_DOWNLOAD=<folder>`).
- `air::ASKED` (a page event the page waits on) and `air::ANSWERED` (the
  frame that ends its answer).
- `scripts/dx-metrics` gates `dev_changed_s` (a start after an edit made
  with `ax dev` off) and `live_back_s` (an `rsx!` edit undone).

### Changed

- **A web build carries only what its app uses**: Web Workers'
  (`off_thread`) code and the lazy chunks' loader only with an app that
  calls them (the worker reaches the module through one small export);
  server rendering's page only in a server's build; the seeded values a
  streamed page carried read only by an app with a `seeded_resource`;
  one sort shared by every sort of aio and air (each element type's
  own was ~3 KB). The template's site: 496 → 431 KB.
- air's hooks, effects, `batch`, `untrack` and probes keep their
  type-free part in one copy, not one per closure: a debug build of the
  template is 9 MB smaller.
- **`ax dev` compiles an edited library crate alone** and patches it in;
  the crates built on it compile after, off the time to the screen, and
  are patched again only when their code changed. A ~74 000-line app in
  10 page crates and a shared kit: a page's view edit on the window in
  0.47-0.52 s (1.9 s before; aio 1.6-1.8 s on an app of the same size),
  an edit in the kit every page calls 1.0-1.9 s (8-14 s). The same app
  in one crate stays ~5.5 s (rustc's front end).
- A hot-patch links only the objects it needs (those whose code differs
  from the running binary's, their callers up to the roots, any defining
  a symbol the binary's linker dropped) and reaches the rest in the
  running binary: a 74 000-line crate's patch links 6 of its 256
  objects, stub and link ~0.4 s where they took 0.8-4.6 s.
- `rsx!`: a `"{x}"` text or attribute hole of one captured name expands
  to a shared generic call (`text_of`, `attr_of`): a 74 000-line crate's
  expansion 20 → 16.6 MB, its rebuild ~6.5 → ~4.8 s; air's bench crate a
  view edit's build 1.5 → 1.1 s.
- `ax dev --web`'s build optimizes the libraries (`opt-level = 1`) with
  no debug info (the module 4.7 → 2.2 MB), builds a Rust edit from its
  first save, and its page is told of a change as it comes (a held
  request) instead of asking every 250 ms.
- **A window answers a keydown before the page draws again**: the page
  waits for the key's edits (at most 50 ms) and applies them in its key
  handler, so the frame planned when the key came shows it, as in aio;
  the shell numbers the app's frames and the preload applies them in
  order. Over 10 sessions a side, every key pooled: a draw with aio on
  every key at the frame's floor, with less CPU per key on every key
  ([key to paint](docs/aio-vs-aio-rs.md#key-to-paint)).
- A new store opens in 13 ms, not 31 (p10, release; 13 to 4 disk syncs):
  made whole under a temp name and hard-linked in only if the path is
  still free (a crash leaves a temp file the next boot sweeps; made in
  place where hard links fail). The good copy (`VACUUM INTO`) is flushed
  once before its rename; an open no longer rewrites `user_version` that
  holds the current schema.
- `ax setup` at a terminal (the installers' last step) builds aio-rs for
  `ax dev` before it returns, cargo's progress on the terminal, instead
  of in the background: a first `ax dev` never races the warm-up.
  `AIORT_NO_WARM=1` and no terminal leave it out.
- `aio::update::can_apply` is awaited off the cell before every install,
  as aio's `canApply`: `apply`, `apply_anyway`, `start_fresh`, a
  server's unattended install and a staged release's install at the next
  start (a "not now" keeps it staged); a start that installs with none
  set says so. `aio::update::veto()` asks it.
- `ax release` refuses a version already laid out with other bytes,
  naming the fix (a commit raises the build number): an install that has
  the version would never be offered that build. The same bytes again go
  over it.
- A release web build's wasm has no name section and no zero data
  segments (2033 → 1717 KB raw, 753 → 713 KB gzipped on one page); the
  service worker registers once the first view is drawn.
- A client-server app's service worker asks the server for each
  navigation first (it may be painted); a standalone app's answers from
  its cache at once. A served shell is painted only for a navigation; a
  script's fetch gets the shell as built.
- `routes!` fails the build when a variant's fields are not its
  pattern's params by name (`User { idd: u32 } = "/users/:id"`), as
  aio's typed `useRoute(pattern)`.
- The dev overlay: rows newest first, a `clear` button, a warning level
  (an amber badge for warnings only), the live accessibility and
  contrast findings as warnings while they hold, on the desktop and in a
  web page. `__aioDiag(title, detail, show, level)`.
- `air::testing::TestPage` applies a frame without quadratic steps.

### Fixed

- A debug build (`cargo run`, `cargo test`) opens a ported app's `[home]
  dev` again, never its real data: 0.3.0 counted only `ax dev`'s `dev`
  feature.
- An aio app's journal is found where aio writes it: `<dbPath>.journal`
  for a store given by `dbPath` (`[data] store`), `<data>/journal`
  beside `state.db`. 0.3.0 read only `<data>/journal`, so the calls a
  crashed aio app left were lost without a word.
- A journal call on a cell that saves nothing (aio's `unstored`) is
  skipped, whichever cell it is on, as aio skips it: it no longer
  refuses the boot as another cell's call.
- A journal call this build has no method for refuses the boot before
  anything is written: a write first made aio drop that journal at its
  next start, so the refusal's advice (start the aio app once) lost it.
- A dev web build (`ax dev --web`, `ax build --web --dev`) turns on
  aio-rs's `dev` feature as the native one does: a saved stylesheet
  never reached the page (it does now, within ~0.25 s), and the page
  audits never ran.
- `ax dev`: an `rsx!` markup edit undone (saved back as the running
  build has it) never reached the window; the window shows the markup as
  built.
- `ax dev`: a patch reads the libraries it compiled from its own copy,
  so a refresh of the next start's build stopped by a save can't leave
  it without one (a rebuild and a restart before).
- `Defer` with `load` panicked in a web build (`Instant` has no clock in
  a browser); it runs on the page's clock.
- `ax dev --android`: Ctrl-C (or the terminal closing) removes ax's
  `adb reverse` from the device again; it stayed until the next start.

### Security

- `install.sh` runs only once all of it has come: a download cut short
  runs nothing.
- `ax run` shows the link, the commit and the apps and asks before any
  of the repository's code runs (`--yes`; a commit let run once is not
  asked again).
- `am`'s socket into an aio-rs app (feature `compat`) answers `am state`
  and `am dispatch` on a debug build only, behind the `X-Aio-Control`
  key in `<home>/data/control.key`; a release answers `/__aio/health`
  alone. `ax call --as-server` works on a debug build's door only.
- `aio::Request` leaves a link's `authorization` and `cookie` headers
  out. `Where` values are always parameters; table and column names must
  be plain identifiers, else refused.
- The zig that links a macOS app away from a Mac is fetched SHA-256
  pinned.

## [0.3.0] - 2026-11-07

aio-rs 0.3.0 is the dev loop, parity with aio and speed. `ax dev` from a
save to the window on the template app (one Linux machine,
`scripts/dx-metrics --live`): a stylesheet in 0.02 s, markup in 0.004 s,
a Rust edit hot-patched in ~0.3 s with the state kept (aio's `am dev`
0.41 and 0.84 s on the same machine), a changed type rebuilt and
restarted in 2.1 s, a start with nothing changed in 0.5 s, the start
after a session in 0.35 s, an app's first start after `ax setup` in
1.7 s (was 24 s). Much of aio that 0.2 lacked is here: the thin client's
connect page on desktop and Android, single sign-on, the dev time-travel
panel, `ax record`, the todo and canvas templates, `ax release
--min-from`, AppImage delta updates, a themed window frame, aio's error
codes and secret tiers, and aio's `aio.toml` keys and launch flags. Big
state is fast: `aio::Big<T>` shares a big cell field between states until
it is written (a held key on the wallet port 14.9 → 11.8 ms p50, aio
59.7), and key to paint (End over 1000 rows) is 13.5 / 19.6 ms, aio's
13.5 / 20.4. An app on 0.2 moves with the [migration guide's 0.2 → 0.3
section](docs/migration/README.md#9-02--03).

### Breaking

- **New fields** in public structs: a struct literal without `..` names
  them ([migration](docs/migration/README.md#new-fields-and-variants)).
  aio: `update::Release` (`min_from`, `commit`), `update::Offer`
  (`reason`, `migrates`), `update::Updates` (`progress_of`),
  `vitals::Loop` (`drained`), `health::Metrics` (`broadcast`),
  `health::MemoryReport` (`trend`), `report::Diagnostic` (`cell`, `call`,
  `numbers`), `db::Opts` (`readonly`), `sync::Options` (`app`,
  `page_log`), `auth::Session` (`extra`), `auth::client::Me` (`oidc`),
  `paths::Ask` (`cdp`, `channel`, `client`, `connect`, `height`,
  `server_url`, `strict_pin`, `width`), `kit::Motion` (`tick`),
  `kit::Opt` (`view`), `kit::CheckboxProps`, `SwitchProps`,
  `RadioGroupProps` (`bind`). aio-shell: `Window` (`chrome`, `devtools`),
  `guest::Child` (`permissions`, `unsandboxed`), `guest::Web`
  (`unsandboxed_windows`). aio-config: `auth::Policy` (`totp`, `cookie`),
  `Config` (`dev`), `App` (`flags`, `profiles`), `Accounts` (`totp`,
  `cookie`), `Build` (`out`), `Client` (`strict_pin`), `Data`
  (`only_persist`, `snapshot_every`), `History` (`travel`), `Home`
  (`dir`), `Log` (`dir`), `Server` (`page_log`), `Target` (`platforms`,
  `title`, `ui`), `Updates` (`sign_commit`).
- **New enum variants**: a `match` without `_` names them
  ([migration](docs/migration/README.md#new-fields-and-variants)):
  `aio::update::Step::Runtime`, `aio::merge::Merge::Keys` and
  `SetRemove`, `aio::kit::GuestEvent::PreloadRefused`, `aio::kit::Go::Css`,
  `Zoom` and `DevTools`, `aio::kit::Placement::Left` and `Right`.
- **Changed signatures**
  ([migration](docs/migration/README.md#changed-signatures)):
  `aio::discovery::probe_lan(port, wait)` takes the wait;
  `aio::config::listen(s, ask, env)` takes the environment it reads
  (`AIORT_PORT`); `aio_shell::runtime::prefetch(version, sha, step)` takes
  a progress callback (`&|_| {}`); `aio_shell::switches::cdp(typed, env,
  debug, devtools)` takes the launch's `--cdp` and the app's `Window {
  devtools }`; `aio::cli::watch` needs `T: Send + Sync`;
  `aio::paths::FLAGS` is `[&str; 20]`, naming `--channel`, `--width`,
  `--height`, `--cdp`, `--server-url`, `--connect`, `--strict-pin` and
  `--client` too.
- `aio::Code` is no longer `Copy` (`Code::Other(name)` keeps a code this
  build doesn't know) and `Code::as_str` takes `&self`: a `code` used
  twice is `code.clone()` or matched by reference
  ([migration](docs/migration/README.md#changed-signatures)).
- `air::AttrValue<'a>` and `air::IntoAttr<'a>` take a lifetime, so an
  attribute's value may borrow. An app's own `impl IntoAttr for T` is now
  `impl IntoAttr<'_> for T` returning `AttrValue<'_>`; `Attribute::new`,
  `live`, `derive`, `value` and a component's attributes take
  `IntoAttr<'static>` / `AttrValue<'static>`
  ([migration](docs/migration/README.md#changed-signatures)).
- `effect` returns its `Effect`: a closure that must return `()` writes
  `_ = effect(..)` ([migration](docs/migration/README.md#changed-signatures)).
- `Field { hint }`, `Breadcrumb { separator }` and `EmptyState { icon }`
  are view props (`Option<View>`; text in `rsx!` still works)
  ([migration](docs/migration/README.md#changed-signatures)).
- `Hidden<T>` deserializes for a `T: DeserializeOwned` (it reads the
  withheld marker first), so a `Hidden<&str>` no longer deserializes
  ([migration](docs/migration/README.md#changed-signatures)).
- `aio::cli::Args` reads each flag as the kind its spec gives it: a name
  the spec hasn't, or a read of another kind, panics naming it (was
  `None`) ([migration](docs/migration/README.md#behavior)).
- `aio::health::on_memory` hears every sample while memory is high or
  critical, not only each change of level
  ([migration](docs/migration/README.md#behavior)).
- `[updates] every`: the `dev` channel looks at least every minute and
  `test` every 5 minutes, unless `every_by_channel` names them (as aio)
  ([migration](docs/migration/README.md#behavior)).
- With accounts on, `Http::users` are service keys beside them: a
  `Bearer` that is no session is asked of them on sockets, routes and
  files (aio's `users` next to `auth: true`); before, they were ignored
  ([migration](docs/migration/README.md#behavior)).
- **`ax dev` builds (and `ax test`'s) run the app as its release build
  does**: no debug assertions, no overflow checks, so every
  `cfg!(debug_assertions)` reads as in release. What `ax dev` adds is tooling behind the `dev` features
  (aio, aio-shell, and a new air `dev`), inert until it is used. That
  tooling (the operator door `ax call`, `ax ui` and `ax timetravel` use,
  `AIORT_CDP`, `AIORT_WINDOW_SIZE`, the page's dev mode) is no longer in
  a plain debug build (`cargo run`)
  ([migration](docs/migration/README.md#builds-and-ax)).
- `ax start` builds the app as the release build runs: none of `ax
  dev`'s tooling (no operator door, no DevTools port, the process
  hardened); `--cdp` asks for that tooling
  ([migration](docs/migration/README.md#builds-and-ax)).
- `ax dev`, `ax test` and `ax lint` build for this machine without
  `--target`, in one shared build folder per machine and toolchain: the
  dev binary is `<target>/desktop-dev/<app>`, where it was
  `<target>/<triple>/desktop-dev/<app>`
  ([migration](docs/migration/README.md#builds-and-ax)).
- The connect page's address with no code (and a LAN server that needs
  no code, `aio::connect::open_at`) connects with no key: the app's own
  key never goes to a server nothing verified. A keyed server is paired
  with (a code), or named with its key (`--server-url` with
  `AIORT_TOKEN`, `[client] server`).
- A dev build is now any build with aio's `dev` feature too (`ax dev`'s
  and `ax test`'s, which have no debug assertions): there a log that no
  longer replays refuses the boot (quarantine only in a release), a
  method's panic shows the state it ran on, slow field compares are
  said, `[perf] method` defaults to 16 ms, and a problem report says
  `"build": "dev"` (`debug` and `release` as before).

### Added

- `ax dev` shows a splash window while the first build runs (150 ms after
  it starts): cargo's own count of what it builds and the crates it is
  on, a failed build's errors until a fix is saved, an app that didn't
  start, then the app's window in its place. It is ax's own window on the
  shared runtime, never part of the app; a start with nothing to compile
  shows none; `AIORT_NO_SPLASH=1` leaves it out.
- `ax dev <app> --warm` builds only what `ax dev` starts from; `ax setup
  --warm` does it once for the machine on a scratch app; `ax create` at a
  terminal warms the new app in the background, so its first `ax dev` is
  a start (`--no-warm` or `AIORT_NO_WARM=1`: not).
- Prebuilt libraries for the first build (a prototype): with
  `AIORT_PREBUILT_URL` (an `https://` server) and `AIORT_PREBUILT_KEY`, the
  registry and git libraries of an empty build folder are fetched, checked
  against a signed `SHA256SUMS` and moved in; any failure builds them
  here. `ax dev <app> --warm --pack <dir>` writes them.
- `AIORT_TARGET_DIR`: ax's build folder, winning over `CARGO_TARGET_DIR`.
- `ax prune` names ax 0.2's build folder (unused now) and removes it with
  `--yes`.
- `scripts/parity`: proof that `ax dev`'s build, `ax test` and a release
  build run the app the same; `scripts/dx-metrics --live` also times a
  temporary-copy save, a compile error, its fix, a changed type and a
  start with nothing changed.
- An `ax dev` window's overlay shows the app's own problems and warnings
  from the diagnostic bus (`app: <kind>`, with its tip) beside the page's
  errors.
- Every dev build's window has the time-travel panel on Ctrl+. (aio's
  in every dev app): each `client!` cell's history, Undo, Redo, Pause,
  with no code in the app (`aio::kit::DevTimeTravel`); an app mounting
  its own `TimeTravelPanel` keeps only its own. Proven in a real
  headless Electron window: Chromium's own Ctrl+. shows it, Undo steps
  the cell back.
- A dev build audits the running page as `TestUi` does (aio's dev mode):
  aio's accessibility rules and the WCAG AA contrast check, a second after
  the page changes, each finding said once in the log.
- A dev page warns, once each, of an `#id` its stylesheets style that no
  element has, naming `#main` where the app is mounted (aio's selector
  audit).
- A dev build names a cell field slow to compare: one whose comparison
  after a call takes 0.5 ms or more (`aio::big::SLOW_COMPARE`) is said
  once, ``[hint] field `rows` of cell `ledger` took 2.1 ms to compare:
  make it `aio::Big<…>` ``. Not in a browser page, which has no such
  clock.
- A method that panics says, in a debug build, the state it ran on with
  its log line (aio's error box): as saved, tokens masked, at most 2000
  characters; a cell with `#[redact]` methods keeps it to itself.
- **`aio::Big<T>`: a big cell field shared between states until written**
  (aio's Immer structural sharing). A call's copy of the state shares it,
  and two states that share it are equal without a look, so a step that
  didn't write it costs no copy and no comparison: not in the held run's
  write, the views' changed-field mask, nor an app's own `==`. It reads
  and writes as its value, is saved and sent as it, and may be a
  `#[aio_cell]` field. On the wallet port (1000 accounts) a step's
  comparisons went from 4-9 ms to 0.03 ms, a held key's p50 from
  14.9 to 11.8 ms (aio 59.7 in the same runs), its CPU per key from 19.7
  to 11.9 ms
  ([performance: share big fields](docs/performance.md#7-share-big-fields-aiobig)).
- `ax build --quick`: release builds without LTO, in 16 codegen units,
  for trying, never shipping: the template's `ax build` after a one-line
  change 2.2 s, from 27 s (its binary 7.4 MB, from 5.4). Every target's
  cargo takes the same profile overrides; `--sizes` and a Mac over ssh
  refuse it.
- `ax create --template todo|canvas` (aio's): a saved todo list (add,
  tick, remove, a window-only filter, clear done) and a canvas world
  (`step`, the pure function that moves it, tested; one script draws each
  frame), each with cell and window tests.
- `ax record <app> <file.rs> [range]`: a test of the whole app (aio's `am
  record`), every cell the range touched booted on its state before,
  their calls made in the log's order, each state after asserted.
- `ax ui` cell health says whether each cell is enabled or tripped and its
  effects running or queued; Metrics shows the effect backlog (amui's).
  `ax cost --json` carries both per cell (`enabled`, `effects`).
- `ax build --smoke` / `ax smoke` check the window's page as aio's smoke
  does: every file it names or loaded and every `[build.assets]` file
  answers 200, every declared guest preload attaches in a sandboxed guest
  (a real attach, not only present), and any `REFUSED` line fails it.
- `ax build --smoke` lists every artifact it didn't start, with why
  (`not smoke-tested: notes-1.0.0-windows-x64.zip: built for windows`);
  `--smoke-strict` fails the build on any of them.
- `ax build` and `ax release --app-version v`: built and released as that
  version (`1.2.3`), over `[app] version` and git (aio's `--version`).
- `[build] out` and `ax build`/`ax release --out dir` (aio's `build.out`,
  `--out`): where builds go, and where `ax release`, `ax install` and
  `ax lab` look; every place reads it through one helper.
- A labelled `[build] targets` entry takes its own `platforms`, `title`
  and `ui` (aio's `build.targets.<label>`), and `entry` as aio's spelling
  of `bin`; title and ui are stamped into that target's build.
- `[dev] watch` (aio's `watch: [..]`): the folders `ax dev` watches,
  when no `--watch` says otherwise.
- `ax lab <app> <os> --dist dir`: that folder at `/shared`; `--tunnel`: no
  port published, the viewer forwarded through `docker exec` by `ax` until
  Ctrl-C (aio's `am lab --dist`, `--tunnel`).
- `ax peer --types -`: the Rust consts on stdout (aio's bare `--types`).
- `ax help --all`: every verb, as `--commands` (aio's spelling).
- `ax release --key file`: signed by that key file (its
  `<name>.previous.key` beside it signs the key roster too), aio's
  `publish --key`.
- `ax release --commit` (or `[updates] sign_commit = true`) signs in the
  commit the build was made from.
- `ax release --min-from <v>`: the release installs only over `v` or
  newer. `minFrom` is signed; an older install finds the release
  `blocked` (`2.0.0 installs only over 1.4.10 or newer, and this is
  1.3.2: install 1.4.10 first, then update again`), and nothing gets past
  it, `apply_anyway` and `start_fresh` included. A `minFrom` that isn't a
  version refuses the release.
- Update manifests read forward: an install checks the signature over
  the release exactly as it was signed, then reads past a field it doesn't
  know (`aio::update::check_served`), so a later `ax release`'s fields
  never strand it; one added unsigned still refuses the release. A plain
  `ax release` writes the manifest aio-rs 0.2's installs read; only
  `--min-from` and `--commit` (`[updates] sign_commit = true`) add fields,
  and those need installs on aio-rs 0.3 or newer.
- AppImage delta updates: `ax release --appimage --patch-from <v>` makes
  a one-file patch (zstd against the image), listed as
  `<os>-<arch>.appimage.patches.json`; an app run from an AppImage patches
  its staged copy, else the image it runs from. Before, a patch list for
  an AppImage was written under the bundle's name, where no AppImage
  install looked.
- Updates from a folder: `[updates] url = "file:///mnt/releases/notes"`
  (a share, a USB stick), checked as a host is.
- The `updates` cell's offer says why it is offered (`reason`) and
  whether it moves the data to a newer cell version (`migrates`);
  `progress_of` says which download `progress` measures, the release's
  (`App`) or the Electron runtime it needs (`Runtime`, from 0 again).
- The `updates` cell syncs to the app's clients, served beside its own
  cells (aio syncs it to every client): server paths (`backup`, `retired`)
  stay on the server, any client checks and dismisses, and installing or
  switching channel is an admin's (`role = "admin"`).
  `aio::update::share` serves an app's own.
- The launch flag `--channel=<c>`: the update channel this run follows,
  over `AIORT_UPDATE_CHANNEL` (aio's `--channel`); `aio::paths::Ask`
  has `channel`, and `aio::paths::FLAGS` lists it.
- `--width=<px>` and `--height=<px>` (aio's): one launch's window size.
- **`--client=window|browser|server-only`** decides how one run shows
  the app, over `[app] ui` (aio's `--client`).
- `[app] flags` (aio's `appFlags`): the app's declared launch flags; a
  launch flag one typo from one of them or from aio's own is refused at
  start with the one meant (`aio::paths::misspelled`), any other still
  reaches the app.
- `[app] profiles = false` (aio's `profiles: false`): one home only; a
  launch naming another (`--profile`, `AIORT_PROFILE`, `AIO_PROFILE`,
  `--home`) is refused.
- `[home] dir` (aio's `appDir`): any app's fixed home, absolute or `~/…`,
  under `AIORT_DATA` and `--instance`; `aio::paths::plan_in` takes the
  app's `[home]` rules apart from its port.
- `AIORT_PORT`: the port a serving app listens on, the variable form of
  `--port` (aio's `AIO_PORT`); the boot report names it.
- `AIORT_INSTALL_ROOT` (aio's `AIO_INSTALL_ROOT`): where `install.sh`
  puts a Linux bundle; `uninstall.sh`, `ax installed`, `ax remove` follow
  it, and the installed app's updater finds its folder by where it runs
  from.
- `AIORT_APPS_DIR` (aio's `AIO_APPS_DIR` for any app): one root for
  every app's home, `<dir>/<id>`.
- `[log] dir` (aio's `logging.dir`): the logs of the app's own home
  elsewhere; a profile, an instance or a sandbox keeps its own `logs/`.
- The boot report says the platform (`linux/x86_64`) and the updates in
  one line: channel and who chose it, source, interval, auto or ask
  first; `not configured` without `[updates] url`.
- A second after start the boot report adds what the app opened and
  serves: `cells` (each with its data version), `routes` and
  `serverfns` (aio's boot listing of cells and routes).
- `/__aio/metrics`: `aio_broadcast_bytes_total` and
  `aio_broadcast_messages_total`, the states and patches sent to clients.
- `/__aio/vitals` on a server: each link's liveness (`status`, `gap`,
  `frozenFor`) and payloads (`lastPayloadBytes`, `totalBytes`), each
  served cell's size (`cellSizes`), the cells tripped (`breakers`), and
  the loop's `drainRate`.
- **Structured diagnostics** (aio's `DiagEvent`, `onError` context): a
  `report::Diagnostic` carries the `cell` and `call` it happened in and
  the `numbers` behind it (a budget's `took_ms`, `budget_ms`); a report
  carries them too ([errors](docs/debugging/errors.md)).
- **aio's error codes on refusals**: `REDUCE_ERROR` (a method panicked),
  `INIT_ERROR`, `QUEUE_OVERFLOW`, `DISPATCH_CLOSED`, `DISPATCH_ABORTED`,
  `DISPATCH_LOOP`, `PERSIST_ERROR` beside `ACCESS_DENIED`,
  `ACTION_REFUSED`, `CONNECTION_LOST` and `TX_CONFLICT`; a code this build
  doesn't know is kept as `Code::Other(name)` (aio's `errorCode`), and
  `aio::error_summary` gives one line (aio's `errorSummary`)
  ([errors](docs/debugging/errors.md#the-codes)).
- **A refusal's log line names its fix**
  (`permission "midi" DENIED to the app's own page: Window { permissions:
  &["midi"] } grants it`), and each kind of refusal stops after 32
  different lines, saying so once, while the others go on.
- `[data] snapshot_every`: the store's good copy made again while the app
  runs (aio's rolling snapshot that `checkIntegrityOnBoot` restores from),
  so a damaged store loses at most that much; each copy passes
  `quick_check` before it replaces the last.
- **`Db::snapshot` is aio's rolling snapshot**: the copy is made beside
  the target, checked with `quick_check`, synced and renamed over it, so
  one path on a timer always holds the last good copy (an existing
  target was refused before).
- **`aio::db::Opts::readonly`** (aio's `createDB({ readonly })`): a file
  opened read-only; every write is refused
  ([SQL](docs/persistence/sql.md)).
- **`[data] only_persist = true`** (aio's `cellDefaults: { persist:
  "none" }`): only `#[cell(persist)]` cells are saved; every other cell
  opens in memory ([aio.toml](docs/reference/aio-toml.md)).
- **`#[cell(persist = false)]`** (aio's `persist: "none"`): the cell is
  never saved, also opened on a file; it starts from its defaults on
  every launch. A cell without it is saved where it is opened, as before
  ([persistence](docs/persistence/README.md)).
- **`#[cell(recovered = f)]`** (aio's `onCheckpointRestore` returning a
  state): when the store came back from a damaged file, `f(state,
  &aio::Recovered)` returns the state to boot on, logged as a `$restore`
  event ([persistence](docs/persistence/README.md#how-the-store-works)).
- `#[cell(redact)]` (aio's `redactActions: ["vault:*"]`): every method of
  the cell is `#[redact]`; `aio::CellData::REDACT`.
- **`#[cell(transaction)]` tracks reads, as aio's `transaction: true`
  does**: `#[methods]` finds what an async method reads in its body. A
  field it only assigns (`self.f = …`) is a blind write: it never
  conflicts, the last write wins; with `serialize`, only a change to what
  it read is a conflict. A method that passes `self` on or calls a method
  of `self` counts as reading every field, as before
  ([transactions](docs/state/methods.md#transactions)).
- `#[long(ms)]`: an async method's own await ceiling (aio's per-method
  timeout), beside `#[long]` (none) and `[perf] call_ceiling` (the app's).
- **`#[skip_if_running]` on an async method** (aio's `skipIfRunning` on
  a schedule set from a method): a tick of any schedule of it, declared or
  set by `cx.every`/`cx.after`/`cx.cron`, is skipped while it runs; ten
  skipped in a row are said once (`schedule:skipping`)
  ([scheduling](docs/state/scheduling.md)).
- `#[skip_travel]` on a method (aio's `skipActions`): time travel's undo,
  redo and timeline pass over its events, which stay in the log.
- `[history] travel = false` (aio's `diagnostics.dev.timeTravel: false`):
  every time-travel step is refused.
- An async method sends its caller pieces while it works with
  `cx.part(x)`, and `Remote::stream(method, args, on_part)` receives them
  in order before the end (aio's `emitChunk` and `peer().stream()`);
  other callers get none.
- `aio::merge::Merge::Keys` (aio's `lww-per-key`, merged key by key) and
  `Merge::SetRemove` (aio's `set-remove`): a synced copy shows a record or
  a removing set merged while its call waits, with a conflict only where
  both sides changed one key or item their own way.
- **A notification raised in a signed-in user's call is said once to
  reach every user** (a warning on the bus, `tell:every-user`), as aio
  does ([telling people](docs/state/effects.md#telling-people)).
- **aio's two secret tiers on a shared cell**: a field named like a
  secret (`seed`, `token`, `secret`, `key`…) is a build warning, beside the
  refusal of an unambiguous credential; `#[public]` on a field says it is
  meant to be sent (aio's `publicFields`)
  ([visibility](docs/state/visibility.md#credentials-in-a-shared-cell)).
- A `Hidden<T>` field that isn't `#[server]` can be hidden per viewer: a
  `visible` view gives `Hidden::withheld()`, and a read on that viewer's
  copy panics naming the field (aio throws on reading a field the view
  hides), where a plain field reads as a default.
- **The thin client's connect page, on desktop and Android** (aio's
  thin client): a window's client (`Source::for_app` in a binary with
  the kit, as every window app's `main` already calls it) never fails for
  want of a server. With none named, `--connect`, one it can't reach (and
  no copy saved) or one that refuses, the window shows the page in place
  of the app: an address, the app's servers on the LAN, a pairing code,
  the recent servers (`aio::kit::ConnectPage`, `aio::connect`). It goes
  the moment a server answers. `--server-url` names the server for one
  launch ([desktop](docs/clients/desktop.md#the-connect-page)).
- **A paired server whose certificate changed proves it holds the key**
  (aio's `/__aio/pin-proof`) before the key is sent, and is pinned again;
  one that can't is refused. `[client] strict_pin` (or `--strict-pin`,
  aio's `strictPin`) refuses it outright until paired again
  (`aio::pairing::reprove`, `pin_holds`).
- **Discovery asks every network this machine is on** (the limited
  broadcast and each interface's own), lists a machine heard from two of
  its addresses once, and a probe nobody took is an error: `ax discover`
  says why and exits 1, naming macOS's Local Network permission there.
- `Remote::connect_later`, `relink` and `on_unreached`: a copy that waits
  for its server and can be pointed at another, a live link dropped for
  the new one at once.
- **`Remote::token_with(f)`** (aio's connection `token` as a function):
  the token is asked for before each reconnect.
- **A dead credential signs a synced copy out** (aio's "Signed out"):
  `Remote::signed_out()`; the calls waiting are refused with
  `ACCESS_DENIED` and taken off the copy, and new calls are refused until
  a link is made again. A page asks over HTTP whether its credential
  died, where it retried a refused socket forever
  ([offline](docs/persistence/offline.md)).
- **A CLI's synced client says the notifications it gets**
  (`INFO [cli] notify: …`, aio's `connectCli`), never drops them.
- `SignIn` offers single sign-on when the server has an identity
  provider (`sso`, `sso_label`, part `signinSso`). A page goes to the
  provider and back; a desktop or phone app opens the browser and gets the
  session back on a loopback port (`Client::sso`, `Client::sso_done`,
  `POST /__aio/auth/oidc/redeem`), bound to a verifier the app keeps. `Me`
  has `oidc`.
- `Users::resolve_with`: an async users resolver (aio's `resolveUser`)
  that reads the app's state through the handles it captures and may say
  more of the user (`Known::extra`, read by a route with `Req::extra`).
- `[accounts] totp = false` and `cookie = false` (aio's `auth.totp`,
  `auth.cookie`): no second-factor enrollment (`totp_disabled`), no
  session cookie on sign-in; `aio::auth::Policy` has `totp` and `cookie`.
- `[accounts] signup` with `require_verified` and no mail hook
  (`Http::mail`) refuses to serve, naming why (aio's boot refusal):
  no one who signed up could ever sign in.
- **`ax profile <app> --link`**: a browser link carrying the app's key
  (`https://host:port/?token=<key>`, aio's `share:` link), on demand; the
  boot's share line names it, and the key stays out of every log
  ([the key](docs/auth/README.md#the-key)).
- `TestIo::run(argv, main)`: a command-line app's whole run in a test
  (aio's `testIO()`), `args` reading `argv`, `--help`, a refusal and
  `fail` ending the run with their exit code instead of the process.
- `aio::cli::watch` hides the cursor on a terminal (shown again on exit,
  Ctrl+C or SIGTERM) and draws one frame per `TICK` (16 ms), the tick's
  last state.
- `Window { chrome }` (aio's `ui.chrome`): `Chrome::Themed` draws no OS
  frame and puts aio's title bar in the page (drag region, minimize,
  maximize, close, a double click maximizes, the page's title), styled by
  `.aio-titlebar*` and `--aio-titlebar-*`; `Chrome::None` leaves the app
  to draw its own.
- **DevTools in a release build, only where the app allows it**:
  `Window { devtools: true }` gives F12, Ctrl+Shift+I and the launch's
  `--cdp=<port>`; never from the environment.
- **Child windows as aio's**: `Child { unsandboxed: true }`, allowed by
  `Web { unsandboxed_windows: true }` and said in the log, else refused
  with the reason; `Child { permissions }`, what its page may hold on its
  own origin.
- **A refused guest preload reaches the page**:
  `GuestEvent::PreloadRefused { preload, reason }` and the window's
  `aio:guest-preload-refused` event.
- `aio::kit::run_js(id, js)` runs a script in a `Browser`'s guest and
  answers its value (`executeJavaScript`); `Go::Css` adds a stylesheet
  (`insertCSS`), `Go::Zoom` (`setZoomFactor`), `Go::DevTools`.
- An icon frame of `Tell::Icon` may be the app's URL path of a
  `[build] assets` file (`"/icons/busy.png"`, aio's `appIcon()` app URL).
- A web build's page sends its console to the server that serves it in a
  release too (aio's client log): `[page]` lines in the app's log, 100 a
  second at most; `[server] page_log = false` takes none.
- `if let` (and `else if let`, `let` chains) and `match` (guards,
  nested) in `rsx!`, which 0.2.0 refused: the arm's view is made again
  when another arm matches or what its pattern binds changes; an arm
  that binds nothing keeps its view and state. `ax lint` checks a
  `match`'s arms as branches. `while` and `loop` stay refused: a view
  says what shows, and a `for` over the items lists it.
- An attribute takes any string a hole makes: `title: t(&x)` (a borrow
  of the hole's own clone), a `Cow<str>`, an `Option<&String>`. A
  borrowed value is compared with the last one and copied only when it
  changed.
- `aio::ui::prelude::on_change(read, |next, prev| ..)` (aio's
  `watch(source, fn)` and `on()`) and `untrack`.
- `effect` returns an `Effect` (`dispose()` stops it); `effect_quiet` is
  deaf to its own writes (aio's default `effect`; air's `effect` is aio's
  `rerunOnSelfWrite: true`).
- `ErrorBoundary`'s fallback may try again: `retry()` gives its `Retry`,
  `r.retry()` makes the children anew (aio's boundary reset).
- `Resource::mutate(v)` shows a value at once and `Resource::dispose()`
  loads no more (aio's `resource()`).
- `Motion::ticking(f)`: `f(t, u)` each frame while a transition plays
  (aio's `TransitionFn` `tick`).
- `Field`'s `hint`, `Breadcrumb`'s `separator` and `EmptyState`'s `icon`
  take text, state or any view; `Opt::view` shows any view beside a radio
  (aio's any-view props).
- `Form::bind_check` binds a bool field to a `Checkbox` or `Switch`,
  `Form::bind_parsed` a number (any `FromStr`) to an `Input`, and
  `RadioGroup` takes `bind` (aio's `form.bind` for every field type).
- `Portal { target }` draws in a named `PortalHost { name }` anywhere on
  the page (aio's `Portal target`).
- `Link { active_style }` (aio's `activeStyle`); `Link`'s `to` and `class`
  follow state.
- `Redirect { push: true }` keeps the redirecting place in the history
  (aio's `replace: false`).
- A web page under a base path (`<base href="/app/">`) routes from it:
  the router takes the base off the address and puts it back (aio's route
  base).
- `Tooltip` `Placement::Left` and `Right` (aio had top and bottom only).
- `aio::kit::use_window_listener(kind, f)`: any DOM event type the window
  hears, each one, with no throttle (aio's `onWindowEvent(type)`).
- `aio::held::Held` and `aio::kit::use_held` in a browser page (a web
  build), as on the desktop (aio's `useResource` in a page).
- **`ax release` warns** in one line when a release names its commit
  (`--commit`, `[updates] sign_commit`) or a `minFrom`: installs on
  aio-rs older than 0.3 can't read it; publish a plain bridge release
  first ([releases](docs/build/release.md)).
- `ax release --aio --target <triple>`: another target this machine
  builds, so an arm64 Mac makes both Mac archives of a release by hand
  (`--target x86_64-apple-darwin`).

### Changed

- **`ax dev` lands a Rust edit in ~0.3 s** (the template's view logic
  0.51 → 0.27 s, a cell method 0.59 → 0.40 s, save to screen; aio's `am
  dev` 0.41 and 0.84 s on the same machine,
  [comparison](docs/comparison.md#the-edit-loop-next-to-aios-am-dev)). A
  patch compiles from the first save, kept if the burst was just that
  save as the compile read it. A library's patch goes in without
  compiling the launcher binary (its running objects are linked in as they
  are); the launcher is compiled after: when its objects come out as the
  running ones nothing more is sent, else a second patch carries them.
- **The start after an `ax dev` session launches at once** (0.35 s, was
  1.1 s): once a patched session is quiet for 2 s, ax brings the next
  start's fat build up to date behind it at low priority (nice 10;
  Windows below normal), linked beside the running binary, stopped by a
  save. A session that ends behind it, by Ctrl-C, SIGTERM, the terminal
  or console closing too, starts `ax dev <app> --warm` in the background.
- A start with nothing changed runs the last build as it is: no rebuild,
  no link (1.4 s → 0.5 s to the window).
- **`ax setup` builds aio-rs in the background** at a terminal (the
  installers' last step): an app's first start compiles only its own
  crates (1.7 s, was 24 s); one started meanwhile waits on cargo's lock
  and builds nothing twice. `--check`, no terminal and `AIORT_NO_WARM=1`
  leave it out.
- One shared build folder per machine and toolchain, in aio's cache home
  (`~/.cache/aio-rt/target/<toolchain>` on Linux), named by the
  toolchain of the workspace ax runs in: aio-rs is compiled once for
  every app; two toolchains never thrash one folder.
- `ax dev`, `ax test` and `ax lint` build for this machine without
  `--target`: the libraries a build script or macro shares with the app
  (libc, serde, base64…) build once, not twice. The template's first
  `ax dev` build 68 → 62 CPU-s, 26 → 22 s (4 jobs).
- A changed type, static, signature or item-level macro call restarts the
  app instead of patching it (its cells come back from their log); a new
  function in a module, a new test or a body edit is still patched, and
  items declared in a function's body count too.
- A save while a build runs stops that build (cargo and every rustc it
  started) and starts the next at once on the newer code.
- aio's lint of a save runs beside the patch, not before it.
- cargo's words as they come under `ax dev`, its progress bar on a
  terminal, a warning already shown said again in one line.
- The boot report in one line on `ax dev`'s terminal (`--verbose`: every
  row); Chromium's D-Bus chatter is left out.
- `ax uninstall --tools` also takes the shared build folders and ax 0.2's.
- An `am` verb typed from habit is refused with its exact `ax` form:
  `instances`, `watch`, `actions`, `client`, `compile`, `publish`,
  `migrate`, `link` (each naming its verb), `check`, `where` and `add`
  (what does their job), beside `dispatch`, `fix` and `theme`.
- Smaller code per view: a hole's closure is behind a one-entry vtable
  (no `FnMut`/`FnOnce` shims), `memo` is generic over its value, not
  its closure, and a list's row work is one copy for every item type.
  The bench's 50-view crate (`crates/air-bench`): release `.text`
  1.41 → 1.16 MB, debug binary 17.5 → 15.2 MB, LLVM IR 1.15 M → 0.96 M
  lines (`scripts/air-ir`'s limit 25 000 → 21 000 a view). Mounting and
  updating 1000 rows takes as long as before.
- air: the rows that leave a list stop at once and what they held is
  dropped after the frame is sent (`air::drop_left`, the next event at
  the latest), and a hole that reads nothing is run once and never
  boxed. A jump over 1000 rows (End on the wallet port): the 60 rows'
  mount 3.1-4.1 → 2.1-3.3 ms, the app's work for the key 4.7-8 →
  3.9-5.5 ms; key to paint, stamped, End 13.5 / 19.6 ms (aio 13.5 /
  20.4), Tab 13.1 → 11.6 ms (aio 9.8); `air-bench` held key p50 1.2 →
  1.1 ms.
- A web build (`ax build --web`) is 8% smaller: the kit's stylesheet and
  air's interpreter are built into the wasm without comments or
  indentation, the theme's tokens are printed without float formatting
  (its code no longer in the page), and wasm-bindgen's script loses its
  indentation and comment lines. The template's site 454 → 418 KB (wasm
  408 → 378 KB; `scripts/dx-metrics`' `air_web_b` 461,818 → 425,603 B,
  under its limit again); a screenshot of its page is the same, pixel
  for pixel.
- A desktop app's binary is 60 KB (1%) smaller: zstd, which reads delta
  updates, is built small (its `thin` feature); the template's 5.42 →
  5.36 MB, its AppImage 3.61 → 3.58 MB. `scripts/slim-metrics --check`
  fails when the feature is off (deps.toml `[kept-features]`).
- `aio::health::on_memory`'s `MemoryReport` says the `trend` (`Rising`,
  `Stable`, `Falling`), as aio's `onMemoryPressure`.
- **A client's server is reached without a `[capabilities] network`
  entry** (aio's thin client): the one the person picks on the connect
  page or pairs with, `--server-url`, or `[client] server`; that host and
  port alone (`aio::capabilities::grant`). Every other host still needs
  one, and `[client] server` no longer fails the build without it.
- An app's own update runtime (`aio::update::install` before start) keeps
  the `updates` cell, with or without `[updates] url`, and the built-in
  checks stay out; aio-rs 0.2 replaced it with the built-in one.
- A cell whose log no longer replays is quarantined in a release build
  (aio's): it runs at its last snapshot, refuses calls with
  `PERSIST_ERROR`, serves no synced client and keeps its log for a fixed
  build (`Store::quarantined`); a debug build still refuses the boot.
  `aio::testing::quarantine` sets it in a test.
- A problem report's state is screened by `visible` as a client with the
  key sees it (aio's screening); mid-panic a cell with `visible` is
  withheld, since its code is not run then.
- A `Hidden<T>` that a copy or view doesn't have serializes as
  `{"$hidden": true}` instead of `null`, so a `Hidden<Option<T>>` keeps
  its `None`.
- A known user whose re-checked token says another role keeps the open
  socket and sees the new role's view at once (aio's push); before, the
  socket closed and reconnected.
- `#[ttl(ms)]` answers network callers too, each from an answer kept for
  that caller (user and role): before, a network call always ran again.
- docs/build: release build time against binary size, per LTO setting
  (the template's fat LTO: 27 s for a one-line change, the smallest
  binary; without LTO: 2.1 s, 37% bigger), and how to try a release
  build quickly without shipping it.
- docs/aio-vs-aio-rs.md: key to paint by two clocks, the frame's stamp
  and when it ran (aio's End: stamped 12 ms, ran 224 ms after the key).
- DevTools refusals and docs say what decides: an `ax dev` build
  (feature `dev`) has DevTools and reads `AIORT_CDP`; any other build (a
  release, a plain `cargo build`) only with `Window { devtools: true }`
  and the typed `--cdp`.
- `aio::Big` and docs/performance.md state its rule: plain data only,
  never one that changes behind `&` (`Cell`, `RefCell`, `Mutex`,
  atomics), whose writes would reach the states before the call and stay
  unseen.
- A saved copy's calls that can't be sent are kept beside its file under
  a name with the time (`copy.orphan-<cell>-v<n>-<ms>`, in a page
  `<key>.orphan-v<n>`, then `-2`…), never over an earlier set.
- A timed snapshot (`[data] snapshot_every`) runs once per store,
  however many cells boot on it, and ends when the store's file is gone.
- **The template app's binary is 0.74 MB smaller** (5.71 → 4.97 MB, its
  AppImage 3.75 → 3.41 MB and `.tar.gz` 2.97 → 2.61 MB;
  `scripts/dx-metrics`): an app carries only what it uses. The updater
  (aio-rs-shell's `updates`) is in an app's build only when its aio.toml
  has an `[updates] url`: `ax build`, `ax release` and `ax dev` turn it
  on by themselves, as they do `native-splash` for a `[build.splash]`.
  An app that brings its own update runtime (`aio::update::install`) and
  turned the shell's default features off names `updates`
  ([migration](docs/migration/README.md#builds-and-ax)).
- The connect page is in a binary only with aio's `server` (a client's,
  the only one that shows it), and `DevTimeTravel`'s registry only with
  aio's `dev` (`ax dev`'s builds).
- `ax build --web`: a standalone app's page sends its console nowhere
  (it has no server to take it; it posted to whatever host served the
  site); an app with a server and `[server] page_log` still sends it.
- `Merge::Keys` builds its record without sorting the keys: ~13 KB less
  code in every app (the template's web build back under its limit).
- `ax create` that can't write `Cargo.lock` (offline, an aio-rs release
  not there yet) says cargo's cause in one line and what to do, not
  cargo's whole error chain.
- `ax release --aio` no longer lists the Android keystore among its
  signatures: `ax` has no APK.

### Fixed

- A compile error in a patch is said once and shown on the window; the
  app runs on and the next save patches again (it no longer went on to
  two full rebuilds that failed the same way).
- A save made as a temporary copy renamed over the file (`sed -i`,
  safe-write editors, agents' write tools) is no longer a rebuild and a
  restart.
- A panic in the window's views is no longer taken for the person closing
  it: the session waits for a fix.
- A first build that fails still opens the window, on the last good build
  (the fat binary kept from its last link, never a half-written file), the
  errors on it.
- Markup saved after a save made during the first build reaches the
  window (it was told against the code before that save).
- Ctrl-C at `ax dev`, or its terminal closing, now stops every cargo and
  rustc it started.
- `ax create`'s background warm-up and an `ax dev` no longer race on the
  same fat build (one waits for the other); on Windows the warm-up is
  detached from the console.
- `ax setup --warm` makes its scratch app again when another ax or
  toolchain pin made it.
- A global whose type a hot-patch changed starts again from its first
  value (air with `dev`); any other build still stops on it.
- `AIORT_NO_SPLASH=0` and `AIORT_NO_WARM=0` mean "on", as unset.
- A hole that borrows a temporary it makes (`{t(&sig.get())}`,
  `title: t(&sig.get())`) compiles (was E0716).
- An app whose `main` returned an error lost that line (`Error: …`,
  printed after `main`) from its log and terminal: the log's copier is now
  finished at the process's exit too (C's `exit`; a second at most). `ax
  dev` then says an app that ended by its own reason, in the terminal's
  `ended` line and on the splash.
- `ax dev` on macOS reads a freshly linked binary through before it
  starts it: the system's first-start check of a new binary no longer
  reads it from disk slowly (a 60 MB binary's first start ~0.65 s instead
  of ~1.15 s).
- A stop (`ax stop`, a closed window, SIGTERM, `ax dev`'s restart)
  snapshots each persisted cell, and `ax dev` snapshots them before every
  hot-patch (`Handle::checkpoint`): the next start no longer replays calls
  made before an edit through the edited code (a counter came back 116
  for 109 clicks).
- A launch while the app's instance is stopping (`ax dev` started again
  at once, a double-click during a quit) is no longer handed to the
  instance that is going away and lost, nor refused: that instance
  answers that it is ending (or its door is already gone), and the launch
  starts as soon as it has let go of the app's lock (30 s at most, then
  it says who holds it). It made `scripts/dx-metrics`' `dev_restart_s`
  fail now and then: the new app exited 0 at once, its launch handed
  over, or exited 1, "the app is running but not answering".
- **A replayed library's code is all in its patch** on macOS and Linux
  arm64: its rlib went to the linker whole, which takes only the members
  something in the patch calls, so code reached otherwise (a view's
  function, by pointer) stayed the old one; its objects are linked now,
  as on Linux x86_64 and Windows.
- **`ax dev` never keeps a hot patch's library as cargo's build.** A
  patch replays a library into the build folder; a source later put back
  with its old modification time (a `git checkout`, a copy) left cargo
  trusting the patched code, and the next session started on it. The
  replayed libraries' fingerprints are now dropped, so cargo builds them
  again.
- **A server names its app (`[app] id`) to a pairing device and on the
  LAN**, not its cell's id: `ax pair <app>` and the connect page pair with
  an app whose cell has another id (the template's `counter`), as aio's
  `appId`.
- **Calls queued offline on another version of the cell are kept**: a
  saved copy this build can't use keeps its waiting calls beside it
  (`<file>.orphan-<cell>-v<n>`, in a page `<key>.orphan-v<n>`) and says so
  (`sync:orphan-queue`, aio's `sync-orphan-queue`); they were dropped
  silently ([offline](docs/persistence/offline.md)).
- **`Oidc::redirect_uri` is checked at boot**: one that isn't an absolute
  `http(s)://` URL stops the boot (it reached the provider as it was),
  and the first sign-in logs the `redirect_uri` it sends, as aio does.
- **`#[mode(first)]` joins only a running call of the same caller with
  the same arguments**, as aio's `"first"`: `scan("/b")` no longer gets
  `scan("/a")`'s answer, it runs beside it. `cx.abort("scan")` still
  stops every call of `scan`.
- **A declared `skip_if_running` schedule of a `#[mode(first)]` method
  skips again**: its effect is keyed by its arguments since `#[mode(first)]`
  joins by them, and the check now finds it.
- **An exposed app answers to this machine's own name**
  (`http://<hostname>:<port>/` from the LAN), as aio does; it was 403
  unless listed in `[server] hosts`. `aio::gate::machine_name()` says it.
- **`Remote::merge` refuses a field the cell doesn't have** (a panic
  naming its fields, aio's typo check); a misspelt one merged nothing.
- **An aio `state.db` keeps the app's own `PRAGMA user_version`.** aio
  leaves it to the app; aio-rs stamped its own layout there, so a file
  the app had set to 1 failed to boot (a duplicate column), one above 2
  was refused as newer, and the app's migrations lost their stamp. In an
  aio file aio-rs now reads its layout from its own tables and never
  writes `user_version`; `ax events`, `ax update` and the data gate read
  it the same way.
- A server's door (`ax stop`, later launches) tells a launch that comes
  once a stop is asked that the app is ending, so it waits for the lock
  instead of being handed to an instance about to go. New:
  `aio::lifecycle::stopping()`.
- Rows that left a list are dropped once their frame is out on the web
  build and in `TestUi` and `air::testing::TestPage` too (as in a
  window), not at the next event: a page with no events kept them.
- A `match` or `if let` arm in `rsx!` whose pattern names a path
  (`crate::Tab::A`, `self::…`), a struct field (`{ x: 0 }`) or a tuple
  struct binds nothing, so its view and state are kept while it matches;
  only a real binding (`x`, `x @ …`, `{ x }`) makes it again on each
  change. The captures of a `match` share the rule.
- `effect_quiet` is deaf to its own writes made under `untrack` too:
  they no longer run it again (a loop).
- A `Users` resolver is always asked off the server's async threads
  (sockets, the UI socket, routes): an async resolver
  (`Users::resolve_with`) that awaits what a `current_thread` runtime
  drives no longer deadlocks it.
- **Calls made offline are never lost to a refusal.** Only a refused key
  (the server's 401) signs a synced copy out; another refusal (a server
  of another cell picked on the connect page, a plain link a phone won't
  use, a full server) keeps the waiting calls and stops until the copy
  is pointed elsewhere. A signed-out saved copy keeps its waiting calls
  beside its file (`copy.signed-out-<ms>`) and says so
  (`sync:signed-out-queue`) instead of deleting them
  ([offline](docs/persistence/offline.md)).
- A streamed call dropped from a full queue or refused at a sign-out
  lets go of its piece handler.
- A timed snapshot no longer races a cell's boot or another snapshot on
  the store's half-made good copy (a later recovery could restore a
  damaged one).
- A quarantined cell boots its snapshot repaired as any boot's
  (`restore`, `recovered`), labelled with the snapshot's event, not the
  log's last.
- A staged release keeps its manifest exactly as served, so its
  signature still holds over fields this build doesn't know.
- A served manifest's signature is checked before its release is read.
- A debug build logs what each call changed at `debug` level again
  (`[diff]`), as `ax dev`'s does.
- An update source `file://host/share` (another host) is refused, never
  read as a path relative to where the app runs.
- `ax dev` stops a stale build when ax was started with Ctrl-C ignored
  (`nohup`, a background job): cargo starts with SIGINT and SIGTERM at
  their defaults, so the stop reaches it and its rustc calls.
- `#[methods]` refuses a cell method named `checkpoint`: a handle's own
  `checkpoint` would hide it.
- `TestUi`'s window is drawn at 1 CSS pixel to a device pixel on a HiDPI
  host (a Retina Mac): shots, wheel steps and zoom are the same on every
  machine.
- `aio.toml`'s `[home] dir`, `[log] dir` and `[server] cert` / `key`
  take any OS's absolute path (`/srv/notes`, `C:\notes`, `\\host\share`)
  on every build host, as an app may be built for another OS; the app
  refuses a `[home] dir` or `[log] dir` that isn't absolute where it
  runs, naming the key. Before, a Linux path failed the build on Windows
  and the other way round.
- `[dev] watch` refuses a Windows drive or root (`C:x`, `\x`) on every
  build host, not only on Windows.
- `ci-windows.sh` no longer runs the hot-patch test on the remote
  Windows: it builds a fixture with cargo from the checkout, which isn't
  there. GitHub CI's Windows job runs it natively.
- A saved copy (`Remote::connect_saved`) no longer loses a call made
  offline when the process ends right after it: the last copy dropped,
  `aio::shutdown` (a SIGTERM, a window closed) and the process's exit (a
  return from `main`, `std::process::exit`, Windows included) write its
  last save first, in that thread, bounded. Saves are written by one
  writer per file, in order: a copy dropped and opened again at once
  starts from its newest save, and a copy still closing never saves an
  older state over the new one's. A call still never waits for the disk.
- Each sign-out's `sync:signed-out-queue` (and each `sync:orphan-queue`)
  reaches `report::subscribe`, even within `QUIET_MS` of another: the
  message that says where the kept calls are is held back only as an
  exact repeat.
- `ax build --sizes` builds with the release build's features: an app
  with a `[build.splash]` was sized without its splash.
- The accessibility check no longer flags a `<button>` without `type`
  outside a `<form>` (there it submits nothing): the template's buttons
  no longer warn on its first `ax dev`.
- The kit's header and footer rules matched `#root>header`, an element
  aio never makes: they match the app's `#main` now, and the page no
  longer warns that the stylesheet styles `#root`.
- Chromium's tray asking a missing D-Bus for a tray host is dropped as
  the rest of its no-bus chatter is, in that exact shape only.
- App bundles (`.tar.gz`) and aio-rs's own archives store their files as
  owned by 0:0, with no user or group name: the packer's account stays
  on their machine. The `ax` in aio-rs's archives is `rwxr-xr-x`
  whatever the packing machine's umask (a strict one left it runnable
  by its owner only).
- Two `ax build` runs of one app no longer pack over each other in its
  `dist/`: the second waits for the first, and says so.

### Security

- Prebuilt libraries are fetched only over `https://` and only with a
  signature key to check (`AIORT_PREBUILT_KEY`); an archive is checked
  whole (its paths, no links, at most 1 GB a file and 8 GB in all, within
  5 minutes) and unpacked apart before anything reaches the build folder.
  A pack holds one build's units only, with no path of the machine that
  made it, and leaves out every package with native build output and
  those built on it.
- `POST /__aio/log` (`[server] page_log`) takes lines only from who may
  read health: anonymous on this machine alone, else the key (a bearer,
  `?token=` or the page's key cookie) or a session. Its pace is per
  client, and a page's line holds no escapes, colour included.
- A paired server whose certificate changed is never asked to prove a
  weak app key (`aio::pairing::reprove`): the client's half would let
  whoever answers guess it offline. Pair again.
- A pairing from the connect page that fails (or finds another app) no
  longer leaves its address reachable past `[capabilities] network`.
- An app's provider sign-in (`oidc/start?port=…&claim=…`) asks the
  person in the browser first; going on needs a tag tied to that
  browser's binder cookie, the port and the claim. A link made by
  someone else can no longer send a session to another user's port on a
  shared machine.
- `--server-url …?token=<key>` warns: a command line is seen by every
  user of the machine. The docs give the key in `AIORT_TOKEN` (or
  `data/sync.token`) instead.
- An unsandboxed child window (`Child { unsandboxed: true }`) no longer
  shares the sandboxed ones' session: unset, its partition is
  `persist:aio-child-unsandboxed`, and `persist:aio-child` is refused
  for it.
- A client of the `updates` cell no longer sees server paths in `error`
  or `failed` (an install dir, a `file://` source): each word naming a
  path is said as `…`.
## [0.2.0] - 2026-11-02

aio-rs draws its views with air, its own fine-grained renderer, and
Dioxus is gone: a view's body runs once and its holes follow state. An
app on 0.1 moves with the [migration guide's 0.1 → 0.2
section](docs/migration/README.md#8-01--02-dioxus-is-gone) and
`scripts/aio-ui-migrate`.

### Breaking

- **Dioxus is gone: air is aio-rs's one renderer** (air phase 5,
  docs/design/air.md). Every Dioxus crate (dioxus, dioxus-*,
  generational-box, subsecond) is out of the graph: the lock holds 253
  packages, from 327; an app's whole graph (`app kit`) 76 crates, from
  141; aio-rs-cli 146, from 211 (`deps.toml [ceilings]`). Feature `kit` is
  air; `air` stays, a name for `kit`; `liveview` is gone. aio-rs-shell has
  no `dioxus` feature, `ax dev` needs no dx (`ax setup` installs none),
  and no `--dioxus` lane is left in `scripts/dx-metrics`,
  `scripts/android-gate` or GitHub CI. No public signature names a Dioxus
  type ([migration: 0.1 → 0.2](docs/migration/README.md#8-01--02-dioxus-is-gone),
  a before → after table).
- A view's body runs once; what shows state is a hole (a text, an
  attribute, a `{child}`) that runs again when what it reads changes. A
  value read in the body (`let s = shop();` then `"{s.stock}"`) is read
  once: a dev build says where (`hint`). A component's prop follows its
  caller only as a `Signal`, a `Part` or a `Prop<T>`.
- `rsx!` refuses `if let`, `match`, `while` and `loop` nodes (a bool, a
  `{match ..}` hole) and a `for` row without `key:` on its first node.
- `aio-rs-hotpatch` (`aio_hotpatch::HotFn`, `JumpTable`, `apply_patch`)
  replaces subsecond in an app's dev build: the same jump table as
  dioxus-cli 0.7.10's, read by `ax dev`.
- `ax components`: each component's key, how many times its body ran and
  how many times its holes wrote (`updates`), where 0.1 gave renders and
  their time.
- The page scripts made for Dioxus's interpreter are gone from
  `aio::page`: `WIRE`, `TYPING`, `SET_FOCUS`, `FILE_INPUT`.

### Added

- air: a file input's picked files reach the views, read whole by the
  page: `e.files()` on its `input`/`change` and on its form's `submit`
  (`FileData`: `name`, `size`, `content_type`, `last_modified`, `field`,
  `read_bytes().await`, `read_string().await`, as 0.1's), in order
  with the events after them; `TestUi::pick_files` picks them in a test.
- `ax components --renders` on air: the last 200 renders as they happened
  (each body run, `mount` or `signal`, and each hole rewrite, `signal`),
  by component and key, timed, and how many in all; `air::renders()`
  gives the same in a test. A debug build logs them (a browser's wasm
  and a release don't).
- **TS21: the published crates' public API is checked in**
  (`scripts/api/<crate>.txt`, from rustdoc's JSON): `scripts/public-api
  --check` in `./ci.sh lint` fails on a change not written there, and on
  any item naming aio-rs 0.1's renderer.
- **The app's routes in its window with no TCP port** (aio's `aio://app/<path>`
  over the app socket): a standalone or client-server app whose
  `Source::for_app_with` serves a path (routes, `[server] dirs`, blobs)
  answers its window's `fetch`, `<img>` and streams over a private socket
  (a Unix socket, a named pipe on Windows) that admits only the Electron
  process aio-shell spawned; no window, no answer. The window's side is
  aio's `socketFetch` (6 connections, small and error bodies read at once,
  streams both ways, 504 after 30 s with no first byte,
  `AIO_SOCKET_TIMEOUT_MS`). New: `aio::http::serve_window`,
  `aio::ipc::Only::window`, `aio::ipc::window_http`. No new dependency
  (axum's own server, already built for `[server] listen`).
- **`ax dev` hot-patches Rust on Windows too** (an app on air, x86_64,
  MSVC or MinGW): the fat binary is linked at a fixed base below 4 GiB
  with a COFF symbol table (rust-lld for MSVC, its PDB kept), each patch
  is a DLL linked at a fixed base the app names (`Aio.aslr`'s `base`, a
  free span near the binary), and patched objects use the running
  binary's writable statics and thread-locals, so state is kept as on
  Linux. A patch that can't load there fails to load, never misresolves:
  ax rebuilds. Measured on a Windows 11 VM: 0.34–0.44 s a patch against a
  0.64 s rebuild that also restarts the app.
- **The splash drawn by the OS before Electron starts, at every start**
  (aio's splash): GTK 3 over FFI on Linux (opened at run time, no new
  crate), Cocoa on macOS, Windows Forms on Windows (for a download; when
  Electron is here its main process draws it, as aio's). A first start's
  Electron download runs on it, with its bar and a ✕ that cancels it.
  New `[build.splash]` keys: `position`, `follow_window`, `shadow`,
  `window_shadow`, `cancel`, `progress`, `bar_style`, `bar_height`,
  `bar_position`, `bar_radius`. `ax build` builds it in for an app with a
  `[build.splash]` (aio-rs-shell's `native-splash` feature), so an app
  without one carries none of it. `Window { splash_show }` may take 50 ms;
  one that panics or takes longer leaves the build's `show`, said
  ([desktop](docs/clients/desktop.md#the-splash)).
- **Prebuilt `ax` for macOS** (arm64 and x86_64): the release workflow
  (`.github/workflows/release.yml`) builds and smokes `ax` on a macOS
  runner of each CPU beside Linux and Windows, pins every archive in
  `install.sh` / `install.ps1`, writes `SHA256SUMS`, installs it with the
  one-line installer on each OS, and on a tag makes a draft release; a
  manual or pull-request run is a dry run.
- `scripts/update-proof`, in GitHub CI on Linux, macOS and Windows: a
  sample app installed from its bundle, updated through a signed patch,
  then a broken update rolled back with its data read back.
- `scripts/android-gate`, required before a release: a throwaway AVD on
  port 5600, a sample APK started and upgraded in place with its data kept.
- `scripts/numbers`: the README's and docs' numbers measured again, beside
  the published ones, with the machine.
- [When to use aio-rs, and when not](docs/basics/when.md), linked from the
  README's top: what it is for, what not (SEO, CDN, edge), pinning the tag,
  which parts are experimental.
- **Sessions without accounts** (aio's `sessions: true`): `[accounts]
  sessions = true` keeps the session store with no users and no login
  doors; the app issues sessions (`auth::serving()`'s `issue`), and a
  session is that user on every door (`Users::sessions`, composing with
  `Http::users`).
- **A user's token is re-checked on its open socket** (aio's
  `users:`/`resolveUser` re-check): every 5 s and at once on a revoke; one
  no longer resolved (or a panicking resolver, or a changed role) closes
  the socket; a resolver slower than 3 s keeps the last verdict.
- `--tls-cert`, `--tls-key` and `--no-tls` launch flags (aio's), over
  `[server] cert`, `key` and `tls`.
- **Vitals on the bus, as one snapshot** (aio's `onDiagnostic`, hints):
  each layer's step is `vitals:loop`, `vitals:transport` or
  `vitals:render` on the bus; the loop, the worst link (and whether it is
  on loopback) and the window's paint feed one snapshot, so the
  transport, client-main-thread, slow-call and freeze-recover hints fire.
  `GET /__aio/vitals` and `ax vitals <app>` say every layer and the
  likely cause (also in `health.json`).
- Bus diagnostics carry `severity` and `tip`, and `Diagnostic::code()`
  types them (aio's severity, fix and error object); a degraded part
  that works again is `degraded-recovered:<part>` (`Code::Recovered`).
- `aio::health::on_memory(|report| ..)` (aio's `onMemoryPressure`) and
  `[memory] every` (aio's `memory.interval`).
- `[log] per_run`: each run starts fresh log files (aio's per-run
  `debug.log`).
- Correlation ids: a call's log lines end with `call=<id>`, and its
  timeline entry (`id`) and a report it causes (`call`) carry it.
- An exposed boot prints a `share:` line (the address at this machine's
  LAN IP and what a caller shows; the key file, never the key) and, on
  Windows and macOS, a `firewall:` line (aio's).
- **The mutation ledger** (aio's `check:mutations`, carried to the
  package): `scripts/mutants` plants each break of `scripts/mutants.toml`
  alone, in the source or in the template app's built `.deb` (its menu
  entry, its icon, its bundled page), and needs the named test or
  `ax smoke` red; `scripts/mutants-ledger.csv` keeps the last whole run.
  `./ci.sh` checks the ledger, GitHub CI runs its fast breaks
  ([proving the tests](docs/testing/proving.md)).
- `ax lint` names tests that check nothing (no assertion, `?`, `unwrap` or
  harness wait) and `assert_eq!(x, x)` (aio's `check:vacuous`);
  `ax test <app> --mutants` runs `cargo mutants` over the app.
- `aio::testing::TestIo` (aio's `testIO`): a command-line run with its
  stdin, terminal or not, colour, stdout and stderr.
- `TestCells::fuzz_methods` (aio's `fuzz({ skip })`): the cell's own
  methods, arguments made from their types; `last_effects` (aio's
  `expect.effects`), `reset(&h, seed)` (aio's `t.init`, `t.destroy`),
  `budget::<C>(method, ms)` (aio's `perfBudget`, failing the test).
- `aio::testing::TestApps` (aio's `testApps`), `patches(&copy)` with
  `until` (aio's `patches`, `waitForPatch`), `call_all` (aio's
  `dispatchAll`), `Remote::on_patch` (aio's `onPatch`).
- `Mount::fetch(host, answer)` (aio's `testUI({ fetch })`): the page's
  requests to a host answered by the test, never the network.
- `aio::testing::smoke(bundle)` (aio's `smoke()`): `ax smoke` in a test.
- `Cassette::wrap(id, f)` (aio's `tape.wrap`); `AIO_CASSETTE=rerecord`
  records over a tape that is there, even a damaged one.
- **air, aio-rs's own renderer, phase 1** (docs/design/air.md): crates
  `aio-rs-air` and `aio-rs-air-macro`, and feature `air` of aio-rs, where
  `aio::ui::prelude` and `TestUi` run on air with no Dioxus in the build
  (50 crates, against `kit`'s 116). A view's body runs once; each hole
  of `rsx!` follows exactly the signals it read. Views are built where
  they are placed (their context and boundaries), components are holes
  whose hooks keep their state if the body waits for a resource, plus
  keyed lists, context, `ErrorBoundary`, `Suspense`, resources and tasks,
  typed W3C-shaped event payloads that bubble through the handlers
  (`stop_propagation` works), page scripts (`eval`), `onmounted` and
  globals per app instance. Dioxus stays the default renderer; with
  `kit` on too the facade is Dioxus's (the kit moves in step 2).
  Measured again on the spike's bench (`crates/air-bench`, now in the
  workspace): a one-line edit rebuilds in 0.54x Dioxus's time, a clean
  build in 0.30x with 8 crates instead of 77, a held key over 10 000 rows
  answers in 0.32x.
- air's props, as the kit and the router need them: `#[component]` and
  `#[derive(Props)]` make a builder, so `#[props(default)]` and
  `#[props(default = e)]` props may be left out, an `Option<T>` prop is
  `None` unless given and takes a `T`, a `View` prop is empty, a closure
  given to a handler prop is typed by it, and a required prop left out is
  a compile error naming it. `#[props(extends = GlobalAttributes)]
  attributes: Vec<Attribute>` takes the attributes given to a component
  (`"data-t": …`, `id`, `aria_label`, `..attributes`), and `..attributes`
  on an element sets them after its own, so the caller's win; one that
  reads state follows it. A prop typed `Prop<T>` follows what it is given
  (`value: name.get()`) while the component's body still runs once; given
  a constant it holds no state. A `View` prop takes a view or text (a
  string, a number, a format string, a signal: text that reads state
  follows it), an `Option<View>` `None` too. Components may be generic
  (`List<T>`), and a handler may be async.
- air: a `View` is built again each time it is placed (a dialog opened
  again, a tab shown again, one view in two places), each place with its
  own state, as a Dioxus `Element`; it no longer fails when placed twice.
- air: roots on one thread are apart (a test's two windows): each `Root`
  has its own page, edits (`Root::take_edits`), events, globals and
  tasks; the "one Root per thread" limit is gone.
- **The kit on air** (`aio::kit` with feature `air`, air phase 2a): every
  control, as aio's AIR draws it, each body run once and its holes
  following state; the kit, facade, ui and sign-in tests run on air in
  CI, none ignored. On air only, so far (aio's, gap package WA1):
  - labels and titles take any content (Field, Checkbox, Switch, Alert,
    Modal, Confirm, ConfirmButton, EmptyState, Tab, MenuItem, Crumb,
    Table headers; `toast_view` for a toast);
  - forms: `form.bind(aio::field!(name))` wires an Input, Textarea or
    Select (its value, edits and blur: a field is touched when left),
    `set_field`, `reset_field`, `touched`, `use_field_array`, and
    `use_on_change` / `use_on_change_now` (aio's `onChange`, with a
    cleanup);
  - `Defer` loads: `load`, `loading`, `error`, `loading_min_ms`;
  - `Transition` draws no box of its own (`air::styled`: one style
    property of its content's element), `Motion::of` writes a motion as
    a function of its progress (aio's `TransitionFn`);
  - scoped CSS: `aio::ui::css(rule)` is a class named by its rule's
    hash, put in the page once; `collect_css` gives them all;
  - an element handed out by `onmounted` runs scripts on itself
    (`MountedData::run`, `eval`): a canvas, a video, a selection.
- Dark mode follows the OS: `[ui] scheme = "system"` (the default) keeps
  the sheets' dark rules as written, so the page follows
  `prefers-color-scheme` as it changes; `"light"` and `"dark"` fix one,
  and a `bool` given to `use_css!` stays the app's own choice. The
  template passes `aio::ui::scheme()`; `aio::ui::use_dark()` is a
  `Memo<bool>` for code that draws its own colours;
  `TestUi::set_os_dark` turns a test's OS dark.
- `[ui] neutral = "soft"` keeps the page's greys near grey (aio's
  `"neutral": "soft"`).
- The router on air (`router!`): `Route`, `Outlet`, `Link`, `Redirect`,
  `params()` and Back are the same views on either renderer; on air a
  `Route`'s body runs again only when its match changes (a query or
  another route's place runs nothing), and a `Link`'s active class
  follows the place in its own holes. `tests/route.rs` and
  `tests/route_tree.rs` run on both.
- The router in a browser (a web build): the address bar shows the place,
  the browser's Back and Forward step the app's history
  (`History::sync`), and a reload or a shared link opens where it points
  (`route::start_place`); the server already answers routes with the app.
- `TestUi` on air: `components()` is the tree of mounted components (name,
  key in its list, body runs, and the updates its holes made: what a
  change cost each view); `find(component, key)` and `comp=Row[42]` paths
  name a component, `within(t, f)` takes a test's paths inside one, and
  `surface_tree()` is the surface as a tree of components (aio's
  `UISurfaceNode`).
- `TestUi::advance(d)`: the views' clock moves `d` on and their timers
  due by then fire, each at its moment (aio's `ui.advance`); from then on
  it is virtual.
- `TestUi::a11y()`: aio's run-time accessibility rules (`dev-a11y.ts`)
  over the page; every mount says each new finding once.
- air: `components()` (aio DevTools' `tree`), `follow` (a body that runs
  again when what it read changes), `provide_now`, and
  `Event::default_action_enabled`.
- air's gates, each shown failing on a planted bug first: views removed
  (or replaced by an error boundary in the same pass) leave no node,
  effect, subscription, cleanup, handler, task, page script or page node;
  misuse fails in release builds too (a hook outside a view's body, a
  write while a hole or a memo computes, an effect loop, a signal used
  after its view, two rows with one key, a missing
  `key:` or an `if let` in `rsx!` at compile time); a renderer fault
  planted in air fails `TestUi` in the Rust page and the Electron page.
- **air phase 3: `ax dev`, the web build and Android on air**
  (docs/design/air.md). For an app on air `ax dev` runs no dx: an `rsx!`
  markup edit goes to the running window (`Aio.hot`) and its views are
  built again with their state kept (~3 ms); a Rust edit is built by ax
  as a thin patch against a first "fat" build (dioxus-cli 0.7.10's
  builder, ported) and applied in the running process with `subsecond`
  (~0.45 s on Linux and macOS, ~0.35 s on Windows), views keeping their
  hook state by place and, on Linux x86_64 and Windows, the patched code reading the
  running binary's statics (an atomic, a `OnceLock`); a stylesheet edit
  needs no build. The shell draws
  its windows on air with `default-features = false, features = ["air"]`
  (desktop and Android: no Dioxus in the graph), and `aio::web::launch`
  runs air in the browser. `scripts/android-gate --air` and
  `scripts/dx-metrics --live` (the live edits on Dioxus and on air,
  side by side) check and time them.
- **air phase 4: the gates in CI** (docs/design/air.md). `scripts/air-ship
  <app> [artifacts]` fails on any Dioxus crate an app ships (its
  `cargo metadata` graph for the desktop, wasm32 and Android: crates named
  so or from DioxusLabs' repositories) and on the word in any of its
  packages, byte for byte (the release binary, the `.tar.gz`, the
  AppImage's squashfs, the web build's folder, each APK member).
  `scripts/dx-metrics` measures the template on air beside the Dioxus one:
  `air_binary_b`, `air_targz_b`, `air_appimage_b`, `air_web_b` gated like
  the other sizes (5% over the base measured on the same runner, or this
  machine's best), `air_rebuild_cpu` and `air_live_css_s` /
  `air_live_rsx_s` / `air_live_logic_s` against this machine's rows only;
  each run first plants a Dioxus dependency in the air app and requires
  air-ship to fail on it. `--apk`: the air template's APKs alone
  (`air_apk_b`, the arm64 one), GitHub CI's new `air-apk` job
  ([CI](docs/build/ci.md#airs-package-gates)).
- **Transactions** (aio's `transaction: true`): `#[cell(transaction)]`
  makes each async method read the state as it was when it was called
  and commit what it wrote, ran and scheduled at its end as one event, or
  nothing; a field another call changed meanwhile refuses it with
  `Code::TxConflict` (`TX_CONFLICT`). `transaction(serialize)` runs them
  one at a time, `conflict = "warn"` commits over a conflict;
  `cx.commit()`, `cx.commit_every(ms)` and `cx.live_state::<Self>()` are
  aio's `$commit` and `$live` ([methods](docs/state/methods.md#transactions)).
- `cx.on::<Other>().after/every/at/cron(..)`: a schedule that calls another
  cell's method (aio's `schedule.after(id, ms, other.method.action())`).
- `aio::on_action(f)` (aio's `onAction`): every committed call heard;
  `Plugin::on_action` and `Plugin::allowed_origins` (aio's plugin
  `onAction`, `allowedOrigins`, merged with `[server] hosts`).
- A cell of `#[aio_cell]` fields may `retire` its own id: aio's slice of
  that name and its stamp go, its history stays.
- `Updates::retired` (and `Ready::retired`): where a fresh start set the
  data aside, for the new version's first start to say; its `backup` is
  the store set aside (aio's `updates-retire.ts`).

- **Async methods answer their caller** (aio's `await cell.method()`): a
  typed call of a `pub async fn` returns `Result<aio::Answer<R>>`, whose
  await is the value its last part returned or the refusal that ended it
  after an await. A synced copy's `Answer` and `call_confirmed` wait for
  the server's end, `ax call` prints it, and an aio page's action is
  acked on completion ([effects](docs/state/effects.md#async-methods)).
- **Awaits anywhere a statement goes** in an async method: in `if`,
  `if let`, `match`, `loop`, `while` and blocks (with `break` and
  `continue`), as `let x: T = io.await?`, `x = io.await`, `io.await`, a
  `let` bound to a branch's awaited value, or the last expression. Each
  part stays one atomic, logged call; replay does no I/O.
- `#[mode(newest)]` and `#[mode(first)]` on async methods (aio's
  `concurrency`): a new call supersedes the running one, or shares its
  answer.
- `[perf] call_ceiling` (aio's `effectTimeoutMs`); `[app] tz`.
- `aio::effect::blocking(key, f)` with a `Cancel` token and
  `cancel_blocking(key)` (aio's `blocking`, `blocking.cancel`).
- `Cells::on_start`, `on_restore`, `fatal_on_start`, `get`, `view`, and
  `AIORT_ISOLATE` (aio's `onStart`, `onRestore`, `fatalOnStart`,
  `getFullState`, `isolate`); `Plugin::on_start`, `on_stopping`, `on_stop`.
- `aio::rewrite_call` (aio's `beforeReduce` changing a call),
  `aio::on_recovered` (aio's `onCheckpointRestore`),
  `TestCells::held_effects` (aio's `t.getEffects()`).
- `aio::ui` beside the renames: `Signal::toggle`, `key_event` (a key heard
  elsewhere handed to the views), `Fragment`, `Component`; `ci.sh` fails on
  `dioxus` named in the template, the kit, `ax ui`, the tests or the guide.
- [docs/design/air.md](docs/design/air.md): air's design, the spike's
  measurements, the facade's API and what can't match air yet.
- **Persistence as aio's** (docs/persistence): `#[cell(persist(exclude =
  ["feeds.*.busy"]))]` and `persist(include = [...])`, nested paths with
  `*` (aio's `persist` filter); `[data] persist = false` and the launch
  flag `--no-persist`; `[data] coalesce_ms` (aio's `persistDebounceMs`);
  timed backups (`[data] backup_every`, `backup_keep`); aio's default size
  guard (warn over 1 MB, error over 16 MB) where `[budgets] state` declares
  none; `GET`/`POST /__aio/snapshot` in a dev build, `Handle::export_snapshot` and
  `Handle::load_snapshot` (aio's `snapshot`, `loadSnapshot`).
- `aio::columns`: typed table columns (`pk`, `text`, `integer`, `real`,
  `refs`, `boolean`, `json`, `.nullable()`, `.unique()`, defaults), for
  `#[table(…, columns = CONST)]` and `aio::columns::create`. `#[table]` rows
  hold bools (`BOOLEAN`, 0/1), lists and nested values (`JSON` text).
- `Blobs::stream(id, range)`: a blob's bytes as a reader (aio's `stream`).
- A live query wakes on writes through any `Db` of its file in the process.
- A ported app replays aio's journal past its save at boot (a crash
  before aio's save), moving `__journal_wm` with each call.

- `ax create --aio-version <v|main|latest>`, and `ax pin [app] [version]`
  (aio's `am pin`): what the app's Cargo.toml files ask for, what its
  Cargo.lock built, this ax's version and whether they match, aio-rs's
  releases, drift (exit 1), how far behind; `ax pin <v>|main|latest|<checkout>`
  moves every aio-rs dependency (workspace deps too) with `cargo update -p`
  for the aio-rs crates only, offline from cargo's cache when needed, all
  or nothing; `--major`, `--json` ([ax](docs/clients/ax.md#ax-pin)).
- `ax create` makes a git repository with its first commit (not inside
  another), a `README.md`, `.gitattributes` (`eol=lf`), a `.gitignore`
  that keeps `.env` and release keys out; `--target a,b` writes
  `[build] targets`, `--css tailwind` wires Tailwind; a failure leaves
  nothing behind (`--force`: what it wrote over is put back); `--json`
  gives the files and next steps; aio.toml no longer claims to show every
  default, it links them.
- `ax upgrade [version] [--aio dir]`: `ax` from aio-rs's newest (or that)
  release by its install script, checked against `SHA256SUMS`, or built
  from a checkout; `ax uninstall [--tools]`: `ax` (and what it fetched)
  gone, apps and data kept ([setup](docs/basics/setup.md#upgrading-ax)).
- `aio::process` (aio's `spawn` and `runCommand`): a program in a process
  group of its own (a job object on Windows), its lines as they come, its
  stdin, pause and resume, a timeout and a kill that reach the whole
  tree, killed when its `Child` is dropped and at the app's stop (named).
  On Windows children open no console window, and a release app adopts a
  hidden console at start ([desktop](docs/clients/desktop.md#running-a-program-from-the-app)).
- The window's verbs: `aio_shell::page::minimize`, `maximize`, `close`,
  `hide`, `show`; the page's `window.close()` takes the window's close
  path. macOS: opening the running app again brings a hidden window back.
- `aio_shell::clear_partition(name)` wipes a guest's session (aio's
  `clearPartition`); the app's own is refused.
- `Window { require_sandbox, show_cap_ms, keep_server, splash_show }`
  (aio's `requireSandbox`, `showWhenPainted`, `keepServer`, `splash.show`)
  and the launch flag `--keep-server`.
- `[build.splash]` look keys: `show`, `download_text`, `size`, `fit`,
  `text_position`, `align`, `margin`, `radius`, `border`, `fade_ms`,
  `font`, `font_size`, `bold`, `text_color`, `bar`, `track`. A first start's
  download draws the splash's image above its bar.
- `[build.download_window]` (aio's `electron.downloadWindow`): heading,
  text, question, colours, Cancel.
- `[build.windows] shortcut` (aio's `build.windows.shortcut`).
- `[server] local_peers` (aio's `allowLocalPeers`): `false` opens no
  local door in a release build.
- Every window app has its icon at run time, dev and installed: `aio::config!()`
  builds in `assets/icon.png` and `Window::of` wears it; a window with none
  wears the app's monogram (aio's generated icon, now `aio::icon`). It is on
  the title bar, taskbar, Alt-Tab, tray, notifications, the macOS Dock, the
  download window and a browser tab's favicon.
- `Config::hue()` and `aio::hue!()`: the app's one hue (`[ui] hue`, else its
  id's) for its page, icon, splash and download window; the template's page
  takes it.
- `desktop::icon_state()` (aio's `iconState()`).
- `ax build`: the default icon at 512 px plus an SVG (AppImage, deb); a macOS
  `.icns` built in Rust with every slot from 16 to 1024 px (no `sips`);
  `assets/icon.ico` used as is for the Windows exe; a warning for a
  non-square `icon.png`, an `icon.svg` or an `icon.png` outside `assets/`.
- **A port installs over the aio APK, its data with it**: the version
  code is aio's (`major·10⁸ + minor·10⁶ + patch`; every earlier aio-rs
  code is lower, so 0.1 APKs update too), a port (`[app] port_of`) takes
  aio's application id (`app.aio.<id>`) and, with no keystore named, the
  machine's Android debug key aio signs with, and at its first start the
  aio APK's state (`filesDir/aio-store`) becomes its `state.db` once
  (`aio::compat::data::import_android`).
- `ax test <app> --android`: the emulator lane.
- `ax build --android --debug` (debuggable, `chrome://inspect`);
  `armeabi-v7a` APKs; `[build.android] universal`; builds on macOS and
  Windows (the NDK's host folder, `.cmd`/`.bat`/`.exe` tools, the OS's SDK
  and JDK places); a JDK 17 to 23 found by its `javac`; any Gradle 8.9+
  (9 too) writes a wrapper pinned to 8.14.3.
- `ax install --android` takes the app's own APK exactly (`notes` never
  installs `notes-pro`'s) and a universal one when there is none for the
  CPU.
- Android: the label is escaped as aapt reads it (`\`, a leading `?`/`@`), an
  unfilled `{{TOKEN}}` is named, an own `MainActivity.java` is checked for
  what the template's does, and `[build.android] strict` turns an overlay
  warning into an error.
- Android downloads: an http(s) link goes to Downloads (DownloadManager), a
  `data:` one where the user picks. The phone's images show
  (`aio::ui::local_file_url`). `[build.splash]` takes `font`, `font_size`,
  `bold`, `fade_ms`.

- `ax` covers aio's `am` verbs and flags ([ax](docs/clients/ax.md#coming-from-aios-am)):
  `--json` answers objects on every verb scripts branch on (`start`,
  `stop`, `kill`, `errors`, `health`, `shot`, `doctor`, `expect`,
  `backup`, `build`), a failure's object whole; `--quiet`; `ax help` the
  everyday verbs on one screen, `--commands` all; `ax timeline` (every
  cell's events with their diffs) and `ax record` on a stopped app or
  another store, replayed by the app's own code; `ax record` calls as each
  event's caller and names the app's library; `ax testgen` (a typed name
  table for UI tests); `ax persist [--drop cell]`; `ax top [secs]`;
  `ax control` (the verbs over loopback HTTP behind a key, aio's
  `/__aio/trojan/*`); `ax lab --boot` (aio's Docker labs: Windows and
  macOS VMs, an XFCE desktop, the Android emulator with the APK
  installed; `--status`, `--reset`, `--ram`, `--cpus`, `--disk`,
  `--os-version`, `--apk`, `--port`); `errors --since 15m|reload`;
  `surface --component`, `--depth`, `--full`; `shot --json` and a
  video's `recording` event with its `t0`; `snapshot load --force` (another
  cell set refused without it); `call` `key=value` words, `--body`,
  `--wait`; `start`/`stop --no-wait`; `stop` throws a `--fresh`
  instance's data away; `cost --window 5m`; `discover --timeout`; `peer`
  of a profile's remote app and `--types`; `lint --from <version>`,
  `--tests`; `build --platforms all`; `doctor` hints (an old Electron, an
  undecided security switch) and `--harden`; `trigger` acts on the newest
  window.
- The local door answers `flush` and `drop`; a network caller may ask
  `peer` of itself (its own user and role, never a claimed one).
- **Schedules in the web build**: a page cell's `cx.after`, `every`, `at`,
  `cron`, `backoff` and its declared `#[every]`/`#[cron]` run on the page's
  timer, kept with its state in the browser's storage (a reload keeps them,
  missed ones fire once, re-armed as natively); `skip_if_running` holds.
- **`#[ttl]` answers in the web build**: a page cell answers a repeat
  within its ttl without running it, with the native answer cache.
- `ax dev <app> --web --port N --expose`: a fixed port, and the LAN over
  TLS behind a key made for the run, carried once by the printed link.
- **Patches carry a resized array's items** (aio's narrowed Immer ops): a
  push, a spread or a filter sends one `insert` per item put in or `del`
  per item taken out, not the array; a sort or a rebuild still sends it
  whole. aio pages get them as `add` and `remove`.
- **Pacing and the full-state switch** (aio's `syncIntervalMs`,
  `fullStateThreshold`): `[server.limits] sync_interval_ms` (50) folds a
  link's background changes into one patch per window, a person's call
  going at once; `full_state_percent` (50) sends the view instead of a
  bigger patch. Both on aio pages too.
- **Every shared cell on one server**: `Http::cell(handle)` serves another
  cell on the same `/ws`, key and port; a link's hello names its cell.
- **One socket for every cell** (aio's one socket per page): a process's or
  page's copies of one server's cells share one socket, each a link of its
  own on it (`x-aio-mux: 1`, the page's protocol `aio-mux`; frames
  `<link>:<message>`); a server that doesn't say yes gets a socket per copy.
  Three cells' copies: 3 connections → 1, patch latency unchanged.
- **aio pages see every shared cell**: an aio page's `state`, `patches`,
  `subs` and `<cell>:<method>` actions cover the cells `Http::cell` serves
  too, each by its own rules.
- **A whole app on one `TestServer`** (aio's `testServer({ cells })`):
  `TestServer::cell::<C>()`, `client_of::<C>(user)`, and `converged` for a
  copy of any served cell.
- `Http::resolve_peer(f)` (aio's `resolvePeer`): who a peer app on this
  machine is here, its user and role; `Http::door_links(true)` (aio's
  `localConnectHooks`): `on_link` hears the local door's links too.
- `Reply::stream(type, parts)`: a route's answer sent part by part
  (server-sent events, NDJSON), never compressed or buffered.
- **Binary side channels** (aio's binary streams): `Route::socket(path, f)`
  upgrades once `f` accepts the request; `aio::http::side` frames
  `[kind][seq:u24][payload]` with a counter per kind, drops a droppable
  frame or closes (1011) on a slow receiver, and says each frame's gap.
- `Remote::on_conflict(f)` (aio's `onConflict`): where a server change met
  a waiting call of the copy, live and in a catch-up (`Synced::conflicts`);
  `Remote::merge(field, Merge::Text | Counter | SetAdd(id))` (aio's
  `sync.merge`) shows that field merged while the call waits. In the page
  too.
- `[build.assets]` (aio's `assets`): folders beside `aio.toml` built into
  the app by URL prefix, answered at the same path in the window
  (`aio://app/…`), by the app's server (`Http::assets`, public), in the web
  build (cached offline) and in the APK; `ax build`, `ax dev` and `ax
  start` build a file added later in.
- `web` is a `[build] targets` kind: one `ax build` makes the web app
  beside the other targets (aio's `build-all`).
- A server's Linux CLI bundle gets a systemd system unit beside its user
  unit (`<bundle>.system.service`, aio's `build-service`): it starts at
  boot with no login or linger, as a user systemd makes, its data in
  `/var/lib/<id>`.
- `ax install <app> --appimage` (aio's installer): the AppImage in
  `aio-rt/install/<id>-appimage/` and the app menu, its entry making a
  private `TMPDIR` for the AppImage to unpack into; `ax installed` and
  `ax remove` know it.
- The web build makes iOS's launch images from `[build.splash]` (aio's
  `iosLaunchImages`): a Home Screen app starts on the splash.
- `ax dev --web`: the page's console (every level, uncaught errors,
  refused promises) in `ax dev`'s output (aio's console forwarding).
- A web page shows a `notify` tell as the browser's notification, asking
  for the permission at the first one and saying once when it can't;
  `aio::web::notify::request_permission()` for a click handler, `on_click`
  for its route.
- **`ax ui` as amui, on every OS**: the Tasks tab runs the project's own
  tasks (its cargo aliases) beside the `ax` verbs, its output shown as it
  comes; CPU, the project folder, the executable and the runtime kind on
  macOS and Windows too (from `health.json`'s `cpuMs`, `exe`, `cwd`);
  each linked client's health (and for how long a part is down), bytes a
  second and in all, and the changes it fell behind on; each action's
  method time and the refused ones with why; per cell its refused calls
  and last action; the runtime config card from the live app
  (`health.json`'s `config`: title, auth, mode).
- `ax events --json` of a running app says each event's method time
  (`ms`); `--refused` adds its refused calls of late. The local door
  answers `took`; a client's listing (`ax clients --json`) has `sent`,
  `behind` and its `degraded` parts.
- **`ax dev` watches as aio does** ([dev](docs/build/dev.md#the-loop)): a
  burst of saves settles after 100 ms of quiet, 500 ms at most; the files
  the last build read outside the app's folders are watched too (cargo's
  dep-info: `aio.toml`, `include_str!` files, an aio-rs checkout), in
  `--web` as well; a deaf watcher is made again (a sentinel, three times
  at most); the terminal names the changed files and times each build; a
  storm of restarts (a change within 1 s of each of 5 in a row) waits 5 s
  before each and says why; the aio checks of each saved `.rs` file are
  said after each burst (`ax lint`'s per-file ones).
- `ax dev --detach` (the session in the background, `logs/dev.out`),
  `--no-watch`, `--verbose`, `--title`; `ax stop` ends a session (the app
  stopped the graceful way), `ax status` adds `ax dev: watching` or that
  it waits for a fix; `ax errors` groups lines under each hot-patch too.
- `AIORT_LOG` (the log's level for one run, said in the boot report's
  `log` row) and `AIORT_TITLE` (the window's title for one run).
### Changed

- **A held key's step no longer waits on copying the state or on the write
  of the run before it** (the wallet's 1000 accounts: per step 6.3 → ~4.4 ms
  of the app's time; p95 of a held ↓ 32 → 20 ms). A state slow to copy
  (250 µs or more) is copied ahead on a thread of its own after each call,
  so a call starts on that copy (`clone` ~0 in `perf.log`). A commit in an
  aio file serializes only the `#[aio_cell]` slices whose field changed
  (aio's per-cell serialization cache), not the whole state: a cursor step
  writes its one small slice. A `#[coalesce]` run's write weighs the run
  (its copy, the call again, the comparisons) before it takes the store,
  so the views' calls go on meanwhile.

- GitHub CI runs `./ci.sh`'s parts side by side (`./ci.sh lint|test`
  runs one alone; no part: all): `check (lint)`, `check (test)`,
  `mutants`, and `dx (dioxus)`, `dx (air)`, `dx (apk)`
  (`scripts/dx-metrics --dioxus|--air|--apk`, each with its own base
  measurement). The base's kept row is keyed by commit and runner
  machine (`scripts/dx-metrics --machine`), so a run on a runner of the
  same machine skips the base's build. Rust caches are saved by main's
  runs only; main's runs are never cancelled by a newer push.
- aio-rs-shell's Dioxus page is its default feature `dioxus` (aio-rs
  `kit` with it); `default-features = false, features = ["air"]` is the
  shell on air. aio-rs's Dioxus page crates are its feature `liveview`
  (`web` is renderer-neutral). `use_css!` re-reads its sheets every 20 ms
  in a dev build (was 100 ms), and follows them from a hole on air.
- `ax create`'s template follows the OS's light or dark (`[ui] scheme`,
  `use_css!(aio::ui::scheme(), …)`) instead of a fixed light page;
  `page_css` and `use_css!` take a `Scheme` or, as before, a `bool`.
- A server's default size budget is 7 MB (was 6): the service template
  is 6.03 MB on Linux after 0.2's additions (sync, vitals, routes, auth,
  updates: 50 KB, no crate more than 7 KB), and the budget is that plus the
  size gate's 5% headroom, to the next whole MB.
- **Fail closed**: `/__aio/health` and `/__aio/metrics` need the key, a
  session or a user's token beyond this machine, also without accounts
  (they answered anyone before); on loopback they stay open on an app
  without accounts or users, and `[server] open` opens them. Every
  endpoint and its default: [accounts](docs/auth/README.md#every-endpoint-and-what-opens-it).
- `aio::testing::MountedComponent` has `key` and `updates`; route tests
  and the guide read `here()` where it is drawn (a hole), which follows
  the place on either renderer.
- **Breaking: `aio::testing` is the `testing` feature.** The test kit is
  a dev-dependency now, so an app's builds never compile it (the
  template's debug build 952 → 934 MB, dx-metrics' `debug_target_mb`). Fix: one line in the
  `Cargo.toml` holding the tests, `[dev-dependencies] aio = { package =
  "aio-rs", <its source>, features = ["testing"] }`; `ax create` writes it,
  and `ax lint` names tests that use `aio::testing` without it
  ([migration](docs/migration/README.md#the-test-kit-is-a-dev-dependency-in-02)).
  `video` brings `testing`; `ax lint --fix` no longer drops `testing`.
- `ax smoke` fails a `.deb` whose menu entry starts a program it doesn't
  ship or names an icon it doesn't ship, and any page script that throws
  (`ERROR [page] Uncaught …`).
- A cassette whose arguments don't serialize is refused naming the call
  and why; a tape that doesn't read names `AIO_CASSETTE=rerecord`.
- Key chords (`Chord`, `normalize_key`, `keycap_match`) are parsed in
  `aio::ui::chord`, renderer-free, so `TestUi` needs no kit; `aio::kit`
  re-exports them as before.
- **A reaction commits with its call** (aio's `listensTo` in one reduce
  and one save): a `listens_to` reaction runs inside its source call's
  commit, and its own calls go into the same SQLite transaction, so a
  crash or a refused commit leaves both or neither, and listeners and
  views see both at once. Once some cells of a file react to each other,
  that file's calls run one at a time (a file without reactions as before)
  ([persistence](docs/persistence/README.md#how-the-store-works)).
- **Breaking: `ax pin` and `ax pair` named as aio names them.** The
  pairing code is `ax pair <app> [--plain]` (aio's `am pair`), no longer
  `ax pin <app>`; `ax pair <app> <host:port> <code>` pairs a device as
  before. `ax pin` is aio's framework version (above); the unreleased
  framework verb is gone into it ([migration](docs/migration/README.md#ax-pin-and-ax-pair-in-02)).
- `ax ui` reads in its own process (no `ax` child and no `cargo
  metadata` per reading), all at once, each within 5 s; it lists the
  running apps first, finds an app by its display name, shows a refusal
  of who asked before a transport failure, and drops a process's readings
  once it stops or restarts. `ax errors` keeps a panic's lines together
  (`--json`: one string).
- **Cron schedules read UTC**, as aio's did, so a port's jobs fire when
  they did; `[app] tz = "local"` reads this machine's local time (the
  0.1.0 behaviour).
- **A `#[server]` field of a shared cell is an `aio::Hidden<T>`**: a
  synced copy never has it, and any use there panics naming the field
  (aio throws), instead of reading a default. A method that touches it is
  `#[client(predict = false)]`. Write `#[server] pub key: Hidden<String>`
  and `*self.key = k`.
- A `#[ttl]` call answered from the cache returns the kept answer, not `null`.
- An async method returns `aio::Result<R>` for any `R`.
- **Breaking: views import `aio::ui`, not `dioxus`.** `aio::ui::prelude`
  is the whole view API, renderer-neutral and shaped as air (aio-rs's own
  renderer, [design](docs/design/air.md)) provides it, so the swap to air
  needs no app change. It runs on Dioxus 0.7 until then. An app drops its
  `dioxus` dependency (`aio` with feature `kit` brings it) and moves as
  below ([migration guide](docs/migration/README.md), "0.1 → 0.2"):

  | 0.1 | 0.2 |
  |---|---|
  | `use dioxus::prelude::*;` | `use aio::ui::prelude::*;` |
  | `-> Element` | `-> View` |
  | `use_signal(\|\| v)` | `signal(\|\| v)` |
  | `count()`, `s.cloned()` | `count.get()`, `s.get()` |
  | `s.peek()` | `s.read_untracked()` (`s.get_untracked()` for a copy) |
  | `s.with_mut(f)` | `s.update(f)` |
  | `s.try_write()`, `s.try_peek()` (`Result`) | `s.try_write()`, `s.try_read_untracked()` (`Option`), `s.alive()` |
  | `s.set(v)` (always re-renders) | `s.set(v)` (re-renders only on a change; `v: PartialEq`, else `*s.write() = v`) |
  | `use_memo(f)` | `memo(f)` |
  | `use_effect(f)` | `effect(f)` |
  | `use_effect(use_reactive!(\|d\| ..))` | `watch(d, \|d\| ..)` |
  | `use_hook(f)` | `once(f)` |
  | `use_drop(f)` | `on_cleanup(f)` |
  | `use_callback(f)` | `callback(f)` |
  | `use_context_provider(f)` | `provide(f)` |
  | `use_context::<T>()`, `try_use_context`, `consume_context`, `try_consume_context` | `context::<T>()`, `try_context::<T>()` |
  | `provide_root_context(v)` | `provide_root(v)` |
  | `use_future(f)` | `task(f)` |
  | `use_resource(f)` | `resource(f)` |
  | `GlobalSignal<T>`, `Signal::global(f)` | `Global<T>`, `Global::new(f)` |
  | `GlobalMemo<T>`, `Memo::global(f)` | `GlobalMemo<T>`, `GlobalMemo::new(f)` |
  | `document::eval(js)`, `dioxus.send(v)` / `dioxus.recv()` in the script | `eval(js)`, `aio.send(v)` / `aio.recv()` |
  | `ErrorBoundary { handle_error: \|e: ErrorContext\| .. }` | `ErrorBoundary { fallback: \|e: String\| .. }` |
  | `SuspenseBoundary { fallback: \|_\| .. }` | `Suspense { fallback: rsx! { .. } }` |
  | `*part(\|c\| &c.f)` (a value) | `part(\|c\| &c.f).get()` (a handle: `.get()`, `.with(\|v\| ..)`, `"{p}"`, `.ver()`) |
  | `Runtime::try_current().is_some()` | `in_views()` |
  | `aio::dioxus` | gone |
  | `TestUi::read(&GlobalSignal<T>)` | `TestUi::read(&Global<T>)` |

  The template, the kit, `ax ui`, the tests and the guide use it; the kit's
  own hooks keep their names (`use_form`, `use_global_key`, …).
- `ax lint`: naming `dioxus` (a path, a dependency, a page script's
  `dioxus.send`) is an error (area `renderer`); the facade's hooks
  (`signal`, `memo`, `effect`, `watch`, `once`, …) are held to a view's top
  level like `use_…` ones; a `for` row without `key:` is an error (air
  requires one); an `if let` in `rsx!` warns (air refuses it).
- **An older build boots on a newer build's data** (a rollback), as aio's
  downgrade does: the fields it doesn't declare are kept in every write,
  the stamp is never lowered, an aio slice is parked under
  `__downgraded:<cell>`; only data its fields can't hold refuses the boot.
  Rolled forward again, the newer build boots and drops the fields only
  the older build declares, as aio's restore merge does.
- An aio home with a journal is no longer refused at the claim: the store
  replays it, or says why it can't.
- **`ax create` writes nothing of the machine it ran on**: the app takes
  aio-rs from git at this `ax`'s release tag (`Cargo.lock` pins the
  commit), so a clone builds anywhere and a prebuilt `ax` needs no
  checkout; `--aio <dir>` names a checkout relative to the app, refused
  through the root. `AGENTS.md` holds the rules and the loop inline and
  links the guide by URL, no local path
  ([where an app gets aio-rs from](docs/basics/setup.md#where-an-app-gets-aio-rs-from)).
- Print keeps CSS backgrounds and colours.
- The page's console reaches the log at every level (`log`/`info` as
  INFO, `debug` in a debug build).
- Linux menu entries take `%U`: "Open with" hands the files to the app.
- `AIORT_SANDBOX=1` on a host that can't sandbox now stops the app with
  the reason, as `require_sandbox` does.
- `Tell::Icon { window, tray, tooltip, fps }` (was `{ tray, frames, fps }`):
  aio's `appIcon()` in one effect; `None` leaves that part as it is.
- The hue is hashed over the slug the id makes (aio's `appHue`), so
  `My Notes`, `my_notes` and `my-notes` are one colour.
- `aio_shell::runtime::ensure_as` takes the icon of its windows and the
  splash image its download window draws.
- **`ax dev --android` installs once**: a thin dev APK beside the real app
  (`<id>.dev`, "(dev)") shows the page `ax dev --web` serves over
  `adb reverse`, and each edit reloads it; `--native` (or an app without a
  web build) rebuilds a debug dev copy for the device's CPU only. An
  emulator is booted when none is attached (`AIO_AVD`, `AIO_AVD_PORT`), a
  ready emulator is taken before a phone, `ANDROID_SERIAL` names one, and
  the app's log comes to the terminal (`[device]`).
- `ax build`'s Linux bundle says the AppImage beside it (`--appimage`,
  aio's default artifact).

### Fixed

- `ax setup` on Linux with Xephyr alone and no desktop says the nested
  display is missing (Xephyr has nothing to nest in) and how to install
  Xvfb, where it gave a ✓.
- `ax create`'s comments: an app made on a checkout (`--aio`) says it
  needs that checkout beside it, not that it builds anywhere from a tag;
  the template names `ax dev`, not dx.
- README and setup: a source install clones the release tag, whose
  templates match the tag a new app pins.
- `ax build --smoke` (and `ax smoke`) removes the record its start left
  in the shared runtime's app list (`apps/*.json`), on Linux, macOS and
  Windows, and on macOS the window bundle no other app names: a smoke
  leaves nothing behind for `ax prune` to show.
- **An `rsx!` hole may return a borrow of what it reads again**: `{t(&x)}`
  or `{t(&r.name)}` (a `&str` of the hole's own clone of `x`) failed with
  E0716 "temporary value dropped while borrowed" since holes clone their
  names per run; the clones now live until the value is converted.
- **On air, a handler's work is its component's** (Dioxus's scope): a task
  an `async` click handler spawned ended when the `if` branch or `for`
  row that drew its button was drawn again; it now ends with the
  component. An event the page sent for an element drawn again before it
  arrived is still dropped (AIR never runs a removed element's handler);
  a dev build says so once per event name on the diagnostic bus
  (`ui:stale-event`, `air::on_warn`). `TestPage::aim` makes such an event.
- air: every `exec` of one batch runs (an island's update, a second
  island's mount): on a page without `__aioRun` all but the first found
  the slot the first had freed, and did nothing.
- air: `aria-*`, `data-*` and HTML's enumerated attributes take
  `true`/`false` as text (`aria-selected="false"`), as ARIA reads them;
  an `Option`'s `None` writes no attribute at all.
- air: a constant `dangerous_inner_html` is set as the `innerHTML`
  property at mount (the page's policy sees it), not as an attribute.
- air: a hole may take what it reads by value (`{match who { .. }}`,
  `{note.map(..)}`): its names are cloned in per run, as a component's
  props.
- air: attributes given to a component that takes none say so (the
  `GlobalAttributes` message), not "no method `__attr_const`".
- `kit::Browser`'s `src` follows its caller's state (a `Prop`): a changed
  `src` navigates the guest, on air as it did on Dioxus.
- `TestUi::html` leaves out air's anchor comments.
- A reply that sets the key cookie (a `?token=` link's page) is
  `cache-control: no-store` with no `etag`; on air the shell's page was
  otherwise served revalidatable (no server paint makes it `no-store`).
- `ax dev` on Windows reloads an `rsx!` edit as markup again (~ms)
  instead of hot-patching it (~1.5 s): the watcher named a changed file
  with the `\\?\` prefix `canonicalize` adds, so it never matched the
  build's snapshot; it names it as the snapshot does now. Found by
  `dx-metrics --live` on the Windows runner (live_rsx_s 1.5 s, its line
  "hot-patched in 1316 ms").
- A backtrace in hot-patched code on Windows (MSVC) names its functions:
  each patch DLL is linked with its PDB (`/DEBUG` beside `/DEBUG:SYMTAB`)
  and std's resolver (dbghelp) is told the modules again after each
  patch, under its own lock. Linux, macOS and MinGW name a patch's frames
  only when it loaded before the first backtrace was resolved (std lists
  the libraries once); the hotpatch test checks both, on each OS.
- `scripts/dx-metrics --live` runs on Windows (it imported the Unix-only
  `resource`): CPU and the build check through the Win32 API, `ax dev`'s
  tree stopped with `taskkill`, edits written byte for byte; the Windows
  CI job prints its live-edit times.
- The splash's `text` takes aio's full set on every splash (Electron's,
  the OS's, the web's and Android's): `{title}`, `{version}` (the app's,
  what `--version` prints), and `{got}`, `{total}`, `{pct}` as `0`, `?`,
  `?`; Electron's, the web's and Android's filled only `{title}`. A
  `download_text`'s `{version}` is the app's too, as aio's, not Electron's.
- A cell's breaker never lets a caller see it enabled past its trip: the
  schedule thread's count could take the failure that tripped it while the
  caller's own count found none and returned before the cell was disabled
  (`a_trip_keeps_saved_data_through_enable_and_restart`). One count at a
  time per cell now.
- A synced client's call the server refused stays refused when it is sent
  again (its answer went with a cut link): it was applied on the later
  state its client was never told of.
- `TestUi::html` on air leaves out air's anchors (the empty comments where
  a hole's content goes), so a test reads the markup a person sees.
- air: Dioxus's style attributes (`display: "flex"`, `align_items`,
  `min_width`, …, dioxus-html's list) set their CSS property on an HTML
  element, as on Dioxus; they were attributes the page ignored. A `style`
  string keeps the properties set before it that it doesn't set
  (`position: "fixed", style: "inset: 0"` is both), as on Dioxus; it
  replaced them.
- air: a task spawned with `spawn_forever` in an app ends with its root (a
  test's next mount on the thread polled it, on a dead tokio runtime: a
  panic); `follow_sheets` starts its watcher again for the next root.
- air: a page script that returned still hands `recv` what its listeners
  and timers send later, as on Dioxus; its return was an error to `recv`.
- Enter in an open combobox (`role="combobox"`, `aria-expanded="true"`)
  picks, never submits its form: aio's Enter submitted it once the pick
  enabled the form's button (the feedback form's country sent it).
- air: a view's `on_cleanup` reads its own signals and memos (they were
  freed first: a panic in a destructor, the process aborted).
- air: SVG drawn by a component, a `for` row or an `if` branch (a template
  whose root is `circle`, `g`, `path`, …, or one made inside an `svg` of
  the same `rsx!`) is in SVG's namespace; it was an HTML element, drawn
  as nothing.
- air: an `rsx!` value that is a constant or a static alone
  (`d: CLOUD`) compiles; it was rebound as a local (a refutable pattern).
- air's code size: an event handler costs its closure alone (its wrappers
  were generic over it, 36% of the bench's IR): 50 views make 1.13 M lines
  of LLVM IR, 0.31x Dioxus's (phase 1: 0.49x), a held key over 10 000
  rows answers in 0.21x; `scripts/air-ir` in `ci.sh` fails past 25 000
  lines a view (docs/design/air.md).
- `ax lint`: the `testing` check no longer errs on a workspace-inherited
  aio-rs: `[dev-dependencies] aio = { workspace = true, features = ["testing"] }`,
  or `features = ["testing"]` on the `[workspace.dependencies]` entry, renamed
  (`package = "aio-rs"`) or not; dotted and `[target.….dev-dependencies]`
  tables count too.
- A Unix socket path past the OS limit (108 bytes with the NUL on Linux, 104
  on macOS): the app's socket dir falls back to `/tmp/aio-rt-<uid>/` when
  `XDG_RUNTIME_DIR`/`TMPDIR` is too long, as aio's `resolveSocketPath` fell
  back to `/tmp/aio`, and a path still too long is refused at once in words
  (the path, its length, the limit, the fix) by the app, the shell (before
  Electron connects) and `ax`, instead of EINVAL and no window.
- A cell's or a synced copy's listeners (a view, `watch`) never hear an
  older state after a newer one: a tell from another thread, or from a
  listener itself, between reading the state and telling it, was told
  first, and the older one after it (a watch on a copy saw `[0, 4, 0, 5]`).
  One teller at a time now tells until nothing is left untold.
- An app's first update after its install is made from the patch again:
  a bundle's `install.sh` kept only the binary in `versions/<v>/`, so the
  patch (made over the whole bundle) missed its other files and the whole
  release was downloaded. It now installs the bundle whole, as an update
  stages one.
- On macOS and Windows the first update after an install is made from the
  patch too: it starts from the installed `.app` or `Programs\<id>` when
  no staged copy of the running version is kept, as there is none until
  the first update staged one.
- On macOS, Windows and from an AppImage, a new version whose binary dies
  as it starts no longer leaves no version running: its binary is the
  install helper, so the old app exited for a helper that never ran. The
  old app now exits only once the helper says it is up (20 s); else it
  runs on, and that release is never offered again.
- `ax release` of the service template on Windows: its default size
  budget is half again there (a server 10 MB, a desktop app 15 MB), as its
  build is about a third bigger (7.1 MB against 5.3 on Linux).
- `scripts/dx-metrics --check` compares like with like: every gated
  number, sizes and crate counts too, is judged against the same machine's
  rows only (a CI runner's debug target was failing against the
  developer machine's best: debug info holds absolute paths). `--base
  <rev>` measures the base commit's sizes in a checkout beside this one,
  and GitHub CI gates against its PR's base measured on the same runner
  (`AIO_DX_BASE`, rows kept per commit in `AIO_DX_ROWS` and cached); its
  times are said, not gated. Accepted growth stays a committed row of the
  same machine.

- `ax smoke <app>_<version>_<arch>.deb`: a Debian package's own name is
  read for its app id.
- The app quitting (it stops, its socket closes) right after the page
  vetoed a close (`window.close()` with a beforeunload handler) quits: the
  vetoed close, still settling, took the quit's own close of that window
  with it and the runtime stayed up; the windows left are closed again
  until they are gone.
- The desktop splash shows a second after its page loaded when its window
  never paints while hidden (a loaded machine): it stayed hidden for good;
  a splash already gone never comes back.
- A copy (`Remote`) hears this process's diagnostic bus from before it is
  online: a problem said just as the link came up was never relayed to the
  server's bus.
- `aio::testing::TestUi` counts every render however its tests share the
  process: with one tracing listener alive, tracing-core asks only the
  registering thread's own, so a render first met on a thread with none
  muted it for all; a second listener is kept for good.
- `aio::testing::TestBrowser` waits up to 120 s for a browser's DevTools
  port (a hang guard): the first system Chrome of a Windows CI runner took
  more than 30 s while running.
- An app that isn't running or has no server, asked for a pairing code or
  its profile, is told so plainly with what to type ("notes isn't running:
  start it with `ax start notes`"; no server: the aio.toml lines that
  give it one), not "the app isn't serving (no serving.json)".
- `ax dev <app> --web` with any other flag ran the desktop app; it now
  takes `--port` and `--expose` in any order and refuses other flags.
- The desktop window's page policy lets WebAssembly compile
  (`'wasm-unsafe-eval'`, as aio's `script-src`; still no `eval`).
- A clean stop leaves no socket behind: a cell's door served on the
  runtime was never dropped, so its `cell-<id>.sock` (and its folder)
  outlived the app.
- `ax ui` lists the clients of every cell, not the first 8; the Overview's
  tiles wrap instead of cutting their value ("runni…").
- A page script's `await aio.recv()` (`aio::ui::eval`) no longer hangs the
  window when the view sends later than 50 ms after it asked, and takes a
  falsy value (`0`, `false`): the renderer's own `recv` waited in a busy
  loop the message could never get past.
- `ax dev` restarts ask the app to stop over its door first (calls in
  flight finish, effects commit; Windows too, which has no SIGTERM), dx's
  restarts on a `Cargo.toml` change included; a build that left the binary
  as it was no longer restarts the app.
- `ax dev`: editor files (vim's `4913`, `#x#`, `*.tmp`, safe-write copies)
  no longer start builds; an app inside some `target` folder is heard.
- `ax dev --watch=<dirs>` narrowed nothing under dx: ax now rebuilds and
  restarts for it (dx watches all of the app).
- `ax dev` without dx: a good build after a failed one says `fixed` and
  takes the errors off the page even when the app keeps running.
- `ax dev`'s session and dx pid files hold pid and start time: a pid the
  OS handed out again is no longer taken for the session, on every OS,
  and a stray dx is stopped on Windows and macOS too.
- `ax dev` app args with spaces reach the app intact under dx (dx splits
  its `--args`; they go in `AIORT_DEV_ARGS`).
- `scripts/dx-metrics`: the live-edit times no longer include the page
  poller's start or the previous edit's patch build under load (each
  save waits until the loop is quiet).
- A signed (Authenticode) one-click Windows download finds its runtime:
  the mark is looked for before the certificate table.
- **Android: a crash at start on Android 10.** The activity's insets
  called API-30 methods with minSdk 29; Android 10 now takes the older
  path. A WebView too old for the page (Android 10's stock 74) says so on
  the screen instead of a blank page.
- **The dev page's scripts ran into each other** (`ax dev --web`,
  and so `--android`): the splash script's `(() => …)()` called the live
  reload's on its result, an error on every dev page.
- `aio::testing::TestBrowser` starts one browser at a time per process
  (started together, eight took 22 s each on an 8-core Windows, one 0.5 s)
  and reads its DevTools port only once `DevToolsActivePort` is whole.
- The app's scripts in the page (Dioxus queries: an island's mount and
  unmount, a focus, a rect) run in the order the app sent them; a big one
  could run after a small one sent later, so two `<Browser>`s could leave
  one empty and an island swapped for another could stay the old one.
- The test suite holds under load: timing tests wait on what they check
  (a condition, a gate the test opens, a page-side record of each style)
  instead of a fixed sleep or a wall-clock window; bounds on time are hang
  guards well short of what they guard against.

## [0.1.0] - 2026-11-01

The first release of aio-rs (alpha): a Rust framework for apps whose state
is cells with an event log, and its command `ax`. It is the Rust
counterpart of aio, the Deno-based framework (command `am`): a port runs
on the aio app's data (`state.db`) as it is, aio can still open it, and
aio pages and tools talk to it, so an aio app can be ported one piece at
a time ([migration guide](docs/migration/README.md)).

### Added

- **Cells** (`#[aio::cell]`, `#[aio::methods]`): state changed only by
  its methods, each call an event in a log; replay (`ax replay`), time
  travel (`ax timetravel`), derived values, invariants, state machines,
  many cells per app, versioned migrations
  ([cells](docs/state/cells.md)).
- **Persistence**: an SQLite store with snapshots and the log (folded
  past `[history] keep`), coalesced
  writes (`#[coalesce]`, `#[cell(coalesce)]`), backups, blobs, SQL,
  merging offline edits ([persistence](docs/persistence/README.md)).
- **Effects**: async methods, effects and their modes, schedules,
  notifications, reactions ([effects](docs/state/effects.md)).
- **Sync**: servers and copies over TLS (a machine root for the LAN, the
  operator's certificate for a public server), PAKE pairing, LAN
  discovery, `#[client]` rules, `visible`, server functions, routes,
  peers, plugins ([sync](docs/state/sync.md)); accounts, TOTP, OIDC and
  secrets ([accounts](docs/auth/README.md)).
- **Views**: Dioxus views drawn by a pinned Electron runtime, kept in
  the same shared store as aio's (one download for both, by aio's lock,
  completeness and use-record rules, SHA-256 pinned);
  `client!` with field-level reads (`part`), the kit (components, keys,
  forms, windowed lists, dialogs), themes, routes
  ([views](docs/ui/views.md), [kit](docs/ui/kit.md),
  [performance](docs/performance.md)).
- **Targets**: one app as a desktop window (Linux, Windows, macOS), in a
  browser (wasm, installable as a PWA), on Android, as a headless service
  or as a command-line tool (`aio::cli`).
- **Testing**: `TestCells`, `TestUi` (the real views in the runtime,
  headless), servers, sync simulation, cassettes
  ([testing](docs/testing/README.md)).
- **`ax`**: `create`, `dev` (hot-patch, live CSS), `test`, `build`
  (tar.gz, .deb, AppImage, Windows installer, macOS .app, APK, web),
  `release` (signed releases, delta updates, a GitHub workflow), `setup`,
  `doctor`, logs, reports and the running app's state, `ax ui` (the
  visual app manager, aio's amui screen for screen)
  ([ax](docs/clients/ax.md), [debugging](docs/debugging/README.md));
  `ax agent` is the brief for coding agents ([agents](docs/agents.md)).
- **Updates**: signed, gated on data compatibility, rolled back by an
  external helper when a new version fails to start
  ([build](docs/build/README.md)).
- **Working with aio** (`aio::compat`): a port's store in aio's layout
  (`[app] port_of`, `Store::open_aio`, `#[aio_cell]` fields); with feature
  `compat`, aio pages and tools on the app's socket, `AioLink` to call an
  aio app, and `#[on_aio]` to settle what aio changed
  ([data](docs/migration/data.md), [wire](docs/migration/wire.md)).
- **Install**: a prebuilt `ax` for Linux x86_64 and Windows x86_64, each
  archive's SHA-256 pinned in `install.sh` / `install.ps1`; or from
  source, on macOS too ([setup](docs/basics/setup.md)).

### Known limits

- Apps build on an aio-rs source checkout (the crates are not on
  crates.io yet): a prebuilt `ax` needs `ax create --aio <checkout>`.
- No prebuilt `ax` for macOS yet: build it from source.
- No iOS client yet.
- The prebuilt archives and app bundles are not OS-signed yet: Windows
  SmartScreen and macOS Gatekeeper warn on first start.

[0.6.6]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.6
[0.6.5]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.5
[0.6.4]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.4
[0.6.3]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.3
[0.6.2]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.2
[0.6.1]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.1
[0.6.0]: https://github.com/riagentic/aio-rs/releases/tag/v0.6.0
[0.5.0]: https://github.com/riagentic/aio-rs/releases/tag/v0.5.0
[0.4.2]: https://github.com/riagentic/aio-rs/releases/tag/v0.4.2
[0.4.1]: https://github.com/riagentic/aio-rs/releases/tag/v0.4.1
[0.4.0]: https://github.com/riagentic/aio-rs/releases/tag/v0.4.0
[0.3.0]: https://github.com/riagentic/aio-rs/releases/tag/v0.3.0
[0.2.0]: https://github.com/riagentic/aio-rs/releases/tag/v0.2.0
[0.1.0]: https://github.com/riagentic/aio-rs/releases/tag/v0.1.0
