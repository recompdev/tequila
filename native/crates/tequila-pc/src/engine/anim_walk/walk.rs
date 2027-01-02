//! The loop itself, and the steps of it that only fill in fields.
//!
//! What is read is read where the game reads it: a virtual function or a listener may change the node, its flags or what comes after it.
use std::arch::x86_64::{_mm_setzero_si128, _mm_storeu_si128};

use super::trail::Following;
use super::{ask_for, get, put};

pub(super) const WALK: usize = 0x11_0ED0;
/// What the walk calls for each node, in this order.
const BEGIN: usize = 0x4DA_26C0;
const INPUTS: usize = 0x4DA_2990;
const BLEND: usize = 0x4E4_8ED0;
const END: usize = 0x4DA_6F10;
/// Two ways a node tells how many inputs it has: its byte +0x12, or none.
const COUNT_AT_12: usize = 0x4F5_D990;
const NO_INPUTS: usize = 0x4810;
/// The two heaps the nodes are in.
const HEAP: usize = 0x9FE_5F78;
const OTHER_HEAP: usize = 0x9FE_64F0;

/// The walk and all it calls that is written out below, with the table by which `BLEND` parts the kinds 0x11 to 0x1E. (Between +0x4DA2746 and +0x4DA274F the loader may have changed the read of the thread's storage.)
pub(super) const CODE: [(usize, usize); 17] = [
    (WALK, 0x4C1),
    (BEGIN, 0x55),
    (0x4DA_2720, 0x1B),
    (0x4DA_2740, 0x06),
    (0x4DA_274F, 0x6C),
    (INPUTS, 0x3B),
    (0x4DA_29D0, 0x14),
    (0x4DA_29F0, 0x05),
    (0x4DA_2A30, 0xB2),
    (BLEND, 0x1A8),
    (0x676_D454, 0x38),
    (END, 0x67),
    (0x4DA_6F80, 0x15),
    (0x4DA_6FA0, 0x59),
    (0x4E4_99C0, 0x25),
    (0x4E4_9C21, 0x17),
    (COUNT_AT_12, 0x05),
];
pub(super) const HASH: &str = "77dab4161573b99122f51f437641443c07db90bc508c4e97f89b094ba9c38afa";

// A node: virtual functions first (+0 the end of it, +0x10 update, +0x18 before its children, +0x20 after the blend, +0x38 how many inputs).
const FLAGS: usize = 0x08; // u16: 1, 2 and 4 which of the three it has; the low byte loses 0x38 when it is done.
const USERS: usize = 0x0A; // u16
const REACHED: usize = 0x10; // u8: the number of the walk that was here,
const DONE: usize = 0x11; // u8: and of the one that finished it.
const INPUT_COUNT: usize = 0x12; // u8
const WEIGHT_KIND: usize = 0x13; // u8
const KIND: usize = 0x14; // u8
const TOLD: usize = 0x16; // u16: which messages its listeners get.
const CHILD: usize = 0x18; // u32, as BROTHER: see `node_at`.
const BROTHER: usize = 0x1C;
const BLOCK: usize = 0x28;
const LISTENER: usize = 0x30;
const OTHER_CHILD: usize = 0x48; // Of this kind only:
const KIND_WITH_OTHER_CHILD: u8 = 0x11;

// The block behind it: the node (+8), a buffer of this tick's memory (+0x10), how far it is (+0x18, u8), two numbers (+0x1C).
const OWNER: usize = 0x08;
const BUFFER: usize = 0x10;
const STEP: usize = 0x18;
const PAIR: usize = 0x1C;

// The iterator.
const RUNNING: usize = 0x08;
const TIME: usize = 0x0C;
const STACK: usize = 0x10;
const TOP: usize = 0x18;
const PAIRS: usize = 0x20;
const PAIR_COUNT: usize = 0x28; // u16
const SKIP_BLEND: usize = 0x2A; // u8
/// Room for nodes on the way down, 16 bytes each.
const STACK_BYTES: usize = 0x1310;

type Step = extern "win64" fn(usize, usize);
type Asked = extern "win64" fn(usize, usize) -> u8;

/// The node an offset names, its upper bit telling the heap.
#[inline(always)]
unsafe fn node_at(base: usize, offset: u32) -> usize {
    // SAFETY: by the caller's contract the heaps are there.
    let heap: usize = unsafe { get(base + if offset >> 31 == 0 { HEAP } else { OTHER_HEAP }) };
    heap + (offset & 0x7FFF_FFFF) as usize
}

/// Asks for what the walk looks at after `node`, whose first line is here: its block, its first listener, and where it may go next.
#[inline(always)]
unsafe fn ask_around(base: usize, node: usize, kind: u8) {
    // SAFETY: by the caller's contract the node is there. What it names is only asked for (an offset of nought is the heap's beginning).
    unsafe {
        ask_for(get(node + BLOCK));
        ask_for(get(node + LISTENER));
        ask_for(node_at(base, get(node + CHILD)));
        ask_for(node_at(base, get(node + BROTHER)));
        if kind == KIND_WITH_OTHER_CHILD {
            ask_for(get(node + OTHER_CHILD));
        }
    }
}

/// The first in a row of brothers this walk has not reached (nought: none).
#[inline(always)]
unsafe fn next_new(base: usize, mut offset: u32, walk: u8) -> usize {
    // SAFETY: by the caller's contract every node in the row is there.
    unsafe {
        while offset & 0x7FFF_FFFF != 0 {
            let node = node_at(base, offset);
            if get::<u8>(node + REACHED) != walk {
                return node;
            }
            offset = get(node + BROTHER);
        }
    }
    0
}

#[inline(always)]
unsafe fn function<F: Copy>(node: usize, slot: usize) -> F {
    // SAFETY: by the caller's contract an object with such a function.
    unsafe { get(get::<usize>(node) + slot) }
}

/// Tells the node's listeners, if it says they want this message. `message` is where what is told lies, and the message's number, which a listener may change.
unsafe fn tell(node: usize, message: *mut [usize; 2]) {
    // SAFETY: by the caller's contract.
    unsafe {
        let number = message.cast::<u32>().add(2).read_volatile();
        let to = number >> 16 & 0xFF;
        if to == 1 || get::<u8>(node + KIND) == to as u8 {
            let bit = number & 0xFFFF;
            if bit <= 15 && get::<u16>(node + TOLD) >> bit & 1 == 0 {
                return;
            }
        }
        let mut listener: usize = get(node + LISTENER);
        while listener != 0 {
            let next: usize = get(listener + 0x10);
            function::<Step>(listener, 0x10)(listener, message as usize);
            listener = next;
        }
    }
}

/// One user less, and the end of the node if that was the last.
#[inline(always)]
unsafe fn let_go(node: usize) {
    // SAFETY: by the caller's contract.
    unsafe {
        let users = get::<u16>(node + USERS).wrapping_sub(1);
        put(node + USERS, users);
        if users == 0 {
            function::<Step>(node, 0)(node, 1);
        }
    }
}

/// Puts the node on the stack, to come back to it. No: the way down is too long, and what is below is left out.
#[inline(always)]
unsafe fn keep(iterator: usize, whole: usize, node: usize, other: u8) -> bool {
    // SAFETY: by the caller's contract.
    unsafe {
        let top: usize = get(iterator + TOP);
        if top >= get::<usize>(iterator + STACK) + STACK_BYTES {
            put(whole, 0u8);
            return false;
        }
        put(top, node);
        put(top + 8, other);
        put(iterator + TOP, top + 16);
        true
    }
}

/// The two numbers on top of the iterator's own stack of them.
#[inline(always)]
unsafe fn top_pair(iterator: usize) -> Option<u64> {
    // SAFETY: by the caller's contract.
    unsafe {
        let count: u16 = get(iterator + PAIR_COUNT);
        (count != 0).then(|| get(get::<usize>(iterator + PAIRS) + (count as usize - 1) * 8))
    }
}

/// +0x4DA26C0: gives the node an empty buffer.
#[inline(always)]
unsafe fn begin(base: usize, iterator: usize, node: usize, kind: u8) {
    // SAFETY: by the caller's contract.
    unsafe {
        let rest = || std::mem::transmute::<usize, Step>(base + BEGIN)(iterator, node);
        let thread = crate::engine::thread_block();
        if kind == 0x26 || thread == 0 {
            return rest();
        }
        // A hundred buffers of 0x88 bytes: where they are, how many are taken, how many there are.
        let page: usize = get(thread + 0x1240);
        if page == 0 {
            return rest();
        }
        let (memory, taken): (usize, u32) = (get(page), get(page + 8));
        if memory == 0 || taken == get::<u32>(page + 12) {
            return rest();
        }
        let block: usize = get(node + BLOCK);
        let buffer = memory + taken as usize * 0x88;
        put(buffer + 0x80, 0u8);
        for at in [0, 9, 0x20, 0x29] {
            _mm_storeu_si128((buffer + at) as *mut _, _mm_setzero_si128());
        }
        put(page + 8, taken.wrapping_add(1));
        put(block + BUFFER, buffer);
        put(block + STEP, 2u8);
        if let Some(pair) = top_pair(iterator) {
            put(block + PAIR, pair);
        }
    }
}

/// +0x4DA2990: lists the buffers of the node's children in its own.
#[inline(always)]
unsafe fn list_inputs(base: usize, node: usize) {
    /// Kinds that take only some of their children, or none.
    const OTHERS: u64 = 0x6840_0880_0000 | 0x5000_0000;
    // SAFETY: by the caller's contract.
    unsafe {
        let (kind, block): (u8, usize) = (get(node + KIND), get(node + BLOCK));
        if kind <= 0x2E && OTHERS >> kind & 1 != 0 {
            return std::mem::transmute::<usize, extern "win64" fn(u8, usize)>(base + INPUTS)(kind, block);
        }
        put(block + STEP, 6u8);
        let (owner, buffer): (usize, usize) = (get(block + OWNER), get(block + BUFFER));
        let mut offset: u32 = get(owner + CHILD);
        if offset & 0x7FFF_FFFF == 0 {
            return;
        }
        // (Read once: the place of a ninth child is where the count is.)
        let mut count: i8 = get(buffer + 0x80);
        while offset & 0x7FFF_FFFF != 0 {
            let child = node_at(base, offset);
            let input: usize = get(get::<usize>(child + BLOCK) + BUFFER);
            let filled = get::<u32>(input + 0x14) & 0x7FFF != 0;
            let place = buffer.wrapping_add_signed(0x40 + isize::from(count) * 8);
            count = count.wrapping_add(1);
            put(buffer + 0x80, count);
            put(place, if filled { input } else { 0 });
            offset = get(child + BROTHER);
        }
    }
}

/// +0x4E48ED0: blends the inputs. Here only the answer of a node that has none.
#[inline(always)]
unsafe fn blend(base: usize, iterator: usize, node: usize) {
    /// Kinds with a way of their own.
    const OTHERS: u32 = 1 << 0x11 | 1 << 0x14 | 1 << 0x1C | 1 << 0x1E;
    // SAFETY: by the caller's contract.
    unsafe {
        let kind: u8 = get(node + KIND);
        if get::<u8>(iterator + SKIP_BLEND) != 1 && (kind > 0x1E || OTHERS >> kind & 1 == 0) {
            let inputs: usize = function(node, 0x38);
            if inputs == base + NO_INPUTS || (inputs == base + COUNT_AT_12 && get::<u8>(node + INPUT_COUNT) == 0) {
                return put(get::<usize>(node + BLOCK) + STEP, 0xAu8);
            }
        }
        std::mem::transmute::<usize, Step>(base + BLEND)(iterator, node);
    }
}

/// +0x4DA6F10: closes the node's buffer. Here only for one with nothing in it to weigh.
#[inline(always)]
unsafe fn close(base: usize, iterator: usize, node: usize) {
    // SAFETY: by the caller's contract.
    unsafe {
        let block: usize = get(node + BLOCK);
        let (owner, buffer): (usize, usize) = (get(block + OWNER), get(block + BUFFER));
        let nothing = if get::<u8>(owner + WEIGHT_KIND) >= 2 { get::<u32>(buffer + 0x14) & 0x7FFF == 0 } else { get::<u16>(owner + TOLD) & 0x8000 == 0 };
        if !nothing || get::<u8>(node + KIND) == 0x26 {
            return std::mem::transmute::<usize, Step>(base + END)(iterator, node);
        }
        put(block + STEP, 1u8);
        put(block + PAIR, top_pair(iterator).unwrap_or(0));
    }
}

/// The walk from its beginning: every node before its children, then, from the last of them back, each after its own.
///
/// # Safety
/// The game's own arguments, of a walk that begins, and the program at `base`.
#[inline(always)]
pub(super) unsafe fn walk(base: usize, iterator: usize, state: usize, whole: usize) -> u32 {
    let told = iterator;
    let message = |number: usize| [&raw const told as usize, number];
    let (mut begun, mut listed, mut updated) = (message(0x1_0003), message(0x1_0004), message(0x1_0005));
    // SAFETY: by contract; each access is one the game's own code makes in the same place.
    unsafe {
        put(iterator + RUNNING, 1u32);
        put(iterator + TIME, get::<u32>(state));
        let stack: usize = get(state + 8);
        let top = stack + get::<u32>(state + 0x10) as usize * 16;
        put(iterator + STACK, stack);
        put(iterator + TOP, top);
        put(iterator + PAIRS, get::<usize>(state + 0x18));
        put(iterator + PAIR_COUNT, get::<u16>(state + 0x20));
        put(whole, 1u8);
        // The node, and whether it is some node's other child, which has no brothers here.
        let (mut node, mut other): (usize, u8) = (get(top), get(top + 8));
        let number: u8 = get(state + 0x22);
        let mut following = Following::new(node);

        let paused = 'walk: loop {
            following.at(node);
            put(node + USERS, get::<u16>(node + USERS).wrapping_add(1));
            let (mut flags, mut wanted, kind): (u16, u16, u8) = (get(node + FLAGS), get(node + TOLD), get(node + KIND));
            ask_around(base, node, kind);
            begin(base, iterator, node, kind);
            if wanted & 8 != 0 {
                tell(node, &mut begun);
            }
            if flags & 1 != 0 && function::<Asked>(node, 0x18)(node, iterator) == 0 {
                break 'walk 1;
            }
            put(node + REACHED, number);

            let child = next_new(base, get(node + CHILD), number);
            if child != 0 && keep(iterator, whole, node, other) {
                (node, other) = (child, 0);
                continue;
            }
            if kind == KIND_WITH_OTHER_CHILD {
                let child: usize = get(node + OTHER_CHILD);
                if child != 0 && get::<u8>(child + DONE) != number && keep(iterator, whole, node, other) {
                    (node, other) = (child, 1);
                    continue;
                }
            }

            loop {
                let brother = if other & 1 == 0 { next_new(base, get(node + BROTHER), number) } else { 0 };
                list_inputs(base, node);
                if wanted & 0x10 != 0 {
                    tell(node, &mut listed);
                }
                put(node + FLAGS, get::<u8>(node + FLAGS) & 0xC7);
                if flags & 2 != 0 && function::<Asked>(node, 0x10)(node, iterator) == 0 {
                    break 'walk 2;
                }
                if wanted & 0x20 != 0 {
                    tell(node, &mut updated);
                }
                blend(base, iterator, node);
                put(node + DONE, number);
                if flags & 4 != 0 {
                    function::<Step>(node, 0x20)(node, iterator);
                }
                close(base, iterator, node);
                let_go(node);
                if brother != 0 {
                    node = brother;
                    continue 'walk;
                }
                let top: usize = get(iterator + TOP);
                if top <= get::<usize>(iterator + STACK) {
                    put(iterator + RUNNING, 0u32);
                    following.end();
                    return 0;
                }
                put(iterator + TOP, top - 16);
                (node, other) = (get(top - 16), get(top - 8));
                (flags, wanted) = (get(node + FLAGS), get(node + TOLD));
            }
        };

        // A node is not ready. The caller keeps the state and comes again with it.
        let_go(node);
        let top: usize = get(iterator + TOP);
        put(top, node);
        put(top + 8, other);
        put(state + 0x10, (top.wrapping_sub(get::<usize>(iterator + STACK)) >> 4) as u32);
        put(state + 0x20, get::<u16>(iterator + PAIR_COUNT));
        put(iterator + RUNNING, 0u32);
        paused
    }
}
