//! Where the arguments of the engine's own programs have what VIPT's read: ours run beside one of the engine's compute programs, on the tables that
//! are bound for it, with a root signature of their own.
//!
//! A register of ours keeps the number it has in VIPT's sources; here stands which entry of which of the engine's two tables it is. So none of this
//! follows from how a pack binds the engine's program, which differs from one program to the next (shared tables, constants by address). That each
//! entry is one the engine's program reads too is tested with the real pack (`tests.rs`); that nothing is missing here is checked against the
//! program itself when it is made ([`bindings`]).
use super::super::bindings::{Bindings, Constants, FIRST_SYSTEM, RawBuffer, StaticSampler};
use super::super::desc::Stage;
use super::super::plan::{Plan, Source, TableView};
use super::super::rootsig;
use super::programs::{Declared, Kind, declared};

/// The words at `b0` every such program gets: its table 0, its table 1, and at a place of its own the bits of raw views that begin off 16 bytes.
const TABLES: [u32; 2] = [4, 5];
const WORDS: u32 = 16;
/// VIPT's own memory: `u247, space1`, a root view beside those the bindings name.
pub(in crate::render) const WORLD: u8 = 247;
/// Raw bytes, as the kinds of resources are numbered.
const RAW: u32 = 11;

/// The engine's compute programs that ours stand beside, by the hashes the pack knows them by.
pub(in crate::render) mod hash {
    pub const PROBE_TRACE: u64 = 0xf22a_76fc_b967_ee59;
    pub const LIGHTS: u64 = 0xa53a_7977_fe76_2268;
    pub const SUN_RECORDS: u64 = 0xa1b2_0bc4_7e3c_9597;
    pub const MATERIALS: u64 = 0x3273_8648_a576_fea0;
    pub const SERIES: u64 = 0x008f_3e09_ac72_b1e0;
    pub const LAMP_SHADOWS: u64 = 0x559d_9f01_84e1_5fe3;
    pub const PANES: u64 = 0x3499_2f2b_65a7_89a5;
    pub const WATERS: u64 = 0x9a33_a94e_2820_9a2f;
    pub const SUN_FIRST: u64 = 0x191e_caed_66ee_a3b1;
    pub const GATHER_A: u64 = 0x2dc3_64df_5d32_78b8;
    pub const GATHER_B: u64 = 0x940c_2635_dc13_12f4;
    pub const HAZE: u64 = 0x9c15_f00b_c280_65f6;
    pub const MOTION: u64 = 0x34fb_51b8_a031_2e82;
    pub const MATTER: u64 = 0xf0c9_1b4d_2578_f5bf;
    /// The programs that begin the rays of water, without and with those of screen space.
    pub const WATER_RAYS: [u64; 2] = [0x0494_59e0_c78e_0d50, 0x1127_6d0c_8bbe_180a];
    pub const GLEAM_FILTER: u64 = 0x7188_3e40_620a_567a;
    pub const GLEAM_BLUR: u64 = 0xdce0_85c0_7b94_14b6;
    pub const CONES: u64 = 0x1171_43a2_78e9_a631;
    pub const PROBES: u64 = 0xb538_852f_58c9_9307;
    pub const TILES: u64 = 0x2cc4_c197_ee29_e291;
    pub const LAMP_TILES: u64 = 0x307e_048e_4cdd_99d4;
    /// The last of the passes that make the sun's shadow mask.
    pub const SUN_LAST: u64 = 0xf133_e35e_fed2_a48a;
    /// Those of its light probes, which nobody needs where every pixel has light of its own: they trace, shade, sort and keep what the rays find.
    /// ([`PROBE_TRACE`] is the first of them.)
    // Only [1], [5], [8] have audited negative-depth exits before any UAV write.
    // [0] selects samples and updates counters, [6] maintains tile moments.
    // [2..=4] and [7] lack a verified side-effect contract in this pack.
    pub const OF_PROBES: [u64; 9] = [
        0x39f0_e9ae_b156_a61c,
        0xcb6a_dcc6_da26_13ff,
        0x66d8_f8f6_a74f_eddb,
        0xffdb_4344_5541_c981,
        0xb48d_48f8_304e_5bd3,
        0x6bb4_93a3_9685_ddcc,
        0x8cb2_7ccf_2d50_c606,
        0x51b2_cf55_e244_b3f5,
        0x17e7_3620_4a05_a105,
    ];
    /// Traces what the picture mirrors, with rays of screen space and without.
    pub const MIRROR_TRACES: [u64; 2] = [0x7168_dd78_1ca7_efb9, 0xfd83_93c7_f4e0_e3da];
    /// What ends the engine's mirrors where Ray Reconstruction has them raw ([`rr::filters`](super::super::super::rr)): it keeps nothing of earlier
    /// frames then, so in place of [`PANES`], [`WATERS`] and [`GLEAM_FILTER`] there are its resolves of this frame's rays alone.
    pub const PANES_RAW: u64 = 0x1069_ceb5_74bc_92ca;
    pub const WATERS_RAW: u64 = 0x441c_0b39_40dd_fa2d;
    pub const GLEAM_RAW: u64 = 0x4031_c6c0_5fa7_ec48;
}

/// One of the engine's programs that ours run beside. Of each register: its number, the table, the entry there.
pub(in crate::render) struct Title {
    pub(in crate::render) hash: u64,
    /// The word with the bits of raw views (0: none of its programs reads it).
    shifts: u32,
    constants: &'static [(u8, u8, u32)],
    raw: &'static [(u8, u8, u32)],
    read: &'static [(u8, u8, u32)],
    written: &'static [(u8, u8, u32)],
    /// Entries (table, entry) that programs of ours take as a place in the view heap, and cannot take as a short address.
    numbers: &'static [(u8, u32)],
}

impl Title {
    /// The rays of its screen probes: names the material records of the frame, and both near scenes.
    pub(in crate::render) const PROBE_TRACE: Title = Title {
        hash: hash::PROBE_TRACE,
        shifts: 9,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(0, 19)],
    };
    /// Shades its irradiance cache: has the lamps, the sun and the sky.
    pub(in crate::render) const LIGHTS: Title = Title {
        hash: hash::LIGHTS,
        shifts: 9,
        constants: &[(129, 0, 94), (130, 1, 14), (134, 1, 15)],
        raw: &[(128, 0, 17), (130, 0, 26), (131, 1, 1)],
        read: &[(0, 0, 25), (2, 0, 20), (3, 0, 27), (10, 0, 31), (19, 0, 68), (20, 0, 67), (21, 0, 83), (33, 0, 90)],
        written: &[],
        numbers: &[],
    };
    /// Rays to the sun for what is far away.
    pub(in crate::render) const SUN_RECORDS: Title = Title {
        hash: hash::SUN_RECORDS,
        shifts: 0,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(0, 8)],
    };
    /// `standard:CS_RaytracingResolve`: binds what the materials are made of.
    pub(in crate::render) const MATERIALS: Title = Title {
        hash: hash::MATERIALS,
        shifts: 12,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(0, 93)],
    };
    /// `standard_inst:CS_RaytracingResolve`: what is said of each thing of a series.
    pub(in crate::render) const SERIES: Title = Title {
        hash: hash::SERIES,
        shifts: 12,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[],
    };
    /// Its own rays to the lamps.
    pub(in crate::render) const LAMP_SHADOWS: Title = Title {
        hash: hash::LAMP_SHADOWS,
        shifts: 0,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(0, 110), (0, 146), (1, 4)],
    };
    /// The last pass over what glass in front of the picture mirrors.
    pub(in crate::render) const PANES: Title = Title {
        hash: hash::PANES,
        shifts: 11,
        constants: &[(128, 0, 129), (129, 1, 20)],
        raw: &[(128, 0, 22), (129, 1, 1)],
        read: &[(6, 0, 117)],
        written: &[(0, 1, 17), (1, 1, 19)],
        numbers: &[],
    };
    /// The same where its mirrors are raw.
    pub(in crate::render) const PANES_RAW: Title = Title {
        hash: hash::PANES_RAW,
        shifts: 11,
        constants: &[(128, 0, 129), (129, 1, 12)],
        raw: &[(128, 0, 22), (129, 1, 1)],
        read: &[(6, 0, 117)],
        written: &[(0, 1, 10), (1, 1, 11)],
        numbers: &[],
    };
    /// What begins the rays of its water: has the surface and its depth.
    pub(in crate::render) const WATER_RAYS: Title = Title {
        hash: hash::WATER_RAYS[0],
        shifts: 11,
        constants: &[(128, 0, 129), (129, 1, 18)],
        raw: &[(128, 0, 22), (129, 1, 2)],
        read: &[(5, 1, 3), (6, 1, 9)],
        written: &[],
        numbers: &[],
    };
    /// The same with rays of screen space.
    pub(in crate::render) const WATER_RAYS_SEEN: Title = Title { hash: hash::WATER_RAYS[1], ..Title::WATER_RAYS };
    /// The last pass over what its water mirrors.
    pub(in crate::render) const WATERS: Title = Title {
        hash: hash::WATERS,
        shifts: 11,
        constants: &[(128, 0, 129)],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(1, 16), (1, 18)],
    };
    /// The same where its mirrors are raw.
    pub(in crate::render) const WATERS_RAW: Title = Title {
        hash: hash::WATERS_RAW,
        shifts: 0,
        constants: &[(128, 0, 129)],
        raw: &[],
        read: &[],
        written: &[(0, 1, 10), (1, 1, 11)],
        numbers: &[],
    };
    /// The first of the passes that make the sun's shadow mask.
    pub(in crate::render) const SUN_FIRST: Title = Title {
        hash: hash::SUN_FIRST,
        shifts: 0,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(0, 27), (0, 30), (0, 42), (0, 52), (0, 62), (0, 63), (1, 0), (1, 4)],
    };
    /// Its final gather, for one kind of tiles.
    pub(in crate::render) const GATHER_A: Title = Title {
        hash: hash::GATHER_A,
        shifts: 7,
        constants: &[(128, 1, 18), (130, 1, 17)],
        raw: &[(128, 1, 3), (129, 0, 28), (130, 0, 31), (131, 0, 23)],
        read: &[(3, 0, 86), (5, 0, 94), (6, 1, 5), (7, 0, 58), (9, 0, 52), (10, 0, 107), (11, 0, 100), (14, 1, 8), (16, 1, 10)],
        written: &[],
        numbers: &[],
    };
    /// The same for the others.
    pub(in crate::render) const GATHER_B: Title = Title {
        hash: hash::GATHER_B,
        shifts: 7,
        constants: &[(128, 1, 18), (130, 1, 17)],
        raw: &[(128, 1, 3), (129, 0, 28), (130, 0, 31), (131, 0, 23)],
        read: &[(4, 0, 86), (6, 0, 94), (7, 0, 58), (12, 1, 5), (13, 0, 52), (14, 0, 107), (16, 0, 100), (20, 1, 8), (22, 1, 10)],
        written: &[],
        numbers: &[],
    };
    /// The last of its passes over the lamps that shine in the haze.
    pub(in crate::render) const HAZE: Title = Title {
        hash: hash::HAZE,
        shifts: 8,
        constants: &[(128, 0, 101)],
        raw: &[(128, 0, 8)],
        read: &[(0, 0, 10), (2, 0, 12), (9, 1, 3), (15, 1, 4), (18, 1, 7)],
        written: &[(1, 1, 10), (2, 1, 12)],
        numbers: &[],
    };
    /// Its filter of the gathered light, which has what the final shading reads.
    pub(in crate::render) const MOTION: Title = Title {
        hash: hash::MOTION,
        shifts: 7,
        constants: &[(128, 1, 28), (129, 0, 123), (131, 0, 120)],
        raw: &[(128, 1, 0)],
        read: &[(5, 0, 58), (6, 0, 65), (12, 1, 8)],
        written: &[(4, 1, 20), (5, 1, 21), (6, 1, 22), (7, 1, 23), (10, 1, 26)],
        numbers: &[],
    };
    /// The first pass that reads what each surface is of: it knows which way threads run.
    pub(in crate::render) const MATTER: Title = Title {
        hash: hash::MATTER,
        shifts: 10,
        constants: &[],
        raw: &[],
        read: &[(6, 0, 73), (10, 0, 146), (11, 0, 94), (13, 0, 125), (14, 0, 158)],
        written: &[],
        numbers: &[],
    };
    /// The last pass over its reflections.
    pub(in crate::render) const GLEAM_FILTER: Title = Title {
        hash: hash::GLEAM_FILTER,
        shifts: 11,
        constants: &[(128, 0, 129)],
        raw: &[],
        read: &[],
        written: &[],
        numbers: &[(1, 16), (1, 18)],
    };
    /// The same where its mirrors are raw.
    pub(in crate::render) const GLEAM_RAW: Title = Title {
        hash: hash::GLEAM_RAW,
        shifts: 0,
        constants: &[(128, 0, 129)],
        raw: &[],
        read: &[],
        written: &[(3, 1, 15), (4, 1, 17)],
        numbers: &[],
    };
    /// The blur that may follow it.
    pub(in crate::render) const GLEAM_BLUR: Title = Title {
        hash: hash::GLEAM_BLUR,
        shifts: 11,
        constants: &[(128, 0, 129)],
        raw: &[],
        read: &[],
        written: &[(0, 1, 5), (1, 1, 6)],
        numbers: &[],
    };
    /// How open each pixel is, that its mirrors are darkened by.
    pub(in crate::render) const CONES: Title = Title {
        hash: hash::CONES,
        shifts: 6,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[(0, 1, 7)],
        numbers: &[],
    };
    /// Where it puts its light probes.
    pub(in crate::render) const PROBES: Title = Title {
        hash: hash::PROBES,
        shifts: 6,
        constants: &[(129, 1, 8)],
        raw: &[],
        read: &[],
        written: &[(0, 1, 5)],
        numbers: &[],
    };
    /// Its lists of tiles that mirror.
    pub(in crate::render) const TILES: Title = Title {
        hash: hash::TILES,
        shifts: 10,
        constants: &[],
        raw: &[],
        read: &[],
        written: &[(0, 1, 4), (1, 1, 10)],
        numbers: &[],
    };
    /// Its lists of the lamps of each tile of the picture.
    pub(in crate::render) const LAMP_TILES: Title = Title {
        hash: hash::LAMP_TILES,
        shifts: 7,
        constants: &[],
        raw: &[],
        read: &[(0, 0, 27)],
        written: &[],
        numbers: &[(1, 1)],
    };
    #[cfg(test)]
    pub(in crate::render) const ALL: [&'static Title; 25] = [
        &Title::PROBE_TRACE,
        &Title::LIGHTS,
        &Title::SUN_RECORDS,
        &Title::MATERIALS,
        &Title::SERIES,
        &Title::LAMP_SHADOWS,
        &Title::PANES,
        &Title::PANES_RAW,
        &Title::WATER_RAYS,
        &Title::WATER_RAYS_SEEN,
        &Title::WATERS,
        &Title::WATERS_RAW,
        &Title::SUN_FIRST,
        &Title::GATHER_A,
        &Title::GATHER_B,
        &Title::HAZE,
        &Title::MOTION,
        &Title::MATTER,
        &Title::GLEAM_FILTER,
        &Title::GLEAM_RAW,
        &Title::GLEAM_BLUR,
        &Title::CONES,
        &Title::PROBES,
        &Title::TILES,
        &Title::LAMP_TILES,
    ];

    /// All entries (table, entry) that programs of ours read or write here.
    #[cfg(test)]
    pub(in crate::render) fn entries(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        [self.constants, self.raw, self.read, self.written].into_iter().flatten().map(|&(_, slot, entry)| (slot, entry)).chain(self.numbers.iter().copied())
    }
}

/// `s0` to `s2`: evenly from texel to texel, and not past the edges.
fn sampler() -> StaticSampler {
    const LINEAR: u32 = 0x15;
    const CLAMP: u32 = 3;
    const NEVER: u32 = 1;
    StaticSampler { filter: LINEAR, address: [CLAMP; 3], lod_bias: 0.0, max_anisotropy: 1, comparison: NEVER, border: 0, min_lod: 0.0, max_lod: f32::MAX }
}

/// What `programs` read beside this one of the engine's, all on one root signature. An error names the register that has no place here.
pub(in crate::render) fn bindings(title: &Title, programs: &[&[u8]]) -> Result<Bindings, String> {
    let mut all: Vec<Declared> = Vec::new();
    for code in programs {
        all.extend(declared(code).ok_or("a program that does not say what it reads")?);
    }
    all.sort_unstable();
    all.dedup();
    let find = |of: &[(u8, u8, u32)], d: &Declared, what: &str| -> Result<(u8, u8, u32), String> {
        of.iter().find(|r| u32::from(r.0) == d.register).copied().ok_or_else(|| format!("{what}{} in space {} has no place among the arguments of {:016x}", d.register, d.space, title.hash))
    };
    let mut b = Bindings {
        stage: Stage::Compute,
        reno4: false,
        words: vec![
            (TABLES[0], Source::Table { slot: 0, packed: false }),
            (TABLES[1], Source::Table { slot: 1, packed: false }),
            // (Every program finds as many words as it declares, whichever it reads.)
            (WORDS - 1, Source::Zero),
        ],
        static_samplers: vec![sampler(); 3],
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: vec![WORLD],
        system: false,
        cbvs: Vec::new(),
        raw_srvs: Vec::new(),
        structures: Vec::new(),
        srvs: Vec::new(),
        bundle: 0,
        uavs: Vec::new(),
        samplers: Vec::new(),
        halves: Vec::new(),
        slot_entries: title.numbers.to_vec(),
    };
    if title.shifts != 0 {
        b.words.push((title.shifts, Source::RawShifts));
    }
    let mut raw = false;
    for d in &all {
        match (d.kind, d.space) {
            (Kind::Sampler, 0) if d.register < 3 => {}
            (Kind::Constants, 0) if d.register == 0 => {}
            (Kind::Constants, 1) => {
                let (register, slot, entry) = find(title.constants, d, "b")?;
                // (0: how far they read is not known.)
                b.cbvs.push(Constants { register, slot, entry, end: 0 });
            }
            (Kind::Read, 1) if d.register >= u32::from(FIRST_SYSTEM) => b.system = true,
            (Kind::Read, 1) => {
                let (register, slot, entry) = find(title.raw, d, "t")?;
                raw = true;
                b.raw_srvs.push(RawBuffer { register, slot, entry, max_bytes: 0 });
            }
            (Kind::Written, 1) if d.register == u32::from(WORLD) => {}
            (Kind::Read | Kind::Written, 2) => {
                let written = d.kind == Kind::Written;
                let (register, slot, entry) = find(if written { title.written } else { title.read }, d, if written { "u" } else { "t" })?;
                // (Their shifts are counted down from the last place, as the engine's programs in the pack have it; `probes` alone is four on.)
                let base = if written && title.hash == Title::PROBES.hash { 4 } else { 0 };
                let is_raw = d.shape == RAW;
                raw |= is_raw;
                let shift_index = if is_raw { 15u8.checked_sub(base + register).ok_or("a raw view with no place for its shift")? } else { 0xff };
                if if written { &b.uavs } else { &b.srvs }.last().is_some_and(|before: &(u8, TableView)| before.0 == register) {
                    return Err(format!("two kinds of view at register {register} beside {:016x}", title.hash));
                }
                let view = (register, TableView { shift_index, slot, entry, shape: d.shape as u8 });
                if written { b.uavs.push(view) } else { b.srvs.push(view) }
            }
            _ => return Err(format!("a register nobody serves: {d:?}")),
        }
    }
    if raw && title.shifts == 0 {
        return Err(format!("raw views beside {:016x}, and no word for how they begin", title.hash));
    }
    Ok(b)
}

/// The root signature of `programs` beside `title`: its bytes, what is set for it, and the parameter of our own memory, which is nobody's to set but
/// ours.
pub(in crate::render) fn signature(title: &Title, programs: &[&[u8]]) -> Result<(Vec<u8>, Plan, u32), String> {
    let bindings = bindings(title, programs)?;
    let mut made = rootsig::build(&[(Stage::Compute, &bindings)], false)?;
    let ours = &mut made.plan.stages[0].root_uavs;
    match ours[..] {
        [one] if one.slot == WORLD => {
            ours.clear();
            Ok((made.bytes, made.plan, one.param))
        }
        _ => Err(format!("no place for our memory beside {:016x}", title.hash)),
    }
}
