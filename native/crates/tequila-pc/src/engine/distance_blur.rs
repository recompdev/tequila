//! The air blurs what is far away: a program adds up along every line of sight how much it spreads the light, and two more mix in a blurred picture
//! by that sum.
//!
//! Two rates say how fast the sum grows. They are the fields `0xB5C` and `0xB68` of the numbers for those programs, which the engine fills in once a
//! frame from numbers of its own. Those are made smaller while it does, and are as before when it is done. At nought nothing is mixed in; the fog's
//! colour and density, and what is out of focus, have numbers of their own and stay. (That these two rates do it: CNF's `distance_blur`, as 1magine0
//! describes it in `recompdev/tequila` #402. None of its code is used here.)
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

/// Where the engine has its numbers filled in, the one call of it.
const CALLED: usize = 0xD3_ADFB;
const CALL: [u8; 5] = [0xE8, 0xA0, 0x11, 0x72, 0x04];
const FILL: usize = 0x545_BFA0;
/// Where that reads the two rates, and the instructions that do.
const RATES: [usize; 2] = [0x849_B328, 0x849_B324];
const READ: [(usize, [u8; 8]); 2] =
    [(0x545_CE43, [0xC5, 0xFA, 0x10, 0x25, 0xDD, 0xE4, 0x03, 0x03]), (0x545_CFF8, [0xC5, 0xFB, 0x10, 0x15, 0x20, 0xE3, 0x03, 0x03])];

static BASE: AtomicUsize = AtomicUsize::new(0);
/// How much of the blur there is, the bits of it.
static PART: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

/// How much of the blur there is from the next frame on: 1 as the engine has it, 0 none.
pub fn set(part: Option<f32>) {
    PART.store(part.filter(|p| p.is_finite()).map_or(1.0, |p| p.clamp(0.0, 1.0)).to_bits(), Relaxed);
}

/// Has `fill` see that part of the two rates.
///
/// # Safety
/// The engine's rates are at `rates`.
unsafe fn with_part(rates: [*mut f32; 2], part: f32, fill: impl FnOnce()) {
    if part == 1.0 {
        return fill();
    }
    // SAFETY: by contract; the engine may write them on another thread.
    let rates = rates.map(|rate| unsafe { AtomicU32::from_ptr(rate.cast()) });
    let own = rates.each_ref().map(|rate| rate.load(Relaxed));
    let less = own.map(|own| (f32::from_bits(own) * part).to_bits());
    rates.iter().zip(less).for_each(|(rate, less)| rate.store(less, Relaxed));
    fill();
    for ((rate, less), own) in rates.iter().zip(less).zip(own) {
        // Where the engine has put another there meanwhile, that one stays.
        let _ = rate.compare_exchange(less, own, Relaxed, Relaxed);
    }
}

/// In place of the engine's call.
extern "system" fn fill() {
    let base = BASE.load(Relaxed);
    // SAFETY: the engine's function, which takes nothing, on the thread and at the point where it is called; the rates are where it reads them.
    unsafe {
        let engine: extern "system" fn() = std::mem::transmute(base + FILL);
        with_part(RATES.map(|rate| (base + rate) as *mut f32), f32::from_bits(PART.load(Relaxed)), || engine());
    }
}

/// Where the program is another here, the blur stays as it is, with a word in the log.
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    BASE.store(base, Relaxed);
    // SAFETY: by contract; the bytes are compared.
    let done = unsafe {
        match READ.iter().find(|(rva, code)| ((base + rva) as *const [u8; 8]).read_unaligned() != *code) {
            Some((rva, _)) => Err(format!("the code at +{rva:#x} is another")),
            None => larp_loader::call_site(base + CALLED, &CALL, fill as *const () as usize).map_err(|e| e.to_string()),
        }
    };
    if let Err(why) = done {
        tracing::warn!("the engine: the blur of what is far away: {why}; distance_blur does nothing");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the engine reads, and what is there afterwards; `meanwhile` is what it writes itself.
    fn seen(part: f32, meanwhile: Option<f32>) -> ([f32; 2], [f32; 2]) {
        let mut rates = [0.5f32, 8.0];
        let at = rates.as_mut_ptr();
        let at = [at, at.wrapping_add(1)];
        let mut read = [0.0; 2];
        // SAFETY: this test's own.
        unsafe {
            with_part(at, part, || {
                read = at.map(|rate| rate.read());
                if let Some(new) = meanwhile {
                    at[1].write(new);
                }
            });
            (read, at.map(|rate| rate.read()))
        }
    }

    #[test]
    fn the_engine_reads_a_part_of_the_rates_and_keeps_its_own() {
        assert_eq!(seen(1.0, None), ([0.5, 8.0], [0.5, 8.0]));
        assert_eq!(seen(0.25, None), ([0.125, 2.0], [0.5, 8.0]));
        assert_eq!(seen(0.0, None), ([0.0, 0.0], [0.5, 8.0]));
        assert_eq!(seen(0.5, Some(3.0)), ([0.25, 4.0], [0.5, 3.0]), "what the engine writes meanwhile stays");
    }

    #[test]
    fn the_part_is_between_none_and_all_and_all_unless_asked() {
        let now = || f32::from_bits(PART.load(Relaxed));
        assert_eq!(now(), 1.0);
        for (asked, part) in [(Some(0.0), 0.0), (Some(0.5), 0.5), (Some(-1.0), 0.0), (Some(7.0), 1.0), (Some(f32::NAN), 1.0), (None, 1.0)] {
            set(asked);
            assert_eq!(now(), part, "{asked:?}");
        }
    }

    #[test]
    fn the_call_and_the_reads_lead_where_they_should() {
        let to = |at: usize, code: &[u8]| (at + code.len()).wrapping_add_signed(i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap()) as isize);
        assert_eq!(to(CALLED, &CALL), FILL);
        assert_eq!(to(READ[0].0, &READ[0].1), RATES[0]);
        // This one reads two at once; the second is the rate.
        assert_eq!(to(READ[1].0, &READ[1].1) + 4, RATES[1]);
    }
}
