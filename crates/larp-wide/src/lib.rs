//! What the title shows on a picture wider than 16:9, once `larp-ultrawide` (in the native version
//! its form there, `engine/wide.rs`) has given it an interface as wide as the picture.
//!
//! That alone leaves what the title made for 16:9 in the wrong place or shape: the HUD and what is
//! in the menus go out to the screen's edges, whole pages and films are stretched, a mission's name
//! is written as much wider, and the HUD of the mini-games is squeezed into the left of the screen.
//! The modules here put that where it is at 16:9 and leave the world, backgrounds, fades and the
//! map as wide as the screen:
//!
//! * [`hud`]: what is in the HUD and the menus.
//! * [`pages`]: whole pages, and the art behind menus and alerts.
//! * [`films`]: cutscenes, the opening credits' cards, the startup films.
//! * [`credits_movie`]: the pictures behind the end credits.
//! * [`overlays`]: title cards, and what cameras lay over the picture.
//! * [`bars`]: the black bars around cutscenes.
//! * [`arcade`], [`arcade_sight`], [`arcade_intro`]: the mini-games on the console at home.
//!
//! Both versions run the same program of the title, so what is changed in it is the same. How code
//! of ours gets into it is each version's own business ([`Loader`]). It goes in before the title
//! runs. A part whose places in the program are not as expected is left out as a whole, and the
//! others go in.
//!
//! First made for larp-more-better (its pull request 170 on GTA Hub) by UnknownSafe, GPL-3.0-or-later.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

mod arcade;
mod arcade_intro;
mod arcade_sight;
mod bars;
mod credits_movie;
mod films;
mod hud;
mod overlays;
mod pages;

pub use pages::install_solid_rectangle;

/// The program all of this is for (v1.0.2.1), by the BLAKE3 hash of its file.
pub const PROGRAM: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// How code of ours gets into the title: functions of `larp-loader`, of which each version has its
/// own copy.
pub struct Loader {
    /// `(site, the call there, ours)`: the direct call at `site` goes to ours.
    pub call_site: unsafe fn(usize, &[u8; 5], usize) -> Result<(), String>,
    /// `(place, the instructions there, code)`: a call of `code` in their place.
    pub call_stub: unsafe fn(usize, &[u8], &[u8]) -> Result<(), String>,
    /// `(function, its first instructions, ours, where to put what to call for the function as it
    /// was)`.
    pub detour: unsafe fn(usize, &[u8], usize, &'static AtomicUsize) -> Result<(), String>,
}

/// The picture this run has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    pub output: (u32, u32),
    /// The size the interface is laid out in for it.
    pub interface: (u32, u32),
    /// What is in the HUD and the menus stands at the screen's edges, not in the 16:9 middle.
    pub edges: bool,
}

/// For each part a few words for the log, and why it was left out if it was.
pub type Done = Vec<(&'static str, Result<(), String>)>;

/// Whether a picture is wider than 16:9.
pub fn wide((width, height): (u32, u32)) -> bool {
    u64::from(width) * 9 > u64::from(height) * 16
}

/// Puts all of it into the title, or nothing for a picture that is not wider than 16:9.
///
/// # Safety
/// [`PROGRAM`] is mapped at `base`, nothing of it runs yet, and its interface is the one `picture`
/// says.
pub unsafe fn install(base: usize, loader: &Loader, picture: &Picture) -> Done {
    EDGES.store(true, Relaxed);
    if !wide(picture.output) || !wide(picture.interface) {
        return Vec::new();
    }
    BASE.store(base, Relaxed);
    ASPECT.store(
        (picture.output.0 as f32 / picture.output.1 as f32).to_bits(),
        Relaxed,
    );
    STAGE[0].store((picture.interface.0 as f32).to_bits(), Relaxed);
    STAGE[1].store((picture.interface.1 as f32).to_bits(), Relaxed);
    let mut done = Vec::new();
    // SAFETY: by contract.
    unsafe {
        if !picture.edges {
            let centred = hud::install(base, loader);
            // (What else is laid out goes by where the HUD and the menus are.)
            EDGES.store(centred.is_err(), Relaxed);
            done.push((hud::PART, centred));
        }
        done.extend([
            (hud::GRIDS, hud::install_grids(base, loader)),
            (pages::PART, pages::install(base, loader)),
            (films::PART, films::install(base, loader)),
            (credits_movie::PART, credits_movie::install(base, loader)),
            (overlays::PART, overlays::install(base, loader)),
            (bars::PART, bars::install(base, loader)),
            (arcade::PART, arcade::install(base, loader)),
            (arcade_sight::PART, arcade_sight::install(base, loader)),
            (arcade_intro::PART, arcade_intro::install(base, loader)),
        ]);
    }
    done
}

/// Whether what is in the HUD and the menus stands in the 16:9 middle of a wider picture.
pub fn centred() -> bool {
    !edges()
}

/// To be called once a frame on the thread that updates the title, between two frames.
pub fn frame() {
    arcade_intro::frame();
}

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The picture's width over its height (f32 bits).
static ASPECT: AtomicU32 = AtomicU32::new(0);
/// The interface's width and height (f32 bits).
static STAGE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// Whether what is in the HUD and the menus stands at the screen's edges.
static EDGES: AtomicBool = AtomicBool::new(true);

fn base() -> usize {
    BASE.load(Relaxed)
}

fn aspect() -> f32 {
    f32::from_bits(ASPECT.load(Relaxed))
}

/// The share of the picture's width that 16:9 takes.
fn share() -> f32 {
    PAGE_ASPECT / aspect()
}

/// The size of the title's own stage: that of the interface.
fn stage() -> [f32; 2] {
    [&STAGE[0], &STAGE[1]].map(|side| f32::from_bits(side.load(Relaxed)))
}

fn edges() -> bool {
    EDGES.load(Relaxed)
}

/// What the title makes its pages for: their size, and its shape.
const PAGE: [f32; 2] = [3840.0, 2160.0];
const PAGE_ASPECT: f32 = 16.0 / 9.0;

/// How wide the picture is in the units of a page that is as high as it.
fn wide_page(aspect: f32) -> f32 {
    PAGE[1] * aspect
}

/// Seconds since the first call.
fn since() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// One place in the title, and what goes there.
#[derive(Clone)]
enum Put {
    /// The call at the first place of the function at the second goes to ours.
    Call(usize, usize, usize),
    /// Code of ours in the place of whole instructions.
    Stub(usize, &'static [u8], Vec<u8>),
    /// Ours in the place of a function, which is kept for ours to call.
    Detour(usize, &'static [u8], usize, &'static AtomicUsize),
}

impl Put {
    /// What the title has there.
    fn expected(&self) -> (usize, Vec<u8>) {
        match self {
            Self::Call(site, target, _) => (*site, call_code(*site, *target).to_vec()),
            Self::Stub(at, code, _) | Self::Detour(at, code, ..) => (*at, code.to_vec()),
        }
    }
}

/// Puts `all` into the title, or nothing if one place is not as expected.
///
/// # Safety
/// As [`install`]. What goes to a place may run there: ours has the signature of the function it
/// stands in for, and code does what the instructions did whose place it takes.
unsafe fn put(base: usize, loader: &Loader, all: Vec<Put>) -> Result<(), String> {
    for place in &all {
        let (at, expected) = place.expected();
        // SAFETY: by contract, in the program.
        let there = unsafe { std::slice::from_raw_parts((base + at) as *const u8, expected.len()) };
        if there != expected {
            return Err(format!("the title's code at +{at:#x} is another"));
        }
    }
    for place in all {
        // SAFETY: by contract; what is there was compared.
        unsafe {
            match place {
                Put::Call(site, target, ours) => {
                    (loader.call_site)(base + site, &call_code(site, target), ours)?;
                }
                Put::Stub(at, code, ours) => {
                    (loader.call_stub)(base + at, code, &go(lasting(&ours)?))?;
                }
                Put::Detour(at, code, ours, original) => {
                    (loader.detour)(base + at, code, ours, original)?;
                }
            }
        }
    }
    Ok(())
}

/// `call target` at `site`.
fn call_code(site: usize, target: usize) -> [u8; 5] {
    let [a, b, c, d] = ((target as i64 - (site as i64 + 5)) as i32).to_le_bytes();
    [0xe8, a, b, c, d]
}

/// Goes on at `to`, from anywhere and with every register as it is: `jmp [rip+0]`, the address.
fn go(to: usize) -> [u8; 14] {
    let mut code = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&(to as u64).to_le_bytes());
    code
}

/// `code` in memory that runs, for good.
fn lasting(code: &[u8]) -> Result<usize, String> {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
    };
    // SAFETY: new memory, as long as what is written there.
    unsafe {
        let how = MEM_RESERVE | MEM_COMMIT;
        let at = VirtualAlloc(std::ptr::null(), code.len(), how, PAGE_READWRITE).cast::<u8>();
        if at.is_null() {
            return Err("no memory for code of ours".into());
        }
        at.copy_from_nonoverlapping(code.as_ptr(), code.len());
        let mut was = 0;
        if VirtualProtect(at.cast(), code.len(), PAGE_EXECUTE_READ, &mut was) == 0 {
            return Err("code of ours cannot be made to run".into());
        }
        Ok(at as usize)
    }
}

/// The title's function at `at` (from its base) as a function pointer of type `F`.
///
/// # Safety
/// [`install`] was called and the function there is of that type.
unsafe fn title<F: Copy>(at: usize) -> F {
    // SAFETY: by contract.
    unsafe { function(base() + at) }
}

/// The function at the address `at` as a function pointer of type `F`.
///
/// # Safety
/// There is a function of that type.
unsafe fn function<F: Copy>(at: usize) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: a function pointer is as large as an address, and by contract this is one.
    unsafe { std::mem::transmute_copy(&at) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_picture_wider_than_16_by_9_gets_any_of_it() {
        for output in [
            (2560, 1080),
            (3440, 1440),
            (3840, 1080),
            (3840, 1600),
            (5120, 2160),
        ] {
            assert!(wide(output), "{output:?}");
        }
        let none = Loader {
            call_site: |_, _, _| unreachable!(),
            call_stub: |_, _, _| unreachable!(),
            detour: |_, _, _, _| unreachable!(),
        };
        for output in [(3840, 2160), (2560, 1440), (1920, 1200), (2560, 1600)] {
            let picture = Picture {
                output,
                interface: output,
                edges: false,
            };
            // SAFETY: nothing is read or changed for such a picture.
            assert!(
                unsafe { install(0, &none, &picture) }.is_empty(),
                "{output:?}"
            );
        }
    }

    #[test]
    #[cfg(windows)]
    fn code_of_ours_runs_and_comes_back() {
        // mov eax, 7; ret
        let at = lasting(&[0xb8, 7, 0, 0, 0, 0xc3]).unwrap();
        let there = lasting(&go(at)).unwrap();
        // SAFETY: the code just made: nothing in, a number out.
        let run: extern "system" fn() -> u32 = unsafe { function(there) };
        assert_eq!(run(), 7);
    }
}
