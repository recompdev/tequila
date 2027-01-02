//! What the picture is made of, and what it had to do without.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use tequila_journal::{note, wants};

use crate::render;

/// Why the upscaler had to begin anew.
pub(super) const LOST: [&str; 5] = ["the engine asked for it", "a frame before the last", "a few frames further", "many frames further (a film, a menu)", "a bad number beside the picture"];
/// How it stands with generated pictures.
pub(super) const GENERATES: [&str; 5] = ["none are asked for", "they are made", "the maker's library makes and shows them", "none in cutscenes", "not to be had (the fact says why)"];
/// A step of more frames is a long one. (As `render/dlss_resets.rs` has it.)
const SHORT: u64 = 8;
/// So many reasons of Ray Reconstruction's are kept apart, and all others count for the last.
const REASONS: usize = 16;

/// How often each sort of work was left out, in the order of the kind's fields.
static LEFT_OUT: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
static PICTURES: AtomicU64 = AtomicU64::new(0);
static BY_RAYS: AtomicU64 = AtomicU64::new(0);
static ANEW: [AtomicU64; LOST.len()] = [const { AtomicU64::new(0) }; LOST.len()];
static WITHOUT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
/// Asked for, made and how it stands.
static STANDS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static WHY_NONE: Mutex<String> = Mutex::new(String::new());
/// The engine's own that were shown, and generated ones.
static SHOWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Frames that got none: nothing to make them from, after a cut, it went wrong.
static NONE_FOR: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(super) fn sample() {
    if wants::<tequila_journal::kinds::PictureSize>()
        && let Some((width, height)) = crate::settings::picture()
    {
        let now = render::facts::now([width, height], None);
        let [drawn_width, drawn_height] = now.drawn_for.map_or([tequila_journal::UNKNOWN; 2], |[w, h, ..]| [w, h].map(u64::from));
        note!(PictureSize { width: width.into(), height: height.into(), drawn_width, drawn_height, generated: now.generated_each.into() });
    }
    if let Some(files) = render::figures::files() {
        let [finer, coarser, came_to_nothing, shown, way, longest] = files.changes();
        note!(FileTextures { finer, coarser, came_to_nothing, shown, way: way * 1000, longest_way: longest * 1000 });
    }
    let of = |n: &AtomicU64| n.load(Relaxed);
    let [no_program, targets, state, arguments, no_rays, raw_shadows, vipt] = LEFT_OUT.each_ref().map(of);
    note!(LeftOut { no_program, targets, state, arguments, no_rays, raw_shadows, vipt });
    if of(&PICTURES) > 0 {
        let [asked, back, short, long, bad_numbers] = ANEW.each_ref().map(of);
        note!(Upscaled { pictures: of(&PICTURES), asked, back, short, long, bad_numbers, by_rays: of(&BY_RAYS) });
    }
    if wants::<tequila_journal::kinds::WithoutRays>() {
        for (reason, (_, times)) in WITHOUT.lock().unwrap_or_else(PoisonError::into_inner).iter().enumerate() {
            note!(WithoutRays { reason: reason as u64, times: *times });
        }
    }
    let [asked, made, stands] = STANDS.each_ref().map(|n| u64::from(n.load(Relaxed)));
    let ([own, generated], [nothing, cut, failed]) = (SHOWN.each_ref().map(of), NONE_FOR.each_ref().map(of));
    note!(Generated { asked, made, stands, own, generated, nothing, cut, failed });
}

/// Which field a line of the recorder's about work it leaves out belongs to.
fn sort_of(call: &str) -> Option<usize> {
    ["no pipeline", "targets", "state", "arguments", "no rays", "raw shadows", "its light is VIPT's"].iter().position(|why| call.strip_prefix("LEFT OUT (").and_then(|rest| rest.strip_suffix(')')) == Some(why))
}

pub(super) fn left_out(call: &str) {
    if let Some(sort) = sort_of(call) {
        LEFT_OUT[sort].fetch_add(1, Relaxed);
    }
}

/// Why the upscaler begins anew with the picture of `frame`, by the numbers of [`LOST`], and how many frames lie between it and the last.
fn anew(frame: u64, last: Option<u64>, asked: bool, bad_number: bool) -> Option<(usize, u64)> {
    let step = last.map_or(1, |last| frame.abs_diff(last));
    let gap = match last {
        Some(last) if step > 1 && frame < last => Some(1),
        _ if step > SHORT => Some(3),
        _ if step > 1 => Some(2),
        _ => None,
    };
    let why = if asked { Some(0) } else { gap.or(bad_number.then_some(4)) };
    why.map(|why| (why, step))
}

/// The upscaler makes a picture of `frame`; the one before was of `last`.
pub(super) fn upscaled(frame: u64, last: Option<u64>, asked: bool, bad_number: bool) {
    PICTURES.fetch_add(1, Relaxed);
    if let Some((why, frames)) = anew(frame, last, asked, bad_number) {
        ANEW[why].fetch_add(1, Relaxed);
        note!(HistoryLost { why: why as u64, frames });
    }
}

pub(super) fn by_rays() {
    BY_RAYS.fetch_add(1, Relaxed);
}

/// Counts a reason, and says its number if it is a new one.
fn reason(all: &mut Vec<(String, u64)>, why: &str) -> Option<usize> {
    if let Some(known) = all.iter_mut().find(|known| known.0 == why) {
        known.1 += 1;
        return None;
    }
    if all.len() == REASONS {
        all[REASONS - 1].1 += 1;
        return None;
    }
    let why = if all.len() == REASONS - 1 { "any other reason" } else { why };
    all.push((why.to_owned(), 1));
    Some(all.len() - 1)
}

/// Ray Reconstruction does without something, or leaves a picture to the upscaler.
pub(super) fn without_rays(why: &str) {
    let new = reason(&mut WITHOUT.lock().unwrap_or_else(PoisonError::into_inner), why);
    if let Some(number) = new {
        let said = WITHOUT.lock().unwrap_or_else(PoisonError::into_inner)[number].0.clone();
        tequila_journal::fact(&format!("Ray Reconstruction without, reason {number}"), &said);
    }
}

/// So many generated pictures are asked for to a frame, and `made` has how many are made or why none. `elsewhere`: a library makes and shows them.
pub(super) fn generates(asked: u32, made: &Result<u32, String>, elsewhere: bool) {
    let stands = match made {
        _ if asked == 0 => 0,
        Ok(0) => 3,
        Ok(_) if elsewhere => 2,
        Ok(_) => 1,
        Err(why) => {
            let mut said = WHY_NONE.lock().unwrap_or_else(PoisonError::into_inner);
            if *said != *why {
                tequila_journal::fact("no generated pictures", why);
                why.clone_into(&mut said);
            }
            4
        }
    };
    for (to, n) in STANDS.iter().zip([asked, made.as_ref().map_or(0, |n| *n), stands]) {
        to.store(n, Relaxed);
    }
}

pub(super) fn shown(own: u32, generated: u32) {
    SHOWN[0].fetch_add(own.into(), Relaxed);
    SHOWN[1].fetch_add(generated.into(), Relaxed);
}

/// A frame got none though they are made: 0: nothing to make them from, 1: just after a cut, 2: it went wrong.
pub(super) fn none_for_this(why: usize) {
    NONE_FOR[why].fetch_add(1, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_out_is_known_by_its_line() {
        let said = ["no pipeline", "targets", "state", "arguments", "no rays", "raw shadows", "its light is VIPT's"].map(|why| sort_of(&format!("LEFT OUT ({why})")));
        assert_eq!(said, [0, 1, 2, 3, 4, 5, 6].map(Some));
        assert_eq!([sort_of("copy"), sort_of("LEFT OUT (something new)")], [None; 2]);
        // They are the recorder's own words: another one there would go uncounted.
        let recorder = include_str!("../render/recorder.rs");
        let all: Vec<_> = recorder.split("\"LEFT OUT (").skip(1).filter_map(|rest| rest.split_once('"')).map(|(why, _)| format!("LEFT OUT ({why}")).collect();
        assert!(all.len() >= 8 && all.iter().all(|line| sort_of(line).is_some()), "{all:?}");
    }

    #[test]
    fn the_upscaler_begins_anew_for_one_reason() {
        let of = |frame, last, asked, bad| anew(frame, last, asked, bad);
        assert_eq!([of(5, None, false, false), of(6, Some(5), false, false), of(6, Some(6), false, false)], [None; 3]);
        assert_eq!([of(8, Some(6), false, false), of(5, Some(8), false, true), of(1200, Some(5), false, false)], [Some((2, 2)), Some((1, 3)), Some((3, 1195))]);
        assert_eq!([of(9, Some(8), false, true), of(9, Some(8), true, true), of(5, None, true, false)], [Some((4, 1)), Some((0, 1)), Some((0, 1))]);
    }

    #[test]
    fn reasons_are_told_once_and_counted() {
        let mut all = Vec::new();
        assert_eq!([reason(&mut all, "a"), reason(&mut all, "a"), reason(&mut all, "b")], [Some(0), None, Some(1)]);
        let more: Vec<_> = (0..40).filter_map(|n| reason(&mut all, &format!("reason {n}"))).collect();
        assert_eq!((more.len(), all.len(), &*all[REASONS - 1].0, all[REASONS - 1].1, all[0].1), (REASONS - 2, REASONS, "any other reason", 40 - 13, 2));
    }
}
