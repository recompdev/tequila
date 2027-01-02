//! A plain cover over the whole picture with a line on it: what a scene shows between two of its places, where there is nothing to see but the title
//! loading ([`crate::scene`]). The game runs on under it.
use std::sync::{Arc, Mutex};

use super::page::{ACCENT, GROUND, How, Page, QUIET, Side, TEXT};
use super::{Event, Pane, lock, paint, tell};

/// Three lines: small, large, small.
pub(crate) type Says = [String; 3];

static SAYS: Mutex<Option<Says>> = Mutex::new(None);

/// It comes down with this on it, or goes up (none). From any thread; it does not wait.
pub(crate) fn set(says: Option<Says>) {
    let mut now = lock(&SAYS);
    if *now != says {
        *now = says;
        drop(now);
        tell(Event::Changed);
    }
}

/// What is painted, for which size of picture.
#[derive(Default)]
pub(super) struct Curtain {
    painted: Option<(Says, [u32; 2], Arc<Pane>)>,
}

impl Curtain {
    /// Whether it looks any different now.
    pub(super) fn turn(&mut self, picture: [u32; 2]) -> bool {
        let says = lock(&SAYS).clone().filter(|_| picture.iter().all(|&n| n > 0));
        if self.painted.as_ref().map(|(says, size, _)| (says, size)) == says.as_ref().map(|says| (says, &picture)) {
            return false;
        }
        self.painted = says.map(|says| {
            let pane = Arc::new(cover(&says, picture));
            (says, picture, pane)
        });
        true
    }

    pub(super) fn pane(&self) -> Option<Arc<Pane>> {
        self.painted.as_ref().map(|(.., pane)| pane.clone())
    }
}

fn cover(says: &Says, picture: [u32; 2]) -> Pane {
    const WIDE: f32 = 44.0;
    let mut page = Page::wide(WIDE);
    page.more(9.0);
    page.covers = 1.0;
    let middle = |colour| How::of(colour).at(Side::Middle);
    page.words([1.0, 1.0], [WIDE - 2.0, 1.6], says[0].as_str(), middle(QUIET));
    page.words([1.0, 2.8], [WIDE - 2.0, 3.0], says[1].as_str(), middle(TEXT).em(2.0).bold());
    page.fill([WIDE / 2.0 - 2.0, 6.1], [4.0, 0.12], ACCENT);
    page.words([1.0, 6.6], [WIDE - 2.0, 1.6], says[2].as_str(), middle(QUIET));
    let [r, g, b] = GROUND.map(u32::from);
    let [width, height] = picture.map(|n| n as usize);
    let mut texels = vec![0xff00_0000 | r << 16 | g << 8 | b; width * height];
    let em = (picture[1] as f32 / 48.0).min(picture[0] as f32 / WIDE);
    match paint::paint(&page, em) {
        Ok((size, words)) => {
            let [w, h] = size.map(|n| n as usize);
            // (Without the panel's own edge and round corners: the words lie well inside of both.)
            let edge = em.ceil() as usize;
            let (left, top) = (width.saturating_sub(w) / 2, height.saturating_sub(h) / 2);
            for y in edge..h.saturating_sub(edge).min(height) {
                let (from, to) = (edge, w.saturating_sub(edge).min(width));
                if from < to {
                    texels[(top + y) * width + left + from..][..to - from].copy_from_slice(&words[y * w + from..y * w + to]);
                }
            }
        }
        Err(why) => tracing::warn!("panels: the curtain has no words: {why}"),
    }
    Pane { at: [0; 2], size: picture, texels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_covers_every_texel_and_says_its_words() {
        let says = ["Next".to_string(), "sunset drive".into(), "2 of 6".into()];
        for size in [[1280, 720], [640, 1100], [40, 30]] {
            let pane = cover(&says, size);
            assert_eq!((pane.at, pane.size, pane.texels.len()), ([0; 2], size, (size[0] * size[1]) as usize));
            assert!(pane.texels.iter().all(|t| t >> 24 == 255), "nothing of the picture is seen through it");
        }
        let pane = cover(&says, [1280, 720]);
        let ground = pane.texels[0];
        assert!(pane.texels.iter().filter(|&&t| t != ground).count() > 1000);
        assert!(pane.texels[..1280 * 200].iter().all(|&t| t == ground), "no edge of a panel is left");
    }

    #[test]
    fn it_is_painted_once_and_goes_again() {
        let mut curtain = Curtain::default();
        *lock(&SAYS) = Some(["a".into(), "b".into(), "c".into()]);
        assert!(!curtain.turn([0, 0]) && curtain.pane().is_none(), "nobody would see it");
        assert!(curtain.turn([320, 200]) && curtain.pane().is_some());
        assert!(!curtain.turn([320, 200]));
        assert!(curtain.turn([640, 400]), "another size");
        *lock(&SAYS) = None;
        assert!(curtain.turn([640, 400]) && curtain.pane().is_none());
    }
}
