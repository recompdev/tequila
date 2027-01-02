//! What the library gets for what the engine says: a library of our own keeps it.
use std::sync::Mutex;

use super::super::passes::texture;
use super::super::testgpu::Gpu;
use super::*;

/// The kinds of a chain, the version in it, and the device; a picture.
static MADE: Mutex<(Vec<u64>, u32, usize)> = Mutex::new((Vec::new(), 0, 0));
static PICTURE: Mutex<Vec<(usize, u32, u32)>> = Mutex::new(Vec::new());
static GONE: AtomicU64 = AtomicU64::new(0);
/// The version asked for by each creation since (0: none), and which are not made.
static ASKED: Mutex<(Vec<u64>, &[u64])> = Mutex::new((Vec::new(), &[]));
/// Whether the library names its versions.
static NAMES: AtomicBool = AtomicBool::new(false);
const NAMED: [(u64, &CStr); 3] = [(0x412, c"4.1.2"), (0x315, c"3.1.5"), (0x314, c"3.1.4")];

unsafe extern "C" fn create(to: *mut *mut c_void, desc: *mut Header, _: *const c_void) -> u32 {
    let (mut kinds, mut version, mut device, mut this, mut next) = (Vec::new(), 0, 0, 0, desc);
    while !next.is_null() {
        // SAFETY: the chain under test.
        unsafe {
            kinds.push((*next).kind);
            match (*next).kind {
                VERSION => version = (*next.cast::<Version>()).version,
                THIS_VERSION => this = (*next.cast::<This>()).version,
                BACKEND => device = (*next.cast::<Backend>()).device as usize,
                _ => assert!((*next.cast::<Create>()).message.is_some()),
            }
            next = (*next).next;
        }
    }
    *MADE.lock().unwrap() = (kinds, version, device);
    let mut asked = ASKED.lock().unwrap();
    asked.0.push(this);
    if asked.1.contains(&this) {
        return 3;
    }
    // SAFETY: the place for the answer.
    unsafe { to.write(0x77 as *mut c_void) };
    0
}

unsafe extern "C" fn destroy(context: *mut *mut c_void, _: *const c_void) -> u32 {
    // SAFETY: what was given out above.
    GONE.fetch_add(unsafe { *context } as u64, Relaxed);
    0
}

unsafe extern "C" fn configure(_: *mut *mut c_void, _: *const Header) -> u32 {
    unreachable!("only frame generation is configured")
}

unsafe extern "C" fn query(_: *mut *mut c_void, desc: *mut Header) -> u32 {
    // SAFETY: a question under test.
    unsafe {
        assert!((*desc).next.is_null());
        if (*desc).kind == VERSIONS && NAMES.load(Relaxed) {
            let ask = &*desc.cast::<Versions>();
            assert_eq!(ask.of, CREATE);
            ask.count.write(NAMED.len() as u64);
            for (n, (id, name)) in NAMED.iter().enumerate().filter(|_| !ask.ids.is_null()) {
                ask.ids.add(n).write(*id);
                ask.names.add(n).write(name.as_ptr());
            }
            return 0;
        }
        if (*desc).kind != 0x1_0004 {
            return 2;
        }
        desc.cast::<u64>().add(3).cast::<*mut i32>().read().write(18);
    }
    0
}

unsafe extern "C" fn dispatch(_: *mut *mut c_void, desc: *const Header) -> u32 {
    // SAFETY: the picture under test.
    let picture = unsafe { &*desc.cast::<Picture>() };
    assert!(picture.header.next.is_null() && !picture.list.is_null());
    assert_eq!((picture.render, picture.output, picture.sharpen, picture.sharpness), ([64, 32], [128, 64], 1, 0.5));
    *PICTURE.lock().unwrap() = picture.textures.iter().map(|t| (t.resource as usize, t.format, t.state)).collect();
    0
}

#[test]
fn an_exposure_that_is_none_does_not_reach_the_library() {
    let plain = Exposure::of(None, None);
    assert!(plain.found);
    assert_eq!([0.5, 0.0, -1.0, f32::NAN, f32::INFINITY].map(|engines| plain.before(engines)), [0.5, 1.0, 1.0, 1.0, 1.0]);
    let asked = Exposure::of(Some(" Off"), Some("2.5"));
    assert_eq!((asked.found, asked.before(0.5)), (false, 2.5));
    assert_eq!(Exposure::of(Some("1"), Some("-3")).before(0.5), 0.5);
}

#[test]
fn the_engine_s_calls_go_on_with_our_device_list_and_textures() {
    let Some(gpu) = Gpu::get() else { return };
    assert!(FSR.set(Library { create, destroy, configure, query, dispatch }).is_ok());
    // (The console's device is of a kind nobody here knows, and there is a version behind it.)
    let mut version = Version { header: alone(VERSION), version: 0x40_1000 };
    let mut console = Backend { header: Header { kind: 0x99, next: &mut version.header }, device: std::ptr::null_mut() };
    let desc = Create { header: Header { kind: CREATE, next: &mut console.header }, flags: 1, most: [64, 32], output: [128, 64], message: None };
    // SAFETY: a description as the engine's.
    let mut context = unsafe { Context::new(&gpu.device, (&raw const desc).cast(), false) }.unwrap();
    assert_eq!(*MADE.lock().unwrap(), (vec![CREATE, BACKEND, VERSION], 0x40_1000, gpu.device.as_raw() as usize));

    let mut count = 0i32;
    let ask = [0x1_0004u64, 0x1234, 64 | 128 << 32, &raw mut count as u64];
    // SAFETY: a question with a place for the answer; the chain in it is nobody's.
    assert_eq!((unsafe { context.query(ask.as_ptr().cast()) }, count), (Some(0), 18));

    let [color, out] = [[64, 32], [128, 64]].map(|size| texture(&gpu.device, size, DXGI_FORMAT_R16G16B16A16_FLOAT).unwrap());
    // SAFETY: a structure of plain numbers.
    let mut picture: Picture = unsafe { std::mem::zeroed() };
    (picture.header.kind, picture.render, picture.output) = (0x1_0001, [64, 32], [128, 64]);
    picture.textures[3].resource = 0x5555 as *mut c_void;
    gpu.run(|list| {
        // SAFETY: a description as the engine's, an open list.
        unsafe { context.record(list, (&raw const picture).cast(), [Some(&color), None, None, None, None, None, Some(&out)], 0.5) }.unwrap();
    });
    let mut want = vec![(0, 0, 0); 7];
    (want[0], want[OUT]) = ((color.as_raw() as usize, 4, AT_HOME), (out.as_raw() as usize, 4, AT_HOME));
    assert_eq!(*PICTURE.lock().unwrap(), want);
    drop(context);
    assert_eq!(GONE.load(Relaxed), 0x77);

    // The version: the library's choice or 3.1, and the next one where it is not made.
    NAMES.store(true, Relaxed);
    let made_with = |three, refused| {
        *ASKED.lock().unwrap() = (Vec::new(), refused);
        // SAFETY: a description as the engine's.
        let made = unsafe { Context::new(&gpu.device, (&raw const desc).cast(), three) }.is_ok();
        (made, ASKED.lock().unwrap().0.clone())
    };
    assert_eq!(made_with(false, &[]), (true, vec![0]));
    assert_eq!(MADE.lock().unwrap().0, [CREATE, BACKEND, VERSION]);
    assert_eq!(made_with(true, &[]), (true, vec![0x315]));
    assert_eq!(MADE.lock().unwrap().0, [CREATE, BACKEND, VERSION, THIS_VERSION]);
    assert_eq!(made_with(false, &[0]), (true, vec![0, 0x315]));
    assert_eq!(made_with(true, &[0x315]), (true, vec![0x315, 0]));
    assert_eq!(made_with(true, &[0, 0x315, 0x314]), (false, vec![0x315, 0, 0x314]));
}

#[test]
fn the_player_s_version_is_tried_first_and_every_fsr_3_after() {
    let offered: Vec<_> = NAMED.iter().map(|(id, name)| (*id, name.to_str().unwrap().to_owned())).collect();
    assert_eq!(tried(&offered, false), [None, Some(0x315), Some(0x314)]);
    assert_eq!(tried(&offered, true), [Some(0x315), None, Some(0x314)]);
    // (A library of the player's own with FSR 4 alone, and one that names nothing.)
    assert_eq!([tried(&offered[..1], true), tried(&[], true)], [[None], [None]]);
}

#[test]
fn the_player_s_upscaler_takes_the_place_of_amd_s_in_a_copy() {
    let root = std::env::temp_dir().join(format!("tequila-fsr-own-{}", std::process::id()));
    let (home, amd) = (root.join("home"), root.join("fsr"));
    std::fs::create_dir_all(&amd).unwrap();
    std::fs::write(amd.join(LIBRARY), "loader").unwrap();
    std::fs::write(amd.join(UPSCALER), "amd's").unwrap();
    assert!(with_own(&home, &amd).unwrap_err().contains("is not there"));
    std::fs::create_dir_all(home.join("fsr4-int8")).unwrap();
    // (Of the same length: it is the bytes that count.)
    for theirs in ["own 1", "own 2"] {
        std::fs::write(home.join("fsr4-int8").join(UPSCALER), theirs).unwrap();
        let made = with_own(&home, &amd).unwrap();
        assert_eq!([LIBRARY, UPSCALER].map(|n| std::fs::read_to_string(made.join(n)).unwrap()), ["loader", theirs]);
    }
    assert_eq!(std::fs::read_to_string(amd.join(UPSCALER)).unwrap(), "amd's");
    std::fs::remove_dir_all(&root).unwrap();
}

/// Alone in its process, with `LARP_FSR_PATH` for the folder with AMD's files: the library is the process's. `LARP_FSR_VERSION=3.1` counts here, too.
#[test]
#[ignore = "needs a card and AMD's files"]
fn the_library_draws_a_picture_larger() {
    let gpu = Gpu::get().expect("a card");
    let three = std::env::var("LARP_FSR_VERSION").is_ok_and(|v| v == "3.1");
    install(&gpu.device);
    let create = Create { header: alone(CREATE), flags: 1 << 3, most: [640, 360], output: [1280, 720], message: None };
    // SAFETY: a description as the engine's.
    let mut context = unsafe { Context::new(&gpu.device, (&raw const create).cast(), three) }.expect("a context");
    println!("asked for 3.1: {three}; offered {:?}; made {:?}", versions(FSR.get().unwrap(), &gpu.device, CREATE), version());
    assert!(!three || version().is_some_and(|made| made.starts_with("3.1")));
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let (color, depth, vectors) = (of([640, 360], DXGI_FORMAT_R16G16B16A16_FLOAT), of([640, 360], DXGI_FORMAT_R32_FLOAT), of([640, 360], DXGI_FORMAT_R16G16_FLOAT));
    let out = of([1280, 720], DXGI_FORMAT_R16G16B16A16_FLOAT);
    // SAFETY: a structure of plain numbers.
    let mut picture: Picture = unsafe { std::mem::zeroed() };
    (picture.header.kind, picture.render, picture.output, picture.vectors) = (0x1_0001, [640, 360], [1280, 720], [1.0; 2]);
    (picture.milliseconds, picture.pre_exposure, picture.planes, picture.fov, picture.meters) = (16.6, 1.0, [900.0, 0.2], 1.0, 1.0);
    for n in 0..4 {
        picture.reset = u8::from(n == 0);
        let mut done = Err(String::new());
        // SAFETY: a description as the engine's, an open list; all live until it has run.
        gpu.run(|list| done = unsafe { context.record(list, (&raw const picture).cast(), [Some(&color), Some(&depth), Some(&vectors), None, None, None, Some(&out)], 0.5) });
        done.expect("a picture");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}
