//! The app's build steps, run in the app's dir before a build so what
//! `include_str!` embeds is fresh: its CSS toolchain (`[build] css`, aio's
//! `build.css`: Tailwind, Sass or a script) before every build, and each
//! `[build.islands.<name>]` (an island's bundle) while its file is older
//! than what it watches. Every verb that builds runs them, through
//! [`before`]: `ax start`, `restart`, `watch`, `dev`, `build` and `test`.
//! They fail loud: a step that did not run would ship yesterday's file with
//! every check green. A build stops on it; `ax dev` says so and keeps the
//! running app.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Instant, SystemTime};

/// Run `argv` in `dir` for step `key` (`css`, `islands.chart`): what it
/// did, or why it failed (its output).
pub fn run(argv: &[String], dir: &Path, key: &str) -> Result<String, String> {
    let command = argv.join(" ");
    let started = Instant::now();
    let out = output(argv, dir).map_err(|e| format!("[build] {key} could not run `{command}`: {e}"))?;
    let ms = started.elapsed().as_millis();
    if !out.status.success() {
        return Err(format!("[build] {key} `{command}` failed ({}):\n{}", out.status, said(&out)));
    }
    Ok(format!("{key}: `{command}` ({ms} ms)"))
}

/// What a command wrote, its errors first.
pub fn said(out: &Output) -> String {
    (String::from_utf8_lossy(&out.stderr) + String::from_utf8_lossy(&out.stdout)).trim().to_string()
}

/// `argv` run in `dir` to its end.
pub fn output(argv: &[String], dir: &Path) -> std::io::Result<Output> {
    let spawn = |program: &str| Command::new(program).args(&argv[1..]).current_dir(dir).output();
    match spawn(&argv[0]) {
        // Windows finds a bare name only as an `.exe`: npm's tools (`npx`,
        // `tailwindcss`) are `.cmd` scripts.
        Err(e)
            if cfg!(windows)
                && e.kind() == std::io::ErrorKind::NotFound
                && Path::new(&argv[0]).extension().is_none() =>
        {
            spawn(&format!("{}.cmd", argv[0])).map_err(|_| e)
        }
        r => r,
    }
}

/// What runs before `ax <verb>` builds `pkg`: [`step`] in the app's
/// folder, each step said. Whether one ran; none for a package with no
/// aio.toml (a library of views).
pub fn before(pkg: &crate::dev::Pkg, verb: &str) -> Result<bool, String> {
    if crate::build::toml_of(pkg).is_err() {
        return Ok(false);
    }
    let (_, cfg) = crate::build::app_of(pkg)?;
    let did = step(&cfg, &crate::build::app_dir(pkg)?)?;
    did.iter().for_each(|d| eprintln!("ax {verb}: {d}"));
    Ok(!did.is_empty())
}

/// The app's steps that ran, in order: its CSS step, then [`islands`].
fn step(cfg: &aio::config::Config, dir: &Path) -> Result<Vec<String>, String> {
    let css = cfg.build.css.as_ref().map(|c| run(&c.0, dir, "css")).transpose()?;
    let hint = cfg.build.css.as_ref().filter(|c| bundles_js(&c.0)).map(|_| ISLANDS_HINT.to_string());
    Ok(css.into_iter().chain(hint).chain(islands(cfg, dir)?).collect())
}

/// Said when `[build] css` is seen to bundle a script.
const ISLANDS_HINT: &str = "css: this step bundles JavaScript; an island's bundle has its own step,      [build.islands.<name>] (run, out, watch), which runs only when its sources changed and checks that it wrote its file";

/// Does a `[build] css` command bundle a script, as far as its words show
/// (pure): a JS bundler by name, or an output file that is a script?
fn bundles_js(argv: &[String]) -> bool {
    argv.iter().any(|a| {
        let a = a.to_ascii_lowercase();
        let tool = Path::new(&a).file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        ["esbuild", "rollup", "webpack", "parcel"].contains(&tool)
            || (a.starts_with("--out") && [".js", ".mjs", ".cjs"].iter().any(|e| a.ends_with(e)))
    })
}

/// Each island whose file is stale, made again: what ran.
fn islands(cfg: &aio::config::Config, dir: &Path) -> Result<Vec<String>, String> {
    let mut did = vec![];
    for (name, i) in &cfg.build.islands {
        let (out, watch) = (dir.join(&i.out), i.watch.iter().map(|w| dir.join(w)).collect::<Vec<_>>());
        if !stale(mtime(&out), newest(&watch), watch.is_empty()) {
            continue;
        }
        let began = SystemTime::now();
        did.push(run(&i.run, dir, &format!("islands.{name}"))?);
        // Written by this run (its time, or one a tool kept from a newer input).
        if mtime(&out).is_none_or(|t| t < began && stale(Some(t), newest(&watch), false)) {
            return Err(format!(
                "[build] islands.{name} `{}` ran but did not write {}",
                i.run.join(" "),
                i.out.display()
            ));
        }
    }
    Ok(did)
}

/// Whether a file last written `out` (`None`: missing) is to be made again:
/// missing, older than the newest file it watches, or watching nothing
/// (`always`) (pure).
fn stale(out: Option<SystemTime>, newest: Option<SystemTime>, always: bool) -> bool {
    match (out, newest) {
        (None, _) => true,
        _ if always => true,
        (Some(o), Some(n)) => n > o,
        (Some(_), None) => false,
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// When a file under `paths` (files, or folders walked) last changed.
fn newest(paths: &[PathBuf]) -> Option<SystemTime> {
    paths.iter().filter_map(|p| walk(p)).max()
}

/// [`newest`] of one path. A link to a folder in a folder is passed by: a
/// package manager's links back up the tree would never end.
fn walk(p: &Path) -> Option<SystemTime> {
    let Ok(rd) = std::fs::read_dir(p) else { return mtime(p) };
    rd.flatten()
        .filter_map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => walk(&e.path()),
            _ => std::fs::metadata(e.path()).ok().filter(|m| !m.is_dir()).and_then(|m| m.modified().ok()),
        })
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_css_step_that_bundles_a_script_is_pointed_at_build_islands() {
        assert!(bundles_js(&argv(&["esbuild", "web/game.js", "--bundle", "--outfile=assets/game.js"])));
        assert!(bundles_js(&argv(&["npx", "rollup", "-c"])));
        assert!(bundles_js(&argv(&["node_modules/.bin/esbuild.cmd", "x.ts"])));
        assert!(bundles_js(&argv(&["bun", "build", "web/x.ts", "--outfile=assets/x.mjs"])));
        assert!(!bundles_js(&argv(&["tailwindcss", "-i", "src/in.css", "-o", "assets/app.css"])));
        assert!(!bundles_js(&argv(&["sass", "styles.scss", "assets/app.css"])));
        assert!(!bundles_js(&argv(&["npm", "run", "css"])));
    }

    #[test]
    fn absent_means_nothing_runs() {
        let cfg = aio::config::Config::parse("[app]\nid = \"t\"").unwrap();
        assert_eq!(step(&cfg, Path::new("/nowhere")), Ok(vec![]));
    }

    #[test]
    fn a_missing_command_names_the_command_and_the_reason() {
        let e = run(&argv(&["aio-no-such-css-tool", "-o", "x.css"]), &std::env::temp_dir(), "css").unwrap_err();
        assert!(e.starts_with("[build] css could not run `aio-no-such-css-tool -o x.css`: "), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn a_bare_name_runs_an_npm_style_cmd_script() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("tool.cmd"), "@echo ran %1> out.txt\r\n").unwrap();
        let tool = d.path().join("tool").display().to_string();
        run(&argv(&[&tool, "x"]), d.path(), "css").unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("out.txt")).unwrap().trim(), "ran x");
    }

    #[test]
    fn a_file_is_made_again_when_missing_older_than_an_input_or_watching_nothing() {
        let t = |s| Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
        assert!(stale(None, t(1), false), "missing");
        assert!(stale(t(1), t(2), false), "an input changed since");
        assert!(!stale(t(2), t(1), false) && !stale(t(2), t(2), false), "fresh");
        assert!(!stale(t(2), None, false), "no input there");
        assert!(stale(t(2), None, true) && stale(t(2), t(1), true), "watching nothing: every build");
    }

    #[cfg(unix)]
    #[test]
    fn an_island_is_made_while_stale_and_one_that_writes_nothing_fails() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("web/src")).unwrap();
        std::fs::write(d.path().join("web/src/a.js"), "1").unwrap();
        // A link back up the tree is not walked into (npm's workspaces make them).
        std::os::unix::fs::symlink(d.path(), d.path().join("web/src/up")).unwrap();
        let toml = |run: &str| {
            format!("[app]\nid = \"t\"\n[build.islands.chart]\nrun = {run}\nout = \"chart.js\"\nwatch = [\"web\"]")
        };
        let cfg = aio::config::Config::parse(&toml(r#"["sh", "-c", "cat web/src/a.js >> chart.js"]"#)).unwrap();
        let did = islands(&cfg, d.path()).unwrap();
        assert!(did.len() == 1 && did[0].starts_with("islands.chart: `sh -c cat web/src/a.js >> chart.js` ("));
        assert_eq!(step(&cfg, d.path()).unwrap(), Vec::<String>::new(), "fresh: not run");
        let out = std::fs::File::options().write(true).open(d.path().join("chart.js")).unwrap();
        out.set_modified(SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
        assert_eq!(islands(&cfg, d.path()).unwrap().len(), 1, "an input changed since");
        assert_eq!(std::fs::read_to_string(d.path().join("chart.js")).unwrap(), "11");
        let lazy = aio::config::Config::parse(&toml(r#"["sh", "-c", "true"]"#)).unwrap();
        std::fs::remove_file(d.path().join("chart.js")).unwrap();
        let e = islands(&lazy, d.path()).unwrap_err();
        assert_eq!(e, "[build] islands.chart `sh -c true` ran but did not write chart.js");
    }

    #[cfg(unix)]
    #[test]
    fn a_step_runs_in_the_apps_dir_and_a_failing_one_fails_with_its_output() {
        let d = tempfile::tempdir().unwrap();
        let ok = run(&argv(&["sh", "-c", "printf 'a{}' > style.css"]), d.path(), "css").unwrap();
        assert!(ok.starts_with("css: `sh -c printf 'a{}' > style.css` ("), "{ok}");
        assert_eq!(std::fs::read_to_string(d.path().join("style.css")).unwrap(), "a{}");
        let e = run(&argv(&["sh", "-c", "echo 'unknown class' >&2; exit 3"]), d.path(), "css").unwrap_err();
        assert!(e.contains("failed (exit status: 3)") && e.ends_with("unknown class"), "{e}");
    }
}
