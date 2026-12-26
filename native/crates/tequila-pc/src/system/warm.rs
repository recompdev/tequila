//! Streams that were unpacked a short time ago, once more: turning the camera often asks for the same ones again (docs/PC_SYSTEM.md, "Files"). The
//! rules are those of Tequila's `crates/larp-hle/src/modules/dstorage/inflate_cache.rs`, which has them from VODKA v0.7.7 (GPL-3.0-or-later):
//! sixteen parts, each with its own lock; what was asked for a second time is let go one round later than what was not; and all of it goes when the PC
//! has no memory for a read. `LARP_INFLATE_CACHE_MB`: how much there is of it (0: none; not said: by the PC's memory).
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::store::Key as Asked;

const PARTS: usize = 16;
const ENTRIES: usize = 4096;
/// Larger ones are not kept, and smaller ones are quicker unpacked than looked for.
const MOST: usize = 4 << 20;
const LEAST: usize = 4096;

/// Which one it is: the place in a file, or the packed bytes themselves by their sum, for others may lie there the next time; and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    File(Asked),
    Memory([u8; 32], u32),
}

impl Key {
    pub(super) fn of_memory(packed: &[u8], bytes: u32) -> Key {
        Key::Memory(*blake3::hash(packed).as_bytes(), bytes)
    }
}

#[derive(Default)]
struct Part {
    bytes: usize,
    order: VecDeque<Key>,
    /// What there is, and whether it was asked for since it was looked at last.
    kept: HashMap<Key, (Arc<Vec<u8>>, bool)>,
}

impl Part {
    fn get(&mut self, key: &Key) -> Option<Arc<Vec<u8>>> {
        let (bytes, again) = self.kept.get_mut(key)?;
        *again = true;
        Some(bytes.clone())
    }

    /// Those that have to go for it, for the caller to free without the lock.
    fn put(&mut self, key: Key, bytes: Arc<Vec<u8>>, most: usize) -> Vec<Arc<Vec<u8>>> {
        let (mut gone, n) = (Vec::new(), bytes.len());
        let Entry::Vacant(place) = self.kept.entry(key) else { return gone };
        place.insert((bytes, false));
        while self.bytes + n > most || self.order.len() >= ENTRIES {
            let Some(old) = self.order.pop_front() else { break };
            let Entry::Occupied(mut entry) = self.kept.entry(old) else { continue };
            if std::mem::take(&mut entry.get_mut().1) {
                self.order.push_back(old);
                continue;
            }
            let (old, _) = entry.remove();
            self.bytes -= old.len();
            gone.push(old);
        }
        self.order.push_back(key);
        self.bytes += n;
        gone
    }
}

pub(super) struct Warm {
    parts: [Mutex<Part>; PARTS],
    /// Bytes a part may have.
    most: usize,
    hits: AtomicU64,
}

fn lock(part: &Mutex<Part>) -> std::sync::MutexGuard<'_, Part> {
    part.lock().unwrap_or_else(|e| e.into_inner())
}

/// Spare evicted buffers kept for reuse without zero-filling.
const SPARES_MAX: usize = 64;

static SPARES: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

fn recycle(buf: Arc<Vec<u8>>) {
    if let Ok(mut v) = Arc::try_unwrap(buf)
        && v.capacity() <= MOST
    {
        v.clear();
        let mut spares = SPARES.lock().unwrap_or_else(|e| e.into_inner());
        if spares.len() < SPARES_MAX {
            spares.push(v);
        }
    }
}

/// MiB by how many GiB of memory the PC has.
fn mib(gib: Option<u64>) -> usize {
    match gib {
        Some(48..) => 768,
        Some(24..) => 512,
        Some(15..) => 192,
        _ => 0,
    }
}

fn gib() -> Option<u64> {
    let mut all = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a place of the right size.
    (unsafe { GlobalMemoryStatusEx(&mut all) } != 0).then_some(all.ullTotalPhys >> 30)
}

impl Warm {
    /// As the player says, else by the PC's memory.
    pub(super) fn asked() -> Warm {
        let said = std::env::var("LARP_INFLATE_CACHE_MB").ok().and_then(|v| v.trim().parse::<usize>().ok());
        let mib = said.unwrap_or_else(|| mib(gib())).min(2048);
        tracing::info!("files: {mib} MiB for streams unpacked a short time ago");
        Warm::new(mib << 20)
    }

    fn new(bytes: usize) -> Warm {
        Warm { parts: Default::default(), most: bytes / PARTS, hits: AtomicU64::new(0) }
    }

    /// Whether one so large is kept.
    pub(super) fn takes(&self, bytes: usize) -> bool {
        (LEAST..=MOST.min(self.most)).contains(&bytes)
    }

    fn part(&self, key: &Key) -> &Mutex<Part> {
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(key, &mut hasher);
        &self.parts[(std::hash::Hasher::finish(&hasher) >> 60) as usize]
    }

    /// Puts it into `out`, and says how many bytes it has.
    pub(super) fn get(&self, key: &Key, out: &mut [u8]) -> Option<usize> {
        let bytes = lock(self.part(key)).get(key)?;
        out.get_mut(..bytes.len())?.copy_from_slice(&bytes);
        self.hits.fetch_add(1, Relaxed);
        Some(bytes.len())
    }

    /// Whether it is there.
    pub(super) fn has(&self, key: &Key) -> bool {
        lock(self.part(key)).kept.contains_key(key)
    }

    /// Room for one that is to be [`put`][Self::put] there; none: there is no memory for it.
    pub(super) fn room(bytes: usize) -> Option<Vec<u8>> {
        let mut room = Vec::new();
        room.try_reserve_exact(bytes).ok()?;
        room.resize(bytes, 0);
        Some(room)
    }

    /// Uninitialized storage for zlib_uninit, reusing an evicted spare buffer when available.
    pub(super) fn room_uninit(bytes: usize) -> Option<Vec<u8>> {
        if bytes <= MOST {
            let mut spares = SPARES.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = spares.iter().position(|b| b.capacity() >= bytes) {
                let mut v = spares.swap_remove(pos);
                v.clear();
                return Some(v);
            }
        }
        let mut room = Vec::new();
        room.try_reserve_exact(bytes).ok()?;
        Some(room)
    }

    pub(super) fn put(&self, key: Key, bytes: Vec<u8>) {
        if self.takes(bytes.len()) {
            let gone = lock(self.part(&key)).put(key, Arc::new(bytes), self.most);
            for old in gone {
                recycle(old);
            }
        }
    }

    /// The PC is short of memory: all of it goes. (What is being copied just now stays until that is done.)
    pub(super) fn let_go(&self) {
        for part in &self.parts {
            let gone = std::mem::take(&mut *lock(part));
            drop(gone);
        }
        SPARES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// How often one was there, and how many bytes there are.
    pub(super) fn line(&self) -> String {
        let bytes: usize = self.parts.iter().map(|part| lock(part).bytes).sum();
        format!("{} streams unpacked before ({} MiB of them)", self.hits.load(Relaxed), bytes >> 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(i: u32) -> Key {
        Key::of_memory(&i.to_le_bytes(), 5000)
    }

    #[test]
    fn as_much_as_the_pc_has_room_for() {
        assert_eq!([None, Some(8), Some(15), Some(23), Some(31), Some(47), Some(63)].map(mib), [0, 0, 192, 192, 512, 512, 768]);
        assert!(!Warm::new(0).takes(LEAST), "switched off");
        let warm = Warm::new(PARTS << 20);
        assert!(warm.takes(1 << 20) && !warm.takes((1 << 20) + 1) && !warm.takes(LEAST - 1));
        assert!(!Warm::new(2 << 30).takes(MOST + 1));
    }

    #[test]
    fn what_was_put_there_comes_back_until_it_goes() {
        let warm = Warm::new(PARTS << 20);
        let (bytes, mut out) = (vec![7u8; 5000], vec![0u8; 6000]);
        assert_eq!(warm.get(&key(1), &mut out), None);
        warm.put(key(1), bytes.clone());
        assert_eq!(warm.get(&key(1), &mut out), Some(5000));
        assert!(out[..5000] == bytes[..] && out[5000..] == [0; 1000] && warm.has(&key(1)));
        assert_eq!(warm.get(&key(1), &mut out[..100]), None, "no room for it");
        assert_ne!(Key::of_memory(&[1], 5000), Key::of_memory(&[1], 5001), "another size is another one");
        warm.let_go();
        assert!(!warm.has(&key(1)));
    }

    /// What is asked for again and again outlasts what comes by once.
    #[test]
    fn those_asked_for_twice_stay_longer() {
        let mut part = Part::default();
        let of = |n: usize| -> Arc<Vec<u8>> { Arc::new(vec![0u8; n]) };
        for i in 0..4 {
            assert!(part.put(key(i), of(100), 400).is_empty());
        }
        assert!(part.put(key(3), of(100), 400).is_empty(), "it is there already");
        part.get(&key(0));
        assert_eq!(part.put(key(4), of(100), 400).len(), 1);
        assert!(part.kept.contains_key(&key(0)) && !part.kept.contains_key(&key(1)) && part.bytes == 400);
        // One that takes the room of three.
        assert_eq!(part.put(key(5), of(300), 400).len(), 3);
        assert_eq!((part.bytes, part.order.len(), part.kept.len()), (400, 2, 2));
        // Many small ones: no more than so many.
        let mut part = Part::default();
        (0..ENTRIES as u32 + 10).for_each(|i| drop(part.put(key(i), of(1), 1 << 20)));
        assert_eq!((part.order.len(), part.kept.len(), part.bytes), (ENTRIES, ENTRIES, ENTRIES));
    }
}
