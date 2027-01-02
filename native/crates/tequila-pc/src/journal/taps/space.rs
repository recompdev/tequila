//! What the journal asks of the title's memory on the card.
use super::*;

/// A place in the windows that shows no memory for a while.
pub(crate) type Hole = Place;

impl Space {
    /// As [`Self::read`], but the frames' data from where the processor wrote it: the card's copy of it may come later.
    ///
    /// # Safety
    /// As [`Self::read`].
    pub(crate) unsafe fn read_own(&self, address: u64, to: *mut u8, len: u64) -> bool {
        match self.arena.get() {
            // SAFETY: inside the block, which stays; the caller's for the other side.
            Some(b) if address.wrapping_sub(b.address) < b.len && len <= b.address + b.len - address => unsafe {
                std::ptr::copy_nonoverlapping((b.cpu + (address - b.address)) as *const u8, to, len as usize);
                true
            },
            // SAFETY: the caller's.
            _ => unsafe { self.read(address, to, len) },
        }
    }

    /// Bytes of the card's heaps that are dealt out in pieces, how many of them are, and how many are in heaps with nothing in them, for the journal.
    pub(crate) fn holes(&self) -> [u64; 3] {
        let b = self.lock();
        let of = b.heaps.iter().filter(|t| !t.shows.is_empty() && t.heap.as_ref().is_some_and(|heap| heap.local));
        of.fold([0; 3], |[all, used, empty], t| [all + HEAP, used + u64::from(t.used) * GRANULE, empty + if t.used == 0 { HEAP } else { 0 }])
    }

    /// Takes the memory away from these bytes for the card, in all places that show it, as far as pieces lie in them whole: they read as noughts, and what is
    /// written there is lost, until [`Self::gives_back`]. The books stay as they are. How many pieces, and where they were shown.
    pub(crate) fn takes(&self, address: u64, len: u64) -> (u64, Vec<Hole>) {
        let b = self.lock();
        let (mut holes, mut pieces) = (Vec::new(), 0);
        for g in address.div_ceil(GRANULE)..(address + len) / GRANULE {
            let Some(&(heap, tile)) = b.places.get(&g) else { continue };
            let shows = b.heaps.get(heap as usize).and_then(|t| t.shows.get(tile as usize));
            let before = holes.len();
            holes.extend(shows.into_iter().flatten().copied().filter(|p| b.shown.get(p) == Some(&(heap, tile))));
            pieces += u64::from(holes.len() > before);
        }
        holes.sort_unstable();
        holes.dedup();
        for of_window in holes.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let Ok(window) = self.window_from(of_window[0].0.into(), of_window[0].1.into()) else { continue };
            let rows: Vec<Row> = of_window.chunk_by(|a, b| a.2 + 1 == b.2).map(|r| Row { to: r[0].2, from: 0, tiles: r.len() as u32 }).collect();
            self.mapper.map(&window.resource, None, &rows);
        }
        (pieces, holes)
    }

    /// Shows in those places again what the books say of them now. (That may be other memory than before, or none.) How many pieces came back.
    pub(crate) fn gives_back(&self, holes: &[Hole]) -> u64 {
        let b = self.lock();
        let mut back = std::collections::HashSet::new();
        for place in holes {
            let Some(&(heap, tile)) = b.shown.get(place) else { continue };
            let (Ok(window), Ok(of)) = (self.window_from(place.0.into(), place.1.into()), b.heap(heap)) else { continue };
            self.mapper.map(&window.resource, Some(&of.heap), &[Row { to: place.2, from: tile, tiles: 1 }]);
            back.insert((heap, tile));
        }
        back.len() as u64
    }

    /// Where the card's addresses lie in the title's, for the journal: from one of the card's on, so many, and the title's there. In order.
    pub(crate) fn addresses(&self) -> Vec<(u64, u64, u64)> {
        let shown = self.shown.iter().filter_map(OnceLock::get).map(|s| (s.va, s.to - s.from, s.from));
        let parts = self.parts.iter().enumerate().filter_map(|(step, p)| Some((step as u64 * STEP, p.get()?)));
        let windows = parts.flat_map(|(from, p)| {
            let of = [&p.window, &p.earlier[0], &p.earlier[1]].into_iter().enumerate();
            of.filter_map(move |(earlier, w)| Some((w.get()?.va, 2 * STEP, from.wrapping_sub(earlier as u64 * GRANULE))))
        });
        let mut all: Vec<_> = shown.chain(windows).collect();
        all.sort_unstable();
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    /// Bytes whose memory is taken away for a while read as noughts, their neighbours do not, and then they are there again.
    #[test]
    fn memory_that_is_taken_away_comes_back() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let (at, len) = (45u64 << 30, 5 * GRANULE);
        space.hold(at, len).expect("held");
        let bytes: Vec<u8> = (0..len as usize).map(|i| (i * 7 + (i >> 8) * 13) as u8 | 1).collect();
        // SAFETY: our own vector.
        unsafe { space.write(at, bytes.as_ptr(), len) }.expect("written");
        let seen = |g: u64| {
            let (window, place) = space.place(at + g * GRANULE).expect("a window");
            gpu.read_buffer(window, place, GRANULE)
        };
        let of = |g: u64| &bytes[(g * GRANULE) as usize..((g + 1) * GRANULE) as usize];
        // (Three lie in it whole.)
        let (pieces, holes) = space.takes(at + GRANULE / 2, 4 * GRANULE);
        assert_eq!((pieces, holes.len()), (3, 3));
        assert!(seen(0) == of(0) && seen(4) == of(4) && (1..4).all(|g| seen(g).iter().all(|b| *b == 0)));
        assert_eq!(space.gives_back(&holes), 3);
        assert!((0..5).all(|g| seen(g) == of(g)));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
