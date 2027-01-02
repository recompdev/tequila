use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3};
use windows::core::Interface;

use super::super::testgpu::{Gpu, committed as buffer};
use super::super::textures::{Shape, TARGET, Textures, UNORDERED};
use super::super::generate;
use super::*;

thread_local! {
    /// No target can be placed on this thread.
    pub(super) static REFUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const SHOWN: [(&str, DXGI_FORMAT); 5] = [
    ("R8G8B8A8_UNORM", DXGI_FORMAT_R8G8B8A8_UNORM),
    ("R10G10B10A2_UNORM", DXGI_FORMAT_R10G10B10A2_UNORM),
    ("R8G8B8A8_UNORM_SRGB", DXGI_FORMAT_R8G8B8A8_UNORM_SRGB),
    ("B8G8R8A8_UNORM", DXGI_FORMAT_B8G8R8A8_UNORM),
    ("B8G8R8X8_UNORM", DXGI_FORMAT_B8G8R8X8_UNORM),
];
const HOME: D3D12_BARRIER_LAYOUT = D3D12_BARRIER_LAYOUT_COMMON;
const DRAWN: D3D12_RESOURCE_FLAGS = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
const WRITTEN: D3D12_RESOURCE_FLAGS = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
const MIB: f64 = (1 << 20) as f64;

fn of(size: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC1 {
    generate::plain(size, format, flags)
}

/// The heap a resource was given by [`placed`].
fn heap_of(resource: &ID3D12Resource) -> Option<ID3D12Heap> {
    let (mut heap, mut size) = (std::ptr::null_mut::<std::ffi::c_void>(), size_of::<usize>() as u32);
    // SAFETY: room for one pointer. What comes back is counted for us.
    unsafe {
        resource.GetPrivateData(&HEAP, &mut size, Some((&raw mut heap).cast())).ok()?;
        (!heap.is_null()).then(|| ID3D12Heap::from_raw(heap))
    }
}

/// Runs the test `name` in a process of its own, where nobody else takes memory of the card's or needs a device without the debug layer. `true`: this is
/// that process.
fn alone(name: &str, with: &[(&str, &str)]) -> bool {
    const OWN: &str = "TEQUILA_TEST_PLACED_ALONE";
    if std::env::var(OWN).as_deref() == Ok(name) {
        return true;
    }
    let path = format!("render::placed_rt::tests::{name}");
    let mut own = std::process::Command::new(std::env::current_exe().unwrap());
    own.args(["--exact", &path, "--test-threads=1", "--nocapture"]).env(OWN, name).env_remove("NV_PLACED_RT").envs(with.iter().copied());
    let ended = own.output().unwrap();
    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(ended.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&ended.stderr));
    // (What a test says first stands behind its name.)
    said.lines().filter_map(|line| line.find("placed_rt: ").map(|at| &line[at..])).for_each(|line| println!("{line}"));
    false
}

fn nvidia() -> Option<(Gpu, ID3D12Device10)> {
    let gpu = Gpu::get()?;
    let device: ID3D12Device10 = gpu.device.cast().ok()?;
    if vendor(&device) != Some(NVIDIA) {
        println!("placed_rt: passed by, the card is not NVIDIA's");
        return None;
    }
    Some((gpu, device))
}

#[test]
fn it_is_on_only_where_somebody_asks_for_it() {
    assert!(!wanted(None, None) && !wanted(None, Some("1")));
    assert!(wanted(Some("1"), None) && wanted(Some(" on "), Some("1")));
    assert!(!wanted(Some("0"), None) && !wanted(Some("off"), Some("1")));
    assert!(!wanted(Some("1"), Some("0")) && !wanted(None, Some("0")));
}

#[test]
fn only_plain_targets_a_screen_can_show_cost_more() {
    let size = [256, 256];
    for (name, format) in SHOWN {
        assert!(costs_more(&of(size, format, DRAWN)), "{name}");
        assert!(costs_more(&of(size, format, DRAWN | WRITTEN)), "{name}");
        // (Not in such a heap at all: nobody draws to them.)
        assert!(!costs_more(&of(size, format, WRITTEN)) && !costs_more(&of(size, format, D3D12_RESOURCE_FLAG_NONE)), "{name}");
        let many = D3D12_RESOURCE_DESC1 { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..of(size, format, DRAWN) };
        let deep = D3D12_RESOURCE_DESC1 { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..of(size, format, DRAWN) };
        assert!(!costs_more(&many) && !costs_more(&deep), "{name}");
    }
    for other in [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8_UNORM] {
        assert!(!costs_more(&of(size, other, DRAWN)), "{other:?}");
    }
}

#[test]
fn the_line_says_what_was_placed() {
    assert_eq!(said([3, 96 << 20, 1]), "; 3 targets placed in heaps of their own with 96 MiB, 1 could not be");
}

/// Not a promise about the driver: it says what this one takes, and holds ours to the size Direct3D names.
#[test]
fn placed_rt_memory_on_this_card() {
    if !alone("placed_rt_memory_on_this_card", &[]) {
        return;
    }
    let Some((_gpu, device)) = nvidia() else { return };
    // SAFETY: plain questions.
    let (adapter, driver): (IDXGIAdapter3, i64) = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter: IDXGIAdapter3 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).unwrap();
        let driver = adapter.CheckInterfaceSupport(&windows::Win32::Graphics::Dxgi::IDXGIDevice::IID).unwrap();
        (adapter, driver)
    };
    let used = || {
        let mut now = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a plain question.
        unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut now) }.unwrap();
        now.CurrentUsage
    };
    // SAFETY: a plain question.
    let name = unsafe { adapter.GetDesc1() }.unwrap().Description;
    let build = (driver >> 16 & 0xffff) % 10 * 10_000 + (driver & 0xffff);
    println!("placed_rt: {}, driver {}.{:02}", String::from_utf16_lossy(&name).trim_end_matches('\0'), build / 100, build % 100);
    const COUNT: u64 = 10;
    for (name, format) in SHOWN {
        let desc = of([3840, 2160], format, DRAWN);
        // SAFETY: a plain question.
        let size = unsafe { device.GetResourceAllocationInfo2(0, 1, &desc, None) }.SizeInBytes;
        // (The first of a process brings things of the driver's with it.)
        for on in [false, true] {
            drop(create_if(on, &device, &desc, HOME, None, &[]).unwrap());
        }
        let [committed, placed] = [false, true].map(|on| {
            let before = used();
            let began = std::time::Instant::now();
            let all: Vec<_> = (0..COUNT).map(|_| create_if(on, &device, &desc, HOME, None, &[]).unwrap().unwrap()).collect();
            let took = began.elapsed();
            assert!(all.iter().all(|one| heap_of(one).is_some() == on));
            let with = used();
            drop(all);
            assert_eq!(used(), before, "{name}: memory stays behind");
            (with - before, took.as_secs_f64() * 1e3 / COUNT as f64)
        });
        println!(
            "placed_rt: {COUNT} x 3840x2160 {name}: {:.2} MiB by Direct3D's word; committed {:.2} MiB, placed {:.2} MiB, {:.1} % saved; {:.2} and {:.2} ms each to make",
            (COUNT * size) as f64 / MIB,
            committed.0 as f64 / MIB,
            placed.0 as f64 / MIB,
            (1.0 - placed.0 as f64 / committed.0 as f64) * 100.0,
            committed.1,
            placed.1
        );
        assert_eq!(placed.0, COUNT * size, "{name}: a placed one takes what it was given");
        assert!(committed.0 >= placed.0, "{name}: placed ones take more");
    }
}

/// Clears all of `target` or a part, and reads it.
fn cleared(gpu: &Gpu, target: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], colour: [f32; 4], part: Option<RECT>) -> Vec<u32> {
    let turn = |list: &ID3D12GraphicsCommandList7, [before, after]: [D3D12_RESOURCE_STATES; 2]| {
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    // SAFETY: a borrowed pointer nobody releases.
                    pResource: unsafe { std::mem::transmute_copy(target) },
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
            ..Default::default()
        };
        // SAFETY: an open list; the texture outlives it.
        unsafe { list.ResourceBarrier(&[barrier]) };
    };
    // SAFETY: a view in a heap that is there until the list has run.
    unsafe {
        let of = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
        let views: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&of).unwrap();
        let view = views.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateRenderTargetView(target, None, view);
        gpu.run(|list| {
            turn(list, [D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_RENDER_TARGET]);
            list.ClearRenderTargetView(view, &colour, part.as_ref().map(std::slice::from_ref));
            turn(list, [D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COMMON]);
        });
    }
    pixels(gpu, target, format, size)
}

fn pixels(gpu: &Gpu, target: &ID3D12Resource, format: DXGI_FORMAT, [width, height]: [u32; 2]) -> Vec<u32> {
    let bytes = u64::from(width * height * 4);
    let rows = buffer(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(target, &rows, format, [width, height], width * 4, false);
    gpu.read_buffer(&rows, 0, bytes).chunks_exact(4).map(|p| u32::from_le_bytes(p.try_into().unwrap())).collect()
}

/// (Under the debug layer, if Windows has it.)
#[test]
fn what_is_drawn_to_a_placed_one_is_there_and_its_heap_goes_with_it() {
    if !alone("what_is_drawn_to_a_placed_one_is_there_and_its_heap_goes_with_it", &[("TEQUILA_D3D_DEBUG", "1")]) {
        return;
    }
    let Some((gpu, device)) = nvidia() else { return };
    let watched = gpu.device.cast::<ID3D12InfoQueue>().is_ok();
    let size = [1920, 1080];
    // 51, 102, 204 and 255 of 255. Linear light of the same three for sRGB, and the same parts of 1023.
    let (plain, linear) = ([0.2, 0.4, 0.8, 1.0], [0.033_104_77, 0.132_868_32, 0.603_827_36, 1.0]);
    let expected = [0xffcc_6633, 205 | 409 << 10 | 818 << 20 | 3 << 30, 0xffcc_6633, 0xff33_66cc, 0xff33_66cc];
    for ((name, format), expected) in SHOWN.into_iter().zip(expected) {
        let colour = if format == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB { linear } else { plain };
        let clear = D3D12_CLEAR_VALUE { Format: format, Anonymous: D3D12_CLEAR_VALUE_0 { Color: colour } };
        let make = |on| create_if(on, &device, &of(size, format, DRAWN), HOME, Some(&clear), &[]).unwrap().unwrap();
        let (committed, placed) = (make(false), make(true));
        let heap = heap_of(&placed).expect("it is placed");
        assert!(heap_of(&committed).is_none());
        let there = cleared(&gpu, &placed, format, size, colour, None);
        let alpha = if format == DXGI_FORMAT_B8G8R8X8_UNORM { 0xff00_0000 } else { 0 };
        assert!(there.iter().all(|&p| p | alpha == expected | alpha), "{name}: {:#x}, not {expected:#x}", there[0]);
        assert!(there == cleared(&gpu, &committed, format, size, colour, None), "{name}: a committed one has something else");
        drop(placed);
        // SAFETY: our own reference, which is given back. What the call answers is how many are left.
        let left = unsafe { (heap.vtable().base__.base__.base__.base__.Release)(heap.into_raw()) };
        assert_eq!(left, 0, "{name}: somebody still has the heap");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
    println!("placed_rt: cleared, read and given back in {} formats; the debug layer {}", SHOWN.len(), if watched { "has nothing to say" } else { "is not here" });
}

/// The engine may read a target before it has drawn all of it. Committed memory is empty then, and so has this to be, whoever had it before.
#[test]
fn a_fresh_one_is_empty_like_a_committed_one() {
    let Some((gpu, device)) = nvidia() else { return };
    let size = [1920, 1080];
    for (name, format) in SHOWN {
        let make = || create_if(true, &device, &of(size, format, DRAWN), HOME, None, &[]).unwrap().unwrap();
        for _ in 0..4 {
            let full: Vec<_> = (0..4).map(|_| make()).collect();
            full.iter().for_each(|one| assert!(cleared(&gpu, one, format, size, [1.0; 4], None).iter().all(|&p| p != 0)));
            drop(full);
            assert!(pixels(&gpu, &make(), format, size).iter().all(|&p| p == 0), "{name}: something is in it");
            let corner = RECT { left: 0, top: 0, right: 100, bottom: 50 };
            let seen = cleared(&gpu, &make(), format, size, [1.0; 4], Some(corner));
            let inside = |at: usize| at % 1920 < 100 && at / 1920 < 50;
            assert!(seen.iter().enumerate().all(|(at, &p)| (p != 0) == inside(at)), "{name}: something is beside what was drawn");
        }
    }
}

#[test]
fn everything_else_is_committed_as_before() {
    let Some((gpu, device)) = nvidia() else { return };
    let make = |desc: &D3D12_RESOURCE_DESC1, layout| create_if(true, &device, desc, layout, None, &[]).unwrap().unwrap();
    let size = [256, 256];
    let many = D3D12_RESOURCE_DESC1 { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..of(size, DXGI_FORMAT_R8G8B8A8_UNORM, DRAWN) };
    let others = [
        of(size, DXGI_FORMAT_R16G16B16A16_FLOAT, DRAWN),
        of(size, DXGI_FORMAT_R8G8B8A8_TYPELESS, DRAWN),
        of(size, DXGI_FORMAT_D32_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
        of(size, DXGI_FORMAT_R8G8B8A8_UNORM, WRITTEN),
        of(size, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_NONE),
        many,
    ];
    others.iter().for_each(|desc| assert!(heap_of(&make(desc, HOME)).is_none(), "{desc:?}"));
    let bytes = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..of([65536, 1], DXGI_FORMAT_UNKNOWN, WRITTEN)
    };
    assert!(heap_of(&make(&bytes, D3D12_BARRIER_LAYOUT_UNDEFINED)).is_none());

    let target = of(size, DXGI_FORMAT_R8G8B8A8_UNORM, DRAWN);
    // With every format it may be seen in, and smaller levels; then where it is off.
    let levels = D3D12_RESOURCE_DESC1 { MipLevels: 4, DepthOrArraySize: 2, ..target };
    let casts = [DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UINT];
    assert!(heap_of(&create_if(true, &device, &levels, HOME, None, &casts).unwrap().unwrap()).is_some());
    assert!(heap_of(&create_if(false, &device, &target, HOME, None, &[]).unwrap().unwrap()).is_none());
    // It cannot be placed: there is a texture all the same.
    let before = FELL_BACK.load(Relaxed);
    REFUSE.set(true);
    let fallen = make(&target, HOME);
    REFUSE.set(false);
    assert!(heap_of(&fallen).is_none() && FELL_BACK.load(Relaxed) > before);
    assert!(cleared(&gpu, &fallen, target.Format, size, [1.0; 4], None).iter().all(|&p| p == u32::MAX));
    // What Direct3D refuses either way is refused as it was.
    let nowhere = D3D12_RESOURCE_DESC1 { Width: 1 << 20, ..target };
    let answers = [true, false].map(|on| create_if(on, &device, &nowhere, HOME, None, &[]).unwrap_err().code());
    assert_eq!(answers[0], answers[1]);
}

#[test]
fn a_card_of_another_maker_has_committed_ones() {
    let mut made: Option<ID3D12Device> = None;
    // SAFETY: plain creations, of Windows' own card in software.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let Ok(warp) = factory.EnumWarpAdapter::<IDXGIAdapter1>() else { return };
        if D3D12CreateDevice(&warp, windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0, &mut made).is_err() {
            return;
        }
    }
    let Ok(device) = made.unwrap().cast::<ID3D12Device10>() else { return };
    assert!(vendor(&device).is_some_and(|who| who != NVIDIA));
    let target = of([256, 256], DXGI_FORMAT_R8G8B8A8_UNORM, DRAWN);
    assert!(heap_of(&create_if(true, &device, &target, HOME, None, &[]).unwrap().unwrap()).is_none());
}

/// By the setting alone, through the doors the renderer itself uses.
#[test]
fn the_renderers_own_targets_go_by_the_setting() {
    for setting in ["1", "0"] {
        if alone("the_renderers_own_targets_go_by_the_setting", &[("LARP_PC_RENDER_PLACED", setting)]) {
            return the_renderers_own(std::env::var("LARP_PC_RENDER_PLACED").unwrap() == "1");
        }
    }
}

fn the_renderers_own(placed: bool) {
    let Some((gpu, _device)) = nvidia() else { return };
    let textures = Textures::new(&gpu.device).unwrap();
    for (format, flags, such) in [
        (DXGI_FORMAT_R8G8B8A8_UNORM, TARGET, true),
        (DXGI_FORMAT_R10G10B10A2_UNORM, TARGET | UNORDERED, true),
        (DXGI_FORMAT_R16G16B16A16_FLOAT, TARGET, false),
        (DXGI_FORMAT_R8G8B8A8_UNORM, UNORDERED, false),
    ] {
        let title = Shape { dimension: 3, width: 64, height: 64, depth: 1, mips: 1, format: format.0 as u32, samples: 1, flags };
        let made = textures.make(title).unwrap();
        assert_eq!(heap_of(&made.resource).is_some(), placed && such, "{format:?}, flags {flags}");
    }
    let ours = generate::texture(&gpu.device, &of([64, 64], DXGI_FORMAT_R10G10B10A2_UNORM, DRAWN)).unwrap();
    assert_eq!(heap_of(&ours).is_some(), placed);
    assert_eq!(textures.line().contains("targets placed in heaps of their own"), placed);
}
