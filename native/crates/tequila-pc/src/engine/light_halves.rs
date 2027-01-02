//! The lighting's recording job in two, which two threads record at the same time, where [`super::split`] does not cut it: with the title's own five
//! recording threads, with threads that have no async contexts to lend, and on adapters without memory of their own. `LARP_PC_LIGHT_HALVES`:
//!
//! * not set: the cut [`BY_ITSELF`], unless `LARP_LIGHTING_SPLIT` is off or the last such run crashed ([`guard`]).
//! * `0`: the job stays whole. `1`, `2`, `3`: that very cut, whatever happened before.
//!
//! [`super::split`] always goes first: where its order of jobs is in place nothing is changed here, whatever the switch says. Path tracing too: its own
//! calls stand in the lighting's job, and that job stays whole then ([`PATH_TRACING`]).
//!
//! The engine records all of a frame's light in one job, one function of some 150 steps in a row. On a PC it is the last job done in nearly every frame. The
//! steps need each other's results, but on the card, which runs the jobs' lists in the frame's order, whoever recorded them and when.
//!
//! So the job is queued twice, one right behind the other, and the engine itself gives each a thread, a context, a list and a place in the frame's order. Both
//! threads go through the whole function. The first leaves it at the cut. The second does all in front of the cut that is for its own thread and context (its
//! view, the tables it binds, the states it wants textures in) and passes over the steps there that give the card work: those are in the first one's list.
//!
//! There are three cuts ([`Plan`]):
//!
//! * `1`, [`EARLY`]: where pass 0x45 begins. The steps in front of it leave the processor's side two things that some behind it ask for. One is a shared table:
//!   the second waits until the first is past that, some microseconds. The other are the states to draw with ([`Also::States`]). The second half has most of
//!   the work.
//! * `2`, [`LATER`]: behind the mirrors, in front of the reflections' light. There the steps do lean on each other on the processor's side too, and [`Also`]
//!   says what is done about each of these places.
//! * `3`, [`HALFWAY`]: among the hits of the rays. The second half stands once, right in front of the cut, until the first has said that its pictures are there,
//!   and has that much less to do. Most of `2`'s goes for it too, and it binds a few pictures again that steps in front of the cut leave to those behind it
//!   ([`Also::Reads`]). Where the program's code is another one than this counts on, `1` is taken.
//!
//! One thing the two would share is the job's view, and the job changes it as it goes: a step sets its matrix for a draw and puts it back, others take its
//! jitter away, and whoever makes it the current one first hands over the planes it is cut at and notes that this is done, for his own context alone. So each
//! half has a copy of the view ([`a_view`]), and the engine's own stays as the frame made it.
//!
//! Which of the two halves a thread takes when is [`super::order`]'s: never the second before the first. So the second can wait for the first ([`waits`]): that one
//! is on a thread already, and waits itself for no job but those in front of it.
//!
//! From **Xiaohu** v4.2.3 to v4.3.0 (larpxiaohu/xiaohu-launcher, `engine/light_halves.rs`, GPL-3.0-or-later), which has the way itself (queue it twice, pass
//! over the calls) and the first two places from others. Tequila's own: that it gives way to `split.rs` and to path tracing, that table 4 is passed over at
//! its two calls and not where tables are bound, the way back where a place cannot be changed, and the guard.
use std::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{WaitOnAddress, WakeByAddressSingle};

use super::patch_pair::SavedPatch;

const SWITCH: &str = "LARP_PC_LIGHT_HALVES";
/// The cut (`1`, `2` or `3`) where nobody chose.
const BY_ITSELF: usize = 3;
const _: () = assert!(1 <= BY_ITSELF && BY_ITSELF <= PLANS.len());

/// The call that queues the job, and the function it is to.
const QUEUES: (usize, usize) = (0x200_E038, 0x4FF_02E0);
/// The job's function: a jump to its code.
const JOB: (usize, usize) = (0x15B_4AA0, 0x15B_4AB0);
/// Where its code puts back what it changed for its thread, and returns: the first call there. It needs its place on the stack for that, and nothing else.
const ENDS: (usize, usize) = (0x15B_6D84, 0x202_D380);
/// The first of the job's calls that path tracing makes its own ([`super::pt`]), as the engine has it. Its passes hand things on from one of these calls to the
/// next on one thread, so a job with them is not cut.
const PATH_TRACING: (usize, usize) = (0x15B_5826, 0x35D_9A60);

/// How the job is cut.
struct Plan {
    /// Calls in the job, in its order, and the functions they are to: all up to the cut that give the card work, the cut itself (the first step of the second
    /// half), and those where something is to be done besides.
    steps: &'static [(usize, usize)],
    cut: usize,
    also: &'static [(usize, Also)],
    /// Other code this counts on.
    code: &'static [Code],
}

/// Places in the program, and what is there.
type Code = &'static [(usize, &'static [u8])];

/// What is done at a step besides recording or passing over it.
#[derive(Clone, Copy, Debug)]
enum Also {
    /// The second half waits until the first is past this place.
    Behind(usize),
    /// The step leaves these bytes at this place of its thread's block, and the second half passes over it. Another job may have left others there.
    Leaves(usize, &'static [u8]),
    /// The second half binds buffers of constants which steps in front of the cut bind once, and which some behind it count on: the one of [`BINDS_ONE`], and these
    /// (where a slot's number is, and the buffer).
    Constants(&'static [(usize, usize)]),
    /// The step sets the states its thread's context draws with, and leaves them so: no depth, nothing culled. Each job begins with others (depth is tested and
    /// written, back faces are culled), and a pass that says nothing of its own draws with what it finds.
    States,
    /// Behind the last step in front of the cut that sets them. The second half gets the states that the first half's context had at the cut the last time ([`LEFT`]). Many steps in
    /// front of it set them, some behind questions; to wait for this frame's would be to wait for the whole first half.
    LeftStates,
    /// The second half binds these to be read: only steps in front of the cut bind them, and some behind it read them.
    Reads(&'static [Read]),
}

/// A slot to read from: where its number is, and what the engine binds there. Where that is not the same in every frame the second half takes what the first half's
/// context had there at the cut the last time ([`LEFT_READS`]).
#[derive(Debug)]
struct Read {
    slot: usize,
    from: &'static [Object],
}

/// What is bound to be read is the word at 0x28 of an object. Here is where the engine keeps that.
#[derive(Clone, Copy, Debug)]
enum Object {
    /// At this place.
    At(usize),
    /// In the second word of what is at this place.
    Within(usize),
}

const EARLY: Plan = Plan {
    steps: &[
        (0x15B_4B76, 0x358_DF90),
        (0x15B_4B7B, 0x356_6BE0),
        (0x15B_4C21, 0x262_26F0),
        (0x15B_4C84, 0x262_4330),
        (0x15B_4CE7, 0x35D_4C60),
        (0x15B_4CEC, 0x33A_2280),
        (0x15B_4D4A, 0x262_45E0),
        (0x15B_4D83, 0x057_36A0),
        (0x15B_4D88, 0x359_B4A0),
        (0x15B_4D8D, 0x359_BC80),
        (0x15B_4DC1, 0x4FC_6C00),
        (SAYS_ITS_PICTURES, 0x0FE_46E0),
    ],
    cut: 0x15B_4DC1,
    // (The first half's second step binds one of the shared tables that show those pictures: it is to be filled in before that is said, as in the whole job.)
    also: &[(0x15B_4D4A, Also::States), (SAYS_ITS_PICTURES, Also::Behind(0x15B_4B7B))],
    code: &[SETS_STATES],
};

/// Where the step at +0x15B4D4A (a jump, and what it leads to calls this) sets the states of [`Also::States`], one after the other.
const SETS_STATES: Code = &[
    // jmp +0x755130
    (0x262_45E0, &[0xE9, 0x4B, 0x0B, 0x13, 0xFE]),
    // movzx edx, word ptr [STATES + 2]
    (0x75_531C, &[0x0F, 0xB7, 0x15, 0xFB, 0x53, 0x44, 0x07]),
    // mov dl, byte ptr [STATES + 4]
    (0x75_5378, &[0x8A, 0x15, 0xA2, 0x53, 0x44, 0x07]),
    // movzx ecx, word ptr [STATES]
    (0x75_53AA, &[0x0F, 0xB7, 0x0D, 0x6B, 0x53, 0x44, 0x07]),
    // cmp dword ptr [rax + 0x12368], 0xFF
    (0x75_53E8, &[0x81, 0xB8, 0x68, 0x23, 1, 0, 0xFF, 0, 0, 0]),
    // cmp qword ptr [rax + 0x12360], -1
    (0x75_5481, &[0x48, 0x83, 0xB8, 0x60, 0x23, 1, 0, 0xFF]),
];
/// The functions [`bind_constants`] calls.
const BINDS: Code = &[
    // push rsi; push rdi; sub rsp, 0x28
    (BINDS_ONE, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28]),
    // movzx edx, dx; mov r9b, 1; shr edx, 2
    (WAS_BOUND, &[0x0F, 0xB7, 0xD2, 0x41, 0xB1, 1, 0xC1, 0xEA, 2]),
];
/// Where the engine itself binds [`OTHER`], and leaves the words of [`Also::Leaves`].
const LEAVES_AND_BINDS: Code = &[
    // movzx edx, word ptr [OTHER.0]
    (0x356_82F8, &[0x0F, 0xB7, 0x15, 0x91, 0x24, 0x20, 0x05]),
    // lea rax, [OTHER.1]
    (0x356_8306, &[0x48, 0x8D, 0x05, 0x43, 0x24, 0x20, 0x05]),
    // mov dword ptr [rax + 0x9A0], ecx
    (0x358_F5C3, &[0x89, 0x88, 0xA0, 0x09, 0, 0]),
    // mov byte ptr [rax + 0x9A4], 1
    (0x359_8F09, &[0xC6, 0x80, 0xA4, 0x09, 0, 0, 1]),
    // mov byte ptr [rax + 0x9A5], 0
    (0x359_8F10, &[0xC6, 0x80, 0xA5, 0x09, 0, 0, 0]),
];

/// What steps in front of the cut of [`HALFWAY`] leave to be read behind it. Found by the frame's list of a whole job beside one in two (31 December 2026): some
/// hundred programs of the rays' hits read the third one, and +0x15B64FF the last. The others of the reflections are left by the same step as that one.
const LEFT_TO_READ: &[Read] = &[
    // A buffer that +0x15B5E4C fills.
    Read { slot: 0x876_CF9E, from: &[Object::At(0x876_C6B8)] },
    // The reflections' own, by +0x15B62EB. (Each place is the first of a row by what is at +0x9A0 of the thread's block, which is nought in this job. The fourth that
    // step leaves, at +0x876EA52, is not among them: the engine has the same slot under another name, +0x840DAFE, and each step with the rays' hits puts its own there
    // before it reads it, +0x15B62F0 and the first one behind the cut too.)
    Read { slot: 0x876_EA42, from: &[Object::Within(0x876_E2D0)] },
    Read { slot: 0x876_EA56, from: &[Object::Within(0x876_E3A0)] },
    Read { slot: 0x876_EA2C, from: &[Object::Within(0x876_E250)] },
    // By +0x15B5A10; with a mirror in the picture +0x15B620C puts another one there. (Two programs of +0x15B64FF read it, by the names their registers have in the
    // title's file of programs; that step binds it itself behind a question alone.)
    Read { slot: 0x8D4_1DFC, from: &[Object::Within(0x8D4_1F80), Object::Within(0x8D4_1F90)] },
];
/// Where the engine binds them, and the function that says so.
const BINDS_TO_READ: Code = &[
    // movzx edx, dx; mov r9b, 1; shr edx, 2
    (WAS_READ, &[0x0F, 0xB7, 0xD2, 0x41, 0xB1, 1, 0xC1, 0xEA, 2]),
    // Each: movzx edx, word ptr [slot]; and mov or lea of the object's place.
    (0x358_78BC, &[0x0F, 0xB7, 0x15, 0xDB, 0x56, 0x1E, 0x05]),
    (0x358_78B5, &[0x4C, 0x8B, 0x05, 0xFC, 0x4D, 0x1E, 0x05]),
    (0x359_543E, &[0x0F, 0xB7, 0x15, 0xFD, 0x95, 0x1D, 0x05]),
    (0x359_544C, &[0x48, 0x8D, 0x0D, 0x7D, 0x8E, 0x1D, 0x05]),
    (0x359_4B41, &[0x0F, 0xB7, 0x15, 0x0E, 0x9F, 0x1D, 0x05]),
    (0x359_4B4D, &[0x48, 0x8D, 0x0D, 0x4C, 0x98, 0x1D, 0x05]),
    (0x359_4B9F, &[0x0F, 0xB7, 0x15, 0x86, 0x9E, 0x1D, 0x05]),
    (0x359_4BAB, &[0x48, 0x8D, 0x0D, 0x9E, 0x96, 0x1D, 0x05]),
    (0x35D_6DE2, &[0x0F, 0xB7, 0x15, 0x13, 0xB0, 0x76, 0x05]),
    (0x35D_6DD7, &[0x48, 0x8B, 0x05, 0xA2, 0xB1, 0x76, 0x05]),
    (0x557_B45A, &[0x0F, 0xB7, 0x15, 0x9B, 0x69, 0x7C, 0x03]),
    (0x557_B466, &[0x48, 0x8B, 0x05, 0x23, 0x6B, 0x7C, 0x03]),
];

/// Pass 0x45, which says for the rest of the frame (+0x9DD8F64) that two pictures of its own are there to be bound. Whoever is the first of a frame to bind one of
/// the engine's shared tables that show them fills it in for everybody, and leaves them out as long as this is not said. (0x52D22E0 binds such a table.)
const SAYS_ITS_PICTURES: usize = 0x15B_4E8A;
/// The second of the two steps that begin the reflections.
const REFLECTIONS_BEGIN: usize = 0x15B_5728;
/// The last step in front of [`BINDS_THE_FOURTH`].
const BEFORE_THE_FOURTH: usize = 0x15B_5758;
/// The job's own first bind of shared table 4, which both halves come to (a step of [`HALFWAY`]'s alone). Where a table's own function leaves a slot out, the table gets what
/// the context has there that binds it first in a frame, and the second half's has next to nothing yet. By here the first half has bound tables 0x2B, 0x2E and
/// 0x2F too, which steps behind the cut show.
const BINDS_THE_FOURTH: usize = 0x15B_5787;
/// The function that binds a shared table, `(context, table)`. The job has two such calls for table 4, both in front of the cut of [`HALFWAY`], and nothing else
/// that both halves call there binds that one. Only steps of the first half show it. Whoever binds a table first fills it in for all, and the second half would
/// do so with next to nothing in its context: so these two are the first half's.
const BINDS_A_TABLE: usize = 0x52D_22E0;
const BINDS_THE_FOURTH_AGAIN: usize = 0x15B_5E08;
/// This step reads what the one at +0x15B64FF left there in the frame before; the one at +0x15B57E3, in front of it, counts the lights that one asks for.
const READS_THE_FRAME_BEFORE: usize = 0x15B_57F2;

#[rustfmt::skip]
const LATER_STEPS: &[(usize, usize)] = &[
    (0x15B_4B76, 0x358_DF90), (0x15B_4B7B, 0x356_6BE0), (0x15B_4C21, 0x262_26F0), (0x15B_4C84, 0x262_4330), (0x15B_4CE7, 0x35D_4C60),
    (0x15B_4CEC, 0x33A_2280), (0x15B_4D4A, 0x262_45E0), (0x15B_4D83, 0x057_36A0), (0x15B_4D88, 0x359_B4A0), (0x15B_4D8D, 0x359_BC80),
    (0x15B_4E46, 0x326_DB40), (0x15B_4E7C, 0x337_5C50), (0x15B_4E8A, 0x0FE_46E0), (0x15B_4ECE, 0x337_5FD0), (0x15B_4F02, 0x1F9_0DB0),
    (0x15B_4F09, 0x35D_6320), (0x15B_4F9B, 0x110_18C0), (0x15B_5125, 0x200_A0D0), (0x15B_512A, 0x200_A2E0),
    // (This one moves a counter on, and writes it into a buffer both halves have.)
    (0x15B_5532, 0x25E_83D0),
    (0x15B_5537, 0x25E_B040), (0x15B_5546, 0x203_00A0), (0x15B_554B, 0x110_2390), (0x15B_5550, 0x358_9E60), (0x15B_5555, 0x35D_93D0),
    (0x15B_5717, 0x0AD_53A0), (0x15B_571C, 0x357_17F0), (0x15B_5723, 0x358_F5A0), (0x15B_5728, 0x359_8EF0), (0x15B_572D, 0x357_44E0),
    (0x15B_5753, 0x358_3EE0), (0x15B_5758, 0x357_1820), (0x15B_5790, 0x35C_C350), (0x15B_579C, 0x35C_C350), (0x15B_57D2, 0x0D2_6250),
    (0x15B_57DE, 0x328_4A00), (0x15B_57E3, 0x16C_8250), (0x15B_57ED, 0x107_3360), (0x15B_57F2, 0x35D_89F0), (0x15B_5826, 0x35D_9A60),
    (0x15B_582D, 0x35D_8710), (0x15B_5846, 0x35D_8710), (0x15B_587A, 0x0F6_6A80), (0x15B_587F, 0x357_64F0), (0x15B_58B8, 0x027_F8B0),
    (0x15B_58C2, 0x202_F8D0), (0x15B_58C7, 0x358_0E20), (0x15B_5951, 0x358_1760), (0x15B_5956, 0x327_9490), (0x15B_5980, 0x327_2D10),
    (0x15B_59AA, 0x327_30A0), (0x15B_59AF, 0x359_8FE0), (0x15B_59B4, 0x357_97D0), (0x15B_59B9, 0x357_C1D0), (0x15B_59F6, 0x15C_CD00),
    (0x15B_5A06, 0x357_A040), (0x15B_5A0B, 0x357_A8F0), (0x15B_5A10, 0x329_5290), (0x15B_5A48, 0x35D_80A0), (0x15B_5A7C, 0x357_A040),
    (0x15B_5A81, 0x357_A8F0), (0x15B_5A8B, 0x327_9860), (0x15B_5A95, 0x327_9D40), (0x15B_5C19, 0x357_ACB0), (0x15B_5C23, 0x357_4BF0),
    (0x15B_5C28, 0x357_C7E0), (0x15B_5C2D, 0x357_5930), (0x15B_5C32, 0x357_B990), (0x15B_5C37, 0x358_4530), (0x15B_5C6B, 0x357_CCB0),
    (0x15B_5C70, 0x357_DA80), (0x15B_5C7A, 0x358_05C0), (0x15B_5DD4, 0x358_50D0), (0x15B_5DD9, 0x358_4170), (0x15B_5E11, 0x35C_C350),
    (0x15B_5E1D, 0x35C_C350), (0x15B_5E4C, 0x358_55E0), (0x15B_5E56, 0x358_8110), (0x15B_5E5B, 0x358_86F0), (0x15B_620C, 0x25E_E950),
    (0x15B_6211, 0x25E_EA00), (0x15B_6216, 0x25E_ECD0), (0x15B_621B, 0x25E_ED00), (0x15B_62DC, 0x357_1AA0),
    (0x15B_64FF, 0x142_80C0),
];
const LATER: Plan = Plan {
    steps: LATER_STEPS,
    cut: 0x15B_62DC,
    also: &[
        // (The step at [`SAYS_ITS_PICTURES`] stands behind a question; this is the first one in any frame that comes after it.)
        (0x15B_4F02, Also::Behind(SAYS_ITS_PICTURES)),
        // Which kind of reflections a thread is at, and two words more. (Here and not at the cut: a call at +0x15B58B3 that both halves make asks for the first.)
        (0x15B_5723, Also::Leaves(0x9A0, &[0; 4])),
        (REFLECTIONS_BEGIN, Also::Leaves(0x9A4, &[1, 0])),
        // (Waited for here, for behind this step the second half binds that table itself.)
        (BEFORE_THE_FOURTH, Also::Behind(BINDS_THE_FOURTH)),
        (0x15B_62DC, Also::Constants(&[OTHER])),
        (0x15B_64FF, Also::Behind(READS_THE_FRAME_BEFORE)),
    ],
    code: &[BINDS],
};
/// The last step of the mirrors. It and the two steps that take the picture's jitter away near the job's end write six numbers of the program's own, and read them.
const MIRRORS_END: usize = 0x15B_621B;
/// The first step behind the cut of [`HALFWAY`] that binds one of the shared tables 0x2B and 0x2F, which the first half has bound first by [`BINDS_THE_FOURTH`]. (Of the
/// others table 0x2E is bound first in front of pass 0x45, and what 0x34, 0x35 and 0x1B
/// take from a context no step in front of the cut puts there, as far as the slots' names are known.)
const BINDS_WHAT_THE_FIRST_FILLS: usize = 0x15B_62FF;
/// Those of [`LATER_STEPS`], the ones up to the cut of [`HALFWAY`], and those behind it that share something with the first half, in the job's order.
const HALFWAY_STEPS: [(usize, usize); LATER_STEPS.len() + 10] = {
    const MORE: [(usize, usize); 10] = [
        (BINDS_THE_FOURTH, BINDS_A_TABLE),
        (BINDS_THE_FOURTH_AGAIN, BINDS_A_TABLE),
        (0x15B_62E1, 0x359_9560),
        (0x15B_62E6, 0x358_1FB0),
        (0x15B_62EB, 0x359_A320),
        (0x15B_62F0, 0x358_2A00),
        (0x15B_62F5, 0x357_2850),
        (BINDS_WHAT_THE_FIRST_FILLS, 0x358_3000),
        (0x15B_6C63, 0x04E_1710),
        (0x15B_6C75, 0x146_C320),
    ];
    let mut all = [(0, 0); LATER_STEPS.len() + 10];
    let (mut one, mut other) = (0, 0);
    while one + other < all.len() {
        let mine = other < MORE.len() && (one == LATER_STEPS.len() || MORE[other].0 < LATER_STEPS[one].0);
        all[one + other] = if mine { MORE[other] } else { LATER_STEPS[one] };
        if mine { other += 1 } else { one += 1 }
    }
    all
};
const HALFWAY: Plan = Plan {
    steps: &HALFWAY_STEPS,
    cut: 0x15B_62F5,
    also: &[
        (0x15B_5723, Also::Leaves(0x9A0, &[0; 4])),
        (REFLECTIONS_BEGIN, Also::Leaves(0x9A4, &[1, 0])),
        // As late as can be: in front of here the second half binds none of the tables that show those pictures but table 1, which is filled in before they are there, as
        // in the whole job, and table 4, which it leaves to the first half ([`BINDS_A_TABLE`]): no step of its own shows it.
        (0x15B_62E6, Also::Behind(SAYS_ITS_PICTURES)),
        (0x15B_62EB, Also::LeftStates),
        (0x15B_62F0, Also::Reads(LEFT_TO_READ)),
        (0x15B_62F5, Also::Constants(&[OTHER])),
        (BINDS_WHAT_THE_FIRST_FILLS, Also::Behind(BINDS_THE_FOURTH)),
        (0x15B_64FF, Also::Behind(READS_THE_FRAME_BEFORE)),
        (0x15B_6C63, Also::Behind(MIRRORS_END)),
        (0x15B_6C75, Also::Behind(MIRRORS_END)),
    ],
    code: &[SETS_STATES, BINDS, LEAVES_AND_BINDS, BINDS_TO_READ],
};

/// The call that makes the job's view the thread's current one, and the function it is to.
const VIEW: (usize, usize) = (0x15B_4B3A, 0x500_3EE0);
/// A view's bytes: so many the engine copies itself, when it makes the job's in each frame.
const VIEW_BYTES: usize = 0x730;

/// Binds the one buffer of constants: a function of the engine's that takes nothing and does nothing else.
const BINDS_ONE: usize = 0x357_4440;
/// The other one: where its slot's number is, and the buffer. No function of the engine's binds only this one, so it is done here as they do it.
const OTHER: (usize, usize) = (0x876_A790, 0x876_A750);
/// Tells a context that something else is in a slot: `(context, the slot's number, nought)`.
const WAS_BOUND: usize = 0x4DA_8E20;
/// The same for a slot to read from.
const WAS_READ: usize = 0x4D9_DCB0;
/// In a thread's block, its context; in that, what has changed, the buffers of constants, and a word for each of them.
const CONTEXT: usize = 0x12A8;
const CHANGED: usize = 0x20;
const BUFFERS: usize = 0x5540;
const BUFFER_WORDS: usize = 0x70C0;
/// In a context, what is bound to be read, and a word for each of these.
const TO_READ: usize = 0x40;
const READ_WORDS: usize = 0x6200;
/// The numbers of the three states of [`Also::States`]: how it blends (two bytes), depth and stencil (two), which faces (one).
const STATES: usize = 0x7B9_A71C;
/// In a context, which of its states are to be sent, a bit for each kind; and how far behind a state the one lies that was sent last.
const STATES_CHANGED: usize = 0x1_2520;
const SENT: usize = 0x80;

/// What `1`, `2` and `3` ask for.
const PLANS: [&Plan; 3] = [&EARLY, &LATER, &HALFWAY];

/// In the engine's record of a job: its function, and a number the function is given beside its phase. The lighting makes nothing of that, and the engine's own is
/// nought. Ours: twice the pair's number, which counts from one on, and one more for its second half.
const FUNCTION: usize = 8;
const NUMBER: usize = 0x18;
static PAIRS: AtomicU32 = AtomicU32::new(0);

/// Where the program is that is cut after each of [`PLANS`], once the job's calls are ours. (One at the most. Tests have both.)
static BASES: [AtomicUsize; PLANS.len()] = [const { AtomicUsize::new(0) }; PLANS.len()];

/// A part of the lighting's job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Half {
    First,
    Second,
}

/// Room for a view, in the steps the engine's own lies in.
#[repr(C, align(16))]
struct View(UnsafeCell<[u8; VIEW_BYTES]>);

thread_local! {
    /// What the calling thread records now, and of which pair.
    static NOW: Cell<Option<(Half, u32)>> = const { Cell::new(None) };
    /// The view of the half it records. (It stays the engine's current one on this thread until the next job, so it is there as long as the thread.)
    static OWN_VIEW: View = const { View(UnsafeCell::new([0; VIEW_BYTES])) };
    /// For how long it has stood in [`waits`] since that began (microseconds).
    static STOOD: Cell<u32> = const { Cell::new(0) };
}

/// Which half of which pair a job is, by the record the engine queues it with.
///
/// # Safety
/// `record` is such a record, or nought.
unsafe fn of_pair(record: usize) -> Option<(Half, u32)> {
    if record == 0 || BASES.iter().all(|base| base.load(Acquire) == 0) {
        return None;
    }
    // SAFETY: by contract.
    let (function, number) = unsafe { (((record + FUNCTION) as *const usize).read(), ((record + NUMBER) as *const u32).read()) };
    let ours = BASES.iter().map(|base| base.load(Acquire)).any(|base| base != 0 && function == base + JOB.0);
    (ours && number > 1).then(|| (if number & 1 == 0 { Half::First } else { Half::Second }, number >> 1))
}

/// Which half of the lighting a job is, by the record the engine queues it with (`None`: neither).
///
/// # Safety
/// `record` is such a record, or nought.
pub(super) unsafe fn which(record: usize) -> Option<Half> {
    // SAFETY: by contract.
    unsafe { of_pair(record) }.map(|(half, _)| half)
}

/// The calling thread records a job, as long as this lives.
pub(super) struct Recording(Option<(Half, u32)>);

/// It is the job with this record.
///
/// # Safety
/// As [`which`].
pub(super) unsafe fn records(record: usize) -> Recording {
    STOOD.set(0);
    // SAFETY: by contract.
    Recording(NOW.replace(unsafe { of_pair(record) }))
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some((Half::First, pair)) = NOW.replace(self.0) {
            // (However it came to its end: nobody waits for it from now on.)
            tell(pair, usize::MAX);
        }
    }
}

/// For how long the job that this thread records, or recorded last, has stood and waited for its first half (microseconds).
pub(super) fn stood() -> u32 {
    STOOD.get()
}

// ---- The second half waits for the first ---------------------------------------------------------------------------------------------------

/// How far the first half of a pair is, each pair's at its number's place: the pair (upper half), and the place in the job it has come to ([`place`]).
static FAR: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
/// No second half waits longer than so long, all its waits together. (It never has to be so: a first half that has gone wrong would hold the second one, and the
/// frame with it.)
const LONGEST: Duration = Duration::from_secs(2);
/// Since the last line in the log: the second halves that had to wait, and for how long, all together (microseconds); and how often the thread had something else
/// where a step leaves what others ask for ([`Also::Leaves`]).
static WAITED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static OTHERS: AtomicU32 = AtomicU32::new(0);

/// A place in the job as a number of 16 bits; behind its end: the highest.
fn place(at: usize) -> u32 {
    at.saturating_sub(0x15B_0000).min(0xFFFF) as u32
}

fn far_of(pair: u32) -> &'static AtomicU32 {
    &FAR[pair as usize % FAR.len()]
}

/// The first half of `pair` comes to the call at `at`: all in front of that is done.
fn tell(pair: u32, at: usize) {
    let far = far_of(pair);
    far.store(pair << 16 | place(at), Release);
    // SAFETY: an address of ours; nobody has to wait there.
    unsafe { WakeByAddressSingle(far.as_ptr().cast()) };
}

/// Whether a first half that is as `seen` says is one of `pair` that is past `at`. (Where a later pair has the place, this one is done long since.)
fn is_past(seen: u32, pair: u32, at: usize) -> bool {
    match ((seen >> 16) as u16).wrapping_sub(pair as u16) {
        0 => seen & 0xFFFF > place(at),
        later => later < 0x8000,
    }
}

/// Stands until the first half of `pair` is past the call at `at`, and takes no processor for it.
fn waits(pair: u32, at: usize) {
    let far = far_of(pair);
    let mut seen = far.load(Acquire);
    if is_past(seen, pair, at) {
        return;
    }
    let (since, longest) = (Instant::now(), LONGEST.saturating_sub(Duration::from_micros(STOOD.get().into())));
    while !is_past(seen, pair, at) {
        let left = longest.saturating_sub(since.elapsed());
        if left.is_zero() {
            tracing::error!("the engine: the lighting's first half did not come past +{at:#x}; the second goes on without it");
            break;
        }
        // SAFETY: two words of ours, four bytes each.
        unsafe { WaitOnAddress(far.as_ptr().cast(), (&raw const seen).cast(), 4, left.as_millis() as u32 + 1) };
        seen = far.load(Acquire);
    }
    let stood = since.elapsed().as_micros() as u32;
    STOOD.set(STOOD.get().saturating_add(stood));
    WAITED[0].fetch_add(1, Relaxed);
    WAITED[1].fetch_add(stood, Relaxed);
}

/// How the halves got on with each other since the last time, for the log.
pub(super) fn said() -> String {
    let ([times, us], others) = (WAITED.each_ref().map(|n| n.swap(0, Relaxed)), OTHERS.swap(0, Relaxed));
    if BASES.iter().all(|base| base.load(Relaxed) == 0) {
        return String::new();
    }
    let each = f64::from(us) / 1000.0 / f64::from(times.max(1));
    let otherwise: Vec<String> = LEFT_TO_READ
        .iter()
        .zip(&ELSE_THERE)
        .filter_map(|(read, n)| Some(n.swap(0, Relaxed)).filter(|n| *n != 0).map(|n| format!("{n} times in +{:#x}", read.slot)))
        .collect();
    let otherwise = if otherwise.is_empty() { String::new() } else { format!("; the first left something the second does not know: {}", otherwise.join(", ")) };
    format!("; the second stood {times} times until the first was far enough, {each:.2} ms each, and {others} times its thread had another job's words{otherwise}")
}

// ---- What a half does at a step ------------------------------------------------------------------------------------------------------------

#[cfg(test)]
thread_local! {
    static TEST_BLOCK: Cell<usize> = const { Cell::new(0) };
}

/// The thread's block of the program's (nought: it has none).
fn block() -> usize {
    // (A test's thread has none of the program's, also where another test said that this is the program.)
    #[cfg(test)]
    return TEST_BLOCK.get();
    #[cfg(not(test))]
    super::thread_block()
}

/// # Safety
/// The thread is one of the engine's, and its block has `bytes` at `at`.
unsafe fn leave(at: usize, bytes: &[u8]) {
    let block = block();
    if block == 0 {
        return;
    }
    // SAFETY: by contract.
    let there = unsafe { std::slice::from_raw_parts_mut((block + at) as *mut u8, bytes.len()) };
    if there != bytes {
        OTHERS.fetch_add(1, Relaxed);
        there.copy_from_slice(bytes);
    }
}

/// Binds the buffers of [`Also::Constants`] for the calling thread's context.
///
/// # Safety
/// The thread is one of the engine's in a job, of the program at `base`.
unsafe fn bind_constants(base: usize, others: &[(usize, usize)]) {
    let block = block();
    if block == 0 {
        return;
    }
    // SAFETY: by contract. The others are bound as the engine's own code does it for each of them beside others.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn()>(base + BINDS_ONE)();
        let context = ((block + CONTEXT) as *const usize).read();
        for other in others {
            let number = ((base + other.0) as *const u16).read();
            let (slot, buffer) = (usize::from(number >> 2), base + other.1);
            let bound = (context + BUFFERS + slot * 8) as *mut usize;
            if number != 0 && bound.read() != buffer {
                bound.write(buffer);
                let changed = (context + CHANGED) as *mut u64;
                changed.write(changed.read() | 0x1000u64 << (number & 3));
                std::mem::transmute::<usize, extern "system" fn(usize, u32, u32)>(base + WAS_BOUND)(context, number.into(), 0);
                ((context + BUFFER_WORDS + slot * 2) as *mut u16).write(0);
            }
        }
    }
}

/// The states a context draws with, as they lie in it: depth and stencil (a number), which faces (a number), how it blends (a number), the stencil's reference,
/// the blending's factors, and which samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct States {
    depth: [u8; 2],
    faces: [u8; 1],
    blends: [u8; 2],
    stencil: [u8; 4],
    factors: [u8; 16],
    samples: [u8; 8],
}

/// Where each of them is in a context.
const STATES_AT: [usize; 6] = [0x1_236E, 0x1_236C, 0x1_2378, 0x1_2368, 0x1_2310, 0x1_2360];
/// Those the first half's context had at the cut the last time ([`Also::LeftStates`]).
static LEFT: Mutex<Option<States>> = Mutex::new(None);

/// The states of [`Also::States`].
///
/// # Safety
/// The program is mapped at `base`.
unsafe fn states_of_the_step(base: usize) -> States {
    // SAFETY: by contract.
    let [b0, b1, d0, d1, faces] = unsafe { ((base + STATES) as *const [u8; 5]).read() };
    let ([one, two, three, four], stencil) = (1f32.to_le_bytes(), 0xFFu32.to_le_bytes());
    let factors = [one, two, three, four, one, two, three, four, one, two, three, four, one, two, three, four];
    States { depth: [d0, d1], faces: [faces], blends: [b0, b1], stencil, factors, samples: [0xFF; 8] }
}

/// The states the calling thread's context has.
///
/// # Safety
/// The thread is one of the engine's in a job.
unsafe fn states_there() -> Option<States> {
    let block = block();
    if block == 0 {
        return None;
    }
    // SAFETY: by contract.
    unsafe {
        let context = ((block + CONTEXT) as *const usize).read();
        let [depth, faces, blends, stencil, factors, samples] = STATES_AT.map(|at| context + at);
        Some(States {
            depth: (depth as *const [u8; 2]).read(),
            faces: (faces as *const [u8; 1]).read(),
            blends: (blends as *const [u8; 2]).read(),
            stencil: (stencil as *const [u8; 4]).read(),
            factors: (factors as *const [u8; 16]).read(),
            samples: (samples as *const [u8; 8]).read(),
        })
    }
}

/// Sets these states for the calling thread's context.
///
/// # Safety
/// As [`states_there`].
unsafe fn set_states(states: &States) {
    let block = block();
    if block == 0 {
        return;
    }
    // SAFETY: by contract. As the engine's own code does it at +0x75531C, and in its order.
    unsafe {
        let context = ((block + CONTEXT) as *const usize).read();
        // What each becomes, its bit, and whether one that was sent before is not sent again.
        let becomes: [(&[u8], u64, bool); 6] = [
            (&states.depth, 1 << 20, true),
            (&states.faces, 1 << 19, true),
            (&states.blends, 1 << 21, false),
            (&states.stencil, 1 << 25, true),
            (&states.factors, 1 << 26, true),
            (&states.samples, 1 << 21, false),
        ];
        let changed = (context + STATES_CHANGED) as *mut u64;
        for (at, (state, bit, asks)) in STATES_AT.into_iter().zip(becomes) {
            let there = std::slice::from_raw_parts_mut((context + at) as *mut u8, state.len());
            if there != state {
                there.copy_from_slice(state);
                let sent = asks && std::slice::from_raw_parts((context + at + SENT) as *const u8, state.len()) == state;
                changed.write(if sent { changed.read() & !bit } else { changed.read() | bit });
            }
        }
    }
}

/// The last step in front of the cut. The first half is past it once it is at the cut, and has left there what the second takes.
fn last_in_front(plan: &Plan) -> usize {
    plan.steps.iter().rev().find(|step| step.0 < plan.cut).map_or(0, |step| step.0)
}

/// The states for the second half of `pair` behind the step at `last`: what the first half's context had there the last time. The first time in a run it waits for them.
///
/// # Safety
/// As [`states_of_the_step`].
unsafe fn left_states(base: usize, pair: u32, last: usize) -> States {
    let left = || *LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    let there = left().or_else(|| {
        waits(pair, last);
        left()
    });
    // SAFETY: by contract. (Without any those of the one step that sets them in every frame.)
    there.unwrap_or_else(|| unsafe { states_of_the_step(base) })
}

/// Of each of [`LEFT_TO_READ`]: which of its objects the first half's context had there at the cut the last time, counted from one on (nought: none of them so far).
static LEFT_READS: [AtomicUsize; LEFT_TO_READ.len()] = [const { AtomicUsize::new(0) }; LEFT_TO_READ.len()];
/// Since the last line in the log: how often each had something else there.
static ELSE_THERE: [AtomicU32; LEFT_TO_READ.len()] = [const { AtomicU32::new(0) }; LEFT_TO_READ.len()];

/// The word the engine binds for this object; nought where there is none yet.
///
/// # Safety
/// The program is mapped at `base`, and its objects are the engine's.
unsafe fn bound_for(base: usize, object: Object) -> usize {
    let (place, within) = match object {
        Object::At(place) => (place, false),
        Object::Within(place) => (place, true),
    };
    // SAFETY: by contract; as the engine goes from one to the next.
    unsafe {
        let mut at = ((base + place) as *const usize).read();
        if within && at != 0 {
            at = ((at + 8) as *const usize).read();
        }
        if at == 0 { 0 } else { ((at + 0x28) as *const usize).read() }
    }
}

/// The first half is at the cut: notes which objects lie in these slots of its context.
///
/// # Safety
/// As [`bind_constants`].
unsafe fn note_reads(base: usize, reads: &[Read]) {
    let block = block();
    if block == 0 {
        return;
    }
    // SAFETY: by contract.
    unsafe {
        let context = ((block + CONTEXT) as *const usize).read();
        for ((read, left), else_there) in reads.iter().zip(&LEFT_READS).zip(&ELSE_THERE) {
            let number = ((base + read.slot) as *const u16).read();
            let there = ((context + TO_READ + usize::from(number >> 2) * 8) as *const usize).read();
            match read.from.iter().position(|object| there != 0 && bound_for(base, *object) == there) {
                Some(n) => left.store(n + 1, Relaxed),
                None => _ = else_there.fetch_add(1, Relaxed),
            }
        }
    }
}

/// Binds these for the calling thread's context.
///
/// # Safety
/// As [`bind_constants`].
unsafe fn bind_reads(base: usize, reads: &[Read]) {
    let block = block();
    if block == 0 {
        return;
    }
    // SAFETY: by contract. As the engine's own code does it for each of them.
    unsafe {
        let context = ((block + CONTEXT) as *const usize).read();
        for (read, left) in reads.iter().zip(&LEFT_READS) {
            let number = ((base + read.slot) as *const u16).read();
            let (slot, word) = (usize::from(number >> 2), bound_for(base, read.from[left.load(Relaxed).saturating_sub(1)]));
            let bound = (context + TO_READ + slot * 8) as *mut usize;
            if number != 0 && word != 0 && bound.read() != word {
                bound.write(word);
                let changed = (context + CHANGED) as *mut u64;
                changed.write(changed.read() | 1u64 << (number & 3));
                std::mem::transmute::<usize, extern "system" fn(usize, u32, u32)>(base + WAS_READ)(context, number.into(), 0);
                ((context + READ_WORDS + slot * 2) as *mut u16).write(0);
            }
        }
    }
}

/// Where the engine has its count of recording threads (nought: nobody knows, as in tests). The count is there once the engine has begun.
static THREADS: AtomicUsize = AtomicUsize::new(0);

/// Whether one thread alone records: the second half would stand behind the first, for nothing.
fn one_records() -> bool {
    let at = THREADS.load(Relaxed);
    // SAFETY: the engine's own count, which is there as long as it is.
    at != 0 && unsafe { (at as *const u32).read_volatile() } == 1
}

/// In place of the engine's call that queues the job: `(phase, kind, function, number, whether it waits for no view)`.
extern "system" fn queued<const N: usize>(phase: usize, kind: u32, job: usize, number: u32, viewless: u8) {
    // SAFETY: the function the call was to, with its arguments.
    let queue = unsafe { std::mem::transmute::<usize, extern "system" fn(usize, u32, usize, u32, u8)>(BASES[N].load(Acquire) + QUEUES.1) };
    if one_records() {
        return queue(phase, kind, job, number, viewless);
    }
    // (From one on, and with room for the half in the lowest bit.)
    let pair = PAIRS.fetch_add(1, Relaxed) % (u32::MAX >> 1) + 1;
    for half in [0, 1] {
        queue(phase, kind, job, pair << 1 | half, viewless);
    }
}

/// In place of the calls of a plan's steps: r11 has the plan's number (upper half) and the step's place there. The step gets whatever it is given.
#[unsafe(naked)]
extern "system" fn a_step() {
    core::arch::naked_asm!(
        "sub rsp, 0x88",
        "mov [rsp + 0x20], rcx",
        "mov [rsp + 0x28], rdx",
        "mov [rsp + 0x30], r8",
        "mov [rsp + 0x38], r9",
        "movups [rsp + 0x40], xmm0",
        "movups [rsp + 0x50], xmm1",
        "movups [rsp + 0x60], xmm2",
        "movups [rsp + 0x70], xmm3",
        "mov ecx, r11d",
        "lea rdx, [rsp + 0x88]",
        "call {goes}",
        "mov rcx, [rsp + 0x20]",
        "mov rdx, [rsp + 0x28]",
        "mov r8, [rsp + 0x30]",
        "mov r9, [rsp + 0x38]",
        "movups xmm0, [rsp + 0x40]",
        "movups xmm1, [rsp + 0x50]",
        "movups xmm2, [rsp + 0x60]",
        "movups xmm3, [rsp + 0x70]",
        "add rsp, 0x88",
        "jmp rax",
        goes = sym goes,
    )
}

#[unsafe(naked)]
extern "system" fn nothing() {
    core::arch::naked_asm!("ret")
}

/// Where the call of a step leads on this thread. `back`: where it returns to.
extern "system" fn goes(step: usize, back: *mut usize) -> usize {
    let (plan, base) = (PLANS[step >> 16], BASES[step >> 16].load(Acquire));
    let (at, to) = plan.steps[step & 0xFFFF];
    let Some((half, pair)) = NOW.get() else { return base + to };
    if half == Half::First {
        // (Before it says that it is here: the second may wait for this.)
        for (_, also) in plan.also.iter().filter(|_| at == plan.cut) {
            match also {
                // SAFETY: a thread of the engine's in the job.
                Also::LeftStates => {
                    if let Some(states) = unsafe { states_there() } {
                        *LEFT.lock().unwrap_or_else(PoisonError::into_inner) = Some(states);
                    }
                }
                // SAFETY: as above.
                Also::Reads(reads) => unsafe { note_reads(base, reads) },
                _ => {}
            }
        }
        tell(pair, at);
        if at < plan.cut {
            return base + to;
        }
        // SAFETY: the call's own return address. The stack is the same at every call in the job, so its end finds there what it looks for.
        unsafe { back.write(base + ENDS.0) };
        return nothing as *const () as usize;
    }
    match plan.also.iter().find(|(place, _)| *place == at).map(|(_, also)| *also) {
        Some(Also::Behind(there)) => waits(pair, there),
        // SAFETY: a thread of the engine's in the job.
        Some(Also::Leaves(place, bytes)) => unsafe { leave(place, bytes) },
        // SAFETY: as above.
        Some(Also::Constants(others)) => unsafe { bind_constants(base, others) },
        // SAFETY: as above.
        Some(Also::States) => unsafe { set_states(&states_of_the_step(base)) },
        // SAFETY: as above.
        Some(Also::LeftStates) => unsafe { set_states(&left_states(base, pair, last_in_front(plan))) },
        // SAFETY: as above.
        Some(Also::Reads(reads)) => unsafe { bind_reads(base, reads) },
        None => {}
    }
    if at < plan.cut { nothing as *const () as usize } else { base + to }
}

/// In place of the call at [`VIEW`]: `(view)`. The job keeps the view's address on its stack, at 0x98, and takes it from there twice (+0x15B54CE, +0x15B61FA).
#[unsafe(naked)]
extern "system" fn a_view<const N: usize>() {
    core::arch::naked_asm!("lea rdx, [rsp + 0xA0]", "jmp {viewed}", viewed = sym viewed::<N>)
}

/// `kept`: where the job keeps the address of `view`.
extern "system" fn viewed<const N: usize>(view: usize, kept: *mut usize) -> usize {
    let view = if NOW.get().is_none() {
        view
    } else {
        OWN_VIEW.with(|own| {
            let own = own.0.get().cast::<u8>();
            // SAFETY: the job's view, which neither half writes to, for both have a copy; room of this thread's own; and the job's place on the stack.
            unsafe {
                std::ptr::copy_nonoverlapping(view as *const u8, own, VIEW_BYTES);
                kept.write(own as usize);
            }
            own as usize
        })
    };
    // SAFETY: the function the call was to, with a view.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(BASES[N].load(Acquire) + VIEW.1)(view) }
}

// ---- Putting it in place -------------------------------------------------------------------------------------------------------------------

/// The bytes of a call (`0xE8`) or a jump (`0xE9`) from one place in the program to another.
fn leads(op: u8, (from, to): (usize, usize)) -> [u8; 5] {
    let far = (to as i32 - (from as i32 + 5)).to_le_bytes();
    [op, far[0], far[1], far[2], far[3]]
}

/// The first place that is not as it is known here.
///
/// # Safety
/// The program is mapped at `base`.
unsafe fn other(base: usize, plan: &Plan) -> Option<usize> {
    // SAFETY: by contract.
    let is = |at: usize, bytes: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } == bytes;
    let calls = plan.steps.iter().copied().chain([VIEW, QUEUES, ENDS]).map(|call| (call.0, leads(0xE8, call)));
    let differs = calls.chain([(JOB.0, leads(0xE9, JOB))]).find(|(at, bytes)| !is(*at, bytes)).map(|(at, _)| at);
    differs.or_else(|| plan.code.iter().copied().flatten().find(|(at, bytes)| !is(*at, bytes)).map(|(at, _)| *at))
}

/// Puts back what was there, the last first. Whether all of it is.
fn undo(saved: Vec<SavedPatch>) -> bool {
    saved.into_iter().rev().fold(true, |all, was| {
        // SAFETY: a place that held these bytes, in a program of which nothing runs yet.
        let back = unsafe { was.restore() };
        if let Err(why) = &back {
            tracing::error!("the engine: a call of the lighting's job stays changed (it does what it did): {why}");
        }
        back.is_ok() && all
    })
}

/// Makes the calls ours, for the `N`th of [`PLANS`]. On an error the program is as it was.
///
/// # Safety
/// See [`super::install`].
unsafe fn put<const N: usize>(base: usize) -> Result<(), String> {
    let plan = PLANS[N];
    // (All of them are looked at before the first is changed.)
    // SAFETY: by contract.
    if let Some(at) = unsafe { other(base, plan) } {
        return Err(format!("+{at:#x} is not what it was"));
    }
    BASES[N].store(base, Release);
    let mut saved = Vec::with_capacity(plan.steps.len() + 2);
    let mut change = |call: (usize, usize), how: &dyn Fn(usize, [u8; 5]) -> Result<(), larp_loader::DetourError>| {
        let old = leads(0xE8, call);
        how(base + call.0, old).map_err(|e| format!("+{:#x}: {e}", call.0))?;
        saved.push(SavedPatch { addr: base + call.0, orig: old.to_vec() });
        Ok::<(), String>(())
    };
    let mut all = || {
        for (k, step) in plan.steps.iter().enumerate() {
            // mov r11d, the plan and k; mov rax, a_step; jmp rax
            let mut stub = vec![0x41, 0xBB];
            stub.extend(((N << 16 | k) as u32).to_le_bytes());
            stub.extend([0x48, 0xB8]);
            stub.extend((a_step as *const () as u64).to_le_bytes());
            stub.extend([0xFF, 0xE0]);
            // SAFETY: by contract; the bytes are compared. While no job is queued as a half each step is called as before, so these alone change nothing.
            change(*step, &|at, old| unsafe { larp_loader::call_stub(at, &old, &stub) })?;
        }
        // SAFETY: as above; what is no half keeps the engine's view.
        change(VIEW, &|at, old| unsafe { larp_loader::call_site(at, &old, a_view::<N> as *const () as usize) })?;
        // (Last: with this one there are halves.)
        // SAFETY: as above.
        change(QUEUES, &|at, old| unsafe { larp_loader::call_site(at, &old, queued::<N> as *const () as usize) })
    };
    let done = all();
    // (A call that stays changed still asks for the base.)
    if done.is_err() && undo(saved) {
        BASES[N].store(0, Release);
    }
    done
}

/// What the switch asks for. `split_off`: `LARP_LIGHTING_SPLIT` says that the lighting is to stay one job. `crashed`: the last run with the cut [`BY_ITSELF`] did.
fn wanted(said: Option<&str>, split_off: bool, crashed: impl FnOnce() -> bool) -> Option<usize> {
    match said.map(str::trim) {
        None | Some("") => (!split_off && !crashed()).then_some(BY_ITSELF - 1),
        Some("0") => None,
        Some("1") => Some(0),
        Some("2") => Some(1),
        Some("3") => Some(2),
        Some(_) => {
            tracing::warn!("the engine: {SWITCH} is 0, 1, 2 or 3; the lighting's job stays whole");
            None
        }
    }
}

/// Which of [`PLANS`] is tried where this one cannot be had.
fn in_its_place(n: usize) -> Option<usize> {
    (n == 2).then_some(0)
}

/// Cuts the job as the `n`th of [`PLANS`] says, or as the one in its place. What comes back: which it was.
///
/// # Safety
/// See [`super::install`].
unsafe fn put_one(n: usize, base: usize) -> Option<usize> {
    // SAFETY: by contract.
    let done = unsafe {
        match n {
            0 => put::<0>(base),
            1 => put::<1>(base),
            _ => put::<2>(base),
        }
    };
    match (done, in_its_place(n)) {
        (Ok(()), _) => {
            tracing::info!("the engine: two threads record the lighting, cut {} at +{:#x} ({SWITCH})", n + 1, PLANS[n].cut);
            Some(n)
        }
        (Err(why), Some(next)) => {
            tracing::warn!("the engine: cut {} of the lighting's job cannot be had, cut {} is tried: {why}", n + 1, next + 1);
            // SAFETY: by contract.
            unsafe { put_one(next, base) }
        }
        (Err(why), None) => {
            tracing::warn!("the engine: the lighting's job stays whole (cut {}): {why}", n + 1);
            None
        }
    }
}

/// Behind [`super::order`] and everything of the renderer's that compares the job's calls (path tracing does).
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if super::split::active() {
        tracing::info!("the engine: the lighting's parts are LARP_LIGHTING_SPLIT's, {SWITCH} changes nothing");
        return;
    }
    let said = std::env::var(SWITCH).ok();
    let by_itself = said.as_deref().is_none_or(|said| said.trim().is_empty());
    let home = crate::settings::home();
    let crashed = || home.as_deref().is_some_and(guard::stays_off);
    let Some(n) = wanted(said.as_deref(), super::split::turned_off(), crashed) else { return };
    // (Only behind its hooks does anybody know which half a job is.)
    let Some(threads) = super::order::threads() else { return };
    if !super::image::matches(base, PATH_TRACING.0, &leads(0xE8, PATH_TRACING)) {
        tracing::info!("the engine: path tracing has calls in the lighting's job, which stays whole");
        return;
    }
    THREADS.store(threads, Relaxed);
    // SAFETY: by contract.
    if unsafe { put_one(n, base) }.is_some()
        && let Some(home) = home.as_deref()
    {
        if by_itself { guard::begins(home) } else { guard::forgets(home) }
    }
}

/// A run with the cut [`BY_ITSELF`] that crashed turns it off, from the next start on and until another version or a cut of the player's own choice.
///
/// Such a run leaves a note beside the settings, with its process and when it began. What the loader writes into `crashes.log` has both too: an exception
/// nobody took, a game that stood still, a lost card, a library that gave up. So the next start knows whether that very run ended so. A run that somebody
/// ended by force, or that went down with the PC, wrote nothing there, and turns nothing off.
mod guard {
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    const VERSION: &str = env!("CARGO_PKG_VERSION");
    const OFF: &str = "off";

    fn note(home: &Path) -> PathBuf {
        home.join("light-halves.txt")
    }

    fn keep(home: &Path, what: &str) {
        let file = note(home);
        if let Err(e) = std::fs::write(&file, format!("{VERSION}\n{what}\n")) {
            tracing::warn!("the engine: the next start will not know how a run with the lighting on two threads ended: {}: {e}", file.display());
        }
    }

    /// Whether the log of crashes has one of this process, no earlier than it began (seconds since 1970).
    fn has_crash(log: &str, process: u32, began: u64) -> bool {
        log.lines()
            .filter_map(|line| line.strip_prefix("unix time ")?.split_once(", process "))
            .any(|(at, of)| of.trim().parse() == Ok(process) && at.parse::<u64>().is_ok_and(|at| at >= began))
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Note {
        Off,
        Run { process: u32, began: u64 },
    }

    fn read(text: &str) -> Option<Note> {
        let mut lines = text.lines().map(str::trim);
        if lines.next() != Some(VERSION) {
            return None;
        }
        match lines.next()? {
            OFF => Some(Note::Off),
            run => {
                let (process, began) = run.split_once(' ')?;
                Some(Note::Run { process: process.parse().ok()?, began: began.parse().ok()? })
            }
        }
    }

    /// Whether the job stays whole at this start, for the last run with it cut crashed, or one before that did.
    pub(super) fn stays_off(home: &Path) -> bool {
        match std::fs::read_to_string(note(home)).ok().as_deref().and_then(read) {
            None => false,
            Some(Note::Off) => {
                tracing::info!("the engine: the lighting's job stays whole since a run with it on two threads crashed ({}=3: cut all the same)", super::SWITCH);
                true
            }
            Some(Note::Run { process, began }) => {
                let crashes = std::fs::read(home.join("crashes.log")).unwrap_or_default();
                let crashed = has_crash(&String::from_utf8_lossy(&crashes), process, began);
                if crashed {
                    keep(home, OFF);
                    tracing::warn!("the engine: the last run had the lighting on two threads and crashed: the job stays whole from now on ({}=3: cut all the same)", super::SWITCH);
                }
                crashed
            }
        }
    }

    pub(super) fn begins(home: &Path) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        keep(home, &format!("{} {now}", std::process::id()));
    }

    /// The player chose a cut: nothing of before counts any more.
    pub(super) fn forgets(home: &Path) {
        let _ = std::fs::remove_file(note(home));
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_a_crash_of_that_very_run_turns_it_off_and_it_stays_so() {
            let me = std::process::id();
            let home = std::env::temp_dir().join(format!("tequila-light-halves-{me}"));
            std::fs::create_dir_all(&home).unwrap();
            let crash = |process: u32, at: u64| {
                let text = format!("unix time 5, process {me}\nold\n\nunix time {at}, process {process}\nlarp: \u{fffd}\n\n");
                std::fs::write(home.join("crashes.log"), text).unwrap();
            };
            assert!(!stays_off(&home), "no run yet");
            begins(&home);
            assert!(!stays_off(&home), "no crash, as after a good end or one by force");
            let Some(Note::Run { process, began }) = read(&std::fs::read_to_string(note(&home)).unwrap()) else { panic!() };
            assert_eq!(process, me);
            crash(me + 4, began + 9);
            assert!(!stays_off(&home), "another process");
            crash(me, began - 1);
            assert!(!stays_off(&home), "one that had this number before");
            crash(me, began);
            assert!(stays_off(&home));
            std::fs::remove_file(home.join("crashes.log")).unwrap();
            assert!(stays_off(&home), "until the player chooses");
            forgets(&home);
            assert!(!stays_off(&home));
            std::fs::write(note(&home), "0.0.1\noff\n").unwrap();
            assert!(!stays_off(&home), "another version");
            for broken in ["", VERSION, &format!("{VERSION}\nx y"), &format!("{VERSION}\n12")] {
                std::fs::write(note(&home), broken).unwrap();
                assert!(!stays_off(&home), "{broken:?}");
            }
            std::fs::remove_dir_all(&home).unwrap();
        }
    }
}

#[cfg(test)]
#[path = "light_halves_tests.rs"]
mod tests;
