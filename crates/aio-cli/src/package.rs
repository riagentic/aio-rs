//! System packages of a built app: `--deb` (installed system-wide by the
//! package manager, which then updates it: the app's own updater stays off)
//! and `--appimage` (one portable file). Like the bundle, neither carries the
//! shared runtime: the app fetches it once per machine.
use crate::build::{App, Built, desktop_entry};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The AppImage runtime (AppImage/type2-runtime, release 20251108): pinned
/// by the SHA-256 GitHub publishes for it.
const APPIMAGE_RUNTIME: &str = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-";

fn appimage_runtime_sha(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"),
        "aarch64" => Some("00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444"),
        _ => None,
    }
}

/// A Debian package name: lowercase letters, digits, `+ - .`.
pub fn deb_name(id: &str) -> String {
    id.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || "+-.".contains(c) { c } else { '-' }).collect()
}

/// A Debian version that sorts as the app's: `1.2.0-rc.1` → `1.2.0~rc.1`
/// (before `1.2.0`); `+build` dropped.
pub fn deb_version(v: &str) -> String {
    let v = v.split('+').next().unwrap_or(v);
    v.replacen('-', "~", 1)
}

/// Debian's word for CPU `arch` (`std::env::consts::ARCH`'s).
pub fn deb_arch(arch: &str) -> &str {
    match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        a => a,
    }
}

/// What the shared runtime (Electron) needs from the system.
const DEPENDS: &str = "libgtk-3-0t64 | libgtk-3-0, libnss3, libgbm1, libasound2t64 | libasound2, libxss1, libxtst6, \
                       libatspi2.0-0t64 | libatspi2.0-0, libsecret-1-0, xdg-utils";

/// `DEBIAN/control`; `window`: the app opens one, so it needs the
/// runtime's libraries (a server or a CLI needs none of them); `bundled`:
/// its runtime comes with it.
pub fn deb_control(app: &App, arch: &str, maintainer: &str, installed_kb: u64, window: bool, bundled: bool) -> String {
    let (depends, runtime) = match (window, bundled) {
        (true, false) => {
            (format!("Depends: {DEPENDS}\n"), " Its runtime (Electron) is fetched once per machine, on first start.")
        }
        (true, true) => (format!("Depends: {DEPENDS}\n"), " Its runtime (Electron) comes with it."),
        (false, _) => (String::new(), ""),
    };
    let name = app.name.replace('\n', " ");
    format!(
        "Package: {}\nVersion: {}\nArchitecture: {}\nMaintainer: {maintainer}\nInstalled-Size: {installed_kb}\n\
         {depends}Section: utils\nPriority: optional\nDescription: {name}\n {name} is an aio-rs app.{runtime}\n",
        deb_name(&app.id),
        deb_version(&app.version),
        deb_arch(arch),
    )
}

/// The AppArmor profile of a `.deb`'s bundled runtime (`/usr/lib/<id>/`
/// [`aio_shell::runtime::BUNDLED`]): its file under `/etc/apparmor.d` (named
/// as Ubuntu names its own: the path, dots for slashes) and its text. It lets
/// Chromium's sandbox make the user namespaces AppArmor restricts on Ubuntu
/// 23.10 and later, as Ubuntu's own profiles for browsers do, and confines
/// nothing (`unconfined`): the setuid-root helper, the other way, is never
/// made. The runtime finds it loaded ([`aio_shell::runtime::apparmor_profiled`]).
pub fn apparmor_profile(id: &str) -> (String, String) {
    let exe = format!("/usr/lib/{id}/{}/electron", aio_shell::runtime::BUNDLED);
    let file = exe[1..].replace('/', ".");
    let text = format!(
        r#"# Lets Chromium's sandbox in this app's runtime make user namespaces where
# AppArmor restricts them, as Ubuntu's own profiles for browsers do.
abi <abi/4.0>,
include <tunables/global>

profile {exe} flags=(unconfined) {{
  userns,

  include if exists <local/{file}>
}}
"#
    );
    (file, text)
}

/// `DEBIAN/postinst` and `DEBIAN/postrm` of a `.deb` with the runtime
/// bundled: the profile (shipped as `/usr/lib/<id>/apparmor-profile`) goes
/// into `/etc/apparmor.d` only where AppArmor's parser takes it (4.0 and
/// later; an older one, as Debian 12's, would fail on it at boot), loaded at
/// once unless in a chroot; removal unloads and deletes it.
pub fn deb_scripts(id: &str) -> (String, String) {
    let (file, _) = apparmor_profile(id);
    let dst = format!("/etc/apparmor.d/{file}");
    let postinst = format!(
        r#"#!/bin/sh
set -e
if [ "$1" = configure ] && command -v apparmor_parser >/dev/null 2>&1 \
  && apparmor_parser --skip-kernel-load --skip-cache /usr/lib/{id}/apparmor-profile >/dev/null 2>&1; then
  cp /usr/lib/{id}/apparmor-profile {dst}
  if [ "$(cat /sys/module/apparmor/parameters/enabled 2>/dev/null)" = Y ] \
    && ! {{ command -v ischroot >/dev/null 2>&1 && ischroot; }}; then
    apparmor_parser --replace {dst} >/dev/null 2>&1 || true
  fi
fi
"#
    );
    let postrm = format!(
        r#"#!/bin/sh
set -e
if [ "$1" = remove ] || [ "$1" = purge ]; then
  if [ -f {dst} ]; then apparmor_parser --remove {dst} >/dev/null 2>&1 || true; fi
  rm -f {dst} /var/cache/apparmor/*/{file}
fi
"#
    );
    (postinst, postrm)
}

fn sh(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{:?} failed: {}", cmd.get_program(), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn put(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().ok_or("no parent")?).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())
}

/// Every dir under `root` (and it) readable by all, as packages need,
/// whatever the umask made them.
fn open_dirs(root: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(root).map_err(|e| e.to_string())?.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            open_dirs(&e.path())?;
        }
    }
    Ok(())
}

fn dir_kb(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_kb(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len().div_ceil(1024)),
            _ => 0,
        })
        .sum()
}

/// `[app] maintainer` for a package (pure): set, and not a placeholder at
/// a domain reserved for examples (RFC 2606: `example.org`, `.invalid`, …),
/// as an older `ax create` wrote.
pub fn maintainer(m: Option<&str>) -> Result<&str, String> {
    let fix = "set maintainer = \"Name <email>\" under [app] in aio.toml (yours or your team's: the package's \
               maintainer, whom its users reach)";
    let m = m.map(str::trim).filter(|m| !m.is_empty()).ok_or_else(|| format!("--deb needs a maintainer: {fix}"))?;
    let host = m.rsplit_once('@').map_or("", |(_, h)| h.trim_end_matches('>').trim()).to_ascii_lowercase();
    let reserved = ["example.com", "example.org", "example.net"].contains(&host.as_str())
        || [".example", ".invalid", ".test", ".localhost", ".example.com", ".example.org", ".example.net"]
            .iter()
            .any(|t| host.ends_with(t))
        || ["invalid", "localhost"].contains(&host.as_str());
    match reserved {
        true => Err(format!("--deb: maintainer \"{m}\" is a placeholder: {fix}")),
        false => Ok(m),
    }
}

/// `dist/<pkg>_<version>_<arch>.deb`.
pub fn deb(b: &Built) -> Result<PathBuf, String> {
    let app = &b.app;
    let maintainer = maintainer(b.cfg.app.maintainer.as_deref())?;
    let dist = &b.dist;
    std::fs::create_dir_all(dist).map_err(|e| e.to_string())?;
    let root = dist.join(format!(".{}-deb", app.id));
    _ = std::fs::remove_dir_all(&root);
    let made = (|| {
        let (id, window) = (&app.id, b.cfg.app.mode.has_window());
        put(&root.join(format!("usr/lib/{id}/{id}")), &std::fs::read(&b.binary).map_err(|e| e.to_string())?, 0o755)?;
        crate::build::put_runtime(b, &root.join(format!("usr/lib/{id}")))?;
        // Its runtime's sandbox where AppArmor restricts user namespaces.
        if b.runtime.is_some() {
            put(&root.join(format!("usr/lib/{id}/apparmor-profile")), apparmor_profile(id).1.as_bytes(), 0o644)?;
            let (postinst, postrm) = deb_scripts(id);
            put(&root.join("DEBIAN/postinst"), postinst.as_bytes(), 0o755)?;
            put(&root.join("DEBIAN/postrm"), postrm.as_bytes(), 0o755)?;
        }
        std::fs::create_dir_all(root.join("usr/bin")).map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(format!("../lib/{id}/{id}"), root.join(format!("usr/bin/{id}")))
            .map_err(|e| e.to_string())?;
        // A menu entry and its icon only for an app with a window.
        if window {
            put(
                &root.join(format!("usr/share/applications/{id}.desktop")),
                desktop_entry(app, &format!("/usr/bin/{id}")).as_bytes(),
                0o644,
            )?;
        }
        if let Some(icon) = app.icon.as_ref().filter(|_| window) {
            let png = std::fs::read(icon).map_err(|e| e.to_string())?;
            put(&root.join(format!("usr/share/icons/hicolor/256x256/apps/{id}.png")), &png, 0o644)?;
            if let Ok(svg) = std::fs::read(icon.with_extension("svg")) {
                put(&root.join(format!("usr/share/icons/hicolor/scalable/apps/{id}.svg")), &svg, 0o644)?;
            }
        }
        // The devices of `[capabilities] usb`, open to the person at the machine.
        if let Some(rules) = aio_config::capabilities::udev_rules(id, &b.cfg.capabilities.usb) {
            put(&root.join(format!("usr/lib/udev/rules.d/70-{id}.rules")), rules.as_bytes(), 0o644)?;
        }
        let control = deb_control(app, b.platform.arch, maintainer, dir_kb(&root), window, b.runtime.is_some());
        put(&root.join("DEBIAN/control"), control.as_bytes(), 0o644)?;
        open_dirs(&root)?;
        let out =
            dist.join(format!("{}_{}_{}.deb", deb_name(id), deb_version(&app.version), deb_arch(b.platform.arch)));
        crate::build::whole(&out, |part| {
            sh(Command::new("dpkg-deb").args(["--root-owner-group", "-Zxz", "--build"]).arg(&root).arg(part))
        })?;
        Ok(out)
    })();
    _ = std::fs::remove_dir_all(&root);
    made
}

/// The pinned AppImage runtime for CPU `arch`, fetched once and checked
/// every time.
fn appimage_runtime(arch: &str) -> Result<Vec<u8>, String> {
    let want = appimage_runtime_sha(arch).ok_or_else(|| format!("no AppImage runtime for {arch}"))?;
    let cache = crate::build::cache_dir().join(format!("appimage/runtime-{arch}-{want}"));
    let ok = |b: &[u8]| aio::sha256::hex(&aio::sha256::Sha256::digest(b)) == want;
    if let Ok(b) = std::fs::read(&cache)
        && ok(&b)
    {
        return Ok(b);
    }
    let url = format!("{APPIMAGE_RUNTIME}{arch}");
    eprintln!("ax build: fetching the AppImage runtime (once): {url}");
    std::fs::create_dir_all(cache.parent().ok_or("no cache dir")?).map_err(|e| e.to_string())?;
    let tmp = cache.with_extension(format!("partial-{}", std::process::id()));
    // A host may answer 200 with a short page (a rate limit, a hiccup):
    // a wrong body is asked for again, twice, before it is an error.
    let mut r = Err(String::new());
    for attempt in 1..=3 {
        let got = aio_shell::runtime::download(&url, &tmp, &mut |_, _| true).map_err(|e| e.to_string());
        let size = std::fs::metadata(&tmp).map_or(0, |m| m.len());
        r = match got {
            Ok(sha) if sha == want => std::fs::rename(&tmp, &cache).map_err(|e| e.to_string()),
            Ok(sha) => Err(format!("{url}: {size} bytes, SHA-256 {sha}, expected {want}: not the pinned runtime")),
            Err(e) => Err(e),
        };
        _ = std::fs::remove_file(&tmp);
        match &r {
            Err(e) if attempt < 3 && e.contains("not the pinned runtime") => {
                eprintln!("WARN  ax build: {e}; asking again");
                std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
            }
            _ => break,
        }
    }
    r?;
    std::fs::read(&cache).map_err(|e| e.to_string())
}

/// `dist/<id>-<version>-<arch>.AppImage`.
pub fn appimage(b: &Built) -> Result<PathBuf, String> {
    let app = &b.app;
    let id = &app.id;
    let dist = &b.dist;
    std::fs::create_dir_all(dist).map_err(|e| e.to_string())?;
    let appdir = dist.join(format!(".{id}-AppDir"));
    let squash = dist.join(format!(".{id}.squashfs"));
    _ = std::fs::remove_dir_all(&appdir);
    _ = std::fs::remove_file(&squash);
    let made = (|| {
        let runtime = appimage_runtime(b.platform.arch)?;
        let binary = std::fs::read(&b.binary).map_err(|e| e.to_string())?;
        put(&appdir.join(format!("usr/bin/{id}")), &binary, 0o755)?;
        crate::build::put_runtime(b, &appdir.join("usr/bin"))?;
        std::os::unix::fs::symlink(format!("usr/bin/{id}"), appdir.join("AppRun")).map_err(|e| e.to_string())?;
        let entry = desktop_entry(app, id).replace(&format!("Exec=\"{id}\""), &format!("Exec={id}"));
        put(&appdir.join(format!("{id}.desktop")), entry.as_bytes(), 0o644)?;
        if let Some(icon) = &app.icon {
            put(&appdir.join(format!("{id}.png")), &std::fs::read(icon).map_err(|e| e.to_string())?, 0o644)?;
            std::os::unix::fs::symlink(format!("{id}.png"), appdir.join(".DirIcon")).map_err(|e| e.to_string())?;
            // The monogram's SVG too (aio's): sharp at any size the desktop asks.
            if let Ok(svg) = std::fs::read(icon.with_extension("svg")) {
                put(&appdir.join(format!("{id}.svg")), &svg, 0o644)?;
            }
        }
        open_dirs(&appdir)?;
        sh(Command::new("mksquashfs").arg(&appdir).arg(&squash).args([
            "-root-owned",
            "-noappend",
            "-no-xattrs",
            "-comp",
            "zstd",
            "-quiet",
        ]))?;
        let out = dist.join(format!("{id}-{}-{}.AppImage", app.version, b.platform.arch));
        let mut bytes = runtime;
        bytes.extend(std::fs::read(&squash).map_err(|e| e.to_string())?);
        // The runtime it needs, after the (compressed) image: an update gets
        // that before it swaps, so the first start never waits on a download.
        if b.runtime.is_none() {
            bytes.extend(aio_shell::runtime::pins_of(&binary));
        }
        crate::build::whole(&out, |part| put(part, &bytes, 0o755))?;
        Ok(out)
    })();
    _ = std::fs::remove_dir_all(&appdir);
    _ = std::fs::remove_file(&squash);
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_needs_a_real_maintainer_and_says_where_to_set_it() {
        assert_eq!(maintainer(Some("Notes Team <team@notes.dev>")), Ok("Notes Team <team@notes.dev>"));
        for none in [None, Some(""), Some("  ")] {
            let e = maintainer(none).unwrap_err();
            assert!(e.contains("needs a maintainer") && e.contains("under [app] in aio.toml"), "{e}");
        }
        for fake in [
            "Your Name <you@example.org>",
            "Maintainer <maintainer@example.invalid>",
            "A <a@EXAMPLE.COM>",
            "A <a@mail.example.net>",
            "A <a@x.test>",
            "A <a@localhost>",
        ] {
            assert!(maintainer(Some(fake)).unwrap_err().contains("is a placeholder"), "{fake}");
        }
        assert!(maintainer(Some("A <a@myexample.org>")).is_ok(), "a real domain that ends alike");
    }

    #[test]
    fn debian_names_and_versions_sort_like_the_app() {
        assert_eq!(deb_name("My_Notes"), "my-notes");
        assert_eq!(deb_version("1.2.0"), "1.2.0");
        assert_eq!(deb_version("1.2.0-rc.1+b7"), "1.2.0~rc.1", "a prerelease sorts before its release");
        let app =
            App { id: "notes".into(), name: "Notes".into(), version: "1.2.0".into(), icon: None, schemes: vec![] };
        let c = deb_control(&app, "aarch64", "Ann <ann@example.org>", 9000, true, false);
        assert!(c.starts_with("Package: notes\nVersion: 1.2.0\nArchitecture: arm64\n"), "{c}");
        assert_eq!(deb_arch("x86_64"), "amd64");
        assert!(
            c.contains("\nMaintainer: Ann <ann@example.org>\nInstalled-Size: 9000\n") && c.ends_with("first start.\n")
        );
    }

    #[test]
    fn only_a_windowed_apps_deb_needs_the_runtimes_libraries_and_has_a_menu_entry() {
        if std::process::Command::new("dpkg-deb").arg("--version").output().is_err() {
            eprintln!("skipped: no dpkg-deb on this machine");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("notes"), "#!/bin/sh\n").unwrap();
        for (mode, windowed) in [("standalone", true), ("server", false), ("cli", false)] {
            let listen = if mode == "server" { "[server]\nlisten = \"127.0.0.1:8080\"\n" } else { "" };
            let cfg =
                format!("[app]\nid = \"notes\"\nmode = \"{mode}\"\nmaintainer = \"Ann <ann@notes.dev>\"\n{listen}");
            let b = Built {
                app: App {
                    id: "notes".into(),
                    name: "Notes".into(),
                    version: "1.2.0".into(),
                    icon: None,
                    schemes: vec![],
                },
                cfg: aio::config::Config::parse(&cfg).unwrap(),
                binary: d.path().join("notes"),
                dist: d.path().join(mode),
                platform: crate::platform::host().unwrap(),
                runtime: None,
                look: Default::default(),
            };
            let deb = deb(&b).unwrap();
            let out = |args: &[&str]| {
                let o = std::process::Command::new("dpkg-deb").args(args).arg(&deb).output().unwrap();
                String::from_utf8_lossy(&o.stdout).into_owned()
            };
            assert_eq!(out(&["-c"]).contains("usr/share/applications/notes.desktop"), windowed, "{mode}");
            assert_eq!(out(&["-f"]).contains("Depends: libgtk-3-0"), windowed, "{mode}");
            assert!(out(&["-c"]).contains("./usr/bin/notes"), "{mode}: on PATH either way");
        }
    }

    /// Ubuntu 23.10+ restricts user namespaces through AppArmor: a `.deb`
    /// with the runtime bundled installs the profile that opens them to it
    /// alone (where the parser takes it), and its removal takes it away.
    #[test]
    fn a_deb_with_the_runtime_bundled_lets_its_sandbox_start_under_apparmor() {
        let (file, text) = apparmor_profile("notes");
        assert_eq!(file, "usr.lib.notes.electron.electron");
        assert!(
            text.contains("\nprofile /usr/lib/notes/electron/electron flags=(unconfined) {\n  userns,\n"),
            "{text}"
        );
        let (postinst, postrm) = deb_scripts("notes");
        assert!(
            postinst.contains("cp /usr/lib/notes/apparmor-profile /etc/apparmor.d/usr.lib.notes.electron.electron")
        );
        assert!(postrm.contains("rm -f /etc/apparmor.d/usr.lib.notes.electron.electron "), "{postrm}");
        let d = tempfile::tempdir().unwrap();
        for (name, body) in [("profile", &text), ("postinst", &postinst), ("postrm", &postrm)] {
            std::fs::write(d.path().join(name), body).unwrap();
        }
        for script in ["postinst", "postrm"] {
            let ok = std::process::Command::new("sh").arg("-n").arg(d.path().join(script)).status().unwrap();
            assert!(ok.success(), "{script} is valid sh");
        }
        // The parser of AppArmor 4 (Ubuntu 24.04), where there is one.
        let parsed = std::process::Command::new("apparmor_parser")
            .args(["--skip-kernel-load", "--skip-cache", "--quiet"])
            .arg(d.path().join("profile"))
            .output();
        match parsed {
            Ok(o) if Path::new("/etc/apparmor.d/abi/4.0").exists() => {
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr))
            }
            _ => eprintln!("skipped: no AppArmor 4 parser here"),
        }
        if std::process::Command::new("dpkg-deb").arg("--version").output().is_err() {
            return eprintln!("skipped: no dpkg-deb on this machine");
        }
        std::fs::write(d.path().join("notes"), "#!/bin/sh\n").unwrap();
        std::fs::create_dir(d.path().join("rt")).unwrap();
        std::fs::write(d.path().join("rt/electron"), "").unwrap();
        let cfg = "[app]\nid = \"notes\"\nmaintainer = \"Ann <ann@notes.dev>\"\n";
        let built = |runtime: Option<PathBuf>| Built {
            app: App { id: "notes".into(), name: "Notes".into(), version: "1.2.0".into(), icon: None, schemes: vec![] },
            cfg: aio::config::Config::parse(cfg).unwrap(),
            binary: d.path().join("notes"),
            dist: d.path().join(if runtime.is_some() { "bundled" } else { "shared" }),
            platform: crate::platform::host().unwrap(),
            runtime,
            look: Default::default(),
        };
        for runtime in [Some(d.path().join("rt")), None] {
            let deb = deb(&built(runtime.clone())).unwrap();
            let out = |args: &[&str]| {
                let o = std::process::Command::new("dpkg-deb").args(args).arg(&deb).output().unwrap();
                String::from_utf8_lossy(&o.stdout).into_owned()
            };
            let bundled = runtime.is_some();
            assert_eq!(out(&["-c"]).contains("./usr/lib/notes/electron/electron"), bundled);
            assert_eq!(out(&["-c"]).contains("./usr/lib/notes/apparmor-profile"), bundled);
            let info = out(&["-I"]);
            assert_eq!(info.contains(" postinst") && info.contains(" postrm"), bundled, "{info}");
            assert_eq!(info.contains("Its runtime (Electron) comes with it."), bundled, "{info}");
        }
    }

    #[test]
    fn the_appimage_runtime_is_pinned_per_arch() {
        assert_eq!(appimage_runtime_sha("x86_64").map(str::len), Some(64));
        assert_eq!(appimage_runtime_sha("riscv64"), None);
    }
}
