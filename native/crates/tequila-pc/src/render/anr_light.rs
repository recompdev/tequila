//! How bright the picture is that ANR's Ray Reconstruction gets, and what it is told of that.
//!
//! Its model wants light of an ordinary size. Where the engine's numbers are large it makes lamps, and what mirrors them, darker and less sharp; told
//! what the picture was multiplied with, it is as good as with small ones. (Measured outside the game, version 0.2.0: 20 times as bright, a lamp in a
//! dull mirror at night lost 19 % of its light, and 9 % once it was told.) The engine says 1, and DLSS does not mind.
//!
//! So the card takes the mean of each picture ([`Meter`]), the processor reads it some frames later, and the number told goes in steps of four
//! ([`Step`]): the library does not bring the pictures before to a new number, so that each step begins anew, and one that went along with the light
//! would flicker. `LARP_ANR_PRE_EXPOSURE=<number>` tells that number always; 1 is what the engine says.
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::held;
use super::passes::{Batch, Is, Pass, Seen, texture, turn};
use super::sheet;

/// The mean the model is given at best, how far from it (times or parts) it may go, and for how many pictures.
const BEST: f32 = 0.15;
const REACH: f32 = 4.0;
const STAYS: u32 = 20;
/// The least and the most powers of four.
const POWERS: [f32; 2] = [-3.0, 6.0];

/// What the picture counts as multiplied with, beside what the engine says.
struct Step {
    now: f32,
    /// Something was measured once.
    known: bool,
    away: u32,
}

impl Step {
    const fn new() -> Step {
        Step { now: 1.0, known: false, away: 0 }
    }

    /// A mean that was measured. Whether the number changes.
    fn sees(&mut self, mean: f32) -> bool {
        if !mean.is_finite() || mean <= 0.0 {
            return false;
        }
        let off = mean / self.now / BEST;
        if (1.0 / REACH..=REACH).contains(&off) {
            (self.known, self.away) = (true, 0);
            return false;
        }
        self.away += 1;
        if self.known && self.away < STAYS {
            return false;
        }
        let next = 4f32.powf((mean / BEST).log(4.0).round().clamp(POWERS[0], POWERS[1]));
        (self.known, self.away) = (true, 0);
        std::mem::replace(&mut self.now, next) != next
    }
}

/// Places for the answers: one is read when the card wrote it so many frames less one ago.
const KEPT: u64 = 8;
const EACH: u64 = D3D12_TEXTURE_DATA_PITCH_ALIGNMENT as u64;

struct Meter {
    pass: Pass,
    mean: ID3D12Resource,
    answers: ID3D12Resource,
    /// The answers for the processor: mapped as long as they live.
    seen: usize,
    runs: u64,
}

impl Meter {
    fn new(device: &ID3D12Device) -> Result<Meter, String> {
        let pass = Pass::new(device, include_bytes!("../../shaders/light.dxil"), 2, 1, 1)?;
        let mean = texture(device, [1, 1], DXGI_FORMAT_R32_FLOAT)?;
        let answers = sheet::buffer(device, KEPT * EACH, D3D12_HEAP_TYPE_READBACK)?;
        let mut seen = std::ptr::null_mut();
        // SAFETY: a buffer for the processor to read, with a place for the answer.
        unsafe { answers.Map(0, None, Some(&mut seen)) }.map_err(|e| format!("its answers: {e}"))?;
        Ok(Meter { pass, mean, answers, seen: seen as usize, runs: 0 })
    }

    /// Records the measuring of `picture`, which the card can read now. The mean of some pictures ago, once there is one.
    fn run(&mut self, device: &ID3D12Device, batch: &Batch, picture: Seen, size: [u32; 2]) -> Option<f32> {
        let list = batch.list;
        turn(list, &self.mean, Is::Home, Is::Written);
        self.pass.run_with(device, batch, &size, &[Some(picture)], &[(&self.mean, DXGI_FORMAT_R32_FLOAT)], &[], [1, 1]);
        turn(list, &self.mean, Is::Written, Is::Home);
        let place = |n: u64| n % KEPT * EACH;
        let into = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::ManuallyDrop::new(Some(self.answers.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    // (Each answer is a row of one picture, as a copy may begin only at every 512 bytes.)
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R32_FLOAT, Width: 1, Height: KEPT as u32, Depth: 1, RowPitch: EACH as u32 },
                },
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::ManuallyDrop::new(Some(self.mean.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: an open list of ours; both stay for the run of the program ([`METER`]), and the row is inside the buffer.
        unsafe { list.CopyTextureRegion(&into, 0, (self.runs % KEPT) as u32, 0, &from, None) };
        drop(std::mem::ManuallyDrop::into_inner(into.pResource));
        drop(std::mem::ManuallyDrop::into_inner(from.pResource));
        self.runs += 1;
        // SAFETY: mapped, and inside. The card is through with that frame; were it not, an older number would stand there.
        (self.runs >= KEPT).then(|| unsafe { ((self.seen + place(self.runs) as usize) as *const f32).read_volatile() })
    }
}

/// The meter and the step go on from one of the engine's contexts to the next.
static METER: Mutex<(Option<Meter>, Step)> = Mutex::new((None, Step::new()));

/// What `LARP_ANR_PRE_EXPOSURE` says, if that is a number above 0.
fn number(said: Option<&str>) -> Option<f32> {
    said?.trim().parse().ok().filter(|v: &f32| v.is_finite() && *v > 0.0)
}

fn asked() -> Option<f32> {
    static ASKED: OnceLock<Option<f32>> = OnceLock::new();
    *ASKED.get_or_init(|| number(std::env::var("LARP_ANR_PRE_EXPOSURE").ok().as_deref()))
}

/// Measures the picture, which the card can read now, and says what it counts as multiplied with, beside what the engine says; and whether that is new.
pub(super) fn measure(device: &ID3D12Device, batch: &Batch, picture: Seen, size: [u32; 2], engines: f32) -> (f32, bool) {
    if let Some(asked) = asked() {
        return (asked / engines, false);
    }
    static BROKEN: OnceLock<()> = OnceLock::new();
    let mut held = held(&METER);
    let (meter, step) = &mut *held;
    if meter.is_none() && BROKEN.get().is_none() {
        match Meter::new(device) {
            Ok(made) => *meter = Some(made),
            Err(why) => {
                tracing::warn!("ANR: how bright the picture is cannot be measured: {why}");
                let _ = BROKEN.set(());
            }
        }
    }
    let Some(mean) = meter.as_mut().and_then(|m| m.run(device, batch, picture, size)) else { return (step.now, false) };
    let (first, before) = (!step.known, step.now);
    let new = step.sees(mean / engines);
    if new || first && step.known {
        tracing::info!("ANR: the picture's light is {mean:.4} on the whole (the engine says it is multiplied with {engines}); Ray Reconstruction is told {} instead of {}", step.now * engines, before * engines);
    }
    (step.now, new)
}

#[cfg(test)]
mod tests {
    use super::super::fsrfg::tests::fill;
    use super::super::passes::turn_pair;
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn the_number_told_goes_in_steps_and_stays_where_it_fits() {
        let mut step = Step::new();
        assert!(![0.0, -1.0, f32::NAN, f32::INFINITY].into_iter().any(|mean| step.sees(mean)));
        assert!(!step.known);
        // The first that is known counts at once: 20 times the best is told as 16.
        assert!(step.sees(3.0));
        assert_eq!(step.now, 16.0);
        // A little more or less light changes nothing, nor does a flash.
        assert!(!(0..100).any(|i| step.sees(if i % 2 == 0 { 1.0 } else { 8.0 })));
        assert!(!(1..STAYS).any(|_| step.sees(400.0)) && !step.sees(3.0));
        // What stays does; and then it fits, so that it does not go to and fro.
        let steps = (0..100).filter(|_| step.sees(0.15)).count();
        assert_eq!((steps, step.now), (1, 1.0));
        // It has an end on both sides.
        (0..100).for_each(|_| _ = step.sees(1e9));
        assert_eq!(step.now, 4096.0);
        (0..100).for_each(|_| _ = step.sees(1e-9));
        assert_eq!(step.now, 1.0 / 64.0);
    }

    #[test]
    fn only_a_number_above_nought_is_taken() {
        assert_eq!([Some("16"), Some(" 0.5 "), Some("0"), Some("-2"), Some("inf"), Some("much"), None].map(number), [Some(16.0), Some(0.5), None, None, None, None, None]);
    }

    #[test]
    fn the_card_measures_the_mean_and_it_comes_some_pictures_later() {
        let Some(gpu) = Gpu::get() else { return };
        let format = DXGI_FORMAT_R11G11B10_FLOAT;
        let size = [1280, 720];
        let picture = texture(&gpu.device, size, format).unwrap();
        let mut meter = Meter::new(&gpu.device).unwrap();
        // (The left half 6, the right 2.)
        fill(&gpu, &picture, format, |x, _| if x < 640 { (17 << 6 | 32) * 0x801 | (17 << 5 | 16) << 22 } else { (16 << 6) * 0x801 | (16 << 5) << 22 });
        let mut said = Vec::new();
        for _ in 0..KEPT + 2 {
            gpu.run(|list| {
                turn_pair(list, [Some(&picture), None], Is::Home, Is::Read);
                said.push(meter.run(&gpu.device, &Batch::new(list), (&picture, format), size));
                turn_pair(list, [Some(&picture), None], Is::Read, Is::Home);
            });
        }
        assert!(said[..KEPT as usize - 1].iter().all(Option::is_none), "{said:?}");
        assert!(said[KEPT as usize - 1..].iter().all(|m| m.is_some_and(|m| (m - 4.0).abs() < 0.01)), "{said:?}");
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }
}
