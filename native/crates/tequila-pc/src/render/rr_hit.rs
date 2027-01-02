//! How far mirrored light went, kept for Ray Reconstruction where the engine has it for a moment only.
//!
//! When the program that lays its reflections over those of the frames before ([`RESOLVE`]) runs, one of the textures it reads has that distance in
//! red, already smoothed by the engine's own filter; later in the frame other textures lie in the same memory. So it is copied right behind that
//! dispatch. At half the size, only the corner at the top left is in use: the program's constants say how large the reflections are. From Tequila's
//! `crates/larp-gpu/src/rrhit.rs`, after larp-more-better v0.6.3 and rickestrickster's larp (GPL-3.0-or-later).
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::held;
use super::dlss_inputs::says;
use super::engine::Pipe;
use super::passes::{Is, texture, turn_batch};
use super::recorder::Recorder;
use super::records::Says;
use super::rr::Cache;
use super::textures::Tex;

pub(super) const RESOLVE: u64 = 0x7188_3e40_620a_567a;
/// Where the texture is among what the program is given, and the constants that begin with how large the reflections are.
const DISTANCE: (u8, u32) = (1, 2);
const SIZE: (u8, u32) = (0, 129);
const DEPTH: (u8, u32) = (0, 94);
/// For so many frames it still counts: lists of a frame are recorded beside each other, so what is told may be of the frame before, while the card
/// has this frame's in the same texture by then.
const FRESH: u64 = 4;

struct Kept {
    size: [u32; 2],
    format: DXGI_FORMAT,
    /// Of which depth and in which frame; none: the last such dispatch left nothing.
    of: Option<(u32, u64)>,
}

static KEPT: Mutex<Cache<Kept, ID3D12Resource>> = Mutex::new(Cache::new());

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    let done = held(&KEPT).poll(retire, pressure, through);
    drop(done);
}

fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_RR_HIT_DISTANCE"))
}

/// The part of a texture so large that is in use. Without the engine's word only one that is smaller than the picture is known to be all in use.
fn in_use(texture: [u32; 2], said: Option<[f32; 2]>, picture: Option<[u32; 2]>) -> Option<[u32; 2]> {
    if texture.contains(&0) {
        return None;
    }
    if let Some(said) = said
        && (0..2).all(|i| said[i].is_finite() && said[i] >= 1.0 && said[i] <= texture[i] as f32 + 0.5)
    {
        return Some([0, 1].map(|i| (said[i].round() as u32).clamp(1, texture[i])));
    }
    let picture = picture?;
    (0..2).all(|i| texture[i] <= picture[i].div_ceil(2)).then_some(texture)
}

/// A texture of ours for that, at home.
fn place(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Result<Arc<ID3D12Resource>, String> {
    let mut kept = held(&KEPT);
    if let Some(there) = kept.acquire(|k| k.size == size && k.format == format) {
        return Ok(there);
    }
    let made = texture(device, size, format)?;
    tracing::info!("Ray Reconstruction: how far mirrored light went is kept, {}x{} (format {})", size[0], size[1], format.0);
    Ok(kept.install(Kept { size, format, of: None }, made))
}

/// The last one kept for a picture with this depth: the texture, which is at home, its format, and how large it is.
pub(super) fn kept(depth: u32, now: u64) -> Option<(Arc<ID3D12Resource>, DXGI_FORMAT, [u32; 2])> {
    let kept = held(&KEPT);
    let (one, texture) = kept.current.as_ref()?;
    let (of, frame) = one.of?;
    (of == depth && now.abs_diff(frame) <= FRESH).then(|| (texture.clone(), one.format, one.size))
}

impl Recorder {
    /// [`RESOLVE`] was just dispatched.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    pub(super) unsafe fn keep_distance(&mut self, pipe: Pipe) {
        if !wanted() || !super::rr::on() || !super::dlss::may_reconstruct() {
            return;
        }
        let r = self.shared();
        super::rr::watch(r);
        let now = r.space.frames();
        // SAFETY: the caller's, all the way down.
        unsafe {
            let mut seen = |(slot, entry): (u8, u32)| match self.says(pipe, slot, entry) {
                Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            };
            let (from, depth) = (seen(DISTANCE), seen(DEPTH));
            let said = match self.says(pipe, SIZE.0, SIZE.1) {
                Some(Says::Constant { address, size }) if size >= 8 => {
                    let mut bytes = [0u8; 8];
                    let read = r.space.read(r.space.title_address(address), bytes.as_mut_ptr(), 8);
                    read.then(|| [0, 4].map(|i| f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])))
                }
                _ => None,
            };
            let size = |t: &Arc<Tex>| [t.title.width as u32, t.title.height];
            let format = |t: &Arc<Tex>| [10, 54, 41].into_iter().find(|&f| t.view_format(0, false, 0) == Some(f)).map(|f| DXGI_FORMAT(f as i32));
            let found = from.as_ref().zip(depth.as_ref()).and_then(|(from, depth)| Some((from, depth, format(from)?, in_use(size(from), said, Some(size(depth)))?)));
            let ours = found.and_then(|(from, depth, format, size)| Some((from, depth, size, place(&r.device, size, format).ok()?)));
            let Some((from, depth, size, ours)) = ours else {
                if let Some((kept, _)) = &mut held(&KEPT).current {
                    kept.of = None;
                }
                return r.why("Ray Reconstruction: how far mirrored light went is not where it was looked for");
            };
            // Keep the lease across aside_at: the list may not even be open when place returns.
            let done = self.aside_at(std::slice::from_ref(from), &[], |list| copy(list, &from.resource, &ours, size));
            if let Some((kept, _)) = held(&KEPT).current.as_mut().filter(|(_, t)| Arc::ptr_eq(t, &ours)) {
                kept.of = done.then_some((depth.id, now));
            }
        }
    }
}

/// Copies the corner of `from` that is in use. Both are at home, before and after.
///
/// # Safety
/// An open list; both textures stay until it has run, and are of one format.
pub(super) unsafe fn copy(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource, size: [u32; 2]) {
    // SAFETY: the caller's.
    unsafe { copies(list, [(from, to)], size) };
}

/// Copy independent snapshots together, including a raw trace's distances and owners.
///
/// # Safety
/// As for [`copy`]. Destinations must be distinct and may not alias any source.
pub(super) unsafe fn copies<const N: usize>(list: &ID3D12GraphicsCommandList7, pairs: [(&ID3D12Resource, &ID3D12Resource); N], size: [u32; 2]) {
    let place = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody counts.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    };
    let part = D3D12_BOX { left: 0, top: 0, front: 0, right: size[0], bottom: size[1], back: 1 };
    // The sources are readable in COMMON on both direct and compute lists.
    turn_batch(list, &pairs.map(|(_, to)| (to, Is::Home, Is::CopiedInto)));
    for (from, to) in pairs {
        // SAFETY: the caller's.
        unsafe { list.CopyTextureRegion(&place(to), 0, 0, 0, &place(from), Some(&part)) };
    }
    turn_batch(list, &pairs.map(|(_, to)| (to, Is::CopiedInto, Is::Home)));
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn paired_snapshots_survive_direct_and_compute_copies() {
        use crate::render::testgpu::{Gpu, committed};

        let Some(gpu) = Gpu::get() else { return };
        let device = &gpu.device;
        let formats = [DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT];
        let size = [2, 1];
        let [source, middle, result] = [(); 3].map(|_| formats.map(|f| texture(device, size, f).unwrap()));
        let data = [[1, 2, 3, 4, 5, 6, 7, 8], [8, 7, 6, 5, 4, 3, 2, 1]];
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        for i in 0..2 {
            gpu.write_buffer(&buffer, 0, &data[i]);
            gpu.copy_rows(&source[i], &buffer, formats[i], size, 256, true);
        }
        // SAFETY: each pair has distinct textures of matching sizes and formats.
        // The direct queue finishes before the compute queue reads the snapshots.
        unsafe {
            gpu.run(|list| copies(list, [0, 1].map(|i| (&source[i], &middle[i])), size));
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &allocator, None).unwrap();
            copies(&list, [0, 1].map(|i| (&middle[i], &result[i])), size);
            list.Close().unwrap();
            gpu.execute_beside(&list);
        }
        for i in 0..2 {
            gpu.copy_rows(&result[i], &buffer, formats[i], size, 256, false);
            assert_eq!(gpu.read_buffer(&buffer, 0, 8), data[i]);
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }

    /// As if [`Recorder::keep_distance`] had kept this.
    pub(in super::super) fn keep(texture: Option<(&ID3D12Resource, DXGI_FORMAT, [u32; 2])>, depth: u32, frame: u64) {
        let current = texture.map(|(t, format, size)| (Kept { format, size, of: Some((depth, frame)) }, Arc::new(t.clone())));
        let old = std::mem::replace(&mut held(&KEPT).current, current);
        drop(old);
    }

    #[test]
    fn reflection_retirement_waits_for_the_late_writer_and_the_reader() {
        let mut cache = Cache::new();
        let writer = cache.install(Kept { size: [1280, 720], format: DXGI_FORMAT_R16_FLOAT, of: None }, 1);
        let reader = cache.acquire(|_| true).unwrap();
        assert!(cache.poll(true, true, |_| panic!("writer has no list yet")).is_empty());
        assert!(cache.acquire(|_| true).is_none());
        let new = cache.install(Kept { size: [1920, 1080], format: DXGI_FORMAT_R16_FLOAT, of: None }, 2);
        let opened = Instant::now();
        drop(writer);
        assert!(cache.poll(true, false, |_| panic!("reader may still open a list")).is_empty());
        drop(reader);
        assert!(cache.poll(true, false, |cutoff| cutoff < opened).is_empty());
        assert_eq!(cache.poll(true, false, |_| true), [Arc::new(1)]);
        assert!(Arc::ptr_eq(&cache.acquire(|_| true).unwrap(), &new));
    }

    #[test]
    fn the_part_in_use_is_what_the_engine_says_and_never_guessed_wrong() {
        let all = [1920, 1080];
        assert_eq!(in_use(all, Some([960.0, 540.0]), Some(all)), Some([960, 540]));
        assert_eq!(in_use(all, Some([1920.0, 1080.0]), Some(all)), Some(all));
        assert_eq!(in_use([960, 540], None, Some(all)), Some([960, 540]));
        for said in [None, Some([f32::NAN, 1080.0]), Some([4096.0, 2160.0]), Some([0.0, 0.0])] {
            assert_eq!(in_use(all, said, Some(all)), None);
        }
        assert_eq!(in_use([0, 1080], Some([960.0, 540.0]), None), None);
    }
}
