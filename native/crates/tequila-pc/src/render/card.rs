//! The card this renderer draws with (`docs/PC_RENDER.md`, "The card"): which one, what it has to be able to do, its device.
//!
//! A console has one chip, and the game was built for it. A PC has any card or several, so what the game takes for granted is asked here, once and
//! before anything is made: a card that is not enough is named together with all it lacks.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, PCSTR};

use super::{amd_ags, crash, cvv, driver_profile, proton_eh, sampler_places};
use crate::d3d::err;

use cvv::probe::{cards, check, in_turn, listed, name_of, named};
pub(super) use cvv::probe::{ADAPTER_LUID, luid};

#[path = "astray.rs"]
mod astray;
#[path = "governor.rs"]
pub(super) mod governor;
#[path = "residency.rs"]
mod residency;

// Darner 667a533 and f45d664 (GPL-3.0-or-later).
/// AMD's cards by their kind: what their driver is spared goes by that ([`radeon`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Radeon {
    /// The RX 6000 cards, and those inside a processor of that time.
    Rdna2,
    /// Known RDNA 3 discrete adapters and Phoenix integrated graphics.
    Rdna3,
    /// Every other.
    Later,
}

// The device ID identifies the graphics family, not a particular handheld or its memory split.
const PHOENIX: u32 = 0x15bf;

impl Radeon {
    /// By a card's maker and number.
    fn of(vendor: u32, device: u32) -> Option<Radeon> {
        (vendor == 0x1002).then_some(match device {
            0x744c | 0x747e | 0x73f0 | 0x7480 | 0x7483 | 0x7499 | 0x749f | PHOENIX => Radeon::Rdna3,
            0x73a0..=0x73ff | 0x7420..=0x743f | 0x163f | 0x1435 | 0x1681 | 0x164e | 0x13c0 | 0x1506 => Radeon::Rdna2,
            _ => Radeon::Later,
        })
    }
}

// Keep scheduling and acceleration structure workarounds independent of shader eligibility.
// Later includes unrelated devices. Only opt in the two RX 9000 PCI IDs.
pub(super) fn shadow_gpu() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let device = get().map(|card| card.pci_device);
    let experimental = device == Some(PHOENIX)
        && *ENABLED.get_or_init(|| std::env::var("LARP_PC_PHOENIX_SHADOWS").as_deref() == Ok("1"));
    shadow_card(radeon(), device, experimental)
}

fn shadow_card(kind: Option<Radeon>, device: Option<u32>, experimental: bool) -> bool {
    // Keep Phoenix out of the default shader allowlist until validated on hardware.
    if device == Some(PHOENIX) {
        return experimental && kind == Some(Radeon::Rdna3);
    }
    matches!(kind, Some(Radeon::Rdna2 | Radeon::Rdna3))
        || (kind == Some(Radeon::Later) && matches!(device, Some(0x7550 | 0x7590)))
}

#[cfg(test)]
thread_local! {
    /// What [`radeon`] says on this thread (tests).
    pub(super) static TEST_RADEON: std::cell::Cell<Option<Radeon>> = const { std::cell::Cell::new(None) };
}

/// Which of AMD's cards the renderer's is, if it is one. (Nobody's until there is one.)
pub(super) fn radeon() -> Option<Radeon> {
    #[cfg(test)]
    if let Some(kind) = TEST_RADEON.get() {
        return Some(kind);
    }
    get().and_then(|card| card.radeon)
}

/// What AMD's driver has beyond Direct3D for the renderer's device ([`amd_ags`]). Nothing, unless AMD's library made it.
#[allow(dead_code)] // (For the first program that wants any of it.)
pub(super) fn ags() -> amd_ags::Capabilities {
    get().map(|card| card.ags).unwrap_or_default()
}

/// Until a card is chosen, leave the player's setting alone.
pub(super) fn traces() -> bool {
    get().is_none_or(|card| card.traces)
}

pub(super) fn rays_of(device: &ID3D12Device) -> i32 {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: a plain query into our own structure.
    unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut options).cast(), size_of_val(&options) as u32) }
        .map_or(0, |()| options.RaytracingTier.0)
}

/// The card's device and the queue for graphics, once [`make`] has made them, and the bytes of memory it has.
pub(super) struct Card {
    pub(super) device: ID3D12Device,
    pub(super) graphics: ID3D12CommandQueue,
    pub(super) memory: u64,
    /// Who made it (PCI's number).
    pub(super) vendor: u32,
    pci_device: u32,
    radeon: Option<Radeon>,
    traces: bool,
    ags: amd_ags::Capabilities,
    polling: Option<proton_eh::Budget>,
    /// (Kept, so that the samplers keep their places.)
    _samplers: Vec<ID3D12RootSignature>,
}

static CARD: OnceLock<Card> = OnceLock::new();
static BLACKWELL: OnceLock<bool> = OnceLock::new();

pub(super) fn is_blackwell_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let mut words = name.split_ascii_whitespace();
    words.clone().any(|word| word == "BLACKWELL")
        || !words.clone().any(|word| matches!(word, "ADA" | "QUADRO"))
            && words.any(|word| word == "RTX")
            && words.next().is_some_and(|model| {
                let digits = model.strip_suffix("TI").or_else(|| model.strip_suffix('D')).unwrap_or(model);
                matches!(digits.as_bytes(), [b'5', b'0', b'1'..=b'9', b'0'..=b'9'])
            })
}

/// Whether the renderer's card is one of NVIDIA's RTX 50 / Blackwell series.
pub(super) fn is_blackwell() -> bool {
    BLACKWELL.get().copied().unwrap_or(false)
}

pub(super) fn get() -> Option<&'static Card> {
    CARD.get()
}

fn polling() -> Option<&'static proton_eh::Budget> {
    get()?.polling.as_ref()
}

/// What this process has of the card's own memory, and how much it may have: what Windows gives it (beyond that, some of it is put
/// away elsewhere), a little more on a card of 6 GB, or less if the player says so ([`super::limit`]).
pub(super) fn memory_used() -> Option<[u64; 2]> {
    let local = match polling() {
        Some(budget) => budget.read()[0],
        None => query_memory(DXGI_MEMORY_SEGMENT_GROUP_LOCAL),
    };
    local.map(limited)
}

/// The same without what is asked for just now ([`super::limit::ask`]): for whoever asked.
pub(super) fn given() -> Option<[u64; 2]> {
    let local = match polling() {
        Some(budget) => budget.read()[0],
        None => query_memory(DXGI_MEMORY_SEGMENT_GROUP_LOCAL),
    };
    local.map(|[used, room]| [used, super::limit::whole(room)])
}

fn limited([used, room]: [u64; 2]) -> [u64; 2] {
    [used, super::limit::of(room)]
}

static IS_SHORT: AtomicBool = AtomicBool::new(false);
static WAS_SHORT: AtomicBool = AtomicBool::new(false);
/// What was in use and to be had when a frame ended last (0 to be had: nobody knows, or memory was refused a short time ago).
static SEEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The same, without a question to the driver.
pub(super) fn seen() -> [u64; 2] {
    SEEN.each_ref().map(|n| n.load(Relaxed))
}

// Nerr / beef-71 ab44cbd (GPL-3.0-or-later). Reserve extra headroom for caches only.
// IS_SHORT also governs live effects (including RR), whose quality policy must not change.
static TRIM_EARLY: AtomicBool = AtomicBool::new(false);

pub(super) fn adaptive_trim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_VRAM_ADAPTIVE"))
}

// Sample the active generator on the frame thread. The upload worker must not load a vendor
// API or poll game state while holding the texture books.
static FG_RESERVE: AtomicBool = AtomicBool::new(false);

pub(super) fn fg_reserve() -> bool {
    FG_RESERVE.load(Relaxed)
}

pub(super) fn trim_short(was: bool, used: u64, room: u64, fg: bool, adaptive: bool) -> bool {
    let margin = super::limit::margin(room, fg);
    let hysteresis = if adaptive && was { 256 << 20 } else { 0 };
    room.saturating_sub(used) < margin + hysteresis
}

/// Until when it counts as short whatever Windows says, for memory was refused ([`again`]).
static REFUSED: Mutex<Option<Instant>> = Mutex::new(None);
/// The same for those who must not wait for the lock.
static IS_REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether the card refused memory a short time ago: then it is full, whatever Windows says is left.
pub(super) fn refused() -> bool {
    IS_REFUSED.load(Relaxed)
}

/// Native DXGI shares a sample only at frame end. Translated devices have their own poller.
#[derive(Default)]
struct LookCache {
    sample: Mutex<Option<(Instant, u64, u64)>>,
    invalid: AtomicBool,
}

static LOOK_CACHE: LookCache = LookCache { sample: Mutex::new(None), invalid: AtomicBool::new(false) };
static NONLOCAL_CACHE: LookCache = LookCache { sample: Mutex::new(None), invalid: AtomicBool::new(false) };
/// Maximum of DXGI Local and NonLocal budget overages from the latest frame-end sample.
static OVERAGE: AtomicU64 = AtomicU64::new(0);

pub(super) fn memory_overage() -> u64 {
    OVERAGE.load(Relaxed)
}

impl LookCache {
    fn poll(&self, now: Instant, enabled: bool, query: impl FnOnce() -> Option<[u64; 2]>) -> Option<[u64; 2]> {
        if !enabled {
            return query();
        }
        let mut sample = self.sample.lock().unwrap_or_else(PoisonError::into_inner);
        // Clear before querying so a refusal racing DXGI still forces another poll next frame.
        if !self.invalid.swap(false, Relaxed)
            && let Some((at, used, budget)) = *sample
            && now.duration_since(at) < Duration::from_millis(50)
        {
            return Some([used, budget]);
        }
        let memory = query();
        *sample = memory.map(|[used, budget]| (now, used, budget));
        memory
    }

    fn invalidate(&self) {
        // An allocator holding its own lock must never wait for a driver query.
        self.invalid.store(true, Relaxed);
    }
}

pub(super) fn invalidate_look_cache() {
    if let Some(budget) = polling() {
        budget.invalidate();
    }
    LOOK_CACHE.invalidate();
    NONLOCAL_CACHE.invalidate();
}

/// A frame ended: whether the card's memory is short is looked at anew.
pub(super) fn look() {
    static CACHE: OnceLock<bool> = OnceLock::new();
    let cache = *CACHE.get_or_init(|| super::dlss_inputs::says("LARP_PC_CARD_POLL_CACHE"));
    let poller = polling();
    if poller.is_none() && cache && super::budget_news::came(adapter) {
        invalidate_look_cache();
    }
    // Apply changes to the player's limit and run the pressure and RR policies every frame, even on a cache hit.
    let now = Instant::now();
    let [raw_local, raw_nonlocal] = match poller {
        Some(budget) => budget.read(),
        None => [
            LOOK_CACHE.poll(now, cache, || query_memory(DXGI_MEMORY_SEGMENT_GROUP_LOCAL)),
            NONLOCAL_CACHE.poll(now, true, || query_memory(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)),
        ],
    };
    let local_over = raw_local.filter(|&[_, room]| room != 0).map_or(0, |[used, room]| used.saturating_sub(room));
    let nonlocal_over = raw_nonlocal.filter(|&[_, room]| room != 0).map_or(0, |[used, room]| used.saturating_sub(room));
    OVERAGE.store(local_over.max(nonlocal_over), Relaxed);
    let memory = raw_local.map(limited);
    governor::frame(now, memory);
    let refused = {
        let until = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
        let refused = until.is_some_and(|until| Instant::now() < until);
        IS_REFUSED.store(refused, Relaxed);
        refused
    };
    let short = refused || memory.is_some_and(|[used, room]| trim_short(false, used, room, false, false));
    static RAISE: OnceLock<bool> = OnceLock::new();
    let fg = *RAISE.get_or_init(|| super::dlss_inputs::says("LARP_PC_FG_VRAM_RESERVE"))
        && super::generate::wanted().is_ok_and(|count| count != 0);
    FG_RESERVE.store(fg, Relaxed);
    let early = memory.is_some_and(|[used, room]| trim_short(TRIM_EARLY.load(Relaxed), used, room, fg, adaptive_trim()));
    if short || early {
        WAS_SHORT.store(true, Relaxed);
    }
    TRIM_EARLY.store(early, Relaxed);
    IS_SHORT.store(short, Relaxed);
    let [used, room] = memory.filter(|_| !refused).unwrap_or_default();
    SEEN[0].store(used, Relaxed);
    SEEN[1].store(room, Relaxed);
    super::vram_tune_eh::frame([used, room], fg, short || early);
    super::rr::has_room(memory.map_or(0, |[_, room]| room), short);
}

/// Makes something that takes memory of the card's. If there is none to be had, `give` gives back what nobody uses, all others give back theirs in the
/// next frames, and it is tried once more. From Tequila's `crates/larp-gpu/src/cardmem/commit.rs` (GPL-3.0-or-later); `LARP_COMMIT_GIVE_BACK=0`: once is
/// enough.
pub(super) fn again<T>(mut make: impl FnMut() -> windows::core::Result<T>, give: impl FnOnce()) -> windows::core::Result<T> {
    static ON: OnceLock<bool> = OnceLock::new();
    static SAID: AtomicUsize = AtomicUsize::new(0);
    // (No memory; the same of Windows; no more that Windows could promise.)
    const NONE: [u32; 3] = [0x8007_000e, 0x8007_0008, 0x8007_05af];
    let first = make();
    let Err(why) = &first else { return first };
    let on = || *ON.get_or_init(|| !std::env::var("LARP_COMMIT_GIVE_BACK").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")));
    if !NONE.contains(&(why.code().0 as u32)) {
        return first;
    }
    invalidate_look_cache();
    if !on() {
        return first;
    }
    {
        let mut until = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
        *until = Some(Instant::now() + KEPT);
        IS_REFUSED.store(true, Relaxed);
    }
    WAS_SHORT.store(true, Relaxed);
    IS_SHORT.store(true, Relaxed);
    give();
    let second = make().inspect_err(|_| invalidate_look_cache());
    if SAID.fetch_add(1, Relaxed) < 8 {
        let memory = memory().map_or(String::new(), |memory| format!("; {}", memory_line(memory)));
        tracing::warn!("PC renderer: memory was refused ({why}); tried once more: {}{memory}", if second.is_ok() { "there" } else { "refused again" });
    }
    second
}

/// Whether the card's memory is short: what is only kept for the next one who might want it goes back at once then.
pub(super) fn short() -> bool {
    IS_SHORT.load(Relaxed)
}

/// Whether memory of the card's is wanted back now, and not only scarce: some was refused a short time ago, Windows counts more than it gives
/// (and puts away what is over), or the governor says so. Scarce it is for most of the time on a card of 8 GB ([`short`]); this it is for
/// moments. (From what the last frame's end saw: no question to the driver.)
pub(super) fn demanded() -> bool {
    refused() || memory_overage() != 0 || governor::urgent()
}

/// Whether the card's memory has been short (or refused) at any point since the renderer started.
pub(super) fn was_short() -> bool {
    WAS_SHORT.load(Relaxed)
}

/// What is kept for so long with nothing in it is not wanted any more.
pub(super) const KEPT: Duration = Duration::from_secs(5);

/// Whether memory nothing has been in since then goes back to the card. (By the clock and not by frames alone: those are longest when there is not
/// enough memory.)
pub(super) fn is_done_with(since: Instant) -> bool {
    short() || TRIM_EARLY.load(Relaxed) || governor::urgent() || since.elapsed() >= KEPT || super::vram_tune_eh::cold(since)
}

/// This memory of the card's is to stay there when there is not enough for everybody. Windows puts away what counts least, and what it put away lies
/// in ordinary memory then, which the card reads fifty times slower, long after there is room again. By itself it holds textures that are drawn to
/// above all the rest; what a frame cannot do without comes to them or above them (`above`), and the textures of the files are the first to go.
pub(super) fn stays(device: &ID3D12Device, heap: &ID3D12Heap, above: bool) {
    let how = if above { D3D12_RESIDENCY_PRIORITY_MAXIMUM } else { D3D12_RESIDENCY_PRIORITY_HIGH };
    // SAFETY: a live heap; both lists live for the call. (If it fails the heap counts as others do.)
    let _ = unsafe { device.cast::<ID3D12Device1>().and_then(|d| d.SetResidencyPriority(1, &heap.cast().ok(), &how)) };
}

/// DXGI local usage, the effective budget, and DXGI non-local usage. The last
/// includes intentional allocations and is not a count of demoted local heaps.
pub(super) fn memory() -> Option<[u64; 3]> {
    let [local, [beside, _]] = paired()?;
    let [used, room] = limited(local);
    Some([used, room, beside])
}

/// Reuse the existing panel, counter and log queries. Neither the frame nor an
/// empty heap needs an extra call to the driver to check the shared budget.
fn paired() -> Option<[[u64; 2]; 2]> {
    let (local, shared) = match polling() {
        Some(budget) => {
            let [local, shared] = budget.read();
            (local?, shared)
        }
        None => (query_memory(DXGI_MEMORY_SEGMENT_GROUP_LOCAL)?, query_memory(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)),
    };
    super::vram_tune_eh::shared(shared);
    Some([local, shared?])
}

/// What Windows gives this process and what it has, of the card's own memory and of the PC's beside it. (Its own word: what the player says of
/// it, and what a card of 6 GB counts as, [`super::limit`], is a wish of ours, and no lack of memory.)
pub(super) fn groups() -> Option<[[u64; 2]; 2]> {
    let [[used, room], [beside, shared]] = paired()?;
    Some([[room, used], [shared, beside]])
}

/// Latest DXGI diagnostic sample: usage and raw budget for LOCAL and NON_LOCAL, independently.
/// Keep the paired `groups` contract for admission and the shared overlay.
pub(crate) fn segments() -> [Option<[u64; 2]>; 2] {
    polling().map_or_else(|| segments_with(query_memory), proton_eh::Budget::read)
}

fn segments_with(of: impl Fn(DXGI_MEMORY_SEGMENT_GROUP) -> Option<[u64; 2]>) -> [Option<[u64; 2]>; 2] {
    [DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL].map(of)
}

/// Whether the card shares the processor's own memory (`UMA`, or DXGI exposes no separate non-local segment).
/// BIOS-carveout APUs report a non-zero dedicated carveout alongside `non_local_room == 0`.
pub(super) fn shares_memory(uma: bool, groups: Option<[[u64; 2]; 2]>) -> bool {
    uma || groups.is_some_and(|[_, [non_local_room, _]]| non_local_room == 0)
}

pub(super) fn device_uma(card: &Card) -> Option<bool> {
    let mut arch = D3D12_FEATURE_DATA_ARCHITECTURE1::default();
    // SAFETY: a plain query for node 0 into a structure of the size given.
    unsafe { card.device.CheckFeatureSupport(D3D12_FEATURE_ARCHITECTURE1, (&raw mut arch).cast(), size_of_val(&arch) as u32) }.ok()?;
    Some(arch.UMA.as_bool())
}

pub(super) fn is_uma() -> bool {
    shares_memory(get().and_then(device_uma).unwrap_or(false), groups())
}

/// The same in a few words, for the log.
pub(super) fn memory_line([used, room, beside]: [u64; 3]) -> String {
    if let Some(line) = governor::line() {
        return format!("{} of {} MiB on the card, {} beside it (DXGI); {line}", used >> 20, room >> 20, beside >> 20);
    }
    let strayed = super::strayed::bytes();
    let moved = if strayed < super::strayed::WORTH_A_WORD { String::new() } else { format!(" ({} MiB of the card's moved out by Windows)", strayed >> 20) };
    format!("{} of {} MiB on the card, {} beside it{moved}", used >> 20, room >> 20, beside >> 20)
}

/// How the card is while the game stands still: its device's end with the exact code, if it is gone, else its memory. This asks the driver, and one that
/// hangs may not answer: whatever else there is to say of such a game is said before. (VK #42, #3966, v0.9.2, GPL-3.0-or-later.)
pub(super) fn standing() -> String {
    // SAFETY: a plain query.
    let gone = get().and_then(|card| unsafe { card.device.GetDeviceRemovedReason() }.err());
    state(gone, memory_used)
}

fn state(gone: Option<windows::core::Error>, memory: impl FnOnce() -> Option<[u64; 2]>) -> String {
    if let Some(why) = gone {
        // (Last, in the form the launcher reads: [`crash::ended`].)
        return format!("the card's device is gone: {}; dxgi_removal_reason={:#010x}", why.message(), why.code().0);
    }
    memory().map_or("the card does not say what memory it has".into(), |[used, room]| format!("the card's device is there and has {} of {} MiB", used >> 20, room >> 20))
}

/// The card as Windows knows it, once there is one.
fn adapter() -> Option<&'static IDXGIAdapter3> {
    static ADAPTER: OnceLock<Option<IDXGIAdapter3>> = OnceLock::new();
    let device = &get()?.device;
    // SAFETY: plain creations and questions.
    let adapter = ADAPTER.get_or_init(|| unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        factory.EnumAdapterByLuid(device.GetAdapterLuid()).ok()
    });
    adapter.as_ref()
}

/// What this process has of one kind of memory, and what Windows gives it.
fn query_memory(kind: DXGI_MEMORY_SEGMENT_GROUP) -> Option<[u64; 2]> {
    let mut said = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: a plain question.
    unsafe { adapter()?.QueryVideoMemoryInfo(0, kind, &mut said) }.ok()?;
    Some([said.CurrentUsage, said.Budget])
}

/// The card the player chose, by its number among [`listed`]; nought: none.
static CHOSEN: AtomicUsize = AtomicUsize::new(0);
pub(super) fn choose(which: Option<usize>) {
    CHOSEN.store(which.unwrap_or(0), Relaxed);
}


pub(super) fn names() -> Vec<String> {
    let all = cards().map(|cards| named(&cards)).unwrap_or_default();
    listed(&all).into_iter().map(|i| all[i].0.clone()).collect()
}

/// What is to watch over the device has to be there before it: the debug layer (`LARP_D3D12_DEBUG`) and the record of what the card was at when
/// it stopped (`LARP_D3D12_DRED`, [`crash`]). Both cost speed.
fn watched() {
    // SAFETY: plain calls, before there is a device.
    unsafe {
        if std::env::var_os("LARP_D3D12_DEBUG").is_some() {
            let mut layer: Option<ID3D12Debug> = None;
            match D3D12GetDebugInterface(&mut layer) {
                Ok(()) => layer.iter().for_each(|l| l.EnableDebugLayer()),
                Err(e) => tracing::warn!(error = %e, "PC renderer: there is no debug layer of Direct3D on this PC (LARP_D3D12_DEBUG)"),
            }
        }
        if crash::watched() {
            let mut record: Option<ID3D12DeviceRemovedExtendedDataSettings> = None;
            match D3D12GetDebugInterface(&mut record) {
                Ok(()) => record.iter().for_each(|r| {
                    if crash::crumbs() {
                        r.SetAutoBreadcrumbsEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
                    }
                    r.SetPageFaultEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
                }),
                Err(e) => tracing::warn!(error = %e, "PC renderer: there is no record of what the card does (LARP_D3D12_DRED)"),
            }
        }
    }
}

/// A message of the debug layer's without its numbers: one says the same of many objects.
fn kind(text: &str) -> String {
    let number = |word: &str| word.starts_with("0x") || word.bytes().all(|c| c.is_ascii_digit());
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !number(word)).collect::<Vec<_>>().join(" ")
}

/// What the debug layer says goes into the log: what it says of many objects for the first two of them, and so many different things at the most.
fn hear(device: &ID3D12Device) {
    const TIMES: usize = 2;
    const KINDS: usize = 500;
    unsafe extern "system" fn said(_: D3D12_MESSAGE_CATEGORY, severity: D3D12_MESSAGE_SEVERITY, id: D3D12_MESSAGE_ID, text: PCSTR, _: *mut c_void) {
        static HEARD: Mutex<BTreeMap<(i32, String), usize>> = Mutex::new(BTreeMap::new());
        if severity.0 > D3D12_MESSAGE_SEVERITY_WARNING.0 {
            return;
        }
        // SAFETY: the layer's text, there until this returns.
        let text = unsafe { text.to_string() }.unwrap_or_default();
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        let kinds = heard.len();
        let times = heard.entry((id.0, kind(&text))).or_default();
        *times += 1;
        if *times <= TIMES && kinds < KINDS {
            drop(heard);
            // (It also has something to say while a thread goes, which can write no log any more.)
            let _ = std::panic::catch_unwind(|| tracing::warn!("PC renderer: Direct3D's debug layer ({}): {text}", id.0));
        }
    }
    if std::env::var_os("LARP_D3D12_DEBUG").is_some()
        && let Ok(messages) = device.cast::<ID3D12InfoQueue1>()
    {
        let mut kept = 0;
        // SAFETY: a function that is always there.
        let heard = unsafe { messages.RegisterMessageCallback(Some(said), D3D12_MESSAGE_CALLBACK_FLAG_NONE, std::ptr::null_mut(), &mut kept) };
        tracing::info!("PC renderer: Direct3D's debug layer watches{}", if heard.is_ok() { "; what it says stands here" } else { "" });
    }
}

/// `D3D12_ERROR_INVALID_REDIST`: the runtime that the program names is not where it says.
const NO_RUNTIME: i32 = 0x887E_0003_u32 as i32;

fn device_of(card: &IDXGIAdapter1) -> Result<ID3D12Device, String> {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: a plain creation.
    unsafe { D3D12CreateDevice(card, D3D_FEATURE_LEVEL_12_0, &mut device) }.map_err(|e| {
        let why = err("no Direct3D 12 device")(e.clone());
        // (The program names the runtime it wants: `system::program`.)
        if e.code().0 == NO_RUNTIME { format!("{why} (the folder D3D12 with Microsoft's D3D12Core.dll belongs beside the program)") } else { why }
    })?;
    device.ok_or_else(|| "no Direct3D 12 device".into())
}

/// Makes the device of the first card that can do all it takes. An error says what each card lacks. Call once.
pub(super) fn make() -> Result<(), String> {
    watched();
    cvv::probe::ask_windows();
    let mut refused = Vec::new();
    let which = Some(CHOSEN.load(Relaxed)).filter(|&n| n > 0);
    for (card, said) in in_turn(which)? {
        let name = name_of(&said);
        let id = luid(said.AdapterLuid);
        let nvidia = said.VendorId == driver_profile::NVIDIA;
        if nvidia || super::unlock::xemfg_wanted() {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(super::unlock::before_the_device);
        }
        if nvidia {
            driver_profile::ask_for_room();
        }
        // (The session stands in front, so that it goes behind the device if this card is not taken.)
        let (session, device, ags) = match amd_ags::device(&card, said.VendorId) {
            Some((session, device, ags)) => (Some(session), device, ags),
            None => match device_of(&card) {
                Ok(device) => (None, device, amd_ags::Capabilities::default()),
                Err(why) => {
                    refused.push(format!("{name}: {why}"));
                    continue;
                }
            },
        };
        let (can, upload) = match check(&device, &said, cvv::requested()) {
            Ok(found) => found,
            Err(why) => {
                let reason = format!("{name} (LUID {id:016x}) {why}");
                tracing::warn!("PC renderer: {reason}");
                refused.push(reason);
                continue;
            }
        };
        if nvidia {
            driver_profile::clear_driver_fg_multiplier(said.VendorId, &device);
        }
        let polling = match proton_eh::probe(&device) {
            Ok(polling) => polling,
            Err(why) => {
                refused.push(format!("{name}: {why}"));
                continue;
            }
        };
        super::guard::for_card(said.VendorId, said.DeviceId);
        super::driver::leaves_programs(&device, said.VendorId);
        tracing::info!("PC renderer: {name} (LUID {id:016x}) uses {}", upload.description());
        cvv::select(upload, &device);
        hear(&device);
        super::shading_rate::probe(&device);
        super::ledger::start(&device);
        // (What the game's heaps are made of is opened from here on, before the game has it.)
        crate::system::pieces::open_with(&device)?;
        // (Before anything else is made with the device.)
        let samplers = sampler_places::take(&device)?;
        // SAFETY: plain creations and queries.
        let (graphics, driver) = unsafe {
            let graphics: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .map_err(err("the queue for graphics"))?;
            (graphics, card.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or(0) as u64)
        };
        super::theirs::for_card(said.VendorId, &name, driver);
        let version: Vec<_> = (0..4).rev().map(|i| (driver >> (16 * i) & 0xffff).to_string()).collect();
        tracing::info!("PC renderer: the card: {name}, LUID {id:016x}, {} MiB, driver {}; {can:x?}", said.DedicatedVideoMemory >> 20, version.join("."));
        crate::journal::driver(&version.join("."));
        let radeon = Radeon::of(said.VendorId, said.DeviceId);
        if *BLACKWELL.get_or_init(|| said.VendorId == driver_profile::NVIDIA && is_blackwell_name(&name)) {
            tracing::info!("PC renderer: RTX 50 detected; breaking-glass pass skipped: {} (LARP_BROKEN_GLASS)", super::guard::glass_stays_whole());
        }
        if let Some(kind) = radeon {
            tracing::info!("PC renderer: AMD {kind:?} ({:#06x}), using safe ray structure builds", said.DeviceId);
        }
        let selected = Card {
            device, graphics, memory: said.DedicatedVideoMemory as u64, vendor: said.VendorId, pci_device: said.DeviceId,
            radeon, traces: can.traces(), ags, polling, _samplers: samplers,
        };
        if CARD.set(selected).is_ok() {
            amd_ags::keep(session);
            if let Some(card) = get()
                && let Some(budget) = &card.polling
            {
                budget.start(card, || segments_with(query_memory));
            }
        }
        return Ok(());
    }
    Err(if refused.is_empty() { "this PC has no graphics card".into() } else { refused.join("; ") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cvv::probe::{order, tests::adapter};

    #[test]
    fn blackwell_names_match_rtx_50_and_blackwell_only() {
        for name in ["NVIDIA GeForce RTX 5090", "NVIDIA GeForce RTX 5070TI", "NVIDIA GeForce RTX 5060 Ti", "NVIDIA RTX PRO 6000 Blackwell"] {
            assert!(is_blackwell_name(name), "{name}");
        }
        for name in ["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 3080", "NVIDIA RTX 5000 Ada Generation", "Quadro RTX 5000", "AMD Radeon RX 9070 XT"] {
            assert!(!is_blackwell_name(name), "{name}");
        }
    }

    #[test]
    fn shadow_devices_are_explicit() {
        for id in [0x73bf, 0x744c, 0x747e, 0x7480, 0x7550, 0x7590] {
            assert!(super::shadow_card(Radeon::of(0x1002, id), Some(id), false));
            assert!(!super::shadow_card(Radeon::of(0x10de, id), Some(id), false));
        }
        for id in [0x15bf, 0x7551, 0xffff] {
            assert!(!super::shadow_card(Radeon::of(0x1002, id), Some(id), false));
        }
    }

    #[test]
    fn a_device_that_is_gone_is_told_of_with_its_exact_code() {
        for (code, says) in [(DXGI_ERROR_DEVICE_HUNG, "0x887a0006"), (DXGI_ERROR_DEVICE_RESET, "0x887a0007"), (DXGI_ERROR_DRIVER_INTERNAL_ERROR, "0x887a0020")] {
            let line = state(Some(code.into()), || panic!("a device that is gone is not asked for its memory"));
            assert!(line.starts_with("the card's device is gone: ") && line.ends_with(&format!("; dxgi_removal_reason={says}")), "{line}");
        }
        let there = state(None, || Some([5886 << 20, 6971 << 20]));
        assert!(there.contains("5886 of 6971 MiB") && !there.contains("dxgi_removal_reason"), "{there}");
        assert!(!state(None, || None).contains("dxgi_removal_reason"));
    }

    #[test]
    fn a_missing_dxgi_segment_does_not_hide_the_other() {
        let local = Some([3 << 20, 7 << 20]);
        let shared = Some([0, 0]); // A successful zero is not a failed query, including on UMA.
        for expected in [[local, None], [None, shared], [local, shared], [None, None]] {
            assert_eq!(
                segments_with(|kind| expected[usize::from(kind == DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)]),
                expected
            );
        }
    }

    #[test]
    fn automatic_selection_prefers_discrete_cards_then_more_vram() {
        const GIB: usize = 1 << 30;
        let rtx = adapter("NVIDIA GeForce RTX 3080", 0x10de, 10 * GIB, 16 * GIB, 1);
        let b580 = adapter("Intel(R) Arc(TM) B580 Graphics", 0x8086, 12 * GIB, 32 * GIB, 2);
        let a380 = adapter("Intel Arc A380", 0x8086, 6 * GIB, 32 * GIB, 3);
        let rx = adapter("AMD Radeon RX 6600", 0x1002, 8 * GIB, 16 * GIB, 4);
        for gib in [2, 4] {
            let igpu = adapter("Intel(R) Arc(TM) Graphics", 0x8086, gib * GIB, 8 * GIB, 5);
            assert_eq!(order(&[igpu, rtx], None, None).unwrap(), [1, 0]);
            assert_eq!(order(&[igpu, b580], None, None).unwrap(), [1, 0]);
            assert_eq!(order(&[igpu, rx, rtx, b580, a380], None, None).unwrap(), [1, 2, 3, 4, 0]);
        }
        // A large UMA reservation can exceed a discrete card's own memory.
        for (vendor, name) in [
            (0x1002, "AMD Radeon(TM) Graphics"), (0x1002, "AMD Radeon 780M Graphics"),
            (0x8086, "Intel(R) Arc(TM) Graphics"), (0x8086, "Intel UHD Graphics"), (0x8086, "Intel Iris Xe Graphics"),
        ] {
            let apu = adapter(name, vendor, 8 * GIB, 8 * GIB, 6);
            assert_eq!(order(&[apu, a380], None, None).unwrap(), [1, 0], "{name}");
        }
        let unnamed = adapter("Intel Graphics", 0x8086, 4 * GIB, 16 * GIB, 7);
        let discrete = adapter("NVIDIA", 0x10de, 4 * GIB, 16 * GIB, 8);
        assert_eq!(order(&[unnamed, discrete], None, None).unwrap(), [1, 0]);
        assert_eq!(order(&[rtx, rtx, discrete], None, None).unwrap(), [0, 1, 2]);
    }

    #[test]
    fn explicit_adapter_numbers_and_pinned_luids_bypass_automatic_ranking() {
        let cards = [
            adapter("Radeon RX 6600", 0x1002, 8 << 30, 0, 1),
            adapter("Intel Arc Graphics", 0x8086, 4 << 30, 8 << 30, 2),
            adapter("RTX 3080", 0x10de, 10 << 30, 0, 3),
        ];
        let which = cvv::probe::options("adapter = #1", None, Some("#2")).adapter;
        assert_eq!(order(&cards, None, None).unwrap(), [0, 2, 1]);
        assert_eq!(order(&cards, which, None).unwrap(), [1, 0, 2]);
        assert_eq!(order(&cards, which, Some(1)).unwrap(), [0]);
        assert_eq!(order(&cards, None, Some(2)).unwrap(), [1]);
        assert!(order(&cards, which, Some(4)).is_err());
    }

    #[test]
    fn phoenix_identification_keeps_shadow_opt_in_separate() {
        let kind = Radeon::of(0x1002, 0x15bf);
        assert_eq!(kind, Some(Radeon::Rdna3));
        assert!(!shadow_card(kind, Some(0x15bf), false));
        assert!(shadow_card(kind, Some(0x15bf), true));
        assert!(!shadow_card(Radeon::of(0x10de, 0x15bf), Some(0x15bf), true));
        assert!(!shadow_card(Radeon::of(0x1002, 0xffff), Some(0xffff), true));
    }

    #[test]
    fn amds_cards_are_told_apart() {
        let of = |device| Radeon::of(0x1002, device);
        assert_eq!([0x73df, 0x73ff, 0x73ef].map(of), [Some(Radeon::Rdna2); 3]);
        assert_eq!([0x744c, 0x73f0].map(of), [Some(Radeon::Rdna3); 2]);
        assert_eq!([0x7550, 0x7590].map(of), [Some(Radeon::Later); 2]);
        assert_eq!(Radeon::of(0x10de, 0x73df), None);
    }

    #[test]
    fn unified_memory_cards_are_detected_with_or_without_a_bios_carveout() {
        assert!(!shares_memory(false, Some([[7 << 30, 2 << 30], [15 << 30, 1 << 30]])));
        assert!(!shares_memory(false, None));
        assert!(shares_memory(true, None));
        assert!(shares_memory(true, Some([[2 << 30, 1 << 30], [14 << 30, 0]])));
        // A 2 GiB BIOS UMA carveout where DXGI places all unified memory in LOCAL (`non_local_room == 0`).
        assert!(shares_memory(false, Some([[8 << 30, 5 << 30], [0, 0]])));
    }

    #[test]
    fn a_limit_above_what_windows_gives_changes_nothing() {
        // The launcher's 8000 MB on a card of 8 GB, of which Windows gave 7073 MiB. (Any limit another test sets meanwhile is above that as well.)
        let given = [5857 << 20, 7073 << 20];
        super::super::limit::set_most(Some(8000));
        let had = limited(given);
        super::super::limit::set_most(None);
        assert_eq!([had, limited(given)], [given; 2]);
    }

    #[test]
    fn frame_generation_and_hysteresis_only_raise_the_cache_margin() {
        let short = |free, fg, was, adaptive| trim_short(was, 7 << 30, (7u64 << 30) + (free << 20), fg, adaptive);
        assert!(!short(768u64, false, false, true));
        assert!(short(768, true, false, true));
        assert!(!short(1024, true, false, true));
        assert!(short(1024, true, true, true));
        assert!(!short(1280, true, true, true));
        assert!(!short(768, false, true, false));
        assert!(trim_short(false, u64::MAX, 1, false, true));
    }

    #[test]
    fn frame_polls_reuse_a_sample_for_fifty_ms_without_extending_its_lifetime() {
        let cache = LookCache::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(cache.poll(at(0), true, || Some([1, 8])), Some([1, 8]));
        assert_eq!(cache.poll(at(49), true, || panic!("queried early")), Some([1, 8]));
        assert_eq!(cache.poll(at(50), true, || Some([2, 9])), Some([2, 9]));
        assert_eq!(cache.poll(at(101), true, || None), None);
        assert_eq!(cache.poll(at(102), true, || Some([3, 7])), Some([3, 7]));
    }

    #[test]
    fn a_refusal_invalidates_even_an_in_flight_frame_poll() {
        let cache = LookCache::default();
        let now = Instant::now();
        assert_eq!(cache.poll(now, true, || Some([1, 8])), Some([1, 8]));
        cache.invalidate();
        let second = cache.poll(now, true, || {
            cache.invalidate();
            Some([2, 8])
        });
        assert_eq!(second, Some([2, 8]));
        assert_eq!(cache.poll(now, true, || Some([3, 8])), Some([3, 8]));
        assert_eq!(cache.poll(now, true, || panic!("already refreshed")), Some([3, 8]));
    }

    /// Another program takes 3 GiB a moment after a frame has asked. With the news the next frame knows; without, the one 50 ms later does.
    #[test]
    fn news_of_the_room_reaches_the_next_frame_and_costs_one_question() {
        let start = Instant::now();
        let run = |news: bool| {
            let (cache, mut asked, mut knew) = (LookCache::default(), 0, None);
            for ms in (0..100u64).step_by(10) {
                if news && ms == 10 {
                    cache.invalidate();
                }
                let room = if ms == 0 { 8 } else { 5 };
                let said = cache.poll(start + Duration::from_millis(ms), true, || { asked += 1; Some([4, room]) });
                if said == Some([4, 5]) {
                    knew.get_or_insert(ms);
                }
            }
            (knew, asked)
        };
        assert_eq!(run(true), (Some(10), 3)); // at 0, 10 and 60 ms
        assert_eq!(run(false), (Some(50), 2)); // at 0 and 50 ms
    }

    #[test]
    fn frame_poll_rollback_queries_every_frame() {
        let cache = LookCache::default();
        let now = Instant::now();
        let enabled = super::super::dlss_inputs::unless_off(Some("0"));
        for used in 1..=3 {
            assert_eq!(cache.poll(now, enabled, || Some([used, 8])), Some([used, 8]));
        }
    }

    #[test]
    fn memory_that_is_refused_is_asked_for_once_more() {
        use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
        let tries = |errors: &[windows::core::HRESULT]| {
            let (mut n, mut gave) = (0, 0);
            let made = again(|| { n += 1; errors.get(n - 1).map_or(Ok(n), |e| Err((*e).into())) }, || gave += 1);
            (made.ok(), n, gave)
        };
        assert_eq!(tries(&[]), (Some(1), 1, 0));
        assert_eq!(tries(&[E_INVALIDARG]), (None, 1, 0));
        assert_eq!(tries(&[E_OUTOFMEMORY]), (Some(2), 2, 1));
        assert!(short());
        assert_eq!(tries(&[E_OUTOFMEMORY, E_OUTOFMEMORY]), (None, 2, 1));
        *REFUSED.lock().unwrap() = None;
        look();
    }

    #[test]
    fn a_player_chooses_among_real_cards() {
        let of = |all: &[(&str, u64)]| listed(&all.iter().map(|&(name, gib)| (name.to_owned(), gib << 30)).collect::<Vec<_>>());
        assert_eq!(of(&[("large", 16), ("in the processor", 0), ("small", 8), ("large", 16)]), [0, 2]);
        assert_eq!(of(&[("in the processor", 0)]), [0]);
        assert!(of(&[]).is_empty());
    }

    #[test]
    fn what_is_said_of_many_objects_is_one_kind() {
        let said = |object, slot| kind(&format!("ID3D12Device::CreateView: Resource (0x{object:016X}:'window {object:#x}') in slot {slot} is no 2D texture"));
        assert_eq!(said(0x255_B8B8_5D10_u64, 7), said(0x9, 341_573));
        assert_ne!(said(9, 7), kind("ID3D12Device::CreateView: Resource (0x9:'window 0x9') in slot 7 is no 3D texture"));
    }

    #[test]
    fn a_device_redirected_to_another_luid_is_refused() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        // SAFETY: a plain query on the test device.
        let mut id = unsafe { gpu.device.GetAdapterLuid() };
        id.HighPart ^= 1;
        let desc = DXGI_ADAPTER_DESC1 { AdapterLuid: id, ..Default::default() };
        let why = check(&gpu.device, &desc, false).err().expect("wrong adapter");
        assert!(why.contains(&format!("selected LUID {:016x}", luid(id))));
    }

    #[test]
    fn the_card_the_tests_draw_with_is_enough() {
        use cvv::probe::Can;
        if crate::render::testgpu::Gpu::get().is_none() {
            return;
        }
        let all = cards().unwrap();
        let enough = all.iter().any(|(card, _)| device_of(card).is_ok_and(|device| Can::of(&device, cvv::has(&device)).lacks().is_empty()));
        assert!(enough, "{:?}", all.iter().map(|(card, _)| device_of(card).map(|d| Can::of(&d, cvv::has(&d)))).collect::<Vec<_>>());
    }
}
