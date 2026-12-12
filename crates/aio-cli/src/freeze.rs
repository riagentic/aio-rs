//! The freeze guard (aio's `freeze-guard.ts`): `ax build`'s heavy steps
//! (cargo, gradle) keep the desktop responsive. A desktop freezes on memory
//! pressure, not CPU, so a step does not start on a machine already out of
//! headroom; and it never takes every core, one stays for the desktop.
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};

/// A machine's memory, in bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}

/// Below this share of RAM available, a heavy step declines.
const FLOOR_PCT: f64 = 5.0;
/// Swap this full is thrashing…
const SWAP_FULL_PCT: f64 = 80.0;
/// …but only counts while RAM is short too: full swap beside free RAM is
/// pages left from an old peak, not pressure.
const SWAP_COUNTS_BELOW_PCT: f64 = 20.0;

/// Why a heavy step should not start now, if it should not.
pub fn headroom(m: &Memory) -> Option<String> {
    let avail = 100.0 * m.available as f64 / m.total.max(1) as f64;
    if avail < FLOOR_PCT {
        return Some(format!("only {avail:.1}% RAM available"));
    }
    let swap = 100.0 * m.swap_used as f64 / m.swap_total.max(1) as f64;
    (m.swap_total > 0 && avail < SWAP_COUNTS_BELOW_PCT && swap > SWAP_FULL_PCT)
        .then(|| format!("swap {}% full with only {}% RAM available", swap.round(), avail.round()))
}

/// Linux `/proc/meminfo`, read; None when it says nothing (no total).
pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let kb = |key: &str| {
        text.lines()
            .find_map(|l| {
                l.strip_prefix(key)?.strip_prefix(':')?.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok()
            })
            .unwrap_or(0)
            * 1024
    };
    let m = Memory {
        total: kb("MemTotal"),
        available: kb("MemAvailable"),
        swap_used: kb("SwapTotal").saturating_sub(kb("SwapFree")),
        swap_total: kb("SwapTotal"),
    };
    (m.total > 0).then_some(m)
}

/// Jobs for a machine with `cores`: most, never all.
pub fn jobs(cores: usize) -> usize {
    cores.saturating_sub(1).max(1)
}

/// [`jobs`] on this machine.
pub fn max_jobs() -> usize {
    jobs(std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// Refuses `step` on a machine out of headroom (where there is no
/// `/proc/meminfo`, nothing to say: it never blocks).
pub fn ensure(step: &str) -> Result<(), String> {
    let Some(m) = std::fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(parse_meminfo) else {
        return Ok(());
    };
    match headroom(&m) {
        Some(why) => Err(format!(
            "{step}: declined, {why}. aio does not start a memory-heavy step on a machine out of headroom: \
             free memory (or wait for the swap to drain) and build again"
        )),
        None => Ok(()),
    }
}

/// `cargo <args>` as a heavy step: refused without headroom, at most
/// [`jobs`] jobs; its release built as [`set`] asked ([`profile`]).
pub fn cargo(step: &str, args: &[&str]) -> Result<Command, String> {
    cargo_as(step, args, mode())
}

/// [`cargo`] with its release built as `m` says.
pub fn cargo_as(step: &str, args: &[&str], m: Mode) -> Result<Command, String> {
    ensure(step)?;
    let mut c = Command::new("cargo");
    c.args(args).arg("-j").arg(max_jobs().to_string()).envs(profile(m, fat_here()).iter().copied());
    Ok(c)
}

/// Does the workspace around the current folder ask fat LTO ([`fat_lto`])?
fn fat_here() -> bool {
    let root = crate::dev::workspace_root(&std::env::current_dir().unwrap_or_default());
    fat_lto(&std::fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default())
}

/// Is the release this process builds the profile as written: what ships?
/// A try of a fat profile (thin LTO, ~14% bigger) and a quick build aren't:
/// their size says nothing about the size budget.
pub fn as_written() -> bool {
    written(mode(), fat_here())
}

/// [`as_written`] for mode `m` on a profile that is `fat` LTO or not (pure).
pub fn written(m: Mode, fat: bool) -> bool {
    profile(m, fat).is_empty()
}

/// A web build's release mode for `m` (pure): its site is what ships, every
/// visitor's download, so `ax build --web` builds the profile as written
/// (thin LTO made the template's first visit 121.8 → 144.9 KB gzipped, to
/// rebuild its wasm 3.4 s after an edit, not 5.1 s); only `--quick` changes it.
pub fn web(m: Mode) -> Mode {
    match m {
        Mode::Try => Mode::Ship,
        m => m,
    }
}

/// How a release is built. The template's `[profile.release]` is fat LTO,
/// the smallest binary; measured on it (a one-line edit, then its binary):
/// fat 30 s, 5.11 MB; thin 13 s, 5.80 MB; none in 16 units 1.7 s, 6.94 MB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// `ax build`: thin LTO, 2.3x faster to rebuild, 14% bigger.
    Try = 0,
    /// `ax release`, `ax build --ship` and `--sizes`: the profile as written.
    Ship = 1,
    /// `ax build --quick`: no LTO, 16 codegen units. Never shipped.
    Quick = 2,
}

impl Mode {
    /// As `dist/<id>.manifest.json`'s `release` says it.
    pub fn word(self) -> &'static str {
        match self {
            Mode::Try => "try",
            Mode::Ship => "ship",
            Mode::Quick => "quick",
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(Mode::Try as u8);

/// Every cargo this process runs builds its release as `m` does.
pub fn set(m: Mode) {
    MODE.store(m as u8, Ordering::Relaxed);
}

/// What [`set`] asked ([`Mode::Try`] until then).
pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Ship,
        2 => Mode::Quick,
        _ => Mode::Try,
    }
}

/// Whether a workspace manifest's `[profile.release]` asks fat LTO
/// (`lto = true` or `"fat"`) (pure): what [`Mode::Try`] makes thin.
pub fn fat_lto(manifest: &str) -> bool {
    let t = toml::from_str::<toml::Table>(manifest).unwrap_or_default();
    let lto = t.get("profile").and_then(|p| p.get("release")).and_then(|r| r.get("lto"));
    matches!(lto, Some(toml::Value::Boolean(true))) || lto.and_then(|l| l.as_str()) == Some("fat")
}

/// After an `ax build` that took `took` (pure): past [`SLOW`] (aio's
/// release build after an edit) and not quick, `--quick` named, the way
/// to try a release in seconds.
pub fn quick_hint(took: std::time::Duration, quick: bool) -> Option<String> {
    (!quick && took >= SLOW).then(|| {
        format!(
            "ax build: {} s, most of it link-time optimization; to try a release, `ax build --quick` rebuilds one \
             in ~2 s after an edit (bigger, never to ship)",
            took.as_secs()
        )
    })
}

/// A release build this long names `--quick` ([`quick_hint`]).
const SLOW: std::time::Duration = std::time::Duration::from_secs(15);

/// The release profile's overrides for `m`, on a workspace whose profile
/// is `fat` LTO or not (pure): thin only replaces fat (a profile without
/// LTO is faster already). Cargo keeps each build apart, so going back and
/// forth rebuilds nothing.
pub fn profile(m: Mode, fat: bool) -> &'static [(&'static str, &'static str)] {
    match m {
        Mode::Quick => &[("CARGO_PROFILE_RELEASE_LTO", "false"), ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16")],
        Mode::Try if fat => &[("CARGO_PROFILE_RELEASE_LTO", "thin")],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ax_build_is_thin_ax_release_as_written_and_quick_without_lto() {
        assert_eq!(profile(Mode::Ship, true), []);
        assert_eq!(profile(Mode::Try, true), [("CARGO_PROFILE_RELEASE_LTO", "thin")]);
        // A web build's site ships as built: fat as written, unless quick.
        assert_eq!(profile(web(Mode::Try), true), []);
        assert_eq!(web(Mode::Ship), Mode::Ship);
        assert_eq!(web(Mode::Quick), Mode::Quick);
        assert_eq!(profile(Mode::Try, false), [], "a profile without fat LTO is left as it is");
        // The size budget is what ships: only a build of the profile as written is held to it.
        assert!(written(Mode::Ship, true) && written(Mode::Ship, false) && written(Mode::Try, false));
        assert!(!written(Mode::Try, true), "thin LTO of a fat profile: bigger than what ships");
        assert!(!written(Mode::Quick, true) && !written(Mode::Quick, false));
        let quick = [("CARGO_PROFILE_RELEASE_LTO", "false"), ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16")];
        assert_eq!(profile(Mode::Quick, true), quick);
        assert_eq!(profile(Mode::Quick, false), quick);
        assert!(fat_lto("[profile.release]\nlto = true\nopt-level = \"z\"\n"));
        assert!(fat_lto("[profile.release]\nlto = \"fat\"\n"));
        for no in
            ["[profile.release]\nlto = \"thin\"\n", "[profile.release]\nlto = false\n", "[package]\n", "not toml ["]
        {
            assert!(!fat_lto(no), "{no}");
        }
    }

    #[test]
    fn a_slow_release_build_names_quick_and_a_quick_one_does_not() {
        let s = std::time::Duration::from_secs;
        assert!(
            quick_hint(s(31), false).unwrap().starts_with("ax build: 31 s")
                && quick_hint(s(31), false).unwrap().contains("--quick")
        );
        assert_eq!(quick_hint(s(31), true), None);
        assert_eq!(quick_hint(s(3), false), None, "a fast one: nothing to say");
    }

    const GB: u64 = 1 << 30;

    fn mem(available: f64, swap_used: f64, swap_total: u64) -> Memory {
        Memory {
            total: 32 * GB,
            available: (available * GB as f64).round() as u64,
            swap_used: (swap_used * GB as f64).round() as u64,
            swap_total: swap_total * GB,
        }
    }

    #[test]
    fn a_healthy_machine_is_never_slowed() {
        assert_eq!(headroom(&mem(20.0, 0.0, 8)), None);
        assert_eq!(headroom(&mem(3.2, 0.0, 8)), None, "10% is above the 5% floor");
    }

    #[test]
    fn it_declines_when_ram_is_nearly_spent_or_swap_full_and_ram_short() {
        assert!(headroom(&mem(1.0, 0.0, 8)).unwrap().contains("RAM available"));
        assert_eq!(headroom(&mem(4.0, 7.0, 8)).as_deref(), Some("swap 88% full with only 13% RAM available"));
    }

    #[test]
    fn full_swap_beside_free_ram_is_not_pressure_and_no_swap_is_ram_alone() {
        assert_eq!(headroom(&mem(11.0, 7.9, 8)), None);
        assert_eq!(headroom(&mem(6.4, 7.9, 8)), None, "a fifth of RAM is plenty");
        assert!(headroom(&mem(6.3, 7.9, 8)).is_some());
        assert_eq!(headroom(&mem(20.0, 0.0, 0)), None);
        assert!(headroom(&mem(0.5, 0.0, 0)).is_some());
    }

    #[test]
    fn meminfo_is_read_and_jobs_leave_a_core() {
        let text = "MemTotal:       32000000 kB\nMemFree:  100 kB\nMemAvailable:   1000000 kB\nSwapTotal:  8000000 kB\nSwapFree:  2000000 kB\n";
        let m = parse_meminfo(text).unwrap();
        assert_eq!(
            (m.total, m.available, m.swap_used, m.swap_total),
            (32_000_000 * 1024, 1_000_000 * 1024, 6_000_000 * 1024, 8_000_000 * 1024)
        );
        assert_eq!(parse_meminfo("nothing here"), None);
        assert_eq!((jobs(1), jobs(2), jobs(16)), (1, 1, 15));
    }
}
