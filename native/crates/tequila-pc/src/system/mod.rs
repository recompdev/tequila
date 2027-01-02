//! The game's side of the system: what it asked of the console, asked of Windows (docs/PC_SYSTEM.md).
mod absent;
mod ahead;
mod alone;
pub mod census;
mod bars;
pub(crate) mod comfort;
pub(crate) mod ending;
pub(crate) mod event_log;
mod files;
pub(crate) use files::{has_loose_textures, has_modded_ttpf};
mod heap_check;
mod heap_watch;
mod icon;
mod imports;
mod layouts;
pub(crate) mod memory;
mod movies;
pub(crate) mod naps;
mod network;
mod opens;
pub(crate) mod pieces;
pub mod program;
mod quiet;
mod reads;
mod saves;
pub(crate) use saves::last_autosave;
pub mod story_events;
pub(crate) mod pool_size;
pub(crate) mod pools;
mod services;
pub(crate) mod storage;
mod shield;
mod skip;
mod store;
pub(crate) mod streamed;
mod streams;
mod tasks;
mod threads;
mod title;
pub(crate) mod trim;
mod user;
mod warm;
pub(crate) mod window;

use std::ffi::{CStr, c_char};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows::Win32::Foundation::{E_INVALIDARG, S_OK};
use windows::core::HRESULT;

pub use alone::alone;
pub use ending::{after_the_one_before, end};
pub(crate) use ending::{again, ends_with_its_start, gone, lost};
pub(crate) use imports::Ours;
pub(crate) use memory::{Allocate, Free, allocator};
pub use movies::libraries;
pub(crate) use window::first_screens_name;
pub(crate) use larp_core::patience::Patience;
pub(crate) use saves::{roomy, settle as saves_settle};
pub(crate) use skip::skip_films;
pub(crate) use threads::hold_render_threads;
pub use window::Messages;

/// In [`Game::owned`]: whatever the game asks about.
pub const EVERY_ADD_ON: &str = "*";

/// The game as the system knows it.
pub struct Game {
    pub id: u32,
    /// The folder with its files, and the one for what it needs only for a while.
    pub folder: PathBuf,
    pub temporary: PathBuf,
    /// Where textures are kept as they are once unpacked, and how many bytes of them; nothing: they are unpacked each time.
    pub unpacked: Option<(PathBuf, u64)>,
    /// The folders for its saves and for what else it keeps, and how much the latter may hold.
    pub saves: PathBuf,
    pub storage: PathBuf,
    pub storage_bytes: u64,
    /// The machine it takes this one for.
    pub model: &'static str,
    /// The add-ons the player owns, by the store's names, or [`EVERY_ADD_ON`].
    pub owned: Vec<String>,
    /// Where copies of the libraries go that come with the game.
    pub copies: PathBuf,
    /// What else the program asks others for and gets from us: of gamepads and of sound.
    pub answers: Vec<(&'static str, &'static str, usize)>,
    /// Who gets the window's messages for keys and the mouse, and what stops gamepads at the end.
    pub messages: Messages,
    pub stop: fn(),
    /// What the sound has to say in the log every ten seconds.
    pub says: fn() -> String,
    /// How many bytes of the world the game should aim to have in memory; nothing: as many as it wants to.
    pub stream_budget: Option<u64>,
}

static GAME: OnceLock<Game> = OnceLock::new();

/// The machine the game takes this one for (nothing before there is a game).
pub(crate) fn model() -> &'static str {
    GAME.get().map_or("", |game| game.model)
}

/// A window of the game's gets the game's own icon (none before there is a game).
pub(crate) fn iconed(window: windows_sys::Win32::Foundation::HWND) {
    if let Some(game) = GAME.get() {
        icon::dress(window, &game.folder);
    }
}

/// Where the game's program is mapped.
static BASE: AtomicUsize = AtomicUsize::new(0);
fn base() -> usize {
    BASE.load(Relaxed)
}

#[cfg(not(test))]
fn game() -> &'static Game {
    GAME.get().expect("the services are installed with a game")
}
#[cfg(test)]
fn game() -> &'static Game {
    GAME.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("tequila-system-{}", std::process::id()));
        Game {
            id: 0x1234_ABCD,
            folder: folder.join("game"),
            temporary: folder.join("temporary"),
            unpacked: None,
            saves: folder.join("saves"),
            storage: folder.join("storage"),
            storage_bytes: 1000,
            model: "A PC",
            owned: vec!["9ABC".into()],
            copies: folder.join("copies"),
            answers: Vec::new(),
            messages: |_, _, _, _| None,
            stop: || {},
            says: String::new,
            stream_budget: None,
        }
    })
}

/// What the program asks others for and gets from us.
fn ours(base: usize) -> Vec<Ours> {
    let lists = [
        memory::imports(base),
        files::imports(),
        title::imports(),
        window::imports(),
        ending::imports(),
        threads::imports(),
        naps::imports(),
        opens::imports(),
        network::imports(),
        layouts::imports(),
        crate::render::libraries::imports(),
    ];
    lists.concat()
}

/// What the process asks of Windows for as long as it runs. On its first thread, before there is a window.
pub fn process() {
    threads::process();
}

/// Puts ours in the place of the console's, before any code of the game's runs. On the process's first thread, which the game goes on with.
///
/// # Safety
/// `base` is where the program whose BLAKE3 is `hash` is mapped.
pub unsafe fn install(hash: &str, base: usize, game: Game, storage_client: bool) -> Result<(), String> {
    if hash != crate::title::BUILD {
        return Err("the system's side is known for one build of the game, and this is another".into());
    }
    let own = program::own().ok_or("this is not the game's own PC program")?;
    BASE.store(base, Relaxed);
    let card = crate::render::limit::of(crate::render::card_memory());
    let given = crate::render::card_memory_used().map_or(0, |[_, room]| room);
    let wine = crate::panels::f1::base::rig::on_wine() && crate::render::is_nvidia();
    // A manual LARP_STREAM_BUDGET_MB still takes precedence over either automatic policy.
    let target = game.stream_budget.or_else(|| small_card(card, given, wine, reads::enabled("LARP_PC_8GB_STREAM_LIMIT")));
    let asked = streamed::Asked { asked: game.stream_budget, target, card, awaited: reads::into };
    let store = game.unpacked.as_ref().and_then(|(folder, bytes)| {
        let store = store::Store::open(folder, *bytes);
        store.inspect_err(|why| tracing::warn!("files: textures are unpacked each time, for {} cannot be used: {why}", folder.display())).ok()
    });
    reads::install(reading_threads(), store)?;
    let _ = SAYS.set(game.says);
    window::tell(game.messages);
    ending::stops(game.stop);
    ending::install();
    let mut places = imports::places(&own.info, &[ours(base), game.answers.clone()].concat())?;
    places.extend(absent::places(&own.info)?);
    if storage_client {
        // SAFETY: verified, mapped program before publishing imports to mods.
        unsafe { storage::provide(base, &own, &mut places) };
    }
    places.extend(movies::places(&own.info, &game.folder, &game.copies, &[memory::imports(base), threads::imports()].concat())?);
    // SAFETY: the build all of these are for, by its hash.
    unsafe {
        window::watched(base);
        files::install(base, &game.folder, &game.temporary, &game.storage)?;
        streams::install(base)?;
        services::install(base, game, own.story)?;
        memory::install(base)?;
        heap_check::install(base)?;
        heap_watch::install(base)?;
        pool_size::install(base);
        streamed::install(base, asked)?;
        crate::render::read_back::install(base)?;
        imports::fill(base, &places)?;
        let empty = imports::empty(base, &own.info);
        if empty.is_empty() { Ok(()) } else { Err(format!("nobody has what the program asks for: {}", empty.join(", "))) }
    }
}

/// How many threads read the game's files: a quarter of what the processor has, for the game wants most of it.
fn reading_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get() / 4).clamp(2, 6)
}

/// A frame is over: the pool of what is streamed gets as large as it is to be now.
pub(crate) fn pool_frame() {
    streamed::frame();
}

/// The engine aims for so many hundredths of what it streams for a while; none: for all of it again.
pub(crate) fn streamed_part(hundredths: Option<u64>) {
    streamed::part(hundredths);
}

/// Lock-free `[used, budget, cumulative_over_budget_refusals]` from the streamed memory pool.
pub(crate) fn streamed_pressure_sample() -> Option<[u64; 3]> {
    streamed::pressure_sample()
}

/// How much of the world the game should aim for with a card of `bytes`, of which Windows gives it `given` (0: it does not say): with 10 GiB and more what
/// it aims for by itself; with less than 7 a third; between them half, capped at 3,328 MiB (Ememas07/tequila, GPL-3.0-or-later),
/// and never above two thirds of that. `wine`: a card of NVIDIA's under Wine, whose driver there ends the game when it maps too much: a third of any,
/// 3,000 MiB at the most. (From Tequila's `crates/larp-gpu/src/pager.rs`, GPL-3.0-or-later.)
/// LARP_PC_8GB_STREAM_LIMIT=0 restores the previous automatic 4,000 MiB cap.
fn small_card(bytes: u64, given: u64, wine: bool, reduced: bool) -> Option<u64> {
    const MIB: u64 = 1 << 20;
    let there = if given == 0 { bytes } else { given.min(bytes) };
    let third = there / 3;
    let target = match bytes >> 30 {
        _ if bytes == 0 => return None,
        _ if wine => third.min(3000 * MIB),
        10.. => return None,
        ..7 => third,
        _ if given == 0 => third,
        _ if reduced => (there / 2).min(3328 * MIB).max((2400 * MIB).min(given / 2)).min(given - given.div_ceil(3)),
        _ => (there * 3 / 5).min(4000 * MIB).max((2880 * MIB).min(given / 2)).min(given - given.div_ceil(3)),
    };
    Some(target & !0xFFFF)
}

/// How the game's memory stands, for the log; nothing if it is not ours.
pub(crate) fn line() -> Option<String> {
    let trap = heap_check::line().or_else(heap_watch::line).map_or_else(String::new, |trap| format!("; {trap}"));
    (base() != 0).then(|| format!("system: {}; {}; {}{trap}", streamed::line(), reads::line(), memory::line()))
}

static SAYS: OnceLock<fn() -> String> = OnceLock::new();

/// What the rest of the system has to say there.
pub(crate) fn others() -> Option<String> {
    SAYS.get().map(|says| says())
}

/// The caller's place for an answer, if it gave one.
fn put<T>(out: *mut T, value: T) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the game's place for a value of this type.
    unsafe { out.write(value) };
    S_OK
}

/// A text with its end into `size` bytes; `used` hears how many it took.
fn put_text(text: &str, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    const TOO_SMALL: HRESULT = HRESULT(0x8007_007A_u32 as i32);
    if buffer.is_null() || size <= text.len() {
        return TOO_SMALL;
    }
    // SAFETY: the game's room, which holds this.
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        buffer.add(text.len()).write(0);
    }
    if !used.is_null() {
        let _ = put(used, text.len() + 1);
    }
    S_OK
}

/// A text of the game's, if it gave one.
fn text(at: *const c_char) -> Option<String> {
    // SAFETY: nothing, or a text with an end.
    (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_string_lossy().into_owned())
}

/// The number of a registration for something that never happens here.
fn registration() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

#[cfg(test)]
mod tests {
    use super::small_card;

    /// The figures of Tequila's own test for it (`crates/larp-gpu/src/pager.rs`).
    #[test]
    fn a_small_card_aims_for_less_of_the_world() {
        const MIB: u64 = 1 << 20;
        const GIB: u64 = 1 << 30;
        let some = |bytes: u64| Some(bytes & !0xFFFF);
        assert_eq!(small_card(8 * GIB, 8 * GIB, false, false), some(4000 * MIB));
        assert_eq!(small_card(8 * GIB, 6 * GIB, false, false), some(6 * GIB * 3 / 5));
        let small_card = |bytes, given, wine| small_card(bytes, given, wine, true);
        assert_eq!([small_card(0, 8 * GIB, false), small_card(10 * GIB, 10 * GIB, false), small_card(16 * GIB, 4 * GIB, false)], [None; 3]);
        assert_eq!([small_card(6 * GIB, 6 * GIB, false), small_card(6 * GIB, 4 * GIB, false)], [some(2 * GIB), some(4 * GIB / 3)]);
        assert_eq!([small_card(8 * GIB, 8 * GIB, false), small_card(9 * GIB, 9 * GIB, false)], [some(3328 * MIB); 2]);
        assert_eq!([small_card(8 * GIB, 6 * GIB, false), small_card(8 * GIB, 4 * GIB, false)], [some(6 * GIB / 2), some(4 * GIB / 2)]);
        assert!(small_card(8 * GIB, 6767 * MIB, false).unwrap() < 3977 * MIB, "must stay below Series S native pool on 8 GB cards");
        for given in (1..=8 * 4).map(|n| n * GIB / 4) {
            let target = small_card(8 * GIB, given, false).unwrap();
            assert!(target <= given - given / 3 && target >= (given / 3) & !0xFFFF, "{given:#x}: {target:#x}");
        }
        assert_eq!(small_card(8 * GIB, 0, false), some(8 * GIB / 3), "Windows does not say");
        assert_eq!([small_card(12 * GIB, 10302 * MIB, true), small_card(24 * GIB, 22 * GIB, true)], [some(3000 * MIB); 2]);
        assert_eq!(small_card(8 * GIB, 7 * GIB, true), some(7 * GIB / 3));
    }
}
