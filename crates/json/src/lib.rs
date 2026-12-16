//! JSON state helpers kept apart from `aio-rs`'s core: persisted-state
//! filters, patches and merges, canonical hashes, and JavaScript numbers.
//! No aio runtime types: they run the same in the store and in a page.
pub mod filter;
pub mod js;
pub mod merge;
pub mod patch;
pub mod sha256;

/// A JSON object of `pairs`, each inserted (the last of a key wins, as
/// `collect()`'s): a `collect()` into a map makes a sort of its own for each
/// iterator, ~3.5 KB of a binary each.
pub(crate) fn object(
    pairs: impl IntoIterator<Item = (String, serde_json::Value)>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut m = serde_json::Map::new();
    for (k, v) in pairs {
        m.insert(k, v);
    }
    m
}

/// `v` sorted by `cmp`, stably, through the one sort every caller shares (a
/// sort of `u32` positions): each element type's own sort is ~3 KB of a web
/// build's code.
pub(crate) fn sort_by<T>(v: &mut Vec<T>, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) {
    if v.len() < 2 {
        return;
    }
    let order = merged(v.len(), &|a, b| cmp(&v[a as usize], &v[b as usize]));
    let mut old: Vec<Option<T>> = std::mem::take(v).into_iter().map(Some).collect();
    v.extend(order.iter().filter_map(|&i| old[i as usize].take()));
}

/// The positions `0..n` in stable order by `cmp`: a bottom-up merge sort,
/// a run already in order copied whole (sorted input costs one pass).
fn merged(n: usize, cmp: &dyn Fn(u32, u32) -> std::cmp::Ordering) -> Vec<u32> {
    let (mut v, mut buf): (Vec<u32>, Vec<u32>) = ((0..n as u32).collect(), vec![0; n]);
    let mut width = 1;
    while width < n {
        for start in (0..n).step_by(2 * width) {
            let (mid, end) = ((start + width).min(n), (start + 2 * width).min(n));
            if mid == end || cmp(v[mid - 1], v[mid]).is_le() {
                buf[start..end].copy_from_slice(&v[start..end]);
                continue;
            }
            let (mut i, mut j, mut k) = (start, mid, start);
            while i < mid && j < end {
                if cmp(v[i], v[j]).is_le() {
                    buf[k] = v[i];
                    i += 1;
                } else {
                    buf[k] = v[j];
                    j += 1;
                }
                k += 1;
            }
            buf[k..k + (mid - i)].copy_from_slice(&v[i..mid]);
            let k = k + (mid - i);
            buf[k..k + (end - j)].copy_from_slice(&v[j..end]);
        }
        // Swap only what was written: a sorted run is copied whole.
        for start in (0..n).step_by(2 * width) {
            let end = (start + 2 * width).min(n);
            v[start..end].copy_from_slice(&buf[start..end]);
        }
        width *= 2;
    }
    v
}
