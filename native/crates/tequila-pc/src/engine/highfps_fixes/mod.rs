//! What the title does once a frame by a fixed amount, as if every frame were a
//! thirtieth of a second, made to follow the time that passed.
//!
//! Each fix has a switch of its own, on unless it says `0`:
//!
//! | switch | what it is for |
//! | --- | --- |
//! | `LARP_FIX_WATER_STEP` | shallow water: waves, currents and foam ([`water_step`]) |
//! | `LARP_FIX_ROPE_STEP` | ropes and cables ([`rope_step`]) |
//! | `LARP_FIX_DROP_FADE` | rain drops on wet surfaces ([`drop_fade`]) |
//! | `LARP_FIX_FADE_TIME` | things that fade in and out as they load ([`fade_time`]) |
//! | `LARP_FIX_PHOTO_FLASH` | the flash of the phone's camera ([`photo_flash`]) |
//!
//! At 30 frames a second and below each of them leaves the title's own numbers,
//! so the picture is the one it was made for. Every place a fix needs is compared
//! before the first of them is written. Where one differs, or a write is refused,
//! that fix is left out whole and the title runs as it did.
//!
//! The places and the method are from EngineHook (GPL-3.0-or-later), written anew for Native.

mod beat;
mod drop_fade;
mod fade_time;
mod photo_flash;
mod rope_step;
#[cfg(test)]
mod tests;
mod water_step;

use std::sync::atomic::AtomicUsize;

use larp_loader::DetourError;

use super::image;
use super::patch_pair::SavedPatch;

/// The title's frame in seconds: 1/30 as it writes it in its own code.
const TITLE_FRAME: f32 = f32::from_bits(0x3D08_8889);

/// A place of the title's code and the bytes that must be there.
#[derive(Clone, Copy)]
struct Place {
    at: usize,
    bytes: &'static [u8],
}

const fn place(at: usize, bytes: &'static [u8]) -> Place {
    Place { at, bytes }
}

/// What is written over a [`Place`].
#[derive(Clone, Copy)]
enum Change {
    /// A direct call goes to ours instead, which has its signature.
    Call(usize),
    /// Whole instructions become a call of ours, which does their work too and
    /// leaves every register the code behind them reads.
    Inline(usize),
    /// A function starts with ours, which can call it through the place given.
    Entry(usize, &'static AtomicUsize),
    /// A function is never run again: ours does all of it.
    Whole(usize),
}

/// A jump to `ours` from anywhere, which needs no register.
fn jump_to(ours: usize) -> [u8; 14] {
    let mut code = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&ours.to_le_bytes());
    code
}

/// # Safety
/// The title is mapped at `base` and none of it runs. `change` keeps to the
/// contract of its kind at `place`.
unsafe fn write(base: usize, place: Place, change: Change) -> Result<(), DetourError> {
    let at = base + place.at;
    // SAFETY: by contract. The loader compares the bytes once more.
    unsafe {
        match change {
            Change::Call(ours) => {
                let old = place.bytes.try_into().map_err(|_| DetourError::OtherCode(at))?;
                larp_loader::call_site(at, old, ours)
            }
            Change::Inline(ours) => larp_loader::call_stub(at, place.bytes, &jump_to(ours)),
            Change::Entry(ours, title) => larp_loader::detour(at, place.bytes, &[], ours, title),
            Change::Whole(ours) => larp_loader::replace(at, place.bytes, ours),
        }
    }
}

/// Compares `read` and every place of `changes`, and only then writes. `Ok(())`
/// says all of it is in, the text why nothing is.
///
/// # Safety
/// As [`write`], for each of `changes`.
unsafe fn put_in(base: usize, read: &[Place], changes: &[(Place, Change)]) -> Result<(), String> {
    let places = read.iter().chain(changes.iter().map(|(place, _)| place));
    for place in places {
        if !image::matches(base, place.at, place.bytes) {
            return Err(format!("unexpected code at title+{:#x}", place.at));
        }
    }
    for (done, &(place, change)) in changes.iter().enumerate() {
        // SAFETY: by contract.
        if let Err(why) = unsafe { write(base, place, change) } {
            for (place, _) in changes[..done].iter().rev() {
                let saved = SavedPatch {
                    addr: base + place.at,
                    orig: place.bytes.to_vec(),
                };
                // SAFETY: written above, and still nothing of the title runs.
                unsafe { saved.restore() }
                    .map_err(|worse| format!("{why}, and it could not be undone: {worse}"))?;
            }
            return Err(why.to_string());
        }
    }
    Ok(())
}

/// # Safety
/// The title of this build is mapped at `base` and nothing of it runs yet. The
/// fixes that share a place with one of these ([`super::water_step`],
/// [`super::fade_in`]) are in already.
pub(super) unsafe fn install(base: usize) {
    type Fix = (&'static str, &'static str, unsafe fn(usize) -> Result<(), String>);
    let fixes: [Fix; 5] = [
        ("LARP_FIX_WATER_STEP", "shallow water", water_step::install),
        ("LARP_FIX_ROPE_STEP", "ropes", rope_step::install),
        ("LARP_FIX_DROP_FADE", "rain drops", drop_fade::install),
        ("LARP_FIX_FADE_TIME", "fades", fade_time::install),
        ("LARP_FIX_PHOTO_FLASH", "photo flash", photo_flash::install),
    ];
    for (switch, what, install) in fixes {
        if !super::enabled(switch) {
            continue;
        }
        // SAFETY: by contract.
        match unsafe { install(base) } {
            Ok(()) => tracing::info!("high frame rates: {what} by the clock ({switch}=0: as the title)"),
            Err(why) => tracing::warn!("high frame rates: {what} left as the title has it: {why}"),
        }
    }
}
