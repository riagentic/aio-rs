# Targets

One app, one codebase, several ways to run: a desktop window, an Android
app, a page in a browser, a headless service, a command-line tool, or a
thin client of a server somewhere else. The cells and the views are the
same everywhere; what changes is the launcher, where the code runs and
where the data lives. This page is every target, every `[build]` key,
what each bundle holds and how the targets differ.

| Target | Runs as | Make it | While developing |
|---|---|---|---|
| Desktop (Linux, Windows, macOS) | the app's process, its window drawn by the shared Electron runtime | `ax build <app>` | `ax dev <app>` |
| Android | the app's library in a small activity, drawn by the system WebView | `ax build <app> --android` | `ax dev <app> --android` |
| Web | the views and cells as wasm in the browser's page (an installable PWA) | `ax build <app> --web` | `ax dev <app> --web` |
| Browser UI | a client-server app that shows its page in the system browser | `[app] ui = "browser"` | `ax dev <app>` |
| Service | cells served to clients, no window | `ax create --template service`, kind `cli` | `ax dev <app>` |
| CLI | one command on a saved cell, then out | `ax create --template cli`, kind `cli` | `ax dev <app> -- <args>` |
| Thin client | a window (or a phone app) on cells another process serves | `[app] mode = "client"` | `ax dev <app>` |
| iPhone, iPad | the app's server page in a WKWebView (an Xcode project), the app's web build bundled for standalone use (`--ios --standalone`), or in Safari on the Home Screen | `ax build <app> --ios` (`--standalone` for a standalone app) | `ax dev <app>` (the server) |

What a machine needs for each: [setup](../basics/setup.md). Releasing and
updating each: [release](release.md).

## The app's role: `[app] mode`

| `mode` | Cells live | Listens | A window |
|---|---|---|---|
| `standalone` (default) | in the app's own process | nothing | yes |
| `client-server` | here, and served (`[server] listen`) | yes | yes (or the browser, `ui = "browser"`) |
| `client` | on a server (`[client] server`, or one paired with `ax pair`) | nothing | yes |
| `server` | here, served | yes | no |
| `cli` | in the tool's process, for one command | nothing | no |

`aio::Source::for_app(&cfg, &dirs)` opens the right one for the mode;
a mistake is a compile error naming the key:

```rust
use aio::config::Config;

# fn main() {
let e = Config::parse("[app]\nid = \"team\"\nmode = \"client-server\"\n").unwrap_err();
assert!(e.contains("[server] listen"), "{e}");
let e = Config::parse("[app]\nid = \"team\"\nui = \"browser\"\n").unwrap_err();
assert!(e.contains("client-server"), "a browser UI needs its own server: {e}");
let ok = Config::parse("[app]\nid = \"team\"\nmode = \"client\"\n\n[client]\nserver = \"192.0.2.10:8100\"\n\n[capabilities]\nnetwork = [\"192.0.2.10\"]\n");
assert!(ok.is_ok(), "{ok:?}");
# }
```

## `ax build`: what, for which machines

```sh
ax build notes                          # [build] targets, else this OS's bundle
ax build notes --list                   # the kinds, and the app's targets
ax build notes --targets desktop,deb    # some of them (labels or kinds)
ax build notes --platforms linux,windows
ax build notes --deb                    # the bundle and its .deb (--appimage too; --windows, --android: that kind alone)
ax build notes --aab                    # the APKs and the bundle for Google Play, checked as Play checks it
ax build notes --web                    # the web app instead, in dist/notes-web/
ax build notes --sizes                  # the release binary against its budget, packed nowhere
ax build notes --smoke                  # then start each Linux bundle headless and stop it
```

Everything lands in the workspace's `dist/`. One target failing doesn't
stop the rest: the summary names each failed one and the command that
builds it alone. Every build also writes `dist/<id>.manifest.json`: what
was built, from which commit, each target's files, and a warning when the
same version was built before from other sources or when the tree was
dirty (a dirty build is never a release).

### The kinds

| Kind | Makes | Where it builds |
|---|---|---|
| `desktop` | this OS's bundle: Linux `.tar.gz`, macOS zipped `.app`, Windows one-click `.exe` and a `.zip` | each of `platforms` |
| `windows` | the Windows `.exe` and `.zip`, cross-built from Linux (`--windows`) | Linux, with MinGW |
| `deb` | a Debian package (`--deb`; needs `[app] maintainer`) | Linux |
| `appimage` | one portable Linux file (`--appimage`) | Linux |
| `dmg` | a macOS disk image to drag into Applications | a Mac (or one over ssh) |
| `cli` | a headless binary on `PATH`, no menu entry; a server's (a `client-server` app's too) also gets its supervisor files | each of `platforms` |
| `android` | signed APKs, one per CPU, and the `.aab` for Google Play when asked (`--android`; `--aab`) | Linux, macOS, Windows |
| `web` | the installable web app in `dist/<id>-web/` (`--web` alone) | anywhere with the `wasm32` target |
| `ios` | the Xcode project of an iPhone and iPad client in `dist/<id>-ios/` (`--ios` alone) | anywhere; Xcode on a Mac builds it |

Nothing declared: `desktop`, or `cli` for a `server` or `cli` app.

### Every `[build]` key

```toml
[app]
id = "notes"
name = "Notes"
version = "1.4"
maintainer = "Notes Team <team@example.org>"

[build]
targets = ["desktop", "deb", { name = "admin", kind = "cli", bin = "notes-admin" }]
platforms = ["linux", "windows", "macos-arm64"]
budget_mb = 12
smoke = true
runtime = "shared"
chromium_extras = "keep"
css = "tailwindcss -i src/app.css -o assets/style.css"

[build.assets]
"/media" = "media"

[build.splash]
image = "assets/splash@2x.png"
text = "{title}"
min = "400ms"
max = "15s"
background = ["#f6f7f9", "#14161a"]
font = "sans-serif"
font_size = 14
bold = false
fade = "200ms"

[build.macos]
bundle_id = "org.example.notes"
host = "builder@mac.example.org"

[build.android]
application_id = "org.example.notes"
keystore = "keys/release.jks"
key_alias = "notes"
aab = true
schemes = ["notes"]
camera = false
microphone = false
color_scheme = "system"
universal = false
strict = false
```

| Key | Default | Means |
|---|---|---|
| `targets` | `["desktop"]` (`["cli"]` for a server or CLI) | kinds, or `{ name, kind, bin }`: a label, its kind (else the name), the workspace binary it builds (else the app) |
| `platforms` | this machine | each desktop and `cli` target for each of `linux`, `linux-arm64`, `windows`, `windows-arm64`, `macos`, `macos-arm64`, `host` |
| `budget_mb` | none | the release binary's size budget; a build above it fails and names the crates that take the space (unset: one bigger than most is only told) |
| `smoke` | false | every build then starts each bundle it can (as `--smoke`) |
| `runtime` | `shared` | `shared`: one Electron per machine, fetched at the first start; `bundled`: inside the package, for offline machines |
| `chromium_extras` | `keep` | a bundled runtime's software Vulkan and DirectX shader compilers; `strip` drops them (smaller, draws worse where no GPU driver works) |
| `css` | none | a CSS toolchain run before every build ax makes (`ax start`, `dev`, `build`, `test`…) and on every change in `ax dev`: a command split on spaces, or an argv list; never through a shell |
| `[build.splash]` | none | [the splash](#the-splash) |
| `[build.assets]` | none | folders beside `aio.toml` built into the app by URL prefix, answered at the same path in the window, the app's server, the web build and the APK ([build](README.md#build-ax-build)) |
| `[build.macos]` | | [macOS](#macos) |
| `[build.android]` | | [Android](#android) |

The app's name, version and icon come from `[app]` and the app's folder:
`[app] name` is the window title, the menu entry and the bundle's name;
`[app] id` is the binary, the package name and the data's home;
`assets/icon.png` beside `aio.toml` (a square PNG, 512 px or more) is the
icon of every package and, built in by `aio::config!()`, of the running
window; `assets/icon.ico` is the Windows exe's as it is. None: a
monogram of the name in the app's hue, drawn at each size, 512 px plus an
SVG for Linux. `ax build` says when an icon can't be used: not square,
an `icon.svg` (not read), an `icon.png` outside `assets/`. Versions:
[build](README.md#versions).

### One repo, several apps

A labelled target with `bin` builds another binary of the workspace, with
its own `aio.toml`, its own id and its own data:

```toml
[build]
targets = [
  "desktop",
  { name = "pro", kind = "desktop", bin = "notes-pro" },
  { name = "admin", kind = "cli", bin = "notes-admin" },
]
```

`ax build notes --targets pro` builds one; `ax start pro` and `ax dev
pro` find the binary by its label. Two targets that would write the same
file are refused; two apps that show the same name in the menu are
warned about.

A labelled target may also carry its own (aio's `build.targets.<label>`):

| Key | Over | Does |
|---|---|---|
| `platforms` | `[build] platforms` | the platforms this target is built for |
| `title` | `[app] name` | the name it is installed and shown under: menu entry, bundle, window title (stamped into its build) |
| `ui` | `[app] ui` | `window` or `browser` (a `client-server` app's), stamped into its build |
| `entry` | | aio's spelling of `bin` |

```toml
[build]
targets = [
  "desktop",
  { name = "kiosk", kind = "deb", platforms = ["linux-arm64"], title = "Notes Kiosk" },
]
```

```rust
# fn main() {
let cfg = aio::config::Config::parse(
    "[app]\nid = \"notes\"\n\n[build]\ntargets = [\"desktop\", { name = \"admin\", kind = \"cli\", bin = \"notes-admin\" }]\n",
)
.unwrap();
let admin = &cfg.build.targets[1];
assert_eq!((admin.name.as_str(), admin.kind.as_deref(), admin.bin.as_deref()), ("admin", Some("cli"), Some("notes-admin")));
assert_eq!(cfg.mac_bundle_id(), "aio.rt.notes", "unset: aio.rt.<id>");
# }
```

### Two apps, one workspace

Two apps on the same core (a desktop app and a simpler phone app) are two
app folders, each its own `aio.toml` and launcher, and shared library
crates both depend on:

```text
purse/
  Cargo.toml           [workspace] members = ["core", "desk", "desk/app", "phone", "phone/app"]
  core/                the cells and logic both use: no aio.toml
  desk/aio.toml        [app] id = "purse"
  desk/src/lib.rs      its views, `pub use core::Wallet`
  desk/app/            its launcher: [[bin]] name = "purse", aio::config!()
  phone/aio.toml       [app] id = "purse-lite"
  phone/app/           [[bin]] name = "purse-lite"
```

`ax build purse` and `ax build purse-lite` each build one app, with its
own id, version, bundle (`dist/purse-…`, `dist/purse-lite-…`), credits
and home (`apps/purse`, `apps/purse-lite`): one app's data is never the
other's, even with the same cells. Each launcher's `aio::config!()` builds
in the nearest `aio.toml` at or above it, so `aio::config!()` belongs in
the launchers, never in `core/` (it would find none, or the wrong one).
The binary names are the ids: two apps of one binary name are refused in
ax's shared build folder. `[profile.*]`, `.cargo/config.toml` and
`rust-toolchain.toml` are the workspace's, at its root.

### Other operating systems: `platforms`

Each platform is a Rust target; a cross build needs it installed and a
linker for it, and what is missing is said before cargo runs, with the
command that adds it:

| Name | Rust target | Linker from Linux |
|---|---|---|
| `linux` | `x86_64-unknown-linux-gnu` | `x86_64-linux-gnu-gcc` |
| `linux-arm64` | `aarch64-unknown-linux-gnu` | `aarch64-linux-gnu-gcc` (`gcc-aarch64-linux-gnu`) |
| `windows` | `x86_64-pc-windows-gnu` | `x86_64-w64-mingw32-gcc` (`gcc-mingw-w64-x86-64`) |
| `windows-arm64` | `aarch64-pc-windows-gnullvm` | `aarch64-w64-mingw32-clang` (llvm-mingw) |
| `macos` | `x86_64-apple-darwin` | zig (fetched by ax) |
| `macos-arm64` | `aarch64-apple-darwin` | zig (fetched by ax) |
| `host` | this machine's | |

On a Mac, its own tools build both CPUs. On Linux or Windows, zig links
the app: the first macOS build fetches zig 0.15.2 (`ax setup` only says if it is here) into
aio-rt's tools and checks its SHA-256. Add Rust's targets once:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
ax build notes --platforms macos-arm64,macos
```

- No Apple SDK is needed or copied. zig carries its own libSystem stubs;
  ax writes stubs for the two other system libraries an app links
  (CoreFoundation, for the local time zone, and libiconv): the names of
  the functions used, nothing more. A library that links another macOS
  framework fails to link here, naming it: build that app on a Mac.
- zig's linker signs the arm64 binary ad hoc, as Apple silicon requires.
  The bundle is not sealed (`codesign` runs on a Mac only); it opens like
  one built on a Mac.
- A `.dmg` and `--smoke` need a Mac. `[build.macos] host` (or
  `AIO_MACOS_SSH`, which it outranks) names one over ssh
  (`[ssh options] [user@]host`): the sources go there, it builds (and
  smoke-tests with `--smoke`) there, the files come back into `dist/`.
  With one named, every macOS target is built there.

### Size: `--sizes` and the budget

`ax build notes --sizes` builds the release binary with ax's link flags
and shows it against its budget, and which crates take its space; it
packs nothing. A plain `cargo build --release` lacks those flags and is
a few percent bigger: don't size with it. `budget_mb` is a limit you set,
so a new dependency's weight is noticed: a build over it is never packed.
With none, a binary over 10 MB (a server: 8; each half again on Windows)
is said, and packed. `[build.android] budget_mb` is each per-CPU APK's.

### Start what you built: `--smoke`

`ax build notes --smoke` (or `[build] smoke = true`) unpacks each bundle
into a throwaway sandbox and starts it as a user would, on a display no
one sees (Xvfb, else the runtime's own headless mode; never the person's
screen) with a private D-Bus. A window app must open its window, stop on
SIGTERM, leave nothing running and log no panic, report or degraded part;
a server must boot on a free port; a CLI must answer `--version` with its
id. A window also checks itself, a second after its page loaded: every
file the page names or loaded and every `[build.assets]` file answers
200, and every declared guest preload (`Web { preloads }`) attaches in a
sandboxed guest without an error. Each failure is a `REFUSED` line, and
any `REFUSED` line fails the smoke, as in aio:

```text
  ✗ page: 2 of 3 asset URLs answer 200, 0 of 1 guest preloads attach
    [aio-shell] smoke: asset REFUSED: aio://app/media/none.png answers 404
    [aio-shell] smoke: guest preload REFUSED: probe.js: broken preload
```

`ax smoke <artifact>` does one file and reports its boot time and its
window's memory.

- Linux bundles, `.deb` and AppImage: on this machine.
- A Windows `.zip`: on Windows, this one or the one `AIO_WINDOWS_SSH`
  names; it is stopped through its door (`<app> --quit`).
- A macOS `.zip`: on the Mac that built it; its window shows on that
  Mac's screen until it is asked to stop.

Every other artifact of the build is listed with why, never skipped in
silence: `not smoke-tested: notes-1.0.0-windows-x64.zip: built for
windows`, an APK (`ax test --android` starts one), a web build, the
one-click `.exe` or a `.dmg`. `--smoke-strict` fails the build on any of
them: use it on the machine whose job is to prove the release.

## Desktop

<!-- ask: ship a desktop app for Linux, Windows or macOS -->

```rust,ignore
// ax create's template (app/src/main.rs), compiled by ax's own tests:
let cfg = aio::config!();
let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
_ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
aio_shell::run(app::App, aio_shell::Window { width: 900, height: 640, ..aio_shell::Window::of(&cfg) }, &dirs)
```

- `aio_shell::start` takes the app's launch flags ([dev](dev.md#the-apps-own-launch-flags))
  and claims its data; a second launch hands its arguments to the running
  copy, which comes to the front. `Source::for_app` opens the cell on this
  process's store, or a synced copy of `[client] server`'s (a client with
  no server it can reach shows its connect page); `aio_shell::run`
  opens the window ([views](../ui/views.md#the-window)).
- The views run in the app's Rust process; the window only draws them.
  Every crate, file, thread and the SQL store work in a view's code.
- `Window` holds the title, size, icon, background before the first
  paint, `lang`, `dir`, viewport, tray, extra `<head>` markup, embedded
  sites (`web`), page permissions (`"clipboard-read"`, `"camera"`, `"microphone"`…), the
  beforeunload prompt and the window's own keys. The window's size and
  place are saved per app and put back, on the screen it was on.

### The shared runtime

The window is drawn by a pinned Electron (the newest release of aio's major),
shared by every aio-rs and aio app on the machine: one copy per version, in
aio's Electron store (`~/.local/share/aio/electron/`, `~/Library/Application
Support/aio/electron/`, `%LOCALAPPDATA%\aio\electron\`).

- Fetched at an app's first start (or by `ax setup`, `ax runtime --fetch`)
  from Electron's releases, checked against the SHA-256 the build pins, unpacked
  beside its place and renamed in, so a half download is never used.
  `AIORT_ELECTRON_MIRROR` names another source; `AIORT_RUNTIME` a runtime
  folder to use as is.
- It is aio's, never the app's to update: an update of the app that needs
  a newer runtime fetches it before it swaps.
- `ax prune` lists what no installed app names and nothing started from in
  30 days (`--yes` deletes it); `ax runtime` says where it is.
- An uninstall (`uninstall.sh`, Windows' Settings › Apps, `ax remove`)
  takes from the store what no other installed app names: the last aio-rs
  app gone takes its Electron with it, never one another app (aio's too)
  starts from or is running.
- `[build] runtime = "bundled"`: the runtime goes into the package beside
  the binary, trimmed (English locales only, and with `chromium_extras =
  "strip"` the GPU extras), for machines without a network.
- The GPU: drawn on it, and in software where it failed twice in a row;
  `AIORT_GPU=software` or `hardware` decides.

### Linux

| File | Install | Remove |
|---|---|---|
| `notes-1.4.7-linux-x64.tar.gz` | `tar -xzf`, then `./install.sh`: for this user, no root | `uninstall.sh` (keeps the data, not the cache; `--data` removes it too) |
| `notes_1.4.7_amd64.deb` (`--deb`) | `sudo apt install ./notes_1.4.7_amd64.deb` | `sudo apt remove notes` |
| `notes-1.4.7-x86_64.AppImage` (`--appimage`) | run it as is, or `ax install notes --appimage` | delete it, or `ax remove notes` |

- `install.sh` puts the binary in
  `$XDG_DATA_HOME/aio-rt/install/<id>/versions/<version>/` (or
  `$AIORT_INSTALL_ROOT/<id>/…`) with `current` pointing at it (how updates swap versions), links `~/.local/bin/<id>`,
  writes the menu entry and its icon, and `installed.json` (what and from
  where; `ax installed` reads it). The menu entry's window class is the
  app id, so the taskbar groups its window under its icon.
- A `.deb` installs system-wide (`/usr/lib/<id>`, `/usr/bin/<id>`, the
  menu entry) and depends on the libraries Electron needs (GTK 3, NSS,
  GBM, ALSA…). The package manager updates it: the app's own updater stays
  off. The package's version sorts like the app's (`1.4.0-rc.1` is
  `1.4.0~rc.1`, before `1.4.0`).
- An AppImage carries the pinned AppImage runtime (checked by its
  SHA-256) and the app; the Electron runtime is still shared. An app run
  from one updates by replacing the file (`ax release --appimage`).
- `ax install <app> --appimage` (aio's installer): the AppImage copied to
  `$XDG_DATA_HOME/aio-rt/install/<id>-appimage/<id>.AppImage` (where its
  updates go), its icon, and a menu entry whose `Exec` makes a private
  `TMPDIR` (`$XDG_CACHE_HOME/aio-rt/<id>/tmp`, mode 0700) before the
  AppImage runs: the AppImage runtime unpacks into `TMPDIR` before any of
  the app can run, and `/tmp` is shared. `ax installed` lists it as
  `<id> (AppImage)`, `ax remove` takes it away.
- None of them carries the runtime unless `runtime = "bundled"`.
- Chromium's sandbox: where unprivileged user namespaces are restricted
  (Ubuntu 23.10+, some containers), the window starts with `--no-sandbox`
  and says so; `AIORT_SANDBOX=1` refuses instead
  ([troubleshooting](../debugging/troubleshooting.md#linux)). A `.deb`
  with `runtime = "bundled"` installs an AppArmor profile that lets its
  runtime (`/usr/lib/<id>/electron/electron`) make user namespaces, as
  Ubuntu's own profiles for browsers do, and confines nothing else
  (`/etc/apparmor.d/usr.lib.<id>.electron.electron`, put there by its
  `postinst` only where AppArmor 4 reads it, loaded at once, taken away
  by its removal): the sandbox runs there on Ubuntu 23.10+. No setuid-root
  helper is ever made.

### Windows

| File | Is |
|---|---|
| `notes-1.4.7-windows-x64.exe` | the one-click download: double-clicked, it installs itself and starts |
| `notes-1.4.7-windows-x64.zip` | `notes.exe` alone: what updates fetch |

- The exe installs for this user, no admin rights: into
  `%LOCALAPPDATA%\Programs\<id>`, a Start menu entry, and an entry in
  Settings › Apps whose Uninstall runs `notes.exe --uninstall` (the data
  stays, the cache goes). `notes.exe --install` installs the same way from
  a script, and starts nothing.
- Opened again, or once the installed app has updated past it, the
  download only starts the installed copy: an old download never puts its
  version over a newer install. A browser's ` (1)` in the name is fine.
- The download is compressed: a small front (aio-rs-config's
  `aio-oneclick`, ~370 KB, built with the app) and the app's exe after it
  (zstd), about half the exe (the template: 4.9 MB, downloaded 2.6 MB).
  Opened, it runs the exe under its own name (it installs and starts as
  above), unpacked once per version into the app's cache
  (`%LOCALAPPDATA%\aio-rt\cache\<id>\oneclick\`, hash-checked, older
  versions' copies removed, all of it taken by the uninstall): opened
  again, it starts as fast as the plain exe. The app's `current_exe()` is
  then that cache copy, not the file the person opened:
  `aio_shell::oneclick::front()` is the download's own path, for an app
  that looks beside it. The zip holds the plain exe, which runs where it
  is put.
- The exe and the download wear the app's icon. With `runtime = "bundled"`
  the one-click exe is the app's exe with the runtime appended (zipped
  already: not compressed again), and puts it beside the installed exe.
- Cross-built from Linux (`--windows`, or `windows` in `platforms`) with
  MinGW, or built on Windows. Set `[build.windows] sign_pfx` (and
  `timestamp`) to Authenticode-sign the app and one-click `.exe`; unset,
  SmartScreen warns on the first open ([release](release.md#signing-for-the-os)).

### macOS

| File | Install |
|---|---|
| `notes-1.4.7-macos-arm64.zip` | unzip, drag `Notes.app` to Applications |
| `notes-1.4.7-macos-arm64.dmg` (kind `dmg`) | open, drag `Notes.app` onto the Applications link |

- The `.app` holds the binary, its icon (an `.icns` made in Rust with every
  slot from 16 to 1024 px: `assets/icon.png` scaled, or the monogram drawn),
  `Info.plist` with `[build.macos] bundle_id` (else `aio.rt.<id>`; it is
  the app's identity, never change it), macOS 11 as the minimum, and the
  camera's and the microphone's usage texts (macOS asks in the app's name
  once its page asks, `Window { permissions }` allowing it). It is
  signed ad hoc (Apple silicon runs nothing unsigned), not with a
  Developer ID, and not notarized: Gatekeeper asks on the first open of a
  downloaded copy (Control-click → Open once, or
  `xattr -dr com.apple.quarantine Notes.app`).
- The bundle only launches the app; the Dock entry is the window's.
- Opened from its disk image or from Downloads, the app runs where an
  update can't replace it (a read-only image, or the copy macOS makes of
  a quarantined app). Once its window is up it offers, once, to move
  itself into Applications and restart from there; "Not Now" is
  remembered. `AIORT_MOVE_TO_APPLICATIONS=never` turns the offer off,
  `move` moves without asking (an unattended install). An update that
  can't replace the app is refused before it downloads, saying why.
- Dragging `Notes.app` to the Trash removes the program only. What stays,
  all under the user's `Library`: the app's home with its data and logs
  (`Application Support/aio-rt/apps/<id>/`), its cache
  (`Caches/aio-rt/<id>/`), its staged updates
  (`Application Support/aio-rt/install/<id>/`) and the shared runtime
  other aio-rs apps may use. To clean up: run
  `Notes.app/Contents/MacOS/<id> --uninstall` before trashing it (the
  runtime goes when no other app names it; `ax prune --yes` does the
  same afterwards), then delete those three folders. The data is in the
  first: keep it to keep the data.
- Built on a Mac (`codesign`, `hdiutil`, `ditto`), on one over ssh, or
  as an unsealed `.zip` on Linux or Windows
  ([platforms](#other-operating-systems-platforms)).

### The splash

```toml
[build.splash]
image = "assets/splash@2x.png"   # a PNG in the app's folder; …@2x.png is drawn at half its size
text = "{title}"                 # under the image; {title} is the app's name
min = "400ms"                    # once shown, at least this long
max = "15s"                      # no window by then: it goes anyway
background = ["#f6f7f9", "#14161a"]  # light, dark; unset: the app's own colours
font = "serif"                   # Android: the text's font family; unset: the system's
font_size = 16                   # Android: points; unset: 14
bold = true                      # Android: the text in bold
fade = "300ms"                   # Android: its fade out; unset: 200 ms
```

Shown from the app's start until its window has loaded, on the desktop,
the web build and Android (there the starting window is already its
colour). The image is built into the app.

## Android

<!-- ask: ship an Android app -->

```rust,ignore
// ax create's template (app/src/lib.rs), compiled by ax's own tests:
#![cfg(target_os = "android")]
aio_shell::android_app!(aio_shell::android::App {
    config: || aio::config!(),
    version: aio::app_version!(),
    root: app::App,
    window: aio_shell::Window::default(),
    setup: |cfg, dirs| {
        _ = app::SOURCE.set(aio::Source::for_app(cfg, dirs)?);
        Ok(())
    },
});
```

The app's library is built as a `cdylib` for each CPU and loaded by a
small Java activity; the view tree lives in Rust and the system WebView
only draws it. DOM edits and events cross a message port: the page has no
network, loads no file and sees nothing else of the app. Its origin is a
reserved `https://app.invalid`.

### What it needs, what it makes

- On Linux, macOS or Windows: the Android SDK (`ANDROID_HOME`,
  `ANDROID_SDK_ROOT`, each the SDK or its parent, else the OS's default:
  `~/Android/Sdk`, `~/Library/Android/sdk`, `%LOCALAPPDATA%\Android\Sdk`)
  with an NDK and build-tools; a JDK 17 to 23 (each candidate's `javac`
  asked its version, so a JRE is never taken: `JAVA_HOME` when it fits,
  else the newest up to 21 in the OS's JDK folders, Android Studio's own
  included); any Gradle 8.9 or newer (9 too) on `PATH` or in
  `~/.gradle`, which only writes the wrapper: the build runs Gradle 8.14.3,
  pinned; and the Rust targets `aarch64-linux-android`,
  `armv7-linux-androideabi` and `x86_64-linux-android`. `ax setup --check`
  names what is missing.
- `ax build notes --android`: `dist/<id>-<version>-android-arm64-v8a.apk`,
  `…-armeabi-v7a.apk` (32-bit ARM, as aio ships it) and `…-x86_64.apk`,
  each zipaligned, signed and within `[build.android] budget_mb` if set; with
  `universal = true` also `…-android-universal.apk` (every CPU in one file,
  to share; `ax install` takes it when there is none for the phone's CPU);
  with `--aab` (or `aab = true`) also `dist/<id>-<version>-android.aab`
  for [Google Play](#google-play).
  minSdk 29 (Android 10, the oldest whose WebView still gets updates, as
  aio), targetSdk 36 (Android 16: the level Google Play takes new apps and
  updates at since 2026-08-31; Back reaches the app through the system's
  dispatcher, as Android 16 gives it).
- `ax build notes --android --debug`: debug APKs instead
  (`…-android-<abi>-debug.apk`), debuggable and signed with Android's debug
  key: the page shows in `chrome://inspect`. Install one with
  `ax install notes --android --apk <file>`.
- The version code is aio's: `major·10⁸ + minor·10⁶ + patch`, so `1.4.7`
  is 104000007 and a port's APK installs over the aio APK of the same
  version number (aio's third number is its build count). Out of range
  (major over 20, minor over 99, patch over 999999) is refused, never
  wrapped. A prerelease shares its release's code, so never ship both to
  the same users.

### Identity and signing

```toml
[build.android]
application_id = "org.example.notes"  # its permanent identity; unset: aio.rt.<id> (a port: aio's)
keystore = "keys/release.jks"         # relative: the app's folder; unset: aio's key for the app
key_alias = "notes"
```

- Android updates an installed app only from an APK with the same
  application id signed by the same key. Never change either once
  users have it.
- No keystore named: a key is made on first use in
  `~/.config/aio-rt/keys/<id>.android.p12`, RSA 4096 (the only kind
  Google Play signs with, so the app's installs can later take Play's
  updates). Keep it (back it up): a lost key means users must uninstall
  to get the next version. A port signs with aio's key instead (below).
- A key aio-rs made before its keys were RSA is EC P-256: it is kept
  (the installs need it), and each release build says what it costs:
  phones with those APKs can't later take the app's updates from Play
  without an uninstall. Before the app has users, delete it and its
  `.pass` file (the next build makes an RSA key), or name an RSA keystore.
- The password is never in `aio.toml`: the build reads
  `AIO_ANDROID_KEYSTORE_PASSWORD` (and `AIO_ANDROID_KEY_PASSWORD` when
  the key has its own). In CI, `AIO_ANDROID_KEYSTORE` and
  `AIO_ANDROID_KEY_ALIAS` override the file's. A named keystore that
  can't be used is refused before anything builds.

```rust
# fn main() {
let cfg = aio::config::Config::parse(
    "[app]\nid = \"notes\"\n\n[build.android]\napplication_id = \"org.example.notes\"\nschemes = [\"notes\"]\n",
)
.unwrap();
assert_eq!(cfg.build.android.schemes, ["notes"]);
let bad = |toml: &str| aio::config::Config::parse(toml).unwrap_err();
assert!(bad("[app]\nid = \"notes\"\n\n[build.android]\nschemes = [\"https\"]\n").contains("the system's"));
assert!(bad("[app]\nid = \"notes\"\n\n[build.android]\napplication_id = \"notes\"\n").contains("not an Android package name"));
# }
```

### Google Play

```sh
ax build notes --aab      # or [build.android] aab = true, for every build
```

`dist/<id>-<version>-android.aab` holds every CPU type (a build for one
alone, as `ax test --android` makes, never writes it). Its key is Play's
**upload key**: with Play App Signing (Play's default) Google signs what
phones get, and the upload key only proves an upload is yours (lost:
Play resets it on request). Play takes an RSA upload key of 2048 bits or
more. The bundle is signed with the keystore named
([above](#identity-and-signing)); with none, with an upload key aio-rs
makes for the app on first use, `~/.config/aio-rt/keys/<id>.upload.p12`
(RSA 4096; back it up), apart from the APKs' key (Play's advice: a
separate upload key), never Android's debug key (a port's APKs', below).
The build names the key.

Before it says the bundle is made, the build checks it as Play does
(Gradle's bundletool validated its structure as it made it): a target of
API 36 or higher and not debuggable (its manifest, read by the SDK's
`aapt2` from an APK of the same build), an RSA upload key of 2048 bits
or more, the app's library for every CPU type. Whatever Play would
refuse (an own `android/app/build.gradle.kts` targeting lower, an EC
keystore named) fails the build with the reason, not the upload. Then it
names the upload steps: Play Console, the app, Test and release, a track
(internal testing first), Create new release.

The version code (above) must grow with each upload: Play refuses one it
has seen. Users who already run your APK from elsewhere update to Play's
only when Play signs with the same key, given to Play as the app signing
key at the first upload: Play takes only an RSA one, as aio-rs's own
APK key is (one made before is EC: the build says so, above).

### Over aio's APK: a port's upgrade

A port (`[app] port_of = "notes"`, [migration](../migration/README.md))
installs over the aio APK of that app, its data with it:

- Its application id is aio's, `app.aio.<port_of without non-[a-z0-9]>`
  (a declared `application_id` wins: give the aio app's own when it had
  one, or when its APK's name was not its id).
- Its version code is aio's formula (above): give it a version above
  the aio build's (`1.2.346` over aio's `1.2.345`).
- No keystore named: it signs with this machine's Android debug key
  (`~/.android/debug.keystore`; `ANDROID_USER_HOME`, or `$XDG_CONFIG_HOME/.android` when Gradle put it there), the key
  aio's default build signs with; the build says so. An aio release that
  was signed with your keystore: name the same one (`keystore`, or
  `AIO_ANDROID_KEYSTORE`).
- At its first start the aio APK's state (`filesDir/aio-store`, key
  `aio:<port_of>`) becomes the port's store in aio's layout, which its
  cells start from as from aio's desktop `state.db`; once (only while the
  port has no store), and aio's files are left as they were.

### The dev loop

```sh
ax dev notes --android                 # the attached emulator (before a phone), else AIO_AVD booted
ax dev notes --android --device R58N…  # that one (or ANDROID_SERIAL)
ax dev notes --android --native        # the app itself, rebuilt on each save
```

- An app with a web build (`ax create`'s has one) runs as its dev page, as
  aio's `dev:android`: a thin dev APK (no library: Gradle only, no NDK)
  is built once and installed once beside the real app
  (`<application id>.dev`, "Notes (dev)"); `ax dev --web` serves the page
  on this machine, `adb reverse` brings it to the device's
  `http://127.0.0.1:<port>`. A Rust edit of the page's crate is
  hot-patched into the page on the device, its state kept (an emulator:
  0.2 s for a view, 0.3 s for a cell method, save to screen); an edit a
  patch can't take rebuilds the page and reloads it there (its cells
  kept in the page's storage); a stylesheet or markup edit shows on the
  device at once (0.02 s), nothing built, the views' state kept
  ([dev](dev.md#the-web-build-while-you-work)). The page is the web build's: its cells run in the
  page, not in a native library. Ctrl-C removes ax's reverse (only its
  own); one a killed session left is removed at the next start.
- `--native`, or an app without a web build: the app's own library as a
  debug dev copy beside the real app (`.dev`), built for that device's
  CPU only, installed and started again on every save.
- No device attached: `AIO_AVD` (else the first AVD) is booted, on
  console port `AIO_AVD_PORT` when set, without a window where there is no
  display, and waited for (up to 180 s); it is left running for the next
  run.
- The app's log, its page's console and a crash reach the terminal as
  `[device] …` (`adb logcat -s aio AndroidRuntime chromium`), a page
  error with its file and line.

### The emulator lane

```sh
ax test notes --android                # AIO_AVD booted when none is attached
ax test notes --android --device emulator-5556
```

The app's release APK for the device's CPU is built, installed and
started; the lane passes once the window is ready within 60 s and the app
still runs 3 s later, and fails with the device's own lines on a crash.

### How it behaves on a phone

| Concern | What aio-rs does |
|---|---|
| The OS kills the app | every commit is on disk before the call returns (`durability = full`, always on a phone); the next start comes back to it |
| The page's renderer is lost (memory) | the WebView is rebuilt and the page reloads; what was committed is in the store. A second loss within 10 s stops the app instead of looping |
| Back | the views' handlers first ([routing](../ui/routing.md#back)); none takes it: the page's history, then the app leaves |
| Deep links | `[app] schemes = ["notes"]` (every platform; `[build.android] schemes` adds Android-only ones): a `notes://…` link opens the app (one copy, `singleTask`) and reaches it (`aio::ui::links`; a `router!` goes there). Lower case; none of the system's (`https`, `content`, `file`…) |
| The camera and the microphone | `camera = true`, `microphone = true` declare them (optional hardware: it still installs without one); the window must allow `"camera"`, `"microphone"` (or `"media"`, both); Android asks once, for those not yet granted. Only `getUserMedia({ video, audio })`: anything else asked with them is denied; `aio::kit::QrScanner` reads QR codes with it ([kit](../ui/kit.md#qr-codes-from-the-camera)) |
| Notifications | what a cell tells (`cx.tell(Tell::notify(..))`) is the phone's notification, as it is the desktop's: a tap brings the app forward and goes to its `route` (`aio_shell::desktop::use_asks` in the root), one with the same `tag` replaces the last, `silent` makes no sound. Android 13 and later needs `permissions = ["android.permission.POST_NOTIFICATIONS"]`; the person is asked at the first notice (that one is not shown) |
| Another app's activity, for its result | `aio_shell::intent::start(&Intent::new(action).package(p).extra(name, Extra::Bytes(..))).await`: its result code, data and extras (strings, ints, longs, bools, bytes, their lists, URIs, lists of bundles; another app's own `Parcelable` comes as the parcel's bytes, `raw`). The activity's own `onActivityResult` routes it: no template file to replace. The other app must be visible: `queries = ["com.example.vault"]` |
| Permissions the app names | `permissions = ["com.example.vault.ACCESS", "android.permission.VIBRATE"]`: a `<uses-permission>` each. A dangerous one is asked when the app needs it: `aio_shell::intent::request_permissions(&[..]).await` (true: all granted) |
| A content provider | `aio_shell::intent::query(uri, &["column"])`: its rows as text (a blob in base64), off the views (it blocks) |
| A link that leaves the page | goes to the app that opens it (the browser, mail, the dialer), only from the page itself after a tap, as on the desktop: a frame's, or one a script starts by itself, is not opened (`link NOT opened` in the log) |
| `<input type="file">` | the system's picker; the app gets exactly what the user picks, no permission |
| A download the page starts | a link on the network goes to Android's DownloadManager (into Downloads, with its notification); a `data:` one is saved where the user picks; a `blob:` one is logged (the page has no network to read it: the app saves files, `aio_shell::page::save`) |
| The phone's images | `aio::ui::local_file_url(path)` (images only, as on the desktop) |
| System bars, cutouts, keyboard | edge to edge, the page padded clear of them (Android 10 too) |
| Light and dark | `color_scheme = "system"` (the phone's), `"light"` or `"dark"` |
| The page's console | in the device's log (`adb logcat -s aio`) |
| Networking | the app's Rust does it (sync, outbound HTTPS), not the WebView: no mixed-content rule applies to a `ws://` server on the LAN |

### Onto a phone

```sh
ax install notes --android            # the newest APK for the attached phone's CPU, then started
ax install notes --android --build    # build first
ax install notes --android --device R58N… --no-launch
ax install notes --android --emulator # an emulator may be the device
ax install notes --android --apk dist/notes-1.4.7-android-arm64-v8a.apk
```

A phone needs USB debugging on (`adb devices` lists it); `--device`, else
adb's own `ANDROID_SERIAL`, names one of several. The APK is the app's
own exactly (`<id>-<version>-android-<abi>.apk`: `notes` never takes
`notes-pro`'s). An APK older than the sources is refused (it would put the
last build on the phone and say done). `ax release notes --android` publishes the APKs for updates
([release](release.md)).

### Native Android code: `android/`

Files in the app's `android/` folder go over the generated Gradle project,
path for path: a file there replaces the template's whole, or adds one
(a Java class, a resource). Text files get the same placeholders filled
(`{{APPLICATION_ID}}`, `{{NAME}}`, `{{VERSION}}`…). The build says which
files it took, and records what it replaced in `.aio/android-overlay.json`
(commit it): when a newer aio-rs changes a template file you replaced, the
build warns until your copy changes too. An own `MainActivity.java` is
checked for what the template's does (the insets frame and its Android 10
path, Back through the system's dispatcher, the renderer-loss recovery,
the splash), each loss named. A
`{{TOKEN}}` no placeholder fills is named too (a typo, or another aio's
key). With `[build.android] strict = true` a drift or a loss fails the
build instead. Replace that file last: what apps wanted it for most, a
screen no screenshot shows, is `[build.android] secure_screen = true`.

## Web

<!-- ask: run the app in a browser -->

```rust,ignore
// ax create's template (src/lib.rs), compiled by ax's own tests:
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web() {
    let id = option_env!("AIORT_APP_ID").unwrap_or(env!("CARGO_PKG_NAME"));
    _ = SOURCE.set(aio::Source::Local(aio::Handle::saved(id)));
    aio::web::launch(App);
}
```

- `ax build notes --web` builds the app's library for `wasm32` (release),
  binds it with `wasm-bindgen` (the version the lock names; `ax setup`
  fetches it) and writes `dist/<id>-web/`: the page, a web manifest, the
  Apple Home Screen tags, icons, an offline service worker, and the
  wasm's size raw and gzipped; with `[build.splash]`, iOS's launch images
  (one per iPhone and iPad screen, the splash on its background), with
  `[build.assets]`, those files at their paths. Put it on any HTTPS host, or serve it from
  the app's own server (`aio::http::Http::shell(dir)`).
- What the page fetches is made small: the kit's stylesheet and air's
  interpreter are built into the wasm without comments or needless
  spaces, and wasm-bindgen's script and the page's own lose theirs (lines
  stay lines; the template's first visit: 123.3 KB gzipped, drawn the
  same). Formatting a float
  (`format!("{x}")` of an `f64`) adds ~10 KB of wasm: print integers
  where you can.
- `--web --dev`: a debug build whose page shows its errors on it.
- The service worker precaches every file of the build (code checked
  against its digest), answers same-origin requests cache-first, gives
  the page for a route the host has no file for, never caches the app's
  socket, `/__aio/` or a request with the page's session header (so a
  page's credential check reaches the server), and drops older builds'
  caches. A new build is a
  new `sw.js`: the browser installs it.
- Installing needs a square icon of at least 144 px: a smaller or
  non-square `assets/icon.png` is said, and the generated one used.
- The page's policy allows no inline script and no `eval` (WebAssembly
  compiles: `'wasm-unsafe-eval'`); `[app] lang`
  and `dir` are its `<html lang>` and `dir`.
- The cells run in the page: `aio::Handle::saved(id)` is a cell of the
  page, kept in the browser's `localStorage` (per origin: scheme, host and
  port); `aio::web::sync::Remote` is a synced copy of a server's cell over
  its `/ws`, whose offline calls wait in the browser's storage, twin tabs
  mirrored.
- Served by the app's own server, `Http::painted(App)` paints each
  viewer's first page on the server (what that viewer may see: no
  `#[server]` field, `visible` rules applied), so it shows before the
  wasm runs; then the page's own views hydrate it in place
  ([views](../ui/views.md#server-rendering-and-hydration)).
- Left out in a browser: the store's history, files, blobs, SQL, the
  server, time travel and anything native. Code behind
  `#[cfg(not(target_arch = "wasm32"))]` stays out of the page.
- The browser's address bar and Back button don't follow the app's routes
  ([routing](../ui/routing.md#common-mistakes)).

## Browser UI: `[app] ui = "browser"`

A client-server app may show its UI in the system browser instead of a
window. It serves its page (its web build, painted per viewer) and opens
its address with `?token=<key>` in the default browser, then runs until asked to
stop (`ax stop`). It needs `mode = "client-server"` and a `[server]`;
`ax open notes` opens the page again.

### A server with its own page (aio's `server-app`)

One binary that serves its cells and its UI to browsers on other
machines, installed as a service: a `client-server` app built as `cli`.

```toml
[app]
id = "board"
mode = "client-server"
ui = "browser"

[server]
listen = "0.0.0.0:8100"

[build]
targets = ["cli"]
```

Its page is its web build, in its binary: `ax build` makes the app's
web build first (as `ax build --web`) and `aio::config!()` builds it in;
the app's server serves it at `/` unless the app gives a page of its own
(`Http::shell`, `ui`). `ax create <name> --template server-app` writes
one: its library's `aio` takes `kit` and `server` (nothing of the server
in its browser build), and the page's cells are
synced copies of the server's when the library's `web()` sets each
`SOURCE` to `aio::Source::Remote(aio::sync::Remote::<Cell>::open(id).await?)`
([web](../clients/web.md#where-the-pages-cells-live)). At its first start
the page is unpacked once into the app's cache folder and served from
there. An app with no web build serves the page it gives, for instance
each browser tab a live view of `App` in the app's process:
`Source::for_app_with(&cfg, &dirs, aio_shell::web::tabs(aio::http::Http::default(),
app::App, win))` (aio-shell's `web` feature).

- `ax build board` makes the CLI bundle and, beside it, its supervisor
  files, the user's and the system's ([below](#service)): the install
  lines are printed. A supervisor sets `AIO_SUPERVISED=1`, and so started
  the app serves with no window and opens no browser (no one sees that
  machine's screen); `--client=window` or `browser` in its start line
  overrides that. Run by hand it opens its page in the browser, as above.
- `ax build board --smoke` starts the bundle as its supervisor would, on
  a free loopback port, and asks for what a browser does: `/__aio/health`,
  `/`, each file the page names and each `.wasm` its scripts name must
  answer 200 (aio's `server-app` check), besides the boot, the stop and
  the log.
- Browsers on other machines: served beyond loopback it turns TLS on
  ([security](../auth/README.md#tls-and-the-network)); a browser with no
  key gets the pairing page (`ax pair board --plain` says the code), or
  `ax open board --print` gives the link with the key once.
- Its first paint on the server too (aio's SSR, before the wasm runs):
  `Http::default().painted(app::App)` given to `Source::for_app_with`
  ([web](../clients/web.md#a-served-apps-page)).

## Service

<!-- ask: run the app as a server with no window -->

```rust,ignore
// ax create's template (app/src/main.rs, --template service), compiled by ax's own tests:
let cfg = aio::config!();
let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else {
    return Ok(std::process::ExitCode::SUCCESS);
};
let _board = aio::Source::<app::Board>::for_server(&cfg, &dirs)?;
aio_shell::serve(&dirs)?;
Ok(aio::lifecycle::exit_code())
```

- `[app] mode = "server"` and `[server] listen`: the cells are served to
  clients (windows, pages, other apps) until the service is asked to stop;
  it saves first ([sync](../state/sync.md)). `--port`, `--host` and
  `--expose` change where it listens at launch; served beyond loopback it
  turns TLS on ([security](../auth/README.md#tls-and-the-network)).
- Build it as `cli` (the default for a server): a `.tar.gz` whose
  `install.sh` puts it on `PATH` (a `.zip` on Windows), and beside it two
  supervisor files, each with the line that installs it: one runs it as
  the user who installs it, the other as a system service, started at
  boot with no one logged in, as an account of its own.

| OS | As the user | As a system service |
|---|---|---|
| Linux | `<bundle>.service`, a systemd user unit: copy into `~/.config/systemd/user/`, `systemctl --user enable --now <id>`; `loginctl enable-linger` runs it without a login | `<bundle>.system.service`, a systemd system unit: the binary in `/usr/local/bin/<id>`, the unit in `/etc/systemd/system/`, `sudo systemctl enable --now <id>` |
| macOS | `<bundle>.plist`, a launchd agent: copy into `~/Library/LaunchAgents/`, `launchctl bootstrap gui/<uid> …` | `<bundle>.system.plist`, a launchd daemon: the binary in `/usr/local/bin/<id>`, the plist in `/Library/LaunchDaemons/`, `sudo launchctl bootstrap system …` |
| Windows | `<bundle>.ps1`, a Task Scheduler logon task: `powershell -ExecutionPolicy Bypass -File .\<bundle>.ps1 -Install` (as an administrator) | `<bundle>.system.ps1`, a Windows service: `Expand-Archive <bundle>.zip .`, then `powershell -ExecutionPolicy Bypass -File .\<bundle>.system.ps1 -Install` (as an administrator) |

- Each starts the installed binary again 5 s after it exits, but not
  after a stop: the supervisor sets `AIO_SUPERVISED=1` and
  `AIO_STOP_STAYS_DOWN=1`, so `ax stop` (or SIGTERM) exits 143 and stays
  down, and an update exits 0 for the supervisor to start the new version.
  Nothing of the build machine is written in them.
- `ax start`, `ax stop`, `ax status`, `ax health`, `ax logs` drive it like
  any app; `ax surface <app> --headless` shows its views without a window.
- A system service updates with its package: install the new version
  the same way (on Windows, `-Install` again), never by itself (its
  binary is the system's, not the app's to swap).

### As a system service

- **Linux** (aio's `build-service`): as a user of its own that systemd
  makes (`DynamicUser`), its data in `/var/lib/<id>` (`StateDirectory`),
  `Restart=always` but after a stop's 143.
- **macOS**: launchd has no users of its own making, so the daemon runs
  as `_<id>`, a hidden role account made once, before its install line
  (a free UID between 450 and 499: `dscl . -list /Users UniqueID` lists
  the taken ones):

  ```sh
  sudo sysadminctl -addUser _<id> -roleAccount -UID <uid> -home /usr/local/var/<id> -shell /usr/bin/false
  ```

  Its data is in `/usr/local/var/<id>` (`0700`, its own). launchd can't
  tell exit codes apart, so the daemon runs the app in the agent's loop:
  again 5 s after any exit but 143. `sudo launchctl bootout
  system/app.aio.<id>` stops it until the next boot.
- **Windows**: `-Install` copies `<id>.exe` (beside the script, or `-Exe
  <path>`) into `%ProgramFiles%\<id>` and registers it with the service
  control manager: started at boot (`Automatic`), as `NT SERVICE\<id>`, a
  virtual account Windows makes for it (no password; its data in its own
  profile, `C:\Windows\ServiceProfiles\<id>`, which only it, SYSTEM and
  administrators open), started again 5 s after a crash (failure
  actions). The app speaks the service protocol itself, with no code of
  its own (`aio_shell::start` and `serve`, as in the template): it reports
  running once it serves; `Stop-Service <id>` (or the machine's shutdown)
  is aio's graceful stop, after which it stays down; a restart it asks
  for (an update's) ends as a failure, which the failure actions start
  again. `-Uninstall` removes the service and its program (its data
  stays). Served beyond loopback, it needs an inbound rule in Windows
  Firewall, as any service: `New-NetFirewallRule -DisplayName <id>
  -Direction Inbound -Program "$env:ProgramFiles\<id>\<id>.exe" -Action
  Allow`.
- Another account, a container: the operator's to write; the binary
  needs nothing but its flags and `AIORT_DATA`.

## CLI

`ax create <name> --template cli` makes a tool whose launcher runs one
command on the tool's saved cell and exits with its code; `aio::cli`
parses arguments and prints answers ([cli apps](../clients/cli-apps.md)).
Build it as `cli`: a `.tar.gz` with `install.sh` (onto `PATH`, no menu
entry), a `.zip` on Windows.

## Thin clients

`[app] mode = "client"` is a window with no cells of its own: it opens a
synced copy of a server's cells (`[client] server = "host:port"`, a server
paired with `ax pair` or picked on its connect page: reached with no
`[capabilities] network` entry), queues
calls while offline and catches up on reconnect
([sync](../state/sync.md#offline-and-reconnects)). It builds and ships
like any desktop or Android app. A client of a server in another place
keeps the server's address built in; a person can pair it with another.

## iOS

None of the app's Rust runs on an iPhone: aio-rs doesn't build it for
iOS yet (Rust itself compiles for iOS). The app's server runs elsewhere
(`client-server` or `server`, serving a page: [a served app's
page](../clients/web.md#a-served-apps-page)), and the phone shows its
page. Two ways:

| Way | Needs | Make it |
|---|---|---|
| The server's page on the Home Screen | Safari | nothing: open the server's address, pair, Share → Add to Home Screen |
| A native app: a WKWebView on the server | Xcode on a Mac, an Apple ID to put it on a phone | `ax build <app> --ios` |
| A standalone app: the app's web build bundled, no server | Xcode on a Mac, an Apple ID to put it on a phone | `ax build <app> --ios --standalone` (a `standalone` app) |

**The pairing page.** A browser that opens the server with no key gets
its pairing page (still a 401): the app's name, a field for a 6-digit
code (`ax pair <app> --plain` on the server's machine shows one for 3
minutes; the server needs `[server] pairing = true`) and nothing else. The code fetches the app's key, and a link
with it sets the key's HttpOnly cookie: the app opens, and opens again
by that cookie. The page is an installable web app: a manifest that opens
the app's root, an icon, and an offline shell that says the server can't
be reached instead of a blank error (installed only where the app's own
web build has no service worker). iOS keeps a Home Screen app's cookies
apart from Safari's: it pairs once more there. A server with TLS shows
its own certificate: trust its root on the phone first (`ax trust`).

**The Xcode project.** `ax build <app> --ios` (kind `ios`) writes
`dist/<id>-ios/` on any machine: `App.xcodeproj`, the Swift sources, the
`Info.plist`, a 1024 px opaque icon (`assets/icon.png`, else the
monogram) and a bundled page. The page asks for the server (`[client]
server` built in, then the last five used) and opens it; the server's
pairing page pairs the device. A server that can't be reached brings
the page back, saying so.

**Standalone.** `ax build <app> --ios --standalone` builds the app's web
build (as `--web` does), bundles it in `App/www/`, and writes a view
controller that serves it to WKWebView from a local loopback HTTP server
in the app: the app's cells run on the phone with no server elsewhere.
It needs `[app] mode = "standalone"` (the window templates are); a
client-server app keeps the thin client instead.

- Bundle id: `[build.macos] bundle_id`, else `aio.rt.<id>`; version: the
  app's numbers (`1.2.3`), its build number Android's version code.
- iOS 15.4 or newer; App Transport Security lets any address load
  unless the built-in server is `https://`.
- Building, signing and putting it on a phone need Xcode (an Apple ID
  for a device, a developer account for the App Store): open
  `App.xcodeproj`, pick your team, run or Archive. On a Mac with Xcode,
  `ax build --ios` also makes an unsigned simulator build.
- Tested: the Swift is type-checked against UIKit and WebKit on a Mac
  with only the Command Line Tools (Mac Catalyst's frameworks); the
  bundled page and the pairing page are driven in WebKit. No Xcode build
  runs in aio-rs's tests.

## How the targets differ

| Concern | Desktop | Android | Web (page cells) | Web (synced) | Service | CLI |
|---|---|---|---|---|---|---|
| where cells run | the app's process | the app's process | the page | the server (copy in the page) | the process | the process, one command |
| the store | SQLite with its log | SQLite with its log | `localStorage` | the server's | SQLite with its log | SQLite with its log |
| durability | `[data] durability` | always full | the browser's | the server's | `[data] durability` | `[data] durability` |
| history, time travel, `ax events` | yes | yes | no | on the server | yes | yes |
| files, blobs, SQL tables | yes | yes | no | through server functions | yes | yes |
| serves clients | `client-server` | `client-server` | no | no | yes | no |
| one copy at a time | yes (a second launch hands over) | yes | per tab | per tab | yes | per command |
| updates | the app's updater ([release](release.md)) | a new APK, offered | a new `sw.js` | a new `sw.js` | the app's updater, installed at once, restarted by its supervisor | the app's updater |
| splash | yes | yes | yes | yes | no | no |

The same `aio.toml` is built into every target; what a target can't use
(a server's `[server]` in a page) is simply not reached.

## Common mistakes

- Native-only code in a view the web build compiles (files, SQL,
  `std::time::Instant`): put it behind `#[cfg(not(target_arch = "wasm32"))]`
  or in a server function ([dev](dev.md#which-code-goes-where)).
  `aio::ui::clock::Instant` is a clock for both (`ax build --web` names
  each read of std's).
- Threads in the web build: a page has none. `rayon` runs its work in turn
  there by itself; long work goes to `aio::effect::off_thread`.
- `catch_unwind` in the web build: wasm aborts, so a panic ends the page.
  Work that may panic goes to `aio::effect::off_thread`: there it ends its
  worker alone, and the caller gets a refusal.
- A changed `[build.android] application_id`, `[build.macos] bundle_id`,
  `[app] id` or a lost Android key: the OS treats it as another app and
  won't update the installed one.
- A service built as `desktop`: it gets a window bundle and no
  supervisor; build it as `cli`.
- A `.dmg` built on Linux: it needs a Mac (`[build.macos] host`); the
  `.zip` doesn't.
- Sizing with `cargo build --release`: use `ax build --sizes`.
- Serving the web build over plain http off localhost: the browser
  refuses its service worker (the page says so); use HTTPS.

## Limits

- An iPhone app is a thin client: aio-rs doesn't build the app's Rust
  for iOS yet. Its Xcode project is written anywhere; building and
  signing it needs Xcode.
- The pairing page takes 6-digit codes; an 8-digit (PAKE) code pairs
  aio-rs's own clients only.
- Away from a Mac, a macOS app links only libSystem, CoreFoundation's
  time zone calls and libiconv (what aio-rs uses); one whose libraries
  need more is built on a Mac.
- macOS and Windows bundles are OS-signed and notarized when `[build.macos]`/`[build.windows]` names the identity/profile/certificate; unset, they are unsigned.
- No Flatpak, Snap, RPM, MSI or Microsoft Store package.
- A server's page as the app's wasm build is a folder shipped beside
  its binary (`Http::shell`); built into the one binary, the page is
  drawn by the server per tab (`aio_shell::web::tabs`,
  [above](#a-server-with-its-own-page-aios-server-app)).
- A target overrides `[app]`'s title and ui only; anything else is a
  second binary with its own `aio.toml` (`bin`).

## API

`cargo doc -p aio-rs-shell --no-deps --open`: `start`, `run`, `serve`,
`Window`, `android_app!`, `android::App`, `web::tabs`;
`cargo doc -p aio-rs --no-deps --all-features --open`: `aio::web`,
`aio::Source`, `aio::http::Http::painted`, `aio::config::Build`, `aio::config::AndroidBuild`,
`aio::config::MacBuild`, `aio::config::Splash`.
