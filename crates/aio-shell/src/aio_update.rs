//! A port (`[app] port_of`) installed by its aio app's own updater takes
//! aio's handover as an aio build does (aio 1.0.28's `updates-boot.ts`):
//! the old build swapped the port in and wrote `<data>/update-pending.json`;
//! the port claims the first-boot token a folder swap left, counts its
//! boots in the marker, confirms once its window loaded (a server: once
//! booted) and, past [`MAX_BOOTS`] boots that never confirmed, puts the
//! aio build back as aio would and exits 1. Its data needs nothing: the
//! port reads and writes the aio app's own `state.db`.
use aio::serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// aio's relaunch flag: the old build's pid, gone before the port claims the home.
pub const RELAUNCH: &str = "--__aio-relaunch-after=";
/// Boots a new build gets before its update is rolled back (aio's `MAX_BOOT_ATTEMPTS`).
pub const MAX_BOOTS: u64 = 2;
const PENDING: &str = "update-pending.json";
const TOKEN: &str = "update-first-boot.json";
const FAILED: &str = "update-failed.json";
const TRUST: &str = "update-trust.json";
const MADE: &str = "update-artifacts.json";

/// aio's updater asking a staged release which Electron it starts from.
pub const ASK_RUNTIME: &str = "--aio-electron-runtime";

/// The answer to [`ASK_RUNTIME`] (aio's `parseElectronRuntimeAnswer`): its
/// own bundled runtime, else the shared one it pins, so aio fetches it into
/// the store both share before the swap. aio fetches it for a window
/// (`client` electron), and for a server or CLI only into a Windows folder
/// marked shared (aio's one-click `.exe` reads an install whole by it).
pub fn runtime_answer(window: bool) -> String {
    let client = if window { "electron" } else { "server" };
    let (version, sha) = (crate::runtime::VERSION, crate::runtime::pinned_sha(crate::runtime::VERSION));
    match (crate::runtime::bundled(), sha) {
        (Some(_), _) => json!({ "runtime": "bundled" }),
        (None, Some(sha)) => json!({ "runtime": "shared", "version": version, "sha256": sha, "client": client }),
        // No pin for this machine: fetched at its first start, as aio's own.
        (None, None) => json!({ "runtime": "shared", "client": client }),
    }
    .to_string()
}

/// The marker this boot judged: what [`confirm`] may confirm.
static JUDGED: OnceLock<(PathBuf, Value)> = OnceLock::new();

/// The pid in a launch's `--__aio-relaunch-after=<pid>` (pure).
pub fn relaunched_after(args: &[String]) -> Option<u32> {
    args.iter().take_while(|a| *a != "--").find_map(|a| a.strip_prefix(RELAUNCH)?.parse().ok())
}

/// What this boot does with aio's marker.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// No update in flight (or one for another build).
    None,
    /// Boot, the marker rewritten as this (its attempt counted).
    Boot(Value),
    /// The marker was confirmed by an earlier clean exit: confirm it now.
    Confirm,
    /// Booted too often without a confirm: put the aio build back.
    RollBack,
    /// aio's helper rolled this update back before this boot took its token: exit.
    Lost,
}

/// Whether `token` (the first-boot token's removal) was won, missing, or held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Token {
    Won,
    Missing,
}

/// aio's marker as it judges one: `from`, `to`, `previous` strings and a
/// number of `attempts`, else none (pure).
fn valid(m: &Value) -> bool {
    ["from", "to", "previous"].iter().all(|k| m[k].is_string()) && m["attempts"].is_number()
}

/// The verdict on `marker` for this build's `version`, its token claim and
/// aio's failed record (pure): aio's `judgePendingUpdate` and `judgePending`.
pub fn judge(marker: Option<&Value>, version: &str, token: Token, failed: Option<&Value>) -> Verdict {
    let Some(m) = marker.filter(|m| valid(m)) else { return Verdict::None };
    if m["to"] != version {
        return Verdict::None;
    }
    if m.get("confirmedAt").is_some() {
        return Verdict::Confirm;
    }
    let same = |f: &Value| f["startedAt"] == m["startedAt"] && f["to"] == m["to"];
    if token == Token::Missing && failed.is_some_and(same) {
        return Verdict::Lost;
    }
    let attempts = m["attempts"].as_u64().unwrap_or(0);
    if attempts >= MAX_BOOTS {
        return Verdict::RollBack;
    }
    let mut next = m.clone();
    next["attempts"] = (attempts + 1).into();
    Verdict::Boot(next)
}

fn read(p: &Path) -> Option<Value> {
    aio::serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// As aio writes its records: two-space JSON and a newline, whole or not at all.
fn write(p: &Path, v: &Value) -> io::Result<()> {
    let text = aio::serde_json::to_string_pretty(v).map_err(io::Error::other)?;
    aio::paths::write_atomic(p, format!("{text}\n").as_bytes(), false)
}

/// The first-boot token taken (aio's `claimFirstBoot`): removed, or not
/// there; a file held by a scanner is asked again for up to 2 s.
fn claim(data: &Path) -> io::Result<Token> {
    let mut last = None;
    for _ in 0..20 {
        match std::fs::remove_file(data.join(TOKEN)) {
            Ok(()) => return Ok(Token::Won),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Token::Missing),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(last.unwrap_or_else(|| io::Error::other("the first-boot token")))
}

/// What the start does next.
#[derive(Debug, PartialEq)]
pub enum Next {
    Run,
    /// Stop with this code: lost to aio's helper, or rolled back.
    Exit(i32),
}

/// Judge aio's marker in `data` (aio app `app`'s home's `data/`) at this
/// boot of `version`, as an aio build does before it serves.
pub fn on_start(data: &Path, app: &str, version: &str) -> Next {
    let marker = read(&data.join(PENDING));
    if marker.as_ref().is_none_or(|m| m["to"] != version) {
        return Next::Run;
    }
    let token = match claim(data) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "ERROR [aio] the aio update's first-boot token can't be taken ({e}): exiting, aio's helper puts the aio app back"
            );
            return Next::Exit(1);
        }
    };
    if token == Token::Won {
        carry_stamp(marker.as_ref());
    }
    let failed = read(&data.join(FAILED));
    let m = marker.expect("read above");
    let said = format!("aio update {} → {}", m["from"].as_str().unwrap_or("?"), version);
    match judge(Some(&m), version, token, failed.as_ref()) {
        Verdict::None => Next::Run,
        Verdict::Confirm => {
            _ = JUDGED.set((data.to_path_buf(), m));
            confirm();
            Next::Run
        }
        Verdict::Lost => {
            eprintln!(
                "ERROR [aio] {said} was rolled back by aio's helper before this boot: exiting, the aio app starts"
            );
            Next::Exit(1)
        }
        Verdict::Boot(next) => {
            eprintln!("INFO  [aio] verifying {said} (boot {}/{MAX_BOOTS})", next["attempts"]);
            if let Err(e) = write(&data.join(PENDING), &next) {
                eprintln!("ERROR [aio] {said}: boot not counted ({e})");
            }
            _ = JUDGED.set((data.to_path_buf(), next));
            Next::Run
        }
        Verdict::RollBack => match roll_back(data, app, &m) {
            Ok((back, started)) => {
                eprintln!(
                    "ERROR [aio] {said} never came up in {MAX_BOOTS} boots: {} {} {}",
                    m["from"].as_str().unwrap_or("?"),
                    if started { "goes back, and starts, once this exits:" } else { "is back; start it again:" },
                    back.display()
                );
                Next::Exit(1)
            }
            Err(e) => {
                eprintln!("ERROR [aio] ROLLBACK FAILED of {said}: {e} — this is still {version}");
                let mut kept = m;
                kept["rollbackFailed"] = e.to_string().into();
                _ = write(&data.join(PENDING), &kept);
                Next::Run
            }
        },
    }
}

/// A Windows folder install: the one-click `.exe`'s stamp in the new folder
/// too, or that `.exe` puts the aio app back over it (aio's claim does it).
fn carry_stamp(m: Option<&Value>) {
    let Some(m) = m else { return };
    let (Some(now), Some(prev)) = (m["artifact"].as_str(), m["previous"].as_str()) else { return };
    let (now, prev) = (Path::new(now).join(".aio-sfx-stamp"), Path::new(prev).join(".aio-sfx-stamp"));
    if !now.exists() && prev.is_file() {
        _ = std::fs::copy(prev, now);
    }
}

/// `old/<version>/<name>` beside `install` (aio's `oldCopyPath`), or
/// `old/<version>-failed/<name>` when that is taken; a macOS `.app` as
/// `<name>.noindex` (aio's `oldCopyName`: Finder shows a folder, Spotlight
/// skips it).
fn old_copy(install: &Path, version: &str) -> PathBuf {
    let dir = install.parent().unwrap_or(Path::new(".")).join("old");
    let mut name = install.file_name().unwrap_or_default().to_os_string();
    if cfg!(target_os = "macos") && install.extension().is_some_and(|e| e == "app") {
        name.push(".noindex");
    }
    let at = dir.join(version).join(&name);
    match at.exists() {
        true => dir.join(format!("{version}-failed")).join(name),
        false => at,
    }
}

fn mv(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::rename(from, to)
        .map_err(|e| io::Error::new(e.kind(), format!("{} → {}: {e}", from.display(), to.display())))
}

/// Put the aio build back as aio's `restoreArtifact` does, record the
/// failure as aio's next boot reads it, and forget the port's digest: where
/// the aio build is now, and whether it is started for the user (a folder,
/// put back by a helper once this process is gone, as aio's is).
fn roll_back(data: &Path, app: &str, m: &Value) -> io::Result<(PathBuf, bool)> {
    let at = |k: &str| m[k].as_str().map(PathBuf::from);
    let previous = at("previous").ok_or_else(|| io::Error::other("no previous build named"))?;
    let current = at("artifact").ok_or_else(|| io::Error::other("no install named"))?;
    let to = m["to"].as_str().unwrap_or_default();
    if !previous.exists() {
        return Err(io::Error::other(format!("the build to go back to is gone: {}", previous.display())));
    }
    let back = match (at("restoreTo"), current.is_symlink()) {
        // Renamed for the port: the aio build back under its own name.
        (Some(restore), _) => {
            mv(&previous, &restore)?;
            mv(&current, &old_copy(&current, to))?;
            point_menu(app, &current, &restore);
            restore
        }
        // A versioned install: its link back on the aio build.
        (None, true) => {
            let link = current
                .with_file_name(format!("{}.rollback", current.file_name().unwrap_or_default().to_string_lossy()));
            _ = std::fs::remove_file(&link);
            symlink(&previous, &link)?;
            std::fs::rename(&link, &current)?;
            current
        }
        // A Unix folder (a `.app`) renames in place, below.
        #[cfg(windows)]
        (None, false) if current.is_dir() => {
            folder_back(&current, &previous, &old_copy(&current, to))?;
            keep_failed(data, m)?;
            return Ok((current, true));
        }
        (None, false) => {
            let failed = old_copy(&current, to);
            mv(&current, &failed)?;
            if let Err(e) = mv(&previous, &current) {
                _ = mv(&failed, &current);
                return Err(e);
            }
            #[cfg(target_os = "macos")]
            launch_services(&failed, &current);
            current
        }
    };
    // aio's `dropVersionFolder`: `old/<from>/`, empty now, goes.
    _ = previous.parent().map(std::fs::remove_dir);
    keep_failed(data, m)?;
    Ok((back, false))
}

/// aio's `launchServices`: the `.app` set aside forgotten by LaunchServices
/// and Spotlight (macOS would open it for the app's links), the one put
/// back registered. Best effort: never what stops a rollback.
#[cfg(target_os = "macos")]
fn launch_services(aside: &Path, back: &Path) {
    const LSREGISTER: &str =
        "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    let run = |tool: &str, args: &[&std::ffi::OsStr]| {
        _ = std::process::Command::new(tool)
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    };
    run(LSREGISTER, &["-u".as_ref(), aside.as_os_str()]);
    run("/usr/bin/mdimport", &[aside.as_os_str()]);
    run(LSREGISTER, &["-f".as_ref(), back.as_os_str()]);
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn symlink(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::other("a versioned install is a Unix one"))
}

/// A folder install (Windows): it can't be moved while this process runs
/// from it, so a hidden PowerShell does it once this process is gone, as
/// aio's rollback hands it to its swap helper: this folder into `failed`,
/// the aio build's back in its place (each move tried for 30 s: a scanner
/// may hold a file), then its `run.bat` started.
#[cfg(windows)]
fn folder_back(current: &Path, previous: &Path, failed: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const SCRIPT: &str = r#"
$cur = $env:AIO_BACK_CUR; $prev = $env:AIO_BACK_PREV; $failed = $env:AIO_BACK_FAILED
try { Wait-Process -Id ([int]$env:AIO_BACK_PID) -Timeout 30 -ErrorAction Stop } catch {}
function Move-Retry($a, $b) {
  for ($i = 0; $i -lt 150; $i++) {
    try { Move-Item -LiteralPath $a -Destination $b -ErrorAction Stop; return $true } catch { Start-Sleep -Milliseconds 200 }
  }
  return $false
}
New-Item -ItemType Directory -Force -Path (Split-Path $failed) | Out-Null
if (Move-Retry $cur $failed) {
  if (Move-Retry $prev $cur) { $up = Split-Path $prev; if (-not (Get-ChildItem -Force $up)) { Remove-Item $up } }
  else { Move-Retry $failed $cur | Out-Null }
}
Start-Process -FilePath (Join-Path $cur 'run.bat') -WorkingDirectory $cur -WindowStyle Hidden
"#;
    // Encoded: a command line's quoting never reaches the script.
    let utf16: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let script = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, utf16);
    // As aio's `startWindowless`: no window but a console of its own (a
    // detached PowerShell exits without running a line), out of this
    // process's job where the job lets it (else ended with it).
    const NO_WINDOW_OWN_GROUP: u32 = 0x0800_0000 | 0x0000_0200;
    const BREAKAWAY: u32 = 0x0100_0000;
    let spawn = |flags| {
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-EncodedCommand", &script])
            .env("AIO_BACK_CUR", current)
            .env("AIO_BACK_PREV", previous)
            .env("AIO_BACK_FAILED", failed)
            .env("AIO_BACK_PID", std::process::id().to_string())
            .creation_flags(flags)
            // aio's `neutralCwd`: a helper started in the install (aio's
            // one-click `.exe` starts the app there) holds it, unmovable.
            .current_dir(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(drop)
    };
    spawn(NO_WINDOW_OWN_GROUP | BREAKAWAY).or_else(|_| spawn(NO_WINDOW_OWN_GROUP))
}

/// A one-click install's folder (`%LOCALAPPDATA%\aio-sfx\<name>\win-<arch>`)
/// says which version it holds (`.aio-sfx-version`, aio's
/// `stampSfxVersion`): aio's one-click `.exe` opened later then opens the
/// port, never installs its older payload over it.
#[cfg(windows)]
pub fn stamp_sfx(version: &str) {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    let named = |p: &Path, f: &dyn Fn(&str) -> bool| p.file_name().and_then(|n| n.to_str()).is_some_and(f);
    let sfx = dir.parent().and_then(Path::parent).is_some_and(|g| named(g, &|n| n.eq_ignore_ascii_case("aio-sfx")));
    if sfx && named(&dir, &|n| n.starts_with("win-")) {
        _ = std::fs::write(dir.join(".aio-sfx-version"), format!("{version}\n"));
    }
}

/// The menu entry aio's installer wrote (`<app>.desktop`), pointed back at
/// the aio build.
fn point_menu(app: &str, from: &Path, to: &Path) {
    let Some(apps) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
    else {
        return;
    };
    let entry = apps.join("applications").join(format!("{app}.desktop"));
    let (Ok(text), Some(from), Some(to)) = (std::fs::read_to_string(&entry), from.to_str(), to.to_str()) else {
        return;
    };
    if text.contains(from) {
        _ = aio::paths::write_atomic(&entry, text.replace(from, to).as_bytes(), false);
    }
}

/// aio's `keepFailed` and `forgetInstalledDigest`: the update's record kept
/// as failed (aio's next boot says so and dismisses the version), the
/// marker gone, the digest of what is installed forgotten.
fn keep_failed(data: &Path, m: &Value) -> io::Result<()> {
    let mut failed = m.clone();
    if let Some(o) = failed.as_object_mut() {
        o.remove("rollbackFailed");
    }
    write(&data.join(FAILED), &failed)?;
    std::fs::remove_file(data.join(PENDING))?;
    trust(data, &[("installedSha256", Value::Null), ("installedReleasedAt", Value::Null)]);
    Ok(())
}

/// `update-trust.json` with `set` merged in (null: the key removed), the
/// rest as it was (aio's pinned key, its channel).
fn trust(data: &Path, set: &[(&str, Value)]) {
    let p = data.join(TRUST);
    let mut t = read(&p).filter(Value::is_object).unwrap_or_else(|| json!({}));
    for (k, v) in set {
        match v.is_null() {
            true => _ = t.as_object_mut().map(|o| o.remove(*k)),
            false => t[*k] = v.clone(),
        }
    }
    if let Err(e) = write(&p, &t) {
        eprintln!("WARN  [aio] {}: {e}", p.display());
    }
}

/// The update this boot judged has come up (its window loaded; a server:
/// booted): it stays. aio's `confirmPendingUpdate`: the marker goes, the
/// installed digest is the port's.
pub fn confirm() {
    let Some((data, judged)) = JUDGED.get() else { return };
    let p = data.join(PENDING);
    let Some(m) = read(&p) else { return };
    if m["startedAt"] != judged["startedAt"] || m["to"] != judged["to"] {
        return;
    }
    if let Err(e) = std::fs::remove_file(&p) {
        return eprintln!("WARN  [aio] the aio update stays unconfirmed: {}: {e}", p.display());
    }
    let mut set = vec![("failedSwaps", Value::Null), ("refusedRelease", Value::Null)];
    if m["sha256"].is_string() {
        set.extend([("installedSha256", m["sha256"].clone()), ("installedReleasedAt", m["releasedAt"].clone())]);
    }
    trust(data, &set);
    if let Some(install) = m["artifact"].as_str() {
        sweep(data, Path::new(install));
    }
    eprintln!(
        "INFO  [aio] aio update {} → {} confirmed: the port runs on the aio app's data",
        m["from"].as_str().unwrap_or("?"),
        m["to"].as_str().unwrap_or("?")
    );
}

/// What aio's update made beside the install for its swap (its download,
/// the staged copy, its scratch: `update-artifacts.json`'s `temp` records)
/// gone once the update is confirmed, as aio's `sweepLeftovers` does: a
/// folder update's download is as big as the app. The kept-aside builds in
/// `old/` stay: the way back.
fn sweep(data: &Path, install: &Path) {
    let p = data.join(MADE);
    let Some(mut record) = read(&p) else { return };
    let Some(made) = record["made"].as_array_mut() else { return };
    made.retain(|r| {
        let at = r["path"].as_str().map(Path::new);
        let ours = r["role"] == "temp" && at.is_some_and(|a| a.parent() == install.parent() && a != install);
        if let (true, Some(at)) = (ours, at) {
            let gone = match std::fs::symlink_metadata(at) {
                Ok(m) if m.is_dir() => std::fs::remove_dir_all(at),
                Ok(_) => std::fs::remove_file(at),
                Err(e) => Err(e),
            };
            return gone.is_err_and(|e| e.kind() != io::ErrorKind::NotFound);
        }
        true
    });
    _ = write(&p, &record);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(attempts: u64) -> Value {
        json!({ "from": "1.2.0", "to": "1.3.0", "previous": "/a/old/1.2.0/x", "attempts": attempts, "startedAt": "t1" })
    }

    #[test]
    fn a_boot_is_counted_twice_then_rolled_back() {
        let j = |m: &Value| judge(Some(m), "1.3.0", Token::Won, None);
        assert_eq!(j(&marker(0)), Verdict::Boot(marker(1)));
        assert_eq!(j(&marker(1)), Verdict::Boot(marker(2)));
        assert_eq!(j(&marker(2)), Verdict::RollBack, "aio's third boot");
        // Another build's update, a marker aio wouldn't read, none: no business of this one.
        assert_eq!(judge(Some(&marker(0)), "1.4.0", Token::Won, None), Verdict::None);
        assert_eq!(judge(Some(&json!({ "to": "1.3.0" })), "1.3.0", Token::Won, None), Verdict::None);
        assert_eq!(judge(None, "1.3.0", Token::Missing, None), Verdict::None);
        let mut done = marker(1);
        done["confirmedAt"] = "t2".into();
        assert_eq!(j(&done), Verdict::Confirm);
    }

    #[test]
    fn a_token_aios_helper_took_first_means_exit() {
        let failed = json!({ "to": "1.3.0", "startedAt": "t1" });
        assert_eq!(judge(Some(&marker(0)), "1.3.0", Token::Missing, Some(&failed)), Verdict::Lost);
        // Its record of another update, or the token won: this boot counts.
        let other = json!({ "to": "1.3.0", "startedAt": "t0" });
        assert_eq!(judge(Some(&marker(0)), "1.3.0", Token::Missing, Some(&other)), Verdict::Boot(marker(1)));
        assert_eq!(judge(Some(&marker(0)), "1.3.0", Token::Won, Some(&failed)), Verdict::Boot(marker(1)));
    }

    #[test]
    fn the_relaunch_pid_is_read_before_a_bare_dash_dash() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(relaunched_after(&a(&["x", "--__aio-relaunch-after=42"])), Some(42));
        assert_eq!(relaunched_after(&a(&["--", "--__aio-relaunch-after=42"])), None);
        assert_eq!(relaunched_after(&a(&["--__aio-relaunch-after=x"])), None);
    }

    /// An aio install as its updater leaves it for a port: the port at the
    /// install's place, the aio build in `old/<from>/`, the marker.
    fn installed(dir: &Path, attempts: u64, restore: bool) -> (PathBuf, PathBuf, PathBuf) {
        let data = dir.join("home/data");
        std::fs::create_dir_all(&data).unwrap();
        let (install, aio) = (dir.join("apps/notes-1.3.0.AppImage"), dir.join("apps/old/1.2.0/notes-1.2.0.AppImage"));
        std::fs::create_dir_all(aio.parent().unwrap()).unwrap();
        std::fs::write(&install, "port").unwrap();
        std::fs::write(&aio, "aio").unwrap();
        let mut m = marker(attempts);
        m["artifact"] = install.to_str().unwrap().into();
        m["previous"] = aio.to_str().unwrap().into();
        m["sha256"] = "ab".into();
        if restore {
            m["restoreTo"] = dir.join("apps/notes-1.2.0.AppImage").to_str().unwrap().into();
        }
        write(&data.join(PENDING), &m).unwrap();
        write(&data.join(TRUST), &json!({ "key": { "x": "k" }, "installedSha256": "ab" })).unwrap();
        (data, install, aio)
    }

    #[test]
    fn a_port_that_never_comes_up_puts_the_aio_build_back() {
        // Renamed for the port: aio's build back under its own name, the port in old/1.3.0/.
        let d = tempfile::tempdir().unwrap();
        let (data, install, _) = installed(d.path(), 2, true);
        assert_eq!(on_start(&data, "notes", "1.3.0"), Next::Exit(1));
        assert_eq!(std::fs::read_to_string(d.path().join("apps/notes-1.2.0.AppImage")).unwrap(), "aio");
        assert_eq!(std::fs::read_to_string(d.path().join("apps/old/1.3.0/notes-1.3.0.AppImage")).unwrap(), "port");
        assert!(!install.exists() && !data.join(PENDING).exists());
        assert_eq!(read(&data.join(FAILED)).unwrap()["to"], "1.3.0", "aio's next boot reads why");
        assert_eq!(read(&data.join(TRUST)).unwrap(), json!({ "key": { "x": "k" } }), "its pin kept");
        // In place: the aio build back at the install's name.
        let d = tempfile::tempdir().unwrap();
        let (data, install, aio) = installed(d.path(), 2, false);
        assert_eq!(on_start(&data, "notes", "1.3.0"), Next::Exit(1));
        assert_eq!(std::fs::read_to_string(&install).unwrap(), "aio");
        assert!(!aio.exists());
        assert_eq!(std::fs::read_to_string(d.path().join("apps/old/1.3.0/notes-1.3.0.AppImage")).unwrap(), "port");
    }

    #[test]
    fn a_port_that_comes_up_confirms_its_update() {
        let d = tempfile::tempdir().unwrap();
        let (data, install, _) = installed(d.path(), 0, false);
        std::fs::write(data.join(TOKEN), "{}").unwrap();
        assert_eq!(on_start(&data, "notes", "1.3.0"), Next::Run);
        assert!(!data.join(TOKEN).exists(), "the token taken");
        assert_eq!(read(&data.join(PENDING)).unwrap()["attempts"], 1);
        let left = install.with_file_name("notes-1.3.0.AppImage.zip-1.3.0");
        std::fs::write(&left, "download").unwrap();
        let made = json!({ "made": [
            { "path": left.to_str().unwrap(), "role": "temp" },
            { "path": install.to_str().unwrap(), "role": "temp" },
            { "path": "/elsewhere/x", "role": "temp" },
        ]});
        write(&data.join(MADE), &made).unwrap();
        confirm();
        assert!(!data.join(PENDING).exists());
        assert!(!left.exists(), "aio's download beside the install, swept");
        let kept = read(&data.join(MADE)).unwrap()["made"].as_array().unwrap().len();
        assert_eq!(kept, 2, "the install itself and what isn't beside it stay");
        let t = read(&data.join(TRUST)).unwrap();
        assert_eq!((t["installedSha256"].as_str(), &t["key"]), (Some("ab"), &json!({ "x": "k" })));
        assert_eq!(std::fs::read_to_string(&install).unwrap(), "port");
    }
}
