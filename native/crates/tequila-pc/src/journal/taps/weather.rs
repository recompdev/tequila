//! The weather and the time of day, for the journal.
use super::*;

/// For the journal, which only looks: the game's clock (hour, minute), the type on screen, the one it turns to (-1: none), and how far (0 to 1).
pub(crate) fn seen() -> Option<([i32; 2], [i32; 2], f32)> {
    let t = AT.get()?;
    // SAFETY: plain numbers among the title's globals, which are there as long as the program is.
    let (clock, shown) = unsafe { (get::<DateTime>(t.g(t.w.globals.clock)), Shown::read(t)) };
    Some(([clock.hour, clock.minute], [shown.prev, shown.next], shown.interp))
}

/// What the log calls a type.
pub(crate) fn said(type_idx: i32) -> Option<String> {
    // SAFETY: as above; the table's records are read by way of Windows.
    AT.get().map(|t| unsafe { type_name(t, type_idx) })
}
