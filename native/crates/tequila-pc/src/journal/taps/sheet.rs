//! Which textures the lab's sheets keep whole ([`crate::journal`], level 5), beside those somebody named.
use super::*;
use std::collections::HashSet;

/// The most bytes of one sheet, in MiB, if nothing else is said (`TEQUILA_JOURNAL_WHOLE`). They are in the PC's memory until they are written.
const MOST: u64 = 384;

/// Whether a sheet is asked for and not yet begun.
pub(in crate::render) fn asked() -> bool {
    ANY.load(Relaxed)
}

/// Of those in use now the ones that are pictures of the scene, or half as wide: what a frame hands on from step to step. The small ones first: those
/// are what it is made of, and the large ones what came out.
pub(super) fn whole(textures: &[Arc<Tex>]) -> HashSet<u32> {
    if !crate::journal::keeps_whole() {
        return HashSet::new();
    }
    let most = std::env::var("TEQUILA_JOURNAL_WHOLE").ok().and_then(|said| said.trim().parse().ok()).unwrap_or(MOST) << 20;
    // (The engine's own count of frames: the last one any of them was used in is this one.)
    let now = textures.iter().map(|t| t.last_used()).max().unwrap_or(0);
    let mut all: Vec<_> = textures.iter().filter(|t| is_picture(t.title.width, t.title.height.into(), t.title.depth) && now.saturating_sub(t.last_used()) <= 3).collect();
    all.sort_by_key(|t| (t.takes(), t.id));
    let mut left = most;
    all.into_iter().map_while(|t| Some((t.id, left = left.checked_sub(t.takes())?).0)).collect()
}

/// Whether one of that size may show the scene. (Shadow maps and atlases are as high as they are wide.)
fn is_picture(width: u64, height: u64, depth: u32) -> bool {
    depth <= 1 && width >= 640 && height >= 256 && width * 2 > height * 3 && width < height * 4
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shadow_map_is_no_picture() {
        let is = |w, h| super::is_picture(w, h, 1);
        assert!(is(2560, 1440) && is(1488, 832) && is(744, 416) && is(1720, 720) && !is(2048, 2048) && !is(2048, 8192) && !is(372, 208));
    }
}
