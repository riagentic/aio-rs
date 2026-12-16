//! aio and aio-rs share one Electron store and its `apps/` records: `ax
//! prune` keeps what aio's records name, and aio's prune (`am prune`, an aio
//! app's auto-prune) keeps what aio-rs's records name. aio's own code
//! decides: run when `AIO_DENO_SRC` names a copy of aio's `src` and `deno`
//! is on PATH, else it says it skipped (with `AIO_CI_WEB` set: CI, it fails).
use aio_shell::prune::{Use, iso, plan, record};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn runtime(root: &Path, v: &str, used: SystemTime) {
    let d = root.join(format!("{v}-linux-x64"));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("electron"), "x").unwrap();
    std::fs::write(d.join(aio_shell::runtime::USED), iso(used)).unwrap();
}

#[test]
fn ax_prune_and_aios_prune_keep_what_the_others_records_name() {
    let Some(src) = std::env::var_os("AIO_DENO_SRC").map(std::path::PathBuf::from) else {
        let why = "skipped: set AIO_DENO_SRC to a copy of aio's src (and have deno) to prune with aio's own code";
        assert!(std::env::var_os("AIO_CI_WEB").is_none(), "{why}: AIO_CI_WEB is set, so this test must run");
        return eprintln!("{why}");
    };
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("electron");
    let long_ago = SystemTime::now() - Duration::from_secs(400 * 86_400);
    for v in ["1.0.0", "2.0.0", "3.0.0", "4.0.0"] {
        runtime(&root, v, long_ago);
    }
    for w in ["aio-app", "rs-app", "nobodys"] {
        std::fs::create_dir_all(root.join("windows").join(w)).unwrap();
    }
    let exe = |n: &str| {
        let p = t.path().join(n);
        std::fs::write(&p, "").unwrap();
        p.to_string_lossy().into_owned()
    };
    let (aio_app, rs_app) = (exe("aio-app"), exe("rs-app"));
    let window = |w: &str| root.join("windows").join(w).to_string_lossy().into_owned();
    // aio-rs's records: a live app on 2.0.0 with its window, a gone one on 4.0.0.
    let rs = Use {
        exe: rs_app,
        version: "2.0.0".into(),
        slug: "linux-x64".into(),
        window: Some(window("rs-app")),
        pending: false,
    };
    record(&root, &rs).unwrap();
    let gone = t.path().join("rs-gone").to_string_lossy().into_owned();
    record(&root, &Use { exe: gone, version: "4.0.0".into(), window: None, ..rs.clone() }).unwrap();
    // aio's records, written by aio: a live app on 1.0.0 with its window, a gone one on 4.0.0.
    let later = SystemTime::now() + Duration::from_secs(3600);
    let ms = later.duration_since(UNIX_EPOCH).unwrap().as_millis().to_string();
    let aio_gone = t.path().join("aio-gone").to_string_lossy().into_owned();
    // Written beside the store: the binary may run where its source isn't (ci-windows.sh).
    let script = t.path().join("prune.ts");
    std::fs::write(&script, include_str!("aio_store/prune.ts")).unwrap();
    let out = std::process::Command::new("deno")
        .args(["run", "--quiet", "--no-lock", "--allow-env"])
        .arg(format!("--allow-read={},{}", src.display(), t.path().display()))
        .arg(format!("--allow-write={}", root.display()))
        .arg(format!("--config={}", src.join("../deno.json").display()))
        .arg(&script)
        .arg(&src)
        .arg(&root)
        .arg(&ms)
        .arg(format!("{aio_app}=1.0.0={}", window("aio-app")))
        .arg(format!("{aio_gone}=4.0.0"))
        .output()
        .expect("deno runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "aio's prune failed: {err}");
    let mut aios: Vec<(String, bool)> =
        aio::serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {err}"));
    let mut ours: Vec<(String, bool)> = plan(&root, later).unwrap().into_iter().map(|d| (d.name, d.keep)).collect();
    ours.sort();
    aios.sort();
    let keep = |v: &[(String, bool)], n: &str| v.iter().find(|d| d.0 == n).unwrap_or_else(|| panic!("no {n}: {v:?}")).1;
    for v in [&ours, &aios] {
        assert!(keep(v, "1.0.0-linux-x64") && keep(v, "windows/aio-app"), "aio's record keeps its runtime: {v:?}");
        assert!(keep(v, "2.0.0-linux-x64") && keep(v, "windows/rs-app"), "aio-rs's record keeps its runtime: {v:?}");
        assert!(!keep(v, "3.0.0-linux-x64") && !keep(v, "windows/nobodys"), "{v:?}");
        assert!(!keep(v, "4.0.0-linux-x64"), "only gone apps name it: {v:?}");
    }
    assert_eq!(ours, aios, "one plan, whichever tool makes it");
    assert_eq!(ours.iter().filter(|d| d.0.starts_with("apps/")).count(), 2, "each gone app's record goes: {ours:?}");
}

#[path = "common/mod.rs"]
mod test_env;
