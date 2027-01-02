//! The PC's memory, and the engine's pool in it for what it streams.
use tequila_journal::{kinds::Ram, note, wants};

use crate::system;

pub(super) fn asks() -> bool {
    wants::<Ram>()
}

pub(super) fn sample(memory: Option<[u64; 2]>) {
    if let Some([game, free]) = memory {
        note!(Ram { game, free });
    }
    if let Some([used, budget]) = system::streamed::stands() {
        note!(Streamed { used, budget, refused: system::pool_size::refusals() });
    }
}
