//! Ropes and cables move by the time that passed.
//!
//! Once a frame the title tells its keeper of ropes how long the frame was, and
//! the keeper notes it for the wind. The step of the ropes themselves it always
//! sets to 1/30 s, so at 60 frames a second they fall and swing twice as fast.
//!
//! The keeper gets the frame's step here. That alone is not all: in each step the
//! solver takes four shares of a movement whatever the step's length (the drag of
//! the air and of water, the push of the wind, the rub where a rope touches), and
//! counts a rope's age in steps. Two short steps would take more than one long one
//! does, so the shares are made smaller by as much, and the age counts thirtieths.
//!
//! The places and the method are from EngineHook (GPL-3.0-or-later), written anew for Native.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use super::beat::Beat;
use super::{Change, Place, TITLE_FRAME, place, put_in};

/// The keeper's function for a frame, all of it: step, time, and a count to nought.
const SET: Place = place(
    0x476_CC10,
    &[
        0xC7, 0x41, 0x10, 0x89, 0x88, 0x08, 0x3D, // mov dword [rcx + 10h], 1/30
        0xC5, 0xFA, 0x11, 0x49, 0x14, // vmovss [rcx + 14h], xmm1
        0xC7, 0x41, 0x18, 0, 0, 0, 0, // mov dword [rcx + 18h], 0
    ],
);
const SET_ENDS: Place = place(0x476_CC23, &[0xC3]);
// vbroadcastss xmm7, [rsi + 0CCh]
const AIR: Place = place(0x476_CD32, &[0xC4, 0xE2, 0x79, 0x18, 0xBE, 0xCC, 0, 0, 0]);
// vmovss xmm13, [rsi + 0C0h]
const WIND: Place = place(0x476_CE06, &[0xC5, 0x7A, 0x10, 0xAE, 0xC0, 0, 0, 0]);
// vmulss xmm0, xmm13, [0.5]
const WIND_HALVED: Place = place(0x476_CF1B, &[0xC5, 0x92, 0x59, 0x05, 0xB9, 0x9F, 0x85, 0x01]);
// vbroadcastss xmm2, [0.2]
const WATER: Place = place(0x476_CF6F, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0x14, 0xD0, 0x9E, 0x01]);
// vbroadcastss xmm0, [r12 + 0Ch]
const CONTACT: Place = place(0x476_D55D, &[0xC4, 0xC2, 0x79, 0x18, 0x44, 0x24, 0x0C]);
// inc eax; mov [rsi + 0ECh], eax
const AGE: Place = place(0xC6_9F56, &[0xFF, 0xC0, 0x89, 0x86, 0xEC, 0, 0, 0]);

/// The share of a movement the title's water takes in a step.
const WATER_TAKES: f32 = 0.2;
/// The shortest frame the title's timer knows. The solver divides by the step.
const SHORTEST: f32 = 1.0 / 3000.0;
/// How many times as long as the last a step may be. What a very short step could
/// not put right is a speed in the next, and a much longer one throws the rope
/// about. Up to 120 frames a second nothing is cut. Above, a hitch leaves the
/// ropes a few milliseconds behind, once.
const GROWS: f32 = 4.0;

/// This frame's step, and how many thirtieths end in it, for the solver. The title
/// starts its workers after the keeper was told.
static STEP: AtomicU32 = AtomicU32::new(TITLE_FRAME.to_bits());
static OLDER: AtomicU32 = AtomicU32::new(1);
static STEPS: Mutex<Steps> = Mutex::new(Steps::new());

struct Steps {
    last: f32,
    beat: Beat,
}

impl Steps {
    const fn new() -> Self {
        Steps { last: TITLE_FRAME, beat: Beat { since: 0.0 } }
    }

    /// The step for a frame of `time` seconds, and whether a thirtieth ends in it.
    fn next(&mut self, time: f32) -> (f32, bool) {
        let time = if time < TITLE_FRAME { time.max(SHORTEST) } else { TITLE_FRAME };
        self.last = time.min(self.last * GROWS);
        (self.last, self.beat.ends(self.last))
    }
}

#[repr(C)]
struct Keeper {
    other: [u8; 0x10],
    step: f32,
    time: f32,
    given: u32,
}

/// In place of the title's function.
unsafe extern "system" fn set(keeper: *mut Keeper, time: f32) {
    let (step, older) = STEPS.lock().unwrap_or_else(PoisonError::into_inner).next(time);
    STEP.store(step.to_bits(), Relaxed);
    OLDER.store(u32::from(older), Relaxed);
    // SAFETY: the title's keeper, of which its function writes the same three.
    unsafe {
        (&raw mut (*keeper).step).write(step);
        (&raw mut (*keeper).time).write(time);
        (&raw mut (*keeper).given).write(0);
    }
}

/// What a step of `step` seconds takes where the title's takes `share`.
fn taken(share: f32, step: f32) -> f32 {
    // (None and all of it are the same in any step.)
    if step >= TITLE_FRAME || !(share > 0.0 && share < 1.0) {
        return share;
    }
    (1.0 - (1.0 - f64::from(share)).powf(f64::from(step / TITLE_FRAME))) as f32
}

fn step() -> f32 {
    f32::from_bits(STEP.load(Relaxed))
}

extern "system" fn share(share: f32) -> f32 {
    taken(share, step())
}

/// (The solver takes half of the rope's number for the wind.)
extern "system" fn wind_share(twice: f32) -> f32 {
    2.0 * taken(0.5 * twice, step())
}

extern "system" fn water_share() -> f32 {
    taken(WATER_TAKES, step())
}

/// A function that stands for one instruction in the middle of the solver: it
/// loads a number, has it fitted to the step, and leaves it where the instruction
/// did. All else a call may change is put back.
macro_rules! in_the_solver {
    ($name:ident, $load:literal, $fit:path, $leave:literal) => {
        #[unsafe(naked)]
        extern "system" fn $name() {
            core::arch::naked_asm!(
                "sub rsp, 0xc8",
                "mov [rsp + 0x20], rax",
                "mov [rsp + 0x28], rcx",
                "mov [rsp + 0x30], rdx",
                "mov [rsp + 0x38], r8",
                "mov [rsp + 0x40], r9",
                "mov [rsp + 0x48], r10",
                "mov [rsp + 0x50], r11",
                "vmovaps [rsp + 0x60], xmm0",
                "vmovaps [rsp + 0x70], xmm1",
                "vmovaps [rsp + 0x80], xmm2",
                "vmovaps [rsp + 0x90], xmm3",
                "vmovaps [rsp + 0xa0], xmm4",
                "vmovaps [rsp + 0xb0], xmm5",
                $load,
                "call {fit}",
                "vmovss dword ptr [rsp + 0x58], xmm0",
                "vmovaps xmm5, [rsp + 0xb0]",
                "vmovaps xmm4, [rsp + 0xa0]",
                "vmovaps xmm3, [rsp + 0x90]",
                "vmovaps xmm2, [rsp + 0x80]",
                "vmovaps xmm1, [rsp + 0x70]",
                "vmovaps xmm0, [rsp + 0x60]",
                $leave,
                "mov r11, [rsp + 0x50]",
                "mov r10, [rsp + 0x48]",
                "mov r9, [rsp + 0x40]",
                "mov r8, [rsp + 0x38]",
                "mov rdx, [rsp + 0x30]",
                "mov rcx, [rsp + 0x28]",
                "mov rax, [rsp + 0x20]",
                "add rsp, 0xc8",
                "ret",
                fit = sym $fit,
            )
        }
    };
}

in_the_solver!(air, "vmovss xmm0, dword ptr [rsi + 0xcc]", share, "vbroadcastss xmm7, dword ptr [rsp + 0x58]");
in_the_solver!(wind, "vmovss xmm0, dword ptr [rsi + 0xc0]", wind_share, "vmovss xmm13, dword ptr [rsp + 0x58]");
in_the_solver!(water, "", water_share, "vbroadcastss xmm2, dword ptr [rsp + 0x58]");
in_the_solver!(contact, "vmovss xmm0, dword ptr [r12 + 0xc]", share, "vbroadcastss xmm0, dword ptr [rsp + 0x58]");

/// A rope's age, which the title stops at 90 steps, three seconds.
#[unsafe(naked)]
extern "system" fn age() {
    core::arch::naked_asm!(
        "add eax, dword ptr [rip + {older}]",
        "mov dword ptr [rsi + 0xec], eax",
        "ret",
        older = sym OLDER,
    )
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let changes = [
        (AIR, Change::Inline(air as *const () as usize)),
        (WIND, Change::Inline(wind as *const () as usize)),
        (WATER, Change::Inline(water as *const () as usize)),
        (CONTACT, Change::Inline(contact as *const () as usize)),
        (AGE, Change::Inline(age as *const () as usize)),
        (SET, Change::Whole(set as *const () as usize)),
    ];
    // SAFETY: by contract. The solver's stack is aligned at each inline place, no
    // jump leads into one, and nothing behind them asks for the flags.
    unsafe { put_in(base, &[SET_ENDS, WIND_HALVED], &changes) }
}

#[cfg(test)]
pub(super) const PLACES: &[Place] = &[SET, SET_ENDS, AIR, WIND, WIND_HALVED, WATER, CONTACT, AGE];

#[cfg(test)]
mod tests {
    use super::*;

    /// The step is the process's: one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn a_second_of_steps_is_a_second() {
        for rate in [30.0f32, 48.0, 60.0, 120.0, 240.0, 1000.0] {
            let mut steps = Steps::new();
            let (mut time, mut age) = (0.0, 0);
            for _ in 0..(3.0 * rate) as u32 {
                let (step, older) = steps.next(1.0 / rate);
                time += step;
                age += u32::from(older);
            }
            assert!((time - 3.0).abs() < 0.02, "{rate}: {time}");
            assert!((89..=91).contains(&age), "{rate}: {age} of the title's 90");
        }
    }

    #[test]
    fn a_step_is_never_longer_than_the_titles_nor_nothing() {
        let mut steps = Steps::new();
        for time in [0.0334, 0.1, 5.0, f32::INFINITY, f32::NAN] {
            assert_eq!(steps.next(time), (TITLE_FRAME, true));
        }
        for time in [0.0, -1.0, 1e-9] {
            assert_eq!(steps.next(time).0, SHORTEST);
        }
        // After such a short one a long one comes by and by.
        let up: Vec<f32> = (0..5).map(|_| steps.next(1.0).0).collect();
        assert!(up.windows(2).all(|w| w[1] <= w[0] * GROWS * 1.001));
        assert_eq!(up[4], TITLE_FRAME);
    }

    #[test]
    fn shares_add_up_to_the_titles() {
        for share in [0.001f32, 0.05, 0.2, 0.7, 0.99] {
            assert_eq!(taken(share, TITLE_FRAME), share);
            for parts in [2, 4, 8] {
                let part = taken(share, TITLE_FRAME / parts as f32);
                let left = (1.0 - part).powi(parts);
                assert!((left - (1.0 - share)).abs() < 1e-5, "{share} in {parts}");
            }
        }
        for share in [0.0, 1.0, -0.5, 1.5] {
            assert_eq!(taken(share, 0.001), share);
        }
    }

    /// What the solver has in its registers around a place.
    #[repr(C, align(16))]
    struct Registers {
        xmm: [[f32; 4]; 16],
        /// rax, rcx, rdx, r8, r9, r10, r11
        general: [u64; 7],
    }

    /// Calls `place` with the registers in `held`, a rope in `rsi` and a contact in
    /// `r12`, and puts what it leaves into `held`.
    #[unsafe(naked)]
    extern "system" fn around(_place: extern "system" fn(), _held: *mut Registers, _rope: *const f32, _contact: *const f32) {
        core::arch::naked_asm!(
            "push rbp", "push rbx", "push rsi", "push r12", "push r13",
            "sub rsp, 0xa0",
            "vmovaps [rsp], xmm6", "vmovaps [rsp + 0x10], xmm7", "vmovaps [rsp + 0x20], xmm8", "vmovaps [rsp + 0x30], xmm9",
            "vmovaps [rsp + 0x40], xmm10", "vmovaps [rsp + 0x50], xmm11", "vmovaps [rsp + 0x60], xmm12", "vmovaps [rsp + 0x70], xmm13",
            "vmovaps [rsp + 0x80], xmm14", "vmovaps [rsp + 0x90], xmm15",
            "mov rbp, rcx", "mov rbx, rdx", "mov rsi, r8", "mov r12, r9",
            "vmovaps xmm0, [rbx]", "vmovaps xmm1, [rbx + 0x10]", "vmovaps xmm2, [rbx + 0x20]", "vmovaps xmm3, [rbx + 0x30]",
            "vmovaps xmm4, [rbx + 0x40]", "vmovaps xmm5, [rbx + 0x50]", "vmovaps xmm6, [rbx + 0x60]", "vmovaps xmm7, [rbx + 0x70]",
            "vmovaps xmm8, [rbx + 0x80]", "vmovaps xmm9, [rbx + 0x90]", "vmovaps xmm10, [rbx + 0xa0]", "vmovaps xmm11, [rbx + 0xb0]",
            "vmovaps xmm12, [rbx + 0xc0]", "vmovaps xmm13, [rbx + 0xd0]", "vmovaps xmm14, [rbx + 0xe0]", "vmovaps xmm15, [rbx + 0xf0]",
            "mov rax, [rbx + 0x100]", "mov rcx, [rbx + 0x108]", "mov rdx, [rbx + 0x110]", "mov r8, [rbx + 0x118]",
            "mov r9, [rbx + 0x120]", "mov r10, [rbx + 0x128]", "mov r11, [rbx + 0x130]",
            "call rbp",
            "vmovaps [rbx], xmm0", "vmovaps [rbx + 0x10], xmm1", "vmovaps [rbx + 0x20], xmm2", "vmovaps [rbx + 0x30], xmm3",
            "vmovaps [rbx + 0x40], xmm4", "vmovaps [rbx + 0x50], xmm5", "vmovaps [rbx + 0x60], xmm6", "vmovaps [rbx + 0x70], xmm7",
            "vmovaps [rbx + 0x80], xmm8", "vmovaps [rbx + 0x90], xmm9", "vmovaps [rbx + 0xa0], xmm10", "vmovaps [rbx + 0xb0], xmm11",
            "vmovaps [rbx + 0xc0], xmm12", "vmovaps [rbx + 0xd0], xmm13", "vmovaps [rbx + 0xe0], xmm14", "vmovaps [rbx + 0xf0], xmm15",
            "mov [rbx + 0x100], rax", "mov [rbx + 0x108], rcx", "mov [rbx + 0x110], rdx", "mov [rbx + 0x118], r8",
            "mov [rbx + 0x120], r9", "mov [rbx + 0x128], r10", "mov [rbx + 0x130], r11",
            "vmovaps xmm6, [rsp]", "vmovaps xmm7, [rsp + 0x10]", "vmovaps xmm8, [rsp + 0x20]", "vmovaps xmm9, [rsp + 0x30]",
            "vmovaps xmm10, [rsp + 0x40]", "vmovaps xmm11, [rsp + 0x50]", "vmovaps xmm12, [rsp + 0x60]", "vmovaps xmm13, [rsp + 0x70]",
            "vmovaps xmm14, [rsp + 0x80]", "vmovaps xmm15, [rsp + 0x90]",
            "add rsp, 0xa0",
            "pop r13", "pop r12", "pop rsi", "pop rbx", "pop rbp",
            "ret",
        )
    }

    #[test]
    fn each_place_leaves_its_number_and_everything_else() {
        let _one = ONE.lock().unwrap();
        let mut rope = [0.0f32; 0xF0 / 4];
        (rope[0xCC / 4], rope[0xC0 / 4]) = (0.3, 0.4);
        let touch = [0.0, 0.0, 0.0, 0.6f32];
        type Inline = extern "system" fn();
        for step in [TITLE_FRAME, 1.0 / 60.0, 1.0 / 240.0] {
            STEP.store(step.to_bits(), Relaxed);
            let places: [(Inline, usize, [f32; 4]); 4] = [
                (air, 7, [taken(0.3, step); 4]),
                (wind, 13, [2.0 * taken(0.2, step), 0.0, 0.0, 0.0]),
                (water, 2, [taken(0.2, step); 4]),
                (contact, 0, [taken(0.6, step); 4]),
            ];
            for (place, register, leaves) in places {
                let mut held = Registers {
                    xmm: std::array::from_fn(|i| std::array::from_fn(|k| (100 + 4 * i + k) as f32)),
                    general: std::array::from_fn(|i| 0x1111_2222_3333_4444 * (i as u64 + 1)),
                };
                let (mut xmm, general) = (held.xmm, held.general);
                xmm[register] = leaves;
                around(place, &mut held, rope.as_ptr(), touch.as_ptr());
                assert_eq!((held.xmm, held.general), (xmm, general), "xmm{register} at {step}");
            }
        }
        STEP.store(TITLE_FRAME.to_bits(), Relaxed);
    }

    #[test]
    fn the_keeper_gets_the_step_and_the_age_its_thirtieths() {
        let _one = ONE.lock().unwrap();
        let mut keeper = Keeper { other: [7; 0x10], step: 9.0, time: 9.0, given: 9 };
        // SAFETY: a keeper of the test's.
        unsafe { set(&mut keeper, 1.0 / 60.0) };
        assert_eq!((keeper.other, keeper.time, keeper.given), ([7; 0x10], 1.0 / 60.0, 0));
        assert_eq!((keeper.step, step()), (1.0 / 60.0, 1.0 / 60.0));
        let mut rope = [0u32; 0xF0 / 4];
        for older in [0, 1] {
            OLDER.store(older, Relaxed);
            let mut held = Registers { xmm: [[0.0; 4]; 16], general: [41, 0, 0, 0, 0, 0, 0] };
            around(age, &mut held, rope.as_mut_ptr().cast(), std::ptr::null());
            assert_eq!((held.general[0], rope[0xEC / 4]), (41 + u64::from(older), 41 + older));
        }
        STEP.store(TITLE_FRAME.to_bits(), Relaxed);
        OLDER.store(1, Relaxed);
        *STEPS.lock().unwrap() = Steps::new();
    }
}
