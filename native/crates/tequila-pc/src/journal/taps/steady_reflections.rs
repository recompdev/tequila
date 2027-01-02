//! What the phases leave out, for the journal.
use super::*;

impl Lists {
    /// For the journal, which only listens: the kind of each object, who it is if it is a car or a person (else 0), and whether the phase does without it.
    ///
    /// # Safety
    /// As for [`Self::of`].
    pub(super) unsafe fn each(&self, tell: &mut dyn FnMut(u32, usize, bool)) {
        for i in 0..self.entries {
            // SAFETY: by contract, and each `i` is one of the entries. Numbers count only within the task, whatever stands there.
            unsafe {
                let kind = self.kinds.add(i).read() & KIND_MASK;
                // (Left out by every phase: behind the batch's last.)
                if self.left_out.add(i).read() == u64::MAX || !kind.is_power_of_two() {
                    continue;
                }
                let kind = kind.trailing_zeros() - KIND_BIT;
                let known = |of: u32| Some(of as usize).filter(|of| *of < self.objects);
                let number = || known(self.numbers.add(known(self.places.add(i).read())?).read());
                let object = MOVING.contains(&(kind as usize)).then(number).flatten().map_or(0, |number| ((self.first + number * self.apart) as *const usize).read());
                if crate::journal::tells_all()
                    && let Some(place) = known(self.places.add(i).read())
                    && let Some(number) = known(self.numbers.add(place).read())
                {
                    let object = ((self.first + number * self.apart) as *const usize).read();
                    crate::journal::near_rays(object, kind, self.is_out(i), self.radii.add(i).read(), self.distances.add(place).read());
                }
                tell(kind, object, self.is_out(i));
            }
        }
    }
}
