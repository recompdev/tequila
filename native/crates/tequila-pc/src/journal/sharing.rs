//! Which of the engine's own textures would have the same memory, on paper: a plan is made from the frames that are watched ([`crate::render::lives`]),
//! and every further one shows whether it would have gone wrong. Nothing shares anything.
//!
//! A place in the plan has room for its largest texture, and all that are in it take turns within the frame. A texture that breaks the rules is told of
//! ([`WrongShare`]) and never planned with again, so what is left at the end is what held in every frame somebody looked at. That is one a second: what
//! goes wrong in between nobody sees.
use std::collections::{HashMap, HashSet};

use tequila_journal::note;

use crate::render::lives::{How, InFrame};

/// For the file: how it would have gone wrong.
pub(super) const WHY: [&str; 5] =
    ["what was in it is read", "it begins in an unknown way", "it is written first, not cleared", "it works beside the main queue", "it is needed at the same time as another"];
const READ: u64 = 0;
const UNCLEAR: u64 = 1;
const WRITTEN: u64 = 2;
const BESIDE: u64 = 3;
const TOGETHER: u64 = 4;
/// A frame of fewer lists is no picture of the world: nothing new is planned from it.
const LISTS: u32 = 30;

struct Member {
    id: u32,
    bytes: u64,
    /// From where to where it was needed in all frames so far, in parts of the frame.
    span: (f64, f64),
    /// So many watched frames had it since it is in the plan.
    held: u64,
}

/// Something that would have gone wrong. `other`: the one it shares with, if it has to do with that one (0: it has not).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wrong {
    id: u32,
    other: u32,
    bytes: u64,
    why: u64,
    held: u64,
}

#[derive(Default)]
pub(super) struct Plan {
    places: Vec<Vec<Member>>,
    barred: HashMap<u32, u64>,
    frames: u64,
    wrong: [u64; 2],
}

/// Why this texture cannot share, by its own doing. `strict`: only one that is cleared can.
fn against(t: &InFrame, strict: bool) -> Option<u64> {
    match t.begins {
        _ if t.aside => Some(BESIDE),
        How::Reads => Some(READ),
        How::Named => Some(UNCLEAR),
        How::Writes if strict => Some(WRITTEN),
        _ => None,
    }
}

fn part(t: &InFrame, lists: u32) -> (f64, f64) {
    let of = |place: u32| f64::from(place) / f64::from(lists.max(1));
    (of(t.first), of(t.last + 1))
}

impl Plan {
    /// Plan `number` (0: only what is cleared first, 1: also what is written first) and a whole frame that was watched. `there`: all textures, and bytes.
    pub(super) fn look(&mut self, number: u64, there: &[(u32, u64)], own: &HashMap<u32, &InFrame>, lists: u32) {
        let strict = number == 0;
        let here: HashSet<u32> = there.iter().map(|t| t.0).collect();
        self.places.iter_mut().for_each(|place| place.retain(|m| here.contains(&m.id)));
        self.barred.retain(|id, _| here.contains(id));
        for w in self.check(own, lists, strict) {
            note!(WrongShare { plan: number, target: w.id.into(), other: w.other.into(), bytes: w.bytes, why: w.why, held: w.held });
        }
        if lists >= LISTS {
            self.grow(there, own, lists, strict);
        }
        // (One alone shares with nobody.)
        let shared = || self.places.iter().filter(|place| place.len() > 1);
        note!(SharePlan {
            plan: number,
            textures: shared().map(|place| place.len() as u64).sum(),
            bytes: shared().flatten().map(|m| m.bytes).sum(),
            places: shared().count() as u64,
            need: shared().map(|place| room(place)).sum(),
            frames: self.frames,
            wrong: self.wrong[0],
            wrong_bytes: self.wrong[1],
            barred: self.barred.len() as u64,
            barred_bytes: self.barred.values().sum()
        });
    }

    /// Texture `id` was unused for long, and now what was in it is read: whoever had its memory meanwhile would have spoilt that.
    pub(super) fn is_read_after_all(&mut self, number: u64, id: u32) {
        for place in &mut self.places {
            let Some(at) = place.iter().position(|m| m.id == id) else { continue };
            let m = place.remove(at);
            // (Alone in its place it had to fear nobody.)
            if !place.is_empty() {
                note!(WrongShare { plan: number, target: id.into(), other: 0, bytes: m.bytes, why: READ, held: m.held });
                self.wrong = [self.wrong[0] + 1, self.wrong[1] + m.bytes];
            }
            self.barred.insert(id, m.bytes);
        }
        self.places.retain(|place| !place.is_empty());
    }

    /// What of the plan would have gone wrong in this frame. Those textures leave it for good.
    fn check(&mut self, own: &HashMap<u32, &InFrame>, lists: u32, strict: bool) -> Vec<Wrong> {
        self.frames += 1;
        let mut all = Vec::new();
        for place in self.places.iter_mut().filter(|place| place.len() > 1) {
            let mut wrong: Vec<Wrong> = Vec::new();
            let mut now: Vec<(&InFrame, &Member)> = Vec::new();
            for m in place.iter() {
                let Some(t) = own.get(&m.id) else { continue };
                match against(t, strict) {
                    Some(why) => wrong.push(Wrong { id: m.id, other: 0, bytes: m.bytes, why, held: m.held }),
                    None => now.push((t, m)),
                }
            }
            now.sort_by_key(|(t, _)| (t.first, t.last));
            // (The smaller one of two that meet goes: that costs the plan less.)
            let mut before: Option<(&InFrame, &Member)> = None;
            for (t, m) in now {
                let Some((b, bm)) = before.filter(|(b, _)| t.first <= b.last) else {
                    before = Some((t, m));
                    continue;
                };
                let (goes, stays) = if m.bytes < bm.bytes { (m, bm) } else { (bm, m) };
                wrong.push(Wrong { id: goes.id, other: stays.id, bytes: goes.bytes, why: TOGETHER, held: goes.held });
                before = Some(if stays.id == m.id { (t, m) } else { (b, bm) });
            }
            place.retain(|m| !wrong.iter().any(|w| w.id == m.id));
            all.append(&mut wrong);
        }
        for w in &all {
            self.barred.insert(w.id, w.bytes);
            self.wrong = [self.wrong[0] + 1, self.wrong[1] + w.bytes];
        }
        for m in self.places.iter_mut().flatten() {
            if let Some(t) = own.get(&m.id) {
                let (first, last) = part(t, lists);
                (m.span, m.held) = ((m.span.0.min(first), m.span.1.max(last)), m.held + 1);
            }
        }
        self.places.retain(|place| !place.is_empty());
        all
    }

    /// Textures of this frame that are not in the plan get a place, the largest first: the one where most is saved.
    fn grow(&mut self, there: &[(u32, u64)], own: &HashMap<u32, &InFrame>, lists: u32, strict: bool) {
        let planned: HashSet<u32> = self.places.iter().flatten().map(|m| m.id).collect();
        let mut new: Vec<(u32, u64, &InFrame)> = there.iter().filter_map(|&(id, bytes)| Some((id, bytes, *own.get(&id)?))).collect();
        new.retain(|(id, _, t)| !planned.contains(id) && !self.barred.contains_key(id) && against(t, strict).is_none());
        new.sort_by_key(|&(id, bytes, _)| (std::cmp::Reverse(bytes), id));
        for (id, bytes, t) in new {
            let span = part(t, lists);
            // (Two that only touch are apart in this frame, for no list has both.)
            let free = |place: &&mut Vec<Member>| place.iter().all(|m| span.1 <= m.span.0 || m.span.1 <= span.0);
            let best = self.places.iter_mut().filter(free).max_by_key(|place| room(place).min(bytes));
            let member = Member { id, bytes, span, held: 0 };
            match best {
                Some(place) => place.push(member),
                None => self.places.push(vec![member]),
            }
        }
    }
}

/// The memory of a place.
fn room(place: &[Member]) -> u64 {
    place.iter().map(|m| m.bytes).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTS: u32 = 100;

    fn frame(of: &[(u32, u32, u32, How)]) -> Vec<InFrame> {
        of.iter().map(|&(id, first, last, begins)| InFrame { id, first, last, begins, lists: 1, aside: false }).collect()
    }

    fn by_id(frame: &[InFrame]) -> HashMap<u32, &InFrame> {
        frame.iter().map(|t| (t.id, t)).collect()
    }

    fn places(plan: &Plan) -> Vec<Vec<u32>> {
        plan.places.iter().map(|place| place.iter().map(|m| m.id).collect()).collect()
    }

    #[test]
    fn who_takes_turns_gets_one_place() {
        use How::*;
        let there = [(1, 100), (2, 80), (3, 60), (4, 40), (5, 20)];
        let own = frame(&[(1, 0, 9, Fresh), (2, 10, 19, Writes), (3, 5, 14, Fresh), (4, 30, 39, Fresh), (5, 50, 59, Reads)]);
        let (mut strict, mut loose) = (Plan::default(), Plan::default());
        strict.look(0, &there, &by_id(&own), LISTS);
        loose.look(1, &there, &by_id(&own), LISTS);
        assert_eq!(places(&strict), [vec![1], vec![3, 4]], "2 is not cleared, 5 is read");
        assert_eq!(places(&loose), [vec![1, 2], vec![3, 4]]);
        assert_eq!(room(&loose.places[0]), 100);
        // One is read after a long time without a use: that is told if it had shared.
        loose.is_read_after_all(1, 4);
        loose.is_read_after_all(1, 77);
        assert_eq!((places(&loose), loose.wrong), (vec![vec![1, 2], vec![3]], [1, 40]));
        // One that went leaves its place.
        loose.look(1, &there[..3], &by_id(&own), LISTS);
        assert_eq!(places(&loose), [vec![1, 2], vec![3]]);
    }

    #[test]
    fn what_breaks_the_plan_is_told_once_and_left_out_for_good() {
        use How::*;
        let there = [(1, 100), (2, 80), (3, 60)];
        let mut plan = Plan::default();
        let good = frame(&[(1, 0, 9, Fresh), (2, 10, 19, Fresh), (3, 30, 39, Fresh)]);
        plan.look(0, &there, &by_id(&good), LISTS);
        assert_eq!(places(&plan), [vec![1, 2, 3]]);
        assert!(plan.check(&by_id(&good), LISTS, true).is_empty());
        // 2 is there while 1 is, and the smaller one goes; 3 is read before anything is written.
        let bad = frame(&[(1, 0, 12, Fresh), (2, 10, 19, Fresh), (3, 30, 39, Reads)]);
        let mut wrong = plan.check(&by_id(&bad), LISTS, true);
        wrong.sort_by_key(|w| w.id);
        assert_eq!(wrong, [Wrong { id: 2, other: 1, bytes: 80, why: TOGETHER, held: 1 }, Wrong { id: 3, other: 0, bytes: 60, why: READ, held: 1 }]);
        plan.look(0, &there, &by_id(&good), LISTS);
        assert_eq!(places(&plan), [vec![1]]);
        assert_eq!((plan.wrong, plan.barred.len()), ([2, 140], 2));
    }

    #[test]
    fn one_that_is_not_in_the_frame_keeps_its_turn() {
        use How::*;
        let there = [(1, 100), (2, 80), (3, 60)];
        let mut plan = Plan::default();
        plan.look(0, &there, &by_id(&frame(&[(1, 0, 9, Fresh), (2, 10, 19, Fresh)])), LISTS);
        plan.look(0, &there, &by_id(&frame(&[(1, 0, 9, Fresh), (3, 15, 25, Fresh)])), LISTS);
        assert_eq!(places(&plan), [vec![1, 2], vec![3]], "3 would meet 2 as soon as that is there again");
        // The few lists of a menu make no plan.
        let mut plan = Plan::default();
        plan.look(0, &there, &by_id(&frame(&[(1, 0, 1, Fresh), (2, 2, 3, Fresh)])), 4);
        assert!(plan.places.is_empty());
    }
}
