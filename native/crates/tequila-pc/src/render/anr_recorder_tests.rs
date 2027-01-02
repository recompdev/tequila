//! ANR's pictures through the engine's own recorder ([`super::super::super::anr::picture`]).
use super::super::super::anr::{self, tests::{HALF, begins_for, middle}};
use super::super::super::dlss_inputs::Numbers;
use super::super::super::fsrfg::tests::fill;
use super::super::super::generate::Said;
use super::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R11G11B10_FLOAT;

/// While the library makes what the picture takes on another thread, pictures are only made large; then they are its own, and nothing is in between.
/// (Alone in its process, with `LARP_ANR_PATH`.)
#[test]
#[ignore = "needs a card and ANR's files"]
fn anr_takes_over_while_pictures_go_on() {
    let Some(mut d) = Desk::new("anr", &[], &[]) else { panic!("a card") };
    let _library = begins_for(&d.gpu);
    let shape = |width: u32, height: u32, format: u32| [3, 0, 0, 0, width, 0, height, 1 | 1 << 16, format, 1, 0, 0, 5, 0u32];
    let (render, output) = ([1280, 720], [2560, 1440]);
    let of = |i: usize, size: [u32; 2], format: u32| d.r.textures.of(0xa000 + 0x100 * i, &shape(size[0], size[1], format)).expect("a texture");
    let (color, depth, vectors, out) = (of(0, render, 26), of(1, render, 41), of(2, render, 34), of(3, output, 10));
    fill(&d.gpu, &color.resource, DXGI_FORMAT_R11G11B10_FLOAT, |_, _| HALF);
    let mut context = anr::Context::new(0x29, render, output).expect("a context");
    let began = Instant::now();
    let (mut plain, mut its) = (0, 0);
    while its < 8 {
        assert!(began.elapsed() < Duration::from_secs(60), "it never comes");
        let said = Said {
            render, vectors_size: render, vectors_scale: [1.0; 2], jitter: [0.25, -0.25], reset: false, planes: [900.0, 0.2], fov: 1.0, inverted: true, vectors_jittered: false,
        };
        let numbers = Numbers { jitter: said.jitter, vectors_scale: [1.0; 2], milliseconds: 16.0, before_exposure: 1.0 };
        let engines = anr::Engines { color: &color, depth: &depth, vectors: &vectors, out: &out, exposure: None, masks: [None, None], output, numbers, said };
        let r = d.r.clone();
        // SAFETY: the context's thread.
        unsafe { anr::picture(&mut context, &mut d.rec, &r, &engines) }.expect("a picture");
        if context.is_at_work() { its += 1 } else { plain += 1 }
        d.rec.end();
        let is = middle(&d.gpu, &out.resource, output);
        assert!(is.iter().all(|v| (v - 0.5).abs() < 0.05), "{plain} plain, {its} its own: {is:?}");
    }
    println!("{plain} pictures were only made large, for {:?}", began.elapsed());
    assert!(plain > 0);
    drop(context);
    d.quiet();
}
