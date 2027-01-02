use super::super::fsrfg::tests::fill;
use super::super::passes::texture;
use super::super::testgpu::{Gpu, committed};
use super::*;
use windows::Win32::Graphics::Dxgi::Common::*;

#[test]
fn ray_reconstruction_goes_first_and_nothing_waits_for_what_is_being_made() {
    assert_eq!(does(true, true, true), Does::Rays);
    assert_eq!(does(true, true, false), Does::Rays);
    // Without the engine's surfaces, or before it is made: the plain one, or a picture that is only made large.
    assert_eq!([does(false, true, true), does(true, false, true)], [Does::Up; 2]);
    assert_eq!([does(false, true, false), does(true, false, false), does(false, false, false)], [Does::Plainly; 3]);
}

#[test]
fn the_engine_s_marks_are_told_in_the_library_s_words() {
    use tequila_anr::*;
    // (What the engine says in play: light, depth the other way round, and that the exposure is to be found.)
    assert_eq!(marks(0x29, false), HDR | VECTORS_AS_DRAWN | DEPTH_INVERTED | AUTO_EXPOSURE);
    assert_eq!(marks(0x29, true), marks(0x29, false) | ROUGHNESS_AS_PAINTED);
    assert_eq!(marks(super::VECTORS_AT_OUTPUT | super::VECTORS_JITTERED, false), VECTORS_JITTERED);
}

/// The library for a test, which is alone in its process: `LARP_ANR_PATH` names the folder with its files.
pub(in super::super) fn begins_for(gpu: &Gpu) -> Arc<Library> {
    let folder = folder().expect("LARP_ANR_PATH");
    // SAFETY: the tests' device, which stays as long as the library.
    let library = unsafe { Library::begin(&folder, gpu.device.as_raw(), |level, text| println!("{level:?}: {text}")) }.expect("the library");
    assert!(LIBRARY.set(library.clone()).is_ok());
    STAGE.store(BEGUN, Release);
    super::super::generate::offered_by_anr(library.able(Kind::Frames).map(|able| able.most_between));
    println!("{:?}", library.able(Kind::Rays));
    library
}

/// Half of white, as the engine keeps light (R11G11B10).
pub(in super::super) const HALF: u32 = 14 << 6 | 14 << 17 | 14 << 27;

fn number(half: u16) -> f32 {
    let (sign, exponent, rest) = (half >> 15, i32::from(half >> 10 & 31), f32::from(half & 0x3ff));
    let size = if exponent == 0 { rest / 1024.0 * 2f32.powi(-14) } else { (1.0 + rest / 1024.0) * 2f32.powi(exponent - 15) };
    if sign == 1 { -size } else { size }
}

/// Red, green and blue in the middle of a picture in halves of floats.
pub(in super::super) fn middle(gpu: &Gpu, picture: &ID3D12Resource, [w, h]: [u32; 2]) -> [f32; 3] {
    let pitch = (w * 8).next_multiple_of(256);
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * h), D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(picture, &buffer, DXGI_FORMAT_R16G16B16A16_FLOAT, [w, h], pitch, false);
    let texel = gpu.read_buffer(&buffer, u64::from(pitch * (h / 2) + w / 2 * 8), 8);
    [0, 1, 2].map(|i| number(u16::from_le_bytes([texel[2 * i], texel[2 * i + 1]])))
}

/// Nothing but the card's word lets go of what was made, and then no picture is needed for it.
#[test]
#[ignore = "needs a card and ANR's files"]
fn what_is_left_goes_without_another_picture() {
    let gpu = Gpu::get().expect("a card");
    let library = begins_for(&gpu);
    let mut context = Context::new(0x29, [1280, 720], [1920, 1080]).expect("a context");
    context.rays = Side::There(make(&library, Shape { marks: 0x29, render: [1280, 720], output: [1920, 1080] }, true).expect("a feature"));
    context.ends();
    assert_eq!(held(&LEFT).len(), 1);
    sweep(|_| false);
    assert_eq!(held(&LEFT).len(), 1, "a list on its way may use it");
    sweep(|_| true);
    assert!(held(&LEFT).is_empty());
    drop(context);
    assert!(held(&LEFT).is_empty(), "it went once");
}

/// Both kinds, from several drawn sizes, as the engine's lists have them: what is read is made ready in the list before, and all go to the card at once.
#[test]
#[ignore = "needs a card and ANR's files"]
fn the_library_makes_pictures_of_every_size_in_the_middle_of_many_lists() {
    let gpu = Gpu::get().expect("a card");
    let library = begins_for(&gpu);
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let output = [1920, 1080];
    for (rays, render) in [(false, [1280, 720]), (true, [1280, 720]), (false, output), (true, output), (false, [640, 368]), (true, [640, 368])] {
        let mut made = make(&library, Shape { marks: 0x29, render, output }, rays).expect("a feature");
        let [color, depth, vectors] = [DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R16G16_FLOAT].map(|format| of(render, format));
        let guides = [DXGI_FORMAT_R16G16B16A16_FLOAT; 3].map(|format| of(render, format));
        let distance = of(render, DXGI_FORMAT_R16_FLOAT);
        let out = of(output, DXGI_FORMAT_R16G16B16A16_FLOAT);
        let known = render == [1280, 720];
        if known {
            fill(&gpu, &color, DXGI_FORMAT_R11G11B10_FLOAT, |_, _| HALF);
            fill(&gpu, &depth, DXGI_FORMAT_R32_FLOAT, |_, _| 0.1f32.to_bits());
        }
        let list = || unsafe {
            let a: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let l: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &a, None).unwrap();
            (a, l)
        };
        for n in 0..6 {
            let numbers = Numbers { jitter: [0.25, -0.25], vectors_scale: [1.0; 2], milliseconds: 16.0, before_exposure: 1.0 };
            let one = One { color: &color, depth: &depth, vectors: &vectors, exposure: None, out: &out, render, numbers: &numbers, planes: [900.0, 0.2], reset: n == 0 };
            let reads = Reads { diffuse: &guides[0], specular: &guides[1], normals: &guides[2], distance: &distance, mirrored: Some(&vectors), camera: None };
            // Another's work before and behind it, as in a frame of the engine's.
            let lists = [list(), list(), list()];
            let mut done = Err(String::new());
            for (i, (_, l)) in lists.iter().enumerate() {
                if i == 1 {
                    done = one.record(l, &mut made.feature, rays.then_some(&reads), [None, None]);
                } else {
                    turn_pair(l, [Some(&depth), None], Is::Home, Is::Read);
                    turn_pair(l, [Some(&depth), None], Is::Read, Is::Home);
                }
                // SAFETY: a list of ours.
                unsafe { l.Close() }.unwrap();
            }
            done.unwrap_or_else(|why| panic!("{render:?}, rays {rays}, picture {n}: {why}"));
            // SAFETY: closed lists, waited for right behind this.
            unsafe { gpu.queue.ExecuteCommandLists(&lists.each_ref().map(|(_, l)| Some(l.cast().unwrap()))) };
            gpu.run(|_| {});
        }
        let is = middle(&gpu, &out, output);
        println!("{render:?}, rays {rays}: {is:?}");
        if known && !rays {
            assert!(is.iter().all(|v| (v - 0.5).abs() < 0.05), "{is:?}");
        }
        assert!(is.iter().all(|v| v.is_finite()), "{is:?}");
    }
    let said: Vec<_> = gpu.complaints().into_iter().filter(|s| !s.contains("only Barrier commands")).collect();
    assert!(said.is_empty(), "{}", said.join(" | "));
}
