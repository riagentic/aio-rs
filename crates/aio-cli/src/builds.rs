//! ax's shared build folder (`dev::shared_target`: one per toolchain under
//! aio's cache home): its size per toolchain, target and profile, what of
//! it `ax prune` offers (a profile unused for N days; the least recently
//! used past the cap, [`CAP`] or `ax setup --build-cap`; incremental caches
//! unused [`CACHE_DAYS`]), what goes by itself once a day before a build
//! (past the cap, and those caches), and room on its disk before a build.
//! Nothing a cargo builds in right now (it holds cargo's lock) is removed.
use crate::places::{human, size};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Free on the build folder's disk under this: a build is warned.
pub const LOW: u64 = 5 << 30;
/// Under this: refused (cargo would die mid-build, "No space left on device").
pub const FULL: u64 = 1 << 30;
/// A profile used this recently stays under the cap (today's work).
const RECENT: Duration = Duration::from_secs(86_400);
/// The cap when `ax setup --build-cap` set none: a few apps' debug,
/// release, web and Android builds on one toolchain fit, so what goes is
/// an older toolchain's folder or a kind of build unused for days.
pub const CAP: u64 = 20 << 30;
/// An incremental cache unused this many days goes ([`caches`]).
pub const CACHE_DAYS: u64 = 14;
/// Under this share of its disk free, the store's size is said once a day.
const LOW_PCT: u64 = 10;

/// One profile's folder of builds (`<toolchain>/[<target>/]<profile>`).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub path: PathBuf,
    /// As under the store: `1.98.0/desktop-dev`, `1.98.0/wasm32-unknown-unknown/debug`.
    pub name: String,
    pub bytes: u64,
    pub used: SystemTime,
}

/// The store: every toolchain's build folder ax made (not the person's
/// own, `AIORT_TARGET_DIR`: ax prunes only what it owns).
pub fn store() -> PathBuf {
    aio::paths::cache_home().join("target")
}

fn dirs(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// When `d` was last built in: the newest mtime of it and what is in it.
fn used(d: &Path) -> SystemTime {
    let m = |p: &Path| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    let inside = std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| m(&e.path()));
    m(d).into_iter().chain(inside).max().unwrap_or(SystemTime::UNIX_EPOCH)
}

fn part(store: &Path, p: PathBuf) -> Part {
    let name = p.strip_prefix(store).unwrap_or(&p).to_string_lossy().replace('\\', "/");
    Part { bytes: size(&p), used: used(&p), name, path: p }
}

/// Every profile folder of `store`: a folder holding cargo's `.cargo-lock`,
/// in a toolchain's folder or in one of its targets'.
pub fn parts(store: &Path) -> Vec<Part> {
    dirs(store).iter().flat_map(|tc| parts_of(store, tc)).collect()
}

/// [`parts`] of one toolchain's folder `tc`.
fn parts_of(store: &Path, tc: &Path) -> Vec<Part> {
    let part = |p| part(store, p);
    let mut out = vec![];
    for d in dirs(tc) {
        match d.join(".cargo-lock").is_file() {
            true => out.push(part(d)),
            false => out.extend(dirs(&d).into_iter().filter(|p| p.join(".cargo-lock").is_file()).map(part)),
        }
    }
    out
}

/// The build folders of linked git worktrees that are gone: those whose
/// [`crate::dev::WORKTREE_FILE`] names a folder with no `.git` any more.
/// Agents make and remove worktrees all day, each folder a whole build
/// (tens of GB): the cap spares today's, so these never waited for it.
pub fn orphans(store: &Path) -> Vec<PathBuf> {
    let gone = |tc: &PathBuf| {
        std::fs::read_to_string(tc.join(crate::dev::WORKTREE_FILE))
            .is_ok_and(|w| !Path::new(w.trim()).join(".git").exists())
    };
    dirs(store).into_iter().filter(gone).collect()
}

/// `plan` with every part in one of `orphans` going, used today or not
/// (pure): no build runs in a worktree that is gone.
pub fn with_orphans(plan: Vec<(Part, Option<String>)>, orphans: &[PathBuf]) -> Vec<(Part, Option<String>)> {
    let why = "its worktree is gone".to_string();
    plan.into_iter()
        .map(|(p, w)| match orphans.iter().any(|o| p.path.starts_with(o)) {
            true => (p, w.or_else(|| Some(why.clone()))),
            false => (p, w),
        })
        .collect()
}

/// The folders of `orphans` with no build left in them (each part went
/// through [`apply`]: never one a cargo builds in) removed whole.
fn drop_orphans(store: &Path, orphans: &[PathBuf]) {
    for o in orphans.iter().filter(|o| parts_of(store, o).is_empty()) {
        _ = std::fs::remove_dir_all(o);
    }
}

/// Before each build: the build folders of worktrees that are gone removed,
/// and said.
fn sweep_orphans(store: &Path) {
    let gone = orphans(store);
    if gone.is_empty() {
        return;
    }
    let plan = with_orphans(gone.iter().flat_map(|o| parts_of(store, o)).map(|p| (p, None)).collect(), &gone);
    let (done, failed) = apply(&plan);
    let bytes: u64 = done.iter().map(|p| p.bytes).sum();
    drop_orphans(store, &gone);
    if !done.is_empty() {
        eprintln!("ax: build folders of {} removed worktree(s) removed ({})", gone.len(), human(bytes));
    }
    for f in failed {
        eprintln!("ax: not removed: {f}");
    }
}

/// The incremental caches of `profiles` (`incremental/<crate>-<hash>`).
/// rustc reads one only when its crate is built again, and starts another
/// for each new hash of the crate (another aio-rs, dependency, feature set),
/// never removing the old: in a profile used daily they pile up, most of a
/// busy store. One removed costs its crate one full compile, never a wrong build.
pub fn caches(store: &Path, profiles: &[Part]) -> Vec<Part> {
    profiles.iter().flat_map(|p| dirs(&p.path.join("incremental"))).map(|d| part(store, d)).collect()
}

/// What goes (pure): a part unused `days` or more, then, past `cap`, the
/// least recently used not used within a day. Each with why it goes or stays.
pub fn plan(parts: Vec<Part>, days: u64, cap: Option<u64>, now: SystemTime) -> Vec<(Part, Option<String>)> {
    let age = |p: &Part| now.duration_since(p.used).unwrap_or_default();
    let mut v: Vec<(Part, Option<String>)> = parts
        .into_iter()
        .map(|p| {
            let d = age(&p).as_secs() / 86_400;
            let why = (d >= days).then(|| format!("unused {d} days"));
            (p, why)
        })
        .collect();
    if let Some(cap) = cap {
        let mut kept: u64 = v.iter().filter(|(_, w)| w.is_none()).map(|(p, _)| p.bytes).sum();
        let mut order: Vec<usize> = (0..v.len()).filter(|&i| v[i].1.is_none() && age(&v[i].0) >= RECENT).collect();
        order.sort_by_key(|&i| v[i].0.used);
        for i in order {
            if kept <= cap {
                break;
            }
            kept -= v[i].0.bytes;
            v[i].1 = Some(format!("past the {} cap, least recently used", human(cap)));
        }
    }
    v
}

/// What the plan would free (pure).
pub fn freed(plan: &[(Part, Option<String>)]) -> u64 {
    plan.iter().filter(|(_, w)| w.is_some()).map(|(p, _)| p.bytes).sum()
}

/// The plan, said (pure).
pub fn show(store: &Path, plan: &[(Part, Option<String>)], now: SystemTime) -> String {
    let total: u64 = plan.iter().map(|(p, _)| p.bytes).sum();
    let mut out = vec![format!("builds in {} ({}):", store.display(), human(total))];
    out.extend(plan.iter().map(|(p, why)| {
        let days = now.duration_since(p.used).unwrap_or_default().as_secs() / 86_400;
        let used = match days {
            0 => "used today".to_string(),
            d => format!("last used {d} days ago"),
        };
        let (mark, why) = match why {
            Some(w) => ("remove", w.clone()),
            None => ("keep  ", used),
        };
        format!("{mark} {:<48} {:>9}  {why}", p.name, human(p.bytes))
    }));
    if plan.is_empty() {
        out.push("no builds yet".into());
    }
    out.join("\n")
}

/// Cargo's locks in the profile folder `dir`, taken and held until dropped;
/// `None`: a build runs in it.
pub fn idle(dir: &Path) -> Option<Vec<std::fs::File>> {
    let is_lock = |p: &Path| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".cargo"));
    let locks = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|e| is_lock(e));
    let held: Vec<std::fs::File> =
        locks.filter_map(|l| std::fs::OpenOptions::new().read(true).write(true).open(l).ok()).collect();
    held.iter().all(|f| f.try_lock().is_ok()).then_some(held)
}

/// Remove what the plan names, each only while no cargo builds in its
/// profile (the folder at or above it with cargo's `.cargo-lock`): the
/// profile's locks taken first and held while the part goes, then a
/// profile's own locks (a file held open is deleted on Windows too: std
/// opens it shareable), then the empty folder. What was removed, and what
/// wasn't with why.
pub fn apply(plan: &[(Part, Option<String>)]) -> (Vec<&Part>, Vec<String>) {
    let is_lock = |p: &Path| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".cargo"));
    let remove = |p: &Path| match std::fs::symlink_metadata(p)?.is_dir() {
        true => std::fs::remove_dir_all(p),
        false => std::fs::remove_file(p),
    };
    let (mut done, mut failed) = (vec![], vec![]);
    for (p, _) in plan.iter().filter(|(_, w)| w.is_some()) {
        let Ok(entries) = std::fs::read_dir(&p.path) else { continue };
        let guard = p.path.ancestors().find(|a| a.join(".cargo-lock").is_file()).unwrap_or(&p.path);
        let locks: Vec<PathBuf> =
            std::fs::read_dir(guard).into_iter().flatten().flatten().map(|e| e.path()).filter(|e| is_lock(e)).collect();
        let Some(held) = idle(guard) else {
            failed.push(format!("{}: a build is running in it", p.name));
            continue;
        };
        let rest: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|e| !locks.contains(e)).collect();
        let own = locks.iter().filter(|l| l.parent() == Some(&p.path));
        let gone = rest.iter().chain(own).try_for_each(|e| remove(e));
        drop(held);
        match gone.and_then(|()| std::fs::remove_dir(&p.path)) {
            Ok(()) => done.push(p),
            Err(e) => failed.push(format!("{}: {e}", p.name)),
        }
    }
    (done, failed)
}

/// What [`tidy`] removes (pure): past `cap` the least recently used
/// profiles, and in those kept the incremental caches (`caches`, the
/// profiles' as [`caches`] finds them) unused `cache_days`.
pub fn tidy_plan(
    parts: Vec<Part>,
    caches: impl Fn(&[Part]) -> Vec<Part>,
    days: u64,
    cache_days: u64,
    cap: Option<u64>,
    now: SystemTime,
) -> Vec<(Part, Option<String>)> {
    let mut v = plan(parts, days, cap, now);
    let kept: Vec<Part> = v.iter().filter(|(_, w)| w.is_none()).map(|(p, _)| p.clone()).collect();
    let stale = plan(caches(&kept), cache_days, None, now).into_iter().filter(|(_, w)| w.is_some());
    v.extend(stale.map(|(p, w)| (p, w.map(|w| format!("incremental cache {w}")))));
    v
}

/// Whether the daily tidy is due, last done at `last` (pure): a day on,
/// never done, or a clock set back.
pub fn due(last: Option<SystemTime>, now: SystemTime) -> bool {
    last.is_none_or(|t| now.duration_since(t).is_ok_and(|d| d >= RECENT) || t > now)
}

/// The disk of the store under [`LOW_PCT`] free (pure): said with the
/// store's size and the command that lists what of it can go.
pub fn low_disk(free: u64, total: u64, store: &Path, bytes: u64) -> Option<String> {
    (free.saturating_mul(100) < total.saturating_mul(LOW_PCT)).then(|| {
        format!(
            "the disk of {} is {}% full ({} free); ax's builds there take {}: `ax prune` says what of them can go",
            store.display(),
            100 - free.saturating_mul(100) / total.max(1),
            human(free),
            human(bytes)
        )
    })
}

/// Once a day, before a build ([`due`], stamped in aio's tool home):
/// [`tidy_plan`] applied, what went said, and a disk under [`LOW_PCT`]
/// free said with the store's size.
fn tidy(store: &Path, now: SystemTime) {
    let stamp = aio::paths::tool_home().join("build-tidy");
    if !due(std::fs::metadata(&stamp).and_then(|m| m.modified()).ok(), now) {
        return;
    }
    _ = std::fs::create_dir_all(aio::paths::tool_home()).and_then(|()| std::fs::write(&stamp, ""));
    let cap = cap();
    let plan = tidy_plan(parts(store), |p| caches(store, p), u64::MAX, CACHE_DAYS, cap, now);
    let (done, failed) = apply(&plan);
    let (caches, profiles): (Vec<&Part>, Vec<&Part>) = done.into_iter().partition(|p| p.name.contains("/incremental/"));
    if !profiles.is_empty() {
        let names: Vec<String> = profiles.iter().map(|p| format!("{} ({})", p.name, human(p.bytes))).collect();
        let cap = human(cap.unwrap_or_default());
        eprintln!("ax: builds past the {cap} cap (ax setup --build-cap) removed: {}", names.join(", "));
    }
    if !caches.is_empty() {
        eprintln!(
            "ax: {} incremental caches unused {CACHE_DAYS} days removed ({}): each crate's next build compiles it whole",
            caches.len(),
            human(caches.iter().map(|p| p.bytes).sum())
        );
    }
    for f in failed {
        eprintln!("ax: not removed: {f}");
    }
    let kept = plan.iter().filter(|(p, w)| w.is_none() && !p.name.contains("/incremental/")).map(|(p, _)| p.bytes);
    let disk = aio_shell::update::disk_bytes(existing(store));
    if let Some(said) = disk.and_then(|(free, total)| low_disk(free, total, store, kept.sum())) {
        eprintln!("ax: {said}");
    }
}

/// `ax prune`'s builds: the plan of `store` (`--days`, the cap, the
/// incremental caches unused [`CACHE_DAYS`] or `--days` if fewer), said;
/// `--yes` (`-y`) removes what it names.
pub fn run(store: &Path, args: &[&str], cap: Option<u64>, now: SystemTime) -> Result<String, String> {
    let days = crate::prune::days(args)?;
    let gone = orphans(store);
    let plan = tidy_plan(parts(store), |p| caches(store, p), days, days.min(CACHE_DAYS), cap, now);
    let plan = with_orphans(plan, &gone);
    let said = show(store, &plan, now);
    let n = plan.iter().filter(|(_, w)| w.is_some()).count();
    if n == 0 {
        return Ok(format!("{said}\nno build to remove"));
    }
    if !args.iter().any(|a| *a == "--yes" || *a == "-y") {
        return Ok(format!(
            "{said}\n{n} build folder(s) ({}) would go: `ax prune --yes` removes them; each app's next build \
             there starts over",
            human(freed(&plan))
        ));
    }
    let (done, failed) = apply(&plan);
    drop_orphans(store, &gone);
    let done: Vec<String> = done.iter().map(|p| format!("{} ({})", p.name, human(p.bytes))).collect();
    let mut out = vec![said, format!("removed {}", done.join(", "))];
    out.extend(failed.into_iter().map(|f| format!("not removed: {f}")));
    Ok(out.join("\n"))
}

/// `ax setup --build-cap`'s file: the cap, as typed (`40G`).
pub fn cap_file() -> PathBuf {
    aio::paths::tool_home().join("build-cap")
}

/// A size as typed (pure): `40G`, `40GB`, `500M`, `1.5T`; whole bytes.
pub fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim().to_ascii_uppercase();
    let t = t.strip_suffix('B').unwrap_or(&t);
    let (n, unit) = t.split_at(t.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(t.len()));
    let shift = match unit {
        "K" => 10,
        "M" => 20,
        "G" | "" => 30,
        "T" => 40,
        _ => return Err(format!("{s}: a size like 40G, 500M or 1T")),
    };
    match n.trim().parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => Ok((v * (1u64 << shift) as f64) as u64),
        _ => Err(format!("{s}: a size like 40G, 500M or 1T")),
    }
}

/// The cap of the file `ax setup --build-cap` writes (pure): [`CAP`] with
/// none, none when it says `off`.
pub fn cap_of(file: Option<&str>) -> Option<u64> {
    match file.map(str::trim) {
        None => Some(CAP),
        Some("off") => None,
        Some(s) => Some(parse_size(s).unwrap_or(CAP)),
    }
}

/// The cap: `ax setup --build-cap`'s, else [`CAP`].
pub fn cap() -> Option<u64> {
    cap_of(std::fs::read_to_string(cap_file()).ok().as_deref())
}

/// `ax setup --build-cap <size|off>`: kept, said.
pub fn set_cap(v: &str) -> Result<String, String> {
    let f = cap_file();
    let said = match v.trim() {
        "off" => "build cap: off (ax prune still offers builds unused 30 days)".to_string(),
        v => format!(
            "build cap: {}: once a day before ax dev, start, test, build or release, the least recently used \
             builds past it go (never today's, never one building)",
            human(parse_size(v)?)
        ),
    };
    std::fs::create_dir_all(f.parent().unwrap_or(&f)).map_err(|e| e.to_string())?;
    std::fs::write(&f, v.trim()).map_err(|e| format!("{}: {e}", f.display()))?;
    Ok(said)
}

/// Before a build (pure): `free` bytes on the disk of `dir`, and what
/// `ax prune --yes` (`days0`: `--days 0 --yes`) would free. A warning, or
/// the refusal, each saying the command.
pub fn room(free: Option<u64>, dir: &Path, prune: u64, days0: u64) -> Result<Option<String>, String> {
    let Some(free) = free.filter(|&f| f < LOW) else { return Ok(None) };
    let fix = match (prune, days0) {
        (0, 0) => format!(
            "nothing of ax's to prune: free space on that disk, or build elsewhere (AIORT_TARGET_DIR=<a folder on \
             another disk>); {} holds the builds",
            dir.display()
        ),
        (0, d) => format!("`ax prune --days 0 --yes` frees {} (every build not running: each starts over)", human(d)),
        (p, d) => format!(
            "`ax prune --yes` frees {} (old runtimes and builds unused 30 days; `--days 0`: {})",
            human(p),
            human(d)
        ),
    };
    let what = format!("{} free on the disk of {}", human(free), dir.display());
    match free < FULL {
        true => Err(format!("{what}: too little to build (cargo would stop with \"No space left on device\"); {fix}")),
        false => Ok(Some(format!("ax: {what}: a build may run out; {fix}"))),
    }
}

/// The nearest folder of `p` that is there (a build folder not made yet).
fn existing(p: &Path) -> &Path {
    p.ancestors().find(|a| a.exists()).unwrap_or(p)
}

/// Before a build: the daily [`tidy`], then room on the build folder's
/// disk checked ([`room`]). `runtimes(days)`: what `ax prune` frees of the
/// runtime store.
pub fn before(runtimes: &dyn Fn(u64) -> u64) -> Result<(), String> {
    let (store, now) = (store(), SystemTime::now());
    sweep_orphans(&store);
    tidy(&store, now);
    let dir = crate::dev::shared_target();
    let free = aio_shell::update::free_bytes(existing(&dir));
    if free.is_none_or(|f| f >= LOW) {
        return Ok(());
    }
    let all = parts(&store);
    let legacy = size(&crate::upgrade::legacy_target(&aio::paths::tool_home()));
    let prune = freed(&plan(all.clone(), crate::prune::DAYS, None, now)) + runtimes(crate::prune::DAYS) + legacy;
    let days0 = freed(&plan(all, 0, None, now)) + runtimes(0) + legacy;
    if let Some(w) = room(free, &dir, prune, days0)? {
        eprintln!("{w}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn part(name: &str, gb: u64, days: u64, now: SystemTime) -> Part {
        let used = now - Duration::from_secs(days * 86_400 + 60);
        Part { path: PathBuf::from("/s").join(name), name: name.into(), bytes: gb * GB, used }
    }

    fn gone(plan: &[(Part, Option<String>)]) -> Vec<&str> {
        plan.iter().filter(|(_, w)| w.is_some()).map(|(p, _)| p.name.as_str()).collect()
    }

    #[test]
    fn old_profiles_go_and_past_the_cap_the_least_recently_used_but_never_todays() {
        let now = SystemTime::now();
        let all = vec![
            part("1.97.0/desktop-dev", 9, 40, now),
            part("1.98.0/release", 6, 10, now),
            part("1.98.0/x86_64-pc-windows-gnu/release", 3, 5, now),
            part("1.98.0/desktop-dev", 14, 0, now),
        ];
        assert_eq!(gone(&plan(all.clone(), 30, None, now)), ["1.97.0/desktop-dev"]);
        assert_eq!(gone(&plan(all.clone(), 0, None, now)).len(), 4, "--days 0: all");
        // Cap 20 GB: 23 kept after the age rule; the oldest goes first, until under it.
        let p = plan(all.clone(), 30, Some(20 * GB), now);
        assert_eq!(gone(&p), ["1.97.0/desktop-dev", "1.98.0/release"]);
        assert!(p[1].1.as_deref().unwrap().contains("past the 20.0 GB cap"), "{p:?}");
        assert_eq!(freed(&p), 15 * GB);
        // A cap under today's work: today's stays, said by what is left.
        assert_eq!(gone(&plan(all, u64::MAX, Some(GB), now)).len(), 3, "never today's");
        let said = show(Path::new("/s"), &p, now);
        assert!(said.contains("keep   1.98.0/desktop-dev") && said.contains("used today"), "{said}");
        assert!(said.contains("remove 1.97.0/desktop-dev") && said.contains("unused 40 days"), "{said}");
    }

    #[test]
    fn the_cap_is_on_by_default_and_off_only_when_asked() {
        assert_eq!(cap_of(None), Some(CAP), "no file: the default");
        assert_eq!(cap_of(Some("off\n")), None);
        assert_eq!(cap_of(Some("40G\n")), Some(40 * GB));
        assert_eq!(cap_of(Some("forty")), Some(CAP), "a file spoiled by hand: the default, not none");
    }

    #[test]
    fn the_tidy_runs_once_a_day() {
        let now = SystemTime::now();
        assert!(due(None, now), "never done");
        assert!(!due(Some(now - Duration::from_secs(3600)), now));
        assert!(due(Some(now - RECENT), now));
        assert!(due(Some(now + Duration::from_secs(3600)), now), "a clock set back");
    }

    /// Stale incremental caches go from profiles kept, never from today's
    /// or from a profile that goes whole; each with why.
    #[test]
    fn stale_incremental_caches_go_from_the_profiles_kept() {
        let now = SystemTime::now();
        let all = vec![part("1.97.0/desktop-dev", 9, 3, now), part("1.98.0/desktop-dev", 14, 0, now)];
        let caches = |kept: &[Part]| {
            kept.iter()
                .flat_map(|p| {
                    [
                        part(&format!("{}/incremental/notes-a", p.name), 1, 20, now),
                        part(&format!("{}/incremental/notes-b", p.name), 1, 2, now),
                    ]
                })
                .collect::<Vec<_>>()
        };
        let p = tidy_plan(all.clone(), caches, u64::MAX, CACHE_DAYS, Some(10 * GB), now);
        assert_eq!(gone(&p), ["1.97.0/desktop-dev", "1.98.0/desktop-dev/incremental/notes-a"]);
        assert_eq!(p.last().unwrap().1.as_deref(), Some("incremental cache unused 20 days"));
        // Under the cap: only the stale caches, of each profile.
        let p = tidy_plan(all, caches, u64::MAX, CACHE_DAYS, Some(30 * GB), now);
        assert_eq!(gone(&p), ["1.97.0/desktop-dev/incremental/notes-a", "1.98.0/desktop-dev/incremental/notes-a"]);
    }

    #[test]
    fn a_disk_under_a_tenth_free_is_said_with_the_store() {
        let s = Path::new("/c/target");
        assert_eq!(low_disk(20 * GB, 100 * GB, s, 9 * GB), None);
        let w = low_disk(17 * GB, 2048 * GB, s, 68 * GB).unwrap();
        assert!(
            w.contains("is 100% full (17.0 GB free)") && w.contains("take 68.0 GB") && w.contains("ax prune"),
            "{w}"
        );
        assert!(low_disk(9 * GB, 100 * GB, s, 0).unwrap().contains("91% full"));
        assert_eq!(low_disk(0, 0, s, 0), None, "a disk that says nothing");
    }

    #[test]
    fn little_room_warns_none_refuses_each_with_the_command() {
        let d = Path::new("/c/target/1.98.0");
        assert_eq!(room(Some(6 * GB), d, 0, 0), Ok(None));
        assert_eq!(room(None, d, 0, 0), Ok(None), "the OS doesn't say: no guess");
        let w = room(Some(3 * GB), d, 12 * GB, 40 * GB).unwrap().unwrap();
        assert!(
            w.contains("3.0 GB free") && w.contains("`ax prune --yes` frees 12.0 GB") && w.contains("40.0 GB"),
            "{w}"
        );
        let e = room(Some(GB / 2), d, 0, 8 * GB).unwrap_err();
        assert!(e.contains("No space left on device") && e.contains("`ax prune --days 0 --yes` frees 8.0 GB"), "{e}");
        assert!(room(Some(0), d, 0, 0).unwrap_err().contains("AIORT_TARGET_DIR"));
    }

    #[test]
    fn sizes_parse_as_typed() {
        assert_eq!(parse_size("40G"), Ok(40 * GB));
        assert_eq!(parse_size("40gb"), Ok(40 * GB));
        assert_eq!(parse_size(" 1.5T "), Ok(1536 * GB));
        assert_eq!(parse_size("500M"), Ok(500 << 20));
        assert_eq!(parse_size("40"), Ok(40 * GB), "GB by default");
        for bad in ["", "G", "-1G", "0", "1X", "nan", "inf"] {
            assert!(parse_size(bad).is_err(), "{bad}");
        }
    }

    /// A gone worktree's folder goes whole, used today or not; a live one's,
    /// an unmarked one's and one a cargo builds in stay.
    #[test]
    fn the_folder_of_a_worktree_that_is_gone_goes_today() {
        let t = tempfile::tempdir().unwrap();
        let s = t.path().join("store");
        let tree = |name: &str, live: bool| {
            let w = t.path().join(name);
            if live {
                std::fs::create_dir_all(&w).unwrap();
                std::fs::write(w.join(".git"), "gitdir: x").unwrap();
            }
            let d = s.join(format!("1.98.0-wt-{name}"));
            std::fs::create_dir_all(d.join("desktop-dev/deps")).unwrap();
            std::fs::write(d.join("desktop-dev/.cargo-lock"), "").unwrap();
            std::fs::write(d.join(crate::dev::WORKTREE_FILE), w.to_string_lossy().as_bytes()).unwrap();
            d
        };
        let (gone, live, busy) = (tree("gone", false), tree("live", true), tree("busy", false));
        std::fs::create_dir_all(s.join("1.98.0/desktop-dev")).unwrap();
        std::fs::write(s.join("1.98.0/desktop-dev/.cargo-lock"), "").unwrap();
        assert_eq!(orphans(&s), [busy.clone(), gone.clone()]);
        let held = std::fs::File::open(busy.join("desktop-dev/.cargo-lock")).unwrap();
        held.lock().unwrap();
        sweep_orphans(&s);
        assert!(!gone.exists(), "a gone worktree's folder went, though used today");
        assert!(live.exists() && busy.exists() && s.join("1.98.0").exists());
        drop(held);
    }

    /// A fake store: profiles found at both depths, ax's own folder and
    /// strangers never; a profile with a cargo holding its lock stays.
    #[test]
    fn only_profiles_are_found_and_one_building_is_never_removed() {
        let t = tempfile::tempdir().unwrap();
        let s = t.path();
        let profile = |rel: &str| {
            let d = s.join(rel);
            std::fs::create_dir_all(d.join("deps")).unwrap();
            std::fs::write(d.join(".cargo-lock"), "").unwrap();
            std::fs::write(d.join("deps/libx.rlib"), vec![0u8; 1000]).unwrap();
            d
        };
        let (a, b, c) =
            (profile("1.98.0/desktop-dev"), profile("1.98.0/wasm32-unknown-unknown/debug"), profile("1.97.0/release"));
        std::fs::create_dir_all(s.join("1.98.0/aio/hotpatch")).unwrap();
        std::fs::write(s.join("1.98.0/aio/hotpatch/x"), "ax's").unwrap();
        let found = parts(s);
        let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["1.97.0/release", "1.98.0/desktop-dev", "1.98.0/wasm32-unknown-unknown/debug"]);
        assert!(found.iter().all(|p| p.bytes >= 1000));
        // A cargo builds in desktop-dev: its lock is held.
        let held = std::fs::File::open(a.join(".cargo-lock")).unwrap();
        held.lock().unwrap();
        let removed = plan(found, 0, None, SystemTime::now());
        let (done, failed) = apply(&removed);
        assert_eq!(failed, ["1.98.0/desktop-dev: a build is running in it"]);
        assert_eq!(done.len(), 2, "{done:?}");
        assert!(a.join("deps/libx.rlib").exists() && !b.exists() && !c.exists());
        assert!(s.join("1.98.0/aio/hotpatch/x").exists(), "ax's own folder is no profile");
        // Its incremental caches: found, and kept while that cargo builds.
        std::fs::create_dir_all(a.join("incremental/notes-1x/s-abc")).unwrap();
        std::fs::write(a.join("incremental/notes-1x/s-abc/dep-graph.bin"), "g").unwrap();
        let kept = parts(s);
        let found = caches(s, &kept);
        assert_eq!(
            found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["1.98.0/desktop-dev/incremental/notes-1x"]
        );
        let all = plan(found, 0, None, SystemTime::now());
        assert_eq!(apply(&all).1, ["1.98.0/desktop-dev/incremental/notes-1x: a build is running in it"]);
        drop(held);
        // A parallel test's forked child may briefly hold the inherited
        // descriptor before exec closes it: retry until the lock is gone.
        let until = std::time::Instant::now() + Duration::from_secs(5);
        let done = loop {
            let (done, failed) = apply(&all);
            if !done.is_empty() || std::time::Instant::now() >= until {
                assert!(failed.is_empty(), "{failed:?}");
                break done;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(done.len(), 1);
        assert!(
            !a.join("incremental/notes-1x").exists() && a.join(".cargo-lock").is_file(),
            "the profile's lock stays"
        );
    }
}
