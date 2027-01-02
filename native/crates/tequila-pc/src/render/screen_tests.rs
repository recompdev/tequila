//! What the window shows, read back from its buffers, for a window nobody sees.
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};
use windows::core::w;

use super::super::testgpu::{Gpu, committed};
use super::*;

#[path = "screen_menu_tests.rs"]
mod menu;

#[test]
fn explicit_vsync_never_allows_tearing() {
    assert_eq!(present_flags(1, true), DXGI_PRESENT(0));
    assert_eq!(present_flags(0, false), DXGI_PRESENT(0));
    assert_eq!(present_flags(0, true), DXGI_PRESENT_ALLOW_TEARING);
}

/// Keeps what the window shows of every frame.
#[derive(Clone, Default)]
struct Every(Arc<Mutex<Vec<Shot>>>);

impl Shots for Every {
    fn wants(&self, _: u64) -> bool {
        true
    }
    fn take(&self, _: u64, shot: Shot) {
        lock(&self.0).push(shot);
    }
}

pub(super) struct Never;

impl Shots for Never {
    fn wants(&self, _: u64) -> bool {
        false
    }
    fn take(&self, _: u64, _: Shot) {
        unreachable!()
    }
}

pub(in crate::render) fn presentation_test_gpu() -> Option<Gpu> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_1;
    // SAFETY: a software device and queue for small synthetic tests only.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().ok()?;
        let description = adapter.GetDesc1().ok()?;
        assert_ne!(description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 0);
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_1, &mut device).ok()?;
        let device = device?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default()
        }).ok()?;
        println!("synthetic presentation test adapter: WARP (vendor {:04x})", description.VendorId);
        Some(Gpu { device, queue })
    }
}

#[test]
fn an_unsubmitted_present_list_can_be_recorded_again_without_a_new_fence() {
    let Some(gpu) = presentation_test_gpu() else {
        eprintln!("skipped: no D3D12 WARP device for the presentation list test");
        return;
    };
    let mut air = Air::new(&gpu.device).unwrap();
    // SAFETY: a plain queue creation.
    let compute = unsafe {
        gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default()
        })
    }.unwrap();
    for (beside, queue, by) in [(false, &gpu.queue, By::Engine), (true, &compute, By::Beside)] {
        let i = air.opened(&gpu.device, beside).unwrap();
        let submitted = Arc::new(());
        let f = if beside { &mut air.beside[i] } else { &mut air.all[i] };
        f.keeps.push(Box::new(submitted.clone()));
        air.fly(i, queue, by).unwrap();
        let (n, last) = (air.n, air.last);
        assert!(!air.discard_recording(&gpu.device).unwrap(), "the submitted list is not abandoned");
        assert_eq!((air.n, air.last), (n, last));
        assert_eq!(Arc::strong_count(&submitted), 2);
        let f = if beside { &air.beside[i] } else { &air.all[i] };
        assert_eq!((f.until, f.by), (last[by as usize], by));
        air.wait(last[by as usize], by).unwrap();

        let j = air.opened(&gpu.device, beside).unwrap();
        assert_eq!(i, j);
        assert_eq!(Arc::strong_count(&submitted), 1);
        let held = Arc::new(());
        let f = if beside { &mut air.beside[j] } else { &mut air.all[j] };
        let (until, previous_by) = (f.until, f.by);
        f.keeps.push(Box::new(held.clone()));
        // The recording failed before fly: there is no new GPU work or fence.
        let again = air.opened(&gpu.device, beside).expect("an abandoned recording can be reused");
        assert_eq!(again, j);
        assert_eq!((air.n, air.last), (n, last));
        let f = if beside { &air.beside[j] } else { &air.all[j] };
        assert_eq!((f.until, f.by), (until, previous_by));
        assert!(f.keeps.is_empty());
        assert_eq!(Arc::strong_count(&held), 1);
        air.fly(again, queue, by).unwrap();
        assert_eq!(air.n, n + 1);
        air.wait(air.last[by as usize], by).unwrap();
    }
    assert!(gpu.complaints().is_empty());
}

#[test]
fn an_unsubmitted_present_close_failure_does_not_publish_a_fence() {
    let Some(gpu) = presentation_test_gpu() else {
        eprintln!("skipped: no D3D12 WARP device for the present close test");
        return;
    };
    let mut air = Air::new(&gpu.device).unwrap();
    let i = air.open(&gpu.device).unwrap();
    let (n, last, until, by) = (air.n, air.last, air.all[i].until, air.all[i].by);
    FAIL_NEXT_PRESENT_CLOSE.set(true);
    assert_eq!(air.fly(i, &gpu.queue, By::Engine), Err("injected present close failure".into()));
    assert_eq!((air.n, air.last, air.all[i].until, air.all[i].by), (n, last, until, by));
    assert_eq!(air.open(&gpu.device).unwrap(), i);
    air.fly(i, &gpu.queue, By::Engine).unwrap();
    assert_eq!(air.n, n + 1);
    air.wait(air.last[By::Engine as usize], By::Engine).unwrap();
    assert!(gpu.complaints().is_empty());
}

#[test]
fn an_unsubmitted_present_sheet_preserves_its_previous_reader() {
    let Some(gpu) = presentation_test_gpu() else {
        eprintln!("skipped: no D3D12 WARP device for the panel reservation test");
        return;
    };
    let mut sheets = Sheets::default();
    let pane = Arc::new(panel([0, 0], [1, 1], 0));
    Sheet::of(&mut sheets, &gpu.device, &pane, 0).unwrap();
    sheets.sent(17);

    // The same pane can be recorded while the previous reader has not landed.
    for _ in 0..2 {
        Sheet::of(&mut sheets, &gpu.device, &pane, 0).unwrap();
    }
    assert_eq!(sheets.all[0].until, u64::MAX);
    sheets.recover(true);
    assert_eq!(sheets.all[0].until, 17);
    assert!(sheets.all[0].previous_until.is_none());

    // An error after submission has no proof that this reader went away.
    Sheet::of(&mut sheets, &gpu.device, &pane, 0).unwrap();
    sheets.recover(false);
    assert_eq!(sheets.all[0].until, u64::MAX);
    Sheet::of(&mut sheets, &gpu.device, &pane, 0).unwrap();
    sheets.recover(true);
    assert_eq!(sheets.all[0].until, u64::MAX);
    Sheet::of(&mut sheets, &gpu.device, &pane, 0).unwrap();
    sheets.sent(19);
    assert_eq!(sheets.all[0].until, 19);
    assert_eq!(sheets.len(), 1);
}

#[test]
fn an_unsubmitted_present_frame_recovers_after_a_draw_or_readback_failure() {
    let Some(gpu) = presentation_test_gpu() else {
        eprintln!("skipped: no D3D12 WARP device for the present frame test");
        return;
    };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(every.clone()), hidden,
        |_| vec![Arc::new(panel([3, 1], [2, 2], 0))]).unwrap();
    let mut s = lock(&screen.0);
    s.apart = || false;
    let scene = 0x100usize;
    let _held = texture(&gpu, &textures, scene, [64, 32], 28, |_, _| 0xff00_0000);
    let planes = [plane(&scene, 0)];
    assert!(s.show(&planes, None).unwrap());
    let size = s.air.all.len();

    for readback in [false, true] {
        let (n, last, shown) = (s.air.n, s.air.last, s.shown);
        let shots = lock(&every.0).len();
        let why = if readback {
            FAIL_NEXT_READBACK.set(true);
            "injected picture readback failure"
        } else {
            // This chain and format are already in use. Fail its next draw, not the prewarm on creation.
            s.pass.made.retain(|((_, draw), _)| *draw != Draw::Picture);
            FAIL_NEXT_PIPELINE.set(Some(Draw::Picture));
            "injected pipeline failure"
        };
        assert_eq!(s.show(&planes, None), Err(why.into()));
        assert_eq!((s.air.n, s.air.last, s.shown, lock(&every.0).len()), (n, last, shown, shots));
        assert!(s.air.recording.is_some(), "the recording failed before it reached the card");

        assert!(s.show(&planes, None).unwrap());
        assert_eq!((s.shown, lock(&every.0).len()), (shown + 1, shots + 1));
        assert_eq!(s.air.all.len(), size);
        assert!(s.air.recording.is_none());
        assert!(s.sheets.all.iter().all(|s| s.until != u64::MAX && s.previous_until.is_none()));
        assert_eq!(at(lock(&every.0).last().unwrap(), 40, 20), 0xff00_0000);
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

pub(super) fn hidden([width, height]: [u32; 2]) -> Option<usize> {
    // SAFETY: a plain creation, with a class of the system's.
    unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, width as i32, height as i32, None, None, None, None) }
        .ok()
        .map(|w| w.0 as usize)
}

/// A texture of the engine's object `object` with these texels of four bytes.
pub(super) fn texture(gpu: &Gpu, all: &Textures, object: usize, [width, height]: [u32; 2], format: u32, texel: impl Fn(u32, u32) -> u32) -> Arc<Tex> {
    let tex = all.of(object, &[3, 0, 0, 0, width, 0, height, 1 | 1 << 16, format, 1, 0, 0, 5, 0]).unwrap();
    fill(gpu, &tex.resource, [width, height], format, texel);
    tex
}

fn fill(gpu: &Gpu, into: &ID3D12Resource, [width, height]: [u32; 2], format: u32, texel: impl Fn(u32, u32) -> u32) {
    let pitch = (4 * width).next_multiple_of(256);
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch * height), D3D12_RESOURCE_FLAG_NONE);
    let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody releases.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: kind,
        Anonymous: what,
    };
    // SAFETY: rows inside the buffer, a copy of all of them, run before the buffer goes.
    unsafe {
        let mut p = std::ptr::null_mut();
        from.Map(0, None, Some(&mut p)).unwrap();
        for y in 0..height {
            for x in 0..width {
                p.cast::<u8>().add((pitch * y + 4 * x) as usize).cast::<u32>().write(texel(x, y));
            }
        }
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT(format as i32), Width: width, Height: height, Depth: 1, RowPitch: pitch },
        };
        let to = place(into, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let of = place(&from, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        gpu.run(|l| l.CopyTextureRegion(&to, 0, 0, 0, &of, None));
    }
}

/// How many pictures of [`panels`]' size there were, and the panels now.
static ASKED: Mutex<(u32, Vec<Arc<Pane>>)> = Mutex::new((0, Vec::new()));

/// Panels over pictures of 16 x 8, new ones with every fourth picture; none over others. (Pixels are drawn four at a time: the first one's edges go
/// through such fours.)
fn panels(size: [u32; 2]) -> Vec<Arc<Pane>> {
    if size != [16, 8] {
        return Vec::new();
    }
    let (n, now) = &mut *lock(&ASKED);
    if n.is_multiple_of(4) {
        *now = vec![Arc::new(panel([3, 1], [5, 3], *n)), Arc::new(panel([12, 6], [8, 8], *n))];
    }
    *n += 1;
    // (The first two pictures have none.)
    if *n > 2 { now.clone() } else { Vec::new() }
}

/// A panel whose texels cover nothing, half, all.
fn panel(at: [u32; 2], size: [u32; 2], n: u32) -> Pane {
    let texels = (0..size[0] * size[1]).map(|i| [0, 0x8020_4060, 0xff00_0000 | (n & 63) << 18 | i][i as usize % 3]).collect();
    Pane { at, size, texels }
}

pub(super) fn plane(object: &usize, colours: u32) -> Plane {
    Plane { token: 0, count: 1, resources: object, part: [0; 2], colours, rest: [0; 7] }
}

fn at(s: &Shot, x: u32, y: u32) -> u32 {
    let i = s.pitch * y as usize + 4 * x as usize;
    u32::from_le_bytes(s.rows[i..i + 4].try_into().unwrap())
}

/// Colours eight bits each, red first.
fn eight(c: u32) -> [i32; 3] {
    [c & 255, c >> 8 & 255, c >> 16 & 255].map(|c| c as i32)
}

fn ten(c: u32) -> [i32; 3] {
    [c & 1023, c >> 10 & 1023, c >> 20 & 1023].map(|c| c as i32)
}

fn near(a: [i32; 3], b: [i32; 3], by: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

#[test]
fn the_window_shows_the_picture_and_the_interface_over_it() {
    shown_by(|| false);
}

/// The same with a queue for the window alone.
#[test]
fn a_window_with_its_own_queue_shows_the_same() {
    shown_by(|| true);
}

/// Every second frame is for a photo: that one is shown and kept without the panels, and the others have them.
#[test]
fn a_photo_is_without_the_panels_and_the_next_frame_has_them_again() {
    #[derive(Clone, Default)]
    struct Photos(Arc<Mutex<Vec<(u64, Shot)>>>);
    impl Shots for Photos {
        fn wants(&self, _: u64) -> bool {
            true
        }
        fn take(&self, frame: u64, shot: Shot) {
            lock(&self.0).push((frame, shot));
        }
        fn bare(&self, frame: u64) -> bool {
            frame.is_multiple_of(2)
        }
    }
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let photos = Photos::default();
    let panel = |_| vec![Arc::new(Pane { at: [36, 16], size: [8, 8], texels: vec![0xff00_ff00; 64] })];
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(photos.clone()), hidden, panel).unwrap();
    let scene = 0x100usize;
    let _held = texture(&gpu, &textures, scene, [64, 32], 28, |x, y| 0xff00_0000 | x << 8 | y);
    for _ in 0..8 {
        // SAFETY: a picture of the test's, there for the call.
        unsafe { screen.show(1, &plane(&scene, 0)) };
    }
    drop(screen);
    let photos = lock(&photos.0);
    let (bare, with): (Vec<_>, Vec<_>) = photos.iter().partition(|(frame, _)| frame.is_multiple_of(2));
    assert!(!bare.is_empty() && !with.is_empty(), "{} and {}", bare.len(), with.len());
    assert!(bare.iter().all(|(_, shot)| at(shot, 40, 20) == 0xff00_2814), "a panel is in the photo");
    assert!(with.iter().all(|(_, shot)| at(shot, 40, 20) == 0xff00_ff00), "the panel is gone from other frames");
    // Beside the panel both are the picture.
    assert!(photos.iter().all(|(_, shot)| at(shot, 10, 5) == 0xff00_0a05));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The window changes over from one queue to the other and back, and nothing is lost.
#[test]
fn a_window_gets_its_own_queue_and_loses_it() {
    static APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(every.clone()), hidden, |_| Vec::new()).unwrap();
    lock(&screen.0).apart = || APART.load(std::sync::atomic::Ordering::Relaxed);
    let scene = 0x100usize;
    let _held = texture(&gpu, &textures, scene, [64, 32], 28, |x, y| 0xff00_0000 | x << 8 | y);
    for n in 0..8 {
        APART.store(n / 2 % 2 == 1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: a picture of the test's, there for the call.
        unsafe { screen.show(1, &plane(&scene, 0)) };
        let s = lock(&screen.0);
        assert_eq!((s.presents.is_some(), s.shown), (n / 2 % 2 == 1, n + 1), "{:?}", s.whys);
    }
    assert!(lock(&every.0).iter().all(|shot| at(shot, 40, 20) == 0xff00_2814));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn failed_prewarm_keeps_the_chain_and_draws_every_panel_on_creation_and_resize() {
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

    if !super::super::dlss_inputs::says("LARP_PC_PANEL_PREWARM") {
        return;
    }
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(every.clone()), hidden, |_| Vec::new()).unwrap();
    let mut s = lock(&screen.0);
    s.apart = || false;
    let cbv = s.pass.pane_signature.is_some();
    let mut swap = None;
    for (i, failed) in [Draw::Picture, Draw::InlinePanel, Draw::Panel].into_iter().enumerate() {
        if failed == Draw::Panel && !cbv {
            break;
        }
        let (size, format) = if i == 1 { ([32, 16], 87) } else { ([16, 8], 28) };
        let object = 0x100 + i;
        let _held = texture(&gpu, &textures, object, size, format, |_, _| 0xff00_0000);
        let planes = [plane(&object, 0)];
        let format = shown_as(format).unwrap();

        // Fail the shared upload on creation too. A later resize can reclaim the lazy pages.
        FAIL_NEXT_PIPELINE.set(Some(failed));
        FAIL_NEXT_UPLOAD.set(i == 0);
        s.over = |_| Vec::new();
        assert!(s.show(&planes, None).unwrap());
        assert!(FAIL_NEXT_PIPELINE.get().is_none() && !FAIL_NEXT_UPLOAD.get());
        let chain = s.chain.as_ref().unwrap();
        assert_eq!((chain.size, chain.format), (size, format));
        assert_eq!(&chain.swap, swap.get_or_insert_with(|| chain.swap.clone()));
        let has = |draw| s.pass.made.iter().any(|(key, _)| *key == (format, draw));
        assert!(has(Draw::Picture), "the first draw retries the picture");
        assert_eq!(has(Draw::InlinePanel), failed != Draw::InlinePanel);
        assert_eq!(has(Draw::Panel), cbv && failed != Draw::Panel);
        assert_eq!(s.pass.slots.shared, i != 0);
        if i != 0 {
            assert_eq!(s.pass.slots.pages.len(), 1);
            assert_eq!(s.pass.slots.pages[0].0, s.sheets.all[0].buffer);
        }

        // Each draw has its own pixel. The last one needs inline constants even with CBVs enabled.
        s.over = |_| (0..=SHARED_PANES as u32).map(|x| Arc::new(Pane { at: [x, 0], size: [1; 2], texels: vec![0xff00_ff00] })).collect();
        let (psos, uploads) = PRESENT_CREATIONS.get();
        assert!(s.show(&planes, None).unwrap());
        assert!(s.whys.is_empty(), "{:?}", s.whys);
        if i == 0 {
            assert!(PRESENT_CREATIONS.get().1 > uploads, "the first panels allocate lazily");
        } else {
            assert_eq!(PRESENT_CREATIONS.get(), (psos + 1, uploads), "only the missing pipeline is created");
        }
        let shots = lock(&every.0);
        assert_eq!(shots.len(), 2 * (i + 1));
        let shot = shots.last().unwrap();
        assert_eq!((shot.size, shot.format), (size, format));
        for x in 0..=SHARED_PANES as u32 {
            assert_eq!(at(shot, x, 0), 0xff00_ff00, "panel {x} on frame {}", s.shown);
        }
        assert_eq!(at(shot, 0, 1), 0xff00_0000);
    }
    let window = s.chain.as_ref().unwrap().window;
    drop(swap);
    drop(s);
    drop(screen);
    // SAFETY: this thread created the window and the chain has retired.
    unsafe { DestroyWindow(HWND(window as _)) }.unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

fn shown_by(apart: fn() -> bool) {
    // Both queue variants reset and advance the same panel sequence. Own it for the whole capture.
    static CAPTURE: Mutex<()> = Mutex::new(());
    let _capture = lock(&CAPTURE);
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(every.clone()), hidden, panels).unwrap();
    lock(&screen.0).apart = apart;
    *lock(&ASKED) = (0, Vec::new());
    // (The present draws on the queue itself: what fills the textures has to be there first, as the engine's lists are.)
    let (scene, over, large, unknown) = (0x100usize, 0x200usize, 0x300usize, 0x400usize);
    let picture = |x: u32, y: u32| 0xff00_0000 | x * 15 | y * 30 << 8 | (x ^ y) * 9 << 16;
    // Nothing, half of a colour, all of one.
    let interface = |x: u32, _: u32| [0, 0x8000_4020, 0xff30_60c0, 0][x as usize % 4];
    let _held = [
        texture(&gpu, &textures, scene, [16, 8], 28, picture),
        texture(&gpu, &textures, over, [16, 8], 29, interface),
        texture(&gpu, &textures, large, [32, 24], 24, |x, y| 3 << 30 | x * 33 | y * 40 << 10 | 1023 << 20),
    ];
    // SAFETY: pictures of the test's, there for the calls.
    let show = |planes: &[Plane]| unsafe { screen.show(planes.len() as u32, planes.as_ptr()) };
    show(&[plane(&scene, 0), plane(&over, 0)]);
    show(&[plane(&scene, 0)]);
    show(&[plane(&large, 0)]);
    show(&[plane(&unknown, 0)]);
    show(&[]);
    let shots = lock(&every.0);
    let kinds: Vec<_> = shots.iter().map(|s| (s.size, s.format, s.white)).collect();
    let (eights, tens) = (DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM);
    assert_eq!(kinds, [([16, 8], eights, 0.0), ([16, 8], eights, 0.0), ([32, 24], tens, 0.0)], "{}", screen.line());
    for (x, y) in (0..16).flat_map(|x| (0..8).map(move |y| (x, y))) {
        let (under, i) = (eight(picture(x, y)), interface(x, y));
        let left = 1.0 - f64::from(i >> 24) / 255.0;
        let mut want = under;
        want.iter_mut().zip(eight(i)).for_each(|(u, i)| *u = (f64::from(*u) * left).round() as i32 + i);
        assert!(near(eight(at(&shots[0], x, y)), want, 1), "{x} {y}: {:x?} for {want:x?}", at(&shots[0], x, y));
        assert_eq!(at(&shots[1], x, y), picture(x, y), "{x} {y}");
    }
    assert_eq!(ten(at(&shots[2], 31, 23)), [31 * 33, 23 * 40, 1023]);
    // As a picture of eight bits a colour.
    let rows = plain(&shots[2]).unwrap();
    let i = shots[2].pitch * 23 + 4 * 31;
    assert_eq!(rows[i..i + 4], [255, (23.0 * 40.0 / 1023.0 * 255.0f64).round() as u8, 255, 255]);
    drop(shots);
    // Panels of ours lie over both, texel for texel, each picture with its own; what goes beyond the picture is not seen.
    for _ in 0..12 {
        show(&[plane(&scene, 0), plane(&over, 0)]);
    }
    let shots = lock(&every.0);
    for (i, shot) in shots.iter().enumerate().skip(3) {
        // (That many pictures of this size came before: two, and those of this loop.)
        let n = (i as u32 - 1) / 4 * 4;
        for (x, y) in (0..16).flat_map(|x| (0..8).map(move |y| (x, y))) {
            let mut want = eight(at(&shots[0], x, y));
            for (from, size) in [([3, 1], [5, 3]), ([12, 6], [8, 8])] {
                let Some([px, py]) = x.checked_sub(from[0]).zip(y.checked_sub(from[1])).map(|(x, y)| [x, y]).filter(|p| p[0] < size[0] && p[1] < size[1]) else { continue };
                let t = panel(from, size, n).texels[(py * size[0] + px) as usize];
                let left = 1.0 - f64::from(t >> 24) / 255.0;
                let over = [t >> 16 & 255, t >> 8 & 255, t & 255].map(|c| c as i32);
                want.iter_mut().zip(over).for_each(|(w, o)| *w = (f64::from(*w) * left).round() as i32 + o);
            }
            assert!(near(eight(at(shot, x, y)), want, 1), "picture {i}, {x} {y}: {:x} for {want:x?}", at(shot, x, y));
        }
    }
    let sheets = lock(&screen.0).sheets.len();
    assert!(sheets <= 2 * IN_THE_AIR, "{sheets} sheets");
    let line = screen.line();
    assert!(line.contains("15 frames shown, 13 with something laid over") && line.contains("16x8 of format 28"), "{line}");
    assert!(line.contains("nothing was drawn into its picture\": 1"), "{line}");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn a_paused_compute_queue_releases_the_model_without_another_submission() {
    let Some(gpu) = Gpu::get() else { return };
    let mut air = Air::new(&gpu.device).unwrap();
    let model = Arc::new(());
    let index = air.opened(&gpu.device, true).unwrap();
    let flight = &mut air.beside[index];
    flight.keeps.push(Box::new(model.clone()));
    flight.by = By::Beside;
    flight.until = 2;
    // SAFETY: a private test fence with no submitted work.
    unsafe { air.fences[By::Beside as usize].Signal(1).unwrap() };
    let completed = air.done(By::Beside);
    air.beside[index].retire_completed(&[2, 2, completed, 2]);
    air.beside[index].retire_completed(&[u64::MAX; 4]);
    assert_eq!(Arc::strong_count(&model), 2);
    // SAFETY: the same private fence.
    unsafe { air.fences[By::Beside as usize].Signal(2).unwrap() };
    let completed = air.done(By::Beside);
    air.beside[index].retire_completed(&[0, 0, completed, 0]);
    assert_eq!(Arc::strong_count(&model), 1);
    // SAFETY: the list is still open and was never submitted.
    unsafe { air.beside[index].list.Close().unwrap() };
    assert!(gpu.complaints().is_empty());
}

#[test]
fn presents_go_round_with_few_lists_and_let_go_of_what_they_showed() {
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), hidden, |_| Vec::new()).unwrap();
    let (first, second) = (0x100usize, 0x200usize);
    let one = texture(&gpu, &textures, first, [64, 32], 28, |x, y| x * y);
    let two = texture(&gpu, &textures, second, [64, 32], 28, |x, _| x);
    let before = (Arc::strong_count(&one), Arc::strong_count(&two));
    // SAFETY: as above.
    let show = |object: &usize| unsafe { screen.show(1, &raw const *Box::leak(Box::new(plane(object, 0)))) };
    show(&first);
    assert_eq!(Arc::strong_count(&one), before.0 + 1, "the list still reads it, as far as anybody knows");
    for _ in 0..4 * IN_THE_AIR {
        show(&second);
    }
    let s = &mut *lock(&screen.0);
    assert!(s.air.all.len() <= IN_THE_AIR && s.shown == 4 * IN_THE_AIR as u64 + 1, "{} lists, {:?}", s.air.all.len(), s.whys);
    s.settle().unwrap();
    assert!(Arc::strong_count(&two) <= before.1 + IN_THE_AIR);
    assert_eq!(Arc::strong_count(&one), before.0, "its list ran, and was used again");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// An overlay keeps a reference while the window switches presentation queues.
#[test]
fn a_window_whose_old_buffers_somebody_holds_shows_new_ones() {
    static APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn same_window(size: [u32; 2]) -> Option<usize> {
        static WINDOW: OnceLock<Option<usize>> = OnceLock::new();
        *WINDOW.get_or_init(|| hidden(size))
    }
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), same_window, |_| Vec::new()).unwrap();
    lock(&screen.0).apart = || APART.load(std::sync::atomic::Ordering::Relaxed);
    let scene = 0x100usize;
    let _held = texture(&gpu, &textures, scene, [64, 32], 28, |x, y| 0xff00_0000 | x | y << 8);
    let show = |round: u64, composed: bool| {
        APART.store(round % 2 != 0, std::sync::atomic::Ordering::Relaxed);
        for _ in 0..5 {
            // SAFETY: a picture of the test's, there for the call.
            unsafe { screen.show(1, &plane(&scene, 0)) };
        }
        let s = lock(&screen.0);
        assert_eq!(s.shown, 5 * (round + 1), "{:?}", s.whys);
        let chain = s.chain.as_ref().unwrap();
        assert_eq!((chain.composition.is_some(), chain.size), (composed, [64, 32]));
        assert!(!composed || !chain.tears);
    };
    show(0, false);
    let held = lock(&screen.0).chain.as_ref().unwrap().swap.clone();
    show(1, true);
    // SAFETY: a live chain, held only by this test.
    assert_eq!(unsafe { held.GetDesc1() }.unwrap().Width, 8);
    show(2, true);
    drop(held);
    show(3, false);
    lock(&screen.0).settle().unwrap();
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The present's draw into a target of the test's own, which is read back.
fn drawn(gpu: &Gpu, pass: &mut Pass, size: [u32; 2], format: DXGI_FORMAT, white: f32, under: &Tex, bright: bool, over: Option<&Tex>) -> Shot {
    drawn_on(gpu, pass, Canvas::of(size, None), format, white, under, bright, over)
}

#[allow(clippy::too_many_arguments)]
fn drawn_on(gpu: &Gpu, pass: &mut Pass, canvas: Canvas, format: DXGI_FORMAT, white: f32, under: &Tex, bright: bool, over: Option<&Tex>) -> Shot {
    let size = canvas.size;
    // SAFETY: a target of the test's with its view; lists run before anything goes.
    unsafe {
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: size[0].into(),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let device: ID3D12Device10 = gpu.device.cast().unwrap();
        let mut target: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device
            .CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_RENDER_TARGET, None, None, None, &mut target)
            .unwrap();
        let target = target.unwrap();
        let views = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
        let views: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&views).unwrap();
        let view = views.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateRenderTargetView(&target, None, view);
        let mut read = None;
        let laid = Laid {
            under: Part { texture: &under.resource, format: DXGI_FORMAT(under.format as i32), bright },
            over: over.map(|o| Part { texture: &o.resource, format: DXGI_FORMAT(o.format as i32), bright: false }),
            white,
            shines: SHINES.get(),
        };
        gpu.run(|l| {
            pass.draw(&gpu.device, l, 0, view, canvas, [under.title.width as u32, under.title.height], format, &laid).unwrap();
            barrier(l, &target, Use::Target, Use::CopiedFrom);
            read = Some(read_back(&gpu.device, l, &target).unwrap());
        });
        let (bytes, rows) = read.unwrap();
        Shot { size, format, pitch: rows.RowPitch as usize, rows: mapped(&bytes).unwrap(), white }
    }
}

const PLAIN: Wanted = Wanted { exposure: 0.0, warmth: 0.0, lift: 0.0, scale: 1.0, at_edge: false, radar: true, zone: 1.0 };

/// The coverage seen by DLSS-G must line up with what the player sees, including rescaled HUD elements.
#[test]
fn ui_coverage_matches_the_composited_interface() {
    let Some(gpu) = Gpu::get() else { return };
    let all = Textures::new(&gpu.device).unwrap();
    let size = [64, 36];
    let scene = texture(&gpu, &all, 0x100, size, 28, |_, _| 0xff00_0000);
    let ui = texture(&gpu, &all, 0x200, size, 28, |x, y| match (x, y) {
        (2..10, 29..34) | (24..40, 26..30) => 0xffff_ffff,
        (24..40, 30) => 0x8080_8080,
        _ => 0,
    });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    pass.pipeline(&gpu.device, DXGI_FORMAT_R8_UNORM, Draw::InlinePanel).unwrap();
    let mask = drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8_UNORM, 0.0, &scene, false, Some(&ui));
    let normal = drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &scene, false, Some(&ui));
    let alpha = |s: &Shot, x: u32, y: u32| s.rows[s.pitch * y as usize + x as usize];
    // Premultiplied white over black makes the red channel a reference for coverage.
    for y in 0..size[1] {
        for x in 0..size[0] {
            let expected = (at(&normal, x, y) & 255) as u8;
            assert!(alpha(&mask, x, y).abs_diff(expected) <= 1, "coverage at ({x}, {y})");
        }
    }
    assert_eq!([29, 30, 31].map(|y| alpha(&mask, 30, y)), [255, 128, 0]);
    pass.wanted = || Wanted { scale: 0.5, ..PLAIN };
    let moved = drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8_UNORM, 0.0, &scene, false, Some(&ui));
    assert_eq!((alpha(&moved, 2, 34), alpha(&moved, 6, 33)), (255, 0));
    let empty = drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8_UNORM, 0.0, &scene, false, None);
    assert_eq!(alpha(&empty, 30, 29), 0);
    assert!(gpu.complaints().is_empty());
}

/// The radar's corner gets smaller, larger or goes to the edge; the rest of the interface stays where it is.
#[test]
fn the_radar_has_a_size_and_a_place_of_its_own() {
    let Some(gpu) = Gpu::get() else { return };
    const PLANE: [u32; 2] = [64, 36];
    const RADAR: u32 = 0xff20_c040;
    const REST: u32 = 0xff80_1010;
    let textures = Textures::new(&gpu.device).unwrap();
    // The radar fills x 2..10, y 29..34; something else is in the upper right corner.
    let interface = |x: u32, y: u32| match (x, y) {
        (2..10, 29..34) => RADAR,
        (56.., ..8) => REST,
        _ => 0,
    };
    let under = texture(&gpu, &textures, 0x100, PLANE, 28, |_, _| 0xff00_0000);
    let wide = texture(&gpu, &textures, 0x300, [64, 24], 28, |_, _| 0xff00_0000);
    let over = texture(&gpu, &textures, 0x200, PLANE, 28, interface);
    let mut pass = Pass::new(&gpu.device).unwrap();
    let mut look = |under: &Tex, size: [u32; 2], wanted: fn() -> Wanted| {
        pass.wanted = wanted;
        drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, under, false, Some(&over))
    };
    let count = |s: &Shot, c: u32| (0..s.size[0]).flat_map(|x| (0..s.size[1]).map(move |y| (x, y))).filter(|&(x, y)| at(s, x, y) == c).count();
    let shot = look(&under, PLANE, || PLAIN);
    assert_eq!((count(&shot, RADAR), count(&shot, REST)), (40, 64));
    // Half as large, from the lower left corner: x 1..5, y 32.5..35.
    let shot = look(&under, PLANE, || Wanted { scale: 0.5, ..PLAIN });
    assert_eq!((at(&shot, 2, 34), at(&shot, 6, 33), at(&shot, 3, 30)), (RADAR, 0xff00_0000, 0xff00_0000));
    assert_eq!(count(&shot, REST), 64);
    // Half as large again: x 3..15, y 25.5..33.
    let shot = look(&under, PLANE, || Wanted { scale: 1.5, ..PLAIN });
    assert_eq!((at(&shot, 13, 27), at(&shot, 13, 31), at(&shot, 1, 30), count(&shot, REST)), (RADAR, RADAR, 0xff00_0000, 64));
    // No radar: a menu may have something there.
    let shot = look(&under, PLANE, || Wanted { scale: 1.5, radar: false, ..PLAIN });
    assert_eq!(count(&shot, RADAR), 40);
    // In a narrow zone the radar is further in, x 18..26, and gets half as large from the zone's corner: x 17..21, y 32.5..35.
    let inside = texture(&gpu, &textures, 0x400, PLANE, 28, |x, y| if (18..26).contains(&x) && (29..34).contains(&y) { RADAR } else { interface(x + 64, y) });
    pass.wanted = || Wanted { scale: 0.5, zone: 0.5, ..PLAIN };
    let shot = drawn(&gpu, &mut pass, PLANE, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&inside));
    assert_eq!((at(&shot, 17, 34), at(&shot, 22, 33), at(&shot, 24, 31), at(&shot, 9, 34)), (RADAR, 0xff00_0000, 0xff00_0000, 0xff00_0000));
    let mut look = |under: &Tex, size: [u32; 2], wanted: fn() -> Wanted| {
        pass.wanted = wanted;
        drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, under, false, Some(&over))
    };
    // On a wider picture the interface keeps its shape in the middle, and the radar goes to the edge if it is to.
    let shot = look(&wide, [64, 24], || PLAIN);
    assert_eq!((at(&shot, 14, 21), at(&shot, 4, 21), at(&shot, 50, 2), at(&shot, 60, 2)), (RADAR, 0xff00_0000, REST, 0xff00_0000));
    let shot = look(&wide, [64, 24], || Wanted { at_edge: true, ..PLAIN });
    assert_eq!((at(&shot, 14, 21), at(&shot, 4, 21), at(&shot, 50, 2)), (0xff00_0000, RADAR, REST));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The card with a vehicle's name stands on the radar and is higher than its corner, and the game's large radar is wider than that. Each goes in one piece,
/// whatever the size, and so does what the generated pictures are told of it.
#[test]
fn what_stands_on_the_radar_goes_with_it_in_one_piece() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [320, 180];
    const RADAR: u32 = 0xff20_c040;
    const CARD: u32 = 0xff80_1010;
    const REST: u32 = 0xff10_1080;
    const BLACK: u32 = 0xff00_0000;
    let textures = Textures::new(&gpu.device).unwrap();
    // As seen at 2560x1440 with a name of two lines: the radar from 0.82 of the height on, the card from 0.707 to 0.811. The large radar begins at 0.76
    // and goes to 0.231 of the width, not 0.175; the card is as wide as before.
    let interface = |large: bool, card: bool| {
        move |x: u32, y: u32| match (x, y) {
            (6..74, 137..176) if large => RADAR,
            (6..56, 117..135) if large && card => CARD,
            (6..56, 148..176) if !large => RADAR,
            (6..56, 128..146) if !large && card => CARD,
            (6..56, 100..110) | (6..56, 6..20) | (120..200, 130..170) => REST,
            _ => 0,
        }
    };
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, |_, _| BLACK);
    let wide = texture(&gpu, &textures, 0x200, [430, 180], 28, |_, _| BLACK);
    let with = texture(&gpu, &textures, 0x300, SIZE, 28, interface(false, true));
    let without = texture(&gpu, &textures, 0x400, SIZE, 28, interface(false, false));
    let large = texture(&gpu, &textures, 0x500, SIZE, 28, interface(true, true));
    let mut pass = Pass::new(&gpu.device).unwrap();
    let mut look = |under: &Tex, over: &Tex, format: DXGI_FORMAT, wanted: fn() -> Wanted| {
        pass.wanted = wanted;
        drawn(&gpu, &mut pass, [under.title.width as u32, under.title.height], format, 0.0, under, false, Some(over))
    };
    // From where to where a colour goes in a column and in a row, and how much of it there is.
    let extent = |s: &Shot, c: u32| {
        let of: Vec<_> = (0..s.size[1]).flat_map(|y| (0..s.size[0]).map(move |x| (x, y))).filter(|&(x, y)| at(s, x, y) == c).collect();
        let ends = |n: fn(&(u32, u32)) -> u32| [of.iter().map(n).min().unwrap(), of.iter().map(n).max().unwrap() + 1];
        (ends(|p| p.0), ends(|p| p.1), of.len() as u32)
    };
    let scaled: [(f32, fn() -> Wanted); 4] = [
        (0.5, || Wanted { scale: 0.5, ..PLAIN }),
        (0.75, || Wanted { scale: 0.75, ..PLAIN }),
        (1.25, || Wanted { scale: 1.25, ..PLAIN }),
        (1.5, || Wanted { scale: 1.5, ..PLAIN }),
    ];
    let radars = [(&with, [(CARD, 56.0, 128.0, 146.0), (RADAR, 56.0, 148.0, 176.0)]), (&large, [(CARD, 56.0, 117.0, 135.0), (RADAR, 74.0, 137.0, 176.0)])];
    for ((scale, wanted), (over, parts)) in scaled.into_iter().flat_map(|s| radars.map(|r| (s, r))) {
        let shot = look(&under, over, DXGI_FORMAT_R8G8B8A8_UNORM, wanted);
        for (c, end, from, to) in parts {
            let ([left, right], [top, bottom], many) = extent(&shot, c);
            assert_eq!(many, (right - left) * (bottom - top), "{scale}: {c:x} is one piece without a hole");
            // (A pixel at an edge that lies between two is a mixture.)
            for (is, of) in [(left, 6.0 * scale), (right, end * scale), (top, 180.0 - (180.0 - from) * scale), (bottom, 180.0 - (180.0 - to) * scale)] {
                assert!((is as f32 - of).abs() <= 1.0, "{scale}: {c:x} ends at {is}, not at {of}");
            }
        }
        // What does not belong to it stays, except where a larger card covers it.
        if scale < 1.0 {
            assert_eq!(extent(&shot, REST).2, 50 * 10 + 50 * 14 + 80 * 40);
        }
        let cover = look(&under, over, DXGI_FORMAT_R8_UNORM, wanted);
        for (x, y) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))) {
            let covered = cover.rows[cover.pitch * y as usize + x as usize];
            assert!(at(&shot, x, y) == BLACK || covered != 0, "{scale}: something is at ({x}, {y}) and nobody is told");
            // (What covers a pixel by a 255th may leave its colour black.)
            assert!(at(&shot, x, y) != BLACK || covered <= 1, "{scale}: nothing is at ({x}, {y})");
        }
    }
    for (scale, wanted) in scaled {
        // Without a card only the radar moves, from the corner it always had.
        let shot = look(&under, &without, DXGI_FORMAT_R8G8B8A8_UNORM, wanted);
        let (_, [top, _], _) = extent(&shot, RADAR);
        assert!((top as f32 - (180.0 - 32.0 * scale)).abs() <= 1.0, "{scale}");
        assert_eq!(at(&shot, 30, 105), REST, "{scale}");
    }
    // At its own size nothing is done to it.
    let shot = look(&under, &with, DXGI_FORMAT_R8G8B8A8_UNORM, || PLAIN);
    assert_eq!((extent(&shot, CARD), extent(&shot, RADAR)), (([6, 56], [128, 146], 50 * 18), ([6, 56], [148, 176], 50 * 28)));
    // On a wider picture it goes to the edge with the radar, as large as it is.
    let shot = look(&wide, &with, DXGI_FORMAT_R8G8B8A8_UNORM, || Wanted { at_edge: true, ..PLAIN });
    let ([left, right], [top, bottom], many) = extent(&shot, CARD);
    assert_eq!(many, (right - left) * (bottom - top));
    for (is, of) in [(left, 6), (right, 56), (top, 128), (bottom, 146)] {
        assert!(is.abs_diff(of) <= 1, "it ends at {is}, not at {of}");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// A window of another shape has black beside the picture, which stays as it is, and the interface lies on it as before.
#[test]
fn a_canvas_has_black_around_the_picture() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 8];
    let textures = Textures::new(&gpu.device).unwrap();
    let picture = |x: u32, y: u32| 0xff00_0040 | x * 15 << 8 | y * 30 << 16;
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, picture);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| if x == 3 { 0xff30_60c0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let canvas = Canvas { size: [24, 12], at: [4, 2], picture: SIZE };
    let shot = drawn_on(&gpu, &mut pass, canvas, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
    for (x, y) in (0..24).flat_map(|x| (0..12).map(move |y| (x, y))) {
        let want = match (x, y) {
            (7, 2..10) => 0xff30_60c0,
            (4..20, 2..10) => picture(x - 4, y - 2),
            _ => 0xff00_0000,
        };
        assert_eq!(at(&shot, x, y), want, "{x} {y}");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn a_window_has_two_to_four_buffers() {
    assert_eq!([None, Some("2"), Some(" 4 "), Some("9"), Some("0"), Some("many")].map(buffers_asked), [3, 2, 4, 4, 2, 3]);
    assert_eq!((buffers_for(None, false), buffers_for(None, true)), (3, 4));
    assert_eq!((buffers_for(Some("3"), true), buffers_for(Some("2"), true)), (3, 2));
}

#[test]
fn streamlines_window_has_a_third_buffer_while_nothing_is_generated() {
    assert_eq!(resting_buffers(2, false, None, true), 3);
    // Who names a number of the window's; of Streamline's; and as before.
    assert_eq!([Some("2"), Some("4")].map(|said| resting_buffers(2, false, said, true)), [2, 4]);
    assert_eq!([2, 4].map(|its| resting_buffers(its, true, Some("3"), true)), [2, 4]);
    assert_eq!(resting_buffers(2, false, Some("3"), false), 2);
}

/// A larger picture than the window is for: a pixel is the mean of what is under it, as light.
#[test]
fn a_larger_picture_is_brought_to_the_window_as_light() {
    let Some(gpu) = Gpu::get() else { return };
    let textures = Textures::new(&gpu.device).unwrap();
    // Black and white in turn; the last columns are one colour.
    let under = texture(&gpu, &textures, 0x100, [24, 12], 28, |x, y| if x >= 18 { 0xff40_8020 } else { [0xff00_0000, 0xffff_ffff][(x + y) as usize % 2] });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let mut look = |size| drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, None);
    // Half of the light is 186 of 255, not 128.
    let half = look([12, 6]);
    assert!(near(eight(at(&half, 3, 3)), [186; 3], 1) && at(&half, 11, 5) == 0xff40_8020, "{:x}", at(&half, 3, 3));
    // One and a half: the corner has all of one texel, half of two and a quarter of one.
    let part = look([16, 8]);
    let light = |of: f64| (of.powf(1.0 / 2.2) * 255.0).round() as i32;
    assert!(near(eight(at(&part, 0, 0)), [light(1.0 / 2.25); 3], 1) && at(&part, 15, 7) == 0xff40_8020, "{:x}", at(&part, 0, 0));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The picture gets brighter as light does, on either kind of screen, and what lies over it stays as it is.
#[test]
fn the_picture_is_brighter_under_the_interface() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let grey = |x: u32, _: u32| 0xff00_0000 | (x * 16) * 0x01_0101;
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, grey);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |_, y| if y == 0 { 0xff30_60c0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || Wanted { exposure: 1.0, ..PLAIN };
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
    for x in 0..16 {
        let want = ((f64::from(x * 16) / 255.0).powf(2.2) * 2.0).min(1.0).powf(1.0 / 2.2) * 255.0;
        assert!(near(eight(at(&shot, x, 2)), [want.round() as i32; 3], 1), "{x}: {:x} for {want}", at(&shot, x, 2));
        assert_eq!(at(&shot, x, 0), 0xff30_60c0, "the interface");
    }
    // White of 100 nits is one of 200.
    let ten_bits = DXGI_FORMAT_R10G10B10A2_UNORM;
    let shot = drawn(&gpu, &mut pass, SIZE, ten_bits, 100.0, &over, false, None);
    let mut twice = Pass::new(&gpu.device).unwrap();
    twice.wanted = || PLAIN;
    let want = drawn(&gpu, &mut twice, SIZE, ten_bits, 200.0, &over, false, None);
    assert!(near(ten(at(&shot, 3, 0)), ten(at(&want, 3, 0)), 1), "{:?} for {:?}", ten(at(&shot, 3, 0)), ten(at(&want, 3, 0)));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// A cooler picture loses its yellow, a warmer one gets some; grey stays as bright, on either kind of screen, and what lies over it as it is.
#[test]
fn the_picture_is_cooler_or_warmer_under_the_interface() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, |x: u32, _: u32| 0xff00_0000 | (x * 12) * 0x01_0101);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |_, y| if y == 0 { 0xff30_60c0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    for (wanted, warmth) in [((|| Wanted { warmth: -1.0, ..PLAIN }) as fn() -> Wanted, -1.0), (|| Wanted { warmth: 0.5, ..PLAIN }, 0.5)] {
        pass.wanted = wanted;
        let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
        let tint = Wanted { warmth, ..PLAIN }.tint(false).map(f64::from);
        let weighed = tint[0] * 0.2126 + tint[1] * 0.7152 + tint[2] * 0.0722;
        assert!((weighed - 1.0).abs() < 1e-5 && (tint[2] > tint[0]) == (warmth < 0.0), "{tint:?}");
        for x in 0..16 {
            let light = (f64::from(x * 12) / 255.0).powf(2.2);
            let want = tint.map(|t| ((light * t).min(1.0).powf(1.0 / 2.2) * 255.0).round() as i32);
            assert!(near(eight(at(&shot, x, 2)), want, 1), "{x}: {:x} for {want:?}", at(&shot, x, 2));
            assert_eq!(at(&shot, x, 0), 0xff30_60c0, "the interface");
        }
    }
    // In HDR: white of 100 nits has less red and more blue than before.
    let white = texture(&gpu, &textures, 0x300, SIZE, 28, |_, _| 0xffff_ffff);
    let ten_bits = DXGI_FORMAT_R10G10B10A2_UNORM;
    let mut shown = |wanted: fn() -> Wanted| {
        pass.wanted = wanted;
        ten(at(&drawn(&gpu, &mut pass, SIZE, ten_bits, 100.0, &white, false, None), 3, 1))
    };
    let [plain, cool] = [shown(|| PLAIN), shown(|| Wanted { warmth: -1.0, ..PLAIN })];
    assert!(cool[0] < plain[0] - 10 && cool[2] > plain[2] + 10, "{plain:?} {cool:?}");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// Dark parts get lighter and bright ones do not, nor does the interface.
#[test]
fn dark_parts_of_the_picture_are_lifted() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, |x: u32, _: u32| 0xff00_0000 | (x * 16) * 0x01_0101);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |_, y| if y == 0 { 0xff00_0000 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || Wanted { lift: 0.3, ..PLAIN };
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
    for x in 0..16 {
        let had = f64::from(x * 16) / 255.0;
        let want = (had + 0.3 * (1.0 - 2.0 * had).max(0.0).powi(2)) * 255.0;
        assert!(near(eight(at(&shot, x, 2)), [want.round() as i32; 3], 1), "{x}: {:x} for {want}", at(&shot, x, 2));
        assert_eq!(at(&shot, x, 0), 0xff00_0000, "the interface");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// On a screen in HDR they get more light, by up to four times: black stays black, and from 40 nits on the picture stays to the bit.
#[test]
fn dark_parts_of_a_bright_picture_get_more_light() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [64, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    // Greys from nothing to about 1,500 nits.
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, |x: u32, _: u32| 3 << 30 | (x * 13) * 0x10_0401);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |_, y| if y == 0 { 0xff00_0000 } else { 0 });
    let [mut most, mut half, mut plain] = [(); 3].map(|()| Pass::new(&gpu.device).unwrap());
    most.wanted = || Wanted { lift: 0.3, ..PLAIN };
    half.wanted = || Wanted { lift: 0.15, ..PLAIN };
    plain.wanted = || PLAIN;
    let ten_bits = DXGI_FORMAT_R10G10B10A2_UNORM;
    let [most, half, plain] = [&mut most, &mut half, &mut plain].map(|p| drawn(&gpu, p, SIZE, ten_bits, 200.0, &under, true, Some(&over)));
    let grey = |shot: &Shot, x: u32| (at(shot, x, 2) & 1023) as i32;
    assert_eq!([grey(&most, 0), grey(&half, 0)], [0, 0], "black");
    let (mut dark, mut lit) = (0, 0);
    for x in 1..SIZE[0] {
        let had = light(grey(&plain, x));
        assert!(grey(&most, x) > grey(&most, x - 1) && grey(&half, x) > grey(&half, x - 1), "{x}: what was brighter is brighter");
        assert_eq!(at(&most, x, 0), at(&plain, x, 0), "the interface");
        if had >= 40.0 {
            assert_eq!([at(&most, x, 2), at(&half, x, 2)], [at(&plain, x, 2); 2], "{had} nits");
            lit += 1;
        } else if (0.05..0.5).contains(&had) {
            // (Ten bits are coarse down there.)
            let [by_most, by_half] = [&most, &half].map(|shot| light(grey(shot, x)) / had);
            assert!((by_most - 4.0).abs() < 0.2 && (by_half - 2.5).abs() < 0.15, "{had} nits: {by_most} and {by_half} times");
            dark += 1;
        }
    }
    assert!(dark >= 3 && lit >= 20, "{dark} dark ones, {lit} bright ones");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

thread_local!(static SHINES: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) });

/// Ten bits to nits.
fn light(c: i32) -> f64 {
    let p = (f64::from(c) / 1023.0).powf(1.0 / 78.84375);
    10000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)
}

/// Read the actual HDR10 output for both UI paths. A change to UI white cannot alter an uncovered pixel.
#[test]
fn reno4_game_ui_white_is_independent_of_the_scene() {
    let gpu = Gpu::get().expect("D3D12 device for UI brightness test");
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, |_, _| 3 << 30 | 500 * 0x10_0401);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| if x < 8 { 0xffff_ffff } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let mut scene = None;
    let samples: [(f64, fn() -> Option<f32>); 4] = [(48.0, || Some(48.0)), (178.0, || Some(178.0)), (203.0, || Some(203.0)), (500.0, || Some(500.0))];
    for as_light in [false, true] {
        for (nits, ui) in samples {
            pass.renodx_ui = ui;
            SHINES.set(as_light.then_some(150.0));
            let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM, 150.0, &under, true, Some(&over));
            SHINES.set(None);
            eprintln!("Native light={as_light} requested={nits} measured={:.2}", light(ten(at(&shot, 2, 1))[0]));
            for code in ten(at(&shot, 2, 1)) {
                assert!((light(code - 2)..=light(code + 2)).contains(&nits), "{as_light} {} for {nits}", light(code));
            }
            let bare = at(&shot, 12, 1);
            assert_eq!(*scene.get_or_insert(bare), bare);
            assert_ne!(bare & 0x3fff_ffff, 0);
        }
    }
    // A LUT-graded backbuffer passes through exactly. Both blending paths still apply UI white.
    pass.test_lut_graded = true;
    for as_light in [false, true] {
        for (nits, ui) in samples {
            pass.renodx_ui = ui;
            SHINES.set(as_light.then_some(150.0));
            let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM, 150.0, &under, true, Some(&over));
            SHINES.set(None);
            assert_eq!(ten(at(&shot, 12, 1)), [500; 3]);
            for code in ten(at(&shot, 2, 1)) {
                assert!((light(code - 2)..=light(code + 2)).contains(&nits));
            }
        }
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The interface over a picture in HDR as the engine itself lays it: light over light, of which the power 0.65 of its cover is kept back.
#[test]
fn an_interface_is_laid_over_a_bright_picture_as_light() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let scene = |x: u32, y: u32| 3 << 30 | (300 + x * 20) | (300 + y * 100) << 10 | 500 << 20;
    // White, half a grey, black that covers half, nothing.
    let colours = [0xffff_ffffu32, 0x8040_4040, 0x8000_0000, 0];
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, scene);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| *colours.get(x as usize).unwrap_or(&0));
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    SHINES.set(Some(300.0));
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM, 150.0, &under, true, Some(&over));
    SHINES.set(None);
    for y in 0..4 {
        for (x, c) in colours.iter().enumerate() {
            let own = 300.0 * (f64::from(c & 255) / 255.0).powf(2.2);
            let through = 1.0 - (f64::from(c >> 24) / 255.0).powf(0.65);
            for (got, had) in ten(at(&shot, x as u32, y)).into_iter().zip(ten(scene(x as u32, y))) {
                let want = own + through * light(had);
                assert!((light(got - 2)..=light(got + 2)).contains(&want), "{x} {y}: {} for {want}", light(got));
            }
        }
        assert_eq!(at(&shot, 9, y) & 0x3fff_ffff, scene(9, y) & 0x3fff_ffff, "nothing over it: to the bit");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The screen refused HDR after the engine was told of it: its picture is brought to an ordinary one, dark, middle and bright in their order.
#[test]
fn a_bright_picture_is_shown_on_an_ordinary_screen() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, |x, _| 3 << 30 | (x * 64) * 0x10_0401);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| if x == 15 { 0xff10_90e0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM, 0.0, &under, true, Some(&over));
    let mut before = -1;
    for x in 0..15 {
        let l = light(x * 64) / f64::from(hdr::ORDINARY);
        let l = if l > 0.75 { 1.0 - 0.25 * ((0.75 - l) * 4.0).exp() } else { l };
        let want = (l.powf(1.0 / 2.2) * 1023.0).round() as i32;
        let got = ten(at(&shot, x as u32, 1));
        assert!(near(got, [want; 3], 3), "{x}: {got:?} for {want}");
        assert!(got[0] >= before);
        before = got[0];
    }
    assert!(near(ten(at(&shot, 15, 1)), [0xe0, 0x90, 0x10].map(|c| c * 1023 / 255), 1), "the interface is an ordinary one already");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// On a screen in HDR: the engine's picture is made for it, the interface is not.
#[test]
fn an_interface_for_an_ordinary_screen_is_brought_to_a_bright_one() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R10G10B10A2_UNORM;
    let textures = Textures::new(&gpu.device).unwrap();
    let scene = |x: u32, y: u32| 3 << 30 | x * 60 | y * 200 << 10 | 700 << 20;
    // White, grey, colours; one that covers half of what is under it, one that is not there.
    let colours = [0xffff_ffffu32, 0xff80_8080, 0xff10_90e0, 0xffff_0000, 0x8040_2010, 0];
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, scene);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| *colours.get(x as usize).unwrap_or(&0));
    let mut pass = Pass::new(&gpu.device).unwrap();
    // SAFETY: a target of the test's with its view; lists run before anything goes.
    let mut drawn = |white: f32, under: &Tex, bright: bool, over: Option<&Tex>| unsafe {
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: SIZE[0].into(),
            Height: SIZE[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let device: ID3D12Device10 = gpu.device.cast().unwrap();
        let mut target: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device
            .CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_RENDER_TARGET, None, None, None, &mut target)
            .unwrap();
        let target = target.unwrap();
        let views = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
        let views: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&views).unwrap();
        let view = views.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateRenderTargetView(&target, None, view);
        let mut read = None;
        gpu.run(|l| {
            let part = |t: &'static ID3D12Resource, format: u32, bright| Part { texture: t, format: DXGI_FORMAT(format as i32), bright };
            // (They outlive the call.)
            let lent = |t: &Tex| std::mem::transmute::<&ID3D12Resource, &'static ID3D12Resource>(&t.resource);
            let laid = Laid { under: part(lent(under), under.format, bright), over: over.map(|o| part(lent(o), o.format, false)), white, shines: None };
            pass.draw(&gpu.device, l, 0, view, Canvas::of(SIZE, None), SIZE, FORMAT, &laid).unwrap();
            barrier(l, &target, Use::Target, Use::CopiedFrom);
            read = Some(read_back(&gpu.device, l, &target).unwrap());
        });
        let (bytes, rows) = read.unwrap();
        Shot { size: SIZE, format: FORMAT, pitch: rows.RowPitch as usize, rows: mapped(&bytes).unwrap(), white }
    };
    // 100 nits are 0.50808 of the scale, in every colour.
    let shot = drawn(100.0, &under, true, Some(&over));
    assert_eq!(ten(at(&shot, 0, 0)), [520; 3], "white");
    // Seen as an ordinary screen shows it, the interface has its own colours again, and the picture is as it was where nothing covers it.
    let seen = plain(&shot).unwrap();
    for (x, c) in colours.iter().enumerate().take(4) {
        let there = u32::from_le_bytes(seen[4 * x..4 * x + 4].try_into().unwrap());
        assert!(near(eight(there), eight(*c), 2), "{x}: {there:x} for {c:x}");
    }
    for y in 0..4 {
        assert_eq!(at(&shot, 5, y) & 0x3fff_ffff, scene(5, y) & 0x3fff_ffff);
        assert_eq!(at(&shot, 15, y) & 0x3fff_ffff, scene(15, y) & 0x3fff_ffff);
    }
    // Half a colour over half of what is under it: what it would be alone, as much of it as covers.
    let nits = |c: f64| {
        let p = (c / 10000.0).powf(0.1593017578125);
        ((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p)).powf(78.84375)
    };
    let covers = 128.0 / 255.0;
    let l = [0x10, 0x20, 0x40].map(|c| (f64::from(c) / 128.0).powf(2.2));
    let wide = [[0.6274039, 0.3292830, 0.0433131], [0.0690973, 0.9195404, 0.0113623], [0.0163914, 0.0880133, 0.8955953]]
        .map(|m| m.iter().zip(l).map(|(m, l)| m * l).sum::<f64>());
    let under_it = ten(scene(4, 2));
    let want: [i32; 3] =
        std::array::from_fn(|i| (nits(wide[i] * 100.0) * covers * 1023.0 + f64::from(under_it[i]) * (1.0 - covers)).round() as i32);
    assert!(near(ten(at(&shot, 4, 2)), want, 2), "{:?} for {want:?}", ten(at(&shot, 4, 2)));
    // A picture that is not made for such a screen (its menus while it starts) is brought there as well.
    let shot = drawn(100.0, &over, false, None);
    assert_eq!(ten(at(&shot, 0, 0)), [520; 3]);
    // And on an ordinary screen nothing is done to anything.
    let shot = drawn(0.0, &under, false, None);
    assert_eq!(at(&shot, 7, 3), scene(7, 3));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The driver's own library makes pictures between ours and the window shows them all, in turn. Only with `TEQUILA_DLSSG=1` (the library stays for the
/// whole process), on a card that has it; `TEQUILA_DLSSG=neural`: of what neural rendering makes of ours; `TEQUILA_DLSSG=fsr`: AMD's library makes
/// them (`LARP_FSR_PATH`: where it is). The last ten come while somebody else's present takes long.
#[test]
fn dlss_makes_pictures_between_those_of_a_window() {
    use super::super::{dlss, generate, neural, nvidia_files};
    let how = std::env::var("TEQUILA_DLSSG").unwrap_or_default();
    let (neural_too, by_amd) = (how == "neural", how == "fsr");
    if how != "1" && !neural_too && !by_amd {
        return;
    }
    const SIZE: [u32; 2] = [1280, 720];
    let gpu = Gpu::get().unwrap();
    if by_amd {
        super::super::fsr::install(&gpu.device);
        // (Nobody chose, and DLSS is not there: it stands in.)
        assert_eq!(generate::asked().1, generate::Generator::Fsr);
    } else {
        println!("{:?}", dlss::prepare(&gpu.device, &nvidia_files::folders()));
    }
    neural::ask(neural_too);
    generate::ask(std::env::var("TEQUILA_DLSSG_EACH").ok().and_then(|n| n.parse().ok()).unwrap_or(1));
    let each = generate::wanted().unwrap();
    assert!(each > 0);
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), hidden, |_| Vec::new()).unwrap();
    let make = |object: usize, format, flags| textures.of(object, &[3, 0, 0, 0, SIZE[0], 0, SIZE[1], 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap();
    let (scene, over) = (0x100usize, 0x200usize);
    let _held = [make(scene, 24, 5), make(over, 28, 5)];
    let (depth, vectors) = (make(0x300, 40, 2), make(0x400, 34, 5));
    let show = |planes: &[Plane]| unsafe { screen.show(planes.len() as u32, planes.as_ptr()) };
    let planes = [plane(&scene, 0), plane(&over, 0)];
    for n in 0..40u64 {
        // (Ten in the middle are a menu's.)
        if !(20..30).contains(&n) {
            let mut inputs = None;
            gpu.run(|l| inputs = generate::copied(l, &depth, &vectors, generate::tests::SAID_LARGE));
            let mut inputs = inputs.unwrap_or_else(|| panic!("{:?}", generate::wanted()));
            inputs.view = Some(generate::tests::view_at(n as f32 * 0.1));
            if neural_too {
                let mut same = None;
                gpu.run(|l| same = neural::copied(l, &depth, &vectors, generate::tests::SAID_LARGE, Some(&inputs.copies)));
                neural::recorded(1 << 40 | n, same.unwrap());
                neural::ran(1 << 40 | n);
            }
            generate::recorded(1 << 40 | n, inputs);
            generate::ran(1 << 40 | n);
        }
        let slow = (n >= 30).then(|| {
            // (As the thread that shows them does it: the turn is taken with the lock, and kept without it.)
            let (s, (has, had)) = (lock(&screen.0), std::sync::mpsc::channel());
            let turn = s.turn.clone();
            let slow = std::thread::spawn(move || {
                let _its = lock(&turn);
                has.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(12));
            });
            had.recv().unwrap();
            assert!(s.turn.try_lock().is_err());
            slow
        });
        show(&planes);
        std::thread::sleep(std::time::Duration::from_millis(20));
        slow.into_iter().for_each(|slow| slow.join().unwrap());
    }
    let shown = frames::with_generated();
    let s = lock(&screen.0);
    assert_eq!(s.beside.is_some(), super::generated::beside() && !by_amd);
    println!("{} of the engine's, {} made, {shown:?} shown in the last second; {:?}", s.shown, s.generated.made(), s.whys);
    // The first of all and the first after the menu have nothing before them; nor has the second, if what makes them took long to be made.
    let made = s.generated.made();
    assert!(s.shown == 40 && [27, 28].contains(&(made / u64::from(each))) && made % u64::from(each) == 0, "{} {made} {:?}", s.shown, s.whys);
    assert!(s.whys.is_empty(), "{:?}", s.whys);
    drop(s);
    if neural_too {
        assert_eq!(neural::tests::state(), ("it works on the picture as shown".to_owned(), 30));
        neural::ask(false);
    }
    // Off: all of it goes, and frames are shown as they are.
    generate::ask(0);
    show(&planes);
    assert_eq!(lock(&screen.0).generated.made(), made);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// Intel's own swap chain stands in for a window's, makes pictures between ours, and goes again. Only with `TEQUILA_XEFG=1`, and `LARP_XESS_PATH` for
/// the folder with `libxess_fg.dll` and `libxell.dll`.
#[test]
fn xess_makes_pictures_between_those_of_a_window() {
    use super::super::{generate, xefg};
    if std::env::var("TEQUILA_XEFG").is_ok_and(|v| v == "1") {
        const SIZE: [u32; 2] = [1280, 720];
        let gpu = Gpu::get().unwrap();
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        // (Shown, but never in front: nothing is generated for a window nobody can see.)
        fn seen([width, height]: [u32; 2]) -> Option<usize> {
            // SAFETY: a plain creation, with a class of the system's.
            unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, 0, 0, width as i32, height as i32, None, None, None, None) }
                .ok()
                .map(|w| w.0 as usize)
        }
        let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), seen, |_| Vec::new()).unwrap();
        let make = |object: usize, format, flags| textures.of(object, &[3, 0, 0, 0, SIZE[0], 0, SIZE[1], 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap();
        // The second in ten bits a colour: the buffers are made anew.
        let (scene, ten, over) = (0x100usize, 0x180usize, 0x200usize);
        let _held = [make(scene, 28, 5), make(ten, 24, 5), make(over, 28, 5)];
        let (depth, vectors) = (make(0x300, 40, 2), make(0x400, 34, 5));
        generate::ask_generator(Some(3));
        let mut n = 0u64;
        let mut frames_of = |scene: &usize, frames: u64, menu: std::ops::Range<u64>| {
            let planes = [plane(scene, 0), plane(&over, 0)];
            for i in 0..frames {
                n += 1;
                if !menu.contains(&i) {
                    let mut inputs = None;
                    gpu.run(|l| inputs = generate::copied(l, &depth, &vectors, generate::tests::SAID_LARGE));
                    if let Some(mut inputs) = inputs {
                        inputs.view = Some(generate::tests::view_at(n as f32 * 0.1));
                        generate::recorded(1 << 41 | n, inputs);
                        generate::ran(1 << 41 | n);
                    }
                }
                unsafe { screen.show(2, planes.as_ptr()) };
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            let s = lock(&screen.0);
            (s.chain.as_ref().unwrap().intel.as_ref().map(|i| i.proxy.made()), s.shown, format!("{:?}", s.whys))
        };
        for (round, scene) in [scene, ten].iter().enumerate() {
            generate::ask(1);
            let on = frames_of(scene, 60, 20..30);
            println!("round {round}: {on:?}; {:?}", xefg::why_not());
            // The first of all and the first after the menu have nothing before them.
            assert!(on.0 == Some(48) && xefg::why_not().is_none() && on.2 == "{}", "{on:?}");
            // Off: the window has ordinary buffers again.
            generate::ask(0);
            let off = frames_of(scene, 5, 0..0);
            println!("round {round}, off: {off:?}");
            assert!(off.0.is_none() && off.2 == "{}", "{off:?}");
        }
        // From one format to another while it is on.
        generate::ask(1);
        frames_of(&scene, 20, 0..0);
        let on = frames_of(&ten, 60, 0..0);
        assert!(on.0 == Some(59) && on.2 == "{}", "{on:?}");
        generate::ask(0);
        generate::ask_generator(None);
        frames_of(&scene, 1, 0..0);
        assert!(xefg::why_not().is_none(), "{:?}", xefg::why_not());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}

/// What this thread's windows are told.
fn pumped() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
    // SAFETY: a place for a message, which goes to where it belongs.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&message);
        }
    }
}

/// The one window that is shown, behind all others and never in front, made so large.
fn behind([width, height]: [u32; 2]) -> Option<usize> {
    static ONE: Mutex<Option<usize>> = Mutex::new(None);
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BOTTOM, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos};
    // SAFETY: plain creations, with a class of the system's.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let make = || CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, 0, 0, width as i32, height as i32, None, None, None, None).unwrap();
        let window = *lock(&ONE).get_or_insert_with(|| make().0 as usize);
        SetWindowPos(window as *mut _, HWND_BOTTOM, 0, 0, width as i32, height as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        Some(window)
    }
}

/// The window that is in front of all others, as [`asks_us`] has it.
static IN_FRONT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Has a library of this process (none: this program) ask [`IN_FRONT`] which window is in front, and not Windows: Streamline makes nothing for one that is
/// not ("window not focused"), and nobody's desktop is to be taken for a test.
fn asks_us(library: Option<&str>) {
    use windows_sys::Win32::System::{LibraryLoader::GetModuleHandleW, Memory::*};
    extern "system" fn in_front() -> usize {
        IN_FRONT.load(std::sync::atomic::Ordering::Relaxed)
    }
    let name: Option<Vec<u16>> = library.map(|name| name.encode_utf16().chain([0]).collect());
    // SAFETY: the table of what a loaded library calls, as Windows has laid it out; an address is put in the place of another of the same signature.
    unsafe {
        let base = GetModuleHandleW(name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr())) as usize;
        let word = |at: usize| ((base + at) as *const u32).read_unaligned() as usize;
        let mut from = word(word(0x3c) + 24 + 112 + 8);
        while word(from + 12) != 0 {
            let (names, places) = (word(from), word(from + 16));
            for i in (0..).map(|i| 8 * i).take_while(|i| word(names + i) != 0) {
                let by_name = word(names + i + 4) == 0;
                if by_name && std::ffi::CStr::from_ptr((base + word(names + i) + 2) as *const _) == c"GetForegroundWindow" {
                    let (place, mut was) = ((base + places + i) as *mut usize, 0);
                    assert!(VirtualProtect(place.cast(), 8, PAGE_READWRITE, &mut was) != 0);
                    place.write(in_front as *const () as usize);
                    VirtualProtect(place.cast(), 8, was, &mut was);
                    return;
                }
            }
            from += 20;
        }
    }
    panic!("{library:?} does not ask for it");
}

/// Only copy the two sampled rows. Converting the whole DIB in debug builds
/// can take longer than a generated picture stays on screen at 60 Hz.
fn on_display(window: usize, [width, height]: [u32; 2], rows: [usize; 2]) -> [Vec<[u8; 3]>; 2] {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(window: *mut std::ffi::c_void, into: HDC, how: u32) -> i32;
    }
    // (What the card draws, too.)
    const PW_RENDERFULLCONTENT: u32 = 2;
    // SAFETY: a picture of so many pixels of four bytes, read before it goes.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut head: BITMAPINFO = std::mem::zeroed();
        head.bmiHeader =
            BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width as i32, biHeight: -(height as i32), biPlanes: 1, biBitCount: 32, ..head.bmiHeader };
        let (dc, mut bits) = (CreateCompatibleDC(std::ptr::null_mut()), std::ptr::null_mut());
        let picture = CreateDIBSection(dc, &head, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let before = SelectObject(dc, picture);
        assert!(PrintWindow(window as *mut _, dc, PW_RENDERFULLCONTENT) != 0 && !bits.is_null());
        GdiFlush();
        let pixels = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (width * height) as usize);
        let texels = rows.map(|y| pixels[y * width as usize..(y + 1) * width as usize].iter().map(|&[b, g, r, _]| [r, g, b]).collect());
        SelectObject(dc, before);
        DeleteObject(picture);
        DeleteDC(dc);
        texels
    }
}

/// NVIDIA's Streamline makes the window's buffers and shows pictures of its own between ours, with everything where it belongs: also with black beside the
/// picture, with Frame Warp, in ten bits a colour, and after AMD's and Intel's had their turn. Only with `TEQUILA_STREAMLINE=1`, alone in its process (it
/// stays), and `LARP_STREAMLINE_DIR` for the folder of its files; the others come if `LARP_FSR_PATH` and `LARP_XESS_PATH` say where theirs are.
/// `TEQUILA_STREAMLINE_EACH`: so many to a frame, with `LARP_MFG_UNLOCKER` more than the card has by itself.
#[test]
fn streamline_makes_pictures_between_those_of_a_window() {
    use super::super::fsrfg::tests::{fill, half};
    use super::super::generate::{Copies, Generator, Inputs, tests::SAID_LARGE};
    use super::super::warp::tests::{TO_THE_RIGHT, test_view};
    use super::super::{dlss, fsr, nvidia_files, reflex, unlock, xefg};
    use std::sync::atomic::Ordering::Relaxed;
    if std::env::var("TEQUILA_STREAMLINE").map_or(true, |v| v != "1") {
        return;
    }
    const SIZE: [u32; 2] = [1280, 720];
    const WIDE: [u32; 2] = [1600, 720];
    /// A white bar so wide goes as far to the right with each frame, from here on; after so many it begins anew.
    const STEP: u32 = 80;
    const FROM: u32 = 200;
    const FRAMES: usize = 10;
    /// The interface: a green patch over the way of the bar, in the upper part of the picture.
    const PATCH: std::ops::Range<u32> = 880..960;
    /// A frame of the engine's. (Slow, for each picture between two to be on the display for a while.)
    const EVERY: std::time::Duration = std::time::Duration::from_millis(40);
    /// The round without a long frame of its own.
    const CAPPED: &str = "30 FPS with a menu in between";
    larp_core::logging::init();
    unlock::before_the_device();
    let gpu = Gpu::get().unwrap();
    streamline::init(&gpu.device);
    assert!(streamline::active(), "its line in the log says why");
    [None, Some("sl.common.dll"), Some("sl.pcl.dll")].into_iter().for_each(asks_us);
    println!("{:?}; {:?}", dlss::prepare(&gpu.device, &nvidia_files::folders()), generate::offers());
    let each = std::env::var("TEQUILA_STREAMLINE_EACH").ok().and_then(|n| n.parse().ok()).unwrap_or(1u32);
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let make = |object: usize, format, flags| textures.of(object, &[3, 0, 0, 0, SIZE[0], 0, SIZE[1], 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap();
    let copy = |format| super::super::passes::texture(&gpu.device, SIZE, format).unwrap();
    let inside = |n: usize, x: u32| (FROM + STEP * n as u32..FROM + STEP * (n as u32 + 1)).contains(&x);
    let (eight, ten): ([usize; FRAMES], [usize; FRAMES]) = (std::array::from_fn(|n| 0x1000 + 0x100 * n), std::array::from_fn(|n| 0x2000 + 0x100 * n));
    let over = 0x3000usize;
    let mut held = vec![make(over, 28, 5)];
    fill(&gpu, &held[0].resource, DXGI_FORMAT_R8G8B8A8_UNORM, |x, y| if PATCH.contains(&x) && (40..80).contains(&y) { 0xff00_ff00 } else { 0 });
    let copies: Vec<Arc<Copies>> = (0..FRAMES)
        .map(|n| {
            for (object, format) in [(eight[n], 28), (ten[n], 24)] {
                let scene = make(object, format, 5);
                fill(&gpu, &scene.resource, shown_as(format).unwrap(), |x, _| if inside(n, x) { 0xffff_ffff } else { 0xc000_0000 });
                held.push(scene);
            }
            let (depth, vectors) = (copy(DXGI_FORMAT_R32_FLOAT), copy(DXGI_FORMAT_R16G16_FLOAT));
            fill(&gpu, &depth, DXGI_FORMAT_R32_FLOAT, |x, _| if inside(n, x) { 0.5f32.to_bits() } else { 0.1f32.to_bits() });
            fill(&gpu, &vectors, DXGI_FORMAT_R16G16_FLOAT, |x, _| if inside(n, x) { half(-(STEP as f32)) } else { 0 });
            Arc::new(Copies::for_tests(depth, vectors))
        })
        .collect();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), behind, |_| Vec::new()).unwrap();
    /// Frames shown one after the other, the last of them with the bar farthest to the right.
    #[derive(Clone)]
    struct Round {
        what: &'static str,
        capped: bool,
        ten: bool,
        frames: usize,
        /// Those with nothing to be made of, and those while the window is behind another.
        empty: std::ops::Range<usize>,
        away: std::ops::Range<usize>,
        /// The window is wider than the picture.
        wide: bool,
        turned: bool,
    }
    /// What came of them.
    #[derive(Debug)]
    struct Came {
        what: &'static str,
        /// [`Through::told`], while the window is Streamline's.
        told: Option<[u32; 6]>,
        /// Pictures made by us, and by Intel's library.
        ours: u64,
        intels: Option<u64>,
        /// So often the window had a picture of the engine's, and one between two of those.
        own: u32,
        between: u32,
    }
    let left = |r: &Round| if r.wide { (WIDE[0] - SIZE[0]) / 2 } else { 0 };
    let (mut all, mut complaints) = (0u64, Vec::new());
    let pace = super::super::pace::Pace::new(|| Some(30), |_| 0);
    pace.set(33_333);
    let mut shows = |r: Round| {
        let hitch = streamline::safe_resume() && generate::asked() == (each, Generator::Dlss);
        let size = if r.wide { WIDE } else { SIZE };
        let window = behind(size).unwrap();
        lock(&screen.0).inside = Some(size);
        // Where the bar is in what the window has; where the patch begins, how many pixels are of its colour, and from the first to the last of them.
        let look = || {
            let [scene, hud] = on_display(window, size, [360, 60]);
            let bar = scene.iter().position(|c| c.iter().all(|&c| c > 128)).map_or(-1, |x| x as i32);
            let green: Vec<u32> = (0..).zip(&hud).filter(|(_, [r, g, b])| *g > 200 && *r < 60 && *b < 60).map(|(x, _)| x).collect();
            (bar, green.first().zip(green.last()).map(|(first, last)| [*first, green.len() as u32, last + 1 - first]))
        };
        let seen = std::thread::scope(|threads| {
            let mut looks = None;
            for i in 0..r.frames {
                all += 1;
                reflex::tests::a_frame();
                let n = (FRAMES - 1) - (r.frames - 1 - i) % FRAMES;
                if generate::asked().0 > 0 && !r.empty.contains(&i) {
                    let inputs = Inputs { copies: copies[n].clone(), moves: true, said: SAID_LARGE, view: Some(test_view([0.0; 3], 0.0, 0.0)), consumed: Default::default() };
                    generate::recorded(1 << 42 | all, inputs);
                    generate::ran(1 << 42 | all);
                }
                IN_FRONT.store(if r.away.contains(&i) { 1 } else { window }, Relaxed);
                let planes = [plane(if r.ten { &ten[n] } else { &eight[n] }, 0), plane(&over, 0)];
                if r.capped && looks.is_some() {
                    // PrintWindow can synchronously message the window thread.
                    // Service it between real frames, including during the flip wait.
                    let waiting = threads.spawn(|| pace.wait(2, u32::MAX, 0));
                    while !waiting.is_finished() {
                        pumped();
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    assert_eq!(waiting.join().unwrap(), (true, None));
                } else if r.capped {
                    pumped();
                    assert_eq!(pace.wait(2, u32::MAX, 0), (true, None));
                }
                // SAFETY: pictures of the test's, there for the call.
                unsafe { screen.show(2, planes.as_ptr()) };
                // (From here to the end the bar goes to the right all the time, also in the picture before this one.)
                if i + FRAMES == r.frames + 2 {
                    looks = Some(threads.spawn(move || {
                        let until = Instant::now() + EVERY * FRAMES as u32;
                        std::iter::from_fn(|| (Instant::now() < until).then(look)).collect::<Vec<_>>()
                    }));
                }
                if r.capped {
                    continue;
                }
                // The fourth frame first enables generation with safe resume.
                // Exercise the cold-start hitch even when the driver is warm.
                let next = Instant::now() + if hitch && i == 3 { EVERY * 4 } else { EVERY };
                while Instant::now() < next {
                    pumped();
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            let ends = Instant::now() + EVERY * 4;
            // At 30 FPS the sampler may still be in PrintWindow after the
            // last frame. Keep servicing its messages until it can join.
            while Instant::now() < ends || looks.as_ref().is_some_and(|reader| !reader.is_finished()) {
                pumped();
            }
            looks.map(|looks| looks.join().unwrap())
        });
        let mut s = lock(&screen.0);
        let (whys, ours) = (format!("{:?}", s.whys), s.generated.made());
        let c = s.chain.as_mut().unwrap();
        let (told, intels) = (c.streamline.as_mut().map(Through::told), c.intel.as_ref().map(|i| i.proxy.made()));
        drop(s);
        // A bar turned one degree to the right is farther to the left, the more so the farther out it is.
        let turned = |x: f64| if r.turned { x - 640.0 * (1.0 + ((x - 640.0) / 640.0).powi(2)) * 1f64.to_radians() } else { x };
        let places: Vec<(f64, bool)> = (0..FRAMES as u32 - 1)
            .flat_map(|n| (0..=each).map(move |k| (f64::from(FROM + STEP * n) + f64::from(STEP * k) / f64::from(each + 1), k == 0)))
            .chain([(f64::from(FROM + STEP * (FRAMES as u32 - 1)), true)])
            .map(|(x, own)| (turned(x) + f64::from(left(&r)), own))
            .collect();
        let mut came = Came { what: r.what, told, ours, intels, own: 0, between: 0 };
        let last = look();
        for &(bar, patch) in seen.iter().flatten().chain([&last]) {
            let (off, own) = places.iter().map(|&(x, own)| ((f64::from(bar) - x).abs(), own)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            assert!(off <= 5.0, "{}: the bar is at {bar}, which is no place for it: {places:?}", r.what);
            *(if own { &mut came.own } else { &mut came.between }) += 1;
            // (In a picture between two its edges may be a little off where the bar goes by; dragged along it would be off by half a step.)
            let by = if own { 1 } else { STEP / 10 };
            let whole = patch.is_some_and(|[first, green, wide]| [(first, PATCH.start + left(&r)), (green, STEP), (wide, STEP)].iter().all(|(is, meant)| is.abs_diff(*meant) <= by));
            // (What Intel's library makes of an interface is its own affair.)
            assert!(whole || intels.is_some(), "{}: the patch with the bar at {bar}: {patch:?}", r.what);
        }
        let said = gpu.complaints();
        println!("{came:?}; at the end the bar is at {}; {} complaints; not shown: {whys}", last.0, said.len());
        assert!((f64::from(last.0) - places.last().unwrap().0).abs() <= 2.0, "{}: the engine's picture is the last", r.what);
        assert_eq!(whys, "{}", "{}", r.what);
        complaints.extend(said);
        came
    };
    // `alone`: so many frames were shown alone; `plain`: so many had no others although they were to have some.
    let right = |came: Came, alone: u32, plain: u32| {
        let Came { what, told, between, .. } = came;
        let [on, shown, by_itself, status, stalls, ridden] = told.unwrap_or_else(|| panic!("{what}: not Streamline's"));
        // Cold DLSS-G creation can itself take >100 ms, and the round's own hitch falls on
        // the same frame. Only a measured stall accounts for another three frames of warmup.
        assert!(stalls <= 1, "{what}: repeated stalls");
        assert_eq!(ridden > 0, stalls == 0 && streamline::safe_resume() && streamline::rides_stalls() && what != CAPPED, "{what}: {ridden} stalls ridden");
        assert_eq!((status, by_itself), (0, alone + 3 * stalls), "{what}");
        assert!(shown <= on * (each + 1) && shown >= (on - plain) * (each + 1) + plain, "{what}: {shown} to {on}");
        assert!(between > 3, "{what}: they were not seen");
    };
    let one = Round { what: "", capped: false, ten: false, frames: 30, empty: 0..0, away: 0..0, wide: false, turned: false };
    let count = || lock(&screen.0).chain.as_ref().map(|c| (c.count, c.targets.len()));
    let is = |dlss| Some((proxied_buffers(dlss), proxied_buffers(dlss) as usize));
    generate::ask_generator(Some(1));
    // Made while nothing is asked for: with the third buffer, and with new buffers as the first pictures are.
    generate::ask(0);
    let none = shows(Round { what: "before any", ..one.clone() });
    assert!(none.told.is_none_or(|[on, ..]| on == 0) && none.between == 0, "{none:?}");
    if streamline::takes_window(false, false) {
        assert_eq!(count(), is(false));
    }
    generate::ask(each);
    assert_eq!(generate::wanted(), Ok(each));
    // The one-time startup settle is longer than the first round. Measure the per-resume delay separately.
    while !streamline::settled(true) {
        pace.wait(2, u32::MAX, 0);
    }
    assert!(super::super::pace::capped());
    let safe = streamline::safe_resume();
    // New buffers restart the streak, and so does the pause between rounds, unless DLSS's pictures stay on behind one long frame.
    // The hitch after a round's fourth frame is a measured stall, which `right` counts by itself.
    let new = if safe { 3 } else { 1 };
    let pause = if safe && !streamline::rides_stalls() { 3 } else { 0 };
    let asked_anew = if safe { 3 } else { 0 };
    let menu = if safe { 3 } else { 2 };
    let first = if is(true) == is(false) && streamline::takes_window(false, false) { asked_anew } else { new };
    right(shows(Round { what: CAPPED, capped: true, frames: 50, empty: 20..30, ..one.clone() }), first + 10 + menu, 2);
    right(shows(Round { what: "in ten bits", ten: true, ..one.clone() }), new, 2);
    right(shows(Round { what: "with black beside it", ten: true, wide: true, ..one.clone() }), new, 2);
    // Focus recovery counts the first good frame as Anew, separately from the two remaining waits.
    right(shows(Round { what: "behind another for a while", frames: 50, away: 10..20, ..one.clone() }), new + if safe { 12 } else { 0 }, 14);
    warp::ask(true);
    TO_THE_RIGHT.store(1, Relaxed);
    right(shows(Round { what: "with Frame Warp", turned: true, ..one.clone() }), pause, 2);
    // (There it stands aside.)
    right(shows(Round { what: "with both", wide: true, ..one.clone() }), new, 2);
    TO_THE_RIGHT.store(0, Relaxed);
    warp::ask(false);
    // Off for longer than anything of them is kept, and on again.
    generate::ask(0);
    let off = shows(Round { what: "off", frames: 40, ..one.clone() });
    assert!(off.told.is_none_or(|[on, ..]| on == 0) && off.between == 0, "{off:?}");
    // (That alone makes no new ones.)
    if streamline::takes_window(false, false) {
        assert_eq!(count(), is(true));
    }
    generate::ask(each);
    right(shows(Round { what: "on again", ..one.clone() }), if streamline::takes_window(false, false) { asked_anew } else { new }, 2);
    assert_eq!(count(), is(true));
    let named = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if named("LARP_FSR_PATH") {
        fsr::install(&gpu.device);
        generate::ask_generator(Some(2));
        assert_eq!(generate::asked(), (each, Generator::Fsr));
        let amds = shows(Round { what: "by AMD's library", ..one.clone() });
        assert!(amds.ours > 20 && amds.between > 3 && amds.told.is_none_or(|[on, ..]| on == 0), "{amds:?}");
    }
    if named("LARP_XESS_PATH") {
        generate::ask_generator(Some(3));
        let intels = shows(Round { what: "by Intel's library", ..one.clone() });
        assert!(intels.told.is_none() && intels.intels.is_some_and(|made| made > 20) && xefg::why_not().is_none(), "{intels:?}");
    }
    // (Another library's inputs are not this one's: the first has none.)
    let changed = named("LARP_XESS_PATH") || named("LARP_FSR_PATH");
    generate::ask_generator(Some(1));
    let last = shows(Round { what: "after the others", ..one.clone() });
    let alone = last.told.map_or(0, |[_, _, alone, _, stalls, _]| alone.saturating_sub(3 * stalls));
    assert!((pause..=if changed { 1 + menu } else { pause }).contains(&alone), "{last:?}");
    right(last, alone, 2);
    generate::ask(0);
    shows(Round { what: "the end", frames: FRAMES, ..one });
    generate::ask_generator(None);
    drop(screen);
    // (Our thread for generated pictures may have the last of it, for half a second.)
    let until = Instant::now() + std::time::Duration::from_secs(5);
    while streamline::has_window() && Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!streamline::has_window());
    complaints.extend(gpu.complaints());
    assert!(complaints.is_empty(), "{}", complaints.join(" | "));
}

#[test]
fn a_photo_capture_excludes_overlay_panes() {
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

    #[derive(Clone, Default)]
    struct PhotoShots(Arc<Mutex<Vec<Shot>>>);
    impl Shots for PhotoShots {
        fn wants(&self, _: u64) -> bool {
            true
        }
        fn photo(&self, _: u64) -> bool {
            true
        }
        fn take(&self, _: u64, shot: Shot) {
            lock(&self.0).push(shot);
        }
    }

    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let photos = PhotoShots::default();
    let green_pane = |_| vec![Arc::new(Pane { at: [0, 0], size: [4, 4], texels: vec![0xff00_ff00; 16] })];
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(photos.clone()), hidden, green_pane).unwrap();
    let mut s = lock(&screen.0);
    s.apart = || false;
    let object = 0x555usize;
    let _held = texture(&gpu, &textures, object, [16, 8], 28, |_, _| 0xff00_0000);
    let planes = [plane(&object, 0)];
    assert!(s.show(&planes, None).unwrap());
    let shots = lock(&photos.0);
    assert_eq!(shots.len(), 1);
    assert_eq!(at(&shots[0], 0, 0), 0xff00_0000, "overlay pane must not be baked into Photo Mode PNG");
    assert_eq!(at(&shots[0], 3, 3), 0xff00_0000);
    let window = s.chain.as_ref().unwrap().window;
    drop(s);
    drop(screen);
    // SAFETY: this thread created the window and the chain has retired.
    unsafe { DestroyWindow(HWND(window as _)) }.unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn a_photo_in_hdr_keeps_what_is_brighter_than_white() {
    // 100, 400 and 1000 nits, as the scale has them; white is 100.
    let greys = [520u32, 668, 769].map(|c| (c << 20 | c << 10 | c).to_le_bytes()).concat();
    let shot = Shot { size: [3, 1], format: DXGI_FORMAT_R10G10B10A2_UNORM, pitch: 12, rows: greys, white: 100.0 };
    let of = |bend| Asked::texels(&shot, bend).unwrap().1.chunks(3).map(|t| t[0]).collect::<Vec<_>>();
    assert!(of(false).iter().all(|&c| c >= 254), "all of it white");
    let bent = of(true);
    assert!(bent[0] > 200 && bent[0] < bent[1] && bent[1] < bent[2] && bent[2] < 255, "{bent:?}");
}

/// Counts what one thread takes from the heap. Other tests run beside it, and the driver has a heap of its own.
struct Counts;

thread_local! {
    static TAKEN: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[global_allocator]
static HEAP: Counts = Counts;

fn takes() {
    let _ = TAKEN.try_with(|n| n.set(n.get().map(|n| n + 1)));
}

// SAFETY: all of it goes on to the system's as it came.
unsafe impl std::alloc::GlobalAlloc for Counts {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        takes();
        // SAFETY: the caller's.
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        takes();
        // SAFETY: the caller's.
        unsafe { std::alloc::System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        takes();
        // SAFETY: the caller's.
        unsafe { std::alloc::System.realloc(at, layout, size) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: the caller's.
        unsafe { std::alloc::System.dealloc(at, layout) }
    }
}

/// How often `f` takes memory from the heap on this thread, and what comes of it.
pub(in crate::render) fn allocations<T>(f: impl FnOnce() -> T) -> (usize, T) {
    TAKEN.set(Some(0));
    let done = f();
    (TAKEN.replace(None).unwrap(), done)
}

#[test]
fn what_a_list_needs_stays_until_the_list_is_used_again() {
    let (what, mut place, mut keeps) = (Arc::new(()), None, warp::Keeps::new());
    hold(&mut place, &mut keeps, what.clone());
    assert_eq!((place.is_some(), keeps.len()), if screen_opt2() { (true, 0) } else { (false, 1) });
    // A second one does not push out the first.
    hold(&mut place, &mut keeps, what.clone());
    assert_eq!((Arc::strong_count(&what), keeps.len()), (3, if screen_opt2() { 1 } else { 2 }));
    (place, keeps) = Default::default();
    assert!(place.is_none() && keeps.is_empty() && Arc::strong_count(&what) == 1);
}

/// Streamline's window asks for its panels with each present.
#[test]
fn panels_that_stay_as_they_are_take_no_memory_of_the_present() {
    let Some(gpu) = Gpu::get() else { return };
    let (mut slots, mut sheets, mut panels) = (PanelSlots::default(), Sheets::default(), through::Panels::default());
    slots.prewarm(&gpu.device, &mut sheets).unwrap();
    let growth = sheets.growth.clone().unwrap();
    let before = PRESENT_CREATIONS.get();
    for _ in 0..4 {
        let (heap, shown) = allocations(|| panels.ready(&mut sheets.all, &growth, 0, Vec::new).unwrap());
        assert_eq!((heap, shown.len()), (0, 0), "nothing is visible");
    }
    assert!(sheets.all[0].has.is_none(), "nothing was written either");
    let hud = Arc::new(panel([0; 2], [64, 32], 0));
    for n in 0..4 {
        let (heap, shown) = allocations(|| panels.ready(&mut sheets.all, &growth, 0, || vec![hud.clone()]).unwrap());
        assert!(shown.len() == 1 && Arc::ptr_eq(&shown[0], &hud) && sheets.all[0].holds(&hud));
        // (One is the painter's own answer.)
        if n > 0 {
            assert_eq!(heap, if screen_opt2() { 1 } else { 2 });
        }
    }
    // Hidden again: at once, and what was lent before is not shown any more.
    assert!(panels.ready(&mut sheets.all, &growth, 0, Vec::new).unwrap().is_empty());
    assert!(panels.shown.is_empty() && panels.ready(&mut sheets.all, &growth, 0, Vec::new).unwrap().is_empty());
    assert_eq!((PRESENT_CREATIONS.get(), sheets.len()), (before, 1));
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// With no panel visible a present has nothing to do for them, whatever was open before.
#[test]
fn a_present_without_panels_uploads_nothing_and_makes_nothing() {
    static HUD: OnceLock<Arc<Pane>> = OnceLock::new();
    fn hud(_: [u32; 2]) -> Vec<Arc<Pane>> {
        vec![HUD.get_or_init(|| Arc::new(panel([2, 2], [16, 8], 0))).clone()]
    }
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    for apart in [(|| false) as fn() -> bool, || true] {
        let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), hidden, |_| Vec::new()).unwrap();
        lock(&screen.0).apart = apart;
        let (scene, over) = (0x100usize, 0x200usize);
        let _held = [scene, over].map(|object| texture(&gpu, &textures, object, [64, 32], 28, |x, y| 0x8000_0000 | x | y << 8));
        let planes = [plane(&scene, 0), plane(&over, 0)];
        let mut taken = Vec::new();
        for visible in [false, true, false] {
            let mut s = lock(&screen.0);
            s.over = if visible { hud } else { |_| Vec::new() };
            // (Every list is made, and has room.)
            for _ in 0..3 * IN_THE_AIR {
                assert!(s.show(&planes, None).unwrap());
            }
            let creations = PRESENT_CREATIONS.get();
            // (The least of them: some list elsewhere may have to grow now and then.)
            let mut heap = usize::MAX;
            for _ in 0..2 * IN_THE_AIR {
                let (n, shown) = allocations(|| s.show(&planes, None));
                assert!(shown.unwrap());
                heap = heap.min(n);
                assert_eq!(s.pass.slots.next, usize::from(visible && s.pass.pane_signature.is_some()));
            }
            taken.push(heap);
            if super::super::dlss_inputs::says("LARP_PC_PANEL_PREWARM") {
                assert_eq!(PRESENT_CREATIONS.get(), creations, "a pipeline or an upload on the presenting thread");
            }
            assert!(s.whys.is_empty(), "{:?}", s.whys);
        }
        assert_eq!(taken[2], taken[0], "a panel that was open leaves nothing to do");
        // (Visible: the painter's list alone.)
        assert_eq!(taken[1] - taken[0], 1);
        // Where nobody offers generated pictures, whoever asks for them hears why, in words. Nothing else is taken.
        let (words, _) = allocations(generate::asked);
        assert!(if words == 0 { taken[0] == 0 } else { taken[0].is_multiple_of(words) }, "{taken:?}, {words}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
