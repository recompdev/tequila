//! (After the tests of Darner's `engine/first_person.rs`, GPL-3.0-or-later.)
use std::cell::RefCell;

use super::*;

#[derive(Debug, PartialEq)]
enum Call {
    Mode(u32),
    Distance(u32),
    Presets,
}

thread_local!(static CALLS: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) });

fn called(call: Call) {
    CALLS.with_borrow_mut(|c| c.push(call));
}

/// The saved distance lies at +0xbc.
const TEST: Engine = Engine {
    set_view_mode: |view, mode| {
        called(Call::Mode(mode));
        // SAFETY: the test's own view state.
        unsafe { view.add(MODE_AT).cast::<u32>().write_unaligned(mode) };
    },
    // SAFETY: as above.
    preferred_distance: |view| unsafe { view.add(0xbc).cast::<u32>().read_unaligned() },
    apply_distance: |_, distance| called(Call::Distance(distance)),
    update_presets: |_| called(Call::Presets),
};

struct View {
    bytes: [u8; 0x100],
    applied: bool,
}

impl View {
    fn new() -> Self {
        let mut view = View {
            bytes: [0; 0x100],
            applied: false,
        };
        view.word(OVERRIDE_TARGET_AT, u32::MAX);
        view.word(0xbc, 3);
        view.bytes[PREF_TP_AT] = 1;
        view.bytes[USE_PREF_DISTANCE_AT] = 1;
        view
    }

    fn word(&mut self, at: usize, value: u32) {
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn long(&mut self, at: usize, value: usize) {
        self.bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn mode(&self) -> u32 {
        u32::from_le_bytes(self.bytes[MODE_AT..MODE_AT + 4].try_into().unwrap())
    }

    /// One update: what the prompt asks, and the calls made.
    fn update(&mut self, asked: bool, gameplay: bool, prompt: bool) -> (Option<bool>, Vec<Call>) {
        CALLS.with_borrow_mut(Vec::clear);
        // SAFETY: a view state of the test's own.
        let out = unsafe {
            step(
                self.bytes.as_mut_ptr(),
                Around { gameplay, prompt },
                asked,
                &mut self.applied,
                TEST,
            )
        };
        (out, CALLS.take())
    }
}

#[test]
fn the_change_is_made_once() {
    let mut view = View::new();
    assert_eq!(
        view.update(false, true, false),
        (None, vec![]),
        "off: untouched"
    );
    assert_eq!(
        view.update(true, true, false),
        (None, vec![Call::Mode(2), Call::Presets])
    );
    assert_eq!(
        (view.bytes[USER_TOGGLED_AT], view.bytes[PREF_TP_AT]),
        (1, 0)
    );
    for _ in 0..3 {
        assert_eq!(
            view.update(true, true, false).1,
            [],
            "not forced again every update"
        );
    }
    assert_eq!(
        view.update(false, true, false).1,
        [Call::Mode(0), Call::Distance(3), Call::Presets]
    );
    assert_eq!(
        (view.mode(), view.bytes[PREF_TP_AT], view.applied),
        (0, 1, false)
    );
    assert_eq!(view.update(false, true, false).1, []);
}

#[test]
fn a_view_the_title_reset_is_entered_again() {
    let mut view = View::new();
    view.update(true, true, false);
    view.word(MODE_AT, THIRD_PERSON);
    assert_eq!(
        view.update(true, true, false).1,
        [Call::Mode(2), Call::Presets]
    );
}

#[test]
fn cutscenes_and_scripted_cameras_put_both_changes_off() {
    let mut view = View::new();
    for _ in 0..3 {
        assert_eq!(view.update(true, false, false).1, []);
    }
    assert_eq!((view.mode(), view.applied), (0, false));
    view.update(true, true, false);
    assert_eq!(view.mode(), 2);
    // Turned off during a cutscene: it stays until the gameplay camera is back, and the title is not to restore it.
    view.bytes[SUSPENDED_FP_AT] = 1;
    assert_eq!(view.update(false, false, false).1, []);
    assert_eq!(
        (view.mode(), view.applied, view.bytes[SUSPENDED_FP_AT]),
        (2, true, 0)
    );
    view.bytes[DIRECTOR_OVERRIDE_AT] = 1;
    assert_eq!(view.update(false, true, false).1, []);
    view.bytes[DIRECTOR_OVERRIDE_AT] = 0;
    view.update(false, true, false);
    assert_eq!((view.mode(), view.applied), (0, false));
}

#[test]
fn every_suppression_flag_holds_an_entry_back() {
    let held = 1u8;
    let flags: [(&str, &dyn Fn(&mut View)); 6] = [
        ("this frame", &|v| v.bytes[SUPPRESS_FRAME_AT] = 1),
        ("the ped", &|v| v.bytes[PED_FORBIDS_FP_AT] = 1),
        ("an override to third person", &|v| {
            v.bytes[OVERRIDE_ACTIVE_AT] = 1;
            v.word(OVERRIDE_TARGET_AT, THIRD_PERSON);
        }),
        ("dropped by the title", &|v| v.bytes[SUSPENDED_FP_AT] = 1),
        ("a director", &|v| v.bytes[DIRECTOR_OVERRIDE_AT] = 1),
        ("an outside flag", &|v| {
            v.long(SUPPRESS_OWNER_AT, 0x1_0000);
            v.long(SUPPRESS_FLAG_PTR_AT, std::ptr::from_ref(&held) as usize);
        }),
    ];
    for (what, set) in flags {
        let mut view = View::new();
        set(&mut view);
        assert_eq!(view.update(true, true, false).1, [], "{what}");
        assert_eq!((view.mode(), view.applied), (0, false), "{what}");
    }
    // An override towards first person holds nothing back, and a flag without an owner counts for nothing.
    let mut view = View::new();
    view.bytes[OVERRIDE_ACTIVE_AT] = 1;
    view.word(OVERRIDE_TARGET_AT, FIRST_PERSON);
    view.long(SUPPRESS_FLAG_PTR_AT, std::ptr::from_ref(&held) as usize);
    view.update(true, true, false);
    assert_eq!(view.mode(), 2);
}

#[test]
fn without_the_saved_distance_and_with_none_saved() {
    for (used, saved, applied) in [(1, 0, Some(DEFAULT_DISTANCE)), (0, 3, None)] {
        let mut view = View::new();
        view.bytes[USE_PREF_DISTANCE_AT] = used;
        view.word(0xbc, saved);
        view.update(true, true, false);
        let calls = view.update(false, true, false).1;
        let distance = calls.iter().find_map(|c| {
            if let Call::Distance(d) = c {
                Some(*d)
            } else {
                None
            }
        });
        assert_eq!(distance, applied);
    }
}

#[test]
fn the_prompt_changes_what_is_asked_under_the_titles_own_guards() {
    let mut view = View::new();
    // In: the title itself sets the mode after this.
    assert_eq!(view.update(false, true, true), (Some(true), vec![]));
    assert!(view.applied);
    view.word(MODE_AT, FIRST_PERSON);
    assert_eq!(view.update(true, true, true), (Some(false), vec![]));
    assert!(!view.applied);
    view.word(MODE_AT, THIRD_PERSON);
    for at in [SUPPRESS_FRAME_AT, PED_FORBIDS_FP_AT, DIRECTOR_OVERRIDE_AT] {
        view.bytes[at] = 1;
        assert_eq!(view.update(false, true, true), (None, vec![]), "+{at:#x}");
        view.bytes[at] = 0;
    }
    view.bytes[OVERRIDE_ACTIVE_AT] = 1;
    view.word(OVERRIDE_TARGET_AT, THIRD_PERSON);
    assert_eq!(view.update(false, true, true), (None, vec![]));
}

#[test]
fn the_prompt_is_registered_once_and_only_beside_another() {
    assert_eq!(
        prompt_beside(0x10_0000, 0xb363_75c2, 0x20_0000),
        Some(PROMPT_HASH)
    );
    assert_eq!(prompt_beside(0x10_0000, PROMPT_HASH, 0x20_0000), None);
    assert_eq!(prompt_beside(0, 0xb363_75c2, 0x20_0000), None);
    assert_eq!(prompt_beside(0x10_0000, 0xb363_75c2, 0), None);
}

#[test]
fn the_prompt_is_off_unless_asked_for() {
    let def = larp_game::settings::SETTINGS
        .iter()
        .find(|s| s.key == "first_person_prompt")
        .unwrap();
    assert_eq!(def.target.layer_default(), Some("off"));
    assert!(
        matches!(def.when, larp_game::settings::When::Start(_)),
        "its code is put in at the start only"
    );
    let first = larp_game::settings::SETTINGS
        .iter()
        .find(|s| s.key == "first_person")
        .unwrap();
    assert_eq!(first.target.layer_default(), Some("off"));
}

#[test]
fn what_the_engine_does_counts_over_what_is_asked() {
    for asked in [false, true] {
        assert_eq!(viewing_of(UNSEEN, asked), asked, "nothing seen yet");
        assert!(
            viewing_of(FIRST_PERSON, asked),
            "the prompt, or a change back that waits"
        );
        for other in [THIRD_PERSON, 1, 3] {
            assert!(!viewing_of(other, asked), "a change that waits");
        }
    }
}

#[test]
fn only_the_camera_blink_repeated_in_first_person_is_left_out() {
    const BLINK: u32 = 0xb3bb_5c45;
    assert!(repeated_blink(
        BLINK_LAYER,
        BLINK,
        BLINK,
        true,
        true,
        false,
        false
    ));
    assert!(
        !repeated_blink(BLINK_LAYER, BLINK, BLINK, true, false, false, false),
        "third person"
    );
    assert!(
        !repeated_blink(BLINK_LAYER, BLINK, BLINK, true, true, true, false),
        "switching out"
    );
    assert!(
        !repeated_blink(BLINK_LAYER, BLINK, BLINK, true, true, false, true),
        "switching in"
    );
    assert!(
        !repeated_blink(BLINK_LAYER, BLINK, BLINK, false, true, false, false),
        "another camera"
    );
    assert!(
        !repeated_blink(BLINK_LAYER, 1, BLINK, true, true, false, false),
        "another effect"
    );
    assert!(
        !repeated_blink(0x0c, BLINK, BLINK, true, true, false, false),
        "another layer"
    );
    assert!(!repeated_blink(BLINK_LAYER, 0, 0, true, true, false, false));
}

#[test]
fn one_wrong_or_missing_byte_fails_the_whole_group() {
    let checks: &[(usize, &[u8])] = &[(0, &[1, 2]), (4, &[3, 4])];
    let image = [1u8, 2, 0, 0, 3, 4];
    let read = |image: &'static [u8]| move |rva: usize, len: usize| image.get(rva..rva + len);
    assert_eq!(differs(checks, read(&[1, 2, 0, 0, 3, 4])), None);
    assert_eq!(differs(checks, read(&[1, 2, 0, 0, 3, 5])), Some(4));
    assert_eq!(differs(checks, read(&[9, 2, 0, 0, 3, 4])), Some(0));
    assert_eq!(
        differs(checks, |rva, len| image.get(..5)?.get(rva..rva + len)),
        Some(4),
        "cut short"
    );
}

#[test]
fn the_hooked_calls_and_the_patch_stand_in_the_compared_code() {
    let at = |checks: &[(usize, &'static [u8])], rva: usize| {
        checks
            .iter()
            .find_map(|&(from, bytes)| bytes.get(rva.checked_sub(from)?..rva - from + 5))
            .unwrap()
    };
    assert_eq!(
        at(TRANSITION_CHECKS, PRE_TOGGLE_CALL),
        call_bytes(PRE_TOGGLE_CALL, PRE_TOGGLE)
    );
    assert_eq!(
        at(PROMPT_CHECKS, REGISTER_CALL),
        call_bytes(REGISTER_CALL, REGISTER)
    );
    assert_eq!(
        at(PROMPT_CHECKS, BLINK_CALL),
        call_bytes(BLINK_CALL, BLINK_START)
    );
    assert_eq!(at(PROMPT_CHECKS, ALLOW), ALLOW_OLD);
}

/// `TQ_TEST_GAME_EXE` names the program of build 1.0.2.1, which is only read.
#[test]
#[ignore = "needs the game's program"]
fn every_compared_place_is_in_the_games_program() {
    let file = std::fs::read(std::env::var("TQ_TEST_GAME_EXE").expect("TQ_TEST_GAME_EXE")).unwrap();
    let word = |at: usize| usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()));
    let long = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let pe = long(0x3c);
    let sections = pe + 24 + word(pe + 20);
    let read = |rva: usize, len: usize| {
        (0..word(pe + 6)).map(|n| sections + 40 * n).find_map(|s| {
            let within = rva
                .checked_sub(long(s + 12))
                .filter(|&w| w + len <= long(s + 16))?;
            file.get(long(s + 20) + within..long(s + 20) + within + len)
        })
    };
    assert_eq!(differs(TRANSITION_CHECKS, read), None);
    assert_eq!(differs(PROMPT_CHECKS, read), None);
}

#[test]
fn the_held_mode_of_before_is_given_back() {
    for (start, back) in [(1, 1), (FIRST_PERSON, 0)] {
        let mut mode = start;
        let mut choose = |on| {
            // SAFETY: a number of the test's.
            unsafe { held::hold(&mut mode, on) };
            mode
        };
        assert_eq!(choose(false), start);
        assert_eq!([choose(true), choose(true)], [2, 2]);
        assert_eq!([choose(false), choose(false)], [back, back]);
    }
}
