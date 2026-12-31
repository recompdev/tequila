//! What the tracing programs are told of the title's slots (`pt_slot_meta`), without going through all of them for every pass.
//!
//! The table has a line of twelve bytes for each of the title's 606,782 slots. Going through them all ([`PtSlots::snapshot`]) keeps the recording
//! thread for 0.5 ms and more, and writing the 7 MiB into the card's memory for 0.7 ms and more. The Full profile did the first twice a frame
//! and the second once. Now
//! * the diffuse bounce, which asks for ten slots, has what the last look said of them for as long as nobody writes them ([`Looks::few`]),
//! * a pass right behind another one of the same frame has its look ([`Looks::all`]),
//! * and a flight's copy is told only of the slots the title ever wrote ([`Reach`]).
//!
//! (Telling it only what changed was tried: finding that out takes as long as writing it all.)
//!
//! What the programs read is the same. `LARP_PC_PT_CPU_OPT=0`: as before.
use super::scene::{PT_SLOT_KIND_TEX2D, PtSlotMeta};
use crate::render::{
    files::Shows,
    frames,
    views::{PtSlots, Views},
};
use std::time::{Duration, Instant};

/// How long a look serves the next pass. (It takes most of that itself, so its first slots are as old already when it is over.)
const YOUNG: Duration = Duration::from_millis(1);
/// Turns tried to find the one a slot is in.
const TRIES: u32 = 4096;
/// Single slots something is known of.
const ROOM: usize = 64;

/// The slots a pass asks for and the kind each has to be of (0: it does not matter), and what the table says of them.
pub(super) const ASKED: usize = 10;
pub(super) type Asked = [(u32, u8); ASKED];
pub(super) type Few = [PtSlotMeta; ASKED];

/// Where the table of the last look lies.
#[derive(Clone, Copy)]
struct Last {
    table: usize,
    len: usize,
    frame: u64,
    at: Instant,
}

impl Last {
    fn serves(&self, frame: u64, now: Instant) -> bool {
        self.frame == frame && now.saturating_duration_since(self.at) < YOUNG
    }
}

#[derive(Default)]
pub(super) struct Looks {
    slots: PtSlots,
    last: Option<Last>,
    held: Held,
    /// How often all slots were gone through, the look before served, and what was known did.
    told: [u64; 3],
}

impl Looks {
    /// All slots. `again`: the look of a pass just before serves as well.
    pub(super) fn all(&mut self, v: &Views, again: bool) -> &[PtSlotMeta] {
        if again
            && let Some(last) = self.last.filter(|l| l.serves(frames::now(), Instant::now()))
            && PtSlots::needed()
        {
            self.tell(1);
            // SAFETY: `snapshot` gave this slice out, of memory that belongs to `slots`. Nothing but another `snapshot` or the end of `slots`
            // changes that memory. The former is below, where `last` goes first, and both need `self`, which the slice borrows.
            return unsafe { std::slice::from_raw_parts(last.table as *const PtSlotMeta, last.len) };
        }
        self.last = None;
        self.tell(0);
        let table = self.slots.snapshot(v).unwrap_or_default();
        if !table.is_empty() {
            self.last = Some(Last {
                table: table.as_ptr() as usize,
                len: table.len(),
                frame: frames::now(),
                at: Instant::now(),
            });
        }
        table
    }

    /// What [`Self::all`] would say of these slots.
    pub(super) fn few(&mut self, v: &Views, asked: &Asked) -> Few {
        if !PtSlots::needed() {
            return Few::default();
        }
        let there = |slot, turn| v.there(slot, turn);
        if let Some(few) = self.held.answer(asked, there) {
            self.tell(2);
            return few;
        }
        let turns = self.held.turns(asked, there);
        let looks = self.told[0];
        let table = self.all(v, true);
        let few = asked.map(|(slot, _)| table.get(slot as usize).copied().unwrap_or_default());
        if table.is_empty() || self.told[0] == looks {
            // (The slots may have been written between that look and their turns.)
            return few;
        }
        // A texture of the files comes and goes without a new turn, one of ours does not.
        let ours = |slot| v.texture_shown(slot).is_some_and(|(_, _, tex)| tex.is_some());
        self.held.keep(asked, turns, &few, there, ours);
        few
    }

    fn tell(&mut self, which: usize) {
        self.told[which] += 1;
        if self.told.iter().sum::<u64>() == 2000 {
            let [looks, shared, known] = self.told;
            tracing::info!(
                looks,
                shared,
                known,
                "Native PT: how passes learned of the title's slots"
            );
        }
    }
}

#[derive(Clone, Copy)]
struct Known {
    slot: u32,
    kind: u8,
    turn: u32,
    says: PtSlotMeta,
}

/// What a look said of single slots. Whoever writes a slot counts its turn up, and [`PtSlots`] reads no slot again before that: until then the table
/// says the same. (A texture of the files is the exception, see [`Held::keep`].)
#[derive(Default)]
struct Held {
    known: Vec<Known>,
    next: usize,
}

impl Held {
    fn find(&self, slot: u32, kind: u8) -> Option<&Known> {
        self.known.iter().find(|k| k.slot == slot && k.kind == kind)
    }

    /// `None`: something is not known, or was written since. It takes a look.
    fn answer(&self, asked: &Asked, there: impl Fn(u32, u32) -> bool) -> Option<Few> {
        let mut few = Few::default();
        for (says, &(slot, kind)) in few.iter_mut().zip(asked) {
            if slot != 0 && kind != 0 {
                *says = self.find(slot, kind).filter(|k| there(slot, k.turn))?.says;
            }
        }
        Some(few)
    }

    /// The turns the slots are in, before a look. (They only count up, and nobody says at what they are.)
    fn turns(&self, asked: &Asked, there: impl Fn(u32, u32) -> bool) -> [Option<u32>; ASKED] {
        asked.map(|(slot, kind)| {
            if slot == 0 || kind == 0 {
                return None;
            }
            let from = self.find(slot, kind).map_or(0, |k| k.turn);
            (from..from.saturating_add(TRIES)).find(|&turn| there(slot, turn))
        })
    }

    /// After that look: what it said of the slots that are in the same turn yet. A texture has to be there and one of `ours`. For anything else a
    /// texture that comes is as wrong as none.
    fn keep(
        &mut self,
        asked: &Asked,
        turns: [Option<u32>; ASKED],
        few: &Few,
        there: impl Fn(u32, u32) -> bool,
        ours: impl Fn(u32) -> bool,
    ) {
        for ((&(slot, kind), turn), &says) in asked.iter().zip(turns).zip(few) {
            let Some(turn) = turn.filter(|&turn| there(slot, turn)) else {
                continue;
            };
            if kind == PT_SLOT_KIND_TEX2D && !(says.kind() == kind && ours(slot)) {
                continue;
            }
            let known = Known { slot, kind, turn, says };
            if let Some(old) = self.known.iter_mut().find(|k| k.slot == slot && k.kind == kind) {
                *old = known;
            } else if self.known.len() < ROOM {
                self.known.push(known);
            } else {
                self.known[self.next] = known;
                self.next = (self.next + 1) % ROOM;
            }
        }
    }
}

/// How many of the title's slots anybody ever wrote. It uses the first 341,412 of them in the city.
#[derive(Default)]
pub(super) struct Reach(usize);

impl Reach {
    /// `written`: whether anybody ever wrote the slot. One that nobody did has an empty line.
    pub(super) fn of(&mut self, slots: usize, written: impl Fn(usize) -> bool) -> usize {
        if let Some(last) = (self.0..slots).rev().find(|&slot| written(slot)) {
            self.0 = last + 1;
        }
        self.0.min(slots)
    }
}

/// What one flight's copy has behind the lines it is told every time.
#[derive(Default)]
pub(super) struct Rest {
    empty: bool,
    spare: Option<u32>,
}

impl Rest {
    /// Writes the lines of the slots within [`Reach`]. The others are empty in the copy as in the table. `spare`: one more line, behind the table's.
    ///
    /// # Safety
    /// `to` has room for `room` lines, which are no fewer than `lines` and more than `spare` says. Nobody reads or writes there meanwhile, and nobody
    /// but this function did since `self` was new. `lines` are never fewer than the last time.
    pub(super) unsafe fn write(
        &mut self,
        lines: &[PtSlotMeta],
        to: *mut PtSlotMeta,
        room: usize,
        spare: Option<(u32, PtSlotMeta)>,
    ) {
        // SAFETY: the caller's. An empty line is all zeros.
        unsafe {
            std::ptr::copy_nonoverlapping(lines.as_ptr(), to, lines.len());
            if !std::mem::replace(&mut self.empty, true) {
                std::ptr::write_bytes(to.add(lines.len()), 0, room - lines.len());
            }
            if let Some(old) = self.spare.take() {
                to.add(old as usize).write(PtSlotMeta::invalid());
            }
            if let Some((slot, line)) = spare {
                to.add(slot as usize).write(line);
                self.spare = Some(slot);
            }
        }
    }
}

#[cfg(test)]
mod tests;
