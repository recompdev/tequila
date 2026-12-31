//! Interface startup requests, adapted from EngineHook dfd0ad8 (GPL-3.0-or-later),
//! interface_requests/{numbers,rule} and sites/interface-requests.toml.
//!
//! There are two independent producers. The title builds *descriptions* in its jobs.
//! The PC renderer has already warmed its own list on separate driver threads by then.
//! Prune the former at the builder only, and the latter only for known impossible
//! states. An actual draw can always request its exact pipeline through the usual path.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{image, patch_pair::SavedPatch};
use crate::render::desc::Pipeline;

const SWITCH: &str = "LARP_PIPELINE_EH";
static SKIPPED: AtomicUsize = AtomicUsize::new(0);
static DEFERRED: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn counts() -> (usize, usize) {
    (
        SKIPPED.load(Ordering::Relaxed),
        DEFERRED.load(Ordering::Relaxed),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Usage {
    Never,
    Plain,
    Multiply,
    Any,
}

/// EngineHook numbers::selectable restricted to the 494 slots the retail builder
/// visits (number & 0xc0 == 0). Keep gaps unknown. Normal fills encode multiply
/// in bit 1 after subtracting the fill base. Clears, effects, handlers and filters
/// can also supply numbers directly, so those must take every blend.
fn usage(number: u32) -> Option<Usage> {
    use Usage::*;
    let multiply = |flags: u32| if flags & 2 == 0 { Plain } else { Multiply };
    let low = number & 0xff;
    let high = number & !0xff;
    Some(match number {
        1 | 4 | 9 | 10 | 0x209 | 0x20b | 0x219 | 0x21b | 0x80_0000 | 0x80_0008 => Any,
        _ if matches!(high, 0 | 0x100 | 0x1000 | 0x2000) && (1..=32).contains(&low) => {
            multiply(low - 1)
        }
        _ if matches!(high, 0x200 | 0x300 | 0x1200 | 0x2200) && low < 32 && low & 1 != 0 => Never,
        0x4_0001 | 0x4_0002 => Never,
        0x4_0005 | 0x4_0006 => Plain,
        // Depth-tested fills, in single and batch form. Only the effect uses
        // both texture bits, and the two 0x20xx/0x60xx groups are never selected.
        0x40_0228 | 0x40_4208 => Any,
        _ if matches!(
            number & !0x20d,
            0x40_0020
                | 0x40_0120
                | 0x40_1020
                | 0x40_2020
                | 0x40_4000
                | 0x40_4100
                | 0x40_5000
                | 0x40_6000
        ) && number & 0x201 != 0x201 =>
        {
            if number & 0x2200 == 0 {
                Any
            } else {
                Never
            }
        }
        _ if matches!(number & !0x1a, 0x80_0000 | 0x88_0000) || number & !0x1b == 0x90_0000 => {
            multiply(number)
        }
        0xc0_0000 | 0x400_0000 | 0x3c0_0000 | 0x3c0_0001 => Any,
        _ if matches!(
            number & !0x15,
            0x340_0000 | 0x340_0020 | 0x340_0100 | 0x340_0120 | 0x340_4000 | 0x340_4100
        ) =>
        {
            if number & 0x10 == 0 {
                Any
            } else {
                Never
            }
        }
        _ if number & !0x26 == 0x140_0000 => {
            if number & 4 == 0 {
                Any
            } else {
                Never
            }
        }
        _ if number & !0x8_0022 == 0x180_0000
            || matches!(number & !0x20, 0x200_0000 | 0x200_0200 | 0x200_0400) =>
        {
            Any
        }
        _ if matches!(
            number & !0x4022,
            0x1c0_0000
                | 0x1c0_0800
                | 0x1c0_1000
                | 0x1c1_0000
                | 0x1c1_0800
                | 0x1c1_2000
                | 0x1c4_8000
                | 0x1c4_8800
                | 0x1c4_a000
                | 0x1c6_0000
                | 0x1c6_0800
                | 0x1c6_2000
        ) =>
        {
            Any
        }
        _ => return None,
    })
}

const BLENDS: [usize; 8] = [0, 1, 3, 8, 21, 36, 38, 40];

#[derive(Clone, Copy)]
struct Slot {
    object: usize,
    usage: Usage,
    blends: [u16; 41],
    depths: [u16; 10],
}

impl Slot {
    fn omit(&self, object: usize, blend: u16, depth: u16) -> bool {
        if object != self.object
            || !BLENDS.iter().any(|&i| self.blends[i] == blend)
            || !self.depths[1..=6].contains(&depth)
        {
            return false;
        }
        if self.usage == Usage::Never {
            return true;
        }
        // Interning can give several modes one handle. Any selectable alias wins,
        // including premultiplied colours and depth mode 7 or 8 outside the builder.
        if self.blends[40] == blend && [2, 3, 4, 7].iter().any(|&i| self.depths[i] == depth) {
            return false;
        }
        let colour = [1, 6, 8].iter().any(|&i| self.depths[i] == depth);
        !colour
            || !self.blends[..40].iter().enumerate().any(|(i, &handle)| {
                handle == blend
                    && match self.usage {
                        Usage::Multiply => matches!(i % 20, 0 | 3 | 4),
                        Usage::Plain => !matches!(i % 20, 3 | 4),
                        _ => true,
                    }
            })
    }
}

// Only the builder calls these hooks. It fetches one program, then requests
// its variants on the same thread. Never retain pointers to the renderer or key.
thread_local! {
    static CURRENT: Cell<Option<Slot>> = const { Cell::new(None) };
}

static BASE: AtomicUsize = AtomicUsize::new(0);
const NUMBER: usize = 0xb5_a4a0;
const PROGRAM: usize = 0xb5_adc0;
const REQUEST: usize = 0xb5_a490;

// Check the targets too. A mod can redirect a function without touching
// any of its callers. NUMBER is the lookup into the 942-entry slot table.
const TARGETS: [(usize, &[u8]); 3] = [
    (
        NUMBER,
        &[
            0x31, 0xc0, 0x81, 0xf9, 0xad, 3, 0, 0, 0x77, 0x0c, 0x89, 0xc8, 0x48, 0x8d, 0x15, 0x55,
            0xe5, 0xa3, 5, 0x8b, 4, 0x82, 0xc3,
        ],
    ),
    (
        PROGRAM,
        &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30],
    ),
    (REQUEST, &[0x31, 0xd2, 0xe9, 0x39, 1, 0, 0]),
];

unsafe extern "system" fn program(table: usize, index: u32) -> usize {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the verified program and number calls have these signatures. The
    // builder passes the renderer's program table and an index in the same loop.
    let (find, number) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(usize, u32) -> usize>(base + PROGRAM),
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(base + NUMBER),
        )
    };
    let object = find(table, index);
    let slot = (object != 0)
        .then(|| usage(number(index)))
        .flatten()
        .map(|usage| {
            let renderer = table - 0x1250;
            // SAFETY: the live builder reads these arrays at the same offsets.
            unsafe {
                Slot {
                    object,
                    usage,
                    blends: ((renderer + 0x9f12) as *const [u16; 41]).read_unaligned(),
                    depths: ((renderer + 0x9f64) as *const [u16; 10]).read_unaligned(),
                }
            }
        });
    CURRENT.set(slot);
    object
}

unsafe extern "system" fn request(key: *const u8) -> u64 {
    // SAFETY: these sites all pass a filled title key, with the program at +0
    // and the two state handles at +0x10 and +0x12. Only zero/nonzero is tested.
    if CURRENT.get().is_some_and(|slot| unsafe {
        slot.omit(
            key.cast::<usize>().read_unaligned(),
            key.add(0x10).cast::<u16>().read_unaligned(),
            key.add(0x12).cast::<u16>().read_unaligned(),
        )
    }) {
        SKIPPED.fetch_add(1, Ordering::Relaxed);
        return 1;
    }
    // SAFETY: original request target verified before any redirect.
    let ask = unsafe {
        std::mem::transmute::<usize, extern "system" fn(*const u8) -> u64>(
            BASE.load(Ordering::Acquire) + REQUEST,
        )
    };
    ask(key)
}

const PROGRAM_CALLS: [usize; 2] = [0xb5_9ef2, 0xb5_a17a];
const REQUEST_CALLS: [usize; 25] = [
    0xb5_9f51, 0xb5_9f79, 0xb5_9f9c, 0xb5_9fbf, 0xb5_9fe8, 0xb5_a01e, 0xb5_a05d, 0xb5_a081,
    0xb5_a0aa, 0xb5_a0dd, 0xb5_a1c1, 0xb5_a1f1, 0xb5_a216, 0xb5_a23b, 0xb5_a260, 0xb5_a285,
    0xb5_a2a8, 0xb5_a2cb, 0xb5_a35e, 0xb5_a388, 0xb5_a3af, 0xb5_a3db, 0xb5_a402, 0xb5_a42c,
    0xb5_a45c,
];

fn call(at: usize, target: usize) -> [u8; 5] {
    let [a, b, c, d] = ((target as i32) - (at as i32) - 5).to_le_bytes();
    [0xe8, a, b, c, d]
}

fn redirects() -> impl Iterator<Item = (usize, [u8; 5], usize)> {
    PROGRAM_CALLS
        .into_iter()
        .map(|at| (at, call(at, PROGRAM), program as *const () as usize))
        .chain(
            REQUEST_CALLS
                .into_iter()
                .map(|at| (at, call(at, REQUEST), request as *const () as usize)),
        )
}

/// # Safety
/// The verified title is mapped and idle throughout installation and rollback.
pub(super) unsafe fn install(build: &str, base: usize) -> Result<(), String> {
    if build != image::BUILD || !super::enabled(SWITCH) {
        return Ok(());
    }
    // SAFETY: caller's contract. The loader leaves a refused site unchanged.
    unsafe {
        patch(base, |at, old, hook| {
            larp_loader::call_site(at, old, hook).map_err(|e| e.to_string())
        })
    }
}

unsafe fn patch(
    base: usize,
    write: impl Fn(usize, &[u8; 5], usize) -> Result<(), String>,
) -> Result<(), String> {
    if let Some((at, _)) = TARGETS
        .into_iter()
        .find(|(at, old)| !image::matches(base, *at, old))
    {
        tracing::warn!(
            "interface pipelines: unexpected target at title+{at:#x}, keeping original requests"
        );
        return Ok(());
    }
    // Number is read only. The pipeline log already reports both counts.
    let checks = [(0xb5_9ed8, call(0xb5_9ed8, NUMBER))]
        .into_iter()
        .chain(redirects().map(|(at, old, _)| (at, old)));
    if let Some((at, _)) = checks
        .into_iter()
        .find(|(at, old)| !image::matches(base, *at, old))
    {
        tracing::warn!(
            "interface pipelines: unexpected call at title+{at:#x}, keeping original requests"
        );
        return Ok(());
    }
    BASE.store(base, Ordering::Release);
    let mut done: Vec<SavedPatch> = Vec::new();
    for (rva, old, hook) in redirects() {
        let addr = base + rva;
        if let Err(why) = write(addr, &old, hook) {
            for saved in done.iter().rev() {
                // SAFETY: only successfully changed calls in the still idle image.
                unsafe { saved.restore() }
                    .map_err(|e| format!("interface pipelines: {why}, rollback failed: {e}"))?;
            }
            tracing::warn!("interface pipelines: {why}, keeping original requests");
            return Ok(());
        }
        done.push(SavedPatch {
            addr,
            orig: old.to_vec(),
        });
    }
    tracing::info!("interface pipelines: filtering startup requests");
    Ok(())
}

/// The 25 exact vertex/pixel pairs from the builder's 102-state groups (150
/// for the clear) present in Tequila's often.bin. See the catalog replay test.
/// A different pair, including one sharing just one stage, is unknown.
const FREQUENT_UI: [(u64, u64); 25] = [
    (0x078413fb704c3a30, 0x31e3eb3e16f7f2ae),
    (0x0aaaf31b7bf1e2aa, 0x6258b2f4a4853f78),
    (0x0f2cf142e14e1892, 0xef39b3d17eb0a1ec),
    (0x223f27deecba7ecc, 0x91cbe89832eb575b),
    (0x2372f66e8b65736f, 0xd6cb1d3aba5b7971),
    (0x3cbf9d0ff906c983, 0xb424d979b3c665e4),
    (0x488c40d4fc78216f, 0x915738ea694f6a08),
    (0x571fe570756bc393, 0x02c6cf86ca283ce1),
    (0x5b78f46254d0a0f7, 0x013b71326830b11b),
    (0x6719e1bc1f82443a, 0xa1f23b1756077215),
    (0x67e814f3c3be6dac, 0x46447d58f4954cd1),
    (0x6f05d484a6db1db2, 0xa4f5af12e67c8723),
    (0x8491d101024b35d2, 0x0b8781e58a5cfde4),
    (0x98b739f0e80dfb84, 0x872592596b3651f0),
    (0xa21f8bfb292856a1, 0xde80067ca859ebbf),
    (0xa59924ecd59ce5dd, 0xa820d0c3bdb59905),
    (0xb736c8ce7e508394, 0x59488c88b69f7bc5),
    (0xbbc8a9d9207f6dcf, 0x82ba5eae46a856a4),
    (0xd166c341988178de, 0xe370f602fa0db9b2),
    (0xd5b1bcfe40fd84b2, 0xfb0b42420f99e5e7),
    (0xe2974aa5215d4a7f, 0xab3256599c8c7b7a),
    (0xea212fca1f658aef, 0x1579833b3d76cfb1),
    (0xee3fdbbdadac3cd3, 0xb57b31500cfa15c0),
    (0xeed495d3fef07892, 0xf5f77cbc502a981a),
    (0xffbd95a0bee3a15c, 0x7b85a3465cabeb83),
];

/// A list has no title handles or program number. Only apply the colour vs
/// stencil rule, and only to the builder's fixed states for these pairs.
pub(crate) fn unreachable_ui(p: &Pipeline, quad: bool) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    let (Some(g), Some(pair)) = (&p.graphics, p.vertex.zip(p.pixel)) else {
        return false;
    };
    if quad
        || p.form != 0
        || p.mesh.is_some()
        || p.compute.is_some()
        || FREQUENT_UI.binary_search(&pair).is_err()
    {
        return false;
    }
    let formats = &g.targets.RTFormats;
    let targets = match g.targets.NumRenderTargets {
        1 => matches!(
            formats[0],
            DXGI_FORMAT_R10G10B10A2_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_A8_UNORM
                | DXGI_FORMAT_B8G8R8A8_UNORM
        ),
        5 => {
            g.depth_format == DXGI_FORMAT_UNKNOWN
                && formats[0] == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
                && formats[1..5] == [DXGI_FORMAT_R8G8B8A8_UNORM; 4]
        }
        _ => false,
    };
    let d = &g.depth;
    let t = &g.blend.RenderTarget[0];
    if !targets
        || !matches!(
            g.depth_format,
            DXGI_FORMAT_UNKNOWN | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        )
        || g.sample_mask != u32::MAX
        || g.samples.Count != 1
        || g.samples.Quality != 0
        || g.topology != D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0
        || g.rasterizer.CullMode != D3D12_CULL_MODE_NONE
        || g.blend.IndependentBlendEnable.as_bool()
        || g.blend.AlphaToCoverageEnable.as_bool()
        || t.LogicOpEnable.as_bool()
        || d.DepthEnable.as_bool()
        || d.DepthWriteMask != D3D12_DEPTH_WRITE_MASK_ZERO
        || d.DepthFunc != D3D12_COMPARISON_FUNC_ALWAYS
        || d.DepthBoundsTestEnable.as_bool()
        || d.StencilReadMask != 0xff
        || d.FrontFace != d.BackFace
        || d.FrontFace.StencilFailOp != D3D12_STENCIL_OP_KEEP
        || d.FrontFace.StencilDepthFailOp != D3D12_STENCIL_OP_KEEP
    {
        return false;
    }
    // The builder's modes 1/6 draw colour, 2/3/4 write only stencil. A
    // stencil test alone doesn't imply a write (mode 6 tests a mask).
    match (
        d.StencilEnable.as_bool(),
        d.StencilWriteMask,
        d.FrontFace.StencilPassOp,
        d.FrontFace.StencilFunc,
    ) {
        (false, 0, D3D12_STENCIL_OP_KEEP, D3D12_COMPARISON_FUNC_ALWAYS)
        | (true, 0, D3D12_STENCIL_OP_KEEP, D3D12_COMPARISON_FUNC_LESS_EQUAL) => {
            !t.BlendEnable.as_bool() && t.RenderTargetWriteMask == 0
        }
        (true, 0xff, D3D12_STENCIL_OP_INCR, D3D12_COMPARISON_FUNC_EQUAL)
        | (
            true,
            0xff,
            D3D12_STENCIL_OP_REPLACE,
            D3D12_COMPARISON_FUNC_LESS_EQUAL | D3D12_COMPARISON_FUNC_ALWAYS,
        ) => {
            g.depth_format != DXGI_FORMAT_UNKNOWN
                && t.BlendEnable.as_bool()
                && t.RenderTargetWriteMask == 0xf
        }
        _ => false,
    }
}

/// The pc-ahead producer drops the returned entry. No other caller of
/// prepare (some of which wait for the state) participates. Honour explicit
/// preload sizes, and never interfere with demand or prepare_next.
pub(crate) fn defer(p: &Pipeline, quad: bool) -> bool {
    static AUTO: OnceLock<bool> = OnceLock::new();
    if quad
        || p.vertex.is_none()
        || !*AUTO.get_or_init(|| {
            crate::title::BUILD == image::BUILD
                && super::enabled(SWITCH)
                && !larp_core::switch::on("LARP_PC_PRELOAD_ALL")
                && std::env::var("LARP_PC_PRELOAD_LIMIT")
                    .map_or(true, |v| v.trim().eq_ignore_ascii_case("auto"))
        })
        || !unreachable_ui(p, quad)
        || std::thread::current().name() != Some("pc-ahead")
    {
        return false;
    }
    DEFERRED.fetch_add(1, Ordering::Relaxed);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::created::plain;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    fn slot(usage: Usage) -> Slot {
        let mut blends = std::array::from_fn(|i| 100 + i as u16);
        blends[1] = blends[0];
        blends[20] = blends[21];
        blends[23] = blends[3];
        blends[38] = blends[21];
        let mut depths = std::array::from_fn(|i| 200 + i as u16);
        depths[5] = depths[4];
        Slot {
            object: 1,
            usage,
            blends,
            depths,
        }
    }

    #[test]
    fn handles_are_interned_and_unknown_keys_pass() {
        let mut s = slot(Usage::Multiply);
        let colour = s.depths[1];
        assert!(s.omit(1, s.blends[8], colour));
        assert!(!s.omit(1, s.blends[21], colour)); // also "off" at 20
        assert!(!s.omit(1, s.blends[3], colour));
        assert!(!s.omit(1, s.blends[40], s.depths[5])); // also mode 4
        assert!(s.omit(1, s.blends[40], colour));
        s.blends[4] = s.blends[8];
        assert!(!s.omit(1, s.blends[8], colour));
        s.usage = Usage::Plain;
        assert!(s.omit(1, s.blends[3], colour));
        s.depths[8] = s.depths[2];
        assert!(!s.omit(1, s.blends[0], s.depths[2]));
        s.usage = Usage::Never;
        assert!(!s.omit(2, s.blends[3], colour));
        assert!(!s.omit(1, 0xffff, colour));
        assert!(!s.omit(1, s.blends[3], s.depths[9]));
        assert!(s.omit(1, s.blends[3], colour));
        for unknown in [0, 33, 0x240, 0x400221, 0x800040, u32::MAX] {
            assert_eq!(usage(unknown), None, "{unknown:x}");
        }
    }

    // The fixture is the prepared domain in EngineHook's tests, compressed
    // into the regular slot ranges. The digest includes each expected class.
    fn prepared() -> Vec<u32> {
        let mut slots = Vec::new();
        for base in [0, 0x100, 0x1000, 0x2000] {
            slots.extend((1..=32).map(|i| base + i));
            slots.extend((1..32).step_by(2).map(|i| base + 0x200 + i));
        }
        slots.extend([0x40001, 0x40002, 0x40005, 0x40006]);
        for base in [
            0x400020, 0x400120, 0x401020, 0x402020, 0x404000, 0x404100, 0x405000, 0x406000,
        ] {
            for i in [0, 4, 8, 12] {
                slots.extend([base + i, base + i + 1, base + 0x200 + i]);
            }
        }
        for i in [0, 2, 8, 10, 16, 18, 24, 26] {
            slots.extend([0x800000 + i, 0x880000 + i, 0x900000 + i, 0x900001 + i]);
        }
        for i in [0, 2, 32, 34] {
            slots.extend([0x1400000 + i, 0x1400004 + i, 0x1800000 + i, 0x1880000 + i]);
            for (base, step) in [
                (0x1c00000, 0x1000),
                (0x1c10000, 0x2000),
                (0x1c48000, 0x2000),
                (0x1c60000, 0x2000),
            ] {
                for shape in [0, 0x800, step] {
                    slots.extend([base + shape + i, base + shape + 0x4000 + i]);
                }
            }
        }
        for base in [0x2000000, 0x2000200, 0x2000400] {
            slots.extend([base, base + 32]);
        }
        for base in [
            0x3400000, 0x3400020, 0x3400100, 0x3400120, 0x3404000, 0x3404100,
        ] {
            slots.extend([0, 1, 4, 5, 16, 17, 20, 21].map(|i| base + i));
        }
        slots.extend([0xc00000, 0x3c00000, 0x3c00001, 0x4000000]);
        slots.sort_unstable();
        slots
    }

    #[test]
    fn every_prepared_slot_and_builder_permutation() {
        let mut counts = [0; 4];
        let mut digest = 0xcbf29ce484222325u64;
        let (mut kept, mut skipped) = (0, 0);
        for n in prepared() {
            let how = usage(n).unwrap_or_else(|| panic!("slot {n:#x}"));
            counts[how as usize] += 1;
            for byte in n.to_le_bytes().into_iter().chain([how as u8]) {
                digest = (digest ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
            let s = slot(how);
            // Five plain target sets, four with stencil. Count each aliased
            // handle once. The clear gets two extra stencil modes.
            for (copies, depths) in [
                (5, &[1][..]),
                (
                    4,
                    if n == 0x800008 {
                        &[1, 2, 3, 4, 6][..]
                    } else {
                        &[1, 4, 6]
                    },
                ),
            ] {
                for b in [0, 3, 8, 21, 36, 40] {
                    for &d in depths {
                        if s.omit(1, s.blends[b], s.depths[d]) {
                            skipped += copies;
                        } else {
                            kept += copies;
                        }
                    }
                }
            }
        }
        assert_eq!(counts, [136, 77, 79, 202]);
        assert_eq!(digest, 0x77a3ce504d5f3fbf);
        assert_eq!((kept, skipped), (21_655, 28_781));
    }

    #[test]
    fn no_partial_install_on_mismatch_or_write_failure() {
        let image = super::super::title_code::image::Image::new(&[]);
        let check = (0xb5_9ed8, call(0xb5_9ed8, NUMBER));
        let sites: Vec<_> = std::iter::once(check)
            .chain(redirects().map(|(at, old, _)| (at, old)))
            .collect();
        for (at, old) in TARGETS {
            image.write(at, old);
        }
        for &(at, old) in &sites {
            image.write(at, &old);
        }
        for (at, old) in TARGETS
            .into_iter()
            .chain(sites.iter().map(|(at, old)| (*at, old.as_slice())))
        {
            image.write(at, &[0x90]);
            // SAFETY: simulated idle image with all the above sites.
            unsafe { patch(image.base, |_, _, _| panic!("unexpected write")) }.unwrap();
            image.write(at, old);
        }
        for fail in 0..27 {
            let writes = Cell::new(0);
            // SAFETY: writes touch only the test's own idle image.
            unsafe {
                patch(image.base, |addr, _, _| {
                    if writes.get() == fail {
                        return Err("refused".into());
                    }
                    (addr as *mut u8).write_bytes(0x90, 5);
                    writes.set(writes.get() + 1);
                    Ok(())
                })
            }
            .unwrap();
            assert_eq!(writes.get(), fail);
            for &(at, old) in &sites {
                assert_eq!(image.read(at, 5), old);
            }
        }
    }

    #[test]
    #[ignore = "TEQUILA_TEST_PROGRAM: verified retail image, never executed"]
    fn retail_sites_and_slot_numbers_match() {
        let laid = super::super::program_tests::lay_out();
        // SAFETY: lay_out has checked the image hash. Read the table of
        // NUMBER (lea rdx,[rip+0x5a3e555]) and emulate the builder's bit test.
        let numbers =
            unsafe { std::slice::from_raw_parts((laid.base + 0x659_8a08) as *const u32, 942) };
        let mut actual: Vec<_> = numbers.iter().copied().filter(|n| n & 0xc0 == 0).collect();
        actual.sort_unstable();
        assert_eq!(actual, prepared());
        // SAFETY: a private mapped copy that no thread runs.
        unsafe {
            larp_loader::taken_for_own_program();
            install(crate::title::BUILD, laid.base).unwrap();
        }
        let on = super::super::enabled(SWITCH);
        for (at, old, _) in redirects() {
            assert_eq!(image::matches(laid.base, at, &old), !on, "{at:#x}");
        }
        for (at, old) in [
            (0xb5_9ed8, call(0xb5_9ed8, NUMBER)),
            (0x1d4_b49c, call(0x1d4_b49c, 0xb5_9e40)),
        ] {
            assert!(image::matches(laid.base, at, &old));
        }
    }

    #[test]
    fn only_known_whole_ui_colour_stencil_mismatches_are_deferred() {
        assert!(FREQUENT_UI.is_sorted());
        let mut g = plain();
        g.targets.NumRenderTargets = 1;
        g.targets.RTFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
        g.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
        g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0;
        g.depth.DepthEnable = false.into();
        g.depth.DepthFunc = D3D12_COMPARISON_FUNC_ALWAYS;
        g.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
        g.depth.StencilWriteMask = 0;
        g.blend.RenderTarget[0].RenderTargetWriteMask = 0;
        let (vs, ps) = FREQUENT_UI[0];
        let p = Pipeline {
            graphics: Some(g.clone()),
            vertex: Some(vs),
            pixel: Some(ps),
            mesh: None,
            compute: None,
            form: 0,
        };
        assert!(unreachable_ui(&p, false));
        assert!(!unreachable_ui(&p, true));
        assert!(!unreachable_ui(&Pipeline::compute(vs, 0), false));
        assert!(!unreachable_ui(
            &Pipeline {
                form: 1,
                ..p.clone()
            },
            false
        ));
        assert!(!unreachable_ui(
            &Pipeline {
                pixel: Some(FREQUENT_UI[1].1),
                ..p.clone()
            },
            false
        ));
        assert!(!defer(&p, false), "outside the startup producer");
        let omit = |g: &crate::render::desc::Graphics| {
            unreachable_ui(
                &Pipeline {
                    graphics: Some(g.clone()),
                    ..p.clone()
                },
                false,
            )
        };
        g.blend.RenderTarget[0].RenderTargetWriteMask = 15;
        g.blend.RenderTarget[0].BlendEnable = true.into();
        assert!(!omit(&g));
        g.depth_format = DXGI_FORMAT_D32_FLOAT_S8X24_UINT;
        g.depth.StencilEnable = true.into();
        g.depth.FrontFace.StencilFunc = D3D12_COMPARISON_FUNC_LESS_EQUAL;
        g.depth.BackFace = g.depth.FrontFace;
        assert!(!omit(&g));
        g.depth.StencilWriteMask = 0xff;
        g.depth.FrontFace.StencilPassOp = D3D12_STENCIL_OP_REPLACE;
        g.depth.BackFace = g.depth.FrontFace;
        assert!(omit(&g));
        g.depth.StencilWriteMask = 0x7f;
        assert!(!omit(&g));
    }
}
