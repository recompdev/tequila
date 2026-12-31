//! Cached light maps, adapted from EngineHook dfd0ad8 (GPL-3.0-or-later).
//!
//! Keep the two title functions, including their bindings, WORKED bit and
//! post-dispatch segment checks. Only their single graphics dispatch changes.
//! The deferred call passes an interface, whose method loads the context at +8.
//! Its dispatch site is shared, so it must see a matching, single-use request.
//!
//! A Tequila texture's +0x20 is a renderer object, never an ID3D12Resource.
//! Go through the renderer's own copy entry. For a whole D16 map, visit and
//! after_visit can fold the pending trips to/from the UAV twin. If already
//! issued, they preserve the contents and restore the requested state instead.
//! A series of slice visits would defeat that folding. Leave partial masks,
//! larger destinations and all other shapes to the title.

use std::cell::Cell;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{image, patch_pair::SavedPatch};
use crate::render::engine::{self, at};
use crate::render::records::{self, Says};
use crate::render::resources::{Name, What};
use crate::render::textures::{DEPTH, Shape, UNORDERED};
use crate::title::get;

// The first pair comes from sites/depth-copy.toml. The second reaches
// render::hooks::dispatch, installed after the engine hooks, as is copy.
const DIRECT: usize = 0x328_1920;
const DEFERRED: usize = 0x200_D510;
const METHOD: usize = 0x5_6BA0;
const DISPATCH: usize = 0x5_6A20;
const COPY: usize = 0x4F_4210;
// Both title functions read these packed (slot << 2 | table) parameters.
const SOURCE_SLOT: usize = 0x849_FB78;
const TARGET_SLOT: usize = 0x849_FB7C;
const SITES: [(usize, [u8; 5]); 4] = [
    (0x106_5252, [0xE8, 0xC9, 0xC6, 0x21, 0x02]),
    (0x328_1907, [0xE8, 0x04, 0xBC, 0xD8, 0xFE]),
    (0x328_1BBF, [0xE8, 0x5C, 0x4E, 0xDD, 0xFC]),
    (0x5_6BB5, [0xE8, 0x66, 0xFE, 0xFF, 0xFF]),
];
static BASE: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// The idle, verified title image is mapped for the process lifetime.
/// render::install must succeed before the title starts.
pub(super) unsafe fn install(build: &str, base: usize) -> Result<(), String> {
    if build != image::BUILD || !super::enabled("LARP_DEPTH_COPY") {
        return Ok(());
    }
    if !SITES.iter().all(|(rva, old)| image::matches(base, *rva, old))
        || !image::matches(base, 0x200_D64B, b"\xff\x90\x60\x01\0\0")
        || !image::matches(base, METHOD + 7, b"\x48\x8b\x71\x08\x48\x89\xf1")
    {
        tracing::warn!("depth copy: unexpected retail code, keeping the shader");
        return Ok(());
    }
    BASE.store(base, Ordering::Release);
    let hooks = [direct as *const (), deferred as *const (), dispatch as *const (), dispatch as *const ()];
    for (i, (rva, old)) in SITES.iter().enumerate() {
        // SAFETY: matching Win64 calls in the idle image, checked above.
        if let Err(error) = unsafe { larp_loader::call_site(base + rva, old, hooks[i] as usize) } {
            for &(at, bytes) in SITES[..i].iter().rev() {
                let saved = SavedPatch { addr: base + at, orig: bytes.to_vec() };
                // SAFETY: only successful writes in this transaction.
                unsafe { saved.restore() }.map_err(|why| format!("depth copy: rollback failed: {why}"))?;
            }
            tracing::warn!("depth copy: {error}, keeping the shader");
            return Ok(());
        }
    }
    tracing::info!("depth copy: enabled whole D16 light-map transfers");
    Ok(())
}

#[derive(Clone, Copy)]
struct Request {
    ctx: usize,
    views: [usize; 2],
    size: [u32; 3],
}

impl Request {
    fn whole(self, masked: u8, mask: u8) -> bool {
        let [w, h, slices] = self.size;
        // The shaders cover 2x2 texels per thread, 16x16 threads per group.
        // Retail halves each extent before rounding up to groups.
        if !(1..=8).contains(&slices) {
            return false;
        }
        let all = (1u32 << slices) - 1;
        self.ctx != 0
            && !self.views.contains(&0)
            && self.views[0] != self.views[1]
            && w != 0
            && h != 0
            && w % 32 == 0
            && h % 32 == 0
            && (masked == 0 || (masked == 1 && u32::from(mask) & all == all))
    }
}

thread_local! {
    static PENDING: Cell<Option<Request>> = const { Cell::new(None) };
}

fn scoped<R>(request: Option<Request>, title: impl FnOnce() -> R) -> R {
    let previous = PENDING.replace(request);
    let result = title();
    PENDING.set(previous);
    result
}

type Title = unsafe extern "system" fn(usize, usize, usize, u32, u32, u32, u8, u8) -> u64;

unsafe extern "system" fn direct(ctx: usize, src: usize, dst: usize, w: u32, h: u32, slices: u32, masked: u8, mask: u8) -> u64 {
    let request = Request { ctx, views: [src, dst], size: [w, h, slices] };
    // SAFETY: original target and unchanged arguments of the verified call.
    unsafe {
        let title: Title = std::mem::transmute(BASE.load(Ordering::Acquire) + DIRECT);
        scoped(request.whole(masked, mask).then_some(request), || title(ctx, src, dst, w, h, slices, masked, mask))
    }
}

/// # Safety
/// A live receiver of the deferred dispatch, including its vtable.
unsafe fn graphics_context(interface: usize, base: usize) -> usize {
    // SAFETY: the original reads the same vtable slot at +0x200D64B. Only
    // the verified graphics method supplies this layout for its receiver.
    unsafe {
        let table = get::<usize>(interface);
        if get::<usize>(table + 0x160) == base + METHOD { get::<usize>(interface + 8) } else { 0 }
    }
}

unsafe extern "system" fn deferred(interface: usize, src: usize, dst: usize, w: u32, h: u32, slices: u32, masked: u8, mask: u8) -> u64 {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: original receiver, target and arguments of the verified call.
    unsafe {
        let ctx = graphics_context(interface, base);
        let request = Request { ctx, views: [src, dst], size: [w, h, slices] };
        let title: Title = std::mem::transmute(base + DEFERRED);
        scoped(request.whole(masked, mask).then_some(request), || title(interface, src, dst, w, h, slices, masked, mask))
    }
}

// Decoding an object record never needs the table for placed memory. An
// empty table also ensures we cannot mistake a placed texture for an object.
static OBJECTS_ONLY: LazyLock<records::Shapes> = LazyLock::new(|| records::Shapes::new(0));

fn whole_view(desc: Option<[u32; 10]>, uav: bool, slices: u32) -> bool {
    let Some(words) = desc else { return true };
    // D16 is read and written as R16_UNORM. The red channel must be red.
    let min_lod = if words[1] == 4 { 7 } else { 9 };
    if !matches!(words[0], 0 | 53 | 55 | 56) || !matches!(words[1], 4 | 5) || (!uav && (words[2] & 7 != 0 || words[min_lod] != 0)) {
        return false;
    }
    let all = crate::render::decode::Part { first_mip: 0, mips: 1, first_slice: 0, slices, plane: 0 };
    crate::render::decode::part(&words, uav, 1, slices, false) == Some(all)
}

#[derive(Clone, Copy)]
struct Map {
    texture: usize,
    object: usize,
    address: u64,
}

/// # Safety
/// A live, bound shader view and its title texture, on the recording thread.
unsafe fn map(view: usize, uav: bool, size: [u32; 3], resolve: impl FnOnce(Name) -> Option<What>) -> Option<Map> {
    // SAFETY: same record and texture fields read by Engine::record and
    // Recorder::side. Never resolve a name until it matches the live object.
    unsafe {
        let texture = get::<usize>(view + 8);
        let record = get::<usize>(view + engine::VIEW_RECORD);
        if texture == 0 || record == 0 {
            return None;
        }
        // Reject buffers and linear rows before asking transfer::side.
        let kind = get::<u16>(texture + 0x10);
        let layout = get::<u16>(texture + 0xe);
        if kind & 0x1f80 != 0x980 || ((layout == 0x100 || layout & 0x200 != 0) && matches!(kind >> 3 & 3, 1 | 2)) {
            return None;
        }
        let object = get::<usize>(texture + 0x20);
        let (name, desc) = match records::read(&OBJECTS_ONLY, &get(record))? {
            Says::Shader { resource, desc } if !uav => (resource, desc),
            Says::Unordered { resource, desc } if uav => (resource, desc),
            _ => return None,
        };
        if object == 0 || object != name.object || name.turn == 0 || !whole_view(desc, uav, size[2]) {
            return None;
        }
        let What::Texture { desc, address } = resolve(name)? else { return None };
        let s = Shape::of(&desc);
        if s.dimension != 3
            || !matches!(s.format, 53 | 55)
            || s.flags & DEPTH == 0
            || (uav && s.flags & UNORDERED == 0)
            || s.samples != 1
            || desc[10] != 0
            || s.mips != 1
            || s.width != u64::from(size[0])
            || s.height != size[1]
            || s.depth != size[2]
            || get::<[u16; 3]>(texture + 0x38).map(u32::from) != size
        {
            return None;
        }
        Some(Map { texture, object, address })
    }
}

/// # Safety
/// The graphics context and both views are live for this dispatch. The slot
/// numbers come from the two title functions' shader parameter globals.
unsafe fn pair(request: Request, ctx: usize, groups: [u32; 3], slots: [u16; 2], resolve: impl Fn(Name) -> Option<What>) -> Option<[usize; 2]> {
    let [w, h, slices] = request.size;
    if ctx != request.ctx || groups != [w / 32, h / 32, slices] || slots.contains(&0) {
        return None;
    }
    let [srv, uav] = slots.map(|s| (s >> 2) as usize);
    let [src, dst] = request.views;
    // SAFETY: the slot bounds below are the context's actual table sizes.
    unsafe {
        if srv >= (at::UNORDERED - at::SHADER) / 8
            || uav >= (at::CONSTANT - at::UNORDERED) / 8
            || get::<usize>(ctx + at::SHADER + 8 * srv) != src
            || get::<usize>(ctx + at::UNORDERED + 8 * uav) != dst
            || get::<u16>(ctx + at::SHADER_LAZY + 2 * srv) != 0
        {
            return None;
        }
        // Only Recorder::dispatch runs pending pass callbacks. Copy leaves
        // dirty bits raised for the next shader, which also sees a transfer.
        let bits = get::<u64>(ctx + at::PENDING) | get::<u64>(ctx + at::DISPATCH_BITS);
        if bits & engine::CALL_BACK != 0 && get::<usize>(ctx + at::CALLBACK) != 0 {
            return None;
        }
        let a = map(src, false, request.size, &resolve)?;
        let b = map(dst, true, request.size, resolve)?;
        (a.object != b.object && (a.address == 0 || a.address != b.address)).then_some([a.texture, b.texture])
    }
}

// The texture form of render/transfer.rs's end. Zero origin, no cut,
// PART = all. COPY consumes these synchronously and records CopyResource.
#[repr(C)]
struct End {
    kind: u64,
    object: usize,
    offsets: [u64; 2],
    region: [u32; 6],
    part: u32,
}

impl End {
    fn whole(object: usize) -> Self {
        Self { kind: 0, object, offsets: [0; 2], region: [0; 6], part: u32::MAX }
    }
}

unsafe extern "system" fn dispatch(ctx: usize, x: u32, y: u32, z: u32) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: both entries are replaced by render::hooks before game entry.
    // The method and direct path have already set WORKED on this context.
    unsafe {
        if let Some(request) = PENDING.take()
            && let Some([src, dst]) = pair(request, ctx, [x, y, z], [get(base + SOURCE_SLOT), get(base + TARGET_SLOT)], Name::what)
        {
            let copy: unsafe extern "system" fn(usize, usize, usize) = std::mem::transmute(base + COPY);
            let (to, from) = (End::whole(dst), End::whole(src));
            copy(ctx + engine::GRAPHICS_BLOCK, &raw const to as usize, &raw const from as usize);
            return;
        }
        let original: unsafe extern "system" fn(usize, u32, u32, u32) = std::mem::transmute(base + DISPATCH);
        original(ctx, x, y, z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{testgpu, textures::Textures};
    use crate::title::put;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16_TYPELESS;
    use windows::core::Interface;

    #[test]
    fn exact_retail_calls_and_transfer_abi() {
        for ((site, bytes), target) in SITES.into_iter().zip([DIRECT, DEFERRED, DISPATCH, DISPATCH]) {
            assert_eq!(bytes[0], 0xe8);
            let delta = i32::from_le_bytes(bytes[1..].try_into().unwrap());
            assert_eq!((site + 5).checked_add_signed(delta as isize), Some(target));
        }
        let end = End::whole(0xabba);
        let at = &raw const end as usize;
        // SAFETY: the fields read by Recorder::copy and texels.
        unsafe {
            assert_eq!(get::<i32>(at), 0);
            assert_eq!(get::<usize>(at + 8), 0xabba);
            assert_eq!(get::<[u32; 6]>(at + 0x20), [0; 6]);
            assert_eq!(get::<u32>(at + 0x38), u32::MAX);
        }
    }

    #[test]
    #[ignore = "TEQUILA_TEST_PROGRAM, mapped and relocated only"]
    fn retail_install_checks_every_site_before_writing() {
        let base = crate::engine::program_tests::lay_out().base;
        let original = || SITES.iter().all(|(at, old)| image::matches(base, *at, old));
        assert!(original());
        // SAFETY: our own private copy of the verified executable. No title code runs.
        unsafe {
            assert_eq!(get::<usize>(base + 0x61E_D420), base + METHOD);
            install("other", base).unwrap();
            assert!(original());
            for (at, bytes) in SITES {
                put(base + at, 0xccu8);
                install(image::BUILD, base).unwrap();
                put(base + at, bytes[0]);
                assert!(original());
            }
            install(image::BUILD, base).unwrap();
            for (at, old) in SITES {
                assert_eq!(get::<u8>(base + at), 0xe8);
                assert_eq!(!image::matches(base, at, &old), super::super::enabled("LARP_DEPTH_COPY"));
            }
        }
    }

    fn request() -> Request {
        Request { ctx: 1, views: [2, 3], size: [384, 384, 6] }
    }

    #[test]
    fn deferred_only_unwraps_the_retail_graphics_receiver() {
        let mut table = [0usize; 45];
        table[0x160 / 8] = 0x1000 + METHOD;
        let receiver = [table.as_ptr() as usize, 0xabcd];
        // SAFETY: synthetic receiver with a live graphics method slot.
        unsafe {
            assert_eq!(graphics_context(receiver.as_ptr() as usize, 0x1000), 0xabcd);
            assert_eq!(graphics_context(receiver.as_ptr() as usize, 0x2000), 0);
        }
    }

    #[test]
    fn every_mask_has_to_cover_every_slice() {
        for n in 1..=8 {
            let r = Request { size: [384, 384, n], ..request() };
            for mask in 0..=255u8 {
                assert!(r.whole(0, mask));
                assert_eq!(r.whole(1, mask), (0..n).all(|s| mask & (1 << s) != 0));
                assert!(!r.whole(2, mask));
            }
        }
        for size in [[0, 384, 6], [384, 0, 6], [383, 384, 6], [384, 386, 6], [384, 384, 0], [384, 384, 9], [32, 32, u32::MAX]] {
            assert!(!Request { size, ..request() }.whole(0, 255));
        }
        for views in [[0, 2], [1, 0], [2, 2]] {
            assert!(!Request { views, ..request() }.whole(0, 0));
        }
        assert!(!Request { ctx: 0, ..request() }.whole(0, 0));
    }

    #[test]
    fn one_dispatch_on_the_recording_thread_even_when_nested_or_skipped() {
        let value = scoped(Some(request()), || {
            scoped(None, || assert!(PENDING.take().is_none()));
            scoped(Some(Request { ctx: 42, ..request() }), || assert_eq!(PENDING.get().unwrap().ctx, 42));
            std::thread::spawn(|| assert!(PENDING.take().is_none())).join().unwrap();
            assert_eq!(PENDING.take().unwrap().ctx, 1);
            assert!(PENDING.take().is_none());
            19
        });
        assert_eq!(value, 19);
        scoped(Some(request()), || {});
        assert!(PENDING.take().is_none());
    }

    const SRV: [u32; 10] = [56, 5, 0x1688, 0, 0, 1, 0, 6, 0, 0];
    const UAV: [u32; 10] = [56, 5, 0, 0, 6, 0, 0, 0, 0, 0];
    const DESC: [u32; 14] = [3, 0, 0, 0, 384, 0, 384, 0x10006, 53, 1, 0, 0, DEPTH | UNORDERED, 0];

    #[test]
    fn requires_the_full_unmodified_depth_plane() {
        assert!(whole_view(None, false, 6));
        assert!(whole_view(Some(SRV), false, 6));
        assert!(whole_view(Some(UAV), true, 6));
        for (index, value) in [(0, 41), (1, 4), (2, 0x1689), (4, 1), (5, 2), (6, 1), (7, 5), (8, 1), (9, 1)] {
            let mut srv = SRV;
            srv[index] = value;
            assert!(!whole_view(Some(srv), false, 6));
        }
        for (index, value) in [(0, 57), (1, 4), (2, 1), (3, 1), (4, 5), (5, 1)] {
            let mut uav = UAV;
            uav[index] = value;
            assert!(!whole_view(Some(uav), true, 6));
        }
        let mut single = [0; 10];
        single[..2].copy_from_slice(&[56, 4]);
        assert!(whole_view(Some(single), true, 1));
        single[2] = 0x1688;
        single[5] = u32::MAX;
        assert!(whole_view(Some(single), false, 1));
    }

    #[test]
    fn bound_native_records_must_be_current_distinct_and_identical_in_shape() {
        let name = |object| Name { object, turn: 3 };
        let mut records =
            [records::of_object(false, name(11), Some(&SRV), 1).unwrap(), records::of_object(true, name(12), Some(&UAV), 2).unwrap()];
        let mut textures = [[0usize; 9]; 2];
        let mut views = [[0usize; 4]; 2];
        for (i, tex) in textures.iter_mut().enumerate() {
            tex[2] = 0x980;
            tex[4] = 11 + i;
            tex[7] = 384 | 384 << 16 | 6 << 32;
            views[i] = [0, tex.as_mut_ptr() as usize, 0, records[i].as_mut_ptr() as usize];
        }
        let mut memory = vec![0usize; 0x12800 / 8];
        let ctx = memory.as_mut_ptr() as usize;
        let r = Request { ctx, views: views.each_ref().map(|v| v.as_ptr() as usize), ..request() };
        let slots = [4, 8];
        let groups = [12, 12, 6];
        let read = |context, counts, indices, desc, address| {
            // SAFETY: views, records, textures and graphics context above stay live.
            unsafe {
                pair(r, context, counts, indices, |n| match n {
                    Name { object: 11, turn: 3 } => Some(What::Texture { desc: DESC, address: 1 }),
                    Name { object: 12, turn: 3 } => Some(What::Texture { desc, address }),
                    _ => None,
                })
            }
        };
        let valid = || read(ctx, groups, slots, DESC, 2);
        assert!(valid().is_none());
        memory[at::SHADER / 8 + 1] = r.views[0];
        memory[at::UNORDERED / 8 + 2] = r.views[1];
        assert_eq!(valid(), Some([views[0][1], views[1][1]]));
        assert!(read(ctx + 8, groups, slots, DESC, 2).is_none());
        assert!(read(ctx, groups, [u16::MAX, 8], DESC, 2).is_none());
        assert!(read(ctx, groups, slots, DESC, 1).is_none());
        for counts in [[11, 12, 6], [12, 11, 6], [12, 12, 5]] {
            assert!(read(ctx, counts, slots, DESC, 2).is_none());
        }
        for (index, value) in
            [(0, 4), (4, 768), (6, 192), (7, 0x20006), (7, 0x10003), (8, 19), (8, 39), (9, 2), (10, 1), (12, DEPTH), (12, UNORDERED)]
        {
            let mut desc = DESC;
            desc[index] = value;
            assert!(read(ctx, groups, slots, desc, 2).is_none());
        }
        memory[at::CALLBACK / 8] = 1;
        for at in [at::PENDING, at::DISPATCH_BITS] {
            memory[at / 8] = engine::CALL_BACK as usize;
            assert!(valid().is_none());
            memory[at / 8] = 0;
        }
        memory[at::SHADER_LAZY / 8] = 1 << 16;
        assert!(valid().is_none());
        memory[at::SHADER_LAZY / 8] = 0;
        for (index, value) in [(2, 0), (4, 0), (4, 11), (7, 0)] {
            let old = std::mem::replace(&mut textures[1][index], value);
            assert!(valid().is_none());
            textures[1][index] = old;
        }
        // SAFETY: the mock records are writable for the entire call.
        unsafe {
            put(views[1][3], records::of_object(true, name(11), Some(&UAV), 2).unwrap());
            put(views[1][1] + 0x20, 11usize);
            assert!(valid().is_none());
            put(views[1][1] + 0x20, 12usize);
            put(views[1][3], records::of_object(true, Name { object: 12, turn: 2 }, Some(&UAV), 2).unwrap());
            assert!(valid().is_none());
            put(views[1][3], records::of_object(false, name(12), Some(&SRV), 2).unwrap());
            assert!(valid().is_none());
        }
    }

    #[test]
    fn d16_and_pending_or_active_twins() {
        check_transfers(false);
    }

    #[test]
    #[ignore = "GPU timestamp microbenchmark, run without the debug layer"]
    fn transfer_cost() {
        check_transfers(true);
    }

    /// Record the tracker operations used by transfer::texels for a whole
    /// resource, with the more conservative memory() wait after the copy.
    /// For comparison, emit the original hand-offs without the dispatch.
    fn check_transfers(time: bool) {
        use crate::render::recorder::Recorder;
        use std::sync::Arc;

        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = testgpu::Gpu::get() else {
            assert!(!time && !debug, "test needs a D3D12 device");
            return;
        };
        if debug {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
        }
        let textures = Textures::new(&gpu.device).unwrap();
        let shape = Shape::of(&DESC);
        let src = Arc::new(textures.make(Shape { flags: DEPTH, format: 55, ..shape }).unwrap());
        let dst = Arc::new(textures.make(shape).unwrap());
        assert_eq!((src.format, dst.format), (53, 53));
        textures.give_twins(&dst);
        assert!(dst.twins().is_some());

        // One 384x384 slice contains every D16 value. Zero it on the
        // destination before each trial to catch missed or stale copies.
        let data: Vec<u8> = (0..384 * 384).flat_map(|i| (i as u16).wrapping_mul(311).to_le_bytes()).collect();
        let bytes = data.len() as u64;
        let rows = testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&rows, 0, &data);
        gpu.copy_rows(&src.resource, &rows, DXGI_FORMAT_R16_TYPELESS, [384; 2], 768, true);

        // Use the actual tracker type exposed by Recorder. Start with no
        // states, as on a fresh list. The empty visit touches nothing.
        fn empty<T: Default>(_: fn(&Recorder) -> &T) -> T {
            T::default()
        }
        let mut tracker = empty(|r| &r.tracker);
        // SAFETY: layouts::Range consists of three [u32; 2] fields.
        let mut all = unsafe { std::mem::zeroed() };
        tracker.visit(&dst, all);
        all.mips = [0, 1];
        all.slices = [0, shape.depth];
        all.planes = [0, 1];

        let mut record = |list: &ID3D12GraphicsCommandList7, direct: bool, before: bool, after: bool| {
            let start = tracker.counts.handed;
            tracker.enter(false);
            tracker.state(&dst, all, true, true);
            if before || !direct {
                tracker.emit_said(list);
            }
            if direct {
                tracker.visit(&dst, all);
                tracker.visit(&src, all);
                tracker.emit_transfer(list);
                // SAFETY: matching D16 maps, brought to COMMON above.
                unsafe { list.CopyResource(&dst.resource, &src.resource) };
                tracker.wrote(&dst);
                tracker.after_visit(&dst, all);
                tracker.after_visit(&src, all);
                tracker.memory();
                if after {
                    tracker.emit_said(list);
                }
            }
            tracker.state(&dst, all, false, true);
            tracker.leave();
            tracker.emit(list);
            let trips = if direct { u64::from(before) + u64::from(after) } else { 1 };
            assert_eq!(tracker.counts.handed - start, 2 * trips);
        };

        for (before, after) in [(false, false), (true, false), (false, true), (true, true)] {
            gpu.write_buffer(&rows, 0, &vec![0; data.len()]);
            gpu.copy_rows(&dst.resource, &rows, DXGI_FORMAT_R16_TYPELESS, [384; 2], 768, true);
            gpu.run(|list| record(list, true, before, after));
            gpu.copy_rows(&dst.resource, &rows, DXGI_FORMAT_R16_TYPELESS, [384; 2], 768, false);
            assert!(gpu.read_buffer(&rows, 0, bytes) == data, "before={before}, after={after}");
        }
        if time {
            measure(&gpu, |list, direct| record(list, direct, false, false));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    fn measure(gpu: &testgpu::Gpu, mut record: impl FnMut(&ID3D12GraphicsCommandList7, bool)) {
        const REPS: u32 = 16;
        let times = testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: two timestamp slots, a 16-byte destination and a fence
        // before readback and reuse of the heap.
        unsafe {
            let mut heap: Option<ID3D12QueryHeap> = None;
            gpu.device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap)
                .unwrap();
            let heap = heap.unwrap();
            let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
            let mut samples = [[0.0; 9]; 2];
            for i in 0..10 {
                for path in [i % 2, 1 - i % 2] {
                    gpu.run(|l| {
                        l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        for _ in 0..REPS {
                            record(l, path == 1);
                        }
                        l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                    });
                    let data = gpu.read_buffer(&times, 0, 16);
                    let tick = |i| u64::from_le_bytes(data[i..i + 8].try_into().unwrap());
                    if i != 0 {
                        samples[path][i - 1] = (tick(8) - tick(0)) as f64 * 1e6 / rate / f64::from(REPS);
                    }
                }
            }
            for row in &mut samples {
                row.sort_by(f64::total_cmp);
            }
            println!("384x384x6 D16 GPU median, microseconds per map: twin transfers {:.3}, whole copy {:.3}", samples[0][4], samples[1][4]);
        }
    }
}
