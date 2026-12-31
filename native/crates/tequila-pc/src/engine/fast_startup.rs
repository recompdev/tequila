//! First load only. Adapted from Zlizz3R's Faster Startup 1.2.0 (MIT).
//! No simulated input. Once the loading picture goes away, none of these
//! callbacks can arm again, including on a manual load or respawn.
mod flight;
pub(crate) mod shaders;
#[cfg(test)]
mod tests;

use super::image;
use crate::{scripthook, title};
use std::sync::atomic::{
    AtomicU8, AtomicUsize,
    Ordering::{AcqRel, Acquire, Release},
};

const OFF: u8 = 0;
const ACCOUNT: u8 = 1;
const PASSED: u8 = 2;
static PHASE: AtomicU8 = AtomicU8::new(OFF);
static BASE: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn active() -> bool {
    PHASE.load(Acquire) != OFF
}

fn base() -> usize {
    BASE.load(Acquire)
}

const PLAYER: usize = 0x27E_D730;
const LOST: usize = 0x264_2FEA;
const LOADING: usize = 0x1F6_A7C0;
const SAME_NAME: usize = 0x2EB_F810;
const ROOM: usize = 0x77A_E264;

static UPDATE: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicUsize = AtomicUsize::new(0);
static HAND_OVER: AtomicUsize = AtomicUsize::new(0);
static SEARCH: AtomicUsize = AtomicUsize::new(0);

struct Hook {
    rva: usize,
    entry: &'static [u8],
    to: usize,
    original: &'static AtomicUsize,
}

// Whole position-independent instructions. Stop before the first RIP-relative
// operand (in particular the TLS index in the loading renderer).
fn hooks() -> [Hook; 7] {
    [
        Hook {
            rva: 0x27E_D280,
            entry: &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x80, 0xb9, 0x80, 0, 0, 0, 1],
            to: update as *const () as usize,
            original: &UPDATE,
        },
        Hook {
            rva: 0x41_E8C0,
            entry: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce],
            to: ready as *const () as usize,
            original: &READY,
        },
        Hook {
            rva: 0x4E3_10F0,
            entry: &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x70],
            to: hand_over as *const () as usize,
            original: &HAND_OVER,
        },
        Hook {
            rva: 0x55B_8B50,
            entry: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xcf],
            to: search as *const () as usize,
            original: &SEARCH,
        },
        flight::scenes_hook(),
        flight::create_hook(),
        shaders::hook(),
    ]
}

const CHECKS: &[(usize, &[u8])] = &[
    (
        PLAYER,
        &[0x48, 0x83, 0xec, 0x28, 0xe8, 0x57, 0xad, 0xb9, 0xfd, 0x84, 0xc0, 0x74, 9],
    ),
    (
        LOST - 5,
        &[0xe8, 0xd6, 0xb8, 0xdd, 0xfd, 0x89, 0xc1, 0xb0, 2, 0x84, 0xc9, 0x75, 0x0b],
    ),
    (0x21B_7092, &[0xe8, 0x29, 0x78, 0x26, 0xfe, 0x84, 0xc0, 0x75, 0x18]),
    (0x21B_75B8, &[0xe8, 0x03, 0x73, 0x26, 0xfe, 0x84, 0xc0, 0x75, 0x22]),
    (0x27E_9067, &[0xe8, 0x54, 0x58, 0xc3, 0xfd, 0x84, 0xc0, 0x75, 0x18]),
    (0x41_E8CC, &[0x48, 0x8b, 0x89, 0x90, 1, 0, 0]),
    (
        0x41_E8FA,
        &[0x89, 0x3c, 0x1e, 0x42, 0x83, 0x7c, 0x36, 0x18, 0, 0x0f, 0x95, 0xc0],
    ),
    (0x4E3_10FA, &[0x8b, 5, 0x2c, 0x7a, 0xfd, 1]),
    // Frame heap capacities, scene manager, current scene, streaming flag,
    // and subtraction of the two script times. Verify the RIP displacements
    // as well as the functions that use the corresponding data.
    (0xCC_81CD, &[0xc5, 0xf9, 0xd6, 5, 0x8b, 0x60, 0xae, 6]),
    (0x4C0_E630, &[0x48, 0x8b, 5, 0x91, 0xe4, 0xdd, 5]),
    (0x4DA_3590, &[0x8b, 5, 0x46, 0xf9, 0x25, 3, 0xc3]),
    (0x276_1077, &[0x8a, 5, 0xd0, 0x6c, 0x67, 7]),
    (0x1F6_8F41, &[0x8b, 5, 0x21, 0xa8, 0x9d, 8, 0x2b, 5, 0x23, 0xa8, 0x9d, 8]),
    (
        SAME_NAME,
        &[
            0x44, 0x8b, 2, 0xb8, 1, 0, 0, 0, 0x45, 0x85, 0xc0, 0x74, 0x11, 0x4c, 0x8b, 0x49, 8, 0x45, 0x39, 1, 0x75, 8,
            0x48, 0x8b, 1, 0x48, 0x89, 0x10, 0x31, 0xc0, 0xc3,
        ],
    ),
    (LOADING, &[0xe9, 0x0b, 0xbb, 1, 3]),
    (0x4F8_62D0, &[0x83, 0x3d, 0xf9, 0xdb, 0x4c, 2, 0, 0x0f, 0x95, 0xc0, 0xc3]),
    // Native argument guards load the hashes for GET_ALL_RESPAWN_ANIM_SCENES_FOR_TYPE and CREATE_ANIM_SCENE.
    (0x3C1_9196, &[0x48, 0xb9, 0xb5, 0x48, 0xeb, 0x1e, 0x40, 0x1a, 0x23, 0x57]),
    (0x4BF_318A, &[0x48, 0xb9, 0x78, 0x67, 0x19, 0xb1, 0x4f, 0xc1, 0x60, 0x6e]),
    (0x31_4240, &[0x4c, 0x8b, 0x2d, 0x29, 0xf7, 0x47, 6]),
    (0x92_ECA0, &[0x48, 0xff, 0x25, 0xf1, 0x4e, 0xe6, 5]),
];

// Only the file polling loops. Other sleeps post render work and must stay paced.
const POLLS: [usize; 8] = [
    0x1E1_011F, 0x1E1_018F, 0x1E1_01D7, 0x1E1_0287, 0x1C8_2BA3, 0x1C8_2C00, 0x1DE_F27D, 0x576_1A6B,
];

pub(crate) fn polling(place: usize, ms: u32) -> bool {
    matches!(ms, 1 | 2) && POLLS.contains(&place)
}

fn verified(hash: &str, size: usize, base: usize) -> bool {
    hash == title::BUILD
        && size == image::BYTES
        && base != 0
        && base.checked_add(size).is_some()
        && CHECKS.iter().all(|&(at, bytes)| image::matches(base, at, bytes))
        && POLLS.iter().all(|&end| {
            let mut call = [0; 5];
            image::read(base + end - 5, &mut call) && larp_loader::callhook::is_call_to(&call, end - 5, 0x92_ECA0)
        })
}

// All or none, including on a trampoline allocation failure. Never overwrite
// a later change while undoing ours.
unsafe fn apply(base: usize, sites: &[Hook], mut place: impl FnMut(&Hook) -> Result<(), String>) -> Result<bool, String> {
    if !sites.iter().all(|h| image::matches(base, h.rva, h.entry)) {
        return Ok(false);
    }
    let mut installed: Vec<(usize, Vec<u8>, &[u8])> = Vec::new();
    for h in sites {
        if let Err(why) = place(h) {
            for (addr, jump, entry) in installed.into_iter().rev() {
                // SAFETY: still single-threaded, checking exactly our own jump.
                unsafe { larp_loader::patch(addr, &jump, entry) }
                    .map_err(|e| format!("fast startup: {why}, rollback failed: {e}"))?;
            }
            tracing::warn!(%why, "fast startup: keeping original code");
            return Ok(false);
        }
        let addr = base + h.rva;
        let mut jump = vec![0; h.entry.len()];
        if !image::read(addr, &mut jump) || jump.first() != Some(&0xe9) {
            return Err(format!("fast startup: could not verify jump at +{:#x}", h.rva));
        }
        installed.push((addr, jump, h.entry));
    }
    Ok(true)
}

/// NVIDIA resolves its own imports during device setup, before our script
/// hook can be installed. Check the image both here and after mod setup.
pub(crate) fn before_device(hash: &str, base: usize, info: &larp_pe::ImageInfo) {
    if super::enabled("LARP_FAST_STARTUP")
        && verified(hash, info.size_of_image as usize, base)
        && hooks().iter().all(|h| image::matches(base, h.rva, h.entry))
    {
        crate::render::startup_profiles::arm();
    }
}

/// # Safety
/// Called once before title entry, with the verified, idle program.
pub(crate) unsafe fn install(hash: &str, base: usize, info: &larp_pe::ImageInfo) -> Result<(), String> {
    if !super::enabled("LARP_FAST_STARTUP") {
        crate::render::startup_profiles::finish();
        return Ok(());
    }
    if !scripthook::hooked() || scripthook::base() != base || !verified(hash, info.size_of_image as usize, base) {
        crate::render::startup_profiles::finish();
        tracing::warn!("fast startup: unexpected title code or unavailable script update");
        return Ok(());
    }
    // SAFETY: checked image and complete prologues above, before title entry.
    let placed = unsafe {
        apply(base, &hooks(), |h| {
            larp_loader::detour(base + h.rva, h.entry, &[], h.to, h.original).map_err(|e| e.to_string())
        })
    }
    .inspect_err(|_| crate::render::startup_profiles::finish())?;
    if placed {
        BASE.store(base, Release);
        PHASE.store(ACCOUNT, Release);
        scripthook::each_update(flight::tick);
        tracing::info!("fast startup: first load only (LARP_FAST_STARTUP=0 disables)");
    } else {
        crate::render::startup_profiles::finish();
        tracing::warn!("fast startup: another hook or unexpected entry, skipped");
    }
    Ok(())
}

fn loading() -> bool {
    // SAFETY: verified jump and boolean getter, on the script thread.
    unsafe { std::mem::transmute::<usize, extern "system" fn() -> u8>(base() + LOADING)() != 0 }
}

fn confirm(shown: u8, picker: u8, signal: u32) -> bool {
    shown & 1 != 0 && picker & 1 == 0 && signal == 0
}

extern "system" fn update(screen: usize) {
    // SAFETY: title's account screen object, still live after its update.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(usize)>(UPDATE.load(Acquire))(screen);
        if PHASE.load(Acquire) != ACCOUNT
            || screen == 0
            || !confirm(
                title::get(screen + 0x48),
                title::get(screen + 0x80),
                title::get(screen + 0x18),
            )
        {
            return;
        }
        let player = std::mem::transmute::<usize, extern "system" fn() -> usize>(base() + PLAYER);
        if player() != 0 && PHASE.compare_exchange(ACCOUNT, PASSED, AcqRel, Acquire).is_ok() {
            tequila_input::claim_virtual_pad();
            title::put(screen + 0x18, 0x3cca_f19bu32);
        }
    }
}

#[unsafe(naked)]
extern "system" fn ready(_devices: usize, _who: i32) -> u8 {
    core::arch::naked_asm!("mov r8, [rsp]", "jmp {check}", check = sym check_device)
}

extern "system" fn check_device(devices: usize, who: i32, caller: usize) -> u8 {
    // SAFETY: same object and indices used by the verified device query.
    unsafe {
        let original = std::mem::transmute::<usize, extern "system" fn(usize, i32) -> u8>(READY.load(Acquire));
        let answer = original(devices, who);
        if answer != 0 {
            return answer;
        }
        let phase = PHASE.load(Acquire);
        let from = caller.wrapping_sub(base());
        match phase {
            PASSED if from == LOST => 1,
            ACCOUNT if devices != 0 && (0..5).contains(&who) && idle_wait(from) => {
                let which: usize = title::get(devices + 0x190);
                if which == 0 {
                    return 0;
                }
                let index: i32 = title::get(which);
                if !(0..5).contains(&index) {
                    return 0;
                }
                let now: u32 = title::get(devices + who as usize * 0x50);
                title::put(devices + index as usize * 0x50 + 0x18, now);
                original(devices, who)
            }
            _ => 0,
        }
    }
}

// Only the pre-account input waits, never the controller modal itself.
fn idle_wait(from: usize) -> bool {
    matches!(from, 0x21B_7097 | 0x21B_75BD | 0x27E_906C)
}

fn missing_room(phase: u8, b: usize, c: usize, room: u32) -> bool {
    phase != OFF && b != 0 && c == 0 && room == 0
}

extern "system" fn hand_over(a: usize, b: usize, c: usize, d: usize) {
    // SAFETY: the loading renderer's upload path needs an allocated frame arena.
    unsafe {
        if active() && missing_room(PHASE.load(Acquire), b, c, title::get(base() + ROOM)) {
            return;
        }
        std::mem::transmute::<usize, extern "system" fn(usize, usize, usize, usize)>(HAND_OVER.load(Acquire))(a, b, c, d);
    }
}

fn last_named(entries: &[[u32; 3]], name: u32) -> Option<usize> {
    if name == 0 {
        return None;
    }
    if entries.len() >= 8 && is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 is available and each block holds exactly 24 words.
        return unsafe { last_eight(entries, name) };
    }
    entries.iter().rposition(|entry| entry[0] == name)
}

#[target_feature(enable = "avx2")]
unsafe fn last_eight(mut entries: &[[u32; 3]], name: u32) -> Option<usize> {
    use std::arch::x86_64::*;
    let want = _mm256_set1_epi32(name as i32);
    while let Some((rest, block)) = entries.split_last_chunk::<8>() {
        let words = block.as_ptr().cast::<__m256i>();
        let mask = |i| {
            // SAFETY: the three unaligned vectors cover the block exactly.
            let got = unsafe { _mm256_loadu_si256(words.add(i)) };
            _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(got, want))) as u32
        };
        // Only every third word is a name. The highest hit wins.
        let hits = (mask(0) | mask(1) << 8 | mask(2) << 16) & 0x249249;
        if hits != 0 {
            return Some(rest.len() + hits.ilog2() as usize / 3);
        }
        entries = rest;
    }
    entries.iter().rposition(|entry| entry[0] == name)
}

extern "system" fn search(list: usize, predicate: usize) -> u32 {
    // SAFETY: specialize only the checked equality predicate and its two
    // captures. All other visitors retain their own ordering and side effects.
    unsafe {
        if active() && list != 0 && predicate != 0 && title::get::<usize>(predicate + 0x50) == base() + SAME_NAME {
            let count: i32 = title::get(list + 0x2c);
            let entries: usize = title::get(list + 0x30);
            let captures = (predicate + 15) & !15;
            let out: usize = title::get(captures);
            let key: usize = title::get(captures + 8);
            if (1..=1_000_000).contains(&count) && entries != 0 && entries.is_multiple_of(4) && out != 0 && key != 0 {
                let all = std::slice::from_raw_parts(entries as *const [u32; 3], count as usize);
                if let Some(i) = last_named(all, title::get(key)) {
                    title::put(out, entries + i * 12);
                    return 0;
                }
                return 1;
            }
        }
        std::mem::transmute::<usize, extern "system" fn(usize, usize) -> u32>(SEARCH.load(Acquire))(list, predicate)
    }
}
