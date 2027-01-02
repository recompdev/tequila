//! The pool holds less than what is in it for a while, on request ([`crate::render::flush`]).
use super::*;

/// The pool never gets smaller than this on request.
const LEAST: u64 = 1 << 30;
/// The pool is on its way to so many bytes, less than are in use. Nought: it is as large as [`super::pool_size`] has it.
static SMALLER: AtomicU64 = AtomicU64::new(0);
/// By so much in a frame, for the engine lets go of things from frame to frame.
const SMALLER_STEP: u64 = 128 << 20;

/// The pool is to hold so many hundredths of what is in use now, and each kind of thing gets that part of its budget; none: all is again as it was. The
/// engine lets go of what matters least when it asks for something and the pool is full, and only then: a lower budget for a kind alone changed nothing
/// (31 Dec 2026).
pub(in crate::system) fn part(hundredths: Option<u64>) {
    static HAD: Mutex<Option<([u64; 10], u64)>> = Mutex::new(None);
    if POOL.get().is_none() {
        return;
    }
    // SAFETY: figures of the engine's, which it reads word by word too.
    let share = |i: usize| unsafe { AtomicU64::from_ptr((crate::system::base() + place::SHARES + 8 * i) as *mut u64) };
    let mut had = HAD.lock().unwrap_or_else(|e| e.into_inner());
    match hundredths {
        Some(hundredths) => {
            let Some([used, budget, _]) = pressure_sample() else { return };
            let (all, _) = *had.get_or_insert_with(|| (std::array::from_fn(|i| share(i).load(Relaxed)), budget));
            SMALLER.store((used / 100 * hundredths.min(100)).max(LEAST), Relaxed);
            all.iter().enumerate().for_each(|(i, &all)| share(i).store(part_of(all, hundredths.min(100), 100), Relaxed));
        }
        None => {
            SMALLER.store(0, Relaxed);
            if let Some((all, budget)) = had.take() {
                // SAFETY: as above.
                unsafe { AtomicU64::from_ptr((crate::system::base() + place::BUDGET) as *mut u64) }.store(budget, Relaxed);
                all.iter().enumerate().for_each(|(i, &all)| share(i).store(all, Relaxed));
            }
        }
    }
}

/// How large the pool is to be in the next frame, while it is on its way. None: nobody asked.
pub(super) fn frame(now: u64, used: u64) -> Option<u64> {
    match SMALLER.load(Relaxed) {
        0 => None,
        least => Some(step(now, used, least)),
    }
}

/// (From what is in use on, not from the budget: between the two there is nothing to let go of.)
fn step(now: u64, used: u64, least: u64) -> u64 {
    now.min(used).saturating_sub(SMALLER_STEP).max(least)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_down_from_what_is_in_use_and_stops_at_the_least() {
        const M: u64 = 1 << 20;
        assert_eq!(step(4096 * M, 3000 * M, 1500 * M), 2872 * M);
        assert_eq!(step(1600 * M, 3000 * M, 1500 * M), 1500 * M);
        assert_eq!(frame(4096 * M, 3000 * M), None);
    }
}
