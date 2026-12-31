//! Follow the opening script only while its first loading picture is up.
//! Once the script has asked which scenes bring the player back into the
//! world, the scenes it creates behind that picture are the ones it chooses
//! from, and the one that plays is shortened. That is the rule of Zlizz3R's
//! Faster Startup 1.2.5 (`source/parts/camera-flight.h`, MIT). What the query
//! answers is not read: the script may ask several times, and an answer can
//! be empty while it goes on with the scenes of an earlier one.
use super::*;
use std::sync::{Mutex, PoisonError};
use windows_sys::Win32::System::{Diagnostics::Debug::WriteProcessMemory, Threading::GetCurrentProcess};

const MANAGER: usize = 0xA9E_CAC8;
const CURRENT: usize = 0x800_2EDC;
const BUSY: usize = 0x9DD_7D40 + 0xd;
const CLOCK: usize = 0xA94_3768;

static QUERY: AtomicUsize = AtomicUsize::new(0);
static MAKE: AtomicUsize = AtomicUsize::new(0);

pub(super) fn scenes_hook() -> Hook {
    Hook {
        rva: 0x3C1_9150,
        entry: &[0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x83, 0x79, 0x10, 0],
        to: scenes as *const () as usize,
        original: &QUERY,
    }
}
pub(super) fn create_hook() -> Hook {
    Hook {
        rva: 0x4BF_3120,
        entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x83, 0x79, 0x10, 0],
        to: create as *const () as usize,
        original: &MAKE,
    }
}

#[derive(Default)]
struct Opening {
    /// The script is choosing how the player comes back into the world.
    asked: bool,
    created: Vec<u32>,
    shortened: Option<u32>,
    waits: Waits,
    seen_loading: bool,
}

impl Opening {
    fn created(&mut self, name: u32) {
        if self.asked && self.shortened.is_none() && name != 0 && self.created.len() < 8 && !self.created.contains(&name) {
            self.created.push(name);
        }
    }

    fn matches(&self, name: u32, seconds: f32) -> bool {
        self.shortened.is_none() && seconds > 0.5 && seconds < 60.0 && self.created.contains(&name)
    }
}

static OPENING: std::sync::LazyLock<Mutex<Opening>> = std::sync::LazyLock::new(Mutex::default);

#[derive(Default)]
struct Waits {
    steps: u8,
    cancelled: bool,
    since: Option<u8>,
    last: Option<u64>,
}

impl Waits {
    // Several script updates can run in one frame. Count four distinct
    // quiet frames after each busy interval, at most twice.
    fn advance(&mut self, frame: u64, busy: bool) -> bool {
        if self.steps >= 2 {
            return false;
        }
        if busy {
            self.since = Some(0);
        } else if self.last != Some(frame)
            && let Some(n) = &mut self.since
        {
            *n += 1;
            if *n == 4 {
                self.steps += 1;
                self.since = None;
                self.last = Some(frame);
                return true;
            }
        }
        self.last = Some(frame);
        false
    }
}

// The title owns the scene manager and its groups. Take checked snapshots
// instead of following stale pointers across updates.
fn bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut out = [0; N];
    image::read(at, &mut out).then_some(out)
}

fn pointer(at: usize) -> Option<usize> {
    let p = usize::from_le_bytes(bytes(at)?);
    (p != 0).then_some(p)
}

fn word(at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes(at)?))
}

type Native = extern "system" fn(usize);
extern "system" fn scenes(call: usize) {
    // SAFETY: the loader published the matching script handler trampoline.
    unsafe { std::mem::transmute::<usize, Native>(QUERY.load(Acquire))(call) };
    // (Whoever confirmed the account screen, we or the player: the world is loading.)
    if !active() || !loading() || word(call.wrapping_add(16)).is_none_or(|n| !(1..=32).contains(&n)) {
        return;
    }
    let mut opening = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
    if active() {
        opening.seen_loading = true;
        opening.asked = true;
    }
}

extern "system" fn create(call: usize) {
    if active()
        && loading()
        && word(call.wrapping_add(16)).is_some_and(|n| (1..=32).contains(&n))
        && let Some(name) = pointer(call).and_then(word)
    {
        OPENING.lock().unwrap_or_else(PoisonError::into_inner).created(name);
    }
    // SAFETY: preserve the original call, including the result slot.
    unsafe { std::mem::transmute::<usize, Native>(MAKE.load(Acquire))(call) };
}

fn scene(manager: usize, id: u32) -> Option<usize> {
    let groups = word(manager.checked_add(8)?)? as usize;
    if id == 0 || !(1..=4096).contains(&groups) {
        return None;
    }
    let table = pointer(manager.checked_add(16)?)?;
    for group in 0..groups {
        let row = bytes::<0x110>(table.checked_add(group * 0x110)?)?;
        for (i, entry) in row[16..].chunks_exact(16).enumerate() {
            if row[i] < 0x80 && entry[..4] == id.to_le_bytes() {
                return Some(usize::from_le_bytes(entry[8..].try_into().ok()?)).filter(|&p| p != 0);
            }
        }
    }
    None
}

fn shorten(base: usize, opening: &Opening) -> Option<u32> {
    let id = word(base + CURRENT)?;
    if id == 0 {
        return None;
    }
    let s = scene(pointer(base + MANAGER)?, id)?;
    let name = word(s.checked_add(0x5c)?)?;
    let at = s.checked_add(0x480)?;
    let duration = f32::from_le_bytes(bytes(at)?);
    if !opening.matches(name, duration) || word(base + CURRENT)? != id {
        return None;
    }
    let mut wrote = 0;
    // SAFETY: Windows checks the destination; only this instance's length.
    let ok = unsafe { WriteProcessMemory(GetCurrentProcess(), at as _, (&0.001f32 as *const f32).cast(), 4, &mut wrote) };
    (ok != 0 && wrote == 4).then_some(id)
}

pub(super) fn tick() {
    if !active() {
        return;
    }
    let mut opening = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
    if !active() {
        return;
    }
    if !loading() {
        if opening.seen_loading || crate::render::frames::world_drawn() {
            PHASE.store(OFF, Release);
            crate::render::startup_profiles::finish();
            shaders::finish();
            tracing::info!(
                asked = opening.asked,
                scenes = opening.created.len(),
                flight = opening.shortened.is_some(),
                waits = opening.waits.steps,
                "fast startup: first load finished"
            );
        }
        return;
    }
    if PHASE.load(Acquire) != PASSED && !opening.asked {
        return;
    }
    opening.seen_loading = true;
    // SAFETY: the shared script hook is on the first load of this image.
    unsafe { loading_frame(base(), &mut opening, crate::render::frames::now()) };
}

unsafe fn loading_frame(base: usize, opening: &mut Opening, frame: u64) {
    if opening.shortened.is_none() && !opening.created.is_empty() {
        opening.shortened = shorten(base, opening);
    }
    if let Some(id) = opening.shortened
        && opening.waits.steps < 2
        && !opening.waits.cancelled
    {
        // Stop permanently if another scene takes over the loading picture.
        if !matches!(word(base + CURRENT), Some(current) if current == 0 || current == id) {
            opening.waits.cancelled = true;
            return;
        }
        // SAFETY: first-load script update only. Advance the current and
        // previous times together, leaving delta and frame count intact.
        unsafe {
            if opening.waits.advance(frame, title::get::<u8>(base + BUSY) & 1 != 0) {
                for at in [base + CLOCK, base + CLOCK + 8] {
                    title::put(at, title::get::<u32>(at).wrapping_add(2100));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_scene_created_after_the_question_can_change() {
        let mut opening = Opening::default();
        opening.created(999);
        assert!(!opening.matches(999, 8.0), "made before the script asked");
        opening.asked = true;
        opening.created(0);
        assert!(opening.created.is_empty());
        assert!(!opening.matches(42, 8.0), "asked, but not made");
        opening.created(42);
        opening.created(42);
        assert_eq!(opening.created, [42]);
        assert!(opening.matches(42, 8.0));
        for length in [0.0, 0.5, 60.0, f32::NAN, f32::INFINITY] {
            assert!(!opening.matches(42, length));
        }
        opening.shortened = Some(1);
        opening.created(73);
        assert!(!opening.matches(42, 8.0));
        assert!(!opening.matches(73, 8.0));
    }

    #[test]
    fn no_more_than_eight_scenes_are_kept() {
        let mut opening = Opening { asked: true, ..Default::default() };
        (1..=20).for_each(|name| opening.created(name));
        assert_eq!(opening.created, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn empty_slots_stale_pointers_and_unbounded_tables_are_ignored() {
        let mut group = [0u8; 0x110];
        let mut manager = [0usize, 1, group.as_ptr() as usize];
        let address = manager.as_ptr() as usize;
        group[16..20].copy_from_slice(&42u32.to_le_bytes());
        group[24..32].copy_from_slice(&88usize.to_le_bytes());
        assert_eq!(scene(address, 42), Some(88));
        assert_eq!(scene(address, 0), None);
        assert_eq!(scene(address, 99), None);
        group[0] = 0x80;
        std::hint::black_box(&group);
        assert_eq!(scene(address, 42), None);
        group[0] = 0;
        std::hint::black_box(&group);
        manager[1] = 4097;
        std::hint::black_box(&manager);
        assert_eq!(scene(address, 42), None);
        assert_eq!(scene(usize::MAX, 42), None);
    }

    #[test]
    fn at_most_two_waits_each_need_a_busy_interval_and_four_frames() {
        let mut waits = Waits::default();
        for frame in 0..10 {
            assert!(!waits.advance(frame, false));
        }
        for interval in 1..=3 {
            let first = interval * 10;
            assert!(!waits.advance(first, true));
            for frame in first + 1..first + 4 {
                for _ in 0..8 {
                    assert!(!waits.advance(frame, false));
                }
            }
            assert_eq!(waits.advance(first + 4, false), interval <= 2);
            assert!(!waits.advance(first + 5, false));
        }
        assert_eq!(waits.steps, 2);
    }
}

#[cfg(test)]
pub(super) unsafe fn exercise_initial_load(base: usize) {
    // A synthetic scene in an idle copy of the retail image. No title code runs.
    let mut scene = [0u32; 0x484 / 4];
    scene[0x5c / 4] = 42;
    scene[0x480 / 4] = 8.0f32.to_bits();
    let mut row = [0u8; 0x110];
    row[16..20].copy_from_slice(&7u32.to_le_bytes());
    row[24..32].copy_from_slice(&(scene.as_mut_ptr() as usize).to_le_bytes());
    let manager = [0usize, 1, row.as_ptr() as usize];
    let mut opening = Opening::default();
    unsafe {
        title::put(base + MANAGER, manager.as_ptr() as usize);
        title::put(base + CURRENT, 7u32);
        title::put(base + CLOCK, [1000u32, 33, 984]);
        title::put(base + BUSY, 1u8);
        opening.created(42);
        loading_frame(base, &mut opening, 0);
        assert_eq!(scene[0x480 / 4], 8.0f32.to_bits());
        opening.asked = true;
        opening.created(43);
        loading_frame(base, &mut opening, 0);
        assert_eq!(scene[0x480 / 4], 8.0f32.to_bits());
        opening.created(42);
        loading_frame(base, &mut opening, 1);
        assert_eq!(opening.shortened, Some(7));
        assert_eq!(scene[0x480 / 4], 0.001f32.to_bits());
        title::put(base + BUSY, 0u8);
        for frame in 2..=5 {
            loading_frame(base, &mut opening, frame);
        }
        assert_eq!(title::get::<[u32; 3]>(base + CLOCK), [3100, 33, 3084]);
        title::put(base + BUSY, 1u8);
        loading_frame(base, &mut opening, 6);
        title::put(base + CURRENT, 9u32);
        loading_frame(base, &mut opening, 7);
        title::put(base + CURRENT, 0u32);
        title::put(base + BUSY, 0u8);
        for frame in 8..=15 {
            loading_frame(base, &mut opening, frame);
        }
        assert_eq!(title::get::<[u32; 3]>(base + CLOCK), [3100, 33, 3084]);
        title::put(base + MANAGER, 0usize);
    }
}
