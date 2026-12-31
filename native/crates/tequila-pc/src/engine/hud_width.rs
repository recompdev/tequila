//! How far in the player may take the interface on a picture wider than 16:9.
//!
//! The engine lays its interface out inside the safe zone, and its slider for that (Settings > Display > Safe Zone) ends at 0.93: at 5120x1440 that
//! is 179 pixels from each side. Here the slider goes on, sideways only, until what is left is as wide as a picture of 16:9: 2560 of 5120 or of 3440
//! pixels. The picture of the world stays as it is. The places are those of VI-Ultrawide v0.1.11 (<https://github.com/outcome/VI-Ultrawide/pull/16>, by Defenex, MIT).
//!
//! The list of things to pick from (a trunk, a fridge, a shop) and the prompts in the world stand in one frame of the safe zone, each in a layer of
//! its own. The list is placed and cut off as if that frame were the whole picture, so a narrow zone hides it. Here the frame is the whole picture,
//! and only the layer of the prompts is laid out in the zone. The frame was found by Nucume (<https://github.com/outcome/VI-Ultrawide/issues/24>);
//! its layers and this way are R0hl1k's (<https://github.com/outcome/VI-Ultrawide/pull/30>).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

/// Where the slider ends in the engine, and the least its frames take (`UISafeZoneBox::SetSafeZone`, +0x22C2B50).
pub(crate) const SLIDER_LEAST: f32 = 0.93;
const FRAME_LEAST: f32 = 0.70;

/// The slider's least value, as the engine describes its setting.
const LEAST: (usize, [u8; 4]) = (0x6C5_91E4, SLIDER_LEAST.to_le_bytes());
/// The slider takes its ends: `vmovups [rsi+0x50], xmm0` (the least of both ways, then the most). Nobody reads rax or xmm0 after it.
const ENDS: (usize, [u8; 5]) = (0x239_8522, [0xc5, 0xf8, 0x11, 0x46, 0x50]);
/// A frame refuses less than this from side to side: `vucomiss xmm1, [0.70]`.
const REFUSES: (usize, [u8; 8]) = (0x22C_2B57, [0xc5, 0xf8, 0x2e, 0x0d, 0xa1, 0x76, 0xe9, 0x03]);
/// A frame lays out what is in it: half of xmm1 and xmm0 (the zone's margins) is its corner, the picture without them its size.
const LAYS_OUT: (usize, [u8; 16]) =
    (0x5C_6281, [0xc5, 0x22, 0x59, 0xe1, 0xc5, 0x22, 0x59, 0xe8, 0xc5, 0x3a, 0x5c, 0xf1, 0xc5, 0x32, 0x5c, 0xf8]);

/// The engine gives a frame the player's zone, when the frame is made (`vmovsd xmm1, [rax+0x2CC]`) and when the zone is another
/// (`vmovss xmm1, [r8+0x2CC]`). Nobody reads rax after either.
const MADE: (usize, [u8; 8]) = (0x22C_2B05, [0xc5, 0xfb, 0x10, 0x88, 0xcc, 0x02, 0x00, 0x00]);
const CHANGED: (usize, [u8; 9]) = (0x19C_60E8, [0xc4, 0xc1, 0x7a, 0x10, 0x88, 0xcc, 0x02, 0x00, 0x00]);

/// What the engine lays out has a name (joaat, with the case of its letters), what it stands in, and a frame its zone, across and down.
const NAME: usize = 0x134;
const PARENT: usize = 0x70;
const ITS_ZONE: usize = 0x1F0;
/// The frame of the lists and the prompts (`SFZ_InWorldInputHints`), the one thing in it, and the layer of the prompts in that.
const FRAME: u32 = 0x110B_B575;
const LAYERS: u32 = 0x3C71_9729;
const PROMPTS: u32 = 0x70C1_A3A0;

/// Where a container tells what is in it how much room there is, `call MEASURE(what, size)`, in two places.
const MEASURES: [(usize, [u8; 5]); 2] = [(0x2A2_D734, [0xe8, 0xb7, 0xfb, 0xd8, 0xfd]), (0x2A2_D7E4, [0xe8, 0x07, 0xfb, 0xd8, 0xfd])];
const MEASURE: usize = 0x7B_D2F0;
/// And where it puts it: all of a function of (where, what) that goes on to ARRANGE(what, *where).
const ARRANGES: (usize, [u8; 14]) = (0x2A2_E4D0, [0x48, 0x89, 0xd0, 0x48, 0x8b, 0x11, 0x48, 0x89, 0xc1, 0xe9, 0x62, 0x82, 0x11, 0xfe]);
const ARRANGE: usize = 0xB4_6740;

/// Where [`MEASURE`] and [`ARRANGE`] are; written before the engine runs.
static ENGINE_MEASURE: AtomicUsize = AtomicUsize::new(0);
static ENGINE_ARRANGE: AtomicUsize = AtomicUsize::new(0);
/// The bits of the player's zone across, which the engine's threads write, and of the part of the picture's width that it is a part of.
static ZONE: AtomicU32 = AtomicU32::new(1f32.to_bits());
static OF: AtomicU32 = AtomicU32::new(1f32.to_bits());

/// The part of the picture's width that an interface of 16:9 takes. None: the engine's own slider goes as far already.
fn part(width: u32, height: u32) -> Option<f32> {
    let part = 16.0 / 9.0 * f64::from(height) / f64::from(width);
    (part < f64::from(SLIDER_LEAST)).then_some(part as f32)
}

/// Gives the slider the ends (`least`, 0.93) and (1, 1).
fn ends_stub(least: f32) -> Vec<u8> {
    let two = |x: f32, y: f32| u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32;
    let mut code = vec![0x48, 0xb8]; // mov rax, (least, 0.93)
    code.extend(two(least, SLIDER_LEAST).to_le_bytes());
    code.extend([0x48, 0x89, 0x46, 0x50]); // mov [rsi+0x50], rax
    code.extend([0x48, 0xb8]); // mov rax, (1, 1)
    code.extend(two(1.0, 1.0).to_le_bytes());
    code.extend([0x48, 0x89, 0x46, 0x58, 0xc3]); // mov [rsi+0x58], rax; ret
    code
}

/// The engine's own code, with no margins for [`FRAME`]. (xmm0 and xmm1 are written anew before anybody reads them.)
fn frame_stub() -> Vec<u8> {
    let mut code = vec![0x81, 0xbf]; // cmp dword [rdi+NAME], FRAME
    code.extend((NAME as u32).to_le_bytes());
    code.extend(FRAME.to_le_bytes());
    code.extend([0x75, 0x08, 0xc5, 0xf8, 0x57, 0xc0, 0xc5, 0xf0, 0x57, 0xc9]); // jne +8; vxorps xmm0, xmm0, xmm0; vxorps xmm1, xmm1, xmm1
    code.extend(LAYS_OUT.1);
    code.push(0xc3);
    code
}

/// Goes on at `to`, from anywhere: `jmp [rip+0]` and the address.
fn go(to: usize) -> [u8; 14] {
    let mut code = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&(to as u64).to_le_bytes());
    code
}

/// The zone that `what` is to be laid out in, across and down, if it is the layer of the prompts.
///
/// # Safety
/// `what` is something the engine lays out.
unsafe fn zone_of(what: *const u8) -> Option<[f32; 2]> {
    // SAFETY: by contract, and so is what it stands in.
    unsafe {
        let named = |of: *const u8, name: u32| !of.is_null() && of.add(NAME).cast::<u32>().read() == name;
        let parent = |of: *const u8| of.add(PARENT).cast::<*const u8>().read();
        if !named(what, PROMPTS) || !named(parent(what), LAYERS) {
            return None;
        }
        let frame = parent(parent(what));
        named(frame, FRAME).then(|| frame.add(ITS_ZONE).cast::<[f32; 2]>().read().map(|part| part.clamp(0.0, 1.0)))
    }
}

/// In the place of the engine's calls of [`MEASURE`]: the prompts have the room that the zone leaves them.
///
/// # Safety
/// The engine calls it, as it would call that.
unsafe extern "win64" fn measure(what: *mut u8, size: *const [f32; 2]) {
    // SAFETY: by contract; the engine's function is where `put` looked. (The size is the container's, for all that is in it: it stays.)
    unsafe {
        let engine: unsafe extern "win64" fn(*mut u8, *const [f32; 2]) = std::mem::transmute(ENGINE_MEASURE.load(Relaxed));
        match zone_of(what) {
            Some([across, down]) => engine(what, &[(*size)[0] * across, (*size)[1] * down]),
            None => engine(what, size),
        }
    }
}

/// In the place of the engine's function at [`ARRANGES`]: the prompts are put into the zone (x, y, width, height).
///
/// # Safety
/// As [`measure`].
unsafe extern "win64" fn arrange(place: *const *const [f32; 4], what: *mut u8) {
    // SAFETY: as in `measure`.
    unsafe {
        let engine: unsafe extern "win64" fn(*mut u8, *const [f32; 4]) = std::mem::transmute(ENGINE_ARRANGE.load(Relaxed));
        match zone_of(what) {
            Some([across, down]) => {
                let [x, y, width, height] = **place;
                engine(what, &[x + width * (1.0 - across) / 2.0, y + height * (1.0 - down) / 2.0, width * across, height * down]);
            }
            None => engine(what, *place),
        }
    }
}

/// The engine's own `load` of the zone into xmm1, which `to` gets as well.
fn zone_stub(load: &[u8], to: usize) -> Vec<u8> {
    let mut code = load.to_vec();
    code.extend([0x48, 0xb8]); // mov rax, to
    code.extend((to as u64).to_le_bytes());
    code.extend([0xc5, 0xfa, 0x11, 0x08, 0xc3]); // vmovss [rax], xmm1; ret
    code
}

/// The part of the picture's width that the player's safe zone takes, as far as this module or [`super::wide_interface`] has it narrower than the
/// engine does (else 1).
pub(crate) fn zone() -> f32 {
    f32::from_bits(ZONE.load(Relaxed)) * f32::from_bits(OF.load(Relaxed))
}

/// The interface stands in the 16:9 middle of a picture of this size, and the player's zone is a part of that ([`super::wide_interface`]): the slider
/// has nothing more to give, and only where it is is listened to, for [`zone`].
///
/// # Safety
/// As [`install`].
pub unsafe fn in_the_middle(base: usize, width: u32, height: u32) {
    // SAFETY: by contract; the stubs do what stood there, whose bytes are compared.
    let listens = unsafe { listen(base) };
    match listens {
        Ok(()) => OF.store((16.0 / 9.0 * height as f32 / width as f32).min(1.0).to_bits(), Relaxed),
        Err(why) => tracing::warn!("{why}; the radar's size (hud_scale) is not for where it is now"),
    }
}

/// Has [`ZONE`] told at [`MADE`] and [`CHANGED`].
///
/// # Safety
/// As [`install`].
unsafe fn listen(base: usize) -> Result<(), String> {
    for (at, load) in [(MADE.0, &MADE.1[..]), (CHANGED.0, &CHANGED.1[..])] {
        // SAFETY: by contract.
        unsafe { larp_loader::call_stub(base + at, load, &zone_stub(load, ZONE.as_ptr() as usize)) }.map_err(|e| format!("the engine: its safe zone: {e}"))?;
    }
    Ok(())
}

/// Lets the interface be as narrow as 16:9 on a picture of this size, which it covers. The game goes on without that if its code is another.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub unsafe fn install(base: usize, width: u32, height: u32) {
    let Some(least) = part(width, height) else { return };
    // SAFETY: by contract.
    match unsafe { put(base, least) } {
        Ok(()) => tracing::info!("the engine: the interface may be {:.0} of {width} wide (Settings > Display > Safe Zone)", f64::from(least) * f64::from(width)),
        Err(why) => tracing::warn!("{why}; the interface stays as wide as the game allows"),
    }
}

/// Whether the player's zone is listened to in a program that is mapped at `base`.
///
/// # Safety
/// It is one of this build.
#[cfg(test)]
pub(super) unsafe fn is_in(base: usize) -> bool {
    // SAFETY: by contract.
    [MADE.0, CHANGED.0].iter().all(|at| unsafe { *((base + at) as *const u8) } == 0xe8)
}

/// # Safety
/// As [`install`].
unsafe fn put(base: usize, least: f32) -> Result<(), String> {
    let places: [(usize, &[u8]); 9] = [
        (LEAST.0, &LEAST.1),
        (ENDS.0, &ENDS.1),
        (REFUSES.0, &REFUSES.1),
        (LAYS_OUT.0, &LAYS_OUT.1),
        (MADE.0, &MADE.1),
        (CHANGED.0, &CHANGED.1),
        (MEASURES[0].0, &MEASURES[0].1),
        (MEASURES[1].0, &MEASURES[1].1),
        (ARRANGES.0, &ARRANGES.1),
    ];
    // SAFETY: by contract, all of them are in the program.
    if let Some((at, _)) = places.into_iter().find(|(at, is)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, is.len()) } != *is) {
        return Err(format!("the engine: its safe zone is another at +{at:#x}"));
    }
    let said = |e: larp_loader::DetourError| format!("the engine: its safe zone: {e}");
    // SAFETY: by contract; the bytes were compared. The stubs do what stood there, and leave alone what is needed after it.
    unsafe {
        // (The lists come first: without them a narrow zone would cut them off.)
        ENGINE_MEASURE.store(base + MEASURE, Release);
        ENGINE_ARRANGE.store(base + ARRANGE, Release);
        for (at, call) in &MEASURES {
            larp_loader::call_stub(base + at, call, &go(measure as *const () as usize)).map_err(said)?;
        }
        larp_loader::patch(base + ARRANGES.0, &ARRANGES.1, &go(arrange as *const () as usize)).map_err(said)?;
        larp_loader::call_stub(base + LAYS_OUT.0, &LAYS_OUT.1, &frame_stub()).map_err(said)?;
        listen(base)?;
        if least < FRAME_LEAST {
            let refuses = base + REFUSES.0;
            let ours = larp_loader::near_data(refuses, 4).map_err(said)?;
            (ours as *mut f32).write(least);
            let mut code = REFUSES.1;
            let far = i32::try_from(ours as i64 - (refuses + code.len()) as i64).map_err(|e| format!("the engine: its safe zone: {e}"))?;
            code[4..].copy_from_slice(&far.to_le_bytes());
            larp_loader::patch(refuses, &REFUSES.1, &code).map_err(said)?;
        }
        larp_loader::call_stub(base + ENDS.0, &ENDS.1, &ends_stub(least)).map_err(said)?;
        larp_loader::patch(base + LEAST.0, &LEAST.1, &least.to_le_bytes()).map_err(said)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_is_that_of_the_shape_and_only_on_a_wider_picture() {
        assert_eq!(part(5120, 1440), Some(0.5));
        assert_eq!(part(3440, 1440), Some(2560.0 / 3440.0));
        assert_eq!(part(3840, 1080), Some(0.5));
        assert_eq!(part(3840, 1200), Some(5.0 / 9.0), "32:10");
        assert_eq!(part(2560, 1440), None);
        assert_eq!(part(2560, 1600), None, "16:10");
    }

    #[test]
    fn a_name_is_the_hash_the_engine_has() {
        let joaat = |text: &str| {
            let mut hash = 0u32;
            for b in text.bytes() {
                hash = hash.wrapping_add(b.into());
                hash = hash.wrapping_add(hash << 10);
                hash ^= hash >> 6;
            }
            hash = hash.wrapping_add(hash << 3);
            hash ^= hash >> 11;
            hash.wrapping_add(hash << 15)
        };
        assert_eq!(joaat("SFZ_InWorldInputHints"), FRAME);
    }

    /// Memory of the test's own that can be run.
    fn code(bytes: &[u8]) -> usize {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        // SAFETY: new memory, as long as what goes into it.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), bytes.len(), MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!at.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            at as usize
        }
    }

    #[test]
    fn the_slider_gets_its_ends_and_nothing_beside_them() {
        let at = code(&ends_stub(0.5));
        let mut slider = [9f32; 0x60 / 4 + 1];
        // SAFETY: the stub writes sixteen bytes behind rsi.
        unsafe {
            std::arch::asm!("push rsi", "mov rsi, {to}", "call {at}", "pop rsi", to = in(reg) slider.as_mut_ptr(), at = in(reg) at, out("rax") _);
        }
        assert_eq!(slider[0x50 / 4..], [0.5, 0.93, 1.0, 1.0, 9.0]);
        assert_eq!(slider[0x4C / 4], 9.0);
    }

    #[test]
    fn the_zone_is_told_and_the_engine_has_it_too() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        let mut settings = [9f32; 0x2D4 / 4];
        settings[0x2CC / 4] = 0.5;
        settings[0x2D0 / 4] = 0.95;
        for load in [&MADE.1[..], &CHANGED.1[..]] {
            let told = AtomicU32::new(0);
            let at = code(&zone_stub(load, told.as_ptr() as usize));
            let loaded: f32;
            // SAFETY: the stub reads the settings behind rax or r8, writes `told` and leaves the other registers alone.
            unsafe {
                std::arch::asm!("call {at}", at = in(reg) at, inout("rax") settings.as_ptr() => _, in("r8") settings.as_ptr(), out("xmm1") loaded);
            }
            assert_eq!((loaded, f32::from_bits(told.load(Relaxed))), (0.5, 0.5));
        }
    }

    #[test]
    fn only_the_frame_of_the_lists_is_the_whole_picture() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        let at = code(&frame_stub());
        let mut frame = [0u32; NAME / 4 + 1];
        // A picture of 5120x1440 with half of its width and nine tenths of its height left: the corner and the size.
        let mut lay = |name: u32| {
            frame[NAME / 4] = name;
            let (x, y, w, h): (f32, f32, f32, f32);
            // SAFETY: the stub reads the name behind rdi and writes registers alone.
            unsafe {
                std::arch::asm!("push rdi", "mov rdi, {of}", "call {at}", "pop rdi", of = in(reg) frame.as_ptr(), at = in(reg) at,
                    inout("xmm0") 144f32 => _, inout("xmm1") 2560f32 => _, in("xmm8") 5120f32, in("xmm9") 1440f32, in("xmm11") 0.5f32,
                    out("xmm12") x, out("xmm13") y, out("xmm14") w, out("xmm15") h);
            }
            [x, y, w, h]
        };
        let zone = [1280.0, 72.0, 2560.0, 1296.0];
        assert_eq!(lay(0), zone, "a frame without a name");
        assert_eq!(lay(FRAME), [0.0, 0.0, 5120.0, 1440.0]);
        assert_eq!(lay(7), zone);
    }

    /// Something the engine lays out: as much of it as is read here.
    #[repr(C, align(8))]
    struct Laid([u8; ITS_ZONE + 8]);

    impl Laid {
        fn new(name: u32, parent: Option<&Laid>, zone: [f32; 2]) -> Laid {
            let mut all = [0; ITS_ZONE + 8];
            all[NAME..NAME + 4].copy_from_slice(&name.to_le_bytes());
            all[PARENT..PARENT + 8].copy_from_slice(&(parent.map_or(0, |p| p as *const Laid as u64)).to_le_bytes());
            all[ITS_ZONE..ITS_ZONE + 4].copy_from_slice(&zone[0].to_le_bytes());
            all[ITS_ZONE + 4..].copy_from_slice(&zone[1].to_le_bytes());
            Laid(all)
        }
    }

    /// In the place of the engine's functions: what they are given is put at the beginning of what is laid out.
    unsafe extern "win64" fn takes_size(what: *mut u8, size: *const [f32; 2]) {
        // SAFETY: the test's own memory.
        unsafe { what.cast::<[f32; 2]>().write(*size) }
    }

    unsafe extern "win64" fn takes_place(what: *mut u8, place: *const [f32; 4]) {
        // SAFETY: the test's own memory.
        unsafe { what.cast::<[f32; 4]>().write(*place) }
    }

    #[test]
    fn the_prompts_are_in_the_zone_and_the_list_has_the_whole_picture() {
        ENGINE_MEASURE.store(takes_size as *const () as usize, Release);
        ENGINE_ARRANGE.store(takes_place as *const () as usize, Release);
        // Through the code that is put into the engine: a call goes on to ours and comes back.
        let (to_measure, to_arrange) = (code(&go(measure as *const () as usize)), code(&go(arrange as *const () as usize)));
        let laid = |mut what: Laid| {
            let (size, place) = ([5120f32, 1440.0], [0f32, 0.0, 5120.0, 1440.0]);
            let it = what.0.as_mut_ptr();
            // SAFETY: as the engine calls them, with memory of the test's own.
            let got = unsafe {
                let measure: unsafe extern "win64" fn(*mut u8, *const [f32; 2]) = std::mem::transmute(to_measure);
                let arrange: unsafe extern "win64" fn(*const *const [f32; 4], *mut u8) = std::mem::transmute(to_arrange);
                measure(it, &size);
                let size = it.cast::<[f32; 2]>().read();
                arrange(&(&place as *const _), it);
                (size, it.cast::<[f32; 4]>().read())
            };
            assert_eq!((size, place), ([5120.0, 1440.0], [0.0, 0.0, 5120.0, 1440.0]), "what is beside it needs the same");
            got
        };
        let zone = [0.5, 0.95];
        let frame = Laid::new(FRAME, None, zone);
        let layers = Laid::new(LAYERS, Some(&frame), [0.0; 2]);
        let all = ([5120.0, 1440.0], [0.0, 0.0, 5120.0, 1440.0]);
        let (size, [x, y, width, height]) = laid(Laid::new(PROMPTS, Some(&layers), [0.0; 2]));
        assert_eq!((size, [width, height]), ([2560.0, 1368.0], size));
        assert!((x - 1280.0).abs() < 0.01 && (y - 36.0).abs() < 0.01, "{x} {y}");
        assert_eq!(laid(Laid::new(0xA504_BC2C, Some(&layers), [0.0; 2])), all, "the list");
        // The same name elsewhere, or nowhere.
        let other = Laid::new(7, None, zone);
        let in_other = Laid::new(LAYERS, Some(&other), [0.0; 2]);
        let alone = Laid::new(LAYERS, None, [0.0; 2]);
        for parent in [Some(&in_other), Some(&alone), Some(&frame), None] {
            assert_eq!(laid(Laid::new(PROMPTS, parent, [0.0; 2])), all);
        }
    }

    /// Against the game's program, which is only read (`TEQUILA_TEST_PROGRAM`): every place is as expected, and a second time nothing is touched.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn every_place_fits_the_program() {
        let laid = super::super::program_tests::lay_out();
        // SAFETY: memory laid out like the program, of which nothing ever runs.
        unsafe {
            let at = |rva: usize| std::slice::from_raw_parts((laid.base + rva) as *const u8, 8);
            put(laid.base, 0.5).unwrap();
            assert_eq!(at(LEAST.0)[..4], 0.5f32.to_le_bytes());
            assert_eq!([ENDS.0, LAYS_OUT.0, MADE.0, CHANGED.0, MEASURES[0].0, MEASURES[1].0].map(|rva| at(rva)[0]), [0xe8; 6]);
            assert_eq!(at(ARRANGES.0)[..6], [0xff, 0x25, 0, 0, 0, 0]);
            let to = i32::from_le_bytes(at(REFUSES.0)[4..].try_into().unwrap());
            assert_eq!(((laid.base + REFUSES.0 + 8).wrapping_add_signed(to as isize) as *const f32).read(), 0.5);
            assert!(put(laid.base, 0.5).is_err());
        }
    }
}
