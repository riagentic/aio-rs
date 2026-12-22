//! The app started when the person logs in ([`start_at_login`]), in the
//! tray when asked (`--hidden`): the desktop's own per-user mechanism on
//! each OS, no service and no helper. Linux: an XDG autostart entry
//! (`~/.config/autostart/<id>.desktop`); macOS: a LaunchAgent
//! (`~/Library/LaunchAgents/<bundle id>.plist`); Windows: a value under
//! the user's `Run` key. Each names the program as it is installed now (an
//! AppImage's file, the app bundle's binary).
use std::io;
use std::path::{Path, PathBuf};

/// Start the app at login from now on (`on`), in the tray with no window
/// when `hidden` (the launch flag `--hidden`; give the app a tray, or it
/// starts minimized), or no longer (`on` false). Asked again, it replaces
/// its own entry: call it after an update moved the program. A contained
/// run (a test, `AIORT_NO_OPEN`) changes nothing and says so.
pub fn start_at_login(on: bool, hidden: bool) -> io::Result<()> {
    if aio::paths::in_sandbox() || std::env::var_os("AIORT_NO_OPEN").is_some_and(|v| !v.is_empty()) {
        return Err(io::Error::other("start at login is not changed in a contained run (a test, AIORT_NO_OPEN)"));
    }
    let app = app()?;
    #[cfg(windows)]
    return run_key(&app, on.then_some(hidden));
    #[cfg(not(windows))]
    set(
        &file(std::env::consts::OS, &home()?, config_home().as_deref(), &app),
        on.then(|| entry(std::env::consts::OS, &app, hidden)),
    )
}

/// Does the app start at login (its entry is there)?
pub fn starts_at_login() -> bool {
    let Ok(app) = app() else { return false };
    #[cfg(windows)]
    return reg(&["query", RUN_KEY, "/v", &app.id]).is_ok();
    #[cfg(not(windows))]
    home().is_ok_and(|h| file(std::env::consts::OS, &h, config_home().as_deref(), &app).exists())
}

/// The running app, as its entry names it.
#[derive(Clone, Debug)]
struct App {
    id: String,
    /// macOS: the LaunchAgent's label.
    label: String,
    name: String,
    exe: PathBuf,
}

fn app() -> io::Result<App> {
    let id = crate::instance::APP.get().map(|(id, _)| id.clone());
    let id = id.ok_or_else(|| io::Error::other("start at login: the app has not started (aio_shell::start)"))?;
    let label = crate::instance::BUNDLE_ID.get().cloned().unwrap_or_else(|| format!("aio.rt.{id}"));
    let name = crate::ASK_MOVE.get().map_or(id.clone(), |(title, _)| title.to_string());
    // The installed program: an AppImage's file, not its mount.
    let exe = match crate::update::appimage() {
        Some(a) => a,
        None => stable(std::env::current_exe()?),
    };
    Ok(App { id, label, name, exe })
}

/// The program by the path an update keeps: of an installed app
/// (`<home>/versions/<v>/<bin>`, the update's `<home>/current` beside them)
/// the one through `current`, else a login would start the version that
/// asked for good, or nothing once that is pruned.
fn stable(exe: PathBuf) -> PathBuf {
    let through = exe.parent().and_then(|v| {
        let versions = v.parent().filter(|d| d.ends_with("versions"))?;
        Some(versions.with_file_name("current").join(exe.file_name()?))
    });
    match through {
        Some(p) if std::fs::canonicalize(&p).ok() == std::fs::canonicalize(&exe).ok() => p,
        _ => exe,
    }
}

#[cfg(not(windows))]
fn home() -> io::Result<PathBuf> {
    std::env::home_dir().ok_or_else(|| io::Error::other("start at login: this user has no home folder"))
}

#[cfg(not(windows))]
fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where `os` keeps the entry (pure).
#[cfg_attr(windows, allow(dead_code))]
fn file(os: &str, home: &Path, config_home: Option<&Path>, app: &App) -> PathBuf {
    match os {
        "macos" => home.join("Library/LaunchAgents").join(format!("{}.plist", app.label)),
        _ => config_home
            .map_or(home.join(".config"), Path::to_path_buf)
            .join("autostart")
            .join(format!("{}.desktop", app.id)),
    }
}

/// The entry's text for `os` (pure): the program by its full path, never
/// through a shell.
#[cfg_attr(windows, allow(dead_code))]
fn entry(os: &str, app: &App, hidden: bool) -> String {
    let exe = app.exe.to_string_lossy();
    let plain = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>();
    if os == "macos" {
        let xml = |s: &str| plain(s).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let hidden = if hidden { "\n    <string>--hidden</string>" } else { "" };
        return format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  \
             <key>Label</key>\n  <string>{}</string>\n  <key>ProgramArguments</key>\n  <array>\n    \
             <string>{}</string>{hidden}\n  </array>\n  <key>RunAtLoad</key>\n  <true/>\n  \
             <key>ProcessType</key>\n  <string>Interactive</string>\n</dict>\n</plist>\n",
            xml(&app.label),
            xml(&exe)
        );
    }
    let hidden = if hidden { " --hidden" } else { "" };
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={}{hidden}\nTerminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        plain(&app.name),
        exec(&app.exe)
    )
}

/// `exe` as an Exec argument in quotes (the Desktop Entry spec) (pure): `"`,
/// `` ` ``, `$` and `\` escaped, that backslash written twice (a key's text has
/// an escape of its own, read first), and `%` doubled (a field code otherwise).
#[cfg_attr(windows, allow(dead_code))]
fn exec(exe: &Path) -> String {
    let mut quoted = String::from('"');
    for c in exe.to_string_lossy().chars().filter(|c| !c.is_control()) {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted + "\""
}

/// The app's file moved from `old` to `new` (an AppImage an update renamed):
/// its login entry, where it starts that file, follows.
#[cfg(target_os = "linux")]
pub(crate) fn follow(id: &str, old: &Path, new: &Path) {
    let Some(config) = config_home().or_else(|| Some(home().ok()?.join(".config"))) else { return };
    follow_in(&config.join("autostart").join(format!("{id}.desktop")), old, new);
}

#[cfg(target_os = "linux")]
fn follow_in(entry: &Path, old: &Path, new: &Path) {
    let Ok(text) = std::fs::read_to_string(entry) else { return };
    let next = text.replace(&format!("Exec={}", exec(old)), &format!("Exec={}", exec(new)));
    if next != text
        && let Err(e) = aio::paths::write_atomic(entry, next.as_bytes(), false)
    {
        eprintln!("WARN  [aio] {} still starts {} at login ({e})", entry.display(), old.display());
    }
}

/// Write the entry (its folder made), or take it away (`None`; gone
/// already is done).
#[cfg_attr(windows, allow(dead_code))]
fn set(file: &Path, entry: Option<String>) -> io::Result<()> {
    match entry {
        Some(text) => {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(file, text)
        }
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// The user's `Run` key: its values start at sign-in.
#[cfg(windows)]
pub(crate) const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Windows' own `reg`, with no console window; its error text on failure.
#[cfg(windows)]
fn reg(args: &[&str]) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW.
    let out = std::process::Command::new("reg").args(args).creation_flags(0x0800_0000).output()?;
    if out.status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!("reg {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim())))
}

/// The app's value under [`RUN_KEY`]: set (`Some(hidden)`) or deleted.
#[cfg(windows)]
fn run_key(app: &App, on: Option<bool>) -> io::Result<()> {
    match on {
        Some(hidden) => {
            let value = format!("\"{}\"{}", app.exe.display(), if hidden { " --hidden" } else { "" });
            reg(&["add", RUN_KEY, "/v", &app.id, "/t", "REG_SZ", "/d", &value, "/f"])
        }
        // Gone already is done.
        None if reg(&["query", RUN_KEY, "/v", &app.id]).is_err() => Ok(()),
        None => reg(&["delete", RUN_KEY, "/v", &app.id, "/f"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(exe: &str) -> App {
        App { id: "notes".into(), label: "com.example.notes".into(), name: "My Notes".into(), exe: exe.into() }
    }

    #[test]
    fn each_os_gets_its_own_login_entry_naming_the_program_whole() {
        let app = notes("/opt/My $Apps/100%/notes");
        let home = Path::new("/home/u");
        assert_eq!(file("linux", home, None, &app), Path::new("/home/u/.config/autostart/notes.desktop"));
        assert_eq!(file("linux", home, Some(Path::new("/cfg")), &app), Path::new("/cfg/autostart/notes.desktop"));
        assert_eq!(file("macos", home, None, &app), Path::new("/home/u/Library/LaunchAgents/com.example.notes.plist"));
        // One quoted argument: a space, `$` and `%` in the path stay the path's.
        assert_eq!(
            entry("linux", &app, true),
            "[Desktop Entry]\nType=Application\nName=My Notes\nExec=\"/opt/My \\\\$Apps/100%%/notes\" --hidden\n\
             Terminal=false\nX-GNOME-Autostart-enabled=true\n"
        );
        assert!(!entry("linux", &app, false).contains("--hidden"));
        let mac = entry("macos", &notes("/Applications/A&B.app/Contents/MacOS/notes"), true);
        assert!(mac.contains("<string>com.example.notes</string>") && mac.contains("<key>RunAtLoad</key>\n  <true/>"));
        assert!(mac.contains(
            "<string>/Applications/A&amp;B.app/Contents/MacOS/notes</string>\n    <string>--hidden</string>"
        ));
        // A name's line break can't add a key.
        let odd = App { name: "N\nExec=evil".into(), ..app };
        assert!(entry("linux", &odd, false).contains("Name=NExec=evil\nExec=\"/opt"));
    }

    /// The launch's own asks reach the runtime: `--hidden` shows no window
    /// (minimized with no tray to come back from) and no splash, and
    /// `--devtools` gives DevTools' keys, never a port.
    #[test]
    fn a_launch_asks_for_a_hidden_start_and_for_devtools_keys() {
        let ask = aio::paths::Ask::parse(&["--hidden".into(), "--devtools".into()]).unwrap();
        assert!(ask.hidden && ask.devtools && ask.cdp.is_none());
        let (main, run) = (include_str!("main.js"), include_str!("lib.rs"));
        assert!(run.contains(r#".args(hidden.then_some("--aio-hidden=1"))"#));
        assert!(run.contains(r#".args(devtools.then_some("--aio-devtools=1"))"#));
        assert!(
            main.contains(
                "if (W.isMain && arg('hidden') === '1') {\n        if (!tray || host === false) w.minimize()"
            )
        );
        assert!(main.contains("tell({ t: 'window', win: W.id, state: 'unseen' })"), "the views hear a hidden start");
        assert!(main.contains("if (!SPLASH || arg('hidden') === '1') return"));
        assert!(main.contains("SHELL.devtools || arg('devtools') === '1'"));
        // Asked or not, a build outside ax dev opens no port without the app's say.
        assert!(crate::switches::cdp(Some("9222"), None, false, false).is_err());
    }

    /// An installed app's entry names the program an update leaves in place.
    #[cfg(unix)]
    /// An update renames an AppImage: its login entry starts the new file.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_login_entry_follows_a_renamed_appimage() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (Path::new("/a $b/n-1.0.0.AppImage"), Path::new("/a $b/n-1.1.0.AppImage"));
        let app = |exe: &Path| App { id: "n".into(), label: "n".into(), name: "N".into(), exe: exe.into() };
        let f = d.path().join("n.desktop");
        std::fs::write(&f, entry("linux", &app(old), true)).unwrap();
        follow_in(&f, old, new);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), entry("linux", &app(new), true));
        // Another program's entry stays as it is.
        follow_in(&f, old, Path::new("/x"));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), entry("linux", &app(new), true));
    }

    #[cfg(unix)]
    #[test]
    fn an_installed_apps_login_entry_outlives_its_version() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("versions/1.0.0/notes");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert_eq!(stable(exe.clone()), exe, "no `current`: the program itself");
        std::os::unix::fs::symlink("versions/1.0.0", d.path().join("current")).unwrap();
        assert_eq!(stable(exe), d.path().join("current/notes"));
    }

    #[test]
    fn the_entry_is_written_replaced_and_taken_away() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("autostart/notes.desktop");
        set(&f, Some("a".into())).unwrap();
        set(&f, Some("b".into())).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "b");
        set(&f, None).unwrap();
        set(&f, None).unwrap();
        assert!(!f.exists());
        // A test's sandbox never touches the person's own autostart folder.
        let _box = aio::paths::sandbox().unwrap();
        assert!(start_at_login(true, false).unwrap_err().to_string().contains("contained run"));
    }
}
