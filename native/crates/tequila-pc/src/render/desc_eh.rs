//! The engine's shared tables of views are filled as a whole (`docs/PC_RENDER.md`, "Copies of records").
//!
//! The engine has 62 tables that the passes of a frame share, and fills each once a frame, some 4,500 entries in all. Its function for that
//! ([`FILL`]) goes entry by entry: it calls a second one, which has the device copy a record, and we listen to that one too
//! ([`super::hooks`]). So each entry was told to [`super::views`] twice, by the device ([`Writer::copied`]) and by who listens, and a view of its
//! own (one entry in eight) was made twice, one right after the other from the same words. Other recorders wait for the table meanwhile
//! (`engine/tables.rs`).
//!
//! Here the records are gathered first, in the engine's order, and handed over as one copy for each stretch of entries. What the engine still has to
//! bring to the card is brought at the same place in that order ([`Engine::record`]).
//!
//! After EngineHook's `fill/descriptors` (dfd0ad8, `descriptors/walk.rs`, `fill_shared` and `FillBatch::submit_shared`; GPL-3.0-or-later): one batch for a shared
//! table in place of a copy for each record. Its fills of the draws' own tables have nothing to do here, since the flushes that call them are replaced
//! ([`super::recorder`]).
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Acquire, Ordering::Relaxed};

use super::engine::{Engine, Entry, Pipe};
use super::hooks;
use super::recorder::Renderer;
use super::records::Words;
use super::views::{TITLE, Writer};
use crate::title::get;

/// The engine's function: a context, and what it keeps of a table (its layout at +8, the address of its first record at +0x10).
const FILL: usize = 0x4FD_29E0;
/// `push r15; push r14; push r12; push rsi; push rdi; push rbp; push rbx; sub rsp, 20h`
const BEGINS: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20];
const LAYOUT: usize = 8;
const FIRST: usize = 0x10;
/// In a layout, whose address has two bits of something else: how many lines there are of shader views, of unordered ones and of constants, and the
/// lines. (Of the first two kinds there are two counts each. A draw's own table has only the second ones: [`super::engine::TableLayout::lines`].)
const COUNTS: [[usize; 2]; 2] = [[0xa, 0xb], [0xc, 0xd]];
const CONSTANTS: usize = 0xf;
const LINES: usize = 0x18;
/// A line has ten bits for an entry's number.
const ENTRIES: usize = 1024;
/// Bytes of a record.
const RECORD: usize = size_of::<Words>();

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static TABLES: OnceLock<Tables> = OnceLock::new();

struct Tables {
    r: &'static Renderer,
    writer: Writer,
}

/// The records for one table, each at its entry's number.
struct Gathered {
    words: Box<[Words]>,
    /// A bit for each entry that has one.
    has: [u64; ENTRIES / 64],
}

thread_local! {
    /// This thread's, while no table is being filled.
    static GATHERED: Cell<Option<Gathered>> = const { Cell::new(None) };
}

impl Gathered {
    /// (Nobody reads words of an entry without its bit, so those of the table before may stay.)
    fn anew() -> Self {
        let mut all = GATHERED.take().unwrap_or_else(|| Gathered { words: vec![[0; 8]; ENTRIES].into(), has: [0; ENTRIES / 64] });
        all.has = [0; ENTRIES / 64];
        all
    }

    /// Of two for one entry the last one stays, as in the table.
    #[inline]
    fn put(&mut self, entry: usize, words: Words) {
        if let Some(to) = self.words.get_mut(entry) {
            *to = words;
            self.has[entry / 64] |= 1 << (entry % 64);
        }
    }

    #[inline]
    fn has(&self, entry: usize) -> bool {
        self.has.get(entry / 64).is_some_and(|bits| bits >> (entry % 64) & 1 != 0)
    }

    /// The first entry from `at` on that has a record; with all bits in `other`, that has none.
    #[inline]
    fn next(&self, at: usize, other: u64) -> Option<usize> {
        let mut word = at / 64;
        let mut bits = (self.has.get(word)? ^ other) & u64::MAX << (at % 64);
        while bits == 0 {
            word += 1;
            bits = self.has.get(word)? ^ other;
        }
        Some(64 * word + bits.trailing_zeros() as usize)
    }

    /// Entries in a row, and their records.
    fn stretches(&self) -> impl Iterator<Item = (usize, &[Words])> {
        let mut at = 0;
        std::iter::from_fn(move || {
            let from = self.next(at, 0)?;
            at = self.next(from, u64::MAX).unwrap_or(ENTRIES);
            Some((from, self.words.get(from..at)?))
        })
    }
}

/// Does what the engine's function does for a table. How many lines there were; `None`: nothing was done, the table is none that is known here.
///
/// # Safety
/// `ctx` is a context of the engine's, on the thread that records into it, and `table` what the engine keeps of a table that this thread may write.
unsafe fn fill(engine: &Engine, writer: &Writer, ctx: usize, table: usize) -> Option<usize> {
    // SAFETY: the caller's: the engine's variable for its first persistent record, the table's two fields, its layout, and records that are bound to
    // the context's slots (or stand for nothing there), as the engine's own function reads them.
    unsafe {
        let (first, layout, to) = (get::<usize>(engine.views), get::<usize>(table + LAYOUT) & !3, get::<usize>(table + FIRST));
        let place = to.checked_sub(first)?;
        if first == 0 || layout == 0 || place % RECORD != 0 || place / RECORD + ENTRIES > TITLE as usize {
            return None;
        }
        let count = |at: usize| usize::from(get::<u8>(layout + at));
        let [shader, unordered] = COUNTS.map(|two| two.map(count).iter().sum());
        let mut all = Gathered::anew();
        let mut line = layout + LINES;
        for (kind, lines) in [shader, unordered, count(CONSTANTS)].into_iter().enumerate() {
            for _ in 0..lines {
                let word = get::<u32>(line);
                line += 4;
                let entry = word >> 16 & 0x3ff;
                let null = if word & 0x8000 != 0 { 4 } else { (word >> 12 & 3) as usize };
                let record = engine.record(ctx, Pipe::Graphics, kind, Entry { slot: (word & 0x7ff) as usize, entry, null });
                if record != 0 {
                    all.put(entry as usize, get::<Words>(record as usize));
                } else if !all.has(entry as usize) {
                    // (The device copies nothing from nowhere: what is in the table stays, and is told again.)
                    all.put(entry as usize, get::<Words>(to + RECORD * entry as usize));
                }
            }
        }
        for (entry, words) in all.stretches() {
            writer.copied((to + RECORD * entry) as u64, words.as_ptr() as u64, words.len() as u32);
        }
        GATHERED.set(Some(all));
        Some((line - layout - LINES) / 4)
    }
}

/// In place of the engine's function. What is not known here, or went wrong, it does itself: whatever was brought to the card by then it finds so.
extern "system" fn filled(ctx: usize, table: usize) {
    if let Some(t) = TABLES.get() {
        // SAFETY: a call of the engine's: its context, which this thread has, and its table.
        match catch_unwind(AssertUnwindSafe(|| unsafe { fill(&t.r.engine, &t.writer, ctx, table) })) {
            Ok(Some(lines)) => {
                t.r.counts.ready_written.fetch_add(lines as u64, Relaxed);
                return;
            }
            Ok(None) => t.r.why("a shared table outside the engine's heap"),
            Err(_) => t.r.why("a panic in the filling of a shared table"),
        }
    }
    // SAFETY: what the detour left there: the engine's function, with this signature.
    let original: extern "system" fn(usize, usize) = unsafe { std::mem::transmute(ORIGINAL.load(Acquire)) };
    original(ctx, table);
}

/// Behind [`hooks::install`]. The engine is fit to run without this: whatever is in the way, it fills its tables itself then.
///
/// # Safety
/// As [`super::start::install`].
pub(super) unsafe fn install(base: usize) {
    if !super::dlss_inputs::says("LARP_PC_DESC_EH") {
        tracing::info!("PC renderer: the engine fills its shared tables itself, entry by entry (LARP_PC_DESC_EH)");
        return;
    }
    let Some(r) = hooks::pt_renderer() else { return };
    if TABLES.set(Tables { r, writer: Writer::new(r.views.clone(), r.engine.views) }).is_err() {
        return;
    }
    // SAFETY: the caller's: code of the image that nobody runs yet. The bytes are compared before they are changed; they are whole instructions
    // without branches or operands relative to them, and nothing jumps among them.
    match unsafe { larp_loader::detour(base + FILL, &BEGINS, &[], filled as *const () as usize, &ORIGINAL) } {
        Ok(()) => tracing::info!("PC renderer: the engine's shared tables are filled as a whole (LARP_PC_DESC_EH=0: entry by entry)"),
        Err(why) => tracing::warn!(%why, "PC renderer: the engine fills its shared tables itself, entry by entry"),
    }
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::render::decode;
    use crate::render::engine::{CONSTANT_RECORD, VIEW_RECORD, at};
    use crate::render::files::Files;
    use crate::render::records::{self, Shapes};
    use crate::render::space::Space;
    use crate::render::testgpu::Gpu;
    use crate::render::textures::Textures;
    use crate::render::views::{Mapped, Views, WORDS};

    const MEMORY: u64 = 9 << 30;
    const CONTEXT: usize = 0x7400;
    /// Where the tables of the tests lie among the records.
    const HERE: usize = 330_000;
    /// A slot whose bytes are not on the card yet has this many.
    const LATE: u16 = 48;

    thread_local! {
        /// The slots whose bytes this thread had brought to the card, in turn.
        static BROUGHT: Cell<Vec<(usize, usize)>> = const { Cell::new(Vec::new()) };
    }

    extern "system" fn nothing(_: usize) {}
    extern "system" fn bring<const N: usize>(_: usize, slot: usize, object: usize, bytes: usize) -> usize {
        assert_eq!(bytes, usize::from(LATE));
        let mut all = BROUGHT.take();
        all.push((N, slot));
        BROUGHT.set(all);
        // (The object it makes lies behind the one that was there.)
        object + 0x40
    }
    extern "system" fn not_here(_: usize, _: usize, _: usize, _: usize) -> usize {
        panic!("the shared tables ask the graphics context's functions alone")
    }
    extern "system" fn no_pipeline(_: *const u8, _: u8) -> usize {
        0
    }
    extern "system" fn no_location(_: *mut [u64; 6], _: *const [u16; 3], _: u32, _: u32, _: u32, _: usize) {}
    extern "system" fn no_address(_: usize) -> u64 {
        0
    }
    extern "system" fn no_query(_: usize, _: u32, _: usize) -> u32 {
        0
    }
    extern "system" fn no_end(_: usize, _: usize, _: u32) {}

    /// A stretch of the engine's memory.
    struct Memory(Box<[u64]>);

    impl Memory {
        fn new(bytes: usize) -> Self {
            Self(vec![0; bytes.div_ceil(8)].into())
        }
        fn at(&self) -> usize {
            self.0.as_ptr() as usize
        }
        fn put<T>(&self, at: usize, value: T) {
            assert!(at + size_of::<T>() <= 8 * self.0.len());
            // SAFETY: inside of this memory, which only its test uses.
            unsafe { ((self.at() + at) as *mut T).write_unaligned(value) }
        }
    }

    /// The parts of the engine that take part.
    struct Desk {
        gpu: Gpu,
        views: Arc<Views>,
        writer: Writer,
        engine: Engine,
        /// The persistent records, the variable with their address, and the records that stand for nothing with theirs.
        records: Memory,
        _variables: Memory,
        nulls: Memory,
        ctx: Memory,
    }

    impl Desk {
        fn new() -> Option<Desk> {
            let gpu = Gpu::get()?;
            let d = &gpu.device;
            let space = Arc::new(Space::new(d).unwrap());
            space.hold(MEMORY, 1 << 20).unwrap();
            let tables = Arc::new(Mapped::new(d, WORDS + 65536).unwrap());
            let views = Views::new(d, space, Arc::new(Textures::new(d).unwrap()), tables, Files::new(d).unwrap()).unwrap();
            let (records, variables, nulls) = (Memory::new(RECORD * TITLE as usize), Memory::new(8), Memory::new(16 * 8 + 16 * RECORD));
            variables.put(0, records.at());
            (0..16).for_each(|n| {
                nulls.put(8 * n, nulls.at() + 128 + RECORD * n);
                nulls.put(128 + RECORD * n, read(MEMORY + 256 * n as u64, 16, records::NOWHERE));
            });
            let engine = Engine {
                take: nothing,
                take_async: nothing,
                resolve: [bring::<0>, bring::<1>, not_here, not_here],
                pipeline: no_pipeline,
                views: variables.at(),
                views_delta: 0,
                nulls: [nulls.at(), nulls.at() + 48, nulls.at() + 96],
                depth_states: 0,
                quad_indices: 0,
                fan_indices: 0,
                trackers: 0,
                location: no_location,
                address_of: no_address,
                query_begins: no_query,
                query_ends: no_query,
                query_ended: no_end,
                time_ended: no_end,
            };
            let writer = Writer::new(views.clone(), engine.views);
            Some(Desk { gpu, views, writer, engine, records, _variables: variables, nulls, ctx: Memory::new(CONTEXT) })
        }

        fn record(&self, place: usize) -> usize {
            self.records.at() + RECORD * place
        }

        /// The engine writes a view into its persistent place.
        fn writes(&self, place: usize, words: Words) {
            self.records.put(RECORD * place, words);
            // SAFETY: a record of the test's, just written.
            unsafe { self.views.record(place as u32, self.record(place) as u64) };
        }

        /// The engine's function, line for line, with what stands in its way: the device's copy, and who listens to it.
        fn engine_fills(&self, table: usize) -> usize {
            type Store = extern "system" fn(&Desk, u64, u64);
            extern "system" fn device(d: &Desk, to: u64, from: u64) {
                if to != 0 && from != 0 {
                    d.writer.copied(to, from, 1);
                }
            }
            extern "system" fn store(d: &Desk, to: u64, from: u64) {
                black_box(device as Store)(d, to, from);
                static LISTENED: AtomicU64 = AtomicU64::new(0);
                assert!(catch_unwind(AssertUnwindSafe(|| {
                    LISTENED.fetch_add(1, Relaxed);
                    let place = (to as usize - d.records.at()) / RECORD;
                    // SAFETY: a record of the test's, just written.
                    unsafe { d.views.entry(place as u32, to) };
                }))
                .is_ok());
            }
            // SAFETY: a table of the test's and its context.
            unsafe {
                let (layout, to) = (get::<usize>(table + LAYOUT) & !3, get::<usize>(table + FIRST));
                let count = |at: usize| usize::from(get::<u8>(layout + at));
                let kinds = [count(0xa) + count(0xb), count(0xc) + count(0xd), count(0xf)];
                let lines = kinds.iter().enumerate().flat_map(|(kind, &n)| (0..n).map(move |_| kind));
                for (i, kind) in lines.enumerate() {
                    let word = get::<u32>(layout + 0x18 + 4 * i);
                    let null = if word & 0x8000 != 0 { 4 } else { (word >> 12 & 3) as usize };
                    let from = self.engine.record(self.ctx.at(), Pipe::Graphics, kind, Entry { slot: (word & 0x7ff) as usize, entry: 0, null });
                    black_box(store as Store)(self, to as u64 + 32 * u64::from(word >> 16 & 0x3ff), from);
                }
                kinds.iter().sum()
            }
        }

        fn we_fill(&self, table: usize) -> Option<usize> {
            // SAFETY: a table of the test's and its context.
            unsafe { fill(&self.engine, &self.writer, self.ctx.at(), table) }
        }

        /// Everything a program or the recorder can find out about a place, with its own number taken out.
        fn shown(&self, place: u32) -> impl PartialEq + std::fmt::Debug + use<> {
            let v = &self.views;
            let of = v.of(place);
            // SAFETY: a record of the test's.
            let (view, words) = (descriptor(v.pt_plain(of).ptr), unsafe { get::<Words>(self.record(place as usize)) });
            (of.wrapping_sub(if of == place { place } else { 0 }), of == place, view, words, v.bytes(of), v.bytes_in(of), v.shift(of), v.is_short(of), v.texture_in(of))
        }
    }

    /// What the driver made of a view, where its heap for the processor alone is memory (`None`: it is not).
    fn descriptor(at: usize) -> Option<[u64; 4]> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
        // SAFETY: asks about an address, whatever is there; and memory that is.
        unsafe {
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let known = VirtualQuery(at as *const _, &mut m, size_of_val(&m)) != 0;
            (known && m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0).then(|| get::<[u64; 4]>(at))
        }
    }

    /// A raw view for shaders to read, `first` written to `origin`.
    fn read(address: u64, dwords: u32, origin: u32) -> Words {
        let mut d = [0; 16];
        (d[0], d[1], d[2], d[6], d[8]) = (39, decode::BUFFER, 0x1688, dwords, 1);
        (d[10], d[11]) = (address as u32, (address >> 32) as u32);
        records::placed(&Shapes::new(1), false, &[1; 14], &d, origin).unwrap()
    }

    fn line(slot: usize, entry: usize, null: usize) -> u32 {
        (slot | if null == 4 { 0x8000 } else { null << 12 } | entry << 16) as u32
    }

    /// What the engine keeps of a table at `place`, and its layout behind it.
    fn table(d: &Desk, place: usize, counts: [u8; 5], lines: &[u32]) -> Memory {
        assert_eq!(counts.iter().map(|&n| usize::from(n)).sum::<usize>(), lines.len());
        let m = Memory::new(0x20 + LINES + 4 * lines.len());
        // (The two low bits are not the address's.)
        m.put(LAYOUT, m.at() + 0x20 + 2);
        m.put(FIRST, d.record(place));
        [0xa, 0xb, 0xc, 0xd, 0xf].into_iter().zip(counts).for_each(|(at, n)| m.put(0x20 + at, n));
        lines.iter().enumerate().for_each(|(i, l)| m.put(0x20 + LINES + 4 * i, *l));
        m
    }

    #[test]
    fn stretches_are_the_entries_that_have_a_record() {
        let all = |has: &[usize]| {
            let mut g = Gathered::anew();
            has.iter().for_each(|&e| g.put(e, [e as u32; 8]));
            let found: Vec<_> = g.stretches().map(|(from, words)| (from, words.len())).collect();
            assert!(g.stretches().all(|(from, words)| words.iter().enumerate().all(|(i, w)| *w == [(from + i) as u32; 8])));
            GATHERED.set(Some(g));
            found
        };
        assert_eq!(all(&[]), []);
        assert_eq!(all(&[0]), [(0, 1)]);
        assert_eq!(all(&[1023]), [(1023, 1)]);
        assert_eq!(all(&[62, 63, 64, 65, 127, 129, 128, 1022, 1023]), [(62, 4), (127, 3), (1022, 2)]);
        assert_eq!(all(&(0..ENTRIES).collect::<Vec<_>>()), [(0, ENTRIES)]);
        assert_eq!(all(&(0..ENTRIES).step_by(2).collect::<Vec<_>>()), (0..512).map(|n| (2 * n, 1)).collect::<Vec<_>>());
        // An entry there is not (a line has no room for its number) is none, and one twice has what came last.
        let mut g = Gathered::anew();
        g.put(ENTRIES, [1; 8]);
        assert_eq!(g.stretches().count(), 0);
        g.put(3, [1; 8]);
        g.put(3, [2; 8]);
        assert_eq!(g.stretches().collect::<Vec<_>>(), [(3, &[[2u32; 8]][..])]);
    }

    /// Two tables with the same lines, one filled by the engine's function and one by ours, through frames in which what is bound changes: the same
    /// words, slots, addresses and descriptors, and the engine asked for the same in the same order.
    #[test]
    fn a_table_is_filled_as_the_engine_fills_it() {
        let Some(d) = Desk::new() else { return };
        let mut random = 0x9e37_79b9_7f4a_7c15u64;
        let mut roll = move |n: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random >> 20) as usize % n
        };
        const LENDERS: usize = 300;
        const SLOTS: usize = 90;
        (0..LENDERS).for_each(|p| d.writes(p, read(MEMORY + 64 * p as u64, 16, p as u32)));
        // Each object has the record of its views, and behind it is the one the engine makes when it brings bytes to the card.
        let objects = Memory::new(3 * SLOTS * 0x80);
        let own = Memory::new(3 * SLOTS * 2 * RECORD);
        let (kinds, lazy) = ([(at::SHADER, VIEW_RECORD), (at::UNORDERED, VIEW_RECORD), (at::CONSTANT, CONSTANT_RECORD)], [Some(at::SHADER_LAZY), None, Some(at::CONSTANT_LAZY)]);
        let (mut borrowed, mut its_own, mut late) = (0, 0, 0);
        for round in 0..60 {
            let counts = [roll(9) as u8, 40 + roll(60) as u8, roll(3) as u8, roll(9) as u8, roll(30) as u8];
            let of_kind = [counts[0] + counts[1], counts[2] + counts[3], counts[4]].map(usize::from);
            let mut lines = Vec::new();
            for n in of_kind {
                // (With holes, and now and then two lines for one entry.)
                (0..n).for_each(|_| lines.push(line(roll(SLOTS), roll(160), [0, 1, 2, 3, 4][roll(5)])));
            }
            let (theirs, ours) = (HERE + 8192 * (round % 4), HERE + 8192 * (round % 4) + 4096);
            let tables = [theirs, ours].map(|place| table(&d, place, counts, &lines));
            if round == 7 {
                // The records that stand for nothing are not there yet.
                (0..16).for_each(|n| d.nulls.put(8 * n, 0usize));
            } else if round == 8 {
                (0..16).for_each(|n| d.nulls.put(8 * n, d.nulls.at() + 128 + RECORD * n));
            }
            for frame in 0..3 {
                for (kind, (place, field)) in kinds.into_iter().enumerate() {
                    for slot in 0..SLOTS {
                        let i = kind * SLOTS + slot;
                        let object = 0x80 * i;
                        for second in 0..2 {
                            let record = match roll(8) {
                                // Of a draw or a pass, made anew where the last one was.
                                0 | 1 => {
                                    let (address, at) = (MEMORY + 0x4_0000 + 16 * roll(4096) as u64, RECORD * (2 * i + second));
                                    own.put(at, if kind == 2 { records::constants(address & !255, 256, records::NOWHERE) } else { read(address, 4 + roll(60) as u32, records::NOWHERE) });
                                    own.at() + at
                                }
                                _ => d.record(roll(LENDERS)),
                            };
                            objects.put(object + 0x40 * second + field, record);
                        }
                        d.ctx.put(place + 8 * slot, if roll(6) == 0 { 0 } else { objects.at() + object });
                        // (Who binds an object says that no bytes are to come, also where no line asked for those of before.)
                        if let Some(at) = lazy[kind] {
                            d.ctx.put(at + 2 * slot, 0u16);
                        }
                    }
                }
                // A place others borrow from gets another view.
                if frame == 1 {
                    for _ in 0..3 {
                        let p = roll(LENDERS);
                        d.writes(p, read(MEMORY + 0x8_0000 + 64 * roll(4096) as u64, 8, p as u32));
                    }
                }
                let sizes: Vec<_> = lazy.iter().flatten().flat_map(|&at| (0..SLOTS).map(move |slot| (at, slot))).filter(|_| roll(5) == 0).collect();
                let objects_were = kinds.map(|(place, _)| (0..SLOTS).map(|slot| get_at::<usize>(&d.ctx, place + 8 * slot)).collect::<Vec<_>>());
                let after = [tables[0].at(), tables[1].at()].map(|t| {
                    // (Bytes are brought to an object only, here.)
                    for (n, (place, _)) in kinds.into_iter().enumerate() {
                        objects_were[n].iter().enumerate().for_each(|(slot, o)| d.ctx.put(place + 8 * slot, *o));
                    }
                    for &(at, slot) in &sizes {
                        let of = if at == at::SHADER_LAZY { at::SHADER } else { at::CONSTANT };
                        if get_at::<usize>(&d.ctx, of + 8 * slot) != 0 {
                            d.ctx.put(at + 2 * slot, LATE);
                        }
                    }
                    BROUGHT.take();
                    let lines = if t == tables[0].at() { Some(d.engine_fills(t)) } else { d.we_fill(t) };
                    (lines, BROUGHT.take(), d.ctx.0.clone())
                });
                assert!(after[0] == after[1], "round {round}, frame {frame}: {:?} {:?}", (after[0].0, &after[0].1), (after[1].0, &after[1].1));
                assert_eq!(after[0].0, Some(lines.len()));
                late += after[0].1.len();
                for e in 0..ENTRIES as u32 {
                    let [a, b] = [theirs, ours].map(|t| t as u32 + e);
                    assert_eq!(d.shown(a), d.shown(b), "round {round}, frame {frame}, entry {e}");
                    let has = lines.iter().any(|l| l >> 16 & 0x3ff == e);
                    borrowed += usize::from(has && d.views.of(b) != b);
                    its_own += usize::from(has && d.views.of(b) == b);
                }
                (0..if roll(4) == 0 { 130 } else { 1 }).for_each(|_| d.views.frame());
            }
        }
        assert!(borrowed > 5000 && its_own > 2000 && late > 1000, "{borrowed} borrowed, {its_own} of their own, {late} brought");
        assert_eq!(d.gpu.complaints(), Vec::<String>::new());
    }

    fn get_at<T: Copy>(m: &Memory, at: usize) -> T {
        // SAFETY: inside of the test's memory.
        unsafe { get::<T>(m.at() + at) }
    }

    /// Without a renderer nothing is known of any table: the engine's function is called, with what it was called with.
    #[test]
    fn what_is_not_known_the_engine_does_itself() {
        static CALLED: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
        extern "system" fn engines(ctx: usize, table: usize) {
            CALLED[0].store(ctx, Relaxed);
            CALLED[1].store(table, Relaxed);
        }
        assert!(TABLES.get().is_none());
        ORIGINAL.store(engines as *const () as usize, Relaxed);
        filled(0x1234, 0x5678);
        assert_eq!(CALLED.each_ref().map(|c| c.load(Relaxed)), [0x1234, 0x5678]);
    }

    #[test]
    fn a_table_that_is_not_among_the_records_is_left_to_the_engine() {
        let Some(d) = Desk::new() else { return };
        let words = read(MEMORY, 4, 7);
        d.writes(7, words);
        let object = Memory::new(0x40);
        object.put(VIEW_RECORD, d.record(7));
        d.ctx.put(at::SHADER + 8 * 3, object.at());
        let lines = [line(3, 0, 0)];
        let good = table(&d, HERE, [0, 1, 0, 0, 0], &lines);
        // The last one there is room for all entries behind, and the next.
        for (place, by) in [(HERE, 1usize), (HERE, usize::MAX), (TITLE as usize - ENTRIES + 1, 0)] {
            let t = table(&d, place, [0, 1, 0, 0, 0], &lines);
            t.put(FIRST, d.record(place).wrapping_add(by));
            assert_eq!(d.we_fill(t.at()), None);
        }
        let below = table(&d, HERE, [0, 1, 0, 0, 0], &lines);
        below.put(FIRST, d.records.at() - 64);
        assert_eq!(d.we_fill(below.at()), None);
        let bare = table(&d, HERE, [0, 1, 0, 0, 0], &lines);
        bare.put(LAYOUT, 3usize);
        assert_eq!(d.we_fill(bare.at()), None);
        assert_eq!(get_at::<Words>(&d.records, RECORD * HERE), [0; 8], "nothing was written");
        assert_eq!((d.we_fill(good.at()), d.views.of(HERE as u32)), (Some(1), 7));
        assert_eq!(get_at::<Words>(&d.records, RECORD * HERE), words);
        let last = table(&d, TITLE as usize - ENTRIES, [0, 1, 0, 0, 0], &lines);
        assert_eq!(d.we_fill(last.at()), Some(1));
        // One without a line is filled, with nothing.
        assert_eq!(d.we_fill(table(&d, HERE, [0; 5], &[]).at()), Some(0));
        // Who was in the middle of one has the thread's memory: another table gets some of its own.
        let taken = Gathered::anew();
        assert_eq!(d.we_fill(good.at()), Some(1));
        drop(taken);
        assert_eq!(d.gpu.complaints(), Vec::<String>::new());
    }

    /// `TEQUILA_TEST_PROGRAM` names the game's program, which is only read: the function is the one that is described here, to its last byte, and
    /// so are the two it stores an entry with and the four that call it.
    #[test]
    #[ignore = "needs the game's program"]
    fn the_engines_function_is_the_one_this_stands_for() {
        let image = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").expect("the program")).unwrap();
        assert_eq!(blake3::hash(&image).to_hex().as_str(), crate::title::BUILD);
        let info = larp_pe::ImageInfo::parse(&image).unwrap();
        let code = |rva: usize, len: usize| {
            let s = info.sections.iter().find(|s| s.rva as usize <= rva && rva + len <= (s.rva + s.file_size) as usize).unwrap();
            &image[s.file_offset as usize + rva - s.rva as usize..][..len]
        };
        assert_eq!(code(FILL, BEGINS.len()), BEGINS);
        let to = |at: usize| {
            let c = code(at, 5);
            assert!(matches!(c[0], 0xE8 | 0xE9), "{at:#x}");
            (at + 5).wrapping_add_signed(i32::from_le_bytes(c[1..].try_into().unwrap()) as isize)
        };
        // Its callers; the makers of what is not on the card yet; and the stores, which jump on to those that are listened to.
        assert_eq!([0x4D_5A17, 0x10_29D2, 0x12_3AC3].map(to), [FILL; 3]);
        assert_eq!([0x4FD_2AE5, 0x4FD_2B10].map(to), [0x4D9_F1F0, 0x4D9_F500]);
        assert_eq!([0x4FD_2A3A, 0x4FD_2A6E, 0x4FD_2AB3].map(|at| to(to(at))), [0x4FD_2B50, 0x4FD_2C60, 0x4FD_2BF0]);
        // The counts, and where a line's slot has its object and the bytes that are to come.
        assert_eq!(code(0x4FD_29EE, 4), [0x4C, 0x8B, 0x7A, LAYOUT as u8]);
        assert_eq!(code(0x4FD_29FC, 10), [0x41, 0x0F, 0xB6, 0x47, 0xA, 0x41, 0x0F, 0xB6, 0x6F, 0xB]);
        assert_eq!(code(0x4FD_2A47, 10), [0x41, 0x0F, 0xB6, 0x47, 0xC, 0x41, 0x0F, 0xB6, 0x6F, 0xD]);
        assert_eq!(code(0x4FD_2A7B, 5), [0x45, 0x0F, 0xB6, 0x7F, CONSTANTS as u8]);
        let long = |at: usize| u32::from_le_bytes(code(at, 4).try_into().unwrap()) as usize;
        assert_eq!([0x4FD_2A22, 0x4FD_2A6A, 0x4FD_2A9E, 0x4FD_2AAB].map(long), [at::SHADER_LAZY, at::UNORDERED, at::CONSTANT_LAZY, at::CONSTANT]);
        // `bextr`: ten bits from the sixteenth on.
        assert_eq!([0x4FD_2B60, 0x4FD_2C07, 0x4FD_2C70].map(long), [0xA10; 3]);
        // The fills of the draws' own tables: each in a flush, and nothing calls those but functions that are replaced, or a flush such functions call.
        let of_one = |from: usize, at: usize| !code(from, at - from).windows(2).any(|w| w == [0xCC, 0xCC]);
        let replaced: Vec<_> = hooks::places().into_iter().filter(|p| !p.2).map(|p| p.0).collect();
        let text = info.sections.iter().find(|s| (s.rva..s.rva + s.file_size).contains(&(FILL as u32))).unwrap();
        let all = code(text.rva as usize, text.file_size as usize);
        let calls = |of: usize| {
            let jumps = all.windows(5).enumerate().filter(|(_, c)| matches!(c[0], 0xE8 | 0xE9)).map(|(i, _)| text.rva as usize + i);
            jumps.filter(|&at| to(at) == of).collect::<Vec<_>>()
        };
        const STATE_TOO: usize = 0x3_2520;
        for (at, flush, does, how_many) in [
            (0x3_21D3, 0x3_2130, 0x4D9_EFC0, 13),
            (0x3_3468, STATE_TOO, 0x3_2130, 12),
            (0x248_C413, 0x248_C2A0, 0x4D9_EFC0, 3),
            (0x248_C7D3, 0x248_C6B0, 0x4EE_C8D0, 3),
        ] {
            assert!(to(at) == does && of_one(flush, at), "{at:#x}");
            let by = calls(flush);
            assert_eq!(by.len(), how_many, "{by:x?}");
            for at in by {
                let mut from = replaced.iter().chain([&STATE_TOO]).filter(|&&from| from < at && at - from < 0x1000);
                assert!(from.any(|&from| of_one(from, at)), "{at:#x} calls {flush:#x}");
            }
        }
        assert_eq!([calls(0x4D9_EFC0).len(), calls(0x4EE_C8D0).len(), calls(FILL).len()], [2, 1, 3]);
    }

    /// The tables of a frame as the logs have them: 62, with 4,517 entries, of which one in eight is a view of its own. What binds a slot runs in front of
    /// each table and is not in the time.
    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn the_cost_of_a_frames_tables() {
        const HOW_MANY: usize = 62;
        const KINDS: [usize; 3] = [60, 5, 8];
        const LENDERS: usize = 40_000;
        let d = Desk::new().expect("D3D12 device");
        let each = KINDS.iter().sum::<usize>();
        (0..LENDERS).for_each(|n| {
            let p = n * 7 % LENDERS * 8;
            d.writes(p, read(MEMORY + 16 * (n % 4096) as u64, 16, p as u32));
        });
        let lines: Vec<u32> = (0..each).map(|i| line(if i < 60 { i } else if i < 65 { i - 60 } else { i - 65 }, i, 0)).collect();
        // (One object a line, in no order, as they lie in the engine's memory.)
        let objects = Memory::new(HOW_MANY * each * 64 * 0x100);
        let own = Memory::new(HOW_MANY * each * 0x100);
        let mut bound = Vec::new();
        for t in 0..HOW_MANY {
            for (i, l) in lines.iter().enumerate() {
                let n = t * each + i;
                let kind = if i < 60 { 0 } else if i < 65 { 1 } else { 2 };
                let object = n * 2_654_435 % (HOW_MANY * each * 64) * 0x100;
                let (place, field) = [(at::SHADER, VIEW_RECORD), (at::UNORDERED, VIEW_RECORD), (at::CONSTANT, CONSTANT_RECORD)][kind];
                let record = if i % 8 == 1 {
                    own.put(0x100 * n, read(MEMORY + 0x4_0000 + 16 * n as u64, 16, records::NOWHERE));
                    own.at() + 0x100 * n
                } else {
                    d.record(n * 13 % LENDERS * 8)
                };
                objects.put(object + field, record);
                bound.push((place + 8 * (*l as usize & 0x7ff), objects.at() + object));
            }
        }
        let tables: Vec<_> = (0..HOW_MANY).map(|t| table(&d, HERE + 80 * t, [0, KINDS[0] as u8, 0, KINDS[1] as u8, KINDS[2] as u8], &lines)).collect();
        let mut other = vec![1u64; 96 << 17];
        let mut frame = |ours: bool, cold: bool| {
            let mut time = Duration::ZERO;
            for (t, table) in tables.iter().enumerate() {
                bound[t * each..][..each].iter().for_each(|&(at, object)| d.ctx.put(at, object));
                if cold && t % 8 == 0 {
                    other.iter_mut().step_by(8).for_each(|w| *w = w.wrapping_mul(3));
                }
                let began = Instant::now();
                assert_eq!(if ours { d.we_fill(table.at()) } else { Some(d.engine_fills(table.at())) }, Some(each));
                time += began.elapsed();
            }
            time.as_secs_f64() * 1e6
        };
        for ours in [false, true] {
            (0..20).for_each(|_| _ = frame(ours, false));
        }
        let borrow = (0..HOW_MANY * each).filter(|n| (HERE + 80 * (n / each) + n % each) as u32 != d.views.of((HERE + 80 * (n / each) + n % each) as u32)).count();
        eprintln!("{} entries in {HOW_MANY} tables, {borrow} borrow", HOW_MANY * each);
        for (label, cold, rounds) in [("in the caches", false, 400), ("behind 96 MiB of others' work", true, 60)] {
            let mut times = [Vec::new(), Vec::new()];
            for round in 0..rounds {
                // A B B A
                for ours in [round % 2 == 1, round % 2 == 0] {
                    times[usize::from(ours)].push(frame(ours, cold));
                }
            }
            let [was, is] = times.map(|mut t| {
                t.sort_by(f64::total_cmp);
                [t[t.len() / 10], t[t.len() / 2], t[t.len() * 9 / 10]]
            });
            eprintln!(
                "{label}: entry by entry {:.1} us a frame ({:.1} to {:.1}), as a whole {:.1} ({:.1} to {:.1}): {:.1} us less, {:.0} ns an entry in place of {:.0}",
                was[1], was[0], was[2], is[1], is[0], is[2], was[1] - is[1], is[1] * 1e3 / (HOW_MANY * each) as f64, was[1] * 1e3 / (HOW_MANY * each) as f64
            );
        }
        assert_eq!(d.gpu.complaints(), Vec::<String>::new());
    }
}
