//! What the summary says of the drive with the game's files: when it finished nothing for a while, which frames were long meanwhile, and what it had to do.
use std::collections::HashMap;
use std::fmt::Write as _;

use super::{MIB, Part, Row, Summary, TOLD, Witness, grown, middle, spread};

/// Reads that end so close together, in nanoseconds, were held up by the same stop.
const TOGETHER: u64 = 20_000_000;
/// Without the drive's own count: that many reads, each so long at the drive, are a stop.
const READS: usize = 3;
const STOOD: f64 = 200e6;

/// The drive finished nothing for so long, up to `end`.
#[derive(Clone, Copy)]
pub(super) struct Stop {
    end: u64,
    took: f64,
    waiting: Option<f64>,
    /// How fast it answered meanwhile, asked how it is.
    answered: Option<f64>,
}

impl Stop {
    /// When it began and ended.
    pub(super) fn times(&self) -> (u64, u64) {
        (self.end.saturating_sub(self.took as u64), self.end)
    }

    /// How much of the time from `from` to `to` it takes.
    fn within(&self, from: f64, to: f64) -> f64 {
        let end = self.end as f64;
        (to.min(end) - from.max(end - self.took)).max(0.0)
    }
}

impl Summary<'_> {
    /// Every stop, by the drive's own count. A file that is older than that count has them by the reads that stood.
    pub(super) fn stops(&mut self) -> (Vec<Stop>, bool) {
        let counted = self.j.kinds.iter().any(|kind| kind.name == "DriveStop");
        let rows = self.rows("DriveStop", ["took", "waiting", "answered"]);
        if counted {
            return (rows.iter().filter_map(|r| Some(Stop { end: r.time, took: r.is[0]?, waiting: r.is[1], answered: r.is[2] })).collect(), true);
        }
        let mut reads: Vec<_> = self.rows("SlowRead", ["disk"]).into_iter().filter(|r| r.is[0] >= Some(STOOD)).collect();
        reads.sort_by_key(|r| r.time);
        let stops = reads.chunk_by(|a, b| b.time - a.time <= TOGETHER).filter(|own| own.len() >= READS);
        let stop = |own: &[Row<1>]| Stop { end: own[0].time, took: own.iter().filter_map(|r| r.is[0]).fold(0.0, f64::max), waiting: None, answered: None };
        (stops.map(stop).collect(), false)
    }

    /// For how much of a frame that ended then the drive finished nothing.
    pub(super) fn stood(stops: &[Stop], end: u64, took: f64) -> f64 {
        stops.iter().map(|s| s.within(end as f64 - took, end as f64)).sum()
    }

    /// The stops, and what they did to the frames.
    pub(super) fn drive(&mut self) {
        let (stops, counted) = self.stops();
        // (What it stood while the world was not there yet nobody sees.)
        let since = self.played().first().map_or(0, |r| r.time);
        let stops: Vec<_> = stops.into_iter().filter(|s| s.end >= since).collect();
        if stops.is_empty() {
            return;
        }
        let long: Vec<_> = self.rows("LongFrame", ["took", "usual"]).into_iter().filter_map(|r| Some((r.time, r.is[0]?, r.is[1]?))).collect();
        let made_long = |s: &Stop| long.iter().filter(|(end, took, usual)| s.within(*end as f64 - took, *end as f64) >= (took - usual) / 2.0).map(|l| l.1).fold(0.0, f64::max);
        self.title("When the SSD with the game's files finished nothing");
        let all: f64 = stops.iter().map(|s| s.took).sum();
        let (least, most) = stops.iter().fold((f64::MAX, 0.0), |(l, m): (f64, f64), s| (l.min(s.took), m.max(s.took)));
        says!(self, "{} times it had something to do and finished none of it, for {:.0} to {:.0} ms, {:.1} s in all.", stops.len(), least / 1e6, most / 1e6, all / 1e9);
        if !counted {
            says!(self, "(Worked out from reads that stood and ended together: this file is older than the look at the SSD itself.)");
        }
        let hit = stops.iter().filter(|s| made_long(s) > 0.0).count();
        if counted {
            self.events(Part::Ssd, "times the SSD finished nothing for 100 ms", stops.len() as f64, Witness::Asked("DriveStop"));
            self.events(Part::Ssd, "of them made a frame long", hit as f64, Witness::Asked("DriveStop"));
            self.one_of(Part::Ssd, "ms the SSD stood", all / 1e6 / self.minutes_in_world, "a minute", Witness::Asked("DriveStop"));
        }
        says!(self, "{hit} of them made a frame long. In the others no frame was.");
        let answers = middle(stops.iter().filter_map(|s| s.answered).collect());
        // (The first question of a session takes longer than any other, so one or two say nothing of what is usual.)
        let asked: Vec<_> = self.rows("DriveHealth", ["asked"]).iter().filter_map(|r| r.is[0]).collect();
        let usual = if asked.len() < 3 { "what is usual is not known: it was asked too seldom".to_owned() } else { format!("usually {:.1}", middle(asked) / 1e6) };
        if !answers.is_nan() {
            says!(
                self,
                "Asked meanwhile how it is, it answered in {:.1} ms ({usual}). If that is about the same, the SSD is there and only its reads and writes stand still.",
                answers / 1e6
            );
        }
        let work = self.rows("DriveWork", ["read", "written"]);
        let mut worst = stops.clone();
        worst.sort_by(|a, b| b.took.total_cmp(&a.took));
        says!(self, "The longest:");
        for s in worst.iter().take(TOLD) {
            let mut line = format!("  {}  {:.0} ms", self.clock(s.end), s.took / 1e6);
            if let Some(waiting) = s.waiting {
                let _ = write!(line, ", {waiting:.0} waited");
            }
            // The whole seconds before it began.
            let before = &work[..work.partition_point(|r| (r.time as f64) <= s.end as f64 - s.took)];
            if let [.., a, b] = before
                && let ([Some(read), Some(written)], [Some(read_then), Some(written_then)]) = (a.is, b.is)
            {
                let each = |more: f64| more / MIB / ((b.time - a.time) as f64 / 1e9).max(1e-3);
                let _ = write!(line, "; the second before {:.0} MiB were read and {:.1} written", each(read_then - read), each(written_then - written));
            }
            let frame = made_long(s);
            let _ = write!(line, "{}", if frame > 0.0 { format!("; a frame of {:.0} ms", frame / 1e6) } else { String::new() });
            says!(self, "{line}");
        }
    }

    /// Lines for the other areas.
    pub(super) fn drives_work(&mut self, since: u64) -> Vec<String> {
        let mut lines = Vec::new();
        let rows = self.rows("DriveWork", ["read", "written", "reads", "writes", "reading", "writing", "idle"]);
        if let Some([read, written, reads, writes, reading, writing, idle]) = grown(&rows, since) {
            let time = rows.last().map_or(0, |r| r.time).saturating_sub(since) as f64;
            let each = |time: f64, n: f64| time / 1e6 / n.max(1.0);
            self.state(Part::Ssd, "the whole PC: a read took the SSD", each(reading, reads), "ms");
            self.state(Part::Ssd, "the whole PC: the SSD had something to do", 100.0 * (1.0 - idle / time.max(1.0)).clamp(0.0, 1.0), "%");
            lines.push(format!(
                "The whole PC read {:.0} MiB from the SSD with the game's files and wrote {:.0}. A read took it {:.2} ms, a write {:.2}. It had something to do {:.0} % of the time.",
                read / MIB,
                written / MIB,
                each(reading, reads),
                each(writing, writes),
                100.0 * (1.0 - idle / time.max(1.0)).clamp(0.0, 1.0)
            ));
        }
        let rows = self.rows("DriveHealth", ["temperature", "warning", "spare", "used", "errors", "asked"]);
        if let Some(last) = rows.last() {
            let warm = spread(&rows, 0, 0).map_or("of unknown warmth".into(), |[least, _, most]| format!("{least:.0} to {most:.0} °C"));
            let [_, warning, spare, used, errors, _] = last.is.map(|n| n.unwrap_or(f64::NAN));
            let warns = if warning > 0.0 { format!("It warns (number {warning:.0})!") } else { "It warns of nothing.".into() };
            lines.push(format!("That SSD says of itself: {warm}, {used:.0} % of its life used, {spare:.0} % of its spare room left, {errors:.0} errors. {warns}"));
        }
        let rows = self.rows("ProgramFiles", ["program", "read", "written"]);
        let mut kinds: HashMap<u64, [f64; 2]> = HashMap::new();
        for r in rows.iter().filter(|r| r.time >= since) {
            let of = kinds.entry(r.is[0].unwrap_or(0.0) as u64).or_default();
            (0..2).for_each(|i| of[i] += r.is[i + 1].unwrap_or(0.0));
        }
        let mut kinds: Vec<_> = kinds.into_iter().map(|(kind, of)| (of[0] + of[1], of, self.name("program", kind as f64))).filter(|k| k.0 >= MIB).collect();
        kinds.sort_by(|a, b| b.0.total_cmp(&a.0));
        if !kinds.is_empty() {
            let kinds: Vec<_> = kinds.iter().take(5).map(|(_, [read, written], name)| format!("{name} {:.0} and {:.0}", read / MIB, written / MIB)).collect();
            lines.push(format!("MiB read and written by programs, also from Windows' copy in memory or over the net: {}.", kinds.join(", ")));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::super::of;
    use super::super::tests::session;
    use crate::UNKNOWN;
    use crate::file::tests::raw;
    use crate::kinds::{DriveHealth, DriveStop, DriveWork, LongFrame, ProgramFiles};

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    #[test]
    fn a_drive_that_stands_is_named_as_what_made_a_frame_long() {
        let mut more = Vec::new();
        for s in 20..=180u64 {
            more.push(raw(s * S, s, &DriveWork { read: s * (50 << 20), written: s << 20, reads: s * 100, writes: s * 10, reading: s * 20 * MS, writing: s * 5 * MS, idle: s * 900 * MS, waiting: 0 }));
        }
        for (at, asked) in [(20, 11), (80, 4), (140, 4)] {
            more.push(raw(at * S, 1, &DriveHealth { temperature: 41.0, warning: 0, spare: 100.0, used: 2.0, errors: 0, asked: asked * MS }));
        }
        more.push(raw(100 * S, 1, &ProgramFiles { program: 1, read: 3 << 20, written: 40 << 20 }));
        // One in which a frame waits, one in which none does, one whose question had no answer.
        more.push(raw(100 * S + 400 * MS, 1, &DriveStop { took: 440 * MS, waiting: 9, answered: 5 * MS, temperature: 44.0 }));
        more.push(raw(120 * S + 400 * MS, 1, &DriveStop { took: 300 * MS, waiting: 2, answered: UNKNOWN, temperature: f64::NAN }));
        more.push(raw(100 * S + 420 * MS, 7, &LongFrame { shown: 7, took: 370 * MS, usual: 50 * MS, unexplained: 320 * MS }));
        more.push(raw(150 * S, 9, &LongFrame { shown: 9, took: 200 * MS, usual: 50 * MS, unexplained: 150 * MS }));
        more.sort_by_key(|r| r.time);
        let text = of(&session(&more, true));
        for said in [
            "1  mostly the SSD, which finished nothing meanwhile (320 ms lost in all)",
            "1  mostly unexplained (150 ms lost in all)",
            "unexplained 320 ms; the SSD finished nothing for 350 ms of it",
            "2 times it had something to do and finished none of it, for 300 to 440 ms, 0.7 s in all.",
            "1 of them made a frame long",
            "it answered in 5.0 ms (usually 4.0)",
            "440 ms, 9 waited; the second before 50 MiB were read and 1.0 written; a frame of 370 ms",
            "The whole PC read 8000 MiB from the SSD with the game's files and wrote 160. A read took it 0.20 ms, a write 0.50.",
            "41 to 41 °C, 2 % of its life used, 100 % of its spare room left, 0 errors. It warns of nothing.",
            "program 1 3 and 40.",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("NaN"), "{text}");
        more.retain(|r| r.kind != <DriveHealth as crate::kinds::Kind>::NUMBER);
        let text = of(&session(&more, true));
        assert!(text.contains("it answered in 5.0 ms (what is usual is not known") && !text.contains("NaN"), "{text}");
    }
}
