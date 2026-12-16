//! A server's supervisor files, beside its CLI bundle: one that runs it as
//! the user who installs it ([`file()`]: a systemd user unit, a launchd agent,
//! a Task Scheduler script) and one that runs it as a system service
//! ([`system`]: a systemd system unit, a launchd daemon, a Windows service),
//! started at boot with no one logged in, as an account of its own.
//! Each starts the installed binary again when it exits, after 5 s, but
//! for a stop: it sets `AIO_SUPERVISED=1` (`aio_shell::update::SUPERVISED`),
//! so an update exits (0) for the supervisor to start the new version,
//! never starting one of its own, and `AIO_STOP_STAYS_DOWN=1`, so a stop
//! (`ax stop`, SIGTERM) exits 143 (`aio::lifecycle::STAYS_DOWN`), on which
//! each ends its restarts (aio's contract). The port is the app's `[server]
//! listen`, so no flag pins it.
//!
//! Nothing of the build machine (its user, its home) is written in them.
use crate::build::{App, label};

/// The supervisor of `app` on `os` (`linux`, `macos`, `windows`), beside
/// its bundle `bundle`: its file name, its text and how to install it.
pub fn file(app: &App, os: &str, bundle: &str) -> Option<(String, String, String)> {
    let id = &app.id;
    Some(match os {
        "linux" => (
            format!("{bundle}.service"),
            systemd(app),
            format!(
                "service: mkdir -p ~/.config/systemd/user && cp {bundle}.service ~/.config/systemd/user/{id}.service \
                 && systemctl --user daemon-reload && systemctl --user enable --now {id} (loginctl enable-linger: \
                 it runs without a login too)"
            ),
        ),
        "macos" => (
            format!("{bundle}.plist"),
            launchd(app, false),
            format!(
                "service: cp {bundle}.plist ~/Library/LaunchAgents/app.aio.{id}.plist && launchctl bootstrap \
                 gui/$(id -u) ~/Library/LaunchAgents/app.aio.{id}.plist"
            ),
        ),
        "windows" => (
            format!("{bundle}.ps1"),
            // A BOM: Windows PowerShell 5.1 reads a file without one in the
            // ANSI code page, and the title may be any text.
            format!("\u{feff}{}", windows(app)),
            format!("service: powershell -ExecutionPolicy Bypass -File .\\{bundle}.ps1 -Install (as an administrator)"),
        ),
        _ => return None,
    })
}

/// The system service of `app` on `os` beside its bundle `bundle`, started
/// at boot with no login, as an account of its own: its file name, its text
/// and how to install it. A system install updates with its package (run
/// its install again), never by itself.
pub fn system(app: &App, os: &str, bundle: &str) -> Option<(String, String, String)> {
    let id = &app.id;
    Some(match os {
        "linux" => (
            format!("{bundle}.system.service"),
            system_unit(app),
            format!(
                "system service (starts at boot): tar -xzf {bundle}.tar.gz && sudo install -m 0755 {bundle}/{id} \
                 /usr/local/bin/{id} && sudo cp {bundle}.system.service /etc/systemd/system/{id}.service && sudo \
                 systemctl daemon-reload && sudo systemctl enable --now {id}"
            ),
        ),
        "macos" => (
            format!("{bundle}.system.plist"),
            launchd(app, true),
            format!(
                "system service (starts at boot; first a user _{id}, see aio-rs's \
                 docs/build/targets.md#as-a-system-service): tar -xzf {bundle}.tar.gz && sudo install -m 0755 \
                 {bundle}/{id} /usr/local/bin/{id} && sudo install -d -m 0700 -o _{id} /usr/local/var/{id} && sudo cp \
                 {bundle}.system.plist /Library/LaunchDaemons/app.aio.{id}.plist && sudo launchctl bootstrap system \
                 /Library/LaunchDaemons/app.aio.{id}.plist"
            ),
        ),
        "windows" => (
            format!("{bundle}.system.ps1"),
            format!("\u{feff}{}", windows_service(app)),
            format!(
                "system service (starts at boot): Expand-Archive {bundle}.zip .; powershell -ExecutionPolicy Bypass \
                 -File .\\{bundle}.system.ps1 -Install (as an administrator)"
            ),
        ),
        _ => return None,
    })
}

/// Linux's system unit (aio's `build-service`): as a user systemd makes
/// for it (`DynamicUser`, nothing of the build machine), its data in
/// `/var/lib/<id>`; the binary in `/usr/local/bin`.
fn system_unit(app: &App) -> String {
    let title = one_line(label(app)).replace('%', "%%");
    let id = &app.id;
    format!(
        "[Unit]
Description={title} (aio-rs)
Wants=network-online.target
After=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/{id}
# Any exit starts it again (an update exits 0), but a stop's 143;
# `systemctl stop {id}` holds too.
Restart=always
RestartPreventExitStatus=143
SuccessExitStatus=143
RestartSec=5
# A system user of its own, made by systemd; its data in /var/lib/{id}.
DynamicUser=yes
StateDirectory={id}
Environment=HOME=%S/{id}
Environment=AIO_SUPERVISED=1
Environment=AIO_STOP_STAYS_DOWN=1

[Install]
WantedBy=multi-user.target
"
    )
}

/// The title on one line: a newline would start a new directive.
fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// A systemd user unit. Comments stand on their own lines: systemd has no
/// trailing comments (a `#` after a value is part of it).
fn systemd(app: &App) -> String {
    // `%` starts a specifier (`%h`) in Description.
    let title = one_line(label(app)).replace('%', "%%");
    let id = &app.id;
    format!(
        "[Unit]
Description={title} (aio-rs)
After=network.target

[Service]
Type=simple
# Where install.sh puts it (through the installed version's `current`).
ExecStart=%h/.local/bin/{id}
# Any exit starts it again (an update exits 0 for the new version), but
# `ax stop {id}`'s 143; `systemctl --user stop {id}` holds too.
Restart=always
RestartPreventExitStatus=143
SuccessExitStatus=143
RestartSec=5
Environment=AIO_SUPERVISED=1
Environment=AIO_STOP_STAYS_DOWN=1

[Install]
WantedBy=default.target
"
    )
}

/// Text safe inside an XML element.
fn xml(s: &str) -> String {
    one_line(s).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The loop a launchd agent runs the app in (`sh -c`, the command its
/// arguments): launchd can't tell exit codes apart, so this starts it again
/// after any exit but 143 and then ends with 0, under `KeepAlive` {
/// SuccessfulExit: false }, which starts the loop again only if it died.
/// `launchctl bootout` sends its SIGTERM to the loop: it passes it on (each
/// second until the app is gone: one sent right after the fork can be lost
/// there) and ends once the app has.
const LAUNCHD_LOOP: &str = r#"term() { while kill -TERM "$1" 2>/dev/null; do sleep 1; done; }
stop= sent= t= p=
trap 'stop=1; if [ -n "$p" ]; then sent=$p; term "$p" & t=$!; fi' TERM INT
while [ -z "$stop" ]; do
  p=; "$@" & p=$!
  if [ -n "$stop" ] && [ "$sent" != "$p" ]; then sent=$p; term "$p" & t=$!; fi
  wait "$p"; c=$?
  while kill -0 "$p" 2>/dev/null; do wait "$p"; c=$?; done
  [ -n "$t" ] && kill "$t" 2>/dev/null; t= p=
  [ -n "$stop" ] && exit 0
  [ "$c" -eq 143 ] && exit 0
  sleep 5
done
exit 0"#;

/// A launchd agent, or with `daemon` a launchd daemon (the system's, at
/// boot, as the user `_<id>`, its home `/usr/local/var/<id>`): the app in
/// [`LAUNCHD_LOOP`].
fn launchd(app: &App, daemon: bool) -> String {
    let id = &app.id;
    let (until, unload, user, home, run) = match daemon {
        false => (
            "login",
            format!("launchctl bootout gui/$(id -u)/app.aio.{id}"),
            String::new(),
            String::new(),
            format!(
                "<string>/bin/sh</string>\n    <string>-c</string>\n    <string>exec \"$HOME/.local/bin/{id}\"</string>"
            ),
        ),
        true => (
            "boot",
            format!("sudo launchctl bootout system/app.aio.{id}"),
            format!("\n  <key>UserName</key>\n  <string>_{id}</string>"),
            format!("\n    <key>HOME</key>\n    <string>/usr/local/var/{id}</string>"),
            format!("<string>/usr/local/bin/{id}</string>"),
        ),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- {title} (aio-rs): keeps the server running.
     exit 0 (an update)             started again
     exit 143 (ax stop, SIGTERM)   stays down until the next {until}
     anything else (a crash)        started again after 5 s
     Unload it: {unload} -->
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>app.aio.{id}</string>{user}
  <key>ProgramArguments</key>
  <array>
    <string>/bin/sh</string>
    <string>-c</string>
    <string>{script}</string>
    <string>aio-supervise</string>
    {run}
  </array>
  <key>EnvironmentVariables</key>
  <dict>{home}
    <key>AIO_SUPERVISED</key>
    <string>1</string>
    <key>AIO_STOP_STAYS_DOWN</key>
    <string>1</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>5</integer>
</dict>
</plist>
"#,
        title = xml(label(app)).replace("--", "- -"),
        script = LAUNCHD_LOOP.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"),
    )
}

/// A PowerShell single-quoted literal.
fn ps(s: &str) -> String {
    format!("'{}'", one_line(s).replace('\'', "''"))
}

/// The Windows supervisor: Task Scheduler can't start a program again when
/// it exits, so this script is the loop, and `-Install` registers it as a
/// logon task.
fn windows(app: &App) -> String {
    let (id, title) = (&app.id, one_line(label(app)));
    let exe = ps(&format!("Programs\\{id}\\{id}.exe"));
    let (task, description, copy) = (ps(id), ps(&format!("{title} (aio-rs)")), ps(&format!("{id}-supervise.ps1")));
    format!(
        r#"# {title} (aio-rs): keeps the server running under Windows Task Scheduler.
#
# Install, once, in an administrator's PowerShell (a logon task needs one):
#   powershell -ExecutionPolicy Bypass -File .\<this file> -Install
# It runs %LOCALAPPDATA%\Programs\{id}\{id}.exe (updates install there), or
# -Exe <path>. A copy of this script goes beside the .exe, so this folder can go.
# exit 0 (an update) starts it again, exit 143 (ax stop) ends the loop until
# the next logon, anything else (a crash) starts it again after 5 s.
# Stop it: ax stop {id} (Stop-ScheduledTask -TaskName {id} ends it the hard way)
# Remove it: powershell -ExecutionPolicy Bypass -File .\<this file> -Uninstall
param(
  [switch]$Install,
  [switch]$Uninstall,
  [string]$Exe = (Join-Path $env:LOCALAPPDATA {exe})
)
$Task = {task}

if ($Uninstall) {{
  Stop-ScheduledTask -TaskName $Task -ErrorAction SilentlyContinue
  Unregister-ScheduledTask -TaskName $Task -Confirm:$false -ErrorAction Stop
  Write-Host "removed the scheduled task '$Task' (the app and its data are untouched)"
  exit 0
}}

if ($Install) {{
  $ErrorActionPreference = 'Stop'
  if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {{
    Write-Host "no program at $Exe - copy the .exe there, or pass -Exe <path>"
    exit 1
  }}
  $Exe = (Resolve-Path -LiteralPath $Exe).Path
  $self = Join-Path (Split-Path -Parent $Exe) {copy}
  if ($PSCommandPath -ne $self) {{ Copy-Item -LiteralPath $PSCommandPath -Destination $self -Force }}
  $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument ('-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "{{0}}" -Exe "{{1}}"' -f $self, $Exe)
  $trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
  # Else Task Scheduler ends a task after three days, and not on battery.
  $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit 0 -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
  Register-ScheduledTask -TaskName $Task -Action $action -Trigger $trigger -Settings $settings -Description {description} -Force | Out-Null
  Start-ScheduledTask -TaskName $Task
  Write-Host "registered and started the scheduled task '$Task': it runs $Exe at every logon"
  exit 0
}}

# An update exits for the new version to start; a stop exits 143 and stays down.
$env:AIO_SUPERVISED = '1'
$env:AIO_STOP_STAYS_DOWN = '1'
do {{
  & $Exe
  $code = $LASTEXITCODE
  if ($code -ne 143) {{ Start-Sleep -Seconds 5 }}
}} while ($code -ne 143)
"#
    )
}

/// The Windows service: `-Install` copies the `.exe` into Program Files and
/// registers it with the service control manager, which starts it at boot
/// as `NT SERVICE\<id>` (a virtual account: its own, no password, its data
/// in its own profile) and again 5 s after a crash or a restart (failure
/// actions); the app answers the SCM itself (aio-shell).
fn windows_service(app: &App) -> String {
    let (id, title) = (&app.id, one_line(label(app)));
    let (name, exe, display, description) =
        (ps(id), ps(&format!("{id}.exe")), ps(&title), ps(&format!("{title} (aio-rs)")));
    format!(
        r#"# {title} (aio-rs): a Windows service. It starts at boot with no one logged
# in, as an account of its own, and again 5 s after a crash.
#
# Install (or update), in an administrator's PowerShell:
#   powershell -ExecutionPolicy Bypass -File .\<this file> -Install
# It copies {id}.exe (beside this file, or -Exe <path>) into
# %ProgramFiles%\{id} and runs it as NT SERVICE\{id}, an account Windows
# makes for it (no password). Its data is in that account's profile
# (C:\Windows\ServiceProfiles\{id}), which only it, SYSTEM and administrators
# can open. A stop (Stop-Service {id}) stays down until the next boot.
# Remove it: powershell -ExecutionPolicy Bypass -File .\<this file> -Uninstall
# (its data stays).
param(
  [switch]$Install,
  [switch]$Uninstall,
  [string]$Exe = (Join-Path $PSScriptRoot {exe})
)
$ErrorActionPreference = 'Stop'
$Name = {name}
$Dir = Join-Path $env:ProgramFiles $Name
$Bin = Join-Path $Dir {exe}

# sc.exe says a failure in its output and exit code, never as an error.
function Invoke-Sc {{
  $out = & sc.exe @args
  if ($LASTEXITCODE) {{ throw "sc.exe $args`n$out" }}
}}

# Stopped, and its process gone (it lets go of the .exe).
function Stop-Svc {{
  $svc = Get-CimInstance Win32_Service -Filter "Name='$Name'"
  if ($svc) {{
    Stop-Service -Name $Name
    if ($svc.ProcessId) {{ Wait-Process -Id $svc.ProcessId -ErrorAction SilentlyContinue }}
  }}
  $svc
}}

if ($Uninstall) {{
  if (Stop-Svc) {{ Invoke-Sc delete $Name }}
  Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction SilentlyContinue
  Write-Host "removed the service '$Name' and $Dir (its data stays)"
  exit 0
}}

if (-not $Install) {{
  Write-Host "-Install installs or updates the service '$Name', -Uninstall removes it"
  exit 1
}}
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {{
  Write-Host "no program at $Exe - pass -Exe <path>"
  exit 1
}}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$old = Stop-Svc
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
if ($Exe -ne $Bin) {{ Copy-Item -LiteralPath $Exe -Destination $Bin -Force }}
if ($old) {{
  Set-Service -Name $Name -DisplayName {display} -Description {description} -StartupType Automatic
}} else {{
  New-Service -Name $Name -BinaryPathName ('"{{0}}"' -f $Bin) -DisplayName {display} -Description {description} -StartupType Automatic | Out-Null
}}
Invoke-Sc config $Name obj= "NT SERVICE\$Name"
# Started again 5 s after any end but a stop: a crash, or a restart the
# app asks, which it reports as a failure (failureflag).
Invoke-Sc failure $Name reset= 86400 actions= restart/5000
Invoke-Sc failureflag $Name 1
# An update exits for the new version to start; a stop exits 143 and stays down.
Set-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Services\$Name" -Name Environment -Type MultiString -Value 'AIO_SUPERVISED=1', 'AIO_STOP_STAYS_DOWN=1'
Start-Service -Name $Name
Write-Host "installed and started the service '$Name': $Bin as NT SERVICE\$Name, at every boot"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        App { id: "queue".into(), name: name.into(), version: "1.2.0".into(), icon: None, schemes: vec![] }
    }

    #[test]
    fn the_unit_runs_the_installed_binary_again_after_any_exit_supervised() {
        let (name, unit, how) = file(&app("Queue"), "linux", "queue-1.2.0-linux-x64-cli").unwrap();
        assert_eq!(name, "queue-1.2.0-linux-x64-cli.service");
        for line in [
            "Description=Queue (aio-rs)",
            "ExecStart=%h/.local/bin/queue",
            "Restart=always",
            "RestartPreventExitStatus=143",
            "SuccessExitStatus=143",
            "RestartSec=5",
            "Environment=AIO_SUPERVISED=1",
            "Environment=AIO_STOP_STAYS_DOWN=1",
            "WantedBy=default.target",
        ] {
            assert!(unit.lines().any(|l| l == line), "{line} in\n{unit}");
        }
        assert!(!unit.contains("User=") && !unit.contains("HOME="), "nothing of the build machine");
        assert!(!unit.contains("--port"), "the port is the app's own [server] listen");
        assert!(unit.lines().filter(|l| !l.starts_with('#')).all(|l| !l.contains('#')), "comments on their own lines");
        assert!(how.contains("cp queue-1.2.0-linux-x64-cli.service ~/.config/systemd/user/queue.service"), "{how}");
        assert!(how.contains("systemctl --user enable --now queue"), "{how}");
    }

    #[test]
    fn the_system_unit_starts_at_boot_as_a_user_of_its_own_from_usr_local() {
        let (name, unit, how) = system(&app("Queue"), "linux", "queue-1.2.0-linux-x64-cli").unwrap();
        assert_eq!(name, "queue-1.2.0-linux-x64-cli.system.service");
        for line in [
            "Description=Queue (aio-rs)",
            "After=network-online.target",
            "ExecStart=/usr/local/bin/queue",
            "Restart=always",
            "RestartPreventExitStatus=143",
            "SuccessExitStatus=143",
            "DynamicUser=yes",
            "StateDirectory=queue",
            "Environment=HOME=%S/queue",
            "Environment=AIO_SUPERVISED=1",
            "Environment=AIO_STOP_STAYS_DOWN=1",
            "WantedBy=multi-user.target",
        ] {
            assert!(unit.lines().any(|l| l == line), "{line} in\n{unit}");
        }
        assert!(!unit.lines().any(|l| l.starts_with("User=")), "nothing of the build machine");
        assert!(unit.lines().filter(|l| !l.starts_with('#')).all(|l| !l.contains('#')), "comments on their own lines");
        assert!(how.contains("sudo cp queue-1.2.0-linux-x64-cli.system.service /etc/systemd/system/queue.service"));
        assert!(how.contains("/usr/local/bin/queue") && how.contains("sudo systemctl enable --now queue"), "{how}");
        let (_, evil, _) = system(&app("50%\nUser=root"), "linux", "b").unwrap();
        assert!(evil.contains("Description=50%% User=root") && !evil.lines().any(|l| l == "User=root"), "{evil}");
    }

    #[test]
    fn a_title_cannot_add_a_directive_or_a_specifier_or_break_the_xml() {
        let evil = app("50% <b>&\nExecStartPre=/bin/sh -c 'x'\r\nUser=root");
        let (_, unit, _) = file(&evil, "linux", "b").unwrap();
        assert!(unit.lines().all(|l| !l.starts_with("ExecStartPre") && !l.starts_with("User=")), "{unit}");
        assert!(unit.contains("Description=50%% <b>&"), "{unit}");
        let (name, plist, _) = file(&evil, "macos", "b").unwrap();
        assert_eq!(name, "b.plist");
        assert!(plist.contains("50% &lt;b&gt;&amp; ExecStartPre") && !plist.contains("<b>"), "{plist}");
        let (_, ps1, _) = file(&app("it's\nexit 1"), "windows", "b").unwrap();
        assert!(ps1.contains("-Description 'it''s exit 1 (aio-rs)'") && !ps1.contains("\nexit 1\n"), "{ps1}");
    }

    #[test]
    fn launchd_and_windows_start_it_again_after_any_exit_but_a_stop_supervised() {
        let (_, plist, how) = file(&app(""), "macos", "b").unwrap();
        assert!(how.contains("cp b.plist ~/Library/LaunchAgents/app.aio.queue.plist"), "{how}");
        assert!(plist.contains("<key>KeepAlive</key>\n  <dict>\n    <key>SuccessfulExit</key>\n    <false/>"));
        assert!(plist.contains("<string>app.aio.queue</string>"));
        assert!(plist.contains("<key>AIO_SUPERVISED</key>\n    <string>1</string>"), "{plist}");
        assert!(plist.contains("<key>AIO_STOP_STAYS_DOWN</key>\n    <string>1</string>"), "{plist}");
        assert!(plist.contains("[ \"$c\" -eq 143 ] &amp;&amp; exit 0") && !plist.contains("&& "), "the loop, as XML");
        assert!(plist.contains("exec \"$HOME/.local/bin/queue\""), "where install.sh puts it");
        let (name, ps1, how) = file(&app(""), "windows", "b").unwrap();
        assert_eq!(name, "b.ps1");
        assert!(ps1.starts_with('\u{feff}'), "a BOM for PowerShell 5.1");
        assert!(ps1.contains(
            "$env:AIO_STOP_STAYS_DOWN = '1'\ndo {\n  & $Exe\n  $code = $LASTEXITCODE\n  if ($code -ne 143) { Start-Sleep -Seconds 5 }\n} while ($code -ne 143)"
        ));
        assert!(ps1.contains("'Programs\\queue\\queue.exe'"), "where updates install");
        assert!(ps1.contains("# queue (aio-rs)"), "no name: the id");
        assert!(how.contains("-Install"));
        assert_eq!(file(&app(""), "android", "b"), None);
    }

    #[test]
    fn the_launchd_daemon_starts_at_boot_as_its_own_user_from_usr_local() {
        let (name, plist, how) = system(&app("Queue"), "macos", "b").unwrap();
        assert_eq!(name, "b.system.plist");
        for part in [
            "<key>Label</key>\n  <string>app.aio.queue</string>\n  <key>UserName</key>\n  <string>_queue</string>",
            "<string>aio-supervise</string>\n    <string>/usr/local/bin/queue</string>\n  </array>",
            "<key>HOME</key>\n    <string>/usr/local/var/queue</string>",
            "<key>AIO_STOP_STAYS_DOWN</key>\n    <string>1</string>",
            "<key>KeepAlive</key>\n  <dict>\n    <key>SuccessfulExit</key>\n    <false/>",
            "stays down until the next boot",
            "Unload it: sudo launchctl bootout system/app.aio.queue",
        ] {
            assert!(plist.contains(part), "{part} in\n{plist}");
        }
        assert!(plist.contains("[ \"$c\" -eq 143 ] &amp;&amp; exit 0"), "the agent's loop");
        assert!(!launchd(&app("Queue"), false).contains("UserName"), "an agent runs as its user");
        for part in [
            "sudo install -m 0755 b/queue /usr/local/bin/queue",
            "sudo install -d -m 0700 -o _queue /usr/local/var/queue",
            "sudo cp b.system.plist /Library/LaunchDaemons/app.aio.queue.plist",
            "sudo launchctl bootstrap system /Library/LaunchDaemons/app.aio.queue.plist",
            "first a user _queue",
        ] {
            assert!(how.contains(part), "{part} in {how}");
        }
    }

    #[test]
    fn the_windows_service_runs_as_its_virtual_account_and_starts_again_after_a_failure() {
        let (name, ps1, how) = system(&app("it's\nexit 1"), "windows", "b").unwrap();
        assert_eq!(name, "b.system.ps1");
        assert!(ps1.starts_with('\u{feff}'), "a BOM for PowerShell 5.1");
        for line in [
            "$Name = 'queue'",
            "  [string]$Exe = (Join-Path $PSScriptRoot 'queue.exe')",
            "$Bin = Join-Path $Dir 'queue.exe'",
            "  New-Service -Name $Name -BinaryPathName ('\"{0}\"' -f $Bin) -DisplayName 'it''s exit 1' -Description 'it''s exit 1 (aio-rs)' -StartupType Automatic | Out-Null",
            "Invoke-Sc config $Name obj= \"NT SERVICE\\$Name\"",
            "Invoke-Sc failure $Name reset= 86400 actions= restart/5000",
            "Invoke-Sc failureflag $Name 1",
            "Set-ItemProperty -LiteralPath \"HKLM:\\SYSTEM\\CurrentControlSet\\Services\\$Name\" -Name Environment -Type MultiString -Value 'AIO_SUPERVISED=1', 'AIO_STOP_STAYS_DOWN=1'",
            "  if (Stop-Svc) { Invoke-Sc delete $Name }",
        ] {
            assert!(ps1.lines().any(|l| l == line), "{line} in\n{ps1}");
        }
        assert!(!ps1.contains("\nexit 1\n"), "a title cannot add a line");
        assert!(
            how.contains("Expand-Archive b.zip .; powershell -ExecutionPolicy Bypass -File .\\b.system.ps1 -Install")
        );
        assert_eq!(system(&app(""), "android", "b"), None);
    }
}
