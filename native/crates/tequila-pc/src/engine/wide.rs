//! Pictures of a shape or size the engine has no entry for: 21:9, 32:9, 16:10 and what lies between its own five sizes. The camera sees as much more as
//! the picture is wider, and the interface, the menus and the map of the pause menu are laid out for the whole of it.
//!
//! The patches are VI-Ultrawide v0.1.9 by outcome (<https://github.com/outcome/VI-Ultrawide>, commit 2368fc4, with the pause map's fix b97f616), as
//! Tequila's `crates/larp-ultrawide` has them; that crate stands beside a program for the console and looks for the game in memory. Here the game is
//! ours: they go in once, in the order of the start, and all of them or none. That form is `engine/wide.rs` of LarpSandwich Native by MochaMishu
//! (GPL-3.0-or-later), which also leaves out what is for other programs' changes and has the camera's angle right at 32:9.
//! Its fix for the stretched pages ("LOAD SAVED GAME?") is not here: [`super::wide_interface`] has those with all else that is made for 16:9.
//!
//! As in the classic version: a `resolution` the engine does not list gets them whatever else is said, and `LARP_ULTRAWIDE=1` takes the size and more
//! from `ultrawide\uw-options.ini` ([`options`]). `LARP_ULTRAWIDE=0`: none of them, and the interface keeps 16:9 in the middle ([`super::shapes`]).
#![allow(clippy::all)]
use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::System::Memory::VirtualAlloc;

#[path = "wide_options.rs"]
mod options;
use options::Options;

type Patch = (usize, Vec<u8>, Vec<u8>);
type Read<'a> = &'a dyn Fn(usize, usize) -> Option<Vec<u8>>;

/// The most pixels the interface's plane may have in the memory the engine has for its pictures. (Tequila's: fine up to here, and twice as wide failed.)
const LARGEST_PLANE: u64 = 6450 * 2700;

/// What the player's file says, if it counts.
fn from_file() -> Option<&'static Options> {
    static FILE: OnceLock<Option<Options>> = OnceLock::new();
    FILE.get_or_init(|| said().filter(|on| *on).map(|_| options::read())).as_ref()
}

/// What `LARP_ULTRAWIDE` says.
fn said() -> Option<bool> {
    match std::env::var("LARP_ULTRAWIDE").ok()?.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// The size of the picture by the player's file.
pub fn asked() -> Option<(u32, u32)> {
    from_file()?.res
}

/// How large the plane is that the interface is drawn into ([`drawn`]), once [`install`] has been. The engine is told this size and not
/// the layout's: it makes the pause map's own pictures by it as well, and the map's icons are drawn into those at the plane's scale.
static PLANE: OnceLock<(u32, u32)> = OnceLock::new();

pub fn plane() -> Option<(u32, u32)> {
    PLANE.get().copied()
}

/// The size the interface is laid out in, once [`install`] has been: that of the plane, or less where that is [`drawn`] larger.
static LAYOUT: OnceLock<(u32, u32)> = OnceLock::new();

pub fn layout() -> Option<(u32, u32)> {
    LAYOUT.get().copied()
}

/// What is to be done for a picture of this size, if anything.
fn wanted(width: u32, height: u32, said: Option<bool>, file: Option<&Options>) -> Option<Options> {
    let listed = larp_game::settings::title_lists(width, height);
    let takes = (640..=7680).contains(&width) && (360..=4320).contains(&height);
    let here = Some((width, height));
    match file.filter(|o| o.res == here) {
        Some(o) if takes && (!listed || o.changes_more()) => Some(o.clone()),
        Some(_) => None,
        None => (takes && !listed && said != Some(false)).then(|| Options { res: here, ..Options::default() }),
    }
}

/// Makes the engine show pictures of this size. Whether there was something to do; on an error nothing is changed.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub unsafe fn install(base: usize, width: u32, height: u32) -> Result<bool, String> {
    let Some(o) = wanted(width, height, said(), from_file()) else { return Ok(false) };
    // SAFETY: by contract.
    let (ui, plane) = unsafe { put(base, o) }?;
    let _ = LAYOUT.set(ui);
    let _ = PLANE.set(plane);
    Ok(true)
}

/// Gives the size the interface is laid out in, and that of the plane it is drawn into.
///
/// # Safety
/// As [`install`].
unsafe fn put(base: usize, mut o: Options) -> Result<((u32, u32), (u32, u32)), String> {
    // SAFETY: by contract; every place is in the program, or in the memory of ours beside it.
    let read = |rva: usize, n: usize| Some(unsafe { std::slice::from_raw_parts(base.wrapping_add(rva) as *const u8, n) }.to_vec());
    let (width, height) = o.res.ok_or("no size")?;
    if o.hud_scale.is_some() && ui_size(&o).is_some_and(|(w, h)| u64::from(w) * u64::from(h) > LARGEST_PLANE) {
        tracing::warn!("ultrawide: there is no room for an interface of hud_scale = {} at {width}x{height}: it has its usual size", o.hud_scale.unwrap_or(1.0));
        o.hud_scale = None;
    }
    let ui = ui_size(&o).ok_or("no size")?;
    let plane = drawn((width, height), ui);
    let mut all = resolution((width, height), plane, &read).ok_or("a picture of another shape: the program cannot be read")?;
    let near = alloc_near(base, &read, HUD_MEM).ok_or("a picture of another shape: no memory near the program")?;
    all.extend(memory_only(&o, Some(near.wrapping_sub(base))));
    if let Some(scale) = o.fov {
        all.extend(fov(scale, &read).ok_or("a picture of another shape: the camera's angle")?);
    }
    let bad = differing(&all, &read);
    if !bad.is_empty() {
        return Err(format!("a picture of another shape: the program is not as expected at {}", offsets(&bad)));
    }
    for (at, old, new) in &all {
        // SAFETY: by contract; the bytes were compared, and are again.
        unsafe { larp_loader::patch(base.wrapping_add(*at), old, new) }.map_err(|e| format!("a picture of another shape: +{at:#x}: {e}"))?;
    }
    let drawn_at = if plane == ui { String::new() } else { format!(" and drawn at {}x{}", plane.0, plane.1) };
    tracing::info!("the engine: {width}x{height} is made one of its sizes ({} changes); its interface is laid out for {}x{}{drawn_at}", all.len(), ui.0, ui.1);
    Ok((ui, plane))
}

const PRESET_TABLE: usize = 0x615C0C0; // 5 entries of (w, h, fps, 1)
const ASSERT: usize = 0x247AF2B;
const HOOK: usize = 0x4FA3227;
const CAVE: usize = 0x5F40966;
const BACK_COPY: usize = 0x4FA3249;
const BACK_CMP: usize = 0x4FA322C;
const CAVE2: usize = CAVE + 0x6C;
const ASPECT_TABLE: usize = 0x654FC80;
const FOV_HOOK: usize = 0x416324C;
const FOV_BACK: usize = 0x4163254;
const FALLBACK: usize = 0x615A3EC;
const SCREEN_RECT: usize = 0x58048D8;
const SCREEN_RECT_END: usize = 0x58048DC;
const BASE_ASPECT_GETTER: usize = 0x73C0D0;
const CAMERA_ASPECT_CALLS: [usize; 5] = [0x417AB11, 0x4193A69, 0x418AAC9, 0x41798AA, 0x4163225];
const STUB: usize = 0x5F409EE;
const FOV_ASPECT_DISP: usize = 0x4163244;
/// call g(aspect) in the camera FOV scaling (0x416323b): g snaps the aspect to its nearest preset entry, and
/// 32:9 (3.5556) snaps to 16:9, doubling the FOV; with the call gone xmm0 stays the real aspect (Hor+, VI-Ultrawide #25).
const FOV_ASPECT_CALL: usize = 0x416323B;

fn f32b(v: f64) -> [u8; 4] {
    (v as f32).to_le_bytes()
}
fn rel(target: usize, next: usize) -> [u8; 4] {
    (target as i64 - next as i64).to_le_bytes()[..4].try_into().unwrap()
}
fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn ui_cave(w: f64, h: f64) -> Vec<u8> {
    let (a, a2, b, b2) = (f32b(2.0 / 3840.0), f32b(2.0 / w), f32b(-2.0 / 2160.0), f32b(-2.0 / h));
    let mut c = Vec::new();
    // Series S draws its UI (and pause map) into its own UI plane using (2/3840, -2/2160) already mapped to the full
    // plane; swapping to (2/w, -2/h) blew the 3D map terrain up by 3840/w x 2160/h and pushed it off screen.
    c.extend(hex("803d"));
    c.extend(rel(SERIES_S_UI, CAVE + c.len() + 5));
    c.push(0x00);
    let j_skip = c.len();
    c.extend(hex("7500")); // jne done
    c.extend(hex("488d9424c000000031c9"));
    let lp = c.len();
    c.extend(hex("8b048a3d"));
    c.extend(a);
    c.extend(hex("7509c7048a"));
    c.extend(a2);
    c.extend(hex("eb183d"));
    c.extend(b);
    c.extend(hex("7511817c8aec")); // jne next; cmp dword [rdx+rcx*4-0x14], a2
    c.extend(a2);
    c.extend(hex("7507c7048a"));
    c.extend(b2);
    c.extend(hex("ffc183f978"));
    c.extend([0x72, (lp as i64 - (c.len() as i64 + 2)) as u8]);
    let done = c.len();
    c[j_skip + 1] = (done - (j_skip + 2)) as u8;
    c.extend(hex("4584ff0f85"));
    c.extend(rel(BACK_COPY, CAVE + c.len() + 4));
    c.push(0xe9);
    c.extend(rel(BACK_CMP, CAVE + c.len() + 4));
    assert!(c.len() <= CAVE2 - CAVE);
    c
}

fn fov_cave(scale: f64, orig: &[u8]) -> Vec<u8> {
    let c2 = CAVE2;
    let mut c = hex("c5c2593d");
    c.extend(rel(c2 + 21, c2 + 8));
    let target = (FOV_HOOK as i64 + 8 + i32::from_le_bytes(orig[4..8].try_into().unwrap()) as i64) as usize;
    c.extend(hex("c5f82e3d"));
    c.extend(rel(target, c2 + 16));
    c.push(0xe9);
    c.extend(rel(FOV_BACK, c2 + 21));
    c.extend(f32b(scale));
    c
}

/// Pause submenus at console (4K) proportions: hooks Scaleform MovieImpl::SetViewport (rcx movie, rdx viewport,
/// rsi the game's movie wrapper when called from SETVP_CALLER). Every pause screen is the same generic movie built
/// by one init (0x13cba40 returning to GENERIC_INIT_RET), and which screen it shows is only known later. So: the
/// pause sidebar is the first one built and stays alive under its submenus. A generic movie built while the
/// remembered root is alive and is the sidebar (wrapper +0x70/+0x74 = SIDEBAR_ID by then) is a submenu (Settings,
/// Help, Photo Studio, Load): it is marked and each full-screen viewport for it gets a canvas of (w*s, h*s) drawn
/// back at Viewport.Scale s = ui_scale. Any other generic movie (the sidebar, layers built at boot) becomes the root.
/// MENU_STATE: root wrapper, root movie, marked wrapper, marked movie.
const SETVP: usize = 0x13CBCA0;
const SETVP_CALLER: usize = 0x13CBB37;
const GENERIC_INIT_RET: usize = 0x40421B0; // at [rsp+0xb0] on SetViewport entry
const MENU_CAVE: usize = 0x5F40B00;
// shortcut: the sidebar is recognised by wrapper fields +0x70/+0x74 (stable over three runs); if an update changes
// them the submenus simply stay unscaled. A dead root is read from freed heap, which the game's pools keep mapped.
const SIDEBAR_ID: (u32, u32) = (0x10, 0x7b);
static MENU_STATE: [std::sync::atomic::AtomicUsize; 4] = [const { std::sync::atomic::AtomicUsize::new(0) }; 4];

fn menu_cave(w: u32, h: u32, s: f64, state: usize) -> Vec<u8> {
    let (cw, ch) = ((w as f64 * s).round() as u32, (h as f64 * s).round() as u32);
    let mut c = Vec::new();
    let mut fix: Vec<(usize, &str)> = vec![]; // rel32 slots to patch once the labels are known
    let mut jcc = |c: &mut Vec<u8>, op: &str, to: &'static str| { c.extend(hex(op)); c.extend([0; 4]); fix.push((c.len() - 4, to)); };
    c.extend(hex("4c8d15")); c.extend(rel(SETVP_CALLER, MENU_CAVE + 7)); // lea r10, [caller]
    c.extend(hex("4c391424")); jcc(&mut c, "0f85", "done"); // cmp [rsp], r10
    c.extend(hex("49ba")); c.extend((state as u64).to_le_bytes()); // mov r10, MENU_STATE
    c.extend(hex("4c8d1d")); c.extend(rel(GENERIC_INIT_RET, MENU_CAVE + c.len() + 4)); // lea r11, [init ret]
    c.extend(hex("4c399c24b0000000")); jcc(&mut c, "0f85", "check"); // cmp [rsp+0xb0], r11
    c.extend(hex("4d8b1a")); // mov r11, [r10]: root wrapper
    c.extend(hex("4d85db")); jcc(&mut c, "0f84", "root"); // test r11, r11
    c.extend(hex("41817b70")); c.extend(SIDEBAR_ID.0.to_le_bytes()); jcc(&mut c, "0f85", "root");
    c.extend(hex("41817b74")); c.extend(SIDEBAR_ID.1.to_le_bytes()); jcc(&mut c, "0f85", "root");
    c.extend(hex("4d8b9bc0000000")); // mov r11, [r11+0xc0]: its movie
    c.extend(hex("4d3b5a08")); jcc(&mut c, "0f85", "root"); // cmp r11, [r10+8]
    c.extend(hex("49897210")); c.extend(hex("49894a18")); jcc(&mut c, "e9", "size"); // mark (rsi, rcx)
    let l_root = c.len();
    c.extend(hex("498932")); c.extend(hex("49894a08")); // root = (rsi, rcx)
    c.extend(hex("49c7421000000000")); jcc(&mut c, "e9", "done"); // mov qword [r10+0x10], 0
    let l_check = c.len();
    c.extend(hex("49397210")); jcc(&mut c, "0f85", "done"); // cmp [r10+0x10], rsi
    c.extend(hex("49394a18")); jcc(&mut c, "0f85", "done"); // cmp [r10+0x18], rcx
    let l_size = c.len();
    c.extend(hex("817a10")); c.extend(w.to_le_bytes()); jcc(&mut c, "0f85", "done");
    c.extend(hex("817a14")); c.extend(h.to_le_bytes()); jcc(&mut c, "0f85", "done");
    for (off, v) in [(0x08u8, 0u32), (0x0c, 0), (0x10, cw), (0x14, ch), (0x2c, (s as f32).to_bits()), (0x00, cw), (0x04, ch)] {
        if off == 0 { c.extend(hex("c702")); } else { c.extend([0xc7, 0x42, off]); }
        c.extend(v.to_le_bytes());
    }
    let l_done = c.len();
    for (at, to) in fix {
        let t = match to { "done" => l_done, "check" => l_check, "root" => l_root, _ => l_size };
        c[at..at + 4].copy_from_slice(&rel(t, at + 4));
    }
    c.extend(hex("56574883ec68e9")); // the replaced entry: push rsi; push rdi; sub rsp, 0x68
    c.extend(rel(SETVP + 6, MENU_CAVE + c.len() + 4));
    assert!(c.len() <= DEVICE_SLOT - MENU_CAVE, "past the end of the .text page tail");
    c
}

/// The settings' output size (+0x204/+0x208, from settings.xml, matched against the mode list) handed to the screen
/// size setter at +0x224352b. The saved size can be stale (e.g. 3440x1440 after switching to 7680x4320: no mode
/// matches and the title falls back to 2560x1440), so write the size asked for into the settings and set it, as
/// VIctory's VICTORY_OUTPUT does (its output_code, but that one only takes the title's own modes).
fn output_code(rx: u32, ry: u32) -> Vec<u8> {
    const AT: usize = 0x224352b;
    const LEN: usize = 61;
    let mut c = vec![0xb8];
    c.extend(rx.to_le_bytes());
    c.extend(hex("898604020000bf"));
    c.extend(ry.to_le_bytes());
    c.extend(hex("89be080200008b2d"));
    c.extend(rel(0xA9438D0, AT + c.len() + 4));
    c.extend(hex("89c189fae8"));
    c.extend(rel(0x2478130, AT + c.len() + 4));
    c.extend([0x39, 0xfd, 0x74, (LEN - (c.len() + 4)) as u8, 0xb1, 0x01, 0xe8]);
    c.extend(rel(0xd8c3a0, AT + c.len() + 4));
    c.extend([0xeb, (LEN - (c.len() + 2)) as u8]);
    assert!(c.len() <= LEN);
    c.resize(LEN, 0xcc);
    c
}

fn output(rx: u32, ry: u32) -> Patch {
    const AT: usize = 0x224352b;
    let old = hex("8b0d9b0370088b860402000039c1750d8b9608020000e8ea4b2300eb208bbe080200008b2d7c03700889c189fae8d34b230039fd7407b101e8388eb4fe");
    let c = output_code(rx, ry);
    assert_eq!(c.len(), old.len());
    (AT, old, c)
}

/// Accepts either the unpatched title bytes or an existing Dar*** `output_code(w, h)` patch.
fn resolve_output(rx: u32, ry: u32, cur: Vec<u8>) -> Option<Patch> {
    let (at, orig, new) = output(rx, ry);
    if cur == orig {
        Some((at, orig, new))
    } else if cur == new {
        None
    } else {
        let w = u32::from_le_bytes(cur[1..5].try_into().unwrap());
        let h = u32::from_le_bytes(cur[12..16].try_into().unwrap());
        let old = if cur == output_code(w, h) { cur } else { orig };
        Some((at, old, new))
    }
}

/// What is expected behind the end of the program's code, which nobody uses: int3 from the file, or noughts where only so much was laid out as the
/// section says.
fn nothing(at: usize, bytes: usize, read: Read) -> Vec<u8> {
    let noughts = vec![0; bytes];
    if read(at, bytes).as_ref() == Some(&noughts) { noughts } else { vec![0xcc; bytes] }
}

/// Resolution and aspect: preset table, pool assert, UI composite projection, default viewport, in-game screen
/// rectangle, camera aspect (3D and cutscenes), FOV aspect factor.
fn resolution((rx, ry): (u32, u32), (uw, uh): (u32, u32), read: Read) -> Option<Vec<Patch>> {
    let (w, h) = (rx as f64, ry as f64);
    let mut p: Vec<Patch> = Vec::new();
    for i in 0..5usize {
        let at = PRESET_TABLE + 16 * i;
        let cur = read(at, 16)?;
        let d = |k: usize| u32::from_le_bytes(cur[k..k + 4].try_into().unwrap());
        if i == 4 || d(0) as u64 * d(4) as u64 >= rx as u64 * ry as u64 {
            let mut new = cur.clone();
            new[..4].copy_from_slice(&rx.to_le_bytes());
            new[4..8].copy_from_slice(&ry.to_le_bytes());
            p.push((at, cur, new));
        }
    }
    if read(ASSERT, 2) != Some(hex("eb01")) {
        p.push((ASSERT, hex("7601"), hex("eb01")));
    }
    let cur = read(0x224352b, 61)?;
    if let Some(patch) = resolve_output(rx, ry, cur) {
        p.push(patch);
    }
    // Series S upscales with FSR4 (type 7, chosen at +0x7e93f0 when capability bit 0x40 is set), which only ships
    // 1920x1080 tables: any other output logs "maxUpscaleSize must be 1920x1080" and divides by zero at +0x28f03e8.
    // Take the title's own upscaler (type 6, what Series X uses) instead.
    if (rx, ry) != (1920, 1080) && read(0x7e9426, 3) != Some(hex("909090")) {
        p.push((0x7e9426, hex("0f45c1"), hex("909090")));
    }
    // UI_SIZE is the output size, except on Series S (flag +0xa9438f4) where +0x1de411f takes a fixed 3840x2160 and the
    // HUD came out 1.5x at 2560x1080. Always take the output size (Series X's branch).
    p.push((0x1de411f, hex("490f44c7490f44f6"), hex("4c89f8904c89f690")));
    let cave = ui_cave(w, h);
    p.push((CAVE, nothing(CAVE, cave.len(), read), cave));
    let mut j = vec![0xe9];
    j.extend(rel(CAVE, HOOK + 5));
    p.push((HOOK, hex("4584ff751d"), j));
    p.push((FALLBACK, [3840f32.to_le_bytes(), 2160f32.to_le_bytes()].concat(), [(w as f32).to_le_bytes(), (h as f32).to_le_bytes()].concat()));
    let cur_sr = read(SCREEN_RECT, 4)?;
    let expected_sr = if cur_sr == rel(0x0615C100, SCREEN_RECT_END) { cur_sr } else { rel(0xA9438EC, SCREEN_RECT_END).to_vec() };
    p.push((SCREEN_RECT, expected_sr, rel(0xA9438CC, SCREEN_RECT_END).to_vec()));
    // The pixel size the UI scales by (1/w, 1/h at 0xA9E8890) is also taken from the 4K size when a flag is set.
    p.push((0x1F77FC8, rel(0xA9438CC, 0x1F77FCC).to_vec(), rel(0xA9438EC, 0x1F77FCC).to_vec()));
    // Past 16:9 this writes a narrowed centered window (0x7659A3C/44) for the UI; always skip it (jbe -> jmp).
    p.push((0x32BE289, hex("762c"), hex("eb2c")));
    p.push((0x1F77FD7, rel(0xA9438D0, 0x1F77FDB).to_vec(), rel(0xA9438F0, 0x1F77FDB).to_vec()));
    // Series S only (flag +0xa9438f4): the UI plane's target, sized from the 4K slot. The UI draws into it 1:1 at the
    // UI size (output * K), so it gets that size; the output size here drew the HUD K times larger, minimap cut off.
    // Below K = 1 the UI is drawn at the output size, and so is this (see viewport_above_4k).
    let mov = |op: &str, v: u32| [hex(op), v.to_le_bytes().to_vec(), vec![0x90]].concat();
    p.push((0x5EB2614, [hex("448b0d"), rel(0xA9438F0, 0x5EB261B).to_vec()].concat(), mov("41b9", uh)));
    p.push((0x5EB261B, [hex("448b05"), rel(0xA9438EC, 0x5EB2622).to_vec()].concat(), mov("41b8", uw)));
    let tbl: Vec<f32> = read(ASPECT_TABLE, 32)?.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    let aspect = (w / h) as f32;
    let mut tbl2 = tbl.clone();
    if !tbl.iter().any(|t| (t - aspect).abs() < 0.005) {
        p.push((ASPECT_TABLE + 0x14, 1.25f32.to_le_bytes().to_vec(), aspect.to_le_bytes().to_vec()));
        tbl2[5] = aspect;
    }
    let i = (0..8).min_by(|&a, &b| (tbl2[a] - aspect).abs().total_cmp(&(tbl2[b] - aspect).abs())).unwrap();
    let entry = ASPECT_TABLE + 4 * i;
    let mut stub = hex("c5fa1005");
    stub.extend(rel(entry, STUB + 8));
    stub.push(0xc3);
    p.push((STUB, nothing(STUB, 9, read), stub));
    for c in CAMERA_ASPECT_CALLS {
        p.push((c + 1, rel(BASE_ASPECT_GETTER, c + 5).to_vec(), rel(STUB, c + 5).to_vec()));
    }
    p.push((FOV_ASPECT_DISP, rel(0x615A1C0, FOV_ASPECT_DISP + 4).to_vec(), rel(entry, FOV_ASPECT_DISP + 4).to_vec()));
    p.push((FOV_ASPECT_CALL, hex("e81091c7ff"), hex("9090909090")));
    Some(p)
}

/// Loading screen art: Scaleform movies of the loading screens (2560x1440 stage) are set to NoBorder (scale mode 3),
/// which zooms the stage until it covers the viewport, so on a wider screen the top and bottom of the art are cut off.
/// Where MovieImpl's view update reads the scale mode (+0x13cc16f `mov eax, [rsi+0xf0]`, the jump table over 0..3
/// next), NoBorder is taken as ShowAll (1): the whole stage, centred. Their layers reach past the stage (made to be
/// cropped), so at the update's entry (+0x13cc090, rcx the movie) such a movie also gets a scissor rect of the 16:9
/// stage (viewport at +0xa8: left, top, width, height at +0xb0..+0xbc, scissor +0xc0..+0xcc, flags +0xd0, 4 = use
/// scissor). SetViewport hands the game's viewport (no scissor) back each time it changes, and the update clips it
/// again. Only the loading screens were seen using NoBorder (every other movie is NoScale, laid out by the game).
const VIEW_UPDATE: usize = 0x13CC090;
const VIEW_ENTRY: &str = "565755534881ecc8000000";
const SCALE_MODE_READ: usize = 0x13CC16F;
const SHOWALL_CAVE: usize = 0x5F40A6E; // zero-filled .text tail, before MENU_CAVE

fn showall_cave() -> (Vec<u8>, usize) {
    let mut a = Asm { at: SHOWALL_CAVE, c: vec![], labels: vec![], fix: vec![] };
    a.b("83b9f000000003").j("0f85", "out") // cmp dword [rcx+0xf0], 3 (NoBorder); jne out
        .b("8b81bc000000").b("6bc010").b("99").b("41b809000000").b("41f7f8") // eax = height * 16 / 9: the stage's width
        .b("448b89b8000000").b("4439c8").j("0f8d", "out") // r9d = width; cmp eax, r9d; jge out (not wider than 16:9)
        .b("4129c1").b("41d1f9").b("440389b0000000") // r9d = left + (width - eax) / 2
        .b("448989c0000000").b("448b91b4000000").b("448991c4000000") // scissor left; scissor top = top
        .b("8981c8000000").b("448b91bc000000").b("448991cc000000") // scissor width = eax; scissor height = height
        .b("8389d000000004") // or dword [rcx+0xd0], 4: use the scissor rect
        .l("out").b(VIEW_ENTRY).b("e9").to(VIEW_UPDATE + VIEW_ENTRY.len() / 2);
    let mode_at = a.c.len();
    a.b("8b86f0000000") // mov eax, [rsi+0xf0]: the movie's scale mode
        .b("83f803").b("7505").b("b801000000") // cmp eax, 3 (NoBorder); jne +5; mov eax, 1 (ShowAll)
        .b("e9").to(SCALE_MODE_READ + 6);
    a.resolve();
    (a.c, mode_at)
}

fn loading_art() -> Vec<Patch> {
    let (cave, mode_at) = showall_cave();
    let jmp = |from: usize, to: usize, len: usize| { let mut j = vec![0xe9]; j.extend(rel(to, from + 5)); j.resize(len, 0x90); j };
    vec![
        (SHOWALL_CAVE, vec![0; cave.len()], cave),
        (VIEW_UPDATE, hex(VIEW_ENTRY), jmp(VIEW_UPDATE, SHOWALL_CAVE, VIEW_ENTRY.len() / 2)),
        (SCALE_MODE_READ, hex("8b86f0000000"), jmp(SCALE_MODE_READ, SHOWALL_CAVE + mode_at, 6)),
    ]
}

/// Where the .text page's zero-filled tail ends for MENU_CAVE. (The classic version keeps a slot behind it for lighting past 4096 pixels; here the engine
/// never draws wider than that: `crate::scale`, `render/upscaler.rs`.)
const DEVICE_SLOT: usize = 0x5F40FF0;

/// Patches that only exist in memory: the menu cave lives in the zero-filled tail of the last .text page,
/// which is not in the exe file, and points at a static of this dll. `hud_at`: RVA of HUD_MEM fresh bytes for
/// the HUD stubs (None = no HUD scaling).
fn memory_only(o: &Options, hud_at: Option<usize>) -> Vec<Patch> {
    let Some((rx, ry)) = o.res else { return vec![] };
    // The submenus are laid out at the HUD's factor (hud_k: 4K proportions, then hud_scale), not at 4K's: with hud_scale 1.2
    // the pause map's cursor ring and blips took the 4K layout while the rest of its UI took the scaled one.
    let menu_k = hud_k(o).filter(|k| *k > 1.001);
    let mut p = vec![];
    if !o.loading_fill {
        p.extend(loading_art());
    }
    let mut entry = None;
    if let Some(k) = menu_k {
        let cave = menu_cave(rx, ry, k, MENU_STATE.as_ptr() as usize);
        p.push((MENU_CAVE, vec![0; cave.len()], cave));
        entry = Some(MENU_CAVE);
    }
    if let (Some(k), Some(at)) = (hud_k(o), hud_at) {
        let (code, mut sites) = hud_stubs(rx, ry, k, at);
        p.push((at, vec![0; code.len()], code));
        p.append(&mut sites);
    }
    if let Some(e) = entry {
        let mut j = vec![0xe9];
        j.extend(rel(e, SETVP + 5));
        j.push(0x90);
        p.push((SETVP, hex("56574883ec68"), j));
    }
    p
}

// ---- HUD scale ----
// The HUD lays itself out in the UI size (UI_SIZE, int w/h), read through 3 getters and 58 direct loads. In gameplay
// every one of them returns that size times K (a 4K-proportioned UI), so every movie is laid out, rendered and placed
// (D-pad-down markers included) for a K times larger screen and drawn back over the real one: 1/K the size. Scaling
// only the HUD lays it out wrong (the UI window is computed elsewhere), and switching sizes per UI mode (pause, D-pad
// view) left the HUD laid out for the other size, so it is the whole UI, all the time. A 16:9 UI size instead (HUD
// in a centered 16:9 box) stretches: the UI target is sized from it but D-pad markers stay in screen pixels.
// Notes: notes/HUD-SCALE.md (gitignored).
const UI_SIZE: usize = 0x92D7924;
const HUD_UPDATE: usize = 0x590C90; // per-wrapper update (rcx = wrapper): viewport re-apply, Advance, display
const HUD_HASHES: [u32; 2] = [0x944FA9D9, 0x3D88F3F5]; // joaat("hud"), joaat("minimap") at [[wrapper+0xb0]]
const HUD_MEM: usize = 0x2000;
// Every instruction that loads UI_SIZE (+0 or +4) through a rip-relative operand, with its bytes.
const HUD_SITES: [(usize, &str); 66] = [(0x323910E, "4c8d350fe80906"), (0x323911C, "4c8d2505e80906"), (0x5B6D756, "488d15cba17603"), (0x5B6D7BF, "488d0d5ea17603"),(0x1204CA, "c5fa2a0552741b09"), (0x1204E1, "c5f22a0d3f741b09"), (0x20B464, "c5f96e05bcc40c09"), (0x20B46C, "c4e3792205aec40c0901"), (0x73C7C0, "c5fa2a055cb1b908"), (0x73C7C8, "c5f22a0d58b1b908"), (0x961776, "8b05ac619708"), (0x96177C, "448b0da1619708"), (0xCAB820, "8b05fec06208"), (0xCAB828, "8b05fac06208"), (0x156B7A7, "c5fa2a0575c1d607"), (0x156B7D7, "c5f22a0d49c1d607"), (0x17C0BFA, "3b05246db107"), (0x17C0C08, "3b051a6db107"), (0x1833FE3, "c5f22a0d3d39aa07"), (0x1833FED, "c5fa2a052f39aa07"), (0x1A4B883, "c5f96e0599c08807"), (0x1A4B88F, "c4e37922058fc0880701"), (0x1EDB02D, "8b0df5c83f07"), (0x1EDB046, "8b05d8c83f07"), (0x1EDC2B4, "448b0d6db63f07"), (0x1EDC2BB, "448b0562b63f07"), (0x1FB4E38, "8b35e62a3207"), (0x1FB4E3E, "8b2de42a3207"), (0x23402DD, "c5f96e053f76f906"), (0x23402F3, "c4e37922352b76f90601"), (0x25D3945, "8b05dd3fd006"), (0x25D394B, "448b0dd23fd006"), (0x25EFAD0, "8b054e7ece06"), (0x25EFAE0, "8b05427ece06"), (0x2627EEF, "8b052ffaca06"), (0x2627EF5, "8b0d2dfaca06"), (0x27F6BC7, "8b35570dae06"), (0x27F6BCD, "8b3d550dae06"), (0x28C0794, "c5f22a058871a106"), (0x28C07B1, "c5f22a0d6f71a106"), (0x28EDCBB, "c5f96e05619c9e06"), (0x28EDD00, "c4e37922051e9c9e0601"), (0x28FDE4A, "8b1dd89a9d06"), (0x28FDE50, "8b2dce9a9d06"), (0x32BCF46, "c5fa2a05d6a90106"), (0x32BCF56, "c5f22a0dcaa90106"), (0x32BE26D, "c5f22a05af960106"), (0x32BE275, "c5f22a0dab960106"), (0x3A00051, "c5f96e05cb788d05"), (0x3A00086, "c4e379220598788d0501"), (0x3C2DD60, "c5fa2a05bc9b6a05"), (0x3C2DD68, "c5f22a0db89b6a05"), (0x4F21F00, "8b05225a3b04"), (0x4F21F10, "8b050e5a3b04"), (0x5B67ADC, "448b0d45fe7603"), (0x5B67AE3, "448b053afe7603"), (0x5B67BBA, "448b0d67fd7603"), (0x5B67BC1, "448b055cfd7603"), (0x5B6D9CA, "c5fa2a35529f7603"), (0x5B6D9D2, "c5fa2a3d4e9f7603"), (0x5BC2A2C, "8b1df24e7103"), (0x5BC2A32, "8b2df04e7103"), (0x5BFA640, "8b05ded26d03"), (0x5BFA648, "448b05d9d26d03"), (0x5EFBD20, "8b05febb3d03"), (0x5EFBD28, "8b05fabb3d03")];

// The loads that size what the UI is drawn into (its targets, the viewports covering them, the composite over the
// scene). The others are its layout. Below K = 1 the two part: see viewport_above_4k.
const UI_TARGET_SITES: [usize; 32] = [
    0x323910E, 0x323911C, 0x5B6D756, 0x5B6D7BF, 0x1204CA, 0x1204E1, 0x961776, 0x96177C, 0x17C0BFA, 0x17C0C08, 0x1EDB02D,
    0x1EDB046, 0x1EDC2B4, 0x1EDC2BB, 0x1FB4E38, 0x1FB4E3E, 0x25D3945, 0x25D394B, 0x27F6BC7, 0x27F6BCD, 0x28EDCBB, 0x28EDD00,
    0x3A00051, 0x3A00086, 0x5B67ADC, 0x5B67AE3, 0x5B67BBA, 0x5B67BC1, 0x5B6D9CA, 0x5B6D9D2, 0x5BC2A2C, 0x5BC2A32,
];

/// The menus and HUD are designed for 3840x2160: the factor that lays them out for a screen at least that big in both
/// directions, and no bigger than it has to be. Below 16:9 the width decides (by height alone, 4:3 got 2880 wide and menu
/// columns overlapped). Under 1 on a screen past 3840x2160 in both directions (6016x3384: 0.638).
fn ui_scale(w: u32, h: u32) -> f64 {
    (2160.0 / h as f64).max(3840.0 / w as f64)
}

/// K = UI layout size / screen size (UI drawn 1/K the size); None = leave the UI alone.
fn hud_k(o: &Options) -> Option<f64> {
    let (rx, ry) = o.res?;
    // 4K proportions (ui_scale), then hud_scale on top: 0.8 = 20% smaller. The UI target
    // can't be wider or taller than 16384 (the largest 2D texture), so very wide screens get a slightly larger UI.
    let k = (ui_scale(rx, ry) / o.hud_scale.unwrap_or(1.0)).min(16384.0 / rx.max(ry) as f64);
    if (k - 1.0).abs() > 1e-3 {
        return Some(k);
    }
    // VI-Ultrawide b97f616: the scaled UI path also aligns the pause map ring off 16:9.
    (rx * 9 != ry * 16).then_some(1.01)
}

/// Tiny assembler: bytes at RVA `at`, rel32 to RVAs or to labels resolved by `done`.
struct Asm { at: usize, c: Vec<u8>, labels: Vec<(&'static str, usize)>, fix: Vec<(usize, &'static str)> }
impl Asm {
    fn b(&mut self, h: &str) -> &mut Self { self.c.extend(hex(h)); self }
    fn d(&mut self, v: u32) -> &mut Self { self.c.extend(v.to_le_bytes()); self }
    fn to(&mut self, rva: usize) -> &mut Self { let n = self.at + self.c.len() + 4; self.c.extend(rel(rva, n)); self }
    fn j(&mut self, op: &str, l: &'static str) -> &mut Self { self.b(op); self.fix.push((self.c.len(), l)); self.c.extend([0; 4]); self }
    fn l(&mut self, l: &'static str) -> &mut Self { self.labels.push((l, self.c.len())); self }
    /// disp32 to `rva` for an instruction that has one imm8 after the displacement
    fn to_imm(&mut self, rva: usize) -> &mut Self { let n = self.at + self.c.len() + 5; self.c.extend(rel(rva, n)); self }
    /// cmp byte [rip+rva], 0
    fn cmp0(&mut self, rva: usize) -> &mut Self { self.cmp_b(rva, 0) }
    /// cmp byte [rip+rva], imm8
    fn cmp_b(&mut self, rva: usize, imm: u8) -> &mut Self { self.b("803d"); let n = self.at + self.c.len() + 5; self.c.extend(rel(rva, n)); self.c.push(imm); self }
    fn rva(&self, l: &str) -> usize { self.at + self.labels.iter().find(|x| x.0 == l).unwrap().1 }
    fn resolve(&mut self) {
        for (p, l) in std::mem::take(&mut self.fix) {
            let t = self.labels.iter().find(|x| x.0 == l).unwrap_or_else(|| panic!("label {l}")).1;
            self.c[p..p + 4].copy_from_slice(&rel(t, p + 4));
        }
    }
    /// r10d = [[reg+0xb0]] when that is a plausible pointer; jump to `yes` for the hud/minimap hashes, else `no`.
    fn hud_hash(&mut self, rcx: bool, yes: &'static str, no: &'static str) -> &mut Self {
        self.b(if rcx { "4c8b91b0000000" } else { "4c8b96b0000000" }) // mov r10, [rcx/rsi+0xb0]
            .b("4981fa00000100").j("0f82", no) // cmp r10, 0x10000; jb
            .b("49bbffffffffff7f0000").b("4d39da").j("0f87", no) // cmp r10, 0x7fffffffffff; ja
            .b("41f6c207").j("0f85", no) // test r10b, 7; jnz
            .b("458b12"); // mov r10d, [r10]
        for h in HUD_HASHES { self.b("4181fa").d(h).j("0f84", yes); }
        self.j("e9", no)
    }
}

/// Two floats as one register holds them.
fn pair(x: u32, y: u32) -> u64 {
    (x as f32).to_bits() as u64 | ((y as f32).to_bits() as u64) << 32
}

/// The jump from `site`, whose whole instructions `bytes` it takes the place of, to the code that comes next in the stub page.
fn hook(a: &Asm, p: &mut Vec<Patch>, (site, bytes): (usize, &str)) {
    let mut j = vec![0xe9];
    j.extend(rel(a.at + a.c.len(), site + 5));
    j.resize(bytes.len() / 2, 0x90);
    p.push((site, hex(bytes), j));
}

/// The HUD stub page at RVA `at`: (its bytes, the jumps into it). Page layout: 8 thread ids (threads inside a
/// hud/minimap update), the scaled UI size (+0x20), the switch byte (+0x28, 0 unless changed live with
/// notes/tools/vp.py), then code. Switch 0: every read of the UI size returns the scaled size; the game then sizes
/// every movie's render target and viewport for it and draws it back over the screen. 1: everything native.
/// 2: like 0, but only threads inside a hud/minimap update.
/// Below K = 1 UI_TARGET_SITES are left as they are: native whatever the switch says (see viewport_above_4k).
fn hud_stubs(w: u32, h: u32, k: f64, at: usize) -> (Vec<u8>, Vec<Patch>) {
    let (tids, gs, off) = (at, at + 0x20, at + 0x28);
    let r = |v: f64| v.round() as u32;
    let mut a = Asm { at, c: vec![0; 0x20], labels: vec![], fix: vec![] };
    a.d(r(w as f64 * k)).d(r(h as f64 * k)).c.resize(0x80, 0);
    // chk: ZF = the current thread is in a hud/minimap update. Keeps every register but the flags.
    a.l("chk").b("50").b("658b042548000000"); // push rax; mov eax, gs:[0x48] (thread id)
    for i in 0..8 { a.b("3b05").to(tids + 4 * i).j("0f84", "chk_y"); }
    a.b("58c3").l("chk_y").b("58c3");
    // HUD_UPDATE entry: hud/minimap wrappers run the original with this thread's id in a free slot.
    let upd = "5657534883ec30";
    // Pause map overlays (see pause_map) were given the target map size ((w, h) on Series X; Series S keeps the
    // scaled one) before their movie existed: while the movie viewport (movie +0xa8, ints) is still the scaled size,
    // flag the viewport for re-apply (+0xcc |= 0x40).
    let (sw, sh) = (r(w as f64 * k), r(h as f64 * k));
    a.l("upd").b("4c8b91a0000000").b("49bb").c.extend(pair(w, h).to_le_bytes());
    a.cmp0(SERIES_S_UI).j("0f85", "upd_hash")
        .b("4d39da").j("0f85", "upd_hash") // mov r10, [rcx+0xa0]; cmp r10, r11; jne
        .b("4c8b91c0000000").b("4d85d2").j("0f84", "upd_hash").b("49bb").c.extend((sw as u64 | (sh as u64) << 32).to_le_bytes());
    a.b("4d399aa8000000").j("0f85", "upd_hash").b("8089cc00000040"); // cmp [movie+0xa8], (sw, sh) ints; jne; or byte [rcx+0xcc], 0x40
    a.l("upd_hash").hud_hash(true, "upd_hud", "upd_orig")
        .l("upd_orig").b(upd).b("e9").to(HUD_UPDATE + upd.len() / 2)
        .l("upd_hud").b("534883ec20").b("65448b0c2548000000") // push rbx; sub rsp, 0x20; mov r9d, gs:[0x48]
        .b("488d1d").to(tids).b("4531db") // lea rbx, [tids]; xor r11d, r11d
        .l("upd_s1").b("31c0").b("f0460fb10c9b").j("0f84", "upd_s2") // xor eax, eax; lock cmpxchg [rbx+r11*4], r9d
        .b("41ffc3").b("4183fb08").j("0f82", "upd_s1").b("31db").j("e9", "upd_s3") // no free slot: rbx = 0
        .l("upd_s2").b("4a8d1c9b") // lea rbx, [rbx+r11*4]
        .l("upd_s3").j("e8", "upd_orig").b("4885db").j("0f84", "upd_s4").b("c70300000000") // free the slot
        .l("upd_s4").b("4883c4205bc3");
    let mut p: Vec<Patch> = vec![];
    let above_4k = above_4k((w, h), (sw, sh));
    // Each load: (flags kept) the scaled copy while the switch is 0 (or 2 on a hud/minimap update thread), else the real one.
    for (site, bytes) in HUD_SITES {
        if above_4k && UI_TARGET_SITES.contains(&site) { continue }
        let ins = hex(bytes);
        let n = ins.len();
        let d = if n == 10 { 5 } else { n - 4 }; // vpinsrd carries an imm8 after the displacement
        let target = (site + n).wrapping_add_signed(i32::from_le_bytes(ins[d..d + 4].try_into().unwrap()) as isize);
        assert!(target == UI_SIZE || target == UI_SIZE + 4, "{site:#x}");
        let stub = at + a.c.len();
        // per-site labels: the three forward jumps are patched by hand below
        a.b("9c"); // pushfq
        
        a.cmp0(off).b("0f84").d(0); // cmp byte [off], 0; je scaled
        let j0 = a.c.len();
        a.b("803d").to_imm(off).b("02").b("0f85").d(0); // cmp byte [off], 2; jne native
        let j1 = a.c.len();
        let chk = a.rva("chk");
        a.b("e8").to(chk).b("0f85").d(0); // call chk; jne native
        let j2 = a.c.len();
        for (i, src) in [gs + target - UI_SIZE, target].into_iter().enumerate() {
            let here = a.c.len();
            let set = |a: &mut Asm, j: usize| a.c[j - 4..j].copy_from_slice(&((here - j) as u32).to_le_bytes());
            if i == 0 { set(&mut a, j0); } else { set(&mut a, j1); set(&mut a, j2); }
            a.b("9d"); // popfq
            let s = a.c.len();
            a.c.extend(&ins);
            let next = at + a.c.len();
            a.c[s + d..s + d + 4].copy_from_slice(&rel(src, next));
            a.b("e9").to(site + n);
        }
        let mut j = vec![0xe9];
        j.extend(rel(stub, site + 5));
        j.resize(n, 0x90);
        p.push((site, ins, j));
    }
    pause_map(&mut a, &mut p, (w, h), (sw, sh));
    if above_4k {
        map_projector_above_4k(&mut a, &mut p, (w, h), (sw, sh));
        viewport_above_4k(&mut a, &mut p, (w, h), (sw, sh), k);
    } else {
        p.extend(HUD_DEPTH.map(|(at, old)| (at, hex(old), vec![0x90; 6])));
    }
    a.resolve();
    assert!(a.c.len() <= HUD_MEM);
    let mut j = vec![0xe9];
    j.extend(rel(a.rva("upd"), HUD_UPDATE + 5));
    j.resize(upd.len() / 2, 0x90);
    p.push((HUD_UPDATE, hex(upd), j));
    (a.c.clone(), p)
}

// ---- UI on a screen past 3840x2160 in both directions (K < 1) ----
/// Panels, masks and the submenus' frames are made for a 3840x2160 stage: laid out for a bigger one they kept that size and
/// covered only part of it. So the layout stays at 4K proportions there as well. What it is drawn into keeps the screen's
/// size, the plane of its own included ([`drawn`]), or the UI would be drawn at 4K and stretched: UI_TARGET_SITES read the
/// real UI size, and SetViewport (its arguments: see menu_cave), which gets rectangles in layout px, hands the movie the
/// same ones in screen px with Viewport.Scale K. The movie sees the same stage, its text and shapes are drawn at full
/// resolution. Viewports into other buffers (the minimap's) are left alone.
fn viewport_above_4k(a: &mut Asm, p: &mut Vec<Patch>, (w, h): (u32, u32), (sw, sh): (u32, u32), k: f64) {
    const ENTRY: &str = "56574883ec68"; // push rsi; push rdi; sub rsp, 0x68
    let ints = |x: u32, y: u32| (u64::from(x) | u64::from(y) << 32).to_le_bytes();
    hook(a, p, (SETVP, ENTRY));
    // On a copy: the viewport is the caller's.
    a.b("48b8").c.extend(ints(sw, sh)); // mov rax, (sw, sh)
    a.b("483902").j("0f85", "vp_orig") // cmp [rdx], rax (BufferWidth, BufferHeight); jne
        .b("4883ec68") // sub rsp, 0x68
        .b("c5fe6f02c5fe6f4a14") // vmovdqu ymm0, [rdx]; vmovdqu ymm1, [rdx+0x14]
        .b("c5fe7f442420c5fe7f4c2434") // vmovdqu [rsp+0x20], ymm0; vmovdqu [rsp+0x34], ymm1
        .b("48b8").c.extend(ints(w, h)); // mov rax, (w, h)
    a.b("4889442420") // mov [rsp+0x20], rax
        .b("c5fc5b442428").j("c5fc5905", "vp_px").b("c5fd5bc0c5fe7f442428") // Left..ScissorHeight (8 ints) * vp_px, rounded
        .b("c5fa1044244c").j("c5fa5905", "vp_k").b("c5fa1144244c") // Scale *= K
        .b("488d542420").j("e8", "vp_orig") // lea rdx, [rsp+0x20]; call
        .b("4883c468c3") // add rsp, 0x68; ret
        .l("vp_orig").b(ENTRY).b("e9").to(SETVP + ENTRY.len() / 2);
    let (sx, sy) = (w as f64 / sw as f64, h as f64 / sh as f64);
    a.l("vp_px");
    for v in [sx, sy, sx, sy, sx, sy, sx, sy] { a.c.extend(f32b(v)); }
    a.l("vp_k").c.extend(f32b(k));
}

// ---- pause map under the scaled UI ----
// The map is a 3D view plus two overlay movies (blips, player, route), all sized from the UI size, while its cursor
// ring lives in a 16:9 stage centred in the UI. With the scaled UI the camera drew a UI-sized window into the screen
// (map zoomed about the top-left, player at K x the centre). Fix: the camera window and the overlay movies get the
// native size when they were handed the scaled UI size, and the cursor keeps its UI position in 16:9-stage px (+0x140
// of the cursor, which the ring's UI binding reads) while every game reader of it gets camera (native) px.
/// Set on Series S, where the UI (pause map included) is drawn into its own plane: UI-sized, scaled to the screen.
/// It is always set here (settings::interface), so the map keeps the scaled UI size; but below K = 1 that plane has the
/// screen's size, and with it the map (nothing asks for this flag then). VI-Ultrawide took a hook on the engine's function for its
/// settings (+0x1d70c40) for a fork whose interface is 3840x2160 and sized the map for that; that function is hooked here as well, and the
/// icons, the player and the ring came out 1.34 times too wide at 21:9.
const SERIES_S_UI: usize = 0xA9438F4;
const MAP_CAM: (usize, &str) = (0xACA563, "c4e36921c310"); // vinsertps xmm0, xmm2, xmm3, 0x10: SetWindow (w, h)
const MAP_OVERLAYS: (usize, &str) = (0x2A60E7D, "c4e34121f610"); // vinsertps xmm6, xmm7, xmm6, 0x10: overlay size
const MAP_WINDOW: (usize, &str) = (0x1833EA0, "5657534883ec50"); // map window from the UI size (pause map) or constants
const CURSOR_X: (usize, &str) = (0x2324701, "c5fa100b488db740010000"); // vmovss xmm1, [rbx]; lea rsi, [rdi+0x140]
const CURSOR_Y: (usize, &str) = (0x2324714, "c5fa104b04"); // vmovss xmm1, [rbx+4]
const CURSOR_DRAW: (usize, &str) = (0x232474A, "c5fb1006488d542440c5f82902"); // px for the map renderer 0x2a7ebe0
/// Loads of the cursor's +0x140 (site, bytes, xmm, camera px; false = UI px for the normaliser that divides by it).
const CURSOR_READS: [(usize, &str, u8, bool); 5] = [
    (0x2324F1D, "c5fb108740010000", 0, true),  // pick 0x2a7eb60
    (0x2322FEC, "c5fb108640010000", 0, true),  // hover / blip hit 0x2324d50
    (0x23240FA, "c5fb108740010000", 0, true),  // getter 0x23240d0 (marker placement)
    (0x232415D, "c5fb10b140010000", 6, true),  // query 0x22da890
    (0x2324356, "c5fb108740010000", 0, false), // normaliser 0x2324330 (px / UI size)
];
// With the render size equal to the output size (disable_upscaling) the game gives the HUD the render-sized 3D depth buffer,
// which cut prompts and the rest of the scaled HUD off outside it. NOP the two `jne`s that choose it, so the game always
// allocates its own HUD depth (at the UI size) and hands that out, as it already does with FSR on.
const HUD_DEPTH: [(usize, &str); 2] = [
    (0x31A7DC, "0f858e08b504"),  // getter: native size -> scene depth
    (0x1EDBA18, "0f85d7130000"), // allocation: native size -> no HUD depth
];

/// The renderer converts camera px to and from window units with the map window (renderer +0x19a44), which stays
/// UI-sized, while its camera (+0x1a4e0, size at +0x1ac00) has the native size: locking stored the anchor at 1/K of the
/// screen and every 2D/3D toggle while locked threw the view toward the top-left. These read the camera's size instead
/// (the same as the window on Series S, where the camera keeps the UI size).
const MAP_CAM_SIZE: [(usize, &str, &str); 5] = [
    (0x2A7D60B, "c5fb10b1449a0100", "c5fb10b100ac0100"), // project 0x2a7d600: px / size
    (0x2A7D664, "c5fb1081449a0100", "c5fb108100ac0100"), // unproject 0x2a7d660: units * size
    (0x2A7D822, "c5f25e89449a0100", "c5f25e8900ac0100"), // pick 0x2a7d690, 2D branch: x / w
    (0x2A7D82E, "c5ea5e91489a0100", "c5ea5e9104ac0100"), // ... y / h
    (0x22C76D2, "488b80449a0100", "488b8000ac0100"),     // visible area 0x22c76a0: unprojects (0, 0) and (w, h)
];

fn pause_map(a: &mut Asm, p: &mut Vec<Patch>, (w, h): (u32, u32), (sw, sh): (u32, u32)) {
    let above_4k = above_4k((w, h), (sw, sh));
    // On Series S on to `done`. Above 4K its plane is as large as the screen: there is no difference.
    let unless_series_s = |a: &mut Asm, done: &'static str| if !above_4k { a.cmp0(SERIES_S_UI).j("0f85", done); };
    // The original vinsertps, then xmm0 / xmm6 low pair (sw, sh) -> (w, h) on Series X; on Series S keep (sw, sh).
    // Above 4K the overlays keep the layout size, as every other movie does (see viewport_above_4k, map_projector_above_4k).
    for (site, x, done) in [(MAP_CAM, 0, "cam_done"), (MAP_OVERLAYS, 6, "ovl_done")] {
        if above_4k && site == MAP_OVERLAYS { continue }
        hook(a, p, site);
        a.b(site.1).b("9c5051").b(if x == 0 { "c4e1f97ec0" } else { "c4e1f97ef0" }) // pushfq; push rax; push rcx; vmovq rax, xmm
            .b("48b9").c.extend(pair(sw, sh).to_le_bytes());
        a.b("4839c8").j("0f85", done); // cmp rax, rcx; jne done
        unless_series_s(a, done);
        a.b("48b8").c.extend(pair(w, h).to_le_bytes());
        a.b(if x == 0 { "c4e3f922c000" } else { "c4e3c922f000" }).l(done).b("59589d").b("e9").to(site.0 + site.1.len() / 2);
    }
    // Store: UI px -> 16:9-stage px (3840x2160, shown at scale s and offset o). Map renderer and readers: stage px -> camera px.
    hook(a, p, CURSOR_X);
    a.b("c5fa100b").j("c5f25c0d", "map_ox").j("c5f2590d", "map_is").b("488db740010000").b("e9").to(CURSOR_X.0 + 11);
    hook(a, p, CURSOR_Y);
    a.b("c5fa104b04").j("c5f25c0d", "map_oy").j("c5f2590d", "map_is").b("e9").to(CURSOR_Y.0 + 5);
    hook(a, p, CURSOR_DRAW);
    // Camera px = stage px + offset, times (w/sw, h/sh) on Series X and above 4K; on Series S keep UI px.
    a.b("c5fb1006").j("c5f85905", "map_s").j("c5f85805", "map_o").b("9c");
    unless_series_s(a, "draw_done");
    a.j("c5f85905", "map_f")
        .l("draw_done").b("9d").b("488d542440c5f82902").b("e9").to(CURSOR_DRAW.0 + 13);
    const READ_DONE: [&str; 5] = ["rd_d0", "rd_d1", "rd_d2", "rd_d3", "rd_d4"];
    for (i, (site, bytes, x, cam)) in CURSOR_READS.into_iter().enumerate() {
        hook(a, p, (site, bytes));
        a.b(bytes).j(if x == 0 { "c5f85905" } else { "c5c85935" }, "map_s").j(if x == 0 { "c5f85805" } else { "c5c85835" }, "map_o");
        if cam {
            let mul = if x == 0 { "c5f85905" } else { "c5c85935" };
            a.b("9c");
            unless_series_s(a, READ_DONE[i]);
            a.j(mul, "map_f").l(READ_DONE[i]).b("9d");
        }
        a.b("e9").to(site + 8);
    }
    // The overlay movies are created UI-sized before the map gets its window and the size setter above runs only on a
    // later resize: when MAP_WINDOW (rcx = map) leaves the map with the scaled UI size, its two overlay wrappers
    // (map+0x198f0 +0x38 / +0x90) still at that size get the target map size and their viewport re-applied (+0xcc |= 0x40).
    if !above_4k {
        hook(a, p, MAP_WINDOW);
        a.b("53").b("4889cb").b("4883ec20").j("e8", "mw_orig") // push rbx; mov rbx, rcx; sub rsp, 0x20; call original
            .b("4c8b93349a0100").b("49bb").c.extend(pair(sw, sh).to_le_bytes()); // mov r10, [rbx+0x19a34]; mov r11, (sw, sh)
        a.b("4d39da").j("0f85", "mw_done") // cmp r10, r11; jne done
            .cmp0(SERIES_S_UI).j("0f85", "mw_done")
            .b("48ba").c.extend(pair(w, h).to_le_bytes());
        for (off, next) in [("28990100", "mw_n1"), ("80990100", "mw_done")] {
            a.b("488b8b").b(off).b("4885c9").j("0f84", next) // mov rcx, [rbx+0x198f0+0x38 / 0x90]; test rcx, rcx; jz
                .b("4c3999a0000000").j("0f85", next) // cmp [rcx+0xa0], r11; jne
                .b("488991a0000000").b("488991a8000000").b("8089cc00000040"); // mov [rcx+0xa0], rdx; mov [rcx+0xa8], rdx; or byte [rcx+0xcc], 0x40
            if next == "mw_n1" { a.l("mw_n1"); }
        }
        a.l("mw_done").b("4883c4205bc3") // add rsp, 0x20; pop rbx; ret
            .l("mw_orig").b(MAP_WINDOW.1).b("e9").to(MAP_WINDOW.0 + MAP_WINDOW.1.len() / 2);
    }
    p.extend(MAP_CAM_SIZE.iter().map(|&(at, old, new)| (at, hex(old), hex(new))));
    let (ox, oy) = (((sw as f64 - sh as f64 * 16.0 / 9.0) / 2.0).max(0.0), ((sh as f64 - sw as f64 * 9.0 / 16.0) / 2.0).max(0.0));
    a.c.resize((a.c.len() + 15) & !15, 0xcc);
    a.l("map_o").l("map_ox").c.extend(f32b(ox));
    a.l("map_oy").c.extend(f32b(oy));
    a.c.extend([0; 8]);
    a.l("map_f");
    for v in [w as f64 / sw as f64, h as f64 / sh as f64, 1.0, 1.0] { a.c.extend(f32b(v)); }
    // Below 16:9 (or a UI under 2160 high) the stage is shown smaller than 3840x2160: the cursor ring sat at s x its spot.
    let s = (sw as f64).min(sh as f64 * 16.0 / 9.0) / 3840.0;
    a.l("map_s");
    for v in [s, s, 1.0, 1.0] { a.c.extend(f32b(v)); }
    a.l("map_is").c.extend(f32b(1.0 / s));
}

const MAP_PROJ_HALF: (usize, &str) = (0x9E8640, "c5fb108220070000"); // vmovsd xmm0, [rdx+0x720]: the camera's size
const MAP_PROJ_ROWS: (usize, &str) = (0x9E87C2, "c5fc1003c5fc104b20"); // vmovups ymm0, [rbx]; vmovups ymm1, [rbx+0x20]

/// The pause map's projector (camera +0x810, built by 0x9e8620 from the camera) places the overlay movies' blips in camera
/// px. Above 4K those movies keep the layout size, as every other movie does, so it has to give layout px: half the
/// view's size (+0x20), and the x and y each row of its matrix (+0x60) adds. The minimap's camera has another size.
fn map_projector_above_4k(a: &mut Asm, p: &mut Vec<Patch>, (w, h): (u32, u32), (sw, sh): (u32, u32)) {
    hook(a, p, MAP_PROJ_HALF);
    a.b(MAP_PROJ_HALF.1).b("c4e1f97ec0").b("49bb").c.extend(pair(w, h).to_le_bytes()); // vmovq rax, xmm0; mov r11, (w, h)
    a.b("4c39d8").j("0f85", "ph_done").b("49bb").c.extend(pair(sw, sh).to_le_bytes()); // cmp rax, r11; jne; mov r11, (sw, sh)
    a.b("c4c1f96ec3") // vmovq xmm0, r11
        .l("ph_done").b("e9").to(MAP_PROJ_HALF.0 + MAP_PROJ_HALF.1.len() / 2);
    hook(a, p, MAP_PROJ_ROWS);
    a.b(MAP_PROJ_ROWS.1).b("49bb").c.extend(pair(w, h).to_le_bytes()); // mov r11, (w, h)
    a.b("4c399f20070000").j("0f85", "pr_done") // cmp [rdi+0x720], r11; jne
        .j("c5fc5905", "pr_px").j("c5f4590d", "pr_px") // vmulps ymm0 / ymm1, [pr_px]
        .l("pr_done").b("e9").to(MAP_PROJ_ROWS.0 + MAP_PROJ_ROWS.1.len() / 2);
    let (x, y) = (sw as f64 / w as f64, sh as f64 / h as f64);
    a.l("pr_px");
    for v in [x, y, 1.0, 1.0, x, y, 1.0, 1.0] { a.c.extend(f32b(v)); }
}

/// The addresses [`alloc_near`] tries, nearest first on each side and all within rel32 reach of the whole image: above
/// it, then below. Windows can load the game so high that nothing fits above it.
fn near_addresses(base: usize, size: usize, bytes: usize) -> impl Iterator<Item = usize> {
    const GRANULE: usize = 0x10000;
    let above = (base + size).next_multiple_of(GRANULE);
    let below = base - base % GRANULE;
    let room = bytes.next_multiple_of(GRANULE);
    (0..0x4000).map(move |i| above + i * GRANULE)
        .chain((0..0x4000).map_while(move |i| below.checked_sub(room + i * GRANULE).filter(|&a| a >= GRANULE)))
}

/// Fresh executable memory within rel32 reach of the game image.
fn alloc_near(base: usize, read: Read, bytes: usize) -> Option<usize> {
    let pe = u32::from_le_bytes(read(0x3c, 4)?.try_into().ok()?) as usize;
    let size = u32::from_le_bytes(read(pe + 0x50, 4)?.try_into().ok()?) as usize;
    near_addresses(base, size, bytes).find_map(|a| {
        let p = unsafe { VirtualAlloc(a as *mut c_void, bytes, 0x3000, 0x40) }; // commit|reserve, rwx
        (!p.is_null()).then_some(p as usize)
    })
}

/// Camera field of view multiplier.
fn fov(scale: f64, read: Read) -> Option<Vec<Patch>> {
    let orig = read(FOV_HOOK, 8)?;
    let mut j = vec![0xe9];
    j.extend(rel(CAVE2, FOV_HOOK + 5));
    j.extend([0x90; 3]);
    let cave = fov_cave(scale, &orig);
    Some(vec![(CAVE2, nothing(CAVE2, cave.len(), read), cave), (FOV_HOOK, orig, j)])
}

/// The UI size (the output times hud_k), or None without a resolution.
fn ui_size(o: &Options) -> Option<(u32, u32)> {
    let res = o.res?;
    Some(hud_k(o).map_or(res, |k| ((res.0 as f64 * k).round() as u32, (res.1 as f64 * k).round() as u32)))
}

/// Whether an interface of the size `ui` is laid out smaller than the picture (K < 1), as it is past 3840x2160 in both directions: see
/// [`viewport_above_4k`].
fn above_4k(picture: (u32, u32), ui: (u32, u32)) -> bool {
    ui.0 < picture.0
}

/// How large the plane is that an interface of the size `ui` is drawn into: as its layout, but never smaller than the picture.
fn drawn(picture: (u32, u32), ui: (u32, u32)) -> (u32, u32) {
    if above_4k(picture, ui) { picture } else { ui }
}

/// Offsets of the patches whose expected bytes are not there.
fn differing(p: &[Patch], read: Read) -> Vec<usize> {
    p.iter().filter(|(at, old, _)| read(*at, old.len()).as_ref() != Some(old)).map(|x| x.0).collect()
}

fn offsets(v: &[usize]) -> String {
    let mut s = v.iter().take(8).map(|a| format!("{a:#x}")).collect::<Vec<_>>().join(", ");
    if v.len() > 8 { s += &format!(" and {} more", v.len() - 8) }
    s
}


#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(u32, u32); 26] = [
        (1280, 800), (1280, 960), (1440, 900), (1440, 1080), (1600, 900), (1600, 1200), (1680, 1050), (1920, 800), (1920, 1200), (2160, 1440),
        (2560, 1080), (2560, 1600), (2880, 1800), (2880, 1920), (3440, 1440), (3840, 1080), (3840, 1200), (3840, 1600), (3840, 2400), (5120, 1440),
        (5120, 2160), (4500, 3000), (5120, 2880), (6016, 3384), (7680, 4320), (7680, 3200),
    ];

    fn of(w: u32, h: u32) -> Options {
        Options { res: Some((w, h)), ..Options::default() }
    }

    #[test]
    fn the_interface_is_as_large_as_there_is_memory_for() {
        for (w, h) in SIZES {
            assert_eq!(ui_size(&of(w, h)), Some(larp_game::settings::ui_plane(w, h)), "{w}x{h}");
        }
    }

    #[test]
    fn only_a_size_the_engine_does_not_list_is_changed_for_unless_the_file_says_more() {
        let res = |o: Option<Options>| o.and_then(|o| o.res);
        assert_eq!(res(wanted(3440, 1440, None, None)), Some((3440, 1440)));
        assert_eq!(res(wanted(3440, 1440, Some(false), None)), None);
        assert_eq!(res(wanted(2560, 1440, None, None)), None);
        assert_eq!(res(wanted(8000, 1440, None, None)), None);
        let file = Options { hud_scale: Some(0.9), ..of(2560, 1440) };
        assert_eq!(wanted(2560, 1440, Some(true), Some(&file)).unwrap().hud_scale, Some(0.9));
        assert_eq!(res(wanted(2560, 1440, Some(true), Some(&of(2560, 1440)))), None);
        // A size chosen in the settings comes before the file's, and the file says nothing of it then.
        assert_eq!(wanted(3440, 1440, Some(true), Some(&file)).unwrap().hud_scale, None);
    }

    #[test]
    fn no_two_changes_are_of_the_same_bytes() {
        for (w, h) in SIZES {
            let mut all: Vec<_> = memory_only(&of(w, h), Some(0xB10_0000)).iter().map(|(at, old, new)| (*at, old.len(), new.len())).collect();
            all.sort();
            assert!(all.iter().all(|a| a.1 == a.2));
            assert!(all.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0), "{w}x{h}");
        }
    }

    #[test]
    fn past_4k_both_ways_the_ui_keeps_its_4k_layout() {
        let of = |(w, h): (u32, u32), hud_scale| Options { hud_scale, ..of(w, h) };
        for (res, k, ui) in [
            ((6016, 3384), 2160.0 / 3384.0, (3840, 2160)), ((5120, 2880), 0.75, (3840, 2160)), ((7680, 4320), 0.5, (3840, 2160)),
            ((4500, 3000), 3840.0 / 4500.0, (3840, 2560)), ((7680, 3000), 0.72, (5530, 2160)),
            ((7680, 3200), 0.675, (5184, 2160)),
        ] {
            assert_eq!(hud_k(&of(res, None)), Some(k), "{res:?}");
            assert_eq!(ui_size(&of(res, None)), Some(ui), "{res:?}");
            assert_eq!(drawn(res, ui), res, "drawn as sharp as the picture");
        }
        // Past it one way only: as before.
        assert_eq!(hud_k(&of((7680, 2160), None)), Some(1.01));
        assert_eq!(hud_k(&of((3840, 2400), None)), Some(1.01));
        assert_eq!(ui_size(&of((3840, 2400), None)), Some((3878, 2424)));
        for (w, h) in SIZES.into_iter().filter(|(w, h)| *w <= 3840 || *h <= 2160) {
            let ui = ui_size(&of((w, h), None)).unwrap();
            assert_eq!(drawn((w, h), ui), ui, "{w}x{h}");
        }
        // hud_scale is relative to that layout at any size.
        assert_eq!(hud_k(&of((7680, 4320), Some(0.8))), Some(0.625));
        assert_eq!(hud_k(&of((3840, 2160), Some(1.25))), Some(0.8));
        // The menu cave is for layouts bigger than the screen; both hook SetViewport.
        let p = memory_only(&of((6016, 3384), None), Some(0xB10_0000));
        assert_eq!(p.iter().filter(|x| x.0 == SETVP).count(), 1);
        let not = |at: usize| at == MENU_CAVE || at == MAP_OVERLAYS.0 || at == MAP_WINDOW.0 || UI_TARGET_SITES.contains(&at) || HUD_DEPTH.iter().any(|d| d.0 == at);
        assert!(!p.iter().any(|x| not(x.0)));
        assert!(UI_TARGET_SITES.iter().all(|t| HUD_SITES.iter().any(|s| s.0 == *t)));
        // The plane the interface is drawn into is made as large as the picture.
        let program = |rva: usize, n: usize| Some(match (rva, n) {
            (PRESET_TABLE.., 16) if rva < PRESET_TABLE + 80 => [1920u32, 1080, 60, 1].iter().flat_map(|v| v.to_le_bytes()).collect(),
            _ => vec![0; n],
        });
        let made = resolution((6016, 3384), drawn((6016, 3384), (3840, 2160)), &program).unwrap();
        let of = |at: usize| u32::from_le_bytes(made.iter().find(|p| p.0 == at).unwrap().2[2..6].try_into().unwrap());
        assert_eq!((of(0x5EB261B), of(0x5EB2614)), (6016, 3384));
    }

    /// The patches in memory laid out as the game is, for running the stubs: only the pages used are committed.
    struct Image(usize);
    impl Image {
        const HUD: usize = 0xB080000;
        /// For what a test calls a stub through.
        const DRIVER: usize = 0xB090000;
        const PICTURE: (u32, u32) = (6016, 3384);
        const K: f64 = 2160.0 / 3384.0;
        /// Runs a test in an image past 4K, with the interface in a plane of its own and without: it is the same there.
        fn past_4k(test: impl Fn(&Self)) {
            if !std::is_x86_feature_detected!("avx2") { return }
            for own_plane in [true, false] { test(&Self::new(Self::PICTURE, Self::K, own_plane)); }
        }
        fn new((w, h): (u32, u32), k: f64, own_plane: bool) -> Self {
            // SAFETY: a fresh reservation.
            let base = unsafe { VirtualAlloc(std::ptr::null_mut(), 0xB0A0000, 0x2000, 0x40) } as usize;
            assert_ne!(base, 0);
            let image = Self(base);
            let (code, sites) = hud_stubs(w, h, k, Self::HUD);
            image.put(Self::HUD, &code);
            for (at, bytes) in HUD_SITES { image.put(at, &hex(bytes)); }
            for (at, _, new) in sites { image.put(at, &new); }
            image.put(UI_SIZE, &[w.to_le_bytes(), h.to_le_bytes()].concat());
            image.put(SERIES_S_UI, &[u8::from(own_plane)]);
            image
        }
        fn put(&self, rva: usize, bytes: &[u8]) {
            // SAFETY: inside the reservation, whose pages this commits (again: no change).
            unsafe {
                assert!(!VirtualAlloc((self.0 + rva) as *mut c_void, bytes.len(), 0x1000, 0x40).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.0 + rva) as *mut u8, bytes.len());
            }
        }
        /// Call the code at `rva` with up to three pointers.
        unsafe fn call(&self, rva: usize, a: *const u8, b: *const u8, c: *mut u8) -> u64 {
            // SAFETY: the caller put a function there.
            unsafe { std::mem::transmute::<usize, extern "system" fn(*const u8, *const u8, *mut u8) -> u64>(self.0 + rva)(a, b, c) }
        }
    }

    /// Two floats out of the register they are returned in.
    fn floats(v: u64) -> (f32, f32) {
        (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32))
    }

    #[test]
    fn past_4k_viewports_are_the_pictures_and_layouts_are_not() {
        Image::past_4k(viewports_and_loads);
    }

    fn viewports_and_loads(image: &Image) {
        let (w, h) = Image::PICTURE;
        // SetViewport, past its entry: copy the 0x34 bytes at rdx to rcx, then undo the entry.
        image.put(SETVP + 6, &hex("c5fe6f02c5fe6f4a14c5fe7f01c5fe7f4914c5f8774883c4685f5ec3"));
        let view = |buffer: (u32, u32), rect: [u32; 4]| {
            let mut v = vec![buffer.0, buffer.1];
            v.extend(rect);
            v.extend([10, 20, 30, 40, 0, 1f32.to_bits(), 1f32.to_bits()]);
            v
        };
        let set = |v: &[u32]| {
            let (before, mut got) = (v.to_vec(), vec![0u32; 13]);
            // SAFETY: the fake SetViewport above reads and writes 13 ints.
            unsafe { image.call(SETVP, got.as_mut_ptr().cast(), v.as_ptr().cast(), std::ptr::null_mut()) };
            assert_eq!(v, before, "the caller's viewport is not written to");
            got
        };
        // The whole screen, and the pause sidebar: the same part of the stage, in screen px.
        let k = Image::K as f32;
        assert_eq!(set(&view((3840, 2160), [0, 0, 3840, 2160])), [w, h, 0, 0, w, h, 16, 31, 47, 63, 0, k.to_bits(), 1f32.to_bits()]);
        assert_eq!(set(&view((3840, 2160), [2752, 0, 1088, 2160]))[..6], [w, h, 4311, 0, 1705, h]);
        // The minimap's buffer, and one already at the output size: as they are.
        for v in [view((994, 624), [0, 0, 994, 624]), view((w, h), [0, 0, w, h])] { assert_eq!(set(&v), v); }

        // Loads of the UI size: `mov eax` ones, with a `ret` behind.
        let load = |site: usize| {
            image.put(site + 6, &[0xc3]);
            // SAFETY: a load and a `ret`.
            unsafe { image.call(site, std::ptr::null(), std::ptr::null(), std::ptr::null_mut()) as u32 }
        };
        let (target, layout) = (0x961776, 0xCAB820); // the height, the width
        assert_eq!((load(target), load(layout)), (h, 3840));
    }

    #[test]
    fn past_4k_the_pause_maps_projector_gives_layout_px() {
        Image::past_4k(projector);
    }

    fn projector(image: &Image) {
        let (w, h) = Image::PICTURE;
        // rdx = camera, then rbx = matrix and rdi = camera.
        let half = |size: (f32, f32)| {
            let mut cam = vec![0f32; 0x730 / 4];
            (cam[0x720 / 4], cam[0x724 / 4]) = size;
            image.put(MAP_PROJ_HALF.0 + 8, &hex("c4e1f97ec0c3")); // vmovq rax, xmm0; ret
            // SAFETY: reads the camera's size.
            floats(unsafe { image.call(MAP_PROJ_HALF.0, std::ptr::null(), cam.as_ptr().cast(), std::ptr::null_mut()) })
        };
        assert_eq!(half((w as f32, h as f32)), (3840.0, 2160.0));
        assert_eq!(half((994.0, 624.0)), (994.0, 624.0), "the minimap");
        let rows = |size: (f32, f32)| {
            let mut cam = vec![0f32; 0x730 / 4];
            (cam[0x720 / 4], cam[0x724 / 4]) = size;
            let matrix: Vec<f32> = (1..=16).map(|i| i as f32).collect();
            let mut out = vec![0f32; 16];
            image.put(MAP_PROJ_ROWS.0 + 9, &[0xc3]);
            // push rdi; push rbx; mov rdi, rcx; mov rbx, rdx; call; vmovups [r8], ymm0; [r8+0x20], ymm1; vzeroupper; pop; pop; ret
            let mut d = hex("57534889cf4889d3e8");
            d.extend(rel(MAP_PROJ_ROWS.0, Image::DRIVER + d.len() + 4));
            d.extend(hex("c4c17c1100c4c17c114820c5f8775b5fc3"));
            image.put(Image::DRIVER, &d);
            // SAFETY: reads the camera's size and 16 floats, writes 16 floats.
            unsafe { image.call(Image::DRIVER, cam.as_ptr().cast(), matrix.as_ptr().cast(), out.as_mut_ptr().cast()) };
            (matrix, out)
        };
        let (m, got) = rows((w as f32, h as f32));
        for (i, (m, got)) in m.iter().zip(got).enumerate() {
            let want = if i % 4 < 2 { m * Image::K as f32 } else { *m };
            assert!((got - want).abs() < 1e-5, "{i}: {got} for {want}");
        }
        let (m, got) = rows((994.0, 624.0));
        assert_eq!(m, got, "the minimap");
    }

    #[test]
    fn past_4k_the_pause_maps_camera_and_cursor_are_in_the_pictures_px() {
        Image::past_4k(camera_and_cursor);
    }

    fn camera_and_cursor(image: &Image) {
        let (w, h) = Image::PICTURE;
        // As vinsertps leaves its size in xmm0: (sw, sh) becomes the picture's; the minimap's stays.
        let camera = |size: (f32, f32)| {
            image.put(MAP_CAM.0 + 6, &hex("c4e1f97ec0c3")); // vmovq rax, xmm0; ret
            // vmovss xmm2, [rcx]; vmovss xmm3, [rdx]; jmp
            let mut d = hex("c5fa1011c5fa101ae9");
            d.extend(rel(MAP_CAM.0, Image::DRIVER + d.len() + 4));
            image.put(Image::DRIVER, &d);
            // SAFETY: reads two floats.
            floats(unsafe { image.call(Image::DRIVER, (&raw const size.0).cast(), (&raw const size.1).cast(), std::ptr::null_mut()) })
        };
        assert_eq!(camera((3840.0, 2160.0)), (w as f32, h as f32));
        assert_eq!(camera((994.0, 624.0)), (994.0, 624.0), "the minimap");

        // A reader of the pause map's cursor: stage px in, the picture's px out.
        let cursor = |(x, y): (f32, f32)| {
            let mut c = vec![0f32; 0x150 / 4];
            (c[0x140 / 4], c[0x144 / 4]) = (x, y);
            let site = CURSOR_READS[0].0; // vmovsd xmm0, [rdi+0x140]
            image.put(site + 8, &hex("c4e1f97ec05fc3")); // vmovq rax, xmm0; pop rdi; ret
            let mut d = hex("574889cfe9"); // push rdi; mov rdi, rcx; jmp
            d.extend(rel(site, Image::DRIVER + d.len() + 4));
            image.put(Image::DRIVER, &d);
            // SAFETY: reads the cursor.
            floats(unsafe { image.call(Image::DRIVER, c.as_ptr().cast(), std::ptr::null(), std::ptr::null_mut()) })
        };
        let (x, y) = cursor((1920.0, 1080.0));
        assert!((x - w as f32 / 2.0).abs() < 0.01 && (y - h as f32 / 2.0).abs() < 0.01, "{x} {y}");
    }

    /// Among the engine's other changes, in the order of a start, for every size: all bytes are those expected. (`TEQUILA_TEST_LAID`: the game's program,
    /// or the one made from it, which has the same code at the same places. It is read and nothing of it runs.)
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_LAID)"]
    fn every_change_fits_the_program_and_the_engines_others() {
        let file = std::fs::read(std::env::var_os("TEQUILA_TEST_LAID").expect("TEQUILA_TEST_LAID")).unwrap();
        for (i, (w, h)) in SIZES.into_iter().enumerate() {
            let laid = super::super::program_tests::laid_out(&file);
            let o = Options { fov: (i % 2 == 1).then_some(1.1), hud_scale: (i % 3 == 2).then_some(0.9), loading_fill: i % 4 == 3, ..of(w, h) };
            // SAFETY: memory laid out like the program, of which nothing ever runs.
            unsafe {
                if i == 0 {
                    // (Some of these can only be put in once in a process.)
                    super::super::threads::recording_threads(laid.base);
                    super::super::install(laid.base).unwrap();
                }
                let (ui, plane) = put(laid.base, o).unwrap_or_else(|why| panic!("{w}x{h}: {why}"));
                super::super::finish(laid.base, &laid.info);
                println!("{w}x{h}: the interface {ui:?} in {plane:?}");
                assert!(plane.0 >= w && plane.1 >= h, "the pause map's pictures are at least as large as the picture");
                let wide = larp_wide::wide((w, h));
                let parts = super::super::wide_interface::put(laid.base, (w, h), ui, i % 2 == 0);
                assert_eq!(!parts.is_empty(), wide);
                parts.iter().for_each(|(part, done)| assert_eq!(done, &Ok(()), "{w}x{h}: {part}"));
                assert_eq!(super::super::hud_width::is_in(laid.base), wide, "{w}x{h}");
                // A second time nothing is as expected, and nothing is touched.
                assert!(put(laid.base, of(w, h)).is_err());
            }
        }
    }
}
