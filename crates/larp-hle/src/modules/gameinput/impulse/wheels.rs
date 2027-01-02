//! The slip of the player's wheels, as the title's own tyres have it, for the
//! vehicle feedback on the triggers (`super`): which driven wheels spin, which
//! wheels slip or lock under the brakes, and how far the driven ones slide
//! sideways. Read only, on the script thread after its update, and every wheel
//! through `ReadProcessMemory`, so that one that went away only fails the
//! read; the feedback then goes by the body's speed as before.
//!
//! Ported through Darner: the layout, its bounds, the rules for a
//! slip and the evidence asked before one counts are ImpulseTriggersVI 0.2.0's
//! by okone1995 (GPL-3.0-or-later), there adapted from DriveLab (MIT).

/// The vehicles' component table (build 1.0.2.1) and the wheels' component in it.
const COMP_WIDTH: usize = 0x0abb_dfe4;
const COMP_MAP: usize = 0x0abb_dff0;
const COMP_POOLS: usize = 0x0abb_e000;
const COMP_WHEELS: usize = 50;
const WHEELS_SIZE: u64 = 0x400;
const WHEELS_VTABLE: u64 = 0x654_5ed0;
/// Most wheels a vehicle has.
const MOST: usize = 16;

/// One wheel at one reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wheel {
    address: u64,
    driven: bool,
    touches: bool,
    /// The tyre's speed at its tread and the road's under it (m/s, forward).
    rolling: f32,
    road: f32,
    /// Slip along the way it goes: above 0 it spins, below it brakes (-1: locked).
    slip: f32,
    /// The title's sideways slip.
    side: f32,
    /// The title's slip is what the two speeds give: not a stale or odd reading.
    consistent: bool,
    /// The title's number of the ground under it.
    ground: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Event {
    #[default]
    None,
    Spin,
    Brake,
    Lock,
}

/// What the wheels tell the feedback.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Slip {
    /// How hard the driven wheels spin, 0 to 1 (0: none does).
    pub drive: f32,
    /// The hardest braking slip, 0 to 1.
    pub brake: f32,
    /// How far the driven wheels slide sideways.
    pub side: f32,
    /// The first wheel on the ground on the left and on the right: the title's number of that ground, and the speed over it (m/s).
    pub rolls: [Option<(u32, f32)>; 2],
}

/// The wheels come front left, front right, rear left, rear right; on two or three wheels both sides have the front one.
fn rolls(wheels: &[Wheel]) -> [Option<(u32, f32)>; 2] {
    let apart = if wheels.len() > 3 { 2 } else { 1 };
    std::array::from_fn(|side| wheels.iter().skip(side % apart).step_by(apart).find(|w| w.touches).map(|w| (w.ground, w.road)))
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    f32_at(b, at).to_bits()
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// A wheel from its parts: the start of it, its slip block (+0xb60), its flags
/// (+0x1160's +0x38), radius (+0x1290) and contact points (+0xa0); none when a
/// value is out of bounds.
fn decode(address: u64, omega: f32, slip: &[u8; 0x40], flags: u32, radius: f32, contacts: u32) -> Option<Wheel> {
    let (side, along) = (f32_at(slip, 0), f32_at(slip, 4));
    let (across, road) = (f32_at(slip, 0x30), f32_at(slip, 0x34));
    if ![omega, radius, side, along, across, road].iter().all(|v| v.is_finite())
        || !(0.1..=3.0).contains(&radius)
        || omega.abs() > 1000.0
        || along.abs() > 10.001
        || across.abs().max(road.abs()) > 300.0
        || contacts > 16
    {
        return None;
    }
    let rolling = omega * radius;
    let expected = ((rolling - road) / road.abs().max(0.3)).clamp(-10.0, 10.0);
    let way = 1.0f32.copysign(if road.abs() > 0.3 { road } else { rolling });
    Some(Wheel {
        address,
        driven: flags & 0x10 != 0,
        touches: contacts != 0,
        rolling,
        road,
        slip: along * way,
        side,
        consistent: (along - expected).abs() <= 0.08 + 0.15 * along.abs(),
        ground: 0,
    })
}

/// What a wheel does at this reading; `before` is what it was found to do, which
/// takes less to go on than to start.
fn classify(w: &Wheel, throttle: f32, brake: f32, before: Event) -> Event {
    if !w.touches || !w.consistent {
        return Event::None;
    }
    let (road, rolling) = (w.road.abs(), w.rolling.abs());
    // In reverse the gas brakes and the brake drives.
    let braking = if w.road < -1.0 { throttle } else { brake };
    if braking > 0.1 && road >= 3.0 {
        if w.slip <= -0.85 && rolling <= (road * 0.1).max(0.4) {
            return Event::Lock;
        }
        let from = if matches!(before, Event::Brake | Event::Lock) { -0.1 } else { -0.18 };
        if w.slip <= from && road - rolling.min(road) >= 1.0 {
            return Event::Brake;
        }
    }
    let from = if before == Event::Spin { 0.1 } else { 0.18 };
    if w.driven && w.slip >= from && rolling - road >= 1.0 && (road >= 1.0 || rolling >= 3.0) {
        return Event::Spin;
    }
    Event::None
}

/// What one wheel was seen to do lately.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    address: u64,
    last_ms: u64,
    /// Spinning, or slipping under the brakes (locked or not): since when and how often.
    kind: Event,
    since_ms: u64,
    times: u32,
    found: Event,
}

/// Counts a slip only once it lasts: a kerb or one odd reading is none.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Detector {
    vehicle: u32,
    seen: [Seen; MOST],
}

impl Detector {
    pub(super) const NEW: Self =
        Self { vehicle: 0, seen: [Seen { address: 0, last_ms: 0, kind: Event::None, since_ms: 0, times: 0, found: Event::None }; MOST] };

    fn update(&mut self, vehicle: u32, wheels: &[Wheel], throttle: f32, brake: f32, now_ms: u64) -> Slip {
        if vehicle != self.vehicle {
            *self = Self { vehicle, ..Self::default() };
        }
        let mut out = Slip::default();
        let (mut spins, mut drive, mut side, mut driven) = (false, 0.0, 0.0, 0u32);
        for (w, seen) in wheels.iter().zip(&mut self.seen) {
            if seen.address != w.address || now_ms.saturating_sub(seen.last_ms) > 300 {
                *seen = Seen { address: w.address, since_ms: now_ms, ..Seen::default() };
            }
            seen.last_ms = now_ms;
            let does = classify(w, throttle, brake, seen.found);
            let kind = if does == Event::Lock { Event::Brake } else { does };
            if kind != seen.kind {
                (seen.kind, seen.since_ms, seen.times) = (kind, now_ms, 0);
            }
            seen.times += 1;
            let lasted = now_ms - seen.since_ms;
            // Hard wheelspin is told sooner.
            let sure = seen.times >= 2 && (lasted >= 80 || (kind == Event::Spin && w.slip >= 0.65 && lasted >= 25));
            seen.found = if sure { does } else { Event::None };
            if !w.touches || !w.consistent {
                continue;
            }
            spins |= seen.found == Event::Spin;
            if matches!(seen.found, Event::Brake | Event::Lock) {
                out.brake = out.brake.max((-w.slip).clamp(0.0, 1.0));
            }
            if w.driven {
                driven += 1;
                drive += w.slip.clamp(0.0, 1.0);
                side += w.side.abs();
            }
        }
        if driven > 0 {
            out.drive = if spins { drive / driven as f32 } else { 0.0 };
            out.side = side / driven as f32;
        }
        out.rolls = rolls(wheels);
        out
    }

    /// The slip of the wheels of the vehicle the player is in; none when it has
    /// no wheels or they do not read as expected.
    ///
    /// # Safety
    /// `base` is the 1.0.2.1 image; on the script thread, after its update.
    pub(super) unsafe fn read(&mut self, base: usize, throttle: f32, brake: f32, now_ms: u64) -> Option<Slip> {
        // SAFETY: the caller's promise.
        let (entity, handle) = unsafe { crate::vehicle::players_vehicle(base) }?;
        let mut wheels = [Wheel::default(); MOST];
        // SAFETY: the caller's promise.
        let count = unsafe { wheels_of(base, entity, handle, &mut wheels) }?;
        Some(self.update(handle, &wheels[..count], throttle, brake, now_ms))
    }
}

/// Reads `N` bytes of our own process; none for an address that is not there.
fn bytes<const N: usize>(at: u64) -> Option<[u8; N]> {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    let mut out = [0u8; N];
    let mut got = 0;
    // SAFETY: reads into `out`; a bad address only fails.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, out.as_mut_ptr().cast(), N, &mut got) };
    (ok != 0 && got == N).then_some(out)
}

/// The wheels of the vehicle `entity`; how many.
///
/// # Safety
/// `base` is the 1.0.2.1 image.
unsafe fn wheels_of(base: usize, entity: u64, handle: u32, out: &mut [Wheel; MOST]) -> Option<usize> {
    // SAFETY: `.data` globals of the image, checked there.
    let (comp, size) =
        unsafe { crate::vehicle::vehicle_component(base, handle, [COMP_WIDTH, COMP_MAP, COMP_POOLS], COMP_WHEELS) }?;
    if size != WHEELS_SIZE {
        return None;
    }
    let head = bytes::<0xa0>(comp)?;
    let count = u32_at(&head, 0x94) as usize;
    if u64_at(&head, 0) != base as u64 + WHEELS_VTABLE || u64_at(&head, 8) & !15 != entity || !(1..=MOST).contains(&count) {
        return None;
    }
    let list = u64_at(&head, 0x98);
    for (i, wheel) in out[..count].iter_mut().enumerate() {
        let address = u64::from_le_bytes(bytes(list + 8 * i as u64)?);
        // The wheel's owner and its link to itself (+0x28): a wheel, and this vehicle's.
        let meta = bytes::<0x40>(address.checked_add(0x1160)?)?;
        if u64_at(&meta, 0) & !15 != entity || u64_at(&meta, 0x28) != address {
            return None;
        }
        *wheel = decode(
            address,
            f32::from_le_bytes(bytes(address + 0x14)?),
            &bytes(address + 0xb60)?,
            u32_at(&meta, 0x38),
            f32::from_le_bytes(bytes(address + 0x1290)?),
            u32::from_le_bytes(bytes(address + 0xa0)?),
        )?;
        wheel.ground = u32::from_le_bytes(bytes(address + 0x128)?);
    }
    Some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wheel of 0.35 m whose tread goes at `rolling` over a road at `road`.
    fn wheel(address: u64, driven: bool, rolling: f32, road: f32, side: f32) -> Wheel {
        let mut slip = [0u8; 0x40];
        let along = ((rolling - road) / road.abs().max(0.3)).clamp(-10.0, 10.0);
        for (at, v) in [(0, side), (4, along), (0x34, road)] {
            slip[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        decode(address, rolling / 0.35, &slip, if driven { 0x10 } else { 0 }, 0.35, 1).unwrap()
    }

    /// `n` readings, 16 ms apart, of four wheels: two driven ones and two others.
    fn drive(n: u64, driven: (f32, f32), other: (f32, f32), throttle: f32, brake: f32) -> Vec<Slip> {
        let mut d = Detector::default();
        let wheels = [
            wheel(1, false, other.0, other.1, 0.0),
            wheel(2, false, other.0, other.1, 0.0),
            wheel(3, true, driven.0, driven.1, 0.1),
            wheel(4, true, driven.0, driven.1, 0.1),
        ];
        (0..n).map(|i| d.update(7, &wheels, throttle, brake, 1000 + i * 16)).collect()
    }

    #[test]
    fn rolling_wheels_do_not_slip() {
        for s in drive(20, (20.0, 20.0), (20.0, 20.0), 1.0, 0.0) {
            assert_eq!((s.drive, s.brake), (0.0, 0.0));
            assert!((s.side - 0.1).abs() < 1e-6);
        }
    }

    #[test]
    fn wheelspin_counts_once_it_lasts() {
        // 30 % faster than the road: told after 80 ms.
        let s = drive(12, (13.0, 10.0), (10.0, 10.0), 1.0, 0.0);
        assert!(s[..5].iter().all(|s| s.drive == 0.0), "{s:?}");
        assert!((s[5].drive - 0.3).abs() < 0.01, "{s:?}");
        // Twice as fast: after 25 ms.
        let s = drive(12, (20.0, 10.0), (10.0, 10.0), 1.0, 0.0);
        assert_eq!((s[1].drive, s[2].drive), (0.0, 1.0));
        // The wheels that are not driven never count as spinning.
        assert!(drive(12, (10.0, 10.0), (13.0, 10.0), 1.0, 0.0).iter().all(|s| s.drive == 0.0));
    }

    #[test]
    fn locked_wheels_slip_whole_under_the_brakes_only() {
        let s = drive(12, (0.0, 20.0), (0.0, 20.0), 0.0, 1.0);
        assert_eq!((s[4].brake, s[5].brake), (0.0, 1.0));
        assert!(drive(12, (0.0, 20.0), (0.0, 20.0), 0.0, 0.0).iter().all(|s| s.brake == 0.0));
    }

    #[test]
    fn a_wheel_off_the_ground_or_out_of_bounds_does_not_count() {
        let mut up = wheel(1, true, 30.0, 10.0, 0.5);
        up.touches = false;
        let mut d = Detector::default();
        for i in 0..20 {
            assert_eq!(d.update(7, &[up], 1.0, 0.0, 1000 + i * 16), Slip::default());
        }
        assert_eq!(decode(1, f32::NAN, &[0; 0x40], 0, 0.35, 1), None);
        assert_eq!(decode(1, 1.0, &[0; 0x40], 0, 50.0, 1), None);
        assert_eq!(decode(1, 1.0, &[0; 0x40], 0, 0.35, 99), None);
    }

    #[test]
    fn each_side_has_the_ground_under_its_first_wheel_that_touches_it() {
        let on = |ground| Wheel { ground, ..wheel(u64::from(ground), false, 20.0, 20.0, 0.0) };
        let mut four = [on(1), on(2), on(3), on(4)];
        assert_eq!(rolls(&four), [Some((1, 20.0)), Some((2, 20.0))]);
        four[0].touches = false;
        assert_eq!(rolls(&four), [Some((3, 20.0)), Some((2, 20.0))]);
        assert_eq!(rolls(&four.map(|w| Wheel { touches: false, ..w })), [None; 2]);
        // A motorcycle: one front wheel for both hands.
        assert_eq!(rolls(&[on(7), on(8)]), [Some((7, 20.0)); 2]);
    }

    #[test]
    fn another_vehicle_starts_over() {
        let spin = [wheel(3, true, 20.0, 10.0, 0.0)];
        let mut d = Detector::default();
        for i in 0..5 {
            d.update(7, &spin, 1.0, 0.0, 1000 + i * 16);
        }
        assert_eq!(d.update(7, &spin, 1.0, 0.0, 1080).drive, 1.0);
        assert_eq!(d.update(8, &spin, 1.0, 0.0, 1096).drive, 0.0);
    }
}
