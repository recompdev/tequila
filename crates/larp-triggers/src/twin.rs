//! Whether a pad of Windows' is the PlayStation pad itself, as a remapper (DS4Windows, Steam Input) shows it: its sticks move as the real one's
//! do. Another pad, held by nobody or by somebody else, does not.

/// The sticks of one pad: left x, left y, right x, right y.
pub type Sticks = [f32; 4];

/// So many looks with the sticks out and alike make a twin; as many unlike unmake it.
const SURE: u8 = 40;

#[derive(Clone, Copy, Debug)]
pub struct Twins<const N: usize> {
    alike: [u8; N],
    twin: [bool; N],
}

impl<const N: usize> Default for Twins<N> {
    fn default() -> Self {
        Self { alike: [0; N], twin: [false; N] }
    }
}

impl<const N: usize> Twins<N> {
    /// What the pads of Windows' and the real one read at the same time.
    pub fn see(&mut self, pads: [Option<Sticks>; N], real: Option<Sticks>) {
        for (place, pad) in pads.into_iter().enumerate() {
            let (Some(pad), Some(real)) = (pad, real) else {
                (self.alike[place], self.twin[place]) = (0, false);
                continue;
            };
            // At rest all pads are alike.
            if !pad.iter().chain(&real).any(|x| x.abs() > 0.5) {
                continue;
            }
            let alike = &mut self.alike[place];
            *alike = if pad.iter().zip(&real).all(|(a, b)| (a - b).abs() < 0.3) { (*alike + 1).min(SURE) } else { alike.saturating_sub(1) };
            match *alike {
                0 => self.twin[place] = false,
                SURE => self.twin[place] = true,
                _ => {}
            }
        }
    }

    pub fn is(&self, place: usize) -> bool {
        self.twin.get(place).copied().unwrap_or(false)
    }

    pub fn any(&self) -> bool {
        self.twin.contains(&true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: Sticks = [0.0; 4];

    fn after(pads: impl Fn(u32) -> [Option<Sticks>; 2], real: impl Fn(u32) -> Option<Sticks>, looks: u32) -> Twins<2> {
        let mut twins = Twins::default();
        (0..looks).for_each(|n| twins.see(pads(n), real(n)));
        twins
    }

    fn round(n: u32) -> Sticks {
        let (y, x) = (n as f32 / 10.0).sin_cos();
        [x, y, 0.0, 0.0]
    }

    #[test]
    fn a_remappers_pad_is_known_by_its_sticks() {
        // One look late, with a little of its own dead zone.
        let twins = after(|n| [None, Some(round(n.saturating_sub(1)).map(|x| x * 0.97))], |n| Some(round(n)), 200);
        assert!(twins.is(1) && !twins.is(0) && twins.any());
    }

    #[test]
    fn a_pad_that_lies_there_or_is_somebody_elses_is_none() {
        assert!(!after(|_| [Some(REST), None], |n| Some(round(n)), 500).any());
        assert!(!after(|n| [Some(round(n)), None], |_| Some(REST), 500).any());
        assert!(!after(|n| [Some(round(n).map(|x| -x)), None], |n| Some(round(n)), 500).any());
        // Both at rest says nothing.
        assert!(!after(|_| [Some(REST); 2], |_| Some(REST), 500).any());
    }

    #[test]
    fn a_twin_is_forgotten_when_it_goes_or_moves_by_itself() {
        let mut twins = after(|n| [Some(round(n)), None], |n| Some(round(n)), 200);
        assert!(twins.is(0));
        (0..500).for_each(|_| twins.see([Some(REST); 2], Some(REST)));
        assert!(twins.is(0), "rest says nothing against it");
        let mut gone = twins;
        gone.see([None; 2], Some(REST));
        assert!(!gone.any());
        (0..200).for_each(|n| twins.see([Some(round(n)), None], Some(REST)));
        assert!(!twins.any());
    }
}
