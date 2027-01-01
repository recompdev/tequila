//! The recorder with a context a test makes up: the engine's memory by its offsets, stand-ins for its functions, small programs of the
//! finished programs' kind, and the card to say what came of it.
use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use super::super::bindings::tests::{COMPUTE, Data, PIXEL, TABLE, VERTEX};
use super::super::decode::{BufferView, Form};
use super::super::files::Files;
use super::super::pack::tests::pack;
use super::super::pipelines::Pipelines;
use super::super::pipelines::tests::compiled;
use super::super::records::Says;
use super::super::resources::tests as api;
use super::super::testgpu::{Gpu, committed};
use super::super::textures::{DEPTH, TARGET, UNORDERED};
use super::*;

/// Observe only this thread and require exactly the expected warning.
pub(in crate::render) fn assert_warns(expected: &str, record: impl FnOnce()) {
    use tracing::{Event, Level, Metadata, Subscriber, span, subscriber};

    #[derive(Default)]
    struct Warnings(Arc<Mutex<Vec<String>>>);

    impl Subscriber for Warnings {
        fn register_callsite(&self, _: &'static Metadata<'static>) -> subscriber::Interest {
            subscriber::Interest::sometimes()
        }
        fn enabled(&self, meta: &Metadata<'_>) -> bool {
            *meta.level() == Level::WARN
        }
        fn event(&self, event: &Event<'_>) {
            event.record(&mut |field: &tracing::field::Field, value: &dyn std::fmt::Debug| {
                if field.name() == "message" {
                    self.0.lock().unwrap().push(format!("{value:?}"));
                }
            });
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id { span::Id::from_u64(1) }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }

    let warnings = Warnings::default();
    let messages = warnings.0.clone();
    subscriber::with_default(warnings, record);
    let messages = messages.lock().unwrap();
    assert!(matches!(&messages[..], [message] if message.contains(expected)), "expected {expected:?}, got {messages:?}");
}

#[test]
fn missing_commands_warn_and_leave_the_binding_dirty() {
    let mut set = Set::default();
    assert_warns("without an open list", || {
        set.set(|| commands(&None, None), 0, 2, Kind::Constants, 256, true);
    });
    assert_eq!((set.bound_mask, set.cbv_mask), (0, 0));
    assert!(set.changed(2, 256), "the next list still needs the setter");
}

#[test]
fn a_run_without_tracking_warns_and_does_not_leak_into_the_next_run() {
    let Some(mut d) = Desk::new("lost-run-tracking", &[], &[]) else { return };
    let shape = Shape { dimension: 3, width: 8, height: 8, depth: 1, mips: 1, format: 28, samples: 1, flags: TARGET };
    let tex = Arc::new(d.r.textures.make(shape).unwrap());
    let known = overlap::Known::for_test(&d.gpu.device, &tex, Default::default());
    let twin = known.twin(tex.id, overlap::RAYS).unwrap();
    let replacement = || overlap::Instead {
        tex: tex.clone(), twin: twin.clone(), program: overlap::RAYS, at: Default::default(), words: [0; 10], gate: None,
    };
    assert_warns("without an open list", || assert!(d.rec.copy_bytes(RESULTS, HIGH, 4).is_err()));
    // SAFETY: this desk owns the context and records on this thread.
    unsafe { assert!(d.rec.begin()) };
    d.rec.open.as_mut().unwrap().touch = None;
    d.rec.run_copies.push((0, replacement()));
    assert_warns("lost its overlap tracking", || d.rec.finish_run_copies(0));
    assert!(d.rec.run_copies.is_empty());
    assert_eq!(Arc::strong_count(twin), 1);

    d.rec.open.as_mut().unwrap().touch = Some(Box::default());
    d.rec.run_copies.push((1, replacement()));
    d.rec.finish_run_copies(2);
    let touch = d.rec.open.as_ref().unwrap().touch.as_ref().unwrap();
    assert_eq!(touch.instead.len(), 1);
    assert_eq!(touch.instead[0].at, d.r.views.place(3));
    assert!(Arc::ptr_eq(&touch.instead[0].twin, twin));
    d.rec.end();
    assert_eq!(Arc::strong_count(twin), 1);
    assert_eq!(d.gpu.complaints(), Vec::<String>::new());
    assert!(d.r.whys.lock().unwrap().is_empty(), "{}", d.r.line());
}

thread_local! {
    static STATE_CALLS: std::cell::RefCell<Option<Vec<&'static str>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn emitted(method: &'static str) {
    STATE_CALLS.with_borrow_mut(|calls| {
        if let Some(calls) = calls {
            calls.push(method);
        }
    });
}

fn setters(record: impl FnOnce()) -> Vec<&'static str> {
    STATE_CALLS.set(Some(Vec::new()));
    record();
    STATE_CALLS.take().unwrap()
}

const CONTEXT: usize = 0x4_8000;
/// Where the tests' buffers lie in the title's space.
const HIGH: u64 = 0x5_0000_0000;
const RESULTS: u64 = 0x6_0000_0000;
const ARENA: u64 = 0x2ff3_0000;
/// The root parameters of the made-up signatures: two tables, the constants, root views.
const TABLE_A: u8 = 0;
const TABLE_B: u8 = 1;
const CONSTANTS: u8 = 2;
const ROOT_SRV: u8 = 3;
const ROOT_UAV: u8 = 4;
/// Sources of words, as the binding data numbers them.
const FROM_CONSTANTS: u32 = 0;
const MASK: u32 = 6 + 0x109;
const SHIFTS: u32 = 6 + 0x10b;

/// Runs each list as soon as it is sent, and waits for it.
#[derive(Default)]
struct Ran {
    /// The engine's list each ran in front of.
    tokens: Vec<usize>,
    wasted: usize,
    refuse_next: bool,
    /// Done once before the next list that runs beside the others.
    meanwhile: Option<Box<dyn FnOnce() + Send>>,
}

struct AtOnce {
    gpu: Arc<Gpu>,
    ran: Arc<Mutex<Ran>>,
    open: Mutex<HashMap<usize, (ID3D12CommandAllocator, Instant)>>,
    next: AtomicUsize,
}

impl Lists for AtOnce {
    fn open(&self, compute: bool) -> Result<Open, String> {
        if std::mem::take(&mut self.ran.lock().unwrap().refuse_next) {
            return Err("no list this time".into());
        }
        let kind = if compute { D3D12_COMMAND_LIST_TYPE_COMPUTE } else { D3D12_COMMAND_LIST_TYPE_DIRECT };
        // SAFETY: plain creations.
        unsafe {
            let a: ID3D12CommandAllocator = self.gpu.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = self.gpu.device.CreateCommandList(0, kind, &a, None).unwrap();
            let number = self.next.fetch_add(1, Relaxed);
            self.open.lock().unwrap().insert(number, (a, Instant::now()));
            Ok(Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), crumbs: Vec::new(), behind: 0, leads: None, traces: false, touch: None, holds: Vec::new() })
        }
    }
    fn send(&self, open: Open, token: usize) {
        listing::ran(open.name, 0);
        super::super::rays::ran(open.name);
        self.gpu.execute(&open.list);
        // (Only now is the card through with it: whoever asks [`Self::through`] lets go of what the list works with.)
        self.open.lock().unwrap().remove(&open.number);
        self.ran.lock().unwrap().tokens.push(token);
    }
    fn beside(&self) -> bool {
        true
    }
    fn send_beside(&self, open: Open, _: usize) {
        let meanwhile = self.ran.lock().unwrap().meanwhile.take();
        meanwhile.into_iter().for_each(|f| f());
        self.gpu.execute_beside(&open.list);
        self.open.lock().unwrap().remove(&open.number);
    }
    fn send_late(&self, open: Open, _: usize) {
        self.gpu.execute_beside(&open.list);
        self.open.lock().unwrap().remove(&open.number);
    }
    fn waste(&self, open: Open) {
        self.open.lock().unwrap().remove(&open.number);
        self.ran.lock().unwrap().wasted += 1;
    }
    fn still(&self, f: &mut dyn FnMut()) -> Result<(), [usize; 2]> {
        let open = self.open.lock().unwrap();
        if open.is_empty() { Ok(f()) } else { Err([open.len(), 0]) }
    }
    fn through(&self, when: Instant) -> bool {
        self.open.lock().unwrap().values().all(|(_, since)| *since > when)
    }
}

// The engine's functions.

static TOKENS: AtomicUsize = AtomicUsize::new(0x1000);

extern "system" fn take(b: usize) {
    // SAFETY: the block of a context of these tests.
    unsafe {
        assert_eq!(get::<usize>(b + block::LIST), 0, "a list is open already");
        ((b + block::LIST) as *mut usize).write(TOKENS.fetch_add(0x10, Relaxed));
        ((b - engine::GRAPHICS_BLOCK + at::PENDING) as *mut u64).write(0xff_ffff_ffff);
    }
}
/// What a slot says of its bytes until the engine has brought them to the card.
const LATE_BYTES: u16 = 48;
extern "system" fn resolve(_: usize, _: usize, object: usize, bytes: usize) -> usize {
    assert_eq!(bytes, LATE_BYTES as usize, "the size the slot had");
    object
}
/// The pipeline's record is what the layout says (its last field here).
extern "system" fn look_up(key: *const u8, _: u8) -> usize {
    // SAFETY: the key begins with the layout, one of these tests'.
    unsafe { get::<usize>(key.cast::<usize>().read() + 0x80) }
}
/// Rows of 256 bytes, the levels 4096 bytes apart.
extern "system" fn location(out: *mut [u64; 6], _: *const [u16; 3], mip: u32, _: u32, _: u32, object: usize) {
    // SAFETY: a texture object of these tests, and room for the answer.
    unsafe {
        let (width, height) = (u32::from(get::<u16>(object + 0x38)) >> mip, u32::from(get::<u16>(object + 0x3a)) >> mip);
        out.write([1, 1, 4096 * u64::from(mip), 28 | u64::from(width) << 32, u64::from(height) | 1 << 32, 256]);
    }
}
extern "system" fn address_of(object: usize) -> u64 {
    // SAFETY: a buffer object of these tests.
    unsafe { get::<u64>(object + 0x38) }
}
/// The three queries of the test lie the other way round.
extern "system" fn query(_: usize, i: u32, _: usize) -> u32 {
    2 - i
}
extern "system" fn query_ended(_: usize, room: usize, i: u32) {
    // SAFETY: the room of the arena segment in a test's context.
    unsafe { ((room) as *mut u32).write(i + 100) };
}

/// Memory of the engine's that a test puts things into, and that lives as long as the test.
struct Memory(Vec<Box<[u64]>>);

impl Memory {
    fn take(&mut self, bytes: usize) -> usize {
        self.0.push(vec![0; bytes.div_ceil(8)].into());
        self.0.last().unwrap().as_ptr() as usize
    }
    fn of<T: Copy>(&mut self, value: T) -> usize {
        let at = self.take(size_of::<T>());
        put(at, value);
        at
    }
}

fn put<T>(at: usize, value: T) {
    // SAFETY: places in memory the tests made for it.
    unsafe { (at as *mut T).write_unaligned(value) }
}

/// Everything a test needs.
struct Desk {
    gpu: Arc<Gpu>,
    r: Arc<Renderer>,
    ran: Arc<Mutex<Ran>>,
    m: Memory,
    ctx: usize,
    /// The arena's memory for the processor.
    arena: usize,
    /// The engine's persistent records.
    records: usize,
    rec: Recorder,
    // The listing, proof switches and device info queue are process-wide. A
    // second fixture must not record into (or drain) another test's capture.
    _exclusive: std::sync::MutexGuard<'static, ()>,
}

/// An API object of the engine's: the programs and the parts of its description.
struct Object {
    programs: Vec<(u8, u64)>,
    parts: Vec<(i32, Vec<u8>)>,
}

fn description(o: &Object) -> Arc<[u8]> {
    let mut d = vec![o.programs.len() as u8];
    for (stage, hash) in &o.programs {
        d.push(*stage);
        d.extend(hash.to_le_bytes());
    }
    d.push(1);
    for (kind, bytes) in &o.parts {
        d.extend(kind.to_le_bytes());
        d.extend((bytes.len() as u32).to_le_bytes());
        d.extend(bytes);
    }
    d.into()
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

impl Desk {
    fn new(name: &str, programs: &[(u64, u8, u8, Vec<u8>, Vec<u8>)], objects: &[Object]) -> Option<Desk> {
        Self::with_textures(name, programs, objects, Textures::new)
    }

    fn with_textures(
        name: &str, programs: &[(u64, u8, u8, Vec<u8>, Vec<u8>)], objects: &[Object],
        make: impl FnOnce(&ID3D12Device) -> Result<Textures, String>,
    ) -> Option<Desk> {
        static ONE_DESK: Mutex<()> = Mutex::new(());
        let exclusive = ONE_DESK.lock().unwrap_or_else(|e| e.into_inner());
        let gpu = Arc::new(Gpu::get()?);
        let mut m = Memory(Vec::new());
        // (As large as the engine's: what lies in it is told from what is made for a draw by its address.)
        let records = m.take(32 * TITLE as usize);
        let nulls = m.take(8 * 8);
        // (A state with depth bounds is the second of two.)
        let states = [m.take(0x48), m.take(0x48)];
        put(states[1] + 0x44, 1u32);
        let states = m.of(states);
        let engine = Engine {
            take,
            take_async: take,
            resolve: [resolve; 4],
            pipeline: look_up,
            views: m.of(records as u64),
            views_delta: m.of(0x7000_0000_0000u64),
            nulls: [nulls, nulls + 24, nulls + 56],
            depth_states: states,
            quad_indices: m.of(0usize),
            fan_indices: 0,
            trackers: m.of(0usize),
            location,
            address_of,
            query_begins: query,
            query_ends: query,
            query_ended,
            time_ended: query_ended,
        };
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let arena = space.arena(ARENA, (1 << 20) + (64 << 10), 1 << 20, 1 << 20).expect("the arena");
        for address in [HIGH, RESULTS] {
            space.hold(address, 1 << 16).expect("memory");
        }
        let textures = Arc::new(make(&gpu.device).expect("textures"));
        let tables = Arc::new(space.near(WORDS + 16 * PIECE).expect("the tables' buffer"));
        let files = Files::new(&gpu.device).expect("the books");
        let views = Views::new(&gpu.device, space.clone(), textures.clone(), tables, files).expect("views");
        let descriptions: Vec<Arc<[u8]>> = objects.iter().map(description).collect();
        let pack = Arc::new(pack(name, programs));
        let seconds: Vec<_> = pack.seconds().filter(|s| s.1 == super::super::desc::Stage::Compute).map(|(hash, _, form)| (hash, form)).collect();
        let programs = Programs::new(
            Pipelines::new(&gpu.device, pack, 2).expect("pipelines"),
            // (The objects are numbers from one.)
            Box::new(move |o| descriptions.get(o.checked_sub(1)?).cloned()),
            Duration::from_secs(20),
        )
        .with_seconds(&seconds);
        let ran = Arc::new(Mutex::new(Ran::default()));
        let lists = AtOnce { gpu: gpu.clone(), ran: ran.clone(), open: Mutex::default(), next: AtomicUsize::new(0) };
        let r = Arc::new(Renderer::new(&gpu.device, engine, space, textures, views, programs, Arc::new(lists)).expect("the renderer"));
        let ctx = m.take(CONTEXT);
        put(ctx + at::STATUS, m.take(4));
        put(ctx + at::QUAD_MASK, u64::MAX);
        let rec = Recorder::new(r.clone(), ctx, false, Arc::default()).expect("the recorder");
        Some(Desk { gpu, r, ran, m, ctx, arena, records, rec, _exclusive: exclusive })
    }

    fn set<T>(&self, at: usize, value: T) {
        put(self.ctx + at, value);
    }
    /// The engine's setters say what changed.
    fn raise(&self, bits: u64) {
        // SAFETY: a place in the context.
        put(self.ctx + at::PENDING, unsafe { get::<u64>(self.ctx + at::PENDING) } | bits);
    }

    /// A table's layout: (slot of the context, entry) of shader views, of unordered ones, of constants.
    fn layout(&mut self, size: u16, shader: &[(u32, u32)], unordered: &[(u32, u32)], constants: &[(u32, u32)]) -> usize {
        let l = self.m.take(0x18 + 4 * 32);
        put(l + 8, size);
        put(l + 0xb, shader.len() as u8);
        put(l + 0xd, unordered.len() as u8);
        put(l + 0xf, constants.len() as u8);
        for (i, (slot, entry)) in shader.iter().chain(unordered).chain(constants).enumerate() {
            put(l + 0x18 + 4 * i, slot | entry << 16);
        }
        l
    }

    /// Binds the record of a persistent view, or of constants, to a slot of the context.
    fn bind(&mut self, kind: usize, slot: usize, record: usize) {
        let (place, field) = [(at::SHADER, engine::VIEW_RECORD), (at::UNORDERED, engine::VIEW_RECORD), (at::CONSTANT, engine::CONSTANT_RECORD)][kind];
        let object = self.m.take(0x40);
        put(object + field, record);
        self.set(place + 8 * slot, object);
        // (Every other one is bytes that still have to go to the card.)
        if let Some(sizes) = [Some(at::SHADER_LAZY), None, Some(at::CONSTANT_LAZY)][kind].filter(|_| slot % 2 == 1) {
            self.set(sizes + 2 * slot, LATE_BYTES);
        }
    }

    fn record(&self, slot: u32) -> usize {
        self.records + 32 * slot as usize
    }

    /// Constants of one draw: a record as the device writes it for the engine.
    fn constants(&mut self, slot: usize, address: u64, size: u32) {
        let record = self.m.of(constant_record(address, size));
        // SAFETY: just made.
        assert_eq!(unsafe { Views::constants_at(record as u64) }, Some((address, size)));
        self.bind(2, slot, record);
    }

    fn arena_words(&self, at: usize, w: &[u32]) {
        w.iter().enumerate().for_each(|(i, w)| put(self.arena + at + 4 * i, *w));
    }

    fn write(&self, address: u64, w: &[u32]) {
        // SAFETY: the tests' own words.
        unsafe { self.r.space.write(address, w.as_ptr().cast(), 4 * w.len() as u64) }.expect("written");
    }

    /// Ends the recorder's list (it runs at once) and reads what programs wrote.
    fn results(&mut self, count: usize) -> Vec<u32> {
        self.rec.end();
        let (buffer, at) = self.r.space.place(RESULTS).expect("the results' memory");
        let bytes = self.gpu.read_buffer(buffer, at, 4 * count as u64);
        bytes.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    /// (What the recorder counted in a list that is still open is not in it before [`Recorder::tell`].)
    fn count(&self, of: impl Fn(&Counts) -> &AtomicU64) -> u64 {
        of(&self.r.counts).load(Relaxed)
    }

    fn quiet(&self) {
        use std::io::Write;
        let said = self.gpu.complaints();
        // Older fixtures create targets without an optimized clear value. Keep
        // their existing exception visible even when libtest captures output.
        for message in &said {
            writeln!(std::io::stderr(), "D3D12: {message}").unwrap();
        }
        assert!(said.iter().all(|s| s.contains("did not pass any clear value")), "{}", said.join(" | "));
        assert!(self.r.whys.lock().unwrap().is_empty(), "{}", self.r.line());
    }
}

/// As the engine's device writes it ([`super::super::records`]).
fn constant_record(address: u64, size: u32) -> [u32; 8] {
    super::super::records::constants(address, size, super::super::records::NOWHERE)
}

/// How the finished programs find what a word names (`native_compute.hlsli`).
const FINDS: &str = "
    ByteAddressBuffer t_tables : register(t252, space1);
    ByteAddressBuffer t_shifts : register(t253, space1);
    uint table_at(uint word) { return (word >> 5) << 2; }
    uint entry(uint word, uint n) { return t_tables.Load(table_at(word) + 4 * n); }
    uint plain_raw(uint word, uint at) {
        bool arena = int(word) < 0;
        ByteAddressBuffer b = ResourceDescriptorHeap[arena ? 606783 : word];
        return b.Load((arena ? word << 4 : t_shifts.Load(4 * word)) + at);
    }
    uint packed_raw(uint word, uint at) {
        bool arena = int(word) < 0;
        ByteAddressBuffer b = ResourceDescriptorHeap[arena ? 606783 : word & 0xfffffff];
        return b.Load((arena ? word << 4 : (word >> 28) * 4) + at);
    }
    struct Rows { uint4 row[16]; };
";

const READS: &str = "
    cbuffer W : register(b0) { uint4 w[2]; };
    ByteAddressBuffer taken : register(t128, space1);
    cbuffer Taken : register(b128, space1) { uint4 taken_rows[1]; };
    Buffer<float4> alone : register(t0, space2);
    Buffer<float4> first : register(t1, space2);
    Buffer<float4> second : register(t2, space2);
    ByteAddressBuffer raw_alone : register(t3, space2);
    Buffer<float4> third : register(t4, space2);
    ByteAddressBuffer raw_among : register(t5, space2);
    ByteAddressBuffer theirs : register(t3, space1);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(1, 1, 1)] void main() {
        o.Store(0, w[0].x);
        o.Store(4, raw(entry(w[0].y, 0), 4));
        o.Store(8, raw(entry(w[0].y, 1), 8));
        ConstantBuffer<Rows> c = ResourceDescriptorHeap[entry(w[0].y, 5)];
        o.Store(12, c.row[1].y);
        o.Store(16, raw(entry(w[0].z, 0), 0));
        o.Store(20, raw(entry(w[0].z, 1), 4));
        ConstantBuffer<Rows> d = ResourceDescriptorHeap[entry(w[0].z, 2)];
        o.Store(24, d.row[0].z);
        o.Store(28, taken.Load((w[1].x & 3) * 4));
        o.Store(32, taken_rows[0].w);
        o.Store(36, asuint(alone[1].x));
        o.Store(40, asuint(first[0].y));
        o.Store(44, asuint(second[0].z));
        o.Store(48, theirs.Load(4));
        o.Store(52, raw(entry(w[0].y, 6), 0));
        o.Store(56, w[1].y);
        // (Views in tables have their shifts from the top of the word down.)
        o.Store(60, raw_alone.Load((w[1].x >> 2 * (15 - 3) & 3) * 4 + 4));
        o.Store(64, raw_among.Load((w[1].x >> 2 * (15 - 5) & 3) * 4 + 4));
        o.Store(68, asuint(third[1].x));
    }";

/// Persistent views of the tests: bytes with their shift, numbers, constants.
fn persistent(d: &Desk) {
    let bytes = |address, shift| BufferView { unordered: false, form: Form::Raw, address, count: 64, shift, stride: 1 };
    let numbers = |address| BufferView { unordered: false, form: Form::Typed { format: 2, texel: 16 }, address, count: 8, shift: 0, stride: 0 };
    assert!(d.r.views.buffer(7, &bytes(HIGH + 0x100, 4)));
    assert!(d.r.views.buffer(8, &bytes(HIGH + 0x200, 8)));
    assert!(d.r.views.buffer(9, &numbers(HIGH + 0x300)));
    assert!(d.r.views.buffer(10, &numbers(HIGH + 0x400)));
    for (slot, at) in [(20, 0x1000), (22, 0x1100)] {
        d.r.views.describe(slot, &Says::Constant { address: HIGH + at, size: 256 });
        assert!(d.r.views.is_short(slot), "constants of the card's memory have a short address");
    }
    assert!(d.r.views.buffer(21, &bytes(HIGH + 0x500, 12)));
}

#[test]
fn overlap_copy_walk_matches_search_across_skipped_entries() {
    let mut copies: Vec<_> = (0..2048).step_by(3).map(|e| (e, e + 9)).collect();
    copies.extend([(2047, 17), (2047, 18), (u32::MAX, NULL)]);
    for entries in [&copies[..0], &copies[..1], &copies[..]] {
        let mut next = 0;
        for entry in (0..2050).filter(|e| e % 5 != 0).chain([u32::MAX, u32::MAX]) {
            assert_eq!(copy_at(entries, &mut next, entry, true), copy_at(entries, &mut 0, entry, false));
        }
        assert_eq!(next, entries.partition_point(|c| c.0 < u32::MAX));
    }
}

#[test]
fn transient_words_match_the_general_walk_through_rebinds() {
    let record = |optimized| {
        let mut d = Desk::new("transient-words", &[], &[])?;
        d.rec.record_opt = optimized;
        persistent(&d);
        let mut roots = Roots::default();
        // A hole, an unbound record, two shifted views, a repeated entry (last wins),
        // short constants, a forced descriptor and a line beyond the table.
        roots.tables[0] = (d.layout(9, &[(2, 0), (3, 2), (4, 3), (2, 4), (3, 4), (5, 5), (3, 30)], &[], &[(1, 6), (2, 7), (4, 8)]), TABLE_A);
        for (slot, place) in [(2, 7), (3, 8), (4, 20)] {
            d.bind(0, slot, d.record(place));
        }
        d.constants(1, ARENA + 0x40, 16);
        d.constants(2, ARENA + 0x100, 256);
        d.constants(4, ARENA + 0x210, 16);
        let slot_entries = vec![(TABLE_A, 3), (TABLE_A, 7), (TABLE_A, 8)];
        let slot_index = crate::render::plan::SlotIndex::new(&slot_entries);
        let plan = Plan { slot_entries, slot_index, stages: vec![], system: None, reno4: None, dwords: 0 };
        let halves = vec![(TABLE_A, 1)];
        let stage = crate::render::plan::StagePlan {
            stage: crate::render::desc::Stage::Compute,
            words: None,
            root_srvs: vec![],
            root_uavs: vec![],
            root_cbvs: vec![],
            cbvs: vec![],
            raw_srvs: vec![],
            structures: vec![],
            pool: None,
            srvs: vec![],
            uavs: vec![],
            samplers: vec![],
            halves_index: crate::render::plan::SlotIndex::new(&halves),
            halves,
        };
        let mut result = Vec::new();
        for (n, pipe) in [Pipe::Graphics, Pipe::Compute].into_iter().enumerate() {
            for place in [7, 8] {
                d.bind(0, 2, d.record(place));
                d.rec.tables[n][0].dirty = true;
                // SAFETY: all layouts, slots and records belong to this desk. No GPU work reads the upload.
                unsafe {
                    d.rec.table(pipe, n, 0, &roots);
                    assert_eq!(d.rec.transient_cell(n, 0, u32::MAX).slot, NULL);
                    for packed in [false, true] {
                        let at = d.rec.words(n, 0, TABLE_A, packed, &plan, &stage);
                        let words = get::<[u32; 9]>(d.r.views.tables.cpu + at as usize);
                        assert_eq!([words[0], words[1], words[2], words[3], words[4], words[5]],
                            [place, NULL, 8, 20, 8, NULL].map(|slot| d.r.views.slot_word(slot, packed)));
                        result.push((at, words));
                    }
                }
            }
        }
        d.quiet();
        Some(result)
    };
    let Some(reference) = record(false) else { return };
    assert_eq!(record(true), Some(reference));
}

#[test]
fn ordinary_words_match_across_layout_changes_and_holes() {
    let Some(mut d) = Desk::new("ordinary-words", &[], &[]) else { return };
    assert_eq!(d.rec.recorder_opt, super::super::dlss_inputs::says("LARP_PC_RECORDER_OPT"));
    persistent(&d);
    d.bind(0, 2, d.record(7));
    d.bind(0, 4, d.record(8));
    d.constants(2, ARENA + 0x100, 80);
    let mut roots = Roots::default();
    let plan = Plan { slot_entries: vec![], slot_index: Default::default(), stages: vec![], system: None, reno4: None, dwords: 0 };
    let layouts = [
        d.layout(16, &[(2, 0), (4, 15)], &[], &[(2, 3)]),
        d.layout(16, &[(2, 1), (4, 1)], &[], &[]),
        d.layout(0, &[], &[], &[]),
        d.layout(1, &[], &[], &[(2, 0)]),
        d.layout(17, &[(4, 15)], &[], &[(2, 16)]),
    ];
    let mut record = |opt| {
        d.rec.recorder_opt = opt;
        let mut result = vec![];
        for (n, pipe) in [Pipe::Graphics, Pipe::Compute].into_iter().enumerate() {
            for layout in layouts {
                roots.tables[0] = (layout, TABLE_A);
                let stage = crate::render::plan::StagePlan {
                    stage: crate::render::desc::Stage::Compute,
                    words: None,
                    root_srvs: vec![],
                    root_uavs: vec![],
                    root_cbvs: vec![],
                    cbvs: vec![],
                    raw_srvs: vec![],
                    structures: vec![],
                    pool: None,
                    srvs: vec![],
                    uavs: vec![],
                    samplers: vec![],
                    halves_index: Default::default(),
                    halves: vec![],
                };
                // SAFETY: the desk owns each layout, record and upload.
                unsafe {
                    d.rec.table(pipe, n, 0, &roots);
                    let count = d.rec.tables[n][0].cells.len();
                    for packed in [false, true] {
                        let at = d.rec.words(n, 0, TABLE_A, packed, &plan, &stage);
                        assert_eq!(d.rec.words(n, 0, TABLE_A, packed, &plan, &stage), at);
                        for e in 0..count {
                            result.push(get::<u32>(d.r.views.tables.cpu + at as usize + e * 4));
                        }
                    }
                }
            }
        }
        result
    };
    assert_eq!(record(false), record(true));
    d.quiet();
}

/// What a ray hit is shaded with one row of the engine's, and the program asks for the row of the instance that was hit: behind the first there
/// have to be noughts. So a dispatch's row is a view of its own, by either way to write a table's words; draws and longer lists keep the short word.
#[test]
fn a_row_that_a_dispatch_reads_ends_with_its_view() {
    let Some(mut d) = Desk::new("row-ends", &[], &[]) else { return };
    let mut rows = |slot: usize, address: u64, count: u32| {
        let mut desc = [0u32; 16];
        (desc[1], desc[2], desc[6], desc[7]) = (1, 0x1688, count, 64);
        (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
        let none = super::super::records::Numbers::<[u32; 14]>::new(1);
        let record = d.m.of(super::super::records::placed(&none, false, &[1; 14], &desc, 0).expect("a record"));
        d.bind(0, slot, record);
    };
    let places = [ARENA + 0x400, ARENA + 0x800, ARENA + 0x100];
    rows(2, places[0], 1);
    rows(4, places[1], 2);
    d.constants(2, places[2], 64);
    let mut roots = Roots::default();
    roots.tables[0] = (d.layout(3, &[(2, 0), (4, 1)], &[], &[(2, 2)]), TABLE_A);
    let plan = Plan { slot_entries: vec![], slot_index: Default::default(), stages: vec![], system: None, reno4: None, dwords: 0 };
    let empty_stage = crate::render::plan::StagePlan {
        stage: crate::render::desc::Stage::Compute,
        words: None,
        root_srvs: vec![],
        root_uavs: vec![],
        root_cbvs: vec![],
        cbvs: vec![],
        raw_srvs: vec![],
        structures: vec![],
        pool: None,
        srvs: vec![],
        uavs: vec![],
        samplers: vec![],
        halves: vec![],
        halves_index: Default::default(),
    };
    let short = places.map(|at| short_word(d.r.space.short(at, 64).expect("a short address")));
    for (n, pipe) in [Pipe::Graphics, Pipe::Compute].into_iter().enumerate() {
        for (opt, packed) in [(false, false), (false, true), (true, false), (true, true)] {
            (d.rec.recorder_opt, d.rec.record_opt) = (opt, opt);
            d.rec.tables[n][0].dirty = true;
            // SAFETY: the desk owns the layout, the records and what the views show.
            let words = unsafe {
                d.rec.table(pipe, n, 0, &roots);
                let at = d.rec.words(n, 0, TABLE_A, packed, &plan, &empty_stage);
                get::<[u32; 3]>(d.r.views.tables.cpu + at as usize)
            };
            assert_eq!(words[1..], short[1..], "two rows and constants have short addresses");
            let slot = d.rec.tables[n][0].cells[0].slot;
            if pipe == Pipe::Graphics {
                assert_eq!((words[0], slot), (short[0], NONE));
            } else {
                assert_eq!(words[0], d.r.views.slot_word(slot, packed));
                assert_eq!(d.r.views.bytes_in(slot), (d.r.space.va(places[0]), 64, false));
            }
        }
    }
    d.quiet();
}

#[test]
fn overread_copies_keep_zeroes_and_count_only_new_uploads() {
    if std::env::var("LARP_CBV_PAD").is_ok_and(|v| matches!(v.trim(), "0" | "off")) {
        return;
    }
    let Some(mut d) = Desk::new("constant-padding", &[], &[]) else { return };
    let mut roots = Roots::default();
    roots.tables[0] = (d.layout(1, &[], &[], &[(2, 0)]), TABLE_A);
    for j in 0..10 {
        let offset = 256 * j;
        d.arena_words(offset, &[0xaaaa_aaaa; 64]);
        d.constants(2, ARENA + offset as u64, 80);
        d.rec.tables[0][0].dirty = true;
        // SAFETY: the desk owns the title bytes and the entire upload.
        unsafe {
            d.rec.table(Pipe::Graphics, 0, 0, &roots);
            let (va, reusable) = d.rec.cbv_va(0, 0, 0, 84);
            assert!(reusable);
            assert_eq!(d.rec.cbv_va(0, 0, 0, 128), (va, true));
            let at = (va - d.r.views.tables.va) as usize;
            let data = get::<[u32; 64]>(d.r.views.tables.cpu + at);
            assert_eq!(&data[..20], &[0xaaaa_aaaa; 20]);
            assert_eq!(&data[20..], &[0; 44]);
            assert_ne!(d.rec.cbv_va(0, 0, 0, 80).0, va);
        }
    }
    assert_eq!((d.rec.tally.beside, d.rec.tally.beside_bytes), (10, 2560));
    assert!(d.r.line().contains(&format!("({PADDED_CONSTANTS:?}, 10)")));
}

/// Every way a program gets at something, in a dispatch between draws; then what a change costs. Both kinds of programs: those that find
/// a raw view's shift in a list, and those that find it in the table's word.
#[test]
fn a_dispatch_reads_everything_the_engine_bound() {
    for (flags, raw) in [(0, "plain_raw"), (1, "packed_raw")] {
        let Some(code) = compiled("cs_6_6", &format!("#define raw {raw}\n{FINDS}{READS}")) else { return };
        if !reads(raw, flags, code) {
            return;
        }
    }
}

#[test]
fn a_program_without_the_group_word_cannot_be_told_to_pair() {
    let Some(code) = compiled("cs_6_6", "[numthreads(8, 8, 1)] void main() {}") else { return };
    let hash = 0x2dc3_64df_5d32_78b8;
    let object = Object { programs: vec![(5, hash)], parts: vec![] };
    let Some(d) = Desk::new("no-group-word", &[(hash, 3, 0, Data::of(COMPUTE).written(), code)], &[object]) else { return };
    let program = d.r.programs.of(1).unwrap();
    let made = d.r.programs.ready(&program, false).unwrap();
    assert!(!parts::told(&made.plan));
    assert!(!made.paired);
}

/// A list of rays or tiles with more groups than the card runs in a row: every group runs once, and numbers nobody meant run nothing.
#[test]
fn a_long_dispatch_runs_in_parts() {
    const COUNTS: &str = "
        cbuffer W : register(b0) { uint first; };
        RWByteAddressBuffer o : register(u4, space1);
        [numthreads(1, 1, 1)] void main(uint3 g : SV_GroupID) {
            uint n = g.x + first;
            o.InterlockedAdd(0, 1);
            o.InterlockedAdd(4, n);
            o.InterlockedMax(8, n);
        }";
    let Some(code) = compiled("cs_6_6", COUNTS) else { return };
    let data = Data { stage: COMPUTE, words: vec![[0, 0, 6 + 0x104, 0]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::default() };
    // Exercise the packed lamp trace's pre-cut barrier as well as its content-sized list.
    let hash = 0x07c9_3bfb_77fe_cebb;
    let object = Object { programs: vec![(5, hash)], parts: vec![] };
    let Some(mut d) = Desk::new("parts", &[(hash, 3, 0, data.written(), code)], &[object]) else { return };
    let program = d.m.take(0x130);
    put(program + 0x108, [0xffu8; 4]);
    put(program + 0x112, [ROOT_UAV, 1]);
    put(program + 0x120, 1usize);
    d.set(at::PROGRAM, program);
    d.set(Pipe::Compute.values().3, RESULTS);
    let sum = |n: u32| (0..n).fold(0u32, u32::wrapping_add);
    for (n, in_parts) in [(5u32, 0), (65_535, 0), (65_536, 1), (259_200, 1)] {
        d.write(RESULTS, &[0; 3]);
        d.write(HIGH + 0x40, &[n, 1, 1]);
        let before = d.count(|c| &c.in_parts);
        unsafe { d.rec.dispatch([n, 1, 1], None) };
        assert_eq!(d.results(3), [n, sum(n), n - 1], "{n} groups");
        d.rec.tell();
        assert_eq!(d.count(|c| &c.in_parts), before + in_parts);
        // (Nobody knows how many this program has: it always goes in parts.)
        d.write(RESULTS, &[0; 3]);
        unsafe { d.rec.dispatch([0; 3], Some(HIGH + 0x40)) };
        assert_eq!(d.results(3), [n, sum(n), n - 1], "{n} groups by the card's numbers");
        assert_eq!(d.count(|c| &c.in_parts), before + in_parts + 1, "the indirect numbers must go through the cutter");
    }
    for never in [[u32::MAX; 3], [0, 1, 1], [70_000, 70_000, 1], [2_000_000, 1, 1]] {
        d.write(RESULTS, &[0; 3]);
        d.write(HIGH + 0x40, &never);
        unsafe { d.rec.dispatch([0; 3], Some(HIGH + 0x40)) };
        let most = if never[0] == 2_000_000 { 65_535 } else { 0 };
        assert_eq!(d.results(1), [most], "{never:?}");
    }
    d.quiet();
}

fn reads(name: &str, flags: u32, code: Vec<u8>) -> bool {
    let data = Data {
        stage: COMPUTE,
        // (Number, title's parameter, source, dword.)
        words: vec![
            [0, u32::from(CONSTANTS), FROM_CONSTANTS, 2],
            [1, u32::from(TABLE_A), TABLE, 0],
            [2, u32::from(TABLE_B), TABLE, 0],
            [4, 0, SHIFTS, 0],
            [5, u32::from(CONSTANTS), FROM_CONSTANTS, 0],
        ],
        roots: [vec![128], vec![ROOT_SRV, 252, 253, 128], vec![ROOT_UAV]],
        slot_views: vec![[u32::from(TABLE_A), 5], [u32::from(TABLE_B), 2]],
        cbvs: vec![[128, u32::from(TABLE_A), 4]],
        raw_srvs: vec![[128, u32::from(TABLE_A), 3, 0]],
        srvs: [(2, 10), (2, 10), (7, 10), (1, 11), (2, 10), (3, 11)].iter().zip(0..).map(|(&(entry, shape), n)| [n, u32::from(TABLE_A), entry, shape]).collect(),
        bundle: 2,
        flags,
        ..Data::default()
    };
    let object = Object { programs: vec![(5, 0xc0de)], parts: vec![] };
    let Some(mut d) = Desk::new(name, &[(0xc0de, 3, 0, data.written(), code)], &[object]) else { return false };
    persistent(&d);
    let floats = |f: [f32; 8]| f.map(f32::to_bits);
    d.write(HIGH + 0x100, &[0, 70, 71, 72, 73]);
    d.write(HIGH + 0x200, &[0, 0, 80, 81, 82]);
    d.write(HIGH + 0x300, &floats([0.0, 0.5, 0.0, 0.0, 9.25, 0.0, 0.0, 0.0]));
    d.write(HIGH + 0x400, &floats([0.0, 0.0, 10.5, 0.0, 0.0, 0.0, 0.0, 0.0]));
    d.write(HIGH + 0x500, &[0, 0, 0, 210, 211]);
    d.write(HIGH + 0x1000, &[200, 201]);
    d.write(HIGH + 0x1100, &[220, 221, 222]);
    // The first table is put together for the draw, the second is a run of persistent records from number 20 on.
    let a = d.layout(8, &[(3, 1), (4, 3), (5, 2), (6, 7)], &[], &[(1, 0), (2, 4), (9, 5), (11, 6)]);
    let b = d.layout(3, &[(3, 0), (3, 1), (3, 2)], &[], &[]);
    let program = d.m.take(0x130);
    [0xffu8, 0xff, TABLE_A, TABLE_B].iter().enumerate().for_each(|(i, s)| put(program + 0x108 + i, *s));
    put(program + 0xe8 + 16, a);
    put(program + 0xe8 + 24, b);
    put(program + 0x10e, [CONSTANTS, 4]);
    put(program + 0x110, [ROOT_SRV, 1]);
    put(program + 0x112, [ROOT_UAV, 1]);
    put(program + 0x120, 1usize);
    d.set(at::PROGRAM, program);
    [(3, 7), (4, 8), (5, 9), (6, 10)].iter().for_each(|&(slot, record)| d.bind(0, slot, d.record(record)));
    d.arena_words(0x40, &[11, 12, 13, 14]);
    d.arena_words(0x100, &[0, 0, 0, 42]);
    d.arena_words(0x200, &[0, 0, 0, 0, 0, 52]);
    d.constants(1, ARENA + 0x40, 16);
    // (The engine's own code names the arena by the processor's address in places.)
    d.constants(2, d.arena as u64 + 0x100, 16);
    d.constants(9, ARENA + 0x200, 64);
    let (ready, constants, shader, unordered) = Pipe::Compute.values();
    d.set(ready + 24, d.record(20) as u64 + 0x7000_0000_0000);
    d.set(constants, [1u32, 2, 1234, 4]);
    d.set(shader, HIGH + 0x204);
    d.set(unordered, RESULTS);

    // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    // (Nothing is bound to the slot of entry 6, and the engine has no null for it here: zero.)
    let mut want = [1234, 12, 72, 52, 200, 211, 222, 80, 42, 9.25f32.to_bits(), 0.5f32.to_bits(), 10.5f32.to_bits(), 80, 0, 1, 71, 81, 9.25f32.to_bits()];
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.ran.lock().unwrap().tokens.len(), d.count(|c| &c.lists), d.count(|c| &c.dispatches)), (1, 1, 1));

    // The same again: nothing is put together anew but what a new list has to have.
    unsafe {
        d.rec.dispatch([1, 1, 1], None);
        d.rec.tell();
        let before = [&d.r.counts.tables, &d.r.counts.table_words, &d.r.counts.runs].map(|c| c.load(Relaxed));
        d.rec.dispatch([1, 1, 1], None);
        d.rec.tell();
        assert_eq!([&d.r.counts.tables, &d.r.counts.table_words, &d.r.counts.runs].map(|c| c.load(Relaxed)), before);
        // Other constants for the next one: the table is another, and only it. (It writes where the others did, in the same list: the engine
        // says so between them, else the card may run them side by side and any of them can be the last to write.)
        d.rec.tracker.memory();
        d.arena_words(0x300, &[0, 99]);
        d.constants(1, ARENA + 0x300, 16);
        d.raise(engine::table_bits(2));
        d.set(constants + 8, 77u32);
        d.rec.dispatch([1, 1, 1], None);
        d.rec.tell();
        assert_eq!(d.count(|c| &c.tables), before[0] + 1);
    }
    (want[0], want[1]) = (77, 99);
    assert_eq!(d.results(want.len()), want);

    // A wait the engine puts into its list ends ours: what comes is another, of the same list of its.
    unsafe {
        d.rec.end();
        d.set(constants + 8, 78u32);
        d.rec.dispatch([1, 1, 1], None);
        want[0] = 78;
        assert_eq!(d.results(want.len()), want);
        let tokens = d.ran.lock().unwrap().tokens.clone();
        assert!(tokens.len() > 2 && tokens.iter().all(|t| *t == tokens[0]), "{tokens:x?}");
        // A split of its list too: the next one goes on from it, and what a split leaves behind has a list to end in.
        let count = tokens.len();
        let went = |d: &Desk| d.ran.lock().unwrap().tokens.len();
        d.rec.split();
        assert_eq!(went(&d), count, "nothing was open");
        // Leave a depth plane on its twin. The otherwise empty continuation must copy it back.
        let (_, depth, _) = d.texture(53, DEPTH | UNORDERED, 1, false, 0);
        d.rec.first_use(depth, [0xffff; 3], true);
        d.set(constants + 8, 80u32);
        d.rec.dispatch([1, 1, 1], None);
        d.rec.split();
        assert_eq!(went(&d), count + 1);
        d.rec.split();
        d.rec.end();
        let ended = count + 1 + usize::from(lean());
        assert_eq!(went(&d), ended, "everything goes home");
        d.rec.end();
        assert_eq!(went(&d), ended);
        d.rec.segment();
        want[0] = 80;
        assert_eq!(d.results(want.len()), want);
        d.set(constants + 8, 78u32);
        d.rec.dispatch([1, 1, 1], None);
        want[0] = 78;
        assert_eq!(d.results(want.len()), want);
    }

    // The number of groups by an address of the card's: none is a dispatch of nothing.
    d.write(HIGH + 0x2000, &[0, 1, 1, 1, 1, 1]);
    let looks = crate::render::sheet::Programs::new(&d.gpu.device).unwrap();
    listing::begin(&d.gpu.device, &looks).unwrap();
    unsafe {
        d.set(constants + 8, 79u32);
        d.rec.dispatch([0; 3], Some(HIGH + 0x2000));
        assert_eq!(d.results(want.len()), want);
        d.rec.dispatch([0; 3], Some(HIGH + 0x200c));
        want[0] = 79;
        assert_eq!(d.results(want.len()), want);
    }
    // (And both are in the list of the frame, with the numbers the card used.)
    let list = listing::end().unwrap().text().unwrap();
    let mut lines: Vec<&str> = list.lines().collect();
    // (First the lists in the order they ran in: each dispatch had one to itself.)
    let ran = lines.remove(0).strip_prefix("RAN ").unwrap();
    assert_eq!(lines.len(), 2, "{list}");
    assert_eq!(ran, lines.iter().map(|l| l.split('.').next().unwrap()).collect::<Vec<_>>().join(" "));
    let bytes = d.r.bytes_at(HIGH + 0x2000, 24);
    assert!(bytes.starts_with("     0: 00000000 00000001 00000001 00000001 | 0.000000e0 1.4") && bytes.lines().count() == 2, "{bytes}");
    for (line, end) in lines.iter().zip([format!("dispatch at {:#x}", HIGH + 0x2000), format!("dispatch at {:#x}", HIGH + 0x200c)]) {
        assert!(line.contains(" cs=") && line.contains(&end), "{line}");
    }
    assert!(lines[0].ends_with(" ARGS [0, 1, 1]") && lines[1].ends_with(" ARGS [1, 1, 1]"), "{list}");
    println!("{list}");
    // Constants that begin between two multiples of 256, as in the game's files: read by their address, and from one copy both as a root
    // view and through a slot, for as long as nobody writes them.
    let between = HIGH + 0x1250;
    d.write(between, &[600, 601, 602, 603, 604, 605]);
    d.r.views.describe(23, &Says::Constant { address: between, size: 64 });
    put(d.record(23), constant_record(between, 64));
    [1, 2, 9].iter().for_each(|&slot| d.bind(2, slot, d.record(23)));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (601, 603, 605);
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.r.kept.numbers(), d.count(|c| &c.beside)), ((1, 0, 0), 0));
    // (`results` ran the list: the next one asks again.)
    for (n, first) in [600u32, 610].into_iter().enumerate() {
        d.write(between, &[first, first + 1, first + 2, first + 3, first + 4, first + 5]);
        d.raise(engine::table_bits(2));
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        (want[1], want[8], want[3]) = (first + 1, first + 3, first + 5);
        assert_eq!(d.results(want.len()), want);
        assert_eq!((d.r.kept.numbers(), d.count(|c| &c.beside)), ((1, n as u64 + 1, 0), 0));
    }
    // Constants in the title's own memory, which has no short address: a draw's own (one copy for the list), and those a record keeps.
    let own = d.m.take(3 << 16).next_multiple_of(1 << 16);
    put(own + 0x50, [700u32, 701, 702, 703, 704, 705]);
    put(own + 0x150, [800u32, 801, 802, 803, 804, 805]);
    [1, 2, 9].iter().for_each(|&slot| d.constants(slot, own as u64 + 0x50, 64));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (701, 703, 705);
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.count(|c| &c.beside), d.count(|c| &c.beside_bytes)), (1, 64));
    put(d.record(24), constant_record(own as u64 + 0x150, 64));
    d.r.views.describe(24, &Says::Constant { address: own as u64 + 0x150, size: 64 });
    // (Copied with the record: what the engine does there afterwards belongs to another.)
    put(own + 0x150, [0u32; 6]);
    [1, 2, 9].iter().for_each(|&slot| d.bind(2, slot, d.record(24)));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (801, 803, 805);
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.count(|c| &c.beside), d.r.kept.numbers().0), (1, 1));
    // The engine's own record for no constants, copied into a slot: nought, and nothing is said about it.
    let none = [u32::from_le_bytes(*b"vVIE"), 0x17ae, 1, 0, 0, 0, 0, 0];
    let engines = d.m.of(none);
    put(d.r.engine.nulls[2], engines);
    put(d.record(25), none);
    unsafe { d.r.views.record(25, d.record(25) as u64) };
    [1, 2, 9].iter().for_each(|&slot| d.bind(2, slot, d.record(25)));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (0, 0, 0);
    assert_eq!(d.results(want.len()), want);
    d.rec.segment();
    d.r.frame();
    d.quiet();
    true
}

const PLACES: &str = "
    cbuffer W : register(b0) { uint4 w[1]; };
    struct I { float2 at : POSITION; float4 colour : COLOR; };
    struct O { float4 at : SV_Position; float4 colour : TEXCOORD0; };
    O main(I i) { O o; o.at = float4(i.at, asfloat(w[0].x), 1); o.colour = i.colour; return o; }";
const COLOURS: &str = "
    cbuffer W : register(b0) { uint4 w[1]; };
    float4 main(float4 at : SV_Position, float4 colour : TEXCOORD0) : SV_Target {
        #ifdef QUAD
        if ((w[0].y >> ((uint(at.x) & 1) | (uint(at.y) & 1) << 1) & 1) == 0) discard;
        #endif
        return colour + float4(asfloat(plain_raw(entry(w[0].x, 0), 0)), 0, 0, 0); }";
/// Shows the depth it is tested against.
const SHOWS_DEPTH: &str = "
    Texture2D<float> depth : register(t0, space2);
    float4 main(float4 at : SV_Position, float4 colour : TEXCOORD0) : SV_Target { return float4(depth[uint2(at.xy)].xxx, 1); }";
const READS_PICTURE: &str = "
    Texture2D<float4> picture : register(t0, space2);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
        uint4 c = uint4(picture[p] * 255 + 0.5);
        o.Store(4 * (p.y * 8 + p.x), c.x | c.y << 8 | c.z << 16 | c.w << 24); }";
const WRITES_PICTURE: &str = "
    RWTexture2D<unorm float4> picture : register(u0, space2);
    [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) { picture[p] = float4(p.x / 255.0, p.y / 255.0, 0, 1); }";

const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BLUE: u32 = 0xffff_0000;
const MAGENTA: u32 = 0xffff_00ff;

/// A pipeline of the test: the console's topology, the pixel program, whether depth is written (else tested: at least as near as what is
/// there), whether it has bounds.
fn drawing(topology: u32, pixel: u64, writes: bool) -> Object {
    let mut inputs = words(&[2]);
    for (name, rest) in [(&b"POSITION\0"[..], [0, 16, 0, 0, 0, 0]), (b"COLOR\0", [0, 2, 1, 0, 0, 0])] {
        inputs.extend(words(&[name.len() as u32]));
        inputs.extend(name);
        inputs.extend(words(&rest));
    }
    Object {
        programs: vec![(0, 0x51), (1, pixel)],
        parts: vec![
            (10, words(&[3, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0])),
            (12, inputs),
            (14, words(&[topology])),
            (15, words(&[28, 0, 0, 0, 0, 0, 0, 0, 1])),
            (16, words(&[40])),
            (21, words(&[1, u32::from(writes), if writes { 8 } else { 7 }, 0, 0xffff, 1, 1, 1, 8, 1, 1, 1, 8, 1, 0])),
        ],
    }
}

/// Two graphics PSOs share a signature. A third adds a descriptor after
/// the existing parameters, so unchanged words and handles must be rebound.
fn state_fixture() -> Option<(Desk, [usize; 3], [usize; 2])> {
    state_fixture_with_cbv(false, false)
}

fn state_fixture_with_cbv(table_word: bool, cbv: bool) -> Option<(Desk, [usize; 3], [usize; 2])> {
    state_fixture_of(table_word, cbv, |_| {})
}

/// `change`: what the engine's objects are to be else.
fn state_fixture_of(table_word: bool, cbv: bool, change: impl FnOnce(&mut [Object; 5])) -> Option<(Desk, [usize; 3], [usize; 2])> {
    let vs = compiled("vs_6_0", PLACES)?;
    let ps = compiled("ps_6_0", "
        Buffer<float4> src : register(t0, space2);
        float4 main(float4 at : SV_Position, float4 colour : TEXCOORD0) : SV_Target { return colour + src[0]; }")?;
    let extra = if cbv { "cbuffer Extra : register(b128, space1) { uint extra; };" } else { "static const uint extra = 0;" };
    let cs = compiled("cs_6_0", &format!("{extra}
        cbuffer W : register(b0) {{ uint step; }};
        Buffer<float4> src : register(t0, space2);
        RWByteAddressBuffer o : register(u4, space1);
        [numthreads(1,1,1)] void main() {{ o.InterlockedAdd(0, step + uint(src[0].x) + extra); }}"))?;
    let mut words = vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 0]];
    if table_word {
        words.push([1, u32::from(TABLE_A), TABLE, 0]);
    }
    let mut programs = vec![(0x51, 1, 0, Data { words: words.clone(), ..Data::of(VERTEX) }.written(), vs)];
    for i in 0..2 {
        let srvs: Vec<_> = (0..=i).map(|n| [n, u32::from(TABLE_A), n, 10]).collect();
        let pixel = Data { srvs: srvs.clone(), ..Data::of(PIXEL) };
        let mut compute = Data { words: words.clone(), srvs, roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) };
        if cbv {
            compute.roots[0].push(128);
            compute.cbvs.push([128, u32::from(TABLE_A), 6]);
        }
        programs.push((0x52 + u64::from(i), 2, 0, pixel.written(), ps.clone()));
        programs.push((0x54 + u64::from(i), 3, 0, compute.written(), cs.clone()));
    }
    let mut objects = [
        drawing(3, 0x52, true), drawing(3, 0x52, false), drawing(3, 0x53, true),
        Object { programs: vec![(5, 0x54)], parts: vec![] }, Object { programs: vec![(5, 0x55)], parts: vec![] },
    ];
    change(&mut objects);
    // SAFETY: no engine TLS here. Both clears use the production zero fallback.
    let mut d = Desk::with_textures("state", &programs, &objects, |device| unsafe { Textures::with_trackers(device, 0) })?;
    let table = d.layout(2, &[(2, 0), (4, 1)], &[], &[]);
    let layout = d.m.take(0x90);
    put(layout + 0x30, table);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [CONSTANTS, 1]);
    d.set(at::LAYOUT, layout);
    let graphics = [1usize, 2, 3].map(|object| {
        let p = d.m.take(0x40);
        put(p + 0x1d, 0x80u8);
        put(p + 0x38, object);
        p
    });
    let compute = [4usize, 5].map(|object| {
        let p = d.m.take(0x130);
        put(p + 0xe8, table);
        put(p + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
        put(p + 0x10e, [CONSTANTS, 1]);
        put(p + 0x112, [ROOT_UAV, 1]);
        put(p + 0x120, object);
        p
    });
    persistent(&d);
    d.bind(0, 2, d.record(9));
    d.bind(0, 4, d.record(10));
    d.write(HIGH + 0x300, &[1f32.to_bits(), 0, 0, 0]);
    d.write(HIGH + 0x400, &[2f32.to_bits(), 0, 0, 0]);
    d.write(RESULTS, &[0]);
    d.set(Pipe::Compute.values().1, 3u32);
    d.set(Pipe::Compute.values().3, RESULTS);
    d.set(at::PROGRAM, compute[0]);
    d.set(at::PIPELINE, graphics[0]);
    let (colour, target, _) = d.texture(28, TARGET, 1, false, 0);
    let (depth, z, _) = d.texture(40, DEPTH, 1, false, 0);
    let onto = d.onto(colour, target, false, None);
    let deep = d.onto(depth, z, true, None);
    d.set(at::TARGETS, onto);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::DEPTH, deep);
    let tracker = d.m.take(0x200);
    put(d.r.engine.trackers, d.m.of([tracker]));
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);
    d.set(at::SCISSOR, [0i32, 0, 8, 8]);
    d.set(at::TOPOLOGY, 4u8);
    let positions = d.bytes_object(HIGH, 3, 8);
    let colours = d.bytes_object(HIGH + 0x100, 4, 16);
    let indices = d.bytes_object(HIGH + 0x200, 3, 2);
    d.write(HIGH + 16, &[-1f32, 1.0, -1.0, -1.0, 1.0, 1.0].map(f32::to_bits));
    d.write(HIGH + 0x110, &[0; 16]);
    d.write(HIGH + 0x210, &[1 << 16, 2]);
    d.set(at::VERTEX, [positions, colours]);
    d.set(at::VERTEX_COUNT, 2u32);
    d.set(at::VERTEX_PLACE, [8u64, 16]);
    d.set(at::INDEX, indices);
    Some((d, graphics, compute))
}

const DRAW_STATE: &[&str] = &[
    "OMSetRenderTargets", "RSSetViewports", "RSSetScissorRects", "OMSetBlendFactor", "OMSetStencilRef", "OMSetDepthBounds",
    "IASetVertexBuffers", "IASetPrimitiveTopology", "IASetIndexBuffer", "SetPipelineState", "SetGraphicsRootSignature",
    "SetGraphicsRoot32BitConstants", "SetGraphicsRootDescriptorTable",
];
const DISPATCH_STATE: &[&str] = &[
    "SetPipelineState", "SetComputeRootSignature", "SetComputeRootUnorderedAccessView", "SetComputeRootDescriptorTable", "SetComputeRoot32BitConstants",
];

fn draw_state(d: &mut Desk) -> Vec<&'static str> {
    // SAFETY: the fixture owns all resources and the context on this thread.
    setters(|| unsafe { d.rec.draw(Work::Indices { count: 3, instances: 1, first: 0, base: 0 }) })
}

fn dispatch_state(d: &mut Desk) -> Vec<&'static str> {
    // SAFETY: the fixture owns all resources and the context on this thread.
    setters(|| unsafe { d.rec.dispatch([1; 3], None) })
}

/// Release-only, fixed inputs and ABBA ordering. Query just the recording
/// thread. Allocation of the list, closing it and any GPU work are excluded.
#[test]
#[ignore = "manual CPU microbenchmark, requires D3D12 and DXC"]
fn recorder_cycles() {
    measure_recorder(false);
}

/// As in LarpSandwich Native's draws_bench::by_turns (MochaMishu,
/// GPL-3.0-or-later), alternate repeated workloads and compare their medians.
/// Here both variants record full calls, with Wave 8 enabled in both.
#[test]
#[ignore = "manual CPU microbenchmark, requires D3D12 and DXC"]
fn recorder_v2_cycles() {
    measure_recorder(true);
}

fn measure_recorder(v2: bool) {
    use windows_sys::Win32::System::Threading::{GetCurrentProcessorNumber, GetCurrentThread, SetThreadAffinityMask};
    use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;
    fn cycles() -> u64 {
        let mut cycles = 0;
        // SAFETY: the calling thread and one writable result.
        assert_ne!(unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) }, 0);
        cycles
    }
    // One logical processor for both sides on hybrid CPUs.
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: restore only the test thread's original affinity.
            unsafe { SetThreadAffinityMask(GetCurrentThread(), self.0) };
        }
    }
    const N: u64 = PIECE / (8 * 4);
    let (mut d, graphics, _) = state_fixture_with_cbv(true, v2).expect("D3D12 and DXC");
    let mut roots = Roots::default();
    roots.tables[0] = (d.layout(8, &[(2, 0), (4, 1), (6, 2), (8, 3), (2, 4), (4, 5)], &[], &[(2, 6), (4, 7)]), TABLE_A);
    put(ctx!(d.rec, at::LAYOUT, usize) + 0x30, roots.tables[0].0);
    put(ctx!(d.rec, at::PROGRAM, usize) + 0xe8, roots.tables[0].0);
    d.bind(0, 6, d.record(7));
    d.bind(0, 8, d.record(8));
    d.constants(2, ARENA + 0x100, 256);
    d.constants(4, ARENA + 0x240, 64);
    let plan = Plan { slot_entries: vec![], slot_index: Default::default(), stages: vec![], system: None, reno4: None, dwords: 0 };
    let work = Work::Indices { count: 3, instances: 1, first: 0, base: 0 };
    // SAFETY: current processor in the calling thread's group.
    let mask = unsafe { SetThreadAffinityMask(GetCurrentThread(), 1 << GetCurrentProcessorNumber()) };
    assert_ne!(mask, 0);
    let _restore = Restore(mask);
    let cases: &[&str] = if v2 {
        &["draw", "dispatch", "steady draw", "steady dispatch", "watched draw", "watched dispatch", "ready dispatch", "indirect dispatch", "mixed"]
    } else {
        &["table+words", "draw", "dispatch"]
    };
    if v2 {
        d.r.views.describe(15, &Says::Constant { address: HIGH + 0x1000, size: 256 });
        d.write(HIGH + 0x2000, &[1, 1, 1]);
    }
    for &case in cases {
        let steady = case.starts_with("steady");
        let watched = case.starts_with("watched");
        let ready = case == "ready dispatch";
        let indirect = (case == "indirect dispatch").then_some(HIGH + 0x2000);
        let draw = case.ends_with("draw");
        d.set(Pipe::Compute.values().0, if ready { d.record(9) as u64 + 0x7000_0000_0000 } else { 0 });
        let mut samples = [Vec::new(), Vec::new()];
        for round in 0..17 {
            for opt in [false, true, true, false] {
                d.rec.recorder_opt = v2 || opt;
                d.rec.v2 = v2 && opt;
                // SAFETY: only this fixture uses the context. Discard the list
                // after each sample, so its scratch upload can be used again.
                unsafe {
                    assert!(d.rec.begin());
                    if watched {
                        d.rec.open.as_mut().unwrap().touch = Some(Box::default());
                    }
                    d.rec.piece = (WORDS, 0);
                    let start = cycles();
                    match case {
                        "table+words" => {
                            let stage = crate::render::plan::StagePlan {
                                stage: crate::render::desc::Stage::Compute,
                                words: None,
                                root_srvs: vec![],
                                root_uavs: vec![],
                                root_cbvs: vec![],
                                cbvs: vec![],
                                raw_srvs: vec![],
                                structures: vec![],
                                pool: None,
                                srvs: vec![],
                                uavs: vec![],
                                samplers: vec![],
                                halves_index: Default::default(),
                                halves: vec![],
                            };
                            d.rec.views_base = Some(d.records as u64);
                            for j in 0..N {
                                let n = (j & 1) as usize;
                                d.rec.tables[n][0].dirty = true;
                                d.rec.table(if n == 0 { Pipe::Graphics } else { Pipe::Compute }, n, 0, &roots);
                                std::hint::black_box(d.rec.words(n, 0, TABLE_A, j & 2 != 0, &plan, &stage));
                            }
                            d.rec.views_base = None;
                        }
                        // Four draws and four dispatches per burst, changing
                        // graphics PSOs, signatures, stencil and root constants.
                        "mixed" => for j in 0..N {
                            d.raise(engine::table_bits(0));
                            if j & 4 == 0 {
                                d.set(at::PIPELINE, graphics[(j % 3) as usize]);
                                d.set(at::STENCIL, j as u32);
                                d.rec.draw(work);
                            } else {
                                d.set(Pipe::Compute.values().1, j as u32);
                                d.rec.dispatch([1; 3], None);
                            }
                        },
                        _ if draw => for _ in 0..N {
                            if !steady {
                                d.raise(engine::table_bits(0));
                            }
                            d.rec.draw(work);
                        },
                        _ => for _ in 0..N {
                            if !steady && !ready {
                                d.raise(engine::table_bits(0));
                            }
                            d.rec.dispatch([1; 3], indirect);
                        },
                    }
                    let elapsed = cycles() - start;
                    if round > 0 {
                        samples[usize::from(opt)].push(elapsed);
                    }
                    let t = &d.rec.tally;
                    assert_eq!(t.table_words, if ready { 0 } else if steady { 8 } else { N * 8 });
                    assert_eq!(t.draws, if draw { N } else if case == "mixed" { N / 2 } else { 0 });
                    assert_eq!(t.dispatches, if case.ends_with("dispatch") { N } else if case == "mixed" { N / 2 } else { 0 });
                    assert_eq!(t.indirect, if indirect.is_some() { N } else { 0 });
                    d.rec.worked = false;
                    d.rec.end();
                }
            }
        }
        let [off, on] = samples.map(|mut s| {
            s.sort_unstable();
            let mid = s.len() / 2;
            (s[mid - 1] + s[mid]) as f64 / (2 * N) as f64
        });
        println!("{case}: median cycles/call off={off:.1} on={on:.1} saving={:.2}%", (1.0 - on / off) * 100.0);
    }
    assert!(d.ran.lock().unwrap().tokens.is_empty());
    d.quiet();
}

#[test]
fn recorder_hot_fields_fit_the_first_cache_line() {
    use std::mem::{align_of, offset_of};
    assert_eq!(align_of::<Recorder>(), 64);
    assert_eq!(offset_of!(Recorder, open), 64);
    assert_eq!(align_of::<Set>(), 64);
    assert!(offset_of!(Set, system) < 64);
}

#[test]
fn raised_bits_match_with_and_without_callbacks_on_all_pipes() {
    let Some(mut d) = Desk::new("raised-bits", &[], &[]) else { return };
    assert_eq!(d.rec.v2, super::super::dlss_inputs::says("LARP_PC_RECORDER_V2"));
    extern "system" fn change(ctx: usize, bits: u64, observed: usize) {
        put(observed, [bits, peek(ctx + at::PENDING), peek(ctx + at::DRAW_BITS), peek(ctx + at::DISPATCH_BITS)]);
        put(ctx + at::PENDING, engine::table_bits(2) | engine::TARGETS);
        put(ctx + at::DRAW_BITS, 0u64);
    }
    let observed = d.m.of([0u64; 4]);
    d.set(at::CALLBACK_DATA, observed);
    let masks = [0, engine::SHARED & !engine::CALL_BACK, engine::TARGETS, engine::table_bits(3), engine::CALL_BACK, u64::MAX];
    for pipe in [Pipe::Graphics, Pipe::Compute, Pipe::Async] {
        for callback in [0, change as *const () as usize] {
            d.set(at::CALLBACK, callback);
            for pending in masks {
                for own in masks {
                    let mut run = |v2| {
                        d.rec.v2 = v2;
                        put(observed, [0u64; 4]);
                        d.set(at::PENDING, pending);
                        d.set(at::DRAW_BITS, own | 1);
                        d.set(at::DISPATCH_BITS, own | 2);
                        // SAFETY: the desk owns the context, status word and callback data.
                        let result = unsafe { d.rec.raised(pipe) };
                        let after = [at::PENDING, at::DRAW_BITS, at::DISPATCH_BITS].map(|at| ctx!(d.rec, at, u64));
                        (result, after, peek::<[u64; 4]>(observed))
                    };
                    assert_eq!(run(false), run(true), "{pipe:?} {pending:x} {own:x}");
                }
            }
        }
    }
}

#[test]
fn settled_targets_stop_at_the_first_null_and_recheck_depth() {
    let Some((mut d, _, _)) = state_fixture() else { return };
    d.rec.dedup = true;
    d.rec.opt2 = true;
    let colour = ctx!(d.rec, at::TARGETS, usize);
    let depth = ctx!(d.rec, at::DEPTH, usize);
    for v2 in [false, true] {
        d.rec.v2 = v2;
        // SAFETY: this desk owns both target views and the unsubmitted list.
        unsafe {
            assert!(d.rec.begin());
            let bind = |d: &mut Desk| setters(|| d.rec.bind_targets(None).unwrap());
            d.set(at::TARGET_COUNT, 1u32);
            d.set(at::TARGETS, [colour, 0, colour]);
            d.set(at::DEPTH, depth);
            assert_eq!(bind(&mut d), ["OMSetRenderTargets"]);
            d.set(at::TARGET_COUNT, u32::MAX);
            assert!(bind(&mut d).is_empty());
            d.rec.tracker.unbind();
            assert!(bind(&mut d).is_empty());
            assert!(d.rec.tracker.targets_settled());
            d.set(at::TARGETS, 0usize);
            assert_eq!(bind(&mut d), ["OMSetRenderTargets"]);
            d.set(at::DEPTH, 0usize);
            assert_eq!(bind(&mut d), ["OMSetRenderTargets"]);
            d.set(at::TARGETS, colour);
            assert_eq!(bind(&mut d), ["OMSetRenderTargets"]);
            d.set(at::TARGET_COUNT, 0u32);
            assert_eq!(bind(&mut d), ["OMSetRenderTargets"]);
            d.rec.end();
        }
    }
    d.quiet();
}

#[test]
fn transient_dependency_records_match_across_plans_rebuilds_and_lists() {
    let Some(mut d) = Desk::new("watched-table", &[], &[]) else { return };
    persistent(&d);
    d.bind(0, 2, d.record(7));
    d.bind(0, 4, d.record(8));
    let mut roots = Roots::default();
    roots.tables[0] = (d.layout(2, &[(2, 0), (4, 1)], &[], &[]), TABLE_A);
    let plan = Plan { slot_entries: vec![], slot_index: Default::default(), stages: vec![], system: None, reno4: None, dwords: 0 };
    let empty_stage = crate::render::plan::StagePlan {
        stage: crate::render::desc::Stage::Compute,
        words: None,
        root_srvs: vec![],
        root_uavs: vec![],
        root_cbvs: vec![],
        cbvs: vec![],
        raw_srvs: vec![],
        structures: vec![],
        pool: None,
        srvs: vec![],
        uavs: vec![],
        samplers: vec![],
        halves: vec![],
        halves_index: Default::default(),
    };
    let other = plan.clone();
    let mut record = |v2| {
        d.rec.v2 = v2;
        let mut all = vec![];
        for _ in 0..2 {
            // SAFETY: this desk owns the deliberately unsubmitted list, all
            // layouts and the two persistent byte views on this thread.
            unsafe {
                assert!(d.rec.begin());
                d.rec.open.as_mut().unwrap().touch = Some(Box::default());
                for ready in [0, 0, d.record(7) as u64 + 0x7000_0000_0000, 0] {
                    d.set(Pipe::Graphics.values().0, ready);
                    d.rec.tables[0][0].dirty = true;
                    d.rec.table(Pipe::Graphics, 0, 0, &roots);
                    for p in [&plan, &plan, &other, &plan, &other] {
                        d.rec.words(0, 0, TABLE_A, false, p, &empty_stage);
                    }
                }
            }
            let touch = d.rec.open.as_ref().unwrap().touch.as_deref().unwrap();
            assert_eq!(touch.bytes_read.len(), 4 * 2 * 2);
            assert_eq!(touch.stamps.len(), if v2 { 5 } else { 8 });
            all.push(touch.bytes_read.clone());
            d.rec.end();
        }
        all
    };
    assert_eq!(record(false), record(true));
    d.quiet();
}

#[test]
fn v2_rechecks_ready_cbvs_and_transient_descriptors() {
    use super::super::smooth::tests::{available, clean};
    let Some((mut d, _, _)) = available(state_fixture_with_cbv(false, true)) else { return };
    d.rec.dedup = true;
    let layout = d.layout(7, &[(2, 0)], &[], &[(2, 6)]);
    put(ctx!(d.rec, at::PROGRAM, usize) + 0xe8, layout);
    d.constants(2, ARENA + 0x100, 256);
    d.arena_words(0x100, &[10]);
    d.write(HIGH + 0x1000, &[20]);
    d.write(HIGH + 0x1100, &[30]);
    let ready = Pipe::Compute.values().0;
    let mut run = |v2| {
        d.rec.v2 = v2;
        d.write(RESULTS, &[0]);
        d.set(ready, 0u64);
        d.bind(0, 2, d.record(9));
        let mut calls = vec![dispatch_state(&mut d), dispatch_state(&mut d)];
        d.bind(0, 2, d.record(10));
        d.raise(engine::table_bits(0));
        calls.push(dispatch_state(&mut d));
        // No raised bits for the switch to a ready table, or for its CBV
        // changing in place. Only the root address is read from slot 15.
        d.set(ready, d.record(9) as u64 + 0x7000_0000_0000);
        for address in [HIGH + 0x1000, HIGH + 0x1100] {
            d.r.views.describe(15, &Says::Constant { address, size: 256 });
            calls.push(dispatch_state(&mut d));
        }
        assert_eq!(d.results(1), [14 + 14 + 15 + 24 + 34]);
        clean(&d.gpu);
        calls
    };
    let reference = run(false);
    assert_eq!(run(true), reference);
    assert_eq!(reference[4], ["SetComputeRootConstantBufferView"]);
}

#[test]
fn signature_reset_invalidates_every_root_slot_without_a_sentinel_value() {
    let mut set = Set::default();
    for signature in [1, 2, 1] {
        set.anew(signature);
        assert_eq!((set.bound_mask, set.src_mask, set.cbv_mask), (0, 0, 0));
        for param in 0..64 {
            let value = if param == 63 { u64::MAX } else { u64::from(param) << 8 };
            assert!(set.changed(param, value));
            assert!(!set.changed(param, value));
            set.remember(param, 5, param, 16, 0);
        }
        assert_eq!((set.bound_mask, set.src_mask), (u64::MAX, u64::MAX));
        assert_eq!(set.block(0, &[0, 0x8000_0000]), Some((0, false)));
        assert_eq!(set.block(0, &[0, 0x8000_0000]), Some((0, true)));
    }
}

/// What the engine draws and computes is named in front of it with its program, once where the same follows itself, whichever way it is recorded
/// ([`trail`]).
#[test]
fn draws_and_dispatches_are_named_for_the_end_of_the_log() {
    use super::super::smooth::tests::available;
    let Some((mut d, graphics, compute)) = available(state_fixture()) else { return };
    trail::start(&d.gpu.device);
    d.rec.dedup = true;
    for opt2 in [true, false] {
        d.rec.opt2 = opt2;
        let told = trail::tests::pieces(|| {
            draw_state(&mut d);
            draw_state(&mut d);
            dispatch_state(&mut d);
            dispatch_state(&mut d);
            d.set(at::PROGRAM, compute[1]);
            dispatch_state(&mut d);
            // (The same pipeline as before is still set: named all the same.)
            draw_state(&mut d);
            d.set(at::PIPELINE, graphics[2]);
            draw_state(&mut d);
            d.rec.end();
        });
        let work: Vec<&str> = told.iter().map(String::as_str).filter(|p| p.starts_with("draw") || p.starts_with("dispatch")).collect();
        assert_eq!(
            work,
            ["draw 0000000000000052", "dispatch 0000000000000054", "dispatch 0000000000000055", "draw 0000000000000052", "draw 0000000000000053"],
            "{told:?}"
        );
        assert_eq!(told.last().map(String::as_str), Some("back to the layouts between lists"));
        d.set(at::PROGRAM, compute[0]);
        d.set(at::PIPELINE, graphics[0]);
    }
    d.quiet();
}

/// The first two differ in their depth bias alone and share a pipeline ([`list_bias`]), the third has none. The list is told behind the pipeline, and
/// alone from one of the two to the other; never what it holds already, and again where something came between.
#[test]
fn a_shared_pipeline_is_told_its_depth_bias_and_nothing_twice() {
    use super::super::smooth::tests::{available, clean};
    let biased = |clamp: f32, slope: f32| words(&[3, 1, 0, 0, clamp.to_bits(), slope.to_bits(), 1, 0, 0, 0, 0]);
    let fixture = state_fixture_of(false, false, |objects| {
        *objects = [
            drawing(3, 0x52, true), drawing(3, 0x52, true), drawing(3, 0x53, true),
            Object { programs: vec![(5, 0x54)], parts: vec![] }, Object { programs: vec![(5, 0x55)], parts: vec![] },
        ];
        objects[0].parts[0].1 = biased(0.003, 2.265_625);
        objects[1].parts[0].1 = biased(0.0015, 0.906_25);
    });
    let Some((mut d, graphics, _)) = available(fixture) else { return };
    let shares = super::super::list_bias::on(&d.gpu.device);
    let with = |all: &[&'static str]| -> Vec<&'static str> {
        all.iter().flat_map(|&s| if shares && s == "SetPipelineState" { vec![s, "RSSetDepthBias"] } else { vec![s] }).collect()
    };
    d.rec.dedup = true;
    for opt2 in [true, false] {
        d.rec.opt2 = opt2;
        d.set(at::PIPELINE, graphics[0]);
        assert_eq!(draw_state(&mut d), with(DRAW_STATE));
        assert!(draw_state(&mut d).is_empty());
        for next in [1, 0, 1] {
            d.set(at::PIPELINE, graphics[next]);
            assert_eq!(draw_state(&mut d), [if shares { "RSSetDepthBias" } else { "SetPipelineState" }]);
            assert!(draw_state(&mut d).is_empty());
        }
        // One without a bias in between: the pipeline is another one, and the bias of the next is told anew though the last one was the same.
        d.set(at::PIPELINE, graphics[2]);
        assert_eq!(draw_state(&mut d)[0], "SetPipelineState");
        assert!(!draw_state(&mut d).contains(&"RSSetDepthBias"));
        d.set(at::PIPELINE, graphics[1]);
        assert_eq!(draw_state(&mut d), with(&DRAW_STATE[9..]));
        // Work of the other kind takes the pipeline's place, and a new list begins with nothing.
        dispatch_state(&mut d);
        assert!(draw_state(&mut d).windows(2).any(|w| w == ["SetPipelineState", "RSSetDepthBias"]) == shares);
        d.rec.end();
        assert_eq!(draw_state(&mut d), with(DRAW_STATE));
        d.rec.end();
    }
    clean(&d.gpu);
}

#[test]
fn state_dedup_tracks_live_values_signatures_and_list_boundaries() {
    use super::super::smooth::tests::{available, clean};
    let Some((mut d, graphics, compute)) = available(state_fixture()) else { return };
    d.rec.dedup = true;
    assert_eq!(draw_state(&mut d), DRAW_STATE);
    assert!(draw_state(&mut d).is_empty());
    d.set(at::PIPELINE, graphics[1]);
    assert_eq!(draw_state(&mut d), ["SetPipelineState"]);
    d.set(at::PIPELINE, graphics[2]);
    assert_eq!(draw_state(&mut d), [
        "SetPipelineState", "SetGraphicsRootSignature", "SetGraphicsRoot32BitConstants",
        "SetGraphicsRootDescriptorTable", "SetGraphicsRootDescriptorTable",
    ]);
    d.set(at::PIPELINE, graphics[0]);
    assert_eq!(draw_state(&mut d), &DRAW_STATE[9..]);
    // Equal as floats, different bits. The effective scissor is still the same.
    d.set(at::VIEWPORT, -0.0f32);
    d.set(at::SCISSOR, [0i32, 0, 32, 32]);
    d.set(at::BLEND_FACTOR, -0.0f32);
    d.set(at::STENCIL, 7u32);
    d.set(Pipe::Graphics.values().1, -0.0f32);
    assert_eq!(draw_state(&mut d), ["RSSetViewports", "OMSetBlendFactor", "OMSetStencilRef", "SetGraphicsRoot32BitConstants"]);
    d.set(at::STENCIL, 0x107u32);
    d.set(at::SCISSOR, [0i32, 0, 4, 4]);
    d.set(at::VERTEX_PLACE + 8, (16u64 << 32) | 16);
    d.set(at::TOPOLOGY, 5u8);
    let index = ctx!(d.rec, at::INDEX, usize);
    put(index + 8, 4u32);
    assert_eq!(draw_state(&mut d), ["RSSetScissorRects", "IASetVertexBuffers", "IASetPrimitiveTopology", "IASetIndexBuffer"]);
    assert!(draw_state(&mut d).is_empty());
    d.set(at::DEPTH_STATE, 1u16);
    d.set(at::DEPTH_BOUNDS, [0.25f32, 1.0]);
    assert_eq!(draw_state(&mut d), ["OMSetDepthBounds"]);
    d.bind(0, 2, d.record(10));
    d.raise(engine::table_bits(0));
    assert_eq!(draw_state(&mut d), ["SetGraphicsRootDescriptorTable"]);
    assert_eq!(dispatch_state(&mut d), DISPATCH_STATE);
    assert!(dispatch_state(&mut d).is_empty());
    d.set(Pipe::Compute.values().1, 4u32);
    assert_eq!(dispatch_state(&mut d), ["SetComputeRoot32BitConstants"]);
    d.set(at::PROGRAM, compute[1]);
    assert_eq!(dispatch_state(&mut d), [
        "SetPipelineState", "SetComputeRootSignature", "SetComputeRootUnorderedAccessView",
        "SetComputeRootDescriptorTable", "SetComputeRootDescriptorTable", "SetComputeRoot32BitConstants",
    ]);
    assert_eq!(draw_state(&mut d), DRAW_STATE);
    d.rec.split();
    assert_eq!(draw_state(&mut d), DRAW_STATE);
    let readback = super::super::testgpu::committed(&d.gpu.device, D3D12_HEAP_TYPE_READBACK, 4, D3D12_RESOURCE_FLAG_NONE);
    let (buffer, offset) = d.r.space.place(RESULTS).unwrap();
    // SAFETY: an isolated external pass can replace the heaps on its own list.
    // Both buffers live until AtOnce completes the four-byte copy.
    assert!(unsafe {
        d.rec.aside(&[], |list| {
            list.SetDescriptorHeaps(&[]);
            list.CopyBufferRegion(&readback, 0, buffer, offset, 4);
        })
    });
    assert_eq!(draw_state(&mut d), DRAW_STATE);
    // The callback can consume its own bit. Its presence before the call
    // still invalidates every shadow on this list.
    extern "system" fn consume(ctx: usize, bits: u64, data: usize) {
        put(ctx + at::DRAW_BITS, bits & !engine::CALL_BACK);
        put(data, true);
    }
    let called = d.m.of(false);
    d.set(at::CALLBACK, consume as *const () as usize);
    d.set(at::CALLBACK_DATA, called);
    d.raise(engine::CALL_BACK);
    assert_eq!(draw_state(&mut d), DRAW_STATE);
    assert!(peek::<bool>(called));
    d.set(at::CALLBACK, 0usize);
    // SAFETY: both targets have a live zero clear tracker.
    unsafe { d.rec.clear(1, true, false) };
    // Another clear also needs current descriptors before any intervening draw.
    assert_eq!(setters(|| unsafe { d.rec.clear(1, false, false) }), ["OMSetRenderTargets"]);
    assert_eq!(draw_state(&mut d), DRAW_STATE);
    assert_eq!(d.results(1), [5 + 5 + 6 + 6]);
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.dispatches), d.count(|c| &c.left_out)), (15, 4, 0));
    clean(&d.gpu);
    assert!(d.r.whys.lock().unwrap().is_empty(), "{}", d.r.line());
}

#[test]
fn state_dedup_zero_replays_every_setter_and_keeps_every_call() {
    use super::super::smooth::tests::{available, clean};
    let Some((mut d, _, _)) = available(state_fixture()) else { return };
    let option = std::env::var("LARP_PC_RECORDER_STATE_DEDUP").ok();
    assert_eq!(d.rec.dedup, super::super::dlss_inputs::unless_off(option.as_deref()));
    assert!(super::super::dlss_inputs::unless_off(None));
    // Exercise the same parser without mutating the process environment of other tests.
    d.rec.dedup = super::super::dlss_inputs::unless_off(Some("0"));
    for _ in 0..3 {
        assert_eq!(draw_state(&mut d), DRAW_STATE);
    }
    for _ in 0..3 {
        assert_eq!(dispatch_state(&mut d), DISPATCH_STATE);
    }
    assert_eq!(d.results(1), [12]);
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.dispatches), d.count(|c| &c.left_out)), (3, 3, 0));
    clean(&d.gpu);
    assert!(d.r.whys.lock().unwrap().is_empty(), "{}", d.r.line());
}

/// Draws of every kind into one picture, read by a dispatch after a barrier of the engine's.
#[test]
fn draws_of_every_kind_make_the_picture_they_should() {
    let quad = format!("#define QUAD\n{FINDS}{COLOURS}");
    let sources = [("vs_6_0", PLACES), ("ps_6_6", &format!("{FINDS}{COLOURS}")), ("ps_6_6", &quad), ("ps_6_0", SHOWS_DEPTH), ("cs_6_0", READS_PICTURE), ("cs_6_0", WRITES_PICTURE)];
    let code: Vec<_> = sources.iter().map_while(|(profile, source)| compiled(profile, source)).collect();
    let Ok([places, colours, masked, shows, picture, writes]) = <[Vec<u8>; 6]>::try_from(code) else { return };
    let table = [0, u32::from(TABLE_A), TABLE, 0];
    let system = [vec![], vec![252, 253], vec![]];
    let a = u32::from(TABLE_A);
    let programs = [
        (0x51, 1, 0, Data { words: vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 1]], ..Data::of(VERTEX) }.written(), places),
        (0x52, 2, 0, Data { words: vec![table], roots: system.clone(), ..Data::of(PIXEL) }.written(), colours),
        (0x52, 0, 0, Data { words: vec![table, [1, 0, MASK, 0]], roots: system, ..Data::of(PIXEL) }.written(), masked),
        (0x53, 2, 0, Data { srvs: vec![[0, a, 1, 2]], ..Data::of(PIXEL) }.written(), shows),
        (0x54, 3, 0, Data { srvs: vec![[0, a, 0, 2]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) }.written(), picture),
        (0x55, 3, 0, Data { uavs: vec![[0, a, 1, 2]], ..Data::of(COMPUTE) }.written(), writes),
    ];
    let objects = [
        drawing(19, 0x52, true),
        drawing(32, 0x52, true),
        drawing(3, 0x52, true),
        drawing(3, 0x53, false),
        Object { programs: vec![(5, 0x54)], parts: vec![] },
        Object { programs: vec![(5, 0x55)], parts: vec![] },
    ];
    let Some(mut d) = Desk::new("draws", &programs, &objects) else { return };
    // The engine's records of pipelines: made (its sign), and the API's object.
    let pipelines: Vec<usize> = (1..=4usize)
        .map(|object| {
            let p = d.m.take(0x40);
            put(p + 0x1d, 0x80u8);
            put(p + 0x38, object);
            p
        })
        .collect();
    // Both kinds of programs have one table: constants, a texture or two.
    let of_draws = d.layout(2, &[(4, 1)], &[], &[(1, 0)]);
    let of_dispatches = d.layout(2, &[(6, 0)], &[(2, 1)], &[]);
    let layout = d.m.take(0x90);
    put(layout + 0x30, of_draws);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [CONSTANTS, 2]);
    // (Looked up, the pipeline is the one for triangles.)
    put(layout + 0x80, pipelines[2]);
    d.set(at::LAYOUT, layout);
    let compute = [5usize, 6].map(|object| {
        let p = d.m.take(0x130);
        put(p + 0xe8, of_dispatches);
        put(p + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
        put(p + 0x112, [ROOT_UAV, 1]);
        put(p + 0x120, object);
        p
    });
    d.set(Pipe::Compute.values().3, RESULTS);

    // The pictures: what the draws go to, their depth, and one a dispatch writes.
    let shape = |format, flags| [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, format, 1, 0, 0, flags, 0u32];
    let [colour, depth, other] = [(28, TARGET), (40, DEPTH), (28, UNORDERED)].map(|(format, flags)| api::plain(shape(format, flags), 0));
    let onto = d.onto(0, colour, false, None);
    let deep = d.onto(0, depth, true, None);
    // Tested only: bit 0 of the third word.
    let tested = d.onto(0, depth, true, Some([40, 3, 1, 0, 0, 0]));
    d.r.views.own(30, colour, &shape(28, TARGET), None, false);
    d.r.views.own(31, depth, &shape(40, DEPTH), Some(&[41, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0]), false);
    d.r.views.own(32, other, &shape(28, UNORDERED), Some(&[28, 4, 0, 0, 0, 0, 0, 0, 0, 0]), true);
    d.r.views.own(33, other, &shape(28, UNORDERED), None, false);
    d.set(at::TARGETS, onto);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::DEPTH, deep);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);

    // Vertices: three corners of all of it, four of its left half, a triangle over all of it.
    let places: [[f32; 2]; 10] =
        [[-1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [0.0, 1.0], [0.0, -1.0], [-1.0, -1.0], [-1.0, 1.0], [3.0, 1.0], [-1.0, -3.0]];
    let colours = |n| [f32::from(n < 3), f32::from((3..7).contains(&n)), f32::from(n >= 7), 1.0];
    d.write(HIGH, &places.concat().iter().map(|f| f.to_bits()).collect::<Vec<_>>());
    d.write(HIGH + 0x100, &(0..10).flat_map(colours).map(f32::to_bits).collect::<Vec<_>>());
    d.write(HIGH + 0x400, &[1 << 16, 2, 2 | 3 << 16]);
    d.write(HIGH + 0x500, &[8 << 16 | 7, 9]);
    let buffer = |d: &mut Desk, address: u64, count: u32, stride: u16| {
        let o = d.m.take(0x40);
        put(o + 0x38, address);
        put(o + 8, count);
        // (Some engine buffers have more in the bits above.)
        put(o + 0xc, stride | 0x3000);
        o
    };
    let (of_places, of_colours) = (buffer(&mut d, HIGH, 10, 8), buffer(&mut d, HIGH + 0x80, 288, 1));
    // A place with nothing in it: the engine moves the rest up. The colours begin 128 bytes into their buffer.
    d.set(at::VERTEX, [of_places, 0, of_colours]);
    d.set(at::VERTEX_COUNT, 3u32);
    d.set(at::VERTEX_PLACE, [8u64, 0, 0x80 << 32 | 16]);
    let quads = buffer(&mut d, HIGH + 0x400, 6, 2);
    put(d.r.engine.quad_indices, quads);
    let own = buffer(&mut d, HIGH + 0x500, 3, 2);
    d.set(at::INDEX, own);
    d.arena_words(0x40, &[0f32.to_bits()]);
    d.arena_words(0x80, &[1f32.to_bits()]);
    d.constants(1, ARENA + 0x40, 16);
    d.bind(0, 4, d.record(31));
    let constants = Pipe::Graphics.values().1;
    let rows = |d: &Desk, from: i32, to: i32| d.set(at::SCISSOR, [0, from, 8, to - from]);

    // SAFETY: the context is as the engine leaves it before each draw, and this is its thread.
    unsafe {
        d.set(constants, [0u32, 0.6f32.to_bits()]);
        // All of it red, by three corners; wider than the viewport, as passes leave it that want no scissor.
        d.set(at::SCISSOR, [0i32, 0, 16384, 16384]);
        d.set(at::PIPELINE, pipelines[0]);
        d.set(at::TOPOLOGY, engine::RECTANGLES);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 });
        // The left half green, by four.
        d.set(at::PIPELINE, pipelines[1]);
        d.set(at::TOPOLOGY, engine::QUADS);
        d.rec.draw(Work::Vertices { count: 4, instances: 1, first: 3 });
        // Two rows blue, by indices, with the pipeline looked up.
        d.set(at::PIPELINE, 0usize);
        d.set(at::TOPOLOGY, 4u8);
        d.raise(engine::PIPELINE);
        rows(&d, 0, 2);
        d.rec.draw(Work::Indices { count: 3, instances: 1, first: 0, base: 0 });
        // Two rows with other constants, by arguments of the card's.
        d.write(HIGH + 0x600, &[3, 1, 7, 0]);
        d.constants(1, ARENA + 0x80, 16);
        d.raise(engine::table_bits(0));
        rows(&d, 6, 8);
        d.rec.draw(Work::Indirect { kind: 0, address: HIGH + 0x600 });
        // In two more only the second pixel of each four.
        d.set(at::QUAD_MASK, 0xffff_0000u64);
        rows(&d, 4, 6);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        // None of them: nothing to draw.
        d.set(at::QUAD_MASK, 0u64);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        assert_eq!(d.count(|c| &c.masked), 1);
        d.set(at::QUAD_MASK, u64::MAX);
        // The depth there is out of these bounds: nothing.
        d.set(at::DEPTH_STATE, 1u16);
        d.set(at::DEPTH_BOUNDS, [0.75f32, 1.0]);
        rows(&d, 0, 8);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        d.set(at::DEPTH_STATE, 0u16);
        // The depth on the picture where it is tested against: in the two last columns. (This one and the next are written down.)
        let looks = crate::render::sheet::Programs::new(&d.gpu.device).unwrap();
        listing::begin(&d.gpu.device, &looks).unwrap();
        d.set(at::DEPTH, tested);
        d.set(at::PIPELINE, pipelines[3]);
        d.raise(engine::PIPELINE | engine::TARGETS);
        d.set(at::SCISSOR, [6i32, 0, 2, 8]);
        d.set(constants, [0u32, 0.75f32.to_bits()]);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        // Farther than what is there: nothing.
        d.set(at::SCISSOR, [0i32, 0, 8, 8]);
        d.set(constants, [0u32, 0.25f32.to_bits()]);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
    }
    d.rec.tell();
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.left_out)), (8, 1), "{}", d.r.line());
    let mut want = [[0u32; 8]; 8];
    for (y, row) in want.iter_mut().enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            *p = match (x, y) {
                // (0.6 of 255.)
                (6.., _) => 0xff99_9999,
                (_, 0..2) => BLUE,
                (_, 6..) => MAGENTA,
                (_, 4..6) if x & 1 == 1 && y & 1 == 0 => MAGENTA,
                (0..4, _) => GREEN,
                _ => RED,
            };
        }
    }

    // A dispatch reads the picture: the engine says so first, by a record among its barriers.
    let barrier = |d: &mut Desk, object: usize, from: u32, to: u32| {
        let record = d.m.take(64);
        put(record + 0x10, [from, to]);
        put(record + 0x18, object);
        put(record + 0x20, [u32::MAX, 0, 0, 0, 0, 0]);
        let b = engine::GRAPHICS_BLOCK;
        d.set(b + block::GROUPS, [1u32, 1]);
        d.set(b + block::GROUPS + 8, record);
        d.set(b + block::GROUP_COUNT, 1u32);
    };
    let picture = |d: &mut Desk, slot: u32| {
        d.set(at::PROGRAM, compute[0]);
        d.bind(0, 6, d.record(slot));
        d.raise(engine::table_bits(0));
        // SAFETY: as above.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        let all = d.results(64);
        <[[u32; 8]; 8]>::try_from(all.chunks(8).map(|r| r.try_into().unwrap()).collect::<Vec<_>>()).unwrap()
    };
    barrier(&mut d, colour, 2, 6);
    let got = picture(&mut d, 30);
    assert_eq!(got, want, "{got:08x?}");
    // The list's end is written down too: what became of the draws, and what is in the textures behind them.
    let listing = listing::end().unwrap();
    // SAFETY: as above.
    assert!(unsafe { d.rec.aside(&[], |list| listing.resolve(list, &d.gpu.device)) });
    assert_eq!(d.results(1).len(), 1);
    let line = d.r.textures.of(0xb000, &[2, 0, 0, 0, 64, 0, 1, 1 | 1 << 16, 10, 1, 0, 0, UNORDERED, 0]).expect("a texture of one dimension");
    let views: ID3D12DescriptorHeap = unsafe {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
        d.gpu.device.CreateDescriptorHeap(&desc).unwrap()
    };
    let at = unsafe { views.GetCPUDescriptorHandleForHeapStart() };
    assert!(crate::render::sheet::look_at(&d.gpu.device, &line, at).is_none(), "no picture of it");
    let list = listing.text().unwrap();
    println!("{list}");
    let counts: Vec<&str> = list.lines().filter_map(|l| l.split(" COUNTS ").nth(1)).collect();
    assert_eq!(counts, ["vertices 3 groups 0 triangles 1 clipped 1 pixels 16", "vertices 3 groups 0 triangles 1 clipped 1 pixels 0"], "{list}");
    let left = |object: usize| {
        let name = format!(" LEFT tex{}: ", d.r.textures.get(object).unwrap().id);
        list.lines().find_map(|l| l.split(&name).nth(1)).unwrap_or_else(|| panic!("{name}: {list}"))
    };
    assert!(left(colour).starts_with("least [0.0, 0.0, 0.0] greatest [1.0, 1.0, 1.0] mean "), "{list}");
    // First stand the lists in the order they ran in, those of the frame alone: here it is one.
    let ran = list.lines().next().and_then(|l| l.strip_prefix("RAN ")).unwrap();
    assert!(list.lines().skip(1).all(|l| l.starts_with(&format!("{ran}.")) || l.starts_with(&format!("{ran} LEFT "))), "{list}");

    // Another list: the target is one again without a word of the engine's, and what a dispatch wrote is read by the next.
    unsafe {
        d.set(at::DEPTH, deep);
        d.set(at::PIPELINE, pipelines[0]);
        d.set(at::TOPOLOGY, engine::RECTANGLES);
        d.raise(engine::PIPELINE | engine::TARGETS);
        d.set(at::SCISSOR, [0i32, 0, 8, 1]);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 });
        want[0] = [RED; 8];
        barrier(&mut d, colour, 2, 6);
        assert_eq!(picture(&mut d, 30), want);

        // Nothing was done with the other one so far: it takes no memory, and its views show nothing. A barrier for programs that read it
        // changes nothing of that; when some are to write it, it is there, and in the views that were written before.
        assert!(d.r.textures.get(other).is_none() && d.r.textures.get(colour).is_some());
        assert_eq!(picture(&mut d, 33), [[0; 8]; 8]);
        d.rec.first_use(other, [0xffff; 3], false);
        assert!(d.r.textures.get(other).is_none());
        println!("{}", d.r.views.line());
        d.rec.first_use(other, [0xffff; 3], true);
        assert!(d.r.textures.get(other).is_some_and(|t| t.bytes() >= 4 * 64));
        println!("{}\n{}", d.r.views.line(), d.r.textures.line());
        d.set(at::PROGRAM, compute[1]);
        d.bind(1, 2, d.record(32));
        d.raise(engine::table_bits(0));
        d.rec.dispatch([1, 1, 1], None);
        barrier(&mut d, other, 3, 6);
        let got = picture(&mut d, 33);
        assert_eq!(got, std::array::from_fn(|y| std::array::from_fn(|x| 0xff00_0000 | (y as u32) << 8 | x as u32)));
    }
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

/// Compute programs write a depth texture through places the title filled at the start. What they write in its stead comes in the middle of a list
/// that has copies of those places from before, goes after a while, and comes again with the texels of the time before. The same without any of that.
#[test]
fn depth_is_written_by_dispatches_whenever_what_they_write_came() {
    const WRITES: &str = "
        RWTexture2D<float> picture : register(u0, space2);
        RWTexture2D<float> again : register(u1, space2);
        [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) { picture[p] = again[p] + (p.y * 8 + p.x + 1) / 256.0; }";
    const READS: &str = "
        Texture2D<float> picture : register(t0, space2);
        RWByteAddressBuffer o : register(u4, space1);
        [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) { o.Store(4 * (p.y * 8 + p.x), uint(picture[p] * 256 + 0.5)); }";
    let (Some(writes), Some(reads)) = (compiled("cs_6_0", WRITES), compiled("cs_6_0", READS)) else { return };
    let a = u32::from(TABLE_A);
    let programs = [
        (0x54, 3, 0, Data { srvs: vec![[0, a, 0, 2]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) }.written(), reads),
        (0x55, 3, 0, Data { uavs: vec![[0, a, 1, 2], [1, a, 2, 2]], ..Data::of(COMPUTE) }.written(), writes),
    ];
    let objects = [0x54, 0x55].map(|hash| Object { programs: vec![(5, hash)], parts: vec![] });
    for lazy in [true, false] {
        let make = |device: &ID3D12Device| Textures::thrifty(device, lazy, true);
        let Some(mut d) = Desk::with_textures("late-twins", &programs, &objects, make) else { return };
        let layout = d.layout(3, &[(6, 0)], &[(2, 1), (4, 2)], &[]);
        let [reads, writes] = [1usize, 2].map(|object| {
            let p = d.m.take(0x130);
            put(p + 0xe8, layout);
            put(p + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
            put(p + 0x112, [ROOT_UAV, 1]);
            put(p + 0x120, object);
            p
        });
        d.set(Pipe::Compute.values().3, RESULTS);
        let shape = [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, 40, 1, 0, 0, DEPTH | UNORDERED, 0u32];
        let depth = api::plain(shape, 0);
        d.r.views.own(31, depth, &shape, None, false);
        // (Not side by side: the list copies them to have them so.)
        d.r.views.own(32, depth, &shape, None, true);
        d.r.views.own(40, depth, &shape, None, true);
        d.bind(0, 6, d.record(31));
        d.bind(1, 2, d.record(32));
        d.bind(1, 4, d.record(40));
        let dispatch = |d: &mut Desk, program: usize| {
            d.set(at::PROGRAM, program);
            d.raise(engine::table_bits(0));
            // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
            unsafe { d.rec.dispatch([1, 1, 1], None) };
        };
        let times = |n: u32| (1..=64).map(|i| n * i).collect::<Vec<_>>();
        // Something else was done with it so far.
        let tex = d.r.textures.of(depth, &shape).expect("a texture");
        assert_eq!(tex.twins().is_none(), lazy);
        // Nobody said that it is written: nothing comes of this, but the list has a copy of the place from here on.
        dispatch(&mut d, writes);
        assert_eq!(tex.twins().is_none(), lazy);
        d.rec.tell();
        assert_eq!(d.count(|c| &c.runs), 1);
        let lists = d.ran.lock().unwrap().tokens.len();
        d.rec.first_use(depth, [0xffff; 3], true);
        assert!(tex.twins().is_some());
        dispatch(&mut d, writes);
        d.rec.first_use(depth, [0xffff; 3], false);
        dispatch(&mut d, reads);
        assert_eq!(d.ran.lock().unwrap().tokens.len(), lists, "all of it is in one list");
        assert_eq!(d.results(64), times(1), "lazy: {lazy}");

        // Long after that the card's memory is short.
        d.rec.segment();
        d.r.textures.starve(1 << 16);
        assert!(tex.twins().is_none());
        dispatch(&mut d, reads);
        assert_eq!(d.results(64), times(1), "the depth texture has it");
        d.rec.first_use(depth, [0xffff; 3], true);
        dispatch(&mut d, writes);
        d.rec.first_use(depth, [0xffff; 3], false);
        dispatch(&mut d, reads);
        assert_eq!(d.results(64), times(2), "it goes on from there");
        assert_eq!(d.count(|c| &c.dispatches), 6);
        d.rec.segment();
        d.r.frame();
        d.quiet();
    }
}

/// The engine's objects of textures and buffers.
impl Desk {
    fn texture(&mut self, format: u8, flags: u32, mips: u8, rows: bool, address: u64) -> (usize, usize, [u32; 14]) {
        let shape = [3, 0, 0, 0, 8, 0, 8, 1 | u32::from(mips) << 16, u32::from(format), 1, 0, 0, flags, 0u32];
        let api = if rows { api::buffer(address, 65536) } else { api::plain(shape, address) };
        let o = self.m.take(0x90);
        put(o + 0xe, if rows { 0x100u16 } else { 0 });
        put(o + 0x10, 0x980 | if rows { 1u16 << 3 } else { 0 });
        put(o + 0x12, 1u16);
        put(o + 0x20, api);
        put(o + 0x38, [8u16, 8, 1]);
        put(o + 0x3e, [1u8, format]);
        put(o + 0x42, mips);
        (o, api, shape)
    }
    /// A view of such an object to draw into it, as the engine's device writes it.
    fn onto(&mut self, texture: usize, object: usize, depth: bool, words: Option<[u32; 6]>) -> usize {
        let (record, v) = (self.m.take(128), self.m.take(0x28));
        // SAFETY: the room there is for one.
        unsafe { super::super::targets::write(record as u64, depth, object, words.as_ref()) };
        put(v + 8, texture);
        put(v + 0x20, record);
        v
    }
    fn bytes_object(&mut self, address: u64, count: u32, stride: u16) -> usize {
        let api = api::buffer(address, 65536);
        let o = self.m.take(0x40);
        // (Its bytes begin 16 behind the resource's.)
        put(o + 0x10, 0x40u16);
        put(o + 0x14, 16u32);
        put(o + 8, count);
        put(o + 0xc, stride);
        put(o + 0x20, api);
        put(o + 0x38, address + 16);
        o
    }
    /// One end of a copy: its object (or bytes of the processor's), the two words behind it, its box and subresource.
    fn end(&mut self, kind: i32, object: usize, words: [u64; 2], area: [u32; 6], part: u32) -> usize {
        let e = self.m.take(0x40);
        put(e, kind);
        put(e + 8, object);
        put(e + 0x10, words);
        put(e + 0x20, area);
        put(e + 0x38, part);
        e
    }
    fn copy(&mut self, to: usize, from: usize) {
        // SAFETY: ends as the engine describes them; the context's thread.
        unsafe { self.rec.copy(to, from) };
    }
    fn memory(&mut self, address: u64, count: usize) -> Vec<u32> {
        self.rec.end();
        let (buffer, at) = self.r.space.place(address).expect("memory");
        self.gpu.read_buffer(buffer, at, 4 * count as u64).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    }
}

#[test]
fn buffer_shadows_are_invalidated_by_recorded_copies_and_timestamps() {
    let Some(mut d) = Desk::new("shadow-invalidation", &[], &[]) else { return };
    let len = 32 << 10;
    let address = d.m.take(len) as u64;
    let object = d.m.take(0x48);
    put(object + 8, len as u32);
    put(object + 0xc, 1u16);
    put(object + 0xe, 0x10u16);
    put(object + 0x10, 0x8du16);
    put(object + 0x18, address);
    let lock = d.m.take(64);
    put(lock, address);
    put(lock + 0x30, object);
    put(lock + 0x3c, 2u8);
    let q = d.m.take(0x68);
    put(q + 0x58, address);
    let buffers = d.r.buffers.clone();
    let space = d.r.space.clone();
    let written = || space.counts.written.load(Relaxed);
    // SAFETY: live simulated engine objects and an exclusive recorder. Desk
    // submits synchronously before the next CPU unlock of the same bytes.
    unsafe {
        buffers.created(object);
        d.write(HIGH, &[0x12345678]);
        for clock in [false, true] {
            buffers.unlocked(lock);
            buffers.unlocked(lock);
            let before = written();
            buffers.unlocked(lock);
            let enabled = super::super::dlss_inputs::says("LARP_PC_BUFFER_DIFF");
            assert_eq!(written() - before, if enabled { 0 } else { len as u64 });
            let stamp = space.stamp(address, len as u64);
            if clock {
                d.rec.end_time(q, 0);
                assert_ne!(d.memory(address, 2), [0, 0]);
            } else {
                assert!(d.rec.begin());
                d.rec.copy_bytes(address + 4, HIGH, 4).unwrap();
                assert_eq!(d.memory(address, 2), [0, 0x12345678]);
            }
            assert_eq!(space.stamp(address, len as u64), stamp);
            let before = written();
            buffers.unlocked(lock);
            assert_eq!(written() - before, len as u64);
            assert_eq!(d.memory(address, 2), [0, 0]);
        }
    }
    buffers.released(object);
    assert!(d.r.whys.lock().unwrap().is_empty(), "{}", d.r.line());
    assert_eq!(d.gpu.complaints(), Vec::<String>::new());
}

/// Clears, copies of every kind and queries.
#[test]
fn clears_copies_and_queries_do_what_the_engine_asks() {
    let sources = [("vs_6_0", PLACES.to_owned()), ("ps_6_6", format!("{FINDS}{COLOURS}")), ("cs_6_0", READS_PICTURE.to_owned())];
    let code: Vec<_> = sources.iter().map_while(|(profile, source)| compiled(profile, source)).collect();
    let Ok([places, colours, picture]) = <[Vec<u8>; 3]>::try_from(code) else { return };
    let a = u32::from(TABLE_A);
    let programs = [
        (0x51, 1, 0, Data { words: vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 1]], ..Data::of(VERTEX) }.written(), places),
        (0x52, 2, 0, Data { words: vec![[0, a, TABLE, 0]], roots: [vec![], vec![252, 253], vec![]], ..Data::of(PIXEL) }.written(), colours),
        (0x54, 3, 0, Data { srvs: vec![[0, a, 0, 2]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) }.written(), picture),
    ];
    // (Tested against the depth, which has a stencil here.)
    let mut tested = drawing(19, 0x52, false);
    tested.parts.iter_mut().filter(|p| p.0 == 16).for_each(|p| p.1 = words(&[20]));
    let objects = [tested, Object { programs: vec![(5, 0x54)], parts: vec![] }];
    let Some(mut d) = Desk::new("copies", &programs, &objects) else { return };
    const FAR: u64 = 0x7_0000_0000;
    d.r.space.hold(FAR, 6 << 20).expect("memory");

    let (colour, colour_api, colour_shape) = d.texture(28, TARGET, 1, false, 0);
    let (depth, depth_api, _) = d.texture(20, DEPTH, 1, false, 0);
    let (other, other_api, other_shape) = d.texture(28, 0, 2, false, 0x9_0000_0000);
    let (rows, ..) = d.texture(28, 0, 2, true, FAR + 65536);
    // The values the engine keeps for clears: the third of its tracker.
    let tracker = d.m.take(0x200);
    put(tracker + 0x80, 2u16);
    put(tracker + 0x84 + 0xc0, [0.2f32, 0.4, 0.6, 1.0]);
    let of_depth = d.m.take(0x200);
    put(of_depth + 0x84, 0.5f32);
    put(of_depth + 0x88, 7u8);
    let trackers = d.m.of([tracker, of_depth]);
    put(d.r.engine.trackers, trackers);
    put(depth + 0x12, 2u16);
    let (onto, deep) = (d.onto(colour, colour_api, false, None), d.onto(depth, depth_api, true, None));
    // (A view through which both planes are only tested.)
    let kept = d.onto(depth, depth_api, true, Some([20, 3, 3, 0, 0, 0]));
    d.set(at::TARGETS, [onto, 0]);
    d.set(at::TARGET_COUNT, 2u32);
    d.set(at::DEPTH, deep);
    // SAFETY: the context's thread, as all below.
    unsafe { d.rec.clear(3, true, true) };
    assert_eq!(d.count(|c| &c.clears), 1);
    // Through that one nothing is cleared: neither the depth nor the stencil the draws below are tested against.
    put(of_depth + 0x84, 1f32);
    put(of_depth + 0x88, 1u8);
    d.set(at::DEPTH, kept);
    d.raise(engine::TARGETS);
    // SAFETY: as above.
    unsafe { d.rec.clear(0, true, true) };
    assert_eq!((d.count(|c| &c.clears), d.count(|c| &c.kept)), (2, 1));
    d.set(at::DEPTH, deep);
    d.raise(engine::TARGETS);

    // The answers of the draws in front of and behind that depth, by a query object of the engine's: its answers' buffer, its heap, its
    // count and kind (how many pixels), its places with three of them in use.
    let q = d.m.take(0x70);
    let answers = api::buffer(FAR, 65536);
    let used = d.m.take(0x38);
    put(used + 0x30, 3u32);
    put(q + 8, 16u32);
    put(q + 0x40, used);
    put(q + 0x58, 0x77usize);
    put(q + 0x60, answers);
    let made = d.m.take(0x40);
    put(made + 0x1d, 0x80u8);
    put(made + 0x38, 1usize);
    let of_draws = d.layout(1, &[], &[], &[(1, 0)]);
    let layout = d.m.take(0x90);
    put(layout + 0x30, of_draws);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [CONSTANTS, 2]);
    d.set(at::LAYOUT, layout);
    d.set(at::PIPELINE, made);
    d.set(at::TOPOLOGY, engine::RECTANGLES);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);
    d.set(at::TARGET_COUNT, 1u32);
    d.write(HIGH, &[-1f32, 1.0, -1.0, -1.0, 1.0, 1.0].map(f32::to_bits));
    let corners = d.m.take(0x40);
    put(corners + 0x38, HIGH);
    put(corners + 8, 48u32);
    put(corners + 0xc, 1u16);
    d.set(at::VERTEX, [corners, corners]);
    d.set(at::VERTEX_COUNT, 2u32);
    d.set(at::VERTEX_PLACE, [8u64, 0]);
    d.arena_words(0x40, &[0]);
    d.constants(1, ARENA + 0x40, 16);
    // SAFETY: as above.
    unsafe {
        for (i, z, rows) in [(0, 0.6f32, 8), (1, 0.4, 8), (2, 0.7, 3)] {
            d.set(Pipe::Graphics.values().1, [0u32, z.to_bits()]);
            d.set(at::SCISSOR, [0i32, 0, 8, rows]);
            d.rec.begin_query(q, i);
            d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 });
            d.rec.end_query(q, i);
            assert_eq!(get::<u32>(d.ctx + at::SEGMENT_ROOM), i + 100);
        }
        d.rec.resolve_queries(q);
    }
    assert_eq!(d.memory(FAR, 6), [24, 0, 0, 0, 64, 0], "{}", d.r.line());

    // Rows of the processor's into the target, all of it and a part.
    let first: Vec<u32> = (0..64).map(|i| 0xff00_0000 | i).collect();
    let from = d.end(1, first.as_ptr() as usize, [0, 32], [0; 6], 0);
    let to = d.end(0, colour, [0; 2], [0, 0, 0, 8, 8, 1], 0);
    d.copy(to, from);
    let patch = [0xff00_0001u32, 0xff00_0002, 0xff00_0003, 0xff00_0004];
    let (to, from) = (d.end(0, colour, [0; 2], [6, 2, 0, 8, 4, 1], 0), d.end(1, patch.as_ptr() as usize, [0, 8], [0; 6], 0));
    d.copy(to, from);
    let mut want = first.clone();
    (want[22], want[23], want[30], want[31]) = (patch[0], patch[1], patch[2], patch[3]);

    // One level of it into a texture of the files' kind (ours from then on), and a part of that beside.
    let (to, from) = (d.end(0, other, [0; 2], [0; 6], 0), d.end(0, colour, [0; 2], [0; 6], 0));
    d.copy(to, from);
    let (to, from) = (d.end(0, other, [0; 2], [1, 5, 0, 0, 0, 0], 0), d.end(0, colour, [0; 2], [4, 1, 0, 8, 3, 1], 0));
    d.copy(to, from);
    let mut there = want.clone();
    (0..2).for_each(|y| (0..4).for_each(|x| there[(5 + y) * 8 + 1 + x] = want[(1 + y) * 8 + 4 + x]));
    // Its second level from rows, then all of its levels into rows.
    let small: Vec<u32> = (0..16).map(|i| 0xff77_0000 | i).collect();
    let (to, from) = (d.end(0, other, [0; 2], [0, 0, 0, 4, 4, 1], 1), d.end(1, small.as_ptr() as usize, [0, 16], [0; 6], 0));
    d.copy(to, from);
    let (to, from) = (d.end(0, rows, [0; 2], [0; 6], u32::MAX), d.end(0, other, [0; 2], [0; 6], u32::MAX));
    d.copy(to, from);
    let said = d.memory(FAR + 65536, 2048);
    let read = |from: usize, side: usize| -> Vec<u32> { (0..side).flat_map(|y| said[from + 64 * y..from + 64 * y + side].to_vec()).collect() };
    assert_eq!(read(0, 8), there);
    assert_eq!(read(1024, 4), small);
    // From rows into the target; a program reads it there and in the other one.
    let (to, from) = (d.end(0, colour, [0; 2], [0; 6], 0), d.end(0, rows, [0; 2], [0; 6], 0));
    d.copy(to, from);
    d.r.views.own(40, colour_api, &colour_shape, None, false);
    d.r.views.own(41, other_api, &other_shape, None, false);
    let of_dispatches = d.layout(1, &[(6, 0)], &[], &[]);
    let p = d.m.take(0x130);
    put(p + 0xe8, of_dispatches);
    put(p + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
    put(p + 0x112, [ROOT_UAV, 1]);
    put(p + 0x120, 2usize);
    d.set(at::PROGRAM, p);
    d.set(Pipe::Compute.values().3, RESULTS);
    for slot in [40, 41] {
        d.bind(0, 6, d.record(slot));
        d.raise(engine::table_bits(0));
        // SAFETY: as above.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        assert_eq!(d.results(64), there, "slot {slot}");
    }
    // Between two textures alike, whole.
    let (twin, twin_api, twin_shape) = d.texture(28, TARGET, 1, false, 0);
    let (to, from) = (d.end(0, twin, [0; 2], [0; 6], u32::MAX), d.end(0, colour, [0; 2], [0; 6], u32::MAX));
    d.copy(to, from);
    d.r.views.own(42, twin_api, &twin_shape, None, false);
    d.bind(0, 6, d.record(42));
    d.raise(engine::table_bits(0));
    // SAFETY: as above.
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    assert_eq!(d.results(64), there);

    // Bytes: of the processor's, few and many; between buffers, as many as said and as many as both have; one item of the engine's.
    let many: Vec<u32> = (0..5u32 << 18).map(|i| i.wrapping_mul(0x9e37_79b9)).collect();
    let (one, two) = (d.bytes_object(FAR + (1 << 17), 1 << 20, 4), d.bytes_object(HIGH + 0x1000, 8, 4));
    let (to, from) = (d.end(0, one, [0; 2], [0; 6], 0), d.end(1, many.as_ptr() as usize, [many.len() as u64 * 4, 0], [0; 6], 0));
    d.copy(to, from);
    let (to, from) = (d.end(0, one, [4, 0], [0; 6], 0), d.end(1, patch.as_ptr() as usize, [16, 0], [0; 6], 0));
    d.copy(to, from);
    let mut there = many.clone();
    there[1..5].copy_from_slice(&patch);
    assert!(d.memory(FAR + (1 << 17) + 16, many.len()) == there, "many bytes");
    for (words, bytes, count) in [([8u64, 0u64], [16u64, u64::MAX], 6), ([0, 0], [400, 8], 2)] {
        let (to, from) = (d.end(0, two, words, [0; 6], 0), d.end(0, one, bytes, [0; 6], 0));
        d.copy(to, from);
        let (to, from) = (HIGH + 0x1010 + words[0], (bytes[0] / 4) as usize);
        assert_eq!(d.memory(to, count), there[from..from + count]);
    }
    let item = d.m.take(0x58);
    put(item + 0x24, 12u32);
    put(item + 0x30, one);
    put(item + 0x50, RESULTS + 0x100);
    // SAFETY: as above.
    unsafe { d.rec.copy_item(item) };
    assert_eq!(d.memory(RESULTS + 0x100, 3), there[..3]);
    (0..=8).for_each(|_| d.r.frame());
    assert_eq!(d.count(|c| &c.copies), 13, "{}", d.r.line());
    d.rec.segment();
    d.quiet();
}

#[test]
fn readbacks_that_share_memory_keep_the_order_of_split_lists() {
    let Some(mut d) = Desk::new("readback-order", &[], &[]) else { return };
    let place = d.m.take(4096) as u64;
    let [a, b] = [(); 2].map(|()| {
        let (texture, _, mut desc) = d.texture(28, TARGET, 1, false, place);
        desc[11] = 0x100;
        let object = api::plain(desc, place);
        put(texture + 0x20, object);
        let tex = d.r.textures.of(object, &desc).unwrap();
        assert!(tex.in_place.is_some());
        (d.end(0, texture, [0; 2], [0, 0, 0, 8, 8, 1], 0), tex.id)
    });
    let pixels = [0u32; 64];
    let from = d.end(1, pixels.as_ptr() as usize, [0, 32], [0; 6], 0);
    for (first, last) in [(a, b), (b, a)] {
        d.copy(first.0, from);
        d.rec.split();
        d.copy(last.0, from);
        d.rec.end();
        assert_eq!(d.r.textures.written().iter().map(|t| t.id).collect::<Vec<_>>(), [first.1, last.1]);
    }
    d.quiet();
}

#[test]
fn a_readback_survives_failure_to_open_its_list() {
    let Some(mut d) = Desk::new("readback-retry", &[], &[]) else { return };
    let (_, _, mut desc) = d.texture(28, TARGET, 1, false, 0);
    desc[11] = 0x100;
    let object = api::plain(desc, d.m.take(4096) as u64);
    let tex = d.r.textures.of(object, &desc).unwrap();
    assert!(tex.in_place.is_some());
    d.rec.tracker.wrote(&tex);
    d.ran.lock().unwrap().refuse_next = true;
    // SAFETY: the context's thread. No recording can take place.
    unsafe { d.rec.rows_in_place() };
    assert_eq!(d.r.textures.written().iter().map(|t| t.id).collect::<Vec<_>>(), [tex.id]);
}

#[test]
fn a_copy_into_a_texture_at_home_waits_for_its_readers() {
    let Some(mut d) = Desk::new("copy-after-read", &[], &[]) else { return };
    let (texture, object, desc) = d.texture(28, TARGET, 1, false, 0);
    d.r.textures.of(object, &desc).unwrap();
    let pixels = [0u32; 64];
    let from = d.end(1, pixels.as_ptr() as usize, [0, 32], [0; 6], 0);
    let to = d.end(0, texture, [0; 2], [0, 0, 0, 8, 8, 1], 0);
    // SAFETY: the context's thread. Consume any initial wait as for the draw that reads the texture.
    unsafe { assert!(d.rec.begin()) };
    d.rec.tracker.emit_said(&d.rec.list().expect("open copy list"));
    let before = d.rec.tracker.counts.emitted;
    d.rec.inbox.put([Said::Texture {
        sync: [0x10, 0x200], access: [0x80, 0x400], layouts: [6, 8], object, sub: [u32::MAX, 0, 0, 0, 0, 0],
    }]);
    d.copy(to, from);
    assert_eq!(d.rec.tracker.counts.emitted, before + 1, "the copy must wait even without a change of layout");
    d.rec.end();
    d.quiet();
}

#[test]
fn texture_changes_between_split_lists_reach_the_next_command() {
    let Some(mut d) = Desk::new("split", &[], &[]) else { return };
    let (_, a, _) = d.texture(28, UNORDERED, 1, false, 0);
    let (_, b, _) = d.texture(28, UNORDERED, 1, false, 0);
    // SAFETY: the context's thread. As in hooks::before, drain the barriers after the split, before the next begin.
    unsafe {
        assert!(d.rec.begin());
        d.rec.first_use(a, [0xffff; 3], true);
        d.rec.copy_bytes(RESULTS, HIGH, 4).unwrap();
        d.rec.split();
        d.rec.inbox.put([
            Said::Texture { sync: [0x80; 2], access: [0x10, 0x80], layouts: [3, 6], object: a, sub: [u32::MAX, 0, 0, 0, 0, 0] },
            Said::First { object: b, range: [0xffff; 3], written: true },
        ]);
        d.rec.barriers();
        assert!(d.rec.begin());
        d.rec.copy_bytes(RESULTS, HIGH, 4).unwrap();
    }
    // With LARP_PC_BARRIER_V2=1, a's unused Home->Written stays pending across list 1's copy,
    // so Said::Texture(Written->Home) cancels the round trip and only b transitions to Written.
    let expected = if lean() && !d.rec.tracker.defers_first_uses() { 2 } else { 1 };
    assert_eq!(d.rec.tracker.counts.textures, expected, "a goes home if emitted and carried, b to written");
    d.rec.end();
    d.quiet();
}

/// The title's copy of a depth buffer at a frame's end takes our copy of it, and the buffer itself where the list is not at an end after all.
#[test]
fn a_copy_takes_the_stand_in_until_it_is_told_otherwise() {
    let Some(d) = Desk::new("stand-in", &[], &[]) else { return };
    let gpu = &d.gpu;
    let shape = Shape { dimension: 3, width: 64, height: 64, depth: 1, mips: 1, format: 41, samples: 1, flags: 0 };
    let tex = Arc::new(d.r.textures.make(shape).unwrap());
    let known = overlap::Known::for_test(&gpu.device, &tex, Default::default());
    let twin = known.twin(tex.id, overlap::RAYS).unwrap().clone();
    let to = d.r.textures.make(shape).unwrap();
    let rows = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64 * 256, D3D12_RESOURCE_FLAG_NONE);
    for (resource, value) in [(&tex.resource, 1.0f32), (&twin.twin, 2.0)] {
        gpu.write_buffer(&rows, 0, &value.to_le_bytes().repeat(64 * 64));
        gpu.copy_rows(resource, &rows, DXGI_FORMAT_R32_FLOAT, [64, 64], 256, true);
    }
    let taken = |says_otherwise: bool| {
        let room = d.r.uploads.take(8, 8).unwrap();
        let stands = transfer::StandIn::new(twin.clone(), room).unwrap();
        // SAFETY: textures of one kind at home, in an open list.
        let record = |l: &ID3D12GraphicsCommandList7| unsafe {
            transfer::StandIn::copies(Some(&stands), l, |other| l.CopyResource(&to.resource, other.unwrap_or(&tex.resource)));
        };
        let instead = stands.instead(&tex);
        gpu.run(|l| {
            record(l);
            // (Said after the copy was recorded, and before the list is sent.)
            if says_otherwise {
                instead.shows_itself(&gpu.device);
            }
        });
        gpu.copy_rows(&to.resource, &rows, DXGI_FORMAT_R32_FLOAT, [64, 64], 256, false);
        let bytes = gpu.read_buffer(&rows, 0, 64 * 256);
        let first = f32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert!(bytes.chunks(4).all(|b| f32::from_le_bytes(b.try_into().unwrap()) == first), "all of it is from one");
        first
    };
    assert_eq!([taken(false), taken(true), taken(false)], [2.0, 1.0, 2.0]);
    d.quiet();
}

/// Frames of a loading screen go by while another thread fills a list: what that may read stays until the card is through with it.
#[test]
fn what_is_given_back_waits_for_lists_that_are_older() {
    let Some(d) = Desk::new("older", &[], &[]) else { return };
    const FAR: u64 = 0x7_0000_0000;
    const BYTES: u64 = 1 << 16;
    let r = &d.r;
    r.space.hold(FAR, BYTES).expect("memory");
    let open = r.lists.open(false).expect("a list");
    r.space.let_go(FAR, BYTES);
    let before = r.ends.all();
    (0..40).for_each(|_| r.frame());
    assert!(r.space.backed(FAR, BYTES), "memory went while there was a list that may read it");
    assert_eq!(r.ends.all(), before + 40);
    r.lists.waste(open);
    (0..8).for_each(|_| r.frame());
    assert!(!r.space.backed(FAR, BYTES), "it never goes");
    d.quiet();
}

/// The engine copies into a texture that came with a file: what it does not copy into stays. One it only copies out of stays the file's.
#[test]
fn a_texture_of_the_files_keeps_what_is_not_copied_over() {
    use super::super::handles::Loaded;
    let Some(mut d) = Desk::new("taken", &[], &[]) else { return };
    let files = d.r.views.files.clone();
    let port = files.clone();
    const FAR: u64 = 0x7_0000_0000;
    d.r.space.hold(FAR, 1 << 20).expect("memory");
    // (Row by row, as the title's own memory has it: 64 texels of four bytes and what fills a row of 256.)
    let shape = [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, 28, 1, 0, 1, 0, 0u32];
    let texels: Vec<u32> = (0..64 * 8).map(|i| if i % 64 < 8 { 0xff00_0000 | i } else { 0 }).collect();
    let handle = port.hand_out_loaded(&Loaded { desc: shape, memory: texels.as_ptr() as usize, size: 4 * texels.len() as u64, row_prefix_len: 64 });
    files.settle();
    // (The engine's object at that name does not say how it lies in memory.)
    let (object, api, _) = d.texture(28, 0, 1, false, handle);
    let mut desc = [0u32; 16];
    (desc[0], desc[1], desc[2], desc[5], desc[10], desc[11]) = (28, 4, 0x1688, 1, handle as u32, (handle >> 32) as u32);
    d.r.views.describe(60, &Says::Placed { unordered: false, resource: shape, desc });
    let before = d.r.views.shown(60).expect("the file's");

    let (rows, ..) = d.texture(28, 0, 1, true, FAR);
    let into_rows = |d: &mut Desk| {
        let (to, from) = (d.end(0, rows, [0; 2], [0; 6], 0), d.end(0, object, [0; 2], [0; 6], 0));
        d.copy(to, from);
        let said = d.memory(FAR, 512);
        (0..8).flat_map(|y| said[64 * y..64 * y + 8].to_vec()).collect::<Vec<u32>>()
    };
    let mut want: Vec<u32> = (0..8).flat_map(|y| texels[64 * y..64 * y + 8].to_vec()).collect();
    assert_eq!(into_rows(&mut d), want);
    assert!(d.r.textures.get(api).is_none() && d.r.views.shown(60) == Some(before));

    let patch = [1u32, 2, 3, 4];
    let (to, from) = (d.end(0, object, [0; 2], [2, 3, 0, 4, 5, 1], 0), d.end(1, patch.as_ptr() as usize, [0, 8], [0; 6], 0));
    d.copy(to, from);
    (want[26], want[27], want[34], want[35]) = (1, 2, 3, 4);
    assert_eq!(into_rows(&mut d), want);
    // (Views of the handle find it by that from now on.)
    assert_eq!((d.r.textures.get(api).is_some(), d.r.textures.copied_at(handle)), (true, Some(api)));
    d.rec.segment();
    d.quiet();
}

/// What the card writes into a texture that the title lays out in plain rows is in the title's memory when the list has run, where its processor
/// reads it; so is a level of any texture for an item of the engine's.
#[test]
fn the_titles_processor_finds_what_the_card_wrote() {
    use windows::Win32::System::Memory::*;
    let Some(mut d) = Desk::new("in place", &[], &[]) else { return };
    // SAFETY: memory of our own, given back below.
    let own = unsafe { VirtualAlloc(None, 4 << 20, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
    assert_ne!(own, 0);
    // Eight rows of eight texels, so many bytes apart.
    let rows = |at: u64, pitch: u64| -> Vec<u32> {
        // SAFETY: inside that memory.
        (0..64).map(|i| unsafe { ((at + i / 8 * pitch + i % 8 * 4) as *const u32).read_volatile() }).collect()
    };
    let place = own + (1 << 20);
    let (plain, _, mut shape) = d.texture(28, TARGET, 1, false, place);
    shape[11] = 0x100;
    let api = api::plain(shape, place);
    put(plain + 0x20, api);
    let (other, ..) = d.texture(28, TARGET, 2, false, 0x9_0000_0000);
    let copied = |d: &Desk| d.r.textures.counts.rows.load(Relaxed);
    // The frame's end, on the context's thread.
    let frame = |d: &mut Desk| {
        // SAFETY: as above.
        unsafe { d.rec.rows_in_place() };
        d.rec.end();
    };
    // A buffer of the card's lay there and is gone, but its memory is not yet.
    assert_eq!(d.r.space.hold(place, 64), Ok(false), "nothing was shown there before");
    d.r.space.let_go(place, 64);
    // Cleared.
    let tracker = d.m.take(0x200);
    put(tracker + 0x84, [0f32, 1.0, 0.0, 1.0]);
    let trackers = d.m.of([tracker]);
    put(d.r.engine.trackers, trackers);
    let onto = d.onto(plain, api, false, None);
    d.set(at::TARGETS, [onto, 0]);
    d.set(at::TARGET_COUNT, 1u32);
    // SAFETY: the context's thread, as all below.
    unsafe { d.rec.clear(1, false, false) };
    d.rec.end();
    assert_eq!(copied(&d), 0, "it goes there at the frame's end");
    let ran = d.ran.lock().unwrap().tokens.len();
    frame(&mut d);
    assert_eq!(copied(&d), 0, "the card has memory of its own there");
    assert_eq!(d.ran.lock().unwrap().tokens.len(), ran, "a deferred readback alone must not submit an empty list");
    // (Nobody writes the texture again: it goes there as soon as it can.)
    for _ in 0..8 {
        d.r.space.frame();
        frame(&mut d);
    }
    assert_eq!((rows(place, 256), copied(&d)), (vec![0xff00_ff00; 64], 1), "{}", d.r.line());
    // Copied into.
    let first: Vec<u32> = (0..64).map(|i| 0xff00_0000 | i).collect();
    let (to, from) = (d.end(0, plain, [0; 2], [0, 0, 0, 8, 8, 1], 0), d.end(1, first.as_ptr() as usize, [0, 32], [0; 6], 0));
    // (Twice in two lists: once is enough for both.)
    d.copy(to, from);
    d.rec.end();
    d.copy(to, from);
    frame(&mut d);
    assert_eq!((rows(place, 256), copied(&d)), (first.clone(), 2));
    // Only read: nothing is carried.
    let (to, from) = (d.end(0, other, [0; 2], [0; 6], 0), d.end(0, plain, [0; 2], [0; 6], 0));
    d.copy(to, from);
    frame(&mut d);
    assert_eq!(copied(&d), 2);
    // An item over a texture in tiles: its second level, four by four, in rows of 512 bytes. (What it had before stays the title's.)
    let small: Vec<u32> = (0..16).map(|i| 0xff77_0000 | i).collect();
    let (to, from) = (d.end(0, other, [0; 2], [0, 0, 0, 4, 4, 1], 1), d.end(1, small.as_ptr() as usize, [0, 16], [0; 6], 0));
    d.copy(to, from);
    let (item, block) = (d.m.take(0x60), own + (2 << 20) + 16);
    put(item + 0x18, block.next_multiple_of(512));
    put(item + 0x24, 2048u32);
    put(item + 0x30, other);
    put(item + 0x40, [1u32, 0]);
    put(item + 0x50, block);
    put(item + 0x58, 512u32);
    // SAFETY: as above.
    unsafe { d.rec.copy_item(item) };
    d.rec.end();
    let read = rows(block.next_multiple_of(512), 512);
    assert_eq!((0..4).flat_map(|y| read[8 * y..8 * y + 4].to_vec()).collect::<Vec<_>>(), small);
    assert_eq!(copied(&d), 3);
    // One nothing was drawn into so far leaves what is there.
    let (never, ..) = d.texture(28, TARGET, 1, false, 0x9_1000_0000);
    put(item + 0x30, never);
    put(item + 0x40, [0u32, 0]);
    // SAFETY: as above.
    unsafe { d.rec.copy_item(item) };
    d.rec.end();
    assert_eq!((rows(block.next_multiple_of(512), 512), copied(&d)), (read, 3));
    // A buffer of the card's in the same 64 KiB as those rows lies in the title's memory, for as long as the engine has the texture.
    let beside = place + (12 << 10);
    assert_eq!(d.r.space.hold(beside, 64), Ok(false));
    d.r.space.let_go(beside, 64);
    d.r.textures.let_go(api, place);
    assert_eq!(d.r.space.hold(beside, 64), Ok(true));
    d.rec.segment();
    d.quiet();
    drop(d);
    // SAFETY: our own allocation, which nothing uses any more.
    unsafe { VirtualFree(own as *mut _, 0, MEM_RELEASE) }.expect("freed");
}

/// What the card writes into plain rows goes to the title's memory only if somebody can have its address: a texture nobody asked for is left out
/// after its first copies, and the frame's end has nothing to do for it. Who asks then finds it behind the next frame's end, on whatever queue it was written.
#[test]
fn rows_whose_address_nobody_has_stay_with_the_card() {
    use super::super::resources::{Hears, Of, Way, make, nobody_has};
    use windows::Win32::System::Memory::*;
    /// (As many as `textures.rs` makes for one that nobody asks for.)
    const UNASKED: u32 = 64;
    let Some(mut d) = Desk::new("unasked", &[], &[]) else { return };
    // SAFETY: memory of our own, given back below.
    let own = unsafe { VirtualAlloc(None, 4 << 20, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
    assert_ne!(own, 0);
    let hears: Arc<dyn Hears> = d.r.views.clone();
    // A texture at `place` in memory that the engine took itself; its first texel as the processor finds it.
    let new = |d: &mut Desk, place: u64| {
        let (texture, _, mut desc) = d.texture(28, UNORDERED, 1, false, place);
        desc[11] = 0x100;
        let object = make(Of { desc, heap: [1, 0, 0, 1, 1], flags: 0, address: place, _memory: None }, Some(&hears));
        nobody_has(object);
        put(texture + 0x20, object);
        (texture, object)
    };
    // SAFETY: inside that memory.
    let found = |place: u64| unsafe { (place as *const u32).read_volatile() };
    let ask = |object: usize| -> u64 {
        // SAFETY: an object of ours; its method for the address.
        unsafe {
            let address: extern "system" fn(usize) -> u64 = std::mem::transmute(get::<usize>(get::<usize>(object) + 0x58));
            address(object)
        }
    };
    let release = |object: usize| {
        // SAFETY: as above; nobody else has it.
        unsafe {
            let release: extern "system" fn(usize) -> u32 = std::mem::transmute(get::<usize>(get::<usize>(object) + 0x10));
            assert_eq!(release(object), 0);
        }
    };
    // One list that writes `n` everywhere, on the graphics queue or as one for the compute queue is closed.
    let write = |d: &mut Desk, texture: usize, n: u32, compute: bool| {
        let texels = [n; 64];
        let (to, from) = (d.end(0, texture, [0; 2], [0, 0, 0, 8, 8, 1], 0), d.end(1, texels.as_ptr() as usize, [0, 32], [0; 6], 0));
        d.copy(to, from);
        d.rec.compute_queue = compute;
        d.rec.end();
        d.rec.compute_queue = false;
    };
    // The frame's end; whether a list was needed for it.
    let frame = |d: &mut Desk| {
        let before = d.ran.lock().unwrap().tokens.len();
        // SAFETY: the context's thread.
        unsafe { d.rec.rows_in_place() };
        d.rec.end();
        d.r.space.frame();
        d.ran.lock().unwrap().tokens.len() != before
    };
    let counts = |d: &Desk| [&d.r.textures.counts.rows, &d.r.textures.counts.rows_left, &d.r.textures.counts.left_bytes].map(|n| n.load(Relaxed) as u32);

    for (i, compute) in [false, true].into_iter().enumerate() {
        let place = own + ((1 + i as u64) << 16);
        let (texture, object) = new(&mut d, place);
        let [rows, left, bytes] = counts(&d);
        let went = d.r.shelf.went.load(Relaxed);
        // (What lies between two rows is not the texture's.)
        let between = [place + 64, place + 3 * 256 - 4];
        between.iter().for_each(|&at| put(at as usize, 0x5a5a_5a5au32));
        // (Whoever looks soon finds it, though he did not ask.)
        for n in 1..=UNASKED {
            write(&mut d, texture, n, compute);
            assert_eq!((frame(&mut d), found(place)), (!compute, n));
        }
        assert_eq!(counts(&d), [rows + UNASKED, left, bytes]);
        assert_eq!(between.map(found), [0x5a5a_5a5a; 2]);
        let behind_a_word = if compute { u64::from(UNASKED) } else { 0 };
        assert_eq!((d.r.shelf.went.load(Relaxed) - went, d.r.shelf.used()), (behind_a_word, 0));
        for n in 1..=3 {
            write(&mut d, texture, 100 + n, compute);
            assert!(!frame(&mut d), "nothing to copy, and a list for it");
            assert_eq!((found(place), counts(&d)), (UNASKED, [rows + UNASKED, left + n, bytes + n * (7 * 256 + 256)]));
        }
        // Now somebody asks. Nobody writes it again.
        assert_eq!(ask(object), place);
        assert_eq!(found(place), UNASKED);
        if compute {
            // (What the other queue wrote is looked for one frame later.)
            assert!(!frame(&mut d));
        }
        assert!(frame(&mut d));
        assert_eq!((found(place), counts(&d)[0]), (103, rows + UNASKED + 1));
        assert_eq!((ask(object), frame(&mut d), frame(&mut d)), (place, false, false), "once is enough");
        // From now on as any other.
        write(&mut d, texture, 200, compute);
        assert_eq!((frame(&mut d), found(place)), (!compute, 200));
        assert_eq!(counts(&d)[..2], [rows + UNASKED + 2, left + 3]);
        release(object);
    }

    // Asked for while a list of the compute queue is about to write it again: that one brings it, and nothing older comes behind.
    let place = own + (3 << 16);
    let (texture, object) = new(&mut d, place);
    for n in 0..=UNASKED {
        write(&mut d, texture, n, true);
        d.r.space.frame();
    }
    assert_eq!(found(place), UNASKED - 1);
    ask(object);
    write(&mut d, texture, 300, true);
    let rows = counts(&d)[0];
    assert_eq!((found(place), frame(&mut d), frame(&mut d), frame(&mut d), counts(&d)[0]), (300, false, false, false, rows));
    release(object);

    // Written twice in a frame, on the compute queues: what the first list wrote may still be on its way behind that one's word. The second takes
    // its own there itself, and later it goes there once more, should the other have come last after all.
    let place = own + (5 << 16);
    let (texture, object) = new(&mut d, place);
    let went = |d: &Desk| [&d.r.shelf.went, &d.r.shelf.twice].map(|n| n.load(Relaxed));
    let [behind, twice] = went(&d);
    write(&mut d, texture, 1, true);
    assert_eq!((found(place), went(&d)), (1, [behind + 1, twice]));
    write(&mut d, texture, 2, true);
    assert_eq!((found(place), went(&d)), (2, [behind + 1, twice + 1]));
    put(place as usize, 1u32);
    assert_eq!(([(); 3].map(|()| frame(&mut d)), found(place)), ([false, true, false], 2));
    // (From then on it always goes with its list, and nothing has to be put right.)
    for n in 3..6 {
        write(&mut d, texture, n, true);
        write(&mut d, texture, 10 * n, true);
        assert_eq!((found(place), went(&d), frame(&mut d)), (10 * n, [behind + 1, twice + 1], false));
    }
    release(object);

    // Written on both queues in the frame in which somebody asks. The copy at that frame's end is on the graphics queue, and need not find what the
    // compute queue wrote: that is looked for one frame later all the same.
    for (i, order) in [[false, true], [true, false]].into_iter().enumerate() {
        let place = own + ((7 + i as u64) << 16);
        let (texture, object) = new(&mut d, place);
        for n in 0..=UNASKED {
            write(&mut d, texture, n, false);
            frame(&mut d);
        }
        assert_eq!(found(place), UNASKED - 1);
        write(&mut d, texture, 400, order[0]);
        write(&mut d, texture, 401, order[1]);
        ask(object);
        assert!(frame(&mut d));
        // (As if the compute queue's list had come behind that copy.)
        put(place as usize, 400u32);
        assert_eq!(([(); 2].map(|()| frame(&mut d)), found(place)), ([true, false], 401), "graphics and compute, compute {order:?}");
        release(object);
    }

    // Asked for before anything was drawn into it: the texture made later knows.
    let place = own + (4 << 16);
    let (texture, object) = new(&mut d, place);
    ask(object);
    for n in 0..=UNASKED {
        write(&mut d, texture, n, false);
        frame(&mut d);
    }
    assert_eq!((found(place), Name::of(object).asked().unwrap().0), (UNASKED, Way::Address));
    release(object);

    // Given up between the question and the copy: its memory may be somebody else's.
    for compute in [false, true] {
        let place = own + (if compute { 6 } else { 5 } << 16);
        let (texture, object) = new(&mut d, place);
        for n in 0..=UNASKED {
            write(&mut d, texture, n, compute);
            frame(&mut d);
        }
        ask(object);
        release(object);
        assert_eq!((frame(&mut d), frame(&mut d), frame(&mut d), found(place)), (false, false, false, UNASKED - 1));
    }
    println!("{}", d.r.textures.line());
    d.rec.segment();
    d.quiet();
    drop((d, hears));
    // SAFETY: our own allocation, which nothing uses any more.
    unsafe { VirtualFree(own as *mut _, 0, MEM_RELEASE) }.expect("freed");
}

#[path = "device_tests.rs"]
mod device;

#[path = "gbuffer_fast_tests.rs"]
mod gbuffer_fast;

#[path = "hooks_tests.rs"]
mod hooks;

#[path = "sheet_tests.rs"]
mod sheet;

#[path = "structures_tests.rs"]
mod structures;

#[path = "estimate_tests.rs"]
mod estimate;

#[path = "smooth_hook_tests.rs"]
mod smooth;

#[path = "prove_tests.rs"]
mod prove;

#[path = "keep_draws_tests.rs"]
mod keep_draws;

/// The cases of Tequila's own test (`crates/larp-gpu/src/draw.rs`).
#[test]
fn constants_are_copied_longer_where_a_program_reads_past_them() {
    assert_eq!([padded(256, 260), padded(16, 16), padded(16, 256), padded(32, 0x1_0000)], [512, 0, 256, 0x1_0000]);
    assert_eq!([padded(260, 260), padded(32, 0x1_0010), padded(0, 100), padded(300, 0)], [0; 4]);
}

/// Only the sums of the exposure wait for the dispatch that empties their histogram, neither that one nor the ones around them.
#[test]
fn the_sums_of_the_exposure_wait_for_their_empty_histogram() {
    assert!(sums_exposure(Some(0x214c_ae4f_6e1e_f745)));
    for other in [None, Some(0), Some(0xd511_f57a_b09c_0a90), Some(0x5e43_6c09_d90e_d218)] {
        assert!(!sums_exposure(other));
    }
    let said = Wait::of(Wait::SUMS.sync, Wait::SUMS.access);
    assert_eq!(said, Some(Wait::SUMS), "Direct3D takes it as it is");
}

#[test]
fn distant_windows_wait_for_both_arguments_and_visible_data() {
    let pixel = Some(0xa09d_cf11_2c93_45a7);
    assert!(window_fence(pixel, || true));
    assert!(!window_fence(pixel, || false));
    for other in [None, Some(0), Some(EXPOSURE_SUMS)] {
        assert!(!window_fence(other, || unreachable!()));
    }
    assert_eq!(Wait::WINDOWS.sync, [
        D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32,
        (D3D12_BARRIER_SYNC_EXECUTE_INDIRECT | D3D12_BARRIER_SYNC_ALL_SHADING).0 as u32,
    ]);
    assert_eq!(Wait::WINDOWS.access, [
        D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32,
        (D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT | D3D12_BARRIER_ACCESS_SHADER_RESOURCE).0 as u32,
    ]);
}

#[test]
fn whatever_makes_blocks_waits_unasked() {
    let of = |compute, pixel| [compute, None, pixel];
    assert!(waits_for_blocks(of(None, Some(0x7684_dd77_8f02_c82f)), false) && !waits_for_blocks(of(None, Some(0x52)), false));
    assert!(waits_for_blocks(of(Some(0x542c_f11d_9113_c8ad), None), true) && !waits_for_blocks(of(Some(0x54), None), true));
    assert!([0x6c41_60ea_b4a5_73bb, 0xdc33_a831_d92a_ddd1].into_iter().all(|skin| waits_for_blocks(of(Some(skin), None), true)));
    // A context keeps the names of the last program of the other kind.
    assert!(!waits_for_blocks(of(Some(0x542c_f11d_9113_c8ad), Some(0x52)), false) && !waits_for_blocks(of(None, None), true));
}

#[test]
fn a_copy_waits_for_the_shaders_that_wrote_its_source() {
    let Some(mut d) = Desk::new("copy_waits", &[], &[]) else { return };
    let (to, to_api, to_desc) = d.texture(28, 0, 1, false, 0x9_0000_0000);
    let (written, written_api, written_desc) = d.texture(28, UNORDERED, 1, false, 0);
    let (plain, plain_api, plain_desc) = d.texture(28, 0, 1, false, 0x9_0010_0000);
    d.r.textures.of(to_api, &to_desc).unwrap();
    d.r.textures.of(written_api, &written_desc).unwrap();
    d.r.textures.of(plain_api, &plain_desc).unwrap();
    for (from, waits) in [(written, 1), (plain, 0), (written, 1)] {
        let (to, from) = (d.end(0, to, [0; 2], [0; 6], 0), d.end(0, from, [0; 2], [0; 6], 0));
        // Once so all three are known, then flush any pending state returns before measuring.
        d.copy(to, from);
        let list = d.rec.list().expect("open copy list");
        d.rec.tracker.emit(&list);
        let before = d.rec.tracker.counts.emitted;
        d.copy(to, from);
        assert_eq!(d.rec.tracker.counts.emitted - before, waits);
    }
    d.rec.end();
    d.quiet();
}

#[test]
fn only_lamp_traces_need_the_culled_tiles_before_the_cut() {
    for hash in [0x96cc_b14e_f981_fd85, 0x0e64_f14f_ae06_0d04, 0x002e_93a6_cc2a_a355, 0xdbdb_f362_9872_7135, 0x07c9_3bfb_77fe_cebb] {
        assert!(raw_shadows::lamp_trace(hash));
    }
    for other in [0xffd9_788b_a9fe_c033, 0xb1eb_5db3_61c1_0621, 0xc078_2359_1d4c_66c0, WINDOWS, EXPOSURE_SUMS] {
        assert!(!raw_shadows::lamp_trace(other));
    }
    // The title's ordinary UAV -> indirect edge already covers the compute read when present.
    let title = Wait::of(
        [D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32, D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 as u32],
        [D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32, D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 as u32],
    );
    assert_eq!(title, Some(LAMP_TILES));
    let mut waits = waits::Waits::default();
    waits.add(title.unwrap());
    waits.add(LAMP_TILES);
    assert_eq!(waits.api().count(), 1);
}

#[test]
fn split_lamp_dispatch_tracks_the_original_counts_across_queues() {
    let Some(mut d) = Desk::new("lamp-counts", &[], &[]) else { return };
    let address = HIGH + 0x40;
    d.write(address, &[65536, 1, 1]);
    let va = d.r.space.va(address);
    // SAFETY: the test owns this context and the three live argument words.
    unsafe {
        assert!(d.rec.begin());
        d.rec.open.as_mut().unwrap().touch = Some(Box::default());
        assert!(d.rec.cut(None, &[(address, false)], false).is_some());
    }
    let touch = d.rec.open.as_ref().unwrap().touch.as_deref().unwrap();
    assert_eq!(touch.bytes_read, [[va, va + 12, 0]]);
    for (offset, conflict) in [(0, true), (8, true), (12, false)] {
        let mut writer = Touch::default();
        writer.bytes(va + offset, 4, true);
        let mut end = overlap::End::default();
        end.add(Some(&writer));
        assert_eq!(!end.meets(Some(touch)).is_empty(), conflict);
    }
    d.rec.end();
}

#[test]
fn raw_exposure_uses_the_bound_view_after_release_and_never_reuses_it_for_null() {
    let Some(mut d) = Desk::new("raw-exposure", &[], &[]) else { return };
    let layout = d.layout(130, &[(2, 86)], &[], &[]);
    let program = d.m.take(0x130);
    put(program + 0x108, [0u8, 0xff, 0xff, 0xff]);
    put(program + 0xe8, layout);
    d.set(at::PROGRAM, program);
    let pipe = Pipe::Compute;
    let shape = [3, 0, 0, 0, 1, 0, 1, 1 | 1 << 16, 41, 1, 0, 0, TARGET, 0];
    let object = api::plain(shape, HIGH);
    let slot = 42;
    let resource = Name::of(object);
    put(d.record(slot), records::of_object(false, resource, None, slot).unwrap());
    d.bind(0, 2, d.record(slot));
    // SAFETY: all root tables, resources and view records belong to this test.
    unsafe {
        d.r.views.record(slot, d.record(slot) as u64);
        let roots = pipe.roots(d.ctx).unwrap();
        d.rec.table(pipe, 1, 0, &roots);
        assert!(d.rec.exposure_for_test(pipe).unwrap().is_none(), "before the first write");
        let tex = d.r.textures.of(object, &shape).unwrap();
        d.r.views.born(object);
        assert_eq!(d.rec.exposure_for_test(pipe).unwrap().as_ref(), Some(&tex.resource));
        d.r.textures.let_go(object, HIGH);
        assert!(d.r.textures.get(object).is_none());
        assert_eq!(d.rec.exposure_for_test(pipe).unwrap().as_ref(), Some(&tex.resource));
        d.set(at::SHADER + 16, 0usize);
        d.rec.tables[1][0].dirty = true;
        d.rec.table(pipe, 1, 0, &roots);
        assert!(d.rec.exposure_for_test(pipe).unwrap().is_none());
        // The same view in a ready table borrows its original descriptor slot.
        let ready = 100;
        let copied = d.record(ready + 86);
        put(copied, records::of_object(false, resource, None, slot).unwrap());
        d.r.views.entry(ready + 86, copied as u64);
        assert_eq!(d.r.views.of(ready + 86), slot);
        d.set(pipe.values().0, d.record(ready) as u64 + 0x7000_0000_0000);
        d.rec.table(pipe, 1, 0, &roots);
        assert_eq!(d.rec.exposure_for_test(pipe).unwrap().as_ref(), Some(&tex.resource));
        put(layout + 8, 86u16);
        assert!(d.rec.exposure_for_test(pipe).is_err());
        assert_eq!(super::super::objects::tests::call!(object, 0x10), 0);
    }
}

/// The lamps' shadows: each atlas keeps its history whichever way round the engine binds it, and none is read that was never written, is written in
/// the same dispatch, or while the rays go raw.
#[test]
fn the_history_of_the_lamps_shadows_follows_their_atlases() {
    use super::lamp_history::Word::{self, *};
    let Some(mut d) = Desk::new("lamp-history", &[], &[]) else { return };
    let layout = d.layout(21, &[], &[], &[]);
    let program = d.m.take(0x130);
    put(program + 0x108, [0xffu8, 0xff, 0xff, TABLE_B]);
    put(program + 0xe8 + 24, layout);
    d.set(at::PROGRAM, program);
    d.set(Pipe::Compute.values().0 + 24, d.record(30) as u64 + 0x7000_0000_0000);
    let [a, b, c, cells] = [62, 62, 62, 42].map(|format| {
        let (_, object, shape) = d.texture(format, UNORDERED, 1, false, 0);
        (object, shape, d.r.textures.of(object, &shape).unwrap())
    });
    let show = |d: &Desk, entry: u32, written: bool, (object, shape, _): &(usize, [u32; 14], Arc<Tex>)| {
        put(d.record(30 + entry), records::of_object(written, Name::of(*object), None, records::NOWHERE).unwrap());
        d.r.views.own(30 + entry, *object, shape, None, written);
    };
    for (entry, written, atlas) in [(7, false, &a), (18, true, &b), (19, true, &c), (20, true, &cells), (4, false, &c), (9, true, &b)] {
        show(&d, entry, written, atlas);
    }
    let before = d.r.textures.bytes_there();
    // SAFETY: the context and the records are this test's.
    unsafe {
        assert!(d.rec.begin());
        let roots = Pipe::Compute.roots(d.ctx).unwrap();
        d.rec.table(Pipe::Compute, 1, 3, &roots);
        let next = |d: &mut Desk, raw: bool, words: &[Word]| -> Vec<u32> {
            d.rec.lamps = Default::default();
            d.rec.lamps.raw = raw;
            words.iter().map(|&w| d.rec.lamp_word(None, Pipe::Compute, w)).collect()
        };
        assert_eq!(next(&mut d, true, &[Raw, Source, Target, Twin, TableTarget]), [0x5252_3173, 0, 0, 0, 0]);
        assert!(b.2.lamp_history().is_none());
        // Nobody wrote the first yet.
        let first = next(&mut d, false, &[Raw, Source, Target, Twin, TableSource, TableTarget, Target]);
        assert_eq!((first[0], first[1], first[4]), (0, 0, 0));
        assert!(first[2] != 0 && first[3] != 0 && first[5] != 0 && first[2] != first[3] && first[2] == first[6]);
        assert!(a.2.lamp_history().is_none());
        let history = |t: &Tex| t.lamp_history().unwrap().as_raw();
        assert_ne!(history(&b.2), history(&c.2));
        assert!(next(&mut d, false, &[BlurSource, BlurTarget]).iter().all(|&at| at != 0));
        show(&d, 4, false, &b);
        let same = next(&mut d, false, &[BlurSource, BlurTarget]);
        assert!(same[0] == 0 && same[1] != 0);
        // The next frame has them the other way round.
        let was = history(&b.2);
        show(&d, 7, false, &b);
        show(&d, 18, true, &a);
        assert!(next(&mut d, false, &[Source, Target, Twin]).iter().all(|&at| at != 0));
        assert_eq!(history(&b.2), was);
        d.rec.worked = true;
        d.rec.end();
    }
    let histories: u64 = [&a, &b, &c, &cells].iter().map(|t| t.2.bytes() - d.r.textures.make(t.2.title).unwrap().bytes()).sum();
    assert!(histories > 0);
    assert_eq!(d.r.textures.bytes_there(), before + histories);
    // Once the engine gave an atlas up, nothing is added to it.
    let (object, _, atlas) = d.r.textures.get(cells.0).map(|_| cells).unwrap();
    d.r.textures.let_go(object, 0);
    let bytes = atlas.bytes();
    assert!(d.r.textures.lamp_history(&atlas).is_some());
    assert_eq!(atlas.bytes(), bytes);
    d.quiet();
}
