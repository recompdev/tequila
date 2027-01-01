//! Dispatches of more groups than the card runs in one go (`docs/PC_RENDER.md`, "Lists of rays").
//!
//! A console's card takes any number of groups in a row, D3D12's 65,535: what is beyond that it leaves out. The engine's lists of rays and of tiles
//! pass that from pictures of about 2560x1440 on, and with one ray for every pixel above 1920x1080. Our programs that work through such a list take the
//! number of their first group as a word ([`Source::FirstGroupX`]), so such a dispatch runs in parts, each from its own first group on.
//!
//! How many groups there are only the card knows, as a rule: a small program of ours cuts the engine's numbers into those of the parts
//! (`shaders/parts.hlsl`), and leaves out what nobody can have meant. The tables and the bounds are Tequila's (`crates/larp-gpu/src/indirect.rs`, which
//! has the programs' names and where each number comes from).
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use super::plan::{Plan, Source};
use crate::d3d::err;

/// The most groups in a row.
pub(super) const PART: u32 = 65_535;
/// The most parts: enough for a ray from every pixel of 5120x2160.
pub(super) const MOST: u32 = 6;
/// The bytes of one part's numbers, and of all of them.
const EACH: u64 = 12;
const SLOT: u64 = 128;
/// Dispatches whose numbers are kept. (A frame has some sixty of these; the card is a few frames behind.)
const SLOTS: u64 = 4096;
const CODE: &[u8] = include_bytes!("../../shaders/parts.dxil");

/// Programs with a group for so many pixels of the picture the engine draws.
const BY_32: &[u64] = &[
    0x08e5_0a38_1bf0_a55d, 0x0fa0_a1fc_b90a_8d21, 0x2dc3_64df_5d32_78b8, 0x3257_f01e_42c5_5983, 0x3592_426e_3e91_42d8, 0x36f0_4a4e_d0ad_1d9b,
    0x381b_0f53_73ee_35d4, 0x381e_f164_94cc_782d, 0x3b91_b8b7_fbd3_6f87, 0x3d12_1c93_c7f9_a057, 0x41d9_4341_5588_0e8a, 0x6d7f_e774_5ab9_c6d8,
    0x8e5d_070d_8d47_93ea, 0x940c_2635_dc13_12f4, 0xa647_8bc7_f371_1c07, 0xaeb9_3e08_8825_0bd3, 0xbb85_ae39_b748_72a7,
];
const BY_64: &[u64] = &[
    0x03e3_e267_83a5_799b, 0x0494_59e0_c78e_0d50, 0x09a7_3f5b_cb3e_e2e8, 0x0ffd_3b91_1e35_e7d0, 0x1127_6d0c_8bbe_180a, 0x1250_dc06_56b3_c091,
    0x1a90_e862_51be_0059, 0x1f1f_bd86_759b_3da2, 0x2d16_a9b3_0ad8_b6bb, 0x3499_2f2b_65a7_89a5, 0x534b_3645_dd34_4ab2, 0x6547_aeee_f562_cc81,
    0x6fad_2980_c277_4c90, 0x7168_dd78_1ca7_efb9, 0x7188_3e40_620a_567a, 0x731a_3917_1b56_8298, 0x8137_8347_8ebb_80e6, 0x8673_2016_6013_5e58,
    0x88de_f822_f75b_d744, 0x89ed_0b98_1f99_573c, 0x9a33_a94e_2820_9a2f, 0xb795_3a05_b189_dfc1, 0xb968_8048_2a17_f632, 0xc418_3d3c_bee2_8e8e,
    0xcad2_edef_5ece_a3ba, 0xcdaa_46da_629c_a631, 0xd2b1_69b8_2f67_ec5b, 0xdce0_85c0_7b94_14b6, 0xdd41_1d22_d78b_3625, 0xe4a9_f58e_3acf_cf7b,
    0xedb8_e662_37fc_38e6, 0xfb51_5ca9_5d69_4c18, 0xfd83_93c7_f4e0_e3da,
];
const BY_128: &[u64] = &[
    0xa41f_0b55_3a07_e79d, 0xffd9_788b_a9fe_c033,
];
/// Programs whose lists go by what is in the picture, and can pass that.
const BY_CONTENT: &[u64] = &[
    0x002e_93a6_cc2a_a355, 0x04e3_6794_ef6f_df63, 0x07c9_3bfb_77fe_cebb, 0x0e64_f14f_ae06_0d04, 0x0ea6_fac3_8d09_6770, 0x0f30_3afc_7d91_c03a,
    0x1963_cfb4_71a3_cf19, 0x4e81_6e1e_f600_ddcf, 0x559d_9f01_84e1_5fe3, 0x96cc_b14e_f981_fd85, 0xa7ea_75e2_653e_54d1, 0xb1eb_5db3_61c1_0621,
    0xc078_2359_1d4c_66c0, 0xdbdb_f362_9872_7135, 0xe6ac_855a_4cdd_b16d, 0xeb9a_057a_81d1_8c42,
];

/// How many parts a program's list may need for a picture so large (none: it is not known). Of every other program no list comes near a part's groups:
/// it runs as the engine says it, without a dispatch of ours in front and a wait for that (as in Tequila's classic renderer).
fn needed(hash: u64, picture: Option<[u32; 2]>) -> u32 {
    let has = |all: &[u64]| all.binary_search(&hash).is_ok();
    let pixels_each = match () {
        () if has(BY_32) => 32,
        () if has(BY_64) => 64,
        () if has(BY_128) => 128,
        () if has(BY_CONTENT) => return MOST,
        () => return 1,
    };
    let Some([width, height]) = picture.filter(|_| fits()) else { return MOST };
    let pixels = u64::from(width.next_multiple_of(16)) * u64::from(height.next_multiple_of(16));
    pixels.div_ceil(pixels_each).div_ceil(PART.into()).clamp(1, MOST.into()) as u32
}

/// `LARP_SPLIT_FIT=0`: every such list goes through all the parts, whatever the picture's size.
fn fits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_SPLIT_FIT").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// Programs of ours of which a group of the card can do two of the engine's, 2g and 2g + 1, each in a wave of its own, where the number of the first
/// group has the bit [`PAIRED`]. Without it such a group does one, and its second wave leaves at once. (NVIDIA's cards keep 24 groups in a part of
/// theirs with 48 places for waves: with one wave each, half of it is empty.)
///
/// Both FinalGather lists have four (checkerboard) or eight groups per 16x16 tile. The cutter rounds up,
/// so a list that appends individual groups (e.g. Gather_Classified_2) cannot opt in without a tail check.
const PAIRS: &[u64] = &[0x2dc3_64df_5d32_78b8, 0x940c_2635_dc13_12f4];
pub(super) const PAIRED: u32 = 1 << 31;

/// Whether compute program `hash` runs so: as `code` in use has groups of two of the engine's (the engine's own code does not).
/// `LARP_PAIRED_GROUPS=0`: it does not.
pub(super) fn paired(hash: Option<u64>, code: &[u8]) -> bool {
    may_pair(hash)
        && !std::env::var("LARP_PAIRED_GROUPS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
        && group(code) == Some([8, 8, 1])
}

pub(super) fn may_pair(hash: Option<u64>) -> bool {
    hash.is_some_and(|h| PAIRS.contains(&h))
}

/// The threads of a group of a compute program (`PSV0`, from its version 2 on).
fn group(code: &[u8]) -> Option<[u32; 3]> {
    let word = |at: usize| Some(u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?));
    let part = (0..word(28)? as usize).filter_map(|i| Some(word(32 + 4 * i)? as usize)).find(|&at| code.get(at..at + 4) == Some(b"PSV0"))? + 8;
    (word(part)? >= 48).then_some([word(part + 40)?, word(part + 44)?, word(part + 48)?])
}

/// The size of the picture that was shown last: width, then height in the lower half.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// The window shows a picture of this size.
pub(super) fn shows([width, height]: [u32; 2]) {
    SHOWN.store(u64::from(width) << 32 | u64::from(height), Relaxed);
}

/// The largest picture the engine can be drawing now.
fn picture() -> Option<[u32; 2]> {
    let shown = SHOWN.load(Relaxed);
    let whole = [(shown >> 32) as u32, shown as u32];
    (shown != 0).then(|| super::upscaler::draws_for(whole).map_or(whole, |(_, size)| size))
}

/// Whether the programs take the number of their first group.
pub(super) fn told(plan: &Plan) -> bool {
    plan.stages.iter().filter_map(|s| s.words.as_ref()).any(|w| w.from.iter().any(|(_, from)| *from == Source::FirstGroupX))
}

/// In how many parts a dispatch goes to the card. `across`: how many groups in a row, if that is known here.
pub(super) fn of(plan: &Plan, hash: Option<u64>, across: Option<u32>) -> u32 {
    match across {
        Some(n) if n <= PART => 1,
        _ if !told(plan) => 1,
        Some(n) => n.div_ceil(PART),
        None => hash.map_or(MOST, |hash| needed(hash, picture())),
    }
}

/// What cuts them.
pub(super) struct Parts {
    signature: ID3D12RootSignature,
    program: ID3D12PipelineState,
    pub(super) numbers: ID3D12Resource,
    next: AtomicU64,
}

impl Parts {
    pub(super) fn new(device: &ID3D12Device) -> Result<Parts, String> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: SLOT * SLOTS,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut numbers: Option<ID3D12Resource> = None;
        // SAFETY: plain creations; the program's root signature stands in it.
        unsafe {
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut numbers)
                .map_err(err("memory for the parts of dispatches"))?;
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE).map_err(err("the parts' root signature"))?;
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: CODE.as_ptr().cast(), BytecodeLength: CODE.len() },
                ..Default::default()
            };
            let program = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            Ok(Parts { signature, program: program.map_err(err("the program for the parts"))?, numbers: numbers.ok_or("no memory for the parts of dispatches")?, next: AtomicU64::new(0) })
        }
    }

    /// Records the cutting of the numbers at `from` (`pairs`: half as many groups, [`paired`]); where those of the first part lie in [`Self::numbers`]. The list's compute state is ours then.
    ///
    /// # Safety
    /// An open list; three numbers are at `from`, and what wrote them is waited for.
    pub(super) unsafe fn cut(&self, list: &ID3D12GraphicsCommandList7, from: u64, pairs: bool) -> u64 {
        let mut at = 0;
        // SAFETY: the caller's.
        unsafe { self.cut_all(list, &[(from, pairs)], |place| at = place) };
        at
    }

    /// The same for several dispatches at once ([`Row`]), with one wait behind them all: `places` is told where the numbers of each lie.
    ///
    /// # Safety
    /// As [`Self::cut`], for all of them.
    pub(super) unsafe fn cut_all(&self, list: &ID3D12GraphicsCommandList7, from: &[(u64, bool)], mut places: impl FnMut(u64)) {
        let wait = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
        };
        let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait } };
        // SAFETY: the caller's; objects that live as long as the renderer does.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.program);
            for &(from, pairs) in from {
                let at = self.next.fetch_add(1, Relaxed) % SLOTS * SLOT;
                list.SetComputeRootShaderResourceView(0, from);
                list.SetComputeRootUnorderedAccessView(1, self.numbers.GetGPUVirtualAddress() + at);
                list.SetComputeRoot32BitConstant(2, pairs.into(), 0);
                list.Dispatch(1, 1, 1);
                places(at);
            }
            list.Barrier(&[group]);
        }
    }

    /// Where the numbers of a part lie, the first one's being at `at`.
    pub(super) fn place(at: u64, part: u32) -> u64 {
        at + EACH * u64::from(part)
    }
}

/// The most dispatches of a row whose numbers are cut together.
pub(super) const TOGETHER: usize = 8;

/// `LARP_PC_ROWS_AT_ONCE=0`: the numbers of each dispatch are cut in front of it, behind all work before. So it is on other cards than NVIDIA's unless
/// asked for (`1`): on Radeon cards the lamps' traces stopped the card once when a wait was missing, and nobody has tried this there.
pub(super) fn at_once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("LARP_PC_ROWS_AT_ONCE").ok().map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => false,
        Some("1" | "on" | "true" | "yes") => true,
        _ => super::is_nvidia(),
    })
}

/// Dispatches one behind the other whose numbers of groups are cut, and between which the engine sets no wait: it has the card run them at once, as the
/// six traces of the lamps' shadows. To cut the numbers of the second is to wait for the first, though, and so on. As nothing waits between them, the
/// numbers of all were there before the first began. So they are cut in front of it, all together: which they are is known from the time before, by the
/// program a row begins with and how far from its numbers those of the others lie. That is only ever a guess, which costs a small dispatch if it is
/// wrong: what was cut counts for a dispatch only if its own numbers lie at that address and nothing was waited for since ([`Self::goes_on`]).
#[derive(Default)]
pub(super) struct Row {
    /// The list, and how many barriers had been set when its last dispatch was recorded.
    stands: (u64, u64),
    /// The program it began with, and the address of its numbers.
    first: (u64, u64),
    /// The addresses of the numbers that were cut, whether for pairs, and where they lie now.
    cut: Vec<(u64, bool, u64)>,
    /// What came so far, by how far its numbers lie from the first ones.
    came: Vec<(i64, bool)>,
    known: std::collections::HashMap<u64, Vec<(i64, bool)>>,
}

impl Row {
    /// Whether a dispatch goes on with the row: in the same list, and no barrier since. `stands` as in [`Self::stays`].
    pub(super) fn goes_on(&self, stands: (u64, u64)) -> bool {
        !self.came.is_empty() && self.stands == stands
    }

    /// The next one of the row has its numbers at `address`; where they lie if they were cut with the first one's.
    pub(super) fn next(&mut self, address: u64, pairs: bool) -> Option<u64> {
        if self.came.len() < TOGETHER {
            self.came.push((address.wrapping_sub(self.first.1) as i64, pairs));
        }
        self.cut.iter().find(|c| (c.0, c.1) == (address, pairs)).map(|c| c.2)
    }

    /// A row begins with this program. The addresses to cut with its own, which comes first.
    pub(super) fn begins(&mut self, hash: u64, address: u64, pairs: bool) -> Vec<(u64, bool)> {
        self.ends();
        self.first = (hash, address);
        self.came.push((0, pairs));
        let mut all = vec![(address, pairs)];
        let others = self.known.get(&hash).into_iter().flatten().map(|&(by, pairs)| (address.wrapping_add_signed(by), pairs));
        for one in others {
            if !all.contains(&one) {
                all.push(one);
            }
        }
        all
    }

    /// Nothing goes on with it.
    pub(super) fn ends(&mut self) {
        let mut came = std::mem::take(&mut self.came);
        self.cut.clear();
        if came.is_empty() {
            return;
        }
        came.remove(0);
        let known = self.known.entry(self.first.0).or_default();
        if *known != came {
            *known = came;
        }
    }

    /// These numbers were cut in front of its first dispatch, and lie at `at`.
    pub(super) fn was_cut(&mut self, (address, pairs): (u64, bool), at: u64) {
        self.cut.push((address, pairs, at));
    }

    /// A dispatch of it was recorded in list `stands.0`, which has had so many barriers of the engine's by now.
    pub(super) fn stays(&mut self, stands: (u64, u64)) {
        self.stands = stands;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_cut_together_from_the_second_time_on() {
        let mut row = Row::default();
        let go = |row: &mut Row, list: u64, first: u64| {
            assert!(!row.goes_on((list, 7)));
            let all = row.begins(1, first, false);
            all.iter().enumerate().for_each(|(i, &c)| row.was_cut(c, 100 + i as u64));
            row.stays((list, 7));
            assert!(row.goes_on((list, 7)));
            let next = [row.next(first + 0x20, false), row.next(first + 0x40, true)];
            (all.len(), next)
        };
        assert_eq!(go(&mut row, 1, 0x1000), (1, [None, None]));
        // (Wherever the numbers lie the next time.)
        assert_eq!(go(&mut row, 2, 0x5000), (3, [Some(101), Some(102)]));
        // Another kind of cut is not this one, and what lies elsewhere neither.
        assert_eq!(row.next(0x5020, true), None);
        assert_eq!(row.next(0x5060, false), None);
    }

    #[test]
    fn a_row_ends_with_a_barrier_and_with_its_list() {
        let mut row = Row::default();
        assert!(!row.goes_on((0, 0)));
        row.begins(1, 0x1000, false);
        row.stays((3, 9));
        assert!(row.goes_on((3, 9)));
        assert!(!row.goes_on((3, 10)));
        assert!(!row.goes_on((4, 9)));
        row.ends();
        assert!(!row.goes_on((3, 9)));
    }

    #[test]
    fn a_row_that_became_shorter_is_known_as_it_was_last() {
        let mut row = Row::default();
        row.begins(1, 0x1000, false);
        row.next(0x1020, false);
        row.next(0x1040, false);
        assert_eq!(row.begins(1, 0x1000, false).len(), 3);
        row.next(0x1020, false);
        assert_eq!(row.begins(2, 0x9000, true), [(0x9000, true)]);
        assert_eq!(row.begins(1, 0x1000, false), [(0x1000, false), (0x1020, false)]);
    }

    /// Numbers cut together are those cut one by one: more groups than one part has, none, a few, and for pairs.
    #[test]
    fn a_row_has_the_numbers_of_each_cut_alone() {
        use crate::render::testgpu::{Gpu, committed};
        let Some(gpu) = Gpu::get() else { return };
        let parts = Parts::new(&gpu.device).expect("what cuts");
        let given = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        let all = [([150_000u32, 1, 1], false), ([0, 1, 1], false), ([33, 1, 1], true), ([33, 1, 1], false)];
        for (i, (groups, _)) in all.iter().enumerate() {
            groups.iter().enumerate().for_each(|(n, v)| gpu.write_buffer(&given, 32 * i as u64 + 4 * n as u64, &v.to_le_bytes()));
        }
        // SAFETY: a live buffer.
        let va = unsafe { given.GetGPUVirtualAddress() };
        let from: Vec<_> = all.iter().enumerate().map(|(i, a)| (va + 32 * i as u64, a.1)).collect();
        let (mut together, mut alone) = (Vec::new(), Vec::new());
        // SAFETY: a list that runs to its end before what it uses goes.
        gpu.run(|l| unsafe {
            parts.cut_all(l, &from, |at| together.push(at));
            alone.extend(from.iter().map(|&(from, pairs)| parts.cut(l, from, pairs)));
        });
        let cut = |at: &u64| gpu.read_buffer(&parts.numbers, *at, EACH * u64::from(MOST)).as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect::<Vec<_>>();
        let [together, alone] = [together, alone].map(|all| all.iter().map(cut).collect::<Vec<_>>());
        assert_eq!(together, alone);
        assert_eq!(together[0][..9], [PART, 1, 1, PART, 1, 1, 150_000 - 2 * PART, 1, 1]);
        assert_eq!([together[1][0], together[2][0], together[3][0]], [0, 17, 33]);
    }

    #[test]
    fn a_row_has_an_end() {
        let mut row = Row::default();
        row.begins(1, 0, false);
        (1..40).for_each(|i| _ = row.next(i * 0x20, false));
        assert_eq!(row.begins(1, 0, false).len(), TOGETHER);
    }

    #[test]
    fn only_complete_gather_tiles_can_pair() {
        // Use the embedded gather as an 8x8 fixture. Change only NumThreadsY
        // in a copy to model the original 8x4 program in the pack.
        let native = include_bytes!("../../shaders/native_overrides/2dc364df5d3278b8.compute.dxil");
        let mut original = native.to_vec();
        let psv = original.windows(4).position(|s| s == b"PSV0").unwrap();
        original[psv + 52..psv + 56].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(group(native), Some([8, 8, 1]));
        assert_eq!(group(&original), Some([8, 4, 1]));

        for hash in [0x2dc3_64df_5d32_78b8, 0x940c_2635_dc13_12f4] {
            assert!(may_pair(Some(hash)));
            assert!(BY_32.binary_search(&hash).is_ok());
            assert_eq!(needed(hash, Some([3840, 2160])), 4);
            assert_eq!(needed(hash, None), MOST);
            assert!(!paired(Some(hash), &original));
        }
        assert_eq!(paired(Some(0x940c_2635_dc13_12f4), native), paired(Some(0x2dc3_64df_5d32_78b8), native));
        let classified = 0x8bbc_bda6_008e_aa37;
        assert!(!may_pair(Some(classified)));
        assert!(!paired(Some(classified), native));
        assert_eq!(needed(classified, None), 1);
    }

    #[test]
    fn paired_parts_cover_both_gather_layouts_once() {
        for per_tile in [4u32, 8] {
            for tiles in [0, 1, 2 * PART / per_tile, 2 * PART / per_tile + 1, 240 * 135, 320 * 135] {
                let groups = tiles * per_tile;
                let hosts = groups.div_ceil(2);
                let mut next = 0;
                for part in 0..groups.div_ceil(PART).div_ceil(2) {
                    let base = (part * PART) | PAIRED;
                    for x in 0..(hosts - part * PART).min(PART) {
                        for wave in 0..2 {
                            let group = ((x + (base & !PAIRED)) << (base >> 31)) + wave;
                            assert_eq!(group, next);
                            assert!(group / per_tile < tiles);
                            next += 1;
                        }
                    }
                }
                assert_eq!(next, groups);
            }
        }
    }

    #[test]
    fn a_list_gets_the_parts_its_picture_fills() {
        for all in [BY_32, BY_64, BY_128, BY_CONTENT] {
            assert!(all.is_sorted());
        }
        assert_eq!([BY_32, BY_64, BY_128].map(<[_]>::len).iter().sum::<usize>(), 52);
        // The reflections' rays, a list of tiles, shadows at half the rate; one that goes by what is in the picture; particles.
        let parts = |size| [0x6d7f_e774_5ab9_c6d8, 0x03e3_e267_83a5_799b, 0xffd9_788b_a9fe_c033, 0x559d_9f01_84e1_5fe3, 0x6608_1415_3af4_3185].map(|h| needed(h, size));
        assert_eq!(parts(Some([1920, 1080])), [1, 1, 1, MOST, 1]);
        assert_eq!(parts(Some([2560, 1440])), [2, 1, 1, MOST, 1]);
        assert_eq!(parts(Some([3840, 2160])), [4, 2, 1, MOST, 1]);
        assert_eq!(parts(Some([5120, 2160])), [6, 3, 2, MOST, 1]);
        assert_eq!(parts(None), [MOST, MOST, MOST, MOST, 1]);
    }
}
