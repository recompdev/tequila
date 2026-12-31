//! The walk in the engine's place: a block of records is looked at, by this thread or by the helper, and then committed here, in the list's order.

use std::cell::Cell;

use super::commit::Walk;
use super::hand::Hand;
use super::head::head;
use super::mem::Process;
use super::walk::{Looks, end, look, look_block, records};
use super::{Asked, Places, helpers};

/// Records of a block: looked at together, then committed.
pub(super) const BLOCK: u32 = 64;

thread_local! {
    /// This thread's looks, whose memory is kept between walks.
    static LOOKS: Cell<Looks> = const { Cell::new(Looks::EMPTY) };
}

/// The walk of the scene at `scene`, on the thread (of `kind`) and at the place of the engine's.
pub(super) fn run(places: &'static Places, scene: usize, kind: u32) {
    // SAFETY: the walk reads and writes what the engine's walk does, on the thread that was about to run it.
    let (m, mut hand) = unsafe { (Process::new(), Hand::new(places)) };
    let s = scene as u64;
    // (The engine's functions are called while these are held, so they are taken and not borrowed.)
    let mut own = LOOKS.try_with(Cell::take).unwrap_or_default();
    let (world, asked) = (places.world(&m), Asked(places));
    let seen = head(&m, &asked, &world, s);
    let again = |hand: &Hand<'_>, record: u64, fresh: &mut Looks| look(hand, &asked, &world, &seen, s, record, fresh);
    // The walk ends at a record without an entity. It is found first, for nothing behind it is the walk's to read.
    let last = end(&m, s, records(&m, s));
    let mut helper = helpers::open(places, s, world, seen, last, kind);
    let mut walk = Walk::begin(&mut hand, &world, s);
    for (k, from) in (0..last).step_by(BLOCK as usize).enumerate() {
        let looked = |k: usize, rows: &mut Looks| {
            rows.clear();
            rows.afar = false;
            let from = k as u32 * BLOCK;
            look_block(&m, &asked, &world, &seen, s, from, last.min(from + BLOCK), rows);
        };
        let rows: &Looks = match &mut helper {
            Some(helper) => helper.fetch(k, &mut own, looked),
            None => {
                own.clear();
                look_block(&m, &asked, &world, &seen, s, from, last.min(from + BLOCK), &mut own);
                &own
            }
        };
        walk.block(&mut hand, &asked, &world, s, rows, again);
    }
    if let Some(helper) = helper {
        helper.close(walk.late);
    }
    Walk::end(&mut hand, &world, s);
    let _ = LOOKS.try_with(|kept| kept.set(own));
}
