//! The ray-traced scene's instances, gathered with a second processor's help (`LARP_RT_GATHER`, on unless `0`).
//!
//! In every frame with ray tracing one job (kind 78, `+0x93cd30`, then `+0x16ef290`) goes through all entities of the scene for the rays
//! (`+0x3261fd0`) and adds an instance for each that a ray can hit: 6 to 8 ms of one processor in a city, much of it (by EngineHook) waiting for
//! memory, one pointer after the other. The same walk here is in two steps. The *look* ([`walk`]) only reads: for a block of 64 records it works out all that
//! does not depend on the records before them, with their cache lines asked for a group ahead ([`ahead`], [`composites`]) and the strands'
//! arithmetic sixteen at a time ([`lanes`]). The *commit* ([`commit`]) takes the blocks in the list's order on the job's own thread and does what
//! changes state, through the engine's own functions and with their arguments. So the instances, their order and their bits are the engine's. Looks
//! may be made ahead by one thread of ours ([`handover`], [`helpers`]) where the game's threads have twelve processors or more; the job never waits
//! for a block it can look at itself.
//!
//! What another thread changes meanwhile is read again at the record's own turn, as the engine reads it there (`entry::Held`, `tail::rows_now`), and
//! what the engine answers by the thread's kind is only asked on the job's thread (`title::Elsewhere`).
//!
//! One thing is not the engine's: of several gates or doors in one entity each is posed or not for itself (`parts::poses`; `LARP_RT_POSES=0`: not).
//!
//! It goes in at the walk's entry, so `pt_plants`, which has the one call of it, calls this. All code of the engine that is written again here is
//! compared first ([`REPLACED`]): where another change is in it, the engine's walk stays, as that change would be lost. One such change is known and
//! followed: the least factor of a tree's distance ([`LEAST_LOAD`]).
//!
//! Alone, on one thread, this walk is not faster than the engine's: it goes over each record twice. (Beside the engine's own code, over a made-up scene
//! of 10,000 entities that is in no cache, `program::how_long_the_walk_takes`: a tenth to a fifth slower alone, and with the second thread about seven
//! tenths of the engine's time on the job's thread.) So where there are fewer processors the engine's walk stays.
//!
//! `LARP_RT_GATHER=0`: the engine's own walk. `alone`: this one without the second thread, to measure.
//!
//! `LARP_RT_GATHER_SIMD=0`: the engine's own walk as well. `scalar`, `avx2`: this walk, with the strands' arithmetic one at a time or at most eight
//! at a time. Without it, or with any other value, the widest form the processor has: AVX-512, which nothing needs, then AVX2. The rest of the walk
//! is compiled for AVX2, and a processor without it keeps the engine's walk. All forms make the same bits.
//!
//! From EngineHook (`crates/enginehook-rt-gather` and `crates/enginehook-adapter/src/rt_gather`, dfd0ad8, GPL-3.0-or-later), which found the walk's
//! rules and wrote it. Tequila's: where it goes in and what it compares there, the choice of instructions at run time, that it goes on without a
//! helper that cannot be had, the comparison with the engine's code ([`program`]), and two differences that showed: "near" is asked for an entity of
//! kind 9 that stands nowhere too, and the geometry of a merged body for one without a picture by that body as well.
#![allow(clippy::too_many_arguments, reason = "the engine's functions have them")]
#![allow(clippy::neg_cmp_op_on_partial_ord, reason = "the engine's branches, for numbers that are none too")]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use super::image;

mod after;
mod ahead;
mod commit;
mod composites;
mod entry;
mod fade;
mod hand;
mod handover;
mod head;
mod heights;
mod helpers;
mod kind9;
mod lanes;
mod mem;
mod merged;
mod ours;
mod parts;
mod pieces;
mod place;
mod prep;
#[cfg(test)]
mod program;
mod simple;
mod sse;
mod strands;
mod tail;
mod title;
mod vec;
mod walk;
mod world;

use fade::{Fades, fade};
use head::Tangent;
use mem::{Memory, Process};
use title::Title;
use world::World;

const SWITCH: &str = "LARP_RT_GATHER";
/// `0`: whether strands are posed is asked of their entity's one bit, as the engine does (`parts::poses`).
const POSES: &str = "LARP_RT_POSES";
/// Set as the walk goes in; off where it is compared with the engine's.
static OWN_POSES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const HIGH_DETAIL_LOD0: &str = "LARP_RT_HIGH_DETAIL_LOD0";
const HIGH_DETAIL: &str = "LARP_RT_HIGH_DETAIL";
/// Radius in f32 bits. Only install sets it, so engine comparisons keep stock geometry.
static HIGH_DETAIL_SET: AtomicBool = AtomicBool::new(false);
static HIGH_DETAIL_M: AtomicU32 = AtomicU32::new(0);
static HIGH_DETAIL_LOD0_M: AtomicU32 = AtomicU32::new(0);
const SIMD_SWITCH: &str = "LARP_RT_GATHER_SIMD";

/// The walk, `(scene)`, and its first instructions: `push r15; push r14; push r13`.
const WALK: usize = 0x326_1FD0;
const WALK_HEAD: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];

/// The walk's load of the least factor of a merged body's reach, `vmovss xmm2, [rip + d]`: the engine's 1.0, or another constant where trees are to
/// keep their meshes farther into reflections. Its displacement is not compared but followed.
const LEAST_LOAD: usize = 0x326_49B9;
const LEAST_CODE: [u8; 4] = [0xC5, 0xFA, 0x10, 0x15];

/// The engine's functions that are written again here and not called: where, how long, and the BLAKE3 of their bytes (of the walk's with
/// [`LEAST_LOAD`]'s displacement as zeros).
const REPLACED: [(usize, usize, &str); 12] = [
    (WALK, 0x408B, "b0314f7c71525dfdd2dca1d63dd3793bda7e6aeffe519b69026fa5e37a7b09d7"),
    // The calls of "find or make the geometry" and "add an instance" for one piece.
    (0x326_AD60, 0x476, "a82029e0f6bf57f836425f2975420ef315dfe4cf7a1b5e04b2a8a43feff2c46b"),
    // Pieces of lower levels; the settings by the thread's kind; "near"; the count of strands in merged bodies.
    (0x326_AD10, 0x4A, "f0dd731acad2d5ec841a233745ab98d443daf5ab6d21910ef576ce54cbad96ff"),
    (0x4DB_8000, 0x5B, "24e67ba7fa194bdcdcd498338a6e351a5ddc2dd6d57673f15bd9d7bba339bcb1"),
    (0x55B_B620, 0x57, "1dfad55e85d56b064aa37c8d338d53c777855a119c90344c3e077c2f256c691b"),
    (0x55B_B680, 0x41, "47aca71c1dfb477aea411549e121c7f246a7bba6546232e0b4dade134bb56cff"),
    // A strand's own level, a record's first level, a live table and its id, whether anything is listed, an entity's parts.
    (0x55B_F9F0, 0x0F, "298e8bc3b5f95b17ae52c6993c300edfd91c8c904060e201376f81da15c4e49a"),
    (0x55C_EB20, 0x0E, "f64fcac76db1d13b7999ff2bfcf61f63df653a19e7263027ee2d935f6fa5fab1"),
    (0x516_0D10, 0xF9, "7e422344a0e14c0a7ab65e37e65ccbc169195f4a992af65f602215056d88990a"),
    (0x4FD_8590, 0x37, "673a84a170f55abba4c8b1989e480e1fc7d5fbdfc76c0f082fcdfa56c85ba2d4"),
    (0x4E5_1B80, 0xD7, "b7478543aaa58d5c076a4a3f7315416587adaebd9b5f5bc1eeb4f696ef962a46"),
    // The rows of a merged body's strand.
    (0x55B_0060, 0x1A8, "bad49227be0f466a2c269f8adee7a611201738670f01a65aaf3edcaec9076ff3"),
];

/// The getters of the strands' fade, which a helper works out for itself ([`fade::fade`]). Where one of them is another the helper leaves those
/// entities to the job's thread, which asks the getter.
const FADE_GETTERS: [(usize, usize, &str); 4] = [
    (0x4E6_5350, 0x383, "0952978bd6d0ee16021642908fc62bb224f406b01c63e693c9db496254b451ee"),
    (0x4E6_56E0, 0x2FA, "82b2bea7cb681753aabec2b79698a7ee29ec24c18325331fe05b77864a1e10cc"),
    (0x557_9B90, 0x66, "a30da04d3ba74f4f823687f1c434d00bdf7397e4a69e4c74494fee1792ace99d"),
    (0x4ED_F480, 0x1BF, "a497c07467eddcea3b5deaefa36b72e01eff09719e95608c6088acaec74826e0"),
];

/// Offsets that are no addresses: slots of an entity's class, and of a composite's part's.
mod slot {
    pub const MATRIX: usize = 0xA0;
    pub const BOUNDS: usize = 0xB0;
    pub const CENTRE: usize = 0xC0;
    pub const SHAPE_SWITCH: usize = 0xE0;
    pub const SHAPE: usize = 0xF8;
    pub const SHAPE_OTHER: usize = 0x100;
    pub const FADE: usize = 0x178;
    pub const FADE_FIRST: usize = 0x180;
    pub const PART_DRAWN: usize = 0x60;
    pub const PART_TYPE: usize = 0x68;
}

/// In the record of kind 9's pool: what the second question is asked with.
const KIND_9_KEY: usize = 0x58;
const KIND_9_FLAGS: usize = 0x84;
/// Where the heap of kept build records keeps its begin.
const KEPT_BEGIN: u64 = 0x20;

/// The engine's thread-local data: whether it is there yet, and the thread's kind.
const THREAD_READY: usize = 0x08;
const THREAD_KIND: usize = 0x12D8;
/// The kinds of threads for which the engine reads the renderer's copy of a scene's settings, as the walk here always does.
const RENDERS: u32 = 6;

macro_rules! places {
    ($($(#[$doc:meta])* $name:ident = $rva:literal,)*) => {
        /// Functions and data of the engine the walk uses, where they are in memory.
        #[derive(Clone, Copy)]
        struct Places {
            $($(#[$doc])* $name: usize,)*
            /// What [`LEAST_LOAD`] loads.
            body_least: usize,
            /// The fade's getters are the ones a helper knows.
            fades_known: bool,
        }

        impl Places {
            fn at(base: usize, body_least: usize, fades_known: bool) -> Self {
                Self { $($name: base + $rva,)* body_least, fades_known }
            }
        }
    };
}

places! {
    // Asked by the look: they only read.
    tan = 0x5F4_0840,
    handle_flag = 0x4E3_E340,
    level_for = 0x52E_C9D0,
    model_test_a = 0x4EC_8070,
    model_test_b = 0x4EC_AFF0,
    kind9_pool = 0x4E9_29D0,
    kind9_second = 0x4E4_C850,
    body_picture = 0x173_6B20,
    body_frame = 0x261_DF20,
    strand_room = 0x554_F7C0,
    /// What holds the model of a composite's part of type 0, when loaded: of the levels before 3, and of level 3.
    part_near = 0x4E5_1EE0,
    part_far = 0x4E5_1ED0,
    // Called by the commit, as the walk calls them.
    geometry = 0x29_1A00,
    instance = 0x4E9_3BD0,
    near = 0x326_9CD0,
    tail = 0x326_BE60,
    tagged = 0x6A_8720,
    build_record = 0x4EE_0570,
    entity_record = 0x509_4FA0,
    tag_row = 0x531_0DD0,
    touch = 0x4E8_9F90,
    touch_second = 0x4E2_F880,
    height_place = 0x4E9_4180,
    kind_record = 0x6A_87C0,
    pool_room = 0x4EE_01B0,
    body_geometry_own = 0x326_B1E0,
    body_geometry_of = 0x552_D4C0,
    curve = 0x4DA_CF70,
    mark = 0x261_EE30,
    grow_marked_rows = 0x5D4_2850,
    /// The functions that do all of one record.
    kind_0 = 0x326_6D10,
    composite = 0x6A_8870,
    kind_25 = 0x515_F6E0,
    kind_8 = 0x326_8480,
    simple_model = 0x536_D5F0,
    kind_2 = 0x326_8D30,
    kind_23 = 0x326_94E0,
    // The strands' fade: its getters, the one each asks first, and what they read beside the entity.
    fade_shared = 0x4E6_5350,
    fade_shared_first = 0x4E6_56E0,
    fade_own = 0x557_9B90,
    fade_own_first = 0x4ED_F480,
    fade_copies = 0xA15_E080,
    fade_step = 0x615_9CE0,
    fade_pick = 0x617_2270,
    /// The number of the program's block of thread-local data.
    thread_index = 0x6E0_8B2C,
    // Values of the frame and constants, read once a walk.
    frame = 0x77A_E494,
    camera = 0x840_D8D0,
    camera_cell = 0x840_D8C0,
    fade = 0x6AD_B3C4,
    switches = 0x840_D8E1,
    scales = 0xAB4_A400,
    cell = 0x615_A290,
    one = 0x5FC_6ED8,
    cell_weights = 0x615_9C90,
    cell_back = 0x615_AD78,
    row1 = 0x615_9BC0,
    row2 = 0x615_AFB0,
    height_step = 0x615_9C28,
    piece_switch = 0x840_DC58,
    body_axis = 0x8FD_BDB0,
    mark_scale = 0x615_B98C,
    kept_heap = 0x840_63E0,
    // Data the commit reads at its own moment, and writes.
    heights = 0x840_6468,
    heights_count = 0x840_647A,
    heights_halves = 0x840_6460,
    strand_count = 0x840_647C,
    marked_count = 0x840_647E,
    marked_on = 0x840_D8E3,
    marked_list = 0x840_63E8,
    marked_rows = 0x840_D890,
    entity_records = 0x840_6440,
    scene_geometry = 0x840_DB40,
    body_geometry = 0x840_DBC0,
    build_word = 0x840_D918,
    build_records = 0x840_63D8,
    cleared_word = 0x840_DB58,
    head_owner = 0x856_26B0,
    head_words = 0x616_DE60,
    head_list = 0x840_6390,
    head_base = 0xA94_3AA0,
    geometry_tables = 0x840_D850,
    geometry_current = 0x840_D8A8,
}

impl Places {
    /// What the strands' fade goes through; `None`: only its getters know.
    fn fades(&self) -> Option<Fades> {
        let at = |a: usize| a as u64;
        self.fades_known.then(|| Fades {
            slot: at(slot::FADE),
            slot_first: at(slot::FADE_FIRST),
            shared: at(self.fade_shared),
            shared_first: at(self.fade_shared_first),
            own: at(self.fade_own),
            own_first: at(self.fade_own_first),
            copies: at(self.fade_copies),
            one: at(self.one),
            step: at(self.fade_step),
            pick: at(self.fade_pick),
        })
    }

    /// What the walk reads outside the scene, read now.
    fn world<M: Memory>(&self, m: &M) -> World {
        let at = |a: usize| a as u64;
        let pt = crate::render::vipt::on() || crate::render::vipt::runs() || crate::render::pt::is_active();
        World {
            frame: m.u32(at(self.frame)),
            camera: m.v4(at(self.camera)),
            camera_cell: m.bytes(at(self.camera_cell)),
            fade: m.v4(at(self.fade)),
            switches: m.bytes(at(self.switches)),
            scales: at(self.scales),
            cell: m.f32(at(self.cell)),
            one: m.f32(at(self.one)),
            cell_weights: m.v4(at(self.cell_weights)),
            cell_back: m.f32(at(self.cell_back)),
            height_step: m.f32(at(self.height_step)),
            piece_switch: m.u8(at(self.piece_switch)),
            high_detail_lod0_m: if pt { f32::from_bits(HIGH_DETAIL_LOD0_M.load(Ordering::Relaxed)) } else { 0.0 },
            high_detail_m: if pt { f32::from_bits(HIGH_DETAIL_M.load(Ordering::Relaxed)) } else { 0.0 },
            own_poses: OWN_POSES.load(std::sync::atomic::Ordering::Relaxed),
            heights: at(self.heights),
            heights_count: at(self.heights_count),
            body_axis: m.v4(at(self.body_axis)),
            strand_count: at(self.strand_count),
            marked_count: at(self.marked_count),
            marked_on: at(self.marked_on),
            entity_records: at(self.entity_records),
            build_word: at(self.build_word),
            head_owner: at(self.head_owner),
            head_words: at(self.head_words),
            head_list: at(self.head_list),
            head_base: at(self.head_base),
            build_records: at(self.build_records),
            cleared_word: at(self.cleared_word),
            heights_halves: at(self.heights_halves),
            geometry_tables: at(self.geometry_tables),
            geometry_current: at(self.geometry_current),
            kept_records: match m.u64(at(self.kept_heap)) {
                0 => 0,
                heap => m.u64(heap + KEPT_BEGIN),
            },
            body_geometry: at(self.body_geometry),
            marked_list: at(self.marked_list),
            marked_rows: at(self.marked_rows),
            mark_scale: m.f32(at(self.mark_scale)),
            body_least: m.f32(at(self.body_least)),
            scene_geometry: at(self.scene_geometry),
            row1: [m.f32(at(self.row1)), m.f32(at(self.row1) + 4)],
            row2: [m.i32(at(self.row2)), m.i32(at(self.row2) + 4)],
        }
    }
}

/// Set before the walk is put in.
static PLACES: OnceLock<Places> = OnceLock::new();
/// The engine's walk, which stays callable.
static ENGINES: AtomicUsize = AtomicUsize::new(0);

impl Places {
    /// The calling thread's kind, read as the engine reads it; `None`: it has none of the engine's data yet.
    fn thread_kind(&self) -> Option<u32> {
        let blocks: *const usize;
        // SAFETY: the thread's own pointer to its blocks of thread-local data.
        unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) blocks, options(nostack, readonly, preserves_flags)) };
        let own = super::thread_block();
        if own == 0 {
            return None;
        }
        // SAFETY: the program's number for its block (in the game it is the one above), of which there is a place in the list, and larger than the offsets.
        unsafe {
            let block = blocks.add((self.thread_index as *const u32).read() as usize).read();
            (block != 0 && ((block + THREAD_READY) as *const u8).read() != 0).then(|| ((own + THREAD_KIND) as *const u32).read())
        }
    }
}

/// In the place of the engine's walk over the scene at `scene`. (It answers nothing.)
extern "system" fn walk_here(scene: usize) {
    if scene != 0
        && let Some(places) = PLACES.get()
        && let Some(kind) = places.thread_kind().filter(|kind| kind & RENDERS != 0)
    {
        ours::run(places, scene, kind);
        return;
    }
    // SAFETY: the function this stands in for, with its argument; set before this can be reached.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(ENGINES.load(Ordering::Acquire))(scene) }
}

/// Whether this processor runs what the walk is compiled for ([`walk::look_block`], `commit::Walk::block`). The engine asks for as much.
fn fits() -> bool {
    use std::arch::is_x86_feature_detected as has;
    has!("avx2") && has!("bmi1") && has!("bmi2") && has!("f16c") && has!("fma") && has!("lzcnt") && has!("popcnt")
}

/// What `LARP_RT_GATHER` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Engine,
    Alone,
    Helped,
}

pub(crate) fn ask_high_detail(meters: f32) {
    let radius = if meters > 0.0 { meters.clamp(8.0, 160.0) } else { 0.0 };
    HIGH_DETAIL_M.store(radius.to_bits(), Ordering::Relaxed);
    HIGH_DETAIL_SET.store(true, Ordering::Relaxed);
}

pub(crate) fn high_detail_radius(raw: &str) -> Option<f32> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(24.0),
        "0" | "off" | "false" | "no" | "stock" => Some(0.0),
        value => value.strip_suffix('m').unwrap_or(value).parse::<f32>().ok().filter(|m| (8.0..=160.0).contains(m)),
    }
}

fn parse_high_detail(key: &str, raw: Option<&str>) -> f32 {
    let default = if key == HIGH_DETAIL { 24.0 } else { 0.0 };
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else { return default };
    high_detail_radius(value).unwrap_or_else(|| {
        tracing::warn!("invalid {key}={value:?}, expected 8 to 160 meters or a switch, using {default} m");
        default
    })
}

fn choice(raw: Option<&str>) -> Choice {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("alone") => Choice::Alone,
        Some("0" | "off" | "false" | "no") => Choice::Engine,
        _ => Choice::Helped,
    }
}

/// What `LARP_RT_GATHER_SIMD` allows: the most strands a step, `None` for the engine's own walk.
fn lanes_allowed(raw: Option<&str>) -> Option<usize> {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => None,
        Some("scalar") => Some(1),
        Some("avx2") => Some(8),
        _ => Some(lanes::N),
    }
}

/// Whether the bytes of one of the engine's functions are those of the build this is written for.
fn known(base: usize, (at, len, hash): (usize, usize, &str)) -> bool {
    let mut code = vec![0; len];
    if !image::read(base + at, &mut code) {
        return false;
    }
    if let Some(load) = LEAST_LOAD.checked_sub(at).and_then(|from| code.get_mut(from..from + 8)) {
        load[4..].fill(0);
    }
    blake3::hash(&code).to_hex().as_str() == hash
}

/// What [`LEAST_LOAD`] loads, where that is a factor in the program.
fn least(base: usize) -> Option<usize> {
    let mut load = [0; 8];
    if !image::read(base + LEAST_LOAD, &mut load) || load[..4] != LEAST_CODE {
        return None;
    }
    let to = i32::from_le_bytes([load[4], load[5], load[6], load[7]]);
    let at = (LEAST_LOAD + 8).checked_add_signed(to as isize).filter(|at| at + 4 <= image::BYTES)?;
    let mut factor = [0; 4];
    (image::read(base + at, &mut factor) && f32::from_le_bytes(factor) >= 1.0).then_some(base + at)
}

/// Last of what is put into the walk's code, and before the hint for its loop ([`super::hotspots`]), which is of no use to this one.
pub(super) fn install(base: usize) {
    let choice = choice(std::env::var(SWITCH).ok().as_deref());
    let processors = super::placement::frame_threads();
    let Some(allowed) = lanes_allowed(std::env::var(SIMD_SWITCH).ok().as_deref()) else {
        tracing::info!("ray tracing: the engine gathers the scene's instances itself ({SIMD_SWITCH}=0)");
        return;
    };
    if choice == Choice::Engine || choice == Choice::Helped && !helpers::wanted(processors) {
        tracing::info!("ray tracing: the engine gathers the scene's instances itself ({SWITCH}, {processors} processors)");
        return;
    }
    helpers::take(choice == Choice::Helped);
    let own = !matches!(std::env::var(POSES).as_deref().map(str::trim), Ok("0" | "off" | "false" | "no"));
    OWN_POSES.store(own, std::sync::atomic::Ordering::Relaxed);
    // The settings file is loaded before the gather hooks are installed.
    let detail_env = std::env::var(HIGH_DETAIL).ok();
    if !HIGH_DETAIL_SET.load(Ordering::Relaxed) || detail_env.is_some() {
        let meters = parse_high_detail(HIGH_DETAIL, detail_env.as_deref());
        HIGH_DETAIL_M.store(meters.to_bits(), Ordering::Relaxed);
    }
    let high_detail_m = f32::from_bits(HIGH_DETAIL_M.load(Ordering::Relaxed));
    let high_detail_lod0_m = parse_high_detail(HIGH_DETAIL_LOD0, std::env::var(HIGH_DETAIL_LOD0).ok().as_deref());
    HIGH_DETAIL_LOD0_M.store(high_detail_lod0_m.to_bits(), Ordering::Relaxed);
    lanes::limit(allowed);
    // SAFETY: the program of this build at `base`, of which nothing runs yet.
    match unsafe { put(base) } {
        Ok(()) => {
            tracing::info!(strands_m = high_detail_m, lod0_m = high_detail_lod0_m, "ray tracing: detail radii (0 disables)");
            tracing::info!(
                "ray tracing: the scene's instances are gathered here, {} ({}; {SWITCH}=0 or {SIMD_SWITCH}=0: by the engine), gates and doors posed {}",
                if choice == Choice::Helped { "with a second thread" } else { "on one thread" },
                lanes::form().0,
                if own { "each for itself" } else { "as their entity says" }
            );
        }
        Err(why) => tracing::warn!("ray tracing: the engine gathers the scene's instances itself: {why}"),
    }
}

/// Everything the walk needs of the program at `base`, once all of what is written again is what it was written from.
fn compared(base: usize) -> Result<Places, String> {
    if !fits() {
        return Err("not on this processor".into());
    }
    if let Some((at, ..)) = REPLACED.into_iter().find(|&function| !known(base, function)) {
        return Err(format!("other code at +{at:#x}"));
    }
    let least = least(base).ok_or_else(|| format!("no factor at +{LEAST_LOAD:#x}"))?;
    Ok(Places::at(base, least, FADE_GETTERS.into_iter().all(|function| known(base, function))))
}

/// # Safety
/// The program is mapped at `base` and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<(), String> {
    if PLACES.set(compared(base)?).is_err() {
        return Err("it is in already".into());
    }
    // SAFETY: by contract; whole instructions of the function's head, which nothing jumps into, and ours takes what it takes.
    unsafe { larp_loader::detour(base + WALK, &WALK_HEAD, &[], walk_here as *const () as usize, &ENGINES) }.map_err(|e| e.to_string())
}

/// Room the engine's getters write whole rows into with aligned stores.
#[repr(C, align(16))]
struct Rows([[f32; 4]; 4]);

/// The engine's functions that only answer, asked on the calling thread.
struct Asked<'a>(&'a Places);

/// The function of the engine at `at`.
///
/// # Safety
/// It has the signature `F`.
unsafe fn function<F: Copy>(at: usize) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: by contract.
    unsafe { std::mem::transmute_copy(&at) }
}

impl Asked<'_> {
    /// The function at `slot` of the class of `entity`.
    ///
    /// # Safety
    /// `entity` is a live entity of the engine's.
    unsafe fn slot(entity: u64, slot: usize) -> usize {
        // SAFETY: by contract; an entity begins with its class's table.
        unsafe { (((entity as *const usize).read() + slot) as *const usize).read() }
    }

    fn rows(&self, entity: u64, slot: usize) -> [[f32; 4]; 4] {
        let mut out = Rows([[0.0; 4]; 4]);
        // SAFETY: the look asks for live entities only; the getter of every class writes its answer into the room given and nothing else.
        unsafe { function::<unsafe extern "system" fn(u64, *mut Rows) -> usize>(Self::slot(entity, slot))(entity, &mut out) };
        out.0
    }

    fn word(&self, entity: u64, slot: usize) -> u64 {
        // SAFETY: as `rows`; these getters only answer.
        unsafe { function::<unsafe extern "system" fn(u64) -> u64>(Self::slot(entity, slot))(entity) }
    }
}

impl Tangent for Asked<'_> {
    fn tan(&self, radians: f32) -> f32 {
        // SAFETY: the engine's `tanf`.
        unsafe { function::<unsafe extern "C" fn(f32) -> f32>(self.0.tan)(radians) }
    }
}

// SAFETY of all calls below: functions that only read and answer from their arguments, set from the compared program; the walk they are taken from
// asks them the same way, for the same live entities.
impl Title for Asked<'_> {
    fn centre(&self, entity: u64) -> [f32; 4] {
        self.rows(entity, slot::CENTRE)[0]
    }
    fn matrix(&self, entity: u64) -> [[f32; 4]; 4] {
        self.rows(entity, slot::MATRIX)
    }
    fn bounds(&self, entity: u64) -> [[f32; 4]; 4] {
        self.rows(entity, slot::BOUNDS)
    }
    fn body_picture(&self, id: u32) -> u64 {
        let mut out = [0u64; 3];
        // SAFETY: as above; it fills the room given.
        unsafe { function::<unsafe extern "system" fn(*mut [u64; 3], u32) -> usize>(self.0.body_picture)(&mut out, id) };
        out[0]
    }
    fn body_frame(&self, rows: &[[f32; 4]; 4], axis: [f32; 4], place: [f32; 4], n: [f32; 5], turn: u32, number: u32) -> [[f32; 4]; 4] {
        type Frame = unsafe extern "system" fn(*mut Rows, *const Rows, *const Rows, *const Rows, f32, f32, f32, u32, u32, f32, f32) -> usize;
        let one = |v: [f32; 4]| Rows([v, [0.0; 4], [0.0; 4], [0.0; 4]]);
        let (mut out, rows, axis, place) = (Rows([[0.0; 4]; 4]), Rows(*rows), one(axis), one(place));
        // SAFETY: as above; the rows are aligned as it reads and fills them.
        unsafe { function::<Frame>(self.0.body_frame)(&mut out, &rows, &axis, &place, n[0], n[1], n[2], turn, number, n[3], n[4]) };
        out.0
    }
    fn strand_room(&self) -> u32 {
        // SAFETY: as above.
        unsafe { function::<unsafe extern "system" fn() -> u32>(self.0.strand_room)() }
    }
    fn fade(&self, entity: u64) -> [f32; 4] {
        self.rows(entity, slot::FADE)[0]
    }
    fn fade_of(&self, entity: u64, kind: u32) -> Option<[f32; 4]> {
        // SAFETY: what the engine's getter of the same entity reads.
        let m = unsafe { Process::new() };
        fade(&m, &self.0.fades()?, kind, entity)
    }
    fn shape_switch(&self, entity: u64) -> bool {
        self.word(entity, slot::SHAPE_SWITCH) as u8 != 0
    }
    fn shape_other(&self, entity: u64) -> u64 {
        self.word(entity, slot::SHAPE_OTHER)
    }
    fn shape(&self, entity: u64) -> u64 {
        self.word(entity, slot::SHAPE)
    }
    fn kind9_record(&self, id: u32) -> u64 {
        // SAFETY: as above; the first answers with a live record or none.
        unsafe {
            let record = function::<unsafe extern "system" fn(u32) -> usize>(self.0.kind9_pool)(id);
            if record == 0 {
                return 0;
            }
            let key = ((record + KIND_9_KEY) as *const u32).read_unaligned();
            let flags = ((record + KIND_9_FLAGS) as *const u8).read();
            function::<unsafe extern "system" fn(u32, u8) -> u64>(self.0.kind9_second)(key, flags)
        }
    }
    fn model_test_a(&self, model: u64, flag: u8) -> bool {
        // SAFETY: as above.
        unsafe { function::<unsafe extern "system" fn(u64, u8) -> u8>(self.0.model_test_a)(model, flag) != 0 }
    }
    fn model_test_b(&self, model: u64, flag: u8) -> u8 {
        // SAFETY: as above.
        unsafe { function::<unsafe extern "system" fn(u64, u8) -> u8>(self.0.model_test_b)(model, flag) }
    }
    fn handle_flag(&self, handle: u32) -> u32 {
        // SAFETY: as above.
        unsafe { function::<unsafe extern "system" fn(u32) -> u32>(self.0.handle_flag)(handle) }
    }
    fn part_drawn(&self, part: u64) -> bool {
        self.word(part, slot::PART_DRAWN) as u8 != 0
    }
    fn part_type(&self, part: u64) -> u32 {
        self.word(part, slot::PART_TYPE) as u32
    }
    fn part_model(&self, part: u64, far: bool) -> u64 {
        let at = if far { self.0.part_far } else { self.0.part_near };
        // SAFETY: as above, for a part of a live composite; the composite function asks it the same way.
        unsafe { function::<unsafe extern "system" fn(u64) -> u64>(at)(part) }
    }
    fn level_for(&self, mask: u32, levels: u64) -> u32 {
        // SAFETY: as above.
        unsafe { function::<unsafe extern "system" fn(u32, u64) -> u32>(self.0.level_for)(mask, levels) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_detail_radius_accepts_switches_and_bounded_meters() {
        for (key, default) in [(HIGH_DETAIL, 24.0), (HIGH_DETAIL_LOD0, 0.0)] {
            assert_eq!(parse_high_detail(key, None), default);
            for raw in ["", "7.9", "161", "NaN", "inf", "invalid"] {
                assert_eq!(parse_high_detail(key, Some(raw)), default, "{key}={raw}");
            }
            for raw in ["1", "ON", "true", "Yes"] {
                assert_eq!(parse_high_detail(key, Some(raw)), 24.0);
            }
            for raw in ["0", "off", "False", "NO", "stock"] {
                assert_eq!(parse_high_detail(key, Some(raw)), 0.0);
            }
            for (raw, meters) in [("8", 8.0), ("32", 32.0), ("48.5", 48.5), ("160", 160.0)] {
                assert_eq!(parse_high_detail(key, Some(raw)), meters);
            }
        }
    }

    #[test]
    fn the_walk_is_here_unless_told() {
        for (raw, wanted) in [
            (None, Choice::Helped),
            (Some(""), Choice::Helped),
            (Some("1"), Choice::Helped),
            (Some(" Alone "), Choice::Alone),
            (Some("0"), Choice::Engine),
            (Some("OFF"), Choice::Engine),
            (Some("no"), Choice::Engine),
        ] {
            assert_eq!(choice(raw), wanted, "{raw:?}");
        }
    }

    #[test]
    fn the_widest_form_is_allowed_unless_told() {
        for (raw, wanted) in [
            (None, Some(lanes::N)),
            (Some(""), Some(lanes::N)),
            (Some("1"), Some(lanes::N)),
            (Some("avx512"), Some(lanes::N)),
            (Some(" AVX2 "), Some(8)),
            (Some("scalar"), Some(1)),
            (Some("0"), None),
            (Some("Off"), None),
        ] {
            assert_eq!(lanes_allowed(raw), wanted, "{raw:?}");
        }
    }

    /// The code that is compared holds all the engine's code this is written again from, and none of what is called.
    #[test]
    fn what_is_called_is_not_among_what_is_compared() {
        let places = Places::at(0, 0, true);
        let called = [
            places.handle_flag, places.level_for, places.geometry, places.instance, places.near, places.tail, places.tagged, places.build_record,
            places.kind_record, places.body_geometry_own, places.body_geometry_of, places.kind_0, places.composite, places.simple_model, places.curve,
        ];
        for (at, len, hash) in REPLACED.into_iter().chain(FADE_GETTERS) {
            assert_eq!(hash.len(), 64);
            assert!(called.iter().all(|f| !(at..at + len).contains(f)), "+{at:#x}");
        }
        assert!((WALK..WALK + REPLACED[0].1).contains(&LEAST_LOAD) && REPLACED[0].0 == WALK);
        // The stock load: the engine's 1.0.
        assert_eq!(places.one, 0x5FC_6ED8);
    }

    /// (Which threads are in which walk: `program::at_its_entry_only_a_thread_that_records_is_in_the_walk_here`.)
    #[test]
    fn a_walk_of_no_scene_is_left_to_the_engine() {
        static WALKS: AtomicUsize = AtomicUsize::new(0);
        extern "system" fn engines(scene: usize) {
            assert_eq!(scene, 0);
            WALKS.fetch_add(1, Ordering::Relaxed);
        }
        let was = ENGINES.swap(engines as *const () as usize, Ordering::AcqRel);
        walk_here(0);
        ENGINES.store(was, Ordering::Release);
        assert_eq!(WALKS.load(Ordering::Relaxed), 1);
    }
}
