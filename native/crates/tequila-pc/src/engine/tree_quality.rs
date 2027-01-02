//! Tree detail and the transition from a mesh to a flat imposter, retail 1.0.2.1.
//!
//! The title multiplies only the imposter start by tree quality. Extending that
//! alone leaves a gap. A matched pair needs the same reach at creation, when
//! linked into the map, in the CPU threshold and in the far batch on the GPU.
//! Loading still uses the original threshold so the picture is available even
//! if the mesh streams in late. See also [`super::tree_fade`] for the fade width.
//!
//! Reach is fixed at startup because the map stores distances in each object.
//! The steps *between* meshes can change live. Only the 403 primary models get
//! finer steps. All near/far pairs with a picture share the handoff multiplier.
//!
//! **The gap by itself** (`LARP_TREE_GAP`, [`gap`]). The setting writes one number
//! (`+0x5eb78b8`: 1, 1, 1.5, 2 for low to ultra) and only the imposter start reads
//! it ([`HANDOFF`]). With High a tree is gone from where its mesh ends to half as
//! far again, with Ultra to twice as far. Without a longer reach that read takes
//! the title's own 1.0, so the picture begins where the mesh ends.
//! - The whole change above with reach 1 (`LARP_TREE_REACH=0`, or Medium at the
//!   start) does so at every quality, also for one raised during play.
//! - Where the whole change is refused, the one instruction is mended alone for
//!   who starts above Medium, after a check of its own surroundings.
//! - `LARP_TREE_GAP=0` leaves the title's instruction. Above its own quality trees
//!   then vanish again, so `settings/held.rs` holds it unless
//!   `LARP_TREES_ABOVE_RETAIL=1`. `=1` mends it alone at any quality too.
//! - A longer reach sets the same place to its own factor, whatever the switch says.
//!
//! Adapted from LarpSandwich Native (MochaMishu, trees.rs and tree_change.rs)
//! and larp-more-better (tree v10), both GPL-3.0-or-later. The gap mend alone is
//! adapted from Xiaohu v4.3.0 (larpxiaohu/xiaohu-launcher, `engine/tree_quality.rs`,
//! `XIAOHU_NATIVE_TREE_GAP`, GPL-3.0-or-later). EngineHook 3.4.0 (SavageCore and
//! contributors, GPL-3.0-or-later) mends the same place in its title fix "Trees at
//! every distance" (`sites/title-fixes.toml`, `tree_stand_in_factor`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use super::{image, patch_pair::SavedPatch, tree_keys};

/// The title build the offsets are of.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// The factor of the current tree quality (an `f32`).
const CURRENT: usize = 0x068b_d138;
/// The model table: the function that finds a handle's row, how many rows, the
/// rows, the hash table's size and the table.
const LOOKUP: usize = 0x0529_0f80;
const COUNT: usize = 0x0767_65a4;
const ROWS: usize = 0x0767_65a8;
const GROUPS: usize = 0x0767_65b0;
const MAP: usize = 0x0767_65b8;
const ROW_SIZE: usize = 0xe0;
const MODEL_MASK: u32 = 0x3f_ffff;
const HAS_IMPOSTER: usize = 0x24;
const BEGINS: usize = 0x58;
/// Retail 1.0 and the four tree quality factors (1, 1, 1.5, 2).
const ONE: usize = 0x05fc_6ed8;
const QUALITIES: usize = 0x0620_34b8;
/// What chooses a mesh by the distance, the pass bits of an object's bounds, and
/// two drawables' own distances.
const SCALAR: usize = 0x000b_0760;
const BOUNDS: usize = 0x0006_dfe0;
const DRAW: usize = 0x0557_9ce0;
const DRAW_ALT: usize = 0x04ed_f2b0;
/// `vmulss xmm0, xmm0, [CURRENT]` sets the imposter threshold each frame.
const HANDOFF: usize = 0x00dc_576f;
const STOCK: [u8; 8] = [0xc5, 0xfa, 0x59, 0x05, 0xc1, 0x79, 0xaf, 0x05];
/// `mov dword ptr [rsp + 48h], 1.0`: the last argument of the calls to [`SCALAR`].
const UNIT_ARG: [u8; 8] = [0xc7, 0x44, 0x24, 0x48, 0, 0, 0x80, 0x3f];
/// Map construction, group registration and the last step of linking a pair.
const SINGLE: usize = 0x0526_fd50;
const GROUP: usize = 0x0529_1600;
const LINK: usize = 0x0512_5910;
const LINK_WITH_DISTANCE: usize = 0x0026_4080;
/// The imposter factor getter and the virtual method that fills batch distances.
const IMPOSTER_FACTOR: usize = 0x04e6_7250;
const BATCH: usize = 0x04e6_5350;
const BATCH_SLOT: usize = 0x178;
const MARKS: usize = 0x33c;
const FAR_BATCH: u8 = 0x40;
/// Shared entity fields, followed by the group's per-tree distance.
const ARCHETYPE: usize = 0x20;
const MODEL: usize = 0x5c;
const END: usize = 0x88;
const LEVEL: usize = 0x96;
const EACH: usize = 0xe8;

static BASE: AtomicUsize = AtomicUsize::new(0);
static REACH: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
/// Whether pictures begin where the meshes end, whatever the quality.
static WHOLE: AtomicBool = AtomicBool::new(false);

/// Trees stay at every distance above the title's own quality. Settled by [`install`],
/// also where that could not change the steps between meshes.
pub(super) fn gap_closed() -> bool {
    WHOLE.load(Ordering::Acquire)
}

fn reach() -> f32 {
    f32::from_bits(REACH.load(Ordering::Relaxed))
}

fn multiplier(raw: Option<&str>) -> Option<f32> {
    match raw?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" | "stock" | "game" | "1" | "1x" => Some(1.0),
        "1.5" | "1.5x" => Some(1.5),
        "2" | "2x" => Some(2.0),
        _ => None,
    }
}

fn initial_reach(quality: Option<f64>, raw: Option<&str>) -> f32 {
    multiplier(raw).unwrap_or(match quality {
        Some(2.0) => 1.5,
        Some(3.0) => 2.0,
        _ => 1.0,
    })
}

fn constant(times: f32) -> usize {
    match times {
        1.5 => QUALITIES + 8,
        2.0 => QUALITIES + 12,
        _ => ONE,
    }
}

fn handoff(times: f32) -> [u8; 8] {
    let mut code = STOCK;
    code[4..].copy_from_slice(&((constant(times) - HANDOFF - 8) as u32).to_le_bytes());
    code
}

/// Mends the gap alone, or leaves it.
const GAP_SWITCH: &str = "LARP_TREE_GAP";
/// Low 0, medium 1, high 2, ultra 3: up to medium the title's factor is 1.
const MEDIUM: f64 = 1.0;

/// What the mend alone relies on: the title's 1.0 and its table of factors, the
/// instructions before and behind the multiplication, the one reader of what is
/// stored there, and the setting's write of the number it reads.
#[rustfmt::skip]
const GAP_GUARDS: &[(usize, &[u8])] = &[
    (ONE, &[0, 0, 128, 63]),
    (QUALITIES, &[0, 0, 128, 63, 0, 0, 128, 63, 0, 0, 192, 63, 0, 0, 0, 64]),
    (0x00dc_576b, &[0xc5, 0xb2, 0x59, 0xc0]),
    (HANDOFF, &STOCK),
    (0x00dc_577d, &[0xc5, 0xfa, 0x11, 0x05, 0xb3, 0x0f, 0x8b, 0x06]),
    (IMPOSTER_FACTOR, &[0xc5, 0xfa, 0x10, 0x05, 0xe0, 0xf4, 0x80, 0x02, 0xc3]),
    (0x05eb_78b8, &[0xc5, 0xfa, 0x11, 0x0d, 0x78, 0x58, 0xa0, 0x00]),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gap {
    /// Pictures begin where they do at Medium.
    Closed,
    /// The switch says no.
    TurnedOff,
    /// Medium or below at the start: there is no gap to mend.
    NotRaised,
}

/// `raw` is the switch's own word, `quality` what the player has at the start.
fn gap(raw: Option<&str>, quality: Option<f64>) -> Gap {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no" | "stock" | "game") => Gap::TurnedOff,
        Some("1" | "on" | "true" | "yes") => Gap::Closed,
        _ if quality.is_some_and(|q| q > MEDIUM) => Gap::Closed,
        _ => Gap::NotRaised,
    }
}

/// The mend alone, where the whole change is not in. Whether it is in now.
///
/// # Safety
/// As for [`install`].
unsafe fn close_gap(
    base: usize,
    gap: Gap,
    write: impl FnOnce(&Edit) -> Result<(), String>,
) -> Result<bool, String> {
    if gap != Gap::Closed {
        tracing::info!(
            "trees: where their pictures begin is left as the title has it ({GAP_SWITCH}: {gap:?})"
        );
        return Ok(false);
    }
    if let Some(&(at, _)) = GAP_GUARDS
        .iter()
        .find(|&&(at, old)| !image::matches(base, at, old))
    {
        tracing::warn!("trees: unexpected bytes at +{at:#x}, the gap before their pictures stays");
        return Ok(false);
    }
    let edit = Edit::Bytes(HANDOFF, STOCK, handoff(1.0));
    let result = write(&edit);
    if result.is_ok() && edit.installed(base) {
        tracing::info!(
            "trees: pictures begin where the meshes end at every quality ({GAP_SWITCH}=0: as the title has it)"
        );
        return Ok(true);
    }
    tracing::warn!(
        "trees: failed to change +{HANDOFF:#x} ({result:?}), the gap before their pictures stays"
    );
    // SAFETY: exclusive startup access to this verified, idle image.
    unsafe { undo(base, &edit) }?;
    Ok(false)
}

type Ptr = *const u8;
type Lookup = unsafe extern "win64" fn(u32) -> u32;
type Scalar = unsafe extern "win64" fn(*mut u32, *mut i32, Ptr, u32, u32, u32, f32, u32, u8, f32);
type Bounds = unsafe extern "win64" fn(Ptr, Ptr, Ptr, f32, *mut u16);
type Draw = unsafe extern "win64" fn(Ptr, *mut f32, *mut f32) -> u32;

#[inline]
unsafe fn field<T: Copy>(p: Ptr, offset: usize) -> T {
    unsafe { p.add(offset).cast::<T>().read_unaligned() }
}

/// The most of `requested` (1.5 or 2) by which the distances `d` between a
/// tree's meshes, `last` of them before the last mesh's end, can grow without
/// reaching that end; 1 for distances that make no sense.
#[inline]
fn best_fit(d: &[f32; 4], last: usize, requested: f32) -> f32 {
    if !(1..=3).contains(&last) || (requested != 1.5 && requested != 2.0) {
        return 1.0;
    }
    let mut prev = 0.0;
    for &at in &d[..=last] {
        if !at.is_finite() || at <= prev {
            return 1.0;
        }
        prev = at;
    }
    if requested == 2.0 && d[last - 1] * 2.0 < d[last] {
        2.0
    } else if d[last - 1] * 1.5 < d[last] {
        1.5
    } else {
        1.0
    }
}

/// Shared lookup for map entities and drawables. Retail looks up only the
/// low 22 bits of an archetype handle. Drawables also check the full handle.
#[inline]
unsafe fn imposter_row(base: usize, handle: u32, mask: u32) -> Option<Ptr> {
    // SAFETY: the title owns this table and its lookup for the life of the map.
    unsafe {
        if handle & MODEL_MASK == MODEL_MASK {
            return None;
        }
        let count = ((base + COUNT) as *const u32).read_volatile();
        let rows = ((base + ROWS) as *const Ptr).read_volatile();
        let groups = ((base + GROUPS) as *const u32).read_volatile();
        if rows.is_null()
            || !(1..=65535).contains(&count)
            || !groups.is_power_of_two()
            || ((base + MAP) as *const Ptr).read_volatile().is_null()
        {
            return None;
        }
        let lookup: Lookup = std::mem::transmute(base + LOOKUP);
        let id = lookup(handle);
        if id >= count {
            return None;
        }
        let row = rows.add(id as usize * ROW_SIZE);
        (field::<u32>(row, 0) & mask == handle & mask
            && field::<u8>(row, HAS_IMPOSTER) != 0
            && field::<u16>(row, 0x2a) == id as u16)
            .then_some(row)
    }
}

/// By how much the distances of the object `obj`'s meshes grow: 1 at the title's
/// own quality, for a model that is no tree and wherever the object's records do
/// not say what they should.
#[inline]
unsafe fn factor<const DETAIL: usize>(base: usize, obj: Ptr, mesh: Ptr, last: u32) -> f32 {
    if last == 0 || last > 3 || mesh.is_null() || obj.is_null() {
        return 1.0;
    }
    unsafe {
        let k = ((base + DETAIL) as *const f32).read_volatile();
        if (k != 1.5 && k != 2.0)
            || field::<Ptr>(obj, 8) != mesh
            || u32::from(field::<u8>(obj, 0x127) & 3) != last
        {
            return 1.0;
        }
        let handle = field::<u32>(obj, 0x100);
        let Some(row) = imposter_row(base, handle, u32::MAX) else {
            return 1.0;
        };
        if tree_keys::TREES
            .binary_search(&field::<u64>(row, 0x10))
            .is_err()
        {
            return 1.0;
        }
        for i in 0..4 {
            let present = field::<usize>(mesh, 0x50 + i * 8) != 0;
            if present != (i <= last as usize) {
                return 1.0;
            }
        }
        let d = field::<[f32; 4]>(mesh, 0x70);
        best_fit(&d, last as usize, k)
    }
}

// The three calls of [`SCALAR`] pass a constant 1 as the last argument and hold
// the object in a register: it goes in the argument's place.
#[unsafe(naked)]
unsafe extern "win64" fn ordinary<const DETAIL: usize>() {
    core::arch::naked_asm!("mov [rsp + 0x50], rbx", "jmp {}", sym scalar::<DETAIL>)
}

#[unsafe(naked)]
unsafe extern "win64" fn shared<const DETAIL: usize>() {
    core::arch::naked_asm!("mov [rsp + 0x50], rdi", "jmp {}", sym scalar::<DETAIL>)
}

#[unsafe(naked)]
unsafe extern "win64" fn reselect<const DETAIL: usize>() {
    core::arch::naked_asm!("mov [rsp + 0x50], r14", "jmp {}", sym scalar::<DETAIL>)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn scalar<const DETAIL: usize>(
    index: *mut u32,
    fade: *mut i32,
    mesh: Ptr,
    flags: u32,
    shift: u32,
    last: u32,
    distance: f32,
    forced: u32,
    lock: u8,
    obj: Ptr,
) {
    let base = BASE.load(Ordering::Acquire);
    unsafe {
        let original: Scalar = std::mem::transmute(base + SCALAR);
        let k = factor::<DETAIL>(base, obj, mesh, last);
        original(
            index, fade, mesh, flags, shift, last, distance, forced, lock, k,
        );
    }
}

unsafe extern "win64" fn bounds<const DETAIL: usize>(
    obj: Ptr,
    entity: Ptr,
    pass: Ptr,
    scale: f32,
    mask: *mut u16,
) {
    let base = BASE.load(Ordering::Acquire);
    unsafe {
        let original: Bounds = std::mem::transmute(base + BOUNDS);
        let last = u32::from(field::<u8>(obj, 0x127) & 3);
        if last != 0 && scale.is_finite() && scale > 0.0 {
            let k = factor::<DETAIL>(base, obj, field(obj, 8), last);
            if k == 2.0 && (scale * 2.0).is_finite() {
                original(obj, entity, pass, scale * 2.0, mask);
                if mask.read_unaligned() & 31 != 0 {
                    return;
                }
            }
            if k >= 1.5 && (scale * 1.5).is_finite() {
                original(obj, entity, pass, scale * 1.5, mask);
                if mask.read_unaligned() & 31 != 0 {
                    return;
                }
            }
        }
        original(obj, entity, pass, scale, mask);
    }
}

unsafe extern "win64" fn distances<const RVA: usize, const DETAIL: usize>(
    obj: Ptr,
    out: *mut f32,
    fades: *mut f32,
) -> u32 {
    let base = BASE.load(Ordering::Acquire);
    unsafe {
        let original: Draw = std::mem::transmute(base + RVA);
        let last = original(obj, out, fades);
        if (1..=3).contains(&last) {
            let k = factor::<DETAIL>(base, obj, field(obj, 8), last);
            if k > 1.0 {
                let d = out.cast::<[f32; 4]>().read_unaligned();
                let k = best_fit(&d, last as usize, k);
                if k > 1.0 {
                    for (i, &v) in d[..last as usize].iter().enumerate() {
                        out.add(i).write_unaligned(v * k);
                    }
                }
            }
        }
        last
    }
}

/// Only level zero is a near entity. The other levels include the groups
/// holding the pictures, whose outer culling distances must stay unchanged.
unsafe fn near_pair(base: usize, entity: Ptr) -> Option<(Ptr, Ptr)> {
    // SAFETY: these are the fields read by retail group registration.
    unsafe {
        if entity.is_null() || field::<u16>(entity, LEVEL) & 15 != 0 {
            return None;
        }
        let of = field::<Ptr>(entity, ARCHETYPE);
        if of.is_null() {
            return None;
        }
        imposter_row(base, field(of, MODEL), MODEL_MASK).map(|row| (of, row))
    }
}

/// The map stores truncated metres, but the far batch keeps fractions. Cover
/// the discarded fraction before multiplying. Small instances still use at
/// least the species' start. For large trees the picture is measured from the
/// sphere's surface and the mesh from its centre, with 10 m of solid overlap.
fn extended(end: u32, times: f32, begins: f32, radius: f32) -> u32 {
    if times <= 1.0 {
        return end;
    }
    let rounded = ((end as f32 + 1.0) * times).ceil() as u32;
    if !(0.0..=4000.0).contains(&begins) {
        return rounded;
    }
    let extra = if radius.is_finite() {
        (radius - 8.0).clamp(0.0, 40.0).ceil() as u32
    } else {
        0
    };
    rounded
        .max((begins * times).ceil() as u32)
        .saturating_add(extra)
}

/// At construction only. Preserve the group's extent and keep the per-tree
/// value representable in the 16 bits copied to a split tree at +0xba2bd3.
unsafe fn extend(base: usize, entity: *mut u8, grouped: bool, times: f32) {
    // SAFETY: the caller owns the new entity. Only groups have +0xe8.
    unsafe {
        let Some((of, row)) = near_pair(base, entity) else {
            return;
        };
        let far = field::<u16>(entity, END);
        let each = if grouped {
            field::<u32>(entity, EACH)
        } else {
            u32::from(far)
        };
        let Some(extent) = u32::from(far).checked_sub(each) else {
            return;
        };
        let min = field::<[f32; 3]>(of, 0x30);
        let max = field::<[f32; 3]>(of, 0x40);
        let radius = (0..3)
            .map(|i| (max[i] - min[i]).powi(2))
            .sum::<f32>()
            .sqrt()
            * 0.5;
        let now =
            extended(each, times, field(row, BEGINS), radius).min(u32::from(u16::MAX) - extent);
        entity
            .add(END)
            .cast::<u16>()
            .write_unaligned((now + extent) as u16);
        if grouped {
            entity.add(EACH).cast::<u32>().write_unaligned(now);
        }
    }
}

unsafe extern "win64" fn group(entity: *mut u8) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the builder has filled both distances, before group registration.
    unsafe {
        extend(base, entity, true, reach());
        super::tree_change::track(base, entity);
        let register: unsafe extern "win64" fn(*mut u8) = std::mem::transmute(base + GROUP);
        register(entity);
    }
}

unsafe extern "win64" fn single(entity: *mut u8, from: Ptr, map: Ptr, number: u32, more: usize) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: both the direct call and the table entry invoke this constructor.
    unsafe {
        let init: unsafe extern "win64" fn(*mut u8, Ptr, Ptr, u32, usize) =
            std::mem::transmute(base + SINGLE);
        init(entity, from, map, number, more);
        extend(base, entity, false, reach());
        super::tree_change::track(base, entity);
    }
}

/// +0x5125910 otherwise reloads the unscaled map distance. Give the adjusted
/// value to its final call so the parent also records the correct maximum.
unsafe extern "win64" fn link(entity: *mut u8, file: Ptr, parent: *mut u8, keep: u8) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the map builder supplies a file record and optional child/parent.
    unsafe {
        let filed = field::<f32>(file, 0x60);
        let has = if entity.is_null() {
            0.0
        } else {
            f32::from(field::<u16>(entity, END))
        };
        let mut distance = if keep != 0 && !entity.is_null() {
            filed.min(has)
        } else {
            filed
        };
        if !parent.is_null()
            && has > distance
            && let Some((of, _)) = near_pair(base, entity)
        {
            // A missing file distance would also undo the extension: the
            // final call falls back to the archetype at +0x2640b5.
            let original = if distance > 0.0 {
                distance
            } else {
                field::<f32>(of, 0x3c)
            };
            if original > 0.0 && has > original {
                distance = has;
            }
        }
        let bind: unsafe extern "win64" fn(*mut u8, f32, *mut u8, u16) =
            std::mem::transmute(base + LINK_WITH_DISTANCE);
        bind(entity, distance, parent, field(file, 0x5e));
    }
}

/// The fourth number scales the per-tree distances stored by the far group.
/// Preserve virtual dispatch for every other drawable using this call site.
unsafe extern "win64" fn batch(object: Ptr, out: *mut f32) -> *mut f32 {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: retail calls this slot with the object and four floats of storage.
    unsafe {
        let method = field::<usize>(field(object, 0), BATCH_SLOT);
        let fill: unsafe extern "win64" fn(Ptr, *mut f32) -> *mut f32 = std::mem::transmute(method);
        let result = fill(object, out);
        if method == base + BATCH && field::<u8>(object, MARKS) & FAR_BATCH != 0 {
            let scale = out.add(3);
            scale.write_unaligned(scale.read_unaligned() * reach());
        }
        result
    }
}

/// Only the streaming query removes our multiplier. Preserve the current
/// object draw scale and zoom, including changes made during play.
unsafe extern "win64" fn loading() -> f32 {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the original no-argument getter returns the frame's scaled factor.
    unsafe {
        let get: unsafe extern "win64" fn() -> f32 = std::mem::transmute(base + IMPOSTER_FACTOR);
        get() / reach()
    }
}

// Check the surroundings as well as every byte we change. Extra sites are
// irrelevant at stock reach and the corresponding hooks stay out entirely.
#[rustfmt::skip]
const GUARDS: &[(usize, &[u8])] = &[
    (ONE, &[0, 0, 128, 63]),
    (QUALITIES, &[0, 0, 128, 63, 0, 0, 128, 63, 0, 0, 192, 63, 0, 0, 0, 64]),
    (0x0556_43be, &[0x48, 0x8b, 0x15, 0xb3, 0x22, 0x11, 2]),
    (0x054e_4ae3, &[0xc5, 0xfa, 0xc2, 5, 0x34, 0x25, 0xae, 0, 1]),
    (LOOKUP, &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x8b, 0x05, 0x24, 0x56, 0x3e, 0x02]),
    (SCALAR, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]),
    (BOUNDS, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]),
    (DRAW, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0xc5, 0xf8, 0x57, 0xc0]),
    (DRAW_ALT, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28]),
    (0x0005_1be1, &[0x48, 0x89, 0xcb]),
    (0x0008_fe5e, &[0x48, 0x89, 0xcf]),
    (0x0509_3273, &[0x49, 0x89, 0xce]),
    (0x0005_1c76, &UNIT_ARG),
    (0x0008_ff16, &UNIT_ARG),
    (0x0509_3f36, &UNIT_ARG),
];

#[rustfmt::skip]
const REACH_GUARDS: &[(usize, &[u8])] = &[
    // Bounding box corners for the tree's radius.
    (0x000b_615d, &[0xc4, 0xc1, 0x78, 0x28, 0x46, 0x40, 0xc4, 0xc1, 0x78, 0x5c, 0x46, 0x30]),
    // Single constructor and the two stores of level and distance.
    (SINGLE, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28]),
    (0x0526_fda2, &[0x66, 0x41, 0x89, 0x8e, 0x96, 0, 0, 0, 0x66, 0x41, 0x89, 0x86, 0x88, 0, 0, 0]),
    // Group creation, registration and the test for an imposter.
    (0x0529_068e, &[0x66, 0x89, 0x8e, 0x88, 0, 0, 0]),
    (0x0529_06bc, &[0x89, 0x8e, 0xe8, 0, 0, 0]),
    (0x0529_0a8a, &[0x48, 0x89, 0xf1]),
    (GROUP, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78]),
    (0x0529_162e, &[0xf6, 0x81, 0x96, 0, 0, 0, 0x0f]),
    (0x0529_164b, &[0x48, 0x8b, 0x51, 0x20]),
    (0x0529_165c, &[0x44, 0x8b, 0x52, 0x5c]),
    (0x0529_1772, &[0x41, 0x80, 0x7f, 0x24, 0, 0x74, 0xb0]),
    // A split inherits +0xe8 at +0x88. Scaling it again would double the reach.
    (0x00ba_2bd3, &[0x0f, 0xb7, 0x83, 0xe8, 0, 0, 0, 0x48, 0x89, 0xd9, 0x66, 0x89, 0x86, 0x88, 0, 0, 0]),
    // Map linking: both branches, including the optional min(file, current).
    (0x023d_0d26, &[0x4c, 0x89, 0xfa, 0x49, 0x89, 0xc0, 0xc4, 0x62, 0x70, 0xf7, 0x4e, 0x24, 0x4c, 0x89, 0xe1]),
    (LINK, &[0x45, 0x84, 0xc9, 0x75, 0x0f, 0xc5, 0xfa, 0x10, 0x4a, 0x60, 0x44, 0x0f, 0xb7, 0x4a, 0x5e, 0xe9, 0x5c, 0xe7, 0x13, 0xfb,
             0x0f, 0xb7, 0x81, 0x88, 0, 0, 0, 0xc5, 0xfa, 0x10, 0x4a, 0x60, 0xc5, 0xfa, 0x2a, 0xc0, 0xc5, 0xf2, 0x5d, 0xc8, 0xeb, 0xe0]),
    (LINK_WITH_DISTANCE, &[0x48, 0x85, 0xc9, 0x0f, 0x84, 0x40, 0x01, 0, 0, 0x0f, 0xb7, 0x81, 0x96, 0, 0, 0]),
    (0x0026_40b5, &[0x48, 0x8b, 0x41, 0x20, 0xc5, 0xfa, 0x10, 0x48, 0x3c]),
    (0x0026_40e9, &[0x66, 0x44, 0x89, 0x91, 0x88, 0, 0, 0]),
    // Frame factor write, CPU/shadow threshold, and getter used by streaming.
    (0x00dc_577d, &[0xc5, 0xfa, 0x11, 0x05, 0xb3, 0x0f, 0x8b, 0x06]),
    (0x04e6_721f, &[0xc5, 0xfa, 0x10, 0x71, 0x58, 0xe8, 0x27, 0, 0, 0, 0xc5, 0xfa, 0x59, 0xc6]),
    (IMPOSTER_FACTOR, &[0xc5, 0xfa, 0x10, 0x05, 0xe0, 0xf4, 0x80, 0x02, 0xc3]),
    // Four-float batch method, marks, fourth component, dispatch and upload.
    (BATCH, &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x50]),
    (0x04e6_53a1, &[0x0f, 0xb6, 0x87, 0x3c, 0x03, 0, 0]),
    (0x04e6_5474, &[0xc4, 0xe3, 0x79, 0x21, 0xc6, 0x30]),
    (0x035a_412c, &[0x4c, 0x89, 0xf9, 0x49, 0x8b, 0x07]),
    (0x035a_4138, &[0xc4, 0xc1, 0x79, 0x6f, 0x04, 0x24, 0x49, 0x8b, 0x46, 0x10, 0xc5, 0xfa, 0x7f, 0x40, 0x58]),
];

const NEIGHBORS: &[(usize, usize)] = &[
    (0x0646_d1e0, 0x04e6_56e0),
    (0x0646_d850, 0x04e6_56e0),
    (0x0646_deb0, 0x04ed_f480),
];

enum Edit {
    Call(usize, [u8; 5], usize),
    Virtual(usize, [u8; 6], usize),
    Bytes(usize, [u8; 8], [u8; 8]),
}

/// The loader can reach a hook directly or via a tail jump through [rip+0].
fn relay(hook: usize) -> [u8; 14] {
    let mut stub = [0u8; 14];
    stub[..2].copy_from_slice(&[0xff, 0x25]);
    stub[6..].copy_from_slice(&hook.to_le_bytes());
    stub
}

impl Edit {
    fn call(at: usize, original: usize, hook: usize) -> Self {
        let mut bytes = [0xe8; 5];
        bytes[1..].copy_from_slice(&(original as i32 - at as i32 - 5).to_le_bytes());
        Self::Call(at, bytes, hook)
    }

    /// This edit where [`super::tree_change`] has already put its hook `theirs`: a rollback then
    /// restores that hook. Any other code keeps the retail check, which refuses it.
    fn after(self, base: usize, theirs: usize) -> Self {
        match self {
            Self::Call(at, stock, ours) if Self::Call(at, stock, theirs).installed(base) => {
                let mut live = [0; 5];
                let old = if image::read(base + at, &mut live) {
                    live
                } else {
                    stock
                };
                Self::Call(at, old, ours)
            }
            Self::Bytes(at, _, new) if image::matches(base, at, &theirs.to_le_bytes()) => {
                Self::Bytes(at, theirs.to_le_bytes(), new)
            }
            other => other,
        }
    }

    fn original(&self) -> (usize, &[u8]) {
        match self {
            Self::Call(at, old, _) => (*at, old),
            Self::Virtual(at, old, _) => (*at, old),
            Self::Bytes(at, old, _) => (*at, old),
        }
    }

    unsafe fn apply(&self, base: usize) -> Result<(), String> {
        // SAFETY: preflight checked the entire instruction or slot and its
        // surroundings. The virtual call needs a six-byte call + nop.
        unsafe {
            match *self {
                Self::Call(at, old, hook) => larp_loader::call_site(base + at, &old, hook),
                Self::Virtual(at, old, hook) => {
                    larp_loader::call_stub(base + at, &old, &relay(hook))
                }
                Self::Bytes(at, old, new) => larp_loader::patch(base + at, &old, &new),
            }
        }
        .map_err(|e| e.to_string())
    }

    fn installed(&self, base: usize) -> bool {
        let (at, old) = self.original();
        match self {
            Self::Bytes(_, _, new) => image::matches(base, at, new),
            Self::Call(_, _, hook) | Self::Virtual(_, _, hook) => {
                let mut call = [0; 6];
                if !image::read(base + at, &mut call[..old.len()])
                    || call[0] != 0xe8
                    || (old.len() == 6 && call[5] != 0x90)
                {
                    return false;
                }
                let offset = i32::from_le_bytes([call[1], call[2], call[3], call[4]]);
                let target = (base + at + 5).wrapping_add_signed(offset as isize);
                target == *hook || image::matches(target, 0, &relay(*hook))
            }
        }
    }
}

// Select the source RVA once. The common path reads CURRENT directly with
// no override check or extra pointer load per object.
#[rustfmt::skip]
fn selectors<const DETAIL: usize>(base: usize) -> Vec<Edit> {
    let slot = |at, original: usize, hook: usize| Edit::Bytes(at, (base + original).to_le_bytes(), hook.to_le_bytes());
    vec![
        Edit::call(0x0005_1c8c, SCALAR, ordinary::<DETAIL> as *const () as usize),
        Edit::call(0x0008_ff2c, SCALAR, shared::<DETAIL> as *const () as usize),
        Edit::call(0x0509_3f4a, SCALAR, reselect::<DETAIL> as *const () as usize),
        Edit::call(0x04ec_70d1, BOUNDS, bounds::<DETAIL> as *const () as usize),
        Edit::call(0x0557_9b17, BOUNDS, bounds::<DETAIL> as *const () as usize),
        slot(0x0646_d1e8, DRAW, distances::<DRAW, DETAIL> as *const () as usize),
        slot(0x0646_d858, DRAW, distances::<DRAW, DETAIL> as *const () as usize),
        slot(0x0646_deb8, DRAW_ALT, distances::<DRAW_ALT, DETAIL> as *const () as usize),
    ]
}

#[rustfmt::skip]
fn edits(base: usize, times: f32, detail: Option<f32>) -> Vec<Edit> {
    let mut edits = match detail {
        Some(1.0) => Vec::new(),
        Some(1.5) => selectors::<{ QUALITIES + 8 }>(base),
        Some(2.0) => selectors::<{ QUALITIES + 12 }>(base),
        _ => selectors::<CURRENT>(base),
    };
    if times > 1.0 {
        let map = [
            Edit::call(0x0529_0a8d, GROUP, group as *const () as usize),
            Edit::call(0x00a5_de36, SINGLE, single as *const () as usize),
            Edit::Bytes(0x0620_8230, (base + SINGLE).to_le_bytes(), (single as *const () as usize).to_le_bytes()),
            Edit::call(0x023d_0d35, LINK, link as *const () as usize),
        ];
        match super::tree_change::hooks(base) {
            Some([group, single, link]) => edits.extend(
                map.into_iter().zip([group, single, single, link]).map(|(edit, theirs)| edit.after(base, theirs)),
            ),
            None => edits.extend(map),
        }
        edits.extend([
            Edit::call(0x0556_436d, IMPOSTER_FACTOR, loading as *const () as usize),
            Edit::Virtual(0x035a_4132, [0xff, 0x90, 0x78, 0x01, 0, 0], batch as *const () as usize),
        ]);
    }
    edits.push(Edit::Bytes(HANDOFF, STOCK, handoff(times)));
    edits
}

/// [`edits`], without the one of [`HANDOFF`] where the switch leaves the gap. A
/// longer reach needs its other half there, so the switch has no say in it.
fn plan(base: usize, times: f32, detail: Option<f32>, gap: Gap) -> Vec<Edit> {
    let mut edits = edits(base, times, detail);
    if !whole(times, gap) {
        edits.retain(|edit| edit.original().0 != HANDOFF);
    }
    edits
}

/// Whether the whole change has each picture begin where its mesh ends.
fn whole(times: f32, gap: Gap) -> bool {
    times > 1.0 || gap != Gap::TurnedOff
}

fn mismatch(base: usize, times: f32, edits: &[Edit]) -> Option<usize> {
    let extra = if times > 1.0 { REACH_GUARDS } else { &[] };
    GUARDS
        .iter()
        .chain(extra)
        .copied()
        .chain(edits.iter().map(Edit::original))
        .find_map(|(at, old)| (!image::matches(base, at, old)).then_some(at))
        .or_else(|| {
            NEIGHBORS.iter().find_map(|&(at, target)| {
                (!image::matches(base, at, &(base + target).to_le_bytes())).then_some(at)
            })
        })
}

/// Puts back what `edit` replaced, if anything else is there now.
///
/// # Safety
/// Exclusive startup access to the verified, idle image.
unsafe fn undo(base: usize, edit: &Edit) -> Result<(), String> {
    let (at, old) = edit.original();
    if image::matches(base, at, old) {
        return Ok(());
    }
    let saved = SavedPatch {
        addr: base + at,
        orig: old.to_vec(),
    };
    // SAFETY: by contract.
    unsafe { saved.restore() }.map_err(|e| format!("trees: rollback at +{at:#x}: {e}"))
}

/// Commit both sides together. On a refusal, include the current site in the
/// rollback in case the loader wrote it but readback failed.
unsafe fn apply_all(
    base: usize,
    times: f32,
    edits: &[Edit],
    mut write: impl FnMut(&Edit) -> Result<(), String>,
) -> Result<bool, String> {
    if let Some(at) = mismatch(base, times, edits) {
        tracing::warn!("trees: unexpected bytes at +{at:#x}, leaving quality at retail");
        return Ok(false);
    }
    for (i, edit) in edits.iter().enumerate() {
        let result = write(edit);
        if result.is_ok() && edit.installed(base) {
            continue;
        }
        let at = edit.original().0;
        tracing::warn!("trees: failed to change +{at:#x} ({result:?}), restoring retail distances");
        for prior in edits[..=i].iter().rev() {
            // SAFETY: exclusive startup access to this verified, idle image.
            unsafe { undo(base, prior) }?;
        }
        return Ok(false);
    }
    Ok(true)
}

fn supported(hash: &str) -> bool {
    hash.eq_ignore_ascii_case(BUILD)
}

/// # Safety
/// `base` is the verified, relocated image. Settings are loaded and no title
/// code can run until the entire change and its settings gate are in place.
///
/// Whether the whole change is in, and with it the group slots. [`gap_closed`]
/// says whether trees are safe above the title's own quality.
pub(super) unsafe fn install(hash: &str, base: usize) -> Result<bool, String> {
    WHOLE.store(false, Ordering::Release);
    if !supported(hash) {
        tracing::warn!("trees: not this title build, their quality stays the title's own");
        return Ok(false);
    }
    let quality = larp_game::settings::SETTINGS
        .iter()
        .find(|s| s.key == "tree_quality")
        .and_then(|s| crate::settings::wanted(s.target));
    let times = initial_reach(quality, std::env::var("LARP_TREE_REACH").ok().as_deref());
    let detail = multiplier(std::env::var("LARP_TREE_DISTANCE").ok().as_deref());
    let gap = gap(std::env::var(GAP_SWITCH).ok().as_deref(), quality);
    // SAFETY: startup contract above.
    let (on, whole) = unsafe { install_or_mend(base, times, detail, gap) }?;
    WHOLE.store(whole, Ordering::Release);
    Ok(on)
}

/// Whether the whole change is in, and whether the gap is closed with it or alone.
unsafe fn install_or_mend(
    base: usize,
    times: f32,
    detail: Option<f32>,
    gap: Gap,
) -> Result<(bool, bool), String> {
    // SAFETY: as for `install`. A refused change left every byte as it was.
    unsafe {
        if install_at(base, times, detail, gap)? {
            return Ok((true, whole(times, gap)));
        }
        Ok((false, close_gap(base, gap, |e| e.apply(base))?))
    }
}

unsafe fn install_at(
    base: usize,
    times: f32,
    detail: Option<f32>,
    gap: Gap,
) -> Result<bool, String> {
    let edits = plan(base, times, detail, gap);
    // SAFETY: verified image, before any of the hooks can run.
    let on = unsafe { apply_all(base, times, &edits, |e| e.apply(base)) }?;
    if on {
        REACH.store(times.to_bits(), Ordering::Relaxed);
        BASE.store(base, Ordering::Release);
        let detail = detail.map_or_else(|| "live tree_quality".to_owned(), |k| format!("{k}x"));
        tracing::info!(
            "trees: 3D reach {times}x, mesh detail {detail}, stock imposter loading distance, gap before pictures {}",
            if whole(times, gap) {
                "closed"
            } else {
                "as the title has it (LARP_TREE_GAP=0)"
            }
        );
    }
    Ok(on)
}

#[cfg(test)]
#[path = "trees_tests.rs"]
mod tests;
