//! What DLSS is handed, made fit for it: numbers that are none, texels that are none, the masks that say where the picture of now counts, and a
//! picture made large without it for the few frames that Ray Reconstruction has no surfaces for.
//!
//! A number that is none in the picture or in how it moved is spread by DLSS over its block and stays in its history: small black squares that take
//! frames to fade. The engine's own textures are never written; DLSS reads copies. From Tequila's `crates/larp-gpu/src/dlss.rs` and its
//! `sanitize.rs`, `bias_mask.rs`, `mask_combine.rs` and `menu.rs`, parts of them after larp-more-better, VODKA and LarpCity (GPL-3.0-or-later).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::{GONE, held, retired};
use super::passes::{Batch, Is, Pass, plain, texture, turn, turn_batch, turn_pair};
use super::textures::Tex;

/// An option that is on unless its variable says otherwise.
pub(super) fn unless_off(value: Option<&str>) -> bool {
    !value.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|off| v.eq_ignore_ascii_case(off)))
}

pub(super) fn nr_force_env() -> bool {
    static FORCE: OnceLock<bool> = OnceLock::new();
    *FORCE.get_or_init(|| nr_force(std::env::var("LARP_NR_FORCE").ok().as_deref()))
}

pub(super) fn says(name: &str) -> bool {
    let enabled = unless_off(std::env::var(name).ok().as_deref());
    // Force keeps the selected model through low-headroom warnings and
    // over-budget pauses. This never requests NR on behalf of the player.
    enabled && !(name == "LARP_PC_NR_PRESSURE" && nr_force_env())
}

/// An option that is off unless its variable asks for it.
pub(super) fn asks(name: &str) -> bool {
    nr_force(std::env::var(name).ok().as_deref())
}

fn nr_force(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

/// LARP_PC_RR_GPU_OPT=0 restores separate preparation barriers and overlap snapshots.
pub(super) fn rr_gpu_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_RR_GPU_OPT"))
}

/// Common rollback for the renderer's idle VRAM and streaming changes.
pub(super) fn vram_trim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_VRAM_TRIM_OPT"))
}

/// `LARP_PC_SCREEN_OPT2=0`: each present and each picture of the upscaler's takes memory anew for its lists of what it uses, as before.
pub(super) fn screen_opt2() -> bool {
    super::ab::ab_on!("LARP_PC_SCREEN_OPT2")
}

/// What a frame lists, in the memory the frame before had for it.
pub(super) fn room<T>(kept: &mut Vec<T>) -> Vec<T> {
    if screen_opt2() { std::mem::take(kept) } else { Vec::new() }
}

/// The memory goes back. What was listed goes now: nothing lives a frame longer for it.
pub(super) fn done_with<T>(kept: &mut Vec<T>, mut list: Vec<T>) {
    list.clear();
    if screen_opt2() {
        *kept = list;
    }
}

// ---- Numbers -------------------------------------------------------------------------------------------------------------------------------

/// The numbers beside a picture. One bad one would stay in the history for good.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Numbers {
    pub(super) jitter: [f32; 2],
    pub(super) vectors_scale: [f32; 2],
    pub(super) milliseconds: f32,
    pub(super) before_exposure: f32,
}

impl Numbers {
    pub(super) fn sound(self) -> Numbers {
        Numbers {
            jitter: self.jitter.map(|j| if j.is_finite() { j } else { 0.0 }),
            vectors_scale: self.vectors_scale.map(|s| if s.is_finite() && s != 0.0 { s } else { 1.0 }),
            milliseconds: if self.milliseconds.is_finite() && self.milliseconds >= 0.0 { self.milliseconds } else { 16.667 },
            // Subnormal divisors can flush to zero on the GPU.
            before_exposure: if self.before_exposure.is_normal() && self.before_exposure > 0.0 { self.before_exposure } else { 1.0 },
        }
    }
}

// ---- Which mask ----------------------------------------------------------------------------------------------------------------------------

/// `LARP_DLSS_BIAS_MASK`: whose mask DLSS goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Masks {
    /// The engine's; for Ray Reconstruction one by how bright the picture is where the engine has none.
    Auto,
    None,
    /// Only the engine's first one, as it is.
    Engine,
    /// Only the one by how bright the picture is, for Ray Reconstruction.
    Bright,
}

impl Masks {
    fn of(value: &str) -> Masks {
        match value.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" => Masks::None,
            "title" => Masks::Engine,
            "fallback" => Masks::Bright,
            _ => Masks::Auto,
        }
    }

    pub(super) fn now() -> Masks {
        static MASKS: OnceLock<Masks> = OnceLock::new();
        *MASKS.get_or_init(|| Masks::of(&std::env::var("LARP_DLSS_BIAS_MASK").unwrap_or_default()))
    }

    /// Whether the engine's two masks are wanted: where light of its own is, and what is seen through.
    pub(super) fn wants(self) -> [bool; 2] {
        static BOTH: OnceLock<bool> = OnceLock::new();
        let both = *BOTH.get_or_init(|| says("LARP_DLSS_MASK_COMBINE"));
        [matches!(self, Masks::Auto | Masks::Engine), self == Masks::Auto && both]
    }

    /// Whether Ray Reconstruction's mask is made though the engine has none.
    pub(super) fn by_brightness(self) -> bool {
        matches!(self, Masks::Auto | Masks::Bright)
    }
}

/// The passes bind one 2D view. Clipping just the sanitize dispatch would
/// still leave NGX and the copy/tag paths using the original, larger extent.
pub(super) fn fits(tex: &Tex, size: [u32; 2]) -> bool {
    let t = tex.title;
    !size.contains(&0) && t.dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D.0 as u32 && t.slices() == 1 && t.samples == 1
        && t.width >= u64::from(size[0]) && t.height >= size[1]
}

pub(super) fn exposure(tex: &Tex) -> bool {
    fits(tex, [1, 1]) && tex.title.width == 1 && tex.title.height == 1
        && matches!(plain(DXGI_FORMAT(tex.format as i32)), DXGI_FORMAT_R16_FLOAT | DXGI_FORMAT_R32_FLOAT)
}

/// The format a mask of the engine's is read in, if it is one.
pub(super) fn mask_format(tex: &Tex, render: [u32; 2]) -> Option<DXGI_FORMAT> {
    let large = fits(tex, render);
    let format = plain(DXGI_FORMAT(tex.format as i32));
    (large && matches!(format, DXGI_FORMAT_R8_UNORM | DXGI_FORMAT_R16_UNORM | DXGI_FORMAT_R16_FLOAT | DXGI_FORMAT_R32_FLOAT)).then_some(format)
}

// ---- Our programs and textures -------------------------------------------------------------------------------------------------------------

/// A format that can hold a number that is none, as it is read and written.
pub(super) fn of_numbers(format: u32) -> Option<DXGI_FORMAT> {
    let format = plain(DXGI_FORMAT(format as i32));
    let can = matches!(
        format,
        DXGI_FORMAT_R11G11B10_FLOAT
            | DXGI_FORMAT_R16G16B16A16_FLOAT
            | DXGI_FORMAT_R32G32B32A32_FLOAT
            | DXGI_FORMAT_R16G16_FLOAT
            | DXGI_FORMAT_R32G32_FLOAT
            | DXGI_FORMAT_R16_FLOAT
            | DXGI_FORMAT_R32_FLOAT
    );
    can.then_some(format)
}

type Kind = ([u32; 2], DXGI_FORMAT);

#[derive(Default)]
struct Made {
    clean: Option<Pass>,
    clean_pair: Option<Pass>,
    mask: Option<Pass>,
    large: Option<Pass>,
    /// The picture, how it moved, the mask. Each can fall idle independently.
    textures: [Option<(Kind, ID3D12Resource, Instant)>; 3],
    /// Those that lists on their way may still use.
    left: Vec<(Instant, ID3D12Resource)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Made {}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

pub(crate) fn prune() {
    if let Some(made) = held(&MADE).as_mut() {
        made.prune();
    }
}

const PROGRAMS: [&[u8]; 4] = [
    include_bytes!("../../shaders/clean.dxil"),
    include_bytes!("../../shaders/clean_pair.dxil"),
    include_bytes!("../../shaders/mask.dxil"),
    include_bytes!("../../shaders/plain.dxil"),
];

impl Made {
    fn prune(&mut self) {
        self.left.retain(|(since, _)| !retired(*since));
        for slot in &mut self.textures {
            slot.take_if(|(_, _, used)| retired(*used));
        }
    }

    /// One of the textures, of this kind; it lies at home. (One is enough: the queue runs a frame's lists behind those of the frame before.)
    fn texture(&mut self, device: &ID3D12Device, which: usize, kind: Kind) -> Result<ID3D12Resource, String> {
        let trim = vram_trim();
        if !trim {
            self.left.retain(|(since, _)| !retired(*since));
        }
        if let Some((_, there, used)) = self.textures[which].as_mut().filter(|(of, ..)| *of == kind) {
            if trim {
                *used = Instant::now();
            }
            return Ok(there.clone());
        }
        let made = texture(device, kind.0, kind.1)?;
        let now = Instant::now();
        self.left.extend(self.textures[which].replace((kind, made.clone(), now)).map(|(_, old, _)| (now, old)));
        Ok(made)
    }
}

fn once<T>(what: &str, done: Result<T, String>) -> Option<T> {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    done.inspect_err(|why| {
        let (mut said, line) = (held(&SAID), format!("{what}: {why}"));
        if said.len() < 10 && !said.contains(&line) {
            tracing::warn!("upscaler: {line}");
            said.push(line);
        }
    })
    .ok()
}

/// Makes the programs before a picture needs them.
pub(super) fn ahead(device: &ID3D12Device) {
    // Programs live for the renderer's lifetime. Keep retrying any failed creation.
    static READY: AtomicBool = AtomicBool::new(false);
    if READY.load(Ordering::Acquire) {
        return;
    }
    let mut made = held(&MADE);
    let made = made.get_or_insert_default();
    let [clean, clean_pair, mask, large] = PROGRAMS;
    let all = [
        (&mut made.clean, clean, 3, 1, 1),
        (&mut made.clean_pair, clean_pair, 3, 2, 2),
        (&mut made.mask, mask, 7, 2, 1),
        (&mut made.large, large, 4, 1, 1),
    ];
    for (pass, code, constants, reads, writes) in all {
        if pass.is_none() {
            *pass = once("a program of ours", Pass::shared(device, code, constants, reads, writes));
        }
    }
    if made.clean.is_some() && made.clean_pair.is_some() && made.mask.is_some() && made.large.is_some() {
        READY.store(true, Ordering::Release);
    }
}

/// Whether DLSS reads copies without what is no number (`LARP_DLSS_SANITIZE`), and whether a broken colour takes those around it and not black
/// (`LARP_DLSS_SANITIZE_FILL`).
fn cleans() -> (bool, bool) {
    static ON: OnceLock<(bool, bool)> = OnceLock::new();
    *ON.get_or_init(|| (says("LARP_DLSS_SANITIZE"), says("LARP_DLSS_SANITIZE_FILL")))
}

/// The same for FSR and XeSS (`LARP_UPSCALER_SANITIZE`).
pub(super) fn cleans_for_others() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_UPSCALER_SANITIZE"))
}

/// Records copies of the picture and of how it moved without what is no number, of these corners of them. None: it is read as it is. The textures
/// are at home, and so are the copies.
pub(super) fn clean(device: &ID3D12Device, batch: &Batch, of: [(&Arc<Tex>, [u32; 2]); 2]) -> [Option<ID3D12Resource>; 2] {
    let (on, fill) = cleans();
    if !on {
        return [None, None];
    }
    sanitize(device, batch, of, fill)
}

/// Fused guides clean colour themselves. Keep motion in its usual cache slot and
/// use the single-input shader with the motion flags, including for joint batches.
pub(super) fn clean_vectors(device: &ID3D12Device, batch: &Batch, vectors: (&Arc<Tex>, [u32; 2])) -> Clean {
    let (on, fill) = cleans();
    if on { sanitize_in(device, batch, [None, Some(vectors)], fill, None) } else { [None, None] }
}

fn batch_inputs() -> bool {
    static BATCH: OnceLock<bool> = OnceLock::new();
    *BATCH.get_or_init(|| says("LARP_PC_DLSS_SANITIZE_BATCH"))
}

/// The resting state of private sanitize copies (`Is::Input` when batched, else `Is::Home`).
pub(super) fn input_home() -> Is {
    if batch_inputs() { Is::Input } else { Is::Home }
}

/// Only our private copies have this access pattern. Leave the SDK boundary in COMMON, including
/// when evaluation is deferred to a different list or an upscaler uses legacy barriers.
fn input_barriers(list: &ID3D12GraphicsCommandList7, inputs: [Option<&ID3D12Resource>; 2], writing: bool) {
    let home = input_home();
    let batch = home == Is::Input;
    let (from, to) = if writing { (home, Is::Written) } else { (Is::Written, home) };
    if batch {
        turn_pair(list, inputs, from, to);
    } else {
        inputs.into_iter().flatten().for_each(|t| turn(list, t, from, to));
    }
}

pub(super) type Clean = [Option<ID3D12Resource>; 2];

/// Sanitization and guide conversion read the originals and write disjoint private UAVs.
/// No dispatch consumes the clean copies until NGX. Keep the normal-to-distance dependency
/// inside this pair of barriers and return every resource to COMMON before any SDK call.
pub(super) fn guide_barriers(list: &ID3D12GraphicsCommandList7, guides: &[ID3D12Resource; 5], clean: [Option<&ID3D12Resource>; 2], writing: bool, raw: bool) {
    let mut changes = [(&guides[0], Is::Home, Is::Written); 7];
    for (i, guide) in guides.iter().enumerate() {
        changes[i] = (guide, Is::Home, if raw && i == 2 { Is::Read } else { Is::Written });
    }
    let mut count = guides.len();
    for input in clean.into_iter().flatten() {
        changes[count] = (input, Is::Input, Is::Written);
        count += 1;
    }
    if !writing {
        for (_, from, to) in &mut changes[..count] {
            std::mem::swap(from, to);
        }
    }
    turn_batch(list, &changes[..count]);
}

/// Start a joint batch only when at least one copy was made. Otherwise the caller
/// uses the usual guide-only barriers, including on allocation or pipeline failure.
pub(super) fn clean_for_guides(device: &ID3D12Device, batch: &Batch, of: [(&Arc<Tex>, [u32; 2]); 2], guides: &[ID3D12Resource; 5]) -> Clean {
    let (on, fill) = cleans();
    if on { sanitize_in(device, batch, of.map(Some), fill, Some(guides)) } else { [None, None] }
}

pub(super) fn joint_guides() -> bool {
    rr_gpu_opt() && batch_inputs()
}

#[cfg(test)]
fn clean_with(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, of: [(&Arc<Tex>, [u32; 2]); 2], fill: bool) -> [Option<ID3D12Resource>; 2] {
    sanitize(device, &Batch::new(list), of, fill)
}

fn sanitize(device: &ID3D12Device, batch: &Batch, of: [(&Arc<Tex>, [u32; 2]); 2], fill: bool) -> [Option<ID3D12Resource>; 2] {
    sanitize_in(device, batch, of.map(Some), fill, None)
}

fn sanitize_in(device: &ID3D12Device, batch: &Batch, of: [Option<(&Arc<Tex>, [u32; 2])>; 2], fill: bool, guides: Option<&[ID3D12Resource; 5]>) -> Clean {
    let list = batch.list;
    ahead(device);
    let mut made = held(&MADE);
    let Some(made) = made.as_mut() else { return [None, None] };
    let copies = [0, 1].map(|i| {
        let (tex, _) = of[i]?;
        let format = of_numbers(tex.format)?;
        let size = [tex.title.width as u32, tex.title.height];
        Some((once("a clean copy", made.texture(device, i, (size, format)))?, format))
    });
    // The requested corners can differ even when the allocations match (output-resolution motion).
    let areas = of.map(|input| input.map_or([0, 0], |(t, a)| [a[0].min(t.title.width as u32), a[1].min(t.title.height)]));
    let pair = match (&copies, &mut made.clean_pair) {
        ([Some(c), Some(v)], Some(pass)) if areas[0] == areas[1] && super::ab::ab_on!("LARP_DLSS_CLEAN_PAIR") => Some((pass, c, v)),
        _ => None,
    };
    if pair.is_none() && made.clean.is_none() {
        return [None, None];
    }
    let flags = 1 | if fill { 2 } else { 0 };
    let inputs = copies.each_ref().map(|c| c.as_ref().map(|(t, _)| t));
    if let Some(guides) = guides {
        if inputs == [None, None] {
            return [None, None];
        }
        guide_barriers(list, guides, inputs, true, false);
    } else {
        input_barriers(list, inputs, true);
    }
    if let Some((pass, (color, cf), (vectors, vf))) = pair {
        let area = areas[0];
        let reads = [of[0].map(|(t, _)| (&t.resource, *cf)), of[1].map(|(t, _)| (&t.resource, *vf))];
        pass.run_with(device, batch, &[area[0], area[1], flags], &reads, &[(color, *cf), (vectors, *vf)], &[], area.map(|s| s.div_ceil(8)));
    } else if let Some(pass) = &mut made.clean {
        for (i, copy) in copies.iter().enumerate() {
            let Some((copy, format)) = copy else { continue };
            let area = areas[i];
            let words = [area[0], area[1], if i == 0 { flags } else { 0 }];
            pass.run_with(device, batch, &words, &[of[i].map(|(t, _)| (&t.resource, *format))], &[(copy, *format)], &[], area.map(|s| s.div_ceil(8)));
        }
    }
    if guides.is_none() {
        input_barriers(list, inputs, false);
    }
    copies.map(|c| c.map(|c| c.0))
}

/// Records the engine's two masks as the one of nought and one that DLSS takes. The textures are at home, and so is the mask.
pub(super) fn mask(device: &ID3D12Device, batch: &Batch, light: Option<&Arc<Tex>>, through: &Arc<Tex>, render: [u32; 2]) -> Option<ID3D12Resource> {
    let list = batch.list;
    ahead(device);
    let seen = |tex: &'_ Arc<Tex>| mask_format(tex, render);
    let through_as = seen(through)?;
    let light = match light {
        Some(light) => Some((light, seen(light)?)),
        None => None,
    };
    let mut made = held(&MADE);
    let made = made.as_mut()?;
    let one = once("a mask", made.texture(device, 2, (render, DXGI_FORMAT_R8_UNORM)))?;
    let pass = made.mask.as_mut()?;
    let last = render.map(|s| s - 1);
    let words = [render[0], render[1], last[0], last[1], last[0], last[1], if light.is_none() { 2 } else { 0 }];
    input_barriers(list, [Some(&one), None], true);
    let reads = [light.map(|(tex, format)| (&tex.resource, format)), Some((&through.resource, through_as))];
    pass.run_with(device, batch, &words, &reads, &[(&one, DXGI_FORMAT_R8_UNORM)], &[], render.map(|s| s.div_ceil(8)));
    input_barriers(list, [Some(&one), None], false);
    Some(one)
}

/// Records the picture, as large as it is wanted, into `out`, which is being written. `false`: it cannot be.
pub(super) fn large(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, color: super::passes::Seen, out: super::passes::Seen, render: [u32; 2], output: [u32; 2]) -> bool {
    ahead(device);
    let mut made = held(&MADE);
    let Some(pass) = made.as_mut().and_then(|m| m.large.as_mut()) else { return false };
    pass.run(device, list, &[output[0], output[1], render[0], render[1]], &[Some(color)], &[out], output.map(|s| s.div_ceil(8)));
    true
}

#[cfg(test)]
#[path = "dlss_inputs_tests.rs"]
mod tests;

#[test]
fn cleanup_expires_retired_copies_and_individually_idle_inputs() {
    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let mut made = Made::default();
    let kind = ([8, 8], DXGI_FORMAT_R16G16_FLOAT);
    made.texture(&gpu.device, 0, ([16, 16], kind.1)).unwrap();
    let current = made.texture(&gpu.device, 0, kind).unwrap();
    made.texture(&gpu.device, 1, kind).unwrap();
    made.prune();
    assert_eq!(made.left.len(), 1);
    made.left[0].0 -= GONE;
    made.textures[1].as_mut().unwrap().2 -= GONE;
    if vram_trim() {
        // A cache hit refreshes the first slot even if it was already due to retire.
        made.textures[0].as_mut().unwrap().2 -= GONE;
    }
    assert_eq!(made.texture(&gpu.device, 0, kind).unwrap(), current);
    made.prune();
    assert!(made.left.is_empty() && made.textures[1].is_none());
    assert_eq!(made.textures[0].as_ref().unwrap().1, current);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn a_list_of_a_frame_has_the_memory_of_the_last_and_keeps_nothing_alive() {
    let (tex, mut kept) = (Arc::new(()), Vec::new());
    let mut list = room(&mut kept);
    list.extend(std::iter::repeat_n(&tex, 12).cloned());
    done_with(&mut kept, list);
    assert_eq!(Arc::strong_count(&tex), 1);
    assert_eq!(kept.capacity() >= 12, screen_opt2());
    let (heap, list) = super::screen::tests::allocations(|| {
        let mut list = room(&mut kept);
        list.extend(std::iter::repeat_n(&tex, 12).cloned());
        list
    });
    assert_eq!((heap == 0, list.len()), (screen_opt2(), 12));
}

#[test]
fn sanitize_copies_return_home_on_a_compute_list() {
    use super::testgpu::{Gpu, committed};
    use super::textures::Textures;
    use windows::core::Interface;

    let debug = std::env::var("TEQUILA_D3D_DEBUG").is_ok_and(|v| v == "1");
    let Some(gpu) = Gpu::get() else {
        assert!(!debug, "no D3D12 device for debug validation");
        return;
    };
    assert!(!debug || gpu.device.cast::<ID3D12InfoQueue>().is_ok(), "D3D12 debug layer unavailable");
    let all = Textures::new(&gpu.device).unwrap();
    let tex = |id, format| all.of(id, &[3, 0, 0, 0, 16, 0, 16, 1 | 1 << 16, format, 1, 0, 0, 5, 0]).unwrap();
    let (color, vectors, unorm) = (tex(0x100, 10), tex(0x200, 34), tex(0x300, 28));
    let full = [16, 16];
    // Count 8x8 groups on the card. The first pair matches only after clamping.
    let cases = [
        ([(&color, [32, 16]), (&vectors, full)], [true, true], if says("LARP_DLSS_CLEAN_PAIR") { 4 } else { 8 }),
        ([(&color, full), (&vectors, [7, 13])], [true, true], 6),
        ([(&color, full), (&unorm, full)], [true, false], 4),
        ([(&unorm, full), (&vectors, full)], [false, true], 4),
        ([(&unorm, full), (&unorm, full)], [false, false], 0),
    ];
    let count = cases.len() as u32;
    let bytes = size_of::<D3D12_QUERY_DATA_PIPELINE_STATISTICS>();
    let len = (cases.len() * bytes) as u64;
    let results = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, len, D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: the inputs, copies, queries and allocator live through execution of this list.
    unsafe {
        let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
        let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
        let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, kind, &allocator, None).unwrap();
        let batch = Batch::new(&list);
        let mut keep = Vec::new();
        for (of, expected, _) in cases {
            sanitize(&gpu.device, &batch, of, true);
            // Everything is made now: the same again takes no memory, creates nothing.
            let (heap, copies) = super::screen::tests::allocations(|| sanitize(&gpu.device, &batch, of, true));
            assert_eq!(heap, 0);
            assert_eq!(copies.each_ref().map(Option::is_some), expected);
            keep.extend(copies.into_iter().flatten());
        }
        let closed = list.Close();
        let said = gpu.complaints();
        assert!(closed.is_ok() && said.is_empty(), "{closed:?} {said:?}");
        gpu.execute_beside(&list);

        // Pipeline statistics require a direct list. Run the same cases again, reusing the copies.
        let mut queries: Option<ID3D12QueryHeap> = None;
        gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS, Count: count, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        gpu.run(|list| {
            let batch = Batch::new(list);
            for (i, (of, _, _)) in cases.into_iter().enumerate() {
                list.BeginQuery(&queries, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, i as u32);
                keep.extend(sanitize(&gpu.device, &batch, of, true).into_iter().flatten());
                list.EndQuery(&queries, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, i as u32);
            }
            list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0, count, &results, 0);
        });
    }
    let data = gpu.read_buffer(&results, 0, len);
    for (row, (_, _, groups)) in data.chunks_exact(bytes).zip(cases) {
        let at = std::mem::offset_of!(D3D12_QUERY_DATA_PIPELINE_STATISTICS, CSInvocations);
        assert_eq!(u64::from_ne_bytes(row[at..at + 8].try_into().unwrap()), 64 * groups);
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{said:?}");
}
