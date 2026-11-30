//! Cargo's fingerprints, moved to another machine.
//!
//! Per unit cargo keeps the hash of what it was built from (the file
//! `<kind>-<name>`, its fields in `<kind>-<name>.json`). For a package from
//! crates.io or git that includes the hash of its source's path in cargo's
//! home, so a unit built under one home is stale under every other one. A
//! pack names each unit's source relative to cargo's home ([`AT`],
//! [`packed`]); unpacked, the path is this machine's and each unit's hash is
//! computed again, after its dependencies' ([`rehome`]). Only when ax gets
//! cargo's own hash out of every packed unit (checked when packed and when
//! unpacked): a cargo that hashes otherwise gets the units as they were,
//! rebuilt here. Nothing else changes: any other difference (a feature, a
//! flag, a version) still makes cargo rebuild what it touches.
use serde_json::Value;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// The field a pack adds to a unit's fields: its source in cargo's home, `/`-joined.
pub const AT: &str = "ax-source";

/// Cargo's `StableHasher` (rustc-stable-hash's: SipHash-1-3, 128 bits,
/// folded to 64) over the bytes as it writes them.
#[derive(Default)]
struct Stable(Vec<u8>);

impl Hasher for Stable {
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
    fn write_u16(&mut self, i: u16) {
        self.0.extend(i.to_le_bytes());
    }
    fn write_u32(&mut self, i: u32) {
        self.0.extend(i.to_le_bytes());
    }
    fn write_u64(&mut self, i: u64) {
        self.0.extend(i.to_le_bytes());
    }
    fn write_usize(&mut self, i: usize) {
        self.0.extend((i as u64).to_le_bytes());
    }
    /// An enum's variant: one byte when small, as rustc-stable-hash does.
    fn write_isize(&mut self, i: isize) {
        match i as u64 {
            v if v < 0xff => self.0.push(v as u8),
            v => {
                self.0.push(0xff);
                self.0.extend(v.to_le_bytes());
            }
        }
    }
    fn finish(&self) -> u64 {
        sip13(&self.0)
    }
}

/// SipHash-1-3 with a 128-bit result, keys zero, folded as cargo folds it (pure).
fn sip13(bytes: &[u8]) -> u64 {
    let mut v = [0x736f6d6570736575u64, 0x646f72616e646f6d ^ 0xee, 0x6c7967656e657261, 0x7465646279746573];
    let rounds = |v: &mut [u64; 4], n: usize| {
        for _ in 0..n {
            v[0] = v[0].wrapping_add(v[1]);
            v[2] = v[2].wrapping_add(v[3]);
            v[1] = v[1].rotate_left(13) ^ v[0];
            v[3] = v[3].rotate_left(16) ^ v[2];
            v[0] = v[0].rotate_left(32);
            v[2] = v[2].wrapping_add(v[1]);
            v[0] = v[0].wrapping_add(v[3]);
            v[1] = v[1].rotate_left(17) ^ v[2];
            v[3] = v[3].rotate_left(21) ^ v[0];
            v[2] = v[2].rotate_left(32);
        }
    };
    let (chunks, rest) = bytes.as_chunks::<8>();
    let mut tail = [0u8; 8];
    tail[..rest.len()].copy_from_slice(rest);
    let last = u64::from_le_bytes(tail) | ((bytes.len() as u64 & 0xff) << 56);
    for m in chunks.iter().map(|c| u64::from_le_bytes(*c)).chain([last]) {
        v[3] ^= m;
        rounds(&mut v, 1);
        v[0] ^= m;
    }
    v[2] ^= 0xee;
    rounds(&mut v, 3);
    let low = v.iter().fold(0, |a, x| a ^ x);
    v[1] ^= 0xdd;
    rounds(&mut v, 3);
    let high = v.iter().fold(0, |a, x| a ^ x);
    low.wrapping_mul(3).wrapping_add(high)
}

/// Cargo's hash of a source path (a fingerprint's `path`) (pure).
fn path_hash(p: &Path) -> u64 {
    let mut h = Stable::default();
    p.hash(&mut h);
    h.finish()
}

/// Cargo's hash of a unit's fields (its `Hash for Fingerprint`); `None`
/// for a shape it doesn't know (pure).
fn hash(fp: &Value) -> Option<u64> {
    let mut h = Stable::default();
    let n = |k: &str| fp.get(k)?.as_u64();
    let s = |k: &str| fp.get(k)?.as_str();
    h.write_u64(n("rustc")?);
    s("features")?.hash(&mut h);
    s("declared_features")?.hash(&mut h);
    h.write_u64(n("target")?);
    h.write_u64(n("path")?);
    h.write_u64(n("profile")?);
    let local = fp.get("local")?.as_array()?;
    h.write_usize(local.len());
    for l in local {
        let (kind, v) = l.as_object()?.iter().next()?;
        let path = |v: &Value, h: &mut Stable| {
            Path::new(v.as_str()?).hash(h);
            Some(())
        };
        match kind.as_str() {
            "Precalculated" => {
                h.write_isize(0);
                v.as_str()?.hash(&mut h);
            }
            "CheckDepInfo" => {
                h.write_isize(1);
                path(v.get("dep_info")?, &mut h)?;
                v.get("checksum")?.as_bool()?.hash(&mut h);
            }
            "RerunIfChanged" => {
                h.write_isize(2);
                path(v.get("output")?, &mut h)?;
                let paths = v.get("paths")?.as_array()?;
                h.write_usize(paths.len());
                for p in paths {
                    path(p, &mut h)?;
                }
            }
            "RerunIfEnvChanged" => {
                h.write_isize(3);
                v.get("var")?.as_str()?.hash(&mut h);
                match v.get("val")? {
                    Value::Null => h.write_isize(0),
                    val => {
                        h.write_isize(1);
                        val.as_str()?.hash(&mut h);
                    }
                }
            }
            _ => return None,
        }
    }
    h.write_u64(n("config")?);
    h.write_u64(n("compile_kind")?);
    let flags = fp.get("rustflags")?.as_array()?;
    h.write_usize(flags.len());
    for f in flags {
        f.as_str()?.hash(&mut h);
    }
    let deps = fp.get("deps")?.as_array()?;
    h.write_usize(deps.len());
    for d in deps {
        let [id, name, public, dep] = d.as_array()?.as_slice() else { return None };
        h.write_u64(id.as_u64()?);
        name.as_str()?.hash(&mut h);
        public.as_bool()?.hash(&mut h);
        h.write_u64(dep.as_u64()?);
    }
    Some(h.finish())
}

/// A hash as cargo writes it (`<kind>-<name>`): its bytes, little-endian, in hex (pure).
fn hex(h: u64) -> String {
    h.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// Where each source rustc read (`lists`: its `.d` files, a `<path>:`
/// line per source) lives in cargo's home `cargo_home`, by cargo's hash
/// of its path: `/`-joined (pure). The app's own and anything outside
/// aren't.
pub fn sources<'a>(lists: impl IntoIterator<Item = &'a str>, cargo_home: &Path) -> HashMap<u64, String> {
    let lines = lists.into_iter().flat_map(str::lines);
    lines
        .filter_map(|l| {
            let src = PathBuf::from(l.strip_suffix(':')?.replace("\\ ", " "));
            let rel = src.strip_prefix(cargo_home).ok()?;
            let rel: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            Some((path_hash(&src), rel.join("/")))
        })
        .collect()
}

/// A unit's fields as packed (`json`; its hash file says `said`): its
/// source named ([`AT`]) from `sources`. Refused when ax doesn't get
/// cargo's hash out of it or doesn't know its source.
pub fn packed(json: &[u8], said: &str, sources: &HashMap<u64, String>) -> Result<Vec<u8>, String> {
    let mut fp: Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    if hash(&fp).map(hex).as_deref() != Some(said.trim()) {
        return Err("cargo hashes it in a way ax doesn't know".into());
    }
    let path = fp["path"].as_u64().unwrap_or_default();
    if path != 0 {
        let at = sources.get(&path).ok_or("its source isn't in cargo's home")?;
        fp[AT] = at.as_str().into();
    }
    serde_json::to_vec(&fp).map_err(|e| e.to_string())
}

/// Every unit's fields under `units` (`<profile>/.fingerprint/<unit>/`,
/// for `profiles`) with its source in this machine's cargo home,
/// `cargo_home`, and its hash computed again, after its dependencies':
/// how many changed. None when ax doesn't get cargo's hash out of one as
/// packed: then cargo judges them as they are.
pub fn rehome(units: &Path, profiles: &[&str], cargo_home: &Path) -> usize {
    let mut all: Vec<(PathBuf, Value)> = vec![];
    for dir in profiles.iter().filter_map(|p| std::fs::read_dir(units.join(p).join(".fingerprint")).ok()) {
        for f in dir.flatten().filter_map(|u| std::fs::read_dir(u.path()).ok()).flatten().flatten() {
            let json = f.path();
            if json.extension().is_some_and(|x| x == "json")
                && let Ok(fp) = std::fs::read(&json)
                    .map_err(|e| e.to_string())
                    .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
            {
                all.push((json.with_extension(""), fp));
            }
        }
    }
    let (mut by_old, mut olds) = (HashMap::new(), vec![]);
    for (i, (file, fp)) in all.iter().enumerate() {
        let said = std::fs::read_to_string(file).unwrap_or_default();
        match hash(fp) {
            Some(h) if hex(h) == said.trim() => _ = (by_old.insert(h, i), olds.push(h)),
            _ => return 0,
        }
    }
    let mut memo: Vec<Option<u64>> = vec![None; all.len()];
    let mut n = 0;
    for (i, old) in olds.into_iter().enumerate() {
        let new = moved(i, &mut all, &by_old, &mut memo, cargo_home);
        let (file, fp) = &mut all[i];
        let named = fp.as_object_mut().and_then(|o| o.remove(AT)).is_some();
        if (named || old != new) && std::fs::write(file.with_extension("json"), fp.to_string()).is_ok() {
            n += usize::from(std::fs::write(&*file, hex(new)).is_ok() && old != new);
        }
    }
    n
}

/// Unit `i`'s hash here ([`rehome`]): its source this machine's, its
/// dependencies' hashes theirs here; its fields changed to match.
fn moved(
    i: usize,
    all: &mut [(PathBuf, Value)],
    by_old: &HashMap<u64, usize>,
    memo: &mut [Option<u64>],
    home: &Path,
) -> u64 {
    if let Some(h) = memo[i] {
        return h;
    }
    // A cycle (never cargo's) ends at the unit as it was.
    memo[i] = hash(&all[i].1);
    let deps: Vec<(usize, usize)> = all[i].1["deps"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(k, d)| Some((k, *by_old.get(&d[3].as_u64()?)?)))
        .collect();
    for (k, j) in deps {
        let h = moved(j, all, by_old, memo, home);
        all[i].1["deps"][k][3] = h.into();
    }
    let fp = &mut all[i].1;
    if let Some(rel) = fp.get(AT).and_then(Value::as_str) {
        let here = rel.split('/').fold(home.to_path_buf(), |p, c| p.join(c));
        fp["path"] = path_hash(&here).into();
    }
    let h = hash(fp).unwrap_or_default();
    memo[i] = Some(h);
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cargo 1.98's own fingerprints of a crate's units, as it wrote them.
    const CARGOS: [(&str, &str); 4] = [
        (
            r#"{"rustc":2467252760697041086,"features":"[]","declared_features":"[\"core\", \"rustc-dep-of-std\"]","target":13840298032947503755,"profile":15657897354478470176,"path":12218702100119317135,"deps":[],"local":[{"CheckDepInfo":{"dep_info":"debug/.fingerprint/cfg-if-edbee4d4d71cdae6/dep-lib-cfg_if","checksum":false}}],"rustflags":[],"config":9396254390672932401,"compile_kind":0}"#,
            "b01a6fd3cc881eb1",
        ),
        (
            r#"{"rustc":2467252760697041086,"features":"[]","declared_features":"[]","target":7281984646441432129,"profile":8731458305071235362,"path":10763286916239946207,"deps":[[15482175856213997617,"cfg_if",false,12762788807316544176],[18070707816531966863,"libc",false,13786050168294669669]],"local":[{"CheckDepInfo":{"dep_info":"debug/.fingerprint/fp-68f99dcc068d879b/dep-lib-fp","checksum":false}}],"rustflags":[],"config":9396254390672932401,"compile_kind":0}"#,
            "c12b197b73d955da",
        ),
        (
            r#"{"rustc":2467252760697041086,"features":"","declared_features":"","target":0,"profile":0,"path":0,"deps":[[18070707816531966863,"build_script_build",false,6776953203535495503]],"local":[{"RerunIfChanged":{"output":"debug/build/libc-7fe9cabe257238a5/output","paths":["build.rs"]}},{"RerunIfEnvChanged":{"var":"LIBC_BUILD_VERBOSE","val":null}},{"RerunIfEnvChanged":{"var":"RUST_LIBC_UNSTABLE_FREEBSD_VERSION","val":null}}],"rustflags":[],"config":0,"compile_kind":0}"#,
            "68d3e2e109591712",
        ),
        (
            r#"{"rustc":1,"features":"","declared_features":"","target":0,"profile":0,"path":0,"deps":[],"local":[{"Precalculated":"1.0.0"},{"RerunIfEnvChanged":{"var":"CC","val":"cc"}}],"rustflags":["-Cx"],"config":0,"compile_kind":0}"#,
            "",
        ),
    ];

    #[test]
    fn ax_hashes_a_unit_as_cargo_does() {
        for (json, said) in CARGOS.iter().filter(|(_, s)| !s.is_empty()) {
            assert_eq!(hash(&serde_json::from_str(json).unwrap()).map(hex).as_deref(), Some(*said), "{json}");
        }
        // A path package's source, by its path in the workspace (`src/lib.rs`).
        assert_eq!(path_hash(Path::new("src/lib.rs")), 10763286916239946207);
        // Each variant is hashed (a shape ax doesn't know isn't).
        assert!(hash(&serde_json::from_str(CARGOS[3].0).unwrap()).is_some());
        let unknown = CARGOS[3].0.replace("Precalculated", "Novel");
        assert_eq!(hash(&serde_json::from_str(&unknown).unwrap()), None);
    }

    #[test]
    fn a_unit_moves_to_another_cargo_home_with_its_dependents() {
        let (packer, here) = (Path::new("/h0me/ann/.cargo"), Path::new("/h0me/bo/.cargo"));
        let rel = "registry/src/index/dep-1.0.0/src/lib.rs";
        let src = |home: &Path| rel.split('/').fold(home.to_path_buf(), |p, c| p.join(c));
        let fp = |path: u64, deps: Vec<Value>| {
            serde_json::json!({"rustc":1,"features":"[]","declared_features":"[]","target":2,"profile":3,
                "path":path,"deps":deps,"local":[{"Precalculated":"1.0.0"}],"rustflags":[],"config":4,"compile_kind":0})
        };
        let dep = fp(path_hash(&src(packer)), vec![]);
        let dep_hash = hash(&dep).unwrap();
        let user = fp(0, vec![serde_json::json!([9, "dep", false, dep_hash])]);
        let list = format!(
            "/t/deps/libdep.rlib: {0} /h0me/ann/app/src/lib.rs\n\n{0}:\n/h0me/ann/app/src/lib.rs:\n",
            src(packer).display()
        );
        let sources = sources([list.as_str()], packer);
        assert_eq!(sources.values().collect::<Vec<_>>(), [rel], "only cargo's home's, `/`-joined");
        // Packed: its source named; one whose hash isn't cargo's, refused.
        let packed_dep = packed(dep.to_string().as_bytes(), &hex(dep_hash), &sources).unwrap();
        assert!(String::from_utf8_lossy(&packed_dep).contains(rel));
        assert!(packed(dep.to_string().as_bytes(), "00", &sources).unwrap_err().contains("doesn't know"));
        let user_hash = hash(&user).unwrap();
        let units = std::env::temp_dir().join(format!("ax-rehome-{}", std::process::id()));
        let unit = |name: &str, json: &[u8], h: u64| {
            let d = units.join("release/.fingerprint").join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("lib-x.json"), json).unwrap();
            std::fs::write(d.join("lib-x"), hex(h)).unwrap();
        };
        unit("dep-1", &packed_dep, dep_hash);
        unit("user-2", &packed(user.to_string().as_bytes(), &hex(user_hash), &sources).unwrap(), user_hash);
        assert_eq!(rehome(&units, &["release"], here), 2, "the unit and its dependent");
        // Each as cargo here would compute it: the source here, the dependency's hash here.
        let dep_here = hash(&fp(path_hash(&src(here)), vec![])).unwrap();
        let user_here = hash(&fp(0, vec![serde_json::json!([9, "dep", false, dep_here])])).unwrap();
        let read =
            |name: &str| std::fs::read_to_string(units.join("release/.fingerprint").join(name).join("lib-x")).unwrap();
        assert_eq!((read("dep-1"), read("user-2")), (hex(dep_here), hex(user_here)));
        let json = std::fs::read_to_string(units.join("release/.fingerprint/dep-1/lib-x.json")).unwrap();
        assert!(!json.contains(AT), "cargo's fields only");
        // A unit ax can't hash as cargo: all stay as they are (cargo rebuilds).
        std::fs::write(units.join("release/.fingerprint/user-2/lib-x"), "00").unwrap();
        assert_eq!(rehome(&units, &["release"], packer), 0);
        assert_eq!(read("dep-1"), hex(dep_here));
        _ = std::fs::remove_dir_all(&units);
    }
}
