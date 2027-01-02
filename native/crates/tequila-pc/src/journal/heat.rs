//! How the card stands: its power, clocks and what holds them down, by NVIDIA's library. (The driver of another maker says nothing here.) Asked on the
//! journal's own thread and at most once a second, for a question goes into the driver; the file says how long it took.
use std::ffi::c_void;
use std::time::{Duration, Instant};

use tequila_journal::kinds::CardState;
use tequila_journal::{UNKNOWN, put, wants};

const EVERY: Duration = Duration::from_millis(950);

/// For the file: what may hold the clocks down, by the bits of `nvmlClocksEventReason…`.
pub(super) const SLOWED: [&str; 9] = [
    "it has nothing to do",
    "somebody has set its clocks",
    "the power it may take",
    "the board's protection (power or heat)",
    "clocks in step with another card",
    "its heat",
    "its heat, by the board",
    "its power supply, by the board",
    "the clock for screens",
];

type Card = *mut c_void;
type Number = unsafe extern "C" fn(Card, *mut u32) -> i32;
type OfClock = unsafe extern "C" fn(Card, u32, *mut u32) -> i32;
type Reasons = unsafe extern "C" fn(Card, *mut u64) -> i32;

struct Library {
    card: usize,
    power: Option<Number>,
    limit: Option<Number>,
    fan: Option<Number>,
    clock: Option<OfClock>,
    most_clock: Option<OfClock>,
    slowed: Option<Reasons>,
}

#[derive(Default)]
pub(super) struct Before {
    /// (None: nobody has looked for it yet.)
    library: Option<Option<Library>>,
    asked: Option<Instant>,
}

impl Library {
    fn find() -> Option<Library> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let card = crate::panels::overlay::temps::card()?;
        // SAFETY: the library is there for good since the line above. Its functions as its header (`nvml.h`) has them; one it does not have stays out.
        unsafe {
            let library = GetModuleHandleW(windows_sys::core::w!("nvml.dll"));
            let get = |name: &std::ffi::CStr| GetProcAddress(library, name.as_ptr().cast());
            Some(Library {
                card,
                power: get(c"nvmlDeviceGetPowerUsage").map(|f| std::mem::transmute::<_, Number>(f)),
                limit: get(c"nvmlDeviceGetEnforcedPowerLimit").map(|f| std::mem::transmute::<_, Number>(f)),
                fan: get(c"nvmlDeviceGetFanSpeed").map(|f| std::mem::transmute::<_, Number>(f)),
                clock: get(c"nvmlDeviceGetClockInfo").map(|f| std::mem::transmute::<_, OfClock>(f)),
                most_clock: get(c"nvmlDeviceGetMaxClockInfo").map(|f| std::mem::transmute::<_, OfClock>(f)),
                slowed: get(c"nvmlDeviceGetCurrentClocksThrottleReasons").map(|f| std::mem::transmute::<_, Reasons>(f)),
            })
        }
    }

    fn number(&self, ask: Option<Number>) -> f64 {
        let mut said = 0;
        // SAFETY: a question about a card of the library's, with room for the answer.
        ask.filter(|ask| unsafe { ask(self.card as Card, &mut said) } == 0).map_or(f64::NAN, |_| f64::from(said))
    }

    fn clock(&self, ask: Option<OfClock>, which: u32) -> f64 {
        let mut said = 0;
        // SAFETY: as above.
        ask.filter(|ask| unsafe { ask(self.card as Card, which, &mut said) } == 0).map_or(f64::NAN, |_| f64::from(said))
    }

    fn told(&self) -> CardState {
        /// `NVML_CLOCK_GRAPHICS`, `NVML_CLOCK_MEM`.
        const DRAWS: u32 = 0;
        const MEMORY: u32 = 2;
        let (began, mut slowed) = (Instant::now(), 0);
        // SAFETY: as above.
        let known = self.slowed.is_some_and(|ask| unsafe { ask(self.card as Card, &mut slowed) } == 0);
        CardState {
            // (It counts in thousandths.)
            power: self.number(self.power) / 1000.0,
            limit: self.number(self.limit) / 1000.0,
            clock: self.clock(self.clock, DRAWS),
            most_clock: self.clock(self.most_clock, DRAWS),
            memory_clock: self.clock(self.clock, MEMORY),
            slowed: if known { slowed } else { UNKNOWN },
            fan: self.number(self.fan),
            asked: began.elapsed().as_nanos() as u64,
        }
    }
}

pub(super) fn sample(before: &mut Before) {
    if !wants::<CardState>() || before.asked.is_some_and(|at| at.elapsed() < EVERY) {
        return;
    }
    before.asked = Some(Instant::now());
    let library = before.library.get_or_insert_with(|| {
        let found = Library::find();
        if found.is_none() {
            super::not_available("the card's power and clocks: only NVIDIA's library is asked, and it does not know this card");
        }
        found
    });
    if let Some(library) = library {
        put(&library.told());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_library_does_not_have_is_unknown() {
        let nothing = Library { card: 0, power: None, limit: None, fan: None, clock: None, most_clock: None, slowed: None }.told();
        assert!(nothing.power.is_nan() && nothing.clock.is_nan() && nothing.slowed == UNKNOWN);
    }

    #[test]
    fn a_card_that_answers_says_something_a_card_can_be() {
        unsafe extern "C" fn power(_: Card, to: *mut u32) -> i32 {
            // SAFETY: the room `number` has for it.
            unsafe { *to = 151_250 };
            0
        }
        unsafe extern "C" fn refuses(_: Card, _: *mut u32) -> i32 {
            3
        }
        let said = Library { card: 0, power: Some(power), limit: Some(refuses), fan: None, clock: None, most_clock: None, slowed: None }.told();
        assert!(said.power == 151.25 && said.limit.is_nan());
    }
}
