//! The compressed one-click download, end to end on this OS: the stub
//! runs the packed program under the download's name with the arguments,
//! hands back its exit code, unpacks it once per version into the app's
//! cache, unpacks again a copy whose hash fails, and drops other versions'.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

#[test]
fn the_stub_runs_the_packed_exe_as_the_download_unpacked_once() {
    let t = tempfile::tempdir().unwrap();
    let stub = std::fs::read(env!("CARGO_BIN_EXE_aio-oneclick")).unwrap();
    let said = t.path().join("said");
    let exe = format!("#!/bin/sh\necho \"$(basename \"$0\") $*\" > '{}'\nexit 7\n", said.display());
    let download = t.path().join("notes-1.2.0-windows-x64.exe");
    let write = |file: &[u8]| {
        std::fs::write(&download, file).unwrap();
        std::fs::set_permissions(
            &download,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
        )
        .unwrap();
    };
    write(&aio_config::oneclick::pack(&stub, "notes", exe.as_bytes()));
    let (home, cache) = (t.path().join("home"), t.path().join("cache"));
    // aio-rt's cache as the stub finds it on this OS.
    let root = if cfg!(target_os = "macos") { home.join("Library/Caches/aio-rt") } else { cache.join("aio-rt") };
    let stub_env = |c: &mut Command| _ = c.env("HOME", &home).env("XDG_CACHE_HOME", &cache);
    let run = || {
        let mut c = Command::new(&download);
        stub_env(c.args(["a b", "--x"]));
        c.output().unwrap()
    };
    let old = root.join("notes/oneclick/0000000000000001");
    std::fs::create_dir_all(&old).unwrap();
    let out = run();
    assert_eq!(out.status.code(), Some(7), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(&said).unwrap(), "notes-1.2.0-windows-x64.exe a b --x\n");
    let kept = root
        .join("notes/oneclick")
        .join(format!("{:016x}", aio_config::oneclick::hash(exe.as_bytes())))
        .join("notes-1.2.0-windows-x64.exe");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), exe);
    assert!(!old.exists(), "another version's copy goes");
    // Opened again: the kept copy runs as it is, never unpacked again.
    let at = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
    let first = at(&kept);
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(run().status.code(), Some(7));
    assert_eq!(at(&kept), first, "not written again");
    // A copy that no longer holds its hash is unpacked again.
    std::fs::write(&kept, "#!/bin/sh\nexit 3\n").unwrap();
    assert_eq!(run().status.code(), Some(7));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), exe);
    // A damaged download says so and runs nothing.
    write(&stub);
    let mut c = Command::new(&download);
    stub_env(&mut c);
    let out = c.output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("could not be opened"));
}

#[path = "common/mod.rs"]
mod test_env;
