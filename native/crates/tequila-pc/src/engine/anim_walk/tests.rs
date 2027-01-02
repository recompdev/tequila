use super::*;
use crate::engine::program_tests::lay_out;
use crate::engine::title_code::image::Image;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;

/// What is kept in statics (the program's place, the log of calls) belongs to one test at a time.
static ONE: Mutex<()> = Mutex::new(());

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn once_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// Calls out of a walk, in order. (Nothing here is the thread's own: the game's thread block is in place while they are made.)
static CALLS: [AtomicU64; 1 << 16] = [const { AtomicU64::new(0) }; 1 << 16];
static CALL: AtomicUsize = AtomicUsize::new(0);

fn note(words: [usize; 4]) {
    let at = CALL.fetch_add(4, Ordering::Relaxed);
    for (place, word) in CALLS[at..at + 4].iter().zip(words) {
        place.store(word as u64, Ordering::Relaxed);
    }
}

fn calls() -> Vec<u64> {
    CALLS[..CALL.load(Ordering::Relaxed)].iter().map(|word| word.load(Ordering::Relaxed)).collect()
}

// What the test's nodes keep where the walk does not look: what to refuse (one bit for each function), and how many inputs they say they have.
const REFUSES: usize = 0x90;
const SAYS: usize = 0x91;

extern "win64" fn ended(node: usize, how: usize) {
    note([1, node, how, 0]);
}
extern "win64" fn updates(node: usize, iterator: usize) -> u8 {
    note([2, node, iterator, 0]);
    // SAFETY: the test's own node and iterator. Some leave a pair of numbers for those after them.
    unsafe {
        if node >> 8 & 7 == 3 {
            let count: u16 = get(iterator + 0x28);
            put(iterator + 0x28, (count + 1) % 5);
        }
        (get::<u8>(node + REFUSES) & 2 == 0).into()
    }
}
extern "win64" fn enters(node: usize, iterator: usize) -> u8 {
    note([3, node, iterator, 0]);
    // SAFETY: the test's own node. Some change what they have and want, which counts from the next time on.
    unsafe {
        if node >> 8 & 7 == 5 {
            put(node + 8, get::<u16>(node + 8) ^ 6);
            put(node + 0x16, get::<u16>(node + 0x16) ^ 0x38);
        }
        (get::<u8>(node + REFUSES) & 1 == 0).into()
    }
}
extern "win64" fn leaves(node: usize, iterator: usize) {
    note([4, node, iterator, 0]);
}
extern "win64" fn says(node: usize) -> u32 {
    note([5, node, 0, 0]);
    // SAFETY: the test's own node.
    unsafe { get::<u8>(node + SAYS) }.into()
}
extern "win64" fn hears(listener: usize, message: usize) {
    // SAFETY: a message: a pointer to what is told, and a number, which some listeners change. With 0xF a flag is asked for,
    // with the walk's own three numbers the iterator's address is told.
    unsafe {
        let (told, number): (usize, u32) = (get(message), get(message + 8));
        let asks = number & 0xFFFF == 0xF;
        note([6, listener, if asks { 0 } else { get(told) }, number as usize]);
        match listener >> 5 & 15 {
            1 if !asks => put(message + 8, number ^ 0x5_0001),
            2 if asks => put(told, 1u8),
            _ => {}
        }
    }
}
extern "win64" fn blends(buffer: usize, _weights: usize, inputs: u32, how: u8) {
    note([7, buffer, inputs as usize, how.into()]);
    // SAFETY: a node's buffer. Some have something in them from then on.
    unsafe { put(buffer + 0x14, u32::from(buffer >> 3 & 1 == 0)) };
}
extern "win64" fn weighs(node: usize, _to: usize) {
    note([8, node, 0, 0]);
}
extern "win64" fn copies(buffer: usize, from: usize) {
    note([9, buffer, from, 0]);
}
extern "win64" fn clears(buffer: usize) {
    note([10, buffer, 0, 0]);
}
extern "win64" fn weights(to: usize, buffer: usize) {
    note([11, to, buffer, 0]);
}
extern "win64" fn others(iterator: usize, node: usize) {
    note([12, iterator, node, 0]);
}
/// Where the address of more memory for buffers is: in the test's own block, so that both walks get the same.
static NEXT_PAGE: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn gives(bytes: usize, align: usize) -> usize {
    note([13, bytes, align, 0]);
    // SAFETY: a place in the test's own memory, with room enough for its trees.
    unsafe {
        let at = NEXT_PAGE.load(Ordering::Relaxed);
        let page: usize = get(at);
        put(at, page + bytes);
        page
    }
}

/// A tree and all a walk of it touches, in one block, so that it can be put back and compared.
struct Tree {
    memory: Vec<u64>,
    _functions: Vec<usize>,
    nodes: Vec<usize>,
    blocks: Vec<usize>,
    thread: Vec<usize>,
    iterator: usize,
    state: usize,
    whole: usize,
}

const NODE: usize = 0x100;
const PAGE_BYTES: usize = 0x3520;
/// How far the test's second heap begins below its first.
const BELOW: usize = 0x1230;

#[derive(Clone, Copy)]
struct Shape {
    nodes: usize,
    /// All but one in so many nodes are a child of the one just before them. Nought: all are the first one's.
    chain: usize,
    /// Only what the walk does without a call of the game's.
    quiet: bool,
}

fn plant(base: usize, shape: Shape, random: &mut Random) -> Tree {
    let pages = shape.nodes * 4 / 100 + 3;
    let bytes = 0x4000 + shape.nodes * (NODE + 0x80) * 2 + pages * PAGE_BYTES;
    let mut memory = vec![0u64; bytes / 8 + 32];
    let start = (memory.as_mut_ptr() as usize).next_multiple_of(0x100);
    let mut free = start;
    let mut room = |bytes: usize| {
        let at = free;
        free += bytes.next_multiple_of(16);
        at
    };
    // Three kinds of node by how they tell their inputs, each with a listener's functions behind it.
    const TABLE: usize = 12;
    let functions: Vec<usize> = [base + 0x4810, base + 0x4F5_D990, says as *const () as usize]
        .into_iter()
        .flat_map(|inputs| {
            let mut table = [0; TABLE];
            table[0] = ended as *const () as usize;
            table[2] = updates as *const () as usize;
            table[3] = enters as *const () as usize;
            table[4] = leaves as *const () as usize;
            table[7] = inputs;
            table[10] = hears as *const () as usize;
            table
        })
        .collect();
    let listener = functions.as_ptr() as usize + 8 * 8;
    let page = room(16);
    let pairs = room(64);
    let stack = room(0x1310 + 32);
    let (iterator, state, whole) = (room(0x40), room(0x28), room(16));
    let next_page = room(16);
    NEXT_PAGE.store(next_page, Ordering::Relaxed);
    let spare = room(0x100);
    let mut places: Vec<usize> = (0..shape.nodes * 2).map(|_| room(NODE)).collect();
    let mut free_blocks: Vec<usize> = (0..shape.nodes * 2).map(|_| room(0x30)).collect();
    let first_page = room(PAGE_BYTES);
    let quiet = shape.quiet;
    let mut nodes: Vec<usize> = Vec::new();
    let mut last_child: Vec<Option<usize>> = Vec::new();
    // A node whose brother nobody goes to: it is some node's other child.
    let mut aside = None;
    // SAFETY: all of it lies in the block above, whose parts were just cut out of it; the two heaps are of the test's own program.
    unsafe {
        put(next_page, room(PAGE_BYTES * (pages - 1)));
        put(page, first_page);
        put(page + 8, if quiet { 0 } else { 90 + random.below(11) as u32 });
        put(page + 12, 100u32);
        for i in 0..8 {
            put(pairs + i * 8, random.next());
        }
        put(base + 0x9FE_5F78, start);
        put(base + 0x9FE_64F0, start - BELOW);
        for i in 0..shape.nodes {
            let node = places.swap_remove(random.below(places.len()));
            let block = free_blocks.swap_remove(random.below(free_blocks.len()));
            let table = if quiet { 0 } else { random.below(3) };
            put(node, functions.as_ptr() as usize + table * TABLE * 8);
            put(node + 8, if quiet { 0x38u16 } else { random.next() as u16 & 0x3F });
            put(node + 0xA, u16::from(quiet || !random.once_in(6)));
            put(node + 0x10, if !quiet && i != 0 && random.once_in(12) { 7u8 } else { 6 });
            put(node + 0x11, if !quiet && random.once_in(5) { 7u8 } else { 6 });
            put(node + 0x12, if quiet || random.once_in(2) { 0u8 } else { random.below(4) as u8 });
            put(node + 0x13, random.below(4) as u8);
            put(node + 0x14, if quiet || !random.once_in(3) { 5u8 } else { random.below(0x33) as u8 });
            put(node + 0x15, random.below(4) as u8);
            put(node + 0x16, if quiet { 0u16 } else { (random.next() & random.next()) as u16 });
            put(node + 0x28, block);
            put(node + 0x54, u32::from(!quiet && random.once_in(2)));
            put(node + REFUSES, if !quiet && random.once_in(10) { 1 + random.below(3) as u8 } else { 0 });
            put(node + SAYS, random.below(3) as u8);
            put(block + 8, node);
            put(block + 0x10, spare);
            if !quiet {
                for _ in 0..random.below(3) {
                    let hearing = room(0x20);
                    put(hearing, listener);
                    put(hearing + 0x10, get::<usize>(node + 0x30));
                    put(node + 0x30, hearing);
                }
            }
            let name = if random.once_in(2) { node - start } else { node - start + BELOW | 1 << 31 } as u32;
            if let Some(other) = aside.take() {
                put(other + 0x1C, name);
            } else if i != 0 {
                let parent = match shape.chain {
                    0 => 0,
                    chain if random.below(chain) != 0 => i - 1,
                    _ => random.below(i),
                };
                if !quiet && get::<u8>(nodes[parent] + 0x14) == 0x11 && get::<usize>(nodes[parent] + 0x48) == 0 {
                    put(nodes[parent] + 0x48, node);
                    aside = Some(node).filter(|_| random.once_in(2));
                } else {
                    let at = last_child[parent].map_or(nodes[parent] + 0x18, |child| nodes[child] + 0x1C);
                    put(at, name);
                    last_child[parent] = Some(i);
                }
            }
            nodes.push(node);
            last_child.push(None);
        }
        put(stack, nodes[0]);
        put(state, 1.5f32);
        put(state + 8, stack);
        put(state + 0x18, pairs);
        put(state + 0x20, if quiet { 0 } else { random.below(5) as u16 });
        put(state + 0x22, 7u8);
    }
    assert!(free <= start + bytes);
    // SAFETY: the nodes just made.
    let blocks = nodes.iter().map(|&node| unsafe { get(node + 0x28) }).collect();
    let mut thread = vec![0usize; 0x400];
    thread[0x1240 / 8] = page;
    Tree { memory, _functions: functions, nodes, blocks, thread, iterator, state, whole }
}

type Walk = extern "win64" fn(usize, usize, usize) -> u32;

impl Tree {
    /// One call, with the game's thread block in place.
    fn once(&mut self, walk: impl FnOnce(usize, usize, usize) -> u32) -> u32 {
        let threads = [self.thread.as_ptr() as usize; 64];
        // SAFETY: the thread's own pointer to its blocks, put back before anything else runs. What is called in between has nothing of the thread's own.
        unsafe {
            let own: usize;
            std::arch::asm!("mov {}, gs:[0x58]", out(reg) own);
            std::arch::asm!("mov gs:[0x58], {}", in(reg) threads.as_ptr() as usize);
            let answer = walk(self.iterator, self.state, self.whole);
            std::arch::asm!("mov gs:[0x58], {}", in(reg) own);
            answer
        }
    }

    /// Comes again as often as a node refuses, and returns the answers.
    fn walk(&mut self, walk: Walk) -> Vec<u32> {
        let mut answers = Vec::new();
        CALL.store(0, Ordering::Relaxed);
        loop {
            let answer = self.once(|iterator, state, whole| walk(iterator, state, whole));
            answers.push(answer);
            if answer == 0 || answers.len() == 200 {
                return answers;
            }
            // SAFETY: the tree's own memory.
            unsafe {
                put(self.state + 4, answer);
                let stack: usize = get(self.state + 8);
                let node: usize = get(stack + get::<u32>(self.state + 0x10) as usize * 16);
                put(node + REFUSES, 0u8);
                put(self.iterator + 0x2A, u8::from(answers.len() % 3 == 0));
            }
        }
    }
}

/// The parts of the game's functions that need more of the game than a test has, made to say that they were called.
///
/// # Safety
/// `base` is the test's own copy of the program.
unsafe fn stand_ins(base: usize) {
    let jump = |to: usize| {
        let mut code = vec![0xFF, 0x25, 0, 0, 0, 0];
        code.extend_from_slice(&to.to_le_bytes());
        code
    };
    // Behind the way out for a buffer with nothing in it: `sub rsp, 20h; mov rax, weights; call rax; add rsp, 20h`, and to the end.
    let mut weighs_something = vec![0x48, 0x83, 0xEC, 0x20, 0x48, 0xB8];
    weighs_something.extend_from_slice(&(weights as *const () as usize).to_le_bytes());
    weighs_something.extend_from_slice(&[0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x20]);
    weighs_something.extend(jump(base + 0x4E4_9C21));
    for (at, code) in [
        (0x4E4_9080, jump(blends as *const () as usize)),
        (0x4E4_93A0, jump(weighs as *const () as usize)),
        (0x4E4_9280, jump(copies as *const () as usize)),
        (0x4E4_9790, jump(clears as *const () as usize)),
        (0x4DD_5CF0, jump(gives as *const () as usize)),
        (0x5030, jump(others as *const () as usize)),
        (0x60A0, jump(others as *const () as usize)),
        (0x4E4_99E5, weighs_something),
    ] {
        // SAFETY: by contract; the copy is writable.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (base + at) as *mut u8, code.len()) };
    }
}

/// Both walks of the same tree, and everything they leave behind. Returns the answers.
fn same_walk(base: usize, tree: &mut Tree, what: &str) -> Vec<u32> {
    // SAFETY: the function of the test's own copy of the program.
    let own: Walk = unsafe { std::mem::transmute(base + walk::WALK) };
    let before = tree.memory.clone();
    let (answers, called) = (tree.walk(own), calls());
    let after = tree.memory.clone();
    // Twice: without a trail, and along one.
    for time in ["the first time", "again"] {
        tree.memory.copy_from_slice(&before);
        assert_eq!(tree.walk(tree_walk), answers, "{what}, {time}: the answers");
        let calls = calls();
        if let Some(at) = calls.iter().zip(&called).position(|(a, b)| a != b).or((calls.len() != called.len()).then_some(calls.len().min(called.len()))) {
            panic!("{what}, {time}: call {} of {} and {}: {:x?}, not {:x?}", at / 4, calls.len() / 4, called.len() / 4, calls.chunks(4).nth(at / 4), called.chunks(4).nth(at / 4));
        }
        let other = tree.memory.iter().zip(&after).position(|(a, b)| a != b);
        assert_eq!(other, None, "{what}, {time}: the memory");
    }
    answers
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn trees_are_walked_as_the_game_walks_them() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    larp_loader::taken_for_own_program();
    let base = lay_out().base;
    same_code(base, &walk::CODE, walk::HASH).unwrap();
    // SAFETY: the test's own copy.
    unsafe { stand_ins(base) };
    BASE.store(base, Ordering::Release);
    OWN_WALK.store(base + walk::WALK, Ordering::Release);
    let mut random = Random(0x110E_D0C0_FFEE);
    let (mut paused, mut cut, mut called) = (0, 0, 0);
    for case in 0..6000 {
        let shape = Shape { nodes: 1 + random.below([8, 40, 90][case % 3]), chain: [0, 1, 2, 2, 8, 8][random.below(6)], quiet: case % 16 == 0 };
        let mut tree = plant(base, shape, &mut random);
        paused += usize::from(same_walk(base, &mut tree, &format!("tree {case}")).len() > 1);
        called |= calls().chunks_exact(4).fold(0, |all, call| all | 1 << call[0]);
    }
    // Longer ways down than the stack has room for.
    for case in 0..40 {
        let mut tree = plant(base, Shape { nodes: 330 + random.below(40), chain: 1 << 30, quiet: case % 2 == 0 }, &mut random);
        same_walk(base, &mut tree, &format!("chain {case}"));
        // SAFETY: the tree's own memory.
        cut += usize::from(unsafe { get::<u8>(tree.whole) } == 0);
    }
    println!("{paused} trees paused, {cut} chains cut off, calls of kinds {called:#b}");
    assert!(paused > 500 && cut > 10);
    assert_eq!(called, 0b11_1111_1111_1110, "each way out of the walk was taken");
}

#[test]
fn a_tree_of_quiet_nodes_needs_nothing_of_the_games() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    larp_loader::taken_for_own_program();
    // (Nothing is where the game has its functions: a call to one would end the test.)
    let image = Image::new(&[]);
    image.write(0x9FE_5F78, &[0; 8]);
    image.write(0x9FE_64F0, &[0; 8]);
    let mut random = Random(77);
    for (nodes, chain) in [(1, 1), (2, 1), (8, 0), (30, 2), (90, 1), (99, 1 << 30)] {
        let mut tree = plant(image.base, Shape { nodes, chain, quiet: true }, &mut random);
        for number in 7..10u8 {
            // SAFETY: the tree's own memory, and arguments as the game's.
            unsafe {
                put(tree.state + 0x22, number);
                put(get::<usize>(tree.thread.as_ptr() as usize + 0x1240) + 8, 0u32);
                assert_eq!(tree.once(|iterator, state, whole| walk::walk(image.base, iterator, state, whole)), 0);
                assert_eq!(get::<u8>(tree.whole), 1);
                for (&node, &block) in tree.nodes.iter().zip(&tree.blocks) {
                    assert_eq!((get::<u8>(node + 0x10), get::<u8>(node + 0x11), get::<u16>(node + 0xA), get::<u8>(node + 8)), (number, number, 1, 0));
                    assert_eq!((get::<u8>(block + 0x18), get::<u64>(block + 0x1C)), (1, 0));
                }
            }
            // A node's buffer is the one taken when it was reached: so they tell the order.
            let mut order: Vec<(usize, usize)> = tree.nodes.iter().zip(&tree.blocks).map(|(&node, &block)| (unsafe { get(block + 0x10) }, node)).collect();
            order.sort_unstable();
            let order: Vec<usize> = order.into_iter().map(|(_, node)| node).collect();
            assert_eq!(order[0], tree.nodes[0]);
            assert_eq!(trail::trail(tree.nodes[0]), order[..nodes.min(62)]);
        }
    }
}


/// Which walks the game's own function was given to go on with.
static GONE_ON: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn goes_on(_iterator: usize, state: usize, _whole: usize) -> u32 {
    GONE_ON.store(state, Ordering::Relaxed);
    77
}

#[test]
fn a_node_that_is_not_ready_pauses_the_walk_there() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    larp_loader::taken_for_own_program();
    let image = Image::new(&[]);
    image.write(0x9FE_5F78, &[0; 8]);
    image.write(0x9FE_64F0, &[0; 8]);
    BASE.store(image.base, Ordering::Release);
    OWN_WALK.store(goes_on as *const () as usize, Ordering::Release);
    let mut random = Random(0xA11_5EED);
    // `refuses`: 1 before its children are looked at, 2 when they are all done.
    for refuses in [1u8, 2] {
        for at in 0..6 {
            // A chain: node `at` has all that came before it on the stack.
            let mut tree = plant(image.base, Shape { nodes: 6, chain: 1 << 30, quiet: true }, &mut random);
            let node = tree.nodes[at];
            // SAFETY: the tree's own memory.
            unsafe {
                put(node + 8, 0x38 | u16::from(refuses));
                put(node + REFUSES, refuses);
            }
            CALL.store(0, Ordering::Relaxed);
            let answer = tree.once(|iterator, state, whole| tree_walk(iterator, state, whole));
            assert_eq!(answer, u32::from(refuses));
            assert_eq!(calls(), [if refuses == 1 { 3 } else { 2 }, node as u64, tree.iterator as u64, 0], "asked once, and nobody else");
            // SAFETY: the same.
            unsafe {
                let stack: usize = get(tree.state + 8);
                assert_eq!(get::<u32>(tree.state + 0x10) as usize, at, "the nodes above it wait");
                for (n, &above) in tree.nodes[..=at].iter().enumerate() {
                    assert_eq!((get::<usize>(stack + n * 16), get::<u8>(stack + n * 16 + 8)), (above, 0));
                }
                assert_eq!(get::<u16>(node + 0xA), 1, "its user was let go");
                assert_eq!(get::<u32>(tree.iterator + 8), 0, "it runs no more");
                let marks = |n: usize| (get::<u8>(tree.nodes[n] + 0x10), get::<u8>(tree.nodes[n] + 0x11));
                let reached = if refuses == 1 { at } else { 6 };
                for n in 0..6 {
                    let done = refuses == 2 && n > at;
                    assert_eq!(marks(n), (if n < reached { 7 } else { 6 }, if done { 7 } else { 6 }), "node {n}, refused at {at}");
                }
                // The caller comes again with the answer in the state: that is the game's own function's.
                put(tree.state + 4, answer);
            }
            let before = tree.memory.clone();
            assert_eq!(tree.once(|iterator, state, whole| tree_walk(iterator, state, whole)), 77);
            assert_eq!(GONE_ON.load(Ordering::Relaxed), tree.state);
            assert!(tree.memory == before, "ours leaves such a walk alone");
        }
    }
}

#[test]
fn code_of_another_build_is_left_alone() {
    let image = Image::new(&[]);
    for &(at, len) in &walk::CODE {
        image.write(at, &vec![0x90; len]);
    }
    assert!(place(image.base).unwrap_err().contains("not the code"));
    assert_eq!(image.read(walk::WALK, 6), [0x90; 6]);
    assert!(same_code(0x1000, &[(0, 16)], "").unwrap_err().contains("cannot be read"));
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn it_fits_the_program_and_goes_in_only_at_the_beginning() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let base = lay_out().base;
    let read = |at: usize, len: usize| {
        let mut bytes = vec![0; len];
        assert!(crate::engine::image::read(base + at, &mut bytes));
        bytes
    };
    // The three calls of the walk, and the four it makes for each node.
    for (from, to) in [
        (0x479_2107, walk::WALK),
        (0x4FB_AC3C, walk::WALK),
        (0x4FB_ACDB, walk::WALK),
        (0x11_103D, 0x4DA_26C0),
        (0x11_12BB, 0x4E4_8ED0),
        (0x11_12D4, 0x4DA_6F10),
    ] {
        let call = read(from, 5);
        assert_eq!(call[0], 0xE8, "+{from:#x}");
        assert_eq!((from + 5).wrapping_add_signed(i32::from_le_bytes(call[1..].try_into().unwrap()) as isize), to, "+{from:#x}");
    }
    // Any one byte of another build, in any part, and it stays out.
    for &(at, len) in &walk::CODE {
        for at in [at, at + len - 1] {
            let was = read(at, 1)[0];
            // SAFETY: the test's own copy of the program.
            unsafe { put(base + at, was ^ 1) };
            let before = read(walk::WALK, 0x4C1);
            assert!(place(base).unwrap_err().contains("not the code"), "+{at:#x}");
            assert_eq!(read(walk::WALK, 0x4C1), before);
            // SAFETY: the same.
            unsafe { put(base + at, was) };
        }
    }
    let before = read(walk::WALK, 0x4C1);
    place(base).unwrap();
    let after = read(walk::WALK, 0x4C1);
    assert_eq!((after[0], after[5]), (0xE9, 0xCC));
    assert_eq!(after[6..], before[6..]);
    assert!(place(base).is_err(), "only once");
}

/// Both walks, with the nodes in the caches and without. `cargo test --release ... -- --ignored --nocapture`, with `-C target-cpu=x86-64-v3` as releases have it.
#[test]
#[ignore = "a measurement; needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn how_long_it_takes() {
    use std::arch::x86_64::{_mm_clflush, _mm_lfence, _mm_mfence, _rdtsc};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    larp_loader::taken_for_own_program();
    // SAFETY: fences, and the clock.
    let clock = || unsafe {
        _mm_mfence();
        _mm_lfence();
        _rdtsc()
    };
    let forget = |at: usize, bytes: usize| {
        for line in (at & !63..at + bytes).step_by(64) {
            // SAFETY: memory of the test's own.
            unsafe { _mm_clflush(line as *const u8) };
        }
    };
    let base = lay_out().base;
    BASE.store(base, Ordering::Release);
    OWN_WALK.store(base + walk::WALK, Ordering::Release);
    // SAFETY: the function of the test's own copy of the program.
    let own_walk: Walk = unsafe { std::mem::transmute(base + walk::WALK) };
    let mut random = Random(0xBEEF_F00D);
    for (what, chain, own_steps) in [("trees", 3, false), ("trees, mostly chains", 20, false), ("trees with nothing for the loop itself", 3, true)] {
        const TREES: usize = 40;
        const NODES: usize = 30;
        let mut trees: Vec<Tree> = (0..TREES).map(|_| plant(base, Shape { nodes: NODES, chain, quiet: true }, &mut random)).collect();
        if own_steps {
            // Nodes of which three of the four functions are the game's: by their kind, and by a message they want.
            for &node in trees.iter().flat_map(|tree| &tree.nodes) {
                // SAFETY: the tree's own memory.
                unsafe {
                    put(node + 0x13, 0u8);
                    put(node + 0x14, 0x1Bu8);
                    put(node + 0x16, 0x8000u16);
                }
            }
        }
        let heaps: Vec<usize> = trees.iter().map(|tree| (tree.memory.as_ptr() as usize).next_multiple_of(0x100)).collect();
        // (New: not in the caches, and no walk before this one to know the order from.)
        for (cold, new) in [(100, true), (100, false), (25, false), (5, false), (0, false)] {
            let mut times = [Vec::new(), Vec::new()];
            for round in 0..1200 {
                let which = round & 1;
                for tree in &trees {
                    // SAFETY: the tree's own memory: another number for the walk, and all buffers free.
                    unsafe {
                        put(tree.state + 0x22, (round % 200 + 8) as u8);
                        put(get::<usize>(tree.thread.as_ptr() as usize + 0x1240) + 8, 0u32);
                    }
                    if random.below(100) < cold {
                        tree.nodes.iter().for_each(|&node| forget(node, 0x40));
                        tree.blocks.iter().for_each(|&block| forget(block, 0x28));
                        trail::forget_trail(tree.nodes[0], forget);
                    }
                    if new {
                        trail::drop_trail(tree.nodes[0]);
                    }
                }
                let mut time = 0;
                for (tree, &heap) in trees.iter_mut().zip(&heaps) {
                    // SAFETY: the two heaps of the test's own program: this tree's.
                    unsafe {
                        put(base + 0x9FE_5F78, heap);
                        put(base + 0x9FE_64F0, heap - BELOW);
                    }
                    let walk = [own_walk, tree_walk as Walk][which];
                    let begun = clock();
                    tree.once(|iterator, state, whole| walk(iterator, state, whole));
                    time += clock() - begun;
                }
                times[which].push(time);
            }
            let [own, ours] = times.each_mut().map(|times| {
                times.sort_unstable();
                times[times.len() / 2] as f64 / (TREES * NODES) as f64
            });
            let new = if new { ", never walked before" } else { "" };
            println!("{what}, {cold:3} % not in the caches{new}: {own:6.1} -> {ours:6.1} ticks of the clock a node, {:+.1} %", (ours / own - 1.0) * 100.0);
        }
    }
}
