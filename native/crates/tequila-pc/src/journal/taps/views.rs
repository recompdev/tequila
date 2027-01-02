//! What the journal hears of the views programs see.
use super::*;

impl Views {
    /// The numbers of all textures of ours that a view the engine keeps shows, for the journal. (A program can read those without a word to us.)
    pub(crate) fn standing(&self) -> std::collections::HashSet<u32> {
        let mut all = std::collections::HashSet::new();
        let mut last = 0;
        for shows in &self.texture_of[..TITLE as usize] {
            let id = shows.load(Relaxed);
            if id != last {
                (last, _) = (id, all.insert(id));
            }
        }
        all.remove(&0);
        all
    }

    /// All views of bytes the engine keeps by number, for the journal: the number, the card's address, how many bytes, and whether it can write.
    pub(crate) fn of_bytes_by_number(&self, mut each: impl FnMut(u32, u64, u64, bool)) {
        for slot in 0..TITLE {
            if self.texture_in(slot) == 0
                && let (va, len @ 1.., write) = self.bytes_in(slot)
            {
                each(slot, va, len, write);
            }
        }
    }

    /// For the journal, in a frame that is watched ([`super::lives`]): a program of this list sees what the slot shows.
    #[cold]
    fn seen(&self, slot: u32, unordered: bool) {
        use crate::render::lives::{self, For};
        match self.texture_in(slot) {
            0 if lives::of_bytes() => {
                let (va, len, _) = self.bytes_in(slot);
                lives::bytes(if unordered { For::Writes } else { For::Reads }, va, len, true);
            }
            id => lives::seen(id, unordered),
        }
    }

    /// The same, if a frame is watched.
    #[inline]
    pub(in crate::render) fn tells(&self, slot: u32, unordered: bool) {
        if crate::render::lives::watching() {
            self.seen(slot, unordered);
        }
    }

    /// The same for a place in a ready table.
    #[inline]
    pub(in crate::render) fn tells_at(&self, place: u32, unordered: bool) {
        if crate::render::lives::watching() {
            self.seen(self.of(place), unordered);
        }
    }
}
