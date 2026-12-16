# Working on aio-rs

This repo is the aio-rs framework (crates and `ax`). `docs/agents.md` and
`ax agent` are the brief for building **apps** with aio-rs; this file is for
work on the framework itself.

Read before editing: `CONTRIBUTING.md` (gates and release),
`docs/build/dev.md` (dev loop), `docs/testing/README.md` (tests, including
[Test harness safety](docs/testing/README.md#test-harness-safety)) and
`docs/testing/proving.md` (mutation ledger).

## Rules

1. **Work narrow; leave the tree green.** One logical change per commit;
   run `./ci.sh` before pushing (see `CONTRIBUTING.md` for the loop).
2. **Shared/global state is allow-listed.** Never clear or rewrite env vars,
   cwd, signals or process-wide flags by broad wildcard or prefix. Remove
   only explicit known names. The pre-`main` test scrub in
   `crates/*/tests/common/mod.rs` removes **only** ambient `AIORT_*` (keeping
   the watched-child flag `AIORT_WATCH_FD`); test child-protocol flags
   (`AIO_GTK_CHILD`, `AIO_TEST_*`, `AIO_LEAKS_CHILD`, …) must never be
   scrubbed. Keep all copies of `tests/common/mod.rs`
   identical; `scripts/test-hygiene` checks this.
3. **Self-re-exec tests are bounded.** A test that re-execs `current_exe()`
   must pass child mode explicitly, bound recursion depth and time, kill its
   process group on failure, and fail closed if the child guard is missing —
   never fall back into the parent branch and spawn again.
4. **Test global mutators.** Any `.init_array`/constructor, `env_clear`, or
   prefix-based `remove_var` gets a pure predicate and a unit test of what is
   removed and what is kept.
5. **Run tests with a bound.** While iterating use targeted tests; for long
   runs use `timeout --kill-after=10 180 <cmd>` and, where user scopes exist,
   `systemd-run --user --scope -p TasksMax=1024 -p MemoryMax=32G -- <cmd>`.
   `./ci.sh test` runs the GTK self-reexec tests first under `timeout`.
6. **Prove invariants that matter.** When a regression would cost data,
   security or a release, add a case to `scripts/mutants.toml` if practical;
   never weaken a gate to get green.
7. **Clean up only what you made; never kill by process-name match.** Target
   pids/trees (`ax stop` for apps); tests own and reap their children.
8. **Keep rules and checks in sync.** Mechanical rules live in `ci.sh` /
   `scripts/`; if a guard blocks a legitimate change, change the check in the
   same PR with a reason — don't bypass it silently.
