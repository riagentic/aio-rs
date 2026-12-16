//! A release build's paths are remapped even where cargo drops
//! `build.rustflags` (a `[target] rustflags` applies): ax, as rustc's
//! wrapper, gives each crate's call the flags it lacks. (Unix: the person's
//! wrapper here is a shell script.)
#![cfg(unix)]
use std::path::Path;
use std::process::Command;

fn host() -> String {
    let out = Command::new("rustc").arg("-vV").env_remove("RUSTUP_TOOLCHAIN").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().find_map(|l| l.strip_prefix("host: ")).unwrap().to_string()
}

/// The crate in `dir` built in `target` with `build.rustflags` remapping
/// `dir`, `ax` (or none) as the wrapper: whether its binary names `dir`.
fn names_its_folder(dir: &Path, target: &Path, wrapper: Option<(&str, &Path)>) -> bool {
    let remap = format!("--remap-path-prefix={}=/build", dir.display());
    let mut cargo = Command::new("cargo");
    cargo
        .args(["build", "-q", "--offline", "--config"])
        .arg(format!("build.rustflags=[\"{remap}\"]"))
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target)
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WRAPPER");
    if let Some((ax, theirs)) = wrapper {
        cargo.env("RUSTC_WRAPPER", ax).env("AX_PREBUILT_REMAP", &remap).env("AX_REMAP_WRAPPER", theirs);
    }
    let out = cargo.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let bin = std::fs::read(target.join("debug").join(format!("tiny{}", std::env::consts::EXE_SUFFIX))).unwrap();
    let needle = dir.display().to_string();
    bin.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn a_target_rustflags_setting_cannot_turn_the_remap_off() {
    let d = tempfile::tempdir().unwrap();
    // The real path, as cargo gives rustc (macOS's temp dir is under the /var link).
    let dir = d.path().canonicalize().unwrap().join("tiny");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join(".cargo")).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
        .unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() { println!(\"{}\", file!()); }\n").unwrap();
    // A linker choice, a cfg for wasm: what makes cargo drop build.rustflags.
    let config = format!("[target.{}]\nrustflags = [\"-Cdebug-assertions=off\"]\n", host());
    std::fs::write(dir.join(".cargo/config.toml"), config).unwrap();
    assert!(names_its_folder(&dir, &d.path().join("plain"), None), "cargo dropped build.rustflags");
    // The person's own wrapper (sccache) still runs, ax's flags given through it.
    let theirs = d.path().join("theirs.sh");
    let ran = d.path().join("theirs-ran");
    std::fs::write(&theirs, format!("#!/bin/sh\ntouch '{}'\nexec \"$@\"\n", ran.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ax = env!("CARGO_BIN_EXE_ax");
    assert!(!names_its_folder(&dir, &d.path().join("wrapped"), Some((ax, &theirs))), "remapped through ax");
    assert!(ran.exists(), "through the person's wrapper");
}

#[path = "common/mod.rs"]
mod test_env;
