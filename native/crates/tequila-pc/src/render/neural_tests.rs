//! What is known without the model, and our passes around it on the card.
use super::super::testgpu::{Gpu, committed};
use super::*;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;

const SIZE: [u32; 2] = [64, 32];

fn key(work: [u32; 2], format: u32, hdr: bool) -> Key {
    Key { epoch: 0, size: SIZE, work, format, hdr, passes: 1, laid: false }
}

/// What the log heard last, and how many pictures it worked on.
pub(in crate::render) fn state() -> (String, u32) {
    let s = held(&SESSION);
    (s.told.last.clone(), s.worked)
}

#[test]
fn the_model_works_at_even_sizes_no_larger_than_the_picture() {
    assert_eq!(worked_at([2560, 1440], 1.0), [2560, 1440]);
    assert_eq!(worked_at([2560, 1440], 0.75), [1920, 1080]);
    assert_eq!(worked_at([3840, 2160], 0.6), [2304, 1296]);
    assert_eq!(worked_at([1920, 1080], 0.5), [960, 540]);
    assert_eq!(worked_at([1921, 1081], 0.75), [1440, 810]);
    assert_eq!((worked_at([1, 1], 0.5), worked_at([200, 100], 0.25)), ([1, 1], [64, 64]));
}

#[test]
fn only_a_crash_in_its_own_library_leaves_the_model_out() {
    assert_eq!(["nvngx_dlssnr.dll+0x12", r"C:\x\NVNGX_DLSSNR.dll+0x1", "nvngx_dlss.dll+0x12", "0x1234", ""].map(is_the_models), [true, true, false, false, false]);
}

#[test]
fn a_part_counts_once_it_has_stood() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut settles = Settles { counts: 1.0, wish: None };
    let seen = [(0.75, 0), (0.5, 100), (0.5, 300), (0.5, 350), (0.25, 400), (0.5, 900), (0.25, 1000), (0.25, 1250)].map(|(part, ms)| settles.to(part, at(ms)));
    assert_eq!(seen, [1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5, 0.25]);
}

#[test]
fn a_full_card_has_the_model_go_and_come_back_with_room() {
    let (gib, room) = (1u64 << 30, 12u64 << 30);
    let mut r = Room::NEW;
    // Without figures, or a little over for a moment: it stays. Longer: it goes.
    assert!(!r.lacks(true, None, 0, false) && !r.lacks(true, Some([room + 1, room]), 0, false));
    let over = Some([room + SLACK + 1, room]);
    assert_eq!((0..STRAINED).filter(|_| r.lacks(true, over, 0, false)).count(), 1);
    // Room for what it needs and some to spare, so many frames in a row.
    let good = Some([room - gib, room]);
    assert!((0..ROOMY_FRAMES - 1).all(|_| r.lacks(false, good, gib / 2, true)) && r.lacks(false, good, gib, true));
    assert_eq!((0..FRAMES + 1).position(|_| !r.lacks(false, good, gib / 2, false)), Some(FRAMES as usize - 1));
    // Far over at once, and just after it came back: slowly.
    assert!(r.lacks(true, Some([room + FAR_OVER + 1, room]), 0, false));
    assert_eq!((0..1000).position(|_| !r.lacks(false, good, 0, true)), Some(SLOW_FRAMES as usize - 1));
    // One that is not made yet does not begin on a full card.
    let mut empty = Room::NEW;
    assert!(empty.lacks(false, Some([room + 1, room]), 0, false));
}

#[test]
fn it_is_made_ahead_once_for_a_picture_that_stays() {
    let key = Key { epoch: 1, size: [1920, 1080], work: [1920, 1080], format: 24, hdr: true, passes: 1, laid: false };
    let mut ahead = Ahead::NEW;
    assert!(!(1..AHEAD_AFTER).any(|_| ahead.due(key)));
    let other = Key { size: [3840, 2160], ..key };
    assert!(!(1..AHEAD_AFTER).any(|_| ahead.due(other)) && ahead.due(other) && !(0..200).any(|_| ahead.due(other)));
    assert_eq!((0..200).position(|_| ahead.due(Key { epoch: 2, ..key })), Some(AHEAD_AFTER as usize - 1));
}

#[test]
fn each_pass_reads_what_the_one_before_gave_and_the_last_gives_the_picture() {
    for of in 1..=MOST_PASSES as usize {
        let places: Vec<bool> = (0..of).map(|n| gives_last(n, of)).collect();
        assert_eq!(places.last(), Some(&true), "{of}");
        assert!(places.windows(2).all(|two| two[0] != two[1]), "{of}: a pass writes what it reads");
    }
}

#[test]
fn a_bright_picture_has_ten_bits() {
    assert_eq!(seen_as(23, true), Some(DXGI_FORMAT_R10G10B10A2_UNORM));
    assert_eq!(seen_as(28, true), None);
    assert_eq!([27, 29, 91].map(|f| seen_as(f, false)), [Some(DXGI_FORMAT_R8G8B8A8_UNORM), Some(DXGI_FORMAT_R8G8B8A8_UNORM), Some(DXGI_FORMAT_B8G8R8A8_UNORM)]);
    assert_eq!(seen_as(10, false), None);
}

#[test]
fn the_log_hears_of_a_state_once_and_of_a_wait_only_if_it_lasts() {
    let mut told = Told { last: String::new(), waits: None };
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let steps = [("works", true, 0), ("waits", false, 10), ("works", true, 20), ("waits", false, 30), ("waits", false, 1900), ("waits", false, 2100), ("waits", false, 9000), ("works", true, 9010)];
    assert_eq!(steps.map(|(state, sure, ms)| told.says(state, sure, at(ms))), [true, false, false, false, false, true, false, true]);
}

#[test]
fn the_reason_names_what_the_player_can_do() {
    let compat = || Some(PathBuf::from("beside.dll"));
    assert!(reason("0x1", true, None, Some([590, 5]), true).contains("590.05"));
    assert!(reason("0x1", false, None, None, true).contains("nvngx_dlssnr.dll is not in the dlss folder"));
    assert!(reason("0x1", false, compat(), None, true).contains("beside.dll"));
    assert!(reason("0x1", true, compat(), None, true).contains("card or driver"));
    assert!(reason("0x1", true, None, None, false).contains("NGX refuses it (0x1)"));
}

#[test]
fn only_the_file_of_the_right_size_counts_as_darner_s() {
    let at = std::env::temp_dir().join(format!("tequila-neural-{}", std::process::id()));
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join(LIBRARY), b"another").unwrap();
    assert_eq!(beside(&at), None);
    std::fs::remove_file(at.join(LIBRARY)).unwrap();
    std::fs::remove_dir(&at).unwrap();
}

/// The bytes from a row to the next in a buffer.
fn pitch(width: u32) -> u32 {
    (4 * width).next_multiple_of(256)
}

fn read(gpu: &Gpu, from: &ID3D12Resource, [width, height]: [u32; 2]) -> Vec<u32> {
    let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch(width) * height), D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: a copy of all of it into a buffer with room, run before either goes.
    unsafe {
        let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: kind, Anonymous: what };
        let format = from.GetDesc().Format;
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch(width) } };
        let of = place(from, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let into = place(&to, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        gpu.run(|l| l.CopyTextureRegion(&into, 0, 0, 0, &of, None));
    }
    let bytes = gpu.read_buffer(&to, 0, u64::from(pitch(width) * height));
    bytes.chunks_exact(pitch(width) as usize).flat_map(|row| row[..4 * width as usize].chunks_exact(4)).map(|t| u32::from_le_bytes(t.try_into().unwrap())).collect()
}

fn filled(gpu: &Gpu, size @ [width, height]: [u32; 2], format: DXGI_FORMAT, texel: impl Fn(u32, u32) -> u32) -> ID3D12Resource {
    let made = written(&gpu.device, size, format).unwrap();
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch(width) * height), D3D12_RESOURCE_FLAG_NONE);
    let mut bytes = vec![0u8; pitch(width) as usize * height as usize];
    for y in 0..height {
        for x in 0..width {
            let at = (pitch(width) * y + 4 * x) as usize;
            bytes[at..at + 4].copy_from_slice(&texel(x, y).to_le_bytes());
        }
    }
    gpu.write_buffer(&from, 0, &bytes);
    // SAFETY: as in `read`.
    unsafe {
        let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: kind, Anonymous: what };
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch(width) } };
        let into = place(&made, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let of = place(&from, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        gpu.run(|l| l.CopyTextureRegion(&into, 0, 0, 0, &of, None));
    }
    made
}

/// The largest difference of a colour.
fn apart(a: &[u32], b: &[u32], bits: u32) -> u32 {
    let most = (1 << bits) - 1;
    a.iter().zip(b).flat_map(|(&a, &b)| [0, bits, 2 * bits].map(|at| (a >> at & most).abs_diff(b >> at & most))).max().unwrap()
}

/// A model that changes nothing leaves the picture as it was, at every size and in HDR.
#[test]
fn a_model_that_changes_nothing_leaves_the_picture() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let eight = |x: u32, y: u32| (4 * x) | (8 * y) << 8 | (255 - 4 * x) << 16 | 0xff00_0000;
    let ten = |x: u32, y: u32| (12 * x) | (24 * y) << 10 | (700 - 11 * x) << 20 | 3 << 30;
    let kinds = [(28, 8, false, SIZE), (28, 8, false, [48, 24]), (28, 8, false, [32, 16]), (24, 10, true, SIZE), (24, 10, true, [32, 16])];
    for ((format, bits, hdr, work), colour) in kinds.into_iter().flat_map(|kind| [1.0, 0.5, 0.0].map(|colour| (kind, colour))) {
        let seen = seen_as(format, hdr).unwrap();
        let (key, white) = (key(work, format, hdr), hdr.then_some(200.0));
        let picture = filled(&gpu, SIZE, seen, |x, y| if bits == 8 { eight(x, y) } else { ten(x, y) });
        let [shown, out] = [(work, PROXY), (SIZE, seen)].map(|(size, format)| written(&gpu.device, size, format).unwrap());
        // SAFETY: an open list; all live until it has run.
        gpu.run(|l| unsafe {
            let mut outputs = Outputs::new(l, view_generation());
            encode(&bridge, &mut outputs, (&picture, seen), &shown, key, white);
            resolve(&bridge, &mut outputs, (&picture, seen), [&shown, &shown], &out, constants(key, white, true, colour, 0.0));
        });
        let (before, after) = (read(&gpu, &picture, SIZE), read(&gpu, &out, SIZE));
        assert!(apart(&before, &after, bits) <= 1, "format {format}, {work:?}, {colour} of the colour: {} apart", apart(&before, &after, bits));
        assert!(read(&gpu, &shown, work).iter().any(|&t| t & 0xff_ffff != 0), "nothing is shown to the model");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn bridge_wrap_rebinds_rotating_pictures_and_rebuilt_outputs() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).unwrap();
    let key = key(SIZE, 28, false);
    let one = filled(&gpu, SIZE, PROXY, |_, _| 0xff40_4040);
    let two = filled(&gpu, SIZE, PROXY, |_, _| 0xff80_8080);
    let pair = || [(); 2].map(|()| written(&gpu.device, SIZE, PROXY).unwrap());
    let [shown, out] = pair();
    let [other, rebuilt] = pair();
    let record = |generation, picture, shown, out, frames| {
        bridge.view_writes.store(0, Relaxed);
        let mut allocations = 0;
        gpu.run(|list| {
            allocations = super::super::screen::tests::allocations(|| {
                for _ in 0..frames {
                    let mut outputs = Outputs::new(list, generation);
                    // SAFETY: distinct outputs on an open list. One ring at most per submission.
                    unsafe {
                        encode(&bridge, &mut outputs, (picture, PROXY), shown, key, None);
                        resolve(&bridge, &mut outputs, (picture, PROXY), [shown, shown], out, constants(key, None, true, 1.0, 0.0));
                    }
                }
            }).0;
        });
        assert_eq!(read(&gpu, out, SIZE), read(&gpu, picture, SIZE));
        (bridge.view_writes.load(Relaxed), allocations)
    };
    let frames = PASSES / 2;
    let generation = view_generation();
    let cold = record(generation, &one, &shown, &out, frames);
    let warm = record(generation, &two, &shown, &out, frames);
    let changed = record(view_generation(), &one, &other, &rebuilt, 1);
    eprintln!("bridge (view writes, allocations) over {frames} frames: cold {cold:?}, warm {warm:?}, one rebuilt {changed:?}");
    assert_eq!(cold.0, 6 * frames);
    assert_eq!(changed.0, 6);
    if super::super::dlss::pipe_opt() {
        assert_eq!(warm, (2 * frames, 0));
    } else {
        assert_eq!(warm.0, 6 * frames);
    }
    assert!(gpu.complaints().is_empty());
}

/// What the model darkens is darker in the picture.
#[test]
fn the_model_s_change_is_laid_on_the_picture() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let key = key([32, 16], 28, false);
    let picture = filled(&gpu, SIZE, PROXY, |_, _| 0xff80_8080);
    let given = filled(&gpu, key.work, PROXY, |_, _| 0xff40_4040);
    let [shown, out] = [key.work, SIZE].map(|size| written(&gpu.device, size, PROXY).unwrap());
    // SAFETY: as above.
    gpu.run(|l| unsafe {
        let mut outputs = Outputs::new(l, view_generation());
        encode(&bridge, &mut outputs, (&picture, PROXY), &shown, key, None);
        resolve(&bridge, &mut outputs, (&picture, PROXY), [&shown, &given], &out, constants(key, None, true, 1.0, 0.0));
    });
    let want = vec![0xff40_4040; (SIZE[0] * SIZE[1]) as usize];
    assert!(apart(&read(&gpu, &out, SIZE), &want, 8) <= 1);
}

/// Of an answer that is brighter and of another colour, only the light is taken where the colours are to stay.
#[test]
fn the_picture_keeps_its_colours_if_they_are_to_stay() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let linear = |t: u32| [0, 8, 16].map(|at| ((t >> at & 255) as f32 / 255.0).powf(2.2));
    let light = |c: [f32; 3]| c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
    let (was, model) = (0xff40_5060, 0xff30_60b0);
    let [picture, given] = [was, model].map(|t| filled(&gpu, SIZE, PROXY, |_, _| t));
    let [shown, out] = [(); 2].map(|()| written(&gpu.device, SIZE, PROXY).unwrap());
    let laid = |colour| {
        // SAFETY: as above.
        gpu.run(|l| unsafe {
            let mut outputs = Outputs::new(l, view_generation());
            encode(&bridge, &mut outputs, (&picture, PROXY), &shown, key(SIZE, 28, false), None);
            resolve(&bridge, &mut outputs, (&picture, PROXY), [&shown, &given], &out, constants(key(SIZE, 28, false), None, true, colour, 0.0));
        });
        read(&gpu, &out, SIZE)[0]
    };
    assert!(apart(&[laid(1.0)], &[model], 8) <= 1);
    let (kept, before, asked) = (linear(laid(0.0)), linear(was), linear(model));
    assert!((light(kept) / light(asked) - 1.0).abs() < 0.04, "{kept:?} is not as bright as {asked:?}");
    for i in 0..3 {
        let (now, then) = (kept[i] / light(kept), before[i] / light(before));
        assert!((now / then - 1.0).abs() < 0.06, "colour {i}: {now} was {then}");
    }
    let half = linear(laid(0.5));
    assert!(half[0] > kept[0] && half[0] < asked[0], "{half:?}");
}

/// The library itself, from where a player's would be found.
#[test]
#[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
fn the_library_works_on_a_picture() {
    let gpu = Gpu::get().expect("a card");
    let folders = folders();
    println!("NGX: {folders:?}, {:?}", super::super::dlss::prepare(&gpu.device, &folders));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let size = [1280, 720];
    // (Darner's file, past NGX: its whole path.)
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let mut feature = Err(String::new());
    gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
    let feature = feature.map_err(|said| why_not(able, ngx, &said)).expect("the model");
    let [picture, out] = [(); 2].map(|()| written(&gpu.device, size, PROXY).unwrap());
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said };
    let mut done = Err(String::new());
    // SAFETY: an open list; all live until it has run.
    gpu.run(|l| unsafe {
        turn(l, &[&out], Lie::Home, Lie::Written);
        done = feature.evaluate(l, &picture, &out, size, &inputs, true);
        turn(l, &[&out], Lie::Written, Lie::Home);
    });
    done.expect("a picture");
}

/// SMPTE ST 2084, one channel: a code of ten bits as nits.
fn nits(code: u32) -> f64 {
    let p = (f64::from(code) / 1023.0).powf(1.0 / 78.84375);
    10_000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)
}

/// A step of the eight bits the model works with is some 45 of the ten bits in PQ near black: it must neither lift black nor cut off what is dark.
/// What is brighter gets the model's change, and so does all of an ordinary picture.
#[test]
fn the_model_s_steps_do_not_move_black_in_hdr() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    // The picture's grey levels, and what is made of them if the model answers so many steps more than it was shown.
    let laid = |hdr: bool, level: &dyn Fn(u32) -> u32, steps: i32| {
        let (format, bits) = if hdr { (24, 10) } else { (28, 8) };
        let (seen, key, white) = (seen_as(format, hdr).unwrap(), key(SIZE, format, hdr), hdr.then_some(150.0));
        let grey = |c: u32| c | c << bits | c << (2 * bits) | if hdr { 3 << 30 } else { 0xff00_0000 };
        let picture = filled(&gpu, SIZE, seen, |x, _| grey(level(x)));
        let [shown, out] = [PROXY, seen].map(|format| written(&gpu.device, SIZE, format).unwrap());
        // SAFETY: an open list; all live until it has run.
        gpu.run(|l| unsafe { encode(&bridge, &mut Outputs::new(l, view_generation()), (&picture, seen), &shown, key, white) });
        let was = read(&gpu, &shown, SIZE);
        let given = filled(&gpu, SIZE, PROXY, |x, y| (was[(y * SIZE[0] + x) as usize] & 255).saturating_add_signed(steps).min(255) * 0x1_0101 | 0xff00_0000);
        // SAFETY: as above.
        gpu.run(|l| unsafe { resolve(&bridge, &mut Outputs::new(l, view_generation()), (&picture, seen), [&shown, &given], &out, constants(key, white, true, 1.0, 0.0)) });
        read(&gpu, &out, SIZE)[..SIZE[0] as usize].iter().map(|t| t & ((1 << bits) - 1)).collect::<Vec<_>>()
    };
    let level = |x: u32| 4 * x;
    for steps in [-4, -1, 1, 4] {
        let now = laid(true, &level, steps);
        assert_eq!(now[0], 0, "{steps} steps: black");
        for (x, &now) in (1..).zip(&now[1..]) {
            let was = level(x);
            // One step: no more than a tenth or two of the light, a few codes.
            assert!(steps.abs() > 1 || now.abs_diff(was) <= 8, "{steps} steps: {was} is {now}");
            assert!(now > 0 && nits(now) < 2.0 * nits(was) + 0.01, "{steps} steps: {was} is {now}");
            assert!(if steps < 0 { now <= was } else { now >= was }, "{steps} steps: {was} is {now}");
        }
    }
    // At 2 and at 9 nits four steps are 213 and 309 as the model has them, and very nearly so here.
    for (was, whole, less) in [(200, 213, 2), (300, 309, 1)] {
        let now = laid(true, &|_| was, 4)[0];
        assert!(now.abs_diff(whole) <= less, "{was} is {now}, not {whole}");
    }
    // An ordinary picture: the answer itself.
    assert_eq!(laid(false, &|x| x, 4), (0..SIZE[0]).map(|x| x + 4).collect::<Vec<_>>());
}

/// What the model itself does to a night in HDR: unlit parts beside a few lights. `TEQUILA_NR_DIRECT`: Darner's file.
#[test]
#[ignore = "needs a card and a driver that have it, and the file"]
fn the_model_leaves_the_black_of_an_hdr_night() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let (size, ten) = ([1280, 720], DXGI_FORMAT_R10G10B10A2_UNORM);
    let key = Key { size, ..key(size, 24, true) };
    let white = Some(150.0);
    // Sixteen columns, each of one dark level with a fine grain, and a row of lamps above.
    let level = |x: u32| x / 80 * 12;
    let picture = filled(&gpu, size, ten, |x, y| {
        let grain = (x.wrapping_mul(73) ^ y.wrapping_mul(151)).wrapping_mul(2_654_435_761) >> 30;
        let code = if y < 200 && (x / 40 + y / 40) % 3 == 0 { 560 } else if level(x) == 0 { 0 } else { level(x) + grain };
        code | code << 10 | code << 20 | 3 << 30
    });
    let [shown, given] = [(); 2].map(|()| written(&gpu.device, size, PROXY).unwrap());
    let out = written(&gpu.device, size, ten).unwrap();
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said };
    let mut feature = Err(String::new());
    gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
    let features = [feature.map_err(|said| why_not(able, ngx, &said)).expect("the model")];
    for n in 0..8 {
        let mut done = Err(String::new());
        // SAFETY: an open list; all live until it has run.
        gpu.run(|l| unsafe {
            let mut outputs = Outputs::new(l, view_generation());
            encode(&bridge, &mut outputs, (&picture, ten), &shown, key, white);
            done = passes(&features, &mut outputs, &shown, [&given, &given], size, &inputs, n == 0);
            resolve(&bridge, &mut outputs, (&picture, ten), [&shown, &given], &out, constants(key, white, true, 1.0, 0.0));
        });
        done.expect("a picture");
    }
    let [before, after] = [&picture, &out].map(|t| read(&gpu, t, size));
    let [seen, answer] = [&shown, &given].map(|t| read(&gpu, t, size));
    let mut found = Vec::new();
    for column in 0..16u32 {
        // The mean, how much of it is black, and the mean light, of green.
        let of = |all: &[u32], bits: u32| {
            let green: Vec<u32> = (300..720).flat_map(|y| (column * 80 + 8..column * 80 + 72).map(move |x| (y * 1280 + x) as usize)).map(|i| all[i] >> bits & ((1 << bits) - 1)).collect();
            let mean = |f: &dyn Fn(u32) -> f64| green.iter().map(|&c| f(c)).sum::<f64>() / green.len() as f64;
            (mean(&|c| f64::from(c)), mean(&|c| f64::from(u8::from(c == 0))), mean(&nits))
        };
        let (was, now) = (of(&before, 10), of(&after, 10));
        println!("code {:5.1} ({:.4} nits) -> {:5.1} ({:.4} nits), {:.0}% clipped; the model: {:.2} -> {:.2} of 255", was.0, was.2, now.0, now.2, now.1 * 100.0, of(&seen, 8).0, of(&answer, 8).0);
        found.push((was, now));
    }
    assert!(found[0].1.2 < 0.001, "black is {} nits", found[0].1.2);
    assert!(found[1..].iter().all(|(_, now)| now.1 == 0.0), "dark parts are clipped");
}

/// What more passes take of the card, and that each goes on from the one before. `TEQUILA_NR_DIRECT`: Darner's file; `TEQUILA_NR_PASSES` (10).
#[test]
#[ignore = "needs a card and a driver that have it, and the file"]
fn several_passes_work_on_one_picture() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let most = std::env::var("TEQUILA_NR_PASSES").ok().and_then(|n| n.parse().ok()).unwrap_or(MOST_PASSES as usize);
    let size = [2560, 1440];
    let picture = filled(&gpu, size, PROXY, |x, y| (x * 5 & 255) | (y * 3 & 255) << 8 | ((x / 64 + y / 64) % 2 * 200) << 16 | 0xff00_0000);
    let [last, aside] = [(); 2].map(|()| written(&gpu.device, size, PROXY).unwrap());
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said };
    let mut features = Vec::new();
    let mut before = read(&gpu, &picture, size);
    for of in 1..=most {
        let mut feature = Err(String::new());
        gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
        match feature {
            Ok(feature) => features.push(feature),
            Err(said) => {
                println!("no pass {of}: {}", why_not(able, ngx, &said));
                break;
            }
        }
        let mut time = Duration::ZERO;
        for n in 0..12 {
            let mut done = Err(String::new());
            let begun = Instant::now();
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| done = unsafe { passes(&features, &mut Outputs::new(l, view_generation()), &picture, [&last, &aside], size, &inputs, n == 0) });
            done.expect("a picture");
            if n >= 2 {
                time += begun.elapsed() / 10;
            }
        }
        let after = read(&gpu, &last, size);
        println!("{of} passes: {:.1} ms; the last changed the one before by up to {}", time.as_secs_f64() * 1e3, apart(&before, &after, 8));
        assert!(after.iter().any(|&t| t & 0xff_ffff != 0), "the picture is black");
        before = after;
    }
    assert!(features.len() > 1);
    // SAFETY: a plain question.
    unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the device");
}

/// Each value of the menus' rows for the model is taken, and what it does to a picture; for F1's styles and presets it is only said.
/// `TEQUILA_NR_DIRECT`: Darner's file.
#[test]
#[ignore = "needs a card and a driver that have it, and the file"]
fn every_level_of_the_menu_is_taken() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let size = [1280, 720];
    // Soft shapes in the color of skin, with a grain, light on one side.
    let picture = filled(&gpu, size, PROXY, |x, y| {
        let grain = (x.wrapping_mul(73) ^ y.wrapping_mul(151)).wrapping_mul(2_654_435_761) >> 28;
        let light = 40 + x * 150 / 1280 + if (x / 160 + y / 120) % 2 == 0 { 40 } else { 0 } + grain;
        light | (light * 3 / 4) << 8 | (light * 3 / 5) << 16 | 0xff00_0000
    });
    let out = written(&gpu.device, size, PROXY).unwrap();
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said };
    let make = || {
        let mut feature = Err(String::new());
        gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
        feature.map_err(|said| why_not(able, ngx, &said))
    };
    let works = |feature: &Feature| {
        for _ in 0..3 {
            let mut done = Err(String::new());
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| unsafe {
                turn(l, &[&out], Lie::Home, Lie::Written);
                done = feature.evaluate(l, &picture, &out, size, &inputs, true);
                turn(l, &[&out], Lie::Written, Lie::Home);
            });
            done?;
        }
        Ok::<_, String>(read(&gpu, &out, size))
    };
    // The mean difference of a color, of 255.
    let far = |a: &[u32], b: &[u32]| {
        let of = |a: u32, b: u32| [0, 8, 16].map(|at| (a >> at & 255).abs_diff(b >> at & 255)).iter().sum::<u32>();
        a.iter().zip(b).map(|(&a, &b)| u64::from(of(a, b))).sum::<u64>() as f64 / (a.len() * 3) as f64
    };
    configure(DEFAULTS);
    let of_levels = [NrLevel::Intensity, NrLevel::Structure, NrLevel::Tone, NrLevel::Skin];
    of_levels.iter().for_each(|&of| ask_level(of, None));
    let feature = make().expect("the model");
    let (plain, usual) = (read(&gpu, &picture, size), works(&feature).expect("a picture"));
    println!("as it was: {:.2} from the picture; the same again: {:.2}", far(&plain, &usual), far(&usual, &works(&feature).unwrap()));
    for of in of_levels {
        let row = larp_game::settings::SETTINGS.iter().find(|s| s.target == larp_game::settings::Target::NrLevel(of)).unwrap();
        let mut told = Vec::new();
        for choice in row.choices {
            ask_level(of, Some(choice.value as f32));
            let now = works(&feature).unwrap_or_else(|e| panic!("{} = {}: {e}", row.key, choice.text));
            assert!(now.iter().any(|&t| t & 0xff_ffff != 0), "{} = {}: black", row.key, choice.text);
            told.push(format!("{} {:.2}/{:.2}", choice.text, far(&plain, &now), far(&usual, &now)));
        }
        ask_level(of, None);
        println!("{} (from the picture / from as it was): {}", row.key, told.join(", "));
    }
    assert!(far(&usual, &works(&feature).unwrap()) < 0.5, "back to as it was");
    drop(feature);
    for n in 0..4 {
        for (what, options) in [("style", Options { style: n, ..DEFAULTS }), ("preset", Options { preset: n, ..DEFAULTS })] {
            configure(options);
            match make().and_then(|feature| works(&feature)) {
                Ok(now) => println!("{what} {n}: {:.2} from as it was", far(&usual, &now)),
                Err(said) => println!("{what} {n}: refused, {said}"),
            }
        }
    }
    configure(DEFAULTS);
    // SAFETY: a plain question.
    unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the device");
}

/// Darner's file called past NGX, picture after picture for `TEQUILA_NR_SECONDS` (120): without Streamline Darner's own renderer lost the card's device
/// with it within half a minute. `TEQUILA_NR_DIRECT`: the file.
#[test]
#[ignore = "needs a card that has it, Tequila's file, and minutes of the card"]
fn darner_s_file_holds_for_a_while() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, _) = CORE.get().expect("the driver's part");
    let file = std::env::var_os("TEQUILA_NR_DIRECT").expect("the file");
    let direct = neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself");
    let of = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (size, work, seconds) = ([2560u32, 1440], of("TEQUILA_NR_WORK", 1440) as u32, of("TEQUILA_NR_SECONDS", 120));
    let work = [work * 16 / 9, work];
    let mut feature = Err(String::new());
    gpu.run(|l| feature = Feature::new(ngx, Some(direct), l, work));
    let feature = feature.expect("the model");
    println!("made at {work:?} for {size:?}");
    let pictures: Vec<_> = (0..6u32)
        .map(|n| filled(&gpu, work, PROXY, |x, y| ((x + 24 * n) * 5 & 255) | ((y * 3 + 11 * n) & 255) << 8 | (((x + 24 * n) / 64 + y / 64) % 2 * 200) << 16 | 0xff00_0000))
        .collect();
    let out = written(&gpu.device, work, PROXY).unwrap();
    let depth = written(&gpu.device, work, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, work, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: work, vectors_size: work, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let mut inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said };
    let mut shown = std::env::var_os("TEQUILA_NR_WINDOW").map(|_| Shown::new(&gpu, work));
    let begun = Instant::now();
    let mut n = 0;
    while begun.elapsed().as_secs() < seconds {
        let mut done = Err(String::new());
        let mut record = |l: &ID3D12GraphicsCommandList7| unsafe {
            turn(l, &[&out], Lie::Home, Lie::Written);
            done = feature.evaluate(l, &pictures[n % pictures.len()], &out, work, &inputs, n == 0);
            turn(l, &[&out], Lie::Written, Lie::Home);
        };
        match &mut shown {
            Some(shown) => shown.picture(&gpu, &out, record),
            // (An open list; all live until it has run.)
            None => gpu.run(&mut record),
        }
        done.unwrap_or_else(|e| panic!("picture {n}, after {:?}: {e}", begun.elapsed()));
        // SAFETY: a plain question.
        unsafe { gpu.device.GetDeviceRemovedReason() }.unwrap_or_else(|e| panic!("the device is lost at picture {n}, after {:?}: {e}", begun.elapsed()));
        inputs.said.reset = false;
        n += 1;
    }
    if let Some(shown) = &mut shown {
        shown.end();
    }
    let (before, after) = (read(&gpu, &pictures[(n - 1) % pictures.len()], work), read(&gpu, &out, work));
    println!("{n} pictures in {:?}; the last is changed by up to {} of 255", begun.elapsed(), apart(&before, &after, 8));
    assert!(after.iter().any(|&t| t & 0xff_ffff != 0), "the picture is black");
}

/// A window that shows each picture, with three on their way at once, as the game's has them.
struct Shown {
    swap: IDXGISwapChain3,
    fence: ID3D12Fence,
    frames: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList7, u64)>,
    n: u64,
}

impl Shown {
    fn new(gpu: &Gpu, [width, height]: [u32; 2]) -> Shown {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};
        use windows::Win32::Graphics::Dxgi::*;
        // SAFETY: plain creations, for a window of ours.
        unsafe {
            let class = windows::core::w!("STATIC");
            let window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class, class, WS_POPUP | WS_VISIBLE, 40, 40, 640, 360, None, None, None, None).expect("a window");
            let factory: IDXGIFactory5 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("DXGI");
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: PROXY,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForHwnd(&gpu.queue, window, &desc, None, None).expect("its buffers").cast().expect("its buffers");
            let frame = |_| {
                let of: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
                let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &of, None).expect("a list");
                list.Close().expect("a list closes");
                (of, list, 0)
            };
            Shown { swap, fence: gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence"), frames: (0..3).map(frame).collect(), n: 0 }
        }
    }

    fn picture(&mut self, gpu: &Gpu, out: &ID3D12Resource, record: impl FnOnce(&ID3D12GraphicsCommandList7)) {
        use windows::Win32::Graphics::Dxgi::DXGI_PRESENT_ALLOW_TEARING;
        let at = (self.n % 3) as usize;
        self.n += 1;
        let (of, list, last) = &mut self.frames[at];
        // SAFETY: the list has run before it is written anew; the window's buffer goes back to how a present wants it.
        unsafe {
            self.fence.SetEventOnCompletion(*last, Default::default()).expect("a wait");
            of.Reset().expect("the allocator");
            list.Reset(&*of, None).expect("the list");
            record(list);
            let buffer: ID3D12Resource = self.swap.GetBuffer(self.swap.GetCurrentBackBufferIndex()).expect("a buffer");
            let change = |before, after| {
                let change = D3D12_RESOURCE_TRANSITION_BARRIER { pResource: std::mem::transmute_copy(&buffer), Subresource: 0, StateBefore: before, StateAfter: after };
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, Anonymous: D3D12_RESOURCE_BARRIER_0 { Transition: std::mem::ManuallyDrop::new(change) }, ..Default::default() }]);
            };
            change(D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST);
            let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 } };
            list.CopyTextureRegion(&whole(&buffer), 0, 0, 0, &whole(out), None);
            change(D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT);
            list.Close().expect("the list closes");
            gpu.queue.ExecuteCommandLists(&[Some(list.cast().expect("a list"))]);
            self.swap.Present(0, DXGI_PRESENT_ALLOW_TEARING).ok().expect("a present");
            gpu.queue.Signal(&self.fence, self.n).expect("a signal");
            *last = self.n;
        }
    }

    fn end(&mut self) {
        // SAFETY: a plain wait.
        unsafe { self.fence.SetEventOnCompletion(self.n, Default::default()) }.expect("a wait");
    }
}
