//! What the engine's functions for the streets said last, for the journal. It puts itself between them and what multiplies their numbers, and only if it is
//! asked to ([`listens`]): without a journal nothing of this runs.
use std::sync::atomic::Ordering::Acquire;

use super::*;

static ENGINES: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];
static SAID: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];

/// The engine's function (what it is given goes through untouched), and its number is kept on the way back.
macro_rules! hears {
    ($($ours:ident, $n:literal;)*) => {$(
        #[unsafe(naked)]
        extern "C" fn $ours() {
            core::arch::naked_asm!(
                "sub rsp, 0x28",
                "call qword ptr [rip + {engines} + {at}]",
                "vmovss dword ptr [rip + {said} + {to}], xmm0",
                "add rsp, 0x28",
                "ret",
                engines = sym ENGINES,
                at = const $n * 8,
                said = sym SAID,
                to = const $n * 4,
            )
        }
    )*};
}
hears! {
    people_at_once_said, 0;
    people_said, 1;
    people_busy_said, 2;
    cars_said, 3;
    cars_parked_said, 4;
}

/// Goes between, wherever [`install`] has put something. After it, and before anything of the title runs.
pub(crate) fn listens() {
    let all = [&PEOPLE_AT_ONCE, &PEOPLE_THERE, &PEOPLE_BUSY, &CARS_THERE, &CARS_PARKED];
    let ours: [extern "C" fn(); 5] = [people_at_once_said, people_said, people_busy_said, cars_said, cars_parked_said];
    for ((slot, ours), engines) in all.into_iter().zip(ours).zip(&ENGINES) {
        let (ours, theirs) = (ours as *const () as usize, slot.load(Acquire));
        if theirs != 0 && theirs != ours {
            engines.store(theirs, Release);
            slot.store(ours, Release);
        }
    }
}

/// What each said last, with the player's share: the most people at once, people, people with something to do, cars, parked cars.
pub(crate) fn last() -> [f32; 5] {
    let shares = [&ROOM, &PEOPLE, &PEOPLE, &CARS, &CARS];
    std::array::from_fn(|n| f32::from_bits(SAID[n].load(Acquire)) * f32::from_bits(shares[n].load(Acquire)))
}
