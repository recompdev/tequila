use std::sync::Arc;

use super::super::dlssg::Work;
use super::super::fsrfg::tests::{fill, half, middle_row};
use super::super::generate::{Copies, Inputs, Lie, tests::*, turn};
use super::super::passes::texture;
use super::super::testgpu::Gpu;
use super::*;
use windows::Win32::Graphics::Dxgi::Common::*;

#[test]
fn the_library_is_only_given_what_fits() {
    let (full, drawn, room) = ([2560, 1440], [1280, 720], [1920, 1080]);
    let fits = |engines, ours: &[[u32; 2]]| does_not_fit(full, engines, ours.iter().copied()).is_none();
    assert!(fits([(drawn, room), (drawn, drawn)], &[full; 6]));
    assert!(!fits([(room, drawn), (drawn, drawn)], &[full; 6]), "more depth than there is");
    assert!(!fits([(drawn, room), ([0, 720], drawn)], &[full; 6]), "no movements");
    assert!(!fits([(drawn, room), (drawn, drawn)], &[full, full, drawn]), "a picture of another size");
}

/// Alone in its process, with `LARP_ANR_PATH` for the folder with its files: 2x, 4x and 6x, each picture where the movement says.
#[test]
#[ignore = "needs a card and ANR's files"]
fn the_library_makes_pictures_at_even_steps() {
    let gpu = Gpu::get().expect("a card");
    let _library = super::super::anr::tests::begins_for(&gpu);
    let (size, format) = ([1280, 720], DXGI_FORMAT_R8G8B8A8_UNORM);
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let copies = Arc::new(Copies::for_tests(of(size, DXGI_FORMAT_R32_FLOAT), of(size, DXGI_FORMAT_R16G16_FLOAT)));
    let made_for = For { size, format, bright: false };
    let began = Instant::now();
    while !ready(made_for).expect("it is made") {
        assert!(began.elapsed().as_secs() < 90, "it never comes");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    println!("made in {:?}", began.elapsed());
    let mut context = Context::take(made_for).expect("a context");
    let picture = of(size, format);
    let into: Vec<_> = (0..5).map(|_| of(size, format)).collect();
    // A white bar that goes forty points to the right each frame; what moves says so.
    let bar = |x: u32| move |px: u32, _: u32| if (x..x + 80).contains(&px) { 0xffff_ffffu32 } else { 0xff00_0000 };
    let mut n = 0;
    for count in [1usize, 3, 5] {
        for turn_of in 0..4 {
            let x = 100 + 40 * n;
            n += 1;
            fill(&gpu, &picture, format, bar(x));
            fill(&gpu, &copies.vectors, DXGI_FORMAT_R16G16_FLOAT, move |px, _| if (x..x + 80).contains(&px) { half(-40.0) } else { 0 });
            fill(&gpu, &copies.depth, DXGI_FORMAT_R32_FLOAT, move |px, _| if (x..x + 80).contains(&px) { 0.5f32.to_bits() } else { 0.1f32.to_bits() });
            let inputs = Inputs { copies: copies.clone(), moves: true, said: SAID_LARGE, view: None, consumed: Default::default() };
            let view = view_at(0.0);
            let into = &into[..count];
            let work = Work { picture: &picture, into, inputs: &inputs, view: &view, earlier: &view, reset: turn_of == 0, bright: false, field: None };
            let mut done = Err(String::new());
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| unsafe {
                let reads = [&picture, &copies.depth, &copies.vectors];
                let writes: Vec<_> = into.iter().collect();
                turn(l, &reads, Lie::Home, Lie::Read);
                turn(l, &writes, Lie::Home, Lie::Written);
                done = context.record(l, &work);
                turn(l, &writes, Lie::Written, Lie::Home);
                turn(l, &reads, Lie::Read, Lie::Home);
            });
            done.expect("pictures");
            for (k, into) in (1..).zip(into) {
                let row = middle_row(&gpu, into, format);
                let first = (0..1280).find(|&px| row[4 * px] > 128).map(|px| px as i32);
                let wanted = x as i32 - 40 + 40 * k / (count as i32 + 1);
                println!("{}x, picture {k}: the bar is at {first:?}, {wanted} is wanted", count + 1);
                if turn_of > 1 {
                    assert!((first.expect("a bar") - wanted).abs() <= 6, "{first:?} for {wanted}");
                }
            }
        }
    }
    let said: Vec<_> = gpu.complaints().into_iter().filter(|s| !s.contains("only Barrier commands")).collect();
    assert!(said.is_empty(), "{}", said.join(" | "));
}
