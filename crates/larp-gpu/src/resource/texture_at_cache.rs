//! Bounded per-thread lookup adapted from Bud-Open (LarpCity #1279,
//! 1b3a83d589b9) via ka1qux/clancy-larp 072268e50d1a. On by default in
//! Tequila since 0.3.0; `LARP_TEXTURE_AT_CACHE=0` (or `off`/`false`) turns it off.
//!
//! A weak entry never keeps a texture alive. Pin the last answer on the
//! calling thread across the raw-pointer handoff to descriptor creation.
//! Staged views and recorded lists then hold the host copy themselves.

use std::cell::RefCell;
use std::sync::{Arc, OnceLock, Weak};

use super::{Placed, This};
use crate::host::FastMap;

fn requested(raw: Option<&str>) -> bool {
    raw.is_none_or(|raw| {
        let s = raw.trim();
        !(s == "0" || s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("false"))
    })
}

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var("LARP_TEXTURE_AT_CACHE").ok().as_deref()))
}

type Key = (u64, [u32; 14]);
type Entries<T> = FastMap<Key, Weak<T>>;
const LIMIT: usize = 16_384;

struct Cache<T> {
    current: Entries<T>,
    previous: Entries<T>,
}

impl<T> Cache<T> {
    fn new() -> Self {
        Self { current: FastMap::default(), previous: FastMap::default() }
    }

    fn insert(&mut self, key: Key, value: Weak<T>) {
        if self.current.len() >= LIMIT {
            std::mem::swap(&mut self.current, &mut self.previous);
            self.current.clear();
        }
        self.current.insert(key, value);
    }

    fn get(&mut self, key: Key) -> Option<Arc<T>> {
        if let Some(weak) = self.current.get(&key) {
            return weak.upgrade();
        }
        let weak = self.previous.remove(&key)?;
        let found = weak.upgrade()?;
        self.insert(key, weak);
        Some(found)
    }
}

thread_local! {
    static LOCAL: RefCell<Cache<Placed>> = RefCell::new(Cache::new());
    static PIN: RefCell<Option<Arc<Placed>>> = const { RefCell::new(None) };
}

fn resolve<T>(cache: &RefCell<Cache<T>>, id: Key, table: impl FnOnce() -> Option<Arc<T>>) -> Option<Arc<T>> {
    if let Some(hit) = cache.borrow_mut().get(id) {
        return Some(hit);
    }
    // Creation may reenter lookup. Never call it with a TLS borrow.
    let found = table()?;
    cache.borrow_mut().insert(id, Arc::downgrade(&found));
    Some(found)
}

pub(super) fn lookup(
    address: u64,
    key: &[u32; 14],
    table: impl FnOnce(u64, &[u32; 14]) -> Option<Arc<Placed>>,
) -> Option<This> {
    let found = if enabled() {
        LOCAL.try_with(|map| resolve(map, (address, *key), || table(address, key))).ok()??
    } else {
        table(address, key)?
    };
    let this = found.get()?;
    // During TLS teardown there is no safe place to pin a raw answer.
    PIN.try_with(|pin| pin.replace(Some(found))).ok()?;
    Some(this)
}

/// The caller holds a host Arc, which blocks eviction until its last use.
pub(super) fn handed_off(this: This) {
    let _ = PIN.try_with(|pin| {
        let mut pin = pin.borrow_mut();
        if pin.as_ref().and_then(|entry| entry.get()) == Some(this) {
            *pin = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::placed_desc_key;

    #[test]
    fn opt_out_only() {
        for off in ["off", "0", " 0 ", "false", "OFF"] {
            assert!(!requested(Some(off)));
        }
        assert!(requested(None));
    }

    #[test]
    fn expired_identities_miss_even_after_promotion_and_address_reuse() {
        let mut cache = Cache::new();
        let first = Arc::new(1);
        let mut desc = [3; 14];
        let key = (7, placed_desc_key(&desc));
        cache.insert(key, Arc::downgrade(&first));
        desc[1] = 8;
        desc[13] = 9;
        assert_eq!(cache.get((7, placed_desc_key(&desc))), Some(first.clone()));
        assert_eq!(cache.get((8, key.1)), None);
        desc[2] += 1;
        assert_eq!(cache.get((7, placed_desc_key(&desc))), None);
        std::mem::swap(&mut cache.current, &mut cache.previous);
        assert_eq!(cache.get(key), Some(first.clone()));
        drop(first);
        assert_eq!(cache.get(key), None);
        let other = Arc::new(2);
        cache.insert(key, Arc::downgrade(&other));
        assert_eq!(cache.get(key), Some(other));
    }

    #[test]
    fn misses_retry_and_allow_nested_lookup() {
        let cache = RefCell::new(Cache::new());
        let key = (1, [0; 14]);
        assert!(resolve(&cache, key, || None).is_none());
        let first = resolve(&cache, key, || resolve(&cache, (2, key.1), || Some(Arc::new(1))));
        assert_eq!(resolve(&cache, key, || unreachable!()), first);
        assert_eq!(resolve(&cache, (2, key.1), || unreachable!()), first);
    }

    #[test]
    fn generations_promote_hot_hits_and_evict_cold_ones() {
        let mut cache = Cache::new();
        let id = Arc::new(1);
        let key = |n| (n as u64, [0; 14]);
        for n in 0..=LIMIT {
            cache.insert(key(n), Arc::downgrade(&id));
        }
        assert_eq!((cache.current.len(), cache.previous.len()), (1, LIMIT));
        assert_eq!(cache.get(key(0)), Some(id.clone()));
        for n in LIMIT + 1..2 * LIMIT {
            cache.insert(key(n), Arc::downgrade(&id));
        }
        assert_eq!((cache.current.len(), cache.previous.len()), (1, LIMIT));
        assert_eq!(cache.get(key(0)), Some(id));
        assert_eq!(cache.get(key(1)), None);
    }
}
