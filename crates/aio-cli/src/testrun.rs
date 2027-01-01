//! `ax test <app> [filter] [--video out] [--pace ms] [--jobs n]`: the app's
//! tests (`cargo test`); `--video` records each UI test with no change to it (aio
//! `deno test -- --video`): a frame per step, `out` a folder (one video per
//! test) or one .mp4/.webm file, each step `--pace` ms on screen. Every
//! package of the app is tested (its library holds the tests, its launcher
//! the binary), and a run in which no test ran fails: a green run tested.
//! Built once, its test binaries then run as cargo runs them, side by side
//! where CPUs are free ([`at_once`]), each one's output shown whole as it
//! ends; `--jobs n` (or `AIO_TEST_JOBS`) runs n at once, and opens at most
//! n UI tests' pages at once on the machine. One at a time, the output
//! shows as it comes.
use std::io::BufRead;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// The name the app's package gives aio (`aio = { package = "aio-rs" }`).
pub fn aio_dep(pkg: &serde_json::Value) -> Option<String> {
    let deps = pkg["dependencies"].as_array()?;
    let d = deps.iter().find(|d| d["name"] == "aio-rs")?;
    Some(d["rename"].as_str().or(d["name"].as_str())?.to_string())
}

/// The workspace packages in the app's dirs (pure): its launcher and its library.
pub fn packages(meta: &serde_json::Value, dirs: &[std::path::PathBuf]) -> Vec<String> {
    let pkgs = meta["packages"].as_array().into_iter().flatten();
    pkgs.filter(|p| {
        let dir = p["manifest_path"].as_str().map(std::path::Path::new).and_then(std::path::Path::parent);
        dir.is_some_and(|d| dirs.iter().any(|x| x == d))
    })
    .filter_map(|p| p["name"].as_str().map(String::from))
    .collect()
}

/// How many tests ran (passed or failed), summed over libtest's
/// `test result:` lines (pure).
pub fn ran(out: &str) -> usize {
    let count = |rest: &str, what: &str| -> usize {
        rest.split(';').find_map(|p| p.trim().strip_suffix(what)?.trim().parse().ok()).unwrap_or(0)
    };
    out.lines()
        .filter_map(|l| l.trim_start().strip_prefix("test result: ")?.split_once(". ").map(|(_, r)| r))
        .map(|r| count(r, "passed") + count(r, "failed"))
        .sum()
}

/// cargo's arguments (pure): with a video, aio's painter is built in.
pub fn args(pkgs: &[String], aio: &str, filter: Option<&str>, video: bool) -> Vec<String> {
    let mut a: Vec<String> = vec!["test".into()];
    for p in pkgs {
        a.extend(["-p".into(), p.clone()]);
    }
    if video {
        a.extend(["--features".into(), format!("{aio}/video")]);
    }
    a.extend(filter.map(String::from));
    a
}

/// What ends cargo's arguments (pure): the filter, then `--` and what goes
/// to each test binary (`--nocapture`), if anything does.
pub fn tail(filter: Option<&str>, pass: &[&str]) -> Vec<String> {
    let end = (!pass.is_empty()).then_some("--");
    filter.into_iter().chain(end).chain(pass.iter().copied()).map(String::from).collect()
}

/// The target selections that run each of the packages' test targets
/// by itself (pure but for `docs`): each one `cargo test` runs (`test =
/// true`: a library, binaries, integration tests), and the libraries' doc
/// tests when `docs` says its source (the lib's `src_path`) may have one.
/// Each is run with every package selected, as the build was: cargo then
/// unifies the same features and builds nothing again.
pub fn targets(meta: &serde_json::Value, pkgs: &[String], docs: &dyn Fn(&Path) -> bool) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut add = |t: Vec<String>| {
        if !out.contains(&t) {
            out.push(t);
        }
    };
    let ours =
        meta["packages"].as_array().into_iter().flatten().filter(|p| pkgs.iter().any(|n| p["name"] == n.as_str()));
    for t in ours.flat_map(|p| p["targets"].as_array().into_iter().flatten()) {
        let (name, kinds) = (t["name"].as_str().unwrap_or_default(), t["kind"].as_array().cloned().unwrap_or_default());
        let lib = kinds.iter().any(|k| k.as_str().is_some_and(|k| k.ends_with("lib") || k == "proc-macro"));
        let flag = match kinds.first().and_then(|k| k.as_str()) {
            _ if lib => vec!["--lib".to_string()],
            Some(k @ ("bin" | "test" | "example" | "bench")) => vec![format!("--{k}"), name.to_string()],
            _ => continue,
        };
        if t["test"] == true {
            add(flag);
        }
        if lib && t["doctest"] == true && docs(Path::new(t["src_path"].as_str().unwrap_or_default())) {
            add(vec!["--doc".into()]);
        }
    }
    out
}

/// Each of the packages with more than [`crate::lint::TEST_BINARIES`]
/// integration test binaries, with their names (pure).
pub fn many_binaries(meta: &serde_json::Value, pkgs: &[String]) -> Vec<(String, Vec<String>)> {
    let ours =
        meta["packages"].as_array().into_iter().flatten().filter(|p| pkgs.iter().any(|n| p["name"] == n.as_str()));
    ours.filter_map(|p| {
        let tests: Vec<String> = p["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "test")))
            .filter_map(|t| t["name"].as_str().map(String::from))
            .collect();
        (tests.len() > crate::lint::TEST_BINARIES).then(|| (p["name"].as_str().unwrap_or_default().to_string(), tests))
    })
    .collect()
}

/// Whether Rust source `text` may hold a doc test (pure): a code fence, or
/// a `doc = …` attribute (an included README, a macro's docs). Without
/// one, rustdoc's pass over the crate finds none: 0.1 s of every warm `ax
/// test` of the template saved.
pub fn may_doctest(text: &str) -> bool {
    text.contains("```") || text.contains("doc = ") || text.contains("doc=")
}

/// [`may_doctest`] for any `.rs` file in the folder of the library at
/// `lib` (its `src_path`), or in a folder under it.
pub fn has_docs(lib: &Path) -> bool {
    lib.parent().is_none_or(|d| any_rust(d, &may_doctest))
}

/// Does the text of a Rust file under `d` pass `is`?
fn any_rust(d: &Path, is: &dyn Fn(&str) -> bool) -> bool {
    std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| {
        let p = e.path();
        match p.is_dir() {
            true => any_rust(&p, is),
            false => p.extension().is_some_and(|x| x == "rs") && std::fs::read_to_string(&p).is_ok_and(|t| is(&t)),
        }
    })
}

/// How many test binaries run at once (and pages open on the machine),
/// and who said so: `--jobs`, else `AIO_TEST_JOBS`; `None`: [`at_once`].
fn jobs(flag: Option<&str>) -> Result<Option<(usize, &'static str)>, String> {
    let n = |v: &str| v.trim().parse::<usize>().ok().filter(|n| *n > 0);
    match (flag, std::env::var("AIO_TEST_JOBS").ok().as_deref().and_then(n)) {
        (Some(f), _) => n(f).map(|n| Some((n, "--jobs"))).ok_or(format!("--jobs {f}: how many at once, 1 or more")),
        (None, e) => Ok(e.map(|n| (n, "AIO_TEST_JOBS"))),
    }
}

/// The test binaries at once with none asked for (pure): half the CPUs
/// `free` (each runs its own tests in parallel), on a busy machine a
/// quarter of its `cpus`; one where its output is to be seen as it comes (`watched`: a video,
/// `--nocapture`).
fn at_once(runs: usize, free: usize, cpus: usize, watched: bool) -> usize {
    if watched { 1 } else { runs.min((free / 2).max(cpus / 4)).max(1) }
}

/// One test binary as cargo runs it, or cargo with the doc tests.
#[derive(Debug, PartialEq, aio::serde::Serialize, aio::serde::Deserialize)]
#[serde(crate = "aio::serde")]
struct Run {
    /// cargo's line for it (`Running unittests src/lib.rs (…)`); empty: it says its own.
    #[serde(default)]
    title: String,
    argv: Vec<String>,
    dir: std::path::PathBuf,
    /// The variables it runs with (cargo's `CARGO_PKG_NAME`…).
    env: Vec<(String, String)>,
}

impl Run {
    /// Which it is, for a person: `tests/ui.rs`, `unittests src/lib.rs`,
    /// else its cargo flags (`--doc`).
    fn name(&self) -> String {
        let of = self.title.trim().trim_start_matches("Running ").split(" (").next().unwrap_or_default();
        match of {
            "" if self.argv.iter().any(|a| a == "--doc") => "the doc tests".into(),
            "" => self.argv.join(" "),
            of => of.into(),
        }
    }

    fn command(&self, env: &[(&str, String)]) -> Command {
        let mut c = Command::new(&self.argv[0]);
        c.args(&self.argv[1..]).current_dir(&self.dir).envs(self.env.iter().cloned());
        c.envs(env.iter().map(|(k, v)| (k, v)));
        c
    }
}

/// What starts the line [`hook`] says a test binary on.
const NOTED: &str = "ax __test-run ";

/// `ax __test-run <binary> args…`, as cargo's runner: says the binary, its
/// arguments, folder and variables, and runs nothing. `None`: ax isn't that.
pub fn hook() -> Option<std::process::ExitCode> {
    let mut args = std::env::args().skip(1);
    if args.next()? != "__test-run" {
        return None;
    }
    let env = std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    let (argv, env) = (args.collect(), env.collect());
    let run = Run { title: String::new(), argv, dir: std::env::current_dir().unwrap_or_default(), env };
    println!("{NOTED}{}", aio::serde_json::to_string(&run).expect("text alone"));
    Some(std::process::ExitCode::SUCCESS)
}

/// The test binaries `cargo args…` runs with `tail`, found by one pass of
/// cargo with [`hook`] as its runner: a cargo each held the build folder's
/// lock while its tests ran, so they never ran side by side. `None`: the
/// workspace has a runner of its own, which cargo takes before this one
/// (it was only asked to `--list`), or cargo failed.
fn collect(args: &[String], tail: &[String]) -> Result<Option<Vec<Run>>, String> {
    let ax = std::env::current_exe().map_err(|e| e.to_string())?;
    let runner = aio::serde_json::json!([ax, "__test-run"]);
    let out = Command::new("cargo")
        .args(args)
        .args(["--no-fail-fast", "--config", &format!("target.'cfg(all())'.runner={runner}")])
        .args(tail)
        .args((!tail.iter().any(|a| a == "--")).then_some("--"))
        .arg("--list")
        .output()
        .map_err(|e| format!("can't run cargo: {e}"))?;
    let (said, noted) = (String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
    Ok(Some(noted_runs(&noted, &said)).filter(|r| out.status.success() && !r.is_empty()))
}

/// The runs [`hook`] said (`noted`), each with cargo's line for it in `said` (pure).
fn noted_runs(noted: &str, said: &str) -> Vec<Run> {
    let titles = said.lines().filter(|l| l.trim_start().starts_with("Running "));
    let runs = noted.lines().filter_map(|l| aio::serde_json::from_str::<Run>(l.strip_prefix(NOTED)?).ok());
    runs.zip(titles.map(Some).chain(std::iter::repeat(None)))
        .map(|(mut r, t)| {
            // This pass's own `--list`.
            r.argv.pop();
            Run { title: t.unwrap_or_default().into(), ..r }
        })
        .collect()
}

/// The tests in a module `quiet` (`mod quiet { .. }`: a time measured, which
/// a busy machine fails) taken out of `runs`, to run after the others, one
/// at a time and alone.
fn quiet_last(runs: Vec<Run>) -> (Vec<Run>, Vec<Run>) {
    let quiet = |r: &Run| -> Vec<String> {
        // A binary is asked for its tests; cargo (a runner of the workspace's own) isn't.
        if !Path::new(&r.argv[0]).is_absolute() {
            return vec![];
        }
        let out = r.command(&[]).arg("--list").stderr(Stdio::null()).output();
        quiet_tests(&out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default())
    };
    let (mut first, mut last) = (vec![], vec![]);
    for mut r in runs {
        let names = quiet(&r);
        if !names.is_empty() {
            let exact = ["--exact".to_string(), "--test-threads=1".into()];
            let argv = [vec![r.argv[0].clone()], names.clone(), own_flags(&r.argv[1..]), exact.to_vec()].concat();
            last.push(Run { title: format!("{} [quiet]", r.title), argv, dir: r.dir.clone(), env: r.env.clone() });
            // With the person's `--exact` a skip is a whole name too.
            let skip = if r.argv.iter().any(|a| a == "--exact") { names } else { vec!["quiet::".into()] };
            r.argv.extend(skip.into_iter().flat_map(|n| ["--skip".to_string(), n]));
        }
        first.push(r);
    }
    (first, last)
}

/// The tests to run last, in libtest's `--list` (pure): where a module is
/// named `quiet`, every test `--skip quiet::` leaves out, so none is lost.
fn quiet_tests(list: &str) -> Vec<String> {
    let names = || list.lines().filter_map(|l| l.strip_suffix(": test"));
    if !names().any(|n| format!("::{n}").contains("::quiet::")) {
        return vec![];
    }
    names().filter(|n| n.contains("quiet::")).map(String::from).collect()
}

/// The person's own flags to a test binary (`--nocapture`, `--color always`)
/// in `args`, without what chose the tests and how many at once (pure).
fn own_flags(args: &[String]) -> Vec<String> {
    let (mut out, mut args) = (vec![], args.iter());
    while let Some(a) = args.next() {
        let valued = ["--test-threads", "--skip", "--logfile", "--color", "--format", "--shuffle-seed", "-Z"];
        let value = if valued.contains(&a.as_str()) { args.next() } else { None };
        let chose = a == "--exact" || ["--test-threads", "--skip"].iter().any(|f| a.starts_with(f));
        if a.starts_with('-') && !chose {
            out.push(a.clone());
            out.extend(value.cloned());
        }
    }
    out
}

/// Run each of `runs`, `jobs` at once: one at a time its output shows as
/// it comes, side by side each one's shows whole as it ends (but for a UI
/// test waiting for its turn, told at once). Those that failed, and what
/// libtest said.
fn side_by_side(runs: &[Run], jobs: usize, env: &[(&str, String)]) -> (Vec<String>, String) {
    let (mut bad, mut said) = (vec![], String::new());
    let titled = |r: &Run| {
        if !r.title.is_empty() {
            eprintln!("{}", r.title);
        }
    };
    if jobs == 1 || runs.len() == 1 {
        for r in runs {
            titled(r);
            let mut child = match r.command(env).stdout(Stdio::piped()).spawn() {
                Ok(c) => c,
                Err(e) => {
                    bad.push(format!("{} ({e})", r.name()));
                    continue;
                }
            };
            for line in std::io::BufReader::new(child.stdout.take().expect("piped")).lines().map_while(Result::ok) {
                println!("{line}");
                said.push_str(&line);
                said.push('\n');
            }
            if !child.wait().is_ok_and(|s| s.success()) {
                bad.push(r.name());
            }
        }
        return (bad, said);
    }
    let queue = std::sync::Mutex::new(runs.iter());
    let (to, done) = std::sync::mpsc::channel::<(&Run, std::io::Result<Output>)>();
    std::thread::scope(|s| {
        for _ in 0..jobs {
            let (to, queue) = (to.clone(), &queue);
            s.spawn(move || {
                loop {
                    // The queue let go before the run, not after it.
                    let Some(r) = queue.lock().unwrap_or_else(|e| e.into_inner()).next() else { break };
                    _ = to.send((r, output(r.command(env))));
                }
            });
        }
        drop(to);
        for (r, o) in done {
            titled(r);
            let o = match o {
                Ok(o) => o,
                Err(e) => {
                    bad.push(format!("{} ({e})", r.name()));
                    continue;
                }
            };
            let out = String::from_utf8_lossy(&o.stdout);
            eprint!("{}", String::from_utf8_lossy(&o.stderr));
            print!("{out}");
            if !o.status.success() {
                bad.push(r.name());
            }
            said.push_str(&out);
        }
    });
    (bad, said)
}

/// `cmd`'s output, its `[TestUi]` lines (a test waits for its turn) shown
/// as they come.
fn output(mut cmd: Command) -> std::io::Result<Output> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let err = child.stderr.take().expect("piped");
    let heard = std::thread::spawn(move || {
        let mut kept = vec![];
        let mut r = std::io::BufReader::new(err);
        let mut line = vec![];
        while r.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            match line.starts_with(b"[TestUi] ") {
                true => eprint!("{}", String::from_utf8_lossy(&line)),
                false => kept.extend_from_slice(&line),
            }
            line.clear();
        }
        kept
    });
    let o = child.wait_with_output()?;
    Ok(Output { stderr: heard.join().unwrap_or_default(), ..o })
}

/// `cargo mutants`' arguments for the app's packages (pure).
pub fn mutants_args(pkgs: &[String]) -> Vec<String> {
    let mut a: Vec<String> = vec!["mutants".into()];
    for p in pkgs {
        a.extend(["--package".into(), p.clone()]);
    }
    a
}

/// Break each of app `name`'s functions in turn (`cargo mutants`): the
/// ones its tests didn't notice fail the run.
pub fn mutants(name: &str) -> Result<String, String> {
    let meta = crate::dev::metadata()?;
    let pkg = crate::dev::locate(&meta, name)?;
    let all = packages(&meta, &pkg.dirs);
    let have = Command::new("cargo").args(["mutants", "--version"]).output().is_ok_and(|o| o.status.success());
    if !have {
        return Err("--mutants runs cargo mutants, which isn't installed: cargo install cargo-mutants".into());
    }
    let ran = Command::new("cargo").args(mutants_args(&all)).status().map_err(|e| format!("cargo mutants: {e}"))?;
    mutants_said(name, ran.code())
}

/// What `cargo mutants` ending with `code` means for app `name` (pure): its
/// exit codes say why it failed, and only 2 is a break no test noticed.
pub fn mutants_said(name: &str, code: Option<i32>) -> Result<String, String> {
    match code {
        Some(0) => Ok(format!("{name}: every mutant was caught")),
        Some(2) => Err(format!("{name}: cargo mutants found breaks no test noticed (mutants.out/missed.txt)")),
        Some(3) => Err(format!("{name}: a break made a test hang past its timeout (mutants.out/timeout.txt)")),
        Some(4) => Err(format!("{name}: the tests fail or hang with nothing broken: make ax test {name} pass first")),
        _ => Err(format!("{name}: cargo mutants failed (its output above says why)")),
    }
}

/// The build app `pkg`'s tests run from (`cargo test --no-run`, `video`:
/// with aio's painter): its packages and its name for aio-rs.
pub fn build(
    meta: &serde_json::Value,
    pkg: &crate::dev::Pkg,
    video: bool,
    envs: &[(String, String)],
) -> Result<(Vec<String>, String), String> {
    let found = meta["packages"].as_array().into_iter().flatten().find(|p| p["name"] == pkg.name.as_str());
    let aio = found.and_then(aio_dep).ok_or(format!("{} doesn't depend on aio-rs", pkg.name))?;
    let all = packages(meta, &pkg.dirs);
    // aio-rs prebuilt, on a new machine's first test (`crate::prebuilt`).
    if let Some(said) = envs.is_empty().then(|| crate::prebuilt::fetch("dev", meta)).flatten() {
        eprintln!("{said}");
    }
    let mut cargo = Command::new("cargo");
    cargo
        .args(args(&all, &aio, None, video))
        .arg("--no-run")
        .env("AIORT_APP_VERSION", &pkg.app_version)
        .args(crate::dev::layout())
        .envs(envs.iter().cloned());
    // cargo's words as they come, then aio's fix for an error it knows.
    let built = crate::hotpatch::cargo_out::run(&mut cargo, false, &Default::default())
        .map_err(|e| format!("can't run cargo: {e}"))?;
    if built.status.success() {
        return Ok((all, aio));
    }
    if let Some(h) = crate::dev::hints(&built.said, &|| crate::dev::declared(&pkg.dirs)) {
        eprintln!("{h}");
    }
    Err(format!("{}: the tests don't build", pkg.name))
}

/// How long a build of a test binary stays after another build of it ran:
/// a run of the other build started meanwhile still finds it.
const SPARE: std::time::Duration = std::time::Duration::from_secs(3600);

/// The other builds of the test binary at `ran` among the files `there`
/// (name, last written) of its folder, last written before `now - SPARE`
/// (pure): cargo's `<name>-<16 hex>` with another hash, each with its
/// `.d` and `.dwp`. cargo builds a binary again under a new hash for other
/// features or flags and never removes the old one (3ds: three builds of
/// each of 287 binaries, 53 GB in a day).
pub fn older(ran: &Path, there: &[(String, std::time::SystemTime)], now: std::time::SystemTime) -> Vec<String> {
    let Some(name) = ran.file_name().map(|n| n.to_string_lossy().to_string()) else { return vec![] };
    let Some((stem, hash)) = name.rsplit_once('-') else { return vec![] };
    let hashed = |h: &str| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit());
    if !hashed(hash) {
        return vec![];
    }
    let stale = |t: &std::time::SystemTime| now.duration_since(*t).is_ok_and(|age| age > SPARE);
    let old: Vec<&str> = there
        .iter()
        .filter(|(f, t)| *f != name && stale(t))
        .filter_map(|(f, _)| f.strip_prefix(stem)?.strip_prefix('-').filter(|h| hashed(h)).map(|_| f.as_str()))
        .collect();
    let with = |f: &str| [f.to_string(), format!("{f}.d"), format!("{f}.dwp")];
    let names: std::collections::HashSet<&str> = there.iter().map(|(f, _)| f.as_str()).collect();
    old.into_iter().flat_map(with).filter(|f| names.contains(f.as_str())).collect()
}

/// The files a process runs now (Linux: `/proc/<pid>/exe`); elsewhere none.
fn running() -> std::collections::HashSet<std::path::PathBuf> {
    let procs = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    procs.filter_map(|p| std::fs::read_link(p.path().join("exe")).ok()).collect()
}

/// [`builds_beside`]: the builds by name and when each was written, and the path each goes by.
type Beside = (Vec<(String, std::time::SystemTime)>, Box<dyn Fn(&str) -> std::path::PathBuf>);

/// Which test target cargo built under `hash`, by its fingerprint there
/// (`<package>/test-lib-app`, `<package>/test-integration-test-ui`); `None`:
/// no test target's, or cargo's record of it is gone. A file's name alone
/// can't tell: a package's library, launcher and app share one, and in
/// `deps/` every app's `tests/ui.rs` is `ui-<hash>`.
fn target_of(package: &str, fingerprint: &Path) -> Option<String> {
    let files = std::fs::read_dir(fingerprint).ok()?.flatten();
    let mut names = files.filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".json")?.to_string()));
    names.find(|n| n.starts_with("test-")).map(|n| format!("{package}/{n}"))
}

/// The builds beside the binary at `bin` of its test target ([`target_of`]),
/// by name with when each was written, and the path each goes by: in `deps/` the
/// file, in cargo's newer layout (`build/<package>/<hash>/out/<name>-<hash>`)
/// the whole `<hash>` folder, its fingerprint with it.
fn builds_beside(bin: &Path) -> Option<Beside> {
    let dir = bin.parent()?;
    let when = |p: &Path| std::fs::metadata(p).ok()?.modified().ok();
    let ls = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string());
    if dir.file_name().is_some_and(|n| n == "out") {
        let package = dir.parent()?.parent()?.to_path_buf();
        let stem = name(bin)?.rsplit_once('-')?.0.to_string();
        let target = |unit: &Path| target_of("", &unit.join("fingerprint"));
        let ours = target(dir.parent()?)?;
        let there = ls(&package)
            .into_iter()
            .filter(|u| target(u).as_ref() == Some(&ours))
            .filter_map(|u| {
                let f = format!("{stem}-{}", name(&u)?);
                Some((f.clone(), when(&u.join("out").join(&f))?))
            })
            .collect();
        let unit = move |f: &str| package.join(f.rsplit_once('-').map_or(f, |(_, h)| h));
        return Some((there, Box::new(unit)));
    }
    // `<package>-<hash>` folders, a target's hash the one in its file's name.
    let targets: std::collections::HashMap<String, String> = ls(&dir.parent()?.join(".fingerprint"))
        .iter()
        .filter_map(|p| {
            let (package, hash) = name(p)?.rsplit_once('-').map(|(p, h)| (p.to_string(), h.to_string()))?;
            Some((hash, target_of(&package, p)?))
        })
        .collect();
    let target = |f: &str| targets.get(f.rsplit_once('-')?.1.split('.').next()?);
    let ours = target(&name(bin)?)?;
    let there = ls(dir)
        .into_iter()
        .filter_map(|f| Some((name(&f)?, when(&f)?)))
        .filter(|(f, _)| target(f) == Some(ours))
        .collect();
    let dir = dir.to_path_buf();
    Some((there, Box::new(move |f: &str| dir.join(f))))
}

/// After a passing run: the other builds of each binary in `ran` removed
/// ([`older`]), but one a process runs now. What went, said once.
fn drop_older(ran: &[&Path]) {
    let (now, busy) = (std::time::SystemTime::now(), running());
    let mut gone: (usize, u64) = (0, 0);
    for bin in ran {
        let Some((there, path)) = builds_beside(bin) else { continue };
        for f in older(bin, &there, now) {
            let p = path(&f);
            let (size, ok) = match p.is_dir() {
                true if busy.iter().any(|b| b.starts_with(&p)) => continue,
                true => (crate::places::size(&p), std::fs::remove_dir_all(&p).is_ok()),
                false if busy.contains(&p) => continue,
                false => (std::fs::metadata(&p).map_or(0, |m| m.len()), std::fs::remove_file(&p).is_ok()),
            };
            if ok {
                gone = (gone.0 + usize::from(!f.contains('.')), gone.1 + size);
            }
        }
    }
    if gone.0 > 0 {
        eprintln!(
            "ax test: {} older build{} of test binaries removed ({}): other features or flags built them; \
             a run with those builds them again",
            gone.0,
            if gone.0 == 1 { "" } else { "s" },
            crate::places::human(gone.1)
        );
    }
}

/// Run app `name`'s tests, `pass` to each test binary, a video of each UI
/// test into `video`, `jobs` binaries at once.
pub fn run(
    name: &str,
    filter: Option<&str>,
    pass: &[&str],
    video: Option<&str>,
    (pace, scheme, jobs_flag): (Option<&str>, Option<&str>, Option<&str>),
) -> Result<String, String> {
    if let Some(s) = scheme.filter(|s| !["light", "dark"].contains(s)) {
        return Err(format!("--video-scheme {s}: light or dark"));
    }
    if let Some(p) = pace
        && !p.parse::<u64>().is_ok_and(|ms| ms > 0)
    {
        return Err(format!("--pace {p}: a number of ms"));
    }
    if let Some(j) = jobs_flag {
        jobs(Some(j))?;
    }
    let meta = crate::dev::metadata()?;
    let pkg = crate::dev::locate(&meta, name)?;
    crate::css::before(&pkg, "test")?;
    let (all, aio) = build(&meta, &pkg, video.is_some(), &[])?;
    let jobs = jobs(jobs_flag)?;
    let mut env: Vec<(&str, String)> = jobs.iter().map(|(n, _)| ("AIO_TEST_JOBS", n.to_string())).collect();
    if let Some(v) = video {
        env.push(("AIO_TEST_VIDEO", std::path::absolute(v).map_err(|e| e.to_string())?.display().to_string()));
    }
    env.extend(pace.map(|p| ("AIO_TEST_VIDEO_PACE", p.to_string())));
    env.extend(scheme.map(|s| ("AIO_TEST_VIDEO_SCHEME", s.to_string())));
    // Each target as `cargo test` runs it: its folder, its variables.
    let features = video.map_or(vec![], |_| vec!["--features".to_string(), format!("{aio}/video")]);
    let tail = tail(filter, pass);
    let cargo = |t: Vec<String>| [args(&all, &aio, None, false), t, features.clone(), crate::dev::layout()].concat();
    let by_cargo = |t: Vec<String>| Run {
        title: String::new(),
        argv: [vec!["cargo".into()], cargo(t), tail.clone()].concat(),
        dir: std::env::current_dir().unwrap_or_default(),
        env: vec![],
    };
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(crate::dev::shared_target, std::path::PathBuf::from);
    let bins = std::cell::OnceCell::new();
    for (p, tests) in many_binaries(&meta, &all) {
        let sizes: Vec<u64> = tests
            .iter()
            .filter_map(|t| crate::lint::size_of(bins.get_or_init(|| crate::lint::built(&target)), t))
            .collect();
        let (msg, fix) = crate::lint::many_tests(tests.len(), &sizes);
        eprintln!("ax test: {p}: {msg}\n  fix: {fix}");
    }
    let (docs, bins): (Vec<_>, Vec<_>) =
        targets(&meta, &all, &has_docs).into_iter().partition(|t| t.iter().any(|f| f == "--doc"));
    let found = if bins.is_empty() { Some(vec![]) } else { collect(&cargo(bins.concat()), &tail)? };
    let found = found.unwrap_or_else(|| bins.into_iter().map(by_cargo).collect());
    let runs: Vec<Run> = found.into_iter().chain(docs.into_iter().map(by_cargo)).collect();
    let watched = video.is_some() || pass.contains(&"--nocapture") || pass.contains(&"--show-output");
    let at_once = jobs.map_or_else(
        || {
            let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
            if runs.len() > 1 { at_once(runs.len(), aio::testing::free_cpus(), cpus, watched) } else { 1 }
        },
        |(n, _)| n.min(runs.len()),
    );
    if at_once > 1 {
        let by = jobs.map_or("--jobs 1: one by one".into(), |(n, by)| format!("{by} {n}"));
        eprintln!(
            "ax test: {} test targets, {at_once} at a time ({by}): each one's output shows when it ends",
            runs.len()
        );
    }
    let any_quiet =
        pkg.dirs.iter().any(|d| ["src", "tests"].iter().any(|s| any_rust(&d.join(s), &|t| t.contains("mod quiet"))));
    let (runs, alone) = if any_quiet { quiet_last(runs) } else { (runs, vec![]) };
    let (mut bad, mut out) = side_by_side(&runs, at_once, &env);
    if !alone.is_empty() {
        let (b, o) = side_by_side(&alone, 1, &env);
        bad.extend(b);
        out.push_str(&o);
    }
    if bad.is_empty() {
        let bins: Vec<&Path> =
            runs.iter().filter_map(|r| r.argv.first()).map(Path::new).filter(|p| p.is_absolute()).collect();
        drop_older(&bins);
    }
    match (bad.is_empty(), ran(&out)) {
        (false, _) => Err(format!("{name}: tests failed: {}", bad.join(", "))),
        (true, 0) if pass.contains(&"--list") => Ok(format!("{name}: listed")),
        (true, 0) => Err(match filter {
            Some(f) => format!("{name}: no test matches `{f}` (in {})", all.join(", ")),
            None => format!("{name}: no test ran (in {}): add a #[test] to src/lib.rs", all.join(", ")),
        }),
        (true, n) => Ok(format!("{name}: {n} test{} passed", if n == 1 { "" } else { "s" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::serde_json::json;

    #[test]
    fn older_builds_of_the_binary_that_ran_go_once_spare_and_nothing_else() {
        use std::time::{Duration, SystemTime};
        let now = SystemTime::now();
        let (old, fresh) = (now - SPARE - Duration::from_secs(1), now - SPARE + Duration::from_secs(60));
        let there: Vec<(String, SystemTime)> = [
            ("ui-0000000000000001", now),
            ("ui-0000000000000001.d", now),
            ("ui-00000000000000aa", old),
            ("ui-00000000000000aa.d", old),
            ("ui-00000000000000bb", fresh),
            ("ui_more-00000000000000cc", old),
            ("ui-notahash", old),
            ("libui-00000000000000dd.rlib", old),
        ]
        .iter()
        .map(|(f, t)| (f.to_string(), *t))
        .collect();
        let got = older(Path::new("/t/desktop-dev/deps/ui-0000000000000001"), &there, now);
        assert_eq!(got, ["ui-00000000000000aa", "ui-00000000000000aa.d"], "the ran one, a fresh one, others' kept");
        assert!(older(Path::new("/t/deps/ui"), &there, now).is_empty(), "no cargo hash: nothing");
    }

    /// In both of cargo's layouts: a library, a launcher and the app
    /// of one name (and another app's `tests/ui.rs`) are no older builds of
    /// each other; the same target built with a feature is.
    #[test]
    fn only_another_build_of_the_same_test_target_is_older() {
        let hashes = ["0000000000000001", "0000000000000002", "0000000000000003", "0000000000000004"];
        let kinds = ["test-lib-app", "test-bin-app", "bin-app", "test-lib-app"];
        let long_ago = std::time::SystemTime::now() - SPARE * 2;
        let write = |p: &Path| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
            std::fs::File::options().write(true).open(p).unwrap().set_modified(long_ago).unwrap();
        };
        let left = |paths: &[std::path::PathBuf]| paths.iter().map(|p| p.exists()).collect::<Vec<_>>();

        let d = tempfile::tempdir().unwrap();
        let unit = |h: &str| d.path().join("build/app").join(h);
        let bins: Vec<_> = hashes.iter().map(|h| unit(h).join(format!("out/app-{h}"))).collect();
        for ((h, k), b) in hashes.iter().zip(kinds).zip(&bins) {
            write(b);
            write(&unit(h).join(format!("fingerprint/{k}.json")));
        }
        drop_older(&[&bins[0], &bins[1]]);
        assert_eq!(left(&bins), [true, true, true, false], "cargo's newer layout");

        let deps = |f: &str| d.path().join("deps").join(f);
        let mut bins: Vec<_> = hashes.iter().map(|h| deps(&format!("app-{h}"))).collect();
        bins.extend(["ui-0000000000000005", "ui-0000000000000006"].map(deps));
        let prints = hashes.iter().zip(kinds).map(|(h, k)| (format!("app-{h}"), k)).chain([
            ("app-0000000000000005".to_string(), "test-integration-test-ui"),
            ("other-app-0000000000000006".to_string(), "test-integration-test-ui"),
        ]);
        prints.for_each(|(p, k)| write(&d.path().join(".fingerprint").join(p).join(format!("{k}.json"))));
        bins.iter().for_each(|b| write(b));
        drop_older(&[&bins[0], &bins[1], &bins[4]]);
        assert_eq!(left(&bins), [true, true, true, false, true, true], "deps/");
    }

    #[test]
    fn many_binaries_names_the_packages_past_the_bound() {
        let t = |kind: &str, name: &str| json!({ "kind": [kind], "name": name });
        let tests = |n: usize| (0..n).map(|i| t("test", &format!("t{i}"))).chain([t("lib", "l")]).collect::<Vec<_>>();
        let meta = json!({ "packages": [
            { "name": "big", "targets": tests(crate::lint::TEST_BINARIES + 1) },
            { "name": "small", "targets": tests(crate::lint::TEST_BINARIES) },
            { "name": "other", "targets": tests(9) },
        ]});
        let got = many_binaries(&meta, &["big".into(), "small".into()]);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0.as_str(), got[0].1.len()), ("big", crate::lint::TEST_BINARIES + 1));
    }

    #[test]
    fn a_video_builds_aios_painter_in_under_the_apps_name_for_it() {
        let pkg = json!({ "dependencies": [
            { "name": "serde" },
            { "name": "aio-rs", "rename": "aio" },
        ]});
        assert_eq!(aio_dep(&pkg).as_deref(), Some("aio"));
        assert_eq!(aio_dep(&json!({ "dependencies": [{ "name": "aio-rs" }] })).as_deref(), Some("aio-rs"));
        assert_eq!(aio_dep(&json!({ "dependencies": [] })), None);
        let todo = ["todo-app".to_string(), "todo".into()];
        assert_eq!(args(&todo[1..], "aio", None, false), ["test", "-p", "todo"]);
        assert_eq!(mutants_args(&todo), ["mutants", "--package", "todo-app", "--package", "todo"]);
        assert!(mutants_said("todo", Some(0)).is_ok());
        assert!(mutants_said("todo", Some(2)).unwrap_err().contains("no test noticed"));
        assert!(mutants_said("todo", Some(4)).unwrap_err().contains("with nothing broken"), "not a missed break");
        assert!(!mutants_said("todo", None).unwrap_err().contains("no test noticed"), "killed: no verdict");
        assert_eq!(
            args(&todo, "aio", Some("adds"), true),
            ["test", "-p", "todo-app", "-p", "todo", "--features", "aio/video", "adds"]
        );
        assert_eq!(tail(Some("adds"), &["--nocapture"]), ["adds", "--", "--nocapture"]);
        assert_eq!(tail(None, &["--test-threads", "1"]), ["--", "--test-threads", "1"]);
        assert!(tail(None, &[]).is_empty());
        assert!(run("x", None, &[], None, (Some("0"), None, None)).unwrap_err().contains("--pace 0"));
        assert!(
            run("x", None, &[], None, (None, Some("sepia"), None))
                .unwrap_err()
                .contains("--video-scheme sepia: light or dark")
        );
        assert_eq!(
            run("x", None, &[], None, (None, None, Some("0"))).unwrap_err(),
            "--jobs 0: how many at once, 1 or more"
        );
    }

    /// Each target `cargo test` runs, by itself: the libraries (and their
    /// doc tests), binaries, integration tests; not a build script, nor an
    /// example or a bench that isn't a test.
    #[test]
    fn each_test_target_runs_by_itself() {
        let t = |kind: &str, name: &str, test: bool| json!({ "kind": [kind], "name": name, "test": test, "doctest": kind == "lib", "src_path": format!("/w/{name}/src/lib.rs") });
        let meta = json!({ "packages": [
            { "name": "notes", "targets": [t("lib", "notes", true), t("test", "ui", true), t("custom-build", "build-script-build", false), t("example", "demo", false), t("bench", "speed", false)] },
            { "name": "notes-app", "targets": [t("bin", "notes-app", true)] },
            { "name": "other", "targets": [t("lib", "other", true)] },
        ]});
        let got = targets(&meta, &["notes-app".into(), "notes".into()], &|_| true);
        let want: Vec<Vec<&str>> = vec![vec!["--lib"], vec!["--doc"], vec!["--test", "ui"], vec!["--bin", "notes-app"]];
        assert_eq!(got, want);
        // A library whose source has no doc test: rustdoc isn't run for nothing.
        let got = targets(&meta, &["notes".into()], &|lib| lib != Path::new("/w/notes/src/lib.rs"));
        assert_eq!(got, [vec!["--lib"], vec!["--test", "ui"]]);
    }

    #[test]
    fn a_binary_cargo_would_run_is_run_as_it_would() {
        let run = json!({ "argv": ["/t/notes-1", "adds", "--list"], "dir": "/w/notes", "env": [["CARGO_PKG_NAME", "notes"]] });
        let noted = format!("{NOTED}{run}\n{NOTED}{run}\nother\n");
        let said = "    Finished `test` profile\n     Running unittests src/lib.rs (/t/notes-1)\n";
        let got = noted_runs(&noted, said);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].title, "     Running unittests src/lib.rs (/t/notes-1)");
        assert_eq!((&got[0].argv[..], got[1].title.as_str()), (&["/t/notes-1".to_string(), "adds".into()][..], ""));
        assert_eq!(got[0].env, [("CARGO_PKG_NAME".to_string(), "notes".to_string())]);
    }

    #[test]
    fn tests_in_a_module_quiet_run_last_one_at_a_time() {
        let list =
            "quiet::fast: test\nui::quiet::paints: test\nui::quietly: test\nadds: test\n\n4 tests, 0 benchmarks\n";
        assert_eq!(quiet_tests(list), ["quiet::fast", "ui::quiet::paints"]);
        // One the skip takes too runs with them, and alone it is no quiet test.
        assert_eq!(quiet_tests("unquiet::x: test\nquiet::a: test\n"), ["unquiet::x", "quiet::a"]);
        assert!(quiet_tests("unquiet::x: test\n").is_empty());
        let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let given =
            words("quiet::a --exact --skip b --color always --test-threads 4 --format=pretty -Z unstable-options -q");
        assert_eq!(own_flags(&given), words("--color always --format=pretty -Z unstable-options -q"));
        // A real test binary: this one, which has none.
        let me = std::env::current_exe().unwrap().display().to_string();
        let run = |argv: Vec<String>| Run { title: "t".into(), argv, dir: ".".into(), env: vec![] };
        let (first, last) = quiet_last(vec![run(vec![me.clone()]), run(vec!["cargo".into()])]);
        assert_eq!((first.len(), last.len()), (2, 0));
        assert_eq!(first[0].argv, [me]);
        #[cfg(unix)]
        {
            let d = tempfile::tempdir().unwrap();
            let sh = d.path().join("t-1");
            crate::platform::test_program(&sh, "#!/bin/sh\necho 'quiet::a: test'\necho 'b: test'\n");
            let sh = sh.display().to_string();
            let (first, last) = quiet_last(vec![run(vec![sh.clone(), "a".into(), "--nocapture".into()])]);
            assert_eq!(first[0].argv, [&sh, "a", "--nocapture", "--skip", "quiet::"]);
            assert_eq!(last[0].argv, [&sh, "quiet::a", "--nocapture", "--exact", "--test-threads=1"]);
            let (first, last) = quiet_last(vec![run(vec![sh.clone(), "quiet::a".into(), "--exact".into()])]);
            assert_eq!(first[0].argv, [&sh, "quiet::a", "--exact", "--skip", "quiet::a"]);
            assert_eq!(last[0].argv, [&sh, "quiet::a", "--exact", "--test-threads=1"], "--exact once");
        }
    }

    #[test]
    fn binaries_run_side_by_side_where_cpus_are_free_unless_the_output_is_watched() {
        assert_eq!(at_once(14, 8, 8, false), 4);
        assert_eq!(at_once(2, 32, 32, false), 2, "no more than there are");
        assert_eq!(at_once(14, 1, 8, false), 2, "a busy machine");
        assert_eq!(at_once(14, 1, 2, false), 1);
        assert_eq!(at_once(14, 32, 32, true), 1, "a video, --nocapture: as it comes");
    }

    /// Really side by side: each of two waits for what the other does. And
    /// each runs in its folder with its variables, a failure told and counted.
    #[cfg(unix)]
    #[test]
    fn runs_side_by_side_meet_and_one_that_fails_fails_all() {
        let d = tempfile::tempdir().unwrap();
        let sh = |script: &str| Run {
            title: String::new(),
            argv: ["sh", "-c", script].map(String::from).to_vec(),
            dir: d.path().into(),
            env: vec![("WHO".into(), "cargo's".into())],
        };
        let meet = |mine: &str, other: &str| {
            sh(&format!(
                "touch {mine}; n=0; until [ -e {other} ]; do n=$((n+1)); [ $n -gt 600 ] && exit 1; sleep 0.05; done; echo $WHO $EXTRA"
            ))
        };
        let env = [("EXTRA", "ax's".to_string())];
        let (bad, said) = side_by_side(&[meet("a", "b"), meet("b", "a")], 2, &env);
        assert!(bad.is_empty(), "they never met");
        assert_eq!(said, "cargo's ax's\ncargo's ax's\n");
        for jobs in [1, 2] {
            let one = Run { title: "     Running tests/one.rs (/t/one-1)".into(), ..sh("echo one; exit 3") };
            let (bad, said) = side_by_side(&[one, sh("echo two")], jobs, &[]);
            assert_eq!(bad, ["tests/one.rs"]);
            assert!(said.contains("one") && said.contains("two"), "{jobs}: the rest still run");
        }
    }

    #[test]
    fn only_source_that_may_hold_a_doc_test_runs_rustdoc() {
        assert!(!may_doctest("/// Adds one.\nfn add() {}\n#[doc(hidden)]\npub mod x {}\n"));
        assert!(may_doctest("/// ```\n/// assert!(true);\n/// ```\nfn f() {}\n"));
        assert!(may_doctest("#![doc = include_str!(\"../README.md\")]\n"));
        assert!(may_doctest("#[doc=concat!(\"x\")]\n"));
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src/ui")).unwrap();
        std::fs::write(d.path().join("src/lib.rs"), "mod ui;\n").unwrap();
        std::fs::write(d.path().join("src/ui/mod.rs"), "//! UI.\n").unwrap();
        assert!(!has_docs(&d.path().join("src/lib.rs")));
        std::fs::write(d.path().join("src/ui/mod.rs"), "/// ```\n/// x();\n/// ```\n").unwrap();
        assert!(has_docs(&d.path().join("src/lib.rs")), "found in a module's folder");
    }

    #[test]
    fn the_launcher_and_the_library_are_tested_and_a_run_of_no_test_is_none() {
        let meta = json!({ "packages": [
            { "name": "notes-app", "manifest_path": "/w/notes/app/Cargo.toml" },
            { "name": "notes", "manifest_path": "/w/notes/Cargo.toml" },
            { "name": "other", "manifest_path": "/w/other/Cargo.toml" },
        ]});
        let dirs = ["/w/notes/app".into(), "/w/notes".into()];
        assert_eq!(packages(&meta, &dirs), ["notes-app", "notes"]);
        let none = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; \
                    finished in 0.00s\n";
        assert_eq!(ran(none), 0, "the launcher's main.rs alone: nothing tested");
        let two = format!(
            "{none}running 2 tests\ntest tests::a ... ok\n\ntest result: FAILED. 1 passed; 1 failed; 3 ignored; \
             0 measured; 0 filtered out; finished in 0.01s\n"
        );
        assert_eq!(ran(&two), 2, "ignored tests didn't run");
    }
}
