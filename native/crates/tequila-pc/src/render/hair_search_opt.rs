//! EngineHook hair_search::by_halves (GPL-3.0-or-later), tested against
//! the first matching record and against Native's original compute program.
use super::{BUILTIN_NATIVE, Builtins, HAIR_SEARCH, Pack, Stage, USUAL, opt_out, tests::real};

type Record = [u32; 6];

fn start(record: &Record) -> u32 {
    record[2] & 0x0fff_ffff
}

fn end(record: &Record) -> u32 {
    start(record) + (record[3] & 0x01ff_ffff)
}

fn size(n: u32, most: u32) -> u32 {
    (n.wrapping_mul(0x9e37_79b9) >> 7) % most + 1
}

fn records(sizes: impl IntoIterator<Item = u32>) -> Vec<Record> {
    let mut at = 0;
    sizes
        .into_iter()
        .enumerate()
        .map(|(i, length)| {
            let n = i as u32;
            let record = [0, 0, at | (n << 28), length | (n << 25), 0, 0xff00 | (2 + n % 254)];
            at += length;
            record
        })
        .collect()
}

fn cases(mut check: impl FnMut(&[Record], usize, usize)) {
    let list = records((0..90).map(|n| 6 * size(n, 12)));
    for count in [0, 1, 2, 3, 4, 5, 7, 8, 9, 31, 32, 33, 63, 64, 65, 90] {
        check(&list, 0, count);
    }
    for (first, count) in [(5, 22), (20, 1), (89, 1), (1, 64), (3, 65)] {
        check(&list, first, count);
    }
    let mut all = |list: Vec<Record>| check(&list, 0, list.len());
    all(records((0..200).map(|n| size(n, 3))));
    all(records([1; 200]));
    for empty in [1, 62, 63, 64, 110] {
        all(records((0..230).map(|n| if n % (empty + 2) < 2 { 6 * size(n, 9) } else { 0 })));
        all(records((0..empty).map(|_| 0).chain([90])));
        all(records([90].into_iter().chain((0..empty).map(|_| 0))));
    }
    all(records([0; 1024]));
    all(records((0..1024).map(|n| size(n, 4))));
    all(records((0..4200).map(|n| n % 7 / 6)));
    let mut gaps = records([5, 62, 1, 33, 67, 2]);
    for (i, r) in gaps.iter_mut().enumerate() {
        r[2] += 17 * (i as u32 + 1);
    }
    all(gaps);
}

/// Model the two wave counts and each lane's binary search. Compare the
/// record number itself, even where two records would emit identical indices.
#[test]
fn same_record_as_linear_scan() {
    cases(|list, first, count| {
        let ranges = &list[first..first + count.min(4096)];
        let past = end(list.last().unwrap()).next_multiple_of(64) + 64;
        let contains = |r: &Record, id| start(r) <= id && id < end(r);
        let linear: Vec<_> = (0..past).map(|id| ranges.iter().position(|r| contains(r, id))).collect();
        if ranges.is_empty() {
            assert!(linear.iter().all(Option::is_none));
            return;
        }
        for width in [4usize, 8, 16, 32, 64] {
            let (mut before, mut after) = (0, 0);
            for (wave, expected) in linear.chunks(width).enumerate() {
                let low = (wave * width) as u32;
                let high = low + width as u32 - 1;
                let (mut begin, mut left) = (0, ranges.len());
                let mut rounds = 0;
                while left > 1 && count > 8 {
                    let step = left.div_ceil(width);
                    let blocks = (1..width).filter(|&lane| lane * step < left && start(&ranges[begin + lane * step]) <= low).count();
                    begin += blocks * step;
                    left = step.min(left - blocks * step);
                    rounds += 1;
                }
                if count == 1024 && width >= 32 {
                    assert_eq!(rounds, 2);
                }
                if count > 8 {
                    let more = (1..width).filter(|&lane| begin + lane < ranges.len() && start(&ranges[begin + lane]) <= high).count();
                    left = if more == width - 1 { ranges.len() - begin } else { more + 1 };
                    // A wave scans as far as its last lane to finish. Count
                    // both the boundary probe and final range test here.
                    before += expected.iter().map(|hit| hit.map_or(ranges.len(), |n| n + 1)).max().unwrap();
                    after += rounds + 2 + left.next_power_of_two().ilog2() as usize;
                }
                for (lane, &want) in expected.iter().enumerate() {
                    let id = low + lane as u32;
                    let (mut own, mut left) = (begin, left);
                    while left > 1 {
                        let mid = own + left / 2;
                        if start(&ranges[mid]) <= id {
                            own = mid;
                        }
                        left -= left / 2;
                    }
                    assert_eq!(contains(&ranges[own], id).then_some(own), want, "{first}+{count}, wave{width}, index {id}");
                }
            }
            if count == 1024 {
                assert!(after * 20 < before, "wave{width}: {before} linear probes, {after} cooperative");
            }
        }
    });
}

#[test]
fn rollback_excludes_only_hair_from_preparation() {
    let mut builtins = Builtins::new(BUILTIN_NATIVE, None, false);
    for setting in [None, Some("1"), Some("on")] {
        assert!(!opt_out(setting));
    }
    for setting in ["0", " OFF ", "false", "no"] {
        assert!(opt_out(Some(setting)));
    }
    builtins.hair_search = true;
    let enabled = builtins.name();
    let others: Vec<_> = builtins.shaders.iter().map(|s| s.hash).filter(|&h| h != HAIR_SEARCH && builtins.includes(h)).collect();
    builtins.hair_search = false;
    assert_ne!(enabled, builtins.name());
    assert!(builtins.shaders.iter().map(|s| s.hash).filter(|&h| builtins.includes(h)).eq(others));
}

#[test]
#[ignore = "requires TEQUILA_TEST_PACK with the hair index compute program"]
fn selected_for_matching_bindings_and_reversible() {
    let mut pack = Pack::open(&real()).unwrap();
    let stage = Stage::Compute;
    let entry = pack.entry((HAIR_SEARCH, stage, USUAL)).unwrap();
    let original = pack.code(entry);
    let mut changed = pack.binding_bytes(entry).to_vec();
    changed[0] ^= 1;
    let mut builtins = Builtins::new(BUILTIN_NATIVE, None, false);
    builtins.hair_search = true;
    assert!(builtins.builtin_native(HAIR_SEARCH, stage, &changed).is_none());
    assert!(builtins.builtin_native(HAIR_SEARCH, Stage::Pixel, pack.binding_bytes(entry)).is_none());
    pack.builtins = builtins;
    let chosen = pack.program(HAIR_SEARCH, stage).unwrap();
    assert_eq!(&*chosen.code, include_bytes!("../../shaders/native_overrides/48426bae580a080c.compute.dxil"));
    assert_eq!(&*pack.alternate(HAIR_SEARCH, stage, &chosen.code).unwrap(), &*original);
    for (global, hair) in [(None, false), (Some("0"), true)] {
        pack.builtins = Builtins::new(BUILTIN_NATIVE, global, true);
        pack.builtins.hair_search = hair;
        let rolled_back = pack.program(HAIR_SEARCH, stage).unwrap();
        assert_eq!(&*rolled_back.code, &*original);
        assert_eq!(chosen.bindings, rolled_back.bindings);
    }
}

/// Use the actual form-0 root signature and both signed programs. Compare
/// untouched elements as well as writes, including a group past the end.
#[test]
#[ignore = "requires TEQUILA_TEST_PACK and a D3D12 device with wave operations"]
fn indices_and_dispatch_times_on_gpu() {
    use super::super::{
        rays, rootsig,
        testgpu::{Gpu, committed},
    };
    use windows::Win32::Graphics::{
        Direct3D12::*,
        Dxgi::Common::{DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_TYPELESS},
    };

    let gpu = Gpu::get().unwrap();
    let device = &gpu.device;
    let pack = Pack::open(&real()).unwrap();
    let entry = pack.entry((HAIR_SEARCH, Stage::Compute, USUAL)).unwrap();
    let stock = pack.code(entry);
    let bindings = pack.bindings(entry).unwrap();
    assert_eq!(bindings.word_count(), 16);
    let layout = rootsig::build(&[(Stage::Compute, &bindings)], false).unwrap();
    let plan = &layout.plan.stages[0];
    let shader = BUILTIN_NATIVE.iter().find(|s| s.hash == HAIR_SEARCH).unwrap();
    assert_eq!(&blake3::hash(pack.binding_bytes(entry)).to_hex()[..16], shader.expected_binds);

    // SAFETY: the heap and buffers outlive the synchronous dispatches. The
    // two descriptors cover the buffers, including any leading alignment.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &layout.bytes).unwrap();
        let states = [&*stock, shader.dxil].map(|code| rays::pipeline(device, &root, code).unwrap());
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { NumDescriptors: 2, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, ..Default::default() })
            .unwrap();
        // Native's root signature enables direct indexing of both heaps,
        // even though this particular program has no samplers.
        let samplers: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap();
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        let table = heap.GetGPUDescriptorHandleForHeapStart();
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let times = committed(device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        let compare = |list: &[Record], first: usize, count: usize, group: u32, bias: u32, measure: bool| {
            let mut words = [0u32; 16];
            words[6] = first as u32;
            words[7] = count as u32;
            words[11] = group;
            words[12] = bias << 30;
            let mut data = vec![0x77; 4 * bias as usize];
            data.extend(list.iter().flatten().flat_map(|w| w.to_le_bytes()));
            let input = committed(device, D3D12_HEAP_TYPE_DEFAULT, data.len() as u64, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&input, 0, &data);
            let n = end(list.last().unwrap()).next_multiple_of(64) + 64;
            let blank = vec![0xcd; 4 * n as usize];
            let output = committed(device, D3D12_HEAP_TYPE_DEFAULT, blank.len() as u64, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV { NumElements: data.len() as u32 / 4, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() },
                },
            };
            device.CreateShaderResourceView(&input, Some(&srv), cpu);
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_FLOAT,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: D3D12_BUFFER_UAV { NumElements: n, ..Default::default() } },
            };
            device.CreateUnorderedAccessView(&output, None, Some(&uav), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + step as usize });
            let dispatch = |state: usize, repeats: usize| {
                gpu.run(|list| {
                    list.SetDescriptorHeaps(&[Some(heap.clone()), Some(samplers.clone())]);
                    list.SetComputeRootSignature(&root);
                    list.SetPipelineState(&states[state]);
                    list.SetComputeRoot32BitConstants(0, 16, words.as_ptr().cast(), 0);
                    list.SetComputeRootDescriptorTable(plan.srvs[0].param, table);
                    list.SetComputeRootDescriptorTable(plan.uavs[0].param, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table.ptr + u64::from(step) });
                    list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    for _ in 0..repeats {
                        list.Dispatch(n / 64 - group, 1, 1);
                    }
                    list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                })
            };
            let [before, after] = [0, 1].map(|state| {
                gpu.write_buffer(&output, 0, &blank);
                dispatch(state, 1);
                gpu.read_buffer(&output, 0, blank.len() as u64)
            });
            if let Some(i) = before.iter().zip(&after).position(|(a, b)| a != b) {
                panic!("{first}+{count}, group {group}, shift {bias}, index {}", i / 4);
            }
            if count != 0 && end(&list[first]) > start(&list[first]).max(group * 64) {
                assert!(before != blank);
            }
            if measure {
                // Amortize timestamp granularity. Repeated dispatches only
                // overwrite identical indices and never read the UAV.
                const REPEATS: usize = 16;
                let mut samples = [vec![], vec![]];
                for state in [0, 1, 1, 0].into_iter().cycle().take(20) {
                    dispatch(state, REPEATS);
                    let bytes = gpu.read_buffer(&times, 0, 16);
                    let ticks = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
                    samples[state].push(ticks(8) - ticks(0));
                }
                let [old, new] = samples.map(|mut v| {
                    v.sort_unstable();
                    (v[4] + v[5]) as f64 * 0.5e6 / rate / REPEATS as f64
                });
                println!("{count} records, {n} lanes, median dispatch in us: {old:.2} linear, {new:.2} cooperative");
            }
        };
        let mut tested = 0;
        cases(|list, first, count| {
            compare(list, first, count, 0, tested % 4, false);
            tested += 1;
        });
        compare(&records([63; 90]), 1, 65, 1, 3, false);
        println!("{} differential cases matched", tested + 1);
        for count in [1, 2, 4, 8, 16, 64, 256, 1024] {
            let mut list = records(vec![196608 / count; count as usize]);
            for r in &mut list {
                r[2] = start(r);
                r[5] = 9;
            }
            compare(&list, 0, count as usize, 0, 0, true);
        }
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{:?}", complaints.first());
}
