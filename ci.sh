#!/bin/sh
# What CI checks. Run it before pushing.
set -eu
cd "$(dirname "$0")"
# Headless, whoever runs it (a person's desktop, an agent, CI): no step may
# reach a screen or the session bus (no notification, portal or dialog).
# A step that needs a display starts its own Xvfb (aio-rs-cli's display tests,
# `ax build --smoke`); the UI tests draw in Electron's headless ozone.
unset DISPLAY WAYLAND_DISPLAY
export DBUS_SESSION_BUS_ADDRESS=disabled:
# Its three parts, each alone with `./ci.sh lint|test|dx` (GitHub CI runs
# them side by side); no part: all three, in that order.
part="${1:-all}"
case "$part" in
  all | lint | test | dx) ;;
  *) echo "ci: no part $part (lint, test or dx)" >&2; exit 2 ;;
esac
on() { [ "$part" = all ] || [ "$part" = "$1" ]; }
web_skip=""
# Android's NDK, when it is here.
ndk=$(ls -d "${ANDROID_HOME:-$HOME/Android/Sdk}"/ndk/* 2>/dev/null | sort -V | tail -1)
if on lint; then
cargo fmt --all --check
# cargo fmt skips modules declared inside a macro (aio's `native! {}`): every
# tracked Rust file, checked directly; generated fixtures are compared byte for byte.
git ls-files '*.rs' | grep -v -e '_fixture' -e '/fixtures/' | xargs rustfmt --edition 2024 --check
# The MSRV the crates declare is the toolchain CI builds with (rust-toolchain.toml).
msrv=$(sed -n 's/^channel = "\([0-9]*\.[0-9]*\).*/\1/p' rust-toolchain.toml)
grep -q "^rust-version = \"$msrv\"" Cargo.toml || { echo "ci: Cargo.toml's rust-version is not rust-toolchain.toml's $msrv" >&2; exit 1; }
# Every crate listed with its reason, no unlisted duplicate, no set above its ceiling (deps.toml).
scripts/deps-check
# Test-harness hygiene: shared env scrub is allow-listed (AIORT_* only) and
# its copies are identical; test-child protocol flags (AIO_*) are never scrubbed.
scripts/test-hygiene
# The release table embedded in ax matches every release tag's manifests.
scripts/release-table --check
scripts/slim-metrics --check
# The published crates' public API as checked in (scripts/api, TS21): a change
# shows in review, and none names aio-rs 0.1's renderer.
scripts/public-api --check
scripts/dx-metrics --self-test
scripts/crates-publish --self-test
# A packaged app ships no other renderer: each of air-ship's checks red on a planted one.
scripts/air-ship --self-test
# The guide (docs/): links resolve, each page with Rust is a doctest (run by
# the workspace tests below), the verb list is whole, the wording public.
scripts/docs-check
# Each published crate carries the licence text (an app's credits and a
# crate's package take it from the crate's folder): the root's, unchanged.
for f in crates/*/Cargo.toml; do
  d=$(dirname "$f")
  grep -q '^publish = false' "$f" && continue
  cmp -s LICENSE "$d/LICENSE" || { echo "ci: $d/LICENSE is not the root LICENSE (cp LICENSE $d/)" >&2; exit 1; }
done
# Each crate builds from its package alone, as crates.io would serve it: no
# file outside its folder, no dependency a registry can't give. Nothing is uploaded.
# Ours are built afresh, in a folder of their own: cargo takes a packaged crate
# for one that never changes, so between releases it would check each against
# what an earlier run unpacked (in cargo's home) and built.
pub=target/publish
old=$(grep -rhoE --include='*.d' -m1 'registry/src/-[0-9a-f]{16}' "$pub" 2>/dev/null | sort -u || true)
for d in $old; do rm -rf "${CARGO_HOME:-$HOME/.cargo}/$d"; done
rm -rf "$pub"/package "$pub"/debug/build/aio-rs* "$pub"/debug/.fingerprint/aio-rs* "$pub"/debug/deps/*aio_*
CARGO_PROFILE_DEV_DEBUG=0 cargo publish --workspace --exclude air-bench --dry-run --allow-dirty --locked --target-dir "$pub"
# The mutation ledger holds together: each break's line found once, its test there
# (scripts/mutants runs the breaks; GitHub CI runs the fast ones).
scripts/mutants --check
# The proof matrix holds together (scripts/proof without --check says
# which rows are BEHIND their target's files).
scripts/proof --check
# air is aio-rs's one renderer since 0.2.0: no crate of the workspace's
# graph (every target, feature and kind) is Dioxus's, and no file names it
# but the record (CHANGELOG, the migration guide, the design notes), the
# tools that refuse or find it (ax lint, air-ship, public-api, dx-metrics' planted
# dependency, the 0.1 migration script), license attributions and the
# comparisons with other frameworks.
if cargo tree --locked --workspace --all-features --target all -e all --prefix none | grep -i dioxus; then
  echo "ci: the crates above are Dioxus's" >&2
  exit 1
fi
if git grep -n -I -i dioxus -- . ':!CHANGELOG.md' ':!docs/migration' ':!docs/design' ':!docs/comparison.md' \
  ':!crates/aio-cli/src/lint' ':!scripts/air-ship' ':!scripts/dx-metrics' ':!scripts/aio-ui-migrate' ':!scripts/public-api' ':!ci.sh' \
  | grep -v -e 'Ported from' -e '[Cc]ompar'; then
  echo "ci: the lines above name Dioxus: aio::ui is air's (the migration guide has the names)" >&2
  exit 1
fi
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
# The API docs agents read (`cargo doc -p aio-rs`): every link resolves.
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --all-features --no-deps --locked
# And each published crate alone, default features, as docs.rs builds it.
scripts/docs-each
# Each feature alone stays clean (none: the core a standalone app builds).
if cargo hack --version >/dev/null 2>&1; then
  cargo hack clippy -p aio-rs --lib --each-feature --locked -- -D warnings
else
  for f in "" outbound peer server tls oidc br net kit air draw imbl updates web dev testing video compat secrets usb; do
    cargo clippy -p aio-rs --lib --no-default-features --features "$f" --locked -- -D warnings
  done
fi
# The shell: each feature alone and with `dev`.
for f in "" web dev web,dev updates; do
  cargo clippy -p aio-rs-shell --lib --no-default-features --features "$f" --locked -- -D warnings
done
# Working with aio over the network: aio pages and tools on `/ws`, `AioLink`.
cargo clippy -p aio-rs --lib --no-default-features --features compat,net --locked -- -D warnings
# air's code-size rule: LLVM IR lines per view of the bench's 50 views.
air_ir=$(mktemp -d)
scripts/air-ir "$air_ir"
rm -rf "$air_ir"
# The browser build (`ax build --web`): aio's core in the page, no SQLite, no ring.
cargo clippy -p aio-rs --lib --no-default-features --features web --locked --target wasm32-unknown-unknown -- -D warnings
# With the kit: its views drawn by air's interpreter, its controls and the sign-in form in the page
# (and its drawing: `draw`).
cargo clippy -p aio-rs --lib --no-default-features --features web,kit --locked --target wasm32-unknown-unknown -- -D warnings
# The views alone, with no page of the app's own (a wasm UI library).
cargo clippy -p aio-rs --lib --no-default-features --features kit --locked --target wasm32-unknown-unknown -- -D warnings
cargo clippy -p aio-rs --lib --no-default-features --features web,draw --locked --target wasm32-unknown-unknown -- -D warnings
# USB in the page: the same API, each call `Unsupported` (aio::hw).
cargo clippy -p aio-rs --lib --no-default-features --features web,usb --locked --target wasm32-unknown-unknown -- -D warnings
# Windows: the same lint (its tests: below, and GitHub CI's Windows job).
cargo clippy --workspace --all-targets --all-features --locked --target x86_64-pc-windows-gnu -- -D warnings
# Android: the host and runtime lint clean for phones (with the NDK).
if [ -n "$ndk" ]; then
  bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
  CC_aarch64_linux_android="$bin/aarch64-linux-android29-clang" AR_aarch64_linux_android="$bin/llvm-ar" \
    cargo clippy -p aio-rs -p aio-rs-shell --locked --target aarch64-linux-android -- -D warnings
  # With USB: aio::hw over the host the shell hands in.
  CC_aarch64_linux_android="$bin/aarch64-linux-android29-clang" AR_aarch64_linux_android="$bin/llvm-ar" \
    cargo clippy -p aio-rs -p aio-rs-shell --features aio-rs/usb --locked --target aarch64-linux-android -- -D warnings
fi
fi
if on test; then
# Self-reexec GTK tests first and bounded: a broken child guard/scrub fails in
# seconds instead of running away through the rest of the suite (2026-12-16).
if command -v timeout >/dev/null 2>&1; then
  timeout --kill-after=10 120 cargo test -p aio-rs-shell --lib --all-features --locked gtk_draws
else
  cargo test -p aio-rs-shell --lib --all-features --locked gtk_draws
fi
# Without `compat` a socket that doesn't say wire 2 is refused (the rest runs with every feature, below).
cargo test -p aio-rs --no-default-features --features net --test sync --test http --test compat_data --locked
# A command line's typed peer copy with no server stack built (feature `peer` alone).
cargo test -p aio-rs --no-default-features --features peer --test peer_light --locked
# air's gates (no leaks, misuse failing, planted faults failing a test) in a
# release build too.
cargo test -p aio-rs-air --release --all-features --locked
# The runtime's benchmark gate (aio's D12): a start, a store's open, a call,
# a saved call, each under twice what it measured, in the release build
# (the debug build's ceilings: in the workspace's run below).
cargo test -p aio-rs --release --test rt_gate --locked
# The web build's browser test binds with the lock's wasm-bindgen, on PATH or
# aio's own (`ax setup` fetches it); without it the test skips, said here and
# last. With AIO_CI_WEB set (GitHub CI) a browser test that would skip fails.
wb=$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;q}' Cargo.lock)
wb_own="${XDG_DATA_HOME:-$HOME/.local/share}/aio-rt/tools/wasm-bindgen-$wb/wasm-bindgen"
if [ ! -x "$wb_own" ] && [ "$(wasm-bindgen --version 2>/dev/null)" != "wasm-bindgen $wb" ]; then
  web_skip="ci: the web build's browser test SKIPPED: no wasm-bindgen $wb (ax setup fetches it into $wb_own)"
  echo "$web_skip" >&2
fi
# The JS client's dev packages (React, Solid, esbuild, TypeScript) for its
# tests (aio-rs-shell's js_client); without npm they are skipped, said here
# and last (with AIO_CI_WEB set they fail).
js_skip=""
if command -v npm >/dev/null 2>&1; then
  npm ci --prefix crates/aio/client --no-audit --no-fund
else
  js_skip="ci: the JS client's tests SKIPPED: no npm (npm ci in crates/aio/client)"
  echo "$js_skip" >&2
fi
# aio's own code against aio-rs (compat_wire's sync client, compat_peer's
# app, compat_serve's caller, prune_aio's store): aio's src at the commit scripts/aio-src pins,
# fetched once, or AIO_DENO_SRC's. Without deno or the copy they are
# skipped, said here and last (with AIO_CI_WEB set they fail).
aio_skip=""
if [ -z "${AIO_DENO_SRC:-}" ] && command -v deno >/dev/null 2>&1 && aio_src=$(scripts/aio-src); then
  export AIO_DENO_SRC="$aio_src"
fi
if [ -z "${AIO_DENO_SRC:-}" ]; then
  aio_skip="ci: the tests against aio's own code SKIPPED: no deno, or scripts/aio-src could not fetch aio (or set AIO_DENO_SRC)"
  echo "$aio_skip" >&2
fi
cargo test --workspace --all-features --locked
# ax dev's builds run the app as release does: the template's tests and a
# fixture (logic at its edges, overflow, the window through TestUi) say the
# same under ax dev's build, ax test and --release; shown failing first on
# a plain debug build, which doesn't.
scripts/parity --self-test
# aio::secrets against a real Secret Service: a throwaway GNOME Keyring on a
# private session bus, its files in a temp dir (never the person's keyring).
# Without one here it is skipped, said here and last (with AIO_CI_WEB set:
# GitHub CI, which installs it, it fails).
if command -v gnome-keyring-daemon >/dev/null 2>&1 && command -v dbus-run-session >/dev/null 2>&1; then
  cargo test -p aio-rs-secrets --all-features --lib --locked --no-run
  kr=$(mktemp -d)
  mkdir -m 700 "$kr/run"
  ch="${CARGO_HOME:-$HOME/.cargo}"
  rh="${RUSTUP_HOME:-$HOME/.rustup}"
  # A build cache (mbx) keeps its own folder: in that home it would move
  # `target` there, and it goes below.
  mbx="${MBX_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/mbx}"
  if [ -d "$mbx" ]; then export MBX_CACHE_DIR="$mbx"; fi
  HOME="$kr" XDG_DATA_HOME="$kr/share" XDG_CONFIG_HOME="$kr/config" XDG_RUNTIME_DIR="$kr/run" CARGO_HOME="$ch" \
    RUSTUP_HOME="$rh" AIO_CI_SECRETS=1 dbus-run-session -- sh -c \
    'printf ci | gnome-keyring-daemon --unlock --components=secrets >/dev/null && cargo test -p aio-rs-secrets --all-features --lib --locked'
  rm -rf "$kr"
else
  secrets_skip="ci: aio::secrets' Secret Service test SKIPPED: no gnome-keyring-daemon or dbus-run-session (apt install gnome-keyring dbus)"
  echo "$secrets_skip" >&2
  [ -z "${AIO_CI_WEB:-}" ] || exit 1
fi
# The tests on a real Windows when one is named
# (`AIO_CI_WINDOWS="user@host [ssh options]"`; Wine misruns threaded tests).
if [ -n "${AIO_CI_WINDOWS:-}" ]; then
  # shellcheck disable=SC2086
  ./ci-windows.sh $AIO_CI_WINDOWS
fi
fi
# The DX trend: a template app built, edited live under `ax dev` and
# smoke-run, its row added to scripts/dx-trend.csv (commit it); a number past
# its limit fails, naming both (scripts/dx-metrics --trend). Only this
# machine's rows count; where it has none (GitHub CI), AIO_DX_BASE names the
# commit whose sizes are measured here too, AIO_DX_ROWS a folder keeping rows.
# Its packages (release binary, .tar.gz, AppImage, web build) hold no other
# renderer (scripts/air-ship, shown failing on a planted dependency first).
apk_skip=""
if on dx; then
scripts/dx-metrics --check ${AIO_DX_BASE:+--base "$AIO_DX_BASE"} ${AIO_DX_ROWS:+--rows "$AIO_DX_ROWS"}
# Its APKs where ax builds them here (the NDK, Rust's three Android targets);
# GitHub CI's air-apk job runs this alone.
if [ -n "$ndk" ] && [ "$(rustup target list --installed | grep -c -x -e aarch64-linux-android -e armv7-linux-androideabi -e x86_64-linux-android)" = 3 ]; then
  scripts/dx-metrics --check --apk ${AIO_DX_BASE:+--base "$AIO_DX_BASE"} ${AIO_DX_ROWS:+--rows "$AIO_DX_ROWS"}
else
  apk_skip="ci: the template's APKs SKIPPED: no NDK or no Rust Android targets (rustup target add armv7-linux-androideabi x86_64-linux-android)"
  echo "$apk_skip" >&2
fi
fi
for skip in "$web_skip" "$apk_skip" "${js_skip:-}" "${secrets_skip:-}" "${aio_skip:-}"; do
  if [ -n "$skip" ]; then
    echo "$skip" >&2
  fi
done
