//! What the summary says of the way of a texture: from the game's wish until the card had it, and where the time went.
use std::collections::HashMap;
use std::fmt::Write as _;

use super::{MIB, Part, Row, Summary, TOLD, Witness, clock, middle};
use crate::file::Journal;

/// The parts of the way, in their order.
const STAGES: [&str; 5] =
    ["asked for, until the engine queued it", "queued, until its reads were handed out", "waiting for one of the threads that read", "being read and unpacked", "laid out, until the card had it"];
const FIELDS: [&str; 12] = ["texture", "had", "gets", "levels", "bytes", "reads", "refused", "asked", "queued", "waited", "read", "card"];

struct Way {
    /// When it was there.
    time: u64,
    texture: u64,
    had: f64,
    gets: f64,
    /// All levels its file has. (The engine counts in steps of its own, of which there are fewer.)
    levels: f64,
    bytes: f64,
    refused: f64,
    stages: [f64; 5],
}

impl Way {
    fn of(r: &Row<12>) -> Option<Way> {
        let known = |at: usize| r.is[at].unwrap_or(0.0);
        Some(Way { time: r.time, texture: r.is[0]? as u64, had: known(1), gets: r.is[2]?, levels: known(3), bytes: known(4), refused: known(6), stages: std::array::from_fn(|i| known(7 + i)) })
    }

    fn all(&self) -> f64 {
        self.stages.iter().sum()
    }

    fn said(&self) -> String {
        let [asked, queued, waited, read, card] = self.stages.map(|ns| format!("{:.0}", ns / 1e6));
        let refused = if self.refused > 0.0 { format!(" ({:.0} times not now)", self.refused) } else { String::new() };
        format!("{:.0} ms: asked for {asked}{refused}, queued {queued}, waited for a thread {waited}, read {read}, to the card {card}; {:.1} MiB", self.all() / 1e6, self.bytes / MIB)
    }
}

/// How large a texture is when all of it is there. (Only of those that were once coarser than wanted.)
fn sizes(journal: &Journal) -> HashMap<u64, [f64; 3]> {
    let rows = journal.rows("TextureChange", ["texture", "levels", "width", "height"]);
    rows.iter().filter_map(|r| Some((r.is[0]? as u64, [r.is[1]?, r.is[2]?, r.is[3]?]))).collect()
}

/// So many levels of it, of so many.
fn size(sizes: &HashMap<u64, [f64; 3]>, texture: u64, has: f64, levels: Option<f64>) -> String {
    match sizes.get(&texture) {
        _ if has < 1.0 => "nothing".into(),
        Some(&[steps, width, height]) => {
            let levels = levels.unwrap_or(steps);
            let [w, h] = [width, height].map(|side| (side / (levels - has).max(0.0).exp2()).max(1.0));
            format!("{w:.0}x{h:.0}")
        }
        None => format!("{has:.0} levels"),
    }
}

impl Summary<'_> {
    pub(super) fn ways(&mut self) {
        let since = self.played().first().map_or(0, |r| r.time);
        let rows = self.rows("TextureWay", FIELDS);
        // (Those that were on the card already, or became coarser, had no way.)
        let mut all: Vec<Way> = rows.iter().filter(|r| r.time >= since).filter_map(Way::of).filter(|w| w.bytes > 0.0).collect();
        if all.is_empty() {
            return;
        }
        self.title("The way of a texture from its file to the screen");
        all.sort_by(|a, b| b.all().total_cmp(&a.all()));
        let slow = &all[..all.len().div_ceil(10)];
        let bytes: f64 = all.iter().map(|w| w.bytes).sum();
        let usual = middle(all.iter().map(Way::all).collect());
        says!(self, "{} times one was read from its file ({:.0} MiB). Usually it took {:.0} ms, for the slowest tenth {:.0} ms or longer.", all.len(), bytes / MIB, usual / 1e6, slow[slow.len() - 1].all() / 1e6);
        says!(self, "Where the time went, on average, of all and of the slowest tenth:");
        let mean = |of: &[Way], stage: usize| of.iter().map(|w| w.stages[stage]).sum::<f64>() / of.len() as f64 / 1e6;
        let parts: Vec<_> = STAGES.iter().enumerate().map(|(i, name)| (name, mean(&all, i), mean(slow, i))).collect();
        let of_slow: f64 = parts.iter().map(|p| p.2).sum();
        self.state(Part::Textures, "a texture's way from its file, usually", usual / 1e6, "ms");
        for (name, each, slow) in parts {
            says!(self, "  {each:7.0} ms {slow:7.0} ms {:3.0} %  {name}", 100.0 * slow / of_slow.max(1e-9));
            self.one_of(Part::Textures, format!("a texture's way: {name}"), each, "ms", Witness::Has("Textures"));
        }
        let unseen = rows.iter().filter(|r| r.time >= since && r.is[4] > Some(0.0) && r.is[7].is_none()).count();
        if unseen > 0 {
            says!(self, "{unseen} of them were not seen in the engine's queue: the first two parts of those are not known and count as nothing.");
        }
        let sizes = sizes(self.j);
        says!(self, "The longest (by when they were there):");
        for w in all.iter().take(TOLD) {
            says!(self, "  {}  texture {}, {} to {}: {}", self.clock(w.time), w.texture, size(&sizes, w.texture, w.had, Some(w.levels)), size(&sizes, w.texture, w.gets, Some(w.levels)), w.said());
        }
    }
}

/// The textures that were coarser than the game wanted them at that moment, those that lacked most first, and what became of each. Empty: nobody looked.
pub(super) fn late(journal: &Journal, at: u64) -> String {
    let rows = journal.rows("TextureChange", ["texture", "to", "wanted", "loaded", "missing"]);
    if rows.is_empty() {
        return String::new();
    }
    let short = |r: &Row<5>| (Some(1.0)..=Some(3.0)).contains(&r.is[1]);
    let mut now: HashMap<u64, &Row<5>> = HashMap::new();
    for r in rows.iter().take_while(|r| r.time <= at) {
        r.is[0].map(|texture| now.insert(texture as u64, r));
    }
    let mut now: Vec<(u64, &Row<5>)> = now.into_iter().filter(|(_, r)| short(r)).collect();
    now.sort_by(|a, b| b.1.is[4].unwrap_or(0.0).total_cmp(&a.1.is[4].unwrap_or(0.0)).then(a.0.cmp(&b.0)));
    let (sizes, ways) = (sizes(journal), journal.rows("TextureWay", FIELDS));
    let missing: f64 = now.iter().filter_map(|(_, r)| r.is[4]).sum();
    let mut text = format!("Coarser than the game wanted them at that moment: {} textures, {:.0} MiB short. Whether one was in the picture nobody knows.\n", now.len(), missing / MIB);
    for (texture, r) in now.iter().take(2 * TOLD) {
        let [_, state, wanted, loaded, missing] = r.is.map(|n| n.unwrap_or(0.0));
        let why = if state == 1.0 { "held back by the budget" } else { "not there yet" };
        let of = |has| size(&sizes, *texture, has, None);
        text += &format!("  texture {texture}: wanted {}, had {}, {:.1} MiB short, {why} since {}", of(wanted), of(loaded), missing / MIB, clock(&journal.head, r.time));
        let later = rows.iter().find(|l| l.time > at && l.is[0] == Some(*texture as f64) && !short(l));
        text += &match later {
            Some(l) => format!("; seen as wanted {:.1} s after the mark", (l.time - at) as f64 / 1e9),
            None => "; still so at the end".into(),
        };
        // (The next time it got finer.)
        if let Some(w) = ways.iter().filter(|w| w.time > at).filter_map(Way::of).find(|w| w.texture == *texture && w.bytes > 0.0) {
            text += &format!(". It came in {}", w.said());
        }
        text += "\n";
    }
    text + "\n"
}

#[cfg(test)]
mod tests {
    use super::super::tests::session;
    use super::*;
    use crate::UNKNOWN;
    use crate::file::tests::raw;
    use crate::kinds::{Mark, TextureChange, TextureWay};

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    fn some() -> Journal {
        let way = |texture, asked, bytes| TextureWay {
            texture, had: 7, gets: 9, levels: 10, bytes, reads: 1, refused: if asked == UNKNOWN { UNKNOWN } else { 7 }, asked, queued: 10 * MS, waited: 300 * MS, read: 40 * MS, card: 5 * MS,
        };
        let change = |to, loaded| TextureChange { texture: 77, from: 0, to, wanted: 4, allowed: 4, loaded, levels: 5, width: 2048, height: 1024, missing: 3 << 20, lasted: S };
        let mut journal = session(
            &[
                raw(50 * S, 1, &change(3, 2)),
                raw(51 * S, 1, &Mark { mark: 1, pictured: 1 }),
                raw(52 * S, 1, &way(77, 645 * MS, 4 << 20)),
                raw(52 * S + 500 * MS, 1, &change(0, 4)),
                raw(60 * S, 1, &way(78, UNKNOWN, 1 << 20)),
                raw(61 * S, 1, &way(79, 0, 0)),
            ],
            true,
        );
        journal.records.sort_by_key(|r| r.time);
        journal
    }

    #[test]
    fn where_a_textures_time_went() {
        let text = super::super::of(&some());
        for said in [
            "2 times one was read from its file (5 MiB).",
            "      322 ms     645 ms  64 %  asked for, until the engine queued it",
            "      300 ms     300 ms  30 %  waiting for one of the threads that read",
            "1 of them were not seen in the engine's queue",
            "texture 77, 256x128 to 1024x512: 1000 ms: asked for 645 (7 times not now), queued 10, waited for a thread 300, read 40, to the card 5; 4.0 MiB",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
    }

    #[test]
    fn what_was_late_at_a_mark() {
        let (words, ..) = super::super::marked(&some(), 1, 10.0).unwrap();
        for said in ["at that moment: 1 textures, 3 MiB short", "texture 77: wanted 1024x512, had 256x128, 3.0 MiB short, not there yet since", "seen as wanted 1.5 s after the mark. It came in 1000 ms"] {
            assert!(words.contains(said), "{said}\n\n{words}");
        }
    }
}
