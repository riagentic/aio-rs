//! The Windows one-click download's file formats (pure): data appended to
//! an exe behind a mark, found again whether or not the download was
//! Authenticode-signed after, and (`oneclick`) the compressed download:
//! `aio-oneclick` (this crate's binary) with the app's exe compressed (zstd) after
//! it, which `ax build` makes and the binary unpacks and runs.

/// What `file` carries appended under `mark` (the data, its length as 8
/// bytes little-endian, then `mark`): what precedes the data, the data, and
/// the PE's security entry when the mark was found before an Authenticode
/// certificate table (the file padded to 8 bytes first; aio's
/// `sfx-trailer`), whose signature no longer holds once the data is cut.
pub fn appended<'a>(file: &'a [u8], mark: &[u8]) -> Option<(&'a [u8], &'a [u8], Option<usize>)> {
    let at = |end: usize| {
        let rest = file.get(..end)?.strip_suffix(mark)?;
        let (head, len) = rest.split_at_checked(rest.len().checked_sub(8)?)?;
        let len = usize::try_from(u64::from_le_bytes(len.try_into().ok()?)).ok()?;
        head.split_at_checked(head.len().checked_sub(len)?)
    };
    if let Some((head, data)) = at(file.len()) {
        return Some((head, data, None));
    }
    let (entry, cert) = security_dir(file)?;
    let (head, data) = (0..8).find_map(|pad| at(cert.checked_sub(pad)?))?;
    Some((head, data, Some(entry)))
}

/// A PE's security data directory (the one whose address is a file
/// offset, the certificate table): where its entry is, and the table's
/// offset; `None` unsigned or not a PE.
pub fn security_dir(pe: &[u8]) -> Option<(usize, usize)> {
    let u32_at = |o: usize| Some(u32::from_le_bytes(pe.get(o..o + 4)?.try_into().ok()?) as usize);
    let sig = u32_at(0x3c)?;
    (u32_at(sig)? == 0x4550).then_some(())?; // "PE\0\0"
    let opt = sig + 4 + 20;
    let dirs = match u32_at(opt)? & 0xffff {
        0x20b => opt + 112, // PE32+
        0x10b => opt + 96,  // PE32
        _ => return None,
    };
    const SECURITY: usize = 4;
    (u32_at(dirs - 4)? > SECURITY).then_some(())?;
    let entry = dirs + SECURITY * 8;
    let (off, len) = (u32_at(entry)?, u32_at(entry + 4)?);
    (off > 0 && len > 0 && off <= pe.len()).then_some((entry, off))
}

/// What ends a compressed download: after the exe (zstd), its length.
#[cfg(feature = "oneclick")]
const PACKED: &[u8] = b"\0aio-oneclick-zstd\0";

/// The compressed download: `stub`, then `exe` compressed, under a line
/// with its [`hash`] and the app's `id` (where the stub keeps it unpacked).
#[cfg(feature = "oneclick")]
pub fn pack(stub: &[u8], id: &str, exe: &[u8]) -> Vec<u8> {
    // zstd's level 19: 4.9 MB of exe in 2.2 MB (deflate's best: 2.5).
    let z = zstd::bulk::compress(exe, 19).expect("zstd to memory");
    let data = [format!("{:016x} {id}\n", hash(exe)).as_bytes(), &z].concat();
    [stub, &data, &(data.len() as u64).to_le_bytes(), PACKED].concat()
}

/// What a compressed download carries: its app's id, its exe's [`hash`],
/// the exe compressed.
#[cfg(feature = "oneclick")]
pub struct Packed<'a> {
    pub id: &'a str,
    pub hash: u64,
    z: &'a [u8],
}

/// The exe `file` carries packed; `None`: none, or damaged.
#[cfg(feature = "oneclick")]
pub fn packed(file: &[u8]) -> Option<Packed<'_>> {
    let (_, data, _) = appended(file, PACKED)?;
    let nl = data.iter().position(|&b| b == b'\n')?;
    let (hash, id) = std::str::from_utf8(&data[..nl]).ok()?.split_once(' ')?;
    crate::paths::id_ok(id).ok()?;
    Some(Packed { id, hash: u64::from_str_radix(hash, 16).ok()?, z: &data[nl + 1..] })
}

#[cfg(feature = "oneclick")]
impl Packed<'_> {
    /// The exe, unpacked and checked; `None`: damaged.
    pub fn exe(&self) -> Option<Vec<u8>> {
        zstd::stream::decode_all(self.z).ok().filter(|e| hash(e) == self.hash)
    }
}

/// FNV-1a over 64-bit words (8x fewer steps than over bytes: run at every
/// start of a kept copy): the unpacked exe's check, not a security one
/// (the download itself is what runs).
pub fn hash(bytes: &[u8]) -> u64 {
    const PRIME: u64 = 0x100_0000_01b3;
    let (words, rest) = bytes.as_chunks::<8>();
    let h = words.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ u64::from_le_bytes(*w)).wrapping_mul(PRIME));
    rest.iter().fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(PRIME))
}

#[cfg(all(test, feature = "oneclick"))]
mod tests {
    use super::*;

    #[test]
    fn a_packed_exe_comes_back_whole_and_smaller_signed_or_not() {
        let exe: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8 ^ (i / 997) as u8).collect();
        let stub = b"MZ the stub".repeat(50);
        let file = pack(&stub, "notes", &exe);
        assert!(file.starts_with(&stub) && file.len() < exe.len() / 2, "{}", file.len());
        let p = packed(&file).unwrap();
        assert_eq!((p.id, p.hash), ("notes", hash(&exe)));
        assert_eq!(p.exe().as_deref(), Some(&exe[..]));
        assert!(packed(&stub).is_none(), "nothing packed");
        let mut cut = file.clone();
        cut.truncate(file.len() - 1);
        assert!(packed(&cut).is_none(), "a download cut short");
        let mut bad = file.clone();
        let at = file.len() - 40;
        bad[at] ^= 1;
        assert!(packed(&bad).and_then(|p| p.exe()).is_none(), "a damaged exe is not given");
        assert!(packed(&pack(&stub, "../x", &exe)).is_none(), "an id is a folder name");
    }
}
