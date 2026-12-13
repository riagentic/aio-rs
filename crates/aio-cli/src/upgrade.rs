//! `ax upgrade` and `ax uninstall` (aio's `am upgrade`, `am uninstall`): ax
//! itself from an aio-rs release (its install script, checked against the
//! release's `SHA256SUMS`, checks each archive's SHA-256 before anything
//! runs; `SHA256SUMS` itself checked against aio-rs's release key pinned in
//! `release.pub`), built from its tag when it has no files, or from a
//! checkout; or gone, the apps and their data untouched.
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the installers put ax: cargo's bin folder.
pub fn bin() -> PathBuf {
    std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cargo")))
        .unwrap_or_default()
        .join("bin")
}

fn exe_in(bin: &Path, name: &str) -> PathBuf {
    bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// aio-rs's release key (`ed25519:<base64>`), pinned at build time: the
/// public half of `AIO_RELEASE_KEY`, which signs every release's
/// `SHA256SUMS`. Empty in a build made before a key was pinned.
const RELEASE_PUB: &str = include_str!("../release.pub");

pub fn pinned() -> Option<&'static str> {
    Some(RELEASE_PUB.trim()).filter(|k| !k.is_empty())
}

/// Whether a release's `SHA256SUMS` may be trusted (pure): with a key
/// `pinned`, only when `sig` (`SHA256SUMS.sig`) is that key's signature of
/// `sums` (fail closed: no signature refuses); with none, `Ok` and the
/// warning to say (a build of ax from before the key).
pub fn trusted(pinned: Option<&str>, sums: &[u8], sig: Option<&str>) -> Result<Option<String>, String> {
    let Some(key) = pinned else {
        return Ok(Some("this ax has no release key pinned: the release is checked by SHA-256 only".into()));
    };
    match sig {
        None => Err("the release has no SHA256SUMS.sig (releases before 0.5.0 are unsigned): not run".into()),
        Some(sig) if aio::update::verify(key, sums, sig.trim()) => Ok(None),
        Some(_) => Err(format!("SHA256SUMS.sig is not aio-rs's release key's ({key}): not run")),
    }
}

/// Whether `sums` (`SHA256SUMS`) lists `file` with SHA-256 `sha` (pure).
pub fn listed(sums: &str, file: &str, sha: &str) -> bool {
    sums.lines().any(|l| l.split_once("  ").is_some_and(|(s, f)| s.eq_ignore_ascii_case(sha) && f.trim() == file))
}

/// `ax upgrade [version] [--aio dir]`: ax from release `to` (`latest`, the
/// default: the newest with files; none has them: the newest, built from its
/// tag), or built from the aio-rs checkout `checkout`.
pub fn upgrade(to: Option<&str>, checkout: Option<&Path>) -> Result<String, String> {
    if let Some(dir) = checkout {
        let cli = dir.join("crates/aio-cli");
        if !cli.join("Cargo.toml").is_file() {
            return Err(format!("--aio {}: no aio-rs checkout there (crates/aio-cli)", dir.display()));
        }
        build(Command::new("cargo").args(["install", "--path"]).arg(&cli), &dir.display().to_string())?;
        return Ok(format!("ax built from {} (a checkout's; plain `ax upgrade` returns to a release)", dir.display()));
    }
    let have = env!("CARGO_PKG_VERSION");
    let tags = match to.unwrap_or("latest") {
        "latest" => {
            let all = crate::create::newest_first(&crate::create::tags()?);
            if all.is_empty() {
                return Err("aio-rs has no release yet".into());
            }
            newer(all, have)
        }
        v => match crate::create::Aio::version(v, || Err("unused".into()))? {
            crate::create::Aio::Tag(t) => vec![t],
            _ => {
                return Err(format!(
                    "ax upgrade {v}: a release (0.4.0) or latest; a branch builds from source: \
                     cargo install --locked --git {} --branch {v} aio-rs-cli",
                    crate::create::REPO
                ));
            }
        },
    };
    let script = if cfg!(windows) { "install.ps1" } else { "install.sh" };
    let mut unready = Vec::new();
    for tag in tags {
        let version = tag.trim_start_matches('v');
        let url = crate::release::aio_release_url(version);
        let tmp = scratch(&std::env::temp_dir())?;
        let sums =
            aio_shell::runtime::download(&format!("{url}/SHA256SUMS"), &tmp.join("SHA256SUMS"), &mut |_, _| true);
        let r = match sums {
            // A tag whose release has no files (not published, or still being built): the one before it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                unready.push(tag.clone());
                Ok(false)
            }
            Err(e) => Err(e.to_string()),
            Ok(_) => signed(&url, &tmp).and_then(|()| install(&url, script, &tmp)).map(|()| true),
        };
        _ = std::fs::remove_dir_all(&tmp);
        if r? {
            return Ok(format!("ax {version} installed in {}", bin().display()));
        }
    }
    let Some(tag) = unready.first() else {
        return Ok(format!("ax {have} is up to date (ax upgrade {have} installs it again)"));
    };
    eprintln!(
        "ax upgrade: no release files for {}: building {tag} from source, which takes minutes \
         (no release signature covers it: it is what {} has at that tag)",
        unready.join(", "),
        crate::create::REPO
    );
    // Not in the folder ax runs in: an app's rust-toolchain.toml and .cargo/config.toml are the app's.
    let tmp = scratch(&std::env::temp_dir())?;
    let built = build(Command::new("cargo").args(from_tag(tag)).current_dir(&tmp), tag);
    _ = std::fs::remove_dir_all(&tmp);
    built.map(|()| format!("ax {} built from source in {}", tag.trim_start_matches('v'), bin().display()))
}

/// cargo's arguments that build ax from aio-rs's `tag` (pure).
fn from_tag(tag: &str) -> [&str; 6] {
    ["install", "--git", crate::create::REPO, "--tag", tag, "aio-rs-cli"]
}

/// Run `cargo`, a `cargo install` of ax from `what`, into [`bin`].
/// `--force`: cargo refuses to replace an ax the install script put there.
fn build(cargo: &mut Command, what: &str) -> Result<(), String> {
    let bin = bin();
    cargo.args(["--locked", "--force", "--root"]).arg(bin.parent().unwrap_or(&bin));
    replaceable(&bin)?;
    match cargo.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err(format!("cargo install from {what} failed (cargo said why, above); ax is as it was")),
        Err(e) => Err(format!("cargo install from {what}: cargo: {e}; ax is as it was")),
    }
}

/// Make the ax in `bin` replaceable while it runs: Windows keeps a running
/// program's file, so that moves aside and a copy takes its place (an
/// upgrade that fails, or is stopped, leaves an ax).
fn replaceable(bin: &Path) -> Result<(), String> {
    let (exe, old) = (exe_in(bin, "ax"), exe_in(bin, "ax.old"));
    if !cfg!(windows) || !exe.is_file() {
        return Ok(());
    }
    _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("{}: {e}", exe.display()))?;
    std::fs::copy(&old, &exe).map(drop).map_err(|e| {
        _ = std::fs::remove_file(&exe);
        _ = std::fs::rename(&old, &exe);
        format!("{}: {e}", exe.display())
    })
}

/// A new folder in `temp` for one release's files, this user's alone: in a
/// shared temp folder, nobody can swap the script between its check and its run.
fn scratch(temp: &Path) -> Result<PathBuf, String> {
    let tmp = temp.join(format!("ax-upgrade-{}", aio::uuid_v4().simple()));
    std::fs::create_dir(&tmp)
        .and_then(|()| aio::paths::private_dir(&tmp))
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    Ok(tmp)
}

/// The tags in `newest_first` newer than ax's version `have` (pure):
/// `latest` never goes back.
fn newer(newest_first: Vec<String>, have: &str) -> Vec<String> {
    newest_first.into_iter().filter(|t| aio::update::compare(t, have) == Some(std::cmp::Ordering::Greater)).collect()
}

/// The release at `url`'s `SHA256SUMS` (already in `tmp`) checked against
/// its signature and the pinned key ([`trusted`]).
fn signed(url: &str, tmp: &Path) -> Result<(), String> {
    let sums = std::fs::read(tmp.join("SHA256SUMS")).map_err(|e| format!("SHA256SUMS: {e}"))?;
    let at = tmp.join("SHA256SUMS.sig");
    let sig = match aio_shell::runtime::download(&format!("{url}/SHA256SUMS.sig"), &at, &mut |_, _| true) {
        Ok(_) => Some(std::fs::read_to_string(&at).map_err(|e| format!("SHA256SUMS.sig: {e}"))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{url}/SHA256SUMS.sig: {e}")),
    };
    if let Some(warn) = trusted(pinned(), &sums, sig.as_deref()).map_err(|e| format!("{url}: {e}"))? {
        eprintln!("ax upgrade: {warn}");
    }
    Ok(())
}

/// Get `script` of the release at `url` into `tmp` (its `SHA256SUMS`
/// already there), check it against those, and run it.
fn install(url: &str, script: &str, tmp: &Path) -> Result<(), String> {
    let sha = aio_shell::runtime::download(&format!("{url}/{script}"), &tmp.join(script), &mut |_, _| true)
        .map_err(|e| e.to_string())?;
    let sums = std::fs::read_to_string(tmp.join("SHA256SUMS")).map_err(|e| format!("SHA256SUMS: {e}"))?;
    if !listed(&sums, script, &sha) {
        return Err(format!("{url}/{script}: SHA-256 {sha} is not the release's (SHA256SUMS): not run"));
    }
    let mut run = match cfg!(windows) {
        true => {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
            c
        }
        false => Command::new("sh"),
    };
    run.arg(tmp.join(script)).env_remove("AIO_DOWNLOAD");
    replaceable(&bin())?;
    match run.status().is_ok_and(|s| s.success()) {
        true => Ok(()),
        false => Err(format!("{script} of {url} failed (it said why, above); ax is as it was")),
    }
}

/// `ax uninstall [--tools]`: ax out of cargo's bin folder `bin` (aio's `am
/// uninstall`); `--tools`: also what ax fetched and built: `tools/` in the
/// tool home `home`, ax's shared build folders (`target/` in aio's cache
/// home `cache`, unless the person named their own with `AIORT_TARGET_DIR`
/// or `CARGO_TARGET_DIR`) and ax 0.2's (`home/target`). Apps, their data
/// and installs stay.
pub fn uninstall(tools: bool, home: &Path, cache: &Path, bin: &Path) -> Result<String, String> {
    let exe = exe_in(bin, "ax");
    if !exe.is_file() {
        return Err(format!("no ax in {}: one built elsewhere goes with its folder", bin.display()));
    }
    _ = std::fs::remove_file(exe_in(bin, "ax.old"));
    let running = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()) == exe.canonicalize().ok();
    if cfg!(windows) && running {
        // A running program's file goes once it ends.
        let mut c = Command::new("cmd");
        c.arg("/C").arg(format!("ping -n 3 127.0.0.1 >NUL & del /F /Q \"{}\"", exe.display()));
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        c.spawn().map_err(|e| format!("cmd: {e}"))?;
    } else {
        std::fs::remove_file(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    }
    let mut gone = vec![exe.display().to_string()];
    if tools {
        // A CARGO_TARGET_DIR the person set is AIORT_TARGET_DIR by now (`dev::keep_persons_target`).
        let own_target = std::env::var_os(crate::dev::TARGET_DIR).is_none_or(|v| v.is_empty());
        let dirs = [Some(home.join("tools")), own_target.then(|| cache.join("target")), Some(legacy_target(home))];
        for d in dirs.into_iter().flatten() {
            if d.is_dir() {
                std::fs::remove_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
                gone.push(d.display().to_string());
            }
        }
    }
    let keep = if tools { "" } else { "; ax uninstall --tools also takes what it fetched and built" };
    Ok(format!(
        "removed {}\nyour apps, their data and installs stay (ax remove <app> takes one){keep}",
        gone.join(", ")
    ))
}

/// ax 0.2's shared build folder, in the tool home `home` (0.3 builds in
/// aio's cache home): `ax prune --yes` and `ax uninstall --tools` take it.
pub fn legacy_target(home: &Path) -> PathBuf {
    home.join("target")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_without_files_builds_from_its_own_tag() {
        assert_eq!(
            from_tag("v0.6.4").join(" "),
            format!("install --git {} --tag v0.6.4 aio-rs-cli", crate::create::REPO)
        );
    }

    #[test]
    fn an_ax_made_replaceable_is_still_there() {
        let d = tempfile::tempdir().unwrap();
        let ax = exe_in(d.path(), "ax");
        std::fs::write(&ax, "have").unwrap();
        for _ in 0..2 {
            assert_eq!(replaceable(d.path()), Ok(()));
            assert_eq!(std::fs::read_to_string(&ax).unwrap(), "have");
        }
    }

    #[test]
    fn the_script_runs_only_as_the_release_lists_it() {
        let sums = "abc123  install.sh\nDEF456  install.ps1\n";
        assert!(listed(sums, "install.sh", "abc123") && listed(sums, "install.ps1", "def456"));
        assert!(!listed(sums, "install.sh", "def456"), "another file's sum");
        assert!(!listed(sums, "install.sh", "abc12"), "a part of it");
        assert!(!listed("", "install.sh", "abc123"));
    }

    #[test]
    fn sums_run_only_signed_by_the_pinned_key() {
        let (pkcs8, key) = aio::update::keygen().unwrap();
        let (_, other) = aio::update::keygen().unwrap();
        let sums = b"abc123  install.sh\n";
        let sig = aio::update::sign_with(&pkcs8, sums).unwrap();
        assert_eq!(trusted(Some(&key), sums, Some(&sig)), Ok(None));
        assert!(trusted(Some(&key), sums, Some(&format!("{sig}\n"))).is_ok(), "the file's newline");
        assert!(trusted(Some(&other), sums, Some(&sig)).unwrap_err().contains("not aio-rs's"), "another key");
        assert!(trusted(Some(&key), b"def456  install.sh\n", Some(&sig)).is_err(), "other sums");
        assert!(trusted(Some(&key), sums, None).unwrap_err().contains("no SHA256SUMS.sig"), "fail closed");
        assert!(trusted(None, sums, None).unwrap().unwrap().contains("no release key"), "a build before the key");
    }

    #[test]
    fn the_pinned_key_is_a_key_or_none() {
        if let Some(k) = pinned() {
            assert!(aio_config::update::raw_key(k).is_ok(), "release.pub: {k}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_release_runs_from_a_new_folder_no_one_else_can_write() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        // Another user's folder under the name a run would take, open to all.
        let planted = d.path().join(format!("ax-upgrade-{}", std::process::id()));
        std::fs::create_dir(&planted).unwrap();
        std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o777)).unwrap();
        std::fs::write(planted.join("install.sh"), "planted").unwrap();
        let (a, b) = (scratch(d.path()).unwrap(), scratch(d.path()).unwrap());
        assert!(a != planted && a != b, "{a:?} {b:?}");
        assert_eq!(std::fs::read_dir(&a).unwrap().count(), 0);
        assert_eq!(std::fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn latest_never_goes_back() {
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(newer(tags(&["v0.5.0", "v0.4.1", "v0.4.0", "v0.3.0"]), "0.4.0"), ["v0.5.0", "v0.4.1"]);
        assert!(newer(tags(&["v0.4.0", "v0.3.0"]), "0.4.1").is_empty(), "a newer build stays");
        assert!(newer(tags(&["v0.4.0"]), "0.4.0").is_empty());
    }

    #[test]
    fn uninstall_takes_ax_and_with_tools_what_it_fetched_never_the_apps() {
        let d = tempfile::tempdir().unwrap();
        let (bin, home, cache) = (d.path().join("bin"), d.path().join("home"), d.path().join("cache"));
        assert!(uninstall(false, &home, &cache, &bin).unwrap_err().contains("no ax in"));
        let shared = cache.join("target/1.98.0/debug");
        for p in [bin.clone(), home.join("tools/dx"), home.join("target"), shared.clone(), home.join("apps/notes/data")]
        {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(exe_in(&bin, "ax"), "").unwrap();
        let said = uninstall(true, &home, &cache, &bin).unwrap();
        assert!(!exe_in(&bin, "ax").exists() && !home.join("tools").exists(), "{said}");
        assert!(!home.join("target").exists(), "ax 0.2's build folder: {said}");
        let own = std::env::var_os(crate::dev::TARGET_DIR).is_none_or(|v| v.is_empty());
        assert_eq!(shared.exists(), !own, "a named AIORT_TARGET_DIR is not ax's to take: {said}");
        assert!(home.join("apps/notes/data").is_dir() && said.contains("your apps, their data"), "{said}");
    }
}
