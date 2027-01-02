//! When the player was put somewhere else (or the camera cut there), and how long it took until what was wanted there had come.
use std::fmt::Write as _;

use super::{MIB, Summary, TOLD};

const SECOND: u64 = 1_000_000_000;
/// Metres in a second: faster than any plane.
pub(super) const LEAP: f64 = 300.0;
/// Two closer together than this are told of as one.
const APART: u64 = 3 * SECOND;
/// For so long is it followed, at the most.
const FOLLOWED: u64 = 120 * SECOND;
/// What is missing is the most within this time, and it has come when less than a tenth of that is left.
const WORST: u64 = 15 * SECOND;
const LEFT: f64 = 0.1;
/// Less than this much was missing: there is nothing to wait for.
const LITTLE: f64 = 4.0 * MIB;

impl Summary<'_> {
    pub(super) fn leaps(&mut self) {
        let Some(since) = self.played().first().map(|r| r.time) else { return };
        let mut leaps: Vec<(u64, f64)> = Vec::new();
        for w in self.j.rows("Place", ["x", "y", "z"]).windows(2).filter(|w| w[0].time >= since) {
            let way = (0..3).map(|i| (w[0].is[i].unwrap_or(f64::NAN) - w[1].is[i].unwrap_or(f64::NAN)).powi(2)).sum::<f64>().sqrt();
            let time = ((w[1].time - w[0].time) as f64 / 1e9).max(1e-3);
            if way / time < LEAP || way.is_nan() {
                continue;
            }
            match leaps.last_mut() {
                Some(last) if w[1].time - last.0 < APART => last.1 = last.1.max(way),
                _ => leaps.push((w[1].time, way)),
            }
        }
        if leaps.is_empty() {
            return;
        }
        self.title("Put somewhere else, or a cut of the camera to there");
        let missing: Vec<_> = self.j.rows("Textures", ["missing_waiting"]).iter().filter_map(|r| Some((r.time, r.is[0]?))).collect();
        let read: Vec<_> = self.j.rows("Reads", ["unpacked"]).iter().filter_map(|r| Some((r.time, r.is[0]?))).collect();
        let long: Vec<_> = self.j.rows("LongFrame", ["took"]).iter().filter_map(|r| Some((r.time, r.is[0]?))).collect();
        for (i, (at, way)) in leaps.iter().enumerate().take(2 * TOLD) {
            let until = leaps.get(i + 1).map_or(u64::MAX, |next| next.0).min(at + FOLLOWED);
            // (The record is made up to a second behind the leap itself.)
            let from = at.saturating_sub(SECOND);
            let own: Vec<_> = missing.iter().filter(|(time, _)| (from..until).contains(time)).collect();
            let worst = own.iter().filter(|(time, _)| *time < at + WORST).max_by(|a, b| a.1.total_cmp(&b.1));
            let come = match worst {
                None => "what was missing there is not known".to_owned(),
                Some((_, most)) if *most < LITTLE => "hardly a texture was missing there".to_owned(),
                Some((when, most)) => {
                    let there = own.iter().find(|(time, left)| time > when && *left < most * LEFT);
                    let took = there.map_or_else(|| format!("not all had come {:.0} s later", (own.last().map_or(*at, |r| r.0).saturating_sub(*at)) as f64 / 1e9), |(time, _)| format!("nine tenths of that had come after {:.0} s", (time - from) as f64 / 1e9));
                    format!("{:.0} MiB of textures were missing, {took}", most / MIB)
                }
            };
            let bytes = read.iter().filter(|(time, _)| (from..(at + WORST).min(until)).contains(time)).map(|r| r.1);
            let (least, most) = bytes.fold((f64::MAX, 0f64), |(least, most), n| (least.min(n), most.max(n)));
            let longest = long.iter().filter(|(time, _)| (from..(at + WORST).min(until)).contains(time)).map(|r| r.1).fold(0.0, f64::max);
            let longest = if longest > 0.0 { format!("the longest frame {:.0} ms", longest / 1e6) } else { "no long frame".to_owned() };
            says!(self, "  {}  {:.1} km away: {come}; {:.0} MiB read in the first {:.0} s, {longest}", self.clock(*at), way / 1000.0, (most - least).max(0.0) / MIB, ((at + WORST).min(until) - at) as f64 / 1e9);
        }
        if leaps.len() > 2 * TOLD {
            says!(self, "  and {} more", leaps.len() - 2 * TOLD);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::session;
    use crate::file::tests::raw;
    use crate::kinds::{LongFrame, Place, Reads, Textures};

    const S: u64 = 1_000_000_000;

    #[test]
    fn a_leap_is_told_with_what_came_after_it() {
        let place = |x| Place { x, y: 0.0, z: 0.0, speed: 0.0 };
        let textures = |mib: u64| Textures {
            wanted: 1,
            for_budget: 0,
            waiting: 0,
            on_their_way: 0,
            missing_for_budget: 0,
            missing_waiting: mib << 20,
            groups: 1,
            groups_held_back: 0,
            pressed: 0,
            reserve: 0,
            unread: 0,
        };
        let mut more = vec![raw(103 * S, 1, &LongFrame { shown: 1, took: S / 2, usual: S / 20, unexplained: 0 })];
        for s in 90..130u64 {
            more.push(raw(s * S, s, &place(if s < 102 { s as f64 * 20.0 } else { 9000.0 })));
            more.push(raw(s * S + 1, s, &textures(match s { 102..106 => 200, 106..110 => 50, _ => 3 })));
            more.push(raw(s * S + 2, s, &Reads { files: s, failed: 0, stored: 0, unpacked: s.min(110) << 27, waited: 0, longest: 0 }));
        }
        let text = super::super::of(&session(&more, true));
        assert!(text.contains("  7.0 km away: 200 MiB of textures were missing, nine tenths of that had come after 9 s; 1152 MiB read in the first 15 s, the longest frame 500 ms"), "{text}");
        let calm = super::super::of(&session(&more[1..20], true));
        assert!(!calm.contains("Put somewhere else"), "{calm}");
    }
}
