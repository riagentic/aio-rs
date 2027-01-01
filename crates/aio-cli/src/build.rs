//! `ax build <app>`: an installable app for this OS (or Windows, cross-built
//! with `--windows`; other platforms with `[build] platforms`, `platform`). On Linux a release build is packed as
//! `dist/<id>-<version>-linux-<arch>.tar.gz` with the binary, its icon and
//! two scripts: `install.sh` puts it in `~/.local/bin` and the app menu (no
//! root), `uninstall.sh` takes that away again and keeps the user's data;
//! macOS and Windows bundles are in `bundle`. The shared runtime is not
//! inside: the app fetches it once per machine. What to make is the app's
//! `[build] targets` (`fleet`). With `--smoke`, a Linux bundle is then
//! started and stopped as a user would (`smoke`).
use crate::dev::Pkg;
use crate::fleet::{Kind, Planned};
use crate::platform::Platform;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What the package says about the app it builds.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub version: String,
    /// `assets/icon.png` beside its `aio.toml`, if there is one.
    pub icon: Option<PathBuf>,
    /// `[app] schemes`: the URL schemes an install registers for it.
    pub schemes: Vec<String>,
}

/// The app's `aio.toml`: the one `aio::config!()` builds in, the nearest
/// from its launcher's folder up (`aio_config::config::find`).
pub fn toml_of(pkg: &Pkg) -> Result<PathBuf, String> {
    let bin = pkg.dirs.first().ok_or("no app folder")?;
    aio_config::config::find(bin).ok_or_else(|| format!("no aio.toml in {} or above it", bin.display()))
}

/// `--out`: where this run's builds go, over `[build] out`.
static OUT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Build into `d` this run (`ax build --out`, `ax release --out`).
pub fn ask_out(d: &str) -> Result<(), String> {
    let d = std::path::absolute(d).map_err(|e| format!("--out {d}: {e}"))?;
    OUT.set(d).map_err(|_| "--out given twice".to_string())
}

/// Where app `cfg`'s builds go in workspace `root` (aio's `build.out`):
/// `--out`, else `[build] out` (relative to `root`), else `root/dist`.
pub fn dist(root: &Path, cfg: &aio::config::Config) -> PathBuf {
    out_in(root, OUT.get().map(PathBuf::as_path), cfg.build.out.as_deref())
}

fn out_in(root: &Path, asked: Option<&Path>, out: Option<&str>) -> PathBuf {
    asked.map_or_else(|| root.join(out.unwrap_or("dist")), Path::to_path_buf)
}

/// App `name`'s output folder ([`dist`]), from the workspace's metadata.
pub fn dist_of(meta: &serde_json::Value, name: &str) -> Result<PathBuf, String> {
    let root = meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?;
    Ok(dist(Path::new(root), &app_of(&crate::dev::locate(meta, name)?)?.1))
}

/// The app's dir: the folder of its `aio.toml`.
pub fn app_dir(pkg: &Pkg) -> Result<PathBuf, String> {
    Ok(toml_of(pkg)?.parent().ok_or("aio.toml without a folder")?.to_path_buf())
}

/// The app behind `pkg` and its `aio.toml`.
pub fn app_of(pkg: &Pkg) -> Result<(App, aio::config::Config), String> {
    let file = toml_of(pkg)?;
    let dir = app_dir(pkg)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let cfg = aio::config::Config::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let icon = Some(dir.join("assets/icon.png")).filter(|p| p.exists());
    let version = crate::version::of(cfg.app.version.as_deref(), &pkg.version, &pkg.dirs)?;
    let schemes = cfg.app.schemes.clone();
    // `[app] name` is optional: every package names the app, by its id then.
    let name = Some(&cfg.app.name).filter(|n| !n.trim().is_empty()).unwrap_or(&cfg.app.id).clone();
    Ok((App { id: cfg.app.id.clone(), name, version, icon, schemes }, cfg))
}

/// The menu entry, written by `install.sh` with the installed binary's path.
/// `StartupWMClass` is the app id: the window class aio gives it. `%U`:
/// the files and links "Open with" hands it, as its arguments; `MimeType`:
/// the links to its `[app] schemes` are its own (`x-scheme-handler`).
pub fn desktop_entry(app: &App, exec: &str) -> String {
    let icon = if app.icon.is_some() { format!("Icon={}\n", app.id) } else { String::new() };
    let mime: String = app.schemes.iter().map(|s| format!("x-scheme-handler/{s};")).collect();
    let mime = if mime.is_empty() { mime } else { format!("MimeType={mime}\n") };
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=\"{exec}\" %U\n{icon}{mime}StartupWMClass={}\nTerminal=false\nCategories=Utility;\n",
        app.name.replace('\n', " "),
        app.id
    )
}

/// The shell lines that make `<id>.desktop` the handler of each of the
/// app's schemes for this user (`xdg-mime default`: `mimeapps.list`).
fn scheme_handlers(app: &App) -> String {
    let set: String = app
        .schemes
        .iter()
        .map(|s| format!("  xdg-mime default {}.desktop x-scheme-handler/{s} || true\n", app.id))
        .collect();
    match set.is_empty() {
        true => set,
        // xdg-mime fails where the config home isn't made yet (a new account).
        false => format!(
            "if command -v xdg-mime >/dev/null 2>&1; then\n  mkdir -p \"${{XDG_CONFIG_HOME:-$HOME/.config}}\"\n{set}fi\n"
        ),
    }
}

/// `mimeapps.list`'s text (`list`) without the lines that make `<id>.desktop`
/// a scheme's handler (pure): what an uninstall leaves. `None`: none there.
pub fn unregistered(list: &str, id: &str) -> Option<String> {
    let ours = |l: &str| {
        l.strip_prefix("x-scheme-handler/")
            .and_then(|l| l.split_once('='))
            .is_some_and(|(_, h)| h.trim_end().trim_end_matches(';') == format!("{id}.desktop"))
    };
    let kept: Vec<&str> = list.lines().filter(|l| !ours(l)).collect();
    (kept.len() < list.lines().count()).then(|| kept.iter().map(|l| format!("{l}\n")).collect())
}

/// `s` on one line, single-quoted for a POSIX shell (pure): said as written, never run.
fn sh_quoted(s: &str) -> String {
    format!("'{}'", s.replace('\n', " ").replace('\'', r"'\''"))
}

/// The scripts' lines setting `aio` and `cache` to aio-rt's tool and cache
/// homes as `aio::paths` finds them: macOS's `Library`, else XDG's (where
/// `ax installed`, `ax remove` and the app's updates look).
const HOMES: &str = "case \"$(uname -s)\" in\n\
    Darwin) aio=\"$HOME/Library/Application Support/aio-rt\"; cache=\"$HOME/Library/Caches/aio-rt\" ;;\n\
    *) aio=\"${XDG_DATA_HOME:-$HOME/.local/share}/aio-rt\"; cache=\"${XDG_CACHE_HOME:-$HOME/.cache}/aio-rt\" ;;\n\
    esac\n";

/// `install.sh`: for this user only, into aio-rt's tool home ([`HOMES`]).
/// The bundle goes whole in `install/<id>/versions/<version>/` (as an update stages
/// one, so the first update can be a patch from it) with `current` pointing at it
/// (how updates swap versions), `~/.local/bin/<id>` through `current`,
/// and `installed.json` saying what and from where (`bundle`: its name).
/// `menu`: and in the app menu, with its icon (a CLI is not). POSIX `sh`:
/// Linux and macOS.
pub fn install_sh(app: &App, bundle: &str, menu: bool) -> String {
    let (id, v) = (&app.id, &app.version);
    // The menu entry is a here-document: `$bin` in it is expanded, the name never.
    let unexpanded = app.name.replace('\\', "\\\\").replace('$', "\\$").replace('`', "\\`");
    let entry = desktop_entry(&App { name: unexpanded, ..app.clone() }, &format!("$bin/{id}"));
    let icon = if app.icon.is_some() {
        format!(
            "mkdir -p \"$data/icons/hicolor/256x256/apps\"\ninstall -m 0644 \"$here/{id}.png\" \"$data/icons/hicolor/256x256/apps/{id}.png\"\n"
        )
    } else {
        String::new()
    };
    let (menu, said) = match menu {
        true => (
            format!(
                "mkdir -p \"$data/applications\"\n{icon}cat > \"$data/applications/{id}.desktop\" <<EOF\n{}EOF\n\
                 if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database \"$data/applications\" || true; fi\n{}",
                entry,
                scheme_handlers(app)
            ),
            ", and in the app menu",
        ),
        false => (String::new(), ""),
    };
    format!(
        "#!/bin/sh\n# Install {id} for this user (no root needed).\nset -eu\nhere=$(cd \"$(dirname \"$0\")\" && pwd)\n\
         bin=\"${{XDG_BIN_HOME:-$HOME/.local/bin}}\"\ndata=\"${{XDG_DATA_HOME:-$HOME/.local/share}}\"\n\
         {HOMES}home=\"${{AIORT_INSTALL_ROOT:-$aio/install}}/{id}\"\n\
         mkdir -p \"$bin\" \"$home/versions/{v}\"\n\
         to=$(cd \"$home/versions/{v}\" && pwd)\n\
         if [ \"$here\" != \"$to\" ]; then rm -rf \"$to.new\"; mkdir -p \"$to.new\"; cp -R \"$here/.\" \"$to.new/\"; \
         rm -rf \"$to\"; mv \"$to.new\" \"$to\"; fi\n\
         chmod 0755 \"$to/{id}\"\n\
         rm -f \"$home/pending.json\" \"$home/first-boot\" \"$home/update-failed\"\n\
         ln -sfn \"versions/{v}\" \"$home/current\"\n\
         ln -sfn \"$home/current/{id}\" \"$bin/{id}\"\n\
         printf '{{\"id\":\"{id}\",\"version\":\"{v}\",\"source\":\"{bundle}.tar.gz\",\"installedAt\":\"%s\"}}\\n' \"$(date -u +%Y-%m-%dT%H:%M:%SZ)\" > \"$home/installed.json\"\n\
         {menu}\
         printf '%s\\n' {name}\" {v} is installed: $bin/{id}{said}.\"\n",
        name = sh_quoted(&app.name),
    )
}

/// `uninstall.sh`: the app, its versions, menu entry, icon and cache (what
/// it makes again) go; its data (`AIORT_APPS_DIR`, else aio-rt's `apps/`)
/// stays unless `--data` is given. A window app (`menu`) first runs its own
/// `--uninstall`, which takes from the shared runtime store what no other
/// installed app names.
pub fn uninstall_sh(app: &App, menu: bool) -> String {
    let id = &app.id;
    let store = match menu {
        true => format!(
            "inst=\"${{AIORT_INSTALL_ROOT:-$aio/install}}/{id}\"\n\
             if [ -x \"$inst/current/{id}\" ]; then \"$inst/current/{id}\" --uninstall || true; fi\n"
        ),
        false => String::new(),
    };
    format!(
        "#!/bin/sh\n# Remove {id} for this user. Its data stays, unless --data (ax backup can save it first).\nset -eu\n\
         bin=\"${{XDG_BIN_HOME:-$HOME/.local/bin}}\"\ndata=\"${{XDG_DATA_HOME:-$HOME/.local/share}}\"\n\
         {HOMES}apps=\"${{AIORT_APPS_DIR:-$aio/apps}}\"\n\
         {store}\
         rm -f \"$bin/{id}\" \"$data/applications/{id}.desktop\" \"$data/icons/hicolor/256x256/apps/{id}.png\" \\\n\
         \x20 \"${{XDG_CONFIG_HOME:-$HOME/.config}}/autostart/{id}.desktop\"\n\
         list=\"${{XDG_CONFIG_HOME:-$HOME/.config}}/mimeapps.list\"\n\
         ours='^x-scheme-handler/[^=]*={id_re}\\.desktop;\\{{0,1\\}}$'\n\
         if [ -f \"$list\" ] && grep -q \"$ours\" \"$list\"; then grep -v \"$ours\" \"$list\" > \"$list.aio-rt\" || true; cat \"$list.aio-rt\" > \"$list\"; rm -f \"$list.aio-rt\"; fi\n\
         if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database \"$data/applications\" || true; fi\n\
         rm -rf \"${{AIORT_INSTALL_ROOT:-$aio/install}}/{id}\" \"$cache/{id}\"\n\
         if [ \"${{1:-}}\" = \"--data\" ]; then\n\
         \x20 rm -rf \"$apps/{id}\"\n\
         \x20 printf '%s\\n' {name}\" and its data are removed.\"\n\
         else\n\
         \x20 printf '%s\\n' {name}\" is removed. Its data is still in $apps/{id} (uninstall.sh --data removes it).\"\n\
         fi\n",
        name = sh_quoted(&app.name),
        id_re = id.replace('.', "\\."),
    )
}

/// A desktop app's usual size in MB, and an APK's: core + `kit`, the shared
/// runtime not counted. Past it the build says so; only the app's own
/// `budget_mb` fails it.
pub const USUAL_MB: u64 = 10;
/// A server's (no window, no `kit`): the service template with `[updates]`
/// measures 7.01 MB on Linux (2026-12-13, scripts/update-proof), plus the
/// size gate's 5% headroom (scripts/dx-metrics `STEADY`), to the next whole MB.
pub const SERVER_USUAL_MB: u64 = 8;

/// The usual size of `cfg`'s mode on `os`: half again on Windows, whose
/// build of the same code is about a third bigger (the service template:
/// 7.1 MB against 5.3 on Linux).
pub fn usual_mb(cfg: &aio::config::Config, os: &str) -> u64 {
    let mb = if cfg.app.mode == aio::config::Mode::Server { SERVER_USUAL_MB } else { USUAL_MB };
    if os == "windows" { mb * 3 / 2 } else { mb }
}

/// What a file of `bytes` is told (pure): `Err`, over the app's own `budget`
/// (MB), else `Ok` with a word on one past the `usual` size, if it is.
pub fn weigh(bytes: u64, budget: Option<f64>, usual: u64) -> Result<Option<String>, String> {
    let mb = bytes as f64 / 1e6;
    match budget {
        Some(b) if mb > b => Err(format!("{mb:.1} MB is over its {b} MB budget")),
        None if mb > usual as f64 => Ok(Some(format!("{mb:.1} MB, bigger than most (under {usual} MB)"))),
        _ => Ok(None),
    }
}

/// `<id>-<version>-<os>-<arch>` for platform `p`.
pub fn bundle_name(app: &App, p: &Platform) -> String {
    format!("{}-{}-{}-{}", app.id, app.version, p.os, crate::platform::arch_word(p))
}

/// The desktop bundle's file for platform `p`: a `.zip` on macOS and
/// Windows, else a `.tar.gz`.
pub fn bundle_file(app: &App, p: &Platform) -> String {
    format!("{}.{}", bundle_name(app, p), if matches!(p.os, "macos" | "windows") { "zip" } else { "tar.gz" })
}

/// A CLI's: `<id>-<version>-<os>-<arch>-cli`.
pub fn cli_bundle_name(app: &App, p: &Platform) -> String {
    format!("{}-cli", bundle_name(app, p))
}

/// The Windows kind's platform: x64.
fn windows() -> &'static Platform {
    crate::platform::of("windows", "x86_64").expect("windows x64 is a platform")
}

/// Lay out the bundle `bundle` (its name) in `stage/<bundle>/`; `menu`: an
/// app menu entry (a desktop app's; not a CLI's).
pub fn stage(app: &App, bundle: &str, binary: &Path, stage: &Path, menu: bool) -> std::io::Result<PathBuf> {
    let dir = stage.join(bundle);
    std::fs::create_dir_all(&dir)?;
    std::fs::copy(binary, dir.join(&app.id))?;
    if let Some(icon) = app.icon.as_ref().filter(|_| menu) {
        std::fs::copy(icon, dir.join(format!("{}.png", app.id)))?;
    }
    for (file, text) in [("install.sh", install_sh(app, bundle, menu)), ("uninstall.sh", uninstall_sh(app, menu))] {
        std::fs::write(dir.join(file), text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.join(file), std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(dir)
}

/// A build: the app, its config, the release binary and where its
/// bundles go.
pub struct Built {
    pub app: App,
    pub cfg: aio::config::Config,
    pub binary: PathBuf,
    pub dist: PathBuf,
    /// The OS and CPU it is for.
    pub platform: &'static Platform,
    /// Its own Electron, to go beside the binary in every package
    /// (`[build] runtime = "bundled"`).
    pub runtime: Option<PathBuf>,
    /// The target's own title and ui it was built with.
    pub look: crate::fleet::Look,
}

/// `ax build --force` (aio's `--force`, its build cache skipped): the
/// `cargo clean` runs that drop the release builds of the workspace's own
/// `members`, on the host and on each of `triples` (those with a release
/// folder), so they are compiled anew; their libraries' builds stay (pure).
pub fn clean_args(members: &[String], triples: &[&str]) -> Vec<Vec<String>> {
    let base: Vec<String> = ["clean", "--release"]
        .iter()
        .map(|s| s.to_string())
        .chain(members.iter().flat_map(|m| ["-p".into(), m.clone()]))
        .collect();
    std::iter::once(base.clone())
        .chain(triples.iter().map(|t| [base.clone(), vec!["--target".into(), t.to_string()]].concat()))
        .collect()
}

/// [`clean_args`] run for the workspace `meta` describes; what it said.
pub fn force(meta: &serde_json::Value) -> Result<String, String> {
    let ids: Vec<&str> =
        meta["workspace_members"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect();
    let members: Vec<String> = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["id"].as_str().is_some_and(|id| ids.contains(&id)))
        .filter_map(|p| p["name"].as_str().map(String::from))
        .collect();
    let target = Path::new(meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?);
    let triples: Vec<&str> =
        crate::platform::ALL.iter().map(|p| p.triple).filter(|t| target.join(t).join("release").is_dir()).collect();
    for args in clean_args(&members, &triples) {
        let o = Command::new("cargo").args(&args).output().map_err(|e| format!("cargo clean: {e}"))?;
        if !o.status.success() {
            return Err(format!("cargo {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
        }
    }
    Ok(format!("--force: {} built anew (their libraries' builds kept)", members.join(", ")))
}

/// What builds keep between runs: `~/.cache/aio-rt`.
pub fn cache_dir() -> PathBuf {
    own_dir("XDG_CACHE_HOME", ".cache", &|k| std::env::var_os(k)).join("aio-rt")
}

/// The person's folder `xdg` names, else `name` in their home (pure):
/// `HOME`, else `USERPROFILE` (Windows' own shells set no `HOME`). With
/// neither, the temp folder: never one relative to the folder ax runs in,
/// a repo a signing key could be committed to.
pub(crate) fn own_dir(xdg: &str, name: &str, env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> PathBuf {
    let dir = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    dir(xdg).unwrap_or_else(|| dir("HOME").or_else(|| dir("USERPROFILE")).unwrap_or_else(std::env::temp_dir).join(name))
}

/// `[build] runtime = "bundled"`: Electron for `p`, trimmed and fused in
/// the target dir, ready to go in the app's packages (a macOS one is made
/// on a Mac: it is signed again).
fn bundled_runtime(app: &App, cfg: &aio::config::Config, p: &Platform, target: &Path) -> Result<PathBuf, String> {
    use aio::config::Extras;
    if !cfg.app.mode.has_window() {
        return Err("[build] runtime = \"bundled\": this app has no window, so no Electron to bundle".into());
    }
    let slug = electron_slug(p);
    let into = runtime_dir(target, &app.id, p);
    let cache = cache_dir().join("electron");
    let gone = aio_shell::runtime::bundle(&into, &slug, &cache, cfg.build.chromium_extras == Extras::Strip)
        .map_err(|e| format!("the bundled runtime: {e}"))?;
    eprintln!("ax build: Electron {} for {slug} bundled; trimmed: {}", aio_shell::runtime::VERSION, trimmed(&gone));
    Ok(into)
}

/// What a runtime's trim took, said short: the locales by count (a macOS
/// runtime has hundreds), the rest by name. Pure.
fn trimmed(gone: &[String]) -> String {
    let (locales, extras): (Vec<&String>, Vec<&String>) =
        gone.iter().partition(|g| g.ends_with(".pak") || g.ends_with(".lproj"));
    let mut said: Vec<String> = extras.iter().map(|e| e.to_string()).collect();
    if !locales.is_empty() {
        said.insert(0, format!("{} locales", locales.len()));
    }
    if said.is_empty() { "nothing".into() } else { said.join(", ") }
}

/// Where app `id`'s bundled Electron for `p` is made, in the target dir.
fn runtime_dir(target: &Path, id: &str, p: &Platform) -> PathBuf {
    target.join("aio").join(format!("{id}-electron-{}", electron_slug(p)))
}

/// Electron's name for `p` (`darwin-arm64`, `win32-x64`). Pure.
fn electron_slug(p: &Platform) -> String {
    let os = match p.os {
        "macos" => "darwin",
        "windows" => "win32",
        o => o,
    };
    format!("{os}-{}", crate::platform::arch_word(p))
}

/// The runtime an earlier build bundled for app `id` (`cfg`'s) on `p`,
/// so a package made again from it still holds it (pure).
fn kept_runtime(cfg: &aio::config::Config, target: &Path, p: &Platform) -> Option<PathBuf> {
    (cfg.build.runtime == aio::config::RuntimeFrom::Bundled).then(|| runtime_dir(target, &cfg.app.id, p))
}

/// Put build `b`'s own runtime, if it has one, in `dir` beside its binary.
pub fn put_runtime(b: &Built, dir: &Path) -> Result<(), String> {
    let Some(rt) = &b.runtime else { return Ok(()) };
    if !rt.is_dir() {
        return Err(format!("{}: the bundled runtime is gone (ax build {} makes it again)", rt.display(), b.app.id));
    }
    let to = dir.join(aio_shell::runtime::BUNDLED);
    _ = std::fs::remove_dir_all(&to);
    let st = Command::new("cp").arg("-R").arg("-P").arg(rt).arg(&to).status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err(format!("could not copy the runtime into {}", dir.display()));
    }
    Ok(())
}

/// Is `tool` a program on `PATH`?
fn on_path(tool: &str) -> bool {
    let exe = if cfg!(windows) { format!("{tool}.exe") } else { tool.to_string() };
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&exe).is_file()))
}

/// Which of Rust's `targets` rustup lacks for the toolchain here (none
/// when there is no rustup: cargo then says it).
pub fn missing_targets<'a>(targets: &[&'a str]) -> Vec<&'a str> {
    let Ok(o) = Command::new("rustup").args(["target", "list", "--installed"]).output() else { return vec![] };
    if !o.status.success() {
        return vec![];
    }
    let have = String::from_utf8_lossy(&o.stdout);
    targets.iter().copied().filter(|t| !have.lines().any(|l| l.trim() == *t)).collect()
}

/// `AIORT_ASSETS` for a build of the app in `dir` (or below its
/// `aio.toml`): its `[build] assets`' files, sizes and times, hashed.
/// `aio::config!()` reads it, so cargo builds the app again when a file
/// comes, goes or changes (it can't watch a folder itself).
pub fn assets_stamp(dir: &Path) -> String {
    let Some(file) = aio_config::config::find(dir) else { return String::new() };
    let cfg = std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| aio::config::Config::parse(&t));
    let at = file.parent().unwrap_or(Path::new("."));
    let files = cfg.and_then(|c| aio::config::asset_files(at, &c.build.assets)).unwrap_or_default();
    let mut h = aio::sha256::Sha256::new();
    for (url, p) in &files {
        let m = std::fs::metadata(p).ok();
        let at = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        h.update(format!("{url}\t{}\t{}\n", m.map_or(0, |m| m.len()), at.map_or(0, |d| d.as_nanos())));
    }
    aio::sha256::hex(&h.finalize())
}

/// The cargo for a build for `cross` (None: this machine): refused before it
/// runs when the platform can't be built here (`platform::blocker`), else
/// told its target and linker.
fn cargo_for(what: &str, args: &[&str], cross: Option<&'static Platform>) -> Result<Command, String> {
    let mut cargo = crate::freeze::cargo(what, args)?;
    let Some(p) = cross else { return Ok(cargo) };
    let missing = missing_targets(&[p.triple]);
    let has_target = |t: &str| !missing.contains(&t);
    let host = crate::platform::host()?;
    if let Some(why) = crate::platform::blocker(p, host, &has_target, &on_path) {
        return Err(why);
    }
    cargo.args(["--target", p.triple]);
    let var = crate::platform::linker_var(p.triple);
    if let Some(l) = p.linker
        && std::env::var_os(&var).is_none()
    {
        cargo.env(&var, l);
    }
    // A Mac's binary away from a Mac: zig links it, unless a linker is named.
    if p.os == "macos" && host.os != "macos" && std::env::var_os(&var).is_none() {
        cargo.envs(crate::zig::env(p.triple)?);
    }
    Ok(cargo)
}

/// The release link's own arguments for `triple`: identical functions folded
/// and string tails merged where the linker is LLD (Rust's own on x86_64
/// Linux; other targets link with linkers that may not), 0.8% off a
/// desktop app. `relr`: the build machine's glibc loads packed relative
/// relocations (DT_RELR), so they are packed too, 3% off a server (the
/// binary then needs glibc 2.36, which one built there needs anyway).
pub fn link_args(triple: &str, relr: bool) -> &'static [&'static str] {
    const LLD: [&str; 2] = ["-Clink-arg=-Wl,--icf=all", "-Clink-arg=-Wl,-O2"];
    match (triple == "x86_64-unknown-linux-gnu", relr) {
        (false, _) => &[],
        (true, false) => &LLD,
        (true, true) => &[LLD[0], LLD[1], "-Clink-arg=-Wl,-z,pack-relative-relocs"],
    }
}

/// Does `getconf GNU_LIBC_VERSION`'s answer (`glibc 2.39`) name a glibc
/// that loads DT_RELR (2.36 on)?
pub fn relr_loads(getconf: &str) -> bool {
    let v = getconf.trim().strip_prefix("glibc ").unwrap_or("");
    let mut n = v.split('.').map(|p| p.parse::<u32>().ok());
    matches!((n.next(), n.next()), (Some(Some(major)), Some(Some(minor))) if (major, minor) >= (2, 36))
}

/// The release link's arguments on this machine for `triple`.
fn link_args_here(triple: &str) -> &'static [&'static str] {
    let getconf = Command::new("getconf").arg("GNU_LIBC_VERSION").output();
    link_args(triple, getconf.is_ok_and(|o| o.status.success() && relr_loads(&String::from_utf8_lossy(&o.stdout))))
}

/// Cargo's home: `CARGO_HOME`, else `~/.cargo`.
pub fn cargo_home() -> Option<std::path::PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cargo")))
}

/// `--remap-path-prefix` flags that keep the build machine's paths (its
/// user's name, its folders) out of a release binary's panic locations:
/// the home as `~`, cargo's home as `/cargo`, the workspace as `/build`
/// (rustc takes the last that matches, so the narrower come last) (pure).
pub fn remaps(home: Option<&Path>, cargo_home: Option<&Path>, root: &Path) -> Vec<String> {
    let wide = |p: &&Path| p.components().count() > 1;
    [(home, "~"), (cargo_home, "/cargo"), (Some(root), "/build")]
        .into_iter()
        .filter_map(|(p, to)| Some(format!("--remap-path-prefix={}={to}", p.filter(wide)?.display())))
        .collect()
}

/// [`remaps`] of this machine's home, cargo's home and `root`, then of
/// their real paths where a symlink leads elsewhere: rustc sees the real
/// one (macOS's `/var` is `/private/var`, a temp dir's or a linked home's).
fn remaps_here(root: &Path) -> Vec<String> {
    let (home, cargo_home) = (std::env::home_dir(), cargo_home());
    let real = |p: &Path| p.canonicalize().ok();
    let mut flags = remaps(home.as_deref(), cargo_home.as_deref(), root);
    let (home, cargo_home) = (home.as_deref().and_then(real), cargo_home.as_deref().and_then(real));
    for f in remaps(home.as_deref(), cargo_home.as_deref(), &real(root).unwrap_or_else(|| root.into())) {
        if !flags.contains(&f) {
            flags.push(f);
        }
    }
    flags
}

/// `cargo` told [`remaps_here`] for the workspace at `root`, after the flags
/// it already has: `CARGO_ENCODED_RUSTFLAGS` or `RUSTFLAGS` when one is
/// set (each wins over the config's), else the config's `build.rustflags`;
/// and ax as rustc's wrapper ([`crate::prebuilt::hook`]), which adds them
/// to a call that lacks them: cargo drops `build.rustflags` wherever a
/// `[target] rustflags` applies. The person's own `RUSTC_WRAPPER` still runs.
pub fn remap(cargo: &mut Command, root: &Path) {
    let ours = remaps_here(root);
    // Only ax answers as the wrapper (a test's binary would run its tests).
    // Then the flags are the wrapper's alone: cargo never sees this
    // machine's paths, so its libraries are any machine's (`crate::prebuilt`).
    if let Some(ax) = std::env::current_exe().ok().filter(|e| e.file_stem().is_some_and(|s| s == "ax")) {
        let theirs = std::env::var_os("RUSTC_WRAPPER").filter(|w| !w.is_empty() && *w != ax.as_os_str());
        cargo.env("RUSTC_WRAPPER", &ax).env(crate::prebuilt::REMAP_ENV, ours.join("\x1f"));
        if let Some(w) = theirs {
            cargo.env(crate::prebuilt::WRAPPED_ENV, w);
        }
        return;
    }
    let set = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let had: Option<Vec<String>> = match (set("CARGO_ENCODED_RUSTFLAGS"), set("RUSTFLAGS")) {
        (Some(e), _) => Some(e.split('\x1f').map(String::from).collect()),
        (None, Some(r)) => Some(r.split_whitespace().map(String::from).collect()),
        (None, None) => None,
    };
    match had {
        Some(mut flags) => {
            flags.extend(ours);
            cargo.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f")).env_remove("RUSTFLAGS");
        }
        None => {
            let list: Vec<String> = ours.iter().map(|f| aio::serde_json::Value::from(f.as_str()).to_string()).collect();
            cargo.arg("--config").arg(format!("build.rustflags=[{}]", list.join(", ")));
        }
    }
}

/// Refused when `bin` (the binary at `at`) still holds the build machine's
/// home: its user's name would ship with it.
pub fn no_home_paths(bin: &[u8], at: &Path) -> Result<(), String> {
    let Some(home) = std::env::home_dir().filter(|h| h.components().count() > 1) else { return Ok(()) };
    // Its real path too, where the home is a symlink.
    let real = home.canonicalize().ok().filter(|r| *r != home);
    let count = |p: &Path| {
        let p = p.display().to_string();
        (bin.windows(p.len()).filter(|w| *w == p.as_bytes()).count(), p)
    };
    let (n, home) = [Some(home), real].into_iter().flatten().map(|p| count(&p)).max().unwrap_or_default();
    match n {
        0 => Ok(()),
        n => Err(format!(
            "{} holds this machine's home path {n}× ({home}…): it would ship the user's name and folders",
            at.display()
        )),
    }
}

/// `make` (a release build told [`remap`]) and `check` ([`no_home_paths`] of
/// what it made). Cargo never sees the remap, so it takes a library that a
/// plain `cargo build --release` left in the release folder `dir` for its
/// own, this machine's paths in it: refused by `check`, those libraries go
/// ([`forget_homes`]) and it is made once more.
pub fn made_clean<T>(
    dir: &Path,
    mut make: impl FnMut() -> Result<T, String>,
    check: impl Fn(&T) -> Result<(), String>,
) -> Result<T, String> {
    let made = make()?;
    let Err(why) = check(&made) else { return Ok(made) };
    match forget_homes(dir)? {
        0 => return Err(why),
        n => eprintln!(
            "ax build: {n} libraries built without ax (cargo build --release) hold this machine's paths: built again"
        ),
    }
    let made = make()?;
    check(&made).map(|()| made)
}

/// [`made_clean`] of the binary at `bin`, in its release folder.
pub fn made_clean_bin(bin: &Path, make: impl FnMut() -> Result<(), String>) -> Result<(), String> {
    let read = || std::fs::read(bin).map_err(|e| format!("{}: {e}", bin.display()));
    made_clean(bin.parent().unwrap_or(bin), make, |()| no_home_paths(&read()?, bin))
}

/// The libraries in cargo's release folder `dir` that hold the build
/// machine's home removed (cargo then builds them again), while no other
/// build runs in it; how many.
fn forget_homes(dir: &Path) -> Result<usize, String> {
    // A process this one starts holds a copy of every open lock until it runs
    // its program: a lock let go a moment ago is not another build's yet.
    let end = std::time::Instant::now() + std::time::Duration::from_millis(500);
    let held = loop {
        match crate::builds::idle(dir) {
            None if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(10)),
            held => break held,
        }
    };
    let Some(_held) = held else {
        return Err(format!("{}: another build runs in it: build again once it is done", dir.display()));
    };
    let holds = |f: &PathBuf| std::fs::read(f).is_ok_and(|b| no_home_paths(&b, f).is_err());
    let libs = crate::prebuilt::walk(dir).into_iter().filter(|f| f.extension().is_some_and(|x| x == "rlib"));
    libs.filter(holds).try_fold(0, |n, f| match std::fs::remove_file(&f) {
        Ok(()) => Ok(n + 1),
        Err(e) => Err(format!("{}: {e}", f.display())),
    })
}

/// Does a build of an app of `mode` shown as `ui` carry its web build as
/// the page its server serves (pure)? A `ui = "browser"` app that serves.
pub fn page_built_in(mode: aio::config::Mode, ui: aio::config::Shown) -> bool {
    use aio::config::Mode;
    matches!(mode, Mode::ClientServer | Mode::Server) && ui == aio::config::Shown::Browser
}

/// The compressed one-click download's front: aio-rs-config's binary.
const STUB: &str = "aio-oneclick";

/// Build [`STUB`] for Windows `cross` (None: this machine) beside the
/// app's binary, wearing its `icon` (the object the app's link takes):
/// aio-rs-config's, as the app's lock has it (aio-rs-shell turns its
/// `oneclick` on), in the app's release profile, with no path of this
/// machine in it either.
fn stub(meta: &serde_json::Value, cross: Option<&'static Platform>, icon: Option<&Path>) -> Result<(), String> {
    let root = Path::new(meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?);
    let target = Path::new(meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?);
    let mut cargo = cargo_for(
        "the one-click download's front",
        &["rustc", "--release", "-p", "aio-rs-config", "--bin", STUB],
        cross,
    )?;
    remap(&mut cargo, root);
    if let Some(obj) = icon {
        cargo.arg("--").arg(format!("-Clink-arg={}", obj.display()));
    }
    let bin = crate::bundle::binary(target, cross.map(|p| p.triple), STUB, "windows");
    made_clean_bin(&bin, || match cargo.status().map_err(|e| e.to_string())?.success() {
        true => Ok(()),
        false => Err(format!("the build of {STUB} failed")),
    })
}

/// The release binary `name` of package `pkg`, built for `cross` (None:
/// this machine); `link`: an object its link takes too (the exe's icon);
/// `features`: what the app's aio.toml turns on ([`shell_features`]);
/// `web`: the web build it carries as its page ([`page_built_in`]).
#[allow(clippy::too_many_arguments)]
pub fn release_binary(
    meta: &serde_json::Value,
    pkg: &str,
    name: &str,
    cross: Option<&'static Platform>,
    link: Option<&Path>,
    channel: Option<&str>,
    version: &str,
    features: &[String],
    look: &crate::fleet::Look,
    web: Option<&Path>,
) -> Result<PathBuf, String> {
    let root = Path::new(meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?);
    let mut cargo = cargo_for("the release build", &["rustc", "--release", "-p", pkg, "--bin", name], cross)?;
    remap(&mut cargo, root);
    let dir = meta["packages"].as_array().into_iter().flatten().find(|p| p["name"] == pkg);
    if let Some(dir) = dir.and_then(|p| Path::new(p["manifest_path"].as_str()?).parent().map(Path::to_path_buf)) {
        cargo.env("AIORT_ASSETS", assets_stamp(&dir));
    }
    if !features.is_empty() {
        cargo.args(["--features", &features.join(",")]);
    }
    let triple = cross.unwrap_or(crate::platform::host()?).triple;
    let target = Path::new(meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?);
    crate::credits::stamp(&mut cargo, root, target, pkg, triple, features)?;
    cargo.arg("--").args(link_args_here(triple));
    if let Some(obj) = link {
        cargo.arg(format!("-Clink-arg={}", obj.display()));
    }
    // The channel the build follows (`aio::update::STAMPED_CHANNEL`), or none.
    match channel {
        Some(c) => cargo.env("AIORT_CHANNEL", c),
        None => cargo.env_remove("AIORT_CHANNEL"),
    };
    // The app's version (`aio::app_version!()`, `crate::version`).
    cargo.env("AIORT_APP_VERSION", version);
    // Its page, built in by `aio::config!()`.
    match web {
        Some(d) => cargo.env("AIORT_WEB_SHELL", d),
        None => cargo.env_remove("AIORT_WEB_SHELL"),
    };
    // A target's own title and ui (`[build] targets`), read by aio-rs-shell.
    let ui = look.ui.map(|u| if u == aio::config::Shown::Browser { "browser" } else { "window" });
    for (k, v) in [("AIORT_BUILT_TITLE", look.title.as_deref()), ("AIORT_BUILT_UI", ui)] {
        match v {
            Some(v) => cargo.env(k, v),
            None => cargo.env_remove(k),
        };
    }
    let os = cross.map_or(std::env::consts::OS, |p| p.os);
    let bin = crate::bundle::binary(target, cross.map(|p| p.triple), name, os);
    made_clean_bin(&bin, || match cargo.status().map_err(|e| e.to_string())?.success() {
        true => Ok(()),
        false => Err("the release build failed".into()),
    })?;
    Ok(bin)
}

/// The aio-rs-shell features ax turns on and the aio-rs release that first
/// had each, generated from the release tags' manifests by
/// `scripts/release-table`: cargo refuses a feature a package lacks, so an
/// app on an older aio-rs builds without one its release didn't have (as
/// that release's ax built it).
pub use crate::releases::SHELL_SINCE;

/// The aio-rs-shell an app builds with: the name its manifest gives it
/// (`aio-shell`) and what says which features it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    pub name: String,
    pub has: Has,
}

/// Which features an app's aio-rs-shell has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Has {
    /// A checkout's (a path dependency): its manifest's `[features]`, whatever its version.
    Declared(Vec<String>),
    /// A release's: the version Cargo.lock (else the manifest's tag or
    /// requirement) names, against [`SHELL_SINCE`].
    Version(Vec<u64>),
    /// Nothing says: this ax's own aio-rs (every feature it knows).
    Unknown,
}

impl Shell {
    /// Whether it has `feature` (pure).
    pub fn has(&self, feature: &str) -> bool {
        match &self.has {
            Has::Declared(fs) => fs.iter().any(|f| f == feature),
            Has::Version(v) => crate::releases::RELEASES
                .iter()
                .find(|r| aio::update::parse_version(r.version).is_some_and(|(rv, _)| &rv == v))
                .map_or_else(
                    || {
                        SHELL_SINCE
                            .iter()
                            .find(|(f, _)| *f == feature)
                            .and_then(|(_, since)| aio::update::parse_version(since))
                            .is_none_or(|(since, _)| *v >= since)
                    },
                    |r| r.shell.contains(&feature),
                ),
            Has::Unknown => true,
        }
    }

    /// `<its name>/<feature>` when it has it (pure).
    pub fn feature(&self, feature: &str) -> Option<String> {
        self.has(feature).then(|| format!("{}/{feature}", self.name))
    }
}

/// The aio-rs-shell package `pkg` (`cargo metadata --no-deps`'s entry)
/// builds with, None without one: a path dependency by its manifest, else by
/// the version the workspace's Cargo.lock holds, else by its manifest's git
/// tag or version requirement (a clone before its first build).
pub fn shell_of(meta: &serde_json::Value, pkg: &serde_json::Value) -> Option<Shell> {
    let dep = pkg["dependencies"].as_array()?.iter().find(|d| d["name"] == "aio-rs-shell" && d["kind"].is_null())?;
    let name = dep["rename"].as_str().unwrap_or("aio-rs-shell").to_string();
    let read = |p: PathBuf| std::fs::read_to_string(p).ok();
    let manifest = dep["path"].as_str().and_then(|p| read(Path::new(p).join("Cargo.toml")));
    let lock = meta["workspace_root"].as_str().and_then(|w| read(Path::new(w).join("Cargo.lock")));
    let hint = dep["source"].as_str().and_then(tag_of).or_else(|| dep["req"].as_str().and_then(req_of));
    Some(Shell { name, has: has_of(manifest.as_deref(), lock.as_deref(), hint.as_deref()) })
}

/// [`Has`] from a checkout's manifest, Cargo.lock and a version hint (pure).
pub fn has_of(manifest: Option<&str>, lock: Option<&str>, hint: Option<&str>) -> Has {
    if let Some(features) = manifest.and_then(declared) {
        return Has::Declared(features);
    }
    let locked = crate::pin::locked(lock.unwrap_or_default())
        .into_iter()
        .filter(|l| l.name == "aio-rs-shell")
        .filter_map(|l| aio::update::parse_version(&l.version).map(|(v, _)| v))
        .min();
    match locked.or_else(|| hint.and_then(aio::update::parse_version).map(|(v, _)| v)) {
        Some(v) => Has::Version(v),
        None => Has::Unknown,
    }
}

/// A manifest's `[features]` names; None: not a manifest (pure).
fn declared(manifest: &str) -> Option<Vec<String>> {
    let t: toml::Table = toml::from_str(manifest).ok()?;
    Some(t.get("features").and_then(|f| f.as_table()).map(|f| f.keys().cloned().collect()).unwrap_or_default())
}

/// The tag of a git source (`git+https://…?tag=v0.5.0`), pure.
fn tag_of(source: &str) -> Option<String> {
    let q = source.split('#').next()?.split_once('?')?.1;
    q.split('&').find_map(|kv| kv.strip_prefix("tag=")).map(String::from)
}

/// The lowest version a requirement (`^0.4.2`, `=0.5.0`, `0.6`) allows; None: `*` (pure).
fn req_of(req: &str) -> Option<String> {
    let first = req.split(',').next()?.trim().trim_start_matches(['^', '=', '~', '>']).trim();
    aio::update::parse_version(first).map(|_| first.to_string())
}

/// The shell features a build of `pkg` takes from the app's aio.toml,
/// by the name `pkg` gives the shell (pure but for its shell's manifest
/// and the lock): `updates` for an `[updates] url` (the updater, which
/// `ax create`'s templates leave off), in a `desktop` release build
/// `native-splash` for a `[build.splash]` (ax dev's window and Android draw
/// theirs), and `port` for a port (aio's updater's handover); each only when
/// the app's aio-rs-shell has it. None without the shell.
pub fn shell_features(meta: &serde_json::Value, pkg: &str, cfg: &aio::config::Config, desktop: bool) -> Vec<String> {
    let shell =
        meta["packages"].as_array().and_then(|ps| ps.iter().find(|p| p["name"] == pkg)).and_then(|p| shell_of(meta, p));
    features_of(shell.as_ref(), cfg, desktop)
}

/// [`shell_features`] for the app's shell: what its aio.toml asks for and
/// the shell has; one it lacks is said once (on stderr) and left out.
pub fn features_of(shell: Option<&Shell>, cfg: &aio::config::Config, desktop: bool) -> Vec<String> {
    let wanted = [
        ("updates", cfg.updates.url.is_some()),
        ("native-splash", desktop && cfg.build.splash.is_some()),
        ("port", cfg.app.port_of.is_some()),
    ];
    let Some(shell) = shell else { return vec![] };
    let mut out = vec![];
    for (f, _) in wanted.iter().filter(|w| w.1) {
        match shell.feature(f) {
            Some(on) => out.push(on),
            None => lacks(f),
        }
    }
    out
}

/// Says once per run that the app's aio-rs-shell has no `feature`.
fn lacks(feature: &str) {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|s| s == feature) {
        said.push(feature.into());
        let since = SHELL_SINCE.iter().find(|(f, _)| *f == feature).map_or("a later aio-rs", |(_, v)| v);
        eprintln!(
            "ax: note: this app's aio-rs has no `{feature}` (aio-rs {since} on): built as its own release builds it, without; `ax pin` moves it"
        );
    }
}

/// The name the monogram draws: the app's, else its id.
pub fn label(app: &App) -> &str {
    if app.name.is_empty() { &app.id } else { &app.name }
}

/// The icon of an app that has none, in the target dir: its monogram
/// (`aio::icon`) in the app's hue as a 512 px PNG and an SVG beside it (aio's
/// `writeDefaultIcon`), and for a Mac an `.icns` drawn at each slot's size.
fn default_icon(target: &Path, app: &App, hue: u16, mac: bool) -> Result<PathBuf, String> {
    let p = target.join("aio").join(format!("{}-icon.png", app.id));
    let e = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(p.parent().ok_or("bad path")?).map_err(e)?;
    std::fs::write(&p, aio_config::icon::icon_png(label(app), hue, 512)).map_err(e)?;
    std::fs::write(p.with_extension("svg"), aio_config::icon::svg(label(app), hue, 512)).map_err(e)?;
    match mac {
        true => std::fs::write(p.with_extension("icns"), crate::icon::icon_icns(label(app), hue)).map_err(e)?,
        false => _ = std::fs::remove_file(p.with_extension("icns")),
    }
    Ok(p)
}

/// Which crates take the space in binary `name` of `pkg`: a release build
/// that keeps its symbols (the next build strips them again), with the
/// release build's `features`.
pub fn sizes(
    meta: &serde_json::Value,
    pkg: &str,
    name: &str,
    cross: Option<&'static Platform>,
    features: &[String],
) -> Result<String, String> {
    eprintln!("ax build: {name} with its symbols, to see which crates take the space…");
    let root = Path::new(meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?);
    let mut cargo = cargo_for("the size build", &["rustc", "--release", "-p", pkg, "--bin", name], cross)?;
    remap(&mut cargo, root);
    if !features.is_empty() {
        cargo.args(["--features", &features.join(",")]);
    }
    let triple = cross.unwrap_or(crate::platform::host()?).triple;
    let target = Path::new(meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?);
    // The credits it builds in weigh as in the release build.
    crate::credits::stamp(&mut cargo, root, target, pkg, triple, features)?;
    let ok = cargo
        .arg("--")
        .args(link_args_here(triple))
        .env("CARGO_PROFILE_RELEASE_STRIP", "none")
        .status()
        .map_err(|e| e.to_string())?;
    if !ok.success() {
        return Err("the size build failed".into());
    }
    let os = cross.map_or(std::env::consts::OS, |p| p.os);
    let bin =
        std::fs::read(crate::bundle::binary(target, cross.map(|p| p.triple), name, os)).map_err(|e| e.to_string())?;
    Ok(crate::sizes::report(&crate::sizes::analyze(&crate::sizes::symbols(&bin)?, 20), crate::sizes::shipped(&bin)?))
}

/// `ax build <app> --sizes`: its release binary's size against its budget,
/// built as `ax build` builds it (a plain `cargo build --release` lacks
/// aio's link flags: some % bigger), and which crates take the space.
pub fn sizes_of(name: &str) -> Result<String, String> {
    // Over the app's own budget, that fails saying so, with the crates.
    let b = compile(name, None, None, &Default::default())?;
    let bytes = std::fs::metadata(&b.binary).map_err(|e| format!("{}: {e}", b.binary.display()))?.len();
    let meta = crate::dev::metadata()?;
    let pkg = crate::dev::locate(&meta, name)?;
    let of = match b.cfg.build.budget_mb {
        Some(mb) => format!("of its {mb} MB budget"),
        None => format!("(most are under {}; [build] budget_mb sets a limit)", usual_mb(&b.cfg, b.platform.os)),
    };
    Ok(format!(
        "{name}: {:.2} MB {of}\n{}",
        bytes as f64 / 1e6,
        sizes(&meta, &pkg.name, name, None, &shell_features(&meta, &pkg.name, &b.cfg, true))?
    ))
}

/// Build `name` (release, within budget) and pack its bundle in `dist/`
/// (`pack`): for platform `p` (None: this machine's); stamped with
/// `channel`.
pub fn make(name: &str, p: Option<&'static Platform>, channel: Option<&str>) -> Result<(Built, PathBuf), String> {
    let b = compile(name, p, channel, &Default::default())?;
    let bundle = pack(&b)?;
    Ok((b, bundle))
}

/// What [`make`] made earlier for platform `p` (None: this machine's), as
/// the app is now: refused when its bundle is not in `dist/`.
pub fn built(name: &str, p: Option<&'static Platform>) -> Result<(Built, PathBuf), String> {
    let meta = crate::dev::metadata()?;
    let (app, cfg) = app_of(&crate::dev::locate(&meta, name)?)?;
    let host = crate::platform::host()?;
    let p = p.unwrap_or(host);
    let target = Path::new(meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?);
    let binary = crate::bundle::binary(target, (p != host).then_some(p.triple), name, p.os);
    let root = meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?;
    let dist = dist(Path::new(root), &cfg);
    let bundle = dist.join(bundle_file(&app, p));
    if !bundle.is_file() {
        return Err(format!(
            "{}: not built (ax build {name} --platforms {}), or leave out --no-build",
            bundle.display(),
            p.name
        ));
    }
    // Its bundle holds a bundled runtime already; whatever packs it again takes it too.
    let runtime = kept_runtime(&cfg, target, p);
    Ok((Built { app, cfg, binary, dist, platform: p, runtime, look: Default::default() }, bundle))
}

/// Build `name` (release, within budget) for platform `p` (cross-built
/// when it isn't this machine; None: this machine's), stamped with
/// `channel`.
fn compile(
    name: &str,
    p: Option<&'static Platform>,
    channel: Option<&str>,
    look: &crate::fleet::Look,
) -> Result<Built, String> {
    let meta = crate::dev::metadata()?;
    let pkg = crate::dev::locate(&meta, name)?;
    crate::dev::claim_in(&meta, name)?;
    let (mut app, mut cfg) = app_of(&pkg)?;
    if let Some(t) = &look.title {
        (app.name, cfg.app.name) = (t.clone(), t.clone());
    }
    let host = crate::platform::host()?;
    let p = p.unwrap_or(host);
    let (os, cross) = (p.os, (p != host).then_some(p));
    let windows = os == "windows";
    let target = Path::new(meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?);
    let dir = app_dir(&pkg)?;
    for hint in crate::icon::hints(&dir) {
        eprintln!("ax build: {hint}");
    }
    // The exe wears the app's icon: its own `assets/icon.ico` as it is, else its
    // `icon.png` scaled, else its monogram drawn per size.
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let exe_icon = match (windows, &app.icon) {
        (false, _) => None,
        (true, _) if dir.join("assets/icon.ico").is_file() => Some(read(&dir.join("assets/icon.ico"))?),
        (true, Some(p)) => Some(crate::icon::ico_from_png(&read(p)?)?),
        (true, None) => Some(crate::icon::icon_ico(label(&app), cfg.hue())),
    };
    let exe_icon = exe_icon
        .map(|ico| {
            let dir = target.join("aio").join(format!("{}-exe-icon-{}", app.id, p.arch));
            // Built here by MSVC's toolchain: its linker takes a resource file.
            let msvc = cross.is_none() && crate::dev::host_triple().ends_with("-msvc");
            crate::icon::exe_icon_object(&ico, &dir, p.arch, msvc)
        })
        .transpose()?;
    if app.icon.is_none() {
        app.icon = Some(default_icon(target, &app, cfg.hue(), os == "macos")?);
    }
    eprintln!("ax build: {} {} for {} (release)…", app.name, app.version, p.name);
    crate::css::before(&pkg, "build")?;
    let features = shell_features(&meta, &pkg.name, &cfg, true);
    // aio-rs prebuilt for the release this makes (`crate::prebuilt`): `ax
    // build`'s thin LTO, or what ships (`ax release`, `--ship`).
    let pack = match crate::freeze::mode() {
        crate::freeze::Mode::Try => Some("release"),
        crate::freeze::Mode::Ship => Some("ship"),
        crate::freeze::Mode::Quick => None,
    };
    if let (None, Some(pack)) = (cross, pack)
        && let Some(said) = crate::prebuilt::fetch(pack, &meta)
    {
        eprintln!("{said}");
    }
    // A served page: the app's web build, in its binary (aio's server-app: one file).
    let web = match page_built_in(cfg.app.mode, look.ui.unwrap_or(cfg.app.ui)) {
        true if crate::web::web_lib(&meta, &pkg.dirs).is_some() => Some(crate::web::build(name, false)?.1),
        true => {
            eprintln!(
                "ax build: {name} has no web build to serve (`ax build --web` says why): its page is the one it gives"
            );
            None
        }
        false => None,
    };
    let binary = release_binary(
        &meta,
        &pkg.name,
        name,
        cross,
        exe_icon.as_deref(),
        channel,
        &app.version,
        &features,
        look,
        web.as_deref(),
    )?;
    if windows && cfg.build.runtime == aio::config::RuntimeFrom::Shared {
        stub(&meta, cross, exe_icon.as_deref())?;
    }
    let bytes = std::fs::metadata(&binary).map_err(|e| format!("{}: {e}", binary.display()))?.len();
    if cfg.app.version.is_some()
        && !crate::version::carried(&std::fs::read(&binary).map_err(|e| e.to_string())?, &app.version)
    {
        return Err(format!(
            "{}: the binary does not say its version {}: give aio_shell::start aio::app_version!(), not the \
             package's (env!(\"CARGO_PKG_VERSION\"))",
            app.name, app.version
        ));
    }
    let weighed = weigh(bytes, cfg.build.budget_mb, usual_mb(&cfg, p.os));
    if let Ok(Some(big)) = &weighed {
        eprintln!(
            "ax build: {}: {big}: `ax build {name} --sizes` says what takes the space, [build] budget_mb sets a limit",
            app.name
        );
    }
    if let Err(why) = weighed {
        // The budget is the shipped build's: a faster, bigger one (thin LTO, --quick) is only told.
        if !crate::freeze::as_written() {
            eprintln!(
                "ax build: {}: {why} as built here ({} is bigger than what ships): `ax build {name} --ship` builds \
                 and checks the one that ships",
                app.name,
                if crate::freeze::mode() == crate::freeze::Mode::Quick { "--quick" } else { "thin LTO" }
            );
        } else {
            let sizes =
                sizes(&meta, &pkg.name, name, cross, &features).unwrap_or_else(|e| format!("(no size report: {e})"));
            return Err(format!("{}: {why}\n{sizes}", app.name));
        }
    }
    let runtime = match cfg.build.runtime {
        aio::config::RuntimeFrom::Shared => None,
        aio::config::RuntimeFrom::Bundled => Some(bundled_runtime(&app, &cfg, p, target)?),
    };
    let root = meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?;
    let dist = dist(Path::new(root), &cfg);
    Ok(Built { app, cfg, binary, dist, platform: p, runtime, look: look.clone() })
}

/// The desktop bundle of build `b` in its `dist`: Linux `.tar.gz`, macOS
/// `out` made by `make` under a name of its own, renamed to `out` once
/// whole: a build cut short leaves the last one there, never half a file
/// under the name `ax release --no-build` releases.
pub fn whole(out: &Path, make: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let name = out.file_name().ok_or("no file name")?.to_string_lossy();
    let part = out.with_file_name(format!(".{name}.part"));
    let made = make(&part).and_then(|()| std::fs::rename(&part, out).map_err(|e| format!("{}: {e}", out.display())));
    if made.is_err() {
        _ = std::fs::remove_file(&part);
    }
    made
}

/// zipped `.app`, Windows `.zip` beside the one-click `.exe`.
fn pack(b: &Built) -> Result<PathBuf, String> {
    let (app, cfg, binary, dist, p) = (&b.app, &b.cfg, &b.binary, &b.dist, b.platform);
    let staging = dist.join(format!(".{}-staging", app.id));
    _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let out = dist.join(bundle_file(app, p));
    let made = (|| {
        match p.os {
            "macos" => {
                let made = crate::bundle::mac_app(
                    app,
                    &cfg.mac_bundle_id(),
                    binary,
                    b.runtime.as_deref(),
                    &staging,
                    cfg.build.macos.sign_identity.as_deref(),
                )?;
                whole(&out, |part| crate::bundle::mac_zip(&made, part))?;
                // Notarized after signing: submit the zip, staple the .app
                // inside it, then zip the stapled bundle again.
                if let Some(profile) = cfg.build.macos.notary_profile.as_deref() {
                    crate::bundle::mac_notarize(&out, &made, profile)?;
                    whole(&out, |part| crate::bundle::mac_zip(&made, part))?;
                }
            }
            "windows" => {
                // Sign a staged copy of the binary before it goes in either
                // download; the one-click .exe itself is signed after packing.
                let signed;
                let bin = if cfg.build.windows.sign_pfx.is_some() {
                    signed = staging.join(format!("{}.exe", app.id));
                    std::fs::copy(binary, &signed).map_err(|e| e.to_string())?;
                    crate::bundle::windows_sign(&signed, &cfg.build.windows)?;
                    signed.as_path()
                } else {
                    binary
                };
                whole(&out, |part| crate::bundle::windows_zip(app, bin, b.runtime.as_deref(), part))?;
                // The one-click download beside it (`aio_shell::oneclick`):
                // compressed behind the stub `compile` built beside the
                // binary, or carrying the runtime of an offline build (zipped
                // already, and unpacked by the exe itself).
                let exe = out.with_extension("exe");
                whole(&exe, |exe| {
                    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
                    let stub = binary.with_file_name(format!("{STUB}.exe"));
                    let file = match &b.runtime {
                        Some(rt) => aio_shell::oneclick::with_runtime(&read(bin)?, &crate::bundle::runtime_zip(rt)?),
                        None if stub.is_file() => aio_config::oneclick::pack(&read(&stub)?, &b.app.id, &read(bin)?),
                        None => read(bin)?,
                    };
                    std::fs::write(exe, file).map_err(|e| e.to_string())
                })?;
                crate::bundle::windows_sign(&exe, &cfg.build.windows)?;
            }
            _ => whole(&out, |part| tar_bundle(b, &bundle_name(app, p), &staging, part, true))?,
        };
        Ok(out)
    })();
    _ = std::fs::remove_dir_all(&staging);
    made
}

/// Build `b` as the bundle `bundle` (its name) in `out` (a `.tar.gz`),
/// staged in `staging`; `menu`: as `stage`.
fn tar_bundle(b: &Built, bundle: &str, staging: &Path, out: &Path, menu: bool) -> Result<(), String> {
    let dir = stage(&b.app, bundle, &b.binary, staging, menu).map_err(|e| e.to_string())?;
    put_runtime(b, &dir)?;
    let tar = tar_gz(out, staging, bundle).status();
    if !tar.map_err(|e| e.to_string())?.success() {
        return Err("tar failed".into());
    }
    Ok(())
}

/// `tar` packing `entry` of `dir` into the `.tar.gz` `out`, its files owned
/// by 0:0 with no names: the packer's user and group stay on their machine
/// (Linux's GNU tar; elsewhere bsdtar, which spells them its own way).
pub fn tar_gz(out: &Path, dir: &Path, entry: &str) -> Command {
    let mut tar = Command::new("tar");
    tar.arg("-czf").arg(out);
    if cfg!(target_os = "linux") {
        tar.args(["--owner=0", "--group=0", "--numeric-owner"]);
    } else {
        tar.args(["--uid", "0", "--gid", "0", "--numeric-owner"]);
    }
    tar.arg("-C").arg(dir).arg(entry);
    tar
}

/// The CLI bundle of build `b`: on Linux and macOS a `.tar.gz` whose
/// `install.sh` puts it on `PATH` (no menu entry), on Windows a `.zip`
/// holding `<id>.exe`; with how to install it.
fn cli(b: &Built) -> Result<(String, Vec<PathBuf>), String> {
    let dist = &b.dist;
    std::fs::create_dir_all(dist).map_err(|e| e.to_string())?;
    let name = cli_bundle_name(&b.app, b.platform);
    let windows = b.platform.os == "windows";
    let out = dist.join(format!("{name}.{}", if windows { "zip" } else { "tar.gz" }));
    if windows {
        whole(&out, |part| crate::bundle::windows_zip(&b.app, &b.binary, None, part))?;
    } else {
        let staging = dist.join(format!(".{}-cli-staging", b.app.id));
        _ = std::fs::remove_dir_all(&staging);
        let made = whole(&out, |part| tar_bundle(b, &name, &staging, part, false));
        _ = std::fs::remove_dir_all(&staging);
        made?;
    }
    let file = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut how = match windows {
        true => format!("install: unzip {file}; {}.exe is the program", b.app.id),
        false => format!("install: tar -xzf {file}, then run its install.sh (puts {} on PATH)", b.app.id),
    };
    let mut files = vec![out.clone()];
    // A server (a client-server app too, aio's `server-app`: served with no
    // window there): its supervisors' files beside it, the user's and the system's (`service`).
    if matches!(b.cfg.app.mode, aio::config::Mode::Server | aio::config::Mode::ClientServer) {
        let os = b.platform.os;
        for (file, text, install) in
            [crate::service::file(&b.app, os, &name), crate::service::system(&b.app, os, &name)].into_iter().flatten()
        {
            let p = dist.join(file);
            std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
            how = format!("{how}\n{install}");
            files.push(p);
        }
    }
    Ok((format!("{} ({:.1} MB)\n{how}", out.display(), size(&out)), files))
}

/// One `ax build` of an app at a time: two would pack over each other in
/// its `dist/`. `file` locked while the returned file is kept; a build
/// already holding it is waited for, and that is said.
fn one_build(file: &Path, name: &str) -> Result<std::fs::File, String> {
    let fail = |e: std::io::Error| format!("ax build: {}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let f = std::fs::File::create(file).map_err(fail)?;
    match f.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            eprintln!("ax build: another ax build of {name} is running: waiting for it");
            f.lock().map_err(fail)?;
        }
        Err(std::fs::TryLockError::Error(e)) => return Err(fail(e)),
    }
    Ok(f)
}

/// `ax build <app> --list`: the kinds and the app's targets.
pub fn list(name: &str) -> Result<String, String> {
    let (_, cfg) = app_of(&crate::dev::locate(&crate::dev::metadata()?, name)?)?;
    Ok(crate::fleet::list(name, &cfg.build.targets))
}

/// `ax build <app>`: each of its targets (`[build] targets`, or `select`:
/// `a,b`) on each of its platforms (`[build] platforms`, or `platforms`),
/// a failed one not stopping the rest. `smoke`: then every Linux artifact
/// (a Mac: server or CLI bundle) made for this machine, and each built on a
/// Mac there, is started and stopped as a user would (`smoke`). `aab`
/// (`--aab`): an Android target makes its bundle for Play too.
pub fn run(
    name: &str,
    select: Option<&str>,
    platforms: Option<&str>,
    smoke: crate::smoke::Smoke,
    aab: bool,
) -> Result<String, String> {
    use crate::smoke::Smoke;
    let meta = crate::dev::metadata()?;
    let (_, cfg) = app_of(&crate::dev::locate(&meta, name)?)?;
    let target_dir = meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?;
    let _one = one_build(&Path::new(target_dir).join("aio").join(format!("build-{name}.lock")), name)?;
    let smoke = if smoke == Smoke::Off && cfg.build.smoke { Smoke::On } else { smoke };
    let host = crate::platform::host()?;
    let names: Vec<&str> = match platforms {
        Some(p) => p.split(',').collect(),
        None => cfg.build.platforms.iter().map(String::as_str).collect(),
    };
    let fallback = if cfg.app.mode.has_window() { crate::fleet::Kind::Desktop } else { crate::fleet::Kind::Cli };
    // Each target across its own platforms, else [build] platforms.
    let mut plan = vec![];
    for t in crate::fleet::plan(name, &cfg.build.targets, select, fallback)? {
        let own: Vec<&str> = t.platforms.iter().map(String::as_str).collect();
        let on = crate::platform::resolve(if own.is_empty() { &names } else { &own }, host)?;
        plan.extend(crate::fleet::across(vec![t], &on));
    }
    // `all` (aio's --all-platforms): what this machine can't build is said
    // with why and left out, never a failure, and never quietly.
    let mut skipped = vec![];
    if names.iter().any(|n| n.trim() == "all") {
        let missing = missing_targets(&crate::platform::ALL.map(|p| p.triple));
        let has_target = |t: &str| !missing.contains(&t);
        plan.retain(|t| {
            let Some(p) = t.platform else { return true };
            let why = crate::platform::blocker(p, host, &has_target, &on_path)
                .filter(|_| !remote_mac(name, &meta, t).is_ok_and(|m| m.is_some()));
            let keep = why.is_none();
            skipped.extend(why.map(|w| format!("skipped {}: {w}", t.shown())));
            keep
        });
        for s in &skipped {
            eprintln!("ax build: {s}");
        }
    }
    let (apps, waits): (Vec<App>, Vec<crate::smoke::Wait>) = plan
        .iter()
        .map(|t| {
            app_of(&crate::dev::locate(&meta, &t.bin)?)
                .map(|(a, c)| (a, crate::smoke::Wait::of(&c.app.mode, t.kind != Kind::Cli)))
        })
        .collect::<Result<Vec<_>, String>>()?
        .into_iter()
        .unzip();
    let pairs: Vec<_> =
        plan.iter().zip(&apps).map(|(t, a)| (t, (a.id.as_str(), t.look.title.as_deref().unwrap_or(&a.name)))).collect();
    for w in crate::fleet::clashes(&pairs)? {
        eprintln!("ax build: {w}");
    }
    let (mut made, mut out, mut failed, mut records) = (vec![], vec![], vec![], vec![]);
    for t in &plan {
        let r = target(name, &meta, t, &mut made, smoke != Smoke::Off, aab);
        let application_id = match t.kind {
            Kind::Android => {
                let (a, c) = app_of(&crate::dev::locate(&meta, &t.bin)?)?;
                Some(crate::android::application_id_of(&a.id, c.app.port_of.as_deref(), &c.build.android))
            }
            _ => None,
        };
        records.push(crate::manifest::Target {
            label: t.shown(),
            kind: t.kind.name().into(),
            ok: r.is_ok(),
            application_id,
            files: r.as_ref().map(|(_, f)| f.clone()).unwrap_or_default(),
        });
        match r {
            Ok((lines, _)) => out.push(lines),
            Err(e) if plan.len() == 1 => {
                record(&meta, name, &records);
                return Err(e);
            }
            Err(e) => {
                let on = t.platform.map_or(String::new(), |p| format!(" --platforms {}", p.name));
                failed.push(format!("{}: {e}\n  alone: ax build {name} --targets {}{on}", t.shown(), t.label));
            }
        }
    }
    record(&meta, name, &records);
    out.extend(skipped);
    if !failed.is_empty() {
        out.push(format!("{} of {} targets failed:\n{}", failed.len(), plan.len(), failed.join("\n")));
        return Err(out.join("\n"));
    }
    if smoke != Smoke::Off {
        // Every Linux artifact made for this machine: the bundle (a CLI's
        // too), the .deb, the AppImage; a Windows bundle on the Windows
        // machine AIO_WINDOWS_SSH names.
        let ids: Vec<(&str, crate::smoke::Wait)> = apps.iter().map(|a| a.id.as_str()).zip(waits).collect();
        let windows = std::env::var_os(crate::smoke::WINDOWS_ENV).is_some_and(|v| !v.is_empty());
        let here: Vec<(&PathBuf, (&str, crate::smoke::Wait))> = records
            .iter()
            .zip(&ids)
            .zip(&plan)
            .filter(|(_, t)| t.platform.is_none_or(|p| p == host || (windows && p.os == "windows")))
            .flat_map(|((r, id), _)| r.files.iter().map(move |f| (f, *id)))
            .filter(|(f, (id, wait))| {
                crate::smoke::startable(host.os, f, id, *wait) || (windows && crate::smoke::is_windows_zip(f))
            })
            .collect();
        // A macOS target built on a Mac was smoke-tested there.
        let on_mac = plan.iter().any(|t| remote_mac(name, &meta, t).is_ok_and(|m| m.is_some()));
        // Every other artifact is said, never skipped in silence.
        let unsmoked: Vec<String> = records
            .iter()
            .zip(&plan)
            .filter(|(_, t)| !remote_mac(name, &meta, t).is_ok_and(|m| m.is_some()))
            .flat_map(|(r, t)| r.files.iter().map(move |f| (f, t.platform.unwrap_or(host).os)))
            .filter(|(f, _)| !here.iter().any(|(h, _)| h == f) && !crate::smoke::supervisor_file(f))
            .map(|(f, os)| {
                let file = f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned());
                format!("not smoke-tested: {file}: {}", crate::smoke::not_started(host.os, os, f))
            })
            .collect();
        let strict_miss = smoke == Smoke::Strict && !unsmoked.is_empty();
        out.extend(unsmoked);
        if strict_miss {
            out.push("--smoke-strict: every artifact must be smoke-tested here".into());
            return Err(out.join("\n"));
        }
        match (here.is_empty(), on_mac) {
            (true, true) => return Ok(out.join("\n")),
            (true, false) => {
                return Err("--smoke starts a Linux bundle, .deb or AppImage, or a macOS app's zip or a \
                            server's or CLI's bundle, of this machine: build one there (a macOS one \
                            on its Mac: [build.macos] host or AIO_MACOS_SSH); a Windows bundle on \
                            Windows (AIO_WINDOWS_SSH names one)"
                    .into());
            }
            _ => {}
        }
        eprintln!("{}", out.join("\n"));
        // One report per artifact, each named by its file.
        let named = |f: &Path, id: &str, r: String| {
            let file = f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned());
            r.replacen(&format!("smoke {id}:"), &format!("smoke {file}:"), 1)
        };
        return here
            .iter()
            .map(|(f, (id, wait))| {
                match crate::smoke::is_windows_zip(f) {
                    true => crate::smoke::windows(f, id, *wait),
                    false => crate::smoke::run(f, id, *wait),
                }
                .map(|r| named(f, id, r))
                .map_err(|e| named(f, id, e))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|r| r.join("\n"));
    }
    Ok(out.join("\n"))
}

/// Write `dist/<id>.manifest.json` for this build of `name`, saying what
/// the last one tells about it.
/// The manifest `ax build <name>` wrote at `since` or later (`ax build --json`).
pub fn manifest_of(name: &str, since: std::time::SystemTime) -> Option<serde_json::Value> {
    let meta = crate::dev::metadata().ok()?;
    let (app, cfg) = app_of(&crate::dev::locate(&meta, name).ok()?).ok()?;
    let file = crate::manifest::path(&dist(Path::new(meta["workspace_root"].as_str()?), &cfg), &app.id);
    std::fs::metadata(&file).and_then(|m| m.modified()).ok().filter(|t| *t >= since)?;
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn record(meta: &serde_json::Value, name: &str, targets: &[crate::manifest::Target]) {
    let wrote = (|| -> Result<(), String> {
        let pkg = crate::dev::locate(meta, name)?;
        let app = app_of(&pkg)?.0;
        let dist = dist_of(meta, name)?;
        let tree = crate::manifest::tree(&pkg.dirs);
        if let Some((commit, Some(hash))) = &tree {
            eprintln!("ax build: built from a dirty tree ({commit}, edits {hash}): not a release");
        }
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let mut next =
            crate::manifest::manifest(&app.id, &app.name, &app.version, &tree, &aio::log::stamp(now), targets);
        // `ax release --no-build` releases only what was built to ship.
        next["release"] = crate::freeze::mode().word().into();
        let file = crate::manifest::path(&dist, &app.id);
        let prev = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for w in crate::manifest::warnings(&prev, &next) {
            eprintln!("ax build: {w}");
        }
        std::fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
        std::fs::write(&file, serde_json::to_string_pretty(&next).map_err(|e| e.to_string())? + "\n")
            .map_err(|e| e.to_string())
    })();
    if let Err(e) = wrote {
        eprintln!("ax build: no manifest: {e}");
    }
}

/// The Mac target `t` of app `name` is built on over SSH, if it is a macOS
/// one and this machine is no Mac: `[build.macos] host`, else `AIO_MACOS_SSH`.
fn remote_mac(name: &str, meta: &serde_json::Value, t: &Planned) -> Result<Option<crate::remote::Host>, String> {
    let for_mac = t.kind == Kind::Dmg || t.platform.is_some_and(|p| p.os == "macos");
    if !for_mac || crate::platform::host()?.os == "macos" {
        return Ok(None);
    }
    Ok(crate::remote::configured(app_of(&crate::dev::locate(meta, name)?)?.1.build.macos.host.as_deref()))
}

/// Build `t` of app `name` (its bundle once: `made` keeps what is built;
/// a macOS one away from a Mac on its Mac, smoke-tested there with
/// `smoke`: [`remote_mac`]; an Android one its bundle too with `aab`); how
/// to install what it made, and the files.
fn target(
    name: &str,
    meta: &serde_json::Value,
    t: &Planned,
    made: &mut Vec<Built>,
    smoke: bool,
    aab: bool,
) -> Result<(String, Vec<PathBuf>), String> {
    let host = crate::platform::host()?;
    if let Some(mac) = remote_mac(name, meta, t)? {
        if crate::freeze::mode() == crate::freeze::Mode::Quick {
            return Err(format!("--quick builds on this machine only, not on {}", mac.target));
        }
        let dist = dist_of(meta, name)?;
        let (how, files) = crate::remote::build(&mac, meta, name, &t.label, t.platform.map(|p| p.name), &dist, smoke)?;
        let mut lines: Vec<String> = files.iter().map(|f| format!("{} ({:.1} MB)", f.display(), size(f))).collect();
        lines.extend(how);
        return Ok((lines.join("\n"), files));
    }
    #[cfg(unix)]
    if t.kind == Kind::Deb {
        // Asked before the release build, not after it.
        crate::package::maintainer(app_of(&crate::dev::locate(meta, name)?)?.1.app.maintainer.as_deref())?;
    }
    let p = match t.kind {
        Kind::Android => {
            return android(&t.bin, crate::android::Ask { aab, ..crate::android::Ask::RELEASE });
        }
        Kind::Web => return crate::web::build(&t.bin, false).map(|(said, out)| (said, vec![out])),
        Kind::Ios => return crate::ios::build(&t.bin, false).map(|(said, out)| (said, vec![out])),
        Kind::Windows => t.platform.unwrap_or(windows()),
        Kind::Deb | Kind::AppImage if host.os != "linux" => {
            return Err(format!("{} is a Linux package: build it on Linux", t.kind.name()));
        }
        Kind::Dmg if host.os != "macos" => {
            return Err(format!(
                "a .dmg is made by hdiutil, which runs on a Mac: build it there, or name one ([build.macos] host, or {}=[user@]mac)",
                crate::remote::HOST_ENV
            ));
        }
        _ => t.platform.unwrap_or(host),
    };
    let of = |b: &Built| b.platform == p && b.look == t.look && b.binary.file_stem().is_some_and(|s| *s == *t.bin);
    let b = match made.iter().position(of) {
        Some(i) => &made[i],
        None => {
            made.push(compile(&t.bin, Some(p), None, &t.look)?);
            &made[made.len() - 1]
        }
    };
    match t.kind {
        Kind::Deb | Kind::AppImage => package(t.kind, b),
        Kind::Dmg => dmg(b),
        Kind::Cli => cli(b),
        _ => {
            let bundle = pack(b)?;
            let mut files = vec![bundle.clone()];
            if b.platform.os == "windows" {
                files.insert(0, bundle.with_extension("exe"));
            }
            let sizes: Vec<String> = files.iter().map(|f| format!("{} ({:.1} MB)", f.display(), size(f))).collect();
            Ok((
                format!("{}\n{}", sizes.join("\n"), crate::bundle::how_to_install(&b.app, b.platform.os, &bundle)),
                files,
            ))
        }
    }
}

fn size(p: &Path) -> f64 {
    std::fs::metadata(p).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0)
}

/// `--android`: the APKs `ask` names (each CPU type, `--debug`: debug
/// APKs, a dev copy); how to install them, and the files.
pub(crate) fn android(name: &str, ask: crate::android::Ask) -> Result<(String, Vec<PathBuf>), String> {
    let meta = crate::dev::metadata()?;
    let pkg = crate::dev::locate(&meta, name)?;
    let (app, cfg) = app_of(&pkg)?;
    let is_lib = |t: &&serde_json::Value| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "lib"));
    let lib = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["name"] == pkg.name.as_str())
        .flat_map(|p| p["targets"].as_array().into_iter().flatten())
        .find(is_lib)
        .and_then(|t| t["name"].as_str())
        .map(|n| n.replace('-', "_"))
        .ok_or_else(|| format!("{}: no lib target (src/lib.rs calling aio_shell::android_app!)", pkg.name))?;
    let target = meta["target_directory"].as_str().ok_or("cargo metadata: no target_directory")?;
    let root = meta["workspace_root"].as_str().ok_or("cargo metadata: no workspace_root")?;
    let debug = ask.debug;
    let flavour = if debug { "debug" } else { "release" };
    eprintln!("ax build: {} {} for Android ({flavour})…", app.name, app.version);
    crate::css::before(&pkg, "build")?;
    let dist = dist(Path::new(root), &cfg);
    let features = shell_features(&meta, &pkg.name, &cfg, false);
    let lib = crate::android::Lib { pkg: &pkg.name, lib: &lib, target_dir: Path::new(target), features: &features };
    let apks = crate::android::build(&app, &cfg, &app_dir(&pkg)?, &lib, &dist, ask)?;
    let how = |p: &Path| match p.extension().and_then(|e| e.to_str()) {
        Some("aab") => "upload it in Play Console: the app, Test and release, a track (internal testing first), \
                        Create new release (Play App Signing signs what phones get; this key only uploads: keep it)"
            .to_string(),
        _ if debug => format!("ax install {name} --android --apk {}", p.display()),
        _ => format!("ax install {name} --android"),
    };
    let lines: Vec<String> = apks.iter().map(|p| format!("{} ({:.1} MB): {}", p.display(), size(p), how(p))).collect();
    Ok((lines.join("\n"), apks))
}

/// The disk image of macOS build `b`, with how to install it.
fn dmg(b: &Built) -> Result<(String, Vec<PathBuf>), String> {
    let dist = &b.dist;
    let staging = dist.join(format!(".{}-dmg", b.app.id));
    _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let out = dist.join(format!("{}.dmg", bundle_name(&b.app, b.platform)));
    let made = crate::bundle::mac_app(
        &b.app,
        &b.cfg.mac_bundle_id(),
        &b.binary,
        b.runtime.as_deref(),
        &staging,
        b.cfg.build.macos.sign_identity.as_deref(),
    )
    .and_then(|app| crate::bundle::mac_dmg(&b.app, &app, &out));
    _ = std::fs::remove_dir_all(&staging);
    made?;
    let how = crate::bundle::how_to_install(&b.app, "macos", &out);
    Ok((format!("{} ({:.1} MB)\n{how}", out.display(), size(&out)), vec![out]))
}

/// A system package of Linux bundle `b`, with how to install it.
#[cfg(unix)]
fn package(kind: Kind, b: &Built) -> Result<(String, Vec<PathBuf>), String> {
    if kind == Kind::Deb {
        let p = crate::package::deb(b)?;
        let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        return Ok((format!("{} ({:.1} MB): sudo apt install ./{file}", p.display(), size(&p)), vec![p]));
    }
    let p = crate::package::appimage(b)?;
    Ok((format!("{} ({:.1} MB): run it as is", p.display(), size(&p)), vec![p]))
}

#[cfg(not(unix))]
fn package(kind: Kind, _: &Built) -> Result<(String, Vec<PathBuf>), String> {
    Err(format!("{} is built on Linux", kind.name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// aio's server-app: a browser-shown app that serves carries its page.
    /// A signing key never lands in the folder ax runs in (a repo).
    #[test]
    fn the_persons_folders_are_never_relative_to_where_ax_runs() {
        let of = |set: &[(&str, &str)]| {
            let env = |k: &str| set.iter().find(|(n, _)| *n == k).map(|(_, v)| v.into());
            own_dir("XDG_CONFIG_HOME", ".config", &env)
        };
        assert_eq!(of(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]), Path::new("/x"));
        assert_eq!(of(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")]), Path::new("/h/.config"));
        assert_eq!(of(&[("USERPROFILE", "/u")]), Path::new("/u/.config"), "Windows");
        assert!(of(&[]).is_absolute());
    }

    #[test]
    fn a_browser_app_that_serves_carries_its_web_build() {
        use aio::config::{Mode, Shown};
        assert!(page_built_in(Mode::ClientServer, Shown::Browser) && page_built_in(Mode::Server, Shown::Browser));
        assert!(!page_built_in(Mode::ClientServer, Shown::Window), "a window: its own page");
        assert!(!page_built_in(Mode::Standalone, Shown::Browser) && !page_built_in(Mode::Client, Shown::Browser));
    }

    /// A workspace of two apps on shared crates (docs/build/targets.md,
    /// "Two apps, one workspace"): each its own aio.toml, id, home and bundle.
    #[test]
    fn two_apps_of_one_workspace_build_each_as_itself() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let members = r#"["core", "desk", "desk/app", "phone", "phone/app"]"#;
        let mut files = vec![
            ("Cargo.toml".to_string(), format!("[workspace]\nresolver = \"3\"\nmembers = {members}\n")),
            ("core/Cargo.toml".into(), "[package]\nname = \"core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n".into()),
            ("core/src/lib.rs".into(), String::new()),
        ];
        for (app, id) in [("desk", "purse"), ("phone", "purse-lite")] {
            let pkg = |name: &str, deps: &str| {
                format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}\n"
                )
            };
            files.extend([
                (format!("{app}/Cargo.toml"), pkg(app, "core = { path = \"../core\" }")),
                (format!("{app}/src/lib.rs"), String::new()),
                (format!("{app}/aio.toml"), format!("[app]\nid = \"{id}\"\nname = \"{app}\"\n")),
                (
                    format!("{app}/app/Cargo.toml"),
                    pkg(&format!("{app}-app"), &format!("{app} = {{ path = \"..\" }}"))
                        + &format!("\n[[bin]]\nname = \"{id}\"\npath = \"src/main.rs\"\n"),
                ),
                (format!("{app}/app/src/main.rs"), "fn main() {}\n".into()),
            ]);
        }
        for (f, text) in &files {
            std::fs::create_dir_all(w.join(f).parent().unwrap()).unwrap();
            std::fs::write(w.join(f), text).unwrap();
        }
        let out = Command::new("cargo")
            .args(["metadata", "--format-version", "1", "--no-deps", "--offline"])
            .current_dir(w)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let host = crate::platform::host().unwrap();
        let mut bundles = vec![];
        for (app, id) in [("desk", "purse"), ("phone", "purse-lite")] {
            let pkg = crate::dev::locate(&meta, id).unwrap();
            let toml = std::fs::canonicalize(w.join(app).join("aio.toml")).unwrap();
            assert_eq!(std::fs::canonicalize(toml_of(&pkg).unwrap()).unwrap(), toml, "its own aio.toml");
            let found = aio_config::config::find(&pkg.dirs[0]).unwrap();
            assert_eq!(std::fs::canonicalize(found).unwrap(), toml, "the one aio::config!() builds in");
            let (made, cfg) = app_of(&pkg).unwrap();
            assert_eq!((made.id.as_str(), cfg.app.id.as_str()), (id, id));
            let shared = std::fs::canonicalize(w.join("core")).unwrap();
            assert!(pkg.dirs.iter().any(|p| std::fs::canonicalize(p).ok() == Some(shared.clone())), "{:?}", pkg.dirs);
            let plan = aio::paths::plan(id, None, &aio::paths::Ask::default(), &|_| None).unwrap();
            assert!(plan.data.ends_with(format!("apps/{id}/data")), "its own home: {}", plan.data.display());
            bundles.push(bundle_file(&made, host));
        }
        assert_ne!(bundles[0], bundles[1]);
        let target = w.join("target");
        for id in ["purse", "purse-lite"] {
            crate::dev::claim(&target, id, w).expect("one workspace, two binaries");
        }
    }

    #[test]
    fn force_cleans_the_apps_own_release_builds_on_each_target_built() {
        let m = ["notes".to_string(), "notes-app".to_string()];
        let a = clean_args(&m, &["x86_64-pc-windows-gnu"]);
        assert_eq!(a[0], ["clean", "--release", "-p", "notes", "-p", "notes-app"]);
        assert_eq!(a[1][6..], ["--target", "x86_64-pc-windows-gnu"]);
        assert_eq!(a.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_bundle_names_no_owner_of_the_machine_that_packed_it() {
        use std::io::Read;
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("notes-1.0.0")).unwrap();
        std::fs::write(d.path().join("notes-1.0.0/notes"), "bin").unwrap();
        let out = d.path().join("notes.tar.gz");
        assert!(tar_gz(&out, d.path(), "notes-1.0.0").status().unwrap().success());
        let mut raw = vec![];
        flate2::read::GzDecoder::new(std::fs::File::open(&out).unwrap()).read_to_end(&mut raw).unwrap();
        let (mut at, mut entries) = (0, 0);
        while raw.len() >= at + 512 && raw[at] != 0 {
            let h = &raw[at..at + 512];
            let field = |from: usize, n: usize| {
                String::from_utf8_lossy(&h[from..from + n]).trim_matches(['\0', ' ']).to_string()
            };
            let size = usize::from_str_radix(&field(124, 12), 8).unwrap();
            if !matches!(h[156], b'x' | b'g') {
                entries += 1;
                assert_eq!(
                    (field(108, 8).trim_start_matches('0'), field(116, 8).trim_start_matches('0')),
                    ("", ""),
                    "uid, gid 0"
                );
                assert_eq!((field(265, 32), field(297, 32)), (String::new(), String::new()), "no user or group name");
            }
            at += 512 + size.div_ceil(512) * 512;
        }
        assert!(entries >= 2, "the folder and its file");
    }

    #[test]
    fn a_second_build_of_an_app_waits_for_the_first() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("aio/build-notes.lock");
        let first = one_build(&file, "notes").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let f = file.clone();
        let second = std::thread::spawn(move || {
            let held = one_build(&f, "notes").unwrap();
            tx.send(()).unwrap();
            held
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "waits while the first runs");
        drop(first);
        rx.recv_timeout(std::time::Duration::from_secs(10)).expect("goes once the first ends");
        drop(second.join().unwrap());
        drop(one_build(&d.path().join("aio/build-other.lock"), "other").unwrap());
    }

    #[test]
    fn the_output_folder_is_out_else_build_out_else_dist() {
        let root = Path::new("/w");
        assert_eq!(out_in(root, None, None), Path::new("/w/dist"));
        assert_eq!(out_in(root, None, Some("out/bundles")), Path::new("/w/out/bundles"), "relative to the workspace");
        assert_eq!(out_in(root, None, Some("/srv/b")), Path::new("/srv/b"));
        assert_eq!(out_in(root, Some(Path::new("/tmp/o")), Some("x")), Path::new("/tmp/o"), "--out wins");
    }

    /// An app with a `[build.splash]` gets the shell's `native-splash`, a
    /// port its `port`, by whatever name it gave the shell; one without the
    /// shell, nothing.
    #[test]
    fn the_apps_aio_toml_turns_on_the_shells_updater_and_splash() {
        let meta = serde_json::json!({ "packages": [
            { "name": "notes-app", "dependencies": [{ "name": "aio-rs-shell", "rename": "aio-shell", "kind": null }] },
            { "name": "plain", "dependencies": [{ "name": "aio-rs-shell", "rename": null, "kind": null }] },
            { "name": "cli", "dependencies": [{ "name": "aio-rs", "kind": null }] },
        ]});
        let cfg = |more: &str| aio::config::Config::parse(&format!("[app]\nid = \"notes\"\n{more}")).unwrap();
        let (_, key) = aio::update::keygen().unwrap();
        let fed = cfg(&format!(
            "[capabilities]\nnetwork = [\"x.example\"]\n[updates]\nurl = \"https://x.example/notes\"\nkeys = [\"{key}\"]"
        ));
        assert!(shell_features(&meta, "notes-app", &cfg(""), true).is_empty(), "no feed, no splash: the template's");
        assert_eq!(shell_features(&meta, "notes-app", &fed, true), ["aio-shell/updates"], "a feed: the updater");
        assert_eq!(shell_features(&meta, "plain", &fed, false), ["aio-rs-shell/updates"], "Android and ax dev too");
        let splash = cfg("[build.splash]\nimage = \"assets/splash.png\"");
        assert_eq!(shell_features(&meta, "notes-app", &splash, true), ["aio-shell/native-splash"]);
        assert!(shell_features(&meta, "notes-app", &splash, false).is_empty(), "the OS's splash: a desktop release's");
        let port = cfg("port_of = \"ex-notes\"");
        assert_eq!(shell_features(&meta, "notes-app", &port, false), ["aio-shell/port"], "a port takes aio's handover");
        assert!(shell_features(&meta, "cli", &fed, true).is_empty(), "no shell, nothing to turn on");
    }

    /// What says which features an app's aio-rs-shell has: a checkout's
    /// manifest, else the locked version, else its tag or requirement, else
    /// this ax's own (everything).
    #[test]
    fn an_apps_shell_has_the_features_of_its_own_aio_rs() {
        let lock = |v: &str| {
            format!("[[package]]\nname = \"aio-rs-shell\"\nversion = \"{v}\"\nsource = \"git+https://x?tag=v{v}#c\"\n")
        };
        let shell = |has| Shell { name: "aio-shell".into(), has };
        let at = |v: &str| shell(has_of(None, Some(&lock(v)), None));
        assert!(at("0.5.0").has("door") && !at("0.5.0").has("port"), "a port on 0.5.0: no port");
        assert!(at("0.6.0").has("port") && at("0.6.4").has("door"));
        assert!(!at("0.4.2").has("door") && at("0.4.2").has("updates") && !at("0.2.0").has("updates"));
        assert!(at("0.1.0").has("dev") && !at("0.1.0").has("native-splash"));
        assert!(!at("0.1.0").has("air") && at("0.2.0").has("air"), "from the release's own manifest");
        assert_eq!(at("0.4.2").feature("door"), None);
        assert_eq!(at("0.6.4").feature("port").as_deref(), Some("aio-shell/port"));
        // A checkout: its manifest, whatever version it says.
        let checkout = "[package]\nname = \"aio-rs-shell\"\nversion = \"0.6.4\"\n[features]\ndev = []\ndoor = []\n";
        let c = shell(has_of(Some(checkout), Some(&lock("0.6.4")), None));
        assert!(c.has("door") && !c.has("port") && !c.has("updates"));
        // No lock yet: the manifest's tag, a registry's requirement; nothing: this ax's.
        assert_eq!(has_of(None, None, tag_of("git+https://x?tag=v0.4.2").as_deref()), Has::Version(vec![0, 4, 2]));
        assert_eq!(has_of(None, None, req_of("^0.5").as_deref()), Has::Version(vec![0, 5, 0]));
        assert_eq!(req_of("*"), None);
        assert_eq!(has_of(None, None, None), Has::Unknown);
        assert!(shell(Has::Unknown).has("port"));
        // A port on 0.5.0 builds without the handover rather than not at all.
        let port = aio::config::Config::parse("[app]\nid = \"notes\"\nport_of = \"ex-notes\"").unwrap();
        assert!(features_of(Some(&at("0.5.0")), &port, true).is_empty());
        assert_eq!(features_of(Some(&at("0.6.4")), &port, true), ["aio-shell/port"]);
    }

    /// Every shell feature ax passes is in [`SHELL_SINCE`], and this
    /// workspace's aio-shell has each: a new one can't reach an old app unsaid.
    #[test]
    fn the_shell_features_ax_passes_are_dated_by_the_release_that_added_them() {
        let manifest = include_str!("../../aio-shell/Cargo.toml");
        let Has::Declared(here) = has_of(Some(manifest), None, None) else { panic!("aio-shell's manifest") };
        let this = aio::update::parse_version(env!("CARGO_PKG_VERSION")).unwrap().0;
        for (f, since) in SHELL_SINCE {
            assert!(here.iter().any(|h| h == f), "aio-shell has no `{f}`");
            assert!(aio::update::parse_version(since).unwrap().0 <= this, "{f}: {since}");
        }
        for f in ["updates", "native-splash", "port", "door", "dev"] {
            assert!(SHELL_SINCE.iter().any(|(s, _)| *s == f), "`{f}` isn't dated in SHELL_SINCE");
        }
    }

    #[test]
    fn each_platform_bundles_electrons_build_for_it_and_says_what_went_short() {
        let slug = |n: &str| electron_slug(crate::platform::ALL.iter().find(|p| p.name == n).unwrap());
        assert_eq!(
            ["linux", "linux-arm64", "windows", "windows-arm64", "macos", "macos-arm64"].map(slug),
            ["linux-x64", "linux-arm64", "win32-x64", "win32-arm64", "darwin-x64", "darwin-arm64"]
        );
        let gone = ["locales/de.pak", "a/fr.lproj", "a/b/ja.lproj", "dxil.dll"].map(String::from);
        assert_eq!(trimmed(&gone), "3 locales, dxil.dll");
        assert_eq!(trimmed(&[]), "nothing");
    }

    #[cfg(unix)]
    #[test]
    fn what_was_built_keeps_its_bundled_runtime_when_packed_again() {
        let d = tempfile::tempdir().unwrap();
        let p = crate::platform::host().unwrap();
        let cfg = |t: &str| aio::config::Config::parse(&format!("[app]\nid = \"notes\"\n{t}")).unwrap();
        assert_eq!(kept_runtime(&cfg(""), d.path(), p), None, "a shared runtime is fetched at the first start");
        let bundled = cfg("[build]\nruntime = \"bundled\"");
        let rt = kept_runtime(&bundled, d.path(), p).unwrap();
        assert_eq!(rt, d.path().join(format!("aio/notes-electron-{}", aio::paths::electron_slug())));
        let app =
            App { id: "notes".into(), name: "Notes".into(), version: "1.0.0".into(), icon: None, schemes: vec![] };
        let b = Built {
            app,
            cfg: bundled,
            binary: d.path().join("notes"),
            dist: d.path().into(),
            platform: p,
            runtime: Some(rt.clone()),
            look: Default::default(),
        };
        let pkg = d.path().join("pkg");
        assert!(put_runtime(&b, &pkg).unwrap_err().contains("is gone"), "never packed without it");
        std::fs::create_dir_all(rt.join("locales")).unwrap();
        std::fs::write(rt.join("locales/en-US.pak"), "pak").unwrap();
        std::fs::create_dir_all(&pkg).unwrap();
        put_runtime(&b, &pkg).unwrap();
        assert!(pkg.join(aio_shell::runtime::BUNDLED).join("locales/en-US.pak").is_file());
    }

    fn notes(icon: bool) -> App {
        App {
            id: "notes".into(),
            name: "Notes".into(),
            version: "1.2.0".into(),
            icon: icon.then(|| PathBuf::from("icon.png")),
            schemes: vec![],
        }
    }

    #[test]
    fn the_menu_entry_names_the_window_class() {
        let e = desktop_entry(&notes(true), "/h/.local/bin/notes");
        assert!(e.contains("Exec=\"/h/.local/bin/notes\" %U\n") && e.contains("StartupWMClass=notes\n"), "{e}");
        assert!(e.contains("Icon=notes\n"));
        assert!(!desktop_entry(&notes(false), "x").contains("Icon="));
        let arm = crate::platform::of("linux", "aarch64").unwrap();
        assert_eq!(bundle_name(&notes(false), arm), "notes-1.2.0-linux-arm64");
        assert_eq!(bundle_name(&notes(false), windows()), "notes-1.2.0-windows-x64", "the one-click download's name");
        assert_eq!(bundle_file(&notes(false), windows()), "notes-1.2.0-windows-x64.zip");
        assert_eq!(bundle_file(&notes(false), arm), "notes-1.2.0-linux-arm64.tar.gz");
        let mac = crate::platform::of("macos", "aarch64").unwrap();
        assert_eq!(bundle_file(&notes(false), mac), "notes-1.2.0-macos-arm64.zip");
        assert!(!e.contains("MimeType") && !install_sh(&notes(true), "b", true).contains("xdg-mime"), "no schemes");
    }

    #[test]
    fn an_install_makes_the_app_its_schemes_handler_and_an_uninstall_takes_only_its_own() {
        let app = App { schemes: vec!["notes".into(), "nt+x".into()], ..notes(false) };
        let e = desktop_entry(&app, "/b/notes");
        assert!(e.contains("\nMimeType=x-scheme-handler/notes;x-scheme-handler/nt+x;\n"), "{e}");
        let sh = install_sh(&app, "b", true);
        assert!(sh.contains("  xdg-mime default notes.desktop x-scheme-handler/notes || true\n"), "{sh}");
        assert!(sh.contains("  xdg-mime default notes.desktop x-scheme-handler/nt+x || true\n"), "{sh}");
        assert!(!install_sh(&app, "b", false).contains("xdg-mime"), "a CLI has no menu entry to name");
        let list = "[Default Applications]\nx-scheme-handler/notes=notes.desktop\nx-scheme-handler/m=mail.desktop\n\
                    [Added Associations]\nx-scheme-handler/nt+x=notes.desktop;\nx-scheme-handler/q=notes.desktop;mail.desktop;\n\
                    x-scheme-handler/r=notes-old.desktop\ntext/plain=notes.desktop\n";
        assert_eq!(
            unregistered(list, "notes").as_deref(),
            Some(
                "[Default Applications]\nx-scheme-handler/m=mail.desktop\n[Added Associations]\n\
                 x-scheme-handler/q=notes.desktop;mail.desktop;\nx-scheme-handler/r=notes-old.desktop\ntext/plain=notes.desktop\n"
            ),
            "another app's, a shared line and a file type stay"
        );
        assert_eq!(unregistered("x-scheme-handler/m=mail.desktop\n", "notes"), None, "nothing to write");
    }

    #[test]
    fn identical_functions_are_folded_only_where_the_linker_is_lld() {
        let lld = ["-Clink-arg=-Wl,--icf=all", "-Clink-arg=-Wl,-O2"];
        assert_eq!(link_args("x86_64-unknown-linux-gnu", false), lld);
        assert_eq!(link_args("x86_64-unknown-linux-gnu", true)[..2], lld);
        assert_eq!(link_args("x86_64-unknown-linux-gnu", true)[2], "-Clink-arg=-Wl,-z,pack-relative-relocs");
        for t in ["aarch64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "aarch64-apple-darwin"] {
            assert!(link_args(t, true).is_empty(), "{t}");
        }
    }

    #[test]
    fn a_release_build_ships_no_build_machine_path() {
        let (home, cargo, root) = (Path::new("/u/ann"), Path::new("/u/ann/.cargo"), Path::new("/u/ann/src/app"));
        assert_eq!(
            remaps(Some(home), Some(cargo), root),
            [
                "--remap-path-prefix=/u/ann=~",
                "--remap-path-prefix=/u/ann/.cargo=/cargo",
                "--remap-path-prefix=/u/ann/src/app=/build"
            ],
            "the narrower last: rustc takes the last that matches"
        );
        assert_eq!(
            remaps(Some(Path::new("/")), None, root),
            ["--remap-path-prefix=/u/ann/src/app=/build"],
            "never all of /"
        );
        let mut c = Command::new("cargo");
        remap(&mut c, root);
        let said = format!("{:?} {:?}", c.get_args().collect::<Vec<_>>(), c.get_envs().collect::<Vec<_>>());
        assert!(said.contains("=/build"), "{said}");
        // A folder reached through a symlink: its real path is remapped too.
        #[cfg(unix)]
        {
            let d = tempfile::tempdir().unwrap();
            std::fs::create_dir(d.path().join("real")).unwrap();
            std::os::unix::fs::symlink(d.path().join("real"), d.path().join("link")).unwrap();
            let real = d.path().join("real").canonicalize().unwrap();
            let flags = remaps_here(&d.path().join("link"));
            for p in [d.path().join("link"), real] {
                let f = format!("--remap-path-prefix={}=/build", p.display());
                assert!(flags.contains(&f), "{f} in {flags:?}");
            }
        }
        // The build's own check: a binary that still holds the home is refused.
        let home = std::env::home_dir().unwrap().display().to_string();
        let bin = [b"\x00panicked at ".as_slice(), home.as_bytes(), b"/.cargo/registry/src/x.rs\x00"].concat();
        assert!(no_home_paths(&bin, Path::new("app")).unwrap_err().contains("1×"));
        assert_eq!(no_home_paths(b"\x00/cargo/registry/src/x.rs ~/src/a.rs\x00", Path::new("app")), Ok(()));
    }

    #[test]
    fn a_library_built_without_ax_is_built_again_not_shipped() {
        let d = tempfile::tempdir().unwrap();
        let home = std::env::home_dir().unwrap().display().to_string();
        std::fs::write(d.path().join(".cargo-lock"), "").unwrap();
        let unit = |n: &str| d.path().join(format!("build/{n}/1a/out/lib{n}-1a.rlib"));
        for (n, text) in [("ours", "/cargo/x.rs"), ("plain", &*format!("{home}/.cargo/x.rs"))] {
            std::fs::create_dir_all(unit(n).parent().unwrap()).unwrap();
            std::fs::write(unit(n), text).unwrap();
        }
        // The "build": links what is there, making a library that is not.
        let bin = d.path().join("app");
        let mut runs = 0;
        let mut link = || {
            runs += 1;
            if !unit("plain").exists() {
                std::fs::write(unit("plain"), "/cargo/x.rs").unwrap();
            }
            let text = ["ours", "plain"].map(|n| std::fs::read_to_string(unit(n)).unwrap()).concat();
            std::fs::write(&bin, text).map_err(|e| e.to_string())
        };
        // Never under another build's feet.
        let other = std::fs::File::open(d.path().join(".cargo-lock")).unwrap();
        other.lock().unwrap();
        assert!(made_clean_bin(&bin, &mut link).unwrap_err().contains("another build runs"));
        assert!(unit("plain").exists());
        drop(other);
        assert_eq!(made_clean_bin(&bin, &mut link), Ok(()));
        assert_eq!(made_clean_bin(&bin, &mut link), Ok(()));
        assert_eq!(runs, 4, "once held off, twice to clean it, once when clean");
        // The app's own path, no library's: refused, not built for ever.
        let mut runs = 0;
        let own = made_clean_bin(&bin, || {
            runs += 1;
            std::fs::write(&bin, &home).map_err(|e| e.to_string())
        });
        assert!(own.unwrap_err().contains("home path") && runs == 1);
    }

    #[test]
    fn relocations_are_packed_only_for_a_glibc_that_loads_them() {
        assert!(relr_loads("glibc 2.39\n") && relr_loads("glibc 2.36") && relr_loads("glibc 3.0"));
        for old in ["glibc 2.35", "glibc 2.17", "", "musl", "glibc x.y"] {
            assert!(!relr_loads(old), "{old}");
        }
    }

    #[test]
    fn an_app_over_its_size_budget_is_not_packed() {
        assert_eq!(weigh(12_340_000, Some(25.0), 10), Ok(None), "its own budget, not the usual size");
        assert_eq!(weigh(25_000_001, Some(25.0), 10), Err("25.0 MB is over its 25 MB budget".into()));
        assert_eq!(weigh(14_600_000, Some(14.5), 10), Err("14.6 MB is over its 14.5 MB budget".into()));
        assert_eq!(weigh(9_100_000, Some(9.0), 10), Err("9.1 MB is over its 9 MB budget".into()), "below the usual");
        assert_eq!(weigh(10_000_000, None, 10), Ok(None));
        assert_eq!(weigh(300_000_000, None, 10), Ok(Some("300.0 MB, bigger than most (under 10 MB)".into())), "told");
        let toml =
            |t: &str| aio::config::Config::parse(&format!("[app]\nid = \"relay\"\nname = \"Relay\"\n{t}")).unwrap();
        assert_eq!(usual_mb(&toml(""), "linux"), USUAL_MB);
        let server = "mode = \"server\"\n[server]\nlisten = \"127.0.0.1:8080\"\n";
        assert_eq!(usual_mb(&toml(server), "macos"), SERVER_USUAL_MB, "a server: 8 MB");
        assert_eq!(usual_mb(&toml(server), "windows"), 12, "half again on Windows");
        assert_eq!(usual_mb(&toml(""), "windows"), 15);
        let own = toml("[build]\nbudget_mb = \"14.5MB\"\n[build.android]\nbudget_mb = 25\n");
        assert_eq!((own.build.budget_mb, own.build.android.budget_mb), (Some(14.5), Some(25.0)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn install_then_uninstall_for_this_user_only() {
        let d = tempfile::tempdir().unwrap();
        let (home, src) = (d.path().join("home dir"), d.path().join("src"));
        std::fs::create_dir_all(&src).unwrap();
        let fake_bin = src.join("notes-built");
        // It says "hi", and notes in `$HOME/asked` what it was asked
        // (uninstall.sh asks `--uninstall` of it first).
        std::fs::write(&fake_bin, "#!/bin/sh\n[ -n \"${1:-}\" ] && echo \"$1\" >> \"$HOME/asked\"\necho hi\n").unwrap();
        std::fs::write(src.join("icon.png"), b"png").unwrap();
        let app = App { icon: Some(src.join("icon.png")), ..notes(true) };
        let bundle = bundle_name(&app, crate::platform::host().unwrap());
        let dir = stage(&app, &bundle, &fake_bin, &d.path().join("stage"), true).unwrap();
        // An offline build's runtime beside the binary goes along.
        std::fs::create_dir_all(dir.join("electron/locales")).unwrap();
        std::fs::write(dir.join("electron/locales/en-US.pak"), "us").unwrap();
        let run = |dir: &Path, script: &str, args: &[&str]| {
            let out = Command::new("sh")
                .arg(dir.join(script))
                .args(args)
                .env("HOME", &home)
                .env_remove("XDG_BIN_HOME")
                .env_remove("XDG_DATA_HOME")
                .env_remove("XDG_CACHE_HOME")
                .env_remove("AIORT_INSTALL_ROOT")
                .output()
                .unwrap();
            assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
        };
        let sh = |script: &str, args: &[&str]| run(&dir, script, args);
        sh("install.sh", &[]);
        let (bin, data) = (home.join(".local/bin/notes"), home.join(".local/share"));
        // aio-rt's homes, as `aio::paths` has them on this OS.
        let (tool, cache) = match cfg!(target_os = "macos") {
            true => (home.join("Library/Application Support/aio-rt"), home.join("Library/Caches/aio-rt")),
            false => (data.join("aio-rt"), home.join(".cache/aio-rt")),
        };
        let install = tool.join("install/notes");
        // a versioned dir, `current` → it, the command through `current`.
        assert_eq!(std::fs::read_link(install.join("current")).unwrap(), Path::new("versions/1.2.0"));
        assert_eq!(std::fs::read_link(&bin).unwrap(), install.join("current/notes"));
        assert_eq!(Command::new(&bin).output().unwrap().stdout, b"hi\n");
        assert!(install.join("versions/1.2.0/electron/locales/en-US.pak").exists());
        // The bundle whole, as an update stages one: what the first update patches.
        assert!(
            install.join("versions/1.2.0/notes.png").exists() && install.join("versions/1.2.0/install.sh").exists()
        );
        // Run again from that copy, it keeps it.
        run(&install.join("versions/1.2.0"), "install.sh", &[]);
        assert_eq!(Command::new(&bin).output().unwrap().stdout, b"hi\n");
        let rec: aio::serde_json::Value =
            aio::serde_json::from_slice(&std::fs::read(install.join("installed.json")).unwrap()).unwrap();
        assert_eq!(
            (rec["version"].as_str(), rec["source"].as_str()),
            (Some("1.2.0"), Some(format!("{bundle}.tar.gz")).as_deref())
        );
        let entry = std::fs::read_to_string(data.join("applications/notes.desktop")).unwrap();
        assert!(entry.contains(&format!("Exec=\"{}\"", bin.display())), "{entry}");
        assert!(data.join("icons/hicolor/256x256/apps/notes.png").exists());
        // Where `ax installed` and `ax remove` look for it.
        let env = |k: &str| (k == "HOME").then(|| home.clone());
        let places = crate::installed::Places::of(&env, &tool, cache.clone());
        assert!(crate::installed::list(&places, false).contains("notes"), "ax installed sees it");
        // The user's data is not the installer's to remove…
        let kept = tool.join("apps/notes/data");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::create_dir_all(cache.join("notes")).unwrap();
        let asked = home.join("asked");
        _ = std::fs::remove_file(&asked);
        sh("uninstall.sh", &[]);
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), "--uninstall\n", "the app cleans the shared store first");
        assert!(!bin.exists() && !install.exists() && !data.join("applications/notes.desktop").exists());
        assert!(!data.join("icons/hicolor/256x256/apps/notes.png").exists());
        assert!(kept.exists());
        assert!(!cache.join("notes").exists(), "its cache is made again: it goes");
        // …unless they ask: `--data`.
        sh("install.sh", &[]);
        sh("uninstall.sh", &["--data"]);
        assert!(!kept.exists() && !install.exists() && !cache.join("notes").exists());
        // ax remove takes what install.sh put there.
        sh("install.sh", &[]);
        crate::installed::remove(&places, "notes", false).unwrap();
        assert!(!install.exists() && std::fs::symlink_metadata(&bin).is_err());
        // AIORT_INSTALL_ROOT (aio's AIO_INSTALL_ROOT): the versions there, the command too.
        let opt = d.path().join("opt");
        let rooted = |script: &str| {
            let out =
                Command::new("sh").arg(dir.join(script)).env("HOME", &home).env("AIORT_INSTALL_ROOT", &opt).output();
            assert!(out.unwrap().status.success(), "{script}");
        };
        rooted("install.sh");
        assert_eq!(std::fs::read_link(&bin).unwrap(), opt.join("notes/current/notes"));
        assert!(!install.exists(), "nothing in the default place");
        rooted("uninstall.sh");
        assert!(!opt.join("notes").exists() && !bin.exists());
        // A CLI: on PATH through `current` as well, and nowhere in the menu.
        let cli = stage(&app, &format!("{bundle}-cli"), &fake_bin, &d.path().join("cli"), false).unwrap();
        assert!(!cli.join("notes.png").exists());
        run(&cli, "install.sh", &[]);
        assert_eq!(Command::new(&bin).output().unwrap().stdout, b"hi\n");
        assert!(
            !data.join("applications/notes.desktop").exists()
                && !data.join("icons/hicolor/256x256/apps/notes.png").exists()
        );
        run(&cli, "uninstall.sh", &[]);
        assert!(!bin.exists() && !install.exists());
    }

    #[test]
    fn an_app_without_a_name_is_called_by_its_id() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("aio.toml"), "[app]\nid = \"notes\"\nversion = \"1.0.0\"\n").unwrap();
        let pkg = crate::dev::Pkg {
            name: "notes".into(),
            dirs: vec![d.path().into()],
            bin: d.path().join("notes"),
            version: "0.1.0".into(),
            app_version: "0.1.0".into(),
            dev_feature: None,
            door_feature: None,
            features: vec![],
            shell: None,
        };
        let (app, _) = app_of(&pkg).unwrap();
        assert_eq!(app.name, "notes", "never `.app`, `Name=` or an empty title");
        assert!(desktop_entry(&app, "x").contains("\nName=notes\n"));
    }

    #[test]
    fn a_bundle_cut_short_leaves_the_last_one_whole() {
        let d = tempfile::tempdir().unwrap();
        let app =
            App { id: "notes".into(), name: "Notes".into(), version: "1.0.0".into(), icon: None, schemes: vec![] };
        let b = Built {
            app,
            cfg: aio::config::Config::parse("[app]\nid = \"notes\"\n").unwrap(),
            binary: d.path().join("gone"),
            dist: d.path().join("dist"),
            platform: windows(),
            runtime: None,
            look: Default::default(),
        };
        let out = b.dist.join(bundle_file(&b.app, b.platform));
        std::fs::create_dir_all(&b.dist).unwrap();
        std::fs::write(&out, "the last good build").unwrap();
        assert!(pack(&b).is_err(), "no binary to pack");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "the last good build");
        let left: Vec<_> = std::fs::read_dir(&b.dist).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, [out.file_name().unwrap()], "nothing half-made beside it");
        std::fs::write(&b.binary, "MZ").unwrap();
        pack(&b).unwrap();
        assert!(std::fs::read(&out).unwrap().starts_with(b"PK"), "the new bundle in its place");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_scripts_say_the_apps_name_as_written_and_never_run_it() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let fake_bin = d.path().join("notes-built");
        std::fs::write(&fake_bin, "#!/bin/sh\n").unwrap();
        let name = "Cash$Flow `touch ran` $(touch ran) it's \\n\nrm -rf x";
        let app = App { name: name.into(), ..notes(false) };
        let dir = stage(&app, "b", &fake_bin, &d.path().join("stage"), true).unwrap();
        let said = |script: &str| {
            let o = Command::new("sh")
                .arg(dir.join(script))
                .current_dir(d.path())
                .env("HOME", &home)
                .env_remove("XDG_BIN_HOME")
                .env_remove("XDG_DATA_HOME")
                .env_remove("XDG_CACHE_HOME")
                .env_remove("AIORT_INSTALL_ROOT")
                .output()
                .unwrap();
            assert!(o.status.success(), "{script}: {}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).into_owned()
        };
        let one_line = name.replace('\n', " ");
        assert!(said("install.sh").starts_with(&format!("{one_line} 1.2.0 is installed")));
        let entry = std::fs::read_to_string(home.join(".local/share/applications/notes.desktop")).unwrap();
        assert_eq!(entry, desktop_entry(&app, &home.join(".local/bin/notes").display().to_string()));
        assert!(said("uninstall.sh").starts_with(&format!("{one_line} is removed")));
        assert!(!d.path().join("ran").exists(), "the name was run");
    }

    #[test]
    fn a_cli_is_installed_on_path_and_named_apart_from_the_desktop_bundle() {
        let s = install_sh(&notes(true), "notes-1.2.0-linux-x64-cli", false);
        assert!(!s.contains(".desktop") && !s.contains("icons") && s.contains("is installed: $bin/notes.\""), "{s}");
        assert!(s.contains("\"source\":\"notes-1.2.0-linux-x64-cli.tar.gz\""), "{s}");
        assert!(install_sh(&notes(true), "b", true).contains("and in the app menu"));
        assert_eq!(cli_bundle_name(&notes(false), windows()), "notes-1.2.0-windows-x64-cli");
        assert!(!s.contains("mv -T"), "POSIX sh: macOS installs it too");
    }
}
