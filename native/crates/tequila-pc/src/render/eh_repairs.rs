// SPDX-License-Identifier: GPL-3.0-or-later
//! No barrier on the copying queue (`docs/PC_RENDER.md`, "The files' textures"), after EngineHook `dfd0ad8` (GPL-3.0-or-later): `record_global` in
//! `texture/layout.rs`, `Section::apart_after` and `Order::cut_between` in `resource/upload_order.rs`. EngineHook names Kestrel Next and leonida for it.
//!
//! A texture that gets finer takes the levels it has already from the older one, and the older one may have been filled a moment ago. A barrier stood
//! in the copying queue's list for that, in front of every such texture, whether the older one was filled in that list or long before. Other projects
//! saw AMD's copy engine hang at barriers there, and each holds up all copies behind it (`what_barriers_cost_the_queue_that_copies`). Between two calls
//! of `ExecuteCommandLists` on one queue none is needed: the first is through, and what it wrote is there, before the second begins. So a list ends
//! where its next job copies out of a texture that the same list fills ([`cut`], [`follows`]), and no list has a barrier.
//!
//! A list more costs the thread that sends it far more than a barrier. So jobs that wait for the same end go together ([`gathered`]): 64 textures
//! that get finer twice at a time make two lists and not 65.
//!
//! `LARP_PC_EH_REPAIRS=0`: one list, with the barriers, as before.
use std::collections::HashSet;
use std::hash::BuildHasherDefault;
use std::sync::OnceLock;

use super::fast::{Map, Sum};

/// See the module.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_EH_REPAIRS"))
}

/// What a job of a list does; textures by their addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Copies {
    pub(super) handle: u64,
    /// It copies levels out of this one ...
    pub(super) from: Option<usize>,
    /// ... into this one,
    pub(super) into: usize,
    /// ... or only waits until another job has filled that.
    pub(super) fills: bool,
}

/// The first of `jobs` that copies out of a texture one before it fills: it begins another list. None: all go in one.
pub(super) fn cut(jobs: impl Iterator<Item = Copies> + Clone) -> Option<usize> {
    // (Mostly the textures are new, and nothing is copied out of any.)
    let last = jobs.clone().enumerate().filter(|(_, j)| j.from.is_some()).last()?.0;
    let mut filled = HashSet::<usize, BuildHasherDefault<Sum>>::default();
    jobs.take(last + 1).position(|j| {
        let after = j.from.is_some_and(|from| filled.contains(&from));
        filled.extend(j.fills.then_some(j.into));
        after
    })
}

/// Whether `next` can go behind `jobs` in their list.
pub(super) fn follows(mut jobs: impl Iterator<Item = Copies>, next: Copies) -> bool {
    next.from.is_none_or(|from| jobs.all(|j| !j.fills || j.into != from))
}

/// `jobs` in an order that makes as few lists as can be: first those that need nothing of the others, then those that need what these fill, and so on. A
/// handle's jobs stay in their order, and so do those that have to do with one texture. (The same holds for the jobs [`super::files_card::Card`] lets go
/// ahead of others.)
pub(super) fn gathered<J>(jobs: Vec<J>, copies: impl Fn(&J) -> Copies) -> Vec<J> {
    if cut(jobs.iter().map(&copies)).is_none() {
        return jobs;
    }
    let (mut handles, mut met, mut filled) = (Map::<u64, u32>::default(), Map::<usize, u32>::default(), Map::<usize, u32>::default());
    let mut all: Vec<(u32, J)> = jobs
        .into_iter()
        .map(|job| {
            let j = copies(&job);
            let behind = j.from.and_then(|from| filled.get(&from)).map_or(0, |turn| turn + 1);
            let with = [handles.get(&j.handle), met.get(&j.into), j.from.and_then(|from| met.get(&from))];
            let turn = with.into_iter().flatten().fold(behind, |turn, &t| turn.max(t));
            handles.insert(j.handle, turn);
            j.from.into_iter().chain([j.into]).for_each(|t| _ = met.insert(t, turn));
            if j.fills {
                filled.insert(j.into, turn);
            }
            (turn, job)
        })
        .collect();
    all.sort_by_key(|&(turn, _)| turn);
    all.into_iter().map(|(_, job)| job).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (Of a handle of its own, the number of the texture.)
    fn upgrade(from: usize, into: usize) -> Copies {
        Copies { from: Some(from), ..new(into) }
    }

    fn new(into: usize) -> Copies {
        Copies { handle: into as u64, from: None, into, fills: true }
    }

    fn hit(into: usize) -> Copies {
        Copies { fills: false, ..new(into) }
    }

    fn cut_of(jobs: &[Copies]) -> Option<usize> {
        cut(jobs.iter().copied())
    }

    /// The lists `jobs` go in.
    fn lists(mut jobs: &[Copies]) -> Vec<&[Copies]> {
        let mut lists = Vec::new();
        while let Some(at) = cut_of(jobs) {
            let (list, rest) = jobs.split_at(at);
            lists.push(list);
            jobs = rest;
        }
        lists.push(jobs);
        lists
    }

    fn dice() -> impl FnMut(usize) -> usize {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        move |n| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % n
        }
    }

    #[test]
    fn a_list_ends_only_in_front_of_a_job_that_needs_what_it_fills() {
        assert_eq!(cut_of(&[]), None);
        assert_eq!(cut_of(&[new(1), new(2), new(3)]), None, "nothing is copied out of a texture");
        assert_eq!(cut_of(&[upgrade(1, 2), upgrade(3, 4), upgrade(5, 6)]), None, "the older ones were filled before this list");
        assert_eq!(cut_of(&[new(1), upgrade(1, 2)]), Some(1));
        assert_eq!(cut_of(&[new(1), new(2), upgrade(9, 3), upgrade(2, 4), upgrade(4, 5)]), Some(3), "the first of two");
        assert_eq!(cut_of(&[upgrade(1, 2), upgrade(1, 3)]), None, "two may copy out of one");
        assert_eq!(cut_of(&[upgrade(1, 1)]), None, "a job is not cut in two");
        assert_eq!(cut_of(&[hit(1), upgrade(1, 2)]), None, "the list that filled it is another one");
    }

    /// Any row of jobs, cut until nothing is left to cut: every job goes once and in its order, no list copies out of what it fills itself, and none ends
    /// before it has to.
    #[test]
    fn lists_have_every_job_in_order_and_are_as_long_as_they_can_be() {
        let (mut dice, mut cuts) = (dice(), 0);
        for _ in 0..4_000 {
            let textures = 2 + dice(24);
            let jobs: Vec<_> = (0..dice(70))
                .map(|_| match dice(4) {
                    0 => hit(dice(textures)),
                    1 => new(dice(textures)),
                    _ => upgrade(dice(textures), dice(textures)),
                })
                .collect();
            let clean = |list: &[Copies]| (0..list.len()).all(|i| list[i].from.is_none_or(|f| list[..i].iter().all(|j| !j.fills || j.into != f)));
            let lists = lists(&jobs);
            assert_eq!(lists.concat(), jobs);
            assert!(lists.iter().all(|list| clean(list) && (1..list.len()).all(|i| follows(list[..i].iter().copied(), list[i]))));
            for two in lists.windows(2) {
                assert!(!two[0].is_empty() && !clean(&[two[0], &two[1][..1]].concat()));
                assert!(!follows(two[0].iter().copied(), two[1][0]));
            }
            cuts += lists.len() - 1;
        }
        assert!(cuts > 1_000, "{cuts}");
    }

    #[test]
    fn textures_that_get_finer_twice_at_a_time_make_two_lists() {
        let jobs: Vec<_> = (0..64).flat_map(|n| [100 + n, 200 + n].map(|into| Copies { handle: n as u64, ..upgrade(into - 100, into) })).collect();
        assert_eq!(lists(&jobs).len(), 65, "one after the other");
        let ordered = gathered(jobs.clone(), |j| *j);
        let lists = lists(&ordered);
        assert_eq!(lists.iter().map(|l| l.len()).collect::<Vec<_>>(), [64, 64]);
        assert!(lists[0].iter().zip(lists[1]).all(|(first, then)| first.handle == then.handle && then.from == Some(first.into)));
        // Where nothing needs another job nothing changes its place.
        let jobs: Vec<_> = (0..64).map(|n| if n % 3 == 0 { hit(n) } else { upgrade(n, 100 + n) }).collect();
        assert_eq!(gathered(jobs.clone(), |j| *j), jobs);
    }

    /// Any jobs there can be (each fills a texture nobody had before; a hit is on one that some job, or an earlier list, has filled): all of them go, those
    /// of one handle and of one texture in their order, in no more lists than any such order needs.
    #[test]
    fn gathered_jobs_keep_every_order_that_counts() {
        let (mut dice, mut moved) = (dice(), 0);
        for _ in 0..2_000 {
            let handles = 1 + dice(12);
            // What each handle has. (The first ones were filled before.)
            let mut latest: Vec<usize> = (0..handles).collect();
            let mut textures = handles;
            let mut jobs = Vec::new();
            for _ in 0..dice(70) {
                let handle = dice(handles);
                let job = match dice(5) {
                    0 => hit(latest[dice(handles)]),
                    1 => new(textures),
                    _ => upgrade(latest[handle], textures),
                };
                textures += usize::from(job.fills);
                latest[handle] = job.into;
                jobs.push(Copies { handle: handle as u64, ..job });
            }
            // (By its place in the row: two hits look the same.)
            let rows = gathered(jobs.iter().copied().enumerate().collect(), |j: &(usize, Copies)| j.1);
            moved += usize::from(!rows.is_sorted_by_key(|j| j.0));
            let mut places = vec![usize::MAX; jobs.len()];
            rows.iter().enumerate().for_each(|(at, j)| places[j.0] = at);
            assert!(!places.contains(&usize::MAX));
            let names = |j: &Copies| [Some(j.into), j.from];
            // How many lists have to be through before a job's.
            let mut before = vec![0; jobs.len()];
            for (b, then) in jobs.iter().enumerate() {
                for (a, first) in jobs[..b].iter().enumerate() {
                    let together = first.handle == then.handle || names(first).iter().flatten().any(|t| names(then).contains(&Some(*t)));
                    assert!(!together || places[a] < places[b], "{first:?} before {then:?}");
                    if together {
                        before[b] = before[b].max(before[a] + usize::from(first.fills && then.from == Some(first.into)));
                    }
                }
            }
            let ordered: Vec<_> = rows.into_iter().map(|j| j.1).collect();
            assert_eq!(lists(&ordered).len(), 1 + before.iter().max().unwrap_or(&0));
        }
        assert!(moved > 500, "{moved}");
    }

    mod card {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::core::Interface;

        use crate::render::testgpu::{Gpu, committed};
        use std::time::Instant;

        const SIZE: u32 = 256;
        const LEVELS: u32 = 9;
        /// Of a 256 x 256 texture in blocks of 16 bytes for 4 x 4 texels.
        const PITCH: u32 = SIZE / 4 * 16;
        const BYTES: u64 = PITCH as u64 * SIZE as u64 / 4;

        fn texture(gpu: &Gpu, size: u32, levels: u32) -> ID3D12Resource {
            let desc = D3D12_RESOURCE_DESC1 {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: size.into(),
                Height: size,
                DepthOrArraySize: 1,
                MipLevels: levels as u16,
                Format: DXGI_FORMAT_BC7_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut made: Option<ID3D12Resource> = None;
            let device: ID3D12Device10 = gpu.device.cast().unwrap();
            // SAFETY: a plain creation.
            unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, None, &mut made) }.unwrap();
            made.unwrap()
        }

        fn part(of: &ID3D12Resource, level: u32) -> D3D12_TEXTURE_COPY_LOCATION {
            D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: lent for the call that takes it.
                pResource: unsafe { std::mem::transmute_copy(of) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: level },
            }
        }

        fn rows(of: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
            let place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_BC7_UNORM, Width: SIZE, Height: SIZE, Depth: 1, RowPitch: PITCH },
            };
            D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: as above.
                pResource: unsafe { std::mem::transmute_copy(of) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
            }
        }

        fn barrier(list: &ID3D12GraphicsCommandList7) {
            let b = D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COPY,
                SyncAfter: D3D12_BARRIER_SYNC_COPY,
                AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                AccessAfter: D3D12_BARRIER_ACCESS_COPY_SOURCE,
            };
            let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &b } };
            // SAFETY: an open list; the description lives for the call.
            unsafe { list.Barrier(&[group]) };
        }

        struct Copying {
            queue: ID3D12CommandQueue,
            fence: ID3D12Fence,
            sent: u64,
        }

        impl Copying {
            fn new(gpu: &Gpu) -> Copying {
                // SAFETY: plain creations.
                unsafe {
                    let queue = gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() }).unwrap();
                    Copying { queue, fence: gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(), sent: 0 }
                }
            }

            /// Sends a closed list in a call of its own, with a signal behind it, as the files' textures do.
            fn send(&mut self, list: &ID3D12GraphicsCommandList7) {
                self.sent += 1;
                // SAFETY: the caller keeps what the list names until `through`.
                unsafe {
                    self.queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                    self.queue.Signal(&self.fence, self.sent).unwrap();
                }
            }

            fn through(&self) {
                // SAFETY: our fence; without an event the call returns when it has come so far.
                unsafe { self.fence.SetEventOnCompletion(self.sent, Default::default()).unwrap() };
            }
        }

        fn list(gpu: &Gpu) -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList7) {
            // SAFETY: plain creations.
            unsafe {
                let of: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
                let list = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &of, None).unwrap();
                (of, list)
            }
        }

        /// Bytes go from texture to texture through a hundred calls, each sent without a wait or barrier after the one before: they arrive as they were.
        #[test]
        fn what_one_call_copies_the_next_one_has_without_a_barrier() {
            let gpus = [Gpu::get(), crate::render::files_card::upload_test_gpu()];
            for gpu in gpus.iter().flatten() {
                let mut copying = Copying::new(gpu);
                let source = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, BYTES, D3D12_RESOURCE_FLAG_NONE);
                let result = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, BYTES, D3D12_RESOURCE_FLAG_NONE);
                let textures: Vec<_> = (0..100).map(|_| texture(gpu, SIZE, 1)).collect();
                for round in 0..8u32 {
                    let bytes: Vec<u8> = (0..BYTES as u32).map(|i| (i.wrapping_mul(0x9e37_79b9).wrapping_add(round * 0x0101_0101) >> 13) as u8).collect();
                    gpu.write_buffer(&source, 0, &bytes);
                    let lists: Vec<_> = (0..=textures.len())
                        .map(|n| {
                            let (of, list) = list(gpu);
                            let from = if n == 0 { rows(&source) } else { part(&textures[n - 1], 0) };
                            let to = textures.get(n).map_or_else(|| rows(&result), |t| part(t, 0));
                            // SAFETY: resources that live until the queue is through.
                            unsafe {
                                list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                                list.Close().unwrap();
                            }
                            (of, list)
                        })
                        .collect();
                    lists.iter().for_each(|(_, list)| copying.send(list));
                    copying.through();
                    assert!(gpu.read_buffer(&result, 0, BYTES) == bytes, "round {round}");
                }
                assert_eq!(gpu.complaints(), Vec::<String>::new());
            }
        }

        /// What the barriers cost the queue that copies: so many textures that get finer, each with eight levels of an older one and one level of rows,
        /// in one list with a barrier in front of each, in one without, and in a list for each.
        #[test]
        #[ignore = "a measurement"]
        fn what_barriers_cost_the_queue_that_copies() {
            const ROUNDS: usize = 300;
            let gpu = Gpu::get().expect("a card");
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
            // SAFETY: a plain query into our own structure.
            unsafe { gpu.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS3, (&raw mut options).cast(), size_of_val(&options) as u32) }.unwrap();
            assert!(options.CopyQueueTimestampQueriesSupported.as_bool(), "the queue that copies has no clock");
            let mut copying = Copying::new(&gpu);
            let source = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, BYTES, D3D12_RESOURCE_FLAG_NONE);
            let back = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE);
            // SAFETY: plain creations and queries.
            let (clock, ticks) = unsafe {
                let mut heap: Option<ID3D12QueryHeap> = None;
                gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_COPY_QUEUE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap).unwrap();
                (heap.unwrap(), copying.queue.GetTimestampFrequency().unwrap() as f64)
            };
            for count in [1usize, 8, 64] {
                let pairs: Vec<_> = (0..count).map(|_| (texture(&gpu, SIZE / 2, LEVELS - 1), texture(&gpu, SIZE, LEVELS))).collect();
                let mut times = [const { [const { Vec::new() }; 2] }; 3];
                for round in 0..3 * ROUNDS {
                    let way = round % 3;
                    let lists: Vec<_> = (0..if way == 2 { count } else { 1 }).map(|_| list(&gpu)).collect();
                    // SAFETY: resources that live until the queue is through; the numbers are read after that.
                    unsafe {
                        let began = Instant::now();
                        for (n, (_, list)) in lists.iter().enumerate() {
                            if n == 0 {
                                list.EndQuery(&clock, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                            }
                            for (old, new) in if way == 2 { &pairs[n..=n] } else { &pairs[..] } {
                                if way == 0 {
                                    barrier(list);
                                }
                                (0..LEVELS - 1).for_each(|l| list.CopyTextureRegion(&part(new, l + 1), 0, 0, 0, &part(old, l), None));
                                list.CopyTextureRegion(&part(new, 0), 0, 0, 0, &rows(&source), None);
                            }
                            if n + 1 == lists.len() {
                                list.EndQuery(&clock, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                                list.ResolveQueryData(&clock, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                            }
                            list.Close().unwrap();
                            copying.send(list);
                        }
                        let processor = began.elapsed().as_secs_f64() * 1e6;
                        copying.through();
                        let mut at = std::ptr::null_mut();
                        back.Map(0, None, Some(&mut at)).unwrap();
                        let [from, to] = at.cast::<[u64; 2]>().read();
                        back.Unmap(0, None);
                        times[way][0].push(processor);
                        times[way][1].push(to.saturating_sub(from) as f64 / ticks * 1e6);
                    }
                }
                for (what, of) in ["one list, a barrier for each", "one list without", "a list for each"].iter().zip(&mut times) {
                    let [processor, card] = of.each_mut().map(|t| {
                        t.sort_by(f64::total_cmp);
                        [t[t.len() / 10], t[t.len() / 2], t[t.len() * 9 / 10]]
                    });
                    println!("{count:3} textures, {what:28}: processor {processor:8.1?} us, card {card:8.1?} us (a tenth, half, nine tenths)");
                }
            }
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }
}
