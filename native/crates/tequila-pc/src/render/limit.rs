//! How much of the card's memory the game may take, and what goes beside it when that is not enough (`docs/PC_RENDER.md`, "A limit for the card's
//! memory").
//!
//! Windows says what it gives us of the card. The player may want the game to stay under less ([`set_most`]). And with [`set_beside`] the textures of the
//! files go into ordinary memory where the card would come nearer than a tenth to that: the card reads them there over the bus, which is slow, but
//! what it draws into and its structures for rays keep their places. (Without it Windows chooses what goes, and brings it back late.)
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::card::governor;

/// Bytes the player lets the game have (0: what Windows gives).
static MOST: AtomicU64 = AtomicU64::new(0);
static BESIDE: AtomicBool = AtomicBool::new(false);
/// So much stays free under the limit at the least.
const FREE: u64 = 512 << 20;
/// So much of the PC's memory, and of what Windows can promise of it, is left to others.
const OTHERS: u64 = 2 << 30;
/// With less than this free a card of more than 10 GiB counts as tight ([`Pressure::sample`]). The streaming target
/// (`pressure::target_for`) never keeps more than this free, so it does not act before this does: tight from
/// `used > room - ROOMY_HEADROOM`, thinning and eviction from `used > room - margin`, with `margin <= ROOMY_HEADROOM`.
pub(super) const ROOMY_HEADROOM: u64 = 1 << 30;

/// Published by the files worker from its local DXGI sample, after the player's cap. The other allocators need no driver call or lock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Pressure {
    Normal,
    Small,
    Tight,
}

const SMALL: u64 = 10 << 30;
static PRESSURE: AtomicU8 = AtomicU8::new(Pressure::Normal as u8);
/// Whether a small card has room for the engine's buffers though it counts as short, as of the last frame.
static ROOM_LEFT: AtomicBool = AtomicBool::new(false);

/// How far what is left of the card's memory fell within a few seconds, at the most lately: by what the game took, and by what Windows took back of what
/// it gives (on an RTX 3070 that alone is 100 to 340 MiB from one look to the next). So much has to be left when a buffer's heap is to stay on the card:
/// what is put there cannot be taken away again, and trimming needs those seconds to make room. A number of the card's own, measured, in place of one
/// that fits one card: calm memory keeps its buffers until the card is nearly full, restless memory lets them go earlier.
pub(super) struct Falls {
    /// What was left (below nought: what is over), of the last [`Falls::WITHIN`].
    left: VecDeque<(Instant, i64)>,
    /// How far it had fallen at each look, of the last [`Falls::KEPT`].
    fell: VecDeque<(Instant, u64)>,
}

impl Falls {
    /// As long as what is kept with nothing in it stays ([`super::card::is_done_with`]): after that, trimming has given back what it can.
    pub(super) const WITHIN: Duration = Duration::from_secs(5);
    const KEPT: Duration = Duration::from_secs(60);
    /// In-world looks needed after loading settles before leaving [`Falls::MOST`].
    const WARM: Duration = Duration::from_secs(15);
    /// Looks nearer to each other than this count as one.
    const APART: Duration = Duration::from_millis(100);
    /// Not less than one DXGI budget swing after a calm minute, and not more than where the card counts as short.
    pub(super) const LEAST: u64 = 384 << 20;
    pub(super) const MOST: u64 = 768 << 20;

    pub(super) const fn new() -> Self {
        Self { left: VecDeque::new(), fell: VecDeque::new() }
    }

    /// Ignores the gigabyte drops of loading so they do not pin [`Falls::MOST`] for a minute in play.
    pub(super) fn observe(&mut self, now: Instant, left: i64, settled: bool) -> u64 {
        if !settled {
            self.left.clear();
            self.fell.clear();
            return Self::MOST;
        }
        self.look(now, left)
    }

    /// So much is left now (negative when over the limit). How much has to be.
    pub(super) fn look(&mut self, now: Instant, left: i64) -> u64 {
        match self.left.back_mut() {
            Some((at, most)) if now.saturating_duration_since(*at) < Self::APART => *most = (*most).max(left),
            _ => self.left.push_back((now, left)),
        }
        while self.left.front().is_some_and(|&(at, _)| now.saturating_duration_since(at) > Self::WITHIN) {
            self.left.pop_front();
        }
        let most = self.left.iter().map(|&(_, most)| most).max().unwrap_or(left);
        let fell = u64::try_from(i128::from(most) - i128::from(left)).unwrap_or(0);
        match self.fell.back_mut() {
            Some((at, most)) if now.saturating_duration_since(*at) < Self::APART => *most = (*most).max(fell),
            _ => self.fell.push_back((now, fell)),
        }
        while self.fell.front().is_some_and(|&(at, _)| now.saturating_duration_since(at) > Self::KEPT) {
            self.fell.pop_front();
        }
        self.margin()
    }

    /// Before [`Falls::WARM`] of settled looks is there, the most: a game that loads takes gigabytes in seconds.
    fn margin(&self) -> u64 {
        let enough = self.fell.front().zip(self.fell.back()).is_some_and(|(first, last)| last.0.saturating_duration_since(first.0) >= Self::WARM);
        if !enough {
            return Self::MOST;
        }
        self.fell.iter().map(|&(_, fell)| fell).max().unwrap_or(Self::MOST).clamp(Self::LEAST, Self::MOST)
    }
}

/// Use the effective budget, including a player's cap. Zero means DXGI has no sample.
pub(super) fn tuned(room: u64) -> bool {
    (1..=(8 << 30)).contains(&room) && trims().tune_8gb
}

/// Cards of 4 GB by what they say they have (e.g. RTX 3050 4 GB, GTX 1650, RX 6500 XT).
const FOUR_ROOM: u64 = 3584 << 20;
const FOUR_CARDS: std::ops::RangeInclusive<u64> = 3584 << 20..=4608 << 20;
const FOUR_LEAST: u64 = 3200 << 20;

/// What Windows gives the game of a card of 6 GB is 768 MiB less than the card has: 5,152 of an RTX 4050's 5,920 MiB. The game needs 5.0 to 5.6 GiB
/// there, so with the usual margins below that figure its memory was short all the time. v0.7.2 went on to 5.6 GiB by itself, and its long frames became
/// many only from 5.75 GiB on. So such a card counts as one with 5.5 GiB, while Windows gives it what is usual and puts nothing of ours away.
/// `LARP_PC_VRAM_6GB_OPT=0`: what Windows says, with the usual margins.
const SIX_ROOM: u64 = 5632 << 20;
/// Cards of 6 GB by what they say they have. (Something stays for the desktop beside [`SIX_ROOM`].)
const SIX_CARDS: std::ops::RangeInclusive<u64> = 5888 << 20..=6400 << 20;
/// With less than this from Windows others want the card, too.
const SIX_LEAST: u64 = 5 << 30;
/// After Windows put some of ours away its own figure holds for so many milliseconds more.
const SIX_AWAY_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tier {
    Other,
    Six,
    Four,
}

#[cfg(test)]
thread_local! {
    /// The card a test is about, in place of the one of this PC (which is looked at only when the renderer starts).
    static TESTED: std::cell::Cell<Option<Tier>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` as on a card of 6 GB that has nothing of ours lying outside.
#[cfg(test)]
pub(super) fn on_six<T>(f: impl FnOnce() -> T) -> T {
    let before = TESTED.replace(Some(Tier::Six));
    let done = f();
    TESTED.set(before);
    done
}

/// Whether nothing of ours lies outside the card (`outside` bytes do), nor did a while ago.
fn calm(outside: u64, now: u64, until: &AtomicU64) -> bool {
    if outside >= super::strayed::WORTH_A_WORD {
        until.store(now + SIX_AWAY_MS, Relaxed);
        return false;
    }
    now >= until.load(Relaxed)
}

/// Whether the renderer's card is a calm 4 GB or 6 GB card with its own budget tier. (Under Wine nobody says what was put away.)
fn tier() -> Tier {
    #[cfg(test)]
    if let Some(tier) = TESTED.get() {
        return tier;
    }
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    static WINE: OnceLock<bool> = OnceLock::new();
    static UNTIL: AtomicU64 = AtomicU64::new(0);
    let Some(card) = super::card::get() else { return Tier::Other };
    let candidate = if SIX_CARDS.contains(&card.memory) && trims().tune_6gb {
        Tier::Six
    } else if FOUR_CARDS.contains(&card.memory) && trims().tune_4gb {
        Tier::Four
    } else {
        return Tier::Other;
    };
    if !*WINE.get_or_init(crate::panels::f1::base::rig::on_wine)
        && calm(super::strayed::known(), BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64, &UNTIL)
    {
        candidate
    } else {
        Tier::Other
    }
}

/// Of `bytes` that Windows gives, what counts as the whole on a 4 GB or 6 GB card (`tier`), and on any other.
fn raised(bytes: u64, tier: Tier) -> u64 {
    match tier {
        Tier::Six if bytes >= SIX_LEAST => bytes.max(SIX_ROOM),
        Tier::Four if bytes >= FOUR_LEAST => bytes.max(FOUR_ROOM),
        _ => bytes,
    }
}

/// On Windows 11 WDDM, clicking a window on another monitor slashes an unfocused 8 GB discrete card's reported DXGI budget from ~7.1-7.25 GiB down
/// to ~6.3 GiB (~78% non-foreground quota) even when >7 GiB of physical VRAM is free and Windows has evicted 0 MiB (`strayed::known() < WORTH_A_WORD`).
/// While no memory of ours lies outside the card and no allocation was refused, keep the settled foreground floor (`7,063 MiB`) so `space.rs` never
/// panic-spills local heaps over PCIe on multi-monitor setups (strictly skipped on UMA / integrated GPUs). `LARP_PC_VRAM_8GB_OPT=0`: go strictly by
/// what Windows reports when unfocused.
const EIGHT_ROOM: u64 = 7063 << 20;
const EIGHT_CARDS: std::ops::RangeInclusive<u64> = 7680 << 20..=8704 << 20;
const EIGHT_LEAST: u64 = 5888 << 20;

fn eligible_8gb(memory: u64, uma: bool, refused: bool, is_calm: bool) -> bool {
    !uma && !refused && is_calm && EIGHT_CARDS.contains(&memory)
}

fn eight() -> bool {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    static WINE: OnceLock<bool> = OnceLock::new();
    static UMA: OnceLock<bool> = OnceLock::new();
    static UNTIL: AtomicU64 = AtomicU64::new(0);
    let Some(card) = super::card::get() else { return false };
    if !EIGHT_CARDS.contains(&card.memory) || !trims().tune_8gb || !trims().unfocused_8gb {
        return false;
    }
    if *WINE.get_or_init(crate::panels::f1::base::rig::on_wine) || *UMA.get_or_init(super::card::is_uma) {
        return false;
    }
    let is_calm = calm(super::strayed::known(), BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64, &UNTIL);
    eligible_8gb(card.memory, false, super::card::refused(), is_calm)
}

fn raised_8gb(bytes: u64, eight: bool) -> u64 {
    if eight && bytes >= EIGHT_LEAST { bytes.max(EIGHT_ROOM) } else { bytes }
}

/// So much of `room` is left free, or memory is short; with generated pictures more, for caches only.
pub(super) fn margin(room: u64, fg: bool) -> u64 {
    let active = match tier() {
        Tier::Six if (SIX_LEAST..=SIX_ROOM).contains(&room) => Tier::Six,
        Tier::Four if (FOUR_LEAST..=FOUR_ROOM).contains(&room) => Tier::Four,
        _ => Tier::Other,
    };
    margin_of(fg, active)
}

/// (On a card of 4 GB it is short from 3.125 GiB on; on 6 GB from 5 GiB on, just below what Windows gives.)
fn margin_of(fg: bool, tier: Tier) -> u64 {
    match (tier, fg) {
        (Tier::Four, false) => 384 << 20,
        (Tier::Four, true) | (Tier::Six, false) => 512 << 20,
        (Tier::Six, true) | (Tier::Other, false) => 768 << 20,
        (Tier::Other, true) => 1024 << 20,
    }
}

/// What a measured margin ([`Falls`]) never goes below for `room`. On a card of 4 GB or 6 GB it matches the tier's floor
/// so the game stays below what Windows grants.
fn least_left_for(room: u64, active: Tier) -> u64 {
    match active {
        Tier::Four if room <= FOUR_ROOM => margin_of(false, Tier::Four),
        Tier::Six if room <= SIX_ROOM => margin_of(false, Tier::Six),
        _ => Falls::LEAST,
    }
}

pub(super) fn least_left(room: u64) -> u64 {
    least_left_for(room, tier())
}

/// `LARP_PC_SPACE_SPILL_UNDER_MB`: buffers go beside a small card with less than so many MiB left, whatever its memory does.
pub(super) fn spill_under(value: Option<&str>) -> Option<u64> {
    value.and_then(|v| v.trim().parse::<u64>().ok()).and_then(|mb| mb.checked_mul(1 << 20))
}

/// When the engine last began to make all its pictures anew for another upscaler, with ANR before or after it.
static REMAKES: Mutex<Option<Instant>> = Mutex::new(None);
/// So long new buffers stay on a small card then while this much is left. The old pictures and what made them are still there, so the card looks full for a
/// moment, and 320 MiB of buffers came to lie beside it for the rest of the run: 7 frames a second in place of 20 on an RTX 3070 Ti of 8 GB.
const REMAKING: Duration = Duration::from_secs(10);
pub(super) const REMAKING_LEAST: u64 = 64 << 20;

pub(super) fn remakes() {
    *REMAKES.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

pub(super) fn remaking() -> bool {
    REMAKES.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|since| since.elapsed() < REMAKING)
}

/// Once a frame: see [`copies_full`].
pub(super) fn publish_room_left(left: bool) {
    ROOM_LEFT.store(left, Relaxed);
}

/// Whether copy destinations are no longer made ahead: the card is short, and is no small one that still has room for the engine's buffers. (Else the
/// recording threads would make them, for 2 MiB.)
pub(super) fn copies_full() -> bool {
    super::card::refused() || super::card::short() && !ROOM_LEFT.load(Relaxed)
}

/// Include physical headroom in burst checks and the tuned unused-mip reserve.
/// Never cut the budget itself: LocalRoom and live effects also use it.
pub(super) fn headroom(room: u64, fg: bool) -> u64 {
    usual_headroom(room, fg).max(room.saturating_sub(governor::burst_target()))
}

fn usual_headroom(room: u64, fg: bool) -> u64 {
    if tuned(room) {
        margin(room, fg)
    } else if room <= SMALL {
        1536 << 20
    } else {
        ROOMY_HEADROOM
    }
}

impl Pressure {
    /// Keep the worker's DXGI latch separate from the governor's hysteresis.
    pub(super) fn sample(room: u64, used: u64, was_short: bool, fg: bool) -> (Self, bool) {
        Self::with_cache(room, used, was_short, fg, governor::cache_target(), governor::tight())
    }

    fn with_cache(room: u64, used: u64, was_short: bool, fg: bool, target: u64, tight: bool) -> (Self, bool) {
        let tuned = tuned(room);
        let short = super::card::trim_short(was_short, used, room, fg, tuned || super::card::adaptive_trim());
        let dxgi = if tuned { short } else { room.saturating_sub(used) < usual_headroom(room, fg) };
        let pressure = if room == 0 {
            Self::Normal
        } else if dxgi || tight || used > target {
            Self::Tight
        } else if room <= SMALL {
            Self::Small
        } else {
            Self::Normal
        };
        (pressure, short)
    }

    /// What it would be if nothing were scarce.
    pub(super) fn at_ease(room: u64) -> Self {
        if room <= SMALL { Self::Small } else { Self::Normal }
    }

    pub(super) fn publish(self) {
        PRESSURE.store(self as u8, Relaxed);
    }
}

pub(super) fn pressure() -> Pressure {
    match PRESSURE.load(Relaxed) {
        // Wake the worker's short trim interval even before its next DXGI poll.
        _ if super::card::short() || governor::tight() || super::flush::tight() => Pressure::Tight,
        p if p == Pressure::Tight as u8 => Pressure::Tight,
        p if p == Pressure::Small as u8 => Pressure::Small,
        _ => Pressure::Normal,
    }
}

pub(super) struct Trims {
    pub tune_4gb: bool,
    pub tune_6gb: bool,
    pub tune_8gb: bool,
    pub unfocused_8gb: bool,
    pub cache: bool,
    pub burst: bool,
    pub heaps: bool,
    pub compact: bool,
    pub space: bool,
    pub targets: bool,
}

pub(super) fn trims() -> &'static Trims {
    static TRIMS: OnceLock<Trims> = OnceLock::new();
    TRIMS.get_or_init(|| {
        let on = |name| !std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        Trims {
            tune_4gb: on("LARP_PC_VRAM_4GB_OPT"),
            tune_6gb: on("LARP_PC_VRAM_6GB_OPT"),
            tune_8gb: on("LARP_PC_8GB_TUNE"),
            unfocused_8gb: on("LARP_PC_VRAM_8GB_OPT"),
            cache: on("LARP_PC_VRAM_CACHE"),
            burst: on("LARP_PC_VRAM_BURST"),
            heaps: on("LARP_PC_VRAM_HEAPS"),
            compact: on("LARP_PC_VRAM_COMPACT"),
            space: on("LARP_PC_VRAM_SPACE"),
            targets: on("LARP_PC_VRAM_TARGETS"),
        }
    })
}

// ---- What saves memory of a card of 6 to 12 GB and is not to be seen ------------------------------------------------------------------------
//
// From Xiaohu (`larpxiaohu/xiaohu-launcher` v4.2.3 to v4.3.0, GPL-3.0-or-later): `render/limit.rs` (`CARD_SET`), `render/card.rs` (`VRAM_RESERVE`) and
// `panels/f1/base/begin.rs` (`FULL_CARD`, `SMALL_ONES`, `EIGHT_GB_PACK_VARS`). Its `CARD_LINE` and `VRAM_PRESSURE` are in no list here: both take
// detail from textures. What it calls `VRAM_HEADROOM`, `KEPT_BY_ROOM` and `FG_SPARE_BACK` Native has for every card already: [`headroom`] with
// `super::pressure`, `LARP_PC_KEPT_BY_ROOM`, and the idle copies of `super::screen`.

/// `LARP_PC_VRAM_PACK`: all of it in one word. Without one it is on by itself on NVIDIA's cards sold with 12 GB or less, by [`parts_for`]. `=1`: all of
/// it on any card. `=0`: none. What a part's own switch says goes before it, so each can be left out, or had alone.
const PACK: &str = "LARP_PC_VRAM_PACK";
pub(super) const FREE_DEAD: &str = "LARP_PC_FREE_DEAD_TARGETS";
pub(super) const BY_PAGES: &str = "LARP_PC_DEAD_BY_PAGES";
pub(super) const PROACTIVE: &str = "LARP_PC_FREE_DEAD_PROACTIVE";
pub(super) const LAZY_UAV: &str = "LARP_PC_LAZY_UAV_BIRTH";
pub(super) const TIGHT_HEAPS: &str = "LARP_PC_SPACE_TIGHT_HEAPS";
pub(super) const LAZY_COPIES: &str = "LARP_PC_LAZY_COPIES";
pub(super) const SMALL_ROOMS: &str = "LARP_PC_FIXED_ROOM_SMALL";
const RESERVE: &str = "LARP_PC_VRAM_RESERVE";

/// Cards sold with 8 GB and less show less than this, and those with 12 GB less than the other.
const EIGHT_BELOW: u64 = 9 << 30;
const TWELVE_BELOW: u64 = 25 << 29;
const EIGHT: &[&str] = &[SMALL_ROOMS, FREE_DEAD, BY_PAGES, PROACTIVE, LAZY_UAV, TIGHT_HEAPS, LAZY_COPIES, RESERVE];
/// (The rooms set aside for good are some ten MiB: too little to matter there.)
const TWELVE: &[&str] = &[FREE_DEAD, BY_PAGES, PROACTIVE, LAZY_UAV, TIGHT_HEAPS, LAZY_COPIES, RESERVE];

/// The parts for a card of `vendor`, or a limit of the player's, with so many bytes (0: nobody knows). `said`: what [`PACK`] says, if anything.
fn parts_for(said: Option<bool>, vendor: u32, bytes: u64) -> &'static [&'static str] {
    match said {
        Some(true) => EIGHT,
        Some(false) => &[],
        // (Nobody has tried it on other makers' cards.)
        None if vendor != super::driver_profile::NVIDIA || bytes == 0 => &[],
        None if bytes < EIGHT_BELOW => EIGHT,
        None if bytes < TWELVE_BELOW => TWELVE,
        None => &[],
    }
}

/// What a switch says, if it says anything.
fn own_word(switch: &str) -> Option<bool> {
    std::env::var_os(switch).is_some_and(|v| !v.is_empty()).then(|| larp_core::switch::on(switch))
}

fn decided(own: Option<bool>, switch: &str, parts: &[&str]) -> bool {
    own.unwrap_or_else(|| parts.contains(&switch))
}

/// Whether the part with this switch is on: as its own switch says; without a word of its own, where it is one of [`PACK`]'s.
pub(super) fn in_pack(switch: &str) -> bool {
    decided(own_word(switch), switch, pack())
}

fn pack() -> &'static [&'static str] {
    static PARTS: OnceLock<&[&str]> = OnceLock::new();
    if let Some(parts) = PARTS.get() {
        return parts;
    }
    let (said, card) = (own_word(PACK), super::card::get());
    if said.is_none() && card.is_none() {
        // (Too early to say. Asked again later.)
        return &[];
    }
    PARTS.get_or_init(|| {
        let (vendor, bytes) = card.map_or((0, 0), |card| (card.vendor, capped(card.memory)));
        let parts = parts_for(said, vendor, bytes);
        if !parts.is_empty() {
            let names: Vec<&str> = parts.iter().map(|name| name.trim_start_matches("LARP_PC_")).collect();
            tracing::info!("PC renderer: what saves the card's memory unseen is on, on {} MiB ({PACK}=0: not): {}", bytes >> 20, names.join(", "));
        }
        parts
    })
}

/// How much of a card's memory Windows is asked to keep for us: what it offers, and no more than we may have. Nothing on larger cards.
fn to_reserve(budget: u64, offered: u64, most: u64) -> u64 {
    if (2 << 30..TWELVE_BELOW).contains(&budget) { offered.min(most) } else { 0 }
}

/// `LARP_PC_VRAM_RESERVE=1`: Windows is told once how much of the card we need, so that it takes from other programs first when there is not enough for
/// all. Nothing of ours is larger for it.
pub(super) fn reserve() {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory4};
    let Some(card) = super::card::get().filter(|_| in_pack(RESERVE)) else { return };
    // SAFETY: plain creations and questions, and the answer goes into a structure of ours.
    let done = unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).and_then(|all| all.EnumAdapterByLuid::<IDXGIAdapter3>(card.device.GetAdapterLuid())).and_then(|adapter| {
            let mut said = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut said)?;
            let bytes = to_reserve(said.Budget, said.AvailableForReservation, capped(said.Budget));
            if bytes != 0 {
                adapter.SetVideoMemoryReservation(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, bytes)?;
            }
            Ok(bytes)
        })
    };
    match done {
        Ok(0) => {}
        Ok(bytes) => tracing::info!("PC renderer: Windows keeps {} MiB of the card for the game first ({RESERVE}=0: not asked)", bytes >> 20),
        Err(why) => tracing::info!(%why, "PC renderer: Windows keeps nothing of the card for the game"),
    }
}

/// The game is to stay under so many MiB of the card's memory; none: under what Windows gives it. Counts at once.
pub(crate) fn set_most(mib: Option<u64>) {
    let bytes = mib.unwrap_or(0) << 20;
    if MOST.swap(bytes, Relaxed) != bytes {
        tracing::info!("PC renderer: the card's memory: {}", mib.map_or("as much as Windows gives".into(), |mib| format!("{mib} MiB at the most")));
    }
}

/// Textures of the files go into ordinary memory when the card's comes near its limit. Counts at once.
pub(crate) fn set_beside(on: bool) {
    if BESIDE.swap(on, Relaxed) != on {
        tracing::info!("PC renderer: textures go beside the card when its memory comes near the limit: {}", if on { "yes" } else { "no" });
    }
}

pub(crate) fn beside() -> bool {
    BESIDE.load(Relaxed)
}

/// Bytes that something of ours is about to take in one piece, and is to find free ([`ask`]).
static ASKED: AtomicU64 = AtomicU64::new(0);

/// So much is to become free soon, on top of the usual (0: no more). Whoever fills the card leaves it alone, and textures nobody shows make room.
pub(super) fn ask(bytes: u64) {
    ASKED.store(bytes, Relaxed);
}

/// What is asked for now, for those to whom a card that is to make room is not a full one ([`super::pressure`]).
pub(super) fn asked() -> u64 {
    ASKED.load(Relaxed)
}

/// Of so many bytes that there are, those the game may have now: [`whole`], less what is asked for.
pub(crate) fn of(bytes: u64) -> u64 {
    whole(bytes).saturating_sub(ASKED.load(Relaxed))
}

/// Of so many bytes that there are, those the game may have.
pub(super) fn whole(bytes: u64) -> u64 {
    let active = tier();
    let whole = raised(bytes, active);
    if whole > bytes {
        static SAID: Once = Once::new();
        SAID.call_once(|| {
            let (gb, opt) = match active {
                Tier::Four => (4, "LARP_PC_VRAM_4GB_OPT"),
                _ => (6, "LARP_PC_VRAM_6GB_OPT"),
            };
            tracing::info!("PC renderer: a card of {gb} GB: Windows gives {} MiB, the game goes by {} ({opt}=0: by what Windows gives)", bytes >> 20, whole >> 20);
        });
    }
    let whole8 = raised_8gb(whole, eight());
    if whole8 > whole {
        static SAID8: Once = Once::new();
        SAID8.call_once(|| {
            tracing::info!(
                "PC renderer: a card of 8 GB: Windows gives {} MiB while unfocused, the game goes by {} while 0 MiB is evicted (LARP_PC_VRAM_8GB_OPT=0: by what Windows gives)",
                whole >> 20,
                whole8 >> 20,
            );
        });
    }
    capped(whole8)
}

fn capped(bytes: u64) -> u64 {
    match MOST.load(Relaxed) {
        0 => bytes,
        most => bytes.min(most),
    }
}

/// What is left until textures go beside the card (below nought: what is over), with `used` bytes of a limit of `room`.
pub(super) fn left([used, room]: [u64; 2]) -> i64 {
    spill_at(room) as i64 - used as i64
}

fn spill_at(room: u64) -> u64 {
    static MIB: OnceLock<u64> = OnceLock::new();
    let mib = *MIB.get_or_init(|| std::env::var("LARP_PC_SPILL_FREE_MB").ok().and_then(|v| v.trim().parse().ok()).filter(|v| *v <= 4096).unwrap_or(0));
    room.saturating_sub(spill_free(room, mib))
}

/// What of a limit of `room` stays free of the files' textures: `mib` (`LARP_PC_SPILL_FREE_MB`), or by itself (0) a tenth, and [`FREE`] at the least.
fn spill_free(room: u64, mib: u64) -> u64 {
    if mib > 0 { mib << 20 } else { (room / 10).max(FREE) }
}

/// Show a separate target only when a cap or the texture placement policy sets one.
pub(super) fn target(budget: u64, room: u64, spill: bool) -> Option<u64> {
    if spill { Some(spill_at(room)) } else { (room < budget).then_some(room) }
}

/// Memory of the PC's own that only the card uses.
pub(super) fn ordinary() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    }
}

/// How much of the PC's memory is left, and of what Windows can promise of it: the less of both.
pub(crate) fn ordinary_left() -> Option<u64> {
    // SAFETY: a plain question with a structure that says how large it is.
    let said = unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut all) != 0).then_some(all)
    };
    said.map(|all| all.ullAvailPhys.min(all.ullAvailPageFile))
}

/// Whether the PC has so many bytes of its memory for the card, with enough left for everybody else.
pub(super) fn ordinary_has(bytes: u64) -> bool {
    ordinary_left().is_some_and(|left| left >= bytes + OTHERS)
}

/// A mapped system heap consumes both Windows commit and the adapter's non-local budget.
/// Only ask on the slow path for a new heap. An unknown budget is no reason to risk paging.
pub(super) fn room_for_tiles(bytes: u64) -> bool {
    ordinary_has(bytes) && super::card::groups().is_some_and(|[_, non_local]| fits_beside(non_local, bytes))
}

fn fits_beside([budget, used]: [u64; 2], bytes: u64) -> bool {
    budget.saturating_sub(used).saturating_sub(FREE) >= bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_seen_is_chosen_by_the_size_of_the_card() {
        const NVIDIA: u32 = super::super::driver_profile::NVIDIA;
        let parts = |said, vendor, mib: u64| parts_for(said, vendor, mib << 20);
        // Cards of 6 and 8 GB; of 10 and 12; of 16 and 24, and nobody knows.
        assert!([5_920, 7_891, 8_192].iter().all(|&mib| parts(None, NVIDIA, mib) == EIGHT));
        assert!([10_053, 11_995, 12_288].iter().all(|&mib| parts(None, NVIDIA, mib) == TWELVE));
        assert!([16_048, 24_576, 0].iter().all(|&mib| parts(None, NVIDIA, mib).is_empty()));
        // Other makers' by a word alone, as larger ones.
        assert!(parts(None, 0x1002, 8_192).is_empty() && parts(None, 0x8086, 8_192).is_empty());
        assert!(parts(Some(true), 0x1002, 8_192) == EIGHT && parts(Some(true), NVIDIA, 16_048) == EIGHT);
        assert!([5_920, 8_192, 12_288].iter().all(|&mib| parts(Some(false), NVIDIA, mib).is_empty()));
    }

    #[test]
    fn nothing_of_it_takes_detail_from_textures() {
        assert!(TWELVE.iter().all(|part| EIGHT.contains(part)) && EIGHT.iter().filter(|part| !TWELVE.contains(part)).eq([&SMALL_ROOMS]));
        for seen in ["CARD_LINE", "VRAM_PRESSURE", "TARGET_ALIASING", "TEXTURE_STEP"] {
            assert!(!EIGHT.iter().any(|part| part.contains(seen)), "{seen}");
        }
        for small_one in [PROACTIVE, LAZY_UAV, TIGHT_HEAPS, LAZY_COPIES] {
            assert!(EIGHT.contains(&small_one) && TWELVE.contains(&small_one), "{small_one}");
        }
    }

    #[test]
    fn a_parts_own_switch_goes_before_the_pack() {
        for &part in EIGHT {
            assert!(decided(None, part, EIGHT) && !decided(None, part, &[]), "{part}");
            assert!(!decided(Some(false), part, EIGHT) && decided(Some(true), part, &[]), "{part}");
        }
        assert!(!in_pack("LARP_PC_TEST_NOBODY_SETS_THIS"));
    }

    #[test]
    fn windows_keeps_no_more_than_it_offers_and_we_may_have() {
        const MIB: u64 = 1 << 20;
        let of = |budget: u64, offered: u64, most: u64| to_reserve(budget * MIB, offered * MIB, most * MIB) / MIB;
        assert_eq!(of(7_073, 3_900, 7_073), 3_900);
        assert_eq!(of(7_073, 3_900, 3_000), 3_000, "the player's limit");
        assert_eq!([of(1_500, 900, 1_500), of(15_200, 7_900, 15_200), of(0, 0, 0)], [0; 3]);
    }

    #[test]
    fn the_margin_is_how_far_the_card_s_memory_fell_within_seconds_lately() {
        const MIB: i64 = 1 << 20;
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut falls = Falls::new();
        // Loading drops gigabytes; once the world settles, those falls must not linger for a minute.
        assert_eq!(falls.observe(at(0), 5300 * MIB, false), Falls::MOST);
        assert_eq!(falls.observe(at(4_000), 1300 * MIB, false), Falls::MOST);
        assert!(falls.left.is_empty() && falls.fell.is_empty());
        // Until 15 s of settled looks is there: the most.
        assert_eq!(falls.observe(at(10_000), 900 * MIB, true), Falls::MOST);
        assert_eq!(falls.observe(at(20_000), 900 * MIB, true), Falls::MOST);
        // Calm memory stops at the floor (384 MiB), never decaying to 64 MiB.
        for s in 21..=40 {
            assert_eq!(falls.observe(at(s * 1000), 900 * MIB, true) == Falls::LEAST, s >= 25, "{s}");
        }
        // It falls by 450 MiB within two seconds: that much has to be left from now on, for a minute.
        assert_eq!(falls.look(at(41_000), 675 * MIB), Falls::LEAST);
        assert_eq!(falls.look(at(42_000), 450 * MIB), 450 << 20);
        // A slow fall is none: 100 MiB every six seconds is never more than that in five.
        for (n, s) in (48..=90).step_by(6).enumerate() {
            assert_eq!(falls.look(at(s * 1000), (1500 - 100 * n as i64) * MIB), 450 << 20, "{s}");
        }
        // Memory that comes back is no fall, and after a minute the old one is forgotten.
        assert_eq!(falls.look(at(100_000), 900 * MIB), 450 << 20);
        assert_eq!(falls.look(at(102_500), 900 * MIB), Falls::LEAST);
        // Over-budget falls (negative left) are measured in full instead of saturating at nought.
        assert_eq!(falls.look(at(110_000), 200 * MIB), Falls::LEAST);
        assert_eq!(falls.look(at(112_000), -300 * MIB), 500 << 20);
        assert_eq!(falls.look(at(120_000), -50 * MIB), 500 << 20);
        assert_eq!(falls.look(at(123_000), -600 * MIB), 550 << 20);
        for s in (130..=190).step_by(5) {
            falls.look(at(s * 1000), 900 * MIB);
        }
        assert_eq!(falls.look(at(191_000), 900 * MIB), Falls::LEAST);
        // Never more than where the card counts as short, and two looks at once are one.
        assert_eq!(falls.look(at(192_000), 0), Falls::MOST);
        // Another loading screen clears history again.
        assert_eq!(falls.observe(at(193_000), -500 * MIB, false), Falls::MOST);
        assert!(falls.left.is_empty() && falls.fell.is_empty());
        let mut twice = Falls::new();
        twice.look(at(0), 500 * MIB);
        twice.look(at(50), 400 * MIB);
        assert_eq!((twice.left.len(), twice.fell.len()), (1, 1));
    }

    #[test]
    fn a_card_of_6_gb_stays_under_what_windows_gives_it() {
        const MIB: u64 = 1 << 20;
        for given in [5120, 5152, 5226] {
            let room = raised(given * MIB, Tier::Six);
            assert!(room - least_left_for(room, Tier::Six) <= given * MIB, "{given}");
            assert_eq!(least_left_for(given * MIB, Tier::Six), 512 * MIB);
            assert_eq!(least_left_for(given * MIB, Tier::Other), Falls::LEAST);
        }
        // Its margin is not raised by this, nor that of any other card.
        assert_eq!(least_left_for(SIX_ROOM, Tier::Six), margin_of(false, Tier::Six));
        assert!([5700, 6771, 7400, 8192].iter().all(|mib| least_left_for(mib * MIB, Tier::Six) == Falls::LEAST));
        assert_eq!(Falls::MOST, margin_of(false, Tier::Other));
    }

    #[test]
    fn a_card_of_4_gb_stays_under_what_windows_gives_it() {
        const MIB: u64 = 1 << 20;
        assert!([3960, 4096].iter().all(|mib| FOUR_CARDS.contains(&(mib * MIB))));
        assert!([2048, 5120, 5920, 8188].iter().all(|mib| !FOUR_CARDS.contains(&(mib * MIB))));
        for given in [3200, 3328, 3480] {
            let room = raised(given * MIB, Tier::Four);
            assert_eq!(room, FOUR_ROOM);
            assert!(room - least_left_for(room, Tier::Four) <= given * MIB, "{given}");
            assert_eq!(least_left_for(given * MIB, Tier::Four), 384 * MIB);
            assert_eq!(least_left_for(given * MIB, Tier::Other), Falls::LEAST);
        }
        for mib in [3199, 2500, 0] {
            assert_eq!(raised(mib * MIB, Tier::Four), mib * MIB);
        }
        assert_eq!([false, true].map(|fg| margin_of(fg, Tier::Four)), [384 * MIB, 512 * MIB]);
    }

    #[test]
    fn a_fixed_number_is_one_of_mib() {
        assert_eq!([None, Some(" 384 "), Some("0")].map(spill_under), [None, Some(384 << 20), Some(0)]);
        for invalid in ["", "-1", "1.5", "18446744073709551615"] {
            assert_eq!(spill_under(Some(invalid)), None);
        }
    }

    #[test]
    fn mapped_tiles_leave_room_in_the_non_local_budget_too() {
        const HEAP: u64 = 4 << 20;
        assert!(fits_beside([FREE + 2 * HEAP, HEAP], HEAP));
        assert!(!fits_beside([FREE + 2 * HEAP, HEAP + 1], HEAP));
        assert!(!fits_beside([0, 0], HEAP));
        assert!(!fits_beside([HEAP, 2 * HEAP], HEAP));
    }

    #[test]
    fn effective_budget_and_actual_headroom_both_count() {
        use Pressure::*;
        const GIB: u64 = 1 << 30;
        let pressure = |room, used, was_short| Pressure::sample(room, used, was_short, false).0;
        assert_eq!(pressure(0, GIB, true), Normal);
        assert_eq!(pressure(8 * GIB, 5 * GIB, false), Small);
        assert_eq!(pressure(8 * GIB, 9 * GIB, false), Tight);
        assert!(!tuned(0));
        assert!(!tuned(8 * GIB + 1));
        assert_eq!(pressure(10 * GIB, 10 * GIB - (1536 << 20), true), Small);
        assert_eq!(pressure(10 * GIB, 9 * GIB, false), Tight);
        for room in [12 * GIB, 16 * GIB, 24 * GIB] {
            assert_eq!(pressure(room, room - GIB, true), Normal);
            assert_eq!(pressure(room, room - GIB + 1, false), Tight);
        }
    }

    #[test]
    fn physical_pressure_reaches_the_texture_worker_without_latching_dxgi_short() {
        use Pressure::*;
        const MIB: u64 = 1 << 20;
        // Room for 1,632 MiB by DXGI. Another process can consume most of it
        // between polls, or WDDM may already have demoted some of our heaps.
        let room = 14_632 * MIB;
        let sample = |used, target, tight| Pressure::with_cache(room, used, false, true, target, tight);
        let used = 13_000 * MIB;
        assert_eq!(sample(used, u64::MAX, false), (Normal, false));
        assert_eq!(sample(used, u64::MAX, true), (Tight, false));
        assert_eq!(sample(used, used, false), (Normal, false));
        assert_eq!(sample(used + 1, used, false), (Tight, false));
        assert_eq!(sample(room, u64::MAX, false), (Tight, true));
        assert_eq!(Pressure::with_cache(0, used, false, true, 0, true).0, Normal);
        let eight = 7400 * MIB;
        assert_eq!(Pressure::with_cache(eight, 5600 * MIB, false, false, 5500 * MIB, false), (Tight, false));
        assert_eq!(Pressure::with_cache(eight, 5600 * MIB, false, false, u64::MAX, false), (Small, false));
    }

    #[test]
    fn frame_generation_does_not_make_the_burst_check_a_cache_limit() {
        use Pressure::*;
        const MIB: u64 = 1 << 20;
        let room = 10_800 * MIB;
        let target = room - 1024 * MIB;
        for fg in [false, true] {
            let sample = |used, tight| Pressure::with_cache(room, used, false, fg, target, tight).0;
            assert_eq!(sample(room - 1354 * MIB, false), Normal);
            assert_eq!(sample(target, false), Normal);
            assert_eq!(sample(target + 1, false), Tight);
            assert_eq!(sample(room - 1200 * MIB, true), Tight);
        }
    }

    #[test]
    fn capped_eight_gib_budgets_recover_only_after_the_exit_margin() {
        use Pressure::*;
        const MIB: u64 = 1 << 20;
        for room in [7400 * MIB, 8 << 30] {
            for (fg, enter) in [(false, 768 * MIB), (true, 1024 * MIB)] {
                let mut short = false;
                let mut sample = |free| {
                    let (pressure, next) = Pressure::sample(room, room - free, short, fg);
                    short = next;
                    pressure
                };
                if !trims().tune_8gb {
                    assert_eq!(headroom(room, fg), 1536 * MIB);
                    assert_eq!(sample(1077 * MIB), Tight);
                    assert_eq!(sample(1536 * MIB), Small);
                    continue;
                }
                assert_eq!(headroom(room, fg), enter);
                assert_eq!(sample(1077 * MIB), Small);
                assert_eq!(sample(enter), Small);
                assert_eq!(sample(enter - 1), Tight);
                assert_eq!(sample(enter), Tight);
                assert_eq!(sample(enter + 256 * MIB - 1), Tight);
                assert_eq!(sample(enter + 256 * MIB), Small);
                assert_eq!(sample(enter + 1), Small);
            }
        }
    }

    #[test]
    fn the_streaming_target_of_a_roomy_card_never_acts_before_the_tight_line() {
        const MIB: u64 = 1 << 20;
        for room in (10_241..=25_000).step_by(97).map(|mib| mib * MIB) {
            let (_, target) = super::super::pressure::target_for(room, room + 1024 * MIB);
            assert!(room - target <= usual_headroom(room, false), "{room}");
        }
    }

    #[test]
    fn only_a_calm_card_of_6_gb_counts_as_one_with_5632_mib() {
        const MIB: u64 = 1 << 20;
        // RTX 4050, RTX 3050 6 GB, GTX 1060; and none of 4, 8 and more.
        assert!([5920, 5996, 6144].iter().all(|mib| SIX_CARDS.contains(&(mib * MIB))));
        assert!([4096, 5120, 7899, 8188, 12_282, 16_048].iter().all(|mib| !SIX_CARDS.contains(&(mib * MIB))));
        assert_eq!(raised(5152 * MIB, Tier::Six), 5632 * MIB);
        // What the card has, more from Windows, less because others want it, and no answer: as they are.
        for mib in [5920, 5700, 5119, 3000, 0] {
            assert_eq!(raised(mib * MIB, Tier::Six), mib * MIB);
        }
        for mib in [5152, 7131, 7400, 11_147, 15_000] {
            assert_eq!(raised(mib * MIB, Tier::Other), mib * MIB);
        }
    }

    #[test]
    fn only_a_calm_discrete_card_of_8_gb_ignores_unfocused_6300_mib_cap() {
        const MIB: u64 = 1 << 20;
        assert!([7899, 8018, 8188, 8192].iter().all(|mib| EIGHT_CARDS.contains(&(mib * MIB))));
        assert!([4096, 6144, 10_240, 12_282, 16_048].iter().all(|mib| !EIGHT_CARDS.contains(&(mib * MIB))));
        // Strictly skips UMA / integrated GPUs, refused allocations, and non-calm cards.
        assert!(eligible_8gb(8018 * MIB, false, false, true));
        assert!(!eligible_8gb(8018 * MIB, true, false, true));
        assert!(!eligible_8gb(8018 * MIB, false, true, true));
        assert!(!eligible_8gb(8018 * MIB, false, false, false));
        assert!(!eligible_8gb(6144 * MIB, false, false, true));
        assert_eq!(raised_8gb(6309 * MIB, true), 7063 * MIB);
        assert_eq!(raised_8gb(6354 * MIB, true), 7063 * MIB);
        // Foreground budgets >= 7063 MiB, genuine heavy-app starvation < 5888 MiB, or disabled/evicting states pass through unchanged.
        for mib in [7073, 7249, 8018, 5500, 3000, 0] {
            assert_eq!(raised_8gb(mib * MIB, true), mib * MIB);
        }
        for mib in [6309, 7073, 7249] {
            assert_eq!(raised_8gb(mib * MIB, false), mib * MIB);
        }
    }

    #[test]
    fn a_card_of_6_gb_is_short_from_5_gib_on_and_others_as_before() {
        const MIB: u64 = 1 << 20;
        let line = |given: u64, tier, fg| (raised(given * MIB, tier) - margin_of(fg, tier)) / MIB;
        assert_eq!([line(5152, Tier::Other, false), line(5152, Tier::Other, true)], [4384, 4128], "before");
        assert_eq!([line(5152, Tier::Six, false), line(5152, Tier::Six, true)], [5120, 4864]);
        // (The tests' card may be one of 6 GB, but none of these is its room.)
        for room in [4096, 7131, 8192, 12_288, 24_576] {
            assert_eq!([false, true].map(|fg| margin(room * MIB, fg)), [768 * MIB, 1024 * MIB]);
        }
    }

    #[test]
    fn what_windows_puts_away_ends_it_for_a_while() {
        let until = AtomicU64::new(0);
        let away = super::super::strayed::WORTH_A_WORD;
        assert!(calm(0, 0, &until) && calm(away - 1, 1000, &until));
        assert!(!calm(away, 2000, &until) && !calm(away, 5000, &until));
        assert!(!calm(0, 5000 + SIX_AWAY_MS - 1, &until) && calm(0, 5000 + SIX_AWAY_MS, &until));
    }

    #[test]
    fn the_panel_distinguishes_the_cap_and_spill_point_from_the_budget() {
        const GB: u64 = 1 << 30;
        assert_eq!(target(12 * GB, 12 * GB, false), None);
        assert_eq!(target(12 * GB, 10 * GB, false), Some(10 * GB));
        assert_eq!(target(12 * GB, 10 * GB, true), Some(9 * GB));
        assert_eq!(target(4 * GB, 4 * GB, true), Some(4 * GB - FREE));
    }

    #[test]
    fn a_tenth_stays_free_and_half_a_gigabyte_at_the_least() {
        const GIB: u64 = 1 << 30;
        assert_eq!(left([4 * GIB, 10 * GIB]), 5 * GIB as i64);
        assert_eq!(left([4 * GIB, 4 * GIB]), -(FREE as i64));
        assert_eq!(left([GIB, 0]), -(GIB as i64));
        assert_eq!(spill_free(10 * GIB, 0), GIB);
        assert_eq!(spill_free(10 * GIB, 350), 350 << 20);
    }
}
