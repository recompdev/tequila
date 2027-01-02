//! The walk here beside the engine's own, in the game's program itself (`TEQUILA_TEST_PROGRAM=<its exe>`).
//!
//! The engine's walk runs as it is over made-up scenes ([`scenes`]). The functions it calls for what changes state are stand-ins that write down each
//! call, with its arguments and what they point at, and answer from a small generator. Then all memory is put back and the walk here goes over the
//! same scene through the same stand-ins. Every call, in its order, and every byte of the scene and of the engine's data must be the same.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

use super::*;

#[path = "tests/scenes.rs"]
mod scenes;
#[path = "tests/stands.rs"]
mod stands;

use scenes::Maker;

/// The kind of thread that records.
const RECORDS: u32 = 4;
/// The engine's table of geometries: groups of sixteen places, and the bytes of a group and of a place.
const GROUPS: u64 = 1 << 10;
const GROUP: u64 = 0x790;
const PLACE: u64 = 0x78;

/// A small generator of the same numbers at every run.
#[derive(Clone)]
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 16) % n
    }
    /// So many times of a hundred.
    fn chance(&mut self, of_100: u64) -> bool {
        self.below(100) < of_100
    }
    fn float(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.below(1 << 20) as f32 / (1 << 20) as f32)
    }
    fn of<T: Copy>(&mut self, these: &[T]) -> T {
        these[self.below(these.len() as u64) as usize]
    }
}

fn mixed(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^ x >> 33
}

fn get<T: Copy>(at: u64) -> T {
    // SAFETY: memory of the test's own.
    unsafe { (at as *const T).read_unaligned() }
}

fn put<T>(at: u64, value: T) {
    // SAFETY: memory of the test's own.
    unsafe { (at as *mut T).write_unaligned(value) };
}

fn put_bytes(at: usize, bytes: &[u8]) {
    // SAFETY: memory of the test's own.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
}

/// One call of a stand-in: which, and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Call(&'static str, Vec<u64>);

impl Call {
    /// Which, and for the instances of strands and places also what of.
    fn is(&self) -> &'static str {
        let body = global(0x840_DBC0);
        match (self.0, &self.1[..]) {
            ("instance", [_, geometry, ..]) if *geometry == body => "instance, a body's",
            ("instance", [_, geometry, ..]) if (body..body + 0x80).contains(geometry) => "instance, beside a body",
            ("instance", [_, geometry, ..]) if *geometry == global(0x840_DB40) => "instance, the scene's",
            ("instance", [_, _, _, _, _, index, ..]) if *index != 0 => "instance, a strand or place",
            ("simple model", [_, _, _, _, index, ..]) if *index != 0 => "simple model, a strand",
            (what, _) => what,
        }
    }
}

/// What was said to the stand-ins, and what they answer from.
struct Said {
    calls: Vec<Call>,
    numbers: Numbers,
    instances: u32,
    /// Where the scenes are: a pointer to elsewhere is one to the caller's stack, and what is there counts.
    memory: std::ops::Range<u64>,
}

static SAID: Mutex<Said> = Mutex::new(Said { calls: Vec::new(), numbers: Numbers(1), instances: 0, memory: 0..0 });
static BASE: AtomicU64 = AtomicU64::new(0);
/// Nothing is written down (to measure).
static QUIET: AtomicBool = AtomicBool::new(false);
/// What some stand-ins answer: room for marked strands and build records, records of kind 9's pool and its models, bodies' pictures, another list for
/// the rows of entities with marked strands.
static STRAND_ROOM: AtomicU32 = AtomicU32::new(0);
static POOL_ROOM: AtomicU32 = AtomicU32::new(0);
static POOL_9: AtomicU64 = AtomicU64::new(0);
static MODELS_9: AtomicU64 = AtomicU64::new(0);
static PICTURES: AtomicU64 = AtomicU64::new(0);
static SPARE_ROWS: AtomicU64 = AtomicU64::new(0);
/// How often an entity's record was asked for, also where it goes without saying: the engine's walk asks for more of them, which tells the two apart.
static RECORDS_ASKED: AtomicU64 = AtomicU64::new(0);

fn global(rva: usize) -> u64 {
    BASE.load(Relaxed) + rva as u64
}

/// The program with the stand-ins in it, and the walk's places in it: as the engine has them, and with a tree's distance four times as far
/// ([`LEAST_LOAD`] pointed at another constant of the engine's).
struct Laid {
    base: usize,
    places: [&'static Places; 2],
}

/// The engine's 4.0.
const FOUR: usize = 0x5FC_6F88;

/// The walk's load of the least factor, as the engine has it (0) or of [`FOUR`] (1).
fn put_least(base: usize, which: usize) {
    put((base + LEAST_LOAD + 4) as u64, ([0x5FC_6ED8, FOUR][which] - (LEAST_LOAD + 8)) as u32);
}

/// The one all tests share that do not change it.
fn laid() -> &'static Laid {
    static LAID: OnceLock<Laid> = OnceLock::new();
    let laid = LAID.get_or_init(Laid::new);
    BASE.store(laid.base as u64, Relaxed);
    laid
}

impl Laid {
    fn new() -> Self {
        let base = crate::engine::program_tests::lay_out().base;
        for function in REPLACED.into_iter().chain(FADE_GETTERS) {
            assert!(known(base, function), "the function at +{:#x}, which is written again here", function.0);
        }
        let places = [0, 1].map(|which| {
            put_least(base, which);
            let places: &'static Places = Box::leak(Box::new(compared(base).unwrap()));
            assert_eq!((get::<f32>(places.body_least as u64), places.fades_known), ([1.0, 4.0][which], true));
            places
        });
        for (at, to) in stands::all(places[0]) {
            let mut jump = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            jump[6..].copy_from_slice(&to.to_le_bytes());
            put(at as u64, jump);
        }
        put_least(base, 0);
        Self { base, places }
    }
}

/// The thread's data as the engine's code finds it: its kind in the first block, and the mark that the block is there in that of the program's index.
/// The first block is this program's own. Where it is large enough to reach there, those places are another variable's, which nothing here uses.
/// Everything is as before once `f` is over.
fn as_the_engines<T>(base: usize, kind: u32, f: impl FnOnce() -> T) -> T {
    const INDEX: usize = 40;
    /// Where the walk's head asks for something else of the thread's, which is not there.
    const NOTHING: usize = 0x1448;
    let array: *mut usize;
    // SAFETY: the thread's own pointer to its blocks. It gets a list with a larger copy of the first one, so that this program's own thread-local data
    // goes on, until the pointer is put back.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly));
        let own = array.read();
        let bytes = own_block();
        // (For good: what this thread does at its end may be told of data that is in it.)
        let copy = Box::leak(vec![0u128; (bytes + 0x2000) / 16].into_boxed_slice()).as_mut_ptr() as usize;
        std::ptr::copy_nonoverlapping(own as *const u8, copy as *mut u8, bytes);
        let borrowed = [(copy + THREAD_KIND, u64::from(kind)), (copy + NOTHING, 0)].map(|(at, value)| {
            let was = get::<u64>(at as u64);
            put(at as u64, value);
            (at as u64, value, was)
        });
        let ready = [1u64; 4];
        let mut list = [0usize; INDEX + 1];
        (list[0], list[INDEX]) = (copy, ready.as_ptr() as usize);
        put(Places::at(base, 0, false).thread_index as u64, INDEX as u32);
        std::arch::asm!("mov gs:[0x58], {}", in(reg) list.as_ptr(), options(nostack));
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        std::arch::asm!("mov gs:[0x58], {}", in(reg) array, options(nostack));
        let untouched = borrowed.iter().all(|&(at, value, _)| get::<u64>(at) == value);
        borrowed.into_iter().for_each(|(at, _, was)| put(at, was));
        std::ptr::copy_nonoverlapping(copy as *const u8, own as *mut u8, bytes);
        assert!(untouched, "the borrowed places are somebody's");
        answer.unwrap_or_else(|why| std::panic::resume_unwind(why))
    }
}

/// The bytes of this program's own thread-local data, by its header.
fn own_block() -> usize {
    // SAFETY: the running program's own headers.
    unsafe {
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) as usize;
        let header = module + ((module + 0x3C) as *const u32).read() as usize;
        let tls = module + ((header + 24 + 112 + 8 * 9) as *const u32).read() as usize;
        let [from, to] = (tls as *const [usize; 2]).read();
        to - from + ((tls + 32) as *const u32).read() as usize
    }
}

/// Memory for one scene, dealt from its begin.
struct Room {
    base: u64,
    bytes: u64,
    used: u64,
}

impl Room {
    fn new(bytes: usize) -> Self {
        // SAFETY: memory of the test's own, for good.
        let base = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
        assert_ne!(base, 0);
        Self { base, bytes: bytes as u64, used: 0x40 }
    }
    fn take(&mut self, bytes: u64) -> u64 {
        let at = self.base + self.used;
        self.used += bytes.next_multiple_of(0x40);
        assert!(self.used <= self.bytes, "the scene is too large for the test");
        at
    }
    fn all(&self) -> std::ops::Range<u64> {
        self.base..self.base + self.used
    }
    fn bytes(&self) -> &[u8] {
        // SAFETY: the memory of this room, which nothing else writes while it is looked at.
        unsafe { std::slice::from_raw_parts(self.base as *const u8, self.used as usize) }
    }
    /// No processor has any of it in a cache any more.
    fn out_of_the_caches(&self) {
        use std::arch::x86_64::{_mm_clflush, _mm_mfence};
        // SAFETY: lines of this room.
        unsafe {
            self.all().step_by(0x40).for_each(|line| _mm_clflush(line as *const u8));
            _mm_mfence();
        }
    }
    /// Empty and all noughts again.
    fn clear(&mut self) {
        // SAFETY: as above.
        unsafe { std::ptr::write_bytes(self.base as *mut u8, 0, self.used as usize) };
        self.used = 0x40;
    }
}

/// The engine's own data the walk reads or writes, put back and compared with the scene's.
const DATA: [std::ops::Range<usize>; 2] = [0x840_6380..0x840_64A0, 0x840_D800..0x840_DD00];

fn data(base: usize) -> Vec<u8> {
    // SAFETY: the test's own image.
    DATA.into_iter().flat_map(|of| unsafe { std::slice::from_raw_parts((base + of.start) as *const u8, of.len()) }).copied().collect()
}

fn put_data(base: usize, mut bytes: &[u8]) {
    for of in DATA {
        let (these, rest) = bytes.split_at(of.len());
        put_bytes(base + of.start, these);
        bytes = rest;
    }
}

/// Who walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Engine,
    Alone,
    Helped,
}

fn walks(laid: &'static Laid, who: Who, scene: u64, least: usize) {
    helpers::take(who == Who::Helped);
    match who {
        // SAFETY: the engine's walk with its argument, on a thread that looks like one of its own.
        Who::Engine => unsafe { std::mem::transmute::<usize, extern "system" fn(u64)>(laid.base + WALK)(scene) },
        Who::Alone | Who::Helped => ours::run(laid.places[least], scene as usize, RECORDS),
    }
}

/// What a walk leaves: the calls, and the memory of the scene and of the engine.
#[derive(PartialEq)]
struct Left {
    calls: Vec<Call>,
    room: Vec<u8>,
    data: Vec<u8>,
}

impl Left {
    fn before(laid: &Laid, room: &Room) -> Self {
        Self { calls: vec![], room: room.bytes().to_vec(), data: data(laid.base) }
    }

    /// The memory as it was before, and the stand-ins at their begin.
    fn put_back(&self, laid: &Laid, room: &Room, seed: u64) {
        put_bytes(room.base as usize, &self.room);
        put_data(laid.base, &self.data);
        *SAID.lock().unwrap() = Said { calls: vec![], numbers: Numbers(mixed(seed + 77) | 1), instances: 100, memory: room.all() };
    }

    /// What a walk of `who` makes of it. Every other scene is one with trees that go farther.
    fn after(&self, laid: &'static Laid, room: &Room, seed: u64, who: Who, scene: u64) -> Self {
        self.put_back(laid, room, seed);
        let least = seed as usize & 1;
        put_least(laid.base, least);
        walks(laid, who, scene, least);
        Self { calls: std::mem::take(&mut SAID.lock().unwrap().calls), ..Self::before(laid, room) }
    }
}

/// Where two walks part, for the one who has to find out why.
fn difference(engine: &Left, ours: &Left, room: &Room) -> String {
    let mut text = String::new();
    if let Some(i) = (0..engine.calls.len().max(ours.calls.len())).find(|&i| engine.calls.get(i) != ours.calls.get(i)) {
        let _ = writeln!(text, "call {i} of {} and {}:", engine.calls.len(), ours.calls.len());
        for k in i.saturating_sub(3)..=i {
            let _ = writeln!(text, "  {k} the engine's {:x?}\n  {k} ours         {:x?}", engine.calls.get(k), ours.calls.get(k));
        }
        // What the record and the entity of the next call hold, where it names one.
        for at in [engine, ours].iter().filter_map(|of| of.calls.get(i)).flat_map(|c| &c.1).filter(|x| room.all().contains(x)) {
            let _ = write!(text, "  {at:#x}: {:x?}", get::<[u64; 3]>(*at));
            if room.all().contains(&get(*at)) {
                let _ = write!(text, "; as a record, of kind {:#x}: {:02x?}", get::<u8>(get::<u64>(*at) + 0x138), get::<[u8; 0x20]>(get::<u64>(*at) + 0x110));
            }
            let _ = writeln!(text);
        }
    }
    let first = |a: &[u8], b: &[u8]| a.iter().zip(b).position(|(a, b)| a != b);
    let _ = writeln!(text, "first other byte: of the scene {:x?}, of the engine's {:x?}", first(&engine.room, &ours.room), first(&engine.data, &ours.data));
    text
}

/// Scenes with every kind of entity: the calls and the memory are the engine's, alone and with the helper.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_walk_is_the_engines_call_by_call_and_byte_by_byte() {
    let laid = laid();
    let scenes: u64 = std::env::var("TEQUILA_TEST_SCENES").ok().and_then(|n| n.parse().ok()).unwrap_or(1000);
    let from: u64 = std::env::var("TEQUILA_TEST_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut room = Room::new(64 << 20);
    let mut seen = std::collections::BTreeMap::<&'static str, usize>::new();
    let mut forms = std::collections::BTreeSet::new();
    as_the_engines(laid.base, RECORDS, || {
        for seed in from..scenes {
            let mut maker = Maker::new(&mut room, laid.base as u64, seed, 12);
            let records = maker.n.of(&[0u64, 1, 3, 20, 64, 65, 130, 300]);
            let scene = maker.scene(records);
            let before = Left::before(laid, &room);
            let engine = before.after(laid, &room, seed, Who::Engine, scene);
            engine.calls.iter().for_each(|call| *seen.entry(call.is()).or_default() += 1);
            // (A limit the processor does not reach runs its widest form.)
            for (who, limit) in [(Who::Alone, 1), (Who::Alone, 8), (Who::Alone, lanes::N), (Who::Helped, lanes::N)] {
                lanes::limit(limit);
                let form = lanes::form().0;
                let ours = before.after(laid, &room, seed, who, scene);
                assert!(ours == engine, "scene {seed}, {records} records, {who:?}, {form}: {}", difference(&engine, &ours, &room));
                forms.insert(form);
            }
        }
    });
    let helped = helpers::LOOKED.load(Relaxed);
    println!("{scenes} scenes, {helped} blocks looked at by the helper; the strands by {forms:?}; the same calls: {seen:?}");
    assert!(lanes::forms().iter().all(|(name, _)| scenes <= from || forms.contains(name)), "only {forms:?}");
    if from == 0 && scenes >= 1000 {
        let few: Vec<_> = stands::CALLS.iter().filter(|what| seen.get(*what).is_none_or(|&n| n < 20)).collect();
        assert!(few.is_empty() && helped > 100, "the scenes do not ask for enough of {few:?}");
    }
}

/// Put in as in the game: at the walk's entry a thread that records is in the walk here, and any other in the engine's, which is as it was.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn at_its_entry_only_a_thread_that_records_is_in_the_walk_here() {
    larp_loader::taken_for_own_program();
    let laid = Laid::new();
    BASE.store(laid.base as u64, Relaxed);
    let mut room = Room::new(64 << 20);
    let scene = Maker::new(&mut room, laid.base as u64, 5, 12).scene(300);
    let before = Left::before(&laid, &room);
    // What a thread of this kind leaves of the scene, and how many records of entities were asked for.
    let enter = |kind: u32| {
        before.put_back(&laid, &room, 3);
        RECORDS_ASKED.store(0, Relaxed);
        as_the_engines(laid.base, kind, || {
            assert_eq!(laid.places[0].thread_kind(), Some(kind));
            // SAFETY: the walk's entry, with its argument.
            unsafe { std::mem::transmute::<usize, extern "system" fn(u64)>(laid.base + WALK)(scene) };
        });
        let calls = std::mem::take(&mut SAID.lock().unwrap().calls);
        (Left { calls, ..Left::before(&laid, &room) }, RECORDS_ASKED.load(Relaxed))
    };
    let [(engine, asked), (others, others_asked)] = [RECORDS, 1].map(enter);
    assert!(engine.calls.len() > 500, "a scene with {} calls", engine.calls.len());
    helpers::take(false);
    // SAFETY: the test's own image, of which nothing else runs.
    if let Err(why) = unsafe { super::put(laid.base) } {
        // Every change of the engine was put in before, by another test in this process: there is one walk in a process.
        assert_eq!(why, "it is in already");
        return;
    }
    let [(ours, fewer), (left, as_many)] = [RECORDS, 1].map(enter);
    assert!(ours == engine, "{}", difference(&engine, &ours, &room));
    assert!(left == others, "{}", difference(&others, &left, &room));
    assert!(fewer < asked && as_many == others_asked, "{fewer} of {asked}, {as_many} of {others_asked}: the wrong walk");
}

/// Another change in any of the code that is written again keeps the engine's walk; one of the load that is followed does not.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn it_stands_back_from_other_code() {
    let base = crate::engine::program_tests::lay_out().base;
    assert!(compared(base).is_ok());
    let with = |at: usize, f: &dyn Fn()| {
        let was = get::<u8>((base + at) as u64);
        put((base + at) as u64, !was);
        f();
        put((base + at) as u64, was);
    };
    for (at, len, _) in REPLACED {
        for at in [at, at + len / 2, at + len - 1] {
            with(at, &|| assert!(compared(base).is_err_and(|why| why.contains("other code")), "+{at:#x}"));
        }
    }
    with(LEAST_LOAD, &|| assert!(compared(base).is_err()));
    for (at, ..) in FADE_GETTERS {
        with(at, &|| assert!(!compared(base).unwrap().fades_known, "a helper leaves the strands' fade to the getters"));
    }
    // A load of something that is no factor, or from outside the program.
    for to in [0x5FC_6EDC - (LEAST_LOAD + 8), 0x7000_0000] {
        put((base + LEAST_LOAD + 4) as u64, to as u32);
        assert!(compared(base).is_err_and(|why| why.contains("no factor")));
    }
    put_least(base, 1);
    assert_eq!(get::<f32>(compared(base).unwrap().body_least as u64), 4.0);
}

/// How long the walk takes over a large scene that is in no cache: the engine's code, ours, and ours with the helper, by turns. The stand-ins do
/// little, so this is the walk's own time without the functions it calls.
#[test]
#[ignore = "a measurement (TEQUILA_TEST_PROGRAM, --release)"]
fn how_long_the_walk_takes() {
    let records: u64 = std::env::var("TEQUILA_TEST_RECORDS").ok().and_then(|n| n.parse().ok()).unwrap_or(10_000);
    let laid = laid();
    let mut room = Room::new(256 << 20);
    let mut maker = Maker::new(&mut room, laid.base as u64, 5, 1500);
    // Mostly plain entities; some composites and simple ones, strands and built kinds.
    const KINDS: [u8; 20] = [5, 5, 5, 5, 5, 5, 5, 5, 7, 7, 11, 11, 1, 1, 1, 6, 0x1B, 4, 10, 0];
    let scene = maker.lists_of(records, |m, record| {
        let kind = m.n.of(&KINDS);
        m.entity(record, kind);
    });
    // The entities lie in memory in another order than in the lists.
    for at in [0x9C, 0xAC] {
        let (n, list) = (u64::from(get::<u32>(scene + at)), get::<u64>(scene + at + 4));
        for i in (1..n).rev() {
            let (a, b) = (list + 0x18 * i, list + 0x18 * maker.n.below(i + 1));
            let (x, y) = (get::<u64>(a), get::<u64>(b));
            put(a, y);
            put(b, x);
        }
    }
    QUIET.store(true, Relaxed);
    let before = Left::before(laid, &room);
    let mut took = [const { Vec::new() }; 3];
    as_the_engines(laid.base, RECORDS, || {
        for round in 0..60 {
            for turn in 0..3 {
                let who = (round + turn) % 3;
                before.put_back(laid, &room, 5);
                put_least(laid.base, 0);
                room.out_of_the_caches();
                let from = std::time::Instant::now();
                walks(laid, [Who::Engine, Who::Alone, Who::Helped][who], scene, 0);
                took[who].push(from.elapsed().as_secs_f64() * 1000.0);
            }
        }
    });
    QUIET.store(false, Relaxed);
    println!("{records} records, {} MiB, {}", room.used >> 20, lanes::form().0);
    for (who, mut took) in ["the engine's", "ours", "ours, helped"].into_iter().zip(took) {
        took.sort_by(f64::total_cmp);
        println!("{who:>14}: {:.2} ms (least {:.2}, 9 of 10 {:.2})", took[took.len() / 2], took[0], took[took.len() * 9 / 10]);
    }
    println!("blocks looked at by the helper: {} of {}", helpers::LOOKED.load(Relaxed), records.div_ceil(ours::BLOCK.into()) * 60);
}
