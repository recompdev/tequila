//! What the journal hears and asks of the files' textures.
use super::*;

/// In how many pieces the bytes of a texture came, and when the first was begun.
#[derive(Default)]
pub(super) struct Heard {
    came: u64,
    began: Option<Instant>,
}

impl Heard {
    /// All of them are there. Gives back whose they are.
    pub(super) fn came(&self, b: &Buffer, tex: &Arc<Tex>) -> Option<(u64, usize)> {
        let whose = (b.handle, Arc::as_ptr(tex) as usize);
        crate::journal::texture_came(whose, b.bytes as u64, self.came, self.began);
        Some(whose)
    }
}

impl Landed {
    /// A piece came.
    #[inline]
    pub(super) fn hears(&mut self) {
        if crate::journal::follows_textures() {
            let heard = self.heard.get_or_insert_default();
            heard.came += 1;
            heard.began = [heard.began, crate::journal::read_began()].into_iter().flatten().min();
        }
    }
}

/// A change that was just begun: the texture of the card's, its file's path and its place there, how many levels there were, it gets and can have.
pub(super) struct Opened(usize, (u32, u32), Option<u32>, u32, u32);

/// The last change of this one, if the journal wants to know. `had`: the first level there was.
#[inline]
pub(super) fn opened(r: &Record, had: Option<u32>) -> Option<Opened> {
    if !crate::journal::follows_textures() {
        return None;
    }
    let (tex, c, mips) = (r.changes.back()?.tex.as_ref()?, r.content?, r.mips());
    // (Levels are counted from the finest here, and there from the coarsest.)
    let levels = |first: u32| mips.saturating_sub(first);
    Some(Opened(Arc::as_ptr(tex) as usize, (c.path, c.index), had.map(levels), levels(r.target), mips))
}

/// Tells the journal of it.
#[inline]
pub(super) fn told(handle: u64, opened: Option<Opened>) {
    if let Some(Opened(tex, content, had, gets, mips)) = opened {
        crate::journal::texture_opens((handle, tex), content, had, gets, mips);
    }
}

impl Files {
    /// Since the start: times made finer, coarser, changes that came to nothing, textures shown, the microseconds from their first bytes until then, and
    /// the most of one.
    pub(crate) fn changes(&self) -> [u64; 6] {
        let c = &self.counts;
        [&c.grown, &c.shrunk, &c.refused, &c.shown, &c.way, &c.way_most].map(|n| n.load(Relaxed))
    }
}
