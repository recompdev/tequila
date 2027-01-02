//! The pipelines the game creates. What it describes one with is there only for the call, so it is written down then ([`of_stream`], [`of_compute`]),
//! and read again when the game draws with it ([`pipeline`], [`super::programs`]). Lists of all it was ever seen to create ([`pipelines`]) are for
//! the step that compiles them before play ([`super::ahead`]), and for tests.
//!
//! The file, all numbers little endian: `VICPSOS1`, then each pipeline behind its length (u32): the number of its programs (u8), for each
//! the stage (u8, [`STAGES`]) and the hash (u64); one byte that says how the engine passed it; then the parts of its description, each a
//! type (u32, the numbers of a pipeline state stream of D3D12), a length (u32) and its bytes as the engine passed them, without the
//! type in front and with the padding behind. Only the vertex layout is written out, because the engine's has pointers: the number of
//! elements (u32), for each the name behind its length and six words.
//!
//! The engine creates 84,000 pipelines at a start, one after the other on threads its loading stands behind, and names 170,000 programs for them, of
//! which 19,000 are different ones. So the sum of a program is kept ([`known`]), and the words are written where they stay. `LARP_PC_CREATED_CACHE=0`:
//! every program is summed each time, and every part written apart, as before.
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, PoisonError, RwLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::desc::{Graphics, Input, Pipeline, Stage};
use super::fast::Map;

/// The list of this PC (another one: `TEQUILA_TEST_LIST=<file>`).
#[cfg(test)]
pub(crate) fn real() -> std::path::PathBuf {
    std::env::var_os("TEQUILA_TEST_LIST").map_or_else(|| r"WORK\Larp\cache-native\pipelines\created-pipelines.bin".into(), Into::into)
}

pub(super) const TAG: &[u8; 8] = b"VICPSOS1";
/// The stages by their number in the file. The engine has no pipeline with one of the four between.
const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];
const COMPUTE: u8 = 5;

/// The program a stage's number and the pack's name for it.
pub(super) fn stage(number: u8) -> Option<Stage> {
    Some(match *STAGES.get(usize::from(number))? {
        "vertex" => Stage::Vertex,
        "pixel" => Stage::Pixel,
        "compute" => Stage::Compute,
        "mesh" => Stage::Mesh,
        _ => return None,
    })
}

/// Is shown each program of a pipeline that is written down: its stage's number, its hash and its code as the engine has it.
pub(super) type See<'a> = &'a mut dyn FnMut(u8, u64, &[u8]);

/// What a program is called: a sum of all its bytes as the engine has them.
pub(super) fn hash(code: &[u8]) -> u64 {
    u64::from_be_bytes(*blake3::hash(code).as_bytes().first_chunk().expect("thirty-two are more"))
}

/// `LARP_PC_CREATED_CACHE=0`: nothing is kept, and lists and words take their room bit by bit.
fn keeps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_CREATED_CACHE"))
}

/// A program by its bytes. It is made of all of them anew each time and says nothing of where they lie, so none can be out of date: other code in the
/// place of the old has another key. (Two programs with one key would be as long as each other and alike in 256 bits, which is less likely by far than two
/// with one [`hash`], of 64.)
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    /// Of all bytes ([`quick`]).
    sum: [u64; 2],
    /// The compiler's own digest, which a container has behind its four letters. No two of the game's programs share one.
    digest: [u8; 16],
    len: usize,
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.sum[0]);
    }
}

/// So many sums are kept at the most. The game's 19,000 take 1.6 MB.
const KEPT: usize = 1 << 16;
type Known = RwLock<Map<Key, u64>>;

/// [`hash`], out of `known` if these very bytes were summed before.
///
/// The code is read in any case, but that takes a sixth of the time BLAKE3 does. (After the in-memory index of EngineHook's cache, which finds what is
/// known behind a lock for reading, by 128 bits of the contents.)
fn known(known: &Known, code: &[u8]) -> u64 {
    let Some(digest) = code.get(4..20).and_then(|d| d.try_into().ok()) else { return hash(code) };
    if !std::arch::is_x86_feature_detected!("aes") {
        return hash(code);
    }
    // SAFETY: the processor has it.
    let key = Key { sum: unsafe { quick(code) }, digest, len: code.len() };
    let found = known.read().unwrap_or_else(PoisonError::into_inner).get(&key).copied();
    found.unwrap_or_else(|| {
        let hash = hash(code);
        let mut all = known.write().unwrap_or_else(PoisonError::into_inner);
        if all.len() < KEPT {
            all.insert(key, hash);
        }
        hash
    })
}

/// 128 bits of all of `bytes` and their number: two rounds of AES for each sixteen of them, in four rows. Only ever compared with others of this run.
#[target_feature(enable = "aes")]
fn quick(bytes: &[u8]) -> [u64; 2] {
    use std::arch::x86_64::{__m128i, _mm_aesenc_si128, _mm_cvtsi128_si64, _mm_set_epi64x, _mm_unpackhi_epi64};
    let word = |b: &[u8; 16]| {
        let all = u128::from_le_bytes(*b);
        _mm_set_epi64x((all >> 64) as i64, all as i64)
    };
    let seed = _mm_set_epi64x(0x1319_8a2e_0370_7344, 0x243f_6a88_85a3_08d3);
    let twice = |row: __m128i, with: __m128i| _mm_aesenc_si128(_mm_aesenc_si128(row, with), seed);
    let first = |n| twice(seed, _mm_set_epi64x(n, bytes.len() as i64));
    let mut rows = [first(1), first(2), first(3), first(4)];
    let (blocks, rest) = bytes.as_chunks::<64>();
    let mut last = [0; 64];
    last[..rest.len()].copy_from_slice(rest);
    for block in blocks.iter().chain([&last]) {
        for (row, b) in rows.iter_mut().zip(block.as_chunks::<16>().0) {
            *row = twice(*row, word(b));
        }
    }
    let [a, b, c, d] = rows;
    let all = twice(twice(twice(twice(a, b), c), d), seed);
    [_mm_cvtsi128_si64(all) as u64, _mm_cvtsi128_si64(_mm_unpackhi_epi64(all, all)) as u64]
}

/// Writes down the program that `at` names by its address and length, if there is one.
///
/// # Safety
/// `at` can be read for 16 bytes, and what they name as well.
unsafe fn program(words: &mut Vec<u8>, stage: u8, at: *const u8, see: See<'_>, keeps: Option<&Known>) {
    // SAFETY: the caller's.
    let code = unsafe {
        let [address, bytes] = at.cast::<[usize; 2]>().read_unaligned();
        if address == 0 || bytes == 0 {
            return;
        }
        std::slice::from_raw_parts(address as *const u8, bytes)
    };
    let hash = keeps.map_or_else(|| hash(code), |all| known(all, code));
    see(stage, hash, code);
    words[0] += 1;
    words.push(stage);
    words.extend(hash.to_le_bytes());
}

/// The sums of this run's programs, if they are kept.
fn sums() -> Option<&'static Known> {
    static ALL: Known = RwLock::new(Map::with_hasher(BuildHasherDefault::new()));
    keeps().then_some(&ALL)
}

/// `D3D12_COMPUTE_PIPELINE_STATE_DESC`, written down.
///
/// # Safety
/// `desc` is one, and what it names can be read.
pub(super) unsafe fn of_compute(desc: *const u8, see: See<'_>) -> Vec<u8> {
    // SAFETY: the caller's.
    unsafe { compute_with(desc, see, sums()) }
}

/// # Safety
/// As [`of_compute`].
unsafe fn compute_with(desc: *const u8, see: See<'_>, keeps: Option<&Known>) -> Vec<u8> {
    let mut words = vec![0];
    // SAFETY: the caller's; the program stands behind the root signature.
    unsafe { program(&mut words, COMPUTE, desc.add(8), see, keeps) };
    words.push(0);
    words
}

/// The length of a part of a stream with its type, and the number of the stage if it is a program. (Two stages have other numbers than on the PC.
/// Parts of the console's own do not come.)
fn part_of(kind: u32) -> Option<(usize, Option<u8>)> {
    let stage = |number| Some((24, Some(number)));
    match kind {
        1 => stage(0),
        2 => stage(1),
        3 => stage(2),
        4 => stage(3),
        5 => stage(4),
        6 => stage(COMPUTE),
        23 => stage(6),
        24 => stage(7),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        0 | 17 => Some((16, None)),
        12 | 19 => Some((24, None)),
        22 => Some((32, None)),
        7 | 15 => Some((40, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        21 => Some((64, None)),
        8 => Some((336, None)),
        _ => None,
    }
}

const VERTICES: u32 = D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT.0 as u32;

/// A pipeline that is described part by part, `bytes` of them from `stream` on, written down: its programs and what its fixed functions do.
///
/// # Safety
/// They can be read, and what they name as well.
pub(super) unsafe fn of_stream(stream: *const u8, bytes: usize, see: See<'_>) -> Vec<u8> {
    // SAFETY: the caller's.
    unsafe { stream_with(stream, bytes, see, sums()) }
}

/// # Safety
/// As [`of_stream`].
unsafe fn stream_with(stream: *const u8, bytes: usize, see: See<'_>, keeps: Option<&Known>) -> Vec<u8> {
    const TWO_SIDED: u32 = D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1.0 as u32;
    /// The programs of the game's pipelines take 19 bytes at the most, the state 825 and mostly some 640.
    const ROOM: (usize, usize) = (32, 1024);
    let (mut words, mut state) = if keeps.is_some() { (Vec::with_capacity(ROOM.0), Vec::with_capacity(ROOM.1)) } else { (Vec::new(), Vec::new()) };
    words.push(0);
    let mut at = 0;
    while at + 8 <= bytes {
        // SAFETY: the caller's: whole parts, one behind the other.
        unsafe {
            let part = stream.add(at);
            let kind = part.cast::<u32>().read_unaligned();
            let Some((size, stage)) = part_of(kind).filter(|p| at + p.0 <= bytes) else {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::warn!("PC renderer: a pipeline is described with a part of type {kind}, from which on nobody can read it (said once)"));
                break;
            };
            at += size;
            if let Some(stage) = stage {
                program(&mut words, stage, part.add(8), see, keeps);
                continue;
            }
            let there = match kind {
                VERTICES => !part.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned().pInputElementDescs.is_null(),
                8..=17 | TWO_SIDED => true,
                // (The root signature, which is ours, and what has no bearing on what is drawn.)
                _ => false,
            };
            if !there {
                continue;
            }
            state.extend(kind.to_le_bytes());
            if keeps.is_some() {
                // (Its length is known when it is written.)
                state.extend([0; 4]);
                let from = state.len();
                data(&mut state, kind, part, size);
                let len = (state.len() - from) as u32;
                state[from - 4..from].copy_from_slice(&len.to_le_bytes());
            } else {
                let mut apart = Vec::new();
                data(&mut apart, kind, part, size);
                state.extend((apart.len() as u32).to_le_bytes());
                state.extend(apart);
            }
        }
    }
    if keeps.is_some() {
        words.reserve_exact(1 + state.len());
    }
    words.push(1);
    words.extend(state);
    words
}

/// Writes what a part says behind `out`.
///
/// # Safety
/// `part` is one of type `kind` and `size` bytes, and what it names can be read.
unsafe fn data(out: &mut Vec<u8>, kind: u32, part: *const u8, size: usize) {
    // SAFETY: the caller's.
    unsafe {
        if kind != VERTICES {
            out.extend(std::slice::from_raw_parts(part.add(4), size - 4));
            return;
        }
        let layout = part.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
        out.extend(layout.NumElements.to_le_bytes());
        for e in std::slice::from_raw_parts(layout.pInputElementDescs, layout.NumElements as usize) {
            let name = e.SemanticName.as_bytes();
            out.extend((name.len() as u32).to_le_bytes());
            out.extend(name);
            let fields = [e.SemanticIndex, e.Format.0 as u32, e.InputSlot, e.AlignedByteOffset, e.InputSlotClass.0 as u32, e.InstanceDataStepRate];
            fields.iter().for_each(|f| out.extend(f.to_le_bytes()));
        }
    }
}

/// D3D12's state where the engine says nothing: what a part left out of a stream stands for.
pub(crate) fn plain() -> Graphics {
    let target = D3D12_RENDER_TARGET_BLEND_DESC {
        SrcBlend: D3D12_BLEND_ONE,
        DestBlend: D3D12_BLEND_ZERO,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ONE,
        DestBlendAlpha: D3D12_BLEND_ZERO,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        LogicOp: D3D12_LOGIC_OP_NOOP,
        RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
        ..Default::default()
    };
    let keep = D3D12_DEPTH_STENCILOP_DESC { StencilFailOp: D3D12_STENCIL_OP_KEEP, StencilDepthFailOp: D3D12_STENCIL_OP_KEEP, StencilPassOp: D3D12_STENCIL_OP_KEEP, StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS };
    Graphics {
        blend: D3D12_BLEND_DESC { RenderTarget: [target; 8], ..Default::default() },
        sample_mask: u32::MAX,
        rasterizer: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_BACK, DepthClipEnable: true.into(), ..Default::default() },
        depth: D3D12_DEPTH_STENCIL_DESC1 {
            DepthEnable: true.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
            DepthFunc: D3D12_COMPARISON_FUNC_LESS,
            StencilReadMask: 0xff,
            StencilWriteMask: 0xff,
            FrontFace: keep,
            BackFace: keep,
            ..Default::default()
        },
        inputs: Vec::new(),
        strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
        topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_UNDEFINED.0,
        targets: D3D12_RT_FORMAT_ARRAY::default(),
        depth_format: DXGI_FORMAT_UNKNOWN,
        samples: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
    }
}

/// Every pipeline of the list at `path`. (The last one may have been cut short by the end of the run that wrote it: then it is left out.)
pub(crate) fn pipelines(path: &Path) -> Result<Vec<Pipeline>, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    list(&data).map(|l| l.0)
}

/// What the engine created on Tequila's own drives and the list beside the pack does not have: mostly programs that list knows, with another state
/// (depth test, blending, targets), which the engine creates in the middle of play and draws with at once. Each takes the driver 80 to 500 ms there. In
/// the form of the list. (Written by the test `what_was_created_is_written_down_for_others`.)
pub(super) const MET: &[u8] = include_bytes!("../met.bin");

pub(super) fn met() -> &'static [Pipeline] {
    static ALL: OnceLock<Vec<Pipeline>> = OnceLock::new();
    ALL.get_or_init(|| match list(MET) {
        Ok((all, _)) => all,
        Err(why) => {
            tracing::warn!(why, "PC renderer: the pipelines met on other drives");
            Vec::new()
        }
    })
}

/// One startup snapshot for pc-met and pc-ahead. The writer still checks and repairs its own growing file separately.
pub(super) struct List {
    pub path: PathBuf,
    read: OnceLock<Result<Vec<Pipeline>, String>>,
}

impl List {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, read: OnceLock::new() }
    }

    pub(super) fn get(&self) -> Result<&[Pipeline], String> {
        self.read.get_or_init(|| pipelines(&self.path)).as_deref().map_err(Clone::clone)
    }
}

/// The pipelines of a list, and how many of its bytes are whole.
pub(super) fn list(data: &[u8]) -> Result<(Vec<Pipeline>, usize), String> {
    list_with(data, keeps())
}

/// `counted`: room for all of them is made first. (A list of 100,000 is moved fifteen times otherwise, as it grows.)
fn list_with(data: &[u8], counted: bool) -> Result<(Vec<Pipeline>, usize), String> {
    /// A file that is none of ours may seem to have any number of them.
    const MOST: usize = 1 << 18;
    let mut r = Reader(data.strip_prefix(TAG).ok_or("not a list of pipelines")?);
    let (mut out, mut whole) = (Vec::new(), TAG.len());
    if counted {
        let mut r = Reader(r.0);
        let records = std::iter::from_fn(|| r.word().and_then(|len| r.take(len as usize)).ok()).take(MOST).count();
        // (No room at once: then as it comes.)
        let _ = out.try_reserve_exact(records);
    }
    while !r.0.is_empty() {
        let Ok(record) = r.word().and_then(|len| r.take(len as usize)) else { break };
        out.push(pipeline(record).map_err(|e| format!("pipeline {}: {e}", out.len()))?);
        whole += 4 + record.len();
    }
    Ok((out, whole))
}

/// The records of a list ([`pipeline`] reads one) and where each begins, as far as they are whole.
pub(super) fn records(data: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let mut r = Reader(data.strip_prefix(TAG).unwrap_or_default());
    std::iter::from_fn(move || {
        let words = r.word().and_then(|len| r.take(len as usize)).ok()?;
        Some((data.len() - r.0.len() - words.len(), words))
    })
}

/// The pipeline one of the list's records describes (what stands behind its length).
pub(crate) fn pipeline(record: &[u8]) -> Result<Pipeline, String> {
    let mut r = Reader(record);
    let mut p = Pipeline { compute: None, mesh: None, vertex: None, pixel: None, graphics: None, form: 0 };
    for _ in 0..r.take(1)?[0] {
        let stage = usize::from(r.take(1)?[0]);
        let hash = u64::from_le_bytes(r.take(8)?.try_into().expect("eight bytes"));
        let place = match STAGES.get(stage) {
            Some(&"vertex") => &mut p.vertex,
            Some(&"pixel") => &mut p.pixel,
            Some(&"compute") => &mut p.compute,
            Some(&"mesh") => &mut p.mesh,
            other => return Err(format!("a program of stage {stage} ({other:?})")),
        };
        if place.replace(hash).is_some() {
            return Err(format!("two programs of stage {stage}"));
        }
    }
    let _passed_as = r.take(1)?;
    let mut g = plain();
    while !r.0.is_empty() {
        let (kind, len) = (r.word()? as i32, r.word()? as usize);
        let part = r.take(len)?;
        match D3D12_PIPELINE_STATE_SUBOBJECT_TYPE(kind) {
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND => g.blend = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK => g.sample_mask = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER => g.rasterizer = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL => {
                let d: D3D12_DEPTH_STENCIL_DESC = value(part)?;
                g.depth = D3D12_DEPTH_STENCIL_DESC1 {
                    DepthEnable: d.DepthEnable,
                    DepthWriteMask: d.DepthWriteMask,
                    DepthFunc: d.DepthFunc,
                    StencilEnable: d.StencilEnable,
                    StencilReadMask: d.StencilReadMask,
                    StencilWriteMask: d.StencilWriteMask,
                    FrontFace: d.FrontFace,
                    BackFace: d.BackFace,
                    DepthBoundsTestEnable: false.into(),
                };
            }
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1 => g.depth = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT => g.inputs = inputs(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_IB_STRIP_CUT_VALUE => g.strip_cut = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY => g.topology = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS => g.targets = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT => g.depth_format = value(part)?,
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC => g.samples = value(part)?,
            other => return Err(format!("a part of type {}", other.0)),
        }
    }
    p.graphics = p.compute.is_none().then_some(g);
    super::cables::settle(&mut p);
    Ok(p)
}

fn inputs(part: &[u8]) -> Result<Vec<Input>, String> {
    let mut r = Reader(part);
    let n = r.word()?;
    (0..n)
        .map(|_| {
            let len = r.word()? as usize;
            let mut name = r.take(len)?.to_vec();
            name.retain(|&c| c != 0);
            name.push(0);
            Ok(Input { name, index: r.word()?, format: DXGI_FORMAT(r.word()? as i32), slot: r.word()?, offset: r.word()?, per_instance: r.word()? != 0, step: r.word()? })
        })
        .collect()
}

/// One of D3D12's plain descriptions from its bytes.
///
/// (Only called for descriptions of whole numbers, for which every byte pattern is a value.)
fn value<T: Copy>(part: &[u8]) -> Result<T, String> {
    if part.len() < size_of::<T>() || part.len() > size_of::<T>().next_multiple_of(8) + 4 {
        return Err(format!("{} bytes for a part of {}", part.len(), size_of::<T>()));
    }
    // SAFETY: enough bytes; whole numbers (and floats) all the way down.
    Ok(unsafe { part.as_ptr().cast::<T>().read_unaligned() })
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("it ends too early")?;
        self.0 = rest;
        Ok(head)
    }

    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
}

#[test]
fn a_list_cut_short_is_read_as_far_as_it_is_whole() {
    let mut file = TAG.to_vec();
    for hash in [7u64, 8] {
        let mut record = vec![1, 5];
        record.extend(hash.to_le_bytes());
        record.push(0);
        file.extend((record.len() as u32).to_le_bytes());
        file.extend(record);
    }
    let folder = super::compiled::tests::folder("list");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("list.bin");
    for (cut, whole) in [(0, vec![7, 8]), (1, vec![7]), (11, vec![7]), (14, vec![7]), (15, vec![7]), (30, vec![])] {
        std::fs::write(&path, &file[..file.len() - cut]).unwrap();
        let read: Vec<u64> = pipelines(&path).unwrap().iter().filter_map(|p| p.compute).collect();
        assert_eq!(read, whole, "{cut} bytes short");
    }
    std::fs::write(&path, b"something else").unwrap();
    assert!(pipelines(&path).is_err());
}

#[test]
fn a_listed_pipeline_is_read_as_the_engine_described_it() {
    let part = |out: &mut Vec<u8>, kind: i32, bytes: &[u8]| {
        out.extend(kind.to_le_bytes());
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    };
    let words = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let mut record = vec![2, 0];
    record.extend(0x1234u64.to_le_bytes());
    record.push(1);
    record.extend(0x99u64.to_le_bytes());
    record.push(1);
    part(&mut record, 14, &words(&[19]));
    part(&mut record, 15, &words(&[28, 24, 0, 0, 0, 0, 0, 0, 2]));
    part(&mut record, 21, &words(&[1, 0, 7, 0, 0xffff, 1, 1, 1, 8, 1, 1, 1, 8, 1, 0]));
    let mut layout = words(&[1, 9]);
    layout.extend(b"TEXCOORD\0");
    layout.extend(words(&[3, 16, 2, 12, 0, 0]));
    part(&mut record, 12, &layout);
    let p = pipeline(&record).unwrap();
    let g = p.graphics.as_ref().unwrap();
    assert_eq!((p.vertex, p.pixel, p.mesh, p.compute), (Some(0x1234), Some(0x99), None, None));
    assert_eq!((g.topology, g.targets.NumRenderTargets, g.targets.RTFormats[1]), (super::desc::TOPOLOGY_RECTANGLES, 2, DXGI_FORMAT_R10G10B10A2_UNORM));
    assert_eq!((g.depth.DepthFunc, g.depth.DepthBoundsTestEnable.as_bool(), g.depth.StencilReadMask), (D3D12_COMPARISON_FUNC_GREATER_EQUAL, true, 0xff));
    assert_eq!(g.inputs, [Input { name: b"TEXCOORD\0".to_vec(), index: 3, format: DXGI_FORMAT_R32G32_FLOAT, slot: 2, offset: 12, per_instance: false, step: 0 }]);
    for n in 0..record.len() {
        // (Cut between two parts it is a shorter description; cut anywhere else it is refused. Never a panic.)
        let _ = pipeline(&record[..n]);
    }
    part(&mut record, 77, &[]);
    assert!(pipeline(&record).err().unwrap().contains("type 77"));
}

/// Whether two lists come to the same pipelines for the renderer, by the names under which it keeps what the driver made of them: `TEQUILA_TEST_LISTS=<all>;<some>`,
/// where the first has to have every pipeline of the second.
#[test]
#[ignore = "needs two lists"]
fn one_list_has_all_of_another() {
    let lists = std::env::var("TEQUILA_TEST_LISTS").expect("TEQUILA_TEST_LISTS");
    let (all, some) = lists.split_once(';').expect("two files");
    let names = |path: &str| pipelines(Path::new(path)).unwrap().iter().map(|p| super::ahead::name_of(p, false)).collect::<std::collections::HashSet<_>>();
    let (all, some) = (names(all), names(some));
    let without = some.difference(&all).count();
    println!("{} and {}: {without} of the second are not in the first", all.len(), some.len());
    assert_eq!(without, 0);
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::ahead::name_of;
    use super::super::pack::Pack;
    use super::*;

    #[test]
    fn what_other_drives_met_is_whole_and_there_once() {
        let (all, whole) = list(MET).unwrap();
        assert_eq!(whole, MET.len());
        let names: HashSet<_> = all.iter().map(|p| name_of(p, false)).collect();
        assert_eq!((names.len(), met().len()), (all.len(), all.len()));
        assert!(all.len() > 80 && all.iter().all(|p| p.form == 0));
    }

    /// `TEQUILA_TEST_KEPT`: folders of runs with `;` between, `TEQUILA_TEST_PACK`: the pack with its list. What they created, the list does not have and the
    /// pack has the programs of goes into the file, with what stands there already.
    #[test]
    #[ignore = "writes a file of the source, from the lists runs of the game kept"]
    fn what_was_created_is_written_down_for_others() {
        let real = super::super::pack::tests::real();
        let pack = Pack::open(&real).unwrap();
        let known: HashSet<_> = pipelines(&real.with_extension("pipelines")).unwrap().iter().map(|p| name_of(p, false)).collect();
        let (mut out, mut seen) = (TAG.to_vec(), HashSet::new());
        let folders = std::env::var("TEQUILA_TEST_KEPT").expect("folders of runs");
        let files = folders.split(';').map(|f| std::fs::read(Path::new(f).join(super::super::met::PIPELINES)).unwrap_or_default());
        for have in std::iter::once(MET.to_vec()).chain(files) {
            let mut r = Reader(have.strip_prefix(TAG).unwrap_or_default());
            let (mut met, mut new) = (0, 0);
            while !r.0.is_empty() {
                let Ok(record) = r.word().and_then(|len| r.take(len as usize)) else { break };
                let Ok(of) = pipeline(record) else { continue };
                met += 1;
                let programs = [(of.compute, Stage::Compute), (of.mesh, Stage::Mesh), (of.vertex, Stage::Vertex), (of.pixel, Stage::Pixel)];
                let there = programs.into_iter().all(|(hash, stage)| hash.is_none_or(|hash| pack.has(hash, stage)));
                if there && !known.contains(&name_of(&of, false)) && seen.insert(name_of(&of, false)) {
                    new += 1;
                    out.extend((record.len() as u32).to_le_bytes());
                    out.extend(record);
                }
            }
            println!("{met} in a list, {new} of them new");
        }
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/met.bin"), &out).unwrap();
        println!("{} pipelines, {} bytes", seen.len(), out.len());
    }

    /// A container as the compiler makes them: its four letters, its digest, then the rest.
    fn container(digest: u8, rest: usize) -> Vec<u8> {
        [&b"DXBC"[..], &[digest; 16], &(0..rest).map(|n| n as u8).collect::<Vec<_>>()].concat()
    }

    #[test]
    fn a_sum_that_is_kept_is_that_of_the_very_bytes() {
        let all = Known::default();
        let count = || all.read().unwrap().len();
        let mut code = container(7, 300);
        assert_eq!((known(&all, &code), known(&all, &code), count()), (hash(&code), hash(&code), 1));
        assert_eq!((known(&all, &code.clone()), count()), (hash(&code), 1), "the same elsewhere");
        // Other code in the same place, with the old digest or another, is never taken for what was there.
        for at in 0..code.len() {
            code[at] ^= 0x10;
            assert_eq!(known(&all, &code), hash(&code), "byte {at}");
            code[at] ^= 0x10;
        }
        assert_eq!(count(), 1 + code.len());
        // Two changes a row of the sum apart, and code that ends sooner or in noughts.
        for at in 20..code.len() - 64 {
            code[at] ^= 1;
            code[at + 64] ^= 1;
            assert_eq!(known(&all, &code), hash(&code));
            code[at] ^= 1;
            code[at + 64] ^= 1;
        }
        let noughts = [container(7, 0), vec![0; 200]].concat();
        for len in 0..noughts.len() {
            assert_eq!(known(&all, &noughts[..len]), hash(&noughts[..len]), "{len} bytes");
            assert_eq!(known(&all, &code[..len]), hash(&code[..len]), "{len} bytes");
        }
        assert_eq!(known(&all, &code), hash(&code));
    }

    #[test]
    fn a_full_table_of_sums_takes_no_more_and_still_answers_right() {
        let all = Known::default();
        let key = |n: usize| Key { sum: [n as u64, 0], digest: [0; 16], len: n };
        all.write().unwrap().extend((0..KEPT).map(|n| (key(n), 0)));
        let code = container(1, 99);
        assert_eq!((known(&all, &code), known(&all, &code)), (hash(&code), hash(&code)));
        assert_eq!(all.read().unwrap().len(), KEPT);
    }

    /// What was written down, and which programs were shown.
    type Told = (Vec<u8>, Vec<(u8, u64, Vec<u8>)>);

    fn told(stream: &[u64], keeps: Option<&Known>) -> Told {
        let mut shown = Vec::new();
        // SAFETY: a stream as the engine makes them; what it names outlives the call.
        let words = unsafe { stream_with(stream.as_ptr().cast(), 8 * stream.len(), &mut |stage, hash, code| shown.push((stage, hash, code.to_vec())), keeps) };
        (words, shown)
    }

    #[test]
    fn a_pipeline_is_written_down_the_same_with_sums_kept_and_without() {
        use windows::core::s;
        let (vertex, pixel) = (container(1, 700), container(2, 40));
        let element = |name, index| D3D12_INPUT_ELEMENT_DESC { SemanticName: name, SemanticIndex: index, Format: DXGI_FORMAT_R32G32_FLOAT, InputSlot: 2, AlignedByteOffset: 12, ..Default::default() };
        let layout = [element(s!("TEXCOORD"), 3), element(s!(""), 0), element(s!("POSITION"), 1)];
        let program = |kind, code: &[u8]| vec![kind, code.as_ptr() as u64, code.len() as u64];
        let (blend, targets) = ([vec![8], (1..42).collect()].concat(), vec![15 | 28 << 32, 24, 0, 0, 2 << 32]);
        // The root signature, a program behind other parts, a layout, one of nothing, one without elements, a program of nothing.
        let whole = [
            vec![0, 0x1234], program(1, &vertex), vec![14 | 19 << 32], blend, vec![12, &raw const layout as u64, 3], targets, vec![12, 0, 0],
            vec![12, &raw const layout as u64, 0], program(2, &pixel), vec![4, 0, 0], vec![20, 13],
        ].concat();
        let all = Known::default();
        for stream in [&whole[..], &whole[..7], &whole[..2], &[], &[&whole[..6], &[99, 1, 2]].concat()] {
            let before = told(stream, None);
            for _ in 0..2 {
                assert_eq!(told(stream, Some(&all)), before);
            }
        }
        let (words, shown) = told(&whole, Some(&all));
        assert_eq!(shown, [(0, hash(&vertex), vertex.clone()), (1, hash(&pixel), pixel.clone())]);
        let p = pipeline(&words).unwrap();
        assert_eq!((p.vertex, p.pixel, p.graphics.unwrap().targets.NumRenderTargets), (Some(hash(&vertex)), Some(hash(&pixel)), 2));
        // (The root signature, then the program.)
        let plain = [0x1234, pixel.as_ptr() as u64, pixel.len() as u64];
        // SAFETY: a description as the engine makes them.
        let [before, after] = [None, Some(&all)].map(|keeps| unsafe { compute_with(plain.as_ptr().cast(), &mut |_, _, _| (), keeps) });
        assert_eq!((pipeline(&after).unwrap().compute, before), (Some(hash(&pixel)), after));
    }

    #[test]
    fn a_list_reads_the_same_when_it_is_counted_first() {
        let names = |data: &[u8], counted| list_with(data, counted).map(|(all, whole)| (all.iter().map(|p| name_of(p, false)).collect::<Vec<_>>(), whole));
        for cut in [0, 1, 3, 4, 5, 700, MET.len() - 8] {
            assert_eq!(names(&MET[..MET.len() - cut], true), names(&MET[..MET.len() - cut], false), "{cut} bytes short");
        }
        let (all, _) = list_with(MET, true).unwrap();
        assert_eq!(all.capacity(), all.len());
        for bad in [&b"something else"[..], &[&TAG[..], &[0; 4000]].concat(), &[&TAG[..], &[0xff; 4000]].concat()] {
            assert_eq!(names(bad, true), names(bad, false));
        }
    }

    /// All that a start creates, from what Classic kept of one: `TEQUILA_TEST_CREATED`, its folder with `created-pipelines.bin` and `created-shaders.bin`.
    /// Every pipeline is described as the engine does it, and has to be written down as it is in the list, both ways. Says what each way takes.
    #[test]
    #[ignore = "needs the pipelines and programs a run kept; measures"]
    fn a_whole_start_is_written_down_the_same_and_sooner() {
        use std::collections::HashMap;
        use std::time::Instant;
        let folder = PathBuf::from(std::env::var_os("TEQUILA_TEST_CREATED").expect("TEQUILA_TEST_CREATED"));
        let records = |name: &str, tag: &[u8]| {
            let file = std::fs::read(folder.join(name)).unwrap();
            let mut r = Reader(file.strip_prefix(tag).unwrap());
            std::iter::from_fn(|| r.word().and_then(|len| r.take(len as usize)).ok().map(<[u8]>::to_vec)).collect::<Vec<_>>()
        };
        let (programs, wanted) = (records("created-shaders.bin", b"VICPSHD1"), records("created-pipelines.bin", TAG));
        let by: HashMap<u64, &Vec<u8>> = programs.iter().map(|c| (hash(c), c)).collect();
        // Each as the engine has it, with what its layout names.
        let (mut names, mut layouts, mut made) = (Vec::new(), Vec::new(), Vec::new());
        for record in &wanted {
            let (count, mut stream) = (usize::from(record[0]), Vec::<u8>::new());
            let compute = record[1 + 9 * count] == 0;
            for p in record[1..1 + 9 * count].chunks(9) {
                let code = by[&u64::from_le_bytes(p[1..].try_into().unwrap())];
                let kind = (0..25).find(|&k| part_of(k).is_some_and(|of| of.1 == Some(p[0]))).unwrap();
                stream.extend([u64::from(kind), code.as_ptr() as u64, code.len() as u64].map(u64::to_le_bytes).as_flattened());
            }
            let mut r = Reader(&record[2 + 9 * count..]);
            while !r.0.is_empty() {
                let (kind, len) = (r.word().unwrap(), r.word().unwrap() as usize);
                let part = r.take(len).unwrap();
                stream.extend(kind.to_le_bytes());
                if kind == VERTICES {
                    let mut r = Reader(part);
                    let elements: Vec<_> = (0..r.word().unwrap()).map(|_| {
                        let len = r.word().unwrap() as usize;
                        let name = std::ffi::CString::new(r.take(len).unwrap()).unwrap();
                        let [index, format, slot, offset, class, step] = std::array::from_fn(|_| r.word().unwrap());
                        let at = windows::core::PCSTR(name.as_ptr().cast());
                        names.push(name);
                        D3D12_INPUT_ELEMENT_DESC { SemanticName: at, SemanticIndex: index, Format: DXGI_FORMAT(format as i32), InputSlot: slot, AlignedByteOffset: offset, InputSlotClass: D3D12_INPUT_CLASSIFICATION(class as i32), InstanceDataStepRate: step }
                    }).collect();
                    stream.extend([0; 4]);
                    stream.extend([elements.as_ptr() as u64, elements.len() as u64].map(u64::to_le_bytes).as_flattened());
                    layouts.push(elements);
                } else {
                    stream.extend(part);
                }
            }
            let words: Vec<u64> = stream.chunks(8).map(|w| u64::from_le_bytes(std::array::from_fn(|n| w.get(n).copied().unwrap_or(0)))).collect();
            made.push((compute, words));
        }
        let start = |keeps: Option<&Known>, sums: &mut (u64, u64)| {
            let mut out = Vec::with_capacity(wanted.len());
            let from = Instant::now();
            for (compute, stream) in &made {
                let see: See<'_> = &mut |_, _, code| *sums = (sums.0 + 1, sums.1 + code.len() as u64);
                // SAFETY: as the engine's; what it names is in `programs`, `names` and `layouts`.
                let words = unsafe { if *compute { compute_with(stream.as_ptr().cast(), see, keeps) } else { stream_with(stream.as_ptr().cast(), 8 * stream.len(), see, keeps) } };
                out.push(words);
            }
            (from.elapsed(), out)
        };
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for _ in 0..7 {
            for (keeps, times) in [(None, &mut before), (Some(Known::default()), &mut after)] {
                let mut sums = (0, 0);
                let (took, out) = start(keeps.as_ref(), &mut sums);
                assert!(out == wanted, "written down as the list has it");
                times.push(took);
                if let Some(all) = keeps.filter(|_| times.len() == 1) {
                    println!("{} pipelines, {} programs named ({} MB), {} different ones", out.len(), sums.0, sums.1 / 1_000_000, all.read().unwrap().len());
                }
            }
        }
        [&mut before, &mut after].iter_mut().for_each(|t| t.sort());
        println!("written down, the least and the middle of seven: before {:.1?} {:.1?}, now {:.1?} {:.1?}", before[0], before[3], after[0], after[3]);
        let file = std::fs::read(folder.join("created-pipelines.bin")).unwrap();
        for counted in [false, true, false, true] {
            let mut times: Vec<_> = (0..7).map(|_| { let from = Instant::now(); let all = list_with(&file, counted).unwrap(); (from.elapsed(), all.0.len(), all.0.capacity()) }).collect();
            times.sort();
            println!("the list read, counted first: {counted}: {:.1?} {:.1?}, {} pipelines of {} bytes in room for {}", times[0].0, times[3].0, times[0].1, size_of::<Pipeline>(), times[0].2);
        }
    }
}
