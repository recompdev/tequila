//! The card's memory, and what Tequila keeps in it.
use std::sync::atomic::Ordering::Relaxed;

use tequila_journal::{note, wants};

use crate::render;

pub(super) fn sample(targets: &mut super::targets::Before) {
    // (Windows' own word, as F9 has it.)
    if let Some([[used, budget], [beside, beside_budget]]) = render::figures::memory() {
        note!(CardMemory { used, budget, beside, beside_budget, moved_out: render::strayed::bytes() });
    }
    let Some(renderer) = render::figures::renderer() else { return };
    if wants::<tequila_journal::kinds::CardPools>() {
        let kept = render::figures::kept();
        note!(CardPools { files: kept.files, free: kept.free, targets: kept.drawn, buffers: kept.buffers, rays: kept.rays });
    }
    let c = &renderer.textures.counts;
    let [made, again, released, rested, rested_bytes, failed] = [&c.made, &c.again, &c.released, &c.rested, &c.rested_bytes, &c.failed].map(|n| n.load(Relaxed));
    note!(OwnTextures { made, again, released, rested, rested_bytes, failed });
    let [made, again, went, went_bytes, refused] = [&c.twins, &c.twins_again, &c.twins_went, &c.twins_went_bytes, &c.twins_refused].map(|n| n.load(Relaxed));
    note!(DepthCopies { made, again, went, went_bytes, refused });
    super::targets::sample(renderer, targets);
}
