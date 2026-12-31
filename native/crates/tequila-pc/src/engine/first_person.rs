//! The engine's own view through the player's eyes: the setting `first_person`, F7, a bound pad button and, with `first_person_prompt`, the
//! title's own 1P/3P prompt.
//!
//! A change of view is made once, inside `view_state::Update` (+0x42240e0) right where the title handles its own 1P toggle, with its own
//! `SetViewMode` and distance helpers. It waits while the gameplay camera is not the one drawn (boot, cutscenes, scripted cameras) and while the
//! title suppresses the view; the title drops and restores first person itself in those cases, and the mode is not fought over.
//!
//! The title's prompt is off unless asked for at the start. Only then are its registration, its unlock and the suppression of the repeated camera
//! blink put in.
//!
//! Every place used is compared before anything is changed. Where the code of the change of view differs, the mode is instead held at 2 from the
//! camera selector, as before; where that of the prompt differs, the prompt is left out. Either is said in the log.
//!
//! Adapted from Darner (`darner-pc` `engine/first_person.rs`, GPL-3.0-or-later), after VK's first-person prompt pull request by OZeT and LarpCity
//! pull request 2767 by Stygia, reqlay and ExzoTikStyle.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

use larp_game::hooks::Hooks;
use larp_loader::callhook::{self, Regs};

const THIRD_PERSON: u32 = 0;
const FIRST_PERSON: u32 = 2;
/// The third-person distance where the title has none saved.
const DEFAULT_DISTANCE: u32 = 2;
/// The hash of the title's 1P/3P prompt.
const PROMPT_HASH: u32 = 0x5596_a781;
/// The PostFX layer of the camera's transition blink.
const BLINK_LAYER: u32 = 0x11;
/// The actual mode of the view has not been looked at yet.
const UNSEEN: u32 = u32::MAX;

/// Places of build 1.0.2.1 (b99f876b).
const PRE_TOGGLE_CALL: usize = 0x0422_42ba;
const PRE_TOGGLE: usize = 0x020b_9640;
const REGISTER_CALL: usize = 0x0422_426f;
const REGISTER: usize = 0x0041_7e80;
/// `mov eax, 0x198`, the refusal in the prompt's `CanActivate`.
const ALLOW: usize = 0x036c_a407;
const ALLOW_OLD: [u8; 5] = [0xb8, 0x98, 0x01, 0, 0];
const ALLOW_NEW: [u8; 5] = [0xb8, 1, 0, 0, 0];
const BLINK_CALL: usize = 0x0423_8a7d;
const BLINK_START: usize = 0x00b2_cb00;
const PROMPT_MANAGER: usize = 0x0a9b_3e18;
const PROMPT_FIRED: usize = 0x0014_c9a0;
const DOMINANT_DIRECTOR: usize = 0x098c_14e8;
const GAMEPLAY_DIRECTOR: usize = 0x099f_ece8;
const SET_VIEW_MODE: usize = 0x0571_1080;
const PREFERRED_DISTANCE: usize = 0x006d_e5d0;
const APPLY_DISTANCE: usize = 0x0571_0fc0;
const UPDATE_PRESETS: usize = 0x0422_4500;

/// The prompt manager's fired list.
const FIRED_COUNT_AT: usize = 0xe94;
const FIRED_LIST_AT: usize = 0xe98;
/// The gameplay director.
const META_AT: usize = 0x270;
const META_BLINK_AT: usize = 0x190;
const FP_ACTIVE_AT: usize = 0xbec;
const SWITCHED_TO_TP_AT: usize = 0xbf1;
const SWITCHED_TO_FP_AT: usize = 0xbf2;
/// The view state.
const SUPPRESS_OWNER_AT: usize = 0x30;
const SUPPRESS_FLAG_PTR_AT: usize = 0x38;
const MODE_AT: usize = 0x98;
const OVERRIDE_TARGET_AT: usize = 0xa8;
const SUPPRESS_FRAME_AT: usize = 0xd3;
const SUSPENDED_FP_AT: usize = 0xd4;
const OVERRIDE_ACTIVE_AT: usize = 0xd6;
const PREF_TP_AT: usize = 0xd8;
const PED_FORBIDS_FP_AT: usize = 0xde;
const USER_TOGGLED_AT: usize = 0xdf;
const USE_PREF_DISTANCE_AT: usize = 0xe8;
const DIRECTOR_OVERRIDE_AT: usize = 0xe9;

/// The code of the change of view.
const TRANSITION_CHECKS: &[(usize, &[u8])] = &[
    // view_state::Update: the call hooked, then the prompt manager, its fired list (+0xe94, +0xe98) and the hashes
    (
        0x042242ba,
        &[
            0xe8, 0x81, 0x53, 0xe9, 0xfd, 0x48, 0x8b, 0x05, 0x52, 0xfb, 0x78, 0x06, 0x41, 0xb8,
            0x81, 0xa7, 0x96, 0x55, 0x8b, 0xb8, 0x94, 0x0e, 0x00, 0x00, 0x48, 0x8b, 0x98, 0x98,
            0x0e, 0x00, 0x00, 0x89, 0xf9, 0x48, 0x89, 0xda, 0xe8, 0xbd, 0x86, 0xf2, 0xfb, 0x89,
            0xf9, 0x48, 0x89, 0xda, 0x41, 0xb8, 0x8d, 0x4d, 0x4a, 0xbd, 0x89, 0xc5, 0xe8, 0xab,
            0x86, 0xf2, 0xfb, 0x84, 0xc0, 0x74, 0x0d, 0x31, 0xc9, 0xe8, 0xb0, 0xc7, 0xca, 0x00,
            0x89, 0xc7, 0xb3,
        ],
    ),
    // its own 1P toggle: +0xe9, +0xdf, +0x98, +0xd3, +0xde, +0xd6, +0xa8
    (
        0x0422432f,
        &[
            0x80, 0xbe, 0xe9, 0x00, 0x00, 0x00, 0x00, 0x0f, 0x85, 0xc8, 0x00, 0x00, 0x00, 0xc6,
            0x86, 0xdf, 0x00, 0x00, 0x00, 0x01, 0x89, 0xbe, 0xf4, 0x00, 0x00, 0x00, 0x40, 0x84,
            0xed, 0x74, 0x39, 0x83, 0xbe, 0x98, 0x00, 0x00, 0x00, 0x00, 0x0f, 0x85, 0x56, 0x01,
            0x00, 0x00, 0x80, 0xbe, 0xd3, 0x00, 0x00, 0x00, 0x00, 0x75, 0x23, 0x80, 0xbe, 0xde,
            0x00, 0x00, 0x00, 0x00, 0x75, 0x1a, 0x80, 0xbe, 0xd6, 0x00, 0x00, 0x00, 0x01, 0x0f,
            0x85, 0x6b, 0x01, 0x00, 0x00, 0x83, 0xbe, 0xa8, 0x00, 0x00, 0x00, 0x00, 0x0f, 0x85,
            0x5e, 0x01, 0x00, 0x00,
        ],
    ),
    // +0xd8 and the call of the preset update
    (
        0x042243e5,
        &[
            0x80, 0xbe, 0xe9, 0x00, 0x00, 0x00, 0x00, 0x75, 0x0e, 0x83, 0xbe, 0x98, 0x00, 0x00,
            0x00, 0x00, 0x0f, 0x94, 0x86, 0xd8, 0x00, 0x00, 0x00, 0x48, 0x89, 0xf1, 0xe8, 0xfc,
            0x00, 0x00, 0x00,
        ],
    ),
    // the suppression step: +0x30, +0x38, +0xd3, +0xde, +0xa8, +0xd6, +0xd4
    (
        0x04224620,
        &[
            0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0x79, 0x30, 0x00, 0x48, 0x8b, 0x41,
            0x38, 0x0f, 0x95, 0xc2, 0x48, 0x85, 0xc0, 0x41, 0x0f, 0x95, 0xc0, 0x41, 0x20, 0xd0,
            0x41, 0x80, 0xf8, 0x01, 0x0f, 0x84, 0x85, 0x00, 0x00, 0x00, 0x31, 0xc0, 0x80, 0xb9,
            0xd3, 0x00, 0x00, 0x00, 0x00, 0x75, 0x3d, 0x80, 0xb9, 0xde, 0x00, 0x00, 0x00, 0x00,
            0x75, 0x34, 0x83, 0xb9, 0xa8, 0x00, 0x00, 0x00, 0x00, 0x0f, 0x94, 0xc2, 0x22, 0x91,
            0xd6, 0x00, 0x00, 0x00, 0x08, 0xd0, 0x3c, 0x01, 0x74, 0x1e, 0x80, 0xb9, 0xd4, 0x00,
            0x00, 0x00, 0x01, 0x74, 0x59, 0xc6, 0x81, 0xd4, 0x00, 0x00, 0x00,
        ],
    ),
    // SetViewMode
    (
        0x05711080,
        &[
            0x8b, 0x81, 0x98, 0x00, 0x00, 0x00, 0x39, 0xd0, 0x75, 0x01, 0xc3, 0x89, 0x81, 0x9c,
            0x00, 0x00, 0x00, 0x89, 0x91, 0x98, 0x00, 0x00, 0x00, 0xeb, 0xf1,
        ],
    ),
    // the preferred distance
    (
        0x006de5d0,
        &[
            0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0xe8, 0x63, 0x95, 0x66, 0x00, 0x89,
            0xc0, 0x8b, 0x84, 0x86, 0xbc, 0x00, 0x00, 0x00, 0x48, 0x83, 0xc4, 0x20, 0x5e, 0xc3,
        ],
    ),
    // the distance mode
    (
        0x05710fc0,
        &[
            0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce, 0x83, 0xfa, 0x02, 0x75, 0x22,
            0x48, 0x89,
        ],
    ),
    // the preset update
    (
        0x04224500,
        &[
            0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8a, 0x81, 0xdc, 0x00, 0x00, 0x00, 0x3c, 0x01,
            0x75, 0x09, 0xf6, 0x81,
        ],
    ),
    // PromptFired
    (
        0x0014c9a0,
        &[
            0x85, 0xc9, 0x74, 0x27, 0x89, 0xc8, 0x45, 0x31, 0xc9, 0x48, 0x8d, 0x0c, 0xc5, 0xf8,
            0xff, 0xff, 0xff, 0x4a, 0x8b, 0x04, 0x0a, 0x44, 0x39,
        ],
    ),
    // what the hooked call goes to
    (
        0x020b9640,
        &[
            0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xc6, 0x81, 0xed, 0x00, 0x00, 0x00, 0x00, 0x48,
            0x85, 0xd2,
        ],
    ),
    // the gameplay director global (+0x99fece8)
    (
        0x05073c10,
        &[0x48, 0x8b, 0x05, 0xd1, 0xb0, 0x98, 0x04, 0xc3],
    ),
    // the dominant director global (+0x98c14e8)
    (0x050ea1c0, &[0x48, 0x8b, 0x05, 0x21, 0x73, 0x7d, 0x04]),
];

/// The code of the title's prompt and of the camera blink.
const PROMPT_CHECKS: &[(usize, &[u8])] = &[
    // the camera prompt registration, the call hooked at +0x422426f
    (
        0x04224260,
        &[
            0x48, 0x8b, 0x0d, 0xb1, 0xfb, 0x78, 0x06, 0xba, 0xc2, 0x75, 0x63, 0xb3, 0x49, 0x89,
            0xd8, 0xe8, 0x0c, 0x3c, 0x1f, 0xfc,
        ],
    ),
    // RegisterPrompt
    (
        0x00417e80,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30,
            0x48, 0x8d, 0xb1, 0x88, 0x01, 0x04, 0x00, 0x48,
        ],
    ),
    // the 1P/3P prompt object: hash 0x5596a781 and its vtable
    (
        0x036ca390,
        &[
            0x56, 0x48, 0x83, 0xec, 0x20, 0x4d, 0x89, 0xc1, 0x49, 0x89, 0xd0, 0xba, 0x81, 0xa7,
            0x96, 0x55, 0x48, 0x89, 0xce, 0xe8, 0x98, 0x55, 0x4e, 0xfe, 0x48, 0x8d, 0x05, 0x91,
            0x6b, 0xdc, 0x02, 0x48, 0x89, 0x06, 0x48, 0x89, 0xf0,
        ],
    ),
    // its CanActivate, with the refusal patched at +0x36ca407
    (
        0x036ca3c0,
        &[
            0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xe8, 0x35, 0xd5, 0x97, 0x01, 0x48, 0x89, 0xc6,
            0xb8, 0xab, 0x01, 0x00, 0x00, 0x80, 0xbe, 0xd6, 0x00, 0x00, 0x00, 0x00, 0x75, 0x33,
            0x80, 0xbe, 0xd2, 0x00, 0x00, 0x00, 0x00, 0x75, 0x2a, 0xe8, 0x16, 0x25, 0x0f, 0xfd,
            0x83, 0xf8, 0x01, 0x75, 0x20, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xf1, 0x48,
            0x89, 0xfa, 0xe8, 0x41, 0xa6, 0xb5, 0x00, 0x83, 0x3f, 0x00, 0xb9, 0x63, 0x03, 0x00,
            0x00, 0xb8, 0x98, 0x01, 0x00, 0x00, 0x0f, 0x44, 0xc1, 0x48, 0x83, 0xc4, 0x28, 0x5f,
            0x5e,
        ],
    ),
    // the camera behaviour PostFX start, the call hooked at +0x4238a7d
    (
        0x04238a5e,
        &[
            0x48, 0x89, 0xf1, 0xe8, 0xca, 0xfe, 0xff, 0xff, 0x48, 0x8b, 0x46, 0x48, 0xc5, 0xf8,
            0x28, 0xd8, 0x44, 0x8b, 0x40, 0x20, 0x8b, 0x48, 0x10, 0x8b, 0x50, 0x14, 0xc6, 0x44,
            0x24, 0x20, 0x00, 0xe8, 0x7e, 0x40, 0x8f, 0xfc, 0x48, 0x8b, 0x4e, 0x48, 0xe8,
        ],
    ),
    // AnimPostFX::Start
    (
        0x00b2cb00,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83,
            0xec, 0x78, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x60, 0xc5, 0xf8, 0x28, 0xf3, 0x44, 0x89,
            0xc5, 0x89, 0xd3, 0x89, 0xcf, 0xe8, 0x2a, 0x8b, 0x78, 0xff, 0x48, 0x85, 0xc0, 0x0f,
            0x84, 0xa7, 0x02, 0x00, 0x00, 0x48,
        ],
    ),
    // its effect lookup
    (0x002b5650, &[0xe9, 0x1b, 0xa7, 0x62, 0x02]),
    // which finds nothing for hash 0
    (0x028dfd70, &[0x85, 0xc9, 0x74, 0x76]),
    // the gameplay director: +0x270 metadata, +0x190 blink hash, layer 0x11
    (
        0x0420f3f8,
        &[
            0x48, 0x8b, 0x81, 0x70, 0x02, 0x00, 0x00, 0xc5, 0xfa, 0x10, 0x1d, 0xd1, 0x7a, 0xdb,
            0x01, 0x89, 0xd3, 0x48, 0x89, 0xce, 0xba, 0x11, 0x00, 0x00, 0x00, 0x45, 0x31, 0xc0,
            0x8b, 0x80, 0x90, 0x01, 0x00, 0x00, 0xc6, 0x44, 0x24, 0x20, 0x00, 0x89, 0xc1, 0xe8,
            0xda, 0xd6, 0x91, 0xfc,
        ],
    ),
    // its switched flags +0xbf1, +0xbf2
    (
        0x0420e03d,
        &[
            0x8a, 0x91, 0xf1, 0x0b, 0x00, 0x00, 0x40, 0x20, 0xc7, 0x40, 0x20, 0xde, 0x88, 0x91,
            0xf0, 0x0b, 0x00, 0x00, 0x40, 0x88, 0xb1, 0xf1, 0x0b, 0x00, 0x00, 0x40, 0x88, 0xb9,
            0xf2, 0x0b, 0x00, 0x00,
        ],
    ),
    // its first-person byte +0xbec
    (0x00b7940e, &[0x88, 0x86, 0xec, 0x0b, 0x00, 0x00]),
];

/// The player asks for first person, for this run.
static ON: AtomicBool = AtomicBool::new(false);
/// The engine's own mode of the view, as the camera last published it.
static SEEN: AtomicU32 = AtomicU32::new(UNSEEN);
/// The title's prompt is asked for (`first_person_prompt`, read once at the start).
static PROMPT: AtomicBool = AtomicBool::new(false);
/// The title's prompt changed [`ON`] since the settings last looked.
static PROMPTED: AtomicBool = AtomicBool::new(false);
/// We put the view into first person, and owe it a way back. (Update thread only.)
static APPLIED: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);

pub fn set(on: bool) {
    PROMPTED.store(false, Release);
    ON.store(on, Release);
}

/// What the player asks for. What the engine does is [`viewing`].
pub fn on() -> bool {
    ON.load(Acquire)
}

/// Whether the engine looks through the player's eyes now: a change asked for may wait, and the title's prompt changes the view by itself.
pub fn viewing() -> bool {
    viewing_of(SEEN.load(Acquire), on())
}

fn viewing_of(seen: u32, asked: bool) -> bool {
    if seen == UNSEEN {
        asked
    } else {
        seen == FIRST_PERSON
    }
}

/// The camera published a frame with this mode of the view.
pub(super) fn saw(mode: u32) {
    SEEN.store(mode, Release);
}

/// (A test's prompt changes the view.)
#[cfg(test)]
pub(crate) fn prompted(on: bool) {
    ON.store(on, Release);
    PROMPTED.store(true, Release);
}

#[cfg(test)]
pub(crate) fn offered() -> bool {
    PROMPT.load(Acquire)
}

/// Whether the title's own prompt is wanted; counts at the start only.
pub fn offer(on: bool) {
    PROMPT.store(on, Release);
}

/// A change made by the title's prompt that the settings have not taken yet.
pub(crate) fn take_prompted() -> Option<bool> {
    PROMPTED.swap(false, AcqRel).then(on)
}

fn readable(address: usize) -> bool {
    (0x10000..0x0000_7fff_ffff_0000).contains(&address)
}

/// What a step asks of the engine.
#[derive(Clone, Copy)]
struct Engine {
    set_view_mode: unsafe fn(*mut u8, u32),
    preferred_distance: unsafe fn(*mut u8) -> u32,
    apply_distance: unsafe fn(*mut u8, u32),
    update_presets: unsafe fn(*mut u8),
}

/// What surrounds the view state in an update.
#[derive(Clone, Copy)]
struct Around {
    /// The gameplay camera is the one drawn.
    gameplay: bool,
    /// The title's own 1P/3P prompt was used.
    prompt: bool,
}

/// One update of the view state, at the place of the title's own 1P toggle. `asked` is what the player wants, `applied` whether we put the view
/// into first person. Returns what the title's prompt, which the title handles right after this, changes `asked` to.
///
/// # Safety
/// `view` is a live view state of this build, on the thread that updates it.
unsafe fn step(
    view: *mut u8,
    around: Around,
    asked: bool,
    applied: &mut bool,
    engine: Engine,
) -> Option<bool> {
    // SAFETY: by contract; the offsets are those of the compared code.
    unsafe {
        let byte = |at: usize| view.add(at).read();
        let mode = view.add(MODE_AT).cast::<u32>().read_unaligned();
        let director_override = byte(DIRECTOR_OVERRIDE_AT) != 0;
        // The title's own guards of an entry.
        let refused = byte(SUPPRESS_FRAME_AT) != 0
            || byte(PED_FORBIDS_FP_AT) != 0
            || (byte(OVERRIDE_ACTIVE_AT) == 1
                && view.add(OVERRIDE_TARGET_AT).cast::<u32>().read_unaligned() == THIRD_PERSON);

        if around.prompt {
            if director_override {
                return None;
            }
            let into = mode == THIRD_PERSON;
            if into && refused {
                return None;
            }
            *applied = into;
            return Some(into);
        }

        if asked {
            let owner = view.add(SUPPRESS_OWNER_AT).cast::<usize>().read_unaligned();
            let flag = view
                .add(SUPPRESS_FLAG_PTR_AT)
                .cast::<usize>()
                .read_unaligned();
            let held_off = owner != 0 && readable(flag) && (flag as *const u8).read() != 0;
            // (+0xd4: the title dropped the view itself and brings it back.)
            let blocked = refused || held_off || director_override || byte(SUSPENDED_FP_AT) != 0;
            if around.gameplay && !blocked && (!*applied || mode == THIRD_PERSON) {
                (engine.set_view_mode)(view, FIRST_PERSON);
                view.add(USER_TOGGLED_AT).write(1);
                view.add(PREF_TP_AT).write(0);
                (engine.update_presets)(view);
                *applied = true;
            }
            return None;
        }

        if !*applied {
            return None;
        }
        // The title must not bring back what is being given up, also while the change waits.
        view.add(SUSPENDED_FP_AT).write(0);
        if !around.gameplay || director_override {
            return None;
        }
        *applied = false;
        (engine.set_view_mode)(view, THIRD_PERSON);
        if byte(USE_PREF_DISTANCE_AT) != 0 {
            let distance = (engine.preferred_distance)(view);
            (engine.apply_distance)(
                view,
                if distance == 0 {
                    DEFAULT_DISTANCE
                } else {
                    distance
                },
            );
        }
        view.add(USER_TOGGLED_AT).write(1);
        view.add(PREF_TP_AT).write(1);
        (engine.update_presets)(view);
        None
    }
}

fn base() -> usize {
    BASE.load(Acquire)
}

unsafe fn title_set_view_mode(view: *mut u8, mode: u32) {
    // SAFETY: the compared `SetViewMode(view_state *, u32)`, on the update thread.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(*mut u8, u32)>(base() + SET_VIEW_MODE)(
            view, mode,
        )
    };
}

unsafe fn title_preferred_distance(view: *mut u8) -> u32 {
    // SAFETY: the compared function of the view state, on the update thread.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(*mut u8) -> u32>(
            base() + PREFERRED_DISTANCE,
        )(view)
    }
}

unsafe fn title_apply_distance(view: *mut u8, distance: u32) {
    // SAFETY: the compared function of the view state, on the update thread; the title passes 1 third.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(*mut u8, u32, u32)>(base() + APPLY_DISTANCE)(
            view, distance, 1,
        )
    };
}

unsafe fn title_update_presets(view: *mut u8) {
    // SAFETY: the compared function of the view state, on the update thread.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(*mut u8)>(base() + UPDATE_PRESETS)(view)
    };
}

const TITLE: Engine = Engine {
    set_view_mode: title_set_view_mode,
    preferred_distance: title_preferred_distance,
    apply_distance: title_apply_distance,
    update_presets: title_update_presets,
};

/// # Safety
/// On the update thread, with the compared title mapped.
unsafe fn around() -> Around {
    let base = base();
    // SAFETY: by contract; the globals and the prompt manager are those of the compared code.
    unsafe {
        let gameplay = ((base + GAMEPLAY_DIRECTOR) as *const usize).read();
        let dominant = ((base + DOMINANT_DIRECTOR) as *const usize).read();
        let manager = ((base + PROMPT_MANAGER) as *const usize).read();
        let prompt = readable(manager) && {
            let count = ((manager + FIRED_COUNT_AT) as *const u32).read_unaligned();
            let list = ((manager + FIRED_LIST_AT) as *const usize).read_unaligned();
            let fired = std::mem::transmute::<usize, extern "system" fn(u32, usize, u32) -> u8>(
                base + PROMPT_FIRED,
            );
            count != 0 && readable(list) && fired(count, list, PROMPT_HASH) != 0
        };
        Around {
            gameplay: gameplay != 0 && dominant == gameplay,
            prompt,
        }
    }
}

/// In place of the call right before the title's 1P toggle.
extern "system" fn updating(view: usize, ped: usize) {
    // SAFETY: what the title called here, with its arguments.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(usize, usize)>(base() + PRE_TOGGLE)(
            view, ped,
        )
    };
    let _ = std::panic::catch_unwind(|| {
        if !readable(view) {
            return;
        }
        let mut applied = APPLIED.load(Relaxed);
        // SAFETY: the title's live view state, on its update thread.
        if let Some(now) = unsafe { step(view as *mut u8, around(), on(), &mut applied, TITLE) } {
            ON.store(now, Release);
            PROMPTED.store(true, Release);
        }
        if APPLIED.swap(applied, Relaxed) != applied {
            tracing::info!(
                "first-person view: {}",
                if applied { "entered" } else { "left" }
            );
        }
        // (While the settings are busy it waits for the next update.)
        if PROMPTED.load(Acquire) {
            crate::settings::follow_first_person();
        }
    });
}

/// The prompt to register beside the one the title registers with `hash`.
fn prompt_beside(manager: usize, hash: u32, context: usize) -> Option<u32> {
    (readable(manager) && readable(context) && hash != PROMPT_HASH).then_some(PROMPT_HASH)
}

/// In place of the title's registration of its camera prompt. (Only put in when the prompt is wanted.)
extern "system" fn registering(manager: usize, hash: u32, context: usize) {
    // SAFETY: `RegisterPrompt(manager, hash, context)`, as the title calls it here; nothing reads what it returns.
    let register = unsafe {
        std::mem::transmute::<usize, extern "system" fn(usize, u32, usize)>(base() + REGISTER)
    };
    if let Some(ours) = prompt_beside(manager, hash, context) {
        register(manager, ours, context);
    }
    register(manager, hash, context);
}

/// Whether a PostFX start is the camera's transition blink, repeated while first person is already there.
fn repeated_blink(
    layer: u32,
    hash: u32,
    blink: u32,
    gameplay: bool,
    fp: bool,
    to_tp: bool,
    to_fp: bool,
) -> bool {
    layer == BLINK_LAYER && blink != 0 && hash == blink && gameplay && fp && !to_tp && !to_fp
}

unsafe extern "C" fn blinking(regs: *mut Regs) {
    // SAFETY: the saved registers; ecx is the effect's hash, edx the layer.
    let regs = unsafe { &mut *regs };
    if regs.rdx as u32 != BLINK_LAYER {
        return;
    }
    let base = base();
    // SAFETY: the gameplay director's global, its metadata and its flags, as the compared code reads them.
    let repeated = unsafe {
        let gameplay = ((base + GAMEPLAY_DIRECTOR) as *const usize).read();
        if !readable(gameplay) {
            return;
        }
        let meta = ((gameplay + META_AT) as *const usize).read_unaligned();
        if !readable(meta) {
            return;
        }
        let flag = |at| ((gameplay + at) as *const u8).read() != 0;
        repeated_blink(
            regs.rdx as u32,
            regs.rcx as u32,
            ((meta + META_BLINK_AT) as *const u32).read_unaligned(),
            gameplay == ((base + DOMINANT_DIRECTOR) as *const usize).read(),
            flag(FP_ACTIVE_AT),
            flag(SWITCHED_TO_TP_AT),
            flag(SWITCHED_TO_FP_AT),
        )
    };
    if repeated {
        // The title finds no effect for hash 0 and returns at once.
        regs.rcx = 0;
    }
}

/// The first place where the code `read` gives is not the expected one.
fn differs<'a>(
    checks: &[(usize, &[u8])],
    read: impl Fn(usize, usize) -> Option<&'a [u8]>,
) -> Option<usize> {
    checks
        .iter()
        .find(|&&(rva, expected)| read(rva, expected.len()) != Some(expected))
        .map(|&(rva, _)| rva)
}

/// # Safety
/// Every place of `checks` is mapped at `base`.
unsafe fn compare(base: usize, checks: &[(usize, &[u8])]) -> Result<(), String> {
    // SAFETY: by contract.
    let found = differs(checks, |rva, len| {
        Some(unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) })
    });
    found.map_or(Ok(()), |rva| Err(format!("other code at +{rva:#x}")))
}

fn call_bytes(site: usize, target: usize) -> [u8; 5] {
    let [a, b, c, d] = (target.wrapping_sub(site + 5) as u32).to_le_bytes();
    [0xe8, a, b, c, d]
}

/// # Safety
/// See [`super::install`].
unsafe fn install_transitions(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the hash pins the places to mapped title code.
    unsafe {
        compare(base, TRANSITION_CHECKS)?;
        BASE.store(base, Release);
        larp_loader::call_site(
            base + PRE_TOGGLE_CALL,
            &call_bytes(PRE_TOGGLE_CALL, PRE_TOGGLE),
            updating as *const () as usize,
        )
        .map_err(|e| format!("+{PRE_TOGGLE_CALL:#x}: {e}"))
    }
}

/// # Safety
/// As [`install_transitions`], which has succeeded.
unsafe fn install_prompt(base: usize) -> Result<(), String> {
    // SAFETY: by contract; all places are compared before the first is changed.
    unsafe {
        compare(base, PROMPT_CHECKS)?;
        larp_loader::call_site(
            base + REGISTER_CALL,
            &call_bytes(REGISTER_CALL, REGISTER),
            registering as *const () as usize,
        )
        .map_err(|e| format!("+{REGISTER_CALL:#x}: {e}"))?;
        // (Unlocked only once it can be registered.)
        callhook::patch_bytes(base + ALLOW, &ALLOW_OLD, &ALLOW_NEW)
            .map_err(|e| format!("+{ALLOW:#x}: {e}"))?;
        callhook::redirect_call(base + BLINK_CALL, base + BLINK_START, blinking)
            .map_err(|e| format!("+{BLINK_CALL:#x}: {e}"))
    }
}

/// # Safety
/// See [`super::install`]; the settings are loaded.
pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
    // SAFETY: by contract.
    if let Err(why) = unsafe { install_transitions(base) } {
        tracing::warn!(
            "first-person view: {why}; the mode is held from the camera selector instead, and the title's prompt is left out"
        );
        // SAFETY: by contract.
        return unsafe { held::install(base, hooks) };
    }
    if PROMPT.load(Acquire) {
        // SAFETY: by contract.
        match unsafe { install_prompt(base) } {
            Ok(()) => tracing::info!("first-person view: the title's 1P/3P prompt is offered"),
            Err(why) => {
                tracing::warn!("first-person view: the title's 1P/3P prompt is not offered: {why}")
            }
        }
    }
    Ok(())
}

/// The way of before, for code the change of view does not fit: the engine chooses its camera anew every frame, and one of the choices is made when
/// the mode of the view is 2. While the setting is on the mode is held at 2 from right before that choice.
mod held {
    use super::*;

    /// The mode is held, and what the engine's was.
    static HELD: AtomicBool = AtomicBool::new(false);
    static ENGINES: AtomicU32 = AtomicU32::new(0);
    /// The engine's choice of the camera; its function that says where the state of the view is; where in that the mode is.
    static CHOICE: AtomicUsize = AtomicUsize::new(0);
    static STATE: AtomicUsize = AtomicUsize::new(0);
    static AT: AtomicUsize = AtomicUsize::new(0);

    /// # Safety
    /// `mode` is the engine's mode of the view, on the thread that chooses the camera.
    pub(super) unsafe fn hold(mode: *mut u32, on: bool) {
        // SAFETY: by contract.
        let now = unsafe { mode.read_unaligned() };
        let then = if on {
            if !HELD.swap(true, Relaxed) {
                // The engine may already be looking through the eyes when we take over.
                ENGINES.store(if now == FIRST_PERSON { 0 } else { now }, Relaxed);
            }
            if now == FIRST_PERSON {
                return;
            }
            FIRST_PERSON
        } else if HELD.swap(false, Relaxed) {
            // (A stale saved mode must not put us back into first person.)
            Some(ENGINES.load(Relaxed))
                .filter(|&back| back != FIRST_PERSON)
                .unwrap_or(THIRD_PERSON)
        } else {
            return;
        };
        // SAFETY: by contract.
        unsafe { mode.write_unaligned(then) };
    }

    extern "C" fn choosing() {
        // SAFETY: the engine's own function, without arguments, on the thread it is for; what it gives is alive or nothing.
        unsafe {
            let state =
                std::mem::transmute::<usize, extern "C" fn() -> usize>(STATE.load(Acquire))();
            if state != 0 {
                hold((state + AT.load(Acquire)) as *mut u32, super::on());
            }
        }
    }

    /// In place of the engine's choice, of whose arguments nothing is known: everything a caller may pass something in is kept.
    #[unsafe(naked)]
    extern "C" fn choice() {
        core::arch::naked_asm!(
            "pushfq",
            "push rax",
            "push rcx",
            "push rdx",
            "push r8",
            "push r9",
            "push r10",
            "push r11",
            "sub rsp, 0x88",
            "movups [rsp + 0x20], xmm0",
            "movups [rsp + 0x30], xmm1",
            "movups [rsp + 0x40], xmm2",
            "movups [rsp + 0x50], xmm3",
            "movups [rsp + 0x60], xmm4",
            "movups [rsp + 0x70], xmm5",
            "call {choosing}",
            "movups xmm0, [rsp + 0x20]",
            "movups xmm1, [rsp + 0x30]",
            "movups xmm2, [rsp + 0x40]",
            "movups xmm3, [rsp + 0x50]",
            "movups xmm4, [rsp + 0x60]",
            "movups xmm5, [rsp + 0x70]",
            "add rsp, 0x88",
            "pop r11",
            "pop r10",
            "pop r9",
            "pop r8",
            "pop rdx",
            "pop rcx",
            "pop rax",
            "popfq",
            "jmp qword ptr [rip + {engines}]",
            choosing = sym choosing,
            engines = sym CHOICE,
        )
    }

    /// # Safety
    /// See [`super::super::install`].
    pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
        const WHAT: &str = "the choice of the camera";
        let p = crate::engine::known(hooks.first_person.as_ref(), WHAT)?;
        STATE.store(base + p.view_state, Release);
        AT.store(p.view_mode_at, Release);
        // SAFETY: by contract; the hook keeps the function's registers and stack.
        unsafe {
            crate::engine::before(base, &p.select, choice as *const () as usize, &CHOICE, WHAT)
        }
    }
}

#[cfg(test)]
mod tests;
