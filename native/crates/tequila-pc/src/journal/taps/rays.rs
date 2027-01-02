//! What the journal asks of the structures for rays.
use super::*;

impl Rays {
    /// For the journal: how many structures there are, their bytes, what is kept beside them, and the bytes of those that were made smaller, that were not
    /// built, and that lie in the engine's own stretch.
    pub(crate) fn structures(&self) -> [u64; 6] {
        self.inspect(|taken| {
            taken.values().fold([taken.len() as u64, 0, 0, 0, 0, 0], |[n, all, beside, small, bare, dealt], t| {
                let of = |yes: bool| if yes { t.len } else { 0 };
                let (smaller, none) = (t.built.is_some_and(|b| b.small), t.built.is_none());
                [n, all + t.len, beside + t.beside.map_or(0, |b| b.1), small + of(smaller), bare + of(none), dealt + of(t.dealt)]
            })
        })
    }

    /// Bytes that are in use for structures and their triangles, and the memory behind them, for the journal.
    pub(crate) fn holes(&self) -> [u64; 2] {
        let ((_, memory), (kept, pool)) = (self.structures.bytes(), self.pool.bytes());
        // (The stretch the engine deals out by itself is taken as addresses, most of them with no memory behind them: only structures count.)
        let taken: u64 = self.inspect(|taken| taken.values().map(|t| t.len).sum());
        [taken + kept, memory + pool]
    }
}
