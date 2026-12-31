//! Exact D3D12 prebuild answers. The recorder has a private first level.
//! The engine's sizing hooks and recorder misses share a bounded second
//! level for this device only. Never cache geometry contents or GPU addresses.
use super::{Geometry, Inputs, Sum, TOP};
use std::hash::Hasher;
use std::sync::Mutex;

pub(in crate::render) const MAX_GEOMETRIES: usize = 32;
const LARGE_LIMIT: usize = 256;
const SMALL: usize = 1024;
const LARGE: usize = 64;
const TOPS: usize = 256;

#[derive(Default)]
pub(in crate::render) struct Prebuild {
    key: Option<(u32, u32, u32)>,
    shapes: Vec<[u64; 5]>,
    pub(in crate::render) sizes: [u64; 3],
}

fn shape(g: &Geometry) -> [u64; 5] {
    let [kind_flags, transform_or_count, formats, counts, ..] = g.0;
    if g.of_triangles() {
        // Rays::sizes substitutes fixed addresses. Only transform presence matters, and
        // index-buffer presence is determined by formats and counts.
        [kind_flags, u64::from(transform_or_count != 0), formats, counts, g.stride()]
    } else {
        [kind_flags, transform_or_count, 0, 0, g.stride()]
    }
}

impl Prebuild {
    pub(in crate::render) fn matches(&self, key: (u32, u32, u32), geometry: &[Geometry]) -> bool {
        self.key == Some(key) && self.shapes.iter().copied().eq(geometry.iter().map(shape))
    }

    pub(in crate::render) fn remember(&mut self, key: (u32, u32, u32), geometry: &[Geometry], sizes: [u64; 3]) {
        self.shapes.clear();
        self.shapes.extend(geometry.iter().map(shape));
        self.key = Some(key);
        self.sizes = sizes;
    }
}

/// Separate the varying instance counts from BLAS and bound the number of
/// long shape lists retained across streaming bursts. Never wait on a worker
/// or hold a lock while calling the driver.
pub(super) struct Shared(Vec<Mutex<Prebuild>>);

/// The hook doesn't need the refit hash. Sample counts in constant time
/// for placement only. Every hit still checks all ordered shapes below.
fn index(of: &Inputs, flags: u32, geometry: &[Geometry]) -> usize {
    if of.kind == TOP {
        return SMALL + LARGE + (of.count as usize ^ flags as usize) % TOPS;
    }
    let mut hash = Sum::default();
    hash.write_u64(u64::from(of.count) | u64::from(flags) << 32);
    let counts = |g: &Geometry| if g.of_triangles() { g.0[3] } else { g.0[1] };
    if let Some(first) = geometry.first() {
        hash.write_u64(counts(first));
    }
    if let [_, .., last] = geometry {
        hash.write_u64(counts(last));
    }
    let hash = hash.finish() as usize;
    if geometry.len() > MAX_GEOMETRIES { SMALL + hash % LARGE } else { hash % SMALL }
}

impl Shared {
    pub(super) fn new(enabled: bool) -> Self {
        let mut slots = Vec::new();
        if enabled {
            slots.resize_with(SMALL + LARGE + TOPS, Mutex::default);
        }
        Self(slots)
    }

    pub(super) fn get(&self, of: &Inputs, geometry: &[Geometry], ask: impl FnOnce() -> [u64; 3]) -> [u64; 3] {
        if self.0.is_empty() || geometry.len() > LARGE_LIMIT {
            return ask();
        }
        let key = (of.kind, of.wanted(), of.count);
        let slot = &self.0[index(of, key.1, geometry)];
        if let Ok(entry) = slot.try_lock() && entry.matches(key, geometry) {
            return entry.sizes;
        }
        let sizes = ask();
        if let Ok(mut entry) = slot.try_lock() {
            entry.remember(key, geometry, sizes);
        }
        sizes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_answers_are_exact_bounded_and_device_local() {
        let cache = Shared::new(true);
        let of = Inputs::new(1, 5, 4, 0);
        let tri = Geometry([0, 0, 57 | 6 << 32, 12 | 8 << 32, 256, 512, 12]);
        let boxes = Geometry([1, 12, 1024, 24, 0, 0, 0]);
        let get = |g: &[Geometry], n| cache.get(&of, g, || [n; 3]);
        let original = [tri, tri, boxes, tri];
        assert_eq!(get(&original, 1), [1; 3]);
        let mut moved = original;
        moved[0].0[4] += 256;
        moved[0].0[5] += 256;
        moved[2].0[2] += 256;
        assert_eq!(get(&moved, 2), [1; 3]);
        let slot = index(&of, of.wanted(), &original);
        for (i, word) in [(1, 0), (1, 1), (1, 2), (1, 3), (1, 6), (2, 1), (2, 3)] {
            let mut changed = original;
            changed[i].0[word] += 1;
            assert_eq!(index(&of, of.wanted(), &changed), slot);
            assert_eq!(get(&changed, 3), [3; 3]);
            assert_eq!(get(&original, 1), [1; 3]);
        }
        let reversed = [tri, boxes, tri, tri];
        assert_eq!(get(&reversed, 4), [4; 3]);
        let other_flags = Inputs::new(1, 4, 4, 0);
        assert_eq!(cache.get(&other_flags, &reversed, || [5; 3]), [5; 3]);
        for (count, answer) in [(1, 6), (1 + TOPS as u32, 7)] {
            assert_eq!(cache.get(&Inputs::new(TOP, 4, count, 0), &[], || [answer; 3]), [answer; 3]);
        }
        for count in [MAX_GEOMETRIES + 1, LARGE_LIMIT, LARGE_LIMIT + 1] {
            let of = Inputs::new(1, 5, count as u32, 0);
            let geometry = vec![tri; count];
            let first = cache.get(&of, &geometry, || [8; 3]);
            let next = cache.get(&of, &geometry, || [9; 3]);
            assert_eq!(first == next, count <= LARGE_LIMIT);
        }
        // A busy slot must not block sizing. A new device starts empty.
        let _busy = cache.0[slot].lock().unwrap();
        assert_eq!(get(&reversed, 10), [10; 3]);
        assert_eq!(Shared::new(true).get(&of, &reversed, || [11; 3]), [11; 3]);
        let disabled = Shared::new(false);
        for n in [12, 13] {
            assert_eq!(disabled.get(&of, &original, || [n; 3]), [n; 3]);
        }
    }
}
