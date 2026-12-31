//! The card's own builder of structures, made ready while the game loads (`docs/PC_RENDER.md`, "Structures for rays").
//!
//! Direct3D has no call to make it. AMD's driver compiles a program of its builder when a list first records a build that needs it, on the
//! thread that records, at the wait that ends the batch. EngineHook measured 2.9 s in the first build of the game, once, and 0.2 s of them were two
//! programs of its own (ours are made in [`Rays::new`]). So the kinds of builds the game asks for are recorded here on a thread of their own, with
//! the recorder's flags and waits ([`Inputs::wanted`], [`Rays::again`], [`rays::build_barrier`]), into a list that is closed and dropped.
//!
//! **That list never goes to a queue.** The card does nothing, and the game's structures and their books are not touched. The addresses in it lie in
//! buffers of this module that live as long as the list, because a list is checked while it is recorded.
//!
//! Nothing depends on it: a build that comes sooner, or of another kind, compiles what it lacks as before. Only AMD's cards get any of this. On
//! all others there is no thread, no buffer and no list. `LARP_PC_RT_BUILD_WARM=0`: nowhere.
//!
//! After EngineHook's `acceleration/warm.rs` (`start`, `warm`, `batch_end`; GPL-3.0-or-later).
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::card::Radeon;
use super::field::ALIGN;
use super::pt::reservoir::{allocate_buffer, buffer_desc};
use super::rays::{self, ALLOW_COMPACTION, ALLOW_UPDATE, BOTTOM, Edge, FAST_BUILD, FAST_TRACE, FLOATS_3, Geometry, Inputs, NUMBERS_16, Rays, TOP};
use crate::d3d::err;

const MINIMIZE_MEMORY: u32 = 0x10;

/// The flags the engine builds geometry with, those that come first in front: meshes that stand still, those of the game's files, those that move.
const OF_GEOMETRY: [u32; 8] = [
    FAST_TRACE | ALLOW_COMPACTION,
    FAST_TRACE | MINIMIZE_MEMORY,
    FAST_TRACE | ALLOW_UPDATE,
    FAST_BUILD | ALLOW_UPDATE,
    ALLOW_UPDATE,
    FAST_TRACE | ALLOW_UPDATE | ALLOW_COMPACTION,
    FAST_BUILD | ALLOW_UPDATE | ALLOW_COMPACTION,
    FAST_TRACE,
];
/// The same for instances.
const OF_INSTANCES: [u32; 3] = [FAST_TRACE, FAST_BUILD, 0];

/// The mesh in the recorded builds, about as big as the game's are on average.
const CORNERS: u32 = 4096;
const TRIANGLES: u32 = 4096;
const CORNER_BYTES: u64 = 12;
/// Its corners, and their numbers behind them. (Nobody writes or reads any of it.)
const NUMBERS_AT: u64 = CORNER_BYTES * CORNERS as u64;
const MESH_BYTES: u64 = NUMBERS_AT + 2 * 3 * TRIANGLES as u64;

/// A kind of build: what of, the flags for the card's builder, and those it is brought up to date with, if it ever is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    of: u32,
    flags: u32,
    again: Option<u32>,
}

/// What the recorder makes of the engine's flags, each kind once. `again`: [`Rays::again`].
fn kinds(again: impl Fn(u32) -> u32) -> Vec<Kind> {
    let mut all: Vec<Kind> = Vec::new();
    for (of, flags) in OF_GEOMETRY.map(|flags| (BOTTOM, flags)).into_iter().chain(OF_INSTANCES.map(|flags| (TOP, flags))) {
        let flags = Inputs::new(of, flags, 1, 0).wanted();
        if !all.iter().any(|k| (k.of, k.flags) == (of, flags)) {
            all.push(Kind { of, flags, again: (flags & ALLOW_UPDATE != 0).then(|| again(flags)) });
        }
    }
    all
}

/// Whether there is anything to make ready. (`asked` is not even looked at on another maker's card.)
fn needed(radeon: Option<Radeon>, on: bool, asked: impl FnOnce() -> bool) -> bool {
    radeon.is_some() && on && asked()
}

/// Begins, if this card's driver needs it, and returns at once. Call it behind [`Rays::new`], whose own first build would wait for the driver
/// otherwise while this has it.
pub(super) fn start(device: &ID3D12Device, rays: &Rays) {
    if !needed(super::card::radeon(), rays.on(), || super::dlss_inputs::says("LARP_PC_RT_BUILD_WARM")) {
        return;
    }
    let (device, kinds) = (device.clone(), kinds(|flags| rays.again(flags)));
    // (Of ordinary rank: the driver may hold a lock meanwhile that the game's own first build comes to.)
    let work = move || {
        let began = Instant::now();
        let done = record(&device, &kinds);
        let ms = began.elapsed().as_millis() as u64;
        match done {
            Ok(took) => {
                let longest_ms = took.iter().max().map_or(0, |t| t.as_millis() as u64);
                tracing::info!(ms, longest_ms, kinds = kinds.len(), "PC renderer: the driver's builder of structures for rays was made ready beside the loading");
            }
            Err(why) => tracing::warn!(ms, why, "PC renderer: the driver's builder of structures for rays is not ready, the first builds may take long"),
        }
    };
    if let Err(e) = std::thread::Builder::new().name("pc-rays-warm".into()).spawn(work) {
        tracing::warn!("PC renderer: no thread to make the driver's builder of structures ready: {e}");
    }
}

/// Records every kind of build into a list that is closed and dropped. How long each took.
fn record(device: &ID3D12Device, kinds: &[Kind]) -> Result<Vec<Duration>, String> {
    let own: ID3D12Device5 = device.cast().map_err(err("the device's ray tracing"))?;
    let formats = u64::from(NUMBERS_16) | u64::from(FLOATS_3) << 32;
    let counts = u64::from(3 * TRIANGLES) | u64::from(CORNERS) << 32;
    let opaque = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE.0 as u64;
    let mesh = Geometry([opaque << 32, 0, formats, counts, 0, 0, CORNER_BYTES]);

    // (Sizes come from counts and formats: any address does.)
    let anywhere = [mesh.for_card([0, ALIGN, ALIGN])];
    let [mut room, mut notes_room] = [0; 2];
    for k in kinds {
        let [bytes, build, update] = rays::ask(&own, &rays::inputs(k.of, k.flags, 1, ALIGN, &anywhere));
        room = room.max(bytes);
        notes_room = notes_room.max(build).max(update);
    }
    // One buffer for each way of use: what is only read (the mesh, or one instance), the builder's notes with a smaller size behind them, and a structure
    // with its smaller copy behind it.
    let source = rays::own_buffer(device, MESH_BYTES)?;
    let notes = rays::own_buffer(device, notes_room + ALIGN)?;
    let desc = buffer_desc(2 * room, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let built = allocate_buffer(device, &desc, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE)
        .map_err(|e| format!("room for a structure: {e:?}"))?;
    // SAFETY: plain queries. (The buffers themselves stay until this returns.)
    let [source, notes, to] = [&source, &notes, &built].map(|buffer| unsafe { buffer.GetGPUVirtualAddress() });
    let geometry = [mesh.for_card([0, source + NUMBERS_AT, source])];

    // SAFETY: a list of our own, which goes before the buffers it names and is never submitted; descriptions that live for each call.
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(err("an allocator"))?;
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).map_err(err("a list"))?;
        let build = |of: u32, flags: u32, from: u64| {
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: to,
                Inputs: rays::inputs(of, flags, 1, source, &geometry),
                SourceAccelerationStructureData: from,
                ScratchAccelerationStructureData: notes,
            };
            let size = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: notes + notes_room,
                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
            };
            let asks = from == 0 && flags & ALLOW_COMPACTION != 0;
            list.BuildRaytracingAccelerationStructure(&desc, asks.then_some(std::slice::from_ref(&size)));
            // (This is where the driver makes its dispatches of the builds in front.)
            rays::build_barrier(&list, Edge::Built, false);
        };
        let mut took = Vec::with_capacity(kinds.len());
        for k in kinds {
            let began = Instant::now();
            build(k.of, k.flags, 0);
            if k.flags & ALLOW_COMPACTION != 0 {
                list.CopyRaytracingAccelerationStructure(to + room, to, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT);
                rays::build_barrier(&list, Edge::Compacted, false);
            }
            if let Some(again) = k.again {
                build(k.of, again, to);
            }
            took.push(began.elapsed());
        }
        list.Close().map_err(err("the list of builds nobody runs"))?;
        Ok(took)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    const PERFORM_UPDATE: u32 = 0x20;

    #[test]
    fn only_amds_cards_with_rays_get_it_and_the_switch_turns_it_off() {
        for card in [Radeon::Rdna2, Radeon::Rdna3, Radeon::Later] {
            assert!(needed(Some(card), true, || true));
            assert!(!needed(Some(card), true, || false), "LARP_PC_RT_BUILD_WARM=0");
            assert!(!needed(Some(card), false, || panic!("nothing is built: nothing is asked")));
        }
        assert!(!needed(None, true, || panic!("another maker's card: nothing is asked")));
    }

    #[test]
    fn each_kind_is_recorded_once_with_the_flags_the_recorder_uses() {
        let all = kinds(|flags| flags | PERFORM_UPDATE);
        for (i, k) in all.iter().enumerate() {
            assert!(!all[..i].contains(k), "{k:?} twice");
            assert_ne!(k.flags & (FAST_TRACE | FAST_BUILD), FAST_TRACE | FAST_BUILD, "{k:?} asks for both");
            assert_eq!(k.flags, Inputs::new(k.of, k.flags, 1, 0).wanted());
            assert_eq!(k.again, (k.flags & ALLOW_UPDATE != 0).then_some(k.flags | PERFORM_UPDATE));
            // (On AMD's cards one of instances is never brought up to date: `Rays::may_be_updated`.)
            assert!(k.of == BOTTOM || k.again.is_none() && k.flags & ALLOW_COMPACTION == 0);
        }
        for flags in OF_GEOMETRY {
            assert!(all.iter().any(|k| (k.of, k.flags) == (BOTTOM, flags)), "{flags:#x}");
        }
        // The recorder has instances built to be traced fast where the engine asks for a fast build, so the driver is asked for that.
        for flags in OF_INSTANCES {
            let wanted = Inputs::new(TOP, flags, 1, 0).wanted();
            assert!(all.iter().any(|k| (k.of, k.flags) == (TOP, wanted)), "{flags:#x}");
        }
    }

    /// The debug layer judges a list while it is recorded, so it judges this one too (`TEQUILA_D3D_DEBUG=1`).
    /// (Its flags and addresses. It says nothing of the state of the buffer a structure lies in.)
    fn records_cleanly(gpu: &Gpu, name: &str) {
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
        }
        if crate::render::card::rays_of(&gpu.device) < D3D12_RAYTRACING_TIER_1_1.0 {
            println!("{name}: traces no rays");
            return;
        }
        // (As on a card whose updates carry every flag, and as on one of NVIDIA's.)
        for keeps in [u32::MAX, !ALLOW_COMPACTION] {
            let kinds = kinds(|flags| flags & keeps | PERFORM_UPDATE);
            for _ in 0..2 {
                let began = Instant::now();
                let took = record(&gpu.device, &kinds).expect("every kind is recorded");
                println!("{name}: {:?} in all, each kind {took:?}", began.elapsed());
                assert_eq!(took.len(), kinds.len());
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn every_kind_is_recorded_on_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        records_cleanly(&gpu, "the card");
    }

    #[test]
    fn every_kind_is_recorded_on_the_software_device() {
        // (Turns the debug layer on if it is asked for.)
        drop(Gpu::get());
        let Some(gpu) = crate::render::files_card::upload_test_gpu() else { return };
        records_cleanly(&gpu, "WARP");
        // The layer does look at a list nobody runs: a build that asks for both preferences is told of.
        if gpu.device.cast::<ID3D12InfoQueue>().is_ok() {
            let both = Kind { of: BOTTOM, flags: FAST_TRACE | FAST_BUILD, again: None };
            let recorded = record(&gpu.device, &[both]);
            let said = gpu.complaints();
            println!("a build of both preferences: {recorded:?}, {said:?}");
            assert!(!said.is_empty());
        }
    }

    #[test]
    fn no_list_of_this_module_can_reach_a_queue() {
        let module = include_str!("rays_warm.rs").split("#[cfg(test)]").next().unwrap_or_default();
        assert!(module.contains("fn record("));
        for word in ["CommandQueue", "ExecuteCommandLists", "Submission", "Signal("] {
            assert!(!module.contains(word), "{word}");
        }
    }
}
