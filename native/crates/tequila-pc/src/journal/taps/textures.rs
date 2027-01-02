//! What the journal asks of the textures.
use super::*;

impl Textures {
    /// The frame that runs, by the count [`Self::used`] goes by.
    pub(crate) fn now(&self) -> u64 {
        self.frame.load(Relaxed)
    }

    /// Shows `f` each that is there, with the frame something last used it in, for the journal. (No use of it, and nobody holds one for that.)
    pub(crate) fn look(&self, mut f: impl FnMut(&Tex, u64)) {
        for shard in &self.live.shards {
            shard.0.read().unwrap_or_else(|e| e.into_inner()).values().for_each(|t| f(t, t.used.load(Relaxed)));
        }
    }
}

impl Tex {
    /// The frame something last used it in, as [`Textures`] counts them.
    pub(crate) fn last_used(&self) -> u64 {
        self.used.load(Relaxed)
    }

    /// What it takes of the card's memory, without its twins.
    pub(crate) fn takes(&self) -> u64 {
        self.own_bytes
    }
}
